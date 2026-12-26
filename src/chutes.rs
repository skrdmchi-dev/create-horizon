//! Chute rules that need no world: block states, the fan network, items travelling through chutes
//! and the Smart Chute's filter slot.
//!
//! Ported from Create `AbstractChuteBlock`, `ChuteBlock`, `ChuteBlockEntity`, `ChuteItemHandler`,
//! `SmartChuteBlockEntity` and `SmartChuteFilterSlotPositioning`.
use std::collections::{BTreeMap, BTreeSet};

use crate::engine::chute::{self, Step};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::funnels::{Slot, horizontal_angle};
use crate::tunnels::{HORIZONTAL, SameItem, add, above, below};

/// `ChuteBlock.Shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Intersection,
    Window,
    Normal,
    Encased,
}

impl Shape {
    const ALL: [Self; 4] = [Self::Intersection, Self::Window, Self::Normal, Self::Encased];

    fn name(self) -> &'static str {
        match self {
            Self::Intersection => "intersection",
            Self::Window => "window",
            Self::Normal => "normal",
            Self::Encased => "encased",
        }
    }
}

/// The block state of a Chute, or of a Smart Chute (`smart`, always facing down).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChuteState {
    pub smart: bool,
    pub facing: Dir,
    pub shape: Shape,
    pub powered: bool,
    pub waterlogged: bool,
}

impl ChuteState {
    pub const DEFAULT: Self = Self {
        smart: false,
        facing: Dir::Down,
        shape: Shape::Normal,
        powered: false,
        waterlogged: false,
    };

    pub fn from_props<'a>(id: &str, prop: impl Fn(&str) -> Option<&'a str>) -> Option<Self> {
        let on = |key: &str| prop(key) == Some("true");
        match id {
            "create:smart_chute" => Some(Self {
                smart: true,
                powered: on("powered"),
                ..Self::DEFAULT
            }),
            "create:chute" => Some(Self {
                facing: Dir::ALL.into_iter().find(|d| prop("facing") == Some(d.name()))?,
                shape: Shape::ALL.into_iter().find(|s| prop("shape") == Some(s.name()))?,
                waterlogged: on("waterlogged"),
                ..Self::DEFAULT
            }),
            _ => None,
        }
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
        if self.smart {
            return format!("create:smart_chute[powered={}]", self.powered);
        }
        format!(
            "create:chute[facing={},shape={},waterlogged={}]",
            self.facing.name(),
            self.shape.name(),
            self.waterlogged
        )
    }

    /// `AbstractChuteBlock.isOpen`.
    pub fn open(self) -> bool {
        self.facing == Dir::Down || self.shape == Shape::Intersection
    }

    /// The chute this one empties into sits here.
    pub fn target(self, pos: Pos) -> Pos {
        if self.facing == Dir::Down {
            below(pos)
        } else {
            add(below(pos), self.facing.opposite().vector())
        }
    }

    /// `ChuteBlock.canSurvive`.
    pub fn survives(self, over: Option<&str>) -> bool {
        self.smart || over.and_then(Self::from_state).is_none_or(|c| c.facing == Dir::Down)
    }

    /// `updateChuteState`.
    pub fn updated(self, pos: Pos, read: impl Fn(Pos) -> Option<String>) -> Self {
        if self.smart {
            return self;
        }
        let chute = |at: Pos| read(at).and_then(|s| Self::from_state(&s));
        if self.facing != Dir::Down && chute(self.target(pos)).is_none() {
            return Self {
                facing: Dir::Down,
                shape: Shape::Normal,
                ..self
            };
        }
        let up = above(pos);
        let joined = |d: Dir| chute(add(up, d.vector())).is_some_and(|c| !c.smart && c.facing == d);
        let count = HORIZONTAL.into_iter().filter(|d| joined(*d)).count();
        let shape = if self.facing == Dir::Down {
            match (count, self.shape) {
                (0, Shape::Intersection) => Shape::Normal,
                (0, shape) => shape,
                _ => Shape::Intersection,
            }
        } else {
            let over = read(up).unwrap_or_default();
            let fed_from_above = Self::from_state(&over).is_some_and(|c| c.facing == Dir::Down)
                || funnel_facing(&over) == Some(Dir::Down);
            if count != 1 || !joined(self.facing) || fed_from_above {
                Shape::Intersection
            } else if self.shape == Shape::Encased {
                Shape::Encased
            } else {
                Shape::Normal
            }
        };
        Self { shape, ..self }
    }

    /// `SmartChuteFilterSlotPositioning`.
    pub fn slot(side: Dir) -> Slot {
        let angle = horizontal_angle(side);
        let (sin, cos) = angle.to_radians().sin_cos();
        let z = 15.5 / 16.0 - 0.5;
        Slot {
            centre: [z * sin + 0.5, 11.0 / 16.0, z * cos + 0.5],
            y_rot: angle + 180.0,
            x_rot: 0.0,
        }
    }

    /// `ValueBoxTransform.Sided.testHit`; `hit` is local to the block.
    pub fn hits_slot(self, side: Dir, hit: [f64; 3]) -> bool {
        self.smart && side.axis() != Axis::Y && {
            let centre = Self::slot(side).centre;
            (0..3).map(|i| (hit[i] - f64::from(centre[i])).powi(2)).sum::<f64>().sqrt() < 0.25
        }
    }
}

/// `FunnelBlock.getFunnelFacing`.
fn funnel_facing(state: &str) -> Option<Dir> {
    crate::funnels::FunnelState::from_state(state).map(|f| f.facing)
}

/// `ChuteItem.place` against the side of a chute: the chute goes one block higher, or bends the
/// one already there. The new state and its place, or `None` where it is refused.
pub fn place_against(
    clicked: Pos,
    face: Dir,
    replaceable: impl Fn(Pos) -> bool,
    read: impl Fn(Pos) -> Option<String>,
) -> Option<(Pos, ChuteState, bool)> {
    let pos = above(add(clicked, face.vector()));
    let now = read(pos)?;
    let (old, new_block) = if replaceable(pos) {
        let fresh = ChuteState {
            waterlogged: now == "minecraft:water[level=0]",
            ..ChuteState::DEFAULT
        };
        if !fresh.survives(read(above(pos)).as_deref()) {
            return None;
        }
        (fresh, true)
    } else {
        let old = ChuteState::from_state(&now).filter(|c| !c.smart && c.facing == Dir::Down)?;
        (old, false)
    };
    let state = ChuteState { facing: face, ..old }.updated(pos, read);
    Some((pos, state, new_block))
}

/// `FilteringBehaviour` of a Smart Chute.
#[derive(Clone, Debug)]
pub struct Filter<T> {
    pub item: Option<T>,
    pub count: u32,
    pub up_to: bool,
    /// `getMaxStackSize`
    pub max: u32,
}

/// `Item.ABSOLUTE_MAX_STACK_SIZE`
pub const ANY_AMOUNT: u32 = 99;

/// `ChuteBlockEntity`.
#[derive(Debug)]
pub struct Chute<T> {
    pub state: ChuteState,
    pub pull: f32,
    pub push: f32,
    pub item: Option<Stack<T>>,
    previous: f32,
    position: f32,
    /// Something with an inventory takes the item: Create's client waits in the middle for it.
    waits: bool,
    pub bottom_pull: f32,
    belt_below: Option<(Pos, f32)>,
    /// `canDirectlyInsertCached`
    pub open_to_input: bool,
    update_air: bool,
    air_cooldown: i32,
    search_cooldown: i32,
    pub filter: Filter<T>,
    /// `SmartChuteBlockEntity.isExtracting`
    pub extracting: bool,
}

/// Whether the filter, the first one, lets an item through.
pub type Lets<'a, T> = &'a dyn Fn(&T, &T) -> bool;

impl<T: Clone + PartialEq + SameItem> Chute<T> {
    fn new(state: ChuteState) -> Self {
        Self {
            state,
            pull: 0.0,
            push: 0.0,
            item: None,
            previous: 0.0,
            position: 0.0,
            waits: false,
            bottom_pull: 0.0,
            belt_below: None,
            open_to_input: false,
            update_air: true,
            air_cooldown: 0,
            search_cooldown: 0,
            filter: Filter {
                item: None,
                count: ANY_AMOUNT,
                up_to: true,
                max: ANY_AMOUNT,
            },
            extracting: false,
        }
    }

    pub fn motion(&self) -> f32 {
        chute::motion(self.push, self.pull)
    }

    fn passes(&self, item: &T, lets: Lets<T>) -> bool {
        self.filter.item.as_ref().is_none_or(|f| lets(f, item))
    }

    /// `canActivate`
    fn active(&self) -> bool {
        !self.state.powered
    }

    /// `canAcceptItem`
    pub fn accepts(&self, item: &T, lets: Lets<T>) -> bool {
        self.item.is_none() && self.active() && self.passes(item, lets)
    }

    pub fn put(&mut self, stack: Stack<T>, position: f32) {
        self.item = Some(stack).filter(|s| s.count > 0);
        self.previous = position;
        self.position = position;
    }

    pub fn position(&self) -> f32 {
        self.position
    }

    fn start(&self) -> f32 {
        if self.motion() < 0.0 { 1.0 } else { 0.0 }
    }

    fn clear(&mut self) {
        self.item = None;
        self.previous = self.start();
        self.position = self.previous;
    }

    /// `ChuteItemHandler.insertItem`: how many went in.
    pub fn insert(&mut self, stack: &Stack<T>, simulate: bool, lets: Lets<T>) -> u32 {
        if !self.accepts(&stack.payload, lets) {
            return 0;
        }
        let count = stack.count.min(stack.maximum);
        if !simulate {
            self.put(Stack { count, ..stack.clone() }, self.start());
        }
        count
    }

    /// `ChuteItemHandler.extractItem`: how many came out.
    pub fn extract(&mut self, amount: u32, simulate: bool) -> u32 {
        let Some(held) = self.item.clone() else { return 0 };
        let taken = held.count.min(amount);
        if !simulate {
            self.put(Stack { count: held.count - taken, ..held }, self.start());
        }
        taken
    }

    /// Where the item is drawn.
    pub fn drawn_at(&self, partial: f32) -> f32 {
        let at = self.previous + (self.position - self.previous) * partial;
        match self.motion() {
            _ if !self.waits => at,
            m if m < 0.0 => at.max(0.5),
            _ => at.min(0.5),
        }
    }

    /// The conditions of `ChuteRenderer` and `SmartChuteRenderer`.
    pub fn shows_item(&self, at: f32) -> bool {
        if self.state.smart {
            return at <= 0.0;
        }
        self.state.facing == Dir::Down
            && (self.state.shape == Shape::Window || self.bottom_pull != 0.0 && at <= 0.5)
    }

    /// `isCountVisible`
    pub fn count_visible(&self) -> bool {
        self.state.smart && self.extracting && self.filter.max > 1
    }

    /// `getCountLabelForValueBox`
    pub fn count_label(&self) -> String {
        if !self.count_visible() {
            String::new()
        } else if self.filter.up_to && self.filter.count == self.filter.max {
            "*".to_owned()
        } else {
            self.filter.count.to_string()
        }
    }

    /// The amount and whether it must be exact.
    fn extraction(&self) -> (u32, bool) {
        if !self.state.smart {
            (16, false)
        } else if self.count_visible() {
            (self.filter.count, !self.filter.up_to)
        } else {
            (64, false)
        }
    }
}

/// What chutes ask of the rest of the world. Positions are those of the other block.
pub trait ChuteAccess<T: SameItem> {
    /// Whether `filter` lets `item` through.
    fn lets(&self, filter: &T, item: &T) -> bool {
        filter.same_item(item)
    }
    /// The speed of the Encased Fan at `pos` if it faces `facing`.
    fn fan(&self, pos: Pos, facing: Dir) -> Option<f32>;
    /// `handleInput`: `None` when there is nothing to take.
    fn pull(
        &mut self,
        pos: Pos,
        side: Dir,
        filter: Option<&T>,
        amount: u32,
        exact: bool,
    ) -> Option<Stack<T>>;
    /// What is left of `stack`, or `None` when no inventory is there.
    fn insert(&mut self, pos: Pos, side: Dir, stack: &Stack<T>, simulate: bool) -> Option<Stack<T>>;
    /// Whether the block below keeps items from dropping out.
    fn blocks_drop_below(&self, pos: Pos) -> bool;
    /// Whether the block above keeps items from flying out.
    fn blocks_drop_above(&self, pos: Pos) -> bool;
    /// `AirCurrent.getFlowLimit` downwards from `pos`.
    fn flow_limit(&self, pos: Pos, max: f32) -> f32;
    /// Whether the block has a `TransportedItemStackHandlerBehaviour`.
    fn transports(&self, pos: Pos) -> bool;
    /// The first matching stack in the middle of that block.
    fn take_transported(&mut self, pos: Pos, filter: Option<&T>) -> Option<Stack<T>>;
    /// The first matching item entity in the box, with the height of its middle.
    fn take_entity(
        &mut self,
        low: [f64; 3],
        high: [f64; 3],
        filter: Option<&T>,
    ) -> Option<(Stack<T>, f64)>;
    fn drop(&mut self, stack: Stack<T>, at: [f64; 3], motion: [f64; 3]);
    /// A source or destination that isn't a chute or replaceable.
    fn solid_neighbour(&self, pos: Pos) -> bool;
}

#[derive(Debug)]
pub struct Chutes<T> {
    map: BTreeMap<Pos, Chute<T>>,
    /// Chutes whose shape may have changed (`updateDiagonalNeighbour`).
    stale: BTreeSet<Pos>,
}

impl<T> Default for Chutes<T> {
    fn default() -> Self {
        Self {
            map: BTreeMap::new(),
            stale: BTreeSet::new(),
        }
    }
}

impl<T: Clone + PartialEq + SameItem> Chutes<T> {
    /// Records the block now at `pos`; returns what a removed chute held.
    pub fn set_state(&mut self, pos: Pos, new: Option<ChuteState>) -> Option<Stack<T>> {
        if let Some(over) = self.map.get_mut(&above(pos)) {
            over.update_air = true;
        }
        let old = self.map.get(&pos).map(|c| c.state);
        if old == new {
            return None;
        }
        if let Some(state) = old.or(new) {
            self.stale.insert(state.target(pos));
        }
        if let (Some(old), Some(new)) = (old, new) {
            self.stale.insert(new.target(pos));
            if old.smart == new.smart {
                if let Some(chute) = self.map.get_mut(&pos) {
                    chute.state = new;
                }
                return None;
            }
        }
        if old.is_some() {
            self.stale.extend(HORIZONTAL.map(|d| add(above(pos), d.vector())));
        }
        let gone = self.map.remove(&pos);
        if let Some(new) = new {
            self.map.insert(pos, Chute::new(new));
        }
        gone.and_then(|c| c.item)
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    pub fn get(&self, pos: Pos) -> Option<&Chute<T>> {
        self.map.get(&pos)
    }

    pub fn get_mut(&mut self, pos: Pos) -> Option<&mut Chute<T>> {
        self.map.get_mut(&pos)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Pos, &Chute<T>)> + '_ {
        self.map.iter().map(|(p, c)| (*p, c))
    }

    /// The new states of chutes whose neighbours changed.
    pub fn take_reshaped(&mut self, read: impl Fn(Pos) -> Option<String>) -> Vec<(Pos, ChuteState)> {
        std::mem::take(&mut self.stale)
            .into_iter()
            .filter_map(|pos| {
                let old = self.map.get(&pos)?.state;
                let new = old.updated(pos, &read);
                (new != old).then_some((pos, new))
            })
            .collect()
    }

    fn target(&self, pos: Pos, state: ChuteState) -> Option<Pos> {
        Some(state.target(pos)).filter(|p| self.map.contains_key(p))
    }

    /// `getInputChutes`, in the order of `Direction.values()`.
    fn inputs(&self, pos: Pos) -> Vec<Pos> {
        let up = above(pos);
        let faces = |at: Pos, d: Dir| self.map.get(&at).is_some_and(|c| c.state.facing == d);
        let straight = Some(up).filter(|p| faces(*p, Dir::Down));
        // The opposite of north, south, west and east.
        let sides = [Dir::South, Dir::North, Dir::East, Dir::West]
            .into_iter()
            .map(|d| (add(up, d.vector()), d))
            .filter(|(p, d)| faces(*p, *d))
            .map(|(p, _)| p);
        straight.into_iter().chain(sides).collect()
    }

    /// What `updatePull` and `updatePush` settle on.
    fn update_air(&mut self, access: &impl ChuteAccess<T>) {
        let mut order: Vec<Pos> = self.map.keys().copied().collect();
        order.sort_by_key(|p| -p[1]);
        for &pos in &order {
            let pull = access.fan(above(pos), Dir::Down).unwrap_or_else(|| {
                self.inputs(pos).iter().map(|p| self.map[p].pull).sum()
            });
            if let Some(c) = self.map.get_mut(&pos).filter(|c| c.pull != pull) {
                c.pull = pull;
                c.update_air = true;
            }
        }
        for &pos in order.iter().rev() {
            let push = access.fan(below(pos), Dir::Up).unwrap_or_else(|| {
                self.target(pos, self.map[&pos].state).map_or(0.0, |t| {
                    self.map[&t].push / self.inputs(t).len().max(1) as f32
                })
            });
            if let Some(c) = self.map.get_mut(&pos).filter(|c| c.push != push) {
                c.push = push;
                c.update_air = true;
            }
        }
    }

    /// `ChuteBlockEntity.tick` for every chute, on the server. Returns the chutes that got an item.
    pub fn tick(&mut self, access: &mut impl ChuteAccess<T>) -> Vec<Pos> {
        self.update_air(access);
        let mut order: Vec<Pos> = self.map.keys().copied().collect();
        order.sort_by_key(|p| p[1]);
        let mut filled = Vec::new();
        for pos in order {
            // Taken out so it can reach its neighbours.
            let Some(mut chute) = self.map.remove(&pos) else { continue };
            let had = chute.item.is_some();
            let target = self.tick_one(pos, &mut chute, access);
            if !had && chute.item.is_some() {
                filled.push(pos);
            }
            filled.extend(target);
            self.map.insert(pos, chute);
        }
        filled
    }

    fn tick_one(
        &mut self,
        pos: Pos,
        c: &mut Chute<T>,
        access: &mut impl ChuteAccess<T>,
    ) -> Option<Pos> {
        let motion = c.motion();
        let up = motion > 0.0;
        c.open_to_input = c.state.open()
            && self.map.get(&above(pos)).is_none_or(|o| o.state.facing != Dir::Down)
            && !(up && self.inputs(pos).is_empty());
        if c.state.smart {
            let source = if up { below(pos) } else { above(pos) };
            c.extracting = !self.map.contains_key(&source) && access.solid_neighbour(source);
        }

        c.air_cooldown -= 1;
        if c.air_cooldown < 0 {
            c.air_cooldown = 30;
            c.update_air = true;
        }
        if std::mem::take(&mut c.update_air) && up {
            self.look_below(pos, c, access);
        }
        c.search_cooldown -= 1;
        if c.search_cooldown < 0 && c.item.is_none() {
            c.search_cooldown = 5;
            if up && c.active() {
                let [x, y, z] = pos.map(|v| f64::from(v) + 0.5);
                let low = [x - 0.45, y - f64::from(c.bottom_pull) - 0.95, z - 0.45];
                let high = [x + 0.45, y - 0.05, z + 0.45];
                if let Some((stack, middle)) = access.take_entity(low, high, c.filter.item.as_ref()) {
                    c.put(stack, (middle - f64::from(pos[1])) as f32);
                }
            }
        }
        if let Some((at, offset)) = c.belt_below.filter(|_| up && c.item.is_none() && c.active()) {
            if let Some(stack) = access.take_transported(at, c.filter.item.as_ref()) {
                c.put(stack, -offset);
            }
        }

        if c.item.is_none() {
            let (from, side, start) = if up {
                (below(pos), Dir::Up, 0.0)
            } else {
                (above(pos), Dir::Down, 1.0)
            };
            // `grabCapability` gives no chute here.
            if c.active() && !self.map.contains_key(&from) {
                let (amount, exact) = c.extraction();
                if let Some(stack) = access.pull(from, side, c.filter.item.as_ref(), amount, exact) {
                    c.put(stack, start);
                }
            }
            return None;
        }

        let step = {
            let c = &mut *c;
            let (position, active) = (c.position, c.active());
            chute::step(position, motion, || {
                active
                    && if up {
                        self.output_up(pos, c, access, true).0
                    } else {
                        self.output_down(pos, c, access, true).0
                    }
            })
        };
        match step {
            Step::Position(next) => {
                c.previous = c.position;
                c.position = next;
                None
            }
            Step::Output => {
                let (_, given) = if up {
                    self.output_up(pos, c, access, false)
                } else {
                    self.output_down(pos, c, access, false)
                };
                c.previous = c.position;
                given
            }
        }
    }

    /// `updateAirFlow` of an upward chute.
    fn look_below(&self, pos: Pos, c: &mut Chute<T>, access: &impl ChuteAccess<T>) {
        let mut max = chute::suction_range(c.pull - c.push);
        if self.map.contains_key(&below(pos)) {
            max = 0.0;
        }
        let limit = if max > 0.0 { access.flow_limit(pos, max) } else { max };
        c.belt_below = (1..)
            .take_while(|i| *i as f32 <= limit + 1.0)
            .map(|i| ([pos[0], pos[1] - i, pos[2]], (i - 1) as f32))
            .find(|(at, _)| access.transports(*at));
        c.bottom_pull = limit.max(0.0);
    }

    /// `handleDownwardOutput`: whether the item goes on, and the chute that got it.
    fn output_down(
        &mut self,
        pos: Pos,
        c: &mut Chute<T>,
        access: &mut impl ChuteAccess<T>,
        simulate: bool,
    ) -> (bool, Option<Pos>) {
        let Some(item) = c.item.clone() else { return (false, None) };
        let under = below(pos);
        let straight = c.state.facing == Dir::Down;
        c.waits = false;
        // Of all chutes, only a Smart Chute is reached through its inventory.
        let left = match self.map.get_mut(&under) {
            Some(smart) if smart.state.smart => {
                let n = smart.insert(&item, simulate, &|f, i| access.lets(f, i));
                Some(Stack { count: item.count - n, ..item.clone() })
            }
            Some(_) => None,
            None => access.insert(under, Dir::Up, &item, simulate),
        };
        if let Some(left) = left {
            c.waits = true;
            let moved = left.count != item.count;
            if moved {
                if !simulate {
                    c.put(left, c.previous);
                }
                return (true, Some(under).filter(|p| !simulate && self.map.contains_key(p)));
            }
            if straight {
                return (false, None);
            }
        }
        if let Some(target) = self.target(pos, c.state) {
            let next = self.map.get_mut(&target).filter(|t| t.accepts(&item.payload, &|f, i| access.lets(f, i)));
            let Some(next) = next else { return (false, None) };
            if !simulate {
                next.put(item, if straight { 1.0 } else { 0.51 });
                c.clear();
            }
            return (true, Some(target).filter(|_| !simulate));
        }
        if !straight || access.blocks_drop_below(under) {
            return (false, None);
        }
        if !simulate {
            let [x, y, z] = pos.map(f64::from);
            access.drop(item, [x + 0.5, y - 0.25, z + 0.5], [0.0, -0.25, 0.0]);
            c.clear();
        }
        (true, None)
    }

    /// `handleUpwardOutput`.
    fn output_up(
        &mut self,
        pos: Pos,
        c: &mut Chute<T>,
        access: &mut impl ChuteAccess<T>,
        simulate: bool,
    ) -> (bool, Option<Pos>) {
        let Some(item) = c.item.clone() else { return (false, None) };
        let over = above(pos);
        c.waits = false;
        if c.state.open() && !self.map.contains_key(&over) {
            if let Some(left) = access.insert(over, Dir::Down, &item, simulate) {
                c.waits = true;
                let moved = left.count != item.count;
                if !simulate {
                    c.item = Some(left).filter(|s| s.count > 0);
                }
                return (moved, None);
            }
        }
        let inputs = self.inputs(pos);
        let mut best: Option<(Pos, f32)> = None;
        for &at in &inputs {
            let input = &self.map[&at];
            let motion = input.motion();
            if input.accepts(&item.payload, &|f, i| access.lets(f, i)) && motion >= 0.0 && best.is_none_or(|(_, b)| b < motion) {
                best = Some((at, motion));
            }
        }
        if let Some((at, _)) = best {
            if !simulate {
                if let Some(next) = self.map.get_mut(&at) {
                    next.put(item, 0.0);
                }
                c.clear();
            }
            return (true, Some(at).filter(|_| !simulate));
        }
        if !inputs.is_empty() || access.blocks_drop_above(over) {
            return (false, None);
        }
        if !simulate {
            let [x, y, z] = pos.map(f64::from);
            let speed = f64::from(c.motion()) * 2.0;
            access.drop(item, [x + 0.5, y + 1.0, z + 0.5], [0.0, speed, 0.0]);
            c.clear();
        }
        (true, None)
    }
}

/// One `AirParticle`: where it starts, how far it goes, its drag and its speed.
pub type Air = ([f64; 3], f32, f32, f32);

/// `ChuteBlockEntity.spawnParticles`.
pub fn air_particles<T: Clone + PartialEq + SameItem>(
    pos: Pos,
    c: &Chute<T>,
    free: impl Fn(Pos) -> bool,
    mut random: impl FnMut() -> f32,
) -> Vec<Air> {
    let mut out = Vec::new();
    if c.push == 0.0 && c.pull == 0.0 {
        return out;
    }
    let motion = c.motion();
    let (up, speed) = (motion > 0.0, motion.abs());
    let mut spawn = |start: f32, end: f32, drag: f32| {
        let x = random() * 0.5 + 0.25;
        let z = random() * 0.5 + 0.25;
        if random() < 2.0 * speed {
            let at = [x, start, z];
            let at = std::array::from_fn(|i| f64::from(pos[i]) + f64::from(at[i]));
            out.push((at, end - start, drag, speed));
        }
    };
    if up && c.state.open() && free(above(pos)) {
        spawn(1.0, 2.0, 0.5);
    }
    if c.state.facing != Dir::Down {
        return out;
    }
    if c.state.shape == Shape::Window {
        if up { spawn(0.0, 1.0, 1.0) } else { spawn(1.0, 0.0, 1.0) }
    }
    if !up && free(below(pos)) {
        spawn(0.0, -1.0, 0.5);
    }
    if up && c.active() && c.bottom_pull > 0.0 {
        spawn(-c.bottom_pull, 0.0, 2.0);
        spawn(-c.bottom_pull, 0.0, 2.0);
    }
    out
}

/// Travel (a few blocks) and drag (in halves) as one number.
pub fn pack_air(travel: f64, drag: f64) -> f64 {
    travel + drag * 100.0
}

pub fn unpack_air(packed: f64) -> (f64, f64) {
    let drag = (packed / 50.0).round() / 2.0;
    (packed - drag * 100.0, drag)
}

/// `AirParticle.tick` after `age` ticks: the place and the sprite. `twirl` holds the radius, the
/// starting angle in degrees and whether it turns about X instead of Z.
pub fn air_particle_at(
    origin: [f64; 3],
    rise: f64,
    drag: f64,
    twirl: (f64, f64, bool),
    age: i32,
    lifetime: i32,
) -> ([f64; 3], u32) {
    let progress = (f64::from(age) / f64::from(lifetime.max(1))).powf(drag);
    let (sin, cos) = ((progress * 720.0 + twirl.1) % 360.0).to_radians().sin_cos();
    let [mut x, y, mut z] = origin;
    // `VecHelper.rotate` of (0, radius, 0).
    if twirl.2 {
        z += twirl.0 * sin;
    } else {
        x -= twirl.0 * sin;
    }
    ([x, y + rise * progress + twirl.0 * cos, z], (age * 7 / lifetime.max(1)).clamp(0, 7) as u32)
}

#[cfg(test)]
#[path = "chutes_tests.rs"]
mod tests;
