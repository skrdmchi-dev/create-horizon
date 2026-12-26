//! Deployer: what `DeployerBlockEntity`, `DeployerHandler`, `BeltDeployerCallbacks` and
//! `DeployerItemHandler` do. Timing and geometry are in `engine::deployer`; the game's fake
//! players do the clicking, as Create's `DeployerFakePlayer` does.
use std::collections::HashSet;

use crate::belt_hooks::{BeltRandom, block_string, to_stack};
use crate::recipes::HeldItem;
use crate::deployer_recipes::{DEPLOYING, DeployerRecipe, ITEM_APPLICATION};
use crate::engine::deployer::{
    self, Aim, BeltAction, Held, Mode, Phase, PunchProgress, Stationary, Target, TickAction, Waiting,
};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::{ProcessingResult, ProcessingUpdate, Stack, Transported, TransportedResult};
use crate::filters;
use crate::funnels::{Slot, horizontal_angle};
use crate::{CreateState, make_stack, parse_state_str, state};
use mod_api::*;

pub const ID: &str = "create:deployer";
/// `DeployerFakePlayer.fallbackID`.
const PLAYER: u128 = 0x9e2f_aded_cafe_4ec2_c314_dad1_29ae_971d;

#[derive(Clone, Debug, Default)]
pub struct DeployerState {
    pub machine: Stationary,
    /// The fake player's inventory. The first slot is its hand.
    items: Vec<Option<ItemStack>>,
    pub overflow: Vec<ItemStack>,
    pub filter: Option<ItemStack>,
    powered: bool,
    /// `blockBreakingProgress`
    breaking: Option<(Pos, f32)>,
    /// Whether it holds the item on the Depot below (`TransportedItemStack.locked`).
    holds_depot: bool,
}

impl DeployerState {
    pub fn hand(&self) -> Option<&ItemStack> {
        self.items.first()?.as_ref()
    }

    pub fn set_hand(&mut self, stack: Option<ItemStack>) {
        match self.items.first_mut() {
            Some(hand) => *hand = stack,
            None => self.items.push(stack),
        }
    }

    pub fn inventory(&self) -> impl Iterator<Item = &ItemStack> {
        self.items.iter().skip(1).flatten()
    }

    pub fn passes(&self, host: &dyn Host, stack: &ItemStack) -> bool {
        filters::test(host, self.filter.as_ref(), stack)
    }

    /// `Inventory.placeItemBackInInventory`: matching stacks first, then the first free slot.
    pub fn give(&mut self, stack: ItemStack, limit: u32) {
        let mut left = stack.count();
        for slot in self.items.iter_mut().flatten() {
            let moved = left.min(limit.saturating_sub(slot.count()));
            if moved > 0 && slot.is_stackable_with(&stack) && slot.set_count(slot.count() + moved).is_ok() {
                left -= moved;
            }
        }
        let mut rest = stack;
        if left == 0 || rest.set_count(left).is_err() {
            return;
        }
        match self.items.iter_mut().find(|slot| slot.is_none()) {
            Some(slot) => *slot = Some(rest),
            None => self.items.push(Some(rest)),
        }
    }

    /// Puts a saved stack behind the hand.
    pub fn keep(&mut self, stack: ItemStack) {
        self.items.push(Some(stack));
    }

    /// Everything it carries, for when it is broken.
    pub fn take_all(&mut self) -> Vec<ItemStack> {
        self.items.drain(..).flatten().chain(self.overflow.drain(..)).collect()
    }

    /// `tryDisposeOfExcess` on a moving structure: all but a held stack that passes the filter.
    pub fn take_excess(&mut self, host: &dyn Host) -> Vec<ItemStack> {
        let filter = self.filter.as_ref();
        let mut excess = Vec::new();
        let fits = |s: &ItemStack| filters::test(host, filter, s);
        deployer::drain_moving(&mut [], &mut [], &mut self.items, 0, fits, |s| excess.push(s));
        excess
    }

    fn drain(&mut self, host: &dyn Host) -> bool {
        let filter = self.filter.as_ref();
        deployer::drain_stationary(&mut self.items, 0, &mut self.overflow, |s| {
            filters::test(host, filter, s)
        })
    }

    // -----------------------------------------------------------------------------------------
    // `DeployerItemHandler`: the overflow, then the hand.
    // -----------------------------------------------------------------------------------------

    pub fn slots(&self) -> usize {
        self.overflow.len() + 1
    }

    pub fn slot(&self, slot: usize) -> Option<&ItemStack> {
        self.overflow.get(slot).or_else(|| self.hand().filter(|_| slot == self.overflow.len()))
    }

    pub fn extract(&mut self, host: &dyn Host, slot: usize, amount: u32, simulate: bool) -> u32 {
        let Some(stack) = self.slot(slot).cloned() else { return 0 };
        let locked = self.filter.is_some() && self.passes(host, &stack);
        let n = deployer::extract_count(slot, self.overflow.len(), stack.count(), amount, locked);
        if !simulate && n > 0 {
            let left = stack.shrink(n);
            if slot >= self.overflow.len() {
                self.set_hand(left);
            } else if let Some(left) = left {
                self.overflow[slot] = left;
            } else {
                self.overflow.remove(slot);
            }
        }
        n
    }

    pub fn insert(&mut self, host: &dyn Host, slot: usize, stack: &Stack<ItemStack>, simulate: bool) -> u32 {
        let held = self.hand();
        let same = held.is_none_or(|h| h.is_stackable_with(&stack.payload));
        let have = held.map_or(0, ItemStack::count);
        let (over, fits) = (self.overflow.len(), self.passes(host, &stack.payload));
        let n = deployer::insert_count(slot, over, stack.count, have, stack.maximum, fits, same);
        if !simulate && n > 0 {
            let mut new = stack.payload.clone();
            if new.set_count(have + n).is_ok() {
                self.set_hand(Some(new));
            }
        }
        n
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

fn facing_of(state: &str) -> Option<Dir> {
    state
        .starts_with("create:deployer[")
        .then(|| parse_state_str(state).facing.map(crate::dir_from_str))
        .flatten()
}

fn shaft_axis(state: &str) -> Option<Axis> {
    let along = state.contains("axis_along_first=true");
    Some(crate::world_kinetics::directional_axis(facing_of(state)?, along))
}

/// `DeployerFilterSlot`, on the four sides without a shaft or the hand.
pub fn filter_slot(state: &str, side: Dir) -> Option<Slot> {
    let facing = facing_of(state)?;
    if side.axis() == facing.axis() || shaft_axis(state)? == side.axis() {
        return None;
    }
    let (s, f) = (side.vector(), facing.vector());
    let turn = if side.axis() == Axis::Y { 180.0 + horizontal_angle(facing) } else { 0.0 };
    Some(Slot {
        centre: std::array::from_fn(|i| 0.5 + s[i] as f32 * 7.5 / 16.0 - f[i] as f32 / 8.0),
        y_rot: turn + horizontal_angle(side) + 180.0,
        x_rot: match side {
            Dir::Up => 90.0,
            Dir::Down => 270.0,
            _ => 0.0,
        },
    })
}

pub fn hits_filter_slot(state: &str, pos: Pos, face: Dir, hit: [f64; 3]) -> bool {
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    filter_slot(state, face).is_some_and(|slot| crate::tunnels::hits(slot, local))
}

/// How far in front of its back face a Deployer was clicked.
fn reach_along(facing: Dir, pos: Pos, hit: [f64; 3]) -> f64 {
    let n = facing.vector();
    (0..3)
        .map(|i| (hit[i] - (f64::from(pos[i]) + 0.5 - f64::from(n[i]) * 0.5)) * f64::from(n[i]))
        .sum::<f64>()
        .abs()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DeployerClick {
    Filter,
    /// Trades what the player holds for what the Deployer holds.
    Swap,
    Mode,
    /// The state the wrench turns it to.
    Rotate(String),
    /// Another Deployer goes beside this one.
    Beside(Vec<Dir>),
}

/// `DeployerBlock.useItemOn` and `onWrenched`.
pub fn classify(
    state: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<DeployerClick> {
    let facing = facing_of(state)?;
    // Sneaking with an item in hand skips the block.
    if sneaking && held.is_some() {
        return None;
    }
    if !sneaking && hits_filter_slot(state, pos, face, hit) && held != Some("create:wrench") {
        return Some(DeployerClick::Filter);
    }
    let reach = reach_along(facing, pos, hit);
    match held {
        Some(ID) => {
            // `IPlacementHelper.orderedByDistanceExceptAxis`
            let mut sides: Vec<Dir> =
                Dir::ALL.into_iter().filter(|d| d.axis() != facing.axis()).collect();
            let away = |d: &Dir| -> f64 {
                (0..3)
                    .map(|i| {
                        (hit[i] - f64::from(pos[i]) - 0.5 - f64::from(d.vector()[i])).powi(2)
                    })
                    .sum()
            };
            sides.sort_by(|a, b| away(a).total_cmp(&away(b)));
            Some(DeployerClick::Beside(sides))
        }
        Some("create:wrench") if reach > 0.75 => Some(DeployerClick::Mode),
        Some("create:wrench") => Some(DeployerClick::Rotate(wrenched(state, facing, face))),
        _ if reach < 0.75 => None,
        _ => Some(DeployerClick::Swap),
    }
}

/// `IWrenchable.getRotatedBlockState` for a `DirectionalAxisKineticBlock`.
fn wrenched(state: &str, facing: Dir, face: Dir) -> String {
    let mut along = state.contains("axis_along_first=true");
    let mut turned = facing;
    if facing.axis() == face.axis() {
        along = !along;
    } else {
        turned = facing.clockwise(face.axis());
        if face.axis() == Axis::Y {
            along = !along;
        }
    }
    format!("{ID}[axis_along_first={along},facing={}]", turned.name())
}

/// Returns whether the click did something.
pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    state_str: &str,
    player: u128,
    click: DeployerClick,
) -> bool {
    match click {
        DeployerClick::Filter => {
            if let Ok(mut st) = state().lock() {
                st.pending_filters.push((pos, crate::funnel_hooks::FilterChange::Item { player }));
            }
            true
        }
        DeployerClick::Mode => {
            if let Ok(mut st) = state().lock() {
                let machine = &mut st.storage.deployers.entry(pos).or_default().machine;
                machine.mode = match machine.mode {
                    Mode::Punch => Mode::Use,
                    Mode::Use => Mode::Punch,
                };
            }
            true
        }
        DeployerClick::Rotate(new) => host.block_state_id(&new).is_some_and(|new| {
            let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
            level.set_block(host, pos, new, flags).unwrap_or(false)
        }),
        DeployerClick::Beside(sides) => {
            let free = sides.into_iter().map(|d| crate::tunnels::add(pos, d.vector())).find(|p| {
                level
                    .block_state(host, *p)
                    .and_then(|s| host.block_states().replaceable(s))
                    .unwrap_or(false)
            });
            let placed = free.zip(host.block_state_id(state_str)).is_some_and(|(at, new)| {
                let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
                level.set_block(host, at, new, flags).unwrap_or(false)
            });
            if let Some(at) = free.filter(|_| placed) {
                let at = at.map(|v| f64::from(v) + 0.5);
                level.play_sound(host, "minecraft:block.stone.place", at, SoundSource::Blocks, 1.0, 0.8);
                crate::consume_held_in_survival(host, player, ID);
            }
            placed
        }
        DeployerClick::Swap => {
            let Some(player) = host.player(player) else { return false };
            let Some(slot) = player.selected_slot(host).map(|s| s as u32) else { return false };
            let theirs = player
                .inventory_slots(host)
                .unwrap_or_default()
                .into_iter()
                .find(|(i, _)| *i == slot)
                .map(|(_, stack)| stack);
            let Ok(mut st) = state().lock() else { return false };
            let ours = st.storage.deployers.entry(pos).or_default().hand().cloned();
            if ours.is_none() && theirs.is_none() {
                return true;
            }
            drop(st);
            // The player's side first: if it is refused nothing has moved.
            if player.set_inventory_slot(host, slot, ours).is_err() {
                return false;
            }
            if let Ok(mut st) = state().lock() {
                st.storage.deployers.entry(pos).or_default().set_hand(theirs);
            }
            true
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Ticking
// ---------------------------------------------------------------------------------------------

/// Work for after the state lock is released.
#[derive(Default)]
pub struct DeployerWrites {
    activations: Vec<(Pos, Dir)>,
    cracks: Vec<(i32, Pos, i32)>,
    pub sounds: Vec<(&'static str, [f64; 3], f32, f32)>,
    pub drops: Vec<(Pos, ItemStack)>,
}

/// Every Deployer cracks blocks under its own number.
fn breaker_id(pos: Pos) -> i32 {
    let mixed = pos[0].wrapping_mul(73_856_093) ^ pos[1].wrapping_mul(19_349_663) ^ pos[2].wrapping_mul(83_492_791);
    -((mixed & 0x3FFF_FFFF).max(1))
}

fn transports_items(id: &str) -> bool {
    matches!(id, "create:belt" | "create:depot")
}

pub fn dir_of(face: BlockFace) -> Dir {
    match face {
        BlockFace::Down => Dir::Down,
        BlockFace::Up => Dir::Up,
        BlockFace::North => Dir::North,
        BlockFace::South => Dir::South,
        BlockFace::West => Dir::West,
        _ => Dir::East,
    }
}

/// The length of the stroke, up to whatever is in the way.
fn reach(host: &dyn Host, level: LevelRef, pos: Pos, facing: Dir) -> f32 {
    let Some(aim) = deployer::stationary_aim(pos, facing) else { return 0.5 };
    let probe = aim.reach_probe();
    let hit = level
        .clip(host, probe.start, probe.end, ClipBlock::Outline, ClipFluid::None)
        .map_or(probe.end, |hit| hit.location);
    aim.reach(hit)
}

/// `DeployerHandler.shouldActivate`.
/// `facing` is None on a moving structure.
pub fn should_use(host: &dyn Host, level: LevelRef, st: &DeployerState, facing: Option<Dir>, clicked: Pos, id: Option<&str>) -> bool {
    let target = level.block_state(host, clicked);
    let name = block_string(host, level, clicked).unwrap_or_default();
    let block = parse_state_str(&name).id.to_owned();
    let fluid = level
        .fluid_state(host, clicked)
        .filter(|f| f.source && f.amount > 0)
        .map(|f| f.fluid.id(host));
    let held_block = st
        .hand()
        .and_then(|h| host.item_block(h.item()))
        .and_then(|b| host.block_state_default(b))
        .and_then(|s| host.block_state_string(s))
        .map(|s| parse_state_str(&s).id.to_owned());
    let bucket = id.and_then(|i| i.strip_suffix("_bucket"));
    let held = match (st.hand(), &held_block, bucket) {
        (None, ..) => Held::Empty,
        (_, Some(b), _) => Held::Block(b),
        (_, _, Some(f)) => Held::FilledBucket(f),
        _ => Held::Other,
    };
    let target = Target {
        block: if target.is_some() { &block } else { "" },
        fluid: fluid.as_deref(),
        transports_items: transports_items(&block),
    };
    deployer::should_use(held, target, facing)
}

/// `startFistBump`: another Deployer up to four blocks ahead that looks this way.
fn partner(st: &CreateState, pos: Pos, facing: Dir) -> Option<(Pos, i32)> {
    let v = facing.vector();
    (2..5).find_map(|i| {
        let at = std::array::from_fn(|k| pos[k] + v[k] * i);
        st.kinetics.nodes.get(&at).filter(|n| n.block_id == ID).map(|_| (at, i))
    })
}

fn bumps(st: &CreateState, at: Pos, facing: Dir) -> bool {
    st.kinetics.nodes.get(&at).is_some_and(|n| n.facing.opposite() == facing && n.rpm != 0.0)
        && st.storage.deployers.get(&at).is_some_and(|d| d.machine.mode == Mode::Punch)
}

pub(crate) fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut DeployerWrites) {
    writes.sounds.append(&mut st.storage.deployer_sounds);
    writes.drops.append(&mut st.dropped_deployer_items);
    if st.storage.deployers.is_empty() {
        return;
    }
    crate::ensure_item_cache(host, st);
    let mut turning: Vec<(Pos, Dir, f32)> = st
        .kinetics
        .nodes
        .iter()
        .filter(|(_, n)| n.block_id == ID && n.rpm != 0.0)
        .map(|(&p, n)| (p, n.facing, n.rpm))
        .collect();
    turning.sort_by_key(|t| t.0);
    for (pos, facing, rpm) in turning {
        // Taken out so its partner and the rest of the state stay reachable.
        let mut dep = st.storage.deployers.remove(&pos).unwrap_or_default();
        dep.powered = level.has_neighbor_signal(host, pos);
        if let Some((target, _)) = dep.breaking {
            let gone = level.block_state(host, target).and_then(|s| host.block_states().is_air(s));
            if gone == Some(true) {
                writes.cracks.push((breaker_id(pos), target, -1));
                dep.breaking = None;
            }
        }
        let clicked = std::array::from_fn(|i| pos[i] + facing.vector()[i] * 2);
        let mut machine = dep.machine;
        let action = machine.tick(rpm, |mode| {
            if !dep.overflow.is_empty() || dep.drain(&*host) {
                return Waiting::Retry;
            }
            let id = dep.hand().and_then(|h| st.item_names.get(&h.item()));
            if mode == Mode::Use && !should_use(host, level, &dep, Some(facing), clicked, id.map(String::as_str)) {
                return Waiting::Retry;
            }
            if mode == Mode::Punch
                && !dep.machine.fist_bump
                && let Some((_, i)) = partner(st, pos, facing).filter(|(at, _)| bumps(st, *at, facing))
            {
                return Waiting::FistBump { reach: (i - 2) as f32 * 0.5 };
            }
            if dep.powered {
                return Waiting::Locked;
            }
            Waiting::Start { reach: reach(host, level, pos, facing) }
        });
        let bumped = !dep.machine.fist_bump && machine.fist_bump;
        dep.machine = machine;
        let other = partner(st, pos, facing).map(|(at, _)| at);
        match action {
            TickAction::Started if bumped => {
                if let Some(other) = other.and_then(|at| st.storage.deployers.get_mut(&at)) {
                    other.machine.fist_bump = true;
                    other.machine.start(machine.reach);
                }
            }
            TickAction::Activate { try_fist_bump } => {
                // `triggerFistBump`: whichever of the two finishes last.
                if try_fist_bump
                    && let Some(at) = other
                    && let Some(other) = st.storage.deployers.get_mut(&at).map(|d| &mut d.machine)
                    && other.fist_bump
                    && other.phase == Phase::Expanding
                    && other.timer <= 0
                {
                    dep.machine.fist_bump = false;
                    other.fist_bump = false;
                    other.phase = Phase::Retracting;
                    other.timer = 1000;
                    let middle = std::array::from_fn(|i| f64::from(pos[i] + at[i] + 1) / 2.0);
                    writes.sounds.push(("minecraft:entity.player.attack.nodamage", middle, 0.75, 0.75));
                }
                writes.activations.push((pos, facing));
            }
            _ => {}
        }
        st.storage.deployers.insert(pos, dep);
        if facing == Dir::Down {
            tick_depot(host, level, st, pos, rpm);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Items on belts and Depots
// ---------------------------------------------------------------------------------------------

fn recipe(processed: &str, held: &str) -> Option<&'static DeployerRecipe> {
    [DEPLOYING, ITEM_APPLICATION].into_iter().find_map(|table| {
        let first = table.partition_point(|r| r.0 < processed);
        table[first..].iter().take_while(|r| r.0 == processed).find(|r| r.1.contains(&held))
    })
}

/// `DeployerBlockEntity.getRecipe`
#[derive(Clone, Copy)]
enum Job {
    Assembly(crate::sequenced::Next),
    Plain(&'static DeployerRecipe),
}

impl Job {
    fn find(host: &dyn Host, processed: &HeldItem, held: &str) -> Option<Self> {
        let assembly = crate::sequenced::deploys(host, processed, held).map(Self::Assembly);
        assembly.or_else(|| recipe(&processed.item_id, held).map(Self::Plain))
    }

    fn made(self, host: &dyn Host, random: &mut BeltRandom) -> Option<HeldItem> {
        match self {
            Self::Assembly(next) => next.made(host, random),
            Self::Plain(r) => Some(HeldItem::new(r.2, r.3)),
        }
    }

    fn keeps_held(self) -> bool {
        matches!(self, Self::Plain(r) if r.4)
    }

    fn polishes(self) -> bool {
        matches!(self, Self::Plain(r) if r.1.contains(&"create:sand_paper"))
    }
}

/// What an item does to a placed block (`ManualApplicationRecipe`).
pub fn manual_application(block: &str, held: &str) -> Option<&'static DeployerRecipe> {
    ITEM_APPLICATION.iter().find(|r| r.0 == block && r.1.contains(&held))
}

/// What the Deployer does about an item two blocks below: `onItemReceived` and `whenItemHeld`.
fn decide(dep: &DeployerState, rpm: f32, facing: Dir, holding: bool, found: bool) -> BeltAction {
    if rpm == 0.0 || facing != Dir::Down || (!holding && dep.machine.mode == Mode::Punch) {
        return BeltAction::Pass;
    }
    deployer::belt_action(dep.machine, holding, dep.powered, dep.hand().is_some(), found)
}

/// The held item's part in `BeltDeployerCallbacks.activate`, with the sounds.
fn spend(
    host: &mut dyn ServerHost,
    level: LevelRef,
    dep: &mut DeployerState,
    pos: Pos,
    recipe: Job,
    sounds: &mut Vec<(&'static str, [f64; 3], f32, f32)>,
) {
    let Some(hand) = dep.hand().cloned() else { return };
    if !recipe.keeps_held() {
        let wears = host.max_damage(hand.item()).is_some_and(|d| d > 0);
        if wears {
            if let Ok(left) = hand.hurt_and_break(host, level, 1, None) {
                dep.set_hand(left);
            }
        } else {
            let mut one = hand.clone();
            let rest = one.set_count(1).ok().and_then(|()| host.item_crafting_remainder(&one));
            dep.set_hand(hand.shrink(1));
            if let Some(rest) = rest {
                let limit = host.max_stack_size(rest.item()).unwrap_or(64);
                dep.give(rest, limit);
            }
        }
    }
    let at = pos.map(|v| f64::from(v) + 0.5);
    if dep.hand().is_none() {
        sounds.push(("minecraft:entity.item.break", at, 0.25, 1.0));
    }
    sounds.push(("minecraft:entity.item.pickup", at, 0.25, 0.75));
    if recipe.polishes() {
        sounds.push(("create:sanding_short", at, 0.35, 1.0));
    }
}

/// `SandPaperItem.spawnParticles`, where the hand is.
fn crumbs(pos: Pos, reach: f32) -> [f64; 3] {
    [f64::from(pos[0]) + 0.5, f64::from(pos[1]) + 0.5 - f64::from(reach) - 1.0, f64::from(pos[2]) + 0.5]
}

/// Item ids by key.
type Names = std::collections::HashMap<ItemKey, String>;

/// A belt asks what to do with the item under the Deployer at `pos`.
#[allow(clippy::too_many_arguments)]
pub fn on_belt(
    host: &mut dyn ServerHost,
    level: LevelRef,
    names: &Names,
    storage: &mut crate::recipes::MachineStorage,
    random: &mut BeltRandom,
    particles: &mut Vec<([f64; 3], String, u32, bool)>,
    (pos, facing, rpm): (Pos, Dir, f32),
    item: &mut Transported<ItemStack>,
    holding: bool,
) -> ProcessingUpdate<ItemStack> {
    let Some(dep) = storage.deployers.get_mut(&pos) else {
        return ProcessingResult::Pass.into();
    };
    let id = names.get(&item.stack.payload.item());
    let hand = dep.hand().and_then(|h| names.get(&h.item()));
    let found = hand.and_then(|hand| Job::find(&*host, &HeldItem::of(&*host, &item.stack.payload), hand));
    match decide(dep, rpm, facing, holding, found.is_some()) {
        BeltAction::Pass => return ProcessingResult::Pass.into(),
        BeltAction::Hold => return ProcessingResult::Hold.into(),
        BeltAction::Start => {
            dep.machine.start(reach(host, level, pos, facing));
            return ProcessingResult::Hold.into();
        }
        BeltAction::Apply => {}
    }
    let made = found
        .and_then(|r| Some((r, r.made(&*host, random)?.stack(&*host)?)))
        .and_then(|(r, made)| Some((r, to_stack(host, &made)?)));
    let Some((found, made)) = made else {
        return ProcessingResult::Hold.into();
    };
    particles.push((crumbs(pos, dep.machine.reach), id.cloned().unwrap_or_default(), 20, false));
    item.clear_fan_processing();
    let mut output = item.source_copy();
    output.stack = made;
    output.locked = false;
    output.angle = random.next(360) as i32;
    let mut left = item.source_copy();
    left.stack.count = left.stack.count.saturating_sub(1);
    spend(host, level, dep, pos, found, &mut storage.deployer_sounds);
    ProcessingUpdate {
        decision: ProcessingResult::Hold,
        conversion: Some(TransportedResult::Convert {
            outputs: vec![output],
            held: (left.stack.count > 0).then_some(left),
        }),
    }
}

/// `DepotBehaviour.tick` asks the same questions as a belt.
fn tick_depot(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos, rpm: f32) {
    let depot = [pos[0], pos[1] - 2, pos[2]];
    let ready = st.storage.depot_ready(depot);
    let item = st.storage.depots.get(&depot).filter(|h| ready && h.count > 0).cloned();
    let Some(dep) = st.storage.deployers.get_mut(&pos) else { return };
    let Some(item) = item else {
        dep.holds_depot = false;
        return;
    };
    let found = dep.hand().and_then(|h| st.item_names.get(&h.item())).and_then(|h| Job::find(&*host, &item, h));
    let action = decide(dep, rpm, Dir::Down, dep.holds_depot, found.is_some());
    dep.holds_depot = action != BeltAction::Pass;
    match (action, found) {
        (BeltAction::Start, _) => dep.machine.start(reach(host, level, pos, Dir::Down)),
        (BeltAction::Apply, Some(found)) => {
            let spot = crumbs(pos, dep.machine.reach);
            spend(host, level, dep, pos, found, &mut st.storage.deployer_sounds);
            st.pending_item_particles.push((spot, item.item_id, 20, false));
            if let Some(made) = found.made(&*host, &mut st.belt_random) {
                crate::convert_on_depot(host, st, depot, made);
            }
        }
        _ => {}
    }
}

// ---------------------------------------------------------------------------------------------
// Acting on the world
// ---------------------------------------------------------------------------------------------

/// `DEPLOYABLE_DRINK`, and the pearl Create leaves out as well.
fn never_used(id: &str) -> bool {
    matches!(id, "minecraft:ender_pearl" | "minecraft:milk_bucket" | "minecraft:potion")
}

/// Who gets what a struck mob drops.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Striker {
    Standing(Pos),
    Carried(crate::contraptions::Owner, Pos),
}

/// What a Deployer sets out to do.
pub struct Go {
    pub aim: Aim,
    pub mode: Mode,
    pub hand: Option<ItemStack>,
    /// Of the item in its hand.
    pub id: String,
    pub breaker: i32,
    pub breaking: Option<(Pos, f32)>,
    pub striker: Striker,
}

/// What it has afterwards.
pub struct Done {
    pub hand: Option<ItemStack>,
    pub others: Vec<ItemStack>,
    pub breaking: Option<(Pos, f32)>,
}

/// One Deployer's go at the block two ahead of it. Needs the state lock to be free: whatever it
/// clicks may be one of the mod's own machines.
struct Turn<'a> {
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    player: PlayerRef,
    striker: Striker,
    breaker: i32,
    breaking: Option<(Pos, f32)>,
    clicked: Pos,
    /// The way its ray goes.
    forward: [f64; 3],
    eye: [f64; 3],
    yaw: f32,
    pitch: f32,
    hand: Option<ItemStack>,
    id: String,
    others: Vec<ItemStack>,
}

impl Turn<'_> {
    /// Returns whether the action was used up.
    fn act(&mut self, action: PlayerAction) -> bool {
        // Create's fake player is in nobody's way, this one's body keeps blocks from being placed.
        // So it clicks from behind the face, with its body out of the target.
        let mut eye = self.eye;
        if matches!(action, PlayerAction::UseOn { .. }) {
            let v = self.forward;
            // Slanted on a turning structure, it takes a longer way.
            let flat = if v[1].abs() > 0.5 { 0.4 } else { 0.4 / v[0].abs().max(v[2].abs()) };
            let away = [flat, if v[1] < -0.5 { 1.7 } else { 0.4 }, flat];
            eye = std::array::from_fn(|i| eye[i] - v[i] * away[i]);
        }
        let setup = PlayerActionSetup::new(self.hand.clone(), eye, self.yaw, self.pitch, false);
        match self.player.perform_action_scoped(self.host, action, setup) {
            Ok(done) => {
                self.hand = done.held;
                self.others.extend(done.other);
                !matches!(done.outcome, ActionOutcome::Passed)
            }
            Err(_) => false,
        }
    }

    /// Runs `f` and keeps the items it left lying around that `mine` accepts.
    fn collecting<R>(&mut self, mine: impl Fn(&dyn Host, [f64; 3], &ItemStack) -> bool, f: impl FnOnce(&mut Self) -> R) -> R {
        let old: HashSet<EntityRef> =
            self.level.item_entities(self.host).unwrap_or_default().into_iter().map(|(e, _)| e).collect();
        let result = f(self);
        for (entity, stack) in self.level.item_entities(self.host).unwrap_or_default() {
            let Some(at) = entity.position(self.host).filter(|_| !old.contains(&entity)) else { continue };
            if mine(self.host, at, &stack) && entity.discard(self.host) {
                self.others.push(stack);
            }
        }
        result
    }

    fn entity(&mut self, mode: Mode) -> bool {
        let low = self.clicked.map(f64::from);
        let found = self.level.entities_in(self.host, low, low.map(|v| v + 1.0)).unwrap_or_default();
        if found.is_empty() {
            return false;
        }
        let pick = state().lock().map_or(0, |mut st| st.belt_random.next(found.len() as u32));
        let target = found[pick as usize];
        if mode == Mode::Punch {
            // `Entity.isAttackable`. The game throws out whoever strikes one of these.
            let kind = target.kind(self.host).map(|k| k.id(self.host).to_owned()).unwrap_or_default();
            if matches!(
                kind.as_str(),
                "minecraft:item" | "minecraft:experience_orb" | "minecraft:arrow" | "minecraft:spectral_arrow" | "minecraft:trident"
            ) {
                return true;
            }
            if let Ok(mut st) = state().lock() {
                // Only the last few blows can still be about to kill.
                if st.storage.struck.len() > 64 {
                    st.storage.struck.clear();
                }
                st.storage.struck.insert(target.id(), (self.player.entity().id(), self.striker));
            }
            self.act(PlayerAction::Attack { target });
            return true;
        }
        let at = target.position(self.host).unwrap_or(low);
        let location = std::array::from_fn(|i| low[i] + 0.5 - at[i]);
        let hand = Hand::Main;
        self.collecting(|_, _, _| true, |t| t.act(PlayerAction::InteractOn { hand, target, location }))
    }

    fn punch(&mut self, face: Dir) {
        let (host, clicked) = (&mut *self.host, self.clicked);
        let Some(block) = self.level.block_state(host, clicked) else { return };
        let shape = self.level.block_shape(host, block, clicked, BlockShapeKind::Outline);
        if shape.is_none_or(|boxes| boxes.is_empty()) {
            self.breaking = None;
            return;
        }
        // `BlockHelper.extinguishFire`
        let beside = std::array::from_fn(|i| clicked[i] + face.vector()[i]);
        let fire = self.level.block_state(host, beside).and_then(|s| host.block_states().is_fire(s));
        if fire == Some(true) {
            self.level.level_event(host, 1009, beside, 0);
            if let Some(air) = host.block_state_id("minecraft:air") {
                let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
                let _ = self.level.set_block(host, beside, air, flags);
            }
            return;
        }
        if self.hand.is_none() {
            return;
        }
        // Digging speed is read from the fake player's own hand.
        let slot = self.player.selected_slot(host).unwrap_or(0) as u32;
        let _ = self.player.set_inventory_slot(host, slot, self.hand.clone());
        let speed = self.player.destroy_progress(host, self.level, clicked, block).unwrap_or(0.0);
        let _ = self.player.set_inventory_slot(host, slot, None);
        let before = self.breaking.map_or(0.0, |(_, progress)| progress);
        if let Some(sound) = host.block_states().sound(block) {
            let at = clicked.map(|v| f64::from(v) + 0.5);
            self.level.play_sound(host, &sound.hit, at, SoundSource::Neutral, 0.25, 1.0);
        }
        match deployer::punch_progress(before, speed) {
            PunchProgress::Clear => self.breaking = None,
            PunchProgress::Continue { progress, crack_stage } => {
                if let Some(stage) = crack_stage {
                    self.level.set_break_progress(host, self.breaker, clicked, stage);
                }
                self.breaking = Some((clicked, progress));
            }
            PunchProgress::Harvest => {
                // A chest's contents still spill out; only the block's own drops are kept.
                let own = host
                    .block_states()
                    .has_block_entity(block)
                    .unwrap_or(false)
                    .then(|| block_string(host, self.level, clicked))
                    .flatten()
                    .and_then(|s| make_stack(host, parse_state_str(&s).id, 1));
                let ours = move |_: &dyn Host, at: [f64; 3], stack: &ItemStack| {
                    at.map(|v| v.floor() as i32) == clicked && own.as_ref().is_none_or(|o| o.same_item(stack))
                };
                self.collecting(ours, |t| t.act(PlayerAction::BreakBlock { pos: clicked }));
                self.level.set_break_progress(self.host, self.breaker, clicked, -1);
                self.breaking = None;
            }
        }
    }

    fn use_item(&mut self, face: Dir, point: [f64; 3], inside: bool) {
        let clicked = self.clicked;
        let air = self
            .level
            .block_state(self.host, clicked)
            .and_then(|s| self.host.block_states().is_air(s))
            .unwrap_or(false);
        let (mut pos, mut point) = (clicked, point);
        // "Reposition fire placement for convenience": into the target if fire can stand there, or
        // else on top of what is behind it.
        if self.id == "minecraft:flint_and_steel" {
            let v = if air { face.vector() } else { [0; 3] };
            pos = std::array::from_fn(|i| clicked[i] - v[i]);
            for side in [face, Dir::Up].into_iter().skip(usize::from(!air)) {
                let v = side.vector();
                point = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + f64::from(v[i]) * 0.5);
                let hit = BlockHit::new(point, v, false);
                if self.act(PlayerAction::UseOn { hand: Hand::Main, pos, hit }) {
                    break;
                }
            }
            return;
        }
        // Looking down on a moving structure, Create's ray ends beside the block. The game only
        // takes clicks on the block itself; which half was hit stays the same.
        let point = std::array::from_fn(|i| point[i].clamp(f64::from(clicked[i]), f64::from(clicked[i]) + 1.0));
        let hit = BlockHit::new(point, face.vector(), inside);
        if self.act(PlayerAction::UseOn { hand: Hand::Main, pos, hit }) || self.hand.is_none() || never_used(&self.id) {
            return;
        }
        if self.id.ends_with("bucket") && !self.bucket(air) {
            return;
        }
        self.act(PlayerAction::UseItem { hand: Hand::Main });
    }

    /// `ItemUseWorld` keeps a bucket's own ray inside the target. Returns whether to use the
    /// bucket as usual.
    fn bucket(&mut self, air: bool) -> bool {
        // Looking up or down on a moving structure, Create's ray starts beside the Deployer, clear
        // of the fake wall.
        if self.pitch.abs() > 89.0 && self.forward[1].abs() < 0.5 {
            return true;
        }
        let (level, clicked) = (self.level, self.clicked);
        let state = block_string(self.host, level, clicked).unwrap_or_default();
        if self.id == "minecraft:bucket" {
            return level.fluid_state(self.host, clicked).is_some_and(|f| f.source)
                || state.starts_with("minecraft:powder_snow");
        }
        // Anything the ray meets in the target, it meets there for a player as well.
        if !air {
            return true;
        }
        let facing = nearest(self.forward);
        let far = std::array::from_fn(|i| self.eye[i] + self.forward[i] * 2.0);
        let behind = std::array::from_fn(|i| clicked[i] + facing.vector()[i]);
        let wall = level.clip(self.host, self.eye, far, ClipBlock::Outline, ClipFluid::None);
        if wall.is_some_and(|w| !w.miss && w.block == behind && dir_of(w.face) == facing.opposite()) {
            return true;
        }
        // Nothing behind to pour against: Create's fake wall stands there.
        let (fluid, sound) = match self.id.as_str() {
            "minecraft:water_bucket" => ("minecraft:water", "minecraft:item.bucket.empty"),
            "minecraft:lava_bucket" => ("minecraft:lava", "minecraft:item.bucket.empty_lava"),
            _ => return false,
        };
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        let poured = self
            .host
            .block_state_id(fluid)
            .is_some_and(|s| level.set_block(self.host, clicked, s, flags).unwrap_or(false));
        if poured {
            let at = clicked.map(|v| f64::from(v) + 0.5);
            level.play_sound(self.host, sound, at, SoundSource::Blocks, 1.0, 1.0);
            self.hand = make_stack(self.host, "minecraft:bucket", 1);
        }
        false
    }
}

/// `Direction.getNearest`
fn nearest(v: [f64; 3]) -> Dir {
    let along = |d: Dir| (0..3).map(|i| f64::from(d.vector()[i]) * v[i]).sum::<f64>();
    let mut best = Dir::North;
    let mut most = f64::MIN_POSITIVE;
    for d in [Dir::Down, Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East] {
        if along(d) > most {
            (best, most) = (d, along(d));
        }
    }
    best
}

/// `DeployerHandler.activateInner`
pub fn go(host: &mut dyn ServerHost, level: LevelRef, go: Go) -> Option<Done> {
    let player = host.fake_player(level, PLAYER, "Deployer")?;
    let ray = go.aim.action_ray();
    let length = (0..3).map(|i| (ray.end[i] - ray.start[i]).powi(2)).sum::<f64>().sqrt();
    let forward = std::array::from_fn(|i| (ray.end[i] - ray.start[i]) / length);
    let mut turn = Turn {
        host,
        level,
        player,
        striker: go.striker,
        breaker: go.breaker,
        breaking: go.breaking,
        clicked: go.aim.clicked,
        forward,
        eye: ray.start,
        yaw: go.aim.yaw,
        pitch: go.aim.pitch,
        hand: go.hand,
        id: go.id,
        others: Vec::new(),
    };
    if !turn.entity(go.mode) {
        let hit = level.clip(turn.host, ray.start, ray.end, ClipBlock::Outline, ClipFluid::None);
        let (face, point, inside) = match hit {
            Some(hit) if !hit.miss => (dir_of(hit.face), hit.location, hit.inside),
            _ => (nearest(forward).opposite(), ray.end, false),
        };
        match go.mode {
            Mode::Punch => turn.punch(face),
            Mode::Use => turn.use_item(face, point, inside),
        }
    }
    Some(Done { hand: turn.hand, others: turn.others, breaking: turn.breaking })
}

/// `DeployerBlockEntity.activate`
fn activate(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, facing: Dir) {
    let Some(aim) = deployer::stationary_aim(pos, facing) else { return };
    let block = block_string(host, level, aim.clicked).unwrap_or_default();
    if facing == Dir::Down && transports_items(parse_state_str(&block).id) {
        return;
    }
    let taken = state().lock().ok().and_then(|st| {
        let dep = st.storage.deployers.get(&pos)?;
        let id = dep.hand().and_then(|h| st.item_names.get(&h.item()).cloned());
        Some((dep.machine.mode, dep.hand().cloned(), id.unwrap_or_default(), dep.breaking))
    });
    let Some((mode, hand, id, breaking)) = taken else { return };
    let breaker = breaker_id(pos);
    let plan = Go { aim, mode, hand: hand.clone(), id, breaker, breaking, striker: Striker::Standing(pos) };
    let Some(Done { hand: left, others, breaking }) = go(host, level, plan) else { return };
    let limits: Vec<u32> =
        others.iter().map(|s| host.max_stack_size(s.item()).unwrap_or(64)).collect();
    let Ok(mut st) = state().lock() else { return };
    // It may have broken itself, with its contents already on the ground.
    if let Some(dep) = st.storage.deployers.get_mut(&pos) {
        dep.breaking = breaking;
        // What it clicked may have traded items with it in the meantime.
        if dep.hand() == hand.as_ref() {
            dep.set_hand(left);
        }
        for (stack, limit) in others.into_iter().zip(limits) {
            dep.give(stack, limit);
        }
    } else {
        drop(st);
        for stack in others {
            drop_at(host, level, pos, stack);
        }
    }
}

fn drop_at(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, stack: ItemStack) {
    let [x, y, z] = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.spawn_item(host, x, y, z, stack, 10);
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: DeployerWrites) {
    for (id, at, stage) in writes.cracks {
        let _ = level.set_break_progress(host, id, at, stage);
    }
    for (pos, stack) in writes.drops {
        drop_at(host, level, pos, stack);
    }
    for (pos, facing) in writes.activations {
        activate(host, level, pos, facing);
    }
    for (sound, at, volume, pitch) in writes.sounds {
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
    }
}

/// `deployerCollectsDropsFromKilledEntities`: returns whether the drops are taken care of.
pub fn collect_drops(host: &dyn Host, entity: u32, killer: Option<u32>, drops: &[ItemStack]) -> bool {
    let limits: Vec<u32> = drops.iter().map(|s| host.max_stack_size(s.item()).unwrap_or(64)).collect();
    let Ok(mut st) = state().lock() else { return false };
    let Some((fake, striker)) = st.storage.struck.remove(&entity) else { return false };
    if killer != Some(fake) {
        return false;
    }
    let give = |dep: &mut DeployerState| {
        for (stack, limit) in drops.iter().zip(limits) {
            dep.give(stack.clone(), limit);
        }
    };
    match striker {
        Striker::Standing(pos) => st.storage.deployers.get_mut(&pos).map(give).is_some(),
        Striker::Carried(owner, at) => crate::carried_tools::with_deployer(host, &mut st, owner, at, give).is_some(),
    }
}

/// `deployerKillsDoNotSpawnXP`
pub fn is_deployer(player: Option<u128>) -> bool {
    player == Some(PLAYER)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_are_sorted_and_found() {
        assert!(DEPLOYING.is_sorted_by_key(|r| r.0) && ITEM_APPLICATION.is_sorted_by_key(|r| r.0));
        for (item, held, made, keeps) in [
            ("create:rose_quartz", "create:red_sand_paper", "create:polished_rose_quartz", false),
            ("create:shaft", "minecraft:birch_planks", "create:cogwheel", false),
            ("minecraft:stripped_oak_log", "create:brass_ingot", "create:brass_casing", false),
            ("minecraft:stripped_warped_stem", "create:andesite_alloy", "create:andesite_casing", false),
            ("create:brass_casing", "create:sturdy_sheet", "create:railway_casing", false),
            ("create:copper_shingles", "minecraft:honeycomb_block", "create:waxed_copper_shingles", true),
        ] {
            let found = recipe(item, held).unwrap_or_else(|| panic!("{item} + {held}"));
            assert_eq!((found.2, found.4), (made, keeps));
        }
        assert!(recipe("create:shaft", "minecraft:stone").is_none());
    }

    #[test]
    fn clicks_depend_on_where_the_deployer_is_hit() {
        let state = "create:deployer[axis_along_first=false,facing=north]";
        let click = |held, sneaking, face, hit| classify(state, [0, 0, 0], held, sneaking, face, hit);
        let front = [0.5, 0.5, 0.0];
        let body = [1.0, 0.2, 0.9];
        assert_eq!(click(None, false, Dir::North, front), Some(DeployerClick::Swap));
        assert_eq!(click(Some("minecraft:dirt"), false, Dir::East, body), None);
        assert_eq!(click(Some("minecraft:dirt"), true, Dir::North, front), None);
        assert_eq!(click(Some("create:wrench"), false, Dir::North, front), Some(DeployerClick::Mode));
        assert!(matches!(
            click(Some("create:wrench"), false, Dir::Up, body),
            Some(DeployerClick::Rotate(s)) if s.contains("facing=east") && s.contains("axis_along_first=true")
        ));
        let Some(DeployerClick::Beside(sides)) = click(Some(ID), false, Dir::East, body) else {
            panic!("no helper");
        };
        assert_eq!((sides[0], sides.len()), (Dir::East, 4));
    }

    #[test]
    fn the_filter_box_is_on_the_sides_without_a_shaft() {
        // The shaft of this one runs along x or y.
        let state = "create:deployer[axis_along_first=false,facing=north]";
        let axis = shaft_axis(state).unwrap();
        for side in Dir::ALL {
            let free = side.axis() != Axis::Z && side.axis() != axis;
            assert_eq!(filter_slot(state, side).is_some(), free, "{side:?}");
        }
        let side = Dir::ALL.into_iter().find(|d| filter_slot(state, *d).is_some()).unwrap();
        // Two pixels back from the hand.
        assert_eq!(filter_slot(state, side).unwrap().centre[2], 0.625);
        assert!(filter_slot("create:depot", Dir::Up).is_none());
    }
}
