//! The windows of the List, Attribute and Package Filter: `FilterScreen`, `AttributeFilterScreen`
//! and `PackageFilterScreen`, with their menus.
use std::time::Instant;

use mod_api::{ClientHost, DrawContext, ItemStack, ScreenRenderPostEvent, ScreenView, ServerHost, Text};

use crate::filters::{self, Attribute, Mode, SLOTS, Settings};
use crate::addresses::{self, AddressBox};
use crate::stock_screen::{SHIFT, alpha, centred, inside, line, play, tooltip, wrap};
use crate::{CreateState, state};

const INVENTORY: &str = "create:gui/player_inventory";
const YELLOW: &str = "yellow";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    Closing,
}

pub struct Ui {
    /// `contentHolder`, and the player who has it in hand.
    holder: ItemStack,
    player: u128,
    settings: Settings,
    stage: Stage,
    opened: Instant,
    ticks: u32,
    /// The item whose attributes can be chosen, what they are, and the chosen one.
    reference: Option<ItemStack>,
    attributes: Vec<Attribute>,
    chosen: usize,
    address: AddressBox,
    focused: bool,
    /// The inventory slot whose item the mouse carries.
    carried: Option<usize>,
    /// Inventory slots to swap at the next tick.
    swap: Option<(usize, usize)>,
}

/// What a closed window leaves for the server: `FilterScreenPacket`.
pub struct Edit {
    player: u128,
    before: ItemStack,
    settings: Settings,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Ghost(usize),
    /// As `Inventory` counts: the hotbar first.
    Player(usize),
    /// The name tag that lists the attributes.
    Chosen,
    Selector,
    Address,
    Deny(bool),
    Respect(bool),
    Mode(Mode),
    /// Whether inverted.
    Add(bool),
    Reset,
    Confirm,
}

/// Where a kind of window has its parts.
#[derive(Clone, Copy)]
enum Kind {
    List,
    Attributes,
    Address,
}

impl Kind {
    fn of(settings: &Settings) -> Self {
        match settings {
            Settings::List { .. } => Self::List,
            Settings::Attributes { .. } => Self::Attributes,
            Settings::Address(_) => Self::Address,
        }
    }

    /// The sheet, where the window is in it, and its size.
    fn sheet(self) -> (&'static str, f32, [f32; 2]) {
        match self {
            Self::List => ("create:gui/filters", 0.0, [214.0, 99.0]),
            Self::Attributes => ("create:gui/filters", 99.0, [241.0, 85.0]),
            Self::Address => ("create:gui/filters_2", 0.0, [218.0, 79.0]),
        }
    }

    fn corner(self, [w, h]: [f32; 2]) -> [f32; 2] {
        let (_, _, size) = self.sheet();
        let down = if matches!(self, Self::List) { 5.0 } else { 7.0 };
        [((w - size[0]) / 2.0).trunc() - 11.0, ((h - size[1] - 112.0) / 2.0).trunc() + down]
    }

    fn inventory(self, [x, y]: [f32; 2]) -> [f32; 2] {
        let (_, _, size) = self.sheet();
        [x + 11.0 + ((size[0] - 176.0) / 2.0).trunc(), y + size[1] + 4.0]
    }

    fn slot(self, at: [f32; 2], slot: usize) -> [f32; 2] {
        let [x, y] = self.inventory(at);
        let row = if slot < 9 { 58.0 } else { 18.0 * (slot / 9 - 1) as f32 };
        [x + 8.0 + 18.0 * (slot % 9) as f32, y + 18.0 + row]
    }

    fn ghost(self, [x, y]: [f32; 2], slot: usize) -> [f32; 2] {
        match self {
            Self::List => [x + 23.0 + 18.0 * (slot % 9) as f32, y + 25.0 + 18.0 * (slot / 9) as f32],
            _ => [x + 16.0, y + 27.0],
        }
    }

    fn ghosts(self) -> usize {
        match self {
            Self::List => SLOTS,
            Self::Attributes => 1,
            Self::Address => 0,
        }
    }

    /// Each button with its corner and the place of its icon in the sheet.
    fn buttons(self, [x, y]: [f32; 2]) -> Vec<(Spot, [f32; 2], [f32; 2])> {
        let (_, _, [w, h]) = self.sheet();
        let mut all = vec![
            (Spot::Reset, [w - 62.0, h - 24.0], [1.0, 0.0]),
            (Spot::Confirm, [w - 33.0, h - 24.0], [0.0, 1.0]),
        ];
        match self {
            Self::List => all.extend([
                (Spot::Deny(true), [18.0, 75.0], [8.0, 0.0]),
                (Spot::Deny(false), [36.0, 75.0], [9.0, 0.0]),
                (Spot::Respect(true), [60.0, 75.0], [13.0, 0.0]),
                (Spot::Respect(false), [78.0, 75.0], [14.0, 0.0]),
            ]),
            Self::Attributes => all.extend([
                (Spot::Mode(Mode::Any), [38.0, 61.0], [10.0, 0.0]),
                (Spot::Mode(Mode::All), [56.0, 61.0], [11.0, 0.0]),
                (Spot::Mode(Mode::Deny), [74.0, 61.0], [12.0, 0.0]),
                (Spot::Add(false), [182.0, 26.0], [0.0, 0.0]),
                (Spot::Add(true), [200.0, 26.0], [7.0, 4.0]),
            ]),
            Self::Address => {}
        }
        all.into_iter().map(|(spot, [dx, dy], icon)| (spot, [x + dx, y + dy], icon)).collect()
    }

    fn spot(self, at: [f32; 2], mouse: [f32; 2]) -> Option<Spot> {
        let over = |[x, y]: [f32; 2], w, h| inside(mouse, [x, y, w, h]);
        let [x, y] = at;
        let slots = (0..self.ghosts())
            .map(|i| (Spot::Ghost(i), self.ghost(at, i)))
            .chain((0..36).map(|i| (Spot::Player(i), self.slot(at, i))))
            .chain(matches!(self, Self::Attributes).then_some((Spot::Chosen, [x + 16.0, y + 62.0])));
        if let Some((spot, _)) = slots.into_iter().find(|(_, p)| over(*p, 16.0, 16.0)) {
            return Some(spot);
        }
        if let Some((spot, ..)) = self.buttons(at).into_iter().find(|(_, p, _)| over(*p, 18.0, 18.0)) {
            return Some(spot);
        }
        match self {
            Self::Attributes => over([x + 39.0, y + 26.0], 137.0, 18.0).then_some(Spot::Selector),
            Self::Address => over([x + 44.0, y + 28.0], 129.0, 9.0).then_some(Spot::Address),
            Self::List => None,
        }
    }
}

impl Ui {
    fn new(holder: ItemStack, player: u128, settings: Settings) -> Self {
        let address = if let Settings::Address(a) = &settings { a.clone() } else { String::new() };
        Self {
            holder,
            player,
            settings,
            stage: Stage::Opening,
            opened: Instant::now(),
            ticks: 0,
            reference: None,
            attributes: Vec::new(),
            chosen: 0,
            address: AddressBox::new(address),
            focused: true,
            carried: None,
            swap: None,
        }
    }

    /// `isButtonEnabled`, the other way round: these are green.
    fn is_set(&self, button: Spot) -> bool {
        match (&self.settings, button) {
            (Settings::List { deny, .. }, Spot::Deny(on)) => *deny == on,
            (Settings::List { respect, .. }, Spot::Respect(on)) => *respect == on,
            (Settings::Attributes { mode, .. }, Spot::Mode(it)) => *mode == it,
            _ => false,
        }
    }

    /// Whether the chosen attribute can be added.
    fn may_add(&self) -> bool {
        let Settings::Attributes { tests, .. } = &self.settings else { return false };
        self.reference.is_some()
            && self.attributes.get(self.chosen).is_some_and(|a| tests.iter().all(|(there, _)| there != a))
    }

    fn put(&mut self, host: &dyn ClientHost, slot: usize, item: Option<ItemStack>) {
        let item = item.and_then(|mut i| i.set_count(1).ok().map(|()| i));
        match &mut self.settings {
            Settings::List { items, .. } => {
                if let Some(place) = items.get_mut(slot) {
                    *place = item;
                }
            }
            Settings::Attributes { .. } => {
                self.attributes = item.as_ref().map(|i| Attribute::all(host, i)).unwrap_or_default();
                self.chosen = 0;
                self.reference = item;
            }
            Settings::Address(_) => {}
        }
    }

    /// `quickMoveStack`
    fn quick_move(&mut self, host: &dyn ClientHost, item: ItemStack) {
        let slot = match &self.settings {
            Settings::List { items, .. } => {
                let same = |i: &ItemStack| i.same_item(&item) && i.same_components(&item);
                let free = items.iter().position(|i| i.as_ref().is_none_or(same));
                free.filter(|i| items[*i].is_none())
            }
            Settings::Attributes { .. } => Some(0),
            Settings::Address(_) => None,
        };
        if let Some(slot) = slot {
            self.put(host, slot, Some(item));
        }
    }

    /// `clearContents`
    fn clear(&mut self) {
        match &mut self.settings {
            Settings::List { items, .. } => items.fill(None),
            Settings::Attributes { tests, .. } => tests.clear(),
            Settings::Address(_) => {
                self.address.clear();
                self.focused = true;
            }
        }
    }

    /// A press on a button. False when it is switched off.
    fn press(&mut self, button: Spot) -> bool {
        match (&mut self.settings, button) {
            (_, Spot::Reset) => self.clear(),
            (_, Spot::Confirm) => self.stage = Stage::Closing,
            (Settings::List { deny, .. }, Spot::Deny(on)) => *deny = on,
            (Settings::List { respect, .. }, Spot::Respect(on)) => *respect = on,
            (Settings::Attributes { mode, .. }, Spot::Mode(it)) => *mode = it,
            (_, Spot::Add(inverted)) => {
                if !self.may_add() {
                    return false;
                }
                let attribute = self.attributes[self.chosen].clone();
                if let Settings::Attributes { tests, .. } = &mut self.settings {
                    tests.push((attribute, inverted));
                }
            }
            _ => return false,
        }
        true
    }

    /// `SelectionScrollInput.mouseScrolled`: the pitch of its sound when something else is chosen.
    fn scroll(&mut self, up: bool, shift: bool) -> Option<f32> {
        let most = self.attributes.len();
        let step: i32 = if shift { 5 } else { 1 };
        let mut to = self.chosen as i32 + if up { -step } else { step };
        if shift {
            to -= to % step;
        }
        let to = to.clamp(0, most.saturating_sub(1) as i32) as usize;
        if self.reference.is_none() || to == self.chosen {
            return None;
        }
        self.chosen = to;
        Some(1.5 + 0.1 * to as f32 / most as f32)
    }
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.filter_ui.is_some()
}

/// `FilterItem.use` on the client.
pub fn open(host: &dyn ClientHost, stack: &ItemStack) {
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return };
    let Some(settings) = Settings::of(host, stack) else { return };
    if let Ok(mut st) = state().lock() {
        let mut ui = Ui::new(stack.clone(), player, settings);
        ui.address.known = crate::clipboard::addresses(host, &st, None);
        ui.address.start();
        st.filter_ui = Some(ui);
    }
}

/// `removed`: the server saves the data.
fn finish(st: &mut CreateState) {
    if let Some(mut ui) = st.filter_ui.take() {
        if let Settings::Address(address) = &mut ui.settings {
            *address = std::mem::take(&mut ui.address.text);
        }
        st.filter_edits.push(Edit { player: ui.player, before: ui.holder, settings: ui.settings });
    }
}

fn held(host: &dyn ClientHost) -> Option<ItemStack> {
    let slot = host.local_player()?.selected_slot(host)?;
    host.local_inventory()?.get(slot as usize)?.clone()
}

fn matches(a: &ItemStack, b: &ItemStack) -> bool {
    a.count() == b.count() && a.same_item(b) && a.same_components(b)
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    let holding = held(host);
    let (stage, swap) = {
        let Ok(mut st) = state().lock() else { return };
        let Some(ui) = st.filter_ui.as_mut() else { return };
        ui.ticks += 1;
        let mut stage = std::mem::replace(&mut ui.stage, Stage::Open);
        // `containerTick`: the filter has to stay in the hand.
        if !holding.is_some_and(|h| matches(&h, &ui.holder)) {
            stage = Stage::Closing;
        }
        let swap = ui.swap.take();
        let late = !shown && ui.ticks > 3;
        if stage == Stage::Closing || stage == Stage::Open && late {
            finish(&mut st);
        }
        (stage, swap)
    };
    if let Some((from, to)) = swap {
        host.swap_inventory_slots(from as u8, to as u8);
    }
    match stage {
        Stage::Opening => {
            host.mod_screen_open("create");
        }
        Stage::Closing => host.mod_screen_close("create"),
        Stage::Open => {}
    }
}

pub fn screen_closing(host: &dyn ClientHost) {
    if let Ok(mut st) = state().lock()
        && is_open(host, &st)
    {
        finish(&mut st);
    }
}

/// `saveData` on the server.
pub fn apply(host: &mut dyn ServerHost, edits: Vec<Edit>) {
    for Edit { player, before, settings } in edits {
        let Some(who) = host.player(player) else { continue };
        let Some((slot, stack)) = crate::stock_hooks::hand_stack(&*host, who) else { continue };
        if !matches(&stack, &before) {
            continue;
        }
        if let Some(stack) = settings.write(&*host, &stack) {
            let _ = who.set_inventory_slot(host, slot, Some(stack));
        }
    }
}

fn words(host: &dyn ClientHost, key: &str) -> String {
    let key = format!("create.{key}");
    host.translate(&key).unwrap_or(key)
}

/// `Label.setTextAndTrim`: the end of what does not fit.
fn trim(draw: &dyn DrawContext, text: String, width: f32) -> String {
    if draw.text_width(&text) <= width {
        return text;
    }
    let dots = draw.text_width("...");
    let ends = text.char_indices().map(|(i, _)| &text[i..]);
    let end = ends.into_iter().find(|end| draw.text_width(end) + dots <= width);
    end.map(|end| format!("...{end}")).unwrap_or_default()
}

/// Title and description of a button.
fn button_key(button: Spot) -> Option<&'static str> {
    Some(match button {
        Spot::Deny(true) => "gui.filter.deny_list",
        Spot::Deny(false) => "gui.filter.allow_list",
        Spot::Respect(true) => "gui.filter.respect_data",
        Spot::Respect(false) => "gui.filter.ignore_data",
        Spot::Mode(Mode::Any) => "gui.attribute_filter.allow_list_disjunctive",
        Spot::Mode(Mode::All) => "gui.attribute_filter.allow_list_conjunctive",
        Spot::Mode(Mode::Deny) => "gui.attribute_filter.deny_list",
        Spot::Add(false) => "gui.attribute_filter.add_attribute",
        Spot::Add(true) => "gui.attribute_filter.add_inverted_attribute",
        _ => return None,
    })
}

/// `SelectionScrollInput.updateTooltip`: which options are listed around the chosen one.
fn window(chosen: usize, options: usize) -> (usize, usize) {
    let (chosen, most) = (chosen as i32, options as i32);
    let mut from = (most - 16).min(chosen - 7).max(0);
    let mut to = (chosen + 8).max(16).min(most);
    if from == 1 {
        from = 0;
    }
    if to == most - 1 {
        to = most;
    }
    (from as usize, to as usize)
}

fn selector_lines(host: &dyn ClientHost, ui: &Ui, item: &ItemStack) -> Vec<Text> {
    let mut lines = vec![line(format!("{}...", host.hover_name(item)), "#5391E1", false)];
    let (from, to) = window(ui.chosen, ui.attributes.len());
    let more = || line("> ...".to_owned(), "gray", false);
    lines.extend((from > 0).then(more));
    for (i, attribute) in ui.attributes.iter().enumerate().take(to).skip(from) {
        let text = filters::describe(host, attribute, false);
        lines.push(if i == ui.chosen {
            line(format!("-> {text}"), "white", false)
        } else {
            line(format!("> {text}"), "gray", false)
        });
    }
    lines.extend((to < ui.attributes.len()).then(more));
    lines.push(line(words(host, "gui.scrollInput.scrollToSelect"), "dark_gray", true));
    lines
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.filter_ui else { return };
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    let kind = Kind::of(&ui.settings);
    let (sheet, top, size) = kind.sheet();
    let at = kind.corner([w, h]);
    let [x, y] = at;
    let hovered = kind.spot(at, mouse);
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    let [ix, iy] = kind.inventory(at);
    draw.sprite(INVENTORY, [0.0, 0.0, 176.0, 108.0], [ix, iy, 176.0, 108.0], None);
    let label = host.translate("container.inventory").unwrap_or_else(|| "Inventory".to_owned());
    draw.text(&label, [ix + 8.0, iy + 6.0], 0xFF40_4040, false);
    draw.sprite(sheet, [0.0, top, size[0], size[1]], [x, y, size[0], size[1]], None);
    let (id, color) = match kind {
        Kind::List => ("filter", 0xFF30_3030),
        Kind::Attributes => ("attribute_filter", 0xFF59_2424),
        Kind::Address => ("package_filter", 0xFF3D_3C48),
    };
    let title = host.translate(&format!("item.create.{id}")).unwrap_or_default();
    centred(draw, &title, x + ((size[0] - 8.0) / 2.0).trunc(), y + 4.0, color);
    draw.item_stack(&ui.holder, [x + size[0] + 8.0, y + size[1] - 52.0], 64.0);

    let pressed = host.is_key_down("key.mouse.left");
    for (button, at, icon) in kind.buttons(at) {
        let u = match (hovered == Some(button), pressed) {
            _ if matches!(button, Spot::Add(_)) && !ui.may_add() => 90.0,
            (true, true) => 36.0,
            (true, false) => 18.0,
            _ if ui.is_set(button) => 72.0,
            _ => 0.0,
        };
        draw.sprite("create:gui/widgets", [u, 0.0, 18.0, 18.0], [at[0], at[1], 18.0, 18.0], None);
        let src = [icon[0] * 16.0, icon[1] * 16.0, 16.0, 16.0];
        draw.sprite("create:gui/icons", src, [at[0] + 1.0, at[1] + 1.0, 16.0, 16.0], None);
    }

    match &ui.settings {
        Settings::List { items, .. } => {
            for (i, stack) in items.iter().enumerate() {
                if let Some(stack) = stack {
                    draw.item_stack(stack, kind.ghost(at, i), 16.0);
                    draw.gui_draw_item_decorations_with(stack, kind.ghost(at, i), None);
                }
            }
        }
        Settings::Attributes { tests, .. } => {
            if let Some(stack) = &ui.reference {
                draw.item_stack(stack, kind.ghost(at, 0), 16.0);
                draw.gui_draw_item_decorations_with(stack, kind.ghost(at, 0), None);
            }
            let text = match &ui.reference {
                None => format!("\u{a7}o{}", words(host, "gui.attribute_filter.add_reference_item")),
                Some(_) => {
                    let chosen = ui.attributes.get(ui.chosen);
                    let text = chosen.map(|a| filters::describe(host, a, false)).unwrap_or_default();
                    trim(draw, text, 112.0)
                }
            };
            draw.text(&text, [x + 43.0, y + 31.0], 0xFFF3_EBDE, true);
            if let Some(tag) = crate::make_stack(host, "minecraft:name_tag", 1) {
                let place = [x + 16.0, y + 62.0];
                draw.item_stack(&tag, place, 16.0);
                draw.gui_draw_item_decorations_with(&tag, place, Some(&tests.len().to_string()));
            }
        }
        Settings::Address(_) => {
            if let Some(package) = crate::packages::all().next().and_then(|id| crate::make_stack(host, id, 1)) {
                draw.item_stack(&package, [x + 16.0, y + 23.0], 16.0);
            }
            let blink = (ui.opened.elapsed().as_millis() / 300) % 2 == 0;
            ui.address.draw(draw, [x + 44.0, y + 28.0], 129.0, 0xFFFF_FFFF, ui.focused, blink);
        }
    }

    let inventory = host.local_inventory().unwrap_or_default();
    for (i, stack) in inventory.iter().take(36).enumerate() {
        if let Some(stack) = stack.as_ref().filter(|_| ui.carried != Some(i)) {
            let place = kind.slot(at, i);
            draw.item_stack(stack, place, 16.0);
            draw.gui_draw_item_decorations_with(stack, place, None);
        }
    }
    if matches!(ui.settings, Settings::Address(_)) {
        ui.address.draw_over(host, draw, address_spot(at), mouse);
    }
    if let Some(place) = match hovered {
        Some(Spot::Ghost(i)) => Some(kind.ghost(at, i)),
        Some(Spot::Player(i)) => Some(kind.slot(at, i)),
        Some(Spot::Chosen) => Some([x + 16.0, y + 62.0]),
        _ => None,
    } {
        draw.fill([place[0], place[1], 16.0, 16.0], alpha(0xFF_FFFF, 0.5));
    }
    if let Some(stack) = ui.carried.and_then(|i| inventory.get(i)?.as_ref()) {
        let place = mouse.map(|v| v - 8.0);
        draw.item_stack(stack, place, 16.0);
        draw.gui_draw_item_decorations_with(stack, place, None);
        return;
    }

    let shift = host.is_key_down("key.keyboard.left.shift") || host.is_key_down("key.keyboard.right.shift");
    let lines = match hovered {
        Some(Spot::Ghost(i)) => {
            let item = match &ui.settings {
                Settings::List { items, .. } => items[i].clone(),
                _ => ui.reference.clone(),
            };
            let Some(item) = item else { return };
            // The tooltip hook wants the state.
            drop(st);
            tooltip(host, &item)
        }
        Some(Spot::Player(i)) => {
            let Some(item) = inventory.get(i).cloned().flatten() else { return };
            drop(st);
            tooltip(host, &item)
        }
        Some(Spot::Chosen) => {
            let Settings::Attributes { tests, .. } = &ui.settings else { return };
            let title = if tests.is_empty() { "no_selected_attributes" } else { "selected_attributes" };
            let title = line(words(host, &format!("gui.attribute_filter.{title}")), YELLOW, false);
            let each = tests.iter().map(|(a, inverted)| {
                line(format!("- {}", filters::describe(host, a, *inverted)), "gray", false)
            });
            std::iter::once(title).chain(each).collect()
        }
        Some(Spot::Selector) => match &ui.reference {
            Some(item) => selector_lines(host, ui, item),
            None => return,
        },
        Some(button) => {
            let Some(key) = button_key(button) else { return };
            let mut lines = vec![line(words(host, key), "white", false)];
            if !matches!(button, Spot::Add(_)) {
                if shift {
                    let text = words(host, &format!("{key}.description"));
                    lines.extend(wrap(draw, &text, 200.0).into_iter().map(|l| line(l, "gray", false)));
                } else {
                    let whole = words(host, "tooltip.holdForDescription");
                    let (before, after) = whole.split_once("%1$s").unwrap_or((&whole, ""));
                    let dark = |text: &str| line(text.to_owned(), "dark_gray", false);
                    let key = line(words(host, "tooltip.keyShift"), "gray", false);
                    lines.push(dark(before).append(key).append(dark(after)));
                }
            }
            lines
        }
        None => return,
    };
    let _ = draw.gui_tooltip(&lines, mouse);
}

fn with_ui<R>(host: &dyn ClientHost, act: impl FnOnce(&mut Ui) -> R) -> Option<R> {
    let mut st = state().lock().ok()?;
    if !is_open(host, &st) {
        return None;
    }
    st.filter_ui.as_mut().map(act)
}

fn address_spot([x, y]: [f32; 2]) -> addresses::Spot {
    addresses::Spot { at: [x + 44.0, y + 28.0], size: [129.0, 9.0], above: false }
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32, modifiers: u32) -> bool {
    let inventory = host.local_inventory().unwrap_or_default();
    let selected = host.local_player().and_then(|p| p.selected_slot(host)).map(|s| s as usize);
    let clicked = with_ui(host, |ui| {
        let kind = Kind::of(&ui.settings);
        let over = kind.spot(kind.corner([screen.rect[2], screen.rect[3]]), screen.mouse);
        let at = kind.corner([screen.rect[2], screen.rect[3]]);
        if ui.focused && ui.address.click(host, address_spot(at), screen.mouse) {
            return false;
        }
        ui.focused = over == Some(Spot::Address);
        ui.address.follow(ui.focused);
        let quick = modifiers & SHIFT != 0;
        match over {
            Some(Spot::Address) if button == 1 => ui.address.clear(),
            Some(Spot::Ghost(_)) if quick && matches!(kind, Kind::Attributes) => {}
            Some(Spot::Ghost(i)) => {
                let carried = ui.carried.filter(|_| !quick).and_then(|c| inventory.get(c)?.clone());
                ui.put(host, i, carried);
            }
            // `isInSlot`: the filter itself stays where it is.
            Some(Spot::Player(i)) if Some(i) == selected && !quick => {}
            Some(Spot::Player(i)) if quick => {
                if let Some(item) = inventory.get(i).cloned().flatten() {
                    ui.quick_move(host, item);
                }
            }
            Some(Spot::Player(i)) => match ui.carried.take() {
                Some(from) => ui.swap = Some((from, i)).filter(|_| from != i),
                None => ui.carried = inventory.get(i).and_then(|s| s.as_ref()).map(|_| i),
            },
            Some(spot) if button == 0 => return ui.press(spot),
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
    let scrolled = with_ui(host, |ui| {
        let kind = Kind::of(&ui.settings);
        let over = kind.spot(kind.corner([screen.rect[2], screen.rect[3]]), screen.mouse);
        let at = kind.corner([screen.rect[2], screen.rect[3]]);
        if ui.address.scroll(host, address_spot(at), screen.mouse, up) {
            return None;
        }
        if over == Some(Spot::Selector) { ui.scroll(up, shift) } else { None }
    });
    if let Some(pitch) = scrolled.flatten() {
        play(host, "create:scroll_value", 0.25, pitch);
    }
    scrolled.is_some()
}

pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    with_ui(host, |ui| {
        let typing = ui.focused && matches!(ui.settings, Settings::Address(_));
        if typing && ui.address.steer(key) {
            return true;
        }
        match key {
            "key.keyboard.escape" => return false,
            "key.keyboard.enter" => {
                ui.focused = false;
                ui.address.follow(false);
            }
            _ if typing => {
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
        // The key that opened the window comes too late to be meant for it.
        if ui.focused && ui.ticks > 1 {
            ui.address.type_char(c);
        }
    })
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slots_are_where_create_has_them() {
        let at = [100.0, 50.0];
        for (kind, [x, y]) in [(Kind::List, [38.0, 121.0]), (Kind::Attributes, [51.0, 107.0]), (Kind::Address, [40.0, 101.0])] {
            assert_eq!(kind.slot(at, 9), [100.0 + x, 50.0 + y]);
            assert_eq!(kind.slot(at, 0), [100.0 + x, 108.0 + y]);
            assert_eq!(kind.spot(at, [101.0 + x, 51.0 + y]), Some(Spot::Player(9)));
        }
        assert_eq!(Kind::List.spot(at, [100.0 + 23.0 + 18.0, 50.0 + 25.0 + 18.0]), Some(Spot::Ghost(10)));
        assert_eq!(Kind::Attributes.spot(at, [140.0, 80.0]), Some(Spot::Selector));
        assert_eq!(Kind::Address.spot(at, [150.0, 80.0]), Some(Spot::Address));
    }

    #[test]
    fn long_lists_show_a_part() {
        assert_eq!(window(0, 5), (0, 5));
        assert_eq!(window(0, 40), (0, 16));
        assert_eq!(window(20, 40), (13, 28));
        assert_eq!(window(39, 40), (24, 40));
    }
}
