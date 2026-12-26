mod actuators;
mod gantries;
mod addresses;
mod advancements;
mod arm_hooks;
mod basin_hooks;
mod basin_recipes;
mod bells;
mod belt_hooks;
mod belts;
mod brackets;
mod chute_hooks;
mod chutes;
mod tracks;
mod chassis;
mod copycats;
mod sliding_doors;
mod sticker;
mod crafter_hooks;
mod deployer_hooks;
mod deployer_recipes;
mod dims;
mod drill;
mod depots;
mod crusher;
mod crushing_recipes;
mod engine;
mod fan_hooks;
mod fan_recipes;
mod millstone;
mod frame_clock;
mod funnel_hooks;
mod funnels;
mod tunnel_hooks;
mod tunnels;
mod turntables;
mod valves;
mod goggles_hud;
mod package_entity;
mod packager;
mod packager_hooks;
mod packages;
mod persistence;
mod pillars;
mod placement_helpers;
mod hopper_hooks;
mod item_models;
mod real_items;
mod jei;
mod recipes;
mod recipes_data;
mod redstone;
mod render;
mod saw;
mod saw_recipes;
mod value_settings;
mod pipe_hooks;
mod pipes;
mod hose_hooks;
mod hoses;
mod spout_hooks;
mod tank_hooks;
mod tanks;
mod vault_hooks;
mod steam_hooks;
mod repackager;
mod requester;
mod chain_conveyor;
mod conveyor_hooks;
mod frogport_hooks;
mod frogport_screen;
mod frogports;
mod stock;
mod stock_hooks;
mod stock_screen;
mod whistles;
mod boards;
mod links;
mod link_screen;
mod nixie;
mod category_screen;
mod craftables;
mod filter_screen;
mod filters;
mod fixtures;
mod nozzles;
mod observers;
mod seats;
mod sequenced;
mod threshold_screen;
mod windmills;
mod carried_tools;
mod connected;
mod contacts;
mod contraptions;
mod turning;
mod clipboard;
mod clipboard_screen;
mod cloths;
mod hat_heads;
mod keepers;
mod gauge_hooks;
mod gauge_screen;
mod gauges;
mod gearshifts;
mod outliner;
mod glue;
mod vaults;
mod world_kinetics;
mod wrench;
pub use engine::*;

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

use crate::engine::burner::{Burner, Candidate, Fuel, Heat};
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::engine::pressing::{Action as PressAction, PressMode};
use mod_api::BlockShapeKind;
use mod_api::{
    BlockChangedEvent, BlockMetadata, BlockPart, BlockState, BlockUpdateFlags, ChunkLoadEvent, ClientHost,
    ClientResourcesReloadedEvent, ClientSetupEvent, ClientTickPostEvent, CrosshairTarget,
    Direction, Flow, Hand, Hooks, Host, HostSide, Identifier, InteractionResult, ItemKey,
    ItemStack, KeyMappingPreEvent, LevelDimension, LevelHost, LevelTickPostEvent, LevelTickPreEvent, LivingEquipmentChangeEvent,
    LivingDropsEvent, LivingExperienceDropEvent,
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
use render::{BurnerRecord, CreateModels, STANDALONE_MODEL_IDS};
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
    fans: HashMap<[i32; 3], fan_hooks::Current>,
    /// Items in an air current this tick, for the client's particles.
    fan_puffs: Vec<([f64; 3], engine::fan::ProcessingType)>,
    fan_random: belt_hooks::BeltRandom,
    fan_particles: Option<fan_hooks::Particles>,
    crit_particle_key: Option<ParticleKey>,
    /// Ropes that lost a piece, and pulleys whose rope goes back into the world.
    snapped: Vec<actuators::Snap>,
    lowered: Vec<([i32; 3], u32)>,
    enchanted_hit_key: Option<ParticleKey>,
    placing_tanks: Vec<tank_hooks::Placing>,
    item_names: HashMap<ItemKey, String>,
    models: CreateModels,
    value_ui: ValueUiState,
    goggles_hud: GogglesHudState,
    wearing_goggles: bool,
    tick_counter: u64,
    arm_selection: arm_hooks::Selection,
    hoppers: hopper_hooks::Hoppers,
    last_basin_bucket_tick: u64,
    camera_pos: Option<[i32; 3]>,
    last_scan_cell: Option<[i32; 3]>,
    pending_scans: Vec<ScanJob>,
    /// Active Placement Helper directional arrow frame `0..16` in `placement_indicator.png`
    active_helper_arrow: Option<usize>,
    /// Registered vanilla particle keys for `add_particle`
    flame_particle_key: Option<ParticleKey>,
    soul_flame_particle_key: Option<ParticleKey>,
    soul_particle_key: Option<ParticleKey>,
    splash_particle_key: Option<ParticleKey>,
    pipe_particle_keys: Option<[ParticleKey; 3]>,
    /// Fluid particles to show: the fluid, where, and how they move.
    fluid_drops: Vec<(String, [f64; 3], [f64; 3])>,
    /// Boxes in which fluid flows again, left by broken Hose Pulleys.
    hose_wakes: Vec<([i32; 3], [i32; 3])>,
    broken_brackets: Vec<([i32; 3], String)>,
    /// Fluid that flows on at that tick.
    fluid_ticks: Vec<(u64, [i32; 3])>,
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
    placing_vaults: Vec<vault_hooks::Placing>,
    /// The blocks of structures that just stopped.
    landings: Vec<contraptions::Landing>,
    /// Advancements earned this tick, by player.
    awards: Vec<(u128, &'static str)>,
    /// How the machines on moving structures are drawn.
    ghosts: HashMap<contraptions::Owner, contraptions::Ghost>,
    shells: HashMap<contraptions::Owner, contraptions::Shell>,
    glue: glue::Handler,
    stock: stock_hooks::Stock,
    chains: conveyor_hooks::Chains,
    frog: frogport_hooks::Client,
    gauges: gauge_hooks::Gauging,
    cloths: cloths::Cloths,
    clipboards: clipboard::Boards,
    clipboard_ui: Option<clipboard_screen::Ui>,
    stock_ui: Option<stock_screen::Ui>,
    requester_ui: Option<requester::Ui>,
    sequencer_ui: Option<gearshifts::Ui>,
    threshold_ui: Option<threshold_screen::Ui>,
    link_ui: Option<link_screen::Ui>,
    filter_ui: Option<filter_screen::Ui>,
    category_ui: Option<category_screen::Ui>,
    filter_edits: Vec<filter_screen::Edit>,
    links: links::Links,
    fixtures: fixtures::Client,
    boards: HashMap<engine::kinetics::Pos, boards::Shown>,
    /// Instructions chosen on the client: by whom, and where.
    sequencer_edits: Vec<(u128, [i32; 3], Vec<sequenced_gearshift::Instruction>)>,
    dropped_stacks: Vec<([i32; 3], engine::transport::Stack<ItemStack>)>,
    /// What a broken machine held.
    dropped_items: Vec<([i32; 3], HeldItem)>,
    /// Item particles of Mixers and Presses: the item, where, and how fast.
    basin_crumbs: Vec<(String, [f64; 3], [f64; 3])>,
    dropped_deployer_items: Vec<([i32; 3], ItemStack)>,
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
    static STATE: OnceLock<dims::PerLevel<CreateState>> = OnceLock::new();
    STATE.get_or_init(Default::default).here()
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
        self.fans.clear();
        self.fan_puffs.clear();
        fan_hooks::forget_world();
        vault_hooks::forget_world();
        redstone::forget_world();
        packager_hooks::forget_world();
        package_entity::forget_world();
        seats::forget_world();
        keepers::forget_world();
        nozzles::forget_world();
        bells::forget_world();
        valves::forget_world();
        copycats::forget_world();
        chassis::forget_world();
        sticker::forget_world();
        tracks::forget_world();
        sliding_doors::forget_world();
        self.placing_vaults.clear();
        self.landings.clear();
        self.ghosts.clear();
        self.shells.clear();
        self.glue.forget();
        self.stock = stock_hooks::Stock::default();
        self.chains.forget();
        self.frog = frogport_hooks::Client::default();
        self.gauges = gauge_hooks::Gauging::default();
        self.cloths = cloths::Cloths::default();
        self.clipboards = clipboard::Boards::default();
        self.clipboard_ui = None;
        frogport_hooks::forget_world();
        self.stock_ui = None;
        self.requester_ui = None;
        requester::forget_world();
        self.sequencer_ui = None;
        self.threshold_ui = None;
        self.link_ui = None;
        self.filter_ui = None;
        self.category_ui = None;
        self.filter_edits.clear();
        filters::forget_world();
        self.links = links::Links::default();
        self.fixtures = fixtures::Client::default();
        self.boards.clear();
        self.sequencer_edits.clear();
        gearshifts::forget_world();
        crusher::forget_world();
        self.snapped.clear();
        self.lowered.clear();
        self.placing_tanks.clear();
        tank_hooks::forget_world();
        self.last_scan_cell = None;
        self.pending_scans.clear();
        self.belts = belts::BeltWorld::default();
        self.belt_first.clear();
        self.funnels = funnel_hooks::Funnels::default();
        self.tunnels = tunnels::Tunnels::default();
        self.changed_blocks.clear();
        self.dropped_stacks.clear();
        self.dropped_items.clear();
        self.basin_crumbs.clear();
        self.fluid_drops.clear();
        self.hose_wakes.clear();
        self.broken_brackets.clear();
        self.fluid_ticks.clear();
        self.dropped_deployer_items.clear();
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
        } else if panel.board == value_settings::Board::Arm {
            let mode = engine::mechanical_arm::SelectionMode::from_index(panel.hovered.value);
            self.pending_filters.push((panel.pos, funnel_hooks::FilterChange::ArmMode(mode)));
        } else if matches!(panel.board, value_settings::Board::Windmill | value_settings::Board::Bearing | value_settings::Board::Clock | value_settings::Board::Actuator) {
            let change = funnel_hooks::FilterChange::BearingSetting(panel.hovered.value);
            self.pending_filters.push((panel.pos, change));
        } else if panel.board == value_settings::Board::Gauge {
            if let Some(at) = self.gauges.client.held.take() {
                let count = panel.hovered.value.max(0) as u32;
                self.gauges.asks.push(gauge_hooks::Ask::Amount { at, count, up_to: panel.hovered.row == 0 });
            }
        } else if panel.board == value_settings::Board::Valve {
            let change = funnel_hooks::FilterChange::Valve(panel.hovered.row, panel.hovered.value);
            self.pending_filters.push((panel.pos, change));
        } else if let value_settings::Board::Chassis { .. } = panel.board {
            chassis::set(panel.pos, panel.hovered.value);
        } else if panel.board == value_settings::Board::Price {
            let change = funnel_hooks::FilterChange::Price(panel.hovered.value.max(1) as u32);
            self.pending_filters.push((panel.pos, change));
        } else if panel.board == value_settings::Board::Interval {
            let change = funnel_hooks::FilterChange::Interval(panel.hovered.row, panel.hovered.value);
            self.pending_filters.push((panel.pos, change));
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

/// The Deployer whose filter slot is under the crosshair.
fn aimed_deployer_slot(host: &dyn ClientHost) -> Option<[i32; 3]> {
    let CrosshairTarget::Block {
        pos, hit, state, ..
    } = host.crosshair_target()?
    else {
        return None;
    };
    let pos = [pos.x, pos.y, pos.z];
    let state = host.block_state_string(state)?;
    let aimed = deployer_hooks::hits_filter_slot(&state, pos, Dir::from_vector(hit.face)?, hit.point);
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

/// The level `host` has in place.
fn current_level(host: &dyn ServerHost) -> Option<mod_api::LevelRef> {
    let id = host.dimension();
    host.levels()
        .list_levels()
        .into_iter()
        .find(|level| level.dimension().id(host).as_deref() == Some(id))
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
    let stack = ItemStack::new(key, count)?;
    if id != "minecraft:potion" {
        return Some(stack);
    }
    // Without anything said about it, a potion is a water bottle.
    let mut water = mod_api::Compound::new();
    water.insert("potion".into(), mod_api::Tag::String("minecraft:water".into()));
    let contents = mod_api::ComponentId::new("minecraft:potion_contents")?;
    let bottle = mod_api::ItemResource::of(&stack).with_component(host, &contents, mod_api::Tag::Compound(water)).ok()?;
    bottle.to_stack(count)
}

fn goggles_item_key(host: &dyn Host) -> Option<ItemKey> {
    let ident = Identifier::parse("create:goggles").ok()?;
    host.item_key(&ident)
}

/// `ShoppingListItem.use`: a sneaking click with the list.
fn throws_list_away(host: &HostSide, player: u128, stack: Option<&ItemStack>) -> bool {
    let Some(stack) = stack else { return false };
    match host {
        HostSide::Client(client) => {
            client.is_key_down("key.keyboard.left.shift") && cloths::is_list(&**client, stack)
        }
        HostSide::Server(server) => {
            cloths::is_list(&**server, stack)
                && server.player(player).and_then(|p| p.is_secondary_use_active(&**server)).unwrap_or(false)
        }
    }
}

/// `FilterItem.use`: whether the click opens the filter's window.
fn opens_filter(host: &HostSide, player: u128, stack: &ItemStack) -> bool {
    match host {
        HostSide::Client(client) => {
            !client.is_key_down("key.keyboard.left.shift") && filters::is_filter(&stack.item().id(&**client).to_string())
        }
        HostSide::Server(server) => {
            filters::is_filter(&stack.item().id(&**server).to_string())
                && !server.player(player).and_then(|p| p.is_secondary_use_active(&**server)).unwrap_or(false)
        }
    }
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

/// `BlazeBurnerBlockEntity.tryUpdateFuel`: what an item burns as.
fn burner_fuel(host: &dyn Host, item: mod_api::ItemKey, id: &str) -> Candidate {
    if id == "create:blaze_cake" {
        return Candidate { fuel: Fuel::Special, burn_time: 3200 };
    }
    let burn_time = host.item_burn_time(item).unwrap_or_else(|| match id {
        "minecraft:coal" | "minecraft:charcoal" => 1600,
        "minecraft:coal_block" => 16000,
        "minecraft:blaze_rod" => 2400,
        "minecraft:lava_bucket" => 20000,
        s if s.ends_with("_planks") || s.ends_with("_log") => 300,
        _ => 0,
    });
    if burn_time > 0 {
        Candidate { fuel: Fuel::Normal, burn_time }
    } else {
        Candidate { fuel: Fuel::None, burn_time: 0 }
    }
}

fn set_burner_heat(host: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3], heat: Heat) {
    let Some(old) = belt_hooks::block_string(host, level, pos).filter(|s| s.starts_with("create:blaze_burner")) else {
        return;
    };
    if let Some(new) = host.block_state_id(&replace_prop_in_state_str(&old, "blaze", heat_to_str(heat))) {
        let _ = level.set_block(host, pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
    }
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

/// A machine turned one item of a Depot's stack into `count` of `id`. Returns what found no room.
fn convert_on_depot(host: &dyn Host, st: &mut CreateState, pos: [i32; 3], made: HeldItem) -> u32 {
    let maximum = make_stack(host, &made.item_id, 1)
        .and_then(|s| host.max_stack_size(s.item()))
        .unwrap_or(64);
    let angle = st.belt_random.next(360) as i32;
    st.storage.convert_one(pos, made, maximum, angle)
}

/// Whether `SharedDepotBlockMethods.onUse` takes the click: only the top, and as with any block not
/// while sneaking with an item.
fn depot_click(block: &str, held: Option<&str>, sneaking: bool, face: Dir) -> bool {
    block == "create:depot" && face == Dir::Up && !(sneaking && held.is_some())
}

/// `placeItemBackInInventory`, except that it returns what found no room.
fn give_items(server: &mut dyn ServerHost, player: u128, items: impl IntoIterator<Item = HeldItem>) -> Vec<HeldItem> {
    let Some(p) = server.player(player) else { return items.into_iter().collect() };
    let mut left_over = Vec::new();
    for old in items {
        let Some(stack) = old.stack(server) else { continue };
        let item = stack.item();
        let carried = |server: &dyn ServerHost| -> u32 {
            let slots = p.inventory_slots(server).unwrap_or_default();
            slots.iter().filter(|(_, s)| s.item() == item).map(|(_, s)| s.count()).sum()
        };
        let before = carried(server);
        let _ = p.give_stack(server, stack);
        let fitted = carried(server).saturating_sub(before);
        if fitted < old.count {
            left_over.push(HeldItem { count: old.count - fitted, ..old });
        }
    }
    left_over
}

/// `SharedDepotBlockMethods.onUse`.
fn use_depot(server: &mut dyn ServerHost, level: mod_api::LevelRef, pos: [i32; 3], player: u128, empty_handed: bool) {
    let Some(p) = server.player(player) else { return };
    let (top, outputs) = {
        let Ok(mut st) = state().lock() else { return };
        let top = st.storage.depots.remove(&pos).filter(|h| h.count > 0);
        (top, st.storage.depot_outputs.remove(&pos).unwrap_or_default())
    };
    let center = pos.map(|v| f64::from(v) + 0.5);
    let took = top.is_some();
    let left_over = give_items(server, player, top.into_iter().chain(outputs));
    // Read after that: what came back may have joined the held stack.
    let slot = p.selected_slot(server).map(|s| s as u32);
    // An empty hand puts nothing down, even when an item just landed in it.
    let held = slot.filter(|_| !empty_handed).and_then(|slot| {
        let slots = p.inventory_slots(server).unwrap_or_default();
        slots.into_iter().find(|(s, _)| *s == slot).map(|(_, stack)| stack)
    });
    let held = held
        .map(|stack| HeldItem::of(server, &stack))
        .filter(|h| h.count > 0 && h.item_id != "create:mechanical_arm");
    let facing = p.entity().rotation(server).map_or(Dir::North, |r| horizontal_from_yaw(r[0]));
    if let (Some(slot), Some(_)) = (slot, &held) {
        let _ = p.set_inventory_slot(server, slot, None);
    }
    if took {
        let _ = level.play_sound(server, "minecraft:entity.item.pickup", center, SoundSource::Players, 0.2, 1.5);
    }
    let Ok(mut st) = state().lock() else { return };
    let st = &mut *st;
    st.dropped_items.extend(left_over.into_iter().map(|h| (pos, h)));
    if let Some(held) = held {
        let angle = st.belt_random.next(360) as i32;
        st.storage.put_on_depot(pos, held, Some(facing), angle);
        // A hand lays it down halfway in.
        st.storage.depot_slides.insert(pos, depots::Slide::new(Some(facing), 0.25, angle));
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
    gearshifts::CHAIN,
    gearshifts::ADJUSTABLE,
    gearshifts::SEQUENCED,
    "create:rotation_speed_controller",
    "create:piston_extension_pole",
    "create:mechanical_piston",
    "create:sticky_mechanical_piston",
    actuators::PULLEY,
    gantries::SHAFT,
    gantries::CARRIAGE,
    "create:stressometer",
    "create:speedometer",
    "create:mechanical_pump",
    hoses::ID,
    brackets::IDS[0],
    brackets::IDS[1],
    crafter_hooks::ID,
    boards::ID,
    arm_hooks::ID,
    vaults::ID,
    windmills::ID,
    fixtures::CLOCK,
    fixtures::SURPRISE_CLOCK,
    windmills::MECHANICAL,
    windmills::CLOCKWORK,
    steam_hooks::ID,
    whistles::ID,
    "create:sail_frame",
    "create:white_sail",
    "create:orange_sail",
    "create:magenta_sail",
    "create:light_blue_sail",
    "create:yellow_sail",
    "create:lime_sail",
    "create:pink_sail",
    "create:gray_sail",
    "create:light_gray_sail",
    carried_tools::HARVESTER,
    carried_tools::PLOUGH,
    "create:cyan_sail",
    "create:purple_sail",
    "create:blue_sail",
    "create:brown_sail",
    "create:green_sail",
    "create:red_sail",
    "create:black_sail",
    packager::ID,
    repackager::ID,
    stock_hooks::LINK,
    stock_hooks::TICKER,
    requester::ID,
    gauge_hooks::ID,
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
            | "create:gearshift" => {
                let axis = engine::placement::shaft(look, face, sneaking, ports);
                if let Ok(ns) = s.with(&meta, "axis", axis.name()) {
                    s = ns;
                }
            }
            gearshifts::CHAIN | gearshifts::ADJUSTABLE => {
                let around = gearshifts::chains_around(dest, |p| level.state_string(level.block_state(p)?));
                let chain = chain_drive::placement(look, sneaking, ports, around);
                for (key, value) in gearshifts::chain_properties(chain) {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            gearshifts::SEQUENCED => {
                for (key, value) in gearshifts::sequenced_placement(look, horiz, sneaking, ports) {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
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
            id if id == "create:hand_crank" || valves::is(id) => {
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
            "create:mechanical_saw" | "create:deployer" => {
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
            | windmills::ID
            | windmills::MECHANICAL
            | windmills::CLOCKWORK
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
            fixtures::CLOCK | fixtures::SURPRISE_CLOCK => {
                // `getPreferredHorizontalFacing`
                let mut sides = ports;
                sides[Dir::Up as usize] = false;
                sides[Dir::Down as usize] = false;
                let facing = engine::placement::preferred(sides).map_or(horiz.opposite(), Dir::opposite);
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
            actuators::PULLEY => {
                // `HorizontalAxisKineticBlock.getStateForPlacement`
                let mut sides = ports;
                sides[Dir::Up as usize] = false;
                sides[Dir::Down as usize] = false;
                let axis = engine::placement::preferred(sides)
                    .map_or(if horiz.axis() == Axis::X { Axis::Z } else { Axis::X }, Dir::axis);
                if let Ok(ns) = s.with(&meta, "axis", axis.name()) {
                    s = ns;
                }
            }
            gantries::SHAFT => {
                let preferred = engine::placement::preferred(ports).filter(|_| !sneaking).map(Dir::opposite);
                let facing = preferred.unwrap_or(if sneaking { look } else { look.opposite() });
                let read = |p| level.state_string(level.block_state(p)?);
                let next = |d: Dir| read(tunnels::add(dest, d.vector()));
                let (behind, clicked) = (next(facing.opposite()), next(face.opposite()));
                let facing = gantries::shaft_facing(facing, sneaking, behind.as_deref(), clicked.as_deref());
                let powered = level.try_has_neighbor_signal(dest) == Some(true)
                    || gantries::powered_by_next(dest, facing, read);
                for (key, value) in
                    [("facing", facing.name()), ("part", "single"), ("powered", if powered { "true" } else { "false" })]
                {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            gantries::CARRIAGE => {
                let on = tunnels::add(dest, face.opposite().vector());
                let shaft = level.block_state(on).and_then(|b| level.state_string(b));
                let Some(first) = gantries::carriage_placement(face, horiz, ports, shaft.as_deref()) else {
                    return Some(None);
                };
                for (key, value) in [("facing", face.name()), ("axis_along_first", if first { "true" } else { "false" })] {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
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
            arm_hooks::ID => {
                // `ArmBlock.getStateForPlacement`
                if let Ok(mut st) = state().lock() {
                    st.arm_selection.place(dest);
                }
                let ceiling = if face == Dir::Down { "true" } else { "false" };
                if let Ok(ns) = s.with(&meta, "ceiling", ceiling) {
                    s = ns;
                }
            }
            crafter_hooks::ID => {
                // `MechanicalCrafterBlock.getStateForPlacement`
                let back = face.vector();
                let on = level
                    .block_state([dest[0] - back[0], dest[1] - back[1], dest[2] - back[2]])
                    .and_then(|b| {
                        let id = meta.name(b.block()).ok()?;
                        crafter_hooks::layout_from(id, |key| b.property(&meta, key).ok().flatten())
                    })
                    .filter(|_| !sneaking);
                let facing = on.map_or_else(|| horiz.opposite(), |l| l.facing);
                let pointing = if on.is_none() && facing == face {
                    engine::crafter::Pointing::Up
                } else {
                    engine::crafter::Pointing::from_clicked_face(face, facing)
                };
                for (key, value) in [("facing", facing.name()), ("pointing", pointing.name())] {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            vaults::ID => {
                let back = face.vector();
                let on = level
                    .block_state([dest[0] - back[0], dest[1] - back[1], dest[2] - back[2]])
                    .and_then(|b| level.state_string(b))
                    .and_then(|s| vaults::axis_of(&s));
                let axis = vault_hooks::placement_axis(on, sneaking, horiz);
                if let Ok(ns) = s.with(&meta, "axis", axis.name()) {
                    s = ns;
                }
            }
            sail if engine::sail::material(sail).is_some() => {
                // `SailBlock.getStateForPlacement`
                if let Ok(ns) = s.with(&meta, "facing", look.opposite().name()) {
                    s = ns;
                }
            }
            // `BracketBlockItem`: never a block of its own.
            "create:wooden_bracket" | "create:metal_bracket" => return Some(None),
            boards::ID => {
                let text = |at: [i32; 3]| level.state_string(level.block_state(at)?);
                let on = text(tunnels::add(dest, face.opposite().vector()));
                let wet = text(dest).is_some_and(|s| s.starts_with("minecraft:water[level=0"));
                let placed = boards::placed(on.as_deref(), horiz, sneaking, ports, dest, wet, text);
                for key in ["facing", "down", "up", "waterlogged"] {
                    let value = gearshifts::prop(&placed, key).unwrap_or("false");
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            hoses::ID => {
                let facing = hose_hooks::placement(horiz, ports, |d| {
                    let v = d.vector();
                    let at = level.block_state([dest[0] + v[0], dest[1] + v[1], dest[2] + v[2]]);
                    at.and_then(|b| level.state_string(b)).is_some_and(|b| pipe_hooks::joins(tunnels::add(dest, d.vector()), &b, d))
                });
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            packager::ID | repackager::ID => {
                let looks = match ctx.source {
                    PlacementSource::Player { yaw, pitch, .. } => packager_hooks::ordered_by_nearest(yaw, pitch),
                    _ => [look, horiz, Dir::Down, Dir::Up, horiz.opposite(), look.opposite()],
                };
                let facing = packager_hooks::placement(looks, face, sneaking, |d| {
                    let v = d.vector();
                    level.state_string(level.block_state([dest[0] + v[0], dest[1] + v[1], dest[2] + v[2]])?)
                });
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            stock_hooks::LINK => {
                let layout = stock_hooks::Layout::placed(face, horiz);
                let wet = level
                    .state_string(level.block_state(dest)?)
                    .is_some_and(|s| s.starts_with("minecraft:water[level=0"));
                for (key, value) in [
                    ("face", layout.face_name()),
                    ("facing", layout.facing.name()),
                    ("powered", "false"),
                    ("waterlogged", if wet { "true" } else { "false" }),
                ] {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            gauge_hooks::ID => {
                let looks = match ctx.source {
                    PlacementSource::Player { yaw, pitch, .. } => packager_hooks::ordered_by_nearest(yaw, pitch),
                    _ => [look, horiz, Dir::Down, Dir::Up, horiz.opposite(), look.opposite()],
                };
                let layout = gauge_hooks::placement(looks, horiz, face, |d| {
                    let v = d.vector();
                    let at = [dest[0] + v[0], dest[1] + v[1], dest[2] + v[2]];
                    level.collision_shape(at).is_none_or(|boxes| !boxes.is_empty())
                });
                let Some(layout) = layout else { return Some(None) };
                let wet = level
                    .state_string(level.block_state(dest)?)
                    .is_some_and(|s| s.starts_with("minecraft:water[level=0"));
                for (key, value) in [
                    ("face", layout.face_name()),
                    ("facing", layout.facing.name()),
                    ("powered", "false"),
                    ("waterlogged", if wet { "true" } else { "false" }),
                ] {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            requester::ID => {
                let axis = if matches!(horiz.axis(), Axis::X) { "x" } else { "z" };
                if let Ok(ns) = s.with(&meta, "axis", axis) {
                    s = ns;
                }
            }
            stock_hooks::TICKER => {
                let facing = if sneaking { horiz } else { horiz.opposite() };
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            steam_hooks::ID => {
                let looks = match ctx.source {
                    PlacementSource::Player { yaw, pitch, .. } => packager_hooks::ordered_by_nearest(yaw, pitch),
                    _ => [look, horiz, Dir::Down, Dir::Up, horiz.opposite(), look.opposite()],
                };
                let text = |at: [i32; 3]| level.state_string(level.block_state(at)?);
                let placed = steam_hooks::placement(looks, horiz, face, |d| {
                    text(tunnels::add(dest, d.vector())).is_some_and(|s| tanks::kind(&s).is_some())
                });
                // `canSurvive`: only on a tank.
                let Some((on, facing)) = placed else { return Some(None) };
                let wet = text(dest).is_some_and(|s| s.starts_with("minecraft:water[level=0"));
                for (key, value) in
                    [("face", on), ("facing", facing.name()), ("waterlogged", if wet { "true" } else { "false" })]
                {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            carried_tools::HARVESTER | carried_tools::PLOUGH => {
                // `AttachedActorBlock.getStateForPlacement`
                let text = |at: [i32; 3]| level.state_string(level.block_state(at)?);
                let clicked = text(tunnels::add(dest, face.opposite().vector())).unwrap_or_default();
                let facing = if face.axis() == Axis::Y {
                    horiz.opposite()
                } else if clicked.starts_with(carried_tools::HARVESTER) || clicked.starts_with(carried_tools::PLOUGH) {
                    contraptions::facing_of(&clicked).unwrap_or(face)
                } else {
                    face
                };
                // `canSurvive`: only on a solid side.
                let behind = tunnels::add(dest, facing.opposite().vector());
                let side = match facing {
                    Dir::Down => mod_api::BlockFace::Down,
                    Dir::Up => mod_api::BlockFace::Up,
                    Dir::North => mod_api::BlockFace::North,
                    Dir::South => mod_api::BlockFace::South,
                    Dir::West => mod_api::BlockFace::West,
                    Dir::East => mod_api::BlockFace::East,
                };
                let holds = level.face_sturdy(behind, side, mod_api::SupportType::Full) == Some(true)
                    && !text(behind).is_some_and(|t| contraptions::id_of(&t).ends_with("_leaves"));
                if !holds {
                    return Some(None);
                }
                let wet = text(dest).is_some_and(|s| s.starts_with("minecraft:water[level=0"));
                for (key, value) in [("facing", facing.name()), ("waterlogged", if wet { "true" } else { "false" })] {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            whistles::ID => {
                let (facing, wall) = whistles::placement(face, horiz);
                let on = tunnels::add(dest, if wall { facing } else { Dir::Down }.vector());
                let there = level.block_state(on).and_then(|b| level.state_string(b));
                if there.is_none_or(|t| tanks::kind(&t).is_none()) {
                    return Some(None);
                }
                let powered = level.try_has_neighbor_signal(dest) == Some(true);
                for (key, value) in [
                    ("facing", facing.name()),
                    ("wall", if wall { "true" } else { "false" }),
                    ("powered", if powered { "true" } else { "false" }),
                    ("size", "medium"),
                ] {
                    if let Ok(ns) = s.with(&meta, key, value) {
                        s = ns;
                    }
                }
            }
            "create:mechanical_pump" => {
                let facing = pipe_hooks::pump_facing(look, sneaking, |d| {
                    let v = d.vector();
                    let at = level.block_state([dest[0] + v[0], dest[1] + v[1], dest[2] + v[2]]);
                    at.and_then(|b| level.state_string(b)).is_some_and(|b| pipe_hooks::joins(tunnels::add(dest, d.vector()), &b, d))
                });
                if let Ok(ns) = s.with(&meta, "facing", facing.name()) {
                    s = ns;
                }
            }
            _ => return None,
        }
        if matches!(block, "create:clutch" | "create:gearshift" | gearshifts::ADJUSTABLE)
            && level.try_has_neighbor_signal(dest) == Some(true)
            && let Ok(ns) = s.with(&meta, "powered", "true")
        {
            s = ns;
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
    let _in = dims::enter(dimension);
    if !dims::runs() {
        return;
    }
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
    let filters = state().lock().map(|st| funnel_hooks::filter_items(&st, pos)).unwrap_or_default();
    if redstone::follows(id) || old_id.is_some_and(redstone::follows) {
        let receiver = new.property(meta, "receiver").ok().flatten() == Some("true");
        let text = format!("{id}[facing={},receiver={receiver}]", facing.unwrap_or("north"));
        redstone::set_state(pos, Some(&text));
    }
    let belt = if id == "create:belt" {
        belts::BeltSegment::from_props(|key| new.property(meta, key).ok().flatten())
    } else {
        None
    };
    let funnel = funnels::FunnelState::from_props(id, |key| new.property(meta, key).ok().flatten());
    let tunnel =
        tunnels::TunnelState::from_props(id, |key| new.property(meta, key).ok().flatten());
    let chute = chutes::ChuteState::from_props(id, |key| new.property(meta, key).ok().flatten());
    let crafter = crafter_hooks::layout_from(id, |key| new.property(meta, key).ok().flatten());
    let ceiling = new.property(meta, "ceiling").ok().flatten();
    let engine = steam_hooks::layout(id, new.property(meta, "face").ok().flatten(), facing);
    let whistle = whistles::layout(id, |key| new.property(meta, key).ok().flatten().map(|v| v.to_string()));
    let on_network = stock_hooks::layout(id, |key| new.property(meta, key).ok().flatten().map(|v| v.to_string()));
    let gauge = gauge_hooks::layout(id, |key| new.property(meta, key).ok().flatten().map(|v| v.to_string()));
    let arm = (id == arm_hooks::ID).then_some(ceiling == Some("true"));
    if let Ok(mut st) = state().lock() {
        if let Some(held) = arm_hooks::set_state(&mut st, pos, arm) {
            st.dropped_stacks.push((pos, held));
        }
        if st.storage.crafters.set_state(pos, crafter) {
            st.dropped_items.push((pos, HeldItem::new("create:crafter_slot_cover", 1)));
        }
        st.storage.tanks.set_state(pos, tanks::kind(id));
        hose_hooks::set_state(&mut st, pos, id == hoses::ID);
        brackets::follow(&mut st, pos, id, |key| new.property(meta, key).ok().flatten());
        let shape = pipes::Shape::from_props(id, |key| new.property(meta, key).ok().flatten());
        let _ = st.storage.pipes.set_state(pos, shape);
        // Tanks tell nobody when only their look changes.
        if old_id != Some(id) || tanks::kind(id).is_none() {
            let loggable = new.property(meta, "waterlogged").ok().flatten().is_some();
            st.storage.pipes.neighbour_changed(pos, id, loggable);
        }
        let bearing = windmills::Kind::of(id).map(|kind| (dir_from_str(facing.as_deref().unwrap_or("north")), kind));
        windmills::set_state(&mut st, pos, bearing);
        let part = new.property(meta, "part").ok().flatten();
        let gantry = gantries::of(id, facing.map(dir_from_str), part, powered == Some("true"));
        gantries::set_state(&mut st, pos, gantry, true);
        match carried_tools::harvester_facing(id, facing) {
            Some(facing) => drop(st.storage.harvesters.insert(pos, facing)),
            None => drop(st.storage.harvesters.remove(&pos)),
        }
        let actuator = actuators::Kind::of(id, facing.map(dir_from_str), axis.map(axis_from_str));
        actuators::set_state(&mut st, pos, actuator);
        if let Some(facing) = facing.filter(|_| id == actuators::POLE) {
            actuators::pole_placed(&mut st, pos, dir_from_str(facing));
        }
        steam_hooks::set_state(&mut st, pos, id, engine);
        whistles::set_state(&mut st, pos, whistle);
        if !advancements::is_owned(id) {
            st.storage.owners.remove(&pos);
        }
        let vault = (id == vaults::ID).then(|| axis_from_str(axis.as_deref().unwrap_or("z")));
        let held = st.storage.vaults.set_state(pos, vault);
        st.dropped_stacks.extend(held.into_iter().map(|s| (pos, s)));
        if let Some(held) = st.storage.chutes.set_state(pos, chute) {
            st.dropped_stacks.push((pos, held));
        }
        let packager = packager_hooks::is(&id).then(|| {
            let facing = dir_from_str(facing.as_deref().unwrap_or("up"));
            (facing, powered.as_deref() == Some("true"), id == repackager::ID)
        });
        let held = packager_hooks::set_state(&mut st.storage, pos, packager);
        st.dropped_stacks.extend(held.into_iter().map(|s| (pos, s)));
        st.stock.set_state(pos, on_network);
        frogport_hooks::set_state(&mut st, pos, id == frogport_hooks::ID);
        gauge_hooks::set_state(&mut st, pos, gauge);
        cloths::set_state(&mut st, pos, id);
        clipboard::set_state(&mut st, pos, id);
        st.chains.set_state(pos, id == conveyor_hooks::ID);
        drill::neighbour_changed(&mut st, pos);
        st.belts.set_state(pos, belt);
        st.funnels.set_state(pos, funnel);
        if let Some(held) = st.tunnels.set_state(pos, tunnel) {
            st.dropped_stacks.push((pos, held));
        }
        if !st.belts.is_empty() {
            st.changed_blocks.push(pos);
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
        gearshifts::follow(&mut st, pos, id, |key| new.property(meta, key).ok().flatten());
        if id != "create:depot" {
            let held = st.storage.depots.remove(&pos).into_iter();
            let outputs = st.storage.depot_outputs.remove(&pos).unwrap_or_default();
            st.dropped_items.extend(held.chain(outputs).map(|h| (pos, h)));
        }
        if id == "create:millstone" {
            st.known_millstones.insert(pos);
        } else {
            st.known_millstones.remove(&pos);
            if let Some(mut mill) = st.storage.millstones.remove(&pos) {
                st.dropped_items.extend(mill.take_all().into_iter().map(|h| (pos, h)));
            }
        }
        if id != "create:mechanical_drill" && id != saw::ID {
            st.drills.remove(&pos);
        }
        if id != saw::ID && let Some(mut saw) = st.storage.saws.remove(&pos) {
            st.dropped_items.extend(saw.take_all().into_iter().map(|h| (pos, h)));
        }
        if id == spout_hooks::DRAIN {
            st.storage.drains.entry(pos).or_default();
        } else if let Some(held) = st.storage.drains.remove(&pos).and_then(|d| d.held) {
            st.dropped_items.push((pos, held));
        }
        if id == "create:spout" {
            st.storage.spouts.entry(pos).or_default();
        } else {
            st.storage.spouts.remove(&pos);
        }
        if id == "create:deployer" {
            st.storage.deployers.entry(pos).or_default();
        } else if let Some(mut deployer) = st.storage.deployers.remove(&pos) {
            let held = deployer.take_all();
            st.dropped_deployer_items.extend(held.into_iter().map(|s| (pos, s)));
        }
        if id == "create:basin" {
            st.known_basins.insert(pos);
            if let Some(below) = st.burners.get_mut(&[pos[0], pos[1] - 1, pos[2]]) {
                below.above_basin = true;
            }
        } else {
            basin_hooks::removed(&mut st, pos);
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
        // `FilteringBehaviour.destroy`
        if !filters.is_empty() {
            let left = funnel_hooks::filter_items(&st, pos);
            let gone = filters.into_iter().filter(|(side, _)| left.iter().all(|(there, _)| there != side));
            st.dropped_items.extend(gone.map(|(_, item)| (pos, item)));
        }
    }
}

/// Draws every machine in `st`, and what it holds.
fn draw_machines(
    host: &dyn ClientHost,
    st: &mut CreateState,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn mod_api::WorldDrawContext,
) {
    render::draw_kinetics(
        host,
        &st.models,
        &st.kinetics,
        &st.storage,
        view,
        partial,
        draw,
    );

    // 1b. Mechanical Belts and the items riding on them.
    render::draw_belts(host, &st.models, &st.kinetics, &st.belts, view, draw);
    {
        let CreateState {
            models,
            item_names,
            belts,
            ..
        } = &mut *st;
        render::draw_belt_items(host, models, item_names, belts, view, partial, draw);
    }
    {
        let CreateState {
            models,
            item_names,
            kinetics,
            storage,
            arm_selection,
            stock,
            gauges,
            cloths,
            links,
            chains,
            frog,
            ..
        } = &mut *st;
        render::draw_saw_items(host, models, kinetics, storage, view, partial, draw);
        render::draw_deployer_items(host, models, item_names, kinetics, storage, view, partial, draw);
        render::draw_crafters(host, models, item_names, kinetics, storage, view, partial, draw);
        render::draw_packagers(host, models, item_names, storage, view, partial, draw);
        render::draw_stock(host, models, stock, &links.glow, view, partial, draw);
        render::draw_conveyors(host, models, item_names, kinetics, chains, view, partial, draw);
        render::draw_frogports(host, models, item_names, storage, chains, frog, view, partial, draw);
        render::draw_gauges(host, models, item_names, gauges, &links.glow, view, partial, draw);
        render::draw_cloths(host, models, item_names, cloths, view, partial, draw);
        render::draw_arms(host, models, item_names, kinetics, storage, arm_selection, view, partial, draw);
        render::draw_windmills(host, models, item_names, storage, view, partial, draw);
        render::draw_actuators(host, models, storage, view, partial, draw);
        render::draw_steam(host, models, kinetics, storage, view, partial, draw);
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
            draw,
        );
    }

    {
        let CreateState {
            models,
            item_names,
            tunnels,
            ..
        } = &mut *st;
        render::draw_tunnels(host, models, item_names, tunnels, view, partial, draw);
    }
    {
        let CreateState {
            models,
            item_names,
            storage,
            ..
        } = &mut *st;
        let chutes = &storage.chutes;
        render::draw_chutes(host, models, item_names, chutes, view, partial, draw);
    }

    // 2. Render animated Blazes, orbiting rods, and flames inside Blaze Burners!
    render::draw_burners(&st.models, &st.stock, &st.burners, view, draw);

    // 3. Render Water/Lava surfaces and REAL 3D item models inside Basins & on Depots!
    render::draw_storage_contents(
        host,
        &st.models,
        &st.storage,
        partial,
        draw,
    );

    {
        let CreateState { models, storage, .. } = &mut *st;
        render::draw_depot_items(host, models, storage, view, partial, draw);
        render::draw_basins(host, models, storage, view, partial, draw);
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
    let s = host.block_state_string(overworld.block_state(host, pos)?)?;
    if s.starts_with("create:") {
        let above = overworld
            .block_state(host, [pos[0], pos[1] + 1, pos[2]])
            .and_then(|b| host.block_state_string(b))
            .is_some_and(|st_s| st_s.starts_with("create:basin"));
        redstone::set_state(pos, Some(&s));
        return Some(adopt_ghost(st, pos, &s, above));
    }
    if st.kinetics.nodes.remove(&pos).is_some() {
        st.kinetics.dirty = true;
    }
    redstone::set_state(pos, None);
    st.storage.sequencers.remove(&pos);
    st.known_basins.remove(&pos);
    st.burners.remove(&pos);
    st.funnels.set_state(pos, None);
    st.tunnels.set_state(pos, None);
    st.storage.chutes.set_state(pos, None);
    st.storage.tanks.set_state(pos, None);
    let _ = st.storage.pipes.set_state(pos, None);
    hose_hooks::set_state(st, pos, false);
    brackets::follow(st, pos, "", |_| None);
    let held = packager_hooks::set_state(&mut st.storage, pos, None);
    st.dropped_stacks.extend(held.into_iter().map(|s| (pos, s)));
    st.stock.set_state(pos, None);
    frogport_hooks::set_state(st, pos, false);
    gauge_hooks::set_state(st, pos, None);
    cloths::set_state(st, pos, "");
    clipboard::set_state(st, pos, "");
    st.chains.set_state(pos, false);
    let held = st.storage.vaults.set_state(pos, None);
    st.dropped_stacks.extend(held.into_iter().map(|s| (pos, s)));
    None
}

/// The same from the block's state alone, for a machine that is not in the world.
fn adopt_ghost(st: &mut CreateState, pos: [i32; 3], s: &str, above_basin: bool) -> String {
    let p = parse_state_str(s);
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
    if let Some(belt) = belts::BeltSegment::from_state(s) {
        st.belts.set_state(pos, Some(belt));
    }
    st.funnels
        .set_state(pos, funnels::FunnelState::from_state(s));
    st.tunnels
        .set_state(pos, tunnels::TunnelState::from_state(s));
    st.storage
        .chutes
        .set_state(pos, chutes::ChuteState::from_state(s));
    if p.id == arm_hooks::ID {
        let _ = arm_hooks::set_state(st, pos, Some(s.contains("ceiling=true")));
    }
    st.storage.tanks.set_state(pos, tanks::kind(s));
    hose_hooks::set_state(st, pos, p.id == hoses::ID);
    brackets::follow(st, pos, p.id, |key| gearshifts::prop(s, key));
    let _ = st.storage.pipes.set_state(pos, pipes::Shape::from_state(s));
    gearshifts::follow(st, pos, p.id, |key| gearshifts::prop(s, key));
    if let Some(kind) = windmills::Kind::of(p.id) {
        windmills::set_state(st, pos, p.facing.map(|f| (dir_from_str(f), kind)));
    }
    actuators::set_state(st, pos, actuators::Kind::of_state(s));
    gantries::set_state(st, pos, gantries::of_state(s), false);
    if let Some(facing) = carried_tools::harvester_facing(p.id, p.facing) {
        st.storage.harvesters.insert(pos, facing);
    }
    steam_hooks::set_state(st, pos, p.id, steam_hooks::layout_of(s));
    whistles::set_state(st, pos, whistles::layout_of(s));
    st.stock.set_state(pos, stock_hooks::layout_of(s));
    frogport_hooks::set_state(st, pos, p.id == frogport_hooks::ID);
    gauge_hooks::set_state(st, pos, gauge_hooks::layout_of(s));
    cloths::set_state(st, pos, p.id);
    clipboard::set_state(st, pos, p.id);
    st.chains.set_state(pos, p.id == conveyor_hooks::ID);
    if let Some(layout) = packager_hooks::layout(s) {
        let _ = packager_hooks::set_state(&mut st.storage, pos, Some(layout));
    }
    if let Some(axis) = vaults::axis_of(s) {
        st.storage.vaults.set_state(pos, Some(axis));
    }
    if let Some(layout) = crafter_hooks::layout(s) {
        st.storage.crafters.set_state(pos, Some(layout));
    }
    if p.id == "create:basin" {
        st.known_basins.insert(pos);
    } else if p.id == "create:millstone" {
        st.known_millstones.insert(pos);
    } else if p.id == "create:spout" {
        st.storage.spouts.entry(pos).or_default();
    } else if p.id == "create:item_drain" {
        st.storage.drains.entry(pos).or_default();
    } else if p.id == "create:deployer" {
        st.storage.deployers.entry(pos).or_default();
    } else if p.id == "create:blaze_burner" {
        sync_burner_record(
            st, pos, p.blaze, p.facing, above_basin,
        );
    }
    p.id.to_owned()
}

#[derive(Default)]
pub struct CreateMod;

#[mod_api::horizon_mod]
impl Hooks for CreateMod {
    fn register(&self, registrar: &mut dyn Registrar, context: &RegistrationContext) {
        jei::register(registrar, context);
        let part: Arc<dyn BlockPart> = Arc::new(CreatePlacementPart);
        let valves = valves::ids();
        for id in PLACEMENT_BLOCKS.iter().copied().chain(valves.iter().map(String::as_str)) {
            let key = registrar.block_key(id);
            registrar.attach_block_part(key, "create_placement", Arc::clone(&part));
        }
        let funnel: Arc<dyn BlockPart> = Arc::new(funnel_hooks::FunnelPart);
        for id in funnel_hooks::FUNNEL_BLOCKS {
            let key = registrar.block_key(id);
            registrar.attach_block_part(key, "create_funnel", Arc::clone(&funnel));
        }
        real_items::register(registrar);
        windmills::register(registrar);
        actuators::register(registrar);
        gantries::register(registrar);
        contraptions::register(registrar);
        advancements::register(registrar);
        gearshifts::register(registrar);
        let slime = registrar.particle_key("minecraft:item_slime");
        dims::each(|| {
            if let Ok(mut st) = state().lock() {
                st.glue.slime = Some(slime);
            }
        });
        steam_hooks::register(registrar);
        whistles::register(registrar);
        redstone::register(registrar);
        observers::register(registrar);
        fixtures::register(registrar);
        clipboard::register(registrar);
        sequenced::register(registrar);
        nozzles::register(registrar);
        bells::register(registrar);
        contacts::register(registrar);
        copycats::register(registrar);
        chassis::register(registrar);
        pillars::register(registrar);
        sticker::register(registrar);
        tracks::register(registrar);
        sliding_doors::register(registrar);
        seats::register(registrar);
        nixie::register(registrar);
        boards::register(registrar);
        links::register(registrar);
        package_entity::register(registrar);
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
        let vault = registrar.block_key(vaults::ID);
        registrar.block_part(vault, vault_hooks::VaultPart);
        for id in [pipes::PIPE, pipes::SMART, pipes::VALVE] {
            let key = registrar.block_key(id);
            registrar.block_part(key, pipe_hooks::PipePart);
        }
        for id in [tanks::ID, tanks::CREATIVE_ID, spout_hooks::SPOUT, spout_hooks::DRAIN] {
            let key = registrar.block_key(id);
            registrar.block_part(key, tank_hooks::TankPart);
        }
        for id in [packager::ID, repackager::ID] {
            let packager = registrar.block_key(id);
            registrar.block_part(packager, packager_hooks::PackagerPart);
        }
        let requester = registrar.block_key(requester::ID);
        registrar.block_part(requester, requester::RequesterPart);
        let frogport = registrar.block_key(frogport_hooks::ID);
        registrar.block_part(frogport, frogport_hooks::FrogportPart);
        gauge_hooks::register(registrar);
        let air_key = registrar.particle_key("create:air");
        let fan_particles = fan_hooks::Particles::register(registrar);
        let crit_key = registrar.particle_key("minecraft:crit");
        let hit_key = registrar.particle_key("minecraft:enchanted_hit");
        let wheel = registrar.block_key(crusher::WHEEL);
        registrar.block_part(wheel, crusher::WheelPart);
        let flame_key = registrar.particle_key("minecraft:flame");
        let soul_key = registrar.particle_key("minecraft:soul_fire_flame");
        let ghost_key = registrar.particle_key("minecraft:soul");
        let splash_key = registrar.particle_key("minecraft:splash");
        let pipe_keys = ["minecraft:block", "minecraft:dripping_water", "minecraft:dripping_lava"]
            .map(|id| registrar.particle_key(id));
        let cloud_key = registrar.particle_key("minecraft:cloud");
        let smoke_key = registrar.particle_key("minecraft:smoke");
        let dust_key = registrar.particle_key("minecraft:dust");
        dims::each(|| {
            if let Ok(mut st) = state().lock() {
                st.flame_particle_key = Some(flame_key);
                st.soul_flame_particle_key = Some(soul_key);
                st.soul_particle_key = Some(ghost_key);
                st.splash_particle_key = Some(splash_key);
                st.pipe_particle_keys = Some(pipe_keys);
                st.cloud_particle_key = Some(cloud_key);
                st.smoke_particle_key = Some(smoke_key);
                st.dust_particle_key = Some(dust_key);
                st.air_particle_key = Some(air_key);
                st.fan_particles = Some(fan_particles);
                st.crit_particle_key = Some(crit_key);
                st.enchanted_hit_key = Some(hit_key);
            }
        });
    }

    fn register_particle_providers(
        &self,
        _context: &RegistrationContext,
        event: &mut mod_api::RegisterParticleProvidersEvent<'_>,
    ) {
        event
            .providers
            .register("create:air".to_owned(), Arc::new(chute_hooks::AirProvider));
        event
            .providers
            .register("create:air_flow".to_owned(), Arc::new(fan_hooks::AirFlowProvider));
    }

    fn modify_baking_result(&self, _: &RegistrationContext, event: &mut mod_api::ModifyBakingResultEvent<'_, '_>) {
        connected::keep(event.models);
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
        event.models.extend(render::conveyor_model_ids());
        event.models.extend(contraptions::model_ids());
        event.models.extend(copycats::model_ids());
        event.models.extend(tracks::model_ids());
        event.models.extend(item_models::ITEMS.iter().map(|item| item.1.to_owned()));
    }

    fn add_section_geometry(&self, _: &RegistrationContext, event: &mut mod_api::AddSectionGeometryEvent<'_>) {
        copycats::add_section_geometry(event);
    }

    fn client_setup(&self, host: &mut dyn ClientHost, _event: &mut ClientSetupEvent) {
        copycats::load(host);
        dims::each(|| {
            if let Ok(mut st) = state().lock() {
                st.models.resolve(host);
            }
        });
    }

    fn client_resources_reloaded(
        &self,
        host: &mut dyn ClientHost,
        event: &mut ClientResourcesReloadedEvent,
    ) {
        jei::client_resources_reloaded(host, event);
        copycats::load(host);
        dims::each(|| {
            if let Ok(mut st) = state().lock() {
                st.models.resolve(host);
            }
        });
    }

    fn submit_custom_geometry(
        &self,
        host: &dyn ClientHost,
        event: &mut SubmitCustomGeometryEvent<'_>,
    ) {
        let _in = dims::at(&*host);
        let Ok(mut st) = state().lock() else {
            return;
        };
        if st.models.cogwheel.is_none() {
            st.models.resolve(host);
        }
        // Machines loaded with their items need the names before anything else asks for them.
        ensure_item_cache(host, &mut st);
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
        st.models.real_items.frame();
        draw_machines(host, &mut st, view, partial, event.draw);
        package_entity::draw(host, partial, event.draw);
        contraptions::draw_ghosts(host, &mut st, view, partial, event.draw);
        {
            let CreateState { models, item_names, glue, clipboards, .. } = &mut *st;
            clipboard::draw(clipboards, event.draw);
            render::draw_outlines(models, &glue.outlines, view, event.view.partial_tick, event.draw);
            render::draw_redstone(host, models, item_names, redstone::here(), view, event.draw);
        }

        if let Some((at, like)) = actuators::aimed_pole(host, &st.item_names) {
            render::draw_pole_ghost(&st.models, at, &like, event.draw);
        }
        copycats::draw_ghost(host, &st.item_names, event.draw);
        tracks::draw(host, view, event.view.partial_tick, event.draw);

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
                                        let engine = (parsed.id == steam_hooks::ID && held_id == steam_hooks::SHAFT)
                                            .then(|| {
                                                let text = host.block_state_string(bs)?;
                                                let level = host.client_session().client_level()?;
                                                let turn = host.local_rotation()?;
                                                let (pos, axis, _) =
                                                    steam_hooks::next_shaft(host, level, &text, bpos, turn)?;
                                                let block_id = steam_hooks::SHAFT;
                                                Some(placement_helpers::PlacementTarget { pos, axis, block_id, is_large_cog: false })
                                            })
                                            .flatten();
                                        if let Some(target) = engine.or_else(|| compute_helper(
                                            &held_id,
                                            bpos,
                                            parsed.id,
                                            target_axis,
                                            hit.point,
                                            hit_dir,
                                            &st.kinetics,
                                            |p| !st.kinetics.nodes.contains_key(&p),
                                        )) {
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
        let _in = dims::at(&*host);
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

    fn block_highlight(&self, host: &dyn ClientHost, event: &mut mod_api::BlockHighlightEvent) -> Flow {
        let _in = dims::at(&*host);
        if clipboard::highlight(event.pos) { Flow::Cancel } else { Flow::Continue }
    }

    fn interaction_key_mapping_triggered(
        &self,
        host: &mut dyn ClientHost,
        event: &mut mod_api::InteractionKeyMappingTriggeredEvent,
    ) -> Flow {
        let _in = dims::at(&*host);
        if event.key == mod_api::InteractionKey::Attack && arm_hooks::left_click_client(host) {
            return Flow::Cancel;
        }
        if event.key == mod_api::InteractionKey::Attack
            && dims::runs()
            && clipboard::paste_key(host, event.attempt == mod_api::InteractionAttempt::Press)
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if event.hand == Hand::Main && event.key == mod_api::InteractionKey::Use && gauge_hooks::use_key(host) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if event.hand == Hand::Main && event.key == mod_api::InteractionKey::Use && conveyor_hooks::use_key(host) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if event.hand == Hand::Main && event.key == mod_api::InteractionKey::Use && seats::click_structure(host) {
            event.cancelled = true;
            event.swing_hand = false;
            return Flow::Cancel;
        }
        if package_entity::click(host, event) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if event.hand == Hand::Main && glue::click_client(host, event.key) {
            return Flow::Cancel;
        }
        if event.hand == Hand::Main
            && event.key == mod_api::InteractionKey::Use
            && (gearshifts::click_client(host) || threshold_screen::click_client(host) || link_screen::click_client(host))
        {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn key_mapping_pre(
        &self,
        _host: &mut dyn ClientHost,
        event: &mut KeyMappingPreEvent<'_>,
    ) -> Flow {
        let _in = dims::at(&*_host);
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

    fn screen_render_foreground(&self, host: &dyn ClientHost, event: &mut mod_api::ScreenRenderForegroundEvent<'_>) {
        let _in = dims::at(&*host);
        jei::screen_render_foreground(host, event);
    }

    fn screen_exclusion_areas(&self, host: &dyn ClientHost, event: &mut mod_api::ScreenExclusionAreasEvent<'_>) {
        let _in = dims::at(&*host);
        jei::screen_exclusion_areas(host, event);
    }

    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut mod_api::ScreenKeyPressedPreEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        if let Some((view, typing)) = stock_screen::beside(host, event.screen)
            && jei::beside_key(host, &view, event.key, event.modifiers, typing)
        {
            return Flow::Cancel;
        }
        if frogport_screen::screen_key(host, event.key)
            || gauge_screen::screen_key(host, event.key)
            || stock_screen::screen_key(host, event.key, event.modifiers) || gearshifts::screen_key(host, event.key)
            || threshold_screen::screen_key(host, event.key)
            || link_screen::screen_key(host, event.key)
            || filter_screen::screen_key(host, event.key)
            || category_screen::screen_key(host, event.key)
            || clipboard_screen::screen_key(host, event.key, event.modifiers)
        {
            return Flow::Cancel;
        }
        jei::screen_key_pressed_pre(host, event)
    }

    fn screen_char_typed_pre(&self, host: &dyn ClientHost, event: &mut mod_api::ScreenCharTypedPreEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        if stock_screen::is_shown(host) && jei::beside_char(event.c) {
            return Flow::Cancel;
        }
        if gauge_screen::screen_char(host, event.c) || frogport_screen::screen_char(host, event.c) || stock_screen::screen_char(host, event.c)
            || link_screen::screen_char(host, event.c)
            || filter_screen::screen_char(host, event.c)
            || category_screen::screen_char(host, event.c)
            || clipboard_screen::screen_char(host, event.c)
        {
            return Flow::Cancel;
        }
        jei::screen_char_typed_pre(host, event)
    }

    fn screen_mouse_button_pressed_pre(&self, host: &dyn ClientHost, event: &mut mod_api::ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        if stock_screen::is_shown(host) && jei::beside_click(host, event.screen.mouse, event.button, event.modifiers) {
            stock_screen::unfocus(host);
            return Flow::Cancel;
        }
        if frogport_screen::screen_pressed(host, event.screen, event.button, event.modifiers)
            || gauge_screen::screen_pressed(host, event.screen, event.button, event.modifiers)
            || stock_screen::screen_pressed(host, event.screen, event.button, event.modifiers)
            || gearshifts::screen_pressed(host, event.screen, event.button)
            || threshold_screen::screen_pressed(host, event.screen, event.button)
            || link_screen::screen_pressed(host, event.screen, event.button)
            || filter_screen::screen_pressed(host, event.screen, event.button, event.modifiers)
            || category_screen::screen_pressed(host, event.screen, event.button, event.modifiers)
            || clipboard_screen::screen_pressed(host, event.screen, event.button, event.modifiers)
        {
            return Flow::Cancel;
        }
        jei::screen_mouse_button_pressed_pre(host, event)
    }

    fn screen_mouse_dragged_pre(&self, host: &dyn ClientHost, event: &mut mod_api::ScreenMouseDraggedPreEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        if stock_screen::is_shown(host) && jei::beside_drag(event.screen.mouse) {
            return Flow::Cancel;
        }
        if stock_screen::screen_dragged(host, event.screen) || clipboard_screen::screen_dragged(host, event.screen) {
            return Flow::Cancel;
        }
        jei::screen_mouse_dragged_pre(host, event)
    }

    fn recipes_received(&self, host: &mut dyn ClientHost, event: &mut mod_api::RecipesReceivedEvent<'_>) {
        jei::recipes_received(host, event);
    }

    fn client_player_logging_out(&self, host: &mut dyn ClientHost, event: &mut mod_api::ClientPlayerLoggingOutEvent) {
        let _in = dims::at(&*host);
        jei::client_player_logging_out(host, event);
    }

    fn entity_join_level(&self, host: &mut dyn ServerHost, event: &mut mod_api::EntityJoinLevelEvent<'_>) -> Flow {
        let _in = dims::enter(dims::named(event.dimension));
        if event.kind == "minecraft:item" && package_entity::replaces(host, event.entity, event.pos) {
            event.cancelled = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn entities_load(&self, _host: &mut dyn ServerHost, event: &mut mod_api::EntitiesLoadEvent<'_>) {
        let _in = dims::enter(dims::named(event.dimension));
        if event.count > 0 {
            seats::loaded(event.chunk);
        }
    }

    fn entity_leave_level(&self, _host: &mut dyn ServerHost, event: &mut mod_api::EntityLeaveLevelEvent<'_>) {
        let _in = dims::enter(dims::named(event.dimension));
        if event.kind == package_entity::KIND {
            package_entity::left(event.entity);
        }
    }

    fn component_types(&self, _context: &RegistrationContext, event: &mut mod_api::ComponentTypesEvent<'_>) {
        event.types.extend([packages::CONTENTS, packages::ADDRESS, packages::ORDER].map(str::to_owned));
        event.types.extend(filters::COMPONENTS.map(str::to_owned));
        event.types.push(clipboard::CONTENT.to_owned());
        event.types.push(sequenced::PROGRESS.to_owned());
        event.types.push(tracks::FROM.to_owned());
    }

    fn item_tooltip(&self, host: &dyn ClientHost, event: &mut mod_api::ItemTooltipEvent<'_>) {
        let _in = dims::at(&*host);
        stock_hooks::item_tooltip(host, event);
        cloths::item_tooltip(host, event);
        filters::item_tooltip(host, event);
        sequenced::item_tooltip(host, event);
        jei::item_tooltip(host, event);
    }

    /// `TurntableHandler.gameRenderFrame`
    fn render_frame_pre(&self, host: &mut dyn ClientHost, event: &mut mod_api::RenderFramePreEvent) {
        let _in = dims::at(&*host);
        turntables::frame(host, event.elapsed.as_secs_f32() * 20.0, event.world_partial_tick);
    }

    fn hears_projectile_impacts(&self, _: &dyn Host, event: &mut mod_api::HearsProjectileImpactsEvent) {
        event.hears |= bells::ANY.load(std::sync::atomic::Ordering::Relaxed);
    }

    /// `AbstractBellBlock.onProjectileHit`
    fn projectile_impact(&self, host: &mut dyn ServerHost, event: &mut mod_api::ProjectileImpactEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        if let Some(level) = current_level(host).filter(|_| event.entity.is_none() && !event.cancelled) {
            let players = host.players().server_players();
            let owner = players.into_iter().find(|p| p.entity().id() == event.owner).map(|p| p.uuid());
            bells::hit(host, level, event.block, event.face, event.at, owner);
        }
        Flow::Continue
    }

    fn client_particle_added(&self, _: &dyn mod_api::LoopContext, event: &mut mod_api::ClientParticleAddedEvent<'_>) -> Flow {
        event.cancelled |= sticker::keeps_dust(event.options, event.position, event.velocity);
        Flow::Continue
    }

    fn client_tick_post(&self, host: &mut dyn ClientHost, event: &mut ClientTickPostEvent) {
        let _in = dims::at(&*host);
        dims::note_client();
        jei::client_tick_post(host, event);
        belt_hooks::carry_local_player(host);
        contraptions::push_local_player(host);
        seats::turn_view(host);
        fan_hooks::push_local_player(host);
        fan_hooks::emit_particles(host);
        let crit = state().lock().ok().and_then(|st| st.crit_particle_key);
        if let Some(crit) = crit {
            crusher::client_tick(host, crit);
            crafter_hooks::client_tick(host, crit);
        }
        millstone::client_tick(host);
        steam_hooks::client_tick(host);
        whistles::client_tick(host);
        belt_hooks::connector_preview(host);
        glue::client_tick(host);
        let board = state().lock().ok().and_then(|st| {
            let panel = st.value_ui.panel.as_ref()?;
            matches!(panel.board, value_settings::Board::Chassis { .. }).then_some((panel.pos, panel.hovered.value))
        });
        chassis::client_tick(host, board);
        sticker::client_tick(host);
        gearshifts::client_tick(host);
        tracks::client_tick(host);
        threshold_screen::client_tick(host);
        link_screen::client_tick(host);
        links::client_tick(host);
        fixtures::client_tick();
        bells::client_tick(host);
        turntables::client_tick(host);
        stock_screen::client_tick(host);
        conveyor_hooks::client_tick(host);
        frogport_hooks::client_tick(host);
        gauge_hooks::client_tick(host);
        cloths::client_tick(host);
        clipboard_screen::client_tick(host);
        if dims::runs() {
            clipboard::client_tick(host);
        }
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
        let held_id = host.local_held_stack(Hand::Main).and_then(|st| resolve_item_id(host, st.item()));
        let holding_wrench = held_id.as_deref() == Some("create:wrench");
        if let Ok(mut st) = state().lock() {
            st.arm_selection.hold(held_id.as_deref() == Some(arm_hooks::ID));
        }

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

        let aimed_gauge = if in_world { gauge_hooks::aimed(host) } else { None };
        // The funnel whose filter slot is aimed at, for a click in progress.
        let aimed_filter = if in_world && !host.is_key_down("key.keyboard.left.shift") {
            aimed_filter_slot(host)
                .filter(|(_, funnel)| funnel.brass)
                .map(|(pos, _)| pos)
                .or_else(|| aimed_chute_slot(host))
                .or_else(|| arm_hooks::aimed_slot(host).map(|(pos, ..)| pos))
                .or_else(|| windmills::aimed_slot(host).map(|(pos, ..)| pos))
                .or_else(|| actuators::aimed_slot(host).map(|(pos, ..)| pos))
                .or_else(|| steam_hooks::aimed_slot(host).map(|(pos, ..)| pos))
                .or(aimed_gauge.map(|at| at.pos))
                .or_else(|| valves::aimed(host))
                .or_else(|| chassis::aimed(host))
                .or_else(|| cloths::aimed(host))
                .or_else(|| match redstone::aimed(host)? {
                    redstone::Aimed::Interval(pos) => Some(pos),
                    redstone::Aimed::Tone(..) => None,
                })
                .or_else(|| {
                    aimed_tunnel_slot(host)
                        .filter(|(_, slot)| *slot == tunnel_hooks::TunnelClick::Mode)
                        .map(|(pos, _)| pos)
                })
        } else {
            None
        };

        let aimed_chassis = aimed_filter
            .and_then(|pos| chassis::setting(host, pos))
            .map(|(radial, value)| (value_settings::Board::Chassis { radial }, 0, value));
        let mut open_screen = false;
        let mut close_screen = false;
        let mut flame_spawns: Vec<([f64; 3], [f64; 3], bool)> = Vec::new();
        let mut env_particles: Vec<([f64; 3], [f64; 3], u8)> = Vec::new();
        let mut p_keys: [Option<ParticleKey>; 5] = [None; 5];
        let mut item_bursts: Vec<([f64; 3], String, u32, bool)> = Vec::new();
        let mut tick_seed: u64 = 0;
        let mut puffs = chute_hooks::Puffs::default();
        let mut air_key = None;
        let mut pipe_keys = None;

        if let Ok(mut st) = state().lock() {
            tick_seed = st.tick_counter;
            air_key = st.air_particle_key;
            pipe_keys = st.pipe_particle_keys;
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
                let held_gauge = st.gauges.client.held.take().filter(|at| at.pos == pos);
                if aimed_filter == Some(pos) && held_gauge == aimed_gauge {
                    // The board of a brass tunnel or a Mechanical Arm, and what it is set to.
                    let mode = st
                        .tunnels
                        .get(pos)
                        .map(|t| (value_settings::Board::Tunnel, 0, t.mode as i32))
                        .or_else(|| {
                            let arm = st.storage.arms.get(&pos)?;
                            Some((value_settings::Board::Arm, 0, arm.mode as i32))
                        })
                        .or_else(|| {
                            let mill = st.storage.windmills.get(&pos)?;
                            let board = match mill.kind() {
                                windmills::Kind::Mechanical => value_settings::Board::Bearing,
                                windmills::Kind::Clockwork => value_settings::Board::Clock,
                                windmills::Kind::Windmill => value_settings::Board::Windmill,
                            };
                            Some((board, 0, mill.setting()))
                        })
                        .or_else(|| {
                            let actuator = st.storage.actuators.get(&pos)?;
                            Some((value_settings::Board::Actuator, 0, actuator.setting()))
                        })
                        .or_else(|| {
                            let engine = st.storage.steam.engines.get(&pos)?;
                            let active = steam_hooks::slot_active(&st.storage.steam, &st.kinetics, pos);
                            active.then_some((value_settings::Board::Windmill, 0, i32::from(engine.ccw)))
                        })
                        .or_else(|| {
                            let (row, value) = redstone::redstone().diodes.get(&pos)?.setting();
                            Some((value_settings::Board::Interval, row, value))
                        })
                        .or_else(|| {
                            st.kinetics.nodes.get(&pos).filter(|n| valves::is(&n.block_id))?;
                            let (row, value) = valves::get(pos).setting();
                            Some((value_settings::Board::Valve, row, value))
                        })
                        .or_else(|| {
                            let gauge = st.gauges.all.get(held_gauge?)?;
                            Some((value_settings::Board::Gauge, i32::from(!gauge.up_to), gauge.count as i32))
                        })
                        .or_else(|| {
                            let cloth = st.cloths.all.get(&pos).filter(|c| c.price.is_some())?;
                            Some((value_settings::Board::Price, 0, cloth.amount as i32))
                        })
                        .or(aimed_chassis);
                    if !use_down {
                        if held_gauge.is_some() {
                            st.gauges.client.short = held_gauge;
                        } else if let Some((value_settings::Board::Interval, ..)) = mode {
                            if let Some(player) = host.local_player() {
                                redstone::redstone().clicked.push((pos, player.uuid()));
                            }
                        } else if let Some((value_settings::Board::Valve, ..)) = mode {
                            valves::press(pos);
                        } else if mode.is_some_and(|m| m.0 != value_settings::Board::Price) {
                            // `ScrollValueBehaviour` has no short interaction.
                        } else if let Some(player) = host.local_player() {
                            let change = funnel_hooks::FilterChange::Item {
                                player: player.uuid(),
                            };
                            st.pending_filters.push((pos, change));
                        }
                    } else if held_ticks < 5 {
                        st.value_ui.filter_hold = Some((pos, held_ticks + 1));
                        st.gauges.client.held = held_gauge;
                    } else if let Some((board, row, value)) = mode {
                        st.gauges.client.held = held_gauge;
                        st.value_ui.panel = Some(Panel {
                            pos,
                            board,
                            label_width: 10.0,
                            ticks: 0,
                            hovered: Setting { row, value },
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
        basin_hooks::show_crumbs(host);
        if in_world && let Some(keys) = pipe_keys {
            pipe_hooks::show_drops(host, keys);
        }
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
        let _in = dims::at(&*host);
        jei::screen_render_post(host, event);
        gearshifts::screen_render_post(host, event);
        threshold_screen::screen_render_post(host, event);
        link_screen::screen_render_post(host, event);
        stock_screen::screen_render_post(host, event);
        if let Some((view, _)) = stock_screen::beside(host, event.screen) {
            jei::beside_render(host, &mut *event.draw, &view);
        }
        frogport_screen::screen_render_post(host, event);
        gauge_screen::screen_render_post(host, event);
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
        let _in = dims::at(&*host);
        if stock_screen::is_shown(host) && jei::beside_release(host, event.screen.mouse, event.button) {
            return Flow::Cancel;
        }
        if stock_screen::screen_released(host) {
            return Flow::Cancel;
        }
        if host.mod_screen() != Some("create") || event.button != 1 {
            return jei::screen_mouse_button_released_pre(host, event);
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
        let _in = dims::at(&*host);
        if host.mod_screen() != Some("create") {
            return jei::screen_mouse_scrolled_pre(host, event);
        }
        let dy = event.scroll[1];
        if dy.abs() < 1e-4 {
            return Flow::Continue;
        }
        let shift = host.is_key_down("key.keyboard.left.shift")
            || host.is_key_down("key.keyboard.right.shift");
        let control = host.is_key_down("key.keyboard.left.control");
        if stock_screen::is_shown(host) && jei::beside_scroll(event.screen.mouse, dy, shift) {
            return Flow::Cancel;
        }
        if stock_screen::screen_scrolled(host, event.screen, dy as f32, shift, control)
            || gearshifts::screen_scrolled(host, event.screen, dy > 0.0, shift)
            || gauge_screen::screen_scrolled(host, event.screen, dy > 0.0, shift)
            || threshold_screen::screen_scrolled(host, event.screen, dy > 0.0, shift)
            || link_screen::screen_scrolled(host, event.screen, dy > 0.0, shift)
            || filter_screen::screen_scrolled(host, event.screen, dy > 0.0, shift)
            || category_screen::screen_scrolled(host, dy as f32)
            || clipboard_screen::screen_scrolled(host, dy < 0.0)
        {
            return Flow::Cancel;
        }
        let step = if shift { 16 } else { 1 };
        let pitch_opt = state().lock().ok().and_then(|mut st| {
            let panel = st.value_ui.panel.as_mut()?;
            if matches!(
                panel.board,
                value_settings::Board::Filter { .. }
                    | value_settings::Board::Tunnel
                    | value_settings::Board::Arm
                    | value_settings::Board::Windmill
                    | value_settings::Board::Bearing
                    | value_settings::Board::Clock
                    | value_settings::Board::Actuator
                    | value_settings::Board::Interval
                    | value_settings::Board::Valve
                    | value_settings::Board::Gauge
                    | value_settings::Board::Chassis { .. }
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

    fn screen_closing(&self, host: &dyn ClientHost, event: &mut ScreenClosingEvent<'_>) {
        let _in = dims::at(&*host);
        jei::screen_closing(host, event);
        gearshifts::screen_closing(host);
        threshold_screen::screen_closing(host);
        link_screen::screen_closing(host);
        stock_screen::screen_closing(host);
        frogport_screen::screen_closing(host);
        gauge_screen::screen_closing(host);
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
        let _in = dims::at(&*host);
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
            // What a Shopping List costs, over its keeper.
            cloths::draw_overlay(host, event.draw);
            return;
        };
        let Some(s) = host.block_state_string(bs) else {
            return;
        };
        value_settings::draw_last_tip(event.draw, clipboard::hover_tip(host));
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

        if let Some(pos) = aimed_deployer_slot(host) {
            if let Ok(st) = state().lock() {
                let set = st.storage.deployers.get(&pos).is_some_and(|d| d.filter.is_some());
                let tip = if set { "Click with item to replace" } else { "Click with item to set" };
                value_settings::draw_hover_tip(event.draw, &["Filter", tip]);
            }
        }

        if let Some(tip) = gauge_hooks::hover_tip(host).or_else(|| cloths::hover_tip(host)) {
            let tip: Vec<&str> = tip.iter().map(String::as_str).collect();
            value_settings::draw_hover_tip(event.draw, &tip);
        }

        // `ScrollOptionBehaviour` of a Mechanical Arm.
        if s.starts_with(arm_hooks::ID)
            && !host.is_key_down("key.keyboard.left.shift")
            && arm_hooks::aimed_slot(host).is_some()
        {
            value_settings::draw_hover_tip(event.draw, &["Distribution Method", "Click and hold to edit"]);
        }

        if let Some(kind) = windmills::Kind::of(s.split('[').next().unwrap_or(&s))
            && !host.is_key_down("key.keyboard.left.shift")
            && windmills::aimed_slot(host).is_some()
        {
            value_settings::draw_hover_tip(event.draw, &[kind.label(), "Click and hold to edit"]);
        }

        if !host.is_key_down("key.keyboard.left.shift") && actuators::aimed_slot(host).is_some() {
            value_settings::draw_hover_tip(event.draw, &["Movement Mode", "Click and hold to edit"]);
        }

        if s.starts_with(steam_hooks::ID)
            && !host.is_key_down("key.keyboard.left.shift")
            && let Some((pos, ..)) = steam_hooks::aimed_slot(host)
            && state().lock().is_ok_and(|st| steam_hooks::slot_active(&st.storage.steam, &st.kinetics, pos))
        {
            value_settings::draw_hover_tip(event.draw, &["Rotation Direction", "Click and hold to edit"]);
        }

        if let Some((pos, _)) = observers::aimed_slot(host) {
            let set = redstone::redstone().watchers.get(&pos).is_some_and(|w| w.filter.is_some());
            let tip = if set { "Click with item to replace" } else { "Click with item to set" };
            value_settings::draw_hover_tip(event.draw, &["Filter", tip]);
        }

        // `LinkRenderer` and `ScrollValueRenderer`
        match redstone::aimed(host) {
            Some(redstone::Aimed::Tone(pos, _, i)) => {
                let set = redstone::redstone().links.get(&pos).is_some_and(|l| l.items[i].is_some());
                let tip = if set { "Click with item to replace" } else { "Click with item to set" };
                value_settings::draw_hover_tip(event.draw, &[["Frequency #1", "Frequency #2"][i], tip]);
            }
            Some(redstone::Aimed::Interval(_)) => {
                value_settings::draw_hover_tip(event.draw, &["Redstone Interval", "Click and hold to edit"]);
            }
            None => {}
        }
        if let Some((radial, _)) = chassis::aimed(host).and_then(|pos| chassis::setting(host, pos)) {
            value_settings::draw_hover_tip(event.draw, &[chassis::label(radial), "Click and hold to edit"]);
        }
        if valves::aimed(host).is_some() {
            value_settings::draw_hover_tip(event.draw, &["Rotation when used", "Click and hold to edit"]);
        }

        // `EdgeInteractionRenderer`: a wrench on the edge between two crafters.
        if s.starts_with(crafter_hooks::ID) {
            let held = host
                .local_held_stack(Hand::Main)
                .and_then(|stack| resolve_item_id(host, stack.item()));
            if let Ok(st) = state().lock()
                && let Some(edge) =
                    crafter_hooks::aimed_edge(host, &st.storage.crafters, held.as_deref())
            {
                let tip = if edge.connected {
                    "Click to separate Inventories"
                } else {
                    "Click to merge Inventories"
                };
                value_settings::draw_hover_tip(event.draw, &["Connected Crafters", tip]);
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

        if let Some(pos) = basin_hooks::aimed_slot(host) {
            if let Ok(st) = state().lock() {
                let set = st.storage.basins.get(&pos).is_some_and(|b| b.filter.is_some());
                let tip = if set { "Click with item to replace" } else { "Click with item to set" };
                value_settings::draw_hover_tip(event.draw, &["Recipe Filter", tip]);
            }
        }

        // `AnalogLeverBlockEntity.addToGoggleTooltip`
        if parsed.id == fixtures::LEVER {
            let power = host
                .client_session()
                .client_level()
                .and_then(|level| host.block_entity(level, bpos)?.data(host))
                .and_then(|data| persistence::int(&data, "State"))
                .unwrap_or(0);
            if let Ok(mut st) = state().lock() {
                let lines = vec![vec![(format!("Analog Strength: {power}/15"), 0xFFFF_FFFF)]];
                let wear = st.wearing_goggles;
                goggles_hud::draw_chute_goggles_overlay(&mut st.goggles_hud, event.draw, goggles_key, &lines, wear);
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

        if parsed.id == stock_hooks::TICKER
            && let Some(lines) = cloths::register_lines(host, bpos)
            && let Ok(mut st) = state().lock()
        {
            goggles_hud::draw_chute_goggles_overlay(&mut st.goggles_hud, event.draw, goggles_key, &lines, true);
            return;
        }
        if cloths::draw_overlay(host, event.draw) {
            return;
        }

        // `FluidTankBlockEntity.addToGoggleTooltip` of a boiler, and `SteamEngineBlockEntity`'s, which
        // tells about its shaft. The shaft itself tells nothing.
        if tanks::kind(parsed.id).is_some()
            && let Ok(mut st) = state().lock()
            && let Some((_, tank)) = st.storage.tanks.tank(bpos).filter(|(_, t)| t.boiler.active())
        {
            let lines = steam_hooks::goggles(&tank.boiler, tank.width * tank.width * tank.height);
            let wear = st.wearing_goggles;
            goggles_hud::draw_chute_goggles_overlay(&mut st.goggles_hud, event.draw, goggles_key, &lines, wear);
            return;
        }
        if parsed.id == whistles::ID
            && let Ok(mut st) = state().lock()
            && let Some(pitch) = st.storage.steam.whistles.get(&bpos).map(|w| w.pitch)
        {
            let lines = whistles::goggles(pitch, |key| host.translate(key));
            let wear = st.wearing_goggles;
            goggles_hud::draw_chute_goggles_overlay(&mut st.goggles_hud, event.draw, goggles_key, &lines, wear);
            return;
        }
        if parsed.id == steam_hooks::ID || parsed.id == steam_hooks::POWERED {
            let Ok(mut st) = state().lock() else { return };
            let st = &mut *st;
            let on_engine = st.storage.steam.engines.get(&bpos).map(|e| steam_hooks::shaft_pos(bpos, e.out));
            let mut rec = st.kinetics.nodes.get(&on_engine.unwrap_or(bpos)).cloned();
            let overstressed = |r: &world_kinetics::KineticRecord| r.status == engine::kinetics::Status::Overstressed;
            rec = match on_engine {
                Some(_) => rec.filter(|r| r.block_id == steam_hooks::POWERED && r.engine_capacity > 0.0).map(|mut r| {
                    r.status = engine::kinetics::Status::Idle;
                    r.rpm = r.source_rpm;
                    r
                }),
                None => rec.filter(overstressed),
            };
            match rec {
                Some(rec) => goggles_hud::draw_goggles_overlay(
                    &mut st.goggles_hud, event.draw, goggles_key, &rec, st.wearing_goggles, &[],
                ),
                None => st.goggles_hud.hover_frames = 0,
            }
            return;
        }

        // 2b. Fluid Containers Goggles Tooltip: Item Drain (1,500mB), Fluid Tank (8,000mB/block), Spout (1,000mB)!
        if matches!(
            parsed.id,
            "create:item_drain" | "create:fluid_tank" | "create:spout"
        ) {
            if let Ok(mut st) = state().lock() {
                let wear = st.wearing_goggles;
                let container = match parsed.id {
                    "create:item_drain" => st
                        .storage
                        .drains
                        .get(&bpos)
                        .map(|d| d.tank.clone())
                        .unwrap_or_else(|| FluidContainerState::new(1500)),
                    "create:spout" => st
                        .storage
                        .spouts
                        .get(&bpos)
                        .map(|s| s.tank.clone())
                        .unwrap_or_else(|| FluidContainerState::new(1000)),
                    _ => {
                        let tank = st.storage.tanks.tank(bpos).map(|(_, t)| (t.capacity(), t.fluid.clone()));
                        let (capacity, fluid) = tank.unwrap_or((8000, None));
                        FluidContainerState { fluid, ..FluidContainerState::new(capacity) }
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
                            let held = dep.hand().map(|h| {
                                let id = resolve_item_with_state(host, &mut st, h.item());
                                (id.unwrap_or_default(), h.count())
                            });
                            goggles_hud::draw_deployer_goggles_overlay(
                                &mut st.goggles_hud,
                                event.draw,
                                goggles_key,
                                &dep,
                                held,
                                &rec,
                                wear,
                            );
                        }
                        _ => {
                            let lost = st.storage.arms.get(&bpos).is_some_and(|a| {
                                a.inputs.is_empty() && a.outputs.is_empty()
                            });
                            let sneaking = host.is_key_down("key.keyboard.left.shift");
                            let mut hints: Vec<(&str, &str)> = Vec::new();
                            if lost && !sneaking {
                                hints.push(goggles_hud::ARM_HINT);
                            }
                            if st.wearing_goggles && st.storage.hoses.get(&bpos).is_some_and(|h| h.infinite) {
                                hints.push(("Bottomless Supply", "The targeted body of fluid is considered infinite."));
                            }
                            let mill = st.storage.windmills.get(&bpos);
                            let actuator = st.storage.actuators.get(&bpos);
                            let error = mill
                                .and_then(|m| m.error.clone())
                                .or_else(|| actuator.and_then(|a| a.error.clone()))
                                .or_else(|| st.storage.gantries.carriages.get(&bpos)?.error.clone());
                            if let Some(mill) = mill.filter(|m| !sneaking && m.clock.is_none() && !m.running() && (m.mech.is_none() || rec.rpm != 0.0)) {
                                let ahead = tunnels::add(bpos, mill.facing.vector());
                                let attached = host
                                    .client_session()
                                    .client_level()
                                    .is_some_and(|l| !windmills::is_free(host, l, ahead));
                                if attached {
                                    hints.push(windmills::HINT);
                                }
                            }
                            if let Some(error) = &error {
                                hints.push((contraptions::ERROR_TITLE, error));
                            }
                            goggles_hud::draw_goggles_overlay(
                                &mut st.goggles_hud,
                                event.draw,
                                goggles_key,
                                &rec,
                                wear,
                                &hints,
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
            dims::each(|| {
                if let Ok(mut st) = state().lock() {
                    st.wearing_goggles = now_wearing;
                }
            });
        }
    }

    fn block_changed(&self, level: &dyn LevelHost, event: &mut BlockChangedEvent) {
        let (dimension, pos, old, new) = (event.dimension, event.pos, event.old, event.new);
        if !funnel_hooks::defer((dimension, pos, old, new)) {
            apply_block_change(&level.block_states(), dimension, pos, old, new);
        }
    }

    fn attack_entity(&self, host: &mut dyn ServerHost, event: &mut mod_api::AttackEntityEvent<'_>) -> Flow {
        wrench::hit(host, event.entity, event.kind, event.pos);
        Flow::Continue
    }

    fn right_click_block(
        &self,
        host: HostSide,
        event: &mut RightClickBlockEvent<'_>,
    ) -> Flow {
        let _in = dims::at_side(&host);
        if event.click.hand != Hand::Main {
            return Flow::Continue;
        }
        let click_face = Dir::from_vector(event.click.hit.face).unwrap_or(Dir::Up);
        let click_point = event.click.hit.point;
        if throws_list_away(&host, event.click.player, event.click.stack) {
            if let HostSide::Server(server) = host {
                cloths::discard(server, event.click.player);
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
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

            if dims::runs() && tracks::click_client(client, level, event.click.stack, event.click.pos, click_face, sneaking) {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if dims::runs() && clipboard::click_client(client, event.click.pos, click_face, &state_str, event.click.stack, sneaking) {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if dims::runs()
                && let Some(who) = client.local_player()
                && let Some((pos, face, point)) = cloths::clicked(client, who.entity(), click_point)
                && let Some(text) = belt_hooks::block_string(client, level, pos)
                && let Some(click) =
                    cloths::classify(&text, pos, held_id.as_deref(), event.click.player, sneaking, face, point)
            {
                if let Ok(mut st) = state().lock() {
                    cloths::click_client(&mut st, pos, click);
                }
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if dims::runs() {
                if let Some(click) = arm_hooks::classify(
                    client, level, &state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point,
                ) {
                    if click == arm_hooks::ArmClick::Mode {
                        if let Ok(mut st) = state().lock() {
                            st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                        }
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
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
                if let Some(click) =
                    basin_hooks::classify(&state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point)
                {
                    // A sponge is placed as a block when there is nothing to soak up.
                    let dry = click == basin_hooks::BasinClick::Sponge
                        && state().lock().is_ok_and(|st| {
                            st.storage.basins.get(&event.click.pos).is_none_or(|b| b.first_fluid().is_none())
                        });
                    if !dry {
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                }
                if !sneaking && saw::hits_filter_slot(&state_str, event.click.pos, click_point) {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = crafter_hooks::classify(
                    client,
                    level,
                    event.click.pos,
                    held_id.as_deref(),
                    sneaking,
                    click_face,
                    click_point,
                ) {
                    *event.cancellation_result = if click == crafter_hooks::CrafterClick::Refuse {
                        InteractionResult::Pass
                    } else {
                        InteractionResult::Success
                    };
                    return Flow::Cancel;
                }
                if spout_hooks::classify(client, &state_str, held_id.as_deref(), sneaking).is_some() {
                    if let Ok(mut st) = state().lock() {
                        st.last_basin_bucket_tick = st.tick_counter;
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if brackets::classify(&state_str, event.click.pos, held_id.as_deref(), sneaking).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if pipe_hooks::classify(&state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                let in_creative = client.player(event.click.player).is_some_and(|p| p.is_creative(client).unwrap_or(false));
                if tank_hooks::classify(&state_str, held_id.as_deref(), sneaking, in_creative).is_some() {
                    if let Ok(mut st) = state().lock() {
                        st.last_basin_bucket_tick = st.tick_counter;
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = windmills::classify(
                    &state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point,
                ) {
                    if click == windmills::Click::Direction
                        && let Ok(mut st) = state().lock()
                    {
                        st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if state_str.starts_with(gantries::CARRIAGE) && held_id.is_none() && !sneaking {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = actuators::classify(
                    &state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point,
                ) {
                    if click == actuators::Click::Mode
                        && let Ok(mut st) = state().lock()
                    {
                        st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                    }
                    if click == actuators::Click::Slime {
                        actuators::show_slime(client, click_point);
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = steam_hooks::classify(
                    &state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point,
                ) {
                    let fits = click == steam_hooks::Click::Direction
                        || client.local_rotation().is_some_and(|turn| {
                            steam_hooks::next_shaft(client, level, &state_str, event.click.pos, turn).is_some()
                        });
                    if click == steam_hooks::Click::Direction
                        && let Ok(mut st) = state().lock()
                    {
                        st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                    }
                    if fits {
                        *event.cancellation_result = InteractionResult::Success;
                        return Flow::Cancel;
                    }
                }
                let held = held_id.as_deref().zip(event.click.stack);
                let has_text = || nixie::has_text(client, level, event.click.pos);
                if links::classify(client, level, &state_str, event.click.pos, held, sneaking, click_face).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                let at = |pos| belt_hooks::block_string(client, level, pos);
                let free = |pos| at(pos).is_some_and(|s| is_replaceable_state(&s));
                let on_board = boards::classify(
                    client, &state_str, event.click.pos, held, sneaking, click_face, click_point, at, free,
                );
                if on_board.is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if nixie::classify(client, &state_str, held, sneaking, has_text).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if observers::classify(&state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point) {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = fixtures::classify(&state_str, held_id.as_deref(), sneaking) {
                    fixtures::click_client(client, event.click.pos, &state_str, click);
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                let height = click_point[1] - f64::from(event.click.pos[1]);
                if bells::classify(&state_str, held_id.as_deref(), sneaking, click_face, height) {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                let valve = valves::classify(
                    &state_str, held_id.as_deref(), sneaking, event.click.pos, click_face, click_point,
                );
                if let Some(click) = valve {
                    if click == valves::Click::Slot
                        && let Ok(mut st) = state().lock()
                    {
                        st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                let taken = || seats::taken(&*client, level, event.click.pos);
                if seats::classify(&state_str, held_id.as_deref(), sneaking, taken).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = redstone::classify(
                    &state_str, event.click.pos, held_id.as_deref(), sneaking, click_face, click_point,
                ) {
                    if click == redstone::Click::Interval
                        && let Ok(mut st) = state().lock()
                    {
                        st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if frogport_hooks::takes_click(&state_str, held_id.as_deref(), sneaking) {
                    frogport_hooks::click(client, event.click.pos, held_id.as_deref(), sneaking);
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if conveyor_hooks::takes_click(&state_str, held_id.as_deref()) {
                    conveyor_hooks::click_block(client, event.click.pos);
                    *event.cancellation_result = conveyor_hooks::CLICKED;
                    return Flow::Cancel;
                }
                let face = Dir::from_vector(event.click.hit.face);
                if let Some(click) = stock_hooks::classify(&state_str, held_id.as_deref(), sneaking, face) {
                    if click == stock_hooks::Click::Requester {
                        requester::open(client, event.click.pos);
                    }
                    if click == stock_hooks::Click::Ticker {
                        category_screen::open(client, event.click.pos);
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if let Some(click) = gauge_hooks::classify(
                    &*client, event.click.pos, held_id.as_deref(), event.click.stack, sneaking, face, click_point,
                ) {
                    gauge_hooks::click_client(client, click, held_id.as_deref());
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if state_str.starts_with("create:blaze_burner[")
                    && !(sneaking && held_id.is_some())
                    && let Some(ticker) = stock_hooks::kept_by(event.click.pos)
                {
                    stock_screen::open(client, ticker);
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if packager_hooks::classify(&state_str, held_id.as_deref(), sneaking, face).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if vault_hooks::classify(&state_str, held_id.as_deref(), sneaking, face).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
                if deployer_hooks::classify(
                    &state_str,
                    event.click.pos,
                    held_id.as_deref(),
                    sneaking,
                    click_face,
                    click_point,
                )
                .is_some()
                {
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

            if sliding_doors::classify(&state_str, held_id.as_deref(), sneaking) {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if chassis::is(parsed.id) && let Some(level) = client.client_session().client_level() {
                let aim = chassis::Aim { held: held_id.as_deref(), sneaking, side: click_face, hit: click_point };
                if let Some(click) = chassis::classify(client, level, event.click.pos, &state_str, aim) {
                    match click {
                        chassis::Click::Slot => {
                            if let Ok(mut st) = state().lock() {
                                st.value_ui.filter_hold.get_or_insert((event.click.pos, 0));
                            }
                        }
                        chassis::Click::Become(_) => actuators::show_slime(client, click_point),
                    }
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
            if copycats::is(parsed.id) && let Some(level) = client.client_session().client_level() {
                let aim = copycats::Aim {
                    sneaking,
                    face: click_face,
                    hit: click_point,
                    looking: client.player(event.click.player).and_then(|p| p.entity().rotation(client)).map_or(Dir::North, |r| horizontal_from_yaw(r[0])),
                };
                let held = held_id.as_deref().zip(event.click.stack.map(|s| s.item()));
                if copycats::classify(client, level, event.click.pos, &state_str, held, &aim, false).is_some() {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
            if let Some(click) =
                wrench::classify(&state_str, held_id.as_deref(), sneaking, || wrench::in_pickup_tag(client, &state_str))
            {
                *event.cancellation_result =
                    if click == wrench::Click::Nothing { InteractionResult::Pass } else { InteractionResult::Success };
                return Flow::Cancel;
            }
            if parsed.id == saw::ID && parsed.facing == Some("up") && held_id.is_none() {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if parsed.id == millstone::ID && held_id.is_none() {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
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
                || depot_click(parsed.id, held_id.as_deref(), sneaking, click_face)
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
        let Some(level) = current_level(server) else {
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
        let secondary = server.player(event.click.player).and_then(|p| p.is_secondary_use_active(&*server)) == Some(true);
        if dims::runs() && tracks::click_server(server, level, pos, click_face, event.click.player, secondary) {
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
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

        if dims::runs()
            && let Some(who) = player
            && clipboard::click_server(server, level, pos, click_face, who, held_id.as_deref(), sneaking)
        {
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        if dims::runs()
            && let Some(who) = player.as_ref()
            && let Some((pos, face, point)) = cloths::clicked(&*server, who.entity(), click_point)
            && let Some(text) = belt_hooks::block_string(&*server, level, pos)
            && let Some(click) =
                cloths::classify(&text, pos, held_id.as_deref(), event.click.player, sneaking, face, point)
            && cloths::click_server(server, level, pos, event.click.player, point, click)
        {
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        if dims::runs() {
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
            if let Some(click) =
                basin_hooks::classify(&state_str, pos, held_id.as_deref(), sneaking, click_face, click_point)
                && basin_hooks::click_server(server, level, pos, event.click.player, held_id.as_deref(), click)
            {
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = arm_hooks::classify(
                &*server, level, &state_str, pos, held_id.as_deref(), sneaking, click_face, click_point,
            ) {
                arm_hooks::click_server(server, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if frogport_hooks::takes_click(&state_str, held_id.as_deref(), sneaking) {
                let written = state().lock().ok().and_then(|st| Some(st.storage.frogports.0.get(&pos)?.filter.clone()));
                if let Some((who, address)) = player.zip(written).filter(|_| held_id.as_deref() == Some(clipboard::ID)) {
                    clipboard::add_address(server, who, &address);
                }
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if conveyor_hooks::takes_click(&state_str, held_id.as_deref()) {
                *event.cancellation_result = conveyor_hooks::CLICKED;
                return Flow::Cancel;
            }
            let face = Dir::from_vector(event.click.hit.face);
            if let Some(click) = stock_hooks::classify(&state_str, held_id.as_deref(), sneaking, face) {
                stock_hooks::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = gauge_hooks::classify(
                &*server, pos, held_id.as_deref(), event.click.stack, sneaking, face, click_point,
            ) {
                gauge_hooks::click_server(server, level, click, event.click.player);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if state_str.starts_with("create:blaze_burner[")
                && !(sneaking && held_id.is_some())
                && let Some(ticker) = stock_hooks::kept_by(pos)
            {
                stock_hooks::keeper_clicked(server, level, ticker, event.click.player);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) =
                packager_hooks::classify(&state_str, held_id.as_deref(), sneaking, Dir::from_vector(event.click.hit.face))
            {
                let (player, stack) = (event.click.player, event.click.stack);
                packager_hooks::click_server(server, level, pos, &state_str, player, stack, click);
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
            if let Some(click) = crafter_hooks::classify(
                &*server,
                level,
                pos,
                held_id.as_deref(),
                sneaking,
                click_face,
                click_point,
            ) {
                let player = event.click.player;
                crafter_hooks::click_server(server, level, pos, player, event.click.stack, click);
                *event.cancellation_result = if click == crafter_hooks::CrafterClick::Refuse {
                    InteractionResult::Pass
                } else {
                    InteractionResult::Success
                };
                return Flow::Cancel;
            }
            if let Some(click) = spout_hooks::classify(server, &state_str, held_id.as_deref(), sneaking) {
                if let Ok(mut st) = state().lock() {
                    st.last_basin_bucket_tick = st.tick_counter;
                    adopt_block(server, level, &mut st, pos);
                }
                spout_hooks::click_server(server, level, pos, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = brackets::classify(&state_str, pos, held_id.as_deref(), sneaking) {
                brackets::click_server(server, level, pos, &state_str, event.click.player, click_face, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = pipe_hooks::classify(&state_str, pos, held_id.as_deref(), sneaking, click_face, click_point) {
                pipe_hooks::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let in_creative = server.player(event.click.player).is_some_and(|p| p.is_creative(server).unwrap_or(false));
            if let Some(click) = tank_hooks::classify(&state_str, held_id.as_deref(), sneaking, in_creative) {
                if let Ok(mut st) = state().lock() {
                    st.last_basin_bucket_tick = st.tick_counter;
                }
                tank_hooks::click_server(server, level, pos, event.click.player, held_id.as_deref(), click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = whistles::classify(&state_str, pos, held_id.as_deref(), sneaking, click_point) {
                whistles::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = steam_hooks::classify(
                &state_str, pos, held_id.as_deref(), sneaking, click_face, click_point,
            ) {
                // Without room for the shaft it is placed like any other.
                if click == steam_hooks::Click::Direction
                    || steam_hooks::place_shaft(server, level, &state_str, pos, event.click.player)
                {
                    *event.cancellation_result = InteractionResult::Success;
                    return Flow::Cancel;
                }
            }
            if let Some(click) = windmills::classify(
                &state_str, pos, held_id.as_deref(), sneaking, click_face, click_point,
            ) {
                let player = event.click.player;
                windmills::click_server(
                    server, level, pos, &state_str, held_id.as_deref(), click_point, player, click,
                );
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if state_str.starts_with(gantries::CARRIAGE) && held_id.is_none() && !sneaking {
                if let Ok(mut st) = state().lock() {
                    gantries::click(&mut st, pos);
                }
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = actuators::classify(
                &state_str, pos, held_id.as_deref(), sneaking, click_face, click_point,
            ) {
                actuators::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let face = Dir::from_vector(event.click.hit.face);
            if let Some(click) = gearshifts::classify(&state_str, held_id.as_deref(), sneaking, face) {
                gearshifts::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = redstone::classify(
                &state_str, pos, held_id.as_deref(), sneaking, click_face, click_point,
            ) {
                redstone::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let vault_face = Dir::from_vector(event.click.hit.face);
            if !sneaking
                && tanks::kind(&block_id).is_some()
                && held_id.as_deref() == Some(block_id.as_str())
                && let (Some(face), Ok(mut st)) = (vault_face, state().lock())
            {
                st.placing_tanks.push(tank_hooks::Placing { player: event.click.player, on: pos, face });
            }
            let held = held_id.as_deref().zip(event.click.stack);
            if let Some(click) = links::classify(&*server, level, &state_str, pos, held, sneaking, click_face) {
                links::click_server(server, level, pos, click_face, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let on_board = {
                let at = |pos| belt_hooks::block_string(&*server, level, pos);
                let free = |pos| at(pos).is_some_and(|s| is_replaceable_state(&s));
                boards::classify(&*server, &state_str, pos, held, sneaking, click_face, click_point, at, free)
            };
            if let Some((click, first, line)) = on_board {
                if let boards::Click::Extend(place) = click {
                    if boards::extend(server, level, &state_str, place) {
                        consume_held_in_survival(server, event.click.player, boards::ID);
                    }
                } else {
                    boards::click_server(server, level, first, line, click);
                }
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let has_text = || nixie::has_text(&*server, level, pos);
            if let Some(click) = nixie::classify(&*server, &state_str, held, sneaking, has_text) {
                nixie::click_server(server, level, pos, &state_str, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if observers::classify(&state_str, pos, held_id.as_deref(), sneaking, click_face, click_point) {
                if let Ok(mut st) = state().lock() {
                    let player = event.click.player;
                    st.pending_filters.push((pos, funnel_hooks::FilterChange::Item { player }));
                }
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = fixtures::classify(&state_str, held_id.as_deref(), sneaking) {
                fixtures::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let height = click_point[1] - f64::from(pos[1]);
            if bells::classify(&state_str, held_id.as_deref(), sneaking, click_face, height) {
                bells::ring(server, level, pos, &state_str, click_face, Some(event.click.player));
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let valve = valves::classify(&state_str, held_id.as_deref(), sneaking, pos, click_face, click_point);
            if let Some(click) = valve {
                valves::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            let taken = || seats::taken(&*server, level, pos);
            if let Some(click) = seats::classify(&state_str, held_id.as_deref(), sneaking, taken) {
                seats::click_server(server, level, pos, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if let Some(click) = vault_hooks::classify(&state_str, held_id.as_deref(), sneaking, vault_face) {
                vault_hooks::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
            if !sneaking
                && block_id == vaults::ID
                && held_id.as_deref() == Some(vaults::ID)
                && let (Some(face), Ok(mut st)) = (vault_face, state().lock())
            {
                let player = event.click.player;
                st.placing_vaults.push(vault_hooks::Placing { player, on: pos, face });
            }
            if let Some(click) = deployer_hooks::classify(
                &state_str,
                pos,
                held_id.as_deref(),
                sneaking,
                click_face,
                click_point,
            ) {
                let player = event.click.player;
                let used = deployer_hooks::click_server(server, level, pos, &state_str, player, click);
                *event.cancellation_result = if used {
                    InteractionResult::Success
                } else {
                    InteractionResult::Pass
                };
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

        if sliding_doors::classify(&state_str, held_id.as_deref(), sneaking) {
            sliding_doors::click_server(server, level, pos, &state_str);
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        if chassis::is(&block_id) {
            let aim = chassis::Aim {
                held: held_id.as_deref(),
                sneaking,
                side: click_face,
                hit: click_point,
            };
            if let Some(click) = chassis::classify(server, level, pos, &state_str, aim) {
                chassis::click_server(server, level, pos, &state_str, event.click.player, click);
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
        }
        if copycats::is(&block_id) {
            let rotation = server.player(event.click.player).and_then(|p| p.entity().rotation(server));
            let aim = copycats::Aim {
                sneaking,
                face: click_face,
                hit: click_point,
                looking: rotation.map_or(Dir::North, |r| horizontal_from_yaw(r[0])),
            };
            let held = held_id.as_deref().zip(held_key);
            if let Some(click) = copycats::classify(server, level, pos, &state_str, held, &aim, true) {
                if copycats::click_server(server, level, pos, &state_str, event.click.player, held, click) {
                    wrench::click_server(
                        server, level, pos, &state_str, event.click.player, click_face, wrench::Click::PickUp,
                    );
                }
                *event.cancellation_result = InteractionResult::Success;
                return Flow::Cancel;
            }
        }

        // 1. The Wrench on anything without rules of its own.
        if let Some(click) =
            wrench::classify(&state_str, held_id.as_deref(), sneaking, || wrench::in_pickup_tag(server, &state_str))
        {
            if click == wrench::Click::PickUp && block_id == conveyor_hooks::ID {
                conveyor_hooks::wrenched(server, pos, event.click.player);
            }
            let did = wrench::click_server(server, level, pos, &state_str, event.click.player, click_face, click);
            if click == wrench::Click::Turn {
                gantries::wrenched(server, level, pos);
            }
            *event.cancellation_result = if did { InteractionResult::Success } else { InteractionResult::Pass };
            return Flow::Cancel;
        }

        // 2. Blaze Burner fuel feeding (`vid_actual` 02:13-02:24!)
        if block_id == "create:blaze_burner" && !sneaking {
            if let (Some(item_key), Some(item_id)) = (held_key, held_id.as_deref()) {
                let is_creative_cake = item_id == "create:creative_blaze_cake";
                let candidate = burner_fuel(&*server, item_key, item_id);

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

        // 4. Depot: hand over what lies on it, then put the whole held stack down.
        if depot_click(&block_id, held_id.as_deref(), sneaking, click_face) {
            use_depot(server, level, pos, event.click.player, held_id.is_none());
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }

        // 4d. The `PoleHelper` of extension poles and gantry shafts.
        if !sneaking
            && held_id.as_deref() == Some(block_id.as_str())
            && matches!(block_id.as_str(), actuators::POLE | gantries::SHAFT)
            && actuators::place_pole(server, level, &state_str, pos, event.click.hit.point, event.click.player)
        {
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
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

            // `ManualApplicationRecipe.manualApplicationRecipesApplyInWorld`
            if let Some(found) = deployer_hooks::manual_application(&block_id, item_id) {
                if let Some(new_state) = server.block_state_id(found.2) {
                    let at = pos.map(|v| f64::from(v) + 0.5);
                    let sound = "minecraft:block.copper.break";
                    level.play_sound(server, sound, at, SoundSource::Players, 1.0, 1.45);
                    let _ = level.destroy_block(server, pos, false, None, false);
                    let _ = level.set_block(
                        server,
                        pos,
                        new_state,
                        BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS,
                    );
                    consume_held_in_survival(server, event.click.player, item_id);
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

        // 7. Millstone: an empty hand takes things out.
        if block_id == millstone::ID && held_id.is_none() {
            millstone::take_items(server, pos, event.click.player);
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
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
        let _in = dims::at_side(&host);
        if event.click.hand == Hand::Main && throws_list_away(&host, event.click.player, Some(event.click.stack)) {
            if let HostSide::Server(server) = host {
                cloths::discard(server, event.click.player);
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        let clears_track = event.click.hand == Hand::Main
            && match &host {
                HostSide::Client(client) => {
                    client.is_key_down("key.keyboard.left.shift") && tracks::clears(&**client, event.click.stack)
                }
                HostSide::Server(server) => {
                    let who = server.player(event.click.player);
                    who.is_some_and(|p| p.is_secondary_use_active(&**server) == Some(true))
                        && tracks::clears(&**server, event.click.stack)
                }
            };
        if clears_track {
            if let HostSide::Server(server) = host {
                tracks::clear_server(server, event.click.player);
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        let clears = match &host {
            HostSide::Client(client) => stock_hooks::clears(&**client, event.click.stack),
            HostSide::Server(server) => stock_hooks::clears(&**server, event.click.stack),
        };
        if clears {
            match host {
                HostSide::Client(client) => stock_hooks::clear_sound(client),
                HostSide::Server(server) => stock_hooks::clear_in_air(server, event.click.player),
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
        if event.click.hand == Hand::Main && opens_filter(&host, event.click.player, event.click.stack) {
            if let HostSide::Client(client) = &host {
                filter_screen::open(&**client, event.click.stack);
            }
            *event.cancellation_result = InteractionResult::Success;
            return Flow::Cancel;
        }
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
                                    || s.starts_with("create:creative_fluid_tank")
                                    || s.starts_with("create:fluid_tank")
                                        && client.player(event.click.player).is_some_and(|p| p.is_creative(client).unwrap_or(false))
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

    fn living_drops(&self, host: &mut dyn ServerHost, event: &mut LivingDropsEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        crusher::still_drops(event);
        let drops: Vec<ItemStack> = event.drops.iter().map(|d| d.stack.clone()).collect();
        let killer = u32::try_from(event.source.causing).ok();
        if deployer_hooks::collect_drops(host, event.entity, killer, &drops) {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn living_experience_drop(
        &self,
        _host: &mut dyn ServerHost,
        event: &mut LivingExperienceDropEvent,
    ) -> Flow {
        let _in = dims::at(&*_host);
        if deployer_hooks::is_deployer(event.attacking_player) {
            return Flow::Cancel;
        }
        Flow::Continue
    }

    fn chunk_load(&self, _host: &mut dyn ServerHost, event: &mut ChunkLoadEvent<'_>) {
        let _in = dims::enter(dims::named(event.dimension));
        if dims::runs() {
            if let Ok(mut st) = state().lock() {
                st.saves.arrived(event.chunk);
            }
        }
    }

    fn world_save_start(&self, host: &mut dyn ServerHost, _event: &mut WorldSaveStartEvent) {
        let _in = dims::at(&*host);
        let Some(level) = current_level(host).filter(|_| dims::runs()) else {
            return;
        };
        if let Ok(mut st) = state().lock() {
            persistence::load(host, level, &mut st);
            persistence::store(host, level, &mut st);
        }
    }

    fn level_tick_pre(&self, host: HostSide, event: &mut LevelTickPreEvent) {
        let _in = dims::at_side(&host);
        let HostSide::Server(host) = host else { return };
        // Chunk data is read from the level that is in place.
        if !dims::runs() || current_level(host) != Some(event.level) {
            return;
        }
        if let Ok(mut st) = state().lock() {
            persistence::load(host, event.level, &mut st);
        }
        if state().lock().is_ok_and(|st| st.world_running) {
            self.tick_machines(host, event.level);
        }
    }

    fn level_tick_post(&self, host: HostSide, event: &mut LevelTickPostEvent) {
        let _in = dims::at_side(&host);
        let HostSide::Server(host) = host else { return };
        if !dims::runs() || current_level(host) != Some(event.level) {
            return;
        }
        if state().lock().is_ok_and(|st| st.world_running) {
            redstone::tick(host, event.level);
            fixtures::tick(host, event.level);
            clipboard::tick(host, event.level);
            bells::tick(host, event.level);
            contacts::tick(host, event.level);
            copycats::tick(host, event.level);
            chassis::tick(host, event.level);
            sticker::tick(host, event.level);
            tracks::tick(host, event.level);
            valves::tick(host, event.level);
            turntables::tick(host, event.level);
            seats::tick(host, event.level);
        }
        if let Ok(mut st) = state().lock() {
            persistence::store(host, event.level, &mut st);
        }
    }

    fn left_click_block(&self, host: &mut dyn ServerHost, event: &mut mod_api::LeftClickBlockEvent) -> Flow {
        let _in = dims::at(&*host);
        if let Some(level) = current_level(host)
            && arm_hooks::left_click(host, level, event.pos)
        {
            event.cancelled = true;
            return Flow::Cancel;
        }
        if let (Some(level), Some(player)) = (current_level(host), host.acting_player()) {
            if clipboard::attacked(host, level, event.pos, Dir::from_vector(event.face).unwrap_or(Dir::Up), player) {
                event.cancelled = true;
                return Flow::Cancel;
            }
            fixtures::attacked(host, level, event.pos, player);
        }
        Flow::Continue
    }

    fn explosion_start(&self, host: &mut dyn ServerHost, event: &mut mod_api::ExplosionStartEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        if let Some(level) = current_level(host).filter(|_| !event.cancelled) {
            sliding_doors::wind_bursts(host, level, event.explosion);
        }
        Flow::Continue
    }

    fn entity_place(&self, host: &mut dyn ServerHost, event: &mut mod_api::EntityPlaceEvent) -> Flow {
        let _in = dims::at(&*host);
        if glue::block_placed(host, event)
            || conveyor_hooks::refuses(host, event)
            || gauge_hooks::block_placed(host, event)
        {
            return Flow::Cancel;
        }
        stock_hooks::block_placed(host, event);
        cloths::block_placed(host, event);
        clipboard::block_placed(host, event);
        frogport_hooks::block_placed(host, event);
        Flow::Continue
    }

    fn entity_interact(
        &self,
        host: HostSide<'_>,
        event: &mut mod_api::EntityInteractEvent<'_>,
    ) -> Option<InteractionResult> {
        let _in = dims::at_side(&host);
        keepers::interact(host, event)
    }

    fn living_model_posed(&self, _: &dyn mod_api::LoopContext, event: &mut mod_api::LivingModelPosedEvent<'_>) {
        keepers::posed(event);
    }

    fn register_entity_layers(
        &self,
        _: &mod_api::RegistrationContext,
        event: &mut mod_api::RegisterEntityLayersEvent<'_>,
    ) {
        keepers::register_layers(event.layers);
    }

    fn block_drops(&self, _: &dyn mod_api::LevelHost, event: &mut mod_api::BlockDropsEvent<'_>) -> Flow {
        let _in = dims::enter(event.dimension);
        cloths::block_drops(event);
        Flow::Continue
    }

    fn break_block(&self, host: &mut dyn ServerHost, event: &mut mod_api::BreakBlockEvent<'_>) -> Flow {
        let _in = dims::at(&*host);
        if gauge_hooks::breaking(host, event.pos) {
            return Flow::Cancel;
        }
        conveyor_hooks::breaking(host, event.pos);
        clipboard::breaking(host, event.pos);
        Flow::Continue
    }

    fn prepare_hopper_transfer(&self, _host: &mut dyn ServerHost, event: &mut mod_api::PrepareHopperTransferEvent) {
        let _in = dims::at(&*_host);
        hopper_hooks::ready(event.pos);
    }

    fn server_stopped(&self, _host: &mut dyn ServerHost, _event: &mut ServerStoppedEvent) {
        dims::each(|| {
            if let Ok(mut st) = state().lock() {
                st.forget_world();
            }
        });
    }

    fn server_tick(&self, _host: &mut dyn ServerHost, event: &mut ServerTickEvent<'_>) {
        // Told at the start and at the end of every tick.
        if let ServerTickPhase::ServerTickStart { world_running, .. } = event.phase {
            dims::each(|| {
                if let Ok(mut st) = state().lock() {
                    st.world_running = world_running;
                }
            });
        }
    }
}

impl CreateMod {
    /// Steps every machine once, as part of the Overworld's own tick.
    fn tick_machines(&self, host: &mut dyn ServerHost, overworld: mod_api::LevelRef) {
        let mut breaks: Vec<[i32; 3]> = Vec::new();
        let mut drill_writes = drill::DrillWrites::default();
        let mut burner_state_updates: Vec<([i32; 3], Heat)> = Vec::new();
        let mut block_state_writes: Vec<([i32; 3], String)> = Vec::new();
        let mut spawns: Vec<([f64; 3], HeldItem, [f64; 3])> = Vec::new();
        let mut sounds: Vec<(&'static str, [f64; 3], f32, f32)> = Vec::new();
        let mut depot_sounds = Vec::new();
        let mut discards: Vec<mod_api::EntityRef> = Vec::new();
        let mut stack_updates: Vec<(mod_api::EntityRef, ItemStack)> = Vec::new();
        let mut belt_writes = belt_hooks::BeltWrites::default();
        let mut funnel_writes = funnel_hooks::FunnelWrites::default();
        let mut tunnel_writes = tunnel_hooks::TunnelWrites::default();
        let mut chute_writes = chute_hooks::ChuteWrites::default();
        let mut saw_writes = saw::SawWrites::default();
        let mut deployer_writes = deployer_hooks::DeployerWrites::default();
        let mut crafter_writes = crafter_hooks::CrafterWrites::default();
        let mut arm_writes = arm_hooks::ArmWrites::default();
        let mut vault_writes = vault_hooks::VaultWrites::default();
        let mut tank_writes = tank_hooks::TankWrites::default();
        let mut pipe_writes = pipe_hooks::PipeWrites::default();
        let mut spout_writes = spout_hooks::SpoutWrites::default();
        let mut shift_writes = gearshifts::Writes::default();
        let mut moving_writes = contraptions::Writes::default();
        let mut rope_writes = actuators::Writes::default();
        let mut tool_writes = carried_tools::Writes::default();
        let mut glue_requests = Vec::new();
        let mut steam_writes = steam_hooks::Writes::default();
        let mut packager_writes = packager_hooks::PackagerWrites::default();
        let mut watcher_writes = observers::Writes::default();
        let mut stock_writes = stock_hooks::StockWrites::default();
        let mut frogport_writes = frogport_hooks::Writes::default();
        let mut gauge_writes = gauge_hooks::Writes::default();
        let mut fan_writes = fan_hooks::FanWrites::default();
        let mut crusher_writes = crusher::CrusherWrites::default();
        let mut basin_writes = basin_hooks::BasinWrites::default();

        // Snapshot all live dropped item entities ONCE for Basin pickup + Mechanical Press ground pressing!
        package_entity::tick_all(host);
        package_entity::answer_clicks(host);
        conveyor_hooks::answer(host, overworld);
        frogport_hooks::answer(host, overworld);
        gauge_hooks::answer(host, overworld);
        package_entity::spawn_dropped(host, overworld);
        carried_tools::tick_deployers(host, overworld);
        let mut world_items: Vec<(mod_api::EntityRef, ItemStack, [f64; 3])> = overworld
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
            // Belts, chutes, funnels, Depots and Saws also take packages; the other machines don't.
            let loose = world_items.len();
            world_items.extend(package_entity::ready(host, overworld, &st));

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
            gearshifts::before_shafts(host, overworld, &mut st, &mut shift_writes);
            breaks = st.kinetics.tick_sources();
            gearshifts::after_shafts(host, overworld, &mut st, &mut shift_writes);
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

            // 5. Basins, with what was dropped into them.
            let mut absorbed_indices: HashSet<usize> = HashSet::new();
            basin_hooks::tick(host, overworld, &mut st, &world_items[..loose], &mut absorbed_indices, &mut basin_writes);
            basin_hooks::tick_presses(host, &mut st);

            // 6. Mechanical Presses: BOTH Depots AND Dropped Ground Item Entities (`vid_actual` 01:20-01:25!)
            {
                let CreateState { storage, belt_random, .. } = &mut *st;
                storage.tick_depots(belt_random);
            }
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
                    .filter(|_| st.storage.depot_ready(depot_pos))
                    .is_some_and(|h| recipes::can_be_pressed(&*host, h));

                // Look for pressable dropped item entities directly beneath this press!
                let mut ground_match: Option<(usize, HeldItem)> = None;
                // A belt two blocks down feeds the press itself (`belt_hooks::tick_belts`).
                let over_belt = st.belts.segment(depot_pos).is_some();
                let over_basin = st.known_basins.contains(&depot_pos);
                if !has_depot_recipe && !over_belt && !over_basin {
                    for (idx, (_ent, stack, epos)) in world_items[..loose].iter().enumerate() {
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
                            let item = HeldItem::of(&*host, stack);
                            if recipes::can_be_pressed(&*host, &item) {
                                ground_match = Some((idx, item));
                                break;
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

                if press_action == PressAction::Finished {
                    basin_hooks::press_completed(host, &mut st, ppos);
                }
                if press_action == PressAction::Press {
                    // `AllSoundEvents.MECHANICAL_PRESS_ACTIVATION`, and `..._ON_BELT`.
                    let at = ppos.map(|v| f64::from(v) + 0.5);
                    let pitch = 0.75 + rpm / 1024.0;
                    let clangs = if over_belt {
                        [("minecraft:block.wool.hit", 0.75, 1.0), ("minecraft:entity.item.break", 0.15, 0.75)]
                    } else {
                        [("minecraft:block.anvil.land", 0.0625, pitch), ("minecraft:entity.item.break", 0.25, pitch)]
                    };
                    sounds.extend(clangs.map(|(id, volume, pitch)| (id, at, volume, pitch)));
                    let on_basin = st.kinetics.nodes.get(&ppos).is_some_and(|n| n.press_mode == PressMode::Basin);
                    if on_basin {
                        basin_hooks::press(host, &mut st, ppos);
                    } else                     if has_depot_recipe {
                        if let Some(held) = st.storage.depots.get(&depot_pos).cloned() {
                            let center = depot_pos.map(|v| f64::from(v) + 0.5);
                            st.pending_item_particles.push((
                                [center[0], center[1] + 0.42, center[2]],
                                held.item_id.clone(),
                                12,
                                false,
                            ));
                            if let Some(made) = recipes::pressed(&*host, &held, &mut st.belt_random) {
                                let over = convert_on_depot(host, &mut st, depot_pos, made.clone());
                                if over > 0 {
                                    let at = [center[0], center[1] + 0.5, center[2]];
                                    spawns.push((at, made.with_count(over), [0.0; 3]));
                                }
                            }
                        }
                    } else if let Some((idx, item)) = ground_match {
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
                        if let Some(made) = recipes::pressed(&*host, &item, &mut st.belt_random) {
                            spawns.push(([epos[0], epos[1] + 0.1, epos[2]], made, [0.0, 0.14, 0.0]));
                        }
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
            depot_sounds = std::mem::take(&mut st.storage.depot_sounds);
            for (pos, item) in std::mem::take(&mut st.dropped_items) {
                saw_writes.drop_at(pos, item);
            }
            // `HandCrankBlock.neighborChanged`: a crank breaks off when its support is gone.
            for (&pos, rec) in &st.kinetics.nodes {
                let valve = valves::is(&rec.block_id);
                if rec.block_id != "create:hand_crank" && !valve {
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
                if let Some((volume, pitch)) = turning.filter(|_| !valve) {
                    let at = pos.map(|v| f64::from(v) + 0.5);
                    let click = "minecraft:block.wooden_button.click_off";
                    sounds.push(("minecraft:block.wood.place", at, 0.075 * volume, 0.5 * pitch));
                    sounds.push((click, at, 0.025 * volume, 0.5 * pitch));
                }
                if loose && crank.is_some_and(|s| s.starts_with("create:hand_crank") || valves::is(observers::id_of(&s))) {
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

            // 7. Mechanical Mixers.
            basin_hooks::tick_mixers(host, &mut st, &mut basin_writes);

            // 8. Mechanical Drills, and Saws cutting trees.
            drill::tick(host, overworld, &mut st, &mut drill_writes);

            // 9. Millstones.
            millstone::tick(
                host,
                &mut st,
                &world_items,
                &mut absorbed_indices,
                &mut discards,
                &mut saw_writes.shrinks,
            );

            // 10. Deployers.
            deployer_hooks::tick(host, overworld, &mut st, &mut deployer_writes);
            crafter_hooks::tick(host, overworld, &mut st, &mut crafter_writes);
            arm_hooks::tick(host, overworld, &mut st, &mut arm_writes, &mut funnel_writes);
            hopper_hooks::tick(host, overworld, &mut st);
            packager_hooks::tick(host, overworld, &mut st, &mut packager_writes);
            stock_hooks::tick(host, overworld, &mut st, &mut stock_writes);
            frogport_hooks::tick(host, overworld, &mut st, &mut frogport_writes);
            gauge_hooks::tick(host, overworld, &mut st, &mut gauge_writes);
            cloths::tick(&*host, overworld, &mut st);
            keepers::tick(&*host, overworld, &st);
            conveyor_hooks::tick(host, overworld, &mut st);
            vault_hooks::tick(&mut st, &mut vault_writes);
            pipe_hooks::tick(host, overworld, &mut st, &mut pipe_writes);
            tank_hooks::tick(&mut st, &mut tank_writes);
            // Entities tick before the machines that move them.
            carried_tools::tick(host, overworld, &mut st, &mut tool_writes);
            contraptions::begin_tick(&mut st);
            windmills::tick(host, overworld, &mut st, &mut moving_writes);
            actuators::tick(host, overworld, &mut st, &mut moving_writes, &mut rope_writes);
            gantries::tick(host, overworld, &mut st, &mut moving_writes);
            contraptions::end_tick(host, overworld, &mut st, &mut moving_writes);
            glue_requests = std::mem::take(&mut st.glue.requests);
            steam_hooks::tick(host, overworld, &mut st, &mut steam_writes);
            whistles::tick(host, overworld, &mut st);

            // 11. Encased Fans.
            fan_hooks::tick(
                host,
                overworld,
                &mut st,
                &world_items[..loose],
                &mut absorbed_indices,
                &mut fan_writes,
            );

            // 12. Spouts and Item Drains.
            spout_hooks::tick(
                host,
                overworld,
                &mut st,
                &world_items,
                &mut absorbed_indices,
                &mut spout_writes,
                &mut funnel_writes,
            );

            // 13. Crushing Wheels.
            crusher::tick(
                host,
                overworld,
                &mut st,
                &world_items[..loose],
                &mut absorbed_indices,
                &mut crusher_writes,
            );


            observers::tick(host, overworld, &mut st, &mut watcher_writes);
            // Under the same lock as the new state, so no frame sees one without the other.
            st.server_clock.tick();
        }

        // Execute world writes cleanly outside the mutex lock!
        finish_deferring(host);
        belt_hooks::apply_writes(host, overworld, belt_writes);
        funnel_hooks::apply_writes(host, overworld, funnel_writes);
        chute_hooks::apply_writes(host, overworld, chute_writes);
        tunnel_hooks::apply_writes(host, overworld, tunnel_writes);

        drill::apply_writes(host, overworld, drill_writes);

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
        }

        saw::apply_writes(host, overworld, saw_writes);
        deployer_hooks::apply_writes(host, overworld, deployer_writes);
        crafter_hooks::apply_writes(host, overworld, crafter_writes);
        arm_hooks::apply_writes(host, overworld, arm_writes);
        vault_hooks::apply_writes(host, overworld, vault_writes);
        tank_hooks::apply_writes(host, overworld, tank_writes);
        carried_tools::apply_writes(host, overworld, tool_writes);
        contraptions::apply_writes(host, overworld, moving_writes);
        actuators::apply_writes(host, overworld, rope_writes);
        pipe_hooks::apply_writes(host, overworld, pipe_writes);
        spout_hooks::apply_writes(host, overworld, spout_writes);
        gearshifts::apply_writes(host, overworld, shift_writes);
        glue::answer(host, overworld, glue_requests);
        steam_hooks::apply_writes(host, overworld, steam_writes);
        packager_hooks::apply_writes(host, overworld, packager_writes);
        observers::apply_writes(host, overworld, watcher_writes);
        stock_hooks::apply_writes(host, overworld, stock_writes);
        let edits = state().lock().map(|mut st| std::mem::take(&mut st.filter_edits)).unwrap_or_default();
        filter_screen::apply(host, edits);
        frogport_hooks::apply_writes(host, overworld, frogport_writes);
        gauge_hooks::apply_writes(host, overworld, gauge_writes);
        fan_hooks::apply_writes(host, overworld, fan_writes);
        crusher::apply_writes(host, overworld, crusher_writes);
        basin_hooks::apply_writes(host, overworld, basin_writes);

        for (bpos, new_heat) in burner_state_updates {
            set_burner_heat(host, overworld, bpos, new_heat);
        }

        for ent in discards {
            let _ = ent.discard(host);
        }

        for (ent, stack) in stack_updates {
            if let Some(item_ent) = host.item_entity(ent) {
                let _ = item_ent.set_stack(host, stack);
            }
        }

        for (pos, made, motion) in spawns {
            if let Some(stack) = made.stack(&*host) {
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

        for (pos, from) in depot_sounds {
            let (sound, volume, pitch) = depots::insert_sound(from);
            sounds.push((sound, pos.map(|v| f64::from(v) + 0.5), volume, pitch));
        }
        for (snd, pos, vol, pitch) in sounds {
            let _ = overworld.play_sound(host, snd, pos, SoundSource::Blocks, vol, pitch);
        }
        contraptions::push_entities(host, overworld);
        let awards = state().lock().map(|mut st| std::mem::take(&mut st.awards)).unwrap_or_default();
        advancements::give(host, awards);
    }
}
