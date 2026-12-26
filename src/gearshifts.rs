//! What redstone does to shafts: the Clutch, the Gearshift, the Sequenced Gearshift with its
//! screen, and chain drives with the Adjustable Chain Gearshift.
use std::sync::{Arc, Mutex, MutexGuard};

use mod_api::text::{Text, TextStyle};
use mod_api::*;

use crate::dims::{self, PerLevel};
use crate::chain_drive::{self, Part, State};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::sequenced_gearshift::editor::{Field, scroll};
use crate::sequenced_gearshift::{Instruction, Kind, MAX_INSTRUCTIONS, Modifier, Sequencer};
use crate::tunnels::add;
use crate::world_kinetics::{axis_from_str, is_kinetic_block};
use crate::{CreateState, resolve_item_id, state};

pub const SEQUENCED: &str = "create:sequenced_gearshift";
pub const CHAIN: &str = "create:encased_chain_drive";
pub const ADJUSTABLE: &str = "create:adjustable_chain_gearshift";
const CLUTCH: &str = "create:clutch";
const GEARSHIFT: &str = "create:gearshift";
const WRENCH: &str = "create:wrench";
const NEAREST_AXES: [(&str, Axis); 3] = [("x", Axis::X), ("y", Axis::Y), ("z", Axis::Z)];

fn id_of(text: &str) -> &str {
    text.split('[').next().unwrap_or(text)
}

pub fn prop<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    let list = text.split_once('[')?.1.trim_end_matches(']');
    list.split(',').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

fn with(text: &str, key: &str, value: &str) -> String {
    crate::replace_prop_in_state_str(text, key, value)
}

fn axis_name(axis: Axis) -> &'static str {
    NEAREST_AXES.iter().find(|(_, a)| *a == axis).map_or("y", |(name, _)| name)
}

fn positive(axis: Axis) -> Dir {
    match axis {
        Axis::X => Dir::East,
        Axis::Y => Dir::Up,
        Axis::Z => Dir::South,
    }
}

fn at(pos: BlockPos) -> Pos {
    [pos.x, pos.y, pos.z]
}

// ---------------------------------------------------------------------------------------------
// Block states
// ---------------------------------------------------------------------------------------------

/// The chain drive a block state is.
pub fn chain_of(text: &str) -> Option<State> {
    chain(id_of(text), |key| prop(text, key))
}

fn chain<'a>(id: &str, prop: impl Fn(&str) -> Option<&'a str>) -> Option<State> {
    if !matches!(id, CHAIN | ADJUSTABLE) {
        return None;
    }
    let part = match prop("part") {
        Some("start") => Part::Start,
        Some("middle") => Part::Middle,
        Some("end") => Part::End,
        _ => Part::None,
    };
    let axis = axis_from_str(prop("axis").unwrap_or("y"));
    Some(State { axis, first: prop("axis_along_first") == Some("true"), part })
}

/// The properties of a chain drive's state.
pub fn chain_properties(state: State) -> [(&'static str, &'static str); 3] {
    let part = match state.part {
        Part::Start => "start",
        Part::Middle => "middle",
        Part::End => "end",
        Part::None => "none",
    };
    let first = if state.first { "true" } else { "false" };
    [("axis", axis_name(state.axis)), ("axis_along_first", first), ("part", part)]
}

fn with_chain(text: &str, state: State) -> String {
    chain_properties(state).iter().fold(text.to_owned(), |text, (key, value)| with(&text, key, value))
}

/// The chain drives around a position, for `chain_drive::placement`.
pub fn chains_around(pos: Pos, text: impl Fn(Pos) -> Option<String>) -> [Option<State>; 6] {
    Dir::ALL.map(|d| text(add(pos, d.vector())).and_then(|t| chain_of(&t)))
}

/// `SequencedGearshiftBlock.getStateForPlacement`
pub fn sequenced_placement(look: Dir, horizontal: Dir, sneaking: bool, ports: [bool; 6]) -> [(&'static str, &'static str); 2] {
    let preferred = crate::placement::preferred(ports).filter(|_| !sneaking);
    match preferred.map_or(look.axis(), Dir::axis) {
        Axis::Y => [("axis", axis_name(horizontal.axis())), ("vertical", "true")],
        axis => [("axis", axis_name(axis)), ("vertical", "false")],
    }
}

/// Follows a block change into the records.
pub fn follow<'a>(st: &mut CreateState, pos: Pos, id: &str, prop: impl Fn(&str) -> Option<&'a str>) {
    if id != SEQUENCED {
        st.storage.sequencers.remove(&pos);
    } else {
        st.storage.sequencers.entry(pos).or_default();
        if prop("vertical") == Some("true")
            && let Some(rec) = st.kinetics.nodes.get_mut(&pos)
        {
            rec.axis = Axis::Y;
            st.kinetics.dirty = true;
        }
    }
    if let Some(state) = chain(id, prop) {
        st.kinetics.set_chain(pos, state);
    }
}

// ---------------------------------------------------------------------------------------------
// Parts
// ---------------------------------------------------------------------------------------------

/// `ChainGearshiftBlockEntity.neighbourChanged` since the machines last ticked.
fn told() -> MutexGuard<'static, Vec<Pos>> {
    static TOLD: PerLevel<Vec<Pos>> = PerLevel::new([const { Mutex::new(Vec::new()) }; crate::dims::SLOTS]);
    TOLD.lock()
}

pub fn forget_world() {
    told().clear();
}

pub fn register(registrar: &mut dyn Registrar) {
    let powered: Arc<dyn BlockPart> = Arc::new(PoweredPart);
    for id in [CLUTCH, GEARSHIFT, ADJUSTABLE] {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_powered_shaft", Arc::clone(&powered));
    }
    let chain: Arc<dyn BlockPart> = Arc::new(ChainPart);
    for id in [CHAIN, ADJUSTABLE] {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_chain_drive", Arc::clone(&chain));
    }
    let key = registrar.block_key(SEQUENCED);
    registrar.block_part(key, SequencedPart);
}

/// `GearshiftBlock`, `ClutchBlock` and `ChainGearshiftBlock`: a powered state.
struct PoweredPart;

impl BlockPart for PoweredPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::NeighborChanged)]
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let _in = dims::enter(event.dimension);
        let pos = at(event.pos);
        let Some(text) = level.state_string(event.state) else { return };
        let mut flags = BlockUpdateFlags::CLIENTS;
        if id_of(&text) == ADJUSTABLE {
            told().push(pos);
        }
        if id_of(&text) != GEARSHIFT {
            flags = flags | BlockUpdateFlags::KNOWN_SHAPE;
        }
        let powered = level.has_neighbor_signal(pos);
        if (prop(&text, "powered") == Some("true")) != powered
            && let Some(new) = level.block_state_id(&with(&text, "powered", if powered { "true" } else { "false" }))
        {
            level.set_block(pos, new, flags);
        }
    }
}

/// `ChainDriveBlock.updateShape`
struct ChainPart;

impl BlockPart for ChainPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::UpdateShape)]
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let old = chain_of(&text)?;
        let neighbour = level.state_string(event.neighbour).and_then(|t| chain_of(&t));
        let new = old.update(crate::dir_from_api(event.direction), neighbour);
        (new != old).then(|| level.block_state_id(&with_chain(&text, new)))?
    }
}

/// `SequencedGearshiftBlock`
struct SequencedPart;

impl BlockPart for SequencedPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::NeighborChanged),
            Some(HookId::TickBlock),
            Some(HookId::HasAnalogOutput),
            Some(HookId::AnalogOutput),
            Some(HookId::ShouldCheckWeakPower),
        ]
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let _in = dims::enter(event.dimension);
        level.schedule_block_tick(at(event.pos), event.state.block(), 1);
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let _in = dims::enter(event.dimension);
        let pos = at(event.pos);
        let shown = level.state_string(event.state).is_some_and(|t| prop(&t, "state") != Some("0"));
        let powered = level.has_neighbor_signal(pos);
        // `SequencedGearshiftBlockEntity.onRedstoneUpdate`
        let new = state().lock().ok().and_then(|mut st| {
            let CreateState { storage, kinetics, .. } = &mut *st;
            let (speed, effective) = kinetics.nodes.get(&pos).map_or((0.0, 0.0), |n| (n.theoretical, n.rpm));
            storage.sequencers.get_mut(&pos)?.redstone(powered, shown, speed, effective)
        });
        let text = level.state_string(event.state);
        if let Some(new) = new.zip(text).and_then(|(s, text)| level.block_state_id(&with(&text, "state", &s.to_string()))) {
            level.set_block(pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        }
        Flow::Cancel
    }

    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        event.output = true;
    }

    fn analog_output(&self, level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let text = level.state_string(event.state).unwrap_or_default();
        event.output = prop(&text, "state").and_then(|s| s.parse().ok()).unwrap_or(0);
    }

    fn should_check_weak_power(&self, _level: &dyn LevelHost, event: &mut ShouldCheckWeakPowerEvent) {
        event.check = false;
    }
}

// ---------------------------------------------------------------------------------------------
// The server tick
// ---------------------------------------------------------------------------------------------

/// The `state` each Sequenced Gearshift is to show.
#[derive(Default)]
pub struct Writes(Vec<(Pos, u8)>);

/// What was told, and what the gearshifts do from now on. Runs before the shafts are solved.
pub fn before_shafts(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    let CreateState { storage, kinetics, sequencer_edits, tick_counter, .. } = st;
    let sequencers = &mut storage.sequencers;
    for pos in std::mem::take(&mut *told()) {
        if let Some(rec) = kinetics.nodes.get_mut(&pos) {
            rec.shift.signal_changed = true;
        }
    }
    for (player, pos, instructions) in std::mem::take(sequencer_edits) {
        let allowed = host.player(player).and_then(|p| p.may_build(host)).unwrap_or(false);
        if let Some(sequencer) = sequencers.get_mut(&pos).filter(|_| allowed) {
            let state = sequencer.configure(instructions, level.has_neighbor_signal(host, pos));
            writes.0.extend(state.map(|s| (pos, s)));
        }
    }
    for (&pos, sequencer) in sequencers {
        sequencer.detached = false;
        kinetics.set_modifier(pos, sequencer.modifier(), sequencer.context);
    }
    let lazy = *tick_counter % 40 == 0;
    let mut changed = false;
    for (&pos, rec) in kinetics.nodes.iter_mut().filter(|(_, r)| r.block_id == ADJUSTABLE) {
        if !std::mem::take(&mut rec.shift.signal_changed) && !lazy {
            continue;
        }
        if let Some(signal) = level.best_neighbor_signal(host, pos) {
            changed |= std::mem::replace(&mut rec.shift.signal, signal as u8) != signal as u8;
        }
    }
    kinetics.dirty |= changed;
}

/// `SequencedGearshiftBlockEntity.tick` and `onSpeedChanged`, once the shafts are solved.
pub fn after_shafts(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    let CreateState { storage, kinetics, saves, tick_counter, .. } = st;
    for (&pos, sequencer) in &mut storage.sequencers {
        let (speed, effective) = kinetics.nodes.get(&pos).map_or((0.0, 0.0), |n| (n.theoretical, n.rpm));
        if speed != 0.0 {
            saves.woke(pos);
        } else if saves.is_waking(pos, *tick_counter) {
            // The shafts of a loaded world turn a moment later.
            continue;
        }
        let signal = level.has_neighbor_signal(host, pos);
        let before = std::mem::replace(&mut sequencer.seen, (speed, effective));
        if before != (speed, effective) {
            let state = sequencer.speed_changed(before.1, speed, effective, signal);
            writes.0.extend(state.map(|s| (pos, s)));
        }
        writes.0.extend(sequencer.tick(speed, signal).map(|s| (pos, s)));
        // Between two instructions what it drives stands still for a moment.
        let (modifier, context) =
            if sequencer.detached { (0, None) } else { (sequencer.modifier(), sequencer.context) };
        kinetics.set_modifier(pos, modifier, context);
    }
    if std::mem::take(&mut kinetics.dirty) {
        kinetics.recompute();
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for (pos, shown) in writes.0 {
        let text = level.block_state(host, pos).and_then(|s| host.block_state_string(s));
        let Some(text) = text.filter(|t| id_of(t) == SEQUENCED) else { continue };
        if let Some(new) = host.block_state_id(&with(&text, "state", &shown.to_string())) {
            let _ = level.set_block(host, pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Turn(Dir),
    Dismantle,
}

pub fn classify(text: &str, held: Option<&str>, sneaking: bool, face: Option<Dir>) -> Option<Click> {
    if held != Some(WRENCH) || !matches!(id_of(text), SEQUENCED | CHAIN | ADJUSTABLE | CLUTCH | GEARSHIFT) {
        return None;
    }
    if sneaking { Some(Click::Dismantle) } else { face.map(Click::Turn) }
}

/// `onWrenched`: the new state, and whether the wrench is heard.
fn turned(text: &str, face: Dir, neighbours: [Option<State>; 6]) -> (String, bool) {
    if let Some(state) = chain_of(text) {
        let new = with_chain(text, state.wrenched(face, neighbours));
        let heard = new != text;
        return (new, heard);
    }
    let axis = axis_from_str(prop(text, "axis").unwrap_or("y"));
    if id_of(text) == SEQUENCED && face.axis() != Axis::Y {
        let vertical = prop(text, "vertical") == Some("true");
        let turns = axis != face.axis();
        // Create compares with the state it has just turned, so this makes no sound.
        return (with(text, "vertical", if vertical != turns { "true" } else { "false" }), false);
    }
    let new = with(text, "axis", axis_name(positive(axis).clockwise(face.axis()).axis()));
    let heard = new != text;
    (new, heard)
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: u128, click: Click) {
    let face = match click {
        Click::Dismantle => return crate::funnel_hooks::dismantle(host, level, pos, player),
        Click::Turn(face) => face,
    };
    let around = chains_around(pos, |p| level.block_state(host, p).and_then(|s| host.block_state_string(s)));
    let (new, heard) = turned(text, face, around);
    if let Some(new) = host.block_state_id(&new).filter(|_| new != text) {
        let _ = level.set_block(host, pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        if heard {
            let centre = pos.map(|v| f64::from(v) + 0.5);
            let _ = level.play_sound(host, "create:wrench_rotate", centre, SoundSource::Blocks, 1.0, 1.0);
        }
    }
}

/// `SequencedGearshiftBlock.useItemOn` on the client. True when it opens the screen.
pub fn click_client(host: &dyn ClientHost) -> bool {
    let Some(CrosshairTarget::Block { pos, hit, state: block, .. }) = host.crosshair_target() else {
        return false;
    };
    let Some(text) = host.block_state_string(block).filter(|t| id_of(t) == SEQUENCED) else { return false };
    let held = |hand| host.local_held_stack(hand).and_then(|s| resolve_item_id(host, s.item()));
    let main = held(Hand::Main);
    let empty = |id: &Option<String>| id.as_deref().is_none_or(|id| id == "minecraft:air");
    let sneaks = host.local_player().and_then(|p| p.entity().is_shift_key_down(host)).unwrap_or(false);
    if sneaks && !(empty(&main) && empty(&held(Hand::Off))) || main.as_deref() == Some(WRENCH) {
        return false;
    }
    let shaft = if prop(&text, "vertical") == Some("true") { "y" } else { prop(&text, "axis").unwrap_or("z") };
    let on_shaft = Dir::from_vector(hit.face).is_some_and(|d| axis_name(d.axis()) == shaft);
    if on_shaft && main.as_deref().is_some_and(is_kinetic_block) {
        return false;
    }
    let Ok(mut st) = state().lock() else { return false };
    let Some(sequencer) = st.storage.sequencers.get(&at(pos)) else { return false };
    let list = sequencer.instructions.clone();
    st.sequencer_ui = Some(Ui { pos: at(pos), list, ticks: 0, sounded: false, stage: Stage::Opening });
    true
}

// ---------------------------------------------------------------------------------------------
// The screen
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stage {
    Opening,
    Open,
    Closing,
}

/// `SequencedGearshiftScreen`
pub struct Ui {
    pos: Pos,
    list: Vec<Instruction>,
    ticks: u32,
    /// One scroll sound a tick.
    sounded: bool,
    stage: Stage,
}

const SHEET: &str = "create:gui/sequencer";
const SIZE: [f32; 2] = [173.0, 161.0];
const ROW: f32 = 22.0;

impl Kind {
    fn background(self) -> [f32; 4] {
        let y = match self {
            Self::TurnAngle | Self::TurnDistance => 16.0,
            Self::Delay => 60.0,
            Self::Await => 162.0,
            Self::End => 82.0,
        };
        [0.0, y, 162.0, ROW]
    }

    fn name(self) -> &'static str {
        ["Turn", "Piston", "Delay", "Await", "End"][self as usize]
    }

    fn description(self) -> &'static str {
        [
            "Turn by angle",
            "Turn to move Piston/Pulley/Gantry",
            "Timed Delay",
            "Await new Redstone Pulse",
            "End",
        ][self as usize]
    }

    fn parameter(self) -> &'static str {
        ["Angle", "Distance", "Duration", "", ""][self as usize]
    }
}

impl Modifier {
    fn description(self) -> &'static str {
        [
            "Double speed, Forwards",
            "Input speed, Forwards",
            "Input speed, Reversed",
            "Double speed, Reversed",
        ][self as usize]
    }
}

/// The window's top left corner, `setWindowOffset(-20, 0)` included.
fn corner([w, h]: [f32; 2]) -> [f32; 2] {
    [((w - SIZE[0]) / 2.0).trunc() - 20.0, ((h - SIZE[1]) / 2.0).trunc()]
}

pub fn inside(mouse: [f32; 2], [x, y, w, h]: [f32; 4]) -> bool {
    mouse[0] >= x && mouse[1] >= y && mouse[0] < x + w && mouse[1] < y + h
}

fn confirm([x, y]: [f32; 2]) -> [f32; 4] {
    [x + SIZE[0] - 33.0, y + SIZE[1] - 24.0, 18.0, 18.0]
}

impl Ui {
    fn hovered(&self, [x, y]: [f32; 2], mouse: [f32; 2]) -> Option<(usize, Field)> {
        self.list.iter().enumerate().find_map(|(row, i)| {
            let y = y + 20.0 + ROW * row as f32;
            let field = |shown: bool, field, dx, w| {
                (shown && inside(mouse, [x + 30.0 + dx, y, w, 18.0])).then_some((row, field))
            };
            field(true, Field::Kind, 0.0, 50.0)
                .or_else(|| field(i.kind.has_value(), Field::Value, 58.0, 28.0))
                .or_else(|| field(i.kind.turns(), Field::Speed, 88.0, 28.0))
        })
    }

    fn tooltip(&self, (row, field): (usize, Field)) -> Vec<Text> {
        let instruction = self.list[row];
        let header = |text: &str| line(text, "#5391E1", false);
        let choices = |names: &[&str], chosen: usize| -> Vec<Text> {
            let choice = |(i, name): (usize, &&str)| {
                if i == chosen { line(&format!("-> {name}"), "white", false) } else { line(&format!("> {name}"), "gray", false) }
            };
            names.iter().enumerate().map(choice).collect()
        };
        let mut lines = Vec::new();
        match field {
            Field::Kind => {
                lines.push(header("Instruction"));
                lines.extend(choices(&Kind::ALL.map(Kind::description), instruction.kind as usize));
                lines.push(line("Scroll to Select", "dark_gray", true));
            }
            Field::Value => {
                lines.push(header(instruction.kind.parameter()));
                lines.push(line("Scroll to Modify", "dark_gray", true));
                lines.push(line("Shift to Scroll Faster", "dark_gray", true));
            }
            Field::Speed => {
                lines.push(header("Speed, Direction"));
                lines.extend(choices(&Modifier::ALL.map(Modifier::description), instruction.modifier as usize));
                lines.push(line("Scroll to Select", "dark_gray", true));
            }
        }
        lines
    }
}

pub fn line(text: &str, color: &str, italic: bool) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    style.italic = italic.then_some(true);
    Text::literal(text.to_owned()).with_style(style)
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.sequencer_ui.is_some()
}

/// `SequencedGearshiftScreen.removed`: what was chosen goes to the server.
fn finish(host: &dyn ClientHost, st: &mut CreateState) {
    if let (Some(ui), Some(player)) = (st.sequencer_ui.take(), host.local_player()) {
        st.sequencer_edits.push((player.uuid(), ui.pos, ui.list));
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let stage = {
        let Ok(mut st) = state().lock() else { return };
        let Some(ui) = st.sequencer_ui.as_mut() else { return };
        ui.sounded = false;
        ui.ticks += 1;
        let stage = ui.stage;
        ui.stage = Stage::Open;
        if stage == Stage::Closing || stage == Stage::Open && !shown && ui.ticks > 3 {
            finish(&*host, &mut st);
        }
        stage
    };
    match stage {
        Stage::Opening => {
            host.mod_screen_open("create");
        }
        Stage::Closing => host.mod_screen_close("create"),
        Stage::Open => {}
    }
}

pub fn screen_closing(host: &dyn ClientHost) {
    if let Ok(mut st) = state().lock()
        && is_open(host, &st)
    {
        finish(host, &mut st);
    }
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.sequencer_ui else { return };
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    let [x, y] = corner([w, h]);
    let mut image = |draw: &mut dyn DrawContext, sheet: &str, src: [f32; 4], x: f32, y: f32| {
        draw.sprite(sheet, src, [x, y, src[2], src[3]], None);
    };
    image(draw, SHEET, [0.0, 0.0, SIZE[0], SIZE[1]], x, y);
    for row in 0..MAX_INSTRUCTIONS {
        let top = y + 16.0 + ROW * row as f32;
        image(draw, SHEET, [0.0, 104.0, 162.0, ROW], x, top);
        let Some(i) = ui.list.get(row) else { continue };
        image(draw, SHEET, i.kind.background(), x, top);
        let mut label = |text: &str, dx: f32| draw.text(text, [x + dx, top + 9.0], 0xFFFF_FFEE, true);
        label(i.kind.name(), 36.0);
        if i.kind.turns() {
            label(i.modifier.label(), 127.0);
        }
        if i.kind.has_value() {
            let text = i.kind.format(i.value);
            let half = (draw.text_width(&text) / 2.0).trunc();
            draw.text(&text, [x + 90.0 + 12.0 - half, top + 9.0], 0xFFFF_FFEE, true);
        }
    }
    let title = "Sequenced Gearshift";
    let half = (draw.text_width(title) / 2.0).trunc();
    draw.text(title, [x + 82.0 - half, y + 4.0], 0xFF59_2424, false);
    if let Some(item) = Identifier::parse(SEQUENCED).ok().and_then(|id| host.item_key(&id)) {
        draw.item(item, [x + SIZE[0] + 6.0, y + SIZE[1] - 56.0], 80.0);
    }
    let button = confirm([x, y]);
    let u = if inside(mouse, button) { 18.0 } else { 0.0 };
    image(draw, "create:gui/widgets", [u, 0.0, 18.0, 18.0], button[0], button[1]);
    image(draw, "create:gui/icons", [0.0, 16.0, 16.0, 16.0], button[0] + 1.0, button[1] + 1.0);
    if let Some(hovered) = ui.hovered([x, y], mouse) {
        let _ = draw.gui_tooltip(&ui.tooltip(hovered), mouse);
    }
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    if !is_open(host, &st) {
        return false;
    }
    let [_, _, w, h] = screen.rect;
    if button == 0
        && inside(screen.mouse, confirm(corner([w, h])))
        && let Some(ui) = st.sequencer_ui.as_mut()
    {
        ui.stage = Stage::Closing;
        let mut click = SoundPlay::ui("minecraft:ui.button.click");
        click.volume = 0.25;
        let _ = host.play_local_sound(&click, 0);
    }
    true
}

/// `AbstractSimiScreen.keyPressed`: the inventory key closes it.
pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    if !is_open(host, &st) || key != "key.keyboard.e" {
        return false;
    }
    if let Some(ui) = st.sequencer_ui.as_mut() {
        ui.stage = Stage::Closing;
    }
    true
}

pub fn screen_scrolled(host: &dyn ClientHost, screen: &ScreenView<'_>, up: bool, shift: bool) -> bool {
    let pitch = {
        let Ok(mut st) = state().lock() else { return false };
        if !is_open(host, &st) {
            return false;
        }
        let Some(ui) = st.sequencer_ui.as_mut() else { return false };
        let [_, _, w, h] = screen.rect;
        let along = ui
            .hovered(corner([w, h]), screen.mouse)
            .and_then(|(row, field)| scroll(&mut ui.list, row, field, up, shift));
        along.filter(|_| !std::mem::replace(&mut ui.sounded, true)).map(|a| 1.5 + 0.1 * a)
    };
    if let Some(pitch) = pitch {
        crate::play_ui_click(host, pitch);
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_states_survive_the_way_to_text_and_back() {
        let text = "create:adjustable_chain_gearshift[axis=y,axis_along_first=true,part=none,powered=true]";
        for axis in [Axis::X, Axis::Y, Axis::Z] {
            for part in [Part::Start, Part::Middle, Part::End, Part::None] {
                let state = State { axis, first: false, part };
                let new = with_chain(text, state);
                assert_eq!(chain_of(&new), Some(state));
                assert!(new.contains("powered=true"));
            }
        }
        assert_eq!(chain_of("create:shaft[axis=y]"), None);
    }

    #[test]
    fn the_wrench_turns_a_sequenced_gearshift_up_or_around() {
        let text = "create:sequenced_gearshift[axis=x,state=0,vertical=false]";
        let turn = |text: &str, face| turned(text, face, [None; 6]).0;
        assert_eq!(turn(text, Dir::Up), "create:sequenced_gearshift[axis=z,state=0,vertical=false]");
        assert_eq!(turn(text, Dir::North), "create:sequenced_gearshift[axis=x,state=0,vertical=true]");
        assert_eq!(turn(text, Dir::East), text);
        assert_eq!(turn("create:clutch[axis=y,powered=false]", Dir::East), "create:clutch[axis=z,powered=false]");
    }

    #[test]
    fn it_is_placed_along_the_shaft_beside_it() {
        let mut ports = [false; 6];
        assert_eq!(sequenced_placement(Dir::Down, Dir::East, false, ports), [("axis", "x"), ("vertical", "true")]);
        ports[Dir::North as usize] = true;
        assert_eq!(sequenced_placement(Dir::Down, Dir::East, false, ports), [("axis", "z"), ("vertical", "false")]);
        assert_eq!(sequenced_placement(Dir::Down, Dir::East, true, ports), [("axis", "x"), ("vertical", "true")]);
    }

    #[test]
    fn a_full_size_window_finds_its_fields() {
        let ui = Ui { pos: [0; 3], list: Sequencer::default_instructions(), ticks: 0, sounded: false, stage: Stage::Open };
        let at = |x, y| ui.hovered([100.0, 50.0], [x, y]);
        assert_eq!(at(130.0, 70.0), Some((0, Field::Kind)));
        assert_eq!(at(190.0, 87.0), Some((0, Field::Value)));
        assert_eq!(at(220.0, 70.0), Some((0, Field::Speed)));
        assert_eq!(at(130.0, 92.0), Some((1, Field::Kind)));
        assert_eq!(at(190.0, 92.0), None);
    }

    /// A motor, then the blocks along z, each with its properties.
    fn line_of(blocks: &[(&str, &[(&str, &'static str)])], motor_at: i32, motor: &str) -> CreateState {
        let mut st = CreateState::default();
        st.kinetics.set_block(
            [0, 0, motor_at], "create:creative_motor", None, Some(motor), None, None, None,
        );
        for (z, (id, props)) in blocks.iter().enumerate() {
            let prop = |key: &str| props.iter().find(|(k, _)| *k == key).map(|(_, v)| *v);
            let pos = [0, 0, z as i32];
            st.kinetics.set_block(pos, id, prop("axis"), prop("facing"), prop("powered"), None, None);
            follow(&mut st, pos, id, prop);
        }
        st.kinetics.recompute();
        st
    }

    const Z: &[(&str, &str)] = &[("axis", "z"), ("vertical", "false")];

    #[test]
    fn a_sequenced_gearshift_turns_the_side_away_from_its_input() {
        let blocks: [(&str, &[(&str, &'static str)]); 3] =
            [("create:shaft", Z), (SEQUENCED, Z), ("create:shaft", Z)];
        for (motor_at, facing, input, output) in [(-1, "south", 0, 2), (3, "north", 2, 0)] {
            let mut st = line_of(&blocks, motor_at, facing);
            let speed = |st: &CreateState, z| st.kinetics.nodes[&[0, 0, z]].rpm;
            let driven = speed(&st, input);
            assert_eq!(driven.abs(), 16.0);
            assert_eq!((speed(&st, 1), speed(&st, output)), (driven, 0.0));
            let context = crate::sequenced_gearshift::Context::from_parts(Kind::TurnAngle, 90.0 / f64::from(driven * -2.0));
            st.kinetics.set_modifier([0, 0, 1], -2, Some(context));
            st.kinetics.recompute();
            assert_eq!((speed(&st, 1), speed(&st, output)), (driven, driven * -2.0));
            let limit = |z: i32| st.kinetics.nodes[&[0, 0, z]].shift.context.map(|c| c.effective(driven * -2.0));
            assert_eq!((limit(output), limit(input)), (Some(90.0), None));
        }
    }

    #[test]
    fn a_powered_clutch_lets_go_whichever_side_turns() {
        let powered: &[(&str, &str)] = &[("axis", "z"), ("powered", "true")];
        for (motor_at, facing, dead) in [(-1, "south", 2), (3, "north", 0)] {
            let st = line_of(&[("create:shaft", Z), (CLUTCH, powered), ("create:shaft", Z)], motor_at, facing);
            assert_eq!(st.kinetics.nodes[&[0, 0, dead]].rpm, 0.0);
            assert_eq!(st.kinetics.nodes[&[0, 0, 1]].rpm.abs(), 16.0);
        }
    }

    #[test]
    fn a_signal_speeds_up_the_chain_beyond_the_gearshift() {
        let link = |part| [("axis", "y"), ("axis_along_first", "false"), ("part", part)];
        let (start, end) = (link("start"), link("end"));
        let mut st = line_of(&[(CHAIN, &start), (ADJUSTABLE, &end)], -9, "south");
        st.kinetics.set_block([0, -1, 0], "create:creative_motor", None, Some("up"), None, None, None);
        st.kinetics.recompute();
        let speed = |st: &CreateState| st.kinetics.nodes[&[0, 0, 1]].rpm;
        assert_eq!(speed(&st), 16.0);
        st.kinetics.nodes.get_mut(&[0, 0, 1]).unwrap().shift.signal = 15;
        st.kinetics.recompute();
        assert_eq!(speed(&st), 8.0);
    }
}
