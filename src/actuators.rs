//! Mechanical Pistons and Rope Pulleys: `LinearActuatorBlockEntity`, `MechanicalPistonBlockEntity`
//! with `PistonContraption`, and `PulleyBlockEntity` with `PulleyContraption`.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use mod_api::*;

use crate::belt_hooks::block_string;
use crate::contraptions::{self, Base, Found, Held, Owner, Refusal, Solid, View, facing_of, id_of, prop, sound};
use crate::engine::contraption::collider::Place;
use crate::engine::contraption::linear::{Action, LinearActuator, Mode};
use crate::engine::contraption::piston::{self, Layout, PlanError};
use crate::engine::contraption::pulley::{self, Drive, LandingCell, RopeEdit, Segment};
use crate::engine::contraption::{Cell, CaptureView, QuarterTurn};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::{Slot, horizontal_angle};
use crate::sequenced_gearshift::Kind as Turn;
use crate::tunnels::add;
use crate::{CreateState, state};

pub const PISTON: &str = "create:mechanical_piston";
pub const STICKY: &str = "create:sticky_mechanical_piston";
pub const POLE: &str = "create:piston_extension_pole";
pub const HEAD: &str = "create:mechanical_piston_head";
pub const PULLEY: &str = "create:rope_pulley";
pub const ROPE: &str = "create:rope";
pub const MAGNET: &str = "create:pulley_magnet";
/// `IControlContraption.MovementMode`: the icons and names.
pub const MODES: [(&str, &str); 3] = [
    ("move_place", "Always Place when Stopped"),
    ("move_place_returned", "Place only in Starting Position"),
    ("move_never_place", "Place only when Anchor Destroyed"),
];
/// Ticks the ropes are still drawn for after they went back into the world.
const LINGER: u8 = 2;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Piston { facing: Dir, sticky: bool },
    Pulley { axis: Axis },
}

impl Kind {
    pub fn of(id: &str, facing: Option<Dir>, axis: Option<Axis>) -> Option<Self> {
        match id {
            PISTON | STICKY => Some(Self::Piston { facing: facing?, sticky: id == STICKY }),
            PULLEY => Some(Self::Pulley { axis: axis? }),
            _ => None,
        }
    }

    pub fn of_state(text: &str) -> Option<Self> {
        Self::of(id_of(text), facing_of(text), prop(text, "axis").map(crate::axis_from_str))
    }

    /// Which way the structure goes as the offset grows.
    fn forward(self) -> Dir {
        match self {
            Self::Piston { facing, .. } => facing,
            Self::Pulley { .. } => Dir::Down,
        }
    }

    pub fn owner(self, pos: Pos) -> Owner {
        match self {
            Self::Piston { .. } => Owner::Piston(pos),
            Self::Pulley { .. } => Owner::Pulley(pos),
        }
    }

    /// `convertToLinear`, along `forward`.
    fn speed(self, rpm: f32) -> f32 {
        match self {
            Self::Piston { facing, .. } => piston::directional_speed(rpm, facing),
            Self::Pulley { .. } => pulley::directional_speed(rpm),
        }
    }

    /// `toPosition`: where the structure's anchor is.
    pub fn place(self, pos: Pos, offset: f32) -> Place {
        let to = self.forward().vector();
        let far = f64::from(offset) + 1.0;
        let at = std::array::from_fn(|i| f64::from(pos[i]) + f64::from(to[i]) * far);
        Place { at, axis: Axis::Y, angle: 0.0 }
    }
}

pub struct Actuator {
    pub kind: Kind,
    pub mode: Mode,
    /// `AssemblyException`, as the goggles show it.
    pub error: Option<String>,
    /// While it moves something, or lowers its rope.
    core: Option<LinearActuator>,
    /// `needsContraption`: false for a rope with nothing on it.
    payload: bool,
    /// `assembleNextTick`
    assemble: bool,
    /// `sequencedOffsetLimit` before it starts.
    limit: Option<f64>,
    /// The speed of the last tick, without and with overstress.
    seen: (f32, f32),
    /// How far it was out on the last tick, and how far it is.
    shown: (f32, f32),
    linger: u8,
    /// The pulley that moves what this one only holds a rope to, and the reverse.
    pub parent: Option<Pos>,
    pub children: Vec<Pos>,
}

/// What a save keeps of a running one.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Run {
    pub initial: u32,
    pub limit: u32,
    pub offset: f32,
    pub waiting: bool,
    pub sequence_left: Option<f64>,
    pub payload: bool,
}

impl Actuator {
    pub fn new(kind: Kind) -> Self {
        Self {
            kind,
            mode: Mode::default(),
            error: None,
            core: None,
            payload: false,
            assemble: false,
            limit: None,
            seen: (0.0, 0.0),
            shown: (0.0, 0.0),
            linger: 0,
            parent: None,
            children: Vec::new(),
        }
    }

    /// The movement mode, as an index into [`MODES`].
    pub fn setting(&self) -> i32 {
        match self.mode {
            Mode::Place => 0,
            Mode::PlaceReturned => 1,
            Mode::NeverPlace => 2,
        }
    }

    /// The casing its structure passes through.
    pub fn base(&self, pos: Pos) -> Option<Base> {
        match self.kind {
            Kind::Piston { facing, .. } => Some(Base { pos, facing, gone: false }),
            Kind::Pulley { .. } => None,
        }
    }

    /// False when it was set to that already.
    pub fn set_mode(&mut self, index: i32) -> bool {
        if self.setting() == index {
            return false;
        }
        self.mode = match index {
            1 => Mode::PlaceReturned,
            2 => Mode::NeverPlace,
            _ => Mode::Place,
        };
        if let Some(core) = &mut self.core {
            core.mode_changed();
        }
        true
    }

    pub fn seen_speed(&self) -> (f32, f32) {
        self.seen
    }

    pub fn saw_speed(&mut self, theoretical: f32, effective: f32) {
        self.seen = (theoretical, effective);
    }

    /// The rope that hangs in the world.
    pub fn rest(&self) -> f32 {
        self.shown.1
    }

    pub fn set_rest(&mut self, offset: f32) {
        self.shown = (offset, offset);
    }

    pub fn run(&self) -> Option<Run> {
        self.core.as_ref().map(|core| Run {
            initial: core.initial(),
            limit: core.limit(),
            offset: core.offset(),
            waiting: core.waiting(),
            sequence_left: core.sequence_left(),
            payload: self.payload,
        })
    }

    pub fn resume(&mut self, run: Run) {
        self.core = LinearActuator::resume(run.initial, run.limit, run.offset, run.waiting, run.sequence_left);
        self.payload = run.payload;
        self.set_rest(run.offset);
    }

    pub fn is_queued(&self) -> bool {
        self.assemble
    }

    pub fn queue(&mut self) {
        self.assemble = true;
    }

    /// `getInterpolatedOffset`
    pub fn offset(&self, partial: f32) -> f32 {
        self.shown.0 + (self.shown.1 - self.shown.0) * partial
    }

    /// `PulleyRenderer.isPulleyRunning`
    pub fn draws_rope(&self) -> bool {
        self.core.is_some() || self.parent.is_some() || self.linger > 0
    }

    /// An empty hand on it.
    fn click(&mut self) {
        match &mut self.core {
            Some(core) => core.request_refresh(),
            None => self.assemble = true,
        }
    }
}

#[derive(Default)]
pub struct Writes {
    /// Ropes that go out of the world, and whether water stays behind.
    hoist: Vec<(Pos, bool)>,
    /// Pulleys that put back this much rope.
    lower: Vec<(Pos, u32)>,
    breaks: Vec<Pos>,
}

/// A rope that lost a neighbour.
#[derive(Clone, Copy, Debug)]
pub enum Snap {
    /// A piece of it went.
    Rope(Pos),
    /// The pulley above it went.
    Pulley(Pos),
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, kind: Option<Kind>) {
    let old = st.storage.actuators.get(&pos).map(|a| a.kind);
    if old == kind {
        return;
    }
    let same = match (old, kind) {
        (Some(Kind::Piston { sticky: a, .. }), Some(Kind::Piston { sticky: b, .. })) => a == b,
        (Some(Kind::Pulley { .. }), Some(Kind::Pulley { .. })) => true,
        _ => false,
    };
    if same && let (Some(kind), Some(actuator)) = (kind, st.storage.actuators.get_mut(&pos)) {
        actuator.kind = kind;
        return;
    }
    if old.is_some() {
        remove(st, pos);
    }
    if let Some(kind) = kind {
        st.storage.actuators.insert(pos, Actuator::new(kind));
    }
}

/// `remove`: whatever it moved lands where it is.
fn remove(st: &mut CreateState, pos: Pos) {
    let Some(mut actuator) = st.storage.actuators.remove(&pos) else { return };
    if let Kind::Piston { facing, .. } = actuator.kind
        && let Some(body) = st.storage.bodies.get_mut(&Owner::Piston(pos))
    {
        body.base = Some(Base { pos, facing, gone: true });
    }
    if matches!(actuator.kind, Kind::Pulley { .. }) {
        st.snapped.push(Snap::Pulley(pos));
    }
    let offset = actuator.core.take().map(|core| core.grid_offset());
    if let Some(offset) = offset {
        land(st, pos, &mut actuator, offset);
    }
}

/// `disassemble`, except for the rope of the pulley itself.
fn land(st: &mut CreateState, pos: Pos, actuator: &mut Actuator, offset: u32) {
    let place = actuator.kind.place(pos, offset as f32);
    contraptions::stop(st, actuator.kind.owner(pos), place.at.map(|v| v.round() as i32), QuarterTurn::IDENTITY);
    actuator.payload = false;
    for child in std::mem::take(&mut actuator.children) {
        if let Some(other) = st.storage.actuators.get_mut(&child).filter(|a| a.parent == Some(pos)) {
            other.parent = None;
            other.set_rest(offset as f32);
            other.linger = LINGER;
            st.lowered.push((child, offset));
        }
    }
}

pub fn tick(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    moving: &mut contraptions::Writes,
    writes: &mut Writes,
) {
    snap(host, level, st, writes);
    let all: Vec<Pos> = st.storage.actuators.keys().copied().collect();
    for pos in all {
        // Out of the map while it moves, so the rest of the level can be asked about.
        let Some(mut actuator) = st.storage.actuators.remove(&pos) else { continue };
        let mut mirrors = Vec::new();
        let landed = tick_one(host, level, st, pos, &mut actuator, &mut mirrors, moving, writes);
        if let Some(offset) = landed {
            actuator.core = None;
            actuator.shown.1 = offset as f32;
            actuator.linger = LINGER;
            land(st, pos, &mut actuator, offset);
            if matches!(actuator.kind, Kind::Pulley { .. }) {
                st.lowered.push((pos, offset));
            }
        } else if actuator.core.is_some()
            && let Some(body) = st.storage.bodies.get_mut(&actuator.kind.owner(pos)).filter(|b| b.alive())
        {
            body.now = actuator.kind.place(pos, actuator.shown.1);
        }
        for mirror in mirrors {
            start_mirroring(host, level, st, (pos, &mut actuator), mirror, writes);
        }
        st.storage.actuators.insert(pos, actuator);
    }
    writes.lower.append(&mut st.lowered);
}

/// The offset it lands at, when it stopped.
#[allow(clippy::too_many_arguments)]
fn tick_one(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    actuator: &mut Actuator,
    mirrors: &mut Vec<Pos>,
    moving: &mut contraptions::Writes,
    writes: &mut Writes,
) -> Option<u32> {
    let kind = actuator.kind;
    actuator.linger = actuator.linger.saturating_sub(1);
    actuator.shown.0 = actuator.shown.1;
    let node = st.kinetics.nodes.get(&pos);
    let (theoretical, rpm) = node.map_or((0.0, 0.0), |n| (n.theoretical, n.rpm));
    let context = node.and_then(|n| n.shift.context);
    if theoretical != 0.0 {
        st.saves.woke(pos);
    } else if st.saves.is_waking(pos, st.tick_counter) {
        // The shafts of a loaded world turn a moment later.
        return None;
    }
    let owner = kind.owner(pos);
    let stalled = contraptions::is_stalled(st, owner);
    // `onSpeedChanged`
    if actuator.seen != (theoretical, rpm) {
        let before = actuator.seen.1;
        actuator.seen = (theoretical, rpm);
        actuator.limit = None;
        if actuator.parent.is_none() {
            let distance = context.filter(|c| c.kind == Turn::TurnDistance).map(|c| c.effective(theoretical));
            match &mut actuator.core {
                Some(core) => {
                    if core.speed_changed(before, rpm, stalled, distance) {
                        contraptions::stop_tools(st, owner);
                    }
                }
                None => {
                    actuator.assemble = true;
                    actuator.limit = distance;
                }
            }
        }
    }
    if actuator.parent.is_some() {
        return None;
    }
    let Some(core) = &mut actuator.core else {
        if std::mem::take(&mut actuator.assemble) && rpm != 0.0 {
            let started = match kind {
                Kind::Piston { facing, sticky } => {
                    start_piston(host, level, st, pos, facing, sticky, rpm, moving).map(|s| s.map(|s| (s, true)))
                }
                Kind::Pulley { .. } => start_pulley(host, level, st, pos, rpm, mirrors, moving, writes),
            };
            match started {
                Ok(started) => {
                    actuator.error = None;
                    if let Some(((initial, limit), payload)) = started {
                        let left = actuator.limit.take();
                        actuator.core = LinearActuator::resume(initial, limit, initial as f32, false, left);
                        actuator.payload = payload;
                        actuator.set_rest(initial as f32);
                    }
                }
                Err(Refusal::Error(error)) => actuator.error = Some(error),
                Err(Refusal::Later(mills)) => {
                    crate::windmills::stop_for_movement(st, mills);
                    actuator.assemble = true;
                }
            }
        }
        return None;
    };
    let solid = st.storage.bodies.get(&owner).and_then(|b| b.solid().cloned());
    let forward = kind.forward().vector().map(f64::from);
    let runs_into = |from: f32, to: f32| {
        let Some(solid) = &solid else { return false };
        let by = f64::from(to) - f64::from(from);
        // `moveAndCollideContraption` moves it first: from where it rests, its own cells aren't in the way.
        contraptions::collides(host, level, st, owner, solid, kind.place(pos, to).at, forward.map(|v| v * by))
    };
    let speed = kind.speed(rpm);
    let action = match kind {
        Kind::Piston { .. } => {
            core.tick(rpm, speed, actuator.mode, stalled, |m| runs_into(m.from, m.to))
        }
        Kind::Pulley { .. } => {
            let mut drive = Drive { actuator: core.clone(), has_payload: actuator.payload };
            let offset = core.offset();
            let left = core.sequence_left().map_or(f32::MAX, |l| l as f32);
            let step = speed.clamp(-left, left);
            let action = drive.tick(
                pos,
                rpm,
                actuator.mode,
                stalled,
                |_| runs_into(offset, offset + step),
                |below| {
                    let there = View::of(host, level, st).inspect(below);
                    matches!(there, Cell::Block(rules) if !rules.brittle)
                },
            );
            *core = drive.actuator;
            action
        }
    };
    let before = actuator.shown.0;
    actuator.shown.1 = core.offset();
    if matches!(kind, Kind::Pulley { .. }) && before < 200.0 && actuator.shown.1 >= 200.0 {
        crate::advancements::award(st, pos, "pulley_maxed");
    }
    let Action::Place { grid_offset, retry_extension } = action else { return None };
    actuator.assemble = retry_extension;
    Some(grid_offset)
}

// ---------------------------------------------------------------------------------------------
// Pistons
// ---------------------------------------------------------------------------------------------

fn piston_cell(view: &View, pos: Pos) -> piston::Cell {
    let text = view.text(pos).unwrap_or_default();
    let waterlogged = prop(&text, "waterlogged") == Some("true");
    if let Some(facing) = facing_of(&text) {
        let part = match id_of(&text) {
            POLE => Some(piston::Part::Pole { waterlogged }),
            HEAD => Some(piston::Part::Head { sticky: prop(&text, "type") == Some("sticky"), waterlogged }),
            _ => None,
        };
        if let Some(part) = part {
            return piston::Cell::Extension { facing, part };
        }
    }
    match view.inspect(pos) {
        Cell::Empty => piston::Cell::Empty,
        Cell::OutsideWorld => piston::Cell::OutsideWorld,
        Cell::Unloaded => piston::Cell::Unloaded,
        Cell::Block(rules) => {
            let wool_carpet = text.starts_with("minecraft:") && id_of(&text).ends_with("_carpet") && !text.contains("moss");
            piston::Cell::Block { rules, wool_carpet }
        }
    }
}

fn part_state(part: piston::Part, facing: Dir) -> String {
    let facing = facing.name();
    match part {
        piston::Part::Pole { waterlogged } => format!("{POLE}[facing={facing},waterlogged={waterlogged}]"),
        piston::Part::Head { sticky, waterlogged } => {
            let kind = if sticky { "sticky" } else { "normal" };
            format!("{HEAD}[facing={facing},type={kind},waterlogged={waterlogged}]")
        }
    }
}

/// `MechanicalPistonBlockEntity.assemble`: how far it is out, and how far it can go.
#[allow(clippy::too_many_arguments)]
fn start_piston(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    facing: Dir,
    sticky: bool,
    rpm: f32,
    writes: &mut contraptions::Writes,
) -> Result<Option<(u32, u32)>, Refusal> {
    let speed = piston::directional_speed(rpm, facing);
    let retracting = speed < 0.0;
    let to = if retracting { facing.opposite() } else { facing };
    let (layout, seeds) = {
        let view = View::of(host, level, st);
        let refused = |e| Refusal::Error(contraptions::refusal(&view, e));
        let extended = view.text(pos).is_some_and(|t| prop(&t, "state") == Some("extended"));
        let cell = |p| piston_cell(&view, p);
        let layout = Layout::scan(pos, facing, sticky, extended, piston::MAX_POLES, cell).map_err(|e| match e {
            PlanError::Capture(e) => refused(e),
            PlanError::NoPoles => Refusal::Error("The Piston is missing some extension Poles".into()),
            PlanError::TooManyPoles => Refusal::Error(format!(
                "There are too many extension Poles attached to this Piston.\nThe configured maximum is: {}",
                piston::MAX_POLES
            )),
        })?;
        let seeds = layout.payload_frontier(retracting, piston::MAX_CHASSIS_RANGE, cell).map_err(refused)?;
        (layout, seeds)
    };
    let start = Kind::Piston { facing, sticky }.place(pos, layout.initial_offset as f32);
    let anchor = start.at.map(|v| v.round() as i32);
    let mut found = if seeds.is_empty() {
        Found::default()
    } else {
        contraptions::capture(host, level, st, anchor, &seeds, |p| layout.anchors(p), Some(to))?
    };
    // `addBlock` puts what was caught over the poles.
    for part in &layout.parts {
        if !found.blocks.iter().any(|b| b.at == part.local) {
            found.blocks.push(Held { at: part.local, state: part_state(part.part, facing), ..Held::default() });
        }
    }
    let solid = Solid::new(host, level, &found.blocks, anchor);
    if contraptions::is_blocked(host, level, &solid, add(anchor, to.vector()), to) || !layout.can_start(speed) {
        return Ok(None);
    }
    let base = Base { pos, facing, gone: false };
    contraptions::launch(st, Owner::Piston(pos), found, start, Some(base), writes);
    Ok(Some((layout.initial_offset, layout.extension_length)))
}

/// `MechanicalPistonBlock.tick`: a pole behind the piston at last.
pub fn pole_placed(st: &mut CreateState, pos: Pos, facing: Dir) {
    for d in [facing, facing.opposite()] {
        if let Some(actuator) = st.storage.actuators.get_mut(&add(pos, d.vector()))
            && matches!(actuator.kind, Kind::Piston { facing, .. } if facing == d)
        {
            actuator.error = None;
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Pulleys
// ---------------------------------------------------------------------------------------------

fn is_rope(id: &str) -> bool {
    matches!(id, ROPE | MAGNET)
}

fn rope_cell(host: &dyn Host, level: LevelRef, pos: Pos) -> pulley::Cell {
    let Some(text) = block_string(host, level, pos) else { return pulley::Cell::Unloaded };
    let part = match id_of(&text) {
        ROPE => pulley::Part::Rope,
        MAGNET => pulley::Part::Magnet,
        PULLEY => return pulley::Cell::Pulley,
        _ => return pulley::Cell::Other,
    };
    pulley::Cell::Rope(Segment { part, waterlogged: prop(&text, "waterlogged") == Some("true") })
}

fn scan_rope(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<pulley::Layout> {
    let (lowest, _) = level.height(host)?;
    pulley::Layout::scan(pos, lowest, pulley::DEFAULT_MAX_ROPE_LENGTH, |p| rope_cell(host, level, p)).ok()
}

/// `PulleyBlockEntity.assemble`: how far it is out and how far it can go, and whether it holds
/// anything.
#[allow(clippy::too_many_arguments)]
fn start_pulley(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    rpm: f32,
    mirrors: &mut Vec<Pos>,
    moving: &mut contraptions::Writes,
    writes: &mut Writes,
) -> Result<Option<((u32, u32), bool)>, Refusal> {
    let Some(layout) = scan_rope(host, level, pos) else { return Ok(None) };
    let (initial, range) = (layout.initial_offset, layout.extension_range);
    if rpm > 0.0 && initial >= range || rpm < 0.0 && initial == 0 {
        return Ok(None);
    }
    let start = Kind::Pulley { axis: Axis::X }.place(pos, initial as f32);
    let anchor = start.at.map(|v| v.round() as i32);
    let found = contraptions::capture(host, level, st, anchor, &[anchor], |p| layout.anchors(p), None)?;
    let solid = Solid::new(host, level, &found.blocks, anchor);
    let to = if rpm > 0.0 { Dir::Down } else { Dir::Up };
    if rpm > 0.0 && contraptions::is_blocked(host, level, &solid, add(anchor, to.vector()), to) {
        return Ok(None);
    }
    hoist(&layout, writes);
    let payload = !found.blocks.is_empty();
    if payload {
        contraptions::launch(st, Owner::Pulley(pos), found, start, None, moving);
        let top = solid.leading(Dir::Up).iter().filter(|p| p[1] == 0);
        mirrors.extend(top.map(|p| [anchor[0] + p[0], pos[1], anchor[2] + p[2]]).filter(|p| *p != pos));
    }
    Ok(Some(((initial, range), payload)))
}

/// `removeRopes`
fn hoist(layout: &pulley::Layout, writes: &mut Writes) {
    writes.hoist.extend(layout.remove.iter().map(|(p, segment)| (*p, segment.waterlogged)));
}

/// `startMirroringOther`
fn start_mirroring(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    (parent, pulling): (Pos, &mut Actuator),
    pos: Pos,
    writes: &mut Writes,
) {
    let Some(other) = st.storage.actuators.get_mut(&pos) else { return };
    if !matches!(other.kind, Kind::Pulley { .. }) || other.core.is_some() || other.parent.is_some() {
        return;
    }
    other.parent = Some(parent);
    pulling.children.push(pos);
    let rpm = other.seen.1;
    let Some(layout) = scan_rope(host, level, pos) else { return };
    let (offset, range) = (layout.initial_offset, layout.extension_range);
    if !(rpm > 0.0 && offset >= range || rpm < 0.0 && offset == 0) {
        hoist(&layout, writes);
    }
}

/// `RopeBlockBase.onRemove` and `PulleyBlock.onRemove`: a rope that is cut falls apart.
fn snap(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    for snap in std::mem::take(&mut st.snapped) {
        let below = |pos: Pos| add(pos, Dir::Down.vector());
        let from = match snap {
            Snap::Rope(pos) => pos,
            Snap::Pulley(pos) => {
                if !matches!(rope_cell(host, level, below(pos)), pulley::Cell::Rope(_)) {
                    continue;
                }
                writes.breaks.push(below(pos));
                below(pos)
            }
        };
        let read = |p| rope_cell(host, level, p);
        let Ok(broken) = pulley::plan_rope_break(from, 2 * pulley::DEFAULT_MAX_ROPE_LENGTH as usize, read) else {
            continue;
        };
        writes.breaks.extend(broken.segments);
        if let Some(pulley) = broken.reset_controller.and_then(|p| st.storage.actuators.get_mut(&p))
            && pulley.core.is_none()
            && pulley.linger == 0
        {
            pulley.set_rest(0.0);
        }
    }
}

/// `RopeBlockBase`
struct RopePart;

impl BlockPart for RopePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::AffectNeighborsAfterRemoval), Some(HookId::CloneItemStack)]
    }

    fn affect_neighbors_after_removal(&self, level: &dyn LevelHost, event: &mut AffectNeighborsAfterRemovalEvent<'_>) {
        let _in = crate::dims::enter(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let now = level.block_state(pos).and_then(|b| level.state_string(b)).unwrap_or_default();
        if !event.moved
            && !is_rope(id_of(&now))
            && let Ok(mut st) = state().lock()
        {
            st.snapped.push(Snap::Rope(pos));
        }
    }

    fn clone_item_stack(&self, host: &dyn Host, _: &mut CloneItemStackEvent<'_>) -> Option<ItemStack> {
        crate::make_stack(host, PULLEY, 1)
    }
}

/// `playerWillDestroy` of the parts of a piston.
struct PistonPart;

impl BlockPart for PistonPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::OnDestroyedByPlayer)]
    }

    fn on_destroyed_by_player(&self, host: &mut dyn ServerHost, event: &mut OnDestroyedByPlayerEvent<'_>) -> Option<bool> {
        let player = host.player(event.player)?;
        let level = player.entity().level(&*host)?;
        let creative = player.is_creative(&*host).unwrap_or(false);
        let text = host.block_state_string(event.state)?;
        contraptions::break_piston(host, level, event.pos, &text, !creative);
        None
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let rope: Arc<dyn BlockPart> = Arc::new(RopePart);
    let piston: Arc<dyn BlockPart> = Arc::new(PistonPart);
    let ropes = [ROPE, MAGNET].map(|id| (id, &rope));
    for (id, part) in ropes.into_iter().chain([PISTON, STICKY, POLE, HEAD].map(|id| (id, &piston))) {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_actuator", Arc::clone(part));
    }
}

fn water_or(wet: bool) -> &'static str {
    if wet { "minecraft:water" } else { "minecraft:air" }
}

/// `BlockState.getFluidState() == Fluids.WATER`
fn is_wet(text: &str) -> bool {
    text.starts_with("minecraft:water[level=0") || text == "minecraft:water" || prop(text, "waterlogged") == Some("true")
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::MOVE_BY_PISTON;
    for pos in writes.breaks {
        let _ = level.destroy_block(host, pos, true, None, false);
    }
    for (pos, wet) in writes.hoist {
        if let Some(state) = host.block_state_id(water_or(wet)) {
            let _ = level.set_block(host, pos, state, flags);
        }
    }
    for (pos, offset) in writes.lower {
        if !block_string(&*host, level, pos).is_some_and(|t| id_of(&t) == PULLEY) {
            continue;
        }
        let edits = pulley::plan_rope_landing(pos, offset, false, |p| {
            let Some(state) = level.block_state(host, p) else { return LandingCell::Unloaded };
            let text = host.block_state_string(state).unwrap_or_default();
            let shape = level.block_shape(&*host, state, p, BlockShapeKind::Collision);
            LandingCell::Present {
                breakable: host.block_states().destroy_speed(state) != Some(-1.0),
                collision_empty: shape.is_none_or(|s| s.is_empty()),
                source_water: is_wet(&text),
            }
        });
        for edit in edits.unwrap_or_default() {
            match edit {
                RopeEdit::Destroy { position, drops } => {
                    let air = level.block_state(host, position).and_then(|b| host.block_states().is_air(b));
                    if air != Some(true) {
                        let _ = level.destroy_block(host, position, drops, None, false);
                    }
                }
                RopeEdit::Place { position, segment } => {
                    let id = if segment.part == pulley::Part::Magnet { MAGNET } else { ROPE };
                    if let Some(state) = host.block_state_id(&format!("{id}[waterlogged={}]", segment.waterlogged)) {
                        let _ = level.set_block(host, position, state, flags);
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// The value box with the movement mode.
    Mode,
    Assemble,
    /// A slime ball on the front of a piston.
    Slime,
}

/// `getMovementModeSlot`
pub fn slot(text: &str, side: Dir) -> Option<Slot> {
    match Kind::of_state(text)? {
        Kind::Piston { facing, .. } => {
            let shaft = crate::world_kinetics::directional_axis(facing, prop(text, "axis_along_first") == Some("true"));
            (side.axis() != shaft).then(|| crate::windmills::slot(facing, side)).flatten()
        }
        Kind::Pulley { .. } => (side == Dir::Up).then(|| Slot {
            centre: [0.5, 15.5 / 16.0, 0.5],
            y_rot: horizontal_angle(side) + 180.0,
            x_rot: 90.0,
        }),
    }
}

pub fn classify(text: &str, pos: Pos, held: Option<&str>, sneaking: bool, face: Dir, hit: [f64; 3]) -> Option<Click> {
    let kind = Kind::of_state(text).filter(|_| !sneaking)?;
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    if held != Some(crate::wrench::WRENCH) && slot(text, face).is_some_and(|s| crate::tunnels::hits(s, local)) {
        return Some(Click::Mode);
    }
    match (held, kind) {
        (None, _) => Some(Click::Assemble),
        (Some("minecraft:slime_ball"), Kind::Piston { facing, sticky: false }) => {
            (face == facing && prop(text, "state") == Some("retracted")).then_some(Click::Slime)
        }
        _ => None,
    }
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: u128, click: Click) {
    match click {
        // The client opens the board and sends what was chosen.
        Click::Mode => {}
        Click::Assemble => {
            if let Ok(mut st) = state().lock()
                && let Some(actuator) = st.storage.actuators.get_mut(&pos)
            {
                actuator.click();
            }
        }
        Click::Slime => {
            // `AllSoundEvents.SLIME_ADDED`
            sound(host, level, pos, "minecraft:block.slime_block.place", 0.5, 1.0);
            crate::consume_held_in_survival(host, player, "minecraft:slime_ball");
            crate::belt_hooks::set_state(host, level, pos, &text.replacen(PISTON, STICKY, 1));
        }
    }
}

/// The actuator whose value box is under the crosshair, its state, and the side it is on.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<(Pos, Slot)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = contraptions::crosshair(host)? else { return None };
    let text = host.block_state_string(state)?;
    let pos = [pos.x, pos.y, pos.z];
    let slot = slot(&text, Dir::from_vector(hit.face)?)?;
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    crate::tunnels::hits(slot, local).then_some((pos, slot))
}

/// `ParticleTypes.ITEM_SLIME` where a slime ball was put on.
pub fn show_slime(host: &mut dyn ClientHost, at: [f64; 3]) {
    let key = state().lock().ok().and_then(|st| st.glue.slime);
    if let Some(key) = key {
        host.add_particle(&ParticleOptions::simple(key), at, [0.0; 3]);
    }
}

/// Where a pole or gantry shaft in hand would go, and the one it goes on.
pub fn aimed_pole(host: &dyn ClientHost, names: &HashMap<ItemKey, String>) -> Option<(Pos, String)> {
    if host.current_screen().is_some() || host.is_key_down("key.keyboard.left.shift") {
        return None;
    }
    let held = host.local_held_stack(Hand::Main)?;
    let name = names.get(&held.item()).map(String::as_str).filter(|n| matches!(*n, POLE | crate::gantries::SHAFT))?;
    let CrosshairTarget::Block { pos, hit, state, .. } = contraptions::crosshair(host)? else { return None };
    let text = host.block_state_string(state)?;
    if id_of(&text) != name {
        return None;
    }
    let at = next_pole(host, host.client_session().client_level()?, &text, [pos.x, pos.y, pos.z], hit.point)?;
    Some((at, text))
}

/// False when there is no room for it.
pub fn place_pole(
    host: &mut dyn ServerHost,
    level: LevelRef,
    text: &str,
    pos: Pos,
    hit: [f64; 3],
    player: u128,
) -> bool {
    let Some(at) = next_pole(&*host, level, text, pos, hit) else { return false };
    let wet = block_string(&*host, level, at).is_some_and(|t| is_wet(&t));
    let Some(facing) = facing_of(text).map(Dir::name) else { return false };
    let shaft = id_of(text) == crate::gantries::SHAFT;
    let pole = if shaft {
        // `GantryShaftBlock.PlacementHelper`
        let powered = prop(text, "powered").unwrap_or("false");
        format!("{}[facing={facing},part=single,powered={powered}]", crate::gantries::SHAFT)
    } else {
        format!("{POLE}[facing={facing},waterlogged={wet}]")
    };
    if !crate::belt_hooks::set_state(host, level, at, &pole) {
        return false;
    }
    crate::consume_held_in_survival(host, player, id_of(text));
    // `SoundType.SCAFFOLDING`, and that of andesite
    let placed = if shaft { "minecraft:block.stone.place" } else { "minecraft:block.scaffolding.place" };
    sound(host, level, at, placed, 1.0, 0.8);
    true
}

/// `PoleHelper.getOffset`: where the next pole goes.
pub fn next_pole(
    host: &dyn Host,
    level: LevelRef,
    text: &str,
    pos: Pos,
    hit: [f64; 3],
) -> Option<Pos> {
    /// `placementAssistRange`
    const RANGE: i32 = 12;
    let (id, axis) = (id_of(text), facing_of(text)?.axis());
    let mut ends: Vec<Dir> = Dir::ALL.into_iter().filter(|d| d.axis() == axis).collect();
    let far = |d: &Dir| -> f64 {
        (0..3).map(|i| (hit[i] - f64::from(pos[i]) - 0.5 - f64::from(d.vector()[i])).powi(2)).sum()
    };
    ends.sort_by(|a, b| far(a).total_cmp(&far(b)));
    ends.into_iter().find_map(|d| {
        let mut at = add(pos, d.vector());
        for _ in 0..RANGE {
            let there = block_string(host, level, at)?;
            if id_of(&there) != id || facing_of(&there).is_none_or(|f| f.axis() != axis) {
                return crate::windmills::is_free(host, level, at).then_some(at);
            }
            at = add(at, d.vector());
        }
        None
    })
}

pub type Actuators = BTreeMap<Pos, Actuator>;

/// What an old save kept: only the poles, and one row of blocks ahead of the head.
pub fn from_old_save(facing: Dir, sticky: bool, length: u32, ahead: Vec<(i32, String)>) -> Vec<Held> {
    let along = |distance: i32| facing.vector().map(|v| v * distance);
    let part = |i: i32| match i {
        0 => piston::Part::Head { sticky, waterlogged: false },
        _ => piston::Part::Pole { waterlogged: false },
    };
    let line = (0..=length as i32).map(|i| (along(-1 - i), part_state(part(i), facing)));
    let ahead = ahead.into_iter().map(|(distance, state)| (along(distance - 1), state));
    line.chain(ahead).map(|(at, state)| Held { at, state, ..Held::default() }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const UP: &str = "create:mechanical_piston[axis_along_first=true,facing=up,state=retracted]";

    #[test]
    fn clicks_as_in_create() {
        let hit = [0.5, 1.0, 0.5];
        let click = |text: &str, held, face, hit| classify(text, [0; 3], held, false, face, hit);
        assert_eq!(click(UP, None, Dir::Up, hit), Some(Click::Assemble));
        assert_eq!(click(UP, Some("minecraft:slime_ball"), Dir::Up, hit), Some(Click::Slime));
        assert_eq!(click(UP, Some("minecraft:slime_ball"), Dir::North, [0.1, 0.1, 0.0]), None);
        let out = UP.replace("retracted", "extended");
        assert_eq!(click(&out, Some("minecraft:slime_ball"), Dir::Up, hit), None);
        // The shaft goes through x, so only the sides along z have a value box.
        assert!(slot(UP, Dir::North).is_some());
        assert!(slot(UP, Dir::East).is_none());
        assert!(slot(UP, Dir::Up).is_none());
        assert_eq!(click("create:rope_pulley[axis=x]", Some("minecraft:stone"), Dir::Up, hit), Some(Click::Mode));
        assert!(slot("create:rope_pulley[axis=x]", Dir::East).is_none());
    }

    #[test]
    fn structures_start_one_block_ahead() {
        let piston = Kind::Piston { facing: Dir::West, sticky: false };
        assert_eq!(piston.place([4, 5, 6], 2.5).at, [0.5, 5.0, 6.0]);
        assert_eq!(Kind::Pulley { axis: Axis::X }.place([4, 5, 6], 2.0).at, [4.0, 2.0, 6.0]);
    }

    #[test]
    fn old_saves_keep_their_line() {
        let blocks = from_old_save(Dir::North, true, 2, vec![(1, "minecraft:stone".into())]);
        let at: Vec<Pos> = blocks.iter().map(|b| b.at).collect();
        assert_eq!(at, [[0, 0, 1], [0, 0, 2], [0, 0, 3], [0, 0, 0]]);
        assert!(blocks[0].state.starts_with("create:mechanical_piston_head[facing=north,type=sticky"));
        assert!(blocks[2].state.starts_with(POLE));
    }

    #[test]
    fn a_stopped_pulley_keeps_its_rope() {
        let mut pulley = Actuator::new(Kind::Pulley { axis: Axis::X });
        pulley.resume(Run { initial: 1, limit: 9, offset: 3.5, waiting: true, sequence_left: Some(0.5), payload: true });
        assert_eq!(pulley.run().unwrap().offset, 3.5);
        assert!(pulley.draws_rope());
        assert_eq!(pulley.offset(0.5), 3.5);
        pulley.set_mode(2);
        assert_eq!(pulley.mode, Mode::NeverPlace);
        assert!(!pulley.run().unwrap().waiting);
    }
}
