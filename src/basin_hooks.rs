//! Basins, and the Mechanical Mixers and Presses working on them (`BasinBlock`,
//! `BasinBlockEntity`, `BasinOperatingBlockEntity`, `MechanicalMixerBlockEntity`,
//! `MechanicalPressBlockEntity`).
use std::collections::{HashMap, HashSet};

use mod_api::*;

use crate::basin_recipes::{COMPACTING, MIXING};
use crate::belt_hooks::{self, BeltRandom, block_string, to_stack};
use crate::belts::BeltSegment;
use crate::engine::basin::{
    Basin, Context, DEFAULT_MIXER_MINIMUM_RPM, Fluid, FluidLevel, FluidRequest, Heat, HeatRequirement, Item,
    ITEM_SLOTS, OutputMode, Recipe, RecipeKind, Roll, TANK_CAPACITY,
};
use crate::engine::burner;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::{PressCycle, PressMode};
use crate::fan_hooks::unit;
use crate::funnel_hooks::Target;
use crate::funnels::{FunnelState, Slot, insert_stacked};
use crate::recipes::{HeldItem, ItemKind, MachineStorage};
use crate::tunnels::{HORIZONTAL, above, add, below};
use crate::{CreateState, consume_held_in_survival, make_stack, state};

pub const ID: &str = "create:basin";
pub const MIXER: &str = "create:mechanical_mixer";
pub const PRESS: &str = "create:mechanical_press";
/// `OUTPUT_ANIMATION_TIME`
pub const OUTPUT_TIME: u8 = 10;
/// The input and output halves of `itemCapability`.
pub const SLOTS: usize = ITEM_SLOTS * 2;

/// One recipe of a Mixer or a Press, by plain item id. Each ingredient lists all it takes.
#[derive(Debug)]
pub struct BasinRecipe {
    /// Only for the tests and whoever reads the table.
    #[allow(dead_code)]
    pub id: &'static str,
    pub crafting: bool,
    pub items: &'static [&'static [&'static str]],
    pub fluids: &'static [(&'static str, u32)],
    pub results: &'static [(&'static str, u32)],
    pub fluid_results: &'static [(&'static str, u32)],
    pub heat: HeatRequirement,
    pub duration: i32,
}

/// `(full, empty, fluid, amount)`: `GenericItemEmptying`, except for potions.
const EMPTYING: &[(&str, &str, &str, u32)] = &[
    ("minecraft:water_bucket", "minecraft:bucket", "minecraft:water", 1000),
    ("minecraft:lava_bucket", "minecraft:bucket", "minecraft:lava", 1000),
    ("minecraft:milk_bucket", "minecraft:bucket", "minecraft:milk", 1000),
    ("create:chocolate_bucket", "minecraft:bucket", "create:chocolate", 1000),
    ("create:honey_bucket", "minecraft:bucket", "create:honey", 1000),
    ("minecraft:honey_bottle", "minecraft:glass_bottle", "create:honey", 250),
    ("create:builders_tea", "minecraft:glass_bottle", "create:tea", 250),
];

/// `(item, fluid, amount, result)`: Create's filling recipes, next to the items above.
const FILLING: &[(&str, &str, u32, &str)] = &[
    ("create:blaze_cake_base", "minecraft:lava", 250, "create:blaze_cake"),
    ("minecraft:sweet_berries", "create:chocolate", 250, "create:chocolate_glazed_berries"),
    ("minecraft:dirt", "minecraft:water", 500, "minecraft:grass_block"),
    ("minecraft:apple", "create:honey", 250, "create:honeyed_apple"),
    ("minecraft:bread", "minecraft:milk", 250, "create:sweet_roll"),
    // `GenericItemFilling`: a water bottle.
    ("minecraft:glass_bottle", "minecraft:water", 250, "minecraft:potion"),
];

pub fn emptied(item: &str) -> Option<&'static (&'static str, &'static str, &'static str, u32)> {
    EMPTYING.iter().find(|e| e.0 == item)
}

/// What `item` becomes when filled, and with how much. `GenericItemFilling`.
pub fn filled(item: &str, fluid: &str) -> Option<(&'static str, u32)> {
    let back = EMPTYING.iter().find(|e| e.1 == item && e.2 == fluid).map(|e| (e.0, e.3));
    back.or_else(|| FILLING.iter().find(|f| f.0 == item && f.1 == fluid).map(|f| (f.3, f.2)))
}

pub fn can_be_filled(item: &str) -> bool {
    EMPTYING.iter().any(|e| e.1 == item) || FILLING.iter().any(|f| f.0 == item)
}

/// `Item.getCraftingRemainingItem`
fn remainder(item: &str) -> Option<&'static str> {
    match item {
        "minecraft:dragon_breath" => Some("minecraft:glass_bottle"),
        "create:builders_tea" => None,
        _ => emptied(item).map(|e| e.1),
    }
}

/// One tank as drawn: `SmartFluidTankBehaviour.TankSegment`.
#[derive(Clone, Debug, Default)]
pub struct Segment {
    pub fluid: Option<String>,
    pub level: FluidLevel,
}

#[derive(Clone, Debug)]
pub struct BasinState {
    pub core: Basin<ItemKind, String>,
    /// The recipe filter: only recipes with this result are made.
    pub filter: Option<HeldItem>,
    /// The side it pours out of, as its block shows. `None` is down: things stay inside.
    pub facing: Option<Dir>,
    /// `preferredSpoutput` and `disabledSpoutputs`, both set with a Wrench.
    pub preferred: Option<Dir>,
    pub disabled: Vec<Dir>,
    /// `contentsChanged`
    pub changed: bool,
    lazy: u8,
    backup: i32,
    /// The two input tanks, then the two output tanks.
    pub segments: [Segment; 4],
    /// `visualizedOutputItems`, with the ticks left.
    pub leaving: Vec<(String, u8)>,
    /// `ingredientRotation` in degrees, a tick ago and now.
    pub rotation: [f32; 2],
    spin: f32,
}

impl Default for BasinState {
    fn default() -> Self {
        Self {
            core: Basin::default(),
            filter: None,
            facing: None,
            preferred: None,
            disabled: Vec::new(),
            changed: true,
            lazy: 0,
            backup: 20,
            segments: Default::default(),
            leaving: Vec::new(),
            rotation: [0.0; 2],
            spin: 0.0,
        }
    }
}

impl BasinState {
    /// `isEmpty`
    pub fn is_empty(&self) -> bool {
        (0..SLOTS).all(|s| self.core.item(s).is_none()) && (0..4).all(|t| self.core.fluid(t).is_none())
    }

    /// `ItemHandlerHelper.insertItem` into the input: how many are left.
    pub fn insert(&mut self, kind: impl Into<ItemKind>, count: u32, maximum: u32, simulate: bool) -> u32 {
        let mut left = Item { key: kind.into(), count, maximum };
        for slot in 0..ITEM_SLOTS {
            if left.count == 0 {
                break;
            }
            left = self.put(slot, left, false, simulate);
        }
        left.count
    }

    pub fn put(&mut self, slot: usize, stack: Item<ItemKind>, packages: bool, simulate: bool) -> Item<ItemKind> {
        let before = stack.count;
        let left = if packages {
            self.core.insert_from_package(slot, stack, simulate)
        } else {
            self.core.insert_input(slot, stack, simulate)
        };
        self.changed |= !simulate && left.count != before;
        left
    }

    /// `extractItem` from either half.
    pub fn take(&mut self, slot: usize, amount: u32, simulate: bool) -> u32 {
        let half = if slot < ITEM_SLOTS { &mut self.core.input } else { &mut self.core.output };
        let Some(place) = half.get_mut(slot % ITEM_SLOTS) else { return 0 };
        let Some(held) = place else { return 0 };
        let n = held.count.min(amount).min(held.maximum);
        if !simulate && n > 0 {
            held.count -= n;
            if held.count == 0 {
                *place = None;
            }
            self.changed = true;
        }
        n
    }

    /// Pours `amount` in, all of it or nothing.
    pub fn fill(&mut self, fluid: &str, amount: u32) -> bool {
        let fluid = Fluid { key: fluid.to_owned(), amount };
        let fits = self.core.fill_input_fluid(&fluid, true) == amount;
        if fits {
            self.core.fill_input_fluid(&fluid, false);
            self.changed = true;
        }
        fits
    }

    /// The first fluid that can be drawn off, and how much of it.
    pub fn first_fluid(&self) -> Option<(String, u32)> {
        (0..4).find_map(|t| self.core.fluid(t)).map(|f| (f.key.clone(), f.amount))
    }

    pub fn drain(&mut self, fluid: &str, amount: u32) {
        let fluid = Fluid { key: fluid.to_owned(), amount };
        self.core.drain_fluid(FluidRequest::Exact(&fluid), false);
        self.changed = true;
    }

    /// Everything a player's hand takes out.
    fn take_items(&mut self) -> Vec<HeldItem> {
        let halves = self.core.input.iter_mut().chain(&mut self.core.output);
        halves.filter_map(Option::take).filter(|i| i.count > 0).map(held).collect()
    }

    /// `destroy`: what a broken Basin drops.
    pub fn take_all(&mut self) -> Vec<HeldItem> {
        let mut all = self.take_items();
        all.extend(self.core.overflow.drain(..).map(held));
        all
    }

    /// `BasinBlockEntity.onWrenched`. The next tick finds the new side.
    fn wrenched(&mut self, face: Dir) {
        self.disabled.retain(|d| *d != face);
        if self.facing.unwrap_or(Dir::Down) == face {
            if self.preferred == Some(face) {
                self.preferred = None;
            }
            self.disabled.push(face);
        } else {
            self.preferred = Some(face);
        }
        self.lazy = 10;
    }

    fn tick_display(&mut self, stirred: bool) {
        for (_, ticks) in &mut self.leaving {
            *ticks -= 1;
        }
        self.leaving.retain(|(_, ticks)| *ticks > 0);
        self.spin += (if stirred { 20.0 } else { 0.0 } - self.spin) * 0.1;
        let now = self.rotation[1] % 360.0;
        self.rotation = [now, now + self.spin];
        for (i, segment) in self.segments.iter_mut().enumerate() {
            // The engine lists the output tanks first.
            let fluid = self.core.fluid((i + 2) % 4);
            if let Some(fluid) = fluid {
                segment.fluid = Some(fluid.key.clone());
            }
            segment.level.speed = 0.25;
            segment.level.target = fluid.map_or(0.0, |f| f.amount as f32 / TANK_CAPACITY as f32);
            segment.level.tick();
        }
    }

    /// The fluids as `BasinRenderer` draws them, each with its amount.
    pub fn drawn_fluids(&self, partial: f32) -> Vec<(&str, f32)> {
        let units = |s: &Segment| s.level.at(partial) * TANK_CAPACITY as f32;
        let filled = self.segments.iter().filter(|s| units(s) >= 1.0);
        filled.filter_map(|s| Some((s.fluid.as_deref()?, units(s)))).collect()
    }

    /// `BasinRecipe.match`
    fn matches(&mut self, host: &dyn Host, recipe: &'static BasinRecipe, random: &mut BeltRandom) -> bool {
        // Most recipes fail here, before anything is looked up.
        let present = |any: &&[&str]| (0..SLOTS).any(|s| self.core.item(s).is_some_and(|i| any.contains(&i.key.id.as_str())));
        if !recipe.items.iter().all(present) {
            return false;
        }
        let filter = self.filter.as_ref();
        let passes = match recipe.results.first() {
            Some((result, _)) => crate::filters::passes_id(host, filter, result),
            None => recipe.fluid_results.first().is_some_and(|f| crate::filters::passes_fluid(host, filter, f.0)),
        };
        if !passes {
            return false;
        }
        let engine = recipe.engine(host);
        self.core.match_recipe(&engine, true, true, &mut Kitchen { recipe, host, random }).success()
    }
}

fn held(item: Item<ItemKind>) -> HeldItem {
    HeldItem::from_kind(item.key, item.count)
}

fn max_stack(host: &dyn Host, id: &str) -> u32 {
    make_stack(host, id, 1).and_then(|s| host.max_stack_size(s.item())).unwrap_or(64)
}

impl BasinRecipe {
    fn engine(&self, host: &dyn Host) -> Recipe<ItemKind, String> {
        let roll = |(id, count): &(&str, u32)| Roll {
            stack: Item { key: (*id).into(), count: *count, maximum: max_stack(host, id) },
            chance: 1.0,
        };
        Recipe {
            kind: if self.crafting { RecipeKind::Crafting } else { RecipeKind::Basin },
            item_ingredients: self.items.len(),
            fluid_amounts: self.fluids.iter().map(|f| f.1).collect(),
            outputs: self.results.iter().map(roll).collect(),
            fluid_outputs: self.fluid_results.iter().map(|f| Fluid { key: f.0.to_owned(), amount: f.1 }).collect(),
            heat: self.heat,
            duration: self.duration,
        }
    }
}

struct Kitchen<'a> {
    recipe: &'static BasinRecipe,
    host: &'a dyn Host,
    random: &'a mut BeltRandom,
}

impl Context<ItemKind, String> for Kitchen<'_> {
    fn item_matches(&mut self, ingredient: usize, stack: &Item<ItemKind>) -> bool {
        self.recipe.items[ingredient].contains(&stack.key.id.as_str())
    }

    fn fluid_matches(&mut self, ingredient: usize, stack: &Fluid<String>) -> bool {
        self.recipe.fluids[ingredient].0 == stack.key
    }

    fn remainder(&mut self, unit: &Item<ItemKind>) -> Option<Item<ItemKind>> {
        let id = remainder(&unit.key.id)?;
        Some(Item { key: id.into(), count: 1, maximum: max_stack(self.host, id) })
    }

    fn random(&mut self) -> f32 {
        unit(self.random)
    }
}

/// `BasinOperatingBlockEntity`, the part a Mixer and a Press share.
#[derive(Clone, Debug, Default)]
pub struct Operator {
    recipe: Option<&'static BasinRecipe>,
    /// `basinChecker`
    check: bool,
    /// `basinRemoved`
    removed: bool,
    /// The speed a tick ago.
    rpm: f32,
}

/// Changes to make once the state lock is released.
#[derive(Default)]
pub struct BasinWrites {
    facings: Vec<(Pos, &'static str)>,
    discards: Vec<EntityRef>,
    shrinks: Vec<(EntityRef, ItemStack)>,
    sounds: Vec<(&'static str, Pos, f32, f32)>,
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: BasinWrites) {
    for (pos, facing) in writes.facings {
        // It may have been broken since.
        if block_string(host, level, pos).is_some_and(|s| s.starts_with(ID))
            && let Some(block) = host.block_state_id(&format!("{ID}[facing={facing}]"))
        {
            let _ = level.set_block(host, pos, block, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        }
    }
    for entity in writes.discards {
        let _ = entity.discard(host);
    }
    for (entity, stack) in writes.shrinks {
        if let Some(item) = host.item_entity(entity) {
            let _ = item.set_stack(host, stack);
        }
    }
    for (sound, pos, volume, pitch) in writes.sounds {
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
    }
}

fn facing_of(state: &str) -> Option<Dir> {
    HORIZONTAL.into_iter().find(|d| state.contains(&format!("facing={}", name(*d))))
}

fn name(dir: Dir) -> &'static str {
    match dir {
        Dir::North => "north",
        Dir::South => "south",
        Dir::West => "west",
        Dir::East => "east",
        _ => "down",
    }
}

/// `BasinBlock.canOutputTo`
fn can_output_to(host: &dyn Host, level: LevelRef, st: &CreateState, basin: Pos, side: Dir) -> bool {
    let beside = add(basin, side.vector());
    let output = below(beside);
    let Some(state) = block_string(host, level, beside) else { return false };
    let against = |facing: Option<Dir>| facing == Some(side.opposite());
    if let Some(funnel) = FunnelState::from_state(&state) {
        if funnel.facing == side {
            return false;
        }
    } else {
        let shape = level
            .block_state(host, beside)
            .and_then(|s| level.block_shape(host, s, beside, BlockShapeKind::Collision));
        if shape.is_some_and(|boxes| !boxes.is_empty()) {
            return false;
        }
        if st.belts.segment(output).is_some() {
            return st.belts.speed(output).is_none_or(|s| s == 0.0) || !against(st.belts.movement(output));
        }
    }
    let Some(state) = block_string(host, level, output) else { return false };
    if let Some(belt) = BeltSegment::from_state(&state) {
        // `BeltBlockEntity.canInsertFrom`
        use crate::engine::transport::Slope;
        return st.belts.speed(output).is_some_and(|s| s != 0.0)
            && !matches!(belt.slope, Slope::Sideways | Slope::Vertical)
            && !against(st.belts.movement(output));
    }
    if let Some(chute) = st.storage.chutes.get(output) {
        return chute.open_to_input;
    }
    if FunnelState::from_state(&state).is_some() || state.starts_with(crate::saw::ID) {
        return crate::tunnels::takes_items(&state);
    }
    if state.starts_with(crate::crusher::ID) {
        return crate::crusher::takes_from_side(&state, side);
    }
    matches!(state.split('[').next(), Some("create:depot" | "create:basin" | "create:millstone" | "create:item_drain"))
}

/// `Target` for the block at `pos`, entered from its `side`, as `tryClearingSpoutputOverflow` finds
/// it. A funnel stands for what it hangs on.
fn destination<'a>(
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    st: &'a mut CreateState,
    pos: Pos,
    side: Dir,
) -> Option<Target<'a>> {
    let funnel = block_string(host, level, pos).and_then(|s| FunnelState::from_state(&s));
    let angle = st.belt_random.next(360) as i32;
    let (from, facing) = match funnel {
        Some(funnel) => (pos, funnel.facing),
        None => (add(pos, side.vector()), side),
    };
    let CreateState { storage, belts, item_names, .. } = st;
    Target::find(host, level, storage, Some(belts), item_names, angle, from, facing)
}

/// `updateSpoutput`
fn update_spout(host: &dyn Host, level: LevelRef, st: &CreateState, pos: Pos, basin: &mut BasinState, writes: &mut BasinWrites) {
    let open = |side: Dir| can_output_to(host, level, st, pos, side);
    let mut facing = HORIZONTAL.into_iter().filter(|d| open(*d) && !basin.disabled.contains(d)).last();
    if let Some(wanted) = basin.preferred.filter(|d| d.axis() != Axis::Y && open(*d)) {
        facing = Some(wanted);
    }
    if facing == basin.facing {
        return;
    }
    basin.facing = facing;
    writes.facings.push((pos, facing.map_or("down", name)));
    if facing.is_none() {
        return;
    }
    set_mode(host, level, st, pos, basin);
    // What waited inside leaves now.
    if let OutputMode::Spout { item_destination, fluid_destination } = basin.core.mode {
        if item_destination {
            let waiting: Vec<_> = basin.core.output.iter_mut().filter_map(Option::take).collect();
            basin.core.overflow.extend(waiting);
        }
        if fluid_destination {
            let waiting: Vec<_> = basin.core.output_fluids.iter_mut().filter_map(Option::take).collect();
            basin.core.fluid_overflow.extend(waiting);
        }
    }
    basin.changed = true;
}

/// Whether the outputs stay inside or go to a block, and what that block takes.
fn set_mode(host: &dyn Host, level: LevelRef, st: &CreateState, pos: Pos, basin: &mut BasinState) {
    let Some(side) = basin.facing else {
        basin.core.mode = OutputMode::Internal;
        return;
    };
    let output = below(add(pos, side.vector()));
    let state = block_string(host, level, output).unwrap_or_default();
    basin.core.mode = OutputMode::Spout {
        // Only sides that can take items are ever chosen.
        item_destination: belt_hooks::takes_from_machine(host, level, st, output)
            || FunnelState::from_state(&state).is_some(),
        fluid_destination: state.starts_with(ID),
    };
}

/// `tryClearingSpoutputOverflow`
fn clear_overflow(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos, basin: &mut BasinState) {
    let Some(side) = basin.facing else {
        st.dropped_items.extend(basin.core.overflow.drain(..).map(|i| (pos, held(i))));
        basin.core.fluid_overflow.clear();
        basin.changed = true;
        return;
    };
    let output = below(add(pos, side.vector()));
    let mut waiting = std::mem::take(&mut basin.core.overflow);
    for item in &mut waiting {
        crate::ensure_item_cache(host, st);
        let Some(stack) = HeldItem::from_kind(item.key.clone(), 1).stack(host).and_then(|s| to_stack(host, &s)) else { continue };
        if st.funnels.get(output).is_some_and(|f| !f.passes(&*host, &stack.payload)) {
            continue;
        }
        let stack = crate::engine::transport::Stack { count: item.count, ..stack };
        let Some(mut target) = destination(host, level, st, output, side.opposite()) else { break };
        let left = insert_stacked(&mut target, &stack, false).count;
        target.finish();
        if left != item.count {
            if basin.leaving.len() < 3 {
                basin.leaving.push((item.key.id.clone(), OUTPUT_TIME));
            }
            item.count = left;
            basin.changed = true;
        }
    }
    waiting.retain(|i| i.count > 0);
    basin.core.overflow = waiting;
    if let Some(into) = st.storage.basins.get_mut(&output) {
        let before = basin.core.fluid_overflow.len();
        basin.core.fluid_overflow.retain(|f| !into.fill(&f.key, f.amount));
        basin.changed |= basin.core.fluid_overflow.len() != before;
    }
}

/// `BasinBlock.updateEntityAfterFallOn`: an item lying in a Basin, or on its rim, goes in.
fn pick_up(
    host: &dyn Host,
    st: &mut CreateState,
    items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut BasinWrites,
) {
    for (i, (entity, stack, at)) in items.iter().enumerate() {
        let pos = at.map(|v| v.floor() as i32);
        let height = at[1] - f64::from(pos[1]);
        // The two floors of `BASIN_COLLISION_SHAPE`.
        let landed = [5.0, 13.0].iter().any(|floor| (height - floor / 16.0).abs() < 0.01);
        if !landed || taken.contains(&i) || !st.known_basins.contains(&pos) {
            continue;
        }
        let kind = HeldItem::of(host, stack).kind();
        let maximum = host.max_stack_size(stack.item()).unwrap_or(64);
        let left = st.storage.basins.entry(pos).or_default().insert(kind, stack.count(), maximum, false);
        if left == 0 {
            writes.discards.push(*entity);
            taken.insert(i);
        } else if left < stack.count() {
            writes.shrinks.extend(stack.clone().shrink(stack.count() - left).map(|s| (*entity, s)));
            taken.insert(i);
        }
    }
}

/// `BasinBlockEntity.tick`, for every Basin. Before the Mixers and Presses.
pub fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut BasinWrites,
) {
    pick_up(host, st, items, taken, writes);
    let known: Vec<Pos> = st.known_basins.iter().copied().collect();
    for pos in known {
        let Some(block) = block_string(host, level, pos).filter(|s| s.starts_with(ID)) else { continue };
        let mut basin = std::mem::take(st.storage.basins.entry(pos).or_default());
        basin.facing = facing_of(&block);
        basin.core.heat = match st.burners.get(&below(pos)).map(|b| b.burner.heat) {
            Some(burner::Heat::Smouldering) => Heat::Smouldering,
            Some(burner::Heat::Fading) => Heat::Fading,
            Some(burner::Heat::Kindled) => Heat::Kindled,
            Some(burner::Heat::Seething) => Heat::Seething,
            // What else warms a boiler is never enough for a recipe.
            _ => Heat::None,
        };
        // `lazyTick`
        basin.lazy += 1;
        if basin.lazy >= 10 {
            basin.lazy = 0;
            update_spout(host, level, st, pos, &mut basin, writes);
            basin.backup -= 1;
            if basin.backup < 0 {
                basin.backup = 20;
                basin.changed |= !basin.is_empty();
            }
        }
        set_mode(host, level, st, pos, &mut basin);
        let operator = above(above(pos));
        let stirred = st.kinetics.nodes.get(&operator).is_some_and(|n| n.block_id == MIXER && n.mixer.running && n.mixer.ticks <= 20);
        basin.tick_display(stirred);
        if !basin.core.can_continue_processing() {
            clear_overflow(host, level, st, pos, &mut basin);
        }
        if std::mem::take(&mut basin.changed) {
            if let Some(node) = st.kinetics.nodes.get_mut(&operator) {
                node.operator.check = true;
            }
            // Basins pouring into this one may go on.
            for side in HORIZONTAL {
                if let Some(other) = st.storage.basins.get_mut(&add(above(pos), side.vector()))
                    && other.facing == Some(side.opposite())
                {
                    other.changed = true;
                }
            }
        }
        st.storage.basins.insert(pos, basin);
    }
}

/// `getMatchingRecipes`, the first of them.
fn find_recipe(host: &dyn Host, st: &mut CreateState, pos: Pos, list: &'static [BasinRecipe]) -> Option<&'static BasinRecipe> {
    let CreateState { storage, belt_random, .. } = st;
    let basin = storage.basins.get_mut(&pos)?;
    if basin.is_empty() || !basin.core.can_continue_processing() {
        return None;
    }
    list.iter().find(|r| basin.matches(host, r, belt_random))
}

/// `matchBasinRecipe` with `canContinueProcessing`.
fn goes_on(host: &dyn Host, st: &mut CreateState, pos: Pos, recipe: Option<&'static BasinRecipe>) -> bool {
    let CreateState { storage, belt_random, .. } = st;
    let (Some(basin), Some(recipe)) = (storage.basins.get_mut(&pos), recipe) else { return false };
    basin.core.can_continue_processing() && basin.matches(host, recipe, belt_random)
}

/// `applyBasinRecipe`: whether the same recipe goes on right away.
fn apply_recipe(host: &dyn Host, st: &mut CreateState, pos: Pos, recipe: Option<&'static BasinRecipe>) -> bool {
    let CreateState { storage, belt_random, .. } = st;
    let (Some(basin), Some(recipe)) = (storage.basins.get_mut(&pos), recipe) else { return false };
    let was_empty = basin.core.can_continue_processing();
    let engine = recipe.engine(host);
    if !basin.core.apply(&engine, false, &mut Kitchen { recipe, host, random: belt_random }).success() {
        return false;
    }
    basin.changed = true;
    was_empty && basin.matches(host, recipe, belt_random)
}

/// The start of `BasinOperatingBlockEntity.tick` and `updateBasin`, for every Mixer and Press.
/// Returns those that go on ticking.
fn tick_operators(host: &dyn Host, st: &mut CreateState, id: &str, minimum: f32, list: &'static [BasinRecipe]) -> Vec<Pos> {
    let machines: Vec<Pos> = st.kinetics.nodes.iter().filter(|(_, n)| n.block_id == id).map(|(p, _)| *p).collect();
    let mut ticking = Vec::new();
    for pos in machines {
        let basin = below(below(pos));
        let there = st.known_basins.contains(&basin);
        let Some(node) = st.kinetics.nodes.get_mut(&pos) else { continue };
        if node.rpm != node.operator.rpm {
            node.operator.rpm = node.rpm;
            node.operator.removed = false;
            node.operator.check = true;
        }
        if std::mem::take(&mut node.operator.removed) {
            node.mixer.basin_removed();
            node.press_cycle = PressCycle::default();
            continue;
        }
        ticking.push(pos);
        if !std::mem::take(&mut node.operator.check) || !there {
            continue;
        }
        let running = node.mixer.running || node.press_cycle.running;
        if node.rpm == 0.0 || node.rpm.abs() < minimum || running {
            continue;
        }
        let Some(recipe) = find_recipe(host, st, basin, list) else { continue };
        if let Some(node) = st.kinetics.nodes.get_mut(&pos) {
            node.operator.recipe = Some(recipe);
            if id == MIXER {
                node.mixer.start();
            } else {
                start_press(node);
            }
        }
    }
    ticking
}

fn start_press(node: &mut crate::world_kinetics::KineticRecord) {
    node.press_mode = PressMode::Basin;
    node.press_cycle = PressCycle { running: true, ..PressCycle::default() };
    node.prev_press_ticks = 0;
}

/// `MechanicalMixerBlockEntity.tick`
pub fn tick_mixers(host: &dyn Host, st: &mut CreateState, writes: &mut BasinWrites) {
    for pos in tick_operators(host, st, MIXER, DEFAULT_MIXER_MINIMUM_RPM, MIXING) {
        let basin = below(below(pos));
        let Some(node) = st.kinetics.nodes.get(&pos) else { continue };
        let (mut mixer, rpm, recipe) = (node.mixer, node.rpm, node.operator.recipe);
        let duration = recipe.map_or(0, |r| r.duration);
        let events = mixer.tick(rpm, DEFAULT_MIXER_MINIMUM_RPM, duration, || apply_recipe(host, st, basin, recipe));
        let slow = rpm.abs() < 65.0;
        if events.initialized_processing
            && st.storage.basins.get(&basin).is_some_and(|b| b.first_fluid().is_some())
        {
            let sound = "minecraft:block.bubble_column.whirlpool_ambient";
            writes.sounds.push((sound, pos, 0.75, if slow { 0.75 } else { 1.5 }));
        }
        if mixer.running && mixer.ticks == 20 {
            // `AllSoundEvents.MIXING`
            if !slow || st.tick_counter % 2 != 0 {
                for sound in ["minecraft:block.gilded_blackstone.break", "minecraft:block.netherrack.break"] {
                    writes.sounds.push((sound, pos, 0.125 * 0.75, 0.5));
                }
            }
            spill(st, pos, basin, rpm);
        }
        if let Some(node) = st.kinetics.nodes.get_mut(&pos) {
            node.mixer = mixer;
            node.operator.check |= events.schedule_basin_check;
        }
    }
}

/// `VecHelper.rotate` around Y.
fn turned(v: [f64; 3], degrees: f64) -> [f64; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [v[0] * cos + v[2] * sin, v[1], v[2] * cos - v[0] * sin]
}

/// `MechanicalMixerBlockEntity.renderParticles`. Splashes of the fluids are not ported.
fn spill(st: &mut CreateState, mixer: Pos, basin: Pos, rpm: f32) {
    let CreateState { storage, belt_random, basin_crumbs, .. } = st;
    let Some(basin) = storage.basins.get(&basin) else { return };
    for item in (0..SLOTS).filter_map(|s| basin.core.item(s)) {
        let offset = turned([0.0, 0.0, 0.25], f64::from(unit(belt_random)) * 360.0);
        let target = add_f(turned(offset, if rpm > 0.0 { 25.0 } else { -25.0 }), [0.0, 0.25, 0.0]);
        let at = std::array::from_fn(|i| f64::from(mixer[i]) + 0.5 + offset[i] - if i == 1 { 1.75 } else { 0.0 });
        let motion = std::array::from_fn(|i| target[i] - offset[i] + jitter(belt_random, 1.0 / 128.0));
        basin_crumbs.push((item.key.id.clone(), at, motion));
    }
}

fn add_f(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| a[i] + b[i])
}

/// One axis of `VecHelper.offsetRandomly`.
fn jitter(random: &mut BeltRandom, radius: f64) -> f64 {
    f64::from(unit(random) - 0.5) * 2.0 * radius
}

/// The Press's side of `BasinOperatingBlockEntity`, before its own tick.
pub fn tick_presses(host: &dyn Host, st: &mut CreateState) {
    tick_operators(host, st, PRESS, 0.0, COMPACTING);
}

/// `tryProcessInBasin`, with the head at the bottom.
pub fn press(host: &dyn Host, st: &mut CreateState, press: Pos) {
    let pos = below(below(press));
    let recipe = st.kinetics.nodes.get(&press).and_then(|n| n.operator.recipe);
    apply_recipe(host, st, pos, recipe);
    let CreateState { storage, belt_random, basin_crumbs, .. } = st;
    let Some(basin) = storage.basins.get(&pos) else { return };
    // `makeCompactingParticleEffect`, of what is still in the input.
    for item in basin.core.input.iter().flatten().filter(|i| i.count > 0) {
        for _ in 0..20 {
            let motion = [jitter(belt_random, 0.175), 0.25, jitter(belt_random, 0.175)];
            basin_crumbs.push((item.key.id.clone(), pos.map(|v| f64::from(v) + 0.5), motion));
        }
    }
}

/// `onPressingCompleted`
pub fn press_completed(host: &dyn Host, st: &mut CreateState, press: Pos) {
    let Some(node) = st.kinetics.nodes.get(&press) else { return };
    let (on_basin, recipe) = (node.press_mode == PressMode::Basin, node.operator.recipe);
    let again = on_basin && goes_on(host, st, below(below(press)), recipe);
    if let Some(node) = st.kinetics.nodes.get_mut(&press) {
        if again {
            start_press(node);
        } else {
            node.operator.check = true;
        }
    }
}

/// `BasinBlockEntity.onEmptied`
fn emptied_by_hand(st: &mut CreateState, pos: Pos) {
    if let Some(node) = st.kinetics.nodes.get_mut(&above(above(pos))) {
        node.operator.removed = true;
    }
}

/// The Basin at `pos` is gone, and drops what it held.
pub fn removed(st: &mut CreateState, pos: Pos) {
    st.known_basins.remove(&pos);
    if let Some(mut basin) = st.storage.basins.remove(&pos) {
        st.dropped_items.extend(basin.take_all().into_iter().map(|h| (pos, h)));
        emptied_by_hand(st, pos);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BasinClick {
    Filter,
    Wrench(Dir),
    /// Something to pour in or fill, whether or not that works out.
    Fluid,
    Sponge,
    Take,
}

/// `BasinValueBox`
pub fn slot(side: Dir) -> Slot {
    let [x, _, z] = side.vector();
    let out = 8.05 / 16.0;
    Slot {
        centre: [0.5 + x as f32 * out, 12.0 / 16.0, 0.5 + z as f32 * out],
        y_rot: crate::funnels::horizontal_angle(side) + 180.0,
        x_rot: 0.0,
    }
}

pub fn hits_slot(state: &str, pos: Pos, side: Dir, hit: [f64; 3]) -> bool {
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    state.starts_with(ID) && side.axis() != Axis::Y && crate::tunnels::hits(slot(side), local)
}

/// What a click on a Basin does. `None` leaves it to the item in hand, which includes all items
/// that hold no fluid: those are thrown in, not clicked in.
pub fn classify(state: &str, pos: Pos, item: Option<&str>, sneaking: bool, face: Dir, hit: [f64; 3]) -> Option<BasinClick> {
    if state.split('[').next() != Some(ID) || (sneaking && item.is_some()) {
        return None;
    }
    if !sneaking && hits_slot(state, pos, face, hit) && item != Some("create:wrench") {
        return Some(BasinClick::Filter);
    }
    match item {
        None => Some(BasinClick::Take),
        Some("create:wrench") => Some(BasinClick::Wrench(face)),
        Some("minecraft:sponge") => Some(BasinClick::Sponge),
        Some(item) => (emptied(item).is_some() || can_be_filled(item)).then_some(BasinClick::Fluid),
    }
}

/// `BasinBlock.useItemOn` and `onWrenched`. Returns false for a sponge with nothing to soak up.
pub fn click_server(server: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128, item: Option<&str>, click: BasinClick) -> bool {
    let creative = server.player(player).is_some_and(|p| p.is_creative(server).unwrap_or(false));
    let mut give = Vec::new();
    let (mut used, mut dry) = (false, false);
    {
        let Ok(mut st) = state().lock() else { return true };
        let st = &mut *st;
        st.known_basins.insert(pos);
        let mut basin = std::mem::take(st.storage.basins.entry(pos).or_default());
        match (click, item) {
            (BasinClick::Filter, _) => {
                st.pending_filters.push((pos, crate::funnel_hooks::FilterChange::Item { player }));
            }
            (BasinClick::Wrench(face), _) => {
                basin.wrenched(face);
            }
            (BasinClick::Fluid, Some(item)) => {
                let poured = emptied(item).filter(|e| basin.fill(e.2, e.3));
                let drawn = || {
                    let tanks = (0..4).filter_map(|t| basin.core.fluid(t));
                    tanks.clone().find_map(|f| Some((f.key.clone(), filled(item, &f.key).filter(|r| r.1 <= f.amount)?)))
                };
                if let Some(e) = poured {
                    used = true;
                    give.push(HeldItem::new(e.1, 1));
                } else if let Some((fluid, (result, amount))) = drawn() {
                    basin.drain(&fluid, amount);
                    used = true;
                    give.push(HeldItem::new(result, 1));
                }
            }
            (BasinClick::Sponge, _) => {
                dry = basin.core.drain_fluid(FluidRequest::Any(u32::MAX), false).returned.is_none();
                basin.changed = true;
            }
            (BasinClick::Take, _) => {
                give = basin.take_items();
                basin.changed = true;
                emptied_by_hand(st, pos);
            }
            _ => {}
        }
        st.storage.basins.insert(pos, basin);
    }
    if click == BasinClick::Take && !give.is_empty() {
        let pitch = 1.0 + state().lock().map_or(0.0, |mut st| unit(&mut st.belt_random));
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(server, "minecraft:entity.item.pickup", at, SoundSource::Players, 0.2, pitch);
    }
    if used {
        if creative {
            return true;
        }
        if let Some(item) = item {
            consume_held_in_survival(server, player, item);
        }
    }
    let left = crate::give_items(server, player, give);
    if let Ok(mut st) = state().lock() {
        st.dropped_items.extend(left.into_iter().map(|h| (pos, h)));
    }
    !dry
}

/// The filter slot of a Basin under the crosshair.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<Pos> {
    let CrosshairTarget::Block { pos, hit, state, .. } = host.crosshair_target()? else { return None };
    let pos = [pos.x, pos.y, pos.z];
    let side = Dir::from_vector(hit.face)?;
    let aimed = hits_slot(&host.block_state_string(state)?, pos, side, hit.point);
    (aimed && !host.is_key_down("key.keyboard.left.shift")).then_some(pos)
}

/// The particles queued by the server side.
pub fn show_crumbs(host: &mut dyn ClientHost) {
    let crumbs = state().lock().map(|mut st| std::mem::take(&mut st.basin_crumbs)).unwrap_or_default();
    let mut options = HashMap::new();
    for (id, at, motion) in crumbs {
        let known = options
            .entry(id)
            .or_insert_with_key(|id| make_stack(host, id, 1).and_then(|s| host.item_particle_options(&s)));
        if let Some(options) = known {
            host.add_particle(options, at, motion);
        }
    }
}

/// `BasinInventory` as funnels and belts see it.
impl MachineStorage {
    pub fn basin(&mut self, pos: Pos) -> &mut BasinState {
        self.basins.entry(pos).or_default()
    }
}

#[cfg(test)]
#[path = "basin_tests.rs"]
mod tests;
