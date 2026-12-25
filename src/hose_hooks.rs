//! Horizon side of the Hose Pulley: what its hose sees and changes in the world, how it is placed,
//! and its looks.
use std::collections::HashMap;

use mod_api::{
    BlockShapeKind, BlockState, BlockUpdateFlags, ClientHost, EnvironmentValue, HostBlockStates, LevelRef, ModelInstance,
    ModelRef, Overlay, ServerHost, SoundSource, WorldDrawContext,
};

use crate::CreateState;
use crate::belt_hooks::block_string;
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::hoses::{Cell, Hose, ID, Liquid, Pos, Waters};
use crate::pipes::world_fluid;
use crate::tunnels::add;

/// The side its shaft is on: `HosePulleyBlock.hasShaftTowards`.
pub fn shaft_side(facing: Dir) -> Dir {
    facing.clockwise(Axis::Y)
}

/// `HosePulleyBlock.hasPipeTowards`
pub fn has_pipe(state: &str, side: Dir) -> bool {
    let facing = Dir::ALL.into_iter().find(|d| state.contains(&format!("facing={}", d.name())));
    state.split('[').next() == Some(ID) && facing.is_some_and(|f| shaft_side(f).opposite() == side)
}

/// `getStateForPlacement`: its shaft towards another one, or its other side towards pipes.
pub fn placement(horizontal: Dir, shafts: [bool; 6], pipes: impl Fn(Dir) -> bool) -> Dir {
    let only = |there: &dyn Fn(Dir) -> bool| {
        let mut found: Option<Dir> = None;
        for side in [Dir::North, Dir::East, Dir::South, Dir::West].into_iter().filter(|&d| there(d)) {
            if found.is_some_and(|f| f.axis() != side.axis()) {
                return None;
            }
            found = Some(side);
        }
        found
    };
    let shaft = only(&|d| shafts[d as usize]).or_else(|| only(&pipes).map(Dir::opposite));
    shaft.map_or(horizontal.opposite(), |s| s.clockwise(Axis::Y).opposite())
}

enum Change {
    Empty,
    Flood(Liquid),
}

#[derive(Default)]
pub struct HoseWrites {
    changes: Vec<(Pos, Change)>,
    /// How the changed blocks look to the rest of this tick.
    changed: HashMap<Pos, Cell>,
    seen: HashMap<BlockState, Cell>,
    effects: Vec<(Pos, Liquid, bool)>,
    fizzes: Vec<Pos>,
    wakes: Vec<(Pos, Pos)>,
}

pub struct World<'a> {
    pub host: &'a dyn ServerHost,
    pub level: LevelRef,
    pub writes: &'a mut HoseWrites,
}

impl World<'_> {
    fn read(&self, state: BlockState, pos: Pos) -> Cell {
        let Some(text) = self.host.block_state_string(state) else { return Cell::default() };
        let id = text.split('[').next().unwrap_or_default();
        let boxes = self.level.block_shape(self.host, state, pos, BlockShapeKind::Collision).unwrap_or_default();
        let liquid = matches!(id, "minecraft:water" | "minecraft:lava");
        let loggable = text.contains("waterlogged=");
        let fluid = world_fluid(&text);
        Cell {
            fluid: fluid.and_then(|f| Liquid::of(f.0)),
            flowing: fluid.is_some_and(|f| !f.1),
            liquid,
            loggable,
            plant: fluid.is_some() && !liquid && !loggable && boxes.is_empty(),
            replaceable: self.host.block_states().replaceable(state).unwrap_or(false),
            floodable: floodable(id, &boxes),
        }
    }
}

/// `canBeReplacedByFluid`, with `BlockState.blocksMotion` from the collision boxes as the game
/// works it out.
fn floodable(id: &str, boxes: &[[f64; 6]]) -> bool {
    let name = id.split_once(':').map_or(id, |n| n.1);
    if name.ends_with("_door")
        || name.ends_with("_sign")
        || matches!(
            name,
            "ladder" | "sugar_cane" | "bubble_column" | "nether_portal" | "end_portal" | "end_gateway" | "structure_void"
        )
    {
        return false;
    }
    if matches!(name, "cobweb" | "bamboo_sapling" | "snow") {
        return true;
    }
    if name.ends_with("_pressure_plate") || name.ends_with("_banner") {
        return false;
    }
    if boxes.is_empty() {
        return true;
    }
    let size = |i: usize| {
        let low = boxes.iter().map(|b| b[i]).fold(f64::INFINITY, f64::min);
        let high = boxes.iter().map(|b| b[i + 3]).fold(f64::NEG_INFINITY, f64::max);
        high - low
    };
    (size(0) + size(1) + size(2)) / 3.0 < 0.729_166_666_666_666_6 && size(1) < 1.0
}

impl Waters for World<'_> {
    fn cell(&mut self, pos: Pos) -> Option<Cell> {
        if let Some(cell) = self.writes.changed.get(&pos) {
            return Some(*cell);
        }
        let state = self.level.block_state(self.host, pos)?;
        if let Some(cell) = self.writes.seen.get(&state) {
            return Some(*cell);
        }
        let cell = self.read(state, pos);
        self.writes.seen.insert(state, cell);
        Some(cell)
    }

    fn empty(&mut self, pos: Pos, _: bool) {
        let old = self.cell(pos).unwrap_or_default();
        let air = Cell { replaceable: true, floodable: true, ..Cell::default() };
        self.writes.changed.insert(pos, if old.loggable { Cell { fluid: None, ..old } } else { air });
        self.writes.changes.push((pos, Change::Empty));
    }

    fn flood(&mut self, pos: Pos, fluid: Liquid) {
        let old = self.cell(pos).unwrap_or_default();
        let source = Cell { liquid: true, replaceable: true, floodable: true, ..Cell::default() };
        let new = Cell { fluid: Some(fluid), ..if old.loggable { old } else { source } };
        self.writes.changed.insert(pos, new);
        self.writes.changes.push((pos, Change::Flood(fluid)));
    }

    fn effect(&mut self, pos: Pos, fluid: Liquid, picked_up: bool) {
        self.writes.effects.push((pos, fluid, picked_up));
    }

    fn fizz(&mut self, pos: Pos) {
        self.writes.fizzes.push(pos);
    }

    fn wake(&mut self, low: Pos, high: Pos) {
        self.writes.wakes.push((low, high));
    }

    fn ultra_warm(&self) -> bool {
        let value = self.level.environment_value(self.host, "minecraft:gameplay/water_evaporates", [0.0, 64.0, 0.0]);
        matches!(value, Some(EnvironmentValue::Bool(true)))
    }
}

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, there: bool) {
    if there {
        st.storage.hoses.entry(pos).or_default();
    } else if let Some(hose) = st.storage.hoses.remove(&pos) {
        // `destroy`: the fluid it worked on flows again.
        let areas = [hose.drainer.area, hose.filler.area].into_iter().flatten();
        st.hose_wakes.extend(areas.map(|(low, high)| (low.map(|v| v - 1), high.map(|v| v + 1))));
    }
}

pub fn tick(host: &dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut HoseWrites) {
    writes.wakes.append(&mut st.hose_wakes);
    let mut world = World { host, level, writes };
    for (&pos, hose) in &mut st.storage.hoses {
        if level.block_state(host, pos).is_none() {
            continue;
        }
        let rpm = st.kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm);
        hose.tick(&mut world, pos, rpm);
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: HoseWrites) {
    // `2 | 16`: nothing around it may move until the hose is done.
    let quiet = BlockUpdateFlags::CLIENTS | BlockUpdateFlags::KNOWN_SHAPE;
    for (pos, change) in writes.changes {
        let Some(old) = block_string(host, level, pos) else { continue };
        let new = match change {
            Change::Empty if old.contains("waterlogged=true") => old.replace("waterlogged=true", "waterlogged=false"),
            Change::Empty => "minecraft:air".to_owned(),
            Change::Flood(Liquid::Water) if old.contains("waterlogged=") => {
                old.replace("waterlogged=false", "waterlogged=true").replace("lit=true", "lit=false")
            }
            Change::Flood(fluid) => {
                for stack in level.block_drops(host, pos, None, None).ok().flatten().unwrap_or_default() {
                    let at = pos.map(|v| f64::from(v) + 0.5);
                    let _ = level.spawn_item(host, at[0], at[1], at[2], stack, 10);
                }
                format!("{}[level=0]", fluid.id())
            }
        };
        let Some(new) = host.block_state_id(&new) else { continue };
        // A new source waits too: Create clears the flow it would schedule.
        let _ = level.set_block(host, pos, new, quiet | BlockUpdateFlags::SKIP_ON_PLACE);
        if matches!(change, Change::Flood(_)) {
            continue;
        }
        let above = add(pos, [0, 1, 0]);
        let Some(state) = level.block_state(host, above) else { continue };
        let dry = host.block_state_string(state).is_some_and(|s| world_fluid(&s).is_none());
        if dry && level.can_survive(host, above, state) == Ok(false) {
            if let Some(air) = host.block_state_id("minecraft:air") {
                let _ = level.set_block(host, above, air, quiet);
            }
        }
    }
    let mut due = Vec::new();
    for (low, high) in writes.wakes {
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for z in low[2]..=high[2] {
                    let state = level.block_state(host, [x, y, z]);
                    let text = state.and_then(|s| host.block_state_string(s));
                    if text.is_some_and(|t| world_fluid(&t).is_some()) {
                        due.push([x, y, z]);
                    }
                }
            }
        }
    }
    let mut now = Vec::new();
    let mut fizzes = Vec::new();
    if let Ok(mut st) = crate::state().lock() {
        let st = &mut *st;
        let time = st.tick_counter;
        for pos in due {
            let wait = u64::from(st.belt_random.next(5));
            st.fluid_ticks.push((time + wait, pos));
        }
        st.fluid_ticks.retain(|&(when, pos)| {
            if when <= time {
                now.push(pos);
            }
            when > time
        });
        for pos in writes.fizzes {
            let mut unit = || crate::fan_hooks::unit(&mut st.belt_random);
            fizzes.push((pos, 2.6 + (unit() - unit()) * 0.8));
        }
        for &(pos, fluid, _) in &writes.effects {
            // `FluidFX.splash`
            for _ in 0..20 {
                let v = [0; 3].map(|_| (f64::from(crate::fan_hooks::unit(&mut st.belt_random)) - 0.5) * 0.5);
                let at = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + v[i]);
                st.fluid_drops.push((fluid.id().to_owned(), at, v));
            }
        }
    }
    for pos in now {
        level.fluid_tick(host, pos);
    }
    for (pos, fluid, picked_up) in writes.effects {
        let sound = match (picked_up, fluid) {
            (true, Liquid::Water) => "minecraft:item.bucket.fill",
            (true, Liquid::Lava) => "minecraft:item.bucket.fill_lava",
            (false, Liquid::Water) => "minecraft:item.bucket.empty",
            (false, Liquid::Lava) => "minecraft:item.bucket.empty_lava",
        };
        let _ = level.play_sound(host, sound, pos.map(|v| f64::from(v) + 0.5), SoundSource::Blocks, 0.3, 1.0);
    }
    for (pos, pitch) in fizzes {
        let at = pos.map(f64::from);
        let _ = level.play_sound(host, "minecraft:block.fire.extinguish", at, SoundSource::Blocks, 0.5, pitch);
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// Steps of the coil's texture in one turn of it; `scripts/import_create_assets.py --hose` writes
/// one model for each.
const COIL_FRAMES: usize = 32;
const PARTS: [&str; 4] = ["rope", "rope_half", "pulley_magnet", "rope_half_magnet"];

#[derive(Clone, Debug, Default)]
pub struct HoseModels {
    parts: Vec<Option<ModelRef>>,
    coil: Vec<Option<ModelRef>>,
}

pub fn model_ids() -> Vec<String> {
    let parts = PARTS.iter().map(|p| format!("create:block/hose_pulley/{p}"));
    parts.chain((0..COIL_FRAMES).map(|f| format!("create:block/hose_pulley/coil_scroll/{f}"))).collect()
}

impl HoseModels {
    pub fn resolve(get: impl Fn(&str) -> Option<ModelRef>) -> Self {
        let mut all = model_ids().into_iter().map(|id| get(&id));
        Self { parts: all.by_ref().take(PARTS.len()).collect(), coil: all.collect() }
    }
}

/// `AbstractPulleyVisual.animate`: how far down each part hangs, as its index in `PARTS`.
fn hanging(offset: f32) -> Vec<(usize, f32)> {
    let mut parts = vec![(if offset > 0.25 { 2 } else { 3 }, offset)];
    let f = offset % 1.0;
    if offset > 0.75 && !(0.25..=0.75).contains(&f) {
        parts.push((1, if f > 0.75 { f - 1.0 } else { f }));
    }
    let ropes = (offset - 1.25).ceil().max(0.0) as i32;
    parts.extend((0..ropes).map(|i| (0, offset - i as f32 - 1.0)));
    parts
}

fn coil_frame(offset: f32) -> usize {
    ((-offset).rem_euclid(1.0) * COIL_FRAMES as f32) as usize % COIL_FRAMES
}

pub fn draw(
    host: &dyn ClientHost,
    models: &HoseModels,
    hoses: &HashMap<Pos, Hose>,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    let level = host.client_session().client_level();
    let mut parts = vec![Vec::new(); PARTS.len()];
    let mut coils = vec![Vec::new(); COIL_FRAMES];
    for (&pos, hose) in hoses {
        let state = level.and_then(|l| l.block_state(host, pos)).and_then(|s| host.block_state_string(s));
        let Some(state) = state.filter(|s| s.starts_with(ID)) else { continue };
        let copy = |transform, light| ModelInstance::new(pos.map(f64::from), transform, 0xFFFF_FFFF, light, Overlay::NONE);
        let offset = hose.shown(partial);
        // Turned from south to the shaft's positive end.
        let coil = if has_pipe(&state, Dir::East) || has_pipe(&state, Dir::West) {
            [0.0, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0]
        } else {
            [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0]
        };
        coils[coil_frame(offset)].push(copy(coil, crate::render::sample_light(host, level, pos)));
        for (part, down) in hanging(offset) {
            let at = [pos[0], pos[1] - down.max(0.0) as i32, pos[2]];
            let transform = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, -down, 0.0, 0.0, 1.0, 0.0];
            parts[part].push(copy(transform, crate::render::sample_light(host, level, at)));
        }
    }
    for (model, copies) in models.parts.iter().zip(&parts).chain(models.coil.iter().zip(&coils)) {
        if let Some(model) = model.filter(|_| !copies.is_empty()) {
            let _ = draw.draw_model_instances(model, copies);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shaft_and_pipe_are_on_opposite_sides() {
        assert_eq!(shaft_side(Dir::North), Dir::East);
        assert!(has_pipe("create:hose_pulley[facing=north]", Dir::West));
        assert!(!has_pipe("create:hose_pulley[facing=north]", Dir::East));
        assert!(!has_pipe("create:deployer[facing=north]", Dir::West));
    }

    #[test]
    fn it_is_placed_towards_a_shaft_then_towards_pipes() {
        let mut shafts = [false; 6];
        assert_eq!(placement(Dir::North, shafts, |_| false), Dir::South);
        let west = placement(Dir::North, shafts, |d| d == Dir::West);
        assert_eq!(shaft_side(west), Dir::East);
        shafts[Dir::South as usize] = true;
        assert_eq!(shaft_side(placement(Dir::North, shafts, |d| d == Dir::West)), Dir::South);
        // Shafts on two axes decide nothing.
        shafts[Dir::East as usize] = true;
        assert_eq!(placement(Dir::North, shafts, |_| false), Dir::South);
    }

    #[test]
    fn the_hose_has_no_gaps_at_any_length() {
        // From the pulley's floor down to the nozzle, whose hose part starts 2 pixels up.
        for i in 30..200 {
            // At exactly a quarter Create leaves the half piece out as well.
            let offset = i as f32 / 16.0 + 0.01;
            let mut spans: Vec<(f32, f32)> = hanging(offset)
                .into_iter()
                .map(|(part, down)| match part {
                    0 => (-down, 1.0 - down),
                    1 => (-down, 0.5 - down),
                    2 => (-down, 1.0 - down),
                    _ => (-down, 0.5 - down),
                })
                .collect();
            spans.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut top = spans[0].0;
            for (low, high) in spans {
                assert!(low <= top + 1e-4, "gap at {offset}");
                top = top.max(high);
            }
            assert!(top >= 0.0, "{offset} reaches {top}");
        }
    }

    #[test]
    fn fluid_washes_away_what_does_not_stop_movement() {
        assert!(floodable("minecraft:air", &[]));
        assert!(floodable("minecraft:torch", &[]));
        assert!(floodable("minecraft:white_carpet", &[[0.0, 0.0, 0.0, 1.0, 0.0625, 1.0]]));
        assert!(!floodable("minecraft:stone", &[[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]]));
        assert!(!floodable("minecraft:oak_fence", &[[0.375, 0.0, 0.375, 0.625, 1.5, 0.625]]));
        assert!(!floodable("minecraft:oak_door", &[]));
        assert!(!floodable("minecraft:stone_pressure_plate", &[]));
    }
}
