//! Fluid pipes, pumps and valves: `FluidTransportBehaviour`, `PipeConnection`, `FluidNetwork`,
//! `FluidPropagator`, `OpenEndedPipe` and `PumpBlockEntity`.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use crate::recipes::HeldItem;
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;

pub type Pos = [i32; 3];
/// A side of a pipe.
pub type Face = (Pos, Dir);

pub const PIPE: &str = "create:fluid_pipe";
pub const GLASS: &str = "create:glass_fluid_pipe";
pub const ENCASED: &str = "create:encased_fluid_pipe";
pub const SMART: &str = "create:smart_fluid_pipe";
pub const VALVE: &str = "create:fluid_valve";
pub const PUMP: &str = "create:mechanical_pump";
pub const BLOCKS: [&str; 6] = [PIPE, GLASS, ENCASED, SMART, VALVE, PUMP];

const AXES: [Axis; 3] = [Axis::X, Axis::Y, Axis::Z];
const PUMP_RANGE: i32 = 16;
const CYCLES_PER_TICK: usize = 16;

fn step(pos: Pos, side: Dir) -> Pos {
    let v = side.vector();
    [pos[0] + v[0], pos[1] + v[1], pos[2] + v[2]]
}

fn opposite((pos, side): Face) -> Face {
    (step(pos, side), side.opposite())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Pipe,
    Glass,
    Encased,
    Smart,
    Valve { open: bool, facing: Dir },
    Pump { facing: Dir },
}

/// What a block state says about a pipe.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shape {
    pub kind: Kind,
    /// `canHaveFlowToward`, in the order of `Dir::ALL`.
    pub ports: [bool; 6],
}

fn along(axis: Axis) -> [bool; 6] {
    Dir::ALL.map(|d| d.axis() == axis)
}

impl Shape {
    pub fn from_props<'a>(id: &str, prop: impl Fn(&str) -> Option<&'a str>) -> Option<Self> {
        let facing = || Dir::ALL.into_iter().find(|d| Some(d.name()) == prop("facing"));
        let sides = || Dir::ALL.map(|d| prop(d.name()) == Some("true"));
        let (kind, ports) = match id {
            PIPE => (Kind::Pipe, sides()),
            ENCASED => (Kind::Encased, sides()),
            GLASS => (Kind::Glass, along(AXES.into_iter().find(|a| Some(a.name()) == prop("axis"))?)),
            // `SmartFluidPipeBlock.getPipeAxis`
            SMART => (Kind::Smart, along(if prop("face") == Some("wall") { Axis::Y } else { facing()?.axis() })),
            VALVE => {
                let axis = valve_axis(facing()?, prop("axis_along_first") == Some("true"));
                (Kind::Valve { open: prop("enabled") == Some("true"), facing: facing()? }, along(axis))
            }
            PUMP => (Kind::Pump { facing: facing()? }, along(facing()?.axis())),
            _ => return None,
        };
        Some(Self { kind, ports })
    }

    pub fn from_state(state: &str) -> Option<Self> {
        let (id, props) = state.split_once('[').unwrap_or((state, ""));
        let props = props.trim_end_matches(']');
        Self::from_props(id, |key| props.split(',').find_map(|p| p.split_once('=').filter(|p| p.0 == key).map(|p| p.1)))
    }

    pub fn open(self, side: Dir) -> bool {
        self.ports[side as usize]
    }

    fn sides(self) -> impl Iterator<Item = Dir> {
        Dir::ALL.into_iter().filter(move |&d| self.open(d))
    }

    /// `FluidPropagator.getStraightPipeAxis`
    pub fn straight(self) -> Option<Axis> {
        if self.kind == Kind::Encased {
            return None;
        }
        let first = self.sides().next()?.axis();
        (self.ports == along(first)).then_some(first)
    }

    /// `FluidPipeBlock.shouldDrawCasing`
    pub fn cased(self) -> bool {
        self.kind == Kind::Pipe && AXES.into_iter().any(|a| self.sides().filter(|d| d.axis() != a).count() > 2)
    }
}

/// `FluidValveBlock.getPipeAxis`: the axis that neither the handle nor the shaft lies on.
pub fn valve_axis(facing: Dir, along_first: bool) -> Axis {
    let mut others = AXES.into_iter().filter(|&a| a != facing.axis());
    let first = others.next().unwrap_or(Axis::X);
    // `DirectionalAxisKineticBlock.getRotationAxis` takes the first one if `along_first`.
    if along_first { others.next().unwrap_or(first) } else { first }
}

/// The fluid at a place in the world, and whether it is a source.
pub fn world_fluid(state: &str) -> Option<(&'static str, bool)> {
    let id = state.split('[').next()?;
    let source = state.contains("[level=0]") || !state.contains("level=");
    match id {
        "minecraft:water" => Some(("minecraft:water", source)),
        "minecraft:lava" => Some(("minecraft:lava", source)),
        "minecraft:seagrass" | "minecraft:tall_seagrass" | "minecraft:kelp" | "minecraft:kelp_plant"
        | "minecraft:bubble_column" => Some(("minecraft:water", true)),
        _ => state.contains("waterlogged=true").then_some(("minecraft:water", true)),
    }
}

/// `FluidHelper.hasBlockState`: only these two are blocks in this game so far.
fn has_block(fluid: &str) -> bool {
    matches!(fluid, "minecraft:water" | "minecraft:lava")
}

/// `VanillaFluidTargets.canProvideFluidWithoutCapability`
pub fn vanilla_target(state: &str) -> bool {
    state.contains("honey_level=")
        || matches!(
            state.split('[').next(),
            Some("minecraft:cauldron" | "minecraft:lava_cauldron" | "minecraft:water_cauldron")
        )
}

/// `AllFluids.getLavaInteraction`
fn lava_interaction(fluid: &str) -> Option<&'static str> {
    match fluid {
        "create:honey" => Some("create:limestone"),
        "create:chocolate" => Some("create:scoria"),
        _ => None,
    }
}

/// `FluidReactions.handlePipeFlowCollision`: what is left of a pipe where two fluids met.
fn flow_collision(a: &str, b: &str) -> Option<&'static str> {
    match (a, b) {
        ("minecraft:water", "minecraft:lava") | ("minecraft:lava", "minecraft:water") => Some("minecraft:cobblestone"),
        ("minecraft:lava", other) | (other, "minecraft:lava") => lava_interaction(other),
        _ => None,
    }
}

/// `FluidReactions.handlePipeSpillCollision`
fn spill_collision(pipe: &str, (world, source): (&str, bool)) -> Option<&'static str> {
    match (pipe, world) {
        ("minecraft:water", "minecraft:lava") if source => Some("minecraft:obsidian"),
        ("minecraft:lava", "minecraft:water") if source => Some("minecraft:stone"),
        ("minecraft:water", "minecraft:lava") | ("minecraft:lava", "minecraft:water") => Some("minecraft:cobblestone"),
        (_, "minecraft:lava") if !source => lava_interaction(pipe),
        _ => None,
    }
}

/// What pipes need from the world around them.
pub trait Access {
    fn loaded(&self, pos: Pos) -> bool;
    /// The block at `pos`; none where the world isn't loaded.
    fn state(&self, pos: Pos) -> Option<String>;
    /// Whether the block fills that whole side and isn't `create:fan_transparent`.
    fn blocks(&self, pos: Pos, side: Dir) -> bool;
    fn replaceable(&self, pos: Pos) -> bool;
    /// The tank that can be reached through that side of a block: the same for all of its blocks.
    fn tank(&self, pos: Pos, side: Dir) -> Option<Pos>;
    /// Asking a Hose Pulley makes it look around.
    fn contents(&mut self, tank: Pos) -> Vec<(String, u32)>;
    fn drain(&mut self, tank: Pos, fluid: Option<&str>, amount: u32, simulate: bool) -> Option<(String, u32)>;
    fn fill(&mut self, tank: Pos, fluid: &str, amount: u32, simulate: bool) -> u32;
    /// Whether a bracket holds the pipe there.
    fn held(&self, _: Pos) -> bool {
        false
    }
    fn speed(&self, pos: Pos) -> f32;
    /// Whether the filter of a Smart Fluid Pipe lets the fluid through.
    fn filter(&self, pos: Pos, fluid: &str) -> bool;
    fn set_state(&mut self, pos: Pos, state: String);
    /// Breaks a pipe in which two fluids met and leaves `block` there.
    fn collide(&mut self, pos: Pos, block: Option<&'static str>);
    /// `OpenPipeEffectHandler`: fluid pours over the block at `pos` out of a pipe's `side`.
    fn pour_over(&mut self, pos: Pos, side: Dir, fluid: &str);
    fn time(&self) -> u64;
}

#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    pub fluid: String,
    pub inbound: bool,
    pub complete: bool,
    pub previous: f32,
    pub progress: f32,
}

impl Flow {
    fn new(inbound: bool, fluid: String) -> Self {
        Self { fluid, inbound, complete: false, previous: 0.0, progress: 0.0 }
    }

    pub fn at(&self, partial: f32) -> f32 {
        self.previous + (self.progress - self.previous) * partial
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Open,
    Tank,
    Pipe,
    Blocked,
}

impl Source {
    fn endpoint(self) -> bool {
        matches!(self, Self::Open | Self::Tank)
    }
}

/// `OpenEndedPipe`: up to a bucket waits in the pipe's mouth.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mouth {
    pub pulling: bool,
    pub fluid: Option<(String, u32)>,
}

#[derive(Clone, Debug, Default)]
pub struct Connection {
    pub inbound: f32,
    pub outward: f32,
    pub source: Option<Source>,
    was_open: bool,
    pub mouth: Mouth,
    pub flow: Option<Flow>,
    network: Option<Box<Network>>,
}

impl Connection {
    fn compare(&self) -> f32 {
        self.outward - self.inbound
    }

    fn pressure(&self, inbound: bool) -> f32 {
        if inbound { self.inbound } else { self.outward }
    }

    fn has_pressure(&self) -> bool {
        self.inbound != 0.0 || self.outward != 0.0
    }

    fn add_pressure(&mut self, inbound: bool, by: f32) {
        *if inbound { &mut self.inbound } else { &mut self.outward } += by;
    }

    fn wipe(&mut self) {
        self.inbound = 0.0;
        self.outward = 0.0;
        if let Some(source) = self.source.take() {
            self.was_open = source == Source::Open;
        }
        if let Some(network) = &mut self.network {
            network.reset();
        }
    }

    /// `flipFlowsIfPressureReversed`
    fn flip(&mut self) {
        let single = self.compare() != 0.0 && (self.inbound == 0.0 || self.outward == 0.0);
        let inwards = self.compare() < 0.0;
        if let Some(flow) = &mut self.flow
            && single
            && inwards != flow.inbound
        {
            flow.inbound = !flow.inbound;
            if !flow.complete {
                self.flow = None;
            }
        }
    }

    /// `tickFlowProgress`
    fn progress(&mut self) {
        let Some(inbound) = self.flow.as_ref().map(|f| f.inbound) else { return };
        let speed = 1.0 / 32.0 + (self.pressure(inbound) / 128.0).clamp(0.0, 1.0) * 31.0 / 32.0;
        if let Some(flow) = &mut self.flow {
            flow.previous = flow.progress;
            flow.progress = (flow.progress + speed).min(1.0);
            flow.complete |= flow.progress >= 1.0;
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Phase {
    #[default]
    WaitForPumps,
    FlipFlows,
    Idle,
}

/// The parts drawn at a pipe's end: `AttachmentTypes`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Rim {
    pub connection: bool,
    pub connector: bool,
    pub rim: bool,
    pub drain: bool,
}

#[derive(Clone, Debug)]
pub struct Pipe {
    pub shape: Shape,
    pub sides: [Option<Connection>; 6],
    phase: Phase,
    /// Of a pump: its speed when it last changed, and the sides to press on again: back, front.
    speed: f32,
    press: [bool; 2],
    /// Of a valve: how far its pointer has turned, now and a tick ago.
    pub pointer: [f32; 2],
    /// Of a Smart Fluid Pipe.
    pub filter: Option<HeldItem>,
    pub rims: [Rim; 6],
}

impl Pipe {
    /// A connection read from the world.
    pub fn restore_side(&mut self, side: Dir, pressure: [f32; 2], mouth: Option<Mouth>, flow: Option<Flow>) {
        if let Some(connection) = &mut self.sides[side as usize] {
            [connection.inbound, connection.outward] = pressure;
            connection.source = mouth.is_some().then_some(Source::Open);
            connection.mouth = mouth.unwrap_or_default();
            connection.flow = flow;
        }
    }

    pub fn new(shape: Shape) -> Self {
        let pointer = if matches!(shape.kind, Kind::Valve { open: true, .. }) { [1.0; 2] } else { [0.0; 2] };
        Self {
            shape,
            sides: shape.ports.map(|open| open.then(Connection::default)),
            phase: Phase::default(),
            speed: 0.0,
            press: [false; 2],
            pointer,
            filter: None,
            rims: [Rim::default(); 6],
        }
    }

    fn wipe(&mut self) {
        for (side, open) in self.sides.iter_mut().zip(self.shape.ports) {
            if !open {
                *side = None;
            } else {
                side.get_or_insert_default().wipe();
            }
        }
        self.phase = Phase::WaitForPumps;
    }

    fn any_pressure(&self) -> bool {
        self.sides.iter().flatten().any(Connection::has_pressure)
    }

    /// `PumpBlockEntity.isPullingOnSide`
    fn pulls(&self, side: Dir) -> bool {
        self.shape.kind != (Kind::Pump { facing: side })
    }

    fn is_pump(&self) -> bool {
        matches!(self.shape.kind, Kind::Pump { .. })
    }
}

#[derive(Clone, Debug)]
struct Network {
    start: Face,
    source: Option<Source>,
    transfer: u32,
    pause: u8,
    queued: Vec<Face>,
    frontier: Vec<Face>,
    visited: HashSet<Pos>,
    fluid: Option<String>,
    targets: Vec<(Face, Source)>,
}

impl Network {
    fn new(start: Face) -> Self {
        Self {
            start,
            source: None,
            transfer: 0,
            pause: 2,
            queued: vec![start],
            frontier: Vec::new(),
            visited: HashSet::new(),
            fluid: None,
            targets: Vec::new(),
        }
    }

    fn reset(&mut self) {
        *self = Self { source: self.source, transfer: self.transfer, ..Self::new(self.start) };
    }
}

#[derive(Debug, Default)]
pub struct Pipes {
    pipes: HashMap<Pos, Pipe>,
    /// The order they came in, which they tick in.
    order: BTreeMap<u64, Pos>,
    numbers: HashMap<Pos, u64>,
    next: u64,
    /// Scheduled block ticks: `propagateChangedPipe` next tick.
    scheduled: BTreeSet<Pos>,
    /// Pipes whose ends may look different.
    restyle: BTreeSet<Pos>,
}

impl Pipes {
    pub fn get(&self, pos: Pos) -> Option<&Pipe> {
        self.pipes.get(&pos)
    }

    pub fn get_mut(&mut self, pos: Pos) -> Option<&mut Pipe> {
        self.pipes.get_mut(&pos)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Pos, &Pipe)> {
        self.pipes.iter().map(|(&pos, p)| (pos, p))
    }

    pub fn is_empty(&self) -> bool {
        self.pipes.is_empty()
    }

    fn side(&self, (pos, side): Face) -> Option<&Connection> {
        self.pipes.get(&pos)?.sides[side as usize].as_ref()
    }

    fn side_mut(&mut self, (pos, side): Face) -> Option<&mut Connection> {
        self.pipes.get_mut(&pos)?.sides[side as usize].as_mut()
    }

    /// Follows the block at `pos`. A pipe that turns into another kind keeps its flows. Returns the
    /// filter of a Smart Fluid Pipe that is gone.
    pub fn set_state(&mut self, pos: Pos, shape: Option<Shape>) -> Option<HeldItem> {
        let old = self.pipes.get(&pos).map(|p| p.shape);
        if old == shape {
            return None;
        }
        self.look_again(pos);
        let same_block = matches!((old, shape), (Some(a), Some(b))
            if std::mem::discriminant(&a.kind) == std::mem::discriminant(&b.kind));
        if old.is_some() && !same_block {
            self.propagate(pos);
        }
        let Some(shape) = shape else {
            if let Some(n) = self.numbers.remove(&pos) {
                self.order.remove(&n);
            }
            self.scheduled.remove(&pos);
            return self.pipes.remove(&pos)?.filter;
        };
        self.scheduled.insert(pos);
        match self.pipes.get_mut(&pos) {
            Some(pipe) if same_block => {
                pipe.shape = shape;
                None
            }
            Some(pipe) => {
                let sides = std::mem::take(&mut pipe.sides);
                std::mem::replace(pipe, Pipe { sides, ..Pipe::new(shape) }).filter
            }
            None => {
                self.insert(pos, Pipe::new(shape));
                None
            }
        }
    }

    fn insert(&mut self, pos: Pos, pipe: Pipe) {
        if self.pipes.insert(pos, pipe).is_none() {
            self.next += 1;
            self.order.insert(self.next, pos);
            self.numbers.insert(pos, self.next);
        }
        self.restyle.insert(pos);
    }

    /// Puts back a pipe read from the world.
    pub fn restore(&mut self, pos: Pos, pipe: Pipe) {
        self.insert(pos, pipe);
        self.scheduled.remove(&pos);
    }

    pub fn look_again(&mut self, pos: Pos) {
        self.restyle.insert(pos);
        self.restyle.extend(Dir::ALL.map(|d| step(pos, d)));
    }

    /// `neighborChanged` and `updateShape` of the pipes around a changed block.
    pub fn neighbour_changed(&mut self, pos: Pos, new: &str, loggable: bool) {
        if self.pipes.is_empty() {
            return;
        }
        self.look_again(pos);
        let ignored = matches!(new, PIPE | GLASS | PUMP | "minecraft:water" | "minecraft:lava");
        for side in Dir::ALL {
            let at = step(pos, side);
            let Some(pipe) = self.pipes.get(&at).filter(|p| p.shape.open(side.opposite())) else { continue };
            let told = !ignored && (pipe.shape.straight().is_some() || pipe.shape.kind == Kind::Encased);
            if told || loggable && pipe.shape.kind == Kind::Pipe {
                self.scheduled.insert(at);
            }
        }
    }

    /// `FluidPropagator.propagateChangedPipe`
    pub fn propagate(&mut self, start: Pos) {
        let mut frontier = VecDeque::from([(0, start)]);
        let mut visited = HashSet::new();
        let mut pumps = Vec::new();
        while let Some((distance, pos)) = frontier.pop_front() {
            if !visited.insert(pos) {
                continue;
            }
            let Some(pipe) = self.pipes.get_mut(&pos) else { continue };
            pipe.wipe();
            let shape = pipe.shape;
            for side in shape.sides() {
                let target = step(pos, side);
                let Some(other) = self.pipes.get(&target) else { continue };
                if other.is_pump() {
                    if other.shape.open(side) && !pumps.contains(&(target, side.opposite())) {
                        pumps.push((target, side.opposite()));
                    }
                } else if !visited.contains(&target)
                    && (distance < PUMP_RANGE || other.any_pressure())
                    && other.shape.open(side.opposite())
                {
                    frontier.push_back((distance + 1, target));
                }
            }
        }
        // `updatePipesOnSide`
        for (pos, side) in pumps {
            if let Some(pump) = self.pipes.get_mut(&pos) {
                pump.press[usize::from(!pump.pulls(side))] = true;
                pump.wipe();
            }
        }
    }

    /// `FluidPropagator.resetAffectedFluidNetworks`
    fn reset_networks(&mut self, start: Pos, side: Dir) {
        let mut frontier = VecDeque::from([start]);
        let mut visited = HashSet::new();
        while let Some(pos) = frontier.pop_front() {
            if !visited.insert(pos) {
                continue;
            }
            for d in Dir::ALL.into_iter().filter(|&d| pos != start || d == side) {
                let target = step(pos, d);
                if visited.contains(&target) {
                    continue;
                }
                let Some(connection) = self.side_mut((pos, d)) else { continue };
                if connection.flow.as_ref().is_some_and(|f| f.inbound) {
                    if let Some(network) = &mut connection.network {
                        network.reset();
                    }
                    frontier.push_back(target);
                }
            }
        }
    }

    /// `FluidPropagator.isOpenEnd`
    fn open_end(&self, access: &impl Access, (pos, side): Face) -> bool {
        let at = step(pos, side);
        let Some(state) = access.state(at) else { return false };
        if self.pipes.get(&at).is_some_and(|p| p.shape.open(side.opposite())) {
            return false;
        }
        vanilla_target(&state)
            || !access.blocks(at, side.opposite())
                && access.tank(at, side.opposite()).is_none()
                && (access.replaceable(at) || state.contains("waterlogged="))
    }

    /// `determineSource`
    fn determine(&mut self, access: &impl Access, face: Face) -> Option<Source> {
        if let Some(source) = self.side(face)?.source {
            return Some(source);
        }
        let at = step(face.0, face.1);
        access.loaded(at).then_some(())?;
        let source = if self.open_end(access, face) {
            Source::Open
        } else if access.tank(at, face.1.opposite()).is_some() {
            Source::Tank
        } else if self.pipes.contains_key(&at) {
            Source::Pipe
        } else {
            Source::Blocked
        };
        let connection = self.side_mut(face)?;
        if source == Source::Open && !connection.was_open {
            connection.mouth = Mouth::default();
        }
        connection.source = Some(source);
        Some(source)
    }

    /// `canPullFluidFrom`
    fn may_pull(&self, access: &impl Access, pos: Pos, fluid: &str) -> bool {
        match self.pipes.get(&pos).map(|p| p.shape.kind) {
            Some(Kind::Valve { open, .. }) => open,
            Some(Kind::Smart) => access.filter(pos, fluid),
            _ => true,
        }
    }

    /// `FlowSource.provideFluid`
    fn provided(&mut self, access: &mut impl Access, face: Face, source: Source) -> Option<String> {
        let at = step(face.0, face.1);
        match source {
            Source::Blocked => None,
            Source::Pipe => {
                let flow = self.side((at, face.1.opposite()))?.flow.as_ref()?;
                (flow.complete && !flow.inbound && self.may_pull(access, face.0, &flow.fluid)).then(|| flow.fluid.clone())
            }
            Source::Open => {
                let (fluid, _) = self.end_drain(access, face, source, None, 1, true)?;
                self.may_pull(access, face.0, &fluid).then_some(fluid)
            }
            Source::Tank => {
                let tank = access.tank(at, face.1.opposite())?;
                let first = access.drain(tank, None, 1, true).map(|f| f.0);
                first.into_iter().chain(access.contents(tank).into_iter().map(|f| f.0)).find(|f| self.may_pull(access, face.0, f))
            }
        }
    }

    // -- What is behind the end of a pipe: `IFluidHandler` -------------------------------------

    /// The same for ends that lead into the same tank.
    fn end_key(&self, access: &impl Access, face: Face, source: Source) -> Option<(Pos, Option<Dir>)> {
        match source {
            Source::Tank => access.tank(step(face.0, face.1), face.1.opposite()).map(|t| (t, None)),
            Source::Open => self.side(face).map(|_| (face.0, Some(face.1))),
            _ => None,
        }
    }

    fn end_contents(&self, access: &mut impl Access, face: Face, source: Source) -> Vec<(String, u32)> {
        match source {
            Source::Tank => {
                let tank = access.tank(step(face.0, face.1), face.1.opposite());
                tank.map_or_else(Vec::new, |t| access.contents(t))
            }
            _ => self.side(face).and_then(|c| c.mouth.fluid.clone()).into_iter().collect(),
        }
    }

    fn end_drain(
        &mut self,
        access: &mut impl Access,
        face: Face,
        source: Source,
        fluid: Option<&str>,
        amount: u32,
        simulate: bool,
    ) -> Option<(String, u32)> {
        let at = step(face.0, face.1);
        if source == Source::Tank {
            let tank = access.tank(at, face.1.opposite())?;
            return access.drain(tank, fluid, amount, simulate);
        }
        // `OpenEndFluidHandler.drainInner`
        access.loaded(at).then_some(())?;
        let amount = amount.min(1000);
        if amount == 0 {
            return None;
        }
        let mouth = &mut self.side_mut(face)?.mouth;
        mouth.pulling = true;
        if let Some((id, there)) = &mut mouth.fluid
            && fluid.is_none_or(|f| f == id)
        {
            let out = (id.clone(), amount.min(*there));
            if !simulate {
                *there -= out.1;
                if *there == 0 {
                    mouth.fluid = None;
                }
            }
            return Some(out);
        }
        let (id, found) = take_from_world(access, at, simulate)?;
        if fluid.is_some_and(|f| f != id) {
            return None;
        }
        let amount = amount.min(found);
        if !simulate && found > amount {
            let mouth = &mut self.side_mut(face)?.mouth;
            let kept = mouth.fluid.take().filter(|f| f.0 == id).map_or(0, |f| f.1);
            mouth.fluid = Some((id.clone(), (kept + found - amount).min(1000)));
        }
        Some((id, amount))
    }

    fn end_fill(
        &mut self,
        access: &mut impl Access,
        face: Face,
        source: Source,
        fluid: &str,
        amount: u32,
        simulate: bool,
    ) -> u32 {
        let at = step(face.0, face.1);
        if source == Source::Tank {
            let Some(tank) = access.tank(at, face.1.opposite()) else { return 0 };
            return access.fill(tank, fluid, amount, simulate);
        }
        // `OpenEndFluidHandler.fill`
        if amount == 0 || !give_to_world(access, at, Some(fluid), true) {
            return 0;
        }
        let Some(connection) = self.side_mut(face) else { return 0 };
        let mouth = &mut connection.mouth;
        let before = mouth.fluid.as_ref().map(|f| f.0.clone());
        let blocky = before.as_deref().is_some_and(has_block);
        if before.as_deref().is_some_and(|b| b != fluid) {
            mouth.fluid = None;
        }
        mouth.pulling = false;
        let amount = if has_block(fluid) && !blocky { 1 } else { amount };
        let there = mouth.fluid.as_ref().map_or(0, |f| f.1);
        let filled = amount.min(1000 - there);
        if simulate {
            return filled;
        }
        if filled > 0 {
            mouth.fluid = Some((fluid.to_owned(), there + filled));
        }
        let full = there + filled == 1000;
        if has_block(fluid) {
            access.pour_over(at, face.1, fluid);
        }
        if (full || !blocky)
            && give_to_world(access, at, before.as_deref(), false)
            && let Some(connection) = self.side_mut(face)
        {
            connection.mouth.fluid = None;
        }
        filled
    }

    // -- Ticking -------------------------------------------------------------------------------

    pub fn tick(&mut self, access: &mut impl Access) {
        if self.pipes.is_empty() {
            return;
        }
        for pos in std::mem::take(&mut self.scheduled) {
            self.propagate(pos);
        }
        let order: Vec<Pos> = self.order.values().copied().collect();
        for pos in order {
            if !access.loaded(pos) {
                continue;
            }
            self.tick_kinetic(access, pos);
            self.tick_flows(access, pos);
            self.tick_pump(access, pos);
        }
        for pos in std::mem::take(&mut self.restyle) {
            if let Some(shape) = self.pipes.get(&pos).map(|p| p.shape) {
                let rims = Dir::ALL.map(|d| self.rim(access, pos, shape, d));
                if let Some(pipe) = self.pipes.get_mut(&pos) {
                    pipe.rims = rims;
                }
            }
        }
    }

    /// `PumpBlockEntity.onSpeedChanged` and `FluidValveBlockEntity.tick`.
    fn tick_kinetic(&mut self, access: &mut impl Access, pos: Pos) {
        let Some(pipe) = self.pipes.get_mut(&pos) else { return };
        match pipe.shape.kind {
            Kind::Pump { facing } => {
                let speed = access.speed(pos);
                let changed = speed.abs() != pipe.speed.abs();
                pipe.speed = speed;
                if changed {
                    self.propagate(step(pos, facing));
                    self.propagate(step(pos, facing.opposite()));
                    if let Some(pipe) = self.pipes.get_mut(&pos) {
                        pipe.wipe();
                        pipe.press = [true; 2];
                    }
                }
            }
            Kind::Valve { open, .. } => {
                let speed = access.speed(pos);
                let by = (speed.abs() / 16.0 / 20.0).clamp(0.0, 1.0);
                let now = pipe.pointer[1];
                pipe.pointer = [now, if speed > 0.0 { (now + by).min(1.0) } else { (now - by).max(0.0) }];
                let turned = pipe.pointer[1];
                if (open && turned == 0.0 || !open && turned == 1.0)
                    && let Some(state) = access.state(pos)
                {
                    let (from, to) = if open { ("true", "false") } else { ("false", "true") };
                    access.set_state(pos, state.replace(&format!("enabled={from}"), &format!("enabled={to}")));
                }
            }
            _ => {}
        }
    }

    /// `FluidTransportBehaviour.tick`
    fn tick_flows(&mut self, access: &mut impl Access, pos: Pos) {
        let Some(pipe) = self.pipes.get_mut(&pos) else { return };
        if pipe.phase == Phase::WaitForPumps {
            pipe.phase = Phase::FlipFlows;
            return;
        }
        let sides: Vec<Dir> = Dir::ALL.into_iter().filter(|&d| pipe.sides[d as usize].is_some()).collect();
        for connection in pipe.sides.iter_mut().flatten() {
            connection.flip();
        }
        let idle = pipe.phase == Phase::Idle;
        pipe.phase = Phase::Idle;
        for &side in &sides {
            self.determine(access, (pos, side));
        }
        if !idle {
            return;
        }
        // Do not provide a lone pipe connection with its own flow input
        let mut single = None;
        let mut available: Option<String> = None;
        for &side in &sides {
            let flow = self.side((pos, side)).and_then(|c| c.flow.as_ref()).filter(|f| f.inbound && f.complete);
            let Some(fluid) = flow.map(|f| f.fluid.clone()) else { continue };
            match &available {
                None => {
                    single = Some(side);
                    available = Some(fluid);
                }
                Some(a) if *a == fluid => single = None,
                Some(a) => {
                    access.collide(pos, flow_collision(a, &fluid));
                    return;
                }
            }
        }
        for &side in &sides {
            let internal = available.clone().filter(|_| single != Some(side));
            self.manage(access, (pos, side), internal);
        }
        for connection in self.pipes.get_mut(&pos).into_iter().flat_map(|p| p.sides.iter_mut().flatten()) {
            connection.progress();
        }
    }

    /// `PipeConnection.manageFlows`
    fn manage(&mut self, access: &mut impl Access, face: Face, internal: Option<String>) {
        let retained = self.side_mut(face).and_then(|c| c.network.take());
        let Some(source) = self.determine(access, face) else { return };
        let Some(connection) = self.side(face) else { return };
        let inwards = connection.compare() < 0.0;
        let pressures = [connection.outward, connection.inbound];
        let has_pressure = connection.has_pressure();
        let Some(flow) = connection.flow.clone() else {
            for inbound in [inwards, !inwards] {
                if pressures[usize::from(inbound)] == 0.0 {
                    continue;
                }
                let fluid = if inbound { self.provided(access, face, source) } else { internal.clone() };
                if let (Some(fluid), Some(connection)) = (fluid, self.side_mut(face)) {
                    connection.flow = Some(Flow::new(inbound, fluid));
                    return;
                }
            }
            return;
        };
        let provided = if flow.inbound { self.provided(access, face, source) } else { internal.clone() };
        if !has_pressure || provided.as_ref() != Some(&flow.fluid) {
            if let Some(connection) = self.side_mut(face) {
                connection.flow = None;
            }
            return;
        }
        if flow.inbound != inwards && (!flow.inbound || internal.is_some()) {
            self.reset_networks(face.0, face.1);
            let fluid = if flow.inbound { internal } else { self.provided(access, face, source) };
            if let (Some(fluid), Some(connection)) = (fluid, self.side_mut(face)) {
                connection.flow = Some(Flow::new(!flow.inbound, fluid));
            }
            return;
        }
        if !source.endpoint() || !flow.inbound {
            return;
        }
        let mut network = retained.unwrap_or_else(|| Box::new(Network::new(face)));
        self.tick_network(access, &mut network);
        if let Some(connection) = self.side_mut(face) {
            connection.network = Some(network);
        }
    }

    /// `FluidNetwork.tick`
    fn tick_network(&mut self, access: &mut impl Access, net: &mut Network) {
        if net.pause > 0 {
            net.pause -= 1;
            return;
        }
        for _ in 0..CYCLES_PER_TICK {
            let mut again = false;
            for face in std::mem::take(&mut net.queued) {
                if !access.loaded(face.0) {
                    net.queued.push(face);
                } else if let Some(connection) = self.side(face) {
                    if face == net.start {
                        net.transfer = (connection.inbound / 2.0).max(1.0) as u32;
                    }
                    if !net.frontier.contains(&face) {
                        net.frontier.push(face);
                    }
                }
            }
            for face in std::mem::take(&mut net.frontier) {
                if self.search(access, net, face, &mut again) {
                    net.frontier.push(face);
                }
            }
            if !again {
                break;
            }
        }
        let source = *net.source.get_or_insert(match self.side(net.start).and_then(|c| c.source) {
            Some(source) => source,
            None => return,
        });
        if net.targets.is_empty() {
            return;
        }
        if access.time() % 40 == 0 {
            for (face, kind) in &mut net.targets {
                if let Some(now) = self.side(*face).and_then(|c| c.source).filter(|s| s.endpoint()) {
                    *kind = now;
                }
            }
        }
        let Some(fluid) = net.fluid.clone() else { return };
        let mut speed = net.transfer;
        let mut accumulated: HashMap<(Pos, Option<Dir>), u32> = HashMap::new();
        for simulate in [true, false] {
            let holds = self.end_contents(access, net.start, source).iter().any(|c| c.0 == fluid && c.1 > 0);
            let mut out = if holds { self.end_drain(access, net.start, source, Some(&fluid), speed, simulate) } else { None };
            if out.is_none() {
                out = self.end_drain(access, net.start, source, None, speed, simulate).filter(|o| o.0 == fluid);
            }
            let Some((_, mut left)) = out.filter(|o| o.1 > 0) else { return };
            if simulate {
                speed = left;
            }
            let mut outputs = net.targets.clone();
            while !outputs.is_empty() && left > 0 {
                let share = left / outputs.len() as u32;
                let mut remainder = left % outputs.len() as u32;
                outputs.retain(|&(face, kind)| {
                    let mut give = share;
                    if remainder > 0 {
                        give += 1;
                        remainder -= 1;
                    }
                    if left == 0 {
                        return true;
                    }
                    let Some(key) = self.end_key(access, face, kind) else { return false };
                    let already = if simulate { accumulated.get(&key).copied().unwrap_or(0) } else { 0 };
                    let filled = self.end_fill(access, face, kind, &fluid, give + already, simulate);
                    if simulate {
                        accumulated.insert(key, filled);
                    }
                    left = left.saturating_sub(filled.saturating_sub(already));
                    filled >= give + already
                });
            }
            speed -= left;
        }
    }

    /// Follows the flow from one face of the network's frontier; whether it stays there.
    fn search(&mut self, access: &mut impl Access, net: &mut Network, face: Face, again: &mut bool) -> bool {
        let Some(connection) = self.side(face) else { return false };
        let Some(flow) = &connection.flow else { return true };
        if net.fluid.as_ref().is_some_and(|f| *f != flow.fluid) {
            return false;
        }
        if !flow.inbound {
            return connection.compare() < 0.0;
        }
        if !flow.complete {
            return true;
        }
        net.fluid.get_or_insert_with(|| flow.fluid.clone());
        let mut stays = false;
        for side in Dir::ALL.into_iter().filter(|&d| d != face.1) {
            let next = (face.0, side);
            let Some(adjacent) = self.side(next) else { continue };
            let Some(out) = &adjacent.flow else {
                // Branch could potentially still appear
                stays |= adjacent.outward > 0.0;
                continue;
            };
            if out.inbound {
                stays |= adjacent.compare() > 0.0;
                continue;
            }
            if !out.complete {
                stays = true;
                continue;
            }
            let Some(source) = self.determine(access, next) else {
                stays = true;
                continue;
            };
            if source.endpoint() {
                net.targets.push((next, source));
            } else if net.visited.insert(step(next.0, next.1)) {
                net.queued.push(opposite(next));
                *again = true;
            }
        }
        stays
    }

    /// The rest of `PumpBlockEntity.tick`.
    fn tick_pump(&mut self, access: &mut impl Access, pos: Pos) {
        let Some(pump) = self.pipes.get_mut(&pos) else { return };
        let Kind::Pump { facing } = pump.shape.kind else { return };
        let speed = pump.speed.abs();
        for (i, side) in pump.sides.iter_mut().enumerate() {
            if let Some(side) = side {
                let pull = Dir::ALL[i] != facing;
                side.inbound = if pull { speed } else { 0.0 };
                side.outward = if pull { 0.0 } else { speed };
            }
        }
        let press = std::mem::take(&mut pump.press);
        for (press, side) in press.into_iter().zip([facing.opposite(), facing]) {
            if press && speed != 0.0 {
                self.distribute(access, pos, side, speed);
            }
        }
    }

    /// `PumpBlockEntity.distributePressureTo`
    fn distribute(&mut self, access: &impl Access, pump: Pos, side: Dir, pressure: f32) {
        let Some(pull) = self.pipes.get(&pump).map(|p| p.pulls(side)) else { return };
        let start = (pump, side);
        let mut targets: HashSet<Face> = HashSet::new();
        // Every pipe reached: how far away, and per side whether fluid enters there.
        let mut graph: HashMap<Pos, (i32, [Option<bool>; 6])> = HashMap::new();
        fn put(graph: &mut HashMap<Pos, (i32, [Option<bool>; 6])>, (pos, side): Face, distance: i32, inbound: bool) {
            graph.entry(pos).or_insert((distance, [None; 6])).1[side as usize] = Some(inbound);
        }
        if !pull {
            self.reset_networks(pump, side.opposite());
        }
        if !self.valid_end(access, start, pull) {
            put(&mut graph, start, 0, pull);
            put(&mut graph, opposite(start), 1, !pull);
            let mut frontier = VecDeque::from([(1, step(pump, side))]);
            let mut visited = HashSet::new();
            while let Some((distance, pos)) = frontier.pop_front() {
                if !access.loaded(pos) || !visited.insert(pos) {
                    continue;
                }
                let Some(shape) = self.pipes.get(&pos).map(|p| p.shape) else { continue };
                for d in shape.sides() {
                    let face = (pos, d);
                    let next = step(pos, d);
                    if !access.loaded(next) || face == opposite(start) {
                        continue;
                    }
                    if self.valid_end(access, face, pull) {
                        put(&mut graph, face, distance, pull);
                        targets.insert(face);
                        continue;
                    }
                    if self.pipes.get(&next).is_none_or(Pipe::is_pump) || visited.contains(&next) {
                        continue;
                    }
                    put(&mut graph, face, distance, pull);
                    if distance + 1 >= PUMP_RANGE {
                        targets.insert(face);
                        continue;
                    }
                    put(&mut graph, opposite(face), distance + 1, !pull);
                    frontier.push_back((distance + 1, next));
                }
            }
        }
        let mut valid: BTreeMap<i32, HashSet<Face>> = BTreeMap::new();
        find_ends(&graph, &targets, &mut valid, (pump, side.opposite()), pull);
        for faces in valid.values() {
            let branches = faces.len().saturating_sub(1).max(1) as f32;
            for &face in faces.iter().filter(|f| f.0 != pump) {
                if let (Some(inbound), Some(connection)) = (graph[&face.0].1[face.1 as usize], self.side_mut(face)) {
                    connection.add_pressure(inbound, pressure / branches);
                }
            }
        }
    }

    /// `hasReachedValidEndpoint`
    fn valid_end(&self, access: &impl Access, face: Face, pull: bool) -> bool {
        let (at, back) = opposite(face);
        match self.pipes.get(&at).filter(|p| p.shape.open(back)) {
            Some(pump) if pump.is_pump() => pump.pulls(back) != pull,
            Some(_) => false,
            None => access.tank(at, back).is_some() || self.open_end(access, face),
        }
    }

    // -- Looks ---------------------------------------------------------------------------------

    /// `getRenderedRimAttachment`
    fn rim(&self, access: &impl Access, pos: Pos, shape: Shape, side: Dir) -> Rim {
        const NONE: Rim = Rim { connection: false, connector: false, rim: false, drain: false };
        const DETAILED: Rim = Rim { connector: true, ..NONE };
        const RIM: Rim = Rim { connector: true, rim: true, ..NONE };
        const DRAIN: Rim = Rim { connector: true, drain: true, ..NONE };
        if !shape.open(side) {
            return NONE;
        }
        let at = step(pos, side);
        let other = self.pipes.get(&at).map(|p| p.shape);
        let kind = other.map(|o| o.kind);
        let joined = other.is_some_and(|o| o.open(side.opposite()));
        let base = if kind == Some(Kind::Pump { facing: side.opposite() }) {
            NONE
        } else if access.tank(at, side.opposite()).is_some()
            && !(kind == Some(Kind::Encased) && joined)
            && !access.state(at).is_some_and(|s| s.starts_with(crate::hoses::ID))
        {
            DRAIN
        } else {
            RIM
        };
        match shape.kind {
            Kind::Pump { .. } if base == RIM => NONE,
            Kind::Pump { .. } => base,
            Kind::Encased if base != DRAIN => NONE,
            Kind::Pipe | Kind::Encased => {
                let piped = matches!(kind, Some(Kind::Pipe | Kind::Encased | Kind::Glass));
                if base == RIM && !piped && joined {
                    DETAILED
                } else if base == RIM
                    && kind == Some(Kind::Pipe)
                    && (other.and_then(Shape::straight) == Some(side.axis()) || !access.held(at))
                {
                    // `shouldDrawRim` is false
                    if shape.straight() == Some(side.axis()) { Rim { connection: true, ..NONE } } else { DETAILED }
                } else if base == NONE {
                    DETAILED
                } else {
                    base
                }
            }
            Kind::Glass | Kind::Smart | Kind::Valve { .. } => {
                let glass = kind == Some(Kind::Glass);
                // `IAxisPipe.getAxisOf`
                let axis = other
                    .filter(|o| matches!(o.kind, Kind::Glass | Kind::Smart | Kind::Valve { .. }))
                    .and_then(Shape::straight);
                let without = |r: Rim| Rim { connector: false, ..r };
                if base == RIM && matches!(shape.kind, Kind::Valve { .. }) {
                    NONE
                } else if base == RIM && shape.kind != Kind::Glass && glass {
                    without(RIM)
                } else if base == RIM && kind == Some(Kind::Pipe) || axis == Some(side.axis()) {
                    NONE
                } else {
                    without(base)
                }
            }
        }
    }
}

/// `searchForEndpointRecursively`
fn find_ends(
    graph: &HashMap<Pos, (i32, [Option<bool>; 6])>,
    targets: &HashSet<Face>,
    valid: &mut BTreeMap<i32, HashSet<Face>>,
    from: Face,
    pull: bool,
) -> bool {
    let Some(&(distance, sides)) = graph.get(&from.0) else { return false };
    let mut found = false;
    for side in Dir::ALL.into_iter().filter(|&d| d != from.1) {
        let face = (from.0, side);
        let Some(inbound) = sides[side as usize] else { continue };
        if targets.contains(&face) || inbound == pull && find_ends(graph, targets, valid, opposite(face), pull) {
            valid.entry(distance).or_default().insert(face);
            found = true;
        }
    }
    if found {
        valid.entry(distance).or_default().insert(from);
    }
    found
}

/// `OpenEndedPipe.removeFluidFromSpace`
fn take_from_world(access: &mut impl Access, at: Pos, simulate: bool) -> Option<(String, u32)> {
    let state = access.state(at)?;
    let mut set = |new: String| {
        if !simulate {
            access.set_state(at, new);
        }
    };
    // `VanillaFluidTargets.drainBlock`
    if state.contains("honey_level=5") {
        set(state.replace("honey_level=5", "honey_level=0"));
        return Some(("create:honey".into(), 250));
    }
    if state.starts_with("minecraft:lava_cauldron") {
        set("minecraft:cauldron".into());
        return Some(("minecraft:lava".into(), 1000));
    }
    if state.starts_with("minecraft:water_cauldron") && state.contains("level=3") {
        set("minecraft:cauldron".into());
        return Some(("minecraft:water".into(), 1000));
    }
    let loggable = state.contains("waterlogged=");
    let (fluid, true) = world_fluid(&state)? else { return None };
    if loggable {
        set(state.replace("waterlogged=true", "waterlogged=false"));
    } else if !access.replaceable(at) {
        return None;
    } else if !simulate && !(fluid == "minecraft:water" && refills(access, at)) {
        access.set_state(at, format!("{fluid}[level=14]"));
    }
    Some((fluid.into(), 1000))
}

/// Whether water taken away here is a source again at once.
fn refills(access: &impl Access, at: Pos) -> bool {
    let source = |pos: Pos| access.state(pos).as_deref().and_then(world_fluid) == Some(("minecraft:water", true));
    let beside = [Dir::North, Dir::South, Dir::West, Dir::East].into_iter().filter(|&d| source(step(at, d))).count();
    let below = step(at, Dir::Down);
    beside >= 2 && (source(below) || access.blocks(below, Dir::Up))
}

/// `OpenEndedPipe.provideFluidToSpace`
fn give_to_world(access: &mut impl Access, at: Pos, fluid: Option<&str>, simulate: bool) -> bool {
    let (Some(state), Some(fluid)) = (access.state(at), fluid) else { return false };
    let loggable = state.contains("waterlogged=");
    if !loggable && !access.replaceable(at) {
        return false;
    }
    // One that is no block just runs out.
    if !has_block(fluid) {
        return true;
    }
    if let Some(there) = world_fluid(&state) {
        if there.0 != fluid {
            if let Some(block) = spill_collision(fluid, there) {
                access.set_state(at, block.into());
            }
            return false;
        }
        if there.1 {
            return false;
        }
    }
    if loggable && fluid != "minecraft:water" {
        return false;
    }
    if !simulate {
        access.set_state(
            at,
            if loggable { state.replace("waterlogged=false", "waterlogged=true") } else { format!("{fluid}[level=0]") },
        );
    }
    true
}

/// `FluidPipeBlock.canConnectTo`: whether the block `state`, on `side` of a pipe, takes part.
pub fn connects_to(state: &str, side: Dir) -> bool {
    // Pipes always turn towards another plain pipe.
    state.split('[').next() == Some(PIPE)
        || has_tank(state, side.opposite())
        || vanilla_target(state)
        || Shape::from_state(state).is_some_and(|s| s.open(side.opposite()))
}

/// Blocks with a fluid handler on that side of theirs.
pub fn has_tank(state: &str, side: Dir) -> bool {
    match state.split('[').next() {
        Some(crate::tanks::ID | crate::tanks::CREATIVE_ID | "create:basin") => true,
        Some("create:item_drain") => side != Dir::Up,
        Some("create:spout") => side != Dir::Down,
        Some(crate::hoses::ID) => crate::hose_hooks::has_pipe(state, side),
        _ => false,
    }
}

/// `FluidPipeBlock.updateBlockState`
pub fn joined(old: [bool; 6], preferred: Dir, ignore: Option<Dir>, read: impl Fn(Dir) -> bool) -> [bool; 6] {
    let mut ports = old;
    for d in Dir::ALL.into_iter().filter(|&d| Some(d) != ignore) {
        ports[d as usize] = read(d);
    }
    let mut open = Dir::ALL.into_iter().filter(|&d| ports[d as usize]);
    match (open.next(), open.next()) {
        (Some(_), Some(_)) => ports,
        (Some(one), None) => {
            ports[one.opposite() as usize] = true;
            ports
        }
        _ if old.iter().filter(|&&o| o).count() == 2 => old,
        _ => along(preferred.axis()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct World {
        blocks: HashMap<Pos, String>,
        tanks: HashMap<Pos, (Option<(String, u32)>, u32)>,
        speed: f32,
        time: u64,
        collided: Vec<(Pos, Option<&'static str>)>,
        filter: Option<String>,
    }

    impl Access for World {
        fn state(&self, pos: Pos) -> Option<String> {
            Some(self.blocks.get(&pos).cloned().unwrap_or_else(|| "minecraft:air".into()))
        }
        fn loaded(&self, _: Pos) -> bool {
            true
        }
        fn blocks(&self, pos: Pos, _: Dir) -> bool {
            self.blocks.get(&pos).is_some_and(|b| b == "minecraft:stone")
        }
        fn replaceable(&self, pos: Pos) -> bool {
            self.state(pos).is_some_and(|b| b == "minecraft:air" || b.starts_with("minecraft:water") || b.starts_with("minecraft:lava"))
        }
        fn tank(&self, pos: Pos, _: Dir) -> Option<Pos> {
            self.tanks.contains_key(&pos).then_some(pos)
        }
        fn contents(&mut self, tank: Pos) -> Vec<(String, u32)> {
            self.tanks[&tank].0.clone().into_iter().collect()
        }
        fn drain(&mut self, tank: Pos, fluid: Option<&str>, amount: u32, simulate: bool) -> Option<(String, u32)> {
            let held = &mut self.tanks.get_mut(&tank)?.0;
            let (id, there) = held.as_mut()?;
            if fluid.is_some_and(|f| f != id) {
                return None;
            }
            let out = (id.clone(), amount.min(*there));
            if !simulate {
                *there -= out.1;
                if *there == 0 {
                    *held = None;
                }
            }
            Some(out)
        }
        fn fill(&mut self, tank: Pos, fluid: &str, amount: u32, simulate: bool) -> u32 {
            let (held, capacity) = self.tanks.get_mut(&tank).unwrap();
            if held.as_ref().is_some_and(|h| h.0 != fluid) {
                return 0;
            }
            let there = held.as_ref().map_or(0, |h| h.1);
            let amount = amount.min(*capacity - there);
            if !simulate {
                *held = Some((fluid.into(), there + amount));
            }
            amount
        }
        fn speed(&self, _: Pos) -> f32 {
            self.speed
        }
        fn filter(&self, _: Pos, fluid: &str) -> bool {
            self.filter.as_deref().is_none_or(|f| f == fluid)
        }
        fn set_state(&mut self, pos: Pos, state: String) {
            self.blocks.insert(pos, state);
        }
        fn collide(&mut self, pos: Pos, block: Option<&'static str>) {
            self.collided.push((pos, block));
        }
        fn pour_over(&mut self, _: Pos, _: Dir, _: &str) {}
        fn time(&self) -> u64 {
            self.time
        }
    }

    const X: &str = "create:glass_fluid_pipe[axis=x]";
    const PUSH_EAST: &str = "create:mechanical_pump[facing=east]";

    impl World {
        fn put(&mut self, pipes: &mut Pipes, pos: Pos, state: &str) {
            self.blocks.insert(pos, state.into());
            pipes.set_state(pos, Shape::from_state(state));
        }
        fn tank_at(&mut self, pos: Pos, fluid: Option<(&str, u32)>) {
            self.blocks.insert(pos, "create:fluid_tank".into());
            self.tanks.insert(pos, (fluid.map(|(f, a)| (f.into(), a)), 8000));
        }
        fn held(&self, pos: Pos) -> u32 {
            self.tanks[&pos].0.as_ref().map_or(0, |f| f.1)
        }
        fn run(&mut self, pipes: &mut Pipes, ticks: usize) {
            for _ in 0..ticks {
                self.time += 1;
                pipes.tick(self);
            }
        }
    }

    /// A tank, a pipe, a pump and a pipe, going east.
    fn line(fluid: &str) -> (World, Pipes) {
        let (mut w, mut p) = (World { speed: 64.0, ..World::default() }, Pipes::default());
        w.tank_at([0, 0, 0], Some((fluid, 8000)));
        w.put(&mut p, [1, 0, 0], X);
        w.put(&mut p, [2, 0, 0], PUSH_EAST);
        w.put(&mut p, [3, 0, 0], X);
        (w, p)
    }

    #[test]
    fn a_pump_moves_half_its_speed_each_tick_and_loses_nothing() {
        let (mut w, mut p) = line("minecraft:water");
        w.tank_at([4, 0, 0], None);
        w.run(&mut p, 60);
        let before = w.held([4, 0, 0]);
        w.run(&mut p, 10);
        assert_eq!(w.held([4, 0, 0]) - before, 320);
        assert_eq!(w.held([0, 0, 0]) + w.held([4, 0, 0]), 8000);
        w.run(&mut p, 300);
        assert_eq!((w.held([0, 0, 0]), w.held([4, 0, 0])), (0, 8000));
    }

    #[test]
    fn a_pump_that_stops_moves_nothing_more() {
        let (mut w, mut p) = line("minecraft:water");
        w.tank_at([4, 0, 0], None);
        w.run(&mut p, 60);
        w.speed = 0.0;
        w.run(&mut p, 5);
        let before = w.held([4, 0, 0]);
        w.run(&mut p, 20);
        assert_eq!(w.held([4, 0, 0]), before);
        assert!(p.iter().all(|(_, p)| p.sides.iter().flatten().all(|c| c.flow.is_none())));
    }

    #[test]
    fn a_fork_shares_evenly() {
        let (mut w, mut p) = line("minecraft:water");
        w.put(&mut p, [4, 0, 0], "create:fluid_pipe[down=false,east=false,north=true,south=true,up=false,west=true]");
        w.tank_at([4, 0, -1], None);
        w.tank_at([4, 0, 1], None);
        w.run(&mut p, 120);
        let (a, b) = (w.held([4, 0, -1]), w.held([4, 0, 1]));
        assert!(a > 500 && a.abs_diff(b) <= 1, "{a} {b}");
        assert_eq!(a + b + w.held([0, 0, 0]), 8000);
    }

    #[test]
    fn open_ends_place_and_drink_whole_blocks() {
        let (mut w, mut p) = line("minecraft:water");
        w.run(&mut p, 80);
        assert_eq!(w.state([4, 0, 0]).unwrap(), "minecraft:water[level=0]");
        assert_eq!(w.held([0, 0, 0]), 7000);

        let (mut w, mut p) = line("minecraft:water");
        w.tanks.clear();
        w.blocks.insert([0, 0, 0], "minecraft:lava[level=0]".into());
        w.tank_at([4, 0, 0], None);
        w.run(&mut p, 120);
        assert_eq!(w.tanks[&[4, 0, 0]].0, Some(("minecraft:lava".into(), 1000)));
        assert_eq!(w.state([0, 0, 0]).unwrap(), "minecraft:lava[level=14]");
    }

    #[test]
    fn water_and_lava_turn_a_pipe_into_cobblestone() {
        let (mut w, mut p) = line("minecraft:water");
        // Two pumps against each other press on nothing, so there is a way out between them.
        w.put(&mut p, [3, 0, 0], "create:fluid_pipe[down=false,east=true,north=true,south=false,up=false,west=true]");
        w.put(&mut p, [4, 0, 0], "create:mechanical_pump[facing=west]");
        w.tank_at([5, 0, 0], Some(("minecraft:lava", 8000)));
        w.run(&mut p, 80);
        assert!(w.collided.iter().any(|c| c.1 == Some("minecraft:cobblestone")));
    }

    #[test]
    fn valves_and_filters_hold_fluids_back() {
        let valve = |open| format!("create:fluid_valve[axis_along_first=true,enabled={open},facing=up]");
        // Handle up, shaft along x: fluid goes along z. Turn it for a line along x.
        assert_eq!(Shape::from_state(&valve(true)).unwrap().straight(), Some(Axis::Z));
        let valve = |open| valve(open).replace("first=true", "first=false");
        assert_eq!(Shape::from_state(&valve(true)).unwrap().straight(), Some(Axis::X));
        let (mut w, mut p) = line("minecraft:water");
        w.put(&mut p, [4, 0, 0], &valve(false));
        w.tank_at([5, 0, 0], None);
        // The same shaft turns it open; it takes a while.
        w.run(&mut p, 3);
        assert_eq!(w.state([4, 0, 0]).unwrap(), valve(false));
        w.run(&mut p, 5);
        assert_eq!(w.state([4, 0, 0]).unwrap(), valve(true));
        assert_eq!(w.held([5, 0, 0]), 0);
        w.put(&mut p, [4, 0, 0], &valve(true));
        w.run(&mut p, 60);
        assert!(w.held([5, 0, 0]) > 0);

        for (filter, passes) in [("minecraft:water", true), ("minecraft:lava", false)] {
            let (mut w, mut p) = line("minecraft:water");
            w.filter = Some(HeldItem::new(filter, 1));
            w.put(&mut p, [1, 0, 0], "create:smart_fluid_pipe[face=floor,facing=east]");
            w.tank_at([4, 0, 0], None);
            w.run(&mut p, 80);
            assert_eq!(w.held([4, 0, 0]) > 0, passes);
        }
    }

    #[test]
    fn pressure_ends_after_sixteen_blocks() {
        for (length, reaches) in [(14, true), (17, false)] {
            let (mut w, mut p) = line("minecraft:water");
            for x in 4..3 + length {
                w.put(&mut p, [x, 0, 0], X);
            }
            w.tank_at([3 + length, 0, 0], None);
            w.run(&mut p, 300);
            assert_eq!(w.held([3 + length, 0, 0]) > 0, reaches, "{length}");
        }
    }

    #[test]
    fn pipes_join_their_neighbours_or_go_straight() {
        let none = [false; 6];
        assert_eq!(joined(none, Dir::Up, None, |_| false), along(Axis::Y));
        assert_eq!(joined(none, Dir::Up, None, |d| d == Dir::East), along(Axis::X));
        let corner = joined(none, Dir::Up, None, |d| matches!(d, Dir::East | Dir::North));
        assert_eq!(corner.iter().filter(|&&o| o).count(), 2);
        // The last neighbour is gone: it stays as it was.
        assert_eq!(joined(along(Axis::Z), Dir::Up, None, |_| false), along(Axis::Z));
        assert!(connects_to("create:item_drain", Dir::East) && !connects_to("create:item_drain", Dir::Down));
        assert!(connects_to("create:spout[x=y]", Dir::Down) && !connects_to("create:spout", Dir::Up));
    }

    #[test]
    fn ends_get_rims_and_drains() {
        let (mut w, mut p) = line("minecraft:water");
        w.run(&mut p, 1);
        let rims = p.get([1, 0, 0]).unwrap().rims;
        assert!(rims[Dir::West as usize].drain && !rims[Dir::West as usize].connector);
        let end = p.get([3, 0, 0]).unwrap().rims;
        assert!(end[Dir::East as usize].rim);
        assert_eq!(p.get([2, 0, 0]).unwrap().rims, [Rim::default(); 6]);
    }
}
