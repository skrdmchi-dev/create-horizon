//! The Clipboard from Create 6.0.10: its pages, the block and the item, and copying settings from one
//! machine to another (`ClipboardValueSettingsHandler`). Its window is in `clipboard_screen`.
use std::collections::HashMap;
use std::sync::Arc;

use mod_api::*;

use crate::belt_hooks::{block_string, set_state as write_state};
use crate::dims;
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::Stack;
use crate::filters;
use crate::funnel_hooks::{self, FilterChange};
use crate::observers::id_of;
use crate::persistence::{child, flag, get, int, list, put, put_bool, put_int, put_text, text};
use crate::stock_hooks::{colored, hand_stack, tell};
use crate::value_settings::Setting;
use crate::{CreateState, dir_from_api, resolve_item_id, state};

pub const ID: &str = "create:clipboard";
pub const CONTENT: &str = "create:clipboard_content";
/// The game picks the item's picture by this.
const LOOK: &str = "minecraft:custom_model_data";
const COOLDOWN: i32 = 10;
/// Lines the copying of entries puts on one page.
const PAGE: usize = 12;

// ---------------------------------------------------------------------------------------------
// `ClipboardContent`
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Entry {
    pub checked: bool,
    pub text: String,
    pub icon: Option<ItemStack>,
    pub amount: i32,
}

impl Entry {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into(), ..Self::default() }
    }

    /// What a line that starts with "#" stands for.
    pub fn address(&self) -> Option<&str> {
        let address = self.text.strip_prefix('#')?.trim();
        (!address.is_empty()).then_some(address)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Kind {
    #[default]
    Empty,
    Written,
    Editing,
}

impl Kind {
    fn name(self) -> &'static str {
        match self {
            Self::Empty => "empty",
            Self::Written => "written",
            Self::Editing => "editing",
        }
    }
}

pub type Pages = Vec<Vec<Entry>>;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Content {
    pub kind: Kind,
    pub pages: Pages,
    pub read_only: bool,
    /// `previouslyOpenedPage`
    pub page: usize,
    pub copied: Option<Compound>,
}

/// A text component: a plain one is written as its words alone.
fn plain(tag: &Tag) -> String {
    match tag {
        Tag::String(s) => s.to_string().unwrap_or_default(),
        Tag::Compound(c) => {
            let mut all = text(c, "text").unwrap_or_default();
            if let Some(Tag::List(more)) = get(c, "extra") {
                more.as_slice().iter().for_each(|t| all.push_str(&plain(t)));
            }
            all
        }
        _ => String::new(),
    }
}

impl Content {
    /// None for a stack without any, and for other items.
    pub fn of(host: &dyn Host, stack: &ItemStack) -> Option<Self> {
        stack.components()?;
        let saved = stack.to_saved_nbt(host)?;
        let c = child(child(&saved, "components")?, CONTENT)?;
        let entry = |c: &Compound| Entry {
            checked: flag(c, "checked"),
            text: get(c, "text").map(plain).unwrap_or_default(),
            icon: child(c, "icon").and_then(|i| ItemStack::from_saved_nbt(host, i)),
            amount: int(c, "item_amount").unwrap_or(0),
        };
        let pages = match get(c, "pages") {
            Some(Tag::List(pages)) => pages.as_slice(),
            _ => &[],
        };
        let page = |tag: &Tag| match tag {
            Tag::List(all) => Some(
                all.as_slice().iter().filter_map(|t| if let Tag::Compound(c) = t { Some(entry(c)) } else { None }).collect(),
            ),
            _ => None,
        };
        Some(Self {
            kind: match text(c, "type").as_deref() {
                Some("written") => Kind::Written,
                Some("editing") => Kind::Editing,
                _ => Kind::Empty,
            },
            pages: pages.iter().filter_map(page).collect(),
            read_only: flag(c, "read_only"),
            page: int(c, "previously_opened_page").and_then(|p| usize::try_from(p).ok()).unwrap_or(0),
            copied: child(c, "copied_values").cloned(),
        })
    }

    fn write(&self, host: &dyn Host) -> Compound {
        let entry = |e: &Entry| {
            let mut c = Compound::new();
            put_bool(&mut c, "checked", e.checked);
            put_text(&mut c, "text", &e.text);
            let icon = e.icon.as_ref().and_then(|i| i.to_saved_nbt(host)).unwrap_or_default();
            put(&mut c, "icon", Tag::Compound(icon));
            put_int(&mut c, "item_amount", e.amount);
            c
        };
        let mut c = Compound::new();
        put_text(&mut c, "type", self.kind.name());
        let pages = self.pages.iter().map(|page| list(page.iter().map(entry)));
        put(&mut c, "pages", Tag::List(pages.collect()));
        put_bool(&mut c, "read_only", self.read_only);
        put_int(&mut c, "previously_opened_page", self.page as i32);
        if let Some(copied) = &self.copied {
            put(&mut c, "copied_values", Tag::Compound(copied.clone()));
        }
        c
    }

    /// `getLastViewedEntries`
    pub fn last_viewed(&self) -> &[Entry] {
        let last = self.pages.len().saturating_sub(1);
        self.pages.get(self.page.min(last)).map_or(&[], |p| p)
    }
}

/// The stack with this written on it, or with nothing.
pub fn with_content(host: &dyn Host, stack: &ItemStack, content: Option<&Content>) -> Option<ItemStack> {
    let mut saved = stack.to_saved_nbt(host)?;
    let mut c = child(&saved, "components").cloned().unwrap_or_default();
    match content {
        Some(content) => {
            put(&mut c, CONTENT, Tag::Compound(content.write(host)));
            let mut look = Compound::new();
            put(&mut look, "strings", Tag::List(vec![Tag::String(content.kind.name().into())].into()));
            put(&mut c, LOOK, Tag::Compound(look));
        }
        None => {
            c.remove(&CONTENT.into());
            c.remove(&LOOK.into());
        }
    }
    put(&mut saved, "components", Tag::Compound(c));
    ItemStack::from_saved_nbt(host, &saved)
}

/// Puts a line on the first page with room.
fn append(pages: &mut Pages, entry: Entry) {
    match pages.iter_mut().find(|p| p.len() < PAGE) {
        Some(page) => page.push(entry),
        None => pages.push(vec![entry]),
    }
}

/// What is written on `from` and not yet on `to`.
fn merge(to: &mut Pages, from: &Pages) -> bool {
    let written = |to: &Pages, text: &str| to.iter().flatten().any(|e| e.text == text);
    let new: Vec<_> = from.iter().flatten().filter(|e| !written(to, &e.text)).collect();
    for entry in &new {
        append(to, Entry { checked: entry.checked, ..Entry::new(entry.text.clone()) });
    }
    !new.is_empty()
}

pub fn is(host: &dyn Host, stack: &ItemStack) -> bool {
    stack.item().id(host) == ID
}

// ---------------------------------------------------------------------------------------------
// The block
// ---------------------------------------------------------------------------------------------

/// What closing the window sends: `ClipboardEditPacket`.
pub struct Edit {
    pub player: u128,
    pub slot: u32,
    pub content: Option<Content>,
    pub block: Option<Pos>,
}

/// Each block as the item it was placed from, which keeps its name.
#[derive(Default)]
pub struct Boards {
    pub all: HashMap<Pos, Option<ItemStack>>,
    placing: HashMap<Pos, ItemStack>,
    pub edits: Vec<Edit>,
    /// Left clicks with a clipboard: by whom, where and on which side.
    pastes: Vec<(u128, Pos, Dir)>,
    /// The block under the crosshair that can be copied, with the edges of its shape.
    lit: Option<(Pos, Vec<Edge>)>,
    /// The game is about to outline it.
    wanted: bool,
    /// Those whose `written` may be wrong.
    look: Vec<Pos>,
}

impl Boards {
    pub fn restore(&mut self, pos: Pos, stack: Option<ItemStack>) {
        self.all.insert(pos, stack);
        self.look.push(pos);
    }
}

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, id: &str) {
    let boards = &mut st.clipboards;
    if id == ID {
        let placing = &mut boards.placing;
        if let std::collections::hash_map::Entry::Vacant(new) = boards.all.entry(pos) {
            new.insert(placing.remove(&pos));
            boards.look.push(pos);
        }
    } else if let Some(gone) = boards.all.remove(&pos) {
        // `getDrops`: its loot table has nothing.
        let key = st.item_names.iter().find(|(_, name)| *name == ID).map(|(key, _)| *key);
        if let Some(payload) = gone.or_else(|| ItemStack::new(key?, 1)) {
            st.dropped_stacks.push((pos, Stack { payload, count: 1, maximum: 64 }));
        }
    }
}

pub fn block_placed(host: &mut dyn ServerHost, event: &EntityPlaceEvent) {
    if !host.block_state_string(event.state).is_some_and(|s| id_of(&s) == ID) {
        return;
    }
    let player = event.placer.and_then(|e| e.uuid(host)).and_then(|id| host.player(id));
    let held = player.and_then(|p| hand_stack(&*host, p)).map(|(_, s)| s).filter(|s| is(&*host, s));
    let Some(mut held) = held.filter(|s| s.components().is_some()) else { return };
    let _ = held.set_count(1);
    if let Ok(mut st) = state().lock() {
        st.clipboards.placing.insert([event.pos.x, event.pos.y, event.pos.z], held);
    }
}

/// `playerWillDestroy`: nothing drops in creative mode.
pub fn breaking(host: &dyn Host, pos: Pos) {
    let creative = host.acting_player().and_then(|p| p.is_creative(host)).unwrap_or(false);
    if creative && let Ok(mut st) = state().lock() {
        st.clipboards.all.remove(&pos);
    }
}

/// `getCloneItemStack`
fn taken(host: &dyn Host, pos: Pos) -> Option<ItemStack> {
    let there = state().lock().ok()?.clipboards.all.get(&pos)?.clone();
    there.or_else(|| crate::make_stack(host, ID, 1))
}

/// What a wrench picks up, instead of the block dropping it.
pub fn dismantled(host: &dyn Host, pos: Pos) -> Option<ItemStack> {
    let stack = taken(host, pos)?;
    state().lock().ok()?.clipboards.all.remove(&pos);
    Some(stack)
}

/// `attack`: it comes off the wall into the hand. With a clipboard in hand, its settings are pasted.
pub fn attacked(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, side: Dir, player: PlayerRef) -> bool {
    // In creative mode it breaks before it is attacked.
    interact(host, level, pos, side, player, true)
        || player.is_creative(&*host) == Some(false) && collect(host, level, pos, player)
}

/// `leftClickToPaste` on the client. True when nothing is dug: the server pastes.
pub fn paste_key(host: &dyn ClientHost, press: bool) -> bool {
    let Some(CrosshairTarget::Block { pos, hit, state: block, .. }) = host.crosshair_target() else { return false };
    let Some(held) = host.local_held_stack(Hand::Main).filter(|s| is(host, s)) else { return false };
    let Some(player) = host.local_player().filter(|p| p.is_spectator(host) != Some(true)) else { return false };
    let (Some(text), Some(side)) = (host.block_state_string(block), Dir::from_vector(hit.face)) else { return false };
    if host.is_key_down("key.keyboard.left.shift") {
        return false;
    }
    let pos = [pos.x, pos.y, pos.z];
    let copied = Content::of(host, &held).is_some_and(|c| c.copied.is_some());
    let Ok(mut st) = state().lock() else { return false };
    let board = st.clipboards.all.contains_key(&pos);
    if !board && (!copied || copy(host, &st, pos, side, &text).is_none()) {
        return false;
    }
    if press {
        st.clipboards.pastes.push((player.uuid(), pos, side));
    }
    true
}

/// A right click on the client: whether it ends here. The block opens its window.
pub fn click_client(host: &dyn ClientHost, pos: Pos, side: Dir, text: &str, held: Option<&ItemStack>, sneaking: bool) -> bool {
    let there = {
        let Ok(st) = state().lock() else { return false };
        if !sneaking && takes_click(host, &st, held, pos, side, text) {
            return true;
        }
        st.clipboards.all.contains_key(&pos)
    };
    if !there || sneaking && held.is_some() {
        return false;
    }
    if !sneaking {
        crate::clipboard_screen::open(host, None, Some(pos));
    }
    true
}

/// The same on the server.
pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    side: Dir,
    player: PlayerRef,
    held: Option<&str>,
    sneaking: bool,
) -> bool {
    if held == Some(ID) && interact(host, level, pos, side, player, false) {
        return true;
    }
    if !state().lock().is_ok_and(|st| st.clipboards.all.contains_key(&pos)) || sneaking && held.is_some() {
        return false;
    }
    if sneaking {
        collect(host, level, pos, player);
    }
    true
}

/// `breakAndCollect`
pub fn collect(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: PlayerRef) -> bool {
    let Some(stack) = taken(&*host, pos) else { return false };
    if let Ok(mut st) = state().lock() {
        st.clipboards.all.remove(&pos);
    }
    if !matches!(level.destroy_block(host, pos, false, None, false), Ok(Some(_))) {
        let mut st = state().lock();
        if let Ok(st) = &mut st {
            st.clipboards.restore(pos, Some(stack));
        }
        return false;
    }
    match (hand_stack(&*host, player), player.selected_slot(&*host)) {
        (None, Some(slot)) => drop(player.set_inventory_slot(host, slot as u32, Some(stack))),
        _ => drop(player.give_stack(host, stack)),
    }
    true
}

type Edge = ([f64; 3], [f64; 3]);

/// `VoxelShape.forAllEdges`: the edges of boxes taken together.
fn edges(boxes: &[[f64; 6]]) -> Vec<Edge> {
    let cuts: [Vec<f64>; 3] = std::array::from_fn(|i| {
        let mut all: Vec<f64> = boxes.iter().flat_map(|b| [b[i], b[i + 3]]).collect();
        all.sort_by(f64::total_cmp);
        all.dedup();
        all
    });
    let full = |cell: [i32; 3]| {
        let middle = |i: usize| {
            let at = usize::try_from(cell[i]).ok()?;
            Some((cuts[i].get(at)? + cuts[i].get(at + 1)?) / 2.0)
        };
        let (Some(x), Some(y), Some(z)) = (middle(0), middle(1), middle(2)) else { return false };
        let middle = [x, y, z];
        boxes.iter().any(|b| (0..3).all(|i| b[i] < middle[i] && middle[i] < b[i + 3]))
    };
    let mut all: Vec<Edge> = Vec::new();
    for axis in 0..3 {
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        for (iu, &at_u) in cuts[u].iter().enumerate() {
            for (iv, &at_v) in cuts[v].iter().enumerate() {
                let mut open = None;
                for along in 0..cuts[axis].len() {
                    let around = [(-1, -1), (-1, 0), (0, -1), (0, 0)].map(|(du, dv)| {
                        let mut cell = [0; 3];
                        (cell[axis], cell[u], cell[v]) = (along as i32, iu as i32 + du, iv as i32 + dv);
                        full(cell)
                    });
                    let count = around.iter().filter(|f| **f).count();
                    let edge = count % 2 == 1 || count == 2 && around[0] == around[3];
                    let place = |at: f64| {
                        let mut p = [0.0; 3];
                        (p[axis], p[u], p[v]) = (at, at_u, at_v);
                        p
                    };
                    match (open, edge) {
                        (None, true) => open = Some(cuts[axis][along]),
                        (Some(from), false) => {
                            all.push((place(from), place(cuts[axis][along])));
                            open = None;
                        }
                        _ => {}
                    }
                }
            }
        }
    }
    all
}

/// `drawCustomBlockSelection`: finds the block to outline.
pub fn client_tick(host: &dyn ClientHost) {
    let lit = copyable(host);
    if let Ok(mut st) = state().lock() {
        st.clipboards.lit = lit;
    }
}

fn copyable(host: &dyn ClientHost) -> Option<(Pos, Vec<Edge>)> {
    host.local_held_stack(Hand::Main).filter(|s| is(host, s))?;
    let CrosshairTarget::Block { pos, hit, state: block, .. } = host.crosshair_target()? else { return None };
    let pos = [pos.x, pos.y, pos.z];
    let text = host.block_state_string(block)?;
    let side = Dir::from_vector(hit.face)?;
    {
        let st = state().lock().ok()?;
        if !st.clipboards.all.contains_key(&pos) && copy(host, &st, pos, side, &text).is_none_or(|c| c.is_empty()) {
            return None;
        }
    }
    let boxes = host.state_outline(block)?;
    Some((pos, edges(&boxes)))
}

/// True when the game's own outline gives way to the white one.
pub fn highlight(pos: Pos) -> bool {
    let Ok(mut st) = state().lock() else { return false };
    let ours = st.clipboards.lit.as_ref().is_some_and(|(at, edges)| *at == pos && !edges.is_empty());
    st.clipboards.wanted = ours;
    ours
}

pub fn draw(boards: &mut Boards, draw: &mut dyn WorldDrawContext) {
    if !std::mem::take(&mut boards.wanted) {
        return;
    }
    let Some((pos, edges)) = &boards.lit else { return };
    let place = |p: [f64; 3]| std::array::from_fn(|i| p[i] + f64::from(pos[i]));
    let line = |(from, to): &Edge| WorldLine::new(place(*from), place(*to), 0x66FF_FFFF, 2.5, WorldDepth::Tested);
    let _ = draw.lines(&edges.iter().map(line).collect::<Vec<_>>());
}

/// Applies what was written, and turns the blocks into their written or empty form.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let (edits, look, pastes) = {
        let Ok(mut st) = state().lock() else { return };
        let boards = &mut st.clipboards;
        (std::mem::take(&mut boards.edits), std::mem::take(&mut boards.look), std::mem::take(&mut boards.pastes))
    };
    for (player, pos, side) in pastes {
        if let Some(player) = host.player(player) {
            interact(host, level, pos, side, player, true);
        }
    }
    for Edit { player, slot, content, block } in edits {
        let Some(player) = host.player(player) else { continue };
        if let Some(pos) = block {
            let Some(stack) = taken(&*host, pos) else { continue };
            let new = with_content(&*host, &stack, content.as_ref());
            if let Ok(mut st) = state().lock() {
                st.clipboards.restore(pos, new);
            }
            continue;
        }
        let slots = player.inventory_slots(&*host).unwrap_or_default();
        let held = slots.into_iter().find(|(i, _)| *i == slot).map(|(_, s)| s).filter(|s| is(&*host, s));
        if let Some(new) = held.and_then(|s| with_content(&*host, &s, content.as_ref())) {
            let _ = player.set_inventory_slot(host, slot, Some(new));
        }
    }
    for pos in look {
        // `updateWrittenState`
        let there = state().lock().ok().and_then(|st| st.clipboards.all.get(&pos).cloned());
        let Some(there) = there else { continue };
        let written = there.is_some_and(|s| Content::of(&*host, &s).is_some());
        if let Some(text) = block_string(host, level, pos).filter(|s| id_of(s) == ID) {
            let new = crate::replace_prop_in_state_str(&text, "written", if written { "true" } else { "false" });
            if new != text {
                write_state(host, level, pos, &new);
            }
        }
    }
}

struct ClipboardPart;

/// The way it faces away from what holds it.
fn connected(state: &str) -> Dir {
    if state.contains("face=ceiling") {
        Dir::Down
    } else if state.contains("face=floor") {
        Dir::Up
    } else {
        crate::gearshifts::prop(state, "facing").and_then(crate::observers::dir).unwrap_or(Dir::North)
    }
}

/// `canSurvive`: anything that can't be replaced holds it.
fn holds(level: &dyn LevelHost, pos: Pos, side: Dir) -> bool {
    let on = crate::chain_conveyor::add(pos, side.vector());
    let there = level.block_state(on);
    there.is_some_and(|s| !level.block_states().replaceable(s).unwrap_or(false))
}

impl BlockPart for ClipboardPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::CanSurvive), Some(HookId::UpdateShape)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let at = event.context.pos;
        let pos = [at.x, at.y, at.z];
        let PlacementSource::Player { yaw, pitch, .. } = event.context.source else { return None };
        let clicked = dir_from_api(event.context.face);
        let looks = crate::observers::looks_from(yaw, pitch, (!event.context.replace_clicked).then_some(clicked));
        let Some(to) = looks.into_iter().find(|side| holds(level, pos, *side)) else { return Some(None) };
        let towards = crate::horizontal_from_yaw(yaw).opposite();
        let (face, facing) = match to {
            Dir::Up => ("ceiling", towards),
            Dir::Down => ("floor", towards),
            side => ("wall", side.opposite()),
        };
        let states = level.block_states();
        let mut state = event.state.with(&states, "face", face).ok()?;
        state = state.with(&states, "facing", facing.name()).ok()?;
        Some(state.with(&states, "waterlogged", crate::fixtures::wet(level, pos)).ok())
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let text = level.state_string(event.state)?;
        Some(holds(level, [event.pos.x, event.pos.y, event.pos.z], connected(&text).opposite()))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let to = connected(&text).opposite();
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let loose = dir_from_api(event.direction) == to && !holds(&*level, pos, to);
        loose.then(|| level.block_state_id("minecraft:air"))?
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let block = registrar.block_key(ID);
    registrar.block_part(block, ClipboardPart);
    let item = registrar.item_key(ID);
    let part: Arc<dyn ItemPart> = Arc::new(ClipboardItem);
    registrar.attach_item_part(item, "create_clipboard", part);
}

// ---------------------------------------------------------------------------------------------
// The item
// ---------------------------------------------------------------------------------------------

struct ClipboardItem;

fn sneaks(side: &HostSide<'_>, player: u128) -> bool {
    match side {
        HostSide::Server(h) => h.player(player).and_then(|p| p.is_secondary_use_active(&**h)).unwrap_or(false),
        HostSide::Client(h) => h.is_key_down("key.keyboard.left.shift"),
    }
}

/// `ClipboardBlockItem.use`
fn use_it(side: HostSide<'_>, player: u128, stack: &ItemStack) {
    match side {
        HostSide::Client(host) => crate::clipboard_screen::open(&*host, Some(stack), None),
        HostSide::Server(host) => {
            let Some(player) = host.player(player) else { return };
            let Some((slot, held)) = hand_stack(&*host, player).filter(|(_, s)| is(&*host, s)) else { return };
            let _ = player.set_item_cooldown(host, ID, COOLDOWN);
            let content = Content { kind: Kind::Editing, ..Content::of(&*host, &held).unwrap_or_default() };
            if let Some(new) = with_content(&*host, &held, Some(&content)) {
                let _ = player.set_inventory_slot(host, slot, Some(new));
            }
        }
    }
}

#[mod_api::horizon_mod]
impl ItemPart for ClipboardItem {
    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let _in = dims::at_side(&side);
        if event.hand != Hand::Main || sneaks(&side, event.player) {
            return None;
        }
        use_it(side, event.player, event.stack);
        Some(InteractionResult::Success)
    }

    fn use_item(&self, side: HostSide<'_>, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        let _in = dims::at_side(&side);
        if event.hand != Hand::Main {
            return None;
        }
        use_it(side, event.player, event.stack);
        Some(InteractionResult::Success)
    }
}

// ---------------------------------------------------------------------------------------------
// `ClipboardCloneable`
// ---------------------------------------------------------------------------------------------

/// The value a machine is set to: under which name it is copied, its row and its value.
fn value_at(host: &dyn Host, st: &CreateState, pos: Pos) -> Option<(&'static str, Setting)> {
    let option = |key, value| Some((key, Setting { row: 0, value }));
    if let Some(tunnel) = st.tunnels.get(pos).filter(|t| t.has_distribution()) {
        return option("SelectionMode", tunnel.mode as i32);
    }
    if let Some(arm) = st.storage.arms.get(&pos) {
        return option("SelectionMode", arm.mode as i32);
    }
    if let Some(mill) = st.storage.windmills.get(&pos) {
        let key = match mill.kind() {
            crate::windmills::Kind::Windmill => "RotationDirection",
            crate::windmills::Kind::Mechanical => "MovementMode",
            crate::windmills::Kind::Clockwork => "ClockHands",
        };
        return option(key, mill.setting());
    }
    if let Some(actuator) = st.storage.actuators.get(&pos) {
        return option("MovementMode", actuator.setting());
    }
    if let Some(engine) = st.storage.steam.engines.get(&pos) {
        return option("RotationDirection", i32::from(engine.ccw));
    }
    if let Some(diode) = crate::redstone::redstone().diodes.get(&pos) {
        let (row, value) = diode.setting();
        return Some(("Timings", Setting { row, value }));
    }
    if let Some(node) = st.kinetics.nodes.get(&pos) {
        if crate::valves::is(&node.block_id) {
            let (row, value) = crate::valves::get(pos).setting();
            return Some(("Settings", Setting { row, value }));
        }
        if matches!(node.block_id.as_str(), "create:creative_motor" | "create:rotation_speed_controller") {
            return Some(("Speed", Setting::from_rpm(node.source_rpm)));
        }
    }
    let above_belt = st.belts.segment([pos[0], pos[1] - 1, pos[2]]).is_some();
    let amount = |up_to: bool, count: u32| Some(("Filtering", Setting { row: i32::from(!up_to), value: count as i32 }));
    if let Some(funnel) = st.funnels.get(pos).filter(|f| f.state.brass && f.count_visible(host, above_belt)) {
        return amount(funnel.up_to, funnel.count);
    }
    if let Some(chute) = st.storage.chutes.get(pos).filter(|c| c.count_visible()) {
        return amount(chute.filter.up_to, chute.filter.count);
    }
    let cloth = st.cloths.all.get(&pos).filter(|c| c.price.is_some())?;
    amount(true, cloth.amount)
}

/// `setValueSettings`, by what the machine's own board would send.
fn set_value(st: &mut CreateState, pos: Pos, key: &str, Setting { row, value }: Setting) {
    let change = match key {
        "SelectionMode" if st.storage.arms.contains_key(&pos) => {
            FilterChange::ArmMode(crate::engine::mechanical_arm::SelectionMode::from_index(value))
        }
        "SelectionMode" => FilterChange::TunnelMode(crate::tunnels::Mode::from_index(value)),
        "MovementMode" | "RotationDirection" | "ClockHands" => FilterChange::BearingSetting(value),
        "Timings" => FilterChange::Interval(row, value),
        "Chassis" => return crate::chassis::paste(pos, value),
        "Settings" => FilterChange::Valve(row, value),
        "Speed" => {
            st.kinetics.set_motor_rpm(pos, Setting { row, value: value.max(1) }.to_rpm());
            st.kinetics.recompute();
            return;
        }
        _ if st.cloths.all.contains_key(&pos) => FilterChange::Price(value.max(1) as u32),
        _ => FilterChange::Amount { count: value.max(1) as u32, up_to: row == 0 },
    };
    st.pending_filters.push((pos, change));
}

/// The parts of the machine at `pos` that can be copied. None when it has none at all, and the
/// clipboard does its usual thing. A Factory Gauge takes the click and gives nothing.
fn copy(host: &dyn Host, st: &CreateState, pos: Pos, side: Dir, text: &str) -> Option<Compound> {
    let mut all = Compound::new();
    let mut valid = st.gauges.all.0.contains_key(&pos);
    let chassis = crate::chassis::of_state(text).map(|_| ("Chassis", Setting { row: 0, value: crate::chassis::copied(pos) }));
    if let Some((key, Setting { row, value })) = chassis.or_else(|| value_at(host, st, pos)) {
        let mut c = Compound::new();
        put_int(&mut c, "Value", value);
        put_int(&mut c, "Row", row);
        put(&mut all, key, Tag::Compound(c));
    }
    if let Some(filter) = funnel_hooks::filter_slot(host, st, pos, side) {
        let mut c = child(&all, "Filtering").cloned().unwrap_or_default();
        let saved = filter.and_then(|f| f.to_saved_nbt(host)).unwrap_or_default();
        put(&mut c, "Filter", Tag::Compound(saved));
        put(&mut all, "Filtering", Tag::Compound(c));
    }
    let redstone = crate::redstone::redstone();
    if let Some(link) = redstone.links.get(&pos) {
        let mut c = Compound::new();
        for (key, item) in ["First", "Last"].into_iter().zip(&link.items) {
            let saved = item.as_ref().and_then(|i| i.to_saved_nbt(host)).unwrap_or_default();
            put(&mut c, key, Tag::Compound(saved));
        }
        put(&mut all, "Frequencies", Tag::Compound(c));
    }
    if redstone.diodes.contains_key(&pos) {
        let mut c = Compound::new();
        put_bool(&mut c, "Inverted", text.contains("inverted=true"));
        put(&mut all, "Block", Tag::Compound(c));
    }
    valid |= !all.is_empty();
    valid.then_some(all)
}

const KEYS: [&str; 11] = [
    "SelectionMode", "MovementMode", "RotationDirection", "Timings", "Settings", "Speed", "Filtering", "Frequencies",
    "Block", "Chassis", "ClockHands",
];

/// `readFromClipboard` of each part, simulated: whether any of what was copied fits here.
fn fits(there: &Compound, copied: &Compound) -> bool {
    KEYS.iter().any(|key| child(there, key).is_some() && child(copied, key).is_some_and(|c| !c.is_empty()))
}

fn deny(host: &mut dyn ServerHost, player: PlayerRef) {
    let entity = player.entity();
    if let (Some(level), Some(at)) = (entity.level(&*host), entity.position(&*host)) {
        let _ = level.play_sound(host, "create:deny", at.map(f64::floor), SoundSource::Players, 1.0, 1.0);
    }
}

/// `FilteringBehaviour.readFromClipboard`: a filter item is taken from the player, any of its kind.
fn paste_filter(host: &mut dyn ServerHost, pos: Pos, side: Dir, player: PlayerRef, saved: &Compound) -> bool {
    let copied = ItemStack::from_saved_nbt(&*host, saved);
    let id = copied.as_ref().and_then(|s| resolve_item_id(&*host, s.item()));
    let survival = !player.is_creative(&*host).unwrap_or(false);
    let refund = {
        let Ok(st) = state().lock() else { return false };
        funnel_hooks::filter_slot(&*host, &st, pos, side).flatten()
    };
    let special = |id: &Option<String>| id.as_deref().is_some_and(filters::is_filter);
    let refund_id = refund.as_ref().and_then(|s| resolve_item_id(&*host, s.item()));
    let refund = refund.filter(|_| survival && special(&refund_id));
    let same = refund.is_some() && refund_id == id;
    if survival && special(&id) && !same {
        let slots = player.inventory_slots(&*host).unwrap_or_default();
        let kind = copied.as_ref().map(ItemStack::item);
        let mut found: Vec<_> = slots.into_iter().filter(|(_, s)| Some(s.item()) == kind).collect();
        found.sort_by_key(|(_, s)| s.components().is_some());
        let Some((slot, mut stack)) = found.into_iter().next() else {
            let given = copied.as_ref().and_then(|s| s.display_name_plain(&*host)).filter(|n| !n.is_empty());
            let key = format!("item.{}", id.as_deref().unwrap_or_default().replace(':', "."));
            let name = given.map_or_else(|| Text::translate(key, Vec::new()), Text::literal);
            let name = colored(name, "white");
            let key = "create.logistics.filter.requires_item_in_inventory";
            let line = colored(Text::translate_with_fallback(key, "%s required in inventory", vec![name]), "red");
            let _ = player.action_bar(host, line);
            deny(host, player);
            return false;
        };
        let left = stack.count() - 1;
        let rest = (left > 0 && stack.set_count(left).is_ok()).then_some(stack);
        let _ = player.set_inventory_slot(host, slot, rest);
    }
    if let Some(refund) = refund.filter(|_| !same) {
        let _ = player.give_stack(host, refund);
    }
    let Ok(mut st) = state().lock() else { return false };
    funnel_hooks::put_filter(&*host, &mut st, pos, side, copied, id.as_deref())
}

fn paste(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, side: Dir, player: PlayerRef, there: &Compound, copied: &Compound) -> bool {
    let mut done = false;
    for key in KEYS {
        let (Some(has), Some(new)) = (child(there, key), child(copied, key)) else { continue };
        if let (Some(value), Some(row), Some(_)) = (int(new, "Value"), int(new, "Row"), int(has, "Value"))
            && let Ok(mut st) = state().lock()
        {
            set_value(&mut st, pos, key, Setting { row, value });
            done = true;
        }
        match key {
            "Filtering" => {
                if let Some(filter) = child(new, "Filter") {
                    done |= paste_filter(host, pos, side, player, filter);
                }
            }
            "Frequencies" => {
                for (i, name) in ["First", "Last"].into_iter().enumerate() {
                    let item = child(new, name).and_then(|c| ItemStack::from_saved_nbt(&*host, c));
                    crate::redstone::set_frequency(&*host, pos, i, item);
                }
                done = true;
            }
            "Block" => {
                if flag(has, "Inverted") != flag(new, "Inverted")
                    && let Some(text) = block_string(host, level, pos)
                {
                    let value = if flag(new, "Inverted") { "true" } else { "false" };
                    write_state(host, level, pos, &crate::replace_prop_in_state_str(&text, "inverted", value));
                }
                done = true;
            }
            _ => {}
        }
    }
    done
}

/// Whether a click at `pos` with a clipboard copies from there or pastes to there: both sides.
pub fn takes_click(host: &dyn Host, st: &CreateState, held: Option<&ItemStack>, pos: Pos, side: Dir, text: &str) -> bool {
    held.is_some_and(|s| is(host, s))
        && (st.clipboards.all.contains_key(&pos) || copy(host, st, pos, side, text).is_some())
}

/// `interact` on the server. True when the click ends here.
pub fn interact(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, side: Dir, player: PlayerRef, pasting: bool) -> bool {
    let Some((slot, held)) = hand_stack(&*host, player).filter(|(_, s)| is(&*host, s)) else { return false };
    if player.is_spectator(&*host) == Some(true) || player.is_secondary_use_active(&*host) == Some(true) {
        return false;
    }
    let Some(text) = block_string(host, level, pos) else { return false };
    let mut content = Content::of(&*host, &held).unwrap_or_default();
    let (board, there) = {
        let Ok(st) = state().lock() else { return false };
        (st.clipboards.all.get(&pos).cloned(), copy(&*host, &st, pos, side, &text))
    };
    let save = |host: &mut dyn ServerHost, content: &Content| {
        if let Some(new) = with_content(&*host, &held, Some(content)) {
            let _ = player.set_inventory_slot(host, slot, Some(new));
        }
    };
    if let Some(board) = board {
        let from = board.and_then(|s| Content::of(&*host, &s)).unwrap_or_default();
        if merge(&mut content.pages, &from.pages) {
            content.kind = Kind::Written;
        }
        save(host, &content);
        tell(host, player.uuid(), "clipboard.copied_from_clipboard", "Added entries from Clipboard", "green");
        return true;
    }
    if pasting && content.copied.is_none() {
        return false;
    }
    let Some(there) = there else { return false };
    let done = match content.copied.as_ref().filter(|_| pasting) {
        Some(copied) => paste(host, level, pos, side, player, &there, &copied.clone()),
        None => !there.is_empty(),
    };
    if !done {
        return true;
    }
    let name = colored(Text::translate(format!("block.{}", id_of(&text).replace(':', ".")), Vec::new()), "white");
    let (key, plain) = if pasting {
        ("create.clipboard.pasted_to", "Applied settings to %s")
    } else {
        ("create.clipboard.copied_from", "Copying settings from %s")
    };
    let _ = player.action_bar(host, colored(Text::translate_with_fallback(key, plain, vec![name]), "green"));
    if !pasting {
        content.kind = Kind::Written;
        content.copied = Some(there);
        save(host, &content);
    }
    true
}

/// `PackagePortBlockEntity.addAddressToClipboard`
pub fn add_address(host: &mut dyn ServerHost, player: PlayerRef, address: &str) {
    let Some((slot, held)) = hand_stack(&*host, player).filter(|(_, s)| is(&*host, s)) else { return };
    let mut content = Content::of(&*host, &held).unwrap_or_default();
    let known = |e: &Entry| e.text == format!("#{address}") || e.text == format!("# {address}");
    if address.trim().is_empty() || content.pages.iter().flatten().any(known) {
        return;
    }
    append(&mut content.pages, Entry::new(format!("#{address}")));
    content.kind = Kind::Written;
    let name = Text::literal(address.to_owned());
    let line = Text::translate_with_fallback("create.clipboard.address_added", "'%s' added to Clipboard", vec![name]);
    let _ = player.action_bar(host, line);
    if let Some(new) = with_content(&*host, &held, Some(&content)) {
        let _ = player.set_inventory_slot(host, slot, Some(new));
    }
}

/// `clientTick`: what a click with the clipboard would do to the block under the crosshair.
pub fn hover_tip(host: &dyn ClientHost) -> Option<Vec<String>> {
    let CrosshairTarget::Block { pos, hit, state: block, .. } = host.crosshair_target()? else { return None };
    let held = host.local_held_stack(Hand::Main).filter(|s| is(host, s))?;
    let words = |key: &str, button: &str| {
        let key = format!("create.clipboard.{key}");
        let label = host.mapping(button).ok().flatten().map(|m| m.label);
        let name = label.and_then(|l| host.text_string(&l).ok()).unwrap_or_default();
        host.translate(&key).unwrap_or(key).replace("%1$s", &name)
    };
    let pos = [pos.x, pos.y, pos.z];
    let text = host.block_state_string(block)?;
    let st = state().lock().ok()?;
    let mut tip = vec![words("actions", "")];
    if st.clipboards.all.contains_key(&pos) {
        tip.push(words("copy_other_clipboard", "key.use"));
        return Some(tip);
    }
    let content = Content::of(host, &held)?;
    let there = copy(host, &st, pos, Dir::from_vector(hit.face)?, &text)?;
    if !there.is_empty() {
        tip.push(words("to_copy", "key.use"));
    }
    if content.copied.is_some_and(|c| fits(&there, &c)) {
        tip.push(words("to_paste", "key.attack"));
    }
    (tip.len() > 1).then_some(tip)
}

/// `AddressEditBoxHelper.createSuggestions`: the addresses on the clipboards the player carries and
/// on those within 32 blocks.
pub fn addresses(host: &dyn ClientHost, st: &CreateState, local: Option<&str>) -> Vec<String> {
    let mut stacks: Vec<_> = host.local_inventory().unwrap_or_default().into_iter().take(36).flatten().collect();
    stacks.retain(|s| is(host, s));
    if let Some(eye) = host.local_player().and_then(|p| p.entity().position(host)) {
        let near = |pos: &Pos| (0..3).map(|i| (f64::from(pos[i]) + 0.5 - eye[i]).powi(2)).sum::<f64>() <= 1024.0;
        stacks.extend(st.clipboards.all.iter().filter(|(pos, _)| near(pos)).filter_map(|(_, s)| s.clone()));
    }
    let contents = stacks.iter().filter_map(|s| Content::of(host, s));
    let mut all: Vec<String> = local.map(str::to_owned).into_iter().collect();
    for entry in contents.flat_map(|c| c.pages).flatten().filter(|e| !e.checked) {
        if let Some(address) = entry.address()
            && !all.iter().any(|a| a == address)
        {
            all.push(address.to_owned());
        }
    }
    all
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn entries_go_on_the_first_page_with_room() {
        let mut to = vec![vec![Entry::new("a"); 12], vec![Entry::new("b")]];
        let from = vec![vec![Entry::new("a"), Entry { checked: true, ..Entry::new("c") }]];
        assert!(merge(&mut to, &from));
        assert_eq!(to[1].iter().map(|e| (e.text.as_str(), e.checked)).collect::<Vec<_>>(), [("b", false), ("c", true)]);
        assert!(!merge(&mut to, &from));
        for i in 0..11 {
            append(&mut to, Entry::new(i.to_string()));
        }
        assert_eq!((to[1].len(), to[2].len()), (12, 1));
    }

    #[test]
    fn edges_go_around_joined_boxes() {
        assert_eq!(edges(&[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]).len(), 12);
        // Two halves of one cube, and an L.
        assert_eq!(edges(&[[0.0, 0.0, 0.0, 0.5, 1.0, 1.0], [0.5, 0.0, 0.0, 1.0, 1.0, 1.0]]).len(), 12);
        assert_eq!(edges(&[[0.0, 0.0, 0.0, 1.0, 0.5, 1.0], [0.0, 0.5, 0.0, 0.5, 1.0, 1.0]]).len(), 18);
    }

    #[test]
    fn a_hash_makes_an_address() {
        assert_eq!(Entry::new("# Main Base ").address(), Some("Main Base"));
        assert_eq!(Entry::new("#").address(), None);
        assert_eq!(Entry::new("Main").address(), None);
    }

    #[test]
    fn only_what_both_have_fits() {
        let with = |key: &str| {
            let (mut all, mut c) = (Compound::new(), Compound::new());
            put_int(&mut c, "Value", 3);
            put(&mut all, key, Tag::Compound(c));
            all
        };
        assert!(fits(&with("Speed"), &with("Speed")));
        assert!(!fits(&with("Speed"), &with("Timings")));
    }
}
