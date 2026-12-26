// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT
// RotationPropagator connection equations and KineticNetwork stress accounting.
use std::collections::{BTreeMap, VecDeque};
pub type Pos = [i32; 3];
pub const MAX_NODES: usize = 4096;
pub const MAX_RPM: f32 = 256.0;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}
impl Axis {
    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::X => "x",
            Self::Y => "y",
            Self::Z => "z",
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Motor {
        facing: Pos,
        rpm: f32,
        capacity: f32,
    },
    WaterWheel {
        rpm: f32,
        capacity: f32,
    },
    Shaft,
    CrushingWheel,
    GantryShaft {
        facing: crate::placement::Direction,
        powered: bool,
    },
    GantryCarriage {
        facing: crate::placement::Direction,
    },
    /// BeltBlockEntity propagates unchanged RPM between segments sharing a
    /// controller. Only pulley segments expose the ordinary shaft axis.
    Belt {
        controller: Pos,
        index: i32,
        pulley: bool,
        diagonal: bool,
    },
    Cog {
        large: bool,
    },
    EncasedCog {
        large: bool,
        top_shaft: bool,
        bottom_shaft: bool,
    },
    Press,
    /// A Mechanical Saw facing up or down: a shaft on both sides.
    VerticalSaw,
    LinearActuator,
    Millstone,
    /// MechanicalMixerBlock is a fixed-Y small cog without a shaft port.
    Mixer,
    /// Horizontal small cog without an exposed shaft.
    Crafter,
    /// A Mechanical Pump is a small cog without a shaft on either fluid port.
    Pump,
    /// A Mechanical Arm is a fixed-Y small cog without an exposed shaft.
    MechanicalArm,
    Consumer {
        facing: Pos,
        impact: f32,
    },
    Gearbox,
    /// A Chain Conveyor: a shaft along y, and the same speed for the conveyors its chains lead to.
    ChainConveyor {
        links: [Option<Pos>; crate::chain_conveyor::MAX_CONNECTIONS],
    },
    /// Enclosed chains connect even when their shaft axes differ. An adjustable
    /// gearshift's signal only changes its ratio across a chain link.
    Chain {
        state: crate::chain_drive::State,
        signal: u8,
    },
    Clutch {
        powered: bool,
    },
    Gearshift {
        powered: bool,
    },
    /// Rotational Speed Controller meshes with a perpendicular Large Cogwheel above it.
    SpeedController {
        target_rpm: f32,
    },
    /// Sequenced Gearshift decouples when `modifier == 0.0` or scales/reverses by `modifier` on the
    /// side that isn't driven: 1 or -1 along its axis.
    SequencedGearshift {
        modifier: f32,
        output: i32,
    },
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Node {
    pub pos: Pos,
    pub axis: Axis,
    pub kind: Kind,
}
impl Node {
    pub fn shaft_port(self, delta: Pos) -> bool {
        if delta.iter().map(|v| v.abs()).sum::<i32>() != 1 {
            return false;
        }
        match self.kind {
            Kind::Motor { facing, .. } => delta == facing,
            Kind::Consumer { facing, .. } => delta == facing,
            Kind::Millstone => delta == [0, -1, 0],
            Kind::Mixer | Kind::Crafter | Kind::Pump | Kind::MechanicalArm => false,
            Kind::Belt { pulley: false, .. } => false,
            Kind::Gearbox => delta[self.axis.index()] == 0,
            Kind::EncasedCog {
                top_shaft,
                bottom_shaft,
                ..
            } => match delta[self.axis.index()] {
                1 => top_shaft,
                -1 => bottom_shaft,
                _ => false,
            },
            _ => delta[self.axis.index()].abs() == 1,
        }
    }
    /// Rotation at this face / local reference rotation. A gearbox's reference
    /// is its first positive shaft axis. This is a basis, not its NBT Speed.
    pub fn port_modifier(self, delta: Pos) -> f32 {
        let Some(axis) = delta.iter().position(|v| *v != 0) else {
            return 1.0;
        };
        match self.kind {
            Kind::Gearbox => {
                let reference = (0..3).find(|i| *i != self.axis.index()).unwrap();
                delta[axis] as f32 * if axis == reference { 1.0 } else { -1.0 }
            }
            Kind::Gearshift { powered: true } if delta[axis] < 0 => -1.0,
            Kind::SequencedGearshift { modifier, output }
                if modifier.abs() > 1e-4 && delta[axis] == output =>
            {
                modifier
            }
            _ => 1.0,
        }
    }
    fn half(self, delta: Pos) -> u8 {
        if matches!(self.kind, Kind::Clutch { powered: true })
            || matches!(self.kind, Kind::SequencedGearshift { modifier, .. } if modifier.abs() <= 1e-4)
        {
            u8::from(delta[self.axis.index()] < 0)
        } else {
            0
        }
    }
    /// Stress units consumed per RPM by this node.
    pub fn impact(self) -> f32 {
        match self.kind {
            Kind::Press | Kind::CrushingWheel => 8.0,
            Kind::Millstone | Kind::Mixer | Kind::LinearActuator | Kind::Pump | Kind::VerticalSaw => 4.0,
            Kind::Consumer { impact, .. } => impact,
            Kind::Crafter | Kind::MechanicalArm => 2.0,
            Kind::ChainConveyor { .. } => 1.0,
            _ => 0.0,
        }
    }
    /// Where this can pass rotation on to, from here.
    fn reach(self) -> impl Iterator<Item = Pos> {
        let near = (-1..=1).flat_map(|x| (-1..=1).flat_map(move |y| (-1..=1).map(move |z| [x, y, z])));
        let links = match self.kind {
            Kind::ChainConveyor { links } => links,
            _ => Default::default(),
        };
        near.filter(|o: &Pos| (1..=2).contains(&o.iter().map(|n| n.abs()).sum::<i32>()))
            .chain(links.into_iter().flatten())
    }
    fn cog(self) -> Option<bool> {
        match self.kind {
            Kind::Cog { large } | Kind::EncasedCog { large, .. } => Some(large),
            Kind::Millstone | Kind::Mixer | Kind::Crafter | Kind::Pump | Kind::MechanicalArm => {
                Some(false)
            }
            _ => None,
        }
    }
}
/// Exact 1:1 `RotationPropagator.isLargeCogToSpeedController` (`SpeedControllerBlockEntity.java`):
/// Returns `Some(target_rpm)` when `from` and `to` form a valid Rotational Speed Controller <->
/// perpendicular horizontal Large Cogwheel pair directly above the controller.
pub fn speed_controller_link(from: Node, to: Node) -> Option<f32> {
    let delta: Pos = std::array::from_fn(|i| to.pos[i] - from.pos[i]);
    match (from.kind, to.kind) {
        (Kind::SpeedController { target_rpm }, Kind::Cog { large: true })
            if delta == [0, 1, 0]
                && to.axis != from.axis
                && to.axis != Axis::Y
                && target_rpm.abs() > 1e-4 =>
        {
            Some(target_rpm)
        }
        (Kind::Cog { large: true }, Kind::SpeedController { target_rpm })
            if delta == [0, -1, 0]
                && from.axis != to.axis
                && from.axis != Axis::Y
                && target_rpm.abs() > 1e-4 =>
        {
            Some(target_rpm)
        }
        _ => None,
    }
}

/// Target reference RPM / source reference RPM. A powered clutch's two
/// independent shaft halves are separated by the graph, not by deleting ports.
pub fn ratio(from: Node, to: Node) -> Option<f32> {
    let delta: Pos = std::array::from_fn(|i| to.pos[i] - from.pos[i]);
    let distance: i32 = delta.iter().map(|n| n.abs()).sum();
    if distance == 1 && from.shaft_port(delta) && to.shaft_port(delta.map(|v| -v)) {
        return Some(from.port_modifier(delta) / to.port_modifier(delta.map(|v| -v)));
    }
    if let (Kind::ChainConveyor { links: a }, Kind::ChainConveyor { links: b }) = (from.kind, to.kind) {
        return (a.contains(&Some(delta)) && b.contains(&Some(delta.map(|v| -v)))).then_some(1.0);
    }
    match (from.kind, to.kind) {
        (
            Kind::GantryShaft {
                facing: rail,
                powered: true,
            },
            Kind::GantryCarriage { facing: mount },
        ) if delta == mount.vector() => {
            return crate::contraption::gantry::pinion_ratio(rail, mount);
        }
        (
            Kind::GantryCarriage { facing: mount },
            Kind::GantryShaft {
                facing: rail,
                powered: true,
            },
        ) if delta == mount.opposite().vector() => {
            return crate::contraption::gantry::pinion_ratio(rail, mount);
        }
        _ => {}
    }
    if distance == 1
        && let (
            Kind::Chain {
                state: a,
                signal: input,
            },
            Kind::Chain {
                state: b,
                signal: output,
            },
        ) = (from.kind, to.kind)
        && let Some(direction) = crate::placement::Direction::from_vector(delta)
        && a.connected(b, direction)
    {
        return Some(crate::chain_drive::modifier(input) / crate::chain_drive::modifier(output));
    }
    // BeltBlockEntity.propagateRotationTo: custom, non-axis links carry 1:1
    // rotation, including sloped neighbors. There is no slope sign inversion.
    if let (
        Kind::Belt {
            controller: a,
            diagonal,
            ..
        },
        Kind::Belt { controller: b, .. },
    ) = (from.kind, to.kind)
        && a == b
        && (distance == 1 || diagonal && distance == 2)
    {
        return Some(1.0);
    }
    if from.cog() == Some(true) && to.cog() == Some(true) && from.axis != to.axis {
        let a = from.axis.index();
        let b = to.axis.index();
        if distance == 2 && delta[a].abs() == 1 && delta[b].abs() == 1 {
            return Some(if (delta[a] > 0) ^ (delta[b] > 0) {
                -1.0
            } else {
                1.0
            });
        }
    }
    if from.axis != to.axis || delta[from.axis.index()] != 0 {
        return None;
    }
    match (from.cog(), to.cog()) {
        (Some(false), Some(false)) if distance == 1 => Some(-1.0),
        (Some(a), Some(b))
            if a != b && distance == 2 && delta.iter().filter(|n| n.abs() == 1).count() == 2 =>
        {
            Some(if a { -2.0 } else { -0.5 })
        }
        _ => None,
    }
}

#[cfg(test)]
mod belt_tests {
    use super::*;

    #[test]
    fn sloped_controller_chain_carries_rpm_without_inversion_and_only_pulleys_have_ports() {
        for (axis, chain_step, motor_offset) in [
            (Axis::X, [0, 0, 1], [1, 0, 0]),
            (Axis::X, [0, 1, 1], [1, 0, 0]),
            (Axis::X, [0, -1, 1], [1, 0, 0]),
            (Axis::Z, [1, 1, 0], [0, 0, 1]),
            (Axis::Z, [1, -1, 0], [0, 0, 1]),
            (Axis::Y, [1, 0, 0], [0, 1, 0]),
            (Axis::X, [0, 1, 0], [1, 0, 0]),
        ] {
            let controller = [0; 3];
            let belt = |index, pulley| Node {
                pos: chain_step.map(|v| v * index),
                axis,
                kind: Kind::Belt {
                    controller,
                    index,
                    pulley,
                    diagonal: chain_step[1] != 0,
                },
            };
            let first = belt(0, true);
            let middle = belt(1, false);
            let end = belt(2, true);
            assert!(first.shaft_port(motor_offset));
            assert!(!middle.shaft_port(motor_offset));
            assert_eq!(ratio(first, middle), Some(1.0));
            assert_eq!(ratio(middle, end), Some(1.0));
            let motor = Node {
                pos: motor_offset,
                axis,
                kind: Kind::Motor {
                    facing: motor_offset.map(|v| -v),
                    rpm: -128.0,
                    capacity: 16.0,
                },
            };
            let nodes = [first, middle, end, motor];
            let network = solve(first, |p| nodes.iter().find(|n| n.pos == p).copied());
            for node in [first, middle, end] {
                assert_eq!(network.speed(node.pos), -128.0);
            }
            let stranger = Node {
                kind: Kind::Belt {
                    controller: [10; 3],
                    index: 1,
                    pulley: false,
                    diagonal: true,
                },
                ..middle
            };
            assert_eq!(ratio(first, stranger), None);
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Status {
    Idle,
    Running,
    Overstressed,
    ConflictingSources,
    InconsistentCycle,
    TooFast,
    TooLarge,
}
#[derive(Clone, Debug)]
pub struct Network {
    pub status: Status,
    pub capacity: f32,
    pub stress: f32,
    pub theoretical: BTreeMap<Pos, f32>,
    pub ports: BTreeMap<(Pos, Pos), f32>,
    pub vertices: Vec<(Pos, u8)>,
}
impl Network {
    pub fn speed(&self, pos: Pos) -> f32 {
        if self.status == Status::Running {
            self.theoretical.get(&pos).copied().unwrap_or(0.0)
        } else {
            0.0
        }
    }
    pub fn port_speed(&self, pos: Pos, direction: Pos) -> f32 {
        if self.status == Status::Running {
            self.ports.get(&(pos, direction)).copied().unwrap_or(0.0)
        } else {
            0.0
        }
    }
}
fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= 0.0001 * a.abs().max(b.abs()).max(1.0)
}
pub fn solve(start: Node, read: impl FnMut(Pos) -> Option<Node>) -> Network {
    solve_half(start, 0, read)
}
/// Every powered clutch has two vertices. Its shafts remain connected to their
/// own neighbors but cannot transmit across the open clutch. No chunks are loaded.
/// Rotational Speed Controllers act as exact Create `SpeedControllerBlockEntity` speed-override
/// boundaries between their shaft sub-network and the top Large Cogwheel sub-network while
/// sharing the same combined stress pool!
pub fn solve_half(start: Node, half: u8, mut read: impl FnMut(Pos) -> Option<Node>) -> Network {
    let first = (start.pos, half);
    let mut nodes = BTreeMap::from([(first, start)]);
    let mut queue = VecDeque::from([(first, start)]);
    let mut failure = None;

    // 1. Discover the full stress-connected graph (including SpeedController <-> Top Large Cog links)
    let mut sc_links: Vec<((Pos, u8), (Pos, u8), f32)> = Vec::new();
    while let Some((key, from)) = queue.pop_front() {
        for offset in from.reach() {
            if from.half(offset) != key.1 {
                continue;
            }
            let pos = std::array::from_fn(|i| from.pos[i] + offset[i]);
            let Some(to) = read(pos) else {
                continue;
            };
            let sc_target = speed_controller_link(from, to);
            let normal_r = if sc_target.is_none() {
                ratio(from, to)
            } else {
                None
            };
            if sc_target.is_none() && normal_r.is_none() {
                continue;
            }
            let target = (pos, to.half(offset.map(|v| -v)));
            if let Some(trpm) = sc_target {
                sc_links.push((key, target, trpm));
            }
            if !nodes.contains_key(&target) {
                if nodes.len() >= MAX_NODES {
                    failure = Some(Status::TooLarge);
                    queue.clear();
                    break;
                }
                nodes.insert(target, to);
                queue.push_back((target, to));
            }
        }
    }

    // 2. Partition `nodes` into normal-ratio sub-components (not crossing SpeedController top links)
    let mut comp_of: BTreeMap<(Pos, u8), usize> = BTreeMap::new();
    let mut factors: BTreeMap<(Pos, u8), f32> = BTreeMap::new();
    let mut comp_count = 0usize;
    let all_keys: Vec<(Pos, u8)> = nodes.keys().copied().collect();
    for seed in all_keys {
        if comp_of.contains_key(&seed) {
            continue;
        }
        let cid = comp_count;
        comp_count += 1;
        comp_of.insert(seed, cid);
        factors.insert(seed, 1.0);
        let mut q = VecDeque::from([seed]);
        while let Some(key) = q.pop_front() {
            let from = nodes[&key];
            for offset in from.reach() {
                if from.half(offset) != key.1 {
                    continue;
                }
                let pos = std::array::from_fn(|i| from.pos[i] + offset[i]);
                let target_half_opt = [0u8, 1u8]
                    .into_iter()
                    .find_map(|h| nodes.get(&(pos, h)).map(|&n| ((pos, h), n)));
                let Some((_, to)) = target_half_opt else {
                    continue;
                };
                let target = (pos, to.half(offset.map(|v| -v)));
                if !nodes.contains_key(&target) {
                    continue;
                }
                let Some(r) = ratio(from, to) else {
                    continue;
                };
                let factor = factors[&key] * r;
                if let Some(&old) = factors.get(&target) {
                    if comp_of.get(&target) == Some(&cid) && !close(old, factor) {
                        failure = Some(Status::InconsistentCycle);
                    }
                } else {
                    comp_of.insert(target, cid);
                    factors.insert(target, factor);
                    q.push_back(target);
                }
            }
        }
    }

    // 3. Seed each sub-component's base speed from its own generators & sum total stress capacity
    let mut comp_base: Vec<Option<f32>> = vec![None; comp_count];
    let mut capacity = 0.0;
    for (key, node) in &nodes {
        if let Kind::Motor {
            rpm,
            capacity: per_rpm,
            ..
        }
        | Kind::WaterWheel {
            rpm,
            capacity: per_rpm,
        } = node.kind
        {
            if !rpm.is_finite() || !per_rpm.is_finite() || per_rpm < 0.0 {
                failure = Some(Status::ConflictingSources);
                continue;
            }
            if rpm == 0.0 {
                continue;
            }
            let cid = comp_of[key];
            let proposed = rpm / factors[key];
            if comp_base[cid].is_some_and(|old: f32| old.signum() != proposed.signum()) {
                failure = Some(Status::ConflictingSources);
            }
            if comp_base[cid].is_none_or(|old| proposed.abs() > old.abs()) {
                comp_base[cid] = Some(proposed);
            }
            capacity += per_rpm * rpm.abs();
        }
    }

    // 4. Propagate exact target_rpm across SpeedController <-> Top Large Cog links!
    //    Matches `SpeedControllerBlockEntity.getConveyedSpeed`: any powered input side drives
    //    the output side at the exact signed `target_rpm` (independent of input RPM magnitude).
    // The side a controller drives must not drive it back, or a target above the input speed
    // would overwrite the input shaft and its motor.
    let mut driven_by: Vec<Option<usize>> = vec![None; comp_count];
    for _ in 0..=comp_count {
        let mut changed = false;
        for &(from_key, to_key, target_rpm) in &sc_links {
            let (Some(&c_from), Some(&c_to)) = (comp_of.get(&from_key), comp_of.get(&to_key))
            else {
                continue;
            };
            if c_from == c_to || driven_by[c_from] == Some(c_to) {
                continue;
            }
            if comp_base[c_from].is_some_and(|b| b.abs() > 1e-4) {
                let proposed = target_rpm / factors[&to_key];
                match comp_base[c_to] {
                    None => {
                        comp_base[c_to] = Some(proposed);
                        driven_by[c_to] = Some(c_from);
                        changed = true;
                    }
                    Some(old) => {
                        if old.signum() != proposed.signum() {
                            // Opposite sources feeding both ends of a Speed Controller
                            failure = Some(Status::ConflictingSources);
                        } else if proposed.abs() > old.abs() + 1e-3 {
                            comp_base[c_to] = Some(proposed);
                            driven_by[c_to] = Some(c_from);
                            changed = true;
                        }
                    }
                }
            }
        }
        if !changed {
            break;
        }
    }

    let any_active = comp_base.iter().any(|b| b.is_some_and(|v| v.abs() > 0.0));
    let stress: f32 = nodes
        .iter()
        .map(|(key, n)| {
            let base = comp_base[comp_of[key]].unwrap_or(0.0);
            n.impact() * (base * factors[key]).abs()
        })
        .sum();
    let too_fast = nodes.keys().any(|key| {
        let base = comp_base[comp_of[key]].unwrap_or(0.0);
        let spd = base * factors[key];
        !spd.is_finite() || spd.abs() > MAX_RPM + 0.01
    });
    let status = failure.unwrap_or_else(|| {
        if too_fast {
            Status::TooFast
        } else if !any_active {
            Status::Idle
        } else if stress > capacity {
            Status::Overstressed
        } else {
            Status::Running
        }
    });
    let mut theoretical = BTreeMap::new();
    let mut ports = BTreeMap::new();
    let vertices = nodes.keys().copied().collect();
    for (key, n) in nodes {
        let base = comp_base[comp_of[&key]].unwrap_or(0.0);
        let speed = base * factors[&key];
        theoretical.entry(n.pos).or_insert(speed);
        for d in [
            [-1, 0, 0],
            [1, 0, 0],
            [0, -1, 0],
            [0, 1, 0],
            [0, 0, -1],
            [0, 0, 1],
        ] {
            if n.shaft_port(d) && n.half(d) == key.1 {
                ports.insert((n.pos, d), speed * n.port_modifier(d));
            }
        }
    }
    Network {
        status,
        capacity,
        stress,
        theoretical,
        ports,
        vertices,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_conveyors_pass_their_speed_along_their_chains() {
        let link = |to: Pos| Kind::ChainConveyor { links: [Some(to), None, None, None] };
        let up = Axis::Y;
        let nodes = [
            Node { pos: [0, -1, 0], axis: up, kind: Kind::Motor { facing: [0, 1, 0], rpm: 64.0, capacity: 16.0 } },
            Node { pos: [0; 3], axis: up, kind: link([9, 3, 0]) },
            Node { pos: [9, 3, 0], axis: up, kind: link([-9, -3, 0]) },
            Node { pos: [9, 4, 0], axis: up, kind: Kind::Shaft },
        ];
        let net = solve(nodes[0], |p| nodes.iter().copied().find(|n| n.pos == p));
        assert_eq!((net.speed([9, 4, 0]), net.stress), (64.0, 128.0));
    }

    fn node(pos: Pos, kind: Kind) -> Node {
        Node {
            pos,
            axis: Axis::X,
            kind,
        }
    }
    fn motor(pos: Pos, rpm: f32, capacity: f32) -> Node {
        node(
            pos,
            Kind::Motor {
                facing: [1, 0, 0],
                rpm,
                capacity,
            },
        )
    }
    fn network(nodes: &[Node]) -> Network {
        solve(nodes[0], |p| nodes.iter().copied().find(|n| n.pos == p))
    }

    #[test]
    fn enclosed_chain_transmits_without_inversion_between_different_shaft_axes() {
        use crate::chain_drive::{Part, State};
        let nodes = [
            motor([0, 0, 0], -32.0, 16384.0),
            Node {
                pos: [1, 0, 0],
                axis: Axis::X,
                kind: Kind::Chain {
                    state: State {
                        axis: Axis::X,
                        first: false,
                        part: Part::Start,
                    },
                    signal: 0,
                },
            },
            Node {
                pos: [1, 0, 1],
                axis: Axis::Y,
                kind: Kind::Chain {
                    state: State {
                        axis: Axis::Y,
                        first: false,
                        part: Part::End,
                    },
                    signal: 0,
                },
            },
            Node {
                pos: [1, 1, 1],
                axis: Axis::Y,
                kind: Kind::Shaft,
            },
            Node {
                pos: [1, 2, 1],
                axis: Axis::Y,
                kind: Kind::Consumer {
                    facing: [0, -1, 0],
                    impact: 2.0,
                },
            },
        ];
        let connected = network(&nodes);
        assert_eq!(connected.status, Status::Running);
        assert_eq!(connected.speed([1, 2, 1]), -32.0);
        assert_eq!(connected.stress, 64.0);
        let disconnected = network(&[nodes[0], nodes[1], nodes[3], nodes[4]]);
        assert_eq!(disconnected.speed([1, 2, 1]), 0.0);
        assert!(!disconnected.theoretical.contains_key(&[1, 2, 1]));
    }

    #[test]
    fn adjustable_chain_uses_both_signals_and_only_modifies_chain_links() {
        use crate::chain_drive::{Part, State};

        let chain = |z, part, signal| Node {
            pos: [0, 0, z],
            axis: Axis::X,
            kind: Kind::Chain {
                state: State {
                    axis: Axis::X,
                    first: false,
                    part,
                },
                signal,
            },
        };
        let expected = [
            1.0, 1.125, 1.1875, 1.25, 1.3125, 1.375, 1.4375, 1.5, 1.5625, 1.625, 1.6875, 1.75,
            1.8125, 1.875, 1.9375, 2.0,
        ];
        for (input, input_modifier) in expected.into_iter().enumerate() {
            for (output, output_modifier) in expected.into_iter().enumerate() {
                let a = chain(0, Part::Start, input as u8);
                let b = chain(1, Part::End, output as u8);
                assert_eq!(ratio(a, b), Some(input_modifier / output_modifier));
                assert_eq!(ratio(b, a), Some(output_modifier / input_modifier));
                let shaft = node([1, 0, 0], Kind::Shaft);
                assert_eq!(ratio(a, shaft), Some(1.0));
                assert_eq!(ratio(shaft, a), Some(1.0));
            }
        }
    }

    #[test]
    fn enclosed_chain_uses_shaft_ports_and_does_not_mesh_with_cogs() {
        use crate::chain_drive::State;
        let chain = Node {
            pos: [0, 0, 0],
            axis: Axis::X,
            kind: Kind::Chain {
                state: State::new(Axis::X),
                signal: 15,
            },
        };
        let shaft = node([1, 0, 0], Kind::Shaft);
        assert_eq!(ratio(chain, shaft), Some(1.0));
        assert_eq!(ratio(shaft, chain), Some(1.0));
        let cog = Node {
            pos: [0, 0, 1],
            axis: Axis::X,
            kind: Kind::Cog { large: false },
        };
        assert_eq!(ratio(chain, cog), None);
        assert_eq!(ratio(cog, chain), None);
    }

    #[test]
    fn encased_cogs_gate_each_shaft_end_without_changing_tooth_ratios() {
        for axis in [Axis::X, Axis::Y, Axis::Z] {
            let axial = |value| std::array::from_fn(|i| if i == axis.index() { value } else { 0 });
            let diagonal = std::array::from_fn(|i| i32::from(i != axis.index()));
            for top_shaft in [false, true] {
                for bottom_shaft in [false, true] {
                    let gear = Node {
                        axis,
                        pos: [0; 3],
                        kind: Kind::EncasedCog {
                            large: true,
                            top_shaft,
                            bottom_shaft,
                        },
                    };
                    for (step, open) in [(1, top_shaft), (-1, bottom_shaft)] {
                        let shaft = Node {
                            axis,
                            pos: axial(step),
                            kind: Kind::Shaft,
                        };
                        assert_eq!(ratio(gear, shaft), open.then_some(1.0));
                        assert_eq!(ratio(shaft, gear), open.then_some(1.0));
                    }
                    let small = Node {
                        axis,
                        pos: diagonal,
                        kind: Kind::Cog { large: false },
                    };
                    assert_eq!(ratio(gear, small), Some(-2.0));
                    assert_eq!(ratio(small, gear), Some(-0.5));
                    let perpendicular = Axis::Y;
                    if axis != perpendicular {
                        let other = Node {
                            axis: perpendicular,
                            pos: std::array::from_fn(|i| {
                                i32::from(i == axis.index() || i == perpendicular.index())
                            }),
                            ..gear
                        };
                        assert_eq!(ratio(gear, other), Some(1.0));
                    }
                }
            }
        }
    }

    #[test]
    fn gearbox_routes_four_ports_with_original_direction_signs() {
        let nodes = [
            motor([0, 0, 0], 16.0, 16384.0),
            node([1, 0, 0], Kind::Gearbox),
            node([2, 0, 0], Kind::Shaft),
            Node {
                pos: [1, 0, 1],
                axis: Axis::Z,
                kind: Kind::Shaft,
            },
        ];
        let mut nodes = nodes;
        nodes[1].axis = Axis::Y;
        let n = network(&nodes);
        assert_eq!(n.speed([2, 0, 0]), -16.0);
        assert_eq!(n.speed([1, 0, 1]), 16.0);
        assert_eq!(n.port_speed([1, 0, 0], [-1, 0, 0]), 16.0);
    }
    #[test]
    fn open_clutch_keeps_input_half_rotating_and_isolates_two_independent_sources() {
        let nodes = [
            motor([0, 0, 0], 16.0, 16384.0),
            node([1, 0, 0], Kind::Clutch { powered: true }),
            node([2, 0, 0], Kind::Shaft),
            Node {
                pos: [3, 0, 0],
                axis: Axis::X,
                kind: Kind::Motor {
                    facing: [-1, 0, 0],
                    rpm: 64.0,
                    capacity: 16384.0,
                },
            },
        ];
        let left = network(&nodes);
        assert_eq!(left.status, Status::Running);
        assert_eq!(left.port_speed([1, 0, 0], [-1, 0, 0]), 16.0);
        assert!(!left.theoretical.contains_key(&[2, 0, 0]));
        let right = solve_half(nodes[1], 0, |p| nodes.iter().copied().find(|n| n.pos == p));
        assert_eq!(right.speed([2, 0, 0]), 64.0);
        assert_eq!(right.port_speed([1, 0, 0], [1, 0, 0]), 64.0);
    }
    #[test]
    fn clutch_engages_and_gearshift_reverses_only_when_powered() {
        for (kind, expected) in [
            (Kind::Clutch { powered: false }, 16.0),
            (Kind::Gearshift { powered: false }, 16.0),
            (Kind::Gearshift { powered: true }, -16.0),
        ] {
            let n = network(&[
                motor([0, 0, 0], 16.0, 16384.0),
                node([1, 0, 0], kind),
                node([2, 0, 0], Kind::Shaft),
            ]);
            assert_eq!(n.speed([2, 0, 0]), expected);
        }
    }
    #[test]
    fn perpendicular_large_gears_preserve_each_quadrants_sign() {
        for a in [Axis::X, Axis::Y, Axis::Z] {
            for b in [Axis::X, Axis::Y, Axis::Z] {
                if a == b {
                    continue;
                }
                for da in [-1, 1] {
                    for db in [-1, 1] {
                        let from = Node {
                            pos: [0; 3],
                            axis: a,
                            kind: Kind::Cog { large: true },
                        };
                        let mut to = Node {
                            pos: [0; 3],
                            axis: b,
                            kind: Kind::Cog { large: true },
                        };
                        to.pos[a.index()] = da;
                        to.pos[b.index()] = db;
                        assert_eq!(
                            ratio(from, to),
                            Some(if (da > 0) ^ (db > 0) { -1.0 } else { 1.0 })
                        );
                        assert_eq!(ratio(to, from), ratio(from, to));
                    }
                }
            }
        }
    }

    #[test]
    fn shaft_and_press_share_speed_and_scale_stress_by_absolute_rpm() {
        let n = network(&[
            motor([0, 0, 0], -32.0, 16.0),
            node([1, 0, 0], Kind::Shaft),
            node([2, 0, 0], Kind::Press),
        ]);
        assert_eq!(n.status, Status::Running);
        assert_eq!(n.speed([2, 0, 0]), -32.0);
        assert_eq!((n.capacity, n.stress), (512.0, 256.0));
    }

    #[test]
    fn overstress_stops_the_component_but_keeps_theoretical_rpm() {
        let n = network(&[motor([0, 0, 0], 16.0, 4.0), node([1, 0, 0], Kind::Press)]);
        assert_eq!(n.status, Status::Overstressed);
        assert_eq!(n.speed([1, 0, 0]), 0.0);
        assert_eq!(n.theoretical[&[1, 0, 0]], 16.0);
    }

    #[test]
    fn meshing_small_cogs_reverse_rotation() {
        let cog = Kind::Cog { large: false };
        let n = network(&[
            motor([0, 0, 0], 16.0, 16.0),
            node([1, 0, 0], cog),
            node([1, 1, 0], cog),
            node([2, 1, 0], Kind::Press),
        ]);
        assert_eq!(n.speed([2, 1, 0]), -16.0);
    }

    #[test]
    fn large_to_small_doubles_rpm_and_reverses_it() {
        let n = network(&[
            motor([0, 0, 0], 16.0, 16.0),
            node([1, 0, 0], Kind::Cog { large: true }),
            node([1, 1, 1], Kind::Cog { large: false }),
            node([2, 1, 1], Kind::Press),
        ]);
        assert_eq!(n.speed([2, 1, 1]), -32.0);
        assert_eq!(n.stress, 256.0);
    }

    #[test]
    fn removing_a_shaft_disconnects_the_press() {
        let press = node([2, 0, 0], Kind::Press);
        let n = solve(press, |p| (p == [0, 0, 0]).then(|| motor(p, 16.0, 16.0)));
        assert_eq!(n.status, Status::Idle);
        assert_eq!(n.speed(press.pos), 0.0);
    }

    #[test]
    fn motor_has_only_its_facing_shaft_port() {
        let n = network(&[motor([0, 0, 0], 16.0, 16.0), node([-1, 0, 0], Kind::Shaft)]);
        assert!(!n.theoretical.contains_key(&[-1, 0, 0]));
    }

    #[test]
    fn millstone_meshes_as_a_small_cog_but_has_only_a_bottom_shaft() {
        let mill = Node {
            pos: [0, 0, 0],
            axis: Axis::Y,
            kind: Kind::Millstone,
        };
        for (delta, expected) in [([0, -1, 0], true), ([0, 1, 0], false), ([1, 0, 0], false)] {
            assert_eq!(mill.shaft_port(delta), expected);
        }
        let small = Node {
            pos: [1, 0, 0],
            axis: Axis::Y,
            kind: Kind::Cog { large: false },
        };
        assert_eq!(ratio(mill, small), Some(-1.0));
        assert_eq!(ratio(small, mill), Some(-1.0));
        let large = Node {
            pos: [1, 0, 1],
            axis: Axis::Y,
            kind: Kind::Cog { large: true },
        };
        assert_eq!(ratio(large, mill), Some(-2.0));
        assert_eq!(ratio(mill, large), Some(-0.5));
    }

    #[test]
    fn mixer_is_driven_through_cogs_and_never_through_a_shaft() {
        let mixer = Node {
            pos: [0, 0, 0],
            axis: Axis::Y,
            kind: Kind::Mixer,
        };
        let motor = Node {
            pos: [1, -1, 0],
            axis: Axis::Y,
            kind: Kind::Motor {
                facing: [0, 1, 0],
                rpm: 128.0,
                capacity: 16.0,
            },
        };
        let cog = Node {
            pos: [1, 0, 0],
            axis: Axis::Y,
            kind: Kind::Cog { large: false },
        };
        let powered = network(&[motor, cog, mixer]);
        assert_eq!(powered.status, Status::Running);
        assert_eq!(powered.speed(mixer.pos), -128.0);
        assert_eq!(powered.stress, 512.0);
        for direction in [
            [0, -1, 0],
            [0, 1, 0],
            [-1, 0, 0],
            [1, 0, 0],
            [0, 0, -1],
            [0, 0, 1],
        ] {
            assert!(!mixer.shaft_port(direction));
        }
        let below = Node {
            pos: [0, -1, 0],
            ..motor
        };
        let isolated = network(&[mixer, below]);
        assert_eq!(isolated.status, Status::Idle);
        assert_eq!(isolated.speed(mixer.pos), 0.0);
        let large = Node {
            pos: [1, 0, 1],
            kind: Kind::Cog { large: true },
            ..cog
        };
        assert_eq!(ratio(large, mixer), Some(-2.0));
        assert_eq!(ratio(mixer, large), Some(-0.5));
    }
    #[test]
    fn a_one_sided_consumer_draws_stress_only_from_its_connected_back_face() {
        let consumer = Kind::Consumer {
            facing: [-1, 0, 0],
            impact: 2.0,
        };
        let n = network(&[motor([0, 0, 0], 32.0, 16.0), node([1, 0, 0], consumer)]);
        assert_eq!(n.speed([1, 0, 0]), 32.0);
        assert_eq!(n.stress, 64.0);
        let n = network(&[
            motor([0, 0, 0], 32.0, 16.0),
            node(
                [1, 0, 0],
                Kind::Consumer {
                    facing: [1, 0, 0],
                    impact: 2.0,
                },
            ),
        ]);
        assert!(!n.theoretical.contains_key(&[1, 0, 0]));
        assert_eq!(n.stress, 0.0);
    }

    #[test]
    fn incompatible_drives_stop_the_connected_component() {
        let mut second = motor([2, 0, 0], 32.0, 16.0);
        second.kind = Kind::Motor {
            facing: [-1, 0, 0],
            rpm: -32.0,
            capacity: 16.0,
        };
        let n = network(&[
            motor([0, 0, 0], 16.0, 16.0),
            node([1, 0, 0], Kind::Shaft),
            second,
        ]);
        assert_eq!(n.status, Status::ConflictingSources);
        assert_eq!(n.speed([1, 0, 0]), 0.0);
    }

    #[test]
    fn faster_compatible_motor_overdrives_the_slower_without_conflict() {
        let mut other = motor([2, 0, 0], 32.0, 16.0);
        other.kind = Kind::Motor {
            facing: [-1, 0, 0],
            rpm: 32.0,
            capacity: 16.0,
        };
        let n = network(&[
            motor([0, 0, 0], 16.0, 16.0),
            node([1, 0, 0], Kind::Shaft),
            other,
        ]);
        assert_eq!(n.status, Status::Running);
        assert_eq!(n.speed([1, 0, 0]), 32.0);
        assert_eq!(n.capacity, 768.0);
    }

    #[test]
    fn speed_controller_overrides_top_large_cog_to_exact_target_rpm_without_shattering() {
        let nodes = [
            motor([0, 0, 0], 73.0, 16384.0),
            Node {
                pos: [1, 0, 0],
                axis: Axis::X,
                kind: Kind::SpeedController { target_rpm: 256.0 },
            },
            Node {
                pos: [1, 1, 0],
                axis: Axis::Z,
                kind: Kind::Cog { large: true },
            },
            Node {
                pos: [1, 1, 1],
                axis: Axis::Z,
                kind: Kind::Press,
            },
        ];
        let n = network(&nodes);
        assert_eq!(n.status, Status::Running);
        assert_eq!(n.speed([1, 0, 0]), 73.0);
        assert_eq!(n.speed([1, 1, 0]), 256.0);
        assert_eq!(n.speed([1, 1, 1]), 256.0);
        assert_eq!(n.stress, 2048.0);
    }

    #[test]
    fn traversal_is_bounded_for_long_loaded_networks() {
        let n = solve(motor([0, 0, 0], 16.0, 16.0), |p| {
            (p[0] >= 1 && p[1] == 0 && p[2] == 0).then(|| node(p, Kind::Shaft))
        });
        assert_eq!(n.status, Status::TooLarge);
        assert_eq!(n.theoretical.len(), MAX_NODES);
    }
}
