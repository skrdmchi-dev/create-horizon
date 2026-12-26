//! Horizon side of Stock Links and Stock Tickers: `LogisticallyLinkedBehaviour`,
//! `PackagerLinkBlock` and `StockTickerBlock` from Create 6.0.10.
use std::collections::HashMap;
use std::hash::{BuildHasher, RandomState};

use mod_api::{Compound, Host, ItemStack, LevelRef, ServerHost, SoundSource, Tag, Text};
use mod_api::text::TextStyle;

use crate::belt_hooks::block_string;
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::funnel_hooks::{Target, dir_to_api};
use crate::persistence::{child, get, put};
use crate::stock::{self, Craft, Source, Summary};
use crate::tunnels::add;
use crate::requester::{self, Order, Requester};
use crate::{CreateState, packager_hooks, resolve_item_id, state};

pub const LINK: &str = "create:stock_link";
pub const TICKER: &str = "create:stock_ticker";
/// How long `LogisticsManager.SUMMARIES` keeps what it counted.
const SUMMARY_TICKS: u64 = 20;
/// `WiFiParticle.lifetime`
pub const WIFI_FRAMES: usize = 16;
/// `isTooBusyFor(PLAYER)`
const BUSY: usize = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Face {
    Floor,
    Wall,
    Ceiling,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Layout {
    pub face: Face,
    pub facing: Dir,
}

impl Layout {
    /// `getConnectedDirection`: away from the Packager.
    pub fn connected(self) -> Dir {
        match self.face {
            Face::Floor => Dir::Up,
            Face::Ceiling => Dir::Down,
            Face::Wall => self.facing,
        }
    }

    /// `PackagerLinkBlock.getStateForPlacement`, against the clicked `face`.
    pub fn placed(face: Dir, horizontal: Dir) -> Self {
        match face {
            Dir::Up => Self { face: Face::Floor, facing: horizontal },
            Dir::Down => Self { face: Face::Ceiling, facing: horizontal.opposite() },
            side => Self { face: Face::Wall, facing: side },
        }
    }

    pub fn face_name(self) -> &'static str {
        ["floor", "wall", "ceiling"][self.face as usize]
    }
}

/// What the block with `id` is to a network, if anything.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    Link(Layout),
    Ticker,
    Requester,
}

pub fn layout(id: &str, prop: impl Fn(&str) -> Option<String>) -> Option<Block> {
    match id {
        TICKER => Some(Block::Ticker),
        requester::ID => Some(Block::Requester),
        LINK => {
            let face = match prop("face")?.as_str() {
                "floor" => Face::Floor,
                "wall" => Face::Wall,
                _ => Face::Ceiling,
            };
            let facing = prop("facing")?;
            let facing = Dir::ALL.into_iter().find(|d| d.name() == facing)?;
            Some(Block::Link(Layout { face, facing }))
        }
        _ => None,
    }
}

pub fn layout_of(state: &str) -> Option<Block> {
    let id = state.split('[').next().unwrap_or(state);
    layout(id, |key| crate::gearshifts::prop(state, key).map(str::to_owned))
}

#[derive(Clone, Debug)]
pub struct Link {
    pub layout: Layout,
    pub freq: u128,
    /// `redstonePower`: 15 switches it off.
    pub power: i32,
    pub placed_by: Option<u128>,
    /// `LinkWithBulbBlockEntity.glow` now, and a tick ago.
    pub glow: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct Ticker {
    pub freq: u128,
    /// `previouslyUsedAddress`
    pub address: String,
    /// The filters that sort the items on the Stock Keeper's screen.
    pub categories: Vec<ItemStack>,
    /// `hiddenCategoriesByPlayer`: -1 is what no filter takes.
    pub hidden: HashMap<u128, Vec<i32>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Network {
    pub owner: Option<u128>,
    pub locked: bool,
}

/// The rings that rise from a link or ticker.
#[derive(Clone, Copy, Debug)]
pub struct Wifi {
    pub at: [f64; 3],
    pub down: bool,
    pub age: usize,
}

/// What the order screen asks of the server.
pub enum Ask {
    /// `LogisticalStockRequestPacket`
    Stock { ticker: Pos },
    /// `PackageOrderRequestPacket`
    Order { ticker: Pos, player: u128, items: Vec<Stack<ItemStack>>, crafts: Vec<Craft<ItemStack>>, address: String },
    /// The same, for the Redstone Requester in the player's hand.
    Program { ticker: Pos, player: u128, order: Order },
    /// `RedstoneRequesterConfigurationPacket`
    Configure { requester: Pos, order: Order, partial: bool },
    /// `StockKeeperLockPacket`
    Lock { ticker: Pos, player: u128, locked: bool },
    /// `StockKeeperCategoryEditPacket`
    Categories { ticker: Pos, filters: Vec<ItemStack> },
    /// `StockKeeperCategoryHidingPacket`
    Hide { ticker: Pos, player: u128, hidden: Vec<i32> },
    /// A filter taken from an inventory slot for the editor, and one given back there.
    Filter { player: u128, slot: usize, take: Option<ItemStack>, give: Option<ItemStack> },
}

#[derive(Default)]
pub struct Stock {
    pub links: HashMap<Pos, Link>,
    pub tickers: HashMap<Pos, Ticker>,
    pub requesters: HashMap<Pos, Requester>,
    pub networks: HashMap<u128, Network>,
    /// A network's items as they were counted, and when.
    summaries: HashMap<u128, (u64, Summary<ItemStack>)>,
    /// Blocks about to stand: their network, and who places them.
    placing: HashMap<Pos, (u128, Option<u128>)>,
    /// What a Requester about to stand was programmed to ask for.
    programmed: HashMap<Pos, Order>,
    /// Requesters that could not send, for the client to show.
    pub denied: Vec<Pos>,
    pub wifi: Vec<Wifi>,
    pub asks: Vec<Ask>,
}

pub fn random_id() -> u128 {
    let half = || u128::from(RandomState::new().hash_one(std::time::Instant::now()));
    half() << 64 | half()
}

impl Stock {
    /// What was last counted.
    pub fn known(&self, freq: u128) -> Option<&Summary<ItemStack>> {
        self.summaries.get(&freq).map(|s| &s.1)
    }

    /// Counts the network again the next time.
    pub fn forget(&mut self, freq: u128) {
        self.summaries.remove(&freq);
    }

    /// Follows the block at `pos`.
    pub fn set_state(&mut self, pos: Pos, now: Option<Block>) {
        if !matches!(now, Some(Block::Link(_)))
            && let Some(gone) = self.links.remove(&pos)
            && !self.links.values().any(|l| l.freq == gone.freq)
        {
            // `linkRemoved`
            self.networks.remove(&gone.freq);
        }
        if now != Some(Block::Ticker) {
            self.tickers.remove(&pos);
        }
        if now != Some(Block::Requester) {
            self.requesters.remove(&pos);
        }
        match now {
            Some(Block::Link(layout)) => {
                if let Some(link) = self.links.get_mut(&pos) {
                    link.layout = layout;
                    return;
                }
                let (freq, placed_by) = self.placing.remove(&pos).unwrap_or_else(|| (random_id(), None));
                self.links.insert(pos, Link { layout, freq, power: 0, placed_by, glow: [0.0; 2] });
                self.join(freq, placed_by);
            }
            Some(Block::Ticker) if !self.tickers.contains_key(&pos) => {
                let freq = self.placing.remove(&pos).map_or_else(random_id, |p| p.0);
                self.tickers.insert(pos, Ticker { freq, address: String::new(), categories: Vec::new(), hidden: HashMap::new() });
            }
            Some(Block::Requester) if !self.requesters.contains_key(&pos) => {
                let freq = self.placing.remove(&pos).map_or_else(random_id, |p| p.0);
                let order = self.programmed.remove(&pos).unwrap_or_default();
                self.requesters.insert(pos, Requester { freq, order, ..Requester::default() });
            }
            _ => {}
        }
    }

    /// `linkAdded`
    fn join(&mut self, freq: u128, by: Option<u128>) {
        let network = self.networks.entry(freq).or_default();
        network.owner = network.owner.or(by);
    }

    /// Puts a saved link back on its network.
    pub fn restore_link(&mut self, pos: Pos, freq: u128, placed_by: Option<u128>, network: Network) {
        let Some(link) = self.links.get_mut(&pos) else { return };
        let made_up = std::mem::replace(&mut link.freq, freq);
        link.placed_by = placed_by;
        if made_up != freq && !self.links.values().any(|l| l.freq == made_up) {
            self.networks.remove(&made_up);
        }
        let known = self.networks.entry(freq).or_default();
        known.owner = known.owner.or(network.owner);
        known.locked |= network.locked;
    }

    pub fn freq_at(&self, pos: Pos) -> Option<u128> {
        let ticker = || self.tickers.get(&pos).map(|t| t.freq);
        let link = self.links.get(&pos).map(|l| l.freq);
        link.or_else(ticker).or_else(|| Some(self.requesters.get(&pos)?.freq))
    }

    /// `mayInteract`
    pub fn may_interact(&self, freq: u128, player: u128) -> bool {
        self.networks.get(&freq).is_none_or(|n| !n.locked || n.owner.is_none_or(|o| o == player))
    }

    /// `mayAdministrate`
    pub fn may_administrate(&self, freq: u128, player: u128) -> bool {
        self.networks.get(&freq).is_none_or(|n| n.owner.is_none_or(|o| o == player))
    }

    /// The link on the Packager at `pos`: `getLinkPos`.
    pub fn link_on(&self, pos: Pos) -> Option<Pos> {
        let at = |d: &Dir| add(pos, d.vector());
        Dir::ALL.iter().find(|d| self.links.get(&at(d)).is_some_and(|l| l.layout.connected() == **d)).map(at)
    }

    /// The Packagers a network reaches, by their links' priority.
    fn packagers(&self, freq: u128) -> Vec<Pos> {
        let mut links: Vec<_> = self.links.iter().filter(|(_, l)| l.freq == freq && l.power < 15).collect();
        links.sort_by_key(|(pos, l)| (l.power, **pos));
        links.into_iter().map(|(&pos, l)| add(pos, l.layout.connected().opposite().vector())).collect()
    }

    /// `playEffect` of a link or ticker.
    fn flash(&mut self, pos: Pos) {
        let mut at = pos.map(|v| f64::from(v) + 0.5);
        let mut down = false;
        if let Some(link) = self.links.get_mut(&pos) {
            let Layout { face, facing } = link.layout;
            let along = if face == Face::Floor { 0.125 } else { -0.125 };
            if face == Face::Wall {
                at[1] += 0.25;
            }
            let v = facing.vector();
            at = std::array::from_fn(|i| at[i] + f64::from(v[i]) * along);
            down = face == Face::Ceiling;
            link.glow[1] = 2.0;
        }
        self.wifi.push(Wifi { at, down, age: 0 });
    }
}

// ---------------------------------------------------------------------------------------------
// Items that know their network
// ---------------------------------------------------------------------------------------------

const DATA: &str = "minecraft:custom_data";

pub fn id_tag(id: u128) -> Tag {
    Tag::IntArray((0..4).map(|i| (id >> (96 - 32 * i)) as u32 as i32).collect())
}

pub fn read_id(c: &Compound, key: &str) -> Option<u128> {
    match get(c, key)? {
        Tag::IntArray(v) if v.len() == 4 => Some(v.iter().fold(0, |id, n| id << 32 | u128::from(*n as u32))),
        _ => None,
    }
}

/// `networkFromStack`
pub fn network_of(host: &dyn Host, stack: &ItemStack) -> Option<u128> {
    let saved = stack.to_saved_nbt(host)?;
    read_id(child(child(&saved, "components")?, DATA)?, "Freq")
}

/// `assignFrequency`, or the way back to a plain item.
fn tuned(host: &dyn Host, stack: &ItemStack, freq: Option<u128>) -> Option<ItemStack> {
    let mut saved = stack.to_saved_nbt(host)?;
    let mut components = child(&saved, "components").cloned().unwrap_or_default();
    components.remove(&DATA.into());
    if let Some(freq) = freq {
        let mut data = Compound::new();
        put(&mut data, "Freq", id_tag(freq));
        put(&mut components, DATA, Tag::Compound(data));
    }
    put(&mut saved, "components", Tag::Compound(components));
    let mut stack = ItemStack::from_saved_nbt(host, &saved)?;
    // `isFoil`
    stack.set_glint_override(host, freq.map(|_| true));
    Some(stack)
}

pub fn is_linked_item(id: &str) -> bool {
    matches!(id, LINK | TICKER | requester::ID | crate::gauge_hooks::ID)
}

pub fn colored(text: Text, color: &str) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    text.with_style(style)
}

pub fn tell(host: &mut dyn ServerHost, player: u128, key: &str, plain: &str, color: &str) {
    let text = colored(Text::translate_with_fallback(format!("create.{key}"), plain, Vec::new()), color);
    if let Some(player) = host.player(player) {
        let _ = player.action_bar(host, text);
    }
}

pub fn hand_stack(host: &dyn Host, player: mod_api::PlayerRef) -> Option<(u32, ItemStack)> {
    let slot = player.selected_slot(host)? as u32;
    player.inventory_slots(host)?.into_iter().find(|(i, _)| *i == slot)
}

/// `BlockItem.updateCustomBlockEntityTag`: remembers which network the new block belongs to.
pub fn block_placed(host: &mut dyn ServerHost, event: &mod_api::EntityPlaceEvent) {
    let Some(text) = host.block_state_string(event.state) else { return };
    if layout_of(&text).is_none() {
        return;
    }
    let Some(player) = event.placer.and_then(|e| e.uuid(host)).and_then(|id| host.player(id)) else { return };
    let held = hand_stack(&*host, player).map(|(_, s)| s);
    let known = held.as_ref().and_then(|s| network_of(&*host, s));
    let programmed = held.and_then(|s| requester::programmed(&*host, &s));
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    if let Ok(mut st) = state().lock() {
        st.stock.placing.clear();
        st.stock.placing.insert(pos, (known.unwrap_or_else(random_id), Some(player.uuid())));
        st.stock.programmed.clear();
        st.stock.programmed.extend(programmed.clone().map(|(order, _)| (pos, order)));
    }
    let (key, plain) = if known.is_some() {
        ("logistically_linked.connected", "Connected to existing network successfully")
    } else {
        ("logistically_linked.new_network_started", "New link network started")
    };
    tell(host, player.uuid(), key, plain, "white");
    // `AutoRequestData.readFromItem`
    if let Some((_, ticker)) = programmed.filter(|_| text.starts_with(requester::ID)) {
        let (key, plain, color) = if requester::in_reach(pos, ticker) {
            ("keeper_connected", "Connected to Stock keeper successfully", "white")
        } else {
            ("keeper_too_far_away", "Requester too far away from Stock keeper", "red")
        };
        tell(host, player.uuid(), &format!("redstone_requester.{key}"), plain, color);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// `LogisticallyLinkedBlockItem.useOn` on something that has a network.
    Tune,
    /// `StockTickerBlock.useItemOn`
    Ticker,
    /// `RedstoneRequesterBlockEntity.use`
    Requester,
    Dismantle,
    Turn(Dir),
}

pub fn classify(state: &str, held: Option<&str>, sneaking: bool, face: Option<Dir>) -> Option<Click> {
    let block = layout_of(state)?;
    match held {
        // The block itself comes before what an item does to it.
        _ if block == Block::Requester && !sneaking => Some(Click::Requester),
        Some(id) if is_linked_item(id) => (!sneaking).then_some(Click::Tune),
        Some("create:wrench") if sneaking => Some(Click::Dismantle),
        // The ticker's own `useItemOn` comes before the wrench.
        _ if block == Block::Ticker && !(sneaking && held.is_some()) => Some(Click::Ticker),
        Some("create:wrench") => face.map(Click::Turn),
        _ => None,
    }
}

pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    text: &str,
    player: u128,
    click: Click,
) {
    match click {
        Click::Dismantle => crate::funnel_hooks::dismantle(host, level, pos, player),
        Click::Turn(face) => {
            // `IWrenchable.getRotatedBlockState`: a horizontal facing only turns around y.
            let Some(facing) = crate::gearshifts::prop(text, "facing").map(crate::dir_from_str) else { return };
            if facing.axis() == face.axis() {
                return;
            }
            let new = facing.clockwise(face.axis());
            if matches!(new, Dir::Up | Dir::Down) {
                return;
            }
            let new = crate::replace_prop_in_state_str(text, "facing", new.name());
            crate::belt_hooks::set_state(host, level, pos, &new);
            let _ = level.play_sound(host, "create:wrench_rotate", middle(pos), SoundSource::Blocks, 1.0, 1.0);
        }
        Click::Tune | Click::Ticker | Click::Requester => {
            let (freq, allowed, kept) = {
                let Ok(st) = state().lock() else { return };
                let Some(freq) = st.stock.freq_at(pos) else { return };
                (freq, st.stock.may_interact(freq, player), has_keeper(&*host, level, &st, pos))
            };
            if !allowed {
                tell(host, player, "logistically_linked.protected", "Logistics Network is Protected", "red");
            } else if click == Click::Tune {
                tune(host, player, freq);
            } else if click == Click::Ticker && crate::cloths::cash_out(host, level, pos, player) {
            } else if click == Click::Ticker && !kept {
                let plain = "Seat a mob or blaze burner next to this block to use it";
                tell(host, player, "stock_ticker.keeper_missing", plain, "white");
            }
        }
    }
}

/// `LogisticallyLinkedBlockItem.use`: a click in the air forgets the network.
pub fn clear_in_air(host: &mut dyn ServerHost, player: u128) {
    let Some(who) = host.player(player) else { return };
    let Some((slot, stack)) = hand_stack(&*host, who) else { return };
    if network_of(&*host, &stack).is_none() {
        return;
    }
    if let Some(stack) = tuned(&*host, &stack, None) {
        let _ = who.set_inventory_slot(host, slot, Some(stack));
        tell(host, player, "logistically_linked.cleared", "Cleared connection to network", "white");
    }
}

pub fn clears(host: &dyn Host, stack: &ItemStack) -> bool {
    resolve_item_id(host, stack.item()).as_deref().is_some_and(is_linked_item) && network_of(host, stack).is_some()
}

/// `ITEM_FRAME_REMOVE_ITEM`
pub fn clear_sound(host: &dyn mod_api::ClientHost) {
    let mut sound = mod_api::SoundPlay::ui("minecraft:entity.item_frame.remove_item");
    sound.volume = 0.75;
    let _ = host.play_local_sound(&sound, 0);
}

/// `appendHoverText`
pub fn item_tooltip(host: &dyn mod_api::ClientHost, event: &mut mod_api::ItemTooltipEvent<'_>) {
    if !clears(host, event.stack) {
        return;
    }
    for (key, plain, color) in [
        ("tooltip", "Frequency configured", "gold"),
        ("tooltip_clear", "Place in crafting grid to reset", "gray"),
    ] {
        if key == "tooltip_clear"
            && let Some(lines) = requester::item_lines(host, event.stack)
        {
            event.lines.extend(lines.into_iter().map(|line| (line, u32::MAX)));
            return;
        }
        let line = Text::translate_with_fallback(format!("create.logistically_linked.{key}"), plain, Vec::new());
        event.lines.push((colored(line, color), u32::MAX));
    }
}

/// `stockKeeper` of the Blaze Burner at `pos`.
pub fn kept_by(pos: Pos) -> Option<Pos> {
    state().lock().ok().and_then(|st| ticker_beside(&st.stock, pos))
}

/// `interactWithLogisticsManagerAt` on the server: only says why nothing opens.
pub fn keeper_clicked(host: &mut dyn ServerHost, level: LevelRef, ticker: Pos, player: u128) {
    if crate::cloths::check_out(host, level, ticker, player) {
        return;
    }
    let allowed = state().lock().is_ok_and(|st| {
        st.stock.freq_at(ticker).is_none_or(|f| st.stock.may_interact(f, player))
    });
    if !allowed {
        let plain = "Interact using a Shopping list, direct access has been locked";
        tell(host, player, "stock_keeper.locked", plain, "red");
    }
}

const SIDES: [Dir; 4] = [Dir::North, Dir::South, Dir::West, Dir::East];

/// `isKeeperPresent`: a Blaze Burner, or anyone on a seat.
pub fn has_keeper(host: &dyn Host, level: LevelRef, st: &CreateState, ticker: Pos) -> bool {
    burner_beside(st, ticker).is_some() || crate::keepers::seated(host, level, ticker).is_some()
}

pub fn burner_beside(st: &CreateState, ticker: Pos) -> Option<Pos> {
    SIDES.iter().map(|d| add(ticker, d.vector())).find(|p| st.burners.contains_key(p))
}

/// `BlazeBurnerBlockEntity.getStockTicker`
pub fn ticker_beside(stock: &Stock, burner: Pos) -> Option<Pos> {
    SIDES.iter().map(|d| add(burner, d.vector())).find(|p| stock.tickers.contains_key(p))
}

// ---------------------------------------------------------------------------------------------
// The network
// ---------------------------------------------------------------------------------------------

/// `getAvailableItems` of the Packager at `pos`, and where its inventory is.
pub fn available(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
) -> Option<(Summary<ItemStack>, Option<Pos>)> {
    let facing = st.storage.packagers.get(&pos).filter(|p| !p.merges)?.facing;
    let CreateState { storage, belts, item_names, .. } = st;
    let mut summary = Summary::default();
    let Some(mut target) =
        Target::find(host, level, storage, Some(belts), item_names, 0, pos, facing).filter(|t| !t.is_packager())
    else {
        crate::gauge_hooks::counted(st, pos, &summary);
        return Some((summary, None));
    };
    use crate::funnels::Slots;
    for slot in 0..target.slots() {
        if let Some(stack) = target.stack(slot) {
            summary.add(&stack);
        }
    }
    let identity = target.identity();
    crate::gauge_hooks::counted(st, pos, &summary);
    Some((summary, Some(identity)))
}

/// `getAccurateSummary`
pub fn fresh_summary(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, freq: u128) -> Summary<ItemStack> {
    st.stock.summaries.remove(&freq);
    summary(host, level, st, freq)
}

/// `getSummaryOfNetwork`, not older than a second.
pub fn summary(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, freq: u128) -> Summary<ItemStack> {
    recount(host, level, st, freq);
    st.stock.summaries.get(&freq).map(|s| s.1.clone()).unwrap_or_default()
}

/// How much of `item` that says there is.
pub fn count_of(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, freq: u128, item: &ItemStack) -> u32 {
    recount(host, level, st, freq);
    st.stock.summaries.get(&freq).map_or(0, |s| s.1.count_of(item))
}

/// `getUnloadedLinkCount`
pub fn any_unloaded(host: &dyn ServerHost, level: LevelRef, st: &CreateState, freq: u128) -> bool {
    st.stock.links.iter().any(|(pos, l)| l.freq == freq && level.block_state(host, *pos).is_none())
}

fn recount(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, freq: u128) {
    let now = st.tick_counter;
    if st.stock.summaries.get(&freq).is_some_and(|(then, _)| now.wrapping_sub(*then) < SUMMARY_TICKS) {
        return;
    }
    crate::ensure_item_cache(&*host, st);
    let mut all = Summary::default();
    let mut seen = Vec::new();
    for packager in st.stock.packagers(freq) {
        let Some((mut found, inventory)) = available(host, level, st, packager) else { continue };
        if inventory.is_some_and(|i| seen.contains(&i)) {
            continue;
        }
        seen.extend(inventory);
        found.links = 1;
        all.add_all(&found);
    }
    let all = all.sorted();
    st.stock.summaries.retain(|_, s| now.wrapping_sub(s.0) < SUMMARY_TICKS);
    st.stock.summaries.insert(freq, (now, all));
}

/// What each Packager has to send.
pub type Plan = Vec<(Pos, Vec<stock::Request<ItemStack>>)>;

/// `broadcastPackageRequest`: whether it was carried out. Adds the links that answered to `flashes`.
pub fn request(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    freq: u128,
    (order, crafts): (&[Stack<ItemStack>], &[Craft<ItemStack>]),
    address: &str,
    busy: usize,
    flashes: &mut Vec<Pos>,
) -> bool {
    if order.is_empty() {
        return false;
    }
    let Some(plan) = plan(host, level, st, freq, (order, crafts), address, None, busy) else { return false };
    send(host, level, st, plan, flashes);
    true
}

/// `getStockOf`: what is anywhere but in the inventory `except`.
pub fn elsewhere(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    freq: u128,
    item: &ItemStack,
    except: Pos,
) -> u32 {
    let mut seen = vec![except];
    let mut count = 0u32;
    for packager in st.stock.packagers(freq) {
        let Some((found, inventory)) = available(host, level, st, packager) else { continue };
        if inventory.is_none_or(|i| !seen.contains(&i)) {
            count = count.saturating_add(found.count_of(item));
        }
        seen.extend(inventory);
    }
    count
}

/// `findPackagersForRequest`, or None when one of them has `busy` packages waiting.
#[allow(clippy::too_many_arguments)]
pub fn plan(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    freq: u128,
    (order, crafts): (&[Stack<ItemStack>], &[Craft<ItemStack>]),
    address: &str,
    except: Option<Pos>,
    busy: usize,
) -> Option<Plan> {
    crate::ensure_item_cache(&*host, st);
    // One link for each inventory, picked at random.
    let mut groups: Vec<(Option<Pos>, Vec<Source<Pos, ItemStack>>)> = Vec::new();
    for packager in st.stock.packagers(freq) {
        let Some((stock, inventory)) = available(host, level, st, packager) else { continue };
        if inventory.is_some() && inventory == except {
            continue;
        }
        let source = Source { packager, stock };
        match groups.iter_mut().find(|g| inventory.is_some() && g.0 == inventory) {
            Some(group) => group.1.push(source),
            None => groups.push((inventory, vec![source])),
        }
    }
    let sources: Vec<_> = groups
        .into_iter()
        .map(|(_, mut group)| {
            let n = random_id() as usize % group.len();
            group.swap_remove(n)
        })
        .collect();
    let plan = stock::plan(order, crafts, &sources, address, random_id() as i32);
    let full = |p: &Pos| st.storage.packagers.get(p).is_none_or(|p| p.queue.len() >= busy);
    (!plan.iter().any(|(p, _)| full(p))).then_some(plan)
}

/// `performPackageRequests`
pub fn send(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, plan: Plan, flashes: &mut Vec<Pos>) {
    for (packager, requests) in plan {
        flashes.extend(st.stock.link_on(packager));
        let mut queue = requests.into();
        for _ in 0..100 {
            if !packager_hooks::send_request(host, level, st, packager, &mut queue) {
                break;
            }
        }
    }
}

/// Lets the links that sent something shine and ring.
pub fn flash(st: &mut CreateState, flashes: Vec<Pos>, sounds: &mut Vec<(Pos, &'static str, f32, f32)>) {
    for pos in flashes {
        let (volume, pitch) = if st.stock.links.contains_key(&pos) { (0.75, 1.25) } else { (1.0, 1.0) };
        sounds.push((pos, "create:stock_link", volume, pitch));
        st.stock.flash(pos);
    }
}

/// Gives what a player holds the network `freq`.
pub fn tune(host: &mut dyn ServerHost, player: u128, freq: u128) {
    let Some(who) = host.player(player) else { return };
    let Some((slot, stack)) = hand_stack(&*host, who) else { return };
    if let Some(stack) = tuned(&*host, &stack, Some(freq)) {
        let _ = who.set_inventory_slot(host, slot, Some(stack));
        tell(host, player, "logistically_linked.tuned", "Tuned to this network", "white");
    }
}

#[derive(Default)]
pub struct StockWrites {
    powered: Vec<(Pos, bool)>,
    sounds: Vec<(Pos, &'static str, f32, f32)>,
    programs: Vec<(u128, u128, Order, Pos)>,
    requesters: requester::Writes,
    filters: Vec<(u128, usize, Option<ItemStack>, Option<ItemStack>)>,
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut StockWrites) {
    for wifi in &mut st.stock.wifi {
        wifi.age += 1;
    }
    st.stock.wifi.retain(|w| w.age < WIFI_FRAMES);
    for (&pos, link) in &mut st.stock.links {
        link.glow = [link.glow[1], link.glow[1] * 0.5];
        // `getPower`
        let back = link.layout.connected().opposite();
        let sides = Dir::ALL.into_iter().filter(|d| *d != back);
        let power = sides
            .filter_map(|d| level.signal(&*host, add(pos, d.vector()), dir_to_api(d)))
            .max()
            .unwrap_or(0);
        if (link.power > 0) != (power > 0) {
            writes.powered.push((pos, power > 0));
        }
        link.power = power;
    }
    let mut flashes = Vec::new();
    for ask in std::mem::take(&mut st.stock.asks) {
        match ask {
            Ask::Stock { ticker } => {
                let Some(freq) = st.stock.tickers.get(&ticker).map(|t| t.freq) else { continue };
                let summary = summary(host, level, st, freq);
                if let Some(ui) = st.stock_ui.as_mut().filter(|ui| ui.ticker == ticker) {
                    ui.receive(summary);
                }
            }
            Ask::Order { ticker, player, items, crafts, address } => {
                let Some(at) = st.stock.tickers.get_mut(&ticker) else { continue };
                let freq = at.freq;
                at.address.clone_from(&address);
                if items.is_empty() {
                    continue;
                }
                writes.sounds.push((ticker, "create:stock_ticker_request", 1.0, 1.0));
                st.awards.push((player, "stock_ticker"));
                flashes.push(ticker);
                request(host, level, st, freq, (&items, &crafts), &address, BUSY, &mut flashes);
            }
            Ask::Program { ticker, player, order } => {
                let Some(at) = st.stock.tickers.get_mut(&ticker) else { continue };
                at.address.clone_from(&order.address);
                if !order.items.is_empty() {
                    writes.sounds.push((ticker, "create:confirm", 1.0, 1.0));
                }
                writes.programs.push((player, at.freq, order, ticker));
            }
            Ask::Configure { requester, order, partial } => {
                if let Some(it) = st.stock.requesters.get_mut(&requester) {
                    it.order = order;
                    it.partial = partial;
                }
            }
            Ask::Categories { ticker, filters } => {
                if let Some(at) = st.stock.tickers.get_mut(&ticker) {
                    at.categories = filters;
                }
            }
            Ask::Hide { ticker, player, hidden } => {
                if let Some(at) = st.stock.tickers.get_mut(&ticker) {
                    if hidden.is_empty() {
                        at.hidden.remove(&player);
                    } else {
                        at.hidden.insert(player, hidden);
                    }
                }
            }
            Ask::Filter { player, slot, take, give } => writes.filters.push((player, slot, take, give)),
            Ask::Lock { ticker, player, locked } => {
                let Some(freq) = st.stock.tickers.get(&ticker).map(|t| t.freq) else { continue };
                if st.stock.may_administrate(freq, player)
                    && let Some(network) = st.stock.networks.get_mut(&freq)
                {
                    network.locked = locked;
                }
            }
        }
    }
    requester::tick(host, level, st, &mut writes.requesters, &mut flashes);
    flash(st, flashes, &mut writes.sounds);
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: StockWrites) {
    for (pos, powered) in writes.powered {
        if let Some(state) = block_string(host, level, pos).filter(|s| s.starts_with(LINK)) {
            let new = crate::replace_prop_in_state_str(&state, "powered", if powered { "true" } else { "false" });
            if new != state {
                crate::belt_hooks::set_state(host, level, pos, &new);
            }
        }
    }
    requester::apply_writes(host, level, writes.requesters);
    for (player, freq, order, ticker) in writes.programs {
        let Some(who) = host.player(player) else { continue };
        let Some((slot, stack)) = hand_stack(&*host, who) else { continue };
        let Some(id) = resolve_item_id(&*host, stack.item()) else { continue };
        let is_requester = id == requester::ID;
        if (is_requester || crate::cloths::is_cloth(&id))
            && let Some(stack) = requester::program(&*host, &stack, is_requester.then_some(freq), &order, ticker)
        {
            let _ = who.set_inventory_slot(host, slot, Some(stack));
        }
    }
    for (player, slot, take, give) in writes.filters {
        let Some(who) = host.player(player) else { continue };
        let there = |host: &dyn Host| {
            let all = who.inventory_slots(host).unwrap_or_default();
            all.into_iter().find(|(i, _)| *i as usize == slot).map(|(_, s)| s)
        };
        if let Some(take) = take
            && let Some(held) = there(&*host).filter(|h| h.same_item(&take) && h.same_components(&take))
        {
            let _ = who.set_inventory_slot(host, slot as u32, held.shrink(take.count()));
        }
        if let Some(give) = give {
            if slot < 36 && there(&*host).is_none() {
                let _ = who.set_inventory_slot(host, slot as u32, Some(give));
            } else {
                let _ = who.give_stack(host, give);
            }
        }
    }
    for (pos, sound, volume, pitch) in writes.sounds {
        let _ = level.play_sound(host, sound, middle(pos), SoundSource::Blocks, volume, pitch);
    }
}

fn middle(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STATE: &str = "create:stock_link[face=wall,facing=west,powered=false,waterlogged=false]";

    fn link(face: Face, facing: Dir) -> Option<Block> {
        Some(Block::Link(Layout { face, facing }))
    }

    #[test]
    fn a_link_points_away_from_its_packager() {
        assert_eq!(layout_of(STATE), link(Face::Wall, Dir::West));
        let placed = |face| Layout::placed(face, Dir::North);
        assert_eq!(placed(Dir::Up), Layout { face: Face::Floor, facing: Dir::North });
        assert_eq!(placed(Dir::Down), Layout { face: Face::Ceiling, facing: Dir::South });
        for face in Dir::ALL {
            assert_eq!(placed(face).connected(), face);
        }
        assert_eq!(placed(Dir::East).face_name(), "wall");
    }

    #[test]
    fn a_network_lasts_as_long_as_its_links() {
        let mut stock = Stock::default();
        stock.placing.insert([0; 3], (7, Some(1)));
        stock.set_state([0; 3], link(Face::Floor, Dir::North));
        assert_eq!(stock.networks[&7].owner, Some(1));
        assert_eq!(stock.link_on([0, -1, 0]), Some([0; 3]));
        assert_eq!((stock.link_on([0, 1, 0]), stock.packagers(7)), (None, vec![[0, -1, 0]]));
        stock.placing.insert([5; 3], (7, Some(2)));
        stock.set_state([5; 3], link(Face::Wall, Dir::East));
        stock.networks.get_mut(&7).unwrap().locked = true;
        assert!(stock.may_interact(7, 1) && !stock.may_interact(7, 2) && !stock.may_administrate(7, 2));
        stock.links.get_mut(&[0; 3]).unwrap().power = 3;
        assert_eq!(stock.packagers(7), [[4, 5, 5], [0, -1, 0]]);
        stock.links.get_mut(&[0; 3]).unwrap().power = 15;
        assert_eq!(stock.packagers(7), [[4, 5, 5]]);
        stock.set_state([0; 3], None);
        assert!(stock.networks.contains_key(&7));
        stock.set_state([5; 3], Some(Block::Ticker));
        assert!(stock.networks.is_empty() && stock.tickers.len() == 1);
    }

    #[test]
    fn a_saved_link_returns_to_its_network() {
        let mut stock = Stock::default();
        stock.set_state([0; 3], link(Face::Floor, Dir::North));
        let network = Network { owner: Some(4), locked: true };
        stock.restore_link([0; 3], 9, Some(4), network);
        assert_eq!(stock.networks, HashMap::from([(9, network)]));
        let id = random_id();
        let mut c = Compound::new();
        put(&mut c, "Freq", id_tag(id));
        assert_eq!(read_id(&c, "Freq"), Some(id));
        assert_ne!(id, random_id());
    }

    #[test]
    fn clicks_follow_the_item_in_hand() {
        let ticker = "create:stock_ticker[facing=north]";
        assert_eq!(classify(STATE, Some(TICKER), false, None), Some(Click::Tune));
        assert_eq!(classify(ticker, Some(LINK), true, None), None);
        assert_eq!(classify(STATE, None, false, None), None);
        assert_eq!(classify(ticker, None, true, None), Some(Click::Ticker));
        assert_eq!(classify(ticker, Some("minecraft:dirt"), true, None), None);
        assert_eq!(classify(STATE, Some("create:wrench"), true, None), Some(Click::Dismantle));
        assert_eq!(classify("create:packager[]", Some(LINK), false, None), None);
        let requester = "create:redstone_requester[axis=x,powered=false]";
        assert_eq!(classify(requester, Some(LINK), false, None), Some(Click::Requester));
        assert_eq!(classify(requester, None, true, None), None);
        assert_eq!(classify(requester, Some("create:wrench"), true, None), Some(Click::Dismantle));
    }
}
