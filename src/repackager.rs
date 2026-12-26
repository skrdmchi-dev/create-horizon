//! `PackageRepackageHelper` from Create 6.0.10: merges the packages of an order.
use crate::engine::transport::Stack;
use crate::packager::SLOTS;
use crate::stock::{Context, Craft, OrderData, Summary};

pub const ID: &str = "create:repackager";

/// A package that is part of an order.
#[derive(Clone, Debug)]
pub struct Fragment<T> {
    pub items: Vec<Stack<T>>,
    pub data: OrderData<T>,
}

/// A package to send, and how many times.
#[derive(Clone, Debug, PartialEq)]
pub struct Merged<T> {
    pub items: Vec<Stack<T>>,
    pub data: OrderData<T>,
    pub count: u32,
}

/// `isOrderComplete`: whether the packages of every link are there.
pub fn complete<T>(boxes: &[Fragment<T>]) -> bool {
    for link in 0..1000 {
        for fragment in 0..1000 {
            let found = boxes.iter().find(|b| (b.data.link, b.data.fragment) == (link, fragment));
            let Some(found) = found else { return false };
            if found.data.last {
                if found.data.final_link {
                    return true;
                }
                break;
            }
        }
    }
    true
}

/// `repack`
pub fn repack<T: Clone + PartialEq>(
    boxes: &[Fragment<T>],
    order: i32,
    mut random: impl FnMut() -> i32,
) -> Vec<Merged<T>> {
    let mut summary = Summary::default();
    boxes.iter().flat_map(|b| &b.items).for_each(|stack| summary.add(stack));
    let context = boxes.iter().rev().find_map(|b| b.data.context.as_ref().filter(|c| !c.items.is_empty()));

    // `repackBasedOnRecipes`
    let mut merged: Vec<Merged<T>> = Vec::new();
    for craft in context.iter().flat_map(|c| &c.crafts) {
        let mut count = 0;
        'crafts: for _ in 0..craft.count {
            for item in craft.pattern.iter().flatten() {
                match summary.entries.iter_mut().find(|e| e.payload == *item && e.count > 0) {
                    Some(entry) => entry.count -= 1,
                    None => break 'crafts,
                }
            }
            count += 1;
        }
        let maximum = |item: &T| summary.entries.iter().find(|e| e.payload == *item).map_or(64, |e| e.maximum);
        let items = craft.pattern.iter().take(SLOTS).flatten();
        let items = items.map(|i| Stack { payload: i.clone(), count: 1, maximum: maximum(i) }).collect();
        let context = Context {
            items: Vec::new(),
            crafts: vec![Craft { pattern: craft.pattern.clone(), count: 1 }],
        };
        merged.push(Merged { items, data: whole(random(), Some(context)), count });
    }

    // The rest goes in the order it was asked for.
    let asked = context.filter(|_| merged.is_empty()).map(|c| c.items.clone()).unwrap_or_default();
    let mut asked = asked.into_iter();
    let mut out: Vec<Stack<T>> = Vec::new();
    loop {
        summary.entries.retain(|e| e.count > 0);
        if summary.entries.is_empty() {
            break;
        }
        let wanted = asked.next();
        let entry = match &wanted {
            Some(wanted) => summary.entries.iter_mut().find(|e| e.payload == wanted.payload),
            None => summary.entries.first_mut(),
        };
        let Some(entry) = entry else { continue };
        let mut left = wanted.map_or(entry.count, |w| w.count).min(entry.count);
        entry.count -= left;
        while left > 0 {
            let count = left.min(entry.maximum.max(1));
            out.push(Stack { count, ..entry.clone() });
            left -= count;
        }
    }
    merged.extend(out.chunks(SLOTS).map(|items| Merged { items: items.to_vec(), data: whole(order, None), count: 1 }));
    // Only the last package tells of the whole order.
    if let Some(last) = merged.last_mut().filter(|m| m.data.context.is_none()) {
        last.data.context = context.cloned();
    }
    merged
}

/// An order in a single package.
fn whole<T>(order: i32, context: Option<Context<T>>) -> OrderData<T> {
    OrderData { order, link: 0, final_link: true, fragment: 0, last: true, context }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(payload: &'static str, count: u32) -> Stack<&'static str> {
        Stack { payload, count, maximum: 64 }
    }

    fn part(link: i32, final_link: bool, fragment: i32, last: bool, items: &[Stack<&'static str>]) -> Fragment<&'static str> {
        Fragment { items: items.to_vec(), data: OrderData { order: 5, link, final_link, fragment, last, context: None } }
    }

    #[test]
    fn waits_for_every_package() {
        let mut boxes = vec![part(1, true, 0, true, &[]), part(0, false, 0, false, &[])];
        assert!(!complete(&boxes));
        boxes.push(part(0, false, 1, true, &[]));
        assert!(complete(&boxes));
        assert!(!complete(&boxes[..1]));
    }

    #[test]
    fn merges_in_the_order_asked_for() {
        let mut boxes = vec![
            part(0, false, 0, true, &[stack("dirt", 40), stack("log", 3)]),
            part(1, true, 0, true, &[stack("dirt", 40)]),
        ];
        let context = Context { items: vec![stack("log", 3), stack("dirt", 80)], crafts: Vec::new() };
        boxes[0].data.context = Some(context.clone());
        let merged = repack(&boxes, 5, || 0);
        assert_eq!(merged.len(), 1);
        assert_eq!(merged[0].items, [stack("log", 3), stack("dirt", 64), stack("dirt", 16)]);
        assert_eq!(merged[0].data, whole(5, Some(context)));
    }

    #[test]
    fn makes_a_package_for_each_craft() {
        let pattern = vec![Some("wheat"), Some("wheat"), Some("wheat")];
        let mut boxes = vec![part(0, true, 0, true, &[stack("wheat", 8)])];
        let crafts = vec![Craft { pattern, count: 5 }];
        boxes[0].data.context = Some(Context { items: vec![stack("wheat", 15)], crafts: crafts.clone() });
        let merged = repack(&boxes, 5, || 9);
        assert_eq!((merged[0].count, merged[0].data.order, merged[0].items.len()), (2, 9, 3));
        assert_eq!(merged[0].data.context.as_ref().map(|c| c.crafts[0].count), Some(1));
        // As in Create, what a third craft began to take is gone.
        assert_eq!(merged.len(), 1);
    }

    #[test]
    fn fills_nine_slots() {
        let names = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j"];
        let merged = repack(&[part(0, true, 0, true, &names.map(|n| stack(n, 1)))], 5, || 0);
        assert_eq!(merged.iter().map(|m| m.items.len()).collect::<Vec<_>>(), [9, 1]);
    }
}
