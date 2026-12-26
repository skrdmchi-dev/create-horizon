//! `SeatBlock` and `SeatEntity`. The game lets nothing ride an entity of a mod, so the seat itself
//! is an empty item display with a tag.
//!
//! On a moving structure the display goes where the structure takes the seat.
//!
//! Left out: packages don't sit, and players stand as high on a seat as everything else.
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::belt_hooks::{block_string, set_state};
use crate::contraptions::{Held, Owner};
use crate::dims::{self, PerLevel};
use crate::engine::contraption::collider::Place;
use crate::engine::contraption::QuarterTurn;
use crate::engine::kinetics::{Axis, Pos};
use crate::observers::id_of;
use crate::state;
use crate::tunnels::add;

const TAG: &str = "create_seat";
const KIND: &str = "minecraft:item_display";
/// The height of `SeatEntity`.
const TOP: f64 = 0.35;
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
    carried: Option<Carried>,
}

/// A seat of a moving structure.
#[derive(Clone, Copy, Debug)]
struct Carried {
    owner: Owner,
    /// From the structure's anchor.
    at: Pos,
    /// How far above the seat's block the point is that turns with the structure. Whoever sits there
    /// hangs down from it.
    hang: Option<f64>,
    /// The block it was in on the last tick.
    cell: Option<Pos>,
}

/// A player's click on a seat of a moving structure.
struct Clicked {
    player: u128,
    owner: Owner,
    at: Pos,
}

#[derive(Default)]
struct Seats {
    seats: Vec<Seat>,
    /// Chunks whose saved entities have loaded, and for how many ticks they were looked through.
    loaded: Vec<([i32; 2], u8)>,
    clicked: Vec<Clicked>,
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

pub fn loaded(chunk: [i32; 2]) {
    with(|s| s.loaded.push((chunk, 0)));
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

/// How far above its block the display is. `positionRider` counts from the top of the seat's entity,
/// which is 0.35 high.
fn height(host: &dyn Host, rider: Option<EntityRef>) -> f64 {
    let kind = rider.and_then(|r| r.kind(host)).map(|k| k.id(host)).unwrap_or_default();
    TOP + 1.0 / 16.0 + offset(&kind)
}

fn resting(pos: Pos, up: f64) -> [f64; 3] {
    [f64::from(pos[0]) + 0.5, f64::from(pos[1]) + up, f64::from(pos[2]) + 0.5]
}

/// `sitDown`
fn sit_down(host: &mut dyn ServerHost, _level: LevelRef, pos: Pos, entity: EntityRef) {
    let at = resting(pos, height(&*host, Some(entity)));
    sit_at(host, at, pos, entity, None);
}

fn sit_at(host: &mut dyn ServerHost, at: [f64; 3], pos: Pos, entity: EntityRef, carried: Option<Carried>) {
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
    with(|s| s.seats.push(Seat { entity: seat, pos, rider: Some(entity), carried }));
}

/// The seat goes, and whoever is left on it gets up.
fn leave(host: &mut dyn ServerHost, seat: Seat) {
    let _ = seat.entity.eject_passengers(host);
    let _ = seat.entity.discard(host);
    if let Some(living) = seat.rider.and_then(|r| host.living(r)) {
        let _ = living.set_in_sitting_pose(host, false);
    }
}

/// `Contraption.moveSeat`: the structure takes its seats along.
pub fn lifted(owner: Owner, anchor: Pos, blocks: &[Held]) {
    with(|s| {
        for seat in s.seats.iter_mut().filter(|s| s.carried.is_none()) {
            let held = blocks.iter().find(|b| add(anchor, b.at) == seat.pos && is(&b.state));
            seat.carried = held.map(|b| Carried { owner, at: b.at, hang: None, cell: None });
        }
    });
}

/// `Contraption.addPassengersToWorld`
pub fn put_down(host: &mut dyn ServerHost, level: LevelRef, owner: Owner, anchor: Pos, turn: QuarterTurn) {
    let of = |s: &Seat| s.carried.is_some_and(|c| c.owner == owner);
    let (mine, rest): (Vec<Seat>, Vec<Seat>) = with(|s| std::mem::take(&mut s.seats)).into_iter().partition(of);
    with(|s| s.seats = rest);
    for mut seat in mine {
        let to = seat.carried.take().and_then(|c| turn.place(anchor, c.at));
        let free = |pos: &Pos| with(|s| s.seats.iter().all(|other| other.pos != *pos || other.carried.is_some()));
        let to = to.filter(free).filter(|p| block_string(&*host, level, *p).is_some_and(|s| is(&s)));
        let Some(pos) = to else {
            leave(host, seat);
            continue;
        };
        seat.pos = pos;
        let at = resting(pos, height(&*host, seat.rider));
        let _ = seat.entity.teleport_to(host, at, None);
        with(|s| s.seats.push(seat));
    }
}

/// `getPassengerPosition`: the seat's middle turns with the structure, whoever sits there stays upright.
fn carried_to(place: Place, at: Pos, hang: f64, up: f64) -> [f64; 3] {
    let [x, y, z] = place.to_world(resting(at, hang));
    [x, y - hang + up, z]
}

/// The seat of a structure that an entity from a save belongs to.
fn seat_near(entity: [f64; 3]) -> Option<Carried> {
    let st = state().lock().ok()?;
    let seats = st.storage.bodies.iter().filter(|(_, b)| b.is_out()).flat_map(|(owner, body)| {
        body.blocks.iter().filter(|b| is(&b.state)).map(move |b| {
            let there = body.now.to_world(resting(b.at, 0.5));
            let away = (0..3).map(|i| (there[i] - entity[i]).powi(2)).sum::<f64>();
            (away, Carried { owner: *owner, at: b.at, hang: None, cell: None })
        })
    });
    seats.filter(|(away, _)| *away < 1.0).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, carried)| carried)
}

fn carry(host: &mut dyn ServerHost, level: LevelRef, mut seat: Seat) {
    let Some(mut carried) = seat.carried else { return };
    let place = state().lock().ok().and_then(|st| st.storage.bodies.get(&carried.owner).map(|b| b.now));
    let Some(place) = place else {
        leave(host, seat);
        return;
    };
    let up = height(&*host, seat.rider);
    if carried.hang.is_none() {
        // The game moves the display in one step unless it is told otherwise.
        if let Some(display) = host.display(seat.entity) {
            let _ = display.set_teleport_duration(host, 1);
        }
        carried.hang = seat.rider.and_then(|r| {
            let (feet, [low, high]) = (r.position(&*host)?, r.bounding_box(&*host)?);
            let attachment = seat.entity.position(&*host)?[1] + TOP - feet[1];
            let kind = r.kind(&*host).map(|k| k.id(&*host)).unwrap_or_default();
            Some(high[1] - low[1] + 0.125 - attachment - offset(&kind))
        });
    }
    let _ = seat.entity.teleport_to(host, carried_to(place, carried.at, carried.hang.unwrap_or(1.0), up), None);
    // `SeatMovementBehaviour.visitNewPosition`: a block in the way takes them off.
    let cell = place.to_world(resting(carried.at, 0.5)).map(|v| v.floor() as i32);
    if carried.cell.replace(cell) != Some(cell) {
        let slab = block_string(&*host, level, cell)
            .is_some_and(|s| id_of(&s).ends_with("_slab") && crate::gearshifts::prop(&s, "type") == Some("bottom"));
        let solid = level.block_state(&*host, cell).is_some_and(|s| host.block_states().is_solid_render(s) == Some(true));
        if slab || solid {
            let rider = seat.rider;
            leave(host, seat);
            if let Some(rider) = rider {
                let _ = rider.teleport_to(host, resting(cell, if slab { 1.0 } else { 1.5 }), None);
            }
            return;
        }
    }
    seat.pos = cell;
    seat.carried = Some(carried);
    with(|s| s.seats.push(seat));
}

/// `AbstractContraptionEntity.handlePlayerInteraction`
fn sit_on_structure(host: &mut dyn ServerHost, level: LevelRef, click: Clicked) {
    let Some(player) = host.player(click.player).map(|p| p.entity()) else { return };
    if player.is_passenger(&*host) == Some(true) || player.level(&*host) != Some(level) {
        return;
    }
    let place = state().lock().ok().and_then(|st| {
        let body = st.storage.bodies.get(&click.owner).filter(|b| b.is_out())?;
        body.blocks.iter().any(|b| b.at == click.at && is(&b.state)).then_some(body.now)
    });
    let Some(place) = place else { return };
    let here = |s: &Seat| s.carried.is_some_and(|c| c.owner == click.owner && c.at == click.at);
    let old = with(|s| s.seats.iter().position(here).map(|i| s.seats.remove(i)));
    if let Some(old) = old {
        if old.rider.is_some_and(|r| is_player(&*host, r)) {
            with(|s| s.seats.push(old));
            return;
        }
        leave(host, old);
    }
    let entity = leashed(&*host, level, player).unwrap_or(player);
    let at = carried_to(place, click.at, 1.0, height(&*host, Some(entity)));
    let carried = Carried { owner: click.owner, at: click.at, hang: None, cell: None };
    sit_at(host, at, at.map(|v| v.floor() as i32), entity, Some(carried));
}

/// `ContraptionHandlerClient.rightClickingOnContraptionsGetsHandledLocally`: whether the click went to a
/// moving structure.
pub fn click_structure(host: &mut dyn ClientHost) -> bool {
    let Some(player) = host.local_player() else { return false };
    let entity = player.entity();
    let (Some(eye), Some(turn)) = (entity.eye_position(&*host), entity.rotation(&*host)) else { return false };
    if player.is_spectator(&*host).unwrap_or(false) {
        return false;
    }
    let mut range = crate::glue::reach(&*host, player);
    // What the player looks at in the world is in front of what is behind it.
    let seen = match host.crosshair_target() {
        Some(CrosshairTarget::Block { hit, .. }) => Some(hit.point),
        Some(CrosshairTarget::Entity { entity, .. }) => entity.position(&*host).map(|[x, _, z]| [x, eye[1], z]),
        _ => None,
    };
    if let Some(seen) = seen {
        range = range.min((0..3).map(|i: usize| (seen[i] - eye[i]).powi(2)).sum::<f64>().sqrt());
    }
    let ahead = crate::glue::look(turn);
    let end: [f64; 3] = std::array::from_fn(|i| eye[i] + ahead[i] * range);
    let found = state().lock().ok().and_then(|mut st| {
        let partial = st.server_clock.partial();
        let hits = st.storage.bodies.iter().filter(|(_, b)| b.is_out()).filter_map(|(owner, body)| {
            let place = body.place(partial);
            let (away, at) = body.solid()?.hit(place.to_local(eye), place.to_local(end))?;
            Some((away, *owner, at, body.blocks.iter().any(|b| b.at == at && is(&b.state))))
        });
        hits.min_by(|a, b| a.0.total_cmp(&b.0))
    });
    let Some((_, owner, at, is_seat)) = found else { return false };
    let wrench = crate::glue::holds(&*host, "create:wrench");
    if is_seat && !wrench && entity.is_passenger(&*host) != Some(true) {
        with(|s| s.clicked.push(Clicked { player: player.uuid(), owner, at }));
    }
    true
}

/// The display this client's player rode last, and how far its structure had turned.
static TURNED: Mutex<Option<(u32, f32)>> = Mutex::new(None);

/// `ContraptionPlayerPassengerRotation`. It adds the structure's angle to the player's as it is.
pub fn turn_view(host: &mut dyn ClientHost) {
    let Ok(mut last) = TURNED.lock() else { return };
    let entity = host.local_player().map(|p| p.entity());
    let vehicle = entity.and_then(|e| e.vehicle(&*host)).map(|v| v.id());
    let owner = vehicle.and_then(|id| {
        with(|s| s.seats.iter().find(|seat| seat.entity.id() == id).and_then(|seat| seat.carried)).map(|c| c.owner)
    });
    let angle = owner.and_then(|owner| {
        let mut st = state().lock().ok()?;
        let partial = st.server_clock.partial();
        let place = st.storage.bodies.get(&owner)?.place(partial);
        Some(if place.axis == Axis::Y { place.angle } else { 0.0 })
    });
    let (Some(id), Some(angle)) = (vehicle, angle) else {
        *last = None;
        return;
    };
    let before = last.replace((id, angle)).filter(|(old, _)| *old == id).map_or(angle, |(_, angle)| angle);
    let by = (angle - before + 180.0).rem_euclid(360.0) - 180.0;
    if by != 0.0
        && let Some([yaw, pitch]) = entity.and_then(|e| e.rotation(&*host))
    {
        let _ = host.set_local_rotation(yaw + by, pitch);
    }
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    for (chunk, age) in with(|s| std::mem::take(&mut s.loaded)) {
        let low = [f64::from(chunk[0]) * 16.0, -2048.0, f64::from(chunk[1]) * 16.0];
        let there = level.entities_in(&*host, low, [low[0] + 16.0, 2048.0, low[2] + 16.0]);
        // The game tells no display's joining, only that the chunk's entities have.
        for entity in there.unwrap_or_default() {
            if with(|s| s.seats.iter().any(|seat| seat.entity == entity))
                || entity.kind(&*host).is_none_or(|k| k.id(&*host) != KIND)
                || !entity.tags(&*host).is_some_and(|tags| tags.iter().any(|t| t == TAG))
            {
                continue;
            }
            if let Some(at) = entity.position(&*host) {
                let pos = at.map(|v| v.floor() as i32);
                let rider = entity.passengers(&*host).and_then(|p| p.into_iter().next());
                let stands = block_string(&*host, level, pos).is_none_or(|s| is(&s));
                let carried = if stands { None } else { seat_near(at) };
                // The structure may come after the entity.
                if stands || carried.is_some() || age == 20 {
                    with(|s| s.seats.push(Seat { entity, pos, rider, carried }));
                }
            }
        }
        if age < 20 {
            with(|s| s.loaded.push((chunk, age + 1)));
        }
    }
    // `SeatEntity.tick`
    for seat in with(|s| std::mem::take(&mut s.seats)) {
        // One that isn't loaded any more comes back with its chunk.
        if seat.entity.is_alive(&*host) != Some(true) {
            continue;
        }
        // The block isn't known while its chunk loads.
        let empty = seat.entity.is_vehicle(&*host) == Some(false);
        if seat.carried.is_some() {
            if empty { leave(host, seat) } else { carry(host, level, seat) }
            continue;
        }
        let gone = block_string(&*host, level, seat.pos).is_some_and(|s| !is(&s));
        if empty || gone {
            leave(host, seat);
        } else {
            with(|s| s.seats.push(seat));
        }
    }
    for click in with(|s| std::mem::take(&mut s.clicked)) {
        sit_on_structure(host, level, click);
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
    fn riders_stay_upright_on_a_structure_that_tips() {
        let still = Place::still([10.0, 64.0, 10.0]);
        assert_eq!(carried_to(still, [2, 1, 0], 1.3, 0.4), [12.5, 65.4, 10.5]);
        let near = |a: [f64; 3], b: [f64; 3]| (0..3).all(|i| (a[i] - b[i]).abs() < 1e-6);
        let round = Place { axis: Axis::Y, angle: 90.0, ..still };
        assert!(near(carried_to(round, [2, 0, 0], 1.3, 0.4), [10.5, 64.4, 8.5]));
        // Upside down: the point above the seat is below it, and they hang from there.
        let over = Place { axis: Axis::Z, angle: 180.0, ..still };
        assert!(near(carried_to(over, [0, 2, 0], 1.3, 0.4), [10.5, 64.0 + 1.0 - 3.3 - 1.3 + 0.4, 10.5]));
    }

    #[test]
    fn a_fall_counts_half() {
        assert_eq!(half(7.0, 10.0), 2.0);
        assert_eq!(half(7.0, 10.5), 2.0);
        assert_eq!(half(2.0, 5.0), 0.0);
    }
}
