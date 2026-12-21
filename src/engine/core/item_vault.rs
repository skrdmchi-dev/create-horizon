// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! ItemVaultBlockEntity multiblock geometry and bulk inventory rules from Create 6.0.10.

use crate::kinetics::{Axis, Pos};

/// Stacks stored per Item Vault block (`AllConfigs.server().logistics.vaultCapacity`).
pub const SLOTS_PER_BLOCK: usize = 20;

/// Maximum cross-section width/height of an Item Vault (1x1, 2x2, or 3x3).
pub const MAX_RADIUS: i32 = 3;

/// Maximum length multiplier per radius block (`3x3x9` = 81 blocks = 1,620 stacks).
pub const LENGTH_MULTIPLIER: i32 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Vault {
    pub root: Pos,
    /// Horizontal vault axis (`Axis::X` or `Axis::Z`).
    pub axis: Axis,
    pub radius: i32,
    pub length: i32,
}

impl Vault {
    pub fn new(root: Pos, axis: Axis, radius: i32, length: i32) -> Option<Self> {
        if axis == Axis::Y || !(1..=MAX_RADIUS).contains(&radius) {
            return None;
        }
        let max_len = radius * LENGTH_MULTIPLIER;
        if !(1..=max_len).contains(&length) {
            return None;
        }
        Some(Self {
            root,
            axis,
            radius,
            length,
        })
    }

    pub fn single(root: Pos, axis: Axis) -> Self {
        Self {
            root,
            axis: if axis == Axis::X { Axis::X } else { Axis::Z },
            radius: 1,
            length: 1,
        }
    }

    pub fn volume(self) -> usize {
        (self.radius * self.radius * self.length) as usize
    }

    pub fn slot_count(self) -> usize {
        self.volume() * SLOTS_PER_BLOCK
    }

    pub fn is_large(self) -> bool {
        self.radius > 1
    }

    pub fn contains(self, [x, y, z]: Pos) -> bool {
        let [rx, ry, rz] = self.root;
        let in_y = (ry..ry + self.radius).contains(&y);
        match self.axis {
            Axis::X => {
                in_y && (rx..rx + self.length).contains(&x) && (rz..rz + self.radius).contains(&z)
            }
            _ => in_y && (rx..rx + self.radius).contains(&x) && (rz..rz + self.length).contains(&z),
        }
    }

    pub fn parts(self) -> Vec<Pos> {
        let [rx, ry, rz] = self.root;
        let mut out = Vec::with_capacity(self.volume());
        let (dx_max, dz_max) = match self.axis {
            Axis::X => (self.length, self.radius),
            _ => (self.radius, self.length),
        };
        for dy in 0..self.radius {
            for dx in 0..dx_max {
                for dz in 0..dz_max {
                    out.push([rx + dx, ry + dy, rz + dz]);
                }
            }
        }
        out
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultStack {
    pub item_id: String,
    pub count: u32,
    pub max_stack: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VaultInventory {
    slots: Vec<Option<VaultStack>>,
}

impl VaultInventory {
    pub fn new(slot_count: usize) -> Self {
        Self {
            slots: vec![None; slot_count],
        }
    }

    pub fn capacity(&self) -> usize {
        self.slots.len()
    }

    pub fn occupied_slots(&self) -> usize {
        self.slots.iter().filter(|s| s.is_some()).count()
    }

    /// Insert `count` of `item_id`, merging into existing stacks first, then empty slots.
    /// Returns the number of items actually inserted.
    pub fn insert(&mut self, item_id: &str, mut count: u32, max_stack: u32, simulate: bool) -> u32 {
        if count == 0 || max_stack == 0 {
            return 0;
        }
        let original = count;
        let mut working = if simulate {
            Some(self.slots.clone())
        } else {
            None
        };
        let target = working.as_mut().unwrap_or(&mut self.slots);

        for slot in target.iter_mut() {
            if count == 0 {
                break;
            }
            if let Some(stack) = slot
                && stack.item_id == item_id
                && stack.count < stack.max_stack
            {
                let add = count.min(stack.max_stack - stack.count);
                stack.count += add;
                count -= add;
            }
        }
        for slot in target.iter_mut() {
            if count == 0 {
                break;
            }
            if slot.is_none() {
                let add = count.min(max_stack);
                *slot = Some(VaultStack {
                    item_id: item_id.to_owned(),
                    count: add,
                    max_stack,
                });
                count -= add;
            }
        }
        original - count
    }

    /// Extract up to `max_count` of an optional filter `item_id` (or first occupied slot).
    pub fn extract(
        &mut self,
        filter: Option<&str>,
        max_count: u32,
        simulate: bool,
    ) -> Option<(String, u32)> {
        if max_count == 0 {
            return None;
        }
        let idx = self.slots.iter().position(|slot| match (slot, filter) {
            (Some(s), Some(f)) => s.item_id == f && s.count > 0,
            (Some(s), None) => s.count > 0,
            _ => false,
        })?;
        let stack = self.slots[idx].as_ref()?;
        let take = stack.count.min(max_count);
        let id = stack.item_id.clone();
        if !simulate && let Some(s) = self.slots[idx].as_mut() {
            s.count -= take;
            if s.count == 0 {
                self.slots[idx] = None;
            }
        }
        Some((id, take))
    }

    /// Fill fraction in `[0.0, 1.0]` used by Redstone Comparators and Threshold Switches.
    pub fn fill_fraction(&self) -> f32 {
        if self.slots.is_empty() {
            return 0.0;
        }
        let sum: f32 = self
            .slots
            .iter()
            .filter_map(|s| s.as_ref())
            .map(|s| s.count as f32 / s.max_stack.max(1) as f32)
            .sum();
        (sum / self.slots.len() as f32).clamp(0.0, 1.0)
    }

    pub fn comparator(&self) -> i32 {
        let frac = self.fill_fraction();
        if frac <= 0.0 {
            0
        } else {
            1 + (frac * 14.0).floor() as i32
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn max_3x3x9_vault_holds_1620_stacks() {
        let v = Vault::new([0, 64, 0], Axis::Z, 3, 9).unwrap();
        assert_eq!(v.volume(), 81);
        assert_eq!(v.slot_count(), 1_620);
        assert!(v.is_large());
        assert!(v.contains([2, 66, 8]));
        assert!(!v.contains([3, 64, 0]));
        assert!(Vault::new([0, 64, 0], Axis::Z, 3, 10).is_none());
        assert!(Vault::new([0, 64, 0], Axis::Y, 1, 1).is_none());
    }

    #[test]
    fn vault_inventory_merges_extracts_and_reports_comparator() {
        let mut inv = VaultInventory::new(20);
        assert_eq!(inv.comparator(), 0);
        assert_eq!(inv.insert("minecraft:iron_ingot", 100, 64, true), 100);
        assert_eq!(inv.occupied_slots(), 0);

        assert_eq!(inv.insert("minecraft:iron_ingot", 100, 64, false), 100);
        assert_eq!(inv.occupied_slots(), 2);
        assert!(inv.comparator() >= 1);

        assert_eq!(
            inv.extract(Some("minecraft:iron_ingot"), 40, false),
            Some(("minecraft:iron_ingot".to_owned(), 40))
        );
        assert_eq!(inv.occupied_slots(), 2);
    }
}
