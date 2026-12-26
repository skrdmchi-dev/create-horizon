//! The Threshold Switch and the Smart Observer: `ThresholdSwitchBlockEntity`,
//! `SmartObserverBlockEntity` and their blocks. Their filters and numbers live with the other
//! redstone blocks (`Redstone::watchers`), where a signal can be read at any time.
use mod_api::*;

use crate::basin_hooks::emptied;
use crate::belt_hooks::block_string;
use crate::dims;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::funnel_hooks::Target;
use crate::funnels::{Slot, Slots, horizontal_angle};
use crate::fixtures::HATCH;
use crate::gearshifts::prop;
use crate::redstone::redstone;
use crate::tunnels::add;
use crate::{CreateState, dir_from_api, replace_prop_in_state_str as with, resolve_item_with_state};

pub const THRESHOLD: &str = "create:stockpile_switch";
pub const SMART: &str = "create:content_observer";

/// `DEFAULT_DELAY`
const DELAY: u8 = 6;

/// `ThresholdSwitchBlockEntity.ThresholdType`, without the Rope Pulley's height.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Holds {
    #[default]
    Nothing,
    Items,
    Fluid,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Threshold {
    pub on: i32,
    pub off: i32,
    pub min: i32,
    pub level: i32,
    pub max: i32,
    pub stacks: bool,
    pub state: bool,
    pub inverted: bool,
    pub powered: bool,
    pub holds: Holds,
}

impl Default for Threshold {
    fn default() -> Self {
        Self {
            on: 128,
            off: 64,
            min: 0,
            level: -1,
            max: 0,
            stacks: false,
            state: false,
            inverted: false,
            powered: false,
            holds: Holds::Nothing,
        }
    }
}

impl Threshold {
    /// `updateCurrentLevel`, given how much there is and how much would fit. The `level` its block
    /// shows from now on, and whether its signal is to change.
    pub fn read(&mut self, found: Option<(i32, i32)>) -> Option<(u8, bool)> {
        let Some((level, max)) = found else {
            (self.min, self.max) = (-1, -1);
            if self.level == -1 {
                return None;
            }
            (self.level, self.state) = (-1, false);
            return Some((0, true));
        };
        (self.min, self.max) = (0, max);
        self.level = clamp(level, 0, max);
        let was = self.state;
        if self.state && self.level <= self.off {
            self.state = false;
        } else if !self.state && self.level >= self.on {
            self.state = true;
        }
        let shown = if self.level > 0 { (1.0 + self.level as f32 / max as f32 * 4.0) as u8 } else { 0 };
        Some((shown, was != self.state))
    }

    fn should_be_powered(&self) -> bool {
        self.inverted != self.state
    }
}

/// `Mth.clamp`
pub fn clamp(value: i32, min: i32, max: i32) -> i32 {
    if value < min { min } else { value.min(max) }
}

#[derive(Clone, Debug)]
pub enum Kind {
    Threshold(Threshold),
    /// `turnOffTicks`
    Smart(u8),
    /// An Item Hatch, which only has the filter.
    Hatch,
}

#[derive(Clone, Debug)]
pub struct Watcher {
    pub filter: Option<ItemStack>,
    pub kind: Kind,
    /// Ticks until its scheduled block tick.
    pub scheduled: Option<u8>,
    lazy: u8,
}

impl Watcher {
    pub fn of(id: &str) -> Option<Self> {
        let kind = match id {
            THRESHOLD => Kind::Threshold(Threshold::default()),
            SMART => Kind::Smart(0),
            HATCH => Kind::Hatch,
            _ => return None,
        };
        Some(Self { filter: None, kind, scheduled: None, lazy: 0 })
    }

    /// The filter's callback.
    pub fn look_again(&mut self) {
        self.lazy = 0;
    }

    pub fn passes(&self, item: ItemKey) -> bool {
        self.filter.as_ref().is_none_or(|f| f.item() == item)
    }
}

/// What the window sends: `ConfigureThresholdSwitchPacket`.
pub struct Edit {
    pub player: u128,
    pub pos: Pos,
    pub off: i32,
    pub on: i32,
    pub invert: bool,
    pub stacks: bool,
}

// ---------------------------------------------------------------------------------------------
// The blocks
// ---------------------------------------------------------------------------------------------

pub fn dir(name: &str) -> Option<Dir> {
    Dir::ALL.into_iter().find(|d| d.name() == name)
}

pub fn id_of(state: &str) -> &str {
    state.split('[').next().unwrap_or(state)
}

pub fn is(state: &str) -> bool {
    matches!(id_of(state), THRESHOLD | SMART)
}

/// `DirectedDirectionalBlock.getTargetDirection`
pub fn looks(state: &str) -> Dir {
    match prop(state, "target") {
        Some("ceiling") => Dir::Up,
        Some("floor") => Dir::Down,
        _ => prop(state, "facing").and_then(dir).unwrap_or(Dir::North),
    }
}

/// `FilteredDetectorFilterSlot`: its place on `side`, if it has one there.
pub fn slot_on(state: &str, side: Dir) -> Option<Slot> {
    if id_of(state) == HATCH {
        // `HatchFilterSlot`, the same from every side; it is drawn once.
        let facing = prop(state, "facing").and_then(dir)?;
        let v = facing.vector();
        let centre = [0.5 + v[0] as f32 * 1.5 / 16.0, 5.15 / 16.0, 0.5 + v[2] as f32 * 1.5 / 16.0];
        return (side == facing.opposite()).then_some(Slot { centre, y_rot: horizontal_angle(facing), x_rot: -45.0 });
    }
    if !is(state) {
        return None;
    }
    let (target, facing) = (looks(state), prop(state, "facing").and_then(dir)?);
    let both = id_of(state) == THRESHOLD;
    let active = if side == target {
        false
    } else if side == target.opposite() {
        true
    } else if target.axis() != Axis::Y {
        side == Dir::Up || side == Dir::Down && both
    } else if both {
        side.axis() == facing.clockwise(Axis::Y).axis()
    } else {
        side == facing
    };
    if !active {
        return None;
    }
    let out = 7.5 / 16.0;
    let centre = side.vector().map(|v| 0.5 + v as f32 * out);
    let (y_rot, x_rot) = match side {
        Dir::Up => (horizontal_angle(facing), 90.0),
        Dir::Down => (180.0, 270.0),
        _ => (horizontal_angle(side) + 180.0, 0.0),
    };
    Some(Slot { centre, y_rot, x_rot })
}

/// Whether a click at `hit` on `face` is one on the filter slot.
pub fn hits_slot(state: &str, pos: Pos, face: Dir, hit: [f64; 3]) -> bool {
    let local: [f64; 3] = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
    if id_of(state) == HATCH {
        let slot = prop(state, "facing").and_then(dir).and_then(|f| slot_on(state, f.opposite()));
        return slot.is_some_and(|slot| {
            let low = [slot.centre[0], slot.centre[1] - 0.125, slot.centre[2]];
            (0..3).map(|i| (local[i] - f64::from(low[i])).powi(2)).sum::<f64>().sqrt() < 0.5 * 0.965 / 2.0
        });
    }
    slot_on(state, face).is_some_and(|slot| crate::tunnels::hits(slot, local))
}

/// True for a click that is about the filter.
pub fn classify(state: &str, pos: Pos, held: Option<&str>, sneaking: bool, face: Dir, hit: [f64; 3]) -> bool {
    (is(state) || id_of(state) == HATCH) && !sneaking && held != Some("create:wrench") && hits_slot(state, pos, face, hit)
}

/// The filter slot a player looks at.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<(Pos, Slot)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else { return None };
    let (pos, face) = ([pos.x, pos.y, pos.z], Dir::from_vector(hit.face)?);
    let state = host.block_state_string(state)?;
    let aimed = hits_slot(&state, pos, face, hit.point) && !host.is_key_down("key.keyboard.left.shift");
    let face = if id_of(&state) == HATCH { prop(&state, "facing").and_then(dir)?.opposite() } else { face };
    aimed.then(|| slot_on(&state, face)).flatten().map(|slot| (pos, slot))
}

/// `Direction.orderedByNearest`
fn nearest_looks(yaw: f32, pitch: f32) -> [Dir; 6] {
    let (yaw, pitch) = (yaw.to_radians(), pitch.to_radians());
    let look = [-yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()];
    let along = |d: &Dir| d.vector().iter().zip(look).map(|(&v, l)| v as f32 * l).sum::<f32>();
    let mut all = Dir::ALL;
    all.sort_by(|a, b| along(b).total_cmp(&along(a)));
    all
}

/// The same, for a block put against `clicked`: what was clicked comes first.
pub fn looks_from(yaw: f32, pitch: f32, clicked: Option<Dir>) -> [Dir; 6] {
    let mut all = nearest_looks(yaw, pitch);
    if let Some(at) = clicked.and_then(|face| all.iter().position(|d| *d == face.opposite())) {
        all[..=at].rotate_right(1);
    }
    all
}

/// Whether the block holds items or fluids, or for a Smart Observer lets some pass.
fn worth_watching(state: &str, smart: bool) -> bool {
    let id = id_of(state);
    if let Some(name) = id.strip_prefix("create:") {
        return matches!(
            name,
            "belt" | "depot" | "weighted_ejector" | "basin" | "millstone" | "chute" | "smart_chute" | "deployer"
                | "mechanical_crafter" | "item_vault" | "mechanical_saw" | "crushing_wheel_controller" | "item_drain"
                | "packager" | "repackager" | "package_frogport" | "fluid_tank" | "creative_fluid_tank" | "spout" | "hose_pulley"
                | "portable_fluid_interface" | "portable_storage_interface" | "creative_crate" | "stock_ticker"
        ) || name.ends_with("_postbox")
            || name.ends_with("_toolbox")
            || smart && (name.ends_with("funnel") || crate::pipes::BLOCKS.contains(&id));
    }
    let Some(name) = id.strip_prefix("minecraft:") else { return false };
    matches!(
        name,
        "barrel" | "hopper" | "dropper" | "dispenser" | "furnace" | "blast_furnace" | "smoker" | "brewing_stand"
            | "crafter" | "chiseled_bookshelf" | "decorated_pot" | "jukebox"
    ) || name.ends_with("shulker_box")
        || name.ends_with("_shelf")
        || name.ends_with("chest") && name != "ender_chest"
}

pub fn register(registrar: &mut dyn Registrar) {
    for id in [THRESHOLD, SMART] {
        let key = registrar.block_key(id);
        registrar.block_part(key, WatcherPart);
    }
}

struct WatcherPart;

impl BlockPart for WatcherPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[
            Some(HookId::StateForPlacement),
            Some(HookId::BlockSignal),
            Some(HookId::IsSignalSource),
            Some(HookId::ShouldRedstoneWireConnectTo),
        ]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let PlacementSource::Player { yaw, pitch, sneaking } = event.context.source else { return None };
        let at = event.context.pos;
        let looks = nearest_looks(yaw, pitch);
        let smart = level.state_string(event.state).is_some_and(|s| id_of(&s) == SMART);
        let clicked = (!event.context.replace_clicked).then(|| dir_from_api(event.context.face));
        let found = looks_from(yaw, pitch, clicked).into_iter().find(|side| {
            let there = level.block_state(add([at.x, at.y, at.z], side.vector())).and_then(|s| level.state_string(s));
            there.is_some_and(|s| worth_watching(&s, smart))
        });
        let way = found.unwrap_or(if sneaking { looks[0] } else { looks[0].opposite() });
        let (target, facing) = match way {
            Dir::Up => ("ceiling", crate::horizontal_from_yaw(yaw)),
            Dir::Down => ("floor", crate::horizontal_from_yaw(yaw)),
            side => ("wall", side),
        };
        let states = level.block_states();
        let state = event.state.with(&states, "target", target).ok()?;
        Some(state.with(&states, "facing", facing.name()).ok())
    }

    fn block_signal(&self, level: &dyn LevelHost, event: &mut BlockSignalEvent) {
        event.signal = 0;
        let Some(text) = level.state_string(event.state) else { return };
        let _in = dims::enter(event.dimension);
        let side = dir_from_api(event.face).opposite();
        if event.direct || side == looks(&text).opposite() || !dims::runs() {
            return;
        }
        let at = [event.pos.x, event.pos.y, event.pos.z];
        let on = match prop(&text, "powered") {
            Some(powered) => powered == "true",
            None => redstone().watchers.get(&at).is_some_and(|w| matches!(&w.kind, Kind::Threshold(t) if t.powered)),
        };
        event.signal = if on { 15 } else { 0 };
    }

    fn is_signal_source(&self, level: &dyn LevelHost, event: &mut IsSignalSourceEvent) {
        let powered = level.state_string(event.state).and_then(|t| Some(prop(&t, "powered")? == "true"));
        event.source = powered.unwrap_or(true);
    }

    /// `canConnectRedstone`
    fn should_redstone_wire_connect_to(&self, level: &dyn LevelHost, event: &mut ShouldRedstoneWireConnectToEvent) {
        let text = level.state_string(event.state).unwrap_or_default();
        let from = event.direction.map(|d| dir_from_api(d).opposite());
        event.connected = if id_of(&text) == SMART {
            from.is_none() || from != prop(&text, "facing").and_then(dir)
        } else {
            from.is_some_and(|side| side != looks(&text))
        };
    }
}

// ---------------------------------------------------------------------------------------------
// The server tick
// ---------------------------------------------------------------------------------------------

#[derive(Default)]
pub struct Writes {
    /// A property to change, and whether the blocks around hear of it.
    states: Vec<(Pos, &'static str, String, bool)>,
    /// `updateNeighborsAt`
    told: Vec<Pos>,
}

/// The fluid tanks at `pos`: what is in them, how much, and how much fits.
pub fn tanks(st: &CreateState, pos: Pos) -> Option<Vec<(Option<(String, i32)>, i32)>> {
    let s = &st.storage;
    let one = |fluid: Option<(String, u32)>, fits: i32| vec![(fluid.map(|(id, n)| (id, n as i32)), fits)];
    if let Some((_, tank)) = s.tanks.tank(pos) {
        if tank.boiler.active() {
            return Some(one(None, 10_000));
        }
        let fits = s.tanks.shape(pos)?.capacity() as i32;
        return Some(one(tank.fluid.clone(), fits));
    }
    if let Some(basin) = s.basins.get(&pos) {
        let tank = |t| (basin.core.fluid(t).map(|f| (f.key.clone(), f.amount as i32)), 1000);
        return Some((0..4).map(tank).collect());
    }
    if let Some(hose) = s.hoses.get(&pos) {
        return Some(one(hose.tank.clone(), 1500));
    }
    if let Some(drain) = s.drains.get(&pos) {
        return Some(one(drain.tank.fluid.clone(), 1500));
    }
    s.spouts.get(&pos).map(|spout| one(spout.tank.fluid.clone(), 1000))
}

/// How many of a slot's items fit: `min(maxStackSize, getSlotLimit)`.
fn fits(state: &str, stack: u32) -> u32 {
    match id_of(state) {
        "create:mechanical_crafter" | "create:packager" | "create:repackager" => 1,
        "create:depot" | "create:weighted_ejector" | "create:item_vault" | "create:millstone" => stack.min(64),
        id if id.starts_with("create:") => stack,
        _ => stack.min(64),
    }
}

/// What a Threshold Switch counts.
fn count(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    watcher: &Watcher,
    wanted: Option<&str>,
) -> (Holds, i32, i32) {
    let (mut now, mut max, mut holds) = (0, 0, Holds::Nothing);
    let state = block_string(&*host, level, pos).unwrap_or_default();
    // A vanilla cauldron or composter has no block entity to look at, and a `ProcessingInventory`
    // is not suitable.
    let busy = matches!(id_of(&state), "create:mechanical_saw" | "create:crushing_wheel_controller");
    if !busy {
        let CreateState { storage, belts, item_names, .. } = st;
        if let Some(mut target) = Target::whole(host, level, storage, Some(belts), item_names, pos) {
            holds = Holds::Items;
            for slot in 0..target.slots() {
                let stack = target.stack(slot);
                max += fits(&state, stack.as_ref().map_or(64, |s| s.maximum));
                now += stack.filter(|s| watcher.passes(s.payload.item())).map_or(0, |s| s.count);
            }
        }
        if holds == Holds::Items && id_of(&state) == "create:depot" {
            max += 8 * 64;
            let outputs = st.storage.depot_outputs.get(&pos).into_iter().flatten();
            now += outputs.filter(|h| wanted.is_none_or(|w| w == h.item_id)).map(|h| h.count).sum::<u32>();
        }
    }
    let (mut now, mut max) = (now as i32, max as i32);
    if let Some(tanks) = tanks(st, pos) {
        if holds == Holds::Nothing {
            holds = Holds::Fluid;
        }
        for (fluid, space) in tanks {
            max += space;
            now += fluid.filter(|(id, _)| lets_fluid(wanted, id)).map_or(0, |f| f.1);
        }
    }
    (holds, now, max)
}

/// `FilterItemStack.test(FluidStack)`: only what empties into a fluid lets that one through.
pub fn lets_fluid(wanted: Option<&str>, fluid: &str) -> bool {
    wanted.is_none_or(|item| emptied(item).is_some_and(|e| e.2 == fluid))
}

/// What a Smart Observer sees this tick: for how long it lights up.
fn seen(
    host: &mut dyn ServerHost,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    watcher: &Watcher,
    wanted: Option<&str>,
) -> Option<u8> {
    let state = block_string(&*host, level, pos)?;
    if wanted == Some(id_of(&state)) {
        return Some(3);
    }
    if st.belts.segment(pos).is_some() {
        return st.belts.any_centred(pos, 0.45, |item| watcher.passes(item.item())).then_some(DELAY);
    }
    if id_of(&state) == "create:depot" {
        let held = st.storage.depots.get(&pos).filter(|_| st.storage.depot_ready(pos));
        return held.filter(|h| wanted.is_none_or(|w| w == h.item_id)).map(|_| DELAY);
    }
    if let Some(pipe) = st.storage.pipes.get(pos) {
        let flows = pipe.sides.iter().flatten().filter_map(|c| c.flow.as_ref());
        let mut here = flows.filter(|f| f.inbound && f.complete);
        return here.any(|f| lets_fluid(wanted, &f.fluid)).then_some(DELAY);
    }
    if let Some(conveyor) = st.chains.all.get(&pos) {
        return conveyor.looping.iter().any(|p| watcher.passes(p.item.payload.item())).then_some(DELAY);
    }
    let fluids = tanks(st, pos).unwrap_or_default();
    if fluids.into_iter().any(|(f, _)| f.is_some_and(|f| f.1 > 0 && lets_fluid(wanted, &f.0))) {
        return Some(DELAY);
    }
    let CreateState { storage, belts, item_names, .. } = st;
    let mut target = Target::whole(host, level, storage, Some(belts), item_names, pos)?;
    (0..target.slots())
        .any(|slot| {
            target.stack(slot).is_some_and(|s| watcher.passes(s.payload.item())) && target.take(slot, 1, true) > 0
        })
        .then_some(DELAY)
}

pub fn tick(host: &mut dyn ServerHost, level: LevelRef, st: &mut CreateState, writes: &mut Writes) {
    let (watchers, passed, edits) = {
        let mut r = redstone();
        let r = &mut *r;
        (r.watchers.clone(), std::mem::take(&mut r.passed), std::mem::take(&mut r.edits))
    };
    for (pos, mut watcher) in watchers {
        let Some(text) = block_string(&*host, level, pos).filter(|t| is(t)) else { continue };
        let target = add(pos, looks(&text).vector());
        // An item without a name lets nothing through.
        let filter = watcher.filter.as_ref().map(ItemStack::item);
        let wanted = filter.map(|f| resolve_item_with_state(&*host, st, f).unwrap_or_default());
        let wanted = wanted.as_deref();
        let mut scheduled = false;
        if let Some(left) = &mut watcher.scheduled {
            *left -= 1;
            if *left == 0 {
                (watcher.scheduled, scheduled) = (None, true);
            }
        }
        if let Kind::Threshold(mut threshold) = watcher.kind.clone() {
            // `ThresholdSwitchBlock.tick`
            let mut power = scheduled;
            for edit in edits.iter().filter(|e| e.pos == pos) {
                if host.player(edit.player).and_then(|p| p.may_build(&*host)) != Some(true) {
                    continue;
                }
                (threshold.off, threshold.on, threshold.stacks) = (edit.off, edit.on, edit.stacks);
                power |= std::mem::replace(&mut threshold.inverted, edit.invert) != edit.invert;
            }
            if power {
                threshold.powered = threshold.should_be_powered();
                writes.told.push(pos);
            }
            if watcher.lazy > 0 {
                watcher.lazy -= 1;
            } else if level.block_state(&*host, target).is_some() {
                watcher.lazy = 10;
                let (holds, now, max) = count(host, level, st, target, &watcher, wanted);
                threshold.holds = holds;
                if let Some((shown, changed)) = threshold.read((holds != Holds::Nothing).then_some((now, max))) {
                    writes.states.push((pos, "level", shown.to_string(), changed));
                    if changed && watcher.scheduled.is_none() {
                        watcher.scheduled = Some(2);
                    }
                }
            }
            watcher.kind = Kind::Threshold(threshold);
        } else if let Kind::Smart(mut ticks) = watcher.kind {
            let mut on = prop(&text, "powered") == Some("true");
            let was = on;
            on &= !scheduled;
            if ticks > 0 {
                ticks -= 1;
                if ticks == 0 {
                    watcher.scheduled = Some(1);
                }
            }
            // `onFunnelTransfer`
            let through = passed.iter().any(|(at, item)| *at == target && watcher.passes(*item));
            let sees = seen(host, level, st, target, &watcher, wanted);
            if let Some(stays) = sees.or(through.then_some(4)) {
                (ticks, on) = (stays, true);
                watcher.scheduled = None;
            }
            if on != was {
                writes.states.push((pos, "powered", on.to_string(), true));
                writes.told.push(pos);
            }
            watcher.kind = Kind::Smart(ticks);
        }
        if let Some(there) = redstone().watchers.get_mut(&pos) {
            *there = watcher;
        }
    }
}

pub fn apply_writes(host: &mut dyn ServerHost, level: LevelRef, writes: Writes) {
    for (pos, key, value, all) in writes.states {
        let Some(old) = block_string(&*host, level, pos).filter(|t| is(t)) else { continue };
        let new = with(&old, key, &value);
        let mut flags = BlockUpdateFlags::CLIENTS;
        if all {
            flags = flags | BlockUpdateFlags::NEIGHBORS;
        }
        if new != old
            && let Some(state) = host.block_state_id(&new)
        {
            let _ = level.set_block(host, pos, state, flags);
        }
    }
    for pos in writes.told {
        if let Some(state) = level.block_state(&*host, pos) {
            let _ = level.update_neighbors(host, pos, state, NeighbourUpdate::Neighbours);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_switch_holds_its_signal_between_its_two_numbers() {
        let mut t = Threshold::default();
        assert_eq!(t.read(None), None);
        assert_eq!(t.read(Some((100, 1728))), Some((1, false)));
        assert_eq!(t.read(Some((128, 1728))), Some((1, true)));
        assert_eq!(t.read(Some((65, 1728))), Some((1, false)));
        assert_eq!(t.read(Some((64, 1728))), Some((1, true)));
        assert_eq!(t.read(Some((1728, 1728))), Some((5, true)));
        assert_eq!(t.read(Some((0, 1728))), Some((0, true)));
        assert_eq!(t.read(None), Some((0, true)));
        assert_eq!((t.level, t.max), (-1, -1));
        assert_eq!(t.read(None), None);
    }

    #[test]
    fn filter_slots_are_away_from_the_watched_block() {
        let sides = |s: &str| Dir::ALL.into_iter().filter(|d| slot_on(s, *d).is_some()).collect::<Vec<_>>();
        assert_eq!(sides("create:content_observer[facing=north,powered=false,target=wall]"), [Dir::Up, Dir::South]);
        let all = sides("create:stockpile_switch[facing=north,level=0,target=wall]");
        assert!(all.len() == 3 && all.contains(&Dir::Down) && all.contains(&Dir::Up) && all.contains(&Dir::South));
        let down = sides("create:stockpile_switch[facing=north,level=0,target=floor]");
        assert!(down.len() == 3 && down.contains(&Dir::Up) && down.contains(&Dir::East) && down.contains(&Dir::West));
        let up = sides("create:content_observer[facing=north,powered=false,target=ceiling]");
        assert!(up.len() == 2 && up.contains(&Dir::Down) && up.contains(&Dir::North));
    }

    #[test]
    fn looks_are_sorted_like_the_game_does() {
        assert_eq!(nearest_looks(10.0, 5.0)[0], Dir::South);
        assert_eq!(nearest_looks(10.0, 5.0)[5], Dir::North);
        assert_eq!(nearest_looks(0.0, 80.0)[..2], [Dir::Down, Dir::South]);
        assert_eq!(looks_from(0.0, 80.0, Some(Dir::North))[..2], [Dir::South, Dir::Down]);
        assert_eq!(looks_from(0.0, 80.0, Some(Dir::Up))[..2], [Dir::Down, Dir::South]);
    }
}
