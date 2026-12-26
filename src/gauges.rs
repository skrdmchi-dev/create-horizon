//! `FactoryPanelBehaviour`, `FactoryPanelConnection` and `RequestPromiseQueue` from Create 6.0.10:
//! Factory Gauges without the game. Up to four of them share a block.
use std::collections::{BTreeMap, BTreeSet};

use crate::Dir;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::transport::Stack;
use crate::funnels::horizontal_angle;
use crate::stock_hooks::{Face, Layout};

/// `factoryGaugeTimer`
pub const REQUEST_TICKS: i32 = 100;
/// `lazyTickRate`
pub const LAZY_TICKS: i32 = 40;
pub const MAX_INPUTS: usize = 9;

type Vec3 = [f64; 3];

/// `PanelSlot`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Slot {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

impl Slot {
    pub const ALL: [Self; 4] = [Self::TopLeft, Self::TopRight, Self::BottomLeft, Self::BottomRight];

    /// `xOffset` and `yOffset`
    pub fn offset(self) -> [i32; 2] {
        match self {
            Self::TopLeft => [1, 1],
            Self::TopRight => [0, 1],
            Self::BottomLeft => [1, 0],
            Self::BottomRight => [0, 0],
        }
    }

    pub fn name(self) -> &'static str {
        ["top_left", "top_right", "bottom_left", "bottom_right"][self as usize]
    }
}

/// `FactoryPanelPosition`
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct At {
    pub pos: Pos,
    pub slot: Slot,
}

// ---------------------------------------------------------------------------------------------
// Where things are
// ---------------------------------------------------------------------------------------------

/// `getXRot` and `getYRot`, in degrees.
pub fn angles(layout: Layout) -> [f32; 2] {
    let x = match layout.face {
        Face::Ceiling => 90.0,
        Face::Floor => -90.0,
        Face::Wall => 0.0,
    };
    [x, if layout.face == Face::Ceiling { 180.0 } else { 0.0 } + horizontal_angle(layout.facing)]
}

/// `VecHelper.rotate`
fn rotate([x, y, z]: Vec3, degrees: f32, axis: Axis) -> Vec3 {
    let (sin, cos) = f64::from(degrees).to_radians().sin_cos();
    match axis {
        Axis::X => [x, y * cos - z * sin, z * cos + y * sin],
        Axis::Y => [x * cos + z * sin, y, z * cos - x * sin],
        Axis::Z => [x * cos - y * sin, y * cos + x * sin, z],
    }
}

/// From how a panel is modelled, lying on the floor, to how the block hangs.
fn turned(layout: Layout, v: Vec3) -> Vec3 {
    let [x, y] = angles(layout);
    rotate(rotate(rotate(v, 180.0, Axis::Y), x + 90.0, Axis::X), y, Axis::Y)
}

fn turned_centered(layout: Layout, v: Vec3) -> Vec3 {
    turned(layout, v.map(|c| c - 0.5)).map(|c| c + 0.5)
}

fn slot_point(layout: Layout, slot: Slot, height: f64) -> Vec3 {
    let [x, y] = slot.offset().map(|o| 0.25 + f64::from(o) * 0.5);
    turned_centered(layout, [x, height, y])
}

/// `getCenterOfSlot`
pub fn center(layout: Layout, slot: Slot) -> Vec3 {
    slot_point(layout, slot, 1.5 / 16.0)
}

/// `getTargetedSlot`: the last of the nearest ones.
pub fn targeted(layout: Layout, local: Vec3) -> Slot {
    let away = |slot: Slot| -> f64 {
        let at = slot_point(layout, slot, 0.0);
        (0..3).map(|i| (at[i] - local[i]).powi(2)).sum()
    };
    let mut best = (f64::MAX, Slot::BottomLeft);
    for slot in Slot::ALL {
        let distance = away(slot);
        if distance <= best.0 {
            best = (distance, slot);
        }
    }
    best.1
}

/// How far a panel reaches from its middle along each axis.
fn spread(layout: Layout) -> Vec3 {
    let flat = layout.connected().axis() as usize;
    std::array::from_fn(|i| if i == flat { 0.0 } else { 3.0 / 16.0 })
}

/// `FactoryPanelBlockEntity.getShape`, of one panel.
pub fn outline(layout: Layout, slot: Slot) -> [f64; 6] {
    let (mid, spread) = (slot_point(layout, slot, 1.0 / 16.0), spread(layout).map(|s| s + 1.0 / 16.0));
    std::array::from_fn(|i| if i < 3 { mid[i] - spread[i] } else { mid[i - 3] + spread[i - 3] })
}

/// `FactoryPanelConnectionHandler.getBB`, in the world.
pub fn frame(layout: Layout, at: At) -> [f64; 6] {
    let (mid, spread) = (center(layout, at.slot), spread(layout));
    std::array::from_fn(|i| {
        let a = i % 3;
        f64::from(at.pos[a]) + mid[a] + if i < 3 { -spread[a] } else { spread[a] }
    })
}

// ---------------------------------------------------------------------------------------------
// Connections
// ---------------------------------------------------------------------------------------------

/// `FactoryPanelConnection`, without where it comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Connection {
    pub amount: u32,
    /// `arrowBendMode`: -1 looks for one that suits.
    pub bend: i32,
    /// Whether the last request found what it wanted here.
    pub success: bool,
}

impl Connection {
    pub fn new(amount: u32, bend: i32) -> Self {
        Self { amount, bend, success: true }
    }
}

/// `calculatePathDiff`: from one panel to another, on the surface they are on.
pub fn path_diff(layout: Layout, from: At, to: At) -> [f64; 2] {
    let [x, y] = angles(layout);
    let diff = std::array::from_fn(|i| f64::from(to.pos[i] - from.pos[i]));
    let diff = rotate(rotate(rotate(diff, -y, Axis::Y), -x - 90.0, Axis::X), -180.0, Axis::Y);
    let [a, b] = [from.slot.offset(), to.slot.offset()];
    [diff[0] + f64::from(b[0] - a[0]) * 0.5, diff[2] + f64::from(b[1] - a[1]) * 0.5]
}

fn step(d: Dir) -> [i32; 2] {
    let v = d.vector();
    [v[0], v[2]]
}

/// `getPath`: half a block at a time, from the panel `to` back to its source `from`. `free` tells
/// whether nothing is at a point in the world.
pub fn path(layout: Layout, from: At, to: At, bend: i32, free: impl Fn(Vec3) -> bool) -> Vec<Dir> {
    let diff = path_diff(layout, from, to);
    let start = center(layout, to.slot);
    let mut path = Vec::new();
    for mode in 0..=4 {
        path.clear();
        if bend != -1 && mode != bend {
            continue;
        }
        let desperate = mode == 4;
        let mut last = diff.map(|d| (d * 2.0 + 0.1).floor() as i32);
        let mut first = [0; 2];
        if mode > 1 {
            let flip = [(diff[0] > 0.0) ^ (mode % 2 == 1), (diff[1] > 0.0) ^ (mode % 2 == 0)];
            let floor = last.map(|v| v.div_euclid(2));
            let ceil = last.map(|v| -(-v).div_euclid(2));
            first = std::array::from_fn(|i| if flip[i] { floor[i] } else { ceil[i] });
            last = std::array::from_fn(|i| if flip[i] { ceil[i] } else { floor[i] });
        }
        let mut before: Option<Dir> = None;
        let mut current: Option<Dir> = None;
        for mut left in [first, last] {
            let z_first = if desperate { left[1].abs() > left[0].abs() } else { mode % 2 == 1 };
            let order = if z_first {
                [Dir::South, Dir::North, Dir::West, Dir::East]
            } else {
                [Dir::West, Dir::East, Dir::South, Dir::North]
            };
            let after = |left: [i32; 2], d: Dir| (left[0] + step(d)[0]).abs() + (left[1] + step(d)[1]).abs();
            for _ in 0..100 {
                if left == [0; 2] {
                    break;
                }
                for d in order {
                    if before.is_some_and(|b| d == b.opposite()) {
                        continue;
                    }
                    if current.is_none_or(|c| after(left, d) < after(left, c)) {
                        current = Some(d);
                    }
                }
                let Some(d) = current else { break };
                before = Some(d);
                left = [left[0] + step(d)[0], left[1] + step(d)[1]];
                path.push(d);
            }
        }
        if bend == -1 && !desperate {
            let mut travelled = [0; 2];
            let clear = path.iter().take(path.len().saturating_sub(1)).all(|d| {
                travelled = [travelled[0] + step(*d)[0], travelled[1] + step(*d)[1]];
                let off = turned(layout, [f64::from(travelled[0]) * 0.5, 0.0, f64::from(travelled[1]) * 0.5]);
                free(std::array::from_fn(|i| f64::from(to.pos[i]) + start[i] + off[i]))
            });
            if !clear {
                continue;
            }
        }
        break;
    }
    path
}

/// The panel slot of a link's block that makes for the shortest way.
pub fn nearest_slot(layout: Layout, link: Pos, to: At) -> Slot {
    let mut best = (f64::INFINITY, Slot::TopLeft);
    for slot in Slot::ALL {
        let [x, z] = path_diff(layout, At { pos: link, slot }, to);
        if best.0 >= x * x + z * z {
            best = (x * x + z * z, slot);
        }
    }
    best.1
}

// ---------------------------------------------------------------------------------------------
// Promises
// ---------------------------------------------------------------------------------------------

/// `RequestPromiseQueue`: what is on its way, and for how many ticks.
#[derive(Clone, Debug, PartialEq)]
pub struct Promises<T>(pub Vec<(Stack<T>, i32)>);

impl<T> Default for Promises<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: PartialEq> Promises<T> {
    pub fn add(&mut self, stack: Stack<T>) {
        self.0.push((stack, 0));
    }

    pub fn tick(&mut self) {
        self.0.iter_mut().for_each(|p| p.1 += 1);
    }

    /// `getTotalPromisedAndRemoveExpired`
    pub fn total(&mut self, item: &T, expiry: Option<i32>) -> u32 {
        self.0.retain(|(s, age)| s.payload != *item || expiry.is_none_or(|e| *age < e));
        self.0.iter().filter(|(s, _)| s.payload == *item).map(|(s, _)| s.count).sum()
    }

    pub fn force_clear(&mut self, item: &T) {
        self.0.retain(|(s, _)| s.payload != *item);
    }

    /// `itemEnteredSystem`
    pub fn arrived(&mut self, item: &T, mut amount: u32) {
        for (stack, _) in self.0.iter_mut().filter(|(s, _)| s.payload == *item) {
            let taken = amount.min(stack.count);
            stack.count -= taken;
            amount -= taken;
        }
        self.0.retain(|(s, _)| s.count > 0);
    }
}

// ---------------------------------------------------------------------------------------------
// Gauges
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug)]
pub struct Gauge<T> {
    pub filter: Option<T>,
    pub count: u32,
    /// Whether `count` is items; stacks otherwise.
    pub up_to: bool,
    pub network: u128,
    pub inputs: BTreeMap<At, Connection>,
    /// `targetedByLinks`: Redstone Links, and which side of theirs the way starts from.
    pub links: BTreeMap<Pos, (Slot, Connection)>,
    pub targeting: BTreeSet<At>,
    /// `activeCraftingArrangement`
    pub arrangement: Vec<Option<T>>,
    pub address: String,
    pub output: u32,
    /// `promiseClearingInterval`: -1 never, 0 half a minute, else minutes.
    pub expiry: i32,
    pub force_clear: bool,
    pub satisfied: bool,
    pub promised_satisfied: bool,
    pub waiting: bool,
    pub powered: bool,
    pub in_storage: u32,
    pub promised: u32,
    pub timer: i32,
    /// `restockerPromises`
    pub promises: Promises<T>,
    /// `bulb`, a tick ago and now.
    pub bulb: [f32; 2],
}

/// What a gauge looks like to `getCountLabelForValueBox`, in pieces of one colour.
pub type Label = Vec<(String, u32)>;

impl<T: Clone + PartialEq> Gauge<T> {
    pub fn new(network: u128) -> Self {
        Self {
            filter: None,
            count: 0,
            up_to: true,
            network,
            inputs: BTreeMap::new(),
            links: BTreeMap::new(),
            targeting: BTreeSet::new(),
            arrangement: Vec::new(),
            address: String::new(),
            output: 1,
            expiry: -1,
            force_clear: false,
            satisfied: false,
            promised_satisfied: false,
            waiting: false,
            powered: false,
            in_storage: 0,
            promised: 0,
            timer: 0,
            promises: Promises::default(),
            bulb: [0.0; 2],
        }
    }

    /// `getPromiseExpiryTimeInTicks`
    pub fn expiry_ticks(&self) -> Option<i32> {
        match self.expiry {
            -1 => None,
            0 => Some(20 * 30),
            minutes => Some(minutes * 20 * 60),
        }
    }

    /// `resetTimerSlightly`
    pub fn hurry(&mut self) {
        self.timer = REQUEST_TICKS / 2;
    }

    /// The amount to keep, in items. `stack` is how many of it stack.
    pub fn demand(&self, stack: u32) -> u32 {
        self.count.saturating_mul(if self.up_to { 1 } else { stack })
    }

    /// `tickStorageMonitor`: whether it just got enough, and whether links have to be told.
    pub fn monitor(&mut self, in_storage: u32, promised: u32, waiting: bool, stack: u32) -> (bool, bool) {
        let demand = self.demand(stack);
        let empty = self.filter.is_none();
        let satisfied = empty || in_storage >= demand;
        let confirm = !self.satisfied && satisfied && demand > 0;
        let notify = self.satisfied != satisfied;
        self.in_storage = in_storage;
        self.promised = promised;
        self.satisfied = satisfied;
        self.promised_satisfied = empty || in_storage.saturating_add(promised) >= demand;
        self.waiting = waiting;
        (confirm, notify)
    }

    /// `tickRequests`, up to where it asks for something.
    pub fn due(&mut self, restocker: bool) -> bool {
        if self.inputs.is_empty() && !restocker {
            return false;
        }
        if restocker {
            self.promises.tick();
        }
        if self.satisfied || self.promised_satisfied || self.waiting || self.powered {
            return false;
        }
        if self.timer > 0 {
            self.timer = self.timer.min(REQUEST_TICKS) - 1;
            return false;
        }
        self.timer = REQUEST_TICKS;
        !self.address.trim().is_empty()
    }

    /// `tryRestock`: how much to ask for.
    pub fn restock_amount(&self, stack: u32, available: u32) -> u32 {
        let missing = self.demand(stack).saturating_sub(self.promised.saturating_add(self.in_storage));
        missing.min(stack * 9).min(available)
    }

    /// The client's part of `tick`.
    pub fn tick_bulb(&mut self) {
        let to = if self.powered || self.satisfied { 1.0 } else { 0.0 };
        let now = self.bulb[1];
        let next = now + (to - now) * 0.175;
        self.bulb = [now, if (to - next).abs() < 1.0 / 4096.0 { to } else { next }];
    }

    pub fn missing_address(&self, restocker: bool) -> bool {
        (!self.inputs.is_empty() || restocker) && self.count != 0 && self.address.trim().is_empty()
    }

    /// `getIngredientStatusColor`
    pub fn color(&self, restocker: bool) -> u32 {
        if self.count == 0 || self.missing_address(restocker) || self.powered {
            0x888898
        } else if self.waiting {
            0x5B3B3B
        } else if self.satisfied {
            0x9EFF7F
        } else if self.promised_satisfied {
            0x22AFAF
        } else {
            0x3D6EBD
        }
    }

    /// `getCountLabelForValueBox`
    pub fn label(&self, stack: u32) -> Label {
        if self.filter.is_none() {
            return Vec::new();
        }
        if self.waiting {
            return vec![("?".into(), 0xFFFFFF)];
        }
        let inf = self.in_storage >= crate::stock::INF;
        let stacks = if self.up_to { "" } else { "\u{25A4}" };
        let stored = self.in_storage / if self.up_to { 1 } else { stack.max(1) };
        let stored = if inf { "\u{221E}".into() } else { format!("{stored}{stacks}") };
        if self.count == 0 {
            return vec![(stored, 0xF1EFE8)];
        }
        let color = match (self.satisfied, self.promised_satisfied) {
            (true, _) => 0xD7FFA8,
            (_, true) => 0xFFCD75,
            _ => 0xFFBFA8,
        };
        let promised = if self.promised == 0 { "" } else { "\u{23F6}" };
        vec![
            (format!("{stored}{promised}"), color),
            ("/".into(), 0xFFFFFF),
            (format!("{}{stacks}", self.count), 0xF1EFE8),
        ]
    }

    /// `FactoryPanelConfigurationPacket` with `reset`; its connections are taken by the caller.
    pub fn reset(&mut self) {
        self.address.clear();
        self.output = 1;
        self.expiry = -1;
        self.arrangement.clear();
        self.force_clear = true;
        self.filter = None;
        self.count = 0;
    }
}

/// The colour of a connection and how high it lies (in 1/512 of a block): `renderPath`.
pub fn ingredient_look(color: u32, gauge: (bool, bool, bool, bool), success: bool, glow: f32) -> (u32, f32) {
    let (satisfied, promised, powered, waiting) = gauge;
    let mut height = 1.0 + if promised { 1.0 } else if satisfied { 0.0 } else { 2.0 };
    if powered || waiting || glow <= 0.0 || satisfied {
        return (color, height);
    }
    let p = 1.0 - (1.0 - glow) * (1.0 - glow);
    if !promised {
        height += if success { 1.0 } else { 2.0 } * p;
    }
    (mix(color, if success { 0xEAF2EC } else { 0xE5654B }, p), height)
}

/// `Color.mixColors`
fn mix(a: u32, b: u32, share: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |all, shift| {
        let [a, b] = [a, b].map(|c| (c >> shift & 0xFF) as f32);
        all | ((a + (b - a) * share) as u32) << shift
    })
}

/// A block with up to four gauges.
#[derive(Clone, Debug)]
pub struct Block<T> {
    pub layout: Layout,
    pub panels: [Option<Gauge<T>>; 4],
    /// Whether it is on a Packager.
    pub restocker: bool,
    pub lazy: i32,
}

impl<T> Block<T> {
    pub fn new(layout: Layout) -> Self {
        Self { layout, panels: Default::default(), restocker: false, lazy: 0 }
    }

    pub fn active(&self) -> impl Iterator<Item = (Slot, &Gauge<T>)> {
        Slot::ALL.into_iter().filter_map(|s| Some((s, self.panels[s as usize].as_ref()?)))
    }

    /// The block it hangs on.
    pub fn support(&self, pos: Pos) -> Pos {
        crate::tunnels::add(pos, self.layout.connected().opposite().vector())
    }
}

/// Why two gauges can't be connected: the end of its translation key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Issue {
    Aborted,
    AlreadyConnected,
    TooManyInputs,
    Orientation,
    Surface,
    TooFar,
    RestockMode,
    NoItem,
}

impl Issue {
    pub fn key(self) -> (&'static str, &'static str) {
        match self {
            Self::Aborted => ("connection_aborted", "Input connection aborted"),
            Self::AlreadyConnected => ("already_connected", "Gauges are already connected"),
            Self::TooManyInputs => ("cannot_add_more_inputs", "Cannot add more inputs to this gauge"),
            Self::Orientation => ("same_orientation", "Blocks must have the same orientation"),
            Self::Surface => ("same_surface", "Blocks must be on the same surface"),
            Self::TooFar => ("too_far_apart", "Blocks are too far away from each other"),
            Self::RestockMode => ("input_in_restock_mode", "Input gauge cannot be in restock mode"),
            Self::NoItem => ("no_item", "Input gauge must have an item first"),
        }
    }
}

/// `closerThan`
pub fn closer(a: Pos, b: Pos, distance: i64) -> bool {
    (0..3).map(|i| i64::from(a[i] - b[i]).pow(2)).sum::<i64>() < distance * distance
}

/// Whether `other` lies on the same surface, near enough: the end of both `checkForIssues`.
fn reach(layout: Layout, from: Pos, other: Pos) -> Option<Issue> {
    let axis = layout.connected().axis() as usize;
    if from[axis] != other[axis] {
        return Some(Issue::Surface);
    }
    (!closer(from, other, 16)).then_some(Issue::TooFar)
}

#[derive(Clone, Debug)]
pub struct Gauges<T>(pub BTreeMap<Pos, Block<T>>);

impl<T> Default for Gauges<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Clone + PartialEq> Gauges<T> {
    pub fn get(&self, at: At) -> Option<&Gauge<T>> {
        self.0.get(&at.pos)?.panels[at.slot as usize].as_ref()
    }

    pub fn get_mut(&mut self, at: At) -> Option<&mut Gauge<T>> {
        self.0.get_mut(&at.pos)?.panels[at.slot as usize].as_mut()
    }

    /// Why the gauge at `from` can't use the one at `to` as an input: `checkForIssues`.
    pub fn issue(&self, from: At, to: At) -> Option<Issue> {
        let (Some(gauge), Some(input)) = (self.get(from), self.get(to)) else { return Some(Issue::Aborted) };
        let (a, b) = (&self.0[&from.pos], &self.0[&to.pos]);
        if gauge.inputs.contains_key(&to) {
            return Some(Issue::AlreadyConnected);
        }
        if gauge.inputs.len() >= MAX_INPUTS {
            return Some(Issue::TooManyInputs);
        }
        if a.layout != b.layout {
            return Some(Issue::Orientation);
        }
        if let Some(issue) = reach(a.layout, from.pos, to.pos) {
            return Some(issue);
        }
        if b.restocker {
            return Some(Issue::RestockMode);
        }
        (gauge.filter.is_none() || input.filter.is_none()).then_some(Issue::NoItem)
    }

    /// The same for a link that points `facing`.
    pub fn link_issue(&self, from: At, link: Pos, facing: Dir) -> Option<Issue> {
        let Some(block) = self.0.get(&from.pos).filter(|_| self.get(from).is_some()) else {
            return Some(Issue::Aborted);
        };
        if block.layout.connected() != facing {
            return Some(Issue::Orientation);
        }
        reach(block.layout, from.pos, link)
    }

    /// `addConnection` to another gauge.
    pub fn connect(&mut self, to: At, input: At) -> bool {
        let restocker = self.0.get(&to.pos).is_none_or(|b| b.restocker);
        if restocker || self.get(input).is_none() || self.get(to).is_none_or(|g| g.inputs.len() >= MAX_INPUTS) {
            return false;
        }
        if let Some(gauge) = self.get_mut(to) {
            gauge.inputs.insert(input, Connection::new(1, -1));
        }
        if let Some(gauge) = self.get_mut(input) {
            gauge.targeting.insert(to);
        }
        true
    }

    pub fn disconnect(&mut self, to: At, input: At) {
        if let Some(gauge) = self.get_mut(to) {
            gauge.inputs.remove(&input);
        }
        if let Some(gauge) = self.get_mut(input) {
            gauge.targeting.remove(&to);
        }
    }

    /// `disconnectAll`: the links that lost it.
    pub fn disconnect_all(&mut self, at: At) -> Vec<Pos> {
        let Some(gauge) = self.get_mut(at) else { return Vec::new() };
        let links = std::mem::take(&mut gauge.links).into_keys().collect();
        let inputs = std::mem::take(&mut gauge.inputs);
        let targets = std::mem::take(&mut gauge.targeting);
        for input in inputs.into_keys() {
            if let Some(gauge) = self.get_mut(input) {
                gauge.targeting.remove(&at);
            }
        }
        for target in targets {
            if let Some(gauge) = self.get_mut(target) {
                gauge.inputs.remove(&at);
            }
        }
        links
    }

    /// `removePanel`
    pub fn remove(&mut self, at: At) -> (Option<Gauge<T>>, Vec<Pos>) {
        let links = self.disconnect_all(at);
        (self.0.get_mut(&at.pos).and_then(|b| b.panels[at.slot as usize].take()), links)
    }

    /// Whether everything a gauge is connected to stays in reach at `to`: `moveTo`.
    pub fn may_move(&self, from: At, to: Pos) -> bool {
        self.get(from).is_some_and(|g| {
            let others = g.inputs.keys().chain(&g.targeting).map(|a| &a.pos);
            others.chain(g.links.keys()).all(|p| closer(*p, to, 24))
        })
    }

    /// `moveTo`, once the block at `to` is there.
    pub fn relocate(&mut self, from: At, to: At) -> bool {
        if from == to || self.get(to).is_some() || !self.0.contains_key(&to.pos) || !self.may_move(from, to.pos) {
            return false;
        }
        let Some(mut gauge) = self.0.get_mut(&from.pos).and_then(|b| b.panels[from.slot as usize].take()) else {
            return false;
        };
        for target in &gauge.targeting {
            if let Some(other) = self.get_mut(*target)
                && let Some(connection) = other.inputs.remove(&from)
            {
                other.inputs.insert(to, connection);
            }
        }
        for input in gauge.inputs.keys() {
            if let Some(other) = self.get_mut(*input)
                && other.targeting.remove(&from)
            {
                other.targeting.insert(to);
            }
        }
        gauge.timer = gauge.timer.max(0);
        if let Some(block) = self.0.get_mut(&to.pos) {
            block.panels[to.slot as usize] = Some(gauge);
        }
        true
    }

    /// The wrench on a gauge: the way its arrows bend now.
    pub fn cycle_bend(&mut self, at: At) -> Option<i32> {
        let targets: Vec<At> = self.get(at)?.targeting.iter().copied().collect();
        let mut shared = None;
        let mut turn = |c: &mut Connection| c.bend = *shared.get_or_insert((c.bend + 1) % 4);
        for target in targets {
            if let Some(c) = self.get_mut(target).and_then(|g| g.inputs.get_mut(&at)) {
                turn(c);
            }
        }
        self.get_mut(at)?.links.values_mut().for_each(|(_, c)| turn(c));
        shared
    }
}

impl<T> Gauges<T> {
    /// `FactoryPanelSupportBehaviour.getLinkedPanels` of the link at `pos`.
    pub fn linked_to(&self, pos: Pos) -> impl Iterator<Item = (At, &Gauge<T>)> {
        let all = self.0.iter().flat_map(|(p, b)| b.active().map(|(slot, g)| (At { pos: *p, slot }, g)));
        all.filter(move |(_, g)| g.links.contains_key(&pos))
    }
}

impl<T> Gauge<T> {
    /// How a Display Link shows whether there is enough.
    pub fn mark(&self) -> &'static str {
        match () {
            () if self.count == 0 => " ",
            () if self.satisfied => "\u{2714}",
            () if self.promised != 0 => "\u{2191}",
            () => "\u{25AA}",
        }
    }
}

/// `FactoryPanelSupportBehaviour.shouldBePoweredTristate` of the link at `pos`: whether a gauge
/// that has enough powers it, or None when no gauge is connected.
pub fn powers_link<T>(gauges: &Gauges<T>, pos: Pos) -> Option<bool> {
    let all = gauges.0.values().flat_map(|b| b.panels.iter().flatten()).filter(|g| g.links.contains_key(&pos));
    all.fold(None, |any, g| Some(any.unwrap_or(false) || g.satisfied && g.count != 0))
}

#[cfg(test)]
mod tests {
    use super::*;

    const FLOOR: Layout = Layout { face: Face::Floor, facing: Dir::North };
    const WALL: Layout = Layout { face: Face::Wall, facing: Dir::South };

    fn at(x: i32, slot: Slot) -> At {
        At { pos: [x, 0, 0], slot }
    }

    fn all(layout: Layout) -> impl Iterator<Item = (Slot, [f64; 6])> {
        Slot::ALL.into_iter().map(move |s| (s, outline(layout, s)))
    }

    #[test]
    fn panels_lie_on_their_surface() {
        for layout in [FLOOR, WALL, Layout { face: Face::Ceiling, facing: Dir::East }] {
            let out = layout.connected();
            let axis = out.axis() as usize;
            let positive = out.vector()[axis] > 0;
            for (slot, b) in all(layout) {
                let (low, high) = if positive { (0.0, 0.125) } else { (0.875, 1.0) };
                assert!((b[axis] - low).abs() < 1e-6 && (b[axis + 3] - high).abs() < 1e-6, "{layout:?} {b:?}");
                let mid = std::array::from_fn(|i| (b[i] + b[i + 3]) / 2.0);
                assert_eq!(targeted(layout, mid), slot);
            }
        }
        // Seen from the front, top left is up and to the left.
        let b = outline(WALL, Slot::TopLeft);
        assert!(b[1] >= 0.5 && b[3] <= 0.5, "{b:?}");
    }

    fn walked(path: &[Dir]) -> [i32; 2] {
        path.iter().fold([0; 2], |p, d| [p[0] + step(*d)[0], p[1] + step(*d)[1]])
    }

    #[test]
    fn paths_arrive_whatever_their_bend() {
        let (a, b) = (at(0, Slot::TopLeft), At { pos: [3, 0, 2], slot: Slot::BottomRight });
        for (from, to) in [(a, b), (b, a)] {
            let diff = path_diff(FLOOR, from, to).map(|d| (d * -2.0).round() as i32);
            for bend in -1..4 {
                let p = path(FLOOR, from, to, bend, |_| true);
                assert_eq!(walked(&p), diff, "bend {bend}");
            }
        }
        // The first two go around different corners.
        assert_ne!(path(FLOOR, a, b, 0, |_| true)[0], path(FLOOR, a, b, 1, |_| true)[0]);
    }

    #[test]
    fn a_path_avoids_what_is_in_its_way() {
        let (a, b) = (at(0, Slot::TopLeft), At { pos: [3, 0, 2], slot: Slot::TopLeft });
        let straight = path(FLOOR, a, b, 0, |_| true);
        let mut corner = center(FLOOR, b.slot);
        let off = turned(FLOOR, [f64::from(step(straight[0])[0]) * 0.5, 0.0, f64::from(step(straight[0])[1]) * 0.5]);
        corner = std::array::from_fn(|i| corner[i] + f64::from(b.pos[i]) + off[i]);
        let free = |p: Vec3| (0..3).any(|i| (p[i] - corner[i]).abs() > 0.01);
        assert_ne!(path(FLOOR, a, b, -1, free)[0], straight[0]);
    }

    #[test]
    fn promises_are_kept_expire_and_clear() {
        let mut p = Promises::default();
        let stack = |payload, count| Stack { payload, count, maximum: 64 };
        p.add(stack('a', 5));
        p.add(stack('b', 2));
        p.tick();
        p.add(stack('a', 4));
        assert_eq!(p.total(&'a', None), 9);
        p.arrived(&'a', 6);
        assert_eq!((p.total(&'a', None), p.0.len()), (3, 2));
        p.tick();
        assert_eq!((p.total(&'a', Some(1)), p.total(&'b', Some(3))), (0, 2));
        p.force_clear(&'b');
        assert!(p.0.is_empty());
    }

    #[test]
    fn a_gauge_asks_when_too_little_is_there() {
        let mut g = Gauge::new(7);
        g.filter = Some('a');
        g.count = 2;
        g.up_to = false;
        g.address = "Farm".into();
        assert_eq!(g.monitor(100, 0, false, 64), (false, false));
        assert!(!g.due(false), "nothing is connected");
        assert!(g.due(true));
        assert!(!g.due(true), "it waits before it asks again");
        assert_eq!(g.restock_amount(64, 1000), 28);
        assert_eq!(g.label(64)[0], ("1\u{25A4}".into(), 0xFFBFA8));
        g.monitor(100, 28, false, 64);
        assert!(g.promised_satisfied && !g.satisfied);
        assert_eq!(g.monitor(128, 0, false, 64), (true, true));
        assert_eq!(g.color(true), 0x9EFF7F);
        g.address.clear();
        assert_eq!(g.color(true), 0x888898);
    }

    fn placed(xs: &[i32]) -> Gauges<char> {
        let mut all = Gauges::default();
        for &x in xs {
            let mut block = Block::new(FLOOR);
            let mut gauge = Gauge::new(1);
            gauge.filter = Some('a');
            block.panels[0] = Some(gauge);
            all.0.insert([x, 0, 0], block);
        }
        all
    }

    #[test]
    fn gauges_connect_move_and_part() {
        let mut g = placed(&[0, 2, 20, 5]);
        let [a, b, far] = [0, 2, 20].map(|x| at(x, Slot::TopLeft));
        assert_eq!(g.issue(a, far), Some(Issue::TooFar));
        assert_eq!(g.issue(a, at(2, Slot::TopRight)), Some(Issue::Aborted));
        assert_eq!(g.issue(a, b), None);
        assert!(g.connect(a, b));
        assert_eq!(g.issue(a, b), Some(Issue::AlreadyConnected));
        assert_eq!(g.cycle_bend(b), Some(0));
        let to = at(5, Slot::BottomRight);
        assert!(g.relocate(b, to));
        assert!(g.get(b).is_none() && g.get(to).unwrap().targeting.contains(&a));
        assert_eq!(g.get(a).unwrap().inputs[&to].bend, 0);
        assert!(!g.relocate(to, at(5, Slot::TopLeft)), "there is one already");
        g.remove(to);
        assert!(g.get(a).unwrap().inputs.is_empty());
    }

    #[test]
    fn links_are_powered_by_full_stock() {
        let mut g = placed(&[0]);
        let link = [3, 0, 0];
        assert_eq!(powers_link(&g, link), None);
        let gauge = g.get_mut(at(0, Slot::TopLeft)).unwrap();
        gauge.links.insert(link, (Slot::TopLeft, Connection::new(1, -1)));
        gauge.satisfied = true;
        assert_eq!(powers_link(&g, link), Some(false));
        g.get_mut(at(0, Slot::TopLeft)).unwrap().count = 1;
        assert_eq!(powers_link(&g, link), Some(true));
    }
}
