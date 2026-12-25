//! The ingredient list's order (JEI's "ingredient sort stages"), with no game calls: by mod
//! (the registry order, as before), by name (A–Z by display name) or by type (blocks, then
//! plain items, tools, combat gear, food…, from the approximate creative tab `index` derives).
//! An item's subtypes (potions, enchanted books…) stay together, in their own order, where
//! their base item sorts, as JEI keeps them.

/// The `orden` setting (Opciones > Mods > JEI), in the order its options are listed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SortOrder {
    /// The registry order: vanilla first, then mods as they registered (0.3.1's order).
    #[default]
    Mod,
    /// A–Z by display name (case-insensitive, accents folded).
    Name,
    /// By kind: see `TYPE_ORDER`.
    Type,
}

impl SortOrder {
    /// The setting's option index; an unknown index is the default.
    pub fn from_choice(i: Option<u32>) -> Self {
        match i {
            Some(1) => SortOrder::Name,
            Some(2) => SortOrder::Type,
            _ => SortOrder::Mod,
        }
    }
}

/// The setting's option keys, in `from_choice` order.
pub const OPTIONS: [&str; 3] = ["jei_horizon.setting.orden.mod", "jei_horizon.setting.orden.nombre", "jei_horizon.setting.orden.tipo"];

/// The creative-tab keys (`search::creative_tab`) in the order "by type" lists them: blocks,
/// plain items (ingredients), tools, weapons and armour, food, spawn eggs.
pub const TYPE_ORDER: [&str; 9] = [
    "building_blocks",
    "colored_blocks",
    "natural_blocks",
    "redstone_blocks",
    "ingredients",
    "tools_and_utilities",
    "combat",
    "food_and_drinks",
    "spawn_eggs",
];

/// What the sort reads of one list entry.
pub trait Sortable {
    /// The item id without components: entries with the same id are one item's subtypes.
    fn sort_id(&self) -> &str;
    fn sort_name(&self) -> &str;
    /// The creative-tab key (`""` when unknown: sorts last among types).
    fn sort_type(&self) -> &str;
}

/// A name folded for comparing: lowercase, common accents dropped, so `Ácido` sorts by `a`.
pub fn fold(name: &str) -> String {
    name.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
            'é' | 'è' | 'ë' | 'ê' => 'e',
            'í' | 'ì' | 'ï' | 'î' => 'i',
            'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
            'ú' | 'ù' | 'ü' | 'û' => 'u',
            'ñ' => 'n',
            'ç' => 'c',
            c => c,
        })
        .collect()
}

fn type_rank(t: &str) -> usize {
    TYPE_ORDER.iter().position(|k| *k == t).unwrap_or(TYPE_ORDER.len())
}

/// The list's indices in `order`. Entries sharing an id form a group, kept together and in
/// their own order, placed by the group's first entry (the base item, or its first subtype);
/// ties keep the registry order, so the sort is stable and the same every time.
pub fn sort_indices<T: Sortable>(items: &[T], order: SortOrder) -> Vec<usize> {
    if order == SortOrder::Mod {
        // The registry order as it is (subtypes already follow their item there).
        return (0..items.len()).collect();
    }
    // Groups in registry order: the first index of each id, then its members.
    let mut groups: Vec<Vec<usize>> = Vec::new();
    let mut by_id: std::collections::HashMap<&str, usize> = std::collections::HashMap::new();
    for (i, e) in items.iter().enumerate() {
        match by_id.get(e.sort_id()) {
            Some(&g) => groups[g].push(i),
            None => {
                by_id.insert(e.sort_id(), groups.len());
                groups.push(vec![i]);
            }
        }
    }
    match order {
        SortOrder::Mod => {}
        SortOrder::Name => {
            let keys: Vec<String> = groups.iter().map(|g| fold(items[g[0]].sort_name())).collect();
            let mut idx: Vec<usize> = (0..groups.len()).collect();
            idx.sort_by(|&a, &b| keys[a].cmp(&keys[b]).then(a.cmp(&b)));
            groups = idx.into_iter().map(|i| std::mem::take(&mut groups[i])).collect();
        }
        SortOrder::Type => {
            // Within a type, A–Z by name (JEI's later stages), so the list reads naturally.
            let keys: Vec<(usize, String)> = groups.iter().map(|g| (type_rank(items[g[0]].sort_type()), fold(items[g[0]].sort_name()))).collect();
            let mut idx: Vec<usize> = (0..groups.len()).collect();
            idx.sort_by(|&a, &b| keys[a].cmp(&keys[b]).then(a.cmp(&b)));
            groups = idx.into_iter().map(|i| std::mem::take(&mut groups[i])).collect();
        }
    }
    groups.into_iter().flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    struct It(&'static str, &'static str, &'static str);
    impl Sortable for It {
        fn sort_id(&self) -> &str {
            self.0
        }
        fn sort_name(&self) -> &str {
            self.1
        }
        fn sort_type(&self) -> &str {
            self.2
        }
    }

    fn list() -> Vec<It> {
        vec![
            It("minecraft:stone", "Stone", "building_blocks"),
            It("minecraft:apple", "Apple", "food_and_drinks"),
            It("minecraft:potion", "Water Bottle", "ingredients"),
            It("minecraft:potion", "Potion of Swiftness", "ingredients"),
            It("minecraft:potion", "Awkward Potion", "ingredients"),
            It("minecraft:diamond_sword", "Diamond Sword", "combat"),
            It("minecraft:iron_pickaxe", "Iron Pickaxe", "tools_and_utilities"),
            It("minecraft:red_wool", "Red Wool", "colored_blocks"),
            It("minecraft:stick", "stick", "ingredients"),
            It("mymod:zeta", "Ácido", ""),
            It("minecraft:pig_spawn_egg", "Pig Spawn Egg", "spawn_eggs"),
        ]
    }

    #[test]
    fn by_mod_keeps_the_registry_order() {
        let l = list();
        assert_eq!(sort_indices(&l, SortOrder::Mod), (0..l.len()).collect::<Vec<_>>());
        assert!(sort_indices::<It>(&[], SortOrder::Name).is_empty());
    }

    #[test]
    fn by_name_is_a_to_z_with_subtypes_kept_together() {
        let l = list();
        let names: Vec<&str> = sort_indices(&l, SortOrder::Name).into_iter().map(|i| l[i].1).collect();
        assert_eq!(
            names,
            [
                "Ácido", // accents folded: sorts as "acido", before "apple"
                "Apple",
                "Diamond Sword",
                "Iron Pickaxe",
                "Pig Spawn Egg",
                "Red Wool",
                "stick", // case-insensitive
                "Stone",
                // The potions sort by their first entry (Water Bottle), in their own order.
                "Water Bottle",
                "Potion of Swiftness",
                "Awkward Potion",
            ]
        );
    }

    #[test]
    fn by_type_groups_blocks_items_tools_combat_food() {
        let l = list();
        let ids: Vec<&str> = sort_indices(&l, SortOrder::Type).into_iter().map(|i| l[i].0).collect();
        assert_eq!(
            ids,
            [
                "minecraft:stone",
                "minecraft:red_wool",
                "minecraft:stick", // ingredients A–Z: "stick" < "water bottle"
                "minecraft:potion",
                "minecraft:potion",
                "minecraft:potion",
                "minecraft:iron_pickaxe",
                "minecraft:diamond_sword",
                "minecraft:apple",
                "minecraft:pig_spawn_egg",
                "mymod:zeta", // unknown type: last
            ]
        );
    }

    #[test]
    fn sort_is_a_permutation_and_setting_maps() {
        let l = list();
        for o in [SortOrder::Mod, SortOrder::Name, SortOrder::Type] {
            let mut s = sort_indices(&l, o);
            s.sort();
            assert_eq!(s, (0..l.len()).collect::<Vec<_>>());
        }
        assert_eq!(SortOrder::from_choice(None), SortOrder::Mod);
        assert_eq!(SortOrder::from_choice(Some(1)), SortOrder::Name);
        assert_eq!(SortOrder::from_choice(Some(2)), SortOrder::Type);
        assert_eq!(SortOrder::from_choice(Some(9)), SortOrder::Mod);
        assert_eq!(fold("ÁÉÍÑ"), "aein");
    }

    #[test]
    fn subtypes_far_apart_still_join_their_base() {
        // A mod adding a variant later in the registry: it joins the base's group.
        let l = vec![It("a:x", "Zed", "ingredients"), It("a:y", "Bee", "ingredients"), It("a:x", "Zed II", "ingredients")];
        let names: Vec<&str> = sort_indices(&l, SortOrder::Name).into_iter().map(|i| l[i].1).collect();
        assert_eq!(names, ["Bee", "Zed", "Zed II"]);
        let names: Vec<&str> = sort_indices(&l, SortOrder::Mod).into_iter().map(|i| l[i].1).collect();
        assert_eq!(names, ["Zed", "Bee", "Zed II"], "by mod: the registry order, untouched");
    }
}
