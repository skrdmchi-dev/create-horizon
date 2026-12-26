//! `DepotBehaviour`: the stack on top of a Depot, how it slides in, and its eight output slots.



use crate::belt_hooks::BeltRandom;
use crate::engine::depot;
use crate::engine::placement::Direction as Dir;
use crate::kinetics::{Axis, Pos as BlockKey3};
use crate::recipes::{HeldItem, MachineStorage};

/// Where the top stack lies, as in `TransportedItemStack`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slide {
    /// The direction it moved in from the side. `None` when it came from above.
    pub from: Option<Dir>,
    pub at: f32,
    pub before: f32,
    pub angle: i32,
    /// Close enough to the middle for machines to work on it.
    pub ready: bool,
}

impl Slide {
    pub fn new(from: Option<Dir>, at: f32, angle: i32) -> Self {
        Self { from, at, before: at, angle, ready: false }
    }

    /// `getTargetSideOffset`: items don't all lie on one line.
    pub fn side_offset(&self) -> f32 {
        (self.angle - 180) as f32 / (360.0 * 3.0)
    }

    /// `DepotRenderer`: how far from the middle of the Depot to draw it, along x and z.
    pub fn offset(&self, partial: f32) -> [f32; 2] {
        let Some(from) = self.from else { return [0.0; 2] };
        let left = 0.5 - (self.before + (self.at - self.before) * partial);
        let v = from.vector();
        let side = self.side_offset();
        let (x, z) = if from.axis() == Axis::Z { (side, 0.0) } else { (0.0, -side) };
        [x - v[0] as f32 * left, z - v[2] as f32 * left]
    }
}

/// `DEPOT_SLIDE` from the side and `DEPOT_PLOP` from above.
pub fn insert_sound(from: Option<Dir>) -> (&'static str, f32, f32) {
    match from {
        Some(_) => ("minecraft:block.sand.break", 0.125, 1.5),
        None => ("minecraft:entity.item_frame.add_item", 0.25, 1.25),
    }
}

/// `BeltHelper.isItemUpright`
fn is_upright(item: &str) -> bool {
    crate::item_models::is(item, crate::item_models::UPRIGHT)
}

/// `TransportedItemStack`: upright items lie in the middle and face the player.
/// Packages lie almost straight. `angle` is anything from 0 to 359.
pub fn turn(item: &str, angle: i32) -> i32 {
    if crate::packages::is_package(item) {
        angle % 4 * 90 + angle / 4 % 20 - 10
    } else if is_upright(item) {
        180
    } else {
        angle
    }
}

impl MachineStorage {
    /// `DepotBehaviour.insert` on an empty Depot.
    pub fn put_on_depot(&mut self, pos: BlockKey3, held: HeldItem, from: Option<Dir>, angle: i32) {
        let angle = turn(&held.item_id, angle);
        self.depots.insert(pos, held);
        self.depot_slides.insert(pos, Slide::new(from, 0.0, angle));
        self.depot_sounds.push((pos, from));
    }

    /// `DepotBehaviour.tick`, before anything works on the items.
    pub fn tick_depots(&mut self, random: &mut BeltRandom) {
        // Create's Depot hands out its output slots directly. Ours move up once the top is free.
        let depots = &mut self.depots;
        depots.retain(|_, held| held.count > 0);
        self.depot_outputs.retain(|pos, outputs| {
            if !depots.contains_key(pos) && !outputs.is_empty() {
                depots.insert(*pos, outputs.remove(0));
                self.depot_slides.remove(pos);
            }
            !outputs.is_empty()
        });
        self.depot_slides.retain(|pos, _| depots.contains_key(pos));
        for (pos, held) in depots.iter() {
            let slide = self
                .depot_slides
                .entry(*pos)
                .or_insert_with(|| Slide::new(None, 0.5, random.next(360) as i32));
            slide.before = slide.at;
            let upright = is_upright(&held.item_id);
            if upright {
                slide.angle = 180;
            }
            (slide.at, slide.angle, slide.ready) = depot::slide(slide.at, slide.angle, upright);
        }
    }

    /// Whether a Press or Spout two blocks up may start on the Depot's stack.
    pub fn depot_ready(&self, pos: BlockKey3) -> bool {
        self.depots.contains_key(&pos) && self.depot_slides.get(&pos).is_some_and(|s| s.ready)
    }

    /// `applyToAllItems` for a machine that turns one item of the stack into `made`: the rest stays
    /// on top and the result goes to the output slots, or on top after the last one. Returns what
    /// found no room.
    pub fn convert_one(&mut self, pos: BlockKey3, made: HeldItem, maximum: u32, angle: i32) -> u32 {
        let Some(held) = self.depots.get_mut(&pos) else { return made.count };
        self.depot_fans.remove(&pos);
        let angle = turn(&made.item_id, angle);
        let slide = self.depot_slides.entry(pos).or_insert(Slide::new(None, 0.5, angle));
        (slide.at, slide.before) = (0.5, 0.5);
        if held.count > 1 {
            held.count -= 1;
            return add_to_slots(self.depot_outputs.entry(pos).or_default(), made, maximum);
        }
        slide.angle = angle;
        *held = made;
        0
    }
}

/// `ItemHandlerHelper.insertItemStacked` into the eight output slots. Returns what is left over.
pub fn add_to_slots(slots: &mut Vec<HeldItem>, item: HeldItem, maximum: u32) -> u32 {
    let mut left = item.count;
    for slot in slots.iter_mut().filter(|s| s.same(&item)) {
        let moved = left.min(maximum.saturating_sub(slot.count));
        slot.count += moved;
        left -= moved;
    }
    while left > 0 && slots.len() < 8 {
        let moved = left.min(maximum.max(1));
        slots.push(item.with_count(moved));
        left -= moved;
    }
    left
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(id: &str, count: u32) -> HeldItem {
        HeldItem::new(id, count)
    }

    #[test]
    fn a_stack_is_worked_on_one_by_one_and_loses_nothing() {
        let (mut s, pos) = (MachineStorage::default(), [0, 0, 0]);
        let mut random = BeltRandom::default();
        s.put_on_depot(pos, stack("iron", 64), Some(Dir::North), 180);
        assert!(!s.depot_ready(pos));
        for _ in 0..20 {
            s.tick_depots(&mut random);
        }
        assert!(s.depot_ready(pos));
        for done in 1..=64 {
            assert_eq!(s.convert_one(pos, stack("sheet", 1), 64, 0), 0);
            let sheets: u32 = s.depot_outputs.get(&pos).map_or(0, |o| o.iter().map(|h| h.count).sum());
            if done < 64 {
                assert_eq!((s.depots[&pos].count, sheets), (64 - done, done));
            } else {
                assert_eq!((s.depots[&pos].clone().item_id.as_str(), sheets), ("sheet", 63));
            }
        }
        // Taking the top one brings the rest up.
        s.depots.remove(&pos);
        s.tick_depots(&mut random);
        assert_eq!(s.depots[&pos].count, 63);
        assert!(s.depot_outputs.is_empty());
    }

    #[test]
    fn full_output_slots_hand_back_what_does_not_fit() {
        let mut slots = Vec::new();
        assert_eq!(add_to_slots(&mut slots, stack("potion", 9), 1), 1);
        assert_eq!(slots.len(), 8);
    }

    #[test]
    fn a_stack_slides_in_from_the_side_it_came_from() {
        let mut slide = Slide::new(Some(Dir::East), 0.25, 180);
        assert_eq!(slide.offset(1.0), [-0.25, 0.0]);
        slide.from = Some(Dir::North);
        assert_eq!(slide.offset(1.0), [0.0, 0.25]);
        slide.angle = 360;
        assert_eq!(slide.offset(1.0)[0], slide.side_offset());
    }
}
