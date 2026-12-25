//! Item subtypes JEI lists one by one (an enchanted book per enchantment and level, a potion,
//! splash potion, lingering potion and tipped arrow per potion, goat horns, paintings,
//! ominous bottles and firework rockets per flight), with no game calls.
//!
//! A subtype is the item plus a component patch written as SNBT (`{"minecraft:potion_contents":
//! {potion:"minecraft:swiftness"}}`). The same text names it everywhere: the list, the recipes
//! made for it, bookmarks and hidden items (`<item id><components>`, its "uid").

/// The items that take a potion.
pub const POTION_ITEMS: [&str; 4] = ["minecraft:potion", "minecraft:splash_potion", "minecraft:lingering_potion", "minecraft:tipped_arrow"];

pub fn enchanted_book(ench: &str, level: u32) -> String {
    format!(r#"{{"minecraft:stored_enchantments":{{"{ench}":{level}}}}}"#)
}
/// The older form (`levels` wrapper), tried when the game refuses the newer one.
pub fn enchanted_book_legacy(ench: &str, level: u32) -> String {
    format!(r#"{{"minecraft:stored_enchantments":{{levels:{{"{ench}":{level}}}}}}}"#)
}
pub fn potion(potion: &str) -> String {
    format!(r#"{{"minecraft:potion_contents":{{potion:"{potion}"}}}}"#)
}
pub fn instrument(id: &str) -> String {
    format!(r#"{{"minecraft:instrument":"{id}"}}"#)
}
pub fn painting(id: &str) -> String {
    format!(r#"{{"minecraft:painting/variant":"{id}"}}"#)
}
pub fn ominous_bottle(amplifier: u32) -> String {
    format!(r#"{{"minecraft:ominous_bottle_amplifier":{amplifier}}}"#)
}
pub fn firework(flight: u32) -> String {
    format!(r#"{{"minecraft:fireworks":{{flight_duration:{flight}b}}}}"#)
}

/// A whole stack as SNBT, for `item_from_snbt`.
pub fn stack_snbt(item: &str, components: &str, count: u32) -> String {
    format!(r#"{{id:"{item}",count:{count},components:{components}}}"#)
}

/// The text that names an item or a subtype: the id, followed by its components when it has them.
pub fn uid(item: &str, components: Option<&str>) -> String {
    match components {
        Some(c) => format!("{item}{c}"),
        None => item.to_string(),
    }
}

/// The id and the components of a uid.
pub fn split_uid(uid: &str) -> (&str, Option<&str>) {
    match uid.find('{') {
        Some(i) => (&uid[..i], Some(&uid[i..])),
        None => (uid, None),
    }
}

/// A uid as `/give` takes it: `minecraft:potion[minecraft:potion_contents={potion:"…"}]` for a
/// one-component patch (the only kind made here); the bare id otherwise.
pub fn give_argument(uid: &str) -> String {
    let (item, comps) = split_uid(uid);
    let Some(c) = comps else { return item.to_string() };
    let inner = c.strip_prefix('{').and_then(|c| c.strip_suffix('}'));
    let Some(inner) = inner else { return item.to_string() };
    let Some(rest) = inner.strip_prefix('"') else { return item.to_string() };
    let Some(end) = rest.find('"') else { return item.to_string() };
    let key = &rest[..end];
    let Some(value) = rest[end + 1..].strip_prefix(':') else { return item.to_string() };
    format!("{item}[{key}={value}]")
}

/// What the game's registries list, for building the subtypes.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    /// (enchantment id, max level).
    pub enchantments: Vec<(String, u32)>,
    pub potions: Vec<String>,
    pub instruments: Vec<String>,
    pub paintings: Vec<String>,
}

/// One subtype to make: the components, and a fallback form to try when the game refuses it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Variant {
    pub components: String,
    pub fallback: Option<String>,
}

fn v(components: String) -> Variant {
    Variant { components, fallback: None }
}

/// The subtypes of `item`, in JEI's order; empty for an item listed once.
pub fn variants(item: &str, src: &Sources) -> Vec<Variant> {
    match item {
        "minecraft:enchanted_book" => {
            let mut out = Vec::new();
            for (e, max) in &src.enchantments {
                for level in 1..=(*max).clamp(1, 10) {
                    out.push(Variant { components: enchanted_book(e, level), fallback: Some(enchanted_book_legacy(e, level)) });
                }
            }
            out
        }
        i if POTION_ITEMS.contains(&i) => src.potions.iter().map(|p| v(potion(p))).collect(),
        "minecraft:goat_horn" => src.instruments.iter().map(|i| v(instrument(i))).collect(),
        "minecraft:painting" => src.paintings.iter().map(|p| v(painting(p))).collect(),
        "minecraft:ominous_bottle" => (0..5).map(|a| v(ominous_bottle(a))).collect(),
        "minecraft:firework_rocket" => (1..=3).map(|f| v(firework(f))).collect(),
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src() -> Sources {
        Sources {
            enchantments: vec![("minecraft:sharpness".into(), 5), ("minecraft:mending".into(), 1)],
            potions: vec!["minecraft:water".into(), "minecraft:swiftness".into()],
            instruments: vec!["minecraft:ponder_goat_horn".into()],
            paintings: vec!["minecraft:kebab".into(), "minecraft:aztec".into()],
        }
    }

    #[test]
    fn books_potions_and_others_expand() {
        let s = src();
        let books = variants("minecraft:enchanted_book", &s);
        assert_eq!(books.len(), 6, "sharpness I-V and mending I");
        assert_eq!(books[0].components, r#"{"minecraft:stored_enchantments":{"minecraft:sharpness":1}}"#);
        assert_eq!(books[0].fallback.as_deref(), Some(r#"{"minecraft:stored_enchantments":{levels:{"minecraft:sharpness":1}}}"#));
        for item in POTION_ITEMS {
            assert_eq!(variants(item, &s).len(), 2, "{item}");
        }
        assert_eq!(variants("minecraft:goat_horn", &s).len(), 1);
        assert_eq!(variants("minecraft:painting", &s).len(), 2);
        assert_eq!(variants("minecraft:ominous_bottle", &s).len(), 5);
        assert_eq!(variants("minecraft:firework_rocket", &s)[2].components, r#"{"minecraft:fireworks":{flight_duration:3b}}"#);
        assert!(variants("minecraft:suspicious_stew", &s).is_empty(), "no stew table ships");
        assert!(variants("minecraft:stone", &s).is_empty());
    }

    #[test]
    fn uids_round_trip_and_give() {
        let c = potion("minecraft:swiftness");
        let u = uid("minecraft:potion", Some(&c));
        assert_eq!(u, r#"minecraft:potion{"minecraft:potion_contents":{potion:"minecraft:swiftness"}}"#);
        assert_eq!(split_uid(&u), ("minecraft:potion", Some(c.as_str())));
        assert_eq!(split_uid("minecraft:stone"), ("minecraft:stone", None));
        assert_eq!(give_argument(&u), r#"minecraft:potion[minecraft:potion_contents={potion:"minecraft:swiftness"}]"#);
        assert_eq!(give_argument("minecraft:stone"), "minecraft:stone");
        assert_eq!(stack_snbt("minecraft:potion", &c, 3), r#"{id:"minecraft:potion",count:3,components:{"minecraft:potion_contents":{potion:"minecraft:swiftness"}}}"#);
    }
}
