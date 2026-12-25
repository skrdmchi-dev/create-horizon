//! Windmill Bearings and sails: `WindmillBearingBlockEntity`, `MechanicalBearingBlockEntity`,
//! `BearingContraption` and `SailBlock`. The blocks of a turning windmill are out of the world,
//! as in Create, and kept here until it stops.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use mod_api::*;

use crate::engine::contraption::bearing::{self, Mode, TickAction};
use crate::engine::contraption::glue::Volume;
use crate::engine::contraption::windmill::{Config, RotationDirection, Windmill};
use crate::engine::contraption::{
    Adhesion, Assembly, BlockRules, CaptureError, CaptureView, Cell, DEFAULT_MAX_BLOCKS, QuarterTurn, Rotation,
};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::sail::{self, FRAME, Sail, WHITE, WINDMILL_TAG};
use crate::funnels::{Slot, horizontal_angle};
use crate::tunnels::add;
use crate::{CreateState, belt_hooks::block_string, replace_prop_in_state_str as with, state};

pub const ID: &str = "create:windmill_bearing";
pub const MECHANICAL: &str = "create:mechanical_bearing";
/// `IControlContraption.RotationMode`: the icons and names.
pub const MODES: [(&str, &str); 3] = [
    ("rotate_place", "Always Place when Stopped"),
    ("rotate_place_returned", "Only Place near Initial Angle"),
    ("rotate_never_place", "Only Place when Anchor Destroyed"),
];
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

/// What a Mechanical Bearing has in place of a windmill's generator.
#[derive(Default)]
pub struct Mechanical {
    core: bearing::Bearing,
    mode: Mode,
    /// The speed of the last tick, without and with overstress.
    seen: (f32, f32),
}

pub fn is_bearing(id: &str) -> bool {
    id == ID || id == MECHANICAL
}

pub struct Bearing {
    pub facing: Dir,
    pub mech: Option<Mechanical>,
    pub mill: Windmill,
    pub direction: RotationDirection,
    pub sails: usize,
    pub blocks: Vec<Held>,
    /// The glue between them, from the same block.
    pub glue: Vec<Volume>,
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
            mech: None,
            mill: Windmill::default(),
            direction: RotationDirection::default(),
            sails: 0,
            blocks: Vec::new(),
            glue: Vec::new(),
            error: None,
            turned: (0.0, 0.0),
            last_rpm: 0.0,
        }
    }

    pub fn mechanical(facing: Dir) -> Self {
        Self { mech: Some(Mechanical::default()), ..Self::new(facing) }
    }

    pub fn running(&self) -> bool {
        self.mech.as_ref().map_or(self.mill.running(), |m| m.core.running())
    }

    /// What the value box is set to: the movement mode, or the direction of a windmill.
    pub fn setting(&self) -> i32 {
        self.mech.as_ref().map_or(self.direction as i32, |m| m.mode as i32)
    }

    pub fn set_setting(&mut self, index: i32) -> bool {
        let Some(mech) = &mut self.mech else { return self.set_direction(index) };
        let mode = match index {
            0 => Mode::Place,
            1 => Mode::PlaceReturned,
            2 => Mode::NeverPlace,
            _ => return false,
        };
        std::mem::replace(&mut mech.mode, mode) != mode
    }

    pub fn seen_speed(&self) -> (f32, f32) {
        self.mech.as_ref().map_or((0.0, 0.0), |m| m.seen)
    }

    pub fn saw_speed(&mut self, theoretical: f32, effective: f32) {
        if let Some(mech) = &mut self.mech {
            mech.seen = (theoretical, effective);
        }
    }

    pub fn sequence_left(&self) -> Option<f64> {
        self.mech.as_ref()?.core.sequence_left()
    }

    pub fn resume_sequence(&mut self, left: Option<f64>) {
        if let Some(mech) = &mut self.mech {
            mech.core.resume_sequence(left);
        }
    }

    /// True to put the structure back at once.
    fn toggle(&mut self) -> bool {
        self.mech.as_mut().map_or_else(|| self.mill.toggle(), |m| m.core.toggle())
    }

    /// `getInterpolatedAngle`
    pub fn angle(&self, partial: f32) -> f32 {
        self.turned.0 + self.turned.1 * partial
    }

    fn set_direction(&mut self, index: i32) -> bool {
        let Some(direction) = RotationDirection::from_scroll_value(index) else { return false };
        let changed = self.direction != direction;
        self.direction = direction;
        if changed && self.mill.running() {
            self.mill.publish_generation(Some(self.sails), Config::default(), direction);
        }
        changed
    }

    pub fn restore(&mut self, running: bool, angle: f32) {
        if let Some(mech) = &mut self.mech {
            mech.core = bearing::Bearing::resume(angle);
            self.turned = (angle, 0.0);
            return;
        }
        self.mill = Windmill::restored(running, angle, 0.0, false);
        self.turned = (angle, 0.0);
        if running {
            self.mill.publish_generation(Some(self.sails), Config::default(), self.direction);
        }
    }

    /// Stops the bearing at `pos` and hands over its blocks. A windmill goes back to where it was
    /// built, a Mechanical Bearing's structure stays turned to the nearest quarter.
    fn stop(&mut self, pos: Pos) -> Landing {
        let anchor = add(pos, self.facing.vector());
        let mut turn = QuarterTurn::IDENTITY;
        if let Some(mech) = &mut self.mech {
            let turned = Rotation::new(anchor, self.facing.axis(), mech.core.angle());
            turn = turned.map_or(turn, Rotation::snapped);
            mech.core.disassembled();
        } else {
            self.mill.disassembled(false);
        }
        self.turned = (0.0, 0.0);
        self.sails = 0;
        let (blocks, glue) = (std::mem::take(&mut self.blocks), std::mem::take(&mut self.glue));
        Landing { anchor, blocks, glue, turn }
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
    pub glue: Vec<Volume>,
    pub turn: QuarterTurn,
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

/// The world as contraptions and glue see it.
pub struct View<'a> {
    host: &'a dyn Host,
    level: LevelRef,
    glue: &'a [Volume],
    /// The glue that held something together so far.
    used: RefCell<BTreeSet<usize>>,
}

impl<'a> View<'a> {
    pub fn new(host: &'a dyn Host, level: LevelRef, glue: &'a [Volume]) -> Self {
        Self { host, level, glue, used: RefCell::default() }
    }

    pub fn text(&self, pos: Pos) -> Option<String> {
        self.at(pos).map(|(_, text)| text)
    }

    /// `BlockMovementChecks.isMovementNecessary`
    pub fn moves(&self, pos: Pos) -> bool {
        matches!(self.inspect(pos), Cell::Block(_))
    }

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
            let shape = self.level.block_shape(self.host, state, pos, BlockShapeKind::Collision)
                // A client only knows the shapes in its world.
                .or_else(|| crate::chute_hooks::block_boxes(self.host, self.level, pos));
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
        // The moving end of these holds nothing.
        let faces_only = matches!(id, MECHANICAL | "create:mechanical_drill" | "create:mechanical_saw");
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
                None => brittle || faces_only && facing_of(text) == Some(side),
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

    /// `SuperGlueEntity.isGlued`
    fn glued(&self, pos: Pos, side: Dir) -> bool {
        let mut used = self.used.borrow_mut();
        if used.iter().any(|&i| self.glue[i].glues(pos, side)) {
            return true;
        }
        let found = self.glue.iter().position(|v| v.glues(pos, side));
        used.extend(found);
        found.is_some()
    }

    fn expand(&self, pos: Pos, _: Option<Dir>) -> Result<Vec<Pos>, CaptureError> {
        let half = self.at(pos).and_then(|(_, text)| chest_half(&text));
        Ok(half.map(|side| add(pos, side.vector())).into_iter().collect())
    }
}

/// A structure ready to move.
struct Found {
    blocks: Vec<Held>,
    sails: usize,
    glue: Vec<Volume>,
    /// The glue it takes out of the world.
    used: BTreeSet<usize>,
}

/// `BearingContraption.assemble`
fn assemble(
    host: &dyn Host,
    level: LevelRef,
    pos: Pos,
    facing: Dir,
    windmill: bool,
    glue: &[Volume],
) -> Result<Option<Found>, String> {
    let view = View::new(host, level, glue);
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
    if windmill && let Err(few) = Config::default().check_sails(sails) {
        return Err(format!(
            "Attached structure does not include enough sail-like blocks: {}\nA minimum of {} are required",
            few.found, few.required
        ));
    }
    let blocks: Vec<Held> = found.blocks().iter().map(|(at, held)| Held { at: *at, ..held.clone() }).collect();
    if blocks.is_empty() {
        return Ok(None);
    }
    let used = view.used.take();
    let local = |&i: &usize| glue[i].relative_to(anchor)?.fit_to(blocks.iter().map(|b| b.at));
    let glue = used.iter().filter_map(local).collect();
    Ok(Some(Found { blocks, sails, glue, used }))
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, block: Option<(Dir, bool)>) {
    let mills = &mut st.storage.windmills;
    let new = |(facing, mechanical)| if mechanical { Bearing::mechanical(facing) } else { Bearing::new(facing) };
    match (mills.get_mut(&pos), block) {
        (None, None) => {}
        (None, Some(block)) => {
            mills.insert(pos, new(block));
        }
        (Some(old), block) if block != Some((old.facing, old.mech.is_some())) => {
            let landing = old.stop(pos);
            match block {
                Some((facing, mechanical)) if mechanical == old.mech.is_some() => old.facing = facing,
                Some(block) => *old = new(block),
                None => {
                    mills.remove(&pos);
                }
            }
            if !landing.blocks.is_empty() {
                st.windmill_landings.push(landing);
            }
        }
        _ => {}
    }
}

pub fn tick(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    writes.landings.append(&mut st.windmill_landings);
    let CreateState { storage, kinetics, saves, tick_counter, .. } = st;
    let crate::recipes::MachineStorage { windmills, glue, .. } = storage;
    for (&pos, bearing) in windmills {
        let anchor = add(pos, bearing.facing.vector());
        let mut lift = |found: &mut Found, glue: &mut Vec<Volume>| {
            for i in std::mem::take(&mut found.used).into_iter().rev() {
                glue.remove(i);
            }
            let blocks = found.blocks.clone();
            writes.lifts.push(Landing { anchor, blocks, glue: Vec::new(), turn: QuarterTurn::IDENTITY });
        };
        if let Some(mech) = &mut bearing.mech {
            let (theoretical, rpm) = kinetics.nodes.get(&pos).map_or((0.0, 0.0), |n| (n.theoretical, n.rpm));
            if theoretical != 0.0 {
                saves.woke(pos);
            } else if saves.is_waking(pos, *tick_counter) {
                // The shafts of a loaded world turn a moment later.
                continue;
            }
            if mech.seen != (theoretical, rpm) {
                // What is left to turn for a Sequenced Gearshift.
                let context = kinetics.nodes.get(&pos).and_then(|n| n.shift.context);
                let angle = context.filter(|c| c.kind == crate::sequenced_gearshift::Kind::TurnAngle);
                mech.core.speed_changed(mech.seen.1, rpm, false, angle.map(|c| c.effective(theoretical)));
                mech.seen = (theoretical, rpm);
            }
            let mut found = Ok(None);
            let action = mech.core.tick(theoretical, rpm, mech.mode, false, || {
                found = assemble(host, level, pos, bearing.facing, false, glue);
                matches!(found, Ok(Some(_)))
            });
            // Drawn a tick behind, from the angle before to the one now.
            let step = if mech.core.running() { rpm * 0.3 } else { 0.0 };
            bearing.turned = (mech.core.angle() - step, step);
            match found {
                Ok(Some(mut found)) => {
                    lift(&mut found, glue);
                    bearing.error = None;
                    bearing.sails = found.sails;
                    (bearing.blocks, bearing.glue) = (found.blocks, found.glue);
                }
                Ok(None) => {}
                Err(error) => bearing.error = Some(error),
            }
            if action == TickAction::Disassemble {
                writes.landings.push(bearing.stop(pos));
            }
            continue;
        }
        if bearing.mill.take_assembly_request() {
            match assemble(host, level, pos, bearing.facing, true, glue) {
                Ok(Some(mut found)) => {
                    lift(&mut found, glue);
                    bearing.start(found.blocks, found.sails);
                    bearing.glue = found.glue;
                }
                Ok(None) => {}
                Err(error) => bearing.error = Some(error),
            }
        }
        kinetics.set_windmill_rpm(pos, if bearing.mill.running() { bearing.mill.last_generated_rpm() } else { 0.0 });
        bearing.advance(kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm));
    }
    for landing in &writes.landings {
        glue.extend(landing.glue.iter().filter_map(|v| v.place(landing.anchor, landing.turn)));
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

/// `StructureTransform.apply`
fn turned(blocks: &BlockStates<'_>, host: &dyn Host, pos: Pos, text: &str, turn: QuarterTurn) -> String {
    let (axis, steps) = turn.parts();
    if steps == 0 {
        return text.to_owned();
    }
    let name = id_of(text).rsplit(':').next().unwrap_or("");
    let quarter = |rotation| {
        let state = blocks.rotated(host.block_state_id(text)?, pos, rotation)?;
        host.block_state_string(state)
    };
    if name.contains("_encased_") && name.ends_with("cogwheel") {
        return turned_cogwheel(text, turn);
    }
    if axis == Axis::Y {
        // `Rotation.COUNTERCLOCKWISE_90` is a quarter in the direction the angle grows.
        let rotation = match steps {
            1 => StructureRotation::Counterclockwise90,
            2 => StructureRotation::Clockwise180,
            _ => StructureRotation::Clockwise90,
        };
        return quarter(rotation).unwrap_or_else(|| text.to_owned());
    }
    if let Some(text) = turned_upright(text, turn) {
        return text;
    }
    if steps != 2 || facing_of(text).is_some_and(|f| f.axis() == axis) {
        return text.to_owned();
    }
    let text = quarter(StructureRotation::Clockwise180).unwrap_or_else(|| text.to_owned());
    if name.ends_with("_slab") { flip(&text, "type", "bottom", "top") } else { text }
}

fn flip(text: &str, key: &str, a: &str, b: &str) -> String {
    match prop(text, key) {
        Some(v) if v == a => with(text, key, b),
        Some(v) if v == b => with(text, key, a),
        _ => text.to_owned(),
    }
}

/// `EncasedCogwheelBlock.transform`
fn turned_cogwheel(text: &str, turn: QuarterTurn) -> String {
    let axis = prop(text, "axis").map_or(Axis::Y, crate::world_kinetics::axis_from_str);
    let end = Dir::ALL.into_iter().find(|d| d.axis() == axis && d.vector().iter().sum::<i32>() > 0);
    let end = end.unwrap_or(Dir::Up);
    let to = turn.facing(end);
    let mut out = with(text, "axis", to.axis().name());
    if to.vector().iter().sum::<i32>() < 0 {
        let (top, bottom) = (prop(text, "top_shaft").unwrap_or("false"), prop(text, "bottom_shaft").unwrap_or("false"));
        out = with(&with(&out, "top_shaft", bottom), "bottom_shaft", top);
    }
    out
}

/// The part of `StructureTransform.apply` for a turn about a level axis that needs no more than
/// the state. `None` for blocks that only half a turn changes.
fn turned_upright(text: &str, turn: QuarterTurn) -> Option<String> {
    let (axis, steps) = turn.parts();
    let clockwise = (4 - steps) % 4;
    let name = id_of(text).rsplit(':').next().unwrap_or("");
    let mut out = text.to_owned();
    if is_button(name) || name == "grindstone" {
        let z = axis == Axis::Z;
        let forced = if z { Dir::West } else { Dir::South };
        if prop(text, "face") == Some("wall") && facing_of(text)?.axis() == axis {
            return Some(out);
        }
        for _ in 0..clockwise {
            let (face, facing) = (prop(&out, "face")?.to_owned(), facing_of(&out)?);
            let next = if face == "ceiling" { forced } else { forced.opposite() };
            out = with(&out, "facing", next.name());
            let positive = facing.vector().iter().sum::<i32>() > 0;
            let face = match face.as_str() {
                "wall" if positive != z => "floor",
                "wall" => "ceiling",
                _ => "wall",
            };
            out = with(&out, "face", face);
        }
        return Some(out);
    }
    if name.ends_with("_stairs") {
        if facing_of(text)?.axis() == axis {
            return Some(if steps == 2 { flip(text, "half", "bottom", "top") } else { out });
        }
        for _ in 0..clockwise {
            let facing = facing_of(&out)?;
            let positive = facing.vector().iter().sum::<i32>() > 0;
            let bottom = prop(&out, "half") == Some("bottom");
            out = if positive ^ bottom ^ (facing.axis() == Axis::Z) {
                flip(&out, "half", "bottom", "top")
            } else {
                with(&out, "facing", facing.opposite().name())
            };
        }
        return Some(out);
    }
    // `BlockStateProperties.FACING` has all six directions, unlike `HORIZONTAL_FACING`.
    if six_ways(name) {
        return Some(with(text, "facing", turn.facing(facing_of(text)?).name()));
    }
    let along = prop(text, "axis")?;
    Some(with(text, "axis", turn.axis(crate::world_kinetics::axis_from_str(along)).name()))
}

/// Blocks that can also face up and down, of those a contraption can carry.
fn six_ways(name: &str) -> bool {
    name == "sail_frame"
        || name.ends_with("_sail")
        || name.ends_with("shulker_box")
        || name.ends_with("amethyst_bud")
        || name.ends_with("lightning_rod")
        || matches!(
            name,
            "amethyst_cluster" | "barrel" | "dispenser" | "dropper" | "observer" | "end_rod" | "piston"
                | "sticky_piston" | "command_block" | "chain_command_block" | "repeating_command_block"
        )
}

/// `Contraption.addBlocksToWorld`
fn land_blocks(host: &mut dyn ServerHost, level: LevelRef, landing: Landing) {
    let (last, first): (Vec<Held>, Vec<Held>) =
        landing.blocks.into_iter().partition(|b| is_brittle(&*host, &b.state));
    let flags =
        BlockUpdateFlags::MOVE_BY_PISTON | BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
    let (axis, steps) = landing.turn.parts();
    let upended = axis != Axis::Y && steps != 0;
    let solid_blocks = first.len();
    for (i, held) in first.into_iter().chain(last).enumerate() {
        let Some(pos) = landing.turn.place(landing.anchor, held.at) else { continue };
        let old = level.block_state(host, pos);
        let old_text = old.and_then(|b| host.block_state_string(b)).unwrap_or_default();
        let mut text = turned(&host.block_states(), &*host, pos, &held.state, landing.turn);
        // Fences, walls and stairs join up again where they are now.
        let halves = prop(&text, "half").is_some() && !id_of(&text).ends_with("_stairs") || prop(&text, "part").is_some();
        if steps != 0
            && i < solid_blocks
            && !halves
            && let Some(state) = host.block_state_id(&text)
            && let Ok(joined) = level.update_from_neighbour_shapes_typed(host, pos, state)
            && let Some(joined) = host.block_state_string(joined)
        {
            text = joined;
        }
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
        if upended && id_of(&text).ends_with("_door") {
            let _ = level.destroy_block(host, pos, true, None, false);
            continue;
        }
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
    if is_bearing(id_of(text)) {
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
                && bearing.toggle()
            {
                let landing = bearing.stop(pos);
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
    let text = host.block_state_string(state).filter(|s| is_bearing(id_of(s)))?;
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
        let Some(bearing) = st.storage.windmills.get(&event.pos).filter(|b| b.running()) else {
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
        if is_bearing(event.block) {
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
    let kind = registrar.declare_block_entity_type("windmill_bearing", vec![ID.to_owned(), MECHANICAL.to_owned()]);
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
        assert_eq!(b.stop([0; 3]).blocks.len(), 1);
        assert!(!b.mill.running());
    }

    #[test]
    fn a_structure_stays_turned_to_the_nearest_quarter() {
        let mut b = Bearing::mechanical(Dir::North);
        b.restore(true, 100.0);
        b.blocks = vec![Held { at: [1, 0, 0], state: "minecraft:stone".into(), data: None }];
        b.glue = vec![Volume::span([0, 0, 0], [1, 0, 0])];
        assert!(b.running() && b.toggle());
        let landing = b.stop([5, 5, 5]);
        assert_eq!(landing.turn.parts(), (Axis::Z, 1));
        assert_eq!(landing.turn.place(landing.anchor, landing.blocks[0].at), Some([5, 6, 4]));
        let glue = landing.glue[0].place(landing.anchor, landing.turn).unwrap();
        assert_eq!(glue.corners(), [[5, 5, 4], [5, 6, 4]]);
        assert!(!b.running());
        assert!(b.set_setting(2) && !b.set_setting(2) && !b.set_setting(3));
        assert_eq!(b.setting(), 2);
    }

    #[test]
    fn blocks_turn_as_in_create() {
        let quarter = |axis, degrees| Rotation::new([0; 3], axis, degrees).unwrap().snapped();
        let up = |text: &str, turn| turned_upright(text, turn);
        let sail = "create:white_sail[facing=up]";
        assert_eq!(up(sail, quarter(Axis::X, 90.0)).unwrap(), "create:white_sail[facing=south]");
        assert_eq!(up("minecraft:oak_log[axis=x]", quarter(Axis::Z, 90.0)).unwrap(), "minecraft:oak_log[axis=y]");
        assert_eq!(up("minecraft:furnace[facing=north,lit=false]", quarter(Axis::X, 90.0)), None);
        // A quarter four times over changes nothing.
        for text in [
            "minecraft:oak_stairs[facing=east,half=bottom,shape=straight,waterlogged=false]",
            "minecraft:lever[face=floor,facing=east,powered=false]",
        ] {
            let mut turned = text.to_owned();
            for _ in 0..4 {
                turned = up(&turned, quarter(Axis::Z, 90.0)).unwrap();
            }
            assert_eq!(turned, text);
        }
        let cog = "create:andesite_encased_cogwheel[axis=y,bottom_shaft=false,top_shaft=true]";
        assert_eq!(
            turned_cogwheel(cog, quarter(Axis::X, 180.0)),
            "create:andesite_encased_cogwheel[axis=y,bottom_shaft=true,top_shaft=false]"
        );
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
