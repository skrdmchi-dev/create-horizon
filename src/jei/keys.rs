//! 0.4.0: JEI's key bindings (`InternalKeyMappings`), with JEI's ids, labels, categories and
//! default keys, registered on Options > Controls so the player can rebind them there.
//!
//! JEI's mouse bindings (click = recipe, right click = uses, Shift+click on a recipe bookmark…)
//! stay fixed in the input code: Horizon's key mappings are read here by key name only.

use mod_api::*;

/// Shift, control and alt, in GLFW's encoding.
pub const SHIFT: u32 = 1;
pub const CTRL: u32 = 2;
pub const ALT: u32 = 4;

/// One JEI key binding: its id (`key.jei.<id>` is its label), default key and modifiers, and
/// the `key.category.jei.<category>` it is listed under. `None` is unbound, as in JEI.
pub struct JeiKey {
    pub id: &'static str,
    pub key: Option<&'static str>,
    pub mods: u32,
    pub category: &'static str,
    pub gui: bool,
}

const fn k(id: &'static str, key: Option<&'static str>, mods: u32, category: &'static str) -> JeiKey {
    JeiKey { id, key, mods, category, gui: true }
}

/// JEI 26.3's keyboard bindings, in the order and with the defaults of `InternalKeyMappings`.
pub const KEYS: &[JeiKey] = &[
    // JEI (Overlays)
    k("toggleOverlay", Some("o"), CTRL, "overlays"),
    k("focusSearch", Some("f"), CTRL, "overlays"),
    k("previousPage", None, 0, "overlays"),
    k("nextPage", None, 0, "overlays"),
    k("toggleBookmarkOverlay", None, 0, "overlays"),
    // JEI (Hovering With Mouse)
    k("bookmark", Some("a"), 0, "mouse.hover"),
    k("showRecipe", Some("r"), 0, "mouse.hover"),
    k("showUses", Some("u"), 0, "mouse.hover"),
    k("transferRecipeGui", None, 0, "mouse.hover"),
    k("maxTransferRecipeGui", None, 0, "mouse.hover"),
    // 0.4.1: JEI's "Share Item to Chat" (unbound in JEI too).
    k("shareToChat", None, 0, "mouse.hover"),
    // JEI (Search Filter)
    k("previousSearch", Some("up"), ALT, "search"),
    k("nextSearch", Some("down"), ALT, "search"),
    // JEI (Cheat Mode)
    k("toggleCheatMode", None, 0, "cheat.mode"),
    // JEI (Edit Mode)
    k("toggleEditMode", None, 0, "edit.mode"),
    // JEI (Recipes)
    k("recipeBack", Some("backspace"), 0, "recipe.gui"),
    // 0.4.1: "Next Recipe" (unbound in JEI) and "Pause Recipe Ingredient Cycling" (left Shift).
    k("recipeForward", None, 0, "recipe.gui"),
    k("previousRecipePage", Some("page.up"), 0, "recipe.gui"),
    k("nextRecipePage", Some("page.down"), 0, "recipe.gui"),
    k("previousCategory", Some("page.up"), SHIFT, "recipe.gui"),
    k("nextCategory", Some("page.down"), SHIFT, "recipe.gui"),
    k("closeRecipeGui", Some("escape"), 0, "recipe.gui"),
    k("pauseRecipeCycling", Some("left.shift"), 0, "recipe.gui"),
    // JEI (Dev Tools)
    k("copy.recipe.id", None, 0, "dev.tools"),
];

/// Horizon key-mapping ids allow `.`, `_` and `-`; JEI's `copy.recipe.id` keeps its name.
fn mapping_id(id: &str) -> String {
    id.to_string()
}

pub fn register(r: &mut dyn Registrar) {
    for key in KEYS {
        let default = key.key.map_or_else(|| "key.keyboard.unknown".to_string(), |n| format!("key.keyboard.{n}"));
        r.register_key_mapping(
            KeyRegistration::new(&mapping_id(key.id), &default)
                .label(&format!("key.jei.{}", key.id))
                .category(&format!("key.category.jei.{}", key.category))
                .modifiers(ClientModifiers::new(key.mods))
                .context(if key.gui { KeyConflictContext::Gui } else { KeyConflictContext::Universal }),
        );
    }
}

fn default_of(id: &str) -> Option<(String, u32)> {
    let k = KEYS.iter().find(|k| k.id == id)?;
    Some((k.key.map_or_else(|| "key.keyboard.unknown".to_string(), |n| format!("key.keyboard.{n}")), k.mods))
}

/// The key and modifiers binding `id` now: the player's choice on Controls, else JEI's default.
pub fn binding(host: &dyn ClientHost, id: &str) -> Option<(String, u32)> {
    let (key, mods) = match host.mod_key(crate::jei::MOD_ID, &mapping_id(id)) {
        Some((k, m)) => (k, m.bits),
        None => default_of(id)?,
    };
    if key.is_empty() || key == "key.keyboard.unknown" {
        return None;
    }
    Some((key, mods & (SHIFT | CTRL | ALT)))
}

/// Whether the key event `key` (`key.keyboard.o`) with `modifiers` is binding `id`, as JEI
/// matches them: the same key and exactly the binding's shift, control and alt.
pub fn is(host: &dyn ClientHost, id: &str, key: &str, modifiers: u32) -> bool {
    let full = if key.starts_with("key.") { key.to_string() } else { format!("key.keyboard.{key}") };
    binding(host, id).is_some_and(|(k, m)| k == full && m == modifiers & (SHIFT | CTRL | ALT))
}

/// A binding's name as JEI writes it in tooltips (`CTRL + O`), or `None` when unbound.
pub fn name(host: &dyn ClientHost, id: &str) -> Option<String> {
    let (key, mods) = binding(host, id)?;
    Some(combo(host, &key_name(&key), mods))
}

/// `CTRL + %s`-style combination from JEI's `jei.key.combo.*` strings.
pub fn combo(host: &dyn ClientHost, base: &str, mods: u32) -> String {
    let mut out = base.to_string();
    for (bit, k, f) in [(ALT, "jei.key.combo.alt", "ALT + %s"), (SHIFT, "jei.key.combo.shift", "SHIFT + %s"), (CTRL, "jei.key.combo.control", "CTRL + %s")] {
        if mods & bit != 0 {
            let pattern = host.translate(k).unwrap_or_else(|| f.to_string());
            out = pattern.replacen("%s", &out, 1).replacen("%1$s", &out, 1);
        }
    }
    out
}

/// `key.keyboard.page.up` → `PAGE UP`; one letter keys in capitals, as Controls shows them.
fn key_name(key: &str) -> String {
    let short = key.strip_prefix("key.keyboard.").or_else(|| key.strip_prefix("key.mouse.")).unwrap_or(key);
    short.replace('.', " ").to_uppercase()
}

/// JEI's names of the mouse buttons (`CLICK`, `RIGHT-CLICK`).
pub fn mouse_name(host: &dyn ClientHost, right: bool, mods: u32) -> String {
    let (k, f) = if right { ("jei.key.mouse.right", "RIGHT-CLICK") } else { ("jei.key.mouse.left", "CLICK") };
    combo(host, &host.translate(k).unwrap_or_else(|| f.to_string()), mods)
}

/// 0.4.1: whether binding `id`'s key is held now (JEI's `isDown`, for the pause key).
pub fn is_down(host: &dyn ClientHost, id: &str) -> bool {
    match binding(host, id) {
        Some((key, _)) => host.is_key_down(&key),
        None => false,
    }
}
