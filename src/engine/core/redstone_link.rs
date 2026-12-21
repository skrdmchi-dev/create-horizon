// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! RedstoneLinkNetworkHandler and Frequency rules from Create 6.0.10.

use crate::kinetics::Pos;
use std::collections::BTreeMap;

/// Two-item frequency pair identifying a wireless redstone channel.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Frequency {
    pub first: String,
    pub second: String,
}

impl Frequency {
    pub fn new(first: impl Into<String>, second: impl Into<String>) -> Self {
        Self {
            first: first.into(),
            second: second.into(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LinkRole {
    Transmitter,
    Receiver,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LinkNode {
    pub pos: Pos,
    pub frequency: Frequency,
    pub role: LinkRole,
    pub power: u8,
}

/// Dimension-scoped wireless Redstone Link network (`RedstoneLinkNetworkHandler`).
#[derive(Clone, Debug, Default)]
pub struct RedstoneLinkNetwork {
    nodes: BTreeMap<Pos, LinkNode>,
}

impl RedstoneLinkNetwork {
    /// Register or update a transmitter or receiver. Returns the list of receiver
    /// positions on affected frequencies whose signal may have changed.
    pub fn upsert(&mut self, node: LinkNode) -> Vec<Pos> {
        let mut affected_freqs = vec![node.frequency.clone()];
        if let Some(old) = self.nodes.insert(node.pos, node)
            && old.frequency != affected_freqs[0]
        {
            affected_freqs.push(old.frequency);
        }
        self.receivers_for(&affected_freqs)
    }

    /// Remove a link node (block broken/unloaded). Returns affected receiver positions.
    pub fn remove(&mut self, pos: Pos) -> Vec<Pos> {
        let Some(old) = self.nodes.remove(&pos) else {
            return Vec::new();
        };
        self.receivers_for(&[old.frequency])
    }

    /// Compute the active wireless power (`0..=15`) on `frequency` as the maximum
    /// power across all transmitters on that channel.
    pub fn channel_power(&self, frequency: &Frequency) -> u8 {
        self.nodes
            .values()
            .filter(|n| n.role == LinkRole::Transmitter && &n.frequency == frequency)
            .map(|n| n.power.min(15))
            .max()
            .unwrap_or(0)
    }

    /// Get the received redstone power (`0..=15`) for a receiver at `pos`.
    pub fn received_power(&self, pos: Pos) -> u8 {
        let Some(node) = self.nodes.get(&pos) else {
            return 0;
        };
        if node.role != LinkRole::Receiver {
            return 0;
        }
        self.channel_power(&node.frequency)
    }

    fn receivers_for(&self, freqs: &[Frequency]) -> Vec<Pos> {
        self.nodes
            .values()
            .filter(|n| n.role == LinkRole::Receiver && freqs.contains(&n.frequency))
            .map(|n| n.pos)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wireless_link_takes_max_transmitter_power_and_clears_on_removal() {
        let mut net = RedstoneLinkNetwork::default();
        let ch = Frequency::new("minecraft:stone", "minecraft:redstone");

        net.upsert(LinkNode {
            pos: [10, 64, 10],
            frequency: ch.clone(),
            role: LinkRole::Receiver,
            power: 0,
        });
        assert_eq!(net.received_power([10, 64, 10]), 0);

        let notified = net.upsert(LinkNode {
            pos: [0, 64, 0],
            frequency: ch.clone(),
            role: LinkRole::Transmitter,
            power: 7,
        });
        assert_eq!(notified, vec![[10, 64, 10]]);
        assert_eq!(net.received_power([10, 64, 10]), 7);

        // Second stronger transmitter raises channel power to 15.
        net.upsert(LinkNode {
            pos: [1, 64, 0],
            frequency: ch.clone(),
            role: LinkRole::Transmitter,
            power: 15,
        });
        assert_eq!(net.received_power([10, 64, 10]), 15);

        // Removing stronger transmitter falls back to 7.
        net.remove([1, 64, 0]);
        assert_eq!(net.received_power([10, 64, 10]), 7);

        // Removing last transmitter drops channel to 0.
        net.remove([0, 64, 0]);
        assert_eq!(net.received_power([10, 64, 10]), 0);
    }

    #[test]
    fn channels_are_strictly_isolated_by_frequency_pair() {
        let mut net = RedstoneLinkNetwork::default();
        let a = Frequency::new("minecraft:oak_planks", "");
        let b = Frequency::new("", "minecraft:oak_planks");

        net.upsert(LinkNode {
            pos: [0, 0, 0],
            frequency: a.clone(),
            role: LinkRole::Transmitter,
            power: 12,
        });
        net.upsert(LinkNode {
            pos: [5, 0, 0],
            frequency: b.clone(),
            role: LinkRole::Receiver,
            power: 0,
        });
        assert_eq!(net.received_power([5, 0, 0]), 0);
    }
}
