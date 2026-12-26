//! Tunnel rules that need no game: block states, connections, item distribution and slots.
//!
//! Ported from Create `BeltTunnelBlock`, `BeltTunnelBlockEntity`, `BrassTunnelBlockEntity`,
//! `BrassTunnelFilterSlot` and `BrassTunnelModeSlot`.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::chutes::ChuteState;
use crate::belts::{BeltAccess, BeltSegment, BeltWorld, Ejected, Output};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::{Slope, Stack, Transported};
use crate::funnels::{self, Flap, FunnelState, Slot, horizontal_angle};

/// `Iterate.horizontalDirections`.
pub const HORIZONTAL: [Dir; 4] = [Dir::South, Dir::West, Dir::North, Dir::East];
/// `brassTunnelTimer`
const TIMER: i32 = 10;

pub fn add(a: Pos, b: Pos) -> Pos {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

pub fn below(pos: Pos) -> Pos {
    add(pos, [0, -1, 0])
}

pub fn above(pos: Pos) -> Pos {
    add(pos, [0, 1, 0])
}

/// `Direction.get(AxisDirection.POSITIVE, axis)`.
fn forward(axis: Axis) -> Dir {
    if axis == Axis::Z { Dir::South } else { Dir::East }
}

/// Whether two items are the same for a filter: components are ignored.
pub trait SameItem {
    fn same_item(&self, other: &Self) -> bool;
}

/// `BeltTunnelBlock.Shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Straight,
    Window,
    Closed,
    TLeft,
    TRight,
    Cross,
}

const SHAPES: [(Shape, &str); 6] = [
    (Shape::Straight, "straight"),
    (Shape::Window, "window"),
    (Shape::Closed, "closed"),
    (Shape::TLeft, "t_left"),
    (Shape::TRight, "t_right"),
    (Shape::Cross, "cross"),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TunnelState {
    pub brass: bool,
    pub axis: Axis,
    pub shape: Shape,
}

impl TunnelState {
    pub fn from_props<'a>(id: &str, prop: impl Fn(&str) -> Option<&'a str>) -> Option<Self> {
        let brass = match id {
            "create:andesite_tunnel" => false,
            "create:brass_tunnel" => true,
            _ => return None,
        };
        let shape = prop("shape")?;
        Some(Self {
            brass,
            axis: if prop("axis")? == "z" { Axis::Z } else { Axis::X },
            shape: SHAPES.iter().find(|(_, name)| *name == shape)?.0,
        })
    }

    pub fn from_state(state: &str) -> Option<Self> {
        let (id, rest) = state.split_once('[')?;
        Self::from_props(id, |key| {
            rest.trim_end_matches(']')
                .split(',')
                .filter_map(|p| p.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        })
    }

    pub fn state_string(self) -> String {
        let shape = SHAPES.iter().find(|(s, _)| *s == self.shape).map_or("straight", |s| s.1);
        format!(
            "create:{}_tunnel[axis={},shape={shape}]",
            if self.brass { "brass" } else { "andesite" },
            self.axis.name()
        )
    }

    fn has_window(self) -> bool {
        matches!(self.shape, Shape::Window | Shape::Closed)
    }

    pub fn is_junction(self) -> bool {
        matches!(self.shape, Shape::Cross | Shape::TLeft | Shape::TRight)
    }

    /// `BeltTunnelBlock.getTunnelState` for a tunnel at `pos`.
    pub fn at(brass: bool, pos: Pos, read: impl Fn(Pos) -> Option<String>) -> Self {
        let belt = below(pos);
        let axis = read(belt)
            .and_then(|s| BeltSegment::from_state(&s))
            .map_or(Axis::X, |b| b.facing.axis());
        let ahead = forward(axis);
        let left = ahead.clockwise(Axis::Y);
        let output = |side: Dir| {
            let at = add(belt, side.vector());
            let chute = |pos: Pos| read(pos).and_then(|s| ChuteState::from_state(&s));
            match chute(at) {
                // `ChuteBlockEntity.canDirectlyInsert`
                Some(c) => c.open() && chute(above(at)).is_none_or(|over| over.facing != Dir::Down),
                None => read(at).is_some_and(|s| valid_output(&s, side)),
            }
        };
        let shape = match (output(left), output(left.opposite())) {
            (true, true) => Shape::Cross,
            (true, false) => Shape::TLeft,
            (false, true) => Shape::TRight,
            _ => {
                // `canHaveWindow`: a tunnel or an extended funnel at both ends, not two funnels.
                let end = |side: Dir| {
                    let state = read(add(pos, side.vector())).unwrap_or_default();
                    let funnel = extended_facing(&state) == Some(side.opposite());
                    (funnel || Self::from_state(&state).is_some(), funnel)
                };
                let (a, b) = (end(ahead), end(ahead.opposite()));
                if a.0 && b.0 && !(a.1 && b.1) {
                    Shape::Window
                } else {
                    Shape::Straight
                }
            }
        };
        Self { brass, axis, shape }
    }

    /// `BeltTunnelBlock.updateShape`: a shape only gives way when windows come or go, so a
    /// closed window stays closed.
    pub fn updated(self, now: Self) -> Self {
        if self.axis == now.axis && self.has_window() == now.has_window() {
            self
        } else {
            now
        }
    }

    /// `BeltTunnelBlock.onWrenched`.
    pub fn wrenched(self) -> Option<Self> {
        let shape = match self.shape {
            Shape::Closed => Shape::Window,
            Shape::Window => Shape::Closed,
            _ => return None,
        };
        Some(Self { shape, ..self })
    }

    /// The open sides of `BeltTunnelBlockEntity.updateTunnelConnections`.
    pub fn sides(self) -> impl Iterator<Item = Dir> {
        HORIZONTAL.into_iter().filter(move |d| {
            if d.axis() == self.axis {
                return true;
            }
            let positive = matches!(d, Dir::South | Dir::East) != (d.axis() == Axis::Z);
            self.is_junction()
                && !(positive && self.shape == Shape::TLeft)
                && !(!positive && self.shape == Shape::TRight)
        })
    }
}

/// `BeltTunnelBlock.hasValidOutput` for the block beside the belt.
fn valid_output(state: &str, side: Dir) -> bool {
    match BeltSegment::from_state(state) {
        Some(belt) => belt.facing.axis() == side.axis(),
        None => takes_items(state),
    }
}

/// `DirectBeltInputBehaviour.canInsertFromSide` of the machines that have it here.
pub fn takes_items(state: &str) -> bool {
    match state.split('[').next().unwrap_or(state) {
        "create:depot" | "create:basin" | "create:millstone" | "create:item_drain" => true,
        "create:mechanical_saw" => state.contains("facing=up"),
        // `FunnelBlockEntity.supportsDirectBeltInput`
        _ => FunnelState::from_state(state)
            .is_some_and(|f| f.belt.is_none() && !f.extracting && f.facing == Dir::Up),
    }
}

fn extended_facing(state: &str) -> Option<Dir> {
    FunnelState::from_state(state)
        .filter(|f| f.belt == Some(funnels::Shape::Extended))
        .map(|f| f.facing)
}

/// `BeltTunnelBlock.isValidPositionForPlacement`, and `canSurvive` when `cased`.
pub fn stands_on(below: Option<&str>, cased: bool) -> bool {
    below.and_then(BeltSegment::from_state).is_some_and(|b| {
        b.slope == Slope::Horizontal && (!cased || b.casing != crate::belts::Casing::None)
    })
}

/// `BrassTunnelFilterSlot`.
pub fn filter_slot(side: Dir) -> Slot {
    let [x, _, z] = side.vector();
    Slot {
        centre: [
            0.5 + x as f32 * 7.5 / 16.0,
            13.0 / 16.0,
            0.5 + z as f32 * 7.5 / 16.0,
        ],
        y_rot: horizontal_angle(side) + 180.0,
        x_rot: 0.0,
    }
}

/// `BrassTunnelModeSlot`.
pub const MODE_SLOT: Slot = Slot {
    centre: [0.5, 15.5 / 16.0, 0.5],
    y_rot: 180.0,
    x_rot: 90.0,
};

/// `ValueBoxTransform.testHit`; `hit` is local to the block.
pub fn hits(slot: Slot, hit: [f64; 3]) -> bool {
    (0..3)
        .map(|i| (hit[i] - f64::from(slot.centre[i])).powi(2))
        .sum::<f64>()
        .sqrt()
        < 0.25
}

/// `BrassTunnelBlockEntity.SelectionMode`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Split,
    ForcedSplit,
    RoundRobin,
    ForcedRoundRobin,
    PreferNearest,
    Randomize,
    Synchronize,
}

impl Mode {
    pub const ALL: [Self; 7] = [
        Self::Split,
        Self::ForcedSplit,
        Self::RoundRobin,
        Self::ForcedRoundRobin,
        Self::PreferNearest,
        Self::Randomize,
        Self::Synchronize,
    ];

    pub fn from_index(i: i32) -> Self {
        Self::ALL[i.clamp(0, 6) as usize]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Split => "Split",
            Self::ForcedSplit => "Forced Split",
            Self::RoundRobin => "Round Robin",
            Self::ForcedRoundRobin => "Forced Round Robin",
            Self::PreferNearest => "Prefer Nearest",
            Self::Randomize => "Randomize",
            Self::Synchronize => "Synchronize Inputs",
        }
    }

    /// Name of the icon files made by `scripts/import_create_assets.py --tunnels`.
    pub fn icon(self) -> &'static str {
        match self {
            Self::Split => "split",
            Self::ForcedSplit => "forced_split",
            Self::RoundRobin => "round_robin",
            Self::ForcedRoundRobin => "forced_round_robin",
            Self::PreferNearest => "prefer_nearest",
            Self::Randomize => "randomize",
            Self::Synchronize => "synchronize",
        }
    }
}

/// `BeltTunnelBlockEntity` and `BrassTunnelBlockEntity`.
#[derive(Debug)]
pub struct Tunnel<T> {
    pub state: TunnelState,
    pub flaps: Vec<(Dir, Flap)>,
    pub filters: Vec<(Dir, T)>,
    pub mode: Mode,
    pub stack: Option<Stack<T>>,
    /// To the left and to the right, as seen along the positive axis.
    pub connected: [bool; 2],
    pub(crate) entered_from: Option<Dir>,
    pub(crate) progress: i32,
    pub(crate) previous_output: usize,
    new_item: bool,
    /// How many items went through on a belt, and how many stacks.
    pub passed: [u64; 2],
    pub(crate) synced: bool,
    /// Filtered, then unfiltered.
    targets: [Vec<(Pos, Dir)>; 2],
    fresh: bool,
}

impl<T: SameItem> Tunnel<T> {
    fn new(state: TunnelState) -> Self {
        Self {
            state,
            flaps: Vec::new(),
            filters: Vec::new(),
            mode: Mode::default(),
            stack: None,
            connected: [false; 2],
            entered_from: None,
            progress: 0,
            previous_output: 0,
            new_item: false,
            passed: [0; 2],
            synced: false,
            targets: [Vec::new(), Vec::new()],
            fresh: true,
        }
    }

    pub fn has_side(&self, side: Dir) -> bool {
        self.state.sides().any(|d| d == side)
    }

    pub fn has_flap(&self, side: Dir) -> bool {
        self.flaps.iter().any(|(d, _)| *d == side)
    }

    pub fn flap(&mut self, side: Dir, inward: bool) {
        if let Some((_, flap)) = self.flaps.iter_mut().find(|(d, _)| *d == side) {
            flap.swing(inward);
        }
    }

    pub fn filter(&self, side: Dir) -> Option<&T> {
        self.filters.iter().find(|(d, _)| *d == side).map(|(_, f)| f)
    }

    pub fn has_distribution(&self) -> bool {
        self.state.brass
            && !self.flaps.is_empty()
            && (self.connected != [false; 2]
                || self.flaps.iter().any(|(d, _)| d.axis() != self.state.axis))
    }

    /// `canInsert`, for what passes the filter.
    pub fn has_room(&self) -> bool {
        !self.has_distribution() || self.stack.is_none()
    }

    pub fn can_take_items(&self) -> bool {
        self.stack.is_none() && !self.synced
    }

    pub fn set_stack(&mut self, stack: Option<Stack<T>>, from: Option<Dir>) {
        self.new_item |= stack.is_some();
        self.stack = stack;
        self.entered_from = from;
        self.progress = -1;
    }
}

#[derive(Debug)]
pub struct Tunnels<T>(BTreeMap<Pos, Tunnel<T>>);

impl<T> Default for Tunnels<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: SameItem + Clone> Tunnels<T> {
    /// Records the block now at `pos`; returns the stack a removed tunnel was holding.
    pub fn set_state(&mut self, pos: Pos, new: Option<TunnelState>) -> Option<Stack<T>> {
        let kept = self.0.get_mut(&pos).filter(|t| new.is_some_and(|n| n.brass == t.state.brass));
        if let (Some(old), Some(new)) = (kept, new) {
            old.state = new;
            return None;
        }
        let held = self.0.remove(&pos).and_then(|t| t.stack);
        if let Some(new) = new {
            self.0.insert(pos, Tunnel::new(new));
        }
        held
    }

    pub fn get(&self, pos: Pos) -> Option<&Tunnel<T>> {
        self.0.get(&pos)
    }

    pub fn get_mut(&mut self, pos: Pos) -> Option<&mut Tunnel<T>> {
        self.0.get_mut(&pos)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Pos, &Tunnel<T>)> + '_ {
        self.0.iter().map(|(p, t)| (*p, t))
    }

    pub fn tick_flaps(&mut self) {
        for (_, flap) in self.0.values_mut().flat_map(|t| &mut t.flaps) {
            flap.tick();
        }
    }

    /// `updateTunnelConnections` for every tunnel. `funnel` is the belt funnel at a position.
    /// Returns the filters of sides that closed.
    pub fn connect(&mut self, funnel: impl Fn(Pos) -> Option<FunnelState>) -> Vec<(Pos, T)> {
        let mut gone = Vec::new();
        let positions: BTreeSet<Pos> = self.0.keys().copied().collect();
        for (pos, tunnel) in &mut self.0 {
            let open: Vec<Dir> = tunnel.state.sides().collect();
            gone.extend(tunnel.filters.extract_if(.., |(d, _)| !open.contains(d)).map(|(_, f)| (*pos, f)));
            let hidden = |d: Dir| {
                let next = add(*pos, d.vector());
                positions.contains(&next)
                    || funnel(next).is_some_and(|f| {
                        f.belt == Some(funnels::Shape::Extended) && f.facing == d.opposite()
                    })
            };
            tunnel.flaps = open
                .into_iter()
                .filter(|d| !hidden(*d))
                .map(|d| {
                    let old = tunnel.flaps.iter().find(|(o, _)| *o == d);
                    (d, old.map_or_else(Flap::default, |(_, f)| *f))
                })
                .collect();
        }
        let mut modes = Vec::new();
        for &pos in &positions {
            let connected = [true, false].map(|left| {
                !self.0[&pos].flaps.is_empty()
                    && self.adjacent(pos, left).is_some_and(|a| !self.0[&a].flaps.is_empty())
            });
            for (i, left) in [true, false].into_iter().enumerate() {
                let tunnel = &self.0[&pos];
                // A tunnel joining others takes over how they distribute.
                if connected[i] && !tunnel.connected[i] && !tunnel.fresh {
                    if let Some(next) = self.adjacent(pos, left) {
                        modes.push((next, tunnel.mode));
                    }
                }
            }
            if let Some(tunnel) = self.0.get_mut(&pos) {
                tunnel.connected = connected;
            }
        }
        for tunnel in self.0.values_mut() {
            tunnel.fresh = false;
        }
        for (pos, mode) in modes {
            self.set_mode(pos, mode);
        }
        gone
    }

    /// `getAdjacent`: the next brass tunnel along the row, connected or not.
    fn adjacent(&self, pos: Pos, left: bool) -> Option<Pos> {
        let state = self.0.get(&pos)?.state;
        let right = forward(state.axis).clockwise(Axis::Y);
        let side = if left { right.opposite() } else { right };
        let next = add(pos, side.vector());
        self.0
            .get(&next)
            .is_some_and(|t| state.brass && t.state.brass && t.state.axis == state.axis)
            .then_some(next)
    }

    /// The tunnel itself, then the ones to its left, then the ones to its right.
    fn row(&self, pos: Pos) -> Vec<Pos> {
        let mut out = vec![pos];
        for left in [true, false] {
            let mut at = pos;
            while let Some(next) = self.adjacent(at, left) {
                out.push(next);
                at = next;
            }
        }
        out
    }

    /// Sets how the whole connected row distributes.
    pub fn set_mode(&mut self, pos: Pos, mode: Mode) {
        let mut open = vec![pos];
        let mut done = HashSet::new();
        while let Some(at) = open.pop() {
            if !done.insert(at) {
                continue;
            }
            for (i, left) in [true, false].into_iter().enumerate() {
                if self.0.get(&at).is_some_and(|t| t.connected[i]) {
                    open.extend(self.adjacent(at, left));
                }
            }
            if let Some(tunnel) = self.0.get_mut(&at) {
                tunnel.mode = mode;
            }
        }
    }

    /// `grabAllStacksOfGroup` without taking.
    pub fn held_by_row(&self, pos: Pos) -> Vec<&Stack<T>> {
        if !self.0.get(&pos).is_some_and(|t| t.state.brass) {
            return Vec::new();
        }
        self.row(pos).into_iter().filter_map(|p| self.0[&p].stack.as_ref()).collect()
    }

    pub fn take_from_row(&mut self, pos: Pos) -> Vec<Stack<T>> {
        let held: Vec<Stack<T>> = self.held_by_row(pos).into_iter().cloned().collect();
        if !held.is_empty() {
            for at in self.row(pos) {
                if let Some(tunnel) = self.0.get_mut(&at).filter(|t| t.stack.is_some()) {
                    tunnel.set_stack(None, None);
                }
            }
        }
        held
    }
}

/// `BrassTunnelBlockEntity.tick` for every tunnel; returns the items thrown off belt ends.
pub fn tick<T: Clone + PartialEq + SameItem>(
    belts: &mut BeltWorld<T>,
    access: &mut impl BeltAccess<T>,
) -> Vec<Ejected<T>> {
    let mut ejected = Vec::new();
    let positions: Vec<Pos> = match access.tunnels() {
        Some(tunnels) => tunnels.iter().filter(|(_, t)| t.state.brass).map(|(p, _)| p).collect(),
        None => return ejected,
    };
    for pos in positions {
        tick_one(belts, access, pos, &mut ejected);
    }
    ejected
}

fn tunnel_at<T: SameItem + Clone>(access: &mut impl BeltAccess<T>, pos: Pos) -> Option<&mut Tunnel<T>> {
    access.tunnels()?.get_mut(pos)
}

/// `SidedFilteringBehaviour.test`.
pub fn passes<T: SameItem + Clone>(access: &mut impl BeltAccess<T>, pos: Pos, side: Dir, item: &T) -> bool {
    let filter = access.tunnels().and_then(|t| t.get(pos)?.filter(side).cloned());
    filter.is_none_or(|f| access.lets(&f, item))
}

fn tick_one<T: Clone + PartialEq + SameItem>(
    belts: &mut BeltWorld<T>,
    access: &mut impl BeltAccess<T>,
    pos: Pos,
    ejected: &mut Vec<Ejected<T>>,
) -> Option<()> {
    let moving = belts.speed(below(pos)).is_some_and(|s| s != 0.0);
    let tunnel = tunnel_at(access, pos)?;
    if tunnel.progress > 0 {
        tunnel.progress -= 1;
    }
    if !moving || tunnel.stack.is_none() && !tunnel.synced {
        return None;
    }
    if tunnel.progress == -1 {
        tunnel.targets = [Vec::new(), Vec::new()];
        let (mode, synced) = (tunnel.mode, tunnel.synced);
        let row = access.tunnels()?.row(pos);
        let mut outputs = Vec::new();
        for &at in &row {
            add_outputs(belts, access, at, at == pos, &mut outputs);
        }
        if mode == Mode::Synchronize {
            let tunnels = access.tunnels()?;
            let full = row.iter().filter(|p| tunnels.get(**p).is_some_and(|t| t.stack.is_some())).count();
            if full == 0 || full == row.len() {
                for at in &row {
                    if let Some(t) = tunnels.get_mut(*at) {
                        t.synced = full > 0;
                    }
                }
            }
            if !synced {
                return None;
            }
        }
        let stack = tunnel_at(access, pos)?.stack.clone()?;
        let mut targets = [Vec::new(), Vec::new()];
        for (at, side) in outputs {
            if insert(belts, access, at, side, &stack, true, ejected).is_some() {
                let filtered = tunnel_at(access, at)?.filter(side).is_some();
                targets[usize::from(!filtered)].push((at, side));
            }
        }
        let none = targets.iter().all(Vec::is_empty);
        let tunnel = tunnel_at(access, pos)?;
        tunnel.targets = targets;
        if none {
            return None;
        }
        if !tunnel.new_item {
            if mode != Mode::Synchronize || tunnel.synced {
                tunnel.progress = TIMER;
            }
            return None;
        }
        tunnel.new_item = false;
        tunnel.progress = 2;
    }
    if tunnel_at(access, pos)?.progress != 0 {
        return None;
    }
    for list in tunnel_at(access, pos)?.targets.clone() {
        let tunnel = tunnel_at(access, pos)?;
        let Some(stack) = tunnel.stack.clone() else {
            break;
        };
        let from = tunnel.entered_from;
        let (mode, previous) = (tunnel.mode, tunnel.previous_output);
        tunnel.progress = -1;
        let list: Vec<(Pos, Dir)> = list
            .into_iter()
            .filter(|(at, side)| *at != pos || Some(*side) != from)
            .filter(|(at, _)| tunnel_at(access, *at).is_some_and(|t| t.state.brass))
            .collect();
        if list.is_empty() {
            continue;
        }
        let start = match mode {
            Mode::Randomize => access.random(list.len() as u32) as usize,
            Mode::PreferNearest | Mode::Synchronize => 0,
            _ => previous % list.len(),
        };
        let left = distribute(mode, stack.count, list.len(), start, |target, count, simulate| {
            let (at, side) = list[target];
            let part = Stack {
                count,
                ..stack.clone()
            };
            insert(belts, access, at, side, &part, simulate, ejected)
        });
        let Some(left) = left else { continue };
        let tunnel = tunnel_at(access, pos)?;
        tunnel.previous_output = (previous + 1) % list.len();
        tunnel.stack = (left > 0).then_some(Stack {
            count: left,
            ..stack
        });
        if left == 0 {
            tunnel.entered_from = None;
        }
    }
    Some(())
}

/// `addValidOutputsOf`.
fn add_outputs<T: Clone + PartialEq + SameItem>(
    belts: &BeltWorld<T>,
    access: &mut impl BeltAccess<T>,
    pos: Pos,
    sides_first: bool,
    out: &mut Vec<(Pos, Dir)>,
) {
    let Some(state) = tunnel_at(access, pos).map(|t| t.state) else {
        return;
    };
    let belt = below(pos);
    let (Some(movement), Some(speed)) = (belts.movement(belt), belts.speed(belt)) else {
        return;
    };
    for side_pass in [true, false] {
        if !sides_first && side_pass {
            continue;
        }
        for side in HORIZONTAL {
            if side == movement && speed == 0.0
                || sides_first && side_pass == (side.axis() == movement.axis())
                || side == movement.opposite()
                || !state.sides().any(|d| d == side)
            {
                continue;
            }
            let next = add(belt, side.vector());
            let pulled = access
                .belt_funnel(above(next))
                .is_some_and(|f| f.belt == Some(funnels::Shape::Pulling) && f.facing == side);
            let open = !pulled
                && match belts.output(access, next, side) {
                    Output::Missing => side == movement && !access.solid_side(next, side.opposite()),
                    Output::Refuses => false,
                    Output::Takes => true,
                };
            if open {
                out.push((pos, side));
            }
        }
    }
}

/// `insertIntoTunnel`: how many items are left, or `None` when they can't go there at all.
fn insert<T: Clone + PartialEq + SameItem>(
    belts: &mut BeltWorld<T>,
    access: &mut impl BeltAccess<T>,
    pos: Pos,
    side: Dir,
    stack: &Stack<T>,
    simulate: bool,
    ejected: &mut Vec<Ejected<T>>,
) -> Option<u32> {
    if stack.count == 0 {
        return Some(0);
    }
    // Outputs are always open sides, so the filter is the tunnel's own.
    if !passes(access, pos, side, &stack.payload) {
        return None;
    }
    let belt = below(pos);
    let movement = belts.movement(belt)?;
    let next = add(belt, side.vector());
    match belts.output(access, next, side) {
        Output::Refuses => None,
        Output::Takes => {
            let angle = access.random(360) as i32;
            let item = Transported::new(stack.clone(), angle);
            let left = belts.insert_at(access, next, &item, side, simulate).count;
            if left == 0 && !simulate {
                tunnel_at(access, pos)?.flap(side, false);
            }
            Some(left)
        }
        Output::Missing if side == movement && !access.solid_side(next, side.opposite()) => {
            if !simulate {
                tunnel_at(access, pos)?.flap(side, true);
                ejected.push(belts.throw_off(belt, side, stack.clone())?);
            }
            Some(0)
        }
        Output::Missing => None,
    }
}

/// `BrassTunnelBlockEntity.distribute`: how many of `total` items stay, or `None` when a forced
/// mode found an output that can't take its share. `insert(target, count, simulate)` is
/// `insertIntoTunnel`.
fn distribute(
    mode: Mode,
    total: u32,
    targets: usize,
    start: usize,
    mut insert: impl FnMut(usize, u32, bool) -> Option<u32>,
) -> Option<u32> {
    let force = matches!(mode, Mode::ForcedRoundRobin | Mode::ForcedSplit);
    let split = matches!(mode, Mode::ForcedSplit | Mode::Split);
    let robin = matches!(mode, Mode::ForcedRoundRobin | Mode::RoundRobin);
    let mut distributed: HashMap<usize, u32> = HashMap::new();
    let mut full: HashSet<usize> = HashSet::new();
    let mut left = total;
    for again in [true, false] {
        let mut cycle = left;
        let mut remaining = targets as u32;
        let mut leftovers = 0;
        for simulate in [true, false] {
            if remaining == 0 {
                break;
            }
            leftovers = 0;
            let mut index = start;
            let size = left;
            let share = size / remaining;
            let mut extra = i64::from(size % remaining);
            cycle = left;
            if !(force || split) && simulate {
                continue;
            }
            for _ in 0..targets {
                let target = index;
                index = (index + 1) % targets;
                if full.contains(&target) {
                    if split && simulate {
                        remaining -= 1;
                    }
                    continue;
                }
                let count = if split { share + u32::from(extra > 0) } else { size };
                // Offer what it already got as well, to see whether it is full after that.
                let before = distributed.get(&target).copied();
                let offered = count + before.unwrap_or(0);
                let rest = insert(target, offered, true);
                let refused = if before.is_some() { count + 1 } else { count };
                let Some(rest) = rest.filter(|r| *r != refused) else {
                    if force {
                        return None;
                    }
                    if split && simulate {
                        remaining -= 1;
                    }
                    if !simulate {
                        full.insert(target);
                    }
                    if robin {
                        break;
                    }
                    continue;
                };
                if !simulate {
                    if rest > 0 {
                        full.insert(target);
                    }
                    distributed.insert(target, offered.saturating_sub(rest));
                }
                leftovers += rest;
                cycle = cycle.saturating_sub(count);
                if cycle == 0 {
                    break;
                }
                extra -= 1;
                if !split {
                    break;
                }
            }
        }
        left = cycle + leftovers;
        if leftovers == 0 && again || !split {
            break;
        }
    }
    let mut order: Vec<(usize, u32)> = distributed.into_iter().collect();
    order.sort_unstable();
    for (target, count) in order {
        left += insert(target, count, false).unwrap_or(count);
    }
    Some(left)
}

#[cfg(test)]
#[path = "tunnels_tests.rs"]
mod tests;
