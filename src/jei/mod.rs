//! Just Enough Items, built into Create for Horizon.
//!
//! From JEI for Horizon 0.4.9 by ckris Gamer / Hark, a port of Just Enough Items by mezz. MIT
//! licensed: see `third_party/jei/LICENSE`. Create's own pages (`CreateJEI`) are in `create`.
//!
//! - The ingredient list beside container screens, in pages, with a search box (`@mod`,
//!   `#tooltip`, `$tag`, `&id`, `-not`, `a | b`).
//! - R over an item shows the recipes that make it, U its uses.
//! - Bookmarks (A over an item) and cheat mode.
//!
//! The rules with no game calls are in `search`, `layout`, `recipes`, `bookmarks` and `cheat`;
//! this file and `index` are the game side.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;

use mod_api::*;

mod bookmarks;
mod cheat;
mod completion;
mod create;
mod create_recipes;
mod config;
mod keys;
mod drag;
mod index;
mod layout;
mod models;
mod recipe_gui;
mod recipes;
mod search;
mod sort;
mod subtypes;
mod transfer;
pub use transfer::STOCK_KEEPER;

use index::{Disp, Entry, RecipeIndex};
use bookmarks::{Bookmarks, Mark, RecipeMark};
use cheat::{CheatReply, CheatRequest, CheatSlotRequest, ClickAction};
use sort::SortOrder;
use layout::{BookmarkLayout, OverlayLayout, Rect};
use recipes::{Deco, Lookup, Mode, Registry, View};
use transfer::Target;

/// Whose settings and key mappings these are: JEI is part of Create here.
const MOD_ID: &str = "create";
/// The namespace of JEI's textures and texts.
const ASSETS: &str = "create_jei";
/// The hidden items' file, beside `bookmarks.txt` (same format).
const HIDDEN_FILE: &str = "hidden.txt";

/// Our textures, copied from JEI's `textures/gui/sprites` (MIT).
fn sprite_name(name: &str) -> String {
    format!("{ASSETS}:gui/sprites/{name}")
}

/// Nine-slice textures: `(name, [w, h], [left, right, top, bottom])`, from JEI's `.mcmeta`.
const GUI_BACKGROUND: (&str, [f32; 2], [f32; 4]) = ("gui_background", [64.0, 64.0], [16.0, 16.0, 16.0, 16.0]);
const SEARCH_BACKGROUND: (&str, [f32; 2], [f32; 4]) = ("search_background", [20.0, 20.0], [6.0, 6.0, 6.0, 6.0]);
const BUTTON: (&str, [f32; 2], [f32; 4]) = ("button_enabled", [20.0, 20.0], [6.0, 6.0, 6.0, 6.0]);
const BUTTON_HOVER: (&str, [f32; 2], [f32; 4]) = ("button_highlight", [20.0, 20.0], [6.0, 6.0, 6.0, 6.0]);
const BUTTON_DISABLED: (&str, [f32; 2], [f32; 4]) = ("button_disabled", [20.0, 20.0], [6.0, 6.0, 6.0, 6.0]);
const BUTTON_PRESSED: (&str, [f32; 2], [f32; 4]) = ("button_pressed", [20.0, 20.0], [6.0, 6.0, 6.0, 6.0]);
const CATALYST_TAB: (&str, [f32; 2], [f32; 4]) = ("catalyst_tab", [28.0, 28.0], [8.0, 9.0, 8.0, 8.0]);
const INGREDIENT_LIST_BACKGROUND: (&str, [f32; 2], [f32; 4]) = ("ingredient_list_background", [64.0, 64.0], [16.0, 16.0, 16.0, 16.0]);
const INGREDIENT_LIST_SLOT: (&str, [f32; 2], [f32; 4]) = ("ingredient_list_slot_background", [18.0, 18.0], [4.0, 4.0, 4.0, 4.0]);
const SLOT: (&str, [f32; 2], [f32; 4]) = ("slot", [18.0, 18.0], [1.0, 1.0, 1.0, 1.0]);
// 0.4.1: the recipe screen's other JEI 26.3 sprites (their `.mcmeta` nine-slice borders).
const BUTTON_PRESSED_HOVER: (&str, [f32; 2], [f32; 4]) = ("button_pressed_highlight", [20.0, 20.0], [6.0, 6.0, 6.0, 6.0]);
const SINGLE_RECIPE_BACKGROUND: (&str, [f32; 2], [f32; 4]) = ("single_recipe_background", [64.0, 64.0], [16.0, 16.0, 16.0, 16.0]);
const RECIPE_PREVIEW_BACKGROUND: (&str, [f32; 2], [f32; 4]) = ("recipe_preview_background", [64.0, 64.0], [16.0, 16.0, 16.0, 16.0]);
const RECIPE_OPTIONS_TAB: (&str, [f32; 2], [f32; 4]) = ("recipe_options_tab", [28.0, 28.0], [8.0, 9.0, 8.0, 8.0]);
const RECIPE_CATALYST_SLOT: (&str, [f32; 2], [f32; 4]) = ("recipe_catalyst_slot_background", [18.0, 18.0], [4.0, 4.0, 4.0, 4.0]);
const SCROLLBAR_BACKGROUND: (&str, [f32; 2], [f32; 4]) = ("scrollbar_background", [14.0, 50.0], [6.0, 6.0, 6.0, 6.0]);
const SCROLLBAR_MARKER: (&str, [f32; 2], [f32; 4]) = ("scrollbar_marker", [12.0, 15.0], [2.0, 2.0, 2.0, 1.0]);
const COMPLETION_BACKGROUND: (&str, [f32; 2], [f32; 4]) = ("completion_overlay_background", [20.0, 20.0], [1.0, 1.0, 1.0, 1.0]);
/// JEI's 13-pixel buttons.
const BTN_H: f32 = recipe_gui::BTN;

// Colours (JEI's `gui/colors.json` where it has one).
const TEXT_WHITE: u32 = 0xFFFF_FFFF;
const TEXT_GREY: u32 = 0xFF80_8080;
const TEXT_TITLE: u32 = 0xFF40_4040;
const SEARCH_ERROR: u32 = 0xFFFF_6060;
const HOVER_FILL: u32 = 0x80FF_FFFF;
const DIM: u32 = 0xA010_1010;

/// The hooks' shared state. Hooks take `&self`; the game calls them on one thread.
static STATE: Mutex<Option<State>> = Mutex::new(None);
/// The areas the list and the recipe view covered last frame, for `screen_exclusion_areas`.
/// Kept apart from `STATE`: the host asks that hook while we draw (`screen_exclusion`).
static PUBLISHED: Mutex<Vec<[f32; 4]>> = Mutex::new(Vec::new());
/// Mod display names by namespace, captured at registration.
static MOD_NAMES: Mutex<Option<HashMap<String, String>>> = Mutex::new(None);
/// The cheat payloads' tokens, handed out at registration (replaced on a reload).
static CHEAT_UP: Mutex<Option<ToServer<CheatRequest>>> = Mutex::new(None);
static CHEAT_DOWN: Mutex<Option<ToClient<CheatReply>>> = Mutex::new(None);
/// 0.3.2: an ingredient dragged onto a slot in cheat mode.
static CHEAT_SLOT_UP: Mutex<Option<ToServer<CheatSlotRequest>>> = Mutex::new(None);
/// The server's answers, received on the network side and read on the next client tick.
static INBOX: Mutex<Vec<CheatReply>> = Mutex::new(Vec::new());
const CHEAT_RED: u32 = 0x40FF_0000;
/// JEI's red over inputs the player lacks.
const MISSING_RED: u32 = 0x66FF_0000;
/// Over a hidden item in edit mode.
const HIDDEN_DIM: u32 = 0xB030_3030;
const CHEAT_PENDING: u32 = 0x40FF_D000;

/// What a lookup, a bookmark or a cheat click is about: an item, or one of its subtypes.
#[derive(Clone, Debug, PartialEq)]
struct Subject {
    key: ItemKey,
    /// The subtype's components (`subtypes`), None for the plain item.
    sub: Option<String>,
    /// The subtype's stack, to draw and name it.
    stack: Option<ItemStack>,
}

impl Subject {
    fn plain(key: ItemKey) -> Self {
        Self { key, sub: None, stack: None }
    }
    fn of(d: &Disp) -> Self {
        Self { key: d.key, sub: d.sub.clone(), stack: d.stack.clone() }
    }
    fn uid(&self, host: &dyn Host) -> String {
        subtypes::uid(&self.key.id(host), self.sub.as_deref())
    }
    fn disp(&self) -> Disp {
        Disp { key: self.key, stack: self.stack.clone(), count: 1, sub: self.sub.clone() }
    }
    fn name(&self, host: &dyn ClientHost) -> String {
        create::disp_name(host, &self.disp())
    }
}

/// What the recipe view shows: one item's recipes or uses, every recipe of one category
/// (a click on its title or a catalyst), or every category (Ctrl+click).
#[derive(Clone, Debug, PartialEq)]
enum Focus {
    Item(Subject),
    Category(usize),
    All,
    /// One exact recipe (a recipe bookmark opened): its output and its index.
    Recipe(Subject, usize),
}

/// The item or subtype a uid (`minecraft:potion{…}`) names in this game, if it has it.
fn subject_from_uid(host: &dyn Host, uid: &str) -> Option<Subject> {
    let (id, comps) = subtypes::split_uid(uid);
    let key = Identifier::parse(id).ok().and_then(|i| host.item_key(&i))?;
    match comps {
        None => Some(Subject::plain(key)),
        Some(c) if create::fluid_of(Some(c)).is_some() => create::fluid_disp(host, create::fluid_of(Some(c))?, 1).map(|d| Subject::of(&d)),
        Some(c) => {
            let stack = host.item_from_snbt(&subtypes::stack_snbt(id, c, 1))?;
            Some(Subject { key, sub: Some(c.to_string()), stack: Some(stack) })
        }
    }
}

/// Something drawn last frame that the pointer can act on.
#[derive(Clone)]
enum Hit {
    Stack(Disp),
    ListPrev,
    ListNext,
    Search,
    PrevCategory,
    NextCategory,
    PrevPage,
    NextPage,
    Tab(usize),
    BookmarkPrev,
    BookmarkNext,
    CheatButton,
    EditButton,
    /// 0.4.0: a row of JEI's quick config menu.
    QuickMenu(usize),
    /// 0.4.0: JEI's bookmark button (show or hide the bookmarks).
    BookmarkButton,
    /// A recipe's "+" button: its index in the recipe index.
    Transfer(usize),
    /// The category title (registry index).
    Title(usize),
    /// A catalyst of the category showing.
    Catalyst(Disp, usize),
    /// An output slot of recipe `.1` in the view: A there bookmarks the whole recipe.
    RecipeOutput(Disp, usize),
    /// A recipe's bookmark button (left of / above its "+").
    BookmarkRecipe(usize),
    /// An entry of the bookmark panel: what it draws, its position in the whole list, its key.
    Bookmark(Disp, usize, String),
    /// 0.4.1: a row of the search completion.
    Completion(usize),
    /// 0.4.1: the recipe screen's sorting buttons and the tab pages' arrows.
    SortBookmarks,
    SortCraftable,
    TabPagePrev,
    TabPageNext,
}

/// A left press on an ingredient of the list or the bookmarks: a click when it is released
/// where it was, a drag (JEI's ghost ingredient) once it moves.
#[derive(Clone)]
struct Press {
    start: [f32; 2],
    disp: Disp,
    source: drag::Source,
    /// The bookmark's key when it started on the bookmark panel.
    key: Option<String>,
    modifiers: u32,
    dragging: bool,
}

/// Cheat mode, as the client knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cheat {
    Off,
    /// Asked the server; clicks still look up until it answers.
    Pending,
    /// The server side of this mod gives and checks permission.
    Server,
    /// A server without this mod: clicks send `/give` commands, which the server checks.
    Commands,
}

/// What the input hooks (which can't send) leave for the next client tick.
enum Out {
    Request(CheatRequest),
    /// A chat line in the player's language: key, arguments, and whether it is an error.
    Notice(&'static str, Vec<String>, bool),
    /// The "+" on a crafting recipe: the game's own viewer transfer by recipe id.
    Transfer { recipe: String, max: bool },
    /// The "+" at the Stock Keeper: what the recipe needs is ordered.
    Order(crate::stock_screen::Chosen),
    /// The "+" on a one-input recipe (furnaces, stonecutter): container clicks.
    SingleInput { target: Target, alts: Vec<ItemKey>, max: bool },
    /// 0.4.1: open the chat box with this text (Share Item to Chat).
    Chat(String),
    /// Cheat mode: an ingredient dropped on a slot (see `State::drop_on_slot`).
    GiveToSlot { req: CheatSlotRequest, fallback_command: Option<String> },
}

struct State {
    registry: Registry,
    /// Ctrl+O; starts from the `lista_visible` setting.
    visible: Option<bool>,
    search: String,
    search_focused: bool,
    /// A character went to the screen's own text box (creative search, anvil name) since the
    /// last click: R and U are left to it.
    typing_elsewhere: bool,
    page: usize,
    items: Option<Vec<Entry>>,
    tooltips_filled: bool,
    tags_filled: bool,
    /// The query the cached filter was made for, and the indices it let through.
    filter: Option<(String, Vec<usize>)>,
    recipes: Option<RecipeIndex>,
    view: Option<View<Focus>>,
    /// Bookmarked uids resolved to their items (a subtype's stack is built once).
    uid_cache: HashMap<String, Option<Subject>>,
    /// Last frame's geometry, for the input hooks.
    overlay: Option<OverlayLayout>,
    frame: Option<recipe_gui::Geom>,
    per_page: usize,
    /// 0.4.1: the tab page shown and the tab it was chosen for (the tab arrows).
    tab_page: Option<(usize, usize)>,
    /// 0.4.1: the sorted recipes of the tab showing: what they were sorted for, when.
    sort_cache: Option<(String, Vec<usize>, u64)>,
    /// 0.4.1: the time the ingredients froze at while the pause key is held.
    cycle_pause: Option<u64>,
    /// 0.4.1: each recipe drawn: its background's rectangle and its index.
    recipe_rects: Vec<(Rect, usize)>,
    /// 0.4.1: the recipe bookmark under the pointer, for JEI's recipe preview.
    preview: Option<usize>,
    /// 0.4.1: how far each "Item Tags" page's grid is scrolled, in rows.
    tag_scroll: HashMap<usize, usize>,
    /// 0.4.1: the search completion: its suggestions, the text they are for, the chosen one,
    /// the first row shown, the text it was hidden for (Escape), whether it showed last frame.
    completion: Vec<completion::Candidate>,
    comp_text: Option<String>,
    comp_sel: usize,
    comp_scroll: usize,
    comp_dismissed: Option<String>,
    comp_shown: bool,
    /// The item names in lower case, for completions with no prefix.
    comp_names: Option<Vec<String>>,
    catalyst_rect: Option<Rect>,
    hits: Vec<(Rect, Hit)>,
    /// The areas we reported, so we can leave them out of the screen's exclusions.
    published: Vec<[f32; 4]>,
    /// Loaded from the data file on first use.
    bookmarks: Option<Bookmarks>,
    bookmark_page: usize,
    bookmark_overlay: Option<BookmarkLayout>,
    cheat: Cheat,
    outbox: Vec<Out>,
    /// The screen recipes can be moved into, as of the last frame.
    target: Option<Target>,
    transfer_targets: Option<transfer::Registrations>,
    tabs_filled: bool,
    /// Hidden items' uids (`hidden.txt`), loaded on first use.
    hidden: Option<Bookmarks>,
    /// The hide-items edit mode: hidden items show (dimmed) and Ctrl+click toggles them.
    edit_mode: bool,
    /// Past searches (Up/Down in the box) and where the box is in them.
    history: Vec<String>,
    history_pos: Option<usize>,
    /// The list's order (the `orden` setting) as applied, and the item indices in that order.
    sort: Option<SortOrder>,
    order: Vec<usize>,
    /// The left press on an ingredient waiting for its release (click) or being dragged.
    press: Option<Press>,
    /// Where the bookmark panel is or would be (with no bookmarks yet): a drop target.
    bookmark_room: Option<Rect>,
    /// 0.3.4: other panels over our columns (the recipe book, effects, other mods): clicks
    /// and scrolls there go to them, not to us.
    foreign: Vec<Rect>,
    /// 0.4.0: JEI's bookmark overlay toggle (the bookmark button; per session, as JEI).
    bookmarks_shown: bool,
    /// 0.4.0: JEI's quick config menu, opened by a click on the config button.
    quick_menu: bool,
    /// Where the bookmark button was drawn (an area we report to other mods).
    bookmark_button_rect: Option<Rect>,
    /// Where the quick menu was drawn.
    quick_rect: Option<Rect>,
    /// 0.4.3: recipe reading a lookup left unfinished (it hit its time limit), carried on in
    /// later frames and ticks without any message.
    recipe_work: Vec<Work>,
    /// 0.4.3: a lookup that found nothing yet because its reading is unfinished: run again
    /// (silently) once that reading is done.
    pending: Option<Pending>,
    /// 0.4.3: the open recipe view's lists grow as unfinished reading comes in.
    view_stale: bool,
    /// 0.4.2: how far the tooltips and creative tabs lazily read for searches have got.
    tooltip_pos: usize,
    tab_pos: usize,
    want_tooltips: bool,
    want_tabs: bool,
    /// The list is in a stand-in order while the tabs for the by-type order are read.
    sort_waiting: bool,
    /// The machines of Create's pages.
    models: models::Models,
    creative_screen: bool,
}

/// 0.4.3: a lookup waiting for its (unfinished) recipe reading.
#[derive(Clone)]
enum Pending {
    Item(Subject, Mode),
    Category(Option<usize>),
}

/// 0.4.3: recipe reading carried on in the background.
#[derive(Clone, PartialEq)]
enum Work {
    /// Everything a lookup of this item reads.
    Key(ItemKey, String),
    /// Every recipe of a category.
    Cat(usize),
    /// The tag names the recipes use (`$` searches, Item Tags pages).
    TagNames,
}

/// 0.4.3: how long one hook call of ours may spend reading recipes, well under Horizon's
/// ~100 ms per call: a lookup (a key press or a click) and the background in a frame and in a
/// client tick. Anything left over goes on in later calls.
const LOOKUP_BUDGET_MS: u64 = 35;
const DRAW_BUDGET_MS: u64 = 4;
const TICK_BUDGET_MS: u64 = 8;

impl State {
    fn new() -> Self {
        Self {
            registry: Registry::vanilla(),
            visible: None,
            search: String::new(),
            search_focused: false,
            typing_elsewhere: false,
            page: 0,
            items: None,
            tooltips_filled: false,
            tags_filled: false,
            filter: None,
            recipes: None,
            view: None,
            uid_cache: HashMap::new(),
            overlay: None,
            frame: None,
            per_page: 1,
            tab_page: None,
            sort_cache: None,
            cycle_pause: None,
            recipe_rects: Vec::new(),
            preview: None,
            tag_scroll: HashMap::new(),
            completion: Vec::new(),
            comp_text: None,
            comp_sel: 0,
            comp_scroll: 0,
            comp_dismissed: None,
            comp_shown: false,
            comp_names: None,
            catalyst_rect: None,
            hits: Vec::new(),
            published: Vec::new(),
            bookmarks: None,
            bookmark_page: 0,
            bookmark_overlay: None,
            cheat: Cheat::Off,
            outbox: Vec::new(),
            target: None,
            transfer_targets: None,
            tabs_filled: false,
            hidden: None,
            edit_mode: false,
            history: Vec::new(),
            history_pos: None,
            sort: None,
            order: Vec::new(),
            press: None,
            bookmark_room: None,
            foreign: Vec::new(),
            bookmarks_shown: true,
            quick_menu: false,
            bookmark_button_rect: None,
            quick_rect: None,
            recipe_work: Vec::new(),
            pending: None,
            view_stale: false,
            tooltip_pos: 0,
            tab_pos: 0,
            want_tooltips: false,
            want_tabs: false,
            sort_waiting: false,
            models: models::Models::default(),
            creative_screen: false,
        }
    }

    fn ensure_bookmarks(&mut self, host: &dyn ClientHost) -> &mut Bookmarks {
        self.bookmarks.get_or_insert_with(|| {
            let read = ConfigPath::new(bookmarks::FILE).ok().and_then(|p| host.data_files().read(&p).ok());
            read.map(|bytes| Bookmarks::parse(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
        })
    }

    /// A press of A over `key`: bookmarks it or takes the bookmark away, and saves the list.
    fn toggle_bookmark(&mut self, host: &dyn ClientHost, subject: &Subject) {
        let id = subject.uid(host);
        let front = config::bookmarks_to_front(host);
        let b = self.ensure_bookmarks(host);
        if front && !b.contains(&id) {
            // JEI's "New Bookmark Placement: Front of List".
            b.insert_at(&id, 0);
        } else {
            b.toggle(&id);
        }
        self.save_bookmarks(host);
    }

    /// The bookmark of recipe `ri` (its output, or its input when it has none, drawn for it).
    fn recipe_mark(&self, host: &dyn ClientHost, ri: usize) -> Option<RecipeMark> {
        let rec = self.recipes.as_ref()?.recs.get(ri)?;
        let d = rec.outputs.iter().chain(&rec.inputs).find_map(|a| a.first())?;
        let output = subtypes::uid(&d.key.id(host), d.sub.as_deref());
        RecipeMark::new(self.registry.get(rec.cat).uid(), &rec.id, &output)
    }

    /// A press of A over a recipe's output, or a click on its bookmark button: bookmarks the
    /// whole recipe or takes its bookmark away, and saves the list.
    fn toggle_recipe_bookmark(&mut self, host: &dyn ClientHost, ri: usize) {
        let Some(mark) = self.recipe_mark(host, ri) else { return };
        self.ensure_bookmarks(host).toggle_recipe(&mark);
        self.save_bookmarks(host);
    }

    fn recipe_bookmarked(&self, host: &dyn ClientHost, ri: usize) -> bool {
        let Some(rec) = self.recipes.as_ref().and_then(|i| i.recs.get(ri)) else { return false };
        let _ = host;
        self.bookmarks.as_ref().is_some_and(|b| b.recipe_key(self.registry.get(rec.cat).uid(), &rec.id).is_some())
    }

    /// The recipe a recipe bookmark names, in this game's recipe index (None when it is gone:
    /// the bookmark stays and still draws its item).
    fn recipe_of_mark(&mut self, host: &dyn ClientHost, m: &RecipeMark) -> Option<usize> {
        self.ensure_recipes(host);
        let cat = self.registry.index(&m.category)?;
        // 0.4.3: only that recipe is read (once; a miss is remembered).
        let deadline = host.millis().saturating_add(LOOKUP_BUDGET_MS);
        let mut idx = self.recipes.take()?;
        let ri = idx.find_id(host, &self.registry, self.items.as_deref().unwrap_or(&[]), cat, &m.recipe, deadline);
        self.recipes = Some(idx);
        ri
    }

    /// Opens exactly recipe `ri` (R or a click on its bookmark), as JEI opens a recipe bookmark.
    fn open_recipe(&mut self, host: &dyn ClientHost, ri: usize) -> bool {
        self.ensure_recipes(host);
        let Some(rec) = self.recipes.as_ref().and_then(|i| i.recs.get(ri)) else { return false };
        let Some(d) = rec.outputs.iter().chain(&rec.inputs).find_map(|a| a.first()) else { return false };
        let subject = Subject::of(d);
        let lookup = Lookup { subject: Focus::Recipe(subject, ri), mode: Mode::Recipes, groups: vec![(rec.cat, vec![ri])], tab: 0, page: 0 };
        self.view = View::open(self.view.take(), lookup);
        self.search_focused = false;
        true
    }

    /// R or U over a bookmark-panel entry: a recipe bookmark's R opens its recipe; anything
    /// else looks up the item drawn. False when nothing opened.
    fn lookup_key(&mut self, host: &dyn ClientHost, key: &str, d: &Disp, mode: Mode) -> bool {
        self.ensure_recipes(host);
        if mode == Mode::Recipes
            && let Some(Mark::Recipe(m)) = Mark::of(key)
            && let Some(ri) = self.recipe_of_mark(host, &m)
        {
            return self.open_recipe(host, ri);
        }
        self.lookup(host, Subject::of(d), mode)
    }

    /// The bookmark-panel position under `mouse`: Some(Some(i)) on entry `i` of the whole list,
    /// Some(None) on the panel past its entries (or where the panel would be with none), None off it.
    fn bookmark_cell_at(&self, mouse: [f32; 2]) -> Option<Option<usize>> {
        if let Some(l) = &self.bookmark_overlay {
            if !l.area.contains(mouse) || self.over_foreign(mouse) {
                return None;
            }
            let total = self.bookmarks.as_ref().map_or(0, Bookmarks::len);
            let per = l.cells.len();
            let cell = l.cells.iter().position(|c| Rect::new(c[0], c[1], layout::CELL, layout::CELL).contains(mouse));
            return Some(cell.map(|c| self.bookmark_page * per + c).filter(|&i| i < total));
        }
        self.bookmark_room.filter(|r| r.contains(mouse)).map(|_| None)
    }

    /// The slot of the open menu under `mouse`, as the client sees it.
    fn slot_under(&self, host: &dyn ClientHost, mouse: [f32; 2]) -> Option<(drag::SlotInfo, i32)> {
        let player = host.local_player()?;
        let menu = player.container_menu(host)?;
        let boxes = menu.slot_boxes(host)?;
        let i = drag::slot_at(&boxes, mouse)?;
        let inventory = match menu.slot_kinds(host).and_then(|k| k.get(i).copied()) {
            Some(MenuSlotKind::Player(n)) => Some(n),
            _ => None,
        };
        let empty = matches!(menu.slot(host, i), Some(None));
        let container = menu.container_id(host).unwrap_or(-1);
        Some((drag::SlotInfo { menu_slot: i, inventory, empty }, container))
    }

    /// The end of a drag: bookmark, reorder, give into a slot (cheat mode), or nothing.
    fn drop_press(&mut self, host: &dyn ClientHost, p: Press, mouse: [f32; 2]) {
        let cell = self.bookmark_cell_at(mouse);
        let slot = if cell.is_none() && self.cheat_active() && self.view.is_none() { self.slot_under(host, mouse) } else { None };
        let container = slot.map_or(-1, |s| s.1);
        match drag::decide(p.source, cell, slot.map(|s| s.0), self.cheat_active(), self.view.is_some()) {
            drag::Drop::Bookmark(at) => {
                let uid = Subject::of(&p.disp).uid(host);
                let b = self.ensure_bookmarks(host);
                if b.contains(&uid) {
                    if let Some(at) = at {
                        b.move_to(&uid, at);
                    }
                } else {
                    b.insert_at(&uid, at.unwrap_or(0));
                }
                self.save_bookmarks(host);
            }
            drag::Drop::Reorder { to, .. } => {
                if let Some(key) = &p.key {
                    self.ensure_bookmarks(host).move_to(key, to);
                    self.save_bookmarks(host);
                }
            }
            drag::Drop::GiveToSlot(info) => self.drop_on_slot(host, &p.disp, info, container),
            drag::Drop::Nothing => {}
        }
    }

    /// Cheat mode, an ingredient dropped on a slot: a stack (or one, per the setting) of it
    /// into that slot when it is empty, else an ordinary give (see `cheat::SlotPlace`).
    fn drop_on_slot(&mut self, host: &dyn ClientHost, d: &Disp, info: drag::SlotInfo, container: i32) {
        let subject = Subject::of(d);
        let max = host.max_stack_size(d.key).unwrap_or(64);
        let full = host.setting_bool("trampa_pila").unwrap_or(false);
        let count = if full { max } else { 1 };
        let item = subject.uid(host);
        // For a server without this mod: `/item replace` into the player's own empty slot.
        let fallback_command = match info.inventory {
            Some(n) if info.empty && cheat::direct_inventory_slot(n) => cheat::slot_fallback_command(n, &subtypes::give_argument(&item), count),
            _ => None,
        };
        let req = CheatSlotRequest {
            item,
            count: VarInt(count as i32),
            container: VarInt(container),
            menu_slot: VarInt(info.menu_slot as i32),
            inventory: VarInt(info.inventory.map_or(-1, |n| n as i32)),
        };
        self.outbox.push(Out::GiveToSlot { req, fallback_command });
    }

    /// A click (press and release in place) on an ingredient of the list, the bookmarks or a
    /// recipe: look up, or give in cheat mode. `key` is the bookmark's when it is one.
    fn click_stack(&mut self, host: &dyn ClientHost, d: &Disp, key: Option<&str>, button: i32, modifiers: u32) {
        let shift = modifiers & 1 != 0;
        let max = host.max_stack_size(d.key).unwrap_or(64);
        // The setting: a plain left click gives one item instead of a stack.
        let full = host.setting_bool("trampa_pila").unwrap_or(true);
        let max = if full || shift || button != 0 { max } else { 1 };
        match cheat::click_action(self.cheat_active(), button, shift, max) {
            ClickAction::Lookup(mode) => {
                match key {
                    Some(k) => self.lookup_key(host, k, d, mode),
                    None => self.lookup(host, Subject::of(d), mode),
                };
            }
            ClickAction::Give(n) => self.cheat_give(host, &Subject::of(d), n, button == 1),
            ClickAction::Nothing => {}
        }
    }

    fn save_bookmarks(&mut self, host: &dyn ClientHost) {
        let Some(b) = self.bookmarks.as_mut() else { return };
        if !b.dirty() {
            return;
        }
        let saved = ConfigPath::new(bookmarks::FILE).ok().is_some_and(|p| host.data_files().write(&p, b.serialize().as_bytes()).is_ok());
        if saved {
            b.mark_saved();
        } else {
            // Kept in memory; the next change tries again.
            self.outbox.push(Out::Notice("jei_horizon.bookmarks.save_failed", vec![], true));
        }
    }

    fn ensure_hidden(&mut self, host: &dyn ClientHost) -> &mut Bookmarks {
        self.hidden.get_or_insert_with(|| {
            let read = ConfigPath::new(HIDDEN_FILE).ok().and_then(|p| host.data_files().read(&p).ok());
            read.map(|bytes| Bookmarks::parse(&String::from_utf8_lossy(&bytes))).unwrap_or_default()
        })
    }

    /// Ctrl+click in edit mode: hides the item or shows it again, and saves the list.
    fn toggle_hidden(&mut self, host: &dyn ClientHost, subject: &Subject) {
        let uid = subject.uid(host);
        let h = self.ensure_hidden(host);
        h.toggle(&uid);
        if h.dirty() {
            let saved = ConfigPath::new(HIDDEN_FILE).ok().is_some_and(|p| host.data_files().write(&p, h.serialize().as_bytes()).is_ok());
            if saved {
                h.mark_saved();
            } else {
                self.outbox.push(Out::Notice("jei_horizon.hidden.save_failed", vec![], true));
            }
        }
        self.filter = None;
    }

    /// The search box loses the focus: its text goes in the history.
    fn leave_search(&mut self) {
        if self.search_focused {
            search::remember(&mut self.history, &self.search);
        }
        self.search_focused = false;
        self.history_pos = None;
    }

    fn cheat_active(&self) -> bool {
        matches!(self.cheat, Cheat::Server | Cheat::Commands)
    }

    /// Ctrl+Y or the button: off turns it on once the server agrees; on turns it off.
    fn toggle_cheat(&mut self) {
        if self.cheat == Cheat::Off {
            self.cheat = Cheat::Pending;
            self.outbox.push(Out::Request(CheatRequest { action: VarInt(cheat::ACT_QUERY), item: String::new(), count: VarInt(0), uses: false }));
        } else {
            self.cheat = Cheat::Off;
            self.outbox.push(Out::Notice("jei_horizon.cheat.off", vec![], false));
        }
    }

    /// A cheat click on `key`: give `count` (the server deletes the cursor stack instead
    /// when there is one).
    fn cheat_give(&mut self, host: &dyn ClientHost, subject: &Subject, count: u32, uses: bool) {
        // A fluid is given in what holds it.
        let item = match (create::fluid_of(subject.sub.as_deref()), &subject.stack) {
            (Some(f), Some(_)) => {
                let (bottle, potion) = f.split_once('/').unwrap_or((f, ""));
                subtypes::uid(bottle, Some(&subtypes::potion(potion)))
            }
            (Some(_), None) => subject.key.id(host),
            _ => subject.uid(host),
        };
        // 0.4.1: JEI's give mode: onto the cursor (its default) or into the inventory.
        // The creative screen's cursor is the client's own, which a server can't fill.
        let action = if config::give_to_cursor(host) && !self.creative_screen { cheat::ACT_GIVE_CURSOR } else { cheat::ACT_GIVE };
        self.outbox.push(Out::Request(CheatRequest { action: VarInt(action), item, count: VarInt(count as i32), uses }));
    }

    /// JEI's overlay toggle (Ctrl+O, the quick menu): kept in the `lista_visible` setting, as
    /// JEI keeps `overlaysEnabled` across launches.
    fn set_visible(&mut self, host: &dyn ClientHost, on: bool) {
        self.visible = Some(on);
        host.set_setting(MOD_ID, "lista_visible", if on { "true" } else { "false" });
        if !on {
            self.search_focused = false;
        }
    }

    fn visible(&self, host: &dyn ClientHost) -> bool {
        self.visible.unwrap_or_else(|| host.setting_bool("lista_visible").unwrap_or(true))
    }

    /// Builds the item list if there is none, in one go as 0.4.0 did (it appears on the first
    /// frame; 0.4.2 spread it over frames and showed nothing until it was done).
    fn ensure_items(&mut self, host: &dyn ClientHost) {
        if self.items.as_ref().is_none_or(Vec::is_empty) {
            let names = MOD_NAMES.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
            self.items = Some(index::build_items(host, &names));
            self.filter = None;
            self.tooltips_filled = false;
            self.tags_filled = false;
            self.tabs_filled = false;
            self.tooltip_pos = 0;
            self.tab_pos = 0;
            self.sort = None;
            self.sort_waiting = false;
            self.comp_names = None;
            self.comp_text = None;
            self.uid_cache.clear();
        }
    }

    /// 0.4.3: the recipe index, empty until lookups fill it (cheap: nothing is read here).
    fn ensure_recipes(&mut self, host: &dyn ClientHost) {
        self.ensure_items(host);
        if self.recipes.is_none() {
            self.recipes = Some(index::build_recipes(&self.registry));
            self.recipe_work.clear();
            self.sort_cache = None;
        }
    }

    fn queue(&mut self, w: Work) {
        if !self.recipe_work.contains(&w) {
            self.recipe_work.push(w);
        }
    }

    /// 0.4.3: runs one piece of recipe reading until `deadline`; true when it is complete.
    fn run_work(&mut self, host: &dyn ClientHost, w: &Work, deadline: u64) -> bool {
        let Some(mut idx) = self.recipes.take() else { return true };
        let items = self.items.as_deref().unwrap_or(&[]);
        let done = match w {
            Work::Key(key, id) => idx.ensure_key(host, &self.registry, items, *key, id, deadline),
            Work::Cat(c) => idx.ensure_cat(host, &self.registry, items, *c, deadline),
            Work::TagNames => idx.ensure_tag_names(host, deadline),
        };
        self.recipes = Some(idx);
        if done && *w == Work::TagNames {
            // Tag searches and completion can now name the recipes' tags too.
            self.tags_filled = false;
            self.filter = None;
            self.comp_text = None;
        }
        done
    }

    /// 0.4.3: what a lookup of `subject` reads, until `deadline`. True when complete; when not,
    /// the rest is queued for the background.
    fn read_for(&mut self, host: &dyn ClientHost, subject: &Subject, mode: Mode, deadline: u64) -> bool {
        self.ensure_recipes(host);
        let id = subject.key.id(host);
        let w = Work::Key(subject.key, id.clone());
        let mut done = self.run_work(host, &w, deadline);
        if !done {
            self.queue(w);
        }
        // A catalyst's uses list its categories whole (JEI's order).
        if mode == Mode::Uses && subject.sub.is_none() {
            for cat in self.registry.catalyst_of(&id) {
                let w = Work::Cat(cat);
                if host.millis() >= deadline || !self.run_work(host, &w, deadline) {
                    self.queue(w);
                    done = false;
                }
            }
        }
        done
    }

    /// 0.4.2/0.4.3: background work, a little per frame and per tick and never a message:
    /// recipe reading a lookup left unfinished (then the open view grows, or the waiting lookup
    /// opens), and the tooltips and creative tabs a search asked for.
    fn pump(&mut self, host: &dyn ClientHost, budget_ms: u64) {
        let deadline = host.millis().saturating_add(budget_ms);
        let mut progressed = false;
        while let Some(w) = self.recipe_work.first().cloned() {
            if progressed && host.millis() >= deadline {
                break;
            }
            let done = self.run_work(host, &w, deadline);
            progressed = true;
            if done {
                self.recipe_work.retain(|x| *x != w);
            } else {
                break;
            }
        }
        if progressed {
            if self.recipe_work.is_empty()
                && let Some(p) = self.pending.take()
            {
                match p {
                    Pending::Item(subject, mode) => {
                        self.lookup(host, subject, mode);
                    }
                    Pending::Category(cat) => self.show_category(host, cat),
                }
            }
        }
        if progressed || self.view_stale {
            self.refresh_view(host);
            self.view_stale = false;
        }
        // Tooltips for `#`-less word searches (JEI searches tooltips by default) and creative
        // tabs, read a slice at a time; the filter is remade when they are all in.
        if self.want_tooltips && !self.tooltips_filled {
            let mut done = true;
            if let Some(items) = self.items.as_mut() {
                while self.tooltip_pos < items.len() {
                    if host.millis() >= deadline {
                        done = false;
                        break;
                    }
                    let e = &mut items[self.tooltip_pos];
                    if let Some(stack) = e.stack.clone().or_else(|| ItemStack::new(e.key, 1)) {
                        e.tooltip = Some(index::tooltip_text(host, &stack));
                    }
                    self.tooltip_pos += 1;
                }
            }
            if done {
                self.tooltips_filled = true;
                self.filter = None;
            }
        }
        if self.want_tabs && !self.tabs_filled {
            let mut done = true;
            if let Some(items) = self.items.as_mut() {
                while self.tab_pos < items.len() {
                    if host.millis() >= deadline {
                        done = false;
                        break;
                    }
                    index::fill_tab(host, &mut items[self.tab_pos]);
                    self.tab_pos += 1;
                }
            }
            if done {
                self.tabs_filled = true;
                self.sort = None;
                self.filter = None;
                self.comp_text = None;
            }
        }
    }

    /// 0.4.3: per client tick: the background work, and (as JEI reads the recipes when the
    /// world loads) the game's recipe lists one type per tick, then the tag names the recipes
    /// use, so the first lookups have little to read. Each step is one host call or a slice.
    fn tick_work(&mut self, host: &dyn ClientHost) {
        self.pump(host, TICK_BUDGET_MS);
        if !self.recipe_work.is_empty() {
            return;
        }
        if self.recipes.is_none() {
            self.recipes = Some(index::build_recipes(&self.registry));
            self.sort_cache = None;
        }
        let ready = self.recipes.as_mut().is_none_or(|idx| idx.prefetch(host));
        if ready && self.recipes.as_ref().is_some_and(|idx| !idx.tag_names_ready()) {
            self.queue(Work::TagNames);
        }
    }

    /// 0.4.3: the open recipe view's lists, made again from what has been read (it grows while
    /// a lookup's reading finishes in the background). Keeps the category shown.
    fn refresh_view(&mut self, host: &dyn ClientHost) {
        let Some(look) = self.view.as_ref().map(|v| v.top().clone()) else { return };
        let groups = match &look.subject {
            Focus::Item(subject) => self.lookup_groups(host, subject, look.mode),
            Focus::Category(c) => self.category_groups(Some(*c)),
            Focus::All => self.category_groups(None),
            Focus::Recipe(..) => return,
        };
        if groups.is_empty() || groups == look.groups {
            return;
        }
        let shown = look.groups.get(look.tab).map(|g| g.0);
        let tab = shown.and_then(|c| groups.iter().position(|g| g.0 == c)).unwrap_or(0);
        if let Some(v) = self.view.as_mut() {
            let top = v.top_mut();
            if top.tab != tab {
                top.page = 0;
            }
            top.tab = tab;
            top.groups = groups;
        }
    }

    /// The list's entries the search lets through.
    fn filtered(&mut self, host: &dyn ClientHost) -> &[usize] {
        self.ensure_items(host);
        // The `orden` setting: (re)sort when it changed (polled; a change applies next frame).
        let want = SortOrder::from_choice(host.setting_choice("orden"));
        if self.sort != Some(want) {
            // 0.4.2: the tabs are read over frames (`pump`); sort by name meanwhile.
            let ready = want != SortOrder::Type || self.tabs_filled;
            if !ready {
                self.want_tabs = true;
            }
            if ready || !self.sort_waiting {
                let applied = if ready { want } else { SortOrder::from_choice(None) };
                self.order = sort::sort_indices(self.items.as_deref().unwrap_or(&[]), applied);
                self.filter = None;
            }
            self.sort_waiting = !ready;
            if ready {
                self.sort = Some(want);
            }
        }
        let modes = config::search_modes(host);
        let n_items = self.items.as_ref().map_or(0, Vec::len);
        let cache_key = format!("{}\u{0}{:?}\u{0}{n_items}", self.search, modes);
        let fresh = self.filter.as_ref().is_some_and(|(q, _)| *q == cache_key);
        if !fresh {
            let query = search::parse_with(&self.search, modes);
            // 0.4.2: tooltips and tabs are read over frames by `pump` (all at once in one
            // frame ran past Horizon's per-call budget); the filter is remade when they are in.
            if query.uses(search::Field::Tooltip) && !self.tooltips_filled {
                self.want_tooltips = true;
            }
            if query.uses(search::Field::Tag) && !self.tags_filled {
                self.ensure_recipes(host);
                // 0.4.3: the recipes' tag names are a walk over their JSON (prefetched in the
                // background); until it is done, the common tags.
                let deadline = host.millis().saturating_add(DRAW_BUDGET_MS);
                let ready = self.run_work(host, &Work::TagNames, deadline);
                if !ready {
                    self.queue(Work::TagNames);
                }
                if let Some(items) = self.items.as_mut() {
                    for e in items.iter_mut() {
                        e.tags.clear();
                    }
                    index::fill_tags(host, items);
                }
                self.tags_filled = ready;
            }
            if query.uses(search::Field::CreativeTab) && !self.tabs_filled {
                self.want_tabs = true;
            }
            let edit = self.edit_mode;
            let hidden: Vec<String> = if edit { Vec::new() } else { self.ensure_hidden(host).ids().to_vec() };
            let items = self.items.as_deref().unwrap_or(&[]);
            let hits = self.order.iter().copied().filter(|&i| i < items.len() && search::matches(&query, &items[i]) && !hidden.contains(&items[i].uid)).collect();
            self.filter = Some((cache_key, hits));
            self.page = 0;
        }
        &self.filter.as_ref().expect("just filled").1
    }

    /// Opens the recipes (R) or uses (U) of `key`; false when there are none.
    /// 0.4.3: reads only what this item needs (as 0.4.0 read on demand); what does not fit in
    /// this call goes on in the background and the view grows, with no message.
    fn lookup(&mut self, host: &dyn ClientHost, subject: Subject, mode: Mode) -> bool {
        let deadline = host.millis().saturating_add(LOOKUP_BUDGET_MS);
        let done = self.read_for(host, &subject, mode, deadline);
        let groups = self.lookup_groups(host, &subject, mode);
        if groups.is_empty() {
            if !done {
                self.pending = Some(Pending::Item(subject, mode));
                return true;
            }
            return false;
        }
        let lookup = Lookup { subject: Focus::Item(subject), mode, groups, tab: 0, page: 0 };
        self.view = View::open(self.view.take(), lookup);
        self.search_focused = false;
        self.view_stale = !done;
        true
    }

    /// The categories and recipes a lookup shows, from what has been read.
    fn lookup_groups(&self, host: &dyn ClientHost, subject: &Subject, mode: Mode) -> Vec<(usize, Vec<usize>)> {
        let Some(idx) = self.recipes.as_ref() else { return Vec::new() };
        let key = subject.key;
        // A subtype (a potion, an enchanted book) shows the recipes naming it exactly; when
        // none does, those naming the plain item.
        let fluid = create::fluid_of(subject.sub.as_deref()).is_some();
        let narrow = |list: &[usize], outputs: bool| -> Vec<usize> {
            if subject.sub.is_none() {
                // Not the recipes that only name the fluid this item stands for.
                let held = |r: &usize| {
                    let rec = &idx.recs[*r];
                    let slots = if outputs { &rec.outputs } else { &rec.inputs };
                    rec.view.is_none() || slots.iter().flatten().any(|d| d.key == key && create::fluid_of(d.sub.as_deref()).is_none())
                };
                return list.iter().copied().filter(held).collect();
            }
            let has = |r: usize, exact: bool| {
                let rec = &idx.recs[r];
                let slots = if outputs { &rec.outputs } else { &rec.inputs };
                slots.iter().flatten().any(|d| d.key == key && if exact { d.sub == subject.sub } else { d.sub.is_none() })
            };
            let exact: Vec<usize> = list.iter().copied().filter(|&r| has(r, true)).collect();
            if fluid || !exact.is_empty() { exact } else { list.iter().copied().filter(|&r| has(r, false)).collect() }
        };
        let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
        // 0.4.3: a set for the duplicates check (a station's category can hold a thousand).
        let mut seen: HashSet<usize> = HashSet::new();
        let mut add = |groups: &mut Vec<(usize, Vec<usize>)>, cat: usize, rec: usize| {
            if !seen.insert(rec) {
                return;
            }
            match groups.iter_mut().find(|g| g.0 == cat) {
                Some(g) => g.1.push(rec),
                None => groups.push((cat, vec![rec])),
            }
        };
        match mode {
            Mode::Recipes => {
                for r in narrow(idx.by_output.get(&key).map(Vec::as_slice).unwrap_or(&[]), true) {
                    add(&mut groups, idx.recs[r].cat, r);
                }
                groups.sort_by_key(|g| g.0);
            }
            Mode::Uses => {
                // A catalyst's own categories come first, whole (JEI's order).
                let id = if subject.sub.is_none() { key.id(host) } else { String::new() };
                for cat in self.registry.catalyst_of(&id) {
                    for &r in idx.by_cat.get(cat).map(Vec::as_slice).unwrap_or(&[]) {
                        add(&mut groups, cat, r);
                    }
                }
                let first = groups.len();
                for r in narrow(idx.by_input.get(&key).map(Vec::as_slice).unwrap_or(&[]), false) {
                    add(&mut groups, idx.recs[r].cat, r);
                }
                groups[first..].sort_by_key(|g| g.0);
            }
        }
        // JEI's `RecipeSortUtil.sortRecipeCategories`: the categories the open screen can
        // craft (it has a transfer handler for them) come first.
        if let Some(t) = self.target {
            groups.sort_by_key(|g| !transfer::handles(t, self.registry.get(g.0).uid()));
        }
        groups.retain(|g| !g.1.is_empty() && g.0 < self.registry.len());
        groups
    }

    /// 0.3.4: the pointer is over another panel (the recipe book, another mod's) and no
    /// recipe view is open: that panel gets the input.
    fn over_foreign(&self, mouse: [f32; 2]) -> bool {
        self.view.is_none() && self.foreign.iter().any(|r| r.contains(mouse))
    }

    fn hit_at(&self, mouse: [f32; 2]) -> Option<Hit> {
        // Last drawn is on top.
        self.hits.iter().rev().find(|(r, _)| r.contains(mouse)).map(|(_, h)| h.clone())
    }

    /// The item under the pointer: ours, else the screen's hovered slot.
    fn hovered_item(&self, host: &dyn ClientHost, mouse: [f32; 2]) -> Option<Subject> {
        match self.hit_at(mouse) {
            Some(Hit::Stack(d)) | Some(Hit::Catalyst(d, _)) | Some(Hit::RecipeOutput(d, _)) | Some(Hit::Bookmark(d, _, _)) => Some(Subject::of(&d)),
            Some(_) => None,
            None if self.view.is_none() && self.target == Some(Target::StockKeeper) => {
                crate::stock_screen::hovered_item(host, mouse).map(Subject::plain)
            }
            None if self.view.is_none() => host.screen_hovered_item().map(Subject::plain),
            None => None,
        }
    }

    /// Every recipe of category `cat` (JEI's click on the title or a catalyst), or with None
    /// every category (Ctrl+click), opened over the current lookup.
    /// 0.4.3: the categories are read as far as this call allows; the rest comes in in the
    /// background and the view grows, with no message.
    fn show_category(&mut self, host: &dyn ClientHost, cat: Option<usize>) {
        self.ensure_recipes(host);
        let deadline = host.millis().saturating_add(LOOKUP_BUDGET_MS);
        let cats: Vec<usize> = match cat {
            Some(c) => vec![c],
            None => (0..self.registry.len()).collect(),
        };
        let mut done = true;
        for c in cats {
            let w = Work::Cat(c);
            if !done || !self.run_work(host, &w, deadline) {
                self.queue(w);
                done = false;
            }
        }
        let current = self.view.as_ref().map(|v| {
            let t = v.top();
            t.groups.get(t.tab).map(|g| g.0)
        });
        let groups = self.category_groups(cat);
        if groups.is_empty() && !done {
            self.pending = Some(Pending::Category(cat));
            return;
        }
        // The category list opens on the category that was showing.
        let tab = match (cat, current.flatten()) {
            (None, Some(c)) => groups.iter().position(|g| g.0 == c).unwrap_or(0),
            _ => 0,
        };
        let focus = cat.map_or(Focus::All, Focus::Category);
        self.view = View::open(self.view.take(), Lookup { subject: focus, mode: Mode::Recipes, groups, tab, page: 0 });
        self.view_stale = !done;
    }

    /// The recipes of category `cat` (or of every category), as far as they have been read.
    fn category_groups(&self, cat: Option<usize>) -> Vec<(usize, Vec<usize>)> {
        let Some(idx) = self.recipes.as_ref() else { return Vec::new() };
        match cat {
            Some(c) => vec![(c, idx.by_cat.get(c).cloned().unwrap_or_default())],
            None => (0..self.registry.len()).map(|c| (c, idx.by_cat.get(c).cloned().unwrap_or_default())).collect(),
        }
        .into_iter()
        .filter(|g| !g.1.is_empty())
        .collect()
    }

    fn transfer_accepts(&self, target: Target, uid: &str, cells: &[usize]) -> bool {
        self.transfer_targets.as_ref().is_some_and(|r| r.accepts(target, uid, cells))
    }

    /// A click on recipe `ri`'s "+": queue the move for the next tick and close the view, as
    /// JEI goes back to the screen after a transfer. Nothing when the screen doesn't take it.
    fn start_transfer(&mut self, ri: usize, max: bool) {
        let Some(target) = self.target else { return };
        let Some(rec) = self.recipes.as_ref().and_then(|idx| idx.recs.get(ri)) else { return };
        let uid = self.registry.get(rec.cat).uid();
        let cells: Vec<usize> = (0..rec.inputs.len()).filter(|&i| !rec.inputs[i].is_empty()).collect();
        if !transfer::recipe_transferable(target, rec.transfer, rec.server_recipe) || !self.transfer_accepts(target, uid, &cells) {
            return;
        }
        let out = if target == Target::StockKeeper {
            let Some(made) = rec.outputs.first().and_then(|o| o.first()) else { return };
            let ingredient = |i: usize| rec.inputs[i].iter().map(|d| d.key).collect();
            Out::Order(crate::stock_screen::Chosen {
                id: rec.id.clone(),
                output: made.stack.clone().or_else(|| ItemStack::new(made.key, 1)),
                makes: made.count.max(1),
                ingredients: cells.iter().map(|i| ingredient(*i)).collect(),
                cells: (uid == "minecraft:crafting").then(|| crate::stock_screen::crafter_cells(&cells, rec.shape.shapeless)),
                max,
            })
        } else if transfer::single_input_slots(target).is_some() {
            let alts = rec.inputs.first().map(|a| a.iter().map(|d| d.key).collect()).unwrap_or_default();
            Out::SingleInput { target, alts, max }
        } else {
            Out::Transfer { recipe: rec.id.clone(), max }
        };
        self.outbox.push(out);
        self.close_view();
    }

    fn close_view(&mut self) {
        self.view = None;
        self.frame = None;
        self.catalyst_rect = None;
    }
}

/// Runs `f` on the state; None if a hook re-entered while it was held (the host calling one
/// of our hooks from inside a call we made), which then does nothing.
fn with_state<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let mut guard = match STATE.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(e)) => e.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(f(guard.get_or_insert_with(State::new)))
}

/// Screens the list shows beside: every container and the player's inventory (all report
/// `inventory`), and the creative inventory.
fn our_screen(screen: &ScreenView<'_>) -> bool {
    on() && matches!(screen.id, "inventory" | "creative")
}

// ------------------------------------------------------------------------------- text

/// English fallbacks for when the language files are not loaded.
fn fallback(key: &str) -> &'static str {
    match key {
        "jei_horizon.category.crafting" => "Crafting",
        "jei_horizon.category.smelting" => "Smelting",
        "jei_horizon.category.blasting" => "Blasting",
        "jei_horizon.category.smoking" => "Smoking",
        "jei_horizon.category.campfire" => "Campfire Cooking",
        "jei_horizon.category.stonecutting" => "Stonecutting",
        "jei_horizon.category.smithing" => "Smithing",
        "jei_horizon.category.brewing" => "Brewing",
        "jei_horizon.category.fuel" => "Fuel",
        "jei_horizon.category.composting" => "Composting",
        "jei_horizon.cooking.experience" => "%s XP",
        "jei_horizon.cooking.time" => "%ss",
        "jei_horizon.fuel.smelts_one" => "Smelts 1 item",
        "jei_horizon.fuel.smelts" => "Smelts %s items",
        "jei_horizon.composting.chance" => "Chance: %s%%",
        "jei_horizon.shapeless" => "Shapeless Recipe",
        "jei_horizon.recipes_for" => "Recipes for %s",
        "jei_horizon.uses_of" => "Uses of %s",
        "jei_horizon.catalysts" => "Made in",
        "jei_horizon.search.hint" => "Search (Ctrl+F)",
        "jei_horizon.page.prev" => "Previous page",
        "jei_horizon.page.next" => "Next page",
        "jei_horizon.category.prev" => "Previous category",
        "jei_horizon.category.next" => "Next category",
        "jei_horizon.view.back" => "Backspace: back",
        "jei_horizon.tooltip.keys" => "R: recipes  U: uses",
        "jei_horizon.cheat.button.off" => "Cheat mode: off",
        "jei_horizon.cheat.button.pending" => "Cheat mode: asking the server…",
        "jei_horizon.cheat.button.on" => "Cheat mode enabled.",
        "jei_horizon.cheat.button.commands" => "Cheat mode enabled (with /give: needs operator).",
        "jei_horizon.cheat.button.hint" => "Click or press Ctrl+Y to toggle it.",
        "jei_horizon.cheat.tooltip" => "Click: stack · Right click: one · Holding an item: delete it",
        "jei_horizon.cheat.on" => "Cheat mode enabled. Click an item to get it; click the list while holding a stack to delete it.",
        "jei_horizon.cheat.off" => "Cheat mode disabled.",
        "jei_horizon.cheat.commands" => "This server doesn't have JEI for Horizon: cheat mode uses /give, which needs operator status.",
        "jei_horizon.cheat.no_permission" => "You do not have permission to use JEI's cheat mode (operator or creative mode only). Showing recipes instead.",
        "jei_horizon.cheat.failed" => "Couldn't give %s.",
        "jei_horizon.cheat.error" => "Couldn't reach the server for cheat mode.",
        "jei_horizon.bookmarks.remove_hint" => "A: remove bookmark",
        "jei_horizon.bookmarks.save_failed" => "Couldn't save the bookmarks file; they stay until the game closes.",
        "jei_horizon.view.show_all" => "Click: show all recipes",
        "jei_horizon.view.category_list" => "Ctrl+click: list of categories",
        "jei_horizon.view.all_of" => "All recipes: %s",
        "jei_horizon.view.all_categories" => "All categories",
        "jei_horizon.category.anvil" => "Anvil",
        "jei_horizon.category.information" => "Information",
        "jei_horizon.anvil.cost" => "Enchantment Cost: %s",
        "jei_horizon.transfer.move" => "Move Items",
        "jei_horizon.transfer.move_max" => "Shift+click: move as many as possible",
        "jei_horizon.transfer.missing" => "Missing Items:",
        "jei_horizon.transfer.no_fit" => "Can't move these items into this screen",
        "jei_horizon.transfer.no_fit_hint" => "Open a crafting table (or your inventory for 2x2 recipes), or the matching furnace or stonecutter.",
        "jei_horizon.transfer.cursor" => "Put down the item you are holding first.",
        "jei_horizon.transfer.none" => "You don't have the items for that recipe.",
        "jei_horizon.transfer.failed" => "Couldn't move the items.",
        "jei_horizon.bookmarks.recipe_hint" => "A: bookmark this recipe",
        "jei_horizon.bookmarks.recipe_add" => "Bookmark this recipe",
        "jei_horizon.bookmarks.recipe_remove" => "Remove recipe bookmark",
        "jei_horizon.bookmarks.recipe_of" => "Recipe: %s",
        "jei_horizon.bookmarks.ingredients" => "Ingredients:",
        "jei_horizon.bookmarks.recipe_open" => "R / click: show this recipe",
        "jei_horizon.bookmarks.recipe_missing" => "This recipe is not in this world",
        "jei_horizon.drag.hint" => "Drag to move it",
        "jei_horizon.bookmarks.preview_hint" => "Hold %s to preview the recipe",
        "jei_horizon.givemode.inventory" => "Inventory",
        "jei_horizon.givemode.mouse_pickup" => "Mouse Pickup",
        "gui.jei.category.tagInformation.item" => "Item Tags",
        "gui.jei.category.tagInformation" => "%s Tags",
        _ => "",
    }
}

/// 0.4.0: the port's own keys that have a text in JEI's language files: JEI's key is read
/// first, so the texts (and their translations in every language JEI ships) are JEI's own.
fn jei_alias(key: &str) -> Option<&'static str> {
    Some(match key {
        "jei_horizon.category.crafting" => "gui.jei.category.craftingTable",
        "jei_horizon.category.smelting" => "gui.jei.category.smelting",
        "jei_horizon.category.blasting" => "gui.jei.category.blasting",
        "jei_horizon.category.smoking" => "gui.jei.category.smoking",
        "jei_horizon.category.campfire" => "gui.jei.category.campfire",
        "jei_horizon.category.stonecutting" => "gui.jei.category.stoneCutter",
        "jei_horizon.category.smithing" => "block.minecraft.smithing_table",
        "jei_horizon.category.brewing" => "gui.jei.category.brewing",
        "jei_horizon.category.fuel" => "gui.jei.category.smelting_fuel",
        "jei_horizon.category.composting" => "gui.jei.category.compostable",
        "jei_horizon.category.anvil" => "block.minecraft.anvil",
        "jei_horizon.category.information" => "gui.jei.category.itemInformation",
        "jei_horizon.cooking.experience" => "gui.jei.category.smelting.experience",
        "jei_horizon.cooking.time" => "gui.jei.category.smelting.time.seconds",
        "jei_horizon.fuel.smelts_one" => "gui.jei.category.fuel.smeltCount.single",
        "jei_horizon.fuel.smelts" => "gui.jei.category.fuel.smeltCount",
        "jei_horizon.composting.chance" => "gui.jei.category.compostable.chance",
        "jei_horizon.shapeless" => "jei.tooltip.shapeless.recipe",
        "jei_horizon.transfer.move" => "jei.tooltip.transfer",
        "jei_horizon.transfer.missing" => "jei.tooltip.error.recipe.transfer.missing",
        "jei_horizon.cheat.button.on" => "jei.tooltip.cheat.mode.button.enabled",
        "jei_horizon.cheat.no_permission" => "jei.chat.error.no.cheat.permission.1",
        "jei_horizon.bookmarks.recipe_add" => "jei.tooltip.bookmarks.recipe.add",
        "jei_horizon.bookmarks.recipe_remove" => "jei.tooltip.bookmarks.recipe.remove",
        "jei_horizon.bookmarks.ingredients" => "jei.tooltip.recipe.tooltips.craft.ingredients",
        "jei_horizon.view.show_all" => "jei.tooltip.show.recipes",
        _ => return None,
    })
}

/// `key` in the player's language with `%s` (and JEI's `%1$s`) filled from `args` (`%%` is a
/// percent sign).
fn tr(host: &dyn ClientHost, key: &str, args: &[String]) -> String {
    let pattern = jei_alias(key)
        .and_then(|k| host.translate(k))
        .or_else(|| host.translate(key))
        .unwrap_or_else(|| {
            let f = fallback(key);
            if f.is_empty() { key.to_string() } else { f.to_string() }
        });
    format_args_jei(&pattern, args)
}

/// Java's `String.format` subset that language files use: `%s`, `%d`, `%n$s` and `%%`.
fn format_args_jei(pattern: &str, args: &[String]) -> String {
    let mut out = String::new();
    let mut next = 0usize;
    let mut chars = pattern.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.peek().copied() {
            Some('s') | Some('d') => {
                chars.next();
                out.push_str(args.get(next).map(String::as_str).unwrap_or(""));
                next += 1;
            }
            Some('%') => {
                chars.next();
                out.push('%');
            }
            Some(d) if d.is_ascii_digit() => {
                let mut look = chars.clone();
                let mut n = 0usize;
                while let Some(&d) = look.peek() {
                    if let Some(v) = d.to_digit(10) {
                        n = n * 10 + v as usize;
                        look.next();
                    } else {
                        break;
                    }
                }
                if look.peek() == Some(&'$') {
                    look.next();
                    if matches!(look.peek(), Some('s') | Some('d')) {
                        look.next();
                        chars = look;
                        out.push_str(args.get(n.saturating_sub(1)).map(String::as_str).unwrap_or(""));
                        continue;
                    }
                }
                out.push('%');
            }
            _ => out.push('%'),
        }
    }
    out
}

/// A tooltip line in the given named colour (`blue`, `gray`), italic when asked.
fn styled(text: String, color: &str, italic: bool) -> Text {
    let mut style = mod_api::text::TextStyle::default();
    style.color = Some(color.to_string());
    if italic {
        style.italic = Some(true);
    }
    Text::literal(text).with_style(style)
}

fn mod_name_of(host: &dyn ClientHost, key: ItemKey) -> String {
    let id = key.id(host);
    let ns = id.split(':').next().unwrap_or("minecraft").to_string();
    let names = MOD_NAMES.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
    index::mod_name(&names, &ns)
}

// ------------------------------------------------------------------------------- drawing

fn nine(draw: &mut dyn DrawContext, tex: (&str, [f32; 2], [f32; 4]), dst: Rect) {
    let name = sprite_name(tex.0);
    let parts = layout::nine_slice(tex.1, tex.2, dst);
    let mut ok = true;
    for (src, d) in parts {
        ok &= draw.sprite(&name, src, d, None);
    }
    if !ok {
        // Texture missing: a flat vanilla-grey panel keeps the screen usable.
        draw.fill(dst.to_array(), 0xFFC6_C6C6);
    }
}

fn sprite(draw: &mut dyn DrawContext, name: &str, w: f32, h: f32, at: [f32; 2]) {
    draw.sprite(&sprite_name(name), [0.0, 0.0, w, h], [at[0], at[1], w, h], None);
}

/// One alternative's icon at `at` (the 16x16 icon's corner), with its count.
fn draw_disp(draw: &mut dyn DrawContext, d: &Disp, at: [f32; 2]) {
    if let Some(fluid) = create::fluid_of(d.sub.as_deref()) {
        return create::draw_fluid(draw, fluid, at, 16.0);
    }
    match &d.stack {
        Some(s) => {
            draw.item_stack(s, at, 16.0);
        }
        None => {
            draw.item(d.key, at, 16.0);
        }
    }
    if d.count > 1 {
        let t = d.count.to_string();
        let w = draw.text_width(&t);
        draw.text(&t, [at[0] + 17.0 - w, at[1] + 9.0], TEXT_WHITE, true);
    }
}

fn arrow_button(draw: &mut dyn DrawContext, r: Rect, next: bool, hovered: bool) {
    nine(draw, if hovered { BUTTON_HOVER } else { BUTTON }, r);
    let icon = if next { "icons/arrow_next" } else { "icons/arrow_previous" };
    sprite(draw, icon, 9.0, 7.0, [r.x + ((r.w - 9.0) / 2.0).floor(), r.y + ((r.h - 7.0) / 2.0).floor()]);
}

/// Words of `text` in lines at most `width` wide.
fn wrap_text(draw: &mut dyn DrawContext, text: &str, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
        if !line.is_empty() && draw.text_width(&candidate) > width {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        } else {
            line = candidate;
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

fn centered_text(draw: &mut dyn DrawContext, text: &str, r: Rect, color: u32, shadow: bool) {
    let w = draw.text_width(text);
    draw.text(text, [r.x + ((r.w - w) / 2.0).floor(), r.y + ((r.h - 8.0) / 2.0).floor()], color, shadow);
}

/// Tooltip lines for an item: its own lines, then the mod's name (blue, italic, as JEI).
fn item_tooltip_lines(host: &dyn ClientHost, d: &Disp, extra: &[Text]) -> Vec<Text> {
    let fluid = create::fluid_of(d.sub.as_deref());
    let mut lines: Vec<Text> = Vec::new();
    if let Some(f) = fluid && d.stack.is_none() {
        lines.push(Text::literal(create::fluid_name(host, f, None)));
        lines.extend_from_slice(extra);
        let names = MOD_NAMES.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
        lines.push(styled(index::mod_name(&names, f.split(':').next().unwrap_or("minecraft")), "blue", true));
        return lines;
    }
    let stack = d.stack.clone().or_else(|| ItemStack::new(d.key, 1));
    if let Some(stack) = &stack
        && let Some(els) = ItemResource::of(stack).tooltip(host, false, false)
    {
        for el in els {
            if let Some(t) = index::element_text!(el) {
                lines.push(t);
            }
        }
    }
    // Our own tooltip hook already named the mod: it goes last here, after `extra`.
    let own = mod_name_of(host, d.key);
    if lines.len() > 1 && lines.last().and_then(|t| host.text_string(t).ok()).is_some_and(|t| t == own) {
        lines.pop();
    }
    if lines.is_empty() {
        let name = stack.as_ref().map(|s| host.hover_name(s)).unwrap_or_default();
        lines.push(Text::literal(name));
    }
    lines.extend_from_slice(extra);
    // Every potion is Create's one potion fluid.
    let name = if fluid.is_some() { index::mod_name(&MOD_NAMES.lock().ok().and_then(|g| g.clone()).unwrap_or_default(), "create") } else { own };
    lines.push(styled(name, "blue", true));
    lines
}

impl State {
    /// Draws the list and, over the screen, the recipe view. Records what the pointer can hit.
    fn draw(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, screen: &ScreenView<'_>) {
        self.hits.clear();
        let gui = draw.size();
        let mouse = screen.mouse;
        self.creative_screen = screen.id == "creative";
        if self.transfer_targets.is_none() {
            let mut registrations = transfer::Registrations::default();
            // There is no resource enumeration API; inspect the conventional file in each
            // namespace supplied by a loaded mod. Resource packs may override each file.
            let namespaces = MOD_NAMES.lock().ok().and_then(|g| g.as_ref().map(|m| m.keys().cloned().collect::<Vec<_>>())).unwrap_or_default();
            for namespace in namespaces {
                if let Ok(id) = Identifier::parse(&format!("{namespace}:jei_horizon/transfer_targets.json")) {
                    if let Some(bytes) = host.resource(PackType::ClientResources, &id) {
                        registrations.add_json(&bytes);
                    }
                }
            }
            self.transfer_targets = Some(registrations);
        }
        // Vanilla handlers keep precedence over declarations.
        self.target = transfer::target_for_screen(screen.id, screen.menu, screen.slots)
            .or_else(|| self.transfer_targets.as_ref().and_then(|r| r.target(screen.id, screen.menu)));
        // The list, built on the first frame as in 0.4.0; then a little background work
        // (0.4.3: recipe reading a lookup left unfinished, tooltips and tabs for searches).
        self.ensure_items(host);
        self.pump(host, DRAW_BUDGET_MS);
        let millis = host.millis();
        let mut tooltip: Option<Vec<Text>> = None;
        self.bookmark_button_rect = None;
        // The view's bookmark buttons read the list.
        self.ensure_bookmarks(host);

        if self.view.is_some() {
            tooltip = self.draw_view(host, draw, gui, mouse, millis);
        } else {
            self.frame = None;
            self.catalyst_rect = None;
        }

        let visible = self.visible(host);
        if !visible {
            // JEI keeps its config button with overlays hidden, to say how to show them again.
            let panel = self.frame.as_ref().map(recipe_panel).unwrap_or_else(|| Rect::from_array(screen.rect));
            let left = host.setting_bool("lista_izquierda").unwrap_or(false);
            let p = if left { panel.mirrored(gui[0]) } else { panel };
            let l = layout::overlay_with(gui, p, &[], config::max_columns(host), config::max_rows(host)).map(|l| if left { l.mirrored(gui[0]) } else { l });
            if let Some(l) = l
                && let Some(t) = self.draw_config_button(host, draw, l.cheat_button, mouse)
            {
                tooltip = Some(t);
            }
        }
        if visible {
            // 0.4.1: with the recipe screen open the lists sit beside it, as JEI's do (JEI reads
            // the recipe screen's own area, `getProperties`), and the screen below is covered.
            let view_panel = self.frame.as_ref().map(recipe_panel);
            let panel = view_panel.unwrap_or_else(|| Rect::from_array(screen.rect));
            let published = self.published.clone();
            let exclusions: Vec<Rect> = if view_panel.is_some() || self.target == Some(Target::StockKeeper) {
                Vec::new()
            } else {
                let raw: Vec<Rect> = host.screen_exclusion().into_iter().filter(|a| !published.iter().any(|p| p == a)).map(Rect::from_array).collect();
                // 0.4.2: the open recipe book's category tabs stick out left of its panel, and the
                // host reports the panel only: JEI adds the tabs too (`RecipeBookGuiHandler`).
                layout::with_book_tabs(&raw, panel)
            };
            self.foreign = exclusions.clone();
            // The list-on-the-left setting: lay out for a mirrored screen, then mirror back.
            let left = host.setting_bool("lista_izquierda").unwrap_or(false);
            let (panel, exclusions) = if left { (panel.mirrored(gui[0]), exclusions.iter().map(|e| e.mirrored(gui[0])).collect()) } else { (panel, exclusions) };
            self.overlay = layout::overlay_with(gui, panel, &exclusions, config::max_columns(host), config::max_rows(host)).map(|l| if left { l.mirrored(gui[0]) } else { l });
            if let Some(l) = self.overlay.clone()
                && let Some(t) = self.draw_list(host, draw, &l, mouse)
            {
                tooltip = Some(t);
            }
            let count = self.ensure_bookmarks(host).len();
            if self.bookmarks_shown {
                self.bookmark_overlay = layout::bookmark_overlay(gui, panel, &exclusions, count).map(|l| if left { l.mirrored(gui[0]) } else { l });
                // Where the panel would be with one bookmark: the drop target while there are none.
                self.bookmark_room = layout::bookmark_overlay(gui, panel, &exclusions, 1).map(|l| if left { l.area.mirrored(gui[0]) } else { l.area });
            } else {
                self.bookmark_overlay = None;
                self.bookmark_room = None;
            }
            // JEI's bookmark button: shows or hides the bookmarks.
            if let Some(bb) = layout::bookmark_button(gui, panel).map(|r| if left { r.mirrored(gui[0]) } else { r })
                && !exclusions.iter().any(|e| e.intersects(&bb))
            {
                let hovered = bb.contains(mouse);
                nine(draw, if hovered { BUTTON_HOVER } else { BUTTON }, bb);
                let icon = if self.bookmarks_shown { "icons/bookmark_button_enabled" } else { "icons/bookmark_button_disabled" };
                sprite(draw, icon, 16.0, 16.0, [bb.x + 1.0, bb.y + 1.0]);
                self.hits.push((bb, Hit::BookmarkButton));
                if hovered {
                    let k = if self.bookmarks_shown { "jei.tooltip.bookmarks.disable" } else { "jei.tooltip.bookmarks.enable" };
                    let mut lines = vec![Text::literal(tr(host, k, &[]))];
                    match keys::name(host, "bookmark") {
                        Some(n) => lines.push(styled(tr(host, "jei.tooltip.bookmarks.usage.key", &[n]), "gold", false)),
                        None => lines.push(styled(tr(host, "jei.tooltip.bookmarks.usage.nokey", &[]), "gold", false)),
                    }
                    tooltip = Some(lines);
                }
                self.bookmark_button_rect = Some(bb);
            }
            if let Some(l) = self.bookmark_overlay.clone()
                && let Some(t) = self.draw_bookmarks(host, draw, &l, mouse)
            {
                tooltip = Some(t);
            }
        } else {
            self.overlay = None;
            self.bookmark_overlay = None;
            self.bookmark_room = None;
            self.foreign.clear();
        }

        // 0.4.1: JEI's search completion over or under the search box.
        self.comp_shown = false;
        if visible
            && self.search_focused
            && config::search_completion(host)
            && let Some(field) = self.overlay.as_ref().map(|l| l.search)
            && let Some(t) = self.draw_completion(host, draw, gui, field, mouse)
        {
            tooltip = t;
        }

        // A dragged ingredient: the drop targets lit, the item under the pointer, no tooltip.
        if let Some(p) = self.press.clone().filter(|p| p.dragging) {
            tooltip = None;
            if let Some(r) = self.bookmark_overlay.as_ref().map(|l| l.area).or(self.bookmark_room) {
                let over = r.contains(mouse);
                draw.fill(r.to_array(), if over { 0x4040_FF40 } else { 0x2040_FF40 });
            }
            if self.cheat_active() && self.view.is_none() && self.bookmark_cell_at(mouse).is_none()
                && let Some((info, _)) = self.slot_under(host, mouse)
                && let Some(b) = host.local_player().and_then(|pl| pl.container_menu(host)).and_then(|m| m.slot_boxes(host)).and_then(|b| b.get(info.menu_slot).copied().flatten())
            {
                draw.fill(b, 0x8040_FF40);
            }
            draw_disp(draw, &Disp { count: 1, ..p.disp.clone() }, [mouse[0] - 8.0, mouse[1] - 8.0]);
        }

        // Publish what we cover for other mods (and for our own next frame's filtering).
        let mut areas = Vec::new();
        if let Some(l) = &self.overlay {
            areas.push(l.area.to_array());
        }
        if let Some(l) = &self.bookmark_overlay {
            areas.push(l.area.to_array());
        }
        if let Some(b) = self.bookmark_button_rect {
            areas.push(b.to_array());
        }
        if let Some(q) = self.quick_rect.filter(|_| self.quick_menu) {
            areas.push(q.to_array());
        }
        if let Some(g) = &self.frame {
            for r in recipe_gui::covered(g, g.tab_pages > 1) {
                areas.push(r.to_array());
            }
        }
        if let Ok(mut p) = PUBLISHED.try_lock() {
            p.clone_from(&areas);
        }
        self.published = areas;

        // 0.4.1: JEI's recipe preview over a recipe bookmark, beside its tooltip.
        if let Some(ri) = self.preview.take()
            && self.press.as_ref().is_none_or(|p| !p.dragging)
        {
            let lines = tooltip.as_ref().map_or(0, Vec::len);
            self.draw_preview(host, draw, gui, ri, mouse, lines, millis);
        }

        if let Some(lines) = tooltip {
            let _ = draw.gui_tooltip(&lines, mouse);
        }
    }

    /// 0.4.1: JEI's `PreviewTooltipComponent`: the bookmarked recipe drawn (not interactive) on
    /// `recipe_preview_background`, above the tooltip where it fits, else below it, else to
    /// the pointer's left, kept on the screen.
    #[allow(clippy::too_many_arguments)]
    fn draw_preview(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, gui: [f32; 2], ri: usize, mouse: [f32; 2], lines: usize, millis: u64) {
        let Some(cat) = self.recipes.as_ref().and_then(|i| i.recs.get(ri)).map(|r| r.cat) else { return };
        let (cw, ch) = self.registry.get(cat).size();
        let pad = recipe_gui::BORDER;
        let (w, h) = (cw + 2.0 * pad, ch + 2.0 * pad);
        // Minecraft's tooltip: 12 right of and 12 above the pointer, 10 per line (+ 2 after the
        // first), with a 4 pixel border.
        let tip_top = mouse[1] - 12.0 - 4.0;
        let tip_h = if lines == 0 { 0.0 } else { 8.0 + 10.0 * lines as f32 + 2.0 };
        let mut x = mouse[0] + 12.0 - 4.0;
        let mut y = tip_top - 2.0 - h;
        if y < 2.0 {
            y = tip_top + tip_h + 2.0;
            if y + h > gui[1] - 2.0 {
                x = mouse[0] - 12.0 - w;
                y = mouse[1] - h / 2.0;
            }
        }
        x = x.clamp(2.0, (gui[0] - w - 2.0).max(2.0));
        y = y.clamp(2.0, (gui[1] - h - 2.0).max(2.0));
        nine(draw, RECIPE_PREVIEW_BACKGROUND, Rect::new(x, y, w, h));
        let _ = self.draw_recipe_body(host, draw, ri, [x + pad, y + pad], [-1e9, -1e9], millis, false);
    }

    /// 0.4.1: refreshes the suggestions for the search text (when it changed).
    fn update_completion(&mut self, host: &dyn ClientHost) {
        if self.comp_text.as_deref() == Some(self.search.as_str()) {
            return;
        }
        self.ensure_items(host);
        let modes = config::search_modes(host);
        let on = |m: search::SearchMode| m != search::SearchMode::Disabled;
        let prefixes: Vec<completion::Prefix> = completion::PREFIXES
            .iter()
            .map(|&(ch, desc)| {
                let enabled = match ch {
                    '@' => on(modes.mod_name),
                    '#' => on(modes.tag),
                    '$' => on(modes.tooltip),
                    '%' => on(modes.tab),
                    '^' => on(modes.color),
                    _ => on(modes.id),
                };
                completion::Prefix { ch, desc, enabled }
            })
            .collect();
        if self.comp_names.is_none() && self.items.as_ref().is_some_and(|i| !i.is_empty()) {
            let mut names: Vec<String> = self.items.iter().flatten().map(|e| e.name.to_lowercase()).collect();
            names.sort();
            names.dedup();
            self.comp_names = Some(names);
        }
        let token = completion::current_token(&self.search).trim_start_matches('-').chars().next();
        // Values a prefix can take, gathered only for the prefix being typed.
        let mut values: Vec<String> = Vec::new();
        let mut retry = self.items.as_ref().is_none_or(Vec::is_empty);
        match token {
            Some('@') => {
                for e in self.items.iter().flatten() {
                    for v in [e.mod_id.to_lowercase(), e.mod_name.to_lowercase()] {
                        if !values.contains(&v) {
                            values.push(v);
                        }
                    }
                }
            }
            Some('#') => {
                self.ensure_recipes(host);
                // 0.4.3: the recipes' tag names (prefetched in the background); asked again
                // once they are all in.
                let deadline = host.millis().saturating_add(DRAW_BUDGET_MS);
                if !self.run_work(host, &Work::TagNames, deadline) {
                    self.queue(Work::TagNames);
                    retry = true;
                }
                values = self.recipes.as_ref().map(|r| r.tag_names.clone()).unwrap_or_default();
            }
            Some('&') => values = self.items.iter().flatten().map(|e| e.id.clone()).collect(),
            Some('%') => {
                // 0.4.2: the tabs are read over frames; each tab's name is asked once.
                if !self.tabs_filled {
                    self.want_tabs = true;
                    retry = true;
                }
                let mut tabs: Vec<&'static str> = self.items.iter().flatten().map(|e| e.tab).filter(|t| !t.is_empty()).collect();
                tabs.sort_unstable();
                tabs.dedup();
                for t in tabs {
                    values.push(host.translate(t).unwrap_or_else(|| t.to_string()).to_lowercase());
                }
            }
            _ => {}
        }
        values.sort();
        values.dedup();
        let names = self.comp_names.clone().unwrap_or_default();
        let values_of = move |_c: char| values.clone();
        self.completion = completion::candidates(&self.search, &prefixes, &values_of, &names);
        self.comp_text = if retry { None } else { Some(self.search.clone()) };
        self.comp_sel = 0;
        self.comp_scroll = 0;
    }

    /// 0.4.1: draws the completion list (`SearchCompletionOverlay.draw`): the rows that fit
    /// on the bigger side of the box, the chosen one lit; answers a row's tooltip, if any.
    fn draw_completion(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, gui: [f32; 2], field: Rect, mouse: [f32; 2]) -> Option<Option<Vec<Text>>> {
        if self.comp_dismissed.as_deref() == Some(self.search.as_str()) {
            return None;
        }
        self.comp_dismissed = None;
        self.update_completion(host);
        if self.completion.is_empty() {
            return None;
        }
        let row_h = 14.0;
        let has_desc = self.completion.iter().any(|c| c.kind != completion::Kind::Dynamic);
        let cap = (if has_desc { 320.0 } else { 200.0f32 }).min((gui[0] - 8.0).max(0.0));
        let mut width = field.w;
        let descs: Vec<String> = self.completion.iter().map(|c| c.desc.map(|k| tr(host, k, &[])).unwrap_or_default()).collect();
        for (c, d) in self.completion.iter().zip(&descs) {
            let dw = if c.kind == completion::Kind::Dynamic { 0.0 } else { draw.text_width(d) };
            width = width.max(9.0 + draw.text_width(&c.display).max(20.0) + dw);
        }
        let width = width.min(cap).max(field.w.min(cap));
        let above = field.y - 4.0;
        let below = gui[1] - field.bottom() - 4.0;
        let space = above.max(below);
        let max_rows = config::search_completion_rows(host).min(((space - 2.0) / row_h).floor().max(1.0) as usize);
        let rows = max_rows.min(self.completion.len());
        // Keep the chosen row in view.
        if self.comp_sel < self.comp_scroll {
            self.comp_scroll = self.comp_sel;
        } else if self.comp_sel >= self.comp_scroll + rows {
            self.comp_scroll = self.comp_sel + 1 - rows;
        }
        let h = rows as f32 * row_h + 2.0;
        let x = field.x.min(gui[0] - 4.0 - width).max(4.0);
        let y = if above >= below { field.y - h } else { field.bottom() };
        let area = Rect::new(x, y, width, h);
        nine(draw, COMPLETION_BACKGROUND, area);
        let mut tip = None;
        for r in 0..rows {
            let i = self.comp_scroll + r;
            let Some(c) = self.completion.get(i) else { break };
            let row = Rect::new(x + 1.0, y + 1.0 + r as f32 * row_h, width - 2.0, row_h);
            if i == self.comp_sel {
                draw.fill(row.to_array(), 0x40FF_FFFF);
            } else if row.contains(mouse) {
                draw.fill(row.to_array(), 0x20FF_FFFF);
            }
            let name_w = draw.text_width(&c.display);
            let _ = draw.push_clip(row.to_array());
            draw.text(&c.display, [row.x + 3.0, row.y + 3.0], TEXT_WHITE, false);
            if c.kind != completion::Kind::Dynamic {
                draw.text(&descs[i], [row.x + 3.0 + name_w.max(20.0) + 5.0, row.y + 3.0], 0xFFAA_AAAA, false);
            } else if row.contains(mouse) && c.desc.is_some() {
                tip = Some(vec![Text::literal(descs[i].clone())]);
            }
            let _ = draw.pop_clip();
            self.hits.push((row, Hit::Completion(i)));
        }
        self.comp_shown = true;
        Some(tip)
    }

    /// 0.4.1: puts suggestion `i` in the search box.
    fn accept_completion(&mut self, i: usize) {
        if let Some(c) = self.completion.get(i).cloned() {
            self.search = completion::accept(&self.search, &c);
            self.history_pos = None;
        }
    }

    fn draw_list(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, l: &OverlayLayout, mouse: [f32; 2]) -> Option<Vec<Text>> {
        let per_page = l.cells.len();
        let shown: Vec<usize> = self.filtered(host).to_vec();
        let pages = layout::page_count(shown.len(), per_page);
        self.page = self.page.min(pages - 1);
        let range = layout::page_range(self.page, per_page, shown.len());
        let mut tooltip = None;

        // Cheat mode tints the list red, as JEI does (amber while the server is asked).
        let tint = match self.cheat {
            Cheat::Off => None,
            Cheat::Pending => Some(CHEAT_PENDING),
            Cheat::Server | Cheat::Commands => Some(CHEAT_RED),
        };
        if let Some(c) = tint {
            let top = l.nav.bottom() + 1.0;
            draw.fill([l.area.x, top, l.area.w, l.search.y - 1.0 - top], c);
        }

        // 0.4.0: JEI's "Background Style" (none by default) behind the grid.
        let style = config::background(host);
        if style != 0 && !l.cells.is_empty() {
            let (mut x0, mut y0, mut x1, mut y1) = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
            for c in &l.cells {
                x0 = x0.min(c[0]);
                y0 = y0.min(c[1]);
                x1 = x1.max(c[0] + layout::CELL);
                y1 = y1.max(c[1] + layout::CELL);
            }
            let back = Rect::new(x0 - 4.0, y0 - 4.0, x1 - x0 + 8.0, y1 - y0 + 8.0);
            if style == 2 {
                // Border only.
                let c = 0xFF55_5555;
                draw.fill([back.x, back.y, back.w, 1.0], c);
                draw.fill([back.x, back.bottom() - 1.0, back.w, 1.0], c);
                draw.fill([back.x, back.y, 1.0, back.h], c);
                draw.fill([back.right() - 1.0, back.y, 1.0, back.h], c);
            } else {
                nine(draw, INGREDIENT_LIST_BACKGROUND, back);
                if style == 3 {
                    for c in &l.cells {
                        nine(draw, INGREDIENT_LIST_SLOT, Rect::new(c[0], c[1], layout::CELL, layout::CELL));
                    }
                }
            }
        }

        // Page bar (JEI's "Navigation Visibility": always, auto hide with one page, hidden).
        let nav = config::navigation(host);
        if nav == 0 || (nav == 1 && pages > 1) {
            arrow_button(draw, l.prev_button, false, l.prev_button.contains(mouse));
            arrow_button(draw, l.next_button, true, l.next_button.contains(mouse));
            self.hits.push((l.prev_button, Hit::ListPrev));
            self.hits.push((l.next_button, Hit::ListNext));
            centered_text(draw, &format!("{}/{}", self.page + 1, pages), l.nav, TEXT_WHITE, true);
        }

        // JEI's "Hide Ingredients When Not Searching".
        let hide_all = self.search.trim().is_empty() && host.setting_bool("hide_not_searching").unwrap_or(false);
        if hide_all {
            let top = l.nav.bottom() + 2.0;
            let msg = tr(host, "jei.tooltip.ingredient.list.hidden.when.not.searching", &[]);
            let mut y = top + 8.0;
            for line in wrap_text(draw, &msg, l.area.w - 4.0) {
                centered_text(draw, &line, Rect::new(l.area.x, y, l.area.w, 10.0), TEXT_GREY, true);
                y += 10.0;
            }
        }

        // Items (in edit mode the hidden ones too, dimmed).
        let shown: Vec<usize> = if hide_all { Vec::new() } else { shown };
        let range = if hide_all { 0..0 } else { range };
        let hidden_ids: Vec<String> = if self.edit_mode { self.hidden.as_ref().map(|h| h.ids().to_vec()).unwrap_or_default() } else { Vec::new() };
        let items = self.items.as_deref().unwrap_or(&[]);
        for (cell, &i) in l.cells.iter().zip(&shown[range]) {
            let e = &items[i];
            let r = Rect::new(cell[0], cell[1], layout::CELL, layout::CELL);
            let d = Disp { key: e.key, stack: e.stack.clone(), count: 1, sub: e.sub.clone() };
            draw_disp(draw, &d, [cell[0] + 1.0, cell[1] + 1.0]);
            let is_hidden = hidden_ids.contains(&e.uid);
            if is_hidden {
                draw.fill([cell[0] + 1.0, cell[1] + 1.0, 16.0, 16.0], HIDDEN_DIM);
            }
            if r.contains(mouse) {
                draw.fill([cell[0] + 1.0, cell[1] + 1.0, 16.0, 16.0], HOVER_FILL);
                let mut extra = self.stack_hints(host);
                if self.edit_mode {
                    // JEI's hide-ingredients mode lines.
                    extra.push(styled(tr(host, "gui.jei.editMode.description", &[]), "dark_green", false));
                    let k = if is_hidden { "jei_horizon.edit.hidden" } else { "gui.jei.editMode.description.hide" };
                    extra.push(styled(tr(host, k, &[keys::mouse_name(host, false, keys::CTRL)]), "gray", false));
                }
                tooltip = Some(item_tooltip_lines(host, &d, &extra));
            }
            self.hits.push((r, Hit::Stack(d)));
        }

        // Search box.
        nine(draw, SEARCH_BACKGROUND, l.search);
        if self.search_focused {
            let s = l.search;
            draw.fill([s.x, s.y, s.w, 1.0], 0xFFFF_FFFF);
            draw.fill([s.x, s.bottom() - 1.0, s.w, 1.0], 0xFFFF_FFFF);
            draw.fill([s.x, s.y, 1.0, s.h], 0xFFFF_FFFF);
            draw.fill([s.right() - 1.0, s.y, 1.0, s.h], 0xFFFF_FFFF);
        }
        let empty = shown.is_empty() && !hide_all;
        // 0.4.0: as JEI, the empty box shows no hint.
        let (text, color) = if self.search.is_empty() && !self.search_focused {
            (String::new(), TEXT_GREY)
        } else {
            let caret = if self.search_focused && (host.millis() / 500) % 2 == 0 { "_" } else { "" };
            (format!("{}{caret}", self.search), if empty { SEARCH_ERROR } else { TEXT_WHITE })
        };
        let inner = Rect::new(l.search.x + 4.0, l.search.y, l.search.w - 8.0, l.search.h);
        // Long text shows its end, as a text field scrolled to the caret.
        let mut shown_text = text.clone();
        while draw.text_width(&shown_text) > inner.w && !shown_text.is_empty() {
            shown_text.remove(0);
        }
        let _ = draw.push_clip(inner.to_array());
        draw.text(&shown_text, [inner.x, inner.y + 5.0], color, true);
        let _ = draw.pop_clip();
        self.hits.push((l.search, Hit::Search));

        // JEI's config button (red while cheating): the quick menu, Ctrl+click for cheat mode.
        if let Some(t) = self.draw_config_button(host, draw, l.cheat_button, mouse) {
            tooltip = Some(t);
        }
        tooltip
    }

    /// JEI's config button and, when open, its quick menu above it.
    fn draw_config_button(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, b: Rect, mouse: [f32; 2]) -> Option<Vec<Text>> {
        let mut tooltip = None;
        let hovered = b.contains(mouse);
        nine(draw, if hovered { BUTTON_HOVER } else { BUTTON }, b);
        let icon = if self.cheat == Cheat::Off { "icons/config_button" } else { "icons/config_button_cheat" };
        sprite(draw, icon, 16.0, 16.0, [b.x + 1.0, b.y + 1.0]);
        self.hits.push((b, Hit::CheatButton));
        if hovered && !self.quick_menu {
            let mut lines = vec![Text::literal(tr(host, "jei.tooltip.config", &[]))];
            if !self.visible(host) {
                lines.push(styled(tr(host, "jei.tooltip.ingredient.list.disabled", &[]), "gold", false));
                if let Some(n) = keys::name(host, "toggleOverlay") {
                    lines.push(styled(tr(host, "jei.tooltip.ingredient.list.disabled.how.to.fix", &[n]), "gold", false));
                }
            } else {
                lines.push(styled(tr(host, "jei.tooltip.config.open.quick", &[]), "gray", false));
            }
            match self.cheat {
                Cheat::Off => {}
                Cheat::Pending => lines.push(styled(tr(host, "jei_horizon.cheat.button.pending", &[]), "gold", false)),
                Cheat::Server => lines.push(styled(tr(host, "jei_horizon.cheat.button.on", &[]), "red", false)),
                Cheat::Commands => lines.push(styled(tr(host, "jei_horizon.cheat.button.commands", &[]), "red", false)),
            }
            if self.cheat != Cheat::Off {
                let how = match keys::name(host, "toggleCheatMode") {
                    Some(n) => tr(host, "jei.tooltip.cheat.mode.how.to.disable.hotkey", &[n]),
                    None => tr(host, "jei.tooltip.cheat.mode.how.to.disable.hover.config.button.hotkey", &[keys::mouse_name(host, false, keys::CTRL)]),
                };
                lines.push(styled(how, "red", false));
            }
            if host.setting_bool("hide_not_searching").unwrap_or(false) {
                lines.push(styled(tr(host, "jei.tooltip.ingredient.list.show.always.hotkey", &[keys::mouse_name(host, true, keys::CTRL)]), "gray", false));
            }
            tooltip = Some(lines);
        }
        if self.quick_menu {
            let rows = self.quick_rows(host);
            let title = tr(host, "jei.config.client.quickMenu", &[]);
            let mut w = draw.text_width(&title);
            let texts: Vec<String> = rows
                .iter()
                .map(|(k, on)| {
                    let state = host.translate(if *on { "options.on" } else { "options.off" }).unwrap_or_else(|| if *on { "ON".into() } else { "OFF".into() });
                    format!("{}: {state}", tr(host, k, &[]))
                })
                .collect();
            for t in &texts {
                w = w.max(draw.text_width(t));
            }
            let w = w + 16.0;
            let row_h = 14.0;
            let h = 14.0 + row_h * texts.len() as f32 + 6.0;
            let gui = draw.size();
            let x = (b.right() - w).max(2.0).min(gui[0] - w - 2.0);
            let y = (b.y - h - 2.0).max(2.0);
            let menu = Rect::new(x, y, w, h);
            nine(draw, GUI_BACKGROUND, menu);
            centered_text(draw, &title, Rect::new(x, y + 4.0, w, 9.0), TEXT_TITLE, false);
            // Register the background before the rows: hit_at() searches in reverse order,
            // so each row must be above the catch-all menu rectangle.
            self.hits.push((menu, Hit::QuickMenu(usize::MAX)));
            for (i, t) in texts.iter().enumerate() {
                let r = Rect::new(x + 4.0, y + 15.0 + i as f32 * row_h, w - 8.0, row_h - 1.0);
                let over = r.contains(mouse);
                nine(draw, if over { BUTTON_HOVER } else { BUTTON }, r);
                centered_text(draw, t, Rect::new(r.x, r.y + 1.0, r.w, r.h), TEXT_WHITE, true);
                self.hits.push((r, Hit::QuickMenu(i)));
            }
            self.quick_rect = Some(menu);
        } else {
            self.quick_rect = None;
        }
        tooltip
    }

    /// The quick menu's rows (JEI's `JeiConfigGuiPlugin` quick menu): label key and state.
    fn quick_rows(&self, host: &dyn ClientHost) -> Vec<(&'static str, bool)> {
        vec![
            ("jei.config.client.ingredientList.overlaysEnabled", self.visible(host)),
            ("jei.config.client.bookmarkList.bookmarkOverlayEnabled", self.bookmarks_shown),
            ("jei.config.client.cheating.cheatModeEnabled", self.cheat != Cheat::Off),
            ("jei.config.client.advanced.editModeEnabled", self.edit_mode),
        ]
    }

    /// A click on quick-menu row `i`.
    fn quick_toggle(&mut self, host: &dyn ClientHost, i: usize) {
        match i {
            0 => {
                let now = !self.visible(host);
                self.set_visible(host, now);
            }
            1 => self.bookmarks_shown = !self.bookmarks_shown,
            2 => self.toggle_cheat(),
            3 => {
                self.edit_mode = !self.edit_mode;
                self.filter = None;
            }
            _ => {}
        }
    }

    /// Extra tooltip lines under an item we draw: what a click does now.
    fn stack_hints(&self, _host: &dyn ClientHost) -> Vec<Text> {
        if self.cheat_active() {
            // JEI adds nothing to an ingredient's tooltip in cheat mode.
            Vec::new()
        } else {
            Vec::new()
        }
    }

    fn draw_bookmarks(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, l: &BookmarkLayout, mouse: [f32; 2]) -> Option<Vec<Text>> {
        let per_page = l.cells.len();
        let ids: Vec<String> = {
            let want = self.bookmark_page;
            let b = self.ensure_bookmarks(host);
            let (ids, page) = b.page(want, per_page);
            let ids = ids.to_vec();
            self.bookmark_page = page;
            ids
        };
        let total = self.bookmarks.as_ref().map_or(0, Bookmarks::len);
        let pages = layout::page_count(total, per_page);
        let mut tooltip = None;

        arrow_button(draw, l.prev_button, false, l.prev_button.contains(mouse));
        arrow_button(draw, l.next_button, true, l.next_button.contains(mouse));
        self.hits.push((l.prev_button, Hit::BookmarkPrev));
        self.hits.push((l.next_button, Hit::BookmarkNext));
        let counter = Rect::new(l.prev_button.right(), l.nav.y, l.next_button.x - l.prev_button.right(), l.nav.h);
        centered_text(draw, &format!("{}/{}", self.bookmark_page + 1, pages), counter, TEXT_WHITE, true);

        let hints = self.stack_hints(host);
        let first = self.bookmark_page * per_page;
        for (n, (cell, id)) in l.cells.iter().zip(&ids).enumerate() {
            let r = Rect::new(cell[0], cell[1], layout::CELL, layout::CELL);
            let mark = Mark::of(id);
            // A recipe bookmark draws its output (or input) item.
            let uid = match &mark {
                Some(Mark::Recipe(m)) => m.output.clone(),
                _ => id.clone(),
            };
            // 0.3.1: no slot frames, as JEI: the items sit straight on the screen.
            // An item no longer in the game (its mod removed) keeps its bookmark but shows nothing.
            let subject = self.uid_cache.entry(uid.clone()).or_insert_with(|| subject_from_uid(host, &uid)).clone();
            let Some(subject) = subject else { continue };
            let d = subject.disp();
            draw_disp(draw, &d, [cell[0] + 1.0, cell[1] + 1.0]);
            let recipe = match mark {
                Some(Mark::Recipe(m)) => Some(m),
                _ => None,
            };
            if let Some(m) = &recipe {
                // JEI's recipe marker: the category's icon, small, in the corner.
                let cat = (0..self.registry.len()).find(|&c| self.registry.get(c).uid() == m.category);
                let icon = cat.and_then(|c| Identifier::parse(self.registry.get(c).icon()).ok()).and_then(|i| host.item_key(&i));
                if let Some(icon) = icon {
                    draw.item(icon, [cell[0] + 9.0, cell[1] + 9.0], 8.0);
                } else {
                    draw.sprite(&sprite_name("icons/bookmark_button_enabled"), [0.0, 0.0, 16.0, 16.0], [cell[0] + 10.0, cell[1] + 10.0, 7.0, 7.0], None);
                }
            }
            if r.contains(mouse) {
                draw.fill([cell[0] + 1.0, cell[1] + 1.0, 16.0, 16.0], HOVER_FILL);
                let mut extra = hints.clone();
                if let Some(m) = &recipe {
                    extra.extend(self.recipe_bookmark_lines(host, m));
                    // 0.4.1: JEI's recipe preview (`bookmarkPreviewMode`, Shift by default).
                    let mode = config::bookmark_preview(host);
                    if mode == 2 || (mode == 1 && host.modifiers().shift()) {
                        self.preview = self.recipe_of_mark(host, m);
                    } else if mode == 1 {
                        extra.push(styled(tr(host, "jei_horizon.bookmarks.preview_hint", &[host.translate("jei.key.shift").unwrap_or_else(|| "SHIFT".to_string())]), "dark_gray", false));
                    }
                }
                tooltip = Some(item_tooltip_lines(host, &d, &extra));
            }
            self.hits.push((r, Hit::Bookmark(d, first + n, id.clone())));
        }
        tooltip
    }

    /// The tooltip lines of a recipe bookmark: its category, its ingredients, how to open it.
    fn recipe_bookmark_lines(&mut self, host: &dyn ClientHost, m: &RecipeMark) -> Vec<Text> {
        let mut out = Vec::new();
        let Some(ri) = self.recipe_of_mark(host, m) else {
            out.push(styled(tr(host, "jei_horizon.bookmarks.recipe_missing", &[]), "red", false));
            return out;
        };
        let Some(rec) = self.recipes.as_ref().and_then(|i| i.recs.get(ri)) else { return out };
        out.push(styled(tr(host, "jei_horizon.bookmarks.recipe_of", &[tr(host, self.registry.get(rec.cat).title_key(), &[])]), "gold", false));
        let millis = host.millis();
        let names = rec.inputs.iter().filter(|a| !a.is_empty()).map(|alts| {
            let d = &alts[recipes::cycle_index(alts.len(), millis)];
            // " 500 mB Lava" beside " 1x Iron Ingot".
            let unit = if create::fluid_of(d.sub.as_deref()).is_some() { " mB" } else { "x" };
            (format!("{unit} {}", create::disp_name(host, d)), d.count.max(1))
        });
        let tally = bookmarks::tally(names);
        if !tally.is_empty() {
            out.push(styled(tr(host, "jei_horizon.bookmarks.ingredients", &[]), "gray", false));
            for (n, c) in tally {
                out.push(styled(format!(" {c}{n}"), "gray", false));
            }
        }
        // JEI's bookmark transfer hints.
        out.push(styled(tr(host, "jei.tooltip.bookmarks.tooltips.transfer.usage", &[keys::mouse_name(host, false, keys::SHIFT)]), "dark_gray", false));
        out.push(styled(tr(host, "jei.tooltip.bookmarks.tooltips.transfer.max.usage", &[keys::mouse_name(host, false, keys::CTRL)]), "dark_gray", false));
        out
    }

    /// 0.4.1: the recipe index list the current tab shows, in JEI's order (`LazyRecipeLayoutList`):
    /// with "craftable first" on and a screen that takes the category, recipes the player can
    /// make now come first, then the rest by how much of them the player has; else, with
    /// "bookmarked first" on, bookmarked recipes first. Cached (by lookup, screen and settings)
    /// and re-sorted every two seconds, as the inventory changes.
    fn sorted_recipes(&mut self, host: &dyn ClientHost, cat: usize, recs: &[usize]) -> Vec<usize> {
        let by_craft = config::sort_craftable(host);
        let by_marks = config::sort_bookmarks(host);
        let uid = self.registry.get(cat).uid();
        let target = self.target.filter(|&t| self.transfer_accepts(t, uid, &[0]));
        let craft = by_craft && target.is_some_and(|t| !matches!(t, Target::Custom(_)));
        let marks = by_marks && !craft;
        if !craft && !marks {
            return recs.to_vec();
        }
        let marks_len = self.bookmarks.as_ref().map_or(0, Bookmarks::len);
        let key = format!("{cat}|{:?}|{craft}|{marks}|{marks_len}|{}|{}", target, recs.len(), recs.first().copied().unwrap_or(0));
        let now = host.millis();
        if let Some((k, list, at)) = &self.sort_cache
            && *k == key
            && now.saturating_sub(*at) < 2_000
        {
            return list.clone();
        }
        let list = if craft {
            let avail = target.map(|t| available_items(host, t)).unwrap_or_default();
            let idx = self.recipes.as_ref();
            let mut ready = Vec::new();
            let mut lacking: Vec<(i64, usize)> = Vec::new();
            for &ri in recs {
                let Some(rec) = idx.and_then(|i| i.recs.get(ri)) else { continue };
                let cells: Vec<usize> = (0..rec.inputs.len()).filter(|&i| !rec.inputs[i].is_empty()).collect();
                let fits = target.is_some_and(|t| self.transfer_accepts(t, uid, &cells));
                if !fits {
                    // JEI: an error other than missing items gives no hint (sorted as 0).
                    lacking.push((0, ri));
                    continue;
                }
                let keys: Vec<Vec<ItemKey>> = rec.inputs.iter().map(|a| a.iter().map(|d| d.key).collect()).collect();
                let missing = transfer::missing(&keys, &avail).len();
                if missing == 0 {
                    ready.push(ri);
                } else {
                    let inputs = cells.len().max(1) as i64;
                    lacking.push((-(100 * (inputs - missing as i64) / inputs), ri));
                }
            }
            lacking.sort_by_key(|e| e.0);
            ready.extend(lacking.into_iter().map(|e| e.1));
            ready
        } else {
            let mut list = recs.to_vec();
            list.sort_by_key(|&ri| !self.recipe_bookmarked(host, ri));
            list
        };
        self.sort_cache = Some((key, list.clone(), now));
        list
    }

    /// Draws recipe `ri`'s slots and decorations with its category's origin at `o`. With
    /// `interactive`, records its slots as hits and answers the hovered slot's tooltip.
    #[allow(clippy::too_many_arguments)]
    fn draw_recipe_body(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, ri: usize, o: [f32; 2], mouse: [f32; 2], millis: u64, interactive: bool) -> Option<Vec<Text>> {
        let idx = self.recipes.as_ref()?;
        let rec = idx.recs.get(ri)?;
        let cat = self.registry.get(rec.cat);
        if cat.uid() == recipes::TAG_ITEMS {
            return self.draw_tag_page(host, draw, ri, o, mouse, millis, interactive);
        }
        if let Some(view) = &rec.view {
            let hints = self.stack_hints(host);
            let (tooltip, slots) = create::draw_view(host, draw, &mut self.models, rec, view, cat.size(), o, interactive.then_some(mouse), millis, &hints);
            if interactive {
                self.hits.extend(slots.into_iter().map(|(r, d, output)| (r, if output { Hit::RecipeOutput(d, ri) } else { Hit::Stack(d) })));
            }
            return tooltip;
        }
        let lay = cat.layout(&rec.shape);
        let mut tooltip = None;
        for deco in &lay.decos {
            if let Some(t) = draw_deco(host, draw, deco, o, millis, if interactive { mouse } else { [-1e9, -1e9] }) {
                tooltip = Some(t);
            }
        }
        let n_inputs = lay.inputs.len().min(rec.inputs.len());
        let slots: Vec<(recipes::SlotPos, Vec<Disp>)> = lay.inputs.iter().copied().zip(rec.inputs.iter().cloned()).chain(lay.outputs.iter().copied().zip(rec.outputs.iter().cloned())).collect();
        let shapeless = rec.shape.shapeless;
        let rid = rec.id.clone();
        let tag_of: Vec<Option<String>> = rec.tags.clone();
        let mut hits = Vec::new();
        for (slot_n, (pos, alts)) in slots.iter().enumerate() {
            let is_output = slot_n >= n_inputs;
            let inset = if pos.big { 5.0 } else { 1.0 };
            let at = [o[0] + pos.x, o[1] + pos.y];
            if pos.big {
                sprite(draw, "output_slot", 26.0, 26.0, at);
            } else {
                nine(draw, SLOT, Rect::new(at[0], at[1], 18.0, 18.0));
            }
            if alts.is_empty() {
                continue;
            }
            let d = &alts[recipes::cycle_index(alts.len(), millis)];
            let icon = [at[0] + inset, at[1] + inset];
            draw_disp(draw, d, icon);
            if !interactive {
                continue;
            }
            let r = Rect::new(icon[0] - 1.0, icon[1] - 1.0, 18.0, 18.0);
            if r.contains(mouse) {
                draw.fill([icon[0], icon[1], 16.0, 16.0], HOVER_FILL);
                let mut extra = Vec::new();
                // JEI's tag line: "<tag> Tag:" over an ingredient that accepts a whole tag.
                if !is_output && let Some(Some(tag)) = tag_of.get(slot_n) {
                    extra.push(styled(tr(host, "jei.tooltip.recipe.tag", &[format!("#{tag}")]), "gray", false));
                }
                if pos.big && shapeless {
                    extra.push(styled(tr(host, "jei_horizon.shapeless", &[]), "gray", false));
                }
                if is_output && pos.big && !rid.is_empty() {
                    extra.push(styled(tr(host, "jei.tooltip.recipe.id", &[rid.clone()]), "dark_gray", false));
                }
                extra.extend(self.stack_hints(host));
                tooltip = Some(item_tooltip_lines(host, d, &extra));
            }
            hits.push((r, if is_output { Hit::RecipeOutput(d.clone(), ri) } else { Hit::Stack(d.clone()) }));
        }
        self.hits.extend(hits);
        tooltip
    }

    /// 0.4.1: one of JEI's "Item Tags" pages: the tag's name and id centred on top (JEI's
    /// `tagInformationText` and `tagInformationIdentifierText` colours), its items in a 7x5
    /// grid of slots, and a scroll bar when there are more (the wheel scrolls it).
    #[allow(clippy::too_many_arguments)]
    fn draw_tag_page(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, ri: usize, o: [f32; 2], mouse: [f32; 2], _millis: u64, interactive: bool) -> Option<Vec<Text>> {
        let rec = self.recipes.as_ref()?.recs.get(ri)?;
        let tag = rec.shape.text.clone().unwrap_or_default();
        let items: Vec<Disp> = rec.inputs.iter().filter_map(|a| a.first().cloned()).collect();
        let (ns, path) = tag.split_once(':').unwrap_or(("minecraft", tag.as_str()));
        let name = host.translate(&format!("tag.item.{ns}.{}", path.replace('/', "."))).unwrap_or_else(|| format!("#{tag}"));
        let (w, _) = (142.0, 110.0);
        for (i, (line, color)) in [(name, 0xFF50_5050u32), (tag.clone(), 0xFFAA_AAAA)].into_iter().enumerate() {
            let lw = draw.text_width(&line);
            draw.text(&line, [o[0] + ((w - lw) / 2.0).floor(), o[1] + 1.0 + i as f32 * 9.0], color, false);
        }
        let cols = recipes::TAG_COLUMNS;
        let rows = recipes::TAG_ROWS;
        let total_rows = items.len().div_ceil(cols);
        let max_scroll = total_rows.saturating_sub(rows);
        let scroll = self.tag_scroll.get(&ri).copied().unwrap_or(0).min(max_scroll);
        let grid_y = o[1] + 20.0;
        let mut tooltip = None;
        for r in 0..rows {
            for c in 0..cols {
                let at = [o[0] + c as f32 * 18.0, grid_y + r as f32 * 18.0];
                nine(draw, SLOT, Rect::new(at[0], at[1], 18.0, 18.0));
                let Some(d) = items.get((scroll + r) * cols + c) else { continue };
                draw_disp(draw, d, [at[0] + 1.0, at[1] + 1.0]);
                if !interactive {
                    continue;
                }
                let hr = Rect::new(at[0], at[1], 18.0, 18.0);
                if hr.contains(mouse) {
                    draw.fill([at[0] + 1.0, at[1] + 1.0, 16.0, 16.0], HOVER_FILL);
                    tooltip = Some(item_tooltip_lines(host, d, &self.stack_hints(host)));
                }
                self.hits.push((hr, Hit::Stack(d.clone())));
            }
        }
        if max_scroll > 0 {
            // JEI's scroll grid: its bar right of the slots, the marker sized to what shows.
            let bar = Rect::new(o[0] + cols as f32 * 18.0 + 2.0, grid_y, 14.0, rows as f32 * 18.0);
            nine(draw, SCROLLBAR_BACKGROUND, bar);
            let inner = bar.h - 2.0;
            let mh = (inner * rows as f32 / total_rows as f32).max(15.0).floor();
            let my = bar.y + 1.0 + ((inner - mh) * scroll as f32 / max_scroll as f32).floor();
            nine(draw, SCROLLBAR_MARKER, Rect::new(bar.x + 1.0, my, 12.0, mh));
        }
        tooltip
    }

    /// 0.4.1: JEI 26.3's recipe screen (`RecipesGui`): its sizes, background, tabs with their
    /// pages, title and page bars, the recipes in a grid (as many as fit, in up to the
    /// `maxRecipeGuiColumns` columns), each on its own background with the transfer and
    /// bookmark buttons beside it, the crafting stations' tab and the sorting buttons' tab.
    fn draw_view(&mut self, host: &dyn ClientHost, draw: &mut dyn DrawContext, gui: [f32; 2], mouse: [f32; 2], millis: u64) -> Option<Vec<Text>> {
        let look = self.view.as_ref()?.top().clone();
        self.recipes.as_ref()?;
        let mut tooltip: Option<Vec<Text>> = None;
        // JEI's "Pause Recipe Ingredient Cycling" (left Shift): alternatives stop cycling.
        let millis = if keys::is_down(host, "pauseRecipeCycling") {
            *self.cycle_pause.get_or_insert(millis)
        } else {
            self.cycle_pause = None;
            millis
        };

        // 0.4.2: a lookup with no recipes left (a tab past the end, an empty category, an index
        // rebuilt under it) closes instead of drawing an empty window, as JEI opens none.
        let group = look.groups.get(look.tab).cloned().filter(|(c, r)| *c < self.registry.len() && !r.is_empty());
        let Some((cat_i, all_recs)) = group else {
            self.close_view();
            return None;
        };
        draw.fill([0.0, 0.0, gui[0], gui[1]], DIM);
        let cat_uid = self.registry.get(cat_i).uid();
        let (cw, ch) = self.registry.get(cat_i).size();
        let stations: Vec<ItemKey> = self
            .registry
            .get(cat_i)
            .catalysts()
            .iter()
            .filter_map(|id| Identifier::parse(id).ok().and_then(|i| host.item_key(&i)))
            .collect();
        let (width, max_h, max_cols) = config::recipe_gui(host);
        let g = recipe_gui::compute(&recipe_gui::Inputs {
            gui,
            width,
            max_height: max_h,
            max_cols,
            cat: [cw, ch],
            buttons: 2,
            categories: look.groups.len(),
            stations: stations.len(),
        });

        // Background (`gui_background`).
        nine(draw, GUI_BACKGROUND, g.area);

        // Title bar: the bar between the category arrows, the title, the arrows.
        let nav_bg = 0x3000_0000;
        draw.fill([g.prev_category.right(), g.prev_category.y, g.next_category.x - g.prev_category.right(), BTN_H], nav_bg);
        draw.fill([g.prev_page.right(), g.prev_page.y, g.next_page.x - g.prev_page.right(), BTN_H], nav_bg);
        let title_full = tr(host, self.registry.get(cat_i).title_key(), &[]);
        let truncated = draw.text_width(&title_full) > g.title.w;
        let title = if truncated { truncate_to_width(draw, &title_full, g.title.w) } else { title_full.clone() };
        let tw = draw.text_width(&title);
        let title_rect = Rect::new(g.title.x + ((g.title.w - tw) / 2.0).floor(), g.title.y + ((g.title.h - 8.0) / 2.0).floor(), tw, 9.0);
        draw.text(&title, [title_rect.x, title_rect.y], TEXT_WHITE, true);
        self.hits.push((title_rect, Hit::Title(cat_i)));
        let all_categories = matches!(look.subject, Focus::All);
        if title_rect.contains(mouse) {
            let mut lines = Vec::new();
            if truncated {
                lines.push(Text::literal(title_full.clone()));
            }
            if !all_categories {
                lines.push(styled(tr(host, "jei.tooltip.show.all.recipes.hotkey", &[keys::mouse_name(host, false, 0)]), "gray", true));
            }
            if !lines.is_empty() {
                tooltip = Some(lines);
            }
        }
        arrow_button(draw, g.prev_category, false, g.prev_category.contains(mouse));
        arrow_button(draw, g.next_category, true, g.next_category.contains(mouse));
        self.hits.push((g.prev_category, Hit::PrevCategory));
        self.hits.push((g.next_category, Hit::NextCategory));

        // Page bar: "n/m" over the bar, white with a shadow.
        let per_page = g.grid.per_page().max(1);
        let pages = layout::page_count(all_recs.len(), per_page);
        let page = look.page.min(pages - 1);
        let page_bar = Rect::new(g.prev_page.x, g.prev_page.y, g.next_page.right() - g.prev_page.x, BTN_H);
        centered_text(draw, &format!("{}/{}", page + 1, pages), page_bar, TEXT_WHITE, true);
        arrow_button(draw, g.prev_page, false, g.prev_page.contains(mouse));
        arrow_button(draw, g.next_page, true, g.next_page.contains(mouse));
        self.hits.push((g.prev_page, Hit::PrevPage));
        self.hits.push((g.next_page, Hit::NextPage));

        // What the player has, for the "+" buttons.
        let avail = self.target.filter(|t| !matches!(t, Target::Custom(_))).map(|t| available_items(host, t)).unwrap_or_default();
        let recs = self.sorted_recipes(host, cat_i, &all_recs);
        let range = layout::page_range(page, per_page, recs.len());
        self.recipe_rects.clear();
        for (slot, &ri) in recs[range].iter().enumerate() {
            let at = g.grid.recipe_at(slot, g.layouts, g.size, g.total_w);
            let border = Rect::new(at[0], at[1], g.size[0], g.size[1]);
            let o = [at[0] + recipe_gui::BORDER, at[1] + recipe_gui::BORDER];
            nine(draw, SINGLE_RECIPE_BACKGROUND, border);
            self.recipe_rects.push((border, ri));
            if let Some(t) = self.draw_recipe_body(host, draw, ri, o, mouse, millis, true) {
                tooltip = Some(t);
            }
            let Some(rec) = self.recipes.as_ref().and_then(|i| i.recs.get(ri)) else { continue };
            let lay = self.registry.get(cat_i).layout(&rec.shape);

            // The side buttons: "+" (when this screen takes the category), then the bookmark.
            let cells: Vec<usize> = (0..rec.inputs.len()).filter(|&i| !rec.inputs[i].is_empty()).collect();
            let handled = self.target.is_some_and(|t| self.transfer_accepts(t, cat_uid, &[0]) && transfer::recipe_transferable(t, rec.transfer, rec.server_recipe));
            let too_large = handled && !self.target.is_some_and(|t| self.transfer_accepts(t, cat_uid, &cells));
            let keys_of: Vec<Vec<ItemKey>> = rec.inputs.iter().map(|a| a.iter().map(|d| d.key).collect()).collect();
            let lacking = if handled && !too_large && !matches!(self.target, Some(Target::Custom(_))) { transfer::missing(&keys_of, &avail) } else { Vec::new() };
            let refused = self.target.filter(|t| *t == Target::StockKeeper).and_then(|_| crate::stock_screen::refuses(&rec.id));
            let can_move = handled && !too_large && lacking.is_empty() && refused.is_none();
            let mut button = 0;
            let over_slot = self.hits.iter().rev().take(rec.inputs.len() + rec.outputs.len()).any(|(r, h)| r.contains(mouse) && matches!(h, Hit::Stack(_) | Hit::RecipeOutput(..)));
            // JEI shows what is missing while the pointer is on the recipe (not on a slot).
            if handled && !lacking.is_empty() && border.contains(mouse) && !over_slot {
                for &i in &lacking {
                    if let Some(pos) = lay.inputs.get(i) {
                        let inset = if pos.big { 5.0 } else { 1.0 };
                        draw.fill([o[0] + pos.x + inset, o[1] + pos.y + inset, 16.0, 16.0], MISSING_RED);
                    }
                }
            }
            if handled {
                let off = recipe_gui::side_button(button, cw, ch);
                button += 1;
                let btn = Rect::new(o[0] + off[0], o[1] + off[1], BTN_H, BTN_H);
                let hovered = btn.contains(mouse);
                icon_button(draw, btn, if !can_move { ButtonLook::Disabled } else if hovered { ButtonLook::Hover } else { ButtonLook::Normal }, "icons/recipe_transfer", [7.0, 7.0]);
                if hovered {
                    let mut lines = Vec::new();
                    if too_large {
                        lines.push(styled(tr(host, "jei.tooltip.error.recipe.transfer.too.large.player.inventory", &[]), "red", false));
                    } else if let Some(why) = refused {
                        lines.push(Text::literal(tr(host, why, &[])));
                    } else if !lacking.is_empty() {
                        let ordering = self.target == Some(Target::StockKeeper);
                        let why = if ordering { "create.gui.stock_keeper.not_in_stock" } else { "jei_horizon.transfer.missing" };
                        lines.push(styled(tr(host, why, &[]), "red", false));
                        for &i in &lacking {
                            if let Some(pos) = lay.inputs.get(i) {
                                let inset = if pos.big { 5.0 } else { 1.0 };
                                draw.fill([o[0] + pos.x + inset, o[1] + pos.y + inset, 16.0, 16.0], MISSING_RED);
                            }
                        }
                    } else {
                        lines.push(Text::literal(tr(host, "jei_horizon.transfer.move", &[])));
                        lines.push(styled(tr(host, "jei.tooltip.bookmarks.tooltips.transfer.usage", &[keys::mouse_name(host, false, 0)]), "gray", true));
                        lines.push(styled(tr(host, "jei.tooltip.bookmarks.tooltips.transfer.max.usage", &[keys::mouse_name(host, false, keys::SHIFT)]), "gray", true));
                    }
                    tooltip = Some(lines);
                }
                self.hits.push((btn, Hit::Transfer(ri)));
            }
            {
                let off = recipe_gui::side_button(button, cw, ch);
                let btn = Rect::new(o[0] + off[0], o[1] + off[1], BTN_H, BTN_H);
                let marked = self.recipe_bookmarked(host, ri);
                let hovered = btn.contains(mouse);
                let look_b = match (marked, hovered) {
                    (true, true) => ButtonLook::PressedHover,
                    (true, false) => ButtonLook::Pressed,
                    (false, true) => ButtonLook::Hover,
                    (false, false) => ButtonLook::Normal,
                };
                icon_button(draw, btn, look_b, "icons/recipe_bookmark", [9.0, 9.0]);
                if marked {
                    draw.fill(btn.to_array(), 0x1100_FF00);
                }
                if hovered {
                    let k = if marked { "jei_horizon.bookmarks.recipe_remove" } else { "jei_horizon.bookmarks.recipe_add" };
                    tooltip = Some(vec![Text::literal(tr(host, k, &[]))]);
                }
                self.hits.push((btn, Hit::BookmarkRecipe(ri)));
            }
        }

        // The sorting buttons' tab (`RecipeOptionButtons`), bottom left.
        nine(draw, RECIPE_OPTIONS_TAB, g.options);
        for (i, (icon, on, hit, en, dis)) in [
            ("icons/bookmarks_first", config::sort_bookmarks(host), Hit::SortBookmarks, "jei.tooltip.recipe.sort.bookmarks.first.enabled", "jei.tooltip.recipe.sort.bookmarks.first.disabled"),
            ("icons/craftable_first", config::sort_craftable(host), Hit::SortCraftable, "jei.tooltip.recipe.sort.craftable.first.enabled", "jei.tooltip.recipe.sort.craftable.first.disabled"),
        ]
        .into_iter()
        .enumerate()
        {
            let r = recipe_gui::option_button(g.options, i);
            let hovered = r.contains(mouse);
            let look_b = match (on, hovered) {
                (true, true) => ButtonLook::PressedHover,
                (true, false) => ButtonLook::Pressed,
                (false, true) => ButtonLook::Hover,
                (false, false) => ButtonLook::Normal,
            };
            icon_button(draw, r, look_b, icon, [16.0, 16.0]);
            if hovered {
                tooltip = Some(vec![Text::literal(tr(host, if on { en } else { dis }, &[]))]);
            }
            self.hits.push((r, hit));
        }

        // The crafting stations' tab (`CraftingStations`), top left.
        self.catalyst_rect = None;
        if let Some(st) = g.stations {
            nine(draw, CATALYST_TAB, st.rect);
            nine(draw, RECIPE_CATALYST_SLOT, Rect::new(st.rect.x + 5.0, st.rect.y + 5.0, st.rect.w - 10.0, st.rect.h - 10.0));
            for (i, key) in stations.iter().enumerate() {
                let at = st.slot(i);
                let mut d = Disp::plain(*key, 1);
                if let Some(name) = self.registry.get(cat_i).catalyst_name() {
                    d.stack = create::named_stack(host, &key.id(host), name);
                }
                draw_disp(draw, &d, at);
                let hr = Rect::new(at[0], at[1], 16.0, 16.0);
                if hr.contains(mouse) {
                    draw.fill([at[0], at[1], 16.0, 16.0], HOVER_FILL);
                    tooltip = Some(item_tooltip_lines(host, &d, &self.stack_hints(host)));
                }
                self.hits.push((hr, Hit::Catalyst(d, cat_i)));
            }
            self.catalyst_rect = Some(st.rect);
        }

        // Category tabs (`RecipeGuiTabs`), drawn last so the selected one joins the panel.
        let per = g.tabs_per_page.max(1);
        let tab_page = match self.tab_page {
            Some((p, sel)) if sel == look.tab && p < g.tab_pages => p,
            _ => recipe_gui::tab_page_of(look.tab, per),
        };
        self.tab_page = Some((tab_page, look.tab));
        let mut tab_tooltip = None;
        for (k, n) in (tab_page * per..((tab_page + 1) * per).min(look.groups.len())).enumerate() {
            let x = g.tabs.x + k as f32 * recipe_gui::TAB;
            let r = Rect::new(x, g.tabs.y, recipe_gui::TAB, recipe_gui::TAB);
            let selected = n == look.tab;
            sprite(draw, if selected { "tab_selected" } else { "tab_unselected" }, 24.0, 24.0, [x, g.tabs.y]);
            let c = self.registry.get(look.groups[n].0);
            if let Some(icon) = Identifier::parse(c.icon()).ok().and_then(|i| host.item_key(&i)) {
                draw.item(icon, [x + 4.0, g.tabs.y + 4.0], 16.0);
            }
            if let Some(icon) = c.small_icon().and_then(|i| Identifier::parse(i).ok()).and_then(|i| host.item_key(&i)) {
                draw.item(icon, [x + 13.0, g.tabs.y + 13.0], 8.0);
            }
            if r.contains(mouse) {
                let mut lines = vec![Text::literal(tr(host, c.title_key(), &[]))];
                if host.setting_bool("nombre_mod").unwrap_or(true) {
                    lines.push(styled(category_mod_name(c.uid()), "blue", true));
                }
                tab_tooltip = Some(lines);
            }
            self.hits.push((r, Hit::Tab(n)));
        }
        if g.tab_pages > 1 {
            // `PageNavigation` over the tabs: 20x20 arrows, the bar between, "n/m".
            let side = g.tab_nav.h.min((g.tab_nav.w / 2.0).floor());
            let back = Rect::new(g.tab_nav.x, g.tab_nav.y, side, side);
            let next = Rect::new(g.tab_nav.right() - side, g.tab_nav.y, side, side);
            draw.fill([back.right(), back.y, next.x - back.right(), side], nav_bg);
            centered_text(draw, &format!("{}/{}", tab_page + 1, g.tab_pages), g.tab_nav, TEXT_WHITE, false);
            arrow_button(draw, back, false, back.contains(mouse));
            arrow_button(draw, next, true, next.contains(mouse));
            self.hits.push((back, Hit::TabPagePrev));
            self.hits.push((next, Hit::TabPageNext));
        }
        if tab_tooltip.is_some() {
            tooltip = tab_tooltip;
        }

        self.per_page = per_page;
        self.frame = Some(g);
        tooltip
    }
}

/// The recipe screen's whole area with its tabs on the left (`RecipesGui.getProperties`).
fn recipe_panel(g: &recipe_gui::Geom) -> Rect {
    let left = g.stations.map_or(g.options.x, |s| s.rect.x.min(g.options.x)).min(g.area.x);
    Rect::new(left, g.area.y, g.area.right() - left, g.area.h)
}

/// How a JEI button is drawn (`InternalIconButton`).
#[derive(Clone, Copy, PartialEq, Eq)]
enum ButtonLook {
    Normal,
    Hover,
    Pressed,
    PressedHover,
    Disabled,
}

/// A JEI icon button: its sprite for the state, and its icon centred.
fn icon_button(draw: &mut dyn DrawContext, r: Rect, look: ButtonLook, icon: &str, icon_size: [f32; 2]) {
    let tex = match look {
        ButtonLook::Normal => BUTTON,
        ButtonLook::Hover => BUTTON_HOVER,
        ButtonLook::Pressed => BUTTON_PRESSED,
        ButtonLook::PressedHover => BUTTON_PRESSED_HOVER,
        ButtonLook::Disabled => BUTTON_DISABLED,
    };
    nine(draw, tex, r);
    let at = [r.x + recipe_gui::idiv(r.w - icon_size[0], 2.0), r.y + recipe_gui::idiv(r.h - icon_size[1], 2.0)];
    let tint = if look == ButtonLook::Disabled { Some(0xFF80_8080) } else { None };
    draw.sprite(&sprite_name(icon), [0.0, 0.0, icon_size[0], icon_size[1]], [at[0], at[1], icon_size[0], icon_size[1]], tint);
}

/// `text` cut to `width` with "...", as JEI's `StringUtil.truncateStringToWidth`.
fn truncate_to_width(draw: &mut dyn DrawContext, text: &str, width: f32) -> String {
    let dots = "...";
    let room = width - draw.text_width(dots);
    let mut out = String::new();
    for c in text.chars() {
        out.push(c);
        if draw.text_width(&out) > room {
            out.pop();
            break;
        }
    }
    out + dots
}

/// The mod a category belongs to, as JEI names it in the tab's tooltip.
fn category_mod_name(uid: &str) -> String {
    match uid {
        "jei_horizon:information" | "jei_horizon:item_tags" => "Just Enough Items".to_string(),
        _ => {
            let ns = uid.split(':').next().unwrap_or("minecraft");
            let ns = if ns == "jei_horizon" { "minecraft" } else { ns };
            let names = MOD_NAMES.lock().ok().and_then(|g| g.clone()).unwrap_or_default();
            index::mod_name(&names, ns)
        }
    }
}

/// Draws one decoration at `origin`; a tooltip when the pointer is on the shapeless icon.
fn draw_deco(host: &dyn ClientHost, draw: &mut dyn DrawContext, deco: &Deco, o: [f32; 2], millis: u64, mouse: [f32; 2]) -> Option<Vec<Text>> {
    match deco {
        Deco::Arrow { x, y, progress_ticks } => {
            let at = [o[0] + x, o[1] + y];
            sprite(draw, "recipe_arrow", 22.0, 16.0, at);
            if let Some(t) = progress_ticks {
                let period = (*t as u64).max(1) * 50;
                let w = (22.0 * (millis % period) as f32 / period as f32).floor();
                if w > 0.0 {
                    draw.sprite(&sprite_name("recipe_arrow_filled"), [0.0, 0.0, w, 16.0], [at[0], at[1], w, 16.0], None);
                }
            }
        }
        Deco::Flame { x, y, animated } => {
            let at = [o[0] + x, o[1] + y];
            sprite(draw, "icons/flame_empty", 14.0, 14.0, at);
            // Burns down over 300 ticks (15 s), as JEI's furnace flame.
            let left = if *animated { 1.0 - (millis % 15_000) as f32 / 15_000.0 } else { 1.0 };
            let h = (14.0 * left).ceil();
            if h > 0.0 {
                draw.sprite(&sprite_name("icons/flame"), [0.0, 14.0 - h, 14.0, h], [at[0], at[1] + 14.0 - h, 14.0, h], None);
            }
        }
        Deco::Shapeless { x, y } => {
            let r = Rect::new(o[0] + x, o[1] + y, 16.0, 16.0);
            draw.sprite(&sprite_name("icons/shapeless_icon"), [0.0, 0.0, 32.0, 32.0], r.to_array(), None);
            if r.contains(mouse) {
                return Some(vec![Text::literal(tr(host, "jei_horizon.shapeless", &[]))]);
            }
        }
        Deco::Label { x, y, key, args, right } => {
            let t = tr(host, key, args);
            let w = draw.text_width(&t);
            let tx = if *right { o[0] + x - w } else { o[0] + x };
            draw.text(&t, [tx, o[1] + y], TEXT_GREY, false);
        }
        Deco::Paragraph { x, y, w, key } => {
            let t = tr(host, key, &[]);
            let lines = recipes::wrap(&t, *w, |s| draw.text_width(s));
            for (i, line) in lines.iter().enumerate() {
                draw.text(line, [o[0] + x, o[1] + y + i as f32 * 10.0], TEXT_TITLE, false);
            }
        }
        Deco::Sign { x, y, text } => {
            draw.text(text, [o[0] + x, o[1] + y], TEXT_TITLE, false);
        }
    }
    None
}

// ------------------------------------------------------------------------------- input

impl State {
    /// 0.4.0: every key is one of JEI's bindings (Options > Controls, JEI's defaults).
    fn on_key(&mut self, host: &dyn ClientHost, screen: &ScreenView<'_>, key: &str, modifiers: u32) -> bool {
        let ctrl = modifiers & 2 != 0;
        let name = key.strip_prefix("key.keyboard.").unwrap_or(key);
        let is = |id: &str| keys::is(host, id, name, modifiers);
        if is("toggleOverlay") {
            let now = !self.visible(host);
            self.set_visible(host, now);
            return true;
        }
        if is("focusSearch") && self.visible(host) {
            self.search_focused = true;
            return true;
        }
        if is("toggleCheatMode") {
            self.toggle_cheat();
            return true;
        }
        if is("toggleEditMode") {
            self.edit_mode = !self.edit_mode;
            self.filter = None;
            return true;
        }
        if is("toggleBookmarkOverlay") {
            self.bookmarks_shown = !self.bookmarks_shown;
            return true;
        }
        if self.search_focused {
            // 0.4.1: the completion list takes Up/Down, Tab/Enter and Escape while it shows.
            if self.comp_shown && !self.completion.is_empty() && modifiers & (keys::ALT | keys::CTRL) == 0 {
                let n = self.completion.len();
                match name {
                    "down" => {
                        self.comp_sel = (self.comp_sel + 1) % n;
                        return true;
                    }
                    "up" => {
                        self.comp_sel = (self.comp_sel + n - 1) % n;
                        return true;
                    }
                    "tab" | "enter" | "keypad.enter" => {
                        let i = self.comp_sel;
                        self.accept_completion(i);
                        return true;
                    }
                    "escape" => {
                        self.comp_dismissed = Some(self.search.clone());
                        self.comp_shown = false;
                        return true;
                    }
                    _ => {}
                }
            }
            if is("previousSearch") || is("nextSearch") {
                // JEI's search history (Alt+Up / Alt+Down).
                let pos = search::history_step(self.history.len(), self.history_pos, is("previousSearch"));
                self.history_pos = pos;
                self.search = pos.map(|p| self.history[p].clone()).unwrap_or_default();
                return true;
            }
            match name {
                "escape" | "enter" | "keypad.enter" | "tab" => self.leave_search(),
                "backspace" => {
                    if ctrl {
                        // Ctrl+Backspace: drop the last word.
                        let trimmed = self.search.trim_end().len();
                        let cut = self.search[..trimmed].rfind(' ').map_or(0, |i| i + 1);
                        self.search.truncate(cut);
                    } else {
                        self.search.pop();
                    }
                }
                // 0.4.8: the SDK gives Wasm mods no clipboard (the methods only exist in
                // native builds), so Ctrl+V pastes only there.
                #[cfg(not(target_arch = "wasm32"))]
                "v" if ctrl => {
                    if let Some(t) = host.clipboard_text() {
                        self.search.extend(t.chars().filter(|c| !c.is_control()));
                    }
                }
                _ => {}
            }
            // Every key goes to the box while it has focus (no closing the screen with E).
            return true;
        }
        if self.quick_menu && name == "escape" {
            self.quick_menu = false;
            return true;
        }
        if self.view.is_some() {
            if is("closeRecipeGui") && self.view.as_ref().is_some_and(View::can_go_back) {
                // 0.4.1 (asked for this port): Escape first goes back through the recipes
                // looked at (JEI's navigation history), and closes on the first one.
                if let Some(v) = self.view.take() {
                    self.view = v.back();
                }
                return true;
            }
            if is("closeRecipeGui") || name == "e" {
                // JEI: close the recipe display and return to the previous screen (inventory,
                // crafting table...), which stays open.
                self.view = None;
                self.close_view();
                return true;
            }
            if name == "escape" {
                // Escape rebound away from "Close Recipes GUI": it closes everything.
                self.view = None;
                self.close_view();
                return false;
            }
            if is("recipeBack") {
                if let Some(v) = self.view.take() {
                    self.view = v.back();
                }
                if self.view.is_none() {
                    self.close_view();
                }
            } else if is("recipeForward") {
                if let Some(v) = self.view.as_mut() {
                    v.go_forward();
                }
            } else if is("shareToChat") {
                self.share_hovered(host, screen.mouse);
            } else if is("showRecipe") || is("showUses") {
                let mode = if is("showRecipe") { Mode::Recipes } else { Mode::Uses };
                if let Some(Hit::Bookmark(d, _, key)) = self.hit_at(screen.mouse) {
                    self.lookup_key(host, &key, &d, mode);
                } else if let Some(k) = self.hovered_item(host, screen.mouse) {
                    self.lookup(host, k, mode);
                }
            } else if is("bookmark") {
                match self.hit_at(screen.mouse) {
                    // JEI: the bookmark key over a recipe's output bookmarks the whole recipe.
                    Some(Hit::RecipeOutput(_, ri)) => self.toggle_recipe_bookmark(host, ri),
                    Some(Hit::Bookmark(_, _, key)) => {
                        self.ensure_bookmarks(host).remove(&key);
                        self.save_bookmarks(host);
                    }
                    _ => {
                        if let Some(k) = self.hovered_item(host, screen.mouse) {
                            self.toggle_bookmark(host, &k);
                        }
                    }
                }
            } else if is("previousRecipePage") {
                self.step_view_page(-1);
            } else if is("nextRecipePage") {
                self.step_view_page(1);
            } else if is("previousCategory") {
                self.step_view_tab(-1);
            } else if is("nextCategory") {
                self.step_view_tab(1);
            } else if is("previousPage") {
                self.step_list_page(-1);
            } else if is("nextPage") {
                self.step_list_page(1);
            } else if is("copy.recipe.id") {
                self.copy_recipe_id(host, screen.mouse);
            } else if is("transferRecipeGui") || is("maxTransferRecipeGui") {
                if let Some(ri) = self.recipe_under(screen.mouse) {
                    self.start_transfer(ri, is("maxTransferRecipeGui"));
                }
            }
            // The recipe view is modal over the screen.
            return true;
        }
        if (is("showRecipe") || is("showUses")) && !self.typing_elsewhere {
            let mode = if is("showRecipe") { Mode::Recipes } else { Mode::Uses };
            if let Some(Hit::Bookmark(d, _, key)) = self.hit_at(screen.mouse) {
                return self.lookup_key(host, &key, &d, mode);
            }
            if let Some(k) = self.hovered_item(host, screen.mouse) {
                return self.lookup(host, k, mode);
            }
        }
        if is("shareToChat") && !self.typing_elsewhere && self.hovered_item(host, screen.mouse).is_some() {
            self.share_hovered(host, screen.mouse);
            return true;
        }
        if is("bookmark") && !self.typing_elsewhere && self.visible(host) {
            if let Some(Hit::Bookmark(_, _, key)) = self.hit_at(screen.mouse) {
                // The bookmark key over a bookmark (item or recipe) takes it away.
                self.ensure_bookmarks(host).remove(&key);
                self.save_bookmarks(host);
                return true;
            }
            if let Some(k) = self.hovered_item(host, screen.mouse) {
                self.toggle_bookmark(host, &k);
                return true;
            }
        }
        if self.visible(host) && !self.typing_elsewhere {
            if is("previousPage") {
                self.step_list_page(-1);
                return true;
            }
            if is("nextPage") {
                self.step_list_page(1);
                return true;
            }
        }
        false
    }

    /// The recipe whose output or "+" is under the pointer in the view.
    fn recipe_under(&self, mouse: [f32; 2]) -> Option<usize> {
        match self.hit_at(mouse) {
            Some(Hit::RecipeOutput(_, ri)) | Some(Hit::Transfer(ri)) | Some(Hit::BookmarkRecipe(ri)) => Some(ri),
            _ => None,
        }
    }

    /// JEI's "Copy Recipe ID to Clipboard": the hovered recipe's id, with JEI's message.
    fn copy_recipe_id(&mut self, host: &dyn ClientHost, mouse: [f32; 2]) {
        let id = self.recipe_under(mouse).and_then(|ri| self.recipes.as_ref().and_then(|r| r.recs.get(ri))).map(|r| r.id.to_string()).filter(|id| !id.is_empty());
        #[cfg(not(target_arch = "wasm32"))]
        match id {
            Some(id) if host.set_clipboard_text(&id) => {
                self.outbox.push(Out::Notice("jei.message.copy.recipe.id.success", vec![id], false));
            }
            _ => self.outbox.push(Out::Notice("jei.message.copy.recipe.id.failure", vec![], true)),
        }
        // 0.4.8: a Wasm build has no clipboard, so the id goes to the chat box instead,
        // where it can be selected and copied (Ctrl+A, Ctrl+C) by the game itself.
        #[cfg(target_arch = "wasm32")]
        {
            let _ = host;
            match id {
                Some(id) => self.outbox.push(Out::Chat(id)),
                None => self.outbox.push(Out::Notice("jei.message.copy.recipe.id.failure", vec![], true)),
            }
        }
    }

    /// 0.4.1: JEI's "Share Item to Chat": the hovered item's name goes to the chat box
    /// (Horizon can open the chat with a text; a hoverable item component can't be sent).
    fn share_hovered(&mut self, host: &dyn ClientHost, mouse: [f32; 2]) {
        if let Some(subject) = self.hovered_item(host, mouse) {
            let name = subject.name(host);
            if !name.is_empty() {
                self.outbox.push(Out::Chat(format!("[{name}]")));
            }
        }
    }

    fn step_bookmark_page(&mut self, delta: isize) {
        if let (Some(l), Some(b)) = (&self.bookmark_overlay, &self.bookmarks) {
            let pages = layout::page_count(b.len(), l.cells.len());
            self.bookmark_page = layout::step_page(self.bookmark_page, delta, pages);
        }
    }

    fn step_view_page(&mut self, delta: isize) {
        let per = self.per_page.max(1);
        if let Some(v) = self.view.as_mut() {
            v.top_mut().step_page(delta, per);
        }
    }

    fn step_view_tab(&mut self, delta: isize) {
        if let Some(v) = self.view.as_mut() {
            v.top_mut().step_tab(delta);
        }
    }

    fn step_list_page(&mut self, delta: isize) {
        if let (Some(l), Some((_, shown))) = (&self.overlay, &self.filter) {
            let pages = layout::page_count(shown.len(), l.cells.len());
            self.page = layout::step_page(self.page, delta, pages);
        }
    }

    fn on_click(&mut self, host: &dyn ClientHost, mouse: [f32; 2], button: i32, modifiers: u32) -> bool {
        self.typing_elsewhere = false;
        if self.over_foreign(mouse) && self.press.is_none() {
            self.leave_search();
            return false;
        }
        let hit = self.hit_at(mouse);
        if let Some(Hit::Completion(i)) = hit {
            if button == 0 {
                self.accept_completion(i);
            }
            return true;
        }
        if !matches!(hit, Some(Hit::Search)) {
            self.leave_search();
        }
        let shift = modifiers & 1 != 0;
        let ctrl = modifiers & 2 != 0;
        // A press left over from a release we never heard: forget it.
        self.press = None;
        // A click anywhere but on it closes JEI's quick menu.
        if self.quick_menu && !matches!(hit, Some(Hit::QuickMenu(_)) | Some(Hit::CheatButton)) {
            self.quick_menu = false;
        }
        // JEI: Shift+click on a recipe bookmark crafts it once, Ctrl+click as many as possible.
        if let Some(Hit::Bookmark(_, _, key)) = &hit
            && button == 0
            && (shift || ctrl)
            && !self.edit_mode
            && let Some(Mark::Recipe(m)) = Mark::of(key)
            && let Some(ri) = self.recipe_of_mark(host, &m)
        {
            self.start_transfer(ri, ctrl);
            return true;
        }
        let on_list = self.overlay.as_ref().is_some_and(|l| l.area.contains(mouse));
        match hit {
            Some(Hit::Stack(d)) | Some(Hit::Bookmark(d, _, _)) if self.edit_mode && ctrl => {
                self.toggle_hidden(host, &Subject::of(&d));
                true
            }
            // A left press on the list or a bookmark waits: a click on release, a drag if it moves.
            Some(Hit::Stack(d)) if button == 0 && on_list => {
                self.press = Some(Press { start: mouse, disp: d, source: drag::Source::List, key: None, modifiers, dragging: false });
                true
            }
            Some(Hit::Bookmark(d, i, key)) if button == 0 => {
                self.press = Some(Press { start: mouse, disp: d, source: drag::Source::Bookmark(i), key: Some(key), modifiers, dragging: false });
                true
            }
            Some(Hit::Stack(d)) | Some(Hit::RecipeOutput(d, _)) => {
                self.click_stack(host, &d, None, button, modifiers);
                true
            }
            Some(Hit::Bookmark(d, _, key)) => {
                self.click_stack(host, &d, Some(&key), button, modifiers);
                true
            }
            Some(Hit::BookmarkRecipe(ri)) => {
                if button == 0 {
                    self.toggle_recipe_bookmark(host, ri);
                }
                true
            }
            Some(Hit::Transfer(ri)) => {
                if button == 0 {
                    self.start_transfer(ri, shift);
                }
                true
            }
            Some(Hit::BookmarkPrev) => {
                self.step_bookmark_page(-1);
                true
            }
            Some(Hit::BookmarkNext) => {
                self.step_bookmark_page(1);
                true
            }
            Some(Hit::EditButton) => {
                if button == 0 {
                    self.edit_mode = !self.edit_mode;
                    self.filter = None;
                }
                true
            }
            Some(Hit::CheatButton) => {
                if button == 0 && ctrl {
                    // JEI's "Toggle Cheat Mode" on the config button.
                    self.toggle_cheat();
                } else if button == 1 && ctrl {
                    // JEI's "Toggle Hide Ingredients When Not Searching".
                    let now = !host.setting_bool("hide_not_searching").unwrap_or(false);
                    host.set_setting(MOD_ID, "hide_not_searching", if now { "true" } else { "false" });
                    self.filter = None;
                } else if button == 0 {
                    self.quick_menu = !self.quick_menu;
                }
                true
            }
            Some(Hit::QuickMenu(i)) => {
                if button == 0 {
                    self.quick_toggle(host, i);
                }
                true
            }
            Some(Hit::BookmarkButton) => {
                if button == 0 {
                    self.bookmarks_shown = !self.bookmarks_shown;
                }
                true
            }
            Some(Hit::ListPrev) => {
                self.step_list_page(-1);
                true
            }
            Some(Hit::ListNext) => {
                self.step_list_page(1);
                true
            }
            Some(Hit::Search) => {
                self.search_focused = true;
                if button == 1 {
                    // Right click clears, as JEI's search box.
                    self.search.clear();
                }
                true
            }
            Some(Hit::PrevCategory) => {
                self.step_view_tab(-1);
                true
            }
            Some(Hit::NextCategory) => {
                self.step_view_tab(1);
                true
            }
            Some(Hit::PrevPage) => {
                self.step_view_page(-1);
                true
            }
            Some(Hit::NextPage) => {
                self.step_view_page(1);
                true
            }
            Some(Hit::Tab(t)) => {
                if button == 0
                    && let Some(v) = self.view.as_mut()
                {
                    v.top_mut().select_tab(t);
                    let _ = host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click"), 0);
                }
                true
            }
            Some(Hit::Title(_)) => {
                // JEI: a click on the title shows every recipe, on the category showing.
                if button == 0 {
                    self.show_category(host, None);
                }
                true
            }
            Some(Hit::Catalyst(d, _)) => {
                // A crafting station is an ingredient: click its recipes, right click its uses.
                if button == 0 {
                    self.lookup(host, Subject::of(&d), Mode::Recipes);
                } else if button == 1 {
                    self.lookup(host, Subject::of(&d), Mode::Uses);
                }
                true
            }
            Some(Hit::Completion(_)) => true,
            Some(Hit::SortBookmarks) | Some(Hit::SortCraftable) => {
                if button == 0 {
                    let (key, now) = if matches!(hit, Some(Hit::SortBookmarks)) {
                        ("recipe_sort_bookmarks", !config::sort_bookmarks(host))
                    } else {
                        ("recipe_sort_craftable", !config::sort_craftable(host))
                    };
                    host.set_setting(MOD_ID, key, if now { "true" } else { "false" });
                    self.sort_cache = None;
                }
                true
            }
            Some(Hit::TabPagePrev) | Some(Hit::TabPageNext) => {
                if button == 0
                    && let (Some(g), Some((p, sel))) = (&self.frame, self.tab_page)
                {
                    let d = if matches!(hit, Some(Hit::TabPageNext)) { 1 } else { -1 };
                    self.tab_page = Some((layout::step_page(p, d, g.tab_pages), sel));
                }
                true
            }
            None => {
                // Modal recipe view; empty parts of the list don't reach the screen either
                // (a click there would throw the carried stack).
                // 0.4.2: only where the lists really are (their cells and page bars), so a click
                // beside another panel (the recipe book) is never swallowed.
                let on_lists = self.overlay.as_ref().is_some_and(|l| layout::occupied(&l.cells, l.nav).is_some_and(|r| r.contains(mouse)) || l.search.contains(mouse))
                    || self.bookmark_overlay.as_ref().is_some_and(|l| layout::occupied(&l.cells, l.nav).is_some_and(|r| r.contains(mouse)));
                if on_lists && self.cheat_active() && self.view.is_none() {
                    // JEI: a click on the list while holding a stack deletes it.
                    self.outbox.push(Out::Request(CheatRequest { action: VarInt(cheat::ACT_DELETE), item: String::new(), count: VarInt(0), uses: false }));
                }
                self.view.is_some() || on_lists
            }
        }
    }

    /// The pointer moved with a button held: a waiting press becomes a drag past the threshold.
    /// True while we hold a press (the screen's own drag, a quick-craft spread, is skipped).
    fn on_drag(&mut self, mouse: [f32; 2]) -> bool {
        let Some(p) = self.press.as_mut() else { return false };
        if !p.dragging && drag::started(p.start, mouse) {
            p.dragging = true;
            self.search_focused = false;
        }
        true
    }

    /// A button went up: the waiting press is a click where it started, or a drop. True when
    /// the press was ours (its release must not reach the screen either).
    fn on_release(&mut self, host: &dyn ClientHost, mouse: [f32; 2], button: i32) -> bool {
        if button != 0 {
            return self.press.is_some();
        }
        let Some(p) = self.press.take() else { return false };
        if p.dragging {
            self.drop_press(host, p, mouse);
        } else {
            let key = p.key.clone();
            self.click_stack(host, &p.disp, key.as_deref(), 0, p.modifiers);
        }
        true
    }

    fn on_scroll(&mut self, mouse: [f32; 2], dy: f64, shift: bool) -> bool {
        if self.over_foreign(mouse) {
            return false;
        }
        let delta = if dy > 0.0 { -1 } else if dy < 0.0 { 1 } else { return false };
        // 0.4.1: the wheel over an "Item Tags" page's grid scrolls it, as JEI's scroll grid.
        let tag_page = self.recipe_rects.iter().find(|(r, _)| r.contains(mouse)).map(|e| e.1).filter(|&ri| {
            self.recipes.as_ref().and_then(|i| i.recs.get(ri)).is_some_and(|r| self.registry.get(r.cat).uid() == recipes::TAG_ITEMS)
        });
        if let Some(ri) = tag_page
            && !shift
        {
            let n = self.recipes.as_ref().and_then(|i| i.recs.get(ri)).map_or(0, |r| r.inputs.len());
            let max = n.div_ceil(recipes::TAG_COLUMNS).saturating_sub(recipes::TAG_ROWS);
            if max > 0 {
                let cur = self.tag_scroll.get(&ri).copied().unwrap_or(0).min(max);
                self.tag_scroll.insert(ri, (cur as isize + delta).clamp(0, max as isize) as usize);
                return true;
            }
        }
        if let Some(g) = &self.frame {
            // JEI: the wheel over the recipe screen turns its pages; with Shift, its categories.
            if recipe_gui::covered(g, g.tab_pages > 1).iter().any(|r| r.contains(mouse)) {
                if shift {
                    self.step_view_tab(delta);
                } else {
                    self.step_view_page(delta);
                }
                return true;
            }
        }
        if self.overlay.as_ref().is_some_and(|l| l.area.contains(mouse)) {
            self.step_list_page(delta);
            return true;
        }
        if self.bookmark_overlay.as_ref().is_some_and(|l| l.area.contains(mouse)) {
            self.step_bookmark_page(delta);
            return true;
        }
        self.view.is_some()
    }
}

// ------------------------------------------------------------------------------- cheat network

/// Server side of `jei_horizon:cheat`: checks the player's permission, then gives or deletes,
/// and answers with `jei_horizon:cheat_reply`.
fn serve_cheat(req: CheatRequest, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let player = cx.player().map_err(|e| format!("{e:?}"))?;
    let status = {
        let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
        if !cheat::may_cheat(player.permission_level(&*host), player.is_creative(&*host)) {
            Some(cheat::REPLY_DENIED)
        } else if req.action.0 == cheat::ACT_QUERY {
            Some(cheat::REPLY_ALLOWED)
        } else {
            // This game's commands know no `player.cursor` slot: the open menu's own cursor.
            let menu = player.container_menu(&*host);
            if menu.and_then(|m| m.carried(&*host)).flatten().is_some_and(|s| s.count() > 0) {
                Some(if menu.and_then(|m| m.discard_carried(host)) == Some(true) { cheat::REPLY_DELETED } else { cheat::REPLY_FAILED })
            } else if req.action.0 == cheat::ACT_GIVE || req.action.0 == cheat::ACT_GIVE_CURSOR {
                let (id, comps) = subtypes::split_uid(&req.item);
                let key = Identifier::parse(id).ok().and_then(|i| host.item_key(&i));
                let given = key.and_then(|k| {
                    let n = cheat::clamp_count(req.count.0, host.max_stack_size(k).unwrap_or(64));
                    match comps {
                        Some(c) => host.item_from_snbt(&subtypes::stack_snbt(id, c, n)),
                        None => ItemStack::new(k, n),
                    }
                });
                // 0.4.1: the cursor give mode puts the stack on the (empty) cursor;
                // if that fails it goes to the inventory, as JEI does without a container.
                let on_cursor = req.action.0 == cheat::ACT_GIVE_CURSOR
                    && menu.zip(given.as_ref()).is_some_and(|(menu, stack)| {
                        let (what, n) = (ItemResource::of(stack), stack.count());
                        run_transaction(host, |host, tx| if menu.cursor().insert(host, tx, &what, n) == n { Ok(()) } else { Err(()) }).is_ok()
                    });
                let ok = on_cursor || given.is_some_and(|stack| player.give_stack(host, stack).is_ok());
                Some(if ok { cheat::REPLY_GIVEN } else { cheat::REPLY_FAILED })
            } else {
                // A click on empty list space with nothing held: nothing to do.
                None
            }
        }
    };
    let Some(status) = status else { return Ok(()) };
    let token = CHEAT_DOWN.lock().ok().and_then(|g| g.clone());
    if let Some(token) = token {
        let reply = CheatReply { status: VarInt(status), item: req.item, uses: req.uses };
        token.reply(cx, &reply).map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

/// A chat line for the player, from a language key.
fn notice(host: &mut dyn ClientHost, key: &str, args: &[String], error: bool) {
    let text = format!("[JEI] {}", tr(&*host, key, args));
    let _ = host.chat_line(styled(text, if error { "red" } else { "yellow" }, false));
}

/// Client tick: sends what the input hooks queued, and acts on the server's answers.
fn client_tick(host: &mut dyn ClientHost) {
    // 0.4.3: a little background work per tick (never a message).
    if host.local_player().is_some() {
        with_state(|s| s.tick_work(&*host));
    }
    let outbox = with_state(|s| std::mem::take(&mut s.outbox)).unwrap_or_default();
    let token = CHEAT_UP.lock().ok().and_then(|g| g.clone());
    for out in outbox {
        match out {
            Out::Notice(key, args, error) => notice(host, key, &args, error),
            Out::Transfer { recipe, max } => host.transfer_recipe_id(&recipe, max),
            Out::Order(chosen) => crate::stock_screen::add_recipe(&*host, chosen),
            Out::SingleInput { target, alts, max } => single_input_transfer(host, target, &alts, max),
            Out::GiveToSlot { req, fallback_command } => give_to_slot(host, req, fallback_command),
            Out::Chat(text) => {
                let _ = host.open_chat(&text);
            }
            Out::Request(req) => {
                let sent = match &token {
                    Some(t) => t.send(host, &req).map(drop),
                    None => Err(PayloadSendError::UnsupportedPeer(PayloadId(format!("{MOD_ID}:jei_cheat")))),
                };
                match sent {
                    Ok(()) => {}
                    Err(PayloadSendError::UnsupportedPeer(_)) => send_fallback(host, &req),
                    Err(e) => {
                        let _ = e;
                        with_state(|s| {
                            if s.cheat == Cheat::Pending {
                                s.cheat = Cheat::Off;
                            }
                        });
                        notice(host, "jei_horizon.cheat.error", &[], true);
                    }
                }
            }
        }
    }
    let replies = INBOX.try_lock().map(|mut g| std::mem::take(&mut *g)).unwrap_or_default();
    for r in replies {
        match r.status.0 {
            cheat::REPLY_ALLOWED => {
                let was_pending = with_state(|s| {
                    let p = s.cheat == Cheat::Pending;
                    if p {
                        s.cheat = Cheat::Server;
                    }
                    p
                });
                if was_pending == Some(true) {
                    notice(host, "jei_horizon.cheat.on", &[], false);
                }
            }
            cheat::REPLY_DENIED => {
                // No permission (or lost it): back to recipe lookups, and this click looks up.
                let key = subject_from_uid(&*host, &r.item);
                with_state(|s| {
                    s.cheat = Cheat::Off;
                    if let Some(k) = key {
                        s.lookup(&*host, k, if r.uses { Mode::Uses } else { Mode::Recipes });
                    }
                });
                notice(host, "jei_horizon.cheat.no_permission", &[], true);
            }
            cheat::REPLY_FAILED => notice(host, "jei_horizon.cheat.failed", &[r.item], true),
            _ => {}
        }
    }
}

/// Cheat mode, an ingredient dropped on a slot: the slot payload when the server has 0.3.2;
/// a 0.3.1 server (no slot payload) gets an ordinary give; a server without this mod an
/// `/item replace` into the player's own empty slot, else `/give`.
fn give_to_slot(host: &mut dyn ClientHost, req: CheatSlotRequest, fallback_command: Option<String>) {
    let commands = with_state(|s| s.cheat == Cheat::Commands).unwrap_or(false);
    let plain = CheatRequest { action: VarInt(cheat::ACT_GIVE), item: req.item.clone(), count: req.count, uses: false };
    if commands {
        match fallback_command {
            Some(line) => {
                if host.send_chat(&line).is_err() {
                    notice(host, "jei_horizon.cheat.error", &[], true);
                }
            }
            None => send_fallback(host, &plain),
        }
        return;
    }
    let token = CHEAT_SLOT_UP.lock().ok().and_then(|g| g.clone());
    let sent = match &token {
        Some(t) => t.send(host, &req).map(drop),
        None => Err(PayloadSendError::UnsupportedPeer(PayloadId(format!("{MOD_ID}:jei_cheat_slot")))),
    };
    if sent.is_err() {
        // An older server side: give it the usual way.
        with_state(|s| s.outbox.push(Out::Request(plain)));
    }
}

/// Server side of `jei_horizon:cheat_slot`: the same permission check as a give; then the item
/// into the slot when it is empty and takes it, else an ordinary give.
fn serve_cheat_slot(req: CheatSlotRequest, cx: &mut dyn IPayloadContext) -> Result<(), String> {
    let player = cx.player().map_err(|e| format!("{e:?}"))?;
    let status = {
        let host = cx.server_host().map_err(|e| format!("{e:?}"))?;
        if !cheat::may_cheat(player.permission_level(&*host), player.is_creative(&*host)) {
            cheat::REPLY_DENIED
        } else {
            let (id, comps) = subtypes::split_uid(&req.item);
            let key = Identifier::parse(id).ok().and_then(|i| host.item_key(&i));
            let stack = key.and_then(|k| {
                let n = cheat::clamp_count(req.count.0, host.max_stack_size(k).unwrap_or(64));
                match comps {
                    Some(c) => host.item_from_snbt(&subtypes::stack_snbt(id, c, n)),
                    None => ItemStack::new(k, n),
                }
            });
            match stack {
                None => cheat::REPLY_FAILED,
                Some(stack) => {
                    let place = slot_place(&*host, player, &req, &stack);
                    let placed = match place {
                        cheat::SlotPlace::Inventory(n) => player.set_inventory_slot(host, n, Some(stack.clone())).is_ok(),
                        cheat::SlotPlace::Ender(n) => player.set_ender_chest_slot(host, n, Some(stack.clone())).is_ok(),
                        cheat::SlotPlace::Block { pos, slot } => {
                            let line = cheat::block_slot_command(player.uuid(), pos, slot, &subtypes::give_argument(&req.item), stack.count());
                            host.commands().run_command_with_output(&line).success
                        }
                        cheat::SlotPlace::Give => false,
                    };
                    let ok = placed || player.give_stack(host, stack).is_ok();
                    if ok { cheat::REPLY_GIVEN } else { cheat::REPLY_FAILED }
                }
            }
        }
    };
    let token = CHEAT_DOWN.lock().ok().and_then(|g| g.clone());
    if let Some(token) = token {
        let reply = CheatReply { status: VarInt(status), item: req.item, uses: false };
        token.reply(cx, &reply).map_err(|e| format!("{e:?}"))?;
    }
    Ok(())
}

/// Where the server can put a dropped stack: the player's own empty slot (main inventory or
/// off hand), an empty ender chest or block container slot of the same open menu that takes
/// the item, else nowhere (an ordinary give).
fn slot_place(host: &dyn ServerHost, player: PlayerRef, req: &CheatSlotRequest, stack: &ItemStack) -> cheat::SlotPlace {
    let empty_inventory = |n: u32| !player.inventory_slots(host).unwrap_or_default().iter().any(|(i, _)| *i == n);
    let menu = player.container_menu(host).filter(|m| m.container_id(host) == Some(req.container.0));
    let slot = usize::try_from(req.menu_slot.0).ok();
    if let (Some(menu), Some(slot)) = (menu, slot) {
        let empty = matches!(menu.slot(host, slot), Some(None));
        let takes = menu.slot_holds(host, slot, stack).unwrap_or(0) > 0;
        if !empty || !takes {
            return cheat::SlotPlace::Give;
        }
        return match menu.slot_backing(host, slot) {
            Some(MenuSlotBacking::Player(n)) if cheat::direct_inventory_slot(n as u32) => cheat::SlotPlace::Inventory(n as u32),
            Some(MenuSlotBacking::Ender(n)) => cheat::SlotPlace::Ender(n as u32),
            Some(MenuSlotBacking::BlockEntity { pos, slot, .. }) => cheat::SlotPlace::Block { pos, slot },
            _ => cheat::SlotPlace::Give,
        };
    }
    // A menu the server doesn't expose (crafting table, furnace…): the player's own slot, by
    // the inventory number the client read.
    match u32::try_from(req.inventory.0) {
        Ok(n) if cheat::direct_inventory_slot(n) && empty_inventory(n) => cheat::SlotPlace::Inventory(n),
        _ => cheat::SlotPlace::Give,
    }
}

/// What the local player has for a recipe: the main inventory, plus what already sits in the
/// target's grid or input slot (the transfer takes it back first).
fn available_items(host: &dyn ClientHost, target: Target) -> Vec<(ItemKey, u32)> {
    if target == Target::StockKeeper {
        return crate::stock_screen::stocked();
    }
    let mut avail = Vec::new();
    let Some(player) = host.local_player() else { return avail };
    for s in player.inventory(host).unwrap_or_default() {
        transfer::add_avail(&mut avail, s.item(), s.count());
    }
    if let Some(menu) = player.container_menu(host) {
        for i in transfer::grid_slots(target) {
            if let Some(Some(s)) = menu.slot(host, i) {
                transfer::add_avail(&mut avail, s.item(), s.count());
            }
        }
    }
    avail
}

/// The "+" of a furnace or stonecutter recipe: one item (all of the stack with Shift) of the
/// first inventory stack that fits, put in the input slot with ordinary clicks.
fn single_input_transfer(host: &mut dyn ClientHost, target: Target, alts: &[ItemKey], all: bool) {
    let Some((dst, range)) = transfer::single_input_slots(target) else { return };
    let menu = host.local_player().and_then(|p| p.container_menu(&*host));
    let Some(menu) = menu else {
        notice(host, "jei_horizon.transfer.failed", &[], true);
        return;
    };
    if matches!(menu.carried(&*host), Some(Some(_))) {
        notice(host, "jei_horizon.transfer.cursor", &[], true);
        return;
    }
    let src = range.clone().find(|&i| matches!(menu.slot(&*host, i), Some(Some(s)) if alts.contains(&s.item())));
    let Some(src) = src else {
        notice(host, "jei_horizon.transfer.none", &[], true);
        return;
    };
    let dst_other = matches!(menu.slot(&*host, dst), Some(Some(s)) if !alts.contains(&s.item()));
    let clicks: Vec<MenuClick> = transfer::single_input_clicks(src, dst, all, dst_other)
        .into_iter()
        .map(|c| match c {
            transfer::Click::QuickMove(slot) => MenuClick::QuickMove { slot },
            transfer::Click::Pickup { slot, right } => MenuClick::Pickup { slot: Some(slot), button: if right { MouseButton::Right } else { MouseButton::Left } },
        })
        .collect();
    if !menu.click(host, &clicks) {
        notice(host, "jei_horizon.transfer.failed", &[], true);
    }
}

/// A server without this mod: cheat with `/give` commands, which the server checks.
fn send_fallback(host: &mut dyn ClientHost, req: &CheatRequest) {
    match req.action.0 {
        cheat::ACT_QUERY => {
            let was_pending = with_state(|s| {
                let p = s.cheat == Cheat::Pending;
                if p {
                    s.cheat = Cheat::Commands;
                }
                p
            });
            if was_pending == Some(true) {
                notice(host, "jei_horizon.cheat.commands", &[], false);
            }
        }
        cheat::ACT_GIVE | cheat::ACT_GIVE_CURSOR => {
            let item = subtypes::give_argument(&req.item);
            let n = req.count.0.max(1) as u32;
            let lines = if req.action.0 == cheat::ACT_GIVE_CURSOR { cheat::fallback_cursor_commands(&item, n) } else { cheat::fallback_commands(&item, n) };
            for line in lines {
                if host.send_chat(&line).is_err() {
                    notice(host, "jei_horizon.cheat.error", &[], true);
                    break;
                }
            }
        }
        _ => {
            let _ = host.send_chat(&cheat::fallback_delete_command());
        }
    }
}

// ------------------------------------------------------------------------------- hooks

/// Whether a JEI of its own is installed: this one then does nothing.
static OTHER_JEI: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn on() -> bool {
    !OTHER_JEI.load(std::sync::atomic::Ordering::Relaxed)
}

// The hooks: `CreateMod` calls these from its own.

pub fn register(r: &mut dyn Registrar, cx: &RegistrationContext) {
    if cx.mods().iter().any(|p| p.id() == "jei_horizon") {
        OTHER_JEI.store(true, std::sync::atomic::Ordering::Relaxed);
        return;
    }
    let mut names = HashMap::new();
    for p in cx.mods().iter() {
        for ns in p.namespaces() {
            names.entry(ns.to_string()).or_insert_with(|| p.name().to_string());
        }
    }
    if let Ok(mut g) = MOD_NAMES.lock() {
        *g = Some(names);
    }
    {
        // Optional both ways: a server without this mod (or a client without it) still
        // connects, and a send then answers UnsupportedPeer.
        let mut payloads = r.payload_handlers();
        let mut view = payloads.registrar("1").optional();
        let up = view.play_to_server_typed::<CheatRequest>(PayloadId(format!("{MOD_ID}:jei_cheat")), serve_cheat);
        let down = view.play_to_client_typed::<CheatReply>(PayloadId(format!("{MOD_ID}:jei_cheat_reply")), |reply, _| {
            if let Ok(mut g) = INBOX.lock() {
                g.push(reply);
            }
            Ok(())
        });
        let slot_up = view.play_to_server_typed::<CheatSlotRequest>(PayloadId(format!("{MOD_ID}:jei_cheat_slot")), serve_cheat_slot);
        if let Ok(mut g) = CHEAT_UP.lock() {
            *g = Some(up);
        }
        if let Ok(mut g) = CHEAT_SLOT_UP.lock() {
            *g = Some(slot_up);
        }
        if let Ok(mut g) = CHEAT_DOWN.lock() {
            *g = Some(down);
        }
    }
    // 0.4.0: JEI's settings and key bindings.
    config::register(r);
    keys::register(r);
}

/// 0.3.4: the list and the bookmarks draw before the screen's tooltips and carried stack
/// (vanilla's and other mods'), so those stay on top of them.
pub fn screen_render_foreground(host: &dyn ClientHost, event: &mut ScreenRenderForegroundEvent<'_>) {
    if !our_screen(event.screen) {
        return;
    }
    with_state(|s| if s.view.is_none() && !s.press.as_ref().is_some_and(|p| p.dragging) { s.draw(host, &mut *event.draw, event.screen) });
}

/// Create's Stock Keeper is a window of this mod's own, with the list beside it. `view` describes
/// its panel. Drawn after it.
pub fn beside_render(host: &dyn ClientHost, draw: &mut dyn DrawContext, view: &ScreenView<'_>) {
    if on() {
        with_state(|s| s.draw(host, draw, view));
    }
}

/// `typing`: one of the window's own boxes has the keys.
pub fn beside_key(host: &dyn ClientHost, view: &ScreenView<'_>, key: &str, modifiers: u32, typing: bool) -> bool {
    on() && with_state(|s| (!typing || s.view.is_some() || s.search_focused) && s.on_key(host, view, key, modifiers)) == Some(true)
}

pub fn beside_char(c: char) -> bool {
    on() && with_state(|s| {
        if s.search_focused && !c.is_control() && s.search.chars().count() < 128 {
            s.search.push(c);
        }
        s.search_focused || s.view.is_some()
    }) == Some(true)
}

pub fn beside_click(host: &dyn ClientHost, mouse: [f32; 2], button: i32, modifiers: u32) -> bool {
    on() && with_state(|s| s.on_click(host, mouse, button, modifiers)) == Some(true)
}

pub fn beside_drag(mouse: [f32; 2]) -> bool {
    on() && with_state(|s| s.on_drag(mouse)) == Some(true)
}

pub fn beside_release(host: &dyn ClientHost, mouse: [f32; 2], button: i32) -> bool {
    on() && with_state(|s| s.on_release(host, mouse, button)) == Some(true)
}

pub fn beside_scroll(mouse: [f32; 2], dy: f64, shift: bool) -> bool {
    on() && with_state(|s| s.on_scroll(mouse, dy, shift)) == Some(true)
}

/// Whether a recipe covers the screen.
pub fn is_viewing() -> bool {
    with_state(|s| s.view.is_some()) == Some(true)
}

/// The recipe view is modal: it draws over everything, the screen's tooltips included.
pub fn screen_render_post(host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
    if !our_screen(event.screen) {
        return;
    }
    with_state(|s| if s.view.is_some() || s.press.as_ref().is_some_and(|p| p.dragging) { s.draw(host, &mut *event.draw, event.screen) });
}

pub fn screen_exclusion_areas(_host: &dyn ClientHost, event: &mut ScreenExclusionAreasEvent<'_>) {
    if !our_screen(event.screen) {
        return;
    }
    if let Ok(p) = PUBLISHED.try_lock() {
        event.areas.extend(p.iter().copied());
    }
}

pub fn screen_key_pressed_pre(host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
    if !our_screen(event.screen) {
        return Flow::Continue;
    }
    if with_state(|s| s.on_key(host, event.screen, event.key, event.modifiers)) == Some(true) { Flow::Cancel } else { Flow::Continue }
}

pub fn screen_char_typed_pre(_host: &dyn ClientHost, event: &mut ScreenCharTypedPreEvent<'_>) -> Flow {
    if !our_screen(event.screen) {
        return Flow::Continue;
    }
    let c = event.c;
    let other_box = event.field.is_some();
    let take = with_state(|s| {
        if !s.search_focused && other_box {
            // The screen's own text box has the focus: R and U type there.
            s.typing_elsewhere = true;
        }
        if s.search_focused {
            if !c.is_control() && s.search.chars().count() < 128 {
                s.search.push(c);
            }
            true
        } else {
            s.view.is_some()
        }
    });
    if take == Some(true) { Flow::Cancel } else { Flow::Continue }
}

pub fn screen_mouse_button_pressed_pre(host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
    if !our_screen(event.screen) {
        return Flow::Continue;
    }
    if with_state(|s| s.on_click(host, event.screen.mouse, event.button, event.modifiers)) == Some(true) { Flow::Cancel } else { Flow::Continue }
}

pub fn screen_mouse_button_released_pre(host: &dyn ClientHost, event: &mut ScreenMouseButtonReleasedPreEvent<'_>) -> Flow {
    if !our_screen(event.screen) {
        return Flow::Continue;
    }
    // Cancelled only when its press was ours (and so cancelled), as the SDK asks.
    if with_state(|s| s.on_release(host, event.screen.mouse, event.button)) == Some(true) { Flow::Cancel } else { Flow::Continue }
}

pub fn screen_mouse_dragged_pre(_host: &dyn ClientHost, event: &mut ScreenMouseDraggedPreEvent<'_>) -> Flow {
    if !our_screen(event.screen) {
        return Flow::Continue;
    }
    if with_state(|s| s.on_drag(event.screen.mouse)) == Some(true) { Flow::Cancel } else { Flow::Continue }
}

pub fn screen_mouse_scrolled_pre(_host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
    if !our_screen(event.screen) {
        return Flow::Continue;
    }
    let shift = _host.modifiers().shift();
    if with_state(|s| s.on_scroll(event.screen.mouse, event.scroll[1], shift)) == Some(true) { Flow::Cancel } else { Flow::Continue }
}

pub fn screen_closing(_host: &dyn ClientHost, _event: &mut ScreenClosingEvent<'_>) {
    with_state(|s| {
        s.close_view();
        s.leave_search();
        s.overlay = None;
        s.bookmark_overlay = None;
        s.hits.clear();
        s.published.clear();
        s.typing_elsewhere = false;
        s.press = None;
        s.pending = None;
    });
    if let Ok(mut p) = PUBLISHED.try_lock() {
        p.clear();
    }
}

pub fn client_resources_reloaded(_host: &mut dyn ClientHost, _event: &mut ClientResourcesReloadedEvent) {
    with_state(|s| { s.transfer_targets = None; s.target = None; s.sort_cache = None; s.models.clear(); });
}

pub fn recipes_received(_host: &mut dyn ClientHost, _event: &mut RecipesReceivedEvent<'_>) {
    // The server's recipes replace the window's: rebuild on next use.
    with_state(|s| {
        s.recipes = None;
        s.recipe_work.clear();
        s.pending = None;
        s.tags_filled = false;
        s.close_view();
    });
}

pub fn client_tick_post(host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
    if on() {
        client_tick(host);
    }
}

pub fn client_player_logging_out(_host: &mut dyn ClientHost, _event: &mut ClientPlayerLoggingOutEvent) {
    // Each world or server is asked again: permission is per server.
    with_state(|s| s.cheat = Cheat::Off);
}

pub fn item_tooltip(host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
    if !on() || !host.setting_bool("nombre_mod").unwrap_or(true) {
        return;
    }
    let name = mod_name_of(host, event.stack.item());
    event.lines.push((styled(name, "blue", true), u32::MAX));
}
