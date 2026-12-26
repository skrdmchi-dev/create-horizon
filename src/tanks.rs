//! Fluid Tanks: blocks that join into one tank up to 3x3 wide and 32 high, as `ConnectivityHandler`
//! and `FluidTankBlockEntity` do. The controller, the lowest north-west block, holds the fluid.
use std::collections::{BTreeMap, BTreeSet, HashMap, VecDeque};

use crate::engine::basin::FluidLevel;
use crate::engine::boiler::Boiler;
use crate::engine::fluid_tank::{BLOCK_CAPACITY, DEFAULT_MAX_HEIGHT, MAX_WIDTH, Pos, Tank};

pub const ID: &str = "create:fluid_tank";
pub const CREATIVE_ID: &str = "create:creative_fluid_tank";
/// `SYNC_RATE`
const SYNC_TICKS: u8 = 8;

/// Whether a block is a tank, and a creative one.
pub fn kind(state: &str) -> Option<bool> {
    match state.split('[').next() {
        Some(ID) => Some(false),
        Some(CREATIVE_ID) => Some(true),
        _ => None,
    }
}

/// `FluidType.getLightLevel` of the fluids there are, as `onFluidStackChanged` dims it.
fn light_of(fluid: &str) -> u8 {
    if fluid == "minecraft:lava" { 12 } else { 0 }
}

/// One block of a tank. Size and fluid only count on the controller.
#[derive(Clone, Debug)]
pub struct Part {
    pub creative: bool,
    pub controller: Option<Pos>,
    pub width: i32,
    pub height: i32,
    /// `updateConnectivity`: joins its neighbours on the next tick.
    pub update: bool,
    pub window: bool,
    pub fluid: Option<(String, u32)>,
    pub level: FluidLevel,
    pub boiler: Boiler,
    cooldown: u8,
    queued: bool,
    /// `forceFluidLevelUpdate`: the drawn level jumps instead of moving.
    force: bool,
}

impl Part {
    pub fn new(creative: bool) -> Self {
        Self {
            creative,
            controller: None,
            width: 1,
            height: 1,
            update: true,
            window: true,
            fluid: None,
            level: FluidLevel { previous: 0.0, value: 0.0, target: 0.0, speed: 0.5 },
            boiler: Boiler::default(),
            cooldown: 0,
            queued: false,
            force: true,
        }
    }

    pub fn capacity(&self) -> u32 {
        (self.width * self.width * self.height) as u32 * BLOCK_CAPACITY
    }

    pub fn amount(&self) -> u32 {
        self.fluid.as_ref().map_or(0, |f| f.1)
    }

    /// `getFillState`
    pub fn fraction(&self) -> f32 {
        self.amount() as f32 / self.capacity() as f32
    }

    /// `applyFluidTankSize`
    fn trim(&mut self) {
        let capacity = self.capacity();
        if let Some(fluid) = &mut self.fluid {
            fluid.1 = if self.creative { capacity } else { fluid.1.min(capacity) };
        }
        self.force = true;
    }

    fn put(&mut self, fluid: &str, amount: u32, simulate: bool) -> u32 {
        if self.creative {
            return amount;
        }
        let there = match &self.fluid {
            Some((id, _)) if id != fluid => return 0,
            Some((_, there)) => *there,
            None => 0,
        };
        let amount = amount.min(self.capacity().saturating_sub(there));
        if !simulate && amount > 0 {
            self.fluid = Some((fluid.to_owned(), there + amount));
        }
        amount
    }
}

/// What a block looks like: its state's properties.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Look {
    pub creative: bool,
    pub bottom: bool,
    pub top: bool,
    pub shape: &'static str,
    /// The sides with a block of the same tank: west 1, east 2, north 4, south 8.
    pub connections: u8,
    pub light: u8,
}

impl Look {
    pub fn state_string(self) -> String {
        format!(
            "{}[bottom={},create_connections={},create_light={},shape={},top={}]",
            if self.creative { CREATIVE_ID } else { ID },
            self.bottom,
            self.connections,
            self.light,
            self.shape,
            self.top,
        )
    }
}

#[derive(Debug, Default)]
pub struct Tanks {
    parts: HashMap<Pos, Part>,
    updates: BTreeSet<Pos>,
    /// Controllers whose drawn level may move.
    moving: BTreeSet<Pos>,
    /// Blocks whose look may have changed.
    pub restate: BTreeSet<Pos>,
    /// Controllers whose contents changed, for comparators.
    pub touched: BTreeSet<Pos>,
    /// Controllers with an engine on their tank.
    boilers: BTreeSet<Pos>,
}

impl Tanks {
    pub fn get(&self, pos: Pos) -> Option<&Part> {
        self.parts.get(&pos)
    }

    pub fn parts(&self) -> impl Iterator<Item = (Pos, &Part)> {
        self.parts.iter().map(|(&pos, p)| (pos, p))
    }

    /// Every tank by its controller.
    pub fn controllers(&self) -> impl Iterator<Item = (Pos, &Part)> {
        self.parts.iter().filter(|(_, p)| p.controller.is_none()).map(|(&pos, p)| (pos, p))
    }

    /// Follows the block at `pos`.
    pub fn set_state(&mut self, pos: Pos, creative: Option<bool>) {
        if self.parts.get(&pos).map(|p| p.creative) == creative {
            return;
        }
        self.remove(pos);
        if let Some(creative) = creative {
            self.parts.insert(pos, Part::new(creative));
            self.updates.insert(pos);
            self.changed(pos);
        }
    }

    /// Puts back a block read from the world.
    pub fn restore(&mut self, pos: Pos, mut part: Part) {
        part.trim();
        if part.update {
            self.updates.insert(pos);
        } else {
            self.updates.remove(&pos);
        }
        if part.boiler.active() {
            self.boilers.insert(pos);
        }
        self.parts.insert(pos, part);
        self.moving.insert(pos);
        self.touched.insert(pos);
        self.restate.insert(pos);
    }

    /// `FluidTankBlock.onRemove`: the other blocks keep as much as fits in them.
    fn remove(&mut self, pos: Pos) {
        let origin = self.controller(pos);
        let Some(part) = self.parts.remove(&pos) else { return };
        for set in [&mut self.updates, &mut self.restate, &mut self.touched, &mut self.moving] {
            set.remove(&pos);
        }
        match origin {
            Some(origin) if origin == pos => self.split_blocks(pos, &part, true),
            Some(origin) => self.split(origin),
            None => {}
        }
    }

    fn changed(&mut self, pos: Pos) {
        self.restate.insert(pos);
        self.touched.insert(pos);
        self.moving.insert(pos);
    }

    /// `getControllerBE`: none while the controller's chunk was never loaded.
    pub fn controller(&self, pos: Pos) -> Option<Pos> {
        let origin = self.parts.get(&pos)?.controller.unwrap_or(pos);
        self.parts.contains_key(&origin).then_some(origin)
    }

    /// The tank a block belongs to: its controller and that one's state.
    pub fn tank(&self, pos: Pos) -> Option<(Pos, &Part)> {
        let origin = self.controller(pos)?;
        Some((origin, &self.parts[&origin]))
    }

    pub fn shape(&self, pos: Pos) -> Option<Tank> {
        let (origin, part) = self.tank(pos)?;
        Tank::new(origin, part.width, part.height)
    }

    /// `ConnectivityHandler.splitMulti`
    fn split(&mut self, pos: Pos) {
        let Some((origin, part)) = self.tank(pos) else { return };
        let part = part.clone();
        self.split_blocks(origin, &part, false);
    }

    fn split_blocks(&mut self, origin: Pos, was: &Part, gone: bool) {
        if was.width == 1 && was.height == 1 {
            return;
        }
        let Some(tank) = Tank::new(origin, was.width, was.height) else { return };
        let mut left = was.fluid.clone();
        if let Some(fluid) = &mut left
            && !gone
        {
            fluid.1 = fluid.1.saturating_sub(BLOCK_CAPACITY);
        }
        for pos in tank.parts() {
            if self.parts.get(&pos).is_none_or(|p| p.controller.unwrap_or(pos) != origin) {
                continue;
            }
            let Some(part) = self.parts.get_mut(&pos) else { continue };
            // A part whose controller is gone keeps the windows it had on its own.
            if !gone {
                part.window = was.window;
            }
            part.controller = None;
            part.boiler.clear();
            part.width = 1;
            part.height = 1;
            part.update = true;
            if pos != origin
                && let Some((id, amount)) = &mut left
            {
                if part.creative {
                    part.fluid.get_or_insert_with(|| (id.clone(), BLOCK_CAPACITY));
                } else {
                    let share = part.put(id, (*amount).min(BLOCK_CAPACITY), false);
                    *amount -= share;
                }
            }
            part.trim();
            self.updates.insert(pos);
            self.changed(pos);
        }
    }

    /// Joins the blocks that wait for it, and moves the drawn levels.
    pub fn tick(&mut self) {
        for pos in std::mem::take(&mut self.updates) {
            let Some(part) = self.parts.get_mut(&pos).filter(|p| p.update) else { continue };
            part.update = false;
            if part.controller.is_none() {
                self.form(pos);
            }
        }
        let parts = &mut self.parts;
        self.moving.retain(|pos| {
            let Some(part) = parts.get_mut(pos).filter(|p| p.controller.is_none()) else { return false };
            let fraction = part.fraction();
            // `sendData`: at once, then at most every eighth tick and slower.
            if part.force {
                part.force = false;
                part.level = FluidLevel { previous: fraction, value: fraction, target: fraction, speed: 0.5 };
            } else if part.cooldown > 0 {
                part.cooldown -= 1;
                part.queued |= part.level.target != fraction;
                if part.cooldown == 0 && part.queued {
                    part.queued = false;
                    part.level.target = fraction;
                    part.level.speed = 0.125;
                    part.cooldown = SYNC_TICKS;
                }
            } else if part.level.target != fraction {
                part.level.target = fraction;
                part.level.speed = 0.5;
                part.cooldown = SYNC_TICKS;
            }
            part.level.tick();
            part.cooldown > 0 || part.level.previous != part.level.value || part.level.value != part.level.target
        });
    }

    /// `sendDataImmediately`
    pub fn show_now(&mut self, pos: Pos) {
        if let Some(part) = self.controller(pos).and_then(|o| self.parts.get_mut(&o)) {
            part.cooldown = 0;
            part.queued = false;
        }
    }

    /// `ConnectivityHandler.formMulti`
    fn form(&mut self, start: Pos) {
        let least = [start[0] - MAX_WIDTH, start[2] - MAX_WIDTH];
        let creative = self.parts[&start].creative;
        let mut queue: Vec<(i32, Pos)> = Vec::new();
        let mut visited = BTreeSet::new();
        let mut frontier = VecDeque::from([start]);
        while let Some(pos) = frontier.pop_front() {
            if !visited.insert(pos) {
                continue;
            }
            let amount = self.best(pos).map_or(0, |(_, amount)| amount);
            if amount > 1 {
                queue.push((amount, pos));
            }
            for axis in 0..3 {
                let mut next = pos;
                next[axis] -= 1;
                if next[0] > least[0]
                    && next[2] > least[1]
                    && !visited.contains(&next)
                    && self.parts.get(&next).is_some_and(|p| p.creative == creative)
                {
                    frontier.push_back(next);
                }
            }
        }
        queue.sort_by_key(|(amount, _)| -amount);
        for (_, pos) in queue {
            self.create(pos);
        }
    }

    /// The widest of the largest tanks that could start at `pos`, and its number of blocks.
    fn best(&self, pos: Pos) -> Option<(i32, i32)> {
        if self.controller(pos)? != pos {
            return None;
        }
        (1..=MAX_WIDTH)
            .map(|width| (width, width * width * self.height_at(pos, width)))
            .fold(None, |best: Option<(i32, i32)>, new| match best {
                Some(best) if new.1 < best.1 => Some(best),
                _ => Some(new),
            })
    }

    fn create(&mut self, pos: Pos) {
        let Some((width, amount)) = self.best(pos) else { return };
        let part = &self.parts[&pos];
        if part.width == width && width * width * part.height == amount {
            return;
        }
        self.split(pos);
        let height = self.height_at(pos, width);
        let Some(tank) = Tank::new(pos, width, height) else { return };
        let Some(mut whole) = self.parts.get(&pos).cloned() else { return };
        whole.width = width;
        whole.height = height;
        whole.controller = None;
        whole.update = false;
        whole.trim();
        for at in tank.parts().filter(|&at| at != pos) {
            // What another tank held goes into this one before it falls apart.
            if let Some(fluid) = self.parts.get_mut(&at).and_then(|p| p.fluid.take()) {
                if whole.creative {
                    let capacity = whole.capacity();
                    whole.fluid.get_or_insert((fluid.0, capacity));
                } else {
                    whole.put(&fluid.0, fluid.1, false);
                }
            }
            self.split(at);
            let Some(part) = self.parts.get_mut(&at) else { continue };
            part.controller = Some(pos);
            part.width = width;
            part.height = height;
            part.update = false;
            part.fluid = None;
            self.updates.remove(&at);
            self.changed(at);
        }
        self.parts.insert(pos, whole);
        self.updates.remove(&pos);
        self.changed(pos);
    }

    /// `tryToFormNewMultiOfWidth`, only looking: how high a tank of `width` starting at `origin`
    /// could be.
    fn height_at(&self, origin: Pos, width: i32) -> i32 {
        let Some(base) = self.parts.get(&origin) else { return 0 };
        let fluid = base.fluid.as_ref().map(|f| &f.0);
        let fits = |pos: Pos| {
            let Some((at, other)) = self.tank(pos) else { return false };
            if other.creative != base.creative
                || other.width > width
                || other.width == width && other.height == DEFAULT_MAX_HEIGHT
            {
                return false;
            }
            let inside = |i: usize| at[i] >= origin[i] && at[i] + other.width <= origin[i] + width;
            let same = match (fluid, &other.fluid) {
                (Some(a), Some((b, _))) => a == b,
                _ => true,
            };
            same && (at == origin || inside(0) && inside(2))
        };
        (0..DEFAULT_MAX_HEIGHT)
            .take_while(|&up| {
                (0..width).all(|x| (0..width).all(|z| fits([origin[0] + x, origin[1] + up, origin[2] + z])))
            })
            .count() as i32
    }

    /// The fluid in the tank at `pos` and how much there is. A creative tank is always full.
    pub fn fluid(&self, pos: Pos) -> Option<(&str, u32)> {
        let tank = self.tank(pos)?.1;
        let (id, amount) = tank.fluid.as_ref().filter(|_| !tank.boiler.active())?;
        Some((id, *amount))
    }

    /// `updateBoilerState`: the number of engines and whistles on each tank, by its controller.
    pub fn set_engines(&mut self, engines: &BTreeMap<Pos, (u32, u32)>) {
        let known = std::mem::take(&mut self.boilers);
        for pos in known.union(&engines.keys().copied().collect()).copied() {
            let Some(part) = self.parts.get_mut(&pos).filter(|p| p.controller.is_none()) else { continue };
            let was = part.boiler.active();
            (part.boiler.engines, part.boiler.whistles) = engines.get(&pos).copied().unwrap_or_default();
            if !part.boiler.active() {
                continue;
            }
            self.boilers.insert(pos);
            if !was {
                part.window = false;
                if let Some(tank) = self.shape(pos) {
                    self.restate.extend(tank.parts());
                }
            }
        }
    }

    /// The boiler of a controller, its width and height, and whether it is a creative tank.
    pub fn boiler_mut(&mut self, pos: Pos) -> Option<(&mut Boiler, i32, i32, bool)> {
        let part = self.parts.get_mut(&pos)?;
        Some((&mut part.boiler, part.width, part.height, part.creative))
    }

    /// `FluidTank.fill`: how much went in.
    pub fn fill(&mut self, pos: Pos, fluid: &str, amount: u32, simulate: bool) -> u32 {
        let Some(origin) = self.controller(pos) else { return 0 };
        let Some(part) = self.parts.get_mut(&origin) else { return 0 };
        if part.boiler.active() {
            // `BoilerFluidHandler`
            if fluid != "minecraft:water" {
                return 0;
            }
            if !simulate {
                part.boiler.fill(amount);
            }
            return amount;
        }
        let filled = part.put(fluid, amount, simulate);
        if !simulate && filled > 0 && !part.creative {
            self.contents_changed(origin);
        }
        filled
    }

    /// `FluidTank.drain`: how much came out.
    pub fn drain(&mut self, pos: Pos, amount: u32, simulate: bool) -> Option<(String, u32)> {
        let origin = self.controller(pos)?;
        let part = self.parts.get_mut(&origin).filter(|p| !p.boiler.active())?;
        let (id, there) = part.fluid.as_mut()?;
        let out = (id.clone(), amount.min(*there));
        if !simulate && !part.creative && out.1 > 0 {
            *there -= out.1;
            if *there == 0 {
                part.fluid = None;
            }
            self.contents_changed(origin);
        }
        (out.1 > 0).then_some(out)
    }

    /// `CreativeSmartFluidTank.setContainedFluid`
    pub fn set_contained(&mut self, pos: Pos, fluid: Option<&str>) {
        let Some(origin) = self.controller(pos) else { return };
        let Some(part) = self.parts.get_mut(&origin).filter(|p| p.creative) else { return };
        part.fluid = fluid.map(|f| (f.to_owned(), part.capacity()));
        self.contents_changed(origin);
    }

    fn contents_changed(&mut self, origin: Pos) {
        self.touched.insert(origin);
        self.moving.insert(origin);
        // Only lava shines, and only its surface moves the light.
        let shines = |p: &Part| p.fluid.as_ref().is_none_or(|f| light_of(&f.0) > 0);
        if self.parts.get(&origin).is_some_and(shines)
            && let Some(tank) = self.shape(origin)
        {
            self.restate.extend(tank.parts());
        }
    }

    /// `toggleWindows`
    pub fn toggle_windows(&mut self, pos: Pos) {
        let Some(tank) = self.shape(pos) else { return };
        if let Some(part) = self.parts.get_mut(&tank.root) {
            if part.boiler.active() {
                return;
            }
            part.window = !part.window;
        }
        self.restate.extend(tank.parts());
    }

    /// `ComparatorUtil.fractionToRedstoneLevel`
    pub fn signal(&self, pos: Pos) -> u8 {
        let fraction = self.tank(pos).map_or(0.0, |(_, t)| f64::from(t.fraction()));
        signal_of(fraction)
    }

    pub fn look(&self, pos: Pos) -> Option<Look> {
        let (origin, whole) = self.tank(pos)?;
        let tank = Tank::new(origin, whole.width, whole.height)?;
        let light = whole.fluid.as_ref().map_or(0, |f| light_of(&f.0));
        let lit_layers = (whole.fraction() * whole.height as f32 + 1.0) as i32;
        Some(Look {
            creative: whole.creative,
            bottom: tank.bottom(pos),
            top: tank.top(pos),
            shape: tank.shape(pos, whole.window),
            connections: tank.horizontal_mask(pos),
            light: match light {
                _ if !whole.window => 0,
                0 => 0,
                _ if pos[1] - origin[1] < lit_layers => light,
                _ => 1,
            },
        })
    }
}

/// `ComparatorUtil.fractionToRedstoneLevel`
pub fn signal_of(fraction: f64) -> u8 {
    (fraction * 14.0 + f64::from(u8::from(fraction > 0.0))).clamp(0.0, 15.0) as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_engine_makes_it_a_boiler() {
        let mut t = world([[0, 0, 0], [0, 1, 0]]);
        t.tick();
        assert_eq!(t.fill([0, 1, 0], "minecraft:lava", 500, false), 500);
        t.set_engines(&BTreeMap::from([([0, 0, 0], (1, 0))]));
        assert!(!t.get([0, 0, 0]).unwrap().window);
        t.toggle_windows([0, 1, 0]);
        assert!(!t.get([0, 0, 0]).unwrap().window);
        assert_eq!(t.fill([0, 1, 0], "minecraft:lava", 500, false), 0);
        assert_eq!(t.fill([0, 1, 0], "minecraft:water", 99_000, false), 99_000);
        assert!(t.fluid([0, 0, 0]).is_none() && t.drain([0, 0, 0], 1, false).is_none());
        t.set_engines(&BTreeMap::new());
        assert_eq!(t.fluid([0, 0, 0]), Some(("minecraft:lava", 500)), "it had its own all along");
        t.set_engines(&BTreeMap::from([([0, 0, 0], (1, 0))]));
        t.set_state([0, 1, 0], None);
        assert!(!t.get([0, 0, 0]).unwrap().boiler.active());
    }

    fn boxed(w: i32, h: i32) -> impl Iterator<Item = Pos> {
        (0..h).flat_map(move |y| (0..w).flat_map(move |x| (0..w).map(move |z| [x, y, z])))
    }

    fn world(blocks: impl IntoIterator<Item = Pos>) -> Tanks {
        let mut t = Tanks::default();
        for pos in blocks {
            t.set_state(pos, Some(false));
            t.tick();
        }
        t
    }

    fn size(t: &Tanks, pos: Pos) -> (Pos, i32, i32) {
        let (origin, p) = t.tank(pos).unwrap();
        (origin, p.width, p.height)
    }

    #[test]
    fn blocks_join_up_to_three_wide_and_thirty_two_high() {
        let t = world(boxed(3, 32));
        assert!(boxed(3, 32).all(|p| size(&t, p) == ([0, 0, 0], 3, 32)));
        assert_eq!(t.tank([2, 31, 2]).unwrap().1.capacity(), 2_304_000);
        let t = world((0..33).map(|y| [0, y, 0]));
        assert_eq!((size(&t, [0, 31, 0]).2, size(&t, [0, 32, 0]).2), (32, 1));
        // Placed from the far corner, too.
        let mut all: Vec<Pos> = boxed(2, 3).collect();
        all.reverse();
        assert_eq!(size(&world(all), [1, 2, 1]), ([0, 0, 0], 2, 3));
    }

    #[test]
    fn joining_adds_the_fluids_up_and_different_ones_stay_apart() {
        let mut t = world([[0, 0, 0], [0, 2, 0]]);
        assert_eq!(t.fill([0, 0, 0], "a", 9000, false), 8000);
        assert_eq!(t.fill([0, 2, 0], "a", 3000, false), 3000);
        t.set_state([0, 1, 0], Some(false));
        t.tick();
        assert_eq!(size(&t, [0, 2, 0]), ([0, 0, 0], 1, 3));
        assert_eq!(t.fluid([0, 2, 0]), Some(("a", 11_000)));

        let mut t = world([[0, 0, 0]]);
        t.fill([0, 0, 0], "a", 1, false);
        t.set_state([0, 2, 0], Some(false));
        t.tick();
        t.fill([0, 2, 0], "b", 1, false);
        t.set_state([0, 1, 0], Some(false));
        t.tick();
        // The new block starts the search, so it joins the one above it.
        assert_eq!((t.fluid([0, 0, 0]), t.fluid([0, 1, 0])), (Some(("a", 1)), Some(("b", 1))));
    }

    #[test]
    fn breaking_a_block_loses_only_what_no_longer_fits() {
        let mut t = world(boxed(2, 1));
        t.fill([1, 0, 1], "a", 25_000, false);
        t.set_state([0, 0, 0], None);
        t.tick();
        let held = |t: &Tanks| t.controllers().map(|(_, p)| p.amount()).sum::<u32>();
        assert_eq!(held(&t), 24_000);
        let mut t = world((0..3).map(|y| [0, y, 0]));
        t.fill([0, 0, 0], "a", 10_000, false);
        t.set_state([0, 2, 0], None);
        t.tick();
        assert_eq!((size(&t, [0, 1, 0]), t.fluid([0, 0, 0])), (([0, 0, 0], 1, 2), Some(("a", 10_000))));
    }

    #[test]
    fn creative_tanks_never_change_by_filling_or_draining() {
        let mut t = Tanks::default();
        t.set_state([0, 0, 0], Some(true));
        t.set_state([0, 1, 0], Some(false));
        t.tick();
        assert_eq!(size(&t, [0, 1, 0]), ([0, 1, 0], 1, 1));
        assert_eq!((t.fill([0, 0, 0], "a", 500, false), t.fluid([0, 0, 0])), (500, None));
        t.set_contained([0, 0, 0], Some("a"));
        assert_eq!(t.drain([0, 0, 0], 9000, false), Some(("a".into(), 8000)));
        assert_eq!((t.fluid([0, 0, 0]), t.signal([0, 0, 0])), (Some(("a", 8000)), 15));
    }

    #[test]
    fn looks_and_signals_follow_the_tank() {
        let mut t = world(boxed(2, 2));
        assert_eq!(t.signal([0, 0, 0]), 0);
        t.fill([0, 0, 0], "minecraft:lava", 16_000, false);
        assert_eq!(t.signal([1, 1, 1]), 4);
        assert_eq!(
            t.look([1, 0, 0]).unwrap().state_string(),
            "create:fluid_tank[bottom=true,create_connections=9,create_light=12,shape=window_ne,top=false]"
        );
        assert_eq!(t.look([1, 1, 0]).unwrap().light, 1);
        t.toggle_windows([1, 1, 0]);
        let look = t.look([0, 0, 0]).unwrap();
        assert_eq!((look.shape, look.light), ("plain", 0));
    }

    #[test]
    fn the_drawn_level_follows_the_contents() {
        let mut t = world([[0, 0, 0]]);
        t.fill([0, 0, 0], "a", 8000, false);
        t.tick();
        let level = t.get([0, 0, 0]).unwrap().level;
        assert_eq!((level.target, level.value), (1.0, 0.5));
        (0..60).for_each(|_| t.tick());
        assert!(t.moving.is_empty() && t.get([0, 0, 0]).unwrap().level.value == 1.0);
    }
}
