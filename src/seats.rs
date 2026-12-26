//! `SeatBlock` and `SeatEntity`. The game lets nothing ride an entity of a mod, so the seat itself
//! is an empty item display with a tag.
//!
//! Left out: packages don't sit, and players stand as high on a seat as everything else.
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::belt_hooks::{block_string, set_state};
use crate::dims::{self, PerLevel};
use crate::engine::kinetics::Pos;
use crate::observers::id_of;

const TAG: &str = "create_seat";
const KIND: &str = "minecraft:item_display";
const COLOURS: [&str; 16] = [
    "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan", "purple", "blue",
    "brown", "green", "red", "black",
];

fn colour(id: &str) -> Option<&str> {
    id.strip_prefix("create:")?.strip_suffix("_seat").filter(|c| COLOURS.contains(c))
}

pub fn is(state: &str) -> bool {
    colour(id_of(state)).is_some()
}

struct Seat {
    entity: EntityRef,
    pos: Pos,
    rider: Option<EntityRef>,
}

#[derive(Default)]
struct Seats {
    seats: Vec<Seat>,
    /// Displays that joined, some of which may be seats from a saved world.
    joined: Vec<u32>,
    /// Chunks whose saved entities have loaded, and for how many ticks they were looked through.
    loaded: Vec<([i32; 2], u8)>,
}

static SEATS: PerLevel<Option<Seats>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);
/// Who landed on a seat, and for how many ticks nobody knew them. The game doesn't say in which level.
static LANDED: Mutex<Vec<(u32, Pos, u8)>> = Mutex::new(Vec::new());

fn with<R>(f: impl FnOnce(&mut Seats) -> R) -> R {
    f(SEATS.lock().get_or_insert_default())
}

pub fn forget_world() {
    with(|s| *s = Seats::default());
}

pub fn joined(kind: &str, entity: u32) {
    if kind == KIND {
        with(|s| s.joined.push(entity));
    }
}

pub fn loaded(chunk: [i32; 2]) {
    with(|s| s.loaded.push((chunk, 0)));
}

/// An entity is gone, or its chunk is.
pub fn left(kind: &str, entity: u32) {
    if kind == KIND {
        with(|s| {
            s.joined.retain(|id| *id != entity);
            s.seats.retain(|seat| seat.entity.id() != entity);
        });
    }
}

/// Who sits at `pos`, on either side.
pub fn rider(host: &dyn Host, level: LevelRef, pos: Pos) -> Option<EntityRef> {
    let (low, high) = (pos.map(f64::from), pos.map(|v| f64::from(v) + 1.0));
    let there = level.entities_in(host, low, high)?;
    let seats = there.into_iter().filter(|e| e.kind(host).is_some_and(|k| k.id(host) == KIND));
    seats.filter_map(|e| e.passengers(host)?.into_iter().next()).next()
}

fn is_player(host: &dyn Host, entity: EntityRef) -> bool {
    entity.kind(host).is_some_and(|k| k.id(host) == "minecraft:player")
}

#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    Dye(String),
    Sit,
}

/// `taken`: whether a player sits there.
pub fn classify(state: &str, held: Option<&str>, sneaking: bool, taken: impl FnOnce() -> bool) -> Option<Click> {
    let its = colour(id_of(state)).filter(|_| !sneaking)?;
    let dye = held.and_then(|h| h.strip_prefix("minecraft:")?.strip_suffix("_dye")).filter(|d| *d != its);
    match dye {
        Some(dye) if COLOURS.contains(&dye) => Some(Click::Dye(dye.to_owned())),
        _ => (!taken()).then_some(Click::Sit),
    }
}

pub fn taken(host: &dyn Host, level: LevelRef, pos: Pos) -> bool {
    rider(host, level, pos).is_some_and(|e| is_player(host, e))
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, player: u128, click: Click) {
    if let Click::Dye(dye) = click {
        set_state(host, level, pos, &format!("create:{dye}_seat"));
        return;
    }
    let Some(player) = host.player(player).map(|p| p.entity()) else { return };
    let old = with(|s| s.seats.iter().position(|seat| seat.pos == pos).map(|i| s.seats.remove(i)));
    let swaps = old.is_some();
    if let Some(old) = old {
        leave(host, old);
    }
    let leashed = if swaps { None } else { leashed(&*host, level, player) };
    sit_down(host, level, pos, leashed.unwrap_or(player));
}

/// `getLeashed`
fn leashed(host: &dyn ServerHost, level: LevelRef, player: EntityRef) -> Option<EntityRef> {
    let [low, high] = player.bounding_box(host)?;
    let near = level.entities_in(host, low.map(|v| v - 10.0), high.map(|v| v + 10.0))?;
    near.into_iter().find(|e| e.leash_holder(host) == Some(LeashHolder::Entity(player)) && may_sit(host, *e))
}

/// `canBePickedUp`. Hostile mobs may, as in Create's own settings.
fn may_sit(host: &dyn ServerHost, entity: EntityRef) -> bool {
    let kind = entity.kind(host).map(|k| k.id(host)).unwrap_or_default();
    !matches!(kind.as_str(), "minecraft:shulker" | "minecraft:player" | "")
        && !host.entity_type_in_tag(&kind, "create:ignore_seat")
        && host.living(entity).is_some()
}

/// `getCustomEntitySeatOffset`
fn offset(kind: &str) -> f64 {
    match kind.strip_prefix("minecraft:").unwrap_or(kind) {
        "parrot" | "cat" => 1.0 / 12.0,
        "skeleton" | "spider" | "cave_spider" | "cod" => 1.0 / 8.0,
        "wolf" | "tropical_fish" | "pufferfish" => 1.0 / 16.0,
        "frog" => 1.5 / 16.0,
        "salmon" => 1.0 / 24.0,
        _ => 0.0,
    }
}

/// `sitDown`
fn sit_down(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, entity: EntityRef) {
    let kind = entity.kind(&*host).map(|k| k.id(&*host)).unwrap_or_default();
    // `positionRider` counts from the top of the seat's entity, which is 0.35 high.
    let up = 0.35 + 1.0 / 16.0 + offset(&kind);
    let at = [f64::from(pos[0]) + 0.5, f64::from(pos[1]) + up, f64::from(pos[2]) + 0.5];
    let mut nbt = Compound::new();
    crate::persistence::put(&mut nbt, "Tags", Tag::List([Tag::String(TAG.into())].into_iter().collect()));
    let dimension = host.dimension().to_owned();
    let seat = host.summon(&dimension, KIND, at, nbt).and_then(|id| host.entity(id));
    let Some(seat) = seat else { return };
    if !entity.start_riding(host, seat, true) {
        let _ = seat.discard(host);
        return;
    }
    if let Some(living) = host.living(entity) {
        let _ = living.set_in_sitting_pose(host, true);
    }
    with(|s| s.seats.push(Seat { entity: seat, pos, rider: Some(entity) }));
}

/// The seat goes, and whoever is left on it gets up.
fn leave(host: &mut dyn ServerHost, seat: Seat) {
    let _ = seat.entity.eject_passengers(host);
    let _ = seat.entity.discard(host);
    if let Some(living) = seat.rider.and_then(|r| host.living(r)) {
        let _ = living.set_in_sitting_pose(host, false);
    }
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    for (chunk, age) in with(|s| std::mem::take(&mut s.loaded)) {
        let low = [f64::from(chunk[0]) * 16.0, -2048.0, f64::from(chunk[1]) * 16.0];
        let there = level.entities_in(&*host, low, [low[0] + 16.0, 2048.0, low[2] + 16.0]);
        for entity in there.unwrap_or_default() {
            if entity.kind(&*host).is_some_and(|k| k.id(&*host) == KIND) {
                eprintln!("[seatdbg] {} in loaded chunk {chunk:?}, age {age}", entity.id());
                with(|s| s.joined.push(entity.id()));
            }
        }
        if age < 20 {
            with(|s| s.loaded.push((chunk, age + 1)));
        }
    }
    for id in with(|s| std::mem::take(&mut s.joined)) {
        // While a world loads, the game may not find it yet. `left` tells when it's gone.
        let found = host.entity(id).and_then(|e| Some((e, e.tags(&*host)?)));
        let Some((entity, tags)) = found else {
            eprintln!("[seatdbg] {id} not found: {:?}", host.entity(id).is_some());
            with(|s| s.joined.push(id));
            continue;
        };
        eprintln!("[seatdbg] {id} has tags {tags:?}");
        if with(|s| s.seats.iter().any(|seat| seat.entity == entity))
            || !tags.iter().any(|t| t == TAG)
        {
            continue;
        }
        if let Some(at) = entity.position(&*host) {
            let pos = at.map(|v| v.floor() as i32);
            let rider = entity.passengers(&*host).and_then(|p| p.into_iter().next());
            eprintln!("[seatdbg] {id} adopted at {pos:?} alive {:?} vehicle {:?}", entity.is_alive(&*host), entity.is_vehicle(&*host));
            with(|s| s.seats.push(Seat { entity, pos, rider }));
        }
    }
    // `SeatEntity.tick`
    for seat in with(|s| std::mem::take(&mut s.seats)) {
        // Neither is known while its chunk loads.
        let empty = seat.entity.is_vehicle(&*host) == Some(false);
        let gone = block_string(&*host, level, seat.pos).is_some_and(|s| !is(&s));
        if empty || gone {
            eprintln!("[seatdbg] {} leaves: empty {empty} gone {gone}", seat.entity.id());
            leave(host, seat);
        } else {
            with(|s| s.seats.push(seat));
        }
    }
    // `updateEntityAfterFallOn`
    let landed = LANDED.lock().map(|mut l| std::mem::take(&mut *l)).unwrap_or_default();
    for (id, pos, age) in landed {
        let here = host.entity(id).filter(|e| e.level(&*host) == Some(level));
        let Some(entity) = here else {
            if age < 4
                && let Ok(mut l) = LANDED.lock()
            {
                l.push((id, pos, age + 1));
            }
            continue;
        };
        let free = with(|s| s.seats.iter().all(|seat| seat.pos != pos));
        let there = entity.block_position(&*host) == Some(pos);
        if free
            && there
            && entity.is_passenger(&*host) != Some(true)
            && may_sit(&*host, entity)
            && block_string(&*host, level, pos).is_some_and(|s| is(&s))
        {
            sit_down(host, level, pos, entity);
        }
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let part: Arc<dyn BlockPart> = Arc::new(SeatPart);
    for colour in COLOURS {
        let key = registrar.block_key(&format!("create:{colour}_seat"));
        registrar.attach_block_part(key, "create_seat", Arc::clone(&part));
    }
}

struct SeatPart;

fn landed(entity: i32, kind: &str, pos: BlockPos) {
    if matches!(kind, "minecraft:player" | "minecraft:item") {
        return;
    }
    if let (Ok(id), Ok(mut all)) = (u32::try_from(entity), LANDED.lock())
        && !all.iter().any(|(e, ..)| *e == id)
    {
        all.push((id, [pos.x, pos.y, pos.z], 0));
    }
}

/// What a fall from half as high would do.
fn half(damage: f32, distance: f64) -> f32 {
    (f64::from(damage) + distance.fract() - distance * 0.5).floor().max(0.0) as f32
}

impl BlockPart for SeatPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::FallOn), Some(HookId::BounceRestitution)]
    }

    fn fall_on(&self, _: &mut dyn LevelRandomHost, event: &mut FallOnEvent<'_>) {
        // Create's seat is too low for a player to land on: the block below counts.
        if event.kind == "minecraft:player" {
            return;
        }
        event.damage = half(event.damage, event.distance);
        landed(event.entity, event.kind, event.pos);
    }

    fn bounce_restitution(&self, side: LevelSide, event: &mut BounceRestitutionEvent<'_>) {
        if event.kind == "minecraft:player" {
            return;
        }
        event.factor = 0.66;
        if matches!(side, LevelSide::Server(_)) {
            landed(event.entity, event.kind, event.pos);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_dye_colours_and_anything_else_sits() {
        let seat = "create:light_blue_seat";
        assert!(is(seat) && !is("create:car_seat"));
        assert_eq!(classify(seat, Some("minecraft:red_dye"), false, || true), Some(Click::Dye("red".into())));
        assert_eq!(classify(seat, Some("minecraft:light_blue_dye"), false, || false), Some(Click::Sit));
        assert_eq!(classify(seat, None, false, || true), None);
        assert_eq!(classify(seat, None, true, || false), None);
    }

    #[test]
    fn a_fall_counts_half() {
        assert_eq!(half(7.0, 10.0), 2.0);
        assert_eq!(half(7.0, 10.5), 2.0);
        assert_eq!(half(2.0, 5.0), 0.0);
    }
}
