//! Mechanical Drills, and the part Saws share with them: breaking the block in front
//! (`BlockBreakingKineticBlockEntity`, `DrillBlockEntity`, `DrillBlock`).

use std::collections::HashSet;

use mod_api::{
    BlockState, BlockUpdateFlags, EntityRef, Host, HostBlockStates, ItemStack, LevelRef, ServerHost,
    SoundSource, StateCollision,
};

use crate::world_kinetics::{Axis, Dir, Pos};
use crate::{saw, state, CreateState};

pub const ID: &str = "create:mechanical_drill";

/// `SmartBlockEntity.lazyTickRate` is 10, counted down to below zero.
const LAZY_TICKS: i32 = 11;

/// `destroyProgress` and `ticksUntilNextProgress`.
pub type Progress = (i32, i32);

#[derive(Debug, PartialEq)]
enum Step {
    Wait,
    /// Nothing to break there; `true` when a crack has to go.
    Refused(bool),
    Crack(i32),
    Broken,
}

/// `BlockBreakingKineticBlockEntity.tick`. `hardness` is `None` for a block it can't break.
fn step(progress: &mut Progress, rpm: f32, hardness: Option<f32>) -> Step {
    if progress.1 < 0 {
        return Step::Wait;
    }
    progress.1 -= 1;
    if progress.1 >= 0 {
        return Step::Wait;
    }
    let Some(hardness) = hardness else {
        return Step::Refused(std::mem::take(&mut progress.0) != 0);
    };
    let speed = rpm.abs() / 100.0;
    progress.0 += ((speed / hardness) as i32).clamp(1, (10 - progress.0).max(1));
    if progress.0 >= 10 {
        *progress = (0, -1);
        return Step::Broken;
    }
    progress.1 = (hardness / speed) as i32;
    Step::Crack(progress.0)
}

/// `DrillBlock.getDamage`.
fn damage(rpm: f32) -> f32 {
    let s = rpm.abs();
    ((s / 16.0).min(2.0) + (s / 32.0).min(4.0) + (s / 64.0).min(4.0)).clamp(1.0, 10.0)
}

fn breaker_id(pos: Pos) -> i32 {
    let mixed = pos[0].wrapping_mul(73_856_093)
        ^ pos[1].wrapping_mul(19_349_663)
        ^ pos[2].wrapping_mul(83_492_791);
    -((mixed & 0x3FFF_FFFF).max(1))
}

/// `isBreakable`: the block's hardness, or `None` when it can't be broken.
pub fn hardness(host: &dyn Host, block: BlockState, name: &str) -> Option<f32> {
    let id = name.split('[').next().unwrap_or(name);
    let liquid = matches!(id, "minecraft:water" | "minecraft:lava" | "minecraft:bubble_column");
    if liquid
        || host.block_states().is_air(block) != Some(false)
        || host.block_in_tag(block.block(), "create:non_breakable") == Some(true)
    {
        return None;
    }
    host.block_states().destroy_speed(block).filter(|&h| h != -1.0)
}

struct Broken {
    machine: Pos,
    target: Pos,
    name: String,
    saw: bool,
    drops_at: [f64; 3],
}

#[derive(Default)]
pub struct DrillWrites {
    cracks: Vec<(i32, Pos, i32)>,
    sounds: Vec<(String, Pos)>,
    hurts: Vec<(EntityRef, f32)>,
    broken: Vec<Broken>,
}

pub(crate) fn tick(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    writes: &mut DrillWrites,
) {
    // `invalidate`: the crack goes with the machine.
    let gone: HashSet<Pos> = st
        .drill_break_targets
        .keys()
        .copied()
        .filter(|p| !st.kinetics.nodes.get(p).is_some_and(|n| n.block_id == ID || n.block_id == saw::ID))
        .collect();
    for pos in gone {
        if let Some((target, id)) = st.drill_break_targets.remove(&pos) {
            writes.cracks.push((id, target, -1));
        }
        st.drills.remove(&pos);
    }

    let machines: Vec<(Pos, Dir, f32, bool)> = st
        .kinetics
        .nodes
        .iter()
        .filter(|(_, n)| n.rpm != 0.0)
        .filter(|(_, n)| n.block_id == ID || (n.block_id == saw::ID && n.facing.axis() != Axis::Y))
        .map(|(&p, n)| (p, n.facing, n.rpm, n.block_id == saw::ID))
        .collect();
    for (pos, facing, rpm, is_saw) in machines {
        // `DrillBlock.entityInside`; `saw::tick` does it for saws.
        if !is_saw {
            let at = pos.map(f64::from);
            let inside = level.entities_in(host, at.map(|v| v + 0.1), at.map(|v| v + 0.9));
            for entity in inside.unwrap_or_default() {
                if host.item_entity(entity).is_none() {
                    writes.hurts.push((entity, damage(rpm)));
                }
            }
        }

        let v = facing.vector();
        let target: Pos = std::array::from_fn(|i| pos[i] + v[i]);
        // Not loaded.
        let Some(block) = level.block_state(host, target) else { continue };
        let name = host.block_state_string(block).unwrap_or_default();
        let hardness = hardness(host, block, &name).filter(|_| !is_saw || saw::is_sawable(&name));

        let lazy = (st.tick_counter as i32).wrapping_add(breaker_id(pos)).rem_euclid(LAZY_TICKS) == 0;
        let progress = st.drills.entry(pos).or_insert((0, 0));
        // `lazyTick`, and `SawBlockEntity.tick`, which looks again at once.
        if progress.1 < 0 && (lazy || is_saw) {
            progress.1 = 1;
        }
        let id = breaker_id(pos);
        let step = step(progress, rpm, hardness);
        if matches!(step, Step::Crack(_) | Step::Broken)
            && let Some(sound) = host.block_states().sound(block)
        {
            writes.sounds.push((sound.hit.to_string(), pos));
        }
        match step {
            Step::Wait | Step::Refused(false) => {}
            Step::Refused(true) => {
                st.drill_break_targets.remove(&pos);
                writes.cracks.push((id, target, -1));
            }
            Step::Crack(stage) => {
                st.drill_break_targets.insert(pos, (target, id));
                writes.cracks.push((id, target, stage));
            }
            Step::Broken => {
                st.drill_break_targets.remove(&pos);
                writes.cracks.push((id, target, -1));
                // `VecHelper.offsetRandomly` by up to an eighth of a block.
                let mut offset = || (f64::from(st.belt_random.next(1024)) / 1024.0 - 0.5) * 0.25;
                let drops_at = target.map(|v| f64::from(v) + 0.5 + offset());
                writes.broken.push(Broken { machine: pos, target, name, saw: is_saw, drops_at });
            }
        }
    }
}

/// `DrillBlock.neighborChanged`: it looks again when something beside it changes.
pub(crate) fn neighbour_changed(st: &mut CreateState, pos: Pos) {
    if st.drills.is_empty() {
        return;
    }
    for axis in 0..3 {
        for d in [-1, 1] {
            let mut beside = pos;
            beside[axis] += d;
            if st.kinetics.nodes.get(&beside).is_some_and(|n| n.block_id == ID)
                && let Some(progress) = st.drills.get_mut(&beside)
            {
                progress.1 = 1;
            }
        }
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: DrillWrites) {
    for (id, pos, stage) in writes.cracks {
        let _ = level.set_break_progress(host, id, pos, stage);
    }
    for (sound, pos) in writes.sounds {
        let at = pos.map(|v| f64::from(v) + 0.5);
        let _ = level.play_sound(host, &sound, at, SoundSource::Blocks, 0.25, 1.0);
    }
    for (entity, amount) in writes.hurts {
        let _ = entity.hurt(host, "create:mechanical_drill", amount, None, None);
    }
    for broken in writes.broken {
        if let Some(drops) = destroy(host, level, broken.target, &broken.name) {
            let [x, y, z] = broken.drops_at;
            for stack in drops {
                let _ = level.spawn_item_with_motion(host, x, y, z, stack, [0.0; 3], 10);
            }
            if broken.saw {
                let (cut, saw) = (broken.target, broken.machine);
                saw::fell(host, level, cut, &broken.name, &mut |host, pos, stack| {
                    let distance = (0..3).map(|i| f64::from(pos[i] - cut[i]).powi(2)).sum::<f64>().sqrt();
                    let velocity = std::array::from_fn(|i| f64::from(cut[i] - saw[i]) * distance / 20.0);
                    let [x, y, z] = pos.map(|v| f64::from(v) + 0.5);
                    let _ = level.spawn_item_with_motion(host, x, y, z, stack, velocity, 10);
                });
            }
        }
        // Breaking it told the drill to look again; `tick` then sends it to sleep.
        if let Ok(mut st) = state().lock()
            && let Some(progress) = st.drills.get_mut(&broken.machine)
        {
            progress.1 = -1;
        }
    }
}

/// `BlockHelper.destroyBlock`: what the block drops, or None when nothing broke.
pub fn destroy(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, name: &str) -> Option<Vec<ItemStack>> {
    let drops = level.destroy_block(host, pos, true, None, true).ok().flatten()?;
    if matches!(name.split('[').next(), Some("minecraft:ice" | "minecraft:frosted_ice")) {
        melt(host, level, pos);
    }
    Some(drops)
}

/// `BlockHelper.destroyBlockAs`: ice leaves water when something is below it.
fn melt(host: &mut dyn ServerHost, level: LevelRef, pos: Pos) {
    let Some(below) = level.block_state(host, [pos[0], pos[1] - 1, pos[2]]) else { return };
    let solid = match host.block_states().collision(below) {
        Some(StateCollision::Fixed(boxes) | StateCollision::Contextual(boxes)) => !boxes.is_empty(),
        Some(_) => true,
        None => false,
    };
    let name = host.block_state_string(below).unwrap_or_default();
    let liquid = name.starts_with("minecraft:water") || name.starts_with("minecraft:lava");
    if (solid || liquid) && let Some(water) = host.block_state_id("minecraft:water") {
        let flags = BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS;
        let _ = level.set_block(host, pos, water, flags);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ticks from the first look at a block until it breaks.
    fn ticks(rpm: f32, hardness: f32) -> i32 {
        let mut progress = (0, 0);
        (1..).find(|_| step(&mut progress, rpm, Some(hardness)) == Step::Broken).unwrap()
    }

    #[test]
    fn harder_blocks_take_longer() {
        // Ten steps, and int(hardness / speed) ticks between them.
        assert_eq!(ticks(64.0, 1.5), 1 + 9 * 3); // stone
        assert_eq!(ticks(64.0, 50.0), 1 + 9 * 79); // obsidian
        assert_eq!(ticks(-64.0, 0.5), 1 + 9); // dirt, turning the other way
        assert_eq!(ticks(256.0, 0.5), 2); // five stages at once
        assert_eq!(ticks(16.0, 0.0), 1); // a torch
    }

    #[test]
    fn it_sleeps_after_breaking_and_forgets_what_it_cannot_break() {
        let mut progress = (9, 0);
        assert_eq!(step(&mut progress, 64.0, Some(1.5)), Step::Broken);
        assert_eq!(progress, (0, -1));
        assert_eq!(step(&mut progress, 64.0, Some(1.5)), Step::Wait);
        progress = (4, 0);
        assert_eq!(step(&mut progress, 64.0, None), Step::Refused(true));
        assert_eq!(progress, (0, -1));
    }

    #[test]
    fn faster_drills_hurt_more() {
        assert_eq!(damage(8.0), 1.0);
        assert_eq!(damage(-32.0), 3.5);
        assert_eq!(damage(256.0), 10.0);
    }
}
