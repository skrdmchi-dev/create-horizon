//! Horizon side of the Packager: signals, clicks, comparators and the inventory behind it.
use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use mod_api::{
    AnalogOutputEvent, BlockPart, HasAnalogOutputEvent, HookId, Host, ItemKey, ItemStack, LevelHost, LevelRef,
    NeighbourUpdate, ServerHost, SoundSource,
};

use crate::dims::{self, PerLevel};
use crate::belt_hooks::{block_string, to_item, to_stack};
use crate::belts::BeltWorld;
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::funnel_hooks::Target;
use crate::packager::{self, ID, Kind, Packed, Sound};
use crate::funnels::Slots;
use crate::packages;
use crate::repackager::{self, Fragment};
use crate::recipes::MachineStorage;
use crate::stock::{self, Request};
use crate::tunnels::add;
use crate::{CreateState, state};

pub type Packager = packager::Packager<ItemStack>;

/// What comparators read, apart from the mod's state: they ask while it may be in use.
static SIGNALS: PerLevel<Option<HashMap<Pos, u8>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

pub fn forget_world() {
    *SIGNALS.lock() = None;
}

pub struct PackagerPart;

impl BlockPart for PackagerPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::HasAnalogOutput), Some(HookId::AnalogOutput)]
    }

    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        event.output = true;
    }

    fn analog_output(&self, _level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let _in = dims::enter(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let signal = SIGNALS.lock().as_ref().and_then(|s| s.get(&pos).copied());
        event.output = signal.unwrap_or(0).into();
    }
}

/// Its facing, whether it is powered and whether it is a Re-Packager.
pub fn layout(state: &str) -> Option<(Dir, bool, bool)> {
    let (id, props) = state.split_once('[')?;
    if !is(id) {
        return None;
    }
    let facing = props.split("facing=").nth(1)?.split([',', ']']).next()?;
    let facing = Dir::ALL.into_iter().find(|d| d.name() == facing)?;
    Some((facing, props.contains("powered=true"), id == repackager::ID))
}

pub fn is(id: &str) -> bool {
    id == ID || id == repackager::ID
}

/// Follows the block at `pos`: what it held when it is gone.
pub fn set_state(storage: &mut MachineStorage, pos: Pos, now: Option<(Dir, bool, bool)>) -> Vec<Stack<ItemStack>> {
    let Some((facing, powered, merges)) = now else {
        let gone = storage.packagers.remove(&pos);
        return gone.into_iter().flat_map(|p| p.held.into_iter().chain(p.queue)).collect();
    };
    let packager = storage.packagers.entry(pos).or_insert_with(|| Packager::new(facing, powered));
    packager.facing = facing;
    packager.powered = powered;
    packager.merges = merges;
    Vec::new()
}

/// Blocks with an item handler, as far as `getStateForPlacement` turns to them.
fn has_inventory(state: &str) -> bool {
    let id = state.split('[').next().unwrap_or(state);
    if let Some(name) = id.strip_prefix("minecraft:") {
        return name.ends_with("shulker_box")
            || matches!(
                name,
                "chest" | "trapped_chest" | "barrel" | "hopper" | "dispenser" | "dropper" | "furnace"
                    | "blast_furnace" | "smoker" | "brewing_stand" | "crafter" | "jukebox"
                    | "chiseled_bookshelf" | "decorated_pot"
            )
            || name.ends_with("copper_chest");
    }
    matches!(
        id,
        "create:depot" | "create:basin" | "create:millstone" | "create:chute" | "create:smart_chute"
            | "create:deployer" | "create:mechanical_crafter" | "create:item_vault" | "create:mechanical_saw"
            | "create:crushing_wheel_controller" | "create:belt"
    )
}

/// `Direction.orderedByNearest`
pub fn ordered_by_nearest(yaw: f32, pitch: f32) -> [Dir; 6] {
    let (sin_pitch, cos_pitch) = pitch.to_radians().sin_cos();
    let (sin_yaw, cos_yaw) = (-yaw).to_radians().sin_cos();
    let x = if sin_yaw > 0.0 { Dir::East } else { Dir::West };
    let y = if sin_pitch < 0.0 { Dir::Up } else { Dir::Down };
    let z = if cos_yaw > 0.0 { Dir::South } else { Dir::North };
    let mut all = [(sin_yaw.abs() * cos_pitch, x), (sin_pitch.abs(), y), (cos_yaw.abs() * cos_pitch, z)];
    all.sort_by(|a, b| b.0.total_cmp(&a.0));
    let [a, b, c] = all.map(|d| d.1);
    [a, b, c, c.opposite(), b.opposite(), a.opposite()]
}

/// `PackagerBlock.getStateForPlacement`, placed against the clicked `face` of another block.
pub fn placement(looks: [Dir; 6], face: Dir, sneaking: bool, state_at: impl Fn(Dir) -> Option<String>) -> Dir {
    // `getNearestLookingDirections` starts with the block that was clicked.
    let clicked = face.opposite();
    let inventory = std::iter::once(clicked).chain(looks).find(|&d| state_at(d).is_some_and(|s| has_inventory(&s)));
    match inventory {
        Some(d) => d.opposite(),
        None if sneaking => looks[0],
        None => looks[0].opposite(),
    }
}

// ---------------------------------------------------------------------------------------------
// Unpacking and packing
// ---------------------------------------------------------------------------------------------

/// `unwrapBox`
#[allow(clippy::too_many_arguments)]
pub fn unwrap(
    host: &mut dyn ServerHost,
    level: LevelRef,
    storage: &mut MachineStorage,
    belts: Option<&mut BeltWorld<ItemStack>>,
    names: &HashMap<ItemKey, String>,
    angle: i32,
    pos: Pos,
    package: &Stack<ItemStack>,
    simulate: bool,
) -> bool {
    let Some(packager) = storage.packagers.get(&pos).filter(|p| p.ticks == 0) else { return false };
    let (facing, merges) = (packager.facing, packager.merges);
    if merges {
        // `RepackagerBlockEntity.unwrapBox`: the package goes in as it is.
        let target = Target::find(host, level, storage, belts, names, angle, pos, facing);
        let Some(mut target) = target.filter(|t| !t.is_packager()) else { return false };
        let one = Stack { count: 1, ..package.clone() };
        let done = (0..target.slots()).any(|slot| target.put(slot, &one, simulate) > 0);
        target.finish();
        if done && !simulate && let Some(packager) = storage.packagers.get_mut(&pos) {
            packager.receive(one);
        }
        return done;
    }
    let items = packages::contents(&*host, &package.payload);
    if items.is_empty() {
        return true;
    }
    let pattern = packages::crafting(&*host, &package.payload);
    let Some(target) = Target::find(host, level, storage, belts, names, angle, pos, facing) else {
        return false;
    };
    let mut target = target.for_packages();
    if let Some(pattern) = pattern.filter(|_| target.is_crafter()) {
        let done = packager::lay_out(&mut target, items, &pattern, simulate);
        target.finish();
        if done && !simulate {
            storage.crafters.start(crate::tunnels::add(pos, facing.vector()));
            if let Some(packager) = storage.packagers.get_mut(&pos) {
                packager.receive(Stack { count: 1, ..package.clone() });
            }
        }
        return done;
    }
    if simulate {
        return packager::fits(&mut target, items);
    }
    packager::unload(&mut target, items);
    target.finish();
    if let Some(packager) = storage.packagers.get_mut(&pos) {
        packager.receive(Stack { count: 1, ..package.clone() });
    }
    true
}

/// `updateSignAddress`: the last sign that says something.
fn sign_address(host: &dyn Host, level: LevelRef, pos: Pos) -> String {
    let signs = Dir::ALL.into_iter().filter_map(|side| {
        let at = add(pos, side.vector());
        let state = block_string(host, level, at)?;
        let id = state.split('[').next()?;
        let sign = id.ends_with("_sign").then(|| host.block_entity(level, at))??;
        packages::sign_address(&sign.data(host)?)
    });
    signs.last().unwrap_or_default()
}

fn kind(names: &HashMap<ItemKey, String>, stack: &Stack<ItemStack>) -> Kind {
    match names.get(&stack.payload.item()).map(String::as_str) {
        Some(id) if packages::is_package(id) => Kind::Package,
        Some(id) if id.ends_with("shulker_box") => Kind::Bulky,
        _ => Kind::Normal,
    }
}

/// `attemptToSend` with requests: false once there is nothing left to do.
pub fn send_request(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    queue: &mut VecDeque<Request<ItemStack>>,
) -> bool {
    if queue.is_empty() {
        return false;
    }
    let Some(facing) = st.storage.packagers.get(&pos).map(|p| p.facing) else { return false };
    let CreateState { storage, belts, item_names, belt_random, .. } = st;
    let Some(mut target) =
        Target::find(host, level, storage, Some(belts), item_names, 0, pos, facing).filter(|t| !t.is_packager())
    else {
        return false;
    };
    let packed = stock::pack(&mut target, |stack| kind(item_names, stack), queue);
    target.finish();
    let Some((packed, address, data)) = packed else { return true };
    let package = match packed {
        Packed::Package(stack) => to_item(&stack),
        Packed::Items(items) => packages::containing(&*host, packages::random_style(|n| belt_random.next(n)), &items),
    };
    let stack = package
        .and_then(|p| packages::addressed(&*host, &p, &address))
        .and_then(|p| packages::ordered(&*host, &p, &data))
        .and_then(|p| to_stack(&*host, &p));
    let Some(stack) = stack else {
        eprintln!("[create] the Packager at {pos:?} could not make a package for an order");
        return true;
    };
    if storage.packagers.get_mut(&pos).is_some_and(|p| p.enqueue(stack)) {
        crate::advancements::award(st, pos, "packager");
    }
    true
}

/// `attemptToSend(null)`
fn send(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos) {
    let Some(packager) = st.storage.packagers.get(&pos).filter(|p| p.idle()) else { return };
    let facing = packager.facing;
    if packager.merges {
        if packager.queue.is_empty() {
            merge(host, level, st, pos, facing);
        }
        return;
    }
    let address = sign_address(&*host, level, pos);
    let CreateState { storage, belts, item_names, belt_random, .. } = st;
    let Some(mut target) =
        Target::find(host, level, storage, Some(belts), item_names, 0, pos, facing).filter(|t| !t.is_packager())
    else {
        return;
    };
    let packed = packager::pack(&mut target, |stack| kind(item_names, stack));
    target.finish();
    let package = match packed {
        None => return,
        Some(Packed::Package(stack)) => to_item(&stack),
        Some(Packed::Items(items)) => {
            packages::containing(&*host, packages::random_style(|n| belt_random.next(n)), &items)
        }
    };
    let package = package.and_then(|p| packages::addressed(&*host, &p, &address));
    let Some(stack) = package.and_then(|p| to_stack(&*host, &p)) else {
        eprintln!("[create] the Packager at {pos:?} could not make its package");
        return;
    };
    if let Some(packager) = storage.packagers.get_mut(&pos) {
        packager.send(stack);
        crate::advancements::award(st, pos, "packager");
    }
}

/// `attemptToRepackage`
fn merge(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos, facing: Dir) {
    let address = sign_address(&*host, level, pos);
    let CreateState { storage, belts, item_names, belt_random, .. } = st;
    let target = Target::find(host, level, storage, Some(belts), item_names, 0, pos, facing);
    let Some(mut target) = target.filter(|t| !t.is_packager()) else { return };
    let mut found = None;
    let mut whole = None;
    // Where a finished order goes to.
    let mut sent_to = String::new();
    let mut boxes = Vec::new();
    let mut orders: HashMap<i32, Vec<Fragment<ItemStack>>> = HashMap::new();
    for slot in 0..target.slots() {
        let stack = target.stack(slot).filter(|s| kind(item_names, s) == Kind::Package);
        if let Some(stack) = stack.filter(|_| target.take(slot, 1, true) > 0) {
            boxes.push((slot, Stack { count: 1, ..stack }));
        }
    }
    target.finish();
    let mut take = |host: &mut dyn ServerHost, storage: &mut MachineStorage, slots: &mut dyn Iterator<Item = usize>| {
        let target = Target::find(host, level, storage, Some(&mut *belts), item_names, 0, pos, facing);
        let Some(mut target) = target else { return };
        for slot in slots {
            target.take(slot, 1, false);
        }
        target.finish();
    };
    let mut seen = Vec::new();
    for (slot, stack) in boxes {
        let Some(data) = packages::order(&*host, &stack.payload) else {
            if found.is_none() && whole.is_none() {
                whole = Some((slot, stack));
            }
            continue;
        };
        let order = data.order;
        seen.push((slot, order));
        if order == -1 || found.is_some() || whole.is_some() {
            continue;
        }
        let parts = orders.entry(order).or_default();
        parts.push(Fragment { items: packages::contents(&*host, &stack.payload), data });
        if repackager::complete(parts) {
            sent_to = packages::address(&*host, &stack.payload).unwrap_or_default();
            found = Some(order);
        }
    }
    if let Some((slot, stack)) = whole {
        // One that belongs to no order goes on as it is.
        take(host, storage, &mut std::iter::once(slot));
        let stack = match address.trim().is_empty() {
            true => Some(stack),
            false => packages::addressed(&*host, &stack.payload, &address).and_then(|p| to_stack(&*host, &p)),
        };
        if let (Some(stack), Some(packager)) = (stack, storage.packagers.get_mut(&pos)) {
            packager.send(stack);
        }
        return;
    }
    let Some(order) = found else { return };
    let merged = repackager::repack(&orders[&order], order, || crate::stock_hooks::random_id() as i32);
    let mut out = Vec::new();
    for merged in merged {
        let made = packages::containing(&*host, packages::random_style(|n| belt_random.next(n)), &merged.items)
            .and_then(|p| packages::addressed(&*host, &p, &sent_to))
            .and_then(|p| packages::ordered(&*host, &p, &merged.data))
            .and_then(|p| to_stack(&*host, &p));
        let Some(made) = made else {
            eprintln!("[create] the Re-Packager at {pos:?} could not make a package");
            return;
        };
        out.extend(std::iter::repeat_n(made, merged.count as usize));
    }
    take(host, storage, &mut seen.into_iter().filter(|s| s.1 == order).map(|s| s.0));
    if let Some(packager) = storage.packagers.get_mut(&pos) {
        packager.queue.extend(out);
    }
}

#[derive(Default)]
pub struct PackagerWrites {
    /// Its state's property, and what that becomes.
    states: Vec<(Pos, &'static str, bool)>,
    sounds: Vec<(Pos, Sound)>,
    comparators: Vec<Pos>,
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut PackagerWrites) {
    if st.storage.packagers.is_empty() {
        return;
    }
    crate::ensure_item_cache(&*host, st);
    let all: Vec<Pos> = st.storage.packagers.keys().copied().collect();
    for pos in all {
        let powered = level.has_neighbor_signal(&*host, pos);
        // `recheckIfLinksPresent`
        let linked = st.stock.link_on(pos).is_some();
        let Some(packager) = st.storage.packagers.get_mut(&pos) else { continue };
        let linked = linked && !packager.merges;
        if std::mem::replace(&mut packager.linked, linked) != linked {
            writes.states.push((pos, "linked", linked));
        }
        writes.sounds.extend(packager.tick().map(|s| (pos, s)));
        let changed = packager.powered != powered;
        if changed {
            packager.powered = powered;
            writes.states.push((pos, "powered", powered));
        }
        let again = packager.lazy_tick();
        // `activate`
        if changed && powered {
            packager.active = true;
            if linked {
                continue;
            }
            send(host, level, st, pos);
            if let Some(p) = st.storage.packagers.get_mut(&pos).filter(|p| p.cooldown <= 0) {
                p.cooldown = 40;
            }
        } else if again && !linked {
            send(host, level, st, pos);
        }
    }
    let mut signals = SIGNALS.lock();
    let signals = signals.get_or_insert_default();
    signals.retain(|pos, _| st.storage.packagers.contains_key(pos));
    for (&pos, packager) in &st.storage.packagers {
        let signal = packager.signal();
        if signals.insert(pos, signal).unwrap_or(0) != signal {
            writes.comparators.push(pos);
        }
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: PackagerWrites) {
    for (pos, key, on) in writes.states {
        if let Some(state) = block_string(host, level, pos).filter(|s| layout(s).is_some()) {
            let new = crate::replace_prop_in_state_str(&state, key, if on { "true" } else { "false" });
            crate::belt_hooks::set_state(host, level, pos, &new);
        }
    }
    for (pos, sound) in writes.sounds {
        let (name, volume, pitch) = match sound {
            Sound::Works => ("minecraft:block.shulker_box.open", 0.5, 0.75),
            Sound::Shuts => ("minecraft:block.iron_trapdoor.close", 0.25, 0.75),
        };
        let _ = level.play_sound(host, name, middle(pos), SoundSource::Blocks, volume, pitch);
    }
    for pos in writes.comparators {
        if let Some(state) = level.block_state(host, pos) {
            let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal);
        }
    }
}

fn middle(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PackagerClick {
    /// `useItemOn`, which always swallows the click.
    Use,
    Turn(Dir),
    Dismantle,
}

pub fn classify(state: &str, held: Option<&str>, sneaking: bool, face: Option<Dir>) -> Option<PackagerClick> {
    layout(state)?;
    match held {
        Some("create:wrench") if sneaking => Some(PackagerClick::Dismantle),
        Some("create:wrench") => face.map(PackagerClick::Turn),
        Some("create:factory_gauge" | "create:package_frogport") => None,
        Some("create:stock_link") if state.contains("linked=false") => None,
        Some(_) if sneaking => None,
        _ => Some(PackagerClick::Use),
    }
}

pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    state_string: &str,
    player: u128,
    stack: Option<&ItemStack>,
    click: PackagerClick,
) {
    match click {
        PackagerClick::Dismantle => crate::funnel_hooks::dismantle(host, level, pos, player),
        PackagerClick::Turn(face) => {
            let Some((facing, ..)) = layout(state_string).filter(|l| l.0.axis() != face.axis()) else { return };
            let new = facing.clockwise(face.axis());
            let new = crate::replace_prop_in_state_str(state_string, "facing", new.name());
            crate::belt_hooks::set_state(host, level, pos, &new);
            let _ = level.play_sound(
                host, "minecraft:block.wooden_trapdoor.close", middle(pos), SoundSource::Blocks, 0.25, 1.25,
            );
        }
        PackagerClick::Use => {
            let (taken, used) = {
                let Ok(mut st) = state().lock() else { return };
                use_block(host, level, &mut st, pos, stack)
            };
            if let (Some(taken), Some(player)) = (taken, host.player(player)) {
                let _ = player.give_stack(host, taken);
                let _ = level.play_sound(
                    host, "minecraft:entity.item.pickup", middle(pos), SoundSource::Players, 0.2, 1.5,
                );
            }
            if used.is_some() {
                // `stack.shrink(1)`: in creative as well. Packages do not stack.
                if let Some(player) = host.player(player)
                    && let Some(slot) = player.selected_slot(&*host)
                {
                    let _ = player.set_inventory_slot(host, slot as u32, None);
                }
                // `DEPOT_PLOP`
                let (name, volume, pitch) = crate::depots::insert_sound(None);
                let _ = level.play_sound(host, name, middle(pos), SoundSource::Blocks, volume, pitch);
            }
        }
    }
}

/// The package given back, and the id of one that was put in.
fn use_block(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    stack: Option<&ItemStack>,
) -> (Option<ItemStack>, Option<String>) {
    crate::ensure_item_cache(&*host, st);
    let Some(packager) = st.storage.packagers.get_mut(&pos).filter(|p| p.ticks == 0) else { return (None, None) };
    if let Some(held) = packager.held.take() {
        return (to_item(&held), None);
    }
    let angle = st.belt_random.next(360) as i32;
    let CreateState { storage, belts, item_names, .. } = st;
    let Some((stack, id)) = stack.and_then(|s| Some((to_stack(&*host, s)?, item_names.get(&s.item())?.clone())))
        .filter(|(_, id)| packages::is_package(id))
    else {
        return (None, None);
    };
    let mut go = |simulate| unwrap(host, level, storage, Some(&mut *belts), item_names, angle, pos, &stack, simulate);
    if !go(true) {
        return (None, None);
    }
    go(false);
    (None, Some(id))
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "create:packager[facing=west,linked=false,powered=true]";

    #[test]
    fn reads_its_block_state() {
        assert_eq!(layout(STATE), Some((Dir::West, true, false)));
        assert_eq!(layout("create:packager_x[facing=west]"), None);
        assert_eq!(layout("create:repackager[facing=west]"), Some((Dir::West, false, true)));
    }

    #[test]
    fn turns_its_back_to_an_inventory() {
        let looks = [Dir::North, Dir::Down, Dir::East, Dir::West, Dir::Up, Dir::South];
        let chest = |d| (d == Dir::East).then(|| "minecraft:chest[facing=north]".to_owned());
        assert_eq!(placement(looks, Dir::Up, false, chest), Dir::West);
        assert_eq!(placement(looks, Dir::Up, false, |_| Some("create:packager[]".to_owned())), Dir::South);
        assert_eq!(placement(looks, Dir::Up, true, |_| None), Dir::North);
        assert_eq!(placement(looks, Dir::Up, false, |_| Some("minecraft:barrel[]".to_owned())), Dir::Up);
        assert_eq!(ordered_by_nearest(0.0, 20.0), [Dir::South, Dir::Down, Dir::West, Dir::East, Dir::Up, Dir::North]);
        assert_eq!(ordered_by_nearest(-90.0, -60.0)[..2], [Dir::Up, Dir::East]);
    }

    #[test]
    fn swallows_clicks_like_create() {
        assert_eq!(classify(STATE, None, true, None), Some(PackagerClick::Use));
        assert_eq!(classify(STATE, Some("minecraft:stone"), false, None), Some(PackagerClick::Use));
        assert_eq!(classify(STATE, Some("minecraft:stone"), true, None), None);
        assert_eq!(classify(STATE, Some("create:stock_link"), false, None), None);
        assert_eq!(classify(STATE, Some("create:wrench"), false, Some(Dir::Up)), Some(PackagerClick::Turn(Dir::Up)));
        assert_eq!(classify("minecraft:stone", None, false, None), None);
    }
}
