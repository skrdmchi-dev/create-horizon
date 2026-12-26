//! `RedstoneContactBlock`: two that face each other give a signal.
//!
//! Left out: contacts on moving structures, and Elevator Contacts.
use std::sync::{Arc, Mutex};

use mod_api::*;

use crate::dims::{self, PerLevel};
use crate::dir_from_api;
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::gearshifts::prop;
use crate::observers::{dir, id_of};
use crate::tunnels::add;

pub const ID: &str = "create:redstone_contact";

/// Contacts that have just turned on or off: their neighbours don't know yet.
static CHANGED: PerLevel<Vec<Pos>> = PerLevel::new([const { Mutex::new(Vec::new()) }; dims::SLOTS]);

fn facing(state: &str) -> Dir {
    prop(state, "facing").and_then(dir).unwrap_or(Dir::Up)
}

/// `hasValidContact`
fn touches(level: &dyn LevelHost, pos: Pos, side: Dir) -> bool {
    let there = level.block_state(add(pos, side.vector())).and_then(|s| level.state_string(s));
    there.is_some_and(|s| matches!(id_of(&s), ID | "create:elevator_contact") && facing(&s) == side.opposite())
}

pub fn register(registrar: &mut dyn Registrar) {
    let key = registrar.block_key(ID);
    registrar.attach_block_part(key, "create_contact", Arc::new(ContactPart));
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    let changed = std::mem::take(&mut *CHANGED.lock());
    for pos in changed {
        if let Some(state) = level.block_state(&*host, pos) {
            let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::Neighbours);
        }
    }
}

struct ContactPart;

impl BlockPart for ContactPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::UpdateShape),
            Some(HookId::BlockSignal),
            Some(HookId::IsSignalSource),
            Some(HookId::ShouldRedstoneWireConnectTo),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let at = event.context.pos;
        let pos = [at.x, at.y, at.z];
        let PlacementSource::Player { yaw, pitch, sneaking, .. } = event.context.source else { return None };
        let behind = dir_from_api(event.context.face).opposite();
        let look = crate::observers::looks_from(yaw, pitch, None)[0];
        let facing = if sneaking || touches(level, pos, behind) { behind } else { look.opposite() };
        let states = level.block_states();
        let state = event.state.with(&states, "facing", facing.name()).ok()?;
        let on = if touches(level, pos, facing) { "true" } else { "false" };
        Some(state.with(&states, "powered", on).ok())
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let side = dir_from_api(event.direction);
        let pos = [event.pos.x, event.pos.y, event.pos.z];
        let on = side == facing(&text) && touches(&*level, pos, side);
        if side != facing(&text) || on == (prop(&text, "powered") == Some("true")) {
            return None;
        }
        CHANGED.lock().push(pos);
        let new = crate::replace_prop_in_state_str(&text, "powered", if on { "true" } else { "false" });
        level.block_state_id(&new)
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        let Some(text) = level.state_string(event.state) else { return };
        let on = prop(&text, "powered") == Some("true") && !event.direct;
        event.signal = if on && dir_from_api(event.face) != facing(&text) { 15 } else { 0 };
    }

    fn is_signal_source(&self, level: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        event.source = level.state_string(event.state).is_some_and(|s| prop(&s, "powered") == Some("true"));
    }

    fn should_redstone_wire_connect_to(&self, level: &dyn LevelHost, event: &mut ShouldRedstoneWireConnectToEvent) {
        let Some(text) = level.state_string(event.state) else { return };
        event.connected = event.direction.is_some_and(|d| dir_from_api(d).opposite() != facing(&text));
    }
}
