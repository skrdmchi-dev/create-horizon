//! Sequenced assembly from Create 6.0.10 (`SequencedAssemblyRecipe`, `SequencedAssemblyItem`): items that
//! go through several machines, several times, and carry how far they got.
use std::sync::Arc;

use mod_api::*;

use crate::belt_hooks::BeltRandom;
use crate::engine::sequenced;
use crate::persistence::{child, int, put, put_int, put_text, text};
use crate::recipes::HeldItem;
use crate::stock_hooks::colored;
use crate::{make_stack, resolve_item_id};

pub const PROGRESS: &str = "create:sequenced_assembly";

pub enum Step {
    /// With one of these in hand.
    Deploy(&'static [&'static str]),
    Press,
    Fill(&'static str, u32),
}

pub struct Assembly {
    id: &'static str,
    ingredient: &'static [&'static str],
    transitional: &'static str,
    loops: u32,
    sequence: &'static [Step],
    results: &'static [(&'static str, f32)],
}

const NUGGETS: Step = Step::Deploy(&["minecraft:iron_nugget", "create:zinc_nugget"]);

/// `data/create/recipe/sequenced_assembly`
static ALL: [Assembly; 3] = [
    Assembly {
        id: "create:sequenced_assembly/precision_mechanism",
        ingredient: &["create:golden_sheet"],
        transitional: "create:incomplete_precision_mechanism",
        loops: 5,
        sequence: &[
            Step::Deploy(&["create:cogwheel"]),
            Step::Deploy(&["create:large_cogwheel"]),
            Step::Deploy(&["minecraft:iron_nugget"]),
        ],
        results: &[
            ("create:precision_mechanism", 120.0),
            ("create:golden_sheet", 8.0),
            ("create:andesite_alloy", 8.0),
            ("create:cogwheel", 5.0),
            ("minecraft:gold_nugget", 3.0),
            ("create:shaft", 2.0),
            ("create:crushed_raw_gold", 2.0),
            ("minecraft:iron_ingot", 1.0),
            ("minecraft:clock", 1.0),
        ],
    },
    Assembly {
        id: "create:sequenced_assembly/sturdy_sheet",
        ingredient: &["create:powdered_obsidian"],
        transitional: "create:unprocessed_obsidian_sheet",
        loops: 1,
        sequence: &[Step::Fill("minecraft:lava", 500), Step::Press, Step::Press],
        results: &[("create:sturdy_sheet", 1.0)],
    },
    Assembly {
        id: "create:sequenced_assembly/track",
        ingredient: &["minecraft:stone_slab", "minecraft:smooth_stone_slab", "minecraft:andesite_slab"],
        transitional: "create:incomplete_track",
        loops: 1,
        sequence: &[NUGGETS, NUGGETS, Step::Press],
        results: &[("create:track", 1.0)],
    },
];

/// What an item in the middle of an assembly knows.
fn progress(host: &dyn Host, stack: &ItemStack) -> Option<(String, i32)> {
    stack.components()?;
    let saved = stack.to_saved_nbt(host)?;
    let c = child(child(&saved, "components")?, PROGRESS)?;
    Some((text(c, "id")?, int(c, "step")?))
}

/// `appliesTo`, with the step it is at.
fn at_step(recipe: &Assembly, item: &str, progress: Option<&(String, i32)>) -> Option<sequenced::Step> {
    let step = match progress {
        Some((id, step)) => (recipe.transitional == item && recipe.id == id).then_some(*step)?,
        None => recipe.ingredient.contains(&item).then_some(0)?,
    };
    sequenced::step(recipe.sequence.len(), recipe.loops, step)
}

/// A step a machine can do.
#[derive(Clone, Copy)]
pub struct Next {
    recipe: &'static Assembly,
    step: sequenced::Step,
}

/// `SequencedAssemblyRecipe.getRecipe`: the first assembly whose next step `fits`.
pub fn next(host: &dyn Host, item: &HeldItem, fits: impl Fn(&Step) -> bool) -> Option<Next> {
    let known = |r: &Assembly| r.transitional == item.item_id || r.ingredient.contains(&item.item_id.as_str());
    if !ALL.iter().any(known) {
        return None;
    }
    let progress = item.data.as_ref().and_then(|d| progress(host, d));
    ALL.iter().find_map(|recipe| {
        let step = at_step(recipe, &item.item_id, progress.as_ref())?;
        fits(&recipe.sequence[step.recipe_index]).then_some(Next { recipe, step })
    })
}

pub fn deploys(host: &dyn Host, item: &HeldItem, held: &str) -> Option<Next> {
    next(host, item, |s| matches!(s, Step::Deploy(with) if with.contains(&held)))
}

pub fn presses(host: &dyn Host, item: &HeldItem) -> Option<Next> {
    next(host, item, |s| matches!(s, Step::Press))
}

/// The step in which a fluid takes it further, with which one and how much.
pub fn fills(host: &dyn Host, item: &HeldItem) -> Option<(Next, &'static str, u32)> {
    let next = next(host, item, |s| matches!(s, Step::Fill(..)))?;
    let Step::Fill(fluid, amount) = next.recipe.sequence[next.step.recipe_index] else { return None };
    Some((next, fluid, amount))
}

impl Next {
    /// `advance`: the item one step further, or what comes out in the end.
    pub fn made(&self, host: &dyn Host, random: &mut BeltRandom) -> Option<HeldItem> {
        let Some(progress) = self.step.next else {
            let weights: Vec<f32> = self.recipe.results.iter().map(|r| r.1).collect();
            let roll = random.next(1 << 24) as f32 / (1 << 24) as f32;
            return sequenced::roll_result(&weights, roll).map(|i| HeldItem::new(self.recipe.results[i].0, 1));
        };
        let mut saved = make_stack(host, self.recipe.transitional, 1)?.to_saved_nbt(host)?;
        let mut c = child(&saved, "components").cloned().unwrap_or_default();
        let mut ours = Compound::new();
        put_text(&mut ours, "id", self.recipe.id);
        put_int(&mut ours, "step", progress.step);
        put(&mut ours, "progress", Tag::Float(progress.fraction.to_bits()));
        put(&mut c, PROGRESS, Tag::Compound(ours));
        put(&mut saved, "components", Tag::Compound(c));
        Some(HeldItem::of(host, &ItemStack::from_saved_nbt(host, &saved)?))
    }
}

// ---------------------------------------------------------------------------------------------
// How the items look
// ---------------------------------------------------------------------------------------------

/// `getProgress`
fn fraction(host: &dyn Host, stack: &ItemStack) -> f32 {
    let Some((id, step)) = progress(host, stack) else { return 0.0 };
    let recipe = ALL.iter().find(|r| r.id == id);
    recipe.map_or(0.0, |r| step as f32 / (r.sequence.len() as u32 * r.loops) as f32)
}

/// `Color.mixColors`
fn mix(a: u32, b: u32, share: f32) -> u32 {
    [16, 8, 0].into_iter().fold(0, |all, shift| {
        let part = |c: u32| (c >> shift & 0xFF) as f32;
        all | ((part(a) + (part(b) - part(a)) * share) as u32) << shift
    })
}

struct Unfinished;

#[mod_api::horizon_mod]
impl ItemPart for Unfinished {
    fn item_bar(&self, host: &dyn ClientHost, event: &mut ItemBarEvent<'_>) {
        let share = fraction(host, event.stack);
        *event.bar = Some(((share * 13.0).round() as i32, mix(0xFF_C074, 0x46_FFE0, share)));
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    for recipe in &ALL {
        let item = registrar.item_key(recipe.transitional);
        registrar.attach_item_part(item, "create_unfinished", Arc::new(Unfinished));
    }
}

fn name_key(id: &str, kind: &str) -> String {
    format!("{kind}.{}", id.replace(':', "."))
}

/// `getDescriptionForAssembly`
fn description(step: &Step) -> Text {
    let said = |key: &str, plain: &str, with: Vec<Text>| {
        Text::translate_with_fallback(format!("create.recipe.assembly.{key}"), plain, with)
    };
    match step {
        Step::Deploy(with) => {
            let kind = if with[0].ends_with("cogwheel") { "block" } else { "item" };
            said("deploying_item", "Deploy %1$s", vec![Text::translate(name_key(with[0], kind), Vec::new())])
        }
        Step::Press => said("pressing", "Process in Press", Vec::new()),
        Step::Fill(fluid, _) => {
            said("spout_filling_fluid", "Spout %1$s", vec![Text::translate(name_key(fluid, "block"), Vec::new())])
        }
    }
}

/// `addToTooltip`
pub fn item_tooltip(host: &dyn ClientHost, event: &mut ItemTooltipEvent<'_>) {
    let Some(id) = resolve_item_id(host, event.stack.item()) else { return };
    if !ALL.iter().any(|r| r.transitional == id) {
        return;
    }
    let Some((id, step)) = progress(host, event.stack) else { return };
    let Some(recipe) = ALL.iter().find(|r| r.id == id) else { return };
    let length = recipe.sequence.len();
    let total = length * recipe.loops as usize;
    let step = usize::try_from(step).unwrap_or(0);
    let said = |key: &str, plain: &str, with: Vec<Text>, color: &str| {
        colored(Text::translate_with_fallback(format!("create.recipe.{key}"), plain, with), color)
    };
    let mut lines = vec![
        Text::literal(String::new()),
        said("sequenced_assembly", "Recipe Sequence", Vec::new(), "gray"),
        said(
            "assembly.progress",
            "Progress: %1$s/%2$s",
            [step, total].map(|n| Text::literal(n.to_string())).into(),
            "dark_gray",
        ),
    ];
    for i in 0..length.min(total.saturating_sub(step)) {
        let what = description(&recipe.sequence[(i + step) % length]);
        lines.push(if i == 0 {
            said("assembly.next", "Next: %1$s", vec![what], "aqua")
        } else {
            colored(Text::literal("-> ").append(what), "dark_aqua")
        });
    }
    event.lines.extend(lines.into_iter().map(|l| (l, u32::MAX)));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_item_starts_and_a_begun_one_goes_on() {
        let [mechanism, _, track] = &ALL;
        assert_eq!(at_step(mechanism, "create:golden_sheet", None).unwrap().recipe_index, 0);
        assert!(at_step(mechanism, mechanism.transitional, None).is_none());
        let at = |id: &str, step| Some((id.to_owned(), step));
        let on = at_step(mechanism, mechanism.transitional, at(mechanism.id, 4).as_ref()).unwrap();
        assert_eq!((on.recipe_index, on.next.unwrap().step), (1, 5));
        assert!(at_step(mechanism, mechanism.transitional, at(track.id, 4).as_ref()).is_none());
        let last = at_step(track, track.transitional, at(track.id, 2).as_ref()).unwrap();
        assert!(matches!(track.sequence[last.recipe_index], Step::Press) && last.next.is_none());
    }

    #[test]
    fn the_bar_goes_from_orange_to_teal() {
        assert_eq!(mix(0xFF_C074, 0x46_FFE0, 0.0), 0xFF_C074);
        assert_eq!(mix(0xFF_C074, 0x46_FFE0, 1.0), 0x46_FFE0);
    }
}
