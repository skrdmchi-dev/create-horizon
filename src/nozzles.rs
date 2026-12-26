//! `NozzleBlock` and `NozzleBlockEntity`: spreads the air of an Encased Fan all around.
use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::*;

use crate::dims::{self, PerLevel};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of};
use crate::tunnels::add;
use crate::{dir_from_api, state};

pub const ID: &str = "create:nozzle";

/// What a nozzle has a hold of, and how long until it looks again.
#[derive(Default)]
struct Nozzle {
    pushed: Vec<EntityRef>,
    lazy: u8,
}

static NOZZLES: PerLevel<Option<HashMap<Pos, Nozzle>>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);
/// The same for the player of this window: they are moved by their own game.
static MINE: Mutex<Option<HashMap<Pos, (bool, u8)>>> = Mutex::new(None);

pub fn forget_world() {
    *NOZZLES.lock() = None;
    if let Ok(mut mine) = MINE.lock() {
        *mine = None;
    }
}

fn facing(state: &str) -> Dir {
    prop(state, "facing").and_then(dir).unwrap_or(Dir::Down)
}

/// `calcRange`, and whether it pushes. The fan is behind.
fn range(pos: Pos, state: &str) -> (f32, bool) {
    crate::fan_hooks::source(add(pos, facing(state).opposite().vector())).unwrap_or((0.0, false))
}

/// What one tick adds to the velocity of something at `diff` from the middle, or `None` when it has
/// got away.
fn push(diff: [f64; 3], range: f32, pushing: bool, item: bool) -> Option<[f64; 3]> {
    let distance = diff.iter().map(|v| v * v).sum::<f64>().sqrt();
    if distance > f64::from(range) {
        return None;
    }
    if !pushing && distance < 1.5 || distance < 1e-4 {
        return Some([0.0; 3]);
    }
    let factor = if item { 1.0 / 128.0 } else { 1.0 / 32.0 };
    let by = (f64::from(range) - distance) * if pushing { factor } else { -factor };
    Some(diff.map(|v| v / distance * by))
}

fn middle(pos: Pos) -> [f64; 3] {
    pos.map(|v| f64::from(v) + 0.5)
}

fn away(at: [f64; 3], pos: Pos) -> [f64; 3] {
    let middle = middle(pos);
    std::array::from_fn(|i| at[i] - middle[i])
}

/// `canSee`
fn sees(host: &dyn Host, level: LevelRef, at: [f64; 3], pos: Pos) -> bool {
    let hit = level.clip(host, at, middle(pos), ClipBlock::Collider, ClipFluid::None);
    hit.is_some_and(|h| h.miss || h.block == pos)
}

/// `getEntitiesOfClass` within half the range.
fn near(range: f32, pos: Pos) -> [[f64; 3]; 2] {
    let half = f64::from(range) / 2.0;
    [middle(pos).map(|v| v - half), middle(pos).map(|v| v + half)]
}

pub fn register(registrar: &mut dyn Registrar) {
    let kind = registrar.block_entity_type(ID).blocks(&[ID]).build();
    let _ = registrar.block_entity_part(&kind, NozzlePart);
}

struct NozzlePart;

/// `canSurvive`: on the side of a fan its air comes out of.
fn on_fan(level: &dyn LevelHost, state: &str, pos: Pos) -> bool {
    let fan = level.block_state(add(pos, facing(state).opposite().vector())).and_then(|s| level.state_string(s));
    fan.is_some_and(|f| id_of(&f) == crate::fan_hooks::ID && prop(&f, "facing") == prop(state, "facing"))
}

impl BlockPart for NozzlePart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::CanSurvive), Some(HookId::UpdateShape)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let face = dir_from_api(event.context.face);
        let state = event.state.with(&level.block_states(), "facing", face.name()).ok()?;
        let at = event.context.pos;
        let holds = level.state_string(state).is_some_and(|s| on_fan(level, &s, [at.x, at.y, at.z]));
        Some(holds.then_some(state))
    }

    fn can_survive(&self, level: &dyn LevelHost, event: &mut CanSurviveEvent) -> Option<bool> {
        let text = level.state_string(event.state)?;
        Some(on_fan(level, &text, [event.pos.x, event.pos.y, event.pos.z]))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let behind = dir_from_api(event.direction) == facing(&text).opposite();
        let loose = behind && !on_fan(&*level, &text, [event.pos.x, event.pos.y, event.pos.z]);
        loose.then(|| level.block_state_id("minecraft:air"))?
    }
}

impl BlockEntityPart for NozzlePart {
    fn block_entity_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::BlockEntity),
            Some(HookId::BlockEntityTicks),
            Some(HookId::BlockEntityTickPost),
            Some(HookId::BlockEntityClientTicks),
            Some(HookId::BlockEntityClientTick),
        ]
    }

    fn block_entity(&self, _: LevelSide, _: &mut BlockEntityEvent<'_>) -> Option<Compound> {
        Some(Compound::new())
    }

    fn block_entity_ticks(&self, _: &dyn Host, event: &mut BlockEntityTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_client_ticks(&self, _: &dyn ClientHost, event: &mut BlockEntityClientTicksEvent<'_>) {
        event.ticks |= event.block == ID;
    }

    fn block_entity_tick_post(&self, host: &mut dyn ServerHost, event: &mut BlockEntityTickPostEvent<'_>) {
        let entity = event.entity;
        let (Some(level), Some(pos)) = (entity.level(&*host), entity.position(&*host)) else { return };
        let _in = dims::at(&*host);
        let Some(text) = level.block_state(&*host, pos).and_then(|s| host.block_state_string(s)) else { return };
        let (range, pushing) = range(pos, &text);
        let mut nozzle = NOZZLES.lock().get_or_insert_default().remove(&pos).unwrap_or_default();
        if range == 0.0 {
            return;
        }
        let mut kept = Vec::new();
        for entity in std::mem::take(&mut nozzle.pushed) {
            let Some(at) = entity.position(&*host).filter(|_| entity.is_alive(&*host) == Some(true)) else { continue };
            let item = host.item_entity(entity).is_some();
            let Some(by) = push(away(at, pos), range, pushing, item) else { continue };
            kept.push(entity);
            if by != [0.0; 3] {
                let _ = entity.push(host, by);
                let _ = entity.reset_fall_distance(host);
            }
        }
        if nozzle.lazy == 0 {
            nozzle.lazy = 5;
            let [low, high] = near(range, pos);
            for entity in level.entities_in(&*host, low, high).unwrap_or_default() {
                let Some(at) = entity.position(&*host) else { continue };
                let player = host.living(entity).and_then(|l| l.player(&*host)).is_some();
                if player || push(away(at, pos), range, pushing, false).is_none() {
                    continue;
                }
                kept.retain(|e| *e != entity);
                if sees(&*host, level, at, pos) {
                    kept.push(entity);
                }
            }
            if !pushing && kept.len() > 256 {
                let settings = ExplosionSettings::default();
                let _ = level.explode(host, None, middle(pos), 2.0, false, ExplosionInteraction::None, settings);
                for entity in kept.drain(..) {
                    let _ = entity.discard(host);
                }
            }
        }
        nozzle.lazy -= 1;
        nozzle.pushed = kept;
        NOZZLES.lock().get_or_insert_default().insert(pos, nozzle);
    }

    fn block_entity_client_tick(&self, host: &mut dyn ClientHost, event: &mut BlockEntityClientTickEvent<'_>) {
        let _in = dims::at(&*host);
        let pos = event.pos;
        let Some(text) = host.block_state_string(event.state) else { return };
        let (range, pushing) = range(pos, &text);
        if range == 0.0 {
            if let Ok(mut mine) = MINE.lock() {
                mine.get_or_insert_default().remove(&pos);
            }
            return;
        }
        let mut random = crate::package_entity::unit;
        if (random() * f64::from((20 - range as i32).clamp(1, 10))) as i32 == 0 {
            let radius = if pushing { 1.0 } else { f64::from(range) / 2.0 };
            let start = middle(pos).map(|v| v + (random() - 0.5) * 2.0 * radius);
            let back = away(start, pos).map(|v| -v);
            let length = back.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-4);
            let speed = f64::from((range * if pushing { 0.025 } else { 1.0 }).clamp(0.0, 0.5));
            let speed = if pushing { -speed } else { speed };
            let puff = state().lock().ok().and_then(|st| st.fan_particles.as_ref().map(|p| p.poof()));
            if let Some(puff) = puff {
                host.add_particle(&puff, start, back.map(|v| v / length * speed));
            }
        }
        let Some(player) = host.local_player() else { return };
        let entity = player.entity();
        let Some(at) = entity.position(&*host) else { return };
        let flying = player.abilities(&*host).is_some_and(|a| a.flying && a.instabuild);
        let free = flying
            || entity.is_shift_key_down(&*host) == Some(true)
            || player.is_spectator(&*host) == Some(true);
        let by = push(away(at, pos), range, pushing, false).filter(|_| !free);
        let (mut held, mut lazy) =
            MINE.lock().ok().and_then(|mut m| m.get_or_insert_default().get(&pos).copied()).unwrap_or_default();
        if lazy == 0 {
            lazy = 5;
            let [low, high] = near(range, pos);
            let inside = entity
                .bounding_box(&*host)
                .is_some_and(|b| (0..3).all(|i| b[0][i] < high[i] && b[1][i] > low[i]));
            if inside && by.is_some() {
                let level = host.client_session().client_level();
                held = level.is_some_and(|level| sees(&*host, level, at, pos));
            }
        }
        held &= by.is_some();
        if let (true, Some(by), Some(old)) = (held, by, entity.velocity(&*host)) {
            host.set_local_player_velocity(std::array::from_fn(|i| old[i] + by[i]));
        }
        if let Ok(mut mine) = MINE.lock() {
            mine.get_or_insert_default().insert(pos, (held, lazy - 1));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_push_fades_with_distance() {
        assert_eq!(push([0.0, 2.0, 0.0], 6.0, true, false), Some([0.0, 0.125, 0.0]));
        assert_eq!(push([0.0, 2.0, 0.0], 6.0, false, true), Some([0.0, -0.03125, 0.0]));
        assert_eq!(push([0.0, 7.0, 0.0], 6.0, true, false), None);
        assert_eq!(push([1.0, 0.0, 0.0], 6.0, false, false), Some([0.0; 3]));
    }
}
