// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! HosePulleyBlockEntity, FluidDrainingBehaviour and FluidFillingBehaviour
//! from Create 6.0.10.

use crate::fluid_transport::Fluid;
use crate::kinetics::Pos;
use std::collections::{BTreeSet, VecDeque};

/// Internal fluid buffer capacity in mB.
pub const INTERNAL_CAPACITY: u32 = 1_000;

/// Connected fluid source count at or above which the pool is treated as bottomless.
pub const DEFAULT_INFINITE_THRESHOLD: usize = 10_000;

/// Default maximum flood-fill search distance in blocks.
pub const DEFAULT_MAX_RANGE: i32 = 128;

/// Stress impact per RPM (`4.0` SU/RPM).
pub const STRESS_IMPACT: f32 = 4.0;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct HosePulleyState {
    /// Current hose extension length in blocks (`>= 0.0`).
    pub offset: f32,
    /// Fluid currently buffered in the internal 1000 mB tank.
    pub fluid: Option<Fluid>,
    pub amount: u32,
    /// True when the connected pool met or exceeded `infinite_threshold`.
    pub infinite: bool,
}

impl HosePulleyState {
    /// Linear extension speed in blocks/tick from shaft RPM (`convertToLinear`).
    pub fn movement_speed(rpm: f32) -> f32 {
        rpm / 512.0
    }

    /// World position of the hose tip directly below the pulley block.
    pub fn tip_pos(&self, pulley_pos: Pos) -> Pos {
        [
            pulley_pos[0],
            pulley_pos[1] - self.offset.floor() as i32 - 1,
            pulley_pos[2],
        ]
    }

    /// Advance hose extension/retraction by one tick.
    /// `blocked_below` is true if the block directly below the current tip is solid.
    pub fn tick_motion(&mut self, rpm: f32, blocked_below: bool, max_depth: f32) -> bool {
        let speed = Self::movement_speed(rpm);
        if speed.abs() < 1e-6 {
            return false;
        }
        let next = if speed > 0.0 {
            if blocked_below {
                self.offset.floor()
            } else {
                (self.offset + speed).min(max_depth)
            }
        } else {
            (self.offset + speed).max(0.0)
        };
        let changed = (next - self.offset).abs() > 1e-6;
        self.offset = next;
        changed
    }

    /// Fill internal buffer (from a Mechanical Pump pushing fluid into the Hose Pulley).
    pub fn fill_buffer(&mut self, fluid: Fluid, amount: u32, simulate: bool) -> u32 {
        if amount == 0 {
            return 0;
        }
        if let Some(existing) = self.fluid
            && self.amount > 0
            && existing != fluid
        {
            return 0;
        }
        let accepted = amount.min(INTERNAL_CAPACITY.saturating_sub(self.amount));
        if !simulate && accepted > 0 {
            self.fluid = Some(fluid);
            self.amount += accepted;
        }
        accepted
    }

    /// Drain internal buffer (by a Mechanical Pump pulling fluid from the Hose Pulley).
    pub fn drain_buffer(&mut self, max_amount: u32, simulate: bool) -> Option<(Fluid, u32)> {
        let fluid = self.fluid?;
        if self.amount == 0 || max_amount == 0 {
            return None;
        }
        let taken = self.amount.min(max_amount);
        if !simulate {
            self.amount -= taken;
            if self.amount == 0 {
                self.fluid = None;
            }
        }
        Some((fluid, taken))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DrainPlan {
    /// Pool has >= `infinite_threshold` source blocks: extract without removing any block.
    Infinite(Fluid),
    /// Remove this topmost/farthest source block to gain 1000 mB of `Fluid`.
    RemoveBlock { fluid: Fluid, pos: Pos },
    /// No drainable source block at the hose tip.
    Empty,
}

/// Plan a single 1000 mB drain from a world fluid pool starting at `origin`,
/// matching Create's `FluidDrainingBehaviour` (top-down, farthest-first, bottomless check).
pub fn plan_drain(
    origin: Pos,
    max_range: i32,
    infinite_threshold: usize,
    mut source_fluid_at: impl FnMut(Pos) -> Option<Fluid>,
) -> DrainPlan {
    let Some(target_fluid) = source_fluid_at(origin) else {
        return DrainPlan::Empty;
    };

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(origin);
    queue.push_back(origin);

    let mut best: Option<(i32, i32, Pos)> = None;
    let max_dist_sq = max_range.saturating_mul(max_range);

    while let Some(pos) = queue.pop_front() {
        if visited.len() >= infinite_threshold {
            return DrainPlan::Infinite(target_fluid);
        }

        let dx = pos[0] - origin[0];
        let dy = pos[1] - origin[1];
        let dz = pos[2] - origin[2];
        let dist_sq = dx * dx + dy * dy + dz * dz;

        // Prefer highest Y, then farthest from origin (top-down outside-in draining).
        let candidate = (pos[1], dist_sq, pos);
        if best.is_none_or(|b| (candidate.0, candidate.1) > (b.0, b.1)) {
            best = Some(candidate);
        }

        // Expand horizontally and upward (FluidDrainingBehaviour searches >= origin.y).
        const OFFSETS: [Pos; 5] = [[0, 1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];
        for off in OFFSETS {
            let next = [pos[0] + off[0], pos[1] + off[1], pos[2] + off[2]];
            if next[1] < origin[1] || visited.contains(&next) {
                continue;
            }
            let ndx = next[0] - origin[0];
            let ndy = next[1] - origin[1];
            let ndz = next[2] - origin[2];
            if ndx * ndx + ndy * ndy + ndz * ndz > max_dist_sq {
                continue;
            }
            if source_fluid_at(next) == Some(target_fluid) {
                visited.insert(next);
                queue.push_back(next);
            }
        }
    }

    match best {
        Some((_, _, pos)) => DrainPlan::RemoveBlock {
            fluid: target_fluid,
            pos,
        },
        None => DrainPlan::Empty,
    }
}

/// Plan a single 1000 mB fluid placement starting at `origin`, matching Create's
/// `FluidFillingBehaviour` (bottom-up, closest-first within `max_range`).
pub fn plan_fill(
    origin: Pos,
    fluid: Fluid,
    max_range: i32,
    max_visited: usize,
    mut can_traverse: impl FnMut(Pos) -> bool,
    mut can_place_source: impl FnMut(Pos) -> bool,
) -> Option<Pos> {
    if !fluid.has_world_state() {
        return None;
    }

    let mut visited = BTreeSet::new();
    let mut queue = VecDeque::new();
    visited.insert(origin);
    queue.push_back(origin);

    let mut best: Option<(i32, i32, Pos)> = None;
    let max_dist_sq = max_range.saturating_mul(max_range);

    while let Some(pos) = queue.pop_front() {
        if visited.len() > max_visited {
            break;
        }

        if can_place_source(pos) {
            let dx = pos[0] - origin[0];
            let dy = pos[1] - origin[1];
            let dz = pos[2] - origin[2];
            let dist_sq = dx * dx + dy * dy + dz * dz;
            // Lowest Y first, then closest to origin.
            let candidate = (pos[1], dist_sq, pos);
            if best.is_none_or(|b| (candidate.0, candidate.1) < (b.0, b.1)) {
                best = Some(candidate);
            }
        }

        // Expand downward and horizontally (never above origin.y).
        const OFFSETS: [Pos; 5] = [[0, -1, 0], [1, 0, 0], [-1, 0, 0], [0, 0, 1], [0, 0, -1]];
        for off in OFFSETS {
            let next = [pos[0] + off[0], pos[1] + off[1], pos[2] + off[2]];
            if next[1] > origin[1] || visited.contains(&next) {
                continue;
            }
            let ndx = next[0] - origin[0];
            let ndy = next[1] - origin[1];
            let ndz = next[2] - origin[2];
            if ndx * ndx + ndy * ndy + ndz * ndz > max_dist_sq {
                continue;
            }
            if can_traverse(next) {
                visited.insert(next);
                queue.push_back(next);
            }
        }
    }

    best.map(|(_, _, pos)| pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hose_extends_retracts_and_stops_at_obstacles() {
        let mut hose = HosePulleyState::default();
        assert_eq!(hose.tip_pos([0, 10, 0]), [0, 9, 0]);

        assert!(hose.tick_motion(64.0, false, 64.0));
        assert!((hose.offset - 0.125).abs() < 1e-6);

        // Blocked below snaps back to integer floor.
        hose.offset = 2.4;
        hose.tick_motion(64.0, true, 64.0);
        assert_eq!(hose.offset, 2.0);

        // Retracting clamps at 0.0.
        hose.offset = 0.05;
        hose.tick_motion(-64.0, false, 64.0);
        assert_eq!(hose.offset, 0.0);
    }

    #[test]
    fn finite_pool_drains_top_down_farthest_first() {
        let mut pool: BTreeSet<Pos> =
            BTreeSet::from([[0, 5, 0], [1, 5, 0], [0, 6, 0], [1, 6, 0], [2, 6, 0]]);

        // Highest & farthest block is [2, 6, 0].
        let first = plan_drain([0, 5, 0], 16, 100, |p| {
            pool.contains(&p).then_some(Fluid::Water)
        });
        assert_eq!(
            first,
            DrainPlan::RemoveBlock {
                fluid: Fluid::Water,
                pos: [2, 6, 0]
            }
        );
        pool.remove(&[2, 6, 0]);

        let second = plan_drain([0, 5, 0], 16, 100, |p| {
            pool.contains(&p).then_some(Fluid::Water)
        });
        assert_eq!(
            second,
            DrainPlan::RemoveBlock {
                fluid: Fluid::Water,
                pos: [1, 6, 0]
            }
        );
    }

    #[test]
    fn large_pool_triggers_bottomless_infinite_drain() {
        let plan = plan_drain([0, 10, 0], 32, 25, |p| {
            ((0..6).contains(&p[0]) && (0..6).contains(&p[2]) && p[1] == 10).then_some(Fluid::Lava)
        });
        assert_eq!(plan, DrainPlan::Infinite(Fluid::Lava));
    }

    #[test]
    fn pool_fill_places_bottom_up_closest_first() {
        let space =
            |p: Pos| (0..=2).contains(&p[0]) && (0..=2).contains(&p[2]) && (3..=5).contains(&p[1]);
        let target = plan_fill([1, 5, 1], Fluid::Water, 16, 256, space, space);
        assert_eq!(target, Some([1, 3, 1]));
    }
}
