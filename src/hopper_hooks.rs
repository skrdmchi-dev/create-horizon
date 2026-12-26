//! Vanilla hoppers on Create's machines (NeoForge's `VanillaInventoryCodeHooks`). The game only
//! moves items between its own containers, so what a machine takes or gives is moved here.
use std::collections::HashMap;
use std::sync::Mutex;

use crate::dims::PerLevel;
use crate::CreateState;
use crate::belt_hooks::block_string;
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::funnel_hooks::Target;
use crate::engine::transport::Stack;
use crate::funnels::Slots;
use crate::tunnels::add;
use mod_api::*;

/// Hoppers whose turn it was since the last tick.
static READY: PerLevel<Vec<Pos>> = PerLevel::new([const { Mutex::new(Vec::new()) }; crate::dims::SLOTS]);

/// `HopperBlockEntity.tryMoveItems` starts, past its own cooldown.
pub fn ready(pos: Pos) {
    if let Ok(mut ready) = READY.here().lock() {
        ready.push(pos);
    }
}

/// `HopperBlockEntity.setCooldown(8)` after a move, which the game doesn't know about.
#[derive(Default)]
pub struct Hoppers(HashMap<Pos, u64>);

impl Hoppers {
    fn rests(&self, pos: Pos, now: u64) -> bool {
        self.0.get(&pos).is_some_and(|until| now < *until)
    }
}

fn facing(state: &str) -> Option<Dir> {
    let name = state.split("facing=").nth(1)?.split([',', ']']).next()?;
    Some(match name {
        "down" => Dir::Down,
        "north" => Dir::North,
        "south" => Dir::South,
        "west" => Dir::West,
        "east" => Dir::East,
        _ => return None,
    })
}

pub(crate) fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState) {
    let Ok(ready) = READY.here().lock().map(|mut r| std::mem::take(&mut *r)) else { return };
    let now = st.tick_counter;
    st.hoppers.0.retain(|_, until| now < *until);
    for pos in ready {
        if st.hoppers.rests(pos, now) {
            continue;
        }
        let Some(state) = block_string(host, level, pos).filter(|s| s.starts_with("minecraft:hopper[")) else {
            continue;
        };
        let machine = |host: &dyn Host, at: Pos| {
            block_string(host, level, at).is_some_and(|s| s.starts_with("create:"))
        };
        let front = facing(&state).filter(|d| machine(&*host, add(pos, d.vector())));
        let above = machine(&*host, add(pos, Dir::Up.vector()));
        if front.is_none() && !above {
            continue;
        }
        crate::ensure_item_cache(host, st);
        let mut moved = front.is_some_and(|d| push(host, level, st, pos, d));
        moved |= above && pull(host, level, st, pos);
        if moved {
            st.hoppers.0.insert(pos, now + 8);
        }
    }
}

/// The hopper's own slots, or the machine next to it on `side`.
fn inventory<'a>(
    host: &'a mut dyn ServerHost,
    level: LevelRef,
    st: &'a mut CreateState,
    hopper: Pos,
    side: Option<Dir>,
) -> Option<Target<'a>> {
    let angle = st.belt_random.next(360) as i32;
    let CreateState { storage, belts, item_names, .. } = st;
    match side {
        Some(d) => Target::find(host, level, storage, Some(belts), item_names, angle, hopper, d.opposite())
            .filter(|t| !t.is_container()),
        None => {
            let above = add(hopper, Dir::Up.vector());
            Target::find(host, level, storage, None, item_names, angle, above, Dir::Up)
        }
    }
}

/// `insertHook`: one item into the machine the hopper points at.
fn push(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos, to: Dir) -> bool {
    let Some(mut own) = inventory(host, level, st, pos, None) else { return false };
    let slots: Vec<_> = (0..own.slots()).map(|i| own.stack(i).filter(|s| s.count > 0)).collect();
    for (slot, stack) in slots.into_iter().enumerate() {
        let Some(stack) = stack else { continue };
        let one = Stack { count: 1, ..stack };
        let Some(mut machine) = inventory(host, level, st, pos, Some(to)) else { return false };
        let went = (0..machine.slots()).any(|i| machine.put(i, &one, false) > 0);
        machine.finish();
        if went {
            if let Some(mut own) = inventory(host, level, st, pos, None) {
                own.take(slot, 1, false);
                own.finish();
            }
            return true;
        }
    }
    false
}

/// `extractHook`: one item out of the machine above.
fn pull(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, pos: Pos) -> bool {
    let Some(mut machine) = inventory(host, level, st, pos, Some(Dir::Up)) else { return false };
    let offers: Vec<_> = (0..machine.slots())
        .filter_map(|i| {
            let stack = machine.stack(i).filter(|s| s.count > 0)?;
            (machine.take(i, 1, true) > 0).then_some((i, Stack { count: 1, ..stack }))
        })
        .collect();
    for (slot, one) in offers {
        let Some(mut own) = inventory(host, level, st, pos, None) else { return false };
        let went = (0..own.slots()).any(|i| own.put(i, &one, false) > 0);
        own.finish();
        if went {
            if let Some(mut machine) = inventory(host, level, st, pos, Some(Dir::Up)) {
                machine.take(slot, 1, false);
                machine.finish();
            }
            return true;
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_where_a_hopper_points() {
        assert_eq!(facing("minecraft:hopper[enabled=true,facing=down]"), Some(Dir::Down));
        assert_eq!(facing("minecraft:hopper[enabled=true,facing=west]"), Some(Dir::West));
        assert_eq!(facing("minecraft:hopper"), None);
    }

    #[test]
    fn a_hopper_rests_eight_ticks() {
        let mut h = Hoppers::default();
        h.0.insert([0; 3], 18);
        assert!(h.rests([0; 3], 17) && !h.rests([0; 3], 18) && !h.rests([1, 0, 0], 17));
    }
}
