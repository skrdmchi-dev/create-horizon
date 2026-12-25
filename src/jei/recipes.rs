//! Recipe display model with no game calls: categories (JEI's `IRecipeCategory`, kept as an
//! internal trait so a plugin registry can be added later), the vanilla categories' layouts,
//! crafting-grid placement, ingredient cycling and the recipe view's navigation state.

use crate::jei::layout;

/// A decoration a category draws around its slots, in the recipe's own pixels.
#[derive(Clone, Debug, PartialEq)]
pub enum Deco {
    /// JEI's recipe arrow (22x16); `progress_ticks` animates it filling, when given.
    Arrow { x: f32, y: f32, progress_ticks: Option<u32> },
    /// The furnace flame (14x14), burning down when `animated`.
    Flame { x: f32, y: f32, animated: bool },
    /// The shapeless-recipe icon, drawn small at the recipe's top right.
    Shapeless { x: f32, y: f32 },
    /// A line of text: a translation key and its `%s` arguments, right-aligned when `right`.
    Label { x: f32, y: f32, key: &'static str, args: Vec<String>, right: bool },
    /// A translated text wrapped to `w` pixels (information pages).
    Paragraph { x: f32, y: f32, w: f32, key: String },
    /// A plain sign between slots (`+`).
    Sign { x: f32, y: f32, text: &'static str },
}

/// Where one slot of a recipe is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SlotPos {
    pub x: f32,
    pub y: f32,
    /// The big output frame (26x26) instead of an 18x18 slot.
    pub big: bool,
}

const fn slot(x: f32, y: f32) -> SlotPos {
    SlotPos { x, y, big: false }
}
const fn big(x: f32, y: f32) -> SlotPos {
    SlotPos { x, y, big: true }
}

/// What a category needs to know about one recipe to lay it out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Shape {
    pub inputs: usize,
    pub outputs: usize,
    pub shapeless: bool,
    pub cooking_ticks: Option<u32>,
    pub experience: Option<f32>,
    /// Free number a category reads (fuel: burn ticks; composting: chance in percent).
    pub value: Option<f32>,
    /// A translation key a category shows (information pages).
    pub text: Option<String>,
}

/// A laid-out recipe: positions for `inputs[i]` and `outputs[i]`, plus decorations.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Layout {
    pub inputs: Vec<SlotPos>,
    pub outputs: Vec<SlotPos>,
    pub decos: Vec<Deco>,
}

/// A recipe category, as JEI's `IRecipeCategory`. Object-safe so a later plugin API can
/// register its own in [`Registry`].
pub trait Category: Send + Sync {
    /// Stable id (`minecraft:crafting`, `jei_horizon:fuel`).
    fn uid(&self) -> &'static str;
    /// The title's translation key.
    fn title_key(&self) -> &'static str;
    /// The item whose icon is the category's tab.
    fn icon(&self) -> &'static str;
    /// The blocks/items that do this kind of recipe (JEI's catalysts): a lookup of their
    /// uses lists the whole category.
    fn catalysts(&self) -> &'static [&'static str];
    /// A second item, drawn small over the tab's icon (Create's `DoubleItemIcon`).
    fn small_icon(&self) -> Option<&'static str> {
        None
    }
    /// The translation key the catalysts are named by here, when not their own.
    fn catalyst_name(&self) -> Option<&'static str> {
        None
    }
    /// The recipe's size in GUI pixels.
    fn size(&self) -> (f32, f32);
    /// Where a recipe of this shape's slots and decorations go.
    fn layout(&self, shape: &Shape) -> Layout;
}

/// The registered categories, in tab order.
#[derive(Default)]
pub struct Registry {
    cats: Vec<Box<dyn Category>>,
}

impl Registry {
    /// The vanilla categories JEI ships, in JEI's order.
    pub fn vanilla() -> Self {
        let mut r = Self::default();
        r.register(Box::new(Crafting));
        for c in COOKING {
            r.register(Box::new(c));
        }
        r.register(Box::new(Stonecutting));
        r.register(Box::new(Smithing));
        r.register(Box::new(Fuel));
        r.register(Box::new(Composting));
        r.register(Box::new(Anvil));
        r.register(Box::new(Information));
        r.register(Box::new(ItemTags));
        crate::jei::create::register(&mut r);
        r
    }
    /// Adds a category (a later plugin API's entry point). A uid already present is replaced.
    pub fn register(&mut self, cat: Box<dyn Category>) {
        if let Some(i) = self.index(cat.uid()) {
            self.cats[i] = cat;
        } else {
            self.cats.push(cat);
        }
    }
    pub fn index(&self, uid: &str) -> Option<usize> {
        self.cats.iter().position(|c| c.uid() == uid)
    }
    pub fn get(&self, i: usize) -> &dyn Category {
        self.cats[i].as_ref()
    }
    pub fn len(&self) -> usize {
        self.cats.len()
    }
    #[allow(dead_code)]
    pub fn is_empty(&self) -> bool {
        self.cats.is_empty()
    }
    /// The categories `item` is a catalyst of.
    pub fn catalyst_of(&self, item: &str) -> Vec<usize> {
        (0..self.cats.len())
            .filter(|&i| self.cats[i].catalysts().contains(&item))
            .collect()
    }
}

// ---------------------------------------------------------------- crafting grid placement

/// For a shaped recipe's `pattern` rows, the 3x3 grid cell (0..9, row-major) of each
/// ingredient as the game lists them: the pattern's non-space cells in reading order.
pub fn shaped_cells(pattern: &[String]) -> Vec<usize> {
    let mut out = Vec::new();
    for (r, row) in pattern.iter().enumerate().take(3) {
        for (c, ch) in row.chars().enumerate().take(3) {
            if ch != ' ' {
                out.push(r * 3 + c);
            }
        }
    }
    out
}

/// For a shapeless recipe of `n` ingredients, the grid cells JEI uses: a 1x1, 2x2 or 3x3
/// block in the top-left, filled in reading order.
pub fn shapeless_cells(n: usize) -> Vec<usize> {
    let w = if n > 4 { 3 } else if n > 1 { 2 } else { 1 };
    (0..n.min(9)).map(|i| (i / w) * 3 + i % w).collect()
}

// ---------------------------------------------------------------- cycling

/// JEI cycles an ingredient's alternatives once a second.
pub const CYCLE_MS: u64 = 1000;

/// Which of `len` alternatives shows at `millis` (all slots turn together, as JEI's do).
pub fn cycle_index(len: usize, millis: u64) -> usize {
    if len == 0 {
        return 0;
    }
    ((millis / CYCLE_MS) % len as u64) as usize
}

// ---------------------------------------------------------------- the vanilla categories

struct Crafting;
impl Category for Crafting {
    fn uid(&self) -> &'static str {
        "minecraft:crafting"
    }
    fn title_key(&self) -> &'static str {
        "jei_horizon.category.crafting"
    }
    fn icon(&self) -> &'static str {
        "minecraft:crafting_table"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &["minecraft:crafting_table", "minecraft:crafter"]
    }
    fn size(&self) -> (f32, f32) {
        (116.0, 54.0)
    }
    /// The 9 inputs are the grid's cells (an empty cell has no items); one output.
    fn layout(&self, shape: &Shape) -> Layout {
        let inputs = (0..9).map(|i| slot((i % 3) as f32 * 18.0, (i / 3) as f32 * 18.0)).collect();
        let mut decos = vec![Deco::Arrow { x: 60.0, y: 18.0, progress_ticks: None }];
        if shape.shapeless {
            decos.push(Deco::Shapeless { x: 99.0, y: 0.0 });
        }
        Layout { inputs, outputs: vec![big(90.0, 14.0)], decos }
    }
}

/// Furnace-like categories: one input, a flame, an animated arrow, one output.
#[derive(Clone, Copy)]
struct Cooking {
    uid: &'static str,
    title: &'static str,
    icon: &'static str,
    catalysts: &'static [&'static str],
    /// Campfires have no fuel and draw a lit flame.
    campfire: bool,
}

const COOKING: [Cooking; 4] = [
    Cooking { uid: "minecraft:smelting", title: "jei_horizon.category.smelting", icon: "minecraft:furnace", catalysts: &["minecraft:furnace"], campfire: false },
    Cooking { uid: "minecraft:blasting", title: "jei_horizon.category.blasting", icon: "minecraft:blast_furnace", catalysts: &["minecraft:blast_furnace"], campfire: false },
    Cooking { uid: "minecraft:smoking", title: "jei_horizon.category.smoking", icon: "minecraft:smoker", catalysts: &["minecraft:smoker"], campfire: false },
    Cooking {
        uid: "minecraft:campfire_cooking",
        title: "jei_horizon.category.campfire",
        icon: "minecraft:campfire",
        catalysts: &["minecraft:campfire", "minecraft:soul_campfire"],
        campfire: true,
    },
];

impl Category for Cooking {
    fn uid(&self) -> &'static str {
        self.uid
    }
    fn title_key(&self) -> &'static str {
        self.title
    }
    fn icon(&self) -> &'static str {
        self.icon
    }
    fn catalysts(&self) -> &'static [&'static str] {
        self.catalysts
    }
    fn size(&self) -> (f32, f32) {
        (82.0, 54.0)
    }
    fn layout(&self, shape: &Shape) -> Layout {
        let mut decos = vec![
            Deco::Flame { x: 1.0, y: 20.0, animated: !self.campfire },
            Deco::Arrow { x: 24.0, y: 18.0, progress_ticks: shape.cooking_ticks.or(Some(200)) },
        ];
        if let Some(xp) = shape.experience
            && xp > 0.0
        {
            decos.push(Deco::Label { x: 82.0, y: 0.0, key: "jei_horizon.cooking.experience", args: vec![fmt_num(xp)], right: true });
        }
        if let Some(t) = shape.cooking_ticks {
            decos.push(Deco::Label { x: 82.0, y: 45.0, key: "jei_horizon.cooking.time", args: vec![fmt_num(t as f32 / 20.0)], right: true });
        }
        Layout { inputs: vec![slot(0.0, 0.0)], outputs: vec![big(56.0, 14.0)], decos }
    }
}

struct Stonecutting;
impl Category for Stonecutting {
    fn uid(&self) -> &'static str {
        "minecraft:stonecutting"
    }
    fn title_key(&self) -> &'static str {
        "jei_horizon.category.stonecutting"
    }
    fn icon(&self) -> &'static str {
        "minecraft:stonecutter"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &["minecraft:stonecutter"]
    }
    fn size(&self) -> (f32, f32) {
        (82.0, 26.0)
    }
    fn layout(&self, _: &Shape) -> Layout {
        Layout {
            inputs: vec![slot(0.0, 4.0)],
            outputs: vec![big(56.0, 0.0)],
            decos: vec![Deco::Arrow { x: 25.0, y: 5.0, progress_ticks: None }],
        }
    }
}

struct Smithing;
impl Category for Smithing {
    fn uid(&self) -> &'static str {
        "minecraft:smithing"
    }
    fn title_key(&self) -> &'static str {
        "jei_horizon.category.smithing"
    }
    fn icon(&self) -> &'static str {
        "minecraft:smithing_table"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &["minecraft:smithing_table"]
    }
    fn size(&self) -> (f32, f32) {
        (116.0, 26.0)
    }
    /// Inputs: template, base, addition.
    fn layout(&self, _: &Shape) -> Layout {
        Layout {
            inputs: vec![slot(0.0, 4.0), slot(18.0, 4.0), slot(36.0, 4.0)],
            outputs: vec![big(90.0, 0.0)],
            decos: vec![Deco::Arrow { x: 61.0, y: 5.0, progress_ticks: None }],
        }
    }
}

struct Fuel;
impl Category for Fuel {
    fn uid(&self) -> &'static str {
        "jei_horizon:fuel"
    }
    fn title_key(&self) -> &'static str {
        "jei_horizon.category.fuel"
    }
    fn icon(&self) -> &'static str {
        "minecraft:coal"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &["minecraft:furnace", "minecraft:smoker", "minecraft:blast_furnace"]
    }
    fn size(&self) -> (f32, f32) {
        (150.0, 36.0)
    }
    /// One input; `value` is the burn time in ticks.
    fn layout(&self, shape: &Shape) -> Layout {
        let ticks = shape.value.unwrap_or(0.0);
        let smelts = ticks / 200.0;
        let (key, args) = if (smelts - 1.0).abs() < 1e-3 {
            ("jei_horizon.fuel.smelts_one", vec![])
        } else {
            ("jei_horizon.fuel.smelts", vec![fmt_num(smelts)])
        };
        Layout {
            inputs: vec![slot(0.0, 18.0)],
            outputs: vec![],
            decos: vec![
                Deco::Flame { x: 2.0, y: 1.0, animated: true },
                Deco::Label { x: 24.0, y: 23.0, key, args, right: false },
            ],
        }
    }
}

struct Composting;
impl Category for Composting {
    fn uid(&self) -> &'static str {
        "jei_horizon:composting"
    }
    fn title_key(&self) -> &'static str {
        "jei_horizon.category.composting"
    }
    fn icon(&self) -> &'static str {
        "minecraft:composter"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &["minecraft:composter"]
    }
    fn size(&self) -> (f32, f32) {
        (150.0, 18.0)
    }
    /// One input; `value` is the chance in percent.
    fn layout(&self, shape: &Shape) -> Layout {
        let pct = shape.value.unwrap_or(0.0);
        Layout {
            inputs: vec![slot(0.0, 0.0)],
            outputs: vec![],
            decos: vec![Deco::Label { x: 24.0, y: 5.0, key: "jei_horizon.composting.chance", args: vec![fmt_num(pct)], right: false }],
        }
    }
}

/// JEI's anvil category: two inputs (the item, the material or second item) and the result.
struct Anvil;
impl Category for Anvil {
    fn uid(&self) -> &'static str {
        "minecraft:anvil"
    }
    fn title_key(&self) -> &'static str {
        "jei_horizon.category.anvil"
    }
    fn icon(&self) -> &'static str {
        "minecraft:anvil"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &["minecraft:anvil", "minecraft:chipped_anvil", "minecraft:damaged_anvil"]
    }
    fn size(&self) -> (f32, f32) {
        (125.0, 38.0)
    }
    fn layout(&self, shape: &Shape) -> Layout {
        let mut decos = vec![Deco::Sign { x: 27.0, y: 9.0, text: "+" }, Deco::Arrow { x: 66.0, y: 5.0, progress_ticks: None }];
        if let Some(cost) = shape.value {
            decos.push(Deco::Label { x: 125.0, y: 30.0, key: "jei_horizon.anvil.cost", args: vec![fmt_num(cost)], right: true });
        }
        Layout { inputs: vec![slot(0.0, 4.0), slot(42.0, 4.0)], outputs: vec![big(99.0, 0.0)], decos }
    }
}

/// JEI's information pages: the item, then a translated text about it.
struct Information;
impl Category for Information {
    fn uid(&self) -> &'static str {
        "jei_horizon:information"
    }
    fn title_key(&self) -> &'static str {
        "jei_horizon.category.information"
    }
    fn icon(&self) -> &'static str {
        "minecraft:book"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &[]
    }
    fn size(&self) -> (f32, f32) {
        (160.0, 118.0)
    }
    /// The item is the recipe's one output (so R and U both find it); `text` is its page.
    fn layout(&self, shape: &Shape) -> Layout {
        let decos = match &shape.text {
            Some(k) => vec![Deco::Paragraph { x: 0.0, y: 24.0, w: 160.0, key: k.clone() }],
            None => vec![],
        };
        Layout { inputs: vec![], outputs: vec![slot(71.0, 0.0)], decos }
    }
}

/// 0.4.1: JEI's "Item Tags" pages (`TagInfoRecipeCategory`, 142x110): one page per item tag,
/// its name and id on top and its items in a 7x5 grid that scrolls. Drawn by the recipe screen
/// itself (`State::draw_tag_page`); every item is an (invisible) input, so U finds its tags.
pub const TAG_ITEMS: &str = "jei_horizon:item_tags";
pub const TAG_COLUMNS: usize = 7;
pub const TAG_ROWS: usize = 5;

struct ItemTags;
impl Category for ItemTags {
    fn uid(&self) -> &'static str {
        TAG_ITEMS
    }
    fn title_key(&self) -> &'static str {
        "gui.jei.category.tagInformation.item"
    }
    fn icon(&self) -> &'static str {
        "minecraft:name_tag"
    }
    fn catalysts(&self) -> &'static [&'static str] {
        &[]
    }
    fn size(&self) -> (f32, f32) {
        (142.0, 110.0)
    }
    fn layout(&self, _shape: &Shape) -> Layout {
        Layout { inputs: vec![], outputs: vec![], decos: vec![] }
    }
}

/// Splits `text` into lines no wider than `w`, by words, measuring with `width`
/// (a word wider than a line gets a line of its own). Newlines in the text are kept.
pub fn wrap(text: &str, w: f32, width: impl Fn(&str) -> f32) -> Vec<String> {
    let mut out = Vec::new();
    for para in text.split('\n') {
        let mut line = String::new();
        for word in para.split_whitespace() {
            let candidate = if line.is_empty() { word.to_string() } else { format!("{line} {word}") };
            if !line.is_empty() && width(&candidate) > w {
                out.push(std::mem::take(&mut line));
                line = word.to_string();
            } else {
                line = candidate;
            }
        }
        out.push(line);
    }
    out
}

/// A number as JEI prints it: no trailing `.0`, at most two decimals.
pub fn fmt_num(v: f32) -> String {
    let s = format!("{:.2}", v);
    let s = s.trim_end_matches('0').trim_end_matches('.');
    s.to_string()
}

// ---------------------------------------------------------------- recipe view navigation

/// Whether a lookup lists what makes the item (R) or what it is used in (U).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Recipes,
    Uses,
}

/// One lookup the view shows: its subject, and per category the matching recipes.
#[derive(Clone, Debug, PartialEq)]
pub struct Lookup<K> {
    pub subject: K,
    pub mode: Mode,
    /// (category index in the registry, recipe indices), only categories with recipes.
    pub groups: Vec<(usize, Vec<usize>)>,
    pub tab: usize,
    pub page: usize,
}

/// The recipe view: a stack of lookups, Backspace going back one.
#[derive(Clone, Debug, PartialEq)]
pub struct View<K> {
    pub history: Vec<Lookup<K>>,
    /// 0.4.1: lookups gone back from (JEI's `NavigationHistory` forward stack).
    pub forward: Vec<Lookup<K>>,
}

impl<K: Clone + PartialEq> View<K> {
    /// Opens a lookup on top of the current one (a lookup with nothing found opens nothing).
    pub fn open(current: Option<View<K>>, lookup: Lookup<K>) -> Option<View<K>> {
        if lookup.groups.is_empty() {
            return current;
        }
        let mut view = current.unwrap_or(View { history: Vec::new(), forward: Vec::new() });
        if view.history.last().is_some_and(|l| l.subject == lookup.subject && l.mode == lookup.mode) {
            return Some(view);
        }
        view.history.push(lookup);
        // A new lookup, as JEI's `record`: what was gone back from is forgotten.
        view.forward.clear();
        Some(view)
    }
    /// Goes back one lookup; None closes the view.
    pub fn back(mut self) -> Option<View<K>> {
        if let Some(top) = self.history.pop() {
            self.forward.push(top);
        }
        if self.history.is_empty() { None } else { Some(self) }
    }
    /// 0.4.1: whether there is a lookup to go back to (the view stays open).
    pub fn can_go_back(&self) -> bool {
        self.history.len() > 1
    }
    /// 0.4.1: JEI's "Next Recipe": the lookup last gone back from, if any.
    pub fn go_forward(&mut self) -> bool {
        match self.forward.pop() {
            Some(l) => {
                self.history.push(l);
                true
            }
            None => false,
        }
    }
    pub fn top(&self) -> &Lookup<K> {
        self.history.last().expect("a view has a lookup")
    }
    pub fn top_mut(&mut self) -> &mut Lookup<K> {
        self.history.last_mut().expect("a view has a lookup")
    }
}

impl<K> Lookup<K> {
    /// Moves to another tab, wrapping, back to its first page.
    pub fn step_tab(&mut self, delta: isize) {
        self.tab = layout::step_page(self.tab, delta, self.groups.len());
        self.page = 0;
    }
    pub fn select_tab(&mut self, tab: usize) {
        if tab < self.groups.len() {
            self.tab = tab;
            self.page = 0;
        }
    }
    /// Moves a page within the tab, wrapping, at `per_page` recipes a page.
    pub fn step_page(&mut self, delta: isize, per_page: usize) {
        let pages = layout::page_count(self.groups[self.tab].1.len(), per_page);
        self.page = layout::step_page(self.page, delta, pages);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaped_patterns_land_on_their_cells() {
        let p = |rows: &[&str]| shaped_cells(&rows.iter().map(|s| s.to_string()).collect::<Vec<_>>());
        // A pickaxe: "XXX", " # ", " # " → top row, then the middle column.
        assert_eq!(p(&["XXX", " # ", " # "]), vec![0, 1, 2, 4, 7]);
        // A 2x2 crafting table pattern stays in the top-left.
        assert_eq!(p(&["##", "##"]), vec![0, 1, 3, 4]);
        // A stick: one column of two.
        assert_eq!(p(&["#", "#"]), vec![0, 3]);
    }

    #[test]
    fn shapeless_uses_jei_block_sizes() {
        assert_eq!(shapeless_cells(1), vec![0]);
        assert_eq!(shapeless_cells(3), vec![0, 1, 3]);
        assert_eq!(shapeless_cells(4), vec![0, 1, 3, 4]);
        assert_eq!(shapeless_cells(5), vec![0, 1, 2, 3, 4]);
        assert_eq!(shapeless_cells(9).last(), Some(&8));
    }

    #[test]
    fn ingredients_cycle_once_a_second() {
        assert_eq!(cycle_index(3, 0), 0);
        assert_eq!(cycle_index(3, 999), 0);
        assert_eq!(cycle_index(3, 1000), 1);
        assert_eq!(cycle_index(3, 2500), 2);
        assert_eq!(cycle_index(3, 3000), 0);
        assert_eq!(cycle_index(1, 123_456), 0);
        assert_eq!(cycle_index(0, 5000), 0);
    }

    #[test]
    fn registry_orders_and_finds_catalysts() {
        let r = Registry::vanilla();
        assert_eq!(r.get(0).uid(), "minecraft:crafting");
        assert_eq!(r.len(), 35, "Create's 23 after the vanilla categories plus Information and Item Tags (no brewing since 0.4.8)");
        assert_eq!(r.get(9).uid(), "minecraft:anvil");
        assert!(r.catalyst_of("minecraft:chipped_anvil").contains(&9));
        assert!(r.catalyst_of("minecraft:brewing_stand").is_empty());
        let furnace: Vec<&str> = r.catalyst_of("minecraft:furnace").into_iter().map(|i| r.get(i).uid()).collect();
        assert_eq!(furnace, vec!["minecraft:smelting", "jei_horizon:fuel"]);
        assert!(r.catalyst_of("minecraft:dirt").is_empty());
        // Every layout fits inside its category's size and the recipe view's body.
        for i in 0..r.len() {
            let c = r.get(i);
            let (w, h) = c.size();
            assert!(w <= super::super::recipe_gui::MIN_WIDTH - 12.0, "{} too wide", c.uid());
            let l = c.layout(&Shape { inputs: 9, outputs: 1, shapeless: true, cooking_ticks: Some(200), experience: Some(0.1), value: Some(1600.0), text: Some("k".into()) });
            for s in l.inputs.iter().chain(&l.outputs) {
                let side = if s.big { 26.0 } else { 18.0 };
                assert!(s.x + side <= w + 0.01 && s.y + side <= h + 0.01, "{} slot outside", c.uid());
            }
        }
    }

    #[test]
    fn text_wraps_by_words() {
        // Every character 6 pixels wide.
        let w = |s: &str| s.chars().count() as f32 * 6.0;
        assert_eq!(wrap("one two three four", 60.0, w), vec!["one two", "three four"]);
        assert_eq!(wrap("a\nb c", 60.0, w), vec!["a", "b c"]);
        assert_eq!(wrap("unbreakablewordhere x", 30.0, w), vec!["unbreakablewordhere", "x"]);
        assert_eq!(wrap("", 30.0, w), vec![""]);
    }

    #[test]
    fn numbers_print_like_jei() {
        assert_eq!(fmt_num(10.0), "10");
        assert_eq!(fmt_num(0.35), "0.35");
        assert_eq!(fmt_num(1.5), "1.5");
        assert_eq!(fmt_num(8.0), "8");
    }

    #[test]
    fn view_history_tabs_and_pages() {
        let look = |s: u32, n: usize| Lookup { subject: s, mode: Mode::Recipes, groups: vec![(0, (0..n).collect()), (3, vec![9])], tab: 0, page: 0 };
        assert_eq!(View::open(None, Lookup { groups: vec![], ..look(1, 1) }), None, "nothing found opens nothing");
        let v = View::open(None, look(1, 5)).unwrap();
        let mut v = View::open(Some(v), look(2, 5)).unwrap();
        assert_eq!(v.history.len(), 2);
        let again = View::open(Some(v.clone()), look(2, 5)).unwrap();
        assert_eq!(again.history.len(), 2, "same lookup twice is not stacked");
        let top = v.top_mut();
        top.step_page(1, 2);
        assert_eq!(top.page, 1);
        top.step_page(2, 2);
        assert_eq!(top.page, 0, "5 recipes at 2 a page is 3 pages, wrapping");
        top.step_page(-1, 2);
        assert_eq!(top.page, 2);
        top.step_tab(1);
        assert_eq!((top.tab, top.page), (1, 0));
        top.step_tab(1);
        assert_eq!(top.tab, 0, "tabs wrap");
        let v = v.back().unwrap();
        assert_eq!(v.top().subject, 1);
        assert_eq!(v.back(), None);
    }
}
