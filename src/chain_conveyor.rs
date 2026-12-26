//! `ChainConveyorBlockEntity`, `ChainConveyorPackage` and `ChainConveyorRoutingTable` from
//! Create 6.0.10, with no game calls. Connections and ports are offsets from their conveyor.
use std::collections::{BTreeMap, BTreeSet, HashMap};

use crate::engine::kinetics::Pos;

pub type Vec3 = [f64; 3];

/// `chainConveyorCapacity`
const CAPACITY: usize = 20;
/// `maxChainConveyorLength`
pub const MAX_LENGTH: f64 = 32.0;
/// `maxChainConveyorConnections`
pub const MAX_CONNECTIONS: usize = 4;
const ENTRY_TIMEOUT: i32 = 100;
const PORT_ENTRY_TIMEOUT: i32 = 20;
/// `offBranchDistance`
const OFF_BRANCH: f32 = 35.0;
const HERE: Pos = [0; 3];

pub fn add(a: Pos, b: Pos) -> Pos {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub(a: Pos, b: Pos) -> Pos {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn back(offset: Pos) -> Pos {
    offset.map(|v| -v)
}

pub fn plus(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn minus(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn scale(a: Vec3, by: f64) -> Vec3 {
    a.map(|v| v * by)
}

pub fn length(a: Vec3) -> f64 {
    a.iter().map(|v| v * v).sum::<f64>().sqrt()
}

pub fn lerp(a: Vec3, b: Vec3, t: f64) -> Vec3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// `VecHelper.rotate` around y, in degrees.
pub fn rotate_y([x, y, z]: Vec3, angle: f64) -> Vec3 {
    let (sin, cos) = angle.to_radians().sin_cos();
    [x * cos + z * sin, y, z * cos - x * sin]
}

/// `VecHelper.rotate` around x, in degrees.
pub fn rotate_x([x, y, z]: Vec3, angle: f64) -> Vec3 {
    let (sin, cos) = angle.to_radians().sin_cos();
    [x, y * cos - z * sin, z * cos + y * sin]
}

fn wrap(angle: f32) -> f32 {
    angle.rem_euclid(360.0)
}

/// `Mth.wrapDegrees`
pub fn wrap_degrees(angle: f32) -> f32 {
    (angle + 180.0).rem_euclid(360.0) - 180.0
}

/// `getShortestAngleDiff`
fn turn(from: f32, to: f32) -> f32 {
    wrap_degrees(to - from)
}

/// `getChainCost`
pub fn chain_cost(offset: Pos) -> u32 {
    ((length(offset.map(f64::from)) / 2.5).round() as u32).max(1)
}

/// Why two conveyors cannot be connected: the end of a language key.
pub fn check_connection(from: Pos, to: Pos) -> Result<(), &'static str> {
    let diff = sub(to, from).map(f64::from);
    let far = length(diff);
    if far >= MAX_LENGTH {
        return Err("too_far");
    }
    if far < 2.5 {
        return Err("too_close");
    }
    let horizontal = diff[0].hypot(diff[2]) - 1.5;
    if horizontal <= 0.0 {
        return Err("cannot_connect_vertically");
    }
    if diff[1].abs() / horizontal > 1.0 {
        return Err("too_steep");
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Addresses
// ---------------------------------------------------------------------------------------------

/// `PackageItem.matchAddress`
pub fn match_address(package: &str, address: &str) -> bool {
    if address.trim().is_empty() {
        return package.trim().is_empty();
    }
    address == "*" || package == "*" || address == package || glob(package, address) || glob(address, package)
}

/// `Glob.toRegexPattern`, for what fits in an address: `*`, `?`, `[a-z]`, `[!x]`, `{a,b}` and `\`.
fn glob(pattern: &str, text: &str) -> bool {
    let pattern: Vec<char> = pattern.chars().collect();
    let text: Vec<char> = text.chars().collect();
    glob_at(&pattern, &text)
}

fn glob_at(pattern: &[char], text: &[char]) -> bool {
    let Some((&first, rest)) = pattern.split_first() else { return text.is_empty() };
    match first {
        '*' => (0..=text.len()).any(|n| glob_at(rest, &text[n..])),
        '?' => !text.is_empty() && glob_at(rest, &text[1..]),
        '\\' => rest.first().is_some_and(|c| text.first() == Some(c) && glob_at(&rest[1..], &text[1..])),
        '[' => {
            // An unfinished class matches nothing, as a pattern Java refuses.
            let Some(end) = rest.iter().skip(1).position(|c| *c == ']').map(|i| i + 1) else { return false };
            let (class, after) = (&rest[..end], &rest[end + 1..]);
            let Some((c, left)) = text.split_first() else { return false };
            let (not, class) = match class.split_first() {
                Some(('!', class)) => (true, class),
                _ => (false, class),
            };
            let mut found = false;
            let mut i = 0;
            while i < class.len() {
                if i + 2 < class.len() && class[i + 1] == '-' {
                    found |= (class[i]..=class[i + 2]).contains(c);
                    i += 3;
                } else {
                    found |= class[i] == *c;
                    i += 1;
                }
            }
            found != not && glob_at(after, left)
        }
        '{' => {
            let Some(end) = rest.iter().position(|c| *c == '}') else { return false };
            let after = &rest[end + 1..];
            rest[..end].split(|c| *c == ',').any(|choice| {
                let whole: Vec<char> = choice.iter().chain(after).copied().collect();
                glob_at(&whole, text)
            })
        }
        c => text.first() == Some(&c) && glob_at(rest, &text[1..]),
    }
}

// ---------------------------------------------------------------------------------------------
// Routing
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    port: String,
    distance: i32,
    next: Pos,
    timeout: i32,
    end: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Routes {
    /// `entriesByDistance`
    entries: Vec<Route>,
    age: i32,
    pub changed: bool,
}

impl Routes {
    fn tick(&mut self) {
        let before = self.entries.len();
        for entry in &mut self.entries {
            entry.timeout -= 1;
        }
        self.entries.retain(|e| e.timeout > 0);
        self.changed |= self.entries.len() != before;
        self.age += 1;
    }

    fn should_advertise(&self) -> bool {
        self.changed || self.age > ENTRY_TIMEOUT - 20
    }

    /// `receivePortInfo`
    pub fn receive_port(&mut self, filter: &str, connection: Option<Pos>) {
        let distance = if filter == "*" { 1000 } else { 0 };
        let next = connection.unwrap_or(HERE);
        self.insert(Route { port: filter.to_owned(), distance, next, timeout: PORT_ENTRY_TIMEOUT, end: true });
    }

    /// `PackagePortTarget.deregister`
    pub fn forget_port(&mut self, filter: &str) {
        self.entries.retain(|e| !(e.end && e.port == filter));
        self.changed = true;
    }

    /// `getExitFor`
    fn exit(&self, address: &str) -> Pos {
        self.entries.iter().find(|e| match_address(address, &e.port)).map_or(HERE, |e| e.next)
    }

    /// `advertiseTo`: `from` lies at the other end of the connection.
    fn hear(&mut self, from: &Self, connection: Pos) {
        let next = back(connection);
        for entry in from.entries.iter().filter(|e| e.end || e.next != connection) {
            let (port, distance) = (entry.port.clone(), entry.distance + 1);
            self.insert(Route { port, distance, next, timeout: ENTRY_TIMEOUT, end: false });
        }
        self.entries.retain(|e| e.timeout >= ENTRY_TIMEOUT || e.end || e.next != next);
    }

    fn insert(&mut self, entry: Route) {
        let mut target = 0;
        for (i, other) in self.entries.iter_mut().enumerate() {
            if other.distance > entry.distance {
                break;
            }
            if other.port == entry.port {
                if other.distance == entry.distance && other.next == entry.next {
                    other.timeout = ENTRY_TIMEOUT;
                }
                return;
            }
            target = i + 1;
        }
        self.entries.insert(target, entry);
        self.changed = true;
    }
}

// ---------------------------------------------------------------------------------------------
// The conveyor
// ---------------------------------------------------------------------------------------------

/// `ConnectionStats`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stats {
    pub angle: f32,
    pub length: f32,
    pub start: Vec3,
    pub end: Vec3,
}

/// `calculateConnectionStats`
pub fn stats(pos: Pos, connection: Pos, reversed: bool) -> Stats {
    let sign = if reversed { -1.0 } else { 1.0 };
    let direction = f64::from(connection[0]).atan2(f64::from(connection[2])).to_degrees() as f32;
    let angle = wrap(direction - OFF_BRANCH * sign);
    let opposite = wrap(angle + 180.0 + 2.0 * OFF_BRANCH * sign);
    let edge = |pos: Pos, angle: f32| {
        plus(plus(bottom(pos), rotate_y([0.0, 0.0, 1.25], f64::from(angle))), [0.0, 6.0 / 16.0, 0.0])
    };
    let (start, end) = (edge(pos, angle), edge(add(pos, connection), opposite));
    Stats { angle, length: length(minus(end, start)) as f32, start, end }
}

/// `Vec3.atBottomCenterOf`
fn bottom(pos: Pos) -> Vec3 {
    plus(pos.map(f64::from), [0.5, 0.0, 0.5])
}

/// `getPackagePosition`
pub fn package_position(pos: Pos, at: f32, connection: Option<Pos>, reversed: bool) -> Vec3 {
    let Some(connection) = connection else {
        return plus(bottom(pos), rotate_y([0.0, 6.0 / 16.0, 0.875], f64::from(at)));
    };
    let stats = stats(pos, connection, reversed);
    lerp(stats.start, stats.end, f64::from(at.min(stats.length) / stats.length))
}

/// `ChainConveyorPackage`, with its `PhysicsData`.
#[derive(Clone, Debug)]
pub struct Package<T> {
    /// Degrees around the wheel, or blocks along a chain.
    pub at: f32,
    pub item: T,
    pub address: String,
    just_flipped: bool,
    pub swing: Option<Swing>,
}

#[derive(Clone, Copy, Debug)]
pub struct Swing {
    /// A tick ago, and now.
    pub target: [Vec3; 2],
    pub pos: [Vec3; 2],
    pub yaw: [f32; 2],
    motion: Vec3,
    pub flipped: bool,
}

impl<T> Package<T> {
    pub fn new(at: f32, item: T, address: String) -> Self {
        Self { at, item, address, just_flipped: false, swing: None }
    }

    /// `tickBoxVisuals`
    fn swing(&mut self, world: Vec3, yaw: f32, flipped: bool) {
        let target = minus(world, [0.0, 9.0 / 16.0, 0.0]);
        let Some(s) = &mut self.swing else {
            self.swing = Some(Swing { target: [target; 2], pos: [target; 2], yaw: [0.0; 2], motion: [0.0; 3], flipped });
            return;
        };
        s.target[0] = s.target[1];
        s.pos[0] = s.pos[1];
        s.yaw[0] = s.yaw[1];
        s.flipped = flipped;
        let away = minus(s.pos[1], world);
        if length(away) > 1.5 {
            s.pos[1] = plus(world, scale(away, 1.5 / length(away)));
        }
        let pull = scale(minus(world, s.pos[1]), 0.25);
        s.motion = plus(scale(plus(s.motion, [0.0, -0.25, 0.0]), 0.75), pull);
        s.pos[1] = plus(s.pos[1], s.motion);
        s.target[1] = target;
        s.yaw[1] += turn(s.yaw[1], yaw) * 0.25;
    }
}

/// `ConnectedPort`
#[derive(Clone, Debug, PartialEq)]
pub struct Port {
    pub at: f32,
    pub connection: Option<Pos>,
    pub filter: String,
}

#[derive(Clone, Debug)]
pub struct Conveyor<T> {
    pub connections: BTreeSet<Pos>,
    pub looping: Vec<Package<T>>,
    pub travelling: BTreeMap<Pos, Vec<Package<T>>>,
    /// `loopPorts` and `travelPorts`, by where the port is.
    pub ports: BTreeMap<Pos, Port>,
    pub routes: Routes,
    pub reversed: bool,
}

impl<T> Default for Conveyor<T> {
    fn default() -> Self {
        Self {
            connections: BTreeSet::new(),
            looping: Vec::new(),
            travelling: BTreeMap::new(),
            ports: BTreeMap::new(),
            routes: Routes::default(),
            reversed: false,
        }
    }
}

/// The Frogports along the chains, at their place in the world.
pub trait Ports<T> {
    /// `sendAnticipate`
    fn anticipate(&mut self, port: Pos);
    /// `exportToPort`: whether it took the package.
    fn take(&mut self, port: Pos, item: &T) -> bool;
}

pub type Conveyors<T> = HashMap<Pos, Conveyor<T>>;

impl<T> Conveyor<T> {
    /// `canAcceptMorePackages`. Create counts chains here, not the packages on them.
    fn has_room(&self) -> bool {
        self.looping.len() + self.travelling.len() < CAPACITY
    }

    pub fn all(&self) -> impl Iterator<Item = &Package<T>> {
        self.looping.iter().chain(self.travelling.values().flatten())
    }

    /// `loopThresholdCrossed`
    fn crossed(&self, now: f32, before: f32, angle: f32) -> bool {
        let sign = |v: f32| if v > 0.0 { 1 } else if v < 0.0 { -1 } else { 0 };
        let (a, b) = (sign(turn(angle, before)), sign(turn(angle, now)));
        if self.reversed { a > b } else { a < b }
    }
}

/// `canAcceptPackagesFor`
pub fn has_room<T>(all: &Conveyors<T>, pos: Pos, connection: Option<Pos>) -> bool {
    all.get(&connection.map_or(pos, |c| add(pos, c))).is_some_and(Conveyor::has_room)
}

/// `addLoopingPackage` and `addTravellingPackage`: the package again when it cannot go there.
pub fn insert<T>(
    all: &mut Conveyors<T>,
    pos: Pos,
    connection: Option<Pos>,
    package: Package<T>,
) -> Option<Package<T>> {
    let Some(conveyor) = all.get_mut(&pos) else { return Some(package) };
    match connection {
        None => conveyor.looping.push(package),
        Some(c) if conveyor.connections.contains(&c) => conveyor.travelling.entry(c).or_default().push(package),
        Some(_) => return Some(package),
    }
    None
}

/// `addConnectionTo` both ways.
pub fn connect<T>(all: &mut Conveyors<T>, a: Pos, b: Pos) -> bool {
    if !all.contains_key(&a) || !all.contains_key(&b) {
        return false;
    }
    let offset = sub(b, a);
    let added = all.get_mut(&a).is_some_and(|c| c.connections.insert(offset));
    all.get_mut(&b).is_some_and(|c| c.connections.insert(back(offset))) && added
}

/// `removeConnectionTo` both ways: the packages that hung there, and where.
pub fn disconnect<T>(all: &mut Conveyors<T>, a: Pos, b: Pos) -> Vec<(Vec3, T)> {
    let mut fallen = Vec::new();
    for (from, to) in [(a, b), (b, a)] {
        let Some(conveyor) = all.get_mut(&from) else { continue };
        let offset = sub(to, from);
        conveyor.connections.remove(&offset);
        let reversed = conveyor.reversed;
        for package in conveyor.travelling.remove(&offset).unwrap_or_default() {
            fallen.push((package_position(from, package.at, Some(offset), reversed), package.item));
        }
    }
    fallen
}

/// Takes the conveyor at `pos` away, with its chains.
pub fn remove<T>(all: &mut Conveyors<T>, pos: Pos) -> Vec<(Vec3, T)> {
    let connections = all.get(&pos).map(|c| c.connections.clone()).unwrap_or_default();
    let mut fallen: Vec<_> = connections.into_iter().flat_map(|c| disconnect(all, pos, add(pos, c))).collect();
    let gone = all.remove(&pos);
    fallen.extend(gone.into_iter().flat_map(|c| c.looping).map(|p| (package_position(pos, p.at, None, false), p.item)));
    fallen
}

/// `tick` of the conveyor at `pos`, turning at `rpm`.
pub fn tick<T>(all: &mut Conveyors<T>, pos: Pos, rpm: f32, ports: &mut dyn Ports<T>) {
    // Taken out, so that it and its neighbours can change together.
    let Some(mut it) = all.remove(&pos) else { return };
    // `removeInvalidConnections`, as far as the other conveyor is there.
    it.connections.retain(|c| all.get(&add(pos, *c)).is_none_or(|o| o.connections.contains(&back(*c))));

    let was = it.reversed;
    if rpm != 0.0 {
        it.reversed = rpm < 0.0;
    }
    it.routes.tick();
    if it.routes.should_advertise() {
        for &c in &it.connections {
            if let Some(other) = all.get_mut(&add(pos, c)) {
                other.routes.hear(&it.routes, c);
            }
        }
        it.routes.changed = false;
        it.routes.age = 0;
    }
    if rpm != 0.0 {
        step(all, pos, &mut it, rpm / 360.0, was, ports);
    }
    place(pos, &mut it);
    all.insert(pos, it);
}

fn step<T>(
    all: &mut Conveyors<T>,
    pos: Pos,
    it: &mut Conveyor<T>,
    speed: f32,
    was: bool,
    ports: &mut dyn Ports<T>,
) {
    let along = speed.abs();
    let degrees = speed / (std::f32::consts::PI * 1.5) * 360.0;
    if was != it.reversed {
        for (&c, packages) in &mut it.travelling {
            let Some(other) = all.get_mut(&add(pos, c)) else { continue };
            if !other.connections.contains(&back(c)) {
                continue;
            }
            let whole = length(c.map(f64::from)) as f32 - 22.0 / 16.0;
            for mut package in packages.extract_if(.., |p| !p.just_flipped) {
                package.just_flipped = true;
                package.at = whole - package.at;
                other.travelling.entry(back(c)).or_default().push(package);
            }
        }
    }

    for (c, packages) in std::mem::take(&mut it.travelling) {
        let stats = stats(pos, c, it.reversed);
        let mut kept = Vec::new();
        'travelling: for mut package in packages {
            package.just_flipped = false;
            let before = package.at;
            package.at = (before + along).min(stats.length);
            let soon = (package.at + along * 4.0).min(stats.length);
            for (&offset, port) in it.ports.iter().filter(|(_, p)| p.connection == Some(c)) {
                if before > port.at || soon < port.at || !match_address(&package.address, &port.filter) {
                    continue;
                }
                if package.at < port.at {
                    ports.anticipate(add(pos, offset));
                } else if ports.take(add(pos, offset), &package.item) {
                    continue 'travelling;
                }
            }
            match all.get_mut(&add(pos, c)).filter(|_| package.at >= stats.length) {
                Some(other) => {
                    let sign = if it.reversed { -1.0 } else { 1.0 };
                    package.at = wrap(stats.angle + 180.0 + 2.0 * OFF_BRANCH * sign);
                    other.looping.push(package);
                }
                None => kept.push(package),
            }
        }
        if !kept.is_empty() {
            it.travelling.insert(c, kept);
        }
    }

    'looping: for mut package in std::mem::take(&mut it.looping) {
        package.just_flipped = false;
        let before = package.at;
        package.at = wrap(before + degrees);
        let soon = wrap(package.at + degrees * 4.0);
        for (&offset, port) in it.ports.iter().filter(|(_, p)| p.connection.is_none()) {
            let there = it.crossed(package.at, before, port.at);
            if !there && !it.crossed(soon, before, port.at) || !match_address(&package.address, &port.filter) {
                continue;
            }
            if !there {
                ports.anticipate(add(pos, offset));
            } else if ports.take(add(pos, offset), &package.item) {
                continue 'looping;
            }
        }
        let exit = it.routes.exit(&package.address);
        let leaves = it.connections.contains(&exit)
            // `canAcceptMorePackagesFromOtherConveyor`
            && all.get(&add(pos, exit)).is_none_or(|o| o.looping.len() < CAPACITY)
            && it.crossed(package.at, before, stats(pos, exit, it.reversed).angle);
        if leaves {
            package.at = 0.0;
            it.travelling.entry(exit).or_default().push(package);
        } else {
            it.looping.push(package);
        }
    }
}

/// `updateBoxWorldPositions`
fn place<T>(pos: Pos, it: &mut Conveyor<T>) {
    let reversed = it.reversed;
    for (&c, packages) in &mut it.travelling {
        let stats = stats(pos, c, reversed);
        let diff = minus(stats.end, stats.start);
        let yaw = wrap_degrees(diff[0].atan2(diff[2]).to_degrees() as f32 - 90.0);
        for package in packages {
            package.swing(package_position(pos, package.at, Some(c), reversed), yaw, reversed);
        }
    }
    for package in &mut it.looping {
        let yaw = wrap_degrees(package.at) + if reversed { 180.0 } else { 0.0 };
        package.swing(package_position(pos, package.at, None, reversed), yaw, reversed);
    }
}

// ---------------------------------------------------------------------------------------------
// What a player points at: `ChainConveyorShape`
// ---------------------------------------------------------------------------------------------

/// A point on a conveyor's wheel, or on a chain that leaves it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Aim {
    pub conveyor: Pos,
    pub connection: Option<Pos>,
    pub at: f32,
    /// Where that is.
    pub point: Vec3,
    /// How far from the eye the ray meets it.
    pub distance: f64,
}

/// `AABB.clip`: how far along the ray, from 0 to 1.
fn clip(from: Vec3, to: Vec3, low: Vec3, high: Vec3) -> Option<f64> {
    let (mut enter, mut leave) = (f64::NEG_INFINITY, f64::INFINITY);
    for i in 0..3 {
        let d = to[i] - from[i];
        if d.abs() < 1e-9 {
            if from[i] < low[i] || from[i] > high[i] {
                return None;
            }
            continue;
        }
        let (a, b) = ((low[i] - from[i]) / d, (high[i] - from[i]) / d);
        enter = enter.max(a.min(b));
        leave = leave.min(a.max(b));
    }
    (enter <= leave && (0.0..=1.0).contains(&enter)).then_some(enter)
}

pub fn yaw_pitch(stats: &Stats) -> (f64, f64) {
    let d = minus(stats.end, stats.start);
    (d[0].atan2(d[2]).to_degrees(), (-d[1]).atan2(d[0].hypot(d[2])).to_degrees())
}

/// `forPointsAlongChains`: `count` points spread over the two chains of a connection.
pub fn points(pos: Pos, connection: Pos, count: usize, reversed: bool) -> Vec<Vec3> {
    let stats = stats(pos, connection, reversed);
    let direction = minus(stats.end, stats.start);
    let origin = pos.map(|v| f64::from(v) + 0.5);
    let normal = [-direction[2], 0.0, direction[0]];
    let normal = scale(normal, 1.0 / length(normal).max(1e-9));
    let offset = minus(stats.start, origin);
    let dot: f64 = (0..3).map(|i| normal[i] * offset[i]).sum();
    let other = plus(stats.start, scale(normal, -2.0 * dot));
    let along = |start: Vec3, steps: usize| {
        (0..steps).map(move |i| plus(start, scale(direction, (0.5 + i as f64) / steps as f64)))
    };
    along(stats.start, count / 2 + count % 2).chain(along(other, count / 2)).collect()
}

/// The package the line from `eye` to `end` meets first: its conveyor, chain and place there.
pub fn aim_package<T>(all: &Conveyors<T>, eye: Vec3, end: Vec3) -> Option<(Pos, Option<Pos>, f32)> {
    let mut best: Option<(f64, (Pos, Option<Pos>, f32))> = None;
    for (&pos, conveyor) in all {
        let looping = conveyor.looping.iter().map(|p| (None, p));
        let travelling = conveyor.travelling.iter().flat_map(|(c, list)| list.iter().map(move |p| (Some(*c), p)));
        for (connection, package) in looping.chain(travelling) {
            let Some(swing) = &package.swing else { continue };
            let at = swing.target[1];
            let (low, high) = (plus(at, [-0.45, -0.7, -0.45]), plus(at, [0.45, 0.7, 0.45]));
            if let Some(t) = clip(eye, end, low, high)
                && best.is_none_or(|b| t < b.0)
            {
                best = Some((t, (pos, connection, package.at)));
            }
        }
    }
    best.map(|b| b.1)
}

/// Takes the package closest to `at` off its chain or wheel.
pub fn take<T>(all: &mut Conveyors<T>, pos: Pos, connection: Option<Pos>, at: f32) -> Option<T> {
    let conveyor = all.get_mut(&pos)?;
    let list = match connection {
        None => &mut conveyor.looping,
        Some(c) => conveyor.travelling.get_mut(&c)?,
    };
    let away = |p: &Package<T>| if connection.is_none() { turn(p.at, at).abs() } else { (p.at - at).abs() };
    let nearest = (0..list.len()).min_by(|a, b| away(&list[*a]).total_cmp(&away(&list[*b])))?;
    Some(list.remove(nearest).item)
}

// ---------------------------------------------------------------------------------------------
// Riding along: `ChainConveyorRidingHandler`
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug)]
pub struct Ride {
    pub conveyor: Pos,
    pub at: f32,
    pub connection: Option<Pos>,
    flipped: Option<bool>,
    catching_up: u32,
    pub age: u32,
}

impl Ride {
    pub fn new(conveyor: Pos, at: f32, connection: Option<Pos>) -> Self {
        Self { conveyor, at, connection, flipped: None, catching_up: 20, age: 0 }
    }

    /// How far the player, whose hands are at `hands`, is from where it should hang. None: it lets go.
    pub fn tick<T>(
        &mut self,
        all: &Conveyors<T>,
        rpm: impl Fn(Pos) -> f32,
        look: Vec3,
        hands: Vec3,
    ) -> Option<Vec3> {
        self.age += 1;
        let conveyor = all.get(&self.conveyor)?;
        if self.connection.is_some_and(|c| !conveyor.connections.contains(&c)) {
            return None;
        }
        self.advance(all, conveyor, rpm(self.conveyor), look);
        let conveyor = all.get(&self.conveyor)?;
        let target = match self.connection {
            Some(c) => {
                let stats = stats(self.conveyor, c, conveyor.reversed);
                lerp(stats.start, stats.end, f64::from(self.at.min(stats.length) / stats.length))
            }
            None => plus(bottom(self.conveyor), rotate_y([0.0, 0.25, 1.0], f64::from(self.at))),
        };
        self.catching_up = self.catching_up.saturating_sub(1);
        let diff = minus(target, hands);
        (self.catching_up > 0 || length(diff) <= 3.0 && diff[1] >= -1.0).then_some(diff)
    }

    /// `updateTargetPosition`
    fn advance<T>(&mut self, all: &Conveyors<T>, conveyor: &Conveyor<T>, rpm: f32, look: Vec3) {
        let speed = rpm / 360.0;
        let flipped = *self.flipped.get_or_insert(rpm < 0.0);
        if let Some(c) = self.connection {
            let stats = stats(self.conveyor, c, conveyor.reversed);
            if flipped != (rpm < 0.0) {
                self.flipped = Some(rpm < 0.0);
                self.conveyor = add(self.conveyor, c);
                self.at = stats.length - self.at;
                self.connection = Some(back(c));
                return;
            }
            self.at = (self.at + speed.abs()).min(stats.length);
            if self.at >= stats.length && all.contains_key(&add(self.conveyor, c)) {
                let sign = if conveyor.reversed { -1.0 } else { 1.0 };
                self.at = wrap(stats.angle + 180.0 + 2.0 * OFF_BRANCH * sign);
                self.conveyor = add(self.conveyor, c);
                self.connection = None;
            }
            return;
        }
        let before = self.at;
        self.at = wrap(before + speed / (std::f32::consts::PI * 1.5) * 360.0);
        let away = |c: &Pos| {
            let c = c.map(f64::from);
            length(minus(scale(c, 1.0 / length(c)), look))
        };
        let Some(&next) = conveyor.connections.iter().min_by(|a, b| away(a).total_cmp(&away(b))) else { return };
        if conveyor.crossed(self.at, before, stats(self.conveyor, next, conveyor.reversed).angle) {
            self.at = 0.0;
            self.connection = Some(next);
        }
    }
}

/// The closest point of any conveyor on the line from `eye` to `end`, nearer than `nearest`.
pub fn aim<T>(all: &Conveyors<T>, eye: Vec3, end: Vec3, nearest: f64, wheels: bool) -> Option<Aim> {
    const RADIUS: f64 = 0.175;
    let reach = length(minus(end, eye));
    let mut best: Option<Aim> = None;
    let mut offer = |aim: Aim| {
        if aim.distance <= best.map_or(nearest, |b| b.distance) {
            best = Some(aim);
        }
    };
    for (&pos, conveyor) in all {
        let middle = bottom(pos);
        if length(minus(eye, middle)) > MAX_LENGTH + 10.0 {
            continue;
        }
        if wheels
            && let Some(t) = clip(eye, end, plus(middle, [-1.0, 0.0, -1.0]), plus(middle, [1.0, 0.5, 1.0]))
        {
            let hit = lerp(eye, end, t);
            let angle = ((middle[0] - hit[0]).atan2(middle[2] - hit[2]).to_degrees() + 540.0) % 360.0;
            let at = ((angle / 45.0).round() * 45.0) as f32;
            let point = plus(plus(middle, rotate_y([0.0, 0.0, 0.875], f64::from(at))), [0.0, 0.125, 0.0]);
            offer(Aim { conveyor: pos, connection: None, at, point, distance: t * reach });
        }
        for &c in &conveyor.connections {
            let stats = stats(pos, c, conveyor.reversed);
            let (yaw, pitch) = yaw_pitch(&stats);
            let local = |v: Vec3| rotate_x(rotate_y(minus(v, stats.start), -yaw), -pitch);
            let whole = f64::from(stats.length);
            let Some(t) = clip(local(eye), local(end), [-RADIUS, -RADIUS, 0.0], [RADIUS, RADIUS, whole]) else {
                continue;
            };
            // `getChainPosition`: a point for every block.
            let dots = (length(c.map(f64::from)) - 3.0).round();
            let margin = whole - dots;
            let along = whole.min(length(minus(lerp(eye, end, t), stats.start)));
            let at = (along - margin).clamp(0.0, (whole - margin * 2.0).max(0.0)).round() + margin + 0.025;
            let point = lerp(stats.start, stats.end, (at / whole).clamp(0.0, 1.0));
            offer(Aim { conveyor: pos, connection: Some(c), at: at as f32, point, distance: t * reach });
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Default)]
    struct Frogs {
        warned: Vec<Pos>,
        got: Vec<(Pos, u8)>,
        full: bool,
    }

    impl Ports<u8> for Frogs {
        fn anticipate(&mut self, port: Pos) {
            self.warned.push(port);
        }

        fn take(&mut self, port: Pos, item: &u8) -> bool {
            if !self.full {
                self.got.push((port, *item));
            }
            !self.full
        }
    }

    fn line() -> Conveyors<u8> {
        let mut all = Conveyors::new();
        for x in [0, 10, 20] {
            all.insert([x, 0, 0], Conveyor::default());
        }
        assert!(connect(&mut all, [0; 3], [10, 0, 0]) && connect(&mut all, [10, 0, 0], [20, 0, 0]));
        assert!(!connect(&mut all, [0; 3], [10, 0, 0]));
        all
    }

    fn run(all: &mut Conveyors<u8>, frogs: &mut Frogs, rpm: f32, ticks: usize) {
        for _ in 0..ticks {
            for x in [0, 10, 20] {
                // What a Frogport does every second.
                let it = all.get_mut(&[x, 0, 0]).unwrap();
                for port in it.ports.clone().into_values() {
                    it.routes.receive_port(&port.filter, port.connection);
                }
                tick(all, [x, 0, 0], rpm, frogs);
            }
        }
    }

    #[test]
    fn addresses_match_with_wildcards_both_ways() {
        for (package, port) in
            [("Farm", "Farm"), ("Farm 1", "Farm *"), ("Farm*", "Farm 3"), ("a", "*"), ("x", "{x,y}"), ("b2", "[a-c]?")]
        {
            assert!(match_address(package, port), "{package} {port}");
        }
        for (package, port) in [("Farm", ""), ("Farm", "farm"), ("Farm 1", "Farm"), ("d2", "[a-c]?"), ("b", "[!b]")] {
            assert!(!match_address(package, port), "{package} {port}");
        }
        assert!(match_address("", " "));
    }

    #[test]
    fn a_package_finds_its_port_over_two_chains() {
        for rpm in [64.0, -64.0] {
            let mut all = line();
            let port = Port { at: 180.0, connection: None, filter: "Farm".into() };
            all.get_mut(&[20, 0, 0]).unwrap().ports.insert([0, -2, 0], port);
            let mut frogs = Frogs::default();
            run(&mut all, &mut frogs, rpm, 60);
            insert(&mut all, [0; 3], None, Package::new(0.0, 7, "Farm".into()));
            insert(&mut all, [0; 3], None, Package::new(0.0, 8, "Elsewhere".into()));
            run(&mut all, &mut frogs, rpm, 400);
            assert_eq!(frogs.got, [([20, -2, 0], 7)]);
            assert!(frogs.warned.contains(&[20, -2, 0]));
            assert_eq!(all[&[0; 3]].looping.len(), 1);
            assert_eq!(all.values().flat_map(Conveyor::all).count(), 1);
        }
    }

    #[test]
    fn a_port_on_a_chain_takes_it_unless_it_is_full() {
        let mut all = line();
        let c = [10, 0, 0];
        let port = Port { at: 4.0, connection: Some(c), filter: "A".into() };
        all.get_mut(&[0; 3]).unwrap().ports.insert([3, -2, 0], port);
        let mut frogs = Frogs { full: true, ..Frogs::default() };
        assert!(insert(&mut all, [0; 3], Some([0, 0, 9]), Package::new(0.0, 0, String::new())).is_some());
        insert(&mut all, [0; 3], Some(c), Package::new(1.0, 1, "A".into()));
        run(&mut all, &mut frogs, 64.0, 40);
        assert!(frogs.got.is_empty() && !frogs.warned.is_empty());
        frogs.full = false;
        run(&mut all, &mut frogs, 64.0, 600);
        assert_eq!(frogs.got, [([3, -2, 0], 1)]);
    }

    #[test]
    fn turning_back_moves_packages_to_the_other_chain() {
        let mut all = line();
        insert(&mut all, [0; 3], Some([10, 0, 0]), Package::new(3.0, 1, "A".into()));
        let mut frogs = Frogs::default();
        run(&mut all, &mut frogs, 32.0, 2);
        run(&mut all, &mut frogs, -32.0, 1);
        assert!(all[&[0; 3]].travelling.values().all(Vec::is_empty));
        let at = all[&[10, 0, 0]].travelling[&[-10, 0, 0]][0].at;
        assert!((5.3..5.8).contains(&at), "{at}");
    }

    #[test]
    fn breaking_a_conveyor_drops_what_hung_there() {
        let mut all = line();
        insert(&mut all, [10, 0, 0], None, Package::new(0.0, 1, String::new()));
        insert(&mut all, [0; 3], Some([10, 0, 0]), Package::new(2.0, 2, String::new()));
        let mut fallen: Vec<_> = remove(&mut all, [10, 0, 0]).into_iter().map(|f| f.1).collect();
        fallen.sort_unstable();
        assert_eq!(fallen, [1, 2]);
        assert!(all.values().all(|c| c.connections.is_empty()));
    }

    #[test]
    fn a_rider_follows_the_chain_it_looks_at() {
        let mut all = line();
        let mut ride = Ride::new([0; 3], 180.0, None);
        let mut hands = [0.5, 0.25, 0.5];
        for _ in 0..200 {
            let to = ride.tick(&all, |_| 64.0, [1.0, 0.0, 0.0], hands).expect("holds on");
            hands = plus(hands, to);
        }
        assert!(hands[0] > 9.0, "{hands:?} {ride:?}");
        assert!(ride.tick(&all, |_| 64.0, [1.0, 0.0, 0.0], [0.0, 9.0, 0.0]).is_none());
        all.clear();
        assert!(ride.tick(&all, |_| 64.0, [1.0, 0.0, 0.0], hands).is_none());
    }

    #[test]
    fn a_hanging_package_can_be_taken_off() {
        let mut all = line();
        let c = Some([10, 0, 0]);
        insert(&mut all, [0; 3], c, Package::new(2.0, 1, String::new()));
        insert(&mut all, [0; 3], c, Package::new(6.0, 2, String::new()));
        run(&mut all, &mut Frogs::default(), 0.0, 1);
        let on = package_position([0; 3], 6.0, c, false);
        let found = aim_package(&all, plus(on, [0.0, -0.5, 4.0]), plus(on, [0.0, -0.5, -4.0]));
        assert_eq!(found, Some(([0; 3], c, 6.0)));
        assert_eq!(take(&mut all, [0; 3], c, 5.5), Some(2));
        assert_eq!(points([0; 3], [10, 0, 0], 4, false).len(), 4);
    }

    #[test]
    fn chains_have_limits_and_a_price() {
        let check = |to| check_connection([0; 3], to);
        assert_eq!(check([10, 0, 0]), Ok(()));
        assert_eq!(check([32, 0, 0]), Err("too_far"));
        assert_eq!(check([2, 0, 0]), Err("too_close"));
        assert_eq!(check([1, 8, 0]), Err("cannot_connect_vertically"));
        assert_eq!(check([4, 8, 0]), Err("too_steep"));
        assert_eq!((chain_cost([10, 0, 0]), chain_cost([1, 0, 0])), (4, 1));
    }

    #[test]
    fn the_eye_finds_wheels_and_chains() {
        let all = line();
        let look = |eye: Vec3, end: Vec3| aim(&all, eye, end, 100.0, true);
        let wheel = look([0.5, 3.0, 1.2], [0.5, -1.0, 1.2]).unwrap();
        assert_eq!((wheel.conveyor, wheel.connection, wheel.at), ([0; 3], None, 0.0));
        let stats = stats([0; 3], [10, 0, 0], false);
        let on = lerp(stats.start, stats.end, 0.5);
        let chain = look(plus(on, [0.0, 3.0, 0.0]), plus(on, [0.0, -3.0, 0.0])).unwrap();
        assert_eq!(chain.connection, Some([10, 0, 0]));
        assert!(length(minus(chain.point, on)) < 0.6);
        assert_eq!(look([0.5, 9.0, 5.0], [0.5, 5.0, 5.0]), None);
    }
}
