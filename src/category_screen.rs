//! `StockKeeperCategoryScreen` and its menu from Create 6.0.10: the filters by which a Stock Ticker
//! sorts what the Stock Keeper shows.
use mod_api::{ClientHost, DrawContext, ItemStack, ScreenRenderPostEvent, ScreenView, Tag, Text};

use crate::engine::kinetics::Pos;
use crate::filters;
use crate::persistence::{child, put, text};
use crate::stock_hooks::{Ask, TICKER};
use crate::stock_screen::{Field, SHIFT, alpha, centred, inside, line, play, tooltip};
use crate::{CreateState, state};

const SHEET: &str = "create:gui/stock_keeper_categories";
const INVENTORY: &str = "create:gui/player_inventory";
const WIDTH: f32 = 192.0;
const SLICE: f32 = 20.0;
const SLICES: f32 = 4.0;
const HEADER: f32 = 18.0;
const HEIGHT: f32 = HEADER + SLICE * SLICES + 33.0;
const CARD: f32 = 20.0;
const DARK: u32 = 0xFF3D_3C48;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    Closing,
}

/// What the mouse carries: it stays where it is until it is put down.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Carried {
    Player(usize),
    Slot,
}

/// `editingIndex` and the parts of the editor.
struct Editor {
    /// None for a new category.
    index: Option<usize>,
    slot: Option<ItemStack>,
    name: Field,
    focused: bool,
    /// The whole name is marked: what is typed takes its place.
    marked: bool,
}

pub struct Ui {
    pub ticker: Pos,
    player: u128,
    stage: Stage,
    ticks: u32,
    ticked: std::time::Instant,
    schedule: Vec<ItemStack>,
    /// A tick ago, now, and where it goes.
    scroll: [f32; 3],
    editor: Option<Editor>,
    carried: Option<Carried>,
    swap: Option<(usize, usize)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Card {
    Edit(usize),
    Delete(usize),
    Up(usize),
    Down(usize),
    New,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Spot {
    Card(Card),
    /// Of the list, or of the editor when that is open.
    Confirm,
    Name,
    Slot,
    /// As `Inventory` counts: the hotbar first.
    Player(usize),
}

fn corner([w, h]: [f32; 2]) -> [f32; 2] {
    [((w - WIDTH) / 2.0).trunc(), ((h - HEIGHT) / 2.0).trunc()]
}

fn player_slot([x, y]: [f32; 2], slot: usize) -> [f32; 2] {
    let row = if slot < 9 { 58.0 } else { 18.0 * (slot / 9 - 1) as f32 };
    [x + 18.0 + 18.0 * (slot % 9) as f32, y + 106.0 + row]
}

/// `action`: which part of the list is at this place in the window.
fn card(at: [f32; 2], count: usize, scroll: f32) -> Option<Card> {
    let [x, y] = at.map(f32::floor);
    if !(0.0..WIDTH + 8.0).contains(&x) || !(15.0..99.0).contains(&y) {
        return None;
    }
    let (x, y) = (x as i32 - 20, y as i32 - 24);
    if x < 0 || y < 0 {
        return None;
    }
    let y = y + scroll as i32;
    let i = ((y / CARD as i32) as usize).min(count);
    let y = y - i as i32 * CARD as i32;
    if i == count {
        return ((1..=16).contains(&x) && (1..=16).contains(&y)).then_some(Card::New);
    }
    match (x, y) {
        (1..=140, 1..=16) => Some(Card::Edit(i)),
        (141..=156, 1..=16) => Some(Card::Delete(i)),
        (159..=169, 3..=10) if i > 0 => Some(Card::Up(i)),
        (159..=169, 11..=22) if i + 1 < count => Some(Card::Down(i)),
        _ => None,
    }
}

fn confirm([x, y]: [f32; 2], editing: bool) -> [f32; 2] {
    if editing { [x + 167.0, y + 59.0] } else { [x + WIDTH - 25.0, y + HEIGHT - 25.0] }
}

fn spot(ui: &Ui, at: [f32; 2], mouse: [f32; 2]) -> Option<Spot> {
    let over = |[x, y]: [f32; 2], w, h| inside(mouse, [x, y, w, h]);
    if over(confirm(at, ui.editor.is_some()), 18.0, 18.0) {
        return Some(Spot::Confirm);
    }
    let local = [mouse[0] - at[0], mouse[1] - at[1]];
    if ui.editor.is_none() {
        return card(local, ui.schedule.len(), ui.scroll[0]).map(Spot::Card);
    }
    if over([at[0] + 47.0, at[1] + 28.0], 124.0, 10.0) {
        return Some(Spot::Name);
    }
    if over([at[0] + 16.0, at[1] + 24.0], 16.0, 16.0) {
        return Some(Spot::Slot);
    }
    (0..36).find(|i| over(player_slot(at, *i), 16.0, 16.0)).map(Spot::Player)
}

fn renamed(host: &dyn ClientHost, stack: &ItemStack, name: &str) -> Option<ItemStack> {
    let mut saved = stack.to_saved_nbt(host)?;
    let mut c = child(&saved, "components").cloned().unwrap_or_default();
    if name.trim().is_empty() {
        c.remove(&"minecraft:custom_name".into());
    } else {
        put(&mut c, "minecraft:custom_name", Tag::String(name.into()));
    }
    put(&mut saved, "components", Tag::Compound(c));
    ItemStack::from_saved_nbt(host, &saved)
}

fn is_filter(host: &dyn ClientHost, stack: &ItemStack) -> bool {
    let id = stack.to_saved_nbt(host).and_then(|saved| text(&saved, "id"));
    id.is_some_and(|id| filters::is_filter(&id))
}

fn words(host: &dyn ClientHost, key: &str) -> String {
    let key = format!("create.gui.{key}");
    host.translate(&key).unwrap_or(key)
}

impl Ui {
    fn start_editing(&mut self, host: &dyn ClientHost, index: Option<usize>) {
        let slot = index.and_then(|i| self.schedule.get(i).cloned());
        let name = slot.as_ref().map_or_else(|| words(host, "stock_ticker.new_category"), |s| host.hover_name(s));
        let name = Field::new(name.chars().take(28).collect(), 28);
        self.editor = Some(Editor { index, slot, name, focused: false, marked: false });
    }

    fn stop_editing(&mut self, host: &dyn ClientHost) {
        self.carried = None;
        let Some(editor) = self.editor.take() else { return };
        let named = editor.slot.map(|s| renamed(host, &s, &editor.name.text).unwrap_or(s));
        match (editor.index, named) {
            (Some(i), Some(stack)) => self.schedule[i] = stack,
            (Some(i), None) => {
                self.schedule.remove(i);
            }
            (None, stack) => self.schedule.extend(stack),
        }
    }

    fn max_scroll(&self) -> f32 {
        (40.0 - (3.0 + SLICE * SLICES) + self.schedule.len() as f32 * CARD + 24.0).max(0.0)
    }

    /// Moves a filter from the inventory into the slot. What was there goes back.
    fn put_in(&mut self, asks: &mut Vec<Ask>, item: ItemStack, from: usize) {
        let Some(editor) = &mut self.editor else { return };
        let back = editor.slot.replace(item.clone());
        asks.push(Ask::Filter { player: self.player, slot: from, take: Some(item), give: back });
    }

    fn take_out(&mut self, asks: &mut Vec<Ask>, to: usize) {
        if let Some(item) = self.editor.as_mut().and_then(|e| e.slot.take()) {
            asks.push(Ask::Filter { player: self.player, slot: to, take: None, give: Some(item) });
        }
    }
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.category_ui.is_some()
}

/// `StockTickerBlock.useItemOn` on the client.
pub fn open(host: &dyn ClientHost, ticker: Pos) {
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return };
    let Some(level) = host.client_session().client_level() else { return };
    let sits = crate::keepers::seated(host, level, ticker).is_some();
    let Ok(mut st) = state().lock() else { return };
    let Some(it) = st.stock.tickers.get(&ticker) else { return };
    let paid = st.storage.registers.get(&ticker).is_some_and(|r| !r.is_empty());
    let kept = sits || crate::stock_hooks::burner_beside(&st, ticker).is_some();
    if paid || !kept || !st.stock.may_interact(it.freq, player) {
        return;
    }
    let schedule = it.categories.clone();
    st.category_ui = Some(Ui {
        ticker,
        player,
        stage: Stage::Opening,
        ticks: 0,
        ticked: std::time::Instant::now(),
        schedule,
        scroll: [0.0; 3],
        editor: None,
        carried: None,
        swap: None,
    });
}

/// `removed`
fn finish(st: &mut CreateState) {
    let Some(ui) = st.category_ui.take() else { return };
    // A new category that was never confirmed: its filter would be lost.
    if let Some(Editor { index: None, slot: Some(item), .. }) = ui.editor {
        st.stock.asks.push(Ask::Filter { player: ui.player, slot: usize::MAX, take: None, give: Some(item) });
    }
    st.stock.asks.push(Ask::Categories { ticker: ui.ticker, filters: ui.schedule });
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let shown = host.mod_screen() == Some("create");
    // `stillValid`: within reach, and four blocks more.
    let eye = host.local_player().and_then(|p| p.entity().position(&*host));
    let (stage, swap) = {
        let Ok(mut st) = state().lock() else { return };
        let there = st.category_ui.as_ref().is_some_and(|ui| st.stock.tickers.contains_key(&ui.ticker));
        let Some(ui) = st.category_ui.as_mut() else { return };
        ui.ticks += 1;
        ui.ticked = std::time::Instant::now();
        let near = eye.is_some_and(|eye| (0..3).all(|i| (eye[i] - f64::from(ui.ticker[i]) - 0.5).abs() < 9.5));
        let mut stage = std::mem::replace(&mut ui.stage, Stage::Open);
        if !there || !near {
            stage = Stage::Closing;
        }
        let [_, now, target] = ui.scroll;
        let next = now + (target - now) * 0.7;
        ui.scroll = [now, if (next - target).abs() < 1.0 / 16.0 { target } else { next }, target];
        // `containerTick`: a filter with a name brings it along.
        if let Some(editor) = &mut ui.editor
            && editor.name.text == words(&*host, "stock_ticker.new_category")
            && let Some(name) = editor.slot.as_ref().filter(|s| filters::custom_name(&*host, s).is_some()).map(|s| host.hover_name(s))
        {
            editor.name = Field::new(name.chars().take(28).collect(), 28);
        }
        let swap = ui.swap.take();
        if stage == Stage::Closing || stage == Stage::Open && !shown && ui.ticks > 3 {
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

fn image(draw: &mut dyn DrawContext, src: [f32; 4], x: f32, y: f32) {
    draw.sprite(SHEET, src, [x, y, src[2], src[3]], None);
}

fn item(draw: &mut dyn DrawContext, stack: &ItemStack, at: [f32; 2]) {
    draw.item_stack(stack, at, 16.0);
    draw.gui_draw_item_decorations_with(stack, at, None);
}

fn footer(draw: &mut dyn DrawContext, x: f32, y: f32) {
    image(draw, [32.0, 79.0, 200.0, 33.0], x, y);
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.category_ui else { return };
    let partial = (ui.ticked.elapsed().as_secs_f32() * 20.0).min(1.0);
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    let at = corner([w, h]);
    let [x, y] = at;
    let hovered = spot(ui, at, mouse);
    let dim = |draw: &mut dyn DrawContext| draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);
    dim(draw);

    let header = [32.0, 0.0, WIDTH, HEADER];
    image(draw, header, x, y);
    for i in 0..SLICES as usize {
        image(draw, [32.0, 32.0, WIDTH, SLICE], x, y + HEADER + SLICE * i as f32);
    }
    let foot = y + HEADER + SLICE * SLICES;
    footer(draw, x, foot);
    image(draw, [238.0, 86.0, 14.0, 20.0], x + WIDTH - 6.0, foot + 7.0);
    let title = host.translate("block.create.stock_ticker").unwrap_or_default();
    centred(draw, &title, x + WIDTH / 2.0, y + 4.0, DARK);

    let inventory = host.local_inventory().unwrap_or_default();
    if let Some(editor) = &ui.editor {
        dim(draw);
        let top = y - 5.0;
        image(draw, header, x, top);
        image(draw, [32.0, 208.0, WIDTH, 38.0], x, top + HEADER);
        footer(draw, x, top + HEADER + 38.0);
        draw.sprite(INVENTORY, [0.0, 0.0, 176.0, 108.0], [x + 10.0, y + 88.0, 176.0, 108.0], None);
        let label = host.translate("container.inventory").unwrap_or_else(|| "Inventory".to_owned());
        draw.text(&label, [x + 18.0, y + 94.0], 0xFF40_4040, false);
        centred(draw, &words(host, "stock_ticker.category_editor"), x + WIDTH / 2.0, y - 1.0, DARK);
        let name = [x + 47.0, y + 28.0];
        if editor.marked {
            let wide = draw.text_width(&editor.name.text).min(124.0);
            draw.fill([name[0] - 1.0, name[1] - 1.0, wide + 1.0, 11.0], 0xFF00_00FF);
        }
        let blink = ui.ticks / 6 % 2 == 0;
        editor.name.draw(draw, name, 124.0, 0xFFEE_EEEE, editor.focused, blink);
        if let Some(stack) = editor.slot.as_ref().filter(|_| ui.carried != Some(Carried::Slot)) {
            item(draw, stack, [x + 16.0, y + 24.0]);
        }
        for (i, stack) in inventory.iter().take(36).enumerate() {
            if let Some(stack) = stack.as_ref().filter(|_| ui.carried != Some(Carried::Player(i))) {
                item(draw, stack, player_slot(at, i));
            }
        }
        let place = match hovered {
            Some(Spot::Slot) => Some([x + 16.0, y + 24.0]),
            Some(Spot::Player(i)) => Some(player_slot(at, i)),
            _ => None,
        };
        if let Some(place) = place {
            draw.fill([place[0], place[1], 16.0, 16.0], alpha(0xFF_FFFF, 0.5));
        }
    } else {
        let up = ui.scroll[0] + (ui.scroll[1] - ui.scroll[0]) * partial;
        let clipped = draw.push_clip([x + 3.0, y + 16.0, 184.0, 3.0 + SLICE * SLICES]).is_ok();
        for (i, stack) in ui.schedule.iter().enumerate() {
            let top = y + 25.0 + CARD * i as f32 - up;
            image(draw, [38.0, 159.0, 171.0, 18.0], x + 7.0, top);
            if i > 0 {
                image(draw, [211.0, 160.0, 8.0, 8.0], x + 179.0, top + 2.0);
            }
            if i + 1 < ui.schedule.len() {
                image(draw, [211.0, 169.0, 8.0, 8.0], x + 179.0, top + 11.0);
            }
            draw.item_stack(stack, [x + 21.0, top + 1.0], 16.0);
            let name = host.hover_name(stack);
            let mut short: String = name.chars().take(20).collect();
            short.truncate(short.trim_end().len());
            if name.chars().count() > 20 {
                short.push_str("...");
            }
            draw.text(&short, [x + 42.0, top + 5.0], 0xFF65_6565, false);
        }
        image(draw, [38.0, 127.0, 27.0, 18.0], x + 7.0, y + 25.0 + CARD * ui.schedule.len() as f32 - up);
        if clipped {
            let _ = draw.pop_clip();
        }
    }
    let button = confirm(at, ui.editor.is_some());
    let u = match (hovered == Some(Spot::Confirm), host.is_key_down("key.mouse.left")) {
        (true, true) => 36.0,
        (true, false) => 18.0,
        _ => 0.0,
    };
    draw.sprite("create:gui/widgets", [u, 0.0, 18.0, 18.0], [button[0], button[1], 18.0, 18.0], None);
    draw.sprite("create:gui/icons", [0.0, 16.0, 16.0, 16.0], [button[0] + 1.0, button[1] + 1.0, 16.0, 16.0], None);
    if let Some(ticker) = crate::make_stack(host, TICKER, 1) {
        draw.item_stack(&ticker, [x + WIDTH + 12.0, y + HEIGHT - 39.0], 48.0);
    }

    let slot = ui.editor.as_ref().and_then(|e| e.slot.clone());
    let carried = match ui.carried {
        Some(Carried::Player(i)) => inventory.get(i).cloned().flatten(),
        Some(Carried::Slot) => slot.clone(),
        None => None,
    };
    if let Some(stack) = carried {
        item(draw, &stack, mouse.map(|v| v - 8.0));
        return;
    }
    let one = |key: &str| vec![line(words(host, key), "white", false)];
    let hint = |key: &str| line(words(host, key), "dark_gray", true);
    let title = |key: &str| line(words(host, key), "#5391E1", false);
    let lines = match hovered {
        Some(Spot::Card(Card::Edit(i))) => {
            let name = host.hover_name(&ui.schedule[i]);
            vec![line(name, "white", false), hint("schedule.lmb_edit")]
        }
        Some(Spot::Card(Card::Delete(_))) => one("stock_ticker.delete_category"),
        Some(Spot::Card(Card::Up(_))) => {
            vec![line(words(host, "schedule.move_up"), "white", false), hint("stock_ticker.shift_moves_top")]
        }
        Some(Spot::Card(Card::Down(_))) => {
            vec![line(words(host, "schedule.move_down"), "white", false), hint("stock_ticker.shift_moves_bottom")]
        }
        Some(Spot::Card(Card::New)) => one("stock_ticker.new_category"),
        Some(Spot::Name) if ui.editor.as_ref().is_some_and(|e| !e.focused) => {
            vec![title("stock_ticker.category_name"), hint("schedule.lmb_edit")]
        }
        Some(Spot::Slot) => match slot {
            None => vec![
                title("stock_ticker.category_filter"),
                line(words(host, "stock_ticker.category_filter_tip"), "gray", false),
                line(words(host, "stock_ticker.category_filter_tip_1"), "gray", false),
            ],
            Some(stack) => {
                // The tooltip hook wants the state.
                drop(st);
                let mut lines: Vec<Text> = tooltip(host, &stack);
                if let Some(first) = lines.first_mut() {
                    *first = title("stock_ticker.category_filter");
                }
                lines
            }
        },
        Some(Spot::Player(i)) => {
            let Some(stack) = inventory.get(i).cloned().flatten() else { return };
            drop(st);
            tooltip(host, &stack)
        }
        _ => return,
    };
    let _ = draw.gui_tooltip(&lines, mouse);
}

fn with_ui<R>(host: &dyn ClientHost, act: impl FnOnce(&mut Ui, &mut Vec<Ask>) -> R) -> Option<R> {
    let mut st = state().lock().ok()?;
    if !is_open(host, &st) {
        return None;
    }
    let CreateState { category_ui, stock, .. } = &mut *st;
    Some(act(category_ui.as_mut()?, &mut stock.asks))
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32, modifiers: u32) -> bool {
    let inventory = host.local_inventory().unwrap_or_default();
    let stack_in = |i: usize| inventory.get(i).cloned().flatten();
    let quick = modifiers & SHIFT != 0;
    let clicked = with_ui(host, |ui, asks| {
        let over = spot(ui, corner([screen.rect[2], screen.rect[3]]), screen.mouse);
        let was = ui.editor.as_ref().is_some_and(|e| e.focused);
        if let Some(editor) = &mut ui.editor {
            editor.focused = over == Some(Spot::Name);
            // `setHighlightPos(0)`
            editor.marked = editor.focused && !was;
        }
        match over {
            Some(Spot::Confirm) if ui.editor.is_some() => {
                ui.stop_editing(host);
                true
            }
            Some(Spot::Confirm) if button == 0 => {
                ui.stage = Stage::Closing;
                true
            }
            Some(Spot::Card(card)) => {
                if button == 0 {
                    match card {
                        Card::New => ui.start_editing(host, None),
                        Card::Edit(i) => ui.start_editing(host, Some(i)),
                        Card::Delete(i) => {
                            let item = ui.schedule.remove(i);
                            let slot = usize::MAX;
                            asks.push(Ask::Filter { player: ui.player, slot, take: None, give: Some(item) });
                        }
                        Card::Up(i) => {
                            let item = ui.schedule.remove(i);
                            ui.schedule.insert(if quick { 0 } else { i - 1 }, item);
                        }
                        Card::Down(i) => {
                            let item = ui.schedule.remove(i);
                            ui.schedule.insert(if quick { ui.schedule.len() } else { i + 1 }, item);
                        }
                    }
                }
                card != Card::New || button == 0
            }
            Some(Spot::Slot) => {
                match ui.carried.take() {
                    _ if quick => ui.take_out(asks, usize::MAX),
                    Some(Carried::Player(i)) => match stack_in(i) {
                        Some(stack) if is_filter(host, &stack) => ui.put_in(asks, stack, i),
                        _ => ui.carried = Some(Carried::Player(i)),
                    },
                    Some(Carried::Slot) => {}
                    None => {
                        let full = ui.editor.as_ref().is_some_and(|e| e.slot.is_some());
                        ui.carried = full.then_some(Carried::Slot);
                    }
                }
                false
            }
            Some(Spot::Player(i)) => {
                match ui.carried.take() {
                    Some(Carried::Slot) => ui.take_out(asks, i),
                    Some(Carried::Player(from)) => ui.swap = Some((from, i)).filter(|_| from != i),
                    None if quick => {
                        let free = ui.editor.as_ref().is_some_and(|e| e.slot.is_none());
                        if let Some(stack) = stack_in(i).filter(|s| free && is_filter(host, s)) {
                            ui.put_in(asks, stack, i);
                        }
                    }
                    None => ui.carried = stack_in(i).map(|_| Carried::Player(i)),
                }
                false
            }
            _ => false,
        }
    });
    if clicked == Some(true) {
        play(host, "minecraft:ui.button.click", 1.0, 1.0);
    }
    clicked.is_some()
}

pub fn screen_scrolled(host: &dyn ClientHost, by: f32) -> bool {
    with_ui(host, |ui, _| {
        if ui.editor.is_none() {
            ui.scroll[2] = (ui.scroll[2] - by * 12.0).clamp(0.0, ui.max_scroll()).trunc();
        }
    })
    .is_some()
}

pub fn screen_key(host: &dyn ClientHost, key: &str) -> bool {
    let handled = with_ui(host, |ui, _| {
        let Some(editor) = &mut ui.editor else {
            if key == "key.keyboard.e" {
                ui.stage = Stage::Closing;
            }
            return (key != "key.keyboard.escape", false);
        };
        let done = match key {
            "key.keyboard.escape" => true,
            "key.keyboard.enter" | "key.keyboard.keypad.enter" => editor.focused,
            "key.keyboard.e" => !editor.focused,
            _ => false,
        };
        if done {
            ui.stop_editing(host);
        } else if editor.focused {
            let marked = std::mem::take(&mut editor.marked);
            if marked && matches!(key, "key.keyboard.backspace" | "key.keyboard.delete") {
                editor.name = Field::new(String::new(), editor.name.limit);
            } else if marked && key.contains("shift") {
                // Holding it for a capital keeps the mark.
                editor.marked = true;
            } else {
                editor.name.key(key);
                // A letter comes next, and takes the place of what is marked.
                editor.marked = marked && !["left", "right", "home", "end"].iter().any(|k| key.ends_with(k));
            }
        }
        (true, done)
    });
    if handled.is_some_and(|(_, done)| done) {
        play(host, "minecraft:ui.button.click", 1.0, 1.0);
    }
    handled.is_some_and(|(handled, _)| handled)
}

pub fn screen_char(host: &dyn ClientHost, c: char) -> bool {
    with_ui(host, |ui, _| {
        if let Some(editor) = ui.editor.as_mut().filter(|e| e.focused) {
            if std::mem::take(&mut editor.marked) {
                editor.name = Field::new(String::new(), editor.name.limit);
            }
            editor.name.type_char(c);
        }
    })
    .is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cards_are_where_create_has_them() {
        // Two categories, and the plus under them.
        assert_eq!(card([30.0, 30.0], 2, 0.0), Some(Card::Edit(0)));
        assert_eq!(card([30.0, 50.0], 2, 0.0), Some(Card::Edit(1)));
        assert_eq!(card([170.0, 30.0], 2, 0.0), Some(Card::Delete(0)));
        assert_eq!(card([183.0, 30.0], 2, 0.0), None);
        assert_eq!(card([183.0, 38.0], 2, 0.0), Some(Card::Down(0)));
        assert_eq!(card([183.0, 50.0], 2, 0.0), Some(Card::Up(1)));
        assert_eq!(card([183.0, 58.0], 2, 0.0), None);
        assert_eq!(card([30.0, 70.0], 2, 0.0), Some(Card::New));
        assert_eq!(card([30.0, 90.0], 2, 0.0), None);
        assert_eq!(card([30.0, 30.0], 2, 20.0), Some(Card::Edit(1)));
    }
}
