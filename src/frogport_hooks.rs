//! Horizon side of the Package Frogport: `FrogportBlock`, `FrogportBlockEntity`,
//! `PackagePortTargetSelectionHandler` and `PackagePortPlacementPacket` from Create 6.0.10.
use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AnalogOutputEvent, BlockPart, ClientHost, CrosshairTarget, EntityPlaceEvent, HasAnalogOutputEvent, HookId, Host,
    HostBlockStates, ItemStack, LevelHost, LevelRef, NeighbourUpdate, ParticleOptions, ServerHost, SoundSource, Text,
};

use crate::belt_hooks::{to_item, to_stack};
use crate::dims::{PerLevel, SLOTS as SLOTS_OF_LEVELS};
use crate::chain_conveyor::{self as chains, Aim, Vec3, add, lerp, minus, sub};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::frogport_screen::Ui;
use crate::frogports::{self, Event, SLOTS, Sound, Target};
use crate::funnel_hooks::Target as Inventory;
use crate::funnels::Slots;
use crate::stock_hooks::colored;
use crate::{CreateState, packages, resolve_item_id, state};

pub const ID: &str = "create:package_frogport";
const GOGGLES: &str = "create:goggles";
const VALID: u32 = 0x9E_DE73;
const INVALID: u32 = 0xFF_7171;

pub type Frogport = frogports::Frogport<Stack<ItemStack>>;
pub type Frogports = frogports::Frogports<Stack<ItemStack>>;

/// Where a package in the port's window is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    Port(usize),
    /// As `Inventory` counts: the hotbar first.
    Player(usize),
}

pub enum Ask {
    /// `PackagePortConfigurationPacket`
    Configure { port: Pos, filter: String, accepts: bool },
    /// A click in the window: both change places.
    Swap { port: Pos, from: Place, to: Place, player: u128 },
    /// `quickMoveStack`
    Quick { port: Pos, from: Place, player: u128 },
    Goggles { port: Pos },
}

/// What the player at this computer does with Frogports.
#[derive(Default)]
pub struct Client {
    pub ui: Option<Ui>,
    pub asks: Vec<Ask>,
    /// `activePackageTarget` and `exactPositionOfTarget`
    pub target: Option<Aim>,
    /// Points and blocks to outline, with their colour.
    pub points: Vec<(Vec3, u32)>,
    pub spot: Option<(Pos, u32)>,
    placed: Vec<(Pos, f32, bool)>,
    message: Option<&'static str>,
    /// Where a port just caught a package.
    ropes: Vec<Vec3>,
}

// ---------------------------------------------------------------------------------------------
// The block
// ---------------------------------------------------------------------------------------------

static SIGNALS: PerLevel<Option<HashMap<Pos, u8>>> = PerLevel::new([const { Mutex::new(None) }; SLOTS_OF_LEVELS]);

pub struct FrogportPart;

impl BlockPart for FrogportPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::HasAnalogOutput), Some(HookId::AnalogOutput)]
    }

    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        event.output = true;
    }

    fn analog_output(&self, _level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let signal = SIGNALS.here().lock().ok().and_then(|s| s.as_ref()?.get(&pos).copied());
        event.output = signal.unwrap_or(0).into();
    }
}

pub fn forget_world() {
    if let Ok(mut signals) = SIGNALS.here().lock() {
        *signals = None;
    }
}

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, here: bool) {
    if here {
        st.storage.frogports.0.entry(pos).or_default();
        return;
    }
    let Some(gone) = st.storage.frogports.0.remove(&pos) else { return };
    frogports::deregister(&mut st.chains.all, pos, &gone);
    let moving = gone.moving.and_then(|m| m.item);
    st.dropped_stacks.extend(gone.slots.into_iter().flatten().chain(moving).map(|s| (pos, s)));
}

/// `setPlacedBy`, and the request to connect it.
pub fn block_placed(host: &dyn ServerHost, event: &EntityPlaceEvent) {
    if !host.block_state_string(event.state).is_some_and(|s| s.split('[').next() == Some(ID)) {
        return;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    let Some(placer) = event.placer else { return };
    let Some(at) = placer.position(host) else { return };
    let diff = minus(pos.map(|v| f64::from(v) + 0.5), at);
    let yaw = (diff[0].atan2(diff[2]).to_degrees() as f32 / 11.25).round() * 11.25;
    let sneaks = placer.is_shift_key_down(host).unwrap_or(false);
    if let Ok(mut st) = state().lock() {
        st.frog.placed.push((pos, yaw, sneaks));
    }
}

/// `flushSettings` and `PackagePortPlacementPacket`
fn connect(st: &mut CreateState) {
    for (pos, yaw, sneaks) in std::mem::take(&mut st.frog.placed) {
        let Some(port) = st.storage.frogports.0.get_mut(&pos) else { continue };
        port.yaw = yaw;
        let Some(aim) = st.frog.target.take() else {
            st.frog.message = Some("gui.package_port.not_targeting_anything");
            continue;
        };
        if frogports::check(aim.point, pos).is_err() || !st.chains.all.contains_key(&aim.conveyor) {
            continue;
        }
        let flipped = st.kinetics.nodes.get(&aim.conveyor).is_some_and(|n| n.rpm < 0.0);
        port.target = Some(Target { offset: sub(aim.conveyor, pos), connection: aim.connection, at: aim.at, flipped });
        if !sneaks {
            st.frog.ui = Some(Ui::new(pos, port));
        }
    }
}

#[derive(Default)]
pub struct Writes {
    sounds: Vec<(Sound, Vec3)>,
    comparators: Vec<Pos>,
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    connect(st);
    if st.storage.frogports.0.is_empty() {
        return;
    }
    crate::ensure_item_cache(&*host, st);
    let looked_into = st.frog.ui.as_ref().map(|ui| ui.pos);
    let all: Vec<Pos> = st.storage.frogports.0.keys().copied().collect();
    for pos in all {
        // Taken out, as it moves packages in and out of others.
        let Some(mut port) = st.storage.frogports.0.remove(&pos) else { continue };
        port.open = looked_into == Some(pos);
        if port.lazy_tick() {
            let kinetics = &st.kinetics;
            let rpm = |p: Pos| kinetics.nodes.get(&p).map_or(0.0, |n| n.rpm);
            frogports::register(&mut st.chains.all, pos, &mut port, rpm);
            if !port.is_busy() {
                push_down(host, level, st, pos, &mut port);
                pull(host, level, st, pos, &mut port);
            }
        }
        let to = port.target.and_then(|t| frogports::location(&st.chains.all, pos, &t));
        let middle = pos.map(|v| f64::from(v) + 0.5);
        for event in port.tick() {
            match event {
                Event::Export(item) => {
                    let left = match &port.target {
                        Some(target) => export(host, st, pos, target, item),
                        None => Some(item),
                    };
                    st.dropped_stacks.extend(left.map(|s| (pos, s)));
                }
                Event::Drop(item) => st.dropped_stacks.push((pos, item)),
                Event::Sound(sound) => {
                    if sound == Sound::Catch {
                        crate::advancements::award(st, pos, "frogport");
                        st.frog.ropes.extend(to);
                    }
                    let at = if sound == Sound::Chain { to.unwrap_or(middle) } else { middle };
                    writes.sounds.push((sound, at));
                }
            }
        }
        st.storage.frogports.0.insert(pos, port);
    }
    let Ok(mut signals) = SIGNALS.here().lock() else { return };
    let signals = signals.get_or_insert_default();
    signals.retain(|pos, _| st.storage.frogports.0.contains_key(pos));
    for (&pos, port) in &st.storage.frogports.0 {
        let signal = port.signal();
        if signals.insert(pos, signal).unwrap_or(0) != signal {
            writes.comparators.push(pos);
        }
    }
}

/// `ChainConveyorFrogportTarget.export`: the package again when it cannot hang there.
fn export(
    host: &dyn Host,
    st: &mut CreateState,
    pos: Pos,
    target: &Target,
    item: Stack<ItemStack>,
) -> Option<Stack<ItemStack>> {
    let address = to_item(&item).and_then(|i| packages::address(host, &i)).unwrap_or_default();
    let package = chains::Package::new(target.at, item, address);
    chains::insert(&mut st.chains.all, add(pos, target.offset), target.connection, package).map(|p| p.item)
}

/// `PackageItem.matchAddress`
pub fn matches(host: &dyn Host, package: &Stack<ItemStack>, filter: &str) -> bool {
    let address = to_item(package).and_then(|i| packages::address(host, &i)).unwrap_or_default();
    chains::match_address(&address, filter)
}

/// `getAdjacentInventory`
fn below<'a>(
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    st: &'a mut CreateState,
    pos: Pos,
) -> Option<Inventory<'a>> {
    let under = add(pos, [0, -1, 0]);
    if st.storage.frogports.0.contains_key(&under) {
        return None;
    }
    let angle = st.belt_random.next(360) as i32;
    let CreateState { storage, belts, item_names, .. } = st;
    Inventory::find(host, level, storage, Some(belts), item_names, angle, pos, Dir::Up)
}

/// `tryPushingToAdjacentInventories`
fn push_down(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos, port: &mut Frogport) {
    port.failed = false;
    if port.is_empty() || !port.accepts {
        return;
    }
    for i in 0..SLOTS {
        let Some(package) = port.slots[i].clone().filter(|p| matches(&*host, p, &port.filter)) else { continue };
        let Some(mut to) = below(host, level, st, pos) else { return };
        let went = (0..to.slots()).any(|slot| to.put(slot, &package, false) > 0);
        to.finish();
        if went {
            port.slots[i] = None;
        } else {
            port.failed = true;
        }
    }
}

/// `tryPullingFromOwnAndAdjacentInventories`
fn pull(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos, port: &mut Frogport) {
    let Some(target) = port.target else { return };
    let rpm = st.kinetics.nodes.get(&add(pos, target.offset)).map_or(0.0, |n| n.rpm);
    if !frogports::can_export(&st.chains.all, pos, &target, rpm) {
        return;
    }
    let filter = port.filter().map(str::to_owned);
    let goes = |host: &dyn Host, package: &Stack<ItemStack>| filter.as_ref().is_none_or(|f| !matches(host, package, f));
    if let Some(i) = (0..SLOTS).find(|&i| port.slots[i].as_ref().is_some_and(|p| goes(&*host, p)))
        && let Some(package) = port.slots[i].take()
    {
        port.start(package, true);
        return;
    }
    let names = st.item_names.clone();
    let Some(mut from) = below(host, level, st, pos) else { return };
    let any = from.is_packager();
    let offers: Vec<_> = (0..from.slots())
        .filter_map(|i| Some((i, from.stack(i).filter(|s| s.count > 0)?)))
        .filter(|(_, s)| names.get(&s.payload.item()).is_some_and(|id| packages::is_package(id)))
        .collect();
    from.finish();
    let Some((slot, package)) = offers.into_iter().find(|(_, s)| any || goes(&*host, s)) else { return };
    let Some(mut from) = below(host, level, st, pos) else { return };
    let took = from.take(slot, 1, false) > 0;
    from.finish();
    if took {
        port.start(Stack { count: 1, ..package }, true);
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for (sound, at) in writes.sounds {
        let (name, volume, pitch) = match sound {
            Sound::Open => ("minecraft:entity.warden.tendril_clicks", 0.5, 2.0),
            Sound::Close => ("create:frogport_close", 1.0, 1.375),
            Sound::Catch => ("create:frogport_catch", 1.0, 1.0),
            Sound::Deposit => ("minecraft:entity.frog.tongue", 1.0, 1.0),
            Sound::Chain => ("minecraft:block.chain.step", 0.25, 1.2),
        };
        let _ = level.play_sound(host, name, at, SoundSource::Blocks, volume, pitch);
    }
    for pos in writes.comparators {
        if let Some(state) = level.block_state(host, pos) {
            let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal);
        }
    }
}

/// Does what the clients asked for.
pub fn answer(host: &mut dyn ServerHost, level: LevelRef) {
    let asks = match state().lock() {
        Ok(mut st) => std::mem::take(&mut st.frog.asks),
        Err(_) => return,
    };
    for ask in asks {
        match ask {
            Ask::Configure { port: pos, filter, accepts } => {
                let Ok(mut st) = state().lock() else { return };
                let CreateState { storage, chains, kinetics, .. } = &mut *st;
                let Some(port) = storage.frogports.0.get_mut(&pos) else { continue };
                if port.filter == filter && port.accepts == accepts {
                    continue;
                }
                // `filterChanged`
                frogports::deregister(&mut chains.all, pos, port);
                port.filter = filter;
                port.accepts = accepts;
                let rpm = |p: Pos| kinetics.nodes.get(&p).map_or(0.0, |n| n.rpm);
                frogports::register(&mut chains.all, pos, port, rpm);
            }
            Ask::Goggles { port } => {
                if let Ok(mut st) = state().lock()
                    && let Some(port) = st.storage.frogports.0.get_mut(&port)
                {
                    port.goggles = true;
                }
                let at = port.map(|v| f64::from(v) + 0.5);
                let _ = level.play_sound(host, "minecraft:item.armor.equip_gold", at, SoundSource::Blocks, 0.5, 1.0);
            }
            Ask::Swap { port, from, to, player } => {
                let _ = swap(host, port, from, to, player);
            }
            Ask::Quick { port, from, player } => {
                let _ = quick(host, port, from, player);
            }
        }
    }
}

/// The stack in a slot of the player's, if any.
fn slot_of(host: &dyn Host, player: u128, slot: usize) -> Option<ItemStack> {
    let slots = host.player(player)?.inventory_slots(host)?;
    slots.into_iter().find(|(s, i)| *s as usize == slot && i.count() > 0).map(|(_, i)| i)
}

fn swap(host: &mut dyn ServerHost, pos: Pos, from: Place, to: Place, player: u128) -> Option<()> {
    let (inside, slot) = match (from, to) {
        (Place::Port(a), Place::Port(b)) => {
            state().lock().ok()?.storage.frogports.0.get_mut(&pos)?.slots.swap(a, b);
            return Some(());
        }
        (Place::Port(a), Place::Player(b)) | (Place::Player(b), Place::Port(a)) => (a, b),
        // The window does these itself.
        (Place::Player(_), Place::Player(_)) => return None,
    };
    let theirs = slot_of(&*host, player, slot);
    let new = match &theirs {
        Some(stack) if !resolve_item_id(&*host, stack.item()).is_some_and(|id| packages::is_package(&id)) => {
            return None;
        }
        Some(stack) => Some(to_stack(&*host, stack)?),
        None => None,
    };
    let old = std::mem::replace(&mut state().lock().ok()?.storage.frogports.0.get_mut(&pos)?.slots[inside], new);
    let _ = host.player(player)?.set_inventory_slot(host, slot as u32, old.as_ref().and_then(to_item));
    Some(())
}

fn quick(host: &mut dyn ServerHost, pos: Pos, from: Place, player: u128) -> Option<()> {
    let to = match from {
        Place::Port(_) => {
            // `addPlayerSlots` has the hotbar first, and the search starts at the end.
            let free = |slot: &usize| slot_of(&*host, player, *slot).is_none();
            Place::Player((0..36).rev().find(free)?)
        }
        Place::Player(_) => {
            let st = state().lock().ok()?;
            let free = st.storage.frogports.0.get(&pos)?.slots.iter().position(Option::is_none)?;
            Place::Port(free)
        }
    };
    let there = match from {
        Place::Port(i) => state().lock().ok()?.storage.frogports.0.get(&pos)?.slots[i].is_some(),
        Place::Player(i) => slot_of(&*host, player, i).is_some(),
    };
    there.then(|| swap(host, pos, from, to, player)).flatten()
}

// ---------------------------------------------------------------------------------------------
// Clicks and the client
// ---------------------------------------------------------------------------------------------

/// `use`: whether the block takes the click.
pub fn takes_click(state: &str, held: Option<&str>, sneaking: bool) -> bool {
    state.split('[').next() == Some(ID) && !(sneaking && held.is_some())
}

/// On the client: opens the window, or puts goggles on it.
pub fn click(host: &dyn ClientHost, pos: Pos, held: Option<&str>, sneaking: bool) {
    let opened = {
        let Ok(mut st) = state().lock() else { return };
        let st = &mut *st;
        let Some(port) = st.storage.frogports.0.get(&pos) else { return };
        // The server writes its address down.
        if held == Some(crate::clipboard::ID) {
            return;
        }
        if held == Some(GOGGLES) && !port.goggles {
            st.frog.asks.push(Ask::Goggles { port: pos });
            false
        } else if sneaking {
            false
        } else {
            st.frog.ui = Some(Ui::new(pos, port));
            true
        }
    };
    if opened {
        crate::stock_screen::play(host, "minecraft:entity.warden.tendril_clicks", 0.5, 2.0);
    }
}

/// `PackagePortTargetSelectionHandler.tick`
pub fn client_tick(host: &mut dyn ClientHost) {
    crate::frogport_screen::client_tick(host);
    let (ropes, message, any, target, key, dust, time) = {
        let Ok(mut st) = state().lock() else { return };
        st.frog.points.clear();
        st.frog.spot = None;
        let (ropes, message) = (std::mem::take(&mut st.frog.ropes), st.frog.message.take());
        let any = st.frog.target.is_some() || !st.storage.frogports.0.is_empty();
        let keys = (st.pipe_particle_keys.map(|k| k[0]), st.dust_particle_key);
        (ropes, message, any, st.frog.target, keys.0, keys.1, st.tick_counter as f64)
    };
    if let Some(key) = key {
        for at in ropes.iter().flat_map(|at| [*at; 5]) {
            let at = minus(at, [0.0, unit() * 0.25, 0.0]);
            host.add_particle(&ParticleOptions::block(key, "create:rope".to_owned(), 0), at, [0.0; 3]);
        }
    }
    if let Some(message) = message {
        let _ = host.show_action_bar(Text::translate(format!("create.{message}"), Vec::new()));
    }
    if !any {
        return;
    }
    let held = host.local_held_stack(mod_api::Hand::Main).and_then(|s| resolve_item_id(host, s.item()));
    let aimed = match host.crosshair_target() {
        Some(CrosshairTarget::Block { pos, hit, .. }) => Some(([pos.x, pos.y, pos.z], hit.face)),
        _ => None,
    };
    let (from, to, color) = match (held.as_deref(), target, aimed) {
        (Some("create:wrench"), _, Some((pos, _))) => {
            let Ok(mut st) = state().lock() else { return };
            let port = st.storage.frogports.0.get(&pos).and_then(|p| p.target);
            let Some(to) = port.and_then(|t| frogports::location(&st.chains.all, pos, &t)) else { return };
            st.frog.points.push((to, VALID));
            (pos, to, VALID)
        }
        (Some(ID), Some(aim), None) => {
            if let Ok(mut st) = state().lock() {
                st.frog.points.push((aim.point, VALID));
            }
            return;
        }
        (Some(ID), Some(aim), Some((pos, face))) => {
            let level = host.client_session().client_level();
            let free = |pos: Pos| {
                let state = level.and_then(|l| l.block_state(&*host, pos));
                state.and_then(|s| host.block_states().replaceable(s)).unwrap_or(false)
            };
            let pos = if free(pos) { pos } else { add(pos, std::array::from_fn(|i| face[i])) };
            let fits = frogports::check(aim.point, pos);
            let color = if fits.is_ok() { VALID } else { INVALID };
            let key = format!("create.{}", fits.err().unwrap_or("package_port.valid"));
            let open = free(pos);
            let _ = host.show_action_bar(colored(Text::translate(key, Vec::new()), &format!("#{color:06X}")));
            let Ok(mut st) = state().lock() else { return };
            st.frog.points.push((aim.point, color));
            if !open {
                return;
            }
            st.frog.spot = Some((pos, color));
            (pos, aim.point, color)
        }
        _ => return,
    };
    // `animateConnection`
    let Some(dust) = dust else { return };
    let from = [f64::from(from[0]) + 0.5, f64::from(from[1]), f64::from(from[2]) + 0.5];
    let color = [16, 8, 0].map(|shift| ((color >> shift) & 0xFF) as f32 / 255.0);
    for i in 0..4 {
        let ticks = (time / 3.0) % 2.5 + f64::from(i) * 2.5;
        host.add_particle(&ParticleOptions::dust(dust, color, 1.0), lerp(from, to, ticks / 10.0), [0.0; 3]);
    }
}

fn unit() -> f64 {
    let nanos = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.subsec_nanos());
    f64::from(nanos / 100 % 1000) / 1000.0
}
