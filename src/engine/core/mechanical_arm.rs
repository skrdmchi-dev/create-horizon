// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! `ArmBlockEntity`, `ArmAngleTarget` and the rules of `AllArmInteractionPointTypes` from
//! Create 6.0.10.

use crate::kinetics::Pos;
use crate::placement::Direction as Dir;

/// `mechanicalArmRange`
pub const RANGE: i32 = 5;
/// `SmartBlockEntity.lazyTickRate`
const LAZY_TICK_RATE: i32 = 10;

/// `ArmBlockEntity.SelectionMode`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum SelectionMode {
    #[default]
    RoundRobin,
    ForcedRoundRobin,
    PreferFirst,
}

impl SelectionMode {
    pub const ALL: [Self; 3] = [Self::RoundRobin, Self::ForcedRoundRobin, Self::PreferFirst];

    pub fn from_index(i: i32) -> Self {
        Self::ALL[i.clamp(0, 2) as usize]
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::RoundRobin => "Round Robin",
            Self::ForcedRoundRobin => "Forced Round Robin",
            Self::PreferFirst => "Prefer First Target",
        }
    }

    /// Name of the icon files made by `scripts/import_create_assets.py --arm`.
    pub fn icon(self) -> &'static str {
        match self {
            Self::RoundRobin => "round_robin",
            Self::ForcedRoundRobin => "forced_round_robin",
            Self::PreferFirst => "prefer_first",
        }
    }
}

fn prop<'a>(state: &'a str, key: &str) -> Option<&'a str> {
    let (_, props) = state.split_once('[')?;
    props.trim_end_matches(']').split(',').find_map(|p| p.split_once('=').filter(|(k, _)| *k == key)).map(|p| p.1)
}

fn direction(name: &str) -> Option<Dir> {
    Dir::ALL.into_iter().find(|d| d.name() == name)
}

/// The registered `ArmInteractionPointType`s that this mod has blocks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointKind {
    Basin,
    Belt,
    BlazeBurner,
    Chute,
    Crafter,
    CrushingWheels,
    Deployer,
    Depot,
    Funnel,
    Millstone,
    Packager,
    Saw,
    Campfire,
    Composter,
    Jukebox,
    RespawnAnchor,
}

impl PointKind {
    const ALL: [(Self, &'static str); 16] = [
        (Self::Basin, "create:basin"),
        (Self::Belt, "create:belt"),
        (Self::BlazeBurner, "create:blaze_burner"),
        (Self::Chute, "create:chute"),
        (Self::Crafter, "create:crafter"),
        (Self::CrushingWheels, "create:crushing_wheels"),
        (Self::Deployer, "create:deployer"),
        (Self::Depot, "create:depot"),
        (Self::Funnel, "create:funnel"),
        (Self::Millstone, "create:millstone"),
        (Self::Packager, "create:packager"),
        (Self::Saw, "create:saw"),
        (Self::Campfire, "create:campfire"),
        (Self::Composter, "create:composter"),
        (Self::Jukebox, "create:jukebox"),
        (Self::RespawnAnchor, "create:respawn_anchor"),
    ];

    /// The id it is saved under.
    pub fn id(self) -> &'static str {
        Self::ALL.iter().find(|(k, _)| *k == self).map_or("", |k| k.1)
    }

    pub fn from_id(id: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, name)| *name == id).map(|k| k.0)
    }

    /// `canCreatePoint`, as far as the block's own state tells. A belt must also have no tunnel
    /// above it, and a saw must turn.
    pub fn from_state(state: &str) -> Option<Self> {
        Some(match state.split('[').next()? {
            "create:basin" => Self::Basin,
            // `BeltBlock.canTransportObjects`
            "create:belt" if !matches!(prop(state, "slope"), Some("vertical" | "sideways")) => Self::Belt,
            "create:blaze_burner" => Self::BlazeBurner,
            "create:chute" | "create:smart_chute" => Self::Chute,
            "create:mechanical_crafter" => Self::Crafter,
            "create:crushing_wheel_controller" => Self::CrushingWheels,
            "create:deployer" => Self::Deployer,
            "create:depot" => Self::Depot,
            "create:andesite_funnel" | "create:brass_funnel" if prop(state, "extracting") != Some("true") => {
                Self::Funnel
            }
            "create:andesite_belt_funnel" | "create:brass_belt_funnel" if prop(state, "shape") != Some("pushing") => {
                Self::Funnel
            }
            "create:millstone" => Self::Millstone,
            "create:packager" | "create:repackager" => Self::Packager,
            "create:mechanical_saw" if prop(state, "facing") == Some("up") => Self::Saw,
            "minecraft:campfire" | "minecraft:soul_campfire" => Self::Campfire,
            "minecraft:composter" => Self::Composter,
            "minecraft:jukebox" => Self::Jukebox,
            "minecraft:respawn_anchor" => Self::RespawnAnchor,
            _ => return None,
        })
    }

    /// `DepositOnlyArmInteractionPoint`
    pub fn deposit_only(self) -> bool {
        matches!(
            self,
            Self::BlazeBurner | Self::Funnel | Self::Campfire | Self::RespawnAnchor | Self::CrushingWheels
        )
    }

    /// `getInteractionPositionVector`, in the block, and `getInteractionDirection`.
    pub fn reach(self, state: &str) -> ([f64; 3], Dir) {
        let along = |d: Dir, by: f64| d.vector().map(|v| 0.5 + f64::from(v) * by);
        let facing = prop(state, "facing").and_then(direction);
        match self {
            Self::Depot | Self::Belt | Self::Saw => ([0.5, 14.0 / 16.0, 0.5], Dir::Down),
            Self::Chute | Self::Jukebox | Self::RespawnAnchor | Self::CrushingWheels => ([0.5, 1.0, 0.5], Dir::Down),
            Self::Composter => ([0.5, 13.0 / 16.0, 0.5], Dir::Down),
            Self::Packager => ([0.5; 3], Dir::Down),
            Self::Crafter => {
                let d = facing.unwrap_or(Dir::South).opposite();
                (along(d, 0.5), d)
            }
            Self::Deployer => {
                let d = facing.unwrap_or(Dir::Up).opposite();
                (along(d, 0.65), d)
            }
            Self::Funnel => match facing {
                Some(f) => (along(f, -0.15), f.opposite()),
                None => ([0.5; 3], Dir::Up),
            },
            Self::Basin | Self::BlazeBurner | Self::Millstone | Self::Campfire => ([0.5; 3], Dir::Down),
        }
    }
}

/// `ArmInteractionPoint`
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Point {
    pub pos: Pos,
    pub kind: PointKind,
    /// `Mode.TAKE`, otherwise `Mode.DEPOSIT`.
    pub take: bool,
}

impl Point {
    /// A block that was just clicked for the first time.
    pub fn new(pos: Pos, kind: PointKind) -> Self {
        let mut point = Self { pos, kind, take: false };
        point.cycle();
        point
    }

    /// `cycleMode`
    pub fn cycle(&mut self) {
        self.take = !self.take && !self.kind.deposit_only();
    }

    /// `BlockPos.closerThan(pos, getRange())`
    pub fn in_range(&self, arm: Pos) -> bool {
        (0..3).map(|i| (self.pos[i] - arm[i]).pow(2)).sum::<i32>() < RANGE * RANGE
    }
}

/// `ArmAngleTarget`, in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Angles {
    pub base: f32,
    pub lower: f32,
    pub upper: f32,
    pub head: f32,
}

/// `ArmAngleTarget.NO_TARGET`
pub const REST: Angles = Angles { base: 0.0, lower: 135.0, upper: 45.0, head: 0.0 };

fn rotate_x(v: [f64; 3], degrees: f32) -> [f64; 3] {
    let (s, c) = f64::from(degrees).to_radians().sin_cos();
    [v[0], v[1] * c - v[2] * s, v[2] * c + v[1] * s]
}

fn rotate_y(v: [f64; 3], degrees: f32) -> [f64; 3] {
    let (s, c) = f64::from(degrees).to_radians().sin_cos();
    [v[0] * c + v[2] * s, v[1], v[2] * c - v[0] * s]
}

fn finite(v: f32) -> f32 {
    if v.is_nan() { 0.0 } else { v }
}

impl Angles {
    /// `target` is in the world, `claw` where the claw points.
    pub fn new(arm: Pos, target: [f64; 3], claw: Dir, ceiling: bool) -> Self {
        let mut origin = arm.map(|v| f64::from(v) + 0.5);
        origin[1] += if ceiling { -6.0 / 16.0 } else { 6.0 / 16.0 };
        let back = claw.opposite().vector();
        let mut diff: [f64; 3] = std::array::from_fn(|i| target[i] + f64::from(back[i]) * 0.5 - origin[i]);
        let horizontal = diff[0].hypot(diff[2]) as f32;

        let mut base = (diff[0].atan2(diff[2]).to_degrees() as f32) + 180.0;
        if ceiling {
            diff[1] = -diff[1];
            base = 180.0 - base;
        }
        let offset = diff[1].atan2(f64::from(horizontal)).to_degrees() as f32;

        // Lower and upper arm length.
        let (a, b) = (14.0 / 16.0_f32, 15.0 / 16.0_f32);
        let length = (diff[1] as f32).hypot(horizontal).clamp(1.0 / 8.0, a + b);
        let alpha = finite(((-b * b + a * a + length * length) / (2.0 * a * length)).acos().to_degrees() + offset);
        let beta = finite(((-length * length + a * a + b * b) / (2.0 * b * a)).acos().to_degrees());

        let mut head = rotate_x([0.0, f64::from(b), 0.0], beta + 180.0);
        head[1] += f64::from(a);
        head = rotate_y(rotate_x(head, alpha - 90.0), base);
        if ceiling {
            head = rotate_x(head, 180.0);
        }
        let mut to: [f64; 3] = std::array::from_fn(|i| target[i] - head[i] - origin[i]);
        if ceiling {
            to[1] = -to[1];
        }
        let pitch = to[1].atan2(to[0].hypot(to[2])).to_degrees() as f32;
        Self { base, lower: alpha, upper: beta, head: -(alpha + beta + 135.0 - pitch) }
    }
}

/// `AngleHelper.angleLerp`
fn angle_lerp(t: f32, from: f32, to: f32) -> f32 {
    from + (((to - from) % 360.0 + 540.0) % 360.0 - 180.0) * t
}

fn lerp(t: f32, from: f32, to: f32) -> f32 {
    from + (to - from) * t
}

/// The four `LerpedFloat`s and what they move away from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Motion {
    now: Angles,
    before: Angles,
    previous: Angles,
    previous_base: f32,
}

impl Default for Motion {
    fn default() -> Self {
        Self { now: REST, before: REST, previous: REST, previous_base: REST.base }
    }
}

impl Motion {
    /// The client part of `read`: the arm left `point` for something else.
    pub fn leave(&mut self, point: Option<Angles>) {
        self.previous = point.unwrap_or(REST);
        if let Some(p) = point {
            self.previous_base = p.base;
        }
    }

    /// The client part of `tickMovementProgress`.
    pub fn tick(&mut self, progress: f32, target: Option<Angles>) {
        self.before = self.now;
        let base = target.map_or(self.previous_base, |t| t.base);
        self.now.base = angle_lerp(progress, self.previous_base, base);
        // The arm first backs up to its resting position and then goes on.
        let (from, to) = if progress < 0.5 { (self.previous, REST) } else { (REST, target.unwrap_or(REST)) };
        let t = if progress == 1.0 { 1.0 } else { progress % 0.5 * 2.0 };
        self.now.lower = lerp(t, from.lower, to.lower);
        self.now.upper = lerp(t, from.upper, to.upper);
        self.now.head = angle_lerp(t, from.head % 360.0, to.head % 360.0);
    }

    pub fn at(&self, partial: f32) -> Angles {
        Angles {
            base: angle_lerp(partial, self.before.base, self.now.base),
            lower: angle_lerp(partial, self.before.lower, self.now.lower),
            upper: angle_lerp(partial, self.before.upper, self.now.upper),
            head: angle_lerp(partial, self.before.head, self.now.head),
        }
    }
}

/// `ArmRenderer`: how it moves next to a playing jukebox, less the 135 and 90 degrees that
/// drawing takes off the other angles. `ticks` includes the arm's own offset.
pub fn dance(ticks: f32) -> Angles {
    let lower = lerp(((ticks / 4.0).sin() + 1.0) / 2.0, -45.0, 15.0);
    let upper = lerp(((ticks / 8.0).sin() + 1.0) / 4.0, -45.0, 95.0);
    Angles { base: ticks * 10.0 % 360.0, lower: lower + 135.0, upper: upper + 90.0, head: -lower }
}

/// `Color.rainbowColor`
pub fn rainbow(step: i64) -> u32 {
    let step = (step.unsigned_abs() % 1536) as u32;
    let (at, phase) = (step % 256, step / 256);
    let channel = |phase: u32| match phase % 6 {
        0 | 1 => 0,
        2 => at,
        3 | 4 => 255,
        _ => 255 - at,
    };
    0xFF00_0000 | channel(phase + 4) << 16 | channel(phase + 2) << 8 | channel(phase)
}

/// `ArmBlockEntity.Phase`
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    SearchInputs,
    MoveToInput,
    SearchOutputs,
    MoveToOutput,
    Dancing,
}

impl Phase {
    const ALL: [(Self, &'static str); 5] = [
        (Self::SearchInputs, "SEARCH_INPUTS"),
        (Self::MoveToInput, "MOVE_TO_INPUT"),
        (Self::SearchOutputs, "SEARCH_OUTPUTS"),
        (Self::MoveToOutput, "MOVE_TO_OUTPUT"),
        (Self::Dancing, "DANCING"),
    ];

    pub fn name(self) -> &'static str {
        Self::ALL[self as usize].1
    }

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|p| p.1 == name).map(|p| p.0)
    }
}

#[derive(Clone, Debug)]
pub struct Arm<T> {
    pub inputs: Vec<Point>,
    pub outputs: Vec<Point>,
    pub ceiling: bool,
    pub goggles: bool,
    pub mode: SelectionMode,
    pub phase: Phase,
    pub progress: f32,
    /// `chasedPointIndex`
    pub index: Option<usize>,
    pub held: Option<T>,
    /// `redstoneLocked`
    pub powered: bool,
    pub motion: Motion,
    last_input: i32,
    last_output: i32,
    lazy: i32,
}

impl<T> Default for Arm<T> {
    fn default() -> Self {
        Self {
            inputs: Vec::new(),
            outputs: Vec::new(),
            ceiling: false,
            goggles: false,
            mode: SelectionMode::default(),
            phase: Phase::default(),
            progress: 0.0,
            index: None,
            held: None,
            powered: false,
            motion: Motion::default(),
            last_input: -1,
            last_output: -1,
            lazy: 0,
        }
    }
}

/// What the machine around it has to do after `Arm::step`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Turn {
    pub lazy: bool,
    /// The claw reached its target or rest, on this tick or before.
    pub arrived: bool,
    /// On this very tick.
    pub just_arrived: bool,
}

impl<T> Arm<T> {
    /// `ArmPlacementPacket.handle` and `initInteractionPoints`
    pub fn set_points(&mut self, points: &[Point]) {
        (self.inputs, self.outputs) = points.iter().partition(|p| p.take);
    }

    /// `getTargetedInteractionPoint`
    pub fn target(&self) -> Option<Point> {
        let list = match self.phase {
            Phase::MoveToInput => &self.inputs,
            Phase::MoveToOutput => &self.outputs,
            _ => return None,
        };
        list.get(self.index?).copied()
    }

    /// The counting part of `tick`, up to where the claw has arrived.
    pub fn step(&mut self, rpm: f32) -> Turn {
        let lazy = self.lazy <= 0;
        self.lazy = if lazy { LAZY_TICK_RATE } else { self.lazy - 1 };
        let before = self.progress;
        self.progress = (self.progress + rpm.abs().min(256.0) / 1024.0).min(1.0);
        let arrived = self.progress >= 1.0;
        Turn { lazy, arrived, just_arrived: arrived && before < 1.0 }
    }

    /// Back to the start of a movement, towards `index`.
    pub fn go(&mut self, phase: Phase, index: Option<usize>) {
        (self.phase, self.index, self.progress) = (phase, index, 0.0);
    }

    /// `searchForItem`. `has` tells whether an input has something an output takes.
    pub fn search_for_item(&mut self, mut has: impl FnMut(&Point) -> bool) {
        if self.powered {
            return;
        }
        let found = pick(self.mode, self.last_input, self.inputs.len(), |i| has(&self.inputs[i]));
        self.last_input = last(self.mode, self.last_input, found, self.inputs.len());
        if let Some(i) = found {
            self.go(Phase::MoveToInput, Some(i));
        }
    }

    /// `searchForDestination`
    pub fn search_for_destination(&mut self, mut takes: impl FnMut(&Point) -> bool) {
        let found = pick(self.mode, self.last_output, self.outputs.len(), |i| takes(&self.outputs[i]));
        self.last_output = last(self.mode, self.last_output, found, self.outputs.len());
        if let Some(i) = found {
            self.go(Phase::MoveToOutput, Some(i));
        }
    }
}

/// Which of `len` points comes next after `last`.
fn pick(mode: SelectionMode, last: i32, len: usize, mut fits: impl FnMut(usize) -> bool) -> Option<usize> {
    let start = if mode == SelectionMode::PreferFirst { 0 } else { (last + 1) as usize };
    let end = match mode {
        SelectionMode::ForcedRoundRobin => ((last + 2) as usize).min(len),
        _ => len,
    };
    (start..end).find(|i| fits(*i))
}

/// The new last index, after `pick`.
fn last(mode: SelectionMode, last: i32, found: Option<usize>, len: usize) -> i32 {
    let new = match found {
        Some(i) => i as i32,
        None if mode == SelectionMode::RoundRobin => -1,
        None => last,
    };
    if new == len as i32 - 1 { -1 } else { new }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn point(x: i32, take: bool) -> Point {
        Point { pos: [x, 0, 0], kind: PointKind::Depot, take }
    }

    /// Where the claw ends up when drawn, as `ArmRenderer` turns the parts.
    fn claw(angles: Angles, ceiling: bool) -> [f64; 3] {
        // From the head's joint back to the block's middle.
        let mut p = [0.0, 0.0, -15.0 / 16.0];
        p = rotate_x(p, angles.upper - 90.0 - 90.0);
        p[2] -= 14.0 / 16.0;
        p = rotate_x(p, angles.lower - 135.0 + 135.0);
        p[1] += 2.0 / 16.0;
        p = rotate_y(p, angles.base);
        p[1] += 4.0 / 16.0;
        if ceiling { rotate_x(p, 180.0) } else { p }
    }

    #[test]
    fn the_claw_ends_half_a_block_from_its_target() {
        for ceiling in [false, true] {
            let side = if ceiling { -0.5 } else { 0.0 };
            for target in [[1.6, 0.1 + side, 0.0], [0.0, 0.2 + side, 1.5], [-1.1, 0.3 + side, 1.0], [0.5, 0.4 + side, -1.2]] {
                let angles = Angles::new([0; 3], target.map(|v| v + 0.5), Dir::Down, ceiling);
                let at = claw(angles, ceiling);
                for i in 0..3 {
                    let wanted = target[i] + if i == 1 { 0.5 } else { 0.0 };
                    assert!((at[i] - wanted).abs() < 1e-3, "{ceiling} {target:?} ended at {at:?}");
                }
            }
        }
    }

    #[test]
    fn it_backs_up_before_reaching_out_and_ends_on_target() {
        let target = Angles { base: 350.0, lower: 60.0, upper: 100.0, head: -200.0 };
        let mut m = Motion::default();
        m.tick(0.49, Some(target));
        assert_eq!((m.now.lower, m.now.upper), (REST.lower, REST.upper));
        m.tick(1.0, Some(target));
        assert_eq!((m.now.lower, m.now.upper, m.now.base), (60.0, 100.0, -10.0));
        m.leave(Some(target));
        m.tick(0.25, None);
        assert_eq!((m.now.lower, m.now.base), (97.5, 350.0));
    }

    #[test]
    fn round_robin_goes_on_and_forced_waits() {
        use SelectionMode::*;
        let mut arm: Arm<()> = Arm::default();
        arm.set_points(&[point(1, false), point(2, false), point(3, false)]);
        let next = |arm: &mut Arm<()>, full: i32| {
            arm.go(Phase::SearchOutputs, None);
            arm.search_for_destination(|p| p.pos[0] != full);
            arm.target().map(|p| p.pos[0])
        };
        assert_eq!([0; 4].map(|_| next(&mut arm, 0)), [Some(1), Some(2), Some(3), Some(1)]);
        assert_eq!(next(&mut arm, 2), Some(3));
        arm.mode = ForcedRoundRobin;
        assert_eq!(next(&mut arm, 0), Some(1));
        assert_eq!([next(&mut arm, 2), next(&mut arm, 2), next(&mut arm, 0)], [None, None, Some(2)]);
        arm.mode = PreferFirst;
        assert_eq!([next(&mut arm, 0), next(&mut arm, 0), next(&mut arm, 1)], [Some(1), Some(1), Some(2)]);
    }

    #[test]
    fn redstone_stops_it_from_starting() {
        let mut arm: Arm<()> = Arm::default();
        arm.set_points(&[point(1, true)]);
        arm.powered = true;
        arm.search_for_item(|_| true);
        assert_eq!(arm.phase, Phase::SearchInputs);
        arm.powered = false;
        arm.search_for_item(|_| true);
        assert_eq!((arm.phase, arm.index), (Phase::MoveToInput, Some(0)));
    }

    #[test]
    fn speed_sets_how_long_a_movement_takes() {
        let mut arm: Arm<()> = Arm::default();
        let ticks = (1..).find(|_| arm.step(-64.0).just_arrived);
        assert_eq!(ticks, Some(16));
        assert_eq!((arm.step(64.0).arrived, arm.step(64.0).just_arrived), (true, false));
    }

    #[test]
    fn blocks_it_can_reach() {
        let kind = |s| PointKind::from_state(s);
        assert_eq!(kind("create:depot[waterlogged=false]"), Some(PointKind::Depot));
        assert_eq!(kind("create:brass_funnel[extracting=true,facing=up]"), None);
        assert_eq!(kind("create:brass_belt_funnel[facing=north,shape=pushing]"), None);
        assert_eq!(kind("create:brass_belt_funnel[facing=north,shape=pulling]"), Some(PointKind::Funnel));
        assert_eq!(kind("create:mechanical_saw[facing=north]"), None);
        assert_eq!(kind("create:belt[slope=vertical]"), None);
        assert_eq!(kind("minecraft:chest"), None);
        let mut p = Point::new([4, 0, 0], PointKind::Depot);
        assert!(p.take && p.in_range([0; 3]) && !p.in_range([-1, 0, 0]));
        p.cycle();
        assert!(!p.take);
        assert!(!Point::new([0; 3], PointKind::Funnel).take);
        for (k, id) in PointKind::ALL {
            assert_eq!(PointKind::from_id(id), Some(k));
        }
    }

    #[test]
    fn rainbow_runs_through_the_hues() {
        assert_eq!(rainbow(0), 0xFFFF_0000);
        assert_eq!(rainbow(256), 0xFFFF_FF00);
        assert_eq!(rainbow(512), 0xFF00_FF00);
        assert_eq!(rainbow(1024), 0xFF00_00FF);
    }
}
