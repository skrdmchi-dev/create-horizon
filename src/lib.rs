mod engine;
mod goggles_hud;
mod placement_helpers;
mod recipes;
mod recipes_data;
mod render;
mod value_settings;
mod world_kinetics;
pub use engine::*;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::engine::burner::{Burner, Candidate, Fuel, Heat};
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::{Action as PressAction, PressMode};
use mod_api::{
    BlockChangedEvent, BlockMetadata, BlockPart, BlockState, BlockUpdateFlags, ClientHost,
    ClientResourcesReloadedEvent, ClientSetupEvent, ClientTickPostEvent, CrosshairTarget,
    Direction, Flow, Hand, Hooks, Host, HostSide, Identifier, InteractionResult, ItemKey,
    ItemStack, KeyMappingPreEvent, LevelHost, LivingEquipmentChangeEvent, LogicalSide,
    MouseButtonPreEvent, ParticleKey, ParticleOptions, PlacementSource, Registrar,
    RegistrationContext, RenderGuiPostEvent, RightClickBlockEvent, RightClickItemEvent,
    ScreenClosingEvent, ScreenMouseButtonReleasedPreEvent, ScreenMouseScrolledPreEvent,
    ScreenRenderPostEvent, ServerHost, ServerTickEvent, SoundPlay, SoundSource,
    StandaloneModelsEvent, StateForPlacementEvent, SubmitCustomGeometryEvent, Text,
};

use goggles_hud::GogglesHudState;
use placement_helpers::{cog_size_of_id, cog_survives, compute_helper};
use recipes::{HeldItem, MachineStorage};
use render::{BurnerRecord, CreateModels, STANDALONE_MODEL_IDS};
use value_settings::{Holding, LastAimedMotor, Panel, Setting, ValueUiState};
use world_kinetics::{KineticWorld, axis_from_str, axis_next, dir_from_str, is_kinetic_block};

struct ScanJob {
    center: [i32; 3],
    dy: i32,
}

#[derive(Default)]
struct CreateState {
    kinetics: KineticWorld,
    storage: MachineStorage,
    burners: HashMap<[i32; 3], BurnerRecord>,
    known_basins: HashSet<[i32; 3]>,
    item_names: HashMap<ItemKey, String>,
    models: CreateModels,
    value_ui: ValueUiState,
    goggles_hud: GogglesHudState,
    wearing_goggles: bool,
    tick_counter: u64,
    last_basin_bucket_tick: u64,
    camera_pos: Option<[i32; 3]>,
    last_scan_cell: Option<[i32; 3]>,
    pending_scans: Vec<ScanJob>,
    /// Active Placement Helper directional arrow frame `0..16` in `placement_indicator.png`
    active_helper_arrow: Option<usize>,
    /// Registered vanilla `minecraft:flame` & `minecraft:soul_fire_flame` keys for `add_particle`
    flame_particle_key: Option<ParticleKey>,
    soul_flame_particle_key: Option<ParticleKey>,
    /// Queued 28-flame Blaze Burner fuel bursts `(pos, soul)` emitted on next client tick
    pending_flame_bursts: Vec<([i32; 3], bool)>,
    /// Queued radial item-crumb particle bursts `(origin, item_id, count, upward_vortex)`
    pending_item_particles: Vec<([f64; 3], String, u32, bool)>,
}

fn state() -> &'static Mutex<CreateState> {
    static STATE: OnceLock<Mutex<CreateState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(CreateState::default()))
}

fn dir_from_api(d: Direction) -> Dir {
    match d {
        Direction::Up => Dir::Up,
        Direction::Down => Dir::Down,
        Direction::North => Dir::North,
        Direction::South => Dir::South,
        Direction::East => Dir::East,
        Direction::West => Dir::West,
    }
}

fn horizontal_from_yaw(yaw: f32) -> Dir {
    match ((f64::from(yaw) / 90.0 + 0.5).floor() as i64 & 3) as usize {
        0 => Dir::South,
        1 => Dir::West,
        2 => Dir::North,
        _ => Dir::East,
    }
}

fn nearest_look(yaw: f32, pitch: f32) -> Dir {
    if pitch < -45.0 {
        Dir::Up
    } else if pitch > 45.0 {
        Dir::Down
    } else {
        horizontal_from_yaw(yaw)
    }
}

fn next_dir(d: Dir, horizontal_only: bool) -> Dir {
    if horizontal_only {
        match d {
            Dir::North => Dir::East,
            Dir::East => Dir::South,
            Dir::South => Dir::West,
            _ => Dir::North,
        }
    } else {
        match d {
            Dir::North => Dir::East,
            Dir::East => Dir::South,
            Dir::South => Dir::West,
            Dir::West => Dir::Up,
            Dir::Up => Dir::Down,
            Dir::Down => Dir::North,
        }
    }
}

fn heat_from_str(s: &str) -> Heat {
    match s {
        "smouldering" => Heat::Smouldering,
        "fading" => Heat::Fading,
        "kindled" => Heat::Kindled,
        "seething" => Heat::Seething,
        _ => Heat::None,
    }
}

fn heat_to_str(h: Heat) -> &'static str {
    match h {
        Heat::None => "none",
        Heat::Smouldering => "smouldering",
        Heat::Fading => "fading",
        Heat::Kindled => "kindled",
        Heat::Seething => "seething",
    }
}

struct ParsedState<'a> {
    id: &'a str,
    axis: Option<&'a str>,
    facing: Option<&'a str>,
    powered: Option<&'a str>,
    top_shaft: Option<&'a str>,
    bottom_shaft: Option<&'a str>,
    extension: Option<&'a str>,
    blaze: Option<&'a str>,
}

fn parse_state_str(s: &str) -> ParsedState<'_> {
    let Some((id, rest)) = s.split_once('[') else {
        return ParsedState {
            id: s,
            axis: None,
            facing: None,
            powered: None,
            top_shaft: None,
            bottom_shaft: None,
            extension: None,
            blaze: None,
        };
    };
    let props = rest.trim_end_matches(']');
    let mut out = ParsedState {
        id,
        axis: None,
        facing: None,
        powered: None,
        top_shaft: None,
        bottom_shaft: None,
        extension: None,
        blaze: None,
    };
    for pair in props.split(',') {
        if let Some((k, v)) = pair.split_once('=') {
            match k {
                "axis" => out.axis = Some(v),
                "facing" => out.facing = Some(v),
                "powered" => out.powered = Some(v),
                "top_shaft" => out.top_shaft = Some(v),
                "bottom_shaft" => out.bottom_shaft = Some(v),
                "extension" => out.extension = Some(v),
                "blaze" => out.blaze = Some(v),
                _ => {}
            }
        }
    }
    out
}

fn replace_prop_in_state_str(s: &str, key: &str, new_val: &str) -> String {
    let Some((id, rest)) = s.split_once('[') else {
        return format!("{s}[{key}={new_val}]");
    };
    let props = rest.trim_end_matches(']');
    let mut out = Vec::new();
    let mut replaced = false;
    for pair in props.split(',') {
        if let Some((k, _)) = pair.split_once('=') {
            if k == key {
                out.push(format!("{key}={new_val}"));
                replaced = true;
            } else {
                out.push(pair.to_owned());
            }
        }
    }
    if !replaced {
        out.push(format!("{key}={new_val}"));
    }
    format!("{id}[{}]", out.join(","))
}

fn ensure_item_cache(host: &dyn Host, st: &mut CreateState) {
    if !st.item_names.is_empty() {
        return;
    }
    for ident in host.item_ids() {
        if let Some(k) = host.item_key(&ident) {
            st.item_names.insert(k, ident.to_string());
        }
    }
}

fn resolve_item_with_state(host: &dyn Host, st: &mut CreateState, key: ItemKey) -> Option<String> {
    ensure_item_cache(host, st);
    if let Some(name) = st.item_names.get(&key) {
        return Some(name.clone());
    }
    for &id in recipes_data::KNOWN_CREATE_ITEMS {
        if let Ok(ident) = Identifier::parse(id) {
            if host.item_key(&ident) == Some(key) {
                st.item_names.insert(key, id.to_owned());
                return Some(id.to_owned());
            }
        }
    }
    None
}

fn resolve_item_id(host: &dyn Host, key: ItemKey) -> Option<String> {
    if let Ok(mut st) = state().lock() {
        resolve_item_with_state(host, &mut st, key)
    } else {
        None
    }
}

fn make_stack(host: &dyn Host, id: &str, count: u32) -> Option<ItemStack> {
    let ident = Identifier::parse(id).ok()?;
    let key = host.item_key(&ident)?;
    ItemStack::new(key, count)
}

fn goggles_item_key(host: &dyn Host) -> Option<ItemKey> {
    let ident = Identifier::parse("create:goggles").ok()?;
    host.item_key(&ident)
}

fn is_replaceable_state(s: &str) -> bool {
    let id = s.split('[').next().unwrap_or(s);
    matches!(
        id,
        "minecraft:air"
            | "minecraft:cave_air"
            | "minecraft:void_air"
            | "minecraft:water"
            | "minecraft:short_grass"
            | "minecraft:tall_grass"
            | "minecraft:snow"
            | "minecraft:dead_bush"
    )
}

fn sync_burner_record(
    st: &mut CreateState,
    pos: [i32; 3],
    blaze_prop: Option<&str>,
    facing_prop: Option<&str>,
    above_basin: bool,
) {
    let heat = blaze_prop.map(heat_from_str).unwrap_or(Heat::Smouldering);
    let facing = facing_prop.map(dir_from_str).unwrap_or(Dir::North);
    let entry = st.burners.entry(pos).or_insert_with(|| BurnerRecord {
        burner: Burner {
            heat,
            ..Burner::default()
        },
        facing,
        above_basin,
    });
    entry.facing = facing;
    entry.above_basin = above_basin;
    // Sync external heat transitions (e.g., /setblock) without clobbering active fuel countdown
    if entry.burner.fuel == Fuel::None && !entry.burner.creative {
        entry.burner.heat = heat;
    }
}

fn consume_held_in_survival(
    server: &mut dyn ServerHost,
    player_id: u128,
    held_item_id: &str,
) {
    if let Some(p) = server.player(player_id) {
        if !p.is_creative(server).unwrap_or(false) {
            if let Some(stack) = make_stack(server, held_item_id, 1) {
                let _ = server.server_take_inventory_stack(
                    player_id,
                    mod_api::PlayerInventoryKind::Player,
                    1,
                    &stack,
                );
            }
        }
    }
}

const PLACEMENT_BLOCKS: &[&str] = &[
    "create:cogwheel",
    "create:large_cogwheel",
    "create:andesite_encased_cogwheel",
    "create:brass_encased_cogwheel",
    "create:andesite_encased_large_cogwheel",
    "create:brass_encased_large_cogwheel",
    "create:shaft",
    "create:andesite_encased_shaft",
    "create:brass_encased_shaft",
    "create:hand_crank",
    "create:creative_motor",
    "create:water_wheel",
    "create:large_water_wheel",
    "create:gearbox",
    "create:mechanical_press",
    "create:mechanical_drill",
    "create:mechanical_saw",
    "create:deployer",
    "create:encased_fan",
    "create:flywheel",
    "create:crushing_wheel",
    "create:blaze_burner",
    "create:clutch",
    "create:gearshift",
    "create:encased_chain_drive",
    "create:rotation_speed_controller",
];

/// Exact 1:1 Create 6.0.10 block placement backed by `create_engine::placement`
/// with real `PlacementSource::Player { yaw, pitch, sneaking }`!
struct CreatePlacementPart;

impl BlockPart for CreatePlacementPart {
    fn block_subscribed(&self) -> &'static [Option<mod_api::HookId>] {
        &[Some(mod_api::HookId::StateForPlacement)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let meta = level.block_states();
        let block = meta.name(event.state.block()).ok()?;
        let ctx = event.context;
        let face = dir_from_api(ctx.face);
        let (look, horiz, sneaking) = match ctx.source {
            PlacementSource::Player {
                yaw,
                pitch,
                sneaking,
            } => (
                nearest_look(yaw, pitch),
                horizontal_from_yaw(yaw),
                sneaking,
            ),
            PlacementSource::Directional { direction } => {
                let d = dir_from_api(direction);
                let h = if matches!(d, Dir::Up | Dir::Down) {
                    Dir::North
                } else {
                    d
                };
                (d, h, false)
            }
            _ => (face, Dir::North, false),
        };
        let dest = [ctx.pos.x, ctx.pos.y, ctx.pos.z];
        let support = [ctx.hit_pos.x, ctx.hit_pos.y, ctx.hit_pos.z];
        let mut s = event.state;

        let (ports, against_small, survives_cog) = state()
            .lock()
            .ok()
            .map(|st| {
                let mut ports = [false; 6];
                for dir in Dir::ALL {
                    let v = dir.vector();
                    let npos = [dest[0] + v[0], dest[1] + v[1], dest[2] + v[2]];
                    if let Some(rec) = st.kinetics.nodes.get(&npos) {
                        if rec.to_engine_node().shaft_port([-v[0], -v[1], -v[2]]) {
                            ports[dir as usize] = true;
                        }
                    }
                }
                let against_small = st
                    .kinetics
                    .nodes
                    .get(&support)
                    .filter(|rec| cog_size_of_id(&rec.block_id) == Some(false))
                    .map(|rec| rec.to_engine_node().axis);
                let cog_axis = engine::placement::cog(face, sneaking, ports, against_small);
                let survives = match cog_size_of_id(block) {
                    Some(large) => cog_survives(dest, cog_axis, large, &st.kinetics),
                    None => true,
                };
                (ports, against_small, survives)
            })
            .unwrap_or(([false; 6], None, true));

        match block {
            "create:cogwheel"
            | "create:large_cogwheel"
            | "create:andesite_encased_cogwheel"
            | "create:brass_encased_cogwheel"
            | "create:andesite_encased_large_cogwheel"
            | "create:brass_encased_large_cogwheel" => {
                if !survives_cog {
                    return Some(None);
                }
                let axis = engine::placement::cog(face, sneaking, ports, against_small);
                if let Ok(ns) = s.with(&meta, "axis", axis.name()) {
                    s = ns;
                }
            }
            "create:shaft"
            | "create:andesite_encased_shaft"
            | "create:brass_encased_shaft"
            | "create:flywheel"
            | "create:crushing_wheel"
            | "create:large_water_wheel"
            | "create:clutch"
            | "create:gearshift"
            | "create:encased_chain_drive" => {
                let axis = engine::placement::shaft(look, face, sneaking, ports);
                if let Ok(ns) = s.with(&meta, "axis", axis.name()) {
                    s = ns;
                }
            }
            "create:gearbox" => {
                let axis = if face.axis() == Axis::Y {
                    Axis::Y
                } else {
                    engine::placement::vertical_gearbox(horiz, ports)
                };
                if let Ok(ns) = s.with(&meta, "axis", axis.name()) {
                    s = ns;
                }
            }
            "create:hand_crank" => {
                let facing = engine::placement::crank(face, sneaking, ports);
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            "create:creative_motor" => {
                let facing = engine::placement::motor(look, sneaking, ports);
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            "create:water_wheel"
            | "create:mechanical_drill"
            | "create:mechanical_saw"
            | "create:deployer"
            | "create:encased_fan" => {
                let facing = if !sneaking {
                    engine::placement::preferred(ports)
                        .map(Dir::opposite)
                        .unwrap_or_else(|| look.opposite())
                } else {
                    look
                };
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            "create:mechanical_press" => {
                let facing = if !sneaking {
                    engine::placement::preferred(ports)
                        .filter(|d| !matches!(d, Dir::Up | Dir::Down))
                        .unwrap_or_else(|| horiz.opposite())
                } else {
                    horiz
                };
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            "create:blaze_burner" => {
                // Exact Create 6.0.10 BlazeBurnerBlock.getStateForPlacement:
                // placed Blaze Burner always starts with an active captive Blaze (`blaze=smouldering`)!
                let facing = if sneaking { horiz } else { horiz.opposite() };
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
                if let Ok(ns) = s.with(&meta, "blaze", "smouldering") {
                    s = ns;
                }
            }
            "create:rotation_speed_controller" => {
                let axis = match horiz.axis() {
                    Axis::X => Axis::Z,
                    _ => Axis::X,
                };
                if let Ok(ns) = s.with(&meta, "axis", axis.name()) {
                    s = ns;
                }
            }
            _ => return None,
        }

        Some(Some(s))
    }
}

/// Returns `Some((is_controller, motor_facing, hit_dir))` when looking at an active Value Box face
/// of a Creative Motor (exact `motor_value_world.rs` side rules!) or Rotational Speed Controller.
fn value_box_face(
    block_id: &str,
    facing_opt: Option<&str>,
    hit_face: [i32; 3],
) -> Option<(bool, Option<Dir>, Dir)> {
    let dir = Dir::from_vector(hit_face)?;
    match block_id {
        "create:creative_motor" => {
            let motor_facing = facing_opt.map(dir_from_str).unwrap_or(Dir::North);
            value_settings::motor_side_active(motor_facing, dir)
                .then_some((false, Some(motor_facing), dir))
        }
        "create:rotation_speed_controller" => Some((true, None, dir)),
        _ => None,
    }
}

fn play_ui_click(host: &dyn ClientHost, pitch: f32) {
    let mut sp = SoundPlay::ui("create:scroll_value");
    sp.volume = 0.25;
    sp.pitch = pitch;
    if host.play_local_sound(&sp, 0).is_none() {
        let mut fb = SoundPlay::ui("minecraft:block.note_block.hat");
        fb.volume = 0.25;
        fb.pitch = pitch;
        let _ = host.play_local_sound(&fb, 0);
    }
}

#[derive(Default)]
pub struct CreateMod;

#[mod_api::horizon_mod]
impl Hooks for CreateMod {
    fn register(&self, registrar: &mut dyn Registrar, _context: &RegistrationContext) {
        let part: Arc<dyn BlockPart> = Arc::new(CreatePlacementPart);
        for &id in PLACEMENT_BLOCKS {
            let key = registrar.block_key(id);
            registrar.attach_block_part(key, "create_placement", Arc::clone(&part));
        }
        let flame_key = registrar.particle_key("minecraft:flame");
        let soul_key = registrar.particle_key("minecraft:soul_fire_flame");
        if let Ok(mut st) = state().lock() {
            st.flame_particle_key = Some(flame_key);
            st.soul_flame_particle_key = Some(soul_key);
        }
    }

    fn standalone_models(
        &self,
        _context: &RegistrationContext,
        event: &mut StandaloneModelsEvent<'_>,
    ) {
        for &id in STANDALONE_MODEL_IDS {
            event.models.push(id.to_owned());
        }
    }

    fn client_setup(&self, host: &mut dyn ClientHost, _event: &mut ClientSetupEvent) {
        if let Ok(mut st) = state().lock() {
            st.models.resolve(host);
        }
    }

    fn client_resources_reloaded(
        &self,
        host: &mut dyn ClientHost,
        _event: &mut ClientResourcesReloadedEvent,
    ) {
        if let Ok(mut st) = state().lock() {
            st.models.resolve(host);
        }
    }

    fn submit_custom_geometry(
        &self,
        host: &dyn ClientHost,
        event: &mut SubmitCustomGeometryEvent<'_>,
    ) {
        let Ok(mut st) = state().lock() else {
            return;
        };
        if st.models.cogwheel.is_none() {
            st.models.resolve(host);
        }
        st.camera_pos = Some([
            event.view.camera[0].floor() as i32,
            event.view.camera[1].floor() as i32,
            event.view.camera[2].floor() as i32,
        ]);

        // 1. Render all spinning Create kinetic machines & shafts with REAL world lighting!
        render::draw_kinetics(host, &st.models, &st.kinetics, event.view, event.draw);

        // 2. Render animated Blazes, orbiting rods, and flames inside Blaze Burners!
        render::draw_burners(&st.models, &st.burners, event.view, event.draw);

        // 3. Render Water/Lava surfaces and REAL 3D item models inside Basins & on Depots!
        render::draw_storage_contents(
            host,
            &st.models,
            &st.storage,
            &st.kinetics,
            event.view,
            event.draw,
        );

        st.active_helper_arrow = None;
        let mut aimed_motor_now = false;

        // 4. Render 3D Value Box (with 4 thick bright-white corners when active!) + clean amber PlacementHelper ghost!
        if host.current_screen().is_none() {
            if let Some(CrosshairTarget::Block {
                pos,
                hit,
                state: bs,
                ..
            }) = host.crosshair_target()
            {
                if let Some(s) = host.block_state_string(bs) {
                    let parsed = parse_state_str(&s);
                    let bpos = [pos.x, pos.y, pos.z];

                    // 4a. Creative Motor / Speed Controller multi-face 3D Value Box (`motor_value_world.rs`!)
                    if matches!(
                        parsed.id,
                        "create:creative_motor" | "create:rotation_speed_controller"
                    ) {
                        if !st.kinetics.nodes.contains_key(&bpos) {
                            st.kinetics.set_block_ext(
                                bpos,
                                parsed.id,
                                parsed.axis,
                                parsed.facing,
                                parsed.powered,
                                parsed.top_shaft,
                                parsed.bottom_shaft,
                                parsed.extension,
                            );
                            st.kinetics.recompute();
                        }
                        let motor_facing = if parsed.id == "create:creative_motor" {
                            Some(parsed.facing.map(dir_from_str).unwrap_or(Dir::North))
                        } else {
                            None
                        };
                        let active_face = value_box_face(parsed.id, parsed.facing, hit.face)
                            .and_then(|(_, mf, face_dir)| {
                                value_settings::hit_value_box(bpos, mf, face_dir, hit.point)
                                    .then_some(face_dir)
                            });
                        let prev_active = st
                            .value_ui
                            .last_motor
                            .filter(|lm| lm.pos == bpos)
                            .and_then(|lm| lm.last_active_face);
                        st.value_ui.last_motor = Some(LastAimedMotor {
                            pos: bpos,
                            motor_facing,
                            active_face,
                            last_active_face: active_face.or(prev_active),
                            ticks_left: 8,
                        });
                        aimed_motor_now = true;
                    }

                    // 4b. Cogwheel / Shaft Placement Helper clean amber ghost preview + directional arrow!
                    let sneaking = host.is_key_down("key.keyboard.left.shift");
                    if !sneaking {
                        if let Some(held_stack) = host.local_held_stack(Hand::Main) {
                            if let Some(held_id) =
                                resolve_item_with_state(host, &mut st, held_stack.item())
                            {
                                if matches!(
                                    held_id.as_str(),
                                    "create:cogwheel" | "create:large_cogwheel" | "create:shaft"
                                ) {
                                    if let Some(hit_dir) = Dir::from_vector(hit.face) {
                                        let target_axis = parsed
                                            .axis
                                            .map(axis_from_str)
                                            .unwrap_or(Axis::Y);
                                        if let Some(target) = compute_helper(
                                            &held_id,
                                            bpos,
                                            parsed.id,
                                            target_axis,
                                            hit.point,
                                            hit_dir,
                                            &st.kinetics,
                                            |p| !st.kinetics.nodes.contains_key(&p),
                                        ) {
                                            render::draw_ghost_preview(
                                                &st.models,
                                                target,
                                                event.draw,
                                            );
                                            // Project (target_center - hit.point) into screen space -> 0..15 arrow frame!
                                            let cam = event.view.camera;
                                            let fwd = [
                                                hit.point[0] - cam[0],
                                                hit.point[1] - cam[1],
                                                hit.point[2] - cam[2],
                                            ];
                                            let flen =
                                                (fwd[0] * fwd[0] + fwd[1] * fwd[1] + fwd[2] * fwd[2])
                                                    .sqrt()
                                                    .max(1e-6);
                                            let f = [fwd[0] / flen, fwd[1] / flen, fwd[2] / flen];
                                            // right = normalize(f x [0,1,0]) = normalize([-fz, 0, fx])
                                            let rlen = (f[2] * f[2] + f[0] * f[0]).sqrt().max(1e-6);
                                            let r = [-f[2] / rlen, 0.0, f[0] / rlen];
                                            // up = r x f
                                            let u = [
                                                r[1] * f[2] - r[2] * f[1],
                                                r[2] * f[0] - r[0] * f[2],
                                                r[0] * f[1] - r[1] * f[0],
                                            ];
                                            let d = [
                                                target.pos[0] as f64 + 0.5 - hit.point[0],
                                                target.pos[1] as f64 + 0.5 - hit.point[1],
                                                target.pos[2] as f64 + 0.5 - hit.point[2],
                                            ];
                                            let sx = d[0] * r[0] + d[1] * r[1] + d[2] * r[2];
                                            let sy = d[0] * u[0] + d[1] * u[1] + d[2] * u[2];
                                            let deg = sx.atan2(sy).to_degrees().rem_euclid(360.0);
                                            let frame = ((deg / 22.5).round() as usize) % 16;
                                            st.active_helper_arrow = Some(frame);
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }

        // Draw exact 1:1 3D Value Box on the single aimed Creative Motor dial face (`00_06_motor_box.png`
        // & user reference screenshot — NEVER clutters other faces with floating numbers!).
        if let Some(lm) = st.value_ui.last_motor {
            if let Some(rec) = st.kinetics.nodes.get(&lm.pos) {
                let rpm = rec.source_rpm;
                let cam = event.view.camera;
                let chosen = if aimed_motor_now {
                    lm.active_face.or_else(|| {
                        // Aiming at motor rails/casing (e.g. Goggles check): pick single most camera-facing dial face
                        Dir::ALL
                            .into_iter()
                            .filter(|&d| {
                                lm.motor_facing
                                    .is_none_or(|mf| value_settings::motor_side_active(mf, d))
                            })
                            .filter_map(|d| {
                                let c = value_settings::value_box_center(lm.pos, lm.motor_facing, d);
                                let fv = d.vector();
                                let dot = (cam[0] - c[0]) * fv[0] as f64
                                    + (cam[1] - c[1]) * fv[1] as f64
                                    + (cam[2] - c[2]) * fv[2] as f64;
                                (dot > 0.02).then_some((d, dot))
                            })
                            .max_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(d, _)| d)
                    })
                } else {
                    lm.last_active_face
                };
                if let Some(face_dir) = chosen {
                    let active = aimed_motor_now && lm.active_face == Some(face_dir);
                    value_settings::draw_world_value_box(
                        event.draw,
                        lm.pos,
                        lm.motor_facing,
                        face_dir,
                        rpm,
                        active,
                    );
                }
            }
        }
    }

    fn mouse_button_pre(&self, host: &mut dyn ClientHost, event: &mut MouseButtonPreEvent) -> Flow {
        if event.button == 1 && !event.pressed {
            // When our ValueSettingsScreen is open, let `screen_mouse_button_released_pre` handle
            // the release so it reads `event.screen.mouse` at the exact release coordinate!
            if host.mod_screen() == Some("create") {
                return Flow::Continue;
            }
            if let Ok(mut st) = state().lock() {
                st.value_ui.holding = None;
                if let Some(panel) = st.value_ui.panel.take() {
                    st.kinetics.set_motor_rpm(panel.pos, panel.hovered.to_rpm());
                    st.kinetics.recompute();
                    st.value_ui.close_requested = true;
                }
            }
        }
        Flow::Continue
    }

    fn key_mapping_pre(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut KeyMappingPreEvent<'_>,
    ) -> Flow {
        if event.mapping == "key.use" && !event.pressed {
            if let Ok(mut st) = state().lock() {
                st.value_ui.holding = None;
                if let Some(panel) = st.value_ui.panel.take() {
                    st.kinetics.set_motor_rpm(panel.pos, panel.hovered.to_rpm());
                    st.kinetics.recompute();
                    st.value_ui.close_requested = true;
                }
            }
        }
        Flow::Continue
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        let use_down = host
            .mapping("key.use")
            .ok()
            .flatten()
            .is_some_and(|m| m.down)
            || host
                .mapping_physical_down("key.use")
                .ok()
                .flatten()
                .unwrap_or(false)
            || host.is_key_down("key.mouse.right");
        let in_world = host.current_screen().is_none();
        let holding_wrench = host
            .local_held_stack(Hand::Main)
            .and_then(|st| resolve_item_id(host, st.item()))
            .as_deref()
            == Some("create:wrench");

        // Check if aiming directly at an active Creative Motor / Speed Controller Value Box!
        let aimed_box = if in_world && !holding_wrench {
            host.crosshair_target().and_then(|t| match t {
                CrosshairTarget::Block {
                    pos,
                    hit,
                    state: bs,
                    ..
                } => {
                    let s = host.block_state_string(bs)?;
                    let parsed = parse_state_str(&s);
                    let bpos = [pos.x, pos.y, pos.z];
                    let (is_controller, motor_facing, face_dir) =
                        value_box_face(parsed.id, parsed.facing, hit.face)?;
                    if !value_settings::hit_value_box(bpos, motor_facing, face_dir, hit.point) {
                        return None;
                    }
                    Some((
                        bpos,
                        is_controller,
                        parsed.id.to_owned(),
                        parsed.axis.map(str::to_owned),
                        parsed.facing.map(str::to_owned),
                        parsed.powered.map(str::to_owned),
                        parsed.top_shaft.map(str::to_owned),
                        parsed.bottom_shaft.map(str::to_owned),
                    ))
                }
                _ => None,
            })
        } else {
            None
        };

        let mut open_screen = false;
        let mut close_screen = false;
        let mut flame_spawns: Vec<([f64; 3], [f64; 3], bool)> = Vec::new();
        let mut flame_keys: (Option<ParticleKey>, Option<ParticleKey>) = (None, None);
        let mut item_bursts: Vec<([f64; 3], String, u32, bool)> = Vec::new();
        let mut tick_seed: u64 = 0;

        if let Ok(mut st) = state().lock() {
            tick_seed = st.tick_counter;
            flame_keys = (st.flame_particle_key, st.soul_flame_particle_key);
            if st.value_ui.close_requested {
                st.value_ui.close_requested = false;
                close_screen = true;
            }

            // Countdown 8-tick ValueBox linger when player looks away from Creative Motor (`motor_value_world.rs`!)
            let looking_at_last_motor = st.value_ui.last_motor.is_some_and(|lm| {
                matches!(
                    host.crosshair_target(),
                    Some(CrosshairTarget::Block { pos, .. })
                        if [pos.x, pos.y, pos.z] == lm.pos
                )
            });
            if !looking_at_last_motor {
                if let Some(lm) = st.value_ui.last_motor.as_mut() {
                    if lm.ticks_left > 0 {
                        lm.ticks_left -= 1;
                        lm.active_face = None;
                    } else {
                        st.value_ui.last_motor = None;
                    }
                }
            }

            // Drain queued 36-flame outward burst from Coal/Blaze Cake feeding (`02_23_burner_lit.png`!)
            for (bpos, soul) in std::mem::take(&mut st.pending_flame_bursts) {
                for i in 0..36u32 {
                    let a = i as f64 * 2.399_963;
                    let r = 0.28 + ((i * 7) % 10) as f64 * 0.042;
                    let y_off = 0.12 + ((i * 11) % 10) as f64 * 0.088;
                    let spd = 0.025 + ((i * 5) % 7) as f64 * 0.010;
                    let vy = 0.018 + ((i * 3) % 6) as f64 * 0.012;
                    flame_spawns.push((
                        [
                            bpos[0] as f64 + 0.5 + a.cos() * r,
                            bpos[1] as f64 + y_off,
                            bpos[2] as f64 + 0.5 + a.sin() * r,
                        ],
                        [a.cos() * spd, vy, a.sin() * spd],
                        soul,
                    ));
                }
            }

            // Drain queued item-crush / mixer-vortex / over-speed wood-break particle bursts!
            item_bursts = std::mem::take(&mut st.pending_item_particles);

            // Emit continuous lively flames around lit Blaze Burners every 2 ticks (`02_23_burner_lit.png`!)
            if st.tick_counter % 2 == 0 {
                let t = st.tick_counter as f64;
                for (&bpos, brec) in &st.burners {
                    if brec.burner.heat >= Heat::Fading {
                        for k in 0..2 {
                            let phase = t * 1.3 + bpos[0] as f64 * 0.7 + k as f64 * 3.1;
                            let r = 0.38 + (phase * 0.7).sin().abs() * 0.16;
                            let ox = phase.cos() * r;
                            let oz = phase.sin() * r;
                            let oy = 0.18 + (phase * 0.9).sin().abs() * 0.52;
                            flame_spawns.push((
                                [
                                    bpos[0] as f64 + 0.5 + ox,
                                    bpos[1] as f64 + oy,
                                    bpos[2] as f64 + 0.5 + oz,
                                ],
                                [ox * 0.04, 0.035, oz * 0.04],
                                brec.burner.heat >= Heat::Seething,
                            ));
                        }
                    }
                }
            }

            if let Some(panel) = st.value_ui.panel.as_mut() {
                panel.ticks = panel.ticks.saturating_add(1);
                if panel.sound_cooldown > 0 {
                    panel.sound_cooldown -= 1;
                }
                if use_down {
                    panel.saw_use_down = true;
                } else if panel.saw_use_down {
                    let chosen_pos = panel.pos;
                    let chosen_rpm = panel.hovered.to_rpm();
                    st.value_ui.panel = None;
                    st.kinetics.set_motor_rpm(chosen_pos, chosen_rpm);
                    st.kinetics.recompute();
                    close_screen = true;
                } else if host.mod_screen() != Some("create") && panel.ticks > 2 {
                    st.value_ui.panel = None;
                }
            } else if use_down {
                if let Some((bpos, is_controller, id, axis, facing, powered, top_s, bot_s)) =
                    aimed_box
                {
                    if !st.kinetics.nodes.contains_key(&bpos) {
                        st.kinetics.set_block(
                            bpos,
                            &id,
                            axis.as_deref(),
                            facing.as_deref(),
                            powered.as_deref(),
                            top_s.as_deref(),
                            bot_s.as_deref(),
                        );
                        st.kinetics.recompute();
                    }
                    let ticks = match st.value_ui.holding.as_mut() {
                        Some(h) if h.pos == bpos => {
                            h.ticks = h.ticks.saturating_add(1);
                            h.ticks
                        }
                        _ => {
                            st.value_ui.holding = Some(Holding {
                                pos: bpos,
                                is_controller,
                                ticks: 1,
                            });
                            1
                        }
                    };
                    if ticks >= 5 {
                        let cur_rpm = st
                            .kinetics
                            .nodes
                            .get(&bpos)
                            .map(|n| n.source_rpm)
                            .unwrap_or(16.0);
                        st.value_ui.holding = None;
                        st.value_ui.panel = Some(Panel {
                            pos: bpos,
                            is_controller,
                            ticks: 0,
                            hovered: Setting::from_rpm(cur_rpm),
                            sound_cooldown: 0,
                            saw_use_down: false,
                            initial_mouse: None,
                            cursor_moved: false,
                        });
                        open_screen = true;
                    }
                } else {
                    st.value_ui.holding = None;
                }
            } else {
                st.value_ui.holding = None;
            }
        }

        // Emit real vanilla `minecraft:flame` / `minecraft:soul_fire_flame` particles via `add_particle`!
        for (pos, vel, soul) in flame_spawns {
            let key_opt = if soul { flame_keys.1 } else { flame_keys.0 };
            if let Some(key) = key_opt {
                let opts = ParticleOptions::simple(key);
                host.add_particle(&opts, pos, vel);
            } else {
                host.flame_particle(pos, soul);
            }
        }

        // Emit real vanilla/Create item-crumb & water-splash particle bursts on Client!
        for (origin, item_id, count, vortex) in item_bursts {
            if let Some(stack) = make_stack(host, &item_id, 1) {
                if let Some(opts) = host.item_particle_options(&stack) {
                    for i in 0..count {
                        let a = (tick_seed as f64 * 0.9 + i as f64 * 2.399_963)
                            .rem_euclid(std::f64::consts::TAU);
                        let spd = if vortex { 0.14 } else { 0.11 };
                        let vy = if vortex { 0.24 } else { 0.14 };
                        let r = if vortex { 0.22 } else { 0.12 };
                        let p = [
                            origin[0] + a.cos() * r,
                            origin[1] + ((i % 3) as f64) * 0.06,
                            origin[2] + a.sin() * r,
                        ];
                        let vel = [a.cos() * spd, vy, a.sin() * spd];
                        host.add_particle(&opts, p, vel);
                    }
                }
            }
        }

        if open_screen {
            host.mod_screen_open("create");
        } else if close_screen && host.mod_screen() == Some("create") {
            host.mod_screen_close("create");
        }
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if host.mod_screen() != Some("create") {
            return;
        }
        let shift = host.is_key_down("key.keyboard.left.shift")
            || host.is_key_down("key.keyboard.right.shift");
        let pitch_to_play = state().lock().ok().and_then(|mut st| {
            let panel = st.value_ui.panel.as_mut()?;
            value_settings::draw_screen(panel, event.draw, event.screen, shift)
        });
        if let Some(pitch) = pitch_to_play {
            play_ui_click(host, pitch);
        }
    }

    fn screen_mouse_button_released_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseButtonReleasedPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some("create") || event.button != 1 {
            return Flow::Continue;
        }
        let shift = host.is_key_down("key.keyboard.left.shift")
            || host.is_key_down("key.keyboard.right.shift");
        let mut confirmed = false;
        if let Ok(mut st) = state().lock() {
            if let Some(mut panel) = st.value_ui.panel.take() {
                // Always sync hovered from the exact release mouse coordinate so fast flicks and
                // automated `drag-at` gestures never miss the final selected RPM!
                value_settings::sync_hovered_from_screen(&mut panel, event.screen, shift);
                st.kinetics.set_motor_rpm(panel.pos, panel.hovered.to_rpm());
                st.kinetics.recompute();
                st.value_ui.close_requested = true;
                confirmed = true;
            }
        }
        if confirmed {
            play_ui_click(host, 1.35);
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn screen_mouse_scrolled_pre(
        &self,
        host: &dyn ClientHost,
        event: &mut ScreenMouseScrolledPreEvent<'_>,
    ) -> Flow {
        if host.mod_screen() != Some("create") {
            return Flow::Continue;
        }
        let dy = event.scroll[1];
        if dy.abs() < 1e-4 {
            return Flow::Continue;
        }
        let shift = host.is_key_down("key.keyboard.left.shift")
            || host.is_key_down("key.keyboard.right.shift");
        let step = if shift { 16 } else { 1 };
        let pitch_opt = state().lock().ok().and_then(|mut st| {
            let panel = st.value_ui.panel.as_mut()?;
            let cur = panel.hovered.to_rpm().round() as i32;
            let next = (cur + if dy > 0.0 { step } else { -step }).clamp(-256, 256);
            let next = if next == 0 {
                if dy > 0.0 { 1 } else { -1 }
            } else {
                next
            };
            panel.hovered = Setting::from_rpm(next as f32);
            panel.cursor_moved = false; // keep scrolled setting until mouse actually moves again
            panel.initial_mouse = Some(event.screen.mouse);
            Some(1.15 + (panel.hovered.value as f32 / 256.0) * (1.5 - 1.15))
        });
        if let Some(pitch) = pitch_opt {
            play_ui_click(host, pitch);
            Flow::Cancel
        } else {
            Flow::Continue
        }
    }

    fn screen_closing(&self, host: &dyn ClientHost, _event: &mut ScreenClosingEvent<'_>) {
        if host.mod_screen() == Some("create") {
            if let Ok(mut st) = state().lock() {
                st.value_ui.panel = None;
                st.value_ui.holding = None;
                st.value_ui.close_requested = false;
            }
        }
    }

    /// In-world HUD:
    /// 1. Creative Motor Value Box hover prompt (`Generated Speed in RPM` / `Click and hold to edit`)
    ///    — takes priority when aiming directly at the Value Box even while wearing Goggles!
    /// 2. Basin Contents Goggles tooltip (`Basin Contents:` / items / `Water 1,000mB`)
    /// 3. Engineer's Goggles Kinetic Overlay (`Generator Stats:`, `Kinetic Stats:`, `Kinetic Network Stats:`)
    fn render_gui_post(&self, host: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        if host.current_screen().is_some() {
            return;
        }
        let Some(CrosshairTarget::Block {
            pos,
            hit,
            state: bs,
            ..
        }) = host.crosshair_target()
        else {
            if let Ok(mut st) = state().lock() {
                st.goggles_hud.hover_frames = 0;
            }
            return;
        };
        let Some(s) = host.block_state_string(bs) else {
            return;
        };
        let parsed = parse_state_str(&s);
        let bpos = [pos.x, pos.y, pos.z];
        let goggles_key = goggles_item_key(host);

        // 0. Exact Create 6.0.10 Placement Helper directional white arrow right on the crosshair
        //    (`00_27_overspeed.png`, `01_36_cog_helper2.png` using `placement_indicator.png`!)
        let helper_arrow = state()
            .lock()
            .ok()
            .and_then(|st| st.active_helper_arrow);
        if let Some(frame) = helper_arrow {
            let [sw, sh] = event.draw.size();
            let src = [0.0, (frame as f32) * 16.0, 16.0, 16.0];
            let dst = [(sw * 0.5).floor() - 8.0, (sh * 0.5).floor() - 8.0, 16.0, 16.0];
            if !event
                .draw
                .sprite("create:gui/placement_indicator", src, dst, None)
            {
                let _ = event
                    .draw
                    .sprite("create:placement_indicator", src, dst, None);
            }
        }

        // 1. Exact 1:1 `vid_actual` 00:05-00:13: aiming right on the recessed Value Box ALWAYS
        //    shows `Generated Speed in RPM / Click and hold to edit` and suppresses Goggles;
        //    aiming elsewhere on the Creative Motor shows `Generator Stats:`!
        if let Some((is_controller, motor_facing, face_dir)) =
            value_box_face(parsed.id, parsed.facing, hit.face)
        {
            if value_settings::hit_value_box(bpos, motor_facing, face_dir, hit.point) {
                value_settings::draw_hover_prompt(event.draw, is_controller);
                if let Ok(mut st) = state().lock() {
                    st.goggles_hud.hover_frames = 0;
                }
                return;
            }
        }

        // 2. Basin Contents Goggles Tooltip (`vid_actual` 02:29-02:51!)
        if parsed.id == "create:basin" {
            if let Ok(mut st) = state().lock() {
                let wear = st.wearing_goggles;
                let basin_clone = st.storage.basins.get(&bpos).cloned();
                if let Some(basin) = basin_clone {
                    goggles_hud::draw_basin_goggles_overlay(
                        &mut st.goggles_hud,
                        event.draw,
                        goggles_key,
                        &basin,
                        wear,
                    );
                } else {
                    st.goggles_hud.hover_frames = 0;
                }
            }
            return;
        }

        // 3. Kinetic Blocks Goggles Tooltip (`Generator Stats:` / `Kinetic Stats:` / `Kinetic Network Stats:`)
        if is_kinetic_block(parsed.id) {
            if let Ok(mut st) = state().lock() {
                if !st.kinetics.nodes.contains_key(&bpos) {
                    st.kinetics.set_block_ext(
                        bpos,
                        parsed.id,
                        parsed.axis,
                        parsed.facing,
                        parsed.powered,
                        parsed.top_shaft,
                        parsed.bottom_shaft,
                        parsed.extension,
                    );
                    st.kinetics.recompute();
                }
                if let Some(rec) = st.kinetics.nodes.get(&bpos).cloned() {
                    let wear = st.wearing_goggles;
                    goggles_hud::draw_goggles_overlay(
                        &mut st.goggles_hud,
                        event.draw,
                        goggles_key,
                        &rec,
                        wear,
                    );
                }
            }
        } else if let Ok(mut st) = state().lock() {
            st.goggles_hud.hover_frames = 0;
        }
    }

    fn living_equipment_change(
        &self,
        host: &mut dyn ServerHost,
        event: &mut LivingEquipmentChangeEvent<'_>,
    ) {
        if event.kind == "minecraft:player" && event.slot == "head" {
            let goggles_key = goggles_item_key(host);
            let now_wearing = event
                .to
                .is_some_and(|stack| goggles_key == Some(stack.item()));
            if let Ok(mut st) = state().lock() {
                st.wearing_goggles = now_wearing;
            }
        }
    }

    fn block_changed(&self, level: &dyn LevelHost, event: &mut BlockChangedEvent) {
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let meta = level.block_states();
        let Ok(id) = meta.name(event.new.block()) else {
            return;
        };
        let axis = event.new.property(&meta, "axis").ok().flatten();
        let facing = event.new.property(&meta, "facing").ok().flatten();
        let powered = event.new.property(&meta, "powered").ok().flatten();
        let top_shaft = event.new.property(&meta, "top_shaft").ok().flatten();
        let bottom_shaft = event.new.property(&meta, "bottom_shaft").ok().flatten();
        let extension = event.new.property(&meta, "extension").ok().flatten();
        let blaze = event.new.property(&meta, "blaze").ok().flatten();
        if let Ok(mut st) = state().lock() {
            st.kinetics.set_block_ext(
                pos,
                id,
                axis,
                facing,
                powered,
                top_shaft,
                bottom_shaft,
                extension,
            );
            if id != "create:depot" {
                st.storage.depots.remove(&pos);
            }
            if id == "create:basin" {
                st.known_basins.insert(pos);
                if let Some(below) = st.burners.get_mut(&[pos[0], pos[1] - 1, pos[2]]) {
                    below.above_basin = true;
                }
            } else {
                st.known_basins.remove(&pos);
                st.storage.basins.remove(&pos);
                if let Some(below) = st.burners.get_mut(&[pos[0], pos[1] - 1, pos[2]]) {
                    below.above_basin = false;
                }
            }
            if id == "create:blaze_burner" {
                let above_basin = st.known_basins.contains(&[pos[0], pos[1] + 1, pos[2]]);
                sync_burner_record(&mut st, pos, blaze, facing, above_basin);
            } else {
                st.burners.remove(&pos);
            }
        }
    }

    fn right_click_block(
        &self,
        host: HostSide,
        event: &mut RightClickBlockEvent<'_>,
    ) -> Flow {
        if event.click.hand != Hand::Main {
            return Flow::Continue;
        }

        // CRITICAL 1:1 FIX: Also cancel on `LogicalSide::Client` for Basin buckets, Blaze Burner
        // fuel, Hand Crank, Depot, and Placement Helpers so vanilla `BucketItem.use()` NEVER
        // spills a vanilla water/lava block outside the Basin!
        if event.click.side == LogicalSide::Client {
            let HostSide::Client(client) = host else {
                return Flow::Continue;
            };
            let sneaking = client.is_key_down("key.keyboard.left.shift");
            let Some(level) = client.client_session().client_level() else {
                return Flow::Continue;
            };
            let Some(bs) = level.block_state(client, event.click.pos) else {
                return Flow::Continue;
            };
            let Some(state_str) = client.block_state_string(bs) else {
                return Flow::Continue;
            };
            let parsed = parse_state_str(&state_str);
            let held_id = event
                .click
                .stack
                .and_then(|s| resolve_item_id(client, s.item()));

            if !sneaking && parsed.id == "create:basin" {
                match held_id.as_deref() {
                    Some("minecraft:water_bucket" | "minecraft:lava_bucket" | "minecraft:bucket") => {
                        if let Ok(mut st) = state().lock() {
                            st.last_basin_bucket_tick = st.tick_counter;
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                    Some(item_id)
                        if !matches!(
                            item_id,
                            "create:wrench"
                                | "create:basin"
                                | "create:mechanical_mixer"
                                | "create:mechanical_press"
                                | "create:blaze_burner"
                        ) =>
                    {
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                    None => {
                        let has_items = state()
                            .lock()
                            .ok()
                            .and_then(|st| st.storage.basins.get(&event.click.pos).map(|b| !b.items.is_empty()))
                            .unwrap_or(false);
                        if has_items {
                            *event.cancellation_result = InteractionResult::Success;
                            return Flow::Cancel;
                        }
                    }
                    _ => {}
                }
            }
            if !sneaking && parsed.id == "create:blaze_burner" {
                if let Some(stack) = event.click.stack {
                    let is_fuel = held_id.as_deref().is_some_and(|id| {
                        matches!(
                            id,
                            "create:blaze_cake"
                                | "create:creative_blaze_cake"
                                | "minecraft:coal"
                                | "minecraft:charcoal"
                                | "minecraft:coal_block"
                                | "minecraft:blaze_rod"
                                | "minecraft:lava_bucket"
                        )
                    }) || client.item_burn_time(stack.item()).unwrap_or(0) > 0;
                    if is_fuel {
                        let is_soul = matches!(
                            held_id.as_deref(),
                            Some("create:blaze_cake" | "create:creative_blaze_cake")
                        );
                        if let Ok(mut st) = state().lock() {
                            st.pending_flame_bursts.push((event.click.pos, is_soul));
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                }
            }
            if parsed.id == "create:hand_crank" || parsed.id == "create:depot" {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            return Flow::Continue;
        }

        let HostSide::Server(server) = host else {
            return Flow::Continue;
        };
        let pos = event.click.pos;
        let Some(level) = server.levels().list_levels().into_iter().next() else {
            return Flow::Continue;
        };
        let Some(bs) = level.block_state(server, pos) else {
            return Flow::Continue;
        };
        let Some(state_str) = server.block_state_string(bs) else {
            return Flow::Continue;
        };
        let parsed = parse_state_str(&state_str);
        let block_id = parsed.id.to_owned();
        let axis_owned = parsed.axis.map(str::to_owned);
        let facing_owned = parsed.facing.map(str::to_owned);
        let powered_owned = parsed.powered.map(str::to_owned);
        let top_shaft_owned = parsed.top_shaft.map(str::to_owned);
        let bottom_shaft_owned = parsed.bottom_shaft.map(str::to_owned);
        let blaze_owned = parsed.blaze.map(str::to_owned);

        let held_key = event.click.stack.map(|s| s.item());
        let held_id: Option<String> = held_key.and_then(|k| resolve_item_id(server, k));

        let player = server.player(event.click.player);
        let sneaking = player
            .as_ref()
            .and_then(|p| p.is_secondary_use_active(server))
            .unwrap_or(false);

        // 0. Exact 1:1 Create Placement Helpers (`Cogwheel` / `Large Cogwheel` / `Shaft`)
        if !sneaking {
            if let Some(held) = held_id.as_deref() {
                if matches!(held, "create:cogwheel" | "create:large_cogwheel" | "create:shaft") {
                    if let Some(hit_dir) = Dir::from_vector(event.click.hit.face) {
                        let target_axis = axis_owned
                            .as_deref()
                            .map(axis_from_str)
                            .unwrap_or(Axis::Y);
                        let target_opt = state().lock().ok().and_then(|st| {
                            compute_helper(
                                held,
                                pos,
                                &block_id,
                                target_axis,
                                event.click.hit.point,
                                hit_dir,
                                &st.kinetics,
                                |p| {
                                    level
                                        .block_state(server, p)
                                        .and_then(|b| server.block_state_string(b))
                                        .map(|s| is_replaceable_state(&s))
                                        .unwrap_or(false)
                                },
                            )
                        });
                        if let Some(target) = target_opt {
                            let place_str = format!(
                                "{}[axis={},waterlogged=false]",
                                target.block_id,
                                target.axis.name()
                            );
                            if let Some(new_state) = server
                                .block_state_id(&place_str)
                                .or_else(|| {
                                    server.block_state_id(&format!(
                                        "{}[axis={}]",
                                        target.block_id,
                                        target.axis.name()
                                    ))
                                })
                            {
                                let _ = level.set_block(
                                    server,
                                    target.pos,
                                    new_state,
                                    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                                );
                                consume_held_in_survival(server, event.click.player, held);
                                *event.cancellation_result = InteractionResult::Success;
                                return Flow::Cancel;
                            }
                        }
                    }
                }
            }
        }

        // 1. Wrench rotates any kinetic block
        if held_id.as_deref() == Some("create:wrench") && is_kinetic_block(&block_id) {
            let new_str = if let Some(axis_val) = axis_owned.as_deref() {
                let next_axis = axis_next(axis_from_str(axis_val)).name();
                Some(replace_prop_in_state_str(&state_str, "axis", next_axis))
            } else if let Some(facing_val) = facing_owned.as_deref() {
                let horiz_only = matches!(
                    block_id.as_str(),
                    "create:mechanical_press" | "create:blaze_burner"
                );
                let next_f = next_dir(dir_from_str(facing_val), horiz_only).name();
                Some(replace_prop_in_state_str(&state_str, "facing", next_f))
            } else {
                None
            };
            if let Some(ns) = new_str {
                if let Some(new_state) = server.block_state_id(&ns) {
                    let _ = level.set_block(
                        server,
                        pos,
                        new_state,
                        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                    );
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
        }

        // 2. Blaze Burner fuel feeding (`vid_actual` 02:13-02:24!)
        if block_id == "create:blaze_burner" && !sneaking {
            if let (Some(item_key), Some(item_id)) = (held_key, held_id.as_deref()) {
                let is_creative_cake = item_id == "create:creative_blaze_cake";
                let candidate = if item_id == "create:blaze_cake" {
                    Candidate {
                        fuel: Fuel::Special,
                        burn_time: 3200,
                    }
                } else {
                    let furnace_time = server.item_burn_time(item_key).unwrap_or_else(|| {
                        match item_id {
                            "minecraft:coal" | "minecraft:charcoal" => 1600,
                            "minecraft:coal_block" => 16000,
                            "minecraft:blaze_rod" => 2400,
                            "minecraft:lava_bucket" => 20000,
                            s if s.ends_with("_planks") || s.ends_with("_log") => 300,
                            _ => 0,
                        }
                    });
                    if furnace_time > 0 {
                        Candidate {
                            fuel: Fuel::Normal,
                            burn_time: furnace_time,
                        }
                    } else {
                        Candidate {
                            fuel: Fuel::None,
                            burn_time: 0,
                        }
                    }
                };

                if is_creative_cake || candidate.fuel != Fuel::None {
                    let above_basin = level
                        .block_state(server, [pos[0], pos[1] + 1, pos[2]])
                        .and_then(|b| server.block_state_string(b))
                        .is_some_and(|s| s.starts_with("create:basin"));
                    let mut new_heat_opt: Option<Heat> = None;
                    let accepted = if let Ok(mut st) = state().lock() {
                        sync_burner_record(
                            &mut st,
                            pos,
                            blaze_owned.as_deref().or(Some("smouldering")),
                            facing_owned.as_deref(),
                            above_basin,
                        );
                        if let Some(rec) = st.burners.get_mut(&pos) {
                            if rec.burner.heat == Heat::None {
                                rec.burner.heat = Heat::Smouldering;
                            }
                            if is_creative_cake {
                                rec.burner.apply_creative(|h| new_heat_opt = Some(h));
                                true
                            } else {
                                rec.burner
                                    .insert(candidate, true, false, |h| new_heat_opt = Some(h))
                            }
                        } else {
                            false
                        }
                    } else {
                        false
                    };

                    if accepted {
                        let target_heat = new_heat_opt.unwrap_or(if candidate.fuel == Fuel::Special {
                            Heat::Seething
                        } else {
                            Heat::Kindled
                        });
                        // Queue exact 20-flame particle burst on Coal / Blaze Cake feeding (`02_23_burner_lit.png`!)
                        if let Ok(mut st) = state().lock() {
                            st.pending_flame_bursts
                                .push((pos, target_heat >= Heat::Seething));
                        }
                        let ns = replace_prop_in_state_str(
                            &state_str,
                            "blaze",
                            heat_to_str(target_heat),
                        );
                        if let Some(new_state) = server.block_state_id(&ns) {
                            let _ = level.set_block(
                                server,
                                pos,
                                new_state,
                                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                            );
                        }
                        let _ = level.play_sound(
                            server,
                            "minecraft:entity.blaze.ambient",
                            [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5],
                            SoundSource::Blocks,
                            0.3,
                            1.1,
                        );
                        if !is_creative_cake {
                            consume_held_in_survival(server, event.click.player, item_id);
                            if item_id == "minecraft:lava_bucket" {
                                if let Some(p) = player.as_ref() {
                                    if !p.is_creative(server).unwrap_or(false) {
                                        if let Some(empty) = make_stack(server, "minecraft:bucket", 1)
                                        {
                                            let _ = p.give_stack(server, empty);
                                        }
                                    }
                                }
                            }
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                }
            }
        }

        // 3. Hand Crank: spin! (Shift = reverse)
        if block_id == "create:hand_crank" {
            if let Ok(mut st) = state().lock() {
                if !st.kinetics.nodes.contains_key(&pos) {
                    st.kinetics.set_block(
                        pos,
                        &block_id,
                        axis_owned.as_deref(),
                        facing_owned.as_deref(),
                        powered_owned.as_deref(),
                        top_shaft_owned.as_deref(),
                        bottom_shaft_owned.as_deref(),
                    );
                }
                st.kinetics.crank(pos, sneaking);
                st.kinetics.recompute();
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 4. Depot: place or take item (for Mechanical Press)
        if block_id == "create:depot" {
            if let Ok(mut st) = state().lock() {
                if let Some(item_id) = held_id.clone() {
                    if !st.storage.depots.contains_key(&pos) {
                        st.storage.depots.insert(
                            pos,
                            HeldItem {
                                item_id: item_id.clone(),
                                count: 1,
                            },
                        );
                        drop(st);
                        consume_held_in_survival(server, event.click.player, &item_id);
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                } else if let Some(held) = st.storage.depots.remove(&pos) {
                    drop(st);
                    if let (Some(p), Some(stack)) =
                        (player, make_stack(server, &held.item_id, held.count))
                    {
                        let _ = p.give_stack(server, stack);
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
        }

        // 5. Basin: Water/Lava Bucket pouring, empty bucket filling, item insertion & extraction (`vid_actual` 02:28-02:53!)
        if block_id == "create:basin" && !sneaking {
            if let Ok(mut st) = state().lock() {
                st.known_basins.insert(pos);
                match held_id.as_deref() {
                    Some("minecraft:water_bucket") => {
                        st.last_basin_bucket_tick = st.tick_counter;
                        let basin = st.storage.basins.entry(pos).or_default();
                        let added = basin.add_fluid("minecraft:water", 1000);
                        drop(st);
                        if added {
                            let _ = level.play_sound(
                                server,
                                "minecraft:item.bucket.empty",
                                [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5],
                                SoundSource::Blocks,
                                1.0,
                                1.0,
                            );
                            if let Some(p) = player.as_ref() {
                                if !p.is_creative(server).unwrap_or(false) {
                                    consume_held_in_survival(
                                        server,
                                        event.click.player,
                                        "minecraft:water_bucket",
                                    );
                                    if let Some(empty) = make_stack(server, "minecraft:bucket", 1) {
                                        let _ = p.give_stack(server, empty);
                                    }
                                }
                            }
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                    Some("minecraft:lava_bucket") => {
                        st.last_basin_bucket_tick = st.tick_counter;
                        let basin = st.storage.basins.entry(pos).or_default();
                        let added = basin.add_fluid("minecraft:lava", 1000);
                        drop(st);
                        if added {
                            let _ = level.play_sound(
                                server,
                                "minecraft:item.bucket.empty_lava",
                                [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5],
                                SoundSource::Blocks,
                                1.0,
                                1.0,
                            );
                            if let Some(p) = player.as_ref() {
                                if !p.is_creative(server).unwrap_or(false) {
                                    consume_held_in_survival(
                                        server,
                                        event.click.player,
                                        "minecraft:lava_bucket",
                                    );
                                    if let Some(empty) = make_stack(server, "minecraft:bucket", 1) {
                                        let _ = p.give_stack(server, empty);
                                    }
                                }
                            }
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                    Some("minecraft:bucket") => {
                        let taken = st
                            .storage
                            .basins
                            .get_mut(&pos)
                            .and_then(|b| b.take_fluid(1000));
                        if let Some(fid) = taken {
                            st.last_basin_bucket_tick = st.tick_counter;
                            drop(st);
                            let (bucket_id, snd) = match fid.as_str() {
                                "minecraft:lava" => {
                                    ("minecraft:lava_bucket", "minecraft:item.bucket.fill_lava")
                                }
                                _ => ("minecraft:water_bucket", "minecraft:item.bucket.fill"),
                            };
                            let _ = level.play_sound(
                                server,
                                snd,
                                [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5],
                                SoundSource::Blocks,
                                1.0,
                                1.0,
                            );
                            if let Some(p) = player.as_ref() {
                                if !p.is_creative(server).unwrap_or(false) {
                                    consume_held_in_survival(
                                        server,
                                        event.click.player,
                                        "minecraft:bucket",
                                    );
                                }
                                if let Some(filled) = make_stack(server, bucket_id, 1) {
                                    let _ = p.give_stack(server, filled);
                                }
                            }
                            *event.cancellation_result = InteractionResult::Success;
                            return Flow::Cancel;
                        }
                    }
                    Some(item_id)
                        if !matches!(
                            item_id,
                            "create:wrench"
                                | "create:basin"
                                | "create:mechanical_mixer"
                                | "create:mechanical_press"
                                | "create:blaze_burner"
                        ) =>
                    {
                        let id_owned = item_id.to_owned();
                        st.storage.basins.entry(pos).or_default().add_item(&id_owned, 1);
                        drop(st);
                        consume_held_in_survival(server, event.click.player, &id_owned);
                        let _ = level.play_sound(
                            server,
                            "minecraft:entity.item.pickup",
                            [pos[0] as f64 + 0.5, pos[1] as f64 + 0.6, pos[2] as f64 + 0.5],
                            SoundSource::Blocks,
                            0.3,
                            1.2,
                        );
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                    None => {
                        let popped = st
                            .storage
                            .basins
                            .get_mut(&pos)
                            .and_then(|b| b.items.pop());
                        if let Some(held) = popped {
                            drop(st);
                            if let (Some(p), Some(stack)) =
                                (player, make_stack(server, &held.item_id, held.count))
                            {
                                let _ = p.give_stack(server, stack);
                            }
                            let _ = level.play_sound(
                                server,
                                "minecraft:entity.item.pickup",
                                [pos[0] as f64 + 0.5, pos[1] as f64 + 0.6, pos[2] as f64 + 0.5],
                                SoundSource::Blocks,
                                0.35,
                                1.35,
                            );
                            *event.cancellation_result = InteractionResult::Success;
                            return Flow::Cancel;
                        }
                    }
                    _ => {}
                }
            }
        }

        // 6. Encasing Shafts & Cogwheels + Manual Item Application
        if let Some(item_id) = held_id.as_deref() {
            let encased = match (block_id.as_str(), item_id) {
                ("create:shaft", "create:andesite_casing") => Some("create:andesite_encased_shaft"),
                ("create:shaft", "create:brass_casing") => Some("create:brass_encased_shaft"),
                ("create:cogwheel", "create:andesite_casing") => {
                    Some("create:andesite_encased_cogwheel")
                }
                ("create:cogwheel", "create:brass_casing") => Some("create:brass_encased_cogwheel"),
                ("create:large_cogwheel", "create:andesite_casing") => {
                    Some("create:andesite_encased_large_cogwheel")
                }
                ("create:large_cogwheel", "create:brass_casing") => {
                    Some("create:brass_encased_large_cogwheel")
                }
                _ => None,
            };
            if let Some(target_block) = encased {
                let axis = axis_owned.as_deref().unwrap_or("y");
                let target_str = format!("{target_block}[axis={axis}]");
                if let Some(new_state) = server
                    .block_state_id(&target_str)
                    .or_else(|| server.block_state_id(target_block))
                {
                    let _ = level.set_block(
                        server,
                        pos,
                        new_state,
                        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                    );
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }

            if let Some(out_block) = recipes::item_application_result(&block_id, item_id) {
                if let Some(new_state) = server.block_state_id(out_block) {
                    let _ = level.set_block(
                        server,
                        pos,
                        new_state,
                        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                    );
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
        }

        // 7. Millstone: mill held item while spinning
        if block_id == "create:millstone" {
            if let Some(item_id) = held_id.as_deref() {
                let rpm = state()
                    .lock()
                    .ok()
                    .and_then(|st| st.kinetics.nodes.get(&pos).map(|n| n.rpm.abs()))
                    .unwrap_or(0.0);
                if rpm > 0.1 {
                    if let Some((out_id, out_count)) = recipes::milling_result(item_id) {
                        if let (Some(p), Some(stack)) =
                            (player, make_stack(server, out_id, out_count))
                        {
                            let _ = p.give_stack(server, stack);
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                }
            }
        }

        Flow::Continue
    }

    /// Suppress vanilla `BucketItem.use()` when pouring into or filling from a `create:basin`
    /// so zero vanilla water/lava ever spills outside the Basin!
    fn right_click_item(
        &self,
        host: HostSide,
        event: &mut RightClickItemEvent<'_>,
    ) -> Flow {
        let held_id = match host {
            HostSide::Client(client) => {
                // Also check if crosshair is directly on a create:basin!
                let looking_at_basin = matches!(
                    client.crosshair_target(),
                    Some(CrosshairTarget::Block { state: bs, .. })
                        if client
                            .block_state_string(bs)
                            .is_some_and(|s| s.starts_with("create:basin"))
                );
                let id = resolve_item_id(client, event.click.stack.item());
                if looking_at_basin
                    && matches!(
                        id.as_deref(),
                        Some("minecraft:water_bucket" | "minecraft:lava_bucket" | "minecraft:bucket")
                    )
                {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                id
            }
            HostSide::Server(server) => resolve_item_id(server, event.click.stack.item()),
        };

        if matches!(
            held_id.as_deref(),
            Some("minecraft:water_bucket" | "minecraft:lava_bucket" | "minecraft:bucket")
        ) {
            let just_used_basin = state()
                .lock()
                .ok()
                .is_some_and(|st| st.tick_counter.saturating_sub(st.last_basin_bucket_tick) <= 2);
            if just_used_basin {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
        }
        Flow::Continue
    }

    fn server_tick(&self, host: &mut dyn ServerHost, _event: &mut ServerTickEvent<'_>) {
        let Some(overworld) = host.levels().list_levels().into_iter().next() else {
            return;
        };

        let mut breaks: Vec<[i32; 3]> = Vec::new();
        let mut burner_state_updates: Vec<([i32; 3], Heat)> = Vec::new();
        let mut spawns: Vec<([f64; 3], &'static str, u32, [f64; 3])> = Vec::new();
        let mut sounds: Vec<(&'static str, [f64; 3], f32, f32)> = Vec::new();
        let mut discards: Vec<mod_api::EntityRef> = Vec::new();
        let mut stack_updates: Vec<(mod_api::EntityRef, ItemStack)> = Vec::new();

        // Snapshot all live dropped item entities ONCE for Basin pickup + Mechanical Press ground pressing!
        let world_items: Vec<(mod_api::EntityRef, ItemStack, [f64; 3])> = overworld
            .item_entities(host)
            .unwrap_or_default()
            .into_iter()
            .filter_map(|(ent, stack)| {
                let pos = ent.position(host)?;
                Some((ent, stack, pos))
            })
            .collect();

        if let Ok(mut st) = state().lock() {
            st.tick_counter = st.tick_counter.wrapping_add(1);

            // 1. Automatic saved-world scanner around player (33x17x33, 2 layers/tick)
            if let Some(ppos) = st.camera_pos {
                let cell = [ppos[0] >> 3, ppos[1] >> 3, ppos[2] >> 3];
                if st.last_scan_cell != Some(cell) {
                    st.last_scan_cell = Some(cell);
                    st.pending_scans.push(ScanJob {
                        center: ppos,
                        dy: -8,
                    });
                }
            }

            if let Some((c, mut cur_dy)) = st.pending_scans.first().map(|j| (j.center, j.dy)) {
                for _ in 0..2 {
                    if cur_dy > 8 {
                        break;
                    }
                    let y = c[1] + cur_dy;
                    for dx in -16..=16 {
                        for dz in -16..=16 {
                            let pos = [c[0] + dx, y, c[2] + dz];
                            if let Some(bs) = overworld.block_state(host, pos) {
                                if let Some(s) = host.block_state_string(bs) {
                                    if s.starts_with("create:") {
                                        let p = parse_state_str(&s);
                                        if is_kinetic_block(p.id) {
                                            st.kinetics.set_block_ext(
                                                pos,
                                                p.id,
                                                p.axis,
                                                p.facing,
                                                p.powered,
                                                p.top_shaft,
                                                p.bottom_shaft,
                                                p.extension,
                                            );
                                        }
                                        if p.id == "create:basin" {
                                            st.known_basins.insert(pos);
                                        } else if p.id == "create:blaze_burner" {
                                            let above = overworld
                                                .block_state(host, [pos[0], pos[1] + 1, pos[2]])
                                                .and_then(|b| host.block_state_string(b))
                                                .is_some_and(|st_s| st_s.starts_with("create:basin"));
                                            sync_burner_record(
                                                &mut st, pos, p.blaze, p.facing, above,
                                            );
                                        }
                                    } else {
                                        if st.kinetics.nodes.remove(&pos).is_some() {
                                            st.kinetics.dirty = true;
                                        }
                                        st.known_basins.remove(&pos);
                                        st.burners.remove(&pos);
                                    }
                                }
                            }
                        }
                    }
                    cur_dy += 1;
                }
                if cur_dy > 8 {
                    st.pending_scans.remove(0);
                } else if let Some(job) = st.pending_scans.first_mut() {
                    job.dy = cur_dy;
                }
            }

            // 2. Exact 1:1 Water Wheel & Large Water Wheel flow scoring (`create_engine::waterwheel`)!
            if st.tick_counter % 5 == 0 {
                let wheels: Vec<([i32; 3], Axis, bool)> = st
                    .kinetics
                    .nodes
                    .iter()
                    .filter_map(|(&p, n)| match n.block_id.as_str() {
                        "create:water_wheel" => Some((p, n.axis, false)),
                        "create:large_water_wheel" => Some((p, n.axis, true)),
                        _ => None,
                    })
                    .collect();
                for (wpos, axis, large) in wheels {
                    let score = engine::waterwheel::flow_score(axis, large, |offset| {
                        let npos = [
                            wpos[0] + offset[0],
                            wpos[1] + offset[1],
                            wpos[2] + offset[2],
                        ];
                        if let Some(bs) = overworld.block_state(host, npos) {
                            if let Some(s) = host.block_state_string(bs) {
                                if s.starts_with("minecraft:bubble_column") {
                                    let drag = s.contains("drag=true");
                                    return [0.0, if drag { -1.0 } else { 1.0 }, 0.0];
                                }
                            }
                        }
                        if let Some(v) = overworld.fluid_flow(host, npos) {
                            [v.x, v.y, v.z]
                        } else {
                            [0.0, 0.0, 0.0]
                        }
                    });
                    st.kinetics.set_water_wheel_flow(wpos, score);
                }
            }

            // 3. Tick Hand Cranks, CrankMotion, FlywheelMotion, and solve dirty kinetic networks
            //    + collect any over-speed (> 256 RPM) / conflicting blocks to break!
            breaks = st.kinetics.tick_sources();
            for &bpos in &breaks {
                st.pending_item_particles.push((
                    [bpos[0] as f64 + 0.5, bpos[1] as f64 + 0.5, bpos[2] as f64 + 0.5],
                    "create:cogwheel".to_owned(),
                    14,
                    false,
                ));
            }

            // 4. Tick Blaze Burners (`create_engine::burner`)
            for (&bpos, brec) in st.burners.iter_mut() {
                brec.burner
                    .tick(|new_heat| burner_state_updates.push((bpos, new_heat)));
            }

            // 5. Automatic Dropped-Item Pickup into Basins (`vid_actual` 02:35-02:47!)
            let mut absorbed_indices: HashSet<usize> = HashSet::new();
            for (idx, (ent, stack, epos)) in world_items.iter().enumerate() {
                let candidates = [
                    [
                        epos[0].floor() as i32,
                        epos[1].floor() as i32,
                        epos[2].floor() as i32,
                    ],
                    [
                        epos[0].floor() as i32,
                        (epos[1] - 0.15).floor() as i32,
                        epos[2].floor() as i32,
                    ],
                ];
                let mut found_basin = None;
                for cpos in candidates {
                    let is_basin = st.known_basins.contains(&cpos)
                        || overworld
                            .block_state(host, cpos)
                            .and_then(|b| host.block_state_string(b))
                            .is_some_and(|s| s.starts_with("create:basin"));
                    if is_basin {
                        let fx = epos[0] - cpos[0] as f64;
                        let fy = epos[1] - cpos[1] as f64;
                        let fz = epos[2] - cpos[2] as f64;
                        if (-0.08..=1.08).contains(&fx)
                            && (-0.08..=1.08).contains(&fz)
                            && (0.0..=1.25).contains(&fy)
                        {
                            st.known_basins.insert(cpos);
                            found_basin = Some(cpos);
                            break;
                        }
                    }
                }
                if let Some(basin_pos) = found_basin {
                    if let Some(item_id) = resolve_item_with_state(host, &mut st, stack.item()) {
                        st.storage
                            .basins
                            .entry(basin_pos)
                            .or_default()
                            .add_item(&item_id, stack.count());
                        discards.push(*ent);
                        absorbed_indices.insert(idx);
                        sounds.push((
                            "minecraft:entity.item.pickup",
                            [
                                basin_pos[0] as f64 + 0.5,
                                basin_pos[1] as f64 + 0.6,
                                basin_pos[2] as f64 + 0.5,
                            ],
                            0.25,
                            1.35,
                        ));
                    }
                }
            }

            // 6. Mechanical Presses: BOTH Depots AND Dropped Ground Item Entities (`vid_actual` 01:20-01:25!)
            let presses: Vec<([i32; 3], f32)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|(_, n)| n.block_id == "create:mechanical_press" && n.rpm.abs() > 0.1)
                .map(|(&p, n)| (p, n.rpm.abs()))
                .collect();

            for (ppos, rpm) in presses {
                let depot_pos = [ppos[0], ppos[1] - 2, ppos[2]];
                let has_depot_recipe = st
                    .storage
                    .depots
                    .get(&depot_pos)
                    .and_then(|h| recipes::pressing_result(&h.item_id))
                    .is_some();

                // Look for pressable dropped item entities directly beneath this press!
                let mut ground_match: Option<(usize, &str, u32)> = None;
                if !has_depot_recipe {
                    for (idx, (_ent, stack, epos)) in world_items.iter().enumerate() {
                        if absorbed_indices.contains(&idx) {
                            continue;
                        }
                        if epos[0] >= ppos[0] as f64
                            && epos[0] <= ppos[0] as f64 + 1.0
                            && epos[2] >= ppos[2] as f64
                            && epos[2] <= ppos[2] as f64 + 1.0
                            && epos[1] >= ppos[1] as f64 - 1.35
                            && epos[1] <= ppos[1] as f64 - 0.02
                        {
                            if let Some(item_id) =
                                resolve_item_with_state(host, &mut st, stack.item())
                            {
                                if let Some((out_id, out_count)) =
                                    recipes::pressing_result(&item_id)
                                {
                                    ground_match = Some((idx, out_id, out_count));
                                    break;
                                }
                            }
                        }
                    }
                }

                let input_ready = has_depot_recipe || ground_match.is_some();
                let target_mode = if has_depot_recipe {
                    PressMode::Belt
                } else {
                    PressMode::World
                };

                let mut press_action = PressAction::None;
                if let Some(node) = st.kinetics.nodes.get_mut(&ppos) {
                    node.prev_press_ticks = node.press_cycle.ticks;
                    press_action = node.press_cycle.tick(rpm, input_ready);
                    if press_action == PressAction::Started {
                        node.press_mode = target_mode;
                    }
                }

                if press_action == PressAction::Press {
                    let pitch = 1.2 + (rpm / 256.0).clamp(0.0, 1.0) * 0.4;
                    sounds.push((
                        "minecraft:block.anvil.land",
                        [ppos[0] as f64 + 0.5, ppos[1] as f64 - 0.8, ppos[2] as f64 + 0.5],
                        0.28,
                        pitch,
                    ));
                    if has_depot_recipe {
                        if let Some(held) = st.storage.depots.remove(&depot_pos) {
                            st.pending_item_particles.push((
                                [
                                    depot_pos[0] as f64 + 0.5,
                                    depot_pos[1] as f64 + 0.92,
                                    depot_pos[2] as f64 + 0.5,
                                ],
                                held.item_id.clone(),
                                12,
                                false,
                            ));
                            if let Some((out_id, out_count)) =
                                recipes::pressing_result(&held.item_id)
                            {
                                spawns.push((
                                    [
                                        depot_pos[0] as f64 + 0.5,
                                        depot_pos[1] as f64 + 0.95,
                                        depot_pos[2] as f64 + 0.5,
                                    ],
                                    out_id,
                                    out_count,
                                    [0.0, 0.08, 0.0],
                                ));
                            }
                        }
                    } else if let Some((idx, out_id, out_count)) = ground_match {
                        let (ent, ref stack, epos) = world_items[idx];
                        absorbed_indices.insert(idx);
                        if let Some(in_id) = resolve_item_with_state(host, &mut st, stack.item()) {
                            st.pending_item_particles.push((
                                [epos[0], epos[1] + 0.1, epos[2]],
                                in_id,
                                12,
                                false,
                            ));
                        }
                        if stack.count() > 1 {
                            if let Some(smaller) = stack.clone().shrink(1) {
                                stack_updates.push((ent, smaller));
                            } else {
                                discards.push(ent);
                            }
                        } else {
                            discards.push(ent);
                        }
                        spawns.push((
                            [epos[0], epos[1] + 0.1, epos[2]],
                            out_id,
                            out_count,
                            [0.0, 0.14, 0.0],
                        ));
                    }
                }
            }

            // 7. Mechanical Mixers: Exact Heated Check + Keep Output Inside Basin (`vid_actual` 02:47-02:53!)
            let mixers: Vec<([i32; 3], f32)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|(_, n)| n.block_id == "create:mechanical_mixer" && n.rpm.abs() >= 30.0)
                .map(|(&p, n)| (p, n.rpm.abs()))
                .collect();

            for (mpos, rpm) in mixers {
                let basin_pos = [mpos[0], mpos[1] - 2, mpos[2]];
                let burner_pos = [mpos[0], mpos[1] - 3, mpos[2]];
                let heated = st
                    .burners
                    .get(&burner_pos)
                    .is_some_and(|b| b.burner.heat >= Heat::Kindled)
                    || overworld
                        .block_state(host, burner_pos)
                        .and_then(|bs| host.block_state_string(bs))
                        .map(|s| {
                            s.contains("blaze=kindled")
                                || s.contains("blaze=seething")
                                || s.starts_with("minecraft:fire")
                                || s.starts_with("minecraft:campfire")
                        })
                        .unwrap_or(false);

                let has_recipe = st
                    .storage
                    .basins
                    .get(&basin_pos)
                    .and_then(|basin| recipes::mixing_result(basin, heated))
                    .is_some();

                let mut completed = false;
                let mut submerged_mixing = false;
                let hold_needed = ((512.0 / rpm.max(30.0)) * 2.5).clamp(14.0, 42.0) as u32;
                if let Some(node) = st.kinetics.nodes.get_mut(&mpos) {
                    if has_recipe {
                        node.mixing = true;
                        if node.mixer_progress < 1.0 {
                            node.mixer_progress = (node.mixer_progress + 0.16).min(1.0);
                        } else {
                            submerged_mixing = true;
                            node.mixer_hold_ticks += 1;
                            if node.mixer_hold_ticks >= hold_needed {
                                node.mixer_hold_ticks = 0;
                                node.mixing = false;
                                completed = true;
                            }
                        }
                    } else {
                        node.mixer_hold_ticks = 0;
                        node.mixing = false;
                        if node.mixer_progress > 0.0 {
                            node.mixer_progress = (node.mixer_progress - 0.14).max(0.0);
                        }
                    }
                }

                // Emit Create's iconic swirling ingredient & water splash particles while submerged (`02_50_mixer_running.png`!)
                if submerged_mixing && st.tick_counter % 2 == 0 {
                    let origin = [
                        basin_pos[0] as f64 + 0.5,
                        basin_pos[1] as f64 + 0.85,
                        basin_pos[2] as f64 + 0.5,
                    ];
                    let mut splash_items: Vec<String> = Vec::new();
                    if let Some(basin) = st.storage.basins.get(&basin_pos) {
                        for h in &basin.items {
                            if h.count > 0 {
                                splash_items.push(h.item_id.clone());
                            }
                        }
                        if basin.fluid.as_ref().is_some_and(|(f, a)| f == "minecraft:water" && *a > 0)
                        {
                            splash_items.push("minecraft:blue_ice".to_owned());
                        }
                    }
                    for item_id in splash_items {
                        st.pending_item_particles.push((origin, item_id, 3, true));
                    }
                }

                if completed {
                    let matched = st
                        .storage
                        .basins
                        .get(&basin_pos)
                        .and_then(|basin| recipes::mixing_result(basin, heated));
                    if let Some(m) = matched {
                        if let Some(basin) = st.storage.basins.get_mut(&basin_pos) {
                            for (in_id, mut need) in m.inputs {
                                basin.items.retain_mut(|h| {
                                    if h.item_id == in_id && need > 0 {
                                        let take = h.count.min(need);
                                        h.count -= take;
                                        need -= take;
                                    }
                                    h.count > 0
                                });
                            }
                            if let Some((_fid, fneed)) = m.fluid_input {
                                let _ = basin.take_fluid(fneed);
                            }
                            // Exact 1:1 Create behavior (`vid_actual` 02:50-02:53):
                            // output stays inside the Basin (visible in Goggles & right-click to collect)!
                            if let Some((out_id, out_count)) = m.out_item {
                                basin.add_item(out_id, out_count);
                            }
                            if let Some((out_fid, out_amt)) = m.out_fluid {
                                let _ = basin.add_fluid(out_fid, out_amt);
                            }
                        }
                        sounds.push((
                            "minecraft:block.bubble_column.whirlpool_ambient",
                            [mpos[0] as f64 + 0.5, mpos[1] as f64 - 1.2, mpos[2] as f64 + 0.5],
                            0.65,
                            if rpm < 65.0 { 0.85 } else { 1.4 },
                        ));
                    }
                }
            }
        }

        // Execute world writes cleanly outside the mutex lock!
        for bpos in breaks {
            let _ = overworld.destroy_block(host, bpos, true, None, false);
            let _ = overworld.play_sound(
                host,
                "minecraft:block.wood.break",
                [bpos[0] as f64 + 0.5, bpos[1] as f64 + 0.5, bpos[2] as f64 + 0.5],
                SoundSource::Blocks,
                1.0,
                0.9,
            );
        }

        for (bpos, new_heat) in burner_state_updates {
            if let Some(bs) = overworld.block_state(host, bpos) {
                if let Some(s) = host.block_state_string(bs) {
                    if s.starts_with("create:blaze_burner") {
                        let ns = replace_prop_in_state_str(&s, "blaze", heat_to_str(new_heat));
                        if let Some(new_state) = host.block_state_id(&ns) {
                            let _ = overworld.set_block(
                                host,
                                bpos,
                                new_state,
                                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                            );
                        }
                    }
                }
            }
        }

        for ent in discards {
            let _ = ent.discard(host);
        }

        for (ent, stack) in stack_updates {
            if let Some(item_ent) = host.item_entity(ent) {
                let _ = item_ent.set_stack(host, stack);
            }
        }

        for (pos, out_id, out_count, motion) in spawns {
            if let Some(stack) = make_stack(host, out_id, out_count) {
                let _ = overworld.spawn_item_with_motion(
                    host,
                    pos[0],
                    pos[1],
                    pos[2],
                    stack,
                    motion,
                    10,
                );
            }
        }

        for (snd, pos, vol, pitch) in sounds {
            let _ = overworld.play_sound(host, snd, pos, SoundSource::Blocks, vol, pitch);
        }
    }
}
