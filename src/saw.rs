//! Mechanical Saw: cuts items when it faces up, fells trees when it faces sideways
//! (`SawBlockEntity`, `SawBlock` and `TreeCutter`).
use std::collections::HashSet;

use crate::belt_hooks::{self, block_string};
use crate::engine::contraption::actors::saw::{TreeBlock, TreePart, TreeStem, find_tree};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::saw_processing::{
    Action, CuttingCycle, item_motion, source_recipe_order, stonecutting_source_id,
};
use crate::filters::lets_id;
use crate::funnel_hooks::{self, FunnelWrites};
use crate::funnels::Slot;
use crate::recipes::HeldItem;
use crate::saw_recipes::SAW_RECIPES;
use crate::{CreateState, parse_state_str, state};
use mod_api::*;

pub const ID: &str = "create:mechanical_saw";

/// `ProcessingInventory` and its timer.
#[derive(Clone, Debug, Default)]
pub struct SawState {
    pub input: Option<HeldItem>,
    pub outputs: Vec<HeldItem>,
    pub cycle: CuttingCycle,
    /// The recipe filter: only recipes with this result are cut.
    pub filter: Option<HeldItem>,
}

/// Whether a filter lets a new item with this name through.
pub type LetsId<'a> = &'a dyn Fn(Option<&HeldItem>, &str) -> bool;

struct Recipe {
    output: &'static str,
    count: u32,
    duration: u32,
}

/// Every recipe for `item` whose result passes the filter, in the order Create finds them.
fn recipes(item: &str, filter: Option<&HeldItem>, lets: LetsId) -> Vec<Recipe> {
    let first = SAW_RECIPES.partition_point(|r| r.0 < item);
    let mut found: Vec<_> = SAW_RECIPES[first..]
        .iter()
        .take_while(|r| r.0 == item)
        .filter(|r| lets(filter, r.2))
        .filter_map(|r| Some((stonecutting_source_id(r.1)?, r)))
        .collect();
    found.sort_by_key(|(id, _)| source_recipe_order(id));
    found
        .into_iter()
        .map(|(_, r)| Recipe {
            output: r.2,
            count: r.3,
            duration: r.4,
        })
        .collect()
}

impl SawState {
    pub fn is_empty(&self) -> bool {
        self.input.is_none() && self.outputs.is_empty()
    }

    /// Takes one item, the slot limit while `bulkCutting` is off, and starts cutting it.
    pub fn insert(&mut self, item: HeldItem, lets: LetsId) -> bool {
        if !self.is_empty() {
            return false;
        }
        self.input = Some(HeldItem { count: 1, ..item });
        self.start(lets);
        true
    }

    fn start(&mut self, lets: LetsId) {
        let Some(input) = &self.input else { return };
        let durations: Vec<u32> = recipes(&input.item_id, self.filter.as_ref(), lets).iter().map(|r| r.duration).collect();
        self.cycle.start(input.count, &durations);
    }

    /// `applyRecipe`: an item without a recipe stays as it is and leaves again.
    fn apply(&mut self, lets: LetsId) {
        if let Some(input) = self.input.clone() {
            let found = recipes(&input.item_id, self.filter.as_ref(), lets);
            if let Some(i) = self.cycle.select_current(found.len()) {
                self.input = None;
                self.outputs = vec![HeldItem::new(found[i].output, found[i].count * input.count)];
            }
        }
        self.cycle.finish_application();
    }

    /// Empties the saw but keeps its place in the recipe list.
    pub fn take_all(&mut self) -> Vec<HeldItem> {
        self.cycle.finish_export();
        self.input.take().into_iter().chain(self.outputs.drain(..)).collect()
    }
}

/// `SawFilterSlot`, on upward saws only.
pub fn filter_slot(state: &str) -> Option<Slot> {
    if !state.starts_with(ID) || !state.contains("facing=up") {
        return None;
    }
    let along = state.contains("axis_along_first=true");
    let flipped = state.contains("flipped=true");
    let side = (8.0 + if flipped { -3.0 } else { 3.0 }) / 16.0;
    let height = 12.5 / 16.0;
    Some(Slot {
        centre: if along { [side, height, 0.5] } else { [0.5, height, side] },
        y_rot: if along { 90.0 } else { 0.0 } + if flipped { 0.0 } else { 180.0 },
        x_rot: 90.0,
    })
}

pub fn hits_filter_slot(state: &str, pos: Pos, hit: [f64; 3]) -> bool {
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    filter_slot(state).is_some_and(|slot| crate::tunnels::hits(slot, local))
}

/// Changes to make once the state lock is released.
#[derive(Default)]
pub struct SawWrites {
    pub discards: Vec<EntityRef>,
    pub shrinks: Vec<(EntityRef, ItemStack)>,
    pub hurts: Vec<(EntityRef, f32)>,
    pub sounds: Vec<(&'static str, [f64; 3], f32, f32)>,
    ejected: Vec<(HeldItem, [f64; 3], [f64; 3])>,
}

impl SawWrites {
    /// Drops what a broken saw held (`ItemHelper.dropContents`).
    pub fn drop_at(&mut self, pos: Pos, item: HeldItem) {
        self.ejected.push((item, pos.map(|v| f64::from(v) + 0.5), [0.0, 0.2, 0.0]));
    }
}

fn wooden(id: &str) -> bool {
    let name = id.split_once(':').map_or(id, |(_, n)| n);
    is_log(id) || ["_planks", "bamboo_block", "bamboo_mosaic"].iter().any(|w| name.ends_with(w))
}

/// `DrillBlock.getDamage`, which the Saw uses as well.
fn damage(rpm: f32) -> f32 {
    let s = rpm.abs();
    ((s / 16.0).min(2.0) + (s / 32.0).min(4.0) + (s / 64.0).min(4.0)).clamp(1.0, 10.0)
}

pub(crate) fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut SawWrites,
    funnel_writes: &mut FunnelWrites,
) {
    let saws: Vec<(Pos, Dir, Axis, f32)> = st
        .kinetics
        .nodes
        .iter()
        .filter(|(_, n)| n.block_id == ID && n.rpm != 0.0)
        .map(|(&p, n)| (p, n.facing, n.axis, n.rpm))
        .collect();
    for (pos, facing, axis, rpm) in saws {
        let at = pos.map(f64::from);
        // `SawBlock.entityInside`.
        let (low, high) = (at.map(|v| v + 0.1), at.map(|v| v + 0.9));
        for entity in level.entities_in(host, low, high).unwrap_or_default() {
            if host.item_entity(entity).is_none() {
                writes.hurts.push((entity, damage(rpm)));
            }
        }
        if facing != Dir::Up {
            continue;
        }

        // `updateEntityAfterFallOn`: an item lying on the saw goes in, one at a time.
        if st.storage.saws.get(&pos).is_none_or(SawState::is_empty) {
            let lying = world_items.iter().enumerate().find(|(i, (_, _, p))| {
                !taken.contains(i)
                    && p.map(|v| v.floor() as i32) == pos
                    && (0.70..0.85).contains(&(p[1] - at[1]))
            });
            if let Some((i, (entity, stack, _))) = lying
            {
                let mut rest = stack.clone();
                if st.storage.saws.entry(pos).or_default().insert(HeldItem::of(host, stack), &lets_id(&*host)) {
                    taken.insert(i);
                    if stack.count() > 1 && rest.set_count(stack.count() - 1).is_ok() {
                        writes.shrinks.push((*entity, rest));
                    } else {
                        writes.discards.push(*entity);
                    }
                }
            }
        }

        let motion = item_motion(axis == Axis::X, rpm);
        let Some(saw) = st.storage.saws.get_mut(&pos) else {
            continue;
        };
        let top = [at[0] + 0.5, at[1] + 0.95, at[2] + 0.5];
        match saw.cycle.tick(rpm, saw.input.is_some()) {
            Action::Idle => {}
            Action::Start => saw.start(&lets_id(&*host)),
            Action::Advance => {
                let shown = saw.input.as_ref().or(saw.outputs.first());
                if let Some(item) = shown {
                    let mut along = saw.cycle.remaining / saw.cycle.duration / 2.0;
                    if saw.cycle.applied {
                        along -= 0.5;
                    }
                    let spot = std::array::from_fn(|i| top[i] - f64::from(motion[i]) * f64::from(along));
                    st.pending_item_particles.push((spot, item.item_id.clone(), 1, false));
                }
            }
            Action::Apply => {
                let cut = saw.input.as_ref().map(|i| i.item_id.clone());
                let package = saw.input.take_if(|i| crate::packages::is_package(&i.item_id));
                match package.map(|i| i.stack(&*host)) {
                    // A package is cut open.
                    Some(package) => {
                        let items = package.map(|p| crate::packages::contents(&*host, &p)).unwrap_or_default();
                        let items = items.iter().filter_map(crate::belt_hooks::to_item);
                        saw.outputs = items.map(|s| HeldItem::of(&*host, &s)).collect();
                        saw.cycle.finish_application();
                    }
                    None => saw.apply(&lets_id(&*host)),
                }
                if let Some(id) = cut {
                    // `SAW_ACTIVATE_WOOD` / `SAW_ACTIVATE_STONE`, played at volume 3.
                    writes.sounds.push(if wooden(&id) {
                        ("minecraft:entity.boat.paddle_land", top, 2.25, 1.5)
                    } else {
                        ("minecraft:ui.stonecutter.take_result", top, 0.375, 1.25)
                    });
                    let spot = [top[0], at[1] + 13.0 / 16.0, top[2]];
                    st.pending_item_particles.push((spot, id, 10, false));
                }
            }
            Action::Export => export(host, level, st, pos, motion, writes, funnel_writes),
        }
    }
}

fn export(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    motion: Pos,
    writes: &mut SawWrites,
    funnel_writes: &mut FunnelWrites,
) {
    let Some(side) = Dir::from_vector(motion) else { return };
    let next = std::array::from_fn(|i| pos[i] + motion[i]);
    let Some(saw) = st.storage.saws.get(&pos).cloned() else { return };
    let mut held: Vec<HeldItem> = saw.input.into_iter().chain(saw.outputs).collect();
    // `tryExportingToBeltFunnel`: a pulling funnel on top takes the result, or holds it back.
    for i in 0..held.len() {
        let above = [pos[0], pos[1] + 1, pos[2]];
        let left = funnel_hooks::export_to_belt_funnel(
            host,
            level,
            st,
            above,
            side.opposite(),
            &held[i],
            funnel_writes,
        );
        let Some(left) = left else { continue };
        if left != held[i].count {
            held[i].count = left;
            held.retain(|h| h.count > 0);
            if let Some(saw) = st.storage.saws.get_mut(&pos) {
                if held.is_empty() {
                    saw.take_all();
                } else {
                    saw.input = None;
                    saw.outputs = held;
                }
            }
        }
        return;
    }
    if held.is_empty() {
        return;
    }
    if belt_hooks::takes_from_machine(host, level, st, next) {
        for item in &mut held {
            item.count = belt_hooks::insert_from_machine(host, level, st, next, item, side);
        }
        held.retain(|h| h.count > 0);
        if let Some(saw) = st.storage.saws.get_mut(&pos) {
            saw.input = None;
            saw.outputs = held;
        }
        return;
    }
    let at: [f64; 3] = std::array::from_fn(|i| {
        f64::from(pos[i]) + 0.5 + f64::from(motion[i]) * 0.5 + if i == 1 { 0.5 } else { 0.0 }
    });
    let mut velocity = motion.map(|v| f64::from(v) * 0.0625);
    velocity[1] += 0.125;
    writes.ejected.extend(held.into_iter().map(|h| (h, at, velocity)));
    if let Some(saw) = st.storage.saws.get_mut(&pos) {
        saw.take_all();
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: SawWrites) {
    for entity in writes.discards {
        let _ = entity.discard(host);
    }
    for (entity, stack) in writes.shrinks {
        if let Some(item) = host.item_entity(entity) {
            let _ = item.set_stack(host, stack);
        }
    }
    for (item, at, velocity) in writes.ejected {
        if let Some(stack) = item.stack(host) {
            let _ = level.spawn_item_with_motion(host, at[0], at[1], at[2], stack, velocity, 10);
        }
    }
    for (entity, amount) in writes.hurts {
        if crate::package_entity::is(entity) {
            crate::package_entity::destroy(host, entity);
            continue;
        }
        let _ = entity.hurt(host, "create:mechanical_saw", amount, None, None);
    }
    for (sound, at, volume, pitch) in writes.sounds {
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
    }
}

/// `SawBlock.useItemOn` with an empty hand: hands over whatever is inside.
pub fn take_items(host: &mut dyn ServerHost, pos: Pos, player: u128) {
    let items = state()
        .lock()
        .ok()
        .and_then(|mut st| st.storage.saws.get_mut(&pos).map(SawState::take_all))
        .unwrap_or_default();
    let Some(player) = host.player(player) else { return };
    for item in items {
        if let Some(stack) = item.stack(host) {
            let _ = player.give_stack(host, stack);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Trees
// ---------------------------------------------------------------------------------------------

/// `minecraft:logs` and mushroom stems.
fn is_log(id: &str) -> bool {
    ["_log", "_wood", "_hyphae", "crimson_stem", "warped_stem", ":mushroom_stem"]
        .iter()
        .any(|end| id.ends_with(end))
}

fn tree_block(state: &str) -> TreeBlock {
    let id = state.split('[').next().unwrap_or(state);
    let stem = match id {
        "minecraft:mangrove_roots" => TreeStem::Root,
        "minecraft:bamboo" | "minecraft:cactus" | "minecraft:sugar_cane" | "minecraft:kelp"
        | "minecraft:kelp_plant" => TreeStem::VerticalPlant,
        "minecraft:chorus_plant" | "minecraft:chorus_flower" => TreeStem::Chorus,
        _ if is_log(id) => TreeStem::Log,
        _ => TreeStem::None,
    };
    let distance = state
        .split_once("distance=")
        .filter(|_| id != "minecraft:scaffolding")
        .and_then(|(_, rest)| rest.split([',', ']']).next()?.parse().ok());
    TreeBlock {
        stem,
        leaf_distance: distance,
        nondecaying_leaf_radius: match id {
            "minecraft:red_mushroom_block" => Some(2),
            "minecraft:brown_mushroom_block" | "minecraft:nether_wart_block"
            | "minecraft:warped_wart_block" | "minecraft:weeping_vines"
            | "minecraft:weeping_vines_plant" => Some(3),
            _ => None,
        },
        attachment: matches!(
            id,
            "minecraft:bee_nest" | "minecraft:cocoa" | "minecraft:mangrove_propagule"
                | "minecraft:moss_carpet" | "minecraft:shroomlight" | "minecraft:vine"
        ),
    }
}

/// `SawBlockEntity.isSawable`.
pub fn is_sawable(state: &str) -> bool {
    let id = state.split('[').next().unwrap_or(state);
    id != "minecraft:chorus_flower" && tree_block(state).stem != TreeStem::None
        || id.ends_with("_leaves")
        || matches!(id, "minecraft:pumpkin" | "minecraft:melon")
}

/// The rest of the tree, after the block at `cut` broke (`TreeCutter.findTree`, `destroyBlocks`).
/// `drop` gets what falls, and where from.
pub fn fell(
    host: &mut dyn ServerHost,
    level: LevelRef,
    cut: Pos,
    broken: &str,
    drop: &mut dyn FnMut(&mut dyn ServerHost, Pos, ItemStack),
) {
    let tree = find_tree(cut, tree_block(broken), 384, 65_536, |p| {
        Some(block_string(host, level, p).map_or_else(TreeBlock::default, |s| tree_block(&s)))
    });
    let Ok(tree) = tree else { return };
    let parts: Vec<(TreePart, Pos)> = tree.actions().collect();
    for (part, pos) in parts {
        let Some(old) = level.block_state(host, pos) else { continue };
        let name = host.block_state_string(old).unwrap_or_default();
        if parse_state_str(&name).id == "minecraft:air" {
            continue;
        }
        let roll = state().lock().map_or(1, |mut st| st.belt_random.next(1024));
        if (roll as f32) < part.particles_chance() * 1024.0 {
            let _ = level.block_break_effect(host, pos, old);
        }
        let drops = level.block_drops(host, pos, None, None).ok().flatten().unwrap_or_default();
        let wet = name.contains("waterlogged=true") || name.starts_with("minecraft:kelp");
        let left = if wet { "minecraft:water" } else { "minecraft:air" };
        if let Some(left) = host.block_state_id(left) {
            let _ = level.set_block(
                host,
                pos,
                left,
                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
            );
        }
        for stack in drops {
            drop(host, pos, stack);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PLAIN: fn(Option<&HeldItem>, &str) -> bool = |filter, id| filter.is_none_or(|f| f.item_id == id);

    #[test]
    fn logs_become_stripped_logs_then_six_planks() {
        for (input, output, count) in [
            ("minecraft:oak_log", "minecraft:stripped_oak_log", 1),
            ("minecraft:stripped_oak_log", "minecraft:oak_planks", 6),
            ("create:andesite_alloy", "create:shaft", 6),
        ] {
            let found = recipes(input, None, &PLAIN);
            assert!(found.iter().any(|r| r.output == output && r.count == count), "{input}");
        }
        assert!(SAW_RECIPES.is_sorted_by_key(|r| r.0));
    }

    #[test]
    fn the_filter_picks_the_result() {
        let mut saw = SawState {
            filter: Some(HeldItem::new("minecraft:oak_slab", 1)),
            ..SawState::default()
        };
        for _ in 0..2 {
            saw.insert(HeldItem::new("minecraft:oak_planks", 1), &PLAIN);
            saw.apply(&PLAIN);
            let out = saw.take_all();
            assert_eq!((out[0].item_id.as_str(), out[0].count), ("minecraft:oak_slab", 2));
        }
        // Nothing makes slabs out of logs, so the log passes through.
        saw.insert(HeldItem::new("minecraft:oak_log", 1), &PLAIN);
        assert_eq!(saw.cycle.duration, 10.0);
    }

    #[test]
    fn the_filter_slot_sits_beside_the_blade() {
        let state = |along, flipped| {
            format!("create:mechanical_saw[axis_along_first={along},facing=up,flipped={flipped}]")
        };
        assert_eq!(filter_slot(&state(true, false)).unwrap().centre, [0.6875, 0.78125, 0.5]);
        assert_eq!(filter_slot(&state(false, true)).unwrap().centre, [0.5, 0.78125, 0.3125]);
        assert!(filter_slot("create:mechanical_saw[facing=north,flipped=false]").is_none());
    }

    #[test]
    fn one_item_at_a_time_and_unknown_items_pass_through() {
        let mut saw = SawState::default();
        assert!(saw.insert(HeldItem::new("minecraft:diamond", 1), &PLAIN));
        assert!(!saw.insert(HeldItem::new("minecraft:diamond", 1), &PLAIN));
        assert_eq!(saw.cycle.duration, 10.0);
        saw.apply(&PLAIN);
        assert_eq!(saw.take_all()[0].item_id, "minecraft:diamond");
        assert!(saw.is_empty());
    }

    #[test]
    fn only_plants_and_wood_are_sawable() {
        for yes in ["minecraft:oak_log[axis=y]", "minecraft:oak_leaves[distance=1]", "minecraft:cactus[age=0]"] {
            assert!(is_sawable(yes), "{yes}");
        }
        for no in ["minecraft:stone", "minecraft:oak_sapling", "minecraft:melon_stem[age=1]", "minecraft:oak_planks"] {
            assert!(!is_sawable(no), "{no}");
        }
        assert_eq!(tree_block("minecraft:oak_leaves[distance=3,persistent=false]").leaf_distance, Some(3));
    }
}
