//! Crafting orders of the Stock Keeper: `CraftableBigItemStack` and what `StockKeeperRequestScreen`
//! does with them in Create 6.0.10, without the game.
use crate::engine::transport::Stack;
use crate::stock::{Craft, Summary};

/// A recipe that was chosen with the "+" of the recipe viewer.
#[derive(Clone, Debug)]
pub struct Craftable<T, I> {
    /// Its result, and how many of that are ordered.
    pub output: Stack<T>,
    /// How many one craft makes.
    pub makes: u32,
    pub id: String,
    /// Empty places of the grid are left out.
    pub ingredients: Vec<I>,
    /// The cell of a 3x3 grid for each ingredient.
    pub cells: Vec<usize>,
}

/// For every ingredient the items that serve as it, and how many of each.
type Valid<T> = Vec<Vec<(T, u32)>>;

/// An order that is being put together.
pub struct Orders<'a, T, I> {
    pub order: &'a mut Vec<Stack<T>>,
    /// `Ingredient.test`
    pub test: &'a dyn Fn(&I, &T) -> bool,
}

fn count_of<T: PartialEq>(order: &[Stack<T>], item: &T) -> u32 {
    order.iter().find(|o| o.payload == *item).map_or(0, |o| o.count)
}

impl<T: Clone + PartialEq, I> Orders<'_, T, I> {
    /// `maxCraftable`: how many items it can make from `stock` without what is `used`, and from what.
    /// At most `new_types` items that are not ordered yet may join the order.
    fn most(
        &self,
        recipe: &Craftable<T, I>,
        stock: &[Stack<T>],
        used: &dyn Fn(&T) -> u32,
        new_types: Option<usize>,
    ) -> (u32, Valid<T>) {
        // Ingredients share the items they have in common.
        let mut pool: Vec<(&Stack<T>, u32)> = Vec::new();
        let mut valid: Vec<Vec<usize>> = Vec::new();
        for ingredient in &recipe.ingredients {
            let mut list = Vec::new();
            for entry in stock.iter().filter(|e| (self.test)(ingredient, &e.payload)) {
                if let Some(known) = pool.iter().position(|(e, _)| e.payload == entry.payload) {
                    list.push(known);
                    continue;
                }
                let left = entry.count.saturating_sub(used(&entry.payload));
                if left > 0 {
                    list.push(pool.len());
                    pool.push((entry, left));
                }
            }
            if list.is_empty() {
                return (0, Vec::new());
            }
            list.sort_by_key(|i| std::cmp::Reverse(pool[*i].0.count));
            valid.push(list);
        }
        if let Some(limit) = new_types {
            let is_new = |i: &usize| self.order.iter().all(|o| o.payload != pool[*i].0.payload);
            let mut all: Vec<usize> = valid.iter().flatten().copied().filter(|i| is_new(i)).collect();
            all.sort_unstable();
            all.dedup();
            for _ in limit..all.len() {
                // `removeLeastEssentialItemStack`
                let news = |list: &Vec<usize>| list.iter().filter(|i| is_new(i)).count();
                let mut longest = &valid[0];
                for list in &valid {
                    if news(list) > news(longest) {
                        longest = list;
                    }
                }
                let Some(chosen) = longest.iter().rev().copied().find(|i| is_new(i)) else { break };
                valid.iter_mut().for_each(|list| list.retain(|i| *i != chosen));
            }
        }
        // `resolveIngredientAmounts`: they take turns.
        let mut resolved: Vec<Vec<(usize, u32)>> = vec![Vec::new(); valid.len()];
        loop {
            let mut taken = false;
            for (list, out) in valid.iter().zip(&mut resolved) {
                let Some(&next) = list.iter().find(|i| pool[**i].1 > 0) else { continue };
                pool[next].1 -= 1;
                taken = true;
                match out.iter_mut().find(|o| o.0 == next) {
                    Some(o) => o.1 += 1,
                    None => out.push((next, 1)),
                }
            }
            if !taken {
                break;
            }
        }
        let sets = resolved.iter().map(|l| l.iter().map(|o| o.1).sum::<u32>()).min().unwrap_or(0);
        if sets == 0 {
            return (0, Vec::new());
        }
        let named = |l: Vec<(usize, u32)>| l.into_iter().map(|(i, n)| (pool[i].0.payload.clone(), n)).collect();
        (sets * recipe.makes, resolved.into_iter().map(named).collect())
    }

    /// `requestCraftable`: orders what `by` more of the recipe need, or takes that away.
    pub fn change(&mut self, recipes: &mut [Craftable<T, I>], at: usize, by: i64, stock: &Summary<T>, limit: usize) {
        let Some(recipe) = recipes.get(at) else { return };
        let less = by < 0;
        let wanted = if less { by.unsigned_abs().min(u64::from(recipe.output.count)) } else { by as u64 } as u32;
        if wanted == 0 {
            return;
        }
        let ordered = self.order.clone();
        let (most, valid) = if less {
            self.most(recipe, &ordered, &|_| 0, None)
        } else {
            // More than a few thousand sets are never asked for at once.
            let cap = (wanted + recipe.makes) * 9;
            let near: Vec<_> = stock
                .entries
                .iter()
                .map(|e| Stack { count: e.count.min(count_of(&ordered, &e.payload).saturating_add(cap)), ..e.clone() })
                .collect();
            let room = limit.saturating_sub(ordered.len());
            self.most(recipe, &near, &|item| count_of(&ordered, item), Some(room))
        };
        let change = (wanted.div_ceil(recipe.makes) * recipe.makes).min(most);
        if change == 0 {
            return;
        }
        let sets = change / recipe.makes;
        for list in valid {
            let mut remaining = sets;
            for (item, count) in list {
                if remaining == 0 {
                    break;
                }
                let moved = remaining.min(count);
                let there = self.order.iter().position(|o| o.payload == item);
                match there {
                    Some(i) if less => {
                        self.order[i].count = self.order[i].count.saturating_sub(moved);
                        if self.order[i].count == 0 {
                            self.order.remove(i);
                        }
                    }
                    Some(i) => self.order[i].count += moved,
                    None if less => {}
                    None => {
                        if let Some(entry) = stock.entries.iter().find(|e| e.payload == item) {
                            self.order.push(Stack { count: moved, ..entry.clone() });
                        }
                    }
                }
                remaining -= moved;
            }
        }
        let count = &mut recipes[at].output.count;
        *count = if less { count.saturating_sub(change) } else { *count + change };
        self.update(recipes);
    }

    /// `updateCraftableAmounts`: what the order still makes. Whether it has nothing besides.
    pub fn update(&self, recipes: &mut [Craftable<T, I>]) -> bool {
        let mut used: Vec<(T, u32)> = Vec::new();
        for recipe in recipes {
            let taken = |item: &T| used.iter().find(|u| u.0 == *item).map_or(0, |u| u.1);
            let (most, valid) = self.most(recipe, self.order, &taken, None);
            recipe.output.count = recipe.output.count.min(most);
            let sets = recipe.output.count / recipe.makes;
            for list in valid {
                let mut remaining = sets;
                for (item, count) in list {
                    let moved = remaining.min(count);
                    if moved == 0 {
                        break;
                    }
                    match used.iter_mut().find(|u| u.0 == item) {
                        Some(u) => u.1 += moved,
                        None => used.push((item, moved)),
                    }
                    remaining -= moved;
                }
            }
        }
        self.order.iter().all(|o| used.iter().any(|u| u.0 == o.payload && u.1 == o.count))
    }

    /// `sendIt`: what goes into each crafter, and how often. A pattern has one kind of item for each
    /// cell, so a recipe can take several.
    pub fn crafts(&self, recipes: &[Craftable<T, I>]) -> Vec<Craft<T>> {
        let mut all = Vec::new();
        for recipe in recipes {
            let target = recipe.output.count / recipe.makes;
            let mut left: Vec<(T, u32)> = self.order.iter().map(|o| (o.payload.clone(), o.count)).collect();
            let mut done = 0;
            while done < target {
                // `convertRecipeToPackageOrderContext`
                let mut pattern: Vec<Option<T>> = vec![None; 9];
                let mut rest = left.clone();
                for (ingredient, cell) in recipe.ingredients.iter().zip(&recipe.cells) {
                    let found = rest.iter_mut().find(|(item, n)| *n > 0 && (self.test)(ingredient, item));
                    if let (Some((item, n)), Some(place)) = (found, pattern.get_mut(*cell)) {
                        *n -= 1;
                        *place = Some(item.clone());
                    }
                }
                let mut count = 0;
                while count < target - done {
                    let mut next = left.clone();
                    let fits = pattern.iter().flatten().all(|item| {
                        next.iter_mut().find(|(there, n)| there == item && *n > 0).is_some_and(|there| {
                            there.1 -= 1;
                            true
                        })
                    });
                    if !fits || pattern.iter().all(Option::is_none) {
                        break;
                    }
                    left = next;
                    count += 1;
                }
                if count == 0 {
                    break;
                }
                all.push(Craft { pattern, count });
                done += count;
            }
        }
        all
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stack(payload: &'static str, count: u32) -> Stack<&'static str> {
        Stack { payload, count, maximum: 64 }
    }

    fn stock(items: &[(&'static str, u32)]) -> Summary<&'static str> {
        let mut all = Summary::default();
        for (item, count) in items {
            all.add(&stack(item, *count));
        }
        all
    }

    /// An ingredient is the end of the names it takes.
    fn ends(end: &&'static str, item: &&'static str) -> bool {
        item.ends_with(end)
    }

    fn recipe(output: &'static str, makes: u32, ingredients: &[&'static str]) -> Craftable<&'static str, &'static str> {
        let cells = (0..ingredients.len()).collect();
        Craftable { output: stack(output, 0), makes, id: output.to_owned(), ingredients: ingredients.to_vec(), cells }
    }

    fn ordered(order: &[Stack<&'static str>]) -> Vec<(&'static str, u32)> {
        order.iter().map(|o| (o.payload, o.count)).collect()
    }

    #[test]
    fn ingredients_are_ordered_in_whole_crafts() {
        let mut order = Vec::new();
        let mut recipes = [recipe("torch", 4, &["coal", "stick"])];
        let have = stock(&[("coal", 10), ("stick", 3)]);
        let mut orders = Orders { order: &mut order, test: &ends };
        orders.change(&mut recipes, 0, 1, &have, 9);
        assert_eq!(recipes[0].output.count, 4);
        orders.change(&mut recipes, 0, 64, &have, 9);
        // Three sticks are all there are.
        assert_eq!((recipes[0].output.count, ordered(orders.order)), (12, vec![("coal", 3), ("stick", 3)]));
        assert!(orders.update(&mut recipes));
        orders.change(&mut recipes, 0, -1, &have, 9);
        assert_eq!((recipes[0].output.count, ordered(orders.order)), (8, vec![("coal", 2), ("stick", 2)]));
        orders.change(&mut recipes, 0, -64, &have, 9);
        assert_eq!((recipes[0].output.count, orders.order.len()), (0, 0));
    }

    #[test]
    fn shared_items_are_divided() {
        let mut order = Vec::new();
        let mut recipes = [recipe("chest", 1, &["planks"; 8])];
        let have = stock(&[("oak_planks", 12), ("birch_planks", 5)]);
        let mut orders = Orders { order: &mut order, test: &ends };
        orders.change(&mut recipes, 0, 64, &have, 9);
        assert_eq!(recipes[0].output.count, 2);
        assert_eq!(orders.order.iter().map(|o| o.count).sum::<u32>(), 16);
        let crafts = orders.crafts(&recipes);
        assert_eq!(crafts.iter().map(|c| c.count).sum::<u32>(), 2);
        assert!(crafts.iter().all(|c| c.pattern.iter().flatten().count() == 8));
    }

    #[test]
    fn an_order_with_no_room_takes_no_new_items() {
        let mut order = vec![stack("dirt", 1)];
        let mut recipes = [recipe("torch", 4, &["coal", "stick"])];
        let have = stock(&[("coal", 10), ("stick", 3), ("dirt", 5)]);
        let mut orders = Orders { order: &mut order, test: &ends };
        orders.change(&mut recipes, 0, 1, &have, 2);
        assert_eq!((recipes[0].output.count, orders.order.len()), (0, 1));
        // Anything besides the ingredients makes it a plain order.
        orders.change(&mut recipes, 0, 1, &have, 9);
        assert_eq!(recipes[0].output.count, 4);
        assert!(!orders.update(&mut recipes));
    }

    #[test]
    fn a_smaller_order_makes_less() {
        let mut order = Vec::new();
        let mut recipes = [recipe("torch", 4, &["coal", "stick"])];
        let have = stock(&[("coal", 10), ("stick", 8)]);
        let mut orders = Orders { order: &mut order, test: &ends };
        orders.change(&mut recipes, 0, 16, &have, 9);
        orders.order[1].count = 1;
        assert!(!orders.update(&mut recipes));
        assert_eq!(recipes[0].output.count, 4);
    }
}
