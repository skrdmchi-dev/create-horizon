//! Millstone (`MillstoneBlock`, `MillstoneBlockEntity`).
use std::collections::HashSet;

use crate::crushing_recipes::{CrushingRecipe, MILLING};
use crate::engine::kinetics::Pos;
use crate::engine::milling::{self, Action, MillCycle};
use crate::fan_hooks::{roll, unit};
use crate::recipes::{HeldItem, MillstoneState};
use crate::{CreateState, make_stack, resolve_item_with_state, state};
use mod_api::*;

pub const ID: &str = "create:millstone";

pub fn recipe(item: &str) -> Option<&'static CrushingRecipe> {
    MILLING.binary_search_by(|r| r.0.cmp(item)).ok().map(|i| &MILLING[i])
}

impl MillstoneState {
    /// `MillstoneInventoryHandler.insertItem`: how many of `count` go in. Only what can be milled
    /// does, and `maximum` is its stack size.
    pub fn insert(&mut self, item: &str, count: u32, maximum: u32, simulate: bool) -> u32 {
        if recipe(item).is_none() {
            return 0;
        }
        let held = self.input.as_ref().filter(|h| h.count > 0);
        if held.is_some_and(|h| h.item_id != item) {
            return 0;
        }
        let have = held.map_or(0, |h| h.count);
        let taken = count.min(maximum.saturating_sub(have));
        if taken > 0 && !simulate {
            self.input = Some(HeldItem { item_id: item.to_owned(), count: have + taken });
        }
        taken
    }

    /// Everything inside.
    pub fn take_all(&mut self) -> Vec<HeldItem> {
        self.input.take().into_iter().chain(self.outputs.drain(..)).collect()
    }

    /// `useItemOn` with an empty hand: the results, or the input if there are none.
    fn take_by_hand(&mut self) -> Vec<HeldItem> {
        if milling::collect_input(self.outputs.iter().map(|h| h.count)) {
            self.outputs.clear();
            self.input.take().into_iter().collect()
        } else {
            std::mem::take(&mut self.outputs)
        }
    }

    /// `ItemHandlerHelper.insertItemStacked` into the nine output slots. What does not fit is lost.
    fn put_out(&mut self, item: &str, count: u32, maximum: u32) {
        let mut left = count;
        for slot in self.outputs.iter_mut().filter(|h| h.item_id == item) {
            let moved = left.min(maximum.saturating_sub(slot.count));
            slot.count += moved;
            left -= moved;
        }
        if left > 0 && self.outputs.len() < milling::OUTPUT_SLOTS {
            self.outputs.push(HeldItem { item_id: item.to_owned(), count: left });
        }
    }

    /// One tick at `rpm`.
    fn tick(&mut self, rpm: f32, maximum: impl Fn(&str) -> u32, chance: impl FnMut() -> f32) {
        let found = self.input.as_ref().filter(|h| h.count > 0).map(|h| recipe(&h.item_id));
        let mut cycle = MillCycle { timer: self.timer };
        let outputs: Vec<u32> = self.outputs.iter().map(|h| h.count).collect();
        let duration = found.flatten().map(|r| r.1);
        let action = cycle.tick(rpm, outputs, found.is_some(), duration);
        self.timer = cycle.timer;
        if let (Action::Process, Some(Some(recipe))) = (action, found) {
            if let Some(input) = self.input.as_mut() {
                input.count -= 1;
            }
            self.input.take_if(|h| h.count == 0);
            for (id, count) in roll(recipe.2, 1, &maximum, chance) {
                self.put_out(id, count, maximum(id));
            }
        }
    }
}

pub(crate) fn tick(
    host: &mut dyn ServerHost,
    st: &mut CreateState,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    discards: &mut Vec<EntityRef>,
    shrinks: &mut Vec<(EntityRef, ItemStack)>,
) {
    let mills: Vec<(Pos, f32)> = st
        .kinetics
        .nodes
        .iter()
        .filter(|(_, n)| n.block_id == ID)
        .map(|(&p, n)| (p, n.rpm))
        .collect();
    let places: HashSet<Pos> = mills.iter().map(|m| m.0).collect();
    // `updateEntityAfterFallOn`: an item lying on a Millstone goes in, turning or not.
    for (i, (entity, stack, at)) in world_items.iter().enumerate() {
        if places.is_empty() {
            break;
        }
        let here = at.map(|v| v.floor() as i32);
        let below = [here[0], here[1] - 1, here[2]];
        let Some(pos) = [here, below].into_iter().find(|p| places.contains(p)) else { continue };
        if taken.contains(&i) || entity.on_ground(host) != Some(true) {
            continue;
        }
        let Some(id) = resolve_item_with_state(host, st, stack.item()) else { continue };
        if make_stack(host, &id, stack.count()).as_ref() != Some(stack) {
            continue;
        }
        let maximum = host.max_stack_size(stack.item()).unwrap_or(64);
        let mill = st.storage.millstones.entry(pos).or_default();
        let moved = mill.insert(&id, stack.count(), maximum, false);
        if moved == 0 {
            continue;
        }
        taken.insert(i);
        let mut rest = stack.clone();
        if moved < stack.count() && rest.set_count(stack.count() - moved).is_ok() {
            shrinks.push((*entity, rest));
        } else {
            discards.push(*entity);
        }
    }
    let CreateState { storage, fan_random, .. } = &mut *st;
    for (pos, rpm) in mills {
        if let Some(mill) = storage.millstones.get_mut(&pos) {
            let maximum = |id: &str| {
                make_stack(host, id, 1).and_then(|s| host.max_stack_size(s.item())).unwrap_or(64)
            };
            mill.tick(rpm, maximum, || unit(fan_random));
        }
    }
}

/// `MillstoneBlock.useItemOn` with an empty hand.
pub fn take_items(host: &mut dyn ServerHost, pos: Pos, player: u128) {
    let items = state()
        .lock()
        .ok()
        .and_then(|mut st| st.storage.millstones.get_mut(&pos).map(MillstoneState::take_by_hand))
        .unwrap_or_default();
    let Some(player) = host.player(player) else { return };
    for item in items {
        if let Some(stack) = make_stack(host, &item.item_id, item.count) {
            let _ = player.give_stack(host, stack);
        }
    }
}

/// `tickAudio` and `spawnParticles`. Returns the Millstones that can be heard.
pub fn client_tick(host: &mut dyn ClientHost) {
    let mut crumbs = Vec::new();
    let mut heard = Vec::new();
    let (camera, tick) = {
        let Ok(mut st) = state().lock() else { return };
        let Some(camera) = st.camera_pos else { return };
        let tick = st.tick_counter;
        let CreateState { kinetics, storage, fan_random, .. } = &mut *st;
        for (pos, mill) in &storage.millstones {
            let rpm = kinetics.nodes.get(pos).map_or(0.0, |n| n.rpm);
            let Some(input) = mill.input.as_ref().filter(|_| rpm != 0.0) else { continue };
            let apart = (0..3).map(|i| f64::from(pos[i] - camera[i]).powi(2)).sum::<f64>().sqrt();
            if apart < 16.0 {
                heard.push((*pos, (rpm.abs() / 256.0 + 0.45).clamp(0.85, 1.0)));
            }
            if apart < 32.0 && mill.timer > 0 {
                let jitter = [0; 3].map(|_| unit(fan_random));
                let (offset, velocity) = milling::particle_vectors(unit(fan_random), rpm, jitter);
                let at: [f64; 3] = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + offset[i]);
                crumbs.push((input.item_id.clone(), at, velocity));
            }
        }
        (camera, tick)
    };
    for (id, at, velocity) in crumbs {
        let options = make_stack(host, &id, 1).and_then(|s| host.item_particle_options(&s));
        if let Some(options) = options {
            host.add_particle(&options, at, velocity);
        }
    }
    crate::crusher::play_scape(host, camera, tick, &heard, false);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recipe_takes_its_own_time_and_rolls_every_result() {
        let mut mill = MillstoneState::default();
        assert_eq!(mill.insert("minecraft:dirt", 1, 64, false), 0);
        assert_eq!(mill.insert("minecraft:wheat", 2, 64, false), 2);
        assert_eq!(mill.insert("minecraft:gravel", 1, 64, false), 0);
        assert_eq!(mill.insert("minecraft:wheat", 70, 64, true), 62);
        let ticks = recipe("minecraft:wheat").unwrap().1;
        for _ in 0..ticks {
            mill.tick(16.0, |_| 64, || 0.0);
        }
        assert!(mill.outputs.is_empty());
        mill.tick(16.0, |_| 64, || 0.0);
        assert_eq!(mill.input.as_ref().unwrap().count, 1);
        let made: Vec<_> = mill.outputs.iter().map(|h| (h.item_id.as_str(), h.count)).collect();
        assert_eq!(made, [("create:wheat_flour", 3), ("minecraft:wheat_seeds", 1)]);
        assert_eq!(mill.take_by_hand().len(), 2);
        assert_eq!(mill.take_by_hand()[0].item_id, "minecraft:wheat");
        assert!(mill.take_all().is_empty());
    }
}
