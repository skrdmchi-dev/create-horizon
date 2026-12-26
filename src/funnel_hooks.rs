//! Horizon side of funnels: placement and block updates, clicks, inventories and the server tick.
use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};

use mod_api::{
    BlockPart, BlockPos, BlockState, BlockUpdateFlags, Capability, Direction, EntityRef, Flow,
    Host, ITEMS, ItemKey, ItemResource, ItemStack, LevelDimension, LevelHost, LevelRef,
    LevelTicksHost, LevelWriteHost, NeighborChangedEvent, OnPlaceEvent, PlacementSource, ResourceHandler,
    ServerHost, SoundSource, StateForPlacementEvent, TickBlockEvent, UpdateShapeEvent,
    run_transaction,
};

use crate::engine::item_vault::SLOTS_PER_BLOCK;
use crate::vaults::split_slot;
use crate::belt_hooks::{BeltRandom, block_string, set_state, to_item, to_stack};
use crate::belts::BeltWorld;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::{Stack, Transported};
use crate::filters;
use crate::funnels::{
    self, Flap, FunnelState, Mode, Slots, Support, extract, insert_stacked, take_from_belt,
};
use crate::recipes::{HeldItem, MachineStorage};
use crate::tunnels;
use crate::{CreateState, dir_from_api, horizontal_from_yaw, make_stack, state};

pub const FUNNEL_BLOCKS: [&str; 4] = [
    "create:andesite_funnel",
    "create:brass_funnel",
    "create:andesite_belt_funnel",
    "create:brass_belt_funnel",
];

/// `defaultExtractionTimer`
const EXTRACTION_TIMER: u32 = 8;
/// `Item.ABSOLUTE_MAX_STACK_SIZE`
const ANY_AMOUNT: u32 = 99;

/// `FunnelBlockEntity`.
#[derive(Debug)]
pub struct Funnel {
    pub state: FunnelState,
    pub flap: Flap,
    pub filter: Option<ItemStack>,
    pub count: u32,
    pub up_to: bool,
    pub(crate) cooldown: u32,
    last_observed: Option<EntityRef>,
}

impl Funnel {
    fn new(state: FunnelState) -> Self {
        Self {
            state,
            flap: Flap::default(),
            filter: None,
            count: ANY_AMOUNT,
            up_to: true,
            cooldown: 0,
            last_observed: None,
        }
    }

    /// `FilteringBehaviour.test`
    pub fn passes(&self, host: &dyn Host, stack: &ItemStack) -> bool {
        !self.state.brass || filters::test(host, self.filter.as_ref(), stack)
    }

    /// `FilteringBehaviour.getMaxStackSize`.
    pub fn max_count(&self, host: &dyn Host) -> u32 {
        self.filter
            .as_ref()
            .map_or(ANY_AMOUNT, |f| host.max_stack_size(f.item()).unwrap_or(64))
    }

    /// `isCountVisible`.
    pub fn count_visible(&self, host: &dyn Host, above_belt: bool) -> bool {
        self.state.supports_amount(above_belt) && self.max_count(host) > 1
    }

    /// `getCountLabelForValueBox`.
    pub fn count_label(&self, host: &dyn Host, above_belt: bool) -> String {
        if !self.count_visible(host, above_belt) {
            String::new()
        } else if self.up_to && self.count == self.max_count(host) {
            "*".to_owned()
        } else {
            self.count.to_string()
        }
    }
}

#[derive(Debug, Default)]
pub struct Funnels(HashMap<Pos, Funnel>);

impl Funnels {
    /// Records the block now at `pos`. Turning into the belt funnel of the same material, or
    /// back, keeps the block entity.
    pub fn set_state(&mut self, pos: Pos, new: Option<FunnelState>) {
        let Some(new) = new else {
            self.0.remove(&pos);
            return;
        };
        match self.0.get_mut(&pos) {
            Some(old) if old.state.brass == new.brass => old.state = new,
            _ => {
                self.0.insert(pos, Funnel::new(new));
            }
        }
    }

    pub fn get(&self, pos: Pos) -> Option<&Funnel> {
        self.0.get(&pos)
    }

    pub fn get_mut(&mut self, pos: Pos) -> Option<&mut Funnel> {
        self.0.get_mut(&pos)
    }

    pub fn iter(&self) -> impl Iterator<Item = (Pos, &Funnel)> + '_ {
        self.0.iter().map(|(p, f)| (*p, f))
    }

    pub fn tick_flaps(&mut self) {
        for funnel in self.0.values_mut() {
            funnel.flap.tick();
        }
    }
}

fn add(a: Pos, b: Pos) -> Pos {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn below(pos: Pos) -> Pos {
    add(pos, [0, -1, 0])
}

pub fn dir_to_api(d: Dir) -> Direction {
    match d {
        Dir::Up => Direction::Up,
        Dir::Down => Direction::Down,
        Dir::North => Direction::North,
        Dir::South => Direction::South,
        Dir::East => Direction::East,
        Dir::West => Direction::West,
    }
}

// ---------------------------------------------------------------------------------------------
// Block changes while the state is locked
// ---------------------------------------------------------------------------------------------

type BlockChange = (LevelDimension, BlockPos, BlockState, BlockState);

thread_local! {
    static DEFERRED: RefCell<Option<Vec<BlockChange>>> = const { RefCell::new(None) };
}

/// Moving items into a container can change blocks at once (a comparator beside a chest), which
/// calls back into the mod while it holds its state. Those changes wait until [`end_deferring`].
pub fn begin_deferring() {
    DEFERRED.with_borrow_mut(|d| *d = Some(Vec::new()));
}

/// Returns whether the change was put off.
pub fn defer(change: BlockChange) -> bool {
    DEFERRED.with_borrow_mut(|d| d.as_mut().map(|d| d.push(change)).is_some())
}

pub fn end_deferring() -> Vec<BlockChange> {
    DEFERRED.with_borrow_mut(Option::take).unwrap_or_default()
}

// ---------------------------------------------------------------------------------------------
// Placement and block updates
// ---------------------------------------------------------------------------------------------

thread_local! {
    /// The funnel `state_for_placement` last chose, for the `on_place` that follows.
    static PLACING: Cell<Option<(Pos, FunnelState)>> = const { Cell::new(None) };
}

pub struct FunnelPart;

fn state_at(level: &(impl LevelHost + ?Sized), pos: Pos) -> Option<String> {
    level
        .block_state(pos)
        .and_then(|s| level.state_string(s))
}

fn support_at(level: &(impl LevelHost + ?Sized), pos: Pos) -> Support {
    state_at(level, pos).map_or(Support::None, |s| Support::from_state(&s))
}

fn is_funnel_id(state: &str) -> bool {
    FUNNEL_BLOCKS.contains(&state.split('[').next().unwrap_or(state))
}

impl BlockPart for FunnelPart {
    fn block_subscribed(&self) -> &'static [Option<mod_api::HookId>] {
        &[
            Some(mod_api::HookId::StateForPlacement),
            Some(mod_api::HookId::OnPlace),
            Some(mod_api::HookId::UpdateShape),
            Some(mod_api::HookId::NeighborChanged),
            Some(mod_api::HookId::TickBlock),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let default = FunnelState::from_state(&level.state_string(event.state)?)?;
        let ctx = event.context;
        let pos = [ctx.pos.x, ctx.pos.y, ctx.pos.z];
        let clicked = dir_from_api(ctx.face);
        let (directions, look, sneaking) = match ctx.source {
            PlacementSource::Player {
                yaw,
                pitch,
                sneaking,
            } => (
                funnels::nearest_looking_directions(
                    yaw,
                    pitch,
                    (!ctx.replace_clicked).then_some(clicked),
                ),
                horizontal_from_yaw(yaw),
                sneaking,
            ),
            _ => (vec![clicked.opposite()], Dir::North, false),
        };
        let placed = funnels::placement(
            default.brass,
            &directions,
            |facing| {
                state_at(level, add(pos, facing.opposite().vector()))
                    .is_some_and(|s| is_funnel_id(&s))
            },
            support_at(level, below(pos)),
            clicked,
            look,
            sneaking,
        );
        let Some(mut placed) = placed else {
            return Some(None);
        };
        placed.powered = level.try_has_neighbor_signal(pos).unwrap_or(false);
        placed.waterlogged = state_at(level, pos).is_some_and(|s| s == "minecraft:water[level=0]");
        // An item can only place its own block here, so `on_place` makes it a belt funnel.
        PLACING.set(Some((pos, placed)));
        let parent = FunnelState {
            belt: None,
            extracting: !sneaking,
            ..placed
        };
        Some(level.block_state_id(&parent.state_string()))
    }

    fn on_place(&self, level: &mut dyn LevelWriteHost, event: &mut OnPlaceEvent) -> Flow {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let name = |state| level.state_string(state).unwrap_or_default();
        let (Some(new), None) = (
            FunnelState::from_state(&name(event.state)),
            FunnelState::from_state(&name(event.old)),
        ) else {
            return Flow::Continue;
        };
        let chosen = PLACING.take().filter(|(at, s)| *at == pos && s.facing == new.facing);
        let belt = match chosen {
            Some((_, placed)) => placed,
            None => new.update(support_at(level, below(pos))),
        };
        if let Some(state) = level
            .block_state_id(&belt.state_string())
            .filter(|_| new.belt.is_none() && belt.belt.is_some())
        {
            level.set_block(pos, state, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        }
        Flow::Continue
    }

    fn update_shape(
        &self,
        level: &mut dyn LevelTicksHost,
        event: &mut UpdateShapeEvent,
    ) -> Option<BlockState> {
        let old = FunnelState::from_state(&level.state_string(event.state)?)?;
        if old.belt.is_none() && event.direction != Direction::Down {
            return None;
        }
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let support = if event.direction == Direction::Down {
            level
                .state_string(event.neighbour)
                .map_or(Support::None, |s| Support::from_state(&s))
        } else {
            support_at(level, below(pos))
        };
        let new = old.update(support);
        (new != old).then(|| level.block_state_id(&new.state_string()))?
    }

    fn neighbor_changed(&self, level: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        level.schedule_block_tick(pos, event.state.block(), 1);
    }

    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let powered = level.has_neighbor_signal(pos);
        let old = level
            .state_string(event.state)
            .and_then(|s| FunnelState::from_state(&s));
        if let Some(old) = old.filter(|s| s.powered != powered) {
            let new = FunnelState { powered, ..old };
            if let Some(new) = level.block_state_id(&new.state_string()) {
                level.set_block(pos, new, BlockUpdateFlags::CLIENTS);
            }
        }
        Flow::Cancel
    }
}

// ---------------------------------------------------------------------------------------------
// Inventories
// ---------------------------------------------------------------------------------------------

enum Place {
    Container(Capability<dyn ResourceHandler<ItemResource>>),
    Depot,
    Basin,
    Millstone,
    /// `ProcessingInventory`: takes one item while empty and never gives any out.
    Saw,
    /// The same between two Crushing Wheels, for a whole stack.
    Crusher,
    /// An Item Drain, and the way an item put in moves.
    Drain(Dir),
    Belt,
    Chute,
    Deployer,
    /// Every crafter of a connected group, in the order they are filled.
    Crafters(Vec<Pos>),
    /// The blocks of an Item Vault, 20 slots each.
    Vault(Vec<Pos>),
    Packager,
    Frogport,
    /// The payments in a Stock Ticker.
    Register,
}

/// What a funnel hangs on, as `InvManipulationBehaviour` reaches it.
pub struct Target<'a> {
    host: &'a mut dyn ServerHost,
    storage: &'a mut MachineStorage,
    belts: Option<&'a mut BeltWorld<ItemStack>>,
    names: &'a HashMap<ItemKey, String>,
    angle: i32,
    pos: Pos,
    place: Place,
    level: LevelRef,
    /// `packagerMode`: a Basin takes the same item in more than one slot.
    packages: bool,
    /// Container blocks whose contents moved.
    changed: Vec<Pos>,
}

impl<'a> Target<'a> {
    pub fn host(&self) -> &dyn Host {
        &*self.host
    }

    #[allow(clippy::too_many_arguments)]
    pub fn find(
        host: &'a mut dyn ServerHost,
        level: LevelRef,
        storage: &'a mut MachineStorage,
        belts: Option<&'a mut BeltWorld<ItemStack>>,
        names: &'a HashMap<ItemKey, String>,
        angle: i32,
        funnel: Pos,
        facing: Dir,
    ) -> Option<Self> {
        let pos = add(funnel, facing.opposite().vector());
        let state = block_string(host, level, pos)?;
        let place = match state.split('[').next().unwrap_or(&state) {
            "create:depot" => Place::Depot,
            "create:basin" => Place::Basin,
            "create:millstone" => Place::Millstone,
            "create:chute" | "create:smart_chute" => Place::Chute,
            crate::deployer_hooks::ID => Place::Deployer,
            crate::crafter_hooks::ID => Place::Crafters(storage.crafters.inventories(pos)),
            crate::vaults::ID => {
                Place::Vault(crate::vault_hooks::reach(&*host, level, &storage.vaults, pos)?)
            }
            crate::saw::ID if state.contains("facing=up") && facing != Dir::Down => Place::Saw,
            crate::crusher::ID => Place::Crusher,
            crate::spout_hooks::DRAIN if facing.axis() != Axis::Y => Place::Drain(facing.opposite()),
            crate::packager::ID | crate::repackager::ID => Place::Packager,
            crate::frogport_hooks::ID => Place::Frogport,
            crate::stock_hooks::TICKER => Place::Register,
            "create:belt" => {
                belts.as_ref()?;
                Place::Belt
            }
            _ => Place::Container(level.capability(host, &ITEMS, pos, Some(dir_to_api(facing)))?),
        };
        Some(Self {
            host,
            storage,
            belts,
            names,
            angle,
            pos,
            place,
            level,
            packages: false,
            changed: Vec::new(),
        })
    }

    /// The whole inventory at `pos`, whichever side it is reached through: `bypassSidedness`.
    pub fn whole(
        host: &'a mut dyn ServerHost,
        level: LevelRef,
        storage: &'a mut MachineStorage,
        belts: Option<&'a mut BeltWorld<ItemStack>>,
        names: &'a HashMap<ItemKey, String>,
        pos: Pos,
    ) -> Option<Self> {
        let state = block_string(host, level, pos)?;
        if !state.starts_with("create:") {
            host.block_entity(level, pos)?;
            let place = Place::Container(level.capability(host, &ITEMS, pos, None)?);
            let (angle, packages, changed) = (0, false, Vec::new());
            return Some(Self { host, storage, belts, names, angle, pos, place, level, packages, changed });
        }
        // An Item Drain takes nothing from above, but holds its item all the same.
        let side = if state.starts_with(crate::spout_hooks::DRAIN) { Dir::North } else { Dir::Up };
        Self::find(host, level, storage, belts, names, 0, add(pos, side.vector()), side)
    }

    pub fn for_packages(self) -> Self {
        Self { packages: true, ..self }
    }

    /// `InventoryIdentifier`: the same for every block that shares this inventory.
    pub fn identity(&mut self) -> Pos {
        match &self.place {
            Place::Container(items) => {
                // Both halves of a double chest answer with the same first slot.
                items.backing(self.host, 0).map_or(self.pos, |b| b.pos)
            }
            Place::Vault(all) | Place::Crafters(all) => all.iter().min().copied().unwrap_or(self.pos),
            _ => self.pos,
        }
    }

    pub fn is_crafter(&self) -> bool {
        matches!(self.place, Place::Crafters(_))
    }

    pub fn is_packager(&self) -> bool {
        matches!(self.place, Place::Packager)
    }

    /// Whether this is one of the game's own containers.
    pub fn is_container(&self) -> bool {
        matches!(self.place, Place::Container(_))
    }

    fn to_held(&self, stack: &Stack<ItemStack>, count: u32) -> HeldItem {
        HeldItem::of(self.host, &stack.payload).with_count(count)
    }

    fn held(&self, slot: usize) -> Option<&HeldItem> {
        match self.place {
            Place::Depot => self.storage.depots.get(&self.pos),
            Place::Drain(_) => self.storage.drains.get(&self.pos)?.held.as_ref(),
            Place::Millstone => {
                let mill = self.storage.millstones.get(&self.pos)?;
                match slot {
                    0 => mill.input.as_ref(),
                    n => mill.outputs.get(n - 1),
                }
            }
            _ => None,
        }
    }

    /// Remembers which half of a double chest `slot` is in.
    fn note_change(&mut self, slot: usize) {
        let Place::Container(items) = &self.place else {
            return;
        };
        let pos = items.backing(self.host, slot).map_or(self.pos, |b| b.pos);
        if !self.changed.contains(&pos) {
            self.changed.push(pos);
        }
    }

    pub fn finish(self) {
        match self.place {
            // Committing a transaction saves the container but leaves comparators asleep.
            Place::Container(_) => {
                for pos in self.changed {
                    if let Some(block_entity) = self.host.block_entity(self.level, pos) {
                        let _ = block_entity.set_changed(self.host);
                    }
                }
            }
            Place::Depot => {
                if self.storage.depots.get(&self.pos).is_some_and(|h| h.count == 0) {
                    self.storage.depots.remove(&self.pos);
                }
            }
            Place::Drain(_) => {
                if let Some(drain) = self.storage.drains.get_mut(&self.pos) {
                    drain.held.take_if(|h| h.count == 0);
                }
            }
            Place::Millstone => {
                if let Some(mill) = self.storage.millstones.get_mut(&self.pos) {
                    mill.outputs.retain(|h| h.count > 0);
                }
            }
            _ => {}
        }
    }
}

impl Slots<ItemStack> for Target<'_> {
    fn slots(&mut self) -> usize {
        match &self.place {
            Place::Container(items) => items.size(self.host),
            Place::Depot | Place::Belt | Place::Chute | Place::Saw | Place::Crusher | Place::Drain(_) | Place::Packager => 1,
            Place::Basin => crate::basin_hooks::SLOTS,
            Place::Frogport => crate::frogports::SLOTS,
            Place::Register => crate::cloths::REGISTER_SLOTS,
            Place::Deployer => self.storage.deployers.get(&self.pos).map_or(0, |d| d.slots()),
            Place::Millstone => 10,
            Place::Crafters(all) => all.len(),
            Place::Vault(all) => all.len() * SLOTS_PER_BLOCK,
        }
    }

    fn stack(&mut self, slot: usize) -> Option<Stack<ItemStack>> {
        match &self.place {
            Place::Container(items) => {
                let resource = items.resource(self.host, slot)?;
                let count = items.amount(self.host, slot);
                Some(Stack {
                    maximum: self.host.max_stack_size(resource.item()).unwrap_or(64),
                    payload: resource.to_stack(1)?,
                    count,
                })
            }
            Place::Belt => self.belts.as_ref()?.stack_at(self.pos),
            Place::Chute => self.storage.chutes.get(self.pos)?.item.clone(),
            Place::Packager => self.storage.packagers.get(&self.pos)?.held.clone(),
            Place::Frogport => self.storage.frogports.0.get(&self.pos)?.slots.get(slot)?.clone(),
            Place::Register => self.storage.registers.get(&self.pos)?.0.get(slot)?.clone(),
            Place::Basin => {
                let item = self.storage.basins.get(&self.pos)?.core.item(slot)?;
                let stack = to_stack(self.host, &HeldItem::from_kind(item.key.clone(), 1).stack(self.host)?)?;
                Some(Stack { count: item.count, ..stack })
            }
            Place::Deployer => to_stack(self.host, self.storage.deployers.get(&self.pos)?.slot(slot)?),
            Place::Vault(all) => {
                let (block, slot) = split_slot(slot);
                self.storage.vaults.stack(*all.get(block)?, slot).cloned()
            }
            Place::Crafters(all) => {
                to_stack(self.host, self.storage.crafters.get(*all.get(slot)?)?.slot.as_ref()?)
            }
            _ => {
                let held = self.held(slot).filter(|h| h.count > 0)?;
                let count = held.count;
                let stack = to_stack(self.host, &held.with_count(1).stack(self.host)?)?;
                Some(Stack { count, ..stack })
            }
        }
    }

    fn take(&mut self, slot: usize, amount: u32, simulate: bool) -> u32 {
        match &self.place {
            Place::Container(items) => {
                let Some(resource) = items.resource(self.host, slot) else {
                    return 0;
                };
                let n = move_items(self.host, simulate, |host, tx| {
                    items.extract(host, tx, slot, &resource, amount)
                });
                if !simulate && n > 0 {
                    self.note_change(slot);
                }
                n
            }
            Place::Belt => self
                .belts
                .as_mut()
                .map_or(0, |b| b.extract(self.pos, amount, simulate)),
            Place::Chute => self
                .storage
                .chutes
                .get_mut(self.pos)
                .map_or(0, |c| c.extract(amount, simulate)),
            Place::Deployer => self
                .storage
                .deployers
                .get_mut(&self.pos)
                .map_or(0, |d| d.extract(&*self.host, slot, amount, simulate)),
            // `MillstoneInventoryHandler`: nothing comes out of the input.
            Place::Millstone if slot == 0 => 0,
            Place::Saw | Place::Crusher | Place::Crafters(_) => 0,
            Place::Vault(all) => {
                let (block, slot) = split_slot(slot);
                all.get(block).map_or(0, |&p| self.storage.vaults.extract(p, slot, amount, simulate))
            }
            Place::Basin => self.storage.basin(self.pos).take(slot, amount, simulate),
            Place::Packager => self.storage.packagers.get_mut(&self.pos).map_or(0, |p| p.extract(amount, simulate)),
            Place::Register => self.storage.registers.get_mut(&self.pos).map_or(0, |r| r.take(slot, amount, simulate)),
            // `PackagePortAutomationInventoryWrapper`: only what was meant for it comes out.
            Place::Frogport => {
                let Some(port) = self.storage.frogports.0.get_mut(&self.pos) else { return 0 };
                let ours = port.accepts
                    && port.slots.get(slot).and_then(Option::as_ref).is_some_and(|p| {
                        crate::frogport_hooks::matches(&*self.host, p, &port.filter)
                    });
                if !ours || amount == 0 {
                    return 0;
                }
                if !simulate {
                    port.slots[slot] = None;
                }
                1
            }
            _ => {
                let n = self.held(slot).map_or(0, |h| h.count).min(amount);
                if !simulate && n > 0 {
                    let held = match self.place {
                        Place::Depot => self.storage.depots.get_mut(&self.pos),
                        Place::Drain(_) => self.storage.drains.get_mut(&self.pos).and_then(|d| d.held.as_mut()),
                        _ => self
                            .storage
                            .millstones
                            .get_mut(&self.pos)
                            .and_then(|m| m.outputs.get_mut(slot - 1)),
                    };
                    if let Some(held) = held {
                        held.count -= n;
                    }
                }
                n
            }
        }
    }

    fn put(&mut self, slot: usize, stack: &Stack<ItemStack>, simulate: bool) -> u32 {
        match &self.place {
            Place::Container(items) => {
                let resource = ItemResource::of(&stack.payload);
                let n = move_items(self.host, simulate, |host, tx| {
                    items.insert(host, tx, slot, &resource, stack.count)
                });
                if !simulate && n > 0 {
                    self.note_change(slot);
                }
                n
            }
            Place::Belt => self.belts.as_mut().map_or(0, |b| {
                stack.count - b.insert_item(self.pos, stack.clone(), self.angle, simulate).count
            }),
            Place::Chute => self
                .storage
                .chutes
                .get_mut(self.pos)
                .map_or(0, |c| c.insert(stack, simulate, &filters::lets(&*self.host))),
            Place::Deployer => self
                .storage
                .deployers
                .get_mut(&self.pos)
                .map_or(0, |d| d.insert(&*self.host, slot, stack, simulate)),
            Place::Vault(all) => {
                let (block, slot) = split_slot(slot);
                all.get(block).map_or(0, |&p| self.storage.vaults.insert(p, slot, stack, simulate))
            }
            Place::Crafters(all) => {
                let one = || stack.payload.clone();
                let fits = stack.count > 0
                    && all.get(slot).is_some_and(|&p| self.storage.crafters.insert(p, one, simulate));
                u32::from(fits)
            }
            Place::Depot => {
                let free = self.held(0).is_none_or(|h| h.count == 0);
                if !free {
                    return 0;
                }
                let n = stack.count.min(stack.maximum);
                if !simulate {
                    let held = self.to_held(stack, n);
                    self.storage.put_on_depot(self.pos, held, None, self.angle);
                }
                n
            }
            Place::Drain(way) => {
                let held = self.to_held(stack, stack.count.min(stack.maximum));
                let offset = (self.angle - 180) as f32 / 1080.0;
                self.storage.drains.entry(self.pos).or_default().insert(&held, *way, offset, simulate)
            }
            Place::Basin => {
                let key = self.to_held(stack, 1).kind();
                let item = crate::engine::basin::Item { key, count: stack.count, maximum: stack.maximum };
                stack.count - self.storage.basin(self.pos).put(slot, item, self.packages, simulate).count
            }
            Place::Register => self.storage.registers.get_mut(&self.pos).map_or(0, |r| r.put(slot, stack, simulate)),
            // And only what is not goes in.
            Place::Frogport => {
                let package = self.names.get(&stack.payload.item()).is_some_and(|id| crate::packages::is_package(id));
                let Some(port) = self.storage.frogports.0.get_mut(&self.pos) else { return 0 };
                let ours = port.accepts && crate::frogport_hooks::matches(&*self.host, stack, &port.filter);
                if !package || ours || stack.count == 0 || port.slots.get(slot).is_none_or(Option::is_some) {
                    return 0;
                }
                if !simulate {
                    port.slots[slot] = Some(Stack { count: 1, ..stack.clone() });
                }
                1
            }
            // `PackagerItemHandler.insertItem`
            Place::Packager => {
                let package = self.names.get(&stack.payload.item()).is_some_and(|id| crate::packages::is_package(id));
                let empty = self.storage.packagers.get(&self.pos).is_some_and(|p| p.held.is_none());
                if !package || !empty || stack.count == 0 {
                    return 0;
                }
                let mut unwrap = |simulate| {
                    crate::packager_hooks::unwrap(
                        self.host, self.level, self.storage, self.belts.as_deref_mut(), self.names, self.angle,
                        self.pos, stack, simulate,
                    )
                };
                let fits = unwrap(true);
                if fits && !simulate {
                    unwrap(false);
                }
                u32::from(fits)
            }
            Place::Saw => {
                let held = self.to_held(stack, 1);
                let saw = self.storage.saws.entry(self.pos).or_default();
                if !saw.is_empty() {
                    return 0;
                }
                if !simulate {
                    saw.insert(held, &filters::lets_id(&*self.host));
                }
                1
            }
            Place::Crusher => {
                let count = stack.count.min(stack.maximum);
                let held = self.to_held(stack, count);
                let crusher = self.storage.crushers.entry(self.pos).or_default();
                let fits = if simulate {
                    crusher.clone().insert(held)
                } else {
                    crusher.insert(held)
                };
                if fits { count } else { 0 }
            }
            Place::Millstone => {
                if slot != 0 {
                    return 0;
                }
                let held = self.to_held(stack, stack.count);
                let mill = self.storage.millstones.entry(self.pos).or_default();
                mill.insert(&held, stack.maximum, simulate)
            }
        }
    }
}

/// Runs one container move, undone again when only simulating.
fn move_items(
    host: &mut dyn ServerHost,
    simulate: bool,
    go: impl FnOnce(&mut dyn ServerHost, &mod_api::Transaction) -> u32,
) -> u32 {
    let result = run_transaction(host, |host, tx| {
        let n = go(host, tx);
        if simulate { Err(n) } else { Ok(n) }
    });
    match result {
        Ok(n) | Err(n) => n,
    }
}

// ---------------------------------------------------------------------------------------------
// Belts and depots feeding funnels
// ---------------------------------------------------------------------------------------------

/// The inside of `BeltFunnelInteractionHandler.checkForFunnels` for one funnel.
pub fn feed_from_belt(
    host: &mut dyn ServerHost,
    level: LevelRef,
    storage: &mut MachineStorage,
    names: &HashMap<ItemKey, String>,
    funnels: &mut Funnels,
    sounds: &mut Vec<Pos>,
    pos: Pos,
    stack: &Stack<ItemStack>,
) -> Option<Stack<ItemStack>> {
    let funnel = funnels.0.get_mut(&pos)?;
    if !funnel.passes(&*host, &stack.payload) {
        return None;
    }
    let (amount, exact) = funnel.state.amount(true, funnel.count, funnel.up_to);
    let facing = funnel.state.facing;
    let mut target = Target::find(host, level, storage, None, names, 0, pos, facing)?;
    let left = take_from_belt(&mut target, stack, amount, exact);
    target.finish();
    if left.is_some() {
        crate::redstone::redstone().passed.push((pos, stack.payload.clone()));
        funnel.flap.swing(true);
        sounds.push(pos);
    }
    left
}

/// `FunnelBlockEntity.handleDirectBeltInput`: only an upward funnel takes what a belt's end
/// pushes into it.
pub fn feed_from_belt_end(
    host: &mut dyn ServerHost,
    level: LevelRef,
    storage: &mut MachineStorage,
    names: &HashMap<ItemKey, String>,
    funnels: &Funnels,
    pos: Pos,
    stack: &Stack<ItemStack>,
    simulate: bool,
) -> Stack<ItemStack> {
    let open = funnels.get(pos).filter(|f| {
        f.state.accepts_items() && f.state.facing == Dir::Up && f.passes(&*host, &stack.payload)
    });
    if open.is_none() {
        return stack.clone();
    }
    match Target::find(host, level, storage, None, names, 0, pos, Dir::Up) {
        Some(mut target) => {
            let left = insert_stacked(&mut target, stack, simulate);
            target.finish();
            left
        }
        None => stack.clone(),
    }
}

// ---------------------------------------------------------------------------------------------
// Server tick
// ---------------------------------------------------------------------------------------------

/// Funnel work of one server tick, applied once the state lock is released.
#[derive(Default)]
pub struct FunnelWrites {
    pub sounds: Vec<Pos>,
    dropped: Vec<(Pos, ItemStack, [f64; 3], [f64; 3])>,
    entities: Vec<(EntityRef, Option<ItemStack>)>,
    filter_sounds: Vec<Pos>,
    amount_sounds: Vec<Pos>,
    trades: Vec<Trade>,
}

/// What a player gets for the filter item they put into a slot: `onShortInteract`.
struct Trade {
    player: u128,
    /// The filter item that was there.
    back: Option<ItemStack>,
    /// The one from their hand.
    used: Option<ItemStack>,
    /// The slot doesn't take it.
    refused: bool,
}

/// `Inventory.placeItemBackInInventory` and the hand.
fn trade(host: &mut dyn ServerHost, level: LevelRef, trade: Trade) {
    let Some(who) = host.player(trade.player) else { return };
    if trade.refused {
        let text = mod_api::Text::translate_with_fallback("create.logistics.filter.invalid_item", "Cannot use this item here.", Vec::new());
        let _ = who.action_bar(host, text);
        if let Some(at) = who.entity().position(&*host) {
            let _ = level.play_sound(host, "create:deny", at, SoundSource::Players, 1.0, 1.0);
        }
        return;
    }
    let creative = who.is_creative(&*host).unwrap_or(false);
    let same = |a: &ItemStack, b: &ItemStack| a.item() == b.item() && a.same_components(b);
    if let Some(back) = trade.back {
        let inventory = who.inventory_slots(&*host).unwrap_or_default();
        if !creative || !inventory.iter().any(|(_, s)| same(s, &back)) {
            let _ = who.give_stack(host, back);
        }
    }
    if let Some(used) = trade.used.filter(|_| !creative)
        && let Some((slot, held)) = crate::stock_hooks::hand_stack(&*host, who)
        && same(&held, &used)
    {
        let _ = who.set_inventory_slot(host, slot, held.shrink(1));
    }
}

/// `FunnelBlockEntity.tick`, `FunnelBlock.entityInside` and `DepotBehaviour.handleBeltFunnelOutput`.
pub(crate) fn tick_funnels(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut FunnelWrites,
) {
    apply_filter_clicks(host, st, writes);
    if st.funnels.0.is_empty() {
        return;
    }
    crate::ensure_item_cache(host, st);
    let CreateState {
        belts,
        storage,
        item_names,
        belt_random,
        funnels,
        ..
    } = st;

    for (i, (entity, stack, at)) in world_items.iter().enumerate() {
        if taken.contains(&i) {
            continue;
        }
        let Some(pos) = touched_funnel(funnels, *at) else {
            continue;
        };
        let Some(stack) = to_stack(host, stack) else {
            continue;
        };
        let left = try_insert(host, level, storage, belts, item_names, belt_random, funnels, pos, &stack, false, writes);
        if left.count != stack.count {
            taken.insert(i);
            writes
                .entities
                .push((*entity, to_item(&left).filter(|_| left.count > 0)));
        }
    }

    let mut positions: Vec<Pos> = funnels.0.keys().copied().collect();
    positions.sort_unstable();
    for pos in positions {
        let Some(funnel) = funnels.0.get(&pos) else {
            continue;
        };
        let movement = belts.movement(below(pos));
        let mode = funnel.state.mode(movement);
        if mode == Mode::TakingFromBelt && movement.is_none() {
            empty_depot(host, level, storage, belts, item_names, belt_random, funnels, pos, writes);
        }
        let Some(funnel) = funnels.0.get_mut(&pos) else {
            continue;
        };
        if mode == Mode::Paused {
            funnel.cooldown = 0;
        }
        if mode == Mode::TakingFromBelt {
            continue;
        }
        if funnel.cooldown > 0 {
            funnel.cooldown -= 1;
            continue;
        }
        let angle = belt_random.next(360) as i32;
        let done = match mode {
            Mode::PushingToBelt => {
                push_to_belt(host, level, storage, belts, item_names, angle, pos, funnel)
            }
            Mode::Extract => {
                drop_item(host, level, storage, belts, item_names, angle, pos, funnel, writes)
            }
            _ => false,
        };
        if done {
            funnel.flap.swing(false);
            writes.sounds.push(pos);
            funnel.cooldown = EXTRACTION_TIMER;
        }
    }
}

/// The accepting funnel an item entity is in the mouth of (`FunnelBlock.entityInside`).
fn touched_funnel(funnels: &Funnels, at: [f64; 3]) -> Option<Pos> {
    // `Entity.checkInsideBlocks` shrinks the box by 1e-5.
    let low = [at[0] - 0.125, at[1], at[2] - 0.125].map(|v| (v + 1e-5).floor() as i32);
    let high = [at[0] + 0.125, at[1] + 0.25, at[2] + 0.125].map(|v| (v - 1e-5).floor() as i32);
    for x in low[0]..=high[0] {
        for y in low[1]..=high[1] {
            for z in low[2]..=high[2] {
                let pos = [x, y, z];
                let Some(funnel) = funnels.get(pos).filter(|f| f.state.accepts_items()) else {
                    continue;
                };
                let out = funnel.state.facing.vector();
                // Past the plane a quarter block behind the centre, on the open side.
                let depth: f64 = (0..3)
                    .map(|i| (at[i] - f64::from(pos[i]) - 0.5) * f64::from(out[i]))
                    .sum();
                if depth + 0.25 > 0.0 {
                    return Some(pos);
                }
            }
        }
    }
    None
}

impl Funnels {
    /// The way a funnel faces that takes loose packages, and how much higher than its middle they go in.
    pub fn takes_package(&self, pos: Pos) -> Option<(Dir, f64)> {
        let facing = self.get(pos).filter(|f| f.state.accepts_items())?.state.facing;
        Some((facing, if facing == Dir::Up { 0.25 } else { -0.5 }))
    }
}

/// `FunnelPoint.insert`: how many a Mechanical Arm keeps.
pub(crate) fn insert_from_arm(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    stack: &Stack<ItemStack>,
    simulate: bool,
    writes: &mut FunnelWrites,
) -> u32 {
    if st.funnels.get(pos).is_none_or(|f| f.state.powered) {
        return stack.count;
    }
    let CreateState { belts, storage, item_names, belt_random, funnels, .. } = st;
    try_insert(host, level, storage, belts, item_names, belt_random, funnels, pos, stack, simulate, writes).count
}

/// `AbstractFunnelBlock.tryInsert`.
#[allow(clippy::too_many_arguments)]
fn try_insert(
    host: &mut dyn ServerHost,
    level: LevelRef,
    storage: &mut MachineStorage,
    belts: &mut BeltWorld<ItemStack>,
    names: &HashMap<ItemKey, String>,
    random: &mut BeltRandom,
    funnels: &mut Funnels,
    pos: Pos,
    stack: &Stack<ItemStack>,
    simulate: bool,
    writes: &mut FunnelWrites,
) -> Stack<ItemStack> {
    let Some(funnel) = funnels
        .0
        .get_mut(&pos)
        .filter(|f| f.passes(&*host, &stack.payload))
    else {
        return stack.clone();
    };
    let angle = random.next(360) as i32;
    let facing = funnel.state.facing;
    let Some(mut target) =
        Target::find(host, level, storage, Some(belts), names, angle, pos, facing)
    else {
        return stack.clone();
    };
    let left = insert_stacked(&mut target, stack, simulate);
    target.finish();
    if !simulate && left.count != stack.count {
        crate::redstone::redstone().passed.push((pos, stack.payload.clone()));
    }
    if !simulate && left.count != stack.count && funnel.state.has_flap() {
        funnel.flap.swing(true);
        writes.sounds.push(pos);
    }
    left
}

/// `DirectBeltInputBehaviour.tryExportingToBeltFunnel`: how many are left, or None without a
/// pulling funnel at `pos` that faces `side`.
pub(crate) fn export_to_belt_funnel(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    side: Dir,
    item: &HeldItem,
    writes: &mut FunnelWrites,
) -> Option<u32> {
    let funnel = st.funnels.get(pos)?.state;
    if funnel.belt != Some(funnels::Shape::Pulling) || funnel.facing != side {
        return None;
    }
    if funnel.powered {
        return Some(item.count);
    }
    crate::ensure_item_cache(host, st);
    let stack = item.stack(host).and_then(|s| to_stack(host, &s))?;
    let CreateState {
        funnels,
        storage,
        belts,
        item_names,
        belt_random,
        ..
    } = st;
    let left = try_insert(
        host, level, storage, belts, item_names, belt_random, funnels, pos, &stack, false, writes,
    );
    Some(left.count)
}

/// `DepotBehaviour.handleBeltFunnelOutput` for the depot below a pulling funnel.
#[allow(clippy::too_many_arguments)]
fn empty_depot(
    host: &mut dyn ServerHost,
    level: LevelRef,
    storage: &mut MachineStorage,
    belts: &mut BeltWorld<ItemStack>,
    names: &HashMap<ItemKey, String>,
    random: &mut BeltRandom,
    funnels: &mut Funnels,
    pos: Pos,
    writes: &mut FunnelWrites,
) {
    let depot = below(pos);
    if !storage.depot_ready(depot) {
        return;
    }
    // The output slots first, then the stack on top.
    let outputs = storage.depot_outputs.get(&depot).cloned().unwrap_or_default();
    let held = storage.depots.get(&depot).cloned();
    for (slot, held) in outputs.into_iter().map(Some).chain([held]).enumerate() {
        let Some(held) = held.filter(|h| h.count > 0) else { continue };
        let Some(stack) =
            held.stack(host).and_then(|s| to_stack(host, &s))
        else {
            continue;
        };
        let left =
            try_insert(host, level, storage, belts, names, random, funnels, pos, &stack, false, writes)
                .count;
        if left == held.count {
            continue;
        }
        let outputs = storage.depot_outputs.entry(depot).or_default();
        if let Some(output) = outputs.get_mut(slot) {
            output.count = left;
            outputs.retain(|h| h.count > 0);
        } else if let Some(top) = storage.depots.get_mut(&depot) {
            top.count = left;
        }
        return;
    }
}

/// `FunnelBlockEntity.activateExtractingBeltFunnel`.
#[allow(clippy::too_many_arguments)]
fn push_to_belt(
    host: &mut dyn ServerHost,
    level: LevelRef,
    storage: &mut MachineStorage,
    belts: &mut BeltWorld<ItemStack>,
    names: &HashMap<ItemKey, String>,
    angle: i32,
    pos: Pos,
    funnel: &Funnel,
) -> bool {
    let facing = funnel.state.facing;
    let under = below(pos);
    let on_belt = belts.segment(under).is_some();
    let probe = |stack: &Stack<ItemStack>| Transported::new(stack.clone(), angle);
    let below = block_string(host, level, under).unwrap_or_default();
    let on_saw = below.starts_with(crate::saw::ID) && below.contains("facing=up");
    if on_saw && storage.saws.get(&under).is_some_and(|s| !s.is_empty()) {
        return false;
    }
    let on_drain = below.starts_with(crate::spout_hooks::DRAIN);
    if on_drain && storage.drains.get(&under).is_some_and(|d| !d.is_free()) {
        return false;
    }
    if !on_belt && !on_saw && !on_drain {
        let depot = below.starts_with("create:depot");
        if !depot || storage.depots.get(&under).is_some_and(|h| h.count > 0) {
            return false;
        }
    }
    let (amount, exact) = funnel.state.amount(on_belt, funnel.count, funnel.up_to);
    // Whether a belt has room doesn't depend on the stack.
    if on_belt {
        let Some(any) = funnel_probe(host, names) else {
            return false;
        };
        if !belts.insert_direct(under, &probe(&any), facing, true) {
            return false;
        }
    }
    let empties = |s: &ItemStack| {
        names.get(&s.item()).is_some_and(|id| crate::spout_hooks::emptied_item(&HeldItem::new(id.as_str(), 1)).is_some())
    };
    let Some(mut target) =
        Target::find(host, level, storage, Some(belts), names, angle, pos, facing)
    else {
        return false;
    };
    let stack = extract(
        &mut target,
        |t, s| {
            funnel.passes(t.host(), &s.payload)
                // A saw holds one item, and a funnel only gives what fits whole.
                && (!on_saw || s.count.min(amount) == 1)
                && (!on_drain || s.count.min(amount) == 1 || !empties(&s.payload))
        },
        exact,
        amount,
        false,
    );
    target.finish();
    let Some(stack) = stack else { return false };
    crate::redstone::redstone().passed.push((pos, stack.payload.clone()));
    if on_belt {
        belts.insert_direct(under, &probe(&stack), facing, false);
    } else {
        let held = HeldItem::of(host, &stack.payload).with_count(stack.count);
        if on_saw {
            return storage.saws.entry(under).or_default().insert(held, &filters::lets_id(&*host));
        }
        if on_drain {
            let offset = (angle - 180) as f32 / 1080.0;
            return storage.drains.entry(under).or_default().insert(&held, facing, offset, false) > 0;
        }
        storage.put_on_depot(under, held, Some(facing), angle);
    }
    true
}

fn funnel_probe(host: &dyn Host, names: &HashMap<ItemKey, String>) -> Option<Stack<ItemStack>> {
    let id = names.values().next()?;
    to_stack(host, &make_stack(host, id, 1)?)
}

/// `FunnelBlockEntity.activateExtractor`.
#[allow(clippy::too_many_arguments)]
fn drop_item(
    host: &mut dyn ServerHost,
    level: LevelRef,
    storage: &mut MachineStorage,
    belts: &mut BeltWorld<ItemStack>,
    names: &HashMap<ItemKey, String>,
    angle: i32,
    pos: Pos,
    funnel: &mut Funnel,
    writes: &mut FunnelWrites,
) -> bool {
    let facing = funnel.state.facing;
    // `getEntityOverflowScanningArea`
    let mut low = pos.map(f64::from);
    let high = low.map(|v| v + 1.0);
    if facing != Dir::Up {
        low[1] -= 1.0;
    }
    if let Some(last) = funnel.last_observed {
        let blocking = last.is_alive(host) == Some(true)
            && last.bounding_box(host).is_some_and(|[a, b]| {
                (0..3).all(|i| a[i] < high[i] && b[i] > low[i])
            });
        if blocking {
            return false;
        }
        funnel.last_observed = None;
    }
    let (amount, exact) = funnel.state.amount(false, funnel.count, funnel.up_to);
    let mut run = |host: &mut dyn ServerHost, simulate: bool| {
        let mut target =
            Target::find(host, level, storage, Some(belts), names, angle, pos, facing)?;
        let stack = extract(
            &mut target,
            |t, s| funnel.passes(t.host(), &s.payload),
            exact,
            amount,
            simulate,
        );
        target.finish();
        stack
    };
    if run(host, true).is_none() {
        return false;
    }
    let blocker = level
        .entities_in(host, low, high)
        .unwrap_or_default()
        .into_iter()
        .find(|e| host.item_entity(*e).is_some() || crate::package_entity::is(*e));
    if let Some(blocker) = blocker {
        funnel.last_observed = Some(blocker);
        return false;
    }
    let Some(stack) = run(host, false).and_then(|s| to_item(&s)) else {
        return false;
    };
    crate::redstone::redstone().passed.push((pos, stack.clone()));
    let vertical = facing.axis() == Axis::Y;
    let up = facing == Dir::Up;
    let reach = match (vertical, up) {
        (true, true) => 0.15,
        (true, false) => 0.5,
        _ => 0.25,
    };
    let out = facing.vector();
    let mut at: [f64; 3] =
        std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + f64::from(out[i]) * reach);
    if !vertical {
        at[1] -= 0.45;
    }
    let motion = [0.0, if up { 4.0 / 16.0 } else { 0.0 }, 0.0];
    writes.dropped.push((pos, stack, at, motion));
    true
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: FunnelWrites) {
    let centre = |pos: Pos| pos.map(|v| f64::from(v) + 0.5);
    for (entity, left) in writes.entities {
        match left {
            None => {
                let _ = entity.discard(host);
            }
            Some(stack) => {
                if let Some(item) = host.item_entity(entity) {
                    let _ = item.set_stack(host, stack);
                }
            }
        }
    }
    for (pos, stack, at, motion) in writes.dropped {
        let spawned = level.spawn_item_with_motion(host, at[0], at[1], at[2], stack, motion, 10);
        if let (Ok(Some(entity)), Ok(mut st)) = (spawned, state().lock()) {
            if let Some(funnel) = st.funnels.0.get_mut(&pos) {
                funnel.last_observed = Some(entity);
            }
        }
    }
    for pos in writes.sounds {
        play_flap(host, level, pos);
    }
    for change in writes.trades {
        trade(host, level, change);
    }
    let item_frame = "minecraft:entity.item_frame.add_item";
    let xylophone = "minecraft:block.note_block.iron_xylophone";
    for pos in writes.filter_sounds {
        let _ = level.play_sound(host, item_frame, centre(pos), SoundSource::Blocks, 0.25, 0.1);
    }
    for pos in writes.amount_sounds {
        let _ = level.play_sound(host, item_frame, centre(pos), SoundSource::Blocks, 0.25, 2.0);
        let _ = level.play_sound(host, xylophone, centre(pos), SoundSource::Blocks, 0.03, 1.125);
    }
}

/// `AllSoundEvents.FUNNEL_FLAP`.
fn play_flap(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let at = pos.map(|v| f64::from(v) + 0.5);
    for (sound, volume, pitch) in [
        ("minecraft:entity.item_frame.rotate_item", 0.125, 1.5),
        ("minecraft:block.wool.break", 0.0425, 0.75),
    ] {
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FunnelClick {
    /// On the filter slot: a short click sets the filter, holding opens the amount board.
    Filter,
    Wrench,
    Dismantle,
    Insert,
}

/// Decided the same way on both sides.
pub fn classify(
    state: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<FunnelClick> {
    let funnel = FunnelState::from_state(state)?;
    let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    if !sneaking && funnel.hits_slot(face, local) {
        return Some(FunnelClick::Filter);
    }
    match held {
        // `FunnelItem.funnelItemAlwaysPlacesWhenUsed`
        Some("create:andesite_funnel" | "create:brass_funnel") => None,
        Some("create:wrench") if sneaking => Some(FunnelClick::Dismantle),
        Some("create:wrench") => Some(FunnelClick::Wrench),
        Some("create:mechanical_arm") | None => None,
        Some(_) if !sneaking && face == funnel.facing && funnel.accepts_items() => {
            Some(FunnelClick::Insert)
        }
        _ => None,
    }
}

/// `IWrenchable.onSneakWrenched`: the block goes into the player's inventory.
pub fn dismantle(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128) {
    let creative = host
        .player(player)
        .and_then(|p| p.is_creative(host))
        .unwrap_or(false);
    let clipboard = crate::clipboard::dismantled(&*host, pos);
    let drops = level.destroy_block(host, pos, true, None, true);
    let drops = drops.map(|d| d.map(|all| all.into_iter().map(|s| crate::cloths::picked_up(pos, s)).collect::<Vec<_>>()));
    if let (Ok(Some(drops)), false, Some(p)) = (drops, creative, host.player(player)) {
        for stack in drops.into_iter().chain(clipboard) {
            let _ = p.give_stack(host, stack);
        }
    }
    for sound in ["minecraft:entity.item.pickup", "minecraft:block.netherite_block.hit"] {
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, 0.25, 0.75);
    }
}

pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    block: &str,
    player: u128,
    held: Option<&ItemStack>,
    click: FunnelClick,
) {
    let Some(old) = FunnelState::from_state(block) else {
        return;
    };
    match click {
        // With an amount to set, the client tells a short click from holding.
        FunnelClick::Filter => crate::with_state(host, |host, st| {
            let above_belt = st.belts.segment(below(pos)).is_some();
            if st.funnels.get(pos).is_some_and(|f| !f.count_visible(host, above_belt)) {
                st.pending_filters.push((pos, FilterChange::Item { player }));
            }
        }),
        FunnelClick::Wrench => {
            let support = block_string(host, level, below(pos))
                .map_or(Support::None, |s| Support::from_state(&s));
            let new = old.wrenched(support);
            if new != old {
                set_state(host, level, pos, &new.state_string());
            }
        }
        FunnelClick::Dismantle => dismantle(host, level, pos, player),
        FunnelClick::Insert => {
            let Some(stack) = held.and_then(|s| to_stack(host, s)) else {
                return;
            };
            let mut writes = FunnelWrites::default();
            let mut left = stack.clone();
            crate::with_state(host, |host, st| {
                crate::ensure_item_cache(host, st);
                let CreateState {
                    belts,
                    storage,
                    item_names,
                    belt_random,
                    funnels,
                    ..
                } = st;
                funnels.set_state(pos, Some(old));
                left = try_insert(
                    host, level, storage, belts, item_names, belt_random, funnels, pos, &stack,
                    false, &mut writes,
                );
            });
            if left.count != stack.count {
                if let Some(p) = host.player(player) {
                    if let Some(slot) = p.selected_slot(host) {
                        let rest = to_item(&left).filter(|_| left.count > 0);
                        let _ = p.set_inventory_slot(host, slot as u32, rest);
                    }
                }
            }
            apply_writes(host, level, writes);
        }
    }
}

/// What the client's value settings handler asks of a filter slot.
#[derive(Clone, Copy, Debug)]
pub enum FilterChange {
    /// `onShortInteract`
    Item { player: u128 },
    /// `setValueSettings`
    Amount { count: u32, up_to: bool },
    /// A short click on one side of a brass tunnel.
    TunnelItem { player: u128, side: Dir },
    TunnelMode(tunnels::Mode),
    ArmMode(crate::engine::mechanical_arm::SelectionMode),
    /// A windmill's direction or a Mechanical Bearing's movement mode.
    BearingSetting(i32),
    /// Row and value of a pulse block's board.
    Interval(i32, i32),
    /// The same for a Valve Handle.
    Valve(i32, i32),
    /// How much one purchase at a Table Cloth costs.
    Price(u32),
}

fn one_of(mut stack: ItemStack) -> Option<ItemStack> {
    stack.set_count(1).is_ok().then_some(stack)
}

/// The List, Attribute or Package Filter in the slot at `pos`.
fn filter_item_at(st: &CreateState, pos: Pos, side: Option<Dir>) -> Option<ItemStack> {
    let there = filter_items(st, pos).into_iter().find(|(at, _)| *at == side);
    there.and_then(|(_, item)| item.data).map(|item| *item)
}

/// Every filter item in the block at `pos`, with the side of a tunnel it is on. They drop when
/// the block goes; plain items were never taken.
pub fn filter_items(st: &CreateState, pos: Pos) -> Vec<(Option<Dir>, HeldItem)> {
    let mut all = Vec::new();
    let mut add = |side: Option<Dir>, item: Option<&ItemStack>| {
        if let Some(item) = item
            && let Some(id) = st.item_names.get(&item.item()).filter(|id| filters::is_filter(id))
        {
            all.push((side, HeldItem { item_id: id.clone(), count: 1, data: Some(Box::new(item.clone())) }));
        }
    };
    if let Some(watcher) = crate::redstone::redstone().watchers.get(&pos) {
        add(None, watcher.filter.as_ref());
    }
    add(None, st.funnels.get(pos).and_then(|f| f.filter.as_ref()));
    add(None, st.storage.chutes.get(pos).and_then(|c| c.filter.item.as_ref()));
    add(None, st.storage.deployers.get(&pos).and_then(|d| d.filter.as_ref()));
    for (side, item) in st.tunnels.get(pos).into_iter().flat_map(|t| &t.filters) {
        add(Some(*side), Some(item));
    }
    let held = [
        st.storage.basins.get(&pos).and_then(|b| b.filter.as_ref()),
        st.storage.saws.get(&pos).and_then(|s| s.filter.as_ref()),
        st.storage.pipes.get(pos).and_then(|p| p.filter.as_ref()),
    ];
    for item in held.into_iter().flatten().filter(|h| filters::is_filter(&h.item_id)) {
        all.push((None, item.clone()));
    }
    for filter in st.stock.tickers.get(&pos).into_iter().flat_map(|t| &t.categories) {
        if let Some(id) = st.item_names.get(&filter.item()) {
            let data = Some(Box::new(filter.clone()));
            all.push((None, HeldItem { item_id: id.clone(), count: filter.count(), data }));
        }
    }
    all
}

/// `FilteringBehaviour.getFilter` for a block with a filter slot, on the side of a tunnel. None when
/// it has no slot.
pub fn filter_slot(host: &dyn Host, st: &CreateState, pos: Pos, side: Dir) -> Option<Option<ItemStack>> {
    if let Some(watcher) = crate::redstone::redstone().watchers.get(&pos) {
        return Some(watcher.filter.clone());
    }
    if let Some(tunnel) = st.tunnels.get(pos).filter(|t| t.has_side(side)) {
        return Some(tunnel.filters.iter().find(|(d, _)| *d == side).map(|(_, f)| f.clone()));
    }
    if let Some(chute) = st.storage.chutes.get(pos).filter(|c| c.state.smart) {
        return Some(chute.filter.item.clone());
    }
    if let Some(cloth) = st.cloths.all.get(&pos).filter(|c| c.is_shop()) {
        return Some(cloth.price.clone());
    }
    let named = |item: Option<&HeldItem>| Some(item.and_then(|i| i.with_count(1).stack(host)));
    if st.known_basins.contains(&pos) {
        return named(st.storage.basins.get(&pos).and_then(|b| b.filter.as_ref()));
    }
    if let Some(deployer) = st.storage.deployers.get(&pos) {
        return Some(deployer.filter.clone());
    }
    if let Some(pipe) = st.storage.pipes.get(pos).filter(|p| p.shape.kind == crate::pipes::Kind::Smart) {
        return named(pipe.filter.as_ref());
    }
    if st.kinetics.nodes.get(&pos).is_some_and(|n| n.block_id == crate::saw::ID) {
        return named(st.storage.saws.get(&pos).and_then(|s| s.filter.as_ref()));
    }
    st.funnels.get(pos).filter(|f| f.state.brass).map(|f| f.filter.clone())
}

/// Puts a copied filter into the slot [`filter_slot`] speaks of.
pub fn put_filter(
    host: &dyn Host,
    st: &mut CreateState,
    pos: Pos,
    side: Dir,
    filter: Option<ItemStack>,
    id: Option<&str>,
) -> bool {
    let side = st.tunnels.get(pos).is_some_and(|t| t.has_side(side)).then_some(side);
    set_filter(host, st, pos, side, filter, id) == Some(true)
}

/// `FilteringBehaviour.setFilter` for whatever is at `pos`: whether it takes the item, or None when
/// nothing there has a filter.
fn set_filter(
    host: &dyn Host,
    st: &mut CreateState,
    pos: Pos,
    side: Option<Dir>,
    held: Option<ItemStack>,
    id: Option<&str>,
) -> Option<bool> {
    if let Some(watcher) = crate::redstone::redstone().watchers.get_mut(&pos) {
        watcher.filter = held;
        watcher.look_again();
        return Some(true);
    }
    if let Some(side) = side {
        let tunnel = st.tunnels.get_mut(pos).filter(|t| t.has_side(side))?;
        tunnel.filters.retain(|(d, _)| *d != side);
        tunnel.filters.extend(held.map(|f| (side, f)));
        return Some(true);
    }
    if let Some(chute) = st.storage.chutes.get_mut(pos).filter(|c| c.state.smart) {
        let filter = &mut chute.filter;
        filter.max = crate::chute_hooks::max_count(host, held.as_ref());
        filter.item = held;
        if !filter.up_to && filter.item.is_some() {
            filter.count = filter.count.min(filter.max);
        }
        return Some(true);
    }
    if let Some(cloth) = st.cloths.all.get_mut(&pos).filter(|c| c.is_shop()) {
        if id.is_some_and(|id| id == crate::cloths::LIST || filters::is_filter(id)) {
            return Some(false);
        }
        cloth.price = held.and_then(|s| to_stack(host, &s)).map(|s| s.payload);
        return Some(true);
    }
    // These also test recipes and fluids.
    let named = held.as_ref().map(|s| {
        // A filter item keeps its data, or a new one couldn't be told apart when it drops.
        let mut named = HeldItem::of(host, s).with_count(1);
        if filters::is_filter(&named.item_id) {
            named.data = Some(Box::new(s.clone()));
        }
        named
    });
    if st.known_basins.contains(&pos) {
        let basin = st.storage.basin(pos);
        basin.filter = named;
        basin.changed = true;
        return Some(true);
    }
    if let Some(deployer) = st.storage.deployers.get_mut(&pos) {
        deployer.filter = held;
        return Some(true);
    }
    if let Some(pipe) = st.storage.pipes.get_mut(pos).filter(|p| p.shape.kind == crate::pipes::Kind::Smart) {
        pipe.filter = named;
        st.storage.pipes.propagate(pos);
        return Some(true);
    }
    if st.kinetics.nodes.get(&pos).is_some_and(|n| n.block_id == crate::saw::ID) {
        st.storage.saws.entry(pos).or_default().filter = named;
        return Some(true);
    }
    let funnel = st.funnels.0.get_mut(&pos)?;
    funnel.filter = held;
    if !funnel.up_to && funnel.filter.is_some() {
        funnel.count = funnel.count.min(funnel.max_count(host));
    }
    Some(true)
}

fn apply_filter_clicks(host: &dyn Host, st: &mut CreateState, writes: &mut FunnelWrites) {
    for (pos, change) in std::mem::take(&mut st.pending_filters) {
        match change {
            FilterChange::Item { player } | FilterChange::TunnelItem { player, .. } => {
                let held = host.player(player).and_then(|p| {
                    let slot = p.selected_slot(host)? as u32;
                    let slots = p.inventory_slots(host)?;
                    Some(slots.into_iter().find(|(i, _)| *i == slot).map(|(_, s)| s))
                });
                let Some(held) = held else { continue };
                let id = held.as_ref().and_then(|s| crate::resolve_item_with_state(host, st, s.item()));
                // `canShortInteract`
                if matches!(id.as_deref(), Some("create:wrench" | "create:mechanical_arm")) {
                    continue;
                }
                let side = match change {
                    FilterChange::TunnelItem { side, .. } => Some(side),
                    _ => None,
                };
                let special = id.as_deref().is_some_and(filters::is_filter);
                let held = held.and_then(|h| if special { one_of(h) } else { Some(h) });
                let back = filter_item_at(st, pos, side);
                let used = held.clone().filter(|_| special);
                match set_filter(host, st, pos, side, held, id.as_deref()) {
                    Some(true) => {
                        writes.filter_sounds.push(pos);
                        writes.trades.push(Trade { player, back, used, refused: false });
                    }
                    Some(false) => writes.trades.push(Trade { player, back: None, used: None, refused: true }),
                    None => {}
                }
            }
            FilterChange::TunnelMode(mode) => {
                if st.tunnels.get(pos).is_some_and(|t| t.mode != mode) {
                    st.tunnels.set_mode(pos, mode);
                    writes.amount_sounds.push(pos);
                }
            }
            FilterChange::ArmMode(mode) => {
                if let Some(arm) = st.storage.arms.get_mut(&pos).filter(|a| a.mode != mode) {
                    arm.mode = mode;
                    writes.amount_sounds.push(pos);
                }
            }
            FilterChange::Price(amount) => {
                if let Some(cloth) = st.cloths.all.get_mut(&pos).filter(|c| c.amount != amount) {
                    cloth.amount = amount;
                    writes.amount_sounds.push(pos);
                }
            }
            FilterChange::BearingSetting(index) => {
                if st.storage.actuators.get_mut(&pos).is_some_and(|a| a.set_mode(index)) {
                    writes.amount_sounds.push(pos);
                }
                if st.storage.windmills.get_mut(&pos).is_some_and(|m| m.set_setting(index)) {
                    writes.amount_sounds.push(pos);
                }
                let engine = st.storage.steam.engines.get_mut(&pos).filter(|e| e.ccw != (index == 1));
                if let Some(engine) = engine {
                    engine.ccw = index == 1;
                    writes.amount_sounds.push(pos);
                }
            }
            FilterChange::Interval(row, value) => {
                let interval = crate::redstone::interval_of(row, value);
                let changed = crate::redstone::redstone()
                    .diodes
                    .get_mut(&pos)
                    .is_some_and(|d| d.set_interval(interval));
                if changed {
                    writes.amount_sounds.push(pos);
                }
            }
            FilterChange::Valve(row, value) => {
                if crate::valves::set(pos, row, value) {
                    writes.amount_sounds.push(pos);
                }
            }
            FilterChange::Amount { count, up_to } => {
                if let Some(chute) = st.storage.chutes.get_mut(pos).filter(|c| c.state.smart) {
                    let filter = &mut chute.filter;
                    if (filter.count, filter.up_to) != (count, up_to) {
                        writes.amount_sounds.push(pos);
                        filter.count = count.clamp(1, filter.max);
                        filter.up_to = up_to;
                    }
                    continue;
                }
                if let Some(funnel) = st
                    .funnels
                    .0
                    .get_mut(&pos)
                    .filter(|f| (f.count, f.up_to) != (count, up_to))
                {
                    writes.amount_sounds.push(pos);
                    funnel.count = count.clamp(1, funnel.max_count(host));
                    funnel.up_to = up_to;
                }
            }
        }
    }
}
