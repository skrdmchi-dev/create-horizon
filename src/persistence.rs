//! Saves machines with the chunk they stand in, as Create's block entities are.
//!
//! The mod keeps its machines in memory. Every second, and right before the world is saved, what
//! they hold is copied into a chunk attachment, which the game writes with the chunk's blocks and
//! chests. Tag names follow Create's own `write` methods where it has them.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Mutex;

use mod_api::{
    AttachmentCodec, AttachmentType, Compound, Holder, Host, ItemStack, LevelRef, ServerHost, Tag,
};

use crate::belts::BeltWorld;
use crate::engine::burner::{Burner, Fuel};
use crate::engine::fan::{Processing, ProcessingType};
use crate::belt_hooks::{to_item, to_stack};
use crate::engine::mechanical_arm::{Phase as ArmPhase, Point, PointKind, SelectionMode};
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::PressMode;
use crate::engine::transport::{Inventory, Stack, Transported};
use crate::basin_hooks::BasinState;
use crate::arm_hooks::Arm;
use crate::crafter_hooks::{ConnectedInput, Crafter};
use crate::deployer_hooks::DeployerState;
use crate::engine::basin::{Fluid, Item};
use crate::engine::deployer::{Mode, Phase, Stationary};
use crate::recipes::{FluidContainerState, HeldItem, ItemKind, MillstoneState};
use crate::actuators::{self, Actuator, Kind as Drives, Run};
use crate::engine::contraption::{collider::Place, gantry::GantryMotion};
use crate::gantries::{self, Gantry};
use crate::chutes::Chute;
use crate::engine::saw_processing::CuttingCycle;
use crate::crusher::Crusher;
use crate::saw::SawState;
use crate::tunnels::{self, SameItem};
use crate::vaults::Part;
use crate::sequenced_gearshift::{Context, Instruction, Kind, Modifier, Sequencer};
use crate::redstone::{Link, Redstone, redstone};
use crate::engine::contraption::{QuarterTurn, glue::Volume};
use crate::contraptions::{Body, Held, Owner};
use crate::engine::contraption::windmill::Windmill;
use crate::windmills::Bearing;
use crate::gauges::{At, Connection, Gauge, Promises, Slot};
use crate::stock_hooks::{Network, id_tag, read_id};
use crate::CreateState;

type Pos = [i32; 3];
type Chunk = [i32; 2];

/// How long a loaded piston waits for the shafts driving it before it counts as stopped.
const WAKE_TICKS: u64 = 100;

static MACHINES: AttachmentType<Compound> = AttachmentType {
    namespace: "create",
    name: "machines",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok(c.clone()),
    }),
    copy_on_death: false,
    sync: false,
};

/// Item Vaults hold up to 1620 stacks, so they are only written when they change.
static VAULTS: AttachmentType<Compound> = AttachmentType {
    namespace: "create",
    name: "vaults",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok(c.clone()),
    }),
    copy_on_death: false,
    sync: false,
};

/// What is known about the chunks of the open world.
#[derive(Default)]
pub struct Saves {
    /// Loaded, but not read yet.
    arrived: Vec<Chunk>,
    /// Read once: from then on memory is newer than the chunk.
    read: HashSet<Chunk>,
    /// Data that could not be read is left as it is.
    unreadable: HashSet<Chunk>,
    written: HashMap<Chunk, Compound>,
    /// The saved blocks of Item Vaults.
    vaults: HashMap<Chunk, BTreeMap<Pos, Compound>>,
    /// Items for belts whose chain is not complete yet, by controller.
    belts: HashMap<Pos, Inventory<ItemStack>>,
    waking: HashMap<Pos, u64>,
}

impl Saves {
    pub fn arrived(&mut self, chunk: Chunk) {
        self.arrived.push(chunk);
    }

    pub fn woke(&mut self, pos: Pos) {
        self.waking.remove(&pos);
    }

    pub fn is_waking(&self, pos: Pos, tick: u64) -> bool {
        self.waking.get(&pos).is_some_and(|until| tick < *until)
    }
}

pub fn chunk_of(pos: Pos) -> Chunk {
    [pos[0] >> 4, pos[2] >> 4]
}

// ---------------------------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------------------------

pub(crate) fn put(c: &mut Compound, key: &str, tag: Tag) {
    c.insert(key.into(), tag);
}

pub(crate) fn put_int(c: &mut Compound, key: &str, value: i32) {
    put(c, key, Tag::Int(value));
}

pub(crate) fn put_float(c: &mut Compound, key: &str, value: f32) {
    put(c, key, Tag::Float(value.to_bits()));
}

pub(crate) fn put_bool(c: &mut Compound, key: &str, value: bool) {
    put(c, key, Tag::Byte(i8::from(value)));
}

pub(crate) fn put_text(c: &mut Compound, key: &str, value: &str) {
    put(c, key, Tag::String(value.into()));
}

pub(crate) fn get<'a>(c: &'a Compound, key: &str) -> Option<&'a Tag> {
    c.get(&key.into())
}

pub(crate) fn get_mut<'a>(c: &'a mut Compound, key: &str) -> Option<&'a mut Tag> {
    c.get_mut(&key.into())
}

pub(crate) fn take(c: &mut Compound, key: &str) -> Option<Tag> {
    c.remove(&key.into())
}

pub(crate) fn int(c: &Compound, key: &str) -> Option<i32> {
    match get(c, key)? {
        Tag::Int(v) => Some(*v),
        _ => None,
    }
}

fn count(c: &Compound, key: &str) -> Option<u32> {
    int(c, key).and_then(|v| u32::try_from(v).ok())
}

pub(crate) fn float(c: &Compound, key: &str) -> Option<f32> {
    match get(c, key)? {
        Tag::Float(bits) => Some(f32::from_bits(*bits)).filter(|v| v.is_finite()),
        _ => None,
    }
}

pub(crate) fn flag(c: &Compound, key: &str) -> bool {
    matches!(get(c, key), Some(Tag::Byte(v)) if *v != 0)
}

pub(crate) fn text(c: &Compound, key: &str) -> Option<String> {
    match get(c, key)? {
        Tag::String(v) => v.to_string().ok(),
        _ => None,
    }
}

pub(crate) fn child<'a>(c: &'a Compound, key: &str) -> Option<&'a Compound> {
    match get(c, key)? {
        Tag::Compound(v) => Some(v),
        _ => None,
    }
}

pub(crate) fn children<'a>(c: &'a Compound, key: &str) -> impl Iterator<Item = &'a Compound> {
    let list = match get(c, key) {
        Some(Tag::List(list)) => list.as_slice(),
        _ => &[],
    };
    list.iter().filter_map(|tag| match tag {
        Tag::Compound(v) => Some(v),
        _ => None,
    })
}

pub(crate) fn list(items: impl Iterator<Item = Compound>) -> Tag {
    Tag::List(items.map(Tag::Compound).collect())
}

fn side(c: &Compound, key: &str) -> Option<Dir> {
    usize::try_from(int(c, key)?).ok().and_then(|i| Dir::ALL.get(i).copied())
}

// ---------------------------------------------------------------------------------------------
// Items and fluids
// ---------------------------------------------------------------------------------------------

/// How an item payload is turned into tags and back.
trait Items<T> {
    fn write(&self, item: &T) -> Option<Compound>;
    fn read(&self, tag: &Compound) -> Option<T>;
}

impl Items<ItemStack> for &dyn Host {
    fn write(&self, item: &ItemStack) -> Option<Compound> {
        item.to_saved_nbt(*self)
    }

    fn read(&self, tag: &Compound) -> Option<ItemStack> {
        ItemStack::from_saved_nbt(*self, tag)
    }
}

fn write_stack<T>(items: &impl Items<T>, stack: &Stack<T>) -> Option<Compound> {
    let mut c = Compound::new();
    put(&mut c, "Item", Tag::Compound(items.write(&stack.payload)?));
    put_int(&mut c, "Count", stack.count as i32);
    put_int(&mut c, "Max", stack.maximum as i32);
    Some(c)
}

fn read_stack<T>(items: &impl Items<T>, c: &Compound) -> Option<Stack<T>> {
    Some(Stack {
        payload: items.read(child(c, "Item")?)?,
        count: count(c, "Count").filter(|n| *n > 0)?,
        maximum: count(c, "Max")?,
    })
}

fn write_held(items: &impl Items<ItemStack>, held: &HeldItem) -> Compound {
    let mut c = Compound::new();
    put_text(&mut c, "id", &held.item_id);
    put_int(&mut c, "count", held.count as i32);
    if let Some(item) = held.data.as_ref().and_then(|data| items.write(data)) {
        put(&mut c, "Item", Tag::Compound(item));
    }
    c
}

fn read_held(items: &impl Items<ItemStack>, c: &Compound) -> Option<HeldItem> {
    Some(HeldItem {
        item_id: text(c, "id")?,
        count: count(c, "count").filter(|n| *n > 0)?,
        data: child(c, "Item").and_then(|i| items.read(i)).map(Box::new),
    })
}

/// `DepotMountedStorage.insertItem` on a depot as it is saved. What is left over of `amount`.
pub(crate) fn fill_depot(host: &dyn Host, machine: &mut Compound, one: &ItemStack, amount: u32, limit: u32) -> u32 {
    let held = child(machine, "Depot").and_then(|c| read_held(&host, c));
    let new = HeldItem::of(host, one);
    let has = match &held {
        Some(held) if !held.same(&new) => return amount,
        held => held.as_ref().map_or(0, |h| h.count),
    };
    let more = amount.min(limit.saturating_sub(has));
    if more > 0 {
        if let Some(Tag::Compound(depot)) = get_mut(machine, "Depot") {
            put_int(depot, "count", (has + more) as i32);
        } else {
            put(machine, "Depot", Tag::Compound(write_held(&host, &new.with_count(more))));
        }
    }
    amount - more
}

/// `PackagerBlockEntity.write`
fn write_packager(items: &impl Items<ItemStack>, packager: &crate::packager_hooks::Packager) -> Compound {
    let mut c = Compound::new();
    put_bool(&mut c, "Active", packager.active);
    put_bool(&mut c, "AnimationInward", packager.inward);
    put_int(&mut c, "AnimationTicks", packager.ticks);
    put(&mut c, "QueuedExitingPackages", list(packager.queue.iter().filter_map(|s| write_stack(items, s))));
    for (key, stack) in [("HeldBox", &packager.held), ("InsertedBox", &packager.unwrapped)] {
        if let Some(saved) = stack.as_ref().and_then(|s| write_stack(items, s)) {
            put(&mut c, key, Tag::Compound(saved));
        }
    }
    c
}

fn read_packager(items: &impl Items<ItemStack>, c: &Compound, packager: &mut crate::packager_hooks::Packager) {
    packager.active = flag(c, "Active");
    packager.inward = flag(c, "AnimationInward");
    packager.ticks = int(c, "AnimationTicks").unwrap_or(0).clamp(0, crate::packager::CYCLE);
    packager.queue = children(c, "QueuedExitingPackages").filter_map(|s| read_stack(items, s)).collect();
    packager.held = child(c, "HeldBox").and_then(|s| read_stack(items, s));
    packager.unwrapped = child(c, "InsertedBox").and_then(|s| read_stack(items, s));
}

/// `PackagePortBlockEntity.write` and `FrogportBlockEntity.write`
fn write_frogport(items: &impl Items<ItemStack>, port: &crate::frogport_hooks::Frogport) -> Compound {
    let mut c = Compound::new();
    if let Some(target) = &port.target {
        let mut t = Compound::new();
        put(&mut t, "relative_pos", Tag::IntArray(target.offset.to_vec()));
        put_float(&mut t, "chain_pos", target.at);
        if let Some(connection) = target.connection {
            put(&mut t, "connection", Tag::IntArray(connection.to_vec()));
        }
        put_bool(&mut t, "flipped", target.flipped);
        put(&mut c, "Target", Tag::Compound(t));
    }
    put_text(&mut c, "AddressFilter", &port.filter);
    put_bool(&mut c, "AcceptsPackages", port.accepts);
    let slots = port.slots.iter().enumerate().filter_map(|(i, s)| {
        let mut saved = write_stack(items, s.as_ref()?)?;
        put_int(&mut saved, "Slot", i as i32);
        Some(saved)
    });
    put(&mut c, "Inventory", list(slots));
    put_float(&mut c, "PlacedYaw", port.yaw);
    put_bool(&mut c, "FailedLastExport", port.failed);
    put_bool(&mut c, "Goggles", port.goggles);
    if let Some((moving, item)) = port.moving.as_ref().and_then(|m| Some((m, m.item.as_ref()?)))
        && let Some(saved) = write_stack(items, item)
    {
        put(&mut c, "AnimatedPackage", Tag::Compound(saved));
        put_bool(&mut c, "Deposit", moving.deposit);
    }
    c
}

fn read_frogport(items: &impl Items<ItemStack>, c: &Compound) -> crate::frogport_hooks::Frogport {
    let offset = |c: &Compound, key: &str| match get(c, key) {
        Some(Tag::IntArray(v)) => <Pos>::try_from(v.to_vec()).ok(),
        _ => None,
    };
    let target = child(c, "Target").and_then(|t| {
        Some(crate::frogports::Target {
            offset: offset(t, "relative_pos")?,
            connection: offset(t, "connection"),
            at: float(t, "chain_pos")?,
            flipped: flag(t, "flipped"),
        })
    });
    let mut port = crate::frogport_hooks::Frogport::default();
    port.target = target;
    port.filter = text(c, "AddressFilter").unwrap_or_default();
    port.accepts = flag(c, "AcceptsPackages");
    port.yaw = float(c, "PlacedYaw").unwrap_or(0.0);
    port.failed = flag(c, "FailedLastExport");
    port.goggles = flag(c, "Goggles");
    for saved in children(c, "Inventory") {
        let slot = int(saved, "Slot").and_then(|i| port.slots.get_mut(usize::try_from(i).ok()?));
        if let Some(slot) = slot {
            *slot = read_stack(items, saved);
        }
    }
    if let Some(item) = child(c, "AnimatedPackage").and_then(|s| read_stack(items, s)) {
        port.start(item, flag(c, "Deposit"));
    }
    port
}

type Conveyor = crate::chain_conveyor::Conveyor<Stack<ItemStack>>;

/// `ChainConveyorBlockEntity.write`
fn write_promises(items: &impl Items<ItemStack>, promises: &Promises<ItemStack>) -> Tag {
    list(promises.0.iter().filter_map(|(stack, age)| {
        let mut c = write_stack(items, stack)?;
        put_int(&mut c, "TicksExisted", *age);
        Some(c)
    }))
}

fn read_promises(items: &impl Items<ItemStack>, c: &Compound, key: &str) -> Promises<ItemStack> {
    let one = |c| Some((read_stack(items, c)?, int(c, "TicksExisted").unwrap_or(0)));
    Promises(children(c, key).filter_map(one).collect())
}

/// `FactoryPanelPosition`, from the block the gauge is on.
fn write_at(c: &mut Compound, pos: Pos, at: At) {
    put(c, "Offset", Tag::IntArray((0..3).map(|i| at.pos[i] - pos[i]).collect()));
    put_int(c, "Slot", at.slot as i32);
}

fn read_at(c: &Compound, pos: Pos) -> Option<At> {
    let Some(Tag::IntArray(offset)) = get(c, "Offset") else { return None };
    let offset = <Pos>::try_from(offset.to_vec()).ok()?;
    let slot = usize::try_from(int(c, "Slot")?).ok()?;
    Some(At { pos: crate::tunnels::add(pos, offset), slot: *Slot::ALL.get(slot)? })
}

fn write_connection(c: &mut Compound, connection: &Connection) {
    put_int(c, "Amount", connection.amount as i32);
    put_int(c, "ArrowBending", connection.bend);
}

fn read_connection(c: &Compound) -> Connection {
    Connection::new(count(c, "Amount").unwrap_or(1), int(c, "ArrowBending").unwrap_or(-1))
}

/// `FactoryPanelBehaviour.write`
fn write_gauge(items: &impl Items<ItemStack>, pos: Pos, gauge: &Gauge<ItemStack>) -> Compound {
    let mut c = Compound::new();
    if let Some(filter) = gauge.filter.as_ref().and_then(|f| items.write(f)) {
        put(&mut c, "Filter", Tag::Compound(filter));
    }
    for (key, value) in [
        ("FilterAmount", gauge.count as i32),
        ("Timer", gauge.timer),
        ("LastLevel", gauge.in_storage as i32),
        ("LastPromised", gauge.promised as i32),
        ("RecipeOutput", gauge.output as i32),
        ("PromiseClearingInterval", gauge.expiry),
    ] {
        put_int(&mut c, key, value);
    }
    for (key, value) in [
        ("UpTo", gauge.up_to),
        ("Satisfied", gauge.satisfied),
        ("PromisedSatisfied", gauge.promised_satisfied),
        ("Waiting", gauge.waiting),
        ("RedstonePowered", gauge.powered),
    ] {
        put_bool(&mut c, key, value);
    }
    put_text(&mut c, "RecipeAddress", &gauge.address);
    put(&mut c, "Freq", id_tag(gauge.network));
    let one = |at: &At| {
        let mut c = Compound::new();
        write_at(&mut c, pos, *at);
        c
    };
    put(&mut c, "Targeting", list(gauge.targeting.iter().map(one)));
    put(&mut c, "TargetedBy", list(gauge.inputs.iter().map(|(at, connection)| {
        let mut c = one(at);
        write_connection(&mut c, connection);
        c
    })));
    put(&mut c, "TargetedByLinks", list(gauge.links.iter().map(|(link, (slot, connection))| {
        let mut c = one(&At { pos: *link, slot: *slot });
        write_connection(&mut c, connection);
        c
    })));
    put(&mut c, "Craft", list(gauge.arrangement.iter().map(|item| {
        item.as_ref().and_then(|i| items.write(i)).unwrap_or_default()
    })));
    put(&mut c, "Promises", write_promises(items, &gauge.promises));
    c
}

fn read_gauge(items: &impl Items<ItemStack>, pos: Pos, c: &Compound) -> Option<Gauge<ItemStack>> {
    let mut gauge = Gauge::new(read_id(c, "Freq")?);
    gauge.filter = child(c, "Filter").and_then(|f| items.read(f));
    gauge.count = count(c, "FilterAmount").unwrap_or(0);
    gauge.timer = int(c, "Timer").unwrap_or(0);
    gauge.in_storage = count(c, "LastLevel").unwrap_or(0);
    gauge.promised = count(c, "LastPromised").unwrap_or(0);
    gauge.output = count(c, "RecipeOutput").unwrap_or(1);
    gauge.expiry = int(c, "PromiseClearingInterval").unwrap_or(-1);
    gauge.up_to = flag(c, "UpTo");
    gauge.satisfied = flag(c, "Satisfied");
    gauge.promised_satisfied = flag(c, "PromisedSatisfied");
    gauge.waiting = flag(c, "Waiting");
    gauge.powered = flag(c, "RedstonePowered");
    gauge.address = text(c, "RecipeAddress").unwrap_or_default();
    gauge.targeting = children(c, "Targeting").filter_map(|c| read_at(c, pos)).collect();
    gauge.inputs = children(c, "TargetedBy").filter_map(|c| Some((read_at(c, pos)?, read_connection(c)))).collect();
    let link = |c| read_at(c, pos).map(|at| (at.pos, (at.slot, read_connection(c))));
    gauge.links = children(c, "TargetedByLinks").filter_map(link).collect();
    gauge.arrangement = children(c, "Craft").map(|c| items.read(c)).collect();
    gauge.promises = read_promises(items, c, "Promises");
    Some(gauge)
}

fn write_conveyor(items: &impl Items<ItemStack>, conveyor: &Conveyor) -> Compound {
    let packages = |all: &[crate::chain_conveyor::Package<Stack<ItemStack>>]| {
        list(all.iter().filter_map(|p| {
            let mut c = Compound::new();
            put_float(&mut c, "Position", p.at);
            put_text(&mut c, "Address", &p.address);
            put(&mut c, "Item", Tag::Compound(write_stack(items, &p.item)?));
            Some(c)
        }))
    };
    let mut c = Compound::new();
    let connections: Vec<[i32; 3]> = conveyor.connections.iter().copied().collect();
    put(&mut c, "Connections", Tag::IntArray(connections.concat()));
    put_bool(&mut c, "Reversed", conveyor.reversed);
    put(&mut c, "LoopingPackages", packages(&conveyor.looping));
    put(&mut c, "TravellingPackages", list(conveyor.travelling.iter().map(|(target, all)| {
        let mut c = Compound::new();
        put(&mut c, "Target", Tag::IntArray(target.to_vec()));
        put(&mut c, "Packages", packages(all));
        c
    })));
    c
}

fn read_conveyor(items: &impl Items<ItemStack>, c: &Compound) -> Conveyor {
    let offsets = |c: &Compound, key: &str| -> Vec<Pos> {
        let Some(Tag::IntArray(all)) = get(c, key) else { return Vec::new() };
        all.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect()
    };
    let packages = |c: &Compound, key: &str| -> Vec<_> {
        let one = |c: &Compound| {
            let item = read_stack(items, child(c, "Item")?)?;
            let address = text(c, "Address").unwrap_or_default();
            Some(crate::chain_conveyor::Package::new(float(c, "Position")?, item, address))
        };
        children(c, key).filter_map(one).collect()
    };
    let mut conveyor = Conveyor { reversed: flag(c, "Reversed"), ..Conveyor::default() };
    conveyor.connections.extend(offsets(c, "Connections"));
    conveyor.looping = packages(c, "LoopingPackages");
    for chain in children(c, "TravellingPackages") {
        if let Some(&target) = offsets(chain, "Target").first().filter(|t| conveyor.connections.contains(*t)) {
            conveyor.travelling.insert(target, packages(chain, "Packages"));
        }
    }
    conveyor
}

/// `ItemVaultBlockEntity.write`
fn write_vault<T>(items: &impl Items<T>, pos: Pos, part: &Part<T>) -> Compound {
    let mut c = Compound::new();
    put(&mut c, "At", Tag::IntArray(pos.to_vec()));
    if part.update {
        put_bool(&mut c, "Uninitialized", true);
    }
    match part.controller {
        Some(at) => put(&mut c, "Controller", Tag::IntArray(at.to_vec())),
        None => {
            put_int(&mut c, "Size", part.radius);
            put_int(&mut c, "Length", part.length);
        }
    }
    put(&mut c, "Inventory", write_slots(items, &part.slots));
    c
}

fn write_slots<T>(items: &impl Items<T>, slots: &[Option<Stack<T>>]) -> Tag {
    list(slots.iter().enumerate().filter_map(|(slot, stack)| {
        let mut c = write_stack(items, stack.as_ref()?)?;
        put_int(&mut c, "Slot", slot as i32);
        Some(c)
    }))
}

fn read_slots<T>(items: &impl Items<T>, c: &Compound, key: &str, slots: &mut [Option<Stack<T>>]) {
    for saved in children(c, key) {
        if let Some(slot) = count(saved, "Slot").and_then(|s| slots.get_mut(s as usize)) {
            *slot = read_stack(items, saved);
        }
    }
}

/// `TableClothBlockEntity.write`
fn write_cloth(host: &&dyn Host, cloth: &crate::cloths::Cloth) -> Compound {
    let mut c = Compound::new();
    put(&mut c, "Items", list(cloth.items.iter().filter_map(|s| s.to_saved_nbt(*host))));
    put_text(&mut c, "Facing", cloth.facing.name());
    put(&mut c, "RequestData", Tag::Compound(crate::requester::write_order(*host, &cloth.order)));
    put(&mut c, "Target", Tag::IntArray(cloth.target.to_vec()));
    if let Some(owner) = cloth.owner {
        put(&mut c, "OwnerUUID", id_tag(owner));
    }
    if let Some(price) = cloth.price.as_ref().and_then(|s| s.to_saved_nbt(*host)) {
        put(&mut c, "Filter", Tag::Compound(price));
    }
    put_int(&mut c, "FilterAmount", cloth.amount as i32);
    c
}

fn read_cloth(host: &dyn Host, c: &Compound, cloth: &mut crate::cloths::Cloth) {
    cloth.items = children(c, "Items").filter_map(|c| ItemStack::from_saved_nbt(host, c)).collect();
    cloth.facing = text(c, "Facing").map_or(Dir::South, |f| crate::dir_from_str(&f));
    cloth.order = child(c, "RequestData").map(|c| crate::requester::read_order(host, c)).unwrap_or_default();
    if let Some(Tag::IntArray(at)) = get(c, "Target") {
        cloth.target = Pos::try_from(at.as_slice()).unwrap_or_default();
    }
    cloth.owner = read_id(c, "OwnerUUID");
    cloth.price = child(c, "Filter").and_then(|c| ItemStack::from_saved_nbt(host, c));
    cloth.amount = count(c, "FilterAmount").unwrap_or(1).max(1);
}

fn read_vault<T>(items: &impl Items<T>, c: &Compound, axis: crate::kinetics::Axis) -> Part<T> {
    let mut part = Part::new(axis);
    part.update = flag(c, "Uninitialized");
    if let Some(Tag::IntArray(at)) = get(c, "Controller") {
        part.controller = Pos::try_from(at.as_slice()).ok();
    } else {
        part.radius = int(c, "Size").unwrap_or(1).clamp(1, 3);
        part.length = int(c, "Length").unwrap_or(1).clamp(1, 9);
    }
    read_slots(items, c, "Inventory", &mut part.slots);
    part
}

/// A filter that tests more than items: only its name, unless it has data.
fn write_filter(items: &impl Items<ItemStack>, c: &mut Compound, filter: Option<&HeldItem>) {
    if let Some(filter) = filter {
        match filter.data {
            Some(_) => put(c, "Filter", Tag::Compound(write_held(items, filter))),
            None => put_text(c, "Filter", &filter.item_id),
        }
    }
}

fn read_filter(items: &impl Items<ItemStack>, c: &Compound) -> Option<HeldItem> {
    let plain = text(c, "Filter").map(|id| HeldItem::new(id, 1));
    plain.or_else(|| read_held(items, child(c, "Filter")?))
}

/// `PipeConnection.serializeNBT` of every side, a valve's pointer and a filter.
fn write_pipe(items: &impl Items<ItemStack>, pipe: &crate::pipes::Pipe) -> Compound {
    let mut c = Compound::new();
    for (side, connection) in Dir::ALL.into_iter().zip(&pipe.sides) {
        let Some(connection) = connection else { continue };
        let mut s = Compound::new();
        put_float(&mut s, "Inbound", connection.inbound);
        put_float(&mut s, "Outward", connection.outward);
        if connection.source == Some(crate::pipes::Source::Open) {
            let mut end = Compound::new();
            write_fluid(&mut end, &connection.mouth.fluid);
            put_bool(&mut end, "Pulling", connection.mouth.pulling);
            put(&mut s, "OpenEnd", Tag::Compound(end));
        }
        if let Some(flow) = &connection.flow {
            let mut f = Compound::new();
            put_text(&mut f, "Fluid", &flow.fluid);
            put_bool(&mut f, "In", flow.inbound);
            put_float(&mut f, "Progress", flow.progress);
            put(&mut s, "Flow", Tag::Compound(f));
        }
        put(&mut c, side.name(), Tag::Compound(s));
    }
    if matches!(pipe.shape.kind, crate::pipes::Kind::Valve { .. }) {
        put_float(&mut c, "Pointer", pipe.pointer[1]);
    }
    write_filter(items, &mut c, pipe.filter.as_ref());
    c
}

fn read_pipe(items: &impl Items<ItemStack>, c: &Compound, shape: crate::pipes::Shape) -> crate::pipes::Pipe {
    let mut pipe = crate::pipes::Pipe::new(shape);
    for side in Dir::ALL {
        let Some(s) = child(c, side.name()) else { continue };
        let pressure = [float(s, "Inbound").unwrap_or(0.0), float(s, "Outward").unwrap_or(0.0)];
        let mouth = child(s, "OpenEnd").map(|e| crate::pipes::Mouth { pulling: flag(e, "Pulling"), fluid: read_fluid(e) });
        let flow = child(s, "Flow").and_then(|f| {
            let progress = float(f, "Progress").unwrap_or(0.0);
            Some(crate::pipes::Flow {
                fluid: text(f, "Fluid")?,
                inbound: flag(f, "In"),
                complete: progress >= 1.0,
                previous: progress,
                progress,
            })
        });
        pipe.restore_side(side, pressure, mouth, flow);
    }
    if let Some(pointer) = float(c, "Pointer") {
        pipe.pointer = [pointer; 2];
    }
    pipe.filter = read_filter(items, c);
    pipe
}

/// `FluidTankBlockEntity.write`
fn write_tank(part: &crate::tanks::Part) -> Compound {
    let mut c = Compound::new();
    if part.update {
        put_bool(&mut c, "Uninitialized", true);
    }
    match part.controller {
        Some(at) => put(&mut c, "Controller", Tag::IntArray(at.to_vec())),
        None => {
            put_bool(&mut c, "Window", part.window);
            put_int(&mut c, "Size", part.width);
            put_int(&mut c, "Height", part.height);
            write_fluid(&mut c, &part.fluid);
            if part.boiler.active() {
                let mut b = Compound::new();
                put_float(&mut b, "Supply", part.boiler.supply);
                put_int(&mut b, "ActiveHeat", part.boiler.heat);
                put_bool(&mut b, "PassiveHeat", part.boiler.passive);
                put_int(&mut b, "Engines", part.boiler.engines as i32);
                put_int(&mut b, "Whistles", part.boiler.whistles as i32);
                put(&mut c, "Boiler", Tag::Compound(b));
            }
        }
    }
    c
}

fn read_tank(c: &Compound, creative: bool) -> crate::tanks::Part {
    let mut part = crate::tanks::Part::new(creative);
    part.update = flag(c, "Uninitialized");
    if let Some(Tag::IntArray(at)) = get(c, "Controller") {
        part.controller = Pos::try_from(at.as_slice()).ok();
    } else {
        part.window = flag(c, "Window");
        part.width = int(c, "Size").unwrap_or(1).clamp(1, 3);
        part.height = int(c, "Height").unwrap_or(1).clamp(1, 32);
        part.fluid = read_fluid(c);
        if let Some(b) = child(c, "Boiler") {
            part.boiler = crate::engine::boiler::Boiler::restore(
                float(b, "Supply").unwrap_or(0.0).max(0.0),
                int(b, "ActiveHeat").unwrap_or(0),
                flag(b, "PassiveHeat"),
                int(b, "Engines").unwrap_or(0).max(0) as u32,
            );
            part.boiler.whistles = int(b, "Whistles").unwrap_or(0).max(0) as u32;
        }
    }
    part
}

fn write_fluid(c: &mut Compound, fluid: &Option<(String, u32)>) {
    if let Some((id, amount)) = fluid {
        let mut f = Compound::new();
        put_text(&mut f, "id", id);
        put_int(&mut f, "amount", *amount as i32);
        put(c, "Fluid", Tag::Compound(f));
    }
}

fn read_fluid(c: &Compound) -> Option<(String, u32)> {
    let f = child(c, "Fluid")?;
    Some((text(f, "id")?, count(f, "amount").filter(|n| *n > 0)?))
}

// ---------------------------------------------------------------------------------------------
// Machines
// ---------------------------------------------------------------------------------------------

/// `TransportedItemStack.serializeNBT`.
fn write_transported<T>(items: &impl Items<T>, item: &Transported<T>) -> Option<Compound> {
    let mut c = write_stack(items, &item.stack)?;
    put_float(&mut c, "Pos", item.position);
    put_float(&mut c, "PrevPos", item.previous_position);
    put_float(&mut c, "Offset", item.side_offset);
    put_float(&mut c, "PrevOffset", item.previous_side_offset);
    put_int(&mut c, "InSegment", item.inserted_at);
    put_int(&mut c, "Angle", item.angle);
    put_int(&mut c, "InDirection", item.inserted_from as i32);
    if let Some(kind) = item.fan.kind {
        put_text(&mut c, "FanProcessingType", kind.id());
        put_int(&mut c, "FanProcessingTime", item.fan.time);
    }
    put_bool(&mut c, "Locked", item.locked);
    put_bool(&mut c, "LockedExternally", item.externally_locked);
    Some(c)
}

fn read_transported<T>(items: &impl Items<T>, c: &Compound) -> Option<Transported<T>> {
    let kind = text(c, "FanProcessingType").and_then(|id| {
        [
            ProcessingType::Blasting,
            ProcessingType::Haunting,
            ProcessingType::Smoking,
            ProcessingType::Splashing,
        ]
        .into_iter()
        .find(|k| k.id() == id)
    });
    Some(Transported {
        stack: read_stack(items, c)?,
        position: float(c, "Pos")?,
        previous_position: float(c, "PrevPos")?,
        side_offset: float(c, "Offset")?,
        previous_side_offset: float(c, "PrevOffset")?,
        angle: int(c, "Angle")?,
        inserted_at: int(c, "InSegment")?,
        inserted_from: side(c, "InDirection")?,
        locked: flag(c, "Locked"),
        externally_locked: flag(c, "LockedExternally"),
        fan: Processing {
            kind,
            time: int(c, "FanProcessingTime").unwrap_or(0),
        },
        scheduled_removal: false,
    })
}

/// `BeltInventory.write`. Items on their way in are saved as if they had arrived.
fn write_belt<T>(items: &impl Items<T>, inventory: &Inventory<T>) -> Option<Compound> {
    let saved: Vec<Compound> = inventory
        .items
        .iter()
        .chain(&inventory.pending)
        .filter(|i| !i.scheduled_removal && i.stack.count > 0)
        .filter_map(|i| write_transported(items, i))
        .collect();
    if saved.is_empty() {
        return None;
    }
    let mut c = Compound::new();
    put(&mut c, "Items", list(saved.into_iter()));
    put_bool(&mut c, "PositiveOrder", inventory.positive);
    Some(c)
}

fn read_belt<T>(items: &impl Items<T>, c: &Compound) -> Inventory<T> {
    let positive = flag(c, "PositiveOrder");
    let mut read: Vec<Transported<T>> =
        children(c, "Items").filter_map(|i| read_transported(items, i)).collect();
    // The item furthest along comes first, also for those saved while on their way in.
    read.sort_by(|a, b| {
        let order = b.position.total_cmp(&a.position);
        if positive { order } else { order.reverse() }
    });
    Inventory {
        items: read,
        pending: Vec::new(),
        positive,
    }
}

/// `BasinBlockEntity.write`
fn write_basin(items: &impl Items<ItemStack>, basin: &BasinState) -> Option<Compound> {
    let core = &basin.core;
    let untouched = basin.preferred.is_none() && basin.disabled.is_empty() && core.can_continue_processing();
    if basin.is_empty() && basin.filter.is_none() && untouched {
        return None;
    }
    let item = |i: &Item<ItemKind>| {
        let mut c = write_held(items, &HeldItem::from_kind(i.key.clone(), i.count));
        put_int(&mut c, "max", i.maximum as i32);
        c
    };
    let fluid = |f: &Fluid<String>| {
        let mut c = Compound::new();
        put_text(&mut c, "id", &f.key);
        put_int(&mut c, "amount", f.amount as i32);
        c
    };
    let mut c = Compound::new();
    put(&mut c, "InputItems", list(core.input.iter().flatten().map(item)));
    put(&mut c, "OutputItems", list(core.output.iter().flatten().map(item)));
    put(&mut c, "InputTanks", list(core.input_fluids.iter().flatten().map(fluid)));
    put(&mut c, "OutputTanks", list(core.output_fluids.iter().flatten().map(fluid)));
    put(&mut c, "Overflow", list(core.overflow.iter().map(item)));
    put(&mut c, "FluidOverflow", list(core.fluid_overflow.iter().map(fluid)));
    write_filter(items, &mut c, basin.filter.as_ref());
    if let Some(side) = basin.preferred {
        put_int(&mut c, "PreferredSpoutput", side as i32);
    }
    let disabled = basin.disabled.iter().map(|d| {
        let mut c = Compound::new();
        put_int(&mut c, "Side", *d as i32);
        c
    });
    put(&mut c, "DisabledSpoutput", list(disabled));
    Some(c)
}

fn read_basin(stacks: &impl Items<ItemStack>, c: &Compound) -> BasinState {
    let items = |key: &str| -> Vec<Item<ItemKind>> {
        let read = |i: &Compound| {
            let held = read_held(stacks, i)?;
            Some(Item { count: held.count, key: held.kind(), maximum: count(i, "max").unwrap_or(64) })
        };
        children(c, key).filter_map(read).collect()
    };
    let fluids = |key: &str| -> Vec<Fluid<String>> {
        let read = |f: &Compound| {
            Some(Fluid { key: text(f, "id")?, amount: count(f, "amount").filter(|n| *n > 0)? })
        };
        children(c, key).filter_map(read).collect()
    };
    fn fill<T, const N: usize>(from: Vec<T>) -> [Option<T>; N] {
        let mut from = from.into_iter();
        std::array::from_fn(|_| from.next())
    }
    let mut basin = BasinState::default();
    basin.core.input = fill(items("InputItems"));
    basin.core.output = fill(items("OutputItems"));
    basin.core.input_fluids = fill(fluids("InputTanks"));
    basin.core.output_fluids = fill(fluids("OutputTanks"));
    // Worlds saved before Basins had several tanks.
    if let Some((key, amount)) = read_fluid(c) {
        basin.core.input_fluids[0] = Some(Fluid { key, amount });
    }
    basin.core.overflow = items("Overflow");
    basin.core.fluid_overflow = fluids("FluidOverflow");
    basin.filter = read_filter(stacks, c);
    basin.preferred = side(c, "PreferredSpoutput");
    basin.disabled = children(c, "DisabledSpoutput").filter_map(|d| side(d, "Side")).collect();
    basin
}

/// `MillstoneBlockEntity.write`.
fn write_millstone(items: &impl Items<ItemStack>, mill: &MillstoneState) -> Option<Compound> {
    if mill.input.is_none() && mill.outputs.is_empty() {
        return None;
    }
    let mut c = Compound::new();
    put_int(&mut c, "Timer", mill.timer);
    put(&mut c, "InputInventory", list(mill.input.iter().map(|h| write_held(items, h))));
    put(&mut c, "OutputInventory", list(mill.outputs.iter().map(|h| write_held(items, h))));
    Some(c)
}

fn read_millstone(items: &impl Items<ItemStack>, c: &Compound) -> MillstoneState {
    MillstoneState {
        input: children(c, "InputInventory").find_map(|i| read_held(items, i)),
        outputs: children(c, "OutputInventory").filter_map(|i| read_held(items, i)).collect(),
        timer: int(c, "Timer").unwrap_or(0),
    }
}

/// `MechanicalCrafterBlockEntity.write`.
fn write_crafter<T>(items: &impl Items<T>, crafter: &Crafter<T>) -> Compound {
    let mut c = Compound::new();
    if let Some(item) = crafter.slot.as_ref().and_then(|s| items.write(s)) {
        put(&mut c, "Inventory", Tag::Compound(item));
    }
    let mut input = Compound::new();
    put_bool(&mut input, "Controller", crafter.input.controller);
    put(&mut input, "Data", Tag::IntArray(crafter.input.data.concat()));
    put(&mut c, "ConnectedInput", Tag::Compound(input));
    let cells = crafter.grid.grid.iter().map(|(&(x, y), item)| {
        let mut cell = Compound::new();
        put_int(&mut cell, "x", x);
        put_int(&mut cell, "y", y);
        if let Some(item) = item.as_ref().and_then(|i| items.write(i)) {
            put(&mut cell, "item", Tag::Compound(item));
        }
        cell
    });
    put(&mut c, "GroupedItems", list(cells));
    put_text(&mut c, "Phase", crafter.cycle.phase.name());
    put_int(&mut c, "CountDown", crafter.cycle.countdown);
    put_bool(&mut c, "Cover", crafter.covered);
    c
}

fn read_crafter<T>(items: &impl Items<T>, c: &Compound, crafter: &mut Crafter<T>) {
    crafter.slot = child(c, "Inventory").and_then(|i| items.read(i));
    if let Some(input) = child(c, "ConnectedInput")
        && let Some(Tag::IntArray(data)) = get(input, "Data")
        && data.len() >= 3
    {
        crafter.input = ConnectedInput {
            controller: flag(input, "Controller"),
            data: data.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect(),
        };
    }
    crafter.grid.grid = children(c, "GroupedItems")
        .filter_map(|cell| {
            let at = (int(cell, "x")?, int(cell, "y")?);
            Some((at, child(cell, "item").and_then(|i| items.read(i))))
        })
        .collect();
    crafter.cycle.phase = text(c, "Phase").and_then(|p| crate::engine::crafter::Phase::from_name(&p)).unwrap_or_default();
    crafter.cycle.countdown = int(c, "CountDown").unwrap_or(0);
    crafter.covered = flag(c, "Cover");
}

/// `ArmBlockEntity.write`. The points are saved relative to the arm at `pos`.
fn write_arm<T: Items<ItemStack>>(items: &T, pos: Pos, arm: &Arm) -> Compound {
    let mut c = Compound::new();
    let points = arm.inputs.iter().chain(&arm.outputs).map(|p| {
        let mut point = Compound::new();
        put_text(&mut point, "Type", p.kind.id());
        put(&mut point, "Pos", Tag::IntArray((0..3).map(|i| p.pos[i] - pos[i]).collect()));
        put_text(&mut point, "Mode", if p.take { "TAKE" } else { "DEPOSIT" });
        point
    });
    put(&mut c, "InteractionPoints", list(points));
    put_text(&mut c, "Phase", arm.phase.name());
    put_bool(&mut c, "Powered", arm.powered);
    put_bool(&mut c, "Goggles", arm.goggles);
    if let Some(held) = arm.held.as_ref().and_then(to_item).and_then(|s| items.write(&s)) {
        put(&mut c, "HeldItem", Tag::Compound(held));
    }
    put_int(&mut c, "TargetPointIndex", arm.index.map_or(-1, |i| i as i32));
    put_float(&mut c, "MovementProgress", arm.progress);
    put_int(&mut c, "ScrollValue", arm.mode as i32);
    c
}

fn read_arm(host: &dyn Host, pos: Pos, c: &Compound, arm: &mut Arm) {
    let points: Vec<_> = children(c, "InteractionPoints")
        .filter_map(|p| {
            let Some(Tag::IntArray(at)) = get(p, "Pos") else { return None };
            Some(Point {
                pos: [pos[0] + at.first()?, pos[1] + at.get(1)?, pos[2] + at.get(2)?],
                kind: PointKind::from_id(&text(p, "Type")?)?,
                take: text(p, "Mode")? == "TAKE",
            })
        })
        .collect();
    arm.set_points(&points);
    arm.phase = text(c, "Phase").and_then(|p| ArmPhase::from_name(&p)).unwrap_or_default();
    arm.powered = flag(c, "Powered");
    arm.goggles = flag(c, "Goggles");
    arm.held = child(c, "HeldItem").and_then(|i| host.read(i)).and_then(|s: ItemStack| to_stack(host, &s));
    arm.index = int(c, "TargetPointIndex").and_then(|i| usize::try_from(i).ok());
    arm.progress = float(c, "MovementProgress").unwrap_or(0.0);
    arm.mode = SelectionMode::from_index(int(c, "ScrollValue").unwrap_or(0));
}

/// The slots `key` has items in, as `ContainerHelper` saves them.
pub fn item_slots(c: &Compound, key: &str) -> Vec<i32> {
    children(c, key)
        .filter_map(|i| match get(i, "Slot")? {
            Tag::Byte(v) => Some(i32::from(*v)),
            _ => None,
        })
        .collect()
}

/// `CampfireBlockEntity.placeFood`, as data to merge into the block entity.
pub fn with_campfire_item(
    host: &dyn Host,
    data: &Compound,
    slot: i32,
    item: &ItemStack,
    time: i32,
) -> Option<Compound> {
    let mut placed = host.write(item)?;
    put(&mut placed, "Slot", Tag::Byte(slot as i8));
    let times = |key: &str, value: i32| {
        let mut all = match get(data, key) {
            Some(Tag::IntArray(v)) => v.to_vec(),
            _ => Vec::new(),
        };
        all.resize(4, 0);
        all[slot as usize] = value;
        Tag::IntArray(all)
    };
    let mut c = Compound::new();
    put(&mut c, "Items", list(children(data, "Items").cloned().chain([placed])));
    put(&mut c, "CookingTimes", times("CookingTimes", 0));
    put(&mut c, "CookingTotalTimes", times("CookingTotalTimes", time));
    Some(c)
}

/// `DeployerBlockEntity.write`.
fn write_deployer<T: Items<ItemStack>>(items: &T, deployer: &DeployerState) -> Compound {
    let mut c = Compound::new();
    let machine = &deployer.machine;
    put_text(&mut c, "Mode", machine.mode.saved_name());
    put_text(&mut c, "State", machine.phase.saved_name());
    put_int(&mut c, "Timer", machine.timer);
    put_float(&mut c, "Reach", machine.reach);
    put_bool(&mut c, "Fistbump", machine.fist_bump);
    if let Some(held) = deployer.hand().and_then(|s| items.write(s)) {
        put(&mut c, "HeldItem", Tag::Compound(held));
    }
    put(&mut c, "Inventory", list(deployer.inventory().filter_map(|s| items.write(s))));
    put(&mut c, "Overflow", list(deployer.overflow.iter().filter_map(|s| items.write(s))));
    if let Some(filter) = deployer.filter.as_ref().and_then(|s| items.write(s)) {
        put(&mut c, "Filter", Tag::Compound(filter));
    }
    c
}

/// Works on a Deployer as it is saved.
pub(crate) fn edit_deployer<R>(host: &dyn Host, machine: &mut Compound, f: impl FnOnce(&mut DeployerState) -> R) -> R {
    let mut deployer = child(machine, "Deployer").map(|c| read_deployer(&host, c)).unwrap_or_default();
    let result = f(&mut deployer);
    put(machine, "Deployer", Tag::Compound(write_deployer(&host, &deployer)));
    result
}

/// `DepotMountedStorage.extractItem`: one item off a depot as it is saved.
pub(crate) fn take_from_depot(host: &dyn Host, machine: &mut Compound, wanted: impl Fn(&ItemStack) -> bool) -> Option<ItemStack> {
    let held = child(machine, "Depot").and_then(|c| read_held(&host, c))?;
    let mut stack = held.stack(host)?;
    if !wanted(&stack) || stack.set_count(1).is_err() {
        return None;
    }
    if held.count > 1 {
        if let Some(Tag::Compound(depot)) = get_mut(machine, "Depot") {
            put_int(depot, "count", held.count as i32 - 1);
        }
    } else {
        take(machine, "Depot");
    }
    Some(stack)
}

fn read_deployer<T: Items<ItemStack>>(items: &T, c: &Compound) -> DeployerState {
    let mut deployer = DeployerState::default();
    // Saves from before the Deployer worked have a number for `State`.
    deployer.machine = Stationary {
        mode: Mode::from_saved(&text(c, "Mode").unwrap_or_default()),
        phase: Phase::from_saved(&text(c, "State").unwrap_or_default()),
        timer: int(c, "Timer").unwrap_or(0),
        reach: float(c, "Reach").unwrap_or(0.0),
        fist_bump: flag(c, "Fistbump"),
    };
    deployer.set_hand(child(c, "HeldItem").and_then(|s| items.read(s)));
    for stack in children(c, "Inventory").filter_map(|s| items.read(s)) {
        deployer.keep(stack);
    }
    deployer.overflow = children(c, "Overflow").filter_map(|s| items.read(s)).collect();
    deployer.filter = child(c, "Filter").and_then(|s| items.read(s));
    deployer
}

/// `BlazeBurnerBlockEntity.write`.
fn write_burner(burner: &Burner) -> Compound {
    let mut c = Compound::new();
    let level = match burner.fuel {
        Fuel::None => 0,
        Fuel::Normal => 1,
        Fuel::Special => 2,
    };
    put_int(&mut c, "fuelLevel", level);
    put_int(&mut c, "burnTimeRemaining", burner.remaining);
    if burner.creative {
        put_bool(&mut c, "isCreative", true);
    }
    c
}

/// The heat stays what the block shows.
fn read_burner(c: &Compound, burner: &mut Burner) {
    burner.fuel = match int(c, "fuelLevel") {
        Some(1) => Fuel::Normal,
        Some(2) => Fuel::Special,
        _ => Fuel::None,
    };
    burner.remaining = int(c, "burnTimeRemaining").unwrap_or(0).max(0);
    burner.creative = flag(c, "isCreative");
}

/// `MechanicalBearingBlockEntity.write`, with the blocks that `ControlledContraptionEntity` saves.
fn write_windmill(bearing: &Bearing, body: Option<&Body>, minute: Option<&Body>) -> Option<Compound> {
    let setting = bearing.setting();
    let speed = bearing.seen_speed();
    let queued = bearing.mech.is_none() && bearing.clock.is_none() && bearing.mill.will_assemble();
    if !queued && !bearing.running() && setting == 0 && bearing.error.is_none() && speed == (0.0, 0.0) {
        return None;
    }
    let mut c = Compound::new();
    put_int(&mut c, "ScrollValue", setting);
    if speed != (0.0, 0.0) {
        put_float(&mut c, "Speed", speed.0);
        put_float(&mut c, "EffectiveSpeed", speed.1);
    }
    if let Some(error) = &bearing.error {
        put_text(&mut c, "LastException", error);
    }
    if queued {
        put_bool(&mut c, "AssembleNextTick", true);
    }
    if bearing.running() {
        put_bool(&mut c, "Running", true);
        put_float(&mut c, "Angle", bearing.angle(1.0));
        if let Some(left) = bearing.sequence_left() {
            put_float(&mut c, "SequencedAngleLimit", left as f32);
        }
        put_int(&mut c, "Sails", bearing.sails as i32);
        if let Some(body) = body {
            write_body(&mut c, body);
        }
        if let (Some(offset), Some(body)) = (bearing.clock.as_ref().and_then(|c| c.minute), minute) {
            let mut hand = Compound::new();
            put_int(&mut hand, "Offset", offset);
            put_float(&mut hand, "Angle", bearing.minute_angle());
            write_body(&mut hand, body);
            put(&mut c, "MinuteHand", Tag::Compound(hand));
        }
    }
    Some(c)
}

/// The blocks of a moving structure and the glue between them, as in `Contraption.writeNBT`.
fn write_body(c: &mut Compound, body: &Body) {
    if !body.glue.is_empty() {
        put(c, "Superglue", Tag::IntArray(body.glue.iter().flat_map(|v| v.corners().concat()).collect()));
    }
    let blocks = body.blocks.iter().map(|held| {
        let mut b = Compound::new();
        put(&mut b, "Pos", Tag::IntArray(held.at.to_vec()));
        put_text(&mut b, "State", &held.state);
        for (key, data) in [("Data", &held.data), ("Machine", &held.machine)] {
            if let Some(data) = data {
                put(&mut b, key, Tag::Compound(data.clone()));
            }
        }
        b
    });
    put(c, "Blocks", list(blocks));
    if let Some(actors) = body.tools.write() {
        put(c, "Actors", actors);
    }
}

/// What its tools were doing.
fn with_tools(mut body: Body, c: &Compound) -> Body {
    body.tools.restore(children(c, "Actors"));
    body
}

fn read_body(c: &Compound) -> (Vec<Held>, Vec<Volume>) {
    let blocks = children(c, "Blocks").filter_map(|b| {
        let Some(Tag::IntArray(at)) = get(b, "Pos") else { return None };
        Some(Held {
            at: Pos::try_from(at.as_slice()).ok()?,
            state: text(b, "State")?,
            data: child(b, "Data").cloned(),
            machine: child(b, "Machine").cloned(),
        })
    });
    (blocks.collect(), read_glue(c, "Superglue"))
}

/// The bearing's own state; `None` for a structure when it holds nothing.
fn read_windmill(c: &Compound, pos: Pos, bearing: &mut Bearing) -> Option<Body> {
    bearing.set_setting(int(c, "ScrollValue").unwrap_or(0));
    let speed = |key| float(c, key).unwrap_or(0.0);
    bearing.saw_speed(speed("Speed"), speed("EffectiveSpeed"));
    bearing.error = text(c, "LastException");
    if !flag(c, "Running") {
        if bearing.mech.is_none() && flag(c, "AssembleNextTick") {
            bearing.mill = Windmill::restored(false, 0.0, 0.0, true);
        }
        return None;
    }
    if bearing.clock.is_some() {
        let minute = child(c, "MinuteHand");
        let angle = minute.and_then(|m| float(m, "Angle")).unwrap_or(0.0);
        bearing.restore_clock(float(c, "Angle").unwrap_or(0.0), angle, minute.and_then(|m| int(m, "Offset")));
        let (blocks, glue) = read_body(c);
        return Some(with_tools(Body::loaded(blocks, glue, bearing.place(pos)), c));
    }
    bearing.sails = count(c, "Sails").unwrap_or(0) as usize;
    bearing.restore(true, float(c, "Angle").unwrap_or(0.0));
    bearing.resume_sequence(float(c, "SequencedAngleLimit").map(f64::from));
    let (blocks, glue) = read_body(c);
    Some(with_tools(Body::loaded(blocks, glue, bearing.place(pos)), c))
}

const KINDS: [(&str, Kind); 5] = [
    ("TURN_ANGLE", Kind::TurnAngle),
    ("TURN_DISTANCE", Kind::TurnDistance),
    ("DELAY", Kind::Delay),
    ("AWAIT", Kind::Await),
    ("END", Kind::End),
];
const MODIFIERS: [(&str, Modifier); 4] = [
    ("FORWARD_FAST", Modifier::ForwardFast),
    ("FORWARD", Modifier::Forward),
    ("BACK", Modifier::Back),
    ("BACK_FAST", Modifier::BackFast),
];

fn name_of<T: PartialEq>(names: &[(&'static str, T)], value: T) -> &'static str {
    names.iter().find(|(_, v)| *v == value).map_or("", |(name, _)| name)
}

fn named<T: Copy>(names: &[(&str, T)], name: Option<String>) -> Option<T> {
    names.iter().find(|(n, _)| Some(*n) == name.as_deref()).map(|(_, v)| *v)
}

/// `SequencedGearshiftBlockEntity.write`
fn write_sequencer(s: &Sequencer) -> Compound {
    let mut c = Compound::new();
    put_int(&mut c, "InstructionIndex", s.current.map_or(-1, |i| i as i32));
    put_int(&mut c, "InstructionDuration", s.duration);
    put_float(&mut c, "InstructionProgress", s.progress);
    put_int(&mut c, "Timer", s.timer);
    put_bool(&mut c, "PrevPowered", s.powered_before);
    put_float(&mut c, "Speed", s.seen.0);
    put_float(&mut c, "EffectiveSpeed", s.seen.1);
    if let Some((kind, relative)) = s.context.map(Context::parts) {
        let mut sequence = Compound::new();
        put_text(&mut sequence, "Mode", name_of(&KINDS, kind));
        put(&mut sequence, "Value", Tag::Double(relative.to_bits()));
        put(&mut c, "Sequence", Tag::Compound(sequence));
    }
    let instructions = s.instructions.iter().map(|i| {
        let mut c = Compound::new();
        put_text(&mut c, "Type", name_of(&KINDS, i.kind));
        put_text(&mut c, "Modifier", name_of(&MODIFIERS, i.modifier));
        put_int(&mut c, "Value", i.value);
        c
    });
    put(&mut c, "Instructions", list(instructions));
    c
}

fn read_sequencer(c: &Compound) -> Sequencer {
    let mut s = Sequencer::default();
    let instructions: Vec<Instruction> = children(c, "Instructions")
        .filter_map(|i| {
            let kind = named(&KINDS, text(i, "Type"))?;
            let modifier = named(&MODIFIERS, text(i, "Modifier"))?;
            Some(Instruction::new(kind, modifier, int(i, "Value").unwrap_or(1)))
        })
        .collect();
    if !instructions.is_empty() {
        s.instructions = instructions;
    }
    s.current = count(c, "InstructionIndex").map(|i| i as usize).filter(|i| *i < s.instructions.len());
    s.duration = int(c, "InstructionDuration").unwrap_or(-1);
    s.progress = float(c, "InstructionProgress").unwrap_or(0.0);
    s.timer = int(c, "Timer").unwrap_or(0);
    s.powered_before = flag(c, "PrevPowered");
    s.seen = (float(c, "Speed").unwrap_or(0.0), float(c, "EffectiveSpeed").unwrap_or(0.0));
    s.context = child(c, "Sequence").and_then(|x| {
        let Some(Tag::Double(relative)) = get(x, "Value") else { return None };
        Some(Context::from_parts(named(&KINDS, text(x, "Mode"))?, f64::from_bits(*relative)))
    });
    s
}

/// Boxes of glue as their two corner blocks.
fn read_glue(c: &Compound, key: &str) -> Vec<Volume> {
    let Some(Tag::IntArray(corners)) = get(c, key) else { return Vec::new() };
    let span = |v: &[i32]| Volume::span([v[0], v[1], v[2]], [v[3], v[4], v[5]]);
    corners.chunks_exact(6).map(span).collect()
}

/// The colour of a saved stack's `minecraft:dyed_color`.
pub fn dyed_color(stack: &Compound) -> Option<i32> {
    let components = child(stack, "components")?;
    int(components, "minecraft:dyed_color")
        .or_else(|| int(child(components, "minecraft:dyed_color")?, "rgb"))
}

/// `RedstoneLinkBlockEntity.write` and `LinkBehaviour.write`
/// `ThresholdSwitchBlockEntity.write` and `SmartObserverBlockEntity.write`
fn write_watcher(items: &impl Items<ItemStack>, watcher: &crate::observers::Watcher) -> Compound {
    use crate::observers::Kind;
    let mut c = Compound::new();
    match &watcher.kind {
        Kind::Hatch => {}
        Kind::Smart(ticks) => put_int(&mut c, "TurnOff", i32::from(*ticks)),
        Kind::Threshold(t) => {
            put_int(&mut c, "OnAboveAmount", t.on);
            put_int(&mut c, "OffBelowAmount", t.off);
            put_int(&mut c, "CurrentAmount", t.level);
            put_int(&mut c, "CurrentMinAmount", t.min);
            put_int(&mut c, "CurrentMaxAmount", t.max);
            put_bool(&mut c, "InStacks", t.stacks);
            put_bool(&mut c, "Powered", t.state);
            put_bool(&mut c, "Inverted", t.inverted);
            put_bool(&mut c, "PoweredAfterDelay", t.powered);
        }
    }
    if let Some(ticks) = watcher.scheduled {
        put_int(&mut c, "Scheduled", i32::from(ticks));
    }
    if let Some(filter) = watcher.filter.as_ref().and_then(|f| items.write(f)) {
        put(&mut c, "Filter", Tag::Compound(filter));
    }
    c
}

fn read_watcher(items: &impl Items<ItemStack>, c: &Compound, watcher: &mut crate::observers::Watcher) {
    use crate::observers::Kind;
    match &mut watcher.kind {
        Kind::Hatch => {}
        Kind::Smart(ticks) => *ticks = int(c, "TurnOff").unwrap_or(0) as u8,
        Kind::Threshold(t) => {
            t.on = int(c, "OnAboveAmount").unwrap_or(t.on);
            t.off = int(c, "OffBelowAmount").unwrap_or(t.off);
            t.level = int(c, "CurrentAmount").unwrap_or(t.level);
            t.min = int(c, "CurrentMinAmount").unwrap_or(t.min);
            t.max = int(c, "CurrentMaxAmount").unwrap_or(t.max);
            t.stacks = flag(c, "InStacks");
            t.state = flag(c, "Powered");
            t.inverted = flag(c, "Inverted");
            t.powered = flag(c, "PoweredAfterDelay");
        }
    }
    watcher.scheduled = int(c, "Scheduled").filter(|t| *t > 0).map(|t| t as u8);
    watcher.filter = child(c, "Filter").and_then(|f| items.read(f));
}

fn write_link(items: &impl Items<ItemStack>, link: &Link) -> Compound {
    let mut c = Compound::new();
    put_int(&mut c, "Receive", link.received);
    put_bool(&mut c, "ReceivedChanged", link.changed);
    put_int(&mut c, "Transmit", link.transmitted);
    for (key, item) in ["FrequencyFirst", "FrequencyLast"].into_iter().zip(&link.items) {
        if let Some(item) = item.as_ref().and_then(|i| items.write(i)) {
            put(&mut c, key, Tag::Compound(item));
        }
    }
    c
}

fn read_link(host: &dyn Host, c: &Compound, link: &mut Link) {
    link.received = int(c, "Receive").unwrap_or(0);
    link.changed = flag(c, "ReceivedChanged");
    link.transmitted = int(c, "Transmit").unwrap_or(0);
    let item = |key| child(c, key).and_then(|i| host.read(i));
    link.restore(host, [item("FrequencyFirst"), item("FrequencyLast")]);
}

/// `LinearActuatorBlockEntity.write` and `PulleyBlockEntity.write`, with what the contraption saves.
fn write_actuator(actuator: &Actuator, body: Option<&Body>) -> Option<Compound> {
    let mut c = Compound::new();
    if actuator.setting() != 0 {
        put_int(&mut c, "ScrollValue", actuator.setting());
    }
    let speed = actuator.seen_speed();
    if speed != (0.0, 0.0) {
        put_float(&mut c, "Speed", speed.0);
        put_float(&mut c, "EffectiveSpeed", speed.1);
    }
    if let Some(error) = &actuator.error {
        put_text(&mut c, "LastException", error);
    }
    if actuator.is_queued() {
        put_bool(&mut c, "AssembleNextTick", true);
    }
    if actuator.rest() != 0.0 {
        put_float(&mut c, "Offset", actuator.rest());
    }
    if let Some(run) = actuator.run() {
        put_bool(&mut c, "Running", true);
        put_int(&mut c, "InitialOffset", run.initial as i32);
        put_int(&mut c, "ExtensionLength", run.limit as i32);
        put_float(&mut c, "Offset", run.offset);
        put_bool(&mut c, "Waiting", run.waiting);
        put_bool(&mut c, "NeedsContraption", run.payload);
        if let Some(left) = run.sequence_left {
            put(&mut c, "SequencedOffsetLimit", Tag::Double(left.to_bits()));
        }
        if let Some(body) = body {
            write_body(&mut c, body);
        }
    }
    if let Some(parent) = actuator.parent {
        put(&mut c, "MirrorParent", Tag::IntArray(parent.to_vec()));
    }
    if !actuator.children.is_empty() {
        put(&mut c, "MirrorChildren", Tag::IntArray(actuator.children.concat()));
    }
    (!c.is_empty()).then_some(c)
}

fn read_actuator(c: &Compound, pos: Pos, actuator: &mut Actuator) -> Option<Body> {
    actuator.set_mode(int(c, "ScrollValue").unwrap_or(0));
    let speed = |key| float(c, key).unwrap_or(0.0);
    actuator.saw_speed(speed("Speed"), speed("EffectiveSpeed"));
    actuator.error = text(c, "LastException");
    if flag(c, "AssembleNextTick") {
        actuator.queue();
    }
    let offset = float(c, "Offset").unwrap_or(0.0).max(0.0);
    actuator.set_rest(offset);
    let positions = |key| match get(c, key) {
        Some(Tag::IntArray(all)) => all.chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect::<Vec<Pos>>(),
        _ => Vec::new(),
    };
    actuator.parent = positions("MirrorParent").first().copied();
    actuator.children = positions("MirrorChildren");
    if !flag(c, "Running") {
        return None;
    }
    let count = |key| int(c, key).unwrap_or(0).max(0) as u32;
    let left = match get(c, "SequencedOffsetLimit") {
        Some(Tag::Double(bits)) => Some(f64::from_bits(*bits)),
        _ => None,
    };
    let payload = flag(c, "NeedsContraption");
    actuator.resume(Run {
        initial: count("InitialOffset"),
        limit: count("ExtensionLength"),
        offset,
        waiting: flag(c, "Waiting"),
        sequence_left: left,
        payload,
    });
    let (blocks, glue) = read_body(c);
    payload.then(|| with_tools(Body::loaded(blocks, glue, actuator.kind.place(pos, offset)), c).on(actuator.base(pos)))
}

/// What the carriages on a Gantry Shaft carry. They stay behind when the shaft itself is moved.
pub const GANTRIES: &str = "Gantries";

fn write_gantry(gantry: &Gantry, body: &Body) -> Compound {
    let mut c = Compound::new();
    put_text(&mut c, "Facing", gantry.facing.name());
    let at = gantry.motion.anchor().map(|v| Tag::Double(v.to_bits()));
    put(&mut c, "Pos", Tag::List(at.to_vec()));
    put_float(&mut c, "AxisMotion", gantry.motion.axis_motion());
    if let Some(left) = gantry.motion.sequence_left() {
        put(&mut c, "SequencedOffsetLimit", Tag::Double(left.to_bits()));
    }
    write_body(&mut c, body);
    c
}

fn read_gantry(c: &Compound, on: Pos) -> Option<(Gantry, Body)> {
    let double = |tag: &Tag| match tag {
        Tag::Double(bits) => Some(f64::from_bits(*bits)),
        _ => None,
    };
    let facing = crate::dir_from_str(&text(c, "Facing")?);
    let Some(Tag::List(at)) = get(c, "Pos") else { return None };
    let at: Vec<f64> = at.iter().filter_map(double).collect();
    let at = <[f64; 3]>::try_from(at).ok()?;
    let left = get(c, "SequencedOffsetLimit").and_then(double);
    let motion = GantryMotion::resume(facing, at, float(c, "AxisMotion").unwrap_or(0.0), left)?;
    let (blocks, glue) = read_body(c);
    let place = Place { at, axis: crate::kinetics::Axis::Y, angle: 0.0 };
    Some((Gantry::new(facing, motion, on), with_tools(Body::loaded(blocks, glue, place), c)))
}

/// A piston saved by the first version of this mod.
fn read_old_piston(c: &Compound, pos: Pos, actuator: &mut Actuator) -> Option<Body> {
    let Drives::Piston { facing, sticky } = actuator.kind else { return None };
    let limit = int(c, "ExtensionLength")?.max(0) as u32;
    let offset = float(c, "Offset")?.clamp(0.0, limit as f32);
    let ahead = children(c, "Blocks").filter_map(|b| Some((int(b, "Distance")?, text(b, "State")?)));
    let blocks = actuators::from_old_save(facing, sticky, limit, ahead.collect());
    actuator.resume(Run { initial: 0, limit, offset, waiting: false, sequence_left: None, payload: true });
    Some(Body::loaded(blocks, Vec::new(), actuator.kind.place(pos, offset)).on(actuator.base(pos)))
}

/// `BrassTunnelBlockEntity.write`. How tunnels connect is worked out again from the blocks.
fn write_tunnel<T>(items: &impl Items<T>, tunnel: &tunnels::Tunnel<T>) -> Option<Compound> {
    if !tunnel.state.brass {
        return None;
    }
    let mut c = Compound::new();
    put_int(&mut c, "ScrollValue", tunnel.mode as i32);
    put_bool(&mut c, "SyncedOutput", tunnel.synced);
    put_int(&mut c, "DistributionProgress", tunnel.progress);
    put_int(&mut c, "PreviousIndex", tunnel.previous_output as i32);
    if let Some(stack) = tunnel.stack.as_ref().and_then(|s| write_stack(items, s)) {
        put(&mut c, "StackToDistribute", Tag::Compound(stack));
    }
    if let Some(from) = tunnel.entered_from {
        put_int(&mut c, "StackEnteredFrom", from as i32);
    }
    let filters = tunnel.filters.iter().filter_map(|(dir, filter)| {
        let mut f = Compound::new();
        put_int(&mut f, "Side", *dir as i32);
        put(&mut f, "Filter", Tag::Compound(items.write(filter)?));
        Some(f)
    });
    put(&mut c, "Filters", list(filters));
    Some(c)
}

fn read_tunnel<T>(items: &impl Items<T>, c: &Compound, tunnel: &mut tunnels::Tunnel<T>) {
    tunnel.mode = tunnels::Mode::from_index(int(c, "ScrollValue").unwrap_or(0));
    tunnel.synced = flag(c, "SyncedOutput");
    tunnel.previous_output = count(c, "PreviousIndex").unwrap_or(0) as usize;
    tunnel.stack = child(c, "StackToDistribute").and_then(|s| read_stack(items, s));
    tunnel.entered_from = side(c, "StackEnteredFrom");
    // The targets are not saved: a stack being handed out looks for them again.
    tunnel.progress = int(c, "DistributionProgress").unwrap_or(0).min(0);
    if tunnel.stack.is_some() {
        tunnel.progress = -1;
    }
    tunnel.filters = children(c, "Filters")
        .filter_map(|f| Some((side(f, "Side")?, items.read(child(f, "Filter")?)?)))
        .collect();
}

/// `SawBlockEntity.write` with its `ProcessingInventory`.
fn write_saw(items: &impl Items<ItemStack>, saw: &SawState) -> Option<Compound> {
    if saw.is_empty() && saw.filter.is_none() && saw.cycle == CuttingCycle::default() {
        return None;
    }
    let mut c = Compound::new();
    if let Some(input) = &saw.input {
        put(&mut c, "Input", Tag::Compound(write_held(items, input)));
    }
    put(&mut c, "Outputs", list(saw.outputs.iter().map(|h| write_held(items, h))));
    put_float(&mut c, "ProcessingTime", saw.cycle.remaining);
    put_float(&mut c, "RecipeTime", saw.cycle.duration);
    put_bool(&mut c, "AppliedRecipe", saw.cycle.applied);
    put_int(&mut c, "RecipeIndex", saw.cycle.recipe_index as i32);
    write_filter(items, &mut c, saw.filter.as_ref());
    Some(c)
}

fn read_saw(items: &impl Items<ItemStack>, c: &Compound) -> SawState {
    let mut saw = SawState {
        input: child(c, "Input").and_then(|i| read_held(items, i)),
        outputs: children(c, "Outputs").filter_map(|i| read_held(items, i)).collect(),
        filter: read_filter(items, c),
        ..SawState::default()
    };
    saw.cycle.remaining = float(c, "ProcessingTime").unwrap_or(-1.0);
    saw.cycle.duration = float(c, "RecipeTime").unwrap_or(0.0);
    saw.cycle.applied = flag(c, "AppliedRecipe") && !saw.is_empty();
    saw.cycle.recipe_index = count(c, "RecipeIndex").unwrap_or(0) as usize;
    saw
}

/// `CrushingWheelControllerBlockEntity.write`. A mob in it is found again.
fn write_crusher(items: &impl Items<ItemStack>, crusher: &Crusher) -> Option<Compound> {
    if crusher.is_empty() {
        return None;
    }
    let mut c = Compound::new();
    if let Some(input) = &crusher.input {
        put(&mut c, "Input", Tag::Compound(write_held(items, input)));
    }
    put(&mut c, "Outputs", list(crusher.outputs.iter().map(|h| write_held(items, h))));
    put_float(&mut c, "ProcessingTime", crusher.cycle.remaining);
    put_bool(&mut c, "AppliedRecipe", crusher.cycle.applied);
    Some(c)
}

fn read_crusher(items: &impl Items<ItemStack>, c: &Compound) -> Crusher {
    let mut crusher = Crusher {
        input: child(c, "Input").and_then(|i| read_held(items, i)),
        outputs: children(c, "Outputs").filter_map(|i| read_held(items, i)).collect(),
        ..Crusher::default()
    };
    crusher.cycle.remaining = float(c, "ProcessingTime").unwrap_or(0.0);
    crusher.cycle.applied = flag(c, "AppliedRecipe") && !crusher.is_empty();
    crusher
}

/// `ChuteBlockEntity.write`, and the filter of a Smart Chute.
fn write_chute<T: Clone + PartialEq + SameItem>(items: &impl Items<T>, chute: &Chute<T>) -> Compound {
    let mut c = Compound::new();
    if let Some(item) = chute.item.as_ref().and_then(|s| write_stack(items, s)) {
        put(&mut c, "Item", Tag::Compound(item));
        put_float(&mut c, "ItemPosition", chute.position());
    }
    put_float(&mut c, "Pull", chute.pull);
    put_float(&mut c, "Push", chute.push);
    put_float(&mut c, "BottomAirFlowDistance", chute.bottom_pull);
    if chute.state.smart {
        if let Some(filter) = chute.filter.item.as_ref().and_then(|f| items.write(f)) {
            put(&mut c, "Filter", Tag::Compound(filter));
        }
        put_int(&mut c, "FilterAmount", chute.filter.count as i32);
        put_bool(&mut c, "UpTo", chute.filter.up_to);
    }
    c
}

fn read_chute<T: Clone + PartialEq + SameItem>(items: &impl Items<T>, c: &Compound, chute: &mut Chute<T>) {
    if let Some(item) = child(c, "Item").and_then(|s| read_stack(items, s)) {
        chute.put(item, float(c, "ItemPosition").unwrap_or(0.0));
    }
    chute.pull = float(c, "Pull").unwrap_or(0.0);
    chute.push = float(c, "Push").unwrap_or(0.0);
    chute.bottom_pull = float(c, "BottomAirFlowDistance").unwrap_or(0.0);
    if chute.state.smart {
        chute.filter.item = child(c, "Filter").and_then(|f| items.read(f));
        chute.filter.count = count(c, "FilterAmount").unwrap_or(chute.filter.count);
        chute.filter.up_to = flag(c, "UpTo");
    }
}

// ---------------------------------------------------------------------------------------------
// The whole world
// ---------------------------------------------------------------------------------------------

/// What the machines at `cells` hold, vaults included.
pub fn machines_at(host: &dyn Host, st: &CreateState, cells: HashSet<Pos>) -> HashMap<Pos, Compound> {
    let mut out: HashMap<Pos, Compound> =
        machines(host, st).0.into_iter().filter(|(pos, _)| cells.contains(pos)).collect();
    for pos in cells {
        if let Some(part) = st.storage.vaults.get(pos) {
            put(out.entry(pos).or_default(), "Vault", Tag::Compound(write_vault(&host, pos, part)));
        }
    }
    out
}

/// The block that holds the contents of a tank or vault, unless this is it.
pub fn controller_of(part: &Compound) -> Option<Pos> {
    let Some(Tag::IntArray(at)) = get(part, "Controller") else { return None };
    Pos::try_from(at.as_slice()).ok()
}

/// Gives a part of a tank or vault its controller, or makes it a block on its own.
pub fn set_controller(part: &mut Compound, controller: Option<Pos>, alone: bool) {
    take(part, "Controller");
    if let Some(at) = controller {
        put(part, "Controller", Tag::IntArray(at.to_vec()));
    }
    if alone {
        for key in ["Size", "Height", "Length"] {
            take(part, key);
        }
        put_bool(part, "Uninitialized", true);
    }
}

pub fn move_controllers(machine: &mut Compound, to: impl Fn(Pos) -> Pos) {
    for key in ["FluidTank", "Vault"] {
        if let Some(Tag::Compound(part)) = get_mut(machine, key)
            && let Some(at) = controller_of(part)
        {
            put(part, "Controller", Tag::IntArray(to(at).to_vec()));
        }
    }
}

/// `StructureTransform.apply` for block entities: what points somewhere turns with the structure.
pub fn turned_machine(mut machine: Compound, turn: QuarterTurn) -> Compound {
    let turned = |at: &[i32]| -> Vec<i32> {
        let cells = at.chunks_exact(3).map(|p| turn.place([0; 3], [p[0], p[1], p[2]]).unwrap_or_default());
        cells.flatten().collect()
    };
    if let Some(Tag::Compound(arm)) = get_mut(&mut machine, "Arm")
        && let Some(Tag::List(points)) = get_mut(arm, "InteractionPoints")
    {
        for point in points {
            if let Tag::Compound(point) = point
                && let Some(Tag::IntArray(at)) = get_mut(point, "Pos")
            {
                *at = turned(at);
            }
        }
    }
    if let Some(Tag::Compound(crafter)) = get_mut(&mut machine, "Crafter")
        && let Some(Tag::Compound(input)) = get_mut(crafter, "ConnectedInput")
        && let Some(Tag::IntArray(data)) = get_mut(input, "Data")
    {
        *data = turned(data);
    }
    machine
}

/// `BracketedBlockEntityBehaviour.transformBracket`, on the block `on`.
pub fn turn_bracket(machine: &mut Compound, turn: QuarterTurn, on: &str) {
    if let Some(Tag::Compound(bracket)) = get_mut(machine, "Bracket")
        && let Some(state) = text(bracket, "State")
    {
        put_text(bracket, "State", &crate::turning::turned_create(&state, turn));
        put_text(bracket, "On", &crate::brackets::look_of(on));
    }
}

/// Everything worth saving, by chunk.
fn collect(host: &dyn Host, st: &CreateState) -> BTreeMap<Chunk, Compound> {
    let (machines, blocks) = machines(host, st);
    let mut out: BTreeMap<Chunk, (Vec<Pos>, Vec<Tag>, Vec<i32>)> = BTreeMap::new();
    for pos in blocks {
        out.entry(chunk_of(pos)).or_default().0.push(pos);
    }
    for (pos, mut machine) in machines {
        put(&mut machine, "At", Tag::IntArray(pos.to_vec()));
        out.entry(chunk_of(pos)).or_default().1.push(Tag::Compound(machine));
    }
    for volume in &st.storage.glue {
        let corners = volume.corners();
        out.entry(chunk_of(corners[0])).or_default().2.extend(corners.concat());
    }
    out.into_iter()
        .map(|(chunk, (mut blocks, machines, glue))| {
            blocks.sort_unstable();
            let mut c = Compound::new();
            put_int(&mut c, "Version", 1);
            put(&mut c, "Blocks", Tag::IntArray(blocks.concat()));
            put(&mut c, "Machines", Tag::List(machines));
            if !glue.is_empty() {
                put(&mut c, "Glue", Tag::IntArray(glue));
            }
            (chunk, c)
        })
        .collect()
}

/// What every machine holds, and the blocks to look at again when the chunk is loaded.
fn machines(host: &dyn Host, st: &CreateState) -> (BTreeMap<Pos, Compound>, HashSet<Pos>) {
    let mut machines: BTreeMap<Pos, Compound> = BTreeMap::new();
    let mut add = |pos: Pos, key: &str, data: Compound| {
        put(machines.entry(pos).or_default(), key, Tag::Compound(data));
    };
    let mut blocks: HashSet<Pos> = HashSet::new();
    blocks.extend(st.belts.segments().map(|(p, _)| p));
    blocks.extend(st.tunnels.iter().map(|(p, _)| p));
    blocks.extend(&st.known_basins);
    blocks.extend(&st.known_millstones);

    for (&pos, node) in &st.kinetics.nodes {
        blocks.insert(pos);
        let mut c = Compound::new();
        match node.block_id.as_str() {
            "create:creative_motor" | "create:rotation_speed_controller" => {
                put_int(&mut c, "ScrollValue", node.source_rpm as i32);
            }
            "create:hand_crank" if node.crank_ticks > 0 => {
                put_int(&mut c, "InUse", node.crank_ticks as i32);
                put_bool(&mut c, "Backwards", node.source_rpm < 0.0);
            }
            id if crate::valves::is(id) => {
                crate::valves::save(node.pos, &mut c);
                put_int(&mut c, "InUse", node.crank_ticks as i32);
                put_int(&mut c, "Turns", node.source_rpm as i32);
            }
            "create:mechanical_press" if node.press_cycle.running => {
                put_int(&mut c, "Ticks", node.press_cycle.ticks);
                put_bool(&mut c, "Applied", node.press_cycle.applied);
                put_int(&mut c, "Mode", node.press_mode as i32);
            }
            "create:mechanical_mixer" if node.mixer.running => {
                put_bool(&mut c, "Running", true);
                put_int(&mut c, "Ticks", node.mixer.ticks);
            }
            crate::gearshifts::ADJUSTABLE if node.shift.signal > 0 => {
                put_int(&mut c, "Signal", node.shift.signal.into());
            }
            crate::gearshifts::SEQUENCED => put_int(&mut c, "Output", node.shift.output),
            _ => {}
        }
        if !c.is_empty() {
            add(pos, "Kinetic", c);
        }
    }
    for (&pos, &(progress, next)) in &st.drills {
        let mut c = Compound::new();
        put_int(&mut c, "Progress", progress);
        put_int(&mut c, "NextTick", next);
        add(pos, "Drill", c);
    }
    for (&pos, record) in &st.burners {
        blocks.insert(pos);
        add(pos, "Burner", write_burner(&record.burner));
    }

    let storage = &st.storage;
    for (&pos, held) in storage.depots.iter().filter(|(_, h)| h.count > 0) {
        let mut c = write_held(&host, held);
        if let Some((_, fan)) = storage.depot_fans.get(&pos).filter(|f| f.0 == held.item_id)
            && let Some(kind) = fan.kind
        {
            put_text(&mut c, "FanProcessingType", kind.id());
            put_int(&mut c, "FanProcessingTime", fan.time);
        }
        if let Some(slide) = storage.depot_slides.get(&pos) {
            put_float(&mut c, "Pos", slide.at);
            put_int(&mut c, "Angle", slide.angle);
            put_int(&mut c, "InDirection", slide.from.unwrap_or(Dir::Up) as i32);
        }
        if let Some(outputs) = storage.depot_outputs.get(&pos) {
            put(&mut c, "OutputBuffer", list(outputs.iter().map(|h| write_held(&host, h))));
        }
        add(pos, "Depot", c);
    }
    for (&pos, basin) in &storage.basins {
        if let Some(c) = write_basin(&host, basin) {
            add(pos, "Basin", c);
        }
    }
    for (&pos, mill) in &storage.millstones {
        if let Some(c) = write_millstone(&host, mill) {
            add(pos, "Millstone", c);
        }
    }
    for (pos, pipe) in storage.pipes.iter() {
        blocks.insert(pos);
        add(pos, "Pipe", write_pipe(&host, pipe));
    }
    for (&pos, bracket) in &storage.brackets {
        let mut c = Compound::new();
        put_text(&mut c, "State", &bracket.state());
        put_text(&mut c, "On", &bracket.on);
        add(pos, "Bracket", c);
    }
    for (&pos, hose) in &storage.hoses {
        blocks.insert(pos);
        let mut c = Compound::new();
        put_float(&mut c, "Offset", hose.offset);
        write_fluid(&mut c, &hose.tank);
        for (key, root, area, infinite) in [
            ("Drainer", hose.drainer.root, hose.drainer.area, hose.drainer.infinite),
            ("Filler", hose.filler.root, hose.filler.area, hose.filler.infinite),
        ] {
            let mut work = Compound::new();
            put_bool(&mut work, "Infinite", infinite);
            for (key, at) in [("LastPos", root), ("AreaFrom", area.map(|a| a.0)), ("AreaTo", area.map(|a| a.1))] {
                if let Some(at) = at {
                    put(&mut work, key, Tag::IntArray(at.to_vec()));
                }
            }
            put(&mut c, key, Tag::Compound(work));
        }
        add(pos, "Hose", c);
    }
    for (pos, tank) in storage.tanks.parts() {
        blocks.insert(pos);
        add(pos, "FluidTank", write_tank(tank));
    }
    for (&pos, drain) in &storage.drains {
        blocks.insert(pos);
        let mut c = Compound::new();
        write_fluid(&mut c, &drain.tank.fluid);
        put_int(&mut c, "ProcessingTicks", drain.ticks);
        if let Some(held) = &drain.held {
            put(&mut c, "HeldItem", Tag::Compound(write_held(&host, held)));
            put_float(&mut c, "Pos", drain.at);
            put_float(&mut c, "Offset", drain.side_offset);
            put_text(&mut c, "InSide", drain.way.name());
        }
        add(pos, "Drain", c);
    }
    for (&pos, spout) in &storage.spouts {
        blocks.insert(pos);
        let mut c = Compound::new();
        put_int(&mut c, "ProcessingTicks", spout.processing_ticks);
        put_bool(&mut c, "OnBlock", spout.on_block);
        write_fluid(&mut c, &spout.tank.fluid);
        add(pos, "Spout", c);
    }
    for (&pos, deployer) in &storage.deployers {
        blocks.insert(pos);
        add(pos, "Deployer", write_deployer(&host, deployer));
    }
    for (pos, crafter) in storage.crafters.iter() {
        blocks.insert(pos);
        add(pos, "Crafter", write_crafter(&host, crafter));
    }
    for (&pos, arm) in &storage.arms {
        blocks.insert(pos);
        add(pos, "Arm", write_arm(&host, pos, arm));
    }
    for (&pos, packager) in &storage.packagers {
        blocks.insert(pos);
        add(pos, "Packager", write_packager(&host, packager));
    }
    for (&pos, link) in &st.stock.links {
        blocks.insert(pos);
        // Create keeps the networks beside the world; here each link knows its own.
        let network = st.stock.networks.get(&link.freq).copied().unwrap_or_default();
        let mut c = Compound::new();
        put(&mut c, "Freq", id_tag(link.freq));
        for (key, id) in [("PlacedBy", link.placed_by), ("Owner", network.owner)] {
            if let Some(id) = id {
                put(&mut c, key, id_tag(id));
            }
        }
        put_bool(&mut c, "Locked", network.locked);
        // One link keeps what is promised to the whole network.
        let first = st.stock.links.iter().filter(|l| l.1.freq == link.freq).map(|l| *l.0).min();
        if let Some(promises) = st.gauges.promises.get(&link.freq).filter(|_| first == Some(pos)) {
            put(&mut c, "Promises", write_promises(&host, promises));
        }
        add(pos, "StockLink", c);
    }
    for (&pos, block) in &st.gauges.all.0 {
        blocks.insert(pos);
        let mut c = Compound::new();
        put_bool(&mut c, "Restocker", block.restocker);
        for (slot, gauge) in block.active() {
            put(&mut c, slot.name(), Tag::Compound(write_gauge(&host, pos, gauge)));
        }
        add(pos, "FactoryGauge", c);
    }
    for (&pos, port) in &storage.frogports.0 {
        blocks.insert(pos);
        add(pos, "PackagePort", write_frogport(&host, port));
    }
    for (&pos, conveyor) in &st.chains.all {
        blocks.insert(pos);
        add(pos, "ChainConveyor", write_conveyor(&host, conveyor));
    }
    for (&pos, requester) in &st.stock.requesters {
        blocks.insert(pos);
        let mut c = crate::requester::write_order(host, &requester.order);
        put(&mut c, "Freq", id_tag(requester.freq));
        put_bool(&mut c, "Powered", requester.powered);
        put_bool(&mut c, "Success", requester.success);
        put_bool(&mut c, "AllowPartial", requester.partial);
        add(pos, "RedstoneRequester", c);
    }
    for (&pos, cloth) in &st.cloths.all {
        blocks.insert(pos);
        if cloth.has_contents() {
            add(pos, "TableCloth", write_cloth(&host, cloth));
        }
    }
    for (&pos, item) in &st.clipboards.all {
        blocks.insert(pos);
        if let Some(saved) = item.as_ref().and_then(|s| s.to_saved_nbt(host)) {
            let mut c = Compound::new();
            put(&mut c, "Item", Tag::Compound(saved));
            add(pos, "Clipboard", c);
        }
    }
    for (&pos, ticker) in &st.stock.tickers {
        blocks.insert(pos);
        let mut c = Compound::new();
        put(&mut c, "Freq", id_tag(ticker.freq));
        put_text(&mut c, "PreviousAddress", &ticker.address);
        if let Some(register) = storage.registers.get(&pos) {
            put(&mut c, "ReceivedPayments", write_slots(&host, &register.0));
        }
        let filters = ticker.categories.iter().filter_map(|f| f.to_saved_nbt(host));
        put(&mut c, "Categories", list(filters));
        let hidden = ticker.hidden.iter().map(|(player, all)| {
            let mut one = Compound::new();
            put(&mut one, "Id", id_tag(*player));
            put(&mut one, "Indices", Tag::IntArray(all.clone().into()));
            one
        });
        put(&mut c, "HiddenCategories", list(hidden));
        add(pos, "StockTicker", c);
    }

    // Copied out first: writing an item asks the game.
    let (links, diodes, watchers) = {
        let r = redstone();
        (r.links.clone(), r.diodes.clone(), r.watchers.clone())
    };
    for (pos, watcher) in watchers {
        add(pos, "Watcher", write_watcher(&host, &watcher));
    }
    for (pos, link) in links {
        add(pos, "Link", write_link(&host, &link));
    }
    for (pos, diode) in diodes {
        let mut c = Compound::new();
        put_int(&mut c, "State", diode.state);
        put_int(&mut c, "ScrollValue", diode.interval);
        add(pos, "Diode", c);
    }

    for (&pos, bearing) in &storage.windmills {
        let body = |owner| storage.bodies.get(&owner).filter(|b| b.alive());
        if let Some(c) = write_windmill(bearing, body(Owner::Bearing(pos)), body(Owner::MinuteHand(pos))) {
            add(pos, "Windmill", c);
        }
    }
    for (&pos, actuator) in &storage.actuators {
        let body = storage.bodies.get(&actuator.kind.owner(pos)).filter(|b| b.alive());
        if let Some(c) = write_actuator(actuator, body) {
            add(pos, "Actuator", c);
        }
    }
    let gantries = &storage.gantries;
    for (&pos, rail) in gantries.rails.iter().filter(|(_, r)| r.seen != (0.0, 0.0)) {
        let mut c = Compound::new();
        put_float(&mut c, "Speed", rail.seen.0);
        put_float(&mut c, "EffectiveSpeed", rail.seen.1);
        add(pos, "GantryShaft", c);
    }
    for (&pos, carriage) in &gantries.carriages {
        if let Some(error) = &carriage.error {
            let mut c = Compound::new();
            put_text(&mut c, "LastException", error);
            add(pos, "GantryCarriage", c);
        }
    }
    let mut carried: BTreeMap<Pos, Vec<Compound>> = BTreeMap::new();
    for (id, gantry) in gantries.moving.iter().filter(|(_, g)| g.running()) {
        if let Some(body) = storage.bodies.get(&Owner::Gantry(*id)).filter(|b| b.alive()) {
            carried.entry(gantry.on).or_default().push(write_gantry(gantry, body));
        }
    }
    for (pos, all) in carried {
        let mut c = Compound::new();
        put(&mut c, "Contraptions", list(all.into_iter()));
        add(pos, GANTRIES, c);
    }
    for (&pos, _) in storage.steam.engines.iter().filter(|(_, e)| e.ccw) {
        let mut c = Compound::new();
        put_int(&mut c, "ScrollValue", 1);
        add(pos, "SteamEngine", c);
    }

    for (pos, funnel) in st.funnels.iter() {
        blocks.insert(pos);
        let mut c = Compound::new();
        put_int(&mut c, "TransferCooldown", funnel.cooldown as i32);
        if funnel.state.brass {
            if let Some(filter) = funnel.filter.as_ref().and_then(|f| host.write(f)) {
                put(&mut c, "Filter", Tag::Compound(filter));
            }
            put_int(&mut c, "FilterAmount", funnel.count as i32);
            put_bool(&mut c, "UpTo", funnel.up_to);
        } else if funnel.cooldown == 0 {
            continue;
        }
        add(pos, "Funnel", c);
    }
    for (pos, tunnel) in st.tunnels.iter() {
        if let Some(c) = write_tunnel(&host, tunnel) {
            add(pos, "Tunnel", c);
        }
    }
    for (&pos, saw) in &storage.saws {
        if let Some(c) = write_saw(&host, saw) {
            add(pos, "Saw", c);
        }
    }
    for (&pos, crusher) in &storage.crushers {
        if let Some(c) = write_crusher(&host, crusher) {
            blocks.insert(pos);
            add(pos, "Crusher", c);
        }
    }
    for (&pos, sequencer) in &storage.sequencers {
        add(pos, "Sequencer", write_sequencer(sequencer));
    }
    for (pos, chute) in storage.chutes.iter() {
        blocks.insert(pos);
        add(pos, "Chute", write_chute(&host, chute));
    }
    let waiting = st.saves.belts.iter().map(|(p, i)| (*p, i));
    for (pos, inventory) in st.belts.chains().map(|(p, c)| (p, &c.inventory)).chain(waiting) {
        if let Some(c) = write_belt(&host, inventory) {
            add(pos, "Belt", c);
        }
    }

    for (&pos, owner) in &storage.owners {
        let halves = [96, 64, 32, 0].map(|shift| (owner >> shift) as u32 as i32);
        put(machines.entry(pos).or_default(), "Owner", Tag::IntArray(halves.to_vec()));
    }
    (machines, blocks)
}

/// Puts one saved machine back into the records its block has just been given.
pub fn restore(host: &dyn Host, st: &mut CreateState, pos: Pos, id: &str, c: &Compound) {
    restore_redstone(host, crate::redstone::here(), pos, id, c);
    restore_ghost(host, st, pos, id, c);
}

pub fn restore_redstone(host: &dyn Host, all: &Mutex<Redstone>, pos: Pos, id: &str, c: &Compound) {
    // Reading an item asks the game, so nothing is held meanwhile.
    let lock = || all.lock().unwrap_or_else(|e| e.into_inner());
    if id == crate::redstone::LINK {
        let old = lock().links.get(&pos).cloned();
        if let (Some(c), Some(mut link)) = (child(c, "Link"), old) {
            read_link(host, c, &mut link);
            lock().links.insert(pos, link);
        }
    } else if crate::observers::is(id) || id == crate::fixtures::HATCH {
        let old = lock().watchers.get(&pos).cloned();
        if let (Some(c), Some(mut watcher)) = (child(c, "Watcher"), old) {
            read_watcher(&host, c, &mut watcher);
            lock().watchers.insert(pos, watcher);
        }
    } else if let (Some(c), Some(diode)) = (child(c, "Diode"), lock().diodes.get_mut(&pos)) {
        diode.set_interval(int(c, "ScrollValue").unwrap_or(diode.interval));
        diode.state = int(c, "State").unwrap_or(0);
    }
}

/// All but the redstone, which is not in `st`.
pub fn restore_ghost(host: &dyn Host, st: &mut CreateState, pos: Pos, id: &str, c: &Compound) {
    if let Some(b) = child(c, "Bracket") {
        let read = text(b, "State").zip(text(b, "On"));
        if let Some(bracket) = read.and_then(|(state, on)| crate::brackets::Bracket::read(&state, on)) {
            st.storage.brackets.insert(pos, bracket);
        }
    }
    if let (Some(vault), Some(axis)) = (child(c, "Vault"), st.storage.vaults.get(pos).map(|p| p.axis)) {
        st.storage.vaults.restore(pos, read_vault(&host, vault, axis));
        st.storage.vaults.unsaved.insert(pos);
    }
    if let Some(k) = child(c, "Kinetic") {
        if let Some(node) = st.kinetics.nodes.get_mut(&pos) {
            match id {
                "create:creative_motor" | "create:rotation_speed_controller" => {
                    if let Some(rpm) = int(k, "ScrollValue") {
                        node.source_rpm = rpm.clamp(-256, 256) as f32;
                    }
                }
                "create:hand_crank" => {
                    node.crank_ticks = count(k, "InUse").unwrap_or(0);
                    if node.crank_ticks > 0 {
                        node.source_rpm = if flag(k, "Backwards") { -32.0 } else { 32.0 };
                    }
                }
                id if crate::valves::is(id) => {
                    crate::valves::load(node.pos, k);
                    node.crank_ticks = count(k, "InUse").unwrap_or(0);
                    if node.crank_ticks > 0 {
                        node.source_rpm = int(k, "Turns").unwrap_or(0) as f32;
                        node.shift.turn = Some(crate::valves::get(node.pos).context());
                    }
                }
                "create:mechanical_press" => {
                    node.press_cycle.running = true;
                    node.press_cycle.ticks = int(k, "Ticks").unwrap_or(0);
                    node.press_cycle.applied = flag(k, "Applied");
                    node.prev_press_ticks = node.press_cycle.ticks;
                    node.press_mode = match int(k, "Mode") {
                        Some(1) => PressMode::Belt,
                        Some(2) => PressMode::Basin,
                        _ => PressMode::World,
                    };
                }
                "create:mechanical_mixer" => {
                    node.mixer.running = flag(k, "Running");
                    node.mixer.ticks = int(k, "Ticks").unwrap_or(0).clamp(0, 40);
                }
                crate::gearshifts::ADJUSTABLE => {
                    node.shift.signal = int(k, "Signal").unwrap_or(0).clamp(0, 15) as u8;
                }
                crate::gearshifts::SEQUENCED => {
                    node.shift.output = if int(k, "Output") == Some(1) { 1 } else { -1 };
                }
                _ => {}
            }
            st.kinetics.dirty = true;
        }
    }
    if let Some(Tag::IntArray(halves)) = get(c, "Owner") {
        let owner = halves.iter().fold(0, |all, half| all << 32 | u128::from(*half as u32));
        st.storage.owners.insert(pos, owner);
    }
    match id {
        "create:mechanical_drill" | crate::saw::ID => {
            if let Some(d) = child(c, "Drill") {
                let read = |key| int(d, key).unwrap_or(0);
                st.drills.insert(pos, (read("Progress"), read("NextTick")));
            }
            if let Some(saw) = child(c, "Saw") {
                st.storage.saws.insert(pos, read_saw(&host, saw));
            }
        }
        crate::crusher::ID => {
            if let Some(crusher) = child(c, "Crusher") {
                st.storage.crushers.insert(pos, read_crusher(&host, crusher));
            }
        }
        crate::windmills::ID | crate::windmills::MECHANICAL | crate::windmills::CLOCKWORK => {
            if let (Some(c), Some(bearing)) = (child(c, "Windmill"), st.storage.windmills.get_mut(&pos)) {
                if let Some(body) = read_windmill(c, pos, bearing) {
                    st.storage.bodies.insert(Owner::Bearing(pos), body);
                }
                if let (Some(hand), Some(place)) = (child(c, "MinuteHand"), bearing.minute_place(pos)) {
                    let (blocks, glue) = read_body(hand);
                    let body = with_tools(Body::loaded(blocks, glue, place), hand);
                    st.storage.bodies.insert(Owner::MinuteHand(pos), body);
                }
                if bearing.mech.is_some() || bearing.clock.is_some() {
                    st.saves.waking.insert(pos, st.tick_counter + WAKE_TICKS);
                }
            }
        }
        crate::gearshifts::SEQUENCED => {
            if let (Some(c), Some(sequencer)) = (child(c, "Sequencer"), st.storage.sequencers.get_mut(&pos)) {
                *sequencer = read_sequencer(c);
                st.saves.waking.insert(pos, st.tick_counter + WAKE_TICKS);
            }
        }
        crate::steam_hooks::ID => {
            if let (Some(c), Some(engine)) = (child(c, "SteamEngine"), st.storage.steam.engines.get_mut(&pos)) {
                engine.ccw = int(c, "ScrollValue") == Some(1);
            }
        }
        gantries::SHAFT => {
            if let (Some(c), Some(rail)) = (child(c, "GantryShaft"), st.storage.gantries.rails.get_mut(&pos)) {
                rail.seen = (float(c, "Speed").unwrap_or(0.0), float(c, "EffectiveSpeed").unwrap_or(0.0));
                st.saves.waking.insert(pos, st.tick_counter + WAKE_TICKS);
            }
            let saved = child(c, GANTRIES).into_iter().flat_map(|c| children(c, "Contraptions"));
            for (gantry, body) in saved.filter_map(|c| read_gantry(c, pos)) {
                let id = st.storage.gantries.insert(gantry);
                st.storage.bodies.insert(Owner::Gantry(id), body);
            }
        }
        gantries::CARRIAGE => {
            if let (Some(c), Some(carriage)) = (child(c, "GantryCarriage"), st.storage.gantries.carriages.get_mut(&pos)) {
                carriage.error = text(c, "LastException");
            }
        }
        actuators::PISTON | actuators::STICKY | actuators::PULLEY => {
            if let Some(actuator) = st.storage.actuators.get_mut(&pos) {
                let body = match (child(c, "Actuator"), child(c, "Piston")) {
                    (Some(c), _) => read_actuator(c, pos, actuator),
                    (None, Some(old)) => read_old_piston(old, pos, actuator),
                    _ => None,
                };
                let owner = actuator.kind.owner(pos);
                if let Some(body) = body {
                    st.storage.bodies.insert(owner, body);
                }
                st.saves.waking.insert(pos, st.tick_counter + WAKE_TICKS);
            }
        }
        "create:blaze_burner" => {
            if let (Some(b), Some(record)) = (child(c, "Burner"), st.burners.get_mut(&pos)) {
                read_burner(b, &mut record.burner);
            }
        }
        "create:depot" => {
            if let Some(d) = child(c, "Depot")
                && let Some(held) = read_held(&host, d)
            {
                if let Some(kind) = text(d, "FanProcessingType").and_then(|k| ProcessingType::parse(&k)) {
                    let time = int(d, "FanProcessingTime").unwrap_or(0);
                    let fan = Processing { kind: Some(kind), time };
                    st.storage.depot_fans.insert(pos, (held.item_id.clone(), fan));
                }
                let outputs: Vec<HeldItem> = children(d, "OutputBuffer").filter_map(|i| read_held(&host, i)).collect();
                if !outputs.is_empty() {
                    st.storage.depot_outputs.insert(pos, outputs);
                }
                if let (Some(at), Some(angle)) = (float(d, "Pos"), int(d, "Angle")) {
                    let from = side(d, "InDirection").filter(|s| s.axis() != crate::kinetics::Axis::Y);
                    st.storage.depot_slides.insert(pos, crate::depots::Slide::new(from, at, angle));
                }
                st.storage.depots.insert(pos, held);
            }
        }
        "create:basin" => {
            if let Some(b) = child(c, "Basin") {
                st.storage.basins.insert(pos, read_basin(&host, b));
            }
        }
        "create:millstone" => {
            if let Some(m) = child(c, "Millstone") {
                st.storage.millstones.insert(pos, read_millstone(&host, m));
            }
        }
        pipe if crate::pipes::BLOCKS.contains(&pipe) => {
            if let (Some(c), Some(old)) = (child(c, "Pipe"), st.storage.pipes.get(pos)) {
                let pipe = read_pipe(&host, c, old.shape);
                st.storage.pipes.restore(pos, pipe);
            }
        }
        crate::hoses::ID => {
            if let Some(c) = child(c, "Hose") {
                let work = |key: &str| {
                    let work = child(c, key);
                    let at = |key: &str| match work.and_then(|w| get(w, key)) {
                        Some(Tag::IntArray(a)) => <[i32; 3]>::try_from(&a[..]).ok(),
                        _ => None,
                    };
                    (at("LastPos"), at("AreaFrom").zip(at("AreaTo")), work.is_some_and(|w| flag(w, "Infinite")))
                };
                let ((root, area, infinite), filler) = (work("Drainer"), work("Filler"));
                let offset = float(c, "Offset").unwrap_or(0.0);
                let hose = crate::hoses::Hose {
                    offset,
                    previous: offset,
                    tank: read_fluid(c),
                    drainer: crate::hoses::Drainer::restore(root, area, infinite),
                    filler: crate::hoses::Filler::restore(filler.0, filler.1, filler.2),
                    ..Default::default()
                };
                st.storage.hoses.insert(pos, hose);
            }
        }
        crate::tanks::ID | crate::tanks::CREATIVE_ID => {
            let creative = id == crate::tanks::CREATIVE_ID;
            if let Some(t) = child(c, "FluidTank") {
                st.storage.tanks.restore(pos, read_tank(t, creative));
            } else if let Some(t) = child(c, "Tank") {
                // Saved before tanks joined: every block had its own fluid.
                let mut part = crate::tanks::Part::new(creative);
                part.fluid = read_fluid(t);
                st.storage.tanks.restore(pos, part);
            }
        }
        "create:item_drain" => {
            // Without an item before Drains took any.
            let old = child(c, "Tank");
            if let (Some(d), Some(drain)) = (child(c, "Drain").or(old), st.storage.drains.get_mut(&pos)) {
                fill(&mut drain.tank, read_fluid(d));
                drain.ticks = int(d, "ProcessingTicks").unwrap_or(0);
                drain.held = child(d, "HeldItem").and_then(|h| read_held(&host, h));
                drain.at = float(d, "Pos").unwrap_or(0.0);
                drain.before = drain.at;
                drain.side_offset = float(d, "Offset").unwrap_or(0.0);
                let side = text(d, "InSide");
                drain.way = Dir::ALL.into_iter().find(|w| Some(w.name()) == side.as_deref()).unwrap_or(Dir::North);
            }
        }
        "create:spout" => {
            if let (Some(s), Some(spout)) = (child(c, "Spout"), st.storage.spouts.get_mut(&pos)) {
                spout.processing_ticks = int(s, "ProcessingTicks").unwrap_or(-1);
                spout.on_block = flag(s, "OnBlock");
                fill(&mut spout.tank, read_fluid(s));
            }
        }
        crate::crafter_hooks::ID => {
            if let (Some(saved), Some(crafter)) =
                (child(c, "Crafter"), st.storage.crafters.get_mut(pos))
            {
                read_crafter(&host, saved, crafter);
            }
        }
        crate::arm_hooks::ID => {
            if let (Some(saved), Some(arm)) = (child(c, "Arm"), st.storage.arms.get_mut(&pos)) {
                read_arm(host, pos, saved, arm);
            }
        }
        crate::stock_hooks::LINK => {
            if let Some((c, freq)) = child(c, "StockLink").and_then(|c| Some((c, read_id(c, "Freq")?))) {
                let network = Network { owner: read_id(c, "Owner"), locked: flag(c, "Locked") };
                st.stock.restore_link(pos, freq, read_id(c, "PlacedBy"), network);
                let promises = read_promises(&host, c, "Promises");
                if !promises.0.is_empty() {
                    st.gauges.promises.entry(freq).or_insert(promises);
                }
            }
        }
        crate::gauge_hooks::ID => {
            if let (Some(c), Some(block)) = (child(c, "FactoryGauge"), st.gauges.all.0.get_mut(&pos)) {
                block.restocker = flag(c, "Restocker");
                for slot in Slot::ALL {
                    block.panels[slot as usize] = child(c, slot.name()).and_then(|c| read_gauge(&host, pos, c));
                }
            }
        }
        id if crate::cloths::is_cloth(id) => {
            if let (Some(c), Some(cloth)) = (child(c, "TableCloth"), st.cloths.all.get_mut(&pos)) {
                read_cloth(host, c, cloth);
            }
        }
        crate::clipboard::ID => {
            if let Some(item) = child(c, "Clipboard").and_then(|c| child(c, "Item")) {
                st.clipboards.restore(pos, ItemStack::from_saved_nbt(host, item));
            }
        }
        crate::requester::ID => {
            if let (Some(c), Some(it)) = (child(c, "RedstoneRequester"), st.stock.requesters.get_mut(&pos)) {
                *it = crate::requester::Requester {
                    freq: read_id(c, "Freq").unwrap_or(it.freq),
                    order: crate::requester::read_order(host, c),
                    partial: flag(c, "AllowPartial"),
                    powered: flag(c, "Powered"),
                    success: flag(c, "Success"),
                };
            }
        }
        crate::stock_hooks::TICKER => {
            if let (Some(saved), Some(ticker)) = (child(c, "StockTicker"), st.stock.tickers.get_mut(&pos)) {
                ticker.freq = read_id(saved, "Freq").unwrap_or(ticker.freq);
                ticker.address = text(saved, "PreviousAddress").unwrap_or_default();
                let filters = children(saved, "Categories");
                ticker.categories = filters.filter_map(|c| ItemStack::from_saved_nbt(host, c)).collect();
                let hidden = children(saved, "HiddenCategories");
                let hidden = hidden.filter_map(|c| match get(c, "Indices") {
                    Some(Tag::IntArray(all)) => Some((read_id(c, "Id")?, all.to_vec())),
                    _ => None,
                });
                ticker.hidden = hidden.collect();
                read_slots(&host, saved, "ReceivedPayments", &mut st.storage.registers.entry(pos).or_default().0);
            }
        }
        crate::frogport_hooks::ID => {
            if let Some(saved) = child(c, "PackagePort") {
                let port = read_frogport(&host, saved);
                st.storage.frogports.0.insert(pos, port);
            }
        }
        crate::conveyor_hooks::ID => {
            if let Some(saved) = child(c, "ChainConveyor") {
                let conveyor = read_conveyor(&host, saved);
                crate::conveyor_hooks::restore(st, pos, conveyor);
            }
        }
        crate::packager::ID | crate::repackager::ID => {
            if let (Some(saved), Some(packager)) = (child(c, "Packager"), st.storage.packagers.get_mut(&pos)) {
                read_packager(&host, saved, packager);
            }
        }
        "create:deployer" => {
            if let Some(d) = child(c, "Deployer") {
                let deployer = read_deployer(&host, d);
                st.storage.deployers.insert(pos, deployer);
            }
        }
        _ => {}
    }
    if let (Some(f), Some(funnel)) = (child(c, "Funnel"), st.funnels.get_mut(pos)) {
        funnel.cooldown = count(f, "TransferCooldown").unwrap_or(0);
        if funnel.state.brass {
            funnel.filter = child(f, "Filter").and_then(|i| host.read(i));
            funnel.count = count(f, "FilterAmount").unwrap_or(funnel.count);
            funnel.up_to = flag(f, "UpTo");
        }
    }
    if let (Some(t), Some(tunnel)) = (child(c, "Tunnel"), st.tunnels.get_mut(pos)) {
        read_tunnel(&host, t, tunnel);
    }
    if let (Some(saved), Some(chute)) = (child(c, "Chute"), st.storage.chutes.get_mut(pos)) {
        read_chute(&host, saved, chute);
        chute.filter.max = crate::chute_hooks::max_count(host, chute.filter.item.as_ref());
    }
    if let (Some(b), Some(_)) = (child(c, "Belt"), st.belts.segment(pos)) {
        st.saves.belts.insert(pos, read_belt(&host, b));
    }
}

fn fill(tank: &mut FluidContainerState, fluid: Option<(String, u32)>) {
    tank.fluid = fluid.map(|(id, amount)| (id, amount.min(tank.capacity)));
    tank.level.value = tank.fraction();
    tank.tick_level();
}

/// Gives a belt that has just been put together the items it was saved with.
pub fn fill_belts(belts: &mut BeltWorld<ItemStack>, saves: &mut Saves) {
    saves.belts.retain(|pos, inventory| match belts.inventory_mut(*pos) {
        Some(items) => {
            let saved = std::mem::take(inventory);
            items.positive = saved.positive;
            items.items.extend(saved.items);
            false
        }
        None => belts.segment(*pos).is_some(),
    });
}

/// Reads the chunks that arrived since the last tick.
pub fn load(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState) {
    if st.saves.arrived.is_empty() {
        return;
    }
    let mut waiting = Vec::new();
    for chunk in std::mem::take(&mut st.saves.arrived) {
        if st.saves.read.contains(&chunk) {
            continue;
        }
        if !level.chunk_ref(host, chunk).is_some_and(|c| c.loaded(host)) {
            continue;
        }
        let saved = match MACHINES.get_existing(host, Holder::Chunk(chunk)) {
            Ok(saved) => saved,
            Err(mod_api::AttachmentError::HolderBusy) => {
                waiting.push(chunk);
                continue;
            }
            Err(error) => {
                eprintln!("create: the machines of chunk {chunk:?} can't be read: {error:?}");
                st.saves.unreadable.insert(chunk);
                None
            }
        };
        st.saves.read.insert(chunk);
        load_vaults(host, level, st, chunk);
        let Some(saved) = saved else { continue };
        if let Some(Tag::IntArray(blocks)) = get(&saved, "Blocks") {
            for pos in blocks.chunks_exact(3) {
                crate::adopt_block(host, level, st, [pos[0], pos[1], pos[2]]);
            }
        }
        for machine in children(&saved, "Machines") {
            let Some(Tag::IntArray(at)) = get(machine, "At") else { continue };
            let Ok(pos) = Pos::try_from(at.as_slice()) else { continue };
            if let Some(id) = crate::adopt_block(host, level, st, pos) {
                restore(host, st, pos, &id, machine);
            }
        }
        for volume in read_glue(&saved, "Glue") {
            if !st.storage.glue.contains(&volume) {
                st.storage.glue.push(volume);
            }
        }
        st.saves.written.insert(chunk, saved);
    }
    st.saves.arrived = waiting;
}

fn load_vaults(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, chunk: Chunk) {
    let saved = match VAULTS.get_existing(host, Holder::Chunk(chunk)) {
        Ok(Some(saved)) => saved,
        Ok(None) => return,
        Err(error) => {
            eprintln!("create: the vaults of chunk {chunk:?} can't be read: {error:?}");
            st.saves.unreadable.insert(chunk);
            return;
        }
    };
    for vault in children(&saved, "Vaults") {
        let Some(Tag::IntArray(at)) = get(vault, "At") else { continue };
        let Ok(pos) = Pos::try_from(at.as_slice()) else { continue };
        crate::adopt_block(host, level, st, pos);
        let Some(axis) = st.storage.vaults.get(pos).map(|p| p.axis) else { continue };
        let part = read_vault(&(host as &dyn Host), vault, axis);
        st.storage.vaults.restore(pos, part);
        st.saves.vaults.entry(chunk).or_default().insert(pos, vault.clone());
    }
}

fn store_vaults(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState) {
    let mut chunks: BTreeMap<Chunk, Vec<Pos>> = BTreeMap::new();
    for pos in std::mem::take(&mut st.storage.vaults.unsaved) {
        chunks.entry(chunk_of(pos)).or_default().push(pos);
    }
    for (chunk, changed) in chunks {
        if st.saves.unreadable.contains(&chunk) {
            continue;
        }
        let loaded = level.chunk_ref(host, chunk).is_some_and(|c| c.loaded(host));
        if !loaded || !st.saves.read.contains(&chunk) {
            if loaded {
                st.saves.arrived.push(chunk);
            }
            st.storage.vaults.unsaved.extend(changed);
            continue;
        }
        let saved = st.saves.vaults.entry(chunk).or_default();
        for &pos in &changed {
            match st.storage.vaults.get(pos) {
                Some(part) => saved.insert(pos, write_vault(&(&*host as &dyn Host), pos, part)),
                None => saved.remove(&pos),
            };
        }
        let holder = Holder::Chunk(chunk);
        let result = if saved.is_empty() {
            VAULTS.remove(host, holder).map(|_| ())
        } else {
            let mut c = Compound::new();
            put(&mut c, "Vaults", list(saved.values().cloned()));
            VAULTS.set(host, holder, c)
        };
        if let Err(error) = result {
            eprintln!("create: chunk {chunk:?} can't take its vaults: {error:?}");
            st.storage.vaults.unsaved.extend(changed);
        }
    }
}

/// Copies the machines whose state changed into their chunks. Done every tick: once the last player
/// has gone to another dimension this one can't be written to, and a copy that is behind its
/// chunk would lose or double items.
pub fn store(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState) {
    let tick = st.tick_counter;
    st.saves.waking.retain(|_, until| tick < *until);
    store_vaults(host, level, st);
    let mut current = collect(host, st);
    for chunk in st.saves.written.keys() {
        current.entry(*chunk).or_default();
    }
    for (chunk, machines) in current {
        if st.saves.unreadable.contains(&chunk)
            || st.saves.written.get(&chunk).map_or(machines.is_empty(), |old| *old == machines)
        {
            continue;
        }
        if !st.saves.read.contains(&chunk) {
            st.saves.arrived.push(chunk);
            continue;
        }
        if !level.chunk_ref(host, chunk).is_some_and(|c| c.loaded(host)) {
            continue;
        }
        let holder = Holder::Chunk(chunk);
        let result = if machines.is_empty() {
            MACHINES.remove(host, holder).map(|_| ())
        } else {
            MACHINES.set(host, holder, machines.clone())
        };
        match result {
            Ok(()) if machines.is_empty() => {
                st.saves.written.remove(&chunk);
            }
            Ok(()) => {
                st.saves.written.insert(chunk, machines);
            }
            // Tried again on the next tick.
            Err(error) => eprintln!("create: chunk {chunk:?} can't take its machines: {error:?}"),
        }
    }
}

#[cfg(test)]
#[path = "persistence_tests.rs"]
mod tests;
