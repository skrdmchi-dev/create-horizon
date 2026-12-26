//! `PeculiarBellBlock` and `HauntedBellBlock`, and the souls a Haunted Bell shows on dark ground:
//! `HauntedBellPulser`, `SoulPulseEffectHandler`, `SoulParticle` and `SoulBaseParticle`.
//!
//! Left out: bells that ring on moving structures.
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::belt_hooks::set_state;
use crate::dims::{self, PerLevel};
use crate::dir_from_api;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnels::horizontal_angle;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of};
use crate::package_entity::unit;
use crate::persistence::{int, put};
use crate::replace_prop_in_state_str as with;
use crate::tunnels::add;

pub const PECULIAR: &str = "create:peculiar_bell";
pub const HAUNTED: &str = "create:haunted_bell";
const MODELS: [&str; 2] = ["create:block/peculiar_bell", "create:block/haunted_bell"];

/// `SoulParticle`: 17 frames to appear, 16 in a loop, 20 to go.
const SOUL_FRAMES: usize = 53;
const BASE_FRAMES: usize = 8;

/// `RING_DURATION`, `RECHARGE_TICKS` and `EFFECT_TICKS`
const RING: i64 = 74;
const RECHARGE: i64 = 65;
const EFFECT: i64 = 20;

pub fn is(id: &str) -> bool {
    id == PECULIAR || id == HAUNTED
}

pub fn model_ids() -> Vec<String> {
    let mut ids: Vec<String> = MODELS.map(str::to_owned).to_vec();
    ids.extend((0..SOUL_FRAMES).map(|n| format!("create:block/soul/{n}")));
    ids.extend((0..BASE_FRAMES).map(|n| format!("create:block/soul_base/{n}")));
    ids
}

static PARTS: Mutex<Vec<Option<ModelRef>>> = Mutex::new(Vec::new());

pub fn resolve(get: impl Fn(&str) -> Option<ModelRef>) {
    if let Ok(mut parts) = PARTS.lock() {
        *parts = model_ids().iter().map(|id| get(id)).collect();
    }
}

fn part(index: usize) -> Option<ModelRef> {
    PARTS.lock().ok()?.get(index).copied().flatten()
}

/// `HauntedBellPulser.sendPulse`: where, and how far.
type Sent = (Pos, i32);

#[derive(Default)]
struct Level {
    /// Peculiar Bells that soul fire has just turned.
    converted: HashSet<Pos>,
    /// When each bell was rung.
    rung: HashMap<Pos, i64>,
    sent: Vec<Sent>,
    /// `WARMUP`: who holds a Haunted Bell, for how long.
    holding: HashMap<u128, i32>,
    // The client's:
    seen: HashMap<Pos, i64>,
    pulses: Vec<Pulse>,
    occupied: HashSet<Pos>,
    souls: Vec<Soul>,
}

/// Whether there is a bell for projectiles to hit.
pub static ANY: AtomicBool = AtomicBool::new(false);

static LEVELS: PerLevel<Option<Level>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

fn here<R>(f: impl FnOnce(&mut Level) -> R) -> R {
    f(LEVELS.lock().get_or_insert_default())
}

pub fn forget_world() {
    *LEVELS.lock() = None;
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

fn facing(state: &str) -> Dir {
    prop(state, "facing").and_then(dir).unwrap_or(Dir::North)
}

fn on_wall(state: &str) -> bool {
    prop(state, "attachment").is_some_and(|a| a.ends_with("_wall"))
}

/// The side it hangs from: `getConnectedDirection().getOpposite()`.
fn support(state: &str) -> Dir {
    match prop(state, "attachment") {
        Some("floor") => Dir::Down,
        Some("ceiling") => Dir::Up,
        _ => facing(state),
    }
}

/// `canRingFrom`
fn rings_from(state: &str, side: Dir, height: f64) -> bool {
    side.axis() != Axis::Y && height <= 0.8124 && (side.axis() == facing(state).axis()) != on_wall(state)
}

/// Whether a click rings it. Height is counted from the bottom of the block.
pub fn classify(state: &str, held: Option<&str>, sneaking: bool, side: Dir, height: f64) -> bool {
    is(id_of(state)) && (!sneaking || held.is_none()) && rings_from(state, side, height)
}

/// `AbstractBellBlock.ring`
pub fn ring(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, side: Dir, player: Option<u128>) {
    let Some(now) = level.game_time(&*host) else { return };
    let haunted = id_of(text) == HAUNTED;
    if haunted && here(|l| l.rung.get(&pos).is_some_and(|at| (0..RECHARGE).contains(&(now - at)))) {
        return;
    }
    let Some(entity) = host.block_entity(level, pos) else { return };
    here(|l| l.rung.insert(pos, now));
    let mut data = entity.data(&*host).unwrap_or_default();
    put(&mut data, "RungAt", Tag::Long(now));
    put(&mut data, "RungFrom", Tag::Int(side as i32));
    if haunted {
        put(&mut data, "EffectAt", Tag::Long(now));
        here(|l| l.sent.push((pos, 10)));
    }
    let _ = entity.replace_data(host, data);
    let middle = pos.map(|v| f64::from(v) + 0.5);
    let (sound, volume, pitch) =
        if haunted { ("create:haunted_bell_use", 4.0, 1.0) } else { ("create:peculiar_bell_use", 2.0, 0.94) };
    let _ = level.play_sound(host, sound, middle, SoundSource::Blocks, volume, pitch);
    let Some(player) = player else { return };
    if let Some(who) = host.player(player) {
        let _ = who.award_stat(host, StatType::Custom, "minecraft:bell_ring", 1);
    }
    if haunted {
        crate::advancements::give(host, vec![(player, "haunted_bell")]);
    }
}

/// `onProjectileHit`
pub fn hit(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, face: [i32; 3], at: [f64; 3], owner: Option<u128>) {
    let Some(text) = crate::belt_hooks::block_string(&*host, level, pos).filter(|t| is(id_of(t))) else { return };
    let Some(side) = Dir::from_vector(face) else { return };
    if rings_from(&text, side, at[1] - f64::from(pos[1])) {
        ring(host, level, pos, &text, side, owner);
    }
}

/// `hauntedBellCreatesPulse`
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let Some(now) = level.game_time(&*host) else { return };
    let mut holding = HashMap::new();
    for who in level.online_players(&*host).unwrap_or_default() {
        let main = who.selected_slot(&*host).map(|s| s as u32);
        let holds = who.inventory_slots(&*host).unwrap_or_default().iter().any(|(slot, stack)| {
            (Some(*slot) == main || *slot == 40)
                && crate::package_entity::item_id(&*host, stack.item()).as_deref() == Some(HAUNTED)
        });
        if !holds || who.is_spectator(&*host) == Some(true) {
            continue;
        }
        let left = here(|l| l.holding.get(&who.uuid()).copied()).unwrap_or(10);
        holding.insert(who.uuid(), (left - 1).max(0));
        if left <= 1
            && (left == 1 || now % 8 != 0)
            && let Some(pos) = who.entity().block_position(&*host)
        {
            here(|l| l.sent.push((pos, 3)));
        }
    }
    here(|l| l.holding = holding);
}

// ---------------------------------------------------------------------------------------------
// The client
// ---------------------------------------------------------------------------------------------

/// `SoulPulseEffect`
struct Pulse {
    ticks: i32,
    pos: Pos,
    distance: i32,
    added: Vec<Pos>,
}

const LAYER_TICKS: i32 = 6;

/// `getLayer`: the blocks at a distance, rounded.
fn layer(index: i32) -> Vec<Pos> {
    if !(0..11).contains(&index) {
        return Vec::new();
    }
    let reach = index + 1;
    let all = |v: i32| (-v..=v).collect::<Vec<_>>();
    let mut blocks = Vec::new();
    for x in all(reach) {
        for y in all(reach) {
            for z in all(reach) {
                let away = f64::from(x * x + y * y + z * z).sqrt().round() as i32;
                if away.max(1) == reach {
                    blocks.push([x, y, z]);
                }
            }
        }
    }
    blocks
}

impl Pulse {
    fn new((pos, distance): Sent) -> Self {
        Self { ticks: LAYER_TICKS * distance, pos, distance, added: Vec::new() }
    }

    fn finished(&self) -> bool {
        self.ticks <= -100
    }

    /// The blocks reached this tick. Layers without a spot are passed over at once.
    fn tick(&mut self, spot: impl Fn(Pos) -> bool) -> Vec<Pos> {
        self.ticks -= 1;
        if self.ticks < 0 || self.ticks % LAYER_TICKS != 0 {
            return Vec::new();
        }
        loop {
            let index = self.distance - self.ticks / LAYER_TICKS - 1;
            let spots: Vec<Pos> = layer(index).into_iter().map(|p| add(p, self.pos)).filter(|p| spot(*p)).collect();
            if !spots.is_empty() || self.ticks <= 0 {
                return spots;
            }
            self.ticks -= LAYER_TICKS;
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Start,
    Loop,
    End,
}

/// A `SoulParticle`, or the `SoulBaseParticle` below it.
#[derive(Clone, Debug)]
pub struct Soul {
    pub at: [f64; 3],
    pub base: bool,
    pub mirror: bool,
    /// The model, among the frames of its kind.
    frame: usize,
    stage: Stage,
    ticks: i32,
    age: i32,
    starts: i32,
    ends: i32,
    loops: i32,
    looped: i32,
}

impl Soul {
    fn new(at: [f64; 3], base: bool, mut random: impl FnMut() -> f64) -> Self {
        let mut spread = || (random() * 5.0 - 4.0) as i32;
        let (starts, ends) = (17 + spread(), 20 + spread());
        let loops = if base { (90.0 / (random() * 0.36 + 0.64)) as i32 } else { (1.0 + random() * 2.0) as i32 };
        Self { at, base, mirror: random() < 0.5, frame: 0, stage: Stage::Start, ticks: 0, age: 0, starts, ends, loops, looped: 0 }
    }

    /// False once it is over.
    fn tick(&mut self) -> bool {
        self.ticks += 1;
        if self.base {
            // `selectSpriteLoopingWithAge`, over 16 ticks.
            self.frame = ((self.ticks - 1) % 16) as usize * (BASE_FRAMES - 1) / 16;
            return self.ticks <= self.loops;
        }
        if self.ticks % 2 == 0 {
            self.age += 1;
        }
        let (frame, next) = match self.stage {
            Stage::Start => (self.age * 17 / self.starts, (self.age >= self.starts).then_some(Stage::Loop)),
            Stage::Loop => {
                let step = self.age % 16;
                self.looped += i32::from(step == 0);
                (17 + step, (self.looped > self.loops).then_some(Stage::End))
            }
            Stage::End => (33 + self.age * 20 / self.ends, None),
        };
        if (0..SOUL_FRAMES as i32).contains(&frame) {
            // `SpriteSet.get`
            self.frame = frame as usize * (SOUL_FRAMES - 1) / SOUL_FRAMES;
        }
        if let Some(next) = next {
            (self.stage, self.ticks, self.age) = (next, 0, 0);
        }
        self.stage != Stage::End || self.age < self.ends
    }

    pub fn model(&self) -> Option<ModelRef> {
        part(MODELS.len() + if self.base { SOUL_FRAMES } else { 0 } + self.frame)
    }
}

pub fn souls() -> Vec<Soul> {
    here(|l| l.souls.clone())
}

fn dark(host: &dyn ClientHost, level: LevelRef, pos: Pos) -> bool {
    level.brightness(host, LightLayer::Block, pos).is_some_and(|b| b < 1)
}

/// `canSpawnSoulAt`: where a zombie could stand.
fn spot(host: &dyn ClientHost, level: LevelRef, pos: Pos) -> bool {
    let below = add(pos, [0, -1, 0]);
    let free = |at: Pos| level.fluid_shape(host, at).is_some_and(|f| f.is_empty());
    let [x, y, z] = pos.map(f64::from);
    level.block_face_sturdy(host, below, BlockFace::Up, SupportType::Full) == Some(true)
        && free(pos)
        && free(add(pos, [0, 1, 0]))
        && level.has_collisions(host, [x + 0.4, y, z + 0.4, x + 0.6, y + 1.95, z + 0.6]) == Some(false)
}

/// `SoulPulseEffectHandler.tick`, and the souls themselves.
pub fn client_tick(host: &dyn ClientHost) {
    let Some(level) = host.client_session().client_level() else { return };
    let (mut pulses, mut occupied, mut souls) = here(|l| {
        let sent = std::mem::take(&mut l.sent);
        l.pulses.extend(sent.into_iter().map(Pulse::new));
        (std::mem::take(&mut l.pulses), std::mem::take(&mut l.occupied), std::mem::take(&mut l.souls))
    });
    souls.retain_mut(|soul| soul.tick() && dark(host, level, soul.at.map(|v| v.floor() as i32)));
    for pulse in &mut pulses {
        for pos in pulse.tick(|p| spot(host, level, p)) {
            if !occupied.insert(pos) {
                continue;
            }
            pulse.added.push(pos);
            if dark(host, level, pos) {
                let [x, y, z] = pos.map(f64::from);
                souls.push(Soul::new([x + 0.5, y + 0.5, z + 0.5], false, unit));
                souls.push(Soul::new([x + 0.5, y + 0.01, z + 0.5], true, unit));
            }
        }
    }
    for pulse in pulses.iter().filter(|p| p.finished()) {
        for pos in &pulse.added {
            occupied.remove(pos);
        }
    }
    pulses.retain(|p| !p.finished());
    here(|l| (l.pulses, l.occupied, l.souls) = (pulses, occupied, souls));
}

/// `BellRenderer.getSwingAngle`, in radians.
fn swing(time: f32) -> f32 {
    let t = time / 1.5;
    1.2 * (t / std::f32::consts::PI).sin() / (2.5 + t / 3.0)
}

fn long(data: &Compound, key: &str) -> Option<i64> {
    match data.get(&key.into()) {
        Some(Tag::Long(v)) => Some(*v),
        _ => None,
    }
}

// ---------------------------------------------------------------------------------------------
// The blocks
// ---------------------------------------------------------------------------------------------

pub fn register(registrar: &mut dyn Registrar) {
    let part: Arc<dyn BlockPart> = Arc::new(BellPart);
    for id in [PECULIAR, HAUNTED] {
        let kind = registrar.block_entity_type(id).blocks(&[id]).build();
        let _ = registrar.block_entity_part(&kind, BellEntity);
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_bell", Arc::clone(&part));
    }
}

fn api(side: Dir) -> BlockFace {
    match side {
        Dir::Up => BlockFace::Up,
        Dir::Down => BlockFace::Down,
        Dir::North => BlockFace::North,
        Dir::South => BlockFace::South,
        Dir::West => BlockFace::West,
        Dir::East => BlockFace::East,
    }
}

fn sturdy(level: &dyn LevelHost, pos: Pos, side: Dir, how: SupportType) -> bool {
    level.face_sturdy(add(pos, side.vector()), api(side.opposite()), how).unwrap_or(false)
}

/// `BellBlock.canSurvive`
fn holds(level: &dyn LevelHost, pos: Pos, text: &str) -> bool {
    let side = support(text);
    sturdy(level, pos, side, if side == Dir::Up { SupportType::Center } else { SupportType::Full })
}

/// What turns a Peculiar Bell above it into a Haunted Bell.
fn haunts(below: &str) -> bool {
    matches!(id_of(below), "minecraft:soul_fire" | "minecraft:soul_campfire")
}

/// `PeculiarBellBlock.tryConvert`
fn converted(level: &dyn LevelHost, pos: Pos, text: &str) -> Option<String> {
    let below = level.block_state(add(pos, [0, -1, 0])).and_then(|s| level.state_string(s))?;
    (haunts(&below) && id_of(text) == PECULIAR).then(|| text.replacen(PECULIAR, HAUNTED, 1))
}

struct BellPart;

impl BlockPart for BellPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::CanSurvive), Some(HookId::UpdateShape)]
    }

    /// `BellBlock.getStateForPlacement`
    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let at = event.context.pos;
        let pos = [at.x, at.y, at.z];
        let clicked = dir_from_api(event.context.face);
        let text = level.state_string(event.state)?;
        let make = |attachment: &str, facing: Dir| with(&with(&text, "attachment", attachment), "facing", facing.name());
        let ahead = match event.context.source {
            PlacementSource::Player { yaw, .. } => crate::horizontal_from_yaw(yaw),
            _ => Dir::North,
        };
        let found = if clicked.axis() == Axis::Y {
            Some(make(if clicked == Dir::Down { "ceiling" } else { "floor" }, ahead)).filter(|s| holds(level, pos, s))
        } else {
            let both = [clicked, clicked.opposite()].iter().all(|d| sturdy(level, pos, *d, SupportType::Full));
            let wall = make(if both { "double_wall" } else { "single_wall" }, clicked.opposite());
            let below = sturdy(level, pos, Dir::Down, SupportType::Full);
            let other = make(if below { "floor" } else { "ceiling" }, clicked.opposite());
            [wall, other].into_iter().find(|s| holds(level, pos, s))
        };
        let Some(found) = found else { return Some(None) };
        let turned = converted(level, pos, &found);
        if turned.is_some() {
            here(|l| l.converted.insert(pos));
        }
        Some(level.block_state_id(&turned.unwrap_or(found)))
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let text = level.state_string(event.state)?;
        Some(holds(level, [event.pos.x, event.pos.y, event.pos.z], &text))
    }

    /// `BellBlock.updateShape`
    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let mut text = level.state_string(event.state)?;
        let old = text.clone();
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let side = dir_from_api(event.direction);
        let double = prop(&text, "attachment") == Some("double_wall");
        if support(&text) == side && !double && !holds(&*level, pos, &text) {
            return level.block_state_id("minecraft:air");
        }
        if on_wall(&text) && facing(&text).axis() == side.axis() {
            let there = sturdy(&*level, pos, side, SupportType::Full);
            if double && !there {
                text = with(&with(&text, "attachment", "single_wall"), "facing", side.opposite().name());
            } else if !double && support(&text).opposite() == side && there {
                text = with(&text, "attachment", "double_wall");
            }
        }
        (text != old).then(|| level.block_state_id(&text))?
    }
}

struct BellEntity;

impl BlockPart for BellEntity {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[]
    }
}

impl BlockEntityPart for BellEntity {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntityUpdateTag),
            Some(HookId::BlockEntitySubmit),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= is(event.block);
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= is(event.block);
    }

    fn block_entity_update_tag(&self, event: &mut BlockEntityUpdateTagEvent<'_>) -> Option<Compound> {
        Some(event.entity.data_view().nbt().clone())
    }

    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let (Some(level), Some(pos)) = (entity.level(&*host), entity.position(&*host)) else { return };
        let _in = dims::at(&*host);
        let Some(text) = crate::belt_hooks::block_string(&*host, level, pos) else { return };
        ANY.store(true, Ordering::Relaxed);
        let Some(now) = level.game_time(&*host) else { return };
        // `PeculiarBellBlock.updateShape`: written from there, the new bell gets no block entity.
        let below = crate::belt_hooks::block_string(&*host, level, add(pos, [0, -1, 0]));
        if id_of(&text) == PECULIAR && below.is_some_and(|b| haunts(&b)) {
            here(|l| l.converted.insert(pos));
            set_state(host, level, pos, &text.replacen(PECULIAR, HAUNTED, 1));
            return;
        }
        // `HauntedBellBlock.onPlace`
        if id_of(&text) == HAUNTED {
            let mut data = entity.data(&*host).unwrap_or_default();
            let turned = here(|l| l.converted.remove(&pos));
            if turned || long(&data, "EffectAt").is_none() {
                put(&mut data, "EffectAt", Tag::Long(now));
                if turned {
                    put(&mut data, "ConvertedAt", Tag::Long(now));
                    let middle = pos.map(|v| f64::from(v) + 0.5);
                    let sound = "create:haunted_bell_convert";
                    let _ = level.play_sound(host, sound, middle, SoundSource::Blocks, 1.0, 1.0);
                }
                let _ = entity.replace_data(host, data);
            }
        }
        // `neighborChanged`
        let signal = level.has_neighbor_signal(&*host, pos);
        if signal != (prop(&text, "powered") == Some("true")) {
            let text = with(&text, "powered", if signal { "true" } else { "false" });
            set_state(host, level, pos, &text);
            if signal {
                let facing = facing(&text);
                let from = if on_wall(&text) { facing.clockwise(Axis::Y) } else { facing };
                ring(host, level, pos, &text, from, None);
            }
        }
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let _in = dims::at(&*host);
        let pos = event.pos;
        let data = event.entity.data_view().nbt();
        let now = host.client_session().client_level().and_then(|l| l.game_time(&*host));
        let Some(now) = now else { return };
        let since = |key: &str| long(data, key).map(|at| now - at);
        let turned = long(data, "ConvertedAt").unwrap_or(i64::MIN);
        let first = here(|l| l.seen.insert(pos, turned)) != Some(turned);
        let key = |f: fn(&crate::CreateState) -> Option<ParticleKey>| crate::state().lock().ok().and_then(|st| f(&st));
        // `spawnConversionParticles`
        if first
            && since("ConvertedAt").is_some_and(|t| t.abs() < 20)
            && let Some(flame) = key(|st| st.soul_flame_particle_key)
        {
            for _ in 0..15 + (unit() * 10.0) as i32 {
                let pitch = (unit() * 120.0 - 90.0).to_radians();
                let yaw = (unit() * 360.0).to_radians();
                let speed = unit() * 0.1 + 0.1;
                let way = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
                let middle = pos.map(|v| f64::from(v) + 0.5);
                host.add_particle(&ParticleOptions::simple(flame), middle, way.map(|v| v * speed));
            }
        }
        // `HauntedBellBlockEntity.tick`
        if since("EffectAt").is_some_and(|t| (0..EFFECT).contains(&t)) && unit() <= 0.25 {
            let [x, y, z] = pos.map(f64::from);
            if let Some(soul) = key(|st| st.soul_particle_key) {
                let drift = [unit() * 0.04 - 0.02, 0.1, unit() * 0.04 - 0.02];
                host.add_particle(&ParticleOptions::simple(soul), [x + unit(), y + 0.5, z + unit()], drift);
            }
            if unit() * 0.4 + unit() > 0.9 {
                let at = [x + 0.5, y + 0.5, z + 0.5];
                let pitch = 0.6 + unit() as f32 * 0.4;
                let sound = SoundPlay::at("minecraft:particle.soul_escape", SoundSource::Blocks, at);
                let _ = host.play_local_sound(&sound.with_volume(0.6).with_pitch(pitch), 0);
            }
        }
    }

    /// `BellRenderer.renderSafe`
    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let Some(text) = host.block_state_string(event.state) else { return };
        let data = event.entity.data_view().nbt();
        let draw = &mut *event.draw;
        let time = long(data, "RungAt").map(|at| (draw.game_time() - at) as f32 + draw.partial());
        if let Some(time) = time.filter(|t| (0.0..RING as f32).contains(t)) {
            let from = int(data, "RungFrom").unwrap_or(0);
            let from = [Dir::North, Dir::South, Dir::West, Dir::East].into_iter().find(|d| *d as i32 == from);
            let around = from.unwrap_or(Dir::North).clockwise(Axis::Y).opposite().vector().map(|v| v as f32);
            draw.rotate_about(around, swing(time).to_degrees(), [0.5; 3]);
        }
        let turn = horizontal_angle(facing(&text)) + if on_wall(&text) { 90.0 } else { 0.0 };
        draw.rotate_about([0.0, 1.0, 0.0], turn, [0.5; 3]);
        if let Some(model) = part(usize::from(id_of(&text) == HAUNTED)) {
            let _ = draw.terrain_model_colored(model, TerrainModelOptions::default(), 0xFFFF_FFFF);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bell_rings_from_its_open_sides() {
        let floor = "create:peculiar_bell[attachment=floor,facing=north,powered=false]";
        assert!(rings_from(floor, Dir::South, 0.5) && !rings_from(floor, Dir::East, 0.5));
        let wall = "create:haunted_bell[attachment=single_wall,facing=north,powered=false]";
        assert!(rings_from(wall, Dir::West, 0.5) && !rings_from(wall, Dir::North, 0.5));
        assert!(!rings_from(floor, Dir::South, 0.9) && !rings_from(floor, Dir::Up, 0.5));
        assert!(!classify(floor, Some("minecraft:stone"), true, Dir::South, 0.5));
    }

    #[test]
    fn a_pulse_spreads_layer_by_layer_once() {
        let mut pulse = Pulse::new(([0; 3], 3));
        let mut seen = Vec::new();
        let mut when = Vec::new();
        for tick in 1..200 {
            let spots = pulse.tick(|p| p[1] == 0);
            if !spots.is_empty() {
                when.push(tick);
            }
            seen.extend(spots);
        }
        assert_eq!(when, [6, 12, 18]);
        let count = seen.len();
        seen.sort_unstable();
        seen.dedup();
        assert_eq!(seen.len(), count);
        assert!(pulse.finished());
    }

    #[test]
    fn a_soul_appears_loops_and_goes() {
        let mut soul = Soul::new([0.0; 3], false, || 0.9);
        assert_eq!((soul.starts, soul.ends, soul.loops), (17, 20, 2));
        let mut frames = vec![];
        while soul.tick() {
            frames.push(soul.frame);
        }
        assert!(frames.iter().max() == Some(&51) && frames.len() > 100 && frames.len() < 200, "{}", frames.len());
    }
}
