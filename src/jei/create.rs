//! What Create adds to JEI (`compat/jei/CreateJEI` and its categories): a page for every way its
//! machines process things, with the machine drawn at work, and its fluids among the ingredients.
//!
//! Create's own recipes come from `create_recipes.rs` (`scripts/generate_jei_recipes.py`); what its
//! machines do with the game's recipes is worked out here from the recipes in force, as there.

use std::collections::HashSet;

use mod_api::*;

use crate::jei::create_recipes;
use crate::jei::index::{Builder, Clock, Disp, Rec};
use crate::jei::layout::Rect;
use crate::jei::models::{Axis, Models, Pose, Stage};
use crate::jei::recipes::{self, Category, Layout, Registry, Shape};
use crate::jei::subtypes;
use crate::jei::{HOVER_FILL, TEXT_WHITE, draw_disp, item_tooltip_lines, styled, tr};

// ---------------------------------------------------------------- categories

struct Page {
    uid: &'static str,
    title: &'static str,
    icon: &'static str,
    small_icon: Option<&'static str>,
    catalysts: &'static [&'static str],
    size: (f32, f32),
}

const fn page(uid: &'static str, title: &'static str, icon: &'static str, small: &'static str, catalysts: &'static [&'static str], w: f32, h: f32) -> Page {
    Page { uid, title, icon, small_icon: if small.is_empty() { None } else { Some(small) }, catalysts, size: (w, h) }
}

const FAN: &[&str] = &["create:encased_fan"];
const MIXER: &[&str] = &["create:mechanical_mixer", "create:basin"];
const PRESS: &[&str] = &["create:mechanical_press", "create:basin"];
const SAW: &[&str] = &["create:mechanical_saw"];
const CRAFTER: &[&str] = &["create:mechanical_crafter"];

/// `CreateJEI.loadCategories`, in its order.
const PAGES: [Page; 23] = [
    page("create:milling", "create.recipe.milling", "create:millstone", "create:wheat_flour", &["create:millstone"], 177.0, 53.0),
    page("create:crushing", "create.recipe.crushing", "create:crushing_wheel", "create:crushed_raw_gold", &["create:crushing_wheel"], 177.0, 100.0),
    page("create:pressing", "create.recipe.pressing", "create:mechanical_press", "create:iron_sheet", &["create:mechanical_press"], 177.0, 70.0),
    page("create:fan_washing", "create.recipe.fan_washing", "create:propeller", "minecraft:water_bucket", FAN, 178.0, 72.0),
    page("create:fan_smoking", "create.recipe.fan_smoking", "create:propeller", "minecraft:campfire", FAN, 178.0, 72.0),
    page("create:fan_blasting", "create.recipe.fan_blasting", "create:propeller", "minecraft:lava_bucket", FAN, 178.0, 72.0),
    page("create:fan_haunting", "create.recipe.fan_haunting", "create:propeller", "minecraft:soul_campfire", FAN, 178.0, 72.0),
    page("create:mixing", "create.recipe.mixing", "create:mechanical_mixer", "create:basin", MIXER, 177.0, 103.0),
    page("create:automatic_shapeless", "create.recipe.automatic_shapeless", "create:mechanical_mixer", "minecraft:crafting_table", MIXER, 177.0, 85.0),
    page("create:automatic_brewing", "create.recipe.automatic_brewing", "create:mechanical_mixer", "minecraft:brewing_stand", MIXER, 177.0, 103.0),
    page("create:packing", "create.recipe.packing", "create:mechanical_press", "create:basin", PRESS, 177.0, 103.0),
    page("create:automatic_packing", "create.recipe.automatic_packing", "create:mechanical_press", "minecraft:crafting_table", PRESS, 177.0, 85.0),
    page("create:sawing", "create.recipe.sawing", "create:mechanical_saw", "minecraft:oak_log", SAW, 177.0, 70.0),
    page("create:block_cutting", "create.recipe.block_cutting", "create:mechanical_saw", "minecraft:stone_brick_stairs", SAW, 177.0, 70.0),
    page("create:sandpaper_polishing", "create.recipe.sandpaper_polishing", "create:sand_paper", "", &["create:sand_paper", "create:red_sand_paper"], 177.0, 55.0),
    page("create:item_application", "create.recipe.item_application", "create:brass_hand", "", &[], 177.0, 60.0),
    page("create:deploying", "create.recipe.deploying", "create:deployer", "", &["create:deployer", "create:depot", "create:belt_connector"], 177.0, 70.0),
    page("create:spout_filling", "create.recipe.spout_filling", "create:spout", "minecraft:water_bucket", &["create:spout"], 177.0, 70.0),
    page("create:draining", "create.recipe.draining", "create:item_drain", "minecraft:water_bucket", &["create:item_drain"], 177.0, 50.0),
    page("create:automatic_shaped", "create.recipe.automatic_shaped", "create:mechanical_crafter", "", CRAFTER, 177.0, 107.0),
    page("create:mechanical_crafting", "create.recipe.mechanical_crafting", "create:mechanical_crafter", "", CRAFTER, 177.0, 107.0),
    page("create:sequenced_assembly", "create.recipe.sequenced_assembly", "create:precision_mechanism", "", &[], 180.0, 115.0),
    page("create:mystery_conversion", "create.recipe.mystery_conversion", "create:peculiar_bell", "", &[], 177.0, 50.0),
];

impl Category for Page {
    fn uid(&self) -> &'static str {
        self.uid
    }
    fn title_key(&self) -> &'static str {
        self.title
    }
    fn icon(&self) -> &'static str {
        self.icon
    }
    fn small_icon(&self) -> Option<&'static str> {
        self.small_icon
    }
    fn catalysts(&self) -> &'static [&'static str] {
        self.catalysts
    }
    /// `ProcessingViaFanCategory.getFan`
    fn catalyst_name(&self) -> Option<&'static str> {
        match self.uid {
            "create:fan_washing" => Some("create.recipe.fan_washing.fan"),
            "create:fan_smoking" => Some("create.recipe.fan_smoking.fan"),
            "create:fan_blasting" => Some("create.recipe.fan_blasting.fan"),
            "create:fan_haunting" => Some("create.recipe.fan_haunting.fan"),
            _ => None,
        }
    }
    fn size(&self) -> (f32, f32) {
        self.size
    }
    /// These pages place their own slots ([`View`]).
    fn layout(&self, _: &Shape) -> Layout {
        Layout::default()
    }
}

pub fn register(reg: &mut Registry) {
    for p in PAGES {
        reg.register(Box::new(p));
    }
}

// ---------------------------------------------------------------- fluids

/// A fluid is a [`Disp`] of the item that holds it with `{fluid:<id>}` as its subtype: `<id>` is a
/// fluid's id, or for a potion the bottle's item id, a `/` and the potion's.
const FLUID: &str = "{fluid:";

const FLUIDS: [(&str, &str, &str, &str); 6] = [
    // fluid, the item that holds it, its name, its texture
    ("minecraft:water", "minecraft:water_bucket", "block.minecraft.water", "minecraft:block/water_still"),
    ("minecraft:lava", "minecraft:lava_bucket", "block.minecraft.lava", "minecraft:block/lava_still"),
    ("minecraft:milk", "minecraft:milk_bucket", "", "create:fluid/milk_still"),
    ("create:honey", "create:honey_bucket", "fluid.create.honey", "create:fluid/honey_still"),
    ("create:chocolate", "create:chocolate_bucket", "fluid.create.chocolate", "create:fluid/chocolate_still"),
    ("create:tea", "create:builders_tea", "fluid.create.tea", "create:fluid/tea_still"),
];

/// Which fluid `d` is, when it is one.
pub fn fluid_of(sub: Option<&str>) -> Option<&str> {
    sub?.strip_prefix(FLUID)?.strip_suffix('}')
}

/// The item that stands for `fluid`.
fn holder(fluid: &str) -> &str {
    match fluid.split_once('/') {
        Some((bottle, _)) => bottle,
        None => FLUIDS.iter().find(|f| f.0 == fluid).map_or("minecraft:bucket", |f| f.1),
    }
}

/// The fluid's own id: every potion is the one potion fluid.
pub fn fluid_id(fluid: &str) -> &str {
    if fluid.contains('/') { "create:potion" } else { fluid }
}

/// `amount` mB of `fluid`.
pub fn fluid_disp(host: &dyn Host, fluid: &str, amount: u32) -> Option<Disp> {
    let sub = Some(format!("{FLUID}{fluid}}}"));
    let key = Identifier::parse(holder(fluid)).ok().and_then(|i| host.item_key(&i))?;
    let stack = match fluid.split_once('/') {
        Some((bottle, potion)) => Some(host.item_from_snbt(&subtypes::stack_snbt(bottle, &subtypes::potion(potion), 1))?),
        None => None,
    };
    Some(Disp { key, stack, count: amount, sub })
}

/// `PotionFluidHandler.getFluidFromPotion`
fn potion_fluid(bottle: &str, potion: &str) -> String {
    if potion == "minecraft:water" && bottle == "minecraft:potion" { potion.to_string() } else { format!("{bottle}/{potion}") }
}

/// The fluids the ingredient list shows: `CreateJEI.registerExtraIngredients` adds the potions,
/// one for each set of effects.
pub fn listed_fluids(potions: &[String]) -> Vec<String> {
    let base = |p: &&String| !p.contains(":long_") && !p.contains(":strong_");
    FLUIDS.iter().map(|f| f.0.to_string()).chain(potions.iter().filter(base).map(|p| format!("minecraft:potion/{p}"))).collect()
}

pub fn fluid_name(host: &dyn ClientHost, fluid: &str, stack: Option<&ItemStack>) -> String {
    if let Some(s) = stack {
        return host.hover_name(s);
    }
    let key = FLUIDS.iter().find(|f| f.0 == fluid).map_or("", |f| f.2);
    // NeoForge's own fluid; no language file here names it.
    host.translate(key).unwrap_or_else(|| "Milk".to_string())
}

/// `PotionContents.getColor` for the game's potions: their effect's colour.
fn potion_color(potion: &str) -> u32 {
    let name = potion.split_once(':').map_or(potion, |p| p.1);
    let strong = name.starts_with("strong_");
    0xFF00_0000
        | match name.trim_start_matches("long_").trim_start_matches("strong_") {
            "night_vision" => 0xC2FF66,
            "invisibility" => 0xF6F6F6,
            "leaping" => 0xFDFF84,
            "fire_resistance" => 0xFF9900,
            "swiftness" => 0x33EBFF,
            "slowness" => 0x8BAFE0,
            // Slowness and Resistance, mixed by their levels.
            "turtle_master" if strong => mix((0x8BAFE0, 6), (0x9146F0, 4)),
            "turtle_master" => mix((0x8BAFE0, 4), (0x9146F0, 3)),
            "water_breathing" => 0x98DAC0,
            "healing" => 0xF82423,
            "harming" => 0xA9656A,
            "poison" => 0x87A363,
            "regeneration" => 0xCD5CAB,
            "strength" => 0xFFC700,
            "weakness" => 0x484D48,
            "luck" => 0x59C106,
            "slow_falling" => 0xF3CFB9,
            "wind_charged" => 0xBDC9FF,
            "weaving" => 0x78695A,
            "oozing" => 0x99FFA3,
            "infested" => 0x8C9B8C,
            _ => 0x385DC6,
        }
}

fn mix(a: (u32, u32), b: (u32, u32)) -> u32 {
    let ch = |k: u32| (((a.0 >> k) & 255) * a.1 + ((b.0 >> k) & 255) * b.1) / (a.1 + b.1) << k;
    ch(0) | ch(8) | ch(16)
}

/// A fluid's texture and tint.
fn fluid_look(fluid: &str) -> (&'static str, u32) {
    match fluid.split_once('/') {
        Some((_, potion)) => ("create:fluid/potion_still", potion_color(potion)),
        None => {
            let tint = if fluid == "minecraft:water" { 0xFF3F_76E4 } else { 0xFFFF_FFFF };
            (FLUIDS.iter().find(|f| f.0 == fluid).map_or("minecraft:block/water_still", |f| f.3), tint)
        }
    }
}

/// `fluid` filling a slot.
pub fn draw_fluid(draw: &mut dyn DrawContext, fluid: &str, at: [f32; 2], size: f32) {
    let (sprite, tint) = fluid_look(fluid);
    let name = sprite.strip_prefix("minecraft:").unwrap_or(sprite);
    if !draw.sprite(name, [0.0, 0.0, 16.0, 16.0], [at[0], at[1], size, size], Some(tint)) {
        draw.fluid(fluid, at, size);
    }
}

// ---------------------------------------------------------------- recipes

/// One result: an item or an exact stack, and its count.
#[derive(Clone)]
enum Out {
    Item(String, u32),
    Stack(ItemStack),
}

impl Out {
    fn is(&self, key: ItemKey, id: &str) -> bool {
        match self {
            Out::Item(i, _) => i == id,
            Out::Stack(s) => s.item() == key,
        }
    }
}

/// A recipe before its page is made: ids only.
#[derive(Clone, Default)]
struct Spec {
    cat: &'static str,
    id: String,
    /// Per ingredient, what it takes; empty for an empty cell of a pattern.
    ins: Vec<Vec<String>>,
    fluids: Vec<(String, u32)>,
    /// Per result slot, what it shows in turn, and its chance.
    outs: Vec<(Vec<Out>, f32)>,
    fluids_out: Vec<(String, u32)>,
    heat: u8,
    /// `keep`, a pattern's width, or a sequence's loops and steps.
    extra: String,
}

impl Spec {
    fn new(cat: &'static str, id: impl Into<String>, ins: Vec<Vec<String>>, outs: Vec<(Vec<Out>, f32)>) -> Self {
        Self { cat, id: id.into(), ins, outs, ..Default::default() }
    }
    fn names(&self, key: ItemKey, id: &str) -> bool {
        self.ins.iter().flatten().any(|i| i == id)
            || self.outs.iter().flat_map(|o| &o.0).any(|o| o.is(key, id))
            || self.fluids.iter().chain(&self.fluids_out).any(|f| holder(&f.0) == id)
            || (self.heat == 2 && id == "create:blaze_cake")
    }
}

fn one(id: &str) -> Vec<String> {
    vec![id.to_string()]
}

fn whole(id: &str) -> (Vec<Out>, f32) {
    (vec![Out::Item(id.to_string(), 1)], 1.0)
}

/// Every recipe of Create's pages, gathered over a few calls.
#[derive(Default)]
pub struct Recipes {
    specs: Vec<Spec>,
    stage: usize,
    built: HashSet<usize>,
}

/// The game's recipe lists the pages read, as `index::RECIPE_STAGES` numbers them.
const CRAFTING: usize = 0;
const SMELTING: usize = 1;
const BLASTING: usize = 2;
const SMOKING: usize = 3;
const STONECUTTING: usize = 5;

/// An item with a name of its own, for [`named_stack`].
const ANY_AXE: &str = "any axe";

type Lists<'a> = dyn FnMut(&mut Clock<'_>, usize) -> Option<std::sync::Arc<[Recipe]>> + 'a;

impl Recipes {
    /// Gathers what is not yet; true once all is there.
    pub fn gather(&mut self, clk: &mut Clock<'_>, potions: &[String], lists: &mut Lists<'_>) -> bool {
        while self.stage < 7 {
            if !clk.more() {
                return false;
            }
            let stage = self.stage;
            let mut raw = |clk: &mut Clock<'_>, i: usize| lists(clk, i);
            let made = match stage {
                0 => Some(read_table()),
                1 => Some(fixed(clk.host)),
                2 => Some(potion_recipes(potions)),
                3 => (|| Some(smoking(&raw(clk, SMOKING)?)))(),
                4 => (|| Some(blasting(&raw(clk, SMELTING)?, &raw(clk, BLASTING)?, &raw(clk, SMOKING)?)))(),
                5 => (|| Some(block_cutting(&raw(clk, STONECUTTING)?)))(),
                _ => (|| Some(crafting(&raw(clk, CRAFTING)?)))(),
            };
            let Some(made) = made else { return false };
            self.specs.extend(made);
            self.stage += 1;
            clk.did();
        }
        true
    }

    /// The recipes not built yet that name item `key`.
    pub fn naming(&self, key: ItemKey, id: &str) -> Vec<usize> {
        (0..self.specs.len()).filter(|i| !self.built.contains(i) && self.specs[*i].names(key, id)).collect()
    }
    /// The recipes not built yet of page `uid`.
    pub fn of_page(&self, uid: &str) -> Vec<usize> {
        (0..self.specs.len()).filter(|i| !self.built.contains(i) && self.specs[*i].cat == uid).collect()
    }
    pub fn with_id(&self, uid: &str, id: &str) -> Option<usize> {
        (0..self.specs.len()).find(|i| !self.built.contains(i) && self.specs[*i].cat == uid && self.specs[*i].id == id)
    }
    /// Makes recipe `i` ready to draw.
    pub fn build(&mut self, b: &mut Builder<'_>, reg: &Registry, i: usize) -> Option<Rec> {
        self.built.insert(i);
        let spec = self.specs.get(i)?;
        build(b, reg.index(spec.cat)?, spec)
    }
}

/// Create's own recipes.
fn read_table() -> Vec<Spec> {
    let mut groups: Vec<Vec<String>> = Vec::new();
    let mut out = Vec::new();
    for line in create_recipes::TABLE.lines() {
        let f: Vec<&str> = line.split('\t').collect();
        let list = |s: &str| -> Vec<String> { s.split(',').filter(|i| !i.is_empty()).map(str::to_string).collect() };
        if line.starts_with('@') {
            groups.push(list(f.get(1).unwrap_or(&"")));
            continue;
        }
        let [page, id, ins, fluids, outs, fluids_out, heat, extra] = f[..] else { continue };
        let Some(cat) = PAGES.iter().map(|p| p.uid).find(|u| u.strip_prefix("create:") == Some(page)) else { continue };
        let split = |s: &'static str| s.split(';').filter(|p| !p.is_empty());
        let any = |s: &str| match s.strip_prefix('@') {
            Some(n) => n.parse::<usize>().ok().and_then(|n| groups.get(n)).cloned().unwrap_or_default(),
            None => list(s),
        };
        let fluid = |s: &str| {
            let (name, n) = s.rsplit_once('*').unwrap_or((s, "0"));
            let name = name.strip_prefix("potion:").map_or_else(|| name.to_string(), |p| format!("minecraft:potion/{p}"));
            (name, n.parse().unwrap_or(0))
        };
        let result = |s: &str| {
            let mut p = s.split('*');
            let id = p.next().unwrap_or("").to_string();
            let count = p.next().and_then(|n| n.parse().ok()).unwrap_or(1);
            (vec![Out::Item(id, count)], p.next().and_then(|n| n.parse().ok()).unwrap_or(1.0))
        };
        out.push(Spec {
            cat,
            id: id.to_string(),
            // A pattern keeps its empty cells.
            ins: if ins.is_empty() { Vec::new() } else { ins.split(';').map(any).collect() },
            fluids: split(fluids).map(fluid).collect(),
            outs: split(outs).map(result).collect(),
            fluids_out: split(fluids_out).map(fluid).collect(),
            heat: match heat {
                "heated" => 1,
                "superheated" => 2,
                _ => 0,
            },
            extra: extra.to_string(),
        });
    }
    // `addTypedRecipesExcluding(MILLING, CRUSHING)`: the wheels mill what they have no recipe for.
    let crushed: Vec<Vec<String>> = out.iter().filter(|s| s.cat == "create:crushing").map(|s| s.ins[0].clone()).collect();
    let milled: Vec<Spec> = out
        .iter()
        .filter(|s| s.cat == "create:milling" && !crushed.iter().any(|c| c.contains(&s.ins[0][0])))
        .map(|s| Spec { cat: "create:crushing", ..s.clone() })
        .collect();
    let after = out.iter().rposition(|s| s.cat == "create:crushing").map_or(out.len(), |i| i + 1);
    out.splice(after..after, milled);
    out
}

/// Log stripping, the bucket pages, the conversions and the toolbox colours.
fn fixed(host: &dyn ClientHost) -> Vec<Spec> {
    let mut out = Vec::new();
    // `LogStrippingFakeRecipes`
    let known = |id: &str| Identifier::parse(id).ok().and_then(|i| host.item_key(&i)).is_some();
    let tags = host.tags();
    let logs = Identifier::parse("minecraft:logs").ok().and_then(|i| tags.key(&i)).and_then(|k| tags.items(k)).unwrap_or_default();
    for log in logs {
        let id = log.id(host).to_string();
        let Some((space, path)) = id.split_once(':') else { continue };
        let stripped = format!("{space}:stripped_{path}");
        if known(&stripped) {
            out.push(Spec {
                extra: "keep".into(),
                ..Spec::new("create:item_application", format!("{stripped}_via_vanilla_stripping"), vec![one(&id), one(ANY_AXE)], vec![whole(&stripped)])
            });
        }
    }
    // `SpoutCategory.consumeRecipes` and `ItemDrainCategory.consumeRecipes`, for the buckets.
    for (fluid, bucket, ..) in FLUIDS.iter().filter(|f| f.1.ends_with("_bucket")) {
        let name = |s: &str| s.replace(':', "_");
        out.push(Spec {
            fluids: vec![(fluid.to_string(), 1000)],
            ..Spec::new("create:spout_filling", format!("create:fill_minecraft_bucket_with_{}", name(fluid)), vec![one("minecraft:bucket")], vec![whole(bucket)])
        });
        out.push(Spec {
            fluids_out: vec![(fluid.to_string(), 1000)],
            ..Spec::new("create:draining", format!("create:empty_{}_of_{}", name(bucket), name(fluid)), vec![one(bucket)], vec![whole("minecraft:bucket")])
        });
    }
    // `MysteriousItemConversionCategory.RECIPES`
    for (i, (from, to)) in [("create:empty_blaze_burner", "create:blaze_burner"), ("create:peculiar_bell", "create:haunted_bell")].into_iter().enumerate() {
        out.push(Spec::new("create:mystery_conversion", format!("create:conversion_{i}"), vec![one(from)], vec![whole(to)]));
    }
    // `ToolboxColoringRecipeMaker`
    for color in ["white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue", "green", "red", "black"] {
        let ins = vec![one("create:brown_toolbox"), one(&format!("minecraft:{color}_dye"))];
        out.push(Spec::new("minecraft:crafting", format!("create:create.toolbox.color/{color}"), ins, vec![whole(&format!("create:{color}_toolbox"))]));
    }
    out
}

/// `PotionBrewing.addVanillaMixes`: potion, ingredient, potion.
const BREWS: &[(&str, &str, &str)] = &[
    ("water", "glowstone_dust", "thick"),
    ("water", "redstone", "mundane"),
    ("water", "nether_wart", "awkward"),
    ("water", "breeze_rod", "mundane"),
    ("awkward", "breeze_rod", "wind_charged"),
    ("water", "slime_block", "mundane"),
    ("awkward", "slime_block", "oozing"),
    ("water", "stone", "mundane"),
    ("awkward", "stone", "infested"),
    ("water", "cobweb", "mundane"),
    ("awkward", "cobweb", "weaving"),
    ("awkward", "golden_carrot", "night_vision"),
    ("night_vision", "redstone", "long_night_vision"),
    ("night_vision", "fermented_spider_eye", "invisibility"),
    ("long_night_vision", "fermented_spider_eye", "long_invisibility"),
    ("invisibility", "redstone", "long_invisibility"),
    ("water", "magma_cream", "mundane"),
    ("awkward", "magma_cream", "fire_resistance"),
    ("fire_resistance", "redstone", "long_fire_resistance"),
    ("water", "rabbit_foot", "mundane"),
    ("awkward", "rabbit_foot", "leaping"),
    ("leaping", "redstone", "long_leaping"),
    ("leaping", "glowstone_dust", "strong_leaping"),
    ("leaping", "fermented_spider_eye", "slowness"),
    ("long_leaping", "fermented_spider_eye", "long_slowness"),
    ("slowness", "redstone", "long_slowness"),
    ("slowness", "glowstone_dust", "strong_slowness"),
    ("awkward", "turtle_helmet", "turtle_master"),
    ("turtle_master", "redstone", "long_turtle_master"),
    ("turtle_master", "glowstone_dust", "strong_turtle_master"),
    ("swiftness", "fermented_spider_eye", "slowness"),
    ("long_swiftness", "fermented_spider_eye", "long_slowness"),
    ("water", "sugar", "mundane"),
    ("awkward", "sugar", "swiftness"),
    ("swiftness", "redstone", "long_swiftness"),
    ("swiftness", "glowstone_dust", "strong_swiftness"),
    ("awkward", "pufferfish", "water_breathing"),
    ("water_breathing", "redstone", "long_water_breathing"),
    ("water", "glistering_melon_slice", "mundane"),
    ("awkward", "glistering_melon_slice", "healing"),
    ("healing", "glowstone_dust", "strong_healing"),
    ("healing", "fermented_spider_eye", "harming"),
    ("strong_healing", "fermented_spider_eye", "strong_harming"),
    ("harming", "glowstone_dust", "strong_harming"),
    ("poison", "fermented_spider_eye", "harming"),
    ("long_poison", "fermented_spider_eye", "harming"),
    ("strong_poison", "fermented_spider_eye", "strong_harming"),
    ("water", "spider_eye", "mundane"),
    ("awkward", "spider_eye", "poison"),
    ("poison", "redstone", "long_poison"),
    ("poison", "glowstone_dust", "strong_poison"),
    ("water", "ghast_tear", "mundane"),
    ("awkward", "ghast_tear", "regeneration"),
    ("regeneration", "redstone", "long_regeneration"),
    ("regeneration", "glowstone_dust", "strong_regeneration"),
    ("water", "blaze_powder", "mundane"),
    ("awkward", "blaze_powder", "strength"),
    ("strength", "redstone", "long_strength"),
    ("strength", "glowstone_dust", "strong_strength"),
    ("water", "fermented_spider_eye", "weakness"),
    ("weakness", "redstone", "long_weakness"),
    ("awkward", "phantom_membrane", "slow_falling"),
    ("slow_falling", "redstone", "long_slow_falling"),
];

const BOTTLES: [&str; 3] = ["minecraft:potion", "minecraft:splash_potion", "minecraft:lingering_potion"];

/// `PotionMixingRecipes`, and the potions of the Spout and the Item Drain.
fn potion_recipes(potions: &[String]) -> Vec<Spec> {
    let mut out = Vec::new();
    let mut brew = |ingredient: &str, from: String, to: String| {
        let id = format!("create:potion_mixing_vanilla_{}", out.len());
        out.push(Spec {
            fluids: vec![(from, 1000)],
            fluids_out: vec![(to, 1000)],
            heat: 1,
            ..Spec::new("create:automatic_brewing", id, vec![one(ingredient)], Vec::new())
        });
    };
    for bottle in BOTTLES {
        for (from, with, to) in BREWS {
            let fluid = |p: &str| potion_fluid(bottle, &format!("minecraft:{p}"));
            brew(&format!("minecraft:{with}"), fluid(from), fluid(to));
        }
    }
    for (from, with, to) in [(BOTTLES[0], "minecraft:gunpowder", BOTTLES[1]), (BOTTLES[1], "minecraft:dragon_breath", BOTTLES[2])] {
        for p in potions {
            brew(with, potion_fluid(from, p), potion_fluid(to, p));
        }
    }
    for bottle in BOTTLES {
        for p in potions {
            let fluid = vec![(potion_fluid(bottle, p), 250)];
            // The bottle itself: an item with its potion, see `item`.
            let full = format!("{bottle}{}", subtypes::potion(p));
            let glass = "minecraft:glass_bottle";
            let id = |what: &str| format!("create:potions/{what}/{}/{}", &bottle[10..], p.replace(':', "_"));
            out.push(Spec { fluids: fluid.clone(), ..Spec::new("create:spout_filling", id("fill"), vec![one(glass)], vec![whole(&full)]) });
            out.push(Spec { fluids_out: fluid, ..Spec::new("create:draining", id("empty"), vec![one(&full)], vec![whole(glass)]) });
        }
    }
    out
}

/// What an ingredient takes, in the game's order.
fn takes(i: &Ingredient) -> Vec<String> {
    if !i.order.is_empty() {
        return i.order.clone();
    }
    let mut ids: Vec<String> = i.items.iter().cloned().collect();
    ids.sort();
    ids
}

/// `AllRecipeTypes.CAN_BE_AUTOMATED`
fn automated(r: &Recipe) -> bool {
    !r.id.ends_with("_manual_only")
}

fn results(r: &Recipe) -> Vec<(Vec<Out>, f32)> {
    r.results.first().map(|s| vec![(vec![Out::Stack(s.clone())], 1.0)]).unwrap_or_default()
}

fn cooked(cat: &'static str, r: &Recipe) -> Option<Spec> {
    let i = r.ingredients.first()?;
    (automated(r) && !r.results.is_empty()).then(|| Spec::new(cat, r.id.clone(), vec![takes(i)], results(r)))
}

fn smoking(list: &[Recipe]) -> Vec<Spec> {
    list.iter().filter_map(|r| cooked("create:fan_smoking", r)).collect()
}

/// Smelting the Blast Furnace has no recipe for, then blasting, without what smoking does.
fn blasting(smelting: &[Recipe], blasting: &[Recipe], smoking: &[Recipe]) -> Vec<Spec> {
    // `CreateJEI.doInputsMatch`
    let same_input = |a: &Recipe, b: &Recipe| match (a.ingredients.first(), b.ingredients.first()) {
        (Some(a), Some(b)) => takes(a).first().is_some_and(|i| b.items.contains(i)),
        _ => false,
    };
    let same_output = |a: &Recipe, b: &Recipe| a.results.first().map(ItemStack::item) == b.results.first().map(ItemStack::item);
    smelting
        .iter()
        .filter(|r| !blasting.iter().any(|b| same_input(r, b)))
        .chain(blasting)
        .filter(|r| !smoking.iter().any(|s| same_input(r, s) && same_output(r, s)))
        .filter_map(|r| cooked("create:fan_blasting", r))
        .collect()
}

/// `BlockCuttingCategory.condenseRecipes`: one page per ingredient, 15 results at a time.
fn block_cutting(list: &[Recipe]) -> Vec<Spec> {
    let mut out: Vec<Spec> = Vec::new();
    let mut seen: std::collections::HashMap<Vec<String>, (usize, usize)> = Default::default();
    for r in list.iter().filter(|r| automated(r)) {
        let Some(RecipeRule::Stonecutting { input, result }) = &r.rule else { continue };
        let ids = takes(input);
        let (page, n) = seen.entry(ids.clone()).or_insert_with(|| {
            out.push(Spec::new("create:block_cutting", r.id.clone(), vec![ids], Vec::new()));
            (out.len() - 1, 0)
        });
        let outs = &mut out[*page].outs;
        if *n < 15 {
            outs.push((Vec::new(), 1.0));
        }
        outs[*n % 15].0.push(Out::Stack(result.clone()));
        *n += 1;
    }
    out
}

/// The crafting the Mixer, the Press and the Mechanical Crafters do.
fn crafting(list: &[Recipe]) -> Vec<Spec> {
    let mut out = Vec::new();
    for r in list.iter().filter(|r| r.rule.is_none() && automated(r) && !r.results.is_empty()) {
        let mut parts = r.ingredients.iter().map(takes);
        let pattern: Option<Vec<&str>> = r.json.get("pattern").and_then(|p| p.as_array()).map(|p| p.iter().filter_map(|l| l.as_str()).collect());
        let width = pattern.as_ref().map(|p| p.iter().map(|l| l.chars().count()).max().unwrap_or(1));
        let cells: Vec<Vec<String>> = match &pattern {
            Some(rows) => rows
                .iter()
                .flat_map(|l| {
                    let row: Vec<char> = l.chars().collect();
                    (0..width.unwrap_or(1)).map(move |c| row.get(c).copied().unwrap_or(' '))
                })
                .map(|c| if c == ' ' { Vec::new() } else { parts.next().unwrap_or_default() })
                .collect(),
            None => parts.collect(),
        };
        // `MechanicalPressBlockEntity.canCompress`
        let packs = matches!(cells.len(), 4 | 9) && !cells[0].is_empty() && cells.iter().all(|c| *c == cells[0]);
        if packs {
            out.push(Spec::new("create:automatic_packing", r.id.clone(), cells.clone(), results(r)));
        } else if pattern.is_none() && cells.len() > 1 {
            out.push(Spec::new("create:automatic_shapeless", r.id.clone(), cells.clone(), results(r)));
        }
        if pattern.is_some() || cells.len() == 1 {
            out.push(Spec { extra: width.unwrap_or(1).to_string(), ..Spec::new("create:automatic_shaped", r.id.clone(), cells, results(r)) });
        }
    }
    out
}

// ---------------------------------------------------------------- a recipe's page

#[derive(Clone, Copy, PartialEq)]
enum Frame {
    None,
    Slot,
    Chance,
}

/// Where a slot's item goes, and what its tooltip adds.
struct Place {
    x: f32,
    y: f32,
    frame: Frame,
    scale: f32,
    /// "Not Consumed", right under the name.
    keep: bool,
    /// The chance in percent, and whether it stands right under the name.
    chance: Option<(String, bool)>,
}

fn at(x: f32, y: f32) -> Place {
    Place { x, y, frame: Frame::Slot, scale: 1.0, keep: false, chance: None }
}

impl Place {
    /// `getRenderedSlot(output)` and `addStochasticTooltip(output)`
    fn chance(mut self, chance: f32) -> Self {
        if chance != 1.0 {
            self.frame = Frame::Chance;
            let n = if chance < 0.01 { "<1".to_string() } else { ((chance * 100.0) as i32).to_string() };
            self.chance = Some((n, false));
        }
        self
    }
    fn keep(mut self, keep: bool) -> Self {
        self.keep = keep;
        self
    }
    fn bare(mut self) -> Self {
        self.frame = Frame::None;
        self
    }
}

/// How a recipe of one of Create's pages is laid out: a place for each input, then each output.
pub struct View {
    cat: &'static str,
    places: Vec<Place>,
    /// Shown but no part of the recipe (`RecipeIngredientRole.RENDER_ONLY`).
    shown_only: Vec<(Place, Disp)>,
    heat: u8,
    results: usize,
    /// A pattern's columns and rows, and what it takes in all.
    grid: (usize, usize),
    filled: Vec<bool>,
    /// The first fluid in or out.
    fluid: Option<String>,
    chance: f32,
    loops: usize,
    /// A sequence's steps (`p` press, `d`/`D` deploy, `f` fill, `c` cut) and what each shows.
    steps: Vec<(char, Option<Disp>)>,
}

/// `item` with a name of its own, as the original names it.
pub fn named_stack(host: &dyn Host, item: &str, key: &str) -> Option<ItemStack> {
    host.item_from_snbt(&subtypes::stack_snbt(item, &format!(r#"{{"minecraft:custom_name":{{translate:"{key}",italic:false}}}}"#), 1))
}

fn item(b: &mut Builder<'_>, id: &str, count: u32) -> Option<Disp> {
    if id == ANY_AXE {
        let key = b.key("minecraft:iron_axe")?;
        return Some(Disp { stack: named_stack(b.host, "minecraft:iron_axe", "create.recipe.item_application.any_axe"), ..Disp::plain(key, 1) });
    }
    match subtypes::split_uid(id) {
        (i, Some(comps)) => b.sub_disp(i, comps, count),
        _ => b.key(id).map(|key| Disp::plain(key, count)),
    }
}

fn build(b: &mut Builder<'_>, cat: usize, s: &Spec) -> Option<Rec> {
    let any = |b: &mut Builder<'_>, ids: &[String], count: u32| -> Vec<Disp> { ids.iter().take(128).filter_map(|i| item(b, i, count)).collect() };
    let result = |b: &mut Builder<'_>, o: &Out| match o {
        Out::Item(id, n) => item(b, id, *n),
        Out::Stack(s) => Some(b.stack(s)),
    };
    let mut outputs: Vec<Vec<Disp>> = Vec::new();
    for (alts, _) in &s.outs {
        outputs.push(alts.iter().filter_map(|o| result(b, o)).collect());
    }
    if s.cat == "minecraft:crafting" {
        let mut grid = vec![Vec::new(); 9];
        for (i, cell) in s.ins.iter().zip(recipes::shapeless_cells(s.ins.len())) {
            grid[cell] = any(b, i, 1);
        }
        let shape = Shape { inputs: s.ins.len(), outputs: 1, shapeless: true, ..Default::default() };
        return Some(Rec { cat, id: s.id.clone(), inputs: grid, outputs, shape, transfer: false, server_recipe: false, tags: Vec::new(), view: None });
    }
    let basin = matches!(s.cat, "create:mixing" | "create:automatic_shapeless" | "create:automatic_brewing" | "create:packing");
    let mut inputs: Vec<Vec<Disp>> = Vec::new();
    if basin {
        // `ItemHelper.condenseIngredients`
        let mut condensed: Vec<(&Vec<String>, u32)> = Vec::new();
        for i in &s.ins {
            match condensed.iter_mut().find(|c| c.0 == i) {
                Some(c) => c.1 += 1,
                None => condensed.push((i, 1)),
            }
        }
        for (ids, n) in condensed {
            inputs.push(any(b, ids, n));
        }
    } else {
        for ids in &s.ins {
            inputs.push(any(b, ids, 1));
        }
    }
    // An ingredient nothing here can be: the recipe can't be made.
    if inputs.iter().enumerate().any(|(i, d)| d.is_empty() && (basin || !s.ins[i].is_empty())) || outputs.iter().any(Vec::is_empty) {
        return None;
    }
    let mut places: Vec<Place> = Vec::new();
    let mut out_places: Vec<Place> = Vec::new();
    let mut shown_only = Vec::new();
    let mut steps = Vec::new();
    let mut fluids_in: Vec<Vec<Disp>> = Vec::new();
    for (f, n) in &s.fluids {
        fluids_in.push(vec![fluid_disp(b.host, f, *n)?]);
    }
    for (f, n) in &s.fluids_out {
        outputs.push(vec![fluid_disp(b.host, f, *n)?]);
    }
    let chance = |i: usize| s.outs.get(i).map_or(1.0, |o| o.1);
    let size = outputs.len();
    let keep = s.extra == "keep";
    let mut grid = (1, 1);
    let mut loops = 1;
    // Results two abreast, upwards.
    let pairs = |out: &mut Vec<Place>, x: f32, y: f32, x_single: f32| {
        for i in 0..size {
            let dx = if i % 2 == 0 { 0.0 } else { 19.0 };
            out.push(at(if size == 1 { x_single } else { x + dx }, y - (i / 2) as f32 * 19.0).chance(chance(i)));
        }
    };
    match s.cat {
        "create:milling" => {
            places.push(at(15.0, 9.0));
            pairs(&mut out_places, 133.0, 27.0, 139.0);
        }
        "create:crushing" => {
            places.push(at(51.0, 3.0));
            // `LayoutHelper.centeredHorizontal(size, 1, 18, 18, 1)`
            let left = -((size as f32 * 18.0 + (size as f32 - 1.0)) / 2.0).trunc();
            out_places.extend((0..size).map(|i| at(88.0 + left + i as f32 * 19.0 + 1.0, 86.0 - 9.0 + 1.0).chance(chance(i))));
        }
        "create:pressing" => {
            places.push(at(27.0, 51.0));
            out_places.extend((0..size).map(|i| at(131.0 + 19.0 * i as f32, 50.0).chance(chance(i))));
        }
        "create:fan_washing" | "create:fan_haunting" => {
            let shift = 1.0 - size.min(3) as f32;
            places.push(at(5.0 * shift + 21.0, 48.0));
            let low = if size > 9 { 8.0 } else { 0.0 };
            out_places.extend((0..size).map(|i| at(141.0 + (i % 3) as f32 * 19.0 + 9.0 * shift, 48.0 - (i / 3) as f32 * 19.0 + low).chance(chance(i))));
        }
        "create:fan_smoking" | "create:fan_blasting" => {
            places.push(at(21.0, 48.0));
            out_places.push(at(141.0, 48.0));
        }
        "create:automatic_packing" => {
            let rows = if inputs.len() == 4 { 2 } else { 3 };
            let left = if rows == 2 { 27.0 } else { 18.0 };
            places.extend((0..inputs.len()).map(|i| at(left + (i % rows) as f32 * 19.0, 51.0 - (i / rows) as f32 * 19.0)));
            out_places.push(at(142.0, 51.0));
        }
        _ if basin => {
            let n = inputs.len() + fluids_in.len();
            let left = 17.0 + if n < 3 { ((3 - n) * 19 / 2) as f32 } else { 0.0 };
            places.extend((0..n).map(|i| at(left + (i % 3) as f32 * 19.0, 51.0 - (i / 3) as f32 * 19.0)));
            out_places.extend((0..size).map(|i| {
                let dx = if size % 2 != 0 && i == size - 1 { 0.0 } else if i % 2 == 0 { 10.0 } else { -9.0 };
                at(142.0 - dx, 51.0 - (i / 2) as f32 * 19.0).chance(chance(i))
            }));
            if s.heat > 0
                && let Some(d) = item(b, "create:blaze_burner", 1)
            {
                shown_only.push((at(134.0, 81.0).bare(), d));
            }
        }
        "create:sawing" => {
            places.push(at(44.0, 5.0));
            pairs(&mut out_places, 118.0, 48.0, 118.0);
        }
        "create:block_cutting" => {
            places.push(at(5.0, 5.0));
            out_places.extend((0..size).map(|i| at(78.0 + (i % 5) as f32 * 19.0, 48.0 - (i / 5) as f32 * 19.0)));
        }
        "create:sandpaper_polishing" => {
            places.push(at(27.0, 29.0));
            out_places.push(at(132.0, 29.0).chance(chance(0)));
        }
        "create:item_application" | "create:deploying" => {
            let y = if s.cat == "create:deploying" { 51.0 } else { 38.0 };
            places.extend([at(27.0, y), at(51.0, 5.0).keep(keep)]);
            pairs(&mut out_places, 132.0, y, 132.0);
        }
        "create:spout_filling" => {
            places.extend([at(27.0, 51.0), at(27.0, 32.0)]);
            out_places.push(at(132.0, 51.0));
        }
        "create:draining" => {
            places.push(at(27.0, 8.0));
            out_places.extend([at(132.0, 27.0), at(132.0, 8.0)]);
        }
        "create:automatic_shaped" | "create:mechanical_crafting" => {
            let w = s.extra.parse::<usize>().unwrap_or(1).max(1);
            grid = (w, inputs.len().div_ceil(w));
            let (scale, x, y) = grid_box(grid);
            places.extend((0..inputs.len()).map(|i| Place {
                scale,
                ..at((x + 1.0 + (i % w) as f32 * 19.0 * scale).trunc(), (y + 1.0 + (i / w) as f32 * 19.0 * scale).trunc()).bare()
            }));
            out_places.push(at(134.0, 81.0));
        }
        "create:sequenced_assembly" => {
            let (n, order) = s.extra.split_once(',')?;
            loops = n.parse().unwrap_or(1);
            let sure = chance(0) == 1.0;
            let shift = if sure { 0.0 } else { -7.0 };
            places.push(at(27.0 + shift, 91.0));
            let mut out = at(132.0 + shift, 91.0);
            if !sure {
                out.frame = Frame::Chance;
                out.chance = Some((assembly_chance(chance(0)), true));
            }
            out_places.push(out);
            let left = sequence_left(order.len());
            let (mut held, mut poured) = (1, 0);
            let mut fluid_places = Vec::new();
            for (i, c) in order.chars().enumerate() {
                let x = left + i as f32 * 28.0 + 4.0;
                let shows = match c {
                    'd' | 'D' => {
                        places.push(at(x, 15.0).keep(c == 'D'));
                        held += 1;
                        inputs.get(held - 1).and_then(|d| d.first().cloned())
                    }
                    'f' => {
                        fluid_places.push(at(x, 15.0));
                        poured += 1;
                        fluids_in.get(poured - 1).and_then(|d| d.first().cloned())
                    }
                    _ => None,
                };
                steps.push((c, shows));
            }
            places.extend(fluid_places);
        }
        _ => {
            places.push(at(27.0, 17.0));
            out_places.push(at(132.0, 17.0));
        }
    }
    let filled = inputs.iter().map(|i| !i.is_empty()).collect();
    inputs.extend(fluids_in);
    if s.heat == 2 {
        places.push(at(153.0, 81.0).bare());
        inputs.push(vec![item(b, "create:blaze_cake", 1)?]);
    }
    places.truncate(inputs.len());
    places.extend(out_places);
    let shape = Shape { inputs: inputs.len(), outputs: outputs.len(), ..Default::default() };
    let view = View {
        cat: s.cat,
        places,
        shown_only,
        heat: s.heat,
        results: size,
        grid,
        filled,
        fluid: s.fluids.first().or(s.fluids_out.first()).map(|f| f.0.clone()),
        chance: chance(0),
        loops,
        steps,
    };
    Some(Rec { cat, id: s.id.clone(), inputs, outputs, shape, transfer: false, server_recipe: true, tags: Vec::new(), view: Some(view) })
}

/// `MechanicalCraftingCategory`'s `getScale`, `getXPadding` and `getYPadding`.
fn grid_box((w, h): (usize, usize)) -> (f32, f32, f32) {
    let scale = (100.0 / (19.0 * w.max(h) as f32)).min(1.0);
    let pad = |n: usize| 53.0 - (scale * n as f32 * 19.0 * 0.5).trunc();
    (scale, pad(w), pad(h))
}

/// `SequencedAssemblyCategory.chanceComponent`
fn assembly_chance(c: f32) -> String {
    if c < 0.01 {
        "<1".into()
    } else if c > 0.99 {
        ">99".into()
    } else {
        ((c * 100.0).round() as i32).to_string()
    }
}

/// Where a sequence's first step starts: 25 pixels a step, 3 between.
fn sequence_left(steps: usize) -> f32 {
    let width = steps as i32 * 28 - 3;
    (width / -2 + 90) as f32
}

// ---------------------------------------------------------------- drawing

/// `AllGuiTextures` of `gui/jei/widgets.png`: x, y, width, height.
type Widget = [f32; 4];
const SLOT: Widget = [0.0, 0.0, 18.0, 18.0];
const CHANCE_SLOT: Widget = [20.0, 156.0, 18.0, 18.0];
const ARROW: Widget = [19.0, 10.0, 42.0, 10.0];
const LONG_ARROW: Widget = [19.0, 0.0, 71.0, 10.0];
const DOWN_ARROW: Widget = [0.0, 21.0, 18.0, 14.0];
const LIGHT: Widget = [0.0, 42.0, 52.0, 11.0];
const SHADOW: Widget = [0.0, 56.0, 52.0, 11.0];
const QUESTION_MARK: Widget = [0.0, 178.0, 12.0, 16.0];
const HEAT_BAR: Widget = [0.0, 201.0, 169.0, 19.0];
const NO_HEAT_BAR: Widget = [0.0, 221.0, 169.0, 19.0];

fn widget(draw: &mut dyn DrawContext, w: Widget, o: [f32; 2], x: f32, y: f32, scale: f32) {
    draw.sprite("create:gui/jei_widgets", w, [o[0] + x, o[1] + y, w[2] * scale, w[3] * scale], None);
}

/// Draws one page with its corner at `o`. Answers the hovered tooltip and the slots drawn
/// (their place, what they show, whether they are a result).
#[allow(clippy::too_many_arguments)]
pub fn draw_view(
    host: &dyn ClientHost,
    draw: &mut dyn DrawContext,
    models: &mut Models,
    rec: &Rec,
    view: &View,
    size: (f32, f32),
    o: [f32; 2],
    mouse: Option<[f32; 2]>,
    millis: u64,
    hints: &[Text],
) -> (Option<Vec<Text>>, Vec<(Rect, Disp, bool)>) {
    let mut tooltip = page_tooltip(host, view, mouse.map(|m| [m[0] - o[0], m[1] - o[1]]));
    // Animations don't stop when the ingredients do.
    let time = (host.millis() % 86_400_000) as f32 / 50.0;
    let slots: Vec<&Vec<Disp>> = rec.inputs.iter().chain(&rec.outputs).collect();
    let first = slots.first().and_then(|a| (!a.is_empty()).then(|| &a[recipes::cycle_index(a.len(), millis)]));
    let mut stage = Stage::default();
    background(host, draw, models, &mut stage, view, o, time, first);
    stage.draw(draw, o, [o[0] - 4.0, o[1] - 4.0, size.0 + 8.0, size.1 + 8.0]);
    foreground(draw, view, o, time, first);

    let mut hits = Vec::new();
    let mut show = |draw: &mut dyn DrawContext, p: &Place, d: &Disp, hit: Option<bool>| {
        let side = (16.0 * p.scale).trunc();
        let icon = [o[0] + p.x, o[1] + p.y];
        if p.scale == 1.0 { draw_disp(draw, d, icon) } else { draw.item(d.key, icon, 16.0 * p.scale); }
        let r = Rect::new(icon[0] - 1.0, icon[1] - 1.0, side + 2.0, side + 2.0);
        if mouse.is_some_and(|m| r.contains(m)) {
            draw.fill([icon[0], icon[1], side, side], HOVER_FILL);
            let mut last = Vec::new();
            let mut under_name = Vec::new();
            if p.keep {
                under_name.push(styled(tr(host, "create.recipe.deploying.not_consumed", &[]), "gold", false));
            }
            if let Some((n, under)) = &p.chance {
                let line = styled(tr(host, "create.recipe.processing.chance", &[n.clone()]), "gold", false);
                if *under { under_name.push(line) } else { last.push(line) }
            }
            if let Some(f) = fluid_of(d.sub.as_deref()) {
                let amount = grouped(d.count);
                last.insert(0, styled(tr(host, "jei.tooltip.liquid.amount", &[amount]), "gray", false));
                let _ = f;
            }
            last.extend_from_slice(hints);
            let mut lines = item_tooltip_lines(host, d, &last);
            let after = 1.min(lines.len());
            lines.splice(after..after, under_name);
            tooltip = Some(lines);
        }
        if let Some(output) = hit {
            hits.push((r, d.clone(), output));
        }
    };
    for (i, (alts, p)) in slots.iter().zip(&view.places).enumerate() {
        match p.frame {
            Frame::Slot => widget(draw, SLOT, o, p.x - 1.0, p.y - 1.0, 1.0),
            Frame::Chance => widget(draw, CHANCE_SLOT, o, p.x - 1.0, p.y - 1.0, 1.0),
            Frame::None => {}
        }
        if !alts.is_empty() {
            show(draw, p, &alts[recipes::cycle_index(alts.len(), millis)], Some(i >= rec.inputs.len()));
        }
    }
    for (p, d) in &view.shown_only {
        show(draw, p, d, None);
    }
    (tooltip, hits)
}

/// 1000 as the game's number format writes it.
fn grouped(n: u32) -> String {
    if n < 1000 { n.to_string() } else { format!("{},{:03}", n / 1000, n % 1000) }
}

/// `SequencedAssemblyCategory.getTooltipStrings`
fn page_tooltip(host: &dyn ClientHost, v: &View, mouse: Option<[f32; 2]>) -> Option<Vec<Text>> {
    let [x, y] = mouse?;
    if v.cat != "create:sequenced_assembly" {
        return None;
    }
    let within = |x0: f32, y0: f32, w: f32, h: f32| x >= x0 && x < x0 + w && y >= y0 && y < y0 + h;
    let say = |key: &str, args: &[String]| tr(host, key, args);
    if v.chance != 1.0 && within(143.0, 90.0, 18.0, 18.0) {
        let chance = say("create.recipe.processing.chance", &[assembly_chance(1.0 - v.chance)]);
        return Some(vec![Text::literal(say("create.recipe.assembly.junk", &[])), styled(chance, "gold", false)]);
    }
    if v.loops > 1 && within(48.0, 92.0, 65.0, 24.0) {
        return Some(vec![Text::literal(say("create.recipe.assembly.repeat", &[v.loops.to_string()]))]);
    }
    if y <= 5.0 || y >= 84.0 {
        return None;
    }
    let from = x - sequence_left(v.steps.len());
    let i = (from / 28.0).floor();
    if i < 0.0 || from - i * 28.0 >= 25.0 {
        return None;
    }
    let (step, shows) = v.steps.get(i as usize)?;
    let name = || shows.as_ref().map(|d| disp_name(host, d)).unwrap_or_default();
    let what = match step {
        'p' => say("create.recipe.assembly.pressing", &[]),
        'c' => say("create.recipe.assembly.cutting", &[]),
        'f' => say("create.recipe.assembly.spout_filling_fluid", &[name()]),
        _ => say("create.recipe.assembly.deploying_item", &[name()]),
    };
    Some(vec![Text::literal(say("create.recipe.assembly.step", &[(i as usize + 1).to_string()])), styled(what, "dark_green", false)])
}

/// The name of what `d` shows.
pub fn disp_name(host: &dyn ClientHost, d: &Disp) -> String {
    if let Some(f) = fluid_of(d.sub.as_deref()) {
        return fluid_name(host, f, d.stack.as_ref());
    }
    d.stack.clone().or_else(|| ItemStack::new(d.key, 1)).map(|s| host.hover_name(&s)).unwrap_or_default()
}

/// Each category's `draw`: its arrows and shadows, and the machine.
#[allow(clippy::too_many_arguments)]
fn background(host: &dyn ClientHost, draw: &mut dyn DrawContext, models: &mut Models, stage: &mut Stage, v: &View, o: [f32; 2], time: f32, first: Option<&Disp>) {
    let mut m = Machines { host, models, stage, time };
    let page = Pose::IDENTITY;
    let mut w = |what: Widget, x: f32, y: f32| widget(draw, what, o, x, y, 1.0);
    match v.cat {
        "create:milling" => {
            w(ARROW, 85.0, 32.0);
            w(DOWN_ARROW, 43.0, 4.0);
            w(SHADOW, 32.0, 40.0);
            m.millstone(page.translate(48.0, 27.0, 0.0));
        }
        "create:crushing" => {
            w(DOWN_ARROW, 72.0, 7.0);
            m.crushing_wheels(page.translate(62.0, 59.0, 0.0));
        }
        "create:pressing" => {
            w(SHADOW, 61.0, 41.0);
            w(LONG_ARROW, 52.0, 54.0);
            m.press(page.translate(71.0, 22.0, 0.0), 0, false);
        }
        "create:fan_washing" | "create:fan_smoking" | "create:fan_blasting" | "create:fan_haunting" => {
            w(SHADOW, 46.0, 29.0);
            w(if v.cat == "create:fan_washing" { SHADOW } else { LIGHT }, 65.0, 39.0);
            let shift = if matches!(v.cat, "create:fan_washing" | "create:fan_haunting") { 1.0 - v.results.min(3) as f32 } else { 0.0 };
            w(LONG_ARROW, 7.0 * shift + 54.0, 51.0);
            m.fan(page.translate(56.0, 33.0, 0.0), v.cat);
        }
        "create:mixing" | "create:automatic_shapeless" | "create:automatic_brewing" | "create:packing" | "create:automatic_packing" => {
            if v.cat == "create:automatic_packing" {
                w(DOWN_ARROW, 136.0, 32.0);
                w(SHADOW, 81.0, 68.0);
            } else {
                let rows = (1 + v.results as i32) / 2;
                if rows <= 2 {
                    w(DOWN_ARROW, 136.0, (-19 * (rows - 1) + 32) as f32);
                }
                if v.heat == 0 { w(SHADOW, 81.0, 68.0) } else { w(LIGHT, 81.0, 88.0) }
            }
            if !matches!(v.cat, "create:automatic_shapeless" | "create:automatic_packing") {
                w(if v.heat == 0 { NO_HEAT_BAR } else { HEAT_BAR }, 4.0, 80.0);
                let (key, color) = [("none", 0xFFFF_FFFFu32), ("heated", 0xFFE8_8300), ("superheated", 0xFF5C_93E8)][v.heat.min(2) as usize];
                draw.text(&tr(host, &format!("create.recipe.heat_requirement.{key}"), &[]), [o[0] + 9.0, o[1] + 86.0], color, false);
            }
            if v.heat > 0 {
                m.blaze_burner(page.translate(91.0, 55.0, 0.0), v.heat == 2);
            }
            let above = page.translate(91.0, 34.0, 0.0);
            if v.cat.ends_with("packing") { m.press(above, 0, true) } else { m.mixer(above) }
        }
        "create:sawing" => {
            w(DOWN_ARROW, 70.0, 6.0);
            w(SHADOW, 55.0, 55.0);
            m.saw(page.translate(72.0, 42.0, 0.0));
        }
        "create:block_cutting" => {
            w(DOWN_ARROW, 31.0, 6.0);
            w(SHADOW, 16.0, 50.0);
            m.saw(page.translate(33.0, 37.0, 0.0));
        }
        "create:sandpaper_polishing" => {
            w(SHADOW, 61.0, 21.0);
            w(LONG_ARROW, 52.0, 32.0);
        }
        "create:item_application" => {
            w(SHADOW, 62.0, 47.0);
            w(DOWN_ARROW, 74.0, 10.0);
            if let Some(d) = first {
                m.block(page.translate(74.0, 51.0, 0.0), &d.key.id(host));
            }
        }
        "create:deploying" => {
            w(SHADOW, 62.0, 57.0);
            w(DOWN_ARROW, 126.0, if v.results > 2 { 10.0 } else { 29.0 });
            m.deployer(page.translate(75.0, 22.0, 0.0), 0);
        }
        "create:spout_filling" => {
            w(SHADOW, 62.0, 57.0);
            w(DOWN_ARROW, 126.0, 29.0);
            m.spout(page.translate(75.0, 22.0, 0.0), 0, v.fluid.as_deref().unwrap_or("minecraft:water"));
        }
        "create:draining" => {
            w(SHADOW, 62.0, 37.0);
            w(DOWN_ARROW, 73.0, 4.0);
            m.item_drain(page.translate(75.0, 40.0, 0.0), v.fluid.as_deref().unwrap_or("minecraft:water"));
        }
        "create:automatic_shaped" | "create:mechanical_crafting" => {
            let (scale, x, y) = grid_box(v.grid);
            for (i, _) in v.filled.iter().enumerate().filter(|f| *f.1) {
                widget(draw, SLOT, o, x + (i % v.grid.0) as f32 * 19.0 * scale, y + (i / v.grid.0) as f32 * 19.0 * scale, scale);
            }
            widget(draw, DOWN_ARROW, o, 128.0, 59.0, 1.0);
            widget(draw, SHADOW, o, 113.0, 38.0, 1.0);
            m.crafter(page.translate(129.0, 25.0, 0.0));
        }
        "create:sequenced_assembly" => {
            let shift = if v.chance == 1.0 { 0.0 } else { -7.0 };
            w(LONG_ARROW, 52.0 + shift, 94.0);
            if v.chance != 1.0 {
                w(CHANCE_SLOT, 150.0 + shift, 90.0);
                draw_bold_mark(draw, [o[0] + 158.0 + shift, o[1] + 95.0]);
            }
            if v.loops > 1 {
                // `AllIcons.I_SEQ_REPEAT`
                draw.sprite("create:gui/icons", REPEAT_ICON, [o[0] + 65.0 + shift, o[1] + 99.0, 16.0, 16.0], None);
                draw.text(&format!("x{}", v.loops), [o[0] + 81.0 + shift, o[1] + 104.0], 0xFF88_8888, false);
            }
            let left = sequence_left(v.steps.len());
            for (i, (step, shows)) in v.steps.iter().enumerate() {
                let x = left + i as f32 * 28.0;
                let roman = ["I", "II", "III", "IV", "V", "VI", "-"][i.min(6)];
                let half = (draw.text_width(roman) as i32 / -2) as f32;
                draw.text(roman, [o[0] + x + half + 12.0, o[1] + 2.0], 0xFF88_8888, false);
                let at = page.translate(x, 0.0, 0.0);
                match step {
                    'p' => m.press(at.translate(-5.0, 50.0, 0.0).scale(0.6).translate(12.0, 0.0, 0.0), i, false),
                    'c' => m.saw(at.translate(0.0, 51.5, 0.0).scale(0.6).translate(12.0, 30.0, 0.0)),
                    'f' => {
                        let fluid = shows.as_ref().and_then(|d| fluid_of(d.sub.as_deref())).unwrap_or("minecraft:water");
                        m.spout(at.translate(-7.0, 50.0, 0.0).scale(0.75).translate(12.0, 0.0, 0.0), i, fluid);
                    }
                    _ => m.deployer(at.translate(-7.0, 50.0, 0.0).scale(0.75).translate(12.0, 0.0, 0.0), i),
                }
            }
        }
        _ => {
            w(LONG_ARROW, 52.0, 20.0);
            w(QUESTION_MARK, 77.0, 5.0);
        }
    }
}

/// `I_SEQ_REPEAT` in `gui/icons.png`: the second of its row.
const REPEAT_ICON: Widget = [16.0, 128.0, 16.0, 16.0];

/// The bold "?" of the random salvage, centred on `x`.
fn draw_bold_mark(draw: &mut dyn DrawContext, at: [f32; 2]) {
    let w = draw.text_width("?") + 1.0;
    let x = at[0] + (w as i32 / -2) as f32;
    draw.text("?", [x, at[1]], 0xFFEF_EFEF, true);
    draw.text("?", [x + 1.0, at[1]], 0xFFEF_EFEF, false);
}

/// What stands before the machine.
fn foreground(draw: &mut dyn DrawContext, v: &View, o: [f32; 2], time: f32, first: Option<&Disp>) {
    match v.cat {
        "create:automatic_shaped" | "create:mechanical_crafting" => {
            let n = v.filled.iter().filter(|f| **f).count();
            draw.text(&n.to_string(), [o[0] + 142.0, o[1] + 39.0], TEXT_WHITE, true);
        }
        // `SandPaperItemRenderer`: the sand paper twice its size, the item before it, rubbed.
        "create:sandpaper_polishing" => {
            let Some(d) = first else { return };
            let at = [o[0] + 72.0, o[1]];
            let left = 32.0 - time % 32.0;
            let bob = if left / 32.0 < 0.8 { (left / 4.0 * std::f32::consts::PI).cos().abs() * 0.1 * 24.0 } else { 0.0 };
            draw.item_model(d.key, "create:sand_paper", at, 32.0);
            draw.item(d.key, [at[0] + 4.0 - bob, at[1] + 4.0 - 6.4 + bob], 24.0);
        }
        _ => {}
    }
}

/// The `Animated*` classes.
struct Machines<'a> {
    host: &'a dyn ClientHost,
    models: &'a mut Models,
    stage: &'a mut Stage,
    /// `AnimationTickHolder.getRenderTime`
    time: f32,
}

/// `GuiGameElement.scale(..).atLocal(..)` up to its turn: into blocks, with y up.
fn local(p: Pose, scale: f32, x: f32, y: f32, z: f32) -> Pose {
    p.scale(scale).translate(x, y, z).flip()
}

/// `rotateBlock`: about the block's middle.
fn turned(p: Pose, x: f32, y: f32, z: f32) -> Pose {
    p.translate(0.5, 0.5, 0.5).rotate(Axis::Z, z).rotate(Axis::X, x).rotate(Axis::Y, y).translate(-0.5, -0.5, -0.5)
}

impl Machines<'_> {
    fn put(&mut self, model: &str, pose: Pose) {
        self.put_state(model, 0.0, 0.0, pose);
    }
    /// `model` turned as its block state turns it.
    fn put_state(&mut self, model: &str, x: f32, y: f32, pose: Pose) {
        let m = self.models.get(self.host, &format!("create:block/{model}"), x, y);
        self.stage.model(&m, &pose);
    }
    /// `getCurrentAngle`
    fn angle(&self) -> f32 {
        self.time * 4.0 % 360.0
    }
    fn cycle(&self, offset: usize) -> f32 {
        (self.time - offset as f32 * 8.0) % 30.0
    }

    fn millstone(&mut self, p: Pose) {
        let p = local(p.translate(-2.0, 18.0, 0.0), 22.0, 0.0, 0.0, 0.0);
        self.put("millstone/inner", turned(p, 22.5, self.angle() * 2.0, 0.0));
        self.put("millstone/block", turned(p, 22.5, 22.5, 0.0));
    }

    fn crushing_wheels(&mut self, p: Pose) {
        let p = p.rotate(Axis::Y, -22.5);
        let a = self.angle();
        self.put_state("crushing_wheel/block", 90.0, 90.0, turned(local(p, 22.0, 0.0, 0.0, 0.0), 0.0, 90.0, -a));
        self.put_state("crushing_wheel/block", 90.0, 90.0, turned(local(p, 22.0, 2.0, 0.0, 0.0), 0.0, 90.0, a));
    }

    fn tilted(p: Pose) -> Pose {
        p.rotate(Axis::X, -15.5).rotate(Axis::Y, 22.5)
    }

    fn press(&mut self, p: Pose, offset: usize, basin: bool) {
        let p = Self::tilted(p);
        let scale = if basin { 23.0 } else { 24.0 };
        let base = local(p, scale, 0.0, 0.0, 0.0);
        self.put_state("shaft", 90.0, 180.0, turned(base, 0.0, 0.0, self.angle()));
        self.put("mechanical_press/block", base);
        // `getAnimatedHeadOffset`
        let c = self.cycle(offset);
        let head = if c < 10.0 {
            (c / 10.0).powi(3)
        } else if c < 15.0 {
            1.0
        } else if c < 20.0 {
            (20.0 - c) / 5.0
        } else {
            0.0
        };
        self.put("mechanical_press/head", local(p, scale, 0.0, head, 0.0));
        if basin {
            self.put("basin/block", local(p, scale, 0.0, 1.65, 0.0));
        }
    }

    fn mixer(&mut self, p: Pose) {
        let p = Self::tilted(p);
        let base = local(p, 23.0, 0.0, 0.0, 0.0);
        self.put("cogwheel_shaftless", turned(base, 0.0, self.angle() * 2.0, 0.0));
        self.put("mechanical_mixer/block", base);
        let down = ((self.time / 32.0).sin() + 1.0) / 5.0 + 0.5;
        let low = local(p, 23.0, 0.0, down, 0.0);
        self.put("mechanical_mixer/pole", low);
        self.put("mechanical_mixer/head", turned(low, 0.0, self.angle() * 4.0, 0.0));
        self.put("basin/block", local(p, 23.0, 0.0, 1.65, 0.0));
    }

    fn blaze_burner(&mut self, p: Pose, seething: bool) {
        let p = Self::tilted(p);
        let bob = ((self.time / 16.0).sin() + 0.5) / 16.0;
        self.put("blaze_burner/block", local(p, 23.0, 0.0, 1.65, 0.0));
        let (blaze, rods, flame) = if seething {
            ("blaze_burner/blaze/super", "blaze_burner/superheated_rods_large", "create:block/blaze_burner_flame_superheated_scroll")
        } else {
            ("blaze_burner/blaze/active", "blaze_burner/rods_large", "create:block/blaze_burner_flame_scroll")
        };
        self.put(blaze, local(p, 23.0, 1.0, 1.8, 1.0).rotate(Axis::Y, 180.0));
        self.put(rods, local(p, 23.0, 1.0, 1.7 + bob, 1.0).rotate(Axis::Y, 180.0));
        // `HeatLevel.ordinal()`: KINDLED 3, SEETHING 4.
        let speed = 1.0 / 32.0 + 1.0 / 64.0 * if seething { 4.0 } else { 3.0 };
        let scroll = [(speed * self.time / 2.0).fract(), (speed * self.time).fract()];
        let model = self.models.get(self.host, "create:block/blaze_burner/flame", 0.0, 0.0);
        self.stage.flame(&model, &p.scale3(23.0, -23.0, 23.0).translate(0.0, -1.8, 0.0), flame, scroll);
    }

    fn saw(&mut self, p: Pose) {
        let p = p.translate(2.0, 22.0, 0.0).rotate(Axis::X, -15.5).rotate(Axis::Y, 112.5);
        let base = local(p, 25.0, 0.0, 0.0, 0.0);
        self.put_state("shaft", 90.0, 90.0, turned(base, -self.angle(), 0.0, 0.0));
        // The default state: `axis_along_first` and `flipped` both true.
        self.put_state("mechanical_saw/vertical", 0.0, 90.0, base);
        self.put("mechanical_saw/blade_vertical_active", turned(base, 0.0, -90.0, -90.0));
    }

    fn deployer(&mut self, p: Pose, offset: usize) {
        let p = Self::tilted(p);
        let base = local(p, 20.0, 0.0, 0.0, 0.0);
        self.put_state("shaft", 90.0, 180.0, turned(base, 0.0, 0.0, self.angle()));
        self.put_state("deployer/horizontal", 270.0, 90.0, base);
        let c = self.cycle(offset);
        let reach = if c < 10.0 {
            c / 10.0
        } else if c < 20.0 {
            (20.0 - c) / 10.0
        } else {
            0.0
        };
        let hand = turned(local(p.translate(0.0, reach * 17.0, 0.0), 20.0, 0.0, 0.0, 0.0), 90.0, 0.0, 0.0);
        self.put("deployer/pole", hand);
        self.put("deployer/hand_holding", hand);
        self.put("depot/block", local(p, 20.0, 0.0, 2.0, 0.0));
    }

    fn spout(&mut self, p: Pose, offset: usize, fluid: &str) {
        let p = Self::tilted(p);
        let base = local(p, 20.0, 0.0, 0.0, 0.0);
        self.put("spout/block", base);
        let c = self.cycle(offset);
        let squeeze = if c < 20.0 { (c / 20.0 * std::f32::consts::PI).sin() * 20.0 } else { 0.0 };
        let up = -3.0 * squeeze / 32.0;
        self.put("spout/top", base);
        self.put("spout/middle", local(p.translate(0.0, up, 0.0), 20.0, 0.0, 0.0, 0.0));
        self.put("spout/bottom", local(p.translate(0.0, 2.0 * up, 0.0), 20.0, 0.0, 0.0, 0.0));
        self.put("depot/block", local(p, 20.0, 0.0, 2.0, 0.0));
        let (sprite, tint) = fluid_look(fluid);
        self.stage.fluid_box(&p.flip().scale(16.0), sprite, tint, [3.0 / 16.0; 3], [17.0 / 16.0; 3]);
        let half = squeeze / 256.0;
        if half > 0.0 {
            let beam = p.translate(10.0, 30.0, 10.0).flip().scale(16.0).translate(-0.5, 0.0, -0.5);
            self.stage.fluid_box(&beam, sprite, tint, [0.5 - half, 0.0, 0.5 - half], [0.5 + half, 2.0, 0.5 + half]);
        }
    }

    fn item_drain(&mut self, p: Pose, fluid: &str) {
        let base = local(Self::tilted(p), 20.0, 0.0, 0.0, 0.0);
        self.put("item_drain", base);
        let (sprite, tint) = fluid_look(fluid);
        self.stage.fluid_box(&base, sprite, tint, [0.125; 3], [0.875, 0.75, 0.875]);
    }

    fn crafter(&mut self, p: Pose) {
        let p = p.translate(3.0, 16.0, 0.0).rotate(Axis::X, -12.5).rotate(Axis::Y, -22.5);
        let base = local(p, 22.0, 0.0, 0.0, 0.0);
        self.put("cogwheel_shaftless", turned(base, 90.0, 0.0, self.angle()));
        self.put("mechanical_crafter/block", turned(base, 0.0, 180.0, 0.0));
    }

    fn fan(&mut self, p: Pose, cat: &str) {
        let p = p.rotate(Axis::X, -12.5).rotate(Axis::Y, 22.5);
        let base = local(p, 24.0, 0.0, 0.0, 0.0);
        self.put("encased_fan/propeller", turned(base, 180.0, 0.0, self.angle() * 16.0));
        self.put_state("encased_fan/block", 90.0, 0.0, turned(base, 0.0, 180.0, 0.0));
        let before = local(p, 24.0, 0.0, 0.0, 2.0);
        let soul = match cat {
            "create:fan_washing" | "create:fan_blasting" => {
                let (sprite, tint) = fluid_look(if cat == "create:fan_washing" { "minecraft:water" } else { "minecraft:lava" });
                return self.stage.fluid_box(&before, sprite, tint, [0.0; 3], [1.0; 3]);
            }
            "create:fan_haunting" => "soul_",
            _ => "",
        };
        let floor = self.models.get(self.host, &format!("minecraft:block/{soul}fire_floor0"), 0.0, 0.0);
        self.stage.model(&floor, &before);
        for y in [0.0, 90.0, 180.0, 270.0] {
            let side = self.models.get(self.host, &format!("minecraft:block/{soul}fire_side0"), 0.0, y);
            self.stage.model(&side, &before);
        }
    }

    fn block(&mut self, p: Pose, id: &str) {
        let m = self.models.block(self.host, id);
        self.stage.model(&m, &local(Self::tilted(p), 20.0, 0.0, 0.0, 0.0));
    }
}
