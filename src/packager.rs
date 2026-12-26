//! `PackagerBlockEntity` from Create 6.0.10: its cycle, and what goes into a package and out again.
use std::collections::VecDeque;

use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::funnels::Slots;

pub const ID: &str = "create:packager";
/// `PackagerBlockEntity.CYCLE`
pub const CYCLE: i32 = 20;
/// `PackageItem.SLOTS`
pub const SLOTS: usize = 9;
/// `SmartBlockEntity.lazyTickRate`
const LAZY_TICK_RATE: i32 = 10;

#[derive(Clone, Debug)]
pub struct Packager<T> {
    /// Away from the inventory it works on.
    pub facing: Dir,
    pub powered: bool,
    /// A Re-Packager: `RepackagerBlockEntity`.
    pub merges: bool,
    /// `redstonePowered`: still packing because of a signal.
    pub active: bool,
    pub held: Option<Stack<T>>,
    /// `queuedExitingPackages`
    pub queue: VecDeque<Stack<T>>,
    /// With a Stock Link on it, signals no longer make it pack.
    pub linked: bool,
    /// `previouslyUnwrapped`
    pub unwrapped: Option<Stack<T>>,
    pub ticks: i32,
    pub inward: bool,
    pub cooldown: i32,
    lazy: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    /// `AllSoundEvents.PACKAGER`
    Works,
    Shuts,
}

impl<T: Clone> Packager<T> {
    pub fn new(facing: Dir, powered: bool) -> Self {
        Self {
            facing,
            powered,
            merges: false,
            active: powered,
            held: None,
            queue: VecDeque::new(),
            linked: false,
            unwrapped: None,
            ticks: 0,
            inward: true,
            cooldown: 0,
            lazy: LAZY_TICK_RATE,
        }
    }

    pub fn tick(&mut self) -> Option<Sound> {
        self.cooldown = (self.cooldown - 1).max(0);
        if self.ticks == 0 {
            self.unwrapped = None;
            if self.held.is_none()
                && let Some(next) = self.queue.pop_front()
            {
                self.send(next);
            }
            return None;
        }
        let (works, shuts) = if self.inward { (CYCLE - 5, 1) } else { (CYCLE - 1, 5) };
        let sound = match self.ticks {
            t if t == works => Some(Sound::Works),
            t if t == shuts => Some(Sound::Shuts),
            _ => None,
        };
        self.ticks -= 1;
        sound
    }

    /// `lazyTick`: whether it packs again because of a signal.
    pub fn lazy_tick(&mut self) -> bool {
        self.lazy -= 1;
        if self.lazy > 0 {
            return false;
        }
        self.lazy = LAZY_TICK_RATE;
        let was = self.active;
        if was {
            self.active = self.powered;
        }
        was
    }

    /// Whether `attemptToSend` may start.
    pub fn idle(&self) -> bool {
        self.held.is_none() && self.ticks == 0 && self.cooldown == 0
    }

    pub fn send(&mut self, package: Stack<T>) {
        self.held = Some(package);
        self.inward = false;
        self.ticks = CYCLE;
    }

    /// A package for an order waits its turn. Whether it is sent at once.
    pub fn enqueue(&mut self, package: Stack<T>) -> bool {
        if self.held.is_some() || self.ticks != 0 {
            self.queue.push_back(package);
            return false;
        }
        self.send(package);
        true
    }

    pub fn receive(&mut self, package: Stack<T>) {
        self.unwrapped = Some(package);
        self.inward = true;
        self.ticks = CYCLE;
    }

    /// `PackagerItemHandler.extractItem`
    pub fn extract(&mut self, amount: u32, simulate: bool) -> u32 {
        if amount == 0 || self.ticks != 0 || self.held.is_none() {
            return 0;
        }
        if !simulate {
            self.held = None;
        }
        1
    }

    pub fn signal(&self) -> u8 {
        if self.held.is_some() || self.ticks != 0 { 15 } else { 0 }
    }

    /// `getTrayOffset`
    pub fn tray(&self, partial: f32) -> f32 {
        let after = if self.inward { 0.0 } else { 5.0 };
        let cycle = self.ticks as f32 - after - partial;
        let progress = (cycle / (CYCLE - 5) as f32 * 2.0 - 1.0).clamp(-1.0, 1.0);
        (1.0 - progress * progress).powi(2)
    }

    /// `PackagerRenderer.isHatchOpen`
    pub fn open(&self) -> bool {
        let (low, high) = if self.inward { (1, 5) } else { (5, 1) };
        self.ticks > low && self.ticks < CYCLE - high
    }

    /// `getRenderedBox`
    pub fn shown(&self) -> Option<&Stack<T>> {
        if self.inward {
            self.unwrapped.as_ref().filter(|_| self.ticks > CYCLE / 2)
        } else {
            self.held.as_ref().filter(|_| self.ticks < CYCLE / 2)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Normal,
    /// `!canFitInsideContainerItems`: goes into a package of its own.
    Bulky,
    Package,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Packed<T> {
    Items(Vec<Stack<T>>),
    /// A package that was in the inventory comes out as it is.
    Package(Stack<T>),
}

/// `ItemHandlerHelper.insertItemStacked` into the slots of a package: what is left.
pub fn stow<T: Clone + PartialEq>(slots: &mut [Option<Stack<T>>; SLOTS], stack: &Stack<T>) -> u32 {
    let mut left = stack.count;
    for slot in slots.iter_mut().flatten().filter(|s| s.payload == stack.payload) {
        let n = left.min(slot.maximum.saturating_sub(slot.count));
        slot.count += n;
        left -= n;
    }
    for slot in slots.iter_mut().filter(|s| s.is_none()) {
        let n = left.min(stack.maximum);
        if n > 0 {
            *slot = Some(Stack { count: n, ..stack.clone() });
            left -= n;
        }
    }
    left
}

/// The part of `attemptToSend` that empties the inventory, without a request.
pub fn pack<T: Clone + PartialEq>(
    inventory: &mut impl Slots<T>,
    kind: impl Fn(&Stack<T>) -> Kind,
) -> Option<Packed<T>> {
    let mut slots: [Option<Stack<T>>; SLOTS] = std::array::from_fn(|_| None);
    let mut any = false;
    'packing: for _ in 0..SLOTS {
        let mut moved = 0;
        for slot in 0..inventory.slots() {
            let Some(stack) = inventory.stack(slot).filter(|s| s.count > 0) else { continue };
            let count = inventory.take(slot, 64.min(stack.maximum), true);
            if count == 0 {
                continue;
            }
            let found = Stack { count, ..stack };
            let kind = kind(&found);
            if kind != Kind::Normal && any {
                continue;
            }
            any = true;
            let stowed = count - stow(&mut slots, &found);
            if stowed > 0 {
                inventory.take(slot, stowed, false);
            }
            moved += stowed;
            match kind {
                Kind::Normal => {}
                Kind::Bulky => break 'packing,
                Kind::Package => return Some(Packed::Package(found)),
            }
        }
        if moved == 0 {
            break;
        }
    }
    any.then(|| Packed::Items(slots.into_iter().flatten().collect()))
}

/// `DefaultUnpackingHandler` when it only simulates: whether everything goes in.
pub fn fits<T: Clone + PartialEq>(inventory: &mut impl Slots<T>, mut items: Vec<Stack<T>>) -> bool {
    for slot in 0..inventory.slots() {
        let mut inside = inventory.stack(slot).filter(|s| s.count > 0).map(|s| s.payload);
        let mut added = 0;
        for item in items.iter_mut().filter(|i| i.count > 0) {
            if inside.as_ref().is_some_and(|i| *i != item.payload) {
                continue;
            }
            let room = inventory.put(slot, &Stack { count: item.maximum, ..item.clone() }, true);
            let n = item.count.min(room.saturating_sub(added));
            if n > 0 {
                item.count -= n;
                added += n;
                inside.get_or_insert_with(|| item.payload.clone());
            }
        }
    }
    items.iter().all(|i| i.count == 0)
}

/// `CrafterUnpackingHandler`: one item for each crafter, where the order wants it.
pub fn lay_out<T: Clone + PartialEq>(
    inventory: &mut impl Slots<T>,
    mut items: Vec<Stack<T>>,
    pattern: &[Option<T>],
    simulate: bool,
) -> bool {
    for (slot, wanted) in pattern.iter().enumerate().take(inventory.slots()) {
        let Some(wanted) = wanted else { continue };
        if inventory.stack(slot).is_some_and(|s| s.count > 0) {
            continue;
        }
        for item in items.iter_mut().filter(|i| i.count > 0 && i.payload == *wanted) {
            if inventory.put(slot, &Stack { count: 1, ..item.clone() }, simulate) > 0 {
                item.count -= 1;
                break;
            }
        }
    }
    items.iter().all(|i| i.count == 0)
}

/// `ItemHandlerHelper.insertItemStacked` for each item.
pub fn unload<T: Clone + PartialEq>(inventory: &mut impl Slots<T>, items: Vec<Stack<T>>) {
    for mut item in items {
        for merging in [true, false] {
            for slot in 0..inventory.slots() {
                if item.count == 0 {
                    break;
                }
                let inside = inventory.stack(slot).filter(|s| s.count > 0);
                let wanted = inside.map_or(!merging, |s| merging && s.payload == item.payload);
                if wanted {
                    item.count -= inventory.put(slot, &item, false).min(item.count);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Chest(Vec<Option<Stack<&'static str>>>);

    impl Slots<&'static str> for Chest {
        fn slots(&mut self) -> usize {
            self.0.len()
        }
        fn stack(&mut self, slot: usize) -> Option<Stack<&'static str>> {
            self.0[slot].clone()
        }
        fn take(&mut self, slot: usize, amount: u32, simulate: bool) -> u32 {
            let Some(stack) = &mut self.0[slot] else { return 0 };
            let n = stack.count.min(amount);
            if !simulate {
                stack.count -= n;
                if stack.count == 0 {
                    self.0[slot] = None;
                }
            }
            n
        }
        fn put(&mut self, slot: usize, stack: &Stack<&'static str>, simulate: bool) -> u32 {
            let inside = self.0[slot].as_ref();
            if inside.is_some_and(|s| s.payload != stack.payload) {
                return 0;
            }
            let count = inside.map_or(0, |s| s.count);
            let n = stack.count.min(stack.maximum - count);
            if !simulate && n > 0 {
                self.0[slot] = Some(Stack { count: count + n, ..stack.clone() });
            }
            n
        }
    }

    fn some(payload: &'static str, count: u32) -> Option<Stack<&'static str>> {
        let maximum = if matches!(payload, "box" | "shulker") { 1 } else { 64 };
        Some(Stack { payload, count, maximum })
    }

    fn kind(s: &Stack<&'static str>) -> Kind {
        match s.payload {
            "box" => Kind::Package,
            "shulker" => Kind::Bulky,
            _ => Kind::Normal,
        }
    }

    #[test]
    fn packs_nine_stacks_and_merges_halves() {
        let mut chest = Chest((0..12).map(|_| some("dirt", 32)).collect());
        let Some(Packed::Items(items)) = pack(&mut chest, kind) else { panic!() };
        assert_eq!(items.iter().map(|s| s.count).collect::<Vec<_>>(), [64; 6]);
        let mut chest = Chest((0..12).map(|_| some("dirt", 64)).collect());
        let Some(Packed::Items(items)) = pack(&mut chest, kind) else { panic!() };
        assert_eq!(items.len(), 9);
        assert_eq!(chest.0.iter().flatten().count(), 3);
        assert_eq!(pack(&mut Chest(vec![None; 3]), kind), None);
    }

    #[test]
    fn bulky_items_travel_alone_and_packages_stay_whole() {
        let mut chest = Chest(vec![some("shulker", 1), some("dirt", 5)]);
        assert_eq!(pack(&mut chest, kind), Some(Packed::Items(vec![some("shulker", 1).unwrap()])));
        let mut chest = Chest(vec![some("dirt", 5), some("shulker", 1)]);
        assert_eq!(pack(&mut chest, kind), Some(Packed::Items(vec![some("dirt", 5).unwrap()])));
        assert_eq!(pack(&mut chest, kind), Some(Packed::Items(vec![some("shulker", 1).unwrap()])));
        let mut chest = Chest(vec![some("box", 1), some("dirt", 5)]);
        assert_eq!(pack(&mut chest, kind), Some(Packed::Package(some("box", 1).unwrap())));
        assert_eq!(chest.0, [None, some("dirt", 5)]);
    }

    #[test]
    fn recipes_go_where_they_belong() {
        let some = |payload, count| Stack { payload, count, maximum: 64 };
        let mut grid = Chest(vec![None; 4]);
        let pattern = [Some("stick"), None, Some("iron"), Some("iron")];
        assert!(!lay_out(&mut grid, vec![some("iron", 3), some("stick", 1)], &pattern, true));
        assert!(lay_out(&mut grid, vec![some("iron", 2), some("stick", 1)], &pattern, false));
        let there: Vec<_> = grid.0.iter().map(|s| s.as_ref().map(|s| s.payload)).collect();
        assert_eq!(there, pattern);
    }

    #[test]
    fn unpacks_all_or_nothing() {
        let items = || vec![some("dirt", 40).unwrap(), some("dirt", 40).unwrap(), some("sand", 1).unwrap()];
        let mut chest = Chest(vec![some("dirt", 60), None, None]);
        assert!(!fits(&mut chest, items()), "76 dirt need two slots, sand a third");
        let mut chest = Chest(vec![some("dirt", 60), None, None, None]);
        assert!(fits(&mut chest, items()));
        assert_eq!(chest.0[1], None, "asking changes nothing");
        unload(&mut chest, items());
        assert_eq!(chest.0, [some("dirt", 64), some("dirt", 64), some("dirt", 12), some("sand", 1)]);
    }

    #[test]
    fn the_cycle_of_a_package_going_out_and_in() {
        let mut p = Packager::new(Dir::North, false);
        p.send(some("box", 1).unwrap());
        assert!(!p.idle() && p.signal() == 15 && p.extract(1, false) == 0);
        let mut seen = Vec::new();
        for t in (1..=CYCLE).rev() {
            assert_eq!(p.shown().is_some(), t < 10, "tick {t}");
            assert_eq!(p.open(), t > 5 && t < 19, "tick {t}");
            seen.extend(p.tick().map(|s| (t, s)));
        }
        assert_eq!(seen, [(19, Sound::Works), (5, Sound::Shuts)]);
        assert_eq!(p.tray(0.5), 0.0);
        assert_eq!((p.extract(1, true), p.extract(1, false), p.signal()), (1, 1, 0));
        p.receive(some("box", 1).unwrap());
        assert!(p.shown().is_some());
        let sounds: Vec<_> = (1..=CYCLE).rev().filter_map(|t| p.tick().map(|s| (t, s))).collect();
        assert_eq!(sounds, [(15, Sound::Works), (1, Sound::Shuts)]);
        p.tick();
        assert!(p.unwrapped.is_none());
    }

    #[test]
    fn a_signal_packs_every_half_second_and_once_after_it_ends() {
        let mut p: Packager<&str> = Packager::new(Dir::Up, true);
        assert_eq!((0..20).filter(|_| p.lazy_tick()).count(), 2);
        p.powered = false;
        assert_eq!((0..30).filter(|_| p.lazy_tick()).count(), 1);
    }
}
