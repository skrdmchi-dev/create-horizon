//! Horizon side of Factory Gauges: `FactoryPanelBlock`, `FactoryPanelBlockItem`,
//! `FactoryPanelBehaviour` and `FactoryPanelConnectionHandler` from Create 6.0.10.
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mod_api::*;

use crate::belt_hooks::{block_string, to_stack};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::gauge_screen::Ui;
use crate::gauges::{self, At, Block, Connection, Gauge, Gauges, LAZY_TICKS, Promises, Slot};
use crate::recipes::HeldItem;
use crate::redstone::redstone;
use crate::stock::Summary;
use crate::stock_hooks::{self, Face, Layout, colored, hand_stack, network_of, tell};
use crate::tunnels::add;
use crate::{CreateState, resolve_item_id, state};

pub const ID: &str = "create:factory_gauge";
const WRENCH: &str = "create:wrench";
/// `isTooBusyFor(RESTOCK)`
const BUSY: usize = 10;
const GREEN: &str = "green";

pub enum Ask {
    /// A short click on a gauge that has an item.
    Short { at: At, player: u128 },
    /// `setValueSettings`
    Amount { at: At, count: u32, up_to: bool },
    /// `FactoryPanelSetItemMenu.saveData`
    SetItem { at: At, item: Option<ItemStack>, player: u128 },
    /// `FactoryPanelConnectionPacket`
    Connect { to: At, input: At },
    Link { to: At, link: Pos, side: Slot },
    Relocate { from: At, to: At, player: u128 },
    /// `FactoryPanelConfigurationPacket`
    Configure { at: At, settings: Settings },
}

#[derive(Default)]
pub struct Settings {
    pub address: String,
    pub inputs: Vec<(At, u32)>,
    pub craft: Vec<Option<ItemStack>>,
    pub output: u32,
    pub expiry: i32,
    pub remove: Option<At>,
    pub clear_promises: bool,
    pub reset: bool,
    pub redstone_reset: bool,
}

/// What the player at this computer does with gauges.
#[derive(Default)]
pub struct Client {
    pub ui: Option<Ui>,
    /// The gauge whose value box is being clicked, or was.
    pub held: Option<At>,
    /// The same once the click turned out to be a short one.
    pub short: Option<At>,
    /// `connectingFrom`
    connecting: Option<At>,
    relocating: bool,
    /// `validRelocationTarget`
    spot: Option<At>,
    /// Boxes to outline: their colour and how thick.
    pub frames: Vec<([f64; 6], u32, f64)>,
}

#[derive(Default)]
pub struct Gauging {
    pub all: Gauges<ItemStack>,
    /// What is on its way into each network: `LogisticsNetwork.panelPromises`.
    pub promises: HashMap<u128, Promises<ItemStack>>,
    /// What each Packager had when it last counted: `availableItems`.
    seen: HashMap<Pos, Summary<ItemStack>>,
    /// Gauges just placed: where the player aimed and their network.
    placed: Vec<(Pos, Option<[f64; 3]>, Option<u128>)>,
    /// Which panels each block's outline shows.
    shapes: HashMap<Pos, [bool; 4]>,
    /// Whether each connected link was last told that there is enough.
    told: HashMap<Pos, bool>,
    pub asks: Vec<Ask>,
    pub client: Client,
}

type Sounds = Vec<(Pos, &'static str, f32, f32)>;

// ---------------------------------------------------------------------------------------------
// The block
// ---------------------------------------------------------------------------------------------

pub fn layout(id: &str, prop: impl Fn(&str) -> Option<String>) -> Option<Layout> {
    if id.split('[').next() != Some(ID) {
        return None;
    }
    let face = match prop("face")?.as_str() {
        "floor" => Face::Floor,
        "ceiling" => Face::Ceiling,
        _ => Face::Wall,
    };
    Some(Layout { face, facing: crate::dir_from_str(&prop("facing")?) })
}

pub fn layout_of(state: &str) -> Option<Layout> {
    layout(state, |key| crate::gearshifts::prop(state, key).map(str::to_owned))
}

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, now: Option<Layout>) {
    let all = &mut st.gauges.all;
    match now {
        Some(layout) => all.0.entry(pos).or_insert_with(|| Block::new(layout)).layout = layout,
        None => {
            let Some(block) = all.0.get(&pos) else { return };
            let count = block.active().count() as u32;
            for slot in Slot::ALL {
                all.remove(At { pos, slot });
            }
            all.0.remove(&pos);
            st.gauges.shapes.remove(&pos);
            if count > 1 {
                st.dropped_items.push((pos, HeldItem::new(ID, count - 1)));
            }
        }
    }
}

/// Where a gauge that is placed ends up: `getStateForPlacement`.
pub fn placement(looks: [Dir; 6], horizontal: Dir, clicked: Dir, holds: impl Fn(Dir) -> bool) -> Option<Layout> {
    let against = [clicked.opposite()].into_iter().chain(looks).find(|d| holds(*d))?;
    Some(match against {
        Dir::Up => Layout { face: Face::Ceiling, facing: horizontal },
        Dir::Down => Layout { face: Face::Floor, facing: horizontal.opposite() },
        side => Layout { face: Face::Wall, facing: side.opposite() },
    })
}

struct GaugePart;

impl GaugePart {
    /// `canAttachLenient`
    fn holds(level: &dyn LevelHost, pos: Pos, layout: Layout) -> bool {
        let at = add(pos, layout.connected().opposite().vector());
        level.collision_shape(at).is_none_or(|boxes| !boxes.is_empty())
    }
}

impl BlockPart for GaugePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::CanSurvive), Some(HookId::UpdateShape)]
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let layout = layout_of(&level.state_string(event.state)?)?;
        Some(Self::holds(level, [event.pos.x, event.pos.y, event.pos.z], layout))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let layout = layout_of(&level.state_string(event.state)?)?;
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let loose = crate::dir_from_api(event.direction) == layout.connected().opposite()
            && !Self::holds(&*level, pos, layout);
        loose.then(|| level.block_state_id("minecraft:air"))?
    }
}

/// Only holds the outline of its panels.
struct Panels;

#[horizon_mod]
impl BlockPart for Panels {}

#[horizon_mod]
impl BlockEntityPart for Panels {}

pub fn register(registrar: &mut dyn Registrar) {
    let key = registrar.block_key(ID);
    registrar.block_part(key, GaugePart);
    let kind = registrar.declare_block_entity_type("factory_panel", vec![ID.to_owned()]);
    if let Err(error) = registrar.attach_block_entity_part(&kind, "create_factory_panel", Arc::new(Panels)) {
        eprintln!("[create] gauges keep the outline of a whole block: {error:?}");
    }
}

/// `FactoryPanelBlockItem.place`: true when the gauge has no network yet, and so can't stand.
pub fn block_placed(host: &mut dyn ServerHost, event: &EntityPlaceEvent) -> bool {
    if !host.block_state_string(event.state).is_some_and(|s| layout_of(&s).is_some()) {
        return false;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    let Some(placer) = event.placer else { return false };
    let Some(player) = placer.uuid(host).and_then(|id| host.player(id)) else { return false };
    let held = hand_stack(&*host, player).map(|(_, s)| s);
    let Some(freq) = held.and_then(|s| network_of(&*host, &s)) else {
        refuse_untuned(host, pos, player.uuid());
        return true;
    };
    let aim = placer.pick(&*host, REACH).filter(|h| !h.miss).map(|h| h.location);
    if let Ok(mut st) = state().lock() {
        st.gauges.placed.push((pos, aim, Some(freq)));
    }
    tell(host, player.uuid(), "logistically_linked.connected", "Connected to existing network successfully", "white");
    false
}

/// `BLOCK_INTERACTION_RANGE + 1`
const REACH: f64 = 5.5;

fn refuse_untuned(host: &mut dyn ServerHost, pos: Pos, player: u128) {
    let level = host.player(player).and_then(|p| p.entity().level(&*host));
    if let Some(level) = level {
        let _ = level.play_sound(host, "create:deny", middle(pos), SoundSource::Blocks, 1.0, 1.0);
    }
    tell(host, player, "factory_panel.tune_before_placing", "Tune to a stock link before placing", "white");
}

fn add_panel(gauges: &mut Gauging, at: At, freq: u128) -> bool {
    let Some(block) = gauges.all.0.get_mut(&at.pos) else { return false };
    let place = &mut block.panels[at.slot as usize];
    if place.is_some() {
        return false;
    }
    *place = Some(Gauge::new(freq));
    true
}

/// A player breaks the block at `pos`: with more than one gauge, only the one aimed at goes.
pub fn breaking(host: &mut dyn ServerHost, pos: Pos) -> bool {
    let Some(player) = host.players().acting_player() else { return false };
    let Some(point) = player.entity().pick(&*host, REACH).filter(|h| !h.miss).map(|h| h.location) else { return false };
    {
        let Ok(mut st) = state().lock() else { return false };
        let Some(block) = st.gauges.all.0.get(&pos).filter(|b| b.active().count() > 1) else { return false };
        let slot = gauges::targeted(block.layout, local(pos, point));
        if st.gauges.all.remove(At { pos, slot }).0.is_none() {
            return false;
        }
        if player.is_creative(&*host) != Some(true) {
            st.dropped_items.push((pos, HeldItem::new(ID, 1)));
        }
    }
    if let Some(level) = player.entity().level(&*host) {
        let _ = level.play_sound(host, "minecraft:block.copper.break", middle(pos), SoundSource::Blocks, 1.0, 0.8);
    }
    true
}

fn local(pos: Pos, point: [f64; 3]) -> [f64; 3] {
    std::array::from_fn(|i| point[i] - f64::from(pos[i]))
}

fn middle(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// `onShortInteract` of a gauge without an item, at once.
    Short(At),
    /// The value box of one with an item: the client tells a short click from holding.
    Hold(At),
    Add(At),
    Untuned,
    Dismantle(At),
    /// `useItemOn` takes every other click.
    Swallow,
}

/// What a click on the block at `pos` does to a gauge, if anything.
pub fn classify(
    host: &dyn Host,
    pos: Pos,
    held: Option<&str>,
    stack: Option<&ItemStack>,
    sneaking: bool,
    face: Option<Dir>,
    point: [f64; 3],
) -> Option<Click> {
    let st = state().lock().ok()?;
    let gauges = &st.gauges.all;
    let tuned = || stack.is_some_and(|s| network_of(host, s).is_some());
    let holds_gauge = held == Some(ID);
    let Some(block) = gauges.0.get(&pos) else {
        // `canBeReplaced`: a gauge joins the block in front of the clicked one.
        let pos = add(pos, face.filter(|_| holds_gauge)?.vector());
        let slot = gauges::targeted(gauges.0.get(&pos)?.layout, local(pos, point));
        let at = At { pos, slot };
        return (tuned() && gauges.get(at).is_none()).then_some(Click::Add(at));
    };
    let slot = gauges::targeted(block.layout, local(pos, point));
    let at = At { pos, slot };
    let gauge = gauges.get(at);
    if sneaking {
        return match held {
            Some(WRENCH) => Some(Click::Dismantle(at)),
            Some(ID) if gauge.is_none() => Some(if tuned() { Click::Add(at) } else { Click::Untuned }),
            Some(_) => None,
            None => Some(Click::Swallow),
        };
    }
    if let Some(gauge) = gauge {
        let centre = gauges::center(block.layout, slot);
        let away: f64 = (0..3).map(|i| (local(pos, point)[i] - centre[i]).powi(2)).sum();
        if away.sqrt() < 0.25 {
            return Some(if gauge.filter.is_some() { Click::Hold(at) } else { Click::Short(at) });
        }
    }
    Some(match holds_gauge {
        true if !tuned() => Click::Untuned,
        true => Click::Add(at),
        false => Click::Swallow,
    })
}

pub fn click_client(host: &mut dyn ClientHost, click: Click, held: Option<&str>) {
    match click {
        Click::Short(at) => short_client(host, at, held),
        Click::Hold(at) => {
            if let Ok(mut st) = state().lock() {
                st.gauges.client.held = Some(at);
                st.value_ui.filter_hold.get_or_insert((at.pos, 0));
            }
        }
        _ => {}
    }
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, click: Click, player: u128) {
    match click {
        Click::Hold(_) | Click::Swallow => {}
        Click::Short(at) => short_server(host, level, at, player),
        Click::Untuned => {
            let pos = host.player(player).and_then(|p| p.entity().position(&*host));
            refuse_untuned(host, pos.map_or([0; 3], |p| p.map(|v| v.floor() as i32)), player);
        }
        Click::Add(at) => {
            let Some(who) = host.player(player) else { return };
            let Some((slot, mut stack)) = hand_stack(&*host, who) else { return };
            let Some(freq) = network_of(&*host, &stack) else { return };
            if !state().lock().is_ok_and(|mut st| add_panel(&mut st.gauges, at, freq)) {
                return;
            }
            tell(host, player, "logistically_linked.connected", "Connected to existing network successfully", "white");
            for pitch in [0.8, 1.0] {
                let sound = "minecraft:block.copper.place";
                let _ = level.play_sound(host, sound, middle(at.pos), SoundSource::Blocks, 1.0, pitch);
            }
            if who.is_creative(&*host) != Some(true) {
                let left = stack.count() - 1;
                let stack = (left > 0 && stack.set_count(left).is_ok()).then_some(stack);
                let _ = who.set_inventory_slot(host, slot, stack);
            }
        }
        Click::Dismantle(at) => {
            let left = {
                let Ok(mut st) = state().lock() else { return };
                if st.gauges.all.remove(at).0.is_none() {
                    return;
                }
                st.gauges.all.0.get(&at.pos).map_or(0, |b| b.active().count())
            };
            if let Some(who) = host.player(player).filter(|p| p.is_creative(&*host) != Some(true))
                && let Some(stack) = crate::make_stack(&*host, ID, 1)
            {
                let _ = who.give_stack(host, stack);
            }
            if left > 0 {
                let sound = "minecraft:block.copper.break";
                let _ = level.play_sound(host, sound, middle(at.pos), SoundSource::Blocks, 1.0, 0.8);
            } else {
                let _ = level.destroy_block(host, at.pos, false, None, true);
            }
            for sound in ["minecraft:entity.item.pickup", "minecraft:block.netherite_block.hit"] {
                let _ = level.play_sound(host, sound, middle(at.pos), SoundSource::Blocks, 0.25, 0.75);
            }
        }
    }
}

/// Whether the wrench turns the arrows of the gauge instead of anything else.
fn turns_arrows(gauge: &Gauge<ItemStack>, held: Option<&str>) -> bool {
    held == Some(WRENCH) && !(gauge.targeting.is_empty() && gauge.links.is_empty())
}

/// `onShortInteract` on the server.
fn short_server(host: &mut dyn ServerHost, level: LevelRef, at: At, player: u128) {
    let held = host.player(player).and_then(|p| hand_stack(&*host, p)).map(|(_, s)| s);
    let id = held.as_ref().and_then(|s| resolve_item_id(&*host, s.item()));
    let (freq, allowed, turns, empty) = {
        let Ok(st) = state().lock() else { return };
        let Some(gauge) = st.gauges.all.get(at) else { return };
        let allowed = st.stock.may_interact(gauge.network, player);
        (gauge.network, allowed, turns_arrows(gauge, id.as_deref()), gauge.filter.is_none())
    };
    if !allowed {
        tell(host, player, "logistically_linked.protected", "Logistics Network is Protected", "red");
    } else if turns {
        let bend = state().lock().ok().and_then(|mut st| st.gauges.all.cycle_bend(at));
        if let Some(bend) = bend {
            let boxes: String = (0..4).map(|i| if i == bend { '\u{25A0}' } else { '\u{25A1}' }).collect();
            let text = Text::translate_with_fallback(
                "create.factory_panel.cycled_arrow_path".to_owned(),
                "Cycled arrow pathing mode %1$s",
                vec![Text::literal(boxes)],
            );
            if let Some(player) = host.player(player) {
                let _ = player.action_bar(host, text);
            }
        }
    } else if empty {
        if let Some(held) = held {
            set_item(host, level, at, Some(held), player);
        }
    } else if id.as_deref().is_some_and(stock_hooks::is_linked_item) {
        stock_hooks::tune(host, player, freq);
    }
}

/// `setFilter`
fn set_item(host: &mut dyn ServerHost, level: LevelRef, at: At, item: Option<ItemStack>, player: u128) {
    let id = item.as_ref().and_then(|s| resolve_item_id(&*host, s.item()));
    if matches!(id.as_deref(), Some("create:filter" | "create:attribute_filter" | "create:package_filter")) {
        tell(host, player, "logistics.filter.invalid_item", "Cannot use this item here.", "white");
        let _ = level.play_sound(host, "create:deny", middle(at.pos), SoundSource::Blocks, 1.0, 1.0);
        return;
    }
    let item = item.and_then(|s| to_stack(&*host, &s)).filter(|s| s.count > 0).map(|s| s.payload);
    if let Ok(mut st) = state().lock()
        && let Some(gauge) = st.gauges.all.get_mut(at)
    {
        gauge.filter = item;
    }
    let sound = "minecraft:entity.item_frame.add_item";
    let _ = level.play_sound(host, sound, middle(at.pos), SoundSource::Blocks, 0.25, 0.1);
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

/// Does what the clients asked for.
pub fn answer(host: &mut dyn ServerHost, level: LevelRef) {
    let asks = match state().lock() {
        Ok(mut st) => std::mem::take(&mut st.gauges.asks),
        Err(_) => return,
    };
    for ask in asks {
        match ask {
            Ask::Short { at, player } => short_server(host, level, at, player),
            Ask::SetItem { at, item, player } => set_item(host, level, at, item, player),
            Ask::Relocate { from, to, player } => relocate(host, level, from, to, player),
            Ask::Amount { at, count, up_to } => {
                let changed = state().lock().is_ok_and(|mut st| {
                    let Some(gauge) = st.gauges.all.get_mut(at) else { return false };
                    if (gauge.count, gauge.up_to) == (count, up_to) {
                        return false;
                    }
                    (gauge.count, gauge.up_to) = (count, up_to);
                    gauge.hurry();
                    true
                });
                if changed {
                    // `playFeedbackSound`
                    for (name, volume, pitch) in [
                        ("minecraft:entity.item_frame.add_item", 0.25, 2.0),
                        ("minecraft:block.note_block.hat", 0.03, 1.125),
                    ] {
                        let _ = level.play_sound(host, name, middle(at.pos), SoundSource::Blocks, volume, pitch);
                    }
                }
            }
            Ask::Connect { to, input } => {
                if let Ok(mut st) = state().lock() {
                    st.gauges.all.connect(to, input);
                }
            }
            Ask::Link { to, link, side } => {
                if let Ok(mut st) = state().lock()
                    && let Some(gauge) = st.gauges.all.get_mut(to)
                {
                    gauge.links.insert(link, (side, Connection::new(1, -1)));
                }
            }
            Ask::Configure { at, settings } => configure(at, settings),
        }
    }
}

fn configure(at: At, settings: Settings) {
    let Ok(mut st) = state().lock() else { return };
    let all = &mut st.gauges.all;
    if settings.reset {
        all.disconnect_all(at);
        if let Some(gauge) = all.get_mut(at) {
            gauge.reset();
        }
        return;
    }
    let Some(gauge) = all.get_mut(at) else { return };
    gauge.address = settings.address;
    gauge.output = settings.output;
    gauge.expiry = settings.expiry;
    gauge.arrangement = settings.craft;
    if settings.redstone_reset {
        gauge.links.clear();
        return;
    }
    for (input, amount) in settings.inputs {
        if let Some(connection) = gauge.inputs.get_mut(&input) {
            connection.amount = amount;
        }
    }
    gauge.force_clear |= settings.clear_promises;
    if let Some(input) = settings.remove {
        all.disconnect(at, input);
    }
}

/// `moveTo`
fn relocate(host: &mut dyn ServerHost, level: LevelRef, from: At, to: At, player: u128) {
    let there = block_string(host, level, to.pos);
    let Some(ours) = block_string(host, level, from.pos).filter(|s| layout_of(s).is_some()) else { return };
    let empty = there.as_deref().is_some_and(|s| s.split('[').next().is_some_and(|id| id.ends_with("air")));
    if !empty && there.as_deref() != Some(&ours) {
        return;
    }
    if !state().lock().is_ok_and(|st| st.gauges.all.may_move(from, to.pos)) {
        return;
    }
    if empty {
        crate::belt_hooks::set_state(host, level, to.pos, &ours);
    }
    let moved = state().lock().is_ok_and(|mut st| {
        set_state(&mut st, to.pos, layout_of(&ours));
        st.gauges.all.relocate(from, to)
    });
    if moved {
        tell(host, player, "factory_panel.relocated", "Gauge moved to new position", GREEN);
        let sound = "minecraft:block.copper.break";
        let _ = level.play_sound(host, sound, middle(to.pos), SoundSource::Blocks, 1.0, 1.0);
    }
}

/// `submitNewArrivals`: a Packager counted what it can reach. What is new keeps promises.
pub fn counted(st: &mut CreateState, pos: Pos, now: &Summary<ItemStack>) {
    let CreateState { gauges, stock, .. } = st;
    if gauges.all.0.is_empty() && gauges.promises.is_empty() {
        gauges.seen.clear();
        return;
    }
    let Some(before) = gauges.seen.insert(pos, now.clone()) else { return };
    if before.entries == now.entries {
        return;
    }
    let new: Vec<_> = now
        .entries
        .iter()
        .filter_map(|e| Some((&e.payload, e.count.checked_sub(before.count_of(&e.payload)).filter(|n| *n > 0)?)))
        .collect();
    let mut networks = HashSet::new();
    for d in Dir::ALL {
        let at = add(pos, d.vector());
        if let Some(block) = gauges.all.0.get_mut(&at).filter(|b| b.restocker && b.layout.connected() == d) {
            for gauge in block.panels.iter_mut().flatten() {
                new.iter().for_each(|(item, n)| gauge.promises.arrived(item, *n));
            }
        }
        networks.extend(stock.links.get(&at).filter(|l| l.layout.connected() == d).map(|l| l.freq));
    }
    for freq in networks {
        if let Some(promises) = gauges.promises.get_mut(&freq) {
            new.iter().for_each(|(item, n)| promises.arrived(item, *n));
        }
    }
}

#[derive(Default)]
pub struct Writes {
    sounds: Sounds,
    /// Blocks without a gauge.
    empty: Vec<Pos>,
    outlines: Vec<(Pos, [bool; 4], Vec<[f64; 6]>)>,
    /// Links that a gauge powers or no longer does.
    links: Vec<Pos>,
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    for promises in st.gauges.promises.values_mut() {
        promises.tick();
    }
    st.gauges.promises.retain(|_, p| !p.0.is_empty());
    if st.gauges.all.0.is_empty() && st.gauges.told.is_empty() {
        return;
    }
    crate::ensure_item_cache(&*host, st);
    for (pos, aim, freq) in std::mem::take(&mut st.gauges.placed) {
        let Some(layout) = st.gauges.all.0.get(&pos).map(|b| b.layout) else { continue };
        let slot = aim.map_or(Slot::BottomLeft, |aim| gauges::targeted(layout, local(pos, aim)));
        add_panel(&mut st.gauges, At { pos, slot }, freq.unwrap_or_else(stock_hooks::random_id));
    }
    let blocks: Vec<Pos> = st.gauges.all.0.keys().copied().collect();
    for pos in blocks {
        if level.block_state(&*host, pos).is_none() {
            continue;
        }
        let Some(block) = st.gauges.all.0.get_mut(&pos) else { continue };
        let packager = block.support(pos);
        block.lazy += 1;
        if block.lazy >= LAZY_TICKS {
            block.lazy = 0;
            block.restocker = st.storage.packagers.get(&packager).is_some_and(|p| !p.merges);
            if block.active().count() == 0 {
                writes.empty.push(pos);
                continue;
            }
        }
        let shown = std::array::from_fn(|i| block.panels[i].is_some());
        let boxes = || block.active().map(|(slot, _)| gauges::outline(block.layout, slot)).collect();
        if st.gauges.shapes.get(&pos) != Some(&shown) && shown.contains(&true) {
            writes.outlines.push((pos, shown, boxes()));
        }
        let slots: Vec<Slot> = block.active().map(|(slot, _)| slot).collect();
        // What the Packager it hangs on can reach, and where that is.
        let local = match block.restocker {
            true => Some(stock_hooks::available(host, level, st, packager)),
            false => None,
        };
        for slot in slots {
            tick_gauge(host, level, st, At { pos, slot }, local.as_ref(), &mut writes.sounds);
        }
    }
    // `notifyRedstoneOutputs`
    let Gauging { all, told, .. } = &mut st.gauges;
    let linked = all.0.values().flat_map(|b| b.panels.iter().flatten()).flat_map(|g| g.links.keys().copied());
    let now: HashMap<Pos, bool> =
        linked.collect::<HashSet<_>>().into_iter().filter_map(|p| Some((p, gauges::powers_link(all, p)?))).collect();
    for pos in now.keys().chain(told.keys()).copied().collect::<HashSet<_>>() {
        if now.get(&pos) != told.get(&pos) {
            redstone().set_gauge(pos, now.get(&pos) == Some(&true));
            writes.links.push(pos);
        }
    }
    *told = now;
}

type Reach = Option<(Summary<ItemStack>, Option<Pos>)>;

/// `FactoryPanelBehaviour.tick`
fn tick_gauge(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    at: At,
    local: Option<&Reach>,
    sounds: &mut Sounds,
) {
    let restocker = local.is_some();
    let Some(gauge) = st.gauges.all.get_mut(at) else { return };
    // `checkForRedstoneInput`
    let gone = |pos: Pos| {
        let id = level.block_state(&*host, pos).and_then(|s| host.block_state_string(s));
        id.is_some_and(|s| !supports(&s))
    };
    gauge.links.retain(|pos, _| !gone(*pos));
    let powered = {
        let links = &redstone().links;
        gauge.links.keys().any(|p| links.get(p).is_some_and(|l| l.receiver && l.received > 0))
    };
    if std::mem::replace(&mut gauge.powered, powered) != powered {
        gauge.timer = 1;
    }
    let (item, freq, waited) = (gauge.filter.clone(), gauge.network, gauge.waiting);
    let stack = item.as_ref().and_then(|i| host.max_stack_size(i.item())).unwrap_or(64);

    // `tickStorageMonitor`
    let waiting = match local {
        Some(reach) => reach.is_none(),
        None => stock_hooks::any_unloaded(&*host, level, st, freq),
    };
    if !restocker && waited && !waiting {
        st.stock.forget(freq);
    }
    let in_storage = match (&item, local) {
        (None, _) => 0,
        (Some(item), Some(reach)) => reach.as_ref().map_or(0, |r| r.0.count_of(item)),
        (Some(item), None) => stock_hooks::count_of(host, level, st, freq, item),
    };
    let Gauging { all, promises, .. } = &mut st.gauges;
    let Some(gauge) = all.get_mut(at) else { return };
    let mut promised = 0;
    if let Some(item) = &item {
        let (expiry, clear) = (gauge.expiry_ticks(), std::mem::take(&mut gauge.force_clear));
        if clear {
            gauge.hurry();
        }
        let queue = if restocker { Some(&mut gauge.promises) } else { promises.get_mut(&freq) };
        if let Some(queue) = queue {
            if clear {
                queue.force_clear(item);
            }
            promised = queue.total(item, expiry);
        }
    }
    let (confirm, _) = gauge.monitor(in_storage, promised, waiting, stack);
    if confirm {
        sounds.push((at.pos, "create:confirm", 0.075, 1.0));
        sounds.push((at.pos, "create:confirm_2", 0.125, 0.575));
    }
    gauge.tick_bulb();
    if !gauge.due(restocker) {
        return;
    }
    let mut flashes = Vec::new();
    match local {
        Some(reach) => {
            if let (Some((_, Some(inventory))), Some(item)) = (reach, item) {
                restock(host, level, st, at, (item, stack), *inventory, &mut flashes);
            }
        }
        None => request(host, level, st, at, stack, &mut flashes),
    }
    stock_hooks::flash(st, flashes, sounds);
}

/// `sendEffect`
fn effect(st: &mut CreateState, at: At, from: Option<At>, success: bool) {
    if let Some(gauge) = st.gauges.all.get_mut(at) {
        gauge.bulb = [1.0; 2];
        if let Some(connection) = from.and_then(|f| gauge.inputs.get_mut(&f)) {
            connection.success = success;
        }
    }
}

/// `tryRestock`
fn restock(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    at: At,
    (item, maximum): (ItemStack, u32),
    inventory: Pos,
    flashes: &mut Vec<Pos>,
) {
    let Some(gauge) = st.gauges.all.get(at) else { return };
    let (freq, address) = (gauge.network, gauge.address.clone());
    let available = stock_hooks::elsewhere(host, level, st, freq, &item, inventory);
    effect(st, at, None, available > 0);
    let count = st.gauges.all.get(at).map_or(0, |g| g.restock_amount(maximum, available));
    if available == 0 {
        return;
    }
    let order = Stack { payload: item, count, maximum };
    let plan = stock_hooks::plan(host, level, st, freq, (&[order.clone()], &[]), &address, Some(inventory), BUSY);
    let Some(plan) = plan else { return };
    stock_hooks::send(host, level, st, plan, flashes);
    if let Some(gauge) = st.gauges.all.get_mut(at) {
        gauge.promises.add(order);
    }
}

/// The rest of `tickRequests`.
fn request(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    at: At,
    stack: u32,
    flashes: &mut Vec<Pos>,
) {
    let Some(gauge) = st.gauges.all.get(at) else { return };
    let (freq, address, craft) = (gauge.network, gauge.address.clone(), gauge.arrangement.clone());
    let made = gauge.filter.clone().map(|payload| Stack { payload, count: gauge.output, maximum: stack });
    // What comes from each network, and through which connections.
    type Wanted = (ItemStack, u32, Vec<At>);
    let mut wanted: Vec<(u128, Vec<Wanted>)> = Vec::new();
    for (from, connection) in &gauge.inputs {
        let Some(source) = st.gauges.all.get(*from) else { return };
        let Some(item) = source.filter.clone() else {
            effect(st, at, None, false);
            return;
        };
        let index = wanted.iter().position(|w| w.0 == source.network).unwrap_or_else(|| {
            wanted.push((source.network, Vec::new()));
            wanted.len() - 1
        });
        let items = &mut wanted[index].1;
        match items.iter_mut().find(|w| w.0 == item) {
            Some(same) => {
                same.1 += connection.amount;
                same.2.push(*from);
            }
            None => items.push((item, connection.amount, vec![*from])),
        }
    }
    let mut failed = false;
    let mut orders = Vec::new();
    for (network, items) in wanted {
        let summary = stock_hooks::fresh_summary(host, level, st, network);
        let mut order = Vec::new();
        for (item, count, from) in items {
            let there = count > 0 && summary.count_of(&item) >= count;
            failed |= !there;
            from.into_iter().for_each(|f| effect(st, at, Some(f), there));
            let maximum = host.max_stack_size(item.item()).unwrap_or(64);
            order.push(Stack { payload: item, count, maximum });
        }
        orders.push((network, order));
    }
    if failed {
        return;
    }
    let crafts = if craft.is_empty() { Vec::new() } else { vec![crate::stock::Craft { pattern: craft, count: 1 }] };
    let mut plans = Vec::new();
    for (network, order) in orders {
        // A busy Packager stops them all.
        match stock_hooks::plan(host, level, st, network, (&order, &crafts), &address, None, BUSY) {
            Some(plan) => plans.push(plan),
            None => return,
        }
    }
    for plan in plans {
        stock_hooks::send(host, level, st, plan, flashes);
    }
    if let Some(made) = made.filter(|_| st.stock.networks.contains_key(&freq)) {
        st.gauges.promises.entry(freq).or_default().add(made);
    }
    crate::advancements::award(st, at.pos, "factory_gauge");
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for pos in writes.empty {
        crate::belt_hooks::set_state(host, level, pos, "minecraft:air");
    }
    for (pos, shown, boxes) in writes.outlines {
        // Players walk through it.
        let shapes = BlockEntityShapes::new(boxes, Vec::new());
        let Some(entity) = host.block_entity(level, pos) else { continue };
        match entity.set_shapes(host, Some(shapes)) {
            Ok(_) => {}
            Err(BlockEntityShapesError::Stale) => continue,
            Err(error) => eprintln!("[create] the gauges at {pos:?} have no outline of their own: {error:?}"),
        }
        if let Ok(mut st) = state().lock() {
            st.gauges.shapes.insert(pos, shown);
        }
    }
    for pos in writes.links {
        level.block_tick(host, pos);
    }
    for (pos, sound, volume, pitch) in writes.sounds {
        let _ = level.play_sound(host, sound, middle(pos), SoundSource::Blocks, volume, pitch);
    }
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// Blocks with a `FactoryPanelSupportBehaviour`.
fn supports(state: &str) -> bool {
    matches!(state.split('[').next(), Some("create:redstone_link" | "create:display_link"))
}

pub fn say(host: &mut dyn ClientHost, key: &str, plain: &str, args: Vec<Text>, color: &str) {
    let text = Text::translate_with_fallback(format!("create.factory_panel.{key}"), plain, args);
    let _ = host.show_action_bar(colored(text, color));
}

fn play(host: &dyn ClientHost, sound: &str, volume: f32, pitch: f32) {
    crate::stock_screen::play(host, sound, volume, pitch);
}

/// The block of gauges looked at, and the gauge whose value box is. Doesn't touch the state.
pub fn aimed_block(host: &dyn ClientHost) -> Option<(Pos, Option<Slot>)> {
    if host.is_key_down("key.keyboard.left.shift") {
        return None;
    }
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else { return None };
    let layout = layout_of(&host.block_state_string(state)?)?;
    let pos = [pos.x, pos.y, pos.z];
    let local = local(pos, hit.point);
    let slot = gauges::targeted(layout, local);
    let centre = gauges::center(layout, slot);
    let away: f64 = (0..3).map(|i| (local[i] - centre[i]).powi(2)).sum();
    Some((pos, (away.sqrt() < 0.25).then_some(slot)))
}

/// The gauge whose value box is looked at.
pub fn aimed(host: &dyn ClientHost) -> Option<At> {
    let (pos, slot) = aimed_block(host)?;
    let at = At { pos, slot: slot? };
    state().lock().ok()?.gauges.all.get(at).is_some().then_some(at)
}

/// `onShortInteract` on the client.
fn short_client(host: &mut dyn ClientHost, at: At, held: Option<&str>) {
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return };
    let mut message = None;
    {
        let Ok(mut st) = state().lock() else { return };
        // `getFrogAddress`
        let block = st.gauges.all.0.get(&at.pos).filter(|b| b.restocker);
        let above = block.map(|b| b.support(at.pos)).map(|[x, y, z]| [x, y + 1, z]);
        let frog = above.and_then(|pos| st.storage.frogports.0.get(&pos)).map(|p| p.filter.clone());
        let known = crate::clipboard::addresses(host, &st, frog.as_deref().filter(|f| !f.trim().is_empty()));
        let CreateState { gauges, stock, .. } = &mut *st;
        let Some(gauge) = gauges.all.get(at) else { return };
        if !stock.may_interact(gauge.network, player) || turns_arrows(gauge, held) {
            return;
        }
        if let Some(from) = gauges.client.connecting.take() {
            // `panelClicked`
            message = Some(match gauges.all.issue(from, at) {
                _ if from == at || gauges.all.get(from).is_none() => Err(None),
                Some(issue) => Err(Some(issue)),
                None => {
                    gauges.asks.push(Ask::Connect { to: from, input: at });
                    let name = |at| gauges.all.get(at).and_then(|g| g.filter.clone());
                    Ok((name(at), name(from)))
                }
            });
        } else if gauge.filter.is_none() {
            if held.is_none() {
                gauges.client.ui = Some(Ui::choose(at));
            }
        } else if !held.is_some_and(stock_hooks::is_linked_item) {
            gauges.client.ui = Ui::settings(&gauges.all, at, known);
        }
    }
    match message {
        Some(Ok((input, output))) => {
            let name = |item: Option<ItemStack>| Text::literal(item.map(|i| host.hover_name(&i).to_string()).unwrap_or_default());
            let names = vec![name(input), name(output)];
            say(host, "panels_connected", "Now using %1$s to create %2$s", names, GREEN);
            play(host, "minecraft:block.amethyst_block.place", 0.5, 0.5);
        }
        Some(Err(None)) => {
            let _ = host.show_action_bar(Text::literal(String::new()));
        }
        Some(Err(Some(issue))) => {
            let (key, plain) = issue.key();
            say(host, key, plain, Vec::new(), "red");
            play(host, "create:deny", 1.0, 1.0);
        }
        None => {}
    }
}

/// `startConnection` and `startRelocating`
pub fn start_connecting(client: &mut Client, from: At, relocating: bool) {
    client.connecting = Some(from);
    client.relocating = relocating;
    client.spot = None;
}

/// `FactoryPanelConnectionHandler.onRightClick`: whether the click is taken.
pub fn use_key(host: &mut dyn ClientHost) -> bool {
    if !state().lock().is_ok_and(|st| st.gauges.client.connecting.is_some()) {
        return false;
    }
    let Some(player) = host.local_player() else { return false };
    let sneaks = host.is_key_down("key.keyboard.left.shift");
    let aimed = match host.crosshair_target() {
        Some(CrosshairTarget::Block { pos, state, .. }) => {
            Some(([pos.x, pos.y, pos.z], host.block_state_string(state).unwrap_or_default()))
        }
        _ => None,
    };
    let Ok(mut st) = state().lock() else { return false };
    let Gauging { all, client, asks, .. } = &mut st.gauges;
    let Some(from) = client.connecting else { return false };
    if client.relocating {
        client.connecting = None;
        client.relocating = false;
        match client.spot.take().filter(|_| !sneaks) {
            Some(to) => asks.push(Ask::Relocate { from, to, player: player.uuid() }),
            None => {
                drop(st);
                say(host, "relocation_aborted", "Gauge relocation aborted", Vec::new(), "white");
            }
        }
        return true;
    }
    if let Some((pos, text)) = aimed.as_ref().filter(|(_, s)| supports(s)) {
        client.connecting = None;
        let facing = crate::gearshifts::prop(text, "facing").map_or(Dir::Up, crate::dir_from_str);
        if let Some(issue) = all.link_issue(from, *pos, facing) {
            drop(st);
            let (key, plain) = issue.key();
            say(host, key, plain, Vec::new(), "red");
            play(host, "create:deny", 1.0, 1.0);
            return true;
        }
        let side = all.0.get(&from.pos).map_or(Slot::BottomRight, |b| gauges::nearest_slot(b.layout, *pos, from));
        asks.push(Ask::Link { to: from, link: *pos, side });
        drop(st);
        let id = text.split('[').next().unwrap_or_default().replace(':', ".");
        let name = Text::translate(format!("block.{id}"), Vec::new());
        say(host, "link_connected", "Gauge connected to %1$s", vec![name], GREEN);
        play(host, "minecraft:block.amethyst_block.place", 0.5, 0.5);
        return true;
    }
    let missed = aimed.is_some_and(|(pos, _)| !all.0.contains_key(&pos));
    if !sneaks && !missed {
        return false;
    }
    client.connecting = None;
    drop(st);
    say(host, "connection_aborted", "Input connection aborted", Vec::new(), "white");
    true
}

/// `FactoryPanelConnectionHandler.clientTick` and `LogisticallyLinkedClientHandler.tickPanel`
pub fn client_tick(host: &mut dyn ClientHost) {
    crate::gauge_screen::client_tick(host);
    let held = host.local_held_stack(Hand::Main);
    let id = held.as_ref().and_then(|s| resolve_item_id(&*host, s.item()));
    let short = {
        let Ok(mut st) = state().lock() else { return };
        st.gauges.client.frames.clear();
        if st.gauges.all.0.is_empty() {
            st.gauges.client = Client::default();
            return;
        }
        st.gauges.client.short.take()
    };
    if let Some((at, player)) = short.and_then(|at| Some((at, host.local_player()?.uuid()))) {
        short_client(host, at, id.as_deref());
        if let Ok(mut st) = state().lock() {
            st.gauges.asks.push(Ask::Short { at, player });
        }
    }
    let Some(eye) = host.local_player().and_then(|p| p.entity().position(&*host)) else { return };
    let here = eye.map(|v| v.floor() as i32);
    let tuned = held.filter(|_| id.as_deref().is_some_and(stock_hooks::is_linked_item));
    let freq = tuned.and_then(|s| network_of(&*host, &s));
    let hit = match host.crosshair_target() {
        Some(CrosshairTarget::Block { hit, .. }) => Some(hit),
        _ => None,
    };
    let message = {
        let Ok(mut st) = state().lock() else { return };
        let ticks = st.tick_counter % 16;
        let CreateState { gauges, storage, .. } = &mut *st;
        let Gauging { all, client, .. } = gauges;
        if let Some(freq) = freq {
            let color = if ticks < 8 { 0x708DAD } else { 0x90ADCD };
            for (&pos, block) in all.0.iter().filter(|(p, _)| gauges::closer(**p, here, 64)) {
                for (slot, _) in block.active().filter(|(_, g)| g.network == freq) {
                    let b = gauges::frame(block.layout, At { pos, slot });
                    let by = 1.5 / 128.0;
                    let b = std::array::from_fn(|i| if i < 3 { b[i] + by } else { b[i] - by });
                    client.frames.push((b, color, 1.0 / 32.0));
                }
            }
        }
        let Some(from) = client.connecting else { return };
        let block = all.0.get(&from.pos).filter(|_| all.get(from).is_some() && gauges::closer(from.pos, here, 16));
        match block {
            None => {
                client.connecting = None;
                None
            }
            Some(block) => {
                let layout = block.layout;
                let color = if ticks > 8 { 0x38B764 } else { 0xA7F070 };
                client.frames.push((gauges::frame(layout, from), color, 1.0 / 16.0));
                client.spot = None;
                if let Some(hit) = hit.filter(|_| client.relocating) {
                    let point = std::array::from_fn(|i| hit.point[i] + f64::from(hit.face[i]) / 32.0);
                    let pos = point.map(|v: f64| v.floor() as i32);
                    let axis = layout.connected().axis() as usize;
                    let behind = add(pos, layout.connected().opposite().vector());
                    let stands = !host.block_collision(behind).is_empty() && !storage.packagers.contains_key(&behind);
                    if pos[axis] == from.pos[axis] && stands {
                        let to = At { pos, slot: gauges::targeted(layout, local(pos, point)) };
                        client.spot = Some(to);
                        client.frames.push((gauges::frame(layout, to), 0xEEEEEE, 1.0 / 16.0));
                    }
                }
                Some(client.relocating)
            }
        }
    };
    match message {
        None => {
            let _ = host.show_action_bar(Text::literal(String::new()));
        }
        Some(true) => {
            say(host, "click_to_relocate", "Click a spot to relocate this panel to...", Vec::new(), "white");
        }
        Some(false) => say(host, "click_second_panel", "Click a second gauge to connect...", Vec::new(), "white"),
    }
}

/// `getLabel`, `getTip` and `getAmountTip`
pub fn hover_tip(host: &dyn ClientHost) -> Option<Vec<String>> {
    let at = aimed(host)?;
    let words = |key: &str, plain: &str| crate::gauge_screen::words(host, key, plain);
    let st = state().lock().ok()?;
    let restocker = st.gauges.all.0.get(&at.pos)?.restocker;
    let gauge = st.gauges.all.get(at)?.clone();
    drop(st);
    let Some(item) = &gauge.filter else {
        let tip = words("logistics.filter.click_to_set", "Click with item to set");
        return Some(vec![words("factory_panel.new_factory_task", "New factory task"), tip]);
    };
    let mut label = host.hover_name(item).to_string();
    if !gauge.inputs.is_empty() && gauge.count == 0 {
        label = words("gui.factory_panel.no_target_amount_set", "Inactive: no target amount set");
    } else if gauge.missing_address(restocker) {
        label = words("gui.factory_panel.address_missing", "Inactive: missing a target address");
    } else if gauge.waiting {
        label = words("factory_panel.some_links_unloaded", "Some links are not loaded");
    } else if gauge.count != 0 && !gauge.inputs.is_empty() {
        if gauge.powered {
            label = format!("{label} {}", words("factory_panel.redstone_paused", "(Redstone Paused)"));
        } else if !gauge.satisfied {
            label = format!("{label} {}", words("factory_panel.in_progress", "(In Progress)"));
        }
    }
    let configure = words("factory_panel.click_to_configure", "Click to configure");
    Some(vec![label, configure, words("factory_panel.hold_to_set_amount", "Click and hold for target amount")])
}
