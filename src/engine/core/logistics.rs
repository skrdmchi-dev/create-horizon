// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! Create 6.0 Logistics & Packaging engine: Packager, Repackager, Frogport,
//! Chain Conveyor, Stock Link, Factory Gauge, and Address wildcard matching.

use std::collections::BTreeMap;

/// Maximum item stacks inside a single cardboard package (`PackageItem.SLOTS`).
pub const PACKAGE_SLOTS: usize = 9;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Package {
    pub address: String,
    pub stacks: Vec<(String, u32)>,
}

impl Package {
    pub fn new(address: impl Into<String>) -> Self {
        Self {
            address: address.into(),
            stacks: Vec::new(),
        }
    }

    pub fn add_stack(&mut self, item_id: impl Into<String>, count: u32) -> bool {
        if self.stacks.len() >= PACKAGE_SLOTS || count == 0 {
            return false;
        }
        self.stacks.push((item_id.into(), count));
        true
    }
}

/// Match a package address against a Frogport/Postbox filter pattern supporting
/// `*` wildcards (case-insensitive, matching Create 6.0 `PackageItem.matchAddress`).
pub fn match_address(address: &str, filter: &str) -> bool {
    let filter = filter.trim();
    if filter.is_empty() {
        return false;
    }
    let addr = address.trim().to_ascii_lowercase();
    let pat = filter.to_ascii_lowercase();
    wildcard_match(addr.as_bytes(), pat.as_bytes())
}

fn wildcard_match(text: &[u8], pattern: &[u8]) -> bool {
    let (mut ti, mut pi) = (0usize, 0usize);
    let (mut star_p, mut star_t) = (None, 0usize);
    while ti < text.len() {
        if pi < pattern.len() && (pattern[pi] == b'?' || pattern[pi] == text[ti]) {
            ti += 1;
            pi += 1;
        } else if pi < pattern.len() && pattern[pi] == b'*' {
            star_p = Some(pi);
            pi += 1;
            star_t = ti;
        } else if let Some(sp) = star_p {
            pi = sp + 1;
            star_t += 1;
            ti = star_t;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == b'*' {
        pi += 1;
    }
    pi == pattern.len()
}

/// Factory Gauge restock rule: monitors an item count in a `LogisticsNetwork`
/// and emits a restock request when stock falls below `target_count`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FactoryGauge {
    pub item_id: String,
    pub target_count: u32,
    pub address: String,
}

impl FactoryGauge {
    /// Returns the deficit to request if current network stock is below `target_count`.
    pub fn restock_needed(&self, network: &LogisticsNetwork) -> u32 {
        let have = network.stock_of(&self.item_id);
        self.target_count.saturating_sub(have)
    }
}

/// Shared stock ledger across all `StockLink`s on a logistics network ID.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LogisticsNetwork {
    inventory: BTreeMap<String, u32>,
}

impl LogisticsNetwork {
    pub fn set_stock(&mut self, item_id: impl Into<String>, count: u32) {
        let id = item_id.into();
        if count == 0 {
            self.inventory.remove(&id);
        } else {
            self.inventory.insert(id, count);
        }
    }

    pub fn stock_of(&self, item_id: &str) -> u32 {
        self.inventory.get(item_id).copied().unwrap_or(0)
    }

    /// Fulfill a request for `amount` of `item_id` into one or more 9-slot `Package`s.
    pub fn request_package(
        &mut self,
        item_id: &str,
        amount: u32,
        max_stack: u32,
        address: &str,
    ) -> Vec<Package> {
        let available = self.stock_of(item_id);
        let mut remaining = amount.min(available);
        if remaining == 0 || max_stack == 0 {
            return Vec::new();
        }
        self.set_stock(item_id, available - remaining);

        let mut packages = Vec::new();
        while remaining > 0 {
            let mut pkg = Package::new(address);
            while remaining > 0 && pkg.stacks.len() < PACKAGE_SLOTS {
                let take = remaining.min(max_stack);
                pkg.add_stack(item_id, take);
                remaining -= take;
            }
            packages.push(pkg);
        }
        packages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn frogport_address_wildcard_matching() {
        assert!(match_address("Storage/Iron", "storage/*"));
        assert!(match_address("Workshop", "workshop"));
        assert!(match_address("Line-A-Out", "*-a-*"));
        assert!(!match_address("Storage/Gold", "storage/iron"));
        assert!(!match_address("Any", ""));
    }

    #[test]
    fn logistics_network_packs_requests_and_factory_gauge_tracks_deficit() {
        let mut net = LogisticsNetwork::default();
        net.set_stock("minecraft:iron_ingot", 100);

        let gauge = FactoryGauge {
            item_id: "minecraft:iron_ingot".to_owned(),
            target_count: 128,
            address: "Smeltery".to_owned(),
        };
        assert_eq!(gauge.restock_needed(&net), 28);

        let pkgs = net.request_package("minecraft:iron_ingot", 80, 64, "Factory");
        assert_eq!(pkgs.len(), 1);
        assert_eq!(pkgs[0].address, "Factory");
        assert_eq!(
            pkgs[0].stacks,
            vec![
                ("minecraft:iron_ingot".to_owned(), 64),
                ("minecraft:iron_ingot".to_owned(), 16),
            ]
        );
        assert_eq!(net.stock_of("minecraft:iron_ingot"), 20);
    }
}
