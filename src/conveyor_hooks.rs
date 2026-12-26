//! Horizon side of the Chain Conveyor: `ChainConveyorBlock`, `ChainConveyorConnectionHandler`,
//! `ChainConveyorInteractionHandler`, `ChainPackageInteractionHandler` and
//! `ChainConveyorRidingHandler` from Create 6.0.10.
use std::collections::{BTreeMap, HashSet};

use mod_api::{
    ClientHost, CrosshairTarget, EntityPlaceEvent, Hand, Host, InteractionResult, ItemStack, LevelRef, ParticleOptions, PlayerRef,
    ServerHost, SoundPlay, SoundSource, Text,
};

use crate::belt_hooks::{block_string, to_item, to_stack};
use crate::chain_conveyor::{
    self as chains, Aim, Conveyor, MAX_CONNECTIONS, Package, Ride, Vec3, add, chain_cost, minus, plus, scale, sub,
};
use crate::engine::kinetics::Pos;
use crate::engine::transport::Stack;
use crate::{CreateState, package_entity, packages, resolve_item_id, state};

pub const ID: &str = "create:chain_conveyor";
const CHAIN: &str = "minecraft:iron_chain";
const WRENCH: &str = "create:wrench";

pub type Conveyors = chains::Conveyors<Stack<ItemStack>>;

/// What the clients ask of the server.
pub enum Ask {
    /// `ChainConveyorConnectionPacket`
    Connect { from: Pos, to: Pos, player: u128, connect: bool },
    /// `ChainPackageInteractionPacket`
    Hang { aim: Aim, player: u128 },
    Take { conveyor: Pos, connection: Option<Pos>, at: f32, player: u128 },
    /// `ServerboundChainConveyorRidingPacket`
    Ride { player: u128 },
}

#[derive(Default)]
pub struct Chains {
    pub all: Conveyors,
    pub ui: Handler,
    asks: Vec<Ask>,
    /// Conveyors that go without dropping their chains: `cancelDrops`.
    keep_chains: HashSet<Pos>,
    fallen: Vec<(Vec3, ItemStack)>,
    /// Where a chain item falls.
    links: Vec<Vec3>,
    /// `chainDestroyedEffectToSend`, for the client.
    burst: Vec<Vec3>,
}

/// What the player at this computer does with chains.
#[derive(Default)]
pub struct Handler {
    /// `firstPos`
    first: Option<Pos>,
    /// Conveyors to outline, with their colour.
    pub shown: Vec<(Pos, u32)>,
    pub line: Option<(Pos, Pos, u32)>,
    pub aim: Option<Aim>,
    /// Whether a point is drawn where it aims.
    pub dot: bool,
    ride: Option<Ride>,
}

impl Chains {
    /// Follows the block at `pos`.
    pub fn set_state(&mut self, pos: Pos, here: bool) {
        if here {
            self.all.entry(pos).or_default();
            return;
        }
        let Some(gone) = self.all.get(&pos) else { return };
        let keep = self.keep_chains.remove(&pos);
        for &c in &gone.connections {
            if !keep {
                self.links.extend(chains::points(pos, c, chain_cost(c) as usize, gone.reversed));
            }
            self.burst.extend(chains::points(pos, c, crumbs(c), gone.reversed));
        }
        let fallen = chains::remove(&mut self.all, pos);
        self.fall(fallen);
    }

    fn fall(&mut self, packages: Vec<(Vec3, Stack<ItemStack>)>) {
        self.fallen.extend(packages.into_iter().filter_map(|(at, stack)| {
            Some((minus(at, [0.0, 0.5, 0.0]), to_item(&stack)?))
        }));
    }

    /// Forgets the closed world.
    pub fn forget(&mut self) {
        *self = Self::default();
    }
}

/// How many particles a breaking chain gives.
fn crumbs(connection: Pos) -> usize {
    (chains::length(connection.map(f64::from)) * 8.0).round() as usize
}

// ---------------------------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------------------------

struct Player {
    who: PlayerRef,
    main: Option<String>,
    off: Option<String>,
    sneaks: bool,
    creative: bool,
    /// Its eye, and where it looks.
    eye: Vec3,
    look: Vec3,
}

impl Player {
    fn local(host: &dyn ClientHost) -> Option<Self> {
        let who = host.local_player()?;
        let held = |hand| host.local_held_stack(hand).and_then(|s| resolve_item_id(host, s.item()));
        let [yaw, pitch] = who.entity().rotation(host)?.map(|d| f64::from(d).to_radians());
        Some(Self {
            who,
            main: held(Hand::Main),
            off: held(Hand::Off),
            sneaks: who.entity().is_shift_key_down(host).unwrap_or(false),
            creative: who.is_creative(host).unwrap_or(false),
            eye: who.entity().eye_position(host)?,
            look: [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()],
        })
    }

    fn holds(&self, id: &str) -> bool {
        self.main.as_deref() == Some(id) || self.off.as_deref() == Some(id)
    }

    /// `BLOCK_INTERACTION_RANGE`
    fn range(&self) -> f64 {
        if self.creative { 5.0 } else { 4.5 }
    }

    /// The end of what it can reach for a chain.
    fn end(&self) -> Vec3 {
        plus(self.eye, scale(self.look, self.range() + 1.0))
    }
}

fn say(key: &str, color: &str) -> Text {
    crate::stock_hooks::colored(Text::translate(format!("create.chain_conveyor.{key}"), Vec::new()), color)
}

fn block_aimed(host: &dyn ClientHost) -> Option<Pos> {
    match host.crosshair_target()? {
        CrosshairTarget::Block { pos, .. } => Some([pos.x, pos.y, pos.z]),
        _ => None,
    }
}

/// `validateAndConnect` up to the point where it connects.
fn check(all: &Conveyors, player: &Player, chains_held: u32, from: Pos, to: Pos) -> Result<(), &'static str> {
    chains::check_connection(from, to)?;
    let Some(target) = all.get(&to) else { return Err("blocks_invalid") };
    if target.connections.len() >= MAX_CONNECTIONS {
        return Err("cannot_add_more_connections");
    }
    if target.connections.contains(&sub(from, to)) {
        return Err("already_connected");
    }
    if !all.contains_key(&from) {
        return Err("blocks_invalid");
    }
    if !player.creative && chains_held < chain_cost(sub(to, from)) {
        return Err("not_enough_chains");
    }
    Ok(())
}

/// The chains a player carries.
fn carried(host: &dyn Host, player: PlayerRef) -> Vec<(u32, ItemStack)> {
    let slots = player.inventory_slots(host).unwrap_or_default();
    let chain = |s: &ItemStack| s.count() > 0 && resolve_item_id(host, s.item()).as_deref() == Some(CHAIN);
    slots.into_iter().filter(|(slot, stack)| (*slot < 36 || *slot == 40) && chain(stack)).collect()
}

fn count(chains: &[(u32, ItemStack)]) -> u32 {
    chains.iter().map(|(_, s)| s.count()).sum()
}

/// How many chains the player at this computer carries.
fn held_chains(host: &dyn ClientHost) -> u32 {
    let stacks = host.local_inventory().unwrap_or_default().into_iter().flatten().chain(host.local_held_stack(Hand::Off));
    stacks.filter(|s| resolve_item_id(host, s.item()).as_deref() == Some(CHAIN)).map(|s| s.count()).sum()
}

fn play(host: &dyn ClientHost, sound: &SoundPlay) {
    let _ = host.play_local_sound(sound, 0);
}

fn deny(host: &dyn ClientHost, pos: Pos) {
    let at = pos.map(|v| f64::from(v) + 0.5);
    play(host, &SoundPlay::at("create:deny", SoundSource::Blocks, at).with_volume(1.0).with_pitch(0.5));
}

/// `ChainConveyorConnectionHandler.onItemUsedOnBlock`: whether the click is taken.
pub fn click_block(host: &mut dyn ClientHost, pos: Pos) -> bool {
    let Some(player) = Player::local(host) else { return false };
    if player.main.as_deref() != Some(CHAIN) || player.who.may_build(host) == Some(false) {
        return false;
    }
    let held = held_chains(host);
    let (message, connected) = {
        let Ok(mut st) = state().lock() else { return true };
        let Chains { all, ui, asks, .. } = &mut st.chains;
        let full = all.get(&pos).is_some_and(|c| c.connections.len() >= MAX_CONNECTIONS);
        match ui.first {
            _ if full => (Some(say("cannot_add_more_connections", "red")), None),
            None => {
                ui.first = Some(pos);
                (None, None)
            }
            Some(first) => {
                ui.first = None;
                if player.sneaks {
                    (Some(say("selection_cleared", "white")), Some(false))
                } else if first == pos {
                    (None, Some(false))
                } else {
                    match check(all, &player, held, first, pos) {
                        Ok(()) => {
                            asks.push(Ask::Connect { from: first, to: pos, player: player.who.uuid(), connect: true });
                            (Some(Text::literal("")), Some(true))
                        }
                        Err(why) => (Some(say(why, "red")), Some(false)),
                    }
                }
            }
        }
    };
    if let Some(message) = message {
        let _ = host.show_action_bar(message);
    }
    match connected {
        Some(true) => {
            let at = pos.map(|v| f64::from(v) + 0.5);
            let sound = SoundPlay::at("minecraft:block.chain.place", SoundSource::Blocks, at);
            play(host, &sound.with_volume(1.0).with_pitch(0.8));
        }
        Some(false) => deny(host, pos),
        None => {}
    }
    true
}

/// The use key, before anything else gets it: `onRightClick`, then `onUse`. True: it was for us.
pub fn use_key(host: &mut dyn ClientHost) -> bool {
    let empty = state().lock().map(|st| st.chains.all.is_empty() && st.chains.ui.first.is_none());
    if empty.unwrap_or(true) {
        return false;
    }
    let Some(player) = Player::local(host) else { return false };
    if player.who.is_spectator(host) == Some(true) {
        return false;
    }
    let block = block_aimed(host);
    let uuid = player.who.uuid();
    let on_chain = {
        let Ok(mut st) = state().lock() else { return false };
        let st = &mut *st;
        let Chains { all, ui, asks, .. } = &mut st.chains;
        let missed = block.is_some_and(|b| !all.contains_key(&b));
        if player.main.as_deref() == Some(CHAIN) && ui.first.is_some() && (player.sneaks || missed) {
            ui.first = None;
            None
        } else if let Some(aim) = ui.aim {
            if player.holds(WRENCH) {
                if player.sneaks {
                    let Some(c) = aim.connection else { return true };
                    let (from, to) = (aim.conveyor, add(aim.conveyor, c));
                    asks.push(Ask::Connect { from, to, player: uuid, connect: false });
                    return true;
                }
                ui.ride = Some(Ride::new(aim.conveyor, aim.at, aim.connection));
                Some(true)
            } else if player.main.as_deref() == Some(crate::frogport_hooks::ID) {
                st.frog.target = Some(aim);
                return true;
            } else {
                asks.push(Ask::Hang { aim, player: uuid });
                return true;
            }
        } else {
            Some(false)
        }
    };
    match on_chain {
        None => {
            let _ = host.show_action_bar(say("selection_cleared", "white"));
            true
        }
        Some(true) => {
            let shift = host.translate("key.keyboard.left.shift").unwrap_or_else(|| "Left Shift".into());
            let _ = host.show_action_bar(Text::translate("mount.onboard", vec![Text::literal(shift)]));
            let sound = SoundPlay::ui("minecraft:block.chain.hit").with_pitch(1.0).with_volume(0.5);
            play(host, &sound);
            true
        }
        Some(false) => take_package(&player),
    }
}

/// `ChainPackageInteractionHandler.onUse`
fn take_package(player: &Player) -> bool {
    if matches!(player.main.as_deref(), Some(WRENCH | CHAIN | "create:package_frogport")) {
        return false;
    }
    let Ok(mut st) = state().lock() else { return false };
    let Some((conveyor, connection, at)) = chains::aim_package(&st.chains.all, player.eye, player.end()) else {
        return false;
    };
    st.chains.asks.push(Ask::Take { conveyor, connection, at, player: player.who.uuid() });
    true
}

/// `clientTick` of the three handlers.
pub fn client_tick(host: &mut dyn ClientHost) {
    let burst = {
        let Ok(mut st) = state().lock() else { return };
        if st.chains.all.is_empty() && st.chains.burst.is_empty() && st.chains.ui.first.is_none() {
            st.chains.ui = Handler::default();
            return;
        }
        std::mem::take(&mut st.chains.burst)
    };
    if !burst.is_empty() {
        let key = state().lock().ok().and_then(|st| st.pipe_particle_keys).map(|keys| keys[0]);
        if let Some(key) = key {
            let dust = ParticleOptions::block(key, CHAIN.to_owned(), 0);
            for at in burst {
                host.add_particle(&dust, at, [0.0; 3]);
            }
        }
    }
    let Some(player) = Player::local(host) else { return };
    tick_connecting(host, &player);
    tick_aim(host, &player);
    tick_ride(host, &player);
}

fn tick_connecting(host: &mut dyn ClientHost, player: &Player) {
    let first = state().lock().ok().and_then(|st| st.chains.ui.first);
    let held = first.map_or(0, |_| held_chains(host));
    let block = first.and_then(|_| block_aimed(host));
    let message = {
        let Ok(mut st) = state().lock() else { return };
        let Chains { all, ui, .. } = &mut st.chains;
        ui.shown.clear();
        ui.line = None;
        let Some(first) = first else { return };
        if !all.contains_key(&first) {
            ui.first = None;
            Some(say("selection_cleared", "white"))
        } else if !player.holds(CHAIN) {
            None
        } else if block == Some(first) {
            ui.shown.push((first, 0xFFFFFF));
            Some(say("select_second", "white"))
        } else if let Some(to) = block.filter(|b| all.contains_key(b)) {
            let checked = check(all, player, held, first, to);
            let color = if checked.is_ok() { 0x95CD41 } else { 0xEA5C2B };
            ui.shown.extend([(first, color), (to, color)]);
            ui.line = Some((to, first, color));
            Some(checked.map_or_else(|why| say(why, "red"), |()| say("valid_connection", "green")))
        } else {
            ui.shown.push((first, 0xFFFFFF));
            None
        }
    };
    if let Some(message) = message {
        let _ = host.show_action_bar(message);
    }
}

fn tick_aim(host: &dyn ClientHost, player: &Player) {
    let wrench = player.holds(WRENCH);
    let hangs = |id: &str| packages::is_package(id) || id == crate::frogport_hooks::ID;
    let active = wrench || player.main.as_deref().is_some_and(hangs);
    let nearest = match host.crosshair_target() {
        Some(CrosshairTarget::Block { hit, .. }) => chains::length(minus(hit.point, player.eye)),
        Some(CrosshairTarget::Entity { entity, .. }) => {
            entity.position(host).map_or(player.range(), |at| chains::length(minus(at, player.eye)))
        }
        _ => player.range(),
    };
    let Ok(mut st) = state().lock() else { return };
    let Chains { all, ui, .. } = &mut st.chains;
    let wheels = !(wrench && player.sneaks);
    ui.aim = active.then(|| chains::aim(all, player.eye, player.end(), nearest, wheels)).flatten();
    ui.dot = !wrench;
}

fn tick_ride(host: &mut dyn ClientHost, player: &Player) {
    if host.is_paused() {
        return;
    }
    let who = player.who.entity();
    let (Some(at), Some([low, high]), Some(motion)) = (who.position(host), who.bounding_box(host), who.velocity(host))
    else {
        return;
    };
    let top = plus(at, [0.0, high[1] - low[1] + 0.5, 0.0]);
    let motion = {
        let Ok(mut st) = state().lock() else { return };
        let st = &mut *st;
        let Chains { all, ui, asks, .. } = &mut st.chains;
        let Some(ride) = &mut ui.ride else { return };
        let stays = player.holds(WRENCH) && !player.sneaks;
        let rpm = |pos: Pos| st.kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        match stays.then(|| ride.tick(all, rpm, player.look, top)).flatten() {
            Some(pull) => {
                if ride.age % 10 == 0 {
                    asks.push(Ask::Ride { player: player.who.uuid() });
                }
                Some(plus(scale(motion, 0.75), scale(pull, 0.25)))
            }
            None => {
                ui.ride = None;
                None
            }
        }
    };
    match motion {
        Some(motion) => host.set_local_player_velocity(motion),
        None => play(host, &SoundPlay::ui("minecraft:block.chain.hit").with_pitch(0.75).with_volume(0.35)),
    }
}

// ---------------------------------------------------------------------------------------------
// Server
// ---------------------------------------------------------------------------------------------

/// `useItemOn`: what the block itself does with an item, on either side.
pub fn takes_click(state: &str, held: Option<&str>) -> bool {
    state.split('[').next() == Some(ID) && held == Some(CHAIN)
}

pub const CLICKED: InteractionResult = InteractionResult::Consume;

/// `getStateForPlacement`: not beside another one.
pub fn refuses(host: &mut dyn ServerHost, event: &EntityPlaceEvent) -> bool {
    let ours = |s: String| s.split('[').next() == Some(ID);
    if !host.block_state_string(event.state).is_some_and(ours) {
        return false;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    let beside = (-1..=1).flat_map(|x| (-1..=1).map(move |z| [x, 0, z])).filter(|o| *o != [0; 3]);
    let Ok(st) = state().lock() else { return false };
    beside.into_iter().any(|o| st.chains.all.contains_key(&add(pos, o)))
}

/// A player breaks a conveyor: in creative its chains are gone.
pub fn breaking(host: &dyn ServerHost, pos: Pos) {
    let creative = host.players().acting_player().and_then(|p| p.is_creative(host));
    if creative == Some(true)
        && let Ok(mut st) = state().lock()
        && st.chains.all.contains_key(&pos)
    {
        st.chains.keep_chains.insert(pos);
    }
}

/// `onSneakWrenched`: the chains go to the player.
pub fn wrenched(host: &mut dyn ServerHost, pos: Pos, player: u128) {
    let cost = {
        let Ok(mut st) = state().lock() else { return };
        let Some(it) = st.chains.all.get(&pos) else { return };
        let cost = it.connections.iter().map(|c| chain_cost(*c)).sum();
        st.chains.keep_chains.insert(pos);
        cost
    };
    give_chains(host, player, cost);
}

fn give_chains(host: &mut dyn ServerHost, player: u128, count: u32) {
    let Some(who) = host.player(player).filter(|p| p.is_creative(host) != Some(true)) else { return };
    let mut left = count;
    while left > 0 {
        let some = left.min(64);
        if let Some(stack) = crate::make_stack(host, CHAIN, some) {
            let _ = who.give_stack(host, stack);
        }
        left -= some;
    }
}

fn hand(host: &dyn Host, player: PlayerRef) -> Option<(u32, Option<ItemStack>)> {
    let slot = player.selected_slot(host)? as u32;
    let slots = player.inventory_slots(host)?;
    Some((slot, slots.into_iter().find(|(s, i)| *s == slot && i.count() > 0).map(|(_, i)| i)))
}

/// Does what the clients asked for, and lets fall what came loose.
pub fn answer(host: &mut dyn ServerHost, level: LevelRef) {
    let asks = match state().lock() {
        Ok(mut st) => std::mem::take(&mut st.chains.asks),
        Err(_) => return,
    };
    for ask in asks {
        let _ = answer_one(host, level, ask);
    }
    let (fallen, links) = match state().lock() {
        Ok(mut st) => (std::mem::take(&mut st.chains.fallen), std::mem::take(&mut st.chains.links)),
        Err(_) => return,
    };
    for (at, package) in fallen {
        package_entity::drop_at(at, package);
    }
    for [x, y, z] in links {
        if let Some(stack) = crate::make_stack(host, CHAIN, 1) {
            let _ = level.spawn_item(host, x, y, z, stack, 10);
        }
    }
}

fn answer_one(host: &mut dyn ServerHost, level: LevelRef, ask: Ask) -> Option<()> {
    match ask {
        Ask::Connect { from, to, player, connect } => {
            let who = host.player(player)?;
            let cost = chain_cost(sub(to, from));
            if connect {
                {
                    let st = state().lock().ok()?;
                    let room = |p: &Pos| st.chains.all.get(p).is_some_and(|c| c.connections.len() < MAX_CONNECTIONS);
                    if chains::check_connection(from, to).is_err() || !room(&from) || !room(&to) {
                        return None;
                    }
                }
                if who.is_creative(host) != Some(true) && !pay(host, who, cost) {
                    return None;
                }
                chains::connect(&mut state().lock().ok()?.chains.all, from, to);
            } else {
                {
                    let mut st = state().lock().ok()?;
                    let it = st.chains.all.get(&from)?;
                    let offset = sub(to, from);
                    if !it.connections.contains(&offset) {
                        return None;
                    }
                    let burst = chains::points(from, offset, crumbs(offset), it.reversed);
                    st.chains.burst.extend(burst);
                    let fallen = chains::disconnect(&mut st.chains.all, from, to);
                    st.chains.fall(fallen);
                }
                give_chains(host, player, cost);
                let at = who.entity().position(host)?;
                let _ = level.play_sound(host, "minecraft:block.chain.break", at, SoundSource::Blocks, 1.0, 1.0);
            }
        }
        Ask::Hang { aim, player } => {
            let who = host.player(player)?;
            let (slot, held) = hand(host, who)?;
            let held = held.filter(|s| resolve_item_id(host, s.item()).is_some_and(|id| packages::is_package(&id)))?;
            let mut one = to_stack(host, &held)?;
            one.count = 1;
            let address = packages::address(host, &held).unwrap_or_default();
            {
                let mut st = state().lock().ok()?;
                let all = &mut st.chains.all;
                if !chains::has_room(all, aim.conveyor, aim.connection)
                    || chains::insert(all, aim.conveyor, aim.connection, Package::new(aim.at, one, address)).is_some()
                {
                    return None;
                }
            }
            if who.is_creative(host) != Some(true) {
                let left = if held.count() > 1 { held.shrink(1) } else { None };
                let _ = who.set_inventory_slot(host, slot, left);
            }
        }
        Ask::Take { conveyor, connection, at, player } => {
            let who = host.player(player)?;
            let package = chains::take(&mut state().lock().ok()?.chains.all, conveyor, connection, at)?;
            let stack = to_item(&package)?;
            match hand(host, who)? {
                (slot, None) => {
                    let _ = who.set_inventory_slot(host, slot, Some(stack));
                }
                _ => {
                    let _ = who.give_stack(host, stack);
                }
            }
        }
        Ask::Ride { player } => {
            host.player(player)?.entity().reset_fall_distance(host);
        }
    }
    Some(())
}

/// `getChainsFromInventory`: the hand comes last, but for the off hand.
fn pay(host: &mut dyn ServerHost, who: PlayerRef, cost: u32) -> bool {
    let mut chains = carried(host, who);
    if count(&chains) < cost {
        return false;
    }
    let selected = who.selected_slot(host).map(|s| s as u32);
    chains.sort_by_key(|(slot, _)| (*slot == 40, Some(*slot) == selected, *slot));
    let mut left = cost;
    for (slot, stack) in chains {
        if left == 0 {
            break;
        }
        let some = left.min(stack.count());
        left -= some;
        let rest = if some < stack.count() { stack.shrink(some) } else { None };
        let _ = who.set_inventory_slot(host, slot, rest);
    }
    true
}

pub fn tick(host: &dyn ServerHost, level: LevelRef, st: &mut CreateState) {
    if st.chains.all.is_empty() {
        return;
    }
    let every: Vec<Pos> = st.chains.all.keys().copied().collect();
    for pos in every {
        let rpm = st.kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        chains::tick(&mut st.chains.all, pos, rpm, &mut st.storage.frogports);
    }
    // Chains to conveyors that went while their chunk was away.
    if st.tick_counter % 20 == 0 {
        let gone = |to: Pos| block_string(host, level, to).is_some_and(|s| s.split('[').next() != Some(ID));
        let lost: BTreeMap<Pos, Pos> = st
            .chains
            .all
            .iter()
            .flat_map(|(&pos, it)| it.connections.iter().map(move |c| (pos, add(pos, *c))))
            .filter(|(_, to)| !st.chains.all.contains_key(to) && gone(*to))
            .collect();
        for (from, to) in lost {
            let fallen = chains::disconnect(&mut st.chains.all, from, to);
            st.chains.fall(fallen);
        }
    }
    join(st);
}

/// Tells the kinetic network which conveyors turn together.
pub fn join(st: &mut CreateState) {
    for (&pos, it) in &st.chains.all {
        let mut links = it.connections.iter().copied();
        st.kinetics.set_links(pos, std::array::from_fn(|_| links.next()));
    }
}

/// Puts back what was saved. A chain counts from both of its ends.
pub fn restore(st: &mut CreateState, pos: Pos, saved: Conveyor<Stack<ItemStack>>) {
    for c in &saved.connections {
        if let Some(other) = st.chains.all.get_mut(&add(pos, *c)) {
            other.connections.insert(chains::back(*c));
        }
    }
    st.chains.all.insert(pos, saved);
    join(st);
}
