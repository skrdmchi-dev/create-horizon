//! Live Mechanical Belts: chain discovery, breaking, item transport and passenger movement.
//!
//! Ported from Create `BeltBlock`, `BeltHelper`, `BeltBlockEntity`, `BeltMovementHandler` and
//! `BeltVisual` (`Create-mc1.21.1-dev`). Geometry, connection rules and transported-item state are
//! `engine::transport`; everything that needs the world goes through [`BeltAccess`], so this file
//! is unit-tested without the game.
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::{
    Belt, Ending, Hooks, Inventory, Part, ProcessingResult, ProcessingUpdate, Slope, Stack,
    Transported, TransportedResult, movement_speed,
};
use crate::funnels::{FunnelState, Shape};
use crate::tunnels::{SameItem, Tunnels, above};

/// `BeltBlock.initBelt` / `getBeltChain` walk guard.
const WALK_LIMIT: usize = 1000;

fn add(a: Pos, b: Pos) -> Pos {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn positive(d: Dir) -> bool {
    d.vector().iter().any(|v| *v > 0)
}

/// `BeltBlockEntity.CasingType`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Casing {
    #[default]
    None,
    Andesite,
    Brass,
}

impl Casing {
    /// The casing block or item with this id.
    pub fn from_item(id: &str) -> Option<Self> {
        match id {
            "create:andesite_casing" => Some(Self::Andesite),
            "create:brass_casing" => Some(Self::Brass),
            _ => None,
        }
    }

    pub fn block(self) -> Option<&'static str> {
        match self {
            Self::None => None,
            Self::Andesite => Some("create:andesite_casing"),
            Self::Brass => Some("create:brass_casing"),
        }
    }
}

/// The block-state half of one belt segment. The casing's material and the cover sit in Create's
/// block entity; here they are block states too, so they are saved with the world.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeltSegment {
    pub facing: Dir,
    pub slope: Slope,
    pub part: Part,
    pub casing: Casing,
    pub covered: bool,
}

impl BeltSegment {
    pub fn from_props<'a>(prop: impl Fn(&str) -> Option<&'a str>) -> Option<Self> {
        Some(Self {
            facing: match prop("facing")? {
                "north" => Dir::North,
                "south" => Dir::South,
                "west" => Dir::West,
                "east" => Dir::East,
                _ => return None,
            },
            slope: match prop("slope")? {
                "horizontal" => Slope::Horizontal,
                "upward" => Slope::Upward,
                "downward" => Slope::Downward,
                "vertical" => Slope::Vertical,
                "sideways" => Slope::Sideways,
                _ => return None,
            },
            part: match prop("part")? {
                "start" => Part::Start,
                "middle" => Part::Middle,
                "end" => Part::End,
                "pulley" => Part::Pulley,
                _ => return None,
            },
            casing: match (prop("casing"), prop("casing_type")) {
                (Some("true"), Some("andesite")) => Casing::Andesite,
                (Some("true"), _) => Casing::Brass,
                _ => Casing::None,
            },
            covered: prop("covered") == Some("true"),
        })
    }

    /// Parses `create:belt[facing=..,slope=..,part=..]`; `None` for any other block.
    pub fn from_state(state: &str) -> Option<Self> {
        let (id, rest) = state.split_once('[')?;
        if id != "create:belt" {
            return None;
        }
        Self::from_props(|key| {
            rest.trim_end_matches(']')
                .split(',')
                .filter_map(|p| p.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        })
    }

    pub fn state_string(self, waterlogged: bool) -> String {
        let slope = match self.slope {
            Slope::Horizontal => "horizontal",
            Slope::Upward => "upward",
            Slope::Downward => "downward",
            Slope::Vertical => "vertical",
            Slope::Sideways => "sideways",
        };
        let part = match self.part {
            Part::Start => "start",
            Part::Middle => "middle",
            Part::End => "end",
            Part::Pulley => "pulley",
        };
        format!(
            "create:belt[facing={},slope={slope},part={part},casing={},casing_type={},covered={},waterlogged={waterlogged}]",
            self.facing.name(),
            self.casing != Casing::None,
            if self.casing == Casing::Andesite { "andesite" } else { "brass" },
            self.covered && self.casing != Casing::None,
        )
    }

    /// `BeltBlock.getRotationAxis`.
    pub fn rotation_axis(self) -> Axis {
        if self.slope == Slope::Sideways {
            Axis::Y
        } else {
            self.facing.clockwise(Axis::Y).axis()
        }
    }

    /// `BeltBlockEntity.hasPulley`.
    pub fn has_pulley(self) -> bool {
        self.part != Part::Middle
    }

    pub fn diagonal(self) -> bool {
        matches!(self.slope, Slope::Upward | Slope::Downward)
    }

    /// `BeltBlock.nextSegmentPosition`.
    pub fn next(self, pos: Pos, forward: bool) -> Option<Pos> {
        if self.part == Part::End && forward || self.part == Part::Start && !forward {
            return None;
        }
        let offset = if forward { 1 } else { -1 };
        if self.slope == Slope::Vertical {
            let up = if positive(self.facing) { offset } else { -offset };
            return Some(add(pos, [0, up, 0]));
        }
        let [x, _, z] = self.facing.vector();
        let y = match self.slope {
            Slope::Upward => offset,
            Slope::Downward => -offset,
            _ => 0,
        };
        Some(add(pos, [x * offset, y, z * offset]))
    }
}

/// How a pulley or middle segment enters the kinetic graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BeltLink {
    pub controller: Pos,
    pub index: i32,
    pub pulley: bool,
    pub diagonal: bool,
}

#[derive(Clone, Debug)]
pub struct BeltChain<T> {
    pub segments: Vec<Pos>,
    pub facing: Dir,
    pub slope: Slope,
    pub rpm: f32,
    pub inventory: Inventory<T>,
}

impl<T> BeltChain<T> {
    pub fn belt(&self) -> Belt {
        Belt {
            rpm: self.rpm,
            facing: self.facing,
            slope: self.slope,
            length: self.segments.len() as i32,
        }
    }
}

/// `BeltHelper.getPositionForOffset`.
fn position_for_offset(controller: Pos, belt: Belt, offset: i32) -> Pos {
    let [x, _, z] = belt.facing.vector();
    let verticality = match belt.slope {
        Slope::Downward => -1,
        Slope::Upward => 1,
        _ => 0,
    };
    add(
        controller,
        [
            offset * x,
            offset.clamp(0, belt.length - 1) * verticality,
            offset * z,
        ],
    )
}

/// What a position holds when a chain is being discovered.
pub enum Lookup {
    Unloaded,
    Belt(BeltSegment),
    Other,
}

/// World and machine access for a belt tick.
pub trait BeltAccess<T> {
    /// A non-belt `DirectBeltInputBehaviour` (Depot, Basin, Millstone) is at `pos`.
    fn accepts_input(&self, pos: Pos) -> bool;
    /// `DirectBeltInputBehaviour.canInsertFromSide` for a non-belt block.
    fn takes_from(&self, pos: Pos, _side: Dir) -> bool {
        self.accepts_input(pos)
    }
    /// `handleInsertion`: returns what did not fit.
    fn insert(&mut self, pos: Pos, item: &Transported<T>, side: Dir, simulate: bool) -> Stack<T>;
    /// `BlockHelper.hasBlockSolidSide`.
    fn solid_side(&self, pos: Pos, side: Dir) -> bool;
    /// A belt processor (`BeltProcessingBehaviour`) is at `pos`.
    fn has_processor(&self, pos: Pos) -> bool;
    /// `BeltProcessingBehaviour.isBlocked` for the belt segment at `pos`.
    fn processing_blocked(&self, pos: Pos) -> bool;
    fn received(&mut self, processor: Pos, item: &mut Transported<T>) -> ProcessingUpdate<T>;
    fn held(&mut self, processor: Pos, item: &mut Transported<T>) -> ProcessingUpdate<T>;
    /// The belt funnel at `pos`.
    fn belt_funnel(&self, _pos: Pos) -> Option<FunnelState> {
        None
    }
    /// Offers a passing stack to the belt funnel at `pos`: what is left of it, or `None` when
    /// the funnel takes nothing.
    fn feed_funnel(&mut self, _pos: Pos, _stack: &Stack<T>) -> Option<Stack<T>> {
        None
    }
    /// Offers a stack to the Crushing Wheels at `pos` if they push the way the belt moves: whether
    /// they took it, or `None` if there are none.
    fn feed_crusher(&mut self, _pos: Pos, _movement: Dir, _stack: &Stack<T>) -> Option<bool> {
        None
    }
    fn tunnels(&mut self) -> Option<&mut Tunnels<T>> {
        None
    }
    /// Whether `filter` lets `item` through.
    fn lets(&self, filter: &T, item: &T) -> bool
    where
        T: SameItem,
    {
        filter.same_item(item)
    }
    /// The filter of the block at `pos`, beside a tunnel side that has none of its own.
    fn neighbour_passes(&self, _pos: Pos, _item: &T) -> bool {
        true
    }
    fn random(&mut self, _bound: u32) -> u32 {
        0
    }
}

/// What `DirectBeltInputBehaviour` says about putting items into a block from one side.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Output {
    /// Has no such behaviour.
    Missing,
    Refuses,
    Takes,
}

/// An item leaving a belt as an entity: stack, position, velocity.
pub type Ejected<T> = (Stack<T>, [f64; 3], [f64; 3]);

#[derive(Debug)]
pub struct Rebuilt {
    /// Segments whose kinetic node must be (re)registered.
    pub links: Vec<(Pos, BeltSegment, BeltLink)>,
    /// Segments that belong to no valid chain and must be destroyed.
    pub orphans: Vec<Pos>,
}

#[derive(Debug)]
pub struct Broken<T> {
    /// Remaining segments: pulleys turn back into shafts, the rest into air.
    pub remains: Vec<(Pos, BeltSegment)>,
    pub ejected: Vec<Ejected<T>>,
}

#[derive(Debug)]
pub struct BeltWorld<T> {
    segments: HashMap<Pos, BeltSegment>,
    /// By controller (START segment) position.
    chains: BTreeMap<Pos, BeltChain<T>>,
    index: HashMap<Pos, (Pos, i32)>,
    dirty: BTreeSet<Pos>,
    broken: Vec<(Pos, BeltSegment)>,
}

impl<T> Default for BeltWorld<T> {
    fn default() -> Self {
        Self {
            segments: HashMap::new(),
            chains: BTreeMap::new(),
            index: HashMap::new(),
            dirty: BTreeSet::new(),
            broken: Vec::new(),
        }
    }
}

/// `BeltInventory.eject`.
fn eject<T>(belt: Belt, controller: Pos, item: Transported<T>) -> Ejected<T> {
    let mut pos = belt.world_position(controller, item.position);
    let velocity = belt.ejection_velocity();
    let length = velocity.iter().map(|v| v * v).sum::<f64>().sqrt();
    for i in 0..3 {
        pos[i] += velocity[i] / length * 0.001;
    }
    pos[1] += 6.0 / 16.0;
    (item.stack, pos, velocity)
}

impl<T: Clone + PartialEq + SameItem> BeltWorld<T> {
    pub fn segment(&self, pos: Pos) -> Option<BeltSegment> {
        self.segments.get(&pos).copied()
    }

    pub fn segments(&self) -> impl Iterator<Item = (Pos, BeltSegment)> + '_ {
        self.segments.iter().map(|(p, s)| (*p, *s))
    }

    pub fn chains(&self) -> impl Iterator<Item = (Pos, &BeltChain<T>)> + '_ {
        self.chains.iter().map(|(p, c)| (*p, c))
    }

    /// The items of the chain whose controller is at `pos`.
    pub fn inventory_mut(&mut self, pos: Pos) -> Option<&mut Inventory<T>> {
        self.chains.get_mut(&pos).map(|c| &mut c.inventory)
    }

    pub fn is_empty(&self) -> bool {
        self.segments.is_empty() && self.broken.is_empty()
    }

    /// Records the block now at `pos`: `Some` for a belt, `None` for anything else.
    pub fn set_state(&mut self, pos: Pos, state: Option<BeltSegment>) {
        match state {
            Some(segment) => {
                if self.segments.insert(pos, segment) != Some(segment) {
                    self.dirty.insert(pos);
                }
            }
            None => {
                self.dirty.remove(&pos);
                if let Some(old) = self.segments.remove(&pos) {
                    self.broken.push((pos, old));
                }
            }
        }
    }

    /// `BeltBlock.onRemove`: one removed segment takes its whole chain with it.
    pub fn take_broken(&mut self) -> Broken<T> {
        let mut out = Broken {
            remains: Vec::new(),
            ejected: Vec::new(),
        };
        for (pos, segment) in std::mem::take(&mut self.broken) {
            let mut members = Vec::new();
            if let Some((controller, _)) = self.index.get(&pos).copied() {
                if let Some(chain) = self.chains.remove(&controller) {
                    let belt = chain.belt();
                    let Inventory { items, pending, .. } = chain.inventory;
                    out.ejected.extend(
                        items
                            .into_iter()
                            .chain(pending)
                            .filter(|i| !i.scheduled_removal && i.stack.count > 0)
                            .map(|i| eject(belt, controller, i)),
                    );
                    for p in &chain.segments {
                        self.index.remove(p);
                    }
                    members = chain.segments;
                }
            }
            // A chain broken before its first tick was never indexed.
            for forward in [true, false] {
                let mut next = segment.next(pos, forward);
                for _ in 0..WALK_LIMIT {
                    let Some(p) = next else { break };
                    let Some(s) = self.segments.get(&p) else { break };
                    members.push(p);
                    next = s.next(p, forward);
                }
            }
            for p in members {
                self.dirty.remove(&p);
                if let Some(s) = self.segments.remove(&p) {
                    out.remains.push((p, s));
                }
            }
        }
        out
    }

    /// Lets go of belts that are carried away with all they hold. They take whole chains along.
    pub fn forget(&mut self, cells: impl IntoIterator<Item = Pos>) {
        for pos in cells {
            self.dirty.remove(&pos);
            self.segments.remove(&pos);
            self.index.remove(&pos);
            self.chains.remove(&pos);
        }
    }

    /// Drops segments the world no longer has, without touching the world. Covers a different
    /// save being opened while this process still remembers the last one.
    pub fn forget_missing(&mut self, read: impl Fn(Pos) -> Lookup) -> Vec<Pos> {
        let gone: Vec<Pos> = self
            .chains
            .iter()
            .filter(|(_, c)| c.segments.iter().any(|p| matches!(read(*p), Lookup::Other)))
            .map(|(p, _)| *p)
            .collect();
        let mut forgotten = Vec::new();
        for controller in gone {
            if let Some(chain) = self.chains.remove(&controller) {
                for p in chain.segments {
                    self.index.remove(&p);
                    self.segments.remove(&p);
                    forgotten.push(p);
                }
            }
        }
        forgotten
    }

    /// `BeltBlock.initBelt` for every changed segment.
    pub fn rebuild(&mut self, read: impl Fn(Pos) -> Lookup) -> Rebuilt {
        let mut out = Rebuilt {
            links: Vec::new(),
            orphans: Vec::new(),
        };
        let mut done: HashSet<Pos> = HashSet::new();
        for start in std::mem::take(&mut self.dirty) {
            if done.contains(&start) {
                continue;
            }
            let Some(mut segment) = self.segments.get(&start).copied() else {
                continue;
            };
            // Find the controller.
            let mut controller = start;
            let mut state = Lookup::Belt(segment);
            for _ in 0..WALK_LIMIT {
                let Some(previous) = segment.next(controller, false) else {
                    break;
                };
                state = self.lookup(previous, &read);
                let Lookup::Belt(s) = state else { break };
                controller = previous;
                segment = s;
            }
            match state {
                Lookup::Unloaded => {
                    self.dirty.insert(start);
                    continue;
                }
                Lookup::Other => {
                    out.orphans.push(start);
                    continue;
                }
                Lookup::Belt(_) => {}
            }
            // Collect the chain from there.
            let head = segment;
            let mut chain = vec![(controller, head)];
            let mut unloaded = false;
            while chain.len() < WALK_LIMIT {
                let Some(next) = segment.next(chain[chain.len() - 1].0, true) else {
                    break;
                };
                match self.lookup(next, &read) {
                    Lookup::Belt(s) => {
                        segment = s;
                        chain.push((next, s));
                    }
                    Lookup::Unloaded => {
                        unloaded = true;
                        break;
                    }
                    Lookup::Other => break,
                }
            }
            if unloaded {
                self.dirty.insert(start);
                continue;
            }
            if chain.len() < 2 {
                out.orphans.push(controller);
                continue;
            }
            let positions: Vec<Pos> = chain.iter().map(|(p, _)| *p).collect();
            let kept = self
                .chains
                .remove(&controller)
                .filter(|old| old.segments == positions && old.slope == head.slope);
            let (rpm, inventory) = kept.map_or((0.0, Inventory::default()), |c| (c.rpm, c.inventory));
            for (i, (p, s)) in chain.iter().enumerate() {
                done.insert(*p);
                self.segments.insert(*p, *s);
                self.index.insert(*p, (controller, i as i32));
                out.links.push((
                    *p,
                    *s,
                    BeltLink {
                        controller,
                        index: i as i32,
                        pulley: s.has_pulley(),
                        diagonal: s.diagonal(),
                    },
                ));
            }
            self.chains.insert(
                controller,
                BeltChain {
                    segments: positions,
                    facing: head.facing,
                    slope: head.slope,
                    rpm,
                    inventory,
                },
            );
        }
        out
    }

    fn lookup(&self, pos: Pos, read: &impl Fn(Pos) -> Lookup) -> Lookup {
        match self.segments.get(&pos) {
            Some(s) => Lookup::Belt(*s),
            None => read(pos),
        }
    }

    /// `ItemHandlerBeltSegment.insertItem`: returns the remainder.
    pub fn insert_item(&mut self, pos: Pos, stack: Stack<T>, angle: i32, simulate: bool) -> Stack<T> {
        let Some((controller, segment)) = self.index.get(&pos).copied() else {
            return stack;
        };
        let Some(chain) = self.chains.get_mut(&controller) else {
            return stack;
        };
        let belt = chain.belt();
        chain
            .inventory
            .insert_automation(belt, segment, stack, angle, simulate)
    }

    fn at(&self, pos: Pos) -> Option<(&BeltChain<T>, i32)> {
        let (controller, segment) = self.index.get(&pos)?;
        Some((self.chains.get(controller)?, *segment))
    }

    /// `BeltBlockEntity.getMovementFacing` of the belt at `pos`.
    pub fn movement(&self, pos: Pos) -> Option<Dir> {
        self.at(pos).map(|(chain, _)| chain.belt().direction())
    }

    /// `getDirectionAwareBeltMovementSpeed` of the belt at `pos`.
    pub fn speed(&self, pos: Pos) -> Option<f32> {
        self.at(pos).map(|(chain, _)| chain.belt().speed())
    }

    pub fn output(&self, access: &impl BeltAccess<T>, pos: Pos, side: Dir) -> Output {
        output(&self.chains, &self.index, access, pos, side)
    }

    /// `DirectBeltInputBehaviour.handleInsertion` of a belt or machine: returns what is left.
    pub fn insert_at(
        &mut self,
        access: &mut impl BeltAccess<T>,
        pos: Pos,
        item: &Transported<T>,
        side: Dir,
        simulate: bool,
    ) -> Stack<T> {
        insert_at(&mut self.chains, &self.index, access, pos, item, side, simulate)
    }

    /// The end of `BrassTunnelBlockEntity.insertIntoTunnel`: a stack thrown off the belt at `pos`.
    pub fn throw_off(&self, pos: Pos, side: Dir, stack: Stack<T>) -> Option<Ejected<T>> {
        let (controller, segment) = *self.index.get(&pos)?;
        let belt = self.chains.get(&controller)?.belt();
        let speed = belt.speed();
        let offset = segment + i32::from(speed > 0.0);
        let mut at = belt.world_position(controller, offset as f32);
        at[1] += 6.0 / 16.0;
        let push = f64::from(speed.abs().max(0.125));
        let mut velocity = side.vector().map(|v| f64::from(v) * push);
        velocity[1] += 0.125;
        Some((stack, at, velocity))
    }

    /// `ItemHandlerBeltSegment.getStackInSlot`.
    pub fn stack_at(&self, pos: Pos) -> Option<Stack<T>> {
        let (chain, segment) = self.at(pos)?;
        let index = chain.inventory.stack_at(segment)?;
        Some(chain.inventory.items[index].stack.clone())
    }

    /// `ItemHandlerBeltSegment.extractItem`.
    pub fn extract(&mut self, pos: Pos, amount: u32, simulate: bool) -> u32 {
        let Some((controller, segment)) = self.index.get(&pos).copied() else {
            return 0;
        };
        self.chains
            .get_mut(&controller)
            .and_then(|c| c.inventory.extract(segment, amount, simulate))
            .map_or(0, |s| s.count)
    }

    /// `BeltBlockEntity.tryInsertingFromSide`: whether the whole stack goes on.
    pub fn insert_direct(&mut self, pos: Pos, item: &Transported<T>, side: Dir, simulate: bool) -> bool {
        let Some((controller, segment)) = self.index.get(&pos).copied() else {
            return false;
        };
        let Some(chain) = self.chains.get_mut(&controller) else {
            return false;
        };
        let belt = chain.belt();
        chain
            .inventory
            .insert_direct(belt, segment, item, side, false, simulate)
    }

    /// `BeltBlock.useItemOn` with an empty hand.
    pub fn take_items(&mut self, pos: Pos) -> Vec<Stack<T>> {
        let mut taken = Vec::new();
        if let Some((controller, segment)) = self.index.get(&pos).copied() {
            if let Some(chain) = self.chains.get_mut(&controller) {
                chain
                    .inventory
                    .apply_to_each_within(segment as f32 + 0.5, 0.55, |item| {
                        taken.push(item.stack.clone());
                        Some(TransportedResult::Convert {
                            outputs: Vec::new(),
                            held: None,
                        })
                    });
            }
        }
        taken
    }

    /// `handleCenteredProcessingOnAllItems(.5f, ...)` as an upward chute uses it: takes the first
    /// stack that passes.
    pub fn take_centred(&mut self, pos: Pos, test: &dyn Fn(&T) -> bool) -> Option<Stack<T>> {
        let (controller, segment) = self.index.get(&pos).copied()?;
        let chain = self.chains.get_mut(&controller)?;
        let mut taken = None;
        chain
            .inventory
            .apply_to_each_within(segment as f32 + 0.5, 0.5, |item| {
                if taken.is_some() || !test(&item.stack.payload) {
                    return None;
                }
                taken = Some(item.stack.clone());
                Some(TransportedResult::Convert {
                    outputs: Vec::new(),
                    held: None,
                })
            });
        taken
    }

    /// Whether an item that passes is within `distance` of the segment's middle.
    pub fn any_centred(&mut self, pos: Pos, distance: f32, test: impl Fn(&T) -> bool) -> bool {
        let Some((controller, segment)) = self.index.get(&pos).copied() else { return false };
        let Some(chain) = self.chains.get_mut(&controller) else { return false };
        let mut found = false;
        chain.inventory.apply_to_each_within(segment as f32 + 0.5, distance, |item| {
            found |= test(&item.stack.payload);
            None
        });
        found
    }

    /// `handleProcessingOnAllItems`: `process` gets every item on the segment and where it is.
    pub fn process_at(
        &mut self,
        pos: Pos,
        mut process: impl FnMut(&mut Transported<T>, [f64; 3]) -> TransportedResult<T>,
    ) {
        let Some((controller, segment)) = self.index.get(&pos).copied() else {
            return;
        };
        let Some(chain) = self.chains.get_mut(&controller) else {
            return;
        };
        let belt = chain.belt();
        chain.inventory.apply_to_each_within(segment as f32 + 0.5, 0.51, |item| {
            let at = belt.world_position(controller, item.position);
            Some(process(item, at))
        });
    }

    /// `BeltPoint.keepAlive`: an arm on its way holds the first item it finds there.
    pub fn hold_item(&mut self, pos: Pos) {
        let mut found = false;
        self.process_at(pos, |item, _| {
            if !std::mem::replace(&mut found, true) {
                item.externally_locked = true;
            }
            TransportedResult::DoNothing
        });
    }

    /// `BeltBlockEntity.tick` for every controller.
    pub fn tick(
        &mut self,
        rpm: impl Fn(Pos) -> f32,
        access: &mut impl BeltAccess<T>,
    ) -> Vec<Ejected<T>> {
        for (controller, chain) in &mut self.chains {
            chain.rpm = rpm(*controller);
        }
        let mut out = Vec::new();
        let controllers: Vec<Pos> = self.chains.keys().copied().collect();
        for controller in controllers {
            // Taken out so its end can insert into a neighbouring chain.
            let Some(mut chain) = self.chains.remove(&controller) else {
                continue;
            };
            let belt = chain.belt();
            let result = chain.inventory.tick(
                belt,
                &mut ChainHooks {
                    controller,
                    belt,
                    chains: &mut self.chains,
                    index: &self.index,
                    access,
                },
            );
            out.extend(result.ejected.into_iter().map(|i| eject(belt, controller, i)));
            self.chains.insert(controller, chain);
        }
        out
    }
}

fn output<T>(
    chains: &BTreeMap<Pos, BeltChain<T>>,
    index: &HashMap<Pos, (Pos, i32)>,
    access: &impl BeltAccess<T>,
    pos: Pos,
    side: Dir,
) -> Output {
    let takes = match index.get(&pos) {
        // `BeltBlockEntity.canInsertFrom`
        Some((controller, _)) => {
            chains.get(controller).is_some_and(|c| c.belt().accepts_direct(side))
        }
        None if !access.accepts_input(pos) => return Output::Missing,
        None => access.takes_from(pos, side),
    };
    if takes { Output::Takes } else { Output::Refuses }
}

/// `BeltBlockEntity.tryInsertingFromSide`, or the machine's own `handleInsertion`.
fn insert_at<T: Clone + PartialEq + SameItem>(
    chains: &mut BTreeMap<Pos, BeltChain<T>>,
    index: &HashMap<Pos, (Pos, i32)>,
    access: &mut impl BeltAccess<T>,
    pos: Pos,
    item: &Transported<T>,
    from: Dir,
    simulate: bool,
) -> Stack<T> {
    let Some((controller, segment)) = index.get(&pos).copied() else {
        return access.insert(pos, item, from, simulate);
    };
    let mut left = item.stack.clone();
    let Some(target) = chains.get_mut(&controller).filter(|c| c.slope.transports()) else {
        return left;
    };
    let entry = from.opposite();
    let over = above(pos);
    let own = crate::tunnels::passes(access, over, entry, &item.stack.payload);
    let beside = access.neighbour_passes(add(over, entry.vector()), &item.stack.payload);
    if let Some(tunnel) = access
        .tunnels()
        .and_then(|t| t.get_mut(over))
        .filter(|t| t.has_distribution())
    {
        let passes = if tunnel.has_side(entry) { own } else { beside };
        if tunnel.stack.is_some() || !passes {
            return left;
        }
        if !simulate {
            tunnel.flap(entry, true);
            tunnel.set_stack(Some(left.clone()), Some(entry));
        }
        left.count = 0;
        return left;
    }
    let belt = target.belt();
    let behind = add(pos, belt.direction().opposite().vector());
    let from_belt = index.contains_key(&behind);
    if target.inventory.insert_direct(belt, segment, item, from, from_belt, simulate) {
        left.count = 0;
        if !simulate {
            if let Some(tunnel) = access.tunnels().and_then(|t| t.get_mut(over)) {
                tunnel.flap(entry, true);
            }
        }
    }
    left
}

struct ChainHooks<'a, T, A> {
    controller: Pos,
    belt: Belt,
    chains: &'a mut BTreeMap<Pos, BeltChain<T>>,
    index: &'a HashMap<Pos, (Pos, i32)>,
    access: &'a mut A,
}

impl<T, A> ChainHooks<'_, T, A> {
    fn beyond(&self, positive: bool) -> Pos {
        let offset = if positive { self.belt.length } else { -1 };
        position_for_offset(self.controller, self.belt, offset)
    }

    fn processor_pos(&self, segment: i32) -> Pos {
        add(
            position_for_offset(self.controller, self.belt, segment),
            [0, 2, 0],
        )
    }
}

impl<T: Clone + PartialEq + SameItem, A: BeltAccess<T>> Hooks<T> for ChainHooks<'_, T, A> {
    fn ending(&mut self, positive: bool) -> Ending {
        let next = self.beyond(positive);
        if self.index.contains_key(&next) || self.access.accepts_input(next) {
            Ending::Insert
        } else if self
            .access
            .solid_side(next, self.belt.direction().opposite())
        {
            Ending::Blocked
        } else {
            Ending::Eject
        }
    }

    fn insert_transported_end(&mut self, item: &Transported<T>, from: Dir) -> Stack<T> {
        let next = self.beyond(self.belt.speed() > 0.0);
        insert_at(self.chains, self.index, self.access, next, item, from, false)
    }

    fn processor(&mut self, segment: i32) -> Option<bool> {
        Some(self.access.has_processor(self.processor_pos(segment)))
    }

    fn processing_blocked(&mut self, segment: i32) -> bool {
        self.access
            .processing_blocked(position_for_offset(self.controller, self.belt, segment))
    }

    fn received_update(&mut self, item: &mut Transported<T>, segment: i32) -> ProcessingUpdate<T> {
        let pos = self.processor_pos(segment);
        self.access.received(pos, item)
    }

    fn held_update(&mut self, item: &mut Transported<T>, segment: i32) -> ProcessingUpdate<T> {
        let pos = self.processor_pos(segment);
        self.access.held(pos, item)
    }

    fn tunnels(&mut self, item: &mut Transported<T>, next: f32, positive: bool) -> bool {
        self.pass_tunnels(item, next, positive)
    }

    /// `BeltCrusherInteractionHandler.checkForCrushers`
    fn crushers(&mut self, item: &mut Transported<T>, next: f32, positive: bool) -> bool {
        let movement = self.belt.direction();
        let step = if positive { 1 } else { -1 };
        let mut segment = (item.position.floor() as i32).clamp(0, self.belt.length - 1);
        while if positive {
            segment as f32 <= next
        } else {
            segment as f32 + 1.0 >= next
        } {
            let at = position_for_offset(self.controller, self.belt, segment);
            let entry = segment as f32 + 0.5 - 0.399 * step as f32;
            let past = entry + 0.799 * step as f32;
            let crossed = if positive {
                next > entry && next < past
            } else {
                next < entry && next > past
            };
            segment += step;
            // Nothing goes in before it is there, so ask with an empty stack first.
            let mut offer = item.stack.clone();
            if !crossed {
                offer.count = 0;
            }
            let Some(took) = self.access.feed_crusher(add(at, [0, 1, 0]), movement, &offer) else {
                continue;
            };
            if !crossed {
                return false;
            }
            item.position = entry;
            if took {
                item.stack.count = 0;
            }
            return true;
        }
        false
    }

    fn funnels(&mut self, item: &mut Transported<T>, next: f32, positive: bool) -> bool {
        let movement = self.belt.direction();
        let step = if positive { 1 } else { -1 };
        let mut segment = (item.position.floor() as i32).clamp(0, self.belt.length - 1);
        while if positive {
            segment as f32 <= next
        } else {
            segment as f32 + 1.0 >= next
        } {
            let above = add(
                position_for_offset(self.controller, self.belt, segment),
                [0, 1, 0],
            );
            let at = segment;
            segment += step;
            let Some(funnel) = self.access.belt_funnel(above) else {
                continue;
            };
            if funnel.facing == movement || funnel.belt == Some(Shape::Pushing) {
                continue;
            }
            let blocking = funnel.facing == movement.opposite();
            let mut entry = at as f32 + 0.5;
            if funnel.belt == Some(Shape::Extended) {
                entry -= 0.499 * step as f32;
            }
            let crossed = if positive { next > entry } else { next < entry };
            if !crossed {
                return false;
            }
            if blocking {
                item.position = entry;
            }
            if !funnel.powered && item.stack.count > 0 {
                if let Some(left) = self.access.feed_funnel(above, &item.stack) {
                    item.stack = left;
                }
            }
            if blocking {
                return true;
            }
        }
        false
    }
}

impl<T: Clone + PartialEq + SameItem, A: BeltAccess<T>> ChainHooks<'_, T, A> {
    fn tunnel(&mut self, segment: i32) -> Option<&mut crate::tunnels::Tunnel<T>> {
        let pos = position_for_offset(self.controller, self.belt, segment);
        self.access.tunnels()?.get_mut(above(pos))
    }

    /// `BeltTunnelInteractionHandler.flapTunnelsAndCheckIfStuck`.
    fn pass_tunnels(&mut self, item: &mut Transported<T>, next: f32, positive: bool) -> bool {
        let current = item.position as i32;
        let upcoming = if !positive && next == 0.0 { -1 } else { next as i32 };
        if current == upcoming {
            return false;
        }
        let movement = self.belt.direction();
        let entry = movement.opposite();
        let mut removed = false;
        let transferred = u64::from(item.stack.count);
        let flat = self.belt.slope == Slope::Horizontal;
        let mut junction = false;
        let over = above(position_for_offset(self.controller, self.belt, upcoming));
        let passes = crate::tunnels::passes(self.access, over, entry, &item.stack.payload);
        if let Some(tunnel) = self.tunnel(upcoming) {
            if tunnel.state.brass && !(passes && tunnel.has_room()) {
                item.position = current as f32 + if positive { 0.99 } else { 0.01 };
                return true;
            }
            if flat && tunnel.has_distribution() {
                if !tunnel.can_take_items() {
                    return true;
                }
                tunnel.set_stack(Some(item.stack.clone()), Some(entry));
                item.stack.count = 0;
                removed = true;
            }
            junction = flat
                && !tunnel.state.brass
                && tunnel.state.is_junction()
                && tunnel.state.axis == movement.axis();
        }
        if junction && item.stack.count > 1 {
            let belt = position_for_offset(self.controller, self.belt, upcoming);
            for side in crate::tunnels::HORIZONTAL {
                let open = side.axis() != movement.axis()
                    && self.tunnel(upcoming).is_some_and(|t| t.has_flap(side));
                let out = add(belt, side.vector());
                if !open || output(self.chains, self.index, self.access, out, side) != Output::Takes {
                    continue;
                }
                let one = Stack {
                    count: 1,
                    ..item.stack.clone()
                };
                let angle = self.access.random(360) as i32;
                let one = Transported::new(one, angle);
                if insert_at(self.chains, self.index, self.access, out, &one, side, false).count > 0 {
                    return true;
                }
                if let Some(tunnel) = self.tunnel(upcoming) {
                    tunnel.flap(side, false);
                }
                item.stack.count -= 1;
                if item.stack.count <= 1 {
                    break;
                }
            }
        }
        if flat {
            if let Some(tunnel) = self.tunnel(current) {
                tunnel.flap(movement, false);
            }
            if let Some(tunnel) = self.tunnel(upcoming) {
                tunnel.flap(entry, true);
            }
        }
        // `sendToGatherers`
        if let Some(tunnel) = self.tunnel(upcoming) {
            tunnel.passed[0] += transferred;
            tunnel.passed[1] += 1;
        }
        removed
    }
}

impl<T> From<TransportedResult<T>> for ProcessingUpdate<T> {
    fn from(conversion: TransportedResult<T>) -> Self {
        Self {
            decision: ProcessingResult::Hold,
            conversion: Some(conversion),
        }
    }
}

/// One tick of `BeltMovementHandler.transportEntity`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Carry {
    /// Collision-resolved moves, in order.
    pub moves: [[f64; 3]; 2],
    /// Applied when the entity is still over a belt after moving off a slope.
    pub past_slope_y: f64,
    pub direction: [f64; 3],
}

/// `walking` is whether a living entity is steering itself, which turns centring off.
pub fn carry(segment: BeltSegment, rpm: f32, pos: Pos, entity: [f64; 3], walking: bool) -> Option<Carry> {
    if !segment.slope.transports() || rpm.abs() < 1.0 || entity[1] - 0.25 < f64::from(pos[1]) {
        return None;
    }
    let axis = segment.facing.axis();
    let speed = f64::from(movement_speed(rpm));
    // The source derives this from the raw speed sign, then swaps up and down on the Z axis.
    let movement_facing = match (axis, rpm < 0.0) {
        (Axis::X, true) => Dir::East,
        (Axis::X, false) => Dir::West,
        (_, true) => Dir::South,
        (_, false) => Dir::North,
    };
    let (along, across) = if axis == Axis::X { (0, 2) } else { (2, 0) };
    let mut movement = [0.0; 3];
    movement[along] = if axis == Axis::X { -speed } else { speed };

    let off_centre = f64::from(pos[across]) + 0.5 - entity[across];
    if off_centre.abs() > 48.0 / 64.0 {
        return None;
    }

    let top = 13.0 / 16.0;
    let height = entity[1] - f64::from(pos[1]);
    let upward = segment.slope == Slope::Upward;
    let on_slope = segment.slope != Slope::Horizontal
        && match segment.part {
            Part::Middle | Part::Pulley => true,
            Part::End if upward => height < top,
            Part::Start if !upward => height < top,
            Part::Start | Part::End => height > top,
        };
    let same = movement_facing == segment.facing;
    let mut down = on_slope && segment.slope == if same { Slope::Downward } else { Slope::Upward };
    let mut up = on_slope && segment.slope == if same { Slope::Upward } else { Slope::Downward };
    if axis == Axis::Z {
        std::mem::swap(&mut up, &mut down);
    }
    let rise = movement[along].abs();
    if up {
        movement[1] += rise;
    }
    if down {
        movement[1] -= rise;
    }
    let direction = movement;
    if !walking {
        movement[across] += off_centre * speed.abs().min(0.1) * 4.0;
    }
    let flat = [movement[0], 0.0, movement[2]];
    let moves = if up {
        [[0.0, -movement[1].abs().max(0.13), 0.0], flat]
    } else if down {
        [flat, [0.0, movement[1], 0.0]]
    } else {
        [movement, [0.0; 3]]
    };
    Some(Carry {
        moves,
        past_slope_y: if on_slope && !down { movement[1] } else { 0.0 },
        direction,
    })
}

/// `BeltVisual.setup`: the segment rotation, in degrees, applied as `Rx * Ry * Rz`.
pub fn visual_rotation(segment: BeltSegment) -> [f32; 3] {
    let diagonal = segment.diagonal();
    let sideways = segment.slope == Slope::Sideways;
    let vertical = segment.slope == Slope::Vertical;
    let downward = segment.slope == Slope::Downward;
    let along_x = segment.facing.axis() == Axis::X;
    let on = |b: bool, v: f32| if b { v } else { 0.0 };
    let y_rot = match segment.facing {
        Dir::West => 90.0,
        Dir::North => 180.0,
        Dir::East => 270.0,
        _ => 0.0,
    };
    [
        on(!diagonal && segment.slope != Slope::Horizontal, 90.0)
            + on(downward, 180.0)
            + on(sideways, 90.0)
            + on(vertical && !along_x, 180.0),
        y_rot
            + on((diagonal ^ along_x) && !downward, 180.0)
            + on(sideways && !along_x, 180.0)
            + on(vertical && along_x, 90.0),
        on(sideways, 90.0) + on(vertical && along_x, 90.0),
    ]
}

/// `BeltVisual.setup` and Flywheel's scrolling shader: how far through its texture loop the belt
/// is, `0..1`.
pub fn visual_scroll(segment: BeltSegment, rpm: f32, bottom: bool, ticks: f64) -> f32 {
    let diagonal = segment.diagonal();
    let along_x = segment.facing.axis() == Axis::X;
    let mut speed = rpm;
    if (!positive(segment.facing) ^ (segment.slope == Slope::Upward))
        ^ ((along_x && !diagonal) || (!along_x && diagonal))
    {
        speed = -speed;
    }
    if segment.slope == Slope::Sideways && matches!(segment.facing, Dir::South | Dir::West)
        || segment.slope == Slope::Vertical && segment.facing == Dir::East
    {
        speed = -speed;
    }
    let offset = if bottom { 0.5 } else { 0.0 };
    (f64::from(speed) / (31.5 * 16.0) * ticks + offset).rem_euclid(1.0) as f32
}

#[cfg(test)]
#[path = "belts_tests.rs"]
mod tests;
