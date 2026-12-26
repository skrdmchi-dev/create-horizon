//! Horizon side of train tracks: `TrackBlock`, `TrackBlockEntity`, `TrackBlockItem`,
//! `TrackPlacement`, `TrackPaver` and `TrackRenderer` from Create 6.0.10. What decides where a
//! curve goes is in `engine::track`.
//!
//! Left out: `TrackBlockEntityTilt` (two slopes that meet stay two), tracks through portals,
//! `FakeTrackBlock`, breaking a curve by hitting it, and the railway graph.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::belt_hooks::{block_string, is_wet, set_state};
use crate::dims::{self, PerLevel};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::track::{self as core, Curve, From, Ground, Lies, Paving, Pieces, Plan, Shape, Vec3};
use crate::gearshifts::prop;
use crate::observers::id_of;
use crate::outliner::{Outline, Shape as Drawn, Slot};
use crate::persistence::{child, children, flag, get, list, put, put_bool, put_text};
use crate::replace_prop_in_state_str as with;
use crate::stock_hooks::colored;
use crate::{make_stack, resolve_item_id, state};

pub const ID: &str = "create:track";
const GIRDER: &str = "create:metal_girder";
const OFF_HAND: u32 = 40;
/// `AllDataComponents.TRACK_CONNECTING_FROM`
pub const FROM: &str = "create:track_connecting_from";
/// `isFoil`
const GLINT: &str = "minecraft:enchantment_glint_override";
const MODELS: [&str; 6] = [
    "create:block/track/tie",
    "create:block/track/segment_left",
    "create:block/track/segment_right",
    "create:block/metal_girder/segment_middle",
    "create:block/metal_girder/segment_top",
    "create:block/metal_girder/segment_bottom",
];
/// `AllSpecialTextures.THIN_CHECKERED` on the top of a block.
pub const TILE: &str = "create:block/thin_checkerboard_face";
/// `TrackRenderer.getViewDistance`
const VIEW: f64 = 192.0;

static PARTS: Mutex<[Option<ModelRef>; 6]> = Mutex::new([None; 6]);
/// Of the block's crumbs.
static BITS: Mutex<Option<ParticleKey>> = Mutex::new(None);
/// `PlaceExtendedCurvePacket`: whether the sprint key was down at the last click.
static WIDEST: AtomicBool = AtomicBool::new(false);

type Curves = Vec<Curve>;
/// The server's curves by the track they start at; what the game saves is in the block entities.
static SERVER: PerLevel<BTreeMap<Pos, Curves>> = PerLevel::new([const { Mutex::new(BTreeMap::new()) }; dims::SLOTS]);
static CLIENT: PerLevel<BTreeMap<Pos, Seen>> = PerLevel::new([const { Mutex::new(BTreeMap::new()) }; dims::SLOTS]);
/// Tracks that are gone, whose curves go as well.
static GONE: PerLevel<Vec<Pos>> = PerLevel::new([const { Mutex::new(Vec::new()) }; dims::SLOTS]);
/// Those a creative player broke: `cancelDrops`.
static KEPT: PerLevel<Vec<Pos>> = PerLevel::new([const { Mutex::new(Vec::new()) }; dims::SLOTS]);

/// What the client knows of a track with curves.
#[derive(Default)]
struct Seen {
    curves: Curves,
    drawn: [Vec<ModelInstance>; 6],
    /// Ticks until the light is looked at again.
    relight: u32,
}

/// What is drawn of where the track in hand would go.
struct Preview {
    /// `animation`, now and a tick ago.
    share: [f32; 2],
    left: i32,
    plan: Option<Plan>,
    hints: Option<(Pos, i32, [HashSet<Pos>; 2])>,
}

static PREVIEW: Mutex<Preview> = Mutex::new(Preview { share: [0.0; 2], left: -FADE, plan: None, hints: None });
/// `OutlineEntry.FADE_TICKS`
const FADE: i32 = 8;

pub fn forget_world() {
    SERVER.lock().clear();
    CLIENT.lock().clear();
    GONE.lock().clear();
    KEPT.lock().clear();
    if let Ok(mut preview) = PREVIEW.lock() {
        *preview = Preview { share: [0.0; 2], left: -FADE, plan: None, hints: None };
    }
}

pub fn model_ids() -> impl Iterator<Item = String> {
    MODELS.into_iter().chain([TILE]).map(str::to_owned)
}

pub fn set_models(find: &mut dyn FnMut(&str) -> Option<ModelRef>) {
    if let Ok(mut parts) = PARTS.lock() {
        *parts = MODELS.map(find);
    }
}

fn shape_of(text: &str) -> Option<Shape> {
    (id_of(text) == ID).then(|| prop(text, "shape").and_then(Shape::from_name))?
}

fn wet(yes: bool) -> &'static str {
    if yes { "true" } else { "false" }
}

// ---------------------------------------------------------------------------------------------
// Tags
// ---------------------------------------------------------------------------------------------

fn vector(v: Vec3) -> Tag {
    Tag::List(v.map(|v| Tag::Double(v.to_bits())).to_vec().into())
}

fn read_vector(tag: Option<&Tag>) -> Option<Vec3> {
    let Some(Tag::List(all)) = tag else { return None };
    let all: Vec<f64> = all.as_slice().iter().filter_map(|t| if let Tag::Double(v) = t { Some(f64::from_bits(*v)) } else { None }).collect();
    Vec3::try_from(all.as_slice()).ok()
}

fn read_pos(tag: Option<&Tag>) -> Option<Pos> {
    let Some(Tag::IntArray(at)) = tag else { return None };
    Pos::try_from(at.as_slice()).ok()
}

/// `BezierConnection.write`: seen from the track at `base`.
fn write_curve(curve: &Curve, base: Pos) -> Compound {
    let one = |key: &str, tag: Tag| {
        let mut c = Compound::new();
        put(&mut c, key, tag);
        c
    };
    let mut c = Compound::new();
    put_bool(&mut c, "Girder", curve.girder);
    put_bool(&mut c, "Primary", curve.primary);
    let near = |p: Pos| (0..3).map(|i| p[i] - base[i]).collect::<Vec<i32>>();
    put(&mut c, "Positions", list(curve.ends.iter().map(|p| one("Pos", Tag::IntArray(near(*p))))));
    let from = core::corner(base);
    put(&mut c, "Starts", list(curve.starts.iter().map(|v| one("V", vector(core::sub(*v, from))))));
    put(&mut c, "Axes", list(curve.axes.iter().map(|v| one("V", vector(*v)))));
    put(&mut c, "Normals", list(curve.normals.iter().map(|v| one("V", vector(*v)))));
    put_text(&mut c, "Material", "create:andesite");
    c
}

fn read_curve(c: &Compound, base: Pos) -> Option<Curve> {
    let pair = |key: &str| -> Option<[Vec3; 2]> {
        let all: Vec<Vec3> = children(c, key).filter_map(|v| read_vector(get(v, "V"))).collect();
        <[Vec3; 2]>::try_from(all).ok()
    };
    let ends: Vec<Pos> = children(c, "Positions").filter_map(|p| read_pos(get(p, "Pos"))).collect();
    let ends = <[Pos; 2]>::try_from(ends).ok()?.map(|p| std::array::from_fn(|i| p[i] + base[i]));
    Some(Curve {
        ends,
        starts: pair("Starts")?.map(|v| core::add(v, core::corner(base))),
        axes: pair("Axes")?,
        normals: pair("Normals")?,
        primary: flag(c, "Primary"),
        girder: flag(c, "Girder"),
    })
}

fn read_curves(data: &Compound, base: Pos) -> Curves {
    children(data, "Connections").filter_map(|c| read_curve(c, base)).collect()
}

/// `ConnectingFrom` on the stack.
fn from_of(host: &dyn Host, stack: &ItemStack) -> Option<From> {
    stack.components()?;
    let saved = stack.to_saved_nbt(host)?;
    let c = child(child(&saved, "components")?, FROM)?;
    let v = |key: &str| read_vector(get(c, key));
    Some(From { pos: read_pos(get(c, "pos"))?, axis: v("axis")?, normal: v("normal")?, end: v("end")? })
}

fn with_from(host: &dyn Host, stack: &ItemStack, from: Option<From>) -> Option<ItemStack> {
    let mut saved = stack.to_saved_nbt(host)?;
    let mut c = child(&saved, "components").cloned().unwrap_or_default();
    match from {
        Some(from) => {
            let mut ours = Compound::new();
            put(&mut ours, "pos", Tag::IntArray(from.pos.to_vec()));
            put(&mut ours, "axis", vector(from.axis));
            put(&mut ours, "normal", vector(from.normal));
            put(&mut ours, "end", vector(from.end));
            put(&mut c, FROM, Tag::Compound(ours));
            put_bool(&mut c, GLINT, true);
        }
        None => {
            c.remove(&FROM.into());
            c.remove(&GLINT.into());
        }
    }
    put(&mut saved, "components", Tag::Compound(c));
    ItemStack::from_saved_nbt(host, &saved)
}

// ---------------------------------------------------------------------------------------------
// Laying
// ---------------------------------------------------------------------------------------------

struct Land<'a> {
    host: &'a dyn Host,
    level: LevelRef,
    /// Whether the curves known are the server's.
    server: bool,
}

impl Land<'_> {
    fn replaceable(&self, pos: Pos) -> bool {
        self.level.block_state(self.host, pos).and_then(|s| self.host.block_states().replaceable(s)).unwrap_or(false)
    }
}

impl Ground for Land<'_> {
    fn track(&self, pos: Pos) -> Option<Shape> {
        shape_of(&block_string(self.host, self.level, pos)?)
    }

    fn free(&self, pos: Pos) -> bool {
        let flower = || {
            let block = self.level.block_state(self.host, pos).map(|s| s.block());
            block.is_some_and(|b| self.host.block_in_tag(b, "minecraft:flowers") == Some(true))
        };
        self.replaceable(pos) || flower()
    }

    fn joined(&self, a: Pos, b: Pos) -> bool {
        let to_b = |curves: &Curves| curves.iter().any(|c| c.ends[1] == b);
        if self.server { SERVER.lock().get(&a).is_some_and(to_b) } else { CLIENT.lock().get(&a).is_some_and(|s| to_b(&s.curves)) }
    }
}

/// `getStateForPlacement` at `pos`, and whether a track can be there.
fn placed_at(land: &Land<'_>, pos: Pos, look: [f32; 2]) -> Option<Shape> {
    if land.track([pos[0], pos[1] - 1, pos[2]]).is_some() {
        return None;
    }
    let sturdy = |at: Pos, face| land.level.block_face_sturdy(land.host, at, face, SupportType::Full).unwrap_or(false);
    let climbs = |by: Pos| {
        let at: Pos = std::array::from_fn(|i| pos[i] + by[i]);
        sturdy(at, BlockFace::Up) && !sturdy([at[0], at[1] + 1, at[2]], BlockFace::Down)
    };
    Some(Shape::placed(core::look(look[0], look[1]), look[0], climbs))
}

/// What the blocks in the other hand pave.
struct Pavers {
    item: ItemKey,
    id: String,
    kind: Paving,
}

fn pavers(host: &dyn Host, stack: Option<&ItemStack>) -> Option<Pavers> {
    let item = stack?.item();
    let block = host.item_block(item)?;
    let id = resolve_item_id(host, item)?;
    let tagged = |name: &str| Identifier::parse(name).ok().and_then(|id| host.tags().key(&id)).is_some_and(|k| host.tags().is_in_tag(item, k) == Some(true));
    if id == "minecraft:air" || tagged("create:invalid_for_track_paving") {
        return None;
    }
    let states = host.block_states();
    let first = host.block_state_id(&block.id(host).to_string())?;
    let bare = states.has_block_entity(first) == Some(true) || matches!(states.collision(first), Some(StateCollision::Fixed(boxes)) if boxes.is_empty());
    let kind = if id == GIRDER {
        Paving::Girder
    } else if host.block_in_tag(block, "minecraft:walls") == Some(true) {
        Paving::Wall
    } else if host.block_in_tag(block, "minecraft:slabs") == Some(true) {
        Paving::Slab
    } else {
        Paving::Block
    };
    (!bare).then_some(Pavers { item, id, kind })
}

/// What a click would lay, with what it costs in tracks and in paving.
struct Work {
    plan: Plan,
    tracks: u32,
    pavement: core::Pavement,
    pavers: Option<Pavers>,
}

/// `tryConnect`. `carried` is all the player has, None in creative mode.
fn plan(
    land: &Land<'_>,
    from: From,
    (to, shape): (Pos, Shape),
    look: [f32; 2],
    off_hand: Option<&ItemStack>,
    carried: Option<&[ItemStack]>,
    widest: bool,
) -> Work {
    let pavers = pavers(land.host, off_hand);
    // The preview asks without the girder, which does not change where the curve goes.
    let girder = land.server && pavers.as_ref().is_some_and(|p| p.kind == Paving::Girder);
    let mut plan = core::connect(land, from, to, shape, core::look(look[0], look[1]), girder, widest);
    if !plan.valid {
        return Work { plan, tracks: 0, pavement: core::Pavement::default(), pavers };
    }
    let tracks = plan.tracks(land);
    let block = pavers.as_ref().map(|p| p.id.clone()).unwrap_or_default();
    let free = |pos: Pos| {
        land.replaceable(pos) && block_string(land.host, land.level, pos).is_none_or(|t| id_of(&t) != block)
    };
    let pavement = pavers.as_ref().map(|p| plan.pave(p.kind, free)).unwrap_or_default();
    if let Some(carried) = carried {
        let track = land.host_item(ID);
        let has = |item: Option<ItemKey>| -> u32 {
            carried.iter().filter(|s| Some(s.item()) == item).map(|s| s.count() as u32).sum()
        };
        let short = if has(track) < tracks {
            Some("not_enough_tracks")
        } else if has(pavers.as_ref().map(|p| p.item)) < pavement.items {
            Some("not_enough_pavement")
        } else {
            None
        };
        if short.is_some() {
            (plan.valid, plan.curve, plan.message) = (false, None, short);
        }
    }
    Work { plan, tracks, pavement, pavers }
}

impl Land<'_> {
    fn host_item(&self, id: &str) -> Option<ItemKey> {
        make_stack(self.host, id, 1).map(|s| s.item())
    }
}

fn says(key: &str, color: &str) -> Text {
    colored(Text::translate(format!("create.track.{key}"), Vec::new()), color)
}

/// What a click with a track in the main hand does, decided the same on both sides.
enum Click {
    /// Nothing of ours: the block is placed.
    Place,
    /// `junction_start`
    Refuse,
    Select(From),
    Clear,
    Connect(From, Pos, Option<Shape>),
}

fn classify(land: &Land<'_>, stack: &ItemStack, pos: Pos, face: Dir, look: [f32; 2], sneaking: bool) -> Click {
    let there = land.track(pos);
    let Some(from) = from_of(land.host, stack) else {
        return match there {
            None => Click::Place,
            Some(shape) if shape.is_junction() => Click::Refuse,
            Some(shape) => Click::Select(From::select(pos, shape, core::look(look[0], look[1]))),
        };
    };
    if sneaking {
        return Click::Clear;
    }
    if there.is_some() {
        return Click::Connect(from, pos, there);
    }
    let beside = std::array::from_fn(|i| pos[i] + face.vector()[i]);
    let at = if land.replaceable(pos) { pos } else { beside };
    Click::Connect(from, at, if land.replaceable(at) { placed_at(land, at, look) } else { None })
}

fn is_track(host: &dyn Host, stack: Option<&ItemStack>) -> bool {
    stack.is_some_and(|s| resolve_item_id(host, s.item()).as_deref() == Some(ID))
}

/// Whether the click is ours. The server does the rest.
pub fn click_client(host: &dyn ClientHost, level: LevelRef, stack: Option<&ItemStack>, pos: Pos, face: Dir, sneaking: bool) -> bool {
    let Some(stack) = stack.filter(|s| is_track(host, Some(s))) else { return false };
    let Some(look) = host.local_rotation() else { return false };
    WIDEST.store(sprints(host), Relaxed);
    let land = Land { host, level, server: false };
    !matches!(classify(&land, stack, pos, face, look, sneaking), Click::Place)
}

fn sprints(host: &dyn ClientHost) -> bool {
    host.mapping("key.sprint").ok().flatten().is_some_and(|m| m.down)
}

/// `clearSelection`, for a click in the air: the stack in hand has a start.
pub fn clears(host: &dyn Host, stack: &ItemStack) -> bool {
    is_track(host, Some(stack)) && from_of(host, stack).is_some()
}

pub fn clear_server(host: &mut dyn ServerHost, player: u128) {
    let Some(who) = host.player(player) else { return };
    let slots = who.inventory_slots(&*host).unwrap_or_default();
    let held = who.selected_slot(&*host).map(|s| s as u32);
    let Some((slot, stack)) = slots.into_iter().find(|(s, _)| Some(*s) == held) else { return };
    let Some(new) = with_from(&*host, &stack, None) else { return };
    let _ = who.set_inventory_slot(host, slot, Some(new));
    let _ = who.action_bar(host, says("selection_cleared", "white"));
    if let (Some(level), Some(at)) = (who.entity().level(&*host), who.entity().position(&*host)) {
        let _ = level.play_sound(host, "minecraft:entity.item_frame.remove_item", at, SoundSource::Blocks, 0.75, 1.0);
    }
}

/// `TrackBlockItem.useOn`. True: the click was ours.
pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, face: Dir, player: u128, sneaking: bool) -> bool {
    let Some(who) = host.player(player) else { return false };
    let slots = who.inventory_slots(&*host).unwrap_or_default();
    let held = who.selected_slot(&*host).map(|s| s as u32);
    let Some((slot, stack)) = slots.iter().find(|(s, _)| Some(*s) == held) else { return false };
    if !is_track(&*host, Some(stack)) {
        return false;
    }
    let Some(look) = who.entity().rotation(&*host) else { return false };
    let middle = pos.map(|v| f64::from(v) + 0.5);
    let click = classify(&Land { host: &*host, level, server: true }, stack, pos, face, look, sneaking);
    let (from, to, shape) = match click {
        Click::Place => return false,
        Click::Refuse => {
            let _ = who.action_bar(host, says("junction_start", "red"));
            return true;
        }
        Click::Clear => {
            clear_server(host, player);
            return true;
        }
        Click::Select(from) => {
            if let Some(new) = with_from(&*host, stack, Some(from)) {
                let _ = who.set_inventory_slot(host, *slot, Some(new));
            }
            let _ = level.play_sound(host, "minecraft:entity.item_frame.add_item", middle, SoundSource::Blocks, 0.75, 1.0);
            return true;
        }
        Click::Connect(from, to, shape) => (from, to, shape),
    };
    let Some(shape) = shape else { return true };
    if who.may_build(&*host) == Some(false) {
        return true;
    }
    let creative = who.is_creative(&*host).unwrap_or(false);
    let off_hand = slots.iter().find(|(s, _)| *s == OFF_HAND).map(|(_, s)| s);
    // `Inventory.items` and the off hand.
    let carried: Vec<_> = slots.iter().filter(|(s, _)| *s < 36 || *s == OFF_HAND).cloned().collect();
    let stacks: Vec<ItemStack> = carried.iter().map(|(_, s)| s.clone()).collect();
    let work = {
        let land = Land { host: &*host, level, server: true };
        plan(&land, from, (to, shape), look, off_hand, (!creative).then_some(&stacks), WIDEST.load(Relaxed))
    };
    if let Some(message) = work.plan.message {
        let _ = who.action_bar(host, Text::translate(format!("create.track.{message}"), Vec::new()));
    }
    if !work.plan.valid {
        if let Some(at) = who.entity().position(&*host) {
            let _ = level.play_sound(host, "create:deny", at, SoundSource::Players, 1.0, 1.0);
        }
        return true;
    }
    if !creative {
        let mut order = carried;
        // Those in hand go last.
        order.sort_by_key(|(s, _)| (*s == OFF_HAND, *s == *slot, *s));
        let track = stack.item();
        let mut due = vec![(track, work.tracks)];
        due.extend(work.pavers.as_ref().map(|p| (p.item, work.pavement.items)));
        for (slot, stack) in order {
            let Some((_, due)) = due.iter_mut().find(|(item, due)| *item == stack.item() && *due > 0) else { continue };
            let taken = (*due).min(stack.count() as u32);
            *due -= taken;
            let left = stack.count() - taken;
            let mut rest = stack;
            let rest = (left > 0 && rest.set_count(left).is_ok()).then_some(rest);
            let _ = who.set_inventory_slot(host, slot, rest);
        }
    }
    lay(host, level, &work);
    let now = who.inventory_slots(&*host).unwrap_or_default().into_iter().find(|(s, _)| s == slot);
    if let Some((slot, stack)) = now.filter(|(_, s)| is_track(&*host, Some(s)))
        && let Some(new) = with_from(&*host, &stack, None)
    {
        let _ = who.set_inventory_slot(host, slot, Some(new));
    }
    if let Some(sound) = level.block_state(&*host, to).and_then(|s| host.block_states().sound(s)) {
        let at = to.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, &sound.place, at, SoundSource::Blocks, (sound.volume + 1.0) / 2.0, sound.pitch * 0.8);
    }
    true
}

/// `paveTracks` and `placeTracks`
fn lay(host: &mut dyn ServerHost, level: LevelRef, work: &Work) {
    if let Some(pavers) = &work.pavers {
        for (pos, lies) in &work.pavement.blocks {
            let soaked = block_string(&*host, level, *pos).is_some_and(|t| is_wet(&t));
            let props = match (pavers.kind, lies) {
                (Paving::Slab, Lies::Bottom) => format!("[type=bottom,waterlogged={}]", wet(soaked)),
                (Paving::Slab, Lies::Top) => format!("[type=top,waterlogged={}]", wet(soaked)),
                (Paving::Slab, _) => "[type=double]".to_owned(),
                (Paving::Girder, Lies::Along { x }) => {
                    format!("[top=false,bottom=false,{}=true]", if *x { "x" } else { "z" })
                }
                _ => String::new(),
            };
            let made = [format!("{}{props}", pavers.id), pavers.id.clone()];
            // A girder without an axis of its own.
            if !made.iter().any(|t| host.block_state_id(t).is_some() && set_state(host, level, *pos, t)) {
                crate::belt_hooks::set_state(host, level, *pos, &pavers.id);
            }
        }
    }
    let laid = work.plan.laid(&Land { host: &*host, level, server: true });
    for (pos, shape, free) in laid {
        let Some(old) = block_string(&*host, level, pos) else { continue };
        let new = match shape_of(&old) {
            Some(there) => with(&old, "shape", there.overlay(shape).name()),
            None if free => format!("{ID}[shape={},turn=false,waterlogged={}]", shape.name(), wet(is_wet(&old))),
            None => continue,
        };
        if new != old {
            set_state(host, level, pos, &new);
        }
    }
    let Some(curve) = &work.plan.curve else { return };
    for (i, pos) in curve.ends.into_iter().enumerate() {
        let Some(old) = block_string(&*host, level, pos) else { continue };
        let new = if shape_of(&old).is_some() {
            with(&old, "turn", "true")
        } else {
            format!("{ID}[shape={},turn=true,waterlogged={}]", work.plan.shapes[i].name(), wet(is_wet(&old)))
        };
        set_state(host, level, pos, &new);
    }
    for curve in [curve.clone(), curve.secondary()] {
        let base = curve.ends[0];
        let mut curves = curves_at(&*host, level, base);
        if let Some(old) = curves.iter().position(|c| c.ends[1] == curve.ends[1]) {
            curves.remove(old);
        }
        curves.push(curve);
        store(host, level, base, curves);
    }
}

fn curves_at(host: &dyn Host, level: LevelRef, pos: Pos) -> Curves {
    if let Some(known) = SERVER.lock().get(&pos) {
        return known.clone();
    }
    let data = host.block_entity(level, pos).and_then(|e| e.data(host));
    data.map(|d| read_curves(&d, pos)).unwrap_or_default()
}

fn store(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, curves: Curves) {
    if let Some(entity) = host.block_entity(level, pos) {
        let mut data = entity.data(&*host).unwrap_or_default();
        put(&mut data, "Connections", list(curves.iter().map(|c| write_curve(c, pos))));
        let _ = entity.replace_data(host, data);
    }
    SERVER.lock().insert(pos, curves);
}

/// `TrackBlock.onSneakWrenched`: the player gets what its curves are made of.
pub fn wrenched(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128) {
    let Some(who) = host.player(player).filter(|p| p.is_creative(&*host) == Some(false)) else { return };
    if block_string(&*host, level, pos).is_none_or(|t| id_of(&t) != ID || prop(&t, "turn") != Some("true")) {
        return;
    }
    KEPT.lock().push(pos);
    for curve in curves_at(&*host, level, pos) {
        for (id, mut due) in [(ID, curve.tracks()), (GIRDER, curve.girders())] {
            while due > 0 {
                let some = due.min(64);
                due -= some;
                if let Some(stack) = make_stack(&*host, id, some as _) {
                    let _ = who.give_stack(host, stack);
                }
            }
        }
    }
}

/// `removeInboundConnections` for the tracks that went, and `removeConnection` at the other end.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let mut gone = std::mem::take(&mut *GONE.lock());
    // The game tells nothing of a track that stays and only turns no more.
    let known: Vec<Pos> = SERVER.lock().keys().copied().collect();
    let straight = |pos: &Pos| block_string(&*host, level, *pos).is_some_and(|t| prop(&t, "turn") != Some("true"));
    gone.extend(known.into_iter().filter(straight));
    let kept = std::mem::take(&mut *KEPT.lock());
    for pos in gone {
        let curves = SERVER.lock().remove(&pos).unwrap_or_default();
        // `cancelDrops`: nothing falls where a track stays.
        let stays = block_string(&*host, level, pos).is_some_and(|t| shape_of(&t).is_some());
        let drops = !stays && !kept.contains(&pos);
        for curve in curves {
            let other = curve.ends[1];
            let mut there = curves_at(&*host, level, other);
            let Some(at) = there.iter().position(|c| c.ends[1] == pos) else { continue };
            there.remove(at);
            if there.is_empty() {
                SERVER.lock().remove(&other);
                if let Some(text) = block_string(&*host, level, other).filter(|t| shape_of(t).is_some_and(|s| !s.is_portal())) {
                    set_state(host, level, other, &with(&text, "turn", "false"));
                }
            } else {
                store(host, level, other, there);
            }
            fall_apart(host, level, &curve, drops);
        }
    }
}

/// `spawnItems` and `spawnDestroyParticles`
fn fall_apart(host: &mut dyn ServerHost, level: LevelRef, curve: &Curve, drops: bool) {
    let base = core::corner(curve.ends[0]);
    let run = curve.run();
    let crumbs = BITS.lock().ok().and_then(|b| *b);
    let looks = [ID, GIRDER].map(|id| host.block_state_id(id));
    for (i, segment) in curve.segments(&run).iter().enumerate() {
        for way in [1.0, -1.0] {
            let at = core::add(core::add(segment.at, core::scale(segment.normal, way * 14.0 / 16.0)), base);
            let Some(crumbs) = crumbs else { continue };
            let options = ParticleOptions::simple(crumbs);
            level.send_particles(host, &options, looks[0], at, [0.0; 3], 0.0, 1);
            if curve.girder {
                level.send_particles(host, &options, looks[1], [at[0], at[1] - 0.5, at[2]], [0.0; 3], 0.0, 1);
            }
        }
        if !drops || i % 2 != 0 || i == run.segments {
            continue;
        }
        let at = core::add(segment.at, base).map(|v| v + (crate::package_entity::unit() - 0.5) * 0.25);
        let girders = if curve.girder { 2 } else { 0 };
        for id in std::iter::once(ID).chain(std::iter::repeat_n(GIRDER, girders)) {
            if let Some(stack) = make_stack(&*host, id, 1) {
                let _ = level.spawn_item(host, at[0], at[1], at[2], stack, 10);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// `TrackPlacement.clientTick`
pub fn client_tick(host: &mut dyn ClientHost) {
    let level = host.client_session().client_level();
    if let Some(level) = level {
        let turns = |pos: Pos| block_string(&*host, level, pos).is_some_and(|t| prop(&t, "turn") == Some("true"));
        CLIENT.lock().retain(|pos, seen| {
            seen.relight = seen.relight.saturating_sub(1);
            turns(*pos)
        });
    }
    let shown = level.and_then(|level| aim(&*host, level)).map(|(plan, hints, says)| {
        let _ = host.show_action_bar(says);
        (plan, hints)
    });
    let Ok(mut preview) = PREVIEW.lock() else { return };
    preview.left -= 1;
    let Some((plan, hints)) = shown else {
        if preview.left < -FADE {
            (preview.plan, preview.hints) = (None, None);
        }
        return;
    };
    if let Some(hints) = hints {
        preview.hints = Some(hints);
    }
    // `LerpedFloat.chase(.., 0.25, EXP)`
    let target = if plan.valid { 1.0 } else { 0.0 };
    let now = preview.share[1];
    preview.share = [now, now + (target - now) * 0.25];
    preview.left = 1;
    preview.plan = Some(plan);
}

type Hints = (Pos, i32, [HashSet<Pos>; 2]);

fn aim(host: &dyn ClientHost, level: LevelRef) -> Option<(Plan, Option<Hints>, Text)> {
    let CrosshairTarget::Block { pos, hit, .. } = host.crosshair_target()? else { return None };
    let hands = [Hand::Main, Hand::Off].map(|hand| host.local_held_stack(hand));
    let stack = hands.iter().flatten().find(|s| is_track(host, Some(s)))?;
    let from = from_of(host, stack)?;
    let mut pos = [pos.x, pos.y, pos.z];
    let face = Dir::from_vector(hit.face)?;
    let look = host.local_rotation()?;
    let land = Land { host, level, server: false };
    let shape = match land.track(pos) {
        Some(shape) => shape,
        // On grass there is no preview either.
        None if land.replaceable(pos) => return None,
        None => {
            pos = std::array::from_fn(|i| pos[i] + face.vector()[i]);
            placed_at(&land, pos, look).filter(|_| land.replaceable(pos))?
        }
    };
    let creative = host.local_player().and_then(|p| p.is_creative(host)).unwrap_or(false);
    let mut carried: Vec<ItemStack> = host.local_inventory().unwrap_or_default().into_iter().take(36).flatten().collect();
    carried.extend(hands[1].clone());
    let carried = (!creative).then_some(carried.as_slice());
    let widest = sprints(host);
    let try_at = |at: Pos| plan(&land, from, (at, shape), look, hands[1].as_ref(), carried, widest).plan;
    let plan = try_at(pos);
    let (key, color) = match plan.message {
        _ if plan.valid => ("valid_connection", "green"),
        Some("second_point") => ("second_point", "white"),
        Some(message) => (message, "red"),
        None => return None,
    };
    let angle = ((22.5 + (90.0 + look[0]) % 360.0) as i32) / 8;
    let old = PREVIEW.lock().ok().and_then(|p| p.hints.as_ref().map(|h| (h.0, h.1)));
    let mut hints = None;
    if face == Dir::Up && old != Some((pos, angle)) {
        let mut found = [HashSet::new(), HashSet::new()];
        for x in -2..=2 {
            for z in -2..=2 {
                let at = [pos[0] + x, pos[1], pos[2] + z];
                found[usize::from(!try_at(at).valid)].insert([at[0], at[1] - 1, at[2]]);
            }
        }
        hints = Some((pos, angle, found));
    }
    if face == Dir::Up
        && let Ok(mut st) = state().lock()
    {
        let known = PREVIEW.lock().ok().and_then(|p| p.hints.clone());
        if let Some((.., [good, bad])) = hints.as_ref().or(known.as_ref())
            && !good.is_empty()
            && !bad.is_empty()
        {
            for (slot, cluster, color) in [(Slot::TrackGood, good, 0x95CD41), (Slot::TrackBad, bad, 0xEA5C2B)] {
                let shape = Drawn::Cluster(cluster.clone());
                st.glue.outlines.show(slot, Outline { shape, color, width: 0.0, faces: true });
            }
        }
    }
    Some((plan, hints, says(key, color)))
}

/// The two rails to where the track in hand would go.
fn draw_preview(partial: f32, draw: &mut dyn WorldDrawContext) {
    let Ok(preview) = PREVIEW.lock() else { return };
    let Some(plan) = &preview.plan else { return };
    let share_of = |left: i32| if left >= 0 { 1.0 } else { 1.0 + left as f32 / FADE as f32 };
    let fade = share_of(preview.left + 1) + (share_of(preview.left) - share_of(preview.left + 1)) * partial;
    let fade = f64::from(fade.max(0.0).powi(3));
    if fade < 1.0 / 8.0 {
        return;
    }
    let share = f64::from(preview.share[1]);
    let mix = |shift: u32| {
        let of = |c: u32| f64::from(c >> shift & 0xFF);
        ((of(0xEA5C2B) + (of(0x95CD41) - of(0xEA5C2B)) * share) as u32) << shift
    };
    let color = 0xFF00_0000 | mix(16) | mix(8) | mix(0);
    let mut quads = Vec::new();
    for i in 0..2 {
        let way = core::normalize(plan.axes[i]);
        let out = core::scale(core::cross(plan.normals[i], way), 15.0 / 16.0);
        let extent = if plan.valid { plan.extent[i] } else { 0 };
        let less = if i == 0 && plan.curve.is_none() && extent > 0 { 2 } else { 0 };
        let far = core::scale(way, f64::from(extent - less) * core::length(plan.axes[i]));
        for rail in [out, core::scale(out, -1.0)] {
            let at = core::add(core::add(plan.ends[i], rail), [0.0, 0.25, 0.0]);
            push_line(&mut quads, core::sub(at, core::scale(way, 0.125)), core::add(at, far), fade / 8.0, color);
        }
    }
    if let Some(curve) = &plan.curve {
        let (reach, width) = (share * 7.0 / 8.0 + 1.0 / 8.0, share / 16.0 + 1.0 / 16.0);
        for pair in curve.preview().windows(2) {
            for side in 0..2 {
                let (was, now) = (pair[0][side], pair[1][side]);
                let middle = core::lerp(0.5, was, now);
                let ends = [was, now].map(|end| core::lerp(reach, middle, end));
                push_line(&mut quads, ends[0], ends[1], width * fade, color);
            }
        }
    }
    let _ = draw.quads(&quads);
}

/// `Outline.bufferCuboidLine`, without shading.
fn push_line(quads: &mut Vec<WorldQuad>, from: Vec3, to: Vec3, width: f64, color: u32) {
    let along = core::sub(to, from);
    let way = if core::length(along) < 1e-5 { [0.0, 0.0, 1.0] } else { core::normalize(along) };
    let side = core::normalize(core::cross([0.0, 1.0, 0.0], way));
    let side = if core::length(side) < 0.5 { [1.0, 0.0, 0.0] } else { side };
    let up = core::cross(way, side);
    let half = width / 2.0;
    let (from, to) = (core::sub(from, core::scale(way, half)), core::add(to, core::scale(way, half)));
    let corner = |end: Vec3, a: f64, b: f64| core::add(end, core::add(core::scale(side, a * half), core::scale(up, b * half)));
    let ring = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)];
    let mut push = |c: [Vec3; 4]| {
        quads.push(WorldQuad::new(c, color, WorldDepth::Tested));
        quads.push(WorldQuad::new([c[0], c[3], c[2], c[1]], color, WorldDepth::Tested));
    };
    for i in 0..4 {
        let (a, b) = (ring[i], ring[(i + 1) % 4]);
        push([corner(from, a.0, a.1), corner(from, b.0, b.1), corner(to, b.0, b.1), corner(to, a.0, a.1)]);
    }
    push(ring.map(|(a, b)| corner(from, a, b)));
    push(ring.map(|(a, b)| corner(to, a, b)));
}

/// `TrackRenderer.renderBezierTurn`
pub fn draw(host: &dyn ClientHost, view: &WorldRenderView, partial: f32, draw: &mut dyn WorldDrawContext) {
    let level = host.client_session().client_level();
    let mut all: [Vec<ModelInstance>; 6] = Default::default();
    for (pos, seen) in CLIENT.lock().iter_mut() {
        let away = core::sub(core::corner(*pos), view.camera);
        if core::length(away) > VIEW {
            continue;
        }
        if seen.relight == 0 {
            seen.relight = 20;
            seen.drawn = Default::default();
            for curve in seen.curves.iter().filter(|c| c.primary) {
                instances(host, level, *pos, &curve.pieces(), &mut seen.drawn);
            }
        }
        for (all, one) in all.iter_mut().zip(&seen.drawn) {
            all.extend_from_slice(one);
        }
    }
    let parts = PARTS.lock().map_or([None; 6], |p| *p);
    for (part, copies) in parts.into_iter().zip(&all) {
        if let Some(part) = part.filter(|_| !copies.is_empty()) {
            let _ = draw.draw_model_instances(part, copies);
        }
    }
    draw_preview(partial, draw);
}

fn instances(host: &dyn ClientHost, level: Option<LevelRef>, pos: Pos, pieces: &Pieces, into: &mut [Vec<ModelInstance>; 6]) {
    let mut lights: HashMap<Pos, LightCoords> = HashMap::new();
    let all = [&pieces.ties, &pieces.left, &pieces.right, &pieces.beams, &pieces.tops, &pieces.bottoms];
    for (into, poses) in into.iter_mut().zip(all) {
        for pose in poses {
            // Those on the rails are lit as the middle of the track is, which is no lower.
            let cell = core::block([3, 7, 11].map(|i| f64::from(pose[i])));
            let cell: Pos = std::array::from_fn(|i| pos[i] + cell[i]);
            let light = *lights.entry(cell).or_insert_with(|| crate::render::sample_light(host, level, cell));
            into.push(ModelInstance::new(core::corner(pos), *pose, 0xFFFF_FFFF, light, Overlay::NONE));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The block
// ---------------------------------------------------------------------------------------------

pub fn register(registrar: &mut dyn Registrar) {
    let kind = registrar.block_entity_type(ID).blocks(&[ID]).build();
    let _ = registrar.block_entity_part(&kind, TrackPart);
    let part: Arc<dyn BlockPart> = Arc::new(TrackPart);
    let key = registrar.block_key(ID);
    registrar.attach_block_part(key, "create_track", part);
    if let Ok(mut bits) = BITS.lock() {
        *bits = Some(registrar.particle_key("minecraft:block"));
    }
}

struct TrackPart;

impl BlockPart for TrackPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::CanSurvive),
            Some(HookId::OnDestroyedByPlayer),
            Some(HookId::AffectNeighborsAfterRemoval),
        ]
    }

    fn state_for_placement(&self, level: &dyn LevelHost, event: &mut StateForPlacementEvent<'_>) -> Option<Option<BlockState>> {
        let PlacementSource::Player { yaw, pitch, .. } = event.context.source else { return None };
        let pos = [event.context.pos.x, event.context.pos.y, event.context.pos.z];
        let sturdy = |at: Pos, face| level.face_sturdy(at, face, SupportType::Full).unwrap_or(false);
        let climbs = |by: Pos| {
            let at: Pos = std::array::from_fn(|i| pos[i] + by[i]);
            sturdy(at, BlockFace::Up) && !sturdy([at[0], at[1] + 1, at[2]], BlockFace::Down)
        };
        let shape = Shape::placed(core::look(yaw, pitch), yaw, climbs);
        let text = with(&level.state_string(event.state)?, "shape", shape.name());
        let soaked = crate::fixtures::wet(level, pos);
        Some(level.block_state_id(&with(&with(&text, "turn", "false"), "waterlogged", soaked)))
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let below = level.block_state([event.pos.x, event.pos.y - 1, event.pos.z]);
        Some(below.and_then(|s| level.state_string(s)).is_none_or(|t| id_of(&t) != ID))
    }

    /// `playerWillDestroy`
    fn on_destroyed_by_player(&self, host: &mut dyn ServerHost, event: &mut OnDestroyedByPlayerEvent<'_>) -> Option<bool> {
        let _in = dims::at(&*host);
        if host.player(event.player)?.is_creative(&*host) == Some(true) {
            KEPT.lock().push(event.pos);
        }
        None
    }

    /// `onRemove`
    fn affect_neighbors_after_removal(&self, level: &dyn LevelHost, event: &mut AffectNeighborsAfterRemovalEvent<'_>) {
        let _in = dims::enter(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let turns = |s: Option<BlockState>| s.and_then(|s| level.state_string(s)).is_some_and(|t| prop(&t, "turn") == Some("true") && id_of(&t) == ID);
        if turns(Some(event.state)) && !turns(level.block_state(pos)) {
            GONE.lock().push(pos);
        }
    }
}

impl BlockEntityPart for TrackPart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntityUpdateTag),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        let mut data = Compound::new();
        put(&mut data, "Connections", list(std::iter::empty()));
        Some(data)
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    /// Brings to mind what was saved.
    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let _in = dims::at(&*host);
        let Some(pos) = event.entity.position(&*host).filter(|p| !SERVER.lock().contains_key(p)) else { return };
        let Some(level) = event.entity.level(&*host) else { return };
        if block_string(&*host, level, pos).is_none_or(|t| prop(&t, "turn") != Some("true")) {
            return;
        }
        let curves = event.entity.data(&*host).map(|d| read_curves(&d, pos)).unwrap_or_default();
        SERVER.lock().insert(pos, curves);
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let _in = dims::at(&*host);
        let curves = read_curves(event.entity.data_view().nbt(), event.pos);
        let mut known = CLIENT.lock();
        let seen = known.entry(event.pos).or_default();
        if seen.curves != curves {
            (seen.curves, seen.relight) = (curves, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_curve_is_saved_and_read() {
        let from = From::select([5, 60, 5], Shape::Xo, [1.0, 0.0, 0.0]);
        let curve = Curve {
            ends: [[5, 60, 5], [12, 61, 12]],
            starts: [from.end, [12.5, 61.0, 12.0]],
            axes: [[1.0, 0.0, 0.0], [0.0, 0.0, -1.0]],
            normals: [[0.0, 1.0, 0.0]; 2],
            primary: true,
            girder: true,
        };
        assert_eq!(read_curve(&write_curve(&curve, [5, 60, 5]), [5, 60, 5]), Some(curve.clone()));
        let mut data = Compound::new();
        put(&mut data, "Connections", list([write_curve(&curve, [5, 60, 5])].into_iter()));
        assert_eq!(read_curves(&data, [5, 60, 5]).len(), 1);
    }
}
