//! Structures that move: `Contraption`, `BlockMovementChecks` and the parts of
//! `AbstractContraptionEntity` that every bearing, piston, pulley and gantry shares. Create keeps
//! a moving structure in an entity; here it is a [`Body`] in `MachineStorage::bodies`, and the
//! machine that moves it decides where it is.
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use mod_api::*;

use crate::carried_tools::{self, Tools};
use crate::connected;
use crate::engine::contraption::actors::Tool;
use crate::engine::contraption::collider::{self, Bounds, Place, Touched};
use crate::engine::contraption::glue::Volume;
use crate::engine::contraption::piston::{self, LineCell};
use crate::engine::contraption::{
    Adhesion, Assembly, BlockRules, CaptureError, CaptureView, Cell, DEFAULT_MAX_BLOCKS, QuarterTurn,
};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::sail::{self, Sail};
use crate::persistence;
use crate::replace_prop_in_state_str as with;
use crate::tunnels::add;
use crate::turning::turned;
use crate::{CreateState, advancements, state};

pub const ERROR_TITLE: &str = "This Contraption was unable to assemble:";

/// A block of a moving structure, from its anchor.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Held {
    pub at: Pos,
    pub state: String,
    /// The game's own block entity.
    pub data: Option<Compound>,
    /// What this mod keeps for the block, as it is saved.
    pub machine: Option<Compound>,
}

/// What moves a structure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Owner {
    Bearing(Pos),
    /// The second structure of a Clockwork Bearing.
    MinuteHand(Pos),
    Piston(Pos),
    Pulley(Pos),
    /// Gantry carriages move with what they carry, so they are only numbered.
    Gantry(u32),
}

/// The casing of a Mechanical Piston, which its structure passes through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Base {
    pub pos: Pos,
    pub facing: Dir,
    /// Broken while it moved: what lands falls apart.
    pub gone: bool,
}

/// What entities bump into, from the anchor.
#[derive(Debug, Default)]
pub struct Solid {
    boxes: Vec<Bounds>,
    /// The blocks that have a shape, and the corners of all of them.
    full: HashSet<Pos>,
    around: Bounds,
    leading: [OnceLock<Vec<Pos>>; 6],
    cells: HashMap<Pos, Touched>,
    /// The furthest corner from the middle of the anchor.
    reach: f64,
    /// The blocks that clear their own way.
    tools: HashMap<Pos, Tool>,
}

/// A structure that is out of the world.
#[derive(Debug, Default)]
pub struct Body {
    pub blocks: Vec<Held>,
    /// The glue between them, from the anchor.
    pub glue: Vec<Volume>,
    /// Where it was on the last tick, and where it is.
    pub before: Place,
    pub now: Place,
    solid: Option<Arc<Solid>>,
    pub base: Option<Base>,
    /// Out of the world: false until the end of the tick that assembled it.
    lifted: bool,
    /// Ticks it is still shown for after its blocks went back: the client gets them a little later.
    linger: Option<u8>,
    /// Where this client last had it.
    seen: Option<Place>,
    pub tools: Tools,
    /// The joined faces of its blocks, once it was drawn.
    joined: OnceLock<Vec<Option<Vec<connected::Drawn>>>>,
}

pub type Bodies = BTreeMap<Owner, Body>;

pub fn corner(pos: Pos) -> [f64; 3] {
    pos.map(f64::from)
}

impl Body {
    /// One read from a save.
    pub fn loaded(blocks: Vec<Held>, glue: Vec<Volume>, place: Place) -> Self {
        let tools = Tools::of(&blocks);
        Self { blocks, glue, before: place, now: place, lifted: true, tools, ..Self::default() }
    }

    /// The same, passing through a piston's casing.
    pub fn on(mut self, base: Option<Base>) -> Self {
        self.base = base;
        self
    }

    /// Whether it still moves, rather than only being shown until its blocks arrive.
    pub fn alive(&self) -> bool {
        self.linger.is_none()
    }

    /// Whether its blocks have left the world and not come back.
    pub fn is_out(&self) -> bool {
        self.lifted && self.alive()
    }

    pub fn place(&self, partial: f32) -> Place {
        self.before.towards(self.now, partial)
    }

    /// Lowest and highest corner in the world, with room for the turn.
    pub fn extent(&self) -> Bounds {
        let reach = self.reach();
        let middle = self.now.at.map(|v| v + 0.5);
        Bounds::new(middle, middle).grown(reach)
    }

    fn reach(&self) -> f64 {
        let far = |b: &Held| corner(b.at).iter().map(|v| (v.abs() + 0.5).powi(2)).sum::<f64>().sqrt();
        self.blocks.iter().map(far).fold(1.0, f64::max)
    }

    pub fn solid(&self) -> Option<&Arc<Solid>> {
        self.solid.as_ref()
    }
}

impl Solid {
    pub fn new(host: &dyn Host, level: LevelRef, blocks: &[Held], anchor: Pos) -> Self {
        let mut solid = Self::default();
        let edge = |f: fn(i32, i32) -> i32, i: usize| blocks.iter().map(|b| b.at[i]).reduce(f).unwrap_or(0);
        solid.around = Bounds::new(
            std::array::from_fn(|i| f64::from(edge(i32::min, i))),
            std::array::from_fn(|i| f64::from(edge(i32::max, i) + 1)),
        );
        for held in blocks {
            let Some(state) = host.block_state_id(&held.state) else { continue };
            let at = add(anchor, held.at);
            let shape = level.block_shape(host, state, at, BlockShapeKind::Collision).unwrap_or_default();
            if !shape.is_empty() {
                solid.full.insert(held.at);
            }
            solid.boxes.extend(shape.into_iter().map(|b| {
                Bounds::new([b[0], b[1], b[2]], [b[3], b[4], b[5]]).moved(corner(held.at))
            }));
            let id = id_of(&held.state);
            let climbable = host.block_in_tag(state.block(), "minecraft:climbable").unwrap_or(false);
            let friction = host.block_states().friction(state).map_or(0.6, f64::from);
            // `BlockHelper.getBounceMultiplier`
            let bounce = if id == "minecraft:slime_block" {
                0.8
            } else if id.ends_with("_bed") {
                0.66 * 0.8
            } else {
                0.0
            };
            solid.cells.insert(held.at, Touched { climbable, bounce, friction });
            let tool = carried_tools::tool_of(&held.state).filter(|(tool, _)| *tool != Tool::Deployer);
            solid.tools.extend(tool.map(|(tool, _)| (held.at, tool)));
        }
        solid.boxes = merged(solid.boxes);
        let far = |b: &Bounds| {
            (0..3).map(|i| (b.min[i] - 0.5).abs().max((b.max[i] - 0.5).abs()).powi(2)).sum::<f64>().sqrt()
        };
        solid.reach = solid.boxes.iter().map(far).fold(0.0, f64::max);
        solid
    }

    /// `ContraptionHandlerClient.rayTraceContraption`: how much of the way from `from` to `to`, both
    /// from the anchor, the first block is, and which.
    pub fn hit(&self, from: [f64; 3], to: [f64; 3]) -> Option<(f64, Pos)> {
        let way: [f64; 3] = std::array::from_fn(|i| to[i] - from[i]);
        let enters = |b: &Bounds| {
            let (mut first, mut last) = (0.0f64, 1.0f64);
            for i in 0..3 {
                let (low, high) = (b.min[i] - from[i], b.max[i] - from[i]);
                if way[i].abs() < 1e-9 {
                    if low > 0.0 || high < 0.0 {
                        return None;
                    }
                    continue;
                }
                let (a, b) = (low / way[i], high / way[i]);
                (first, last) = (first.max(a.min(b)), last.min(a.max(b)));
            }
            (first < last).then_some(first)
        };
        let at = self.boxes.iter().filter_map(enters).min_by(f64::total_cmp)?;
        let length = way.iter().map(|v| v * v).sum::<f64>().sqrt();
        let inside = at + 1e-4 / length.max(1e-4);
        Some((at, std::array::from_fn(|i| (from[i] + way[i] * inside).floor() as i32)))
    }

    /// `TranslatingContraption.createColliders`: the blocks in front when it goes `to` that side.
    pub fn leading(&self, to: Dir) -> &[Pos] {
        self.leading[to as usize].get_or_init(|| {
            let mut front: Vec<Pos> =
                self.full.iter().copied().filter(|p| !self.full.contains(&add(*p, to.vector()))).collect();
            front.sort_unstable();
            front
        })
    }
}

/// `ContraptionCollider.isCollidingWithWorld`
pub fn is_blocked(host: &dyn Host, level: LevelRef, solid: &Solid, anchor: Pos, to: Dir) -> bool {
    solid.leading(to).iter().any(|&at| {
        let pos = add(anchor, at);
        let Some(state) = level.block_state(host, pos) else { return true };
        if let Some(&tool) = solid.tools.get(&at) {
            let shape = level.block_shape(host, state, pos, BlockShapeKind::Collision);
            return shape.is_none_or(|s| !s.is_empty()) && !carried_tools::clears(host, level, tool, pos);
        }
        let blocks = host.block_states();
        if blocks.replaceable(state).unwrap_or(false) {
            return false;
        }
        let text = host.block_state_string(state).unwrap_or_default();
        if id_of(&text) == "minecraft:cocoa"
            || id_of(&text) == "create:pulley_magnet" && at == [0; 3] && to == Dir::Up
        {
            return false;
        }
        level.block_shape(host, state, pos, BlockShapeKind::Collision).is_none_or(|s| !s.is_empty())
    })
}

/// `ContraptionCollider.collideBlocks`: whether the structure of `owner` runs into the world, or
/// into another structure, as it goes `by` that much to `now`.
pub fn collides(
    host: &dyn Host,
    level: LevelRef,
    st: &CreateState,
    owner: Owner,
    solid: &Solid,
    now: [f64; 3],
    by: [f64; 3],
) -> bool {
    let Some(to) = Dir::from_vector(by.map(|v| i32::from(v > 0.0) - i32::from(v < 0.0))) else { return false };
    let mut grid = now.map(|v| v.floor() as i32);
    if to.vector().iter().sum::<i32>() > 0 {
        grid = add(grid, to.vector());
    }
    if is_blocked(host, level, solid, grid, to) {
        return true;
    }
    let mine = solid.around.moved(std::array::from_fn(|i| now[i] + by[i]));
    st.storage.bodies.iter().any(|(other, body)| {
        let Some(theirs) = &body.solid else { return false };
        if *other == owner || !body.alive() || !matches!(other, Owner::Piston(_) | Owner::Pulley(_)) {
            return false;
        }
        let step = |i: usize| 2.0 * body.now.at[i] - body.before.at[i];
        let around = theirs.around.moved(std::array::from_fn(step));
        let meets = (0..3).all(|i| mine.min[i] < around.max[i] && around.min[i] < mine.max[i]);
        let at = body.now.at.map(|v| v.floor() as i32);
        meets && solid.leading(to).iter().any(|p| {
            theirs.cells.contains_key(&std::array::from_fn(|i| p[i] + grid[i] - at[i]))
        })
    })
}

/// `VoxelShape.simplify`: boxes that share a whole side become one, so nothing catches on seams.
fn merged(mut boxes: Vec<Bounds>) -> Vec<Bounds> {
    for along in [0, 2, 1] {
        let key = |b: &Bounds| {
            let (u, v) = ((along + 1) % 3, (along + 2) % 3);
            [b.min[u], b.max[u], b.min[v], b.max[v], b.min[along]]
        };
        boxes.sort_by(|a, b| key(a).partial_cmp(&key(b)).unwrap_or(std::cmp::Ordering::Equal));
        let mut out: Vec<Bounds> = Vec::with_capacity(boxes.len());
        for next in boxes {
            match out.last_mut() {
                Some(last) if key(last)[..4] == key(&next)[..4] && next.min[along] <= last.max[along] + 1.0e-7 => {
                    last.max[along] = last.max[along].max(next.max[along]);
                }
                _ => out.push(next),
            }
        }
        boxes = out;
    }
    boxes
}

/// Blocks to put back into the world, from their anchor.
#[derive(Debug, Default)]
pub struct Landing {
    pub anchor: Pos,
    pub blocks: Vec<Held>,
    pub glue: Vec<Volume>,
    pub turn: QuarterTurn,
    pub base: Option<Base>,
    owner: Option<Owner>,
}

#[derive(Default)]
pub struct Writes {
    lifts: Vec<Owner>,
    landings: Vec<Landing>,
}

// ---------------------------------------------------------------------------------------------
// Which blocks move
// ---------------------------------------------------------------------------------------------

pub fn id_of(state: &str) -> &str {
    state.split('[').next().unwrap_or(state)
}

pub fn prop<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    let (_, list) = state.strip_suffix(']')?.split_once('[')?;
    list.split(',').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v))
}

pub fn facing_of(state: &str) -> Option<Dir> {
    prop(state, "facing").map(crate::world_kinetics::dir_from_str)
}

pub fn sail_of(state: &str) -> Option<Sail> {
    Some(Sail { material: sail::material(id_of(state))?, facing: facing_of(state)? })
}

fn is_torch(name: &str) -> bool {
    name.ends_with("torch")
}

pub fn is_face_attached(name: &str) -> bool {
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
        || is_face_attached(name)
        || is_diode(name)
        || is_rail(name)
        || name == "redstone_wire"
        || is_carpet(name)
        || name.ends_with("_belt_funnel")
        || matches!(name, "steam_whistle" | "steam_whistle_extension")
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
    if matches!(
        name,
        "redstone_link" | "hand_crank" | "nozzle" | "mechanical_harvester" | "mechanical_plough"
            | "mechanical_roller"
    ) || name.ends_with("valve_handle")
    {
        return behind;
    }
    if name == "sticker" {
        return prop(state, "extended") == Some("true") && facing == Some(side);
    }
    if name == "steam_whistle_extension" {
        return side == Dir::Down;
    }
    if name == "steam_whistle" {
        return if prop(state, "wall") == Some("true") { facing == Some(side) } else { side == Dir::Down };
    }
    if is_face_attached(name) {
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


/// `BlockMovementChecks.isNotSupportive`
fn unsupported(state: &str, brittle: bool, side: Dir) -> bool {
    let id = id_of(state);
    let facing = facing_of(state);
    if let Some(sail) = sail_of(state) {
        return !sail.attaches(side);
    }
    match id {
        "create:mechanical_drill" | "create:mechanical_bearing" | "create:mechanical_saw"
        | "create:portable_storage_interface" | "create:mechanical_harvester" | "create:mechanical_plough" => facing == Some(side),
        "create:rope_pulley" | "create:cart_assembler" => side == Dir::Down,
        "create:piston_extension_pole" | "create:mechanical_piston_head" => {
            facing.is_some_and(|f| f.axis() != side.axis())
        }
        "create:sticker" => facing == Some(side) && prop(state, "extended") != Some("true"),
        _ if is_carpet(id.rsplit(':').next().unwrap_or("")) => side == Dir::Up,
        _ => brittle,
    }
}

/// `Contraption.capture`: some blocks look different while they are carried.
fn carried_state(text: &str) -> String {
    let id = id_of(text);
    if id == "create:redstone_contact" {
        return with(text, "powered", "true");
    }
    if id.ends_with("_button") || id.ends_with("_pressure_plate") && prop(text, "powered").is_some() {
        return with(text, "powered", "false");
    }
    if prop(text, "visible").is_some() {
        return with(text, "visible", "false");
    }
    text.to_owned()
}

/// The world as contraptions and glue see it.
pub struct View<'a> {
    host: &'a dyn Host,
    level: LevelRef,
    glue: &'a [Volume],
    /// The machines, when more than glue is asked for.
    st: Option<&'a CreateState>,
    /// The glue that held something together so far.
    used: RefCell<BTreeSet<usize>>,
    /// Windmills in the structure that have to stop before it can move.
    turning: RefCell<Vec<Pos>>,
    /// Blocks that belong to another structure already.
    taken: HashSet<Pos>,
}

impl<'a> View<'a> {
    pub fn new(host: &'a dyn Host, level: LevelRef, glue: &'a [Volume]) -> Self {
        Self { host, level, glue, st: None, used: RefCell::default(), turning: RefCell::default(), taken: HashSet::new() }
    }

    pub fn of(host: &'a dyn Host, level: LevelRef, st: &'a CreateState) -> Self {
        Self { st: Some(st), ..Self::new(host, level, &st.storage.glue) }
    }

    pub fn world(&self) -> (&'a dyn Host, LevelRef) {
        (self.host, self.level)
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

    /// `ConnectivityHandler.isConnected`
    fn joined(&self, pos: Pos, side: Dir) -> bool {
        let Some(st) = self.st else { return false };
        let other = add(pos, side.vector());
        let tanks = &st.storage.tanks;
        let vaults = &st.storage.vaults;
        tanks.controller(pos).is_some_and(|c| tanks.controller(other) == Some(c))
            || vaults.controller(pos).is_some_and(|c| vaults.controller(other) == Some(c))
    }

    /// `BlockMovementChecksImpl.isMovementAllowed`
    fn movable(&self, pos: Pos, state: BlockState, text: &str) -> bool {
        let id = id_of(text);
        let blocks = self.host.block_states();
        if blocks.destroy_speed(state).is_none_or(|s| s == -1.0)
            || self.tagged(state, "c:relocation_not_supported")
            || self.tagged(state, "create:non_movable")
            || matches!(
                id,
                "minecraft:obsidian" | "minecraft:crying_obsidian" | "minecraft:respawn_anchor"
                    | "minecraft:reinforced_deepslate"
            )
        {
            return false;
        }
        match id {
            "create:mechanical_piston" | "create:sticky_mechanical_piston" => {
                return prop(text, "state") != Some("moving");
            }
            "create:mechanical_bearing" | "create:clockwork_bearing" => {
                return !self.owns(Owner::Bearing(pos));
            }
            "create:rope_pulley" | "create:elevator_pulley" => return !self.owns(Owner::Pulley(pos)),
            "create:belt" | "minecraft:grindstone" => return true,
            "create:track" | "create:fake_track" | "create:track_station" => return false,
            _ => {}
        }
        blocks.push_reaction(state) != Some(PushReaction::Immoveable) || id.ends_with("_chassis")
    }

    fn owns(&self, owner: Owner) -> bool {
        self.st.is_some_and(|st| st.storage.bodies.get(&owner).is_some_and(Body::alive))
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
        Some(BlockRules {
            movable: self.movable(pos, state, text),
            brittle,
            push_only: blocks.push_reaction(state) == Some(PushReaction::Push),
            adhesion: match id {
                "minecraft:slime_block" => Adhesion::Slime,
                "minecraft:honey_block" => Adhesion::Honey,
                _ => Adhesion::None,
            },
            attached: Dir::ALL.map(|side| attached(text, side) || self.joined(pos, side)),
            unsupported_faces: Dir::ALL.map(|side| unsupported(text, brittle, side)),
        })
    }

    /// The blocks that `Contraption.moveBlock` takes along with this one.
    fn taken_along(&self, pos: Pos, text: &str) -> Vec<Pos> {
        let id = id_of(text);
        let facing = facing_of(text);
        let beside = |side: Dir| add(pos, side.vector());
        let near = |side: Dir| self.text(beside(side)).unwrap_or_default();
        let mut out = Vec::new();
        out.extend(chest_half(text).map(beside));
        if near(Dir::Down).starts_with("create:cart_assembler") {
            out.push(beside(Dir::Down));
        }
        let along = |axis: Axis| Dir::ALL.into_iter().filter(move |d| d.axis() == axis);
        let pole = |t: &str, axis: Axis| {
            id_of(t) == "create:piston_extension_pole" && facing_of(t).is_some_and(|f| f.axis() == axis)
        };
        let is_piston = |t: &str| matches!(id_of(t), "create:mechanical_piston" | "create:sticky_mechanical_piston");
        let extended = |t: &str| prop(t, "state") == Some("extended");
        match (id, facing) {
            ("create:belt", _) => {
                if let Some(segment) = crate::belts::BeltSegment::from_state(text) {
                    out.extend([true, false].into_iter().filter_map(|forward| segment.next(pos, forward)));
                }
            }
            ("create:windmill_bearing" | "create:mechanical_bearing", Some(facing)) => {
                if id == "create:windmill_bearing" && self.owns(Owner::Bearing(pos)) {
                    self.turning.borrow_mut().push(pos);
                }
                out.push(beside(facing));
            }
            ("create:gantry_carriage", Some(facing)) => {
                out.push(beside(facing));
                let axis = crate::turning::directional(text);
                out.extend(axis.into_iter().flat_map(along).filter(|d| {
                    let next = near(*d);
                    id_of(&next) == "create:gantry_shaft" && facing_of(&next).is_some_and(|f| f.axis() == d.axis())
                }).map(beside));
            }
            ("create:gantry_shaft", Some(facing)) => {
                out.extend(Dir::ALL.into_iter().filter(|d| {
                    let next = near(*d);
                    match id_of(&next) {
                        "create:gantry_shaft" => d.axis() == facing.axis() && facing_of(&next) == Some(facing),
                        "create:gantry_carriage" => facing_of(&next) == Some(*d),
                        _ => false,
                    }
                }).map(beside));
            }
            ("create:sticker", Some(facing)) if prop(text, "extended") == Some("true") => {
                let next = near(facing);
                if !unsupported(&next, is_brittle(self.host, &next), facing.opposite()) {
                    out.push(beside(facing));
                }
            }
            ("create:rope_pulley" | "create:elevator_pulley", _) => {
                let mut below = beside(Dir::Down);
                for _ in 0..=crate::engine::contraption::pulley::DEFAULT_MAX_ROPE_LENGTH {
                    out.push(below);
                    let rope = self.text(below).unwrap_or_default();
                    if !matches!(id_of(&rope), "create:rope" | "create:pulley_magnet") {
                        break;
                    }
                    below = add(below, Dir::Down.vector());
                }
            }
            ("create:mechanical_piston" | "create:sticky_mechanical_piston", Some(facing)) => {
                if pole(&near(facing.opposite()), facing.axis()) {
                    out.push(beside(facing.opposite()));
                }
                if extended(text) || id == "create:sticky_mechanical_piston" {
                    out.push(beside(facing));
                }
            }
            ("create:piston_extension_pole", Some(facing)) => {
                out.extend(along(facing.axis()).filter(|d| {
                    let next = near(*d);
                    let to = facing_of(&next);
                    pole(&next, d.axis())
                        || id_of(&next) == "create:mechanical_piston_head" && to.is_some_and(|f| f.axis() == d.axis())
                        || is_piston(&next) && (to == Some(*d) || to == Some(d.opposite()) && extended(&next))
                }).map(beside));
            }
            ("create:mechanical_piston_head", Some(facing)) => {
                let behind = near(facing.opposite());
                if pole(&behind, facing.axis())
                    || is_piston(&behind) && facing_of(&behind) == Some(facing) && extended(&behind)
                {
                    out.push(beside(facing.opposite()));
                }
                if prop(text, "type") == Some("sticky") {
                    out.push(beside(facing));
                }
            }
            _ => {}
        }
        out
    }
}

impl CaptureView for View<'_> {
    type Block = Held;

    fn inspect(&self, pos: Pos) -> Cell {
        if let Some((low, height)) = self.level.height(self.host)
            && !(low..low + height).contains(&pos[1])
        {
            return Cell::OutsideWorld;
        }
        if self.taken.contains(&pos) {
            return Cell::Empty;
        }
        match self.at(pos) {
            None => Cell::Unloaded,
            Some((state, text)) => self.rules(pos, state, &text).map_or(Cell::Empty, Cell::Block),
        }
    }

    /// Only the state: what the block holds is taken when it leaves the world.
    fn snapshot(&self, pos: Pos) -> Option<Held> {
        let (state, text) = self.at(pos)?;
        if self.host.block_states().has_block_entity(state)? && !text.starts_with("create:") {
            // One that can't be read would come back empty.
            self.host.block_entity(self.level, pos)?.data(self.host)?;
        }
        Some(Held { at: pos, state: carried_state(&text), ..Held::default() })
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

    fn expand(&self, pos: Pos, forced: Option<Dir>) -> Result<Vec<Pos>, CaptureError> {
        let Some(text) = self.text(pos) else { return Ok(Vec::new()) };
        if crate::chassis::is(id_of(&text)) {
            return crate::chassis::taken_along(self, pos, &text, forced);
        }
        Ok(self.taken_along(pos, &text))
    }
}

/// `SuperGlueEntity.isValidFace`: whether something can hold on to that side of what is there.
pub fn holds_on(view: &View, pos: Pos, side: Dir) -> bool {
    let next = view.text(pos).unwrap_or_default();
    attached(&next, side) || view.moves(pos) && !unsupported(&next, is_brittle(view.host, &next), side)
}

/// A structure ready to move.
#[derive(Debug, Default)]
pub struct Found {
    pub blocks: Vec<Held>,
    pub glue: Vec<Volume>,
    /// The glue it takes out of the world.
    used: BTreeSet<usize>,
}

impl Found {
    /// Leaves `first` the glue that it takes, and counts what is left once that is gone.
    pub fn follow(&mut self, first: &Self) {
        let before = |i: usize| first.used.range(..i).count();
        self.used = self.used.difference(&first.used).map(|i| i - before(*i)).collect();
    }
}

#[derive(Debug, PartialEq)]
pub enum Refusal {
    /// `AssemblyException`, as the goggles show it.
    Error(String),
    /// Windmills in it were told to stop: try again on the next tick.
    Later(Vec<Pos>),
}

/// `Contraption.searchMovedStructure`: the blocks that hang together with `seeds`.
pub fn capture(
    host: &dyn Host,
    level: LevelRef,
    st: &CreateState,
    anchor: Pos,
    seeds: &[Pos],
    fixed: impl Fn(Pos) -> bool,
    forced: Option<Dir>,
) -> Result<Found, Refusal> {
    capture_with(View::of(host, level, st), anchor, seeds, fixed, forced)
}

/// The same from `anchor`, as if the blocks at `taken` were gone.
pub fn capture_beside(
    host: &dyn Host,
    level: LevelRef,
    st: &CreateState,
    anchor: Pos,
    fixed: impl Fn(Pos) -> bool,
    taken: HashSet<Pos>,
) -> Result<Found, Refusal> {
    capture_with(View { taken, ..View::of(host, level, st) }, anchor, &[anchor], fixed, None)
}

fn capture_with(
    view: View,
    anchor: Pos,
    seeds: &[Pos],
    fixed: impl Fn(Pos) -> bool,
    forced: Option<Dir>,
) -> Result<Found, Refusal> {
    let found = Assembly::capture_from(&view, anchor, seeds.iter().copied(), fixed, forced, DEFAULT_MAX_BLOCKS)
        .map_err(|e| Refusal::Error(refusal(&view, e)))?;
    let turning = view.turning.take();
    if !turning.is_empty() {
        return Err(Refusal::Later(turning));
    }
    let blocks: Vec<Held> = found.blocks().iter().map(|(at, held)| Held { at: *at, ..held.clone() }).collect();
    let used = view.used.take();
    let local = |&i: &usize| view.glue[i].relative_to(anchor)?.fit_to(blocks.iter().map(|b| b.at));
    let glue = used.iter().filter_map(local).collect();
    Ok(Found { blocks, glue, used })
}

pub fn refusal(view: &View, error: CaptureError) -> String {
    match error {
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
    }
}

// ---------------------------------------------------------------------------------------------
// Out of the world and back
// ---------------------------------------------------------------------------------------------

/// Takes what was found out of the world at the end of this tick.
pub fn launch(
    st: &mut CreateState,
    owner: Owner,
    found: Found,
    place: Place,
    base: Option<Base>,
    writes: &mut Writes,
) {
    for i in found.used.into_iter().rev() {
        st.storage.glue.remove(i);
    }
    if found.blocks.iter().any(|b| advancements::breaks_blocks(id_of(&b.state))) {
        let at = match owner {
            Owner::Bearing(pos) | Owner::MinuteHand(pos) | Owner::Piston(pos) | Owner::Pulley(pos) => pos,
            Owner::Gantry(_) => place.at.map(|v| v.round() as i32),
        };
        advancements::award(st, at, "contraption_actors");
    }
    let body = Body { blocks: found.blocks, glue: found.glue, before: place, now: place, base, ..Body::default() };
    st.storage.bodies.insert(owner, body);
    writes.lifts.push(owner);
}

/// Puts the blocks of `owner` back on the next tick, or at the end of this one when called from
/// its machine.
pub fn stop(st: &mut CreateState, owner: Owner, anchor: Pos, turn: QuarterTurn) {
    let Some(body) = st.storage.bodies.get_mut(&owner).filter(|b| b.alive()) else { return };
    if !body.lifted {
        // Its blocks never left.
        if let Some(body) = st.storage.bodies.remove(&owner) {
            let anchor = body.now.at.map(|v| v.round() as i32);
            let glue = body.glue.iter().filter_map(|v| v.place(anchor, QuarterTurn::IDENTITY));
            st.storage.glue.extend(glue);
        }
        return;
    }
    body.linger = Some(2);
    body.tools.stop();
    let (axis, steps) = turn.parts();
    let angle = f32::from(steps) * 90.0;
    body.now = Place { at: corner(anchor), axis, angle };
    if steps == 0 {
        body.now.axis = body.before.axis;
    }
    let blocks = body.blocks.iter_mut().map(|b| Held {
        at: b.at,
        state: b.state.clone(),
        data: b.data.take(),
        machine: b.machine.clone(),
    });
    let landing = Landing { anchor, blocks: blocks.collect(), glue: std::mem::take(&mut body.glue), turn, base: body.base, owner: Some(owner) };
    st.landings.push(landing);
}

/// Whether a tool holds the structure up.
pub fn is_stalled(st: &CreateState, owner: Owner) -> bool {
    st.storage.bodies.get(&owner).is_some_and(|b| b.tools.stalled)
}

/// `Contraption.stop`, when the machine turns the other way.
pub fn stop_tools(st: &mut CreateState, owner: Owner) {
    if let Some(body) = st.storage.bodies.get_mut(&owner) {
        body.tools.stop();
    }
}

/// Before the machines move their structures.
pub fn begin_tick(st: &mut CreateState) {
    st.storage.bodies.retain(|_, body| {
        body.before = body.now;
        match &mut body.linger {
            Some(0) => false,
            Some(left) => {
                *left -= 1;
                true
            }
            None => true,
        }
    });
}

/// After they did.
pub fn end_tick(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    writes.landings.append(&mut st.landings);
    for landing in &writes.landings {
        let glue = landing.glue.iter().filter_map(|v| v.place(landing.anchor, landing.turn));
        st.storage.glue.extend(glue);
    }
    for body in st.storage.bodies.values_mut().filter(|b| b.lifted && b.solid.is_none()) {
        let anchor = body.now.at.map(|v| v.floor() as i32);
        body.solid = Some(Arc::new(Solid::new(host, level, &body.blocks, anchor)));
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for owner in writes.lifts {
        lift(host, level, owner);
    }
    for landing in writes.landings {
        land(host, level, landing);
    }
}

pub fn is_brittle(host: &dyn Host, state: &str) -> bool {
    let tagged = host.block_key(id_of(state)).and_then(|k| host.block_in_tag(k, "create:brittle"));
    brittle(state) || tagged.unwrap_or(false)
}

/// Takes the blocks as they are now, with all they hold. Other machines may have changed them
/// since the structure was put together.
fn take_contents(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    owner: Owner,
) -> Option<(Pos, Vec<Held>, Option<Pos>)> {
    let mut body = st.storage.bodies.remove(&owner).filter(|b| !b.lifted)?;
    let anchor = body.now.at.map(|v| v.round() as i32);
    let mut machines = persistence::machines_at(host, st, body.blocks.iter().map(|b| add(anchor, b.at)).collect());
    body.blocks.retain_mut(|held| {
        let pos = add(anchor, held.at);
        if body.base.is_some_and(|b| b.pos == pos) {
            return true;
        }
        let Some(state) = level.block_state(host, pos) else { return false };
        let Some(text) = host.block_state_string(state) else { return false };
        if id_of(&text) != id_of(&held.state) {
            return false;
        }
        held.state = carried_state(&text);
        if crate::sliding_doors::is(id_of(&text)) {
            held.state = crate::sliding_doors::carried(&held.state);
        }
        // For a mod's own blocks, the game doesn't say beforehand whether they have one.
        let own = text.starts_with("create:");
        if own || host.block_states().has_block_entity(state).unwrap_or(false) {
            held.data = host.block_entity(level, pos).and_then(|e| e.data(host));
            if held.data.is_none() && !own {
                return false;
            }
        }
        held.machine = machines.remove(&pos);
        if let Some(machine) = &mut held.machine {
            // What rides on a gantry shaft stays where it is.
            persistence::take(machine, persistence::GANTRIES);
            persistence::move_controllers(machine, |c| add(c, anchor.map(|v| -v)));
        }
        true
    });
    body.solid = Some(Arc::new(Solid::new(host, level, &body.blocks, anchor)));
    body.tools = Tools::of(&body.blocks);
    body.lifted = true;
    let blocks = body.blocks.clone();
    st.belts.forget(blocks.iter().map(|b| add(anchor, b.at)));
    let base = body.base.map(|b| b.pos);
    st.storage.bodies.insert(owner, body);
    Some((anchor, blocks, base))
}

/// `Contraption.removeBlocksFromWorld`
fn lift(host: &mut dyn ServerHost, level: LevelRef, owner: Owner) {
    let (Some(air), Some(water)) =
        (host.block_state_id("minecraft:air"), host.block_state_id("minecraft:water"))
    else {
        return;
    };
    let taken = state().lock().ok().and_then(|mut st| {
        let (anchor, blocks, base) = take_contents(&*host, level, &mut st, owner)?;
        // Machines spill what they hold when their block goes: not these.
        let spills = (
            std::mem::take(&mut st.dropped_stacks),
            std::mem::take(&mut st.dropped_items),
            std::mem::take(&mut st.dropped_deployer_items),
            std::mem::take(&mut st.broken_brackets),
        );
        Some((anchor, blocks, base, spills))
    });
    let Some((anchor, blocks, base, spills)) = taken else { return };
    let flags = BlockUpdateFlags::MOVE_BY_PISTON
        | BlockUpdateFlags::SUPPRESS_DROPS
        | BlockUpdateFlags::KNOWN_SHAPE
        | BlockUpdateFlags::CLIENTS
        | BlockUpdateFlags::SKIP_BLOCK_ENTITY_SIDE_EFFECTS;
    let (first, rest): (Vec<&Held>, Vec<&Held>) = blocks.iter().partition(|b| is_brittle(&*host, &b.state));
    for held in first.into_iter().chain(rest) {
        if base == Some(add(anchor, held.at)) {
            set_piston(host, level, add(anchor, held.at), "moving", flags);
            continue;
        }
        let left = if prop(&held.state, "waterlogged") == Some("true") { water } else { air };
        let _ = level.set_block(host, add(anchor, held.at), left, flags);
    }
    if let Ok(mut st) = state().lock() {
        (st.dropped_stacks, st.dropped_items, st.dropped_deployer_items, st.broken_brackets) = spills;
    }
    crate::seats::lifted(owner, anchor, &blocks);
    for held in &blocks {
        if let Some(was) = host.block_state_id(&held.state) {
            let _ = level.update_neighbors(host, add(anchor, held.at), was, NeighbourUpdate::Neighbours);
        }
    }
    let at = match owner {
        Owner::Bearing(pos) | Owner::MinuteHand(pos) | Owner::Piston(pos) => pos,
        Owner::Gantry(_) => anchor,
        Owner::Pulley(_) => return,
    };
    // `AllSoundEvents.CONTRAPTION_ASSEMBLE`
    sound(host, level, at, "minecraft:block.wooden_trapdoor.open", 0.5, 0.5);
    sound(host, level, at, "minecraft:block.chest.open", 0.045, 0.74);
}

/// `MechanicalPistonBlock.STATE`
fn set_piston(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, state: &str, flags: BlockUpdateFlags) {
    let text = level.block_state(host, pos).and_then(|b| host.block_state_string(b)).unwrap_or_default();
    if matches!(id_of(&text), "create:mechanical_piston" | "create:sticky_mechanical_piston")
        && let Some(new) = host.block_state_id(&with(&text, "state", state))
    {
        let _ = level.set_block(host, pos, new, flags);
    }
}

/// `playerWillDestroy` of a piston's casing, poles and head: the rest of the line goes too.
/// `text` is what stood at `pos`.
pub fn break_piston(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, drops: bool) {
    let broken = piston::break_parts(pos, piston::MAX_POLES, |p| {
        let there = level.block_state(host, p).and_then(|b| host.block_state_string(b)).unwrap_or_default();
        let text = if p == pos { text } else { there.as_str() };
        match (id_of(text), facing_of(text)) {
            ("create:mechanical_piston" | "create:sticky_mechanical_piston", Some(f)) => LineCell::Base(f),
            ("create:piston_extension_pole", Some(f)) => LineCell::Pole(f.axis()),
            ("create:mechanical_piston_head", Some(f)) => LineCell::Head(f),
            _ => LineCell::Other,
        }
    });
    for part in broken.remove {
        let _ = level.destroy_block(host, part, drops, None, false);
    }
    if let Some(base) = broken.retract {
        set_piston(host, level, base, "retracted", BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
    }
}

pub fn sound(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, name: &str, volume: f32, pitch: f32) {
    let at = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, name, at, SoundSource::Blocks, volume, pitch);
}

/// `Contraption.addBlocksToWorld`
fn land(host: &mut dyn ServerHost, level: LevelRef, mut landing: Landing) {
    settle_multiblocks(&mut landing.blocks, landing.anchor, landing.turn);
    let (last, first): (Vec<Held>, Vec<Held>) =
        landing.blocks.into_iter().partition(|b| is_brittle(&*host, &b.state));
    let flags =
        BlockUpdateFlags::MOVE_BY_PISTON | BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
    let (axis, steps) = landing.turn.parts();
    let upended = axis != Axis::Y && steps != 0;
    let solid_blocks = first.len();
    let casing = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS | BlockUpdateFlags::KNOWN_SHAPE;
    let base = landing.base;
    if let Some(base) = base.filter(|b| !b.gone) {
        set_piston(host, level, base.pos, "extended", casing);
    }
    let mut machines = Vec::new();
    for (i, held) in first.into_iter().chain(last).enumerate() {
        let Some(pos) = landing.turn.place(landing.anchor, held.at) else { continue };
        if let Some(base) = base.filter(|b| b.pos == pos) {
            if !base.gone && id_of(&held.state) != "create:piston_extension_pole" {
                set_piston(host, level, pos, "retracted", casing);
            }
            continue;
        }
        let old = level.block_state(host, pos);
        let old_text = old.and_then(|b| host.block_state_string(b)).unwrap_or_default();
        let mut text = turned(&host.block_states(), &*host, pos, &held.state, landing.turn);
        // Fences, walls and stairs join up again where they are now.
        let halves = prop(&text, "half").is_some() && !id_of(&text).ends_with("_stairs") || prop(&text, "part").is_some();
        if i < solid_blocks
            && !halves
            && let Some(state) = host.block_state_id(&text)
            && let Ok(joined) = level.update_from_neighbour_shapes_typed(host, pos, state)
            && let Some(joined) = host.block_state_string(joined)
        {
            text = joined;
        }
        if prop(&text, "waterlogged").is_some() {
            let wet = old_text.starts_with("minecraft:water[level=0") || old_text == "minecraft:water";
            text = with(&text, "waterlogged", if wet { "true" } else { "false" });
        }
        if prop(&text, "visible").is_some() {
            text = with(&with(&text, "visible", if prop(&text, "open") == Some("true") { "false" } else { "true" }), "powered", "false");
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
        let id = id_of(&text);
        if crate::sliding_doors::is(id) && prop(&text, "half") == Some("lower") {
            crate::sliding_doors::ask(pos);
        }
        if id == crate::sticker::ID {
            crate::sticker::ask(pos);
        }
        if upended && (id.ends_with("_door") || matches!(id, "create:rope" | "create:pulley_magnet")) {
            let _ = level.destroy_block(host, pos, true, None, false);
            continue;
        }
        if let Some(data) = held.data
            && let Some(entity) = host.block_entity(level, pos)
            && let Err(error) = entity.replace_data(host, data)
        {
            eprintln!("create: {text} at {pos:?} lost what it held: {error:?}");
        }
        machines.extend(held.machine.map(|m| {
            let mut machine = persistence::turned_machine(m, landing.turn);
            persistence::turn_bracket(&mut machine, landing.turn, &text);
            (pos, id.to_owned(), machine)
        }));
        // `PulleyBlockEntity`: a pulley that was tipped over has let go of its rope.
        if upended && id == "create:rope_pulley"
            && let Some((_, _, machine)) = machines.last_mut()
        {
            persistence::take(machine, "Pulley");
        }
    }
    if let Ok(mut st) = state().lock() {
        for (pos, id, machine) in machines {
            persistence::restore(&*host, &mut st, pos, &id, &machine);
        }
    }
    if let Some(base) = base.filter(|b| b.gone) {
        let text = format!("create:mechanical_piston[facing={}]", base.facing.name());
        break_piston(host, level, base.pos, &text, true);
    }
    if let Some(owner) = landing.owner {
        crate::seats::put_down(host, level, owner, landing.anchor, landing.turn);
    }
    // `AllSoundEvents.CONTRAPTION_DISASSEMBLE`
    sound(host, level, landing.anchor, "minecraft:block.iron_trapdoor.close", 0.35, 0.75);
}

/// `Contraption.translateMultiblockControllers`: tanks and vaults keep their contents in one
/// block, the lowest corner of the whole.
fn settle_multiblocks(blocks: &mut [Held], anchor: Pos, turn: QuarterTurn) {
    let (axis, steps) = turn.parts();
    for key in ["FluidTank", "Vault"] {
        let mut wholes: BTreeMap<Pos, Vec<usize>> = BTreeMap::new();
        for (i, held) in blocks.iter().enumerate() {
            if let Some(Tag::Compound(part)) = held.machine.as_ref().and_then(|m| persistence::get(m, key)) {
                wholes.entry(persistence::controller_of(part).unwrap_or(held.at)).or_default().push(i);
            }
        }
        for (controller, parts) in wholes {
            if axis != Axis::Y && steps != 0 {
                // They can't be tipped over: every block starts alone again.
                for i in parts {
                    if let Some(Tag::Compound(part)) = blocks[i].machine.as_mut().and_then(|m| persistence::get_mut(m, key)) {
                        persistence::set_controller(part, None, true);
                    }
                }
                continue;
            }
            let at: Vec<Pos> = parts.iter().filter_map(|&i| turn.place(anchor, blocks[i].at)).collect();
            if at.len() != parts.len() {
                continue;
            }
            let lowest: Pos = std::array::from_fn(|c| at.iter().map(|p| p[c]).min().unwrap_or(0));
            let old = parts.iter().copied().find(|&i| blocks[i].at == controller);
            let new = parts.iter().zip(&at).find(|(_, p)| **p == lowest).map(|(&i, _)| i);
            let (Some(old), Some(new)) = (old, new) else { continue };
            if old != new {
                let take = |held: &mut Held| held.machine.as_mut().and_then(|m| persistence::take(m, key));
                let (a, b) = (take(&mut blocks[old]), take(&mut blocks[new]));
                for (i, part) in [(new, a), (old, b)] {
                    if let (Some(machine), Some(part)) = (blocks[i].machine.as_mut(), part) {
                        persistence::put(machine, key, part);
                    }
                }
            }
            for i in parts {
                if let Some(Tag::Compound(part)) = blocks[i].machine.as_mut().and_then(|m| persistence::get_mut(m, key)) {
                    persistence::set_controller(part, (i != new).then_some(lowest), false);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Entities
// ---------------------------------------------------------------------------------------------

/// A structure near an entity: where it was, where it is, and what it is made of.
type Near = (Place, Place, Arc<Solid>);

fn is_near(place: Place, solid: &Solid, [low, high]: [[f64; 3]; 2]) -> bool {
    let middle: [f64; 3] = std::array::from_fn(|i| (low[i] + high[i]) / 2.0);
    let size = (0..3).map(|i| (high[i] - low[i]).powi(2)).sum::<f64>().sqrt() / 2.0;
    let away = (0..3).map(|i| (middle[i] - place.at[i] - 0.5).powi(2)).sum::<f64>().sqrt();
    away <= solid.reach + size + 4.0
}

fn bounds([low, high]: [[f64; 3]; 2]) -> Bounds {
    Bounds::new(low, high)
}

/// `ContraptionCollider.collideEntities` for the player of this client.
pub fn push_local_player(host: &mut dyn ClientHost) {
    let near: Vec<Near> = {
        let Ok(mut st) = state().lock() else { return };
        if st.storage.bodies.is_empty() {
            return;
        }
        // The player is drawn a tick behind, so it has to stand where the structure is drawn a
        // tick from now.
        let ahead = st.server_clock.partial() + 1.0;
        let bodies = st.storage.bodies.values_mut();
        let moved = bodies.filter_map(|body| {
            let solid = body.solid.clone()?;
            let now = body.place(ahead);
            let before = body.seen.replace(now).unwrap_or(now);
            Some((before, now, solid))
        });
        moved.collect()
    };
    let Some(player) = host.local_player() else { return };
    let entity = player.entity();
    if player.is_spectator(host).unwrap_or(false) || entity.is_passenger(host).unwrap_or(false) {
        return;
    }
    let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
    for (before, now, solid) in near {
        let (Some(at), Some(corners), Some(velocity)) =
            (entity.position(host), entity.bounding_box(host), entity.velocity(host))
        else {
            return;
        };
        if !is_near(now, &solid, corners) {
            continue;
        }
        let body = collider::Body {
            bounds: bounds(corners),
            at,
            velocity,
            step: 0.6,
            local_player: true,
            no_bounce: sneaking,
        };
        let Some(push) = collider::push(body, &solid.boxes, before, now, |c| solid.cells.get(&c).copied()) else {
            continue;
        };
        if push.bounced {
            let sound = SoundPlay::at("minecraft:block.slime_block.fall", SoundSource::Blocks, at).with_volume(0.5);
            let _ = host.play_local_sound(&sound, 0);
            host.set_local_player_velocity(push.velocity);
            continue;
        }
        if let Some(by) = push.by {
            let _ = host.move_local_player_by(by);
        }
        if push.surface && let Some(at) = entity.position(host) {
            let [x, _, z] = now.carried(before, at);
            let _ = host.move_local_player_by([x, 0.0, z]);
        }
        host.set_local_player_velocity(push.velocity);
        if push.on_ground {
            host.set_local_player_on_ground(true);
        }
    }
}

/// The same for everything else in the level, and the fall of players who landed on something.
pub fn push_entities(host: &mut dyn ServerHost, level: LevelRef) {
    let near: Vec<Near> = {
        let Ok(st) = state().lock() else { return };
        let bodies = st.storage.bodies.values();
        bodies.filter_map(|b| Some((b.before, b.now, b.solid.clone()?))).collect()
    };
    for (before, now, solid) in near {
        let middle = now.at.map(|v| v + 0.5);
        let around = Bounds::new(middle, middle).grown(solid.reach + 2.0);
        for entity in level.entities_in(host, around.min, around.max).unwrap_or_default() {
            push_entity(host, level, entity, before, now, &solid);
        }
    }
}

fn push_entity(host: &mut dyn ServerHost, level: LevelRef, entity: EntityRef, before: Place, now: Place, solid: &Solid) {
    let (Some(at), Some(corners), Some(velocity), Some(id)) = (
        entity.position(host),
        entity.bounding_box(host),
        entity.velocity(host),
        entity.kind(host).map(|k| k.id(host)),
    ) else {
        return;
    };
    // `canCollideWith`
    if !is_near(now, solid, corners)
        || entity.no_physics(host).unwrap_or(false)
        || entity.is_hanging(host).unwrap_or(false)
        || entity.is_passenger(host).unwrap_or(false)
        || is_projectile(&id)
        || entity.piston_push_reaction(host) != Some(PushReaction::PushPull)
    {
        return;
    }
    let is_player = id == "minecraft:player";
    let living = !id.ends_with("_boat") && !id.ends_with("minecart") && !matches!(
        id.as_str(),
        "minecraft:item" | "minecraft:tnt" | "minecraft:falling_block" | "minecraft:experience_orb"
    );
    let body = collider::Body {
        bounds: bounds(corners),
        at,
        velocity,
        step: if living { 0.6 } else { 0.0 },
        local_player: false,
        no_bounce: false,
    };
    let Some(push) = collider::push(body, &solid.boxes, before, now, |c| solid.cells.get(&c).copied()) else {
        return;
    };
    if is_player {
        // Its client moves it.
        if push.surface || push.bounced {
            let _ = entity.reset_fall_distance(host);
        }
        return;
    }
    if push.bounced {
        let _ = level.play_sound(host, "minecraft:block.slime_block.fall", at, SoundSource::Blocks, 0.5, 1.0);
        let _ = entity.set_velocity(host, push.velocity);
        return;
    }
    if let Some(by) = push.by {
        let _ = entity.move_self(host, by);
    }
    let mut velocity = push.velocity;
    if push.surface {
        let _ = entity.reset_fall_distance(host);
        if let Some(at) = entity.position(host) {
            let [x, _, z] = now.carried(before, at);
            let _ = entity.move_self(host, [x, 0.0, z]);
        }
        if id == "minecraft:item" {
            velocity[0] *= 0.5;
            velocity[2] *= 0.5;
        }
    }
    let _ = entity.set_velocity(host, velocity);
}

fn is_projectile(id: &str) -> bool {
    let name = id.rsplit(':').next().unwrap_or("");
    name.ends_with("arrow") || name.ends_with("fireball") || name.ends_with("potion") || name.ends_with("wind_charge")
        || matches!(
            name,
            "snowball" | "egg" | "ender_pearl" | "experience_bottle" | "trident" | "wither_skull" | "shulker_bullet"
                | "llama_spit" | "dragon_fireball" | "firework_rocket" | "fishing_bobber" | "eye_of_ender"
        )
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

thread_local! {
    static CARRIED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// What the player looks at. Nothing on a moving structure is ever aimed at.
pub fn crosshair(host: &dyn ClientHost) -> Option<CrosshairTarget> {
    if CARRIED.get() { None } else { host.crosshair_target() }
}

/// The machines of a structure, where they are from its anchor. They stand still, but their shafts
/// and what they hold are drawn as if they stood in the world.
pub struct Ghost {
    st: Box<CreateState>,
    redstone: std::sync::Mutex<crate::redstone::Redstone>,
    solid: Arc<Solid>,
}

impl Ghost {
    fn new(host: &dyn Host, body: &Body, solid: &Arc<Solid>) -> Option<Self> {
        let machines = || body.blocks.iter().filter(|b| b.state.starts_with("create:"));
        machines().next()?;
        let mut st: Box<CreateState> = Box::default();
        let mut redstone = crate::redstone::Redstone::default();
        for held in machines() {
            let above = add(held.at, Dir::Up.vector());
            let basin = machines().any(|b| b.at == above && id_of(&b.state) == "create:basin");
            crate::adopt_ghost(&mut st, held.at, &held.state, basin);
            redstone.set_state(held.at, Some(&held.state));
        }
        let redstone = std::sync::Mutex::new(redstone);
        for held in machines() {
            if let Some(machine) = &held.machine {
                persistence::restore_redstone(host, &redstone, held.at, id_of(&held.state), machine);
                persistence::restore_ghost(host, &mut st, held.at, id_of(&held.state), machine);
            }
        }
        st.belts.rebuild(|pos| {
            let held = body.blocks.iter().find(|b| b.at == pos);
            held.and_then(|b| crate::belts::BeltSegment::from_state(&b.state))
                .map_or(crate::belts::Lookup::Other, crate::belts::Lookup::Belt)
        });
        let CreateState { belts, saves, .. } = &mut *st;
        persistence::fill_belts(belts, saves);
        Some(Self { st, redstone, solid: Arc::clone(solid) })
    }
}

/// Draws the machines that moving structures carry.
pub fn draw_ghosts(
    host: &dyn ClientHost,
    st: &mut CreateState,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let mut ghosts = std::mem::take(&mut st.ghosts);
    ghosts.retain(|owner, ghost| {
        let solid = st.storage.bodies.get(owner).and_then(|b| b.solid.as_ref());
        solid.is_some_and(|s| Arc::ptr_eq(s, &ghost.solid))
    });
    for (owner, body) in &st.storage.bodies {
        if let Some(solid) = &body.solid
            && !ghosts.contains_key(owner)
            && let Some(ghost) = Ghost::new(host, body, solid)
        {
            ghosts.insert(*owner, ghost);
        }
    }
    draw_shells(host, st, view, partial, draw);
    for (owner, ghost) in &mut ghosts {
        let Some(body) = st.storage.bodies.get(owner) else { continue };
        let place = body.place(partial);
        let middle: f64 = (0..3).map(|i| (place.at[i] + 0.5 - view.camera[i]).powi(2)).sum::<f64>().sqrt();
        if middle > 256.0 + ghost.solid.reach {
            continue;
        }
        // One set of models and names is enough.
        std::mem::swap(&mut st.models, &mut ghost.st.models);
        std::mem::swap(&mut st.item_names, &mut ghost.st.item_names);
        ghost.st.storage.carried_tools = body.tools.looks(place, partial);
        let from = WorldRenderView::new(place.to_local(view.camera), view.partial_tick, view.game_time);
        let mut moved = Moved { host, place, lights: HashMap::new(), draw };
        CARRIED.set(true);
        crate::draw_machines(host, &mut ghost.st, &from, partial, &mut moved);
        let CreateState { models, item_names, .. } = &mut *ghost.st;
        crate::render::draw_redstone(host, models, item_names, &ghost.redstone, &from, &mut moved);
        CARRIED.set(false);
        std::mem::swap(&mut st.models, &mut ghost.st.models);
        std::mem::swap(&mut st.item_names, &mut ghost.st.item_names);
    }
    st.ghosts = ghosts;
}

fn draw_shells(
    host: &dyn ClientHost,
    st: &mut CreateState,
    view: &WorldRenderView,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let CreateState { shells, storage, .. } = st;
    let resources = host.block_sprites_version();
    shells.retain(|owner, shell| {
        let solid = storage.bodies.get(owner).and_then(|b| b.solid.as_ref());
        shell.resources == resources && solid.is_some_and(|s| Arc::ptr_eq(s, &shell.solid))
    });
    for (owner, body) in &storage.bodies {
        let Some(solid) = &body.solid else { continue };
        let place = body.place(partial);
        let middle: f64 = (0..3).map(|i| (place.at[i] + 0.5 - view.camera[i]).powi(2)).sum::<f64>().sqrt();
        if middle > 256.0 + solid.reach {
            continue;
        }
        let shell = shells.entry(*owner).or_insert_with(|| Shell::new(host, body, solid));
        shell.draw(&mut Moved { host, place, lights: HashMap::new(), draw: &mut *draw });
    }
}

/// Takes what is drawn from a structure's anchor to where the structure is.
struct Moved<'a> {
    host: &'a dyn ClientHost,
    place: Place,
    lights: HashMap<Pos, LightCoords>,
    draw: &'a mut dyn WorldDrawContext,
}

impl Moved<'_> {
    fn light(&mut self, at: [f64; 3]) -> LightCoords {
        let cell = at.map(|v| v.floor() as i32);
        let host = self.host;
        *self.lights.entry(cell).or_insert_with(|| {
            crate::render::sample_light(host, host.client_session().client_level(), cell)
        })
    }

    fn instance(&mut self, instance: &ModelInstance) -> ModelInstance {
        let mut out = instance.clone();
        // The instance's own turn is about the corner of its block.
        out.origin = self.place.to_world(instance.origin);
        let t = instance.transform.map(f64::from);
        for column in 0..4 {
            let turned = self.place.rotate([t[column], t[4 + column], t[8 + column]]);
            for row in 0..3 {
                out.transform[row * 4 + column] = turned[row] as f32;
            }
        }
        if instance.light != LightCoords::FULL_BRIGHT {
            out.light = self.light(self.place.to_world(instance.origin.map(|v| v + 0.5)));
        }
        out
    }
}

impl WorldDrawContext for Moved<'_> {
    fn draw_model_instances(&mut self, model: ModelRef, instances: &[ModelInstance]) -> Result<(), InstanceError> {
        let moved: Vec<ModelInstance> = instances.iter().map(|i| self.instance(i)).collect();
        self.draw.draw_model_instances(model, &moved)
    }

    fn quads(&mut self, quads: &[WorldQuad]) -> Result<(), DrawError> {
        let place = self.place;
        let moved: Vec<WorldQuad> =
            quads.iter().map(|q| WorldQuad::new(q.corners.map(|c| place.to_world(c)), q.color, q.depth)).collect();
        self.draw.quads(&moved)
    }

    fn lines(&mut self, lines: &[WorldLine]) -> Result<(), DrawError> {
        let place = self.place;
        let moved: Vec<WorldLine> = lines
            .iter()
            .map(|l| WorldLine::new(place.to_world(l.from), place.to_world(l.to), l.color, l.width, l.depth))
            .collect();
        self.draw.lines(&moved)
    }

    fn usage(&self) -> WorldDrawUsage {
        self.draw.usage()
    }
}

/// `RenderShape.ENTITYBLOCK_ANIMATED`: the machine draws all of it.
const DRAWN_BY_MACHINE: [&str; 13] = [
    "create:cogwheel",
    "create:crushing_wheel",
    "create:crushing_wheel_controller",
    "create:flywheel",
    "create:gantry_shaft",
    "create:hand_crank",
    "create:large_cogwheel",
    "create:large_water_wheel",
    "create:powered_shaft",
    "create:shaft",
    "create:turntable",
    "create:water_wheel",
    "create:water_wheel_structure",
];

/// Blocks one can see into, all of them cubes: `HalfTransparentBlock.skipRendering` leaves out the
/// sides between two of a kind.
const SEE_THROUGH: [&str; 11] = [
    "create:framed_glass",
    "create:horizontal_framed_glass",
    "create:tiled_glass",
    "create:vertical_framed_glass",
    "minecraft:copper_grate",
    "minecraft:exposed_copper_grate",
    "minecraft:glass",
    "minecraft:honey_block",
    "minecraft:ice",
    "minecraft:oxidized_copper_grate",
    "minecraft:slime_block",
];
const SEE_THROUGH_TOO: [&str; 2] = ["minecraft:tinted_glass", "minecraft:weathered_copper_grate"];
const DYES: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple",
    "blue", "brown", "green", "red", "black",
];

/// The model of a block one can see into.
fn see_through(id: &str) -> Option<String> {
    let id = id.replace(":waxed_", ":");
    let stained = |d: &&str| id.strip_prefix("minecraft:").and_then(|n| n.strip_prefix(*d)) == Some("_stained_glass");
    if !SEE_THROUGH.contains(&id.as_str()) && !SEE_THROUGH_TOO.contains(&id.as_str()) && !DYES.iter().any(|d| stained(&d)) {
        return None;
    }
    Some(id.replace(':', ":block/"))
}

/// The models that have to be loaded for [`see_through`].
pub fn model_ids() -> impl Iterator<Item = String> {
    let plain = SEE_THROUGH.into_iter().chain(SEE_THROUGH_TOO).map(str::to_owned);
    plain.chain(DYES.map(|d| format!("minecraft:{d}_stained_glass"))).filter_map(|id| see_through(&id))
}

/// Whether [`draw_body`] draws it.
fn drawn_whole(id: &str) -> bool {
    !DRAWN_BY_MACHINE.contains(&id) && !crate::valves::is(id) && see_through(id).is_none()
}

/// `ClientContraption.RenderedBlocks`: a structure's glass and the like, and the sides of each that
/// a neighbour hides.
pub struct Shell {
    solid: Arc<Solid>,
    resources: u64,
    models: HashMap<String, Pieces>,
}

type Pieces = (ModelRef, Vec<(Pos, u8)>);

impl Shell {
    fn new(host: &dyn ClientHost, body: &Body, solid: &Arc<Solid>) -> Self {
        let blocks = host.block_states();
        let at: HashMap<Pos, &str> = body.blocks.iter().map(|b| (b.at, b.state.as_str())).collect();
        let opaque = |text: &str| host.block_state_id(text).and_then(|s| blocks.is_solid_render(s)).unwrap_or(false);
        let mut models: HashMap<String, Pieces> = HashMap::new();
        let joined = body.joined.get_or_init(|| connected::faces_of(&body.blocks));
        for (i, held) in body.blocks.iter().enumerate() {
            let id = id_of(&held.state);
            // Glass that joins is drawn with the other blocks that do.
            if joined.get(i).is_some_and(Option::is_some) {
                continue;
            }
            let Some(name) = see_through(id) else { continue };
            let hidden = Dir::ALL.into_iter().filter(|d| {
                at.get(&add(held.at, d.vector())).is_some_and(|next| id_of(next) == id || opaque(next))
            });
            let hidden = hidden.fold(0, |bits, d| bits | 1 << side_bit(d));
            if let Some((_, pieces)) = models.get_mut(&name) {
                pieces.push((held.at, hidden));
                continue;
            }
            let model = Identifier::parse(&name).ok().and_then(|n| host.render_assets().model(&n).ok());
            if let Some(model) = model {
                models.insert(name, (model, vec![(held.at, hidden)]));
            }
        }
        Self { solid: Arc::clone(solid), resources: host.block_sprites_version(), models }
    }

    fn draw(&self, moved: &mut Moved<'_>) {
        for (model, pieces) in self.models.values() {
            let copies: Vec<ModelInstance> = pieces
                .iter()
                .map(|(at, hidden)| {
                    let light = moved.light(moved.place.to_world(corner(*at).map(|v| v + 0.5)));
                    let turn = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0];
                    ModelInstance::new(corner(*at), turn, 0xFFFF_FFFF, light, Overlay::NONE).with_hidden_faces(*hidden)
                })
                .collect();
            let _ = moved.draw_model_instances(*model, &copies);
        }
    }
}

/// `Direction` order.
fn side_bit(side: Dir) -> u8 {
    match side {
        Dir::Down => 0,
        Dir::Up => 1,
        Dir::North => 2,
        Dir::South => 3,
        Dir::West => 4,
        Dir::East => 5,
    }
}

/// Draws a structure's chests and the like from the block entity at `pos`, which is as far as
/// Horizon draws those.
pub fn draw_body(host: &dyn ClientHost, pos: Pos, body: &Body, partial: f32, draw: &mut dyn BlockEntityDrawContext) {
    let level = host.client_session().client_level();
    let place = body.place(partial);
    let axis = match place.axis {
        Axis::X => [1.0, 0.0, 0.0],
        Axis::Y => [0.0, 1.0, 0.0],
        Axis::Z => [0.0, 0.0, 1.0],
    };
    let mut lights: HashMap<Pos, u32> = HashMap::new();
    draw.push();
    draw.translate(std::array::from_fn(|i| (place.at[i] - f64::from(pos[i])) as f32));
    draw.rotate_about(axis, place.angle, [0.5; 3]);
    let joined = body.joined.get_or_init(|| connected::faces_of(&body.blocks));
    for (i, held) in body.blocks.iter().enumerate() {
        let faces = joined.get(i).and_then(Option::as_ref);
        if faces.is_none() && !drawn_whole(id_of(&held.state)) {
            continue;
        }
        let Some(key) = host.block_key(id_of(&held.state)) else { continue };
        // The light where the block is now.
        let cell = place.to_world(corner(held.at).map(|v| v + 0.5)).map(|v| v.floor() as i32);
        let light = *lights.entry(cell).or_insert_with(|| crate::render::packed_light(host, level, cell));
        let list = held.state.strip_suffix(']').and_then(|s| s.split_once('[')).map_or("", |(_, l)| l);
        let properties: Vec<(&str, &str)> = list.split(',').filter_map(|p| p.split_once('=')).collect();
        draw.push();
        draw.translate(held.at.map(|v| v as f32));
        draw.set_light(light);
        if crate::copycats::is(id_of(&held.state)) {
            crate::copycats::draw_held(host, cell, &held.state, held.data.as_ref(), draw);
        } else if let Some(faces) = faces {
            connected::draw(faces, draw);
        } else {
            draw.block(key, &properties);
            if id_of(&held.state) == crate::sticker::ID {
                crate::sticker::draw_held(&held.state, draw);
            }
        }
        draw.pop();
    }
    draw.pop();
}

/// The structures that the block entity at `pos` draws.
fn drawn_from(st: &CreateState, block: &str, pos: Pos) -> Vec<Owner> {
    let owner = match block {
        "create:windmill_bearing" | "create:mechanical_bearing" => Owner::Bearing(pos),
        "create:clockwork_bearing" => {
            let hands = [Owner::Bearing(pos), Owner::MinuteHand(pos)];
            return hands.into_iter().filter(|o| st.storage.bodies.contains_key(o)).collect();
        }
        "create:mechanical_piston" | "create:sticky_mechanical_piston" => Owner::Piston(pos),
        "create:rope_pulley" => Owner::Pulley(pos),
        // The shaft that a carriage is on stays in the world, so that draws it.
        crate::gantries::SHAFT => {
            let found = st.storage.gantries.carried_by(pos).map(Owner::Gantry);
            return found.filter(|o| st.storage.bodies.contains_key(o)).collect();
        }
        _ => return Vec::new(),
    };
    st.storage.bodies.contains_key(&owner).then_some(owner).into_iter().collect()
}

struct CarriedBlocks;

#[horizon_mod]
impl BlockPart for CarriedBlocks {}

#[horizon_mod]
impl BlockEntityPart for CarriedBlocks {
    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let _in = crate::dims::at(host);
        let Ok(mut st) = state().lock() else { return };
        let partial = st.server_clock.partial();
        for owner in drawn_from(&st, event.block, event.pos) {
            if let Some(body) = st.storage.bodies.get(&owner) {
                draw_body(host, event.pos, body, partial, event.draw);
            }
        }
    }

    fn block_entity_render_bounding_box(
        &self,
        host: &dyn ClientHost,
        event: &mut BlockEntityRenderBoundingBoxEvent<'_>,
    ) {
        let _in = crate::dims::at(host);
        let Ok(st) = state().lock() else { return };
        let bodies = drawn_from(&st, event.block, event.pos);
        if !bodies.is_empty() {
            let own = Bounds::new(corner(event.pos), corner(event.pos).map(|v| v + 1.0));
            let around = bodies.iter().filter_map(|o| st.storage.bodies.get(o)).map(Body::extent);
            let all = around.fold(own, Bounds::joined).moved(corner(event.pos).map(|v| -v));
            let (low, high) = (all.min.map(|v| v as f32), all.max.map(|v| v as f32));
            *event.bounds = [low[0], low[1], low[2], high[0], high[1], high[2]];
        }
    }

    fn block_entity_view_distance(&self, _host: &dyn ClientHost, event: &mut BlockEntityViewDistanceEvent<'_>) {
        if OWNERS.iter().any(|(_, ids)| ids.contains(&event.block)) {
            event.distance = 256.0;
        }
    }
}

/// The blocks that draw what they move, by block entity type.
const OWNERS: [(&str, &[&str]); 5] = [
    ("windmill_bearing", &["create:windmill_bearing", "create:mechanical_bearing"]),
    ("clockwork_bearing", &["create:clockwork_bearing"]),
    ("mechanical_piston", &["create:mechanical_piston", "create:sticky_mechanical_piston"]),
    ("rope_pulley", &["create:rope_pulley"]),
    ("gantry_shaft", &[crate::gantries::SHAFT]),
];

pub fn register(registrar: &mut dyn Registrar) {
    let part: Arc<CarriedBlocks> = Arc::new(CarriedBlocks);
    for (name, ids) in OWNERS {
        let kind = registrar.declare_block_entity_type(name, ids.iter().map(|id| (*id).to_owned()).collect());
        if let Err(error) = registrar.attach_block_entity_part(&kind, "create_carried", part.clone()) {
            eprintln!("[create] what a {name} moves is not drawn: {error:?}");
        }
    }
}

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
    fn faces_that_hold_nothing() {
        let open = |state: &str| Dir::ALL.into_iter().filter(|d| unsupported(state, false, *d)).collect::<Vec<_>>();
        assert_eq!(open("create:mechanical_drill[facing=north]"), [Dir::North]);
        assert_eq!(open("create:rope_pulley[axis=x]"), [Dir::Down]);
        assert_eq!(open("create:piston_extension_pole[facing=up]").len(), 4);
        assert_eq!(open("create:sticker[extended=true,facing=up]"), []);
        assert_eq!(open("minecraft:white_carpet"), [Dir::Up]);
        assert_eq!(open("create:deployer[axis_along_first=true,facing=north]"), []);
    }

    #[test]
    fn a_second_structure_counts_the_glue_the_first_leaves() {
        let found = |used: &[usize]| Found { used: used.iter().copied().collect(), ..Found::default() };
        let mut second = found(&[0, 2, 3, 5]);
        second.follow(&found(&[1, 3, 4]));
        assert_eq!(second.used, BTreeSet::from([0, 1, 2]));
    }

    #[test]
    fn boxes_join_into_floors() {
        let cube = |at: Pos| Bounds::new([0.0; 3], [1.0; 3]).moved(corner(at));
        let floor: Vec<Bounds> = (0..3).flat_map(|x| (0..4).map(move |z| cube([x, 0, z]))).collect();
        assert_eq!(merged(floor), [Bounds::new([0.0; 3], [3.0, 1.0, 4.0])]);
        let slab = Bounds::new([0.0; 3], [1.0, 0.5, 1.0]);
        assert_eq!(merged(vec![slab, cube([1, 0, 0]), cube([3, 0, 0])]).len(), 3);
    }

    fn part(controller: Option<Pos>, amount: i32) -> Compound {
        let mut c = Compound::new();
        match controller {
            Some(at) => persistence::put(&mut c, "Controller", Tag::IntArray(at.to_vec())),
            None => persistence::put(&mut c, "Amount", Tag::Int(amount)),
        };
        let mut machine = Compound::new();
        persistence::put(&mut machine, "FluidTank", Tag::Compound(c));
        machine
    }

    fn tank_of(held: &Held) -> &Compound {
        match held.machine.as_ref().and_then(|m| persistence::get(m, "FluidTank")) {
            Some(Tag::Compound(c)) => c,
            other => panic!("{other:?}"),
        }
    }

    fn quarter(axis: Axis, degrees: f32) -> QuarterTurn {
        crate::engine::contraption::Rotation::new([0; 3], axis, degrees).unwrap().snapped()
    }

    fn wide_tank() -> Vec<Held> {
        let cells = [[1, 0, 0], [2, 0, 0], [1, 0, 1], [2, 0, 1]];
        cells.map(|at| Held {
            at,
            state: "create:fluid_tank".into(),
            machine: Some(part((at != [1, 0, 0]).then_some([1, 0, 0]), 7000)),
            ..Held::default()
        }).into()
    }

    /// The contents end up in the block that is the lowest corner after the turn.
    #[test]
    fn a_turned_tank_keeps_its_contents() {
        for degrees in [0.0, 90.0, 180.0, 270.0] {
            let mut blocks = wide_tank();
            let turn = quarter(Axis::Y, degrees);
            let anchor = [10, 5, 10];
            settle_multiblocks(&mut blocks, anchor, turn);
            let at = |b: &Held| turn.place(anchor, b.at).unwrap();
            let lowest: Pos = std::array::from_fn(|i| blocks.iter().map(|b| at(b)[i]).min().unwrap());
            for held in &blocks {
                let tank = tank_of(held);
                if at(held) == lowest {
                    assert_eq!(persistence::get(tank, "Amount"), Some(&Tag::Int(7000)), "{degrees}");
                    assert_eq!(persistence::controller_of(tank), None);
                } else {
                    assert_eq!(persistence::controller_of(tank), Some(lowest), "{degrees}");
                    assert_eq!(persistence::get(tank, "Amount"), None);
                }
            }
        }
    }

    #[test]
    fn a_tipped_tank_comes_apart() {
        let mut blocks = wide_tank();
        settle_multiblocks(&mut blocks, [0; 3], quarter(Axis::X, 90.0));
        assert!(blocks.iter().all(|b| persistence::controller_of(tank_of(b)).is_none()));
        assert_eq!(persistence::get(tank_of(&blocks[0]), "Amount"), Some(&Tag::Int(7000)));
        assert!(blocks.iter().all(|b| persistence::get(tank_of(b), "Uninitialized").is_some()));
    }

    #[test]
    fn a_structure_that_never_left_leaves_nothing_behind() {
        let mut st = CreateState::default();
        let owner = Owner::Bearing([0; 3]);
        let mut writes = Writes::default();
        let found = Found {
            blocks: vec![Held { state: "minecraft:stone".into(), ..Held::default() }],
            glue: vec![Volume::span([0; 3], [1, 0, 0])],
            ..Found::default()
        };
        launch(&mut st, owner, found, Place::still([5.0, 6.0, 7.0]), None, &mut writes);
        stop(&mut st, owner, [5, 6, 7], QuarterTurn::IDENTITY);
        assert!(st.storage.bodies.is_empty() && st.landings.is_empty());
        assert_eq!(st.storage.glue, [Volume::span([5, 6, 7], [6, 6, 7])]);
    }

    #[test]
    fn a_stopped_structure_is_shown_until_its_blocks_arrive() {
        let mut st = CreateState::default();
        let owner = Owner::Bearing([0; 3]);
        let held = Held { state: "minecraft:stone".into(), ..Held::default() };
        st.storage.bodies.insert(owner, Body::loaded(vec![held], Vec::new(), Place::still([1.0; 3])));
        stop(&mut st, owner, [1; 3], quarter(Axis::Y, 90.0));
        stop(&mut st, owner, [1; 3], quarter(Axis::Y, 90.0));
        assert_eq!(st.landings.len(), 1);
        assert!(!st.storage.bodies[&owner].alive());
        for _ in 0..2 {
            begin_tick(&mut st);
            assert_eq!(st.storage.bodies.len(), 1);
        }
        begin_tick(&mut st);
        assert!(st.storage.bodies.is_empty());
    }
}
