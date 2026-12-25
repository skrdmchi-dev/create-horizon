//! Item Vaults: blocks that join into one storage up to 3x3x9, as `ConnectivityHandler` and
//! `ItemVaultBlockEntity` do. Every block keeps its own 20 slots, so a broken vault loses only
//! what the broken block held.
use std::collections::{BTreeSet, HashMap};

use crate::engine::item_vault::{LENGTH_MULTIPLIER, MAX_RADIUS, SLOTS_PER_BLOCK};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::transport::Stack;

pub const ID: &str = "create:item_vault";

/// One block of a vault. `radius` and `length` only count on the controller.
#[derive(Clone, Debug)]
pub struct Part<T> {
    pub axis: Axis,
    pub controller: Option<Pos>,
    pub radius: i32,
    pub length: i32,
    /// `updateConnectivity`: joins its neighbours on the next tick.
    pub update: bool,
    pub slots: Vec<Option<Stack<T>>>,
}

impl<T> Part<T> {
    pub fn new(axis: Axis) -> Self {
        Self {
            axis,
            controller: None,
            radius: 1,
            length: 1,
            update: true,
            slots: (0..SLOTS_PER_BLOCK).map(|_| None).collect(),
        }
    }
}

/// Where a block sits along one direction of its vault.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Single,
    Start,
    Middle,
    End,
}

impl Place {
    fn of(at: i32, size: i32) -> Self {
        match at {
            _ if size <= 1 => Self::Single,
            0 => Self::Start,
            _ if at == size - 1 => Self::End,
            _ => Self::Middle,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Single => "single",
            Self::Start => "start",
            Self::Middle => "middle",
            Self::End => "end",
        }
    }
}

/// What a block looks like: its state's properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub axis: Axis,
    pub large: bool,
    pub across: Place,
    pub height: Place,
    pub length: Place,
}

impl Look {
    pub fn state_string(self) -> String {
        format!(
            "{ID}[across={},axis={},height={},large={},length={}]",
            self.across.name(),
            self.axis.name(),
            self.height.name(),
            self.large,
            self.length.name(),
        )
    }
}

/// The horizontal axis of a vault's block state.
pub fn axis_of(state: &str) -> Option<Axis> {
    let props = state.strip_prefix(ID)?.strip_prefix('[')?.strip_suffix(']')?;
    props.split(',').find_map(|p| match p {
        "axis=x" => Some(Axis::X),
        "axis=z" => Some(Axis::Z),
        _ => None,
    })
}

/// `VersionedInventoryWrapper` over the blocks of a vault: a slot is (block, slot in the block).
pub fn split_slot(slot: usize) -> (usize, usize) {
    (slot / SLOTS_PER_BLOCK, slot % SLOTS_PER_BLOCK)
}

fn offset(origin: Pos, axis: Axis, along: i32, x: i32, z: i32) -> Pos {
    match axis {
        Axis::X => [origin[0] + along, origin[1] + x, origin[2] + z],
        _ => [origin[0] + x, origin[1] + z, origin[2] + along],
    }
}

/// The blocks of a vault in the order of its slots (`initCapability`).
pub fn blocks(origin: Pos, axis: Axis, radius: i32, length: i32) -> impl Iterator<Item = Pos> {
    (0..length).flat_map(move |along| {
        (0..radius).flat_map(move |x| (0..radius).map(move |z| offset(origin, axis, along, x, z)))
    })
}

#[derive(Debug)]
pub struct Vaults<T> {
    parts: HashMap<Pos, Part<T>>,
    updates: BTreeSet<Pos>,
    /// Blocks whose look may have changed.
    pub restate: BTreeSet<Pos>,
    /// Blocks whose contents or vault changed, for comparators.
    pub touched: BTreeSet<Pos>,
    /// Blocks to save, or whose saved data is out of date because they are gone.
    pub unsaved: BTreeSet<Pos>,
}

impl<T> Default for Vaults<T> {
    fn default() -> Self {
        Self {
            parts: HashMap::new(),
            updates: BTreeSet::new(),
            restate: BTreeSet::new(),
            touched: BTreeSet::new(),
            unsaved: BTreeSet::new(),
        }
    }
}

impl<T> Vaults<T> {
    pub fn get(&self, pos: Pos) -> Option<&Part<T>> {
        self.parts.get(&pos)
    }

    /// Follows the block at `pos`; returns what a removed one held.
    pub fn set_state(&mut self, pos: Pos, axis: Option<Axis>) -> Vec<Stack<T>> {
        let old = self.parts.get(&pos).map(|p| p.axis);
        if old == axis {
            return Vec::new();
        }
        let Some(axis) = axis else { return self.remove(pos) };
        if old.is_some() {
            // Turned with a wrench.
            self.split(pos);
        }
        let part = self.parts.entry(pos).or_insert_with(|| Part::new(axis));
        part.axis = axis;
        self.detach(pos);
        Vec::new()
    }

    /// Puts back a block read from the world.
    pub fn restore(&mut self, pos: Pos, part: Part<T>) {
        if part.update {
            self.updates.insert(pos);
        } else {
            self.updates.remove(&pos);
        }
        self.parts.insert(pos, part);
        self.touched.insert(pos);
    }

    /// `ItemVaultBlock.onRemove`
    fn remove(&mut self, pos: Pos) -> Vec<Stack<T>> {
        let origin = self.controller(pos);
        let size = origin.map(|o| (o, self.parts[&o].axis, self.parts[&o].radius, self.parts[&o].length));
        let Some(part) = self.parts.remove(&pos) else { return Vec::new() };
        self.updates.remove(&pos);
        self.restate.remove(&pos);
        self.touched.insert(pos);
        self.unsaved.insert(pos);
        if let Some((origin, axis, radius, length)) = size {
            self.split_blocks(origin, axis, radius, length);
        }
        part.slots.into_iter().flatten().filter(|s| s.count > 0).collect()
    }

    fn changed(&mut self, pos: Pos) {
        self.restate.insert(pos);
        self.touched.insert(pos);
        self.unsaved.insert(pos);
    }

    /// `removeController`
    fn detach(&mut self, pos: Pos) {
        let Some(part) = self.parts.get_mut(&pos) else { return };
        part.controller = None;
        part.radius = 1;
        part.length = 1;
        part.update = true;
        self.updates.insert(pos);
        self.changed(pos);
    }

    fn settle(&mut self, pos: Pos, controller: Option<Pos>, radius: i32, length: i32) {
        let Some(part) = self.parts.get_mut(&pos) else { return };
        part.controller = controller;
        part.radius = radius;
        part.length = length;
        part.update = false;
        self.updates.remove(&pos);
        self.changed(pos);
    }

    /// `getControllerBE`: none while the controller's chunk was never loaded.
    pub fn controller(&self, pos: Pos) -> Option<Pos> {
        let origin = self.parts.get(&pos)?.controller.unwrap_or(pos);
        self.parts.contains_key(&origin).then_some(origin)
    }

    /// `ConnectivityHandler.splitMulti`
    pub fn split(&mut self, pos: Pos) {
        let Some(origin) = self.controller(pos) else { return };
        let part = &self.parts[&origin];
        self.split_blocks(origin, part.axis, part.radius, part.length);
    }

    fn split_blocks(&mut self, origin: Pos, axis: Axis, radius: i32, length: i32) {
        if radius == 1 && length == 1 {
            return;
        }
        for pos in blocks(origin, axis, radius, length) {
            if self.parts.get(&pos).is_some_and(|p| p.controller.unwrap_or(pos) == origin) {
                self.detach(pos);
            }
        }
    }

    /// Joins the blocks that wait for it.
    pub fn tick(&mut self) {
        for pos in std::mem::take(&mut self.updates) {
            let Some(part) = self.parts.get_mut(&pos).filter(|p| p.update) else { continue };
            part.update = false;
            self.unsaved.insert(pos);
            if self.parts[&pos].controller.is_none() {
                self.form(pos);
            }
        }
    }

    /// `ConnectivityHandler.formMulti`
    fn form(&mut self, start: Pos) {
        let min_y = start[1] - MAX_RADIUS;
        let mut queue: Vec<(i32, Pos)> = Vec::new();
        let mut visited = BTreeSet::new();
        let mut frontier = std::collections::VecDeque::from([start]);
        while let Some(pos) = frontier.pop_front() {
            if !visited.insert(pos) {
                continue;
            }
            let amount = self.best(pos).map_or(0, |(_, amount)| amount);
            if amount > 1 {
                queue.push((amount, pos));
            }
            for axis in 0..3 {
                let mut next = pos;
                next[axis] -= 1;
                if next[1] > min_y && !visited.contains(&next) && self.parts.contains_key(&next) {
                    frontier.push_back(next);
                }
            }
        }
        queue.sort_by_key(|(amount, _)| -amount);
        for (_, pos) in queue {
            self.create(pos);
        }
    }

    /// The widest of the largest vaults that could start at `pos`, and its number of blocks.
    fn best(&self, pos: Pos) -> Option<(i32, i32)> {
        if self.controller(pos)? != pos {
            return None;
        }
        (1..=MAX_RADIUS)
            .map(|width| (width, width * width * self.length_at(pos, width)))
            .fold(None, |best: Option<(i32, i32)>, new| match best {
                Some(best) if new.1 < best.1 => Some(best),
                _ => Some(new),
            })
    }

    fn create(&mut self, pos: Pos) {
        let Some((width, amount)) = self.best(pos) else { return };
        let part = &self.parts[&pos];
        if part.radius == width && width * width * part.length == amount {
            return;
        }
        let axis = part.axis;
        self.split(pos);
        let length = self.length_at(pos, width);
        for at in blocks(pos, axis, width, length) {
            if at != pos {
                self.split(at);
                self.settle(at, Some(pos), width, length);
            }
        }
        self.settle(pos, None, width, amount / width / width);
    }

    /// `tryToFormNewMultiOfWidth`, only looking: how long a vault of `width` starting at `origin`
    /// could be.
    fn length_at(&self, origin: Pos, width: i32) -> i32 {
        let Some(axis) = self.parts.get(&origin).map(|p| p.axis) else { return 0 };
        let most = width * LENGTH_MULTIPLIER;
        let side = if axis == Axis::X { 2 } else { 0 };
        let fits = |pos: Pos| {
            let Some(at) = self.controller(pos) else { return false };
            let other = &self.parts[&at];
            if other.radius > width || other.radius == width && other.length == most || other.axis != axis {
                return false;
            }
            at == origin
                || [side, 1].iter().all(|&i| {
                    at[i] >= origin[i] && at[i] + other.radius <= origin[i] + width
                })
        };
        (0..most)
            .take_while(|&along| {
                (0..width).all(|x| (0..width).all(|z| fits(offset(origin, axis, along, x, z))))
            })
            .count() as i32
    }

    /// The blocks whose slots the block at `pos` gives access to.
    pub fn inventory(&self, pos: Pos) -> Option<Vec<Pos>> {
        let origin = self.controller(pos)?;
        let part = &self.parts[&origin];
        Some(blocks(origin, part.axis, part.radius, part.length).collect())
    }

    pub fn stack(&self, pos: Pos, slot: usize) -> Option<&Stack<T>> {
        self.parts.get(&pos)?.slots.get(slot)?.as_ref()
    }

    pub fn look(&self, pos: Pos) -> Option<Look> {
        let part = self.parts.get(&pos)?;
        let origin = self.controller(pos)?;
        let vault = &self.parts[&origin];
        let at = |i: usize| pos[i] - origin[i];
        let (along, across) = if part.axis == Axis::X { (at(0), at(2)) } else { (at(2), at(0)) };
        Some(Look {
            axis: part.axis,
            large: vault.radius > 2,
            across: Place::of(across, vault.radius),
            height: Place::of(at(1), vault.radius),
            length: Place::of(along, vault.length),
        })
    }

    /// `ItemHelper.calcRedstoneFromInventory`
    pub fn signal(&self, pos: Pos) -> u8 {
        let Some(all) = self.inventory(pos) else { return 0 };
        let slots = (all.len() * SLOTS_PER_BLOCK) as f32;
        let full: f32 = all
            .iter()
            .filter_map(|p| self.parts.get(p))
            .flat_map(|p| p.slots.iter().flatten())
            .map(|s| (s.count as f32 / s.maximum.max(1) as f32).min(1.0))
            .sum();
        let full = full / slots;
        (full * 14.0).floor() as u8 + u8::from(full > 0.0)
    }
}

impl<T: Clone + PartialEq> Vaults<T> {
    /// `ItemStackHandler.insertItem`: how many went in.
    pub fn insert(&mut self, pos: Pos, slot: usize, stack: &Stack<T>, simulate: bool) -> u32 {
        let Some(held) = self.parts.get_mut(&pos).and_then(|p| p.slots.get_mut(slot)) else {
            return 0;
        };
        let there = match held {
            Some(h) if h.payload != stack.payload => return 0,
            Some(h) => h.count,
            None => 0,
        };
        let count = stack.count.min(stack.maximum.saturating_sub(there));
        if !simulate && count > 0 {
            *held = Some(Stack { count: there + count, ..stack.clone() });
            self.touched.insert(pos);
            self.unsaved.insert(pos);
        }
        count
    }

    /// `ItemStackHandler.extractItem`: how many came out.
    pub fn extract(&mut self, pos: Pos, slot: usize, amount: u32, simulate: bool) -> u32 {
        let Some(held) = self.parts.get_mut(&pos).and_then(|p| p.slots.get_mut(slot)) else {
            return 0;
        };
        let count = held.as_ref().map_or(0, |h| h.count).min(amount);
        if !simulate && count > 0 {
            if let Some(h) = held {
                h.count -= count;
            }
            if held.as_ref().is_some_and(|h| h.count == 0) {
                *held = None;
            }
            self.touched.insert(pos);
            self.unsaved.insert(pos);
        }
        count
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn world(blocks: impl IntoIterator<Item = Pos>, axis: Axis) -> Vaults<u8> {
        let mut v = Vaults::default();
        for pos in blocks {
            v.set_state(pos, Some(axis));
            v.tick();
        }
        v
    }

    fn boxed(w: i32, h: i32, l: i32) -> impl Iterator<Item = Pos> {
        (0..l).flat_map(move |z| (0..h).flat_map(move |y| (0..w).map(move |x| [x, y, z])))
    }

    fn size(v: &Vaults<u8>, pos: Pos) -> (Pos, i32, i32) {
        let c = v.controller(pos).unwrap();
        (c, v.parts[&c].radius, v.parts[&c].length)
    }

    fn stack(count: u32) -> Stack<u8> {
        Stack { payload: 1, count, maximum: 64 }
    }

    #[test]
    fn blocks_join_up_to_three_wide_and_nine_long() {
        let v = world(boxed(3, 3, 9), Axis::Z);
        assert!(boxed(3, 3, 9).all(|p| size(&v, p) == ([0, 0, 0], 3, 9)));
        assert_eq!(v.inventory([2, 2, 8]).unwrap().len(), 81);
        // A tenth layer starts a vault of its own.
        let v = world(boxed(3, 3, 10), Axis::Z);
        assert_eq!(size(&v, [1, 1, 9]), ([0, 0, 9], 3, 1));
        // Four in a row: three and one.
        let v = world((0..4).map(|x| [x, 0, 0]), Axis::X);
        assert_eq!(size(&v, [2, 0, 0]), ([0, 0, 0], 1, 3));
        assert_eq!(size(&v, [3, 0, 0]), ([3, 0, 0], 1, 1));
    }

    #[test]
    fn the_order_of_placing_does_not_matter_for_a_full_box() {
        let mut all: Vec<Pos> = boxed(2, 2, 4).collect();
        all.reverse();
        let v = world(all, Axis::Z);
        assert!(boxed(2, 2, 4).all(|p| size(&v, p) == ([0, 0, 0], 2, 4)));
    }

    #[test]
    fn different_directions_stay_apart() {
        let mut v = world([[0, 0, 0]], Axis::Z);
        v.set_state([0, 0, 1], Some(Axis::X));
        v.tick();
        assert_eq!(size(&v, [0, 0, 1]), ([0, 0, 1], 1, 1));
    }

    #[test]
    fn breaking_a_block_drops_only_its_own_slots_and_the_rest_joins_again() {
        let mut v = world((0..3).map(|z| [0, 0, z]), Axis::Z);
        for z in 0..3 {
            assert_eq!(v.insert([0, 0, z], 0, &stack(10 + z as u32), false), 10 + z as u32);
        }
        assert_eq!(v.set_state([0, 0, 0], None), vec![stack(10)]);
        v.tick();
        assert_eq!(size(&v, [0, 0, 2]), ([0, 0, 1], 1, 2));
        assert_eq!(v.stack([0, 0, 2], 0), Some(&stack(12)));
    }

    #[test]
    fn slots_merge_and_empty() {
        let mut v = world([[0, 0, 0]], Axis::Z);
        assert_eq!(v.insert([0, 0, 0], 3, &stack(60), false), 60);
        assert_eq!(v.insert([0, 0, 0], 3, &stack(10), true), 4);
        assert_eq!(v.insert([0, 0, 0], 3, &Stack { payload: 2, ..stack(10) }, false), 0);
        assert_eq!(v.extract([0, 0, 0], 3, 64, false), 60);
        assert_eq!(v.stack([0, 0, 0], 3), None);
    }

    #[test]
    fn comparators_read_the_whole_vault() {
        let mut v = world((0..2).map(|z| [0, 0, z]), Axis::Z);
        assert_eq!(v.signal([0, 0, 0]), 0);
        v.insert([0, 0, 1], 0, &stack(1), false);
        assert_eq!((v.signal([0, 0, 0]), v.signal([0, 0, 1])), (1, 1));
        for z in 0..2 {
            (0..20).for_each(|s| {
                v.insert([0, 0, z], s, &stack(64), false);
            });
        }
        assert_eq!(v.signal([0, 0, 0]), 15);
    }

    #[test]
    fn looks_follow_the_place_in_the_vault() {
        let v = world(boxed(3, 3, 2), Axis::Z);
        let look = v.look([1, 2, 1]).unwrap();
        assert_eq!(
            look.state_string(),
            "create:item_vault[across=middle,axis=z,height=end,large=true,length=end]"
        );
        assert_eq!(axis_of(&look.state_string()), Some(Axis::Z));
        let v = world(boxed(2, 2, 1), Axis::Z);
        assert!(!v.look([0, 0, 0]).unwrap().large);
    }

    #[test]
    fn a_part_without_its_controller_gives_no_access() {
        let mut v: Vaults<u8> = Vaults::default();
        let part = Part { controller: Some([0, 0, 0]), update: false, ..Part::new(Axis::Z) };
        v.restore([0, 0, 1], part);
        assert!(v.inventory([0, 0, 1]).is_none() && v.look([0, 0, 1]).is_none());
        assert_eq!(v.signal([0, 0, 1]), 0);
    }
}
