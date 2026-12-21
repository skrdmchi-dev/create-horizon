// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! Display Board, Nixie Tube, and Elevator Pulley logic from Create 6.0.10.

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DisplayBoardState {
    pub width: usize,
    pub height: usize,
    pub lines: Vec<String>,
}

impl DisplayBoardState {
    pub fn new(width: usize, height: usize) -> Self {
        let w = width.clamp(1, 32);
        let h = height.clamp(1, 16);
        Self {
            width: w,
            height: h,
            lines: vec![String::new(); h * 2],
        }
    }

    pub fn set_line(&mut self, row: usize, text: impl Into<String>) {
        if row < self.lines.len() {
            let max_chars = self.width * 16;
            let s: String = text.into().chars().take(max_chars).collect();
            self.lines[row] = s;
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NixieTubeState {
    pub signal: u8,
    pub custom_text: Option<String>,
}

impl NixieTubeState {
    /// Two-character string displayed on a single Nixie Tube block.
    pub fn displayed(&self) -> String {
        if let Some(ref text) = self.custom_text {
            return text.chars().take(2).collect();
        }
        format!("{:02}", self.signal.min(15))
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct ElevatorFloor {
    pub y: i32,
    pub name: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct ElevatorState {
    pub floors: Vec<ElevatorFloor>,
    pub current_y: f32,
    pub target_floor: Option<usize>,
}

impl ElevatorState {
    pub fn call_floor(&mut self, index: usize) -> bool {
        if index < self.floors.len() {
            self.target_floor = Some(index);
            true
        } else {
            false
        }
    }

    /// Move toward `target_floor` at `speed_blocks_per_tick`. Returns `true` upon arrival.
    pub fn tick(&mut self, speed_blocks_per_tick: f32) -> bool {
        let Some(idx) = self.target_floor else {
            return false;
        };
        let Some(floor) = self.floors.get(idx) else {
            self.target_floor = None;
            return false;
        };
        let target = floor.y as f32;
        let step = speed_blocks_per_tick.abs().max(0.05);
        let diff = target - self.current_y;
        if diff.abs() <= step {
            self.current_y = target;
            self.target_floor = None;
            true
        } else {
            self.current_y += diff.signum() * step;
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_board_and_nixie_tube_format_output() {
        let mut board = DisplayBoardState::new(2, 2);
        board.set_line(0, "Stress: 2048 SU");
        assert_eq!(board.lines.len(), 4);
        assert_eq!(board.lines[0], "Stress: 2048 SU");

        let mut tube = NixieTubeState {
            signal: 7,
            custom_text: None,
        };
        assert_eq!(tube.displayed(), "07");
        tube.custom_text = Some("OK!".to_owned());
        assert_eq!(tube.displayed(), "OK");
    }

    #[test]
    fn elevator_moves_between_floors_and_arrives() {
        let mut elev = ElevatorState {
            floors: vec![
                ElevatorFloor {
                    y: 64,
                    name: "Lobby".to_owned(),
                },
                ElevatorFloor {
                    y: 74,
                    name: "Roof".to_owned(),
                },
            ],
            current_y: 64.0,
            target_floor: None,
        };
        assert!(elev.call_floor(1));
        let mut arrived = false;
        for _ in 0..50 {
            if elev.tick(0.5) {
                arrived = true;
                break;
            }
        }
        assert!(arrived);
        assert_eq!(elev.current_y, 74.0);
    }
}
