//! Recipe transfer (JEI's "+" button), with no game calls: which open screen takes which
//! category, which of a recipe's inputs the player lacks, how many sets the items allow, and
//! the clicks that put a one-input recipe's ingredient in a furnace-like menu.
//!
//! How the items move (the SDK paths chosen, see `lib.rs`):
//! - Crafting (crafting table 3x3, the inventory's 2x2 when the recipe fits): the game's own
//!   viewer transfer, `ClientHost::transfer_recipe_id`, which the server works out and checks
//!   itself (the player's items, the grid, the menu) in single player and multiplayer alike.
//! - Furnace, smoker, blast furnace and stonecutter input: ordinary container clicks on the
//!   open menu (`MenuRef::click`), which the server validates as any player click.

use mod_api::serde_json;

/// The open screen a recipe can be moved into.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    /// A crafting table's 3x3 grid.
    Crafting3x3,
    /// The player's own inventory screen and its 2x2 grid.
    Inventory2x2,
    Furnace,
    Smoker,
    BlastFurnace,
    Stonecutter,
    /// Create's Stock Keeper, which orders the ingredients of any recipe.
    StockKeeper,
    /// A mod-owned menu; the index points into the loaded declarations.
    Custom(usize),
}

/// The slots of the vanilla inventory menu: result, 4 grid, 4 armour, 27 main, 9 hotbar, offhand.
pub const INVENTORY_MENU_SLOTS: usize = 46;

/// The menu name the Stock Keeper's screen goes by here; it has no menu of its own.
pub const STOCK_KEEPER: &str = "create:stock_keeper_request";

/// Which target the open screen is: the container screen's `menu` type id and slot count
/// (the player's inventory has no menu id and 46 slots).
pub fn target_for_screen(screen_id: &str, menu: Option<&str>, slots: usize) -> Option<Target> {
    if screen_id != "inventory" {
        return None;
    }
    match menu {
        Some(STOCK_KEEPER) => Some(Target::StockKeeper),
        Some("minecraft:crafting") => Some(Target::Crafting3x3),
        Some("minecraft:furnace") => Some(Target::Furnace),
        Some("minecraft:smoker") => Some(Target::Smoker),
        Some("minecraft:blast_furnace") => Some(Target::BlastFurnace),
        Some("minecraft:stonecutter") => Some(Target::Stonecutter),
        None if slots == INVENTORY_MENU_SLOTS => Some(Target::Inventory2x2),
        _ => None,
    }
}


/// A client resource declaration. Duplicate menus are combined, not overridden.
#[derive(Debug, Default)]
pub struct Registrations(pub Vec<(String, Vec<String>)>);

impl Registrations {
    pub fn add_json(&mut self, bytes: &[u8]) {
        let Ok(value) = serde_json::from_slice::<serde_json::Value>(bytes) else { return };
        let Some(entries) = value.get("targets").and_then(|v| v.as_array()) else { return };
        for entry in entries {
            let Some(menu) = entry.get("menu").and_then(|v| v.as_str()).filter(|s| valid_id(s)) else { continue };
            let Some(categories) = entry.get("categories").and_then(|v| v.as_array()) else { continue };
            // Reject malformed entries rather than silently accepting a partial declaration.
            if categories.is_empty() || !categories.iter().all(|v| v.as_str().is_some_and(valid_id)) { continue; }
            let index = match self.0.iter().position(|(m, _)| m == menu) {
                Some(i) => i,
                None => { self.0.push((menu.to_string(), Vec::new())); self.0.len() - 1 }
            };
            for category in categories.iter().filter_map(|v| v.as_str()) {
                if !self.0[index].1.iter().any(|c| c == category) {
                    self.0[index].1.push(category.to_string());
                }
            }
        }
    }

    pub fn target(&self, screen: &str, menu: Option<&str>) -> Option<Target> {
        if screen != "inventory" { return None; }
        let menu = menu?;
        self.0.iter().position(|(m, _)| m == menu).map(Target::Custom)
    }

    pub fn accepts(&self, target: Target, uid: &str, cells: &[usize]) -> bool {
        match target {
            Target::Custom(i) => self.0.get(i).is_some_and(|(_, categories)| categories.iter().any(|c| c == uid)),
            _ => accepts(target, uid, cells),
        }
    }
}

fn valid_id(id: &str) -> bool {
    let Some((namespace, path)) = id.split_once(':') else { return false };
    !namespace.is_empty() && !path.is_empty()
        && namespace.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-".contains(&c))
        && path.bytes().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"_.-/".contains(&c))
}

/// Built-in handlers preserve their existing restrictions; registered handlers may receive
/// any real recipe ID, including types vanilla JEI cannot transfer by itself.
pub fn recipe_transferable(target: Target, vanilla_transfer: bool, server_recipe: bool) -> bool {
    match target {
        Target::Custom(_) | Target::StockKeeper => server_recipe,
        _ => vanilla_transfer,
    }
}

/// Whether recipes of category `uid` can be moved anywhere at all (so the "+" is drawn).
pub fn category_transfers(uid: &str) -> bool {
    matches!(uid, "minecraft:crafting" | "minecraft:smelting" | "minecraft:smoking" | "minecraft:blasting" | "minecraft:stonecutting")
}

/// Whether a recipe of category `uid`, using the 3x3 cells `cells` (0..9, row-major), fits `target`.
pub fn accepts(target: Target, uid: &str, cells: &[usize]) -> bool {
    match target {
        Target::Crafting3x3 => uid == "minecraft:crafting",
        Target::Inventory2x2 => uid == "minecraft:crafting" && fits_2x2(cells),
        Target::Furnace => uid == "minecraft:smelting",
        Target::Smoker => uid == "minecraft:smoking",
        Target::BlastFurnace => uid == "minecraft:blasting",
        Target::Stonecutter => uid == "minecraft:stonecutting",
        Target::StockKeeper => cells.len() <= 9,
        Target::Custom(_) => false,
    }
}

/// 0.4.1: whether the screen has a transfer handler for the category at all (JEI's
/// `hasRecipeTransferHandler`), whatever the recipe's size.
pub fn handles(target: Target, uid: &str) -> bool {
    accepts(target, uid, &[0])
}

/// Whether the used cells of a 3x3 recipe (as `recipes::shaped_cells` / `shapeless_cells` place
/// them, top-left aligned) fit the inventory's 2x2 grid.
pub fn fits_2x2(cells: &[usize]) -> bool {
    cells.iter().all(|c| matches!(c, 0 | 1 | 3 | 4))
}

/// The menu slots of a one-input target: (the input slot, the player's inventory slots).
/// Furnaces: 0 input, 1 fuel, 2 result, 3..39 the player's. Stonecutter: 0 input, 1 result, 2..38.
pub fn single_input_slots(target: Target) -> Option<(usize, std::ops::Range<usize>)> {
    match target {
        Target::Furnace | Target::Smoker | Target::BlastFurnace => Some((0, 3..39)),
        Target::Stonecutter => Some((0, 2..38)),
        _ => None,
    }
}

/// The menu slots of a crafting grid (to count what is already in it).
pub fn grid_slots(target: Target) -> std::ops::Range<usize> {
    match target {
        Target::Crafting3x3 => 1..10,
        Target::Inventory2x2 => 1..5,
        Target::StockKeeper => 0..0,
        _ => 0..1,
    }
}

/// Assigns the player's items to a recipe's inputs. `slots[i]` lists the items input `i`
/// accepts (empty: an empty cell, needing nothing); `avail` is what the player has, by item,
/// with counts. Inputs with fewer alternatives are served first. Returns the inputs no item
/// is left for, in input order.
pub fn missing<K: PartialEq + Copy>(slots: &[Vec<K>], avail: &[(K, u32)]) -> Vec<usize> {
    let mut left: Vec<(K, u32)> = avail.to_vec();
    take_set(slots, &mut left)
}

/// One set taken from `left`; the inputs that found nothing.
fn take_set<K: PartialEq + Copy>(slots: &[Vec<K>], left: &mut [(K, u32)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..slots.len()).filter(|&i| !slots[i].is_empty()).collect();
    order.sort_by_key(|&i| slots[i].len());
    let mut lacking = Vec::new();
    for i in order {
        let found = left.iter_mut().find(|(k, n)| *n > 0 && slots[i].contains(k));
        match found {
            Some((_, n)) => *n -= 1,
            None => lacking.push(i),
        }
    }
    lacking.sort_unstable();
    lacking
}

/// How many whole sets of the recipe the items make (Shift+click moves this many, at most `cap`).
/// The game's transfer counts this itself; kept for the tests and a later "N sets" hint.
#[cfg_attr(not(test), allow(dead_code))]
pub fn max_sets<K: PartialEq + Copy>(slots: &[Vec<K>], avail: &[(K, u32)], cap: u32) -> u32 {
    let mut left: Vec<(K, u32)> = avail.to_vec();
    let mut sets = 0;
    while sets < cap && take_set(slots, &mut left).is_empty() {
        sets += 1;
    }
    sets
}

/// Adds `count` of `key` to an availability list, merging with an existing entry.
pub fn add_avail<K: PartialEq + Copy>(avail: &mut Vec<(K, u32)>, key: K, count: u32) {
    match avail.iter_mut().find(|(k, _)| *k == key) {
        Some((_, n)) => *n += count,
        None => avail.push((key, count)),
    }
}

/// One click of a plan: a menu slot and whether it is a right click (one item).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    /// Shift-click: moves the slot's stack back to the player's inventory.
    QuickMove(usize),
    /// Pick up / put down: `right` puts one item.
    Pickup { slot: usize, right: bool },
}

/// The clicks that put one item (or, with `all`, the whole stack) from inventory slot `src`
/// into input slot `dst`: pick the stack up, put one (right click) or all (left click) down,
/// then put what is left back where it came from. When the input holds another item
/// (`dst_other`), it is shift-clicked back to the inventory first.
pub fn single_input_clicks(src: usize, dst: usize, all: bool, dst_other: bool) -> Vec<Click> {
    let mut out = Vec::new();
    if dst_other {
        out.push(Click::QuickMove(dst));
    }
    out.push(Click::Pickup { slot: src, right: false });
    out.push(Click::Pickup { slot: dst, right: !all });
    out.push(Click::Pickup { slot: src, right: false });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn custom_targets_receive_real_recipe_ids_only() {
        let custom = Target::Custom(0);
        // A real smithing recipe may have no built-in vanilla transfer handler.
        assert!(recipe_transferable(custom, false, true));
        assert!(recipe_transferable(custom, true, true));
        // Generated JEI display pages must never be sent as recipe IDs.
        assert!(!recipe_transferable(custom, false, false));
        assert!(!recipe_transferable(custom, true, false));
        assert!(!recipe_transferable(Target::Crafting3x3, false, true));
        assert!(recipe_transferable(Target::Crafting3x3, true, true));
    }

    #[test]
    fn ae2_terminal_accepts_crafting_only() {
        let mut regs = Registrations::default();
        regs.add_json(br#"{"targets":[{"menu":"ae2:crafting_terminal","categories":["minecraft:crafting"]}]}"#);
        let target = regs.target("inventory", Some("ae2:crafting_terminal")).unwrap();
        assert!(regs.accepts(target, "minecraft:crafting", &(0..9).collect::<Vec<_>>()));
        assert!(!regs.accepts(target, "minecraft:smelting", &[0]));
        assert!(single_input_slots(target).is_none(), "use the recipe ID, never inventory clicks");
    }

    #[test]
    fn registered_targets_merge_and_validate() {
        let mut regs = Registrations::default();
        regs.add_json(br#"{"targets":[{"menu":"ae2:crafting_terminal","categories":["minecraft:crafting"]},{"menu":"bad","categories":["minecraft:crafting"]}]}"#);
        regs.add_json(br#"{"targets":[{"menu":"ae2:crafting_terminal","categories":["minecraft:smelting","minecraft:crafting"]},{"menu":"other:menu","categories":["INVALID"]}]}"#);
        regs.add_json(b"not json");
        let t = regs.target("inventory", Some("ae2:crafting_terminal")).unwrap();
        assert!(regs.accepts(t, "minecraft:crafting", &[0, 8]));
        assert!(regs.accepts(t, "minecraft:smelting", &[0]));
        assert!(!regs.accepts(t, "minecraft:blasting", &[0]));
        assert_eq!(regs.0[0].1.len(), 2);
        assert_eq!(regs.target("creative", Some("ae2:crafting_terminal")), None);
        assert_eq!(regs.target("inventory", Some("other:menu")), None);
        assert_eq!(regs.target("inventory", None), None);
        assert!(regs.accepts(Target::Inventory2x2, "minecraft:crafting", &[0, 1, 3, 4]));
        assert!(!regs.accepts(Target::Inventory2x2, "minecraft:crafting", &[2]));
    }

    #[test]
    fn screens_map_to_targets() {
        assert_eq!(target_for_screen("inventory", Some("minecraft:crafting"), 46), Some(Target::Crafting3x3));
        assert_eq!(target_for_screen("inventory", None, 46), Some(Target::Inventory2x2));
        assert_eq!(target_for_screen("inventory", Some("minecraft:furnace"), 39), Some(Target::Furnace));
        assert_eq!(target_for_screen("inventory", Some("minecraft:stonecutter"), 38), Some(Target::Stonecutter));
        assert_eq!(target_for_screen("inventory", Some("minecraft:generic_9x3"), 63), None);
        assert_eq!(target_for_screen("creative", None, 46), None);
        assert_eq!(target_for_screen("inventory", None, 63), None, "a client-only window that is not the inventory");
    }

    #[test]
    fn categories_fit_their_screens() {
        assert!(accepts(Target::Crafting3x3, "minecraft:crafting", &[0, 1, 2, 4, 7]));
        // A pickaxe needs 3x3; a crafting table (2x2) and a shapeless 3-item recipe fit the inventory.
        assert!(!accepts(Target::Inventory2x2, "minecraft:crafting", &[0, 1, 2, 4, 7]));
        assert!(accepts(Target::Inventory2x2, "minecraft:crafting", &[0, 1, 3, 4]));
        assert!(accepts(Target::Inventory2x2, "minecraft:crafting", &[0, 3]));
        assert!(!accepts(Target::Inventory2x2, "minecraft:crafting", &[0, 3, 6]), "a 1x3 column doesn't fit");
        assert!(accepts(Target::Furnace, "minecraft:smelting", &[0]));
        assert!(!accepts(Target::Furnace, "minecraft:blasting", &[0]));
        assert!(accepts(Target::BlastFurnace, "minecraft:blasting", &[0]));
        assert!(!accepts(Target::Crafting3x3, "minecraft:smelting", &[0]));
        assert!(category_transfers("minecraft:stonecutting"));
        assert!(!category_transfers("jei_horizon:fuel"));
    }

    #[test]
    fn missing_inputs_and_sets() {
        // A torch: coal-or-charcoal over a stick.
        let slots = vec![vec![1u32, 2], vec![], vec![], vec![3], vec![], vec![], vec![], vec![], vec![]];
        assert_eq!(missing(&slots, &[(2, 5)]), vec![3], "the stick is missing");
        assert_eq!(missing(&slots, &[(2, 5), (3, 2)]), Vec::<usize>::new());
        assert_eq!(missing(&slots, &[]), vec![0, 3]);
        assert_eq!(max_sets(&slots, &[(1, 1), (2, 5), (3, 2)], 64), 2, "two sticks make two");
        assert_eq!(max_sets(&slots, &[(1, 100), (3, 100)], 64), 64, "capped");
        // Planks: 4 of one ingredient; 3 planks are one short.
        let table = vec![vec![7u32]; 4];
        assert_eq!(missing(&table, &[(7, 3)]), vec![3]);
        assert_eq!(max_sets(&table, &[(7, 9)], 64), 2);
        // The narrow input is served first: a slot taking only 1 is not starved by one taking 1 or 2.
        let s = vec![vec![1u32, 2], vec![1]];
        assert!(missing(&s, &[(1, 1), (2, 1)]).is_empty());
        let mut a = vec![(1u32, 2)];
        add_avail(&mut a, 1, 3);
        add_avail(&mut a, 4, 1);
        assert_eq!(a, vec![(1, 5), (4, 1)]);
    }

    #[test]
    fn furnace_click_plans() {
        assert_eq!(single_input_slots(Target::Furnace), Some((0, 3..39)));
        assert_eq!(single_input_slots(Target::Stonecutter), Some((0, 2..38)));
        assert_eq!(single_input_slots(Target::Crafting3x3), None);
        assert_eq!(
            single_input_clicks(12, 0, false, false),
            vec![Click::Pickup { slot: 12, right: false }, Click::Pickup { slot: 0, right: true }, Click::Pickup { slot: 12, right: false }]
        );
        let all = single_input_clicks(12, 0, true, true);
        assert_eq!(all[0], Click::QuickMove(0));
        assert_eq!(all[2], Click::Pickup { slot: 0, right: false });
        assert_eq!(grid_slots(Target::Crafting3x3), 1..10);
        assert_eq!(grid_slots(Target::Inventory2x2), 1..5);
    }
}
