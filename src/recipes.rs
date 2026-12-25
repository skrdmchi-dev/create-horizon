use std::collections::HashMap;

use crate::kinetics::Pos as BlockKey3;
use crate::recipes_data::{
    ITEM_APPLICATION_RECIPES, MILLING_RECIPES, MIXING_RECIPES, PRESSING_RECIPES,
};

#[derive(Clone, Debug)]
pub struct HeldItem {
    pub item_id: String,
    pub count: u32,
}

#[derive(Clone, Debug, Default)]
pub struct BasinState {
    pub items: Vec<HeldItem>,
    /// `(fluid_id, amount_mb)`, e.g. `("minecraft:water", 1000)`
    pub fluid: Option<(String, u32)>,
}

impl BasinState {
    pub fn is_empty(&self) -> bool {
        self.items.iter().all(|h| h.count == 0)
            && self.fluid.as_ref().is_none_or(|(_, amt)| *amt == 0)
    }

    pub fn add_item(&mut self, item_id: &str, count: u32) {
        if count == 0 {
            return;
        }
        if let Some(existing) = self.items.iter_mut().find(|h| h.item_id == item_id) {
            existing.count = existing.count.saturating_add(count);
        } else {
            self.items.push(HeldItem {
                item_id: item_id.to_owned(),
                count,
            });
        }
    }

    pub fn add_fluid(&mut self, fluid_id: &str, amount_mb: u32) -> bool {
        match &mut self.fluid {
            Some((id, amt)) if id == fluid_id => {
                if *amt >= 1000 {
                    return false;
                }
                *amt = amt.saturating_add(amount_mb).min(1000);
                true
            }
            Some((_, amt)) if *amt > 0 => false,
            _ => {
                self.fluid = Some((fluid_id.to_owned(), amount_mb.min(1000)));
                true
            }
        }
    }

    pub fn take_fluid(&mut self, amount_mb: u32) -> Option<String> {
        let (id, amt) = self.fluid.as_mut()?;
        if *amt < amount_mb {
            return None;
        }
        let taken_id = id.clone();
        *amt -= amount_mb;
        if *amt == 0 {
            self.fluid = None;
        }
        Some(taken_id)
    }
}

#[derive(Clone, Debug, Default)]
pub struct MillstoneState {
    pub input: Option<HeldItem>,
    pub outputs: Vec<HeldItem>,
    pub timer: i32,
}

impl MillstoneState {
    pub fn add_output(&mut self, item_id: &str, count: u32) {
        if count == 0 {
            return;
        }
        if let Some(existing) = self.outputs.iter_mut().find(|h| h.item_id == item_id) {
            existing.count = existing.count.saturating_add(count);
        } else if self.outputs.len() < 9 {
            self.outputs.push(HeldItem {
                item_id: item_id.to_owned(),
                count,
            });
        }
    }
}

#[derive(Clone, Debug)]
pub struct FluidContainerState {
    pub fluid: Option<(String, u32)>,
    pub capacity: u32,
    pub creative: bool,
}

impl FluidContainerState {
    pub fn new(capacity: u32) -> Self {
        Self {
            fluid: None,
            capacity,
            creative: false,
        }
    }

    pub fn amount(&self) -> u32 {
        self.fluid.as_ref().map_or(0, |(_, a)| *a)
    }

    pub fn add_fluid(&mut self, fluid_id: &str, amount_mb: u32) -> bool {
        if self.creative {
            self.fluid = Some((fluid_id.to_owned(), self.capacity));
            return true;
        }
        match &mut self.fluid {
            Some((id, amt)) if id == fluid_id => {
                if *amt >= self.capacity {
                    return false;
                }
                *amt = amt.saturating_add(amount_mb).min(self.capacity);
                true
            }
            Some((_, amt)) if *amt > 0 => false,
            _ => {
                self.fluid = Some((fluid_id.to_owned(), amount_mb.min(self.capacity)));
                true
            }
        }
    }

    pub fn take_fluid(&mut self, amount_mb: u32) -> Option<String> {
        let (id, amt) = self.fluid.as_mut()?;
        if self.creative {
            return Some(id.clone());
        }
        if *amt < amount_mb {
            return None;
        }
        let taken_id = id.clone();
        *amt -= amount_mb;
        if *amt == 0 {
            self.fluid = None;
        }
        Some(taken_id)
    }
}

#[derive(Clone, Debug)]
pub struct SpoutState {
    pub tank: FluidContainerState,
    /// `-1` = idle, `20..=0` = pouring cycle (fills at tick `5`, drips while `>= 8`)
    pub processing_ticks: i32,
}

impl Default for SpoutState {
    fn default() -> Self {
        Self {
            tank: FluidContainerState::new(1000),
            processing_ticks: -1,
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct DeployerState {
    /// `false` = Mode: Use (pointing hand), `true` = Mode: Attack (punching fist)
    pub attack_mode: bool,
    pub filter_item: Option<String>,
    pub held_item: Option<HeldItem>,
    /// `0` = WAITING, `1` = EXPANDING, `2` = RETRACTING
    pub phase: u8,
    pub timer: i32,
    pub extension: f32,
    pub prev_extension: f32,
}

#[derive(Default)]
pub struct MachineStorage {
    pub depots: HashMap<BlockKey3, HeldItem>,
    pub basins: HashMap<BlockKey3, BasinState>,
    pub millstones: HashMap<BlockKey3, MillstoneState>,
    pub drains: HashMap<BlockKey3, FluidContainerState>,
    pub fluid_tanks: HashMap<BlockKey3, FluidContainerState>,
    pub spouts: HashMap<BlockKey3, SpoutState>,
    pub deployers: HashMap<BlockKey3, DeployerState>,
    pub chutes: crate::chutes::Chutes<mod_api::ItemStack>,
    pub saws: HashMap<BlockKey3, crate::saw::SawState>,
}

/// Spout filling recipes (`SpoutBlockEntity` + `FillingBySpout` — e.g. Lava + Blaze Cake Base -> Blaze Cake!)
pub fn spouting_result(input_item: &str, fluid_id: &str) -> Option<(&'static str, u32)> {
    match (input_item, fluid_id) {
        ("create:blaze_cake_base", "minecraft:lava") => Some(("create:blaze_cake", 250)),
        ("minecraft:bucket", "minecraft:water") => Some(("minecraft:water_bucket", 1000)),
        ("minecraft:bucket", "minecraft:lava") => Some(("minecraft:lava_bucket", 1000)),
        ("minecraft:glass_bottle", "minecraft:water") => Some(("minecraft:potion", 250)),
        ("minecraft:glass_bottle", "create:honey") => Some(("minecraft:honey_bottle", 250)),
        ("minecraft:apple", "create:honey") => Some(("create:honeyed_apple", 250)),
        ("minecraft:sweet_berries", "create:chocolate") => Some(("create:chocolate_glazed_berries", 250)),
        ("minecraft:bread", "minecraft:milk") => Some(("create:sweet_roll", 250)),
        ("minecraft:dirt", "minecraft:water") => Some(("minecraft:mud", 250)),
        ("minecraft:gunpowder", "minecraft:water") => None,
        _ => None,
    }
}

/// Encased Fan bulk washing / blasting / smoking / haunting recipes!
pub fn fan_processing_result(input_item: &str, catalyst: &str) -> Option<(&'static str, u32)> {
    match catalyst {
        "water" => match input_item {
            "create:wheat_flour" => Some(("create:dough", 1)),
            "minecraft:sand" => Some(("minecraft:clay_ball", 1)),
            "minecraft:gravel" => Some(("minecraft:flint", 1)),
            "create:crushed_raw_iron" => Some(("minecraft:iron_nugget", 9)),
            "create:crushed_raw_gold" => Some(("minecraft:gold_nugget", 9)),
            "create:crushed_raw_copper" => Some(("create:copper_nugget", 9)),
            "create:crushed_raw_zinc" => Some(("create:zinc_nugget", 9)),
            "minecraft:red_sand" => Some(("minecraft:gold_nugget", 3)),
            "minecraft:soul_sand" => Some(("minecraft:quartz", 1)),
            _ => None,
        },
        "lava" => match input_item {
            "minecraft:raw_iron" | "create:crushed_raw_iron" => Some(("minecraft:iron_ingot", 1)),
            "minecraft:raw_gold" | "create:crushed_raw_gold" => Some(("minecraft:gold_ingot", 1)),
            "minecraft:raw_copper" | "create:crushed_raw_copper" => Some(("minecraft:copper_ingot", 1)),
            "create:raw_zinc" | "create:crushed_raw_zinc" => Some(("create:zinc_ingot", 1)),
            "minecraft:cobblestone" => Some(("minecraft:stone", 1)),
            "minecraft:sand" => Some(("minecraft:glass", 1)),
            _ => None,
        },
        "fire" => match input_item {
            "create:dough" => Some(("minecraft:bread", 1)),
            "minecraft:beef" => Some(("minecraft:cooked_beef", 1)),
            "minecraft:porkchop" => Some(("minecraft:cooked_porkchop", 1)),
            "minecraft:chicken" => Some(("minecraft:cooked_chicken", 1)),
            "minecraft:potato" => Some(("minecraft:baked_potato", 1)),
            "minecraft:kelp" => Some(("minecraft:dried_kelp", 1)),
            _ => None,
        },
        "soul_fire" => match input_item {
            "minecraft:sand" => Some(("minecraft:soul_sand", 1)),
            "minecraft:cobblestone" => Some(("minecraft:blackstone", 1)),
            "minecraft:torch" => Some(("minecraft:soul_torch", 1)),
            "minecraft:campfire" => Some(("minecraft:soul_campfire", 1)),
            "minecraft:lantern" => Some(("minecraft:soul_lantern", 1)),
            "minecraft:apple" => Some(("minecraft:rotten_flesh", 1)),
            _ => None,
        },
        _ => None,
    }
}

/// Human-readable display name for an item ID (e.g. `"minecraft:copper_ingot"` -> `"Copper Ingot"`).
pub fn display_item_name(item_id: &str) -> String {
    let raw = item_id.split(':').nth(1).unwrap_or(item_id);
    raw.split('_')
        .filter(|part| !part.is_empty())
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_ascii_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Human-readable display name for a fluid ID.
pub fn display_fluid_name(fluid_id: &str) -> &'static str {
    match fluid_id {
        "minecraft:water" => "Water",
        "minecraft:lava" => "Lava",
        "create:chocolate" => "Chocolate",
        "create:honey" => "Honey",
        _ => "Fluid",
    }
}

/// Mechanical Press recipe lookup (auto-generated from create-1.21.1-6.0.10.jar + extras).
pub fn pressing_result(input: &str) -> Option<(&'static str, u32)> {
    for &(inp, out_id, out_count) in PRESSING_RECIPES {
        if inp == input {
            return Some((out_id, out_count));
        }
    }
    match input {
        "minecraft:iron_ingot" => Some(("create:iron_sheet", 1)),
        "minecraft:gold_ingot" => Some(("create:golden_sheet", 1)),
        "minecraft:copper_ingot" => Some(("create:copper_sheet", 1)),
        "create:brass_ingot" => Some(("create:brass_sheet", 1)),
        "minecraft:sugar_cane" => Some(("minecraft:paper", 1)),
        _ => None,
    }
}

/// Millstone recipe lookup (auto-generated from create-1.21.1-6.0.10.jar).
pub fn milling_result(input: &str) -> Option<(&'static str, u32)> {
    for &(inp, out_id, out_count) in MILLING_RECIPES {
        if inp == input {
            return Some((out_id, out_count));
        }
    }
    match input {
        "minecraft:wheat" => Some(("create:wheat_flour", 1)),
        "minecraft:cobblestone" => Some(("minecraft:gravel", 1)),
        "minecraft:gravel" => Some(("minecraft:flint", 1)),
        _ => None,
    }
}

/// Manual Item Application lookup (e.g. Stripped Log + Andesite Alloy -> Andesite Casing).
pub fn item_application_result(block_id: &str, held_item: &str) -> Option<&'static str> {
    for &(blk, item, out_block) in ITEM_APPLICATION_RECIPES {
        if blk == block_id && item == held_item {
            return Some(out_block);
        }
    }
    None
}

pub struct MixingMatch {
    pub inputs: Vec<(&'static str, u32)>,
    pub fluid_input: Option<(&'static str, u32)>,
    pub out_item: Option<(&'static str, u32)>,
    pub out_fluid: Option<(&'static str, u32)>,
}

/// Mechanical Mixer recipe lookup (auto-generated from create-1.21.1-6.0.10.jar + fluid mixes).
pub fn mixing_result(basin: &BasinState, heated: bool) -> Option<MixingMatch> {
    let has = |id: &str, need: u32| -> bool {
        basin
            .items
            .iter()
            .filter(|h| h.item_id == id)
            .map(|h| h.count)
            .sum::<u32>()
            >= need
    };
    let has_fluid = |id: &str, need: u32| -> bool {
        basin
            .fluid
            .as_ref()
            .is_some_and(|(fid, amt)| fid == id && *amt >= need)
    };

    // Heated Brass alloy (Copper Ingot + Zinc Ingot -> 2x Brass Ingot)
    if heated && has("minecraft:copper_ingot", 1) && has("create:zinc_ingot", 1) {
        return Some(MixingMatch {
            inputs: vec![("minecraft:copper_ingot", 1), ("create:zinc_ingot", 1)],
            fluid_input: None,
            out_item: Some(("create:brass_ingot", 2)),
            out_fluid: None,
        });
    }

    // Fluid-based Dough (Wheat Flour + 250mB Water -> Dough)
    if has("create:wheat_flour", 1) && has_fluid("minecraft:water", 250) {
        return Some(MixingMatch {
            inputs: vec![("create:wheat_flour", 1)],
            fluid_input: Some(("minecraft:water", 250)),
            out_item: Some(("create:dough", 1)),
            out_fluid: None,
        });
    }

    // Andesite Alloy mixes (unheated)
    if has("minecraft:andesite", 1) && has("minecraft:iron_nugget", 1) {
        return Some(MixingMatch {
            inputs: vec![("minecraft:andesite", 1), ("minecraft:iron_nugget", 1)],
            fluid_input: None,
            out_item: Some(("create:andesite_alloy", 1)),
            out_fluid: None,
        });
    }
    if has("minecraft:andesite", 1) && has("create:zinc_nugget", 1) {
        return Some(MixingMatch {
            inputs: vec![("minecraft:andesite", 1), ("create:zinc_nugget", 1)],
            fluid_input: None,
            out_item: Some(("create:andesite_alloy", 1)),
            out_fluid: None,
        });
    }

    // All JAR-extracted mixing recipes
    for &(inputs, req_heat, out_id, out_count) in MIXING_RECIPES {
        if req_heat && !heated {
            continue;
        }
        if inputs.iter().all(|&(id, need)| has(id, need)) {
            let is_fluid_out = matches!(out_id, "minecraft:lava" | "create:chocolate" | "create:honey");
            return Some(MixingMatch {
                inputs: inputs.to_vec(),
                fluid_input: None,
                out_item: if is_fluid_out { None } else { Some((out_id, out_count)) },
                out_fluid: if is_fluid_out { Some((out_id, 250)) } else { None },
            });
        }
    }

    None
}
