//! Spouts and Item Drains: filling items on belts and Depots, filling blocks, emptying items, and
//! how both look.
use std::collections::HashSet;

use mod_api::{
    BlockFace, BlockUpdateFlags, ClientHost, EntityRef, Host, ItemKey, ItemStack, LevelRef, LightCoords, ModelInstance,
    Overlay, ServerHost, SoundSource, SupportType, WorldDrawContext,
};

use crate::sequenced::{Next, fills};
use crate::basin_hooks::{can_be_filled, emptied, filled};
use crate::belt_hooks::{self, BeltRandom, block_string, to_stack};
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::{ProcessingResult, ProcessingUpdate, Transported, TransportedResult};
use crate::fan_hooks::unit;
use crate::funnel_hooks::{self, FunnelWrites};
use crate::kinetics::{Axis, Pos};
use crate::recipes::{FluidContainerState, HeldItem, MachineStorage, SpoutState};
use crate::tunnels::add;
use crate::{CreateState, state};

pub const SPOUT: &str = "create:spout";
pub const DRAIN: &str = "create:item_drain";
/// `FILLING_TIME` of both.
const TIME: i32 = 20;

type Names = std::collections::HashMap<ItemKey, String>;

// ---------------------------------------------------------------------------------------------
// The Item Drain
// ---------------------------------------------------------------------------------------------

/// `ItemDrainBlockEntity`
#[derive(Clone, Debug)]
pub struct DrainState {
    pub tank: FluidContainerState,
    pub held: Option<HeldItem>,
    /// `insertedFrom`: the way the item moves.
    pub way: Dir,
    pub at: f32,
    pub before: f32,
    pub side_offset: f32,
    pub ticks: i32,
}

impl Default for DrainState {
    fn default() -> Self {
        let tank = FluidContainerState::new(1500);
        Self { tank, held: None, way: Dir::North, at: 0.0, before: 0.0, side_offset: 0.0, ticks: 0 }
    }
}

/// What an item leaves behind, and the fluid in it: `GenericItemEmptying.emptyItem`.
pub type Emptied = (&'static str, &'static str, u32);

/// A plain potion is a water bottle here; other potions carry their own data.
pub fn emptied_item(held: &HeldItem) -> Option<Emptied> {
    if held.item_id == "minecraft:potion" {
        return held.data.is_none().then_some(("minecraft:glass_bottle", "minecraft:water", 250));
    }
    emptied(&held.item_id).map(|e| (e.1, e.2, e.3))
}

fn fits(tank: &FluidContainerState, fluid: &str, amount: u32) -> bool {
    let same = tank.fluid.as_ref().is_none_or(|f| f.0 == fluid || f.1 == 0);
    same && tank.amount() + amount <= tank.capacity
}

impl DrainState {
    pub fn is_free(&self) -> bool {
        self.held.is_none()
    }

    /// `tryInsertingFromSide`: how many of the stack go in. Things to empty go one at a time.
    pub fn insert(&mut self, item: &HeldItem, way: Dir, side_offset: f32, simulate: bool) -> u32 {
        if !self.is_free() || item.count == 0 {
            return 0;
        }
        let count = if emptied_item(item).is_some() { 1 } else { item.count };
        if !simulate {
            self.held = Some(item.with_count(count));
            self.way = way;
            self.at = if way.axis() == Axis::Y { 0.5 } else { 0.0 };
            self.before = self.at;
            self.side_offset = side_offset;
        }
        count
    }

    /// `ItemDrainBlockEntity.tick`. Returns whether the item has reached the far edge.
    fn tick(&mut self) -> bool {
        let Some(held) = &self.held else {
            self.ticks = 0;
            return false;
        };
        let contents = emptied_item(held);
        if self.ticks > 0 {
            self.before = 0.5;
            self.ticks -= 1;
            if self.ticks < 5 {
                return false;
            }
            let Some((container, fluid, amount)) = contents else {
                self.ticks = 0;
                return false;
            };
            if self.ticks > 5 {
                if !fits(&self.tank, fluid, amount) {
                    self.ticks = TIME;
                }
                return false;
            }
            self.held = Some(HeldItem::new(container, 1));
            if fits(&self.tank, fluid, amount) {
                self.tank.add_fluid(fluid, amount);
            }
            return false;
        }
        self.before = self.at;
        self.at += 1.0 / 8.0;
        if self.at > 1.0 {
            self.at = 1.0;
            return true;
        }
        if self.before < 0.5 && self.at >= 0.5 && contents.is_some() {
            self.at = 0.5;
            self.ticks = TIME;
        }
        false
    }
}

// ---------------------------------------------------------------------------------------------
// The Spout
// ---------------------------------------------------------------------------------------------

enum Serve {
    Pass,
    Hold,
    Start,
    /// The item turned into this one.
    Made(Made),
}

enum Made {
    Item(&'static str),
    Step(Next),
}

impl Made {
    fn item(self, host: &dyn Host, random: &mut BeltRandom) -> Option<HeldItem> {
        match self {
            Self::Item(id) => Some(HeldItem::new(id, 1)),
            Self::Step(next) => next.made(host, random),
        }
    }
}

type Filling = (Next, &'static str, u32);

/// `onItemReceived` and, once `holding`, `whenItemHeld`. `step` is the item's next one in an assembly.
fn serve(spout: &mut SpoutState, item: &HeldItem, step: Option<Filling>, holding: bool) -> Serve {
    if holding && !matches!(spout.processing_ticks, -1 | 5) {
        return Serve::Hold;
    }
    if !can_be_filled(&item.item_id) && step.is_none() {
        return Serve::Pass;
    }
    let Some((fluid, there)) = spout.tank.fluid.clone().filter(|f| f.1 > 0) else {
        return Serve::Hold;
    };
    let step = step.filter(|s| s.1 == fluid).map(|s| (Made::Step(s.0), s.2));
    let Some((made, amount)) = step.or_else(|| filled(&item.item_id, &fluid).map(|f| (Made::Item(f.0), f.1))) else {
        return Serve::Pass;
    };
    if !holding || amount > there {
        return Serve::Hold;
    }
    if spout.processing_ticks == -1 {
        spout.processing_ticks = TIME;
        return Serve::Start;
    }
    spout.tank.take_fluid(amount);
    spout.splash = Some(fluid);
    Serve::Made(made)
}

/// `AllBlockSpoutingBehaviours`: what a block below becomes, and with how much water or lava.
fn spouted(state: &str, fluid: &str, there: u32) -> Option<(String, u32)> {
    let id = state.split('[').next().unwrap_or(state);
    let more = |key: &str, max: u32| {
        let value = state.split_once(&format!("{key}="))?.1.split([',', ']']).next()?.parse::<u32>().ok()?;
        (value < max).then(|| state.replace(&format!("{key}={value}"), &format!("{key}={}", value + 1)))
    };
    let (new, amount) = match (id, fluid) {
        ("minecraft:dirt" | "minecraft:coarse_dirt" | "minecraft:rooted_dirt", "minecraft:water") => {
            ("minecraft:mud".to_owned(), 250)
        }
        ("minecraft:farmland", "minecraft:water") => (more("moisture", 7)?, 100),
        ("minecraft:water_cauldron", "minecraft:water") => (more("level", 3)?, 250),
        ("minecraft:cauldron", "minecraft:water") => ("minecraft:water_cauldron[level=1]".to_owned(), 250),
        ("minecraft:cauldron", "minecraft:lava") => ("minecraft:lava_cauldron".to_owned(), 1000),
        _ => return None,
    };
    (there >= amount).then_some((new, amount))
}

/// `AllSoundEvents.SPOUTING`
fn spouting_sound(storage: &mut MachineStorage, random: &mut BeltRandom, pos: Pos) {
    let pitch = 0.9 + 0.2 * unit(random);
    storage.spout_sounds.push((pos, pitch));
}

/// A belt asks what to do with the item under the Spout at `pos`.
pub fn on_belt(
    host: &dyn Host,
    storage: &mut MachineStorage,
    random: &mut BeltRandom,
    pos: Pos,
    item: &mut Transported<ItemStack>,
    holding: bool,
) -> Option<ProcessingUpdate<ItemStack>> {
    let held = HeldItem::of(host, &item.stack.payload).with_count(item.stack.count);
    let made = match serve(storage.spouts.get_mut(&pos)?, &held, fills(host, &held), holding) {
        Serve::Pass => return Some(ProcessingResult::Pass.into()),
        Serve::Hold => return Some(ProcessingResult::Hold.into()),
        Serve::Start => {
            spouting_sound(storage, random, pos);
            return Some(ProcessingResult::Hold.into());
        }
        Serve::Made(made) => made,
    };
    let stack = made.item(host, random).and_then(|m| m.stack(host)).and_then(|s| to_stack(host, &s));
    let Some(stack) = stack else { return Some(ProcessingResult::Hold.into()) };
    item.clear_fan_processing();
    let mut output = item.source_copy();
    output.stack = stack;
    let mut left = item.source_copy();
    left.stack.count = left.stack.count.saturating_sub(1);
    Some(ProcessingUpdate {
        decision: ProcessingResult::Hold,
        conversion: Some(TransportedResult::Convert {
            outputs: vec![output],
            held: (left.stack.count > 0).then_some(left),
        }),
    })
}

// ---------------------------------------------------------------------------------------------
// The server tick
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct SpoutWrites {
    blocks: Vec<(Pos, String)>,
    ejected: Vec<(HeldItem, [f64; 3], [f64; 3])>,
    entities: Vec<(EntityRef, Option<ItemStack>)>,
    sounds: Vec<(Pos, f32)>,
    comparators: Vec<Pos>,
}

type WorldItem = (EntityRef, ItemStack, [f64; 3]);

pub fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[WorldItem],
    taken: &mut HashSet<usize>,
    writes: &mut SpoutWrites,
    funnel_writes: &mut FunnelWrites,
) {
    let spouts: Vec<Pos> = st.storage.spouts.keys().copied().collect();
    for pos in spouts {
        tick_spout(&*host, level, st, pos, writes);
    }
    let drains: Vec<Pos> = st.storage.drains.keys().copied().collect();
    for pos in drains {
        catch(&*host, st, pos, world_items, taken, writes);
        let Some(drain) = st.storage.drains.get_mut(&pos) else { continue };
        drain.tank.tick_level();
        let signal = drain.tank.signal();
        if drain.tick() {
            export(host, level, st, pos, writes, funnel_writes);
        }
        if crate::tank_hooks::set_signal(pos, signal) {
            writes.comparators.push(pos);
        }
    }
    writes.sounds.append(&mut st.storage.spout_sounds);
}

/// `SpoutBlockEntity.tick`, and the Depot two blocks below, which asks as a belt does.
fn tick_spout(host: &dyn Host, level: LevelRef, st: &mut CreateState, pos: Pos, writes: &mut SpoutWrites) {
    let under = add(pos, [0, -2, 0]);
    let Some(spout) = st.storage.spouts.get_mut(&pos) else { return };
    let fluid = spout.tank.fluid.clone().filter(|f| f.1 > 0);
    let block = |spout: &SpoutState| {
        let (id, there) = spout.tank.fluid.as_ref()?;
        spouted(&block_string(host, level, under)?, id, *there)
    };
    if spout.processing_ticks == -1 && fluid.is_some() && block(spout).is_some() {
        spout.processing_ticks = TIME;
        spout.on_block = true;
    }
    if spout.processing_ticks >= 0 {
        spout.processing_ticks -= 1;
        if spout.processing_ticks == 5 && std::mem::take(&mut spout.on_block)
            && let Some((new, amount)) = block(spout)
        {
            writes.blocks.push((under, new));
            spout.tank.take_fluid(amount);
            spout.splash = fluid.as_ref().map(|f| f.0.clone());
        }
    }

    let ready = st.storage.depot_ready(under) && !blocked(host, level, add(under, [0, 1, 0]));
    let item = st.storage.depots.get(&under).filter(|h| ready && h.count > 0).cloned();
    let Some(spout) = st.storage.spouts.get_mut(&pos) else { return };
    match item.map(|i| serve(spout, &i, fills(host, &i), spout.holds_depot)) {
        None | Some(Serve::Pass) => spout.holds_depot = false,
        Some(Serve::Hold) => spout.holds_depot = true,
        Some(Serve::Start) => spouting_sound(&mut st.storage, &mut st.belt_random, pos),
        Some(Serve::Made(made)) => if let Some(made) = made.item(host, &mut st.belt_random) {
            let stack = crate::make_stack(host, &made.item_id, 1);
            let maximum = stack.and_then(|s| host.max_stack_size(s.item())).unwrap_or(64);
            let angle = st.storage.depot_slides.get(&under).map_or(180, |s| s.angle);
            if st.storage.convert_one(under, made.clone(), maximum, angle) > 0 {
                let at = under.map(|v| f64::from(v) + 0.5);
                writes.ejected.push((made, [at[0], at[1] + 0.5, at[2]], [0.0; 3]));
            }
        }
    }

    let Some(spout) = st.storage.spouts.get_mut(&pos) else { return };
    spout.tank.tick_level();
    if crate::tank_hooks::set_signal(pos, spout.tank.signal()) {
        writes.comparators.push(pos);
    }
    let centre = pos.map(|v| f64::from(v) + 0.5);
    if spout.processing_ticks >= 8 && let Some((fluid, _)) = fluid {
        st.fluid_drops.push((fluid, [centre[0], centre[1] - 0.5, centre[2]], [0.0, -0.1, 0.0]));
    }
    // `spawnSplash`
    if let Some(fluid) = spout.splash.take() {
        for _ in 0..20 {
            let [x, y, z] = [0; 3].map(|_| (f64::from(unit(&mut st.belt_random)) - 0.5) * 0.25);
            let at = [centre[0], centre[1] - 2.0 + 5.0 / 16.0, centre[2]];
            st.fluid_drops.push((fluid.clone(), at, [x, y.abs(), z]));
        }
    }
}

/// `BeltProcessingBehaviour.isBlocked`
fn blocked(host: &dyn Host, level: LevelRef, above: Pos) -> bool {
    let state = block_string(host, level, above).unwrap_or_default();
    let id = state.split('[').next().unwrap_or_default();
    if id.is_empty() || id == "minecraft:air" || id.ends_with("funnel") {
        return false;
    }
    let [x, y, z] = above.map(f64::from);
    level.has_collisions(host, [x, y, z, x + 1.0, y + 1.0, z + 1.0]).unwrap_or(false)
}

/// `ItemDrainBlock.updateEntityAfterFallOn`
fn catch(
    host: &dyn Host,
    st: &mut CreateState,
    pos: Pos,
    world_items: &[WorldItem],
    taken: &mut HashSet<usize>,
    writes: &mut SpoutWrites,
) {
    let Some(drain) = st.storage.drains.get_mut(&pos).filter(|d| d.is_free()) else { return };
    let lying = world_items.iter().enumerate().find(|(i, (entity, _, at))| {
        at.map(|v| v.floor() as i32) == pos && !taken.contains(i) && entity.on_ground(host) == Some(true)
    });
    let Some((i, (entity, stack, _))) = lying else { return };
    let [x, _, z] = entity.velocity(host).unwrap_or_default();
    // `Direction.getNearest`, which answers north for no direction.
    let way = if x == 0.0 && z == 0.0 || z.abs() >= x.abs() {
        if z > 0.0 { Dir::South } else { Dir::North }
    } else if x > 0.0 {
        Dir::East
    } else {
        Dir::West
    };
    let offset = side_offset(&mut st.belt_random);
    let went = drain.insert(&HeldItem::of(host, stack), way, offset, false);
    if went == 0 {
        return;
    }
    taken.insert(i);
    let mut rest = stack.clone();
    let left = stack.count() > went && rest.set_count(stack.count() - went).is_ok();
    writes.entities.push((*entity, left.then_some(rest)));
}

/// `TransportedItemStack.getTargetSideOffset` at a random angle.
pub fn side_offset(random: &mut BeltRandom) -> f32 {
    (random.next(360) as f32 - 180.0) / 1080.0
}

/// The item at the far edge: into a funnel, the next machine, or out.
fn export(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    writes: &mut SpoutWrites,
    funnel_writes: &mut FunnelWrites,
) {
    let Some(drain) = st.storage.drains.get(&pos) else { return };
    let Some(held) = drain.held.clone() else { return };
    let way = drain.way;
    let keep = |st: &mut CreateState, count: u32| {
        if let Some(drain) = st.storage.drains.get_mut(&pos) {
            drain.held = (count > 0).then(|| held.with_count(count));
        }
    };
    let above = add(pos, [0, 1, 0]);
    let funnel = funnel_hooks::export_to_belt_funnel(host, level, st, above, way.opposite(), &held, funnel_writes);
    if let Some(left) = funnel {
        keep(st, left);
        return;
    }
    let next = add(pos, way.vector());
    if belt_hooks::takes_from_machine(host, level, st, next) {
        let left = belt_hooks::insert_from_machine(host, level, st, next, &held, way);
        keep(st, left);
        return;
    }
    // A machine that doesn't take from this side, or a wall.
    let state = block_string(host, level, next).unwrap_or_default();
    let face = match way.opposite() {
        Dir::Down => BlockFace::Down,
        Dir::Up => BlockFace::Up,
        Dir::North => BlockFace::North,
        Dir::South => BlockFace::South,
        Dir::West => BlockFace::West,
        Dir::East => BlockFace::East,
    };
    if state.starts_with("create:belt[") || level.block_face_sturdy(host, next, face, SupportType::Full) == Some(true) {
        return;
    }
    let v = way.vector().map(f64::from);
    let mut at: [f64; 3] = std::array::from_fn(|i| f64::from(pos[i]) + 0.5 + v[i] * 0.75);
    at[1] += 6.0 / 16.0;
    let motion = [v[0] / 8.0, v[1] / 8.0 + 0.125, v[2] / 8.0];
    keep(st, 0);
    writes.ejected.push((held, at, motion));
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: SpoutWrites) {
    for (entity, left) in writes.entities {
        match left {
            Some(stack) => {
                if let Some(item) = host.item_entity(entity) {
                    let _ = item.set_stack(host, stack);
                }
            }
            None => {
                let _ = entity.discard(host);
            }
        }
    }
    for (pos, new) in writes.blocks {
        if let Some(new) = host.block_state_id(&new) {
            let _ = level.set_block(host, pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        }
    }
    for (item, at, motion) in writes.ejected {
        if let Some(stack) = item.stack(host) {
            let _ = level.spawn_item_with_motion(host, at[0], at[1], at[2], stack, motion, 10);
        }
    }
    for (pos, pitch) in writes.sounds {
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, "create:spout", at, SoundSource::Blocks, 0.75, pitch);
    }
    crate::tank_hooks::wake_comparators(host, level, &writes.comparators);
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FluidClick {
    Dismantle,
    /// A Wrench on a Spout, which it can't turn.
    Nothing,
    /// `ItemDrainBlock.useItemOn`
    Drain,
}

/// Items that place blocks of another name.
fn is_block_item(host: &dyn Host, item: &str) -> bool {
    item == "minecraft:redstone" || item == "minecraft:string" || item.ends_with("_seeds") || host.block_state_id(item).is_some()
}

pub fn classify(host: &dyn Host, state: &str, held: Option<&str>, sneaking: bool) -> Option<FluidClick> {
    let id = state.split('[').next().unwrap_or(state);
    if id != SPOUT && id != DRAIN {
        return None;
    }
    if held == Some("create:wrench") && (sneaking || id == SPOUT) {
        return Some(if sneaking { FluidClick::Dismantle } else { FluidClick::Nothing });
    }
    let takes = id == DRAIN && held.is_none_or(|h| !sneaking && !is_block_item(host, h));
    takes.then_some(FluidClick::Drain)
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128, click: FluidClick) {
    match click {
        FluidClick::Nothing => return,
        FluidClick::Dismantle => return funnel_hooks::dismantle(host, level, pos, player),
        FluidClick::Drain => {}
    }
    let Some(p) = host.player(player) else { return };
    let creative = p.is_creative(host).unwrap_or(false);
    let slot = p.selected_slot(host).map(|s| s as u32);
    let slots = p.inventory_slots(host).unwrap_or_default();
    let held = slots.into_iter().find(|(s, _)| Some(*s) == slot).map(|(_, stack)| HeldItem::of(host, &stack));
    let held = held.filter(|h| h.count > 0);
    let mut give = None;
    {
        let Ok(mut st) = state().lock() else { return };
        let Some(drain) = st.storage.drains.get_mut(&pos) else { return };
        match held.as_ref().and_then(emptied_item) {
            Some((container, fluid, amount)) => {
                if !fits(&drain.tank, fluid, amount) {
                    return;
                }
                drain.tank.add_fluid(fluid, amount);
                if !creative {
                    give = Some(HeldItem::new(container, 1));
                }
            }
            None => give = drain.held.take(),
        }
        if give.is_none() {
            return;
        }
    }
    if let Some(full) = held.filter(|h| emptied_item(h).is_some()) {
        crate::consume_held_in_survival(host, player, &full.item_id);
    }
    let left = crate::give_items(host, player, give);
    if let Ok(mut st) = state().lock() {
        st.dropped_items.extend(left.into_iter().map(|h| (pos, h)));
    }
}

// ---------------------------------------------------------------------------------------------
// Drawing
// ---------------------------------------------------------------------------------------------

/// `processingProgress`: how thick the stream is, 0 to 1, with `left` ticks to go.
pub fn stream_width(left: f32) -> f32 {
    let progress = (1.0 - (left - 5.0) / 10.0).clamp(0.0, 1.0);
    1.0 - (2.0 * progress - 1.0).powi(2)
}

/// `SpoutRenderer` and `ItemDrainRenderer.renderFluid`, without the nozzle and the items.
pub fn draw_fluids(
    host: &dyn ClientHost,
    models: &crate::tank_hooks::Tiles,
    storage: &MachineStorage,
    partial: f32,
    draw: &mut dyn WorldDrawContext,
) {
    use crate::tank_hooks::{TILES, tiles};
    let level = host.client_session().client_level();
    let mut batches: Vec<Vec<Vec<ModelInstance>>> = vec![vec![Vec::new(); 17]; TILES.len()];
    let mut fill = |pos: Pos, fluid: &str, light: LightCoords, low: [f32; 3], high: [f32; 3]| {
        let which = TILES.iter().position(|t| t.0 == fluid).unwrap_or(0);
        let light = if fluid == "minecraft:lava" { LightCoords::FULL_BRIGHT } else { light };
        tiles(low, high, |tile, transform| {
            let at = pos.map(f64::from);
            batches[which][tile].push(ModelInstance::new(at, transform, TILES[which].2, light, Overlay::NONE));
        });
    };
    let stream = |fill: &mut dyn FnMut([f32; 3], [f32; 3]), low: f32, high: f32, width: f32| {
        let r = width / 32.0;
        if r > 1e-4 {
            fill([0.5 - r, low, 0.5 - r], [0.5 + r, high, 0.5 + r]);
        }
    };
    for (&pos, spout) in &storage.spouts {
        let Some(fluid) = spout.tank.shown.as_deref() else { continue };
        let light = crate::render::sample_light(host, level, pos);
        let height = spout.tank.level.at(partial);
        if height > 1e-3 {
            let (low, wide) = (2.5 / 16.0, 11.0 / 16.0);
            let top = low + wide * height.max(0.175);
            fill(pos, fluid, light, [low; 3], [low + wide, top, low + wide]);
        }
        if spout.processing_ticks != -1 {
            let width = stream_width(spout.processing_ticks as f32 - partial);
            stream(&mut |low, high| fill(pos, fluid, light, low, high), -1.2, 0.0, width);
        }
    }
    for (&pos, drain) in &storage.drains {
        let light = crate::render::sample_light(host, level, add(pos, [0, 1, 0]));
        let shown = drain.tank.shown.as_deref();
        let height = drain.tank.level.at(partial);
        if let Some(fluid) = shown.filter(|_| height > 1e-3) {
            fill(pos, fluid, light, [0.125, 5.0 / 16.0, 0.125], [0.875, (5.0 + 7.0 * height) / 16.0, 0.875]);
        }
        let Some(held) = drain.held.as_ref().filter(|_| drain.ticks > 0) else { continue };
        if let Some(fluid) = emptied_item(held).map(|e| e.1).or(shown) {
            let width = stream_width(drain.ticks as f32 - partial);
            stream(&mut |low, high| fill(pos, fluid, light, low, high), 0.25, 1.0, width);
        }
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

    fn spout(fluid: &str, amount: u32) -> SpoutState {
        let mut s = SpoutState::default();
        s.tank.fluid = Some((fluid.to_owned(), amount));
        s
    }

    #[test]
    fn a_spout_holds_fills_and_lets_go() {
        let bucket = HeldItem::new("minecraft:bucket", 1);
        let mut s = spout("minecraft:water", 999);
        assert!(matches!(serve(&mut s, &bucket, None, false), Serve::Hold));
        assert!(matches!(serve(&mut s, &bucket, None, true), Serve::Hold));
        s.tank.fluid = Some(("minecraft:water".into(), 1000));
        assert!(matches!(serve(&mut s, &bucket, None, true), Serve::Start));
        for _ in 0..15 {
            assert!(matches!(serve(&mut s, &bucket, None, true), Serve::Hold) || s.processing_ticks == 5);
            s.processing_ticks -= 1;
        }
        assert!(matches!(serve(&mut s, &bucket, None, true), Serve::Made(Made::Item("minecraft:water_bucket"))));
        assert_eq!(s.tank.amount(), 0);
        let stone = HeldItem::new("minecraft:stone", 1);
        assert!(matches!(serve(&mut spout("minecraft:water", 1000), &stone, None, false), Serve::Pass));
        let bottle = HeldItem::new("minecraft:glass_bottle", 1);
        assert!(matches!(serve(&mut spout("minecraft:lava", 1000), &bottle, None, false), Serve::Pass));
    }

    #[test]
    fn blocks_below_get_wet() {
        let water = |s: &str, n| spouted(s, "minecraft:water", n);
        assert_eq!(water("minecraft:dirt", 250), Some(("minecraft:mud".into(), 250)));
        assert_eq!(water("minecraft:dirt", 249), None);
        assert_eq!(water("minecraft:farmland[moisture=6]", 100), Some(("minecraft:farmland[moisture=7]".into(), 100)));
        assert_eq!(water("minecraft:farmland[moisture=7]", 1000), None);
        assert_eq!(water("minecraft:water_cauldron[level=3]", 1000), None);
        assert!(spouted("minecraft:cauldron", "minecraft:lava", 1000).is_some());
    }

    #[test]
    fn a_drain_rolls_empties_and_waits_when_full() {
        let mut d = DrainState::default();
        assert_eq!(d.insert(&HeldItem::new("minecraft:honey_bottle", 16), Dir::East, 0.0, false), 1);
        assert_eq!(d.insert(&HeldItem::new("minecraft:stone", 1), Dir::East, 0.0, false), 0);
        let mut ticks = 0;
        while !d.tick() {
            ticks += 1;
            assert!(ticks < 60);
        }
        assert_eq!(ticks, 4 + 20 + 4);
        assert_eq!(d.held.as_ref().unwrap().item_id, "minecraft:glass_bottle");
        assert_eq!(d.tank.fluid, Some(("create:honey".into(), 250)));
        // Another fluid never fits: it waits in the middle.
        d.held = None;
        d.insert(&HeldItem::new("minecraft:water_bucket", 1), Dir::East, 0.0, false);
        assert!((0..200).all(|_| !d.tick()));
        assert_eq!((d.at, d.tank.amount()), (0.5, 250));
        // Other items roll across as a whole stack.
        d.held = None;
        assert!(!d.tick());
        assert_eq!(d.insert(&HeldItem::new("minecraft:stone", 64), Dir::East, 0.0, false), 64);
        assert_eq!((0..9).filter(|_| d.tick()).count(), 1);
    }

    #[test]
    fn only_plain_potions_are_water() {
        assert_eq!(emptied_item(&HeldItem::new("minecraft:potion", 1)).unwrap().1, "minecraft:water");
        assert!(emptied_item(&HeldItem::new("minecraft:glass_bottle", 1)).is_none());
        assert_eq!((stream_width(15.0), stream_width(10.0), stream_width(5.0)), (0.0, 1.0, 0.0));
    }
}
