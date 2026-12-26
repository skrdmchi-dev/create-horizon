//! Wooden and metal brackets on shafts, cogwheels and pipes: `BracketBlock`, `BracketBlockItem`
//! and `BracketedBlockEntityBehaviour`.
use std::collections::HashMap;

use mod_api::{
    ClientHost, LevelRef, ModelInstance, ModelRef, Overlay, ServerHost, SoundSource,
    WorldDrawContext,
};

use crate::belt_hooks::block_string;
use crate::recipes::HeldItem;
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::gearshifts::prop;
use crate::pipes::{self, Shape};
use crate::tunnels::add;
use crate::{CreateState, state};

type Pos = [i32; 3];

pub const IDS: [&str; 2] = ["create:wooden_bracket", "create:metal_bracket"];
const KINDS: [&str; 3] = ["pipe", "cog", "shaft"];

#[derive(Clone, Debug, PartialEq)]
pub struct Bracket {
    pub metal: bool,
    pub facing: Dir,
    pub along_first: bool,
    /// Its place in `KINDS`.
    pub kind: usize,
    /// The block it holds: it falls off when that changes.
    pub on: String,
}

impl Bracket {
    pub fn id(&self) -> &'static str {
        IDS[usize::from(self.metal)]
    }

    pub fn state(&self) -> String {
        let (first, facing, kind) = (self.along_first, self.facing.name(), KINDS[self.kind]);
        format!("{}[axis_along_first={first},facing={facing},type={kind}]", self.id())
    }

    pub fn read(state: &str, on: String) -> Option<Self> {
        let id = state.split('[').next()?;
        Some(Self {
            metal: IDS.iter().position(|i| *i == id)? == 1,
            facing: Dir::ALL.into_iter().find(|d| prop(state, "facing") == Some(d.name()))?,
            along_first: prop(state, "axis_along_first") == Some("true"),
            kind: KINDS.iter().position(|k| prop(state, "type") == Some(k))?,
            on,
        })
    }

    /// Its model, and the turns about X and Y from the blockstate file.
    fn model(&self) -> (usize, i32, i32) {
        let (wall, x, y) = match (self.facing, self.along_first) {
            (Dir::Up, first) => (0, 0, if first { 90 } else { 0 }),
            (Dir::Down, first) => (0, 180, if first { 90 } else { 0 }),
            (Dir::East, first) => (1, if first { 90 } else { 0 }, 0),
            (Dir::West, first) => (1, if first { 90 } else { 0 }, 180),
            (Dir::North, first) => (1, if first { 0 } else { 90 }, 270),
            (Dir::South, first) => (1, if first { 0 } else { 90 }, 90),
        };
        (self.kind * 4 + wall * 2 + usize::from(self.metal), x, y)
    }
}

/// What a bracket on this block would hold: its axis, none for a bent pipe, and the bracket's kind.
/// `None` for blocks that take none.
fn target(state: &str) -> Option<(Option<Axis>, usize)> {
    let axis = || prop(state, "axis").map(crate::world_kinetics::axis_from_str);
    match state.split('[').next()? {
        "create:shaft" => Some((axis(), 2)),
        "create:cogwheel" | "create:large_cogwheel" => Some((axis(), 1)),
        pipes::PIPE | pipes::GLASS => Some((Shape::from_state(state)?.straight(), 0)),
        _ => None,
    }
}

/// `BracketBlock.getSuitableBracket`: its facing goes with whether it is along the first axis.
fn suitable(target: Option<Axis>, side: Dir) -> Option<(Dir, bool)> {
    let target = target.filter(|&t| t != side.axis())?;
    let first = if side.axis() == Axis::Z { target == Axis::Y } else { target == Axis::Z };
    Some((side, !first))
}

/// What a bracket goes by to notice that its block changed: `onRemove` of pipes and shafts, of
/// which only the latter may get wet.
pub fn look<'a>(id: &str, get: impl Fn(&'static str) -> Option<&'a str>) -> String {
    let pipe = matches!(id, pipes::PIPE | pipes::GLASS);
    let mut text = id.to_owned();
    for key in ["axis", "alt", "down", "up", "north", "south", "west", "east", "waterlogged"] {
        if let Some(value) = get(key).filter(|_| pipe || key != "waterlogged") {
            text += &format!(",{key}={value}");
        }
    }
    text
}

pub fn look_of(state: &str) -> String {
    look(state.split('[').next().unwrap_or_default(), |key| prop(state, key))
}

/// Follows the block at `pos`; its bracket drops when it is another one now.
pub fn follow<'a>(st: &mut CreateState, pos: Pos, id: &str, get: impl Fn(&'static str) -> Option<&'a str>) {
    if st.storage.brackets.get(&pos).is_some_and(|b| b.on != look(id, get))
        && let Some(old) = st.storage.brackets.remove(&pos)
    {
        st.dropped_items.push((pos, HeldItem::new(old.id(), 1)));
        st.broken_brackets.push((pos, old.state()));
    }
}

/// Whether the pipe at `pos` is held in place.
pub fn holds(pos: Pos) -> bool {
    state().lock().is_ok_and(|st| st.storage.brackets.contains_key(&pos))
}

/// `FluidPipeBlock.canConnectTo`: a pipe in a bracket only goes on the way it does.
pub fn lets_connect(state: &str, held: impl FnOnce() -> bool, side: Dir) -> bool {
    let straight = || Shape::from_state(state).and_then(Shape::straight) == Some(side.axis());
    state.split('[').next() != Some(pipes::PIPE) || straight() || !held()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Click {
    Place { metal: bool },
    Remove,
}

pub fn classify(state: &str, pos: Pos, held: Option<&str>, sneaking: bool) -> Option<Click> {
    target(state)?;
    match held? {
        "create:wrench" => (!sneaking && holds(pos)).then_some(Click::Remove),
        id => IDS.iter().position(|i| *i == id).map(|i| Click::Place { metal: i == 1 }),
    }
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, old: &str, player: u128, face: Dir, click: Click) {
    let user = host.player(player);
    let creative = user.and_then(|p| p.is_creative(host)).unwrap_or(false);
    if let Ok(mut st) = state().lock() {
        crate::adopt_block(&*host, level, &mut st, pos);
    }
    let Some((axis, kind)) = target(old) else { return };
    let removed = match click {
        Click::Place { metal } => {
            let look = user.and_then(|p| p.entity().rotation(host)).map(|r| crate::nearest_look(r[0], r[1]));
            let found = suitable(axis, face).or_else(|| suitable(axis, look?.opposite()));
            let Some((facing, along_first)) = found else { return };
            let new = Bracket { metal, facing, along_first, kind, on: look_of(old) };
            let Ok(mut st) = state().lock() else { return };
            if st.storage.brackets.get(&pos) == Some(&new) {
                return;
            }
            let before = st.storage.brackets.insert(pos, new);
            st.storage.pipes.look_again(pos);
            drop(st);
            let sound = if metal { "minecraft:block.netherite_block.place" } else { "minecraft:block.scaffolding.place" };
            let _ = level.play_sound(host, sound, pos.map(|v| f64::from(v) + 0.5), SoundSource::Blocks, 0.75, 1.0);
            crate::consume_held_in_survival(host, player, IDS[usize::from(metal)]);
            before
        }
        Click::Remove => {
            let Ok(mut st) = state().lock() else { return };
            let before = st.storage.brackets.remove(&pos);
            st.storage.pipes.look_again(pos);
            drop(st);
            if let Some(state) = before.as_ref().and_then(|b| host.block_state_id(&b.state())) {
                let _ = level.block_break_effect(host, pos, state);
            }
            before
        }
    };
    crate::pipe_hooks::reshape_around(host, level, pos);
    if let Some(old) = removed.filter(|_| !creative) {
        for left in crate::give_items(host, player, [HeldItem::new(old.id(), 1)]) {
            if let Ok(mut st) = state().lock() {
                st.dropped_items.push((pos, left));
            }
        }
    }
    if click == Click::Remove
        && let Some(shape) = Shape::from_state(old).filter(|s| s.kind == pipes::Kind::Pipe)
    {
        // `tryRemoveBracket`: the pipe looks for its neighbours again.
        let way = match shape.straight() {
            Some(Axis::X) => Dir::East,
            Some(Axis::Z) => Dir::South,
            _ => Dir::Up,
        };
        crate::pipe_hooks::reshape(host, level, pos, old, way, None);
    }
}

/// The crumbs of brackets that fell off.
pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef) {
    let broken = state().lock().map(|mut st| std::mem::take(&mut st.broken_brackets)).unwrap_or_default();
    for (pos, bracket) in broken {
        if let Some(state) = host.block_state_id(&bracket) {
            let _ = level.block_break_effect(host, pos, state);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, Default)]
pub struct BracketModels(Vec<Option<ModelRef>>);

pub fn model_ids() -> Vec<String> {
    let each = |kind| ["ground_wooden", "ground_metal", "wall_wooden", "wall_metal"].map(|m| format!("create:block/bracket/{kind}/{m}"));
    KINDS.into_iter().flat_map(each).collect()
}

impl BracketModels {
    pub fn resolve(get: impl Fn(&str) -> Option<ModelRef>) -> Self {
        Self(model_ids().iter().map(|id| get(id)).collect())
    }
}

/// `BlockModelRotation`: about the block's middle, X first, both the other way round.
fn turned(x: i32, y: i32) -> [f32; 12] {
    let quarter = |degrees: i32| match (-degrees).rem_euclid(360) {
        90 => (1.0, 0.0),
        180 => (0.0, -1.0),
        270 => (-1.0, 0.0),
        _ => (0.0, 1.0),
    };
    let ((sx, cx), (sy, cy)) = (quarter(x), quarter(y));
    let m: [[f32; 3]; 3] = [[cy, sy * sx, sy * cx], [0.0, cx, -sx], [-sy, cy * sx, cy * cx]];
    let mut out = [0.0; 12];
    for (row, r) in m.iter().enumerate() {
        out[row * 4..row * 4 + 3].copy_from_slice(r);
        out[row * 4 + 3] = 0.5 - 0.5 * (r[0] + r[1] + r[2]);
    }
    out
}

pub fn draw(host: &dyn ClientHost, models: &BracketModels, brackets: &HashMap<Pos, Bracket>, draw: &mut dyn WorldDrawContext) {
    let level = host.client_session().client_level();
    let mut parts = vec![Vec::new(); models.0.len()];
    for (&pos, bracket) in brackets {
        let (model, x, y) = bracket.model();
        let light = crate::render::sample_light(host, level, pos);
        if let Some(part) = parts.get_mut(model) {
            part.push(ModelInstance::new(pos.map(f64::from), turned(x, y), 0xFFFF_FFFF, light, Overlay::NONE));
        }
    }
    for (model, copies) in models.0.iter().zip(&parts) {
        if let Some(model) = model.filter(|_| !copies.is_empty()) {
            let _ = draw.draw_model_instances(model, copies);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn moved(m: [f32; 12], p: [f32; 3]) -> [i32; 3] {
        std::array::from_fn(|r| {
            ((m[r * 4] * p[0] + m[r * 4 + 1] * p[1] + m[r * 4 + 2] * p[2] + m[r * 4 + 3]) * 16.0).round() as i32
        })
    }

    #[test]
    fn its_plate_is_on_the_far_side_of_where_it_faces() {
        for facing in Dir::ALL {
            for along_first in [false, true] {
                let b = Bracket { metal: false, facing, along_first, kind: 0, on: String::new() };
                let (model, x, y) = b.model();
                // The middle of the plate: on the floor, or on the west side.
                let plate = if model & 2 == 0 { [0.5, 0.0, 0.5] } else { [0.0, 0.5, 0.5] };
                let v = facing.vector();
                assert_eq!(moved(turned(x, y), plate), std::array::from_fn(|i| 8 - 8 * v[i]), "{facing:?}");
            }
        }
    }

    #[test]
    fn its_opening_is_along_the_shaft() {
        for facing in Dir::ALL {
            for axis in [Axis::X, Axis::Y, Axis::Z].into_iter().filter(|&a| a != facing.axis()) {
                let (facing, along_first) = suitable(Some(axis), facing).unwrap();
                let (_, x, y) = Bracket { metal: false, facing, along_first, kind: 2, on: String::new() }.model();
                // Both models open towards Z.
                let (a, b) = (moved(turned(x, y), [0.5; 3]), moved(turned(x, y), [0.5, 0.5, 1.0]));
                let way = (0..3).find(|&i| a[i] != b[i]).unwrap();
                assert_eq!(way, axis as usize, "{facing:?} {axis:?}");
            }
        }
    }

    #[test]
    fn none_goes_on_the_ends_or_on_bent_pipes() {
        assert_eq!(suitable(Some(Axis::X), Dir::East), None);
        let bent = "create:fluid_pipe[down=false,east=true,north=true,south=false,up=false,waterlogged=false,west=false]";
        assert_eq!(target(bent), Some((None, 0)));
        assert_eq!(target("create:andesite_encased_shaft[axis=x]"), None);
        assert_eq!(target("create:cogwheel[axis=x,waterlogged=false]"), Some((Some(Axis::X), 1)));
    }

    #[test]
    fn shafts_may_get_wet_but_pipes_may_not() {
        let same = |a: &str, b: &str| look_of(a) == look_of(b);
        assert!(same("create:shaft[axis=x,waterlogged=false]", "create:shaft[axis=x,waterlogged=true]"));
        assert!(!same("create:shaft[axis=x,waterlogged=false]", "create:shaft[axis=y,waterlogged=false]"));
        let glass = "create:glass_fluid_pipe[alt=false,axis=x,waterlogged=false]";
        assert!(!same(glass, &glass.replace("waterlogged=false", "waterlogged=true")));
    }

    #[test]
    fn a_held_pipe_only_joins_straight_on() {
        let pipe = "create:fluid_pipe[down=false,east=true,north=false,south=false,up=false,waterlogged=false,west=true]";
        assert!(lets_connect(pipe, || true, Dir::East));
        assert!(!lets_connect(pipe, || true, Dir::Up));
        assert!(lets_connect(pipe, || false, Dir::Up));
    }

    #[test]
    fn it_reads_what_it_writes() {
        let b = Bracket { metal: true, facing: Dir::West, along_first: true, kind: 1, on: "x".into() };
        assert_eq!(Bracket::read(&b.state(), "x".into()), Some(b));
    }
}
