//! `PackageEntity`, `PackageRenderer`, and what `PackageItem` does in a hand.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use mod_api::{
    AttachmentCodec, AttachmentType, CanFitInsideContainerItemsEvent, ClientHost, Compound,
    EntityPart, EntityRef, CrosshairTarget, EntitySpawn, InteractionAttempt, InteractionKey, InteractionKeyMappingTriggeredEvent, ModelInstance, Overlay, WorldDrawContext, GeneralEntityCategory,
    GeneralEntityTickEvent, GeneralSavePolicy, Hand, Holder, Host, HostSide, InteractionResult, ItemPart, ItemStack,
    LevelRef, ModelRef, MoveCause, ParticleOptions, Registrar, ReleaseUsingEvent, ServerHost, SoundSource,
    SpawnBody, Text, TooltipEvent, UseAnimation, UseAnimationEvent, UseDurationEvent, UseItemEvent, UseOnEvent,
};

use crate::belt_hooks::{block_string, to_item};
use crate::dims::{self, PerLevel};
use crate::engine::kinetics::Pos;
use crate::packages;

pub const KIND: &str = "create:package";
/// `insertionDelay`: how long a package takes to line up with a machine.
const DELAY: i32 = 30;
const HEALTH: f32 = 5.0;

type Vec3 = [f64; 3];

#[derive(Clone)]
struct Package {
    stack: ItemStack,
    id: String,
    delay: i32,
    health: f32,
    age: u32,
    on_ground: bool,
    /// Turning this kind of entity is refused, so it is kept here.
    yaw: f32,
    /// Feet and yaw at the last two ticks of the machines.
    was: (Vec3, f32),
    now: (Vec3, f32),
}

impl Package {
    fn new(stack: ItemStack, id: String, at: Vec3, yaw: f32) -> Self {
        Self { stack, id, delay: DELAY, health: HEALTH, age: 0, on_ground: false, yaw, was: (at, yaw), now: (at, yaw) }
    }

    fn shown(&self, partial: f32) -> (Vec3, f32) {
        let ((a, from), (b, to)) = (self.was, self.now);
        let turn = (to - from + 540.0).rem_euclid(360.0) - 180.0;
        (std::array::from_fn(|i| a[i] + (b[i] - a[i]) * f64::from(partial)), from + turn * partial)
    }
}

/// What a player did to a package.
enum Click {
    Hit,
    Take(Hand),
}

#[derive(Default)]
struct Packages {
    /// Those in the world, by the id both sides use.
    live: HashMap<u32, Package>,
    /// Those whose turn to move it is.
    due: Vec<EntityRef>,
    /// Dropped items that become packages: `hasCustomEntity`.
    dropped: Vec<(Vec3, Vec3, ItemStack)>,
    /// Clicks for the server's next tick: the package, the player's id and what they did.
    clicks: Vec<(u32, u128, Click)>,
    partial: f32,
    models: HashMap<String, ModelRef>,
    particle: Option<mod_api::ParticleKey>,
    random: u32,
}

static PACKAGES: PerLevel<Option<Packages>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

fn with<R>(f: impl FnOnce(&mut Packages) -> R) -> R {
    let mut all = PACKAGES.lock();
    f(all.get_or_insert_default())
}

/// The package itself, saved with its entity.
static BOX: AttachmentType<Compound> = AttachmentType {
    namespace: "create",
    name: "package_box",
    default: Compound::new,
    codec: Some(AttachmentCodec { encode: |c| Ok(c.clone()), decode: |c| Ok(c.clone()) }),
    copy_on_death: false,
    sync: false,
};

pub fn forget_world() {
    with(|p| {
        p.live.clear();
        p.due.clear();
        p.dropped.clear();
        p.clicks.clear();
    });
}

pub fn is(entity: EntityRef) -> bool {
    with(|p| p.live.contains_key(&entity.id()))
}

fn random(bound: u32) -> u32 {
    with(|p| {
        let mut x = if p.random == 0 { 0x2545_F491 } else { p.random };
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        p.random = x;
        x % bound.max(1)
    })
}

/// Without the mod's state, which may be in use.
pub fn item_id(host: &dyn Host, key: mod_api::ItemKey) -> Option<String> {
    Some(key.id(host)).filter(|id| !id.is_empty())
}

pub fn unit() -> f64 {
    f64::from(random(10_000)) / 10_000.0
}

pub fn register(registrar: &mut dyn Registrar) {
    let made = registrar.declare_general_entity(
        "package", GeneralEntityCategory::Misc, 0.75, 0.75, GeneralSavePolicy::Save, true, 160, 3, 1, &[],
    );
    if let Err(error) = made {
        eprintln!("[create] no package entity: {error:?}");
    }
    registrar.attach_entity_part(KIND, "create_package", Arc::new(PackagePart));
    let part: Arc<dyn ItemPart> = Arc::new(PackageItemPart);
    for id in packages::all() {
        let key = registrar.item_key(id);
        registrar.attach_item_part(key, "create_package", Arc::clone(&part));
    }
    let particle = registrar.particle_key("minecraft:item");
    dims::each(|| with(|p| p.particle = Some(particle)));
}

pub fn set_models(mut find: impl FnMut(&str) -> Option<ModelRef>) {
    let models: HashMap<_, _> = packages::all().filter_map(|id| Some((id.to_owned(), find(id)?))).collect();
    dims::each(|| with(|p| p.models = models.clone()));
}

/// `PackageRenderer`: the game keeps a mod's own entities from its window, so they are drawn here.
pub fn draw(host: &dyn ClientHost, partial: f32, draw: &mut dyn WorldDrawContext) {
    let level = host.client_session().client_level();
    let mut copies: HashMap<ModelRef, Vec<ModelInstance>> = HashMap::new();
    with(|p| {
        p.partial = partial;
        for package in p.live.values() {
            let Some(&model) = p.models.get(&package.id) else { continue };
            let (at, yaw) = package.shown(partial);
            let light = crate::render::sample_light(host, level, [at[0], at[1] + 0.25, at[2]].map(|c| c.floor() as i32));
            let copy = ModelInstance::new(at, turned(yaw), u32::MAX, light, Overlay::NONE);
            copies.entry(model).or_default().push(copy);
        }
    });
    for (model, copies) in copies {
        let _ = draw.draw_model_instances(model, &copies);
    }
}

/// `renderBox`, from the feet.
fn turned(yaw: f32) -> [f32; 12] {
    let (sin, cos) = (-(yaw + 90.0)).to_radians().sin_cos();
    [cos, 0.0, sin, -0.5 * (cos + sin), 0.0, 1.0, 0.0, 0.0, -sin, 0.0, cos, 0.5 * (sin - cos)]
}

/// How far along `ray` the box is.
fn hit(from: Vec3, ray: Vec3, [low, high]: [Vec3; 2]) -> Option<f64> {
    let (mut near, mut far) = (0.0_f64, f64::INFINITY);
    for i in 0..3 {
        if ray[i].abs() < 1e-9 {
            if from[i] < low[i] || from[i] > high[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((low[i] - from[i]) / ray[i], (high[i] - from[i]) / ray[i]);
        near = near.max(a.min(b));
        far = far.min(a.max(b));
    }
    (near <= far).then_some(near)
}

/// The package under the crosshair.
fn aimed(host: &dyn ClientHost) -> Option<u32> {
    let player = host.local_player()?;
    let eye = player.entity().eye_position(host)?;
    let ray = look(player.entity().rotation(host)?);
    let mut reach = if player.is_creative(host) == Some(true) { 5.0 } else { 3.0 };
    let far = |to: Vec3| (0..3).map(|i| (to[i] - eye[i]).powi(2)).sum::<f64>().sqrt();
    match crate::contraptions::crosshair(host) {
        Some(CrosshairTarget::Block { hit, .. }) => reach = far(hit.point).min(reach),
        Some(CrosshairTarget::Entity { entity, .. }) => {
            let its = entity.bounding_box(host).and_then(|b| hit(eye, ray, b));
            reach = its.unwrap_or(reach).min(reach);
        }
        _ => {}
    }
    with(|p| {
        let at = |b: &Package| hit(eye, ray, around(&b.id, b.shown(p.partial).0));
        let near = p.live.iter().filter_map(|(id, b)| Some((*id, at(b)?))).filter(|(_, d)| *d <= reach);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
    })
}

/// A click of the attack or use key. True: it was on a package, and nothing else gets it.
pub fn click(host: &dyn ClientHost, event: &mut InteractionKeyMappingTriggeredEvent) -> bool {
    if !matches!(event.key, InteractionKey::Attack | InteractionKey::Use) {
        return false;
    }
    let Some(player) = host.local_player() else { return false };
    if player.is_spectator(host) == Some(true) {
        return false;
    }
    let Some(package) = aimed(host) else { return false };
    let click = if event.key == InteractionKey::Attack {
        Click::Hit
    } else {
        let slots = player.inventory_slots(host).unwrap_or_default();
        let held = |hand| {
            let slot = hand_slot(host, player, hand);
            slots.iter().find(|(s, i)| Some(*s) == slot && i.count() > 0).map(|(_, stack)| stack)
        };
        match (held(Hand::Main), held(Hand::Off)) {
            (None, _) => Click::Take(Hand::Main),
            // Food is eaten and a package drawn back, whatever is in front.
            (Some(stack), _) if mod_api::ItemResource::of(stack).use_duration(host).unwrap_or(0) > 0 => return false,
            (_, None) => Click::Take(Hand::Off),
            _ => {
                event.swing_hand = false;
                return true;
            }
        }
    };
    event.swing_hand = event.attempt == InteractionAttempt::Press;
    // Holding the attack key down does not hit again; holding the use key does.
    if event.swing_hand || event.key == InteractionKey::Use {
        with(|p| p.clicks.push((package, player.uuid(), click)));
    }
    true
}

// ---------------------------------------------------------------------------------------------
// In the world
// ---------------------------------------------------------------------------------------------

fn spawn(
    host: &mut dyn ServerHost,
    level: LevelRef,
    at: Vec3,
    velocity: Vec3,
    stack: ItemStack,
    yaw: f32,
) -> Option<EntityRef> {
    let id = item_id(&*host, stack.item()).filter(|id| packages::is_package(id))?;
    let saved = stack.to_saved_nbt(&*host)?;
    let mut spawn = EntitySpawn::new(SpawnBody::General);
    spawn.velocity = velocity;
    spawn.rotation = Some([yaw, 0.0]);
    let entity = level.spawn_entity(host, KIND, at, &spawn);
    let Some(entity) = entity else {
        eprintln!("[create] could not put a package at {at:?}");
        return None;
    };
    let _ = BOX.set(host, Holder::Entity(entity.id()), saved);
    let package = Package::new(stack, id, at, yaw);
    resize(host, entity, &package.id);
    with(|p| p.live.insert(entity.id(), package));
    Some(entity)
}

fn around(id: &str, at: Vec3) -> [Vec3; 2] {
    let [width, height] = packages::size(id).map(|v| f64::from(v) / 16.0);
    let half = width / 2.0;
    [[at[0] - half, at[1], at[2] - half], [at[0] + half, at[1] + height, at[2] + half]]
}

/// `getDefaultDimensions`
fn resize(host: &mut dyn ServerHost, entity: EntityRef, id: &str) {
    let [width, height] = packages::size(id).map(|v| f64::from(v) / 16.0);
    let _ = entity.set_dimensions(host, width, height);
}

/// `Item.hasCustomEntity`: a package never lies around as an item. True: keep the item out.
pub fn replaces(host: &mut dyn ServerHost, entity: u32, at: Vec3) -> bool {
    let entity = host.entity(entity);
    let Some(item) = entity.and_then(|e| host.item_entity(e)) else { return false };
    let Some(stack) = item.stack(&*host) else { return false };
    let package = |id: String| packages::is_package(&id);
    if !item_id(&*host, stack.item()).is_some_and(package) {
        return false;
    }
    // `verifyInitialEntity`: what `/give` shows for a moment.
    if item.pickup_delay(&*host) != Some(32767) {
        let velocity = entity.and_then(|e| e.velocity(&*host)).unwrap_or_default();
        with(|p| p.dropped.push((at, velocity.map(|v| v * 1.5), stack)));
    }
    true
}

pub fn left(entity: u32) {
    with(|p| p.live.remove(&entity));
}

/// Lets a package fall from `at`.
pub fn drop_at(at: Vec3, package: ItemStack) {
    with(|p| p.dropped.push((at, [0.0; 3], package)));
}

/// Turns the dropped ones into entities.
pub fn spawn_dropped(host: &mut dyn ServerHost, level: LevelRef) {
    for (at, velocity, stack) in with(|p| std::mem::take(&mut p.dropped)) {
        let mut yaw = unit() as f32 * 360.0;
        let above = [at[0], at[1] + 0.5, at[2]].map(|v| v.floor() as i32);
        let chute = |s: String| s.starts_with("create:chute") || s.starts_with("create:smart_chute");
        if block_string(&*host, level, above).is_some_and(chute) {
            yaw = (yaw as i32 / 90 * 90) as f32;
        }
        spawn(host, level, at, velocity, stack, yaw);
    }
}

struct PackagePart;

#[mod_api::horizon_mod]
impl EntityPart for PackagePart {
    fn general_entity_tick(&self, host: &mut dyn ServerHost, event: &mut GeneralEntityTickEvent<'_>) {
        // Out of the world for the length of this call, it cannot be moved yet.
        if event.kind == KIND {
            let _in = dims::at(&*host);
            with(|p| p.due.push(event.entity));
        }
    }
}

/// The entity's package, read from the save the first time.
fn known(host: &mut dyn ServerHost, entity: EntityRef) -> Option<Package> {
    if let Some(known) = with(|p| p.live.get(&entity.id()).cloned()) {
        return Some(known);
    }
    let saved = BOX.get_existing(host, Holder::Entity(entity.id())).ok().flatten()?;
    let stack = ItemStack::from_saved_nbt(&*host, &saved)?;
    let id = item_id(&*host, stack.item()).filter(|id| packages::is_package(id))?;
    let (at, yaw) = (entity.position(&*host)?, entity.rotation(&*host)?[0]);
    let package = Package::new(stack, id, at, yaw);
    resize(host, entity, &package.id);
    with(|p| p.live.insert(entity.id(), package.clone()));
    Some(package)
}

/// `LivingEntity.travel` without anyone steering: what is left of the speed after a move.
fn slowed(velocity: Vec3, wanted: Vec3, moved: Vec3, on_ground: bool, slip: f64) -> Vec3 {
    let mut v = velocity;
    for i in 0..3 {
        if (wanted[i] - moved[i]).abs() > 1e-5 {
            v[i] = 0.0;
        }
    }
    let across = if on_ground { slip * 0.91 } else { 0.91 };
    [v[0] * across, (v[1] - 0.08) * 0.98, v[2] * across]
}

/// Whether it pushes what it walks into.
fn walks(host: &dyn Host, entity: EntityRef) -> bool {
    let kind = entity.kind(host);
    kind.is_some_and(|k| {
        k.category(host).is_some_and(|c| c != mod_api::MobCategory::Misc)
            || matches!(k.id(host).as_str(), "minecraft:player" | "minecraft:villager" | "minecraft:iron_golem")
    })
}

/// `Entity.push`, twice: each of the two asks for it every tick.
fn push(from: Vec3, to: Vec3) -> [f64; 2] {
    let (x, z) = (to[0] - from[0], to[2] - from[2]);
    let far = x.abs().max(z.abs());
    if far < 0.01 {
        return [0.0; 2];
    }
    let far = far.sqrt();
    let by = 2.0 * 0.05 / far * (1.0 / far).min(1.0);
    [x * by, z * by]
}

fn overlaps(a: [Vec3; 2], b: [Vec3; 2]) -> bool {
    (0..3).all(|i| a[0][i] < b[1][i] && b[0][i] < a[1][i])
}

pub fn tick_all(host: &mut dyn ServerHost) {
    for entity in with(|p| std::mem::take(&mut p.due)) {
        // It may have gone since.
        if entity.position(&*host).is_some() {
            tick(host, entity);
        }
    }
}

fn tick(host: &mut dyn ServerHost, entity: EntityRef) {
    let Some(mut package) = known(host, entity) else {
        let _ = entity.discard(host);
        return;
    };
    let (Some(level), Some(at), Some(mut v)) =
        (entity.level(&*host), entity.position(&*host), entity.velocity(&*host))
    else {
        return;
    };
    package.age += 1;
    package.delay = (package.delay + 1).min(DELAY);
    let around = |at: Vec3| around(&package.id, at);
    let body = around(at);

    // `pushEntities`, and the packages this one can stand on.
    let mut floor = f64::NEG_INFINITY;
    let reach = [body[0].map(|c| c - 0.2), body[1].map(|c| c + 0.2)];
    let reach = [[reach[0][0], body[0][1] + v[1].min(0.0) - 0.2, reach[0][2]], reach[1]];
    for other in level.entities_in(&*host, reach[0], reach[1]).unwrap_or_default() {
        if other == entity || host.item_entity(other).is_some() {
            continue;
        }
        let (Some(there), Some(its)) = (other.bounding_box(&*host), other.position(&*host)) else { continue };
        let boxed = is(other);
        let under = [[body[0][0], there[0][1], body[0][2]], [body[1][0], there[1][1], body[1][2]]];
        if boxed && there[1][1] < body[0][1] + 0.125 && overlaps(under, there) {
            floor = floor.max(there[1][1]);
        } else if overlaps(body, there)
            && (if boxed { there[0][1] < body[1][1] } else { there[0][1] <= body[0][1] })
            && (boxed || walks(&*host, other))
        {
            let [x, z] = push(its, at);
            v[0] += x;
            v[2] += z;
        }
    }

    let v = v.map(|c| if c.abs() < 0.003 { 0.0 } else { c });
    let mut wanted = v;
    let stacked = body[0][1] + wanted[1] <= floor;
    if stacked {
        wanted[1] = floor - body[0][1];
    }
    let slip = {
        let below = [at[0], at[1] - 0.500_001, at[2]].map(|c| c.floor() as i32);
        match block_string(&*host, level, below).as_deref().map(|s| s.split('[').next().unwrap_or(s)) {
            Some("minecraft:ice" | "minecraft:packed_ice" | "minecraft:frosted_ice") => 0.98,
            Some("minecraft:blue_ice") => 0.989,
            Some("minecraft:slime_block") => 0.8,
            _ => 0.6,
        }
    };
    let was_on_ground = package.on_ground;
    // `teleport_to` and `move_self` leave this kind of entity where it is.
    let Some(moved) = entity.displace(host, wanted, MoveCause::SelfMovement) else { return };
    let now: Vec3 = std::array::from_fn(|i| at[i] + moved[i]);
    let landed = stacked || wanted[1] < 0.0 && moved[1] > wanted[1] + 1e-5;
    let mut left = slowed(v, wanted, moved, was_on_ground, slip);
    if stacked {
        left[1] = 0.0;
    }
    let _ = entity.set_velocity(host, left);

    // `onInsideBlock`, lava and fire.
    let body = around(now);
    let (low, high) = (body[0].map(|c| (c + 0.001).floor() as i32), body[1].map(|c| (c - 0.001).floor() as i32));
    let (mut wet, mut hot) = (false, entity.is_on_fire(&*host) == Some(true) && package.age % 20 == 0);
    for x in low[0]..=high[0] {
        for y in low[1]..=high[1] {
            for z in low[2]..=high[2] {
                let block = block_string(&*host, level, [x, y, z]).unwrap_or_default();
                wet |= block.starts_with("minecraft:water[") || block.contains("waterlogged=true");
                hot |= block.starts_with("minecraft:lava") || block.starts_with("minecraft:fire");
            }
        }
    }
    if hot {
        package.health -= 0.15;
    }
    if now[1] < -128.0 {
        let _ = entity.discard(host);
        return;
    }
    package.on_ground = landed;
    let done = wet || package.health <= 0.5;
    with(|p| p.live.insert(entity.id(), package));
    if done {
        destroy(host, entity);
    }
}

/// `PACKAGE_POP`
fn pop_sound(host: &mut dyn ServerHost, level: LevelRef, at: Vec3) {
    for (name, volume, pitch) in
        [("minecraft:block.chiseled_bookshelf.break", 0.75, 1.0), ("minecraft:block.wool.break", 0.25, 1.15)]
    {
        let _ = level.play_sound(host, name, at, SoundSource::Blocks, volume, pitch);
    }
}

/// The entity a spawn egg makes: `SpawnEggItem` leaves the package as a mob.
fn hatch(host: &mut dyn ServerHost, level: LevelRef, at: Vec3, item: &ItemStack) -> bool {
    let id = item_id(&*host, item.item()).unwrap_or_default();
    let Some(kind) = id.strip_suffix("_spawn_egg") else { return false };
    let mut spawn = EntitySpawn::new(SpawnBody::Living { reason: mod_api::SpawnReason::SpawnItemUse });
    spawn.rotation = Some([unit() as f32 * 360.0, 0.0]);
    level.spawn_entity(host, kind, at, &spawn).is_some()
}

/// `destroy` and `dropAllDeathLoot`
pub fn destroy(host: &mut dyn ServerHost, entity: EntityRef) {
    let Some(package) = known(host, entity) else { return };
    let (Some(level), Some(at)) = (entity.level(&*host), entity.position(&*host)) else { return };
    if !entity.discard(host) {
        return;
    }
    left(entity.id());
    let middle = [at[0], at[1] + f64::from(packages::size(&package.id)[1]) / 32.0, at[2]];
    if let Some(key) = with(|p| p.particle) {
        let options = ParticleOptions::item_stack(key, package.stack.clone());
        let _ = level.send_particles(host, &options, None, middle, [0.25; 3], 0.06, 1);
    }
    pop_sound(host, level, at);
    for stack in packages::contents(&*host, &package.stack) {
        let Some(mut item) = to_item(&stack) else { continue };
        if hatch(host, level, at, &item) && (stack.count == 1 || item.set_count(stack.count - 1).is_err()) {
            continue;
        }
        let _ = level.spawn_item(host, at[0], at[1], at[2], item, 0);
    }
}

/// What the players clicked since the last tick.
pub fn answer_clicks(host: &mut dyn ServerHost) {
    for (id, player, click) in with(|p| std::mem::take(&mut p.clicks)) {
        let (Some(entity), Some(player)) = (host.entity(id), host.player(player)) else { continue };
        match click {
            Click::Hit => destroy(host, entity),
            Click::Take(hand) => {
                pick_up(host, entity, player, hand);
            }
        }
    }
}

/// `interact`: an empty hand picks it up.
fn pick_up(host: &mut dyn ServerHost, entity: EntityRef, player: mod_api::PlayerRef, hand: Hand) -> Option<()> {
    let package = known(host, entity)?;
    let slot = hand_slot(&*host, player, hand)?;
    let slots = player.inventory_slots(&*host)?;
    if slots.iter().any(|(s, stack)| *s == slot && stack.count() > 0) {
        return None;
    }
    let (level, at) = (entity.level(&*host)?, entity.position(&*host)?);
    // Out of the world first, so that it is never in both places.
    if !entity.discard(host) {
        return None;
    }
    left(entity.id());
    if player.set_inventory_slot(host, slot, Some(package.stack.clone())).is_err() {
        spawn(host, level, at, [0.0; 3], package.stack, package.now.1);
        return None;
    }
    let pitch = 0.75 + unit() as f32;
    let _ = level.play_sound(host, "minecraft:entity.item.pickup", at, SoundSource::Players, 0.2, pitch);
    Some(())
}

/// Whether it stands on something: the game does not say so for a mod's own entities.
pub fn landed(host: &dyn Host, entity: EntityRef) -> bool {
    with(|p| p.live.get(&entity.id()).map(|b| b.on_ground)).unwrap_or_else(|| entity.on_ground(host) == Some(true))
}

/// Notes where the packages are, for `draw`.
fn follow(host: &dyn Host) {
    let ids: Vec<u32> = with(|p| p.live.keys().copied().collect());
    for id in ids {
        let Some(entity) = host.entity(id) else { continue };
        let Some(at) = entity.position(host) else { continue };
        with(|p| {
            if let Some(package) = p.live.get_mut(&id) {
                package.was = std::mem::replace(&mut package.now, (at, package.yaw));
            }
        });
    }
}

/// `centerPackage` on what the package touches, and those that are ready to go in: they join
/// the loose items our machines pick up.
pub fn ready(host: &mut dyn ServerHost, level: LevelRef, st: &crate::CreateState) -> Vec<(EntityRef, ItemStack, Vec3)> {
    let ids: Vec<u32> = with(|p| p.live.keys().copied().collect());
    let mut ready = Vec::new();
    for id in ids {
        let Some(entity) = host.entity(id) else { continue };
        let (Some(at), Some(v)) = (entity.position(&*host), entity.velocity(&*host)) else { continue };
        if entity.level(&*host) != Some(level) {
            continue;
        }
        let Some((spot, offer)) = spot(&*host, level, st, entity, at, v) else { continue };
        let go = with(|p| {
            let package = p.live.get_mut(&id)?;
            package.delay = (package.delay - 3).max(0);
            let straight = (package.yaw as i32 / 90 * 90) as f32;
            package.yaw += ((straight - package.yaw + 540.0).rem_euclid(360.0) - 180.0) / 2.0;
            Some((package.delay == 0, package.stack.clone()))
        });
        let _ = entity.set_velocity(host, [v[0] * 0.75, v[1] * 0.75 * 0.25, v[2] * 0.75]);
        let to: Vec3 = std::array::from_fn(|i| at[i] + (spot[i] - at[i]) * 0.2);
        let _ = entity.displace(host, std::array::from_fn(|i| to[i] - at[i]), MoveCause::SelfMovement);
        if let Some((true, stack)) = go {
            ready.push((entity, stack, offer));
        }
    }
    follow(&*host);
    ready
}

/// Where the machine it touches wants it, and the place that machine looks for loose items at.
fn spot(
    host: &dyn Host,
    level: LevelRef,
    st: &crate::CreateState,
    entity: EntityRef,
    at: Vec3,
    v: Vec3,
) -> Option<(Vec3, Vec3)> {
    let centre = |p: Pos| p.map(|c| f64::from(c) + 0.5);
    let feet = at.map(|c| c.floor() as i32);
    let half = entity.bounding_box(host).map_or(0.375, |b| (b[1][0] - b[0][0]) / 2.0);
    // `FunnelBlock.entityInside`
    let reach = |c: f64| [(c - half + 0.001).floor() as i32, (c + half - 0.001).floor() as i32];
    let mut touched = vec![feet];
    for x in reach(at[0]) {
        for z in reach(at[2]) {
            for y in [feet[1], feet[1] + 1] {
                if !touched.contains(&[x, y, z]) {
                    touched.push([x, y, z]);
                }
            }
        }
    }
    for &pos in &touched {
        let Some((facing, offset)) = st.funnels.takes_package(pos) else { continue };
        let out = facing.vector().map(f64::from);
        let middle = centre(pos);
        let open: Vec3 = std::array::from_fn(|i| middle[i] - out[i] * 0.125);
        let past: f64 = (0..3).map(|i| (at[i] - open[i]) * out[i]).sum();
        if past > 0.0 {
            return Some(([open[0], open[1] + offset, open[2]], middle));
        }
    }
    // `BeltBlock.entityInside`
    let belt = |p: &Pos| st.belts.segment(*p).is_some_and(|s| s.slope.transports());
    if let Some(&pos) = touched.iter().find(|p| p[1] == feet[1] && belt(p)) {
        let to = centre(pos);
        return (v[1] <= 0.0).then_some(([to[0], to[1] + 0.3125, to[2]], [to[0], to[1] + 0.3, to[2]]));
    }
    if !landed(host, entity) {
        return None;
    }
    // `AbstractChuteBlock` and `SharedDepotBlockMethods`
    let below = [at[0], at[1] - 0.5, at[2]].map(|c| c.floor() as i32);
    if st.storage.chutes.get(below).is_some_and(|c| c.open_to_input) {
        let to = centre(below);
        return Some(([to[0], to[1] + 0.5, to[2]], at));
    }
    let block = block_string(host, level, feet)?;
    let depot = block.starts_with("create:depot") || block.starts_with(crate::saw::ID) && block.contains("facing=up");
    let to = centre(feet);
    depot.then_some(([to[0], to[1] + 0.3125, to[2]], at))
}

// ---------------------------------------------------------------------------------------------
// In a hand
// ---------------------------------------------------------------------------------------------

fn hand_slot(host: &dyn Host, player: mod_api::PlayerRef, hand: Hand) -> Option<u32> {
    match hand {
        Hand::Main => player.selected_slot(host).map(|s| s as u32),
        Hand::Off => Some(40),
    }
}

/// `getPackageVelocity`
fn throw_speed(ticks: i32) -> f32 {
    let f = ticks as f32 / 20.0;
    ((f * f + f * 2.0) / 3.0).min(1.0)
}

fn look([yaw, pitch]: [f32; 2]) -> Vec3 {
    let (yaw, pitch) = (f64::from(yaw).to_radians(), f64::from(pitch).to_radians());
    [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()]
}

struct PackageItemPart;

impl PackageItemPart {
    fn open(host: &mut dyn ServerHost, player: u128, hand: Hand, stack: &ItemStack) -> Option<()> {
        let _in = dims::at(&*host);
        let player = host.player(player)?;
        let entity = player.entity();
        let (level, at) = (entity.level(&*host)?, entity.position(&*host)?);
        let facing = look(entity.rotation(&*host)?);
        let slot = hand_slot(&*host, player, hand)?;
        let items = packages::contents(&*host, stack);
        player.set_inventory_slot(host, slot, None).ok()?;
        for stack in items {
            let Some(mut item) = to_item(&stack) else { continue };
            let flat = facing[0].hypot(facing[2]).max(1e-6);
            let front = [at[0] + facing[0] / flat, at[1], at[2] + facing[2] / flat];
            if hatch(host, level, front, &item) && (stack.count == 1 || item.set_count(stack.count - 1).is_err()) {
                continue;
            }
            let _ = player.give_stack(host, item);
        }
        pop_sound(host, level, at);
        if let Some(key) = with(|p| p.particle) {
            let options = ParticleOptions::item_stack(key, stack.clone());
            let spot = std::array::from_fn(|i| at[i] + facing[i] * 0.5 + if i == 1 { 0.5 } else { 0.0 });
            let _ = level.send_particles(host, &options, None, spot, [0.25; 3], 0.06, 10);
        }
        Some(())
    }

    fn place(host: &mut dyn ServerHost, event: &UseOnEvent<'_>, hand: Hand) -> Option<()> {
        let _in = dims::at(&*host);
        let player = host.player(event.player)?;
        let entity = player.entity();
        let level = entity.level(&*host)?;
        let id = item_id(&*host, event.stack.item())?;
        let [width, height] = packages::size(&id).map(|v| f64::from(v) / 16.0);
        let half = width / 2.0;
        let mut at = event.hit.point;
        if event.face[1] < 0 {
            at[1] -= height + 0.25;
        } else if event.face[1] == 0 {
            at = std::array::from_fn(|i| at[i] + f64::from(event.face[i]) * half);
        }
        let low = [at[0] - half, at[1], at[2] - half];
        let high = [at[0] + half, at[1] + height, at[2] + half];
        if level.entities_in(&*host, low, high).unwrap_or_default().into_iter().any(is) {
            return None;
        }
        let slot = hand_slot(&*host, player, hand)?;
        spawn(host, level, at, [0.0; 3], event.stack.clone(), unit() as f32 * 360.0)?;
        player.set_inventory_slot(host, slot, None).ok()
    }
}

/// Whether the player sneaks, on either side.
fn sneaks(side: &HostSide<'_>, player: u128) -> bool {
    match side {
        HostSide::Server(h) => {
            h.player(player).and_then(|p| p.is_secondary_use_active(&**h)).unwrap_or(false)
        }
        HostSide::Client(h) => h.is_key_down("key.keyboard.left.shift"),
    }
}

#[mod_api::horizon_mod]
impl ItemPart for PackageItemPart {
    fn can_fit_inside_container_items(
        &self,
        _context: &dyn mod_api::LoopContext,
        event: &mut CanFitInsideContainerItemsEvent<'_>,
    ) {
        event.fits = false;
    }

    fn tooltip(&self, host: &dyn ClientHost, event: &mut TooltipEvent<'_>) {
        // Packed as `rgba` does: red is the lowest byte.
        const GOLD: u32 = 0xFF00_AAFF;
        const GRAY: u32 = 0xFFAA_AAAA;
        if let Some(address) = packages::address(host, event.stack) {
            event.lines.push((Text::literal(format!("\u{2192} {address}")), GOLD));
        }
        let mut skipped = 0;
        for (i, stack) in packages::contents(host, event.stack)
            .into_iter()
            .filter(|s| !item_id(host, s.payload.item()).is_some_and(|id| id.ends_with("_spawn_egg")))
            .enumerate()
        {
            if i > 2 {
                skipped += 1;
                continue;
            }
            let name = stack.payload.display_name_plain(host).unwrap_or_else(|| host.hover_name(&stack.payload));
            event.lines.push((Text::literal(format!("{name} x{}", stack.count)), GRAY));
        }
        if skipped > 0 {
            let more = host.translate("container.shulkerBox.more").unwrap_or_else(|| "and %s more...".to_owned());
            let more = Text::literal(more.replacen("%s", &skipped.to_string(), 1));
            let mut italic = mod_api::text::TextStyle::default();
            italic.italic = Some(true);
            event.lines.push((more.with_style(italic), u32::MAX));
        }
    }

    fn use_duration(&self, _host: &dyn Host, event: &mut UseDurationEvent<'_>) {
        event.duration = 72000;
    }

    fn use_animation(&self, _host: &dyn Host, event: &mut UseAnimationEvent<'_>) {
        *event.animation = UseAnimation::Bow;
    }

    fn use_on(&self, side: HostSide<'_>, event: &mut UseOnEvent<'_>) -> Option<InteractionResult> {
        let sneaking = sneaks(&side, event.player);
        let HostSide::Server(host) = side else { return Some(InteractionResult::Success) };
        if sneaking {
            Self::open(host, event.player, event.hand, event.stack);
        } else {
            Self::place(host, event, event.hand)?;
        }
        Some(InteractionResult::Success)
    }

    fn use_item(&self, side: HostSide<'_>, event: &mut UseItemEvent<'_>) -> Option<InteractionResult> {
        // Otherwise it is drawn back like a bow.
        if !sneaks(&side, event.player) {
            return None;
        }
        if let HostSide::Server(host) = side {
            Self::open(host, event.player, event.hand, event.stack);
        }
        Some(InteractionResult::Success)
    }

    fn release_using(&self, side: HostSide<'_>, event: &mut ReleaseUsingEvent<'_>) {
        let speed = throw_speed(72000 - event.time_left);
        let HostSide::Server(host) = side else { return };
        if speed < 0.1 {
            return;
        }
        // The event names mobs only.
        let Some(player) = host.players().acting_player() else { return };
        let entity = player.entity();
        let (Some(level), Some(at), Some(body), Some(turn)) =
            (entity.level(&*host), entity.position(&*host), entity.bounding_box(&*host), entity.rotation(&*host))
        else {
            return;
        };
        let _ = level.play_sound(host, "minecraft:entity.snowball.throw", at, SoundSource::Neutral, 0.5, 0.5);
        if !player.is_creative(&*host).unwrap_or(false) {
            let slots = player.inventory_slots(&*host).unwrap_or_default();
            let hands = [hand_slot(&*host, player, Hand::Main), Some(40)];
            let held = hands.into_iter().flatten().find(|h| slots.iter().any(|(s, i)| s == h && i == event.stack));
            if let Some(slot) = held {
                let _ = player.set_inventory_slot(host, slot, None);
            }
        }
        let motion = look(turn).map(|c| c * f64::from(speed) * 2.0);
        let middle = [at[0], at[1] + (body[1][1] - body[0][1]) / 2.0, at[2]];
        let from = std::array::from_fn(|i| middle[i] + motion[i]);
        spawn(host, level, from, motion, event.stack.clone(), unit() as f32 * 360.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn throws_harder_the_longer_it_is_held() {
        assert_eq!(throw_speed(20), 1.0);
        assert_eq!(throw_speed(100), 1.0);
        assert!(throw_speed(2) < 0.1 && throw_speed(3) >= 0.1);
    }

    #[test]
    fn looks_where_the_player_does() {
        let near = |a: Vec3, b: Vec3| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
        assert!(near(look([0.0, 0.0]), [0.0, 0.0, 1.0]));
        assert!(near(look([90.0, 0.0]), [-1.0, 0.0, 0.0]));
        assert!(near(look([0.0, 90.0]), [0.0, -1.0, 0.0]));
    }

    #[test]
    fn falls_and_stops_like_a_living_thing() {
        let v = slowed([1.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 0.0], false, 0.6);
        assert!((v[0] - 0.91).abs() < 1e-9 && (v[1] + 0.0784).abs() < 1e-9);
        let v = slowed([1.0, -1.0, 0.0], [1.0, -1.0, 0.0], [0.2, -0.5, 0.0], true, 0.6);
        assert_eq!(v[0], 0.0, "ran into a wall");
        assert!((v[1] + 0.0784).abs() < 1e-9, "landed");
    }

    #[test]
    fn is_hit_where_it_is() {
        let body = [[-0.375, 0.0, 2.0], [0.375, 0.75, 2.75]];
        assert_eq!(hit([0.0, 0.5, 0.0], [0.0, 0.0, 1.0], body), Some(2.0));
        assert_eq!(hit([0.0, 1.5, 0.0], [0.0, 0.0, 1.0], body), None);
        assert_eq!(hit([0.0, 0.5, 4.0], [0.0, 0.0, 1.0], body), None, "behind the player");
    }

    #[test]
    fn turns_about_its_middle() {
        for yaw in [0.0, 37.0, 180.0] {
            let m = turned(yaw);
            let x = m[0] * 0.5 + m[2] * 0.5 + m[3];
            let z = m[8] * 0.5 + m[10] * 0.5 + m[11];
            assert!(x.abs() < 1e-6 && z.abs() < 1e-6);
        }
    }

    #[test]
    fn is_pushed_away() {
        let [x, z] = push([0.0; 3], [0.25, 0.0, 0.0]);
        assert!(x > 0.0 && z == 0.0);
        assert_eq!(push([0.0; 3], [0.001, 5.0, 0.0]), [0.0; 2]);
    }
}
