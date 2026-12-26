//! Gantry Shafts and Carriages: `GantryShaftBlock`, `GantryCarriageBlockEntity` and
//! `GantryContraptionEntity`.
use std::collections::BTreeMap;

use mod_api::*;

use crate::belt_hooks::block_string;
use crate::contraptions::{self, Owner, Refusal, Solid, corner, facing_of, id_of, prop};
use crate::engine::contraption::QuarterTurn;
use crate::engine::contraption::collider::Place;
use crate::engine::contraption::gantry::{Action, GantryMotion, Part, Shaft, pinion_axis};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::sequenced_gearshift::Kind as Turn;
use crate::tunnels::add;
use crate::world_kinetics::{KineticWorld, directional_axis};
use crate::{CreateState, replace_prop_in_state_str as with};

pub const SHAFT: &str = "create:gantry_shaft";
pub const CARRIAGE: &str = "create:gantry_carriage";

pub fn part_of(name: &str) -> Part {
    match name {
        "start" => Part::Start,
        "middle" => Part::Middle,
        "end" => Part::End,
        _ => Part::Single,
    }
}

fn part_name(part: Part) -> &'static str {
    match part {
        Part::Start => "start",
        Part::Middle => "middle",
        Part::End => "end",
        Part::Single => "single",
    }
}

/// What a block has to do with gantries.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Shaft { facing: Dir, part: Part, powered: bool },
    Carriage { facing: Dir },
}

pub fn of(id: &str, facing: Option<Dir>, part: Option<&str>, powered: bool) -> Option<Kind> {
    match id {
        SHAFT => Some(Kind::Shaft { facing: facing?, part: part_of(part?), powered }),
        CARRIAGE => Some(Kind::Carriage { facing: facing? }),
        _ => None,
    }
}

pub fn of_state(text: &str) -> Option<Kind> {
    of(id_of(text), facing_of(text), prop(text, "part"), prop(text, "powered") == Some("true"))
}

#[derive(Clone, Copy, Debug)]
pub struct Rail {
    pub facing: Dir,
    pub part: Part,
    pub powered: bool,
    /// The speed of the last tick, without and with overstress.
    pub seen: (f32, f32),
    /// `checkAttachedCarriageBlocks` on the next tick.
    check: bool,
}

#[derive(Clone, Debug)]
pub struct Carriage {
    pub facing: Dir,
    /// `AssemblyException`, as the goggles show it.
    pub error: Option<String>,
    /// `checkValidGantryShaft`, and then `assembleNextTick`.
    check: bool,
    assemble: bool,
}

/// `GantryContraptionEntity`
#[derive(Clone, Debug)]
pub struct Gantry {
    /// Which way the carriage faces.
    pub facing: Dir,
    pub motion: GantryMotion,
    age: u32,
    /// The shaft it is on, which also draws and saves it.
    pub on: Pos,
    /// Its blocks are going back.
    done: bool,
}

impl Gantry {
    pub fn new(facing: Dir, motion: GantryMotion, on: Pos) -> Self {
        Self { facing, motion, age: 0, on, done: false }
    }

    pub fn running(&self) -> bool {
        !self.done
    }
}

#[derive(Default)]
pub struct Gantries {
    pub rails: BTreeMap<Pos, Rail>,
    pub carriages: BTreeMap<Pos, Carriage>,
    pub moving: BTreeMap<u32, Gantry>,
    next: u32,
}

impl Gantries {
    pub fn insert(&mut self, gantry: Gantry) -> u32 {
        self.next += 1;
        self.moving.insert(self.next, gantry);
        self.next
    }

    /// The structure that the shaft at `pos` carries.
    pub fn carried_by(&self, pos: Pos) -> impl Iterator<Item = u32> {
        self.moving.iter().filter(move |(_, g)| g.on == pos).map(|(id, _)| *id)
    }

    fn shaft(&self, kinetics: &KineticWorld, pos: Pos) -> Option<Shaft> {
        let rail = self.rails.get(&pos)?;
        let rpm = kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        Some(Shaft { facing: rail.facing, part: rail.part, powered: rail.powered, rpm })
    }
}

/// Follows the block at `pos`. `placed` is false for blocks that were there already, in a world
/// that is loaded.
pub fn set_state(st: &mut CreateState, pos: Pos, kind: Option<Kind>, placed: bool) {
    let all = &mut st.storage.gantries;
    let old = all.rails.get(&pos).copied();
    if let Some(Kind::Shaft { facing, part, powered }) = kind {
        // `GantryShaftBlock.onPlace`
        let joined = old.is_some_and(|o| {
            o.part != Part::Middle && part == Part::Middle || o.part == Part::Single && part != Part::Single
        });
        let (seen, check) = old.map_or(((0.0, 0.0), false), |o| (o.seen, o.check));
        all.rails.insert(pos, Rail { facing, part, powered, seen, check: check || joined && placed });
    } else {
        all.rails.remove(&pos);
    }
    if let Some(Kind::Carriage { facing }) = kind {
        let carriage =
            all.carriages.entry(pos).or_insert(Carriage { facing, error: None, check: false, assemble: false });
        carriage.facing = facing;
        // `updateIndirectNeighbourShapes`
        carriage.check |= placed;
    } else {
        all.carriages.remove(&pos);
    }
}

/// An empty hand on a carriage.
pub fn click(st: &mut CreateState, pos: Pos) {
    if let Some(carriage) = st.storage.gantries.carriages.get_mut(&pos) {
        carriage.check = true;
    }
}

// ---------------------------------------------------------------------------------------------
// The server tick
// ---------------------------------------------------------------------------------------------

pub fn tick(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut contraptions::Writes) {
    // Entities tick before block entities.
    let ids: Vec<u32> = st.storage.gantries.moving.keys().copied().collect();
    for id in ids {
        if let Some(mut gantry) = st.storage.gantries.moving.remove(&id)
            && st.storage.bodies.contains_key(&Owner::Gantry(id))
        {
            move_on(host, level, st, id, &mut gantry);
            st.storage.gantries.moving.insert(id, gantry);
        }
    }
    watch_shafts(st);
    let CreateState { storage, kinetics, .. } = &mut *st;
    let mut ready = Vec::new();
    let checked: Vec<Pos> = storage.gantries.carriages.iter().filter(|(_, c)| c.check).map(|(p, _)| *p).collect();
    for pos in checked {
        let Some(facing) = storage.gantries.carriages.get(&pos).map(|c| c.facing) else { continue };
        let on = add(pos, facing.opposite().vector());
        let can = storage.gantries.shaft(kinetics, on).is_some_and(Shaft::can_assemble);
        if let Some(carriage) = storage.gantries.carriages.get_mut(&pos) {
            carriage.check = false;
            carriage.assemble |= can;
        }
    }
    for (&pos, carriage) in &mut storage.gantries.carriages {
        if std::mem::take(&mut carriage.assemble) {
            ready.push((pos, carriage.facing));
        }
    }
    for (pos, facing) in ready {
        let result = assemble(host, level, st, pos, facing, writes);
        let Some(carriage) = st.storage.gantries.carriages.get_mut(&pos) else { continue };
        match result {
            Ok(()) => carriage.error = None,
            Err(Refusal::Error(error)) => carriage.error = Some(error),
            Err(Refusal::Later(mills)) => {
                carriage.assemble = true;
                crate::windmills::stop_for_movement(st, mills);
            }
        }
    }
}

/// `onSpeedChanged` and `checkAttachedCarriageBlocks`
fn watch_shafts(st: &mut CreateState) {
    let CreateState { storage, kinetics, saves, tick_counter, .. } = st;
    let mut queue = Vec::new();
    for (&pos, rail) in &mut storage.gantries.rails {
        let now = kinetics.nodes.get(&pos).map_or((0.0, 0.0), |n| (n.theoretical, n.rpm));
        if now.0 != 0.0 {
            saves.woke(pos);
        } else if saves.is_waking(pos, *tick_counter) {
            // The shafts of a loaded world turn a moment later.
            continue;
        }
        let changed = rail.seen != now;
        rail.seen = now;
        if !std::mem::take(&mut rail.check) && !changed {
            continue;
        }
        let shaft = Shaft { facing: rail.facing, part: rail.part, powered: rail.powered, rpm: now.1 };
        if shaft.can_assemble() {
            let sides = Dir::ALL.into_iter().filter(|d| d.axis() != rail.facing.axis());
            queue.extend(sides.map(|d| (add(pos, d.vector()), d)));
        }
    }
    for (pos, side) in queue {
        if let Some(carriage) = storage.gantries.carriages.get_mut(&pos).filter(|c| c.facing == side) {
            carriage.assemble = true;
        }
    }
}

/// `tryAssemble`
fn assemble(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    facing: Dir,
    writes: &mut contraptions::Writes,
) -> Result<(), Refusal> {
    let on = add(pos, facing.opposite().vector());
    let Some(shaft) = st.storage.gantries.shaft(&st.kinetics, on) else { return Ok(()) };
    let to = if shaft.pinion_speed() < 0.0 { shaft.facing.opposite() } else { shaft.facing };
    // `GantryContraption.isAnchoringBlockAt`
    let found = contraptions::capture(host, level, st, pos, &[pos], |p| p == on, None)?;
    if found.blocks.is_empty() {
        return Ok(());
    }
    let solid = Solid::new(host, level, &found.blocks, pos);
    if contraptions::is_blocked(host, level, &solid, add(pos, to.vector()), to) {
        return Ok(());
    }
    let distance = st.kinetics.nodes.get(&on).and_then(|n| {
        n.shift.context.filter(|c| c.kind == Turn::TurnDistance).map(|c| c.effective(n.theoretical))
    });
    let Some(motion) = GantryMotion::resume(facing, corner(pos), 0.0, distance) else { return Ok(()) };
    let id = st.storage.gantries.insert(Gantry::new(facing, motion, on));
    let place = Place { at: corner(pos), axis: Axis::Y, angle: 0.0 };
    contraptions::launch(st, Owner::Gantry(id), found, place, None, writes);
    Ok(())
}

/// `tickContraption`
fn move_on(host: &dyn Host, level: LevelRef, st: &mut CreateState, id: u32, gantry: &mut Gantry) {
    let owner = Owner::Gantry(id);
    let Some(solid) = st.storage.bodies.get(&owner).filter(|b| b.alive()).map(|b| b.solid().cloned()) else {
        gantry.done = true;
        return;
    };
    let speed = st.kinetics.nodes.get(&gantry.on).map_or(0.0, |n| n.theoretical);
    if speed == 0.0 && st.saves.is_waking(gantry.on, st.tick_counter) {
        return;
    }
    gantry.age += 1;
    let mut on = gantry.on;
    let action = gantry.motion.tick(
        gantry.age,
        contraptions::is_stalled(st, owner),
        |at| {
            let shaft = st.storage.gantries.shaft(&st.kinetics, at)?;
            on = at;
            Some(shaft)
        },
        |at, by| solid.is_some_and(|s| contraptions::collides(host, level, st, owner, &s, at, by)),
    );
    gantry.on = on;
    match action {
        Action::Active { stop_actors, .. } => {
            if let Some(body) = st.storage.bodies.get_mut(&owner) {
                if stop_actors {
                    body.tools.stop();
                }
                body.now = Place { at: gantry.motion.anchor(), axis: Axis::Y, angle: 0.0 };
            }
        }
        Action::Place { anchor } => {
            contraptions::stop(st, owner, anchor, QuarterTurn::IDENTITY);
            gantry.done = true;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Blocks
// ---------------------------------------------------------------------------------------------

fn at(pos: BlockPos) -> Pos {
    [pos.x, pos.y, pos.z]
}

/// `cycleAxisIfNecessary`: the carriage's shaft may not run along the gantry shaft.
fn fitted(text: &str, shaft: &str) -> String {
    let (Some(facing), Some(rail)) = (facing_of(text), facing_of(shaft).filter(|_| id_of(shaft) == SHAFT)) else {
        return text.to_owned();
    };
    let first = prop(text, "axis_along_first") == Some("true");
    match pinion_axis(facing, rail) {
        Some(axis) if axis != directional_axis(facing, first) => {
            with(text, "axis_along_first", if first { "false" } else { "true" })
        }
        _ => text.to_owned(),
    }
}

/// `GantryCarriageBlock.canSurvive`
fn holds(shaft: Option<&str>, facing: Dir) -> bool {
    shaft.is_some_and(|s| id_of(s) == SHAFT && facing_of(s).is_some_and(|f| f.axis() != facing.axis()))
}

/// `GantryCarriageBlock.getStateForPlacement`: `axis_along_first`, or None without a shaft to go on.
/// `ports` are the sides something with a shaft towards the new block is on.
pub fn carriage_placement(facing: Dir, look: Dir, ports: [bool; 6], shaft: Option<&str>) -> Option<bool> {
    if !holds(shaft, facing) {
        return None;
    }
    let side = |a: Dir, b: Dir| ports[a as usize] || ports[b as usize];
    let first = match facing.axis() {
        Axis::Y => match (side(Dir::East, Dir::West), side(Dir::North, Dir::South)) {
            (x, z) if x != z => x,
            _ => look.axis() == Axis::X,
        },
        axis if side(Dir::Up, Dir::Down) => axis == Axis::X,
        axis => axis == Axis::Z,
    };
    let text = format!("{CARRIAGE}[axis_along_first={first},facing={}]", facing.name());
    Some(prop(&fitted(&text, shaft?), "axis_along_first") == Some("true"))
}

/// `GantryShaftBlock.getStateForPlacement`: which way it faces after the one behind it, or the one
/// that was clicked.
pub fn shaft_facing(facing: Dir, sneaking: bool, behind: Option<&str>, clicked: Option<&str>) -> Dir {
    let model = behind.filter(|t| id_of(t) == SHAFT).or(clicked).filter(|t| id_of(t) == SHAFT);
    match model.and_then(facing_of).filter(|f| f.axis() == facing.axis()) {
        Some(other) if sneaking => other.opposite(),
        Some(other) => other,
        None => facing,
    }
}

fn joined(text: Option<&str>, facing: Dir) -> bool {
    text.is_some_and(|t| id_of(t) == SHAFT && facing_of(t) == Some(facing))
}

/// `shouldBePowered`, but for the signal of the shaft itself.
pub fn powered_by_next(pos: Pos, facing: Dir, read: impl Fn(Pos) -> Option<String>) -> bool {
    [facing, facing.opposite()].into_iter().any(|d| {
        let next = read(add(pos, d.vector()));
        joined(next.as_deref(), facing) && next.is_some_and(|t| prop(&t, "powered") == Some("true"))
    })
}

/// `GantryShaftBlock.neighborChanged`: the shafts that change, and whether their neighbours hear.
fn power_changes(
    pos: Pos,
    text: &str,
    read: impl Fn(Pos) -> Option<String>,
    signal: impl Fn(Pos) -> bool,
) -> (Vec<(Pos, String)>, bool) {
    let none = (Vec::new(), false);
    let Some(facing) = facing_of(text).filter(|_| id_of(text) == SHAFT) else { return none };
    let powered = |t: &str| prop(t, "powered") == Some("true");
    let (was, now) = (powered(text), signal(pos));
    if !was && !now && powered_by_next(pos, facing, &read) {
        return (vec![(pos, with(text, "powered", "true"))], true);
    }
    if was == now {
        return none;
    }
    let mut out = Vec::new();
    for d in [facing, facing.opposite()] {
        let mut next = add(pos, d.vector());
        while let Some(there) = read(next).filter(|t| joined(Some(t), facing)) {
            if !now && powered(&there) && signal(next) {
                return none;
            }
            if powered(&there) == now {
                break;
            }
            out.push((next, with(&there, "powered", if now { "true" } else { "false" })));
            next = add(next, d.vector());
        }
    }
    out.push((pos, with(text, "powered", if now { "true" } else { "false" })));
    (out, false)
}

fn flags(loud: bool) -> BlockUpdateFlags {
    if loud { BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS } else { BlockUpdateFlags::CLIENTS }
}

/// `GantryShaftBlock.onWrenched`: it looks at its signal again.
pub fn wrenched(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let Some(text) = block_string(&*host, level, pos).filter(|t| id_of(t) == SHAFT) else { return };
    let (changes, loud) = {
        let read: &dyn Host = &*host;
        power_changes(pos, &text, |p| block_string(read, level, p), |p| level.has_neighbor_signal(read, p))
    };
    for (pos, text) in changes {
        if let Some(new) = host.block_state_id(&text) {
            let _ = level.set_block(host, pos, new, flags(loud));
        }
    }
}

struct ShaftPart;

impl BlockPart for ShaftPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::UpdateShape), Some(HookId::NeighborChanged)]
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let facing = facing_of(&text)?;
        let neighbour = level.state_string(event.neighbour).filter(|t| id_of(t) == SHAFT);
        let old = part_of(prop(&text, "part")?);
        let side = crate::dir_from_api(event.direction);
        let new = old.neighbor_changed(facing, side, neighbour.as_deref().and_then(facing_of));
        (new != old).then(|| level.block_state_id(&with(&text, "part", part_name(new))))?
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let pos = at(event.pos);
        let Some(text) = level.state_string(event.state) else { return };
        let (changes, loud) = power_changes(
            pos,
            &text,
            |p| level.block_state(p).and_then(|b| level.state_string(b)),
            |p| level.has_neighbor_signal(p),
        );
        for (pos, text) in changes {
            if let Some(new) = level.block_state_id(&text) {
                level.set_block(pos, new, flags(loud));
            }
        }
    }
}

struct CarriagePart;

impl BlockPart for CarriagePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::CanSurvive), Some(HookId::UpdateShape), Some(HookId::NeighborChanged)]
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let facing = facing_of(&level.state_string(event.state)?)?;
        let there = level.block_state(add(at(event.pos), facing.opposite().vector()))?;
        Some(holds(level.state_string(there).as_deref(), facing))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        if facing_of(&text)? != crate::dir_from_api(event.direction).opposite() {
            return None;
        }
        let new = fitted(&text, &level.state_string(event.neighbour)?);
        (new != text).then(|| level.block_state_id(&new))?
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let pos = at(event.pos);
        let Some(facing) = level.state_string(event.state).and_then(|t| facing_of(&t)) else { return };
        let under = level.block_state(add(pos, facing.opposite().vector())).and_then(|b| level.state_string(b));
        if !holds(under.as_deref(), facing) {
            let _in = crate::dims::enter(event.dimension);
            if let Ok(mut st) = crate::state().lock() {
                st.kinetics.pending_breaks.push(pos);
            }
        }
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let key = registrar.block_key(SHAFT);
    registrar.block_part(key, ShaftPart);
    let key = registrar.block_key(CARRIAGE);
    registrar.block_part(key, CarriagePart);
}

/// The number of the model of a shaft in [`shaft_models`].
pub fn shaft_model(rail: &Rail) -> usize {
    let flipped = rail.facing.vector().iter().sum::<i32>() < 0;
    let part = [Part::Start, Part::Middle, Part::End, Part::Single].iter().position(|p| *p == rail.part);
    part.unwrap_or(3) * 4 + usize::from(rail.powered) * 2 + usize::from(flipped)
}

/// The same for one on its own.
pub fn single_model(facing: Dir, powered: bool) -> usize {
    shaft_model(&Rail { facing, part: Part::Single, powered, seen: (0.0, 0.0), check: false })
}

/// `AllPartialModels.GANTRY_SHAFTS`
pub fn shaft_models() -> impl Iterator<Item = String> {
    ["start", "middle", "end", "single"].into_iter().flat_map(|part| {
        [(false, false), (false, true), (true, false), (true, true)].map(|(powered, flipped)| {
            if !powered && !flipped {
                return format!("create:block/gantry_shaft/block_{part}");
            }
            let (powered, flipped) = (if powered { "_powered" } else { "" }, if flipped { "_flipped" } else { "" });
            format!("create:block/gantry_shaft_{part}{powered}{flipped}")
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shaft(facing: &str, powered: bool) -> String {
        format!("{SHAFT}[facing={facing},part=single,powered={powered}]")
    }

    #[test]
    fn carriages_turn_their_shaft_away_from_the_rail() {
        let none = [false; 6];
        // On top of a rail along x its own shaft has to lie along z.
        assert_eq!(carriage_placement(Dir::Up, Dir::East, none, Some(&shaft("east", false))), Some(false));
        assert_eq!(carriage_placement(Dir::Up, Dir::East, none, Some(&shaft("north", false))), Some(true));
        assert_eq!(carriage_placement(Dir::Up, Dir::East, none, Some(&shaft("up", false))), None);
        assert_eq!(carriage_placement(Dir::Up, Dir::East, none, Some("create:shaft[axis=x]")), None);
    }

    #[test]
    fn shafts_go_the_way_of_the_line() {
        let other = shaft("west", false);
        assert_eq!(shaft_facing(Dir::East, false, None, Some(&other)), Dir::West);
        assert_eq!(shaft_facing(Dir::East, true, None, Some(&other)), Dir::East);
        assert_eq!(shaft_facing(Dir::East, false, Some(&shaft("east", false)), Some(&other)), Dir::East);
        assert_eq!(shaft_facing(Dir::North, false, None, Some(&other)), Dir::North);
    }

    #[test]
    fn a_signal_goes_along_the_line() {
        let line = |powered: bool, facings: [&'static str; 4]| {
            move |p: Pos| facings.get(p[0] as usize).map(|f| shaft(f, powered)).filter(|_| p[1] == 0 && p[2] == 0)
        };
        let off = line(false, ["east", "east", "east", "west"]);
        let (changes, loud) = power_changes([1, 0, 0], &shaft("east", false), off, |p| p == [1, 0, 0]);
        let mut at: Vec<i32> = changes.iter().map(|c| c.0[0]).collect();
        at.sort();
        assert_eq!((at, loud), (vec![0, 1, 2], false));
        assert!(changes.iter().all(|c| c.1.contains("powered=true")));
        // Another signal further on keeps the line powered.
        let on = line(true, ["east", "east", "east", "west"]);
        assert!(power_changes([1, 0, 0], &shaft("east", true), on, |p| p == [2, 0, 0]).0.is_empty());
        assert_eq!(power_changes([1, 0, 0], &shaft("east", true), on, |_| false).0.len(), 3);
        // A new one takes over what the line has.
        assert!(power_changes([1, 0, 0], &shaft("east", false), on, |_| false).1);
    }

    #[test]
    fn every_shaft_has_a_model() {
        let models: Vec<String> = shaft_models().collect();
        let rail = |facing, part, powered| Rail { facing, part, powered, seen: (0.0, 0.0), check: false };
        assert_eq!(models.len(), 16);
        assert_eq!(models[shaft_model(&rail(Dir::East, Part::End, false))], "create:block/gantry_shaft/block_end");
        assert_eq!(models[shaft_model(&rail(Dir::Down, Part::Start, true))], "create:block/gantry_shaft_start_powered_flipped");
    }
}
