//! Super Glue: `SuperGlueSelectionHandler`, `SuperGlueEntity`, `SuperGlueItem` and
//! `SuperGlueHandler`. Create keeps each box of glue as an invisible entity; here they are
//! `MachineStorage::glue`, saved with the chunk of their lowest corner.
use std::collections::{HashMap, HashSet};

use mod_api::text::{Text, TextStyle};
use mod_api::*;

use crate::engine::contraption::DEFAULT_MAX_BLOCKS;
use crate::engine::contraption::glue::{OffhandPlacement, Search, Volume, offhand_placement, selection};
use crate::outliner::{Outline, Outliner, Shape, Slot};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::tunnels::add;
use crate::contraptions::View;
use crate::{resolve_item_id, state};

const ID: &str = "create:super_glue";
const PASSIVE: u32 = 0x4D9162;
const HIGHLIGHT: u32 = 0x68C586;
const FAIL: u32 = 0xC5B548;
const DONE: u32 = 0xB5F2C6;
const OFF_HAND: u32 = 40;

/// What the client asks of the server: `SuperGlueSelectionPacket` and `SuperGlueRemovalPacket`.
#[derive(Clone, Copy, Debug)]
pub enum Request {
    Glue { player: u128, from: Pos, to: Pos },
    Remove { player: u128, volume: Volume, sound: Pos },
}

/// `SuperGlueSelectionHandler`
#[derive(Default)]
pub struct Handler {
    first: Option<Pos>,
    hovered: Option<Pos>,
    cluster: Option<HashSet<Pos>>,
    /// The box looked at, and the block its removal is heard from.
    selected: Option<(Volume, Pos)>,
    pub outlines: Outliner,
    cooldown: u32,
    pub requests: Vec<Request>,
    /// `GlueEffectPacket`
    effects: Vec<(Pos, Dir)>,
    pub slime: Option<ParticleKey>,
}

impl Handler {
    /// Drops everything of a world that has closed.
    pub fn forget(&mut self) {
        *self = Self { slime: self.slime, ..Self::default() };
    }

    /// The boxes within 32 blocks of the player, 16 up and down.
    fn nearby<'a>(&self, host: &dyn ClientHost, glue: &'a [Volume]) -> impl Iterator<Item = &'a Volume> {
        let player = host.local_player().filter(|_| self.first.is_none());
        let bounds = player.and_then(|p| p.entity().bounding_box(host));
        glue.iter().filter(move |v| bounds.is_some_and(|b| is_near(**v, b)))
    }

    fn discard(&mut self) {
        self.cluster = None;
        self.first = None;
        self.cooldown = 0;
    }
}

fn is_near(volume: Volume, [low, high]: [[f64; 3]; 2]) -> bool {
    let [from, to] = volume.corners();
    let range = [32.0, 16.0, 32.0];
    (0..3).all(|i| f64::from(from[i]) < high[i] + range[i] && f64::from(to[i]) + 1.0 > low[i] - range[i])
}

/// `AABB.clip`: where a ray first enters the box.
fn enters(volume: Volume, from: [f64; 3], to: [f64; 3]) -> Option<[f64; 3]> {
    let [low, high] = volume.corners();
    let mut best: Option<f64> = None;
    for axis in 0..3 {
        let along = to[axis] - from[axis];
        if along.abs() < 1e-7 {
            continue;
        }
        let plane = if along > 0.0 { f64::from(low[axis]) } else { f64::from(high[axis]) + 1.0 };
        let t = (plane - from[axis]) / along;
        let inside = (0..3).filter(|&i| i != axis).all(|i| {
            let at = from[i] + (to[i] - from[i]) * t;
            at > f64::from(low[i]) - 1e-7 && at < f64::from(high[i]) + 1.0 + 1e-7
        });
        if t > 0.0 && t < best.unwrap_or(1.0) && inside {
            best = Some(t);
        }
    }
    best.map(|t| std::array::from_fn(|i| from[i] + (to[i] - from[i]) * t))
}

/// The outer block faces of a box.
pub fn box_faces(volume: Volume) -> impl Iterator<Item = (Pos, Dir)> {
    let [low, high] = volume.corners();
    Dir::ALL.into_iter().flat_map(move |side| {
        let axis = side.axis().index();
        let level = if side.vector()[axis] > 0 { high[axis] } else { low[axis] };
        let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
        (low[u]..=high[u]).flat_map(move |a| {
            (low[v]..=high[v]).map(move |b| {
                let mut pos = [0; 3];
                (pos[axis], pos[u], pos[v]) = (level, a, b);
                (pos, side)
            })
        })
    })
}

pub fn cluster_faces(cluster: &HashSet<Pos>) -> impl Iterator<Item = (Pos, Dir)> {
    let open = |(pos, side): &(Pos, Dir)| !cluster.contains(&add(*pos, side.vector()));
    cluster.iter().flat_map(|&pos| Dir::ALL.into_iter().map(move |side| (pos, side))).filter(open)
}

/// `BlockClusterOutline.Cluster`: an edge shared by two of the blocks isn't part of the outline.
pub fn cluster_edges(cluster: &HashSet<Pos>) -> Vec<(Pos, Pos)> {
    let mut edges: HashMap<(Pos, usize), bool> = HashMap::new();
    for pos in cluster {
        for axis in 0..3 {
            for corner in 0..4 {
                let mut at = *pos;
                at[(axis + 1) % 3] += corner & 1;
                at[(axis + 2) % 3] += corner >> 1;
                let odd = edges.entry((at, axis)).or_default();
                *odd = !*odd;
            }
        }
    }
    let mut edges: Vec<_> = edges.into_iter().filter(|(_, odd)| *odd).map(|(edge, _)| edge).collect();
    edges.sort_unstable();
    let ends = |(from, axis): (Pos, usize)| {
        let mut to: Pos = from;
        to[axis] += 1;
        (from, to)
    };
    edges.into_iter().map(ends).collect()
}

/// `SuperGlueEntity.isSideSticky`, apart from slime and honey.
fn side_sticky(view: &View, pos: Pos, side: Dir) -> bool {
    let Some(text) = view.text(pos) else { return false };
    let id = text.split('[').next().unwrap_or("");
    let faces = || text.contains(&format!("facing={}", side.name()));
    match id {
        "create:cart_assembler" => side == Dir::Up,
        "create:mechanical_bearing" | "create:windmill_bearing" | "create:clockwork_bearing"
        | "create:sticky_mechanical_piston" | "create:sticker" | "create:gantry_carriage" => faces(),
        _ => false,
    }
}

/// `SuperGlueSelectionHelper.searchGlueGroup`
fn search(view: &View, from: Pos, to: Pos, search: Search) -> Option<HashSet<Pos>> {
    let found = selection(view, from, to, search, DEFAULT_MAX_BLOCKS, |p, side| side_sticky(view, p, side));
    found.ok().map(|s| s.attached).filter(|a| a.len() >= 2 || !a.contains(&to))
}

fn colored(color: u32) -> TextStyle {
    let mut style = TextStyle::default();
    style.color = Some(format!("#{color:06X}"));
    style
}

fn status(key: &str, plain: &str, color: u32) -> Text {
    Text::translate_with_fallback(format!("create.super_glue.{key}"), plain, Vec::new()).with_style(colored(color))
}

fn holding(host: &dyn ClientHost) -> bool {
    holds(host, ID)
}

/// Whether this client's player has `id` in the main hand.
pub fn holds(host: &dyn ClientHost, id: &str) -> bool {
    let held = host.local_held_stack(Hand::Main).and_then(|s| resolve_item_id(host, s.item()));
    held.as_deref() == Some(id)
}

fn looking_at(host: &dyn ClientHost) -> Option<(Pos, Option<Dir>)> {
    match host.crosshair_target()? {
        CrosshairTarget::Block { pos, hit, .. } => Some(([pos.x, pos.y, pos.z], Dir::from_vector(hit.face))),
        _ => None,
    }
}

fn sneaking(host: &dyn ClientHost) -> bool {
    host.local_player().and_then(|p| p.entity().is_shift_key_down(host)).unwrap_or(false)
}

pub fn look(rotation: [f32; 2]) -> [f64; 3] {
    let [yaw, pitch] = rotation.map(|d| f64::from(d).to_radians());
    [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()]
}

/// `BLOCK_INTERACTION_RANGE`
pub fn reach(host: &dyn Host, player: PlayerRef) -> f64 {
    if player.is_creative(host).unwrap_or(false) { 5.0 } else { 4.5 }
}

/// `SuperGlueSelectionHandler.tick`
pub fn client_tick(host: &mut dyn ClientHost) {
    let effects = state().lock().map(|mut st| std::mem::take(&mut st.glue.effects)).unwrap_or_default();
    for (pos, side) in effects {
        slime_crumbs(host, pos, side);
    }
    let message = tick_selection(&*host);
    if let Ok(mut st) = state().lock() {
        st.glue.outlines.tick();
    }
    if let Some(message) = message {
        let _ = host.show_action_bar(message);
    }
}

fn tick_selection(host: &dyn ClientHost) -> Option<Text> {
    let holds = holding(host);
    let mut message = None;
    let (first, before) = {
        let Ok(mut st) = state().lock() else { return None };
        let crate::CreateState { glue, storage, .. } = &mut *st;
        glue.selected = None;
        if !holds {
            let discard = glue.first.is_some();
            glue.cooldown = 0;
            if discard {
                glue.discard();
            }
            return discard.then(|| status("abort", "Selection discarded", 0xFFFFFF));
        }
        if glue.cooldown > 0 {
            if glue.cooldown == 25 {
                message = Some(Text::literal(""));
            }
            glue.outlines.keep(Slot::Cluster);
            glue.cooldown -= 1;
        }
        if glue.first.is_none()
            && let Some(player) = host.local_player()
            && let (Some(eye), Some(turn)) = (player.entity().eye_position(host), player.entity().rotation(host))
        {
            let (range, ahead) = (reach(host, player) + 1.0, look(turn));
            let end = std::array::from_fn(|i| eye[i] + ahead[i] * range);
            let distance = |at: &[f64; 3]| (0..3).map(|i| (at[i] - eye[i]).powi(2)).sum::<f64>();
            let hits = glue.nearby(host, &storage.glue).filter_map(|v| Some((*v, enters(*v, eye, end)?)));
            let nearest = hits.min_by(|(_, a), (_, b)| distance(a).total_cmp(&distance(b)));
            glue.selected = nearest.map(|(v, at)| (v, at.map(|c| c.floor() as i32)));
            let boxes: Vec<Volume> = glue.nearby(host, &storage.glue).copied().collect();
            for volume in boxes {
                // Unselected until the last glue has settled.
                let chosen = glue.cooldown == 0 && glue.selected.is_some_and(|(v, _)| v == volume);
                let (color, width) = if chosen { (HIGHLIGHT, 1.0 / 16.0) } else { (PASSIVE, 1.0 / 64.0) };
                let outline = Outline { shape: Shape::Box(volume), color, width, faces: chosen };
                glue.outlines.show(Slot::Glue(volume), outline);
            }
        }
        (glue.first, glue.hovered)
    };
    let hovered = looking_at(host).map(|(pos, _)| pos);
    let Some(to) = hovered else {
        if let Ok(mut st) = state().lock() {
            st.glue.hovered = None;
        }
        return message;
    };
    let Some(from) = first else {
        if let Ok(mut st) = state().lock().map_err(|_| ())
            && !sneaking(host)
        {
            st.glue.hovered = Some(to);
            st.glue.cluster = None;
        }
        return message;
    };
    if (0..3).map(|i| i64::from(from[i] - to[i]).pow(2)).sum::<i64>() >= 24 * 24 {
        return Some(status("too_far", "Selected area is too big", FAIL));
    }
    if before != Some(to) {
        let level = host.client_session().client_level()?;
        let boxes = state().lock().map(|st| st.storage.glue.clone()).unwrap_or_default();
        let cluster = search(&View::new(host, level, &boxes), from, to, Search::Preview);
        if let Ok(mut st) = state().lock() {
            st.glue.hovered = Some(to);
            st.glue.cluster = cluster;
        }
        return message;
    }
    let cancel = sneaking(host);
    let mut st = state().lock().ok()?;
    let Some(cluster) = &st.glue.cluster else { return message };
    // The glue in hand always has the one use this takes.
    let (color, key, plain) = if !cluster.contains(&to) {
        (FAIL, "cannot_reach", "Selected blocks must be connected")
    } else if cancel {
        (FAIL, "click_to_discard", "Sneak-click to discard selection")
    } else {
        (HIGHLIGHT, "click_to_confirm", "Click again to confirm")
    };
    let cluster = Shape::Cluster(cluster.clone());
    let area = Shape::Box(Volume::span(from, to));
    let outlines = &mut st.glue.outlines;
    outlines.show(Slot::Selection, Outline { shape: area, color, width: 1.0 / 16.0, faces: true });
    outlines.show(Slot::Cluster, Outline { shape: cluster, color: PASSIVE, width: 1.0 / 64.0, faces: false });
    Some(status(key, plain, color))
}

/// `SuperGlueSelectionHandler.onMouseInput`. True when the click goes no further.
pub fn click_client(host: &mut dyn ClientHost, key: InteractionKey) -> bool {
    if !matches!(key, InteractionKey::Attack | InteractionKey::Use) || !holding(host) {
        return false;
    }
    let Some(player) = host.local_player().filter(|p| p.may_build(host).unwrap_or(false)) else {
        return false;
    };
    // `useItemOn` of a chassis comes first.
    if key == InteractionKey::Use && crate::chassis::takes_glue(host) {
        return false;
    }
    let target = looking_at(host);
    let sneaks = sneaking(host);
    let uuid = player.uuid();
    let (at, message, pitch, crumbs) = {
        let Ok(mut st) = state().lock() else { return false };
        let glue = &mut st.glue;
        if key == InteractionKey::Attack {
            let Some((volume, sound)) = glue.selected.take() else {
                // `SuperGlueItem.canAttackBlock`
                return target.is_some();
            };
            glue.cooldown = 0;
            glue.requests.push(Request::Remove { player: uuid, volume, sound });
            return true;
        }
        if sneaks {
            if glue.first.is_none() {
                return false;
            }
            glue.discard();
            (None, status("abort", "Selection discarded", 0xFFFFFF), 0.0, None)
        } else {
            let Some(hovered) = glue.hovered else { return false };
            if let (Some(from), Some(cluster)) = (glue.first, glue.cluster.take()) {
                if !cluster.contains(&hovered) {
                    glue.cluster = Some(cluster);
                    return true;
                }
                glue.requests.push(Request::Glue { player: uuid, from, to: hovered });
                glue.discard();
                let shape = Shape::Cluster(cluster);
                glue.outlines.show(Slot::Cluster, Outline { shape, color: DONE, width: 1.0 / 24.0, faces: true });
                glue.cooldown = 40;
                (Some(hovered), status("success", "Applying Glue...", 0xFFFFFF), 0.95, None)
            } else {
                glue.first = Some(hovered);
                let face = target.and_then(|(_, face)| face);
                (Some(hovered), status("first_pos", "First position selected", 0xFFFFFF), 0.85, face)
            }
        }
    };
    let _ = host.show_action_bar(message);
    if let Some(pos) = at {
        let middle = pos.map(|v| f64::from(v) + 0.5);
        let slime = ("minecraft:block.slime_block.place", 0.5, pitch);
        for (name, volume, pitch) in [slime, ("minecraft:entity.item_frame.add_item", 0.75, 1.0)] {
            let sound = SoundPlay::at(name, SoundSource::Blocks, middle).with_volume(volume).with_pitch(pitch);
            let _ = host.play_local_sound(&sound, 0);
        }
        if let Some(side) = crumbs {
            slime_crumbs(host, pos, side);
        }
    }
    true
}

/// `SuperGlueItem.spawnParticles` for a full block.
pub fn slime_crumbs(host: &mut dyn ClientHost, pos: Pos, side: Dir) {
    let Some(options) = crate::make_stack(host, "minecraft:slime_ball", 1)
        .and_then(|ball| host.item_particle_options(&ball))
    else {
        return;
    };
    let axis = side.axis().index();
    let (u, v) = ((axis + 1) % 3, (axis + 2) % 3);
    for _ in 0..40 {
        let roll = state().lock().map(|mut st| st.belt_random.next(1 << 16)).unwrap_or(0);
        let angle = f64::from(roll) / f64::from(1 << 16) * std::f64::consts::TAU;
        // `axisAlingedPlaneOf` is the diagonal of the face.
        let round = [angle.cos(), angle.sin()].map(|c| c * std::f64::consts::SQRT_2);
        let mut at = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + f64::from(side.vector()[i]) * 0.5);
        at[u] += round[0].clamp(-0.5, 0.5);
        at[v] += round[1].clamp(-0.5, 0.5);
        let mut motion = [0.0; 3];
        motion[u] = angle.cos() / 16.0;
        motion[v] = angle.sin() / 16.0;
        host.add_particle(&options, at, motion);
    }
}

/// Does what the clients asked for since the last tick.
pub fn answer(host: &mut dyn ServerHost, level: LevelRef, requests: Vec<Request>) {
    for request in requests {
        match request {
            Request::Glue { player, from, to } => {
                let Some(player) = host.player(player) else { continue };
                if !can_reach(host, player, to) || !may_glue(host, level, from, to) || !use_glue(host, level, player) {
                    continue;
                }
                let volume = Volume::span(from, to);
                if let Ok(mut st) = state().lock() {
                    st.storage.glue.push(volume);
                }
                spawn_particles(host, level, volume);
                crate::advancements::give(host, vec![(player.uuid(), "super_glue")]);
            }
            Request::Remove { player, volume, sound } => {
                let feet = host.player(player).and_then(|p| p.entity().position(host));
                let [low, high] = volume.corners();
                // The entity stands at the middle of its box's floor.
                let away = |feet: [f64; 3]| {
                    let at = [0, 1, 2].map(|i| {
                        if i == 1 { f64::from(low[1]) } else { f64::from(low[i] + high[i] + 1) / 2.0 }
                    });
                    (0..3).map(|i| (feet[i] - at[i]).powi(2)).sum::<f64>()
                };
                if feet.is_none_or(|f| away(f) > 32.0 * 32.0) {
                    continue;
                }
                let removed = state().lock().is_ok_and(|mut st| {
                    let index = st.storage.glue.iter().position(|v| *v == volume);
                    index.map(|i| st.storage.glue.remove(i)).is_some()
                });
                if removed {
                    let at = sound.map(|v| f64::from(v) + 0.5);
                    let name = "minecraft:block.slime_block.place";
                    let _ = level.play_sound(host, name, at, SoundSource::Blocks, 0.5, 0.5);
                    spawn_particles(host, level, volume);
                }
            }
        }
    }
}

/// `Player.canInteractWithBlock` with two blocks to spare.
fn can_reach(host: &dyn Host, player: PlayerRef, to: Pos) -> bool {
    let Some(eye) = player.entity().eye_position(host) else { return false };
    let away = |i: usize| {
        let low = f64::from(to[i]);
        eye[i] - eye[i].clamp(low, low + 1.0)
    };
    (0..3).map(|i| away(i).powi(2)).sum::<f64>() < (reach(host, player) + 2.0).powi(2)
}

fn may_glue(host: &dyn Host, level: LevelRef, from: Pos, to: Pos) -> bool {
    // Other glue doesn't count here.
    search(&View::new(host, level, &[]), from, to, Search::Commit).is_some_and(|c| c.contains(&to))
}

/// `SuperGlueSelectionHelper.collectGlueFromInventory`
fn use_glue(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef) -> bool {
    if player.is_creative(host).unwrap_or(false) {
        return true;
    }
    let chosen = player.selected_slot(host).map(|s| s as u32);
    let mut slots = player.inventory_slots(host).unwrap_or_default();
    slots.retain(|(slot, stack)| *slot < 36 && resolve_item_id(host, stack.item()).as_deref() == Some(ID));
    slots.sort_by_key(|(slot, _)| (Some(*slot) != chosen, *slot));
    let Some((slot, stack)) = slots.into_iter().next() else { return false };
    wear(host, level, player, slot, &stack)
}

fn wear(host: &mut dyn ServerHost, level: LevelRef, player: PlayerRef, slot: u32, stack: &ItemStack) -> bool {
    let Ok(left) = stack.hurt_and_break(host, level, 1, Some(player)) else { return false };
    player.set_inventory_slot(host, slot, left).is_ok()
}

/// Where `SuperGlueEntity.spawnParticles` puts its particles: every half block along the edges.
fn edge_points(volume: Volume) -> Vec<[f64; 3]> {
    let [low, high] = volume.corners();
    let size: [i32; 3] = std::array::from_fn(|i| high[i] - low[i] + 1);
    let mut points = Vec::new();
    for axis in 0..3 {
        for step in 0..=size[axis] * 2 {
            for corner in 0..4 {
                let mut at = low.map(f64::from);
                at[axis] += f64::from(step) / 2.0;
                for (bit, other) in [(1, (axis + 1) % 3), (2, (axis + 2) % 3)] {
                    if corner & bit != 0 {
                        at[other] += f64::from(size[other]);
                    }
                }
                points.push(at);
            }
        }
    }
    points
}

fn spawn_particles(host: &mut dyn ServerHost, level: LevelRef, volume: Volume) {
    let Some(slime) = state().lock().ok().and_then(|st| st.glue.slime) else { return };
    let options = ParticleOptions::simple(slime);
    for some in edge_points(volume).chunks(1024) {
        let _ = level.send_particles_at(host, &options, None, some, [0.0; 3], 0.0, 1);
    }
}

/// `SuperGlueHandler.glueListensForBlockPlacement`. True to refuse the block.
pub fn block_placed(host: &mut dyn ServerHost, event: &EntityPlaceEvent) -> bool {
    let Some(placer) = event.placer else { return false };
    let Some(level) = crate::current_level(host) else { return false };
    if placer.level(host) != Some(level) {
        return false;
    }
    let pos = [event.pos.x, event.pos.y, event.pos.z];
    let boxes = state().lock().map(|st| st.storage.glue.clone()).unwrap_or_default();
    let glued: Vec<(Pos, Dir)> = {
        let view = View::new(&*host, level, &boxes);
        let beside = |side: &Dir| boxes.iter().any(|v| v.glues(pos, *side)) && view.moves(add(pos, side.vector()));
        Dir::ALL.into_iter().filter(beside).map(|side| (pos, side)).collect()
    };
    if let Ok(mut st) = state().lock() {
        st.glue.effects.extend(glued);
    }
    let Some(player) = host.players().server_players().into_iter().find(|p| p.entity() == placer) else { return false };
    let slots = player.inventory_slots(host).unwrap_or_default();
    let is = |host: &dyn Host, slot: u32, id: &str| {
        let stack = slots.iter().find(|(s, _)| *s == slot).map(|(_, stack)| stack);
        stack.is_some_and(|s| resolve_item_id(host, s.item()).as_deref() == Some(id))
    };
    let main = player.selected_slot(host).map_or(0, |s| s as u32);
    if !is(host, OFF_HAND, ID) || is(host, main, "create:wrench") {
        return false;
    }
    let Some(hit) = clicked(host, level, player, pos) else { return false };
    match offhand_placement(&View::new(&*host, level, &boxes), pos, Some(hit)) {
        OffhandPlacement::Unchanged => false,
        OffhandPlacement::CancelPlacement => true,
        OffhandPlacement::Apply(volume) => {
            if let Ok(mut st) = state().lock() {
                st.storage.glue.push(volume);
                st.glue.effects.push(hit);
            }
            if !player.is_creative(host).unwrap_or(false)
                && let Some((_, stack)) = slots.iter().find(|(s, _)| *s == OFF_HAND)
            {
                wear(host, level, player, OFF_HAND, stack);
            }
            false
        }
    }
}

/// The block and side the player looks at, as if there were nothing at `pos` yet.
fn clicked(host: &dyn Host, level: LevelRef, player: PlayerRef, pos: Pos) -> Option<(Pos, Dir)> {
    let entity = player.entity();
    let (eye, ahead) = (entity.eye_position(host)?, look(entity.rotation(host)?));
    let end: [f64; 3] = std::array::from_fn(|i| eye[i] + ahead[i] * reach(host, player));
    let clip = |from| level.clip(host, from, end, ClipBlock::Outline, ClipFluid::None).filter(|h| !h.miss);
    let mut hit = clip(eye)?;
    if hit.block == pos {
        // On to where the ray leaves the replaced block.
        let leave = (0..3)
            .filter(|&i| ahead[i].abs() > 1e-7)
            .map(|i| (f64::from(pos[i]) + if ahead[i] > 0.0 { 1.0 } else { 0.0 } - eye[i]) / ahead[i])
            .fold(f64::INFINITY, f64::min);
        hit = clip(std::array::from_fn(|i| eye[i] + ahead[i] * (leave - 1e-4)))?;
        if hit.block == pos {
            hit = clip(std::array::from_fn(|i| eye[i] + ahead[i] * (leave + 1e-4)))?;
        }
    }
    Some((hit.block, crate::deployer_hooks::dir_of(hit.face)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_ray_enters_a_box_from_outside_only() {
        let volume = Volume::span([0, 0, 0], [1, 0, 0]);
        let at = enters(volume, [-2.0, 0.5, 0.5], [3.0, 0.5, 0.5]).unwrap();
        assert!((at[0]).abs() < 1e-9);
        assert!(enters(volume, [0.5, 0.5, 0.5], [3.0, 0.5, 0.5]).is_none());
        assert!(enters(volume, [-2.0, 1.5, 0.5], [3.0, 1.5, 0.5]).is_none());
        assert!(enters(volume, [-2.0, 0.5, 0.5], [-1.0, 0.5, 0.5]).is_none());
    }

    #[test]
    fn outlines_follow_the_shape() {
        let volume = Volume::span([0, 0, 0], [1, 0, 0]);
        assert_eq!(box_faces(volume).count(), 10);
        assert_eq!(edge_points(volume).len(), 4 * (5 + 3 + 3));
        let cluster = HashSet::from([[0, 0, 0], [1, 0, 0]]);
        assert_eq!(cluster_faces(&cluster).count(), 10);
        // Four long edges of two blocks and the four at each end.
        assert_eq!(cluster_edges(&cluster).len(), 16);
        assert_eq!(cluster_edges(&HashSet::from([[0; 3]])).len(), 12);
    }

    #[test]
    fn looking_along_the_axes() {
        let south = look([0.0, 0.0]);
        assert!((south[2] - 1.0).abs() < 1e-9 && south[0].abs() < 1e-9);
        assert!((look([90.0, 0.0])[0] + 1.0).abs() < 1e-9);
        assert!((look([0.0, 90.0])[1] + 1.0).abs() < 1e-9);
        
    }
}
