mod belt_hooks;
mod belts;
mod chute_hooks;
mod chutes;
mod engine;
mod frame_clock;
mod funnel_hooks;
mod funnels;
mod tunnel_hooks;
mod tunnels;
mod goggles_hud;
mod persistence;
mod placement_helpers;
mod recipes;
mod recipes_data;
mod render;
mod saw;
mod saw_recipes;
mod value_settings;
mod world_kinetics;
pub use engine::*;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::engine::burner::{Burner, Candidate, Fuel, Heat};
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::{Action as PressAction, PressMode};
use mod_api::{BlockShapeKind, HostBlockStates};
use mod_api::{
    BlockChangedEvent, BlockMetadata, BlockPart, BlockState, BlockUpdateFlags, ChunkLoadEvent, ClientHost,
    ClientResourcesReloadedEvent, ClientSetupEvent, ClientTickPostEvent, CrosshairTarget,
    Direction, Flow, Hand, Hooks, Host, HostSide, Identifier, InteractionResult, ItemKey,
    ItemStack, KeyMappingPreEvent, LevelDimension, LevelHost, LevelTickPostEvent, LevelTickPreEvent, LivingEquipmentChangeEvent,
    LogicalSide,
    MouseButtonPreEvent, ParticleKey, ParticleOptions, PlacementSource, Registrar,
    RegistrationContext, RenderGuiPostEvent, RightClickBlockEvent, RightClickItemEvent,
    ScreenClosingEvent, ScreenMouseButtonReleasedPreEvent, ScreenMouseScrolledPreEvent,
    ScreenRenderPostEvent, ServerHost, ServerStoppedEvent, ServerTickEvent, ServerTickPhase, SoundPlay, SoundSource,
    StandaloneModelsEvent, StateForPlacementEvent, SubmitCustomGeometryEvent, WorldRenderView, WorldSaveStartEvent,
};

use goggles_hud::GogglesHudState;
use placement_helpers::{cog_size_of_id, cog_survives, compute_helper};
use recipes::{FluidContainerState, HeldItem, MachineStorage};
use render::{BurnerRecord, CreateModels, MovingPiston, STANDALONE_MODEL_IDS};
use value_settings::{Holding, LastAimedMotor, Panel, Setting, ValueBoxTarget, ValueUiState};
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
    known_millstones: HashSet<[i32; 3]>,
    drills: HashMap<[i32; 3], (i32, i32)>,
    /// Tracks active break-crack overlay `(target_pos, breaker_id)` for each Mechanical Drill
    drill_break_targets: HashMap<[i32; 3], ([i32; 3], i32)>,
    fan_item_timers: HashMap<[i32; 3], u32>,
    piston_cooldowns: HashMap<[i32; 3], u32>,
    moving_pistons: HashMap<[i32; 3], MovingPiston>,
    pending_tank_sync: HashSet<[i32; 3]>,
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
    /// Registered vanilla particle keys for `add_particle`
    flame_particle_key: Option<ParticleKey>,
    soul_flame_particle_key: Option<ParticleKey>,
    splash_particle_key: Option<ParticleKey>,
    cloud_particle_key: Option<ParticleKey>,
    smoke_particle_key: Option<ParticleKey>,
    /// Queued 28-flame Blaze Burner fuel bursts `(pos, soul)` emitted on next client tick
    pending_flame_bursts: Vec<([i32; 3], bool)>,
    /// Queued radial item-crumb particle bursts `(origin, item_id, count, upward_vortex)`
    pending_item_particles: Vec<([f64; 3], String, u32, bool)>,
    /// Queued directional fan / spout particles `(pos, vel, kind)` (`0`=cloud, `1`=splash, `2`=flame, `3`=smoke, `4`=soul_flame)
    pending_env_particles: Vec<([f64; 3], [f64; 3], u8)>,
    belts: belts::BeltWorld<ItemStack>,
    belt_random: belt_hooks::BeltRandom,
    /// First shaft picked with a Belt Connector, per player.
    belt_first: HashMap<u128, [i32; 3]>,
    dust_particle_key: Option<ParticleKey>,
    funnels: funnel_hooks::Funnels,
    tunnels: tunnels::Tunnels<ItemStack>,
    /// Blocks changed since the last server tick, for tunnels and belt covers beside them.
    changed_blocks: Vec<[i32; 3]>,
    /// Stacks that broken brass tunnels were distributing.
    dropped_stacks: Vec<([i32; 3], engine::transport::Stack<ItemStack>)>,
    /// What a broken machine held.
    dropped_items: Vec<([i32; 3], HeldItem)>,
    /// Filter slot changes made on the client, applied by the next server tick.
    pending_filters: Vec<([i32; 3], funnel_hooks::FilterChange)>,
    /// Items that just arrived in a chute, for a crumb on the client.
    chute_crumbs: Vec<([i32; 3], ItemStack)>,
    chute_random: belt_hooks::BeltRandom,
    air_particle_key: Option<ParticleKey>,
    server_clock: frame_clock::ServerClock,
    smooth_time: frame_clock::SmoothTime,
    /// Not stopped by `/tick freeze`.
    world_running: bool,
    saves: persistence::Saves,
}

fn state() -> &'static Mutex<CreateState> {
    static STATE: OnceLock<Mutex<CreateState>> = OnceLock::new();
    STATE.get_or_init(|| Mutex::new(CreateState::default()))
}

impl CreateState {
    /// Drops every machine of a world that has closed, or the next one opened would have them.
    fn forget_world(&mut self) {
        self.kinetics = KineticWorld::default();
        self.storage = MachineStorage::default();
        self.burners.clear();
        self.known_basins.clear();
        self.known_millstones.clear();
        self.drills.clear();
        self.drill_break_targets.clear();
        self.fan_item_timers.clear();
        self.piston_cooldowns.clear();
        self.moving_pistons.clear();
        self.pending_tank_sync.clear();
        self.last_scan_cell = None;
        self.pending_scans.clear();
        self.belts = belts::BeltWorld::default();
        self.belt_first.clear();
        self.funnels = funnel_hooks::Funnels::default();
        self.tunnels = tunnels::Tunnels::default();
        self.changed_blocks.clear();
        self.dropped_stacks.clear();
        self.dropped_items.clear();
        self.chute_crumbs.clear();
        self.pending_filters.clear();
        self.saves = persistence::Saves::default();
    }

    /// `ValueSettingsClient.startInteractionWith`, for a filter slot with an amount to set.
    fn start_filter_hold(&mut self, host: &dyn mod_api::Host, pos: [i32; 3]) {
        let above_belt = self.belts.segment([pos[0], pos[1] - 1, pos[2]]).is_some();
        let has_amount = self
            .funnels
            .get(pos)
            .is_some_and(|f| f.count_visible(host, above_belt))
            || self.storage.chutes.get(pos).is_some_and(|c| c.count_visible());
        if has_amount && self.value_ui.filter_hold.is_none() {
            self.value_ui.filter_hold = Some((pos, 0));
        }
    }

    /// Applies what the value settings screen was left on.
    fn confirm_panel(&mut self, panel: Panel) {
        if let value_settings::Board::Filter { .. } = panel.board {
            let change = funnel_hooks::FilterChange::Amount {
                count: panel.hovered.value.max(1) as u32,
                up_to: panel.hovered.row == 0,
            };
            self.pending_filters.push((panel.pos, change));
        } else if panel.board == value_settings::Board::Tunnel {
            let mode = tunnels::Mode::from_index(panel.hovered.value);
            self.pending_filters.push((panel.pos, funnel_hooks::FilterChange::TunnelMode(mode)));
        } else {
            self.kinetics.set_motor_rpm(panel.pos, panel.hovered.to_rpm());
            self.kinetics.recompute();
        }
    }
}

/// The funnel whose filter slot is under the crosshair.
fn aimed_filter_slot(host: &dyn ClientHost) -> Option<([i32; 3], funnels::FunnelState)> {
    let CrosshairTarget::Block {
        pos, hit, state, ..
    } = host.crosshair_target()?
    else {
        return None;
    };
    let funnel = funnels::FunnelState::from_state(&host.block_state_string(state)?)?;
    let pos = [pos.x, pos.y, pos.z];
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    funnel
        .hits_slot(Dir::from_vector(hit.face)?, local)
        .then_some((pos, funnel))
}

/// The Smart Chute whose filter slot is under the crosshair.
fn aimed_chute_slot(host: &dyn ClientHost) -> Option<[i32; 3]> {
    let CrosshairTarget::Block {
        pos, hit, state, ..
    } = host.crosshair_target()?
    else {
        return None;
    };
    let chute = chutes::ChuteState::from_state(&host.block_state_string(state)?)?;
    let pos = [pos.x, pos.y, pos.z];
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    chute.hits_slot(Dir::from_vector(hit.face)?, local).then_some(pos)
}

/// The Mechanical Saw whose filter slot is under the crosshair.
fn aimed_saw_slot(host: &dyn ClientHost) -> Option<[i32; 3]> {
    let CrosshairTarget::Block {
        pos, hit, state, ..
    } = host.crosshair_target()?
    else {
        return None;
    };
    let pos = [pos.x, pos.y, pos.z];
    let aimed = saw::hits_filter_slot(&host.block_state_string(state)?, pos, hit.point);
    (aimed && !host.is_key_down("key.keyboard.left.shift")).then_some(pos)
}

/// The tunnel slot under the crosshair.
fn aimed_tunnel_slot(host: &dyn ClientHost) -> Option<([i32; 3], tunnel_hooks::TunnelClick)> {
    let CrosshairTarget::Block {
        pos, hit, state: block, ..
    } = host.crosshair_target()?
    else {
        return None;
    };
    let tunnel = tunnels::TunnelState::from_state(&host.block_state_string(block)?)?;
    let pos = [pos.x, pos.y, pos.z];
    let distributes =
        state().lock().ok()?.tunnels.get(pos).is_some_and(|t| t.has_distribution());
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    let slot =
        tunnel_hooks::aimed_slot(tunnel, distributes, Dir::from_vector(hit.face)?, local)?;
    Some((pos, slot))
}

/// Runs `f` with the state locked and the host writable, then handles the block changes `f` caused.
fn with_state(
    host: &mut dyn ServerHost,
    f: impl FnOnce(&mut dyn ServerHost, &mut CreateState),
) {
    funnel_hooks::begin_deferring();
    if let Ok(mut st) = state().lock() {
        f(host, &mut st);
    }
    finish_deferring(host);
}

/// The level machines run in. It is not open while everyone is elsewhere.
fn overworld(host: &dyn ServerHost) -> Option<mod_api::LevelRef> {
    host.levels()
        .list_levels()
        .into_iter()
        .find(|level| level.dimension() == mod_api::DimensionKey::OVERWORLD)
}

fn finish_deferring(host: &dyn ServerHost) {
    use mod_api::HostBlockStates;
    for (dimension, pos, old, new) in funnel_hooks::end_deferring() {
        apply_block_change(&host.block_states(), dimension, pos, old, new);
    }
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
    axis_along_first: Option<&'a str>,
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
            axis_along_first: None,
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
        axis_along_first: None,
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
                "axis_along_first" => out.axis_along_first = Some(v),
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
            // The selected slot, or else the off hand.
            const OFF_HAND: u32 = 40;
            let Some(wanted) = make_stack(server, held_item_id, 1) else {
                return;
            };
            let slots = p.inventory_slots(server).unwrap_or_default();
            let hands = [p.selected_slot(server).map(|s| s as u32), Some(OFF_HAND)];
            for hand in hands.into_iter().flatten() {
                let held = slots.iter().find(|(slot, _)| *slot == hand);
                if let Some((_, stack)) = held.filter(|(_, s)| s.item() == wanted.item()) {
                    let left = if stack.count() > 1 { stack.clone().shrink(1) } else { None };
                    let _ = p.set_inventory_slot(server, hand, left);
                    return;
                }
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
    "create:piston_extension_pole",
    "create:mechanical_piston",
    "create:sticky_mechanical_piston",
    "create:stressometer",
    "create:speedometer",
    "create:mechanical_pump",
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
            "create:mechanical_saw" => {
                // `DirectionalAxisKineticBlock` and `SawBlock.getStateForPlacement`.
                let facing = if sneaking { look } else { look.opposite() };
                let side = |a: Dir, b: Dir| ports[a as usize] || ports[b as usize];
                let (x, z) = (side(Dir::East, Dir::West), side(Dir::North, Dir::South));
                let along_first = match facing.axis() {
                    Axis::Y if x != z => x,
                    Axis::Y => horiz.axis() == Axis::X,
                    a => a == Axis::Z,
                };
                let flipped = facing.axis() == Axis::Y && matches!(horiz, Dir::South | Dir::East);
                for (key, value) in [
                    ("facing", facing.name()),
                    ("axis_along_first", if along_first { "true" } else { "false" }),
                    ("flipped", if flipped { "true" } else { "false" }),
                ] {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            "create:water_wheel"
            | "create:mechanical_drill"
            | "create:deployer"
            | "create:encased_fan" => {
                let by_chute = (block == "create:encased_fan")
                    .then(|| chute_hooks::fan_facing(level, dest, face))
                    .flatten();
                let facing = if let Some(facing) = by_chute {
                    facing
                } else if !sneaking {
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
            "create:piston_extension_pole" => {
                // Exact 1:1 `PistonExtensionPoleBlock.java:122`:
                // `facing = context.getClickedFace().getOpposite()` so clicking the back of a piston
                // or end of an existing pole snaps straight along its axis!
                if let Ok(ns) = s.with(&meta, "facing", face.opposite().name()) {
                    s = ns;
                }
            }
            "create:mechanical_piston"
            | "create:sticky_mechanical_piston"
            | "create:stressometer"
            | "create:speedometer" => {
                // Exact 1:1 `DirectionalAxisKineticBlock.java:48-90` & `GaugeBlock.java:63-97`:
                let facing = if matches!(block, "create:stressometer" | "create:speedometer") {
                    face
                } else if sneaking {
                    look
                } else {
                    look.opposite()
                };
                let face_axis = facing.axis();
                let mut along_first = if face_axis != Axis::Y {
                    face_axis == Axis::Z
                } else if matches!(block, "create:stressometer" | "create:speedometer") {
                    horiz.axis() != Axis::X
                } else {
                    horiz.axis() == Axis::X
                };
                // Snap perpendicular shaft axis to an adjacent kinetic shaft port if present!
                if let Some(pref) = engine::placement::preferred(ports) {
                    if pref.axis() != face_axis {
                        along_first = match face_axis {
                            Axis::X => pref.axis() == Axis::Y,
                            Axis::Y => pref.axis() == Axis::X,
                            Axis::Z => pref.axis() == Axis::X,
                        };
                    }
                }
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
                if let Ok(ns) = s.with(
                    &meta,
                    "axis_along_first",
                    if along_first { "true" } else { "false" },
                ) {
                    s = ns;
                }
            }
            "create:mechanical_pump" => {
                let facing = if sneaking { look } else { look.opposite() };
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            _ => return None,
        }

        Some(Some(s))
    }
}

/// Returns `Some((is_controller, target, hit_dir))` when looking at an active Value Box face
/// of a Creative Motor (`motor_value_world.rs`) or Rotational Speed Controller (`SpeedControllerBlockEntity.java:136`).
fn value_box_face(
    block_id: &str,
    facing_opt: Option<&str>,
    axis_opt: Option<&str>,
    hit_face: [i32; 3],
) -> Option<(bool, ValueBoxTarget, Dir)> {
    let dir = Dir::from_vector(hit_face)?;
    match block_id {
        "create:creative_motor" => {
            let motor_facing = facing_opt.map(dir_from_str).unwrap_or(Dir::North);
            value_settings::motor_side_active(motor_facing, dir)
                .then_some((false, ValueBoxTarget::Motor(motor_facing), dir))
        }
        "create:rotation_speed_controller" => {
            let axis = axis_opt.map(axis_from_str).unwrap_or(Axis::X);
            value_settings::controller_side_active(axis, dir)
                .then_some((true, ValueBoxTarget::SpeedController(axis), dir))
        }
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

/// Follows a block change into every machine record.
fn apply_block_change(
    meta: &mod_api::BlockStates<'_>,
    dimension: LevelDimension,
    at: mod_api::BlockPos,
    old: BlockState,
    new: BlockState,
) {
    let pos = [at.x, at.y, at.z];
    let Ok(id) = meta.name(new.block()) else {
        return;
    };
    let axis = new.property(meta, "axis").ok().flatten();
    let facing = new.property(meta, "facing").ok().flatten();
    let powered = new.property(meta, "powered").ok().flatten();
    let top_shaft = new.property(meta, "top_shaft").ok().flatten();
    let bottom_shaft = new.property(meta, "bottom_shaft").ok().flatten();
    let extension = new.property(meta, "extension").ok().flatten();
    let blaze = new.property(meta, "blaze").ok().flatten();
    let axis_along_first = new.property(meta, "axis_along_first").ok().flatten();
    let old_id = meta.name(old.block()).ok();
    // The rest of the mod only simulates the first level, so belts do too.
    let belt = if id == "create:belt" {
        belts::BeltSegment::from_props(|key| new.property(meta, key).ok().flatten())
    } else {
        None
    };
    let funnel = funnels::FunnelState::from_props(id, |key| new.property(meta, key).ok().flatten());
    let tunnel =
        tunnels::TunnelState::from_props(id, |key| new.property(meta, key).ok().flatten());
    let chute = chutes::ChuteState::from_props(id, |key| new.property(meta, key).ok().flatten());
    if let Ok(mut st) = state().lock() {
        if dimension == LevelDimension::Overworld {
            if let Some(held) = st.storage.chutes.set_state(pos, chute) {
                st.dropped_stacks.push((pos, held));
            }
            st.belts.set_state(pos, belt);
            st.funnels.set_state(pos, funnel);
            if let Some(held) = st.tunnels.set_state(pos, tunnel) {
                st.dropped_stacks.push((pos, held));
            }
            if !st.belts.is_empty() {
                st.changed_blocks.push(pos);
            }
        }
        st.kinetics.set_block_full(
            pos,
            id,
            axis,
            facing,
            powered,
            top_shaft,
            bottom_shaft,
            extension,
            axis_along_first,
        );
        if id == "create:fluid_tank" || old_id == Some("create:fluid_tank") {
            st.pending_tank_sync.insert(pos);
            st.pending_tank_sync.insert([pos[0], pos[1] - 1, pos[2]]);
            st.pending_tank_sync.insert([pos[0], pos[1] + 1, pos[2]]);
        }
        if id != "create:depot" {
            st.storage.depots.remove(&pos);
        }
        if id == "create:millstone" {
            st.known_millstones.insert(pos);
        } else {
            st.known_millstones.remove(&pos);
            st.storage.millstones.remove(&pos);
        }
        if id != "create:mechanical_drill" && id != saw::ID {
            st.drills.remove(&pos);
        }
        if id != saw::ID && let Some(mut saw) = st.storage.saws.remove(&pos) {
            st.dropped_items.extend(saw.take_all().into_iter().map(|h| (pos, h)));
        }
        if id != "create:item_drain" {
            st.storage.drains.remove(&pos);
        }
        if id == "create:fluid_tank" {
            st.storage
                .fluid_tanks
                .entry(pos)
                .or_insert_with(|| FluidContainerState::new(8000));
        } else if id == "create:creative_fluid_tank" {
            st.storage.fluid_tanks.entry(pos).or_insert_with(|| {
                let mut c = FluidContainerState::new(8000);
                c.creative = true;
                c
            });
        } else {
            st.storage.fluid_tanks.remove(&pos);
        }
        if id == "create:spout" {
            st.storage.spouts.entry(pos).or_default();
        } else {
            st.storage.spouts.remove(&pos);
        }
        if id == "create:deployer" {
            st.storage.deployers.entry(pos).or_default();
        } else {
            st.storage.deployers.remove(&pos);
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

/// Gives the block at `pos` the records its machine needs, and drops those of a machine that is
/// gone. Returns the name of a Create block.
fn adopt_block(
    host: &dyn Host,
    overworld: mod_api::LevelRef,
    st: &mut CreateState,
    pos: [i32; 3],
) -> Option<String> {
    if let Some(bs) = overworld.block_state(host, pos) {
        if let Some(s) = host.block_state_string(bs) {
            if s.starts_with("create:") {
                let p = parse_state_str(&s);
                if is_kinetic_block(p.id) {
                    st.kinetics.set_block_full(
                        pos,
                        p.id,
                        p.axis,
                        p.facing,
                        p.powered,
                        p.top_shaft,
                        p.bottom_shaft,
                        p.extension,
                        p.axis_along_first,
                    );
                }
                if let Some(belt) = belts::BeltSegment::from_state(&s) {
                    st.belts.set_state(pos, Some(belt));
                }
                st.funnels
                    .set_state(pos, funnels::FunnelState::from_state(&s));
                st.tunnels
                    .set_state(pos, tunnels::TunnelState::from_state(&s));
                st.storage
                    .chutes
                    .set_state(pos, chutes::ChuteState::from_state(&s));
                if p.id == "create:basin" {
                    st.known_basins.insert(pos);
                } else if p.id == "create:millstone" {
                    st.known_millstones.insert(pos);
                } else if p.id == "create:fluid_tank" {
                    st.storage
                        .fluid_tanks
                        .entry(pos)
                        .or_insert_with(|| FluidContainerState::new(8000));
                    st.pending_tank_sync.insert(pos);
                } else if p.id == "create:creative_fluid_tank" {
                    st.storage.fluid_tanks.entry(pos).or_insert_with(|| {
                        let mut c = FluidContainerState::new(8000);
                        c.creative = true;
                        c
                    });
                } else if p.id == "create:spout" {
                    st.storage.spouts.entry(pos).or_default();
                } else if p.id == "create:item_drain" {
                    st.storage
                        .drains
                        .entry(pos)
                        .or_insert_with(|| FluidContainerState::new(1500));
                } else if p.id == "create:deployer" {
                    st.storage.deployers.entry(pos).or_default();
                } else if p.id == "create:blaze_burner" {
                    let above = overworld
                        .block_state(host, [pos[0], pos[1] + 1, pos[2]])
                        .and_then(|b| host.block_state_string(b))
                        .is_some_and(|st_s| st_s.starts_with("create:basin"));
                    sync_burner_record(
                        st, pos, p.blaze, p.facing, above,
                    );
                }
                return Some(p.id.to_owned());
            } else {
                if st.kinetics.nodes.remove(&pos).is_some() {
                    st.kinetics.dirty = true;
                }
                st.known_basins.remove(&pos);
                st.burners.remove(&pos);
                st.funnels.set_state(pos, None);
                st.tunnels.set_state(pos, None);
                st.storage.chutes.set_state(pos, None);
            }
        }
    }
    None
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
        let funnel: Arc<dyn BlockPart> = Arc::new(funnel_hooks::FunnelPart);
        for id in funnel_hooks::FUNNEL_BLOCKS {
            let key = registrar.block_key(id);
            registrar.attach_block_part(key, "create_funnel", Arc::clone(&funnel));
        }
        let tunnel: Arc<dyn BlockPart> = Arc::new(tunnel_hooks::TunnelPart);
        for id in tunnel_hooks::TUNNEL_BLOCKS {
            let key = registrar.block_key(id);
            registrar.attach_block_part(key, "create_tunnel", Arc::clone(&tunnel));
        }
        let chute: Arc<dyn BlockPart> = Arc::new(chute_hooks::ChutePart);
        for id in chute_hooks::CHUTE_BLOCKS {
            let key = registrar.block_key(id);
            registrar.attach_block_part(key, "create_chute", Arc::clone(&chute));
        }
        let air_key = registrar.particle_key("create:air");
        let flame_key = registrar.particle_key("minecraft:flame");
        let soul_key = registrar.particle_key("minecraft:soul_fire_flame");
        let splash_key = registrar.particle_key("minecraft:splash");
        let cloud_key = registrar.particle_key("minecraft:cloud");
        let smoke_key = registrar.particle_key("minecraft:smoke");
        let dust_key = registrar.particle_key("minecraft:dust");
        if let Ok(mut st) = state().lock() {
            st.flame_particle_key = Some(flame_key);
            st.soul_flame_particle_key = Some(soul_key);
            st.splash_particle_key = Some(splash_key);
            st.cloud_particle_key = Some(cloud_key);
            st.smoke_particle_key = Some(smoke_key);
            st.dust_particle_key = Some(dust_key);
            st.air_particle_key = Some(air_key);
        }
    }

    fn register_particle_providers(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterParticleProvidersEvent<'_>,
    ) {
        event
            .providers
            .register("create:air".to_owned(), Arc::new(chute_hooks::AirProvider));
    }

    fn standalone_models(
        &self,
        _context: &RegistrationContext,
        event: &mut StandaloneModelsEvent<'_>,
    ) {
        for &id in STANDALONE_MODEL_IDS {
            event.models.push(id.to_owned());
        }
        event.models.extend(render::belt_model_ids());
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

        let view = event.view;
        let time = st
            .smooth_time
            .frame(view.game_time as f64 + f64::from(view.partial_tick));
        let view = &WorldRenderView::new(view.camera, time.fract() as f32, time.floor() as i64);
        let partial = st.server_clock.partial();

        // 1. Render all spinning Create kinetic machines & shafts with REAL world lighting!
        render::draw_kinetics(
            host,
            &st.models,
            &st.kinetics,
            &st.storage,
            view,
            partial,
            event.draw,
        );

        // 1b. Mechanical Belts and the items riding on them.
        render::draw_belts(host, &st.models, &st.kinetics, &st.belts, view, event.draw);
        {
            let CreateState {
                models,
                item_names,
                belts,
                ..
            } = &mut *st;
            render::draw_belt_items(host, models, item_names, belts, view, partial, event.draw);
        }
        {
            let CreateState {
                models,
                kinetics,
                storage,
                ..
            } = &mut *st;
            render::draw_saw_items(host, models, kinetics, storage, view, partial, event.draw);
        }
        {
            let CreateState {
                models,
                item_names,
                funnels,
                belts,
                ..
            } = &mut *st;
            render::draw_funnels(
                host,
                models,
                item_names,
                funnels,
                |pos| belts.segment(pos).is_some(),
                view,
                partial,
                event.draw,
            );
        }

        {
            let CreateState {
                models,
                item_names,
                tunnels,
                ..
            } = &mut *st;
            render::draw_tunnels(host, models, item_names, tunnels, view, partial, event.draw);
        }
        {
            let CreateState {
                models,
                item_names,
                storage,
                ..
            } = &mut *st;
            let chutes = &storage.chutes;
            render::draw_chutes(host, models, item_names, chutes, view, partial, event.draw);
        }

        // 2. Render animated Blazes, orbiting rods, and flames inside Blaze Burners!
        render::draw_burners(&st.models, &st.burners, view, event.draw);

        // 3. Render Water/Lava surfaces and REAL 3D item models inside Basins & on Depots!
        render::draw_storage_contents(
            host,
            &st.models,
            &st.storage,
            &st.kinetics,
            view,
            partial,
            event.draw,
        );

        // 3b. Render smoothly-sliding Mechanical Piston contraptions (head + poles + pushed blocks!)
        render::draw_moving_pistons(host, &st.models, &st.moving_pistons, partial, event.draw);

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
                        let vb_target = if parsed.id == "create:creative_motor" {
                            ValueBoxTarget::Motor(
                                parsed.facing.map(dir_from_str).unwrap_or(Dir::North),
                            )
                        } else {
                            ValueBoxTarget::SpeedController(
                                parsed.axis.map(axis_from_str).unwrap_or(Axis::X),
                            )
                        };
                        let active_face =
                            value_box_face(parsed.id, parsed.facing, parsed.axis, hit.face)
                                .and_then(|(_, tgt, face_dir)| {
                                    value_settings::hit_value_box(bpos, tgt, face_dir, hit.point)
                                        .then_some(face_dir)
                                });
                        let prev_active = st
                            .value_ui
                            .last_motor
                            .filter(|lm| lm.pos == bpos)
                            .and_then(|lm| lm.last_active_face);
                        st.value_ui.last_motor = Some(LastAimedMotor {
                            pos: bpos,
                            target: vb_target,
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

        // Exact 1:1 Create `ValueBoxRenderer`: ONLY draw the 4 white corners + flat face-locked RPM
        // digits when the crosshair is directly aimed at this Value Box (NEVER floating on its own!).
        if aimed_motor_now {
            if let Some(lm) = st.value_ui.last_motor {
                if let Some(face_dir) = lm.active_face {
                    if let Some(rec) = st.kinetics.nodes.get(&lm.pos) {
                        value_settings::draw_world_value_box(
                            event.draw,
                            lm.pos,
                            lm.target,
                            face_dir,
                            rec.source_rpm,
                            true,
                        );
                    }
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
                    st.confirm_panel(panel);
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
                    st.confirm_panel(panel);
                    st.value_ui.close_requested = true;
                }
            }
        }
        Flow::Continue
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, _event: &mut ClientTickPostEvent) {
        belt_hooks::carry_local_player(host);
        belt_hooks::connector_preview(host);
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
                    let (is_controller, vb_target, face_dir) =
                        value_box_face(parsed.id, parsed.facing, parsed.axis, hit.face)?;
                    if !value_settings::hit_value_box(bpos, vb_target, face_dir, hit.point) {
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

        // The funnel whose filter slot is aimed at, for a click in progress.
        let aimed_filter = if in_world && !host.is_key_down("key.keyboard.left.shift") {
            aimed_filter_slot(host)
                .filter(|(_, funnel)| funnel.brass)
                .map(|(pos, _)| pos)
                .or_else(|| aimed_chute_slot(host))
                .or_else(|| {
                    aimed_tunnel_slot(host)
                        .filter(|(_, slot)| *slot == tunnel_hooks::TunnelClick::Mode)
                        .map(|(pos, _)| pos)
                })
        } else {
            None
        };

        let mut open_screen = false;
        let mut close_screen = false;
        let mut flame_spawns: Vec<([f64; 3], [f64; 3], bool)> = Vec::new();
        let mut env_particles: Vec<([f64; 3], [f64; 3], u8)> = Vec::new();
        let mut p_keys: [Option<ParticleKey>; 5] = [None; 5];
        let mut item_bursts: Vec<([f64; 3], String, u32, bool)> = Vec::new();
        let mut tick_seed: u64 = 0;
        let mut puffs = chute_hooks::Puffs::default();
        let mut air_key = None;

        if let Ok(mut st) = state().lock() {
            tick_seed = st.tick_counter;
            air_key = st.air_particle_key;
            if in_world {
                puffs = chute_hooks::collect_puffs(host, &mut st);
            }
            p_keys = [
                st.cloud_particle_key,
                st.splash_particle_key,
                st.flame_particle_key,
                st.smoke_particle_key,
                st.soul_flame_particle_key,
            ];
            env_particles = std::mem::take(&mut st.pending_env_particles);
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
                    let chosen = *panel;
                    st.value_ui.panel = None;
                    st.confirm_panel(chosen);
                    close_screen = true;
                } else if host.mod_screen() != Some("create") && panel.ticks > 2 {
                    st.value_ui.panel = None;
                }
            } else if let Some((pos, held_ticks)) = st.value_ui.filter_hold {
                // `ValueSettingsClient.tick`
                st.value_ui.filter_hold = None;
                if aimed_filter == Some(pos) {
                    let tunnel_mode = st.tunnels.get(pos).map(|t| t.mode);
                    if !use_down {
                        if tunnel_mode.is_some() {
                            // `ScrollValueBehaviour` has no short interaction.
                        } else if let Some(player) = host.local_player() {
                            let change = funnel_hooks::FilterChange::Item {
                                player: player.uuid(),
                            };
                            st.pending_filters.push((pos, change));
                        }
                    } else if held_ticks < 5 {
                        st.value_ui.filter_hold = Some((pos, held_ticks + 1));
                    } else if let Some(mode) = tunnel_mode {
                        st.value_ui.panel = Some(Panel {
                            pos,
                            board: value_settings::Board::Tunnel,
                            label_width: 10.0,
                            ticks: 0,
                            hovered: Setting {
                                row: 0,
                                value: mode as i32,
                            },
                            sound_cooldown: 0,
                            saw_use_down: false,
                            initial_mouse: None,
                            cursor_moved: false,
                        });
                        open_screen = true;
                    } else if let Some((max, count, up_to)) = st
                        .funnels
                        .get(pos)
                        .map(|f| (f.max_count(host), f.count, f.up_to))
                        .or_else(|| {
                            let filter = &st.storage.chutes.get(pos)?.filter;
                            Some((filter.max, filter.count, filter.up_to))
                        })
                    {
                        let max = max as i32;
                        st.value_ui.panel = Some(Panel {
                            pos,
                            board: value_settings::Board::Filter { max },
                            label_width: 10.0,
                            ticks: 0,
                            hovered: Setting {
                                row: i32::from(!up_to),
                                value: (count as i32).min(max),
                            },
                            sound_cooldown: 0,
                            saw_use_down: false,
                            initial_mouse: None,
                            cursor_moved: false,
                        });
                        open_screen = true;
                    }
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
                            board: if is_controller {
                                value_settings::Board::Controller
                            } else {
                                value_settings::Board::Motor
                            },
                            label_width: 10.0,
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
            let key_opt = if soul { p_keys[4] } else { p_keys[2] };
            if let Some(key) = key_opt {
                let opts = ParticleOptions::simple(key);
                host.add_particle(&opts, pos, vel);
            } else {
                host.flame_particle(pos, soul);
            }
        }

        puffs.emit(host, air_key);

        // Emit directional Encased Fan air/washing/blasting/smoking/haunting & Spout particles!
        for (pos, vel, kind) in env_particles {
            if let Some(key) = p_keys.get(kind as usize).copied().flatten() {
                let opts = ParticleOptions::simple(key);
                host.add_particle(&opts, pos, vel);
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
                st.confirm_panel(panel);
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
            if matches!(
                panel.board,
                value_settings::Board::Filter { .. } | value_settings::Board::Tunnel
            ) {
                panel.hovered = panel.board.scrolled(panel.hovered, dy > 0.0, shift);
                panel.cursor_moved = false;
                panel.initial_mouse = Some(event.screen.mouse);
                return Some(panel.board.pitch(panel.hovered.value));
            }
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
        //    shows `Generated Speed in RPM` / `Targeted Speed in RPM` and suppresses Goggles;
        //    aiming elsewhere on the Creative Motor shows `Generator Stats:`!
        if let Some((is_controller, vb_target, face_dir)) =
            value_box_face(parsed.id, parsed.facing, parsed.axis, hit.face)
        {
            if value_settings::hit_value_box(bpos, vb_target, face_dir, hit.point) {
                value_settings::draw_hover_prompt(event.draw, is_controller);
                if let Ok(mut st) = state().lock() {
                    st.goggles_hud.hover_frames = 0;
                }
                return;
            }
        }

        // `FilteringRenderer.tick`: the filter slot's tips.
        if !host.is_key_down("key.keyboard.left.shift") {
            if let Some((pos, _)) = aimed_filter_slot(host) {
                if let Ok(st) = state().lock() {
                    if let Some(funnel) = st.funnels.get(pos) {
                        let above_belt = st.belts.segment([pos[0], pos[1] - 1, pos[2]]).is_some();
                        let mut tips = vec![
                            "Filter",
                            if funnel.filter.is_none() {
                                "Click with item to set"
                            } else {
                                "Click with item to replace"
                            },
                        ];
                        if funnel.count_visible(host, above_belt) {
                            tips.push("Click and hold for amount");
                        }
                        value_settings::draw_hover_tip(event.draw, &tips);
                    }
                }
                return;
            }
        }

        // A Mechanical Saw's filter tips. Its goggle stats still follow.
        if let Some(pos) = aimed_saw_slot(host) {
            if let Ok(st) = state().lock() {
                let set = st.storage.saws.get(&pos).is_some_and(|s| s.filter.is_some());
                let tip = if set { "Click with item to replace" } else { "Click with item to set" };
                value_settings::draw_hover_tip(event.draw, &["Recipe Filter", tip]);
            }
        }

        // A Smart Chute's filter tips, or what goggles show of a chute.
        if chutes::ChuteState::from_state(&s).is_some() {
            let slot = !host.is_key_down("key.keyboard.left.shift")
                && aimed_chute_slot(host).is_some();
            if let Ok(mut st) = state().lock() {
                let st = &mut *st;
                let Some(chute) = st.storage.chutes.get(bpos) else {
                    return;
                };
                if slot {
                    let tip = if chute.filter.item.is_none() {
                        "Click with item to set"
                    } else {
                        "Click with item to replace"
                    };
                    let mut tips = vec!["Filter", tip];
                    if chute.count_visible() {
                        tips.push("Click and hold for amount");
                    }
                    value_settings::draw_hover_tip(event.draw, &tips);
                }
                let item = chute.item.as_ref().map(|i| {
                    let id = st.item_names.get(&i.payload.item());
                    let name = id.map(|id| recipes::display_item_name(id));
                    (name.unwrap_or_default(), i.count)
                });
                let lines = chute_hooks::goggle_lines(chute, item);
                goggles_hud::draw_chute_goggles_overlay(
                    &mut st.goggles_hud,
                    event.draw,
                    goggles_key,
                    &lines,
                    st.wearing_goggles,
                );
            }
            return;
        }

        // The tunnel slots' tips, then what a brass tunnel is distributing.
        if let Some(tunnel) = tunnels::TunnelState::from_state(&s) {
            let slot = (!host.is_key_down("key.keyboard.left.shift"))
                .then(|| aimed_tunnel_slot(host))
                .flatten();
            if let Ok(mut st) = state().lock() {
                let held = st.tunnels.held_by_row(bpos);
                let lines: Vec<(String, u32)> = held
                    .iter()
                    .map(|s| (st.item_names.get(&s.payload.item()).cloned().unwrap_or_default(), s.count))
                    .collect();
                let filled = |side| st.tunnels.get(bpos).is_some_and(|t| t.filter(side).is_some());
                match slot {
                    Some((_, tunnel_hooks::TunnelClick::Filter(side))) => {
                        let tip = if filled(side) {
                            "Click with item to replace"
                        } else {
                            "Click with item to set"
                        };
                        value_settings::draw_hover_tip(event.draw, &["Filter", tip]);
                    }
                    Some(_) => value_settings::draw_hover_tip(
                        event.draw,
                        &["Distribution Method", "Click and hold to edit"],
                    ),
                    None => {}
                }
                let wear = st.wearing_goggles && tunnel.brass;
                goggles_hud::draw_tunnel_goggles_overlay(
                    &mut st.goggles_hud,
                    event.draw,
                    goggles_key,
                    &lines,
                    wear,
                );
            }
            return;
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

        // 2b. Fluid Containers Goggles Tooltip: Item Drain (1,500mB), Fluid Tank (8,000mB/block), Spout (1,000mB)!
        if matches!(
            parsed.id,
            "create:item_drain" | "create:fluid_tank" | "create:creative_fluid_tank" | "create:spout"
        ) {
            if let Ok(mut st) = state().lock() {
                let wear = st.wearing_goggles;
                let container = match parsed.id {
                    "create:item_drain" => st
                        .storage
                        .drains
                        .get(&bpos)
                        .cloned()
                        .unwrap_or_else(|| FluidContainerState::new(1500)),
                    "create:spout" => st
                        .storage
                        .spouts
                        .get(&bpos)
                        .map(|s| s.tank.clone())
                        .unwrap_or_else(|| FluidContainerState::new(1000)),
                    "create:creative_fluid_tank" => {
                        let mut c = st
                            .storage
                            .fluid_tanks
                            .get(&bpos)
                            .cloned()
                            .unwrap_or_else(|| FluidContainerState::new(8000));
                        c.creative = true;
                        c
                    }
                    _ => {
                        // Aggregate contiguous vertical/2x2/3x3 fluid tank stack capacity & contents!
                        let mut total_cap = 0u32;
                        let mut total_amt = 0u32;
                        let mut fluid_id: Option<String> = None;
                        if let Some(lvl) = host.client_session().client_level() {
                            let mut seen = HashSet::new();
                            let mut stack = vec![bpos];
                            while let Some(p) = stack.pop() {
                                if !seen.insert(p) || seen.len() > 288 {
                                    continue;
                                }
                                let is_tank = lvl
                                    .block_state(host, p)
                                    .and_then(|b| host.block_state_string(b))
                                    .is_some_and(|s| s.starts_with("create:fluid_tank"));
                                if !is_tank {
                                    continue;
                                }
                                total_cap += 8000;
                                if let Some(t) = st.storage.fluid_tanks.get(&p) {
                                    if let Some((fid, amt)) = &t.fluid {
                                        if *amt > 0 {
                                            fluid_id.get_or_insert_with(|| fid.clone());
                                            total_amt = total_amt.saturating_add(*amt);
                                        }
                                    }
                                }
                                for d in Dir::ALL {
                                    let v = d.vector();
                                    let np = [p[0] + v[0], p[1] + v[1], p[2] + v[2]];
                                    if !seen.contains(&np) {
                                        stack.push(np);
                                    }
                                }
                            }
                        }
                        let mut c = FluidContainerState::new(total_cap.max(8000));
                        if let Some(fid) = fluid_id {
                            c.fluid = Some((fid, total_amt));
                        }
                        c
                    }
                };
                goggles_hud::draw_fluid_container_goggles_overlay(
                    &mut st.goggles_hud,
                    event.draw,
                    goggles_key,
                    &container,
                    wear,
                );
            }
            return;
        }

        // 3. Kinetic Blocks Goggles Tooltip (specialized for Deployer, Millstone, Stressometer, Speedometer, Piston!)
        if is_kinetic_block(parsed.id) {
            if let Ok(mut st) = state().lock() {
                if !st.kinetics.nodes.contains_key(&bpos) {
                    st.kinetics.set_block_full(
                        bpos,
                        parsed.id,
                        parsed.axis,
                        parsed.facing,
                        parsed.powered,
                        parsed.top_shaft,
                        parsed.bottom_shaft,
                        parsed.extension,
                        parsed.axis_along_first,
                    );
                    st.kinetics.recompute();
                }
                if let Some(rec) = st.kinetics.nodes.get(&bpos).cloned() {
                    let wear = st.wearing_goggles;
                    match parsed.id {
                        "create:stressometer" | "create:speedometer" => {
                            goggles_hud::draw_gauge_goggles_overlay(
                                &mut st.goggles_hud,
                                event.draw,
                                goggles_key,
                                &rec,
                            );
                        }
                        "create:deployer" => {
                            let dep = st.storage.deployers.get(&bpos).cloned().unwrap_or_default();
                            goggles_hud::draw_deployer_goggles_overlay(
                                &mut st.goggles_hud,
                                event.draw,
                                goggles_key,
                                &dep,
                                &rec,
                                wear,
                            );
                        }
                        "create:millstone" => {
                            let mill = st.storage.millstones.get(&bpos).cloned().unwrap_or_default();
                            goggles_hud::draw_millstone_goggles_overlay(
                                &mut st.goggles_hud,
                                event.draw,
                                goggles_key,
                                &mill,
                                &rec,
                                wear,
                            );
                        }
                        "create:mechanical_piston" | "create:sticky_mechanical_piston" => {
                            let mut poles = 0usize;
                            if let Some(lvl) = host.client_session().client_level() {
                                let bv = rec.facing.opposite().vector();
                                let fv = rec.facing.vector();
                                for step in 1..=64i32 {
                                    let p = [
                                        bpos[0] + bv[0] * step,
                                        bpos[1] + bv[1] * step,
                                        bpos[2] + bv[2] * step,
                                    ];
                                    let is_pole = lvl
                                        .block_state(host, p)
                                        .and_then(|b| host.block_state_string(b))
                                        .is_some_and(|s| s.starts_with("create:piston_extension_pole"));
                                    if is_pole {
                                        poles += 1;
                                    } else {
                                        break;
                                    }
                                }
                                for step in 1..=64i32 {
                                    let p = [
                                        bpos[0] + fv[0] * step,
                                        bpos[1] + fv[1] * step,
                                        bpos[2] + fv[2] * step,
                                    ];
                                    let is_pole = lvl
                                        .block_state(host, p)
                                        .and_then(|b| host.block_state_string(b))
                                        .is_some_and(|s| {
                                            s.starts_with("create:piston_extension_pole")
                                                || s.starts_with("create:mechanical_piston_head")
                                        });
                                    if is_pole {
                                        poles += 1;
                                    } else {
                                        break;
                                    }
                                }
                            }
                            goggles_hud::draw_piston_goggles_overlay(
                                &mut st.goggles_hud,
                                event.draw,
                                goggles_key,
                                poles,
                                &rec,
                                wear,
                            );
                        }
                        _ => {
                            goggles_hud::draw_goggles_overlay(
                                &mut st.goggles_hud,
                                event.draw,
                                goggles_key,
                                &rec,
                                wear,
                            );
                        }
                    }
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
        let (dimension, pos, old, new) = (event.dimension, event.pos, event.old, event.new);
        if !funnel_hooks::defer((dimension, pos, old, new)) {
            apply_block_change(&level.block_states(), dimension, pos, old, new);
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
        let click_face = Dir::from_vector(event.click.hit.face).unwrap_or(Dir::Up);
        let click_point = event.click.hit.point;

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

            if event.click.dimension == LevelDimension::Overworld {
                if let Some(click) = funnel_hooks::classify(
                    &state_str,
                    event.click.pos,
                    held_id.as_deref(),
                    sneaking,
                    click_face,
                    click_point,
                ) {
                    if click == funnel_hooks::FunnelClick::Filter {
                        if let Ok(mut st) = state().lock() {
                            st.start_filter_hold(client, event.click.pos);
                        }
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if !sneaking && saw::hits_filter_slot(&state_str, event.click.pos, click_point) {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = chute_hooks::classify(
                    &state_str,
                    event.click.pos,
                    held_id.as_deref(),
                    sneaking,
                    click_face,
                    click_point,
                ) {
                    if click == chute_hooks::ChuteClick::Filter {
                        if let Ok(mut st) = state().lock() {
                            st.start_filter_hold(client, event.click.pos);
                        }
                    }
                    *event.cancellation_result = if click == chute_hooks::ChuteClick::Refuse {
                        InteractionResult::Pass
                    } else {
                        InteractionResult::Success
                    };
                    return Flow::Cancel;
                }
                if let Some(click) = tunnel_hooks::classify(
                    &state_str,
                    event.click.pos,
                    held_id.as_deref(),
                    sneaking,
                    click_face,
                    click_point,
                ) {
                    if click == tunnel_hooks::TunnelClick::Mode {
                        if let Ok(mut st) = state().lock() {
                            st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                        }
                    }
                    *event.cancellation_result = if click == tunnel_hooks::TunnelClick::Refuse {
                        InteractionResult::Fail
                    } else {
                        InteractionResult::Success
                    };
                    return Flow::Cancel;
                }
                if matches!(held_id.as_deref(), Some("create:andesite_funnel" | "create:brass_funnel")) {
                    // `FunnelItem.funnelItemAlwaysPlacesWhenUsed`
                    *event.use_block = mod_api::TriState::False;
                    return Flow::Continue;
                }
                if let Some(click) = belt_hooks::classify(&state_str, held_id.as_deref(), sneaking) {
                    *event.cancellation_result = if click == belt_hooks::BeltClick::Refuse {
                        InteractionResult::Fail
                    } else {
                        InteractionResult::Success
                    };
                    return Flow::Cancel;
                }
            }

            if !sneaking
                && matches!(
                    parsed.id,
                    "create:basin"
                        | "create:item_drain"
                        | "create:fluid_tank"
                        | "create:creative_fluid_tank"
                        | "create:spout"
                )
            {
                match held_id.as_deref() {
                    Some("minecraft:water_bucket" | "minecraft:lava_bucket" | "minecraft:bucket") => {
                        if let Ok(mut st) = state().lock() {
                            st.last_basin_bucket_tick = st.tick_counter;
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                    Some(item_id)
                        if parsed.id == "create:basin"
                            && !matches!(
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
                    None if parsed.id == "create:basin" => {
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
            if !sneaking && parsed.id == "create:deployer" {
                if held_id.as_deref() == Some("create:wrench")
                    || held_id.is_none()
                    || !matches!(held_id.as_deref(), Some("create:deployer"))
                {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
            if parsed.id == saw::ID && parsed.facing == Some("up") && held_id.is_none() {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if !sneaking && parsed.id == "create:millstone" && held_id.is_none() {
                let has_out = state()
                    .lock()
                    .ok()
                    .and_then(|st| {
                        st.storage
                            .millstones
                            .get(&event.click.pos)
                            .map(|m| !m.outputs.is_empty())
                    })
                    .unwrap_or(false);
                if has_out {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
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
            if (parsed.id == "create:hand_crank" && !(sneaking && held_id.is_some()))
                || parsed.id == "create:depot"
            {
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

        if event.click.dimension == LevelDimension::Overworld {
            if let Some(click) = funnel_hooks::classify(
                &state_str,
                pos,
                held_id.as_deref(),
                sneaking,
                click_face,
                click_point,
            ) {
                funnel_hooks::click_server(
                    server,
                    level,
                    pos,
                    &state_str,
                    event.click.player,
                    event.click.stack,
                    click,
                );
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if !sneaking && saw::hits_filter_slot(&state_str, pos, click_point) {
                let player = event.click.player;
                if let Ok(mut st) = state().lock() {
                    st.pending_filters.push((pos, funnel_hooks::FilterChange::Item { player }));
                }
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = chute_hooks::classify(
                &state_str,
                pos,
                held_id.as_deref(),
                sneaking,
                click_face,
                click_point,
            ) {
                let player = event.click.player;
                let used = chute_hooks::click_server(server, level, pos, &state_str, player, click);
                *event.cancellation_result = if used {
                    InteractionResult::Success
                } else {
                    InteractionResult::Pass
                };
                return Flow::Cancel;
            }
            if let Some(click) = tunnel_hooks::classify(
                &state_str,
                pos,
                held_id.as_deref(),
                sneaking,
                click_face,
                click_point,
            ) {
                tunnel_hooks::click_server(
                    server,
                    level,
                    pos,
                    &state_str,
                    event.click.player,
                    click,
                );
                *event.cancellation_result = if click == tunnel_hooks::TunnelClick::Refuse {
                    InteractionResult::Fail
                } else {
                    InteractionResult::Success
                };
                return Flow::Cancel;
            }
            if matches!(held_id.as_deref(), Some("create:andesite_funnel" | "create:brass_funnel")) {
                *event.use_block = mod_api::TriState::False;
                return Flow::Continue;
            }
            if let Some(click) = belt_hooks::classify(&state_str, held_id.as_deref(), sneaking) {
                let used =
                    belt_hooks::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = if used {
                    InteractionResult::Success
                } else {
                    InteractionResult::Fail
                };
                return Flow::Cancel;
            }
        }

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

        // 1. Wrench: toggles Deployer Mode (Use <-> Attack, BUG-09!) or rotates any kinetic block
        if held_id.as_deref() == Some("create:wrench") && block_id == "create:deployer" && !sneaking {
            if let Ok(mut st) = state().lock() {
                let dep = st.storage.deployers.entry(pos).or_default();
                dep.attack_mode = !dep.attack_mode;
            }
            let _ = level.play_sound(
                server,
                "minecraft:block.lever.click",
                [pos[0] as f64 + 0.5, pos[1] as f64 + 0.5, pos[2] as f64 + 0.5],
                SoundSource::Blocks,
                0.5,
                1.2,
            );
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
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
        if block_id == "create:hand_crank" && !(sneaking && held_id.is_some()) {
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
            // `getRotationSpeed() * crankHungerMultiplier`
            if held_id.as_deref() != Some("create:extendo_grip") {
                if let Some(player) = server.player(event.click.player) {
                    let _ = player.add_exhaustion(server, 32.0 * 0.01);
                }
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 4. Depot: place, swap, or take item cleanly (BUG-05: always cancel, clean pickup sound, no break specks!)
        if block_id == "create:depot" && !sneaking {
            if let Ok(mut st) = state().lock() {
                if let Some(item_id) = held_id.clone() {
                    let prev = st.storage.depots.insert(
                        pos,
                        HeldItem {
                            item_id: item_id.clone(),
                            count: 1,
                        },
                    );
                    drop(st);
                    consume_held_in_survival(server, event.click.player, &item_id);
                    if let Some(old) = prev {
                        if let (Some(p), Some(stack)) =
                            (player, make_stack(server, &old.item_id, old.count))
                        {
                            let _ = p.give_stack(server, stack);
                        }
                    }
                    let _ = level.play_sound(
                        server,
                        "minecraft:entity.item.pickup",
                        [pos[0] as f64 + 0.5, pos[1] as f64 + 0.9, pos[2] as f64 + 0.5],
                        SoundSource::Blocks,
                        0.3,
                        1.1,
                    );
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                } else if let Some(held) = st.storage.depots.remove(&pos) {
                    drop(st);
                    if let (Some(p), Some(stack)) =
                        (player, make_stack(server, &held.item_id, held.count))
                    {
                        let _ = p.give_stack(server, stack);
                    }
                    let _ = level.play_sound(
                        server,
                        "minecraft:entity.item.pickup",
                        [pos[0] as f64 + 0.5, pos[1] as f64 + 0.9, pos[2] as f64 + 0.5],
                        SoundSource::Blocks,
                        0.35,
                        1.35,
                    );
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 4b. Deployer: give or take held item (BUG-09!)
        if block_id == "create:deployer" && !sneaking {
            if let Ok(mut st) = state().lock() {
                let dep = st.storage.deployers.entry(pos).or_default();
                if let Some(item_id) = held_id.clone() {
                    if !matches!(item_id.as_str(), "create:wrench" | "create:deployer") {
                        let prev = dep.held_item.replace(HeldItem {
                            item_id: item_id.clone(),
                            count: 1,
                        });
                        dep.filter_item = Some(item_id.clone());
                        drop(st);
                        consume_held_in_survival(server, event.click.player, &item_id);
                        if let Some(old) = prev {
                            if let (Some(p), Some(stack)) =
                                (player, make_stack(server, &old.item_id, old.count))
                            {
                                let _ = p.give_stack(server, stack);
                            }
                        }
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                } else if let Some(old) = dep.held_item.take() {
                    drop(st);
                    if let (Some(p), Some(stack)) =
                        (player, make_stack(server, &old.item_id, old.count))
                    {
                        let _ = p.give_stack(server, stack);
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
        }

        // 4c. Item Drain (1,500mB, BUG-06!), Fluid Tank / Creative Fluid Tank (8,000mB, BUG-08!), Spout (1,000mB) bucket pouring
        if matches!(
            block_id.as_str(),
            "create:item_drain"
                | "create:fluid_tank"
                | "create:creative_fluid_tank"
                | "create:spout"
        ) && !sneaking
        {
            if matches!(
                held_id.as_deref(),
                Some("minecraft:water_bucket" | "minecraft:lava_bucket" | "minecraft:bucket")
            ) {
                if let Ok(mut st) = state().lock() {
                    st.last_basin_bucket_tick = st.tick_counter;
                    let is_drain = block_id == "create:item_drain";
                    let is_spout = block_id == "create:spout";
                    let is_creative_tank = block_id == "create:creative_fluid_tank";
                    let container = if is_drain {
                        st.storage
                            .drains
                            .entry(pos)
                            .or_insert_with(|| FluidContainerState::new(1500))
                    } else if is_spout {
                        &mut st.storage.spouts.entry(pos).or_default().tank
                    } else {
                        let c = st
                            .storage
                            .fluid_tanks
                            .entry(pos)
                            .or_insert_with(|| FluidContainerState::new(8000));
                        if is_creative_tank {
                            c.creative = true;
                        }
                        c
                    };
                    match held_id.as_deref() {
                        Some("minecraft:water_bucket") => {
                            let added = container.add_fluid("minecraft:water", 1000);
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
                                        if let Some(empty) =
                                            make_stack(server, "minecraft:bucket", 1)
                                        {
                                            let _ = p.give_stack(server, empty);
                                        }
                                    }
                                }
                            }
                            *event.cancellation_result = InteractionResult::Success;
                            return Flow::Cancel;
                        }
                        Some("minecraft:lava_bucket") => {
                            let added = container.add_fluid("minecraft:lava", 1000);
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
                                        if let Some(empty) =
                                            make_stack(server, "minecraft:bucket", 1)
                                        {
                                            let _ = p.give_stack(server, empty);
                                        }
                                    }
                                }
                            }
                            *event.cancellation_result = InteractionResult::Success;
                            return Flow::Cancel;
                        }
                        Some("minecraft:bucket") => {
                            let taken = container.take_fluid(1000);
                            drop(st);
                            if let Some(fid) = taken {
                                let (bucket_id, snd) = match fid.as_str() {
                                    "minecraft:lava" => (
                                        "minecraft:lava_bucket",
                                        "minecraft:item.bucket.fill_lava",
                                    ),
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
                            }
                            *event.cancellation_result = InteractionResult::Success;
                            return Flow::Cancel;
                        }
                        _ => {}
                    }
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

        // 4d. Piston Extension Pole chain placement helper (`PistonExtensionPoleBlock.PlacementHelper`)
        if !sneaking
            && held_id.as_deref() == Some("create:piston_extension_pole")
            && matches!(
                block_id.as_str(),
                "create:piston_extension_pole"
                    | "create:mechanical_piston"
                    | "create:sticky_mechanical_piston"
            )
        {
            if let Some(f_str) = parsed.facing {
                let pdir = dir_from_str(f_str);
                // Clicking an existing pole extends along whichever end is closer (or away from piston);
                // clicking a piston's back face extends poles directly behind it!
                let clicked_dir = Dir::from_vector(event.click.hit.face).unwrap_or(Dir::Up);
                let step_dir = if block_id == "create:piston_extension_pole" {
                    if clicked_dir.axis() == pdir.axis() {
                        clicked_dir
                    } else {
                        pdir.opposite()
                    }
                } else if clicked_dir == pdir.opposite() {
                    pdir.opposite()
                } else {
                    // Only chain-place behind the piston
                    Dir::Up
                };
                if block_id == "create:piston_extension_pole" || clicked_dir == pdir.opposite() {
                    let sv = step_dir.vector();
                    let mut target = None;
                    for dist in 1..=32i32 {
                        let cand = [pos[0] + sv[0] * dist, pos[1] + sv[1] * dist, pos[2] + sv[2] * dist];
                        let cs = level
                            .block_state(server, cand)
                            .and_then(|b| server.block_state_string(b))
                            .unwrap_or_default();
                        if cs.starts_with("create:piston_extension_pole") {
                            continue;
                        }
                        if cs.starts_with("minecraft:air") || cs.starts_with("minecraft:cave_air") {
                            target = Some(cand);
                        }
                        break;
                    }
                    if let Some(tpos) = target {
                        let state_s = format!("create:piston_extension_pole[facing={f_str}]");
                        if let Some(new_bs) = server.block_state_id(&state_s) {
                            let _ = level.set_block(
                                server,
                                tpos,
                                new_bs,
                                BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                            );
                            let _ = level.play_sound(
                                server,
                                "minecraft:block.wood.place",
                                [tpos[0] as f64 + 0.5, tpos[1] as f64 + 0.5, tpos[2] as f64 + 0.5],
                                SoundSource::Blocks,
                                0.8,
                                1.0,
                            );
                            if let Some(p) = player.as_ref() {
                                if !p.is_creative(server).unwrap_or(false) {
                                    consume_held_in_survival(
                                        server,
                                        event.click.player,
                                        "create:piston_extension_pole",
                                    );
                                }
                            }
                            *event.cancellation_result = InteractionResult::Success;
                            return Flow::Cancel;
                        }
                    }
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

        if block_id == saw::ID && facing_owned.as_deref() == Some("up") && held_id.is_none() {
            saw::take_items(server, pos, event.click.player);
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 7. Millstone: insert millable held item OR empty-hand extract outputs (BUG-03!)
        if block_id == "create:millstone" && !sneaking {
            if let Some(item_id) = held_id.as_deref() {
                if recipes::milling_result(item_id).is_some() {
                    let inserted = if let Ok(mut st) = state().lock() {
                        st.known_millstones.insert(pos);
                        let mill = st.storage.millstones.entry(pos).or_default();
                        match &mut mill.input {
                            Some(h) if h.item_id == item_id && h.count < 64 => {
                                h.count += 1;
                                true
                            }
                            None => {
                                mill.input = Some(HeldItem {
                                    item_id: item_id.to_owned(),
                                    count: 1,
                                });
                                mill.timer = 100;
                                true
                            }
                            _ => false,
                        }
                    } else {
                        false
                    };
                    if inserted {
                        consume_held_in_survival(server, event.click.player, item_id);
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                }
            } else {
                let extracted: Vec<HeldItem> = state()
                    .lock()
                    .ok()
                    .and_then(|mut st| {
                        st.storage
                            .millstones
                            .get_mut(&pos)
                            .map(|m| {
                                // The input only comes back once there is no output.
                                let mut taken = std::mem::take(&mut m.outputs);
                                if taken.is_empty() {
                                    taken.extend(m.input.take());
                                }
                                taken
                            })
                    })
                    .unwrap_or_default();
                if !extracted.is_empty() {
                    if let Some(p) = player.as_ref() {
                        for h in extracted {
                            if let Some(stack) = make_stack(server, &h.item_id, h.count) {
                                let _ = p.give_stack(server, stack);
                            }
                        }
                    }
                    let _ = level.play_sound(
                        server,
                        "minecraft:entity.item.pickup",
                        [pos[0] as f64 + 0.5, pos[1] as f64 + 0.8, pos[2] as f64 + 0.5],
                        SoundSource::Blocks,
                        0.35,
                        1.3,
                    );
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
        }

        Flow::Continue
    }

    /// Suppress vanilla `BucketItem.use()` when pouring into or filling from a Basin, Item Drain,
    /// or Fluid Tank so zero vanilla water/lava EVER spills outside!
    fn right_click_item(
        &self,
        host: HostSide,
        event: &mut RightClickItemEvent<'_>,
    ) -> Flow {
        let held_id = match host {
            HostSide::Client(client) => {
                let looking_at_fluid_block = matches!(
                    client.crosshair_target(),
                    Some(CrosshairTarget::Block { state: bs, .. })
                        if client
                            .block_state_string(bs)
                            .is_some_and(|s| {
                                s.starts_with("create:basin")
                                    || s.starts_with("create:item_drain")
                                    || s.starts_with("create:fluid_tank")
                                    || s.starts_with("create:creative_fluid_tank")
                                    || s.starts_with("create:spout")
                            })
                );
                let id = resolve_item_id(client, event.click.stack.item());
                if looking_at_fluid_block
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

    fn chunk_load(&self, _host: &mut dyn ServerHost, event: &mut ChunkLoadEvent<'_>) {
        if event.dimension == "minecraft:overworld" {
            if let Ok(mut st) = state().lock() {
                st.saves.arrived(event.chunk);
            }
        }
    }

    fn world_save_start(&self, host: &mut dyn ServerHost, _event: &mut WorldSaveStartEvent) {
        let Some(overworld) = overworld(host) else {
            return;
        };
        if !persistence::in_overworld(host) {
            return;
        }
        if let Ok(mut st) = state().lock() {
            persistence::load(host, overworld, &mut st);
            persistence::store(host, overworld, &mut st);
        }
    }

    fn level_tick_pre(&self, host: HostSide, event: &mut LevelTickPreEvent) {
        let HostSide::Server(host) = host else { return };
        if event.level.dimension() != mod_api::DimensionKey::OVERWORLD {
            return;
        }
        persistence::mark_overworld(host);
        if let Ok(mut st) = state().lock() {
            persistence::load(host, event.level, &mut st);
        }
        if state().lock().is_ok_and(|st| st.world_running) {
            self.tick_machines(host, event.level);
        }
    }

    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        let HostSide::Server(host) = host else { return };
        if event.level.dimension() != mod_api::DimensionKey::OVERWORLD {
            return;
        }
        if let Ok(mut st) = state().lock() {
            persistence::store(host, event.level, &mut st);
        }
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        if let Ok(mut st) = state().lock() {
            st.forget_world();
        }
    }

    fn server_tick(&self, _host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        // Told at the start and at the end of every tick.
        if let ServerTickPhase::ServerTickStart { world_running, .. } = event.phase {
            if let Ok(mut st) = state().lock() {
                st.world_running = world_running;
            }
        }
    }
}

impl CreateMod {
    /// Steps every machine once, as part of the Overworld's own tick.
    fn tick_machines(&self, host: &mut dyn ServerHost, overworld: mod_api::LevelRef) {
        let mut breaks: Vec<[i32; 3]> = Vec::new();
        let mut break_progress_writes: Vec<(i32, [i32; 3], i32)> = Vec::new();
        let mut break_effects: Vec<([i32; 3], BlockState)> = Vec::new();
        let mut drill_hurts: Vec<(mod_api::EntityRef, f32)> = Vec::new();
        let mut burner_state_updates: Vec<([i32; 3], Heat)> = Vec::new();
        let mut block_state_writes: Vec<([i32; 3], String)> = Vec::new();
        let mut tank_sync_positions: Vec<[i32; 3]> = Vec::new();
        let mut spawns: Vec<([f64; 3], &'static str, u32, [f64; 3])> = Vec::new();
        let mut sounds: Vec<(&'static str, [f64; 3], f32, f32)> = Vec::new();
        let mut discards: Vec<mod_api::EntityRef> = Vec::new();
        let mut stack_updates: Vec<(mod_api::EntityRef, ItemStack)> = Vec::new();
        let mut belt_writes = belt_hooks::BeltWrites::default();
        let mut funnel_writes = funnel_hooks::FunnelWrites::default();
        let mut tunnel_writes = tunnel_hooks::TunnelWrites::default();
        let mut chute_writes = chute_hooks::ChuteWrites::default();
        let mut saw_writes = saw::SawWrites::default();
        let mut felled: Vec<([i32; 3], [i32; 3], String)> = Vec::new();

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
                            adopt_block(host, overworld, &mut st, pos);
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

            // 2b. Break and rebuild Mechanical Belt chains before the kinetic solve.
            belt_hooks::update_chains(host, overworld, &mut st, &mut belt_writes);
            tunnel_hooks::update_blocks(host, overworld, &mut st, &mut tunnel_writes);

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
                // A belt two blocks down feeds the press itself (`belt_hooks::tick_belts`).
                let over_belt = st.belts.segment(depot_pos).is_some();
                if !has_depot_recipe && !over_belt {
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

            // 6b. Move belt items, after the presses so the belt sees them at the bottom stroke.
            st.funnels.tick_flaps();
            funnel_hooks::begin_deferring();
            chute_hooks::land_on_depots(
                host,
                overworld,
                &mut st,
                &world_items,
                &mut absorbed_indices,
                &mut chute_writes,
            );
            belt_hooks::tick_belts(
                host,
                overworld,
                &mut st,
                &world_items,
                &mut absorbed_indices,
                &mut belt_writes,
                &mut funnel_writes.sounds,
            );
            funnel_hooks::tick_funnels(
                host,
                overworld,
                &mut st,
                &world_items,
                &mut absorbed_indices,
                &mut funnel_writes,
            );
            chute_hooks::tick_chutes(
                host,
                overworld,
                &mut st,
                &world_items,
                &mut absorbed_indices,
                &mut chute_writes,
            );
            for (pos, item) in std::mem::take(&mut st.dropped_items) {
                saw_writes.drop_at(pos, item);
            }
            // `HandCrankBlock.neighborChanged`: a crank breaks off when its support is gone.
            for (&pos, rec) in &st.kinetics.nodes {
                if rec.block_id != "create:hand_crank" {
                    continue;
                }
                let back = rec.facing.opposite().vector();
                let behind = std::array::from_fn(|i| pos[i] + back[i]);
                let loose = overworld
                    .block_state(host, behind)
                    .and_then(|s| overworld.block_shape(host, s, behind, BlockShapeKind::Collision))
                    .is_some_and(|boxes| boxes.is_empty());
                let crank = overworld
                    .block_state(host, pos)
                    .and_then(|s| host.block_state_string(s));
                // `AllSoundEvents.CRANKING`: a wooden thud and a button click.
                let turning = engine::audio::crank_sound(st.tick_counter as i32, rec.crank_ticks as i32);
                if let Some((volume, pitch)) = turning {
                    let at = pos.map(|v| f64::from(v) + 0.5);
                    let click = "minecraft:block.wooden_button.click_off";
                    sounds.push(("minecraft:block.wood.place", at, 0.075 * volume, 0.5 * pitch));
                    sounds.push((click, at, 0.025 * volume, 0.5 * pitch));
                }
                if loose && crank.is_some_and(|s| s.starts_with("create:hand_crank")) {
                    breaks.push(pos);
                }
            }
            saw::tick(
                host,
                overworld,
                &mut st,
                &world_items,
                &mut absorbed_indices,
                &mut saw_writes,
                &mut funnel_writes,
            );
            // Kept for after the lock: `finish_deferring`.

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
                            node.mixer_progress = (node.mixer_progress + 0.05).min(1.0);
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
                            node.mixer_progress = (node.mixer_progress - 0.05).max(0.0);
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

            // 8. Mechanical Drills: Exact `BlockBreakingKineticBlockEntity` cracking stages (0..9)
            //    + `DrillBlock.entityInside` player & mob damage (`getDamage(speed)`)!
            let active_drills: Vec<([i32; 3], Dir, f32, bool)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|(_, n)| n.rpm.abs() > 0.1)
                .filter(|(_, n)| {
                    n.block_id == "create:mechanical_drill"
                        || (n.block_id == saw::ID && n.facing.axis() != Axis::Y)
                })
                .map(|(&p, n)| (p, n.facing, n.rpm.abs(), n.block_id == saw::ID))
                .collect();
            let active_drill_set: HashSet<[i32; 3]> =
                active_drills.iter().map(|(p, _, _, _)| *p).collect();
            // Clear crack overlays on any drill that stopped spinning or was removed!
            let stale_drills: Vec<[i32; 3]> = st
                .drill_break_targets
                .keys()
                .copied()
                .filter(|p| !active_drill_set.contains(p))
                .collect();
            for sp in stale_drills {
                if let Some((old_target, old_bid)) = st.drill_break_targets.remove(&sp) {
                    break_progress_writes.push((old_bid, old_target, -1));
                }
                st.drills.remove(&sp);
            }
            for (dpos, facing, rpm, is_saw) in active_drills {
                let fv = facing.vector();
                let target = [dpos[0] + fv[0], dpos[1] + fv[1], dpos[2] + fv[2]];
                // Stable negative breaker ID per drill position (matches `BlockBreakingKineticBlockEntity`)
                let breaker_id = -(((dpos[0].wrapping_mul(73856093)
                    ^ dpos[1].wrapping_mul(19349663)
                    ^ dpos[2].wrapping_mul(83492791))
                    & 0x3FFF_FFFF)
                    .max(1));

                // 8a. Hurt players & mobs intersecting the spinning Drill cone (`DrillBlock.java:62-73, 133-139`)!
                let s = rpm as f64;
                let dmg = ((s / 16.0).min(2.0) + (s / 32.0).min(4.0) + (s / 64.0).min(4.0))
                    .clamp(1.0, 10.0) as f32;
                let x0 = (dpos[0] as f64 - 0.1).min(dpos[0] as f64 + fv[0] as f64 * 0.95);
                let y0 = (dpos[1] as f64 - 0.1).min(dpos[1] as f64 + fv[1] as f64 * 0.95);
                let z0 = (dpos[2] as f64 - 0.1).min(dpos[2] as f64 + fv[2] as f64 * 0.95);
                let x1 = (dpos[0] as f64 + 1.1).max(dpos[0] as f64 + 1.0 + fv[0] as f64 * 0.95);
                let y1 = (dpos[1] as f64 + 1.1).max(dpos[1] as f64 + 1.0 + fv[1] as f64 * 0.95);
                let z1 = (dpos[2] as f64 + 1.1).max(dpos[2] as f64 + 1.0 + fv[2] as f64 * 0.95);
                // `saw::tick` hurts whoever touches a saw.
                if let Some(ents) = overworld
                    .entities_in(host, [x0, y0, z0], [x1, y1, z1])
                    .filter(|_| !is_saw)
                {
                    for ent in ents {
                        let is_item = host.item_entity(ent).is_some();
                        if !is_item {
                            drill_hurts.push((ent, dmg));
                        }
                    }
                }
                // Also explicitly check online players standing directly against the spinning drill bit!
                for player_ref in host.players().server_players() {
                    let pent = player_ref.entity();
                    if let Some(ppos) = pent.position(host).filter(|_| !is_saw) {
                        // Player AABB is [x-0.3..x+0.3, y..y+1.8, z-0.3..z+0.3]
                        let hit_x = ppos[0] + 0.35 >= x0 && ppos[0] - 0.35 <= x1;
                        let hit_y = ppos[1] + 1.8 >= y0 && ppos[1] <= y1;
                        let hit_z = ppos[2] + 0.35 >= z0 && ppos[2] - 0.35 <= z1;
                        if hit_x && hit_y && hit_z {
                            drill_hurts.push((pent, dmg));
                        }
                    }
                }

                // 8b. Progressive block mining with REAL vanilla cracking stages `0..9` (`set_break_progress`)!
                let target_bs = overworld.block_state(host, target);
                let target_str = target_bs.and_then(|bs| host.block_state_string(bs));
                let breakable = target_str.as_deref().is_some_and(|s| {
                    !s.starts_with("minecraft:air")
                        && !s.starts_with("minecraft:cave_air")
                        && !s.starts_with("minecraft:void_air")
                        && !s.starts_with("minecraft:water")
                        && !s.starts_with("minecraft:lava")
                        && !s.starts_with("minecraft:bedrock")
                        && !s.starts_with("minecraft:barrier")
                        && (!is_saw || saw::is_sawable(s))
                });
                if !breakable {
                    if let Some((old_target, old_bid)) = st.drill_break_targets.remove(&dpos) {
                        break_progress_writes.push((old_bid, old_target, -1));
                    }
                    st.drills.remove(&dpos);
                    continue;
                }
                let entry = st.drills.entry(dpos).or_insert((0, 0));
                if entry.1 > 0 {
                    entry.1 -= 1;
                    // Emit subtle digging spark/chip particles while actively drilling!
                    if st.tick_counter % 4 == 0 {
                        st.pending_env_particles.push((
                            [
                                target[0] as f64 + 0.5 - fv[0] as f64 * 0.45,
                                target[1] as f64 + 0.5 - fv[1] as f64 * 0.45,
                                target[2] as f64 + 0.5 - fv[2] as f64 * 0.45,
                            ],
                            [-fv[0] as f64 * 0.08, 0.08, -fv[2] as f64 * 0.08],
                            3,
                        ));
                    }
                    continue;
                }
                let break_speed = (rpm / 100.0).max(0.05);
                // Approximate vanilla hardness from block name (exact Create `destroyProgress += clamp(speed/hardness, 1, 10-p)`)
                let hardness = match target_str.as_deref().unwrap_or("") {
                    s if s.starts_with("minecraft:obsidian") || s.starts_with("minecraft:crying_obsidian") => 50.0,
                    s if s.starts_with("minecraft:deepslate") || s.starts_with("minecraft:iron_block") || s.starts_with("minecraft:diamond_block") => 3.5,
                    s if s.contains("_ore") || s.starts_with("minecraft:cobblestone") || s.starts_with("minecraft:gold_block") => 2.5,
                    s if s.starts_with("minecraft:dirt") || s.starts_with("minecraft:grass_block") || s.starts_with("minecraft:sand") || s.starts_with("minecraft:gravel") => 0.6,
                    s if s.contains("log") || s.contains("planks") || s.contains("wood") => 2.0,
                    _ => 1.5,
                };
                let hardness = target_bs
                    .filter(|_| is_saw)
                    .and_then(|bs| host.block_states().destroy_speed(bs))
                    .map_or(hardness, |h| h.max(0.01));
                let step_inc = ((break_speed / hardness) as i32).clamp(1, 10 - entry.0);
                entry.0 += step_inc;
                sounds.push((
                    match target_str.as_deref() {
                        Some(t) if is_saw && t.contains("_leaves") => "minecraft:block.grass.hit",
                        Some(_) if is_saw => "minecraft:block.wood.hit",
                        _ => "minecraft:block.stone.hit",
                    },
                    [target[0] as f64 + 0.5, target[1] as f64 + 0.5, target[2] as f64 + 0.5],
                    0.25,
                    1.0,
                ));
                if entry.0 >= 10 {
                    if let Some(bs) = target_bs {
                        break_effects.push((target, bs));
                    }
                    breaks.push(target);
                    if let Some(s) = target_str.filter(|_| is_saw) {
                        felled.push((dpos, target, s));
                    }
                    break_progress_writes.push((breaker_id, target, -1));
                    st.drill_break_targets.remove(&dpos);
                    st.drills.remove(&dpos);
                } else {
                    // Display REAL vanilla cracking stage `0..=9` on the mined block!
                    let stage = (entry.0 - 1).clamp(0, 9);
                    entry.1 = ((hardness / break_speed) as i32).max(1);
                    break_progress_writes.push((breaker_id, target, stage));
                    st.drill_break_targets.insert(dpos, (target, breaker_id));
                }
            }

            // 9. Millstones: Absorb dropped items on top & mill at exact `clamp(|rpm/16|, 1, 512)` (BUG-03!)
            for (idx, (ent, stack, epos)) in world_items.iter().enumerate() {
                if absorbed_indices.contains(&idx) {
                    continue;
                }
                let mx = epos[0].floor() as i32;
                let my = (epos[1] - 0.12).floor() as i32;
                let mz = epos[2].floor() as i32;
                for mpos in [[mx, my, mz], [mx, epos[1].floor() as i32, mz]] {
                    let is_mill = st.known_millstones.contains(&mpos)
                        || st
                            .kinetics
                            .nodes
                            .get(&mpos)
                            .is_some_and(|n| n.block_id == "create:millstone");
                    if !is_mill {
                        continue;
                    }
                    let fy = epos[1] - mpos[1] as f64;
                    if !(0.45..=1.55).contains(&fy) {
                        continue;
                    }
                    if let Some(item_id) = resolve_item_with_state(host, &mut st, stack.item()) {
                        if recipes::milling_result(&item_id).is_some() {
                            st.known_millstones.insert(mpos);
                            let mill = st.storage.millstones.entry(mpos).or_default();
                            let ok = match &mut mill.input {
                                Some(h) if h.item_id == item_id && h.count < 64 => {
                                    h.count = h.count.saturating_add(stack.count()).min(64);
                                    true
                                }
                                None => {
                                    mill.input = Some(HeldItem {
                                        item_id: item_id.clone(),
                                        count: stack.count(),
                                    });
                                    mill.timer = 100;
                                    true
                                }
                                _ => false,
                            };
                            if ok {
                                discards.push(*ent);
                                absorbed_indices.insert(idx);
                                sounds.push((
                                    "minecraft:entity.item.pickup",
                                    [mpos[0] as f64 + 0.5, mpos[1] as f64 + 1.0, mpos[2] as f64 + 0.5],
                                    0.25,
                                    1.3,
                                ));
                                break;
                            }
                        }
                    }
                }
            }
            let active_mills: Vec<([i32; 3], f32)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|(_, n)| n.block_id == "create:millstone" && n.rpm.abs() > 0.1)
                .map(|(&p, n)| (p, n.rpm.abs()))
                .collect();
            for (mpos, rpm) in active_mills {
                let speed = ((rpm / 16.0).floor() as i32).clamp(1, 512);
                let cur_tick = st.tick_counter;
                let mut completed_in: Option<String> = None;
                let mut particle_in: Option<String> = None;
                if let Some(mill) = st.storage.millstones.get_mut(&mpos) {
                    if let Some(inp) = mill.input.as_mut() {
                        if inp.count > 0 {
                            if mill.timer <= 0 {
                                mill.timer = 100;
                            }
                            mill.timer -= speed;
                            if cur_tick % 3 == 0 {
                                particle_in = Some(inp.item_id.clone());
                            }
                            if mill.timer <= 0 {
                                completed_in = Some(inp.item_id.clone());
                                inp.count -= 1;
                                if inp.count == 0 {
                                    mill.input = None;
                                } else {
                                    mill.timer = 100;
                                }
                            }
                        }
                    }
                }
                if let Some(pid) = particle_in {
                    st.pending_item_particles.push((
                        [mpos[0] as f64 + 0.5, mpos[1] as f64 + 0.72, mpos[2] as f64 + 0.5],
                        pid,
                        3,
                        false,
                    ));
                }
                if let Some(in_id) = completed_in {
                    if let Some((out_id, out_count)) = recipes::milling_result(&in_id) {
                        if let Some(mill) = st.storage.millstones.get_mut(&mpos) {
                            mill.add_output(out_id, out_count);
                            if in_id == "minecraft:wheat" && cur_tick % 4 == 0 {
                                mill.add_output("minecraft:wheat_seeds", 1);
                            }
                        }
                        sounds.push((
                            "minecraft:block.grindstone.use",
                            [mpos[0] as f64 + 0.5, mpos[1] as f64 + 0.6, mpos[2] as f64 + 0.5],
                            0.22,
                            1.15,
                        ));
                    }
                }
            }

            // 10. Deployers: Exact `WAITING (500) -> EXPANDING (1000) -> RETRACTING (1000)` animation (BUG-09!)
            let active_deployers: Vec<([i32; 3], f32)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|(_, n)| n.block_id == "create:deployer" && n.rpm.abs() > 0.1)
                .map(|(&p, n)| (p, n.rpm.abs()))
                .collect();
            for dep in st.storage.deployers.values_mut() {
                dep.prev_extension = dep.extension;
            }
            for (dpos, rpm) in active_deployers {
                let step = ((rpm * 2.0) as i32).clamp(8, 512);
                let dep = st.storage.deployers.entry(dpos).or_default();
                dep.timer -= step;
                if dep.timer <= 0 {
                    match dep.phase {
                        0 => {
                            dep.phase = 1;
                            dep.timer = 1000;
                        }
                        1 => {
                            dep.phase = 2;
                            dep.timer = 1000;
                            sounds.push((
                                "minecraft:block.piston.extend",
                                [dpos[0] as f64 + 0.5, dpos[1] as f64 + 0.5, dpos[2] as f64 + 0.5],
                                0.12,
                                1.6,
                            ));
                        }
                        _ => {
                            dep.phase = 0;
                            dep.timer = 500;
                        }
                    }
                }
                dep.extension = match dep.phase {
                    1 => ((1000 - dep.timer).clamp(0, 1000) as f32 / 1000.0) * 0.85,
                    2 => (dep.timer.clamp(0, 1000) as f32 / 1000.0) * 0.85,
                    _ => 0.0,
                };
            }

            // 11. Encased Fans: Directional Air/Water/Lava/Fire/Soul particles + Bulk Processing (BUG-10!)
            let active_fans: Vec<([i32; 3], Dir, f32)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|(_, n)| n.block_id == "create:encased_fan" && n.rpm.abs() > 0.1)
                .map(|(&p, n)| (p, n.facing, n.rpm))
                .collect();
            for (fpos, facing, rpm) in active_fans {
                let range = ((rpm.abs() / 16.0).ceil() as i32 + 3).clamp(4, 16);
                let fv = facing.vector();
                let mut catalyst: Option<&'static str> = None;
                let mut max_reach = 0i32;
                for dist in 1..=range {
                    let cp = [fpos[0] + fv[0] * dist, fpos[1] + fv[1] * dist, fpos[2] + fv[2] * dist];
                    let Some(bs_str) = overworld
                        .block_state(host, cp)
                        .and_then(|b| host.block_state_string(b))
                    else {
                        break;
                    };
                    if bs_str.starts_with("minecraft:water") {
                        catalyst = Some("water");
                    } else if bs_str.starts_with("minecraft:lava") {
                        catalyst = Some("lava");
                    } else if bs_str.starts_with("minecraft:soul_fire")
                        || bs_str.starts_with("minecraft:soul_campfire")
                    {
                        catalyst = Some("soul_fire");
                    } else if bs_str.starts_with("minecraft:fire")
                        || bs_str.starts_with("minecraft:campfire")
                    {
                        catalyst = Some("fire");
                    } else if !is_replaceable_state(&bs_str)
                        && !bs_str.starts_with("create:depot")
                        && !bs_str.starts_with("create:belt")
                    {
                        break;
                    }
                    max_reach = dist;
                }
                if max_reach > 0 && st.tick_counter % 2 == 0 {
                    let pkind: u8 = match catalyst {
                        Some("water") => 1,
                        Some("lava") => 2,
                        Some("fire") => 3,
                        Some("soul_fire") => 4,
                        _ => 0,
                    };
                    let phase = (st.tick_counter as f64 * 1.7 + fpos[0] as f64) % 1.0;
                    let start_d = 0.75 + phase * (max_reach as f64 - 0.5).max(0.5);
                    let px = fpos[0] as f64 + 0.5 + fv[0] as f64 * start_d;
                    let py = fpos[1] as f64 + 0.5 + fv[1] as f64 * start_d;
                    let pz = fpos[2] as f64 + 0.5 + fv[2] as f64 * start_d;
                    let v = 0.16;
                    st.pending_env_particles.push((
                        [px, py, pz],
                        [fv[0] as f64 * v, fv[1] as f64 * v, fv[2] as f64 * v],
                        pkind,
                    ));
                    if pkind != 0 {
                        st.pending_env_particles.push((
                            [px, py + 0.1, pz],
                            [fv[0] as f64 * 0.12, fv[1] as f64 * 0.12, fv[2] as f64 * 0.12],
                            0,
                        ));
                    }
                }
                if let Some(cat) = catalyst {
                    // Bulk process items on Depots AND ground ItemEntities in the airstream!
                    for dist in 1..=max_reach {
                        let cp = [fpos[0] + fv[0] * dist, fpos[1] + fv[1] * dist, fpos[2] + fv[2] * dist];
                        let depot_out = st
                            .storage
                            .depots
                            .get(&cp)
                            .and_then(|h| recipes::fan_processing_result(&h.item_id, cat))
                            .map(|(oid, oc)| (oid, oc));
                        if let Some((oid, oc)) = depot_out {
                            let t = st.fan_item_timers.entry(cp).or_insert(0);
                            *t += 1;
                            if *t >= 40 {
                                *t = 0;
                                if let Some(h) = st.storage.depots.get_mut(&cp) {
                                    h.item_id = oid.to_owned();
                                    h.count = h.count.saturating_mul(oc).min(64);
                                }
                            }
                        }
                    }
                    for (idx, (ent, stack, epos)) in world_items.iter().enumerate() {
                        if absorbed_indices.contains(&idx) {
                            continue;
                        }
                        let ipos = [
                            epos[0].floor() as i32,
                            epos[1].floor() as i32,
                            epos[2].floor() as i32,
                        ];
                        let dx = ipos[0] - fpos[0];
                        let dy = ipos[1] - fpos[1];
                        let dz = ipos[2] - fpos[2];
                        let along = dx * fv[0] + dy * fv[1] + dz * fv[2];
                        let off_axis = (dx - fv[0] * along).abs()
                            + (dy - fv[1] * along).abs()
                            + (dz - fv[2] * along).abs();
                        if along >= 1 && along <= max_reach && off_axis == 0 {
                            if let Some(in_id) = resolve_item_with_state(host, &mut st, stack.item()) {
                                if let Some((oid, oc)) = recipes::fan_processing_result(&in_id, cat) {
                                    let t = st.fan_item_timers.entry(ipos).or_insert(0);
                                    *t += 1;
                                    if *t >= 40 {
                                        *t = 0;
                                        discards.push(*ent);
                                        absorbed_indices.insert(idx);
                                        spawns.push((
                                            *epos,
                                            oid,
                                            stack.count().saturating_mul(oc).min(64),
                                            [0.0, 0.08, 0.0],
                                        ));
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 12. Spouts: Auto-pull fluid from Tank/Drain above & pour onto Depot 2 blocks below (BUG-11!)
            let spout_positions: Vec<[i32; 3]> = st.storage.spouts.keys().copied().collect();
            for spos in spout_positions {
                // Pull fluid from Tank/Creative Tank/Drain directly above (y+1) or through a pipe (y+2)
                for dy in [1i32, 2i32] {
                    let src_pos = [spos[0], spos[1] + dy, spos[2]];
                    let avail = st
                        .storage
                        .fluid_tanks
                        .get(&src_pos)
                        .or_else(|| st.storage.drains.get(&src_pos))
                        .and_then(|c| c.fluid.as_ref().map(|(f, a)| (f.clone(), *a, c.creative)));
                    if let Some((fid, amt, creative)) = avail {
                        if amt > 0 || creative {
                            let need = st
                                .storage
                                .spouts
                                .get(&spos)
                                .map_or(0, |sp| sp.tank.capacity.saturating_sub(sp.tank.amount()));
                            let xfer = need.min(if creative { 250 } else { amt.min(250) });
                            if xfer > 0 {
                                let ok = st
                                    .storage
                                    .spouts
                                    .get_mut(&spos)
                                    .is_some_and(|sp| sp.tank.add_fluid(&fid, xfer));
                                if ok && !creative {
                                    if let Some(t) = st.storage.fluid_tanks.get_mut(&src_pos) {
                                        let _ = t.take_fluid(xfer);
                                    } else if let Some(d) = st.storage.drains.get_mut(&src_pos) {
                                        let _ = d.take_fluid(xfer);
                                    }
                                }
                            }
                            break;
                        }
                    }
                }
                let depot_pos = [spos[0], spos[1] - 2, spos[2]];
                let recipe_opt = st.storage.depots.get(&depot_pos).and_then(|held| {
                    let sp = st.storage.spouts.get(&spos)?;
                    let (fid, amt) = sp.tank.fluid.as_ref()?;
                    let (out_id, cost) = recipes::spouting_result(&held.item_id, fid)?;
                    (*amt >= cost).then_some((out_id, cost, fid.clone()))
                });
                if let Some((out_id, cost, fid)) = recipe_opt {
                    let mut fire_now = false;
                    let mut drip_now = false;
                    if let Some(sp) = st.storage.spouts.get_mut(&spos) {
                        if sp.processing_ticks < 0 {
                            sp.processing_ticks = 20;
                            sounds.push((
                                "minecraft:item.bucket.empty",
                                [spos[0] as f64 + 0.5, spos[1] as f64 - 0.5, spos[2] as f64 + 0.5],
                                0.55,
                                1.1,
                            ));
                        } else {
                            sp.processing_ticks -= 1;
                            if sp.processing_ticks >= 8 {
                                drip_now = true;
                            }
                            if sp.processing_ticks == 5 {
                                fire_now = true;
                                let _ = sp.tank.take_fluid(cost);
                            }
                        }
                    }
                    if drip_now {
                        let pk = if fid == "minecraft:lava" { 2 } else { 1 };
                        st.pending_env_particles.push((
                            [spos[0] as f64 + 0.5, spos[1] as f64 - 0.25, spos[2] as f64 + 0.5],
                            [0.0, -0.14, 0.0],
                            pk,
                        ));
                    }
                    if fire_now {
                        if let Some(h) = st.storage.depots.get_mut(&depot_pos) {
                            h.item_id = out_id.to_owned();
                            h.count = 1;
                        }
                        let pk = if fid == "minecraft:lava" { 2 } else { 1 };
                        for i in 0..10 {
                            let a = i as f64 * 0.628;
                            st.pending_env_particles.push((
                                [spos[0] as f64 + 0.5, spos[1] as f64 - 1.15, spos[2] as f64 + 0.5],
                                [a.cos() * 0.08, 0.12, a.sin() * 0.08],
                                pk,
                            ));
                        }
                    }
                } else if let Some(sp) = st.storage.spouts.get_mut(&spos) {
                    if sp.processing_ticks >= 0 {
                        sp.processing_ticks -= 1;
                    }
                }
            }

            // 13. Crushing Wheels: Exact 1-block gap pair + strict inward-spin crushing rule (BUG-13!)
            let crushers: Vec<([i32; 3], Axis, f32)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|(_, n)| n.block_id == "create:crushing_wheel" && n.rpm.abs() > 0.1)
                .map(|(&p, n)| (p, n.axis, n.rpm))
                .collect();
            for &(wpos, waxis, wrpm) in &crushers {
                // Check partner +2 blocks away along X or Z (perpendicular to wheel axis)
                let pair_off = match waxis {
                    Axis::Z => [2, 0, 0],
                    Axis::X => [0, 0, 2],
                    Axis::Y => continue,
                };
                let partner = [wpos[0] + pair_off[0], wpos[1], wpos[2] + pair_off[2]];
                let Some(prec) = st.kinetics.nodes.get(&partner) else {
                    continue;
                };
                if prec.block_id != "create:crushing_wheel"
                    || prec.axis != waxis
                    || prec.rpm.abs() < 0.1
                {
                    continue;
                }
                // Opposite signs required for inward/outward pair!
                if wrpm.signum() == prec.rpm.signum() {
                    continue;
                }
                let gap = [wpos[0] + pair_off[0] / 2, wpos[1], wpos[2] + pair_off[2] / 2];
                // Exact inward-spin check (`CrushingWheelBlock.updateControllers`):
                // For Axis::Z pair along +X: left wheel (`wpos`) must spin CW (`< 0` or `> 0`) inward;
                // right wheel (`partner`) opposite!
                let inward = match waxis {
                    Axis::Z => wrpm > 0.0 && prec.rpm < 0.0,
                    Axis::X => wrpm < 0.0 && prec.rpm > 0.0,
                    Axis::Y => false,
                };
                for (idx, (ent, stack, epos)) in world_items.iter().enumerate() {
                    if absorbed_indices.contains(&idx) {
                        continue;
                    }
                    let gx = (epos[0] - (gap[0] as f64 + 0.5)).abs();
                    let gy = (epos[1] - (gap[1] as f64 + 0.5)).abs();
                    let gz = (epos[2] - (gap[2] as f64 + 0.5)).abs();
                    if gx <= 0.65 && gz <= 0.65 && gy <= 0.85 {
                        if !inward {
                            // Outward spin rejects items upward!
                            if let Some(in_id) = resolve_item_with_state(host, &mut st, stack.item()) {
                                let _ = in_id;
                            }
                            continue;
                        }
                        if let Some(in_id) = resolve_item_with_state(host, &mut st, stack.item()) {
                            if let Some((out_id, out_count)) = recipes::milling_result(&in_id) {
                                discards.push(*ent);
                                absorbed_indices.insert(idx);
                                st.pending_item_particles.push((
                                    [gap[0] as f64 + 0.5, gap[1] as f64 + 0.5, gap[2] as f64 + 0.5],
                                    in_id.clone(),
                                    10,
                                    false,
                                ));
                                spawns.push((
                                    [gap[0] as f64 + 0.5, gap[1] as f64 - 0.55, gap[2] as f64 + 0.5],
                                    out_id,
                                    stack.count().saturating_mul(out_count).min(64),
                                    [0.0, -0.1, 0.0],
                                ));
                                sounds.push((
                                    "minecraft:block.grindstone.use",
                                    [gap[0] as f64 + 0.5, gap[1] as f64 + 0.5, gap[2] as f64 + 0.5],
                                    0.35,
                                    0.9,
                                ));
                            }
                        }
                    }
                }
            }

            // 14. Drain queued Fluid Tank vertical merge updates (BUG-08!)
            if !st.pending_tank_sync.is_empty() {
                tank_sync_positions = st.pending_tank_sync.drain().collect();
            }

            // 15. Smooth IRL-like Mechanical Piston Contraption (`MechanicalPistonBlockEntity` + `LinearActuatorBlockEntity`!)
            let dir_to_str = |d: Dir| match d {
                Dir::Up => "up",
                Dir::Down => "down",
                Dir::North => "north",
                Dir::South => "south",
                Dir::East => "east",
                Dir::West => "west",
            };
            let is_passable_for_piston = |s: &str| {
                s.starts_with("minecraft:air")
                    || s.starts_with("minecraft:cave_air")
                    || s.starts_with("minecraft:void_air")
                    || s.starts_with("minecraft:short_grass")
                    || s.starts_with("minecraft:tall_grass")
                    || s.starts_with("minecraft:water")
            };
            let is_immovable_for_piston = |s: &str| {
                s.starts_with("minecraft:obsidian")
                    || s.starts_with("minecraft:crying_obsidian")
                    || s.starts_with("minecraft:bedrock")
                    || s.starts_with("minecraft:barrier")
                    || s.starts_with("create:mechanical_piston")
                    || s.starts_with("create:sticky_mechanical_piston")
            };

            // 15a. Advance already-moving piston contraptions smoothly every tick (`clamp(rpm/512, -0.49, 0.49)`)!
            let moving_keys: Vec<[i32; 3]> = st.moving_pistons.keys().copied().collect();
            for ppos in moving_keys {
                let waking = st.saves.is_waking(ppos, st.tick_counter);
                let node_opt = st.kinetics.nodes.get(&ppos).and_then(|n| {
                    matches!(
                        n.block_id.as_str(),
                        "create:mechanical_piston" | "create:sticky_mechanical_piston"
                    )
                    .then_some(n.rpm)
                });
                let mut should_disassemble = false;
                if let Some(mp) = st.moving_pistons.get_mut(&ppos) {
                    mp.prev_offset = mp.offset;
                    match node_opt {
                        None => should_disassemble = true,
                        Some(rpm) if rpm.abs() < 0.1 => should_disassemble = !waking,
                        Some(rpm) => {
                            let speed = (rpm / 512.0).clamp(-0.49, 0.49);
                            let fv = mp.facing.vector();
                            // If extending into a new integer cell ahead of the leading block, check obstacle collision
                            if speed > 0.0 {
                                let lead_off = mp.pushed_blocks.len() as i32;
                                let next_cell = (mp.offset + speed).ceil() as i32 + lead_off;
                                let cur_cell = mp.offset.ceil() as i32 + lead_off;
                                if next_cell > cur_cell && next_cell <= mp.extension_length + lead_off {
                                    let cp = [
                                        ppos[0] + fv[0] * next_cell,
                                        ppos[1] + fv[1] * next_cell,
                                        ppos[2] + fv[2] * next_cell,
                                    ];
                                    let cs = overworld
                                        .block_state(host, cp)
                                        .and_then(|b| host.block_state_string(b))
                                        .unwrap_or_else(|| "minecraft:air".to_owned());
                                    if !is_passable_for_piston(&cs) {
                                        mp.offset = mp.offset.floor();
                                        should_disassemble = true;
                                    }
                                }
                            }
                            if !should_disassemble {
                                mp.offset = (mp.offset + speed).clamp(0.0, mp.extension_length as f32);
                                if (speed > 0.0 && mp.offset >= mp.extension_length as f32 - 0.001)
                                    || (speed < 0.0 && mp.offset <= 0.001)
                                {
                                    should_disassemble = true;
                                }
                            }
                        }
                    }
                }
                if should_disassemble {
                    if let Some(mp) = st.moving_pistons.remove(&ppos) {
                        let fv = mp.facing.vector();
                        let bv = mp.facing.opposite().vector();
                        let dir_str = dir_to_str(mp.facing);
                        let htype = if mp.sticky { "sticky" } else { "normal" };
                        let final_ext = mp.offset.round().clamp(0.0, mp.extension_length as f32) as i32;
                        let rem_back = (mp.extension_length - final_ext).max(0);
                        // Restore unused poles behind the piston
                        for s in 1..=rem_back {
                            let bp = [ppos[0] + bv[0] * s, ppos[1] + bv[1] * s, ppos[2] + bv[2] * s];
                            block_state_writes.push((
                                bp,
                                format!("create:piston_extension_pole[facing={dir_str}]"),
                            ));
                        }
                        if final_ext == 0 {
                            if let Some(cur_s) = overworld
                                .block_state(host, ppos)
                                .and_then(|b| host.block_state_string(b))
                            {
                                if cur_s.starts_with("create:mechanical_piston")
                                    || cur_s.starts_with("create:sticky_mechanical_piston")
                                {
                                    block_state_writes.push((
                                        ppos,
                                        replace_prop_in_state_str(&cur_s, "state", "retracted"),
                                    ));
                                }
                            }
                            for (dist, bs_s) in mp.pushed_blocks {
                                let dp = [ppos[0] + fv[0] * dist, ppos[1] + fv[1] * dist, ppos[2] + fv[2] * dist];
                                block_state_writes.push((dp, bs_s));
                            }
                        } else {
                            if let Some(cur_s) = overworld
                                .block_state(host, ppos)
                                .and_then(|b| host.block_state_string(b))
                            {
                                if cur_s.starts_with("create:mechanical_piston")
                                    || cur_s.starts_with("create:sticky_mechanical_piston")
                                {
                                    block_state_writes.push((
                                        ppos,
                                        replace_prop_in_state_str(&cur_s, "state", "extended"),
                                    ));
                                }
                            }
                            for s in 1..final_ext {
                                let fp = [ppos[0] + fv[0] * s, ppos[1] + fv[1] * s, ppos[2] + fv[2] * s];
                                block_state_writes.push((
                                    fp,
                                    format!("create:piston_extension_pole[facing={dir_str}]"),
                                ));
                            }
                            let hp = [
                                ppos[0] + fv[0] * final_ext,
                                ppos[1] + fv[1] * final_ext,
                                ppos[2] + fv[2] * final_ext,
                            ];
                            block_state_writes.push((
                                hp,
                                format!("create:mechanical_piston_head[facing={dir_str},type={htype}]"),
                            ));
                            for (dist, bs_s) in mp.pushed_blocks {
                                let d = final_ext + dist;
                                let dp = [ppos[0] + fv[0] * d, ppos[1] + fv[1] * d, ppos[2] + fv[2] * d];
                                block_state_writes.push((dp, bs_s));
                            }
                        }
                        sounds.push((
                            if final_ext == 0 {
                                "minecraft:block.piston.contract"
                            } else {
                                "minecraft:block.piston.extend"
                            },
                            [ppos[0] as f64 + 0.5, ppos[1] as f64 + 0.5, ppos[2] as f64 + 0.5],
                            0.45,
                            1.0,
                        ));
                    }
                }
            }

            // 15b. Assemble idle powered Mechanical Pistons into smooth `MovingPiston` contraptions!
            let pistons: Vec<([i32; 3], Dir, f32, bool)> = st
                .kinetics
                .nodes
                .iter()
                .filter(|&(p, n)| {
                    !st.moving_pistons.contains_key(p)
                        && matches!(
                            n.block_id.as_str(),
                            "create:mechanical_piston" | "create:sticky_mechanical_piston"
                        )
                        && n.rpm.abs() > 0.1
                })
                .map(|(&p, n)| (p, n.facing, n.rpm, n.block_id == "create:sticky_mechanical_piston"))
                .collect();
            for (ppos, pdir, prpm, is_sticky) in pistons {
                let speed = (prpm / 512.0).clamp(-0.49, 0.49);
                let fv = pdir.vector();
                let bv = pdir.opposite().vector();
                // Count poles behind
                let mut back_poles = 0i32;
                for s in 1..=32i32 {
                    let bp = [ppos[0] + bv[0] * s, ppos[1] + bv[1] * s, ppos[2] + bv[2] * s];
                    let ok = overworld
                        .block_state(host, bp)
                        .and_then(|b| host.block_state_string(b))
                        .is_some_and(|st_s| st_s.starts_with("create:piston_extension_pole"));
                    if ok {
                        back_poles += 1;
                    } else {
                        break;
                    }
                }
                // Locate piston head & front poles
                let mut head_dist: Option<i32> = None;
                for s in 1..=33i32 {
                    let fp = [ppos[0] + fv[0] * s, ppos[1] + fv[1] * s, ppos[2] + fv[2] * s];
                    let bs_s = overworld
                        .block_state(host, fp)
                        .and_then(|b| host.block_state_string(b));
                    match bs_s.as_deref() {
                        Some(st_s) if st_s.starts_with("create:piston_extension_pole") => continue,
                        Some(st_s) if st_s.starts_with("create:mechanical_piston_head") => {
                            head_dist = Some(s);
                            break;
                        }
                        _ => break,
                    }
                }
                let initial_ext = head_dist.unwrap_or(0);
                let extension_length = back_poles + initial_ext;
                if extension_length <= 0 {
                    continue;
                }
                let can_extend = speed > 0.001 && initial_ext < extension_length;
                let can_retract = speed < -0.001 && initial_ext > 0;
                if !can_extend && !can_retract {
                    continue;
                }
                let mut pushed_blocks: Vec<(i32, String)> = Vec::new();
                let mut blocked = false;
                if can_extend {
                    for k in 1..=9i32 {
                        let d = initial_ext + k;
                        let cp = [ppos[0] + fv[0] * d, ppos[1] + fv[1] * d, ppos[2] + fv[2] * d];
                        let cs = overworld
                            .block_state(host, cp)
                            .and_then(|b| host.block_state_string(b))
                            .unwrap_or_else(|| "minecraft:air".to_owned());
                        if is_passable_for_piston(&cs) {
                            break;
                        }
                        if k == 9 || is_immovable_for_piston(&cs) {
                            blocked = true;
                            break;
                        }
                        pushed_blocks.push((k, cs));
                    }
                } else if can_retract && is_sticky {
                    let d = initial_ext + 1;
                    let cp = [ppos[0] + fv[0] * d, ppos[1] + fv[1] * d, ppos[2] + fv[2] * d];
                    if let Some(cs) = overworld
                        .block_state(host, cp)
                        .and_then(|b| host.block_state_string(b))
                    {
                        if !is_passable_for_piston(&cs) && !is_immovable_for_piston(&cs) {
                            pushed_blocks.push((1, cs));
                        }
                    }
                }
                if blocked {
                    continue;
                }
                // Remove static poles, head, and pushed blocks into our live smooth `MovingPiston`!
                for s in 1..=back_poles {
                    let bp = [ppos[0] + bv[0] * s, ppos[1] + bv[1] * s, ppos[2] + bv[2] * s];
                    block_state_writes.push((bp, "minecraft:air".to_owned()));
                }
                for s in 1..=initial_ext {
                    let fp = [ppos[0] + fv[0] * s, ppos[1] + fv[1] * s, ppos[2] + fv[2] * s];
                    block_state_writes.push((fp, "minecraft:air".to_owned()));
                }
                for (dist, _) in &pushed_blocks {
                    let d = initial_ext + *dist;
                    let dp = [ppos[0] + fv[0] * d, ppos[1] + fv[1] * d, ppos[2] + fv[2] * d];
                    block_state_writes.push((dp, "minecraft:air".to_owned()));
                }
                if let Some(cur_s) = overworld
                    .block_state(host, ppos)
                    .and_then(|b| host.block_state_string(b))
                {
                    block_state_writes.push((
                        ppos,
                        replace_prop_in_state_str(&cur_s, "state", "moving"),
                    ));
                }
                let start_off = initial_ext as f32;
                let first_off = (start_off + speed).clamp(0.0, extension_length as f32);
                st.moving_pistons.insert(
                    ppos,
                    MovingPiston {
                        facing: pdir,
                        sticky: is_sticky,
                        extension_length,
                        offset: first_off,
                        prev_offset: start_off,
                        pushed_blocks,
                    },
                );
                sounds.push((
                    "minecraft:block.piston.extend",
                    [ppos[0] as f64 + 0.5, ppos[1] as f64 + 0.5, ppos[2] as f64 + 0.5],
                    0.45,
                    0.95,
                ));
            }

            // 16. Mechanical Pump + Fluid Pipe transfer (every 4 ticks!)
            if st.tick_counter % 4 == 0 {
                let pumps: Vec<([i32; 3], Dir, f32)> = st
                    .kinetics
                    .nodes
                    .iter()
                    .filter(|(_, n)| n.block_id == "create:mechanical_pump" && n.rpm.abs() > 0.1)
                    .map(|(&p, n)| (p, n.facing, n.rpm))
                    .collect();
                for (pump_pos, pdir, prpm) in pumps {
                    let in_dir = if prpm >= 0.0 { pdir.opposite() } else { pdir };
                    let out_dir = if prpm >= 0.0 { pdir } else { pdir.opposite() };
                    let bfs_pipe_endpoint = |start_dir: Dir, want_source: bool| -> Option<([i32; 3], u8, Option<String>)> {
                        // kind: 0=tank, 1=drain, 2=basin, 3=spout, 4=world_water, 5=world_lava
                        let v = start_dir.vector();
                        let first = [pump_pos[0] + v[0], pump_pos[1] + v[1], pump_pos[2] + v[2]];
                        let mut queue = std::collections::VecDeque::new();
                        let mut seen = HashSet::new();
                        seen.insert(pump_pos);
                        seen.insert(first);
                        queue.push_back((first, 0u8));
                        while let Some((cur, dist)) = queue.pop_front() {
                            if dist > 16 {
                                continue;
                            }
                            if st.storage.fluid_tanks.contains_key(&cur) {
                                return Some((cur, 0, None));
                            }
                            if st.storage.drains.contains_key(&cur) {
                                return Some((cur, 1, None));
                            }
                            if st.known_basins.contains(&cur) {
                                return Some((cur, 2, None));
                            }
                            if !want_source && st.storage.spouts.contains_key(&cur) {
                                return Some((cur, 3, None));
                            }
                            let cur_s = overworld
                                .block_state(host, cur)
                                .and_then(|b| host.block_state_string(b))
                                .unwrap_or_default();
                            if want_source {
                                if cur_s.starts_with("minecraft:water") {
                                    return Some((cur, 4, Some("minecraft:water".to_owned())));
                                }
                                if cur_s.starts_with("minecraft:lava") {
                                    return Some((cur, 5, Some("minecraft:lava".to_owned())));
                                }
                            }
                            if cur_s.starts_with("create:fluid_pipe")
                                || cur_s.starts_with("create:glass_fluid_pipe")
                                || cur_s.starts_with("create:encased_fluid_pipe")
                                || cur_s.starts_with("create:fluid_valve")
                            {
                                for d in Dir::ALL {
                                    let dv = d.vector();
                                    let nxt = [cur[0] + dv[0], cur[1] + dv[1], cur[2] + dv[2]];
                                    if seen.insert(nxt) {
                                        queue.push_back((nxt, dist + 1));
                                    }
                                }
                            }
                        }
                        None
                    };
                    if let (Some((src_p, src_k, src_world_f)), Some((dst_p, dst_k, _))) = (
                        bfs_pipe_endpoint(in_dir, true),
                        bfs_pipe_endpoint(out_dir, false),
                    ) {
                        if src_p != dst_p {
                            let rate = ((prpm.abs() * 3.0).clamp(25.0, 500.0)) as u32;
                            let pulled: Option<(String, u32, bool)> = match src_k {
                                0 => st.storage.fluid_tanks.get(&src_p).and_then(|c| {
                                    c.fluid.as_ref().map(|(f, a)| (f.clone(), if c.creative { rate } else { (*a).min(rate) }, c.creative))
                                }),
                                1 => st.storage.drains.get(&src_p).and_then(|c| {
                                    c.fluid.as_ref().map(|(f, a)| (f.clone(), (*a).min(rate), false))
                                }),
                                2 => st.storage.basins.get(&src_p).and_then(|b| {
                                    b.fluid.as_ref().map(|(f, a)| (f.clone(), (*a).min(rate), false))
                                }),
                                4 | 5 => src_world_f.map(|f| (f, rate, true)),
                                _ => None,
                            };
                            if let Some((fid, amt, infinite)) = pulled {
                                if amt > 0 {
                                    let pushed = match dst_k {
                                        0 => st.storage.fluid_tanks.get_mut(&dst_p).is_some_and(|c| c.add_fluid(&fid, amt)),
                                        1 => st.storage.drains.get_mut(&dst_p).is_some_and(|c| c.add_fluid(&fid, amt)),
                                        2 => st.storage.basins.entry(dst_p).or_default().add_fluid(&fid, amt),
                                        3 => st.storage.spouts.get_mut(&dst_p).is_some_and(|sp| sp.tank.add_fluid(&fid, amt)),
                                        _ => false,
                                    };
                                    if pushed && !infinite {
                                        match src_k {
                                            0 => {
                                                if let Some(c) = st.storage.fluid_tanks.get_mut(&src_p) {
                                                    let _ = c.take_fluid(amt);
                                                }
                                            }
                                            1 => {
                                                if let Some(c) = st.storage.drains.get_mut(&src_p) {
                                                    let _ = c.take_fluid(amt);
                                                }
                                            }
                                            2 => {
                                                if let Some(b) = st.storage.basins.get_mut(&src_p) {
                                                    let _ = b.take_fluid(amt);
                                                }
                                            }
                                            _ => {}
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // 17. Steam Engine + Boiler power generation (every 10 ticks!)
            if st.tick_counter % 10 == 0 {
                let engines: Vec<[i32; 3]> = st
                    .kinetics
                    .nodes
                    .iter()
                    .filter(|(_, n)| n.block_id == "create:steam_engine")
                    .map(|(&p, _)| p)
                    .collect();
                for epos in engines {
                    let mut target_rpm = 0.0f32;
                    for d in Dir::ALL {
                        let dv = d.vector();
                        let tpos = [epos[0] + dv[0], epos[1] + dv[1], epos[2] + dv[2]];
                        if !st.storage.fluid_tanks.contains_key(&tpos) {
                            continue;
                        }
                        // Walk down to bottom of tank column
                        let mut bot = tpos;
                        let mut has_water = false;
                        while let Some(t) = st.storage.fluid_tanks.get(&[bot[0], bot[1] - 1, bot[2]]) {
                            if t.fluid.as_ref().is_some_and(|(f, a)| f == "minecraft:water" && *a > 0) {
                                has_water = true;
                            }
                            bot[1] -= 1;
                        }
                        let mut cur = bot;
                        while let Some(t) = st.storage.fluid_tanks.get(&cur) {
                            if t.fluid.as_ref().is_some_and(|(f, a)| f == "minecraft:water" && *a > 0) {
                                has_water = true;
                            }
                            cur[1] += 1;
                        }
                        if !has_water {
                            continue;
                        }
                        let under = [bot[0], bot[1] - 1, bot[2]];
                        if let Some(b) = st.burners.get(&under) {
                            if b.burner.heat >= Heat::Kindled {
                                target_rpm = 64.0;
                                break;
                            } else if b.burner.heat >= Heat::Smouldering {
                                target_rpm = target_rpm.max(16.0);
                            }
                        } else if let Some(us) = overworld
                            .block_state(host, under)
                            .and_then(|b| host.block_state_string(b))
                        {
                            if us.starts_with("minecraft:campfire")
                                || us.starts_with("minecraft:soul_campfire")
                                || us.starts_with("minecraft:lava")
                                || us.starts_with("minecraft:magma_block")
                            {
                                target_rpm = target_rpm.max(16.0);
                            }
                        }
                    }
                    if let Some(rec) = st.kinetics.nodes.get_mut(&epos) {
                        if (rec.source_rpm - target_rpm).abs() > 0.01 {
                            rec.source_rpm = target_rpm;
                            st.kinetics.dirty = true;
                        }
                    }
                }
            }

            // Under the same lock as the new state, so no frame sees one without the other.
            st.server_clock.tick();
        }

        // Execute world writes cleanly outside the mutex lock!
        finish_deferring(host);
        belt_hooks::apply_writes(host, overworld, belt_writes);
        funnel_hooks::apply_writes(host, overworld, funnel_writes);
        chute_hooks::apply_writes(host, overworld, chute_writes);
        tunnel_hooks::apply_writes(host, overworld, tunnel_writes);

        for (bid, bpos, stage) in break_progress_writes {
            let _ = overworld.set_break_progress(host, bid, bpos, stage);
        }

        for (bpos, bs) in break_effects {
            let _ = overworld.block_break_effect(host, bpos, bs);
        }

        for (ent, dmg) in drill_hurts {
            let _ = ent.hurt(host, "minecraft:generic", dmg, None, None);
        }

        for tpos in tank_sync_positions {
            if let Some(bs) = overworld.block_state(host, tpos) {
                if let Some(s) = host.block_state_string(bs) {
                    if s.starts_with("create:fluid_tank") {
                        let has_above = overworld
                            .block_state(host, [tpos[0], tpos[1] + 1, tpos[2]])
                            .and_then(|b| host.block_state_string(b))
                            .is_some_and(|st_s| st_s.starts_with("create:fluid_tank"));
                        let has_below = overworld
                            .block_state(host, [tpos[0], tpos[1] - 1, tpos[2]])
                            .and_then(|b| host.block_state_string(b))
                            .is_some_and(|st_s| st_s.starts_with("create:fluid_tank"));
                        let want_top = if has_above { "false" } else { "true" };
                        let want_bot = if has_below { "false" } else { "true" };
                        let ns = replace_prop_in_state_str(
                            &replace_prop_in_state_str(&s, "top", want_top),
                            "bottom",
                            want_bot,
                        );
                        if ns != s {
                            if let Some(new_state) = host.block_state_id(&ns) {
                                let _ = overworld.set_block(
                                    host,
                                    tpos,
                                    new_state,
                                    BlockUpdateFlags::CLIENTS,
                                );
                            }
                        }
                    }
                }
            }
        }

        for (wpos, state_str) in block_state_writes {
            if let Some(new_state) = host.block_state_id(&state_str) {
                let _ = overworld.set_block(
                    host,
                    wpos,
                    new_state,
                    BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                );
            }
        }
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

        for (saw_pos, cut, broken) in felled {
            saw::fell(host, overworld, saw_pos, cut, &broken);
        }
        saw::apply_writes(host, overworld, saw_writes);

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
