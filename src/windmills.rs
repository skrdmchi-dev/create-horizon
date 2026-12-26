//! Windmill Bearings and sails: `WindmillBearingBlockEntity`, `MechanicalBearingBlockEntity`,
//! `BearingContraption` and `SailBlock`. The blocks of a turning windmill are out of the world,
//! as in Create, and kept here until it stops.
use std::collections::BTreeMap;
use std::sync::Arc;

use mod_api::*;

use crate::contraptions::{self, Found, Owner, Refusal, corner, facing_of, id_of, sail_of, sound};
use crate::engine::contraption::bearing::{self, Mode, TickAction};
use crate::engine::contraption::clockwork::{self, ClockTime, Clockwork};
use crate::engine::contraption::collider::Place;
use crate::engine::contraption::windmill::{Config, RotationDirection, Windmill};
use crate::engine::contraption::{QuarterTurn, Rotation};
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::engine::sail::{self, FRAME, WHITE, WINDMILL_TAG};
use crate::funnels::{Slot, horizontal_angle};
use crate::tunnels::add;
use crate::{CreateState, belt_hooks::block_string, state};

pub const ID: &str = "create:windmill_bearing";
pub const MECHANICAL: &str = "create:mechanical_bearing";
pub const CLOCKWORK: &str = "create:clockwork_bearing";
/// `ClockworkBearingBlockEntity.ClockHands`: the icons and names.
pub const HANDS: [(&str, &str); 3] = [
    ("hour_first", "Hour hand first"),
    ("minute_first", "Minute hand first"),
    ("hour_first_24", "24-Hour hand first"),
];
/// `IControlContraption.RotationMode`: the icons and names.
pub const MODES: [(&str, &str); 3] = [
    ("rotate_place", "Always Place when Stopped"),
    ("rotate_place_returned", "Only Place near Initial Angle"),
    ("rotate_never_place", "Only Place when Anchor Destroyed"),
];
pub const DIRECTIONS: [&str; 2] = ["clockwise", "counter_clockwise"];
pub const HINT: (&str, &str) = (
    "Update Bearing",
    "_Right-click_ the bearing with an _empty_ _hand_ to _attach_ the structure you just built in \
     front of it.",
);

/// What a Mechanical Bearing has in place of a windmill's generator.
#[derive(Default)]
pub struct Mechanical {
    core: bearing::Bearing,
    mode: Mode,
    /// The speed of the last tick, without and with overstress.
    seen: (f32, f32),
}

/// What a Clockwork Bearing has. The hour hand is the bearing's own structure.
#[derive(Default)]
pub struct Clock {
    core: Clockwork,
    mode: clockwork::Mode,
    /// The speed of the last tick, without and with overstress.
    seen: (f32, f32),
    /// How far the minute hand stands before the hour hand, when there is one.
    pub minute: Option<i32>,
    /// The minute hand's angle before the last tick, and what that tick added.
    turned: (f32, f32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Windmill,
    Mechanical,
    Clockwork,
}

impl Kind {
    pub fn of(id: &str) -> Option<Self> {
        match id {
            ID => Some(Self::Windmill),
            MECHANICAL => Some(Self::Mechanical),
            CLOCKWORK => Some(Self::Clockwork),
            _ => None,
        }
    }

    /// The label of the value box.
    pub fn label(self) -> &'static str {
        match self {
            Self::Windmill => "Rotation Direction",
            Self::Mechanical => "Movement Mode",
            Self::Clockwork => "Clock Hand Arrangement",
        }
    }
}

pub fn is_bearing(id: &str) -> bool {
    Kind::of(id).is_some()
}

pub struct Bearing {
    pub facing: Dir,
    pub mech: Option<Mechanical>,
    pub clock: Option<Clock>,
    pub mill: Windmill,
    pub direction: RotationDirection,
    pub sails: usize,
    /// `AssemblyException`, as the goggles show it.
    pub error: Option<String>,
    /// The angle before the last tick, and what that tick added.
    turned: (f32, f32),
    last_rpm: f32,
}

impl Bearing {
    pub fn new(facing: Dir) -> Self {
        Self {
            facing,
            mech: None,
            clock: None,
            mill: Windmill::default(),
            direction: RotationDirection::default(),
            sails: 0,
            error: None,
            turned: (0.0, 0.0),
            last_rpm: 0.0,
        }
    }

    pub fn mechanical(facing: Dir) -> Self {
        Self { mech: Some(Mechanical::default()), ..Self::new(facing) }
    }

    pub fn of(kind: Kind, facing: Dir) -> Self {
        match kind {
            Kind::Windmill => Self::new(facing),
            Kind::Mechanical => Self::mechanical(facing),
            Kind::Clockwork => Self { clock: Some(Clock::default()), ..Self::new(facing) },
        }
    }

    pub fn kind(&self) -> Kind {
        match (&self.mech, &self.clock) {
            (Some(_), _) => Kind::Mechanical,
            (_, Some(_)) => Kind::Clockwork,
            _ => Kind::Windmill,
        }
    }

    pub fn running(&self) -> bool {
        if let Some(clock) = &self.clock {
            return clock.core.running();
        }
        self.mech.as_ref().map_or(self.mill.running(), |m| m.core.running())
    }

    /// What the value box is set to: the movement mode, or the direction of a windmill.
    pub fn setting(&self) -> i32 {
        if let Some(clock) = &self.clock {
            return clock.mode as i32;
        }
        self.mech.as_ref().map_or(self.direction as i32, |m| m.mode as i32)
    }

    pub fn set_setting(&mut self, index: i32) -> bool {
        if let Some(clock) = &mut self.clock {
            let Some(mode) = clockwork::Mode::from_scroll_value(index) else { return false };
            return std::mem::replace(&mut clock.mode, mode) != mode;
        }
        let Some(mech) = &mut self.mech else { return self.set_direction(index) };
        let mode = match index {
            0 => Mode::Place,
            1 => Mode::PlaceReturned,
            2 => Mode::NeverPlace,
            _ => return false,
        };
        std::mem::replace(&mut mech.mode, mode) != mode
    }

    pub fn seen_speed(&self) -> (f32, f32) {
        let clock = self.clock.as_ref().map(|c| c.seen);
        self.mech.as_ref().map(|m| m.seen).or(clock).unwrap_or_default()
    }

    pub fn saw_speed(&mut self, theoretical: f32, effective: f32) {
        if let Some(mech) = &mut self.mech {
            mech.seen = (theoretical, effective);
        }
        if let Some(clock) = &mut self.clock {
            clock.seen = (theoretical, effective);
        }
    }

    pub fn sequence_left(&self) -> Option<f64> {
        self.mech.as_ref()?.core.sequence_left()
    }

    pub fn resume_sequence(&mut self, left: Option<f64>) {
        if let Some(mech) = &mut self.mech {
            mech.core.resume_sequence(left);
        }
    }

    /// True to put the structure back at once.
    fn toggle(&mut self) -> bool {
        if let Some(clock) = &mut self.clock {
            return clock.core.toggle();
        }
        self.mech.as_mut().map_or_else(|| self.mill.toggle(), |m| m.core.toggle())
    }

    /// `getInterpolatedAngle`
    pub fn angle(&self, partial: f32) -> f32 {
        self.turned.0 + self.turned.1 * partial
    }

    fn set_direction(&mut self, index: i32) -> bool {
        let Some(direction) = RotationDirection::from_scroll_value(index) else { return false };
        let changed = self.direction != direction;
        self.direction = direction;
        if changed && self.mill.running() {
            self.mill.publish_generation(Some(self.sails), Config::default(), direction);
        }
        changed
    }

    /// The angle of the minute hand.
    pub fn minute_angle(&self) -> f32 {
        self.clock.as_ref().map_or(0.0, |c| c.turned.0 + c.turned.1)
    }

    pub fn restore_clock(&mut self, hour: f32, minute: f32, offset: Option<i32>) {
        self.turned = (hour, 0.0);
        if let Some(clock) = &mut self.clock {
            clock.core = Clockwork::restored(true, clockwork::Angles { hour, minute });
            clock.minute = offset;
            clock.turned = (minute, 0.0);
        }
    }

    pub fn restore(&mut self, running: bool, angle: f32) {
        if let Some(mech) = &mut self.mech {
            mech.core = bearing::Bearing::resume(angle);
            self.turned = (angle, 0.0);
            return;
        }
        self.mill = Windmill::restored(running, angle, 0.0, false);
        self.turned = (angle, 0.0);
        if running {
            self.mill.publish_generation(Some(self.sails), Config::default(), self.direction);
        }
    }

    /// Where its structure is anchored.
    fn anchor(&self, pos: Pos) -> Pos {
        add(pos, self.facing.vector())
    }

    pub fn place(&self, pos: Pos) -> Place {
        Place { at: corner(self.anchor(pos)), axis: self.facing.axis(), angle: self.angle(1.0) }
    }

    /// Where the minute hand is anchored: past the hour hand.
    fn minute_anchor(&self, pos: Pos) -> Option<Pos> {
        let offset = self.clock.as_ref()?.minute?;
        Some(add(self.anchor(pos), self.facing.vector().map(|v| v * offset)))
    }

    pub fn minute_place(&self, pos: Pos) -> Option<Place> {
        let at = corner(self.minute_anchor(pos)?);
        Some(Place { at, axis: self.facing.axis(), angle: self.minute_angle() })
    }

    /// Stops the bearing, and says how its blocks land. A windmill and a clock go back to where it was
    /// built, a Mechanical Bearing's structure stays turned to the nearest quarter.
    fn stop(&mut self, pos: Pos, for_movement: bool) -> QuarterTurn {
        let mut turn = QuarterTurn::IDENTITY;
        let anchor = self.anchor(pos);
        if let Some(mech) = &mut self.mech {
            let turned = Rotation::new(anchor, self.facing.axis(), mech.core.angle());
            turn = turned.map_or(turn, Rotation::snapped);
            mech.core.disassembled();
        } else if let Some(clock) = &mut self.clock {
            clock.core.disassembled();
            clock.turned = (0.0, 0.0);
            clock.minute = None;
        } else {
            self.mill.disassembled(for_movement);
        }
        self.turned = (0.0, 0.0);
        self.sails = 0;
        turn
    }

    fn start(&mut self, sails: usize) {
        self.error = None;
        self.sails = sails;
        self.mill.assembled(sails, Config::default(), self.direction);
        self.turned = (0.0, 0.0);
    }

    /// True when it turns the other way from now on.
    fn advance(&mut self, network_rpm: f32, stalled: bool) -> bool {
        let reversed = self.mill.speed_changed(self.last_rpm, network_rpm, stalled);
        self.last_rpm = network_rpm;
        let before = self.mill.angle();
        let rpm = self.mill.last_generated_rpm();
        self.mill.finish_tick(rpm, network_rpm, stalled);
        let step = if self.mill.running() && network_rpm != 0.0 && !stalled { rpm * 0.3 } else { 0.0 };
        self.turned = (before, step);
        reversed
    }

}

// ---------------------------------------------------------------------------------------------
// Which blocks move
// ---------------------------------------------------------------------------------------------

/// `BearingContraption.assemble`: the structure, and how many sails it has.
fn assemble(
    host: &dyn Host,
    level: LevelRef,
    st: &CreateState,
    pos: Pos,
    facing: Dir,
    windmill: bool,
) -> Result<Option<(Found, usize)>, Refusal> {
    let anchor = add(pos, facing.vector());
    let found = contraptions::capture(host, level, st, anchor, &[anchor], |p| p == pos, None)?;
    let sails = found
        .blocks
        .iter()
        .filter(|held| {
            let key = host.block_key(id_of(&held.state));
            key.is_some_and(|k| host.block_in_tag(k, WINDMILL_TAG).unwrap_or(false))
        })
        .count();
    if windmill && let Err(few) = Config::default().check_sails(sails) {
        return Err(Refusal::Error(format!(
            "Attached structure does not include enough sail-like blocks: {}\nA minimum of {} are required",
            few.found, few.required
        )));
    }
    Ok((!found.blocks.is_empty()).then_some((found, sails)))
}

/// `ClockworkContraption.assembleClockworkAt`: the hour hand, and what stands before it with how far.
#[allow(clippy::type_complexity)]
fn assemble_clock(
    host: &dyn Host,
    level: LevelRef,
    st: &CreateState,
    pos: Pos,
    facing: Dir,
) -> Result<Option<(Found, Option<(i32, Found)>)>, Refusal> {
    let front = facing.vector();
    let anchor = add(pos, front);
    let hour = contraptions::capture(host, level, st, anchor, &[anchor], |p| p == pos, None)?;
    if hour.blocks.is_empty() {
        return Ok(None);
    }
    let along = |i: i32| front.map(|v| v * i);
    let end = (0..16).find(|i| !hour.blocks.iter().any(|b| b.at == along(*i))).filter(|i| *i > 0);
    let Some(offset) = end else { return Ok(Some((hour, None))) };
    let at = add(anchor, along(offset));
    let taken = hour.blocks.iter().map(|b| add(anchor, b.at)).collect();
    let mut minute = contraptions::capture_beside(host, level, st, at, |p| p == pos, taken)?;
    minute.follow(&hour);
    Ok(Some((hour, (!minute.blocks.is_empty()).then_some((offset, minute)))))
}

/// Stops the bearing at `pos` and puts its structure back.
fn stop(st: &mut CreateState, pos: Pos, for_movement: bool) {
    let Some(bearing) = st.storage.windmills.get_mut(&pos) else { return };
    let minute = bearing.minute_anchor(pos);
    let turn = bearing.stop(pos, for_movement);
    let anchor = bearing.anchor(pos);
    contraptions::stop(st, Owner::Bearing(pos), anchor, turn);
    if let Some(anchor) = minute {
        contraptions::stop(st, Owner::MinuteHand(pos), anchor, turn);
    }
}

/// `disassembleForMovement`
pub fn stop_for_movement(st: &mut CreateState, mills: Vec<Pos>) {
    for pos in mills {
        stop(st, pos, true);
    }
}

// ---------------------------------------------------------------------------------------------
// The server
// ---------------------------------------------------------------------------------------------

/// Follows the block at `pos`.
pub fn set_state(st: &mut CreateState, pos: Pos, block: Option<(Dir, Kind)>) {
    let old = st.storage.windmills.get(&pos).map(|b| (b.facing, b.kind()));
    if old == block {
        return;
    }
    stop(st, pos, false);
    let mills = &mut st.storage.windmills;
    match (mills.get_mut(&pos), block) {
        (Some(old), Some((facing, kind))) if kind == old.kind() => old.facing = facing,
        (_, Some((facing, kind))) => drop(mills.insert(pos, Bearing::of(kind, facing))),
        (_, None) => drop(mills.remove(&pos)),
    }
}

pub fn tick(host: &dyn Host, level: LevelRef, st: &mut CreateState, writes: &mut contraptions::Writes) {
    let all: Vec<Pos> = st.storage.windmills.keys().copied().collect();
    for pos in all {
        // Out of the map while it moves, so the rest of the level can be asked about.
        let Some(mut bearing) = st.storage.windmills.remove(&pos) else { continue };
        let minute = bearing.minute_anchor(pos);
        let left = tick_one(host, level, st, pos, &mut bearing, writes);
        let anchor = bearing.anchor(pos);
        if let Some(place) = bearing.minute_place(pos)
            && let Some(body) = st.storage.bodies.get_mut(&Owner::MinuteHand(pos)).filter(|b| b.alive())
        {
            body.now = place;
        }
        if let Some(body) = st.storage.bodies.get_mut(&Owner::Bearing(pos)).filter(|b| b.alive()) {
            body.now = bearing.place(pos);
        }
        st.storage.windmills.insert(pos, bearing);
        if let Some(turn) = left {
            contraptions::stop(st, Owner::Bearing(pos), anchor, turn);
            if let Some(anchor) = minute {
                contraptions::stop(st, Owner::MinuteHand(pos), anchor, turn);
            }
        }
    }
}

/// `ClockworkBearingBlockEntity.tick`
fn tick_clock(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    bearing: &mut Bearing,
    writes: &mut contraptions::Writes,
) -> Option<QuarterTurn> {
    let (hour, minute) = (Owner::Bearing(pos), Owner::MinuteHand(pos));
    let facing = bearing.facing;
    let (theoretical, rpm) = st.kinetics.nodes.get(&pos).map_or((0.0, 0.0), |n| (n.theoretical, n.rpm));
    if theoretical != 0.0 {
        st.saves.woke(pos);
    } else if st.saves.is_waking(pos, st.tick_counter) {
        return None;
    }
    let stalled = [hour, minute].map(|o| contraptions::is_stalled(st, o));
    let clock = bearing.clock.as_mut()?;
    if clock.seen != (theoretical, rpm) {
        clock.seen = (theoretical, rpm);
        clock.core.speed_changed();
    }
    let time = ClockTime {
        day_time: level.day_time(host).unwrap_or(0),
        natural_dimension: crate::fixtures::natural(host, level),
        facing,
    };
    let before = clock.core.angles();
    let mut found = Ok(None);
    let action = clock.core.tick(time, clock.mode, theoretical, rpm, stalled, || {
        found = assemble_clock(host, level, st, pos, facing);
        matches!(found, Ok(Some(_)))
    });
    // Drawn a tick behind, from the angles before to the ones now.
    let now = clock.core.angles();
    let step = |from: f32, to: f32| (from, (to - from + 540.0).rem_euclid(360.0) - 180.0);
    bearing.turned = step(before.hour, now.hour);
    clock.turned = step(before.minute, now.minute);
    match found {
        Ok(Some((hour_hand, minute_hand))) => {
            bearing.error = None;
            bearing.turned = (0.0, 0.0);
            clock.turned = (0.0, 0.0);
            clock.minute = minute_hand.as_ref().map(|(offset, _)| *offset);
            crate::advancements::award(st, pos, "clockwork_bearing");
            contraptions::launch(st, hour, hour_hand, bearing.place(pos), None, writes);
            if let (Some((_, hand)), Some(place)) = (minute_hand, bearing.minute_place(pos)) {
                contraptions::launch(st, minute, hand, place, None, writes);
            }
        }
        Ok(None) => {}
        Err(Refusal::Error(error)) => bearing.error = Some(error),
        Err(Refusal::Later(mills)) => {
            stop_for_movement(st, mills);
            clock.core.toggle();
        }
    }
    (action == clockwork::TickAction::Disassemble).then(|| bearing.stop(pos, false))
}

/// How its structure lands, when it stopped.
fn tick_one(
    host: &dyn Host,
    level: LevelRef,
    st: &mut CreateState,
    pos: Pos,
    bearing: &mut Bearing,
    writes: &mut contraptions::Writes,
) -> Option<QuarterTurn> {
    if bearing.clock.is_some() {
        return tick_clock(host, level, st, pos, bearing, writes);
    }
    let owner = Owner::Bearing(pos);
    let start = Place { angle: 0.0, ..bearing.place(pos) };
    let stalled = contraptions::is_stalled(st, owner);
    if let Some(mech) = &mut bearing.mech {
        let node = st.kinetics.nodes.get(&pos);
        let (theoretical, rpm) = node.map_or((0.0, 0.0), |n| (n.theoretical, n.rpm));
        // What is left to turn for a Sequenced Gearshift.
        let context = node.and_then(|n| n.shift.context);
        if theoretical != 0.0 {
            st.saves.woke(pos);
        } else if st.saves.is_waking(pos, st.tick_counter) {
            // The shafts of a loaded world turn a moment later.
            return None;
        }
        if mech.seen != (theoretical, rpm) {
            let angle = context.filter(|c| c.kind == crate::sequenced_gearshift::Kind::TurnAngle);
            if mech.core.speed_changed(mech.seen.1, rpm, stalled, angle.map(|c| c.effective(theoretical))) {
                contraptions::stop_tools(st, owner);
            }
            mech.seen = (theoretical, rpm);
        }
        let before = if mech.core.running() { mech.core.angle() } else { 0.0 };
        let mut found = Ok(None);
        let facing = bearing.facing;
        let action = mech.core.tick(theoretical, rpm, mech.mode, stalled, || {
            found = assemble(host, level, st, pos, facing, false);
            matches!(found, Ok(Some(_)))
        });
        // Drawn a tick behind, from the angle before to the one now.
        let step = (mech.core.angle() - before + 540.0).rem_euclid(360.0) - 180.0;
        bearing.turned = (before, if mech.core.running() { step } else { 0.0 });
        match found {
            Ok(Some((found, sails))) => {
                bearing.error = None;
                bearing.sails = sails;
                contraptions::launch(st, owner, found, start, None, writes);
            }
            Ok(None) => {}
            Err(Refusal::Error(error)) => bearing.error = Some(error),
            Err(Refusal::Later(mills)) => {
                stop_for_movement(st, mills);
                mech.core.toggle();
            }
        }
        return (action == TickAction::Disassemble).then(|| bearing.stop(pos, false));
    }
    if bearing.mill.take_assembly_request() {
        match assemble(host, level, st, pos, bearing.facing, true) {
            Ok(Some((found, sails))) => {
                bearing.start(sails);
                crate::advancements::award(st, pos, "windmill");
                if sails >= 16 * 8 {
                    crate::advancements::award(st, pos, "windmill_maxed");
                }
                contraptions::launch(st, owner, found, start, None, writes);
            }
            Ok(None) => {}
            Err(Refusal::Error(error)) => bearing.error = Some(error),
            Err(Refusal::Later(mills)) => {
                stop_for_movement(st, mills);
                bearing.mill.toggle();
            }
        }
    }
    let kinetics = &mut st.kinetics;
    kinetics.set_windmill_rpm(pos, if bearing.mill.running() { bearing.mill.last_generated_rpm() } else { 0.0 });
    if bearing.advance(kinetics.nodes.get(&pos).map_or(0.0, |n| n.rpm), stalled) {
        contraptions::stop_tools(st, owner);
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Clicks
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Click {
    /// The value box with the direction.
    Direction,
    Toggle,
    PlaceSail,
    /// Shears or a dye, and what the sail turns into.
    Repaint(&'static str),
}

/// `IBearingBlockEntity.getMovementModeSlot`
pub fn slot(facing: Dir, side: Dir) -> Option<Slot> {
    if side.axis() == facing.axis() {
        return None;
    }
    let (out, front) = (side.vector(), facing.vector());
    let vertical = side.axis() == Axis::Y;
    Some(Slot {
        centre: std::array::from_fn(|i| 0.5 + (out[i] as f32 * 7.5 - front[i] as f32 * 2.0) / 16.0),
        y_rot: if vertical { horizontal_angle(facing) } else { horizontal_angle(side) + 180.0 },
        x_rot: match side {
            Dir::Up => 90.0,
            Dir::Down => 270.0,
            _ => 0.0,
        },
    })
}

pub fn classify(
    text: &str,
    pos: Pos,
    held: Option<&str>,
    sneaking: bool,
    face: Dir,
    hit: [f64; 3],
) -> Option<Click> {
    if sneaking {
        return None;
    }
    if is_bearing(id_of(text)) {
        let local = std::array::from_fn(|i| hit[i] - f64::from(pos[i]));
        let on_slot = slot(facing_of(text)?, face).is_some_and(|s| crate::tunnels::hits(s, local));
        if on_slot && held != Some("create:wrench") {
            return Some(Click::Direction);
        }
        return held.is_none().then_some(Click::Toggle);
    }
    let sail = sail_of(text)?;
    match held? {
        FRAME | WHITE => Some(Click::PlaceSail),
        "minecraft:shears" => Some(Click::Repaint(FRAME)),
        _ if sail.material == FRAME => None,
        dye => sail::canvas_for_dye(dye).map(Click::Repaint),
    }
}

/// `BlockState.canBeReplaced`
pub fn is_free(host: &dyn Host, level: LevelRef, pos: Pos) -> bool {
    let state = level.block_state(host, pos);
    state.is_some_and(|s| host.block_states().replaceable(s).unwrap_or(false))
}

/// Where the next sail goes: `SailBlock.PlacementHelper`.
pub fn next_sail(host: &dyn Host, level: LevelRef, text: &str, pos: Pos, hit: [f64; 3]) -> Option<(Pos, Dir)> {
    let sail = sail_of(text)?;
    let free = sail.adjacent(pos, hit).find(|p| is_free(host, level, *p))?;
    Some((free, sail.facing))
}

#[allow(clippy::too_many_arguments)]
pub fn click_server(
    host: &mut dyn ServerHost,
    level: LevelRef,
    pos: Pos,
    text: &str,
    held: Option<&str>,
    hit: [f64; 3],
    player: u128,
    click: Click,
) {
    match click {
        // The client opens the board and sends what was chosen.
        Click::Direction => {}
        Click::Toggle => {
            if let Ok(mut st) = state().lock()
                && st.storage.windmills.get_mut(&pos).is_some_and(Bearing::toggle)
            {
                stop(&mut st, pos, false);
            }
        }
        Click::PlaceSail => {
            let (Some((at, facing)), Some(item)) = (next_sail(&*host, level, text, pos, hit), held) else {
                return;
            };
            if crate::belt_hooks::set_state(host, level, at, &format!("{item}[facing={}]", facing.name())) {
                crate::consume_held_in_survival(host, player, item);
                sound(host, level, at, "minecraft:block.scaffolding.place", 1.0, 0.8);
            }
        }
        Click::Repaint(target) => {
            let Some(sail) = sail_of(text) else { return };
            let changed = sail::repaint(sail, target, pos, hit, |p| {
                block_string(&*host, level, p).and_then(|s| sail_of(&s))
            });
            for p in changed {
                let new = format!("{target}[facing={}]", sail.facing.name());
                crate::belt_hooks::set_state(host, level, p, &new);
            }
            if target == FRAME {
                sound(host, level, pos, "minecraft:entity.sheep.shear", 1.0, 1.0);
            } else {
                let roll = (pos[0] ^ pos[1] ^ pos[2]).rem_euclid(5) as f32 / 5.0;
                sound(host, level, pos, "minecraft:item.dye.use", 1.0, 1.1 - roll * 0.2);
            }
        }
    }
}

/// The bearing whose value box is under the crosshair, and the side it is on.
pub fn aimed_slot(host: &dyn ClientHost) -> Option<(Pos, Dir, Dir)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else {
        return None;
    };
    let text = host.block_state_string(state).filter(|s| is_bearing(id_of(s)))?;
    let pos = [pos.x, pos.y, pos.z];
    let (facing, side) = (facing_of(&text)?, Dir::from_vector(hit.face)?);
    let local = std::array::from_fn(|i| hit.point[i] - f64::from(pos[i]));
    crate::tunnels::hits(slot(facing, side)?, local).then_some((pos, facing, side))
}

// ---------------------------------------------------------------------------------------------
// Parts
// ---------------------------------------------------------------------------------------------

/// `SailBlock.fallOn` and `bounce`, for sails with canvas.
struct SailPart;

impl BlockPart for SailPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::FallOn), Some(HookId::BounceRestitution)]
    }

    fn fall_on(&self, _: &mut dyn LevelRandomHost, event: &mut FallOnEvent<'_>) {
        event.damage = 0.0;
    }

    fn bounce_restitution(&self, _: LevelSide, event: &mut BounceRestitutionEvent<'_>) {
        event.factor = 0.26;
    }
}

pub fn register(registrar: &mut dyn Registrar) {
    let part: Arc<dyn BlockPart> = Arc::new(SailPart);
    for id in sails().filter(|id| *id != FRAME) {
        let key = registrar.block_key(id);
        registrar.attach_block_part(key, "create_sail", Arc::clone(&part));
    }
}

pub fn sails() -> impl Iterator<Item = &'static str> {
    const DYES: [&str; 16] = [
        "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray",
        "cyan", "purple", "blue", "brown", "green", "red", "black",
    ];
    let canvas = DYES.into_iter().filter_map(|d| sail::canvas_for_dye(&format!("minecraft:{d}_dye")));
    std::iter::once(FRAME).chain(canvas)
}

pub type Windmills = BTreeMap<Pos, Bearing>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_windmill_turns_by_its_sails_and_direction() {
        let mut b = Bearing::new(Dir::North);
        assert!(!b.mill.toggle());
        assert!(b.mill.take_assembly_request());
        b.start(24);
        assert_eq!(b.mill.last_generated_rpm(), 3.0);
        b.advance(3.0, false);
        b.advance(3.0, false);
        assert!((b.angle(0.5) - 1.35).abs() < 1e-4);
        // An overstressed network holds it.
        b.advance(0.0, false);
        assert_eq!(b.angle(0.0), b.angle(1.0));
        assert!(b.set_direction(1));
        assert_eq!(b.mill.last_generated_rpm(), -3.0);
        assert!(b.mill.toggle());
        assert_eq!(b.stop([0; 3], false), QuarterTurn::IDENTITY);
        assert!(!b.mill.running());
    }

    #[test]
    fn a_structure_stays_turned_to_the_nearest_quarter() {
        let mut b = Bearing::mechanical(Dir::North);
        b.restore(true, 100.0);
        assert!(b.running() && b.toggle());
        assert_eq!(b.place([5, 5, 5]), Place { at: [5.0, 5.0, 4.0], axis: Axis::Z, angle: 100.0 });
        assert_eq!(b.stop([5, 5, 5], false).parts(), (Axis::Z, 1));
        assert!(!b.running());
        assert!(b.set_setting(2) && !b.set_setting(2) && !b.set_setting(3));
        assert_eq!(b.setting(), 2);
    }

    #[test]
    fn a_clock_stands_its_minute_hand_before_the_other() {
        let mut b = Bearing::of(Kind::Clockwork, Dir::South);
        assert_eq!((b.kind(), b.minute_place([5; 3])), (Kind::Clockwork, None));
        b.restore_clock(-30.0, -90.0, Some(2));
        assert!(b.running() && b.toggle());
        assert_eq!(b.place([5; 3]), Place { at: [5.0, 5.0, 6.0], axis: Axis::Z, angle: -30.0 });
        assert_eq!(b.minute_place([5; 3]), Some(Place { at: [5.0, 5.0, 8.0], axis: Axis::Z, angle: -90.0 }));
        assert!(b.set_setting(2) && !b.set_setting(3));
        // It goes back to where it was built.
        assert_eq!(b.stop([5; 3], false), QuarterTurn::IDENTITY);
        assert!(!b.running() && b.minute_place([5; 3]).is_none());
        assert_eq!(b.setting(), 2);
    }

    #[test]
    fn the_value_box_is_beside_the_front() {
        assert!(slot(Dir::North, Dir::South).is_none());
        let s = slot(Dir::North, Dir::Up).unwrap();
        assert_eq!(s.centre, [0.5, 0.96875, 0.625]);
        let hit = Some(Click::Direction);
        let at = [0.5, 0.97, 0.62];
        assert_eq!(classify("create:windmill_bearing[facing=north]", [0; 3], None, false, Dir::Up, at), hit);
        let front = [0.5, 0.5, 0.0];
        let toggle = classify("create:windmill_bearing[facing=north]", [0; 3], None, false, Dir::North, front);
        assert_eq!(toggle, Some(Click::Toggle));
    }
}
