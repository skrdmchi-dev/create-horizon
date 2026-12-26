//! `InventorySummary`, `LogisticsManager` and `PackagingRequest` from Create 6.0.10: what a
//! network of Stock Links has, and which Packagers an order goes to.
use std::collections::VecDeque;

use crate::engine::transport::Stack;
use crate::funnels::Slots;
use crate::packager::{Kind, Packed, SLOTS, stow};

/// `BigItemStack.INF`
pub const INF: u32 = 1_000_000_000;

/// `InventorySummary`: one entry for each item, whatever the stacks it lies in.
#[derive(Clone, Debug, PartialEq)]
pub struct Summary<T> {
    /// The payload with its total.
    pub entries: Vec<Stack<T>>,
    /// `contributingLinks`
    pub links: u32,
}

impl<T> Default for Summary<T> {
    fn default() -> Self {
        Self { entries: Vec::new(), links: 0 }
    }
}

impl<T: Clone + PartialEq> Summary<T> {
    pub fn add(&mut self, stack: &Stack<T>) {
        if stack.count == 0 {
            return;
        }
        match self.entries.iter_mut().find(|e| e.payload == stack.payload) {
            Some(entry) if entry.count < INF => entry.count = entry.count.saturating_add(stack.count).min(INF),
            Some(_) => {}
            None => self.entries.push(stack.clone()),
        }
    }

    pub fn add_all(&mut self, other: &Self) {
        other.entries.iter().for_each(|e| self.add(e));
        self.links += other.links;
    }

    pub fn count_of(&self, payload: &T) -> u32 {
        self.entries.iter().find(|e| e.payload == *payload).map_or(0, |e| e.count)
    }

    /// `getStacksByCount`
    pub fn sorted(mut self) -> Self {
        self.entries.sort_by_key(|e| std::cmp::Reverse(e.count));
        self
    }
}

/// `PackageOrderWithCrafts`, with no more than one recipe.
#[derive(Clone, Debug, PartialEq)]
pub struct Context<T> {
    pub items: Vec<Stack<T>>,
    pub crafts: Vec<Craft<T>>,
}

/// `PackageOrderWithCrafts.CraftingEntry`: what goes into each crafter of a grid, and how often.
#[derive(Clone, Debug, PartialEq)]
pub struct Craft<T> {
    pub pattern: Vec<Option<T>>,
    pub count: u32,
}

/// `PackagingRequest`
#[derive(Clone, Debug, PartialEq)]
pub struct Request<T> {
    pub item: Stack<T>,
    pub address: String,
    pub link: i32,
    pub final_link: bool,
    /// `packageCounter`
    pub fragment: i32,
    pub order: i32,
    /// The whole order, on the first package only.
    pub context: Option<Context<T>>,
}

/// `PackageItem.PackageOrderData`
#[derive(Clone, Debug, PartialEq)]
pub struct OrderData<T> {
    pub order: i32,
    pub link: i32,
    pub final_link: bool,
    pub fragment: i32,
    pub last: bool,
    pub context: Option<Context<T>>,
}

/// A link that takes part in an order: the Packager behind it, and what that one can reach.
pub struct Source<P, T> {
    pub packager: P,
    pub stock: Summary<T>,
}

/// `findPackagersForRequest`. The sources come in the order of their links' priority.
pub fn plan<P: Copy + PartialEq, T: Clone + PartialEq>(
    order: &[Stack<T>],
    craft: &[Option<T>],
    sources: &[Source<P, T>],
    address: &str,
    id: i32,
) -> Vec<(P, Vec<Request<T>>)> {
    let stacks: Vec<_> = order.iter().filter(|s| s.count > 0).collect();
    let mut found: Vec<(P, Request<T>)> = Vec::new();
    // The flags Java shares between requests: one for each, and which one a request looks at.
    let mut flags: Vec<bool> = Vec::new();
    let mut looks: Vec<usize> = Vec::new();
    let mut tracker = None;
    let mut used: Vec<usize> = Vec::new();
    let crafts = (!craft.is_empty()).then(|| Craft { pattern: craft.to_vec(), count: 1 });
    let mut context = Some(Context { items: order.to_vec(), crafts: crafts.into_iter().collect() });
    for (i, entry) in stacks.iter().enumerate() {
        let mut remaining = entry.count;
        for (index, source) in sources.iter().enumerate() {
            let before = used.iter().position(|u| *u == index);
            let link = before.unwrap_or(used.len());
            let available = source.stock.count_of(&entry.payload);
            if available == 0 {
                continue;
            }
            let flag = match tracker.filter(|_| link + 1 == used.len()) {
                Some(shared) => shared,
                None => {
                    flags.push(false);
                    flags.len() - 1
                }
            };
            let count = remaining.min(available);
            looks.push(flag);
            found.push((
                source.packager,
                Request {
                    item: Stack { count, ..(*entry).clone() },
                    address: address.to_owned(),
                    link: link as i32,
                    final_link: false,
                    fragment: 0,
                    order: id,
                    context: context.clone(),
                },
            ));
            if before.is_none() {
                context = None;
                used.push(index);
                tracker = Some(flag);
            }
            remaining -= count;
            if remaining > 0 {
                continue;
            }
            if i + 1 == stacks.len()
                && let Some(tracker) = tracker
            {
                flags[tracker] = true;
            }
            break;
        }
    }
    let mut requests: Vec<(P, Vec<Request<T>>)> = Vec::new();
    for ((packager, mut request), flag) in found.into_iter().zip(looks) {
        request.final_link = flags[flag];
        match requests.iter_mut().find(|r| r.0 == packager) {
            Some(r) => r.1.push(request),
            None => requests.push((packager, vec![request])),
        }
    }
    requests
}

/// `attemptToSend` for the requests in `queue`: one package, and what it says about its order.
pub fn pack<T: Clone + PartialEq>(
    inventory: &mut impl Slots<T>,
    kind: impl Fn(&Stack<T>) -> Kind,
    queue: &mut VecDeque<Request<T>>,
) -> Option<(Packed<T>, String, OrderData<T>)> {
    let first = queue.front_mut()?;
    let address = first.address.clone();
    let mut data = OrderData {
        order: first.order,
        link: first.link,
        final_link: first.final_link,
        fragment: first.fragment,
        last: false,
        context: first.context.clone(),
    };
    first.fragment += 1;

    let mut slots: [Option<Stack<T>>; SLOTS] = std::array::from_fn(|_| None);
    let mut package = None;
    let mut any = false;
    'packing: for _ in 0..SLOTS {
        let mut again = true;
        while std::mem::take(&mut again) {
            for slot in 0..inventory.slots() {
                let Some(next) = queue.front_mut() else { break 'packing };
                let Some(stack) = inventory.stack(slot).filter(|s| s.count > 0 && s.payload == next.item.payload)
                else {
                    continue;
                };
                let count = inventory.take(slot, next.item.count.min(64).min(stack.maximum), true);
                if count == 0 {
                    continue;
                }
                let found = Stack { count, ..stack };
                let kind = kind(&found);
                let bulky = kind != Kind::Normal;
                if bulky && any {
                    continue;
                }
                any = true;
                let moved = count - stow(&mut slots, &found);
                if moved > 0 {
                    inventory.take(slot, moved, false);
                }
                if kind == Kind::Package {
                    package = Some(found);
                }
                next.item.count -= moved;
                if next.item.count > 0 {
                    if bulky {
                        break 'packing;
                    }
                    continue;
                }
                data.last = true;
                let fragment = next.fragment;
                queue.pop_front();
                let Some(next) = queue.front_mut().filter(|n| n.address == address && n.order == data.order) else {
                    break 'packing;
                };
                next.fragment = fragment;
                data.last = false;
                again = true;
                if next.context.is_some() {
                    data.context = next.context.clone();
                }
                if bulky {
                    break 'packing;
                }
                break;
            }
        }
    }
    if !any {
        queue.pop_front();
        return None;
    }
    let packed = match package {
        Some(package) => Packed::Package(package),
        None => Packed::Items(slots.into_iter().flatten().collect()),
    };
    Some((packed, address, data))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Chest(Vec<Stack<&'static str>>);

    impl Slots<&'static str> for Chest {
        fn slots(&mut self) -> usize {
            self.0.len()
        }
        fn stack(&mut self, slot: usize) -> Option<Stack<&'static str>> {
            self.0.get(slot).cloned()
        }
        fn take(&mut self, slot: usize, amount: u32, simulate: bool) -> u32 {
            let n = amount.min(self.0[slot].count);
            if !simulate {
                self.0[slot].count -= n;
            }
            n
        }
        fn put(&mut self, _: usize, _: &Stack<&'static str>, _: bool) -> u32 {
            0
        }
    }

    fn some(payload: &'static str, count: u32) -> Stack<&'static str> {
        Stack { payload, count, maximum: 64 }
    }

    fn source(packager: i32, stock: &[Stack<&'static str>]) -> Source<i32, &'static str> {
        let mut summary = Summary::default();
        stock.iter().for_each(|s| summary.add(s));
        Source { packager, stock: summary }
    }

    fn kind(stack: &Stack<&'static str>) -> Kind {
        match stack.payload {
            "shulker" => Kind::Bulky,
            "package" => Kind::Package,
            _ => Kind::Normal,
        }
    }

    #[test]
    fn a_summary_adds_up_stacks() {
        let s = source(0, &[some("iron", 64), some("gold", 70), some("iron", 10), some("dirt", 0)]).stock;
        assert_eq!((s.count_of(&"iron"), s.count_of(&"gold"), s.count_of(&"dirt")), (74, 70, 0));
        assert_eq!(s.entries.len(), 2);
        let mut full = source(0, &[some("iron", INF)]).stock;
        full.add(&some("iron", 5));
        assert_eq!(full.count_of(&"iron"), INF);
        assert_eq!(source(0, &[some("a", 1), some("b", 9)]).stock.sorted().entries[0].payload, "b");
    }

    #[test]
    fn an_order_is_split_between_links() {
        let sources = [source(1, &[some("iron", 40)]), source(2, &[some("iron", 100), some("gold", 5)])];
        let plan = plan(&[some("iron", 60), some("gold", 9)], &[], &sources, "Base", 7);
        assert_eq!(plan.len(), 2);
        let (first, second) = (&plan[0].1, &plan[1].1);
        assert_eq!((first[0].item.count, first[0].link, first[0].final_link), (40, 0, false));
        assert_eq!(first[0].context.as_ref().map(|c| c.items.len()), Some(2));
        assert_eq!(second.iter().map(|r| (r.item.count, r.link)).collect::<Vec<_>>(), [(20, 1), (5, 1)]);
        assert!(second.iter().all(|r| r.context.is_none() && r.address == "Base" && r.order == 7));
    }

    #[test]
    fn the_last_link_knows_it_is_last() {
        let sources = [source(1, &[some("iron", 40)]), source(2, &[some("iron", 100)])];
        let plan = plan(&[some("iron", 60)], &[], &sources, "", 7);
        assert_eq!(plan.iter().map(|p| p.1[0].final_link).collect::<Vec<_>>(), [false, true]);
        let sources = [source(1, &[some("iron", 40), some("gold", 5)])];
        let plan = super::plan(&[some("iron", 4), some("gold", 5)], &[], &sources, "", 7);
        assert!(plan[0].1.iter().all(|r| r.final_link && r.link == 0));
        assert!(super::plan(&[some("dirt", 4)], &[], &sources, "", 7).is_empty());
    }

    #[test]
    fn a_big_order_takes_several_packages() {
        let mut chest = Chest(vec![some("iron", 64); 12]);
        let sources = [source(1, &chest.0)];
        let mut queue: VecDeque<_> = plan(&[some("iron", 600)], &[], &sources, "Base", 7).remove(0).1.into();
        let total = |p: Packed<&str>| match p {
            Packed::Items(items) => items.iter().map(|i| i.count).sum::<u32>(),
            Packed::Package(_) => 0,
        };
        let (packed, address, data) = pack(&mut chest, kind, &mut queue).unwrap();
        assert_eq!((total(packed), address.as_str(), data.fragment, data.last), (576, "Base", 0, false));
        let (packed, _, data) = pack(&mut chest, kind, &mut queue).unwrap();
        assert_eq!((total(packed), data.fragment, data.last, data.final_link), (24, 1, true, true));
        assert!(queue.is_empty());
    }

    #[test]
    fn a_mixed_order_shares_a_package() {
        let mut chest = Chest(vec![some("dirt", 9), some("gold", 30), some("iron", 64)]);
        let sources = [source(1, &chest.0)];
        let mut queue: VecDeque<_> = plan(&[some("iron", 3), some("gold", 5)], &[], &sources, "", 7).remove(0).1.into();
        let (packed, _, data) = pack(&mut chest, kind, &mut queue).unwrap();
        assert_eq!(packed, Packed::Items(vec![some("iron", 3), some("gold", 5)]));
        assert!(data.last && queue.is_empty());
        assert_eq!(chest.0.iter().map(|s| s.count).collect::<Vec<_>>(), [9, 25, 61]);
    }

    #[test]
    fn a_shulker_box_travels_alone() {
        let mut chest = Chest(vec![some("iron", 9), Stack { maximum: 1, ..some("shulker", 1) }]);
        let sources = [source(1, &chest.0)];
        let order = [some("iron", 3), Stack { maximum: 1, ..some("shulker", 1) }];
        let mut queue: VecDeque<_> = plan(&order, &[], &sources, "", 7).remove(0).1.into();
        let (packed, _, data) = pack(&mut chest, kind, &mut queue).unwrap();
        assert_eq!((packed, data.last), (Packed::Items(vec![some("iron", 3)]), false));
        let (packed, _, data) = pack(&mut chest, kind, &mut queue).unwrap();
        assert_eq!(packed, Packed::Items(vec![Stack { maximum: 1, ..some("shulker", 1) }]));
        assert_eq!((data.fragment, data.last), (1, true));
    }

    #[test]
    fn what_is_gone_is_skipped() {
        let mut chest = Chest(vec![some("iron", 0)]);
        let sources = [source(1, &[some("iron", 5)])];
        let mut queue: VecDeque<_> = plan(&[some("iron", 3)], &[], &sources, "", 7).remove(0).1.into();
        assert!(pack(&mut chest, kind, &mut queue).is_none() && queue.is_empty());
    }
}
