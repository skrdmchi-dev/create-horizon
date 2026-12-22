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

#[derive(Default)]
pub struct MachineStorage {
    pub depots: HashMap<BlockKey3, HeldItem>,
    pub basins: HashMap<BlockKey3, BasinState>,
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
