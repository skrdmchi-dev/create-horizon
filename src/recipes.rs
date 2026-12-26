use std::collections::HashMap;

use crate::kinetics::Pos as BlockKey3;
use crate::basin_hooks::BasinState;
use crate::basin_recipes::PRESSING;
use crate::make_stack;
use mod_api::{Host, ItemStack};

/// What an item is, without its count. `data` is as in `HeldItem`.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemKind {
    pub id: String,
    pub data: Option<Box<ItemStack>>,
}

impl<T: Into<String>> From<T> for ItemKind {
    fn from(id: T) -> Self {
        Self { id: id.into(), data: None }
    }
}

/// A stack inside a machine.
#[derive(Clone, Debug)]
pub struct HeldItem {
    pub item_id: String,
    pub count: u32,
    /// One of the item, if it has a name, enchantments, damage or anything else a new one lacks.
    pub data: Option<Box<ItemStack>>,
}

impl HeldItem {
    pub fn new(id: impl Into<String>, count: u32) -> Self {
        Self { item_id: id.into(), count, data: None }
    }

    pub fn of(host: &dyn Host, stack: &ItemStack) -> Self {
        let mut held = Self::new(stack.item().id(host), stack.count());
        let mut one = stack.clone();
        if one.set_count(1).is_ok() && make_stack(host, &held.item_id, 1).as_ref() != Some(&one) {
            held.data = Some(Box::new(one));
        }
        held
    }

    pub fn stack(&self, host: &dyn Host) -> Option<ItemStack> {
        let Some(data) = &self.data else { return make_stack(host, &self.item_id, self.count) };
        let mut stack = data.as_ref().clone();
        (self.count > 0 && stack.set_count(self.count).is_ok()).then_some(stack)
    }

    pub fn from_kind(kind: ItemKind, count: u32) -> Self {
        Self { item_id: kind.id, count, data: kind.data }
    }

    pub fn kind(self) -> ItemKind {
        ItemKind { id: self.item_id, data: self.data }
    }

    pub fn with_count(&self, count: u32) -> Self {
        Self { count, ..self.clone() }
    }

    /// `ItemStack.isSameItemSameComponents`
    pub fn same(&self, other: &Self) -> bool {
        self.item_id == other.item_id && self.data == other.data
    }
}

#[derive(Clone, Debug, Default)]
pub struct MillstoneState {
    pub input: Option<HeldItem>,
    pub outputs: Vec<HeldItem>,
    pub timer: i32,
}

#[derive(Clone, Debug)]
pub struct FluidContainerState {
    pub fluid: Option<(String, u32)>,
    pub capacity: u32,
    pub creative: bool,
    /// `SmartFluidTankBehaviour.TankSegment`: the fluid and level as drawn.
    pub shown: Option<String>,
    pub level: crate::engine::basin::FluidLevel,
}

impl FluidContainerState {
    pub fn new(capacity: u32) -> Self {
        Self {
            fluid: None,
            capacity,
            creative: false,
            shown: None,
            level: crate::engine::basin::FluidLevel { speed: 0.25, ..Default::default() },
        }
    }

    pub fn fraction(&self) -> f32 {
        self.amount() as f32 / self.capacity.max(1) as f32
    }

    pub fn signal(&self) -> u8 {
        crate::tanks::signal_of(f64::from(self.fraction()))
    }

    pub fn tick_level(&mut self) {
        if let Some((id, _)) = self.fluid.as_ref().filter(|f| f.1 > 0) {
            self.shown = Some(id.clone());
        }
        self.level.target = self.fraction();
        self.level.tick();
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
    /// `customProcess`: it fills the block below, not an item.
    pub on_block: bool,
    /// A Depot below has shown its item to this Spout.
    pub holds_depot: bool,
    /// `sendSplash`, with the fluid.
    pub splash: Option<String>,
}

impl Default for SpoutState {
    fn default() -> Self {
        Self {
            tank: FluidContainerState::new(1000),
            processing_ticks: -1,
            on_block: false,
            holds_depot: false,
            splash: None,
        }
    }
}

#[derive(Default)]
pub struct MachineStorage {
    pub depots: HashMap<BlockKey3, HeldItem>,
    /// `DepotBehaviour.processingOutputBuffer`.
    pub depot_outputs: HashMap<BlockKey3, Vec<HeldItem>>,
    /// The item a fan is processing on a depot, and how far it got.
    pub depot_fans: HashMap<BlockKey3, (String, crate::engine::fan::Processing)>,
    pub depot_slides: HashMap<BlockKey3, crate::depots::Slide>,
    /// Items that just landed on a depot, and the side they came from.
    pub depot_sounds: Vec<(BlockKey3, Option<crate::engine::placement::Direction>)>,
    pub basins: HashMap<BlockKey3, BasinState>,
    pub millstones: HashMap<BlockKey3, MillstoneState>,
    pub drains: HashMap<BlockKey3, crate::spout_hooks::DrainState>,
    pub tanks: crate::tanks::Tanks,
    pub pipes: crate::pipes::Pipes,
    pub hoses: HashMap<BlockKey3, crate::hoses::Hose>,
    pub brackets: HashMap<BlockKey3, crate::brackets::Bracket>,
    pub spouts: HashMap<BlockKey3, SpoutState>,
    /// Spouts that just started, and their pitch.
    pub spout_sounds: Vec<(BlockKey3, f32)>,
    pub deployers: HashMap<BlockKey3, crate::deployer_hooks::DeployerState>,
    /// What Deployers just struck: the fake player's entity id and the Deployer.
    pub struck: HashMap<u32, (u32, crate::deployer_hooks::Striker)>,
    pub deployer_sounds: Vec<(&'static str, [f64; 3], f32, f32)>,
    pub chutes: crate::chutes::Chutes<mod_api::ItemStack>,
    pub saws: HashMap<BlockKey3, crate::saw::SawState>,
    pub crafters: crate::crafter_hooks::Crafters<mod_api::ItemStack>,
    pub arms: HashMap<BlockKey3, crate::arm_hooks::Arm>,
    pub vaults: crate::vault_hooks::Vaults,
    /// The payments in each Stock Ticker.
    pub registers: HashMap<BlockKey3, crate::cloths::Register<ItemStack>>,
    pub windmills: crate::windmills::Windmills,
    pub actuators: crate::actuators::Actuators,
    pub bodies: crate::contraptions::Bodies,
    pub gantries: crate::gantries::Gantries,
    /// Mechanical Harvesters, and the way they look.
    pub harvesters: HashMap<BlockKey3, crate::engine::placement::Direction>,
    /// On a moving structure: how its tools are drawn.
    pub carried_tools: HashMap<BlockKey3, crate::carried_tools::Look>,
    /// Who placed a machine that gives advancements.
    pub owners: HashMap<BlockKey3, u128>,
    pub sequencers: HashMap<BlockKey3, crate::sequenced_gearshift::Sequencer>,
    /// Boxes of Super Glue, `SuperGlueEntity` in Create.
    pub glue: Vec<crate::engine::contraption::glue::Volume>,
    pub steam: crate::steam_hooks::Steam,
    pub packagers: HashMap<BlockKey3, crate::packager_hooks::Packager>,
    pub frogports: crate::frogport_hooks::Frogports,
    /// The controllers between Crushing Wheels.
    pub crushers: HashMap<BlockKey3, crate::crusher::Crusher>,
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
        "create:tea" => "Builder's Tea",
        "minecraft:milk" => "Milk",
        _ => "Fluid",
    }
}

/// `MechanicalPressBlockEntity.getRecipe`
pub fn can_be_pressed(host: &dyn Host, item: &HeldItem) -> bool {
    pressing_result(&item.item_id).is_some() || crate::sequenced::presses(host, item).is_some()
}

pub fn pressed(host: &dyn Host, item: &HeldItem, random: &mut crate::belt_hooks::BeltRandom) -> Option<HeldItem> {
    match crate::sequenced::presses(host, item) {
        Some(next) => next.made(host, random),
        None => pressing_result(&item.item_id).map(|(id, count)| HeldItem::new(id, count)),
    }
}

/// The result of Create's pressing recipe for `input`, and how many.
pub fn pressing_result(input: &str) -> Option<(&'static str, u32)> {
    let i = PRESSING.binary_search_by(|r| r.0.cmp(input)).ok()?;
    Some((PRESSING[i].1, PRESSING[i].2))
}
