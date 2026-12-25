//! Windmill Bearings and sails: `WindmillBearingBlockEntity`, `MechanicalBearingBlockEntity`,
//! `BearingContraption` and `SailBlock`. The blocks of a turning windmill are out of the world,
//! as in Create, and kept here until it stops.
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use mod_api::*;

use crate::engine::contraption::windmill::{Config, RotationDirection, Windmill};
use crate::engine::contraption::{
    Adhesion, Assembly, BlockRules, CaptureError, CaptureView, Cell, DEFAULT_MAX_BLOCKS,
};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::sail::{self, FRAME, Sail, WHITE, WINDMILL_TAG};
use crate::funnels::{Slot, horizontal_angle};
use crate::tunnels::add;
use crate::{CreateState, belt_hooks::block_string, state};

pub const ID: &str = "create:windmill_bearing";
pub const DIRECTIONS: [&str; 2] = ["clockwise", "counter_clockwise"];
pub const HINT: (&str, &str) = (
    "Update Bearing",
    "_Right-click_ the bearing with an _empty_ _hand_ to _attach_ the structure you just built in \
     front of it.",
);
pub const ERROR_TITLE: &str = "This Contraption was unable to assemble:";

/// A block of a turning windmill, from the block in front of the bearing.
#[derive(Clone, Debug, PartialEq)]
pub struct Held {
    pub at: Pos,
    pub state: String,
    pub data: Option<Compound>,
}

pub struct Bearing {
    pub facing: Dir,
    pub mill: Windmill,
    pub direction: RotationDirection,
    pub sails: usize,
    pub blocks: Vec<Held>,
    /// `AssemblyException`, as the goggles show it.
    pub error: Option<String>,
    /// The angle before the last tick, and what that tick added.
    turned: (f32, f32),
    last_rpm: f32,
}

impl Bearing {
    pub fn new(facing: Dir) -> Self {
        Self {
            facing,
            mill: Windmill::default(),
            direction: RotationDirection::default(),
            sails: 0,
            blocks: Vec::new(),
            error: None,
            turned: (0.0, 0.0),
            last_rpm: 0.0,
        }
    }

    /// `getInterpolatedAngle`
    pub fn angle(&self, partial: f32) -> f32 {
        self.turned.0 + self.turned.1 * partial
    }

    pub fn set_direction(&mut self, index: i32) -> bool {
        let Some(direction) = RotationDirection::from_scroll_value(index) else { return false };
        let changed = self.direction != direction;
        self.direction = direction;
        if changed && self.mill.running() {
            self.mill.publish_generation(Some(self.sails), Config::default(), direction);
        }
        changed
    }

    pub fn restore(&mut self, running: bool, angle: f32) {
        self.mill = Windmill::restored(running, angle, 0.0, false);
        self.turned = (angle, 0.0);
        if running {
            self.mill.publish_generation(Some(self.sails), Config::default(), self.direction);
        }
    }

    /// Stops the windmill and hands over its blocks.
    fn stop(&mut self) -> Vec<Held> {
        self.mill.disassembled(false);
        self.turned = (0.0, 0.0);
        self.sails = 0;
        std::mem::take(&mut self.blocks)
    }

    fn start(&mut self, blocks: Vec<Held>, sails: usize) {
        self.error = None;
        self.blocks = blocks;
        self.sails = sails;
        self.mill.assembled(sails, Config::default(), self.direction);
        self.turned = (0.0, 0.0);
    }

    fn advance(&mut self, network_rpm: f32) {
        self.mill.speed_changed(self.last_rpm, network_rpm, false);
        self.last_rpm = network_rpm;
        let before = self.mill.angle();
        let rpm = self.mill.last_generated_rpm();
        self.mill.finish_tick(rpm, network_rpm, false);
        let step = if self.mill.running() && network_rpm != 0.0 { rpm * 0.3 } else { 0.0 };
        self.turned = (before, step);
    }

    fn reach(&self) -> f32 {
        self.blocks.iter().flat_map(|b| b.at).map(i32::abs).max().unwrap_or(0) as f32 * 1.5 + 3.0
    }
}

/// Blocks to put back into the world, from their anchor.
pub struct Landing {
    pub anchor: Pos,
    pub blocks: Vec<Held>,
}

#[derive(Default)]
pub struct Writes {
    lifts: Vec<Landing>,
    landings: Vec<Landing>,
}

// ---------------------------------------------------------------------------------------------
// Which blocks move
// ---------------------------------------------------------------------------------------------

fn id_of(state: &str) -> &str {
    state.split('[').next().unwrap_or(state)
}

fn prop<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    let (_, list) = state.strip_suffix(']')?.split_once('[')?;
    list.split(',').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

fn facing_of(state: &str) -> Option<Dir> {
    prop(state, "facing").map(crate::world_kinetics::dir_from_str)
}

pub fn sail_of(state: &str) -> Option<Sail> {
    Some(Sail { material: sail::material(id_of(state))?, facing: facing_of(state)? })
}

/// Create blocks that are nothing but their block state. Machines keep contents and settings
/// outside of it, which a windmill can't carry yet: it refuses them rather than losing those.
fn plain_create_block(name: &str) -> bool {
    const EXACT: [&str; 21] = [
        "sail_frame", "shaft", "cogwheel", "large_cogwheel", "gearbox", "metal_girder",
        "asurine", "crimsite", "limestone", "ochrum", "scorchia", "scoria", "veridium",
        "zinc_ore", "deepslate_zinc_ore", "copper_tiles", "copper_shingles", "rose_quartz_tiles",
        "small_rose_quartz_tiles", "framed_glass", "tiled_glass",
    ];
    const ENDS: [&str; 20] = [
        "_sail", "_casing", "_window", "_window_pane", "_glass", "_glass_pane", "_slab", "_stairs",
        "_wall", "_bricks", "_pillar", "_scaffolding", "_ladder", "_bars", "_block", "_door",
        "_trapdoor", "_tiles", "_shingles", "_encased_shaft",
    ];
    const STARTS: [&str; 4] = ["cut_", "polished_cut_", "layered_", "small_"];
    EXACT.contains(&name)
        || ENDS.iter().any(|e| name.ends_with(e))
        || STARTS.iter().any(|s| name.starts_with(s))
        || name.contains("_encased_") && name.ends_with("cogwheel")
}

fn is_torch(name: &str) -> bool {
    name.ends_with("torch")
}

fn is_button(name: &str) -> bool {
    name.ends_with("_button") || matches!(name, "lever" | "analog_lever")
}

fn is_diode(name: &str) -> bool {
    matches!(
        name,
        "repeater" | "comparator" | "pulse_repeater" | "pulse_extender" | "pulse_timer"
            | "powered_latch" | "powered_toggle_latch"
    )
}

fn is_rail(name: &str) -> bool {
    name == "rail" || name.ends_with("_rail")
}

fn is_carpet(name: &str) -> bool {
    name.ends_with("_carpet") && name != "moss_carpet" && name != "pale_moss_carpet"
}

/// `isBrittleFallback`, except for the tag.
fn brittle(state: &str) -> bool {
    let name = id_of(state).rsplit(':').next().unwrap_or("");
    prop(state, "hanging").is_some()
        || name.ends_with("ladder")
        || is_torch(name)
        || name.ends_with("_sign")
        || name.ends_with("_pressure_plate")
        || is_button(name)
        || is_diode(name)
        || is_rail(name)
        || name == "redstone_wire"
        || is_carpet(name)
        || name.ends_with("_belt_funnel")
}

/// `isBlockAttachedTowardsFallback`
fn attached(state: &str, side: Dir) -> bool {
    let name = id_of(state).rsplit(':').next().unwrap_or("");
    let facing = facing_of(state);
    let behind = facing.map(Dir::opposite) == Some(side);
    if let Some(sail) = sail_of(state) {
        return sail.attaches(side);
    }
    if name.ends_with("ladder") || name.contains("wall_torch") || name.ends_with("_wall_torch") {
        return behind;
    }
    if name.ends_with("_wall_sign") {
        return behind;
    }
    if name.ends_with("_door") {
        return side == Dir::Down || side == Dir::Up && prop(state, "half") == Some("lower");
    }
    if name.ends_with("_bed") {
        let towards = if prop(state, "part") == Some("head") { facing.map(Dir::opposite) } else { facing };
        return towards == Some(side);
    }
    if name == "redstone_link" || name == "hand_crank" || name == "nozzle" {
        return behind;
    }
    if is_button(name) {
        return match prop(state, "face") {
            Some("ceiling") => side == Dir::Up,
            Some("floor") => side == Dir::Down,
            _ => behind,
        };
    }
    if let Some(hanging) = prop(state, "hanging") {
        return side == if hanging == "true" { Dir::Up } else { Dir::Down };
    }
    if name == "bell" {
        return match prop(state, "attachment") {
            Some("floor") => side == Dir::Down,
            Some("ceiling") => side == Dir::Up,
            _ => facing == Some(side),
        };
    }
    let on_floor = name.ends_with("_sign") && !name.ends_with("_hanging_sign")
        || name.ends_with("_pressure_plate")
        || name == "flower_pot"
        || name.starts_with("potted_")
        || is_diode(name)
        || name == "redstone_wire"
        || is_carpet(name)
        || is_torch(name)
        || is_rail(name);
    on_floor && side == Dir::Down
}

/// `ChestBlock.getConnectedDirection`
fn chest_half(state: &str) -> Option<Dir> {
    let facing = facing_of(state)?;
    let clockwise = match facing {
        Dir::North => Dir::East,
        Dir::East => Dir::South,
        Dir::South => Dir::West,
        Dir::West => Dir::North,
        _ => return None,
    };
    match prop(state, "type")? {
        "left" => Some(clockwise),
        "right" => Some(clockwise.opposite()),
        _ => None,
    }
}

struct View<'a> {
    host: &'a dyn Host,
    level: LevelRef,
}

impl View<'_> {
    fn at(&self, pos: Pos) -> Option<(BlockState, String)> {
        let state = self.level.block_state(self.host, pos)?;
        Some((state, self.host.block_state_string(state)?))
    }

    fn tagged(&self, state: BlockState, tag: &str) -> bool {
        self.host.block_in_tag(state.block(), tag).unwrap_or(false)
    }

    /// `BlockMovementChecksImpl`. `None` for blocks that stay where they are.
    fn rules(&self, pos: Pos, state: BlockState, text: &str) -> Option<BlockRules> {
        let blocks = self.host.block_states();
        if blocks.is_air(state).unwrap_or(false) {
            return None;
        }
        let brittle = brittle(text) || self.tagged(state, "create:brittle");
        if !brittle && !self.tagged(state, "create:movable_empty_collider") {
            let shape = self.level.block_shape(self.host, state, pos, BlockShapeKind::Collision);
            if shape.is_none_or(|s| s.is_empty()) || blocks.replaceable(state).unwrap_or(false) {
                return None;
            }
        }
        let id = id_of(text);
        let reaction = blocks.push_reaction(state);
        let movable = blocks.destroy_speed(state).is_some_and(|s| s != -1.0)
            && !self.tagged(state, "c:relocation_not_supported")
            && !matches!(
                id,
                "minecraft:obsidian" | "minecraft:crying_obsidian" | "minecraft:respawn_anchor"
                    | "minecraft:reinforced_deepslate"
            )
            && (id == "minecraft:grindstone" || reaction != Some(PushReaction::Immoveable));
        let sail = sail_of(text);
        Some(BlockRules {
            movable,
            brittle,
            push_only: reaction == Some(PushReaction::Push),
            adhesion: match id {
                "minecraft:slime_block" => Adhesion::Slime,
                "minecraft:honey_block" => Adhesion::Honey,
                _ => Adhesion::None,
            },
            attached: Dir::ALL.map(|side| attached(text, side)),
            unsupported_faces: Dir::ALL.map(|side| match sail {
                Some(sail) => !sail.attaches(side),
                None => brittle,
            }),
        })
    }
}

impl CaptureView for View<'_> {
    type Block = Held;

    fn inspect(&self, pos: Pos) -> Cell {
        if !(-64..320).contains(&pos[1]) {
            return Cell::OutsideWorld;
        }
        match self.at(pos) {
            None => Cell::Unloaded,
            Some((state, text)) => self.rules(pos, state, &text).map_or(Cell::Empty, Cell::Block),
        }
    }

    fn snapshot(&self, pos: Pos) -> Option<Held> {
        let (state, text) = self.at(pos)?;
        if let Some(name) = id_of(&text).strip_prefix("create:")
            && !plain_create_block(name)
        {
            return None;
        }
        let data = if self.host.block_states().has_block_entity(state)? {
            // A block entity that can't be read would come back empty.
            Some(self.host.block_entity(self.level, pos)?.data(self.host)?)
        } else {
            None
        };
        Some(Held { at: pos, state: text, data })
    }

    fn glued(&self, _: Pos, _: Dir) -> bool {
        false
    }

    fn expand(&self, pos: Pos, _: Option<Dir>) -> Result<Vec<Pos>, CaptureError> {
        let half = self.at(pos).and_then(|(_, text)| chest_half(&text));
        Ok(half.map(|side| add(pos, side.vector())).into_iter().collect())
    }
}

/// `BearingContraption.assemble`
fn assemble(host: &dyn Host, level: LevelRef, pos: Pos, facing: Dir) -> Result<(Vec<Held>, usize), String> {
    let view = View { host, level };
    let anchor = add(pos, facing.vector());
    let found = Assembly::capture(&view, anchor, Some(pos), None, DEFAULT_MAX_BLOCKS).map_err(|e| match e {
        CaptureError::Immovable(p) | CaptureError::Unsupported(p) => {
            let name = view.at(p).map(|(_, text)| crate::recipes::display_item_name(id_of(&text)));
            let [x, y, z] = p;
            format!("Unmovable Block ({}) at [{x},{y},{z}]", name.unwrap_or_default())
        }
        CaptureError::Unloaded([x, y, z]) => format!("The Block at [{x},{y},{z}] was not in a loaded chunk"),
        CaptureError::TooLarge { limit } => format!(
            "There are too many Blocks included in the contraption.\nThe configured maximum is: {limit}"
        ),
        CaptureError::CoordinateOverflow => "The structure leaves the world".to_owned(),
    })?;
    let sails = found
        .blocks()
        .iter()
        .filter(|(_, held)| {
            let key = host.block_key(id_of(&held.state));
            key.is_some_and(|k| host.block_in_tag(k, WINDMILL_TAG).unwrap_or(false))
        })
        .count();
    if let Err(few) = Config::default().check_sails(sails) {
        return Err(format!(
            "Attached structure does not include enough sail-like blocks: {}\nA minimum of {} are required",
            few.found, few.required
        ));
    }
    let blocks = found.blocks().iter().map(|(at, held)| Held { at: *at, ..held.clone() }).collect();
    Ok((blocks, sails))
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, facing: Option<Dir>) {
    let mills = &mut st.storage.windmills;
    match (mills.get_mut(&pos), facing) {
        (None, None) => {}
        (None, Some(facing)) => {
            mills.insert(pos, Bearing::new(facing));
        }
        (Some(old), facing) if facing != Some(old.facing) => {
            let anchor = add(pos, old.facing.vector());
            let blocks = old.stop();
            match facing {
                Some(facing) => old.facing = facing,
                None => {
                    mills.remove(&pos);
                }
            }
            if !blocks.is_empty() {
                st.windmill_landings.push(Landing { anchor, blocks });
            }
        }
        _ => {}
    }
}

pub fn tick(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    writes.landings.append(&mut st.windmill_landings);
    let CreateState { storage, kinetics, .. } = st;
    for (&pos, bearing) in &mut storage.windmills {
        if bearing.mill.take_assembly_request() {
            match assemble(host, level, pos, bearing.facing) {
                Ok((blocks, sails)) => {
                    let anchor = add(pos, bearing.facing.vector());
                    writes.lifts.push(Landing { anchor, blocks: blocks.clone() });
                    bearing.start(blocks, sails);
                }
                Err(error) => bearing.error = Some(error),
            }
        }
        kinetics.set_windmill_rpm(pos, if bearing.mill.running() { bearing.mill.last_generated_rpm() } else { 0.0 });
        bearing.advance(kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm));
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for lift in writes.lifts {
        lift_blocks(host, level, &lift);
    }
    for landing in writes.landings {
        land_blocks(host, level, landing);
    }
}

fn is_brittle(host: &dyn Host, state: &str) -> bool {
    let tagged = host.block_key(id_of(state)).and_then(|k| host.block_in_tag(k, "create:brittle"));
    brittle(state) || tagged.unwrap_or(false)
}

/// `Contraption.removeBlocksFromWorld`
fn lift_blocks(host: &mut dyn ServerHost, level: LevelRef, lift: &Landing) {
    let (Some(air), Some(water)) =
        (host.block_state_id("minecraft:air"), host.block_state_id("minecraft:water"))
    else {
        return;
    };
    let flags = BlockUpdateFlags::MOVE_BY_PISTON
        | BlockUpdateFlags::SUPPRESS_DROPS
        | BlockUpdateFlags::KNOWN_SHAPE
        | BlockUpdateFlags::CLIENTS
        | BlockUpdateFlags::SKIP_BLOCK_ENTITY_SIDE_EFFECTS;
    let (first, rest): (Vec<&Held>, Vec<&Held>) =
        lift.blocks.iter().partition(|b| is_brittle(&*host, &b.state));
    for held in first.into_iter().chain(rest) {
        let left = if prop(&held.state, "waterlogged") == Some("true") { water } else { air };
        let _ = level.set_block(host, add(lift.anchor, held.at), left, flags);
    }
    for held in &lift.blocks {
        if let Some(was) = host.block_state_id(&held.state) {
            let _ = level.update_neighbors(host, add(lift.anchor, held.at), was, NeighbourUpdate::Neighbours);
        }
    }
    sound(host, level, lift.anchor, "minecraft:block.wooden_trapdoor.open", 0.5, 0.5);
    sound(host, level, lift.anchor, "minecraft:block.chest.open", 0.045, 0.74);
}

fn sound(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, name: &str, volume: f32, pitch: f32) {
    let at = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, name, at, SoundSource::Blocks, volume, pitch);
}

/// `Contraption.addBlocksToWorld`: a windmill always goes back to where it was built.
fn land_blocks(host: &mut dyn ServerHost, level: LevelRef, landing: Landing) {
    let (last, first): (Vec<Held>, Vec<Held>) =
        landing.blocks.into_iter().partition(|b| is_brittle(&*host, &b.state));
    let flags =
        BlockUpdateFlags::MOVE_BY_PISTON | BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
    for held in first.into_iter().chain(last) {
        let pos = add(landing.anchor, held.at);
        let old = level.block_state(host, pos);
        let old_text = old.and_then(|b| host.block_state_string(b)).unwrap_or_default();
        let mut text = held.state.clone();
        if prop(&text, "waterlogged").is_some() {
            let wet = old_text.starts_with("minecraft:water[level=0") || old_text == "minecraft:water";
            let (from, to) = if wet { ("=false", "=true") } else { ("=true", "=false") };
            text = text.replace(&format!("waterlogged{from}"), &format!("waterlogged{to}"));
        }
        let Some(state) = host.block_state_id(&text) else { continue };
        if let Some(old) = old.filter(|_| !old_text.ends_with("air")) {
            let solid = |host: &dyn Host, s| {
                level.block_shape(host, s, pos, BlockShapeKind::Collision).is_some_and(|b| !b.is_empty())
            };
            let unbreakable = host.block_states().destroy_speed(old) == Some(-1.0);
            if unbreakable || !solid(host, state) && solid(host, old) {
                let _ = level.block_break_effect(host, pos, state);
                if let Some(stack) = crate::make_stack(host, id_of(&text), 1) {
                    let [x, y, z] = pos.map(|v| f64::from(v) + 0.5);
                    let _ = level.spawn_item_with_motion(host, x, y, z, stack, [0.0, 0.2, 0.0], 10);
                }
                continue;
            }
            let _ = level.destroy_block(host, pos, true, None, false);
        }
        let _ = level.set_block(host, pos, state, flags);
        if let Some(data) = held.data
            && let Some(entity) = host.block_entity(level, pos)
            && let Err(error) = entity.replace_data(host, data)
        {
            eprintln!("create: {text} at {pos:?} lost what it held: {error:?}");
        }
    }
    sound(host, level, landing.anchor, "minecraft:block.iron_trapdoor.close", 0.35, 0.75);
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// The value box with the direction.
    Direction,
    Toggle,
    PlaceSail,
    /// Shears or a dye, and what the sail turns into.
    Repaint(&'static str),
}

/// `IBearingBlockEntity.getMovementModeSlot`
pub fn slot(facing: Dir, side: Dir) -> Option<Slot> {
    if side.axis() == facing.axis() {
        return None;
    }
    let (out, front) = (side.vector(), facing.vector());
    let vertical = side.axis() == Axis::Y;
    Some(Slot {
        centre: std::array::from_fn(|i| 0.5 + (out[i] as f32 * 7.5 - front[i] as f32 * 2.0) / 16.0),
        y_rot: if vertical { horizontal_angle(facing) } else { horizontal_angle(side) + 180.0 },
        x_rot: match side {
            Dir::Up => 90.0,
            Dir::Down => 270.0,
            _ => 0.0,
        },
    })
}

pub fn classify(
    text: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<Click> {
    if sneaking {
        return None;
    }
    if id_of(text) == ID {
        let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
        let on_slot = slot(facing_of(text)?, face).is_some_and(|s| crate::tunnels::hits(s, local));
        if on_slot && held != Some("create:wrench") {
            return Some(Click::Direction);
        }
        return held.is_none().then_some(Click::Toggle);
    }
    let sail = sail_of(text)?;
    match held? {
        FRAME | WHITE => Some(Click::PlaceSail),
        "minecraft:shears" => Some(Click::Repaint(FRAME)),
        _ if sail.material == FRAME => None,
        dye => sail::canvas_for_dye(dye).map(Click::Repaint),
    }
}

/// `BlockState.canBeReplaced`
pub fn is_free(host: &dyn Host, level: LevelRef, pos: Pos) -> bool {
    let state = level.block_state(host, pos);
    state.is_some_and(|s| host.block_states().replaceable(s).unwrap_or(false))
}

/// Where the next sail goes: `SailBlock.PlacementHelper`.
pub fn next_sail(host: &dyn Host, level: LevelRef, text: &str, pos: Pos, hit: [f64; 3]) -> Option<(Pos, Dir)> {
    let sail = sail_of(text)?;
    let free = sail.adjacent(pos, hit).find(|p| is_free(host, level, *p))?;
    Some((free, sail.facing))
}

#[allow(clippy::too_many_arguments)]
pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    text: &str,
    held: Option<&str>,
    hit: [f64; 3],
    player: u128,
    click: Click,
) {
    match click {
        // The client opens the board and sends what was chosen.
        Click::Direction => {}
        Click::Toggle => {
            if let Ok(mut st) = state().lock()
                && let Some(bearing) = st.storage.windmills.get_mut(&pos)
                && bearing.mill.toggle()
            {
                let landing =
                    Landing { anchor: add(pos, bearing.facing.vector()), blocks: bearing.stop() };
                st.windmill_landings.push(landing);
            }
        }
        Click::PlaceSail => {
            let (Some((at, facing)), Some(item)) = (next_sail(&*host, level, text, pos, hit), held) else {
                return;
            };
            if crate::belt_hooks::set_state(host, level, at, &format!("{item}[facing={}]", facing.name())) {
                crate::consume_held_in_survival(host, player, item);
                sound(host, level, at, "minecraft:block.scaffolding.place", 1.0, 0.8);
            }
        }
        Click::Repaint(target) => {
            let Some(sail) = sail_of(text) else { return };
            let changed = sail::repaint(sail, target, pos, hit, |p| {
                block_string(&*host, level, p).and_then(|s| sail_of(&s))
            });
            for p in changed {
                let new = format!("{target}[facing={}]", sail.facing.name());
                crate::belt_hooks::set_state(host, level, p, &new);
            }
            if target == FRAME {
                sound(host, level, pos, "minecraft:entity.sheep.shear", 1.0, 1.0);
            } else {
                let roll = (pos[0] ^ pos[1] ^ pos[2]).rem_euclid(5) as f32 / 5.0;
                sound(host, level, pos, "minecraft:item.dye.use", 1.0, 1.1 - roll * 0.2);
            }
        }
    }
}

/// The bearing whose value box is under the crosshair, and the side it is on.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<(Pos, Dir, Dir)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = host.crosshair_target()? else {
        return None;
    };
    let text = host.block_state_string(state).filter(|s| id_of(s) == ID)?;
    let pos = [pos.x, pos.y, pos.z];
    let (facing, side) = (facing_of(&text)?, Dir::from_vector(hit.face)?);
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    crate::tunnels::hits(slot(facing, side)?, local).then_some((pos, facing, side))
}

// ---------------------------------------------------------------------------------------------
// Parts
// ---------------------------------------------------------------------------------------------

/// `SailBlock.fallOn` and `bounce`, for sails with canvas.
struct SailPart;

impl BlockPart for SailPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::FallOn), Some(HookId::BounceRestitution)]
    }

    fn fall_on(&self, _: &mut dyn LevelRandomHost, event: &mut FallOnEvent<'_>) {
        event.damage = 0.0;
    }

    fn bounce_restitution(&self, _: LevelSide, event: &mut BounceRestitutionEvent<'_>) {
        event.factor = 0.26;
    }
}

struct TurningBlocks;

#[horizon_mod]
impl BlockPart for TurningBlocks {}

#[horizon_mod]
impl BlockEntityPart for TurningBlocks {
    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let Ok(st) = state().lock() else { return };
        let Some(bearing) = st.storage.windmills.get(&event.pos).filter(|b| b.mill.running()) else {
            return;
        };
        draw_turning(host, event.pos, bearing, event.draw);
    }

    fn block_entity_render_bounding_box(
        &self,
        _host: &dyn ClientHost,
        event: &mut BlockEntityRenderBoundingBoxEvent<'_>,
    ) {
        if let Ok(st) = state().lock()
            && let Some(bearing) = st.storage.windmills.get(&event.pos)
        {
            let reach = bearing.reach();
            *event.bounds = [-reach, -reach, -reach, 1.0 + reach, 1.0 + reach, 1.0 + reach];
        }
    }

    fn block_entity_view_distance(&self, _host: &dyn ClientHost, event: &mut BlockEntityViewDistanceEvent<'_>) {
        if event.block == ID {
            event.distance = 256.0;
        }
    }
}

fn draw_turning(host: &dyn ClientHost, pos: Pos, bearing: &Bearing, draw: &mut dyn BlockEntityDrawContext) {
    let level = host.client_session().client_level();
    let front = bearing.facing.vector().map(|v| v as f32);
    let axis = front.map(f32::abs);
    let degrees = bearing.angle(draw.partial());
    let (s, c) = degrees.to_radians().sin_cos();
    let mut lights: HashMap<Pos, u32> = HashMap::new();
    draw.push();
    draw.translate(front);
    draw.rotate_about(axis, degrees, [0.5; 3]);
    for held in &bearing.blocks {
        // The light where the block is now.
        let [x, y, z] = held.at.map(|v| v as f32);
        let turned = match bearing.facing.axis() {
            Axis::X => [x, y * c - z * s, y * s + z * c],
            Axis::Y => [x * c + z * s, y, z * c - x * s],
            Axis::Z => [x * c - y * s, x * s + y * c, z],
        };
        let cell: Pos = std::array::from_fn(|i| pos[i] + (front[i] + turned[i]).round() as i32);
        let light = *lights.entry(cell).or_insert_with(|| crate::render::packed_light(host, level, cell));
        let id = id_of(&held.state);
        let Some(key) = host.block_key(id) else { continue };
        let list = held.state.strip_suffix(']').and_then(|s| s.split_once('[')).map_or("", |(_, l)| l);
        let properties: Vec<(&str, &str)> = list.split(',').filter_map(|p| p.split_once('=')).collect();
        draw.push();
        draw.translate([x, y, z]);
        draw.set_light(light);
        draw.block(key, &properties);
        draw.pop();
    }
    draw.pop();
}

pub fn register(registrar: &mut dyn Registrar) {
    let kind = registrar.declare_block_entity_type("windmill_bearing", vec![ID.to_owned()]);
    if let Err(error) = registrar.attach_block_entity_part(&kind, "create_windmill", Arc::new(TurningBlocks)) {
        eprintln!("[create] turning windmills are not drawn: {error:?}");
    }
    let part: Arc<dyn BlockPart> = Arc::new(SailPart);
    for id in sails().filter(|id| *id != FRAME) {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_sail", Arc::clone(&part));
    }
}

pub fn sails() -> impl Iterator<Item = &'static str> {
    const DYES: [&str; 16] = [
        "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray",
        "cyan", "purple", "blue", "brown", "green", "red", "black",
    ];
    let canvas = DYES.into_iter().filter_map(|d| sail::canvas_for_dye(&format!("minecraft:{d}_dye")));
    std::iter::once(FRAME).chain(canvas)
}

pub type Windmills = BTreeMap<Pos, Bearing>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blocks_hang_on_as_in_create() {
        assert!(attached("create:white_sail[facing=north]", Dir::East));
        assert!(!attached("create:white_sail[facing=north]", Dir::South));
        assert!(attached("minecraft:wall_torch[facing=north]", Dir::South));
        assert!(attached("minecraft:torch", Dir::Down));
        assert!(attached("minecraft:lantern[hanging=true,waterlogged=false]", Dir::Up));
        assert!(attached("minecraft:oak_door[facing=east,half=lower]", Dir::Up));
        assert!(!attached("minecraft:oak_planks", Dir::Down));
        assert!(brittle("minecraft:lever[face=floor,facing=north,powered=false]"));
        assert!(!brittle("minecraft:oak_planks"));
        assert_eq!(chest_half("minecraft:chest[facing=north,type=left]"), Some(Dir::East));
        assert_eq!(chest_half("minecraft:chest[facing=north,type=single]"), None);
    }

    #[test]
    fn machines_with_contents_stay_put() {
        for name in ["item_vault", "belt", "andesite_funnel", "depot", "creative_motor", "windmill_bearing"] {
            assert!(!plain_create_block(name), "{name}");
        }
        for name in ["white_sail", "sail_frame", "andesite_casing", "shaft", "brass_encased_cogwheel"] {
            assert!(plain_create_block(name), "{name}");
        }
    }

    #[test]
    fn a_windmill_turns_by_its_sails_and_direction() {
        let mut b = Bearing::new(Dir::North);
        let held = Held { at: [0; 3], state: "create:white_sail[facing=north]".into(), data: None };
        assert!(!b.mill.toggle());
        assert!(b.mill.take_assembly_request());
        b.start(vec![held], 24);
        assert_eq!(b.mill.last_generated_rpm(), 3.0);
        b.advance(3.0);
        b.advance(3.0);
        assert!((b.angle(0.5) - 1.35).abs() < 1e-4);
        // An overstressed network holds it.
        b.advance(0.0);
        assert_eq!(b.angle(0.0), b.angle(1.0));
        assert!(b.set_direction(1));
        assert_eq!(b.mill.last_generated_rpm(), -3.0);
        assert!(b.mill.toggle());
        assert_eq!(b.stop().len(), 1);
        assert!(!b.mill.running());
    }

    #[test]
    fn the_value_box_is_beside_the_front() {
        assert!(slot(Dir::North, Dir::South).is_none());
        let s = slot(Dir::North, Dir::Up).unwrap();
        assert_eq!(s.centre, [0.5, 0.96875, 0.625]);
        let hit = Some(Click::Direction);
        let at = [0.5, 0.97, 0.62];
        assert_eq!(classify("create:windmill_bearing[facing=north]", [0; 3], None, false, Dir::Up, at), hit);
        let front = [0.5, 0.5, 0.0];
        let toggle = classify("create:windmill_bearing[facing=north]", [0; 3], None, false, Dir::North, front);
        assert_eq!(toggle, Some(Click::Toggle));
    }
}
