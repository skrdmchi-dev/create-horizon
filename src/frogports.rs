//! The Package Frogport from Create 6.0.10, apart from the game: `PackagePortBlockEntity`,
//! `FrogportBlockEntity` and `PackagePortTarget.ChainConveyorFrogportTarget`.
use std::collections::BTreeMap;

use crate::chain_conveyor::{self as chains, Conveyors, Port, Ports, Vec3, add, back, length, minus, sub};
use crate::engine::kinetics::Pos;

pub const SLOTS: usize = 18;
/// `packagePortRange`
pub const RANGE: f64 = 5.0;
/// `SmartBlockEntity.lazyTickRate`
const LAZY: i32 = 10;

/// `ChainConveyorFrogportTarget`
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Target {
    /// Where the conveyor is, seen from the port.
    pub offset: Pos,
    pub connection: Option<Pos>,
    pub at: f32,
    pub flipped: bool,
}

/// What is on the tongue.
#[derive(Clone, Debug)]
pub struct Moving<T> {
    /// Until it is handed over.
    pub item: Option<T>,
    pub shown: T,
    /// `currentlyDepositing`: onto the chain.
    pub deposit: bool,
    /// `animationProgress`, a tick ago and now.
    pub progress: [f32; 2],
}

#[derive(Clone, Debug)]
pub struct Frogport<T> {
    pub accepts: bool,
    pub filter: String,
    pub target: Option<Target>,
    pub slots: [Option<T>; SLOTS],
    /// `passiveYaw`
    pub yaw: f32,
    pub goggles: bool,
    /// `failedLastExport`
    pub failed: bool,
    /// Whether somebody looks into it.
    pub open: bool,
    pub moving: Option<Moving<T>>,
    /// `anticipationProgress` and `manualOpenAnimationProgress`, a tick ago and now.
    pub anticipation: [f32; 2],
    pub mouth: [f32; 2],
    anticipates: bool,
    lazy: i32,
}

impl<T> Default for Frogport<T> {
    fn default() -> Self {
        Self {
            accepts: true,
            filter: String::new(),
            target: None,
            slots: std::array::from_fn(|_| None),
            yaw: 0.0,
            goggles: false,
            failed: false,
            open: false,
            moving: None,
            anticipation: [0.0; 2],
            mouth: [0.0; 2],
            anticipates: false,
            lazy: 0,
        }
    }
}

/// What a tick asks of the world.
#[derive(Debug, PartialEq)]
pub enum Event<T> {
    /// Time to hang it on the chain.
    Export(T),
    /// It does not fit in.
    Drop(T),
    Sound(Sound),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sound {
    Open,
    Close,
    Catch,
    Deposit,
    /// `CHAIN_STEP`, at the target.
    Chain,
}

impl<T: Clone> Frogport<T> {
    /// `getFilterString`
    pub fn filter(&self) -> Option<&str> {
        self.accepts.then_some(self.filter.as_str())
    }

    /// `isBackedUp`
    pub fn is_full(&self) -> bool {
        self.slots.iter().all(Option::is_some)
    }

    pub fn is_empty(&self) -> bool {
        self.slots.iter().all(Option::is_none)
    }

    /// Whether it may start to deposit: `isAnimationInProgress`.
    pub fn is_busy(&self) -> bool {
        self.moving.is_some()
    }

    /// `startAnimation`
    pub fn start(&mut self, item: T, deposit: bool) {
        self.moving = Some(Moving { item: Some(item.clone()), shown: item, deposit, progress: [0.0; 2] });
    }

    /// `calcRedstoneFromInventory`: packages do not stack.
    pub fn signal(&self) -> u8 {
        let full = self.slots.iter().flatten().count();
        if full == 0 { 0 } else { (full * 14 / SLOTS) as u8 + 1 }
    }

    /// `lazyTick`: whether it is time to.
    pub fn lazy_tick(&mut self) -> bool {
        self.lazy -= 1;
        if self.lazy >= 0 {
            return false;
        }
        self.lazy = LAZY;
        true
    }

    pub fn tick(&mut self) -> Vec<Event<T>> {
        let mut events = Vec::new();
        if self.anticipation[1] == 1.0 {
            self.anticipation = [0.0; 2];
            self.anticipates = false;
        }
        self.anticipation[0] = self.anticipation[1];
        if self.anticipates {
            self.anticipation[1] = (self.anticipation[1] + 0.1).min(1.0);
        }
        let mouth = self.mouth[1];
        self.mouth = [mouth, if self.open { (mouth + 0.35).min(1.0) } else { (mouth - 0.35).max(0.0) }];
        if mouth > 0.0 && self.mouth[1] == 0.0 {
            events.push(Event::Sound(Sound::Close));
        }

        let Some(moving) = &mut self.moving else { return events };
        if moving.progress == [0.0; 2] {
            events.push(Event::Sound(Sound::Open));
            events.push(Event::Sound(if moving.deposit { Sound::Deposit } else { Sound::Catch }));
        }
        let before = moving.progress[1];
        let now = (before + 0.1).min(1.0);
        moving.progress = [before, now];
        if moving.deposit {
            if before < 0.2 && now >= 0.2 {
                events.push(Event::Sound(Sound::Chain));
            }
            if now > 0.5 {
                events.extend(moving.item.take().map(Event::Export));
            }
        }
        if now < 1.0 {
            return events;
        }
        self.anticipation = [0.0; 2];
        self.anticipates = false;
        if let Some(item) = self.moving.take().and_then(|m| m.item) {
            match self.slots.iter_mut().find(|s| s.is_none()) {
                Some(slot) => *slot = Some(item),
                None => events.push(Event::Drop(item)),
            }
        }
        events
    }
}

/// `validateDiff`: what is wrong with a port at `pos` for a target there.
pub fn check(target: Vec3, pos: Pos) -> Result<(), &'static str> {
    let diff = minus(target, [f64::from(pos[0]) + 0.5, f64::from(pos[1]), f64::from(pos[2]) + 0.5]);
    if diff[1] < 0.0 {
        return Err("package_port.cannot_reach_down");
    }
    if length(diff) > RANGE { Err("package_port.too_far") } else { Ok(()) }
}

/// `getExactTargetLocation`
pub fn location<T>(all: &Conveyors<T>, port: Pos, target: &Target) -> Option<Vec3> {
    let pos = add(port, target.offset);
    let conveyor = all.get(&pos)?;
    Some(chains::package_position(pos, target.at, target.connection, conveyor.reversed))
}

/// `export` when only simulated.
pub fn can_export<T>(all: &Conveyors<T>, port: Pos, target: &Target, rpm: f32) -> bool {
    let pos = add(port, target.offset);
    let hangs = all.get(&pos).is_some_and(|c| target.connection.is_none_or(|to| c.connections.contains(&to)));
    hangs && rpm != 0.0 && chains::has_room(all, pos, target.connection)
}

/// `register`: tells the conveyor about the port, and changes chains when the motion turned.
pub fn register<T, U: Clone>(all: &mut Conveyors<T>, pos: Pos, port: &mut Frogport<U>, rpm: impl Fn(Pos) -> f32) {
    let Some(mut target) = port.target else { return };
    let mut at = add(pos, target.offset);
    let Some(conveyor) = all.get(&at) else { return };
    if let Some(c) = target.connection.filter(|_| (rpm(at) < 0.0) != target.flipped) {
        let stats = chains::stats(at, c, conveyor.reversed);
        deregister(all, pos, port);
        let other = add(at, c);
        if !all.contains_key(&other) {
            return;
        }
        target = Target {
            offset: sub(other, pos),
            connection: Some(back(c)),
            at: stats.length - target.at,
            flipped: !target.flipped,
        };
        port.target = Some(target);
        at = other;
    }
    let Some(conveyor) = all.get_mut(&at) else { return };
    if target.connection.is_some_and(|c| !conveyor.connections.contains(&c)) {
        return;
    }
    let Some(filter) = port.filter() else { return };
    conveyor.routes.receive_port(filter, target.connection);
    let entry = Port { at: target.at, connection: target.connection, filter: filter.to_owned() };
    conveyor.ports.insert(back(target.offset), entry);
}

/// `deregister`
pub fn deregister<T, U: Clone>(all: &mut Conveyors<T>, pos: Pos, port: &Frogport<U>) {
    let Some(target) = port.target else { return };
    let Some(conveyor) = all.get_mut(&add(pos, target.offset)) else { return };
    conveyor.ports.remove(&back(target.offset));
    if let Some(filter) = port.filter() {
        conveyor.routes.forget_port(filter);
    }
}

#[derive(Clone, Debug)]
pub struct Frogports<T>(pub BTreeMap<Pos, Frogport<T>>);

impl<T> Default for Frogports<T> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<T: Clone> Ports<T> for Frogports<T> {
    fn anticipate(&mut self, port: Pos) {
        if let Some(port) = self.0.get_mut(&port).filter(|p| !p.is_busy() && !p.is_full()) {
            port.anticipates = true;
        }
    }

    fn take(&mut self, port: Pos, item: &T) -> bool {
        let Some(port) = self.0.get_mut(&port).filter(|p| !p.is_busy() && !p.is_full()) else { return false };
        port.start(item.clone(), false);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chain_conveyor::{Conveyor, Package};

    const FAR: Pos = [10, 0, 0];

    fn world() -> Conveyors<u32> {
        let mut all: Conveyors<u32> = [([0; 3], Conveyor::default()), (FAR, Conveyor::default())].into();
        chains::connect(&mut all, [0; 3], FAR);
        all
    }

    fn port(pos: Pos, connection: Option<Pos>, at: f32, filter: &str) -> Frogport<u32> {
        let target = Target { offset: back(pos), connection, at, flipped: false };
        Frogport { target: Some(target), filter: filter.into(), ..Frogport::default() }
    }

    fn run(all: &mut Conveyors<u32>, ports: &mut Frogports<u32>, rpm: f32, ticks: usize) {
        for _ in 0..ticks {
            for (&pos, port) in &mut ports.0 {
                if port.lazy_tick() {
                    register(all, pos, port, |_| rpm);
                }
                port.tick();
            }
            for pos in [[0; 3], FAR] {
                chains::tick(all, pos, rpm, ports);
            }
        }
    }

    #[test]
    fn it_catches_what_is_addressed_to_it() {
        let mut all = world();
        let pos = [5, -2, 0];
        let mut ports = Frogports([(pos, port(pos, Some(FAR), 5.0, "Farm*"))].into());
        for (at, item, address) in [(0.0, 1, "Farm 2"), (1.0, 2, "Mine")] {
            chains::insert(&mut all, [0; 3], Some(FAR), Package::new(at, item, address.into()));
        }
        run(&mut all, &mut ports, 64.0, 60);
        assert_eq!(ports.0[&pos].slots[0], Some(1));
        assert_eq!(ports.0[&pos].signal(), 1);
        assert_eq!(all.values().flat_map(|c| c.all()).map(|p| p.item).collect::<Vec<_>>(), [2]);
        // Closed, it catches nothing.
        let mut all = world();
        ports.0.get_mut(&pos).unwrap().accepts = false;
        ports.0.get_mut(&pos).unwrap().slots[0] = None;
        chains::insert(&mut all, [0; 3], Some(FAR), Package::new(0.0, 3, "Farm".into()));
        run(&mut all, &mut ports, 64.0, 60);
        assert!(ports.0[&pos].is_empty());
    }

    #[test]
    fn it_hands_over_halfway_and_keeps_what_it_caught() {
        let mut port = Frogport::default();
        port.start(7, true);
        let events: Vec<_> = (0..10).map(|_| port.tick()).collect();
        assert!(events[0].contains(&Event::Sound(Sound::Deposit)));
        assert!(events[1].contains(&Event::Sound(Sound::Chain)));
        let at = events.iter().position(|e| e.contains(&Event::Export(7)));
        assert!(at == Some(5) || at == Some(4), "{at:?}");
        assert!(!port.is_busy() && port.is_empty());
        port.start(8, false);
        port.slots = std::array::from_fn(|_| Some(1));
        let last = (0..12).flat_map(|_| port.tick()).last();
        assert_eq!(last, Some(Event::Drop(8)));
        assert_eq!(port.signal(), 15);
    }

    #[test]
    fn it_changes_chains_when_the_motion_turns() {
        let mut all = world();
        let pos = [5, -2, 0];
        let mut it = port(pos, Some(FAR), 3.0, "Farm");
        register(&mut all, pos, &mut it, |_| 16.0);
        assert_eq!(all[&[0; 3]].ports.len(), 1);
        register(&mut all, pos, &mut it, |_| -16.0);
        let target = it.target.unwrap();
        assert!(all[&[0; 3]].ports.is_empty() && all[&FAR].ports.len() == 1);
        assert_eq!((target.offset, target.connection, target.flipped), ([5, 2, 0], Some([-10, 0, 0]), true));
        assert!(can_export(&all, pos, &target, -16.0) && !can_export(&all, pos, &target, 0.0));
        deregister(&mut all, pos, &it);
        assert!(all[&FAR].ports.is_empty());
    }

    #[test]
    fn a_port_reaches_five_blocks_up() {
        assert_eq!(check([0.5, 4.9, 0.5], [0; 3]), Ok(()));
        assert_eq!(check([0.5, 5.1, 0.5], [0; 3]), Err("package_port.too_far"));
        assert_eq!(check([0.5, -0.1, 0.5], [0; 3]), Err("package_port.cannot_reach_down"));
    }
}
