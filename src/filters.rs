//! `FilterItem`, `FilterItemStack` and the item attributes from Create 6.0.10: List Filters,
//! Attribute Filters and Package Filters, and what they let through.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock};

use mod_api::{ComponentId, Compound, Host, ItemKey, ItemResource, ItemStack, Tag};

use crate::crushing_recipes::CRUSHING;
use crate::fan_recipes::{HAUNTING, SPLASHING};
use crate::packages;
use crate::recipes::HeldItem;
use crate::persistence::{child, children, flag, get, int, list, put, put_bool, put_int, put_text, text};

pub const LIST: &str = "create:filter";
pub const ATTRIBUTE: &str = "create:attribute_filter";
pub const PACKAGE: &str = "create:package_filter";

const ITEMS: &str = "create:filter_items";
const RESPECT: &str = "create:filter_items_respect_nbt";
const DENY: &str = "create:filter_items_blacklist";
const MODE: &str = "create:attribute_filter_whitelist_mode";
const ATTRIBUTES: &str = "create:attribute_filter_matched_attributes";
/// The data these items carry, for the game to know.
pub const COMPONENTS: [&str; 5] = [ITEMS, RESPECT, DENY, MODE, ATTRIBUTES];

/// How many items a List Filter holds.
pub const SLOTS: usize = 18;

pub fn is_filter(id: &str) -> bool {
    [LIST, ATTRIBUTE, PACKAGE].contains(&id)
}

/// `AttributeFilterWhitelistMode`
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    #[default]
    Any,
    All,
    Deny,
}

impl Mode {
    fn name(self) -> &'static str {
        match self {
            Self::Any => "whitelist_disj",
            Self::All => "whitelist_conj",
            Self::Deny => "blacklist",
        }
    }

    fn named(name: &str) -> Self {
        [Self::All, Self::Deny].into_iter().find(|m| m.name() == name).unwrap_or_default()
    }
}

/// `SingletonItemAttribute`s, in Create's order.
const PLAIN: [&str; 18] = [
    "placeable",
    "consumable",
    "fluid_container",
    "enchanted",
    "max_enchanted",
    "renamed",
    "damaged",
    "badly_damaged",
    "not_stackable",
    "equipable",
    "furnace_fuel",
    "washable",
    "hauntable",
    "crushable",
    "smeltable",
    "smokable",
    "blastable",
    "compostable",
];

/// `DyeColor`: its name, and its colour in fireworks.
const COLORS: [(&str, i32); 16] = [
    ("white", 0xF0_F0F0),
    ("orange", 0xEB_8844),
    ("magenta", 0xC3_54CD),
    ("light_blue", 0x66_89D3),
    ("yellow", 0xDE_CF2A),
    ("lime", 0x41_CD34),
    ("pink", 0xD8_8198),
    ("gray", 0x43_4343),
    ("light_gray", 0xAB_ABAB),
    ("cyan", 0x28_7697),
    ("purple", 0x7B_2FBE),
    ("blue", 0x25_3192),
    ("brown", 0x51_301A),
    ("green", 0x3B_511A),
    ("red", 0xB3_312C),
    ("black", 0x1E_1B1B),
];

/// `ItemAttribute`
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Attribute {
    Plain(&'static str),
    Tag(String),
    Group(String),
    AddedBy(String),
    Enchant(String),
    Shulker(&'static str),
    Color(&'static str),
    Fluid(String),
    Name(String),
    Author(String),
    Copy(i32),
}

impl Attribute {
    fn kind(&self) -> &'static str {
        match self {
            Self::Plain(name) => name,
            Self::Tag(_) => "in_tag",
            Self::Group(_) => "in_item_group",
            Self::AddedBy(_) => "added_by",
            Self::Enchant(_) => "has_enchant",
            Self::Shulker(_) => "shulker_fill_level",
            Self::Color(_) => "has_color",
            Self::Fluid(_) => "has_fluid",
            Self::Name(_) => "has_name",
            Self::Author(_) => "book_author",
            Self::Copy(_) => "book_copy",
        }
    }

    /// `getTranslationKey`
    pub fn key(&self) -> &'static str {
        match self {
            Self::Shulker(_) => "shulker_level",
            Self::Color(_) => "color",
            Self::Copy(0) => "book_copy_original",
            Self::Copy(1) => "book_copy_first",
            Self::Copy(2) => "book_copy_second",
            Self::Copy(_) => "book_copy_tattered",
            _ => self.kind(),
        }
    }

    fn write(&self) -> Compound {
        let mut c = Compound::new();
        put_text(&mut c, "type", &format!("create:{}", self.kind()));
        match self {
            Self::Plain(_) => put(&mut c, "value", Tag::Compound(Compound::new())),
            Self::Copy(generation) => put_int(&mut c, "value", *generation),
            Self::Shulker(v) | Self::Color(v) => put_text(&mut c, "value", v),
            Self::Tag(v)
            | Self::Group(v)
            | Self::AddedBy(v)
            | Self::Enchant(v)
            | Self::Fluid(v)
            | Self::Name(v)
            | Self::Author(v) => put_text(&mut c, "value", v),
        }
        c
    }

    fn read(c: &Compound) -> Option<Self> {
        let kind = text(c, "type")?;
        let kind = kind.strip_prefix("create:").unwrap_or(&kind);
        if let Some(plain) = PLAIN.into_iter().find(|p| *p == kind) {
            return Some(Self::Plain(plain));
        }
        if kind == "book_copy" {
            return int(c, "value").map(Self::Copy);
        }
        let value = text(c, "value")?;
        Some(match kind {
            "in_tag" => Self::Tag(value),
            "in_item_group" => Self::Group(value),
            "added_by" => Self::AddedBy(value),
            "has_enchant" => Self::Enchant(value),
            "shulker_fill_level" => Self::Shulker(LEVELS.into_iter().find(|l| *l == value)?),
            "has_color" => Self::Color(COLORS.iter().find(|c| c.0 == value)?.0),
            "has_fluid" => Self::Fluid(value),
            "has_name" => Self::Name(value),
            "book_author" => Self::Author(value),
            _ => return None,
        })
    }

    /// `appliesTo`
    pub fn applies(&self, host: &dyn Host, stack: &ItemStack) -> bool {
        match self {
            Self::Plain(name) => plain(host, stack, name),
            Self::Tag(tag) => {
                let key = mod_api::Identifier::parse(tag).ok().and_then(|id| host.tags().key(&id));
                key.is_some_and(|k| host.tags().is_in_tag(stack.item(), k) == Some(true))
            }
            Self::Group(id) => in_groups(host, stack).iter().any(|g| g == id),
            Self::AddedBy(id) => added_by(host, stack).as_ref() == Some(id),
            Self::Enchant(id) => enchantments(stack).iter().any(|e| e.0 == *id),
            Self::Shulker(level) => shulker_level(host, stack) == Some(*level),
            Self::Color(name) => colors(host, stack).contains(name),
            Self::Fluid(id) => fluid(&id_of(host, stack)) == Some(id.as_str()),
            Self::Name(name) => custom_name(host, stack).unwrap_or_default() == *name,
            Self::Author(name) => book(host, stack).map(|b| b.0).unwrap_or_default() == *name,
            Self::Copy(generation) => book(host, stack).is_some_and(|b| b.1 == *generation),
        }
    }

    /// `getAllAttributes`
    pub fn all(host: &dyn Host, stack: &ItemStack) -> Vec<Self> {
        let mut all: Vec<_> = PLAIN.into_iter().filter(|p| plain(host, stack, p)).map(Self::Plain).collect();
        let tags = host.tags();
        let names = tags.item_tags(stack.item()).unwrap_or_default().into_iter().filter_map(|t| tags.name(t));
        all.extend(names.map(|n| Self::Tag(n.to_string())));
        all.extend(in_groups(host, stack).into_iter().map(Self::Group));
        all.extend(added_by(host, stack).map(Self::AddedBy));
        all.extend(enchantments(stack).into_iter().map(|e| Self::Enchant(e.0)));
        all.extend(shulker_level(host, stack).map(Self::Shulker));
        all.extend(colors(host, stack).into_iter().map(Self::Color));
        all.extend(fluid(&id_of(host, stack)).map(|f| Self::Fluid(f.to_owned())));
        all.extend(custom_name(host, stack).filter(|n| !n.is_empty()).map(Self::Name));
        if let Some((author, generation)) = book(host, stack) {
            all.extend(Some(author).filter(|a| !a.is_empty()).map(Self::Author));
            all.push(Self::Copy(generation));
        }
        all
    }
}

fn id_of(host: &dyn Host, stack: &ItemStack) -> String {
    stack.item().id(host).to_string()
}

fn component(host: &dyn Host, stack: &ItemStack, id: &str) -> Option<Tag> {
    ItemResource::of(stack).value(host, &ComponentId::new(id)?)
}

/// `EnchantmentHelper.getEnchantmentsForCrafting`
fn enchantments(stack: &ItemStack) -> Vec<(String, u32)> {
    let own = stack.enchantments();
    if own.is_empty() { stack.stored_enchantments() } else { own }
}

/// `Enchantment.getMaxLevel` in the game's own data: only clients are told of others.
fn max_level(id: &str) -> u32 {
    match id.strip_prefix("minecraft:").unwrap_or(id) {
        "bane_of_arthropods" | "density" | "efficiency" | "impaling" | "power" | "sharpness" | "smite" => 5,
        "blast_protection" | "breach" | "feather_falling" | "fire_protection" | "piercing" => 4,
        "projectile_protection" | "protection" => 4,
        "depth_strider" | "fortune" | "looting" | "loyalty" | "luck_of_the_sea" | "lunge" | "lure" => 3,
        "quick_charge" | "respiration" | "riptide" | "soul_speed" | "sweeping_edge" => 3,
        "swift_sneak" | "thorns" | "unbreaking" | "wind_burst" => 3,
        "fire_aspect" | "frost_walker" | "knockback" | "punch" => 2,
        _ => 1,
    }
}

/// What a bucket holds: only these have a tank in Create.
fn fluid(id: &str) -> Option<&'static str> {
    Some(match id {
        "minecraft:bucket" => "minecraft:empty",
        "minecraft:water_bucket" => "minecraft:water",
        "minecraft:lava_bucket" => "minecraft:lava",
        "minecraft:milk_bucket" => "minecraft:milk",
        "create:honey_bucket" => "create:honey",
        "create:chocolate_bucket" => "create:chocolate",
        _ => return None,
    })
}

/// Facts that belong to an item, whatever data the stack has. Looking them up is slow.
type Known = HashMap<(&'static str, ItemKey), bool>;
static KNOWN: Mutex<Option<Known>> = Mutex::new(None);

fn known(name: &'static str, item: ItemKey, find: impl FnOnce() -> bool) -> bool {
    let lock = || KNOWN.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = lock().as_ref().and_then(|k| k.get(&(name, item)).copied()) {
        return found;
    }
    let found = find();
    lock().get_or_insert_default().insert((name, item), found);
    found
}

fn in_table<T>(table: &[(&'static str, T)], id: &str) -> bool {
    table.binary_search_by(|r| r.0.cmp(id)).is_ok()
}

fn plain(host: &dyn Host, stack: &ItemStack, name: &'static str) -> bool {
    let item = stack.item();
    let recipe = |kind: &str| {
        host.recipes_of_type(kind).iter().any(|r| r.ingredients.first().is_some_and(|i| i.test(host, stack)))
    };
    let max_damage = || {
        match component(host, stack, "minecraft:max_damage") {
            Some(Tag::Int(n)) => n.max(0) as u32,
            _ => 0,
        }
    };
    match name {
        "placeable" => host.item_block(item).is_some_and(|b| host.block_item(b).is_some_and(|i| i == item) || b.id(host).to_string() != "minecraft:air"),
        "consumable" => component(host, stack, "minecraft:food").is_some(),
        "fluid_container" => fluid(&id_of(host, stack)).is_some(),
        "enchanted" => !stack.enchantments().is_empty(),
        "max_enchanted" => stack.enchantments().iter().any(|(id, level)| {
            max_level(id) <= *level
        }),
        "renamed" => custom_name(host, stack).is_some(),
        "damaged" => max_damage() > 0 && stack.is_damaged(),
        "badly_damaged" => {
            let max = max_damage();
            max > 0 && stack.is_damaged() && stack.damage() as f32 / max as f32 > 0.75
        }
        "not_stackable" => host.max_stack_size(item).unwrap_or(64) <= 1 || max_damage() > 0 && stack.is_damaged(),
        "equipable" => {
            let slot = ItemResource::of(stack).equippable_slot(host);
            slot.is_some_and(|s| s != "mainhand" && s != "offhand")
        }
        "furnace_fuel" => host.item_burn_time(item).is_some_and(|t| t > 0),
        "washable" => in_table(SPLASHING, &id_of(host, stack)),
        "hauntable" => in_table(HAUNTING, &id_of(host, stack)),
        "crushable" => {
            let id = id_of(host, stack);
            CRUSHING.binary_search_by(|r| r.0.cmp(&id)).is_ok() || crate::millstone::recipe(&id).is_some()
        }
        "smeltable" => known(name, item, || recipe("minecraft:smelting")),
        "smokable" => known(name, item, || recipe("minecraft:smoking")),
        "blastable" => known(name, item, || recipe("minecraft:blasting")),
        "compostable" => host.item_compost_chance(item).is_some_and(|c| c > 0.0),
        _ => false,
    }
}

pub fn custom_name(host: &dyn Host, stack: &ItemStack) -> Option<String> {
    stack.components()?;
    stack.display_name_plain(host)
}

fn added_by(host: &dyn Host, stack: &ItemStack) -> Option<String> {
    ItemResource::of(stack).creator_mod_id(host)
}

/// Author and generation of a written book.
fn book(host: &dyn Host, stack: &ItemStack) -> Option<(String, i32)> {
    stack.components()?;
    let Tag::Compound(book) = component(host, stack, "minecraft:written_book_content")? else { return None };
    Some((text(&book, "author").unwrap_or_default(), int(&book, "generation").unwrap_or(0)))
}

/// `ShulkerLevels`
const LEVELS: [&str; 3] = ["empty", "partial", "full"];

fn shulker_level(host: &dyn Host, stack: &ItemStack) -> Option<&'static str> {
    if !id_of(host, stack).ends_with("shulker_box") {
        return None;
    }
    let inside = stack.contained_stacks(host);
    if inside.is_empty() {
        return component(host, stack, "minecraft:container_loot").is_none().then_some("empty");
    }
    let full = |s: &ItemStack| host.max_stack_size(s.item()).is_some_and(|max| s.count() == max);
    Some(if inside.len() >= 27 && inside.iter().all(full) { "full" } else { "partial" })
}

fn colors(host: &dyn Host, stack: &ItemStack) -> Vec<&'static str> {
    let id = id_of(host, stack);
    let path = id.split_once(':').map_or(id.as_str(), |(_, p)| p);
    let mut in_fireworks = HashSet::new();
    if path == "firework_rocket"
        && let Some(Tag::Compound(fireworks)) = component(host, stack, "minecraft:fireworks")
    {
        for burst in children(&fireworks, "explosions") {
            for key in ["colors", "fade_colors"] {
                if let Some(Tag::IntArray(list)) = get(burst, key) {
                    in_fireworks.extend(list.iter().copied());
                }
            }
        }
    }
    let named = |name: &str| path.strip_prefix(name).is_some_and(|rest| rest.starts_with('_'));
    COLORS.into_iter().filter(|(name, rgb)| named(name) || in_fireworks.contains(rgb)).map(|c| c.0).collect()
}

/// The creative tabs, each with the items on it.
struct Group {
    id: String,
    name: String,
    items: HashMap<ItemKey, Vec<ItemStack>>,
}
static GROUPS: Mutex<Option<Arc<Vec<Group>>>> = Mutex::new(None);

fn groups(host: &dyn Host) -> Arc<Vec<Group>> {
    let mut groups = GROUPS.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(groups) = &*groups {
        return groups.clone();
    }
    let Ok(tabs) = host.creative_tabs() else { return Arc::default() };
    // `CreativeModeTab.Type.CATEGORY`
    let special = ["minecraft:search", "minecraft:hotbar", "minecraft:inventory"];
    let tabs = tabs.tabs.iter().filter(|t| !special.contains(&t.id.to_string().as_str()));
    let all = tabs.map(|tab| {
        let mut items: HashMap<_, Vec<_>> = HashMap::new();
        for stack in &tab.display_items {
            items.entry(stack.item()).or_default().push(stack.clone());
        }
        Group { id: tab.id.to_string(), name: tab.display_name.clone(), items }
    });
    let all: Arc<Vec<_>> = Arc::new(all.collect());
    *groups = Some(all.clone());
    all
}

fn in_groups(host: &dyn Host, stack: &ItemStack) -> Vec<String> {
    let new = ItemStack::of(stack.item());
    let there = |g: &&Group| {
        g.items.get(&stack.item()).is_some_and(|all| all.iter().any(|s| s.same_components(stack) || s.same_components(&new)))
    };
    groups(host).iter().filter(there).map(|g| g.id.clone()).collect()
}

/// `getTranslationParameters`
pub fn parameter(host: &dyn mod_api::ClientHost, attribute: &Attribute) -> Option<String> {
    let words = |key: String, plain: &str| host.translate(&key).filter(|t| *t != key).unwrap_or_else(|| plain.to_owned());
    let dotted = |id: &str| id.replace([':', '/'], ".");
    Some(match attribute {
        Attribute::Plain(_) | Attribute::Copy(_) => return None,
        Attribute::Tag(id) => format!("#{id}"),
        Attribute::Group(id) => {
            groups(host).iter().find(|g| g.id == *id).map_or_else(|| "<none>".to_owned(), |g| g.name.clone())
        }
        Attribute::AddedBy(id) => {
            let mut letters = id.chars();
            letters.next().map(|c| c.to_uppercase().chain(letters).collect()).unwrap_or_default()
        }
        Attribute::Enchant(id) => words(format!("enchantment.{}", dotted(id)), id),
        Attribute::Shulker(level) => words(format!("create.item_attributes.shulker_level.{level}"), level),
        Attribute::Color(name) => words(format!("color.minecraft.{name}"), name),
        Attribute::Fluid(id) if id == "minecraft:empty" => words("block.minecraft.air".to_owned(), "Air"),
        Attribute::Fluid(id) if id.starts_with("minecraft:") => words(format!("block.{}", dotted(id)), id),
        Attribute::Fluid(id) => words(format!("fluid.{}", dotted(id)), id),
        Attribute::Name(name) | Attribute::Author(name) => name.clone(),
    })
}

/// `ItemAttribute.format`
pub fn describe(host: &dyn mod_api::ClientHost, attribute: &Attribute, inverted: bool) -> String {
    let key = format!("create.item_attributes.{}{}", attribute.key(), if inverted { ".inverted" } else { "" });
    let text = host.translate(&key).unwrap_or(key);
    text.replace("%1$s", &parameter(host, attribute).unwrap_or_default())
}

/// What a filter item is set to. A new one, without data, is none of these.
#[derive(Clone, Debug, PartialEq)]
pub enum Settings {
    List { items: Vec<Option<ItemStack>>, deny: bool, respect: bool },
    Attributes { mode: Mode, tests: Vec<(Attribute, bool)> },
    Address(String),
}

impl Settings {
    /// As the item's window shows it. None for any other item.
    pub fn of(host: &dyn Host, stack: &ItemStack) -> Option<Self> {
        let id = id_of(host, stack);
        if !is_filter(&id) {
            return None;
        }
        let saved = stack.to_saved_nbt(host).unwrap_or_default();
        let empty = Compound::new();
        let c = child(&saved, "components").unwrap_or(&empty);
        Some(match id.as_str() {
            LIST => {
                let mut items = vec![None; SLOTS];
                for entry in children(c, ITEMS) {
                    let slot = int(entry, "slot").and_then(|s| usize::try_from(s).ok());
                    if let Some(slot) = slot.and_then(|s| items.get_mut(s)) {
                        *slot = child(entry, "item").and_then(|i| ItemStack::from_saved_nbt(host, i));
                    }
                }
                Self::List { items, deny: flag(c, DENY), respect: flag(c, RESPECT) }
            }
            ATTRIBUTE => {
                let read = |e: &Compound| Some((Attribute::read(child(e, "attribute")?)?, flag(e, "inverted")));
                let mode = text(c, MODE).map_or(Mode::Any, |m| Mode::named(&m));
                Self::Attributes { mode, tests: children(c, ATTRIBUTES).filter_map(read).collect() }
            }
            _ => Self::Address(text(c, packages::ADDRESS).unwrap_or_default()),
        })
    }

    /// `saveData`
    pub fn write(&self, host: &dyn Host, stack: &ItemStack) -> Option<ItemStack> {
        let mut saved = stack.to_saved_nbt(host)?;
        let mut c = child(&saved, "components").cloned().unwrap_or_default();
        match self {
            Self::List { items, deny, respect } => {
                c.remove(&ITEMS.into());
                if items.iter().any(Option::is_some) {
                    let entries = items.iter().enumerate().filter_map(|(slot, item)| {
                        let mut entry = Compound::new();
                        put_int(&mut entry, "slot", slot as i32);
                        put(&mut entry, "item", Tag::Compound(item.as_ref()?.to_saved_nbt(host)?));
                        Some(entry)
                    });
                    put(&mut c, ITEMS, list(entries));
                }
                put_bool(&mut c, RESPECT, *respect);
                put_bool(&mut c, DENY, *deny);
            }
            Self::Attributes { mode, tests } => {
                put_text(&mut c, MODE, mode.name());
                let entries = tests.iter().map(|(attribute, inverted)| {
                    let mut entry = Compound::new();
                    put(&mut entry, "attribute", Tag::Compound(attribute.write()));
                    put_bool(&mut entry, "inverted", *inverted);
                    entry
                });
                put(&mut c, ATTRIBUTES, list(entries));
            }
            Self::Address(address) => put_text(&mut c, packages::ADDRESS, address),
        }
        put(&mut saved, "components", Tag::Compound(c));
        ItemStack::from_saved_nbt(host, &saved)
    }
}

/// `FilterItemStack`
#[derive(Debug)]
enum Test {
    Item(ItemStack),
    List { items: Vec<Test>, deny: bool, respect: bool },
    Attributes { mode: Mode, tests: Vec<(Attribute, bool)> },
    Address(String),
}

fn package_keys(host: &dyn Host) -> &'static HashSet<ItemKey> {
    static KEYS: OnceLock<HashSet<ItemKey>> = OnceLock::new();
    static NONE: OnceLock<HashSet<ItemKey>> = OnceLock::new();
    if let Some(keys) = KEYS.get() {
        return keys;
    }
    let find = |id: &str| host.item_key(&mod_api::Identifier::parse(id).ok()?);
    let keys: HashSet<_> = packages::all().filter_map(find).collect();
    if keys.is_empty() { NONE.get_or_init(HashSet::new) } else { KEYS.get_or_init(|| keys) }
}

impl Test {
    fn of(host: &dyn Host, filter: &ItemStack) -> Self {
        // `isComponentsPatchEmpty`: a filter nobody opened stands for itself.
        let settings = filter.components().and_then(|_| Settings::of(host, filter));
        match settings {
            None => Self::Item(filter.clone()),
            Some(Settings::List { items, deny, respect }) => {
                Self::List { items: items.iter().flatten().map(|i| Self::of(host, i)).collect(), deny, respect }
            }
            Some(Settings::Attributes { mode, tests }) => Self::Attributes { mode, tests },
            Some(Settings::Address(address)) => Self::Address(address),
        }
    }

    fn passes(&self, host: &dyn Host, stack: &ItemStack, exact: bool) -> bool {
        match self {
            Self::Item(filter) => same(host, filter, stack, exact),
            Self::List { items, deny, respect } => items.iter().any(|i| i.passes(host, stack, *respect)) != *deny,
            Self::Attributes { mode, tests } => {
                decide(*mode, tests.iter().map(|(a, inverted)| a.applies(host, stack) != *inverted))
            }
            Self::Address(address) => {
                package_keys(host).contains(&stack.item()) && {
                    let to = packages::address(host, stack).unwrap_or_default();
                    crate::chain_conveyor::match_address(&to, address)
                }
            }
        }
    }

    fn passes_fluid(&self, host: &dyn Host, fluid: &str) -> bool {
        match self {
            Self::Item(filter) => {
                let held = HeldItem::of(host, filter);
                crate::spout_hooks::emptied_item(&held).is_some_and(|e| e.1 == fluid)
            }
            Self::List { items, deny, .. } => items.iter().any(|i| i.passes_fluid(host, fluid)) != *deny,
            Self::Attributes { .. } | Self::Address(_) => false,
        }
    }
}

/// `AttributeFilterItemStack.test`
fn decide(mode: Mode, mut matches: impl Iterator<Item = bool>) -> bool {
    match mode {
        Mode::Any => matches.any(|m| m),
        Mode::All => matches.all(|m| m),
        Mode::Deny => !matches.any(|m| m),
    }
}

/// `FilterItem.testDirect`
fn same(host: &dyn Host, filter: &ItemStack, stack: &ItemStack, exact: bool) -> bool {
    if exact {
        return filter.same_item(stack) && filter.same_components(stack);
    }
    filter.same_item(stack) || {
        let packages = package_keys(host);
        packages.contains(&filter.item()) && packages.contains(&stack.item())
    }
}

/// Filters that were read lately, the last one used first.
static READ: Mutex<Vec<(ItemStack, Arc<Test>)>> = Mutex::new(Vec::new());
const REMEMBERED: usize = 64;

fn read_filters() -> MutexGuard<'static, Vec<(ItemStack, Arc<Test>)>> {
    READ.lock().unwrap_or_else(|e| e.into_inner())
}

fn resolve(host: &dyn Host, filter: &ItemStack) -> Arc<Test> {
    let same = |f: &(ItemStack, Arc<Test>)| f.0.same_item(filter) && f.0.same_components(filter);
    {
        let mut read = read_filters();
        if let Some(at) = read.iter().position(same) {
            if at > 0 {
                read.swap(at, at - 1);
            }
            return read[at.saturating_sub(1)].1.clone();
        }
    }
    let test = Arc::new(Test::of(host, filter));
    let mut read = read_filters();
    read.truncate(REMEMBERED - 1);
    read.push((filter.clone(), test.clone()));
    test
}

pub fn forget_world() {
    read_filters().clear();
    *KNOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *GROUPS.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

/// `FilterItemStack.test`: whether a stack gets through. Without a filter, all do.
pub fn test(host: &dyn Host, filter: Option<&ItemStack>, stack: &ItemStack) -> bool {
    let Some(filter) = filter else { return true };
    if filter.components().is_none() {
        return same(host, filter, stack, false);
    }
    resolve(host, filter).passes(host, stack, false)
}

/// The same for a new item of this kind.
pub fn test_id(host: &dyn Host, filter: Option<&ItemStack>, id: &str) -> bool {
    filter.is_none() || crate::make_stack(host, id, 1).is_some_and(|s| test(host, filter, &s))
}

/// The same for a fluid.
pub fn test_fluid(host: &dyn Host, filter: Option<&ItemStack>, fluid: &str) -> bool {
    filter.is_none_or(|f| resolve(host, f).passes_fluid(host, fluid))
}

/// `test`, as the machines take it that don't know the host.
pub fn lets(host: &dyn Host) -> impl Fn(&ItemStack, &ItemStack) -> bool + '_ {
    |filter, stack| test(host, Some(filter), stack)
}

/// A filter that also tests recipes: its data, if it has any.
fn data(filter: &HeldItem) -> Option<&ItemStack> {
    filter.data.as_deref().filter(|d| d.components().is_some())
}

/// Whether a new item with this name gets through.
pub fn passes_id(host: &dyn Host, filter: Option<&HeldItem>, id: &str) -> bool {
    filter.is_none_or(|f| f.item_id == id && data(f).is_none() || data(f).is_some_and(|d| test_id(host, Some(d), id)))
}

pub fn lets_id(host: &dyn Host) -> impl Fn(Option<&HeldItem>, &str) -> bool + '_ {
    |filter, id| passes_id(host, filter, id)
}

pub fn passes_fluid(host: &dyn Host, filter: Option<&HeldItem>, fluid: &str) -> bool {
    filter.is_none_or(|f| match data(f) {
        Some(d) => test_fluid(host, Some(d), fluid),
        None => crate::spout_hooks::emptied_item(f).is_some_and(|e| e.1 == fluid),
    })
}

/// `makeSummary`: each line with its colour.
pub fn summary(host: &dyn mod_api::ClientHost, stack: &ItemStack) -> Vec<(String, &'static str)> {
    let words = |key: &str| {
        let key = format!("create.gui.{key}");
        host.translate(&key).unwrap_or(key)
    };
    // Nothing is listed after the fourth.
    let listed = |title: String, lines: Vec<String>, color: &'static str| {
        if lines.is_empty() {
            return Vec::new();
        }
        let more = lines.len() > 4;
        let lines = lines.into_iter().take(4).map(|l| (format!("- {l}"), color));
        let end = more.then(|| ("- ...".to_owned(), "dark_gray"));
        std::iter::once((title, "gold")).chain(lines).chain(end).collect()
    };
    match Settings::of(host, stack) {
        Some(Settings::List { items, deny, .. }) => {
            let title = words(if deny { "filter.deny_list" } else { "filter.allow_list" });
            listed(title, items.iter().flatten().map(|i| host.hover_name(i)).collect(), "gray")
        }
        Some(Settings::Attributes { mode, tests }) => {
            let title = words(mode_key(mode));
            listed(title, tests.iter().map(|(a, inverted)| describe(host, a, *inverted)).collect(), "white")
        }
        Some(Settings::Address(address)) if !address.trim().is_empty() => vec![(address, "gold")],
        _ => Vec::new(),
    }
}

/// `appendHoverText`
pub fn item_tooltip(host: &dyn mod_api::ClientHost, event: &mut mod_api::ItemTooltipEvent<'_>) {
    if event.stack.components().is_none()
        || !is_filter(&id_of(host, event.stack))
        || host.is_key_down("key.keyboard.left.shift")
    {
        return;
    }
    let lines = summary(host, event.stack);
    if lines.is_empty() {
        return;
    }
    let package = id_of(host, event.stack) == PACKAGE;
    let plain = mod_api::Text::literal;
    let color = crate::stock_hooks::colored;
    event.lines.push((plain(" ".to_owned()), u32::MAX));
    for (text, shade) in lines {
        let text = color(plain(text), shade);
        let text = if package { color(plain("-> ".to_owned()), "gray").append(text) } else { text };
        event.lines.push((text, u32::MAX));
    }
}

fn mode_key(mode: Mode) -> &'static str {
    match mode {
        Mode::Any => "attribute_filter.allow_list_disjunctive",
        Mode::All => "attribute_filter.allow_list_conjunctive",
        Mode::Deny => "attribute_filter.deny_list",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn attributes_survive_saving() {
        let all = [
            Attribute::Plain("washable"),
            Attribute::Tag("minecraft:logs".into()),
            Attribute::Shulker("partial"),
            Attribute::Color("light_blue"),
            Attribute::Fluid("minecraft:water".into()),
            Attribute::Name("Bäse".into()),
            Attribute::Copy(2),
        ];
        for attribute in all {
            assert_eq!(Attribute::read(&attribute.write()), Some(attribute));
        }
        let mut other = Attribute::Color("red").write();
        put_text(&mut other, "type", "create:astralsorcery_crystal");
        assert_eq!(Attribute::read(&other), None);
    }

    #[test]
    fn modes_decide_like_create() {
        let decide = |mode, all: &[bool]| super::decide(mode, all.iter().copied());
        assert!(decide(Mode::Any, &[false, true]) && !decide(Mode::Any, &[false]) && !decide(Mode::Any, &[]));
        assert!(decide(Mode::All, &[true, true]) && !decide(Mode::All, &[true, false]) && decide(Mode::All, &[]));
        assert!(decide(Mode::Deny, &[false]) && !decide(Mode::Deny, &[false, true]) && decide(Mode::Deny, &[]));
        for mode in [Mode::Any, Mode::All, Mode::Deny] {
            assert_eq!(Mode::named(mode.name()), mode);
        }
    }

    #[test]
    fn tables_can_be_searched() {
        for table in [SPLASHING, HAUNTING] {
            assert!(table.is_sorted_by_key(|r| r.0));
        }
        assert!(in_table(SPLASHING, "create:crushed_raw_iron") && !in_table(SPLASHING, "minecraft:dirt"));
        assert_eq!(fluid("minecraft:pufferfish_bucket"), None);
    }
}
