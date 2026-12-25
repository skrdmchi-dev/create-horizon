//! Crushing Wheels: the controller between two wheels, and the items and mobs it crushes
//! (`CrushingWheelBlock`, `CrushingWheelControllerBlock`, `CrushingWheelControllerBlockEntity`).
use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use crate::belt_hooks::{self, block_string};
use crate::crushing_recipes::{CRUSHING, CrushingRecipe, MILLING};
use crate::engine::crushing::{self, Action, Cycle};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::fan_hooks::{roll, unit};
use crate::recipes::HeldItem;
use crate::{CreateState, make_stack, resolve_item_with_state, state};
use mod_api::*;

pub const WHEEL: &str = "create:crushing_wheel";
pub const ID: &str = "create:crushing_wheel_controller";
const DAMAGE: f32 = 4.0;
/// How far the controller's collision box reaches from the side items leave by.
const ENTRY: f64 = 13.0 / 16.0;
/// `Direction.values()`
const SIDES: [Dir; 6] = [Dir::Down, Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East];

/// `CrushingWheelControllerBlockEntity`.
#[derive(Clone, Debug, Default)]
pub struct Crusher {
    pub input: Option<HeldItem>,
    pub outputs: Vec<HeldItem>,
    pub cycle: Cycle,
    /// Where things leave. `None` while the wheels do not turn against each other.
    pub facing: Option<Dir>,
    /// `crushingspeed`
    pub speed: f32,
    pub entity: Option<EntityRef>,
}

/// `findRecipe`: a crushing recipe, or else a milling one.
fn recipe(item: &str) -> Option<&'static CrushingRecipe> {
    [CRUSHING, MILLING]
        .into_iter()
        .find_map(|table| table.binary_search_by(|r| r.0.cmp(item)).ok().map(|i| &table[i]))
}

impl Crusher {
    pub fn is_empty(&self) -> bool {
        self.input.is_none() && self.outputs.is_empty()
    }

    fn occupied(&self) -> bool {
        self.entity.is_some() || !self.is_empty()
    }

    /// `ProcessingInventory.insertItem`: a whole stack, once everything before it is gone.
    pub fn insert(&mut self, item: HeldItem) -> bool {
        if self.occupied() || item.count == 0 {
            return false;
        }
        self.take_in(item);
        true
    }

    fn take_in(&mut self, item: HeldItem) {
        self.cycle.start(recipe(&item.item_id).map_or(100, |r| r.1));
        self.outputs.clear();
        self.input = Some(item);
    }

    /// `applyRecipe`: what has no recipe is gone.
    fn apply(&mut self, maximum: impl Fn(&str) -> u32, chance: impl FnMut() -> f32) {
        let Some(input) = self.input.take() else { return };
        let Some(recipe) = recipe(&input.item_id) else { return };
        self.outputs = roll(recipe.2, input.count, maximum, chance)
            .into_iter()
            .take(31)
            .map(|(id, count)| HeldItem { item_id: id.to_owned(), count })
            .collect();
    }

    pub fn take_all(&mut self) -> Vec<HeldItem> {
        self.input.take().into_iter().chain(self.outputs.drain(..)).collect()
    }
}

/// `BeltCrusherInteractionHandler`: only wheels that push the way the belt moves take from it.
pub fn faces(state: &str, movement: Dir) -> bool {
    controller(state).is_some_and(|(facing, _)| facing == movement)
}

/// `supportsDirectBeltInput`, from the controller's block state.
pub fn takes_from_side(state: &str, side: Dir) -> bool {
    controller(state).is_some_and(|(facing, _)| facing == Dir::Down || facing == side)
}

fn name(dir: Dir) -> &'static str {
    match dir {
        Dir::Down => "down",
        Dir::Up => "up",
        Dir::North => "north",
        Dir::South => "south",
        Dir::West => "west",
        Dir::East => "east",
    }
}

/// The facing and validity of a controller block.
fn controller(state: &str) -> Option<(Dir, bool)> {
    let rest = state.strip_prefix(ID)?;
    let facing = SIDES.into_iter().find(|d| rest.contains(&format!("facing={}", name(*d))))?;
    Some((facing, rest.contains("valid=true")))
}

fn wheel_axis(state: &str) -> Option<Axis> {
    let rest = state.strip_prefix(WHEEL)?.strip_prefix('[')?;
    [("axis=x", Axis::X), ("axis=y", Axis::Y), ("axis=z", Axis::Z)]
        .into_iter()
        .find_map(|(text, axis)| rest.contains(text).then_some(axis))
}

fn step(pos: Pos, dir: Dir, n: i32) -> Pos {
    let v = dir.vector();
    std::array::from_fn(|i| pos[i] + v[i] * n)
}

// ---------------------------------------------------------------------------------------------
// Placing wheels
// ---------------------------------------------------------------------------------------------

pub struct WheelPart;

impl BlockPart for WheelPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::CanSurvive)]
    }

    /// `CrushingWheelBlock.canSurvive`: wheels only touch along their shaft.
    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let axis = wheel_axis(&level.state_string(event.state)?)?;
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let clear = SIDES.into_iter().all(|d| {
            let next = level.block_state(step(pos, d, 1)).and_then(|s| level.state_string(s));
            next.is_none_or(|s| may_touch(axis, d, &s))
        });
        (!clear).then_some(false)
    }
}

fn may_touch(axis: Axis, side: Dir, neighbour: &str) -> bool {
    if neighbour.starts_with(ID) {
        return side.axis() == axis;
    }
    wheel_axis(neighbour).is_none_or(|a| a == axis && axis == side.axis())
}

// ---------------------------------------------------------------------------------------------
// The server's step
// ---------------------------------------------------------------------------------------------

/// The controller an item came out of: `BypassCrushingWheel`.
static BYPASS: AttachmentType<Compound> = AttachmentType {
    namespace: "create",
    name: "bypass_crushing_wheel",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok(c.clone()),
    }),
    copy_on_death: false,
    sync: false,
};

fn bypasses(host: &mut dyn ServerHost, entity: EntityRef, pos: Pos) -> bool {
    let saved = BYPASS.get_existing(host, Holder::Entity(entity.id())).ok().flatten();
    saved.is_some_and(|c| matches!(c.get(&"Pos".into()), Some(Tag::IntArray(at)) if at.as_slice() == pos))
}

#[derive(Default)]
pub struct CrusherWrites {
    blocks: Vec<(Pos, String)>,
    discards: Vec<EntityRef>,
    velocities: Vec<(EntityRef, [f64; 3])>,
    moves: Vec<(EntityRef, [f64; 3])>,
    pickup_delays: Vec<EntityRef>,
    hurts: Vec<EntityRef>,
    ejected: Vec<(HeldItem, [f64; 3], [f64; 3], Pos)>,
}

/// The players being crushed, for their own client, which moves them.
static HELD_PLAYERS: Mutex<Vec<(u128, [f64; 3])>> = Mutex::new(Vec::new());

pub fn forget_world() {
    HELD_PLAYERS.lock().unwrap_or_else(|e| e.into_inner()).clear();
}

/// `CrushingWheelBlock.updateControllers` for every pair of wheels.
fn update_controllers(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    writes: &mut CrusherWrites,
) {
    let wheels: HashMap<Pos, (Axis, f32)> = st
        .kinetics
        .nodes
        .iter()
        .filter(|(_, n)| n.block_id == WHEEL)
        .map(|(&p, n)| (p, (n.axis, n.rpm)))
        .collect();
    let mut wanted = HashSet::new();
    for (&pos, &(axis, rpm)) in &wheels {
        for side in [Dir::Up, Dir::South, Dir::East] {
            if side.axis() == axis {
                continue;
            }
            let Some(&(_, other)) = wheels.get(&step(pos, side, 2)).filter(|w| w.0 == axis) else {
                continue;
            };
            let at = step(pos, side, 1);
            let facing = crushing::direction(axis, side, rpm, other);
            let Some(block) = level.block_state(host, at) else { continue };
            let new = (facing.unwrap_or(Dir::Down), facing.is_some());
            let old = host.block_state_string(block).as_deref().and_then(controller);
            if old.is_none() && host.block_in_tag(block.block(), "minecraft:replaceable") != Some(true) {
                continue;
            }
            wanted.insert(at);
            if old != Some(new) {
                writes.blocks.push((at, format!("{ID}[facing={},valid={}]", name(new.0), new.1)));
            }
            let crusher = st.storage.crushers.entry(at).or_default();
            crusher.facing = facing;
            // The first wheel in the order of `Direction.values()`: the one below, north or west.
            crusher.speed = if facing.is_some() { (rpm / 50.0).abs() } else { 0.0 };
        }
    }
    // A wheel that is gone takes its controller with it. One in an unloaded chunk may still be there.
    let gone: Vec<Pos> = st
        .storage
        .crushers
        .keys()
        .filter(|p| !wanted.contains(*p))
        .copied()
        .collect();
    for pos in gone {
        let Some(now) = block_string(host, level, pos) else { continue };
        if controller(&now).is_some() {
            let near: Vec<_> = SIDES.iter().map(|d| block_string(host, level, step(pos, *d, 1))).collect();
            let paired = near.chunks(2).zip([Axis::Y, Axis::Z, Axis::X]).any(|(pair, across)| {
                let axis = |s: &Option<String>| s.as_deref().map(wheel_axis);
                match (axis(&pair[0]), axis(&pair[1])) {
                    (None, _) | (_, None) => true,
                    (Some(a), Some(b)) => a.is_some() && a == b && a != Some(across),
                }
            });
            if paired {
                if let Some(crusher) = st.storage.crushers.get_mut(&pos) {
                    crusher.facing = None;
                    crusher.speed = 0.0;
                    crusher.entity = None;
                }
                continue;
            }
            writes.blocks.push((pos, "minecraft:air".to_owned()));
        }
        if let Some(mut crusher) = st.storage.crushers.remove(&pos) {
            st.dropped_items.extend(crusher.take_all().into_iter().map(|h| (pos, h)));
        }
    }
}

pub(crate) fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut CrusherWrites,
) {
    update_controllers(host, level, st, writes);
    let mut held_players = Vec::new();
    let running: Vec<(Pos, Dir)> = st
        .storage
        .crushers
        .iter()
        .filter_map(|(&p, c)| Some((p, c.facing.filter(|_| c.speed > 0.0)?)))
        .collect();
    for (pos, facing) in running {
        let low = pos.map(f64::from);
        let inside = level.entities_in(host, low, low.map(|v| v + 1.0)).unwrap_or_default();
        let index = |e: EntityRef| world_items.iter().position(|(i, _, _)| *i == e);
        let mut waiting = Vec::new();
        for entity in inside {
            if index(entity).is_some_and(|i| taken.contains(&i)) || bypasses(host, entity, pos) {
                continue;
            }
            // `checkEntityForProcessing`
            let player = host.living(entity).and_then(|l| l.player(host));
            if player.is_some_and(|p| p.abilities(host).is_some_and(|a| a.instabuild))
                || player.is_some() && level.difficulty(host) == Some("peaceful")
            {
                continue;
            }
            let Some(crusher) = st.storage.crushers.get_mut(&pos) else { break };
            if !crusher.occupied() && entity.is_alive(host) == Some(true) {
                crusher.entity = Some(entity);
            } else if crusher.entity != Some(entity) && host.item_entity(entity).is_some() {
                waiting.push(entity);
            }
        }
        let grabbed = st.storage.crushers.get(&pos).and_then(|c| c.entity);
        match grabbed {
            Some(entity) => {
                tick_entity(host, st, pos, facing, entity, index(entity), world_items, taken, writes, &mut held_players)
            }
            None => tick_items(host, level, st, pos, facing, writes),
        }
        for entity in waiting {
            hold_back(host, entity, pos, facing, writes);
        }
    }
    *HELD_PLAYERS.lock().unwrap_or_else(|e| e.into_inner()) = held_players;
}

/// Where things come out, and one half block further for mobs.
fn exits(pos: Pos, facing: Dir) -> ([f64; 3], [f64; 3]) {
    let v = facing.vector();
    let at = |d: f64| std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + f64::from(v[i]) * d);
    (at(0.55), at(1.05))
}

/// The half of `tick` that turns items into others.
fn tick_items(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    facing: Dir,
    writes: &mut CrusherWrites,
) {
    let CreateState { storage, fan_random, .. } = &mut *st;
    let Some(crusher) = storage.crushers.get_mut(&pos).filter(|c| !c.is_empty()) else { return };
    let count = crusher.input.as_ref().map_or(0, |i| i.count);
    match crusher.cycle.tick(crusher.speed, count) {
        Action::Idle => return,
        Action::Apply => {
            let maximum = |id: &str| {
                make_stack(host, id, 1).and_then(|s| host.max_stack_size(s.item())).unwrap_or(64)
            };
            crusher.apply(maximum, || unit(fan_random));
            return;
        }
        Action::Eject => {}
    }
    let mut left = crusher.outputs.clone();
    if facing != Dir::Up {
        let next = step(step(pos, Dir::Down, 1), facing, i32::from(facing != Dir::Down));
        if belt_hooks::takes_from_machine(host, level, st, next) {
            for item in &mut left {
                item.count = belt_hooks::insert_from_machine(host, level, st, next, item, facing);
            }
            left.retain(|h| h.count > 0);
            if let Some(crusher) = st.storage.crushers.get_mut(&pos) {
                crusher.outputs = left;
            }
            return;
        }
    }
    let v = facing.vector().map(f64::from);
    // Faster upwards, so that items really leave, and no speed downwards.
    let speed = [v[0] * 0.25, v[1].max(0.0) * 0.5, v[2] * 0.25];
    let out = exits(pos, facing).0;
    writes.ejected.extend(left.into_iter().map(|h| (h, out, speed, pos)));
    if let Some(crusher) = st.storage.crushers.get_mut(&pos) {
        crusher.take_all();
        crusher.cycle = Cycle::default();
    }
}

/// How fast something moves through the wheels: the controller's motion, slowed down by
/// `makeStuckInBlock`.
fn pull(pos: Pos, facing: Dir, speed: f32, at: [f64; 3], sneaking: bool) -> [f64; 3] {
    let v = facing.vector();
    std::array::from_fn(|i| {
        if v[i] != 0 {
            f64::from(speed.min(0.5)) * f64::from(v[i]) * 0.05
        } else if i == 1 || sneaking {
            0.0
        } else {
            (f64::from(pos[i]) + 0.5 - at[i]) / 2.0 * 0.25
        }
    })
}

/// The half of `tick` that pulls something through the wheels.
#[allow(clippy::too_many_arguments)]
fn tick_entity(
    host: &mut dyn ServerHost,
    st: &mut CreateState,
    pos: Pos,
    facing: Dir,
    entity: EntityRef,
    index: Option<usize>,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut CrusherWrites,
    held_players: &mut Vec<(u128, [f64; 3])>,
) {
    let low = pos.map(f64::from);
    let bounds = entity.bounding_box(host).filter(|[a, b]| {
        (0..3).all(|i| a[i] < low[i] + 1.5 && b[i] > low[i] - 0.5)
    });
    let at = entity.position(host).filter(|_| entity.is_alive(host) == Some(true));
    let Some(crusher) = st.storage.crushers.get_mut(&pos) else { return };
    let (Some(bounds), Some(at)) = (bounds, at) else {
        crusher.entity = None;
        return;
    };
    let speed = crusher.speed;
    let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
    let motion = pull(pos, facing, speed, at, sneaking);
    let v = facing.vector();
    let axis = facing.axis().index();
    let sign = f64::from(v[axis]);

    let Some(index) = index else {
        // A mob or a player. The controller stays solid for them, so the first bit is a jump; from
        // then on they are inside its box, which does not stop them.
        let front = if sign < 0.0 { bounds[0][axis] } else { bounds[1][axis] };
        let entry = low[axis] + if sign < 0.0 { ENTRY } else { 1.0 - ENTRY };
        if (front - entry) * sign < 0.0 && (front - entry).abs() < 0.05 || front == entry {
            let mut to = at;
            to[axis] += entry - front + sign * 0.02;
            writes.moves.push((entity, to));
        }
        let living = host.living(entity);
        match living.and_then(|l| l.player(host)) {
            Some(player) => held_players.push((player.uuid(), motion)),
            None => writes.velocities.push((entity, motion)),
        }
        let dying = living.and_then(|l| l.health(host)).is_some_and(|h| h - DAMAGE <= 0.0)
            && entity.hurt_time(host).unwrap_or(0) <= 0;
        if dying {
            // Its drops then appear on the right side.
            writes.moves.push((entity, exits(pos, facing).1));
        }
        writes.hurts.push(entity);
        return;
    };

    writes.pickup_delays.push(entity);
    if (at[axis] - low[axis] - 0.25) * sign > 0.0 {
        // `intakeItem`
        crusher.entity = None;
        let stack = &world_items[index].1;
        if let Some(item_id) = resolve_item_with_state(host, st, stack.item())
            && let Some(crusher) = st.storage.crushers.get_mut(&pos)
        {
            crusher.take_in(HeldItem { item_id, count: stack.count() });
            taken.insert(index);
            writes.discards.push(entity);
        }
        return;
    }
    if facing == Dir::Up {
        // Finished items rest on an upward controller, so it is solid for all of them.
        writes.moves.push((entity, std::array::from_fn(|i| at[i] + motion[i])));
        writes.velocities.push((entity, [0.0, 0.04, 0.0]));
    } else {
        // Gravity is added before an item moves.
        writes.velocities.push((entity, [motion[0], motion[1] + 0.04, motion[2]]));
    }
}

/// Keeps an item that has to wait on top of the controller, or beside it, where Create's collision
/// box would stop it.
fn hold_back(host: &dyn Host, entity: EntityRef, pos: Pos, facing: Dir, writes: &mut CrusherWrites) {
    if facing == Dir::Up {
        return;
    }
    let (Some(at), Some(velocity)) = (entity.position(host), entity.velocity(host)) else { return };
    let axis = facing.axis().index();
    let sign = f64::from(facing.vector()[axis]);
    let half = if axis == 1 { 0.0 } else { 0.125 };
    let stop = f64::from(pos[axis]) + if sign < 0.0 { ENTRY + half } else { 1.0 - ENTRY - half };
    let gravity = if axis == 1 { 0.04 } else { 0.0 };
    let past = (at[axis] - stop) * sign;
    if past + (velocity[axis] * sign).max(0.0) + gravity <= 0.0 {
        return;
    }
    if past > 0.0 {
        let mut to = at;
        to[axis] = stop;
        writes.moves.push((entity, to));
    }
    let mut velocity = velocity.map(|v| v * 0.6);
    velocity[axis] = gravity;
    writes.velocities.push((entity, velocity));
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: CrusherWrites) {
    for (pos, block) in writes.blocks {
        if let Some(block) = host.block_state_id(&block) {
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
            let _ = level.set_block(host, pos, block, flags);
        }
    }
    for entity in writes.discards {
        let _ = entity.discard(host);
    }
    for (entity, to) in writes.moves {
        let _ = entity.teleport_to(host, to, None);
    }
    for (entity, velocity) in writes.velocities {
        let _ = entity.set_velocity(host, velocity);
    }
    for entity in writes.pickup_delays {
        if let Some(item) = host.item_entity(entity) {
            let _ = item.set_pickup_delay(host, 20);
        }
    }
    for entity in writes.hurts {
        let _ = entity.hurt(host, "create:crush", DAMAGE, None, None);
    }
    for (item, at, velocity, from) in writes.ejected {
        let Some(stack) = make_stack(host, &item.item_id, item.count) else { continue };
        let spawned = level.spawn_item_with_motion(host, at[0], at[1], at[2], stack, velocity, 0);
        if let Ok(Some(entity)) = spawned {
            let mut tag = Compound::new();
            tag.insert("Pos".into(), Tag::IntArray(from.to_vec()));
            let _ = BYPASS.set(host, Holder::Entity(entity.id()), tag);
        }
    }
}

/// `handleCrushedMobDrops`: what a crushed mob drops does not fly off.
pub fn still_drops(event: &mut LivingDropsEvent<'_>) {
    if event.source.damage_type == "create:crush" {
        for drop in event.drops.iter_mut() {
            drop.velocity = [0.0; 3];
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// The pull on the player, the particles and the sound.
pub fn client_tick(host: &mut dyn ClientHost, crit: ParticleKey) {
    if let Some(player) = host.local_player() {
        let id = player.uuid();
        let held = HELD_PLAYERS.lock().unwrap_or_else(|e| e.into_inner());
        let motion = held.iter().find(|(p, _)| *p == id).map(|h| h.1);
        drop(held);
        if let Some(motion) = motion {
            host.set_local_player_velocity(motion);
        }
    }

    let mut crits = Vec::new();
    let mut crumbs = Vec::new();
    let mut heard: Vec<(Pos, f32)> = Vec::new();
    let camera;
    let tick;
    {
        let Ok(mut st) = state().lock() else { return };
        let Some(at) = st.camera_pos else { return };
        camera = at;
        tick = st.tick_counter;
        let CreateState { storage, fan_random, .. } = &mut *st;
        for (&pos, crusher) in &storage.crushers {
            let apart = (0..3).map(|i| f64::from(pos[i] - camera[i]).powi(2)).sum::<f64>().sqrt();
            if crusher.speed == 0.0 || apart > 32.0 {
                continue;
            }
            let mut spot = || std::array::from_fn(|i| f64::from(pos[i]) + f64::from(unit(fan_random)));
            // `animateTick` reaches a block this near about once in 43 ticks.
            let at: [f64; 3] = spot();
            if (at[0] + at[1] + at[2]).fract() < 1.0 / 43.0 {
                crits.push(at);
            }
            if let Some(input) = &crusher.input {
                crumbs.push((input.item_id.clone(), [spot(), spot(), spot(), spot()]));
            }
            if apart < 16.0 && (crusher.input.is_some() || crusher.entity.is_some()) {
                heard.push((pos, (crusher.speed / 256.0 + 0.45).clamp(0.85, 1.0)));
            }
        }
    }
    for at in crits {
        host.add_particle(&ParticleOptions::simple(crit), at, [0.0; 3]);
    }
    for (id, spots) in crumbs {
        let options = make_stack(host, &id, 1).and_then(|s| host.item_particle_options(&s));
        if let Some(options) = options {
            for at in spots {
                host.add_particle(&options, at, [0.0; 3]);
            }
        }
    }
    play_scape(host, camera, tick, &heard, true);
}

/// `SoundScapes.crushing` and `milling`: all machines nearby share one sound at their middle.
pub fn play_scape(
    host: &dyn ClientHost,
    camera: Pos,
    tick: u64,
    heard: &[(Pos, f32)],
    crushing: bool,
) {
    let Some(&(_, pitch)) = heard.first() else { return };
    let n = heard.len() as f64;
    let middle: [f64; 3] = std::array::from_fn(|i| {
        heard.iter().map(|(p, _)| f64::from(p[i]) + 0.5).sum::<f64>() / n
    });
    let apart = (0..3).map(|i| (middle[i] - f64::from(camera[i])).powi(2)).sum::<f64>().sqrt();
    let volume = (n as f32 / 150.0).clamp(0.025, 1.0) * (2.0 - 2.0 * (apart / 16.0) as f32).max(0.0);
    for (event, loud, high, every) in [
        ("create:crushing_1", 1.545, 0.75, 1),
        ("create:crushing_2", 0.425, 0.75, 2),
        ("create:crushing_3", 2.0, 1.75, 2),
    ] {
        if tick % every == 0 && (crushing || event != "create:crushing_3") {
            let sound = SoundPlay::at(event, SoundSource::Ambient, middle)
                .with_volume(volume * loud)
                .with_pitch(pitch * high);
            let _ = host.play_local_sound(&sound, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn item(id: &str, count: u32) -> HeldItem {
        HeldItem { item_id: id.into(), count }
    }

    #[test]
    fn recipes_are_sorted_and_crushing_comes_first() {
        for table in [CRUSHING, MILLING] {
            assert!(table.windows(2).all(|w| w[0].0 < w[1].0));
        }
        assert_eq!(recipe("minecraft:copper_ore").unwrap().1, 250);
        assert_eq!(recipe("minecraft:wheat").unwrap().0, "minecraft:wheat");
        assert!(recipe("minecraft:dirt").is_none());
    }

    #[test]
    fn a_stack_is_rolled_item_by_item() {
        let mut c = Crusher::default();
        assert!(c.insert(item("minecraft:copper_ore", 2)));
        assert!(!c.insert(item("minecraft:copper_ore", 1)));
        assert_eq!(c.cycle.remaining, 250.0);
        c.apply(|_| 64, || 0.5);
        // 5 each, no extra at a quarter, a nugget each at three quarters, no cobblestone.
        let made: Vec<_> = c.outputs.iter().map(|h| (h.item_id.as_str(), h.count)).collect();
        assert_eq!(made, [("create:crushed_raw_copper", 10), ("create:experience_nugget", 2)]);
    }

    #[test]
    fn items_without_a_recipe_are_lost() {
        let mut c = Crusher::default();
        assert!(c.insert(item("minecraft:dirt", 3)));
        assert_eq!(c.cycle.remaining, 100.0);
        c.apply(|_| 64, || 0.0);
        assert!(c.is_empty());
    }

    #[test]
    fn wheels_touch_only_along_their_shaft() {
        let wheel = "create:crushing_wheel[axis=x]";
        assert!(may_touch(Axis::X, Dir::East, wheel));
        assert!(!may_touch(Axis::X, Dir::North, wheel));
        assert!(!may_touch(Axis::Z, Dir::East, wheel));
        assert!(!may_touch(Axis::X, Dir::Up, "create:crushing_wheel_controller[facing=down,valid=true]"));
        assert!(may_touch(Axis::X, Dir::Up, "minecraft:stone"));
    }

    #[test]
    fn belts_feed_from_above_or_along() {
        assert!(takes_from_side("create:crushing_wheel_controller[facing=down,valid=true]", Dir::East));
        assert!(takes_from_side("create:crushing_wheel_controller[facing=east,valid=true]", Dir::East));
        assert!(!takes_from_side("create:crushing_wheel_controller[facing=west,valid=true]", Dir::East));
    }

    #[test]
    fn mobs_sink_slowly_and_towards_the_middle() {
        let v = pull([0, 0, 0], Dir::Down, 2.0, [0.1, 0.8, 0.5], false);
        assert!((v[0] - 0.05).abs() < 1e-6 && (v[1] + 0.025).abs() < 1e-6 && v[2] == 0.0);
        assert_eq!(pull([0, 0, 0], Dir::Down, 2.0, [0.1, 0.8, 0.5], true)[0], 0.0);
    }
}
