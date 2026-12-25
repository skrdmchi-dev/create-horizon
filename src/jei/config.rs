//! 0.4.0: the settings on Options > Mods > JEI, named and described with JEI's own config
//! texts (`jei.config.client.*`) and JEI 26.3's defaults, where Horizon's settings page can hold
//! them (toggles, choices and sliders; no lists, no categories, no per-value descriptions).

use mod_api::*;

use crate::jei::search::{Modes, SearchMode};

fn toggle(r: &mut dyn Registrar, key: &str, label: &str, tooltip: &str, default: bool) {
    let _ = r.register_setting(SettingSpec::toggle(key, label, default).tooltip(tooltip));
}

fn choice(r: &mut dyn Registrar, key: &str, label: &str, tooltip: &str, options: &[&str], default: usize) {
    let _ = r.register_setting(SettingSpec::choice(key, label, options.iter().copied(), default).tooltip(tooltip));
}

fn range(r: &mut dyn Registrar, key: &str, label: &str, tooltip: &str, min: f64, max: f64, default: f64) {
    let _ = r.register_setting(SettingSpec::range(key, label, min, max, 1.0, default).tooltip(tooltip));
}

const SEARCH_MODES: [&str; 3] = ["jei_horizon.searchmode.enabled", "jei_horizon.searchmode.require_prefix", "jei_horizon.searchmode.disabled"];

pub fn register(r: &mut dyn Registrar) {
    // Ingredient list.
    toggle(r, "lista_visible", "jei.config.client.ingredientList.overlaysEnabled", "jei.config.client.ingredientList.overlaysEnabled.description", true);
    toggle(
        r,
        "hide_not_searching",
        "jei.config.client.ingredientList.hideIngredientsWhenNotSearching",
        "jei.config.client.ingredientList.hideIngredientsWhenNotSearching.description",
        false,
    );
    range(r, "max_rows", "jei.config.client.ingredientList.maxRows", "jei.config.client.ingredientList.maxRows.description", 1.0, 100.0, 16.0);
    range(r, "max_columns", "jei.config.client.ingredientList.maxColumns", "jei.config.client.ingredientList.maxColumns.description", 2.0, 100.0, 9.0);
    choice(
        r,
        "draw_background",
        "jei.config.client.lists.drawBackground",
        "jei.config.client.lists.drawBackground.description",
        &[
            "jei.config.client.lists.drawBackground.none",
            "jei.config.client.lists.drawBackground.background",
            "jei.config.client.lists.drawBackground.border_only",
            "jei.config.client.lists.drawBackground.grid",
        ],
        0,
    );
    choice(
        r,
        "navigation_visibility",
        "jei.config.client.lists.navigationVisibility",
        "jei.config.client.lists.navigationVisibility.description",
        &[
            "jei.config.client.lists.navigationVisibility.enabled",
            "jei.config.client.lists.navigationVisibility.auto_hide",
            "jei.config.client.lists.navigationVisibility.disabled",
        ],
        0,
    );
    let _ = r.register_setting(
        SettingSpec::choice("orden", "jei.config.client.ingredientList.ingredientSortStages", crate::jei::sort::OPTIONS, 0).tooltip("jei_horizon.setting.orden.tooltip"),
    );
    toggle(r, "lista_izquierda", "jei_horizon.setting.lista_izquierda", "jei_horizon.setting.lista_izquierda.tooltip", false);
    // Bookmarks.
    choice(
        r,
        "bookmark_position",
        "jei.config.client.bookmarkList.addBookmarksToFrontEnabled",
        "jei.config.client.bookmarkList.addBookmarksToFrontEnabled.description",
        &["jei.config.client.bookmarkList.addBookmarksToFrontEnabled.end", "jei.config.client.bookmarkList.addBookmarksToFrontEnabled.front"],
        0,
    );
    // 0.4.1: JEI's recipe bookmark previews (`bookmarkPreviewMode`; JEI's default: with Shift).
    choice(
        r,
        "bookmark_preview",
        "jei.config.client.bookmarkList.bookmarkPreviewMode",
        "jei.config.client.bookmarkList.bookmarkPreviewMode.description",
        &[
            "jei.config.client.bookmarkList.bookmarkPreviewMode.value.DISABLED",
            "jei.config.client.bookmarkList.bookmarkPreviewMode.value.SHIFT",
            "jei.config.client.bookmarkList.bookmarkPreviewMode.value.ALWAYS",
        ],
        1,
    );
    // Search.
    let d = Modes::default();
    for (key, jei, default) in [
        ("search_mod_name", "modNameSearchMode", d.mod_name),
        ("search_tag", "tagSearchMode", d.tag),
        ("search_tooltip", "tooltipSearchMode", d.tooltip),
        ("search_color", "colorSearchMode", d.color),
        ("search_identifier", "identifierSearchMode", d.id),
        ("search_creative_tab", "creativeTabSearchMode", d.tab),
    ] {
        let idx = match default {
            SearchMode::Enabled => 0,
            SearchMode::RequirePrefix => 1,
            SearchMode::Disabled => 2,
        };
        choice(r, key, &format!("jei.config.client.search.{jei}"), &format!("jei.config.client.search.{jei}.description"), &SEARCH_MODES, idx);
    }
    // Tooltips.
    toggle(r, "nombre_mod", "jei.config.modIdFormat.modName.modNameFormat", "jei_horizon.setting.nombre_mod.tooltip", true);
    // Search completion (0.4.1).
    toggle(r, "search_completion", "jei.config.client.search.searchCompletionEnabled", "jei.config.client.search.searchCompletionEnabled.description", true);
    range(r, "search_completion_rows", "jei.config.client.search.maxSearchCompletionRows", "jei.config.client.search.maxSearchCompletionRows.description", 1.0, 50.0, 9.0);
    // Recipes (0.4.1): the recipe screen's size and columns, sorting, tag recipes.
    range(r, "recipe_gui_width", "jei.config.client.recipes.recipeGuiWidth", "jei.config.client.recipes.recipeGuiWidth.description", 198.0, 1000.0, 198.0);
    range(r, "recipe_gui_height", "jei.config.client.recipes.recipeGuiHeight", "jei.config.client.recipes.recipeGuiHeight.description", 175.0, 1000.0, 350.0);
    range(r, "recipe_gui_columns", "jei.config.client.recipes.maxRecipeGuiColumns", "jei.config.client.recipes.maxRecipeGuiColumns.description", 1.0, 10.0, 2.0);
    toggle(r, "recipe_sort_bookmarks", "jei.config.client.recipes.recipeSortingBookmarks", "jei.config.client.recipes.recipeSortingBookmarks.description", true);
    toggle(r, "recipe_sort_craftable", "jei.config.client.recipes.recipeSortingCraftable", "jei.config.client.recipes.recipeSortingCraftable.description", true);
    toggle(r, "show_tag_recipes", "jei.config.client.recipes.showTagRecipesEnabled", "jei.config.client.recipes.showTagRecipesEnabled.description", true);
    // Cheating.
    toggle(r, "trampa_pila", "jei_horizon.setting.trampa_pila", "jei_horizon.setting.trampa_pila.tooltip", false);
    choice(
        r,
        "give_mode",
        "jei.config.client.cheating.giveMode",
        "jei.config.client.cheating.giveMode.description",
        &["jei_horizon.givemode.inventory", "jei_horizon.givemode.mouse_pickup"],
        1,
    );
}

/// 0.4.1: the recipe screen's settings: width, highest height, most columns.
pub fn recipe_gui(host: &dyn ClientHost) -> (f32, f32, usize) {
    let w = host.setting_f64("recipe_gui_width").map_or(198.0, |v| v.round().max(198.0) as f32);
    let h = host.setting_f64("recipe_gui_height").map_or(350.0, |v| v.round().max(175.0) as f32);
    let c = host.setting_f64("recipe_gui_columns").map_or(2, |v| v.round().clamp(1.0, 10.0) as usize);
    (w, h, c)
}

/// 0.4.1: JEI's recipe sorter stages (bookmarked first, craftable first).
pub fn sort_bookmarks(host: &dyn ClientHost) -> bool {
    host.setting_bool("recipe_sort_bookmarks").unwrap_or(true)
}
pub fn sort_craftable(host: &dyn ClientHost) -> bool {
    host.setting_bool("recipe_sort_craftable").unwrap_or(true)
}
pub fn show_tag_recipes(host: &dyn ClientHost) -> bool {
    host.setting_bool("show_tag_recipes").unwrap_or(true)
}
pub fn search_completion(host: &dyn ClientHost) -> bool {
    host.setting_bool("search_completion").unwrap_or(true)
}
pub fn search_completion_rows(host: &dyn ClientHost) -> usize {
    host.setting_f64("search_completion_rows").map_or(9, |v| v.round().clamp(1.0, 50.0) as usize)
}
/// 0.4.1: `bookmarkPreviewMode`: 0 disabled, 1 while Shift is held, 2 always.
pub fn bookmark_preview(host: &dyn ClientHost) -> u32 {
    host.setting_choice("bookmark_preview").unwrap_or(1).min(2)
}

/// `giveMode`: true puts cheated items on the cursor (JEI's default, `MOUSE_PICKUP`).
pub fn give_to_cursor(host: &dyn ClientHost) -> bool {
    host.setting_choice("give_mode").unwrap_or(1) == 1
}

/// The search modes the player picked.
pub fn search_modes(host: &dyn ClientHost) -> Modes {
    let d = Modes::default();
    Modes {
        mod_name: SearchMode::from_choice(host.setting_choice("search_mod_name"), d.mod_name),
        tag: SearchMode::from_choice(host.setting_choice("search_tag"), d.tag),
        tooltip: SearchMode::from_choice(host.setting_choice("search_tooltip"), d.tooltip),
        color: SearchMode::from_choice(host.setting_choice("search_color"), d.color),
        id: SearchMode::from_choice(host.setting_choice("search_identifier"), d.id),
        tab: SearchMode::from_choice(host.setting_choice("search_creative_tab"), d.tab),
    }
}

/// `drawBackground`: 0 none, 1 background, 2 border only, 3 background with grid.
pub fn background(host: &dyn ClientHost) -> u32 {
    host.setting_choice("draw_background").unwrap_or(0).min(3)
}

/// `navigationVisibility`: 0 always, 1 auto hide, 2 hidden.
pub fn navigation(host: &dyn ClientHost) -> u32 {
    host.setting_choice("navigation_visibility").unwrap_or(0).min(2)
}

pub fn max_rows(host: &dyn ClientHost) -> usize {
    host.setting_f64("max_rows").map_or(16, |v| v.round().clamp(1.0, 100.0) as usize)
}

pub fn max_columns(host: &dyn ClientHost) -> usize {
    host.setting_f64("max_columns").map_or(9, |v| v.round().clamp(2.0, 100.0) as usize)
}

pub fn bookmarks_to_front(host: &dyn ClientHost) -> bool {
    host.setting_choice("bookmark_position") == Some(1)
}
