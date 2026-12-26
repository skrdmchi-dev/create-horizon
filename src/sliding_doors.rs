//! `SlidingDoorBlock`, `SlidingDoorBlockEntity` and `SlidingDoorRenderer`: doors that slide aside, or
//! fold (andesite and copper).
//!
//! The game's own door does the placing, the two halves and what redstone does to one door. It can't
//! be kept from the latter, so what Create does differently is put right on the next tick: two doors
//! side by side act as one. A door put beside a signal starts shut, so that it slides open.
//!
//! Left out: doors that open where an elevator or a train stops, and clicking one on a structure.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::dims::{self, PerLevel};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::horizontal_angle;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of};
use crate::replace_prop_in_state_str as with;
use crate::tunnels::add;

const DOORS: [&str; 5] = [
    "create:andesite_door",
    "create:brass_door",
    "create:copper_door",
    "create:train_door",
    "create:framed_glass_door",
];

/// Left and right of each that folds.
pub const MODELS: [&str; 4] = [
    "create:block/andesite_door/fold_left",
    "create:block/andesite_door/fold_right",
    "create:block/copper_door/fold_left",
    "create:block/copper_door/fold_right",
];

static FOLDS: Mutex<[Option<ModelRef>; 4]> = Mutex::new([None; 4]);

pub fn resolve(get: impl Fn(&str) -> Option<ModelRef>) {
    if let Ok(mut folds) = FOLDS.lock() {
        *folds = MODELS.map(get);
    }
}

pub fn is(id: &str) -> bool {
    DOORS.contains(&id)
}

fn flag(text: &str, key: &str) -> bool {
    prop(text, key) == Some("true")
}

fn word(on: bool) -> &'static str {
    if on { "true" } else { "false" }
}

fn facing(text: &str) -> Dir {
    prop(text, "facing").and_then(dir).unwrap_or(Dir::North)
}

fn right_hinge(text: &str) -> bool {
    prop(text, "hinge") == Some("right")
}

fn lower_of(text: &str, pos: Pos) -> Pos {
    if prop(text, "half") == Some("upper") { add(pos, [0, -1, 0]) } else { pos }
}

/// Where the door that makes a pair with it would be.
fn beside(text: &str, pos: Pos) -> Pos {
    let right = facing(text).clockwise(Axis::Y);
    add(pos, if right_hinge(text) { right.opposite() } else { right }.vector())
}

/// `isDoubleDoor`, but for how far they are open.
fn pairs(text: &str, other: &str) -> bool {
    id_of(text) == id_of(other)
        && right_hinge(text) != right_hinge(other)
        && ["facing", "half"].iter().all(|k| prop(text, k) == prop(other, k))
}

fn opened(text: &str, open: bool) -> String {
    let text = with(text, "open", word(open));
    if open { with(&text, "visible", "false") } else { text }
}

/// As it is on a structure: `SlidingDoorMovementBehaviour` shuts what no elevator or station opens.
pub fn carried(text: &str) -> String {
    with(&with(text, "open", "false"), "visible", "true")
}

/// `LerpedFloat.chase` at 0.15 a tick.
fn step(value: f32, open: bool) -> f32 {
    let to = if open { 1.0 } else { 0.0 };
    value + (to - value).clamp(-0.15, 0.15)
}

/// The server's side of a door, by its lower half.
#[derive(Clone, Copy, Debug)]
struct Door {
    value: f32,
    /// `POWERED` as Create has it: also when only the door beside it gets a signal.
    powered: bool,
    /// The state as it was on the last tick.
    own: bool,
    open: bool,
}

/// What redstone makes of a door.
#[derive(Debug, PartialEq)]
struct Verdict {
    powered: bool,
    /// What it should be, unless it stays as it is.
    open: Option<bool>,
    sound: bool,
}

impl Door {
    fn new(text: &str, other: Option<&str>) -> Self {
        let (own, open) = (flag(text, "powered"), flag(text, "open"));
        let powered = own || open && other.is_some_and(|o| flag(o, "powered"));
        Self { value: if open { 1.0 } else { 0.0 }, powered, own, open }
    }

    /// `neighborChanged`, after the game has already opened or shut this one by its own signal.
    fn judge(&self, text: &str, own_signal: bool, other: Option<(&str, bool)>) -> Verdict {
        let open = flag(text, "open");
        let powered = own_signal || other.is_some_and(|(o, signal)| signal && flag(o, "open") == self.open);
        if powered != self.powered {
            // The game made the sound if it was the one to do it.
            return Verdict { powered, open: (open != powered).then_some(powered), sound: self.open != powered && open != powered };
        }
        let lost = self.own && !flag(text, "powered") && !open;
        Verdict { powered, open: (powered && lost).then_some(true), sound: false }
    }
}

static SERVER: PerLevel<Option<HashMap<Pos, Door>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);
/// Doors a neighbour of which has changed.
static ASKED: PerLevel<Option<HashSet<Pos>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

/// The client's: how far it is open, on the last tick and now, and `bridgeTicks`.
#[derive(Clone, Copy, Debug)]
struct Shown {
    value: [f32; 2],
    bridge: u8,
}

static CLIENT: PerLevel<Option<HashMap<Pos, Shown>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

pub fn forget_world() {
    *SERVER.lock() = None;
    *ASKED.lock() = None;
    *CLIENT.lock() = None;
}

/// Looks at the signals of the door there again, as `deferUpdate` does.
pub fn ask(pos: Pos) {
    ASKED.lock().get_or_insert_default().insert(pos);
}

fn read(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<String> {
    host.block_state_string(level.block_state(host, pos)?).filter(|t| is(id_of(t)))
}

/// Changes one half; the other follows through its shape.
fn write(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, all: bool) {
    let Some(state) = host.block_state_id(text) else { return };
    let flags = if all { BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS } else { BlockUpdateFlags::CLIENTS };
    let _ = level.set_block(host, pos, state, flags);
}

fn sound(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, open: bool, volume: f32, pitch: f32) {
    let sound = if open { "minecraft:block.iron_door.open" } else { "minecraft:block.iron_door.close" };
    let at = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
}

/// What sculk sensors hear.
fn event(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, open: bool) {
    let event = if open { "minecraft:block_open" } else { "minecraft:block_close" };
    let _ = level.game_event(host, event, pos.map(|v| f64::from(v) + 0.5), GameEventContext::default());
}

/// `playSound`'s pitch
fn pitch() -> f32 {
    crate::package_entity::unit() as f32 * 0.1 + 0.9
}

/// Whether a click opens or shuts it, rather than going to what is held.
pub fn classify(text: &str, held: Option<&str>, sneaking: bool) -> bool {
    is(id_of(text)) && !(sneaking && held.is_some())
}

/// `useWithoutItem`
pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str) {
    let pos = lower_of(text, pos);
    let Some(text) = read(&*host, level, pos) else { return };
    let was = flag(&text, "open");
    write(host, level, pos, &opened(&text, !was), false);
    event(host, level, pos, !was);
    let next = beside(&text, pos);
    let other = read(&*host, level, next).filter(|o| pairs(&text, o) && flag(o, "open") == was);
    if let Some(other) = other {
        write(host, level, next, &opened(&other, !was), false);
    }
    if !was {
        sound(host, level, pos, true, 1.0, pitch());
    }
}

/// `DoorBlock.getHinge`. `balance` is how many full blocks are on the right less those on the left, by
/// both halves; `doors` whether the lower half of a door is on the left and on the right; `click`
/// where in the block it was clicked, by x and z.
fn hinge(ahead: Dir, balance: i32, doors: [bool; 2], click: [f64; 2]) -> &'static str {
    let [left, right] = doors;
    if !(!left || right) || balance > 0 {
        return "right";
    }
    if !(!right || left) || balance < 0 {
        return "left";
    }
    let ([x, _, z], [click_x, click_z]) = (ahead.vector(), click);
    let on_left = (x >= 0 || click_z >= 0.5) && (x <= 0 || click_z <= 0.5) && (z >= 0 || click_x <= 0.5) && (z <= 0 || click_x >= 0.5);
    if on_left { "left" } else { "right" }
}

/// `getStateForPlacement` where there is a signal: it is put there shut, and slides open. None
/// leaves it to the game.
fn placed(level: &dyn LevelHost, event: &StateForPlacementEvent<'_>) -> Option<BlockState> {
    let context = event.context;
    let PlacementSource::Player { yaw, .. } = context.source else { return None };
    let pos = [context.pos.x, context.pos.y, context.pos.z];
    let up = [0, 1, 0];
    let signal = |at: Pos| level.try_has_neighbor_signal(at) == Some(true);
    if !signal(pos) && !signal(add(pos, up)) || !level.block_states().replaceable(level.block_state(add(pos, up))?)? {
        return None;
    }
    let ahead = crate::horizontal_from_yaw(yaw);
    let right = ahead.clockwise(Axis::Y);
    let sides = [right.opposite(), right].map(|d| add(pos, d.vector()));
    let full = |at: Pos| i32::from(level.collision_shape(at).is_some_and(|s| s == [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]));
    let [left_full, right_full] = sides.map(|at| full(at) + full(add(at, up)));
    let doors = sides.map(|at| {
        level.block_state(at).is_some_and(|s| {
            level.state_property(s, "half") == Some("lower") && level.state_property(s, "hinge").is_some()
        })
    });
    let click = [context.hit[0] - f64::from(pos[0]), context.hit[2] - f64::from(pos[2])];
    let state = level.state_with_property(event.state, "facing", ahead.name())?;
    level.state_with_property(state, "hinge", hinge(ahead, right_full - left_full, doors, click))
}

/// `ServerExplosion.calculateExplodedPositions` of a wind burst: the blocks its rays reach. Only what
/// `stops` it takes strength off them. `unit` is a random number from 0 to 1.
fn reached(center: [f64; 3], radius: f32, stops: impl Fn(Pos) -> bool, unit: impl Fn() -> f64) -> HashSet<Pos> {
    let mut found = HashSet::new();
    let edge = |v: i32| v == 0 || v == 15;
    for [x, y, z] in (0..16).flat_map(|x| (0..16).flat_map(move |y| (0..16).map(move |z| [x, y, z]))) {
        if !edge(x) && !edge(y) && !edge(z) {
            continue;
        }
        let way = [x, y, z].map(|v| f64::from(v) / 15.0 * 2.0 - 1.0);
        let length = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        let mut power = f64::from(radius) * (0.7 + unit() * 0.6);
        let mut at = center;
        while power > 0.0 {
            let pos = at.map(|v| v.floor() as i32);
            if stops(pos) {
                break;
            }
            found.insert(pos);
            for (a, w) in at.iter_mut().zip(way) {
                *a += w / length * 0.3;
            }
            power -= 0.225;
        }
    }
    found
}

/// `DoorBlock.onExplosionHit`. The game tells mods of a wind burst, but not which blocks it reaches.
pub fn wind_bursts(host: &mut dyn ServerHost, level: LevelRef, explosion: &ExplosionStart<'_>) {
    if !matches!(explosion.interaction, BlockInteraction::TriggerBlock) {
        return;
    }
    // `ServerExplosion.canTriggerBlocks`: a Breeze's asks the game rule. Its charge is mostly gone from
    // the world by now, and only its burst is exactly this large (a Wind Charge 1.2, a mace 3.5, Wind
    // Charged a random 3 to 5).
    let source = explosion.source.and_then(|id| host.entity(id)).and_then(|e| e.kind(&*host));
    let breeze = source.map_or(explosion.radius == 3.0, |k| k.id(&*host) == "minecraft:breeze_wind_charge");
    if breeze && matches!(level.game_rule(&*host, "minecraft:mob_griefing"), Ok(Some(GameRuleValue::Bool(false)))) {
        return;
    }
    let stops = |pos: Pos| {
        level.block_state(&*host, pos).is_some_and(|s| host.block_in_tag(s.block(), "minecraft:blocks_wind_charge_explosions") == Some(true))
    };
    let blocks = reached(explosion.center, explosion.radius, stops, crate::package_entity::unit);
    for pos in blocks {
        let Some(text) = read(&*host, level, pos) else { continue };
        // One that only its partner's signal holds open doesn't say so in its state.
        let powered = SERVER.lock().as_ref().and_then(|all| all.get(&pos)).is_some_and(|d| d.powered);
        if prop(&text, "half") == Some("lower") && !powered && !flag(&text, "powered") {
            set_open(host, level, pos, &text, !flag(&text, "open"));
        }
    }
}

/// `setOpen`
fn set_open(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, open: bool) {
    write(host, level, pos, &opened(text, open), false);
    let next = beside(text, pos);
    let other = read(&*host, level, next).filter(|o| pairs(text, o) && flag(o, "open") != open);
    if let Some(other) = other {
        set_open(host, level, next, &other, open);
    }
    sound(host, level, pos, open, 1.0, pitch());
    event(host, level, pos, open);
}

/// `SlidingDoorBlockEntity.tick`
fn tick(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let Some(mut text) = read(&*host, level, pos).filter(|t| prop(t, "half") == Some("lower")) else { return };
    let next = beside(&text, pos);
    let mut other = read(&*host, level, next).filter(|o| pairs(&text, o));
    let mut door = *SERVER
        .lock()
        .get_or_insert_default()
        .entry(pos)
        .or_insert_with(|| Door::new(&text, other.as_deref()));
    let asked = ASKED.lock().as_mut().is_some_and(|a| a.remove(&pos));
    if asked || door.own != flag(&text, "powered") {
        let signal = |at: Pos| level.has_neighbor_signal(&*host, at) || level.has_neighbor_signal(&*host, add(at, [0, 1, 0]));
        let own_signal = signal(pos);
        let verdict = door.judge(&text, own_signal, other.as_deref().map(|o| (o, signal(next))));
        door.powered = verdict.powered;
        if let Some(open) = verdict.open {
            text = opened(&text, open);
            write(host, level, pos, &text, false);
            if verdict.sound {
                sound(host, level, pos, open, 1.0, pitch());
                event(host, level, pos, open);
            }
        }
        // The game has not told a door it did not open itself of its own signal.
        if door.powered && flag(&text, "open") && !flag(&text, "powered") && own_signal {
            text = with(&text, "powered", "true");
            write(host, level, pos, &text, false);
        }
    }
    let open = flag(&text, "open");
    // `setOpen` and `neighborChanged` take the other door along.
    if open != door.open
        && let Some(o) = other.as_mut().filter(|o| flag(o, "open") != open)
    {
        *o = opened(o, open);
        write(host, level, next, o, false);
        if let Some(o) = SERVER.lock().as_mut().and_then(|all| all.get_mut(&next)) {
            (o.powered, o.open) = (door.powered, open);
        }
    }
    if open && flag(&text, "visible") {
        text = opened(&text, true);
        write(host, level, pos, &text, false);
    }
    let was = door.value;
    door.value = step(was, open);
    (door.own, door.open) = (flag(&text, "powered"), open);
    SERVER.lock().get_or_insert_default().insert(pos, door);
    if !open && door.value == 0.0 && !flag(&text, "visible") {
        write(host, level, pos, &with(&text, "visible", "true"), true);
        if was != 0.0 {
            sound(host, level, pos, false, 0.5, 1.0);
        }
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let kind = registrar.block_entity_type("create:sliding_door").blocks(&DOORS).build();
    let _ = registrar.block_entity_part(&kind, DoorPart);
    let part: Arc<dyn BlockPart> = Arc::new(DoorPart);
    for id in DOORS {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_sliding_door", Arc::clone(&part));
    }
}

struct DoorPart;

impl BlockPart for DoorPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::CanSurvive), Some(HookId::NeighborChanged)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let _in = dims::enter(event.dimension);
        // `onPlace`: it looks at its signals on its first tick.
        ask([event.context.pos.x, event.context.pos.y, event.context.pos.z]);
        placed(level, event).map(Some)
    }

    /// The lower half needs nothing under it.
    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let text = level.state_string(event.state)?;
        (prop(&text, "half") == Some("lower")).then_some(true)
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        if event.changed == event.state.block() {
            return;
        }
        let _in = dims::enter(event.dimension);
        if let Some(text) = level.state_string(event.state) {
            ask(lower_of(&text, [event.pos.x, event.pos.y, event.pos.z]));
        }
    }
}

impl BlockEntityPart for DoorPart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityOnLoad),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntitySubmit),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= is(event.block);
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= is(event.block);
    }

    fn block_entity_on_load(&self, side: HostSide<'_>, event: &mut BlockEntityOnLoadEvent) {
        let _in = dims::at_side(&side);
        match side {
            HostSide::Server(_) => SERVER.lock().as_mut().and_then(|all| all.remove(&event.pos)).is_some(),
            HostSide::Client(_) => CLIENT.lock().as_mut().and_then(|all| all.remove(&event.pos)).is_some(),
        };
    }

    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let (Some(level), Some(pos)) = (entity.level(&*host), entity.position(&*host)) else { return };
        let _in = dims::at(&*host);
        tick(host, level, pos);
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let Some(text) = host.block_state_string(event.state) else { return };
        if !is(id_of(&text)) || prop(&text, "half") != Some("lower") {
            return;
        }
        let _in = dims::at(&*host);
        let open = flag(&text, "open");
        let mut all = CLIENT.lock();
        let shown = all.get_or_insert_default().entry(event.pos).or_insert_with(|| Shown::new(&text));
        shown.tick(open, flag(&text, "visible"));
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let Some(text) = host.block_state_string(event.state) else { return };
        if !is(id_of(&text)) || prop(&text, "half") != Some("lower") {
            return;
        }
        let _in = dims::at(host);
        let shown = CLIENT.lock().as_ref().and_then(|all| all.get(&event.pos).copied()).unwrap_or(Shown::new(&text));
        if flag(&text, "visible") && !flag(&text, "open") && shown.bridge == 0 {
            return;
        }
        let draw = &mut *event.draw;
        let [was, now] = shown.value;
        render(host, &text, was + (now - was) * draw.partial(), draw);
    }
}

impl Shown {
    fn new(text: &str) -> Self {
        let open = flag(text, "open");
        Self { value: [if open { 1.0 } else { 0.0 }; 2], bridge: if open { 2 } else { 0 } }
    }

    fn tick(&mut self, open: bool, visible: bool) {
        self.value = [self.value[1], step(self.value[1], open)];
        if open {
            self.bridge = (self.bridge + 1).min(2);
        } else if visible {
            self.bridge = self.bridge.saturating_sub(1);
        }
    }
}

/// How far a sliding door is from where it stands when shut.
fn offset(text: &str, value: f32) -> [f32; 3] {
    let facing = facing(text);
    let right = facing.clockwise(Axis::Y);
    let aside = if right_hinge(text) { right } else { right.opposite() }.vector();
    let out = facing.vector();
    let lifted = (value * 10.0).clamp(0.0, 1.0) / 32.0;
    std::array::from_fn(|i| aside[i] as f32 * value * value * 13.0 / 16.0 + out[i] as f32 * lifted)
}

const UP: [f32; 3] = [0.0, 1.0, 0.0];

/// `SlidingDoorRenderer`
fn render(host: &dyn ClientHost, text: &str, value: f32, draw: &mut dyn BlockEntityDrawContext) {
    let id = id_of(text);
    let folds = match id {
        "create:andesite_door" => Some(0),
        "create:copper_door" => Some(2),
        _ => None,
    };
    if let Some(first) = folds {
        let flip = right_hinge(text);
        let f = if flip { -1.0 } else { 1.0 };
        let facing = facing(text);
        let out = facing.vector().map(|v| v as f32 * (value * 10.0).clamp(0.0, 1.0) / 32.0);
        for left in [true, false] {
            let part = first + usize::from(left == flip);
            let Some(model) = FOLDS.lock().ok().and_then(|m| m[part]) else { continue };
            draw.push();
            draw.translate([out[0], -1.0 / 512.0, out[2]]);
            draw.rotate_about(UP, horizontal_angle(facing.clockwise(Axis::Y)), [0.5; 3]);
            if flip {
                draw.translate([0.0, 0.0, 1.0]);
            }
            draw.rotate_about(UP, 91.0 * f * value * value, [0.0; 3]);
            if !left {
                draw.translate([0.0, 0.0, f / 2.0]);
                draw.rotate_about(UP, -181.0 * f * value * value, [0.0; 3]);
            }
            if flip {
                draw.translate([0.0, 0.0, -0.5]);
            }
            let _ = draw.terrain_model_colored(model, TerrainModelOptions::default(), 0xFFFF_FFFF);
            draw.pop();
        }
        return;
    }
    let Some(key) = host.block_key(id) else { return };
    let shut = carried(text);
    for (half, up) in [("lower", 0.0), ("upper", 1.0 - 1.0 / 512.0)] {
        let shut = with(&shut, "half", half);
        let list = shut.strip_suffix(']').and_then(|s| s.split_once('[')).map_or("", |(_, l)| l);
        let properties: Vec<(&str, &str)> = list.split(',').filter_map(|p| p.split_once('=')).collect();
        draw.push();
        draw.translate(offset(text, value));
        draw.translate([0.0, up, 0.0]);
        draw.block(key, &properties);
        draw.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn door(facing: &str, hinge: &str, open: bool, powered: bool) -> String {
        let (open, powered) = (word(open), word(powered));
        format!("create:brass_door[facing={facing},half=lower,hinge={hinge},open={open},powered={powered},visible=true]")
    }

    #[test]
    fn doors_with_their_hinges_apart_make_a_pair() {
        let left = door("north", "left", false, false);
        let right = door("north", "right", false, false);
        assert_eq!(beside(&left, [0; 3]), [1, 0, 0]);
        assert_eq!(beside(&right, [1, 0, 0]), [0; 3]);
        assert!(pairs(&left, &right));
        assert!(!pairs(&left, &left));
        assert!(!pairs(&left, &door("south", "right", false, false)));
    }

    #[test]
    fn hinges_go_where_the_game_puts_them() {
        // Nothing beside it: the half that was clicked.
        assert_eq!(hinge(Dir::North, 0, [false; 2], [0.2, 0.5]), "left");
        assert_eq!(hinge(Dir::North, 0, [false; 2], [0.8, 0.5]), "right");
        assert_eq!(hinge(Dir::East, 0, [false; 2], [0.5, 0.2]), "left");
        assert_eq!(hinge(Dir::South, 0, [false; 2], [0.2, 0.5]), "right");
        // A door on the left makes a pair, a wall on the left holds it.
        assert_eq!(hinge(Dir::North, 0, [true, false], [0.2, 0.5]), "right");
        assert_eq!(hinge(Dir::North, 0, [false, true], [0.8, 0.5]), "left");
        assert_eq!(hinge(Dir::North, -2, [false; 2], [0.8, 0.5]), "left");
        assert_eq!(hinge(Dir::North, 2, [false; 2], [0.2, 0.5]), "right");
    }

    #[test]
    fn wind_reaches_a_little_further_than_its_radius() {
        let open = reached([0.5, 0.5, 0.5], 1.2, |_| false, || 0.5);
        assert!(open.contains(&[0, 0, 0]) && open.contains(&[0, 0, -1]) && open.contains(&[1, 0, 0]));
        assert!(!open.contains(&[0, 0, -3]));
        let walled = reached([0.5, 0.5, 0.5], 1.2, |p| p[2] < 0, || 0.5);
        assert!(!walled.contains(&[0, 0, -1]) && walled.contains(&[0, 0, 1]));
    }

    #[test]
    fn redstone_opens_and_shuts() {
        let shut = door("north", "left", false, false);
        let was = Door::new(&shut, None);
        // The game has opened it already, with the sound.
        let now = door("north", "left", true, true);
        assert_eq!(was.judge(&now, true, None), Verdict { powered: true, open: None, sound: false });
        // Only the door beside it has a signal.
        let other = door("north", "right", false, false);
        let verdict = was.judge(&shut, false, Some((&other, true)));
        assert_eq!(verdict, Verdict { powered: true, open: Some(true), sound: true });
        // It loses its own signal while the other keeps one: the game shut it, and it opens again.
        let other = door("north", "right", true, true);
        let was = Door::new(&now, Some(&other));
        let verdict = was.judge(&shut, false, Some((&other, true)));
        assert_eq!(verdict, Verdict { powered: true, open: Some(true), sound: false });
        // Shut by hand while powered, it stays shut.
        let hand = door("north", "left", false, true);
        let was = Door { open: false, ..Door::new(&hand, None) };
        assert_eq!(was.judge(&hand, true, None).open, None);
    }

    #[test]
    fn a_door_takes_seven_ticks_and_slides_away_from_its_partner() {
        let mut shown = Shown::new(&door("north", "left", false, false));
        for _ in 0..7 {
            shown.tick(true, false);
        }
        assert_eq!((shown.value[1], shown.bridge), (1.0, 2));
        let [x, _, z] = offset(&door("north", "left", true, false), 1.0);
        assert_eq!((x, z), (-13.0 / 16.0, -1.0 / 32.0));
        assert_eq!(offset(&door("north", "right", true, false), 1.0)[0], 13.0 / 16.0);
    }

    #[test]
    fn sneaking_with_something_held_is_not_for_the_door() {
        let text = door("north", "left", false, false);
        assert!(classify(&text, Some("create:wrench"), false));
        assert!(classify(&text, None, true));
        assert!(!classify(&text, Some("create:wrench"), true));
    }
}
