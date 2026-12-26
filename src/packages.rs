//! `PackageItem` and `PackageStyles`: packages, and what is in them.
use mod_api::{Compound, Host, ItemStack, Tag};

use crate::belt_hooks::{to_item, to_stack};
use crate::engine::transport::Stack;
use crate::stock::{Context, Craft, OrderData};
use crate::persistence::{child, children, flag, get, int, list, put, put_bool, put_int, put_text, text};

pub const CONTENTS: &str = "create:package_contents";
pub const ADDRESS: &str = "create:package_address";
pub const ORDER: &str = "create:package_order_data";

const STANDARD: [&str; 4] = [
    "create:cardboard_package_12x12",
    "create:cardboard_package_10x12",
    "create:cardboard_package_10x8",
    "create:cardboard_package_12x10",
];
const RARE: [&str; 10] = [
    "create:rare_creeper_package",
    "create:rare_darcy_package",
    "create:rare_evan_package",
    "create:rare_jinx_package",
    "create:rare_kryppers_package",
    "create:rare_simi_package",
    "create:rare_starlotte_package",
    "create:rare_thunder_package",
    "create:rare_up_package",
    "create:rare_vector_package",
];
/// `PackageStyles.RARE_CHANCE`
const RARE_CHANCE: u32 = 7500;

pub fn is_package(id: &str) -> bool {
    STANDARD.contains(&id) || RARE.contains(&id)
}

pub fn all() -> impl Iterator<Item = &'static str> {
    STANDARD.into_iter().chain(RARE)
}

/// `PackageStyles.getRandomBox`
pub fn random_style(mut random: impl FnMut(u32) -> u32) -> &'static str {
    let pool: &[&str] = if random(RARE_CHANCE) == 0 { &RARE } else { &STANDARD };
    pool[random(pool.len() as u32) as usize % pool.len()]
}

/// Width and height in pixels.
pub fn size(id: &str) -> [f32; 2] {
    match id.rsplit_once('_').map(|(_, size)| size) {
        Some("12x12") => [12.0, 12.0],
        Some("10x12") => [10.0, 12.0],
        Some("10x8") => [10.0, 8.0],
        _ => [12.0, 10.0],
    }
}

/// `PackageItem.containing`
pub fn containing(host: &dyn Host, style: &str, items: &[Stack<ItemStack>]) -> Option<ItemStack> {
    let slots = items.iter().enumerate().filter_map(|(slot, stack)| {
        let mut c = Compound::new();
        put_int(&mut c, "slot", slot as i32);
        put(&mut c, "item", Tag::Compound(to_item(stack)?.to_saved_nbt(host)?));
        Some(c)
    });
    let mut components = Compound::new();
    put(&mut components, CONTENTS, list(slots));
    let mut saved = Compound::new();
    put_text(&mut saved, "id", style);
    put_int(&mut saved, "count", 1);
    put(&mut saved, "components", Tag::Compound(components));
    ItemStack::from_saved_nbt(host, &saved)
}

fn components(host: &dyn Host, package: &ItemStack) -> Option<Compound> {
    child(&package.to_saved_nbt(host)?, "components").cloned()
}

/// `PackageItem.getContents`, without the empty slots.
pub fn contents(host: &dyn Host, package: &ItemStack) -> Vec<Stack<ItemStack>> {
    let Some(components) = components(host, package) else { return Vec::new() };
    let mut items: Vec<_> = children(&components, CONTENTS)
        .filter_map(|c| {
            let item = ItemStack::from_saved_nbt(host, child(c, "item")?)?;
            Some((int(c, "slot")?, to_stack(host, &item)?))
        })
        .collect();
    items.sort_by_key(|i| i.0);
    items.into_iter().map(|i| i.1).filter(|s| s.count > 0).collect()
}

/// `PackageItem.getAddress`
pub fn address(host: &dyn Host, package: &ItemStack) -> Option<String> {
    text(&components(host, package)?, ADDRESS)
}

/// `clearAddress`, and `addAddress` when there is one.
pub fn addressed(host: &dyn Host, package: &ItemStack, address: &str) -> Option<ItemStack> {
    let mut saved = package.to_saved_nbt(host)?;
    let mut components = child(&saved, "components").cloned().unwrap_or_default();
    components.remove(&ADDRESS.into());
    if !address.trim().is_empty() {
        put_text(&mut components, ADDRESS, address);
    }
    put(&mut saved, "components", Tag::Compound(components));
    ItemStack::from_saved_nbt(host, &saved)
}

/// `PackageItem.setOrder`
pub fn ordered(host: &dyn Host, package: &ItemStack, data: &OrderData<ItemStack>) -> Option<ItemStack> {
    let mut order = Compound::new();
    put_int(&mut order, "order_id", data.order);
    put_int(&mut order, "link_index", data.link);
    put_bool(&mut order, "is_final_link", data.final_link);
    put_int(&mut order, "fragment_index", data.fragment);
    put_bool(&mut order, "is_final", data.last);
    if let Some(whole) = &data.context {
        let entries = whole.items.iter().filter_map(|stack| {
            let mut entry = Compound::new();
            put(&mut entry, "item_stack", Tag::Compound(stack.payload.to_saved_nbt(host)?));
            put_int(&mut entry, "count", stack.count as i32);
            Some(entry)
        });
        let mut stacks = Compound::new();
        put(&mut stacks, "entries", list(entries));
        let mut context = Compound::new();
        put(&mut context, "ordered_stacks", Tag::Compound(stacks));
        let crafts = whole.crafts.iter().map(|craft| {
            let pattern = craft.pattern.iter().filter_map(|item| {
                let mut entry = Compound::new();
                let item = item.as_ref().map_or_else(|| Some(Compound::new()), |i| i.to_saved_nbt(host));
                put(&mut entry, "item_stack", Tag::Compound(item?));
                put_int(&mut entry, "count", 1);
                Some(entry)
            });
            let mut stacks = Compound::new();
            put(&mut stacks, "entries", list(pattern));
            let mut saved = Compound::new();
            put(&mut saved, "pattern", Tag::Compound(stacks));
            put_int(&mut saved, "count", craft.count as i32);
            saved
        });
        put(&mut context, "ordered_crafts", list(crafts));
        put(&mut order, "order_context", Tag::Compound(context));
    }
    let mut saved = package.to_saved_nbt(host)?;
    let mut components = child(&saved, "components").cloned().unwrap_or_default();
    put(&mut components, ORDER, Tag::Compound(order));
    put(&mut saved, "components", Tag::Compound(components));
    ItemStack::from_saved_nbt(host, &saved)
}

/// `getCraftingInformation`: what goes into each crafter, when the order is one recipe.
pub fn crafting(host: &dyn Host, package: &ItemStack) -> Option<Vec<Option<ItemStack>>> {
    let mut crafts = order(host, package)?.context?.crafts;
    crafts.pop().filter(|_| crafts.is_empty()).map(|craft| craft.pattern)
}

/// `PACKAGE_ORDER_DATA`: what `ordered` wrote.
pub fn order(host: &dyn Host, package: &ItemStack) -> Option<OrderData<ItemStack>> {
    let components = components(host, package)?;
    let data = child(&components, ORDER)?;
    let item = |c| to_stack(host, &ItemStack::from_saved_nbt(host, child(c, "item_stack")?)?).filter(|s| s.count > 0);
    let amount = |c| int(c, "count").unwrap_or(1).max(0) as u32;
    let context = child(data, "order_context").map(|context| Context {
        items: child(context, "ordered_stacks")
            .into_iter()
            .flat_map(|c| children(c, "entries"))
            .filter_map(|c| Some(Stack { count: amount(c), ..item(c)? }))
            .collect(),
        crafts: children(context, "ordered_crafts")
            .filter_map(|c| {
                let pattern = children(child(c, "pattern")?, "entries").map(|c| item(c).map(|s| s.payload)).collect();
                Some(Craft { pattern, count: amount(c) })
            })
            .collect(),
    });
    let number = |key| int(data, key).unwrap_or(0);
    Some(OrderData {
        order: int(data, "order_id")?,
        link: number("link_index"),
        final_link: flag(data, "is_final_link"),
        fragment: number("fragment_index"),
        last: flag(data, "is_final"),
        context,
    })
}

/// The words of a sign's line, saved as text or as a component.
fn words(tag: &Tag) -> String {
    match tag {
        Tag::String(s) => s.to_string().unwrap_or_default(),
        Tag::Compound(c) => {
            let extra = match get(c, "extra") {
                Some(Tag::List(all)) => all.iter().map(words).collect(),
                _ => String::new(),
            };
            text(c, "text").unwrap_or_default() + &extra
        }
        _ => String::new(),
    }
}

/// `PackagerBlockEntity.getSign`: the front, or else the back, of a sign.
pub fn sign_address(sign: &Compound) -> Option<String> {
    ["front_text", "back_text"].into_iter().find_map(|side| {
        let Some(Tag::List(lines)) = get(child(sign, side)?, "messages") else { return None };
        let lines: Vec<_> = lines.iter().map(|l| words(l).trim().to_owned()).filter(|l| !l.is_empty()).collect();
        (!lines.is_empty()).then(|| lines.join(" "))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_its_packages() {
        assert!(is_package("create:cardboard_package_10x8") && is_package("create:rare_simi_package"));
        assert!(!is_package("create:package_filter") && !is_package("create:packager"));
        assert_eq!(size("create:cardboard_package_10x8"), [10.0, 8.0]);
        assert_eq!(size("create:rare_up_package"), [12.0, 10.0]);
        assert_eq!(random_style(|_| 1), STANDARD[1]);
        assert_eq!(random_style(|_| 0), RARE[0]);
    }

    #[test]
    fn reads_an_address_from_a_sign() {
        let side = |lines: Vec<Tag>| {
            let mut c = Compound::new();
            put(&mut c, "messages", Tag::List(lines));
            Tag::Compound(c)
        };
        let line = |s: &str| Tag::String(s.into());
        let mut component = Compound::new();
        put_text(&mut component, "text", " Base");
        let mut sign = Compound::new();
        put(&mut sign, "front_text", side(vec![line(""), line(" ")]));
        put(&mut sign, "back_text", side(vec![line("Main "), Tag::Compound(component), line("")]));
        assert_eq!(sign_address(&sign).as_deref(), Some("Main Base"));
        put(&mut sign, "front_text", side(vec![line("Farm")]));
        assert_eq!(sign_address(&sign).as_deref(), Some("Farm"));
        assert_eq!(sign_address(&Compound::new()), None);
    }
}
