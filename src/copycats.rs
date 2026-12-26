//! `CopycatPanelBlock` and `CopycatStepBlock`: thin blocks that take the look of another block.
//!
//! Their model is part of the chunk's mesh, as Create's is. Left out: connected textures of the
//! material, smooth light, and the particles of walking and landing on one.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock, RwLock};

use mod_api::block::block_sprites::FaceSprite;
use mod_api::*;

use crate::belt_hooks::{block_string, is_wet, set_state};
use crate::dims::{self, PerLevel};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of, looks_from};
use crate::persistence::{child, get, put};
use crate::replace_prop_in_state_str as with;
use crate::tunnels::add;
use crate::windmills::is_free;
use crate::dir_from_api;

pub const PANEL: &str = "create:copycat_panel";
pub const STEP: &str = "create:copycat_step";
/// What one without a material looks like.
const BASE: &str = "create:copycat_base";
const WRENCH: &str = "create:wrench";

pub fn is(id: &str) -> bool {
    matches!(id, PANEL | STEP)
}

/// How one stands.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Form {
    Panel(Dir),
    Step { facing: Dir, top: bool },
}

pub fn form(text: &str) -> Option<Form> {
    let facing = prop(text, "facing").and_then(dir);
    match id_of(text) {
        PANEL => Some(Form::Panel(facing.unwrap_or(Dir::Up))),
        STEP => Some(Form::Step { facing: facing.unwrap_or(Dir::South), top: prop(text, "half") == Some("top") }),
        _ => None,
    }
}

impl Form {
    /// `canFaceBeOccluded`
    fn covers(self, side: Dir) -> bool {
        match self {
            Form::Panel(facing) => facing.opposite() == side,
            Form::Step { top, .. } if side.axis() == Axis::Y => top == (side == Dir::Up),
            Form::Step { facing, .. } => facing == side,
        }
    }

    /// `shouldFaceAlwaysRender`: the sides inside the block.
    fn inner(self, side: Dir) -> bool {
        self.covers(side.opposite())
    }

    /// `isOccluded` of either block.
    fn occluded(self, other: Form, side: Dir) -> bool {
        match (self, other) {
            (Form::Panel(a), Form::Panel(b)) => {
                a.opposite() == b && side == a || a == b && side.axis() != a.axis()
            }
            (Form::Step { facing: a, top }, Form::Step { facing: b, top: other }) => {
                let vertical = side.axis() == Axis::Y;
                if top != other {
                    return vertical && (side == Dir::Up) == top;
                }
                !vertical && (a.opposite() == b && side == a || a == b && side.axis() != a.axis())
            }
            _ => false,
        }
    }
}

/// `CopycatSpecialCases.isBarsMaterial`
fn is_bars(id: &str) -> bool {
    id.ends_with("_bars") && id != "create:copycat_bars"
}

/// `CopycatSpecialCases.isTrapdoorMaterial`
fn is_trapdoor(id: &str) -> bool {
    id.ends_with("_trapdoor")
}

/// `HalfTransparentBlock.skipRendering`: hides the sides between two of the same.
fn is_clear(id: &str) -> bool {
    let name = id.split(':').nth(1).unwrap_or(id);
    name.ends_with("glass") || name.ends_with("_grate") || matches!(name, "ice" | "frosted_ice" | "slime_block" | "honey_block")
}

/// Create's own full blocks with a block entity, which the game doesn't know of.
const MACHINES: &[&str] = &[
    "adjustable_chain_gearshift", "chain_conveyor", "chute", "clockwork_bearing", "clutch", "content_observer",
    "creative_fluid_tank", "crushing_wheel", "crushing_wheel_controller", "elevator_contact", "encased_chain_drive",
    "encased_fan", "encased_fluid_pipe", "fluid_tank", "gantry_carriage", "gearbox", "gearshift", "hose_pulley",
    "item_vault", "large_water_wheel", "linear_chassis", "mechanical_bearing", "mechanical_crafter", "mechanical_piston",
    "mechanical_press", "mechanical_roller", "packager", "radial_chassis", "redstone_requester", "repackager",
    "rope_pulley", "secondary_linear_chassis", "sequenced_gearshift", "smart_chute", "speedometer", "sticker",
    "sticky_mechanical_piston", "stockpile_switch", "stressometer", "track_observer", "track_signal", "water_wheel",
    "water_wheel_structure", "windmill_bearing",
];

/// `instanceof EntityBlock`
fn has_entity(host: &dyn Host, block: BlockState, id: &str) -> bool {
    let own = id.strip_prefix("create:").is_some_and(|n| {
        MACHINES.contains(&n) || n.ends_with("_encased_shaft") || n.ends_with("_encased_cogwheel")
            || n.ends_with("_encased_large_cogwheel")
    });
    own || host.block_states().has_block_entity(block).unwrap_or(true)
}

/// The faces of a block that a copycat can look like.
#[derive(Default)]
struct Material {
    state: Option<BlockState>,
    sides: [Vec<FaceSprite>; 6],
}

/// Everything the mesher needs, which has no game to ask.
#[derive(Default)]
struct Catalogue {
    copycats: HashMap<BlockState, Form>,
    solid: HashSet<BlockState>,
    clear: HashMap<BlockState, String>,
    materials: HashMap<String, Material>,
    /// The properties of each block in name order, as its default state has them.
    properties: HashMap<String, Vec<(String, String)>>,
}

static CATALOGUE: RwLock<Option<Arc<Catalogue>>> = RwLock::new(None);

fn catalogue() -> Option<Arc<Catalogue>> {
    CATALOGUE.read().ok()?.clone()
}

fn properties_of(text: &str) -> Vec<(String, String)> {
    let list = text.strip_suffix(']').and_then(|s| s.split_once('[')).map_or("", |(_, l)| l);
    list.split(',').filter_map(|p| p.split_once('=')).map(|(k, v)| (k.to_owned(), v.to_owned())).collect()
}

/// Whether the block may be a material, as far as a client can tell.
fn may_wear(host: &dyn Host, block: BlockState, id: &str) -> bool {
    if id == BASE || is_bars(id) || is_trapdoor(id) || id == "minecraft:barrel" {
        return true;
    }
    let states = host.block_states();
    if has_entity(host, block, id)
        || id.ends_with("_stairs")
        || matches!(id, "minecraft:dirt_path" | "minecraft:farmland" | "minecraft:cactus")
    {
        return false;
    }
    let boxes = match states.collision(block) {
        Some(StateCollision::Fixed(boxes) | StateCollision::Contextual(boxes)) => boxes,
        _ => return false,
    };
    // Soul sand and honey are only lower or narrower to walk on.
    let ends = |i: usize| {
        let low = boxes.iter().map(|b| f64::from(b[i])).fold(1.0, f64::min);
        let high = boxes.iter().map(|b| f64::from(b[i + 3])).fold(0.0, f64::max);
        low <= 1.0 / 16.0 && high >= 14.0 / 16.0
    };
    !boxes.is_empty() && (0..3).all(ends)
}

/// Called when the resources have loaded, before a world is shown.
pub fn load(host: &dyn ClientHost) {
    let mut all = Catalogue::default();
    let states = host.block_states();
    let mut wanted: Vec<(BlockState, String)> = Vec::new();
    for key in host.block_keys() {
        let Some(range) = states.states_of(key) else { continue };
        let first = range.first();
        let Some(name) = host.block_state_string(first) else { continue };
        let id = id_of(&name).to_owned();
        let default = host.block_state_default(key).unwrap_or(first);
        let wears = may_wear(host, default, &id);
        if let Some(name) = host.block_state_string(default).filter(|_| wears) {
            all.properties.insert(id.clone(), properties_of(&name));
        }
        for block in range.iter() {
            if states.is_solid_render(block).unwrap_or(false) {
                all.solid.insert(block);
            }
            if is_clear(&id) {
                all.clear.insert(block, id.clone());
            }
            if !wears && !is(&id) {
                continue;
            }
            let Some(text) = host.block_state_string(block) else { continue };
            match form(&text) {
                Some(form) => {
                    all.copycats.insert(block, form);
                }
                None => wanted.push((block, text)),
            }
        }
    }
    let asked: Vec<BlockState> = wanted.iter().map(|w| w.0).collect();
    for ((block, text), sprites) in wanted.into_iter().zip(host.block_sprites(&asked)) {
        let Some(sprites) = sprites else { continue };
        all.materials.insert(text, Material { state: Some(block), sides: sprites.sides });
    }
    if let Ok(mut place) = CATALOGUE.write() {
        *place = Some(Arc::new(all));
    }
}

fn text_of(tag: &Tag) -> Option<String> {
    match tag {
        Tag::String(s) => s.to_string().ok(),
        _ => None,
    }
}

impl Catalogue {
    /// The state that a block entity's `Material` names.
    fn material_of(&self, data: Option<&Compound>) -> String {
        let read = || {
            let saved = child(data?, "Material")?;
            let id = get(saved, "Name").and_then(text_of)?;
            let keys = self.properties.get(&id)?;
            let values = child(saved, "Properties");
            let list: Vec<String> = keys
                .iter()
                .map(|(k, default)| {
                    let saved = values.and_then(|v| get(v, k)).and_then(text_of);
                    format!("{k}={}", saved.as_ref().unwrap_or(default))
                })
                .collect();
            Some(if list.is_empty() { id } else { format!("{id}[{}]", list.join(",")) })
        };
        read().filter(|m| self.materials.contains_key(m)).unwrap_or_else(|| BASE.to_owned())
    }
}

/// One quad of a copycat, in blocks from its corner. The corners go as a model face's do: top left,
/// bottom left, bottom right, top right.
struct Quad {
    sprite: String,
    corners: [[f32; 3]; 4],
    /// In texels of 16 per side.
    uv: [f32; 4],
    /// The way it looks.
    side: Dir,
    /// The side of the block that it is drawn with, or `None` when nothing hides it.
    cull: Option<Dir>,
    tint: Option<TintSource>,
    tint_index: i32,
    translucent: bool,
    shaded: bool,
}

const SIDES: [Dir; 6] = [Dir::Down, Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East];

fn to_api(side: Dir) -> Direction {
    Direction::ALL[SIDES.iter().position(|d| *d == side).unwrap_or(0)]
}

fn axis_index(side: Dir) -> usize {
    match side.axis() {
        Axis::X => 0,
        Axis::Y => 1,
        Axis::Z => 2,
    }
}

fn forward(side: Dir) -> bool {
    side.vector().iter().sum::<i32>() > 0
}

type Box3 = ([f32; 3], [f32; 3]);

/// Which part of the material each piece shows, how far that is moved, and the sides it lacks.
fn pieces(form: Form) -> Vec<(Box3, [f32; 3], Vec<Dir>)> {
    let mut all = Vec::new();
    match form {
        // `CopycatPanelModel.getCroppedQuads`
        Form::Panel(facing) => {
            let axis = axis_index(facing);
            for front in [true, false] {
                let (low, high) = match (front, forward(facing)) {
                    (true, true) => (0.0, 1.0 / 16.0),
                    (true, false) => (15.0 / 16.0, 1.0),
                    (false, true) => (14.0 / 16.0, 1.0),
                    (false, false) => (0.0, 2.0 / 16.0),
                };
                let (mut from, mut to) = ([0.0; 3], [1.0; 3]);
                (from[axis], to[axis]) = (low, high);
                let by = if front { 0.0 } else { -13.0 / 16.0 };
                let missing = if front { facing } else { facing.opposite() };
                all.push(((from, to), facing.vector().map(|v| v as f32 * by), vec![missing]));
            }
        }
        // `CopycatStepModel.getCroppedQuads`
        Form::Step { facing, top: upper } => {
            let axis = axis_index(facing);
            for top in [true, false] {
                for front in [true, false] {
                    let (mut from, mut to) = ([0.0; 3], [1.0; 3]);
                    (from[1], to[1]) = if top { (0.75, 1.0) } else { (0.0, 0.25) };
                    (from[axis], to[axis]) = if front != forward(facing) { (0.75, 1.0) } else { (0.0, 0.25) };
                    let mut by = facing.vector().map(|v| if front { v as f32 * 0.5 } else { 0.0 });
                    if top != upper {
                        by[1] += if upper { 0.5 } else { -0.5 };
                    }
                    let missing = vec![
                        if front { facing } else { facing.opposite() },
                        if top { Dir::Down } else { Dir::Up },
                    ];
                    all.push(((from, to), by, missing));
                }
            }
        }
    }
    all
}

/// The part of a box that a face covers: `rect` counts along two axes of the block.
fn clipped((mut from, mut to): Box3, side: Dir, rect: [f32; 4]) -> Option<Box3> {
    let axes = match side.axis() {
        Axis::X => [2, 1],
        Axis::Y => [0, 2],
        Axis::Z => [0, 1],
    };
    for (i, axis) in axes.into_iter().enumerate() {
        from[axis] = from[axis].max(rect[i]);
        to[axis] = to[axis].min(rect[i + 2]);
        if to[axis] - from[axis] < 1e-4 {
            return None;
        }
    }
    Some((from, to))
}

fn from_face(face: &FaceSprite, side: Dir, area: Box3, by: [f32; 3], cull: Option<Dir>) -> Option<Quad> {
    let (from, to) = clipped(area, side, face.rect)?;
    let (corners, uv) = face.quad_on(to_api(side), from, to)?;
    Some(Quad {
        sprite: face.texture.clone(),
        corners: corners.map(|c| std::array::from_fn(|i| c[i] + by[i])),
        uv,
        side,
        cull,
        tint: face.tint,
        tint_index: face.tint_index,
        translucent: face.translucent,
        shaded: true,
    })
}

fn quads(form: Form, material: &str, all: &Catalogue) -> Vec<Quad> {
    let Some(look) = all.materials.get(material) else { return Vec::new() };
    let id = id_of(material);
    let panel = match form {
        Form::Panel(facing) => Some(facing),
        Form::Step { .. } => None,
    };
    if let Some(facing) = panel.filter(|_| is_bars(id)) {
        // The particle texture, which is that of the bars themselves.
        let plain = [2, 3, 4, 5, 0, 1].into_iter().find_map(|i| look.sides[i].first());
        return plain.map_or_else(Vec::new, |plain| {
            bars(facing, &plain.texture, &look.sides[1].first().unwrap_or(plain).texture)
        });
    }
    let mut out = Vec::new();
    for (index, side) in SIDES.into_iter().enumerate() {
        for face in &look.sides[index] {
            // A trapdoor stays as it is.
            if panel.is_some() && is_trapdoor(id) {
                let (mut from, mut to) = ([0.0; 3], [1.0; 3]);
                let axis = axis_index(side);
                if forward(side) {
                    to[axis] -= face.inset;
                } else {
                    from[axis] += face.inset;
                }
                let cull = (face.inset < 0.001).then_some(side);
                out.extend(from_face(face, side, (from, to), [0.0; 3], cull));
                continue;
            }
            for (piece, by, missing) in pieces(form) {
                if !missing.contains(&side) {
                    out.extend(from_face(face, side, piece, by, Some(side).filter(|s| !form.inner(*s))));
                }
            }
        }
    }
    out
}

/// The corners of a face of a model's element, and its texture's, as `FaceBakery` lays them.
fn element_face(from: [f32; 3], to: [f32; 3], side: Dir) -> [[f32; 3]; 4] {
    let ([a, b, c], [x, y, z]) = (from.map(|v| v / 16.0), to.map(|v| v / 16.0));
    match side {
        Dir::Down => [[a, b, z], [a, b, c], [x, b, c], [x, b, z]],
        Dir::Up => [[a, y, c], [a, y, z], [x, y, z], [x, y, c]],
        Dir::North => [[x, y, c], [x, b, c], [a, b, c], [a, y, c]],
        Dir::South => [[a, y, z], [a, b, z], [x, b, z], [x, y, z]],
        Dir::West => [[a, y, c], [a, b, c], [a, b, z], [a, y, z]],
        Dir::East => [[x, y, z], [x, b, z], [x, b, c], [x, y, c]],
    }
}

type BarFace = ([f32; 3], [f32; 3], Dir, [f32; 4], usize, Option<Dir>);

/// `copycat_panel/bars.json` and `bars_vertical.json`: from, to, side, uv, quarter turns, cullface.
fn bar_faces(vertical: bool) -> Vec<BarFace> {
    use Dir::{Down, East, North, South, Up, West};
    let full = [0.0, 0.0, 16.0, 16.0];
    if vertical {
        let flat = ([0.0, 0.95, 0.0], [16.0, 1.05, 16.0]);
        let mut all = vec![(flat.0, flat.1, Up, full, 0, None), (flat.0, flat.1, Down, full, 0, None)];
        for side in [North, East, South, West] {
            all.push(([0.0; 3], [16.0, 2.0, 16.0], side, [7.0, 0.0, 9.0, 16.0], 1, Some(side)));
            // Turned inside out, for those who look at the edge from within.
            all.push(([0.05, 1.95, 0.05], [15.95, 0.05, 15.95], side, [9.0, 0.0, 7.0, 16.0], 1, Some(side)));
        }
        return all;
    }
    let flat = ([0.0, 0.0, 0.95], [16.0, 16.0, 1.05]);
    let mut all = vec![(flat.0, flat.1, North, full, 0, None), (flat.0, flat.1, South, [16.0, 0.0, 0.0, 16.0], 0, None)];
    let (tall, wide) = ([7.0, 16.0, 9.0, 0.0], [9.0, 0.0, 7.0, 16.0]);
    for (from, to, cull) in [([15.95, 0.0, 0.0], [16.0, 16.0, 2.0], East), ([0.0; 3], [0.05, 16.0, 2.0], West)] {
        all.push((from, to, East, tall, 2, Some(cull)));
        all.push((from, to, West, [9.0, 16.0, 7.0, 0.0], 2, Some(cull)));
    }
    for (from, to, cull) in [([0.0, 15.95, 0.0], [16.0, 16.0, 2.0], Up), ([0.0; 3], [16.0, 0.05, 2.0], Down)] {
        all.push((from, to, Up, wide, 3, Some(cull)));
        all.push((from, to, Down, wide, 1, Some(cull)));
    }
    all
}

/// `CopycatBarsModel`
fn bars(facing: Dir, plain: &str, edge: &str) -> Vec<Quad> {
    let vertical = facing.axis() == Axis::Y;
    let turn = |p: [f32; 3]| -> [f32; 3] {
        let [x, y, z] = p.map(|v| v - 0.5);
        let [x, y, z] = match facing {
            Dir::Up | Dir::South => [x, y, z],
            Dir::Down => [x, -y, -z],
            Dir::West => [-z, y, x],
            Dir::North => [-x, y, -z],
            Dir::East => [z, y, -x],
        };
        [x + 0.5, y + 0.5, z + 0.5]
    };
    let turned = |side: Dir| {
        let [x, y, z] = turn(side.vector().map(|v| v as f32 + 0.5)).map(|v| (v - 0.5).round() as i32);
        SIDES.into_iter().find(|d| d.vector() == [x, y, z]).unwrap_or(side)
    };
    bar_faces(vertical)
        .into_iter()
        .map(|(from, to, side, uv, quarters, cull)| {
            let corners = element_face(from, to, side).map(turn);
            let cull = cull.map(turned);
            let edged = cull.is_some_and(|c| vertical || c.axis() == Axis::Y);
            Quad {
                sprite: if edged { edge } else { plain }.to_owned(),
                // The corner that shows the texture's own first corner goes first.
                corners: std::array::from_fn(|i| corners[(i + 4 - quarters) % 4]),
                uv,
                side: turned(side),
                cull,
                tint: None,
                tint_index: -1,
                translucent: false,
                shaded: !vertical || cull.is_none(),
            }
        })
        .collect()
}

/// `CopycatModel.gatherOcclusionData`, and what the game itself leaves out.
fn hidden(all: &Catalogue, level: &dyn BlockAndTintGetter, pos: Pos, form: Form, material: &str, side: Dir) -> bool {
    let next = add(pos, side.vector());
    let there = level.block_state(next);
    if let Some(&other) = all.copycats.get(&there) {
        let theirs = all.material_of(level.model_data(next));
        let same = is_clear(id_of(material)) && id_of(&theirs) == id_of(material);
        return match (form, other) {
            (Form::Panel(a), Form::Panel(b)) if is_bars(id_of(material)) && is_bars(id_of(&theirs)) => a == b,
            (Form::Panel(_), Form::Panel(b)) => same && (other.occluded(form, side) || b == side),
            (Form::Step { .. }, Form::Step { .. }) => same && other.occluded(form, side.opposite()),
            (_, Form::Panel(b)) => same && form.covers(side) && b == side,
            _ => false,
        };
    }
    if all.solid.contains(&there) {
        return true;
    }
    form.covers(side) && is_clear(id_of(material)) && all.clear.get(&there).is_some_and(|id| id == id_of(material))
}

fn atlas_name(texture: &str) -> String {
    if texture.contains(':') { texture.to_owned() } else { format!("minecraft:{texture}") }
}

fn multiply(color: u32, by: f32) -> u32 {
    let part = |shift: u32| (((color >> shift & 0xFF) as f32 * by).round() as u32).min(255) << shift;
    0xFF00_0000 | part(16) | part(8) | part(0)
}

/// What each copycat of a section looks like on this client, as it was last meshed.
static SHOWN: Mutex<Option<HashMap<Pos, HashMap<Pos, String>>>> = Mutex::new(None);

fn section_of(pos: Pos) -> Pos {
    pos.map(|v| v.div_euclid(16) * 16)
}

fn shown(pos: Pos) -> Option<String> {
    let all = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
    all.as_ref()?.get(&section_of(pos))?.get(&pos).cloned()
}

struct CopycatMesh;

impl SectionGeometry for CopycatMesh {
    fn add(&self, origin: [i32; 3], context: &mut dyn SectionGeometryContext) {
        let Some(all) = catalogue() else { return };
        let mut found: HashMap<Pos, String> = HashMap::new();
        let mut ready: Vec<(String, SectionQuad)> = Vec::new();
        {
            let level = context.level();
            for at in 0..4096 {
                let inside = [at & 15, at >> 8, at >> 4 & 15];
                let pos = add(origin, inside);
                let Some(&form) = all.copycats.get(&level.block_state(pos)) else { continue };
                let material = all.material_of(level.model_data(pos));
                let covered = SIDES.map(|side| hidden(&all, level, pos, form, &material, side));
                let light = |at: Pos| {
                    [LightLayer::Sky, LightLayer::Block].map(|l| level.brightness(l, at).clamp(0, 15) as u8)
                };
                // `emissiveRendering`
                let glows = id_of(&material) == "minecraft:magma_block";
                for quad in quads(form, &material, &all) {
                    let side = quad.cull.and_then(|c| SIDES.iter().position(|d| *d == c));
                    if side.is_some_and(|i| covered[i]) {
                        continue;
                    }
                    let tint = match quad.tint {
                        Some(TintSource::Fixed(color)) => color,
                        Some(TintSource::Grass) => level.block_tint(pos, ColorResolver::Grass),
                        Some(TintSource::Foliage) => level.block_tint(pos, ColorResolver::Foliage),
                        Some(TintSource::DryFoliage) => level.block_tint(pos, ColorResolver::DryFoliage),
                        Some(TintSource::Water) => level.block_tint(pos, ColorResolver::Water),
                        _ => 0xFFFF_FFFF,
                    };
                    let shade = if quad.shaded { level.shade(to_api(quad.side)) } else { 1.0 };
                    let [u0, v0, u1, v1] = quad.uv.map(|v| v / 16.0);
                    let from = quad.cull.map_or(pos, |c| add(pos, c.vector()));
                    ready.push((atlas_name(&quad.sprite), SectionQuad {
                        positions: quad.corners.map(|c| std::array::from_fn(|i| c[i] + inside[i] as f32)),
                        uvs: [[u0, v0], [u0, v1], [u1, v1], [u1, v0]],
                        color: multiply(tint, shade),
                        light: if glows { [15, 15] } else { light(from) },
                        translucent: quad.translucent,
                    }));
                }
                found.insert(pos, material);
            }
        }
        for (sprite, quad) in ready {
            if !context.add(&sprite, quad) {
                break;
            }
        }
        let mut shown = SHOWN.lock().unwrap_or_else(|e| e.into_inner());
        let shown = shown.get_or_insert_default();
        if found.is_empty() {
            shown.remove(&origin);
        } else {
            shown.insert(origin, found);
        }
    }
}

pub fn add_section_geometry(event: &mut AddSectionGeometryEvent<'_>) {
    event.renderers.register(Arc::new(CopycatMesh));
}

/// Draws one that a structure carries, at the origin of `draw`.
pub fn draw_held(host: &dyn ClientHost, at: Pos, text: &str, data: Option<&Compound>, draw: &mut dyn BlockEntityDrawContext) {
    let (Some(all), Some(form)) = (catalogue(), form(text)) else { return };
    let material = all.material_of(data);
    let block = all.materials.get(&material).and_then(|m| m.state);
    for quad in quads(form, &material, &all) {
        let tint = block.filter(|_| quad.tint.is_some()).and_then(|b| host.block_tint_color(b, quad.tint_index, at));
        draw.quad(&quad.sprite, quad.corners, quad.uv, tint.unwrap_or(0xFF_FFFF));
    }
}

/// What the server knows of one: its material, and the item that was used up for it.
#[derive(Clone, Debug, Default, PartialEq)]
struct Known {
    material: Option<BlockState>,
    text: String,
    item: Option<ItemStack>,
}

static KNOWN: PerLevel<Option<HashMap<Pos, Known>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);
/// Those that are more or less slippery than the rest, in any level: that hook has no level.
static SLIPPERY: Mutex<Option<HashMap<Pos, f32>>> = Mutex::new(None);

/// What broken ones held, until the level can be written to.
static DROPS: PerLevel<Vec<(Pos, ItemStack)>> = PerLevel::new([const { Mutex::new(Vec::new()) }; dims::SLOTS]);

pub fn forget_world() {
    *KNOWN.lock() = None;
    DROPS.lock().clear();
    *SLIPPERY.lock().unwrap_or_else(|e| e.into_inner()) = None;
    *SHOWN.lock().unwrap_or_else(|e| e.into_inner()) = None;
}

fn known(pos: Pos) -> Option<Known> {
    KNOWN.lock().as_ref()?.get(&pos).cloned()
}

/// The state of the material at `pos`, unless it has none of its own.
fn worn(pos: Pos) -> Option<BlockState> {
    known(pos)?.material
}

/// For hooks that don't say which level it is.
fn worn_anywhere(pos: Pos) -> Option<BlockState> {
    let mut found = None;
    dims::each(|| found = found.or_else(|| worn(pos)));
    found
}

fn read(host: &dyn Host, data: &Compound) -> Known {
    let material = child(data, "Material").and_then(|c| host.block_state_from_nbt(c));
    let text = material.and_then(|m| host.block_state_string(m)).filter(|t| id_of(t) != BASE);
    Known {
        material: material.filter(|_| text.is_some()),
        text: text.unwrap_or_else(|| BASE.to_owned()),
        item: child(data, "Item").and_then(|c| ItemStack::from_saved_nbt(host, c)),
    }
}

fn remember(host: &dyn Host, pos: Pos, known: Known) {
    let friction = known.material.and_then(|m| host.block_states().friction(m)).filter(|f| *f != 0.6);
    let mut all = SLIPPERY.lock().unwrap_or_else(|e| e.into_inner());
    let all = all.get_or_insert_default();
    match friction {
        Some(friction) => all.insert(pos, friction),
        None => all.remove(&pos),
    };
    KNOWN.lock().get_or_insert_default().insert(pos, known);
}

/// `setMaterial` and `setConsumedItem`
fn store(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, material: &str, item: Option<ItemStack>) {
    let Some(block) = host.block_state_id(material) else { return };
    let mut data = Compound::new();
    if let Some(saved) = host.block_state_nbt(block) {
        put(&mut data, "Material", Tag::Compound(saved));
    }
    if let Some(saved) = item.as_ref().and_then(|i| i.to_saved_nbt(&*host)) {
        put(&mut data, "Item", Tag::Compound(saved));
    }
    let known = read(&*host, &data);
    let material = known.material;
    remember(&*host, pos, known);
    if let Some(entity) = host.block_entity(level, pos) {
        let _ = entity.replace_data(host, data);
    }
    shine(host, level, pos, material);
}

/// Puts the light of the material in the block's state. Create has a light manager for it.
fn shine(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, material: Option<BlockState>) {
    let light = material.and_then(|m| host.block_states().light_emission(m)).unwrap_or(0).to_string();
    let Some(text) = block_string(&*host, level, pos).filter(|t| is(id_of(t))) else { return };
    if prop(&text, "light") != Some(light.as_str()) {
        set_state(host, level, pos, &with(&text, "light", &light));
    }
}

/// The state as Create has it.
fn unlit(text: &str) -> String {
    with(text, "light", "0")
}

/// `setMaterial`: a new material turns the way that a copycat beside it has it.
fn like_beside(host: &dyn Host, level: LevelRef, pos: Pos, text: &str, old: &str, material: String) -> String {
    if id_of(old) == id_of(&material) {
        return material;
    }
    let beside = |side: Dir| {
        let next = add(pos, side.vector());
        block_string(host, level, next).filter(|t| unlit(t) == unlit(text))?;
        known(next).map(|k| k.text).filter(|t| id_of(t) == id_of(&material))
    };
    SIDES.into_iter().find_map(beside).unwrap_or(material)
}

/// `cycleMaterial`
fn cycled(material: &str, exists: &dyn Fn(&str) -> bool) -> Option<String> {
    let step = |key: &str, order: &[&str]| {
        let now = order.iter().position(|v| Some(*v) == prop(material, key))?;
        let next = (1..=order.len()).map(|i| with(material, key, order[(now + i) % order.len()]));
        next.into_iter().find(|t| exists(t))
    };
    let has = |key: &str| prop(material, key).is_some();
    if has("half") && prop(material, "open") == Some("true") {
        return step("half", &["top", "bottom"]);
    }
    if has("facing") {
        // One that can look up goes through all six.
        let all = ["up", "down"].iter().all(|v| exists(&with(material, "facing", v)));
        let order: &[&str] = if all { &["north", "east", "south", "west", "up", "down"] } else { &["north", "east", "south", "west"] };
        return step("facing", order);
    }
    if has("axis") {
        return step("axis", &["x", "y", "z"]);
    }
    ["lit", "powering"].into_iter().find(|k| has(k)).and_then(|k| step(k, &["true", "false"]))
}

/// `getAcceptedBlockState`. A client passes no level and goes by what it can tell.
fn accepted(
    host: &dyn Host,
    level: Option<LevelRef>,
    pos: Pos,
    panel: bool,
    item: ItemKey,
    face: Option<Dir>,
) -> Option<String> {
    let block = host.item_block(item)?;
    let default = host.block_state_default(block)?;
    let text = host.block_state_string(default)?;
    let id = id_of(&text);
    if is(id) {
        return None;
    }
    let tagged = |tag: &str| host.block_in_tag(block, tag).unwrap_or(false);
    let regardless = panel && (is_bars(id) || is_trapdoor(id));
    if !regardless && !tagged("create:copycat_allow") {
        if tagged("create:copycat_deny")
            || has_entity(host, default, id)
            || id.ends_with("_stairs")
        {
            return None;
        }
        let fits = match level {
            None => may_wear(host, default, id),
            Some(level) => {
                let outline = level.block_shape(host, default, pos, BlockShapeKind::Outline)?;
                let collides = level.block_shape(host, default, pos, BlockShapeKind::Collision)?;
                let whole = (0..3).all(|i| {
                    outline.iter().any(|b| b[i] <= 1e-6) && outline.iter().any(|b| b[i + 3] >= 1.0 - 1e-6)
                });
                whole && !collides.is_empty()
            }
        };
        if !fits {
            return None;
        }
    }
    let Some(face) = face else { return Some(text) };
    let axis = match face.axis() {
        Axis::X => "x",
        Axis::Y => "y",
        Axis::Z => "z",
    };
    let mut out = text;
    for (key, value) in [("facing", face.name()), ("axis", axis)] {
        let turned = with(&out, key, value);
        if prop(&out, key).is_some() && host.block_state_id(&turned).is_some() {
            out = turned;
        }
    }
    Some(out)
}

/// `CopycatPanelBlock.prepareMaterial`: a trapdoor lies as the panel does.
fn prepared(material: String, form: Form, looking: Dir, near_top: bool) -> String {
    let Form::Panel(facing) = form else { return material };
    if !is_trapdoor(id_of(&material)) {
        return material;
    }
    let half = |s: &str, top: bool| with(s, "half", if top { "top" } else { "bottom" });
    if facing.axis() == Axis::Y {
        let material = if facing == Dir::Down { half(&material, true) } else { material };
        return with(&with(&material, "facing", looking.name()), "open", "false");
    }
    with(&half(&with(&material, "open", "true"), near_top), "facing", facing.name())
}

#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// The Wrench takes the material off, and with Shift the block too.
    Unwrap { pick_up: bool },
    /// Another one next to it, where there is room.
    Extend(Option<Pos>),
    Cycle(String),
    Wear(String),
}

pub struct Aim {
    pub sneaking: bool,
    pub face: Dir,
    pub hit: [f64; 3],
    pub looking: Dir,
}

/// `useItemOn` and `onWrenched`, for both sides. `served`: this is the server.
pub fn classify(
    host: &dyn Host,
    level: LevelRef,
    pos: Pos,
    text: &str,
    held: Option<(&str, ItemKey)>,
    aim: &Aim,
    served: bool,
) -> Option<Click> {
    let form = form(text)?;
    let (id, item) = held?;
    let current = if served {
        known(pos).map(|k| k.text)
    } else {
        shown(pos)
    };
    let current = current.unwrap_or_else(|| BASE.to_owned());
    let bare = id_of(&current) == BASE;
    if id == WRENCH {
        return (!bare || aim.sneaking).then_some(Click::Unwrap { pick_up: aim.sneaking });
    }
    if id == id_of(text) && !aim.sneaking {
        let next = next_place(host, level, pos, text, aim.hit);
        // A panel never lets the click through to the block behind.
        return (next.is_some() || id == PANEL).then_some(Click::Extend(next));
    }
    let panel = matches!(form, Form::Panel(_));
    let material = accepted(host, served.then_some(level), pos, panel, item, Some(aim.face))?;
    if id_of(&material) == id_of(&current) {
        return cycled(&current, &|t| host.block_state_id(t).is_some()).map(Click::Cycle);
    }
    let near_top = aim.hit[1] - 0.5 > f64::from(pos[1]);
    bare.then(|| Click::Wear(prepared(material, form, aim.looking, near_top)))
}

/// `PlacementHelper.getOffset` of either block.
pub fn next_place(host: &dyn Host, level: LevelRef, pos: Pos, text: &str, hit: [f64; 3]) -> Option<Pos> {
    /// `placementAssistRange`
    const RANGE: i32 = 12;
    let far = |d: &Dir| -> f64 {
        (0..3).map(|i| (hit[i] - f64::from(pos[i]) - 0.5 - f64::from(d.vector()[i])).powi(2)).sum()
    };
    let mut sides = SIDES.to_vec();
    sides.sort_by(|a, b| far(a).total_cmp(&far(b)));
    match form(text)? {
        Form::Panel(facing) => sides
            .into_iter()
            .filter(|d| d.axis() != facing.axis())
            .map(|d| add(pos, d.vector()))
            .find(|at| is_free(host, level, *at)),
        Form::Step { facing, .. } => {
            let along = facing.clockwise(Axis::Y).axis();
            sides.into_iter().filter(|d| d.axis() == along).find_map(|d| {
                let mut at = add(pos, d.vector());
                for _ in 0..RANGE {
                    let there = block_string(host, level, at)?;
                    let goes_on = matches!(form(&there), Some(Form::Step { facing, .. })
                        if facing.clockwise(Axis::Y).axis() == along);
                    if !goes_on {
                        return is_free(host, level, at).then_some(at);
                    }
                    at = add(at, d.vector());
                }
                None
            })
        }
    }
}

fn play(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, sound: &str, volume: f32, pitch: f32) {
    let middle = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, sound, middle, SoundSource::Blocks, volume, pitch);
}

fn held_stack(host: &dyn ServerHost, player: PlayerRef, item: ItemKey) -> Option<ItemStack> {
    const OFF_HAND: u32 = 40;
    let slots = player.inventory_slots(host).unwrap_or_default();
    let hands = [player.selected_slot(host).map(|s| s as u32), Some(OFF_HAND)];
    let stack = |hand: u32| slots.iter().find(|(slot, s)| *slot == hand && s.item() == item).map(|(_, s)| s.clone());
    hands.into_iter().flatten().find_map(stack)
}

/// Whether the wrench has more to do: picking the block up.
pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    text: &str,
    player: u128,
    held: Option<(&str, ItemKey)>,
    click: Click,
) -> bool {
    let Some(who) = host.player(player) else { return false };
    let creative = who.is_creative(&*host).unwrap_or(false);
    let now = known(pos).unwrap_or_default();
    match click {
        Click::Unwrap { pick_up } => {
            if now.material.is_some() {
                if let Some(item) = now.item.filter(|_| !creative) {
                    let _ = who.give_stack(host, item);
                }
                burst(host, level, pos, now.material);
                store(host, level, pos, BASE, None);
            }
            return pick_up;
        }
        Click::Extend(None) => {}
        Click::Extend(Some(at)) => {
            let wet = block_string(&*host, level, at).is_some_and(|t| is_wet(&t));
            let new = with(&unlit(text), "waterlogged", if wet { "true" } else { "false" });
            if !set_state(host, level, at, &new) {
                return false;
            }
            crate::consume_held_in_survival(host, player, id_of(text));
            // The middle of `SoundType.METAL`, as `PlacementOffset.placeInWorld` plays it.
            play(host, level, at, "minecraft:block.metal.place", 1.0, 0.8);
            wear_off_hand(host, level, at, &new, who);
        }
        Click::Cycle(material) => {
            store(host, level, pos, &material, now.item);
            play(host, level, pos, "minecraft:entity.item_frame.add_item", 0.75, 0.95);
        }
        Click::Wear(material) => {
            let Some((id, item)) = held else { return false };
            let Some(stack) = held_stack(&*host, who, item) else { return false };
            let material = like_beside(&*host, level, pos, text, &now.text, material);
            let sound = host.block_state_id(&material).and_then(|m| host.block_states().sound(m));
            store(host, level, pos, &material, Some(one(stack)));
            if let Some(sound) = sound {
                play(host, level, pos, &sound.place, 1.0, 0.75);
            }
            crate::consume_held_in_survival(host, player, id);
        }
    }
    false
}

/// Level event 2001: the material comes off as if it broke.
fn burst(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, material: Option<BlockState>) {
    let Some(material) = material else { return };
    let middle = pos.map(|v| f64::from(v) + 0.5);
    if let Some(key) = BITS.get() {
        level.send_particles(host, &ParticleOptions::simple(*key), Some(material), middle, [0.25; 3], 0.05, 30);
    }
    if let Some(sound) = host.block_states().sound(material) {
        play(host, level, pos, &sound.break_sound, (sound.volume + 1.0) / 2.0, sound.pitch * 0.8);
    }
}

fn one(mut stack: ItemStack) -> ItemStack {
    let _ = stack.set_count(1);
    stack
}

/// `setPlacedBy`: the block in the other hand goes on at once.
fn wear_off_hand(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: PlayerRef) {
    const OFF_HAND: u32 = 40;
    let slots = player.inventory_slots(&*host).unwrap_or_default();
    let Some(stack) = slots.into_iter().find(|(slot, _)| *slot == OFF_HAND).map(|(_, s)| s) else { return };
    let look = player.entity().rotation(&*host).map(|[yaw, pitch]| looks_from(yaw, pitch, None)[0]);
    let panel = id_of(text) == PANEL;
    let Some(material) = accepted(&*host, Some(level), pos, panel, stack.item(), look) else { return };
    let material = like_beside(&*host, level, pos, text, BASE, material);
    store(host, level, pos, &material, Some(one(stack.clone())));
    if player.is_creative(&*host) == Some(false) {
        let left = if stack.count() > 1 { stack.shrink(1) } else { None };
        let _ = player.set_inventory_slot(host, OFF_HAND, left);
    }
}

/// `getStateForPlacement` of either block.
fn placed(id: &str, face: Dir, height: f64, yaw: f32, pitch: f32) -> (Dir, bool) {
    if id == PANEL {
        return (looks_from(yaw, pitch, None)[0].opposite(), false);
    }
    let top = face == Dir::Down || face != Dir::Up && height > 0.5;
    (crate::horizontal_from_yaw(yaw), top)
}

/// `popResource` of what fell out.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let drops = std::mem::take(&mut *DROPS.lock());
    for (pos, stack) in drops {
        let at: [f64; 3] = std::array::from_fn(|i| {
            let off = if i == 1 { -0.125 } else { 0.0 };
            f64::from(pos[i]) + 0.5 + (crate::package_entity::unit() - 0.5) * 0.5 + off
        });
        let _ = level.spawn_item(host, at[0], at[1], at[2], stack, 10);
    }
}

struct CopycatPart;

/// `minecraft:block`
static BITS: OnceLock<ParticleKey> = OnceLock::new();

pub fn register(registrar: &mut dyn Registrar) {
    let _ = BITS.set(registrar.particle_key("minecraft:block"));
    let part: Arc<dyn BlockPart> = Arc::new(CopycatPart);
    // `AllBlockEntityTypes.COPYCAT`
    let kind = registrar.block_entity_type("create:copycat").blocks(&[PANEL, STEP]).build();
    let _ = registrar.block_entity_part(&kind, CopycatEntity);
    for id in [PANEL, STEP] {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_copycat", Arc::clone(&part));
    }
}

fn at_of(pos: BlockPos) -> Pos {
    [pos.x, pos.y, pos.z]
}

impl BlockPart for CopycatPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::UpdateShape),
            Some(HookId::SetPlacedBy),
            Some(HookId::OnDestroyedByPlayer),
            Some(HookId::AffectNeighborsAfterRemoval),
            Some(HookId::AddDestroyEffects),
            Some(HookId::SoundTypeV2),
            Some(HookId::Friction),
            Some(HookId::LightEmission),
            Some(HookId::DestroyProgress),
            Some(HookId::CanHarvestBlock),
            Some(HookId::ExplosionResistance),
            Some(HookId::EnchantPowerBonus),
            Some(HookId::FallOn),
            Some(HookId::CloneItemStack),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let context = event.context;
        let PlacementSource::Player { yaw, pitch, .. } = context.source else { return None };
        let text = level.state_string(event.state)?;
        let height = context.hit[1] - f64::from(context.pos.y);
        let (facing, top) = placed(id_of(&text), dir_from_api(context.face), height, yaw, pitch);
        let states = level.block_states();
        let there = level.block_state(at_of(context.pos)).and_then(|s| level.state_string(s));
        let wet = there.is_some_and(|t| t == "minecraft:water[level=0]");
        let mut state = event.state.with(&states, "facing", facing.name()).ok()?;
        if id_of(&text) == STEP {
            state = state.with(&states, "half", if top { "top" } else { "bottom" }).ok()?;
        }
        Some(state.with(&states, "waterlogged", if wet { "true" } else { "false" }).ok())
    }

    /// `ProperWaterloggedBlock.updateWater`
    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        if prop(&text, "waterlogged") == Some("true") {
            level.schedule_fluid_tick(at_of(event.pos), "minecraft:water", 5);
        }
        None
    }

    fn set_placed_by(&self, host: &mut dyn ServerHost, event: &mut SetPlacedByEvent<'_>) {
        let _in = dims::at(&*host);
        let players = host.players().server_players();
        let Some(player) = players.into_iter().find(|p| Some(p.entity()) == event.placer) else { return };
        let Some(text) = host.block_state_string(event.state) else { return };
        wear_off_hand(host, event.level, event.pos, &text, player);
    }

    /// `playerWillDestroy`: in creative mode the item is gone.
    fn on_destroyed_by_player(&self, host: &mut dyn ServerHost, event: &mut OnDestroyedByPlayerEvent<'_>) -> Option<bool> {
        let _in = dims::at(&*host);
        if host.player(event.player)?.is_creative(&*host) == Some(true) {
            if let Some(known) = KNOWN.lock().as_mut().and_then(|k| k.get_mut(&event.pos)) {
                known.item = None;
            }
        }
        None
    }

    fn affect_neighbors_after_removal(&self, level: &dyn LevelHost, event: &mut AffectNeighborsAfterRemovalEvent<'_>) {
        let _in = dims::enter(event.dimension);
        let pos = at_of(event.pos);
        let id = |s: Option<BlockState>| s.and_then(|s| level.state_string(s)).map(|t| id_of(&t).to_owned());
        if id(level.block_state(pos)) == id(Some(event.state)) {
            return;
        }
        // `onRemove`: the item falls out, unless a structure takes the block along.
        let gone = KNOWN.lock().as_mut().and_then(|all| all.remove(&pos));
        if let Some(item) = gone.and_then(|k| k.item).filter(|_| !event.moved) {
            DROPS.lock().push((pos, item));
        }
        if let Some(all) = SLIPPERY.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            all.remove(&pos);
        }
    }

    fn add_destroy_effects(&self, host: &mut dyn ClientHost, event: &mut AddDestroyEffectsEvent<'_>) {
        let pos = at_of(event.pos);
        let Some(all) = catalogue() else { return };
        let material = shown(pos).unwrap_or_else(|| BASE.to_owned());
        let Some(look) = all.materials.get(&material) else { return };
        // The particle texture is mostly that of the sides, and dirt below grass.
        let grassy = look.sides[2].len() > 1;
        let face = look.sides[if grassy { 0 } else { 2 }].first().or(look.sides[1].first());
        let Some(face) = face else { return };
        let tint = look.state.filter(|_| face.tint.is_some()).and_then(|b| host.block_tint_color(b, face.tint_index, pos));
        *event.material = Some((face.texture.clone(), tint.unwrap_or(0xFF_FFFF)));
    }

    fn sound_type_v2(&self, side: LevelSide<'_>, event: &mut SoundTypeV2Event<'_>) {
        let pos = at_of(event.pos);
        let sound = match side {
            LevelSide::Server(level) => {
                worn_anywhere(pos).and_then(|m| level.block_states().sound(m))
            }
            LevelSide::Client(level) => {
                let material = shown(pos).and_then(|m| level.block_state_id(&m));
                material.and_then(|m| level.block_states().sound(m))
            }
        };
        if let Some(sound) = sound {
            *event.sound = sound;
        }
    }

    fn friction(&self, _: &dyn LoopContext, event: &mut FrictionEvent<'_>) {
        let all = SLIPPERY.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(friction) = all.as_ref().and_then(|all| all.get(&at_of(event.pos))) {
            event.friction = *friction;
        }
    }

    /// The game keeps an answer until the block's state changes, so the light is part of that.
    fn light_emission(&self, host: &dyn Host, event: &mut LightEmissionEvent) -> Option<u8> {
        prop(&host.block_state_string(event.state)?, "light")?.parse().ok()
    }

    /// `getDestroyProgress` of the material: as fast as its hardness makes it.
    fn destroy_progress(&self, side: HostSide<'_>, event: &mut DestroyProgressEvent) -> Option<f32> {
        let _in = dims::at_side(&side);
        let hardness = |host: &dyn Host, material: Option<BlockState>| {
            let states = host.block_states();
            Some((states.destroy_speed(event.state)?, states.destroy_speed(material?)?))
        };
        let (own, theirs) = match &side {
            HostSide::Client(host) => {
                let material = shown(event.pos).and_then(|m| host.block_state_id(&m));
                hardness(&**host, material)?
            }
            HostSide::Server(host) => hardness(&**host, worn(event.pos))?,
        };
        Some(match theirs {
            t if t < 0.0 => 0.0,
            t if t == 0.0 => 1.0,
            t => event.vanilla * own / t,
        })
    }

    fn can_harvest_block(&self, side: HostSide<'_>, event: &mut CanHarvestBlockEvent) {
        let _in = dims::at_side(&side);
        let free = |host: &dyn Host, material: Option<BlockState>| {
            material.and_then(|m| host.block_states().requires_correct_tool(m)) == Some(false)
        };
        event.can_harvest |= match &side {
            HostSide::Client(host) => {
                let material = shown(event.pos).and_then(|m| host.block_state_id(&m));
                free(&**host, material)
            }
            HostSide::Server(host) => free(&**host, worn(event.pos)),
        };
    }

    fn explosion_resistance(&self, level: &dyn LevelHost, event: &mut ExplosionResistanceEvent<'_>) -> Option<f32> {
        level.block_states().explosion_resistance(worn_anywhere(at_of(event.pos))?)
    }

    fn enchant_power_bonus(&self, host: &dyn Host, event: &mut EnchantPowerBonusEvent) {
        let _in = dims::at(host);
        if let Some(power) = worn(at_of(event.pos)).and_then(|m| host.block_states().enchant_power_bonus(m)) {
            event.power = power;
        }
    }

    /// `fallOn` of the materials that have one.
    fn fall_on(&self, _: &mut dyn LevelRandomHost, event: &mut FallOnEvent<'_>) {
        let _in = dims::enter(dims::named(event.dimension));
        let Some(known) = known(at_of(event.pos)) else { return };
        match id_of(&known.text) {
            "minecraft:hay_block" | "minecraft:honey_block" => event.damage *= 0.2,
            "minecraft:slime_block" => event.damage = 0.0,
            _ => {}
        }
    }

    /// `getCloneItemStack`. This hook doesn't tell whether the player sneaks.
    fn clone_item_stack(&self, host: &dyn Host, event: &mut CloneItemStackEvent<'_>) -> Option<ItemStack> {
        let _in = dims::enter(event.dimension);
        let text = known(at_of(event.pos)).filter(|k| k.material.is_some())?.text;
        let item = host.block_key(id_of(&text)).and_then(|b| host.block_item(b))?;
        ItemStack::new(item, 1)
    }
}

struct CopycatEntity;

impl BlockPart for CopycatEntity {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[]
    }
}

impl BlockEntityPart for CopycatEntity {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityOnLoad),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityUpdateTag),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= is(event.block);
    }

    /// A new one: the old one may have gone without a word, as `/fill` does it.
    fn block_entity_on_load(&self, side: HostSide<'_>, event: &mut BlockEntityOnLoadEvent) {
        let _in = dims::at_side(&side);
        if matches!(side, HostSide::Server(_)) {
            if let Some(all) = KNOWN.lock().as_mut() {
                all.remove(&event.pos);
            }
        }
    }

    /// Only the first tick does anything: what was saved is read.
    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let _in = dims::at(&*host);
        let Some(pos) = entity.position(&*host) else { return };
        if KNOWN.lock().as_ref().is_some_and(|k| k.contains_key(&pos)) {
            return;
        }
        let known = read(&*host, &entity.data(&*host).unwrap_or_default());
        let material = known.material;
        remember(&*host, pos, known);
        if let Some(level) = entity.level(&*host) {
            shine(host, level, pos, material);
        }
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }
}

/// The models of the placement ghost.
const GHOSTS: [&str; 2] = ["create:block/copycat_base/panel", "create:block/copycat_base/step"];

pub fn model_ids() -> impl Iterator<Item = String> {
    GHOSTS.into_iter().map(str::to_owned)
}

/// Where the copycat in hand would go.
pub fn draw_ghost(host: &dyn ClientHost, names: &HashMap<ItemKey, String>, draw: &mut dyn WorldDrawContext) {
    if host.current_screen().is_some() || host.is_key_down("key.keyboard.left.shift") {
        return;
    }
    let held = host.local_held_stack(Hand::Main).and_then(|s| names.get(&s.item()).cloned());
    let Some(id) = held.filter(|n| is(n)) else { return };
    let Some(CrosshairTarget::Block { pos, hit, state, .. }) = host.crosshair_target() else { return };
    let Some(text) = host.block_state_string(state).filter(|t| id_of(t) == id) else { return };
    let Some(level) = host.client_session().client_level() else { return };
    let Some(at) = next_place(host, level, [pos.x, pos.y, pos.z], &text, hit.point) else { return };
    let Some(form) = form(&text) else { return };
    let model = Identifier::parse(GHOSTS[usize::from(id == STEP)]).ok();
    let Some(model) = model.and_then(|n| host.render_assets().model(&n).ok()) else { return };
    let transform = ghost_transform(form);
    let ghost = ModelInstance::new(at.map(f64::from), transform, 0x82FF_C860, LightCoords::FULL_BRIGHT, Overlay::NONE);
    let _ = draw.draw_model_instances(model, &[ghost]);
}

/// From the model of the item, which lies on the floor, to where the block is.
fn ghost_transform(form: Form) -> [f32; 12] {
    // The columns that x, y and z go to, and what is moved before.
    let (x, y, z, by) = match form {
        Form::Panel(facing) => {
            let y = facing.vector();
            let x = if facing.axis() == Axis::X { [0, 1, 0] } else { [1, 0, 0] };
            (x, y, cross(x, y), [0.0; 3])
        }
        Form::Step { facing, top } => {
            let z = facing.vector();
            ([z[2], 0, -z[0]], [0, 1, 0], z, [0.0, if top { 0.5 } else { 0.0 }, 0.25])
        }
    };
    let mut out = [0.0; 12];
    for i in 0..3 {
        let row = [x[i] as f32, y[i] as f32, z[i] as f32];
        out[i * 4..i * 4 + 3].copy_from_slice(&row);
        out[i * 4 + 3] = 0.5 + (0..3).map(|k| row[k] * (by[k] - 0.5)).sum::<f32>();
    }
    out
}

fn cross(a: [i32; 3], b: [i32; 3]) -> [i32; 3] {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where the pieces of a form end up, together.
    fn bounds(form: Form) -> ([f32; 3], [f32; 3]) {
        let (mut low, mut high) = ([1.0f32; 3], [0.0f32; 3]);
        for ((from, to), by, _) in pieces(form) {
            for i in 0..3 {
                low[i] = low[i].min(from[i] + by[i]);
                high[i] = high[i].max(to[i] + by[i]);
            }
        }
        (low, high)
    }

    #[test]
    fn pieces_fill_the_shape() {
        assert_eq!(bounds(Form::Panel(Dir::Up)), ([0.0; 3], [1.0, 0.1875, 1.0]));
        assert_eq!(bounds(Form::Panel(Dir::North)), ([0.0, 0.0, 0.8125], [1.0; 3]));
        assert_eq!(bounds(Form::Panel(Dir::East)), ([0.0; 3], [0.1875, 1.0, 1.0]));
        assert_eq!(bounds(Form::Step { facing: Dir::South, top: false }), ([0.0, 0.0, 0.5], [1.0, 0.5, 1.0]));
        assert_eq!(bounds(Form::Step { facing: Dir::West, top: true }), ([0.0, 0.5, 0.0], [0.5, 1.0, 1.0]));
    }

    #[test]
    fn reads_and_places() {
        let step = "create:copycat_step[facing=west,half=top,waterlogged=false]";
        assert_eq!(form(step), Some(Form::Step { facing: Dir::West, top: true }));
        assert_eq!(form("create:copycat_panel[facing=down,waterlogged=false]"), Some(Form::Panel(Dir::Down)));
        assert_eq!(form("create:copycat_base"), None);
        // Yaw 0 looks south, and pitch 90 down.
        assert_eq!(placed(PANEL, Dir::Up, 0.0, 0.0, 90.0), (Dir::Up, false));
        assert_eq!(placed(PANEL, Dir::North, 0.5, 0.0, 0.0), (Dir::North, false));
        assert_eq!(placed(STEP, Dir::Up, 1.0, 0.0, 60.0), (Dir::South, false));
        assert_eq!(placed(STEP, Dir::North, 0.75, 0.0, 0.0), (Dir::South, true));
        assert_eq!(placed(STEP, Dir::Down, 0.0, 90.0, 0.0), (Dir::West, true));
    }

    #[test]
    fn materials_turn() {
        let all = |_: &str| true;
        assert_eq!(cycled("minecraft:oak_log[axis=y]", &all).as_deref(), Some("minecraft:oak_log[axis=z]"));
        assert_eq!(cycled("minecraft:barrel[facing=west,open=false]", &all).as_deref(), Some("minecraft:barrel[facing=up,open=false]"));
        let flat = |t: &str| !t.contains("facing=up") && !t.contains("facing=down");
        assert_eq!(cycled("minecraft:carved_pumpkin[facing=west]", &flat).as_deref(), Some("minecraft:carved_pumpkin[facing=north]"));
        assert_eq!(cycled("minecraft:stone", &all), None);
        let door = "minecraft:oak_trapdoor[facing=north,half=bottom,open=false,powered=false,waterlogged=false]";
        let wall = prepared(door.to_owned(), Form::Panel(Dir::East), Dir::South, true);
        assert_eq!((prop(&wall, "facing"), prop(&wall, "half"), prop(&wall, "open")), (Some("east"), Some("top"), Some("true")));
        let floor = prepared(door.to_owned(), Form::Panel(Dir::Down), Dir::South, false);
        assert_eq!((prop(&floor, "facing"), prop(&floor, "half"), prop(&floor, "open")), (Some("south"), Some("top"), Some("false")));
        assert_eq!(prepared(door.to_owned(), Form::Step { facing: Dir::East, top: false }, Dir::South, true), door);
    }

    #[test]
    fn neighbours_hide_sides() {
        let (up, down) = (Form::Panel(Dir::Up), Form::Panel(Dir::Down));
        assert!(up.occluded(up, Dir::North) && !up.occluded(up, Dir::Up));
        assert!(up.occluded(down, Dir::Up) && !up.occluded(down, Dir::North));
        assert!(up.covers(Dir::Down) && up.inner(Dir::Up) && !up.inner(Dir::North));
        let step = |facing, top| Form::Step { facing, top };
        assert!(step(Dir::South, true).occluded(step(Dir::North, false), Dir::Up));
        assert!(step(Dir::South, false).occluded(step(Dir::South, false), Dir::East));
        assert!(step(Dir::South, false).covers(Dir::South) && step(Dir::South, false).inner(Dir::Up));
    }

    #[test]
    fn faces_keep_to_their_own_part() {
        let whole = ([0.0; 3], [1.0; 3]);
        // The edge of a trapdoor on the ground.
        assert_eq!(clipped(whole, Dir::West, [0.0, 0.0, 1.0, 0.1875]), Some(([0.0; 3], [1.0, 0.1875, 1.0])));
        assert_eq!(clipped(whole, Dir::Up, [0.25, 0.5, 1.0, 1.0]), Some(([0.25, 0.0, 0.5], [1.0; 3])));
        assert_eq!(clipped(([0.0, 0.5, 0.0], [1.0; 3]), Dir::North, [0.0, 0.0, 1.0, 0.1875]), None);
    }

    #[test]
    fn bars_stand_where_the_panel_does() {
        for facing in SIDES {
            let (low, high) = bounds(Form::Panel(facing));
            for quad in bars(facing, "a", "b") {
                for corner in quad.corners {
                    assert!((0..3).all(|i| corner[i] >= low[i] - 1e-4 && corner[i] <= high[i] + 1e-4), "{facing:?}");
                }
            }
        }
    }

    #[test]
    fn ghost_lies_like_the_block() {
        let put = |m: [f32; 12], p: [f32; 3]| -> [f32; 3] {
            std::array::from_fn(|i| m[i * 4] * p[0] + m[i * 4 + 1] * p[1] + m[i * 4 + 2] * p[2] + m[i * 4 + 3])
        };
        // The middle of the item's step, and of its panel.
        for facing in [Dir::North, Dir::East, Dir::South, Dir::West] {
            for top in [false, true] {
                let form = Form::Step { facing, top };
                let (low, high) = bounds(form);
                let at = put(ghost_transform(form), [0.5, 0.25, 0.5]);
                assert!((0..3).all(|i| (at[i] - (low[i] + high[i]) / 2.0).abs() < 1e-5), "{form:?} {at:?}");
            }
        }
        for facing in SIDES {
            let (low, high) = bounds(Form::Panel(facing));
            let at = put(ghost_transform(Form::Panel(facing)), [0.5, 0.09375, 0.5]);
            assert!((0..3).all(|i| (at[i] - (low[i] + high[i]) / 2.0).abs() < 1e-5), "{facing:?} {at:?}");
        }
    }
}
