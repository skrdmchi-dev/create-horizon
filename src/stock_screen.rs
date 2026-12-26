//! `StockKeeperRequestScreen` from Create 6.0.10: orders items from a network of Stock Links.
use mod_api::{
    GuiEntity, GuiEntityLook, GuiEntityView,
    ClientHost, DrawContext, ItemKey, ItemResource, ItemStack, ScreenRenderPostEvent, ScreenView, SoundPlay, Text,
    TooltipElement, text::TextStyle,
};

use crate::addresses::{self, AddressBox};
use crate::engine::kinetics::Pos;
use crate::engine::transport::Stack;
use crate::state;
use crate::craftables::{Craftable, Orders};
use crate::stock::{INF, Summary};
use crate::requester::{self, Order};
use crate::stock_hooks::{Ask, burner_beside};
use crate::{CreateState, resolve_item_id};

const SHEET: &str = "create:gui/stock_keeper";
const WIDTH: f32 = 226.0;
const HEADER: f32 = 36.0;
const BODY: f32 = 20.0;
const FOOTER: f32 = 80.0;
const COLS: usize = 9;
const CELL: f32 = 20.0;
pub const SHIFT: u32 = 1;
const CONTROL: u32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Stage {
    Opening,
    Open,
    Closing,
}

/// The part of `EditBox` these fields use.
#[derive(Clone, Debug, Default)]
pub struct Field {
    pub text: String,
    /// In characters.
    cursor: usize,
    pub limit: usize,
}

impl Field {
    pub fn new(text: String, limit: usize) -> Self {
        Self { cursor: text.chars().count(), text, limit }
    }

    fn byte(&self, at: usize) -> usize {
        self.text.char_indices().nth(at).map_or(self.text.len(), |(i, _)| i)
    }

    /// The text up to the cursor.
    pub fn before(&self) -> String {
        self.text[..self.byte(self.cursor)].to_owned()
    }

    pub fn type_char(&mut self, c: char) -> bool {
        if c.is_control() || self.text.chars().count() >= self.limit {
            return false;
        }
        self.text.insert(self.byte(self.cursor), c);
        self.cursor += 1;
        true
    }

    /// True when the text changed.
    pub fn key(&mut self, key: &str) -> bool {
        let len = self.text.chars().count();
        match key {
            "key.keyboard.left" => self.cursor = self.cursor.saturating_sub(1),
            "key.keyboard.right" => self.cursor = (self.cursor + 1).min(len),
            "key.keyboard.home" => self.cursor = 0,
            "key.keyboard.end" => self.cursor = len,
            "key.keyboard.backspace" if self.cursor > 0 => {
                self.cursor -= 1;
                self.text.remove(self.byte(self.cursor));
                return true;
            }
            "key.keyboard.delete" if self.cursor < len => {
                self.text.remove(self.byte(self.cursor));
                return true;
            }
            _ => {}
        }
        false
    }

    pub fn draw(&self, draw: &mut dyn DrawContext, [x, y]: [f32; 2], width: f32, color: u32, focused: bool, blink: bool) {
        // Shows the end of what does not fit.
        let mut start = 0;
        while draw.text_width(&self.text[self.byte(start)..]) > width && start < self.cursor {
            start += 1;
        }
        let shown = &self.text[self.byte(start)..];
        draw.text(shown, [x, y], color, false);
        if focused && blink {
            let before = draw.text_width(&self.text[self.byte(start)..self.byte(self.cursor)]);
            if self.cursor == self.text.chars().count() {
                draw.text("_", [x + before, y], color, false);
            } else {
                draw.fill([x + before, y - 1.0, 1.0, 11.0], color);
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Focus {
    None,
    Search,
    Address,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Slot {
    /// In which category, and which of its items.
    Stock(usize, usize),
    Order(usize),
    Recipe(usize),
}

/// A recipe, with the items each ingredient can be.
type Recipe = Craftable<ItemStack, Vec<ItemKey>>;

/// What the "+" of the recipe viewer hands over.
pub struct Chosen {
    pub id: String,
    pub output: Option<ItemStack>,
    pub makes: u32,
    pub ingredients: Vec<Vec<ItemKey>>,
    /// For crafting recipes, the crafter each ingredient belongs in.
    pub cells: Option<Vec<usize>>,
    pub max: bool,
}

/// `convertRecipeToPackageOrderContext`: narrow recipes move towards the middle of the grid.
/// `used` are the cells the recipe viewer puts the ingredients in.
pub fn crafter_cells(used: &[usize], shapeless: bool) -> Vec<usize> {
    let count = used.len();
    let (w, h) = if shapeless {
        (count.min(3), (count / 3 + 1).min(3))
    } else {
        let most = |by: fn(usize) -> usize| used.iter().map(|c| by(*c)).max().map_or(0, |m| m + 1);
        (most(|c| c % 3), most(|c| c / 3))
    };
    let at = |x: usize, y: usize| (y + usize::from(h == 1)) * 3 + x + usize::from(w == 1);
    if shapeless {
        (0..count).map(|i| at(i % w, i / w)).collect()
    } else {
        used.iter().map(|c| at(c % 3, c / 3)).collect()
    }
}

/// `Ingredient.test`
fn serves(ingredient: &Vec<ItemKey>, item: &ItemStack) -> bool {
    ingredient.contains(&item.item())
}

/// `CategoryEntry` and its `displayedItems`.
#[derive(Clone, Debug, Default)]
struct Category {
    /// Which of the ticker's filters, or -1 for what none of them takes.
    target: i32,
    name: String,
    hidden: bool,
    /// In rows from the top.
    row: usize,
    /// Entries of the stock that match the search.
    items: Vec<usize>,
}

/// Puts the categories below each other. False when they need no headers.
fn arrange(all: &mut [Category]) -> bool {
    let headers = all.iter().any(|c| c.target != -1 && !c.items.is_empty());
    let mut row = 0;
    for it in all {
        it.row = row;
        it.hidden &= headers;
        if !it.items.is_empty() {
            row += 1 + if it.hidden { 0 } else { it.items.len().div_ceil(COLS) };
        }
    }
    headers
}

pub struct Ui {
    pub ticker: Pos,
    burner: Option<Pos>,
    /// Whoever sits there.
    keeper: Option<mod_api::EntityRef>,
    stage: Stage,
    ticks: u32,
    ticked: std::time::Instant,
    stock: Option<Summary<ItemStack>>,
    /// The ticker's filters, with their names.
    filters: Vec<(ItemStack, String)>,
    hidden: Vec<i32>,
    shown: Vec<Category>,
    /// Whether the categories have headers.
    headers: bool,
    order: Vec<Stack<ItemStack>>,
    /// `recipesToOrder`
    recipes: Vec<Recipe>,
    /// `forcedEntries`: what to show at most until the stock updates.
    forced: Vec<(ItemStack, u32)>,
    search: Field,
    address: AddressBox,
    focus: Focus,
    ignore_char: bool,
    refresh: bool,
    /// `itemScroll` a tick ago, now, and where it goes.
    scroll: [f32; 3],
    chase: f32,
    dragging: bool,
    empty_ticks: u32,
    success_ticks: u32,
    since_update: u32,
    admin: bool,
    locked: bool,
    /// `itemToProgram`: the Redstone Requester in hand, and who holds it.
    program: Option<(ItemStack, u128)>,
    /// Who looks at it.
    player: u128,
}

/// Where things are in a window of this size.
#[derive(Clone, Copy, Debug)]
struct Place {
    x: f32,
    y: f32,
    height: f32,
}

impl Place {
    fn new([w, h]: [f32; 2]) -> Self {
        let mut height = h.trunc() - 10.0;
        height -= (height - HEADER - FOOTER).rem_euclid(BODY);
        let height = height.min(HEADER + FOOTER + BODY * 17.0);
        Self { x: ((w - WIDTH) / 2.0).trunc(), y: ((h - height) / 2.0).trunc(), height }
    }

    fn items(self) -> [f32; 2] {
        [self.x + ((WIDTH - COLS as f32 * CELL) / 2.0).trunc() + 1.0, self.y + 33.0]
    }

    fn order_y(self) -> f32 {
        self.y + self.height - 72.0
    }

    /// The scroll bar's length, the way it moves, and what it stands for.
    fn bar(self, max_scroll: f32) -> Option<(f32, f32, f32)> {
        let window = self.height - 92.0;
        let total = max_scroll * CELL + window;
        let size = (window / total * (window - 2.0)).floor().max(5.0);
        (size < window - 2.0).then_some((size, window, total))
    }
}

pub fn inside(mouse: [f32; 2], [x, y, w, h]: [f32; 4]) -> bool {
    mouse[0] >= x && mouse[1] >= y && mouse[0] < x + w && mouse[1] < y + h
}

/// `drawItemCount`
fn count_text(count: u32) -> String {
    match count {
        INF.. => "+".to_owned(),
        1_000_000.. => format!("{}m", count / 1_000_000),
        10_000.. => format!("{}k", count / 1000),
        1000.. => format!("{:.1}k", (count * 10 / 1000) as f32 / 10.0),
        100.. => count.to_string(),
        _ => format!(" {count}"),
    }
}

impl Ui {
    fn new(ticker: Pos, burner: Option<Pos>, address: String, admin: bool, locked: bool) -> Self {
        Self {
            ticker,
            burner,
            keeper: None,
            stage: Stage::Opening,
            ticks: 0,
            ticked: std::time::Instant::now(),
            stock: None,
            filters: Vec::new(),
            hidden: Vec::new(),
            shown: Vec::new(),
            headers: false,
            order: Vec::new(),
            recipes: Vec::new(),
            forced: Vec::new(),
            search: Field::new(String::new(), 50),
            address: AddressBox::new(address),
            focus: Focus::None,
            ignore_char: false,
            refresh: false,
            scroll: [0.0; 3],
            chase: 0.5,
            dragging: false,
            empty_ticks: 0,
            success_ticks: 0,
            since_update: 15,
            admin,
            locked,
            program: None,
            player: 0,
        }
    }

    /// `receiveStockPacket`
    pub fn receive(&mut self, stock: Summary<ItemStack>) {
        self.forced.retain(|(item, most)| stock.count_of(item) > *most);
        self.stock = Some(stock);
        self.refresh = true;
        self.revalidate();
    }

    fn in_stock(&self, item: &ItemStack) -> u32 {
        self.stock.as_ref().map_or(0, |s| s.count_of(item))
    }

    /// `revalidateOrders`
    fn revalidate(&mut self) {
        let mut order = std::mem::take(&mut self.order);
        for entry in &mut order {
            entry.count = entry.count.min(self.in_stock(&entry.payload));
        }
        order.retain(|e| e.count > 0);
        self.order = order;
        self.recount();
    }

    /// `updateCraftableAmounts`: whether only what the recipes need is ordered.
    fn recount(&mut self) -> bool {
        Orders { order: &mut self.order, test: &serves }.update(&mut self.recipes)
    }

    /// `requestCraftable`
    fn change_recipe(&mut self, at: usize, by: i64) {
        if let Some(stock) = &self.stock {
            Orders { order: &mut self.order, test: &serves }.change(&mut self.recipes, at, by, stock, COLS);
        }
    }

    /// Where the first recipe is drawn.
    fn recipes_at(&self, place: Place) -> [f32; 2] {
        [place.x + ((WIDTH - CELL * self.recipes.len() as f32) / 2.0).trunc() + 1.0, place.order_y() - 31.0]
    }

    fn ordered(&self, item: &ItemStack) -> Option<usize> {
        self.order.iter().position(|o| o.payload == *item)
    }

    fn max_scroll(&self, place: Place) -> f32 {
        let last = self.shown.iter().rfind(|c| !c.items.is_empty());
        let open = |c: &Category| if c.hidden { 0 } else { c.items.len().div_ceil(COLS) };
        let rows = 2 + last.map_or(0, |c| c.row + 1 + open(c));
        ((rows as f32 * CELL - (place.height - 84.0) + 50.0) / CELL).trunc().max(0.0)
    }

    fn is_empty(&self) -> bool {
        self.shown.iter().all(|c| c.items.is_empty())
    }

    /// How far below its category the first row of items is.
    fn first(&self) -> f32 {
        if self.headers { CELL } else { 4.0 }
    }

    /// The category whose header is here.
    fn header(&self, place: Place, mouse: [f32; 2]) -> Option<usize> {
        let [items_x, items_y] = place.items();
        let over = mouse[0] >= items_x
            && mouse[0] < items_x + COLS as f32 * CELL
            && mouse[1] >= place.y + 16.0
            && mouse[1] <= place.y + place.height - 80.0;
        if !self.headers || !over || !self.settled() {
            return None;
        }
        let y = (mouse[1] - items_y).trunc();
        self.shown.iter().position(|c| {
            !c.items.is_empty() && ((y - c.row as f32 * CELL) / CELL + self.scroll[2]).floor() == 0.0
        })
    }

    fn settled(&self) -> bool {
        self.scroll[1] == self.scroll[2]
    }

    /// `getHoveredSlot`
    fn hovered(&self, place: Place, mouse: [f32; 2]) -> Option<Slot> {
        let [items_x, items_y] = place.items();
        let (x, y) = (mouse[0].trunc() + 1.0, mouse[1].trunc());
        if x < items_x || x >= items_x + COLS as f32 * CELL {
            return None;
        }
        let col = ((x - items_x) / CELL) as usize;
        if y >= place.order_y() && y < place.order_y() + CELL {
            return (col < self.order.len()).then_some(Slot::Order(col));
        }
        let [recipes_x, recipes_y] = self.recipes_at(place);
        if y >= recipes_y && y < recipes_y + CELL {
            let col = ((x - recipes_x) / CELL).floor();
            if col >= 0.0 && (col as usize) < self.recipes.len() {
                return Some(Slot::Recipe(col as usize));
            }
        }
        if y < place.y + 16.0 || y > place.y + place.height - 80.0 || !self.settled() {
            return None;
        }
        for (i, category) in self.shown.iter().enumerate().filter(|(_, c)| !c.hidden) {
            let row = ((y - items_y - self.first()) / CELL - category.row as f32 + self.scroll[2]).floor();
            if row < 0.0 {
                return None;
            }
            let slot = row as usize * COLS + col;
            if slot < category.items.len() {
                return Some(Slot::Stock(i, slot));
            }
        }
        None
    }

    fn entry(&self, slot: Slot) -> Option<&Stack<ItemStack>> {
        match slot {
            Slot::Order(i) => self.order.get(i),
            Slot::Recipe(i) => self.recipes.get(i).map(|r| &r.output),
            Slot::Stock(c, i) => self.stock.as_ref()?.entries.get(*self.shown.get(c)?.items.get(i)?),
        }
    }

    /// `refreshSearchResults`
    fn filter(&mut self, host: &dyn ClientHost, to_top: bool) {
        let text = self.search.text.trim().to_lowercase();
        let Some(stock) = &self.stock else { return };
        let matches = |stack: &Stack<ItemStack>| {
            if text.is_empty() {
                return true;
            }
            // Not `resolve_item_id`, which locks the state this runs under.
            let saved = stack.payload.to_saved_nbt(host).unwrap_or_default();
            let id = crate::persistence::text(&saved, "id").unwrap_or_default();
            let (space, path) = id.split_once(':').unwrap_or(("minecraft", &id));
            if let Some(space_part) = text.strip_prefix('@') {
                return space.contains(space_part);
            }
            if let Some(tag) = text.strip_prefix('#') {
                return {
                    let (tags, item) = (host.tags(), stack.payload.item());
                    let named = tags.item_tag_names().unwrap_or_default();
                    let mut found = named.iter().filter(|n| n.to_string().contains(tag));
                    found.any(|n| tags.key(n).is_some_and(|k| tags.is_in_tag(item, k) == Some(true)))
                };
            }
            path.contains(&text) || host.hover_name(&stack.payload).to_lowercase().contains(&text)
        };
        let category = |target: i32, name: String| Category {
            target,
            name,
            hidden: self.hidden.contains(&target),
            ..Category::default()
        };
        let named = self.filters.iter().enumerate().map(|(i, (_, name))| category(i as i32, name.clone()));
        let mut shown: Vec<_> = named.collect();
        let unsorted = host.translate("create.gui.stock_keeper.unsorted_category");
        shown.push(category(-1, unsorted.unwrap_or_else(|| "Unsorted".to_owned())));
        for (i, entry) in stock.entries.iter().enumerate().filter(|(_, e)| matches(e)) {
            let takes = |(f, _): &(ItemStack, String)| crate::filters::test(host, Some(f), &entry.payload);
            let at = self.filters.iter().position(takes).unwrap_or(self.filters.len());
            shown[at].items.push(i);
        }
        self.headers = arrange(&mut shown);
        self.shown = shown;
        if to_top {
            self.scroll = [0.0; 3];
        }
    }

    /// `sendIt`
    fn send(&mut self) -> Option<Ask> {
        self.revalidate();
        if self.order.is_empty() {
            return None;
        }
        self.forced = self
            .order
            .iter()
            .map(|o| (o.payload.clone(), self.in_stock(&o.payload)))
            .filter(|(_, n)| *n < INF)
            .zip(&self.order)
            .map(|((item, n), o)| (item, n.saturating_sub(o.count)))
            .collect();
        self.success_ticks = 1;
        let mut crafts = Vec::new();
        if !self.recipes.is_empty() && self.recount() {
            let crafting: Vec<Recipe> = self.recipes.iter().filter(|r| !r.cells.is_empty()).cloned().collect();
            crafts = Orders { order: &mut self.order, test: &serves }.crafts(&crafting);
        }
        self.recipes.clear();
        let items = std::mem::take(&mut self.order);
        if let Some((_, player)) = self.program {
            // `closeContainer`
            self.stage = Stage::Closing;
            let order = Order { items, address: self.address.text.clone() };
            return Some(Ask::Program { ticker: self.ticker, player, order });
        }
        Some(Ask::Order { ticker: self.ticker, player: self.player, items, crafts, address: self.address.text.clone() })
    }

    /// Changes how much of the item in `slot` is ordered, by `by`. The sounds that makes.
    fn change(&mut self, slot: Slot, by: i64, scrolling: bool) -> Vec<(&'static str, f32, f32)> {
        if let Slot::Recipe(i) = slot {
            if by < 0 && !scrolling && self.recipes[i].output.count == 0 {
                self.recipes.remove(i);
            } else {
                self.change_recipe(i, by);
            }
            return Vec::new();
        }
        let Some(entry) = self.entry(slot).cloned() else { return Vec::new() };
        let mut sounds = Vec::new();
        let at = match self.ordered(&entry.payload) {
            Some(at) => at,
            None if self.order.len() >= COLS || by < 0 => return sounds,
            None => {
                sounds.push(("minecraft:block.wool.step", 0.75, 1.2));
                sounds.push(("minecraft:block.bamboo_wood.step", 0.75, 0.8));
                self.order.push(Stack { count: 0, ..entry.clone() });
                self.order.len() - 1
            }
        };
        let current = i64::from(self.order[at].count);
        let count = if by < 0 { current + by } else { current + by.min(i64::from(self.in_stock(&entry.payload)) - current) };
        if count <= 0 {
            self.order.remove(at);
            self.recount();
            if by < 0 {
                sounds.push(("minecraft:block.wool.step", 0.75, 1.8));
                sounds.push(("minecraft:block.bamboo_wood.step", 0.75, 1.8));
            }
            return sounds;
        }
        self.order[at].count = count as u32;
        self.recount();
        if scrolling && count != current && current != 0 {
            sounds.push(("create:scroll_value", 0.25, 1.2));
        }
        sounds
    }

    fn message(&self) -> (&'static str, &'static str) {
        match &self.stock {
            None => ("checking_stocks", "Checking stocks..."),
            Some(s) if s.links == 0 => ("no_packagers_linked", "No Packagers Linked"),
            Some(s) if s.entries.is_empty() => ("inventories_empty", "Linked Inventories are Empty"),
            Some(_) => ("no_search_results", "No matching items found"),
        }
    }
}

fn words(host: &dyn ClientHost, key: &str, plain: &str) -> String {
    let key = format!("create.gui.stock_keeper.{key}");
    let found = host.translate(&key);
    found.filter(|f| *f != key).unwrap_or_else(|| plain.to_owned())
}

pub fn tooltip(host: &dyn ClientHost, stack: &ItemStack) -> Vec<Text> {
    let lines = ItemResource::of(stack).tooltip(host, false, false).unwrap_or_default();
    let text = |e| match e {
        TooltipElement::Text(text, _) => Some(text),
        _ => None,
    };
    lines.into_iter().filter_map(text).collect()
}

pub fn play(host: &dyn ClientHost, name: &str, volume: f32, pitch: f32) {
    let mut sound = SoundPlay::ui(name);
    sound.volume = volume;
    sound.pitch = pitch;
    let _ = host.play_local_sound(&sound, 0);
}

fn is_open(host: &dyn ClientHost, st: &CreateState) -> bool {
    host.mod_screen() == Some("create") && st.stock_ui.is_some()
}

/// `interactWithLogisticsManagerAt`: true when it opens.
pub fn open(host: &dyn ClientHost, pos: Pos) -> bool {
    let Some(player) = host.local_player().map(|p| p.uuid()) else { return false };
    let slot = host.local_selected_slot().map_or(0, usize::from);
    let held = host.local_inventory().and_then(|mut all| all.get_mut(slot)?.take());
    let id = held.as_ref().and_then(|s| resolve_item_id(host, s.item()));
    // `interactWithShop`: the server takes the payment.
    if id.as_deref() == Some(crate::cloths::LIST) {
        return false;
    }
    let held = held.filter(|_| id.is_some_and(|id| id == crate::requester::ID || crate::cloths::is_cloth(&id)));
    let level = host.client_session().client_level();
    let keeper = level.and_then(|level| crate::keepers::seated(host, level, pos));
    let Ok(mut st) = state().lock() else { return false };
    let burner = burner_beside(&st, pos);
    let Some(ticker) = st.stock.tickers.get(&pos) else { return false };
    let freq = ticker.freq;
    if !st.stock.may_interact(freq, player) {
        return false;
    }
    let network = st.stock.networks.get(&freq).copied();
    let admin = network.is_some() && st.stock.may_administrate(freq, player);
    let mut ui = Ui::new(pos, burner, ticker.address.clone(), admin, network.is_some_and(|n| n.locked));
    ui.player = player;
    ui.keeper = keeper;
    ui.program = held.map(|stack| (stack, player));
    ui.filters = ticker.categories.iter().map(|f| (f.clone(), host.hover_name(f))).collect();
    ui.hidden = ticker.hidden.get(&player).cloned().unwrap_or_default();
    ui.address.known = crate::clipboard::addresses(host, &st, None);
    st.stock_ui = Some(ui);
    true
}

/// `removed`: the ticker remembers the address.
fn finish(st: &mut CreateState) {
    if let Some(ui) = st.stock_ui.take() {
        st.stock.asks.push(Ask::Hide { ticker: ui.ticker, player: ui.player, hidden: ui.hidden });
        st.stock.asks.push(Ask::Order { ticker: ui.ticker, player: ui.player, items: Vec::new(), crafts: Vec::new(), address: ui.address.text.clone() });
    }
}

/// Whether the recipe viewer belongs beside the open window.
pub fn is_shown(host: &dyn ClientHost) -> bool {
    state().lock().is_ok_and(|st| is_open(host, &st))
}

/// The window as the recipe viewer sees it, and whether one of its own boxes has the keys.
pub fn beside<'a>(host: &dyn ClientHost, screen: &ScreenView<'a>) -> Option<(ScreenView<'a>, bool)> {
    let st = state().lock().ok()?;
    let ui = st.stock_ui.as_ref().filter(|_| is_open(host, &st))?;
    let place = Place::new([screen.rect[2], screen.rect[3]]);
    let mut view = screen.clone();
    view.id = "inventory";
    view.menu = Some(crate::jei::STOCK_KEEPER);
    view.rect = [place.x, place.y, WIDTH, place.height];
    Some((view, ui.focus != Focus::None))
}

/// The recipe viewer took a click.
pub fn unfocus(host: &dyn ClientHost) {
    with_ui(host, |ui, _| ui.focus = Focus::None);
}

/// `getHoveredIngredient`
pub fn hovered_item(host: &dyn ClientHost, mouse: [f32; 2]) -> Option<ItemKey> {
    let scale = host.gui_scale()?.max(1) as f32;
    let window = host.window_size()?.map(|v| (v as f32 / scale).ceil());
    with_ui(host, |ui, _| {
        let slot = ui.hovered(Place::new(window), mouse)?;
        ui.entry(slot).map(|e| e.payload.item())
    })?
}

/// What the network has.
pub fn stocked() -> Vec<(ItemKey, u32)> {
    let Ok(st) = state().lock() else { return Vec::new() };
    let stock = st.stock_ui.as_ref().and_then(|ui| ui.stock.as_ref());
    stock.into_iter().flat_map(|s| &s.entries).map(|e| (e.payload.item(), e.count)).collect()
}

/// Why this recipe can't be ordered now, as a key.
pub fn refuses(id: &str) -> Option<&'static str> {
    let st = state().lock().ok()?;
    let ui = st.stock_ui.as_ref()?;
    if ui.recipes.iter().any(|r| r.id == id) {
        return Some("create.gui.stock_keeper.already_ordering_recipe");
    }
    (ui.order.len() >= COLS).then_some("create.gui.stock_keeper.slots_full")
}

/// `StockKeeperTransferHandler.transferRecipe`
pub fn add_recipe(host: &dyn ClientHost, chosen: Chosen) {
    if refuses(&chosen.id).is_some() {
        return;
    }
    with_ui(host, |ui, _| {
        let Some(output) = chosen.output else { return };
        let maximum = host.max_stack_size(output.item()).unwrap_or(64);
        ui.recipes.push(Craftable {
            output: Stack { payload: output, count: 0, maximum },
            makes: chosen.makes,
            id: chosen.id,
            ingredients: chosen.ingredients,
            cells: chosen.cells.unwrap_or_default(),
        });
        ui.search = Field::new(String::new(), ui.search.limit);
        ui.refresh = true;
        ui.change_recipe(ui.recipes.len() - 1, if chosen.max { i64::from(maximum) } else { 1 });
    });
}

pub fn client_tick(host: &mut dyn ClientHost) {
    requester::client_tick(host);
    crate::filter_screen::client_tick(host);
    crate::category_screen::client_tick(host);
    let shown = host.mod_screen() == Some("create");
    let stage = {
        let Ok(mut st) = state().lock() else { return };
        let Some(mut ui) = st.stock_ui.take() else { return };
        let stage = ui.stage;
        ui.stage = Stage::Open;
        ui.ticks += 1;
        ui.ticked = std::time::Instant::now();
        ui.empty_ticks = if ui.is_empty() { ui.empty_ticks + 1 } else { 0 };
        ui.success_ticks = if ui.success_ticks > 0 && ui.order.is_empty() { ui.success_ticks + 1 } else { 0 };
        if std::mem::take(&mut ui.refresh) {
            ui.filter(&*host, false);
        }
        let [_, now, target] = ui.scroll;
        let next = now + (target - now) * ui.chase;
        ui.scroll = [now, if (next - target).abs() < 1.0 / 16.0 { target } else { next }, target];
        ui.since_update += 1;
        if ui.since_update > 15 {
            ui.since_update = 0;
            st.stock.asks.push(Ask::Stock { ticker: ui.ticker });
        }
        let sits = ui.keeper.is_some_and(|e| e.is_alive(&*host) == Some(true));
        let kept = (sits || ui.burner.is_some_and(|b| st.burners.contains_key(&b))) && st.stock.tickers.contains_key(&ui.ticker);
        let done = stage == Stage::Closing || stage == Stage::Open && !shown && ui.ticks > 3;
        st.stock_ui = Some(ui);
        if done || !kept {
            finish(&mut st);
        }
        if kept { stage } else { Stage::Closing }
    };
    match stage {
        Stage::Opening => {
            host.mod_screen_open("create");
            play(&*host, "minecraft:block.wood.hit", 0.5, 1.5);
            play(&*host, "minecraft:item.book.page_turn", 1.0, 1.0);
        }
        Stage::Closing => host.mod_screen_close("create"),
        Stage::Open => {}
    }
}

pub fn screen_closing(host: &dyn ClientHost) {
    requester::screen_closing(host);
    crate::filter_screen::screen_closing(host);
    crate::category_screen::screen_closing(host);
    crate::clipboard_screen::screen_closing(host);
    if let Ok(mut st) = state().lock()
        && is_open(host, &st)
    {
        finish(&mut st);
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

fn image(draw: &mut dyn DrawContext, src: [f32; 4], x: f32, y: f32) {
    draw.sprite(SHEET, src, [x, y, src[2], src[3]], None);
}

pub fn alpha(color: u32, a: f32) -> u32 {
    color & 0xFF_FFFF | ((a.clamp(0.0, 1.0) * 255.0) as u32) << 24
}

pub fn centred(draw: &mut dyn DrawContext, text: &str, x: f32, y: f32, color: u32) {
    let half = (draw.text_width(text) / 2.0).trunc();
    draw.text(text, [x - half, y], color, false);
}

fn draw_entry(draw: &mut dyn DrawContext, stack: &Stack<ItemStack>, count: u32, [x, y]: [f32; 2], hovered: bool, recipe: bool) {
    if count == 0 && !recipe {
        return;
    }
    let scale = if hovered { 1.075 } else { 1.0 };
    // Scaled around the middle of the 18 pixel slot.
    let at = |v: f32| v + 1.0 + 9.0 - 9.0 * scale;
    draw.item_stack(&stack.payload, [at(x), at(y)], 16.0 * scale);
    draw.gui_draw_item_decorations_with(&stack.payload, [x + 1.0, y + 1.0], Some(""));
    if count < 2 && !recipe {
        return;
    }
    let text = count_text(count);
    let mut dx = (-(text.len() as f32) * 2.5).floor();
    for c in text.chars() {
        let (u, w) = match c {
            ' ' => {
                dx += 4.0;
                continue;
            }
            '.' => (60.0, 3.0),
            'k' => (64.0, 5.0),
            'm' => (70.0, 7.0),
            '+' => (84.0, 9.0),
            digit => (digit.to_digit(10).unwrap_or(0) as f32 * 6.0, 5.0),
        };
        image(draw, [48.0 + u, 176.0, w, 8.0], x + 14.0 + dx, y + 10.0);
        dx += w - 1.0;
    }
}

pub fn wrap(draw: &dyn DrawContext, text: &str, width: f32) -> Vec<String> {
    let mut lines = vec![String::new()];
    for word in text.split(' ') {
        let last = lines.len() - 1;
        let joined = if lines[last].is_empty() { word.to_owned() } else { format!("{} {word}", lines[last]) };
        if draw.text_width(&joined) > width && !lines[last].is_empty() {
            lines.push(word.to_owned());
        } else {
            lines[last] = joined;
        }
    }
    lines
}

pub fn line(text: String, color: &str, italic: bool) -> Text {
    let mut style = TextStyle::default();
    style.color = Some(color.to_owned());
    style.italic = italic.then_some(true);
    Text::literal(text).with_style(style)
}

pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    requester::screen_render_post(host, event);
    crate::filter_screen::screen_render_post(host, event);
    crate::category_screen::screen_render_post(host, event);
    crate::clipboard_screen::screen_render_post(host, event);
    let Ok(st) = state().lock() else { return };
    if !is_open(host, &st) {
        return;
    }
    let Some(ui) = &st.stock_ui else { return };
    let partial = (ui.ticked.elapsed().as_secs_f32() * 20.0).min(1.0);
    let draw = &mut *event.draw;
    let mouse = event.screen.mouse;
    let [w, h] = draw.size();
    let place = Place::new([w, h]);
    let Place { x, y, height } = place;
    let [items_x, items_y] = place.items();
    let order_y = place.order_y();
    let hovered = ui.hovered(place, mouse);
    let blink = ui.ticks / 6 % 2 == 0;
    draw.fill_gradient([0.0, 0.0, w, h], 0xC010_1010, 0xD010_1010);

    image(draw, [0.0, 0.0, 256.0, HEADER], x - 15.0, y);
    let rows = ((height - HEADER - FOOTER) / BODY) as usize;
    for row in 0..rows {
        image(draw, [0.0, 48.0, 256.0, BODY], x - 15.0, y + HEADER + BODY * row as f32);
    }
    image(draw, [0.0, 80.0, 256.0, FOOTER], x - 15.0, y + height - FOOTER);

    let address = [x + 27.0, y + height - 36.0];
    if ui.address.text.trim().is_empty() && ui.focus != Focus::Address {
        draw.text(&words(host, "package_address", "Package Address"), address, 0xFFCD_BCA8, false);
    }
    ui.address.draw(draw, address, 92.0, 0xFF71_4A40, ui.focus == Focus::Address, blink);

    if let Some(keeper) = ui.keeper
        && let Some([low, high]) = keeper.bounding_box(host)
    {
        let over = |i: usize, by: f64| ((high[i] - low[i] - 1.0).max(0.0) * by).trunc() as f32;
        let [cx, cy] = [x - 35.0 - over(0, 50.0), y + height - 47.0 - over(1, 25.0)];
        let look = GuiEntityLook::At([mouse[0], mouse[1].clamp(cy - 50.0, cy + 10.0)]);
        let view = GuiEntityView::new([cx - 100.0, cy - 100.0, cx + 100.0, cy + 100.0], 50.0, 0.0, look);
        let _ = draw.entity(&GuiEntity::existing(keeper), view);
    }

    for (i, entry) in ui.order.iter().enumerate() {
        let at = [items_x + i as f32 * CELL, order_y];
        draw_entry(draw, entry, entry.count, at, hovered == Some(Slot::Order(i)), false);
    }

    let sent = ui.order.is_empty() && ui.success_ticks > 0;
    if inside(mouse, confirm(place)) && !sent {
        image(draw, [55.0, 200.0, 80.0, 20.0], x + WIDTH - 81.0, y + height - 41.0);
    }
    centred(draw, &words(host, "title", "Stock Keeper"), x + WIDTH / 2.0, y + 4.0, 0xFF71_4A40);
    let label = match &ui.program {
        Some((stack, _)) => {
            draw.item_stack(stack, [x + WIDTH + 5.0, y + height - 70.0], 56.0);
            words(host, "configure", "Configure")
        }
        None => words(host, "send", "Send"),
    };
    let since = ui.success_ticks as f32 + partial;
    if sent {
        let a = ((since - 5.0) / 5.0).clamp(0.0, 1.0);
        if ui.success_ticks < 10 {
            let color = alpha(0x25_2525, 1.0 - a * a);
            centred(draw, &label, x + WIDTH - 42.0 + a * a * 50.0, y + height - 35.0, color);
        }
        let text = words(host, "request_sent", "Request Sent!");
        let a = ((since - 10.0) / 5.0).clamp(0.0, 1.0);
        if a > 0.0 {
            let wide = draw.text_width(&text);
            let left = x + (WIDTH / 2.0).trunc() - ((wide + 10.0) / 2.0).trunc();
            let top = order_y + 5.0;
            image(draw, [64.0, 228.0, 8.0, 16.0], left - 8.0, top - 4.0);
            draw.sprite(SHEET, [73.0, 228.0, 1.0, 16.0], [left, top - 4.0, wide + 14.0, 16.0], None);
            image(draw, [75.0, 228.0, 8.0, 16.0], left + wide + 10.0, top - 4.0);
            draw.text(&text, [left + 5.0, top], alpha(0x8C_5D4B, a), false);
        }
    } else {
        centred(draw, &label, x + WIDTH - 42.0, y + height - 35.0, 0xFF25_2525);
    }

    // The items, which scroll.
    let scroll = ui.scroll[0] + (ui.scroll[1] - ui.scroll[0]) * partial;
    let up = scroll * CELL;
    let max = ui.max_scroll(place);
    let clipped = draw.push_clip([x + 16.0, y + 17.0, 199.0, height - 97.0]).is_ok();
    let mut slice = -2.0;
    while slice < max * CELL + height - 72.0 {
        if (-20.0..=height - 72.0).contains(&(slice - up)) {
            image(draw, [37.0, 48.0, 182.0, 20.0], x + 22.0, y + slice + 18.0 - up);
        }
        slice += 20.0;
    }
    image(draw, [57.0, 17.0, 142.0, 18.0], x + 42.0, y + 17.0 - up);
    let search = [x + 71.0, y + 22.0 - up];
    ui.search.draw(draw, search, 100.0, 0xFF4A_2D31, ui.focus == Focus::Search, blink);
    if ui.search.text.trim().is_empty() && ui.focus != Focus::Search {
        let text = words(host, "search_items", "Search Items");
        centred(draw, &text, x + WIDTH / 2.0, search[1], 0xFF4A_2D31);
    }
    if ui.is_empty() {
        let a = ((ui.empty_ticks as f32 - 10.0) / 5.0).clamp(0.0, 1.0);
        let (key, plain) = ui.message();
        if a > 0.0 {
            for (i, text) in wrap(draw, &words(host, key, plain), 160.0).iter().enumerate() {
                let at = [x + WIDTH / 2.0, items_y + 20.0 + 10.0 * i as f32 - up];
                centred(draw, text, at[0] + 1.0, at[1] + 1.0, alpha(0x4A_2D31, a));
                centred(draw, text, at[0], at[1], alpha(0xF8_F8EC, a));
            }
        }
    }
    for category in ui.shown.iter().filter(|c| ui.headers && !c.items.is_empty()) {
        let top = items_y + category.row as f32 * CELL - up;
        let u = if category.hidden { 143.0 } else { 151.0 };
        image(draw, [u, 176.0, 8.0, 8.0], items_x, top + 6.0);
        draw.text(&category.name, [items_x + 10.0, top + 8.0], 0xFF4A_2D31, false);
        draw.text(&category.name, [items_x + 9.0, top + 7.0], 0xFFF8_F8EC, false);
    }
    let open = ui.shown.iter().enumerate().filter(|(_, c)| !c.hidden);
    let all = open.flat_map(|(at, c)| c.items.iter().enumerate().map(move |(i, entry)| (at, c.row, i, *entry)));
    for (at, row, i, entry) in all {
        let Some(entry) = ui.stock.as_ref().and_then(|s| s.entries.get(entry)) else { continue };
        let slot = Slot::Stock(at, i);
        let top = items_y + ui.first() + (row + i / COLS) as f32 * CELL - up;
        if top < y || top > y + height - 72.0 {
            continue;
        }
        let mut count = entry.count;
        if count < INF {
            if let Some((_, most)) = ui.forced.iter().find(|f| f.0 == entry.payload) {
                count = count.min(*most);
            }
            count = count.saturating_sub(ui.ordered(&entry.payload).map_or(0, |o| ui.order[o].count));
        }
        let at = [items_x + (i % COLS) as f32 * CELL, top];
        image(draw, [32.0, 200.0, 18.0, 18.0], at[0], at[1]);
        draw_entry(draw, entry, count, at, hovered == Some(slot), false);
    }
    if ui.admin {
        let u = if ui.locked { 16.0 } else { 32.0 };
        image(draw, [u, 176.0, 15.0, 16.0], x + 186.0, y + 18.0 - up);
    }
    if clipped {
        let _ = draw.pop_clip();
    }

    if let Some((size, window, total)) = place.bar(max) {
        let at = [items_x + COLS as f32 * CELL, y + 15.0 + up / total * (window - 2.0)];
        draw.sprite(SHEET, [219.0, 196.0, 5.0, 1.0], [at[0], at[1], 5.0, size], None);
        image(draw, [219.0, 192.0, 5.0, 4.0], at[0], at[1]);
        if size > 16.0 {
            image(draw, [219.0, 197.0, 5.0, 9.0], at[0], at[1] + (size / 2.0).trunc() - 4.0);
        }
        image(draw, [219.0, 207.0, 5.0, 5.0], at[0], at[1] + size - 5.0);
    }

    if !ui.recipes.is_empty() {
        let [left, top] = ui.recipes_at(place);
        image(draw, [28.0, 220.0, 10.0, 25.0], left - 3.0, top - 3.0);
        let middle = (ui.recipes.len() - 1) * 5 + 1;
        for i in 0..middle {
            image(draw, [38.0, 220.0, 4.0, 25.0], left + 7.0 + 4.0 * i as f32, top - 3.0);
        }
        image(draw, [42.0, 220.0, 10.0, 25.0], left + 7.0 + 4.0 * middle as f32, top - 3.0);
        for (i, recipe) in ui.recipes.iter().enumerate() {
            let at = [left + CELL * i as f32, top];
            draw_entry(draw, &recipe.output, recipe.output.count, at, hovered == Some(Slot::Recipe(i)), true);
        }
    }

    ui.address.draw_over(host, draw, address_spot(place), mouse);
    if crate::jei::is_viewing() {
        return;
    }
    if let Some(stack) = hovered.and_then(|slot| ui.entry(slot)).map(|e| e.payload.clone()) {
        let recipe = matches!(hovered, Some(Slot::Recipe(_)));
        // The game asks every mod for tooltip lines, this one too: not while the state is locked.
        drop(st);
        let mut lines = tooltip(host, &stack);
        if let Some(name) = lines.first_mut().filter(|_| recipe) {
            let craft = words(host, "craft", "Craft %1$s");
            let (before, after) = craft.split_once("%1$s").unwrap_or((&craft, ""));
            *name = Text::literal(before.to_owned()).append(name.clone()).append(Text::literal(after.to_owned()));
        }
        let _ = draw.gui_tooltip(&lines, mouse);
    } else if ui.admin && scroll < 1.0 && inside(mouse, lock(place)) {
        let (key, plain) =
            if ui.locked { ("network_locked", "Network is locked") } else { ("network_open", "Network is open") };
        let lines = [
            line(words(host, key, plain), "white", false),
            line(words(host, "network_lock_tip", "Locking prevents other Players"), "gray", false),
            line(words(host, "network_lock_tip_1", "from ordering items directly"), "gray", false),
            line(words(host, "network_lock_tip_2", "Click to toggle"), "dark_gray", true),
        ];
        let _ = draw.gui_tooltip(&lines, mouse);
    }
}

fn confirm(place: Place) -> [f32; 4] {
    [place.x + 143.0, place.y + place.height - 39.0, 78.0, 18.0]
}

fn address_spot(place: Place) -> addresses::Spot {
    addresses::Spot { at: [place.x + 27.0, place.y + place.height - 36.0], size: [92.0, 10.0], above: true }
}

fn lock(place: Place) -> [f32; 4] {
    [place.x + 187.0, place.y + 19.0, 15.0, 15.0]
}

// ---------------------------------------------------------------------------------------------
// Input
// ---------------------------------------------------------------------------------------------

/// Runs `act` on the open screen. None when it is not this one.
fn with_ui<R>(host: &dyn ClientHost, act: impl FnOnce(&mut Ui, &mut Vec<Ask>) -> R) -> Option<R> {
    let mut st = state().lock().ok()?;
    if !is_open(host, &st) {
        return None;
    }
    let CreateState { stock_ui, stock, .. } = &mut *st;
    Some(act(stock_ui.as_mut()?, &mut stock.asks))
}

/// True when the click was on this screen.
pub fn screen_pressed(host: &dyn ClientHost, screen: &ScreenView<'_>, button: i32, modifiers: u32) -> bool {
    let mouse = screen.mouse;
    let place = Place::new([screen.rect[2], screen.rect[3]]);
    let player = host.local_player().map(|p| p.uuid());
    let (left, right) = (button == 0, button == 1);
    let sounds = with_ui(host, |ui, asks| {
        let click = vec![("minecraft:ui.button.click", 1.0, 1.0)];
        if inside(mouse, [place.x + 71.0, place.y + 22.0, 100.0, 9.0]) && (left || right) {
            ui.focus = Focus::Search;
            ui.address.follow(false);
            if right {
                ui.search = Field::new(String::new(), ui.search.limit);
                ui.filter(host, true);
            }
            return Vec::new();
        }
        if inside(mouse, [place.x + 27.0, place.y + place.height - 36.0, 92.0, 10.0]) && (left || right) {
            ui.focus = Focus::Address;
            ui.address.follow(true);
            if right {
                ui.address.clear();
            }
            return Vec::new();
        }
        if ui.focus == Focus::Address && ui.address.click(host, address_spot(place), mouse) {
            return Vec::new();
        }
        ui.focus = Focus::None;
        ui.address.follow(false);
        let bar = [place.items()[0] + COLS as f32 * CELL, place.y + 16.0, 8.0, place.height - 98.0];
        if left && ui.max_scroll(place) > 0.0 && inside(mouse, bar) {
            ui.dragging = true;
            return Vec::new();
        }
        if left && ui.admin && ui.scroll[2] == 0.0 && inside(mouse, lock(place)) {
            ui.locked = !ui.locked;
            asks.extend(player.map(|player| Ask::Lock { ticker: ui.ticker, player, locked: ui.locked }));
            return click;
        }
        if left && inside(mouse, confirm(place)) {
            asks.extend(ui.send());
            return click;
        }
        if let Some(at) = ui.header(place, mouse).filter(|_| left) {
            let Category { target, hidden, .. } = ui.shown[at];
            if hidden {
                ui.hidden.retain(|i| *i != target);
            } else {
                ui.hidden.push(target);
            }
            ui.refresh = true;
            return vec![("minecraft:entity.item_frame.rotate_item", 1.0, if hidden { 0.675 } else { 1.5 })];
        }
        let Some(slot) = ui.hovered(place, mouse).filter(|_| left || right) else { return Vec::new() };
        let most = ui.entry(slot).map_or(1, |e| e.maximum);
        let by = if modifiers & SHIFT != 0 { i64::from(most) } else if modifiers & CONTROL != 0 { 10 } else { 1 };
        ui.change(slot, if right || matches!(slot, Slot::Order(_)) { -by } else { by }, false)
    });
    let Some(sounds) = sounds else { return requester::screen_pressed(host, screen, button, modifiers) };
    for (name, volume, pitch) in sounds {
        play(host, name, volume, pitch);
    }
    true
}

pub fn screen_released(host: &dyn ClientHost) -> bool {
    with_ui(host, |ui, _| ui.dragging = false).is_some()
}

pub fn screen_dragged(host: &dyn ClientHost, screen: &ScreenView<'_>) -> bool {
    let place = Place::new([screen.rect[2], screen.rect[3]]);
    with_ui(host, |ui, _| {
        let max = ui.max_scroll(place);
        if let Some((size, window, total)) = place.bar(max).filter(|_| ui.dragging) {
            let target = (screen.mouse[1] - place.y - 15.0 - size / 2.0) * total / (window - 2.0) / CELL;
            ui.scroll[2] = target.clamp(0.0, max);
            ui.chase = 0.8;
        }
    })
    .is_some()
}

pub fn screen_scrolled(host: &dyn ClientHost, screen: &ScreenView<'_>, by: f32, shift: bool, control: bool) -> bool {
    let place = Place::new([screen.rect[2], screen.rect[3]]);
    let steps = by.abs().ceil() * by.signum();
    let sounds = with_ui(host, |ui, _| {
        if ui.address.scroll(host, address_spot(place), screen.mouse, by > 0.0) {
            return Vec::new();
        }
        let max = ui.max_scroll(place);
        match ui.hovered(place, screen.mouse) {
            Some(slot) if matches!(slot, Slot::Order(_) | Slot::Recipe(_)) || shift || max == 0.0 => {
                ui.change(slot, steps as i64 * if control { 10 } else { 1 }, true)
            }
            _ => {
                ui.scroll[2] = (ui.scroll[2] - steps).round().clamp(0.0, max);
                ui.chase = 0.5;
                Vec::new()
            }
        }
    });
    let Some(sounds) = sounds else { return requester::screen_scrolled(host, screen, by > 0.0, shift) };
    for (name, volume, pitch) in sounds {
        play(host, name, volume, pitch);
    }
    true
}

pub fn screen_key(host: &dyn ClientHost, key: &str, modifiers: u32) -> bool {
    with_ui(host, |ui, asks| {
        ui.ignore_char = false;
        if ui.focus == Focus::Address && ui.address.steer(key) {
            return true;
        }
        if key == "key.keyboard.escape" {
            return false;
        }
        match ui.focus {
            Focus::None if key == "key.keyboard.t" => {
                ui.ignore_char = true;
                ui.focus = Focus::Search;
            }
            Focus::Search if key == "key.keyboard.enter" => ui.focus = Focus::None,
            _ if key == "key.keyboard.enter" && modifiers & SHIFT != 0 => asks.extend(ui.send()),
            Focus::Search => {
                if ui.search.key(key) {
                    ui.filter(host, true);
                }
            }
            Focus::Address if key == "key.keyboard.enter" => {
                ui.focus = Focus::None;
                ui.address.follow(false);
            }
            Focus::Address => {
                ui.address.key(key);
            }
            Focus::None if key == "key.keyboard.e" => ui.stage = Stage::Closing,
            Focus::None => {}
        }
        true
    })
    .unwrap_or_else(|| requester::screen_key(host, key))
}

pub fn screen_char(host: &dyn ClientHost, c: char) -> bool {
    with_ui(host, |ui, _| {
        if std::mem::take(&mut ui.ignore_char) {
            return;
        }
        match ui.focus {
            Focus::Search => {
                if ui.search.type_char(c) {
                    ui.filter(host, true);
                }
            }
            Focus::Address => {
                ui.address.type_char(c);
            }
            Focus::None => {}
        }
    })
    .is_some()
        || requester::screen_char(host, c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn categories_follow_each_other() {
        let category = |target, count, hidden| Category { target, hidden, items: vec![0; count], ..Category::default() };
        let mut all = [category(0, 10, false), category(1, 0, false), category(2, 3, true), category(-1, 1, false)];
        assert!(arrange(&mut all));
        assert_eq!(all.map(|c| c.row), [0, 3, 3, 4]);
        // Without a category that has something, there is one plain list.
        let mut all = [category(0, 0, false), category(-1, 3, true)];
        assert!(!arrange(&mut all));
        assert!(!all[1].hidden);
    }

    #[test]
    fn counts_are_shortened_like_create() {
        let all = [(7, " 7"), (64, " 64"), (640, "640"), (1550, "1.5k"), (12_345, "12k"), (3_000_000, "3m"), (INF, "+")];
        for (count, text) in all {
            assert_eq!(count_text(count), text);
        }
    }

    #[test]
    fn the_window_grows_in_rows() {
        let place = Place::new([480.0, 270.0]);
        assert_eq!((place.x, place.y, place.height), (127.0, 7.0, 256.0));
        assert_eq!(Place::new([960.0, 1000.0]).height, 456.0);
        assert_eq!(place.items(), [151.0, 40.0]);
        assert!(place.bar(0.0).is_none() && place.bar(10.0).is_some());
    }

    #[test]
    fn text_is_edited_at_the_cursor() {
        let mut field = Field::new("Bäse".to_owned(), 6);
        field.key("key.keyboard.left");
        assert!(field.type_char('x') && !field.type_char('\n'));
        assert_eq!(field.text, "Bäsxe");
        assert!(field.key("key.keyboard.backspace") && field.key("key.keyboard.delete"));
        assert!(!field.key("key.keyboard.delete"));
        assert_eq!(field.text, "Bäs");
        field.key("key.keyboard.home");
        assert!(!field.key("key.keyboard.backspace") && field.type_char('1'));
        assert_eq!(field.text, "1Bäs");
    }
}
