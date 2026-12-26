//! Mechanical Crafters (`MechanicalCrafterBlock`, `MechanicalCrafterBlockEntity`,
//! `RecipeGridHandler`, `ConnectedInputHandler` and `EdgeInteractionHandler`).
use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::belt_hooks::{self, block_string, set_state, to_stack};
use crate::engine::crafter::{self as core, Cycle, GroupedItems, Layout, Phase, Pointing, Tick};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::fan_hooks::unit;
use crate::funnel_hooks::Target;
use crate::funnels::{Slot, horizontal_angle, insert_stacked};
use crate::recipes::HeldItem;
use crate::tunnels::{add, takes_items};
use crate::{CreateState, make_stack, state};
use mod_api::*;

pub const ID: &str = "create:mechanical_crafter";
const COVER: &str = "create:crafter_slot_cover";
pub const WRENCH: &str = "create:wrench";
/// `Direction.values()`
const SIDES: [Dir; 6] = [Dir::Down, Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East];

struct Recipe {
    pattern: &'static [&'static str],
    key: &'static [(char, &'static str)],
    result: (&'static str, u32),
    mirrored: bool,
}

/// `data/create/recipe/mechanical_crafting`
const RECIPES: [Recipe; 4] = [
    Recipe {
        pattern: &[" AAA ", "AAPAA", "APSPA", "AAPAA", " AAA "],
        key: &[('A', "create:andesite_alloy"), ('P', "#minecraft:planks"), ('S', "#c:stones")],
        result: ("create:crushing_wheel", 2),
        mirrored: false,
    },
    Recipe {
        pattern: &[" L ", " R ", "SSS", "SSS", " H "],
        key: &[
            ('L', "#c:ingots/brass"),
            ('R', "create:precision_mechanism"),
            ('S', "#c:rods/wooden"),
            ('H', "create:brass_hand"),
        ],
        result: ("create:extendo_grip", 1),
        mirrored: false,
    },
    Recipe {
        pattern: &["LRSSS", "CC   "],
        key: &[
            ('L', "create:andesite_alloy"),
            ('R', "create:precision_mechanism"),
            ('S', "create:fluid_pipe"),
            ('C', "#c:ingots/copper"),
        ],
        result: ("create:potato_cannon", 1),
        mirrored: true,
    },
    Recipe {
        pattern: &[" G ", "GEG", " P ", " B ", " O "],
        key: &[
            ('G', "#c:glass_blocks"),
            ('E', "#c:ender_pearls"),
            ('P', "create:precision_mechanism"),
            ('B', "#c:ingots/brass"),
            ('O', "#c:obsidians"),
        ],
        result: ("create:wand_of_symmetry", 1),
        mirrored: true,
    },
];

impl Recipe {
    /// `MechanicalCraftingRecipe.matches`. The grid is cropped to its items, so sizes must agree.
    fn matches<T>(&self, grid: &core::RecipeGrid<'_, T>, fits: &impl Fn(&str, &T) -> bool) -> bool {
        let width = self.pattern[0].len();
        if (grid.width, grid.height) != (width, self.pattern.len()) {
            return false;
        }
        let cell = |x: usize, y: usize, flip: bool| {
            let column = if flip { width - 1 - x } else { x };
            let sign = self.pattern[y].as_bytes()[column] as char;
            let wanted = self.key.iter().find(|k| k.0 == sign).map(|k| k.1);
            match (wanted, grid.get(x, y)) {
                (None, None) => true,
                (Some(wanted), Some(item)) => fits(wanted, item),
                _ => false,
            }
        };
        let all = |flip| (0..grid.height).all(|y| (0..width).all(|x| cell(x, y, flip)));
        all(false) || self.mirrored && all(true)
    }
}

/// `ConnectedInputHandler.ConnectedInput`: offsets from this crafter, to every crafter of the
/// group on the controller, and to the controller on the others.
#[derive(Clone, Debug, PartialEq)]
pub struct ConnectedInput {
    pub controller: bool,
    pub data: Vec<Pos>,
}

impl Default for ConnectedInput {
    fn default() -> Self {
        Self { controller: true, data: vec![[0; 3]] }
    }
}

fn minus(a: Pos, b: Pos) -> Pos {
    std::array::from_fn(|i| a[i] - b[i])
}

#[derive(Clone, Debug)]
pub struct Crafter<T> {
    pub layout: Layout,
    pub slot: Option<T>,
    pub grid: GroupedItems<T>,
    /// The items as they were before crafting, only shown.
    pub before: GroupedItems<T>,
    pub cycle: Cycle,
    pub input: ConnectedInput,
    pub covered: bool,
    pub powered: bool,
    /// The recipe was just crafted, and the grid just moved on: particles for the client.
    burst: bool,
    flash: bool,
}

impl<T> Crafter<T> {
    fn new(layout: Layout) -> Self {
        Self {
            layout,
            slot: None,
            grid: GroupedItems::default(),
            before: GroupedItems::default(),
            cycle: Cycle::default(),
            input: ConnectedInput::default(),
            covered: false,
            powered: true,
            burst: false,
            flash: false,
        }
    }

    pub fn is_idle(&self) -> bool {
        self.cycle.phase == Phase::Idle
    }
}

/// `MechanicalCrafterBlock`'s state.
pub fn layout(state: &str) -> Option<Layout> {
    let (id, props) = state.split_once('[')?;
    layout_from(id, |key| {
        props.trim_end_matches(']').split(',').find_map(|p| p.strip_prefix(key)?.strip_prefix('='))
    })
}

pub fn layout_from<'a>(id: &str, get: impl Fn(&str) -> Option<&'a str>) -> Option<Layout> {
    if id != ID {
        return None;
    }
    Some(Layout {
        facing: SIDES.into_iter().find(|d| Some(d.name()) == get("facing"))?,
        pointing: Pointing::from_name(get("pointing")?)?,
    })
}

/// `AllCTTypes.OMNIDIRECTIONAL`; corners are top left, top right, bottom left, bottom right.
fn omni_tile([up, down, left, right]: [bool; 4], [tl, tr, bl, br]: [bool; 4]) -> usize {
    let bit = usize::from;
    let borders = [up, down, left, right].iter().filter(|s| !**s).count();
    let mut x = bit(up) + 2 * bit(down);
    let mut y = bit(left) + 2 * bit(right);
    match borders {
        0 => {
            x += bit(tr) + 2 * bit(tl);
            y += bit(bl) + 2 * bit(br);
        }
        1 => {
            let (row, first, second) = match (right, left, down) {
                (false, ..) => (4, bl, tl),
                (_, false, _) => (5, br, tr),
                (.., false) => (6, tl, tr),
                _ => (7, bl, br),
            };
            if first || second {
                y = row;
                x = bit(first) + 2 * bit(second) - 1;
            }
        }
        2 if tl || tr || bl || br => x += 3,
        _ => {}
    }
    x + 8 * y
}

type Sound = (&'static str, Pos, f32, f32);

#[derive(Debug)]
pub struct Crafters<T> {
    map: BTreeMap<Pos, Crafter<T>>,
    /// Crafters that were just given an item.
    touched: Vec<Pos>,
    /// Crafters to start as if by redstone.
    starting: Vec<Pos>,
    drops: Vec<([f64; 3], T)>,
    sounds: Vec<Sound>,
}

impl<T> Default for Crafters<T> {
    fn default() -> Self {
        Self { map: BTreeMap::new(), touched: Vec::new(), starting: Vec::new(), drops: Vec::new(), sounds: Vec::new() }
    }
}

impl<T: Clone> Crafters<T> {
    pub fn get(&self, pos: Pos) -> Option<&Crafter<T>> {
        self.map.get(&pos)
    }

    pub fn get_mut(&mut self, pos: Pos) -> Option<&mut Crafter<T>> {
        self.map.get_mut(&pos)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Pos, &Crafter<T>)> {
        self.map.iter().map(|(&p, c)| (p, c))
    }

    fn layout(&self, pos: Pos) -> Option<Layout> {
        self.map.get(&pos).map(|c| c.layout)
    }

    fn target(&self, pos: Pos) -> Option<Pos> {
        core::target(pos, self.layout(pos)?, &mut |p| self.layout(p))
    }

    fn preceding(&self, pos: Pos) -> Vec<Pos> {
        self.layout(pos).map_or(Vec::new(), |l| core::preceding(pos, l, &mut |p| self.layout(p)))
    }

    /// Whether the belt is shown towards the next crafter, and not an arrow.
    pub fn shows_belt(&self, pos: Pos) -> bool {
        self.layout(pos).is_some_and(|l| {
            self.layout(l.target_position(pos)).is_some_and(|other| l.shows_belt_to(other))
        })
    }

    /// Follows the block at `pos`. Returns whether a removed crafter had a slot cover.
    pub fn set_state(&mut self, pos: Pos, new: Option<Layout>) -> bool {
        if let Some(layout) = new {
            self.map.entry(pos).or_insert_with(|| Crafter::new(layout)).layout = layout;
            return false;
        }
        let Some(old) = self.map.get(&pos) else { return false };
        let (covered, facing) = (old.covered, old.layout.facing);
        // `MechanicalCrafterBlock.onRemove`
        self.eject_chain(pos);
        self.eject(pos);
        for side in SIDES.into_iter().filter(|s| s.axis() != facing.axis()) {
            let other = add(pos, side.vector());
            if self.connected(pos, other) {
                self.toggle(pos, other);
            }
        }
        self.map.remove(&pos);
        covered
    }

    // ----- ConnectedInputHandler

    fn controller(&self, pos: Pos) -> Option<Pos> {
        Some(add(pos, *self.map.get(&pos)?.input.data.first()?))
    }

    pub fn connected(&self, a: Pos, b: Pos) -> bool {
        self.controller(a).is_some_and(|c| Some(c) == self.controller(b))
    }

    fn attach(&mut self, pos: Pos, controller: Pos) {
        if let Some(member) = self.map.get_mut(&pos) {
            member.input = ConnectedInput { controller: false, data: vec![minus(controller, pos)] };
            if let Some(c) = self.map.get_mut(&controller) {
                c.input.data.push(minus(pos, controller));
            }
        }
    }

    /// `initAndAddAll`
    fn regroup(&mut self, controller: Pos, members: impl IntoIterator<Item = Pos>) {
        if let Some(c) = self.map.get_mut(&controller) {
            c.input = ConnectedInput::default();
        }
        for pos in members {
            self.attach(pos, controller);
        }
    }

    pub fn toggle(&mut self, a: Pos, b: Pos) {
        let (Some(first), Some(second)) = (self.controller(a), self.controller(b)) else {
            return;
        };
        let group = |c: &Self| -> BTreeSet<Pos> {
            c.map.get(&second).map_or(Default::default(), |m| {
                m.input.data.iter().map(|&d| add(second, d)).collect()
            })
        };
        if first != second {
            let joining = group(self);
            for pos in joining.into_iter().filter(|&p| p != second) {
                self.attach(pos, first);
            }
            self.attach(second, first);
            return;
        }
        let mut rest = group(self);
        rest.remove(&a);
        rest.remove(&b);
        let mut split = Vec::new();
        let mut frontier = VecDeque::from([b]);
        while let Some(at) = frontier.pop_front() {
            for side in SIDES {
                let next = add(at, side.vector());
                if rest.remove(&next) {
                    split.push(next);
                    frontier.push_back(next);
                }
            }
        }
        self.regroup(a, rest);
        self.regroup(b, split);
    }

    /// `getInventories`: the crafters filled together with `pos`, as read from the front.
    pub fn inventories(&self, pos: Pos) -> Vec<Pos> {
        let Some(at) = self.controller(pos) else { return Vec::new() };
        let Some(c) = self.map.get(&at).filter(|c| c.input.controller) else {
            return Vec::new();
        };
        let facing = c.layout.facing;
        let axis = facing.clockwise(Axis::Y).axis();
        let step = facing.vector().iter().sum::<i32>() * if axis == Axis::Z { -1 } else { 1 };
        let mut all: Vec<Pos> =
            c.input.data.iter().map(|&d| add(at, d)).filter(|p| self.map.contains_key(p)).collect();
        all.sort_by_key(|p| (-p[1], step * p[axis.index()]));
        all
    }

    /// `checkCompletedRecipe(true)` at the next tick.
    pub fn start(&mut self, pos: Pos) {
        self.starting.push(pos);
    }

    /// `Inventory.insertItem` of one crafter: takes one item.
    pub fn insert(&mut self, pos: Pos, item: impl FnOnce() -> T, simulate: bool) -> bool {
        let Some(c) = self.map.get_mut(&pos) else { return false };
        if !c.is_idle() || c.covered || c.slot.is_some() {
            return false;
        }
        if !simulate {
            c.slot = Some(item());
            self.sounds.push(("minecraft:entity.item_frame.add_item", pos, 0.25, 0.5));
            self.touched.push(pos);
        }
        true
    }

    /// `CrafterCTBehaviour` with `AllCTTypes`: the texture tile of every joined face, named as
    /// in the block model.
    pub fn connected_faces(&self, pos: Pos) -> Vec<(&'static str, Dir, usize)> {
        let Some(c) = self.map.get(&pos).filter(|c| !c.input.controller || c.input.data.len() > 1) else {
            return Vec::new();
        };
        let facing = c.layout.facing;
        let right = facing.clockwise(Axis::Y);
        [
            ("north", facing),
            ("south", facing.opposite()),
            ("east", right),
            ("west", right.opposite()),
            ("up", Dir::Up),
            ("down", Dir::Down),
        ]
        .into_iter()
        .filter(|(_, face)| !self.connected(pos, add(pos, face.vector())))
        .filter_map(|(name, face)| {
            let negative = matches!(facing, Dir::North | Dir::West);
            // `getRightDirection`, `getUpDirection` and `reverseUVs`
            let (h, v, flip) = match face {
                Dir::North => (Dir::West, Dir::Up, false),
                Dir::South => (Dir::East, Dir::Up, false),
                Dir::West => (Dir::South, Dir::Up, false),
                Dir::East => (Dir::North, Dir::Up, false),
                Dir::Up => (Dir::East, Dir::North, negative),
                Dir::Down => (Dir::East, Dir::South, negative != (facing.axis() == Axis::Z)),
            };
            let s = if flip { -1 } else { 1 };
            let joined = |x: i32, y: i32| {
                let (h, v) = (h.vector(), v.vector());
                self.connected(pos, std::array::from_fn(|i| pos[i] + s * (x * h[i] + y * v[i])))
            };
            let (up, down, left, right) = (joined(0, 1), joined(0, -1), joined(-1, 0), joined(1, 0));
            let bit = usize::from;
            let tile = if face.axis() == facing.axis() {
                omni_tile(
                    [up, down, left, right],
                    [
                        up && left && joined(-1, 1),
                        up && right && joined(1, 1),
                        down && left && joined(-1, -1),
                        down && right && joined(1, -1),
                    ],
                )
            } else if face.axis() == Axis::Y && facing.axis() != Axis::X {
                bit(right) + 2 * bit(left)
            } else {
                bit(up) + 2 * bit(down)
            };
            (tile != 0).then_some((name, face, tile))
        })
        .collect()
    }

    // ----- MechanicalCrafterBlockEntity

    /// `ejectWholeGrid`
    pub fn eject_chain(&mut self, pos: Pos) {
        if let Ok(chain) = core::chain(pos, |p| self.layout(p)) {
            for at in chain {
                self.eject(at);
            }
        }
    }

    fn eject(&mut self, pos: Pos) {
        let Some(c) = self.map.get_mut(&pos) else { return };
        let out = c.layout.facing.vector();
        let at = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + f64::from(out[i]) * 0.75);
        let grid = std::mem::take(&mut c.grid.grid);
        self.drops.extend(grid.into_values().flatten().chain(c.slot.take()).map(|s| (at, s)));
        c.cycle = Cycle::default();
    }

    /// `checkCompletedRecipe`: starts the chain once every crafter has its item.
    fn check(&mut self, pos: Pos, rpm: f32, powered_start: bool) {
        if rpm == 0.0 {
            return;
        }
        let Ok(chain) = core::chain(pos, |p| self.layout(p)) else { return };
        let ready = |p: &Pos| {
            self.map.get(p).is_some_and(|c| c.slot.is_some() || c.covered && !powered_start)
        };
        let n = chain.iter().filter(|p| ready(p)).count();
        if n == 0 || n < chain.len() && !powered_start {
            return;
        }
        for at in chain {
            let has_preceding = !self.preceding(at).is_empty();
            let Some(c) = self.map.get_mut(&at) else { continue };
            c.grid = GroupedItems::single(c.slot.take());
            c.cycle = c.cycle.begin(has_preceding);
        }
    }

    /// `tick` and `lazyTick` of one crafter. Returns whether its result is ready to leave.
    fn step(
        &mut self,
        pos: Pos,
        rpm: f32,
        powered: bool,
        lazy: bool,
        craft: impl FnOnce(&GroupedItems<T>) -> Option<GroupedItems<T>>,
    ) -> bool {
        let Some(c) = self.map.get_mut(&pos) else { return false };
        if lazy && c.is_idle() && c.slot.is_some() {
            self.check(pos, rpm, false);
        }
        let Some(c) = self.map.get_mut(&pos) else { return false };
        if c.cycle.phase == Phase::Accepting {
            return false;
        }
        if std::mem::replace(&mut c.powered, powered) != powered && powered {
            self.check(pos, rpm, true);
        }
        let next = self.target(pos);
        let Some(c) = self.map.get_mut(&pos) else { return false };
        match c.cycle.tick(rpm) {
            Tick::None => {}
            Tick::AssemblyComplete if next.is_some() => {
                c.cycle = Cycle::exporting(c.grid.only_empty());
            }
            Tick::AssemblyComplete => match craft(&c.grid) {
                Some(made) => {
                    c.before = std::mem::replace(&mut c.grid, made);
                    c.cycle = Cycle::crafting();
                }
                None => self.eject_chain(pos),
            },
            Tick::ExportComplete => {
                let (mut grid, pointing) = (std::mem::take(&mut c.grid), c.layout.pointing);
                let empty = grid.only_empty();
                let merged = next
                    .and_then(|n| self.map.get_mut(&n))
                    .and_then(|to| {
                        grid.merge_onto(&mut to.grid, pointing).then(|| to.grid.grid.len())
                    });
                let Some(c) = self.map.get_mut(&pos) else { return false };
                let (Some(size), Some(next)) = (merged, next) else {
                    c.grid = grid;
                    self.eject_chain(pos);
                    return false;
                };
                c.cycle = Cycle { phase: Phase::Waiting, countdown: 0 };
                if !empty {
                    c.flash = true;
                    self.click(pos, size as f32 / 16.0 + 0.5);
                }
                // `continueIfAllPrecedingFinished`
                let waiting = |p: &Pos| self.map.get(p).is_some_and(|c| c.cycle.phase == Phase::Waiting);
                if self.preceding(next).iter().all(waiting)
                    && let Some(to) = self.map.get_mut(&next)
                {
                    to.cycle = Cycle::assembling();
                }
            }
            Tick::CraftMiddle => {
                c.burst = true;
                self.click(pos, 2.0);
                self.sounds.push(("minecraft:entity.item.break", pos, 0.125, 0.75));
            }
            Tick::CraftComplete => return true,
        }
        false
    }

    /// `AllSoundEvents.CRAFTER_CLICK`
    fn click(&mut self, pos: Pos, pitch: f32) {
        self.sounds.push(("minecraft:block.netherite_block.hit", pos, 0.25, pitch));
        self.sounds.push(("minecraft:block.wooden_trapdoor.open", pos, 0.125, pitch));
    }
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

/// `RecipeGridHandler.tryToApplyRecipe`, with what the ingredients leave behind beside the result.
fn craft(host: &dyn Host, level: LevelRef, items: &GroupedItems<ItemStack>) -> Option<GroupedItems<ItemStack>> {
    let grid = items.recipe_grid()?;
    let regular = || {
        if grid.width > 3 || grid.height > 3 {
            return None;
        }
        let slots = (0..grid.height)
            .flat_map(|y| (0..grid.width).map(move |x| (x, y)))
            .map(|(x, y)| grid.get(x, y).cloned())
            .collect();
        let input =
            RecipeInput::Crafting { width: grid.width as u32, height: grid.height as u32, slots };
        let kind = Identifier::parse("minecraft:crafting").ok()?;
        let found = level.recipe_for(host, &kind, &input).ok()??;
        (!found.recipe.to_string().ends_with("_manual_only")).then_some(found.output)
    };
    let fits = |wanted: &str, stack: &ItemStack| {
        host.recipe_ingredient(&format!("\"{wanted}\""))
            .ok()
            .flatten()
            .is_some_and(|i| i.test(host, stack))
    };
    let mechanical = || {
        let (id, count) = RECIPES.iter().find(|r| r.matches(&grid, &fits))?.result;
        make_stack(host, id, count)
    };
    let mut made = GroupedItems::single(Some(regular().or_else(mechanical)?));
    let left = items.grid.values().flatten().filter_map(|s| host.item_crafting_remainder(s));
    for (i, stack) in left.enumerate() {
        made.grid.insert((i as i32 + 1, 0), Some(stack));
    }
    Some(made)
}

/// What to do once the state lock is released.
#[derive(Default)]
pub struct CrafterWrites {
    drops: Vec<([f64; 3], [f64; 3], ItemStack)>,
    sounds: Vec<Sound>,
}

pub(crate) fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut CrafterWrites) {
    let rpm = |st: &CreateState, pos: Pos| st.kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
    for pos in std::mem::take(&mut st.storage.crafters.starting) {
        let rpm = rpm(st, pos);
        st.storage.crafters.check(pos, rpm, true);
    }
    for pos in std::mem::take(&mut st.storage.crafters.touched) {
        let rpm = rpm(st, pos);
        if st.storage.crafters.get(pos).is_some_and(|c| c.is_idle() && c.slot.is_some()) {
            st.storage.crafters.check(pos, rpm, false);
        }
    }
    let lazy = st.tick_counter % 20 == 0;
    let all: Vec<Pos> = st.storage.crafters.map.keys().copied().collect();
    for pos in all {
        if level.block_state(host, pos).is_none() {
            continue;
        }
        let powered = level.has_neighbor_signal(host, pos);
        let rpm = rpm(st, pos);
        let view: &dyn Host = host;
        let done =
            st.storage.crafters.step(pos, rpm, powered, lazy, |grid| craft(view, level, grid));
        let Some(crafter) = st.storage.crafters.get(pos) else { continue };
        let inserting = crafter.cycle.phase == Phase::Inserting;
        if done || inserting {
            let to = crafter.layout.target_position(pos);
            let belt = belt_hooks::takes_from_machine(host, level, st, to)
                || block_string(host, level, to).is_some_and(|s| takes_items(&s));
            if done || lazy || belt {
                try_insert(host, level, st, pos, to, belt);
            }
        }
    }
    let crafters = &mut st.storage.crafters;
    writes.sounds.append(&mut crafters.sounds);
    for (at, stack) in std::mem::take(&mut crafters.drops) {
        // `new ItemEntity(level, x, y, z, stack)`
        let mut aside = || f64::from(unit(&mut st.belt_random)) * 0.2 - 0.1;
        writes.drops.push((at, [aside(), 0.2, aside()], stack));
    }
}

/// `tryInsert`: hands the result to the belt, machine or container the crafter points at.
fn try_insert(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos, to: Pos, belt: bool) {
    let Some(crafter) = st.storage.crafters.get(pos) else { return };
    let side = crafter.layout.target_direction();
    let mut left = GroupedItems::default();
    for (cell, item) in crafter.grid.grid.clone() {
        let Some(mut item) = item else { continue };
        let count = if belt {
            let held = HeldItem::of(host, &item);
            belt_hooks::insert_from_machine(host, level, st, to, &held, side)
        } else {
            crate::ensure_item_cache(host, st);
            let angle = st.belt_random.next(360) as i32;
            let CreateState { storage, belts, item_names, .. } = &mut *st;
            let Some(stack) = to_stack(host, &item) else { continue };
            let Some(mut target) =
                Target::find(host, level, storage, Some(belts), item_names, angle, pos, side.opposite())
            else {
                st.storage.crafters.eject_chain(pos);
                return;
            };
            let rest = insert_stacked(&mut target, &stack, false).count;
            target.finish();
            rest
        };
        if count > 0 && item.set_count(count).is_ok() {
            left.grid.insert(cell, Some(item));
        }
    }
    let done = left.grid.is_empty();
    let Some(crafter) = st.storage.crafters.get_mut(pos) else { return };
    crafter.grid = left;
    crafter.cycle.phase = Phase::Inserting;
    if done {
        st.storage.crafters.eject_chain(pos);
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: CrafterWrites) {
    for (at, motion, stack) in writes.drops {
        let _ = level.spawn_item_with_motion(host, at[0], at[1], at[2], stack, motion, 10);
    }
    for (sound, pos, volume, pitch) in writes.sounds {
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum CrafterClick {
    Connect(Dir),
    Point,
    Dismantle,
    /// A wrench on a side does nothing.
    Refuse,
    Eject,
    Cover,
    Uncover,
    Insert,
    Take,
}

/// `EdgeInteractionHandler.getBB`
fn edge_contains(pos: Pos, edge: Dir, hit: [f64; 3]) -> bool {
    let out = edge.vector();
    (0..3).all(|i| {
        let at = hit[i] - f64::from(pos[i]);
        let e = 1.0 / 256.0;
        let (low, high) = match out[i] {
            0 => (0.0, 1.0),
            v => (0.3125 + f64::from(v) / 2.0, 0.6875 + f64::from(v) / 2.0),
        };
        (low - e..high + e).contains(&at)
    })
}

/// `getConnectiveSides` with `ConnectedInputHandler.shouldConnect`.
fn connective_sides(host: &dyn Host, level: LevelRef, crafters: &Crafters<ItemStack>, pos: Pos, face: Dir) -> Vec<Dir> {
    let Some(facing) = crafters.layout(pos).map(|l| l.facing).filter(|f| *f != face) else {
        return Vec::new();
    };
    let back = match face.opposite() {
        Dir::Down => BlockFace::Down,
        Dir::Up => BlockFace::Up,
        Dir::North => BlockFace::North,
        Dir::South => BlockFace::South,
        Dir::West => BlockFace::West,
        Dir::East => BlockFace::East,
    };
    // `BlockHelper.hasBlockSolidSide`
    let hidden = |at: Pos| {
        let front = add(at, face.vector());
        level.block_face_sturdy(host, front, back, SupportType::Full).unwrap_or(false)
            && !block_string(host, level, front)
                .is_some_and(|s| s.split('[').next().is_some_and(|id| id.ends_with("_leaves")))
    };
    if hidden(pos) {
        return Vec::new();
    }
    SIDES
        .into_iter()
        .filter(|d| d.axis() != face.axis() && d.axis() != facing.axis())
        .filter(|d| {
            let next = add(pos, d.vector());
            crafters.layout(next).is_some_and(|l| l.facing == facing) && !hidden(next)
        })
        .collect()
}

pub fn classify(
    host: &dyn Host,
    level: LevelRef,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<CrafterClick> {
    let st = state().lock().ok()?;
    let crafters = &st.storage.crafters;
    let crafter = crafters.get(pos)?;
    let front = face == crafter.layout.facing;
    if held == Some(WRENCH) {
        if sneaking {
            return Some(CrafterClick::Dismantle);
        }
        let edge = connective_sides(host, level, crafters, pos, face)
            .into_iter()
            .find(|d| edge_contains(pos, *d, hit));
        return Some(match edge {
            Some(edge) => CrafterClick::Connect(edge),
            None if front => CrafterClick::Point,
            None => CrafterClick::Refuse,
        });
    }
    if !front || held == Some("create:mechanical_arm") || held.is_some() && sneaking {
        return None;
    }
    match held {
        _ if !crafter.is_idle() => Some(CrafterClick::Eject),
        Some(COVER) => (!crafter.covered && crafter.slot.is_none()).then_some(CrafterClick::Cover),
        Some(_) => Some(CrafterClick::Insert),
        None if crafter.slot.is_some() => Some(CrafterClick::Take),
        None => crafter.covered.then_some(CrafterClick::Uncover),
    }
}

pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    player: u128,
    held: Option<&ItemStack>,
    click: CrafterClick,
) {
    let with = |change: &mut dyn FnMut(&mut Crafters<ItemStack>)| {
        if let Ok(mut st) = state().lock() {
            change(&mut st.storage.crafters);
        }
    };
    let creative = host.player(player).and_then(|p| p.is_creative(host)).unwrap_or(false);
    match click {
        CrafterClick::Refuse => {}
        CrafterClick::Dismantle => crate::funnel_hooks::dismantle(host, level, pos, player),
        CrafterClick::Point => {
            let mut to = None;
            with(&mut |c| to = c.layout(pos));
            if let Some(l) = to {
                let state = format!("{ID}[facing={},pointing={}]", l.facing.name(), l.pointing.next().name());
                set_state(host, level, pos, &state);
            }
        }
        CrafterClick::Connect(edge) => {
            with(&mut |c| c.toggle(pos, add(pos, edge.vector())));
            let at = pos.map(|v| f64::from(v) + 0.5);
            let _ = level.play_sound(host, "minecraft:entity.item_frame.add_item", at, SoundSource::Blocks, 0.25, 0.1);
        }
        CrafterClick::Eject => with(&mut |c| c.eject_chain(pos)),
        CrafterClick::Cover => {
            with(&mut |c| {
                if let Some(c) = c.get_mut(pos) {
                    c.covered = true;
                }
            });
            if !creative {
                hold(host, player, held, held.map_or(0, |s| s.count().saturating_sub(1)));
            }
        }
        CrafterClick::Uncover => {
            with(&mut |c| {
                if let Some(c) = c.get_mut(pos) {
                    c.covered = false;
                }
            });
            if let (false, Some(cover), Some(p)) = (creative, make_stack(host, COVER, 1), host.player(player)) {
                let _ = p.give_stack(host, cover);
            }
        }
        CrafterClick::Insert => {
            let Some(stack) = held else { return };
            let mut one = stack.clone();
            if one.set_count(1).is_err() {
                return;
            }
            let mut left = stack.count();
            with(&mut |c| {
                for at in c.inventories(pos) {
                    if left > 0 && c.insert(at, || one.clone(), false) {
                        left -= 1;
                    }
                }
            });
            if left != stack.count() {
                hold(host, player, held, left);
            }
        }
        CrafterClick::Take => {
            let mut taken = None;
            with(&mut |c| taken = c.get_mut(pos).and_then(|c| c.slot.take()));
            if let (Some(item), Some(p)) = (taken, host.player(player)) {
                let _ = p.give_stack(host, item);
            }
        }
    }
}

/// Leaves `count` of the held stack in the player's hand.
fn hold(host: &mut dyn ServerHost, player: u128, held: Option<&ItemStack>, count: u32) {
    let (Some(player), Some(held)) = (host.player(player), held) else { return };
    let mut rest = held.clone();
    let rest = (count > 0 && rest.set_count(count).is_ok()).then_some(rest);
    if let Some(slot) = player.selected_slot(host) {
        let _ = player.set_inventory_slot(host, slot as u32, rest);
    }
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// `EdgeInteractionRenderer.tick`: the edge a wrench is nearest to.
pub struct AimedEdge {
    pub pos: Pos,
    pub slot: Slot,
    pub connected: bool,
}

/// The edge a held wrench would connect or separate right now.
pub fn aimed_edge(
    host: &dyn ClientHost,
    crafters: &Crafters<ItemStack>,
    held: Option<&str>,
) -> Option<AimedEdge> {
    let CrosshairTarget::Block { pos, hit, .. } = host.crosshair_target()? else { return None };
    let pos = [pos.x, pos.y, pos.z];
    crafters.get(pos)?;
    if held != Some(WRENCH) || host.is_key_down("key.keyboard.left.shift") {
        return None;
    }
    let level = host.client_session().client_level()?;
    let face = Dir::from_vector(hit.face)?;
    let away = |d: &Dir| -> f64 {
        let out = d.vector();
        (0..3).map(|i| (f64::from(out[i]) - (hit.point[i] - f64::from(pos[i]) - 0.5)).powi(2)).sum()
    };
    let edge = connective_sides(host, level, crafters, pos, face)
        .into_iter()
        .reduce(|a, b| if away(&b) <= away(&a) { b } else { a })
        .filter(|d| edge_contains(pos, *d, hit.point))?;
    let (e, f) = (edge.vector(), face.vector());
    Some(AimedEdge {
        pos,
        slot: Slot {
            centre: std::array::from_fn(|i| e[i] as f32 * 0.5 + f[i] as f32 * 0.469 + 0.5),
            y_rot: horizontal_angle(face) + 180.0,
            x_rot: match face {
                Dir::Up => 90.0,
                Dir::Down => 270.0,
                _ => 0.0,
            },
        },
        connected: crafters.connected(pos, add(pos, e)),
    })
}

pub fn client_tick(host: &mut dyn ClientHost, crit: ParticleKey) {
    let mut crits = Vec::new();
    let mut crumbs = Vec::new();
    {
        let Ok(mut st) = state().lock() else { return };
        let Some(camera) = st.camera_pos else { return };
        let CreateState { storage, fan_random, .. } = &mut *st;
        for (&pos, c) in &mut storage.crafters.map {
            let (burst, flash) = (std::mem::take(&mut c.burst), std::mem::take(&mut c.flash));
            let away: i32 = minus(pos, camera).iter().map(|v| v * v).sum();
            if away > 32 * 32 {
                continue;
            }
            let facing = c.layout.facing;
            let front = |far: f64| -> [f64; 3] {
                std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + f64::from(facing.vector()[i]) * far)
            };
            if flash {
                let to = c.layout.target_direction().vector();
                let at = front(0.75);
                crits.push(std::array::from_fn(|i| at[i] + f64::from(to[i])));
            }
            // A random direction in the plane of the front.
            let mut aside = || -> [f64; 3] {
                let v: [f64; 3] = std::array::from_fn(|i| {
                    let r = f64::from(unit(fan_random)) - 0.5;
                    if i == facing.axis().index() { 0.0 } else { r }
                });
                let len = v.iter().map(|x| x * x).sum::<f64>().sqrt().max(1e-6);
                v.map(|x| x / len)
            };
            let middle = front(0.65);
            let progress = f64::from(c.cycle.countdown) / 2000.0;
            if c.cycle.phase == Phase::Crafting && progress > 0.5 {
                let v = aside();
                crits.push(std::array::from_fn(|i| middle[i] + v[i] * progress * 0.5));
            }
            if burst && let Some(Some(stack)) = c.grid.grid.get(&(0, 0)) {
                let spots: Vec<_> = (0..10)
                    .map(|_| {
                        let v = aside().map(|x| x * 0.25);
                        (std::array::from_fn(|i| middle[i] + v[i]), v.map(|x| x * 0.35))
                    })
                    .collect();
                crumbs.push((stack.clone(), spots));
            }
        }
    }
    for at in crits {
        host.add_particle(&ParticleOptions::simple(crit), at, [0.0; 3]);
    }
    for (stack, spots) in crumbs {
        if let Some(options) = host.item_particle_options(&stack) {
            for (at, velocity) in spots {
                host.add_particle(&options, at, velocity);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(pointing: Pointing) -> Option<Layout> {
        Some(Layout { facing: Dir::South, pointing })
    }

    /// Three crafters in a row, all handing on to the right.
    fn row() -> Crafters<&'static str> {
        let mut c = Crafters::default();
        for x in 0..3 {
            c.set_state([x, 0, 0], at(Pointing::Right));
        }
        c
    }

    fn run(c: &mut Crafters<&'static str>, rpm: f32, powered: bool, ticks: usize) -> bool {
        let mut done = false;
        for _ in 0..ticks {
            for x in 0..3 {
                done |= c.step([x, 0, 0], rpm, powered, false, |g| {
                    let g = g.recipe_grid()?;
                    let read: String = (0..g.width).map(|x| *g.get(x, 0).unwrap_or(&"-")).collect();
                    (read == "abc" || read == "a-c").then(|| GroupedItems::single(Some("made")))
                });
            }
        }
        done
    }

    #[test]
    fn reads_the_block_state() {
        let l = layout("create:mechanical_crafter[facing=west,pointing=left]").unwrap();
        assert_eq!((l.facing, l.pointing), (Dir::West, Pointing::Left));
        assert!(layout("create:shaft[axis=x]").is_none());
    }

    #[test]
    fn a_full_row_crafts_and_a_wrong_one_is_thrown_out() {
        let mut c = row();
        for (x, item) in ["a", "b", "c"].into_iter().enumerate() {
            assert!(c.insert([x as i32, 0, 0], || item, false));
            c.check([x as i32, 0, 0], 32.0, false);
        }
        assert!(!c.insert([0; 3], || "x", false), "it is running");
        assert!(run(&mut c, 32.0, false, 200));
        assert_eq!(c.get([2, 0, 0]).unwrap().grid, GroupedItems::single(Some("made")));

        let mut c = row();
        for x in 0..3 {
            c.insert([x, 0, 0], || "x", false);
            c.check([x, 0, 0], 32.0, false);
        }
        assert!(!run(&mut c, 32.0, false, 200));
        assert_eq!(c.drops.len(), 3);
        assert!(c.map.values().all(|c| c.is_idle() && c.grid.grid.is_empty()));
    }

    #[test]
    fn gaps_need_a_cover_or_a_redstone_pulse() {
        let fill = |c: &mut Crafters<&'static str>| {
            c.insert([0; 3], || "a", false);
            c.insert([2, 0, 0], || "c", false);
        };
        let mut c = row();
        fill(&mut c);
        c.check([0; 3], 32.0, false);
        assert!(c.get([0; 3]).unwrap().is_idle());
        // A new crafter counts as powered already, so only the next rising edge starts it.
        run(&mut c, 32.0, true, 5);
        assert!(c.get([0; 3]).unwrap().is_idle());
        run(&mut c, 32.0, false, 1);
        assert!(run(&mut c, 32.0, true, 200));

        let mut c = row();
        c.get_mut([1, 0, 0]).unwrap().covered = true;
        assert!(!c.insert([1, 0, 0], || "b", true));
        fill(&mut c);
        c.check([0; 3], 0.0, false);
        assert!(c.get([0; 3]).unwrap().is_idle(), "it does not turn");
        c.check([0; 3], 32.0, false);
        assert!(run(&mut c, 32.0, false, 200));
    }

    #[test]
    fn connected_crafters_fill_from_the_top_left_and_split_again() {
        let mut c = Crafters::<&str>::default();
        for x in 0..2 {
            for y in 0..2 {
                c.set_state([x, y, 0], at(Pointing::Up));
            }
        }
        c.toggle([0, 0, 0], [1, 0, 0]);
        c.toggle([1, 0, 0], [1, 1, 0]);
        c.toggle([0, 1, 0], [1, 1, 0]);
        let all = [[0, 1, 0], [1, 1, 0], [0, 0, 0], [1, 0, 0]];
        for pos in all {
            assert_eq!(c.inventories(pos), all);
        }
        // Breaking one leaves the others to themselves where nothing else joins them.
        assert!(!c.set_state([1, 1, 0], None));
        assert!(c.connected([0, 0, 0], [1, 0, 0]));
        assert_eq!(c.map.values().filter(|c| c.input.controller).count(), 1 + usize::from(!c.connected([0, 1, 0], [0, 0, 0])));
    }

    #[test]
    fn breaking_one_empties_the_chain() {
        let mut c = row();
        c.get_mut([1, 0, 0]).unwrap().covered = true;
        c.insert([0; 3], || "a", false);
        assert!(c.set_state([1, 0, 0], None));
        assert_eq!(c.drops, [([0.5, 0.5, 1.25], "a")]);
    }

    #[test]
    fn crafting_patterns_match_only_as_drawn() {
        let mut items = GroupedItems::default();
        for (y, row) in ["SSSRL", "   CC"].iter().enumerate() {
            for (x, c) in row.chars().enumerate().filter(|c| c.1 != ' ') {
                items.grid.insert((x as i32, -(y as i32)), Some(c));
            }
        }
        let grid = items.recipe_grid().unwrap();
        let fits = |r: &Recipe| {
            r.matches(&grid, &|w: &str, i: &char| r.key.iter().any(|k| k.0 == *i && k.1 == w))
        };
        assert!(fits(&RECIPES[2]), "the Potato Cannon may be mirrored");
        assert!(!fits(&Recipe { mirrored: false, ..RECIPES[2] }));
        assert!(RECIPES.iter().all(|r| r.pattern.iter().all(|p| p.len() == r.pattern[0].len())));
    }

    #[test]
    fn merged_casings_use_creates_tiles() {
        let mut c = row();
        c.toggle([0; 3], [1, 0, 0]);
        // Open to the right on the front, where the model's back is seen from behind.
        let faces = c.connected_faces([0; 3]);
        assert!(faces.contains(&("north", Dir::South, 16)) && faces.contains(&("south", Dir::North, 8)));
        assert!(faces.contains(&("up", Dir::Up, 1)));
        assert!(!faces.iter().any(|f| matches!(f.0, "east" | "west")));
        assert!(c.connected_faces([2, 0, 0]).is_empty());
        assert_eq!(omni_tile([true; 4], [true; 4]), 6 + 8 * 6);
        assert_eq!(omni_tile([true, false, false, true], [false, true, false, false]), 4 + 16);
        assert_eq!(omni_tile([true, true, true, false], [true, false, true, false]), 2 + 32);
    }

    #[test]
    fn edges_reach_three_pixels_in() {
        assert!(edge_contains([0; 3], Dir::East, [0.9, 1.0, 0.5]));
        assert!(!edge_contains([0; 3], Dir::East, [0.8, 1.0, 0.5]));
        assert!(edge_contains([0; 3], Dir::West, [0.1, 1.0, 0.5]));
    }
}
