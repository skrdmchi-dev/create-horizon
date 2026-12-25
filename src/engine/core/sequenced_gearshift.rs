// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! `SequencedGearshiftBlockEntity`, `Instruction`, `SequencerInstructions` and
//! `InstructionSpeedModifiers` from Create 6.0.10.

/// `KineticBlockEntity.convertToAngular`: degrees per tick.
pub fn degrees_per_tick(rpm: f32) -> f32 {
    rpm * 3.0 / 10.0
}

/// `KineticBlockEntity.convertToLinear`: blocks per tick.
pub fn blocks_per_tick(rpm: f32) -> f32 {
    rpm / 512.0
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    TurnAngle,
    TurnDistance,
    Delay,
    Await,
    End,
}

impl Kind {
    pub const ALL: [Self; 5] = [Self::TurnAngle, Self::TurnDistance, Self::Delay, Self::Await, Self::End];

    pub fn has_value(self) -> bool {
        self.turns() || self == Self::Delay
    }

    /// `hasSpeedParameter` and `needsPropagation`
    pub fn turns(self) -> bool {
        matches!(self, Self::TurnAngle | Self::TurnDistance)
    }

    pub fn max_value(self) -> i32 {
        match self {
            Self::TurnAngle => 360,
            Self::TurnDistance => 128,
            Self::Delay => 600,
            _ => -1,
        }
    }

    pub fn shift_step(self) -> i32 {
        match self {
            Self::TurnAngle => 45,
            Self::TurnDistance => 5,
            Self::Delay => 20,
            _ => -1,
        }
    }

    pub fn default_value(self) -> i32 {
        match self {
            Self::TurnAngle => 90,
            Self::TurnDistance => 5,
            Self::Delay => 10,
            _ => -1,
        }
    }

    pub fn format(self, value: i32) -> String {
        match self {
            Self::TurnAngle => format!("{value}\u{b0}"),
            Self::TurnDistance => format!("{value}m"),
            Self::Delay if value >= 20 => format!("{}s", value / 20),
            Self::Delay => format!("{value}t"),
            _ => value.to_string(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Modifier {
    ForwardFast,
    Forward,
    Back,
    BackFast,
}

impl Modifier {
    pub const ALL: [Self; 4] = [Self::ForwardFast, Self::Forward, Self::Back, Self::BackFast];

    pub fn factor(self) -> i32 {
        match self {
            Self::ForwardFast => 2,
            Self::Forward => 1,
            Self::Back => -1,
            Self::BackFast => -2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::ForwardFast => ">>",
            Self::Forward => "->",
            Self::Back => "<-",
            Self::BackFast => "<<",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Instruction {
    pub kind: Kind,
    pub modifier: Modifier,
    pub value: i32,
}

impl Instruction {
    pub const END: Self = Self { kind: Kind::End, modifier: Modifier::Forward, value: 1 };

    pub fn new(kind: Kind, modifier: Modifier, value: i32) -> Self {
        Self { kind, modifier, value }
    }

    fn duration(self, progress: f32, rpm: f32) -> i32 {
        let rpm = (rpm * self.modifier.factor() as f32).abs();
        let target = f64::from(self.value as f32 - progress);
        // Always overshoots: what is turned stops by itself.
        let turning = |per_tick: f32| ((target / f64::from(per_tick)).ceil() as i32).wrapping_add(2);
        match self.kind {
            Kind::TurnAngle => turning(degrees_per_tick(rpm)),
            Kind::TurnDistance => turning(blocks_per_tick(rpm)),
            Kind::Delay => target as i32,
            Kind::Await => -1,
            Kind::End => 0,
        }
    }

    fn progress(self, rpm: f32) -> f32 {
        match self.kind {
            Kind::TurnAngle => degrees_per_tick(rpm),
            Kind::TurnDistance => blocks_per_tick(rpm),
            Kind::Delay => 1.0,
            _ => 0.0,
        }
    }

    fn factor(self) -> i32 {
        if self.kind.turns() { self.modifier.factor() } else { 0 }
    }
}

pub const MAX_INSTRUCTIONS: usize = 5;

/// `SequenceContext`: how far whatever is driven may turn or move.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Context {
    pub kind: Kind,
    relative: f64,
}

impl Context {
    fn new(instruction: Instruction, rpm: f64) -> Option<Self> {
        let relative = if rpm == 0.0 { 0.0 } else { f64::from(instruction.value) / rpm };
        instruction.kind.turns().then_some(Self { kind: instruction.kind, relative })
    }

    pub fn parts(self) -> (Kind, f64) {
        (self.kind, self.relative)
    }

    pub fn from_parts(kind: Kind, relative: f64) -> Self {
        Self { kind, relative }
    }

    /// The limit for a block that turns at `rpm`.
    pub fn effective(self, rpm: f32) -> f64 {
        (self.relative * f64::from(rpm)).abs()
    }
}

/// The block entity's fields. Methods that answer `Some` want that number shown as `state`.
#[derive(Clone, Debug, PartialEq)]
pub struct Sequencer {
    pub instructions: Vec<Instruction>,
    pub current: Option<usize>,
    pub duration: i32,
    pub progress: f32,
    pub timer: i32,
    pub powered_before: bool,
    pub context: Option<Context>,
    /// `detachKinetics`: the driven side stands still until the next tick.
    pub detached: bool,
    /// The input speed last tick, without and with overstress.
    pub seen: (f32, f32),
}

impl Default for Sequencer {
    fn default() -> Self {
        Self {
            instructions: Self::default_instructions(),
            current: None,
            duration: -1,
            progress: 0.0,
            timer: 0,
            powered_before: false,
            context: None,
            detached: false,
            seen: (0.0, 0.0),
        }
    }
}

impl Sequencer {
    pub fn default_instructions() -> Vec<Instruction> {
        vec![Instruction::new(Kind::TurnAngle, Modifier::Forward, 90), Instruction::END]
    }

    fn instruction(&self) -> Option<Instruction> {
        self.instructions.get(self.current?).copied()
    }

    /// `getModifier`
    pub fn modifier(&self) -> i32 {
        self.instruction().map_or(0, Instruction::factor)
    }

    /// `run`. `signal` is whether the block is powered right now.
    fn run(&mut self, index: usize, rpm: f32, signal: bool) -> Option<u8> {
        self.progress = 0.0;
        self.timer = 0;
        let next = self.instructions.get(index).copied().filter(|i| i.kind != Kind::End);
        let Some(next) = next else {
            self.current = None;
            self.duration = -1;
            self.context = None;
            return (!signal).then_some(0);
        };
        self.detached = true;
        self.current = Some(index);
        self.duration = next.duration(0.0, rpm);
        self.context = Context::new(next, f64::from(rpm * next.factor() as f32));
        Some(index as u8 + 1)
    }

    pub fn stop(&mut self, signal: bool) -> Option<u8> {
        self.run(usize::MAX, 0.0, signal)
    }

    /// `onRedstoneUpdate`. `shown` is whether the block's `state` was above zero.
    pub fn redstone(&mut self, powered: bool, shown: bool, rpm: f32, effective: f32) -> Option<u8> {
        let mut state = None;
        if powered && !self.powered_before && self.instruction().is_some_and(|i| i.kind == Kind::Await) {
            state = self.run(self.current.map_or(0, |i| i + 1), rpm, powered);
        }
        self.powered_before = powered;
        if self.current.is_some() || powered == shown {
            return state;
        }
        if !powered {
            return Some(0);
        }
        if effective == 0.0 { state } else { self.run(0, rpm, powered) }
    }

    /// `onSpeedChanged`
    pub fn speed_changed(&mut self, before: f32, rpm: f32, effective: f32, signal: bool) -> Option<u8> {
        let instruction = self.instruction()?;
        if before.abs() == rpm.abs() {
            return None;
        }
        if effective == 0.0 {
            return self.stop(signal);
        }
        self.duration = instruction.duration(self.progress, rpm);
        self.timer = 0;
        None
    }

    pub fn tick(&mut self, rpm: f32, signal: bool) -> Option<u8> {
        let instruction = self.instruction()?;
        if self.duration < 0 {
            return None;
        }
        if self.timer < self.duration {
            self.timer += 1;
            self.progress += instruction.progress(rpm);
            return None;
        }
        self.run(self.current.map_or(0, |i| i + 1), rpm, signal)
    }

    /// `ConfigureSequencedGearshiftPacket.applySettings`
    pub fn configure(&mut self, mut instructions: Vec<Instruction>, signal: bool) -> Option<u8> {
        instructions.truncate(MAX_INSTRUCTIONS);
        let state = self.stop(signal);
        self.instructions = instructions;
        state
    }
}

/// The rules of `SequencedGearshiftScreen` for the list of instructions.
pub mod editor {
    use super::{Instruction, Kind, MAX_INSTRUCTIONS, Modifier};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Field {
        Kind,
        Value,
        Speed,
    }

    /// `ScrollInput.mouseScrolled`: the new index or value of a field.
    fn scrolled(old: i32, up: bool, shift: bool, step: i32, shift_step: i32, range: [i32; 2]) -> i32 {
        let mut new = old + if up { step } else { -step };
        if shift {
            new -= new % shift_step;
        }
        new.clamp(range[0], range[1])
    }

    /// Turns the wheel over a field. Answers how far along its range it is now, if it changed.
    pub fn scroll(list: &mut Vec<Instruction>, row: usize, field: Field, up: bool, shift: bool) -> Option<f32> {
        let old = *list.get(row)?;
        // Lists scroll the other way round.
        let choose = |index: usize, len: usize| {
            let step = if shift { 5 } else { 1 };
            scrolled(index as i32, !up, shift, step, 5, [0, len as i32 - 1]) as usize
        };
        match field {
            Field::Kind => {
                let new = choose(old.kind as usize, Kind::ALL.len());
                if new == old.kind as usize {
                    return None;
                }
                list[row].kind = Kind::ALL[new];
                list[row].value = list[row].kind.default_value();
                if list[row].kind == Kind::End {
                    list.truncate(row + 1);
                } else if row + 1 == list.len() && list.len() < MAX_INSTRUCTIONS {
                    list.push(Instruction::END);
                }
                Some(new as f32 / Kind::ALL.len() as f32)
            }
            Field::Value if old.kind.has_value() => {
                let step = match old.kind {
                    Kind::Delay if old.value - i32::from(!up) < 20 => if shift { 20 } else { 1 },
                    Kind::Delay => if shift { 100 } else { 20 },
                    kind => if shift { kind.shift_step() } else { 1 },
                };
                let max = old.kind.max_value();
                let new = scrolled(old.value, up, shift, step, old.kind.shift_step(), [1, max]);
                list[row].value = new;
                (new != old.value).then(|| (new - 1) as f32 / max as f32)
            }
            Field::Speed if old.kind.turns() => {
                let new = choose(old.modifier as usize, Modifier::ALL.len());
                list[row].modifier = Modifier::ALL[new];
                (new != old.modifier as usize).then(|| new as f32 / Modifier::ALL.len() as f32)
            }
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::editor::{Field, scroll};
    use super::*;

    fn sequencer(list: &[(Kind, Modifier, i32)]) -> Sequencer {
        let mut s = Sequencer::default();
        s.instructions = list.iter().map(|&(k, m, v)| Instruction::new(k, m, v)).collect();
        s.instructions.push(Instruction::END);
        s
    }

    /// Ticks until the next state is shown.
    fn until_change(s: &mut Sequencer, rpm: f32, signal: bool) -> (i32, u8) {
        (1..1000).find_map(|n| s.tick(rpm, signal).map(|state| (n, state))).unwrap()
    }

    #[test]
    fn a_pulse_runs_every_instruction_in_turn() {
        let mut s = sequencer(&[
            (Kind::TurnAngle, Modifier::Forward, 90),
            (Kind::Delay, Modifier::Forward, 10),
            (Kind::Await, Modifier::Forward, 1),
            (Kind::TurnAngle, Modifier::BackFast, 90),
        ]);
        assert_eq!(s.redstone(true, false, 30.0, 30.0), Some(1));
        assert_eq!((s.modifier(), s.duration), (1, 12));
        assert_eq!(s.redstone(false, true, 30.0, 30.0), None);
        // 10 ticks for 90 degrees, 2 too many, and the one that moves on.
        assert_eq!(until_change(&mut s, 30.0, false), (13, 2));
        assert_eq!(s.modifier(), 0);
        assert_eq!(until_change(&mut s, 30.0, false), (11, 3));
        for _ in 0..50 {
            assert_eq!(s.tick(30.0, false), None);
        }
        assert_eq!(s.redstone(true, true, 30.0, 30.0), Some(4));
        assert_eq!((s.modifier(), s.duration), (-2, 7));
        assert_eq!(until_change(&mut s, 30.0, false), (8, 0));
        assert_eq!((s.current, s.modifier()), (None, 0));
    }

    #[test]
    fn it_runs_once_for_a_lasting_signal() {
        let mut s = sequencer(&[(Kind::Delay, Modifier::Forward, 3)]);
        assert_eq!(s.redstone(true, false, 16.0, 16.0), Some(1));
        // Done, but still powered: the block goes on showing the last instruction.
        for _ in 0..20 {
            assert_eq!(s.tick(16.0, true), None);
        }
        assert_eq!(s.current, None);
        assert_eq!(s.redstone(true, true, 16.0, 16.0), None);
        assert_eq!(s.redstone(false, true, 16.0, 16.0), Some(0));
        assert_eq!(s.redstone(true, false, 0.0, 0.0), None);
        assert_eq!(s.redstone(true, false, 16.0, 16.0), Some(1));
    }

    #[test]
    fn a_new_speed_keeps_what_was_turned_and_a_stop_ends_it() {
        let mut s = sequencer(&[(Kind::TurnAngle, Modifier::Forward, 90)]);
        s.redstone(true, false, 10.0, 10.0);
        for _ in 0..10 {
            s.tick(10.0, false);
        }
        assert_eq!(s.progress, 30.0);
        assert_eq!(s.speed_changed(10.0, 20.0, 20.0, false), None);
        assert_eq!((s.duration, s.timer), (12, 0));
        // Turning the other way at the same speed changes nothing.
        s.timer = 4;
        assert_eq!(s.speed_changed(20.0, -20.0, -20.0, false), None);
        assert_eq!(s.timer, 4);
        assert_eq!(s.speed_changed(20.0, 0.0, 0.0, false), Some(0));
        assert_eq!(s.current, None);
    }

    #[test]
    fn what_is_driven_is_limited_at_its_own_speed() {
        let mut s = sequencer(&[(Kind::TurnAngle, Modifier::BackFast, 90)]);
        s.redstone(true, false, 32.0, 32.0);
        let context = s.context.unwrap();
        assert_eq!(context.effective(-64.0), 90.0);
        assert_eq!(context.effective(32.0), 45.0);
    }

    #[test]
    fn choosing_instructions_adds_and_removes_rows() {
        let mut list = Sequencer::default_instructions();
        // Down goes on in the list.
        assert!(scroll(&mut list, 1, Field::Kind, true, false).is_some());
        assert_eq!((list[1].kind, list.len()), (Kind::Await, 3));
        assert!(scroll(&mut list, 0, Field::Kind, false, false).is_some());
        assert_eq!((list[0].kind, list[0].value), (Kind::TurnDistance, 5));
        assert!(scroll(&mut list, 0, Field::Kind, true, false).is_some());
        assert_eq!(scroll(&mut list, 0, Field::Kind, true, false), None);
        for _ in 0..4 {
            scroll(&mut list, 0, Field::Kind, false, false);
        }
        assert_eq!((list[0].kind, list.len()), (Kind::End, 1));
    }

    #[test]
    fn values_step_as_the_wheel_turns() {
        let mut list = Sequencer::default_instructions();
        let mut turn = |list: &mut Vec<Instruction>, field, up, shift| {
            scroll(list, 0, field, up, shift);
            (list[0].value, list[0].modifier)
        };
        assert_eq!(turn(&mut list, Field::Value, true, false).0, 91);
        assert_eq!(turn(&mut list, Field::Value, true, true).0, 135);
        assert_eq!(turn(&mut list, Field::Speed, false, false).1, Modifier::Back);
        list[0] = Instruction::new(Kind::Delay, Modifier::Forward, 19);
        assert_eq!(turn(&mut list, Field::Value, true, false).0, 20);
        assert_eq!(turn(&mut list, Field::Value, true, false).0, 40);
        assert_eq!(turn(&mut list, Field::Value, false, false).0, 20);
        assert_eq!(turn(&mut list, Field::Value, false, false).0, 19);
        assert_eq!(turn(&mut list, Field::Speed, false, false).1, Modifier::Forward);
        assert_eq!(Kind::Delay.format(45), "2s");
    }
}
