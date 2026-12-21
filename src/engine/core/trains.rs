// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! Train track graph, signal blocks, station schedules, and train kinematics
//! from Create 6.0.10.

use crate::kinetics::Pos;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, BinaryHeap};

/// Default maximum train speed in blocks per second (`AllConfigs.server().trains.trainTopSpeed`).
pub const MAX_TRAIN_SPEED: f32 = 28.0;

/// Default train acceleration in blocks per second^2.
pub const TRAIN_ACCELERATION: f32 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SignalState {
    Green,
    Yellow,
    Red,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrackEdge {
    pub to: Pos,
    pub length: f32,
    pub signal_block: u32,
}

/// Directed railway track graph (`TrackGraph`) supporting shortest-path routing
/// and signal-block occupancy checks.
#[derive(Clone, Debug, Default)]
pub struct TrackGraph {
    edges: BTreeMap<Pos, Vec<TrackEdge>>,
    stations: BTreeMap<String, Pos>,
    occupied_blocks: BTreeSet<u32>,
}

#[derive(Copy, Clone, PartialEq)]
struct HeapState {
    cost: f32,
    node: Pos,
}

impl Eq for HeapState {}

impl Ord for HeapState {
    fn cmp(&self, other: &Self) -> Ordering {
        other
            .cost
            .total_cmp(&self.cost)
            .then_with(|| self.node.cmp(&other.node))
    }
}

impl PartialOrd for HeapState {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl TrackGraph {
    pub fn connect(&mut self, a: Pos, b: Pos, length: f32, signal_block: u32) {
        let len = length.max(0.1);
        self.edges.entry(a).or_default().push(TrackEdge {
            to: b,
            length: len,
            signal_block,
        });
        self.edges.entry(b).or_default().push(TrackEdge {
            to: a,
            length: len,
            signal_block,
        });
    }

    pub fn register_station(&mut self, name: impl Into<String>, pos: Pos) {
        self.stations.insert(name.into(), pos);
    }

    pub fn station_pos(&self, name: &str) -> Option<Pos> {
        self.stations.get(name).copied()
    }

    pub fn set_block_occupied(&mut self, block_id: u32, occupied: bool) {
        if occupied {
            self.occupied_blocks.insert(block_id);
        } else {
            self.occupied_blocks.remove(&block_id);
        }
    }

    pub fn signal_state(&self, block_id: u32) -> SignalState {
        if self.occupied_blocks.contains(&block_id) {
            SignalState::Red
        } else {
            SignalState::Green
        }
    }

    /// Shortest-path route from `start` to `goal` using Dijkstra's algorithm.
    pub fn find_route(&self, start: Pos, goal: Pos) -> Option<(Vec<Pos>, f32)> {
        if start == goal {
            return Some((vec![start], 0.0));
        }
        let mut dist: BTreeMap<Pos, f32> = BTreeMap::new();
        let mut prev: BTreeMap<Pos, Pos> = BTreeMap::new();
        let mut heap = BinaryHeap::new();

        dist.insert(start, 0.0);
        heap.push(HeapState {
            cost: 0.0,
            node: start,
        });

        while let Some(HeapState { cost, node }) = heap.pop() {
            if node == goal {
                let mut path = vec![goal];
                let mut cur = goal;
                while let Some(&p) = prev.get(&cur) {
                    path.push(p);
                    cur = p;
                }
                path.reverse();
                return Some((path, cost));
            }
            if cost > *dist.get(&node).unwrap_or(&f32::INFINITY) {
                continue;
            }
            if let Some(neighbors) = self.edges.get(&node) {
                for edge in neighbors {
                    let next_cost = cost + edge.length;
                    if next_cost < *dist.get(&edge.to).unwrap_or(&f32::INFINITY) {
                        dist.insert(edge.to, next_cost);
                        prev.insert(edge.to, node);
                        heap.push(HeapState {
                            cost: next_cost,
                            node: edge.to,
                        });
                    }
                }
            }
        }
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ScheduleEntry {
    TravelToStation(String),
    WaitTicks(u32),
}

#[derive(Clone, Debug, PartialEq)]
pub struct TrainState {
    pub name: String,
    pub speed: f32,
    pub target_speed: f32,
    pub distance_remaining: f32,
    pub schedule: Vec<ScheduleEntry>,
    pub schedule_index: usize,
    pub wait_ticks: u32,
}

impl TrainState {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            speed: 0.0,
            target_speed: MAX_TRAIN_SPEED,
            distance_remaining: 0.0,
            schedule: Vec::new(),
            schedule_index: 0,
            wait_ticks: 0,
        }
    }

    /// Advance train motion by one tick (1/20th second). Returns `true` when arriving at destination.
    pub fn tick(&mut self, signal_clear: bool) -> bool {
        let dt = 1.0 / 20.0;
        let max_v = if signal_clear && self.distance_remaining > 0.0 {
            // Braking distance v^2 / (2a)
            let brake_v = (2.0 * TRAIN_ACCELERATION * self.distance_remaining).sqrt();
            self.target_speed.min(MAX_TRAIN_SPEED).min(brake_v)
        } else {
            0.0
        };

        let dv = TRAIN_ACCELERATION * dt;
        if self.speed < max_v {
            self.speed = (self.speed + dv).min(max_v);
        } else {
            self.speed = (self.speed - dv).max(max_v);
        }

        if self.distance_remaining > 0.0 && self.speed > 0.0 {
            self.distance_remaining = (self.distance_remaining - self.speed * dt).max(0.0);
            if self.distance_remaining <= 1e-3 {
                self.distance_remaining = 0.0;
                self.speed = 0.0;
                return true;
            }
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn track_graph_finds_shortest_route_and_reports_signals() {
        let mut graph = TrackGraph::default();
        graph.connect([0, 64, 0], [10, 64, 0], 10.0, 1);
        graph.connect([10, 64, 0], [20, 64, 0], 10.0, 2);
        graph.connect([0, 64, 0], [20, 64, 0], 35.0, 3);
        graph.register_station("Central", [0, 64, 0]);
        graph.register_station("Quarry", [20, 64, 0]);

        let (path, dist) = graph
            .find_route(
                graph.station_pos("Central").unwrap(),
                graph.station_pos("Quarry").unwrap(),
            )
            .unwrap();
        assert_eq!(path, vec![[0, 64, 0], [10, 64, 0], [20, 64, 0]]);
        assert!((dist - 20.0).abs() < 1e-4);

        assert_eq!(graph.signal_state(1), SignalState::Green);
        graph.set_block_occupied(1, true);
        assert_eq!(graph.signal_state(1), SignalState::Red);
    }

    #[test]
    fn train_accelerates_brakes_and_docks_smoothly() {
        let mut train = TrainState::new("Express 1");
        train.distance_remaining = 5.0;
        let mut arrived = false;
        for _ in 0..400 {
            if train.tick(true) {
                arrived = true;
                break;
            }
        }
        assert!(arrived);
        assert_eq!(train.speed, 0.0);
        assert_eq!(train.distance_remaining, 0.0);
    }
}
