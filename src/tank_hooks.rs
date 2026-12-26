//! Horizon side of Fluid Tanks: buckets, the wrench, filling a whole layer, comparators, the block
//! states and the fluid behind the windows.
use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::{
    AnalogOutputEvent, BlockPart, BlockUpdateFlags, ClientHost, HasAnalogOutputEvent, HookId, LevelHost, LevelRef,
    LightCoords, ModelInstance, ModelRef, NeighbourUpdate, Overlay, ServerHost, SoundSource, WorldDrawContext,
};

use crate::dims::{self, PerLevel};
use crate::basin_hooks::{can_be_filled, emptied, filled};
use crate::belt_hooks::block_string;
use crate::engine::fluid_tank::Pos;
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::recipes::HeldItem;
use crate::tanks::{self, CREATIVE_ID, ID, Look, Tanks};
use crate::tunnels::add;
use crate::{CreateState, consume_held_in_survival, is_replaceable_state, state};

/// What comparators read, apart from the mod's state: they ask while it may be in use.
static SIGNALS: PerLevel<Option<HashMap<Pos, u8>>> = PerLevel::new([const { Mutex::new(None) }; crate::dims::SLOTS]);

pub fn forget_world() {
    if let Ok(mut signals) = SIGNALS.here().lock() {
        *signals = None;
    }
}

/// Notes what a comparator reads there. Returns whether that changed.
pub fn set_signal(pos: Pos, signal: u8) -> bool {
    let mut signals = SIGNALS.lock();
    signals.get_or_insert_default().insert(pos, signal).unwrap_or(0) != signal
}

pub fn wake_comparators(host: &mut dyn ServerHost, level: LevelRef, at: &[Pos]) {
    for &pos in at {
        if let Some(state) = level.block_state(host, pos) {
            let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::OutputSignal);
        }
    }
}

/// The comparator signal of tanks, Spouts and Item Drains.
pub struct TankPart;

impl BlockPart for TankPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::HasAnalogOutput), Some(HookId::AnalogOutput)]
    }

    fn has_analog_output(&self, _level: &dyn LevelHost, event: &mut HasAnalogOutputEvent) {
        event.output = true;
    }

    fn analog_output(&self, _level: &dyn LevelHost, event: &mut AnalogOutputEvent) {
        let _in = dims::enter(event.dimension);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let signal = SIGNALS.here().lock().ok().and_then(|s| s.as_ref()?.get(&pos).copied());
        event.output = signal.unwrap_or(0).into();
    }
}

// ---------------------------------------------------------------------------------------------
// The server tick
// ---------------------------------------------------------------------------------------------

/// A tank just clicked onto another one.
pub struct Placing {
    pub player: u128,
    pub on: Pos,
    pub face: Dir,
}

struct Layer {
    player: u128,
    blocks: Vec<Pos>,
    creative: bool,
}

#[derive(Default)]
pub struct TankWrites {
    looks: Vec<(Pos, Look)>,
    comparators: Vec<Pos>,
    layers: Vec<Layer>,
}

pub fn tick(st: &mut CreateState, writes: &mut TankWrites) {
    // Before the new block joins, as `FluidTankItem` looks at the tank it was placed on.
    for placing in std::mem::take(&mut st.placing_tanks) {
        writes.layers.extend(layer(&st.storage.tanks, &placing));
    }
    let tanks = &mut st.storage.tanks;
    tanks.tick();
    let restate = std::mem::take(&mut tanks.restate);
    let touched = std::mem::take(&mut tanks.touched);
    writes.looks.extend(restate.iter().filter_map(|&pos| Some((pos, tanks.look(pos)?))));
    if restate.is_empty() && touched.is_empty() {
        return;
    }
    let Ok(mut signals) = SIGNALS.here().lock() else { return };
    let signals = signals.get_or_insert_default();
    let mut set = |pos: Pos, signal: u8| {
        if signals.insert(pos, signal).unwrap_or(0) != signal {
            writes.comparators.push(pos);
        }
    };
    for pos in restate {
        if tanks.get(pos).is_some() {
            set(pos, tanks.signal(pos));
        }
    }
    for tank in touched.into_iter().filter_map(|pos| tanks.shape(pos)) {
        let signal = tanks.signal(tank.root);
        tank.parts().for_each(|pos| set(pos, signal));
    }
}

/// `FluidTankItem.tryMultiPlace`: a tank set on top of or under a wide one brings its whole layer.
fn layer(tanks: &Tanks, placing: &Placing) -> Option<Layer> {
    let tank = tanks.shape(placing.on)?;
    let placed = add(placing.on, placing.face.vector());
    if tank.width() == 1 || placing.face.axis() != Axis::Y || tanks.get(placed).is_none() {
        return None;
    }
    let mut start = tank.root;
    start[1] += if placing.face == Dir::Up { tank.height() } else { -1 };
    if start[1] != placed[1] {
        return None;
    }
    let wide = 0..tank.width();
    Some(Layer {
        player: placing.player,
        blocks: wide
            .clone()
            .flat_map(|x| wide.clone().map(move |z| [start[0] + x, start[1], start[2] + z]))
            .collect(),
        creative: tanks.get(placing.on)?.creative,
    })
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: TankWrites) {
    for layer in writes.layers {
        fill_layer(host, level, &layer);
    }
    let flags = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::KNOWN_SHAPE;
    for (pos, look) in writes.looks {
        let wanted = look.state_string();
        let differs = |s: &String| tanks::kind(s) == Some(look.creative) && *s != wanted;
        if block_string(host, level, pos).filter(differs).is_some()
            && let Some(state) = host.block_state_id(&wanted)
        {
            let _ = level.set_block(host, pos, state, flags);
        }
    }
    wake_comparators(host, level, &writes.comparators);
}

fn fill_layer(host: &mut dyn ServerHost, level: LevelRef, layer: &Layer) {
    let id = if layer.creative { CREATIVE_ID } else { ID };
    let mut free = Vec::new();
    for &pos in &layer.blocks {
        match block_string(host, level, pos) {
            Some(s) if tanks::kind(&s).is_some() => {}
            Some(s) if is_replaceable_state(&s) => free.push(pos),
            _ => return,
        }
    }
    let Some(player) = host.player(layer.player) else { return };
    let creative = player.is_creative(host).unwrap_or(false);
    let slots = player.inventory_slots(host).unwrap_or_default();
    let hand = player.selected_slot(host).map(|s| s as u32);
    let held = [hand, Some(40)].into_iter().flatten().find_map(|hand| {
        let (_, stack) = slots.iter().find(|(slot, _)| *slot == hand)?;
        (crate::resolve_item_id(host, stack.item()).as_deref() == Some(id)).then(|| stack.count())
    });
    if !creative && held.unwrap_or(0) < free.len() as _ {
        return;
    }
    let Some(state) = host.block_state_id(id) else { return };
    for pos in free {
        let low = pos.map(f64::from);
        let blocked = level
            .entities_in(host, low.map(|v| v + 0.001), low.map(|v| v + 0.999))
            .unwrap_or_default()
            .into_iter()
            .any(|e| host.item_entity(e).is_none());
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        if blocked || !level.set_block(host, pos, state, flags).unwrap_or(false) {
            continue;
        }
        consume_held_in_survival(host, layer.player, id);
        // `SILENCED_METAL`, as `BlockItem.place` plays it.
        let _ = level.play_sound(host, "minecraft:block.metal.place", low.map(|v| v + 0.5), SoundSource::Blocks, 0.55, 1.2);
    }
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TankClick {
    Windows,
    Dismantle,
    /// Something that holds a fluid or can be filled, whether or not that works out.
    Fluid,
}

/// Only players in creative mode reach into a plain tank; anyone can use a creative one.
pub fn classify(state: &str, held: Option<&str>, sneaking: bool, creative_player: bool) -> Option<TankClick> {
    let creative_tank = tanks::kind(state)?;
    match held? {
        "create:wrench" if sneaking => Some(TankClick::Dismantle),
        "create:wrench" => Some(TankClick::Windows),
        _ if sneaking || !(creative_player || creative_tank) => None,
        item => (emptied(item).is_some() || can_be_filled(item)).then_some(TankClick::Fluid),
    }
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128, held: Option<&str>, click: TankClick) {
    match (click, held) {
        (TankClick::Dismantle, _) => crate::funnel_hooks::dismantle(host, level, pos, player),
        (TankClick::Windows, _) => {
            if let Ok(mut st) = state().lock() {
                crate::adopt_block(&*host, level, &mut st, pos);
                st.storage.tanks.toggle_windows(pos);
            }
        }
        (TankClick::Fluid, Some(item)) => use_item(host, level, pos, player, item),
        _ => {}
    }
}

/// `FluidTankBlock.useItemOn`
fn use_item(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128, item: &str) {
    let creative_player = host.player(player).is_some_and(|p| p.is_creative(host).unwrap_or(false));
    let mut give = None;
    let (sound, pitch, keep) = {
        let Ok(mut st) = state().lock() else { return };
        let st = &mut *st;
        crate::adopt_block(&*host, level, st, pos);
        let tanks = &mut st.storage.tanks;
        let Some(creative_tank) = tanks.tank(pos).map(|(_, t)| t.creative) else { return };
        let there = tanks.fluid(pos).map(|(id, amount)| (id.to_owned(), amount));
        let sound;
        if let Some(e) = emptied(item).filter(|e| tanks.fill(pos, e.2, e.3, true) == e.3) {
            tanks.fill(pos, e.2, e.3, false);
            if creative_tank {
                tanks.set_contained(pos, Some(e.2));
            } else {
                give = Some(e.1);
            }
            sound = if e.2 == "minecraft:lava" { "minecraft:item.bucket.empty_lava" } else { "minecraft:item.bucket.empty" };
        } else if let Some((fluid, (result, amount))) =
            there.and_then(|(id, there)| Some((id.clone(), filled(item, &id).filter(|r| r.1 <= there)?)))
        {
            tanks.drain(pos, amount, false);
            if creative_tank {
                tanks.set_contained(pos, None);
            }
            give = Some(result);
            sound = if fluid == "minecraft:lava" { "minecraft:item.bucket.fill_lava" } else { "minecraft:item.bucket.fill" };
        } else {
            return;
        }
        tanks.show_now(pos);
        let amount = tanks.fluid(pos).map_or(0, |f| f.1) as f32;
        let random = crate::fan_hooks::unit(&mut st.belt_random);
        let pitch = (1.0 - amount / 128_000.0).clamp(0.0, 1.0) / 1.5 + 0.5 + (random - 0.5) / 4.0;
        (sound, pitch, creative_tank)
    };
    let at = pos.map(|v| f64::from(v) + 0.5);
    let _ = level.play_sound(host, sound, at, SoundSource::Blocks, 0.5, pitch);
    if creative_player {
        return;
    }
    if !keep {
        consume_held_in_survival(host, player, item);
    }
    let left = crate::give_items(host, player, give.map(|id| HeldItem::new(id, 1)));
    if let Ok(mut st) = state().lock() {
        st.dropped_items.extend(left.into_iter().map(|h| (pos, h)));
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// The fluids there are tiles for, and their tint.
pub const TILES: [(&str, &str, u32); 6] = [
    ("minecraft:water", "water", 0xD43F_76E4),
    ("minecraft:lava", "lava", 0xFFFF_FFFF),
    ("create:chocolate", "chocolate", 0xFFFF_FFFF),
    ("create:honey", "honey", 0xE8FF_FFFF),
    ("create:tea", "tea", 0xFFFF_FFFF),
    ("minecraft:milk", "milk", 0xFFFF_FFFF),
];

/// The models of one fluid: its surface, then a side of 1 to 16 pixels.
pub fn tile_ids(name: &str) -> impl Iterator<Item = String> + '_ {
    (0..=16).map(move |n| match n {
        0 => format!("create:block/fluid_tile/{name}_top"),
        n => format!("create:block/fluid_tile/{name}_{n}"),
    })
}

pub type Tiles = Vec<Vec<Option<ModelRef>>>;

/// `FluidRenderer.renderFluidBox`: a box of fluid from `low` to `high`, a tile per block, its sides
/// hanging down from the surface.
pub fn tiles(low: [f32; 3], high: [f32; 3], mut out: impl FnMut(usize, [f32; 12])) {
    let cells = |low: f32, high: f32| {
        (low.floor() as i32..high.ceil() as i32)
            .map(move |c| (low.max(c as f32), high.min(c as f32 + 1.0)))
            .filter(|(a, b)| b - a > 1e-4)
    };
    for (x0, x1) in cells(low[0], high[0]) {
        for (z0, z1) in cells(low[2], high[2]) {
            out(0, [x1 - x0, 0.0, 0.0, x0, 0.0, 1.0, 0.0, high[1], 0.0, 0.0, z1 - z0, z0]);
        }
    }
    for (down0, down1) in cells(0.0, high[1] - low[1]) {
        let tall = down1 - down0;
        let pixels = (tall * 16.0).ceil().clamp(1.0, 16.0);
        let (y, sy) = (high[1] - down1, tall * 16.0 / pixels);
        let tile = pixels as usize;
        for (x0, x1) in cells(low[0], high[0]) {
            let w = x1 - x0;
            out(tile, [w, 0.0, 0.0, x0, 0.0, sy, 0.0, y, 0.0, 0.0, 1.0, low[2]]);
            out(tile, [-w, 0.0, 0.0, x1, 0.0, sy, 0.0, y, 0.0, 0.0, -1.0, high[2]]);
        }
        for (z0, z1) in cells(low[2], high[2]) {
            let w = z1 - z0;
            out(tile, [0.0, 0.0, -1.0, high[0], 0.0, sy, 0.0, y, w, 0.0, 0.0, z0]);
            out(tile, [0.0, 0.0, 1.0, low[0], 0.0, sy, 0.0, y, -w, 0.0, 0.0, z1]);
        }
    }
}

/// `FluidTankRenderer`
pub fn draw(host: &dyn ClientHost, models: &Tiles, tanks: &Tanks, partial: f32, draw: &mut dyn WorldDrawContext) {
    let level = host.client_session().client_level();
    let mut batches: Vec<Vec<Vec<ModelInstance>>> = vec![vec![Vec::new(); 17]; TILES.len()];
    for (pos, tank) in tanks.controllers().filter(|(_, t)| t.window) {
        let Some((id, _)) = &tank.fluid else { continue };
        let Some(bounds) = tanks.shape(pos).and_then(|s| s.liquid_bounds(tank.level.at(partial))) else { continue };
        let fluid = TILES.iter().position(|t| t.0 == id).unwrap_or(0);
        let light = if id == "minecraft:lava" {
            LightCoords::FULL_BRIGHT
        } else {
            crate::render::sample_light(host, level, pos)
        };
        let [x0, y0, z0, x1, y1, z1] = bounds;
        tiles([x0, y0, z0], [x1, y1, z1], |tile, transform| {
            let at = pos.map(f64::from);
            batches[fluid][tile].push(ModelInstance::new(at, transform, TILES[fluid].2, light, Overlay::NONE));
        });
    }
    for (models, batches) in models.iter().zip(&batches) {
        for (model, batch) in models.iter().zip(batches) {
            if let Some(model) = model.filter(|_| !batch.is_empty()) {
                let _ = draw.draw_model_instances(model, batch);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survival_players_only_reach_into_creative_tanks() {
        let bucket = Some("minecraft:water_bucket");
        assert_eq!(classify("create:fluid_tank[top=true]", bucket, false, false), None);
        assert_eq!(classify("create:fluid_tank[top=true]", bucket, false, true), Some(TankClick::Fluid));
        assert_eq!(classify("create:creative_fluid_tank[top=true]", bucket, false, false), Some(TankClick::Fluid));
        assert_eq!(classify("create:fluid_tank", Some("create:wrench"), true, false), Some(TankClick::Dismantle));
        assert_eq!(classify("create:item_vault", bucket, false, true), None);
    }

    #[test]
    fn a_wide_tank_brings_its_layer_on_top_and_below() {
        let mut t = Tanks::default();
        for [x, z] in [[0, 0], [0, 1], [1, 0], [1, 1]] {
            t.set_state([x, 5, z], Some(false));
        }
        t.tick();
        t.set_state([1, 6, 0], Some(false));
        t.set_state([2, 5, 0], Some(false));
        let placing = |on, face| Placing { player: 0, on, face };
        let above = layer(&t, &placing([1, 5, 0], Dir::Up)).unwrap();
        assert_eq!(above.blocks, vec![[0, 6, 0], [0, 6, 1], [1, 6, 0], [1, 6, 1]]);
        assert!(layer(&t, &placing([1, 5, 0], Dir::East)).is_none());
    }

    #[test]
    fn tiles_cover_the_box_and_hang_from_the_surface() {
        let mut all = Vec::new();
        tiles([0.1, 0.25, 0.1], [2.9, 1.75, 2.9], |tile, t| all.push((tile, t)));
        assert_eq!(all.iter().filter(|(tile, _)| *tile == 0).count(), 9);
        // Four sides, three wide, one whole and one half tile high.
        assert_eq!(all.iter().filter(|(tile, _)| *tile == 16).count(), 12);
        assert_eq!(all.iter().filter(|(tile, _)| *tile == 8).count(), 12);
        assert!(all.iter().filter(|(t, _)| *t == 8).all(|(_, t)| (t[7] - 0.25).abs() < 1e-5));
        // None is mirrored.
        for (_, t) in all {
            let det = t[0] * (t[5] * t[10] - t[6] * t[9]) - t[1] * (t[4] * t[10] - t[6] * t[8])
                + t[2] * (t[4] * t[9] - t[5] * t[8]);
            assert!(det > 0.0);
        }
    }
}
