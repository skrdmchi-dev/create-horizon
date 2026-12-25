//! The ingredient list's search: JEI's query language, parsed and matched with no game calls.
//!
//! A query is groups separated by `|` (any group may match); a group is terms separated by
//! spaces (every term must match). A term may be quoted (`"oak log"`), negated with a leading
//! `-`, and carry one of JEI's prefixes:
//!
//! | prefix | searches |
//! |---|---|
//! | none | the item's name |
//! | `@` | the mod: its id (`minecraft`) or its display name |
//! | `$` | the tooltip lines (JEI's prefix) |
//! | `#` | the item's tags (`#logs`, `#minecraft:planks`) (JEI's prefix) |
//! | `&` | the item's id (`&minecraft:oak_log`) |
//! | `%` | the creative tab (approximated: see `creative_tab`) |
//! | `^` | a colour in the item's id (`^red`, `^rojo`) |
//!
//! Matching is case-insensitive and by substring, as JEI's default search mode is.

/// What one term searches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Field {
    /// The display name.
    Name,
    /// `@`: mod id or mod name.
    Mod,
    /// `$`: tooltip text.
    Tooltip,
    /// `#`: tag names.
    Tag,
    /// `&`: the registry id.
    Id,
    /// `%`: the creative tab.
    CreativeTab,
    /// `^`: the colour.
    Color,
}

/// One term of a group.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Term {
    pub field: Field,
    /// Lower-cased text to find.
    pub text: String,
    /// `-term`: the item must NOT match.
    pub negate: bool,
}

/// JEI's `SearchMode` for one prefix: needs the prefix, also searched by plain words, or off.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SearchMode {
    #[default]
    RequirePrefix,
    Enabled,
    Disabled,
}

impl SearchMode {
    /// From a choice setting's index (JEI's order: ENABLED, REQUIRE_PREFIX, DISABLED).
    pub fn from_choice(c: Option<u32>, default: SearchMode) -> SearchMode {
        match c {
            Some(0) => SearchMode::Enabled,
            Some(1) => SearchMode::RequirePrefix,
            Some(2) => SearchMode::Disabled,
            _ => default,
        }
    }
}

/// The search mode of each prefix (JEI's `IngredientFilterConfig`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Modes {
    pub mod_name: SearchMode,
    pub tag: SearchMode,
    pub tooltip: SearchMode,
    pub color: SearchMode,
    pub id: SearchMode,
    pub tab: SearchMode,
}

impl Default for Modes {
    /// JEI 26.3's defaults: @ and # need the prefix, tooltips are searched by plain words too,
    /// colours, ids and creative tabs are off.
    fn default() -> Self {
        Self {
            mod_name: SearchMode::RequirePrefix,
            tag: SearchMode::RequirePrefix,
            tooltip: SearchMode::Enabled,
            color: SearchMode::Disabled,
            id: SearchMode::Disabled,
            tab: SearchMode::Disabled,
        }
    }
}

impl Modes {
    /// Every prefix working and none searched by plain words.
    pub fn all_prefix() -> Self {
        let r = SearchMode::RequirePrefix;
        Self { mod_name: r, tag: r, tooltip: r, color: r, id: r, tab: r }
    }

    pub fn of(&self, field: Field) -> SearchMode {
        match field {
            Field::Name => SearchMode::Enabled,
            Field::Mod => self.mod_name,
            Field::Tooltip => self.tooltip,
            Field::Tag => self.tag,
            Field::Id => self.id,
            Field::CreativeTab => self.tab,
            Field::Color => self.color,
        }
    }
}

const PREFIXED: [Field; 6] = [Field::Mod, Field::Tooltip, Field::Tag, Field::Id, Field::CreativeTab, Field::Color];

/// A parsed query: any group matches when all its terms do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub groups: Vec<Vec<Term>>,
    pub modes: Modes,
}

impl Default for Query {
    fn default() -> Self {
        Self { groups: Vec::new(), modes: Modes::all_prefix() }
    }
}

impl Query {
    /// True when the query filters nothing.
    pub fn is_empty(&self) -> bool {
        self.groups.iter().all(Vec::is_empty)
    }

    /// Whether any term needs this field (so the caller computes it only when asked).
    pub fn uses(&self, field: Field) -> bool {
        self.groups.iter().flatten().any(|t| t.field == field || (t.field == Field::Name && field != Field::Name && self.modes.of(field) == SearchMode::Enabled))
    }
}

/// What the matcher reads about one item. Tooltip and tags are asked only when a term needs them.
pub trait Searchable {
    fn name(&self) -> &str;
    fn id(&self) -> &str;
    fn mod_id(&self) -> &str;
    fn mod_name(&self) -> &str;
    fn tooltip(&self) -> &str;
    fn tags(&self) -> &[String];
    /// The creative tab's key (`building_blocks`), filled when a `%` term needs it.
    fn creative_tab(&self) -> &str {
        ""
    }
}

/// Parses `input` into a query. Never fails: a stray quote runs to the end, a bare prefix
/// (`@`) is dropped.
pub fn parse(input: &str) -> Query {
    parse_with(input, Modes::all_prefix())
}

/// `parse` with JEI's search modes: a prefix whose mode is off is searched as plain text.
pub fn parse_with(input: &str, modes: Modes) -> Query {
    let mut groups = Vec::new();
    for group_text in split_outside_quotes(input, '|') {
        let mut terms = Vec::new();
        for token in tokens(&group_text) {
            if let Some(mut term) = parse_term(&token) {
                if term.field != Field::Name && modes.of(term.field) == SearchMode::Disabled {
                    term.field = Field::Name;
                    term.text = token.trim_start_matches('-').trim_matches('"').to_lowercase();
                }
                terms.push(term);
            }
        }
        if !terms.is_empty() {
            groups.push(terms);
        }
    }
    Query { groups, modes }
}

fn parse_term(token: &str) -> Option<Term> {
    let mut rest = token;
    let mut negate = false;
    if let Some(r) = rest.strip_prefix('-') {
        // A lone `-` (half-typed) filters nothing.
        if r.is_empty() {
            return None;
        }
        negate = true;
        rest = r;
    }
    let (field, rest) = match rest.chars().next()? {
        '@' => (Field::Mod, &rest[1..]),
        '$' => (Field::Tooltip, &rest[1..]),
        '#' => (Field::Tag, &rest[1..]),
        '&' => (Field::Id, &rest[1..]),
        '%' => (Field::CreativeTab, &rest[1..]),
        '^' => (Field::Color, &rest[1..]),
        _ => (Field::Name, rest),
    };
    let text = rest.trim_matches('"').to_lowercase();
    if text.is_empty() {
        return None;
    }
    Some(Term { field, text, negate })
}

/// Splits on `sep` where it is not inside double quotes.
fn split_outside_quotes(input: &str, sep: char) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in input.chars() {
        if c == '"' {
            quoted = !quoted;
            cur.push(c);
        } else if c == sep && !quoted {
            out.push(std::mem::take(&mut cur));
        } else {
            cur.push(c);
        }
    }
    out.push(cur);
    out
}

/// Whitespace-separated tokens, a quoted run kept whole (with its prefix: `@"my mod"`).
fn tokens(input: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    for c in input.chars() {
        if c == '"' {
            quoted = !quoted;
        } else if c.is_whitespace() && !quoted {
            if !cur.is_empty() {
                out.push(std::mem::take(&mut cur));
            }
        } else {
            cur.push(c);
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}

fn squash(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect::<String>().to_lowercase()
}

/// Whether one term (ignoring its negation) holds for `item`.
fn term_hits(term: &Term, item: &dyn Searchable, modes: &Modes) -> bool {
    let t = term.text.as_str();
    match term.field {
        Field::Name => {
            item.name().to_lowercase().contains(t)
                || PREFIXED.iter().any(|&f| modes.of(f) == SearchMode::Enabled && field_hits(f, t, item))
        }
        f => field_hits(f, t, item),
    }
}

fn field_hits(field: Field, t: &str, item: &dyn Searchable) -> bool {
    match field {
        Field::Name => item.name().to_lowercase().contains(t),
        Field::Id => item.id().to_lowercase().contains(t),
        Field::Mod => {
            let squashed = squash(t);
            item.mod_id().to_lowercase().contains(t) || squash(item.mod_name()).contains(&squashed)
        }
        Field::Tooltip => item.tooltip().to_lowercase().contains(t),
        Field::Tag => item.tags().iter().any(|tag| {
            let tag = tag.to_lowercase();
            // `#logs` finds `minecraft:logs`; `#minecraft:logs` the exact namespace too.
            tag.contains(t)
        }),
        Field::CreativeTab => {
            let key = item.creative_tab();
            !key.is_empty() && TAB_NAMES.iter().filter(|(k, ..)| *k == key).any(|(k, en, es)| k.contains(t) || squash(en).contains(&squash(t)) || squash(es).contains(&squash(t)))
        }
        Field::Color => colors_of(item.id()).iter().any(|(en, es)| en.starts_with(t) || es.starts_with(t)),
    }
}

/// How many searches the history keeps.
pub const HISTORY_MAX: usize = 50;

/// Keeps `query` at the end of the search history (Enter or leaving the box), without
/// repeating it and dropping the oldest past `HISTORY_MAX`.
pub fn remember(history: &mut Vec<String>, query: &str) {
    let q = query.trim();
    if q.is_empty() {
        return;
    }
    history.retain(|h| h != q);
    history.push(q.to_string());
    if history.len() > HISTORY_MAX {
        history.remove(0);
    }
}

/// Up (`older`) or down through the history from `pos` (None: the box's own text). Returns the
/// new position; None again past the newest, where the box empties.
pub fn history_step(len: usize, pos: Option<usize>, older: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    match (pos, older) {
        (None, true) => Some(len - 1),
        (None, false) => None,
        (Some(p), true) => Some(p.saturating_sub(1)),
        (Some(p), false) if p + 1 < len => Some(p + 1),
        (Some(_), false) => None,
    }
}

/// Vanilla's 16 dye colours, English and Spanish, as they appear in ids.
pub const COLORS: [(&str, &str); 16] = [
    ("white", "blanco"), ("orange", "naranja"), ("magenta", "magenta"), ("light_blue", "celeste"), ("yellow", "amarillo"),
    ("lime", "lima"), ("pink", "rosa"), ("gray", "gris"), ("light_gray", "gris claro"), ("cyan", "cian"),
    ("purple", "morado"), ("blue", "azul"), ("brown", "marrón"), ("green", "verde"), ("red", "rojo"), ("black", "negro"),
];

/// The colours named in an item id (`minecraft:red_wool` → red). JEI reads colours from the
/// texture; the SDK gives no pixels, so the id's colour word stands in for it.
pub fn colors_of(id: &str) -> Vec<(&'static str, &'static str)> {
    let path = id.split(':').nth(1).unwrap_or(id);
    let words: Vec<&str> = path.split('_').collect();
    let mut out = Vec::new();
    for (en, es) in COLORS {
        let parts: Vec<&str> = en.split('_').collect();
        let hit = words.windows(parts.len()).any(|w| w == parts.as_slice());
        // "light_blue" is not also "blue"; "light_gray" not also "gray".
        let shadowed = parts.len() == 1 && words.windows(2).any(|w| w[0] == "light" && w[1] == en);
        if hit && !shadowed {
            out.push((en, es));
        }
    }
    out
}

/// The creative tabs: key, English and Spanish names.
pub const TAB_NAMES: [(&str, &str, &str); 9] = [
    ("building_blocks", "Building Blocks", "Bloques de construcción"),
    ("colored_blocks", "Colored Blocks", "Bloques de colores"),
    ("natural_blocks", "Natural Blocks", "Bloques naturales"),
    ("redstone_blocks", "Redstone Blocks", "Bloques de redstone"),
    ("tools_and_utilities", "Tools & Utilities", "Herramientas y utilidades"),
    ("combat", "Combat", "Combate"),
    ("food_and_drinks", "Food & Drinks", "Comida y bebida"),
    ("ingredients", "Ingredients", "Ingredientes"),
    ("spawn_eggs", "Spawn Eggs", "Huevos de generación"),
];

/// What the game tells about an item, for `creative_tab`.
#[derive(Clone, Copy, Debug, Default)]
pub struct TabHints {
    pub food: bool,
    pub tool: bool,
    pub weapon: bool,
    pub equippable: bool,
    pub block: bool,
}

const REDSTONE: &[&str] = &[
    "redstone", "repeater", "comparator", "piston", "observer", "hopper", "dropper", "dispenser", "lever", "button",
    "pressure_plate", "rail", "tnt", "daylight_detector", "target", "sculk_sensor", "tripwire", "lectern", "note_block",
    "crafter", "lightning_rod", "trapped_chest", "redstone_lamp", "detector", "minecart", "slime_block", "honey_block",
];
const NATURAL: &[&str] = &[
    "log", "leaves", "sapling", "dirt", "grass", "sand", "gravel", "ore", "flower", "mushroom", "seeds", "coral", "moss",
    "vine", "fern", "netherrack", "end_stone", "ice", "snow", "clay", "mud", "stem", "roots", "nylium", "tulip", "orchid",
    "dandelion", "poppy", "bush", "cactus", "kelp", "dripstone", "amethyst", "sculk", "egg",
];

/// The vanilla creative tab an item is most likely in. The SDK lists no tab contents, so this is
/// worked out from the item's components and id: spawn eggs, food, combat (weapons and worn
/// items), tools, redstone, coloured and natural blocks, other blocks, then ingredients.
pub fn creative_tab(id: &str, h: &TabHints) -> &'static str {
    let path = id.split(':').nth(1).unwrap_or(id);
    let has = |words: &[&str]| words.iter().any(|w| path.split('_').collect::<Vec<_>>().windows(w.split('_').count()).any(|x| x.join("_") == *w));
    if path.ends_with("spawn_egg") {
        "spawn_eggs"
    } else if h.food {
        "food_and_drinks"
    } else if h.weapon || (h.equippable && !h.block) || path.ends_with("arrow") || path == "shield" {
        "combat"
    } else if h.tool || path.ends_with("bucket") || path.contains("compass") || path == "clock" || path.ends_with("_boat") {
        "tools_and_utilities"
    } else if has(REDSTONE) {
        "redstone_blocks"
    } else if h.block && !colors_of(id).is_empty() {
        "colored_blocks"
    } else if h.block && has(NATURAL) {
        "natural_blocks"
    } else if h.block {
        "building_blocks"
    } else {
        "ingredients"
    }
}

/// Whether `item` passes `query`.
pub fn matches(query: &Query, item: &dyn Searchable) -> bool {
    if query.is_empty() {
        return true;
    }
    query
        .groups
        .iter()
        .any(|group| group.iter().all(|term| term_hits(term, item, &query.modes) != term.negate))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_history() {
        let mut h = Vec::new();
        remember(&mut h, "  ");
        remember(&mut h, "oak");
        remember(&mut h, "@mine");
        remember(&mut h, "oak ");
        assert_eq!(h, vec!["@mine", "oak"], "a repeat moves to the end");
        assert_eq!(history_step(2, None, true), Some(1));
        assert_eq!(history_step(2, Some(1), true), Some(0));
        assert_eq!(history_step(2, Some(0), true), Some(0), "stays at the oldest");
        assert_eq!(history_step(2, Some(0), false), Some(1));
        assert_eq!(history_step(2, Some(1), false), None, "past the newest: empty box");
        assert_eq!(history_step(0, None, true), None);
        for i in 0..60 {
            remember(&mut h, &format!("q{i}"));
        }
        assert_eq!(h.len(), HISTORY_MAX);
        assert_eq!(h.last().map(String::as_str), Some("q59"));
    }

    #[test]
    fn colours_and_tabs() {
        assert_eq!(colors_of("minecraft:red_wool"), vec![("red", "rojo")]);
        assert_eq!(colors_of("minecraft:light_blue_concrete"), vec![("light_blue", "celeste")]);
        assert!(colors_of("minecraft:redstone").is_empty(), "a colour word must stand alone");
        let block = TabHints { block: true, ..Default::default() };
        assert_eq!(creative_tab("minecraft:red_wool", &block), "colored_blocks");
        assert_eq!(creative_tab("minecraft:oak_log", &block), "natural_blocks");
        assert_eq!(creative_tab("minecraft:stone_bricks", &block), "building_blocks");
        assert_eq!(creative_tab("minecraft:repeater", &block), "redstone_blocks");
        assert_eq!(creative_tab("minecraft:apple", &TabHints { food: true, ..Default::default() }), "food_and_drinks");
        assert_eq!(creative_tab("minecraft:diamond_sword", &TabHints { weapon: true, tool: true, ..Default::default() }), "combat");
        assert_eq!(creative_tab("minecraft:iron_pickaxe", &TabHints { tool: true, ..Default::default() }), "tools_and_utilities");
        assert_eq!(creative_tab("minecraft:zombie_spawn_egg", &TabHints::default()), "spawn_eggs");
        assert_eq!(creative_tab("minecraft:iron_ingot", &TabHints::default()), "ingredients");
        let q = parse("%comida ^rojo");
        assert_eq!(q.groups[0][0].field, Field::CreativeTab);
        assert_eq!(q.groups[0][1].field, Field::Color);
    }

    struct It {
        name: &'static str,
        id: &'static str,
        mod_name: &'static str,
        tooltip: &'static str,
        tags: Vec<String>,
    }
    impl Searchable for It {
        fn name(&self) -> &str {
            self.name
        }
        fn id(&self) -> &str {
            self.id
        }
        fn mod_id(&self) -> &str {
            self.id.split(':').next().unwrap()
        }
        fn mod_name(&self) -> &str {
            self.mod_name
        }
        fn tooltip(&self) -> &str {
            self.tooltip
        }
        fn tags(&self) -> &[String] {
            &self.tags
        }
    }

    fn oak() -> It {
        It {
            name: "Oak Log",
            id: "minecraft:oak_log",
            mod_name: "Minecraft",
            tooltip: "Oak Log\nBuilding Blocks",
            tags: vec!["minecraft:logs".into(), "minecraft:oak_logs".into()],
        }
    }
    fn helper() -> It {
        It {
            name: "Minero (Nivel 1)",
            id: "ayudantes_isla:minero_1",
            mod_name: "Ayudantes de Isla",
            tooltip: "Mina bloques\nCombustible",
            tags: vec![],
        }
    }

    #[test]
    fn parses_prefixes_negation_quotes_and_groups() {
        let q = parse(r#"log -@minecraft | #"oak logs" $fuel &stone"#);
        assert_eq!(q.groups.len(), 2);
        assert_eq!(
            q.groups[0],
            vec![
                Term { field: Field::Name, text: "log".into(), negate: false },
                Term { field: Field::Mod, text: "minecraft".into(), negate: true },
            ]
        );
        assert_eq!(
            q.groups[1],
            vec![
                Term { field: Field::Tag, text: "oak logs".into(), negate: false },
                Term { field: Field::Tooltip, text: "fuel".into(), negate: false },
                Term { field: Field::Id, text: "stone".into(), negate: false },
            ]
        );
        assert!(parse("   ").is_empty());
        assert!(parse("@ -").is_empty(), "bare prefixes are dropped");
        assert!(q.uses(Field::Tooltip) && !parse("oak").uses(Field::Tag));
    }

    #[test]
    fn matches_by_field_case_insensitively() {
        let (oak, helper) = (oak(), helper());
        assert!(matches(&parse("OAK"), &oak));
        assert!(!matches(&parse("oak"), &helper));
        assert!(matches(&parse("@minecraft"), &oak));
        assert!(matches(&parse("@ayudantesde"), &helper), "mod display name, spaces ignored");
        assert!(matches(&parse("@ayudantes_isla"), &helper));
        assert!(matches(&parse("$combustible"), &helper));
        assert!(matches(&parse("#logs"), &oak));
        assert!(!matches(&parse("#planks"), &oak));
        assert!(matches(&parse("&minecraft:oak"), &oak));
        assert!(matches(&parse(""), &helper), "empty query lets everything through");
    }

    #[test]
    fn and_or_and_negation() {
        let (oak, helper) = (oak(), helper());
        assert!(matches(&parse("oak log"), &oak));
        assert!(!matches(&parse("oak minero"), &oak), "terms in a group are AND");
        let either = parse("oak | minero");
        assert!(matches(&either, &oak) && matches(&either, &helper), "groups are OR");
        assert!(!matches(&parse("-@minecraft"), &oak));
        assert!(matches(&parse("-@minecraft"), &helper));
    }
}
