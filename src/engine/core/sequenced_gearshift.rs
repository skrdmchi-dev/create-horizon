// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! SequencedGearshiftBlockEntity and SequencerInstructions from Create 6.0.10.

/// Speed multiplier applied by a Sequenced Gearshift instruction (`InstructionSpeedModifiers`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SpeedModifier {
    #[default]
    Forward,
    ForwardFast,
    Backward,
    BackwardFast,
}

impl SpeedModifier {
    pub fn factor(self) -> f32 {
        match self {
            Self::Forward => 1.0,
            Self::ForwardFast => 2.0,
            Self::Backward => -1.0,
            Self::BackwardFast => -2.0,
        }
    }

    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Self::ForwardFast,
            2 => Self::Backward,
            3 => Self::BackwardFast,
            _ => Self::Forward,
        }
    }

    pub fn id(self) -> i32 {
        match self {
            Self::Forward => 0,
            Self::ForwardFast => 1,
            Self::Backward => 2,
            Self::BackwardFast => 3,
        }
    }
}

/// One step in a Sequenced Gearshift's 5-instruction program.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Instruction {
    TurnAngle {
        degrees: u32,
        modifier: SpeedModifier,
    },
    TurnDistance {
        blocks: u32,
        modifier: SpeedModifier,
    },
    Delay {
        ticks: u32,
    },
    AwaitRedstone,
    End,
}

impl Instruction {
    /// Active kinetic speed modifier while executing this instruction (`0.0` when stopped).
    pub fn kinetic_modifier(self) -> f32 {
        match self {
            Self::TurnAngle { modifier, .. } | Self::TurnDistance { modifier, .. } => {
                modifier.factor()
            }
            Self::Delay { .. } | Self::AwaitRedstone | Self::End => 0.0,
        }
    }

    /// Total ticks required to complete this instruction at `input_rpm`.
    /// Returns `None` for indefinite instructions (`AwaitRedstone`, `End`) or zero RPM on motion.
    pub fn duration_ticks(self, input_rpm: f32) -> Option<u32> {
        let speed = (input_rpm * self.kinetic_modifier()).abs();
        match self {
            Self::TurnAngle { degrees, .. } => {
                if speed < 1e-4 {
                    return None;
                }
                // 1 RPM = 6 deg/sec = 0.3 deg/tick.
                let ticks = (degrees as f32 / (speed * 0.3)).ceil() as u32;
                Some(ticks.max(1))
            }
            Self::TurnDistance { blocks, .. } => {
                if speed < 1e-4 {
                    return None;
                }
                // Linear pulley/piston speed = speed / 512 blocks/tick.
                let ticks = ((blocks as f32 * 512.0) / speed).ceil() as u32;
                Some(ticks.max(1))
            }
            Self::Delay { ticks } => Some(ticks.max(1)),
            Self::AwaitRedstone | Self::End => None,
        }
    }
}

/// Maximum number of programmable slots in Create's Sequenced Gearshift (`state = 0..=5`).
pub const MAX_INSTRUCTIONS: usize = 5;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SequencedGearshiftState {
    pub instructions: [Instruction; MAX_INSTRUCTIONS],
    /// Current instruction index (`None` = idle / `state = 0`, `Some(0..5)` = `state = 1..=5`).
    pub current: Option<usize>,
    pub elapsed_ticks: u32,
    pub last_powered: bool,
}

impl Default for SequencedGearshiftState {
    fn default() -> Self {
        Self {
            instructions: [
                Instruction::TurnAngle {
                    degrees: 90,
                    modifier: SpeedModifier::Forward,
                },
                Instruction::End,
                Instruction::End,
                Instruction::End,
                Instruction::End,
            ],
            current: None,
            elapsed_ticks: 0,
            last_powered: false,
        }
    }
}

impl SequencedGearshiftState {
    /// Blockstate `state` property (`0` = idle, `1..=5` = executing instruction 1..5).
    pub fn blockstate_index(&self) -> u8 {
        match self.current {
            Some(idx) if idx < MAX_INSTRUCTIONS => (idx + 1) as u8,
            _ => 0,
        }
    }

    /// Current kinetic ratio applied across the gearshift (`0.0` when idle or waiting).
    pub fn current_modifier(&self) -> f32 {
        match self.current {
            Some(idx) if idx < MAX_INSTRUCTIONS => self.instructions[idx].kinetic_modifier(),
            _ => 0.0,
        }
    }

    /// Advance by one server tick. Returns `true` if `current` or `current_modifier` changed.
    pub fn tick(&mut self, powered: bool, input_rpm: f32) -> bool {
        let rising_edge = powered && !self.last_powered;
        self.last_powered = powered;
        let before_state = self.current;
        let before_mod = self.current_modifier();

        match self.current {
            None => {
                if rising_edge {
                    self.start_at(0);
                }
            }
            Some(idx) if idx < MAX_INSTRUCTIONS => match self.instructions[idx] {
                Instruction::End => {
                    self.current = None;
                    self.elapsed_ticks = 0;
                }
                Instruction::AwaitRedstone => {
                    if rising_edge {
                        self.start_at(idx + 1);
                    }
                }
                instr => {
                    if let Some(target) = instr.duration_ticks(input_rpm) {
                        self.elapsed_ticks = self.elapsed_ticks.saturating_add(1);
                        if self.elapsed_ticks >= target {
                            self.start_at(idx + 1);
                        }
                    }
                }
            },
            Some(_) => {
                self.current = None;
                self.elapsed_ticks = 0;
            }
        }

        self.current != before_state || (self.current_modifier() - before_mod).abs() > 1e-4
    }

    fn start_at(&mut self, idx: usize) {
        self.elapsed_ticks = 0;
        if idx >= MAX_INSTRUCTIONS || matches!(self.instructions[idx], Instruction::End) {
            self.current = None;
        } else {
            self.current = Some(idx);
        }
    }
}

/// Clamp and normalize a Rotational Speed Controller target RPM (`-256..=256`).
pub fn clamp_controller_rpm(rpm: i32) -> f32 {
    rpm.clamp(-256, 256) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequenced_gearshift_runs_turn_delay_await_and_ends() {
        let mut sg = SequencedGearshiftState {
            instructions: [
                Instruction::TurnAngle {
                    degrees: 90,
                    modifier: SpeedModifier::Forward,
                },
                Instruction::Delay { ticks: 2 },
                Instruction::AwaitRedstone,
                Instruction::TurnAngle {
                    degrees: 90,
                    modifier: SpeedModifier::BackwardFast,
                },
                Instruction::End,
            ],
            ..Default::default()
        };

        assert_eq!(sg.blockstate_index(), 0);
        assert_eq!(sg.current_modifier(), 0.0);

        // Rising edge starts instruction 0 (90 deg at 30 RPM => 90 / 9 = 10 ticks).
        assert!(sg.tick(true, 30.0));
        assert_eq!(sg.blockstate_index(), 1);
        assert_eq!(sg.current_modifier(), 1.0);

        for _ in 0..9 {
            sg.tick(true, 30.0);
            assert_eq!(sg.blockstate_index(), 1);
        }
        // 10th tick advances to Delay (index 1, state 2).
        assert!(sg.tick(false, 30.0));
        assert_eq!(sg.blockstate_index(), 2);
        assert_eq!(sg.current_modifier(), 0.0);

        // 2 ticks of Delay -> AwaitRedstone (index 2, state 3).
        sg.tick(false, 30.0);
        assert!(sg.tick(false, 30.0));
        assert_eq!(sg.blockstate_index(), 3);

        // Waits while unpowered, then advances on rising edge to BackwardFast (-2.0).
        assert!(!sg.tick(false, 30.0));
        assert!(sg.tick(true, 30.0));
        assert_eq!(sg.blockstate_index(), 4);
        assert_eq!(sg.current_modifier(), -2.0);

        // 90 deg at 60 RPM (30 * 2) => 5 ticks -> End -> idle (state 0).
        for _ in 0..5 {
            sg.tick(false, 30.0);
        }
        assert_eq!(sg.blockstate_index(), 0);
        assert_eq!(sg.current_modifier(), 0.0);
    }
}
