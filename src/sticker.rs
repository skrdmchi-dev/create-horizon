//! `StickerBlock`, `StickerBlockEntity` and `StickerVisual`: a block whose head comes out on a
//! pulse and holds on to what is in front of it when a structure moves.
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::contraptions::{View, facing_of, holds_on};
use crate::dims::{self, PerLevel};
use crate::engine::contraption::sticker::{Head, State};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::funnels::horizontal_angle;
use crate::gearshifts::prop;
use crate::observers::{id_of, looks_from};
use crate::replace_prop_in_state_str as with;
use crate::steam_hooks::vertical_angle;
use crate::tunnels::add;

pub const ID: &str = "create:sticker";
pub const MODEL: &str = "create:block/sticker/head";

static PART: Mutex<Option<ModelRef>> = Mutex::new(None);
/// Stickers a neighbour of which has changed.
static ASKED: PerLevel<Option<HashSet<Pos>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);
/// The heads a client shows, and whether each was told to be out.
static HEADS: PerLevel<Option<HashMap<Pos, (Head, bool)>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

/// The states that face up, for a hook that can't read a state.
static UPRIGHT: Mutex<Vec<BlockState>> = Mutex::new(Vec::new());

/// The ones facing up that the client has around it, for a hook that can't look at the world.
static TOPS: Mutex<Option<HashSet<Pos>>> = Mutex::new(None);
/// Dust kept back, to come again as slime: where, and how fast.
static DUST: Mutex<Vec<([f64; 3], [f64; 3])>> = Mutex::new(Vec::new());
static BLOCK: Mutex<Option<ParticleKey>> = Mutex::new(None);

fn learn(host: &dyn Host) {
    let Ok(mut all) = UPRIGHT.lock() else { return };
    if all.is_empty() {
        for (extended, powered) in [("false", "false"), ("false", "true"), ("true", "false"), ("true", "true")] {
            all.extend(host.block_state_id(&format!("{ID}[extended={extended},facing=up,powered={powered}]")));
        }
    }
}

pub fn resolve(get: impl Fn(&str) -> Option<ModelRef>) {
    if let Ok(mut part) = PART.lock() {
        *part = get(MODEL);
    }
}

pub fn forget_world() {
    *ASKED.lock() = None;
    *HEADS.lock() = None;
    if let Ok(mut all) = UPRIGHT.lock() {
        all.clear();
    }
    if let Ok(mut tops) = TOPS.lock() {
        *tops = None;
    }
    if let Ok(mut dust) = DUST.lock() {
        dust.clear();
    }
}

/// The block whoever makes this dust stands on: `addLandingEffects` starts it at their feet and
/// `addRunningEffects` a little above, thrown up. Hitting or breaking a block does neither.
fn trodden(at: [f64; 3], velocity: [f64; 3]) -> Option<Pos> {
    let feet = if velocity[1] == 1.5 { at[1] - 0.1 } else { at[1] };
    let landing = (feet - feet.round()).abs() < 1.0e-6;
    (velocity[1] == 1.5 || landing)
        .then(|| [at[0].floor() as i32, (feet - f64::from(0.2_f32)).floor() as i32, at[2].floor() as i32])
}

/// Whether this is dust off the top of a sticker, which is slime's instead.
pub fn keeps_dust(options: &ParticleOptions, at: [f64; 3], velocity: [f64; 3]) -> bool {
    // Any other block's is let through at once; every particle there is comes by here.
    if !options.block.as_ref().is_some_and(|(sprite, _)| sprite.ends_with("block/piston_bottom")) {
        return false;
    }
    let Some(pos) = trodden(at, velocity) else { return false };
    if !TOPS.lock().is_ok_and(|tops| tops.as_ref().is_some_and(|t| t.contains(&pos))) {
        return false;
    }
    DUST.lock().map(|mut dust| dust.push((at, velocity))).is_ok()
}

pub fn client_tick(host: &mut dyn ClientHost) {
    let dust = DUST.lock().map(|mut d| std::mem::take(&mut *d)).unwrap_or_default();
    let Some(key) = BLOCK.lock().ok().and_then(|k| *k).filter(|_| !dust.is_empty()) else { return };
    let slime = ParticleOptions::block(key, "block/slime_block".into(), 0xFFFF_FFFF);
    for (at, velocity) in dust {
        host.add_particle(&slime, at, velocity);
    }
}

fn flag(text: &str, key: &str) -> bool {
    prop(text, key) == Some("true")
}

/// Looks at the signal of the one there on this tick.
pub fn ask(pos: Pos) {
    ASKED.lock().get_or_insert_default().insert(pos);
}

/// `neighborChanged`
fn judged(text: &str, signal: bool) -> Option<String> {
    let was = State { facing: facing_of(text)?, powered: flag(text, "powered"), extended: flag(text, "extended") };
    let now = was.with_signal(signal);
    let word = |on: bool| if on { "true" } else { "false" };
    (now != was).then(|| with(&with(text, "powered", word(now.powered)), "extended", word(now.extended)))
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    learn(&*host);
    let asked = ASKED.lock().take().unwrap_or_default();
    for pos in asked {
        let Some(text) = level.block_state(&*host, pos).and_then(|s| host.block_state_string(s)) else { continue };
        if id_of(&text) != ID {
            continue;
        }
        let signal = level.has_neighbor_signal(&*host, pos);
        if let Some(new) = judged(&text, signal) {
            crate::belt_hooks::set_state(host, level, pos, &new);
        }
    }
}

/// Draws the head, `offset` blocks out.
fn draw(draw: &mut dyn BlockEntityDrawContext, facing: Dir, offset: f32) {
    let Some(model) = PART.lock().ok().and_then(|p| *p) else { return };
    draw.push();
    draw.rotate_about([0.0, 1.0, 0.0], horizontal_angle(facing), [0.5; 3]);
    draw.rotate_about([1.0, 0.0, 0.0], vertical_angle(facing) + 90.0, [0.5; 3]);
    draw.translate([0.0, offset, 0.0]);
    let _ = draw.terrain_model_colored(model, TerrainModelOptions::default(), 0xFFFF_FFFF);
    draw.pop();
}

/// The head of one that moves along, which stays as it is.
pub fn draw_held(text: &str, context: &mut dyn BlockEntityDrawContext) {
    if let Some(facing) = facing_of(text) {
        draw(context, facing, Head::settled(flag(text, "extended")).offset(1.0));
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    if let Ok(mut key) = BLOCK.lock() {
        *key = Some(registrar.particle_key("minecraft:block"));
    }
    let kind = registrar.block_entity_type(ID).blocks(&[ID]).build();
    let _ = registrar.block_entity_part(&kind, StickerPart);
    let key = registrar.block_key(ID);
    registrar.attach_block_part(key, "create_sticker", Arc::new(StickerPart));
}

struct StickerPart;

impl BlockPart for StickerPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::NeighborChanged),
            Some(HookId::BounceRestitution),
            Some(HookId::BlockSpeedFactor),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let PlacementSource::Player { yaw, pitch, sneaking, .. } = event.context.source else { return None };
        let at = event.context.pos;
        let look = looks_from(yaw, pitch, None)[0];
        let facing = if sneaking { look } else { look.opposite() };
        let signal = level.try_has_neighbor_signal([at.x, at.y, at.z]).unwrap_or(false);
        let state = event.state.with(&level.block_states(), "facing", facing.name()).ok()?;
        Some(state.with(&level.block_states(), "powered", if signal { "true" } else { "false" }).ok())
    }

    fn neighbor_changed(&self, _: &mut dyn LevelWriteHost, event: &mut NeighborChangedEvent) {
        let _in = dims::enter(event.dimension);
        ask([event.pos.x, event.pos.y, event.pos.z]);
    }

    /// `updateEntityAfterFallOn`. A fall hurts all the same: Create passes the whole of it on.
    fn bounce_restitution(&self, side: LevelSide<'_>, event: &mut BounceRestitutionEvent<'_>) {
        let text = match side {
            LevelSide::Server(host) => host.state_string(event.state),
            LevelSide::Client(host) => host.state_string(event.state),
        };
        if text.and_then(|t| facing_of(&t)) == Some(Dir::Up) {
            event.factor = 1.0;
        }
    }

    /// `stepOn` slows whoever walks on it as slime does.
    fn block_speed_factor(&self, _: &dyn LoopContext, event: &mut BlockSpeedFactorEvent) {
        if UPRIGHT.lock().is_ok_and(|all| all.contains(&event.state)) {
            event.factor = 0.4;
        }
    }
}

impl BlockEntityPart for StickerPart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityOnLoad),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
            Some(HookId::BlockEntitySubmit),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_on_load(&self, side: HostSide<'_>, event: &mut BlockEntityOnLoadEvent) {
        let _in = dims::at_side(&side);
        if let HostSide::Client(_) = side
            && let Some(all) = HEADS.lock().as_mut()
        {
            all.remove(&event.pos);
        }
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let Some(text) = host.block_state_string(event.state).filter(|t| id_of(t) == ID) else { return };
        let Some(facing) = facing_of(&text) else { return };
        let _in = dims::at(&*host);
        learn(&*host);
        if let Ok(mut tops) = TOPS.lock() {
            let tops = tops.get_or_insert_default();
            if facing == Dir::Up { tops.insert(event.pos) } else { tops.remove(&event.pos) };
        }
        let out = flag(&text, "extended");
        let (reached, left) = {
            let mut all = HEADS.lock();
            let (head, told) =
                all.get_or_insert_default().entry(event.pos).or_insert_with(|| (Head::settled(out), out));
            let update = (*told != out).then_some(out);
            *told = out;
            head.tick(update)
        };
        if !reached && !left {
            return;
        }
        // `isAttachedToBlock`
        let holds = host.client_session().client_level().is_some_and(|level| {
            holds_on(&View::new(&*host, level, &[]), add(event.pos, facing.vector()), facing.opposite())
        });
        if !holds {
            return;
        }
        let slime = "minecraft:block.slime_block.place";
        if reached {
            crate::glue::slime_crumbs(host, event.pos, facing);
            crate::fixtures::play(&*host, event.pos, slime, 0.35, 0.75);
        }
        if left {
            crate::fixtures::play(&*host, event.pos, slime, 0.35, 0.2);
        }
    }

    fn block_entity_submit(&self, host: &dyn ClientHost, event: &mut BlockEntitySubmitEvent<'_>) {
        let Some(text) = host.block_state_string(event.state).filter(|t| id_of(t) == ID) else { return };
        let Some(facing) = facing_of(&text) else { return };
        let _in = dims::at(host);
        let head = HEADS.lock().as_ref().and_then(|all| all.get(&event.pos).map(|h| h.0));
        let head = head.unwrap_or(Head::settled(flag(&text, "extended")));
        let partial = event.draw.partial();
        draw(event.draw, facing, head.offset(partial));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_dust_from_underfoot_is_slime() {
        assert_eq!(trodden([4.3, 121.0, -2.5], [0.1, 0.05, 0.0]), Some([4, 120, -3]));
        assert_eq!(trodden([4.3, 121.1, -2.5], [0.4, 1.5, 0.0]), Some([4, 120, -3]));
        // Hitting its top, and breaking it.
        assert_eq!(trodden([4.3, 121.1, -2.5], [0.0; 3]), None);
        assert_eq!(trodden([4.375, 120.875, -2.5], [0.0, 0.4, 0.0]), None);
    }

    #[test]
    fn a_pulse_moves_the_head_once() {
        let rest = "create:sticker[extended=false,facing=up,powered=false]";
        let out = judged(rest, true).unwrap();
        assert!(flag(&out, "extended") && flag(&out, "powered"));
        assert_eq!(judged(&out, true), None);
        let off = judged(&out, false).unwrap();
        assert!(flag(&off, "extended") && !flag(&off, "powered"));
        assert!(!flag(&judged(&off, true).unwrap(), "extended"));
    }
}
