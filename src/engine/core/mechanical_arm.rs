// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! ArmBlockEntity, ArmInteractionPoint and ArmAngleTarget rules from Create 6.0.10.

use crate::kinetics::Pos;

/// Maximum Euclidean reach from the Mechanical Arm block center (`ArmInteractionPoint.MAX_RANGE`).
pub const MAX_REACH: i32 = 5;

/// Stress impact per RPM (`2.0` SU/RPM).
pub const STRESS_IMPACT: f32 = 2.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointMode {
    Take,
    Deposit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SelectionMode {
    #[default]
    RoundRobin,
    ForcedRoundRobin,
    PreferFirst,
}

impl SelectionMode {
    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Self::ForcedRoundRobin,
            2 => Self::PreferFirst,
            _ => Self::RoundRobin,
        }
    }

    pub fn id(self) -> i32 {
        match self {
            Self::RoundRobin => 0,
            Self::ForcedRoundRobin => 1,
            Self::PreferFirst => 2,
        }
    }

    /// Cycle selection mode on Wrench right-click.
    pub fn next(self) -> Self {
        match self {
            Self::RoundRobin => Self::ForcedRoundRobin,
            Self::ForcedRoundRobin => Self::PreferFirst,
            Self::PreferFirst => Self::RoundRobin,
        }
    }
}

/// Manages right-click target selection while holding a Mechanical Arm item
/// before placement (`ArmInteractionPointHandler` in Create 6.0.10).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PendingSelection {
    pub points: Vec<InteractionPoint>,
}

impl PendingSelection {
    /// Right-click a supported block:
    /// - Not selected -> add as `Take` (or `Deposit` if `Take` is unsupported, e.g. Blaze Burner).
    /// - Selected as `Take` -> flip to `Deposit`.
    /// - Selected as `Deposit` -> remove from selection.
    pub fn toggle(&mut self, pos: Pos, kind: PointKind) -> Option<PointMode> {
        if let Some(idx) = self.points.iter().position(|p| p.pos == pos) {
            match self.points[idx].mode {
                PointMode::Take if kind.allows_deposit() => {
                    self.points[idx].mode = PointMode::Deposit;
                    Some(PointMode::Deposit)
                }
                _ => {
                    self.points.remove(idx);
                    None
                }
            }
        } else {
            let mode = if kind.allows_take() {
                PointMode::Take
            } else {
                PointMode::Deposit
            };
            self.points.push(InteractionPoint { pos, mode, kind });
            Some(mode)
        }
    }

    /// Filter selected points to those within reach of `arm_pos` on placement.
    pub fn split_for_arm(&self, arm_pos: Pos) -> (Vec<InteractionPoint>, Vec<InteractionPoint>) {
        let mut inputs = Vec::new();
        let mut outputs = Vec::new();
        for &pt in &self.points {
            if !in_reach(arm_pos, pt.pos) {
                continue;
            }
            match pt.mode {
                PointMode::Take => inputs.push(pt),
                PointMode::Deposit => outputs.push(pt),
            }
        }
        (inputs, outputs)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointKind {
    Depot,
    Belt,
    Basin,
    Funnel,
    Chute,
    BlazeBurner,
    Deployer,
    Crafter,
    Millstone,
    Saw,
    ItemDrain,
}

impl PointKind {
    pub fn from_block(block_id: &str) -> Option<Self> {
        match block_id {
            "create:depot" => Some(Self::Depot),
            "create:belt" => Some(Self::Belt),
            "create:basin" => Some(Self::Basin),
            "create:andesite_funnel" | "create:brass_funnel" => Some(Self::Funnel),
            "create:chute" | "create:smart_chute" => Some(Self::Chute),
            "create:blaze_burner" | "create:lit_blaze_burner" => Some(Self::BlazeBurner),
            "create:deployer" => Some(Self::Deployer),
            "create:mechanical_crafter" => Some(Self::Crafter),
            "create:millstone" => Some(Self::Millstone),
            "create:mechanical_saw" => Some(Self::Saw),
            "create:item_drain" => Some(Self::ItemDrain),
            _ => None,
        }
    }

    /// Whether this block type supports extracting items (`Take`).
    pub fn allows_take(self) -> bool {
        !matches!(self, Self::BlazeBurner | Self::Crafter)
    }

    /// Whether this block type supports depositing items (`Deposit`).
    pub fn allows_deposit(self) -> bool {
        true
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InteractionPoint {
    pub pos: Pos,
    pub mode: PointMode,
    pub kind: PointKind,
}

/// Check if `target` is within Create's 5-block Euclidean reach of `arm_pos`.
pub fn in_reach(arm_pos: Pos, target: Pos) -> bool {
    if arm_pos == target {
        return false;
    }
    let dx = target[0] - arm_pos[0];
    let dy = target[1] - arm_pos[1];
    let dz = target[2] - arm_pos[2];
    dx * dx + dy * dy + dz * dz <= MAX_REACH * MAX_REACH
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum ArmPhase {
    #[default]
    SearchInputs,
    MoveToInput,
    SearchOutputs,
    MoveToOutput,
    Dancing,
}

impl ArmPhase {
    pub fn from_id(id: i32) -> Self {
        match id {
            1 => Self::MoveToInput,
            2 => Self::SearchOutputs,
            3 => Self::MoveToOutput,
            4 => Self::Dancing,
            _ => Self::SearchInputs,
        }
    }

    pub fn id(self) -> i32 {
        match self {
            Self::SearchInputs => 0,
            Self::MoveToInput => 1,
            Self::SearchOutputs => 2,
            Self::MoveToOutput => 3,
            Self::Dancing => 4,
        }
    }
}

/// Joint angles (in degrees) for rendering the articulated Mechanical Arm.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArmAngles {
    pub base_yaw: f32,
    pub lower_pitch: f32,
    pub upper_pitch: f32,
    pub head_pitch: f32,
}

impl Default for ArmAngles {
    fn default() -> Self {
        Self {
            base_yaw: 0.0,
            lower_pitch: 135.0,
            upper_pitch: 90.0,
            head_pitch: 0.0,
        }
    }
}

impl ArmAngles {
    /// Two-link inverse kinematics solver matching Create's `ArmAngleTarget`.
    pub fn solve(arm_pos: Pos, ceiling: bool, target_pos: Pos) -> Self {
        let dx = (target_pos[0] - arm_pos[0]) as f32;
        let dy = (target_pos[1] - arm_pos[1]) as f32 * if ceiling { -1.0 } else { 1.0 };
        let dz = (target_pos[2] - arm_pos[2]) as f32;

        let base_yaw = dz.atan2(dx).to_degrees() - 90.0;
        let horiz = (dx * dx + dz * dz).sqrt();
        // Arm link lengths from Create's ArmAngleTarget (lower = 14/16, upper = 15/16, scaled to reach).
        let l1 = 3.0_f32;
        let l2 = 3.0_f32;
        let dist = (horiz * horiz + dy * dy).sqrt().clamp(0.25, l1 + l2 - 0.01);

        let cos_elbow = ((l1 * l1 + l2 * l2 - dist * dist) / (2.0 * l1 * l2)).clamp(-1.0, 1.0);
        let elbow = cos_elbow.acos().to_degrees();
        let target_angle = dy.atan2(horiz).to_degrees();
        let cos_shoulder = ((l1 * l1 + dist * dist - l2 * l2) / (2.0 * l1 * dist)).clamp(-1.0, 1.0);
        let shoulder = target_angle + cos_shoulder.acos().to_degrees();

        Self {
            base_yaw,
            lower_pitch: shoulder,
            upper_pitch: elbow,
            head_pitch: -(shoulder + elbow - 180.0),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArmEvent {
    None,
    /// Arm arrived at input point `pos` and should extract an item.
    TakeFrom(Pos),
    /// Arm arrived at output point `pos` and should deposit its held item.
    DepositTo(Pos),
}

#[derive(Clone, Debug, PartialEq)]
pub struct ArmState<T> {
    pub ceiling: bool,
    pub phase: ArmPhase,
    pub selection_mode: SelectionMode,
    pub inputs: Vec<InteractionPoint>,
    pub outputs: Vec<InteractionPoint>,
    pub held_item: Option<T>,
    pub chased_point_index: Option<usize>,
    pub chased_progress: f32,
    pub last_output_index: usize,
    pub last_input_index: usize,
}

impl<T> Default for ArmState<T> {
    fn default() -> Self {
        Self {
            ceiling: false,
            phase: ArmPhase::SearchInputs,
            selection_mode: SelectionMode::RoundRobin,
            inputs: Vec::new(),
            outputs: Vec::new(),
            held_item: None,
            chased_point_index: None,
            chased_progress: 0.0,
            last_output_index: 0,
            last_input_index: 0,
        }
    }
}

impl<T> ArmState<T> {
    /// Progress increment per tick based on rotational speed (`|rpm|`).
    pub fn progress_step(rpm: f32) -> f32 {
        if rpm.abs() < 1e-3 {
            return 0.0;
        }
        (rpm.abs() / 100.0).clamp(0.05, 0.5)
    }

    /// Select the next output index according to `selection_mode` and `can_accept`.
    pub fn select_output(&self, mut can_accept: impl FnMut(Pos) -> bool) -> Option<usize> {
        let len = self.outputs.len();
        if len == 0 {
            return None;
        }
        match self.selection_mode {
            SelectionMode::PreferFirst => (0..len).find(|&i| can_accept(self.outputs[i].pos)),
            SelectionMode::RoundRobin => {
                for offset in 0..len {
                    let idx = (self.last_output_index + offset) % len;
                    if can_accept(self.outputs[idx].pos) {
                        return Some(idx);
                    }
                }
                None
            }
            SelectionMode::ForcedRoundRobin => {
                let idx = self.last_output_index % len;
                can_accept(self.outputs[idx].pos).then_some(idx)
            }
        }
    }

    /// Select the next input index that has an item available (round-robin across inputs).
    pub fn select_input(&self, mut has_item: impl FnMut(Pos) -> bool) -> Option<usize> {
        let len = self.inputs.len();
        if len == 0 {
            return None;
        }
        for offset in 0..len {
            let idx = (self.last_input_index + offset) % len;
            if has_item(self.inputs[idx].pos) {
                return Some(idx);
            }
        }
        None
    }

    /// Advance the arm state machine by one server tick.
    pub fn tick(
        &mut self,
        rpm: f32,
        mut has_input_item: impl FnMut(Pos) -> bool,
        mut can_accept_output: impl FnMut(Pos) -> bool,
    ) -> ArmEvent {
        let step = Self::progress_step(rpm);
        if step <= 0.0 {
            return ArmEvent::None;
        }

        match self.phase {
            ArmPhase::Dancing => ArmEvent::None,
            ArmPhase::SearchInputs => {
                if self.held_item.is_some() {
                    self.phase = ArmPhase::SearchOutputs;
                    return ArmEvent::None;
                }
                if let Some(idx) = self.select_input(&mut has_input_item) {
                    self.chased_point_index = Some(idx);
                    self.chased_progress = 0.0;
                    self.phase = ArmPhase::MoveToInput;
                }
                ArmEvent::None
            }
            ArmPhase::MoveToInput => {
                let Some(idx) = self.chased_point_index.filter(|&i| i < self.inputs.len()) else {
                    self.phase = ArmPhase::SearchInputs;
                    return ArmEvent::None;
                };
                self.chased_progress = (self.chased_progress + step).min(1.0);
                if self.chased_progress >= 1.0 {
                    let pos = self.inputs[idx].pos;
                    self.last_input_index = (idx + 1) % self.inputs.len();
                    self.chased_progress = 0.0;
                    self.chased_point_index = None;
                    self.phase = ArmPhase::SearchOutputs;
                    return ArmEvent::TakeFrom(pos);
                }
                ArmEvent::None
            }
            ArmPhase::SearchOutputs => {
                if self.held_item.is_none() {
                    self.phase = ArmPhase::SearchInputs;
                    return ArmEvent::None;
                }
                if let Some(idx) = self.select_output(&mut can_accept_output) {
                    self.chased_point_index = Some(idx);
                    self.chased_progress = 0.0;
                    self.phase = ArmPhase::MoveToOutput;
                }
                ArmEvent::None
            }
            ArmPhase::MoveToOutput => {
                let Some(idx) = self.chased_point_index.filter(|&i| i < self.outputs.len()) else {
                    self.phase = ArmPhase::SearchOutputs;
                    return ArmEvent::None;
                };
                self.chased_progress = (self.chased_progress + step).min(1.0);
                if self.chased_progress >= 1.0 {
                    let pos = self.outputs[idx].pos;
                    self.last_output_index = (idx + 1) % self.outputs.len();
                    self.chased_progress = 0.0;
                    self.chased_point_index = None;
                    self.phase = ArmPhase::SearchInputs;
                    return ArmEvent::DepositTo(pos);
                }
                ArmEvent::None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pt(pos: Pos, mode: PointMode) -> InteractionPoint {
        InteractionPoint {
            pos,
            mode,
            kind: PointKind::Depot,
        }
    }

    #[test]
    fn reach_check_enforces_five_block_euclidean_radius() {
        assert!(in_reach([0, 0, 0], [5, 0, 0]));
        assert!(in_reach([0, 0, 0], [3, 4, 0]));
        assert!(!in_reach([0, 0, 0], [0, 0, 0]));
        assert!(!in_reach([0, 0, 0], [4, 4, 0]));
    }

    #[test]
    fn round_robin_and_forced_round_robin_routing_match_create() {
        let mut arm: ArmState<String> = ArmState {
            inputs: vec![pt([2, 0, 0], PointMode::Take)],
            outputs: vec![
                pt([-2, 0, 0], PointMode::Deposit),
                pt([0, 0, 2], PointMode::Deposit),
            ],
            selection_mode: SelectionMode::RoundRobin,
            ..Default::default()
        };

        // Tick 1: SearchInputs finds input 0 -> MoveToInput
        assert_eq!(arm.tick(50.0, |_| true, |_| true), ArmEvent::None);
        assert_eq!(arm.phase, ArmPhase::MoveToInput);

        // At 50 RPM, step = 0.5 -> 2 ticks to reach input
        assert_eq!(arm.tick(50.0, |_| true, |_| true), ArmEvent::None);
        assert_eq!(
            arm.tick(50.0, |_| true, |_| true),
            ArmEvent::TakeFrom([2, 0, 0])
        );
        arm.held_item = Some("minecraft:iron_ingot".to_owned());

        // SearchOutputs picks output 0
        assert_eq!(arm.tick(50.0, |_| true, |_| true), ArmEvent::None);
        assert_eq!(arm.phase, ArmPhase::MoveToOutput);
        assert_eq!(arm.tick(50.0, |_| true, |_| true), ArmEvent::None);
        assert_eq!(
            arm.tick(50.0, |_| true, |_| true),
            ArmEvent::DepositTo([-2, 0, 0])
        );
        arm.held_item = None;

        // Next output in RoundRobin should be output 1 ([0, 0, 2])
        assert_eq!(arm.select_output(|_| true), Some(1));

        // ForcedRoundRobin blocks if output 1 is full, while RoundRobin falls back to output 0.
        assert_eq!(arm.select_output(|p| p == [-2, 0, 0]), Some(0));
        arm.selection_mode = SelectionMode::ForcedRoundRobin;
        assert_eq!(arm.select_output(|p| p == [-2, 0, 0]), None);

        // PreferFirst always picks output 0 when available.
        arm.selection_mode = SelectionMode::PreferFirst;
        assert_eq!(arm.select_output(|_| true), Some(0));
    }

    #[test]
    fn inverse_kinematics_produces_finite_angles_for_floor_and_ceiling() {
        let floor = ArmAngles::solve([0, 0, 0], false, [2, 1, 1]);
        let ceil = ArmAngles::solve([0, 5, 0], true, [2, 4, 1]);
        assert!(floor.base_yaw.is_finite());
        assert!(floor.lower_pitch.is_finite());
        assert!(floor.upper_pitch.is_finite());
        assert!(ceil.lower_pitch.is_finite());
    }
}
