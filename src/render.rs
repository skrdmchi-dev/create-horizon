use std::collections::HashMap;

use crate::engine::burner::{Burner, Heat};
use crate::engine::kinetics::{Axis, Kind};
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::head_offset;
use crate::engine::visual::{angle as create_angle, rotation_offset};
use mod_api::{
    ClientHost, Identifier, LevelRef, LightCoords, LightLayer, ModelInstance, ModelRef, Overlay,
    WorldDepth, WorldDrawContext, WorldQuad, WorldRenderView,
};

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
    pub deployer_hand: Option<ModelRef>,
    pub deployer_hand_punching: Option<ModelRef>,
    pub speed_controller_bracket: Option<ModelRef>,
    pub fan_propeller: Option<ModelRef>,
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
];

pub const STANDALONE_MODEL_IDS: &[&str] = &[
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
    "create:block/deployer/hand_punching",
    "create:block/rotation_speed_controller/bracket",
    "create:block/encased_fan/propeller",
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
        self.deployer_hand = get("create:block/deployer/hand_pointing");
        self.deployer_hand_punching = get("create:block/deployer/hand_punching");
        self.speed_controller_bracket = get("create:block/rotation_speed_controller/bracket");
        self.fan_propeller = get("create:block/encased_fan/propeller");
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
    draw: &mut dyn WorldDrawContext,
) {
    let time_ticks = view.game_time as f64 + view.partial_tick as f64;
    let partial = view.partial_tick;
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
    let mut deployer_hands_point = Vec::new();
    let mut deployer_hands_punch = Vec::new();
    let mut sc_brackets = Vec::new();
    let mut fan_propellers = Vec::new();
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
                let drop = -(rec.mixer_progress + 7.0 / 16.0);
                let below_light = sample_light(host, client_level, [pos[0], pos[1] - 1, pos[2]]);
                mixer_poles.push(make_instance(
                    pos,
                    world_spin_y(Dir::Up, 0.0, [0.0, drop, 0.0]),
                    below_light,
                ));
                // Exact `getRenderedHeadRotationSpeed`: `speed / 2` idle, `speed * 2` when mixing!
                let head_spin_mult = if rec.mixing { 2.0 } else { 0.5 };
                let head_deg = (time_ticks as f32 * rec.rpm * head_spin_mult * 6.0 / 10.0) % 360.0;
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
                let fl = sample_face_light(host, client_level, pos, rec.facing.opposite());
                half_shafts.push(make_instance(
                    pos,
                    world_spin_z(rec.facing.opposite(), shaft_deg, [0.0; 3]),
                    fl,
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
                    rec.rpm * 5.0,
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
                let fl = sample_face_light(host, client_level, pos, rec.facing.opposite());
                half_shafts.push(make_instance(
                    pos,
                    world_spin_z(rec.facing.opposite(), shaft_deg, [0.0; 3]),
                    fl,
                ));
                let dep = storage.deployers.get(&pos);
                let ext = dep.map_or(0.0, |d| d.extension);
                let fv = rec.facing.vector();
                let off = [
                    fv[0] as f32 * ext,
                    fv[1] as f32 * ext,
                    fv[2] as f32 * ext,
                ];
                let fl_front = sample_face_light(host, client_level, pos, rec.facing);
                // Exact 1:1 `DeployerRenderer.java`: pole & hand point along `rec.facing`!
                deployer_poles.push(make_instance(
                    pos,
                    world_spin_z(rec.facing, 0.0, off),
                    fl_front,
                ));
                let hand_inst = make_instance(pos, world_spin_z(rec.facing, 0.0, off), fl_front);
                if dep.is_some_and(|d| d.attack_mode) {
                    deployer_hands_punch.push(hand_inst);
                } else {
                    deployer_hands_point.push(hand_inst);
                }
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
                let frac = if rec.block_id == "create:stressometer" {
                    if rec.status == crate::engine::kinetics::Status::Overstressed {
                        1.0
                    } else if rec.stress_capacity > 0.01 {
                        (rec.stress_used / rec.stress_capacity).clamp(0.0, 1.0)
                    } else {
                        0.0
                    }
                } else {
                    (rec.rpm.abs() / 256.0).clamp(0.0, 1.0)
                };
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
    submit(draw, models.deployer_hand, &deployer_hands_point);
    submit(draw, models.deployer_hand_punching, &deployer_hands_punch);
    submit(draw, models.speed_controller_bracket, &sc_brackets);
    submit(draw, models.fan_propeller, &fan_propellers);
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
    let time = (view.game_time as f64 + view.partial_tick as f64) as f32;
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

    // Also render items placed on Depots as crisp 3D extruded item models (BUG-05 fix: proper
    // `0.855` top-surface seat, `0.50` scale, clean bright lighting)!
    for (&pos, held) in &storage.depots {
        if held.count == 0 {
            continue;
        }
        let dx = pos[0] as f64 + 0.5 - view.camera[0];
        let dy = pos[1] as f64 + 0.5 - view.camera[1];
        let dz = pos[2] as f64 + 0.5 - view.camera[2];
        if dx * dx + dy * dy + dz * dz > 64.0 * 64.0 {
            continue;
        }
        if models.item_models.contains_key(&held.item_id) {
            let light = sample_light(host, client_level, [pos[0], pos[1] + 1, pos[2]]);
            let xf = item_flat_transform([0.5, 0.855, 0.5], 0.0, 0.0, 0.50);
            model_batches
                .entry(held.item_id.clone())
                .or_default()
                .push(make_instance(pos, xf, light));
        } else {
            let col = item_color(&held.item_id);
            push_mini_box(
                &mut quads,
                [pos[0] as f64 + 0.5, pos[1] as f64 + 0.855, pos[2] as f64 + 0.5],
                [0.14, 0.035, 0.10],
                col,
            );
        }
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
        let squeeze = if spout.processing_ticks >= 0 {
            let t = spout.processing_ticks as f32;
            (1.0 - ((t - 10.0).abs() / 10.0)).clamp(0.0, 1.0)
        } else {
            0.0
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
    view: &WorldRenderView,
    draw: &mut dyn WorldDrawContext,
) {
    if moving.is_empty() {
        return;
    }
    let partial = view.partial_tick;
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
