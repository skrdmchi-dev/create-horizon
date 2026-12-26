//! Joined faces on moving structures. In the world the game's mesher joins them, by the models that
//! `scripts/connected_textures.py` writes; a structure is drawn block by block, so its faces are picked here,
//! by the same `ConnectedTextureBehaviour`s and among the structure's own blocks.
use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use mod_api::*;

use crate::contraptions::Held;
use crate::dir_from_api;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::gearshifts::prop;
use crate::observers::id_of;
use crate::pillars;
use crate::tunnels::add;

/// Where the importer puts the sheets: eight tiles by six.
const FOLDER: &str = "create:block/connected/";
const COLUMNS: usize = 8;
const ROWS: usize = 6;
/// How far from the edge of its tile a face starts, of the tile.
const EDGE: f32 = 1.0 / 256.0;

const U: u8 = 1;
const UR: u8 = 2;
const R: u8 = 4;
const DR: u8 = 8;
const D: u8 = 16;
const DL: u8 = 32;
const L: u8 = 64;
const UL: u8 = 128;
const SIDES: u8 = U | R | D | L;
const CORNERS: u8 = UR | DR | DL | UL;

/// What each tile of a sheet joins (`FULL` of the importer), row by row. No face draws the empty one.
const TILES: [Option<u8>; COLUMNS * ROWS] = [
    Some(0), Some(R), Some(R | L), Some(L), Some(R | D), Some(D | L), Some(U | R | D), Some(R | D | L),
    Some(D), Some(R | DR | D), Some(R | DR | D | DL | L), Some(D | DL | L), Some(U | R), Some(U | L),
    Some(U | R | L), Some(U | D | L),
    Some(U | D), Some(U | UR | R | DR | D), Some(SIDES | CORNERS), Some(U | D | DL | L | UL),
    Some(U | UR | R | D), Some(R | DR | D | L), Some(U | R | DR | D), Some(R | D | DL | L),
    Some(U), Some(U | UR | R), Some(U | UR | R | L | UL), Some(U | L | UL), Some(U | R | L | UL),
    Some(U | D | DL | L), Some(U | UR | R | L), Some(U | D | L | UL),
    Some(SIDES | UR | DL), Some(SIDES), Some(SIDES | UR | DR), Some(SIDES | DR | DL), Some(SIDES | DR),
    Some(SIDES | DL), Some(SIDES | UL | UR | DL), Some(SIDES | UL | UR | DR),
    Some(SIDES | UL | DR), None, Some(SIDES | UL | UR), Some(SIDES | UL | DL), Some(SIDES | UR),
    Some(SIDES | UL), Some(SIDES | UL | DL | DR), Some(SIDES | UR | DL | DR),
];

/// A corner only shows when both sides beside it join.
fn tile(mask: u8) -> usize {
    let corner = |bit: u8, sides: u8| if mask & sides == sides { mask & bit } else { 0 };
    let seen = mask & SIDES | corner(UR, U | R) | corner(DR, D | R) | corner(DL, D | L) | corner(UL, U | L);
    TILES.iter().position(|t| *t == Some(seen)).unwrap_or(0)
}

/// The right and the top of a side's texture, as the game's mesher has them.
fn sheet_axes(side: Dir) -> [Dir; 2] {
    match side {
        Dir::Down => [Dir::East, Dir::South],
        Dir::Up => [Dir::East, Dir::North],
        Dir::North => [Dir::West, Dir::Up],
        Dir::South => [Dir::East, Dir::Up],
        Dir::West => [Dir::South, Dir::Up],
        Dir::East => [Dir::North, Dir::Up],
    }
}

const WOODS: [&str; 11] = [
    "oak", "spruce", "birch", "acacia", "jungle", "dark_oak", "mangrove", "crimson", "warped", "cherry", "bamboo",
];

/// The windows drawn see-through, `WindowBlock.isTranslucent`.
const TRANSLUCENT: [&str; 2] = ["create:birch_window", "create:weathered_iron_window"];

fn axis_name(side: Dir) -> &'static str {
    side.axis().name()
}

fn is_positive(side: Dir) -> bool {
    side.vector().iter().sum::<i32>() > 0
}

fn side_name(side: Dir) -> &'static str {
    match side {
        Dir::Down => "down",
        Dir::Up => "up",
        Dir::North => "north",
        Dir::South => "south",
        Dir::West => "west",
        Dir::East => "east",
    }
}

/// `CasingConnectivity`: the casing that a side of a block is.
fn casing(state: &str, side: Dir) -> Option<&'static str> {
    let id = id_of(state).strip_prefix("create:")?;
    let along = prop(state, "axis") == Some(axis_name(side));
    match id {
        "andesite_casing" => Some("andesite"),
        "brass_casing" => Some("brass"),
        "copper_casing" => Some("copper"),
        "shadow_steel_casing" => Some("shadow_steel"),
        "refined_radiance_casing" => Some("refined_radiance"),
        "gearbox" => along.then_some("andesite"),
        "encased_fluid_pipe" => (prop(state, side_name(side)) == Some("false")).then_some("copper"),
        "andesite_encased_shaft" => (!along).then_some("andesite"),
        "brass_encased_shaft" => (!along).then_some("brass"),
        _ => {
            let metal = ["andesite", "brass"].into_iter().find(|m| {
                id.strip_prefix(m).is_some_and(|r| matches!(r, "_encased_cogwheel" | "_encased_large_cogwheel"))
            })?;
            let shaft = if is_positive(side) { "top_shaft" } else { "bottom_shaft" };
            (along && prop(state, shaft) == Some("false")).then_some(metal)
        }
    }
}

/// The roofs that join as high ones do.
fn is_high_roof(state: &str) -> bool {
    let id = id_of(state).split_once(':').map_or("", |(_, i)| i);
    let id = id.strip_prefix("waxed_").unwrap_or(id);
    let id = ["exposed_", "weathered_", "oxidized_"].into_iter().find_map(|w| id.strip_prefix(w)).unwrap_or(id);
    match id {
        "copper_shingles" | "copper_tiles" | "copper_shingle_stairs" | "copper_tile_stairs" | "cut_copper"
        | "copper_block" | "copper" => true,
        "copper_shingle_slab" | "copper_tile_slab" => prop(state, "type") != Some("bottom"),
        _ => false,
    }
}

/// `connectsTo`: whether the `side` of the block at `pos` joins what is `ways` away. `sheet` is what it shows.
fn joins<'a>(read: &impl Fn(Pos) -> Option<&'a str>, pos: Pos, side: Dir, ways: &[Dir], sheet: &str) -> bool {
    let Some(own) = read(pos) else { return false };
    let next_at = ways.iter().fold(pos, |p, w| add(p, w.vector()));
    let (next, front) = (read(next_at), read(add(next_at, side.vector())));
    let id = id_of(own);
    let same = |other: Option<&str>| other.is_some_and(|o| id_of(o) == id);
    let has = |other: Option<&str>, key: &str, value: Option<&str>| other.and_then(|o| prop(o, key)) == value;
    let (axis, along) = (prop(own, "axis"), prop(own, "axis") == Some(axis_name(side)));
    let end = side.axis() == Axis::Y;
    if id.ends_with("_encased_cogwheel") && !along {
        let large = |o: &str| id_of(o).ends_with("large_cogwheel");
        return same(next) && has(next, "axis", axis) || front.is_some_and(large) && has(front, "axis", axis);
    }
    if let Some(metal) = casing(own, side) {
        let part = |other: Option<&str>| other.is_some_and(|o| casing(o, side) == Some(metal));
        return part(next) && !part(front);
    }
    if id.ends_with("linear_chassis") {
        let part = |other: Option<&str>| same(other) && has(other, "axis", axis);
        return part(next) && !(along && part(front));
    }
    if id.ends_with("_pillar") {
        let part = |other: Option<&str>| same(other) && has(other, "axis", axis);
        let kept = ways.iter().all(|w| pillars::joined(next.unwrap_or_default(), w.opposite()));
        return part(next) && kept && !(along && part(front));
    }
    if id.ends_with("_scaffolding") {
        let part = |other: Option<&str>| same(other) && has(other, "bottom", Some("true"));
        return part(next) && !(end && part(front));
    }
    if id == "create:metal_girder" {
        return same(next) && has(next, "x", Some("false")) && has(next, "z", Some("false"));
    }
    if sheet.contains("/copper/") {
        if prop(own, "type") == Some("bottom") {
            return next.is_some();
        }
        return next.is_some_and(is_high_roof) || front.is_some();
    }
    same(next) && (id.ends_with("_pane") || !same(front))
}

/// A face of a block's model. The corners go top left, bottom left, bottom right, top right on its texture.
#[derive(Clone, Debug)]
struct Face {
    sprite: String,
    corners: [[f32; 3]; 4],
    /// Of the whole texture.
    uv: [f32; 4],
    side: Dir,
    cull: Option<Dir>,
}

/// The models of the blocks that join, by their state.
static MODELS: RwLock<Option<HashMap<String, Arc<Vec<Face>>>>> = RwLock::new(None);

/// Every state of the blocks that join, and whether its model is put together from parts.
fn states() -> Vec<(String, Vec<Vec<(&'static str, &'static str)>>, bool)> {
    const BOOL: &[&str] = &["false", "true"];
    const AXES: &[&str] = &["x", "y", "z"];
    let every = |props: &[(&'static str, &'static [&'static str])]| {
        props.iter().fold(vec![Vec::new()], |all: Vec<Vec<(&str, &str)>>, (key, values)| {
            let more = |start: &Vec<(&'static str, &'static str)>, v: &&'static str| {
                let mut one = start.clone();
                one.push((*key, *v));
                one
            };
            all.iter().flat_map(|start| values.iter().map(move |v| more(start, v))).collect()
        })
    };
    let mut out = Vec::new();
    let mut put = |id: String, props: &[(&'static str, &'static [&'static str])], parts: bool| {
        out.push((format!("create:{id}"), every(props), parts));
    };
    for metal in ["andesite", "brass", "copper", "shadow_steel", "refined_radiance", "railway"] {
        put(format!("{metal}_casing"), &[], false);
    }
    for metal in ["andesite", "brass"] {
        put(format!("{metal}_encased_shaft"), &[("axis", AXES)], false);
        for cog in ["cogwheel", "large_cogwheel"] {
            let props = [("axis", AXES), ("bottom_shaft", BOOL), ("top_shaft", BOOL)];
            put(format!("{metal}_encased_{cog}"), &props, false);
        }
    }
    put("gearbox".into(), &[("axis", AXES)], false);
    let sides = ["down", "east", "north", "south", "up", "west"].map(|s| (s, BOOL));
    put("encased_fluid_pipe".into(), &sides, true);
    for id in ["linear_chassis", "secondary_linear_chassis"] {
        put(id.into(), &[("axis", AXES), ("sticky_bottom", BOOL), ("sticky_top", BOOL)], false);
    }
    let framed = ["framed_glass", "horizontal_framed_glass", "vertical_framed_glass", "industrial_iron_window",
        "ornate_iron_window"];
    for id in framed.map(str::to_owned).into_iter().chain(WOODS.map(|w| format!("{w}_window"))) {
        let props = ["east", "north", "south", "waterlogged", "west"].map(|s| (s, BOOL));
        put(format!("{id}_pane"), &props, true);
        put(id, &[], false);
    }
    put("weathered_iron_window".into(), &[], false);
    for stone in pillars::STONES {
        put(format!("layered_{stone}"), &[], false);
        let props = [("axis", AXES), ("east", BOOL), ("north", BOOL), ("south", BOOL), ("west", BOOL)];
        put(format!("{stone}_pillar"), &props, false);
    }
    put("metal_girder".into(), &["bottom", "top", "x", "z"].map(|s| (s, BOOL)), true);
    for wax in ["", "waxed_"] {
        for age in ["", "exposed_", "weathered_", "oxidized_"] {
            for kind in ["shingle", "tile"] {
                put(format!("{wax}{age}copper_{kind}s"), &[], false);
                let props: [(&str, &[&str]); 2] = [("type", &["bottom", "double", "top"]), ("waterlogged", BOOL)];
                put(format!("{wax}{age}copper_{kind}_slab"), &props, false);
            }
        }
    }
    out
}

/// Its properties in one order.
fn sorted(state: &str) -> String {
    let Some((id, list)) = state.strip_suffix(']').and_then(|s| s.split_once('[')) else { return state.to_owned() };
    let mut list: Vec<&str> = list.split(',').collect();
    list.sort_unstable();
    format!("{id}[{}]", list.join(","))
}

fn face(quad: &BakedModelQuad<'_>) -> Option<Face> {
    let (mut corners, mut uvs) = (*quad.positions, *quad.uvs);
    let near = |a: f32, b: f32| (a - b).abs() < 1.0e-4;
    // The way round decides which corner is the texture's top left one.
    for _ in 0..2 {
        let [a, b, c, _] = uvs;
        if near(b[0], a[0]) && near(b[1], c[1]) {
            let side = dir_from_api(quad.facing);
            let cull = quad.cull_face.map(dir_from_api);
            return Some(Face { sprite: quad.sprite.trim_start_matches("minecraft:").to_owned(), corners, uv: [a[0], a[1], c[0], c[1]], side, cull });
        }
        corners.rotate_left(1);
        uvs.rotate_left(1);
    }
    None
}

/// Called when the models of the resources are baked.
pub fn keep(models: &BakedModels<'_>) {
    let mut all = HashMap::new();
    for (id, states, parts) in states() {
        for state in states {
            let mut faces: Vec<Face> = Vec::new();
            let (mut seen, mut whole) = (false, true);
            models.visit_block_state(&id, &state, |_, model| {
                // Of several to choose from, the first.
                if seen && !parts {
                    return;
                }
                seen = true;
                for quad in model.quads() {
                    match face(&quad) {
                        Some(f) => faces.push(f),
                        None => whole = false,
                    }
                }
            });
            if whole && faces.iter().any(|f| f.sprite.starts_with(FOLDER)) {
                let list: Vec<String> = state.iter().map(|(k, v)| format!("{k}={v}")).collect();
                let name = if list.is_empty() { id.clone() } else { format!("{id}[{}]", list.join(",")) };
                all.insert(name, Arc::new(faces));
            }
        }
    }
    *MODELS.write().unwrap_or_else(|e| e.into_inner()) = Some(all);
}

/// A face as a structure draws it.
#[derive(Debug, PartialEq)]
pub struct Drawn {
    sprite: String,
    corners: [[f32; 3]; 4],
    uv: [f32; 4],
}

/// The faces of the blocks of a structure that join, in the order of its blocks.
pub fn faces_of(blocks: &[Held]) -> Vec<Option<Vec<Drawn>>> {
    let models = MODELS.read().unwrap_or_else(|e| e.into_inner());
    let Some(models) = models.as_ref() else { return Vec::new() };
    let found: Vec<_> = blocks.iter().map(|b| models.get(&sorted(&b.state))).collect();
    if found.iter().all(Option::is_none) {
        return Vec::new();
    }
    let all: HashMap<Pos, &str> = blocks.iter().map(|b| (b.at, b.state.as_str())).collect();
    let read = |at: Pos| all.get(&at).copied();
    let faces = |held: &Held, model: &Arc<Vec<Face>>| {
        let drawn = model.iter().filter(|f| !f.cull.is_some_and(|c| hidden(&read, held.at, c)));
        drawn.map(|f| shown(&read, held.at, f)).collect()
    };
    blocks.iter().zip(found).map(|(held, model)| Some(faces(held, model?))).collect()
}

/// Whether a neighbour hides a side: a casing, or `ConnectedGlassBlock.skipRendering` and `WindowBlock`'s.
fn hidden<'a>(read: &impl Fn(Pos) -> Option<&'a str>, pos: Pos, side: Dir) -> bool {
    let (Some(own), Some(next)) = (read(pos).map(id_of), read(add(pos, side.vector())).map(id_of)) else { return false };
    let glass = |id: &str| id.starts_with("create:") && (id.ends_with("framed_glass") || id.ends_with("_window"));
    if next.ends_with("_casing") {
        return true;
    }
    if !glass(own) || !glass(next) {
        return false;
    }
    own == next || !own.ends_with("_window") || !TRANSLUCENT.contains(&own) && side.axis() != Axis::Y
}

fn shown<'a>(read: &impl Fn(Pos) -> Option<&'a str>, pos: Pos, face: &Face) -> Drawn {
    let whole = face.uv.map(|v| v * 16.0);
    if !face.sprite.starts_with(FOLDER) {
        return Drawn { sprite: face.sprite.clone(), corners: face.corners, uv: whole };
    }
    let [right, up] = sheet_axes(face.side);
    let (left, down) = (right.opposite(), up.opposite());
    let ways: [(u8, &[Dir]); 8] = [
        (U, &[up]), (UR, &[up, right]), (R, &[right]), (DR, &[down, right]), (D, &[down]), (DL, &[down, left]),
        (L, &[left]), (UL, &[up, left]),
    ];
    let mask = ways.into_iter().filter(|(_, w)| joins(read, pos, face.side, w, &face.sprite)).fold(0, |m, w| m | w.0);
    let at = tile(mask);
    let (x, y) = ((at % COLUMNS) as f32, (at / COLUMNS) as f32);
    let [u0, v0, u1, v1] = face.uv;
    // Just inside the tile, or the edge of the next one shows as a line.
    let inside = |v: f32| v.clamp(EDGE, 1.0 - EDGE);
    let across = |u: f32| (x + inside(u)) * 16.0 / COLUMNS as f32;
    let along = |v: f32| (y + inside(v)) * 16.0 / ROWS as f32;
    Drawn { sprite: face.sprite.clone(), corners: face.corners, uv: [across(u0), along(v0), across(u1), along(v1)] }
}

pub fn draw(faces: &[Drawn], draw: &mut dyn BlockEntityDrawContext) {
    for face in faces {
        draw.quad(&face.sprite, face.corners, face.uv, 0xFF_FFFF);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mask(blocks: &[(Pos, &str)], side: Dir) -> u8 {
        let read = |at: Pos| blocks.iter().find(|b| b.0 == at).map(|b| b.1);
        let [right, up] = sheet_axes(side);
        let ways = [(U, up), (R, right), (D, up.opposite()), (L, right.opposite())];
        ways.into_iter().filter(|w| joins(&read, [0; 3], side, &[w.1], "")).fold(0, |m, w| m | w.0)
    }

    #[test]
    fn casings_join_what_is_cased_alike() {
        let casing = "create:andesite_casing";
        let across = "create:andesite_encased_shaft[axis=x]";
        assert_eq!(mask(&[([0, 0, 0], casing), ([1, 0, 0], across)], Dir::South), R);
        // Not at the end that its shaft comes out of, nor under another casing.
        assert_eq!(mask(&[([0, 0, 0], casing), ([0, 1, 0], across)], Dir::East), 0);
        assert_eq!(mask(&[([0, 0, 0], casing), ([1, 0, 0], casing), ([1, 0, 1], casing)], Dir::South), 0);
        assert_eq!(mask(&[([0, 0, 0], casing), ([1, 0, 0], "create:brass_casing")], Dir::South), 0);
    }

    #[test]
    fn a_corner_shows_only_between_two_joined_sides() {
        assert_eq!(tile(0), 0);
        assert_eq!(tile(255), 18);
        assert_eq!(tile(U | UR), tile(U));
        assert_eq!(tile(U | R), 12);
        assert_eq!(tile(U | UR | R), 25);
    }

    #[test]
    fn pillars_join_on_their_kept_sides() {
        let joined = "create:granite_pillar[axis=y,east=false,north=false,south=false,west=true]";
        let alone = "create:granite_pillar[axis=y,east=false,north=false,south=false,west=false]";
        assert_eq!(mask(&[([0, 0, 0], alone), ([1, 0, 0], joined)], Dir::South), R);
        assert_eq!(mask(&[([0, 0, 0], alone), ([1, 0, 0], alone)], Dir::South), 0);
        assert_eq!(mask(&[([0, 0, 0], alone), ([0, 1, 0], alone)], Dir::South), U);
    }

    #[test]
    fn glass_hides_the_sides_between() {
        let hides = |own: &str, next: &str, side: Dir| {
            let at = add([0; 3], side.vector());
            hidden(&|p: Pos| if p == at { Some(next) } else { (p == [0; 3]).then_some(own) }, [0; 3], side)
        };
        let (glass, window) = ("create:framed_glass", "create:oak_window");
        assert!(hides(glass, glass, Dir::Up) && hides(glass, window, Dir::Up));
        assert!(hides(window, window, Dir::Up) && hides(window, glass, Dir::East) && !hides(window, glass, Dir::Up));
        assert!(!hides(glass, "minecraft:stone", Dir::East) && !hides("create:layered_tuff", glass, Dir::East));
    }

    #[test]
    fn a_state_is_found_whatever_its_order() {
        assert_eq!(sorted("a:b[y=1,x=2]"), "a:b[x=2,y=1]");
        assert_eq!(sorted("a:b"), "a:b");
        let all: usize = states().iter().map(|s| s.1.len()).sum();
        assert!(all > 1000);
    }
}
