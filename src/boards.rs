//! Display Boards: `FlapDisplayBlock`, `FlapDisplayBlockEntity`, `FlapDisplaySection` and
//! `FlapDisplayRenderer`. Their lines live in a block entity of the game's own, which is what may
//! draw with the game's font. Clipboards aren't there yet.
use mod_api::text::Text;
use mod_api::*;

use crate::belt_hooks::block_string;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::horizontal_angle;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of};
use crate::persistence::{child, children, flag, float, int, list, put, put_bool, put_float, put_int, put_text, text};
use crate::tunnels::add;
use crate::{replace_prop_in_state_str as with, state};

pub const ID: &str = "create:display_board";

/// `FlapDisplaySection.MONOSPACE` and `WIDE_MONOSPACE`
const MONOSPACE: f32 = 7.0;
const WIDE_MONOSPACE: f32 = 9.0;
/// `SpeedLevel.MEDIUM`
const NEEDED: f32 = 30.0;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub width: f32,
    pub cycle: String,
    pub single: bool,
    pub gap: bool,
    pub right: bool,
    pub wide: bool,
    pub text: Option<String>,
}

/// `FlapDisplayLayout` and what the board keeps for its line.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Line {
    pub key: String,
    pub sections: Vec<Section>,
    pub manual: bool,
    pub glowing: bool,
    pub color: Option<String>,
}

impl Line {
    /// `loadDefault`
    fn load_default(&mut self, chars: usize) {
        self.key = "Default".into();
        let width = chars as f32 * MONOSPACE;
        self.sections = vec![Section { width, cycle: "alphabet".into(), ..Section::default() }];
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Board {
    pub controller: bool,
    pub width: i32,
    pub height: i32,
    pub lines: Vec<Line>,
}

/// `getMaxCharCount`
pub fn max_chars(width: i32, gaps: i32) -> usize {
    ((width as f32 * 16.0 - 2.0 - 4.0 * gaps as f32) / 3.5) as usize
}

impl Board {
    fn new() -> Self {
        let mut board = Self::default();
        board.resize(false, 1, 1);
        board
    }

    /// The rest of `updateControllerStatus`: every text goes, colours and glow stay.
    fn resize(&mut self, controller: bool, width: i32, height: i32) {
        (self.controller, self.width, self.height) = (controller, width, height);
        self.lines.resize(height as usize * 2, Line::default());
        for line in &mut self.lines {
            line.manual = false;
            line.load_default(max_chars(width, 0));
        }
    }

    /// `applyTextManually`
    pub fn write_by_hand(&mut self, line: usize, text: Option<&str>) {
        let chars = max_chars(self.width, 0);
        let Some(line) = self.lines.get_mut(line) else { return };
        if line.key != "Default" {
            line.load_default(chars);
        }
        line.manual = text.is_some();
        line.sections[0].text = Some(text.unwrap_or_default().to_owned());
    }

    pub fn read(c: &Compound) -> Self {
        let lines = children(c, "Lines").map(|c| Line {
            key: text(c, "Key").unwrap_or_default(),
            sections: children(c, "Sections").map(read_section).collect(),
            manual: flag(c, "Custom"),
            glowing: flag(c, "Glowing"),
            color: text(c, "Dye"),
        });
        Self {
            controller: flag(c, "Controller"),
            width: int(c, "XSize").unwrap_or(1),
            height: int(c, "YSize").unwrap_or(1),
            lines: lines.collect(),
        }
    }

    pub fn write(&self) -> Compound {
        let mut c = Compound::new();
        put_bool(&mut c, "Controller", self.controller);
        put_int(&mut c, "XSize", self.width);
        put_int(&mut c, "YSize", self.height);
        let lines = self.lines.iter().map(|line| {
            let mut c = Compound::new();
            put_text(&mut c, "Key", &line.key);
            put(&mut c, "Sections", list(line.sections.iter().map(write_section)));
            put_bool(&mut c, "Custom", line.manual);
            put_bool(&mut c, "Glowing", line.glowing);
            if let Some(color) = &line.color {
                put_text(&mut c, "Dye", color);
            }
            c
        });
        put(&mut c, "Lines", list(lines));
        c
    }
}

fn read_section(c: &Compound) -> Section {
    Section {
        width: float(c, "Width").unwrap_or(0.0),
        cycle: text(c, "Cycle").unwrap_or_default(),
        single: flag(c, "SingleFlap"),
        gap: flag(c, "Gap"),
        right: flag(c, "RightAligned"),
        wide: flag(c, "Wide"),
        text: text(c, "Text"),
    }
}

fn write_section(section: &Section) -> Compound {
    let mut c = Compound::new();
    put_float(&mut c, "Width", section.width);
    put_text(&mut c, "Cycle", &section.cycle);
    put_bool(&mut c, "SingleFlap", section.single);
    put_bool(&mut c, "Gap", section.gap);
    put_bool(&mut c, "RightAligned", section.right);
    put_bool(&mut c, "Wide", section.wide);
    if let Some(text) = &section.text {
        put_text(&mut c, "Text", text);
    }
    c
}

// ---------------------------------------------------------------------------------------------
// The flaps, on the client
// ---------------------------------------------------------------------------------------------

/// The client's part of `FlapDisplaySection`.
#[derive(Clone, Debug, Default)]
struct Flaps {
    text: Vec<char>,
    spinning: Vec<bool>,
    ticks: i32,
    cycle: Vec<String>,
}

impl Flaps {
    fn new(section: &Section, cycle: Vec<String>) -> Self {
        let count = if section.single { 1 } else { (section.width / MONOSPACE).max(0.0) as usize };
        let mut flaps = Self { text: vec![' '; count], spinning: vec![false; count], ticks: 0, cycle };
        flaps.refresh(section, false);
        flaps
    }

    fn refresh(&mut self, section: &Section, transition: bool) {
        let Some(text) = &section.text else { return };
        if section.single {
            let new: Vec<char> = text.chars().collect();
            self.spinning[0] |= transition && new != self.text;
            self.text = new;
        } else {
            let text = if section.right { text.trim() } else { text };
            let mut new: Vec<char> = text.to_uppercase().chars().take(self.spinning.len()).collect();
            let blank = std::iter::repeat_n(' ', self.spinning.len() - new.len());
            if section.right {
                new.splice(0..0, blank);
            } else {
                new.extend(blank);
            }
            for (spinning, (old, new)) in self.spinning.iter_mut().zip(self.text.iter().zip(&new)) {
                *spinning |= transition && old != new;
            }
            self.text = new;
        }
        self.ticks = 0;
    }

    /// How many flaps are turning.
    fn tick(&mut self, instant: bool, random: &mut impl FnMut(i32) -> i32) -> usize {
        let max = ((self.cycle.len() as f32 * 1.75) as i32).max(4);
        if self.ticks > max {
            return 0;
        }
        self.ticks += 1;
        if self.ticks < 2 {
            return 0;
        }
        let count = self.spinning.len();
        let mut turning = 0;
        for i in 0..count {
            let chance = (8 - self.ticks).clamp(1, 10);
            let on = !instant && random(chance * max / 4) != 0 && (max > 5 || self.ticks < 2);
            self.spinning[i] &= on;
            if i > 0 && random(3) > 0 {
                self.spinning[i - 1] &= on;
            }
            if i + 1 < count && random(3) > 0 {
                self.spinning[i + 1] &= on;
            }
            if self.ticks > max {
                self.spinning[i] = false;
            }
            turning += usize::from(self.spinning[i]);
        }
        turning
    }
}

/// A board as a client sees it.
pub struct Shown {
    board: Board,
    flaps: Vec<Vec<Flaps>>,
    running: bool,
    seed: u64,
}

impl Shown {
    fn new(host: &dyn ClientHost, board: Board) -> Self {
        let flaps = board.lines.iter().map(|line| flaps_of(host, line)).collect();
        Self { board, flaps, running: false, seed: 0x9E37_79B9_7F4A_7C15 }
    }

    /// `read` with what the server sent.
    fn follow(&mut self, host: &dyn ClientHost, new: Board) {
        if new == self.board {
            return;
        }
        if (new.controller, new.width, new.height) != (self.board.controller, self.board.width, self.board.height) {
            (self.flaps, self.board) = (Self::new(host, new.clone()).flaps, new);
            return;
        }
        for ((flaps, old), new) in self.flaps.iter_mut().zip(&self.board.lines).zip(&new.lines) {
            if old.key != new.key || old.sections.len() != new.sections.len() {
                *flaps = flaps_of(host, new);
                continue;
            }
            for (flaps, (old, new)) in flaps.iter_mut().zip(old.sections.iter().zip(&new.sections)) {
                if old.text != new.text {
                    flaps.refresh(new, true);
                }
            }
        }
        self.board = new;
    }

    fn is_still(&self) -> bool {
        self.flaps.iter().flatten().all(|f| f.spinning.iter().all(|s| !s))
    }
}

/// `getFlapCycle`
fn flaps_of(host: &dyn ClientHost, line: &Line) -> Vec<Flaps> {
    let cycle = |section: &Section| {
        let options = host.translate(&format!("create.flap_display.cycles.{}", section.cycle));
        options.unwrap_or_else(|| " ".into()).split(';').map(str::to_owned).collect()
    };
    line.sections.iter().map(|section| Flaps::new(section, cycle(section))).collect()
}

// ---------------------------------------------------------------------------------------------
// The blocks
// ---------------------------------------------------------------------------------------------

pub fn is(state: &str) -> bool {
    id_of(state) == ID
}

fn facing_of(state: &str) -> Dir {
    prop(state, "facing").and_then(dir).unwrap_or(Dir::North)
}

fn connects(state: &str, side: &str) -> bool {
    prop(state, side) == Some("true")
}

/// `updateColumn`: whether the row `state` is in at `pos` lines up with the ones below and above.
fn column(state: &str, pos: Pos, at: impl Fn(Pos) -> Option<String>) -> String {
    let facing = facing_of(state);
    let joins = |cell: Pos| cell == pos || at(cell).is_some_and(|s| is(&s) && facing_of(&s) == facing);
    let mut state = state.to_owned();
    for (key, side) in [("down", Dir::Down), ("up", Dir::Up)] {
        let connected = [facing.clockwise(Axis::Y), facing.clockwise(Axis::Y).opposite()].into_iter().all(|along| {
            let mut cell = pos;
            for _ in 0..1000 {
                match (joins(cell), joins(add(cell, side.vector()))) {
                    (true, true) => cell = add(cell, along.vector()),
                    (row, other) => return !row && !other,
                }
            }
            true
        });
        state = with(&state, key, if connected { "true" } else { "false" });
    }
    state
}

/// `getStateForPlacement`. `on` is the block it is put against, `shafts` the sides with a shaft.
pub fn placed(
    on: Option<&str>,
    horizontal: Dir,
    sneaking: bool,
    shafts: [bool; 6],
    pos: Pos,
    wet: bool,
    at: impl Fn(Pos) -> Option<String>,
) -> String {
    let facing = match on.filter(|s| is(s) && !sneaking) {
        Some(board) => facing_of(board),
        None => {
            let sides: Vec<Dir> = [Dir::North, Dir::East, Dir::South, Dir::West]
                .into_iter()
                .filter(|&d| shafts[d as usize] && !sneaking)
                .collect();
            let one_axis = sides.windows(2).all(|w| w[0].axis() == w[1].axis());
            sides.last().filter(|_| one_axis).map_or(horizontal.opposite(), |d| d.opposite())
        }
    };
    let state = format!("{ID}[down=false,facing={},up=false,waterlogged={wet}]", facing.name());
    column(&state, pos, at)
}

/// `isSpeedRequirementFulfilled` of the first block.
pub fn runs(st: &crate::CreateState, first: Pos) -> bool {
    st.kinetics.nodes.get(&first).is_some_and(|n| n.rpm.abs() >= NEEDED)
}

/// To the right as seen from the front.
pub fn right_of(state: &str) -> Dir {
    facing_of(state).clockwise(Axis::Y).opposite()
}

/// `getController`
pub fn controller(state: &str, pos: Pos, at: impl Fn(Pos) -> Option<String>) -> Option<Pos> {
    let side = facing_of(state).clockwise(Axis::Y).vector();
    let up = |pos: Pos| at(pos).filter(|s| is(s)).map(|s| connects(&s, "up"));
    let mut pos = pos;
    for _ in 0..64 {
        if up(pos) == Some(true) {
            pos[1] += 1;
        } else if up(add(pos, side)) == Some(false) {
            pos = add(pos, side);
        } else {
            return Some(pos);
        }
    }
    None
}

/// What using an item on a board does.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// Another board, put at this place.
    Extend(Pos),
    Clear,
    Glow,
    Show(String),
    Dye(String),
}

/// `useItemOn`: the click, the board's first block and the line.
#[allow(clippy::too_many_arguments)]
pub fn classify(
    host: &dyn Host,
    state: &str,
    pos: Pos,
    held: Option<(&str, &ItemStack)>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
    at: impl Fn(Pos) -> Option<String>,
    free: impl Fn(Pos) -> bool,
) -> Option<(Click, Pos, usize)> {
    if sneaking || !is(state) {
        return None;
    }
    let held = held.filter(|(id, _)| *id != "minecraft:air");
    if held.is_some_and(|(id, _)| id == ID) {
        // `orderedByDistanceExceptAxis`
        let from: [f64; 3] = std::array::from_fn(|i| hit[i] - f64::from(pos[i]) - 0.5);
        let away = |d: &Dir| (0..3).map(|i| (f64::from(d.vector()[i]) - from[i]).powi(2)).sum::<f64>();
        let mut sides: Vec<Dir> = Dir::ALL.into_iter().filter(|d| d.axis() != facing_of(state).axis()).collect();
        sides.sort_by(|a, b| away(a).total_cmp(&away(b)));
        let place = sides.into_iter().map(|d| add(pos, d.vector())).find(|p| free(*p));
        return place.map(|place| (Click::Extend(place), pos, 0));
    }
    let first = controller(state, pos, at)?;
    let runs = || crate::state().lock().is_ok_and(|st| runs(&st, first));
    let click = match held {
        None => runs().then_some(Click::Clear)?,
        Some(("minecraft:glow_ink_sac", _)) => Click::Glow,
        Some(("minecraft:name_tag", stack)) => {
            let name = stack.display_name_plain(host)?;
            runs().then_some(Click::Show(name))?
        }
        Some((id, _)) => {
            let dye = id.strip_prefix("minecraft:")?.strip_suffix("_dye")?;
            crate::nixie::COLORS.iter().find(|c| c.0 == dye)?;
            Click::Dye(dye.to_owned())
        }
    };
    let y = hit[1] - f64::from(face.vector()[1]) * 0.125;
    let line = (2.0 * (f64::from(first[1]) - y + 1.0)).floor().max(0.0) as usize;
    Some((click, first, line))
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, line: usize, click: Click) {
    let Some(entity) = host.block_entity(level, pos) else { return };
    let Some(mut board) = entity.data(&*host).map(|data| Board::read(&data)) else { return };
    let mut sound = None;
    match click {
        Click::Clear => board.write_by_hand(line, None),
        Click::Show(text) => board.write_by_hand(line, Some(&text)),
        Click::Glow => {
            sound = Some("minecraft:item.ink_sac.use");
            if let Some(line) = board.lines.get_mut(line) {
                line.glowing = true;
            }
        }
        Click::Dye(color) => {
            sound = Some("minecraft:item.dye.use");
            if let Some(line) = board.lines.get_mut(line) {
                line.color = (color != "white").then_some(color);
            }
        }
        Click::Extend(_) => return,
    }
    if let Some(sound) = sound {
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, 1.0, 1.0);
    }
    let _ = entity.replace_data(host, board.write());
}

/// The placement helper: another board beside the one at `beside`. True when it was put there.
pub fn extend(host: &mut dyn ServerHost, level: LevelRef, beside: &str, place: Pos) -> bool {
    let wet = block_string(&*host, level, place).is_some_and(|s| s.starts_with("minecraft:water[level=0"));
    let state = format!("{ID}[down=false,facing={},up=false,waterlogged={wet}]", facing_of(beside).name());
    let state = column(&state, place, |pos| block_string(&*host, level, pos));
    let Some(state) = host.block_state_id(&state) else { return false };
    if level.set_block(host, place, state, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS).is_err() {
        return false;
    }
    let at = place.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, "minecraft:block.metal.place", at, SoundSource::Blocks, 1.0, 0.8);
    true
}

pub fn register(registrar: &mut dyn Registrar) {
    let kind = registrar.block_entity_type("create:flap_display").blocks(&[ID]).build();
    let _ = registrar.block_entity_part(&kind, BoardPart);
}

struct BoardPart;

impl BlockPart for BoardPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[]
    }
}

impl BlockEntityPart for BoardPart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntityUpdateTag),
            Some(HookId::BlockEntityRenderBoundingBox),
            Some(HookId::BlockEntitySubmit),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Board::new().write())
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let (Some(level), Some(pos)) = (entity.level(&*host), entity.position(&*host)) else { return };
        let Some(mut state) = block_string(&*host, level, pos).filter(|s| is(s)) else { return };
        let left = facing_of(&state).clockwise(Axis::Y);
        let beside = block_string(&*host, level, add(pos, left.vector()));
        // The first of a row brings all of it in line with the rows below and above.
        if !beside.as_ref().is_some_and(|s| is(s) && facing_of(s) == facing_of(&state)) {
            state = align(host, level, pos, state);
        }
        let Some(data) = entity.data(&*host) else { return };
        let controls = !connects(&state, "up") && beside.as_ref() != Some(&state);
        let (mut width, mut height) = (1, 1);
        if controls {
            let there = |pos| block_string(&*host, level, pos);
            while width < 32 && there(add(pos, left.opposite().vector().map(|v| v * width))).as_ref() == Some(&state) {
                width += 1;
            }
            while height < 33 && there([pos[0], pos[1] + 1 - height, pos[2]]).is_some_and(|s| connects(&s, "down")) {
                height += 1;
            }
        }
        let is_so = (flag(&data, "Controller"), int(&data, "XSize"), int(&data, "YSize"));
        if is_so != (controls, Some(width), Some(height)) {
            let mut board = Board::read(&data);
            board.resize(controls, width, height);
            let _ = entity.replace_data(host, board.write());
        }
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let new = Board::read(event.entity.data_view().nbt());
        let _in = crate::dims::at(&*host);
        let mut turning = 0;
        {
            let Ok(mut st) = state().lock() else { return };
            if !new.controller {
                st.boards.remove(&event.pos);
                return;
            }
            let rpm = st.kinetics.nodes.get(&event.pos).map_or(0.0, |n| n.rpm.abs());
            let shown = st.boards.entry(event.pos).or_insert_with(|| Shown::new(&*host, new.clone()));
            shown.follow(&*host, new);
            shown.running = rpm >= NEEDED;
            if shown.running {
                let mut seed = shown.seed;
                let mut random = |bound: i32| {
                    seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
                    ((seed >> 33) % bound.max(1) as u64) as i32
                };
                turning = shown.flaps.iter_mut().flatten().map(|f| f.tick(rpm > 128.0, &mut random)).sum();
                shown.seed = seed;
            }
        }
        if turning > 0 {
            let board = Board::read(event.entity.data_view().nbt());
            let Some(state) = host.block_state_string(event.state) else { return };
            let right = facing_of(&state).clockwise(Axis::Y).opposite().vector().map(|v| v * (board.width / 2));
            let middle = add(add(event.pos, right), [0, -board.height / 2, 0]);
            let volume = |over: f32, most: f32| (turning as f32 / over).clamp(0.25, most);
            let hat = SoundPlay::at("create:scroll_value", SoundSource::Players, middle.map(|v| f64::from(v) + 0.5));
            let _ = host.play_local_sound(&hat.with_volume(0.124 * volume(20.0, 1.5)).with_pitch(0.56), 0);
            let tick = SoundPlay::at("minecraft:block.calcite.hit", SoundSource::Blocks, middle.map(f64::from));
            let _ = host.play_local_sound(&tick.with_volume(0.35 * volume(40.0, 1.0)).with_pitch(1.95), 0);
        }
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }

    /// `createRenderBoundingBox`
    fn block_entity_render_bounding_box(
        &self,
        host: &dyn ClientHost,
        event: &mut BlockEntityRenderBoundingBoxEvent<'_>,
    ) {
        let board = event.entity.data_view().nbt();
        let Some(state) = host.block_state_string(event.state).filter(|_| flag(board, "Controller")) else { return };
        let size = |key| int(board, key).unwrap_or(1) as f32;
        let right = facing_of(&state).clockwise(Axis::Y).opposite().vector();
        let far = [right[0] as f32 * size("XSize"), -size("YSize"), right[2] as f32 * size("XSize")];
        for i in 0..3 {
            event.bounds[i] = far[i].min(0.0);
            event.bounds[i + 3] = 1.0 + far[i].max(0.0);
        }
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let draw = &mut *event.draw;
        let board = Board::read(event.entity.data_view().nbt());
        let facing = host.block_state_string(event.state).map(|s| facing_of(&s));
        let Some(facing) = facing.filter(|_| board.controller) else {
            draw.keep();
            return;
        };
        let _in = crate::dims::at(host);
        let Ok(mut st) = state().lock() else { return };
        let shown = st.boards.entry(event.pos).or_insert_with(|| Shown::new(host, board.clone()));
        shown.follow(host, board);
        draw.rotate_about([0.0, 1.0, 0.0], horizontal_angle(facing), [0.5; 3]);
        draw.translate([0.0, 1.0, 13.0 / 16.0 + 0.5 / 32.0]);
        draw.scale([1.0 / 32.0, -1.0 / 32.0, 1.0 / 32.0]);
        draw.set_shade(false);
        let time = if shown.running { draw.animation_time() as f32 } else { 0.0 };
        for (j, (line, flaps)) in shown.board.lines.iter().zip(&shown.flaps).enumerate() {
            let step = |section: &Section| section.width + if section.gap { 8.0 } else { 1.0 };
            let all: f32 = line.sections.iter().map(step).sum();
            let mut left = shown.board.width as f32 * 16.0 - all / 2.0 + 1.0;
            let bright = line.color.as_ref().and_then(|dye| crate::nixie::COLORS.iter().find(|c| c.0 == dye));
            let color = bright.map_or(0x00D3_C6BA, |c| c.1);
            let pen = Pen { y: 4.5 + 16.0 * j as f32, color, glowing: line.glowing, time, paused: !shown.running };
            for (i, (section, flaps)) in line.sections.iter().zip(flaps).enumerate() {
                if section.single {
                    pen.whole(draw, left, i, flaps);
                } else {
                    pen.letters(draw, left, j, section, flaps);
                }
                left += step(section);
            }
        }
        if shown.is_still() {
            draw.keep();
        }
    }
}

/// `FlapDisplayRenderOutput`
struct Pen {
    y: f32,
    color: u32,
    glowing: bool,
    time: f32,
    paused: bool,
}

impl Pen {
    fn put(&self, draw: &mut dyn BlockEntityDrawContext, text: &Text, x: f32, dim: bool) {
        let part = |shift: u32| ((self.color >> shift & 0xFF) * 3 / 4) << shift;
        let color = if dim { part(16) | part(8) | part(0) } else { self.color };
        let _ = draw.text(text, [x, self.y], color, self.glowing, None);
    }

    /// `renderCharsIndividually`
    fn letters(&self, draw: &mut dyn BlockEntityDrawContext, left: f32, line: usize, section: &Section, flaps: &Flaps) {
        let step = if section.wide { WIDE_MONOSPACE } else { MONOSPACE };
        for (i, (&letter, &spinning)) in flaps.text.iter().zip(&flaps.spinning).enumerate() {
            let mut letter = letter;
            if spinning {
                let speed = if flaps.ticks > 5 && flaps.ticks < 20 { 1.75 } else { 2.5 };
                let cycle = self.time / speed + i as f32 * 16.83 + line as f32 * 0.75;
                let option = &flaps.cycle[cycle as usize % flaps.cycle.len()];
                letter = match cycle % 1.0 {
                    part if self.paused || part <= 0.5 => option.chars().next().unwrap_or(' '),
                    part if part > 0.75 => '_',
                    _ => '-',
                };
            }
            if letter != ' ' {
                let text = Text::literal(letter);
                let width = draw.text_width(&text).unwrap_or(0.0);
                self.put(draw, &text, left + i as f32 * step + (step - width) / 2.0, spinning);
            }
        }
    }

    /// A single flap turns through whole words.
    fn whole(&self, draw: &mut dyn BlockEntityDrawContext, mut left: f32, index: usize, flaps: &Flaps) {
        let ticks = self.time as usize;
        if !flaps.spinning[0] {
            let text: String = flaps.text.iter().collect();
            return self.put(draw, &Text::literal(text), left, false);
        }
        for letter in flaps.cycle[(ticks / 3 + index * 13) % flaps.cycle.len()].chars() {
            let width = draw.text_width(&Text::literal(letter)).unwrap_or(0.0);
            let shown = match (ticks % 3, width as i32) {
                (0, 6) => '-',
                (0, 1) => '\'',
                (2, 6) => '_',
                (2, 1) => '.',
                _ => letter,
            };
            self.put(draw, &Text::literal(shown), left, ticks % 3 != 1);
            left += width;
        }
    }
}

/// `updateColumn` for all of the row that starts at `pos`. The first one's new state.
fn align(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, state: String) -> String {
    let there = |host: &dyn ServerHost, pos| block_string(host, level, pos);
    let first = column(&state, pos, |pos| there(&*host, pos));
    let right = facing_of(&state).clockwise(Axis::Y).opposite().vector();
    let (mut cell, mut old) = (pos, state.clone());
    for _ in 0..1000 {
        let mut new = old.clone();
        for key in ["down", "up"] {
            new = with(&new, key, if connects(&first, key) { "true" } else { "false" });
        }
        if new != old
            && let Some(new) = host.block_state_id(&new)
        {
            let _ = level.set_block(host, cell, new, BlockUpdateFlags::CLIENTS);
        }
        cell = add(cell, right);
        match there(&*host, cell).filter(|s| is(s) && facing_of(s) == facing_of(&state)) {
            Some(next) => old = next,
            None => break,
        }
    }
    first
}

#[cfg(test)]
mod tests {
    use super::*;

    fn section(text: &str) -> Section {
        Section { width: 42.0, cycle: "alphabet".into(), text: Some(text.into()), ..Section::default() }
    }

    #[test]
    fn a_board_reads_what_it_wrote() {
        let mut board = Board::new();
        board.resize(true, 3, 2);
        board.write_by_hand(1, Some("Hello"));
        board.lines[2].color = Some("red".into());
        board.lines[3].glowing = true;
        assert_eq!(Board::read(&board.write()), board);
        assert_eq!((board.lines.len(), max_chars(3, 0), board.lines[1].manual), (4, 13, true));
        // Another size takes the texts, not the colours.
        board.resize(true, 4, 2);
        assert!(board.lines[1].sections[0].text.is_none() && !board.lines[1].manual);
        assert_eq!(board.lines[2].color.as_deref(), Some("red"));
        board.write_by_hand(9, Some("nowhere"));
    }

    #[test]
    fn letters_turn_until_they_are_there() {
        let mut flaps = Flaps::new(&section("abc"), vec![" ".into(); 26]);
        assert_eq!(flaps.text.iter().collect::<String>(), "ABC   ");
        assert!(!flaps.spinning.contains(&true));
        flaps.refresh(&section("abd e"), true);
        assert_eq!(flaps.spinning, [false, false, true, false, true, false]);
        let mut always = |_: i32| 1;
        let mut ticks = 0;
        while flaps.ticks <= 1 || flaps.spinning.contains(&true) {
            flaps.tick(false, &mut always);
            ticks += 1;
        }
        assert!(ticks > 1 && ticks <= 47, "{ticks}");
        let right = Flaps::new(&Section { right: true, ..section(" 12 ") }, vec![]);
        assert_eq!(right.text.iter().collect::<String>(), "    12");
    }

    #[test]
    fn rows_join_only_when_they_are_as_wide() {
        let board = |facing: &str| format!("{ID}[down=false,facing={facing},up=false,waterlogged=false]");
        let wide = |cells: Vec<Pos>| move |pos: Pos| cells.contains(&pos).then(|| board("south"));
        let state = board("south");
        let two = column(&state, [0, 1, 0], wide(vec![[1, 1, 0], [0, 0, 0], [1, 0, 0]]));
        assert!(connects(&two, "down") && !connects(&two, "up"));
        let uneven = column(&state, [0, 1, 0], wide(vec![[0, 0, 0], [1, 0, 0]]));
        assert!(!connects(&uneven, "down"));
        // Its first block is at the top, where the letters begin.
        let grid = |pos: Pos| {
            let inside = (0..3).contains(&pos[0]) && (0..2).contains(&pos[1]) && pos[2] == 0;
            inside.then(|| with(&board("south"), "up", if pos[1] == 0 { "true" } else { "false" }))
        };
        assert_eq!(controller(&grid([2, 0, 0]).unwrap(), [2, 0, 0], grid), Some([0, 1, 0]));
    }
}
