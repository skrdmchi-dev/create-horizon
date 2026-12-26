//! Horizon side of pipes, pumps and valves: placing and joining them, the Wrench, casings, what is
//! behind their ends, and their looks.
use mod_api::{
    BlockFace, BlockPart, BlockState, BlockUpdateFlags, ClientHost, CrosshairTarget, HookId, HostBlockStates, LevelHost,
    LevelRef, LevelTicksHost, LightCoords, ModelInstance, ModelRef, Overlay, ParticleKey, ParticleOptions,
    PlacementSource, ServerHost, SoundSource, StateForPlacementEvent, SupportType, UpdateShapeEvent, WorldDrawContext,
};

use crate::basin_hooks::emptied;
use crate::belt_hooks::block_string;
use crate::engine::basin::{Fluid, FluidRequest};
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::fan_hooks::unit;
use crate::funnels::Slot;
use crate::hose_hooks::World;
use crate::pipes::{self, Access, ENCASED, GLASS, Kind, PIPE, Pipes, Pos, SMART, Shape, VALVE};
use crate::recipes::MachineStorage;
use crate::tunnels::add;
use crate::world_kinetics::KineticWorld;
use crate::{CreateState, dir_from_api, horizontal_from_yaw, is_replaceable_state, nearest_look, state};


fn both() -> BlockUpdateFlags {
    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS
}

fn prop<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    let props = state.split_once('[')?.1.trim_end_matches(']');
    props.split(',').find_map(|p| p.split_once('=').filter(|p| p.0 == key).map(|p| p.1))
}

fn facing_of(state: &str) -> Option<Dir> {
    Dir::ALL.into_iter().find(|d| Some(d.name()) == prop(state, "facing"))
}

fn six_way(id: &str, ports: [bool; 6], wet: Option<bool>) -> String {
    let [down, up, north, south, west, east] = ports;
    let wet = wet.map_or(String::new(), |w| format!(",waterlogged={w}"));
    format!("{id}[down={down},east={east},north={north},south={south},up={up}{wet},west={west}]")
}

fn is_wet(state: &str) -> bool {
    state.contains("waterlogged=true")
}

// ---------------------------------------------------------------------------------------------
// Placing
// ---------------------------------------------------------------------------------------------

pub struct PipePart;

/// Where a player looks: the nearest direction, the horizontal one, and whether they sneak.
fn looking(source: &PlacementSource, face: Dir) -> (Dir, Dir, bool) {
    match *source {
        PlacementSource::Player { yaw, pitch, sneaking } => (nearest_look(yaw, pitch), horizontal_from_yaw(yaw), sneaking),
        PlacementSource::Directional { direction } => {
            let d = dir_from_api(direction);
            (d, if d.axis() == Axis::Y { Dir::North } else { d }, false)
        }
        _ => (face.opposite(), Dir::North, false),
    }
}

/// `PumpBlock.getStateForPlacement`: turns towards a pipe beside it.
pub fn pump_facing(look: Dir, sneaking: bool, connects: impl Fn(Dir) -> bool) -> Dir {
    let target = if sneaking { look } else { look.opposite() };
    let away = |d: Dir| if d == target { 0 } else if d == target.opposite() { 2 } else { 1 };
    let best = Dir::ALL.into_iter().filter(|&d| connects(d)).rev().min_by_key(|&d| away(d));
    best.filter(|b| b.axis() != target.axis() && !sneaking).unwrap_or(target)
}

/// `DirectionalAxisKineticBlock.getStateForPlacement` of a Fluid Valve: its facing and
/// `axis_along_first`.
fn valve_state(look: Dir, horizontal: Dir, sneaking: bool, shaft: impl Fn(Dir) -> bool, pipe: impl Fn(Dir) -> bool) -> (Dir, bool) {
    let facing = if sneaking { look } else { look.opposite() };
    let along = if facing.axis() == Axis::Y {
        let mut preferred: Option<Dir> = None;
        for side in [Dir::North, Dir::East, Dir::South, Dir::West] {
            if !shaft(side) && !pipe(side.clockwise(Axis::Y)) {
                continue;
            }
            if preferred.is_some_and(|p| p.axis() != side.axis()) {
                preferred = None;
                break;
            }
            preferred = Some(side);
        }
        preferred.unwrap_or(horizontal).axis() == Axis::X
    } else {
        let beside = if facing.axis() == Axis::X { Dir::South } else { Dir::East };
        let turned = shaft(Dir::Up) || shaft(Dir::Down) || pipe(beside) || pipe(beside.opposite());
        facing.axis() == if turned { Axis::X } else { Axis::Z }
    };
    (facing, along)
}

/// `SmartFluidPipeBlock.getStateForPlacement`: its face and facing.
fn smart_state(look: Dir, horizontal: Dir, connects: impl Fn(Dir) -> bool) -> (&'static str, Dir) {
    let (mut face, mut facing) = match look {
        Dir::Up => ("ceiling", horizontal),
        Dir::Down => ("floor", horizontal),
        side => ("wall", side.opposite()),
    };
    let mut axes = Dir::ALL.into_iter().filter(|&d| connects(d)).map(Dir::axis);
    if let Some(axis) = axes.next()
        && axes.all(|a| a == axis)
    {
        if axis == Axis::Y {
            face = "wall";
            facing = facing.opposite();
        } else {
            if face == "wall" {
                face = "floor";
            }
            // The last of `getNearestLookingDirections` on that axis is the one looked away from.
            facing = if horizontal.axis() == axis {
                horizontal
            } else if axis == Axis::X {
                Dir::East
            } else {
                Dir::South
            };
        }
    }
    (face, facing)
}

impl BlockPart for PipePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::UpdateShape)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let _in = crate::dims::enter(event.dimension);
        let own = level.state_string(event.state)?;
        let id = own.split('[').next()?;
        let ctx = event.context;
        let pos = [ctx.pos.x, ctx.pos.y, ctx.pos.z];
        let read = |at: Pos| level.block_state(at).and_then(|s| level.state_string(s));
        let connects = |d: Dir| read(add(pos, d.vector())).is_some_and(|s| joins(add(pos, d.vector()), &s, d));
        let (look, horizontal, sneaking) = looking(&ctx.source, dir_from_api(ctx.face));
        let wet = read(pos).is_some_and(|s| s == "minecraft:water[level=0]");
        let new = match id {
            PIPE => six_way(PIPE, pipes::joined([false; 6], look, None, connects), Some(wet)),
            SMART => {
                let (face, facing) = smart_state(look, horizontal, connects);
                format!("{SMART}[face={face},facing={},waterlogged={wet}]", facing.name())
            }
            VALVE => {
                let shafts = state().lock().map(|st| {
                    Dir::ALL.map(|d| {
                        let node = st.kinetics.nodes.get(&add(pos, d.vector()));
                        node.is_some_and(|n| n.to_engine_node().shaft_port(d.opposite().vector()))
                    })
                });
                let shafts = shafts.unwrap_or_default();
                let (facing, along) = valve_state(look, horizontal, sneaking, |d| shafts[d as usize], connects);
                format!("{VALVE}[axis_along_first={along},enabled=false,facing={},waterlogged={wet}]", facing.name())
            }
            _ => return None,
        };
        Some(level.block_state_id(&new))
    }

    /// `FluidPipeBlock.updateShape`
    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let old = level.state_string(event.state)?;
        let shape = Shape::from_state(&old).filter(|s| s.kind == Kind::Pipe)?;
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        if crate::brackets::holds(pos) {
            return None;
        }
        let from = dir_from_api(event.direction);
        let ports = pipes::joined(shape.ports, from, Some(from.opposite()), |d| {
            let at = if d == from { Some(event.neighbour) } else { level.block_state(add(pos, d.vector())) };
            at.and_then(|s| level.state_string(s)).is_some_and(|s| joins(add(pos, d.vector()), &s, d))
        });
        (ports != shape.ports).then(|| level.block_state_id(&six_way(PIPE, ports, Some(is_wet(&old)))))?
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq)]
pub enum PipeClick {
    Dismantle,
    /// The block turns into this one: with a Wrench, or in a casing.
    Turn(String),
    /// Into a plain pipe, which looks for its neighbours: the way it went before.
    Uncover(Dir),
    Encase,
    /// A Wrench that changes nothing.
    Nothing,
    Filter,
}

/// `FluidPipeBlock.onWrenched`: the axis of the window, none where the click does nothing.
fn window_axis(shape: Shape, face: Dir, local: [f64; 3]) -> Option<Axis> {
    let away = |d: Dir| -> f64 {
        let v = d.vector();
        (0..3).map(|i| (f64::from(v[i]) + 0.5 - local[i]).powi(2)).sum()
    };
    let axis = shape.straight().or_else(|| {
        let sides = Dir::ALL.into_iter().filter(|d| d.axis() != face.axis());
        sides.min_by(|&a, &b| away(a).total_cmp(&away(b))).map(Dir::axis)
    })?;
    (axis != face.axis()).then_some(axis)
}

pub fn classify(state: &str, pos: Pos, held: Option<&str>, sneaking: bool, face: Dir, hit: [f64; 3]) -> Option<PipeClick> {
    let shape = Shape::from_state(state)?;
    let local: [f64; 3] = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    match held {
        Some("create:wrench") if sneaking => return Some(PipeClick::Dismantle),
        Some("create:wrench") => {}
        _ if sneaking => return None,
        Some("create:copper_casing") if matches!(shape.kind, Kind::Pipe | Kind::Glass) => return Some(PipeClick::Encase),
        _ => return hits_slot(state, local).then_some(PipeClick::Filter),
    }
    Some(match shape.kind {
        Kind::Pipe => match window_axis(shape, face, local) {
            Some(axis) => {
                PipeClick::Turn(format!("{GLASS}[alt=false,axis={},waterlogged={}]", axis.name(), is_wet(state)))
            }
            None => return None,
        },
        // `toRegularPipe`: the positive end of its axis.
        Kind::Glass => {
            PipeClick::Uncover([Dir::Up, Dir::South, Dir::East].into_iter().find(|&d| shape.open(d)).unwrap_or(Dir::Up))
        }
        Kind::Encased => PipeClick::Uncover(Dir::ALL.into_iter().find(|&d| shape.open(d)).unwrap_or(Dir::Up)),
        Kind::Pump { facing } => {
            PipeClick::Turn(state.replace(&format!("facing={}", facing.name()), &format!("facing={}", facing.opposite().name())))
        }
        Kind::Smart if face.axis() == Axis::Y => {
            let old = facing_of(state)?;
            let new = old.clockwise(Axis::Y);
            PipeClick::Turn(state.replace(&format!("facing={}", old.name()), &format!("facing={}", new.name())))
        }
        Kind::Smart => PipeClick::Nothing,
        // `IWrenchable.getRotatedBlockState`
        Kind::Valve { .. } => {
            let old = facing_of(state)?;
            let along = prop(state, "axis_along_first") == Some("true");
            let (new, flip) = if old.axis() == face.axis() {
                (old, true)
            } else {
                (old.clockwise(face.axis()), face.axis() == Axis::Y)
            };
            PipeClick::Turn(
                state
                    .replace(&format!("facing={}", old.name()), &format!("facing={}", new.name()))
                    .replace(&format!("first={along}"), &format!("first={}", along ^ flip)),
            )
        }
    })
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, old: &str, player: u128, click: PipeClick) {
    let Some(shape) = Shape::from_state(old) else { return };
    let at = pos.map(|v| f64::from(v) + 0.5);
    if let Ok(mut st) = state().lock() {
        crate::adopt_block(&*host, level, &mut st, pos);
    }
    let set = |host: &mut dyn ServerHost, new: &str| {
        host.block_state_id(new).is_some_and(|new| level.set_block(host, pos, new, both()).unwrap_or(false))
    };
    match click {
        PipeClick::Dismantle => crate::funnel_hooks::dismantle(host, level, pos, player),
        PipeClick::Nothing => {}
        PipeClick::Filter => {
            if let Ok(mut st) = state().lock() {
                st.pending_filters.push((pos, crate::funnel_hooks::FilterChange::Item { player }));
            }
        }
        PipeClick::Turn(new) => {
            if set(host, &new) && shape.kind != Kind::Pipe {
                // `WRENCH_ROTATE`
                let pitch = state().lock().map_or(1.0, |mut st| unit(&mut st.belt_random)) + 0.5;
                let sound = "minecraft:block.wooden_trapdoor.close";
                let _ = level.play_sound(host, sound, at, SoundSource::Blocks, 0.25, 1.25 * pitch);
            }
        }
        PipeClick::Uncover(way) => {
            if shape.kind == Kind::Encased
                && let Some(state) = level.block_state(host, pos)
            {
                let _ = level.block_break_effect(host, pos, state);
            }
            reshape(host, level, pos, old, way, None);
        }
        PipeClick::Encase => {
            if set(host, &six_way(ENCASED, shape.ports, None)) && shape.kind == Kind::Pipe {
                let sound = "minecraft:block.copper.place";
                let _ = level.play_sound(host, sound, at, SoundSource::Blocks, 1.0, 0.8);
            }
        }
    }
}

/// `FluidPipeBlock.canConnectTo` for the block at `at`, on `side` of the pipe.
pub fn joins(at: Pos, state: &str, side: Dir) -> bool {
    pipes::connects_to(state, side) && crate::brackets::lets_connect(state, || crate::brackets::holds(at), side)
}

/// `FluidPipeBlock.updateBlockState` for the block `old` at `pos`, which becomes a plain pipe.
pub fn reshape(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, old: &str, way: Dir, ignore: Option<Dir>) {
    let Some(shape) = Shape::from_state(old) else { return };
    let ports = pipes::joined(shape.ports, way, ignore, |d| {
        let at = add(pos, d.vector());
        block_string(host, level, at).is_some_and(|s| joins(at, &s, d))
    });
    if shape.kind == Kind::Pipe && ports == shape.ports {
        return;
    }
    if let Some(new) = host.block_state_id(&six_way(PIPE, ports, Some(is_wet(old)))) {
        let _ = level.set_block(host, pos, new, both());
    }
}

/// `updateNeighbourShapes`: the pipes around `pos` look at it again.
pub fn reshape_around(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    for side in Dir::ALL {
        let at = add(pos, side.vector());
        let Some(old) = block_string(host, level, at).filter(|s| s.split('[').next() == Some(PIPE)) else { continue };
        if !crate::brackets::holds(at) {
            reshape(host, level, at, &old, side.opposite(), Some(side));
        }
    }
}

/// `SmartPipeFilterSlot`
pub fn filter_slot(state: &str) -> Option<Slot> {
    if !state.starts_with(SMART) {
        return None;
    }
    let (y, z, x_rot) = match prop(state, "face") {
        Some("ceiling") => (0.55, 4.6, -45.0),
        Some("wall") => (11.4, 0.55, 45.0),
        _ => (15.45, 4.625, 45.0),
    };
    let angle = angle_of(facing_of(state)?) + if prop(state, "face") == Some("wall") { 180.0 } else { 0.0 };
    let (sin, cos) = (angle as f32).to_radians().sin_cos();
    let out = z / 16.0 - 0.5;
    Some(Slot { centre: [0.5 + out * sin, y / 16.0, 0.5 + out * cos], y_rot: angle, x_rot })
}

/// `AngleHelper.horizontalAngle`
fn angle_of(facing: Dir) -> f32 {
    match facing {
        Dir::North => 180.0,
        Dir::West => -90.0,
        Dir::East => 90.0,
        _ => 0.0,
    }
}

fn hits_slot(state: &str, local: [f64; 3]) -> bool {
    filter_slot(state).is_some_and(|slot| crate::tunnels::hits(slot, local))
}

/// The filter slot of a Smart Fluid Pipe under the crosshair.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<(Pos, Slot)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else { return None };
    let pos = [pos.x, pos.y, pos.z];
    let state = host.block_state_string(state)?;
    let aimed = hits_slot(&state, std::array::from_fn(|i| hit.point[i] - f64::from(pos[i])));
    (aimed && !host.is_key_down("key.keyboard.left.shift")).then_some(pos).zip(filter_slot(&state))
}

// ---------------------------------------------------------------------------------------------
// The server tick
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct PipeWrites {
    blocks: Vec<(Pos, String)>,
    collisions: Vec<(Pos, Option<&'static str>)>,
    pours: Vec<(Pos, Dir, String)>,
    hoses: crate::hose_hooks::HoseWrites,
}

struct Around<'a> {
    host: &'a dyn ServerHost,
    level: LevelRef,
    storage: &'a mut MachineStorage,
    kinetics: &'a KineticWorld,
    filters: std::collections::HashMap<Pos, String>,
    writes: &'a mut PipeWrites,
    time: u64,
}

impl Access for Around<'_> {
    fn loaded(&self, pos: Pos) -> bool {
        self.level.block_state(self.host, pos).is_some()
    }

    fn state(&self, pos: Pos) -> Option<String> {
        let written = self.writes.blocks.iter().rev().find(|w| w.0 == pos);
        written.map(|w| w.1.clone()).or_else(|| block_string(self.host, self.level, pos))
    }

    fn blocks(&self, pos: Pos, side: Dir) -> bool {
        let Some(state) = self.level.block_state(self.host, pos) else { return false };
        self.host.block_in_tag(state.block(), "create:fan_transparent") != Some(true)
            && self.level.block_face_sturdy(self.host, pos, block_face(side), SupportType::Full) == Some(true)
    }

    fn replaceable(&self, pos: Pos) -> bool {
        if let Some(written) = self.writes.blocks.iter().rev().find(|w| w.0 == pos) {
            return is_replaceable_state(&written.1) || pipes::world_fluid(&written.1).is_some();
        }
        let state = self.level.block_state(self.host, pos);
        state.and_then(|s| self.host.block_states().replaceable(s)).unwrap_or(false)
    }

    fn tank(&self, pos: Pos, side: Dir) -> Option<Pos> {
        let s = &self.storage;
        if s.tanks.get(pos).is_some() {
            return s.tanks.controller(pos);
        }
        let there = s.basins.contains_key(&pos)
            || side != Dir::Up && s.drains.contains_key(&pos)
            || side != Dir::Down && s.spouts.contains_key(&pos)
            || block_string(self.host, self.level, pos).is_some_and(|b| pipes::has_tank(&b, side));
        there.then_some(pos)
    }

    fn held(&self, pos: Pos) -> bool {
        self.storage.brackets.contains_key(&pos)
    }

    fn contents(&mut self, at: Pos) -> Vec<(String, u32)> {
        if let Some(hose) = self.storage.hoses.get_mut(&at) {
            let mut world = World { host: self.host, level: self.level, writes: &mut self.writes.hoses };
            return hose.contents(&mut world, at).into_iter().collect();
        }
        let s = &self.storage;
        if let Some((id, amount)) = s.tanks.fluid(at) {
            vec![(id.to_owned(), amount)]
        } else if let Some(basin) = s.basins.get(&at) {
            [2, 3, 0, 1].iter().filter_map(|&t| basin.core.fluid(t)).map(|f| (f.key.clone(), f.amount)).collect()
        } else {
            let tank = s.drains.get(&at).map(|d| &d.tank).or_else(|| s.spouts.get(&at).map(|s| &s.tank));
            tank.and_then(|t| t.fluid.clone()).into_iter().collect()
        }
    }

    fn drain(&mut self, at: Pos, fluid: Option<&str>, amount: u32, simulate: bool) -> Option<(String, u32)> {
        let s = &mut self.storage;
        if let Some(hose) = s.hoses.get_mut(&at) {
            let mut world = World { host: self.host, level: self.level, writes: &mut self.writes.hoses };
            return hose.drain(&mut world, at, fluid, amount, simulate);
        }
        if s.tanks.get(at).is_some() {
            s.tanks.fluid(at).filter(|f| fluid.is_none_or(|w| w == f.0))?;
            return s.tanks.drain(at, amount, simulate);
        }
        if let Some(basin) = s.basins.get_mut(&at) {
            let exact = fluid.map(|f| Fluid { key: f.to_owned(), amount });
            let request = exact.as_ref().map_or(FluidRequest::Any(amount), FluidRequest::Exact);
            basin.changed |= !simulate;
            return basin.core.drain_fluid(request, simulate).returned.map(|f| (f.key, f.amount)).filter(|f| f.1 > 0);
        }
        let tank = match s.drains.get_mut(&at) {
            Some(drain) => &mut drain.tank,
            None => &mut s.spouts.get_mut(&at)?.tank,
        };
        let (id, there) = tank.fluid.as_mut().filter(|f| fluid.is_none_or(|w| w == f.0))?;
        let out = (id.clone(), amount.min(*there));
        if !simulate {
            *there -= out.1;
            if *there == 0 {
                tank.fluid = None;
            }
        }
        (out.1 > 0).then_some(out)
    }

    fn fill(&mut self, at: Pos, fluid: &str, amount: u32, simulate: bool) -> u32 {
        let s = &mut self.storage;
        if let Some(hose) = s.hoses.get_mut(&at) {
            let mut world = World { host: self.host, level: self.level, writes: &mut self.writes.hoses };
            return hose.fill(&mut world, at, fluid, amount, simulate);
        }
        if s.tanks.get(at).is_some() {
            return s.tanks.fill(at, fluid, amount, simulate);
        }
        // An Item Drain only gives.
        if s.drains.contains_key(&at) {
            return 0;
        }
        if let Some(spout) = s.spouts.get_mut(&at) {
            let there = spout.tank.amount();
            if spout.tank.fluid.as_ref().is_some_and(|f| f.0 != fluid) {
                return 0;
            }
            let amount = amount.min(spout.tank.capacity.saturating_sub(there));
            if !simulate && amount > 0 {
                spout.tank.fluid = Some((fluid.to_owned(), there + amount));
            }
            return amount;
        }
        let basin = s.basin(at);
        basin.changed |= !simulate;
        basin.core.fill_input_fluid(&Fluid { key: fluid.to_owned(), amount }, simulate)
    }

    fn speed(&self, pos: Pos) -> f32 {
        self.kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm)
    }

    fn filter(&self, pos: Pos, fluid: &str) -> bool {
        // `FilterItemStack.test`: only what empties into a fluid lets that one through.
        self.filters.get(&pos).is_none_or(|item| emptied(item).is_some_and(|e| e.2 == fluid))
    }

    fn set_state(&mut self, pos: Pos, state: String) {
        self.writes.blocks.push((pos, state));
    }

    fn collide(&mut self, pos: Pos, block: Option<&'static str>) {
        self.writes.collisions.push((pos, block));
    }

    fn pour_over(&mut self, pos: Pos, side: Dir, fluid: &str) {
        if self.time % 5 == 0 {
            self.writes.pours.push((pos, side, fluid.to_owned()));
        }
    }

    fn time(&self) -> u64 {
        self.time
    }
}

fn block_face(side: Dir) -> BlockFace {
    match side {
        Dir::Down => BlockFace::Down,
        Dir::Up => BlockFace::Up,
        Dir::North => BlockFace::North,
        Dir::South => BlockFace::South,
        Dir::West => BlockFace::West,
        Dir::East => BlockFace::East,
    }
}

pub fn tick(host: &dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut PipeWrites) {
    crate::hose_hooks::tick(host, level, st, &mut writes.hoses);
    if st.storage.pipes.is_empty() {
        return;
    }
    let mut pipes = std::mem::take(&mut st.storage.pipes);
    let filters = pipes.iter().filter_map(|(pos, p)| Some((pos, p.filter.clone()?))).collect();
    let time = st.tick_counter;
    let mut around = Around { host, level, storage: &mut st.storage, kinetics: &st.kinetics, filters, writes, time };
    pipes.tick(&mut around);
    st.storage.pipes = pipes;
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: PipeWrites) {
    for (pos, new) in writes.blocks {
        if let Some(state) = host.block_state_id(&new) {
            let _ = level.set_block(host, pos, state, both());
        }
    }
    for (pos, block) in writes.collisions {
        let _ = level.destroy_block(host, pos, true, None, true);
        if let Some(state) = block.and_then(|b| host.block_state_id(b)) {
            let _ = level.set_block(host, pos, state, both());
        }
    }
    for (pos, side, fluid) in writes.pours {
        pour(host, level, pos, side, fluid == "minecraft:water");
    }
    crate::hose_hooks::apply_writes(host, level, writes.hoses);
    crate::brackets::apply_writes(host, level);
}

/// `WaterEffectHandler` and `LavaEffectHandler`
fn pour(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, side: Dir, water: bool) {
    let depth = if side == Dir::Down { 2 } else { 1 };
    let low = [pos[0], pos[1] - depth, pos[2]];
    let ends = (low.map(f64::from), pos.map(|v| f64::from(v) + 1.0));
    for entity in level.entities_in(host, ends.0, ends.1).unwrap_or_default() {
        let burns = entity.fire_ticks(host).unwrap_or(0);
        if water && burns > 0 {
            entity.clear_fire(host);
        } else if !water && burns < 60 && entity.fire_immune(host) == Some(false) {
            entity.set_remaining_fire_ticks(host, 60);
        }
    }
    if !water {
        return;
    }
    for x in 0..2 {
        for y in 0..depth + 2 {
            for z in 0..2 {
                let at = [low[0] + x, low[1] + y, low[2] + z];
                let Some(state) = block_string(host, level, at) else { continue };
                let id = state.split('[').next().unwrap_or_default();
                if matches!(id, "minecraft:fire" | "minecraft:soul_fire") {
                    level.remove_block(host, at, false);
                } else if state.contains("lit=true") && (id.ends_with("candle") || id.ends_with("candle_cake") || id.ends_with("campfire")) {
                    if id.ends_with("campfire") {
                        level.level_event(host, 1009, at, 0);
                    }
                    if let Some(new) = host.block_state_id(&state.replace("lit=true", "lit=false")) {
                        let _ = level.set_block(host, at, new, both());
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

const RIMS: [&str; 4] = ["connection", "rim_connector", "rim", "drain"];

/// Everything drawn besides the block models.
#[derive(Clone, Debug, Default)]
pub struct PipeModels {
    /// By part and side.
    rims: Vec<Vec<Option<ModelRef>>>,
    casing: Option<ModelRef>,
    pointer: Option<ModelRef>,
    /// Per fluid: the front of the stream, then its first and second half, 1 to 8 pixels long.
    streams: Vec<Vec<Option<ModelRef>>>,
}

fn rim_ids(part: &str) -> impl Iterator<Item = String> {
    Dir::ALL.into_iter().map(move |d| format!("create:block/fluid_pipe/{part}/{}", d.name()))
}

fn stream_ids(fluid: &str) -> impl Iterator<Item = String> {
    let halves = (0..2).flat_map(move |half| (1..9).map(move |n| format!("create:block/fluid_tile/{fluid}_stream_{half}_{n}")));
    std::iter::once(format!("create:block/fluid_tile/{fluid}_end")).chain(halves)
}

pub fn model_ids() -> Vec<String> {
    let mut ids: Vec<String> = RIMS.iter().flat_map(|r| rim_ids(r)).collect();
    ids.extend(["create:block/fluid_pipe/casing".into(), "create:block/fluid_valve/pointer".into()]);
    ids.extend(crate::tank_hooks::TILES.iter().flat_map(|t| stream_ids(t.1)));
    ids
}

impl PipeModels {
    pub fn resolve(get: impl Fn(&str) -> Option<ModelRef>) -> Self {
        Self {
            rims: RIMS.iter().map(|r| rim_ids(r).map(|id| get(&id)).collect()).collect(),
            casing: get("create:block/fluid_pipe/casing"),
            pointer: get("create:block/fluid_valve/pointer"),
            streams: crate::tank_hooks::TILES.iter().map(|t| stream_ids(t.1).map(|id| get(&id)).collect()).collect(),
        }
    }
}

/// Something along +y from the middle of a block's floor, turned to go along `way`, moved `by`
/// along it and stretched.
fn along(way: Dir, by: f32, stretch: f32) -> [f32; 12] {
    let v = way.vector().map(|c| c as f32);
    let a = if way.axis() == Axis::X { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let c = [a[1] * v[2] - a[2] * v[1], a[2] * v[0] - a[0] * v[2], a[0] * v[1] - a[1] * v[0]];
    let mut m = [0.0; 12];
    for i in 0..3 {
        m[i * 4] = a[i];
        m[i * 4 + 1] = v[i] * stretch;
        m[i * 4 + 2] = c[i];
        m[i * 4 + 3] = 0.5 - 0.5 * a[i] - 0.5 * c[i] + v[i] * (by - 0.5);
    }
    m
}

const IDENTITY: [f32; 12] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];

pub fn draw(host: &dyn ClientHost, models: &PipeModels, pipes: &Pipes, partial: f32, draw: &mut dyn WorldDrawContext) {
    if pipes.is_empty() {
        return;
    }
    let level = host.client_session().client_level();
    let mut rims = vec![vec![Vec::new(); 6]; RIMS.len()];
    let mut casings = Vec::new();
    let mut pointers = Vec::new();
    let mut streams: Vec<Vec<Vec<ModelInstance>>> = vec![vec![Vec::new(); 17]; crate::tank_hooks::TILES.len()];
    for (pos, pipe) in pipes.iter() {
        let light = crate::render::sample_light(host, level, pos);
        let copy = |transform, color, light| ModelInstance::new(pos.map(f64::from), transform, color, light, Overlay::NONE);
        for (side, rim) in pipe.rims.iter().enumerate() {
            for (part, shown) in [rim.connection, rim.connector, rim.rim, rim.drain].into_iter().enumerate() {
                if shown {
                    rims[part][side].push(copy(IDENTITY, 0xFFFF_FFFF, light));
                }
            }
        }
        if pipe.shape.cased() {
            casings.push(copy(IDENTITY, 0xFFFF_FFFF, light));
        }
        if let (Kind::Valve { facing, .. }, Some(pipe_axis)) = (pipe.shape.kind, pipe.shape.straight()) {
            let turned = pipe.pointer[0] + (pipe.pointer[1] - pipe.pointer[0]) * partial;
            pointers.push(copy(crate::render::valve_pointer(facing, angle_of(facing), pipe_axis, turned), 0xFFFF_FFFF, light));
        }
        if pipe.shape.kind != Kind::Glass {
            continue;
        }
        for side in Dir::ALL {
            let Some(flow) = pipe.sides[side as usize].as_ref().and_then(|c| c.flow.as_ref()) else { continue };
            let progress = flow.at(partial);
            // Where nothing goes on from a full stream, its front stays visible.
            let ends = if flow.inbound {
                pipe.sides[side.opposite() as usize].as_ref().is_none_or(|c| c.flow.is_none())
            } else {
                let next = pipes.get(add(pos, side.vector())).and_then(|p| p.sides[side.opposite() as usize].as_ref());
                next.and_then(|c| c.flow.as_ref()).is_none_or(|f| !f.inbound && !f.complete)
            };
            let fluid = crate::tank_hooks::TILES.iter().position(|t| t.0 == flow.fluid).unwrap_or(0);
            let color = crate::tank_hooks::TILES[fluid].2;
            let light = if flow.fluid == "minecraft:lava" { LightCoords::FULL_BRIGHT } else { light };
            let (way, start, half) = if flow.inbound { (side.opposite(), 0.0, 0) } else { (side, 0.5, 1) };
            let long = progress.clamp(0.0, 1.0) * 8.0;
            if long <= 0.0 {
                continue;
            }
            let pixels = long.ceil();
            streams[fluid][half * 8 + pixels as usize].push(copy(along(way, start, long / pixels), color, light));
            if progress < 1.0 || ends {
                streams[fluid][0].push(copy(along(way, start + long / 16.0, 1.0), color, light));
            }
        }
    }
    let mut submit = |model: Option<ModelRef>, copies: &[ModelInstance]| {
        if let Some(model) = model.filter(|_| !copies.is_empty()) {
            let _ = draw.draw_model_instances(model, copies);
        }
    };
    submit(models.casing, &casings);
    submit(models.pointer, &pointers);
    for (models, copies) in models.rims.iter().zip(&rims).chain(models.streams.iter().zip(&streams)) {
        for (model, copies) in models.iter().zip(copies) {
            submit(*model, copies);
        }
    }
}

/// `FluidFX.getFluidParticle`: crumbs of the still fluid.
fn fluid_particle(block: ParticleKey, fluid: &str) -> ParticleOptions {
    let (texture, tint) = match fluid {
        "minecraft:water" => ("minecraft:block/water_still".to_owned(), 0x3F_76E4),
        "minecraft:lava" => ("minecraft:block/lava_still".to_owned(), 0xFF_FFFF),
        other => (format!("create:fluid/{}_still", other.rsplit(':').next().unwrap_or_default()), 0xFF_FFFF),
    };
    ParticleOptions::block(block, texture, tint)
}

/// `PipeConnection.spawnParticles`: drops at the ends of pipes, on the client.
pub fn show_drops(host: &mut dyn ClientHost, keys: [ParticleKey; 3]) {
    let mut out = Vec::new();
    if let Ok(mut st) = state().lock() {
        let st = &mut *st;
        let drops = std::mem::take(&mut st.fluid_drops);
        out.extend(drops.into_iter().map(|(fluid, at, motion)| (fluid_particle(keys[0], &fluid), at, motion)));
        let Some(eye) = st.camera_pos else { return };
        for (pos, pipe) in st.storage.pipes.iter() {
            // `MAX_PARTICLE_RENDER_DISTANCE`
            if (0..3).map(|i| f64::from(pos[i] - eye[i]).powi(2)).sum::<f64>() > 400.0 {
                continue;
            }
            for side in Dir::ALL {
                let Some(connection) = &pipe.sides[side as usize] else { continue };
                let Some(flow) = &connection.flow else { continue };
                let open = connection.source == Some(pipes::Source::Open);
                let random = &mut st.belt_random;
                if !open && unit(random) >= 0.001 {
                    continue;
                }
                let v = side.vector().map(f64::from);
                let mut spread = |by: f64| [0; 3].map(|_| (f64::from(unit(random)) - 0.5) * 2.0 * by);
                let radius = 0.25 + 1.0 / 64.0;
                let (mut at, reach, slow) = if open {
                    (spread(radius * 0.75), 0.5 + spread(0.125)[0] + 0.125, 0.25)
                } else {
                    let r = spread(1.0);
                    let long = r.iter().map(|c| c * c).sum::<f64>().sqrt().max(1e-6);
                    (r.map(|c| (c / long).clamp(-radius, radius)), 0.45 + spread(1.0 / 32.0)[0] + 1.0 / 32.0, 0.05)
                };
                for i in 0..3 {
                    at[i] = if v[i] == 0.0 { at[i] } else { v[i] * reach };
                }
                let mut motion = at.map(|c| c * slow);
                let centre = pos.map(|c| f64::from(c) + 0.5);
                let mut spot: [f64; 3] = std::array::from_fn(|i| centre[i] + at[i]);
                if open && flow.inbound {
                    spot = std::array::from_fn(|i| spot[i] + motion[i]);
                    motion = std::array::from_fn(|i| (centre[i] + v[i] * 0.5 - spot[i]) / 16.0);
                }
                spot[1] -= 1.0 / 16.0;
                let options = match (open, flow.fluid.as_str()) {
                    (false, "minecraft:water") => ParticleOptions::simple(keys[1]),
                    (false, "minecraft:lava") => ParticleOptions::simple(keys[2]),
                    (_, fluid) => fluid_particle(keys[0], fluid),
                };
                out.push((options, spot, motion));
            }
        }
    }
    for (options, at, motion) in out {
        host.add_particle(&options, at, motion);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_wrench_opens_a_window_and_closes_it() {
        let pipe = six_way(PIPE, [false, false, false, false, true, true], Some(true));
        let click = |s: &str, face| classify(s, [0; 3], Some("create:wrench"), false, face, [0.5, 0.75, 0.5]);
        let glass = "create:glass_fluid_pipe[alt=false,axis=x,waterlogged=true]";
        assert_eq!(click(&pipe, Dir::Up), Some(PipeClick::Turn(glass.into())));
        assert_eq!(click(&pipe, Dir::East), None);
        assert_eq!(click(glass, Dir::Up), Some(PipeClick::Uncover(Dir::East)));
        let casing = classify(glass, [0; 3], Some("create:copper_casing"), false, Dir::Up, [0.0; 3]);
        assert_eq!(casing, Some(PipeClick::Encase));
        let pump = click("create:mechanical_pump[facing=up,waterlogged=false]", Dir::North);
        assert_eq!(pump, Some(PipeClick::Turn("create:mechanical_pump[facing=down,waterlogged=false]".into())));
    }

    #[test]
    fn pumps_and_valves_turn_towards_pipes() {
        assert_eq!(pump_facing(Dir::Down, false, |_| false), Dir::Up);
        assert_eq!(pump_facing(Dir::Down, false, |d| d == Dir::East), Dir::East);
        assert_eq!(pump_facing(Dir::Down, true, |d| d == Dir::East), Dir::Down);
        let (facing, along) = valve_state(Dir::Down, Dir::North, false, |_| false, |d| d == Dir::East);
        assert_eq!((facing, pipes::valve_axis(facing, along)), (Dir::Up, Axis::X));
        let (facing, along) = valve_state(Dir::North, Dir::North, false, |_| false, |d| d == Dir::East);
        assert_eq!((facing, crate::world_kinetics::directional_axis(facing, along)), (Dir::South, Axis::Y));
        assert_eq!(smart_state(Dir::Down, Dir::North, |d| d.axis() == Axis::Y), ("wall", Dir::South));
        assert_eq!(smart_state(Dir::North, Dir::North, |d| d.axis() == Axis::X), ("floor", Dir::East));
    }

    #[test]
    fn streams_run_from_the_edge_or_the_middle() {
        let at = |m: [f32; 12], p: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| m[i * 4] * p[0] + m[i * 4 + 1] * p[1] + m[i * 4 + 2] * p[2] + m[i * 4 + 3])
        };
        assert_eq!(at(along(Dir::East, 0.0, 1.0), [0.5, 0.0, 0.5]), [0.0, 0.5, 0.5]);
        assert_eq!(at(along(Dir::North, 0.5, 1.0), [0.5, 0.5, 0.5]), [0.5, 0.5, 0.0]);
    }
}
