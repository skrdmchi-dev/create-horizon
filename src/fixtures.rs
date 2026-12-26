//! Small blocks that stand on their own: `AnalogLeverBlock`, `DeskBellBlock`, `PlacardBlock`,
//! `CuckooClockBlock` and `ItemHatchBlock`, with their block entities and renderers.
//!
//! What the game asks at any time (a signal, what falls out) is in `Redstone::fixtures`.
//!
//! Left out: filters in a placard, which match by item only.
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::belt_hooks::set_state;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::horizontal_angle;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of, looks_from};
use crate::persistence::{child, int, put, put_int};
use crate::redstone::redstone;
use crate::replace_prop_in_state_str as with;
use crate::steam_hooks::vertical_angle;
use crate::tunnels::add;
use crate::{dims, dir_from_api, state};

pub const LEVER: &str = "create:analog_lever";
pub const BELL: &str = "create:desk_bell";
pub const PLACARD: &str = "create:placard";
pub const CLOCK: &str = "create:cuckoo_clock";
pub const HATCH: &str = "create:item_hatch";
pub const SURPRISE_CLOCK: &str = "create:mysterious_cuckoo_clock";
const ALL: [&str; 5] = [LEVER, BELL, PLACARD, CLOCK, SURPRISE_CLOCK];

pub const MODELS: [&str; 10] = [
    "create:block/analog_lever/handle",
    "create:block/analog_lever/indicator",
    "create:block/desk_bell/plunger",
    "create:block/desk_bell/bell",
    "create:block/cuckoo_clock/hour_hand",
    "create:block/cuckoo_clock/minute_hand",
    "create:block/cuckoo_clock/left_door",
    "create:block/cuckoo_clock/right_door",
    "create:block/cuckoo_clock/pig",
    "create:block/cuckoo_clock/creeper",
];

pub fn is_clock(id: &str) -> bool {
    id == CLOCK || id == SURPRISE_CLOCK
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

/// What is known of a block without its block entity.
#[derive(Clone, Debug)]
pub struct Fixture {
    /// An Analog Lever's signal.
    power: i32,
    /// A Placard's item.
    held: Option<ItemStack>,
    connected: Dir,
}

/// The fixtures of a level.
#[derive(Default)]
pub struct Fixtures {
    known: BTreeMap<Pos, Fixture>,
    gone: Vec<(Pos, Fixture)>,
}

impl Fixtures {
    pub const fn new() -> Self {
        Self { known: BTreeMap::new(), gone: Vec::new() }
    }
}

/// `getConnectedDirection`: away from what it is attached to.
fn connected(state: &str) -> Dir {
    let facing = prop(state, "facing").and_then(dir).unwrap_or(Dir::Up);
    match prop(state, "face") {
        Some("floor") => Dir::Up,
        Some("ceiling") => Dir::Down,
        _ => facing,
    }
}

fn powered(state: &str) -> bool {
    prop(state, "powered") == Some("true")
}

/// `updateNeighborsAt` for the block and for what it is attached to.
fn tell_around(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, connected: Dir) {
    for at in [pos, add(pos, connected.opposite().vector())] {
        if let Some(state) = level.block_state(&*host, at) {
            let _ = level.update_neighbors(host, at, state, NeighbourUpdate::Neighbours);
        }
    }
}

/// What is left to do for the ones that are gone.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    // `ItemHatchBlock.tick`
    let mut close = Vec::new();
    for (pos, watcher) in &mut redstone().watchers {
        if matches!(watcher.kind, crate::observers::Kind::Hatch)
            && let Some(left) = &mut watcher.scheduled
        {
            *left = left.saturating_sub(1);
            if *left == 0 {
                watcher.scheduled = None;
                close.push(*pos);
            }
        }
    }
    for pos in close {
        if let Some(text) = crate::belt_hooks::block_string(&*host, level, pos).filter(|t| id_of(t) == HATCH) {
            set_state(host, level, pos, &with(&text, "open", "false"));
        }
    }
    let gone = std::mem::take(&mut redstone().fixtures.gone);
    for (pos, fixture) in gone {
        if let Some(stack) = fixture.held {
            // `popResource`
            let at: [f64; 3] = std::array::from_fn(|i| {
                let off = if i == 1 { -0.125 } else { 0.0 };
                f64::from(pos[i]) + 0.5 + (crate::package_entity::unit() - 0.5) * 0.5 + off
            });
            let _ = level.spawn_item(host, at[0], at[1], at[2], stack, 10);
        }
        tell_around(host, level, pos, fixture.connected);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    Lever { back: bool },
    Bell,
    Placard,
    /// The hand, or everything but the hotbar.
    Hatch { all: bool },
}

pub fn classify(state: &str, held: Option<&str>, sneaking: bool) -> Option<Click> {
    let empty = held.is_none_or(|h| h == "minecraft:air");
    match id_of(state) {
        // A sneaking player with something in hand uses that instead.
        LEVER if !sneaking || empty => Some(Click::Lever { back: sneaking }),
        BELL if !sneaking || empty => Some(Click::Bell),
        PLACARD if !sneaking && !empty => Some(Click::Placard),
        HATCH if !sneaking || held != Some("create:wrench") => Some(Click::Hatch { all: sneaking }),
        _ => None,
    }
}

/// `addParticles`, as the clicking player sees them.
pub fn click_client(host: &mut dyn ClientHost, pos: Pos, state: &str, click: Click) {
    if matches!(click, Click::Lever { .. }) {
        lever_dust(host, pos, state, 1.0);
    }
}

fn dust(host: &mut dyn ClientHost, rgb: [f32; 3], size: f32, at: [f64; 3]) {
    if let Some(key) = state().lock().ok().and_then(|st| st.dust_particle_key) {
        host.add_particle(&ParticleOptions::dust(key, rgb, size), at, [0.0; 3]);
    }
}

fn lever_dust(host: &mut dyn ClientHost, pos: Pos, state: &str, size: f32) {
    let facing = prop(state, "facing").and_then(dir).unwrap_or(Dir::North).opposite().vector();
    let down = connected(state).opposite().vector();
    let at = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + 0.1 * f64::from(facing[i]) + 0.2 * f64::from(down[i]));
    dust(host, [1.0, 0.0, 0.0], size, at);
}

/// `ItemHatchBlock.useItemOn`
fn deposit(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: u128, all: bool) {
    let Some(who) = host.player(player) else { return };
    let Some(watcher) = redstone().watchers.get(&pos).cloned() else { return };
    let hand = who.selected_slot(&*host).map_or(0, |s| s as u32);
    let into = add(pos, prop(text, "facing").and_then(dir).unwrap_or(Dir::North).vector());
    let mut inserted = false;
    for (slot, stack) in who.inventory_slots(&*host).unwrap_or_default() {
        let wanted = if all { (9..36).contains(&slot) } else { slot == hand };
        let id = crate::package_entity::item_id(&*host, stack.item()).unwrap_or_default();
        // `canFitInsideContainerItems`
        if !wanted || id.ends_with("shulker_box") || !watcher.passes(&*host, &stack) {
            continue;
        }
        let Some(stack) = crate::belt_hooks::to_stack(&*host, &stack) else { continue };
        let left = {
            let Ok(mut st) = state().lock() else { return };
            let crate::CreateState { storage, belts, item_names, .. } = &mut *st;
            let target = crate::funnel_hooks::Target::whole(host, level, storage, Some(belts), item_names, into);
            let Some(mut target) = target else { return };
            let left = crate::funnels::insert_stacked(&mut target, &stack, false);
            target.finish();
            left
        };
        if left.count < stack.count {
            inserted = true;
            let rest = (left.count > 0).then(|| crate::belt_hooks::to_item(&left)).flatten();
            let _ = who.set_inventory_slot(host, slot, rest);
        }
    }
    if !inserted {
        return;
    }
    let middle = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, "create:item_hatch", middle, SoundSource::Blocks, 1.0, 1.0);
    set_state(host, level, pos, &with(text, "open", "true"));
    if let Some(watcher) = redstone().watchers.get_mut(&pos) {
        watcher.scheduled = watcher.scheduled.or(Some(10));
    }
    let key = if all { "create.item_hatch.deposit_inventory" } else { "create.item_hatch.deposit_item" };
    let _ = who.action_bar(host, Text::translate(key, Vec::new()));
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: u128, click: Click) {
    if let Click::Hatch { all } = click {
        return deposit(host, level, pos, text, player, all);
    }
    let Some(entity) = host.block_entity(level, pos) else { return };
    let mut data = entity.data(&*host).unwrap_or_default();
    let middle = pos.map(|v| f64::from(v) + 0.5);
    let out = connected(text);
    match click {
        Click::Lever { back } => {
            let old = int(&data, "State").unwrap_or(0);
            let new = (old + if back { -1 } else { 1 }).clamp(0, 15);
            put_int(&mut data, "State", new);
            if new != old {
                put_int(&mut data, "ChangeTimer", 15);
            }
            remember(pos, text, &data, None);
            let _ = entity.replace_data(host, data);
            let pitch = 0.25 + ((new + 5) as f32 / 15.0) * 0.5;
            let _ = level.play_sound(host, "minecraft:block.lever.click", middle, SoundSource::Blocks, 0.2, pitch);
        }
        Click::Bell => {
            let _ = level.play_sound(host, "create:desk_bell", middle, SoundSource::Blocks, 1.0, 1.0);
            put_int(&mut data, "Timer", 20);
            let rung = int(&data, "Rung").unwrap_or(0).wrapping_add(1);
            put_int(&mut data, "Rung", rung);
            set_state(host, level, pos, &with(text, "powered", "true"));
            tell_around(host, level, pos, out);
            if let Some(entity) = host.block_entity(level, pos) {
                let _ = entity.replace_data(host, data);
            }
        }
        Click::Hatch { .. } => {}
        Click::Placard => {
            let Some(who) = host.player(player) else { return };
            let Some((_, in_hand)) = crate::stock_hooks::hand_stack(&*host, who) else { return };
            let in_block = child(&data, "Item").and_then(|c| ItemStack::from_saved_nbt(&*host, c));
            let mut one = in_hand;
            if one.set_count(1).is_err() {
                return;
            }
            let Some(in_block) = in_block else {
                if who.may_build(&*host) != Some(true) {
                    return;
                }
                let Some(saved) = one.to_saved_nbt(&*host) else { return };
                put(&mut data, "Item", Tag::Compound(saved));
                remember(pos, text, &data, Some(one.clone()));
                let _ = entity.replace_data(host, data);
                let add = "minecraft:entity.item_frame.add_item";
                let _ = level.play_sound(host, add, middle, SoundSource::Blocks, 1.0, 1.0);
                let id = crate::package_entity::item_id(&*host, one.item()).unwrap_or_default();
                crate::consume_held_in_survival(host, player, &id);
                return;
            };
            if powered(text) {
                return;
            }
            let same = one.item() == in_block.item() && one.components() == in_block.components();
            let sound = if same { "create:confirm" } else { "create:deny" };
            let _ = level.play_sound(host, sound, middle, SoundSource::Blocks, 1.0, 1.0);
            if same {
                set_state(host, level, pos, &with(text, "powered", "true"));
                tell_around(host, level, pos, out);
                put_int(&mut data, "PoweredTicks", 19);
                if let Some(entity) = host.block_entity(level, pos) {
                    let _ = entity.replace_data(host, data);
                }
            }
        }
    }
}

/// `PlacardBlock.attack`: the item comes back. The block keeps being mined.
pub fn attacked(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: PlayerRef) {
    let Some(text) = level.block_state(&*host, pos).and_then(|s| host.block_state_string(s)) else { return };
    // In creative mode it breaks before it is attacked.
    if id_of(&text) != PLACARD || player.is_creative(&*host) != Some(false) {
        return;
    }
    let Some(entity) = host.block_entity(level, pos) else { return };
    let Some(mut data) = entity.data(&*host) else { return };
    let Some(stack) = child(&data, "Item").and_then(|c| ItemStack::from_saved_nbt(&*host, c)) else { return };
    data.remove(&"Item".into());
    remember(pos, &text, &data, None);
    let _ = entity.replace_data(host, data);
    let _ = player.give_stack(host, stack);
    let middle = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, "minecraft:entity.item_frame.remove_item", middle, SoundSource::Blocks, 1.0, 1.0);
}

fn remember(pos: Pos, text: &str, data: &Compound, held: Option<ItemStack>) {
    let power = int(data, "State").unwrap_or(0);
    redstone().fixtures.known.insert(pos, Fixture { power, held, connected: connected(text) });
}

/// The time on a clock: hours and minutes. Other dimensions have no day of their own.
fn time(day_time: i64, natural: bool) -> (i32, i32) {
    let day = (day_time * if natural { 1 } else { 24 }).rem_euclid(24000) as i32;
    ((day / 1000 + 6) % 24, (day % 1000) * 60 / 1000)
}

pub fn natural(host: &dyn Host, level: LevelRef) -> bool {
    level.dimension_type(host).is_none_or(|d| !matches!(d.id.as_str(), "minecraft:the_nether" | "minecraft:the_end"))
}

/// `TimeOfDayDisplaySource.provideLine` of a clock that runs.
pub fn clock_text(day_time: i64, half: bool, natural: bool, mut random: impl FnMut() -> f64) -> String {
    let (mut hours, minutes) = time(day_time, true);
    let mut minutes = minutes / 5 * 5;
    let suffix = match (half, hours > 11) {
        (false, _) => "",
        (_, true) => " pm",
        (_, false) => " am",
    };
    if half {
        hours = (hours + 11) % 12 + 1;
    }
    if !natural {
        (hours, minutes) = ((random() * 70.0) as i32 + 24, (random() * 40.0) as i32 + 60);
    }
    format!("{hours:>2}:{minutes:02}{suffix}")
}

/// `StopWatchDisplaySource.provideLine`
pub fn stop_watch(ticks: i64) -> String {
    let (hours, minutes, seconds) = (ticks / 72_000, ticks / 1200 % 60, ticks / 20 % 60);
    if hours == 0 { format!("{minutes:>2}:{seconds:02}") } else { format!("{hours:>2}:{minutes:02}:{seconds:02}") }
}

/// `CuckooClockBlockEntity.Animation`
#[derive(Clone, Copy, Debug, PartialEq)]
enum Show {
    Pig,
    Creeper,
    Surprise,
}

const SHOWS: [Show; 3] = [Show::Pig, Show::Creeper, Show::Surprise];

/// The clock of one block on the server: `None` while no animation runs.
type Ringing = Option<(Show, i32)>;

fn tick_clock(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, entity: BlockEntityRef) {
    let runs = state().lock().is_ok_and(|st| st.kinetics.nodes.get(&pos).is_some_and(|n| n.rpm != 0.0));
    if !runs || !natural(&*host, level) {
        return;
    }
    let (hours, minutes) = time(level.day_time(&*host).unwrap_or(0), true);
    let mut ringing: Ringing = state().lock().ok().and_then(|st| st.fixtures.ringing.get(&pos).copied());
    if let Some((show, value)) = &mut ringing {
        *value += 1;
        if *show == Show::Surprise && *value == 50 {
            if let Ok(mut st) = state().lock() {
                st.fixtures.ringing.remove(&pos);
            }
            let middle = pos.map(|v| f64::from(v) + 0.5);
            let air = host.block_state_id("minecraft:air");
            // `destroyBlock`, without drops.
            if let Some(air) = air {
                let _ = level.set_block(host, pos, air, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
            }
            let settings = ExplosionSettings {
                damage_type: Some("create:cuckoo_surprise".into()),
                ..ExplosionSettings::default()
            };
            let _ = level.explode(host, None, middle, 3.0, false, ExplosionInteraction::Block, settings);
            return;
        }
        if *value > 101 {
            ringing = None;
        }
    } else {
        let show = match (hours, minutes) {
            (12, 0..5) => Some(Show::Pig),
            (18, 32..36) => Some(Show::Creeper),
            _ => None,
        };
        if let Some(show) = show {
            let shown = if id_of(text) == SURPRISE_CLOCK { Show::Surprise } else { show };
            ringing = Some((shown, 0));
            let mut data = entity.data(&*host).unwrap_or_default();
            let rung = int(&data, "Rung").unwrap_or(0).wrapping_add(1);
            put_int(&mut data, "Rung", rung);
            put_int(&mut data, "Animation", shown as i32);
            let _ = entity.replace_data(host, data);
            if show == Show::Creeper {
                award_if_near(host, level, pos);
            }
        }
    }
    if let Ok(mut st) = state().lock() {
        match ringing {
            Some(now) => st.fixtures.ringing.insert(pos, now),
            None => st.fixtures.ringing.remove(&pos),
        };
    }
}

/// `awardIfNear(CUCKOO_CLOCK, 32)`: the owner, when close enough to see it.
fn award_if_near(host: &dyn ServerHost, level: LevelRef, pos: Pos) {
    let owner = state().lock().ok().and_then(|st| st.storage.owners.get(&pos).copied());
    let Some(entity) = owner.and_then(|o| host.player(o)).map(|p| p.entity()) else { return };
    let Some(at) = entity.position(host).filter(|_| entity.level(host) == Some(level)) else { return };
    let away: f64 = (0..3).map(|i| (at[i] - f64::from(pos[i]) - 0.5).powi(2)).sum();
    if away < 32.0 * 32.0
        && let Ok(mut st) = state().lock()
    {
        crate::advancements::award(&mut st, pos, "cuckoo_clock");
    }
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// What moves on a block: a tick ago, and now.
#[derive(Clone, Debug)]
pub struct Moving {
    /// The lever's angle, the bell's swing, or how far a clock's animation is.
    main: [f32; 2],
    hands: [[f32; 2]; 2],
    show: Option<Show>,
    /// The clock rang. Create leaves it silent from then on.
    rang: bool,
    rung: i32,
    offset: f32,
}

#[derive(Default)]
pub struct Client {
    pub moving: HashMap<Pos, Moving>,
    ringing: HashMap<Pos, (Show, i32)>,
    ticks: u32,
}

/// The models, in the order of `MODELS`.
static PARTS: Mutex<[Option<ModelRef>; 10]> = Mutex::new([None; 10]);

pub fn resolve(get: impl Fn(&str) -> Option<ModelRef>) {
    if let Ok(mut parts) = PARTS.lock() {
        *parts = MODELS.map(get);
    }
}

/// Once a tick: `AnimationTickHolder`.
pub fn client_tick() {
    if let Ok(mut st) = state().lock() {
        st.fixtures.ticks = st.fixtures.ticks.wrapping_add(1);
    }
}

/// `getShortestAngleDiff`
fn turn_to(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

pub fn play(host: &dyn ClientHost, pos: Pos, sound: &str, volume: f32, pitch: f32) {
    let at = pos.map(|v| f64::from(v) + 0.5);
    let _ = host.play_local_sound(&SoundPlay::at(sound, SoundSource::Blocks, at).with_volume(volume).with_pitch(pitch), 0);
}

const HAT: &str = "minecraft:block.note_block.hat";

/// How far the doors are open: `CuckooClockRenderer`'s angle.
fn door_angle(value: f32, surprise: bool) -> f32 {
    let step = if surprise { 3 } else { 15 };
    let mut angle = 0.0;
    for phase in (30..=60).step_by(step as usize) {
        let local = value - phase as f32;
        if local < (-step / 3) as f32 {
            continue;
        } else if local < 0.0 {
            angle = (value - (phase - 5) as f32) / 5.0 * 135.0;
        } else if local < (step / 3) as f32 {
            angle = 135.0;
        } else if local < (2 * step / 3) as f32 {
            angle = 135.0 - (value - (phase + 5) as f32) / 5.0 * 135.0;
        }
    }
    angle
}

/// What a clock plays on tick `value` of its animation: sound, volume and pitch.
fn clock_sounds(show: Show, value: i32) -> Vec<(&'static str, f32, f32)> {
    let mut all = Vec::new();
    let chime = "minecraft:block.note_block.chime";
    match value {
        1 => all.push((chime, 2.0, 0.5)),
        21 => all.push((chime, 2.0, 0.793_701)),
        40 if show == Show::Surprise => all.push(("minecraft:entity.tnt.primed", 1.0, 1.0)),
        _ => {}
    }
    let step = if show == Show::Surprise { 3 } else { 15 };
    for phase in (30..=60).step_by(step as usize) {
        if value == phase - step / 3 {
            all.push(("minecraft:block.chest.open", 1.0 / 16.0, 2.0));
        }
        if value == phase {
            all.push(match show {
                Show::Pig => ("minecraft:entity.pig.ambient", 0.25, 1.0),
                _ => ("minecraft:entity.creeper.hurt", 0.25, 3.0),
            });
        }
        if value == phase + step / 3 {
            all.push(("minecraft:block.chest.close", 1.0 / 16.0, 2.0));
        }
    }
    all
}

/// `Color.mixColors`
fn mix(a: u32, b: u32, t: f32) -> u32 {
    let part = |shift: u32| {
        let of = |c: u32| (c >> shift & 0xFF) as f32;
        ((of(a) + (of(b) - of(a)) * t) as u32) << shift
    };
    part(16) | part(8) | part(0)
}

fn draw_part(draw: &mut dyn BlockEntityDrawContext, part: usize, color: u32) {
    if let Some(model) = PARTS.lock().ok().and_then(|p| p[part]) {
        let _ = draw.terrain_model_colored(model, TerrainModelOptions::default(), color);
    }
}

const WHITE: u32 = 0xFFFF_FFFF;
const X: [f32; 3] = [1.0, 0.0, 0.0];
const Y: [f32; 3] = [0.0, 1.0, 0.0];
const Z: [f32; 3] = [0.0, 0.0, 1.0];

// ---------------------------------------------------------------------------------------------
// The blocks
// ---------------------------------------------------------------------------------------------

pub fn register(registrar: &mut dyn Registrar) {
    for ids in [&[LEVER][..], &[BELL], &[PLACARD], &[CLOCK, SURPRISE_CLOCK]] {
        let kind = registrar.block_entity_type(ids[0]).blocks(ids).build();
        let _ = registrar.block_entity_part(&kind, FixturePart);
    }
    let hatch = registrar.block_key(HATCH);
    registrar.attach_block_part(hatch, "create_hatch", Arc::new(HatchPart));
    let part: Arc<dyn BlockPart> = Arc::new(SignalPart);
    for id in [LEVER, BELL, PLACARD] {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_fixture_signal", Arc::clone(&part));
    }
}

/// `ItemHatchBlock.getStateForPlacement`
struct HatchPart;

impl BlockPart for HatchPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let face = dir_from_api(event.context.face);
        if face.axis() == Axis::Y {
            return Some(None);
        }
        let states = level.block_states();
        let at = event.context.pos;
        let state = event.state.with(&states, "facing", face.opposite().name()).ok()?;
        Some(state.with(&states, "waterlogged", wet(level, [at.x, at.y, at.z])).ok())
    }
}

/// `ProperWaterloggedBlock.withWater`
pub fn wet(level: &dyn LevelHost, pos: Pos) -> &'static str {
    let there = level.block_state(pos).and_then(|s| level.state_string(s));
    if there.is_some_and(|s| s.starts_with("minecraft:water[level=0")) { "true" } else { "false" }
}

/// The signals of all three, and what holds a lever or a placard.
struct SignalPart;

fn api(side: Dir) -> BlockFace {
    match side {
        Dir::Up => BlockFace::Up,
        Dir::Down => BlockFace::Down,
        Dir::North => BlockFace::North,
        Dir::South => BlockFace::South,
        Dir::West => BlockFace::West,
        Dir::East => BlockFace::East,
    }
}

/// `canAttach` of a lever, `canAttachLenient` of a placard, against the block on that side.
fn holds(level: &dyn LevelHost, id: &str, pos: Pos, side: Dir) -> bool {
    let on = add(pos, side.vector());
    if id == PLACARD {
        level.collision_shape(on).is_some_and(|boxes| !boxes.is_empty())
    } else {
        level.face_sturdy(on, api(side.opposite()), SupportType::Full).unwrap_or(false)
    }
}

impl BlockPart for SignalPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::CanSurvive),
            Some(HookId::UpdateShape),
            Some(HookId::BlockSignal),
            Some(HookId::IsSignalSource),
            Some(HookId::ShouldRedstoneWireConnectTo),
            Some(HookId::AffectNeighborsAfterRemoval),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let id = level.state_string(event.state).map(|s| id_of(&s).to_owned())?;
        let at = event.context.pos;
        let pos = [at.x, at.y, at.z];
        let states = level.block_states();
        let wet = wet(level, pos);
        let clicked = dir_from_api(event.context.face);
        if id == BELL {
            let state = event.state.with(&states, "facing", clicked.name()).ok()?;
            return Some(state.with(&states, "waterlogged", wet).ok());
        }
        let PlacementSource::Player { yaw, pitch, .. } = event.context.source else { return None };
        let looks = looks_from(yaw, pitch, (!event.context.replace_clicked).then_some(clicked));
        let Some(to) = looks.into_iter().find(|side| holds(level, &id, pos, *side)) else { return Some(None) };
        let ahead = crate::horizontal_from_yaw(yaw);
        let (face, facing) = match to {
            Dir::Up => ("ceiling", ahead),
            Dir::Down if id == PLACARD => ("floor", ahead.opposite()),
            Dir::Down => ("floor", ahead),
            side => ("wall", side.opposite()),
        };
        let mut state = event.state.with(&states, "face", face).ok()?;
        state = state.with(&states, "facing", facing.name()).ok()?;
        if id == PLACARD {
            state = state.with(&states, "waterlogged", wet).ok()?;
        }
        Some(Some(state))
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let text = level.state_string(event.state)?;
        let id = id_of(&text);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        Some(id == BELL || holds(level, id, pos, connected(&text).opposite()))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let id = id_of(&text);
        let to = connected(&text).opposite();
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let loose = id != BELL && dir_from_api(event.direction) == to && !holds(&*level, id, pos, to);
        loose.then(|| level.block_state_id("minecraft:air"))?
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        event.signal = 0;
        let _in = dims::enter(event.dimension);
        let Some(text) = level.state_string(event.state).filter(|_| dims::runs()) else { return };
        if event.direct && dir_from_api(event.face).opposite() != connected(&text) {
            return;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        event.signal = match prop(&text, "powered") {
            Some(on) => if on == "true" { 15 } else { 0 },
            None => redstone().fixtures.known.get(&pos).map_or(0, |f| f.power),
        };
    }

    fn is_signal_source(&self, _: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        event.source = true;
    }

    fn should_redstone_wire_connect_to(&self, _: &dyn LevelHost, event: &mut ShouldRedstoneWireConnectToEvent) {
        event.connected = event.direction.is_some();
    }

    fn affect_neighbors_after_removal(&self, level: &dyn LevelHost, event: &mut AffectNeighborsAfterRemovalEvent<'_>) {
        let _in = dims::enter(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let now = level.block_state(pos).and_then(|b| level.state_string(b)).unwrap_or_default();
        let Some(text) = level.state_string(event.state).filter(|t| id_of(t) != id_of(&now)) else { return };
        if event.moved {
            return;
        }
        let mut r = redstone();
        let fixture = r.fixtures.known.remove(&pos);
        let fixture = fixture.unwrap_or(Fixture { power: 0, held: None, connected: connected(&text) });
        if powered(&text) || fixture.power > 0 || fixture.held.is_some() {
            r.fixtures.gone.push((pos, fixture));
        }
    }
}

struct FixturePart;

impl BlockPart for FixturePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[]
    }
}

impl BlockEntityPart for FixturePart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntityUpdateTag),
            Some(HookId::BlockEntitySubmit),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= ALL.contains(&event.block);
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= ALL.contains(&event.block);
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }

    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let (Some(level), Some(pos)) = (entity.level(&*host), entity.position(&*host)) else { return };
        let _in = dims::at(&*host);
        let Some(text) = level.block_state(&*host, pos).and_then(|s| host.block_state_string(s)) else { return };
        let id = id_of(&text);
        if is_clock(id) {
            return tick_clock(host, level, pos, &text, entity);
        }
        if !ALL.contains(&id) {
            return;
        }
        let known = redstone().fixtures.known.contains_key(&pos);
        let timer = match id {
            LEVER => "ChangeTimer",
            BELL => "Timer",
            _ => "PoweredTicks",
        };
        let Some(mut data) = entity.data(&*host) else { return };
        if !known {
            let held = child(&data, "Item").and_then(|c| ItemStack::from_saved_nbt(&*host, c));
            remember(pos, &text, &data, held);
        }
        let left = int(&data, timer).unwrap_or(0);
        if left <= 0 {
            return;
        }
        put_int(&mut data, timer, left - 1);
        let _ = entity.replace_data(host, data);
        if left == 1 {
            if powered(&text) {
                set_state(host, level, pos, &with(&text, "powered", "false"));
            }
            tell_around(host, level, pos, connected(&text));
        }
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let _in = dims::at(&*host);
        let pos = event.pos;
        let data = event.entity.data_view().nbt();
        let Some(text) = host.block_state_string(event.state) else { return };
        let id = id_of(&text);
        let power = int(data, "State").unwrap_or(0);
        // A placard shines when its time goes up.
        let rung = int(data, if id == PLACARD { "PoweredTicks" } else { "Rung" }).unwrap_or(0);
        let mut random = {
            let mut seed = (f64::to_bits(crate::package_entity::unit())) | 1;
            move || {
                seed = seed.wrapping_mul(0x5851_F42D_4C95_7F2D).wrapping_add(0x1405_7B7E_F767_814F);
                (seed >> 40) as f32 / (1u64 << 24) as f32
            }
        };
        let now = host.client_session().client_level().map(|level| {
            let natural = natural(&*host, level);
            (natural, time(level.day_time(&*host).unwrap_or(0), natural))
        });
        let mut sounds = Vec::new();
        let mut smoke = false;
        let mut shines = false;
        {
            let Ok(mut st) = state().lock() else { return };
            let ticks = st.fixtures.ticks;
            let runs = st.kinetics.nodes.get(&pos).is_some_and(|n| n.rpm != 0.0);
            let new = Moving {
                main: [power as f32; 2],
                hands: [[0.0; 2]; 2],
                show: None,
                rang: false,
                rung,
                offset: 0.0,
            };
            let moving = st.fixtures.moving.entry(pos).or_insert(new);
            let before = std::mem::replace(&mut moving.rung, rung);
            let [_, main] = moving.main;
            moving.main[0] = main;
            match id {
                LEVER => moving.main[1] = main + (power as f32 - main) * 0.2,
                BELL => {
                    moving.main[1] = (main - 0.05).max(0.0);
                    if before != rung {
                        moving.main = [1.0; 2];
                        moving.offset = random() * std::f32::consts::TAU;
                    }
                }
                PLACARD => shines = rung > before,
                _ => {
                    if before != rung {
                        let show = int(data, "Animation").and_then(|i| SHOWS.get(i as usize).copied());
                        (moving.show, moving.main, moving.rang) = (show, [0.0; 2], true);
                    }
                    for hand in &mut moving.hands {
                        hand[0] = hand[1];
                    }
                    if let Some((natural, (hours, minutes))) = now.filter(|_| runs) {
                        let to = [(30 * (hours % 12)) as f32, (6 * minutes) as f32];
                        for (hand, to) in moving.hands.iter_mut().zip(to) {
                            hand[1] += turn_to(hand[1], to) * 0.2;
                        }
                        let every = if natural { 16 } else { 3 };
                        if let Some(show) = moving.show {
                            let value = moving.main[1] as i32;
                            moving.main[1] += 1.0;
                            sounds = clock_sounds(show, value);
                            smoke = value > 30 && show == Show::Surprise;
                            if value > 100 {
                                moving.show = None;
                            }
                        } else if !moving.rang && ticks.is_multiple_of(every) {
                            let pitch = if ticks.is_multiple_of(2 * every) { 2.0 } else { 1.5 };
                            sounds.push((HAT, 1.0 / 16.0, pitch));
                        }
                    }
                }
            }
        }
        for (sound, volume, pitch) in sounds {
            play(&*host, pos, sound, volume, pitch);
        }
        if smoke {
            let at = pos.map(|v| f64::from(v) + 0.5 + f64::from(random() - 0.5));
            let puff = state().lock().ok().and_then(|st| st.fan_particles.as_ref().map(|p| p.large_smoke()));
            if let Some(puff) = puff {
                host.add_particle(&puff, at, [0.0; 3]);
            }
        }
        // `animateTick`: the game asks for some blocks around the player only.
        if id == LEVER && power != 0 && random() < 0.25 && random() < ANIMATED {
            lever_dust(host, pos, &text, 0.5);
        }
        if shines {
            shine(host, pos, connected(&text), random);
        }
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let Some(text) = host.block_state_string(event.state) else { return };
        let _in = dims::at(host);
        let draw = &mut *event.draw;
        let partial = draw.partial();
        let id = id_of(&text);
        let facing = prop(&text, "facing").and_then(dir).unwrap_or(Dir::North);
        if id == PLACARD {
            return draw_placard(host, draw, &text, facing, event.entity.data_view().nbt());
        }
        let Some(moving) = state().lock().ok().and_then(|st| st.fixtures.moving.get(&event.pos).cloned()) else {
            return;
        };
        let between = |[was, now]: [f32; 2]| was + (now - was) * partial;
        let value = between(moving.main);
        match id {
            LEVER => {
                let tilt = match prop(&text, "face") {
                    Some("wall") => 90.0,
                    Some("ceiling") => 180.0,
                    _ => 0.0,
                };
                draw.rotate_about(Y, horizontal_angle(facing), [0.5; 3]);
                draw.rotate_about(X, tilt, [0.5; 3]);
                draw_part(draw, 1, 0xFF00_0000 | mix(0x2C0300, 0xCD0000, value / 15.0));
                draw.rotate_about(X, value / 15.0 * 90.0, [0.5, 1.0 / 16.0, 0.5]);
                draw_part(draw, 0, WHITE);
            }
            BELL => {
                if value < 0.004 && !powered(&text) {
                    return;
                }
                let press = 1.0 - 4.0 * ((value - 0.5).max(0.0) - 0.5).powi(2);
                let swing = value.powf(1.25) * 8.0;
                let turn = value * std::f32::consts::PI * 4.0 + moving.offset;
                draw.rotate_about(Y, horizontal_angle(facing), [0.5; 3]);
                draw.rotate_about(X, vertical_angle(facing) + 90.0, [0.5; 3]);
                draw.push();
                draw.translate([0.0, press * -0.75 / 16.0, 0.0]);
                draw_part(draw, 2, WHITE);
                draw.pop();
                draw.rotate_about(X, swing * turn.sin(), [0.5; 3]);
                draw.rotate_about(Z, swing * turn.cos(), [0.5; 3]);
                draw.translate([0.5; 3]);
                draw.scale([0.995; 3]);
                draw.translate([-0.5; 3]);
                draw_part(draw, 3, WHITE);
            }
            _ => {
                draw.rotate_about(Y, horizontal_angle(facing.clockwise(Axis::Y).opposite()), [0.5; 3]);
                for (hand, part) in moving.hands.into_iter().zip([4, 5]) {
                    draw.push();
                    draw.rotate_about(X, between(hand), [2.0 / 16.0, 6.0 / 16.0, 0.5]);
                    draw_part(draw, part, WHITE);
                    draw.pop();
                }
                let angle = moving.show.map_or(0.0, |show| door_angle(value, show == Show::Surprise));
                for (part, z, turned) in [(6, 6.0, -angle), (7, 10.0, angle)] {
                    draw.push();
                    draw.rotate_about(Y, turned, [2.0 / 16.0, 0.0, z / 16.0]);
                    draw_part(draw, part, WHITE);
                    draw.pop();
                }
                if let Some(show) = moving.show {
                    draw.translate([-(angle / 135.0) / 2.0 + 10.0 / 16.0, 0.0, 0.0]);
                    draw_part(draw, if show == Show::Pig { 8 } else { 9 }, WHITE);
                }
            }
        }
    }
}

/// `animateTick` reaches a block this often, right beside the player: 667 tries in 32 blocks each way
/// and 667 in 16.
const ANIMATED: f32 = 667.0 / 32_768.0 + 667.0 / 262_144.0;

/// `PlacardBlockEntity.spawnParticles`
fn shine(host: &mut dyn ClientHost, pos: Pos, out: Dir, mut random: impl FnMut() -> f32) {
    let normal = out.vector();
    for _ in 0..10 {
        let mut v: [f64; 3] = std::array::from_fn(|i| {
            let r = f64::from(random() - 0.5);
            if normal[i] == 0 { r } else { 0.0 }
        });
        let length = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-4);
        for i in 0..3 {
            v[i] = v[i] / length * 0.45 - 0.45 * f64::from(normal[i]) + f64::from(pos[i]) + 0.5;
        }
        dust(host, [1.0, 0.2, 0.0], 1.0, v);
    }
}

fn draw_placard(host: &dyn ClientHost, draw: &mut dyn BlockEntityDrawContext, text: &str, facing: Dir, data: &Compound) {
    let Some(stack) = child(data, "Item").and_then(|c| ItemStack::from_saved_nbt(host, c)) else { return };
    let id = crate::package_entity::item_id(host, stack.item()).unwrap_or_default();
    let block = state().lock().is_ok_and(|st| st.models.solid_item(&id));
    let (turn, tilt) = match prop(text, "face") {
        Some("ceiling") => (180.0, -90.0),
        Some("floor") => (0.0, 90.0),
        _ => (0.0, 0.0),
    };
    draw.rotate_about(Y, turn + 180.0 + horizontal_angle(facing), [0.5; 3]);
    draw.rotate_about(X, tilt, [0.5; 3]);
    draw.translate([0.5, 0.5, 0.5 + 4.5 / 16.0]);
    draw.scale([if block { 0.5 } else { 0.375 }; 3]);
    if let Some(display) = ItemDisplayContext::from_name("fixed") {
        draw.item(&stack, display, None, 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_day_starts_at_six() {
        assert_eq!(time(0, true), (6, 0));
        assert_eq!(time(6000, true), (12, 0));
        assert_eq!(time(12_540, true), (18, 32));
        assert_eq!(time(24_000 + 18_000, true), (0, 0));
        assert_eq!(time(250, false), (12, 0));
    }

    #[test]
    fn boards_show_the_time() {
        let text = |t, half| clock_text(t, half, true, || 0.0);
        assert_eq!(text(0, true), " 6:00 am");
        assert_eq!(text(6000, true), "12:00 pm");
        assert_eq!(text(18_000, true), "12:00 am");
        assert_eq!(text(12_700, false), "18:40");
        assert_eq!(clock_text(0, false, false, || 0.5), "59:80");
        assert_eq!(stop_watch(1300), " 1:05");
        assert_eq!(stop_watch(72_000 + 1200), " 1:01:00");
    }

    #[test]
    fn the_doors_open_three_times() {
        assert_eq!(door_angle(20.0, false), 0.0);
        assert!((door_angle(27.5, false) - 67.5).abs() < 1e-3);
        for phase in [30.0, 45.0, 60.0] {
            assert_eq!(door_angle(phase + 2.0, false), 135.0);
            assert!((door_angle(phase + 7.5, false) - 67.5).abs() < 1e-3);
        }
        assert_eq!(door_angle(71.0, false), 0.0);
        let calls = (0..101).flat_map(|t| clock_sounds(Show::Pig, t)).filter(|s| s.0.contains("pig")).count();
        assert_eq!(calls, 3);
    }

    #[test]
    fn a_sneaking_hand_turns_the_lever_back() {
        let lever = "create:analog_lever[face=wall,facing=east]";
        assert_eq!(classify(lever, None, true), Some(Click::Lever { back: true }));
        assert_eq!(classify(lever, Some("minecraft:stone"), false), Some(Click::Lever { back: false }));
        assert_eq!(classify(lever, Some("minecraft:stone"), true), None);
        assert_eq!(connected(lever), Dir::East);
        assert_eq!(connected("create:placard[face=ceiling,facing=east]"), Dir::Down);
        assert_eq!(classify("create:placard[face=wall,facing=east]", None, false), None);
    }

    #[test]
    fn hands_take_the_short_way() {
        assert_eq!(turn_to(350.0, 10.0), 20.0);
        assert_eq!(turn_to(10.0, 350.0), -20.0);
        assert_eq!(mix(0x000000, 0xFF0000, 1.0), 0xFF0000);
    }
}
