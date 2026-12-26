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
use crate::item_models;
use crate::recipes::MachineStorage;
use crate::world_kinetics::KineticWorld;

#[derive(Clone, Debug)]
pub struct BurnerRecord {
    pub burner: Burner,
    pub facing: Dir,
    pub above_basin: bool,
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
    /// Per side in `CRAFTER_SIDES` order, then per tile.
    pub crafter_casings: Vec<Vec<Option<ModelRef>>>,
    /// The cog, base, lower and upper body, claw, claw with goggles, upper and lower grip.
    pub arm_parts: [Option<ModelRef>; 8],
    pub packager_parts: [Option<ModelRef>; 4],
    /// In `SelectionMode::ALL` order.
    pub arm_modes: [Option<ModelRef>; 3],
    rotation_modes: [Option<ModelRef>; 2],
    movement_modes: [Option<ModelRef>; 3],
    clock_hands: [Option<ModelRef>; 3],
    actuator_modes: [Option<ModelRef>; 3],
    /// Half the magnet, the magnet, half a rope, a rope.
    rope_parts: [Option<ModelRef>; 4],
    /// Still, then every step of the scroll.
    rope_coils: Vec<Option<ModelRef>>,
    wooden_top: Option<ModelRef>,
    bearing_top: Option<ModelRef>,
    glue_face: Option<ModelRef>,
    track_tile: Option<ModelRef>,
    /// The frame and the white sail, for the next one to place.
    sails: [Option<ModelRef>; 2],
    diode_indicator: Option<ModelRef>,
    steam_parts: [Option<ModelRef>; 6],
    steam_jets: Vec<Option<ModelRef>>,
    whistle_mouths: [Option<ModelRef>; 3],
    /// The tube on a Stock Link, its glow, and the hat of a Stock Keeper.
    stock_parts: [Option<ModelRef>; 3],
    wifi: Vec<Option<ModelRef>>,
    /// By `valves::colour`.
    valves: Vec<Option<ModelRef>>,
    turntable: Option<ModelRef>,
    /// The parts of Factory Gauges, as in `gauge_model_ids`.
    gauge_parts: Vec<Option<ModelRef>>,
    /// The corners and price tags of Table Cloths, by the name of their model.
    cloth_parts: HashMap<String, ModelRef>,
    pub crafter_lid: Option<ModelRef>,
    pub crafter_arrow: Option<ModelRef>,
    pub crafter_belt_frame: Option<ModelRef>,
    /// `MECHANICAL_CRAFTER_BELT` at each of its four texture offsets.
    pub crafter_belts: [Option<ModelRef>; 4],
    pub deployer_pole: Option<ModelRef>,
    /// Pointing, holding and punching.
    pub deployer_hands: [Option<ModelRef>; 3],
    pub speed_controller_bracket: Option<ModelRef>,
    pub fan_propeller: Option<ModelRef>,
    /// Horizontal, then vertical: turning forwards, backwards and standing still.
    pub saw_blades: [[Option<ModelRef>; 3]; 2],
    pub harvester_blade: Option<ModelRef>,
    pub spout_top: Option<ModelRef>,
    pub spout_middle: Option<ModelRef>,
    pub spout_bottom: Option<ModelRef>,
    pub gauge_dial: Option<ModelRef>,
    pub gauge_head_speed: Option<ModelRef>,
    pub gauge_head_stress: Option<ModelRef>,
    pub pump_cog: Option<ModelRef>,
    pub piston_pole: Option<ModelRef>,
    pub gantry_shafts: Vec<Option<ModelRef>>,
    pub gantry_cogs: Option<ModelRef>,
    pub blaze_idle: Option<ModelRef>,
    pub blaze_active: Option<ModelRef>,
    pub blaze_super: Option<ModelRef>,
    pub blaze_super_active: Option<ModelRef>,
    pub blaze_rods_small: Option<ModelRef>,
    pub blaze_rods_large: Option<ModelRef>,
    pub blaze_super_rods_small: Option<ModelRef>,
    pub blaze_super_rods_large: Option<ModelRef>,
    pub blaze_flame: Option<ModelRef>,
    pub fluid_tiles: crate::tank_hooks::Tiles,
    pub pipes: crate::pipe_hooks::PipeModels,
    pub hoses: crate::hose_hooks::HoseModels,
    pub brackets: crate::brackets::BracketModels,
    pub fluid_water: Option<ModelRef>,
    pub fluid_lava: Option<ModelRef>,
    pub fluid_chocolate: Option<ModelRef>,
    pub fluid_honey: Option<ModelRef>,
    pub fluid_tea: Option<ModelRef>,
    pub fluid_milk: Option<ModelRef>,
    /// Wheel, shaft and guard of a Chain Conveyor, and a chain seen from afar.
    conveyor_parts: [Option<ModelRef>; 4],
    /// Pieces of chain by their length in pixels less one, from below and from above.
    chain_pieces: [Vec<Option<ModelRef>>; 2],
    /// `FROGPORT_PARTS`
    frogport_parts: [Option<ModelRef>; 4],
    /// What packages hang from: `PACKAGE_RIGGING`, by size.
    rigging: Vec<(&'static str, Option<ModelRef>)>,
    /// By item id: `item_models::ITEMS`, resolved.
    item_looks: HashMap<&'static str, ItemLook>,
    pub real_items: crate::real_items::RealItems,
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
/// The joined casing models of a Mechanical Crafter, and how many tiles each side has.
const CRAFTER_SIDES: [(&str, usize); 6] =
    [("north", 64), ("south", 64), ("up", 4), ("down", 4), ("east", 4), ("west", 4)];

const ARM_PARTS: [&str; 8] = [
    "create:block/mechanical_arm/cog",
    "create:block/mechanical_arm/base",
    "create:block/mechanical_arm/lower_body",
    "create:block/mechanical_arm/upper_body",
    "create:block/mechanical_arm/claw_base",
    "create:block/mechanical_arm/claw_base_goggles",
    "create:block/mechanical_arm/upper_claw_grip",
    "create:block/mechanical_arm/lower_claw_grip",
];
const WINDMILL_MODELS: [&str; 10] = [
    "create:block/rotation_mode/clockwise",
    "create:block/rotation_mode/counter_clockwise",
    "create:block/bearing/top_wooden",
    "create:block/sail_frame",
    "create:block/white_sail",
    "create:block/movement_mode/rotate_place",
    "create:block/movement_mode/rotate_place_returned",
    "create:block/movement_mode/rotate_never_place",
    "create:block/bearing/top",
    "create:block/super_glue_face",
];
/// The piston, linkage and connector of a Steam Engine, a boiler's gauge and needle, the shaft.
const STEAM_PARTS: [&str; 6] = [
    "create:block/steam_engine/piston",
    "create:block/steam_engine/linkage",
    "create:block/steam_engine/shaft_connector",
    "create:block/steam_engine/gauge",
    "create:block/steam_engine/gauge_dial",
    "create:block/powered_shaft",
];
const ROPE_MODELS: [&str; 5] = [
    "create:block/rope_pulley/rope_half_magnet",
    "create:block/rope_pulley/pulley_magnet",
    "create:block/rope_pulley/rope_half",
    "create:block/rope_pulley/rope",
    "create:block/rope_pulley/rope_coil",
];
const COIL_FRAMES: usize = 64;
/// In the order of `WhistleSize`.
const WHISTLE_MOUTHS: [&str; 3] = [
    "create:block/steam_whistle/small_mouth",
    "create:block/steam_whistle/medium_mouth",
    "create:block/steam_whistle/large_mouth",
];
const GANTRY_COGS: &str = "create:block/gantry_carriage/wheels";
const DIODE_INDICATOR: &str = "create:block/diodes/indicator";
/// The tray, the hatch when it is shut and open, and the Re-Packager's tray.
const PACKAGER_PARTS: [&str; 4] = [
    "create:block/packager/tray",
    "create:block/packager/hatch_closed",
    "create:block/packager/hatch_open",
    "create:block/repackager/tray",
];
const ARM_MODES: [&str; 3] = [
    "create:block/arm_mode/round_robin",
    "create:block/arm_mode/forced_round_robin",
    "create:block/arm_mode/prefer_first",
];

/// Every belt model to register: the still originals, then the generated scroll steps.
const STOCK_PARTS: [&str; 3] =
    ["create:block/display_link/tube", "create:block/display_link/glow", "create:block/logistics_hat"];

pub fn belt_model_ids() -> Vec<String> {
    let mut ids = vec!["create:block/belt_pulley".to_owned()];
    ids.extend(ARM_PARTS.iter().chain(&ARM_MODES).chain(&PACKAGER_PARTS).chain(&WINDMILL_MODELS).chain(&STEAM_PARTS).chain(&ROPE_MODELS).chain(&WHISTLE_MOUTHS).chain(&STOCK_PARTS).chain(&crate::fixtures::MODELS).chain(&crate::sliding_doors::MODELS).chain(&[crate::sticker::MODEL]).chain(&[DIODE_INDICATOR]).map(|id| (*id).to_owned()));
    ids.extend(crate::bells::model_ids());
    ids.extend(crate::valves::model_ids());
    ids.push(crate::turntables::MODEL.to_owned());
    ids.push(GANTRY_COGS.to_owned());
    ids.extend(crate::gantries::shaft_models());
    ids.extend(crate::windmills::HANDS.map(|(name, _)| format!("create:block/clock_hands/{name}")));
    ids.extend(crate::actuators::MODES.map(|(name, _)| format!("create:block/movement_mode/{name}")));
    ids.extend((0..COIL_FRAMES).map(|n| format!("create:block/rope_pulley/coil_scroll/{n}")));
    ids.extend((0..crate::steam_hooks::JET_FRAMES).map(|n| format!("create:block/steam_jet/{n}")));
    ids.extend((0..crate::stock_hooks::WIFI_FRAMES).map(|n| format!("create:block/wifi/{n}")));
    for part in BELT_PARTS {
        ids.push(format!("create:block/belt/{part}"));
        ids.extend((0..BELT_SCROLL_FRAMES).map(|f| format!("create:block/belt_scroll/{part}/{f}")));
    }
    ids.extend(gauge_model_ids());
    ids.extend(cloth_model_ids());
    ids.extend(crate::pipe_hooks::model_ids());
    ids.extend(crate::hose_hooks::model_ids());
    ids.extend(crate::brackets::model_ids());
    ids.extend(crate::tank_hooks::TILES.iter().flat_map(|t| crate::tank_hooks::tile_ids(t.1)));
    for (side, tiles) in CRAFTER_SIDES {
        ids.extend((0..tiles).map(|t| format!("create:block/mechanical_crafter/connected/{side}_{t}")));
    }
    ids
}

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
    "create:block/mechanical_crafter/lid",
    "create:block/mechanical_crafter/arrow",
    "create:block/mechanical_crafter/belt",
    "create:block/mechanical_crafter/belt_animated_0",
    "create:block/mechanical_crafter/belt_animated_1",
    "create:block/mechanical_crafter/belt_animated_2",
    "create:block/mechanical_crafter/belt_animated_3",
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
    "create:block/mechanical_harvester/blade",
    "create:block/spout/top",
    "create:block/spout/middle",
    "create:block/spout/bottom",
    "create:block/gauge/dial",
    "create:block/gauge/speedometer/head",
    "create:block/gauge/stressometer/head",
    "create:block/mechanical_pump/cog",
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
    "create:block/fluid_surface/tea",
    "create:block/fluid_surface/milk",
    "minecraft:block/andesite",
];

/// How one item is drawn in the world.
#[derive(Clone, Copy)]
struct ItemLook {
    model: ModelRef,
    tint: u32,
    displays: [u8; 3],
    flags: u8,
}

/// `ItemDisplayContext`, as an index into [`ItemLook::displays`].
#[derive(Clone, Copy)]
enum Display {
    Fixed,
    Ground,
    ThirdPersonRightHand,
}

impl ItemLook {
    fn is(&self, flag: u8) -> bool {
        self.flags & flag != 0
    }

    /// `!BakedModel.isGui3d`
    fn flat(&self) -> bool {
        self.is(item_models::FLAT)
    }

    /// `ItemRenderer.render`: one copy at `pose`, which is the middle of the item.
    fn at(&self, pos: [i32; 3], pose: Pose, display: Display, light: LightCoords) -> ModelInstance {
        let [by, turn, [x, y, z]] = item_models::DISPLAYS[usize::from(self.displays[display as usize])];
        let mut pose = pose
            .translate(by.map(|v| v / 16.0))
            .rotate(Axis::X, turn[0])
            .rotate(Axis::Y, turn[1])
            .rotate(Axis::Z, turn[2]);
        for row in &mut pose.m {
            *row = [row[0] * x, row[1] * y, row[2] * z];
        }
        let mut copy = make_instance(pos, pose.translate([-0.5; 3]).transform(), light);
        copy.tint = self.tint;
        copy
    }
}

impl CreateModels {
    /// What an item is drawn with; None for one that neither the game nor Create has.
    /// `isGui3d` of an item.
    pub fn solid_item(&self, id: &str) -> bool {
        self.item_look(id).is_some_and(|l| !l.flat())
    }

    fn item_look(&self, id: &str) -> Option<ItemLook> {
        self.item_looks.get(id).copied()
    }

    /// Leaves an item that its plain model gets wrong to the game's own renderer.
    #[allow(clippy::too_many_arguments)]
    fn real(
        &mut self,
        host: &dyn ClientHost,
        id: &str,
        stack: Option<&ItemStack>,
        pos: [i32; 3],
        pose: Pose,
        display: Display,
        light: LightCoords,
    ) -> bool {
        let display = match display {
            Display::Fixed => "fixed",
            Display::Ground => "ground",
            Display::ThirdPersonRightHand => "thirdperson_righthand",
        };
        self.real_items.show(host, id, stack, pos, (pose.m, pose.t), display, light)
    }

    pub fn resolve(&mut self, host: &dyn ClientHost) {
        let assets = host.render_assets();
        let mut get = |id: &str| -> Option<ModelRef> {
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
        self.crafter_casings = CRAFTER_SIDES
            .iter()
            .map(|(side, tiles)| {
                (0..*tiles)
                    .map(|t| get(&format!("create:block/mechanical_crafter/connected/{side}_{t}")))
                    .collect()
            })
            .collect();
        self.arm_parts = ARM_PARTS.map(get);
        self.packager_parts = PACKAGER_PARTS.map(get);
        self.arm_modes = ARM_MODES.map(get);
        self.rotation_modes = [get(WINDMILL_MODELS[0]), get(WINDMILL_MODELS[1])];
        self.wooden_top = get(WINDMILL_MODELS[2]);
        self.movement_modes = [get(WINDMILL_MODELS[5]), get(WINDMILL_MODELS[6]), get(WINDMILL_MODELS[7])];
        self.clock_hands = crate::windmills::HANDS.map(|(name, _)| get(&format!("create:block/clock_hands/{name}")));
        self.actuator_modes = crate::actuators::MODES.map(|(name, _)| get(&format!("create:block/movement_mode/{name}")));
        self.rope_parts = std::array::from_fn(|i| get(ROPE_MODELS[i]));
        self.rope_coils = std::iter::once(get(ROPE_MODELS[4]))
            .chain((0..COIL_FRAMES).map(|n| get(&format!("create:block/rope_pulley/coil_scroll/{n}"))))
            .collect();
        self.bearing_top = get(WINDMILL_MODELS[8]);
        self.glue_face = get(WINDMILL_MODELS[9]);
        self.track_tile = get(crate::tracks::TILE);
        self.diode_indicator = get(DIODE_INDICATOR);
        self.steam_parts = STEAM_PARTS.map(get);
        self.whistle_mouths = WHISTLE_MOUTHS.map(get);
        self.stock_parts = STOCK_PARTS.map(get);
        crate::keepers::set_model(self.stock_parts[2]);
        crate::fixtures::resolve(get);
        crate::sliding_doors::resolve(get);
        crate::sticker::resolve(get);
        crate::bells::resolve(get);
        self.valves = crate::valves::model_ids().iter().map(|id| get(id)).collect();
        self.turntable = get(crate::turntables::MODEL);
        self.wifi = (0..crate::stock_hooks::WIFI_FRAMES).map(|n| get(&format!("create:block/wifi/{n}"))).collect();
        self.cloth_parts = cloth_model_ids().filter_map(|id| Some((id.clone(), get(&id)?))).collect();
        self.gauge_parts = gauge_model_ids().map(|id| get(&id)).collect();
        self.steam_jets =
            (0..crate::steam_hooks::JET_FRAMES).map(|n| get(&format!("create:block/steam_jet/{n}"))).collect();
        self.sails = [get(WINDMILL_MODELS[3]), get(WINDMILL_MODELS[4])];
        self.crafter_lid = get("create:block/mechanical_crafter/lid");
        self.crafter_arrow = get("create:block/mechanical_crafter/arrow");
        self.crafter_belt_frame = get("create:block/mechanical_crafter/belt");
        self.crafter_belts = std::array::from_fn(|i| {
            get(&format!("create:block/mechanical_crafter/belt_animated_{i}"))
        });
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
        self.harvester_blade = get("create:block/mechanical_harvester/blade");
        self.spout_top = get("create:block/spout/top");
        self.spout_middle = get("create:block/spout/middle");
        self.spout_bottom = get("create:block/spout/bottom");
        self.gauge_dial = get("create:block/gauge/dial");
        self.gauge_head_speed = get("create:block/gauge/speedometer/head");
        self.gauge_head_stress = get("create:block/gauge/stressometer/head");
        self.pump_cog = get("create:block/mechanical_pump/cog");
        self.piston_pole = get("create:block/piston_extension_pole");
        self.gantry_shafts = crate::gantries::shaft_models().map(|id| get(&id)).collect();
        self.gantry_cogs = get(GANTRY_COGS);
        self.blaze_idle = get("create:block/blaze_burner/blaze/idle");
        self.blaze_active = get("create:block/blaze_burner/blaze/active");
        self.blaze_super = get("create:block/blaze_burner/blaze/super");
        self.blaze_super_active = get("create:block/blaze_burner/blaze/super_active");
        self.blaze_rods_small = get("create:block/blaze_burner/rods_small");
        self.blaze_rods_large = get("create:block/blaze_burner/rods_large");
        self.blaze_super_rods_small = get("create:block/blaze_burner/superheated_rods_small");
        self.blaze_super_rods_large = get("create:block/blaze_burner/superheated_rods_large");
        self.blaze_flame = get("create:block/blaze_burner/flame");
        self.pipes = crate::pipe_hooks::PipeModels::resolve(get);
        self.hoses = crate::hose_hooks::HoseModels::resolve(get);
        self.brackets = crate::brackets::BracketModels::resolve(get);
        self.fluid_tiles =
            crate::tank_hooks::TILES.iter().map(|t| crate::tank_hooks::tile_ids(t.1).map(|id| get(&id)).collect()).collect();
        self.fluid_water = get("create:block/fluid_surface/water");
        self.fluid_lava = get("create:block/fluid_surface/lava");
        self.fluid_chocolate = get("create:block/fluid_surface/chocolate");
        self.fluid_honey = get("create:block/fluid_surface/honey");
        self.fluid_tea = get("create:block/fluid_surface/tea");
        self.fluid_milk = get("create:block/fluid_surface/milk");
        let mut find = |id: &str| {
            let look = item_models::ITEMS.iter().find(|i| i.0 == id)?;
            get(look.1)
        };
        crate::package_entity::set_models(&mut find);
        crate::tracks::set_models(&mut get);
        self.conveyor_parts =
            ["wheel", "shaft", "guard", "chain_far"].map(|n| get(&format!("create:block/chain_conveyor/{n}")));
        self.frogport_parts = FROGPORT_PARTS.map(|n| get(&format!("create:block/package_frogport/{n}")));
        self.chain_pieces = ["bottom", "top"].map(|end| {
            (1..=16).map(|k| get(&format!("create:block/chain_conveyor/chain_{end}_{k}"))).collect()
        });
        self.rigging = ["12x12", "10x12", "10x8", "12x10"]
            .map(|size| (size, get(&format!("create:item/package/rigging_{size}"))))
            .to_vec();
        self.item_looks = item_models::ITEMS
            .iter()
            .filter_map(|&(item, model, tint, displays, flags)| {
                Some((item, ItemLook { model: get(model)?, tint, displays, flags }))
            })
            .collect();
        let missing = item_models::ITEMS.len() - self.item_looks.len();
        if missing > 0 {
            let first = item_models::ITEMS.iter().find(|i| !self.item_looks.contains_key(i.0));
            eprintln!("[create] {missing} item models did not load, the first is {first:?}");
        }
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
pub fn sample_light(host: &dyn ClientHost, level: Option<LevelRef>, pos: [i32; 3]) -> LightCoords {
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
    let mut powered_shafts = Vec::new();
    let mut gantry_cogs = Vec::new();
    let mut gantry_shafts: Vec<Vec<ModelInstance>> = vec![Vec::new(); models.gantry_shafts.len()];
    let mut water_wheels = Vec::new();
    let mut large_water_wheels = Vec::new();
    let mut large_water_wheels_ext = Vec::new();
    let mut crank_shafts = Vec::new();
    let mut turntables = Vec::new();
    let mut valves: HashMap<usize, Vec<ModelInstance>> = HashMap::new();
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
            crate::turntables::ID => {
                turntables.push(make_instance(pos, world_spin_y(Dir::Up, shaft_deg, [0.0; 3]), light));
            }
            id if crate::valves::is(id) => {
                let angle = if rec.crank_ticks == 0 && rec.rpm != 0.0 {
                    shaft_deg
                } else {
                    crate::valves::get(pos).shown(rec.crank_ticks, rec.facing, partial)
                };
                let copy = make_instance(pos, world_spin_y(rec.facing, angle, [0.0; 3]), light);
                valves.entry(crate::valves::colour(id).unwrap_or(0)).or_default().push(copy);
            }
            "create:creative_motor" => {
                let fl = sample_face_light(host, client_level, pos, rec.facing);
                half_shafts.push(make_instance(
                    pos,
                    world_spin_z(rec.facing, shaft_deg, [0.0; 3]),
                    fl,
                ));
            }
            "create:gearbox" | "create:clutch" | "create:gearshift" | "create:sequenced_gearshift" => {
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
            crate::crafter_hooks::ID | crate::boards::ID => {
                cogs_shaftless.push(make_instance(pos, world_spin_y(axis_dir, deg, [0.0; 3]), light));
            }
            "create:mechanical_mixer" => {
                let cog_deg =
                    create_angle(time_ticks, rec.rpm, rotation_offset(pos, Axis::Y, false));
                cogs_shaftless.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, cog_deg, [0.0; 3]),
                    light,
                ));
                // `MechanicalMixerRenderer`
                let drop = -rec.mixer.rendered_head_offset(partial, f32::cos);
                let below_light = sample_light(host, client_level, [pos[0], pos[1] - 1, pos[2]]);
                mixer_poles.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, 0.0, [0.0, drop, 0.0]),
                    below_light,
                ));
                let speed = rec.mixer.rendered_rotation_speed(rec.rpm);
                let head_deg = create_angle(time_ticks, speed * 2.0, 0.0);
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
                    match storage.carried_tools.get(&pos) {
                        // `DrillActorVisual`
                        Some(look) => affine_centered(
                            mat3_mul(face_south(rec.facing), rot_world_axis(Axis::Z, look.angle.to_radians())),
                            [0.0; 3],
                        ),
                        None => world_spin_z(rec.facing, shaft_deg, [0.0; 3]),
                    },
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
                let motion = if let Some(look) = storage.carried_tools.get(&pos) {
                    if look.cutting { 0 } else { 2 }
                } else if rec.rpm > 0.0 {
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
            crate::steam_hooks::POWERED => {
                let turn = crate::steam_hooks::shaft_angle(time_ticks, rec.rpm, pos, axis);
                powered_shafts.push(make_instance(pos, world_spin_y(axis_dir, turn, [0.0; 3]), light));
            }
            crate::gantries::SHAFT => {
                // `OrientedRotatingVisual.gantryShaft`
                let model = storage.gantries.rails.get(&pos).map(crate::gantries::shaft_model);
                if let Some(list) = model.and_then(|m| gantry_shafts.get_mut(m)) {
                    list.push(make_instance(pos, world_spin_y(rec.facing, shaft_deg, [0.0; 3]), light));
                }
            }
            crate::gantries::CARRIAGE => {
                shafts.push(make_instance(pos, world_spin_y(axis_dir, shaft_deg, [0.0; 3]), light));
                // `GantryCarriageVisual.animateCogs`
                let facing = rec.facing;
                let positive = facing.vector().iter().sum::<i32>() > 0;
                let from = if positive { pos } else { crate::tunnels::add(pos, facing.opposite().vector()) };
                let turn = create_angle(time_ticks, rec.rpm, rotation_offset(from, rec.axis, false));
                let rail = [Axis::X, Axis::Y, Axis::Z].into_iter().find(|a| *a != rec.axis && *a != facing.axis());
                let back = rail == Some(Axis::X) && facing == Dir::Up
                    || rail == Some(Axis::Y) && matches!(facing, Dir::North | Dir::East);
                let along_first = match facing.axis() {
                    Axis::X => rec.axis == Axis::Y,
                    _ => rec.axis == Axis::X,
                };
                let pose = Pose::IDENTITY
                    .translate([0.5; 3])
                    .rotate(Axis::Y, crate::funnels::horizontal_angle(facing))
                    .rotate(Axis::X, match facing {
                        Dir::Up => 0.0,
                        Dir::Down => 180.0,
                        _ => 90.0,
                    })
                    .rotate(Axis::Y, if along_first ^ (facing.axis() == Axis::X) { 0.0 } else { 90.0 })
                    .translate([0.0, -9.0 / 16.0, 0.0])
                    .rotate(Axis::X, if back { turn } else { -turn })
                    .translate([-0.5, 9.0 / 16.0 - 0.5, -0.5]);
                gantry_cogs.push(make_instance(pos, pose.transform(), light));
            }
            crate::actuators::PISTON | crate::actuators::STICKY | crate::actuators::PULLEY => {
                shafts.push(make_instance(pos, world_spin_y(axis_dir, shaft_deg, [0.0; 3]), light));
            }
            crate::windmills::ID
            | crate::windmills::MECHANICAL
            | crate::windmills::CLOCKWORK
            | crate::fixtures::CLOCK
            | crate::fixtures::SURPRISE_CLOCK => {
                let back = rec.facing.opposite();
                half_shafts.push(make_instance(
                    pos,
                    world_spin_z(back, shaft_deg, [0.0; 3]),
                    sample_face_light(host, client_level, pos, back),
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
                let arm = storage.carried_tools.get(&pos).and_then(|look| look.arm);
                let (hand, middle) = match arm {
                    // `DeployerActorVisual`: what it holds isn't shown.
                    Some(arm) => {
                        let time = view.game_time.rem_euclid(72_000) as f32 + view.partial_tick;
                        let out = arm.extension(time, partial);
                        let middle = rec.facing.vector().map(|v| 0.5 + v as f32 * out);
                        (deployer::hand_pose(dep.machine.mode, false), Pose::IDENTITY.translate(middle))
                    }
                    None => (
                        deployer::hand_pose(dep.machine.mode, has_item),
                        deployer_hand(dep, rec.facing, rec.rpm, partial),
                    ),
                };
                // `DeployerRenderer.transform`: the pole follows the shaft, the hand doesn't.
                let pose = middle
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
                deployer_hands[hand as usize]
                    .push(make_instance(pos, pose.translate([-0.5; 3]).transform(), light));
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
                // `SingleAxisRotatingVisual.ofZ`: unlike cogwheels, this model lies along Z.
                pump_cogs.push(make_instance(
                    pos,
                    world_spin_z(axis_default_dir(rec.facing.axis()), cog_deg, [0.0; 3]),
                    light,
                ));
            }
            crate::pipes::VALVE | crate::hoses::ID => {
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
    submit(draw, models.steam_parts[5], &powered_shafts);
    submit(draw, models.gantry_cogs, &gantry_cogs);
    for (model, list) in models.gantry_shafts.iter().zip(&gantry_shafts) {
        submit(draw, *model, list);
    }
    submit(draw, models.shaft_half, &half_shafts);
    submit(draw, models.water_wheel, &water_wheels);
    submit(draw, models.large_water_wheel, &large_water_wheels);
    submit(draw, models.large_water_wheel_ext, &large_water_wheels_ext);
    submit(draw, models.hand_crank_shaft, &crank_shafts);
    submit(draw, models.turntable, &turntables);
    for (colour, copies) in &valves {
        submit(draw, models.valves.get(*colour).copied().flatten(), copies);
    }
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
    // `HarvesterRenderer` and `HarvesterActorVisual`
    let near = |pos: [i32; 3]| {
        (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum::<f64>() < 96.0 * 96.0
    };
    let blades: Vec<ModelInstance> = storage
        .harvesters
        .iter()
        .filter(|(p, _)| near(**p))
        .map(|(&pos, &facing)| {
            let pivot = [0.5, 6.0 / 16.0, 9.0 / 16.0];
            let pose = Pose { m: face_south(facing), t: [0.5; 3] }
                .translate([-0.5; 3])
                .translate(pivot)
                .rotate(Axis::X, storage.carried_tools.get(&pos).map_or(0.0, |l| l.angle))
                .translate(pivot.map(|v| -v));
            make_instance(pos, pose.transform(), sample_light(host, client_level, pos))
        })
        .collect();
    submit(draw, models.harvester_blade, &blades);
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
    stock: &crate::stock_hooks::Stock,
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
    let mut hats = Vec::new();

    for (&pos, rec) in burners {
        let keeper = crate::stock_hooks::ticker_beside(stock, pos).is_some();
        if rec.burner.heat == Heat::None && !keeper {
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
        // `getHeatLevelForRender`: a Stock Keeper is awake.
        let is_lit = heat >= Heat::Fading || keeper;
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
        if keeper {
            let hat = Pose::IDENTITY.translate([0.5, head_y + 0.75, 0.5]).rotate(Axis::Y, yaw_deg + 180.0);
            hats.push(make_instance(pos, hat.transform(), LightCoords::FULL_BRIGHT));
        }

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
    submit(draw, models.stock_parts[2], &hats);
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

/// The fluids in Item Drains, Fluid Tanks and Spouts, and the Spouts' nozzles.
pub fn draw_storage_contents(
    host: &dyn ClientHost,
    models: &CreateModels,
    storage: &MachineStorage,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let client_level = host.client_session().client_level();
    crate::pipe_hooks::draw(host, &models.pipes, &storage.pipes, partial, draw);
    crate::hose_hooks::draw(host, &models.hoses, &storage.hoses, partial, draw);
    crate::brackets::draw(host, &models.brackets, &storage.brackets, draw);
    crate::tank_hooks::draw(host, &models.fluid_tiles, &storage.tanks, partial, draw);
    crate::spout_hooks::draw_fluids(host, &models.fluid_tiles, storage, partial, draw);

    // The nozzle: its lower parts slide up while it pours.
    let mut spout_tops = Vec::new();
    let mut spout_middles = Vec::new();
    let mut spout_bottoms = Vec::new();
    for (&pos, spout) in &storage.spouts {
        let fl = sample_light(host, client_level, pos);
        // Exact 1:1 `SpoutRenderer.java:74-88`: telescope nozzle rings UPWARD when squeezing (zero gap!)
        let left = spout.processing_ticks as f32 - partial;
        let squeeze = if left < 0.0 {
            0.0
        } else if left < 2.0 {
            left / 2.0
        } else if left < 10.0 {
            1.0
        } else {
            crate::spout_hooks::stream_width(left)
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

    let submit = |draw: &mut dyn WorldDrawContext, model: Option<ModelRef>, list: &[ModelInstance]| {
        if let Some(m) = model {
            if !list.is_empty() {
                let _ = draw.draw_model_instances(m, list);
            }
        }
    };
    submit(draw, models.spout_top, &spout_tops);
    submit(draw, models.spout_middle, &spout_middles);
    submit(draw, models.spout_bottom, &spout_bottoms);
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
            let look = models.item_look(&item.item_id);
            let across = if outputs > 1 { 0.5 / (outputs - 1) as f32 * i as f32 } else { 0.0 };
            let flat = look.is_some_and(|l| l.flat());
            let one = pose.translate([across, if flat { 13.0 / 16.0 } else { 0.925 }, 0.0]);
            let Some(look) = look else {
                push_mini_box(
                    &mut quads,
                    std::array::from_fn(|k| f64::from(pos[k]) + f64::from(one.t[k])),
                    [0.12, 0.12, 0.12],
                    item_color(&item.item_id),
                );
                continue;
            };
            let one = if crate::packages::is_package(&item.item_id) {
                one.translate([0.0, 4.0 / 16.0, 0.0]).scale(1.5)
            } else {
                one.scale(0.5).rotate(Axis::X, 90.0)
            };
            if models.real(host, &item.item_id, item.data.as_deref(), pos, one, Display::Fixed, light) {
                continue;
            }
            let _ = draw.draw_model_instances(look.model, &[look.at(pos, one, Display::Fixed, light)]);
        }
    }
    // `FilteringRenderer`: the filter item, and the corners of the slot aimed at.
    for (&pos, saw) in &storage.saws {
        let near = (0..3)
            .map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2))
            .sum::<f64>()
            <= 100.0;
        let Some(filter) = saw.filter.as_ref().filter(|_| near) else {
            continue;
        };
        let id = &filter.item_id;
        let state = level.and_then(|l| crate::belt_hooks::block_string(host, l, pos));
        let Some(slot) = state.as_deref().and_then(crate::saw::filter_slot) else {
            continue;
        };
        match models.item_look(id) {
            Some(look) => {
                let light = sample_light(host, level, [pos[0], pos[1] + 1, pos[2]]);
                if let Some(copy) = filter_copy(host, models, &look, (id, filter.data.as_deref()), pos, slot_pose(slot), light) {
                    let _ = draw.draw_model_instances(look.model, &[copy]);
                }
            }
            None => push_filter_box(&mut quads, pos, slot_pose(slot), id),
        }
    }
    let smart = storage.pipes.iter().filter_map(|(pos, p)| Some((pos, p.filter.as_ref()?)));
    for (pos, filter) in smart {
        let id = &filter.item_id;
        let near = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum::<f64>() <= 100.0;
        let state = level.filter(|_| near).and_then(|l| crate::belt_hooks::block_string(host, l, pos));
        let Some(slot) = state.as_deref().and_then(crate::pipe_hooks::filter_slot) else { continue };
        match models.item_look(id) {
            Some(look) => {
                let light = sample_light(host, level, pos);
                if let Some(copy) = filter_copy(host, models, &look, (id, filter.data.as_deref()), pos, slot_pose(slot), light) {
                    let _ = draw.draw_model_instances(look.model, &[copy]);
                }
            }
            None => push_filter_box(&mut quads, pos, slot_pose(slot), id),
        }
    }
    if let Some((pos, slot)) = crate::pipe_hooks::aimed_slot(host) {
        let filled = storage.pipes.get(pos).is_some_and(|p| p.filter.is_some());
        push_slot_corners(&mut quads, pos, slot_pose(slot), filled);
    }
    if let Some(mod_api::CrosshairTarget::Block { pos, hit, state, .. }) = crate::contraptions::crosshair(host) {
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
        if storage.carried_tools.contains_key(&pos) {
            continue;
        }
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
            let look = models.item_look(id);
            let block = look.is_none_or(|l| l.is(item_models::BLOCK) && !l.flat());
            let display = if on_show {
                let time = view.game_time as f32 + view.partial_tick;
                pose = pose
                    .translate([0.0, if block { 9.0 } else { 11.0 } / 16.0, 0.0])
                    .scale(if block { 1.25 } else { 1.0 })
                    .rotate(Axis::Y, time);
                Display::Ground
            } else if punching {
                pose = pose.translate([0.0, 1.0 / 8.0, -1.0 / 16.0]).scale(0.75);
                Display::ThirdPersonRightHand
            } else {
                pose = pose.scale(if block { 0.75 - 1.0 / 64.0 } else { 0.5 });
                Display::Fixed
            };
            match look {
                Some(_) if models.real(host, id, dep.hand(), pos, pose, display, light) => {}
                Some(look) => {
                    let _ = draw.draw_model_instances(look.model, &[look.at(pos, pose, display, light)]);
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
        let look = models.item_look(id);
        for side in Dir::ALL {
            let slot = state.as_deref().and_then(|s| crate::deployer_hooks::filter_slot(s, side));
            let Some(slot) = slot else { continue };
            match look {
                Some(look) => {
                    let filter = (id.as_str(), dep.filter.as_ref());
                    if let Some(copy) = filter_copy(host, models, &look, filter, pos, slot_pose(slot), light) {
                        let _ = draw.draw_model_instances(look.model, &[copy]);
                    }
                }
                None => push_filter_box(&mut quads, pos, slot_pose(slot), id),
            }
        }
    }
    if let Some(mod_api::CrosshairTarget::Block { pos, hit, state, .. }) = crate::contraptions::crosshair(host) {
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

/// `BasinRenderer`: what a Basin holds, what is on its way out of the spout, and its filter.
pub fn draw_basins(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::basin_hooks::{OUTPUT_TIME, SLOTS, hits_slot, slot};
    let level = host.client_session().client_level();
    let time = (view.game_time % 72_000) as f32 + view.partial_tick;
    let mut batches: Vec<(ModelRef, Vec<ModelInstance>)> = Vec::new();
    let mut fluids: Vec<(ModelRef, Vec<ModelInstance>)> = Vec::new();
    let mut quads = Vec::new();
    fn push(batches: &mut Vec<(ModelRef, Vec<ModelInstance>)>, model: ModelRef, instance: ModelInstance) {
        match batches.iter_mut().find(|(m, _)| *m == model) {
            Some((_, list)) => list.push(instance),
            None => batches.push((model, vec![instance])),
        }
    }
    for (&pos, basin) in &storage.basins {
        let away: f64 = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        // `getViewDistance`
        if away > 16.0 * 16.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        let mut item = |id: &str, data: Option<&ItemStack>, pose: Pose| {
            match models.item_look(id) {
                Some(_) if models.real(host, id, data, pos, pose, Display::Ground, light) => {}
                Some(look) => push(&mut batches, look.model, look.at(pos, pose, Display::Ground, light)),
                None => push_filter_box(&mut quads, pos, pose, id),
            }
        };

        let drawn = basin.drawn_fluids(partial);
        let total: f32 = drawn.iter().map(|f| f.1).sum();
        let empty = 1.0 - (total / 2000.0).clamp(0.0, 1.0);
        let surface = if total < 1.0 { 0.0 } else { 2.0 / 16.0 + 12.0 / 16.0 * (1.0 - empty * empty) };

        let stacks: Vec<_> = (0..SLOTS).filter_map(|s| basin.core.item(s)).collect();
        let [before, now] = basin.rotation;
        let bowl = Pose::IDENTITY
            .translate([0.5, 0.2, 0.5])
            .rotate(Axis::Y, before + (now - before) * partial);
        // `Vec3i.hashCode`
        let seed = pos[2].wrapping_mul(31).wrapping_add(pos[1]).wrapping_mul(31).wrapping_add(pos[0]);
        let mut random = JavaRandom::new(i64::from(seed));
        let ring = if stacks.len() == 1 { 0.0 } else { 0.125 };
        for (i, stack) in stacks.iter().enumerate() {
            let turn = 360.0 / stacks.len() as f32 * (stacks.len() - i) as f32;
            let mut pose = bowl;
            if surface > 0.0 {
                // The angle goes in as if it were radians, as in Create.
                pose = pose.translate([0.0, ((time / 12.0 + turn).sin() + 1.5) / 32.0, 0.0]);
            }
            let pose = pose
                .rotate(Axis::Y, turn)
                .translate([ring, (surface - 0.3).clamp(0.125, 0.6), 0.0])
                .rotate(Axis::Y, 35.0)
                .rotate(Axis::X, 65.0);
            for _ in 0..=stack.count / 8 {
                let by = [0; 3].map(|_| (random.next_float() - 0.5) * 2.0 / 16.0);
                item(&stack.key.id, stack.key.data.as_deref(), pose.translate(by));
            }
        }
        if let Some(side) = basin.facing {
            let out = side.vector().map(|v| v as f32);
            // A Basin beside the spout, not the one it pours into, as in Create.
            let beside = [pos[0] + side.vector()[0], pos[1], pos[2] + side.vector()[2]];
            for (id, ticks) in &basin.leaving {
                let progress = 1.0 - (f32::from(*ticks) - partial) / f32::from(OUTPUT_TIME);
                if progress > 0.35 && !storage.basins.contains_key(&beside) {
                    continue;
                }
                let far = 0.55 + progress * 0.5;
                let fall = (-(progress * progress * 2.0)).max(-0.55);
                let pose = Pose::IDENTITY
                    .translate([0.5 + out[0] * far, fall, 0.5 + out[2] * far])
                    .rotate(Axis::Y, crate::funnels::horizontal_angle(side))
                    .rotate(Axis::X, progress * 180.0);
                item(id, None, pose);
            }
        }
        if let Some(filter) = basin.filter.as_ref().filter(|_| away <= 100.0) {
            let id = filter.item_id.as_str();
            let look = models.item_look(id);
            for side in crate::tunnels::HORIZONTAL {
                let slot = slot_pose(slot(side));
                match look {
                    Some(look) => {
                        let light = sample_face_light(host, level, pos, side);
                        if let Some(copy) = filter_copy(host, models, &look, (id, filter.data.as_deref()), pos, slot, light) {
                            push(&mut batches, look.model, copy);
                        }
                    }
                    None => push_filter_box(&mut quads, pos, slot, id),
                }
            }
        }

        let mut from = 0.0;
        for (fluid, amount) in drawn {
            let (model, color) = match fluid {
                "minecraft:lava" => (models.fluid_lava, 0xFFFF_FFFF),
                "minecraft:milk" => (models.fluid_milk, 0xFFFF_FFFF),
                "create:chocolate" => (models.fluid_chocolate, 0xFFFF_FFFF),
                "create:honey" => (models.fluid_honey, 0xE8FF_FFFF),
                "create:tea" => (models.fluid_tea, 0xFFFF_FFFF),
                _ => (models.fluid_water, 0xD43F_76E4),
            };
            let share = (amount / total).clamp(0.0, 1.0);
            // The model fills the bowl from 2/16 to 14/16.
            let x = 2.0 / 16.0 * (1.0 - share) + 12.0 / 16.0 * from;
            from += share;
            let Some(model) = model else { continue };
            let bright = if fluid == "minecraft:lava" { LightCoords::FULL_BRIGHT } else { light };
            let at = [share, 0.0, 0.0, x, 0.0, surface - 2.0 / 16.0, 0.0, 2.0 / 16.0, 0.0, 0.0, 1.0, 0.0];
            let mut instance = make_instance(pos, at, bright);
            instance.color = color;
            push(&mut fluids, model, instance);
        }
    }
    for (model, instances) in batches.iter().chain(&fluids) {
        let _ = draw.draw_model_instances(*model, instances);
    }
    if let Some(mod_api::CrosshairTarget::Block { pos, hit, state, .. }) = crate::contraptions::crosshair(host) {
        let pos = [pos.x, pos.y, pos.z];
        let state = host.block_state_string(state).unwrap_or_default();
        if let Some(side) = Dir::from_vector(hit.face)
            && !host.is_key_down("key.keyboard.left.shift")
            && hits_slot(&state, pos, side, hit.point)
        {
            let filled = storage.basins.get(&pos).is_some_and(|b| b.filter.is_some());
            push_slot_corners(&mut quads, pos, slot_pose(slot(side)), filled);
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

fn submit_parts(draw: &mut dyn WorldDrawContext, model: Option<ModelRef>, instances: &[ModelInstance]) {
    if let Some(model) = model.filter(|_| !instances.is_empty()) {
        let _ = draw.draw_model_instances(model, instances);
    }
}

/// `PackagerRenderer` and `PackagerVisual`.
/// `LinkBulbRenderer` on Stock Links, and `WiFiParticle`.
pub fn draw_stock(
    host: &dyn ClientHost,
    models: &CreateModels,
    stock: &crate::stock_hooks::Stock,
    links: &HashMap<[i32; 3], crate::links::Bulb>,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::steam_hooks as steam;
    use crate::stock_hooks::Face;
    let shine = |draw: &mut dyn WorldDrawContext, pos: [i32; 3], [was, now]: [f32; 2], out: Dir, at: [f32; 3]| {
        let glow = was + (now - was) * partial;
        if glow < 0.125 {
            return;
        }
        let glow = (1.0 - 2.0 * (glow - 0.75).powi(2)).clamp(0.0, 1.0);
        let pose = Pose::IDENTITY
            .translate([0.5; 3])
            .rotate(Axis::Y, crate::funnels::horizontal_angle(out) + 180.0)
            .rotate(Axis::X, -steam::vertical_angle(out) - 90.0)
            .translate([-0.5; 3])
            .translate(at);
        let tube = make_instance(pos, pose.transform(), LightCoords::FULL_BRIGHT);
        submit_parts(draw, models.stock_parts[0], &[tube]);
        let color = ((200.0 * glow) as u32) << 24 | 0xFF_FFFF;
        submit_parts(draw, models.stock_parts[1], &[tube.with_color(color)]);
    };
    for (&pos, link) in &stock.links {
        let out = link.layout.connected();
        // `getBulbOffset`
        let angle = crate::funnels::horizontal_angle(link.layout.facing);
        let ([x, y, z], angle) = match link.layout.face {
            Face::Floor => ([5.0, 6.0, 11.0], angle),
            Face::Ceiling => ([5.0, 6.0, 11.0], -angle),
            Face::Wall => ([11.0, 6.0, 5.0], 0.0),
        };
        let (sin, cos) = angle.to_radians().sin_cos();
        let (dx, dz) = (x / 16.0 - 0.5, z / 16.0 - 0.5);
        let bulb = [0.5 + dx * cos + dz * sin, y / 16.0, 0.5 - dx * sin + dz * cos];
        shine(draw, pos, link.glow, out, bulb);
    }
    for (&pos, bulb) in links {
        // `getBulbOffset`
        let at = if matches!(bulb.facing, Dir::Up | Dir::Down) { [5.0, 7.0, 11.0] } else { [11.0, 7.0, 5.0] };
        shine(draw, pos, bulb.glow, bulb.facing, at.map(|v| v / 16.0));
    }
    let level = host.client_session().client_level();
    for wifi in &stock.wifi {
        let at = [wifi.at[0], wifi.at[1] + if wifi.down { -1.0 } else { 1.0 }, wifi.at[2]];
        let cell = at.map(|v| v.floor() as i32);
        let away = [view.camera[0] - at[0], view.camera[2] - at[2]];
        let yaw = away[0].atan2(away[1]).to_degrees() as f32;
        let pose = Pose::IDENTITY
            .translate(std::array::from_fn(|i| (at[i] - f64::from(cell[i])) as f32))
            .rotate(Axis::Y, yaw)
            .rotate(Axis::Z, if wifi.down { 180.0 } else { 0.0 })
            .translate([-0.5; 3]);
        let sheet = make_instance(cell, pose.transform(), sample_light(host, level, cell));
        submit_parts(draw, models.wifi.get(wifi.age).copied().flatten(), &[sheet]);
    }
    // `SoulParticle` turns with the camera, `SoulBaseParticle` lies flat. Both shine.
    for soul in crate::bells::souls() {
        let cell = soul.at.map(|v| v.floor() as i32);
        let pose = Pose::IDENTITY.translate(std::array::from_fn(|i| (soul.at[i] - f64::from(cell[i])) as f32));
        let pose = if soul.base {
            pose.rotate(Axis::X, 90.0)
        } else {
            let turn = facing_camera(soul.at, view) + if soul.mirror { 180.0 } else { 0.0 };
            pose.rotate(Axis::Y, turn)
        };
        let sheet = make_instance(cell, pose.translate([-0.5; 3]).transform(), LightCoords::FULL_BRIGHT);
        submit_parts(draw, soul.model(), &[sheet]);
    }
}

/// The models of Chain Conveyors, what hangs from them, and Frogports.
pub fn conveyor_model_ids() -> impl Iterator<Item = String> {
    let parts = ["wheel", "shaft", "guard", "chain_far"].map(|n| format!("chain_conveyor/{n}"));
    let pieces = (1..=16).flat_map(|k| ["bottom", "top"].map(|end| format!("chain_conveyor/chain_{end}_{k}")));
    let frogs = FROGPORT_PARTS.map(|n| format!("package_frogport/{n}"));
    let blocks = parts.into_iter().chain(pieces).chain(frogs).map(|n| format!("create:block/{n}"));
    blocks.chain(["12x12", "10x12", "10x8", "12x10"].map(|size| format!("create:item/package/rigging_{size}")))
}

/// The four panels, the two lights, then the pieces of connections: each kind, each way.
fn gauge_model_ids() -> impl Iterator<Item = String> {
    let parts = ["panel", "panel_with_bulb", "panel_restocker", "panel_restocker_with_bulb", "bulb_light", "bulb_red"];
    let ways = GAUGE_PATHS.into_iter().flat_map(|kind| {
        ["south", "west", "north", "east"].map(|way| format!("connections/{kind}_{way}"))
    });
    parts.map(str::to_owned).into_iter().chain(ways).map(|n| format!("create:block/factory_gauge/{n}"))
}

const GAUGE_PATHS: [&str; 5] = ["arrow", "line", "arrow_moving", "line_moving", "dotted"];

/// The edges of a box, as `Outliner.showAABB` draws them.
fn push_frame(quads: &mut Vec<WorldQuad>, frame: [f64; 6], width: f64, color: u32) {
    for axis in 0..3 {
        for corner in 0..4 {
            let (b, c) = ((axis + 1) % 3, (axis + 2) % 3);
            let mut from = [frame[0], frame[1], frame[2]];
            from[b] = frame[b + 3 * (corner & 1)];
            from[c] = frame[c + 3 * (corner >> 1)];
            let mut to = from;
            to[axis] = frame[axis + 3];
            push_beam(quads, from, to, width, 0xFF00_0000 | color);
        }
    }
}

/// `FactoryPanelModel`, `FactoryPanelRenderer`, the items of the gauges and their amounts.
#[allow(clippy::too_many_arguments)]
pub fn draw_gauges(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    gauges: &crate::gauge_hooks::Gauging,
    display_links: &HashMap<[i32; 3], crate::links::Bulb>,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::gauges::{self as core, At};
    let all = &gauges.all;
    if all.0.is_empty() {
        return;
    }
    let mut quads = Vec::new();
    for &(frame, color, width) in &gauges.client.frames {
        push_frame(&mut quads, frame, width, color);
    }
    let level = host.client_session().client_level();
    let mut parts: Vec<Vec<ModelInstance>> = vec![Vec::new(); models.gauge_parts.len()];
    let mut shine: [Vec<ModelInstance>; 2] = Default::default();
    // Whether each link listens.
    let links: HashMap<[i32; 3], bool> = {
        let linked = all.0.values().flat_map(|b| b.active()).flat_map(|(_, g)| g.links.keys());
        let known = crate::redstone::redstone();
        linked.filter_map(|p| Some((*p, known.links.get(p)?.receiver))).collect()
    };
    let inside = |b: &[f64; 6], at: [f64; 3]| {
        (0..3).all(|i| at[i] + 1.0 / 128.0 > b[i] && at[i] - 1.0 / 128.0 < b[i + 3])
    };
    let free = |at: [f64; 3]| {
        let cell = at.map(|v| v.floor() as i32);
        let local = std::array::from_fn(|i| at[i] - f64::from(cell[i]));
        match all.0.get(&cell) {
            Some(block) => !block.active().any(|(slot, _)| inside(&core::outline(block.layout, slot), local)),
            None => !host.block_collision(cell).iter().any(|b| inside(b, local)),
        }
    };
    let aimed = crate::gauge_hooks::aimed_block(host);
    for (&pos, block) in &all.0 {
        let away = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum::<f64>();
        if away > 256.0 * 256.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        let [x_rot, y_rot] = core::angles(block.layout);
        let base = Pose::IDENTITY
            .translate([0.5; 3])
            .rotate(Axis::Y, y_rot)
            .rotate(Axis::X, x_rot + 90.0)
            .rotate(Axis::Y, 180.0)
            .translate([-0.5; 3]);
        for (slot, gauge) in block.active() {
            let at = At { pos, slot };
            let [ox, oz] = slot.offset().map(|o| o as f32 * 0.5);
            let pose = base.translate([ox, 0.0, oz]);
            let panel = usize::from(gauge.count > 0) + 2 * usize::from(block.restocker);
            parts[panel].push(make_instance(pos, pose.transform(), light));
            if away > 64.0 * 64.0 {
                continue;
            }
            let glow = gauge.bulb[0] + (gauge.bulb[1] - gauge.bulb[0]) * partial;
            let missing = gauge.missing_address(block.restocker);
            if gauge.count > 0 {
                let red = usize::from(gauge.powered || missing);
                let lit = if glow > 0.125 { LightCoords::FULL_BRIGHT } else { light };
                parts[4 + red].push(make_instance(pos, pose.transform(), lit));
                if glow >= 0.125 {
                    let glow = (1.0 - 2.0 * (glow - 0.75).powi(2)).clamp(0.0, 1.0);
                    let color = ((200.0 * glow) as u32) << 24 | 0xFF_FFFF;
                    shine[red].push(make_instance(pos, pose.transform(), LightCoords::FULL_BRIGHT).with_color(color));
                }
            }

            // `renderPath`
            let mut way = |from: At, bend: i32, reversed: bool, kind: usize, (color, height): (u32, f32)| {
                let path = core::path(block.layout, from, at, bend, &free);
                let (mut cx, mut cz) = (0.0, 0.0);
                for (i, &d) in path.iter().enumerate() {
                    let step = d.vector().map(|v| v as f32 * 0.5);
                    if !reversed {
                        (cx, cz) = (cx + step[0], cz + step[2]);
                    }
                    let arrow = if reversed { i == path.len() - 1 } else { i == 0 };
                    // `get2DDataValue`
                    let index = |d: Dir| match d {
                        Dir::South => 0,
                        Dir::West => 1,
                        Dir::North => 2,
                        _ => 3,
                    };
                    let shown = index(if reversed { d } else { d.opposite() });
                    let up = (height + (index(d) % 2) as f32 * 0.125) / 512.0;
                    let pose = pose.translate([0.25 + cx, up, 0.25 + cz]);
                    let copy = make_instance(pos, pose.transform(), light).with_color(0xFF00_0000 | color);
                    parts[6 + 4 * (kind + usize::from(!arrow && kind != 4)) + shown].push(copy);
                    if reversed {
                        (cx, cz) = (cx + step[0], cz + step[2]);
                    }
                }
            };
            let moving = !(missing || gauge.waiting || gauge.satisfied || gauge.powered);
            let state = (gauge.satisfied, gauge.promised_satisfied, gauge.powered, gauge.waiting);
            for (from, connection) in &gauge.inputs {
                let look = core::ingredient_look(gauge.color(block.restocker), state, connection.success, glow);
                way(*from, connection.bend, false, if moving { 2 } else { 0 }, look);
            }
            for (link, (side, connection)) in &gauge.links {
                if display_links.contains_key(link) {
                    way(At { pos: *link, slot: *side }, connection.bend, true, 4, (0x3C9852, 0.0));
                    continue;
                }
                let Some(listens) = links.get(link) else { continue };
                let color = match (*listens, gauge.powered, gauge.count, gauge.satisfied) {
                    (true, true, ..) | (false, _, 1.., true) => 0xEF0000,
                    (false, _, 0, _) => 0x888898,
                    _ => 0x580101,
                };
                way(At { pos: *link, slot: *side }, connection.bend, !listens, 0, (color, 0.5));
            }

            // `FilteringRenderer`
            let centre = core::center(block.layout, slot).map(|v| v as f32);
            let slot_at = slot_pose(crate::funnels::Slot { centre, y_rot: y_rot + 180.0, x_rot: -x_rot });
            let item = gauge.filter.as_ref().and_then(|f| Some((f, names.get(&f.item())?)));
            if let Some((stack, id)) = item {
                match models.item_look(id) {
                    Some(look) => {
                        let copy = filter_copy(host, models, &look, (id, Some(stack)), pos, slot_at, light);
                        if let Some(copy) = copy {
                            let _ = draw.draw_model_instances(look.model, &[copy]);
                        }
                    }
                    None => push_filter_box(&mut quads, pos, slot_at, id),
                }
            }
            if let Some((_, hit)) = aimed.filter(|a| a.0 == pos) {
                if hit == Some(slot) {
                    push_slot_corners(&mut quads, pos, slot_at, gauge.filter.is_some());
                }
                let most = item.map_or(64, |(s, _)| host.max_stack_size(s.item()).unwrap_or(64));
                push_slot_label(host, pos, slot_at, gauge.filter.as_ref(), &gauge.label(most), &mut quads);
            }
        }
    }
    for (model, instances) in models.gauge_parts.iter().zip(&parts) {
        submit_parts(draw, *model, instances);
    }
    for (i, copies) in shine.iter().enumerate() {
        submit_parts(draw, models.gauge_parts.get(4 + i).copied().flatten(), copies);
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

const CLOTH_LOOKS: [&str; 19] = [
    "andesite", "black", "blue", "brass", "brown", "copper", "cyan", "gray", "green", "light_blue", "light_gray",
    "lime", "magenta", "orange", "pink", "purple", "red", "white", "yellow",
];
/// As in `cloths::corners`.
const CLOTH_CORNERS: [&str; 4] = ["south_west", "north_west", "north_east", "south_east"];

fn cloth_model_ids() -> impl Iterator<Item = String> {
    let corners = CLOTH_LOOKS.iter().flat_map(|look| CLOTH_CORNERS.map(|corner| format!("{look}_{corner}")));
    let tags = ["price_tag_side", "price_tag_top"].map(str::to_owned);
    corners.chain(tags).map(|n| format!("create:block/table_cloth/{n}"))
}

/// `TableClothRenderer`, the corners of `TableClothModel`, and the price of a shop.
pub fn draw_cloths(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    cloths: &crate::cloths::Cloths,
    view: &WorldRenderView,
    _partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::cloths as core;
    let level = host.client_session().client_level();
    let mut parts: HashMap<ModelRef, Vec<ModelInstance>> = HashMap::new();
    let mut quads = Vec::new();
    let priced = core::priced(host, cloths);
    for (&pos, cloth) in &cloths.all {
        let centre = pos.map(|v| f64::from(v) + 0.5);
        let away = (0..3).map(|i| (centre[i] - view.camera[i]).powi(2)).sum::<f64>();
        if away > 96.0 * 96.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        let hidden = |side: Dir| {
            let at = crate::tunnels::add(pos, side.vector());
            cloths.all.contains_key(&at) || core::is_face_full(&host.block_collision(at), side.opposite())
        };
        let look = cloth.id.trim_start_matches("create:").trim_end_matches("_table_cloth");
        for (corner, shown) in CLOTH_CORNERS.iter().zip(core::corners(hidden)) {
            let model = models.cloth_parts.get(&format!("create:block/table_cloth/{look}_{corner}"));
            if let Some(&model) = model.filter(|_| shown) {
                parts.entry(model).or_default().push(make_instance(pos, Pose::IDENTITY.transform(), light));
            }
        }
        if away > 64.0 * 64.0 || !cloth.has_contents() {
            continue;
        }
        let turn = 180.0 - core::y_rot(cloth.facing);
        let base = Pose::IDENTITY.translate([0.5; 3]).rotate(Axis::Y, turn).translate([-0.5; 3]);
        if cloth.is_shop() {
            let tag = if cloth.covered { "price_tag_top" } else { "price_tag_side" };
            if let Some(&model) = models.cloth_parts.get(&format!("create:block/table_cloth/{tag}")) {
                parts.entry(model).or_default().push(make_instance(pos, base.transform(), light));
            }
        }
        let shown: Vec<_> = cloth.shown().collect();
        for (i, stack) in shown.iter().enumerate() {
            let mut pose = base.translate([0.5, 3.0 / 16.0, 0.5]);
            if shown.len() > 1 {
                let around = i as f32 * 360.0 / shown.len() as f32 + 45.0;
                pose = pose
                    .rotate(Axis::Y, around)
                    .translate([0.0, if i % 2 == 0 { -0.005 } else { 0.0 }, 5.0 / 16.0])
                    .rotate(Axis::Y, -around);
            }
            let Some(id) = names.get(&stack.item()) else { continue };
            let Some(look) = models.item_look(id) else {
                let at = std::array::from_fn(|i| f64::from(pos[i]) + f64::from(pose.t[i]));
                push_mini_box(&mut quads, at, [0.14, 0.035, 0.10], item_color(id));
                continue;
            };
            // `DepotRenderer.renderItem`, always upright
            let pose = if look.flat() {
                pose.rotate(Axis::Y, 180.0 - turn)
                    .rotate(Axis::Y, facing_camera(centre, view))
                    .translate([0.0, 3.0 / 32.0, -1.0 / 16.0])
                    .scale(0.5)
            } else {
                pose.translate([0.0, 1.0 / 16.0, 0.0]).scale(0.755)
            };
            if !models.real(host, id, Some(stack), pos, pose, Display::Fixed, light) {
                parts.entry(look.model).or_default().push(look.at(pos, pose, Display::Fixed, light));
            }
        }
        if !cloth.is_shop() {
            continue;
        }
        // `FilteringRenderer`
        let slot_at = slot_pose(core::slot(cloth.facing, cloth.covered));
        if let Some((stack, id)) = cloth.price.as_ref().and_then(|p| Some((p, names.get(&p.item())?))) {
            match models.item_look(id) {
                Some(look) => {
                    if let Some(copy) = filter_copy(host, models, &look, (id, Some(stack)), pos, slot_at, light) {
                        parts.entry(look.model).or_default().push(copy);
                    }
                }
                None => push_filter_box(&mut quads, pos, slot_at, id),
            }
        }
        if let Some((_, hit)) = priced.filter(|p| p.0 == pos) {
            if hit {
                push_slot_corners(&mut quads, pos, slot_at, cloth.price.is_some());
            }
            let label = cloth.price.as_ref().map_or(String::new(), |_| cloth.amount.to_string());
            push_slot_label(host, pos, slot_at, cloth.price.as_ref(), &[(label, 0xEDEDED)], &mut quads);
        }
    }
    for (model, instances) in parts {
        let _ = draw.draw_model_instances(model, &instances);
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

const FROGPORT_PARTS: [&str; 4] = ["body", "head", "head_goggles", "tongue"];

/// `ChainConveyorRenderer`, and what the two chain handlers outline.
#[allow(clippy::too_many_arguments)]
pub fn draw_conveyors(
    host: &dyn ClientHost,
    models: &CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    world: &KineticWorld,
    chains: &crate::conveyor_hooks::Chains,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::chain_conveyor as core;
    if chains.all.is_empty() {
        return;
    }
    let level = host.client_session().client_level();
    let time = view.game_time.max(0) as f64 + f64::from(partial);
    let mut parts: [Vec<ModelInstance>; 4] = Default::default();
    let mut pieces: [Vec<Vec<ModelInstance>>; 2] = std::array::from_fn(|_| vec![Vec::new(); 16]);
    let mut boxes: HashMap<&str, Vec<ModelInstance>> = HashMap::new();
    let mut rigs: HashMap<&str, Vec<ModelInstance>> = HashMap::new();
    let mix = |swing: [core::Vec3; 2]| core::lerp(swing[0], swing[1], f64::from(partial));
    for (&pos, conveyor) in &chains.all {
        let away = core::length(core::minus(pos.map(f64::from), view.camera));
        if away > 256.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        let rpm = world.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        let middle = Pose::IDENTITY.translate([0.5; 3]);
        parts[0].push(make_instance(pos, Pose::IDENTITY.transform(), light));
        let turn = create_angle(time % 24000.0, rpm, rotation_offset(pos, Axis::Y, false));
        parts[1].push(make_instance(pos, middle.rotate(Axis::Y, turn).translate([-0.5; 3]).transform(), light));
        // How far the chain's texture has moved, in blocks.
        let slide = (time * f64::from(rpm.abs()) / 360.0 - 0.5).rem_euclid(1.0) as f32;

        for &c in &conveyor.connections {
            let stats = core::stats(pos, c, conveyor.reversed);
            let (yaw, pitch) = core::yaw_pitch(&stats);
            let (yaw, pitch) = (yaw as f32, pitch as f32);
            parts[2].push(make_instance(pos, middle.rotate(Axis::Y, yaw).translate([-0.5; 3]).transform(), light));
            let start = core::minus(stats.start, pos.map(f64::from)).map(|v| v as f32);
            let along = Pose::IDENTITY
                .translate(start)
                .rotate(Axis::Y, yaw)
                .rotate(Axis::X, 90.0 + pitch)
                .rotate(Axis::Y, 45.0);
            let half = core::add(pos, c.map(|v| v / 2)).map(f64::from);
            if core::length(core::minus(half, view.camera)) > 48.0 {
                let mut pose = along;
                for row in &mut pose.m {
                    row[1] *= stats.length;
                }
                parts[3].push(make_instance(pos, pose.translate([-0.5, 0.0, -0.5]).transform(), light));
                continue;
            }
            let end_light = sample_light(host, level, core::add(pos, c));
            // From the far end, where the texture's `slide` row is.
            let mut top = stats.length + slide;
            while top > 0.0 {
                let low = top - 1.0;
                let light = if low + 0.5 > stats.length / 2.0 { end_light } else { light };
                let piece = make_instance(pos, along.translate([-0.5, low, -0.5]).transform(), light);
                let pixels = |length: f32| ((length * 16.0).ceil() as usize).clamp(1, 16) - 1;
                if top > stats.length {
                    pieces[0][pixels(stats.length - low)].push(piece);
                } else {
                    pieces[1][pixels(top)].push(piece);
                }
                top = low;
            }
        }

        for package in conveyor.all() {
            let Some(swing) = &package.swing else { continue };
            let Some(id) = names.get(&package.item.payload.item()).map(String::as_str) else { continue };
            let Some(look) = models.item_look(id) else { continue };
            let (at, target) = (mix(swing.pos), mix(swing.target));
            let yaw = swing.yaw[0] + core::wrap_degrees(swing.yaw[1] - swing.yaw[0]) * partial;
            let dangle = core::minus(core::plus(target, [0.0, 0.5, 0.0]), at);
            let dangle = core::rotate_y(dangle, f64::from(-yaw));
            let lean = |v: f64| (v.atan2(dangle[1]).to_degrees() as f32 / 2.0).clamp(-25.0, 25.0);
            let cell = target.map(|v| v.floor() as i32);
            let light = sample_light(host, level, at.map(|v| v.floor() as i32));
            let pose = Pose::IDENTITY
                .translate(core::minus(target, cell.map(f64::from)).map(|v| v as f32))
                .translate([0.0, 10.0 / 16.0, 0.0])
                .rotate(Axis::Y, yaw)
                .rotate(Axis::Z, lean(-dangle[0]))
                .rotate(Axis::X, lean(dangle[2]));
            let size = models.rigging.iter().find(|(size, _)| id.ends_with(size)).map_or("12x10", |r| r.0);
            // `PackageStyle.riggingOffset`
            let hook = match size {
                "12x12" => 23.0,
                "10x12" => 22.0,
                "10x8" => 18.0,
                _ => 21.0,
            };
            let hang = |pose: Pose| {
                make_instance(cell, pose.translate([-0.5, -0.5 + (7.0 - hook) / 16.0, -0.5]).transform(), light)
            };
            rigs.entry(size).or_default().push(hang(if swing.flipped { pose.rotate(Axis::Y, 180.0) } else { pose }));
            if let Some((id, _)) = names.get(&package.item.payload.item()).map(|n| (n.as_str(), look)) {
                boxes.entry(id).or_default().push(hang(pose));
            }
        }
    }
    for (model, instances) in models.conveyor_parts.into_iter().zip(&parts) {
        submit_parts(draw, model, instances);
    }
    for (models, lists) in models.chain_pieces.iter().zip(&pieces) {
        for (model, instances) in models.iter().zip(lists) {
            submit_parts(draw, *model, instances);
        }
    }
    for (size, instances) in &rigs {
        let model = models.rigging.iter().find(|r| r.0 == *size).and_then(|r| r.1);
        submit_parts(draw, model, instances);
    }
    for (id, instances) in &boxes {
        submit_parts(draw, models.item_look(id).map(|l| l.model), instances);
    }

    let mut quads = Vec::new();
    let opaque = |color: u32| 0xFF00_0000 | color;
    // `highlightConveyor`
    for &(pos, color) in &chains.ui.shown {
        let floor = pos.map(|v| f64::from(v)).map(|v| v + 0.5);
        for y in [0.125, 0.875] {
            let corner = |i: usize| {
                let turned = core::rotate_y([0.0, 0.0, 1.25], 22.5 + i as f64 * 45.0);
                core::plus([floor[0], f64::from(pos[1]) + y, floor[2]], turned)
            };
            for i in 0..8 {
                push_beam(&mut quads, corner(i), corner(i + 1), 1.0 / 16.0, opaque(color));
            }
        }
    }
    if let Some((from, to, color)) = chains.ui.line {
        let (from, to) = (from.map(|v| f64::from(v) + 0.5), to.map(|v| f64::from(v) + 0.5));
        let diff = core::minus(from, to);
        let inward = core::scale(diff, 0.5 / core::length(diff));
        let side = [-diff[2], 0.0, diff[0]];
        let side = core::scale(side, 0.875 / core::length(side).max(1e-9));
        for sign in [1.0, -1.0] {
            let side = core::scale(side, sign);
            let ends = [core::plus(core::minus(from, inward), side), core::plus(core::plus(to, inward), side)];
            push_beam(&mut quads, ends[0], ends[1], 1.0 / 16.0, opaque(color));
        }
    }
    if let Some(aim) = &chains.ui.aim {
        if chains.ui.dot {
            push_mini_box(&mut quads, aim.point, [1.0 / 12.0; 3], 0xFFFF_FFFF);
        }
        // `drawCustomBlockSelection`: the box around the chain.
        if let (Some(c), Some(conveyor)) = (aim.connection, chains.all.get(&aim.conveyor)) {
            let stats = core::stats(aim.conveyor, c, conveyor.reversed);
            let (yaw, pitch) = core::yaw_pitch(&stats);
            let corner = |x: f64, y: f64, z: f64| {
                core::plus(stats.start, core::rotate_y(core::rotate_x([x, y, z], pitch), yaw))
            };
            let (r, far) = (0.175, f64::from(stats.length));
            let width = (aim.distance * 0.004).max(0.004);
            let ring = [(-r, -r), (r, -r), (r, r), (-r, r)];
            for i in 0..4 {
                let ((x, y), (u, v)) = (ring[i], ring[(i + 1) % 4]);
                push_beam(&mut quads, corner(x, y, 0.0), corner(x, y, far), width, 0x6600_0000);
                for z in [0.0, far] {
                    push_beam(&mut quads, corner(x, y, z), corner(u, v, z), width, 0x6600_0000);
                }
            }
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `FrogportVisual`, the address over a port that is looked at, and what a new one would connect to.
#[allow(clippy::too_many_arguments)]
pub fn draw_frogports(
    host: &dyn ClientHost,
    models: &CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    storage: &MachineStorage,
    chains: &crate::conveyor_hooks::Chains,
    client: &crate::frogport_hooks::Client,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::chain_conveyor as core;
    let mut quads = Vec::new();
    for &(at, color) in &client.points {
        push_mini_box(&mut quads, at, [0.1; 3], 0xFF00_0000 | color);
    }
    if let Some((pos, color)) = client.spot {
        let corner = |x: f64, z: f64| core::plus(pos.map(f64::from), [0.125 + 0.75 * x, 0.0, 0.125 + 0.75 * z]);
        let ring = [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)];
        for i in 0..4 {
            push_beam(&mut quads, ring[i], ring[(i + 1) % 4], 1.0 / 16.0, 0xFF00_0000 | color);
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }

    let level = host.client_session().client_level();
    let aimed = match host.crosshair_target() {
        Some(mod_api::CrosshairTarget::Block { pos, .. }) => Some([pos.x, pos.y, pos.z]),
        _ => None,
    };
    let mut parts: [Vec<ModelInstance>; 4] = Default::default();
    let mix = |[a, b]: [f32; 2]| a + (b - a) * partial;
    let bump = |v: f32| (1.0 - (v - 1.0).powi(4)).max(0.0);
    for (&pos, port) in &storage.frogports.0 {
        let middle = pos.map(|v| f64::from(v) + 0.5);
        if core::length(core::minus(middle, view.camera)) > 96.0 {
            continue;
        }
        if aimed == Some(pos) && !port.filter.trim().is_empty() {
            let at = core::plus(pos.map(f64::from), [0.5, 1.15, 0.5]);
            let text = mod_api::WorldText::new(at, port.filter.clone(), 0xFFFF_FFFF, mod_api::WorldDepth::Tested);
            let _ = draw.text(&text.background());
        }
        let light = sample_light(host, level, pos);
        let target = port.target.and_then(|t| crate::frogports::location(&chains.all, pos, &t));
        let deposits = port.moving.as_ref().is_some_and(|m| m.deposit);
        let mut yaw = port.yaw;
        let (mut head, mut tongue, mut reach) = (80.0f32, 0.0f32, 0.0f32);
        let mut diff = [0.0; 3];
        if let Some(target) = target {
            diff = core::minus(target, middle);
            yaw = diff[0].atan2(diff[2]).to_degrees() as f32 + 180.0;
            if !deposits {
                diff[1] -= 0.75;
            }
            tongue = diff[1].atan2(diff[0].hypot(diff[2]) + 3.0 / 16.0).to_degrees() as f32;
            reach = (core::length(diff) as f32).max(1.0);
            head = (tongue * 2.0).clamp(60.0, 100.0);
        }
        let lifted;
        if let Some(moving) = &port.moving {
            let p = mix(moving.progress);
            let (scale, away);
            if moving.deposit {
                away = (reach * ((p - 0.25) * 3.0).min(1.0)).max(reach * bump((p - 0.25) * 4.0));
                reach *= bump((p * 1.25 - 0.25) * 4.0);
                lifted = bump(p * 1.25 * 2.0);
                scale = 0.25 + p * 0.75;
            } else {
                reach *= (1.0 - p * 1.25).max(0.0).powi(5);
                lifted = 1.0 - (((p * 1.5).powi(2) - 0.5) * 2.0).clamp(0.0, 1.0);
                scale = (1.0 - p * 1.25).max(0.5);
                away = reach;
            }
            let gone = moving.deposit && moving.progress[1] > 0.7;
            let id = names.get(&moving.shown.payload.item()).map(String::as_str);
            if let Some(id) = id.filter(|_| !gone && scale >= 0.45) {
                let along = core::scale(diff, f64::from(away) / core::length(diff).max(1e-6)).map(|v| v as f32);
                let pose = Pose::IDENTITY
                    .translate([0.0, 3.0 / 16.0, 0.0])
                    .translate([along[0], along[1] - if moving.deposit { 0.75 } else { 0.0 }, along[2]])
                    .translate([0.5; 3])
                    .scale(scale)
                    .translate([-0.5; 3]);
                let instance = [make_instance(pos, pose.transform(), light)];
                submit_parts(draw, models.item_look(id).map(|l| l.model), &instance);
                if moving.deposit {
                    let rig = models.rigging.iter().find(|(size, _)| id.ends_with(size)).or(models.rigging.last());
                    submit_parts(draw, rig.and_then(|r| r.1), &instance);
                }
            }
        } else {
            reach = 0.0;
            let soon = mix(port.anticipation);
            lifted = if soon > 0.0 { bump(soon * 1.25 * 2.0) } else { 0.0 };
        }
        let mouth = mix(port.mouth);
        let head = (head * lifted).max(mouth * 60.0);
        let reach = reach.max(mouth * 0.25);

        let body = Pose::IDENTITY.translate([0.5; 3]).rotate(Axis::Y, yaw).translate([-0.5; 3]);
        let hinge = [8.0 / 16.0, 10.0 / 16.0, 11.0 / 16.0];
        let from = hinge.map(|v| -v);
        parts[0].push(make_instance(pos, body.transform(), light));
        let skull = body.translate(hinge).rotate(Axis::X, head).translate(from);
        parts[1 + usize::from(port.goggles)].push(make_instance(pos, skull.transform(), light));
        let mut long = body.translate(hinge).rotate(Axis::X, tongue);
        for row in &mut long.m {
            row[2] *= reach / (7.0 / 16.0);
        }
        parts[3].push(make_instance(pos, long.translate(from).transform(), light));
    }
    for (model, instances) in models.frogport_parts.into_iter().zip(&parts) {
        submit_parts(draw, model, instances);
    }
}

/// A line of any direction, as a thin square beam.
fn push_beam(quads: &mut Vec<WorldQuad>, from: [f64; 3], to: [f64; 3], width: f64, color: u32) {
    use crate::chain_conveyor::{length, minus, plus, scale};
    let along = minus(to, from);
    let along = scale(along, 1.0 / length(along).max(1e-9));
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
    };
    let up = if along[1].abs() > 0.99 { [1.0, 0.0, 0.0] } else { [0.0, 1.0, 0.0] };
    let side = cross(along, up);
    let side = scale(side, width / 2.0 / length(side));
    let over = cross(side, along);
    let (from, to) = (minus(from, scale(along, width / 2.0)), plus(to, scale(along, width / 2.0)));
    let ring = [plus(side, over), minus(over, side), scale(plus(side, over), -1.0), minus(side, over)];
    for i in 0..4 {
        let (a, b) = (ring[i], ring[(i + 1) % 4]);
        push_double_sided_quad(quads, [plus(from, a), plus(to, a), plus(to, b), plus(from, b)], color);
    }
}

pub fn draw_packagers(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut parts: [Vec<ModelInstance>; 4] = Default::default();
    for (&pos, packager) in &storage.packagers {
        let away: f64 = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        if away > 96.0 * 96.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        // Everything faces the inventory.
        let facing = packager.facing.opposite();
        let toward = |by: f32| facing.vector().map(|v| v as f32 * by);
        let middle = Pose::IDENTITY.translate([0.5; 3]);
        let pitch = match facing {
            Dir::Up => -90.0,
            Dir::Down => 90.0,
            _ => 0.0,
        };
        let hatch = middle
            .translate(toward(0.49999))
            .rotate(Axis::Y, crate::funnels::horizontal_angle(facing))
            .rotate(Axis::X, pitch)
            .translate([-0.5; 3]);
        parts[1 + usize::from(packager.open())].push(make_instance(pos, hatch.transform(), light));
        // `Direction.toYRot`
        let turn = match facing {
            Dir::South => 0.0,
            Dir::West => 90.0,
            Dir::North => 180.0,
            _ => 270.0,
        };
        let tray = middle.translate(toward(packager.tray(partial))).rotate(Axis::Y, turn);
        parts[if packager.merges { 3 } else { 0 }].push(make_instance(pos, tray.translate([-0.5; 3]).transform(), light));
        if let Some(look) =
            packager.shown().and_then(|s| names.get(&s.payload.item())).and_then(|id| models.item_look(id))
        {
            let at = tray.translate([0.0, 2.0 / 16.0, 0.0]).scale(1.49);
            let _ = draw.draw_model_instances(look.model, &[look.at(pos, at, Display::Fixed, light)]);
        }
    }
    for (model, instances) in models.packager_parts.into_iter().zip(&parts) {
        submit_parts(draw, model, instances);
    }
}

/// `MechanicalCrafterRenderer`, and `EdgeInteractionRenderer` while a wrench aims at an edge.
#[allow(clippy::too_many_arguments)]
pub fn draw_crafters(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    world: &KineticWorld,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::engine::crafter::{Phase, Pointing, belt_u_offset, countdown_speed, craft_pose};
    let level = host.client_session().client_level();
    let mut quads = Vec::new();
    let mut parts: [Vec<ModelInstance>; 7] = Default::default();
    let mut batches: HashMap<&str, Vec<ModelInstance>> = HashMap::new();
    for (pos, crafter) in storage.crafters.iter() {
        let away: f64 = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        if away > 96.0 * 96.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        let rpm = world.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        let (facing, pointing) = (crafter.layout.facing, crafter.layout.pointing);
        let phase = crafter.cycle.phase;
        let turn = crate::funnels::horizontal_angle(facing);
        // `renderAndTransform`
        let x_rot = match pointing {
            Pointing::Up => 0.0,
            Pointing::Right => 90.0,
            Pointing::Down => 180.0,
            Pointing::Left => 270.0,
        };
        let part = Pose::IDENTITY
            .translate([0.5; 3])
            .rotate(Axis::Y, turn + 90.0)
            .rotate(Axis::X, x_rot)
            .translate([-0.5; 3]);
        let part = make_instance(pos, part.transform(), light);
        if (crafter.covered || phase != Phase::Idle) && !matches!(phase, Phase::Crafting | Phase::Inserting) {
            parts[0].push(part);
        }
        if storage.crafters.shows_belt(pos) {
            let shift = belt_u_offset(phase, rpm, view.game_time.max(0) as u64).unwrap_or(0.0);
            parts[2].push(part);
            parts[3 + (shift * 4.0) as usize].push(part);
        } else {
            parts[1].push(part);
        }

        for (side, face, tile) in storage.crafters.connected_faces(pos) {
            let i = CRAFTER_SIDES.iter().position(|s| s.0 == side).unwrap_or(0);
            let Some(Some(model)) = models.crafter_casings.get(i).and_then(|t| t.get(tile)) else { continue };
            let turned = Pose::IDENTITY
                .translate([0.5; 3])
                .rotate(Axis::Y, turn + 180.0)
                .translate([-0.5; 3]);
            let v = face.vector();
            let light = sample_light(host, level, std::array::from_fn(|k| pos[k] + v[k]));
            let _ = draw.draw_model_instances(*model, &[make_instance(pos, turned.transform(), light)]);
        }

        // `renderItems`
        if away > 64.0 * 64.0 {
            continue;
        }
        let remaining = crafter.cycle.countdown as f32 - countdown_speed(rpm) as f32 * partial;
        let out = facing.vector();
        let to = crafter.layout.target_direction().vector();
        let along = match phase {
            Phase::Exporting => ((1000.0 - remaining) / 1000.0).clamp(0.0, 1.0) * 0.75,
            _ => 0.0,
        };
        let base = Pose::IDENTITY
            .translate(std::array::from_fn(|i| 0.5 + out[i] as f32 * 0.58 + to[i] as f32 * along))
            .scale(0.5)
            .rotate(Axis::Y, turn);
        let mut items = Vec::new();
        let made = crafter.cycle.countdown < 1000;
        if phase == Phase::Idle {
            items.extend(crafter.slot.as_ref().map(|s| {
                (s, base.translate([0.0, 0.0, -1.0 / 256.0]).rotate(Axis::Y, 180.0))
            }));
        } else {
            let craft = craft_pose(remaining);
            let (mut pose, mut spacing, mut shown) = (base, 0.5, &crafter.grid);
            if phase == Phase::Crafting {
                shown = &crafter.before;
                let span = |pick: fn(&(i32, i32)) -> i32| {
                    let at = shown.grid.keys().map(pick);
                    // `GroupedItems.calcStats` always counts the crafter's own cell.
                    let (low, high) = (at.clone().min().unwrap_or(0).min(0), at.max().unwrap_or(0).max(0));
                    -(low + high) as f32 / 2.0
                };
                let middle = [span(|c| c.0), span(|c| c.1)].map(|v| v * craft.center * 0.5);
                pose = pose.scale(craft.input_scale).translate([middle[0], middle[1], 0.0]);
                spacing = craft.spacing;
            }
            let only_first = phase == Phase::Inserting || phase == Phase::Crafting && made;
            let offset = match (phase, pointing) {
                (Phase::Exporting, Pointing::Up) => -1,
                (Phase::Exporting, Pointing::Left) => 2,
                (Phase::Exporting, Pointing::Right) => -2,
                (Phase::Exporting, Pointing::Down) => 1,
                _ => 0,
            };
            let hidden = phase == Phase::Crafting && craft.input_scale <= 0.0;
            for (&(x, y), item) in shown.grid.iter().filter(|_| !hidden) {
                let Some(item) = item.as_ref().filter(|_| !only_first || (x, y) == (0, 0)) else { continue };
                let at = pose
                    .translate([x as f32 * spacing, y as f32 * spacing, 0.0])
                    .rotate(Axis::Y, 180.0)
                    .translate([0.0, 0.0, (x + y * 3 + offset * 9) as f32 / 1024.0]);
                items.push((item, at));
            }
            if phase == Phase::Crafting
                && craft.result_scale > 0.0
                && let Some(Some(item)) = crafter.grid.grid.get(&(0, 0))
            {
                let at = base
                    .rotate(Axis::Z, craft.result_angle)
                    .scale(craft.result_scale)
                    .rotate(Axis::Y, 180.0);
                items.push((item, at));
            }
        }
        for (item, pose) in items {
            let Some(id) = names.get(&item.item()) else { continue };
            let Some(look) = models.item_look(id) else {
                push_mini_box(
                    &mut quads,
                    std::array::from_fn(|i| f64::from(pos[i]) + f64::from(pose.t[i])),
                    [0.12; 3],
                    item_color(id),
                );
                continue;
            };
            if !models.real(host, id, Some(item), pos, pose, Display::Fixed, light) {
                batches.entry(id).or_default().push(look.at(pos, pose, Display::Fixed, light));
            }
        }
    }
    submit_parts(draw, models.crafter_lid, &parts[0]);
    submit_parts(draw, models.crafter_arrow, &parts[1]);
    submit_parts(draw, models.crafter_belt_frame, &parts[2]);
    for (belt, instances) in models.crafter_belts.into_iter().zip(&parts[3..]) {
        submit_parts(draw, belt, instances);
    }
    for (id, instances) in batches {
        submit_parts(draw, models.item_look(id).map(|l| l.model), &instances);
    }
    let held = host.local_held_stack(mod_api::Hand::Main).and_then(|s| names.get(&s.item()));
    if let Some(edge) =
        crate::crafter_hooks::aimed_edge(host, &storage.crafters, held.map(String::as_str))
    {
        push_slot_corners(&mut quads, edge.pos, slot_pose(edge.slot), true);
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `ArmRenderer`, the mode slot (`ScrollValueRenderer`) and the outlines of
/// `ArmInteractionPointHandler`.
#[allow(clippy::too_many_arguments)]
pub fn draw_arms(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    world: &KineticWorld,
    storage: &MachineStorage,
    selection: &crate::arm_hooks::Selection,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::engine::mechanical_arm::{Phase, dance, rainbow};
    let level = host.client_session().client_level();
    let time = view.game_time.max(0) as f32 % 24000.0 + partial;
    let mut quads = Vec::new();
    let mut parts: [Vec<ModelInstance>; 8] = Default::default();
    let mut batches: HashMap<&str, Vec<ModelInstance>> = HashMap::new();
    for (&pos, arm) in &storage.arms {
        let away: f64 = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        if away > 96.0 * 96.0 {
            continue;
        }
        let light = sample_light(host, level, pos);
        let rpm = world.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        let middle = Pose::IDENTITY.translate([0.5; 3]);
        let turn = create_angle(f64::from(time), rpm, rotation_offset(pos, Axis::Y, false));
        let cog = middle.rotate(Axis::Y, turn).translate([-0.5; 3]);
        parts[0].push(make_instance(pos, cog.transform(), light));

        let rave = arm.phase == Phase::Dancing && rpm != 0.0;
        let (angles, color) = if rave {
            let own = pos[0].wrapping_mul(31).wrapping_add(pos[2]).rem_euclid(64);
            (dance(time + own as f32), rainbow(view.game_time.wrapping_mul(100)))
        } else {
            (arm.motion.at(partial), 0xFFFF_FFFF)
        };
        let held = arm.held.as_ref().and_then(|s| names.get(&s.payload.item()));
        let block_item = held.and_then(|id| models.item_look(id)).is_some_and(|l| !l.flat());

        let mut pose = middle;
        if arm.ceiling {
            pose = pose.rotate(Axis::X, 180.0);
        }
        pose = pose.translate([0.0, 4.0 / 16.0, 0.0]).rotate(Axis::Y, angles.base);
        parts[1].push(make_instance(pos, pose.transform(), light));
        pose = pose.translate([0.0, 2.0 / 16.0, 0.0]).rotate(Axis::X, angles.lower);
        parts[2].push(make_instance(pos, pose.transform(), light).with_color(color));
        pose = pose.translate([0.0, 0.0, -14.0 / 16.0]).rotate(Axis::X, angles.upper - 180.0);
        parts[3].push(make_instance(pos, pose.transform(), light).with_color(color));
        pose = pose.translate([0.0, 0.0, -15.0 / 16.0]).rotate(Axis::X, angles.head - 45.0);
        let upright = arm.ceiling && arm.goggles;
        let claw = if upright { pose.rotate(Axis::Z, 180.0) } else { pose };
        parts[if arm.goggles { 5 } else { 4 }].push(make_instance(pos, claw.transform(), light));
        let open = match (held.is_some(), block_item) {
            (true, true) => 3.0 / 16.0,
            (true, false) => 5.0 / 64.0,
            _ => 1.0 / 16.0,
        };
        for (part, flip) in [(7, 1.0), (6, -1.0)] {
            let grip = pose.translate([0.0, -flip * open, -6.0 / 16.0]);
            parts[part].push(make_instance(pos, grip.transform(), light));
        }

        let Some(id) = held else { continue };
        let at = pose
            .rotate(Axis::X, 90.0)
            .translate([0.0, if block_item { -9.0 / 16.0 } else { -10.0 / 16.0 }, 0.0])
            .scale(if block_item { 0.5 } else { 0.625 });
        let stack = arm.held.as_ref().map(|s| &s.payload);
        match models.item_look(id) {
            Some(_) if models.real(host, id, stack, pos, at, Display::Fixed, light) => {}
            Some(look) => batches.entry(id).or_default().push(look.at(pos, at, Display::Fixed, light)),
            None => push_mini_box(
                &mut quads,
                std::array::from_fn(|i| f64::from(pos[i]) + f64::from(at.t[i])),
                [0.12; 3],
                item_color(id),
            ),
        }
    }
    for (model, instances) in models.arm_parts.into_iter().zip(&parts) {
        submit_parts(draw, model, instances);
    }
    for (id, instances) in batches {
        submit_parts(draw, models.item_look(id).map(|l| l.model), &instances);
    }

    if !host.is_key_down("key.keyboard.left.shift")
        && let Some((pos, ceiling, side)) = crate::arm_hooks::aimed_slot(host)
        && let Some(arm) = storage.arms.get(&pos)
    {
        let slot = slot_pose(crate::arm_hooks::mode_slot(ceiling, side));
        if let Some(model) = models.arm_modes[arm.mode as usize] {
            let pose = slot.translate([-0.25, -0.25, -5.0 / 64.0]).scale(0.5);
            let icon = make_instance(pos, pose.transform(), LightCoords::FULL_BRIGHT);
            let _ = draw.draw_model_instances(model, &[icon]);
        }
        push_slot_corners(&mut quads, pos, slot.translate([0.0, 0.0, -0.01]), true);
    }

    // The points of the arm in hand, or of the one a wrench is aimed at.
    let aimed = || {
        let held = host.local_held_stack(mod_api::Hand::Main)?;
        let mod_api::CrosshairTarget::Block { pos, .. } = crate::contraptions::crosshair(host)? else { return None };
        let arm = storage.arms.get(&[pos.x, pos.y, pos.z])?;
        (names.get(&held.item())? == crate::crafter_hooks::WRENCH).then_some(arm)
    };
    let points: Vec<_> = match aimed() {
        Some(arm) => arm.inputs.iter().chain(&arm.outputs).collect(),
        None if selection.holding => selection.points.iter().collect(),
        None => Vec::new(),
    };
    for point in points {
        let shape = level
            .and_then(|l| l.block_state(host, point.pos).map(|b| (l, b)))
            .and_then(|(l, b)| l.block_shape(host, b, point.pos, mod_api::BlockShapeKind::Outline))
            .filter(|boxes| !boxes.is_empty())
            .unwrap_or_else(|| vec![[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]);
        let edge = |i: usize, pick: fn(f64, f64) -> f64| shape.iter().map(|b| b[i]).reduce(pick).unwrap_or(0.0);
        let low: [f64; 3] = std::array::from_fn(|i| f64::from(point.pos[i]) + edge(i, f64::min));
        let high: [f64; 3] = std::array::from_fn(|i| f64::from(point.pos[i]) + edge(i + 3, f64::max));
        push_outline(&mut quads, low, high, crate::arm_hooks::point_color(point));
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `LevelRenderer.getLightCoords`, as block entities take it.
pub fn packed_light(host: &dyn ClientHost, level: Option<LevelRef>, pos: [i32; 3]) -> u32 {
    let light = sample_light(host, level, pos);
    16 * u32::from(light.sky) | 16 * u32::from(light.block) << 8
}

/// `SteamEngineRenderer`, `FluidTankRenderer.renderAsBoiler`, `SteamJetParticle` and the slot of an
/// engine's direction.
#[allow(clippy::too_many_arguments)]
pub fn draw_steam(
    host: &dyn ClientHost,
    models: &CreateModels,
    world: &KineticWorld,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::steam_hooks as steam;
    let level = host.client_session().client_level();
    let time = view.game_time as f64 + f64::from(view.partial_tick);
    let near = |pos: [i32; 3]| {
        (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum::<f64>() < 128.0 * 128.0
    };
    let mut parts: [Vec<ModelInstance>; 5] = Default::default();
    for (&pos, engine) in storage.steam.engines.iter().filter(|(p, _)| near(**p)) {
        let at = steam::shaft_pos(pos, engine.out);
        let Some(shaft) = world.nodes.get(&at).filter(|r| r.block_id == steam::POWERED) else { continue };
        let Some(angle) = steam::crank_angle(time, shaft.rpm, at, shaft.axis, engine.out) else { continue };
        let (piston, tilt) = crate::engine::boiler::crank(angle.to_radians());
        let roll = if engine.out.axis() == Axis::Y { shaft.axis == Axis::Z } else { shaft.axis == Axis::Y };
        let base = Pose::IDENTITY
            .translate([0.5; 3])
            .rotate(Axis::Y, crate::funnels::horizontal_angle(engine.out))
            .rotate(Axis::X, steam::vertical_angle(engine.out) + 90.0)
            .rotate(Axis::Y, if roll { -90.0 } else { 0.0 })
            .translate([-0.5; 3]);
        let light = sample_light(host, level, pos);
        let head = base.translate([0.0, piston + 1.25, 0.0]);
        let rod = head
            .translate([0.0, 1.25, 0.5])
            .rotate(Axis::X, tilt.to_degrees())
            .translate([0.0, -0.25, -0.5]);
        let crank = base
            .translate([0.5, 2.5, 0.5])
            .rotate(Axis::X, -(angle + 90.0))
            .translate([-0.5; 3]);
        for (list, pose) in parts.iter_mut().zip([head, rod, crank]) {
            list.push(make_instance(pos, pose.transform(), light));
        }
    }
    for (&pos, dial) in storage.steam.dials.iter().filter(|(p, _)| near(**p)) {
        let Some((_, tank)) = storage.tanks.tank(pos) else { continue };
        let half = tank.width as f32 / 2.0;
        let light = sample_light(host, level, pos);
        // `-d.toYRot() - 90` for the south, west, north and east.
        for (turn, _) in [-90.0, -180.0, -270.0, -360.0].into_iter().zip(dial.hidden).filter(|(_, h)| !h) {
            let gauge = Pose::IDENTITY
                .translate([half, 0.5, half])
                .rotate(Axis::Y, turn)
                .translate([half - 0.875, -0.5, -0.5]);
            let needle = gauge
                .translate([0.0, 0.375, 0.5])
                .rotate(Axis::X, -145.0 * dial.at(partial) + 90.0)
                .translate([0.0, -0.375, -0.5]);
            parts[3].push(make_instance(pos, gauge.transform(), light));
            parts[4].push(make_instance(pos, needle.transform(), light));
        }
    }
    for (model, instances) in models.steam_parts.into_iter().zip(&parts) {
        submit_parts(draw, model, instances);
    }
    let mut mouths: [Vec<ModelInstance>; 3] = Default::default();
    for (&pos, whistle) in storage.steam.whistles.iter().filter(|(p, _)| near(**p)) {
        let pose = Pose::IDENTITY
            .translate([0.5; 3])
            .rotate(Axis::Y, crate::funnels::horizontal_angle(whistle.layout.facing))
            .translate([-0.5, -0.5 + whistle.lift(time, partial), -0.5]);
        mouths[whistle.layout.size].push(make_instance(pos, pose.transform(), sample_light(host, level, pos)));
    }
    for (model, instances) in models.whistle_mouths.into_iter().zip(&mouths) {
        submit_parts(draw, model, instances);
    }
    for jet in &storage.steam.jets {
        let cell = jet.at.map(|v| v.floor() as i32);
        if !near(cell) {
            continue;
        }
        let pose = Pose::IDENTITY
            .translate(std::array::from_fn(|i| (jet.at[i] - f64::from(cell[i])) as f32))
            .rotate(Axis::Y, jet.yaw)
            .rotate(Axis::X, jet.pitch)
            .rotate(Axis::Y, jet.roll * 2.0)
            .translate([-0.5, 0.0, -0.5]);
        let sheet = make_instance(cell, pose.transform(), sample_light(host, level, cell));
        submit_parts(draw, models.steam_jets.get(jet.frame()).copied().flatten(), &[sheet]);
    }

    if host.current_screen().is_some() || host.is_key_down("key.keyboard.left.shift") {
        return;
    }
    if let Some((pos, out, facing, side)) = steam::aimed_slot(host)
        && steam::slot_active(&storage.steam, world, pos)
        && let (Some(engine), Some((middle, [y, x, roll]))) =
            (storage.steam.engines.get(&pos), steam::slot(out, facing, side))
    {
        let slot = Pose::IDENTITY
            .translate(middle)
            .rotate(Axis::Y, y)
            .rotate(Axis::X, x)
            .rotate(Axis::Y, roll)
            .scale(0.5);
        let icon = slot.translate([-0.25, -0.25, -5.0 / 64.0]).scale(0.5);
        let icon = make_instance(pos, icon.transform(), LightCoords::FULL_BRIGHT);
        submit_parts(draw, models.rotation_modes[usize::from(engine.ccw)], &[icon]);
        let mut quads = Vec::new();
        push_slot_corners(&mut quads, pos, slot.translate([0.0, 0.0, -0.01]), true);
        let _ = draw.quads(&quads);
    }
}

/// `BearingRenderer`'s top, the direction slot, and where a sail in hand would go. The
/// turning blocks are drawn by the bearing's block entity.
pub fn draw_windmills(
    host: &dyn ClientHost,
    models: &CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut tops = [Vec::new(), Vec::new()];
    for (&pos, bearing) in &storage.windmills {
        let away: f64 = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        if away > 256.0 * 256.0 {
            continue;
        }
        let light = sample_face_light(host, level, pos, bearing.facing);
        let mut pose = Pose::IDENTITY
            .translate([0.5; 3])
            .rotate(bearing.facing.axis(), bearing.angle(partial));
        if bearing.facing.axis() != Axis::Y {
            pose = pose.rotate(Axis::Y, crate::funnels::horizontal_angle(bearing.facing.opposite()));
        }
        let tilt = match bearing.facing {
            Dir::Up => 0.0,
            Dir::Down => -180.0,
            _ => -90.0,
        };
        pose = pose.rotate(Axis::X, tilt).translate([-0.5; 3]);
        tops[usize::from(bearing.kind() != crate::windmills::Kind::Windmill)].push(make_instance(pos, pose.transform(), light));
    }
    submit_parts(draw, models.wooden_top, &tops[0]);
    submit_parts(draw, models.bearing_top, &tops[1]);

    if host.current_screen().is_some() || host.is_key_down("key.keyboard.left.shift") {
        return;
    }
    if let Some((pos, facing, side)) = crate::windmills::aimed_slot(host)
        && let (Some(bearing), Some(slot)) = (storage.windmills.get(&pos), crate::windmills::slot(facing, side))
    {
        let slot = slot_pose(slot);
        let icon = slot.translate([-0.25, -0.25, -5.0 / 64.0]).scale(0.5);
        let icon = make_instance(pos, icon.transform(), LightCoords::FULL_BRIGHT);
        let setting = bearing.setting() as usize;
        let model = match bearing.kind() {
            crate::windmills::Kind::Mechanical => models.movement_modes[setting],
            crate::windmills::Kind::Clockwork => models.clock_hands[setting],
            crate::windmills::Kind::Windmill => models.rotation_modes[setting],
        };
        submit_parts(draw, model, &[icon]);
        let mut quads = Vec::new();
        push_slot_corners(&mut quads, pos, slot.translate([0.0, 0.0, -0.01]), true);
        let _ = draw.quads(&quads);
    }

    let held = host.local_held_stack(mod_api::Hand::Main).and_then(|s| names.get(&s.item()));
    let model = match held.map(String::as_str) {
        Some(crate::engine::sail::FRAME) => models.sails[0],
        Some(crate::engine::sail::WHITE) => models.sails[1],
        _ => return,
    };
    let Some(mod_api::CrosshairTarget::Block { pos, hit, state, .. }) = crate::contraptions::crosshair(host) else {
        return;
    };
    let next = host.block_state_string(state).zip(level).and_then(|(text, level)| {
        crate::windmills::next_sail(host, level, &text, [pos.x, pos.y, pos.z], hit.point)
    });
    if let Some((at, facing)) = next {
        let transform = affine_centered(orient_y(facing), [0.0; 3]);
        let ghost = make_instance(at, transform, LightCoords::FULL_BRIGHT).with_color(0x82FF_C860);
        submit_parts(draw, model, &[ghost]);
    }
}

/// Where the next extension pole or gantry shaft would go, after the one it goes on.
pub fn draw_pole_ghost(models: &CreateModels, pos: [i32; 3], like: &str, draw: &mut dyn WorldDrawContext) {
    let Some(facing) = crate::contraptions::facing_of(like) else { return };
    let model = match crate::gantries::of_state(like) {
        Some(crate::gantries::Kind::Shaft { facing, powered, .. }) => {
            let single = crate::gantries::single_model(facing, powered);
            models.gantry_shafts.get(single).copied().flatten()
        }
        _ => models.piston_pole,
    };
    let transform = affine_centered(orient_y(facing), [0.0; 3]);
    let ghost = make_instance(pos, transform, LightCoords::FULL_BRIGHT).with_color(0x82FF_C860);
    submit_parts(draw, model, &[ghost]);
}

/// `AbstractPulleyRenderer`, and the movement mode of a piston or pulley.
pub fn draw_actuators(
    host: &dyn ClientHost,
    models: &CreateModels,
    storage: &MachineStorage,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut coils: Vec<Vec<ModelInstance>> = vec![Vec::new(); models.rope_coils.len()];
    let mut parts: [Vec<ModelInstance>; 4] = Default::default();
    for (&pos, actuator) in &storage.actuators {
        let crate::actuators::Kind::Pulley { axis } = actuator.kind else { continue };
        let away: f64 = [0, 2].map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).iter().sum();
        if away > 256.0 * 256.0 {
            continue;
        }
        // One that is only held to the structure of another goes with it.
        let pulling = actuator.parent.and_then(|p| storage.actuators.get(&p)).unwrap_or(actuator);
        let offset = pulling.offset(partial);
        let running = actuator.draws_rope();
        let turned = (offset / 2.0 + 3.0 / 16.0) * -2.0;
        let frame = if offset == 0.0 { 0 } else { 1 + ((turned - turned.floor()) * COIL_FRAMES as f32) as usize % COIL_FRAMES };
        let yaw = crate::funnels::horizontal_angle(if axis == Axis::X { Dir::East } else { Dir::South });
        let coil = Pose::IDENTITY.translate([0.5; 3]).rotate(Axis::Y, yaw).translate([-0.5; 3]);
        if let Some(list) = coils.get_mut(frame) {
            list.push(make_instance(pos, coil.transform(), sample_light(host, level, pos)));
        }
        let mut hang = |part: usize, down: f32| {
            let light = sample_light(host, level, [pos[0], pos[1] - down as i32, pos[2]]);
            parts[part].push(make_instance(pos, Pose::IDENTITY.translate([0.0, -down, 0.0]).transform(), light));
        };
        if running || offset == 0.0 {
            hang(usize::from(offset > 0.25), offset);
        }
        let over = offset % 1.0;
        if offset > 0.75 && !(0.25..=0.75).contains(&over) {
            hang(2, if over > 0.75 { over - 1.0 } else { over });
        }
        if running {
            let mut below = 0.0;
            while below < offset - 1.25 {
                hang(3, offset - below - 1.0);
                below += 1.0;
            }
        }
    }
    for (model, list) in models.rope_coils.iter().zip(&coils) {
        submit_parts(draw, *model, list);
    }
    for (model, list) in models.rope_parts.iter().zip(&parts) {
        submit_parts(draw, *model, list);
    }

    if host.current_screen().is_some() || host.is_key_down("key.keyboard.left.shift") {
        return;
    }
    if let Some((pos, slot)) = crate::actuators::aimed_slot(host)
        && let Some(actuator) = storage.actuators.get(&pos)
    {
        let slot = slot_pose(slot);
        let icon = slot.translate([-0.25, -0.25, -5.0 / 64.0]).scale(0.5);
        let icon = make_instance(pos, icon.transform(), LightCoords::FULL_BRIGHT);
        submit_parts(draw, models.actuator_modes[actuator.setting() as usize], &[icon]);
        let mut quads = Vec::new();
        push_slot_corners(&mut quads, pos, slot.translate([0.0, 0.0, -0.01]), true);
        let _ = draw.quads(&quads);
    }
}

/// `AABBOutline` with lines a sixteenth of a block wide.
fn push_outline(quads: &mut Vec<WorldQuad>, low: [f64; 3], high: [f64; 3], color: u32) {
    push_box_lines(quads, low, high, 1.0 / 16.0, color);
}

/// `Outliner.renderOutlines`
pub fn draw_outlines(
    models: &CreateModels,
    outliner: &crate::outliner::Outliner,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::outliner::Shape;
    let mut quads = Vec::new();
    let (mut tiles, mut checkered) = (Vec::new(), Vec::new());
    for (outline, alpha) in outliner.shown(partial) {
        // Those without edges are the hints of `TrackPlacement`.
        let tiles = if outline.width > 0.0 { &mut tiles } else { &mut checkered };
        let (solid, width) = (0xFF00_0000 | outline.color, outline.width * f64::from(alpha));
        // Its faces lie just outside of the blocks' own, or just inside for who stands in the box.
        let mut face = |pos: [i32; 3], side: Dir, share: f32, inside: bool| {
            let out = side.vector().map(|v| v as f32 / if inside { -128.0 } else { 128.0 });
            let (pos, side, out) = if inside {
                // The far side of the block next to it, seen from here.
                let step = side.vector();
                (std::array::from_fn(|i| pos[i] + step[i]), side.opposite(), out)
            } else {
                (pos, side, out)
            };
            let color = ((share * alpha * 255.0).round() as u32) << 24 | outline.color;
            let transform = affine_centered(orient_y(side), out);
            tiles.push(make_instance(pos, transform, LightCoords::FULL_BRIGHT).with_color(color));
        };
        match &outline.shape {
            Shape::Box(volume) => {
                let [low, high] = volume.corners();
                let (low, high) = (low.map(f64::from), high.map(|c| f64::from(c) + 1.0));
                let inside = (0..3).all(|i| (low[i]..high[i]).contains(&view.camera[i]));
                if outline.faces {
                    crate::glue::box_faces(*volume).for_each(|(pos, side)| face(pos, side, 0.5, inside));
                }
                let grow = if inside { -1.0 / 128.0 } else { 1.0 / 128.0 };
                push_box_lines(&mut quads, low.map(|c| c - grow), high.map(|c| c + grow), width, solid);
            }
            Shape::Part(low, high) => {
                let inside = (0..3).all(|i| (low[i]..high[i]).contains(&view.camera[i]));
                let grow = if inside { -1.0 / 128.0 } else { 1.0 / 128.0 };
                push_box_lines(&mut quads, low.map(|c| c - grow), high.map(|c| c + grow), width, solid);
            }
            Shape::Cluster(cluster) => {
                if outline.faces {
                    crate::glue::cluster_faces(cluster).for_each(|(pos, side)| face(pos, side, 1.0, false));
                }
                let edges = if outline.width > 0.0 { crate::glue::cluster_edges(cluster) } else { Vec::new() };
                for (low, high) in edges {
                    push_line(&mut quads, low.map(f64::from), high.map(f64::from), width, solid);
                }
            }
        }
    }
    submit_parts(draw, models.glue_face, &tiles);
    submit_parts(draw, models.track_tile, &checkered);
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

fn push_line(quads: &mut Vec<WorldQuad>, low: [f64; 3], high: [f64; 3], width: f64, color: u32) {
    let centre = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
    let size = std::array::from_fn(|i| (high[i] - low[i] + width) / 2.0);
    push_mini_box(quads, centre, size, color);
}

fn push_box_lines(quads: &mut Vec<WorldQuad>, low: [f64; 3], high: [f64; 3], width: f64, color: u32) {
    let half = width / 2.0;
    for along in 0..3 {
        for corner in 0..4 {
            let (u, v) = ((along + 1) % 3, (along + 2) % 3);
            let (mut centre, mut size) = ([0.0; 3], [half; 3]);
            centre[along] = (low[along] + high[along]) / 2.0;
            size[along] = (high[along] - low[along]) / 2.0 + half;
            centre[u] = if corner & 1 == 0 { low[u] } else { high[u] };
            centre[v] = if corner & 2 == 0 { low[v] } else { high[v] };
            push_mini_box(quads, centre, size, color);
        }
    }
}

/// `BrassDiodeRenderer`, the items of `LinkRenderer`, and what the crosshair is on.
pub fn draw_redstone(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    names: &HashMap<mod_api::ItemKey, String>,
    all: &std::sync::Mutex<crate::redstone::Redstone>,
    view: &WorldRenderView,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::redstone::{Aimed, LINK_SCALE, aimed, link_slot};
    let level = host.client_session().client_level();
    let away = |pos: &[i32; 3]| -> f64 {
        (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum()
    };
    let (diodes, links): (Vec<_>, Vec<_>) = {
        let r = all.lock().unwrap_or_else(|e| e.into_inner());
        (
            r.diodes.iter().filter(|(p, _)| away(p) < 64.0 * 64.0).map(|(p, d)| (*p, *d)).collect(),
            r.links.iter().filter(|(p, _)| away(p) <= 100.0).map(|(p, l)| (*p, l.clone())).collect(),
        )
    };
    let indicators: Vec<_> = diodes
        .iter()
        .map(|(pos, diode)| {
            let mix = |a: u32, b: u32| (a as f32 + (b as f32 - a as f32) * diode.progress()) as u32;
            let color = 0xFF00_0000 | mix(0x2C, 0xCD) << 16 | mix(0x03, 0) << 8;
            make_instance(*pos, Pose::IDENTITY.transform(), sample_light(host, level, *pos)).with_color(color)
        })
        .collect();
    submit_parts(draw, models.diode_indicator, &indicators);

    let link_pose = |facing, first| slot_pose(link_slot(facing, first)).scale(LINK_SCALE / 0.5);
    let mut quads = Vec::new();
    let watched: Vec<_> = {
        let r = all.lock().unwrap_or_else(|e| e.into_inner());
        let near = r.watchers.iter().filter(|(p, _)| away(p) <= 100.0);
        near.filter_map(|(p, w)| Some((*p, w.filter.clone()?))).collect()
    };
    for (pos, item) in &watched {
        let state = level.and_then(|l| crate::belt_hooks::block_string(host, l, *pos));
        let (Some(state), Some(id)) = (state, names.get(&item.item())) else { continue };
        for side in Dir::ALL {
            let Some(slot) = crate::observers::slot_on(&state, side) else { continue };
            let light = sample_light(host, level, crate::tunnels::add(*pos, side.vector()));
            match models.item_look(id) {
                Some(look) => {
                    let named = (id.as_str(), Some(item));
                    if let Some(copy) = filter_copy(host, models, &look, named, *pos, slot_pose(slot), light) {
                        submit_parts(draw, Some(look.model), &[copy]);
                    }
                }
                None => push_filter_box(&mut quads, *pos, slot_pose(slot), id),
            }
        }
    }
    if let Some((pos, slot)) = crate::observers::aimed_slot(host).filter(|_| host.current_screen().is_none()) {
        push_slot_corners(&mut quads, pos, slot_pose(slot), watched.iter().any(|(p, _)| *p == pos));
    }
    for (pos, link) in &links {
        let light = sample_light(host, level, *pos);
        for (i, item) in link.items.iter().enumerate() {
            let Some(id) = item.as_ref().and_then(|s| names.get(&s.item())) else { continue };
            let pose = link_pose(link.facing, i == 0);
            match models.item_look(id) {
                Some(look) => {
                    let named = (id.as_str(), item.as_ref());
                    if let Some(copy) = filter_copy(host, models, &look, named, *pos, pose, light) {
                        submit_parts(draw, Some(look.model), &[copy]);
                    }
                }
                None => push_filter_box(&mut quads, *pos, pose, id),
            }
        }
    }
    if host.current_screen().is_none() {
        // `ScrollValueRenderer.addBox` shows the interval of any pulse block that is looked at.
        if let Some(mod_api::CrosshairTarget::Block { pos, .. }) = crate::contraptions::crosshair(host)
            && let Some((pos, diode)) = diodes.iter().find(|(p, _)| *p == [pos.x, pos.y, pos.z])
        {
            push_value_text(&mut quads, *pos, slot_pose(diode.slot()), &diode.label(), 0xFF59_2424);
        }
        for (i, (pos, side, label, aimed)) in crate::chassis::shown(host).into_iter().enumerate() {
            let pose = slot_pose(crate::chassis::slot(side));
            push_value_text(&mut quads, pos, pose, &label, 0xFFED_EDED);
            if aimed && i == 0 {
                push_slot_corners(&mut quads, pos, pose, true);
            }
        }
        if let Some((pos, facing)) = crate::valves::shown(host) {
            let (pose, label) = (slot_pose(crate::valves::slot(facing)), crate::valves::get(pos).label());
            push_value_text(&mut quads, pos, pose, &label, 0xFFED_EDED);
            if crate::valves::aimed(host) == Some(pos) {
                push_slot_corners(&mut quads, pos, pose, true);
            }
        }
        match aimed(host) {
            Some(Aimed::Tone(pos, facing, i)) => {
                let set = links.iter().any(|(p, l)| *p == pos && l.items[i].is_some());
                push_slot_corners(&mut quads, pos, link_pose(facing, i == 0), set);
            }
            Some(Aimed::Interval(pos)) => {
                if let Some((_, diode)) = diodes.iter().find(|(p, _)| *p == pos) {
                    push_slot_corners(&mut quads, pos, slot_pose(diode.slot()), true);
                }
            }
            None => {}
        }
    }
    if !quads.is_empty() {
        let _ = draw.quads(&quads);
    }
}

/// `ValueBox.TextValueBox.renderContents`, for two characters or more.
fn push_value_text(quads: &mut Vec<WorldQuad>, pos: [i32; 3], pose: Pose, text: &str, color: u32) {
    let advance = |c: char| if c == 't' { 4 } else { 6 };
    let width: i32 = text.chars().map(advance).sum();
    let scale = 9.0 / width as f32;
    let margin = (width - 9) as f32 / 2.0;
    let x = |v: i32| -3.0 * (-4.0 + scale * v as f32) / 64.0;
    let y = |v: i32| -3.0 * (-3.75 + scale * (v as f32 + margin)) / 64.0;
    let mut left = 0;
    let mut cells = std::collections::BTreeSet::new();
    for ch in text.chars() {
        for (row, bits) in crate::value_settings::glyph_5x7(ch).into_iter().enumerate() {
            cells.extend((0..5).filter(|bit| bits >> (4 - bit) & 1 == 1).map(|bit| (left + bit, row as i32)));
        }
        left += advance(ch);
    }
    let mut draw = |(cx, cy): (i32, i32), z: f32, color| {
        push_slot_rect(quads, pos, pose, [x(cx), y(cy), x(cx + 1), y(cy + 1)], z / 64.0, color);
    };
    // `drawString8x`: only the light text of plain slots has an outline.
    if color == 0xFFED_EDED {
        let around = |&(cx, cy): &(i32, i32)| (0..9).map(move |i| (cx + i % 3 - 1, cy + i / 3 - 1));
        let outline: std::collections::BTreeSet<_> = cells.iter().flat_map(around).collect();
        outline.difference(&cells).for_each(|cell| draw(*cell, -5.0, 0xFF33_3333));
    }
    cells.iter().for_each(|cell| draw(*cell, -5.0, color));
}

/// The turn that makes an upright item at `at` face the player, in degrees.
fn facing_camera(at: [f64; 3], view: &WorldRenderView) -> f32 {
    ((at[0] - view.camera[0]).atan2(at[2] - view.camera[2]) + std::f64::consts::PI).to_degrees() as f32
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
    let mut batches: HashMap<ModelRef, Vec<ModelInstance>> = HashMap::new();
    let mut quads = Vec::new();
    let mut items = Vec::new();
    for (pos, held) in &storage.depots {
        let slide = storage.depot_slides.get(pos);
        let [x, z] = slide.map_or([0.0; 2], |s| s.offset(partial));
        let pose = Pose::IDENTITY.translate([0.5 + x, 15.0 / 16.0, 0.5 + z]);
        items.push((*pos, held, pose, Some(slide.map_or(180, |s| s.angle)), JavaRandom::new(0)));
    }
    for (pos, outputs) in &storage.depot_outputs {
        for (i, held) in outputs.iter().enumerate() {
            let mut random = JavaRandom::new(i as i64 + 1);
            let angle = (360.0 * random.next_float()) as i32;
            let pose = Pose::IDENTITY
                .translate([0.5, 15.0 / 16.0, 0.5])
                .rotate(Axis::Y, 45.0 * i as f32)
                .translate([0.35, 0.0, 0.0]);
            let upright = models.item_look(&held.item_id).is_some_and(|l| l.is(item_models::UPRIGHT));
            let (pose, angle) = if upright {
                (pose.rotate(Axis::Y, -45.0 * i as f32), angle + 90)
            } else {
                (pose, angle)
            };
            items.push((*pos, held, pose, Some(angle), random));
        }
    }
    // `ItemDrainRenderer.renderItem`: it rolls across.
    for (pos, drain) in &storage.drains {
        let Some(held) = drain.held.as_ref().filter(|_| drain.way.axis() != Axis::Y) else { continue };
        let upright = models.item_look(&held.item_id).is_some_and(|l| l.is(item_models::UPRIGHT));
        let at = drain.before + (drain.at - drain.before) * partial;
        let v = drain.way.vector().map(|c| c as f32);
        let along_x = drain.way.axis() == Axis::Z;
        let [x, z] = if along_x { [drain.side_offset, 0.0] } else { [0.0, -drain.side_offset] };
        let slide = [x - v[0] * (0.5 - at), 0.0, z - v[2] * (0.5 - at)];
        let lift = if upright { 3.0 / 32.0 } else { 0.0 };
        let mut pose = Pose::IDENTITY.translate([0.5 + slide[0], 15.0 / 16.0 + lift, 0.5 + slide[2]]);
        let roll = (v[0] + v[2]) * at * 360.0;
        let (turn, degrees) = if along_x { (Axis::X, roll) } else { (Axis::Z, -roll) };
        pose = pose.rotate(turn, degrees);
        if upright {
            let away: [f32; 3] =
                std::array::from_fn(|i| (f64::from(pos[i]) + 0.5 + f64::from(slide[i]) - view.camera[i]) as f32);
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (x, z) = if along_x {
                (away[0], away[1] * sin + away[2] * cos)
            } else {
                (away[0] * cos - away[1] * sin, away[2])
            };
            pose = pose.rotate(Axis::Y, z.atan2(-x).to_degrees() - 90.0).translate([0.0, 0.0, -1.0 / 16.0]);
        }
        items.push((*pos, held, pose, None, JavaRandom::new(0)));
    }
    for (pos, held, mut pose, angle, mut random) in items {
        let away: f64 = (0..3).map(|i| (f64::from(pos[i]) + 0.5 - view.camera[i]).powi(2)).sum();
        if held.count == 0 || away > 64.0 * 64.0 {
            continue;
        }
        let light = sample_light(host, level, [pos[0], pos[1] + 1, pos[2]]);
        let Some(look) = models.item_look(&held.item_id) else {
            push_mini_box(
                &mut quads,
                std::array::from_fn(|i| f64::from(pos[i]) + f64::from(pose.t[i]) - if i == 1 { 0.09 } else { 0.0 }),
                [0.14, 0.035, 0.10],
                item_color(&held.item_id),
            );
            continue;
        };
        let (flat, upright) = (look.flat(), look.is(item_models::UPRIGHT));
        pose = pose.rotate(Axis::Y, angle.unwrap_or(0) as f32);
        if upright && angle.is_some() {
            pose = pose
                .rotate(Axis::Y, facing_camera(pos.map(|v| f64::from(v) + 0.5), view))
                .translate([0.0, 3.0 / 32.0, -1.0 / 16.0]);
        }
        for i in 0..=held.count.ilog2() / 2 {
            let mut one = pose;
            if !flat {
                let x = random.next_float() * 0.0625 * i as f32;
                let z = random.next_float() * 0.0625 * i as f32;
                one = one.translate([x, 0.0, z]);
            }
            one = if crate::packages::is_package(&held.item_id) {
                one.translate([0.0, 0.25, 0.0]).scale(1.5)
            } else {
                one.scale(0.5)
            };
            if flat && !upright {
                let down = if angle.is_some() { -3.0 / 16.0 } else { 0.0 };
                one = one.translate([0.0, down, 0.0]).rotate(Axis::X, 90.0);
            }
            if !models.real(host, &held.item_id, held.data.as_deref(), pos, one, Display::Fixed, light) {
                batches
                    .entry(look.model)
                    .or_default()
                    .push(look.at(pos, one, Display::Fixed, light));
            }
            pose = match (upright, flat) {
                (true, _) => pose.translate([0.0, 0.0, -1.0 / 16.0]),
                (false, true) => pose.rotate(Axis::Y, 10.0).translate([0.0, 1.0 / 16.0, 0.0]),
                (false, false) => pose.translate([0.0, 1.0 / 64.0, 0.0]),
            };
        }
    }
    for (model, instances) in batches {
        let _ = draw.draw_model_instances(model, &instances);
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
    let mut batches: HashMap<ModelRef, Vec<ModelInstance>> = HashMap::new();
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
            if item_models::is(id, item_models::UPRIGHT) {
                side = 0.0;
            }
            // Side offset runs along X for belts facing north or south.
            if along_x {
                side = -side;
            }
            let mut pose = Pose::IDENTITY.translate(at).translate(if along_x {
                [0.0, 0.0, side]
            } else {
                [side, 0.0, 0.0]
            });
            let look = models.item_look(id);
            let upright = look.is_some_and(|l| l.is(item_models::UPRIGHT));
            // `TransportedItemStack`: upright items ride in the middle and face the player.
            let turn = crate::depots::turn(id, item.angle);
            if !upright {
                pose = pose.rotate(if along_x { Axis::Z } else { Axis::X }, tilt);
            }
            if on_slope {
                pose = pose.translate([0.0, 1.0 / 8.0, 0.0]);
            }

            let segment = (offset.floor() as usize).min(chain.segments.len() - 1);
            let light = sample_light(host, level, chain.segments[segment]);
            let Some(look) = look else {
                push_mini_box(
                    &mut quads,
                    std::array::from_fn(|i| f64::from(controller[i]) + f64::from(pose.t[i]) - if i == 1 { 0.09 } else { 0.0 }),
                    [0.14, 0.035, 0.10],
                    item_color(id),
                );
                continue;
            };
            let copies = if distance < 16.0 * 16.0 {
                item.stack.count.max(1).ilog2() / 2
            } else {
                0
            };
            let mut random = JavaRandom::new(i64::from(item.angle));
            let flat = look.flat();
            if upright {
                let at = std::array::from_fn(|i| f64::from(controller[i]) + f64::from(pose.t[i]));
                pose = pose
                    .rotate(Axis::Y, facing_camera(at, view))
                    .translate([0.0, 3.0 / 32.0, 1.0 / 16.0]);
            }
            for i in 0..=copies {
                let mut one = pose.rotate(Axis::Y, turn as f32);
                if flat && !upright {
                    one = one.translate([0.0, -0.09375, 0.0]).rotate(Axis::X, 90.0);
                }
                if !flat {
                    let x = random.next_float() * 0.0625 * i as f32;
                    let z = random.next_float() * 0.0625 * i as f32;
                    one = one.translate([x, 0.0, z]);
                }
                let one = if crate::packages::is_package(id) {
                    one.translate([0.0, 0.25, 0.0]).scale(1.5)
                } else {
                    one.scale(0.5)
                };
                if !models.real(host, id, Some(&item.stack.payload), controller, one, Display::Fixed, light) {
                    batches
                        .entry(look.model)
                        .or_default()
                        .push(look.at(controller, one, Display::Fixed, light));
                }
                pose = match (upright, flat) {
                    (true, _) => pose.translate([0.0, 0.0, -1.0 / 16.0]),
                    (false, true) => pose.rotate(Axis::Y, 10.0).translate([0.0, 1.0 / 16.0, 0.0]),
                    (false, false) => pose.translate([0.0, 1.0 / 64.0, 0.0]),
                };
            }
        }
    }
    for (model, instances) in batches {
        let _ = draw.draw_model_instances(model, &instances);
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
        let look = models.item_look(id);
        let named = (id.as_str(), filter);
        for side in Dir::ALL {
            if !state.slot_side_active(side) {
                continue;
            }
            let slot = slot_pose(state.slot(side));
            match look {
                Some(look) => {
                    if let Some(copy) = filter_copy(host, models, &look, named, pos, slot, light) {
                        push(look.model, copy);
                    }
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
            let pose = Pose::IDENTITY.translate([0.5, at, 0.5]);
            let pose = if crate::packages::is_package(id) {
                pose.scale(1.5)
            } else {
                pose.scale(0.5).rotate(Axis::X, at * 180.0).rotate(Axis::Y, at * 180.0)
            };
            let stack = item.map(|i| &i.payload);
            match models.item_look(id) {
                Some(_) if models.real(host, id, stack, pos, pose, Display::Fixed, light) => {}
                Some(look) => push(look.model, look.at(pos, pose, Display::Fixed, light)),
                _ => push_filter_box(&mut quads, pos, pose, id),
            }
        }

        let filter = chute.filter.item.as_ref().filter(|_| chute.state.smart && away <= 100.0);
        if let Some(id) = filter.and_then(|f| names.get(&f.item())) {
            let light = sample_light(host, level, pos);
            let look = models.item_look(id);
            for side in crate::tunnels::HORIZONTAL {
                let slot = slot_pose(ChuteState::slot(side));
                match look {
                    Some(look) => {
                        if let Some(copy) = filter_copy(host, models, &look, (id, filter), pos, slot, light) {
                            push(look.model, copy);
                        }
                    }
                    None => push_filter_box(&mut quads, pos, slot, id),
                }
            }
        }
    }
    for (model, instances) in batches {
        let _ = draw.draw_model_instances(model, &instances);
    }

    if let Some(mod_api::CrosshairTarget::Block { pos, hit, .. }) = crate::contraptions::crosshair(host) {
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
            push_slot_label(host, pos, pose, filter, &[(chute.count_label(), 0xEDEDED)], &mut quads);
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

/// `ValueBoxRenderer.renderItemIntoValueBox`
fn filter_copy(
    host: &dyn ClientHost,
    models: &mut CreateModels,
    look: &ItemLook,
    (id, stack): (&str, Option<&ItemStack>),
    pos: [i32; 3],
    slot: Pose,
    light: LightCoords,
) -> Option<ModelInstance> {
    // `customZOffset`: thin blocks come out of the slot.
    let thin = matches!(
        id,
        "create:shaft" | "create:cogwheel" | "create:large_cogwheel" | "minecraft:end_rod"
    ) || id.ends_with("_fence")
        || id.ends_with("_button");
    let (scale, out) = if look.flat() { (0.5, -0.15) } else { (1.0, 0.0) };
    let pose = slot
        .scale(scale + 1.0 / 64.0)
        .translate([0.0, 0.0, out - if thin { 0.1 } else { 0.0 }]);
    let real = models.real(host, id, stack, pos, pose, Display::Fixed, light);
    (!real).then(|| look.at(pos, pose, Display::Fixed, light))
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
    let target = match crate::contraptions::crosshair(host) {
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
                match models.item_look(id) {
                    Some(look) => {
                        if let Some(copy) = filter_copy(host, models, &look, (id, Some(filter)), pos, slot, light) {
                            push(look.model, copy);
                        }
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
/// `FluidValveRenderer`: the pointer, `turned` from closed (0) to open (1).
pub fn valve_pointer(facing: Dir, angle: f32, pipe: Axis, turned: f32) -> [f32; 12] {
    let shaft = [Axis::X, Axis::Y, Axis::Z].into_iter().find(|&a| a != pipe && a != facing.axis());
    let offset = if pipe == Axis::Y || shaft == Some(Axis::X) { 90.0 } else { 0.0 };
    let tilt = match facing {
        Dir::Up => 0.0,
        Dir::Down => 180.0,
        _ => 90.0,
    };
    Pose::IDENTITY
        .translate([0.5; 3])
        .rotate(Axis::Y, angle)
        .rotate(Axis::X, tilt)
        .rotate(Axis::Y, offset - 90.0 * turned)
        .translate([-0.5; 3])
        .transform()
}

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
    let Some(mod_api::CrosshairTarget::Block { pos, hit, .. }) = crate::contraptions::crosshair(host) else {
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
    push_slot_label(host, pos, pose, funnel.filter.as_ref(), &[(label, 0xEDEDED)], quads);
}

/// The amount of `ValueBox.ItemValueBox`.
fn push_slot_label(
    host: &dyn ClientHost,
    pos: [i32; 3],
    pose: Pose,
    filter: Option<&ItemStack>,
    label: &[(String, u32)],
    quads: &mut Vec<WorldQuad>,
) {
    let count: usize = label.iter().map(|l| l.0.chars().count()).sum();
    if count == 0 {
        return;
    }
    let star = label[0].0 == "*";
    let width = if star { 4.0 } else { 6.0 * count as f32 };
    let block_item = filter.is_some_and(|f| host.item_block(f.item()).is_some());
    let is_filter = filter.is_some_and(|f| crate::filters::is_filter(&f.item().id(host)));
    let (mut x, mut y, z, scale) = match (filter, block_item) {
        _ if is_filter => (17.5 - width - 5.0, 3.0, 7.0, 1.5),
        (None, _) => (17.5 - width - 15.0, -6.0, 7.0 - 2.75, 1.65),
        (Some(_), true) => (17.5 - width - 7.0, 5.0, 17.25, 1.5),
        (Some(_), false) => (17.5 - width - 7.0, 5.0, 7.0, 1.5),
    };
    if star {
        x -= 1.0;
        y += 3.0;
    }
    let mut cells = std::collections::BTreeMap::new();
    let glyphs = label.iter().flat_map(|(text, color)| text.chars().map(move |c| (c, 0xFF00_0000 | if is_filter { 0xFF_FFFF } else { *color })));
    for (i, (ch, color)) in glyphs.enumerate() {
        for (row, bits) in crate::value_settings::glyph_5x7(ch).into_iter().enumerate() {
            for bit in 0..5 {
                if bits >> (4 - bit) & 1 == 1 {
                    cells.insert((i as i32 * 6 + bit, row as i32), color);
                }
            }
        }
    }
    let mut outline = std::collections::BTreeMap::new();
    for &(cx, cy) in cells.keys() {
        for dx in -1..=1 {
            for dy in -1..=1 {
                outline.insert((cx + dx, cy + dy), 0xFF33_3333);
            }
        }
    }
    let at = |origin: f32, v: i32| -(origin + v as f32 * scale) / 64.0;
    for (set, lift) in [(&outline, 0.0), (&cells, 0.3)] {
        for (&(cx, cy), &color) in set {
            let rect = [at(x, cx), at(y, cy), at(x, cx + 1), at(y, cy + 1)];
            push_slot_rect(quads, pos, pose, rect, -(z + lift) / 64.0, color);
        }
    }
}
