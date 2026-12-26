//! The Redstone Requester from Create 6.0.10: sends the order it was given whenever a redstone
//! signal arrives, and its `RedstoneRequesterScreen`.
use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Instant;

use mod_api::{
    AnalogOutputEvent, BlockPart, ClientHost, Compound, HasAnalogOutputEvent, HookId, Host, ItemStack, LevelHost,
    LevelRef, NeighbourUpdate, ParticleOptions, ScreenRenderPostEvent, ScreenView, ServerHost,
    ShouldCheckWeakPowerEvent, SoundSource, Tag, Text,
};

use crate::belt_hooks::block_string;
use crate::dims::{self, PerLevel};
use crate::engine::kinetics::Pos;
use crate::engine::transport::Stack;
use crate::belt_hooks::to_stack;
use crate::persistence::{child, put, put_bool, put_text, text};
use crate::stock::Summary;
use crate::stock_hooks::{Ask, colored, id_tag, network_of};
use crate::addresses::{self, AddressBox};
use crate::stock_screen::{SHIFT, alpha, centred, inside, line, play, tooltip};
use crate::{CreateState, resolve_item_id, state};

pub const ID: &str = "create:redstone_requester";
const SLOTS: usize = 9;
/// `isTooBusyFor(REDSTONE)`
const BUSY: usize = 20;
/// `AutoRequestData.readFromItem`
const REACH: f64 = 128.0;

#[derive(Clone, Debug, Default)]
pub struct Requester {
    pub freq: u128,
    /// `encodedRequest` and `encodedTargetAdress`
    pub order: Order,
    /// `allowPartialRequests`
    pub partial: bool,
    pub powered: bool,
    /// `lastRequestSucceeded`
    pub success: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Order {
    pub items: Vec<Stack<ItemStack>>,
    pub address: String,
}

/// `triggerRequest`: whether to send, and whether anything will come. None when nothing was asked.
fn check<T: Clone + PartialEq>(order: &[Stack<T>], stock: &Summary<T>, partial: bool) -> Option<(bool, bool)> {
    if order.is_empty() {
        return None;
    }
    let mut whole = Summary::default();
    for stack in order {
        whole.add(stack);
    }
    let mut any = false;
    for entry in &whole.entries {
        if stock.count_of(&entry.payload) >= entry.count {
            any = true;
        } else if !partial {
            return Some((false, false));
        }
    }
    Some((true, any))
}

// ---------------------------------------------------------------------------------------------
// The block
// ---------------------------------------------------------------------------------------------

/// The comparator signal of each Requester.
static SIGNALS: PerLevel<Option<HashMap<Pos, u8>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

pub struct RequesterPart;

impl BlockPart for RequesterPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::HasAnalogOutput), Some(HookId::AnalogOutput), Some(HookId::ShouldCheckWeakPower)]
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

    fn should_check_weak_power(&self, _level: &dyn LevelHost, event: &mut ShouldCheckWeakPowerEvent) {
        event.check = false;
    }
}

pub fn forget_world() {
    *SIGNALS.lock() = None;
}

#[derive(Default)]
pub struct Writes {
    powered: Vec<(Pos, bool)>,
    comparators: Vec<Pos>,
    sounds: Vec<(Pos, &'static str, f32, f32)>,
}

/// `onRedstonePowerChanged` for each Requester. Adds what lights up to `flashes`.
pub fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    writes: &mut Writes,
    flashes: &mut Vec<Pos>,
) {
    let all: Vec<_> = st.stock.requesters.iter().map(|(&pos, r)| (pos, r.powered)).collect();
    for (pos, was) in all {
        let powered = level.has_neighbor_signal(&*host, pos);
        if powered == was {
            continue;
        }
        let Some(requester) = st.stock.requesters.get_mut(&pos) else { continue };
        requester.powered = powered;
        requester.success = false;
        writes.powered.push((pos, powered));
        if !powered {
            continue;
        }
        let Requester { freq, order, partial, .. } = requester.clone();
        // `getAccurateSummary`
        let stock = crate::stock_hooks::fresh_summary(host, level, st, freq);
        let Some((send, any)) = check(&order.items, &stock, partial) else { continue };
        if send {
            crate::stock_hooks::request(host, level, st, freq, (&order.items, &[]), &order.address, BUSY, flashes);
            if let Some(requester) = st.stock.requesters.get_mut(&pos) {
                requester.success = true;
            }
        }
        // `playEffect`
        if any {
            writes.sounds.push((pos, "create:confirm", 0.5, 1.5));
            flashes.push(pos);
        } else {
            writes.sounds.push((pos, "create:deny", 0.5, 1.0));
            st.stock.denied.push(pos);
        }
    }
    let mut signals = SIGNALS.lock();
    let signals = signals.get_or_insert_default();
    signals.retain(|pos, _| st.stock.requesters.contains_key(pos));
    for (&pos, requester) in &st.stock.requesters {
        let signal = if requester.success { 15 } else { 0 };
        if signals.insert(pos, signal).unwrap_or(0) != signal {
            writes.comparators.push(pos);
        }
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for (pos, powered) in writes.powered {
        if let Some(state) = block_string(host, level, pos).filter(|s| s.starts_with(ID)) {
            let new = crate::replace_prop_in_state_str(&state, "powered", if powered { "true" } else { "false" });
            crate::belt_hooks::set_state(host, level, pos, &new);
        }
    }
    for pos in writes.comparators {
        if let Some(state) = level.block_state(host, pos) {
            let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal);
        }
    }
    for (pos, sound, volume, pitch) in writes.sounds {
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, sound, at, SoundSource::Blocks, volume, pitch);
    }
}

// ---------------------------------------------------------------------------------------------
// The item: `AutoRequestData`
// ---------------------------------------------------------------------------------------------

const DATA: &str = "minecraft:custom_data";
const REQUEST: &str = "AutoRequest";

pub fn write_order(host: &dyn Host, order: &Order) -> Compound {
    let mut c = Compound::new();
    let items = order.items.iter().filter_map(|stack| {
        let mut entry = Compound::new();
        put(&mut entry, "item_stack", Tag::Compound(stack.payload.to_saved_nbt(host)?));
        crate::persistence::put_int(&mut entry, "count", stack.count as i32);
        Some(entry)
    });
    put(&mut c, "EncodedRequest", crate::persistence::list(items));
    put_text(&mut c, "EncodedAddress", &order.address);
    c
}

pub fn read_order(host: &dyn Host, c: &Compound) -> Order {
    let items = crate::persistence::children(c, "EncodedRequest").filter_map(|entry| {
        let item = ItemStack::from_saved_nbt(host, child(entry, "item_stack")?)?;
        let count = crate::persistence::int(entry, "count").and_then(|n| u32::try_from(n).ok())?;
        Some(Stack { count, ..to_stack(host, &item)? })
    });
    Order { items: items.collect(), address: text(c, "EncodedAddress").unwrap_or_default() }
}

/// `programRequester`: the item in hand remembers the order, and the ticker it came from.
/// A Table Cloth has no network of its own.
pub fn program(host: &dyn Host, stack: &ItemStack, freq: Option<u128>, order: &Order, ticker: Pos) -> Option<ItemStack> {
    let mut saved = stack.to_saved_nbt(host)?;
    let mut components = child(&saved, "components").cloned().unwrap_or_default();
    let mut request = write_order(host, order);
    put(&mut request, "Target", Tag::IntArray(ticker.to_vec()));
    let mut data = Compound::new();
    if let Some(freq) = freq {
        put(&mut data, "Freq", id_tag(freq));
    }
    put(&mut data, REQUEST, Tag::Compound(request));
    put(&mut components, DATA, Tag::Compound(data));
    put(&mut saved, "components", Tag::Compound(components));
    let mut stack = ItemStack::from_saved_nbt(host, &saved)?;
    stack.set_glint_override(host, Some(true));
    Some(stack)
}

/// What a programmed item asks for, and the ticker it came from.
pub fn programmed(host: &dyn Host, stack: &ItemStack) -> Option<(Order, Pos)> {
    let saved = stack.to_saved_nbt(host)?;
    let request = child(child(child(&saved, "components")?, DATA)?, REQUEST)?;
    let ticker = match crate::persistence::get(request, "Target")? {
        Tag::IntArray(v) => v.to_vec().try_into().ok()?,
        _ => return None,
    };
    Some((read_order(host, request), ticker))
}

/// Whether the ticker is close enough: only the message says so.
pub fn in_reach(requester: Pos, ticker: Pos) -> bool {
    let far: f64 = (0..3).map(|i| f64::from(ticker[i] - requester[i]).powi(2)).sum();
    far < REACH * REACH
}

/// `appendRequesterTooltip`
pub fn item_lines(host: &dyn ClientHost, stack: &ItemStack) -> Option<Vec<Text>> {
    if resolve_item_id(host, stack.item()).as_deref() != Some(ID) || network_of(host, stack).is_none() {
        return None;
    }
    programmed(host, stack).map(|(order, _)| order_lines(host, &order))
}

pub fn order_lines(host: &dyn ClientHost, order: &Order) -> Vec<Text> {
    let clear = "create.logistically_linked.tooltip_clear";
    let items = order.items.iter().map(|s| format!("{} x{}", host.hover_name(&s.payload), s.count));
    let mut lines: Vec<_> = items.map(|text| colored(Text::literal(text), "gray")).collect();
    let clear = Text::translate_with_fallback(clear, "Place in crafting grid to reset", Vec::new());
    lines.push(colored(clear, "dark_gray"));
    lines
}

// ---------------------------------------------------------------------------------------------
// The screen
// ---------------------------------------------------------------------------------------------

const SHEET: &str = "create:gui/requester";
const INVENTORY: &str = "create:gui/player_inventory";
const SIZE: [f32; 2] = [232.0, 120.0];
const INVENTORY_HEIGHT: f32 = 108.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    Closing,
}

pub struct Ui {
    pos: Pos,
    stage: Stage,
    opened: Instant,
    ticks: u32,
    /// `ghostInventory`, each with its amount.
    slots: [Option<Stack<ItemStack>>; SLOTS],
    address: AddressBox,
    focused: bool,
    partial: bool,
    /// The inventory slot whose item the mouse carries.
    carried: Option<usize>,
    /// Inventory slots to swap at the next tick.
    swap: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Ghost(usize),
    /// As `Inventory` counts: the hotbar first.
    Player(usize),
    Address,
    Partial,
    Whole,
    Confirm,
}

fn corner([w, h]: [f32; 2]) -> [f32; 2] {
    [((w - SIZE[0]) / 2.0).trunc(), ((h - SIZE[1] - INVENTORY_HEIGHT) / 2.0).trunc()]
}

fn ghost_at([x, y]: [f32; 2], i: usize) -> [f32; 2] {
    [x + 27.0 + 20.0 * i as f32, y + 28.0]
}

fn player_at([x, y]: [f32; 2], slot: usize) -> [f32; 2] {
    let left = x + 5.0 + 18.0 * (slot % 9) as f32;
    [left, y + 142.0 + if slot < 9 { 58.0 } else { 18.0 * (slot / 9 - 1) as f32 }]
}

fn button_at([x, y]: [f32; 2], spot: Spot) -> [f32; 2] {
    let left = match spot {
        Spot::Partial => 12.0,
        Spot::Whole => 30.0,
        _ => SIZE[0] - 30.0,
    };
    [x + left, y + SIZE[1] - 25.0]
}

fn spot(at: [f32; 2], mouse: [f32; 2]) -> Option<Spot> {
    let over = |[x, y]: [f32; 2], w, h| inside(mouse, [x, y, w, h]);
    (0..SLOTS)
        .map(|i| (Spot::Ghost(i), ghost_at(at, i)))
        .chain((0..36).map(|i| (Spot::Player(i), player_at(at, i))))
        .find(|(_, p)| over(*p, 16.0, 16.0))
        .map(|(spot, _)| spot)
        .or_else(|| over([at[0] + 55.0, at[1] + 68.0], 110.0, 10.0).then_some(Spot::Address))
        .or_else(|| {
            [Spot::Partial, Spot::Whole, Spot::Confirm].into_iter().find(|s| over(button_at(at, *s), 18.0, 18.0))
        })
}

impl Ui {
    fn new(pos: Pos, requester: &Requester) -> Self {
        let mut items = requester.order.items.iter().cloned();
        Self {
            pos,
            stage: Stage::Opening,
            opened: Instant::now(),
            ticks: 0,
            slots: std::array::from_fn(|_| items.next().map(|s| Stack { count: s.count.max(1), ..s })),
            address: AddressBox::new(requester.order.address.clone()),
            focused: false,
            partial: requester.partial,
            carried: None,
            swap: None,
        }
    }

    /// `mouseScrolled`
    fn scroll(&mut self, slot: usize, up: bool, shift: bool) {
        if let Some(stack) = self.slots[slot].as_mut() {
            let step = if shift { 10 } else { 1 };
            let count = if up { stack.count + step } else { stack.count.saturating_sub(step) };
            stack.count = count.clamp(1, 256);
        }
    }

    fn put(&mut self, slot: usize, item: Option<Stack<ItemStack>>) {
        // The amount belongs to the slot, until the slot is empty.
        let count = self.slots[slot].as_ref().map_or(1, |s| s.count);
        self.slots[slot] = item.map(|s| Stack { count, ..s });
    }
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.requester_ui.is_some()
}

/// `use` on the client. The server says why nothing opens.
pub fn open(host: &dyn ClientHost, pos: Pos) {
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return };
    let Ok(mut st) = state().lock() else { return };
    let Some(requester) = st.stock.requesters.get(&pos) else { return };
    if st.stock.may_interact(requester.freq, player) {
        let mut ui = Ui::new(pos, requester);
        ui.address.known = crate::clipboard::addresses(host, &st, None);
        st.requester_ui = Some(ui);
    }
}

/// `RedstoneRequesterConfigurationPacket`
fn finish(st: &mut CreateState) {
    if let Some(ui) = st.requester_ui.take() {
        let order = Order { items: ui.slots.into_iter().flatten().collect(), address: ui.address.text.clone() };
        st.stock.asks.push(Ask::Configure { requester: ui.pos, order, partial: ui.partial });
    }
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let (stage, denied, swap, hit) = {
        let Ok(mut st) = state().lock() else { return };
        let denied = std::mem::take(&mut st.stock.denied);
        let there = st.requester_ui.as_ref().is_some_and(|ui| st.stock.requesters.contains_key(&ui.pos));
        let stage = st.requester_ui.as_mut().map(|ui| {
            ui.ticks += 1;
            std::mem::replace(&mut ui.stage, Stage::Open)
        });
        let swap = st.requester_ui.as_mut().and_then(|ui| ui.swap.take());
        let late = st.requester_ui.as_ref().is_some_and(|ui| !shown && ui.ticks > 3);
        let done = stage == Some(Stage::Closing) || stage == Some(Stage::Open) && late;
        if stage.is_some() && !there {
            st.requester_ui = None;
        } else if done {
            finish(&mut st);
        }
        (if there { stage } else { stage.map(|_| Stage::Closing) }, denied, swap, st.enchanted_hit_key)
    };
    if let Some((from, to)) = swap {
        host.swap_inventory_slots(from as u8, to as u8);
    }
    match stage {
        Some(Stage::Opening) => {
            host.mod_screen_open("create");
        }
        Some(Stage::Closing) => host.mod_screen_close("create"),
        _ => {}
    }
    if let Some(hit) = hit.filter(|_| !denied.is_empty()) {
        for pos in denied {
            let at = [f64::from(pos[0]) + 0.5, f64::from(pos[1]) + 1.5, f64::from(pos[2]) + 0.5];
            host.add_particle(&ParticleOptions::simple(hit), at, [0.0; 3]);
        }
    }
}

pub fn screen_closing(host: &dyn ClientHost) {
    if let Ok(mut st) = state().lock()
        && is_open(host, &st)
    {
        finish(&mut st);
    }
}

fn words(host: &dyn ClientHost, key: &str, plain: &str) -> String {
    let key = format!("create.gui.{key}");
    host.translate(&key).filter(|f| *f != key).unwrap_or_else(|| plain.to_owned())
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.requester_ui else { return };
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    let [x, y] = corner([w, h]);
    let hovered = spot([x, y], mouse);
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    draw.sprite(SHEET, [16.0, 16.0, SIZE[0], SIZE[1]], [x + 3.0, y, SIZE[0], SIZE[1]], None);
    draw.sprite(INVENTORY, [0.0, 0.0, 176.0, 108.0], [x - 3.0, y + 124.0, 176.0, 108.0], None);
    let label = host.translate("container.inventory").unwrap_or_else(|| "Inventory".to_owned());
    draw.text(&label, [x + 5.0, y + 130.0], 0xFF40_4040, false);
    let title = host.translate("block.create.redstone_requester").unwrap_or_else(|| "Redstone Requester".to_owned());
    centred(draw, &title, x + 117.0, y + 4.0, 0xFF3D_3C48);
    if let Some(item) = mod_api::Identifier::parse(ID).ok().and_then(|id| host.item_key(&id)) {
        draw.item(item, [x + 245.0, y + 80.0], 48.0);
    }

    let blink = (ui.opened.elapsed().as_millis() / 300) % 2 == 0;
    ui.address.draw(draw, [x + 55.0, y + 68.0], 110.0, 0xFF55_5555, ui.focused, blink);

    let pressed = host.is_key_down("key.mouse.left");
    for (button, green, icon) in
        [(Spot::Partial, ui.partial, 2.0), (Spot::Whole, !ui.partial, 3.0), (Spot::Confirm, false, 0.0)]
    {
        let u = match (hovered == Some(button), pressed) {
            (true, true) => 36.0,
            (true, false) => 18.0,
            _ if green => 72.0,
            _ => 0.0,
        };
        let at = button_at([x, y], button);
        draw.sprite("create:gui/widgets", [u, 0.0, 18.0, 18.0], [at[0], at[1], 18.0, 18.0], None);
        let row = if button == Spot::Confirm { 1.0 } else { ICON_ROW };
        let src = [icon * 16.0, row * 16.0, 16.0, 16.0];
        draw.sprite("create:gui/icons", src, [at[0] + 1.0, at[1] + 1.0, 16.0, 16.0], None);
    }

    let inventory = host.local_inventory().unwrap_or_default();
    for (i, stack) in inventory.iter().take(36).enumerate() {
        if let Some(stack) = stack.as_ref().filter(|_| ui.carried != Some(i)) {
            let at = player_at([x, y], i);
            draw.item_stack(stack, at, 16.0);
            draw.gui_draw_item_decorations_with(stack, at, None);
        }
    }
    for (i, stack) in ui.slots.iter().enumerate() {
        if let Some(stack) = stack {
            let at = ghost_at([x, y], i);
            draw.item_stack(&stack.payload, at, 16.0);
            draw.gui_draw_item_decorations_with(&stack.payload, at, Some(&stack.count.to_string()));
        }
    }
    ui.address.draw_over(host, draw, address_spot([x, y]), mouse);
    if let Some(at) = match hovered {
        Some(Spot::Ghost(i)) => Some(ghost_at([x, y], i)),
        Some(Spot::Player(i)) => Some(player_at([x, y], i)),
        _ => None,
    } {
        draw.fill([at[0], at[1], 16.0, 16.0], alpha(0xFF_FFFF, 0.5));
    }
    if let Some(stack) = ui.carried.and_then(|i| inventory.get(i)?.as_ref()) {
        let at = mouse.map(|v| v - 8.0);
        draw.item_stack(stack, at, 16.0);
        draw.gui_draw_item_decorations_with(stack, at, None);
        return;
    }

    let blue = |text: String| line(text, "#5391E1", false);
    let hint = |key: &str, plain: &str| line(words(host, key, plain), "dark_gray", true);
    let lines = match hovered {
        Some(Spot::Ghost(i)) => {
            let Some(stack) = &ui.slots[i] else { return };
            let name = format!("{} x{}", host.hover_name(&stack.payload), stack.count);
            vec![
                blue(words(host, "factory_panel.send_item", "Send %1$s").replace("%1$s", &name)),
                hint("factory_panel.scroll_to_change_amount", "Scroll to change amount"),
                hint("scrollInput.shiftScrollsFaster", "Shift to Scroll Faster"),
            ]
        }
        Some(Spot::Player(i)) => {
            let Some(stack) = inventory.get(i).cloned().flatten() else { return };
            // The tooltip hook wants the state.
            drop(st);
            tooltip(host, &stack)
        }
        Some(Spot::Address) if !ui.focused && ui.address.text.trim().is_empty() => {
            let gray = |key: &str, plain: &str| line(words(host, key, plain), "gray", false);
            vec![
                blue(words(host, "redstone_requester.requester_address", "Send order to...")),
                gray("redstone_requester.requester_address_tip", "Enter the address this"),
                gray("redstone_requester.requester_address_tip_1", "order should be send to."),
                hint("schedule.lmb_edit", "Left-Click to Edit"),
            ]
        }
        Some(Spot::Address) if !ui.focused => vec![
            blue(words(host, "redstone_requester.requester_address_given", "Sending order to")),
            line(format!("'{}'", ui.address.text), "gray", false),
        ],
        Some(Spot::Partial) => {
            vec![line(words(host, "redstone_requester.allow_partial", "Allow partial orders"), "white", false)]
        }
        Some(Spot::Whole) => {
            vec![line(words(host, "redstone_requester.dont_allow_partial", "Must send all items"), "white", false)]
        }
        _ => return,
    };
    let _ = draw.gui_tooltip(&lines, mouse);
}

fn address_spot(at: [f32; 2]) -> addresses::Spot {
    addresses::Spot { at: [at[0] + 55.0, at[1] + 68.0], size: [110.0, 10.0], above: false }
}

/// The row of `I_SEND_ONLY` in the icon sheet.
const ICON_ROW: f32 = 12.0;

fn with_ui<R>(host: &dyn ClientHost, act: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let mut st = state().lock().ok()?;
    if !is_open(host, &st) {
        return None;
    }
    st.requester_ui.as_mut().map(act)
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32, modifiers: u32) -> bool {
    let inventory = host.local_inventory().unwrap_or_default();
    let item = |slot: usize| to_stack(host, inventory.get(slot)?.as_ref()?);
    let over = spot(corner([screen.rect[2], screen.rect[3]]), screen.mouse);
    let clicked = with_ui(host, |ui| {
        let at = corner([screen.rect[2], screen.rect[3]]);
        if ui.focused && ui.address.click(host, address_spot(at), screen.mouse) {
            return false;
        }
        ui.focused = over == Some(Spot::Address);
        ui.address.follow(ui.focused);
        match over {
            Some(Spot::Address) if button == 1 => ui.address.clear(),
            Some(Spot::Ghost(i)) if modifiers & SHIFT != 0 => ui.slots[i] = None,
            Some(Spot::Ghost(i)) => {
                let carried = ui.carried.and_then(&item);
                ui.put(i, carried);
            }
            // `quickMoveStack`
            Some(Spot::Player(i)) if modifiers & SHIFT != 0 => {
                if let (Some(free), Some(stack)) = (ui.slots.iter().position(Option::is_none), item(i)) {
                    ui.put(free, Some(stack));
                }
            }
            Some(Spot::Player(i)) => match ui.carried.take() {
                Some(from) => ui.swap = Some((from, i)).filter(|_| from != i),
                None => ui.carried = inventory.get(i).and_then(|s| s.as_ref()).map(|_| i),
            },
            Some(Spot::Partial | Spot::Whole) => {
                ui.partial = over == Some(Spot::Partial);
                return true;
            }
            Some(Spot::Confirm) => {
                ui.stage = Stage::Closing;
                return true;
            }
            _ => {}
        }
        false
    });
    if clicked == Some(true) {
        play(host, "minecraft:ui.button.click", 0.25, 1.0);
    }
    clicked.is_some()
}

pub fn screen_scrolled(host: &dyn ClientHost, screen: &ScreenView<'_>, up: bool, shift: bool) -> bool {
    let over = spot(corner([screen.rect[2], screen.rect[3]]), screen.mouse);
    let at = corner([screen.rect[2], screen.rect[3]]);
    with_ui(host, |ui| {
        if ui.address.scroll(host, address_spot(at), screen.mouse, up) {
            return;
        }
        if let Some(Spot::Ghost(i)) = over {
            ui.scroll(i, up, shift);
        }
    })
    .is_some()
}

pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    with_ui(host, |ui| {
        if ui.focused && ui.address.steer(key) {
            return true;
        }
        match key {
            "key.keyboard.escape" => return false,
            "key.keyboard.enter" => {
                ui.focused = false;
                ui.address.follow(false);
            }
            _ if ui.focused => {
                ui.address.key(key);
            }
            "key.keyboard.e" => ui.stage = Stage::Closing,
            _ => {}
        }
        true
    })
    .unwrap_or(false)
}

pub fn screen_char(host: &dyn ClientHost, c: char) -> bool {
    with_ui(host, |ui| {
        if ui.focused {
            ui.address.type_char(c);
        }
    })
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(payload: u8, count: u32) -> Stack<u8> {
        Stack { payload, count, maximum: 64 }
    }

    #[test]
    fn it_sends_only_what_it_may() {
        let mut stock = Summary::default();
        stock.add(&stack(1, 10));
        assert_eq!(check(&[], &stock, false), None);
        assert_eq!(check(&[stack(1, 10)], &stock, false), Some((true, true)));
        // Two entries of one item are asked for together.
        assert_eq!(check(&[stack(1, 6), stack(1, 6)], &stock, false), Some((false, false)));
        assert_eq!(check(&[stack(1, 6), stack(2, 1)], &stock, false), Some((false, false)));
        assert_eq!(check(&[stack(1, 6), stack(2, 1)], &stock, true), Some((true, true)));
        assert_eq!(check(&[stack(2, 1)], &stock, true), Some((true, false)));
    }

    #[test]
    fn the_screen_finds_its_parts() {
        let at = [100.0, 20.0];
        assert_eq!(spot(at, [128.0, 49.0]), Some(Spot::Ghost(0)));
        assert_eq!(spot(at, [288.0, 60.0]), Some(Spot::Ghost(8)));
        assert_eq!(spot(at, [106.0, 163.0]), Some(Spot::Player(9)));
        assert_eq!(spot(at, [106.0, 221.0]), Some(Spot::Player(0)));
        assert_eq!(spot(at, [160.0, 90.0]), Some(Spot::Address));
        assert_eq!(spot(at, [113.0, 116.0]), Some(Spot::Partial));
        assert_eq!(spot(at, [131.0, 116.0]), Some(Spot::Whole));
        assert_eq!(spot(at, [305.0, 116.0]), Some(Spot::Confirm));
        assert_eq!(spot(at, [50.0, 50.0]), None);
    }

    #[test]
    fn a_ticker_is_in_reach_for_128_blocks() {
        assert!(in_reach([0; 3], [127, 0, 0]) && !in_reach([0; 3], [128, 0, 0]));
    }
}
