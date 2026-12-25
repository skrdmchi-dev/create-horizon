//! The Hose Pulley as Create runs it: `HosePulleyBlockEntity`, `HosePulleyFluidHandler`,
//! `FluidDrainingBehaviour` and `FluidFillingBehaviour`.
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashSet, VecDeque};

use crate::engine::placement::Direction as Dir;
use crate::tunnels::add;

pub type Pos = [i32; 3];

pub const ID: &str = "create:hose_pulley";
pub const CAPACITY: u32 = 1500;
/// `CFluids`: how far the hose reaches, and how many blocks make a body of fluid bottomless.
const RANGE: i32 = 128;
const THRESHOLD: usize = 10_000;
const SEARCHED_PER_TICK: usize = 1024;
/// `validationTimer`
const REVALIDATE: i32 = 160;

/// The only fluids that are blocks here, both in `create:bottomless/allow`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Liquid {
    Water,
    Lava,
}

impl Liquid {
    pub fn of(id: &str) -> Option<Self> {
        match id {
            "minecraft:water" => Some(Self::Water),
            "minecraft:lava" => Some(Self::Lava),
            _ => None,
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Water => "minecraft:water",
            Self::Lava => "minecraft:lava",
        }
    }
}

/// What a hose sees of a block.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cell {
    pub fluid: Option<Liquid>,
    /// A flowing fluid, not a source.
    pub flowing: bool,
    /// `LiquidBlock`
    pub liquid: bool,
    /// Has a `waterlogged` property.
    pub loggable: bool,
    /// Holds a fluid of its own and nothing collides with it, like kelp.
    pub plant: bool,
    /// `canBeReplaced`
    pub replaceable: bool,
    /// `canBeReplacedByFluid`
    pub floodable: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pull {
    None,
    Source,
    Flowing,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Space {
    Fillable,
    Filled,
    Blocking,
}

impl Cell {
    /// `canPullFluidsFrom`
    fn pull(self) -> Pull {
        if self.loggable && self.fluid.is_some() {
            Pull::Source
        } else if self.liquid {
            if self.flowing { Pull::Flowing } else { Pull::Source }
        } else if self.plant {
            Pull::Source
        } else {
            Pull::None
        }
    }

    /// `getAtPos`
    fn space(self, fill: Liquid) -> Space {
        let same = |full| if full { Space::Filled } else { Space::Blocking };
        if self.loggable {
            return match fill {
                Liquid::Water if self.fluid.is_some() => Space::Filled,
                Liquid::Water => Space::Fillable,
                Liquid::Lava => Space::Blocking,
            };
        }
        if self.liquid {
            return if self.flowing { Space::Fillable } else { same(self.fluid == Some(fill)) };
        }
        if self.plant {
            return same(self.fluid == Some(fill));
        }
        if self.floodable { Space::Fillable } else { Space::Blocking }
    }
}

/// The world around a hose.
pub trait Waters {
    /// None where the world isn't loaded.
    fn cell(&mut self, pos: Pos) -> Option<Cell>;
    /// Takes the fluid out of a block. `silent` for one that only flows there.
    fn empty(&mut self, pos: Pos, silent: bool);
    fn flood(&mut self, pos: Pos, fluid: Liquid);
    /// `playEffect`
    fn effect(&mut self, pos: Pos, fluid: Liquid, picked_up: bool);
    fn fizz(&mut self, pos: Pos);
    /// `scheduleUpdatesInAffectedArea`: fluid in there flows again.
    fn wake(&mut self, low: Pos, high: Pos);
    /// Whether the dimension boils water away.
    fn ultra_warm(&self) -> bool;
}

/// A block to work on. The greatest comes first when draining, the least when filling: height,
/// steps from the hose, then the straight distance.
type Entry = (i32, i32, i32, Pos);

fn entry(root: Pos, pos: Pos, steps: i32) -> Entry {
    (pos[1], steps, distance(root, pos), pos)
}

fn distance(a: Pos, b: Pos) -> i32 {
    (0..3).map(|i| (a[i] - b[i]).pow(2)).sum()
}

type Area = Option<(Pos, Pos)>;

fn grow(area: &mut Area, pos: Pos) {
    let (low, high) = area.get_or_insert((pos, pos));
    for i in 0..3 {
        low[i] = low[i].min(pos[i]);
        high[i] = high[i].max(pos[i]);
    }
}

fn wake(area: &mut Area, world: &mut impl Waters) {
    if let Some((low, high)) = area.take() {
        world.wake(low.map(|v| v - 1), high.map(|v| v + 1));
    }
}

struct NotLoaded;

/// `FluidManipulationBehaviour.search`: one tick of it.
fn search(
    world: &mut impl Waters,
    root: Pos,
    fluid: &mut Option<Liquid>,
    frontier: &mut VecDeque<(Pos, i32)>,
    visited: &mut HashSet<Pos>,
    downward: bool,
    mut found: impl FnMut(Pos, i32),
) -> Result<(), NotLoaded> {
    for _ in 0..SEARCHED_PER_TICK {
        if fluid.is_some() && visited.len() > THRESHOLD {
            break;
        }
        let Some((pos, steps)) = frontier.pop_front() else { break };
        if !visited.insert(pos) {
            continue;
        }
        let Some(current) = world.cell(pos).ok_or(NotLoaded)?.fluid else { continue };
        if *fluid.get_or_insert(current) != current {
            continue;
        }
        found(pos, steps);
        for side in Dir::ALL {
            if side == Dir::Down && !downward {
                continue;
            }
            let next = add(pos, side.vector());
            let cell = world.cell(next).ok_or(NotLoaded)?;
            if cell.fluid.is_none() || visited.contains(&next) || distance(root, next) > RANGE * RANGE {
                continue;
            }
            if cell.flowing && side == Dir::Up && (next[0], next[2]) != (root[0], root[2]) {
                continue;
            }
            frontier.push_back((next, steps + 1));
        }
    }
    Ok(())
}

/// `FluidDrainingBehaviour`
#[derive(Clone, Debug, Default)]
pub struct Drainer {
    pub root: Option<Pos>,
    pub area: Area,
    pub infinite: bool,
    fluid: Option<Liquid>,
    counterpart: bool,
    valid: bool,
    revalidate_in: i32,
    frontier: VecDeque<(Pos, i32)>,
    visited: HashSet<Pos>,
    queue: BinaryHeap<Entry>,
    set: HashSet<Pos>,
    check_frontier: VecDeque<(Pos, i32)>,
    check_visited: HashSet<Pos>,
    check_set: HashSet<Pos>,
}

impl Drainer {
    /// `read`: goes on where it was.
    pub fn restore(root: Option<Pos>, area: Area, infinite: bool) -> Self {
        let mut new = Self { root, area, infinite, revalidate_in: REVALIDATE, ..Self::default() };
        if let (Some(root), Some(_)) = (root, area) {
            new.frontier.push_back((root, 0));
        }
        new
    }

    pub fn reset(&mut self, world: &mut impl Waters) {
        wake(&mut self.area, world);
        *self = Self {
            valid: self.valid,
            counterpart: self.counterpart,
            revalidate_in: REVALIDATE,
            ..Self::default()
        };
    }

    fn rebuild(&mut self, world: &mut impl Waters, root: Pos) {
        self.reset(world);
        self.root = Some(root);
        self.area = Some((root, root));
        if self.valid {
            self.frontier.push_back((root, 0));
        }
    }

    fn soft_reset(&mut self, root: Pos) {
        self.queue.clear();
        self.set.clear();
        self.check_set.clear();
        self.check_frontier.clear();
        self.check_visited.clear();
        self.visited.clear();
        self.infinite = false;
        self.revalidate_in = REVALIDATE;
        self.frontier.push_back((root, 0));
    }

    /// `checkValid`: whether there is a source at the end of the hose, or up a fall from there.
    fn check_valid(world: &mut impl Waters, root: Pos, pulley: Pos) -> bool {
        if root == pulley {
            return false;
        }
        let mut at = root;
        for _ in 0..1000 {
            match world.cell(at).unwrap_or_default().pull() {
                Pull::Source => return true,
                Pull::None => return false,
                Pull::Flowing => {}
            }
            let source = |d: Dir| world.cell(add(at, d.vector())).unwrap_or_default().pull() == Pull::Source;
            if Dir::ALL.into_iter().any(source) {
                return true;
            }
            at[1] += 1;
        }
        false
    }

    /// The last block of the queue is gone: it starts over.
    fn finish(&mut self, world: &mut impl Waters, pulley: Pos) {
        if let Some(root) = self.root {
            self.valid = Self::check_valid(world, root, pulley);
        }
        self.reset(world);
    }

    fn pull_next(&mut self, world: &mut impl Waters, root: Pos, pulley: Pos, simulate: bool) -> bool {
        if !self.frontier.is_empty() {
            return false;
        }
        if self.root != Some(root) {
            self.rebuild(world, root);
            return false;
        }
        if std::mem::take(&mut self.counterpart) {
            self.soft_reset(root);
            return false;
        }
        self.area.get_or_insert((root, root));
        if !self.queue.is_empty() && !self.valid {
            self.rebuild(world, root);
            return false;
        }
        if self.check_frontier.is_empty() && !self.queue.is_empty() && !simulate && self.revalidate_in == 0 {
            // `revalidate`
            self.check_visited.clear();
            self.check_set.clear();
            self.check_frontier.push_back((root, 0));
            self.revalidate_in = REVALIDATE;
        }
        if self.infinite {
            // `getDrainableFluid` asks through here too, and makes itself heard in Create as well.
            if let Some(fluid) = self.fluid {
                world.effect(root, fluid, true);
            }
            return true;
        }
        while let Some(&(.., pos)) = self.queue.peek() {
            let cell = world.cell(pos).unwrap_or_default();
            if cell.liquid && cell.flowing {
                grow(&mut self.area, pos);
                world.empty(pos, true);
                self.queue.pop();
                if self.queue.is_empty() {
                    self.finish(world, pulley);
                }
                continue;
            }
            let there = cell.fluid.filter(|_| cell.pull() == Pull::Source);
            let Some(fluid) = there.filter(|&f| *self.fluid.get_or_insert(f) == f) else {
                self.queue.pop();
                if self.queue.is_empty() {
                    self.finish(world, pulley);
                }
                continue;
            };
            if simulate {
                return true;
            }
            world.effect(pos, fluid, true);
            world.empty(pos, false);
            grow(&mut self.area, pos);
            self.queue.pop();
            if self.queue.is_empty() {
                self.finish(world, pulley);
            } else if !self.set.contains(&pos) {
                self.reset(world);
            }
            return true;
        }
        if self.root.is_some() && self.valid {
            self.rebuild(world, root);
        }
        false
    }

    /// `getDrainableFluid`
    fn drainable(&mut self, world: &mut impl Waters, root: Pos, pulley: Pos) -> Option<Liquid> {
        let fluid = self.fluid.filter(|_| self.frontier.is_empty())?;
        self.pull_next(world, root, pulley, true).then_some(fluid)
    }

    fn tick(&mut self, world: &mut impl Waters, pulley: Pos) {
        let Some(root) = self.root else { return };
        self.valid = Self::check_valid(world, root, pulley);
        if !self.frontier.is_empty() {
            self.continue_search(world, root);
        } else if !self.check_frontier.is_empty() {
            self.continue_validation(world, root);
        } else if self.revalidate_in > 0 {
            self.revalidate_in -= 1;
        }
    }

    fn continue_search(&mut self, world: &mut impl Waters, root: Pos) {
        let (queue, set) = (&mut self.queue, &mut self.set);
        let found = |pos, steps| {
            queue.push(entry(root, pos, steps));
            set.insert(pos);
        };
        if search(world, root, &mut self.fluid, &mut self.frontier, &mut self.visited, false, found).is_err() {
            self.frontier.clear();
            self.visited.clear();
        }
        if self.visited.len() >= THRESHOLD && self.fluid.is_some() {
            if let Some(&(.., first)) = self.queue.peek() {
                self.infinite = true;
                self.frontier.clear();
                self.visited.clear();
                self.queue.clear();
                self.queue.push(entry(root, first, 0));
                return;
            }
        }
        if self.frontier.is_empty() {
            self.visited.clear();
        }
    }

    fn continue_validation(&mut self, world: &mut impl Waters, root: Pos) {
        let set = &mut self.check_set;
        let mut fluid = self.fluid;
        let found = |pos, _| {
            set.insert(pos);
        };
        if search(world, root, &mut fluid, &mut self.check_frontier, &mut self.check_visited, false, found).is_err() {
            self.check_frontier.clear();
            self.check_visited.clear();
            self.revalidate_in = REVALIDATE * 2;
            return;
        }
        if self.check_visited.len() >= THRESHOLD && self.fluid.is_some() {
            if !self.infinite {
                self.reset(world);
            }
            self.check_frontier.clear();
            self.revalidate_in = REVALIDATE * 2;
            return;
        }
        if !self.check_frontier.is_empty() {
            return;
        }
        if self.infinite {
            self.reset(world);
            return;
        }
        self.set = std::mem::take(&mut self.check_set);
        self.check_visited.clear();
    }
}

/// `FluidFillingBehaviour`
#[derive(Clone, Debug, Default)]
pub struct Filler {
    pub root: Option<Pos>,
    pub area: Area,
    pub infinite: bool,
    counterpart: bool,
    revalidate_in: i32,
    visited: HashSet<Pos>,
    queue: BinaryHeap<Reverse<Entry>>,
    check_frontier: VecDeque<(Pos, i32)>,
    check_visited: HashSet<Pos>,
}

impl Filler {
    fn new() -> Self {
        Self { revalidate_in: 1, ..Self::default() }
    }

    pub fn restore(root: Option<Pos>, area: Area, infinite: bool) -> Self {
        Self { root, area, infinite, ..Self::new() }
    }

    pub fn reset(&mut self, world: &mut impl Waters) {
        wake(&mut self.area, world);
        *self = Self {
            root: self.root,
            counterpart: self.counterpart,
            revalidate_in: REVALIDATE,
            ..Self::default()
        };
    }

    fn soft_reset(&mut self, root: Pos) {
        self.visited.clear();
        self.queue.clear();
        self.queue.push(Reverse(entry(root, root, 0)));
        self.infinite = false;
        self.revalidate_in = REVALIDATE;
    }

    fn tick(&mut self, world: &mut impl Waters) {
        if let Some(root) = self.root.filter(|_| !self.check_frontier.is_empty())
            && let Some(fluid) = world.cell(root).unwrap_or_default().fluid
        {
            self.continue_validation(world, root, fluid);
        }
        if self.revalidate_in > 0 {
            self.revalidate_in -= 1;
        }
    }

    fn continue_validation(&mut self, world: &mut impl Waters, root: Pos, fluid: Liquid) {
        let (frontier, visited) = (&mut self.check_frontier, &mut self.check_visited);
        if search(world, root, &mut Some(fluid), frontier, visited, true, |_, _| {}).is_err() {
            frontier.clear();
            visited.clear();
            self.revalidate_in = REVALIDATE * 2;
            return;
        }
        if visited.len() >= THRESHOLD {
            if !self.infinite {
                self.reset(world);
                self.infinite = true;
            }
            self.check_frontier.clear();
            self.revalidate_in = REVALIDATE * 2;
        } else if self.check_frontier.is_empty() {
            if self.infinite {
                self.reset(world);
            } else {
                self.check_visited.clear();
            }
        }
    }

    fn deposit(&mut self, world: &mut impl Waters, fluid: Liquid, root: Pos, simulate: bool) -> bool {
        if self.root != Some(root) {
            self.reset(world);
            self.root = Some(root);
            self.queue.push(Reverse(entry(root, root, 0)));
            self.area = Some((root, root));
            return false;
        }
        if std::mem::take(&mut self.counterpart) {
            self.soft_reset(root);
            return false;
        }
        self.area.get_or_insert((root, root));
        if self.revalidate_in == 0 {
            self.check_visited.clear();
            self.check_frontier.clear();
            self.check_frontier.push_back((root, 0));
            self.soft_reset(root);
        }
        let evaporates = fluid == Liquid::Water && world.ultra_warm();
        if self.infinite || evaporates {
            if !evaporates && world.cell(root).unwrap_or_default().fluid != Some(fluid) {
                return false;
            }
            if !simulate {
                world.effect(root, fluid, false);
                if evaporates {
                    world.fizz(root);
                }
            }
            return true;
        }
        for _ in 0..SEARCHED_PER_TICK {
            let Some(&Reverse((_, steps, _, pos))) = self.queue.peek() else { break };
            if self.visited.contains(&pos) {
                self.queue.pop();
                continue;
            }
            if !simulate {
                self.visited.insert(pos);
            }
            if self.visited.len() >= THRESHOLD {
                self.infinite = true;
                self.visited.clear();
                self.queue.clear();
                return false;
            }
            let space = world.cell(pos).unwrap_or_default().space(fluid);
            if space == Space::Blocking {
                // It stays in the queue until it counts as visited.
                if simulate {
                    break;
                }
                continue;
            }
            let fills = space == Space::Fillable;
            if fills && simulate {
                return true;
            }
            if fills {
                world.effect(pos, fluid, false);
                world.flood(pos, fluid);
                grow(&mut self.area, pos);
            }
            self.visited.insert(pos);
            self.queue.pop();
            for side in Dir::ALL.into_iter().filter(|&d| d != Dir::Up) {
                let next = add(pos, side.vector());
                if self.visited.contains(&next) || distance(root, next) > RANGE * RANGE {
                    continue;
                }
                if world.cell(next).unwrap_or_default().space(fluid) != Space::Blocking {
                    self.queue.push(Reverse(entry(root, next, steps + 1)));
                }
            }
            if fills {
                return true;
            }
        }
        false
    }
}

#[derive(Clone, Debug)]
pub struct Hose {
    /// How far it hangs down, and that a tick ago.
    pub offset: f32,
    pub previous: f32,
    pub moving: bool,
    pub tank: Option<(String, u32)>,
    pub drainer: Drainer,
    pub filler: Filler,
    /// As last told to the client: the goggles' hint.
    pub infinite: bool,
    pub speed: f32,
    pub lazy: u8,
}

impl Default for Hose {
    fn default() -> Self {
        Self {
            offset: 0.0,
            previous: 0.0,
            moving: true,
            tank: None,
            drainer: Drainer { revalidate_in: REVALIDATE, ..Drainer::default() },
            filler: Filler::new(),
            infinite: false,
            speed: 0.0,
            lazy: 0,
        }
    }
}

fn below(pos: Pos, by: f32) -> Pos {
    [pos[0], pos[1] - by.ceil() as i32, pos[2]]
}

impl Hose {
    pub fn amount(&self) -> u32 {
        self.tank.as_ref().map_or(0, |t| t.1)
    }

    /// `getInterpolatedOffset`
    pub fn shown(&self, partial: f32) -> f32 {
        (self.previous + (self.offset - self.previous) * partial).max(3.0 / 16.0)
    }

    fn reset(&mut self, world: &mut impl Waters) {
        self.drainer.reset(world);
        self.filler.reset(world);
    }

    /// `destroy`
    pub fn removed(&mut self, world: &mut impl Waters) {
        self.reset(world);
    }

    fn free(world: &mut impl Waters, pos: Pos) -> bool {
        world.cell(pos).is_some_and(|c| c.replaceable)
    }

    /// `onSpeedChanged`, then `tick` and, every tenth tick, `lazyTick`.
    pub fn tick(&mut self, world: &mut impl Waters, pos: Pos, rpm: f32) {
        // `convertToLinear`
        let linear = rpm / 512.0;
        self.previous = self.offset;
        if self.speed != rpm {
            self.speed = rpm;
            self.moving = rpm != 0.0;
            if rpm == 0.0 {
                self.offset = (self.offset + 0.5).floor();
            }
            let next = self.offset + linear;
            self.moving &= next >= 0.0 && Self::free(world, below(pos, next));
            if self.moving {
                self.reset(world);
            }
        }
        self.drainer.tick(world, pos);
        self.filler.tick(world);
        let mut next = self.offset + linear;
        if next < 0.0 {
            next = 0.0;
            self.moving = false;
        }
        if !Self::free(world, below(pos, next)) && below(pos, next) != pos {
            next = next.trunc();
            self.moving = false;
        }
        self.moving &= rpm != 0.0;
        self.offset = next;

        self.lazy += 1;
        if self.lazy < 10 {
            return;
        }
        self.lazy = 0;
        if self.moving {
            return;
        }
        if linear > 0.0 && Self::free(world, below(pos, self.offset + linear)) {
            self.moving = true;
            self.reset(world);
            return;
        }
        self.infinite = self.filler.infinite || self.drainer.infinite;
    }

    /// `getFluidInTank`
    pub fn contents(&mut self, world: &mut impl Waters, pos: Pos) -> Option<(String, u32)> {
        if self.amount() > 0 {
            return self.tank.clone();
        }
        let root = below(pos, self.offset);
        self.drainer.drainable(world, root, pos).map(|f| (f.id().to_owned(), 1000))
    }

    fn fill_tank(&mut self, fluid: &str, amount: u32, simulate: bool) -> u32 {
        let there = self.amount();
        let amount = amount.min(CAPACITY.saturating_sub(there));
        if !simulate && amount > 0 {
            self.tank = Some((fluid.to_owned(), there + amount));
        }
        amount
    }

    fn drain_tank(&mut self, amount: u32, simulate: bool) -> Option<(String, u32)> {
        let (fluid, there) = self.tank.as_mut()?;
        let out = (fluid.clone(), amount.min(*there));
        if !simulate {
            *there -= out.1;
            if *there == 0 {
                self.tank = None;
            }
        }
        (out.1 > 0).then_some(out)
    }

    /// `HosePulleyFluidHandler.fill`
    pub fn fill(&mut self, world: &mut impl Waters, pos: Pos, fluid: &str, amount: u32, simulate: bool) -> u32 {
        if amount == 0 || self.tank.as_ref().is_some_and(|t| t.0 != fluid) {
            return 0;
        }
        let Some(liquid) = Liquid::of(fluid) else { return 0 };
        let mut left = amount as i32;
        let mut deposited = 0;
        if !self.moving
            && amount + self.amount() >= 1000
            && self.filler.deposit(world, liquid, below(pos, self.offset), simulate)
        {
            self.drainer.counterpart = true;
            left -= 1000;
            deposited = 1000;
        }
        if left <= 0 {
            if !simulate {
                self.drain_tank(left.unsigned_abs(), false);
            }
            return amount;
        }
        let kept = self.fill_tank(fluid, left as u32, simulate);
        if simulate { kept } else { kept + deposited }
    }

    /// `HosePulleyFluidHandler.drainInternal`
    pub fn drain(
        &mut self,
        world: &mut impl Waters,
        pos: Pos,
        wanted: Option<&str>,
        amount: u32,
        simulate: bool,
    ) -> Option<(String, u32)> {
        if wanted.is_some_and(|w| self.tank.as_ref().is_some_and(|t| t.0 != w)) {
            return None;
        }
        if self.amount() >= 1000 {
            return self.drain_tank(amount, simulate);
        }
        let root = below(pos, self.offset);
        let fluid = self.drainer.drainable(world, root, pos);
        if self.moving || !self.drainer.pull_next(world, root, pos, simulate) {
            return self.drain_tank(amount, simulate);
        }
        self.filler.counterpart = true;
        let Some(fluid) = fluid.map(Liquid::id).filter(|f| self.tank.as_ref().is_none_or(|t| t.0 == *f)) else {
            return self.drain_tank(amount, simulate);
        };
        if wanted.is_some_and(|w| w != fluid) {
            return None;
        }
        let available = 1000 + self.amount();
        let drained = amount.min(available);
        if !simulate {
            self.tank = (available > drained).then(|| (fluid.to_owned(), available - drained));
        }
        (drained > 0).then(|| (fluid.to_owned(), drained))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    #[derive(Default)]
    struct World {
        cells: HashMap<Pos, Cell>,
        /// Everything else.
        rest: Cell,
        warm: bool,
        woken: usize,
        fizzes: usize,
    }

    const AIR: Cell = Cell {
        fluid: None,
        flowing: false,
        liquid: false,
        loggable: false,
        plant: false,
        replaceable: true,
        floodable: true,
    };
    const STONE: Cell = Cell { replaceable: false, floodable: false, ..AIR };
    const WATER: Cell = Cell { fluid: Some(Liquid::Water), liquid: true, ..AIR };
    const PULLEY: Pos = [0, 10, 0];

    impl World {
        fn fill(&mut self, low: Pos, high: Pos, cell: Cell) {
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for z in low[2]..=high[2] {
                        self.cells.insert([x, y, z], cell);
                    }
                }
            }
        }

        /// A stone world with a shaft for the hose down to a basin of 3x2x3 blocks at y 2 and 3.
        fn basin(inside: Cell) -> Self {
            let mut w = World { rest: STONE, ..World::default() };
            w.fill([0, 4, 0], PULLEY, AIR);
            w.fill([-1, 2, -1], [1, 3, 1], inside);
            w
        }

        fn sources(&self) -> usize {
            self.cells.values().filter(|c| c.pull() == Pull::Source).count()
        }
    }

    impl Waters for World {
        fn cell(&mut self, pos: Pos) -> Option<Cell> {
            Some(self.cells.get(&pos).copied().unwrap_or(self.rest))
        }
        fn empty(&mut self, pos: Pos, _: bool) {
            let cell = self.cells.get_mut(&pos).unwrap();
            *cell = if cell.loggable { Cell { fluid: None, ..*cell } } else { AIR };
        }
        fn flood(&mut self, pos: Pos, fluid: Liquid) {
            let cell = self.cells.entry(pos).or_insert(AIR);
            *cell = if cell.loggable { Cell { fluid: Some(fluid), ..*cell } } else { Cell { fluid: Some(fluid), ..WATER } };
        }
        fn effect(&mut self, _: Pos, _: Liquid, _: bool) {}
        fn fizz(&mut self, _: Pos) {
            self.fizzes += 1;
        }
        fn wake(&mut self, _: Pos, _: Pos) {
            self.woken += 1;
        }
        fn ultra_warm(&self) -> bool {
            self.warm
        }
    }

    /// A hose let down as far as it goes, then stopped.
    fn lowered(w: &mut World) -> Hose {
        let mut hose = Hose::default();
        for _ in 0..200 {
            hose.tick(w, PULLEY, 64.0);
        }
        hose.tick(w, PULLEY, 0.0);
        hose
    }

    #[test]
    fn it_goes_down_to_the_first_block_and_back_up() {
        let mut w = World::basin(AIR);
        let mut hose = Hose::default();
        hose.tick(&mut w, PULLEY, 64.0);
        assert_eq!((hose.offset, hose.moving), (0.125, true));
        let mut hose = lowered(&mut w);
        assert_eq!((hose.offset, hose.moving), (8.0, false));
        for _ in 0..80 {
            hose.tick(&mut w, PULLEY, -64.0);
        }
        assert_eq!((hose.offset, hose.moving), (0.0, false));
    }

    #[test]
    fn a_pool_is_emptied_from_the_top_and_leaves_what_is_below_the_hose() {
        let mut w = World::basin(WATER);
        // Stops in the upper layer.
        let mut hose = Hose { offset: 7.0, moving: false, ..Hose::default() };
        let mut got = 0;
        for _ in 0..400 {
            hose.tick(&mut w, PULLEY, 0.0);
            got += hose.drain(&mut w, PULLEY, None, 128, false).map_or(0, |f| f.1);
        }
        assert_eq!(got, 9000);
        assert_eq!(w.sources(), 9);
        assert!(w.woken > 0);

        let mut w = World::basin(WATER);
        let mut hose = lowered(&mut w);
        let mut layers = Vec::new();
        for _ in 0..600 {
            hose.tick(&mut w, PULLEY, 0.0);
            hose.drain(&mut w, PULLEY, None, 128, false);
            layers.push((w.cells.values().filter(|c| c.liquid).count(), w.cells[&[1, 3, 1]].liquid));
        }
        assert_eq!(w.sources(), 0);
        // The upper layer went first.
        assert!(layers.iter().all(|&(n, upper)| n >= 9 || !upper));
    }

    #[test]
    fn nothing_comes_while_it_moves_and_only_the_wanted_fluid() {
        let mut w = World::basin(WATER);
        let mut hose = lowered(&mut w);
        for _ in 0..5 {
            hose.tick(&mut w, PULLEY, 0.0);
            assert_eq!(hose.drain(&mut w, PULLEY, Some("minecraft:lava"), 100, true), None);
        }
        assert_eq!(hose.contents(&mut w, PULLEY), Some(("minecraft:water".into(), 1000)));
        assert_eq!(w.sources(), 18);
        hose.moving = true;
        assert_eq!(hose.drain(&mut w, PULLEY, None, 100, false), None);
    }

    #[test]
    fn it_fills_from_the_bottom_and_stops_when_full() {
        let mut w = World::basin(AIR);
        let mut hose = Hose { offset: 7.0, moving: false, ..Hose::default() };
        let mut given = 0;
        let mut lower_first = true;
        for _ in 0..600 {
            hose.tick(&mut w, PULLEY, 0.0);
            given += hose.fill(&mut w, PULLEY, "minecraft:water", 128, false);
            let upper = w.cells.iter().filter(|(p, c)| p[1] == 3 && c.liquid).count();
            let lower = w.cells.iter().filter(|(p, c)| p[1] == 2 && c.liquid).count();
            lower_first &= upper <= 1 || lower == 9;
        }
        assert_eq!(w.sources(), 18);
        assert_eq!(given, 18_000 + hose.amount());
        assert!(lower_first);
        assert_eq!(hose.fill(&mut w, PULLEY, "minecraft:lava", 100, false), 0);
        assert_eq!(hose.fill(&mut w, PULLEY, "create:honey", 100, false), 0);
    }

    #[test]
    fn waterlogged_blocks_take_and_give_water_only() {
        let logged = Cell { loggable: true, floodable: false, replaceable: false, ..AIR };
        assert_eq!(logged.space(Liquid::Water), Space::Fillable);
        assert_eq!(logged.space(Liquid::Lava), Space::Blocking);
        let full = Cell { fluid: Some(Liquid::Water), ..logged };
        assert_eq!((full.space(Liquid::Water), full.pull()), (Space::Filled, Pull::Source));
        assert_eq!(WATER.space(Liquid::Lava), Space::Blocking);
        assert_eq!(Cell { flowing: true, ..WATER }.space(Liquid::Lava), Space::Fillable);
    }

    #[test]
    fn a_great_lake_is_bottomless_both_ways() {
        let mut w = World { rest: STONE, ..World::default() };
        w.fill([0, 4, 0], PULLEY, AIR);
        w.fill([-55, 3, -55], [55, 3, 55], WATER);
        let mut hose = lowered(&mut w);
        assert_eq!(hose.offset, 7.0);
        let before = w.sources();
        let mut got = 0;
        for _ in 0..100 {
            hose.tick(&mut w, PULLEY, 0.0);
            got += hose.drain(&mut w, PULLEY, None, 1000, false).map_or(0, |f| f.1);
        }
        assert!(hose.infinite && got > 50_000);
        assert_eq!(w.sources(), before);
        let mut taken = 0;
        for _ in 0..400 {
            hose.tick(&mut w, PULLEY, 0.0);
            taken += hose.fill(&mut w, PULLEY, "minecraft:water", 1000, false);
        }
        assert!(hose.filler.infinite && taken > 50_000);
        assert_eq!(w.sources(), before);
    }

    #[test]
    fn water_boils_away_where_it_is_too_warm() {
        let mut w = World { warm: true, ..World::basin(AIR) };
        let mut hose = lowered(&mut w);
        for _ in 0..40 {
            hose.tick(&mut w, PULLEY, 0.0);
            hose.fill(&mut w, PULLEY, "minecraft:water", 500, false);
        }
        assert!(w.fizzes > 5);
        assert_eq!(w.sources(), 0);
    }
}
