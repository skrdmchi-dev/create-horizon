use std::collections::HashMap;

use crate::engine::burner::{Burner, Heat};
use crate::engine::kinetics::{Axis, Kind};
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::head_offset;
use crate::engine::visual::{angle as create_angle, rotation_offset};
use mod_api::{
    ClientHost, Identifier, ItemStack, LevelRef, LightCoords, LightLayer, ModelInstance, ModelRef, Overlay,
    WorldDepth, WorldDrawContext, WorldQuad, WorldRenderView,
};

use crate::deployer_hooks::DeployerState;
use crate::engine::deployer::{self, Mode};
use crate::belts::{BeltWorld, visual_rotation, visual_scroll};
use crate::engine::transport::{Part, Slope};
use crate::recipes::MachineStorage;
use crate::world_kinetics::KineticWorld;

#[derive(Clone, Debug)]
pub struct BurnerRecord {
    pub burner: Burner,
    pub facing: Dir,
    pub above_basin: bool,
}

/// Live smoothly-moving Mechanical Piston contraption (`MechanicalPistonBlockEntity.java` +
/// `LinearActuatorBlockEntity.java`) interpolated at full frame rate with `partial_tick`!
#[derive(Clone, Debug)]
pub struct MovingPiston {
    pub facing: Dir,
    pub sticky: bool,
    pub extension_length: i32,
    pub offset: f32,
    pub prev_offset: f32,
    /// `(distance_ahead_of_head_1_based, block_state_string)`
    pub pushed_blocks: Vec<(i32, String)>,
}

#[derive(Default, Clone)]
pub struct CreateModels {
    pub cogwheel: Option<ModelRef>,
    pub cogwheel_shaftless: Option<ModelRef>,
    pub large_cogwheel: Option<ModelRef>,
    pub large_cogwheel_shaftless: Option<ModelRef>,
    pub shaft: Option<ModelRef>,
    pub shaft_half: Option<ModelRef>,
    pub water_wheel: Option<ModelRef>,
    pub large_water_wheel: Option<ModelRef>,
    pub large_water_wheel_ext: Option<ModelRef>,
    pub hand_crank_shaft: Option<ModelRef>,
    pub hand_crank_handle: Option<ModelRef>,
    pub flywheel: Option<ModelRef>,
    pub crushing_wheel: Option<ModelRef>,
    pub press_head: Option<ModelRef>,
    pub mixer_pole: Option<ModelRef>,
    pub mixer_head: Option<ModelRef>,
    pub drill_head: Option<ModelRef>,
    pub millstone_inner: Option<ModelRef>,
    pub deployer_pole: Option<ModelRef>,
    /// Pointing, holding and punching.
    pub deployer_hands: [Option<ModelRef>; 3],
    pub speed_controller_bracket: Option<ModelRef>,
    pub fan_propeller: Option<ModelRef>,
    /// Horizontal, then vertical: turning forwards, backwards and standing still.
    pub saw_blades: [[Option<ModelRef>; 3]; 2],
    pub spout_top: Option<ModelRef>,
    pub spout_middle: Option<ModelRef>,
    pub spout_bottom: Option<ModelRef>,
    pub gauge_dial: Option<ModelRef>,
    pub gauge_head_speed: Option<ModelRef>,
    pub gauge_head_stress: Option<ModelRef>,
    pub pump_cog: Option<ModelRef>,
    pub piston_head_normal: Option<ModelRef>,
    pub piston_head_sticky: Option<ModelRef>,
    pub piston_pole: Option<ModelRef>,
    pub blaze_idle: Option<ModelRef>,
    pub blaze_active: Option<ModelRef>,
    pub blaze_super: Option<ModelRef>,
    pub blaze_super_active: Option<ModelRef>,
    pub blaze_rods_small: Option<ModelRef>,
    pub blaze_rods_large: Option<ModelRef>,
    pub blaze_super_rods_small: Option<ModelRef>,
    pub blaze_super_rods_large: Option<ModelRef>,
    pub blaze_flame: Option<ModelRef>,
    pub fluid_water: Option<ModelRef>,
    pub fluid_lava: Option<ModelRef>,
    pub fluid_chocolate: Option<ModelRef>,
    pub fluid_honey: Option<ModelRef>,
    pub item_models: HashMap<String, ModelRef>,
    pub funnel_flap: Option<ModelRef>,
    pub belt_funnel_flap: Option<ModelRef>,
    pub tunnel_flap: Option<ModelRef>,
    /// Connected tops, by whether the tunnel joins on its left (1) and right (2).
    pub tunnel_tops: [Option<ModelRef>; 4],
    /// In `tunnels::Mode::ALL` order.
    pub tunnel_modes: Vec<Option<ModelRef>>,
    pub belt_pulley: Option<ModelRef>,
    /// `belt_frames[part][frame]`, parts in `BELT_PARTS` order.
    pub belt_frames: Vec<Vec<Option<ModelRef>>>,
    /// Block items carried on belts, resolved the first time one is seen. Only registered
    /// models resolve: `STANDALONE_MODEL_IDS` and `BELT_BLOCK_ITEMS`.
    pub block_items: HashMap<String, Option<ModelRef>>,
}

/// Belt scroll steps per texture loop; `scripts/import_create_assets.py` generates one model each.
pub const BELT_SCROLL_FRAMES: usize = 128;
const BELT_PARTS: [&str; 9] = [
    "start",
    "middle",
    "end",
    "start_bottom",
    "middle_bottom",
    "end_bottom",
    "diagonal_start",
    "diagonal_middle",
    "diagonal_end",
];

/// Blocks likely to ride a belt, whose `block/<name>` model is a plain cube.
const BELT_BLOCK_ITEMS: &[&str] = &[
    "gravel", "red_sand", "clay", "netherrack", "obsidian", "crying_obsidian", "granite",
    "diorite", "andesite", "tuff", "calcite", "dripstone_block", "blackstone", "basalt",
    "end_stone", "soul_sand", "soul_soil", "coarse_dirt", "rooted_dirt", "mud", "packed_mud",
    "moss_block", "snow_block", "ice", "packed_ice", "smooth_stone", "mossy_cobblestone",
    "cobbled_deepslate", "coal_ore", "iron_ore", "copper_ore", "gold_ore", "redstone_ore",
    "lapis_ore", "diamond_ore", "emerald_ore", "deepslate_iron_ore", "deepslate_copper_ore",
    "deepslate_gold_ore", "nether_gold_ore", "nether_quartz_ore", "ancient_debris",
    "coal_block", "lapis_block", "raw_iron_block", "raw_copper_block", "raw_gold_block",
    "netherite_block", "amethyst_block", "birch_planks", "jungle_planks", "acacia_planks",
    "dark_oak_planks", "mangrove_planks", "cherry_planks", "crimson_planks", "warped_planks",
    "birch_log", "spruce_log", "jungle_log", "acacia_log", "dark_oak_log", "stripped_oak_log",
    "stripped_spruce_log", "stripped_birch_log", "bookshelf", "hay_block", "pumpkin", "melon",
    "bone_block", "dried_kelp_block", "sandstone", "nether_bricks", "quartz_block", "glowstone",
    "sea_lantern", "white_wool", "white_concrete", "tnt",
];

/// Every belt model to register: the still originals, then the generated scroll steps.
pub fn belt_model_ids() -> Vec<String> {
    let mut ids = vec!["create:block/belt_pulley".to_owned()];
    for part in BELT_PARTS {
        ids.push(format!("create:block/belt/{part}"));
        ids.extend((0..BELT_SCROLL_FRAMES).map(|f| format!("create:block/belt_scroll/{part}/{f}")));
    }
    ids.extend(BELT_BLOCK_ITEMS.iter().map(|b| format!("minecraft:block/{b}")));
    ids
}

const PRELOADED_ITEM_MODELS: &[(&str, &str)] = &[
    ("minecraft:copper_ingot", "create:block/item_3d/copper_ingot"),
    ("minecraft:iron_ingot", "create:block/item_3d/iron_ingot"),
    ("minecraft:gold_ingot", "create:block/item_3d/gold_ingot"),
    ("minecraft:iron_nugget", "create:block/item_3d/iron_nugget"),
    ("minecraft:raw_copper", "create:block/item_3d/raw_copper"),
    ("minecraft:raw_iron", "create:block/item_3d/raw_iron"),
    ("minecraft:raw_gold", "create:block/item_3d/raw_gold"),
    ("minecraft:andesite", "minecraft:block/andesite"),
    ("minecraft:wheat", "create:block/item_3d/wheat"),
    ("minecraft:sugar_cane", "create:block/item_3d/sugar_cane"),
    ("minecraft:paper", "create:block/item_3d/paper"),
    ("create:zinc_ingot", "create:block/item_3d/zinc_ingot"),
    ("create:zinc_nugget", "create:block/item_3d/zinc_nugget"),
    ("create:raw_zinc", "create:block/item_3d/raw_zinc"),
    ("create:brass_ingot", "create:block/item_3d/brass_ingot"),
    ("create:iron_sheet", "create:block/item_3d/iron_sheet"),
    ("create:golden_sheet", "create:block/item_3d/golden_sheet"),
    ("create:copper_sheet", "create:block/item_3d/copper_sheet"),
    ("create:brass_sheet", "create:block/item_3d/brass_sheet"),
    ("create:andesite_alloy", "create:block/item_3d/andesite_alloy"),
    ("create:wheat_flour", "create:block/item_3d/wheat_flour"),
    ("create:dough", "create:block/item_3d/dough"),
    ("create:crushed_raw_copper", "create:block/item_3d/crushed_raw_copper"),
    ("create:crushed_raw_zinc", "create:block/item_3d/crushed_raw_zinc"),
    ("create:crushed_raw_iron", "create:block/item_3d/crushed_raw_iron"),
    ("create:crushed_raw_gold", "create:block/item_3d/crushed_raw_gold"),
    ("minecraft:honeycomb", "create:block/item_3d/honeycomb"),
    ("minecraft:string", "create:block/item_3d/string"),
    ("minecraft:stick", "create:block/item_3d/stick"),
    ("minecraft:shears", "create:block/item_3d/shears"),
    ("minecraft:flint_and_steel", "create:block/item_3d/flint_and_steel"),
    ("minecraft:bone_meal", "create:block/item_3d/bone_meal"),
    ("minecraft:bucket", "create:block/item_3d/bucket"),
    ("minecraft:water_bucket", "create:block/item_3d/water_bucket"),
    ("minecraft:lava_bucket", "create:block/item_3d/lava_bucket"),
    ("minecraft:wheat_seeds", "create:block/item_3d/wheat_seeds"),
    ("minecraft:apple", "create:block/item_3d/apple"),
    ("minecraft:bread", "create:block/item_3d/bread"),
    ("minecraft:cooked_beef", "create:block/item_3d/cooked_beef"),
    ("minecraft:iron_sword", "create:block/item_3d/iron_sword"),
    ("minecraft:iron_pickaxe", "create:block/item_3d/iron_pickaxe"),
    ("minecraft:iron_axe", "create:block/item_3d/iron_axe"),
    ("minecraft:iron_shovel", "create:block/item_3d/iron_shovel"),
    ("minecraft:iron_hoe", "create:block/item_3d/iron_hoe"),
    ("minecraft:diamond_sword", "create:block/item_3d/diamond_sword"),
    ("minecraft:diamond_pickaxe", "create:block/item_3d/diamond_pickaxe"),
    ("minecraft:diamond_axe", "create:block/item_3d/diamond_axe"),
    ("minecraft:diamond_shovel", "create:block/item_3d/diamond_shovel"),
    ("minecraft:netherite_pickaxe", "create:block/item_3d/netherite_pickaxe"),
    ("minecraft:netherite_sword", "create:block/item_3d/netherite_sword"),
    ("minecraft:stone_pickaxe", "create:block/item_3d/stone_pickaxe"),
    ("minecraft:golden_pickaxe", "create:block/item_3d/golden_pickaxe"),
    ("minecraft:wooden_pickaxe", "create:block/item_3d/wooden_pickaxe"),
    ("minecraft:copper_pickaxe", "create:block/item_3d/copper_pickaxe"),
    ("create:sand_paper", "create:block/item_3d/sand_paper"),
    ("create:red_sand_paper", "create:block/item_3d/red_sand_paper"),
    ("create:rose_quartz", "create:block/item_3d/rose_quartz"),
    ("create:polished_rose_quartz", "create:block/item_3d/polished_rose_quartz"),
    ("create:sturdy_sheet", "create:block/item_3d/sturdy_sheet"),
];

pub const STANDALONE_MODEL_IDS: &[&str] = &[
    "create:block/funnel/flap",
    "create:block/belt_funnel/flap",
    "create:block/belt_tunnel/flap",
    "create:block/tunnel/brass_tunnel/top_0",
    "create:block/tunnel/brass_tunnel/top_1",
    "create:block/tunnel/brass_tunnel/top_2",
    "create:block/tunnel/brass_tunnel/top_3",
    "create:block/tunnel_mode/split",
    "create:block/tunnel_mode/forced_split",
    "create:block/tunnel_mode/round_robin",
    "create:block/tunnel_mode/forced_round_robin",
    "create:block/tunnel_mode/prefer_nearest",
    "create:block/tunnel_mode/randomize",
    "create:block/tunnel_mode/synchronize",
    "create:block/cogwheel",
    "create:block/cogwheel_shaftless",
    "create:block/large_cogwheel",
    "create:block/large_cogwheel_shaftless",
    "create:block/shaft",
    "create:block/shaft_half",
    "create:block/water_wheel/wheel_material_spruce",
    "create:block/water_wheel/wheel",
    "create:block/large_water_wheel/block_material_spruce",
    "create:block/large_water_wheel/block_extension_material_spruce",
    "create:block/large_water_wheel/block",
    "create:block/hand_crank/block",
    "create:block/hand_crank/handle",
    "create:block/flywheel/block",
    "create:block/crushing_wheel/block",
    "create:block/mechanical_press/head",
    "create:block/mechanical_mixer/pole",
    "create:block/mechanical_mixer/head",
    "create:block/mechanical_drill/head",
    "create:block/millstone/inner",
    "create:block/deployer/pole",
    "create:block/deployer/hand_pointing",
    "create:block/deployer/hand_holding",
    "create:block/deployer/hand_punching",
    "create:block/rotation_speed_controller/bracket",
    "create:block/encased_fan/propeller",
    "create:block/mechanical_saw/blade_horizontal_active",
    "create:block/mechanical_saw/blade_horizontal_reversed",
    "create:block/mechanical_saw/blade_horizontal_inactive",
    "create:block/mechanical_saw/blade_vertical_active",
    "create:block/mechanical_saw/blade_vertical_reversed",
    "create:block/mechanical_saw/blade_vertical_inactive",
    "create:block/spout/top",
    "create:block/spout/middle",
    "create:block/spout/bottom",
    "create:block/gauge/dial",
    "create:block/gauge/speedometer/head",
    "create:block/gauge/stressometer/head",
    "create:block/mechanical_pump/cog",
    "create:block/mechanical_piston/normal/head",
    "create:block/mechanical_piston/sticky/head",
    "create:block/piston_extension_pole",
    "create:block/blaze_burner/blaze/idle",
    "create:block/blaze_burner/blaze/active",
    "create:block/blaze_burner/blaze/super",
    "create:block/blaze_burner/blaze/super_active",
    "create:block/blaze_burner/rods_small",
    "create:block/blaze_burner/rods_large",
    "create:block/blaze_burner/superheated_rods_small",
    "create:block/blaze_burner/superheated_rods_large",
    "create:block/blaze_burner/flame",
    "create:block/fluid_surface/water",
    "create:block/fluid_surface/lava",
    "create:block/fluid_surface/chocolate",
    "create:block/fluid_surface/honey",
    "create:block/item_3d/copper_ingot",
    "create:block/item_3d/iron_ingot",
    "create:block/item_3d/gold_ingot",
    "create:block/item_3d/iron_nugget",
    "create:block/item_3d/raw_copper",
    "create:block/item_3d/raw_iron",
    "create:block/item_3d/raw_gold",
    "minecraft:block/andesite",
    "create:block/item_3d/wheat",
    "create:block/item_3d/sugar_cane",
    "create:block/item_3d/paper",
    "create:block/item_3d/zinc_ingot",
    "create:block/item_3d/zinc_nugget",
    "create:block/item_3d/raw_zinc",
    "create:block/item_3d/brass_ingot",
    "create:block/item_3d/iron_sheet",
    "create:block/item_3d/golden_sheet",
    "create:block/item_3d/copper_sheet",
    "create:block/item_3d/brass_sheet",
    "create:block/item_3d/andesite_alloy",
    "create:block/item_3d/wheat_flour",
    "create:block/item_3d/dough",
    "create:block/item_3d/crushed_raw_copper",
    "create:block/item_3d/crushed_raw_zinc",
    "create:block/item_3d/crushed_raw_iron",
    "create:block/item_3d/crushed_raw_gold",
    "create:block/item_3d/honeycomb",
    "create:block/item_3d/string",
    "create:block/item_3d/stick",
    "create:block/item_3d/shears",
    "create:block/item_3d/flint_and_steel",
    "create:block/item_3d/bone_meal",
    "create:block/item_3d/bucket",
    "create:block/item_3d/water_bucket",
    "create:block/item_3d/lava_bucket",
    "create:block/item_3d/wheat_seeds",
    "create:block/item_3d/apple",
    "create:block/item_3d/bread",
    "create:block/item_3d/cooked_beef",
    "create:block/item_3d/iron_sword",
    "create:block/item_3d/iron_pickaxe",
    "create:block/item_3d/iron_axe",
    "create:block/item_3d/iron_shovel",
    "create:block/item_3d/iron_hoe",
    "create:block/item_3d/diamond_sword",
    "create:block/item_3d/diamond_pickaxe",
    "create:block/item_3d/diamond_axe",
    "create:block/item_3d/diamond_shovel",
    "create:block/item_3d/netherite_pickaxe",
    "create:block/item_3d/netherite_sword",
    "create:block/item_3d/stone_pickaxe",
    "create:block/item_3d/golden_pickaxe",
    "create:block/item_3d/wooden_pickaxe",
    "create:block/item_3d/copper_pickaxe",
    "create:block/item_3d/sand_paper",
    "create:block/item_3d/red_sand_paper",
    "create:block/item_3d/rose_quartz",
    "create:block/item_3d/polished_rose_quartz",
    "create:block/item_3d/sturdy_sheet",
    // Common vanilla & Create blocks preloaded for smooth sliding Mechanical Piston contraptions!
    "minecraft:block/gold_block",
    "minecraft:block/iron_block",
    "minecraft:block/diamond_block",
    "minecraft:block/emerald_block",
    "minecraft:block/copper_block",
    "minecraft:block/redstone_block",
    "minecraft:block/slime_block",
    "minecraft:block/honey_block",
    "minecraft:block/stone",
    "minecraft:block/cobblestone",
    "minecraft:block/deepslate",
    "minecraft:block/stone_bricks",
    "minecraft:block/bricks",
    "minecraft:block/oak_planks",
    "minecraft:block/spruce_planks",
    "minecraft:block/oak_log",
    "minecraft:block/stripped_oak_log",
    "minecraft:block/spruce_log",
    "minecraft:block/stripped_spruce_log",
    "minecraft:block/birch_log",
    "minecraft:block/stripped_birch_log",
    "minecraft:block/birch_planks",
    "minecraft:block/jungle_log",
    "minecraft:block/stripped_jungle_log",
    "minecraft:block/jungle_planks",
    "minecraft:block/acacia_log",
    "minecraft:block/stripped_acacia_log",
    "minecraft:block/acacia_planks",
    "minecraft:block/dark_oak_log",
    "minecraft:block/stripped_dark_oak_log",
    "minecraft:block/dark_oak_planks",
    "minecraft:block/mangrove_log",
    "minecraft:block/stripped_mangrove_log",
    "minecraft:block/mangrove_planks",
    "minecraft:block/cherry_log",
    "minecraft:block/stripped_cherry_log",
    "minecraft:block/cherry_planks",
    "minecraft:block/pale_oak_log",
    "minecraft:block/stripped_pale_oak_log",
    "minecraft:block/pale_oak_planks",
    "minecraft:block/dirt",
    "minecraft:block/sand",
    "minecraft:block/glass",
    "create:block/andesite_casing",
    "create:block/brass_casing",
    "create:block/copper_casing",
    "create:block/linear_chassis/block",
    "create:block/radial_chassis/block",
];

impl CreateModels {
    /// The model an item is drawn with and whether it is a flat `item_3d` one.
    fn item_model(&mut self, host: &dyn ClientHost, id: &str) -> (bool, Option<ModelRef>) {
        if let Some(model) = self.item_models.get(id) {
            return (true, Some(*model));
        }
        if !self.block_items.contains_key(id) {
            let model = id
                .split_once(':')
                .and_then(|(ns, name)| Identifier::parse(&format!("{ns}:block/{name}")).ok())
                .and_then(|model| host.render_assets().model(&model).ok());
            self.block_items.insert(id.to_owned(), model);
        }
        (false, self.block_items.get(id).copied().flatten())
    }

    pub fn resolve(&mut self, host: &dyn ClientHost) {
        let assets = host.render_assets();
        let get = |id: &str| -> Option<ModelRef> {
            let ident = Identifier::parse(id).ok()?;
            assets.model(&ident).ok()
        };
        self.cogwheel = get("create:block/cogwheel");
        self.cogwheel_shaftless = get("create:block/cogwheel_shaftless");
        self.large_cogwheel = get("create:block/large_cogwheel");
        self.large_cogwheel_shaftless = get("create:block/large_cogwheel_shaftless");
        self.shaft = get("create:block/shaft");
        self.shaft_half = get("create:block/shaft_half");
        self.water_wheel = get("create:block/water_wheel/wheel_material_spruce")
            .or_else(|| get("create:block/water_wheel/wheel"));
        self.large_water_wheel = get("create:block/large_water_wheel/block_material_spruce")
            .or_else(|| get("create:block/large_water_wheel/block"));
        self.large_water_wheel_ext =
            get("create:block/large_water_wheel/block_extension_material_spruce")
                .or(self.large_water_wheel);
        self.hand_crank_shaft = get("create:block/hand_crank/block");
        self.hand_crank_handle = get("create:block/hand_crank/handle");
        self.flywheel = get("create:block/flywheel/block");
        self.crushing_wheel = get("create:block/crushing_wheel/block");
        self.press_head = get("create:block/mechanical_press/head");
        self.mixer_pole = get("create:block/mechanical_mixer/pole");
        self.mixer_head = get("create:block/mechanical_mixer/head");
        self.drill_head = get("create:block/mechanical_drill/head");
        self.millstone_inner = get("create:block/millstone/inner");
        self.deployer_pole = get("create:block/deployer/pole");
        self.deployer_hands = ["pointing", "holding", "punching"]
            .map(|pose| get(&format!("create:block/deployer/hand_{pose}")));
        self.speed_controller_bracket = get("create:block/rotation_speed_controller/bracket");
        self.fan_propeller = get("create:block/encased_fan/propeller");
        self.saw_blades = ["horizontal", "vertical"].map(|way| {
            ["active", "reversed", "inactive"]
                .map(|m| get(&format!("create:block/mechanical_saw/blade_{way}_{m}")))
        });
        self.spout_top = get("create:block/spout/top");
        self.spout_middle = get("create:block/spout/middle");
        self.spout_bottom = get("create:block/spout/bottom");
        self.gauge_dial = get("create:block/gauge/dial");
        self.gauge_head_speed = get("create:block/gauge/speedometer/head");
        self.gauge_head_stress = get("create:block/gauge/stressometer/head");
        self.pump_cog = get("create:block/mechanical_pump/cog");
        self.piston_head_normal = get("create:block/mechanical_piston/normal/head");
        self.piston_head_sticky = get("create:block/mechanical_piston/sticky/head");
        self.piston_pole = get("create:block/piston_extension_pole");
        self.blaze_idle = get("create:block/blaze_burner/blaze/idle");
        self.blaze_active = get("create:block/blaze_burner/blaze/active");
        self.blaze_super = get("create:block/blaze_burner/blaze/super");
        self.blaze_super_active = get("create:block/blaze_burner/blaze/super_active");
        self.blaze_rods_small = get("create:block/blaze_burner/rods_small");
        self.blaze_rods_large = get("create:block/blaze_burner/rods_large");
        self.blaze_super_rods_small = get("create:block/blaze_burner/superheated_rods_small");
        self.blaze_super_rods_large = get("create:block/blaze_burner/superheated_rods_large");
        self.blaze_flame = get("create:block/blaze_burner/flame");
        self.fluid_water = get("create:block/fluid_surface/water");
        self.fluid_lava = get("create:block/fluid_surface/lava");
        self.fluid_chocolate = get("create:block/fluid_surface/chocolate");
        self.fluid_honey = get("create:block/fluid_surface/honey");
        self.item_models.clear();
        for &(item_id, model_id) in PRELOADED_ITEM_MODELS {
            if let Some(m) = get(model_id) {
                self.item_models.insert(item_id.to_owned(), m);
            }
        }
        self.block_items.clear();
        self.funnel_flap = get("create:block/funnel/flap");
        self.belt_funnel_flap = get("create:block/belt_funnel/flap");
        self.tunnel_flap = get("create:block/belt_tunnel/flap");
        self.tunnel_tops =
            std::array::from_fn(|i| get(&format!("create:block/tunnel/brass_tunnel/top_{i}")));
        self.tunnel_modes = crate::tunnels::Mode::ALL
            .iter()
            .map(|m| get(&format!("create:block/tunnel_mode/{}", m.icon())))
            .collect();
        self.belt_pulley = get("create:block/belt_pulley");
        self.belt_frames = BELT_PARTS
            .iter()
            .map(|part| {
                // Without the generated steps the belt still draws, it just doesn't scroll.
                let still = get(&format!("create:block/belt/{part}"));
                (0..BELT_SCROLL_FRAMES)
                    .map(|f| get(&format!("create:block/belt_scroll/{part}/{f}")).or(still))
                    .collect()
            })
            .collect();
    }
}

fn mat3_mul(a: [[f32; 3]; 3], b: [[f32; 3]; 3]) -> [[f32; 3]; 3] {
    let mut out = [[0.0f32; 3]; 3];
    for r in 0..3 {
        for c in 0..3 {
            out[r][c] = a[r][0] * b[0][c] + a[r][1] * b[1][c] + a[r][2] * b[2][c];
        }
    }
    out
}

fn affine_centered(m: [[f32; 3]; 3], offset: [f32; 3]) -> [f32; 12] {
    let tx = 0.5 + offset[0] - 0.5 * (m[0][0] + m[0][1] + m[0][2]);
    let ty = 0.5 + offset[1] - 0.5 * (m[1][0] + m[1][1] + m[1][2]);
    let tz = 0.5 + offset[2] - 0.5 * (m[2][0] + m[2][1] + m[2][2]);
    [
        m[0][0], m[0][1], m[0][2], tx,
        m[1][0], m[1][1], m[1][2], ty,
        m[2][0], m[2][1], m[2][2], tz,
    ]
}

fn rot_world_axis(axis: Axis, angle_rad: f32) -> [[f32; 3]; 3] {
    let c = angle_rad.cos();
    let s = angle_rad.sin();
    match axis {
        Axis::X => [[1.0, 0.0, 0.0], [0.0, c, -s], [0.0, s, c]],
        Axis::Y => [[c, 0.0, s], [0.0, 1.0, 0.0], [-s, 0.0, c]],
        Axis::Z => [[c, -s, 0.0], [s, c, 0.0], [0.0, 0.0, 1.0]],
    }
}

fn orient_y(dir: Dir) -> [[f32; 3]; 3] {
    match dir {
        Dir::Up => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        Dir::Down => rot_world_axis(Axis::X, std::f32::consts::PI),
        Dir::North => rot_world_axis(Axis::X, -std::f32::consts::FRAC_PI_2),
        Dir::South => rot_world_axis(Axis::X, std::f32::consts::FRAC_PI_2),
        Dir::East => rot_world_axis(Axis::Z, -std::f32::consts::FRAC_PI_2),
        Dir::West => rot_world_axis(Axis::Z, std::f32::consts::FRAC_PI_2),
    }
}

fn face_south(dir: Dir) -> [[f32; 3]; 3] {
    match dir {
        Dir::South => [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        Dir::North => rot_world_axis(Axis::Y, std::f32::consts::PI),
        Dir::East => rot_world_axis(Axis::Y, std::f32::consts::FRAC_PI_2),
        Dir::West => rot_world_axis(Axis::Y, -std::f32::consts::FRAC_PI_2),
        Dir::Up => rot_world_axis(Axis::X, -std::f32::consts::FRAC_PI_2),
        Dir::Down => rot_world_axis(Axis::X, std::f32::consts::FRAC_PI_2),
    }
}

fn world_spin_y(dir: Dir, angle_deg: f32, offset: [f32; 3]) -> [f32; 12] {
    affine_centered(
        mat3_mul(rot_world_axis(dir.axis(), angle_deg.to_radians()), orient_y(dir)),
        offset,
    )
}

fn world_spin_z(dir: Dir, angle_deg: f32, offset: [f32; 3]) -> [f32; 12] {
    affine_centered(
        mat3_mul(rot_world_axis(dir.axis(), angle_deg.to_radians()), face_south(dir)),
        offset,
    )
}

fn axis_default_dir(axis: Axis) -> Dir {
    match axis {
        Axis::X => Dir::East,
        Axis::Y => Dir::Up,
        Axis::Z => Dir::South,
    }
}

fn horizontal_yaw_deg(facing: Dir) -> f32 {
    match facing {
        Dir::North => 0.0,
        Dir::East => -90.0,
        Dir::South => 180.0,
        Dir::West => 90.0,
        _ => 0.0,
    }
}

/// Sample real Minecraft block + sky light from the client level so spinning machines match
/// ambient day/night/torch lighting instead of glowing `FULL_BRIGHT` at night!
fn sample_light(host: &dyn ClientHost, level: Option<LevelRef>, pos: [i32; 3]) -> LightCoords {
    let Some(lvl) = level else {
        return LightCoords::FULL_BRIGHT;
    };
    let mut b = lvl.brightness(host, LightLayer::Block, pos).unwrap_or(0);
    let mut s = lvl.brightness(host, LightLayer::Sky, pos).unwrap_or(15);
    // If `pos` is an opaque housing (Gearbox, Creative Motor, Press), sample brightest adjacent air cell
    if b == 0 && s == 0 {
        for d in Dir::ALL {
            let v = d.vector();
            let np = [pos[0] + v[0], pos[1] + v[1], pos[2] + v[2]];
            b = b.max(lvl.brightness(host, LightLayer::Block, np).unwrap_or(0));
            s = s.max(lvl.brightness(host, LightLayer::Sky, np).unwrap_or(0));
        }
    }
    LightCoords::new(b.clamp(0, 15) as u8, s.clamp(0, 15) as u8)
        .unwrap_or(LightCoords::FULL_BRIGHT)
}

fn sample_face_light(
    host: &dyn ClientHost,
    level: Option<LevelRef>,
    pos: [i32; 3],
    dir: Dir,
) -> LightCoords {
    let v = dir.vector();
    let np = [pos[0] + v[0], pos[1] + v[1], pos[2] + v[2]];
    let Some(lvl) = level else {
        return LightCoords::FULL_BRIGHT;
    };
    let nb = lvl.brightness(host, LightLayer::Block, np).unwrap_or(0);
    let ns = lvl.brightness(host, LightLayer::Sky, np).unwrap_or(0);
    if nb > 0 || ns > 0 {
        LightCoords::new(nb.clamp(0, 15) as u8, ns.clamp(0, 15) as u8)
            .unwrap_or(LightCoords::FULL_BRIGHT)
    } else {
        sample_light(host, level, pos)
    }
}

fn make_instance(pos: [i32; 3], transform: [f32; 12], light: LightCoords) -> ModelInstance {
    ModelInstance::new(
        [pos[0] as f64, pos[1] as f64, pos[2] as f64],
        transform,
        0xFFFF_FFFF,
        light,
        Overlay::NONE,
    )
}

pub fn draw_kinetics(
    host: &dyn ClientHost,
    models: &CreateModels,
    world: &KineticWorld,
    storage: &MachineStorage,
    view: &WorldRenderView,
    // Machines are stepped by the server, so they interpolate with its clock.
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let time_ticks = view.game_time as f64 + view.partial_tick as f64;
    let client_level = host.client_session().client_level();

    let mut cogs = Vec::new();
    let mut cogs_shaftless = Vec::new();
    let mut large_cogs = Vec::new();
    let mut large_cogs_shaftless = Vec::new();
    let mut shafts = Vec::new();
    let mut half_shafts = Vec::new();
    let mut water_wheels = Vec::new();
    let mut large_water_wheels = Vec::new();
    let mut large_water_wheels_ext = Vec::new();
    let mut crank_shafts = Vec::new();
    let mut crank_handles = Vec::new();
    let mut flywheels = Vec::new();
    let mut crushing_wheels = Vec::new();
    let mut press_heads = Vec::new();
    let mut mixer_poles = Vec::new();
    let mut mixer_heads = Vec::new();
    let mut drill_heads = Vec::new();
    let mut millstone_inners = Vec::new();
    let mut deployer_poles = Vec::new();
    let mut deployer_hands: [Vec<ModelInstance>; 3] = Default::default();
    let mut sc_brackets = Vec::new();
    let mut fan_propellers = Vec::new();
    let mut saw_blades: [[Vec<ModelInstance>; 3]; 2] = Default::default();
    let mut gauge_dials = Vec::new();
    let mut gauge_heads_speed = Vec::new();
    let mut gauge_heads_stress = Vec::new();
    let mut pump_cogs = Vec::new();

    for (&pos, rec) in &world.nodes {
        let dx = pos[0] as f64 + 0.5 - view.camera[0];
        let dy = pos[1] as f64 + 0.5 - view.camera[1];
        let dz = pos[2] as f64 + 0.5 - view.camera[2];
        if dx * dx + dy * dy + dz * dz > 96.0 * 96.0 {
            continue;
        }

        let light = sample_light(host, client_level, pos);
        let eng_node = rec.to_engine_node();
        let axis = eng_node.axis;
        let axis_dir = axis_default_dir(axis);
        let is_large = matches!(
            eng_node.kind,
            Kind::Cog { large: true } | Kind::EncasedCog { large: true, .. }
        );
        let offset = rotation_offset(pos, axis, is_large);
        let deg = create_angle(time_ticks, rec.rpm, offset);
        let shaft_deg = create_angle(time_ticks, rec.rpm, rotation_offset(pos, axis, false));

        match rec.block_id.as_str() {
            "create:cogwheel" => {
                cogs.push(make_instance(pos, world_spin_y(axis_dir, deg, [0.0; 3]), light));
            }
            "create:large_cogwheel" => {
                large_cogs.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, deg, [0.0; 3]),
                    light,
                ));
            }
            "create:andesite_encased_cogwheel"
            | "create:brass_encased_cogwheel"
            | "create:andesite_encased_large_cogwheel"
            | "create:brass_encased_large_cogwheel" => {
                let xf = world_spin_y(axis_dir, deg, [0.0; 3]);
                if is_large {
                    large_cogs_shaftless.push(make_instance(pos, xf, light));
                } else {
                    cogs_shaftless.push(make_instance(pos, xf, light));
                }
                for d in Dir::ALL {
                    if eng_node.shaft_port(d.vector()) {
                        let fl = sample_face_light(host, client_level, pos, d);
                        half_shafts.push(make_instance(pos, world_spin_z(d, shaft_deg, [0.0; 3]), fl));
                    }
                }
            }
            "create:shaft"
            | "create:andesite_encased_shaft"
            | "create:brass_encased_shaft"
            | "create:encased_chain_drive"
            | "create:adjustable_chain_gearshift" => {
                shafts.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:water_wheel" => {
                // Exact 1:1 from `generators.rs` lines 211-249:
                // Only `water_wheel/wheel_material_spruce` rotated around `axis` (NO static metal cube!)
                water_wheels.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:large_water_wheel" => {
                let inst = make_instance(pos, world_spin_y(axis_dir, shaft_deg, [0.0; 3]), light);
                if rec.extension {
                    large_water_wheels_ext.push(inst);
                } else {
                    large_water_wheels.push(inst);
                }
            }
            "create:hand_crank" => {
                crank_shafts.push(make_instance(
                    pos,
                    world_spin_y(rec.facing, shaft_deg, [0.0; 3]),
                    light,
                ));
                let handle_deg = rec.crank_motion.rendered(partial);
                crank_handles.push(make_instance(
                    pos,
                    world_spin_z(rec.facing.opposite(), handle_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:creative_motor" => {
                let fl = sample_face_light(host, client_level, pos, rec.facing);
                half_shafts.push(make_instance(
                    pos,
                    world_spin_z(rec.facing, shaft_deg, [0.0; 3]),
                    fl,
                ));
            }
            "create:gearbox" | "create:clutch" | "create:gearshift" => {
                for d in Dir::ALL {
                    if !eng_node.shaft_port(d.vector()) {
                        continue;
                    }
                    let ps = rec.port_speed(d);
                    let p_deg = create_angle(time_ticks, ps, rotation_offset(pos, d.axis(), false));
                    let fl = sample_face_light(host, client_level, pos, d);
                    half_shafts.push(make_instance(pos, world_spin_z(d, p_deg, [0.0; 3]), fl));
                }
            }
            "create:flywheel" => {
                let wheel_deg = rec.flywheel_motion.rendered(partial);
                flywheels.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, wheel_deg, [0.0; 3]),
                    light,
                ));
                shafts.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:crushing_wheel" => {
                crushing_wheels.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:mechanical_press" => {
                let p_axis_dir = axis_default_dir(rec.facing.axis());
                let p_deg = create_angle(
                    time_ticks,
                    rec.rpm,
                    rotation_offset(pos, rec.facing.axis(), false),
                );
                shafts.push(make_instance(
                    pos,
                    world_spin_y(p_axis_dir, p_deg, [0.0; 3]),
                    light,
                ));
                // Exact 1:1 Create PressingBehaviour cubic slam & retract (`pressing.rs`)!
                let interp_ticks = if rec.press_cycle.running {
                    rec.prev_press_ticks as f32
                        + (rec.press_cycle.ticks - rec.prev_press_ticks) as f32 * partial
                } else {
                    0.0
                };
                let drop = -head_offset(interp_ticks) * rec.press_mode.head_travel();
                let head_light = if drop < -0.35 {
                    sample_light(host, client_level, [pos[0], pos[1] - 1, pos[2]])
                } else {
                    light
                };
                press_heads.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, horizontal_yaw_deg(rec.facing), [0.0, drop, 0.0]),
                    head_light,
                ));
            }
            "create:mechanical_mixer" => {
                let cog_deg =
                    create_angle(time_ticks, rec.rpm, rotation_offset(pos, Axis::Y, false));
                cogs_shaftless.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, cog_deg, [0.0; 3]),
                    light,
                ));
                // Exact 1:1 `MechanicalMixerBlockEntity.java:80` + `MechanicalMixerRenderer.java:48,55`:
                // `renderedHeadOffset = offset + 7/16` (`-0.4375` at rest, `-1.4375` when mixing!)
                // Eased like `getRenderedHeadOffset`: `(1 - cos(pi * t)) / 2` over 20 ticks.
                let t = rec.prev_mixer_progress
                    + (rec.mixer_progress - rec.prev_mixer_progress) * partial;
                let drop = -((1.0 - (t * std::f32::consts::PI).cos()) / 2.0 + 7.0 / 16.0);
                let below_light = sample_light(host, client_level, [pos[0], pos[1] - 1, pos[2]]);
                mixer_poles.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, 0.0, [0.0, drop, 0.0]),
                    below_light,
                ));
                // Exact `getRenderedHeadRotationSpeed`: `speed / 2` idle, `speed * 2` when mixing!
                let head_spin_mult = if rec.mixing { 2.0 } else { 0.5 };
                let head_deg = create_angle(time_ticks, rec.rpm * head_spin_mult * 2.0, 0.0);
                mixer_heads.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, head_deg, [0.0, drop, 0.0]),
                    below_light,
                ));
            }
            "create:mechanical_drill" => {
                // Exact 1:1 `DrillRenderer.java:26`: `partialFacing(DRILL_HEAD, state)` uses `rec.facing`
                // (head.json has Bit1..Bit4 on +Z AND Axle on -Z, so no separate half_shaft needed!)
                let fl = sample_face_light(host, client_level, pos, rec.facing);
                drill_heads.push(make_instance(
                    pos,
                    world_spin_z(rec.facing, shaft_deg, [0.0; 3]),
                    fl,
                ));
            }
            "create:mechanical_saw" => {
                // `SawRenderer.renderShaft` and `renderBlade`.
                let vertical = rec.facing.axis() == Axis::Y;
                if vertical {
                    shafts.push(make_instance(
                        pos,
                        world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                        light,
                    ));
                } else {
                    let fl = sample_face_light(host, client_level, pos, rec.facing.opposite());
                    half_shafts.push(make_instance(
                        pos,
                        world_spin_z(rec.facing.opposite(), shaft_deg, [0.0; 3]),
                        fl,
                    ));
                }
                let mut turn = face_south(rec.facing);
                if vertical && rec.axis == Axis::X {
                    turn = mat3_mul(rot_world_axis(Axis::Y, std::f32::consts::FRAC_PI_2), turn);
                }
                let motion = if rec.rpm > 0.0 {
                    0
                } else if rec.rpm < 0.0 {
                    1
                } else {
                    2
                };
                saw_blades[usize::from(vertical)][motion].push(make_instance(
                    pos,
                    affine_centered(turn, [0.0; 3]),
                    sample_face_light(host, client_level, pos, rec.facing),
                ));
            }
            "create:encased_fan" => {
                let fl_back = sample_face_light(host, client_level, pos, rec.facing.opposite());
                half_shafts.push(make_instance(
                    pos,
                    world_spin_z(rec.facing.opposite(), shaft_deg, [0.0; 3]),
                    fl_back,
                ));
                // Exact 1:1 `EncasedFanRenderer.java`: propeller spins at 5x speed inside casing!
                let fan_deg = create_angle(
                    time_ticks,
                    crate::engine::fan::propeller_speed(rec.rpm),
                    rotation_offset(pos, rec.facing.axis(), false),
                );
                let fl_front = sample_face_light(host, client_level, pos, rec.facing);
                fan_propellers.push(make_instance(
                    pos,
                    world_spin_z(rec.facing.opposite(), fan_deg, [0.0; 3]),
                    fl_front,
                ));
            }
            "create:millstone" => {
                millstone_inners.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, shaft_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:deployer" => {
                shafts.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
                let Some(dep) = storage.deployers.get(&pos) else { continue };
                let has_item = dep.hand().is_some();
                // `DeployerRenderer.transform`: the pole follows the shaft, the hand doesn't.
                let pose = deployer_hand(dep, rec.facing, rec.rpm, partial)
                    .rotate(Axis::Y, crate::funnels::horizontal_angle(rec.facing))
                    .rotate(Axis::X, match rec.facing {
                        Dir::Up => 270.0,
                        Dir::Down => 90.0,
                        _ => 0.0,
                    });
                let along_first = match rec.facing.axis() {
                    Axis::X => rec.axis == Axis::Y,
                    _ => rec.axis == Axis::X,
                };
                let turn = if along_first ^ (rec.facing.axis() == Axis::Z) { 90.0 } else { 0.0 };
                let pole = pose.rotate(Axis::Z, turn).translate([-0.5; 3]);
                deployer_poles.push(make_instance(pos, pole.transform(), light));
                let hand = pose.translate([-0.5; 3]);
                deployer_hands[deployer::hand_pose(dep.machine.mode, has_item) as usize]
                    .push(make_instance(pos, hand.transform(), light));
            }
            "create:rotation_speed_controller" => {
                // Shaft along `rec.axis`
                shafts.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
                // Exact 1:1 `SpeedControllerRenderer.java`: render brass bracket on `pos.above()`
                // whenever a perpendicular horizontal Large Cogwheel sits directly on top!
                let above = [pos[0], pos[1] + 1, pos[2]];
                if let Some(top_rec) = world.nodes.get(&above) {
                    if top_rec.block_id == "create:large_cogwheel"
                        && top_rec.axis != Axis::Y
                        && top_rec.axis != rec.axis
                    {
                        let yaw = if rec.axis == Axis::Z { 90.0 } else { 0.0 };
                        let above_light = sample_light(host, client_level, above);
                        sc_brackets.push(make_instance(
                            above,
                            world_spin_y(Dir::Up, yaw, [0.0; 3]),
                            above_light,
                        ));
                    }
                }
            }
            "create:mechanical_pump" => {
                let cog_deg =
                    create_angle(time_ticks, rec.rpm, rotation_offset(pos, rec.facing.axis(), false));
                pump_cogs.push(make_instance(
                    pos,
                    world_spin_y(rec.facing, cog_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:mechanical_piston" | "create:sticky_mechanical_piston" => {
                shafts.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
            }
            "create:speedometer" | "create:stressometer" => {
                shafts.push(make_instance(
                    pos,
                    world_spin_y(axis_dir, shaft_deg, [0.0; 3]),
                    light,
                ));
                // Exact 1:1 `GaugeRenderer.java`: color-coded gauge head + pivoting needle on horizontal sides!
                let frac = rec.prev_dial + (rec.dial - rec.prev_dial) * partial;
                let needle_rad = -(std::f32::consts::FRAC_PI_2) * frac;
                let pivot = 5.75 / 16.0_f32;
                let rx = rot_world_axis(Axis::X, needle_rad);
                for d in [Dir::North, Dir::South, Dir::East, Dir::West] {
                    if d.axis() == rec.axis || d == rec.facing.opposite() {
                        continue;
                    }
                    if rec.axis == Axis::Y && d != rec.facing {
                        continue;
                    }
                    let yaw_rad = match d {
                        Dir::East => 0.0_f32,
                        Dir::North => std::f32::consts::FRAC_PI_2,
                        Dir::West => std::f32::consts::PI,
                        Dir::South => -std::f32::consts::FRAC_PI_2,
                        _ => 0.0,
                    };
                    let ry = rot_world_axis(Axis::Y, yaw_rad);
                    let fl = sample_face_light(host, client_level, pos, d);
                    // Head sits at East (+X) in model space, rotated around block center by `ry`
                    let head_xf = affine_centered(ry, [0.0; 3]);
                    if rec.block_id == "create:stressometer" {
                        gauge_heads_stress.push(make_instance(pos, head_xf, fl));
                    } else {
                        gauge_heads_speed.push(make_instance(pos, head_xf, fl));
                    }
                    // Dial pivots around `(0, pivot, pivot)` by `rx`, then rotates around `(0.5, 0.5, 0.5)` by `ry`
                    let m = mat3_mul(ry, rx);
                    // Local translation after `rx` around `(0, pivot, pivot)`: `t_loc = p - rx*p`
                    let t_loc = [
                        0.0 - (rx[0][1] * pivot + rx[0][2] * pivot),
                        pivot - (rx[1][1] * pivot + rx[1][2] * pivot),
                        pivot - (rx[2][1] * pivot + rx[2][2] * pivot),
                    ];
                    // Centered `ry` applied to `(rx*v + t_loc)` -> `ry*rx*v + ry*(t_loc - 0.5) + 0.5`
                    let d0 = [t_loc[0] - 0.5, t_loc[1] - 0.5, t_loc[2] - 0.5];
                    let tx = 0.5 + ry[0][0] * d0[0] + ry[0][1] * d0[1] + ry[0][2] * d0[2];
                    let ty = 0.5 + ry[1][0] * d0[0] + ry[1][1] * d0[1] + ry[1][2] * d0[2];
                    let tz = 0.5 + ry[2][0] * d0[0] + ry[2][1] * d0[1] + ry[2][2] * d0[2];
                    let dial_xf = [
                        m[0][0], m[0][1], m[0][2], tx,
                        m[1][0], m[1][1], m[1][2], ty,
                        m[2][0], m[2][1], m[2][2], tz,
                    ];
                    gauge_dials.push(make_instance(pos, dial_xf, fl));
                }
            }
            _ => {}
        }
    }

    let submit = |draw: &mut dyn WorldDrawContext, model: Option<ModelRef>, list: &[ModelInstance]| {
        if let Some(m) = model {
            if !list.is_empty() {
                let _ = draw.draw_model_instances(m, list);
            }
        }
    };

    submit(draw, models.cogwheel, &cogs);
    submit(draw, models.cogwheel_shaftless, &cogs_shaftless);
    submit(draw, models.large_cogwheel, &large_cogs);
    submit(draw, models.large_cogwheel_shaftless, &large_cogs_shaftless);
    submit(draw, models.shaft, &shafts);
    submit(draw, models.shaft_half, &half_shafts);
    submit(draw, models.water_wheel, &water_wheels);
    submit(draw, models.large_water_wheel, &large_water_wheels);
    submit(draw, models.large_water_wheel_ext, &large_water_wheels_ext);
    submit(draw, models.hand_crank_shaft, &crank_shafts);
    submit(draw, models.hand_crank_handle, &crank_handles);
    submit(draw, models.flywheel, &flywheels);
    submit(draw, models.crushing_wheel, &crushing_wheels);
    submit(draw, models.press_head, &press_heads);
    submit(draw, models.mixer_pole, &mixer_poles);
    submit(draw, models.mixer_head, &mixer_heads);
    submit(draw, models.drill_head, &drill_heads);
    submit(draw, models.millstone_inner, &millstone_inners);
    submit(draw, models.deployer_pole, &deployer_poles);
    for (model, hands) in models.deployer_hands.into_iter().zip(&deployer_hands) {
        submit(draw, model, hands);
    }
    submit(draw, models.speed_controller_bracket, &sc_brackets);
    submit(draw, models.fan_propeller, &fan_propellers);
    for (models, lists) in models.saw_blades.iter().zip(&saw_blades) {
        for (model, list) in models.iter().zip(lists) {
            submit(draw, *model, list);
        }
    }
    submit(draw, models.gauge_head_speed, &gauge_heads_speed);
    submit(draw, models.gauge_head_stress, &gauge_heads_stress);
    submit(draw, models.gauge_dial, &gauge_dials);
    submit(draw, models.pump_cog, &pump_cogs);

    // Draw Create's iconic speed-colored RotationIndicatorParticle arcs whenever a kinetic block
    // starts spinning or changes speed (`00_06_motor_box.png`, `00_33_cog_helper.png`, `01_47_mixer_goggles.png`)!
    draw_speed_arcs(world, view, draw);
}

/// Render glowing speed-colored curved rotation arcs (green slow, aqua medium, magenta fast)
/// orbiting kinetic blocks for ~26 ticks after placement or speed change!
fn draw_speed_arcs(world: &KineticWorld, view: &WorldRenderView, draw: &mut dyn WorldDrawContext) {
    let time = view.game_time as f64 + view.partial_tick as f64;
    let mut quads = Vec::new();

    for (&pos, rec) in &world.nodes {
        if rec.speed_burst_ticks == 0 || rec.rpm.abs() < 0.5 {
            continue;
        }
        if rec.belt.is_some_and(|link| !link.pulley) {
            continue;
        }
        let dx = pos[0] as f64 + 0.5 - view.camera[0];
        let dy = pos[1] as f64 + 0.5 - view.camera[1];
        let dz = pos[2] as f64 + 0.5 - view.camera[2];
        if dx * dx + dy * dy + dz * dz > 48.0 * 48.0 {
            continue;
        }

        let fade = (rec.speed_burst_ticks as f64 / 40.0).clamp(0.0, 1.0);
        let alpha = ((fade * 245.0) as u32).min(255);
        let rgb = if rec.rpm.abs() >= 100.0 {
            0x00FF_55FF // Fast: bright Magenta/Pink (`00_33_cog_helper.png`!)
        } else if rec.rpm.abs() >= 30.0 {
            0x0055_FFFF // Medium: Aqua
        } else {
            0x0055_FF55 // Slow: bright Green (`00_06_motor_box.png`!)
        };
        let color = (alpha << 24) | rgb;

        let eng = rec.to_engine_node();
        // Cleanly outside the gear teeth (`1.12` > large cog radius `0.95`, `0.68` > small cog `0.55`),
        // and for Creative Motor shifted onto its protruding spinning shaft end (`00_06_motor_box.png`!)
        let is_motor = rec.block_id == "create:creative_motor";
        let radius = if is_motor {
            0.28
        } else {
            match eng.kind {
                Kind::Cog { large: true } | Kind::EncasedCog { large: true, .. } => 1.12,
                Kind::Cog { large: false } | Kind::EncasedCog { large: false, .. } | Kind::Mixer => 0.68,
                Kind::WaterWheel { .. } => 1.10,
                _ => 0.40,
            }
        };
        let half_w = (if is_motor { 0.045 } else { 0.068 }) * (0.45 + 0.55 * fade);
        let (u, v): ([f64; 3], [f64; 3]) = match eng.axis {
            Axis::X => ([0.0, 1.0, 0.0], [0.0, 0.0, 1.0]),
            Axis::Y => ([1.0, 0.0, 0.0], [0.0, 0.0, 1.0]),
            Axis::Z => ([1.0, 0.0, 0.0], [0.0, 1.0, 0.0]),
        };
        let shaft_shift = if is_motor { rec.facing.vector() } else { [0, 0, 0] };
        let center = [
            pos[0] as f64 + 0.5 + shaft_shift[0] as f64 * 0.48,
            pos[1] as f64 + 0.5 + shaft_shift[1] as f64 * 0.48,
            pos[2] as f64 + 0.5 + shaft_shift[2] as f64 * 0.48,
        ];
        let dir_sign = if rec.rpm >= 0.0 { 1.0 } else { -1.0 };
        let head_angle = (time * (rec.rpm as f64) * 0.03).rem_euclid(std::f64::consts::TAU);
        let arc_span = 2.05;
        let segs = 14;

        for i in 0..segs {
            let t0 = i as f64 / segs as f64;
            let t1 = (i + 1) as f64 / segs as f64;
            let a0 = head_angle - dir_sign * t0 * arc_span;
            let a1 = head_angle - dir_sign * t1 * arc_span;
            let w0 = half_w * (1.0 - t0 * 0.75);
            let w1 = half_w * (1.0 - t1 * 0.75);
            let p = |a: f64, r: f64| -> [f64; 3] {
                let ca = a.cos() * r;
                let sa = a.sin() * r;
                [
                    center[0] + u[0] * ca + v[0] * sa,
                    center[1] + u[1] * ca + v[1] * sa,
                    center[2] + u[2] * ca + v[2] * sa,
                ]
            };
            push_double_sided_quad(
                &mut quads,
                [
                    p(a0, radius - w0),
                    p(a0, radius + w0),
                    p(a1, radius + w1),
                    p(a1, radius - w1),
                ],
                color,
            );
        }
    }

    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// Render animated Blazes, orbiting blaze rods, and flames inside every active `create:blaze_burner`!
pub fn draw_burners(
    models: &CreateModels,
    burners: &HashMap<[i32; 3], BurnerRecord>,
    view: &WorldRenderView,
    draw: &mut dyn WorldDrawContext,
) {
    // Wrapped each hour so f32 keeps sub-tick steps.
    let time =
        (view.game_time.rem_euclid(72_000) as f64 + f64::from(view.partial_tick)) as f32;
    let mut idle = Vec::new();
    let mut active = Vec::new();
    let mut super_h = Vec::new();
    let mut super_active = Vec::new();
    let mut rods_s = Vec::new();
    let mut rods_l = Vec::new();
    let mut s_rods_s = Vec::new();
    let mut s_rods_l = Vec::new();
    let mut flames = Vec::new();

    for (&pos, rec) in burners {
        if rec.burner.heat == Heat::None {
            continue;
        }
        let dx = view.camera[0] - (pos[0] as f64 + 0.5);
        let dy = view.camera[1] - (pos[1] as f64 + 0.5);
        let dz = view.camera[2] - (pos[2] as f64 + 0.5);
        if dx * dx + dy * dy + dz * dz > 64.0 * 64.0 {
            continue;
        }

        let phase = (pos[0].wrapping_mul(31) ^ pos[2].wrapping_mul(17)) as f32 * 0.37;
        let heat = rec.burner.heat;
        let is_lit = heat >= Heat::Fading;
        let is_super = heat >= Heat::Seething;

        let yaw_deg = if is_lit && rec.above_basin {
            horizontal_yaw_deg(rec.facing)
        } else {
            (-dz.atan2(dx).to_degrees() as f32) - 90.0
        };
        let bob_amp = if is_super {
            0.055
        } else if is_lit {
            0.04
        } else {
            0.02
        };
        let head_y = (if is_lit && rec.above_basin { 0.08 } else { 0.0 })
            + (time * 0.2 + phase).sin() * bob_amp;
        let head_xf = world_spin_y(Dir::Up, yaw_deg, [0.0, head_y, 0.0]);
        let inst = make_instance(pos, head_xf, LightCoords::FULL_BRIGHT);

        match (is_super, is_lit, rec.above_basin) {
            (true, _, true) => super_active.push(inst),
            (true, _, false) => super_h.push(inst),
            (false, true, _) => active.push(inst),
            (false, false, _) => idle.push(inst),
        }

        if is_lit {
            let small_y = (time * 0.25 + phase).sin() * 0.06;
            let large_y = (time * 0.25 + phase + 1.5).cos() * 0.06;
            let spin_s = (time * 8.0) % 360.0;
            let spin_l = (-time * 6.0) % 360.0;
            let xf_s = world_spin_y(Dir::Up, spin_s, [0.0, small_y, 0.0]);
            let xf_l = world_spin_y(Dir::Up, spin_l, [0.0, large_y, 0.0]);
            if is_super {
                s_rods_s.push(make_instance(pos, xf_s, LightCoords::FULL_BRIGHT));
                s_rods_l.push(make_instance(pos, xf_l, LightCoords::FULL_BRIGHT));
            } else {
                rods_s.push(make_instance(pos, xf_s, LightCoords::FULL_BRIGHT));
                rods_l.push(make_instance(pos, xf_l, LightCoords::FULL_BRIGHT));
            }
            flames.push(make_instance(
                pos,
                world_spin_y(Dir::Up, 0.0, [0.0, 0.0, 0.0]),
                LightCoords::FULL_BRIGHT,
            ));
        }
    }

    let submit = |draw: &mut dyn WorldDrawContext, model: Option<ModelRef>, list: &[ModelInstance]| {
        if let Some(m) = model {
            if !list.is_empty() {
                let _ = draw.draw_model_instances(m, list);
            }
        }
    };
    submit(draw, models.blaze_idle, &idle);
    submit(draw, models.blaze_active, &active);
    submit(draw, models.blaze_super, &super_h);
    submit(draw, models.blaze_super_active, &super_active);
    submit(draw, models.blaze_rods_small, &rods_s);
    submit(draw, models.blaze_rods_large, &rods_l);
    submit(draw, models.blaze_super_rods_small, &s_rods_s);
    submit(draw, models.blaze_super_rods_large, &s_rods_l);
    submit(draw, models.blaze_flame, &flames);
}

fn item_color(id: &str) -> u32 {
    match id {
        "minecraft:copper_ingot" | "create:copper_sheet" => 0xFFE0_7E4E,
        "create:zinc_ingot" | "create:zinc_nugget" => 0xFFB8_D4CC,
        "create:brass_ingot" | "create:brass_sheet" => 0xFFED_C450,
        "minecraft:iron_ingot" | "create:iron_sheet" | "minecraft:iron_nugget" => 0xFFD8_DCDC,
        "minecraft:gold_ingot" | "create:golden_sheet" => 0xFFFF_D638,
        "create:andesite_alloy" | "minecraft:andesite" => 0xFF94_9A9D,
        "create:wheat_flour" | "create:dough" => 0xFFF2_E5C2,
        "minecraft:coal" | "minecraft:charcoal" => 0xFF28_282C,
        _ => 0xFFD4_C4A8,
    }
}

fn push_double_sided_quad(out: &mut Vec<WorldQuad>, c: [[f64; 3]; 4], color: u32) {
    out.push(WorldQuad::new(c, color, WorldDepth::Tested));
    out.push(WorldQuad::new([c[0], c[3], c[2], c[1]], color, WorldDepth::Tested));
}

/// Push a tiny 3D box (top + 4 sides, double-sided) representing an ingot/item inside a Basin.
fn push_mini_box(out: &mut Vec<WorldQuad>, c: [f64; 3], half: [f64; 3], color: u32) {
    let [x0, x1] = [c[0] - half[0], c[0] + half[0]];
    let [y0, y1] = [c[1] - half[1], c[1] + half[1]];
    let [z0, z1] = [c[2] - half[2], c[2] + half[2]];
    let shade = |col: u32, mul: f32| -> u32 {
        let a = col & 0xFF00_0000;
        let r = (((col >> 16) & 0xFF) as f32 * mul).clamp(0.0, 255.0) as u32;
        let g = (((col >> 8) & 0xFF) as f32 * mul).clamp(0.0, 255.0) as u32;
        let b = ((col & 0xFF) as f32 * mul).clamp(0.0, 255.0) as u32;
        a | (r << 16) | (g << 8) | b
    };
    let top_col = color;
    let side_x = shade(color, 0.78);
    let side_z = shade(color, 0.86);
    // Top face (+Y)
    push_double_sided_quad(
        out,
        [[x0, y1, z0], [x0, y1, z1], [x1, y1, z1], [x1, y1, z0]],
        top_col,
    );
    // +Z / -Z faces
    push_double_sided_quad(
        out,
        [[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]],
        side_z,
    );
    push_double_sided_quad(
        out,
        [[x1, y0, z0], [x0, y0, z0], [x0, y1, z0], [x1, y1, z0]],
        side_z,
    );
    // +X / -X faces
    push_double_sided_quad(
        out,
        [[x1, y0, z1], [x1, y0, z0], [x1, y1, z0], [x1, y1, z1]],
        side_x,
    );
    push_double_sided_quad(
        out,
        [[x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]],
        side_x,
    );
}

/// Build a scaled affine transform centered at `pos + local_offset` for our pixel-extruded flat `item_3d/*` models!
fn item_flat_transform(local_offset: [f32; 3], yaw_rad: f32, tilt_rad: f32, scale: f32) -> [f32; 12] {
    // `create:block/item_3d/*` already lies horizontally in X-Z (`y: 7.5..8.5`):
    // apply gentle tilt + yaw spin around Y, then scale around `[0.5, 0.5, 0.5]`!
    let rx = rot_world_axis(Axis::X, tilt_rad);
    let ry = rot_world_axis(Axis::Y, yaw_rad);
    let mut m = mat3_mul(ry, rx);
    for r in 0..3 {
        for c in 0..3 {
            m[r][c] *= scale;
        }
    }
    let tx = local_offset[0] - 0.5 * (m[0][0] + m[0][1] + m[0][2]);
    let ty = local_offset[1] - 0.5 * (m[1][0] + m[1][1] + m[1][2]);
    let tz = local_offset[2] - 0.5 * (m[2][0] + m[2][1] + m[2][2]);
    [
        m[0][0], m[0][1], m[0][2], tx,
        m[1][0], m[1][1], m[1][2], ty,
        m[2][0], m[2][1], m[2][2], tz,
    ]
}

/// Render fluid surfaces (Water/Lava) and REAL 3D textured item models (with colored 3D ingot fallback)
/// resting/swirling inside every `create:basin` and on every `create:depot`!
pub fn draw_storage_contents(
    host: &dyn ClientHost,
    models: &CreateModels,
    storage: &MachineStorage,
    kinetics: &KineticWorld,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let mut quads = Vec::new();
    let mut model_batches: HashMap<String, Vec<ModelInstance>> = HashMap::new();
    let mut fluid_water_insts = Vec::new();
    let mut fluid_lava_insts = Vec::new();
    let mut fluid_choc_insts = Vec::new();
    let mut fluid_honey_insts = Vec::new();
    let time = view.game_time as f64 + view.partial_tick as f64;
    let client_level = host.client_session().client_level();

    for (&pos, basin) in &storage.basins {
        let dx = pos[0] as f64 + 0.5 - view.camera[0];
        let dy = pos[1] as f64 + 0.5 - view.camera[1];
        let dz = pos[2] as f64 + 0.5 - view.camera[2];
        if dx * dx + dy * dy + dz * dz > 64.0 * 64.0 {
            continue;
        }
        let light = sample_light(host, client_level, pos);
        let top_light = sample_light(host, client_level, [pos[0], pos[1] + 1, pos[2]]);

        // Swirl items around inside the Basin while the Mechanical Mixer above is mixing!
        let mixer_pos = [pos[0], pos[1] + 2, pos[2]];
        let swirl = kinetics
            .nodes
            .get(&mixer_pos)
            .filter(|m| m.block_id == "create:mechanical_mixer" && m.mixing)
            .map(|m| time * (m.rpm.abs() as f64 / 32.0) * 0.28)
            .unwrap_or(0.0);

        // 1. Exact `BasinRenderer.java` lines 124-150: REAL animated Minecraft/Create fluid volume!
        //    `fluidLevel = 1 - (1 - clamp(units/2000, 0, 1))^2`, `yMax = 0.125 + 0.75 * fluidLevel`
        //    For 1,000mB water: `yMax = 0.6875` (11/16, recessed cleanly inside the dark Basin walls!).
        let fluid_y_max = if let Some((fluid_id, amt)) = &basin.fluid {
            if *amt > 0 {
                let frac = (*amt as f32 / 2000.0).clamp(0.0, 1.0);
                let curved = 1.0 - (1.0 - frac) * (1.0 - frac);
                let y_max = 0.125 + 0.75 * curved;
                let h = (y_max - 0.125).max(0.02);
                let xf = [
                    1.0, 0.0, 0.0, 0.0,
                    0.0, h,   0.0, 0.125,
                    0.0, 0.0, 1.0, 0.0,
                ];
                let make_fluid = |color: u32, fl: LightCoords| {
                    let mut inst = ModelInstance::new(
                        [pos[0] as f64, pos[1] as f64, pos[2] as f64],
                        xf,
                        color,
                        fl,
                        Overlay::NONE,
                    );
                    inst.color = color;
                    inst
                };
                match fluid_id.as_str() {
                    "minecraft:water" => {
                        if models.fluid_water.is_some() {
                            fluid_water_insts.push(make_fluid(0xD43F_76E4, top_light));
                        }
                    }
                    "minecraft:lava" => {
                        if models.fluid_lava.is_some() {
                            fluid_lava_insts.push(make_fluid(0xFFFF_FFFF, LightCoords::FULL_BRIGHT));
                        }
                    }
                    "create:chocolate" => {
                        if models.fluid_chocolate.is_some() {
                            fluid_choc_insts.push(make_fluid(0xFFFF_FFFF, top_light));
                        }
                    }
                    "create:honey" => {
                        if models.fluid_honey.is_some() {
                            fluid_honey_insts.push(make_fluid(0xE8FF_FFFF, top_light));
                        }
                    }
                    _ => {
                        if models.fluid_water.is_some() {
                            fluid_water_insts.push(make_fluid(0xD43F_76E4, top_light));
                        }
                    }
                }
                y_max as f64
            } else {
                0.0
            }
        } else {
            0.0
        };

        // 2. Exact `BasinRenderer.java` lines 37-86: compact `GROUND`-scaled (`0.38`) items tilted at
        //    Create's exact `65°` from vertical (`-25°` off horizontal), bobbing gently right at the
        //    animated water surface (`y = 0.2 + clamp(fluidLevel - 0.3, 0.125, 0.6) + 0.125 + bob`)!
        let level = (fluid_y_max - 0.3).clamp(0.125, 0.6);
        let n_items = basin.items.iter().filter(|h| h.count > 0).count();
        let mut idx = 0usize;
        for h in &basin.items {
            if h.count == 0 {
                continue;
            }
            let angle_part = std::f64::consts::TAU / (n_items.max(1) as f64);
            let angle = idx as f64 * angle_part + swirl;
            let rad = if n_items <= 1 { 0.0 } else { 0.125 };
            let lx = 0.5 + angle.cos() * rad;
            let lz = 0.5 + angle.sin() * rad;
            let bob = if fluid_y_max > 0.0 {
                ((time / 12.0 + angle).sin() + 1.5) / 32.0
            } else {
                0.0
            };
            let base_y = 0.2 + level + 0.125 + bob;
            let copies = (1 + h.count / 8).min(3);
            if models.item_models.contains_key(&h.item_id) {
                let batch = model_batches.entry(h.item_id.clone()).or_default();
                for c in 0..copies {
                    let jitter_x = if c == 0 { 0.0 } else { ((c as f64 * 1.9).cos()) * 0.04 };
                    let jitter_y = c as f64 * 0.035;
                    let jitter_z = if c == 0 { 0.0 } else { ((c as f64 * 2.3).sin()) * 0.04 };
                    let yaw = (angle + 35.0_f64.to_radians()) as f32;
                    let tilt = -25.0_f32.to_radians();
                    let xf = item_flat_transform(
                        [(lx + jitter_x) as f32, (base_y + jitter_y) as f32, (lz + jitter_z) as f32],
                        yaw,
                        tilt,
                        0.40,
                    );
                    batch.push(make_instance(pos, xf, top_light));
                }
            } else {
                let col = item_color(&h.item_id);
                for c in 0..copies {
                    let cy = pos[1] as f64 + base_y + c as f64 * 0.05;
                    push_mini_box(
                        &mut quads,
                        [pos[0] as f64 + lx, cy, pos[2] as f64 + lz],
                        [0.10, 0.03, 0.065],
                        col,
                    );
                }
            }
            idx += 1;
        }
        let _ = light;
    }

    // Helper to push an animated terrain-atlas fluid cuboid into the right batch
    let mut push_fluid_box = |pos: [i32; 3],
                              fluid_id: &str,
                              xf: [f32; 12],
                              fl: LightCoords| {
        let make_fluid = |color: u32, l: LightCoords| {
            let mut inst = ModelInstance::new(
                [pos[0] as f64, pos[1] as f64, pos[2] as f64],
                xf,
                color,
                l,
                Overlay::NONE,
            );
            inst.color = color;
            inst
        };
        match fluid_id {
            "minecraft:water" => {
                if models.fluid_water.is_some() {
                    fluid_water_insts.push(make_fluid(0xD43F_76E4, fl));
                }
            }
            "minecraft:lava" => {
                if models.fluid_lava.is_some() {
                    fluid_lava_insts.push(make_fluid(0xFFFF_FFFF, LightCoords::FULL_BRIGHT));
                }
            }
            "create:chocolate" => {
                if models.fluid_chocolate.is_some() {
                    fluid_choc_insts.push(make_fluid(0xFFFF_FFFF, fl));
                }
            }
            "create:honey" => {
                if models.fluid_honey.is_some() {
                    fluid_honey_insts.push(make_fluid(0xE8FF_FFFF, fl));
                }
            }
            _ => {
                if models.fluid_water.is_some() {
                    fluid_water_insts.push(make_fluid(0xD43F_76E4, fl));
                }
            }
        }
    };

    // Render animated fluid recessed inside Item Drains (BUG-06!)
    for (&pos, drain) in &storage.drains {
        if let Some((fluid_id, amt)) = &drain.fluid {
            if *amt > 0 {
                let frac = (*amt as f32 / drain.capacity.max(1) as f32).clamp(0.05, 1.0);
                let h = 0.56 * frac;
                let xf = [
                    0.96, 0.0, 0.0, 0.02,
                    0.0,  h,   0.0, 0.14,
                    0.0,  0.0, 0.96, 0.02,
                ];
                let fl = sample_light(host, client_level, [pos[0], pos[1] + 1, pos[2]]);
                push_fluid_box(pos, fluid_id, xf, fl);
            }
        }
    }

    // Render animated fluid visible through Fluid Tank glass windows (BUG-08: supports multi-block
    // stacked columns so liquid rises smoothly from bottom to top across merged glass walls!)
    let mut visited_tanks = std::collections::HashSet::new();
    for (&pos, tank) in &storage.fluid_tanks {
        if visited_tanks.contains(&pos) {
            continue;
        }
        // Creative Fluid Tanks render individually; normal Fluid Tanks merge vertically
        if tank.creative {
            visited_tanks.insert(pos);
            if let Some((fluid_id, amt)) = &tank.fluid {
                if *amt > 0 {
                    let xf = [
                        0.92, 0.0, 0.0, 0.04,
                        0.0,  0.86, 0.0, 0.07,
                        0.0,  0.0, 0.92, 0.04,
                    ];
                    let fl = sample_light(host, client_level, pos);
                    push_fluid_box(pos, fluid_id, xf, fl);
                }
            }
            continue;
        }
        // Walk down to the bottom of the vertical tank column
        let mut bot = pos;
        while let Some(below) = storage.fluid_tanks.get(&[bot[0], bot[1] - 1, bot[2]]) {
            if below.creative {
                break;
            }
            bot[1] -= 1;
        }
        let mut height = 0i32;
        let mut total_mb = 0u32;
        let mut col_fluid: Option<String> = None;
        loop {
            let p = [bot[0], bot[1] + height, bot[2]];
            let Some(t) = storage.fluid_tanks.get(&p) else {
                break;
            };
            if t.creative {
                break;
            }
            visited_tanks.insert(p);
            if let Some((fid, amt)) = &t.fluid {
                if *amt > 0 {
                    total_mb = total_mb.saturating_add(*amt);
                    if col_fluid.is_none() {
                        col_fluid = Some(fid.clone());
                    }
                }
            }
            height += 1;
        }
        if let Some(fluid_id) = col_fluid {
            if total_mb > 0 && height > 0 {
                let cap = (height as u32) * 8000;
                let frac = (total_mb as f32 / cap as f32).clamp(0.04, 1.0);
                let total_h = (height as f32 - 0.14) * frac;
                let xf = [
                    0.92, 0.0, 0.0, 0.04,
                    0.0,  total_h, 0.0, 0.07,
                    0.0,  0.0, 0.92, 0.04,
                ];
                let fl = sample_light(host, client_level, bot);
                push_fluid_box(bot, &fluid_id, xf, fl);
            }
        }
    }

    // Render Spout fluid window, animated extending nozzle & liquid pouring stream (BUG-11!)
    let mut spout_tops = Vec::new();
    let mut spout_middles = Vec::new();
    let mut spout_bottoms = Vec::new();
    for (&pos, spout) in &storage.spouts {
        let fl = sample_light(host, client_level, pos);
        if let Some((fluid_id, amt)) = &spout.tank.fluid {
            if *amt > 0 {
                let frac = (*amt as f32 / spout.tank.capacity.max(1) as f32).clamp(0.05, 1.0);
                let h = 0.36 * frac;
                let xf = [
                    0.78, 0.0, 0.0, 0.11,
                    0.0,  h,   0.0, 0.38,
                    0.0,  0.0, 0.78, 0.11,
                ];
                push_fluid_box(pos, fluid_id, xf, fl);
                // Pouring liquid stream while `processing_ticks >= 5`!
                if spout.processing_ticks >= 5 {
                    let sxf = [
                        0.18, 0.0, 0.0, 0.41,
                        0.0,  1.25, 0.0, -1.15,
                        0.0,  0.0, 0.18, 0.41,
                    ];
                    push_fluid_box(pos, fluid_id, sxf, fl);
                }
            }
        }
        // Exact 1:1 `SpoutRenderer.java:74-88`: telescope nozzle rings UPWARD when squeezing (zero gap!)
        let left = spout.processing_ticks as f32 - partial;
        let squeeze = if left < 0.0 {
            0.0
        } else if left < 2.0 {
            left / 2.0
        } else if left < 10.0 {
            1.0
        } else {
            let progress = (1.0 - (left - 5.0) / 10.0).clamp(0.0, 1.0);
            1.0 - (2.0 * progress - 1.0).powi(2)
        };
        spout_tops.push(make_instance(
            pos,
            world_spin_y(Dir::Up, 0.0, [0.0, 0.0, 0.0]),
            fl,
        ));
        spout_middles.push(make_instance(
            pos,
            world_spin_y(Dir::Up, 0.0, [0.0, squeeze * (3.0 / 32.0), 0.0]),
            fl,
        ));
        spout_bottoms.push(make_instance(
            pos,
            world_spin_y(Dir::Up, 0.0, [0.0, squeeze * (6.0 / 32.0), 0.0]),
            fl,
        ));
    }

    // Submit real animated textured fluid surfaces first, then crisp 3D items!
    let submit = |draw: &mut dyn WorldDrawContext, model: Option<ModelRef>, list: &[ModelInstance]| {
        if let Some(m) = model {
            if !list.is_empty() {
                let _ = draw.draw_model_instances(m, list);
            }
        }
    };
    submit(draw, models.fluid_water, &fluid_water_insts);
    submit(draw, models.fluid_lava, &fluid_lava_insts);
    submit(draw, models.fluid_chocolate, &fluid_choc_insts);
    submit(draw, models.fluid_honey, &fluid_honey_insts);
    submit(draw, models.spout_top, &spout_tops);
    submit(draw, models.spout_middle, &spout_middles);
    submit(draw, models.spout_bottom, &spout_bottoms);

    for (item_id, instances) in model_batches {
        if let Some(&m) = models.item_models.get(&item_id) {
            if !instances.is_empty() {
                let _ = draw.draw_model_instances(m, &instances);
            }
        }
    }

    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// Draw Create 6.0.10's clean warm-amber translucent Placement Helper ghost preview
/// (`01_36_cog_helper2.png` — NO wireframe box, purely the sleek translucent amber ghost model!).
pub fn draw_ghost_preview(
    models: &CreateModels,
    target: crate::placement_helpers::PlacementTarget,
    draw: &mut dyn WorldDrawContext,
) {
    let model = match target.block_id {
        "create:cogwheel" => models.cogwheel,
        "create:large_cogwheel" => models.large_cogwheel,
        "create:shaft" => models.shaft,
        _ => None,
    };
    let Some(m) = model else {
        return;
    };
    let dir = axis_default_dir(target.axis);
    let offset = rotation_offset(target.pos, target.axis, target.is_large_cog);
    let xf = world_spin_y(dir, offset, [0.0; 3]);
    let mut inst = ModelInstance::new(
        [target.pos[0] as f64, target.pos[1] as f64, target.pos[2] as f64],
        xf,
        0x82FF_C860,
        LightCoords::FULL_BRIGHT,
        Overlay::NONE,
    );
    inst.color = 0x82FF_C860;
    let _ = draw.draw_model_instances(m, &[inst]);
}

/// Render smoothly-interpolated Mechanical Piston contraptions (`MechanicalPistonBlockEntity` +
/// `ControlledContraptionEntity`): piston head, continuous sliding poles passing through the
/// housing, and every pushed block sliding smoothly at full frame rate (`partial_tick`)!
pub fn draw_moving_pistons(
    host: &dyn ClientHost,
    models: &CreateModels,
    moving: &HashMap<[i32; 3], MovingPiston>,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    if moving.is_empty() {
        return;
    }
    let client_level = host.client_session().client_level();
    let assets = host.render_assets();

    let mut heads_normal = Vec::new();
    let mut heads_sticky = Vec::new();
    let mut poles = Vec::new();

    for (&ppos, mp) in moving {
        let interp = mp.prev_offset + (mp.offset - mp.prev_offset) * partial;
        let fv = mp.facing.vector();
        let fx = fv[0] as f64;
        let fy = fv[1] as f64;
        let fz = fv[2] as f64;
        let base_rot = orient_y(mp.facing);
        let head_xf = affine_centered(base_rot, [0.0; 3]);

        // 1. Smoothly sliding Piston Head at `ppos + fv * interp`
        let h_origin = [
            ppos[0] as f64 + fx * interp as f64,
            ppos[1] as f64 + fy * interp as f64,
            ppos[2] as f64 + fz * interp as f64,
        ];
        let h_cell = [
            h_origin[0].round() as i32,
            h_origin[1].round() as i32,
            h_origin[2].round() as i32,
        ];
        let h_light = sample_light(host, client_level, h_cell);
        let h_inst = ModelInstance::new(h_origin, head_xf, 0xFFFF_FFFF, h_light, Overlay::NONE);
        if mp.sticky {
            heads_sticky.push(h_inst);
        } else {
            heads_normal.push(h_inst);
        }

        // 2. Smoothly sliding Extension Poles at `ppos + fv * (interp - k)` for `k = 1..=extension_length`
        for k in 1..=mp.extension_length {
            let d = interp as f64 - k as f64;
            let o = [
                ppos[0] as f64 + fx * d,
                ppos[1] as f64 + fy * d,
                ppos[2] as f64 + fz * d,
            ];
            let cell = [o[0].round() as i32, o[1].round() as i32, o[2].round() as i32];
            let l = sample_light(host, client_level, cell);
            poles.push(ModelInstance::new(o, head_xf, 0xFFFF_FFFF, l, Overlay::NONE));
        }

        // 3. Smoothly sliding Pushed Blocks at `ppos + fv * (interp + dist)`!
        //    Resolve block model directly by `<ns>:block/<name>` so any vanilla or Create block slides smoothly!
        let id_xf = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        for (dist, state_str) in &mp.pushed_blocks {
            let base_id = state_str.split('[').next().unwrap_or(state_str);
            let model_str = if let Some((ns, name)) = base_id.split_once(':') {
                format!("{ns}:block/{name}")
            } else {
                format!("minecraft:block/{base_id}")
            };
            let resolved = Identifier::parse(&model_str)
                .ok()
                .and_then(|id| assets.model(&id).ok())
                .or_else(|| {
                    // Fallback to `block/<name>/block` for Create multi-part block models
                    base_id.split_once(':').and_then(|(ns, name)| {
                        Identifier::parse(&format!("{ns}:block/{name}/block"))
                            .ok()
                            .and_then(|id| assets.model(&id).ok())
                    })
                });
            let d = interp as f64 + *dist as f64;
            let o = [
                ppos[0] as f64 + fx * d,
                ppos[1] as f64 + fy * d,
                ppos[2] as f64 + fz * d,
            ];
            if let Some(model) = resolved {
                let cell = [o[0].round() as i32, o[1].round() as i32, o[2].round() as i32];
                let l = sample_light(host, client_level, cell);
                let inst = ModelInstance::new(o, id_xf, 0xFFFF_FFFF, l, Overlay::NONE);
                let _ = draw.draw_model_instances(model, &[inst]);
            } else {
                // Universal shaded 3D cube fallback for any exotic/un-preloaded block
                let mut fb_quads = Vec::with_capacity(12);
                push_mini_box(
                    &mut fb_quads,
                    [o[0] + 0.5, o[1] + 0.5, o[2] + 0.5],
                    [0.498, 0.498, 0.498],
                    0xFF9A_9A9A,
                );
                let _ = draw.quads(&fb_quads);
            }
        }
    }

    if let Some(m) = models.piston_head_normal {
        if !heads_normal.is_empty() {
            let _ = draw.draw_model_instances(m, &heads_normal);
        }
    }
    if let Some(m) = models.piston_head_sticky {
        if !heads_sticky.is_empty() {
            let _ = draw.draw_model_instances(m, &heads_sticky);
        }
    }
    if let Some(m) = models.piston_pole {
        if !poles.is_empty() {
            let _ = draw.draw_model_instances(m, &poles);
        }
    }
}

/// `PoseStack`: each call applies in local space, like Create's renderers.
#[derive(Clone, Copy)]
struct Pose {
    m: [[f32; 3]; 3],
    t: [f32; 3],
}

impl Pose {
    const IDENTITY: Self = Self {
        m: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]],
        t: [0.0; 3],
    };

    fn translate(mut self, by: [f32; 3]) -> Self {
        for r in 0..3 {
            self.t[r] += self.m[r][0] * by[0] + self.m[r][1] * by[1] + self.m[r][2] * by[2];
        }
        self
    }

    fn rotate(mut self, axis: Axis, degrees: f32) -> Self {
        self.m = mat3_mul(self.m, rot_world_axis(axis, degrees.to_radians()));
        self
    }

    fn scale(mut self, by: f32) -> Self {
        for row in &mut self.m {
            for v in row {
                *v *= by;
            }
        }
        self
    }

    fn transform(self) -> [f32; 12] {
        let (m, t) = (self.m, self.t);
        [
            m[0][0], m[0][1], m[0][2], t[0],
            m[1][0], m[1][1], m[1][2], t[1],
            m[2][0], m[2][1], m[2][2], t[2],
        ]
    }
}

/// `SawRenderer.renderItems`: the item sliding across an upward saw.
pub fn draw_saw_items(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    world: &KineticWorld,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut quads = Vec::new();
    for (&pos, saw) in &storage.saws {
        let Some(rec) = world.nodes.get(&pos).filter(|r| r.facing == Dir::Up) else {
            continue;
        };
        let far = (0..3)
            .map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2))
            .sum::<f64>()
            > 64.0 * 64.0;
        if saw.is_empty() || far {
            continue;
        }
        let along_z = rec.axis == Axis::Z;
        let cycle = &saw.cycle;
        let mut offset = 0.0;
        if cycle.duration != 0.0 {
            let speed = (rec.rpm.abs() / 32.0).clamp(1.0, 128.0);
            offset = (cycle.remaining / cycle.duration + (0.5 - partial) * speed / cycle.duration)
                .clamp(0.125, 1.0);
            if !cycle.applied {
                offset += 1.0;
            }
            offset /= 2.0;
        }
        if rec.rpm == 0.0 {
            offset = 0.5;
        }
        if (rec.rpm < 0.0) ^ along_z {
            offset = 1.0 - offset;
        }
        let outputs = saw.outputs.len();
        let mut pose = Pose::IDENTITY;
        if along_z {
            pose = pose.rotate(Axis::Y, 90.0);
        }
        pose = pose.translate([if outputs <= 1 { 0.5 } else { 0.25 }, 0.0, offset]);
        if along_z {
            pose = pose.translate([-1.0, 0.0, 0.0]);
        }
        let light = sample_light(host, level, [pos[0], pos[1] + 1, pos[2]]);
        for (i, item) in saw.input.iter().chain(&saw.outputs).enumerate() {
            let (flat, model) = models.item_model(host, &item.item_id);
            let across = if outputs > 1 { 0.5 / (outputs - 1) as f32 * i as f32 } else { 0.0 };
            let one = pose.translate([across, if flat { 13.0 / 16.0 } else { 0.925 }, 0.0]);
            let Some(model) = model else {
                push_mini_box(
                    &mut quads,
                    std::array::from_fn(|k| f64::from(pos[k]) + f64::from(one.t[k])),
                    [0.12, 0.12, 0.12],
                    item_color(&item.item_id),
                );
                continue;
            };
            // `item_3d` models already lie flat; block items are half size in a FIXED display.
            let one = if flat {
                one.scale(0.5)
            } else {
                one.scale(0.25).rotate(Axis::X, 90.0)
            };
            let one = one.translate([-0.5; 3]).transform();
            let _ = draw.draw_model_instances(model, &[make_instance(pos, one, light)]);
        }
    }
    // `FilteringRenderer`: the filter item, and the corners of the slot aimed at.
    for (&pos, saw) in &storage.saws {
        let near = (0..3)
            .map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2))
            .sum::<f64>()
            <= 100.0;
        let Some(id) = saw.filter.as_ref().filter(|_| near) else {
            continue;
        };
        let state = level.and_then(|l| crate::belt_hooks::block_string(host, l, pos));
        let Some(slot) = state.as_deref().and_then(crate::saw::filter_slot) else {
            continue;
        };
        let (flat, model) = models.item_model(host, id);
        match model {
            Some(model) => {
                let light = sample_light(host, level, [pos[0], pos[1] + 1, pos[2]]);
                let pose = filter_pose(slot_pose(slot), flat).transform();
                let _ = draw.draw_model_instances(model, &[make_instance(pos, pose, light)]);
            }
            None => push_filter_box(&mut quads, pos, slot_pose(slot), id),
        }
    }
    if let Some(mod_api::CrosshairTarget::Block { pos, hit, state, .. }) = host.crosshair_target() {
        let pos = [pos.x, pos.y, pos.z];
        let state = host.block_state_string(state).unwrap_or_default();
        if !host.is_key_down("key.keyboard.left.shift")
            && crate::saw::hits_filter_slot(&state, pos, hit.point)
            && let Some(slot) = crate::saw::filter_slot(&state)
        {
            let filled = storage.saws.get(&pos).is_some_and(|s| s.filter.is_some());
            push_slot_corners(&mut quads, pos, slot_pose(slot), filled);
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// The middle of a Deployer, moved along with its hand.
fn deployer_hand(dep: &DeployerState, facing: Dir, rpm: f32, partial: f32) -> Pose {
    let out = dep.machine.hand_extension(rpm, partial, dep.hand().is_some());
    Pose::IDENTITY.translate(facing.vector().map(|v| 0.5 + v as f32 * out))
}

/// Items whose model extends `item/handheld`, held like tools.
fn handheld(id: &str) -> bool {
    ["_sword", "_pickaxe", "_axe", "_shovel", "_hoe"].iter().any(|end| id.ends_with(end))
        || matches!(id, "minecraft:stick" | "minecraft:bone" | "minecraft:blaze_rod" )
}

/// `DeployerRenderer.renderItem`, and `FilteringRenderer` for the filter slot.
#[allow(clippy::too_many_arguments)]
pub fn draw_deployer_items(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    world: &KineticWorld,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut quads = Vec::new();
    for (&pos, dep) in &storage.deployers {
        let away: f64 =
            (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        let Some(rec) = world.nodes.get(&pos).filter(|_| away < 64.0 * 64.0) else { continue };
        let light = sample_light(host, level, pos);
        if let Some(id) = dep.hand().and_then(|h| names.get(&h.item())) {
            let punching = dep.machine.mode == Mode::Punch;
            let on_show = rec.facing == Dir::Up && rec.rpm == 0.0 && !punching;
            let mut pose = deployer_hand(dep, rec.facing, rec.rpm, partial)
                .rotate(Axis::Y, crate::funnels::horizontal_angle(rec.facing) + 180.0);
            if !on_show {
                pose = pose
                    .rotate(Axis::X, match rec.facing {
                        Dir::Up => 90.0,
                        Dir::Down => 270.0,
                        _ => 0.0,
                    })
                    .translate([0.0, 0.0, -11.0 / 16.0]);
            }
            let (flat, model) = models.item_model(host, id);
            // `item_3d` models lie flat; this stands them up as the item's own model is.
            let stand = |pose: Pose| if flat { pose.rotate(Axis::X, 90.0) } else { pose };
            pose = if on_show {
                let time = view.game_time as f32 + view.partial_tick;
                let pose = pose.translate([0.0, if flat { 11.0 } else { 9.0 } / 16.0, 0.0]);
                // `ItemDisplayContext.GROUND`
                let pose = if flat {
                    pose.rotate(Axis::Y, time).translate([0.0, 2.0 / 16.0, 0.0]).scale(0.5)
                } else {
                    pose.scale(1.25).rotate(Axis::Y, time).translate([0.0, 3.0 / 16.0, 0.0]).scale(0.25)
                };
                stand(pose)
            } else if punching {
                // `ItemDisplayContext.THIRD_PERSON_RIGHT_HAND`
                let pose = pose.translate([0.0, 1.0 / 8.0, -1.0 / 16.0]).scale(0.75);
                stand(if !flat {
                    pose.translate([0.0, 2.5 / 16.0, 0.0])
                        .rotate(Axis::X, 75.0)
                        .rotate(Axis::Y, 45.0)
                        .scale(0.375)
                } else if handheld(id) {
                    pose.translate([0.0, 4.0 / 16.0, 0.5 / 16.0])
                        .rotate(Axis::Y, -90.0)
                        .rotate(Axis::Z, 55.0)
                        .scale(0.85)
                } else {
                    pose.translate([0.0, 3.0 / 16.0, 1.0 / 16.0]).scale(0.55)
                })
            } else if flat {
                // `ItemDisplayContext.FIXED`
                stand(pose.scale(0.5).rotate(Axis::Y, 180.0))
            } else {
                pose.scale(0.75 - 1.0 / 64.0).scale(0.5)
            };
            match model {
                Some(model) => {
                    let at = pose.translate([-0.5; 3]).transform();
                    let _ = draw.draw_model_instances(model, &[make_instance(pos, at, light)]);
                }
                None => push_mini_box(
                    &mut quads,
                    std::array::from_fn(|i| f64::from(pos[i]) + f64::from(pose.t[i])),
                    [0.12; 3],
                    item_color(id),
                ),
            }
        }
        let filter = dep.filter.as_ref().and_then(|f| names.get(&f.item()));
        let Some(id) = filter.filter(|_| away <= 100.0) else { continue };
        let state = level.and_then(|l| crate::belt_hooks::block_string(host, l, pos));
        let (flat, model) = models.item_model(host, id);
        for side in Dir::ALL {
            let slot = state.as_deref().and_then(|s| crate::deployer_hooks::filter_slot(s, side));
            let Some(slot) = slot else { continue };
            match model {
                Some(model) => {
                    let pose = filter_pose(slot_pose(slot), flat).transform();
                    let _ = draw.draw_model_instances(model, &[make_instance(pos, pose, light)]);
                }
                None => push_filter_box(&mut quads, pos, slot_pose(slot), id),
            }
        }
    }
    if let Some(mod_api::CrosshairTarget::Block { pos, hit, state, .. }) = host.crosshair_target() {
        let pos = [pos.x, pos.y, pos.z];
        let state = host.block_state_string(state).unwrap_or_default();
        if !host.is_key_down("key.keyboard.left.shift")
            && let Some(side) = Dir::from_vector(hit.face)
            && crate::deployer_hooks::hits_filter_slot(&state, pos, side, hit.point)
            && let Some(slot) = crate::deployer_hooks::filter_slot(&state, side)
        {
            let filled = storage.deployers.get(&pos).is_some_and(|d| d.filter.is_some());
            push_slot_corners(&mut quads, pos, slot_pose(slot), filled);
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `java.util.Random.nextFloat`, which jitters stacked block items on belts.
struct JavaRandom(u64);

impl JavaRandom {
    fn new(seed: i64) -> Self {
        Self((seed as u64 ^ 0x5DEE_CE66D) & ((1 << 48) - 1))
    }

    fn next_float(&mut self) -> f32 {
        self.0 = (self.0.wrapping_mul(0x5DEE_CE66D).wrapping_add(0xB)) & ((1 << 48) - 1);
        (self.0 >> 24) as f32 / (1u32 << 24) as f32
    }
}

fn belt_transform(segment: crate::belts::BeltSegment) -> [f32; 12] {
    let [x, y, z] = visual_rotation(segment);
    let turned = mat3_mul(
        mat3_mul(
            rot_world_axis(Axis::X, x.to_radians()),
            rot_world_axis(Axis::Y, y.to_radians()),
        ),
        rot_world_axis(Axis::Z, z.to_radians()),
    );
    affine_centered(turned, [0.0; 3])
}

/// `BeltVisual`: scrolling belt surfaces and spinning pulleys.
pub fn draw_belts(
    host: &dyn ClientHost,
    models: &CreateModels,
    kinetics: &KineticWorld,
    belts: &BeltWorld<ItemStack>,
    view: &WorldRenderView,
    draw: &mut dyn WorldDrawContext,
) {
    if models.belt_frames.is_empty() {
        return;
    }
    let time = view.game_time as f64 + view.partial_tick as f64;
    let level = host.client_session().client_level();
    let mut surfaces: HashMap<(usize, usize), Vec<ModelInstance>> = HashMap::new();
    let mut pulleys = Vec::new();

    for (pos, segment) in belts.segments() {
        let d: [f64; 3] = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 - view.camera[i]);
        if d.iter().map(|v| v * v).sum::<f64>() > 96.0 * 96.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        let rpm = kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        let xf = belt_transform(segment);
        let part = match segment.part {
            Part::Start => 0,
            Part::End => 2,
            Part::Middle | Part::Pulley => 1,
        };
        for bottom in [true, false] {
            let model = if segment.diagonal() {
                6 + part
            } else if bottom {
                3 + part
            } else {
                part
            };
            let scroll = visual_scroll(segment, rpm, bottom, time);
            let frame = (scroll * BELT_SCROLL_FRAMES as f32) as usize % BELT_SCROLL_FRAMES;
            surfaces
                .entry((model, frame))
                .or_default()
                .push(make_instance(pos, xf, light));
            // Diagonal belts have no separate bottom model.
            if segment.diagonal() {
                break;
            }
        }
        if segment.has_pulley() {
            let axis = segment.rotation_axis();
            let mut upright = rot_world_axis(Axis::X, std::f32::consts::FRAC_PI_2);
            match axis {
                Axis::X => {
                    let turn = rot_world_axis(Axis::Y, std::f32::consts::FRAC_PI_2);
                    upright = mat3_mul(turn, upright);
                }
                Axis::Y => upright = mat3_mul(upright, upright),
                Axis::Z => {}
            }
            let deg = create_angle(time, rpm, rotation_offset(pos, axis, false));
            let spun = mat3_mul(rot_world_axis(axis, deg.to_radians()), upright);
            pulleys.push(make_instance(pos, affine_centered(spun, [0.0; 3]), light));
        }
    }

    for ((model, frame), instances) in surfaces {
        if let Some(m) = models.belt_frames[model][frame] {
            let _ = draw.draw_model_instances(m, &instances);
        }
    }
    if let Some(m) = models.belt_pulley {
        if !pulleys.is_empty() {
            let _ = draw.draw_model_instances(m, &pulleys);
        }
    }
}

/// `DepotRenderer.renderItemsOf`: the stack on top, and the outputs in a ring around it.
pub fn draw_depot_items(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut batches: HashMap<String, Vec<ModelInstance>> = HashMap::new();
    let mut quads = Vec::new();
    let mut items = Vec::new();
    for (pos, held) in &storage.depots {
        let slide = storage.depot_slides.get(pos);
        let [x, z] = slide.map_or([0.0; 2], |s| s.offset(partial));
        let pose = Pose::IDENTITY.translate([0.5 + x, 15.0 / 16.0, 0.5 + z]);
        items.push((*pos, held, pose, slide.map_or(180, |s| s.angle), JavaRandom::new(0)));
    }
    for (pos, outputs) in &storage.depot_outputs {
        for (i, held) in outputs.iter().enumerate() {
            let mut random = JavaRandom::new(i as i64 + 1);
            let angle = (360.0 * random.next_float()) as i32;
            let pose = Pose::IDENTITY
                .translate([0.5, 15.0 / 16.0, 0.5])
                .rotate(Axis::Y, 45.0 * i as f32)
                .translate([0.35, 0.0, 0.0]);
            items.push((*pos, held, pose, angle, random));
        }
    }
    for (pos, held, mut pose, angle, mut random) in items {
        let away: f64 = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        if held.count == 0 || away > 64.0 * 64.0 {
            continue;
        }
        let light = sample_light(host, level, [pos[0], pos[1] + 1, pos[2]]);
        let (flat, model) = models.item_model(host, &held.item_id);
        if model.is_none() {
            push_mini_box(
                &mut quads,
                std::array::from_fn(|i| f64::from(pos[i]) + f64::from(pose.t[i]) - if i == 1 { 0.09 } else { 0.0 }),
                [0.14, 0.035, 0.10],
                item_color(&held.item_id),
            );
            continue;
        }
        pose = pose.rotate(Axis::Y, angle as f32);
        for i in 0..=held.count.ilog2() / 2 {
            // As on belts: `item_3d` models already lie flat, blocks get their FIXED display scale.
            let one = if flat {
                pose.translate([0.0, -0.09375, 0.0]).scale(0.5)
            } else {
                let x = random.next_float() * 0.0625 * i as f32;
                let z = random.next_float() * 0.0625 * i as f32;
                pose.translate([x, 0.0, z]).scale(0.25)
            };
            batches
                .entry(held.item_id.clone())
                .or_default()
                .push(make_instance(pos, one.translate([-0.5; 3]).transform(), light));
            pose = if flat {
                pose.rotate(Axis::Y, 10.0).translate([0.0, 1.0 / 16.0, 0.0])
            } else {
                pose.translate([0.0, 1.0 / 64.0, 0.0])
            };
        }
    }
    for (id, instances) in batches {
        if let Some(m) = models.item_model(host, &id).1 {
            let _ = draw.draw_model_instances(m, &instances);
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `BeltRenderer.renderItems`.
pub fn draw_belt_items(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    belts: &BeltWorld<ItemStack>,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut batches: HashMap<String, Vec<ModelInstance>> = HashMap::new();
    let mut quads = Vec::new();

    for (controller, chain) in belts.chains() {
        let belt = chain.belt();
        let facing = chain.facing.vector();
        let verticality = match chain.slope {
            Slope::Downward => -1.0,
            Slope::Upward => 1.0,
            _ => 0.0f32,
        };
        let along_x = chain.facing.axis() == Axis::X;
        for item in chain.inventory.items.iter().filter(|i| i.stack.count > 0) {
            let Some(id) = names.get(&item.stack.payload.item()) else {
                continue;
            };
            let (offset, mut side) = if chain.rpm == 0.0 {
                (item.position, item.side_offset)
            } else {
                let p = partial;
                (
                    item.previous_position + (item.position - item.previous_position) * p,
                    item.previous_side_offset
                        + (item.side_offset - item.previous_side_offset) * p,
                )
            };
            let last = belt.length as f32 - 0.5;
            let rise = if offset < 0.5 {
                0.0
            } else {
                verticality * (offset.min(last) - 0.5)
            };
            let at = [
                0.5 + facing[0] as f32 * (offset - 0.5),
                15.0 / 16.0 + rise,
                0.5 + facing[2] as f32 * (offset - 0.5),
            ];
            let d: [f64; 3] =
                std::array::from_fn(|i| f64::from(controller[i]) + f64::from(at[i]) - view.camera[i]);
            let distance = d.iter().map(|v| v * v).sum::<f64>();
            if distance > 64.0 * 64.0 {
                continue;
            }
            let on_slope = chain.slope != Slope::Horizontal && (0.5..=last).contains(&offset);
            let forward = (chain.slope == Slope::Downward) ^ facing.iter().any(|v| *v > 0);
            let tilt = match (on_slope, forward == !along_x) {
                (false, _) => 0.0,
                (true, true) => -45.0,
                (true, false) => 45.0,
            };
            // Side offset runs along X for belts facing north or south.
            if along_x {
                side = -side;
            }
            let mut pose = Pose::IDENTITY.translate(at).translate(if along_x {
                [0.0, 0.0, side]
            } else {
                [side, 0.0, 0.0]
            });
            pose = pose.rotate(if along_x { Axis::Z } else { Axis::X }, tilt);
            if on_slope {
                pose = pose.translate([0.0, 1.0 / 8.0, 0.0]);
            }

            let segment = (offset.floor() as usize).min(chain.segments.len() - 1);
            let light = sample_light(host, level, chain.segments[segment]);
            let (flat, model) = models.item_model(host, id);
            if model.is_none() {
                push_mini_box(
                    &mut quads,
                    std::array::from_fn(|i| f64::from(controller[i]) + f64::from(pose.t[i]) - if i == 1 { 0.09 } else { 0.0 }),
                    [0.14, 0.035, 0.10],
                    item_color(id),
                );
                continue;
            }
            let copies = if distance < 16.0 * 16.0 {
                item.stack.count.max(1).ilog2() / 2
            } else {
                0
            };
            let mut random = JavaRandom::new(i64::from(item.angle));
            for i in 0..=copies {
                let mut one = pose.rotate(Axis::Y, item.angle as f32);
                // `item_3d` models already lie flat, so only the source's drop is needed.
                one = if flat {
                    one.translate([0.0, -0.09375, 0.0]).scale(0.5)
                } else {
                    let x = random.next_float() * 0.0625 * i as f32;
                    let z = random.next_float() * 0.0625 * i as f32;
                    // 0.5 from the belt renderer, 0.5 from `block/block`'s FIXED display.
                    one.translate([x, 0.0, z]).scale(0.25)
                };
                let one = one.translate([-0.5; 3]);
                batches
                    .entry(id.clone())
                    .or_default()
                    .push(make_instance(controller, one.transform(), light));
                pose = if flat {
                    pose.rotate(Axis::Y, 10.0).translate([0.0, 1.0 / 16.0, 0.0])
                } else {
                    pose.translate([0.0, 1.0 / 64.0, 0.0])
                };
            }
        }
    }

    for (id, instances) in batches {
        if let Some(m) = models.item_model(host, &id).1 {
            let _ = draw.draw_model_instances(m, &instances);
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `FunnelRenderer` with `FlapStuffs`, and `FilteringRenderer` for the filter slots.
#[allow(clippy::too_many_arguments)]
pub fn draw_funnels(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    funnels: &crate::funnel_hooks::Funnels,
    above_belt: impl Fn([i32; 3]) -> bool,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut batches: Vec<(ModelRef, Vec<ModelInstance>)> = Vec::new();
    let mut push = |model: ModelRef, instance: ModelInstance| {
        match batches.iter_mut().find(|(m, _)| *m == model) {
            Some((_, list)) => list.push(instance),
            None => batches.push((model, vec![instance])),
        }
    };
    let mut quads = Vec::new();
    for (pos, funnel) in funnels.iter() {
        let away: f64 = (0..3)
            .map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2))
            .sum();
        if away > 64.0 * 64.0 {
            continue;
        }
        let state = funnel.state;
        let light = sample_light(host, level, pos);
        let flap = if state.belt.is_some() {
            models.belt_funnel_flap
        } else {
            models.funnel_flap
        };
        if let Some(model) = flap.filter(|_| state.has_flap()) {
            let flapness = funnel.flap.at(partial);
            for pose in flap_poses(state.facing, flapness, 9.5 / 16.0, -state.flap_offset()) {
                push(model, make_instance(pos, pose.transform(), light));
            }
        }

        // `filterItemRenderDistance` is 10 blocks by default.
        let filter = funnel.filter.as_ref().filter(|_| state.brass && away <= 100.0);
        let Some(id) = filter.and_then(|f| names.get(&f.item())) else {
            continue;
        };
        let (flat, model) = models.item_model(host, id);
        for side in Dir::ALL {
            if !state.slot_side_active(side) {
                continue;
            }
            let slot = slot_pose(state.slot(side));
            match model {
                Some(model) => {
                    push(model, make_instance(pos, filter_pose(slot, flat).transform(), light));
                }
                None => push_filter_box(&mut quads, pos, slot, id),
            }
        }
    }
    for (model, instances) in batches {
        let _ = draw.draw_model_instances(model, &instances);
    }
    draw_targeted_slot(host, funnels, above_belt, &mut quads);
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `ChuteRenderer`, `SmartChuteRenderer` and the Smart Chute's filter slots.
pub fn draw_chutes(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    chutes: &crate::chute_hooks::Chutes,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::chutes::ChuteState;
    let level = host.client_session().client_level();
    let mut batches: Vec<(ModelRef, Vec<ModelInstance>)> = Vec::new();
    let mut push = |model: ModelRef, instance: ModelInstance| {
        match batches.iter_mut().find(|(m, _)| *m == model) {
            Some((_, list)) => list.push(instance),
            None => batches.push((model, vec![instance])),
        }
    };
    let mut quads = Vec::new();
    for (pos, chute) in chutes.iter() {
        let away: f64 = (0..3)
            .map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2))
            .sum();
        if away > 64.0 * 64.0 {
            continue;
        }
        let at = chute.drawn_at(partial);
        let item = chute.item.as_ref().filter(|_| chute.shows_item(at));
        if let Some(id) = item.and_then(|i| names.get(&i.payload.item())) {
            let light = sample_light(host, level, pos);
            let pose = Pose::IDENTITY
                .translate([0.5, at, 0.5])
                .scale(0.5)
                .rotate(Axis::X, at * 180.0)
                .rotate(Axis::Y, at * 180.0);
            match models.item_model(host, id) {
                (flat, Some(model)) => {
                    // The model's FIXED display.
                    let pose = if flat {
                        pose.rotate(Axis::Y, 180.0).rotate(Axis::X, 90.0)
                    } else {
                        pose.scale(0.5)
                    };
                    let pose = pose.translate([-0.5; 3]);
                    push(model, make_instance(pos, pose.transform(), light));
                }
                _ => push_filter_box(&mut quads, pos, pose, id),
            }
        }

        let filter = chute.filter.item.as_ref().filter(|_| chute.state.smart && away <= 100.0);
        if let Some(id) = filter.and_then(|f| names.get(&f.item())) {
            let light = sample_light(host, level, pos);
            let (flat, model) = models.item_model(host, id);
            for side in crate::tunnels::HORIZONTAL {
                let slot = slot_pose(ChuteState::slot(side));
                match model {
                    Some(model) => {
                        let pose = filter_pose(slot, flat);
                        push(model, make_instance(pos, pose.transform(), light));
                    }
                    None => push_filter_box(&mut quads, pos, slot, id),
                }
            }
        }
    }
    for (model, instances) in batches {
        let _ = draw.draw_model_instances(model, &instances);
    }

    if let Some(mod_api::CrosshairTarget::Block { pos, hit, .. }) = host.crosshair_target() {
        let pos = [pos.x, pos.y, pos.z];
        let side = Dir::from_vector(hit.face).filter(|d| d.axis() != Axis::Y);
        let smart = chutes.get(pos).filter(|c| c.state.smart);
        if let (Some(chute), Some(side), false) =
            (smart, side, host.is_key_down("key.keyboard.left.shift"))
        {
            let pose = slot_pose(ChuteState::slot(side));
            let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
            let filter = chute.filter.item.as_ref();
            if chute.state.hits_slot(side, local) {
                push_slot_corners(&mut quads, pos, pose, filter.is_some());
            }
            push_slot_label(host, pos, pose, filter, &chute.count_label(), &mut quads);
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `FlapStuffs.renderFlaps`: the four strips of a flap on the `facing` side of a block.
fn flap_poses(facing: Dir, flapness: f32, pivot_z: f32, offset: f32) -> [Pose; 4] {
    let pivot = [0.0, 10.0 / 16.0, pivot_z];
    let base = Pose::IDENTITY
        .translate([0.5; 3])
        .rotate(Axis::Y, crate::funnels::horizontal_angle(facing.opposite()))
        .translate([-0.5; 3])
        .translate([0.075 / 16.0, 0.0, offset]);
    std::array::from_fn(|segment| {
        base.translate([segment as f32 * -3.05 / 16.0, 0.0, 0.0])
            .translate(pivot)
            .rotate(Axis::X, crate::funnels::flap_angle(flapness, segment))
            .translate(pivot.map(|v| -v))
    })
}

/// `ValueBoxRenderer.renderItemIntoValueBox`, then the model's FIXED display.
fn filter_pose(slot: Pose, flat: bool) -> Pose {
    let pose = if flat {
        slot.scale(0.5 + 1.0 / 64.0)
            .translate([0.0, 0.0, -0.15])
            .rotate(Axis::Y, 180.0)
            .rotate(Axis::X, 90.0)
    } else {
        slot.scale(1.0 + 1.0 / 64.0).scale(0.5)
    };
    pose.translate([-0.5; 3])
}

/// Stands in for a filter item without a registered model.
fn push_filter_box(quads: &mut Vec<WorldQuad>, pos: [i32; 3], slot: Pose, id: &str) {
    let at = std::array::from_fn(|i| f64::from(pos[i]) + f64::from(slot.t[i]));
    push_mini_box(quads, at, [0.08; 3], item_color(id));
}

/// `BeltTunnelRenderer`, the connected tops of `BrassTunnelCTBehaviour`, and the filter and mode
/// slots.
pub fn draw_tunnels(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    tunnels: &crate::tunnels::Tunnels<ItemStack>,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::tunnels::{MODE_SLOT, Shape, filter_slot};
    let level = host.client_session().client_level();
    let mut batches: Vec<(ModelRef, Vec<ModelInstance>)> = Vec::new();
    let mut push = |model: ModelRef, instance: ModelInstance| {
        match batches.iter_mut().find(|(m, _)| *m == model) {
            Some((_, list)) => list.push(instance),
            None => batches.push((model, vec![instance])),
        }
    };
    let mut quads = Vec::new();
    let sneaking = host.is_key_down("key.keyboard.left.shift");
    let target = match host.crosshair_target() {
        Some(mod_api::CrosshairTarget::Block { pos, hit, .. }) if !sneaking => {
            Dir::from_vector(hit.face).map(|side| ([pos.x, pos.y, pos.z], side, hit.point))
        }
        _ => None,
    };
    for (pos, tunnel) in tunnels.iter() {
        let away: f64 = (0..3)
            .map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2))
            .sum();
        if away > 64.0 * 64.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        if let Some(model) = models.tunnel_flap {
            for (side, flap) in &tunnel.flaps {
                for pose in flap_poses(*side, flap.at(partial), 1.0 / 16.0, 0.0) {
                    push(model, make_instance(pos, pose.transform(), light));
                }
            }
        }
        let distributes = tunnel.has_distribution();
        // The window's top has no connected variant.
        if distributes && tunnel.state.shape != Shape::Window {
            let [left, right] = tunnel.connected.map(usize::from);
            if let Some(model) = models.tunnel_tops[left + 2 * right] {
                let turn = if tunnel.state.axis == Axis::Z { -90.0 } else { 0.0 };
                let pose = Pose::IDENTITY
                    .translate([0.5; 3])
                    .rotate(Axis::Y, turn)
                    .translate([-0.5; 3]);
                push(model, make_instance(pos, pose.transform(), light));
            }
        }
        if away <= 100.0 {
            for (side, filter) in &tunnel.filters {
                let Some(id) = names.get(&filter.item()) else {
                    continue;
                };
                let slot = slot_pose(filter_slot(*side));
                match models.item_model(host, id) {
                    (flat, Some(model)) => {
                        let pose = filter_pose(slot, flat);
                        push(model, make_instance(pos, pose.transform(), light));
                    }
                    _ => push_filter_box(&mut quads, pos, slot, id),
                }
            }
        }

        let Some((_, side, point)) = target.filter(|t| t.0 == pos) else {
            continue;
        };
        let local = std::array::from_fn(|i| point[i] - f64::from(pos[i]));
        if side == Dir::Up && distributes {
            // `ValueBox.IconValueBox`
            let slot = slot_pose(MODE_SLOT);
            if let Some(model) = models.tunnel_modes.get(tunnel.mode as usize).copied().flatten() {
                let pose = slot.translate([-0.25, -0.25, -5.0 / 64.0]).scale(0.5);
                push(model, make_instance(pos, pose.transform(), LightCoords::FULL_BRIGHT));
            }
            if crate::tunnels::hits(MODE_SLOT, local) {
                // Above the connected top, which is laid over the block here.
                push_slot_corners(&mut quads, pos, slot.translate([0.0, 0.0, -0.01]), true);
            }
        } else if tunnel.state.brass
            && tunnel.has_side(side)
            && crate::tunnels::hits(filter_slot(side), local)
        {
            let wide = tunnel.filter(side).is_some();
            push_slot_corners(&mut quads, pos, slot_pose(filter_slot(side)), wide);
        }
    }
    for (model, instances) in batches {
        let _ = draw.draw_model_instances(model, &instances);
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

fn push_slot_rect(
    quads: &mut Vec<WorldQuad>,
    pos: [i32; 3],
    slot: Pose,
    [x0, y0, x1, y1]: [f32; 4],
    z: f32,
    color: u32,
) {
    let corners = [[x0, y0], [x1, y0], [x1, y1], [x0, y1]].map(|[x, y]| {
        let p = slot.translate([x, y, z]).t;
        std::array::from_fn(|i| f64::from(pos[i]) + f64::from(p[i]))
    });
    push_double_sided_quad(quads, corners, color);
}

/// `VALUE_BOX_HOVER_6PX` when `wide`, else `VALUE_BOX_HOVER_4PX`.
fn push_slot_corners(quads: &mut Vec<WorldQuad>, pos: [i32; 3], slot: Pose, wide: bool) {
    let pixels: &[(i32, i32)] = if wide {
        &[
            (5, 5), (6, 5), (9, 5), (10, 5), (5, 6), (10, 6),
            (5, 9), (10, 9), (5, 10), (6, 10), (9, 10), (10, 10),
        ]
    } else {
        &[(6, 6), (9, 6), (6, 9), (9, 9)]
    };
    let edge = |v: i32| -2.01 * (v as f32 / 16.0 - 0.5);
    for &(x, y) in pixels {
        let rect = [edge(x), edge(y), edge(x + 1), edge(y + 1)];
        push_slot_rect(quads, pos, slot, rect, -2.01 * 0.5 / 16.0, 0xFFFF_FFFF);
    }
}

/// `ValueBoxTransform.transform`.
fn slot_pose(slot: crate::funnels::Slot) -> Pose {
    Pose::IDENTITY
        .translate(slot.centre)
        .rotate(Axis::Y, slot.y_rot)
        .rotate(Axis::X, slot.x_rot)
        .scale(0.5)
}

/// `FilteringRenderer.tick` and `ValueBox.ItemValueBox`: the amount on the funnel looked at, and
/// the corners once its slot is aimed at.
fn draw_targeted_slot(
    host: &dyn ClientHost,
    funnels: &crate::funnel_hooks::Funnels,
    above_belt: impl Fn([i32; 3]) -> bool,
    quads: &mut Vec<WorldQuad>,
) {
    if host.is_key_down("key.keyboard.left.shift") {
        return;
    }
    let Some(mod_api::CrosshairTarget::Block { pos, hit, .. }) = host.crosshair_target() else {
        return;
    };
    let pos = [pos.x, pos.y, pos.z];
    let (Some(funnel), Some(side)) = (funnels.get(pos), Dir::from_vector(hit.face)) else {
        return;
    };
    if !funnel.state.slot_side_active(side) {
        return;
    }
    let pose = slot_pose(funnel.state.slot(side));
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    if funnel.state.hits_slot(side, local) {
        push_slot_corners(quads, pos, pose, funnel.filter.is_some());
    }
    let label = funnel.count_label(host, above_belt([pos[0], pos[1] - 1, pos[2]]));
    push_slot_label(host, pos, pose, funnel.filter.as_ref(), &label, quads);
}

/// The amount of `ValueBox.ItemValueBox`.
fn push_slot_label(
    host: &dyn ClientHost,
    pos: [i32; 3],
    pose: Pose,
    filter: Option<&ItemStack>,
    label: &str,
    quads: &mut Vec<WorldQuad>,
) {
    if label.is_empty() {
        return;
    }
    let star = label == "*";
    let width = if star { 4.0 } else { 6.0 * label.len() as f32 };
    let block_item = filter.is_some_and(|f| host.item_block(f.item()).is_some());
    let (mut x, mut y, z, scale) = match (filter, block_item) {
        (None, _) => (17.5 - width - 15.0, -6.0, 7.0 - 2.75, 1.65),
        (Some(_), true) => (17.5 - width - 7.0, 5.0, 17.25, 1.5),
        (Some(_), false) => (17.5 - width - 7.0, 5.0, 7.0, 1.5),
    };
    if star {
        x -= 1.0;
        y += 3.0;
    }
    let mut cells = std::collections::BTreeSet::new();
    for (i, ch) in label.chars().enumerate() {
        for (row, bits) in crate::value_settings::glyph_5x7(ch).into_iter().enumerate() {
            for bit in 0..5 {
                if bits >> (4 - bit) & 1 == 1 {
                    cells.insert((i as i32 * 6 + bit, row as i32));
                }
            }
        }
    }
    let mut outline = std::collections::BTreeSet::new();
    for &(cx, cy) in &cells {
        for dx in -1..=1 {
            for dy in -1..=1 {
                outline.insert((cx + dx, cy + dy));
            }
        }
    }
    let at = |origin: f32, v: i32| -(origin + v as f32 * scale) / 64.0;
    for (set, lift, color) in [(&outline, 0.0, 0xFF33_3333), (&cells, 0.3, 0xFFED_EDED)] {
        for &(cx, cy) in set {
            let rect = [at(x, cx), at(y, cy), at(x, cx + 1), at(y, cy + 1)];
            push_slot_rect(quads, pos, pose, rect, -(z + lift) / 64.0, color);
        }
    }
}
