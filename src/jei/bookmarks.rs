//! The bookmark list, with no game calls: entries in the order the player sees them
//! (newest first, as JEI adds them by default), toggling, reordering, and the text file they
//! are kept in between sessions (`horizon-mod-data/jei_horizon/bookmarks.txt`, one a line).
//!
//! An entry is an item uid (`minecraft:stone`, `minecraft:potion{…}`), as in v1, or (0.3.2,
//! JEI's recipe bookmarks) a whole recipe: `recipe <category uid> <recipe id> <output uid>`.
//! A v1 file has only item lines and loads as before; 0.3.1 reading a v2 file skips the
//! recipe lines (they are not valid ids) and keeps the items.

/// The first line of the bookmarks file; a later format changes the version (comment only:
/// the parser reads every version's lines).
pub const HEADER: &str = "# jei_horizon bookmarks v2";
/// What starts a recipe bookmark's line.
pub const RECIPE_PREFIX: &str = "recipe ";

/// A recipe bookmark: which recipe (category and id, as the recipe index names it) and the
/// item the bookmark panel draws for it (its output, or its input when it has none).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecipeMark {
    pub category: String,
    pub recipe: String,
    pub output: String,
}

/// A recipe id or category uid: `namespace:path`, with anything but spaces and control
/// characters in the path (recipe ids made here carry `#`, `/`).
fn valid_recipe_part(s: &str) -> bool {
    let Some((ns, path)) = s.split_once(':') else { return false };
    !ns.is_empty() && !path.is_empty() && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

impl RecipeMark {
    pub fn new(category: &str, recipe: &str, output: &str) -> Option<Self> {
        let m = Self { category: category.to_string(), recipe: recipe.to_string(), output: output.to_string() };
        (valid_recipe_part(category) && valid_recipe_part(recipe) && valid_id(output)).then_some(m)
    }
    /// The entry's line (and its key in the list).
    pub fn key(&self) -> String {
        format!("{RECIPE_PREFIX}{} {} {}", self.category, self.recipe, self.output)
    }
    /// A line written by `key`; None for an item line or a damaged one.
    pub fn parse(line: &str) -> Option<Self> {
        let rest = line.strip_prefix(RECIPE_PREFIX)?;
        let mut parts = rest.splitn(3, ' ');
        let (c, r, o) = (parts.next()?, parts.next()?, parts.next()?);
        Self::new(c, r, o)
    }
    /// Whether this names the same recipe as `other` (the output drawn may differ).
    pub fn same_recipe(&self, category: &str, recipe: &str) -> bool {
        self.category == category && self.recipe == recipe
    }
}

/// One bookmark, read from its key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mark {
    Item(String),
    Recipe(RecipeMark),
}

impl Mark {
    pub fn of(key: &str) -> Option<Self> {
        if key.starts_with(RECIPE_PREFIX) {
            RecipeMark::parse(key).map(Mark::Recipe)
        } else if valid_id(key) {
            Some(Mark::Item(key.to_string()))
        } else {
            None
        }
    }
}

/// Whether `line` is a bookmark entry: an item uid or a recipe line.
pub fn valid_entry(line: &str) -> bool {
    Mark::of(line).is_some()
}
/// The file the list is kept in, under the mod's data folder.
pub const FILE: &str = "bookmarks.txt";
/// More than this many bookmarks are not kept (JEI has no limit; this keeps the file small).
pub const MAX: usize = 4096;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Bookmarks {
    ids: Vec<String>,
    /// Changed since it was last saved.
    dirty: bool,
}

/// Whether `id` looks like an item id (`namespace:path`, lowercase, as identifiers are).
/// A subtype's uid (`minecraft:potion{…}`) is valid when its id part is.
pub fn valid_id(uid: &str) -> bool {
    let (id, comps) = match uid.find('{') {
        Some(i) => (&uid[..i], Some(&uid[i..])),
        None => (uid, None),
    };
    if comps.is_some_and(|c| !c.ends_with('}') || c.contains('\n')) {
        return false;
    }
    let Some((ns, path)) = id.split_once(':') else { return false };
    let ok = |s: &str, extra: &[char]| !s.is_empty() && s.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '_' | '-' | '.') || extra.contains(&c));
    ok(ns, &[]) && ok(path, &['/'])
}

impl Bookmarks {
    pub fn ids(&self) -> &[String] {
        &self.ids
    }
    pub fn len(&self) -> usize {
        self.ids.len()
    }
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    pub fn contains(&self, id: &str) -> bool {
        self.ids.iter().any(|i| i == id)
    }
    pub fn dirty(&self) -> bool {
        self.dirty
    }
    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// Adds `id` at the front; false when it is already there, invalid, or the list is full.
    pub fn add(&mut self, id: &str) -> bool {
        self.insert_at(id, 0)
    }

    /// Adds `id` at position `at` (clamped to the end); false when it is already there,
    /// invalid, or the list is full. A dropped ingredient lands where it was dropped.
    pub fn insert_at(&mut self, id: &str, at: usize) -> bool {
        if !valid_entry(id) || self.contains(id) || self.ids.len() >= MAX {
            return false;
        }
        let at = at.min(self.ids.len());
        self.ids.insert(at, id.to_string());
        self.dirty = true;
        true
    }

    /// Moves the entry `id` to position `to` (JEI's bookmark drag reordering); false when it
    /// is not there or already in place.
    pub fn move_to(&mut self, id: &str, to: usize) -> bool {
        let Some(from) = self.ids.iter().position(|i| i == id) else { return false };
        let to = to.min(self.ids.len() - 1);
        if from == to {
            return false;
        }
        let e = self.ids.remove(from);
        self.ids.insert(to, e);
        self.dirty = true;
        true
    }

    /// The bookmark of recipe `recipe` of `category`, if there is one.
    pub fn recipe_key(&self, category: &str, recipe: &str) -> Option<&str> {
        self.ids.iter().find(|k| RecipeMark::parse(k).is_some_and(|m| m.same_recipe(category, recipe))).map(String::as_str)
    }

    /// A press of A over a recipe's output (or its bookmark button): bookmarks the whole
    /// recipe, or takes its bookmark away. True when it is now bookmarked.
    pub fn toggle_recipe(&mut self, mark: &RecipeMark) -> bool {
        if let Some(k) = self.recipe_key(&mark.category, &mark.recipe).map(str::to_string) {
            self.remove(&k);
            false
        } else {
            self.add(&mark.key())
        }
    }

    /// Removes `id`; false when it was not there.
    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.ids.len();
        self.ids.retain(|i| i != id);
        let removed = self.ids.len() != before;
        self.dirty |= removed;
        removed
    }

    /// A press of A: removes `id` if bookmarked, else adds it. True when it is now bookmarked.
    pub fn toggle(&mut self, id: &str) -> bool {
        if self.remove(id) {
            false
        } else {
            self.add(id)
        }
    }

    /// The file's text: the header, then one entry a line, in list order.
    pub fn serialize(&self) -> String {
        let mut out = String::with_capacity(HEADER.len() + 1 + self.ids.iter().map(|i| i.len() + 1).sum::<usize>());
        out.push_str(HEADER);
        out.push('\n');
        for id in &self.ids {
            out.push_str(id);
            out.push('\n');
        }
        out
    }

    /// Reads a file written by `serialize`: blank lines, `#` comments, invalid ids and repeats
    /// are skipped, so a hand-edited or damaged file still loads what it can.
    pub fn parse(text: &str) -> Self {
        let mut b = Bookmarks::default();
        for line in text.lines() {
            let id = line.trim();
            if id.is_empty() || id.starts_with('#') || !valid_entry(id) || b.contains(id) || b.ids.len() >= MAX {
                continue;
            }
            b.ids.push(id.to_string());
        }
        b
    }

    /// The ids on `page` at `per_page` a page (`page` past the end gives the last page).
    pub fn page(&self, page: usize, per_page: usize) -> (&[String], usize) {
        let pages = crate::jei::layout::page_count(self.ids.len(), per_page);
        let page = page.min(pages - 1);
        (&self.ids[crate::jei::layout::page_range(page, per_page, self.ids.len())], page)
    }
}

/// Names with counts, the same names added up, in first-seen order: a recipe bookmark's
/// tooltip lists "4x Oak Planks" once rather than four slots of one.
pub fn tally<S: Into<String>>(items: impl IntoIterator<Item = (S, u32)>) -> Vec<(String, u32)> {
    let mut out: Vec<(String, u32)> = Vec::new();
    for (name, count) in items {
        let name = name.into();
        match out.iter_mut().find(|(n, _)| *n == name) {
            Some(e) => e.1 += count,
            None => out.push((name, count)),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_remove_and_toggle() {
        let mut b = Bookmarks::default();
        assert!(b.add("minecraft:stone"));
        assert!(b.add("minecraft:dirt"));
        assert!(!b.add("minecraft:stone"), "no repeats");
        assert!(!b.add("not an id"));
        assert!(!b.add("Minecraft:Stone"), "ids are lowercase");
        assert_eq!(b.ids(), ["minecraft:dirt", "minecraft:stone"], "newest first");
        assert!(b.dirty());
        b.mark_saved();
        assert!(!b.remove("minecraft:gold_ingot"));
        assert!(!b.dirty(), "nothing removed, nothing to save");
        assert!(b.remove("minecraft:dirt"));
        assert!(b.dirty());
        assert!(b.toggle("minecraft:dirt"), "toggle adds what is missing");
        assert!(!b.toggle("minecraft:stone"), "toggle removes what is there");
        assert_eq!(b.ids(), ["minecraft:dirt"]);
        assert!(valid_id("mymod:tools/super_pick-2"));
        assert!(!valid_id(":stone") && !valid_id("minecraft:") && !valid_id("minecraft"));
        assert!(valid_id(r#"minecraft:potion{"minecraft:potion_contents":{potion:"minecraft:swiftness"}}"#), "a subtype");
        assert!(!valid_id("minecraft:potion{broken"));
        assert!(!valid_id("Minecraft:potion{}"));
    }

    #[test]
    fn file_round_trip_and_damaged_files() {
        let mut b = Bookmarks::default();
        for id in ["minecraft:a", "minecraft:b", "othermod:c/d"] {
            b.add(id);
        }
        let text = b.serialize();
        assert!(text.starts_with(HEADER));
        assert_eq!(text.lines().count(), 4);
        let back = Bookmarks::parse(&text);
        assert_eq!(back.ids(), b.ids());
        assert!(!back.dirty(), "a loaded list has nothing to save");
        let messy = "# comment\n\n  minecraft:x  \r\nBAD LINE\nminecraft:x\nminecraft:y\n";
        assert_eq!(Bookmarks::parse(messy).ids(), ["minecraft:x", "minecraft:y"]);
        assert!(Bookmarks::parse("").is_empty());
    }

    #[test]
    fn paging() {
        let mut b = Bookmarks::default();
        for i in 0..25 {
            b.add(&format!("minecraft:item_{i}"));
        }
        let (first, p) = b.page(0, 10);
        assert_eq!((first.len(), p), (10, 0));
        assert_eq!(first[0], "minecraft:item_24");
        let (last, p) = b.page(2, 10);
        assert_eq!((last.len(), p), (5, 2));
        let (clamped, p) = b.page(9, 10);
        assert_eq!((clamped.len(), p), (5, 2), "a page past the end shows the last");
        let empty = Bookmarks::default();
        assert_eq!(empty.page(3, 10), (&[][..], 0));
        assert_eq!(b.page(0, 0).0.len(), 0, "no cells, nothing shown");
    }

    #[test]
    fn recipe_bookmarks() {
        let m = RecipeMark::new("minecraft:crafting", "minecraft:oak_planks", "minecraft:oak_planks").unwrap();
        assert_eq!(m.key(), "recipe minecraft:crafting minecraft:oak_planks minecraft:oak_planks");
        assert_eq!(RecipeMark::parse(&m.key()), Some(m.clone()));
        // An output with components (spaces inside the SNBT) survives: it is the last field.
        let pot = r#"minecraft:potion{"minecraft:potion_contents":{potion:"minecraft:long swiftness"}}"#;
        let m2 = RecipeMark::new("minecraft:brewing", "minecraft:brewing/a_b_c", pot).unwrap();
        assert_eq!(RecipeMark::parse(&m2.key()).unwrap().output, pot);
        assert!(RecipeMark::new("minecraft:crafting", "bad id", "minecraft:stone").is_none());
        assert!(RecipeMark::new("crafting", "minecraft:x", "minecraft:stone").is_none());
        assert!(RecipeMark::new("minecraft:crafting", "minecraft:x", "Not An Id").is_none());
        assert!(RecipeMark::parse("recipe minecraft:crafting").is_none());
        assert_eq!(Mark::of("minecraft:stone"), Some(Mark::Item("minecraft:stone".into())));
        assert_eq!(Mark::of(&m.key()), Some(Mark::Recipe(m.clone())));
        assert_eq!(Mark::of("recipe nonsense"), None);

        let mut b = Bookmarks::default();
        assert!(b.add("minecraft:oak_planks"), "the item and its recipe are separate bookmarks");
        assert!(b.toggle_recipe(&m));
        assert_eq!(b.recipe_key("minecraft:crafting", "minecraft:oak_planks"), Some(m.key().as_str()));
        assert!(b.contains("minecraft:oak_planks"));
        // The same recipe drawn with another output still matches, and toggles it off.
        let other = RecipeMark { output: "minecraft:stone".into(), ..m.clone() };
        assert!(!b.toggle_recipe(&other));
        assert!(b.recipe_key("minecraft:crafting", "minecraft:oak_planks").is_none());
        assert_eq!(b.ids(), ["minecraft:oak_planks"]);
        assert!(b.toggle_recipe(&m2));
        assert!(!b.add(&m2.key()), "no repeats");
    }

    #[test]
    fn v1_files_still_load_and_v2_round_trips() {
        // A 0.3.1 file: the v1 header and item lines only.
        let v1 = "# jei_horizon bookmarks v1\nminecraft:stone\nminecraft:dirt\n";
        let b = Bookmarks::parse(v1);
        assert_eq!(b.ids(), ["minecraft:stone", "minecraft:dirt"]);
        let mut b = b;
        let m = RecipeMark::new("minecraft:smelting", "minecraft:stone", "minecraft:stone").unwrap();
        b.toggle_recipe(&m);
        let text = b.serialize();
        assert!(text.starts_with(HEADER) && HEADER.ends_with("v2"));
        let back = Bookmarks::parse(&text);
        assert_eq!(back.ids(), b.ids());
        assert_eq!(back.ids()[0], m.key());
        // What 0.3.1 keeps of a v2 file: the item lines (its parser rejects the recipe line).
        let old_view: Vec<&str> = text.lines().filter(|l| !l.starts_with('#') && valid_id(l.trim())).collect();
        assert_eq!(old_view, ["minecraft:stone", "minecraft:dirt"]);
        // A damaged recipe line is skipped, the rest loads.
        let messy = format!("{HEADER}\nrecipe minecraft:crafting\nrecipe a b c d\n{}\nminecraft:x\n", m.key());
        assert_eq!(Bookmarks::parse(&messy).ids(), [m.key(), "minecraft:x".to_string()]);
    }

    #[test]
    fn insert_and_move() {
        let mut b = Bookmarks::default();
        for id in ["minecraft:c", "minecraft:b", "minecraft:a"] {
            b.add(id);
        }
        assert_eq!(b.ids(), ["minecraft:a", "minecraft:b", "minecraft:c"]);
        assert!(b.insert_at("minecraft:x", 1));
        assert_eq!(b.ids(), ["minecraft:a", "minecraft:x", "minecraft:b", "minecraft:c"]);
        assert!(b.insert_at("minecraft:y", 99), "past the end: appended");
        assert_eq!(b.ids().last().unwrap(), "minecraft:y");
        assert!(!b.insert_at("minecraft:a", 3), "already there");
        b.mark_saved();
        assert!(b.move_to("minecraft:a", 2));
        assert_eq!(b.ids(), ["minecraft:x", "minecraft:b", "minecraft:a", "minecraft:c", "minecraft:y"]);
        assert!(b.dirty());
        assert!(b.move_to("minecraft:y", 0));
        assert_eq!(b.ids()[0], "minecraft:y");
        assert!(b.move_to("minecraft:x", 50));
        assert_eq!(b.ids().last().unwrap(), "minecraft:x");
        assert!(!b.move_to("minecraft:x", 4), "already in place");
        assert!(!b.move_to("minecraft:nope", 0));
    }

    #[test]
    fn ingredient_tally() {
        let t = tally([("Oak Planks", 1), ("Stick", 1), ("Oak Planks", 1), ("Oak Planks", 2)]);
        assert_eq!(t, [("Oak Planks".to_string(), 4), ("Stick".to_string(), 1)]);
        assert!(tally(Vec::<(String, u32)>::new()).is_empty());
    }
}
