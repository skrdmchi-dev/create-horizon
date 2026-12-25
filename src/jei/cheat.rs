//! Cheat mode, with no game calls: what a click on an item does, the messages between the
//! client and the mod's server side, and the commands used on a server without this mod.
//!
//! How items are given (the SDK path chosen):
//! - The mod is `side = "both"`. Its server side answers two optional typed payloads:
//!   `jei_horizon:cheat` (client → server: ask, give or delete) and `jei_horizon:cheat_reply`
//!   (server → client). The server checks the player's permission itself (operator level 2 or
//!   creative, as JEI's default), gives with `PlayerRef::give_stack` (as `/give` does) and
//!   deletes the cursor stack with `item replace entity <uuid> player.cursor with air`.
//!   Single-player runs the same server side in the integrated server.
//! - On a server without this mod the payloads are absent (`UnsupportedPeer`): the client then
//!   sends `/give` as a chat command (what JEI does on servers without JEI); the server's own
//!   permission check decides, and refuses in chat when the player is not an operator.

use mod_api::*;

use crate::jei::recipes::Mode;

/// What a click on an item (in the list, the bookmarks or a recipe) does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickAction {
    /// Cheat mode is off: R (left) or U (right).
    Lookup(Mode),
    /// Cheat mode is on: give this many (the server deletes the cursor stack instead when the
    /// player holds one, as JEI does).
    Give(u32),
    /// Nothing (another button).
    Nothing,
}

/// JEI's cheat clicks: left or shift+click a full stack, right one item. With cheat mode off
/// a left click shows recipes and a right click uses.
pub fn click_action(cheat_on: bool, button: i32, shift: bool, max_stack: u32) -> ClickAction {
    let full = max_stack.max(1);
    match (cheat_on, button) {
        (false, 0) => ClickAction::Lookup(Mode::Recipes),
        (false, 1) => ClickAction::Lookup(Mode::Uses),
        (true, 0) => ClickAction::Give(full),
        (true, 1) if shift => ClickAction::Give(full),
        (true, 1) => ClickAction::Give(1),
        // 0.4.0: JEI's "Cheat One Stack (Alternate)": the middle button.
        (true, 2) => ClickAction::Give(full),
        _ => ClickAction::Nothing,
    }
}

/// What the client asks the server.
pub const ACT_QUERY: i32 = 0;
pub const ACT_GIVE: i32 = 1;
/// A click on the list's empty space: delete the cursor stack if there is one.
pub const ACT_DELETE: i32 = 2;
/// 0.4.1: JEI's `giveMode = MOUSE_PICKUP`: give onto the cursor (as if picked up from a
/// slot) instead of into the inventory. A 0.4.0 server ignores this action.
pub const ACT_GIVE_CURSOR: i32 = 3;

/// The server's answers.
pub const REPLY_ALLOWED: i32 = 0;
pub const REPLY_DENIED: i32 = 1;
pub const REPLY_GIVEN: i32 = 2;
pub const REPLY_DELETED: i32 = 3;
pub const REPLY_FAILED: i32 = 4;

/// Client → server (`jei_horizon:cheat`).
#[derive(Clone, Debug, PartialEq, PayloadCodec)]
pub struct CheatRequest {
    pub action: VarInt,
    /// The item id (`minecraft:stone`), empty for a query or a delete.
    pub item: String,
    pub count: VarInt,
    /// Whether the click was a right click: on a refusal the client looks up uses.
    pub uses: bool,
}

/// Server → client (`jei_horizon:cheat_reply`).
#[derive(Clone, Debug, PartialEq, PayloadCodec)]
pub struct CheatReply {
    pub status: VarInt,
    /// The request's item and button, echoed so a refused give can fall back to a lookup.
    pub item: String,
    pub uses: bool,
}

/// Client → server (`jei_horizon:cheat_slot`, 0.3.2): an ingredient dragged onto a slot.
/// A separate payload so a 0.3.1 server (which lacks it) answers `UnsupportedPeer` and the
/// client falls back to an ordinary give.
#[derive(Clone, Debug, PartialEq, PayloadCodec)]
pub struct CheatSlotRequest {
    /// The item uid, as `CheatRequest::item`.
    pub item: String,
    pub count: VarInt,
    /// The open menu's container id as the client sees it (0: the player's inventory), so the
    /// server acts only on the same menu.
    pub container: VarInt,
    /// The slot's index in that menu.
    pub menu_slot: VarInt,
    /// The player's inventory number when the slot is the player's own (else -1).
    pub inventory: VarInt,
}

/// Where a slot drop puts the item, decided on the server from what it knows of the slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotPlace {
    /// `PlayerRef::set_inventory_slot` with this number.
    Inventory(u32),
    /// `PlayerRef::set_ender_chest_slot`.
    Ender(u32),
    /// A block's container slot, by command (`item replace block`), as vanilla chests,
    /// barrels, hoppers… have no SDK write.
    Block { pos: [i32; 3], slot: usize },
    /// Somewhere a drop can't write: an ordinary give to the inventory instead.
    Give,
}

/// Player inventory numbers a drop writes straight into: the main inventory and the off hand.
/// Armour slots (36–39) take a plain give, since writing there skips the slot's item check.
pub fn direct_inventory_slot(i: u32) -> bool {
    i <= 35 || i == 40
}

/// The `/item replace entity @s <slot>` name of player inventory number `i`, for a server
/// without this mod; None for the armour slots (see `direct_inventory_slot`).
pub fn inventory_slot_name(i: u32) -> Option<String> {
    match i {
        0..=8 => Some(format!("hotbar.{i}")),
        9..=35 => Some(format!("inventory.{}", i - 9)),
        40 => Some("weapon.offhand".to_string()),
        _ => None,
    }
}

/// The command a client on a server without this mod sends for a drop on its own empty
/// inventory slot `i` (the server checks the operator level, as for `/give`).
pub fn slot_fallback_command(i: u32, item: &str, count: u32) -> Option<String> {
    let slot = inventory_slot_name(i)?;
    Some(format!("/item replace entity @s {slot} with {item} {count}"))
}

/// Server side: put `item` × `count` in a block's container slot, only if it is empty, run at
/// the player so the block is looked up in their dimension.
pub fn block_slot_command(uuid: u128, pos: [i32; 3], slot: usize, item: &str, count: u32) -> String {
    let [x, y, z] = pos;
    format!(
        "execute as {} at @s unless items block {x} {y} {z} container.{slot} * run item replace block {x} {y} {z} container.{slot} with {item} {count}",
        uuid_string(uuid)
    )
}

/// The server's rule: an operator (level 2, the `/give` level) or a creative player.
pub fn may_cheat(permission_level: Option<u8>, creative: Option<bool>) -> bool {
    permission_level.unwrap_or(0) >= 2 || creative.unwrap_or(false)
}

/// The most one request may give: one stack, as JEI's clicks never give more.
pub fn clamp_count(count: i32, max_stack: u32) -> u32 {
    (count.max(1) as u32).min(max_stack.max(1))
}

/// A UUID in the hyphenated form commands take as an entity selector.
pub fn uuid_string(uuid: u128) -> String {
    let h = format!("{uuid:032x}");
    format!("{}-{}-{}-{}-{}", &h[0..8], &h[8..12], &h[12..16], &h[16..20], &h[20..32])
}

/// Server side: whether the player holds a stack on the cursor (run as the console, so the
/// player's chat sees nothing).
pub fn holding_check_command(uuid: u128) -> String {
    format!("execute if items entity {} player.cursor *", uuid_string(uuid))
}

/// Server side: empty the player's cursor.
pub fn delete_command(uuid: u128) -> String {
    format!("item replace entity {} player.cursor with minecraft:air", uuid_string(uuid))
}

/// Commands for a server without this mod, sent from the client in this order: give only when
/// the cursor is empty, then delete the cursor stack when there is one (so one click never
/// does both). Both need the operator level the server checks.
pub fn fallback_commands(item: &str, count: u32) -> [String; 2] {
    [
        format!("/execute unless items entity @s player.cursor * run give @s {item} {count}"),
        "/execute if items entity @s player.cursor * run item replace entity @s player.cursor with minecraft:air".to_string(),
    ]
}

/// 0.4.1: server side: put `item` x `count` on the player's cursor, only when it is empty
/// (Horizon's SDK reads the carried stack but has no write, so the vanilla command does it).
pub fn cursor_give_command(uuid: u128, item: &str, count: u32) -> String {
    let u = uuid_string(uuid);
    format!("execute unless items entity {u} player.cursor * run item replace entity {u} player.cursor with {item} {count}")
}

/// 0.4.1: `fallback_commands` for the cursor give mode on a server without this mod.
pub fn fallback_cursor_commands(item: &str, count: u32) -> [String; 2] {
    [
        format!("/execute unless items entity @s player.cursor * run item replace entity @s player.cursor with {item} {count}"),
        fallback_commands("", 0)[1].clone(),
    ]
}

/// The one command for a click on empty list space on a server without this mod.
pub fn fallback_delete_command() -> String {
    fallback_commands("", 0)[1].clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clicks_map_to_lookups_or_amounts() {
        // Cheat mode off: R / U.
        assert_eq!(click_action(false, 0, false, 64), ClickAction::Lookup(Mode::Recipes));
        assert_eq!(click_action(false, 1, true, 64), ClickAction::Lookup(Mode::Uses));
        assert_eq!(click_action(false, 2, false, 64), ClickAction::Nothing);
        // Cheat mode on: left = full stack, right = one, shift+right = full stack.
        assert_eq!(click_action(true, 0, false, 64), ClickAction::Give(64));
        assert_eq!(click_action(true, 0, true, 16), ClickAction::Give(16));
        assert_eq!(click_action(true, 1, false, 64), ClickAction::Give(1));
        assert_eq!(click_action(true, 1, true, 64), ClickAction::Give(64));
        assert_eq!(click_action(true, 0, false, 1), ClickAction::Give(1), "a sword's full stack is one");
        assert_eq!(click_action(true, 0, false, 0), ClickAction::Give(1), "an unknown size gives one");
        assert_eq!(click_action(true, 2, false, 64), ClickAction::Give(64), "middle click: a full stack");
        assert_eq!(click_action(true, 3, false, 64), ClickAction::Nothing);
    }

    #[test]
    fn server_rules_and_commands() {
        assert!(may_cheat(Some(2), Some(false)));
        assert!(may_cheat(Some(4), None));
        assert!(may_cheat(Some(0), Some(true)), "creative may");
        assert!(!may_cheat(Some(1), Some(false)));
        assert!(!may_cheat(None, None));
        assert_eq!(clamp_count(500, 64), 64);
        assert_eq!(clamp_count(-3, 64), 1);
        assert_eq!(clamp_count(5, 0), 1);
        let u = 0x0123_4567_89ab_cdef_0011_2233_4455_6677u128;
        assert_eq!(uuid_string(u), "01234567-89ab-cdef-0011-223344556677");
        assert_eq!(uuid_string(1), "00000000-0000-0000-0000-000000000001");
        assert!(delete_command(1).ends_with("player.cursor with minecraft:air"));
        let [give, del] = fallback_commands("minecraft:stone", 64);
        assert_eq!(give, "/execute unless items entity @s player.cursor * run give @s minecraft:stone 64");
        assert!(del.starts_with("/execute if items entity @s player.cursor * run item replace"));
        assert_eq!(fallback_delete_command(), del);
        assert_eq!(
            cursor_give_command(1, "minecraft:stone", 64),
            "execute unless items entity 00000000-0000-0000-0000-000000000001 player.cursor * run item replace entity 00000000-0000-0000-0000-000000000001 player.cursor with minecraft:stone 64"
        );
        let [cg, cd] = fallback_cursor_commands("minecraft:stone", 1);
        assert_eq!(cg, "/execute unless items entity @s player.cursor * run item replace entity @s player.cursor with minecraft:stone 1");
        assert_eq!(cd, del);
    }

    #[test]
    fn slot_drops() {
        assert!(direct_inventory_slot(0) && direct_inventory_slot(35) && direct_inventory_slot(40));
        assert!(!direct_inventory_slot(36) && !direct_inventory_slot(39) && !direct_inventory_slot(41));
        assert_eq!(inventory_slot_name(0).as_deref(), Some("hotbar.0"));
        assert_eq!(inventory_slot_name(8).as_deref(), Some("hotbar.8"));
        assert_eq!(inventory_slot_name(9).as_deref(), Some("inventory.0"));
        assert_eq!(inventory_slot_name(35).as_deref(), Some("inventory.26"));
        assert_eq!(inventory_slot_name(40).as_deref(), Some("weapon.offhand"));
        assert_eq!(inventory_slot_name(37), None);
        assert_eq!(slot_fallback_command(10, "minecraft:stone", 64).as_deref(), Some("/item replace entity @s inventory.1 with minecraft:stone 64"));
        assert_eq!(slot_fallback_command(38, "minecraft:stone", 1), None);
        assert_eq!(
            block_slot_command(1, [1, -2, 3], 4, "minecraft:dirt", 16),
            "execute as 00000000-0000-0000-0000-000000000001 at @s unless items block 1 -2 3 container.4 * run item replace block 1 -2 3 container.4 with minecraft:dirt 16"
        );
    }
}
