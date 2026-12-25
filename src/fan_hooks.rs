//! Encased Fan: the air current, what it pushes and what it processes
//! (`EncasedFanBlockEntity`, `AirCurrent`, `AllFanProcessingTypes`, `FanProcessing`,
//! `AirFlowParticle`).
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::{Mutex, MutexGuard, OnceLock};

use crate::belt_hooks::{BeltRandom, block_string, to_item, to_stack};
use crate::engine::fan::{
    self, Config, Medium, Processing, ProcessingType, Segment, TransportedContext,
};
use crate::engine::fan_entities::{self, Facts, Horse};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::{Stack, Transported, TransportedResult};
use crate::fan_recipes::{HAUNTING, SPLASHING};
use crate::recipes::HeldItem;
use crate::{CreateState, heat_from_str, make_stack, parse_state_str, state};
use mod_api::*;

pub const ID: &str = "create:encased_fan";

/// `AirCurrent`, as the entities, items and particles in it need it.
#[derive(Clone, Debug, PartialEq)]
pub struct Flow {
    facing: Dir,
    pushing: bool,
    rpm: f32,
    distance: f32,
    segments: Vec<Segment>,
}

impl Flow {
    fn direction(&self) -> Pos {
        if self.pushing { self.facing.vector() } else { self.facing.opposite().vector() }
    }

    fn type_at(&self, offset: f32) -> Option<ProcessingType> {
        fan::type_at(self.distance, self.pushing, &self.segments, offset)
    }

    /// `AirCurrent.bounds`: the block in front of the fan, stretched or cut to the distance.
    fn bounds(&self, pos: Pos) -> Option<[[f64; 3]; 2]> {
        if self.distance < 0.25 {
            return None;
        }
        let v = self.facing.vector();
        let far = f64::from(self.distance);
        let mut bounds = [[0.0; 3]; 2];
        for i in 0..3 {
            let low = f64::from(pos[i]);
            [bounds[0][i], bounds[1][i]] = match v[i] {
                0 => [low, low + 1.0],
                1 => [low + 1.0, low + 1.0 + far],
                _ => [low - far, low],
            };
        }
        Some(bounds)
    }
}

/// `EncasedFanBlockEntity`.
#[derive(Default)]
pub struct Current {
    flow: Option<Flow>,
    /// What was in front of the fan at the last rebuild.
    front: Option<BlockState>,
    update_cooldown: i32,
    search_cooldown: i32,
    caught: Vec<EntityRef>,
}

/// The currents as the particles see them. A particle ticks without the game's level or our state.
#[derive(Default)]
struct Air {
    flows: HashMap<Pos, Flow>,
    extra: Vec<(Puff, [f64; 3], [f64; 3])>,
    /// Where new stream particles start, and their fan. The game changes the velocity a particle is
    /// spawned with, so that cannot carry it.
    spawned: VecDeque<([f64; 3], Pos)>,
}

fn air() -> MutexGuard<'static, Air> {
    static AIR: OnceLock<Mutex<Air>> = OnceLock::new();
    AIR.get_or_init(Mutex::default).lock().unwrap_or_else(|e| e.into_inner())
}

pub fn forget_world() {
    *air() = Air::default();
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Puff {
    Bubble,
    BubblePop,
    Flame,
    Lava,
    LargeSmoke,
    Poof,
    Smoke,
    SoulFlame,
    Spit,
    WaterDust,
}

#[derive(Clone, Copy)]
pub struct Particles {
    flow: ParticleKey,
    block: ParticleKey,
    bubble: ParticleKey,
    bubble_pop: ParticleKey,
    dust: ParticleKey,
    flame: ParticleKey,
    large_smoke: ParticleKey,
    poof: ParticleKey,
    smoke: ParticleKey,
    soul_flame: ParticleKey,
    spit: ParticleKey,
}

impl Particles {
    pub fn register(registrar: &mut dyn Registrar) -> Self {
        Self {
            flow: registrar.particle_key("create:air_flow"),
            block: registrar.particle_key("minecraft:block"),
            bubble: registrar.particle_key("minecraft:bubble"),
            bubble_pop: registrar.particle_key("minecraft:bubble_pop"),
            dust: registrar.particle_key("minecraft:dust"),
            flame: registrar.particle_key("minecraft:flame"),
            large_smoke: registrar.particle_key("minecraft:large_smoke"),
            poof: registrar.particle_key("minecraft:poof"),
            smoke: registrar.particle_key("minecraft:smoke"),
            soul_flame: registrar.particle_key("minecraft:soul_fire_flame"),
            spit: registrar.particle_key("minecraft:spit"),
        }
    }

    fn options(&self, puff: Puff) -> ParticleOptions {
        ParticleOptions::simple(match puff {
            Puff::Bubble => self.bubble,
            Puff::BubblePop => self.bubble_pop,
            Puff::Flame => self.flame,
            Puff::LargeSmoke => self.large_smoke,
            Puff::Poof => self.poof,
            Puff::Smoke => self.smoke,
            Puff::SoulFlame => self.soul_flame,
            Puff::Spit => self.spit,
            Puff::Lava => {
                let sprite = "minecraft:block/lava_still".to_owned();
                return ParticleOptions::block(self.block, sprite, 0xFF_FFFF);
            }
            Puff::WaterDust => {
                return ParticleOptions::dust(self.dust, [0.0, 85.0 / 255.0, 1.0], 1.0);
            }
        })
    }
}

/// What the machine step wants done to the world once our state is unlocked.
#[derive(Default)]
pub struct FanWrites {
    velocities: Vec<(EntityRef, [f64; 3])>,
    landed: Vec<EntityRef>,
    affected: Vec<(EntityRef, ProcessingType)>,
    /// An item entity, the stack it becomes and what appears beside it.
    converted: Vec<(EntityRef, Vec<ItemStack>, [f64; 3], [f64; 3])>,
    dropped: Vec<(ItemStack, [f64; 3])>,
}

// ---------------------------------------------------------------------------------------------
// The current
// ---------------------------------------------------------------------------------------------

/// `FanProcessingType.getAt`.
fn processing_at(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<ProcessingType> {
    let block = level.block_state(host, pos)?;
    let text = host.block_state_string(block)?;
    let parsed = parse_state_str(&text);
    let mut medium = Medium::default();
    let tag = |kind: ProcessingType| {
        format!("create:fan_processing_catalysts/{}", &kind.id()["create:".len()..])
    };
    let fluid = match parsed.id {
        "minecraft:lava" => Some("minecraft:lava"),
        "minecraft:water" | "minecraft:bubble_column" | "minecraft:seagrass"
        | "minecraft:tall_seagrass" | "minecraft:kelp" | "minecraft:kelp_plant" => {
            Some("minecraft:water")
        }
        _ => text.contains("waterlogged=true").then_some("minecraft:water"),
    };
    for kind in [
        ProcessingType::Blasting,
        ProcessingType::Haunting,
        ProcessingType::Smoking,
        ProcessingType::Splashing,
    ] {
        let tag = tag(kind);
        medium.block[kind as usize] = host.block_in_tag(block.block(), &tag) == Some(true);
        medium.fluid[kind as usize] =
            fluid.is_some_and(|f| host.fluid_in_tag(f, &tag) == Some(true));
    }
    medium.campfire = host.block_in_tag(block.block(), "minecraft:campfires") == Some(true);
    medium.lit = if text.contains("lit=true") {
        Some(true)
    } else {
        text.contains("lit=false").then_some(false)
    };
    medium.flame_soul = text.contains("flame_type=").then(|| text.contains("flame_type=soul"));
    medium.heat = parsed.blaze.map(heat_from_str);
    medium.processing()
}

/// `AirCurrent.getFlowLimit`.
fn flow_limit(host: &dyn Host, level: LevelRef, start: Pos, max: f32, facing: Dir) -> f32 {
    let v = facing.vector();
    for i in (0..).take_while(|i| (*i as f32) < max) {
        let at = std::array::from_fn(|a| start[a] + v[a] * (i + 1));
        let Some(block) = level.block_state(host, at) else {
            return i as f32;
        };
        if host.block_in_tag(block.block(), "create:fan_transparent") == Some(true) {
            continue;
        }
        let boxes = level
            .block_shape(host, block, at, BlockShapeKind::Collision)
            .unwrap_or_default();
        if boxes.is_empty() {
            continue;
        }
        if boxes == [[0.0, 0.0, 0.0, 1.0, 1.0, 1.0]] {
            return i as f32;
        }
        let depth = fan::shape_depth(&boxes, facing);
        if depth.is_finite() {
            return ((f64::from(i) + depth + 1.0 / 32.0) as f32).min(max);
        }
    }
    max
}

/// `AirCurrent.rebuild`.
fn rebuild(host: &dyn Host, level: LevelRef, pos: Pos, facing: Dir, rpm: f32) -> Flow {
    let pushing = fan::pushing(rpm, facing);
    let distance = flow_limit(host, level, pos, Config::DEFAULT.max_distance(rpm), facing);
    let v = facing.vector();
    let segments = fan::segments(distance, pushing, |i| {
        processing_at(host, level, std::array::from_fn(|a| pos[a] + v[a] * i))
    });
    Flow { facing, pushing, rpm, distance, segments }
}

// ---------------------------------------------------------------------------------------------
// Recipes
// ---------------------------------------------------------------------------------------------

struct Recipes<'a> {
    host: &'a dyn Host,
    level: LevelRef,
    random: &'a mut BeltRandom,
}

pub(crate) fn unit(random: &mut BeltRandom) -> f32 {
    random.next(1 << 20) as f32 / (1 << 20) as f32
}

/// `ProcessingRecipe.rollResults` for every item of a stack, merged as `RecipeApplier` does.
/// `maximum` is the stack size of a result.
pub(crate) fn roll(
    outputs: &[(&'static str, u32, f32)],
    count: u32,
    maximum: impl Fn(&str) -> u32,
    mut chance: impl FnMut() -> f32,
) -> Vec<(&'static str, u32)> {
    let mut stacks: Vec<(&'static str, u32)> = Vec::new();
    for _ in 0..count {
        for &(id, amount, odds) in outputs {
            // `ProcessingOutput.rollOutput` rolls for each item of the output.
            let mut rolled = (0..amount).filter(|_| odds >= 1.0 || chance() <= odds).count() as u32;
            for stack in stacks.iter_mut().filter(|s| s.0 == id) {
                let moved = rolled.min(maximum(id).saturating_sub(stack.1));
                stack.1 += moved;
                rolled -= moved;
            }
            if rolled > 0 {
                stacks.push((id, rolled));
            }
        }
    }
    stacks
}

impl Recipes<'_> {
    /// The first recipe of a furnace kind that machines may use, and its whole result.
    fn cooked(&self, kind: &str, stack: &ItemStack) -> Option<ItemStack> {
        let kind = Identifier::parse(kind).ok()?;
        let input = RecipeInput::Single(stack.clone());
        let found = self.level.recipe_for(self.host, &kind, &input).ok()??;
        // `AllRecipeTypes.CAN_BE_AUTOMATED`.
        (!found.recipe.to_string().ends_with("_manual_only")).then_some(found.output)
    }

    fn table(&self, kind: ProcessingType, item: ItemKey) -> Option<&'static [(&'static str, u32, f32)]> {
        let table = if kind == ProcessingType::Splashing { SPLASHING } else { HAUNTING };
        let id = item.id(self.host);
        let i = table.binary_search_by(|r| r.0.cmp(id.as_str())).ok()?;
        Some(table[i].1)
    }

    fn fireproof(&self, stack: &ItemStack) -> bool {
        self.host.item_default_component(stack.item(), "minecraft:damage_resistant").is_some()
    }

    fn accepts(&self, kind: ProcessingType, stack: &ItemStack) -> bool {
        match kind {
            ProcessingType::Splashing | ProcessingType::Haunting => {
                self.table(kind, stack.item()).is_some()
            }
            ProcessingType::Smoking => self.cooked("minecraft:smoking", stack).is_some(),
            ProcessingType::Blasting => {
                self.cooked("minecraft:smelting", stack).is_some()
                    || self.cooked("minecraft:blasting", stack).is_some()
                    || !self.fireproof(stack)
            }
        }
    }

    /// `FanProcessingType.process`. An empty list means that the item burns up.
    fn results(&mut self, kind: ProcessingType, stack: &ItemStack) -> Option<Vec<ItemStack>> {
        let cooked = match kind {
            ProcessingType::Splashing | ProcessingType::Haunting => {
                let outputs = self.table(kind, stack.item())?;
                let host = self.host;
                let maximum = |id: &str| {
                    make_stack(host, id, 1)
                        .and_then(|s| host.max_stack_size(s.item()))
                        .unwrap_or(64)
                };
                let random = &mut *self.random;
                return Some(
                    roll(outputs, stack.count(), maximum, || unit(random))
                        .into_iter()
                        .filter_map(|(id, n)| make_stack(host, id, n))
                        .collect(),
                );
            }
            ProcessingType::Smoking => self.cooked("minecraft:smoking", stack)?,
            ProcessingType::Blasting => {
                let smelted = self
                    .cooked("minecraft:smelting", stack)
                    .or_else(|| self.cooked("minecraft:blasting", stack));
                let smoked = self.cooked("minecraft:smoking", stack).map(|s| s.item());
                // Food burns in a lava stream.
                match smelted {
                    Some(result) if smoked != Some(result.item()) => result,
                    _ => return Some(Vec::new()),
                }
            }
        };
        // `ItemHelper.multipliedOutput`.
        let maximum = self.host.max_stack_size(cooked.item()).unwrap_or(64).max(1);
        let mut left = cooked.count() * stack.count();
        let mut stacks = Vec::new();
        while left > 0 {
            let mut part = cooked.clone();
            let count = left.min(maximum);
            part.set_count(count).ok()?;
            stacks.push(part);
            left -= count;
        }
        Some(stacks)
    }
}

impl TransportedContext<ItemStack> for Recipes<'_> {
    fn can_process(&mut self, stack: &Stack<ItemStack>, kind: ProcessingType) -> bool {
        self.accepts(kind, &stack.payload)
    }

    fn process(&mut self, stack: &Stack<ItemStack>, kind: ProcessingType) -> Option<Vec<Stack<ItemStack>>> {
        let results = self.results(kind, &to_item(stack)?)?;
        Some(results.iter().filter_map(|s| to_stack(self.host, s)).collect())
    }

    fn similar_angle(&mut self, _: &Stack<ItemStack>) -> i32 {
        self.random.next(360) as i32
    }
}

// ---------------------------------------------------------------------------------------------
// The server's step
// ---------------------------------------------------------------------------------------------

/// The `CreateData.Processing` a dropped item carries.
static PROCESSING: AttachmentType<Compound> = AttachmentType {
    namespace: "create",
    name: "fan_processing",
    default: Compound::new,
    codec: Some(AttachmentCodec {
        encode: |c| Ok(c.clone()),
        decode: |c| Ok(c.clone()),
    }),
    copy_on_death: false,
    sync: false,
};

fn read_processing(host: &mut dyn ServerHost, entity: EntityRef) -> Processing {
    let saved = PROCESSING.get_existing(host, Holder::Entity(entity.id())).ok().flatten();
    let read = || {
        let saved = saved?;
        let Tag::String(kind) = saved.get(&"Type".into())? else { return None };
        let Tag::Int(time) = saved.get(&"Time".into())? else { return None };
        Some(Processing { kind: ProcessingType::parse(&kind.to_string().ok()?), time: *time })
    };
    read().unwrap_or_default()
}

fn write_processing(host: &mut dyn ServerHost, entity: EntityRef, processing: Processing) {
    let Some(kind) = processing.kind else { return };
    let mut tag = Compound::new();
    tag.insert("Type".into(), Tag::String(kind.id().into()));
    tag.insert("Time".into(), Tag::Int(processing.time));
    let _ = PROCESSING.set(host, Holder::Entity(entity.id()), tag);
}

/// `EncasedFanBlockEntity.tick` for every fan.
pub fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut FanWrites,
) {
    let fans: Vec<(Pos, Dir, f32)> = st
        .kinetics
        .nodes
        .iter()
        .filter(|(_, n)| n.block_id == ID && n.rpm != 0.0)
        .map(|(&p, n)| (p, n.facing, n.rpm))
        .collect();
    let running: HashSet<Pos> = fans.iter().map(|f| f.0).collect();
    let stopped = st.fans.len();
    st.fans.retain(|p, _| running.contains(p));
    if st.fans.len() != stopped {
        air().flows.retain(|p, _| running.contains(p));
    }
    st.fan_puffs.clear();
    let items: HashMap<EntityRef, usize> = if fans.is_empty() {
        HashMap::new()
    } else {
        world_items.iter().enumerate().map(|(i, (e, _, _))| (*e, i)).collect()
    };

    for (pos, facing, rpm) in fans {
        let current = st.fans.entry(pos).or_default();
        let v = facing.vector();
        let front = level.block_state(host, std::array::from_fn(|a| pos[a] + v[a]));
        let same = current.flow.as_ref().is_some_and(|f| f.facing == facing && f.rpm == rpm);
        let due = current.update_cooldown <= 0;
        current.update_cooldown -= 1;
        if due {
            current.update_cooldown = Config::DEFAULT.block_check_rate;
        }
        if due || !same || front != current.front {
            let flow = rebuild(host, level, pos, facing, rpm);
            if current.flow.as_ref() != Some(&flow) {
                air().flows.insert(pos, flow.clone());
            }
            current.flow = Some(flow);
            current.front = front;
        }
        let Some(flow) = current.flow.clone() else { continue };
        let bounds = flow.bounds(pos);

        let search = current.search_cooldown <= 0;
        current.search_cooldown -= 1;
        if search {
            current.search_cooldown = 5;
            current.caught = bounds
                .and_then(|[low, high]| level.entities_in(host, low, high))
                .unwrap_or_default();
        }
        let caught = std::mem::take(&mut current.caught);
        let caught = tick_entities(host, level, st, pos, &flow, bounds, caught, &items, world_items, taken, writes);
        if let Some(current) = st.fans.get_mut(&pos) {
            current.caught = caught;
        }
        tick_handlers(host, level, st, pos, &flow, writes);
    }
    // Create's Depot hands out its output slots directly. Ours move up once the top is free.
    let depots = &mut st.storage.depots;
    st.storage.depot_outputs.retain(|pos, outputs| {
        if depots.get(pos).is_none_or(|h| h.count == 0) && !outputs.is_empty() {
            depots.insert(*pos, outputs.remove(0));
        }
        !outputs.is_empty()
    });
}

/// `AirCurrent.tickAffectedEntities`. Returns those still in the current.
#[allow(clippy::too_many_arguments)]
fn tick_entities(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    flow: &Flow,
    bounds: Option<[[f64; 3]; 2]>,
    mut caught: Vec<EntityRef>,
    items: &HashMap<EntityRef, usize>,
    world_items: &[(EntityRef, ItemStack, [f64; 3])],
    taken: &mut HashSet<usize>,
    writes: &mut FanWrites,
) -> Vec<EntityRef> {
    let Some(bounds) = bounds else { return Vec::new() };
    let center = pos.map(|v| f64::from(v) + 0.5);
    caught.retain(|&entity| {
        let player = host.living(entity).and_then(|l| l.player(host));
        let abilities = player.and_then(|p| p.abilities(host));
        fan_entities::eligible(
            entity.is_alive(host).unwrap_or(false),
            entity.spectator(host).unwrap_or(false),
            abilities.is_some_and(|a| a.instabuild),
            abilities.is_some_and(|a| a.flying),
        ) && entity.bounding_box(host).is_some_and(|b| fan_entities::intersects(bounds, b))
    });
    for &entity in &caught {
        let index = items.get(&entity).copied();
        if index.is_some_and(|i| taken.contains(&i)) {
            continue;
        }
        let Some(at) = entity.position(host) else { continue };
        let is_player = host.living(entity).and_then(|l| l.player(host)).is_some();
        // A player's own client moves them: `push_local_player`.
        let motion = entity.velocity(host).unwrap_or_default();
        if !is_player {
            let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
            let velocity = fan_entities::movement(
                motion, at, center, flow.direction(), flow.rpm, flow.distance, sneaking,
            );
            writes.velocities.push((entity, velocity));
        }
        writes.landed.push(entity);

        let offset = fan::aligned_distance_to_face(pos, flow.facing, at);
        let Some(kind) = flow.type_at(offset) else { continue };
        let Some(index) = index else {
            writes.affected.push((entity, kind));
            continue;
        };
        st.fan_puffs.push((at, kind));
        let stack = &world_items[index].1;
        let mut processing = read_processing(host, entity);
        let mut recipes = Recipes { host: &*host, level, random: &mut st.fan_random };
        let fresh = processing.kind != Some(kind) || processing.time < -1;
        let accepted = fresh && recipes.accepts(kind, stack);
        let before = processing;
        let done = processing.dropped(
            kind,
            stack.count(),
            accepted,
            Config::DEFAULT.processing_time,
        );
        let results = if done { recipes.results(kind, stack) } else { None };
        if processing != before {
            write_processing(host, entity, processing);
        }
        if let Some(results) = results {
            // Later machines this tick must not take the item it was.
            taken.insert(index);
            writes.converted.push((entity, results, at, motion));
        }
    }
    caught
}

/// `AirCurrent.findAffectedHandlers` and `tickAffectedHandlers`: belts and depots in the stream,
/// or right below it.
fn tick_handlers(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    flow: &Flow,
    writes: &mut FanWrites,
) {
    let v = flow.facing.vector();
    let below: &[i32] = if v[1] == 0 { &[0, 1] } else { &[0] };
    for i in 1..=flow.distance.ceil() as i32 {
        let Some(kind) = flow.type_at((i - 1) as f32) else { continue };
        for down in below {
            let at = [pos[0] + v[0] * i, pos[1] + v[1] * i - down, pos[2] + v[2] * i];
            let CreateState { belts, storage, fan_random, fan_puffs, .. } = &mut *st;
            let mut recipes = Recipes { host: &*host, level, random: fan_random };
            if belts.segment(at).is_some() {
                belts.process_at(at, |item, spot| {
                    fan_puffs.push((spot, kind));
                    fan::process_transported(item, kind, &mut recipes)
                });
            } else if let Some(held) = storage.depots.get(&at).filter(|h| h.count > 0).cloned() {
                let center = at.map(|v| f64::from(v) + 0.5);
                fan_puffs.push((center, kind));
                let Some(stack) = make_stack(recipes.host, &held.item_id, held.count)
                    .and_then(|s| to_stack(recipes.host, &s))
                else {
                    continue;
                };
                let mut item = Transported::new(stack, 0);
                if let Some((id, fan)) = storage.depot_fans.get(&at)
                    && *id == held.item_id
                {
                    item.fan = *fan;
                }
                let result = fan::process_transported(&mut item, kind, &mut recipes);
                let TransportedResult::Convert { outputs, .. } = result else {
                    storage.depot_fans.insert(at, (held.item_id, item.fan));
                    continue;
                };
                // `DepotBehaviour.applyToAllItems`: the first result lies on top, the others go to
                // the eight output slots, and what does not fit drops.
                storage.depots.remove(&at);
                storage.depot_fans.remove(&at);
                for output in outputs {
                    let made = HeldItem {
                        item_id: output.stack.payload.item().id(recipes.host),
                        count: output.stack.count,
                    };
                    if !storage.depots.contains_key(&at) {
                        storage.depot_fans.insert(at, (made.item_id.clone(), output.fan));
                        storage.depots.insert(at, made);
                        continue;
                    }
                    let slots = storage.depot_outputs.entry(at).or_default();
                    let left = add_to_slots(slots, made, output.stack.maximum);
                    if let Some(stack) = make_stack(recipes.host, &output_id(&output.stack, recipes.host), left) {
                        writes.dropped.push((stack, [center[0], center[1] + 0.5, center[2]]));
                    }
                }
            }
        }
    }
    let depots = &st.storage.depots;
    st.storage.depot_fans.retain(|p, _| depots.contains_key(p));
}

fn output_id(stack: &Stack<ItemStack>, host: &dyn Host) -> String {
    stack.payload.item().id(host)
}

/// `ItemHandlerHelper.insertItemStacked` into the eight output slots. Returns what is left over.
fn add_to_slots(slots: &mut Vec<HeldItem>, item: HeldItem, maximum: u32) -> u32 {
    let mut left = item.count;
    for slot in slots.iter_mut().filter(|s| s.item_id == item.item_id) {
        let moved = left.min(maximum.saturating_sub(slot.count));
        slot.count += moved;
        left -= moved;
    }
    while left > 0 && slots.len() < 8 {
        let moved = left.min(maximum.max(1));
        slots.push(HeldItem { item_id: item.item_id.clone(), count: moved });
        left -= moved;
    }
    left
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: FanWrites) {
    for (entity, velocity) in writes.velocities {
        let _ = entity.set_velocity(host, velocity);
    }
    for entity in writes.landed {
        let _ = entity.reset_fall_distance(host);
    }
    for (entity, results, at, motion) in writes.converted {
        let mut results = results.into_iter();
        let Some(first) = results.next() else {
            let _ = entity.remove(host, RemovalReason::Discarded);
            continue;
        };
        if let Some(item) = host.item_entity(entity) {
            let _ = item.set_stack(host, first);
        }
        for more in results {
            let _ = level.spawn_item_with_motion(host, at[0], at[1], at[2], more, motion, 0);
        }
    }
    for (stack, at) in writes.dropped {
        let _ = level.spawn_item(host, at[0], at[1], at[2], stack, 10);
    }
    for (entity, kind) in writes.affected {
        affect(host, level, entity, kind);
    }
}

/// `FanProcessingType.affectEntity`.
fn affect(host: &mut dyn ServerHost, level: LevelRef, entity: EntityRef, kind: ProcessingType) {
    static HAUNTED: AttachmentType<i32> = AttachmentType {
        namespace: "create",
        name: "haunting",
        default: || 0,
        codec: Some(AttachmentCodec {
            encode: |v| {
                let mut c = Compound::new();
                c.insert("CreateHaunting".into(), Tag::Int(*v));
                Ok(c)
            },
            decode: |c| {
                Ok(match c.get(&"CreateHaunting".into()) {
                    Some(Tag::Int(v)) => *v,
                    _ => 0,
                })
            },
        }),
        copy_on_death: false,
        sync: false,
    };
    let id = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    let living = host.living(entity);
    let holder = Holder::Entity(entity.id());
    let horse = id == "minecraft:horse";
    let progress = if horse {
        HAUNTED.get_existing(host, holder).ok().flatten().unwrap_or(0)
    } else {
        0
    };
    let facts = Facts {
        living: living.is_some(),
        horse,
        fire_immune: entity.fire_immune(host).unwrap_or(false),
        on_fire: entity.is_on_fire(host).unwrap_or(false),
        water_sensitive: ["minecraft:enderman", "minecraft:snow_golem", "minecraft:blaze"]
            .contains(&id.as_str()),
    };
    let effects = fan_entities::effects(kind, facts, progress);
    let at = entity.position(host).unwrap_or_default();
    if effects.ignite_ticks > entity.fire_ticks(host).unwrap_or(0) {
        let _ = entity.set_remaining_fire_ticks(host, effects.ignite_ticks);
    }
    if let Some((source, amount)) = effects.damage {
        let _ = entity.hurt(host, source.id(), amount, None, None);
    }
    for status in effects.statuses.into_iter().flatten() {
        if let (Some(living), Some(key)) = (living, host.effect_key(status.id)) {
            let effect = ActiveEffect::new(
                key,
                status.ticks,
                status.amplifier,
                status.ambient,
                status.particles,
                status.particles,
            );
            let _ = living.add_effect(host, &effect);
        }
    }
    let extinguish = "minecraft:entity.generic.extinguish_fire";
    if effects.extinguish {
        let _ = entity.clear_fire(host);
        let _ = level.play_sound(host, extinguish, at, SoundSource::Neutral, 0.7, 1.6);
    }
    match effects.horse {
        Horse::None => {}
        Horse::Progress { value, sound_pitch } => {
            if let Some(pitch) = sound_pitch {
                let sound = "minecraft:particle.soul_escape";
                let _ = level.play_sound(host, sound, at, SoundSource::Neutral, 1.0, pitch);
            }
            let _ = HAUNTED.set(host, holder, value);
        }
        Horse::Convert => {
            let _ = level.play_sound(host, extinguish, at, SoundSource::Neutral, 1.25, 0.65);
            let Some(mut data) = entity.nbt(host) else { return };
            data.remove(&"UUID".into());
            let kind = "minecraft:skeleton_horse";
            let Some(skeleton) = level.spawn_mob(host, kind, at, SpawnReason::Conversion) else {
                return;
            };
            let _ = skeleton.merge_nbt(host, data);
            let _ = entity.remove(host, RemovalReason::Discarded);
        }
    }
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// The player half of `AirCurrent.tickAffectedEntities`: a client moves its own player.
pub fn push_local_player(host: &mut dyn ClientHost) {
    let Some(player) = host.local_player() else { return };
    let abilities = player.abilities(host);
    let creative_flying = abilities.is_some_and(|a| a.flying && a.instabuild);
    if creative_flying || player.is_spectator(host).unwrap_or(false) {
        return;
    }
    let entity = player.entity();
    let (Some(bounds), Some(at)) = (entity.bounding_box(host), entity.position(host)) else {
        return;
    };
    let flows: Vec<(Pos, Flow)> = air()
        .flows
        .iter()
        .filter(|(p, f)| f.bounds(**p).is_some_and(|b| fan_entities::intersects(b, bounds)))
        .map(|(p, f)| (*p, f.clone()))
        .collect();
    if flows.is_empty() {
        return;
    }
    // The fans are in the Overworld; the client's own level decides whether this is it.
    let Some(level) = host.client_session().client_level() else { return };
    let sneaking = entity.is_shift_key_down(host).unwrap_or(false);
    let Some(mut velocity) = entity.velocity(host) else { return };
    for (pos, flow) in flows {
        if !block_string(host, level, pos).is_some_and(|s| s.starts_with(ID)) {
            continue;
        }
        let center = pos.map(|v| f64::from(v) + 0.5);
        velocity = fan_entities::movement(
            velocity, at, center, flow.direction(), flow.rpm, flow.distance, sneaking,
        );
    }
    host.set_local_player_velocity(velocity);
}

/// The particles of one client tick: the stream itself, and items being processed in it.
pub fn emit_particles(host: &mut dyn ClientHost) {
    let mut out: Vec<(ParticleOptions, [f64; 3], [f64; 3])> = Vec::new();
    {
        let Ok(mut st) = state().lock() else { return };
        let (Some(keys), Some(camera)) = (st.fan_particles, st.camera_pos) else { return };
        let near = |at: [f64; 3]| {
            (0..3).map(|i| (at[i] - f64::from(camera[i])).powi(2)).sum::<f64>() < 32.0 * 32.0
        };
        let processed = std::mem::take(&mut st.fan_puffs);
        let random = &mut st.fan_random;
        let mut air = air();
        for (puff, at, velocity) in air.extra.drain(..) {
            out.push((keys.options(puff), at, velocity));
        }
        let Air { flows, spawned, .. } = &mut *air;
        for (pos, flow) in flows.iter() {
            // `fanParticleDensity`
            if unit(random) >= 0.5 {
                continue;
            }
            let v = flow.facing.vector();
            let offset = if flow.pushing { 0.5 } else { f64::from(flow.distance) + 0.5 };
            let spread = [0; 3].map(|_| f64::from(unit(random) - 0.5) * 0.5);
            let at = std::array::from_fn(|i| {
                f64::from(pos[i]) + 0.5 + f64::from(v[i]) * offset + spread[i]
            });
            if near(at) {
                out.push((ParticleOptions::simple(keys.flow), at, [0.0; 3]));
                // Some are never ticked: the game limits how many it shows.
                if spawned.len() == 256 {
                    spawned.pop_front();
                }
                spawned.push_back((at, *pos));
            }
        }
        for (at, kind) in processed {
            if near(at) && random.next(8) == 0 {
                for (puff, at, velocity) in processing_puffs(kind, at, || unit(random)) {
                    out.push((keys.options(puff), at, velocity));
                }
            }
        }
    }
    for (options, at, velocity) in out {
        host.add_particle(&options, at, velocity);
    }
}

/// `FanProcessingType.spawnProcessingParticles`, once its one in eight chance came up.
fn processing_puffs(
    kind: ProcessingType,
    [x, y, z]: [f64; 3],
    mut random: impl FnMut() -> f32,
) -> Vec<(Puff, [f64; 3], [f64; 3])> {
    let rise = [0.0, 1.0 / 16.0, 0.0];
    match kind {
        ProcessingType::Blasting => vec![(Puff::LargeSmoke, [x, y + 0.25, z], rise)],
        ProcessingType::Smoking => vec![(Puff::Poof, [x, y + 0.25, z], rise)],
        ProcessingType::Haunting => {
            let d = [(1.0), (0.05), (1.0)].map(|s: f64| f64::from(random() - 0.5) * 2.0 * s);
            let length = d.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-6);
            let [dx, dy, dz] = d.map(|v| v / length * 0.15);
            let mut out = vec![(Puff::SoulFlame, [x + dx, y + dy + 0.45, z + dz], [0.0; 3])];
            if random() < 0.5 {
                out.push((Puff::Smoke, [x + dx, y + dy + 0.25, z + dz], [0.0; 3]));
            }
            out
        }
        ProcessingType::Splashing => [Puff::WaterDust, Puff::Spit]
            .into_iter()
            .map(|puff| {
                let dx = f64::from(random() - 0.5) * 0.5;
                let dz = f64::from(random() - 0.5) * 0.5;
                (puff, [x + dx, y + 0.5, z + dz], [0.0, 0.125, 0.0])
            })
            .collect(),
    }
}

/// `AirFlowParticle`. Its state holds the position of its fan.
pub struct AirFlowProvider;

fn mix(a: u32, b: u32, t: f32) -> [f32; 3] {
    [16, 8, 0].map(|shift| {
        let part = |c: u32| (c >> shift & 0xFF) as f32;
        (part(a) + (part(b) - part(a)) * t) / 255.0
    })
}

impl ParticleProvider for AirFlowProvider {
    fn tick(&self, p: &mut ModParticle) {
        // Every number a particle draws by chance comes from where and how old it is.
        let (at, age) = (p.position, f64::from(p.age));
        let noise = |salt: f64| {
            let dot = at[0] * 12.9898 + at[1] * 78.233 + at[2] * 37.719 + age * 4.1414 + salt;
            (dot.sin() * 43758.5453).rem_euclid(1.0) as f32
        };
        let mut air = air();
        if p.age <= 1 {
            let same = |a: &[f64; 3]| (0..3).all(|i| (a[i] - at[i]).abs() < 1e-3);
            let Some(i) = air.spawned.iter().position(|(a, _)| same(a)) else {
                p.removed = true;
                return;
            };
            if let Some((_, [x, y, z])) = air.spawned.remove(i) {
                p.state = [f64::from(x), f64::from(y), f64::from(z), 0.0];
            }
            p.lifetime = 40;
            p.size = 0.1 * (noise(1.0) * 0.5 + 0.5) * 2.0 * 0.75;
            p.rgba = [0xEE as f32 / 255.0, 0xEE as f32 / 255.0, 0xEE as f32 / 255.0, 0.25];
        }
        let fan = [0, 1, 2].map(|i| p.state[i] as i32);
        let Some(flow) = air.flows.get(&fan).filter(|_| p.age <= p.lifetime) else {
            p.removed = true;
            return;
        };
        let inside = flow.bounds(fan).is_some_and(|[low, high]| {
            (0..3).all(|i| at[i] >= low[i] - 0.25 && at[i] < high[i] + 0.25)
        });
        let axis = flow.facing.axis().index();
        let distance = (at[axis] - f64::from(fan[axis]) - 0.5).abs() - 0.5;
        let reach = f64::from(flow.distance);
        if !inside || distance > reach + 1.0 || distance < -0.25 {
            p.removed = true;
            return;
        }
        let speed = 0.125 * (reach - (distance - 1.0)) * 0.5;
        let velocity = flow.direction().map(|v| f64::from(v) * speed);

        // `selectSprite(index)` is `sprites.get(index, 8)`.
        let sprite = |index: i32| (index * 7 / 8) as u32;
        let kind = flow.type_at(distance as f32);
        let mut extra = Vec::new();
        let (color, alpha) = match kind {
            None => {
                let index = (distance / reach * 8.0) as i32 + (noise(2.0) * 4.0) as i32;
                p.frame = sprite(index.clamp(0, 7));
                ([0xEE as f32 / 255.0; 3], 0.25)
            }
            Some(kind) => {
                p.frame = sprite((noise(2.0) * 3.0) as i32);
                let mut chance = |salt: f64, one_in: f32, puff: Puff, slowed: f64| {
                    if noise(salt) < 1.0 / one_in {
                        extra.push((puff, at, velocity.map(|v| v * slowed)));
                    }
                };
                let t = noise(3.0);
                match kind {
                    ProcessingType::Blasting => {
                        chance(4.0, 32.0, Puff::Flame, 0.25);
                        chance(5.0, 16.0, Puff::Lava, 0.25);
                        (mix(0xFF4400, 0xFF8855, t), 0.5)
                    }
                    ProcessingType::Haunting => {
                        chance(4.0, 128.0, Puff::SoulFlame, 0.125);
                        chance(5.0, 32.0, Puff::Smoke, 0.125);
                        (mix(0x0, 0x126568, t), 1.0)
                    }
                    ProcessingType::Smoking => {
                        chance(4.0, 32.0, Puff::Smoke, 0.125);
                        chance(5.0, 32.0, Puff::LargeSmoke, 0.125);
                        (mix(0x0, 0x555555, t), 1.0)
                    }
                    ProcessingType::Splashing => {
                        chance(4.0, 32.0, Puff::Bubble, 0.125);
                        chance(5.0, 32.0, Puff::BubblePop, 0.125);
                        (mix(0x4499FF, 0x2277FF, t), 1.0)
                    }
                }
            }
        };
        p.rgba = [color[0], color[1], color[2], alpha];
        p.position = std::array::from_fn(|i| at[i] + velocity[i]);
        if air.extra.len() < 256 {
            air.extra.extend(extra);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stream_particle_finds_its_fan_where_it_started() {
        let (fan, at) = ([700, 64, -700], [701.5, 64.5, -699.5]);
        {
            let mut air = air();
            air.flows.insert(fan, flow(Dir::East, 256.0, 10.0));
            air.spawned.push_back((at, fan));
        }
        let mut p = ModParticle {
            position: at,
            previous: at,
            velocity: [0.1, 0.2, 0.0],
            age: 1,
            lifetime: 5,
            size: 1.0,
            rgba: [1.0; 4],
            frame: 0,
            removed: false,
            state: [0.0; 4],
        };
        AirFlowProvider.tick(&mut p);
        assert!(!p.removed && p.position[0] > at[0] + 0.5);
        p.age = 2;
        AirFlowProvider.tick(&mut p);
        assert!(!p.removed);
        air().flows.remove(&fan);
        p.age = 3;
        AirFlowProvider.tick(&mut p);
        assert!(p.removed);
    }

    fn flow(facing: Dir, rpm: f32, distance: f32) -> Flow {
        Flow { facing, pushing: fan::pushing(rpm, facing), rpm, distance, segments: Vec::new() }
    }

    #[test]
    fn the_stream_starts_at_the_face_of_the_fan() {
        let east = flow(Dir::East, 64.0, 2.5).bounds([1, 2, 3]).unwrap();
        assert_eq!(east, [[2.0, 2.0, 3.0], [4.5, 3.0, 4.0]]);
        let down = flow(Dir::Down, 64.0, 0.5).bounds([1, 2, 3]).unwrap();
        assert_eq!(down, [[1.0, 1.5, 3.0], [2.0, 2.0, 4.0]]);
        assert!(flow(Dir::Up, 64.0, 0.2).bounds([0; 3]).is_none());
    }

    #[test]
    fn turning_the_other_way_pulls() {
        assert_eq!(flow(Dir::East, 64.0, 3.0).direction(), [1, 0, 0]);
        assert_eq!(flow(Dir::East, -64.0, 3.0).direction(), [-1, 0, 0]);
        assert_eq!(flow(Dir::West, -64.0, 3.0).direction(), [-1, 0, 0]);
    }

    #[test]
    fn results_are_rolled_for_every_item_and_merged() {
        let outputs = &[("nugget", 9, 1.0), ("redstone", 1, 0.75)];
        let rolled = roll(outputs, 8, |_| 64, || 0.5);
        assert_eq!(rolled, [("nugget", 64), ("redstone", 8), ("nugget", 8)]);
        assert_eq!(roll(outputs, 1, |_| 64, || 0.9), [("nugget", 9)]);
        assert!(roll(&[("flint", 1, 0.25)], 4, |_| 64, || 0.9).is_empty());
    }

    #[test]
    fn recipe_tables_are_sorted() {
        for table in [SPLASHING, HAUNTING] {
            assert!(table.windows(2).all(|w| w[0].0 < w[1].0));
        }
    }

    #[test]
    fn eight_output_slots_and_no_more() {
        let item = |n| HeldItem { item_id: "a".into(), count: n };
        let mut slots = vec![item(60)];
        assert_eq!(add_to_slots(&mut slots, item(10), 64), 0);
        assert_eq!(slots.iter().map(|s| s.count).collect::<Vec<_>>(), [64, 6]);
        assert_eq!(add_to_slots(&mut slots, item(64 * 8), 64), 64 + 6);
    }
}
