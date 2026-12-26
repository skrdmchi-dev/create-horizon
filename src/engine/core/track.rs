//! Train tracks: `TrackShape`, `BezierConnection`, `TrackPlacement.tryConnect` and `TrackPaver`
//! from Create 6.0.10, and what they need of Catnip's `VecHelper`.

use std::collections::{HashMap, HashSet};
use std::f64::consts::PI;

pub type Pos = [i32; 3];
pub type Vec3 = [f64; 3];

const UP: Vec3 = [0.0, 1.0, 0.0];
/// `maxTrackPlacementLength`
pub const MAX_LENGTH: i32 = 32;

pub fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

pub fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

pub fn scale(a: Vec3, by: f64) -> Vec3 {
    a.map(|v| v * by)
}

pub fn dot(a: Vec3, b: Vec3) -> f64 {
    (0..3).map(|i| a[i] * b[i]).sum()
}

pub fn length(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub fn normalize(a: Vec3) -> Vec3 {
    let len = length(a);
    if len < 1e-5 { [0.0; 3] } else { scale(a, 1.0 / len) }
}

pub fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub fn lerp(t: f64, a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t)
}

/// `BlockPos.containing`
pub fn block(a: Vec3) -> Pos {
    a.map(|v| v.floor() as i32)
}

pub fn corner(pos: Pos) -> Vec3 {
    pos.map(f64::from)
}

fn offset(pos: Pos, by: Vec3) -> Pos {
    let by = block(by);
    std::array::from_fn(|i| pos[i] + by[i])
}

/// `Mth.equal`
fn equal(a: f64, b: f64) -> bool {
    (a - b).abs() < 1e-5
}

/// `VecHelper.intersect` across `plane`: how far along each of the two lines they meet.
fn intersect(p1: Vec3, p2: Vec3, r: Vec3, s: Vec3, plane: usize) -> Option<[f64; 2]> {
    let flat = |v: Vec3| match plane {
        0 => [v[1], v[2]],
        2 => [v[0], v[1]],
        _ => [v[0], v[2]],
    };
    let (p1, p2, r, s) = (flat(p1), flat(p2), flat(r), flat(s));
    let gap = [p2[0] - p1[0], p2[1] - p1[1]];
    let rcs = r[0] * s[1] - r[1] * s[0];
    if equal(rcs, 0.0) {
        return None;
    }
    Some([s, r].map(|v| gap[0] * (v[1] / rcs) - gap[1] * (v[0] / rcs)))
}

fn bezier(p1: Vec3, p2: Vec3, q1: Vec3, q2: Vec3, t: f64) -> Vec3 {
    let (a, b, c) = (lerp(t, p1, q1), lerp(t, q1, q2), lerp(t, q2, p2));
    lerp(t, lerp(t, a, b), lerp(t, b, c))
}

fn bezier_derivative(p1: Vec3, p2: Vec3, q1: Vec3, q2: Vec3, t: f64) -> Vec3 {
    let from = scale(p1, -3.0 * t * t + 6.0 * t - 3.0);
    let near = scale(q1, 9.0 * t * t - 12.0 * t + 3.0);
    let far = scale(q2, -9.0 * t * t + 6.0 * t);
    add(add(add(from, near), far), scale(p2, 3.0 * t * t))
}

/// `VecHelper.slerp`, which takes the sine of `1 - t` alone and not of the angle left.
fn slerp(t: f64, from: Vec3, to: Vec3) -> Vec3 {
    let theta = dot(from, to).acos();
    scale(add(scale(from, (1.0 - t).sin() * theta), scale(to, (theta * t).sin())), 1.0 / theta.sin())
}

// ---------------------------------------------------------------------------------------------
// Shapes
// ---------------------------------------------------------------------------------------------

/// `TrackShape`, in its order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Shape {
    None,
    Zo,
    Xo,
    Pd,
    Nd,
    An,
    As,
    Ae,
    Aw,
    Tn,
    Ts,
    Te,
    Tw,
    CrO,
    CrD,
    CrPdx,
    CrPdz,
    CrNdx,
    CrNdz,
}

const X: Vec3 = [1.0, 0.0, 0.0];
const Z: Vec3 = [0.0, 0.0, 1.0];
const PD: Vec3 = [1.0, 0.0, 1.0];
const ND: Vec3 = [-1.0, 0.0, 1.0];

impl Shape {
    pub const ALL: [(Self, &'static str); 19] = [
        (Self::None, "none"),
        (Self::Zo, "zo"),
        (Self::Xo, "xo"),
        (Self::Pd, "pd"),
        (Self::Nd, "nd"),
        (Self::An, "an"),
        (Self::As, "as"),
        (Self::Ae, "ae"),
        (Self::Aw, "aw"),
        (Self::Tn, "tn"),
        (Self::Ts, "ts"),
        (Self::Te, "te"),
        (Self::Tw, "tw"),
        (Self::CrO, "cr_o"),
        (Self::CrD, "cr_d"),
        (Self::CrPdx, "cr_pdx"),
        (Self::CrPdz, "cr_pdz"),
        (Self::CrNdx, "cr_ndx"),
        (Self::CrNdz, "cr_ndz"),
    ];

    pub fn from_name(name: &str) -> Option<Self> {
        Self::ALL.iter().find(|(_, n)| *n == name).map(|(s, _)| *s)
    }

    pub fn name(self) -> &'static str {
        Self::ALL.iter().find(|(s, _)| *s == self).map_or("none", |(_, n)| n)
    }

    pub fn axes(self) -> Vec<Vec3> {
        match self {
            Self::None => vec![[0.0; 3]],
            Self::Zo => vec![Z],
            Self::Xo => vec![X],
            Self::Pd => vec![PD],
            Self::Nd => vec![ND],
            Self::An => vec![[0.0, 1.0, -1.0]],
            Self::As => vec![[0.0, 1.0, 1.0]],
            Self::Ae => vec![[1.0, 1.0, 0.0]],
            Self::Aw => vec![[-1.0, 1.0, 0.0]],
            Self::Tn => vec![[0.0, 0.0, -1.0]],
            Self::Ts => vec![Z],
            Self::Te => vec![X],
            Self::Tw => vec![[-1.0, 0.0, 0.0]],
            Self::CrO => vec![Z, X],
            Self::CrD => vec![PD, ND],
            Self::CrPdx => vec![X, PD],
            Self::CrPdz => vec![Z, PD],
            Self::CrNdx => vec![X, ND],
            Self::CrNdz => vec![Z, ND],
        }
    }

    pub fn normal(self) -> Vec3 {
        normalize(match self {
            Self::An => [0.0, 1.0, 1.0],
            Self::As => [0.0, 1.0, -1.0],
            Self::Ae => [-1.0, 1.0, 0.0],
            Self::Aw => [1.0, 1.0, 0.0],
            _ => UP,
        })
    }

    pub fn is_junction(self) -> bool {
        self.axes().len() > 1
    }

    pub fn is_portal(self) -> bool {
        matches!(self, Self::Tn | Self::Ts | Self::Te | Self::Tw)
    }

    /// What is laid on from this one: a track at a portal goes on as a straight one.
    fn laid(self) -> Self {
        match self {
            Self::Te | Self::Tw => Self::Xo,
            Self::Tn | Self::Ts => Self::Zo,
            other => other,
        }
    }

    /// `TrackBlock.overlay`: `placed` across the one that is there.
    pub fn overlay(self, placed: Self) -> Self {
        let both = |a, b| (self, placed) == (a, b) || (self, placed) == (b, a);
        if both(Self::Xo, Self::Zo) {
            Self::CrO
        } else if both(Self::Pd, Self::Nd) {
            Self::CrD
        } else if both(Self::Xo, Self::Pd) {
            Self::CrPdx
        } else if both(Self::Zo, Self::Pd) {
            Self::CrPdz
        } else if both(Self::Xo, Self::Nd) {
            Self::CrNdx
        } else if both(Self::Zo, Self::Nd) {
            Self::CrNdz
        } else {
            self
        }
    }

    /// `getStateForPlacement`. `climbs` tells of a block beside, whether its top bears something and
    /// the underside of the one above it does not.
    pub fn placed(look: Vec3, yaw: f32, climbs: impl Fn(Pos) -> bool) -> Self {
        let mut flat = [look[0], 0.0, look[2]];
        if equal(length(flat), 0.0) {
            let (sin, cos) = f64::from(-yaw).to_radians().sin_cos();
            flat = [sin, 0.0, cos];
        }
        let flat = normalize(flat);
        let (mut best, mut least) = (Self::Zo, f64::MAX);
        for (shape, _) in Self::ALL {
            if shape.is_junction() || shape.is_portal() {
                continue;
            }
            let axis = shape.axes()[0];
            let far = |a: Vec3| dot(sub(a, flat), sub(a, flat));
            let distance = far(axis).min(far(scale(normalize(axis), -1.0)));
            if distance <= least {
                (best, least) = (shape, distance);
            }
        }
        let axis = best.axes()[0];
        if dot(axis, axis) == 1.0 {
            for back in [true, false] {
                if !climbs(block(scale(axis, if back { -1.0 } else { 1.0 }))) {
                    continue;
                }
                best = match (best, back) {
                    (Self::Xo, true) => Self::Aw,
                    (Self::Xo, false) => Self::Ae,
                    (Self::Zo, true) => Self::An,
                    (Self::Zo, false) => Self::As,
                    (other, _) => other,
                };
            }
        }
        best
    }
}

/// `getNearestTrackAxis`, pointing back at who looks.
pub fn towards(shape: Shape, look: Vec3) -> Vec3 {
    let (mut best, mut least) = ([0.0; 3], f64::MAX);
    for axis in shape.axes() {
        for way in [1.0, -1.0] {
            let distance = length(sub(normalize(axis), scale(look, way)));
            if distance <= least {
                (best, least) = (axis, distance);
            }
        }
    }
    let positive = dot(look, normalize([best[0], 0.0, best[2]])) < 0.0;
    scale(best, if positive { -1.0 } else { 1.0 })
}

/// `getCurveStart`
pub fn curve_start(pos: Pos, axis: Vec3) -> Vec3 {
    let rise = if axis[1] != 0.0 { 0.5 } else { 0.0 };
    add(add(corner(pos), [0.5, rise, 0.5]), scale(axis, 0.5))
}

/// `Entity.getLookAngle`
pub fn look(yaw: f32, pitch: f32) -> Vec3 {
    let (yaw, pitch) = (f64::from(-yaw).to_radians(), f64::from(pitch).to_radians());
    [yaw.sin() * pitch.cos(), -pitch.sin(), yaw.cos() * pitch.cos()]
}

// ---------------------------------------------------------------------------------------------
// Curves
// ---------------------------------------------------------------------------------------------

/// `BezierConnection`. Of the pair the two ends hold, one is the primary.
#[derive(Clone, Debug, PartialEq)]
pub struct Curve {
    pub ends: [Pos; 2],
    pub starts: [Vec3; 2],
    pub axes: [Vec3; 2],
    pub normals: [Vec3; 2],
    pub primary: bool,
    pub girder: bool,
}

/// `BezierConnection.Runtime`
pub struct Run {
    pub finish: [Vec3; 2],
    pub length: f64,
    pub segments: usize,
    lut: Vec<f64>,
    pub handle: f64,
    pub radius: f64,
}

pub struct Segment {
    pub at: Vec3,
    pub derivative: Vec3,
    pub face_normal: Vec3,
    pub normal: Vec3,
}

/// Row-major, as model instances take it.
pub type Pose = [f32; 12];

/// The pieces of one curve, from `ends[0]`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pieces {
    pub ties: Vec<Pose>,
    pub left: Vec<Pose>,
    pub right: Vec<Pose>,
    pub beams: Vec<Pose>,
    pub tops: Vec<Pose>,
    pub bottoms: Vec<Pose>,
}

/// `getModelAngles`: pitch, yaw and roll.
fn model_angles(normal: Vec3, diff: Vec3) -> Vec3 {
    let yaw = diff[0].atan2(diff[2]);
    let pitch = diff[0].hypot(diff[2]).atan2(diff[1]) - PI * 0.5;
    let up = [pitch.sin() * yaw.sin(), pitch.cos(), pitch.sin() * yaw.cos()];
    let gap = sub(up, normal);
    let along = dot(up, normal);
    let sign = if along == 0.0 {
        if dot(gap, gap) < 0.5 { -1.0 } else { 1.0 }
    } else {
        along.signum()
    };
    let turned = dot(normalize(cross(diff, normal)), up);
    [pitch, yaw, turned.clamp(-1.0, 1.0).acos() * sign]
}

/// Moved to `at`, turned, and there moved by `by` and stretched along Z.
fn piece(at: Vec3, [pitch, yaw, roll]: Vec3, by: Vec3, stretch: f64) -> Pose {
    let (sx, cx) = pitch.sin_cos();
    let (sy, cy) = yaw.sin_cos();
    let (sz, cz) = roll.sin_cos();
    // Ry * Rx * Rz
    let turn = [
        [cy * cz + sy * sx * sz, sy * sx * cz - cy * sz, sy * cx],
        [cx * sz, cx * cz, -sx],
        [cy * sx * sz - sy * cz, sy * sz + cy * sx * cz, cy * cx],
    ];
    std::array::from_fn(|i| {
        let row = turn[i / 4];
        (match i % 4 {
            3 => at[i / 4] + dot(row, by),
            2 => row[2] * stretch,
            c => row[c],
        }) as f32
    })
}

impl Curve {
    /// As the other end holds it.
    pub fn secondary(&self) -> Self {
        let swap = |[a, b]: [Vec3; 2]| [b, a];
        Self {
            ends: [self.ends[1], self.ends[0]],
            starts: swap(self.starts),
            axes: swap(self.axes),
            normals: swap(self.normals),
            primary: !self.primary,
            girder: self.girder,
        }
    }

    /// `determineHandles`: the length of the handles and the radius.
    fn handles(&self) -> (f64, f64) {
        let ([end1, end2], [axis1, axis2]) = (self.starts, self.axes.map(normalize));
        let (cross1, cross2) = (cross(axis1, UP), cross(axis2, UP));
        let circle = 2.0 * PI;
        let mut angle = (-axis2[2]).atan2(-axis2[0]) - axis1[2].atan2(axis1[0]);
        angle = (angle + circle) % circle;
        if (circle - angle).abs() < angle.abs() {
            angle = circle - angle;
        }
        let apart = length(sub(end2, end1));
        if equal(angle, 0.0) {
            if let Some([t, u]) = intersect(end1, end2, axis1, cross2, 1) {
                let (min, max) = (t.abs().min(u.abs()), t.abs().max(u.abs()));
                if min > 1.2 && max / min > 1.0 && max / min < 3.0 {
                    return (max - min, 0.0);
                }
            }
            return (apart / 3.0, 0.0);
        }
        let factor = 4.0 / 3.0 * (PI / (2.0 * (circle / angle))).tan();
        let Some([_, u]) = intersect(end1, end2, cross1, cross2, 1) else { return (apart / 3.0, 0.0) };
        let handle = u.abs() * factor;
        (if equal(handle, 0.0) { 1.0 } else { handle }, u.abs())
    }

    pub fn run(&self) -> Run {
        let (handle, radius) = self.handles();
        let finish: [Vec3; 2] =
            std::array::from_fn(|i| add(scale(normalize(self.axes[i]), handle), self.starts[i]));
        let at = |t: f64| bezier(self.starts[0], self.starts[1], finish[0], finish[1], t);
        let length_of = |steps: usize| -> f64 {
            (0..steps).map(|i| length(sub(at((i + 1) as f64 / steps as f64), at(i as f64 / steps as f64)))).sum()
        };
        let length_all = length_of(16);
        let segments = (length_all * 2.0) as usize;
        let mut lut = vec![1.0; segments + 1];
        let mut gone = 0.0;
        for i in 1..=segments {
            let t = i as f64 / segments as f64;
            gone += length(sub(at(t), at((i - 1) as f64 / segments as f64))) / length_all;
            lut[i] = t / gone;
        }
        Run { finish, length: length_all, segments, lut, handle, radius }
    }

    fn face_normal(&self, t: f64) -> Vec3 {
        let [a, b] = self.normals;
        if a == b { a } else { slerp(t, a, b) }
    }

    /// At `t`, moved by `by`.
    fn segment(&self, run: &Run, t: f64, by: Vec3) -> Segment {
        let ([a, b], [q1, q2]) = (self.starts, run.finish);
        let derivative = normalize(bezier_derivative(a, b, q1, q2, t));
        let face_normal = self.face_normal(t);
        let normal = normalize(cross(face_normal, derivative));
        Segment { at: add(bezier(a, b, q1, q2, t), by), derivative, face_normal, normal }
    }

    /// `iterator`: from `ends[0]`, on top of the ties.
    pub fn segments(&self, run: &Run) -> Vec<Segment> {
        let by = add(scale(corner(self.ends[0]), -1.0), [0.0, 3.0 / 16.0, 0.0]);
        let t = |i: usize| if i == run.segments { 1.0 } else { i as f64 * run.lut[i] / run.segments as f64 };
        (0..=run.segments).map(|i| self.segment(run, t(i), by)).collect()
    }

    /// Of the preview, where both rails are at even steps of `t`.
    pub fn preview(&self) -> Vec<[Vec3; 2]> {
        let run = self.run();
        let steps = run.segments.max(1);
        let rails = |i: usize| {
            let s = self.segment(&run, i as f64 / steps as f64, [0.0, 0.25, 0.0]);
            // `getNormal`, across the curve again.
            let up = cross(s.derivative, normalize(cross(s.face_normal, s.derivative)));
            let out = scale(cross(up, s.derivative), 15.0 / 16.0);
            [add(s.at, out), sub(s.at, out)]
        };
        (0..=steps).map(rails).collect()
    }

    /// `getTrackItemCost`
    pub fn tracks(&self) -> u32 {
        (self.run().segments as u32).div_ceil(2)
    }

    /// `getGirderItemCost`
    pub fn girders(&self) -> u32 {
        if self.girder { self.tracks() * 2 } else { 0 }
    }

    /// `SegmentAngles` and `GirderAngles`
    pub fn pieces(&self) -> Pieces {
        let run = self.run();
        let segments = self.segments(&run);
        let mut all = Pieces::default();
        let rails = |s: &Segment| {
            let out = scale(s.normal, 0.965);
            [add(s.at, out), sub(s.at, out)]
        };
        for (i, pair) in segments.windows(2).enumerate() {
            let (was, now) = (&pair[0], &pair[1]);
            let index = i + 1;
            let last = index == run.segments;
            let low = -2.0 / 16.0 - 1.0 / 256.0;
            let angles = model_angles(now.normal, sub(now.at, was.at));
            all.ties.push(piece(was.at, angles, [-0.5, low, 0.0], 1.0));
            let (from, to) = (rails(was), rails(now));
            for (side, into) in [&mut all.left, &mut all.right].into_iter().enumerate() {
                let diff = sub(to[side], from[side]);
                let stretch = length(diff) * if last { 2.2 } else { 2.1 };
                into.push(piece(from[side], model_angles(now.normal, diff), [0.0, low, -1.0 / 32.0], stretch));
            }
            if !self.girder {
                continue;
            }
            let beam = |s: &Segment, side: f64, down: f64| {
                let up = cross(s.derivative, s.normal);
                add(add(s.at, scale(s.normal, side)), scale(up, down))
            };
            let odd = if index % 2 == 0 { 1.0 } else { -1.0 };
            let by = [0.0, 2.0 / 16.0 + odd / 2048.0 - 1.0 / 1024.0, -1.0 / 32.0];
            let (top, middle, bottom) = (-8.0 / 16.0, -13.0 / 16.0, -18.0 / 16.0);
            for side in [1.0, -1.0] {
                for (down, into) in [(middle, &mut all.beams), (top, &mut all.tops), (bottom, &mut all.bottoms)] {
                    let from = beam(was, side, down);
                    let diff = sub(beam(now, side, down), from);
                    let stretch = length(diff) * if last { 2.3 } else { 2.2 };
                    into.push(piece(from, model_angles(now.normal, diff), by, stretch));
                }
            }
        }
        all
    }
}

// ---------------------------------------------------------------------------------------------
// Connecting
// ---------------------------------------------------------------------------------------------

/// `ConnectingFrom`: where the track in hand goes on from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct From {
    pub pos: Pos,
    pub axis: Vec3,
    pub normal: Vec3,
    pub end: Vec3,
}

impl From {
    /// `TrackBlockItem.select`
    pub fn select(pos: Pos, shape: Shape, look: Vec3) -> Self {
        let axis = towards(shape, look);
        Self { pos, axis, normal: shape.normal(), end: curve_start(pos, axis) }
    }
}

/// What is there, as far as laying tracks goes.
pub trait Ground {
    /// The track at `pos`.
    fn track(&self, pos: Pos) -> Option<Shape>;
    /// Whether a block can be put there.
    fn free(&self, pos: Pos) -> bool;
    /// Whether a curve already goes from one to the other.
    fn joined(&self, a: Pos, b: Pos) -> bool;
}

/// `PlacementInfo`
#[derive(Clone, Debug)]
pub struct Plan {
    /// The key of a message under `create.track.`.
    pub message: Option<&'static str>,
    pub valid: bool,
    /// How far straight tracks go on from either end.
    pub extent: [i32; 2],
    pub at: [Pos; 2],
    pub ends: [Vec3; 2],
    pub axes: [Vec3; 2],
    pub normals: [Vec3; 2],
    pub shapes: [Shape; 2],
    pub curve: Option<Curve>,
}

impl Plan {
    fn says(mut self, message: &'static str) -> Self {
        self.message = Some(message);
        self
    }

    fn jumbled(mut self, message: &'static str) -> Self {
        self.curve = None;
        self.says(message)
    }

    fn curve(&self, girder: bool) -> Curve {
        let by: [Vec3; 2] = std::array::from_fn(|i| scale(self.axes[i], f64::from(self.extent[i])));
        Curve {
            ends: std::array::from_fn(|i| offset(self.at[i], by[i])),
            starts: std::array::from_fn(|i| add(self.ends[i], by[i])),
            axes: self.axes.map(normalize),
            normals: self.normals,
            primary: true,
            girder,
        }
    }

    /// The blocks tracks are laid on, with their shape and whether each was free.
    pub fn laid(&self, ground: &impl Ground) -> Vec<(Pos, Shape, bool)> {
        let mut all = Vec::new();
        for i in 0..2 {
            for k in 0..self.extent[i] + i32::from(self.curve.is_some()) {
                let pos = offset(self.at[i], scale(self.axes[i], f64::from(k)));
                all.push((pos, self.shapes[i].laid(), ground.free(pos)));
            }
        }
        all
    }

    /// `requiredTracks`
    pub fn tracks(&self, ground: &impl Ground) -> u32 {
        let straight = self.laid(ground).iter().filter(|(.., free)| *free).count() as u32;
        let turn = self.curve.as_ref().filter(|c| !ground.joined(c.ends[0], c.ends[1]));
        straight + turn.map_or(0, Curve::tracks)
    }
}

/// `TrackPlacement.tryConnect`, up to what it costs: from `from` to the track of `shape` at `to`,
/// which may not be there yet.
pub fn connect(
    ground: &impl Ground,
    from: From,
    to: Pos,
    shape: Shape,
    look: Vec3,
    girder: bool,
    widest: bool,
) -> Plan {
    let axis2 = towards(shape, look);
    let mut plan = Plan {
        message: None,
        valid: false,
        extent: [0; 2],
        at: [from.pos, to],
        ends: [from.end, curve_start(to, axis2)],
        axes: [from.axis, axis2],
        normals: [from.normal, shape.normal()],
        shapes: [ground.track(from.pos).unwrap_or(Shape::None), shape],
        curve: None,
    };
    if from.pos == to {
        return plan.says("second_point");
    }
    let far: i32 = (0..3).map(|i| (from.pos[i] - to[i]).pow(2)).sum();
    if far > MAX_LENGTH * MAX_LENGTH {
        return plan.jumbled("too_far");
    }
    if ground.track(from.pos).is_none() {
        return plan.says("original_missing");
    }
    let turn = |plan: &mut Plan, i: usize| {
        plan.axes[i] = scale(plan.axes[i], -1.0);
        plan.ends[i] = curve_start(plan.at[i], plan.axes[i]);
    };
    if dot(plan.axes[0], sub(plan.ends[1], plan.ends[0])) < 0.0 {
        turn(&mut plan, 0);
    }
    let [mut n1, mut n2] = plan.axes.map(normalize);
    let met = intersect(plan.ends[0], plan.ends[1], n1, n2, 1);
    let parallel = met.is_none();
    if met.map_or(dot(n1, n2) > 0.0, |[t, u]| t < 0.0 || u < 0.0) {
        turn(&mut plan, 1);
        [n1, n2] = plan.axes.map(normalize);
    }
    let ([end1, end2], [axis1, axis2]) = (plan.ends, plan.axes);
    let (len1, len2) = (length(axis1), length(axis2));
    let angle = n2[2].atan2(n2[0]) - n1[2].atan2(n1[0]);
    let ascend = end2[1] - end1[1];
    let climb = ascend.abs();
    let mut straight = false;
    let mut dist = 0.0;
    plan.curve = Some(plan.curve(girder));

    // S curve or straight
    if parallel && let Some([t, u]) = intersect(end1, end2, n1, cross(n2, UP), 1) {
        let (along, aside) = (t.abs(), u.abs());
        straight = equal(aside, 0.0);
        if !straight && t < 0.0 {
            return plan.jumbled("perpendicular");
        }
        if straight {
            dist = length(sub(corner(plan.at[0]), corner(plan.at[1])));
            plan.extent[0] = ((dist + 1.0) / len1).round() as i32;
        } else {
            if !equal(ascend, 0.0) || n1[1] != 0.0 {
                return plan.says("ascending_s_curve");
            }
            let needed = if aside <= 1.0 { 3.0 } else { aside * 2.0 };
            if along < needed {
                return plan.says("too_sharp");
            }
            if along > needed && !widest {
                let spare = ((along - needed) / len1) as i32;
                plan.extent = [spare / 2 + spare % 2, spare / 2];
            }
        }
    }

    // Slope
    if plan.normals[0] != plan.normals[1] {
        if !straight {
            return plan.says("slope_turn");
        }
        if equal(dot(plan.normals[0], plan.normals[1]), 0.0) {
            return plan.says("opposing_slopes");
        }
        if (axis1[1] < 0.0 || axis2[1] > 0.0) && ascend > 0.0 {
            return plan.says("leave_slope_ascending");
        }
        if (axis1[1] > 0.0 || axis2[1] < 0.0) && ascend < 0.0 {
            return plan.says("leave_slope_descending");
        }
        straight = false;
        plan.extent = [0; 2];
        let plane = if equal(axis1[0], 0.0) { 0 } else { 2 };
        let Some([t, u]) = intersect(end1, end2, n1, n2, plane) else { return plan.jumbled("too_sharp") };
        let (dist1, dist2) = ((t / len1).abs(), (u / len2).abs());
        if dist1 > dist2 {
            plan.extent[0] = (dist1 - dist2).round() as i32;
        }
        if dist2 > dist1 {
            plan.extent[1] = (dist2 - dist1).round() as i32;
        }
        let size = dist1.min(dist2);
        if t < 0.0 || u < 0.0 {
            return plan.jumbled("too_sharp");
        }
        if size < 2.0 {
            return plan.says("too_sharp");
        }
        if size > 2.0 && !widest {
            plan.extent = plan.extent.map(|e| (f64::from(e) + size - 2.0) as i32);
        }
    }

    // Straight ascend
    if straight && !equal(ascend, 0.0) {
        let reach = plan.extent[0];
        if axis1[1] == 0.0 || !equal(climb + 1.0, dist / len1) {
            if axis1[1] != 0.0 && axis1[1] == -axis2[1] {
                return plan.says("ascending_s_curve");
            }
            plan.extent[0] = 0;
            let least = (if climb < 4.0 { climb * 4.0 } else { climb * 3.0 }).max(6.0) / len1;
            if f64::from(reach) < least {
                return plan.says("too_steep");
            }
            if f64::from(reach) > least && !widest {
                let spare = (f64::from(reach) - least) as i32;
                plan.extent = [spare / 2 + spare % 2, spare / 2];
            }
            straight = false;
        }
    }

    // Turn
    if !parallel {
        let degrees = angle.to_degrees().abs();
        if !(60.0..=300.0).contains(&degrees) {
            return plan.jumbled("turn_90");
        }
        let [t, u] = intersect(end1, end2, n1, n2, 1).unwrap_or([-1.0; 2]);
        let (dist1, dist2) = (t.abs(), u.abs());
        let mut spare = [(dist1 - dist2).max(0.0) / len1, (dist2 - dist1).max(0.0) / len2];
        let size = dist1.min(dist2) - 0.1;
        let ninety = (degrees + 0.25) % 90.0 < 1.0;
        if t < 0.0 || u < 0.0 {
            return plan.jumbled("too_sharp");
        }
        let least = if ninety { 7.0 } else { 3.25 };
        let fit = least + if ninety { (climb - 3.0).max(0.0) * 2.0 } else { (climb - 1.5).max(0.0) * 1.5 };
        if size < least {
            return plan.says("too_sharp");
        }
        if size < fit {
            return plan.says("too_steep");
        }
        if !widest {
            spare = [spare[0] + (size - fit) / len1, spare[1] + (size - fit) / len2];
        }
        // They are floats, which keeps what is a whole number but for rounding one.
        plan.extent = spare.map(|e| (e as f32).floor() as i32);
    }

    plan.curve = (!straight).then(|| plan.curve(girder));
    plan.valid = true;
    plan
}

// ---------------------------------------------------------------------------------------------
// Paving
// ---------------------------------------------------------------------------------------------

/// What tracks are paved with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Paving {
    Block,
    Slab,
    Wall,
    Girder,
}

/// Which way round a paving block lies.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lies {
    Whole,
    Bottom,
    Top,
    /// A girder along X, or along Z.
    Along { x: bool },
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Pavement {
    pub blocks: Vec<(Pos, Lies)>,
    pub items: u32,
}

impl Plan {
    /// `paveTracks`. `free` tells where a paving block can go.
    pub fn pave(&self, with: Paving, free: impl Fn(Pos) -> bool) -> Pavement {
        let mut done = Pavement::default();
        let mut visited = HashSet::new();
        for i in 0..2 {
            let extent = self.extent[i] + i32::from(self.curve.is_some());
            let below = [self.at[i][0], self.at[i][1] - 1, self.at[i][2]];
            pave_straight(&mut done, &mut visited, below, self.axes[i], extent, with, &free);
        }
        if let Some(curve) = &self.curve {
            pave_curve(&mut done, &mut visited, curve, with, &free);
        }
        done
    }
}

fn pave_straight(
    done: &mut Pavement,
    visited: &mut HashSet<Pos>,
    start: Pos,
    way: Vec3,
    extent: i32,
    with: Paving,
    free: &impl Fn(Pos) -> bool,
) {
    let mut cells = Vec::new();
    let start = add(corner(start), [0.5; 3]);
    let aside = cross(way, UP);
    let (near, ahead) = (scale(normalize(aside), 0.45), scale(normalize(way), 0.45));
    for i in 0..extent {
        let at = add(start, scale(way, f64::from(i)));
        cells.extend([add(at, aside), sub(at, aside)]);
        if matches!(with, Paving::Wall | Paving::Girder) {
            continue;
        }
        cells.push(at);
        // Diagonal ones would leave gaps.
        for (there, ahead) in [(i < extent - 1, ahead), (i > 0, scale(ahead, -1.0))] {
            if there {
                cells.extend([add(add(at, near), ahead), add(sub(at, near), ahead)]);
            }
        }
    }
    let lies = if with == Paving::Girder && [X, Z, scale(X, -1.0), scale(Z, -1.0)].contains(&way) {
        Lies::Along { x: way[0] != 0.0 }
    } else {
        Lies::Whole
    };
    for cell in cells.into_iter().map(block) {
        if visited.insert(cell) && free(cell) {
            done.blocks.push((cell, lies));
            done.items += if with == Paving::Slab { 2 } else { 1 };
        }
    }
}

fn pave_curve(
    done: &mut Pavement,
    visited: &mut HashSet<Pos>,
    curve: &Curve,
    with: Paving,
    free: &impl Fn(Pos) -> bool,
) {
    match with {
        Paving::Girder => {
            done.items += curve.tracks() * 2;
            return;
        }
        Paving::Wall => return,
        _ => {}
    }
    let run = curve.run();
    let base = curve.ends[0];
    let by = add(scale(corner(base), -1.0), [0.0, 3.0 / 16.0, 0.0]);
    let mut order = Vec::new();
    let mut levels: HashMap<[i32; 2], f64> = HashMap::new();
    for i in 0..run.segments {
        let count = run.segments as f64;
        let s = curve.segment(&run, i as f64 * run.lut[i] / count + 0.5 / count, by);
        let below = add(s.at, scale(s.face_normal, -1.125));
        let out = scale(s.normal, 0.97);
        for at in [add(below, out), sub(below, out), below] {
            let cell = block(at);
            let key = [cell[0], cell[2]];
            match levels.get_mut(&key) {
                Some(y) => *y = y.min(at[1]),
                None => {
                    levels.insert(key, at[1]);
                    order.push(key);
                }
            }
        }
    }
    for [x, z] in order {
        let y = levels[&[x, z]];
        let half = with == Paving::Slab && y - y.floor() >= 0.5;
        let cell = [base[0] + x, base[1] + y.floor() as i32 + i32::from(half), base[2] + z];
        if !visited.insert(cell) {
            continue;
        }
        if free(cell) {
            done.blocks.push((cell, if half { Lies::Bottom } else { Lies::Whole }));
            done.items += if half { 1 } else { 2 };
        }
        let under = [cell[0], cell[1] - 1, cell[2]];
        if half && visited.insert(under) && free(under) {
            done.blocks.push((under, Lies::Top));
            done.items += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Flat(HashMap<Pos, Shape>);

    impl Ground for Flat {
        fn track(&self, pos: Pos) -> Option<Shape> {
            self.0.get(&pos).copied()
        }
        fn free(&self, pos: Pos) -> bool {
            !self.0.contains_key(&pos)
        }
        fn joined(&self, _: Pos, _: Pos) -> bool {
            false
        }
    }

    const EAST: Vec3 = [1.0, 0.0, 0.0];
    const SOUTH: Vec3 = [0.0, 0.0, 1.0];

    fn from(shape: Shape, look: Vec3) -> (Flat, From) {
        (Flat(HashMap::from([([0; 3], shape)])), From::select([0; 3], shape, look))
    }

    #[test]
    fn tracks_lie_the_way_one_looks() {
        let flat = |_: Pos| false;
        assert_eq!(Shape::placed(look(0.0, 30.0), 0.0, flat), Shape::Zo);
        assert_eq!(Shape::placed(look(-90.0, 30.0), -90.0, flat), Shape::Xo);
        assert_eq!(Shape::placed(look(-45.0, 30.0), -45.0, flat), Shape::Pd);
        assert_eq!(Shape::placed(look(45.0, 30.0), 45.0, flat), Shape::Nd);
        // Straight down.
        assert_eq!(Shape::placed([0.0, -1.0, 0.0], 90.0, flat), Shape::Xo);
        assert_eq!(Shape::placed(EAST, -90.0, |p| p == [1, 0, 0]), Shape::Ae);
        assert_eq!(Shape::placed(SOUTH, 0.0, |p| p == [0, 0, -1]), Shape::An);
    }

    #[test]
    fn crossing_tracks_join() {
        assert_eq!(Shape::Xo.overlay(Shape::Zo), Shape::CrO);
        assert_eq!(Shape::Nd.overlay(Shape::Pd), Shape::CrD);
        assert_eq!(Shape::Zo.overlay(Shape::Nd), Shape::CrNdz);
        assert_eq!(Shape::Zo.overlay(Shape::Zo), Shape::Zo);
        for (shape, name) in Shape::ALL {
            assert_eq!((Shape::from_name(name), shape.name()), (Some(shape), name));
        }
    }

    #[test]
    fn a_straight_line_is_filled() {
        let (ground, from) = from(Shape::Xo, EAST);
        let plan = connect(&ground, from, [9, 0, 0], Shape::Xo, EAST, false, false);
        assert!(plan.valid && plan.curve.is_none(), "{plan:?}");
        assert_eq!((plan.extent, plan.tracks(&ground)), ([10, 0], 9));
        assert_eq!(plan.laid(&ground).last(), Some(&([9, 0, 0], Shape::Xo, true)));
        let far = connect(&ground, from, [33, 0, 0], Shape::Xo, EAST, false, false);
        assert_eq!((far.valid, far.message), (false, Some("too_far")));
    }

    #[test]
    fn a_quarter_turn_needs_room() {
        let (ground, from) = from(Shape::Xo, EAST);
        let tight = connect(&ground, from, [5, 0, 5], Shape::Zo, SOUTH, false, false);
        assert_eq!((tight.valid, tight.message), (false, Some("too_sharp")));
        let plan = connect(&ground, from, [12, 0, 12], Shape::Zo, SOUTH, false, false);
        assert!(plan.valid, "{:?}", plan.message);
        let curve = plan.curve.as_ref().unwrap();
        assert_eq!((plan.extent, curve.ends), ([4, 4], [[4, 0, 0], [12, 0, 8]]));
        let run = curve.run();
        // A quarter circle around (4, 8).
        assert!((run.radius - 7.5).abs() < 1e-9 && (run.length - 7.5 * PI / 2.0).abs() < 0.05, "{}", run.length);
        assert_eq!((run.segments, curve.tracks()), (23, 12));
        assert_eq!(plan.tracks(&ground), 4 + 5 + 12);
        let wide = connect(&ground, from, [12, 0, 12], Shape::Zo, SOUTH, false, true);
        assert_eq!(wide.extent, [0, 0]);
    }

    #[test]
    fn slopes_and_s_bends() {
        let (ground, from) = from(Shape::Xo, EAST);
        let says = |to, shape, look| connect(&ground, from, to, shape, look, false, false).message;
        assert_eq!(says([4, 1, 0], Shape::Xo, EAST), Some("too_steep"));
        assert_eq!(says([8, 1, 0], Shape::Xo, EAST), None);
        assert_eq!(says([3, 0, 4], Shape::Xo, EAST), Some("too_sharp"));
        assert_eq!(says([12, 0, 4], Shape::Xo, EAST), None);
        assert_eq!(says([12, 2, 4], Shape::Xo, EAST), Some("ascending_s_curve"));
        assert_eq!(says([0; 3], Shape::Xo, EAST), Some("second_point"));
    }

    #[test]
    fn the_pieces_follow_each_other() {
        let (ground, from) = from(Shape::Xo, EAST);
        let plan = connect(&ground, from, [12, 0, 12], Shape::Zo, SOUTH, true, false);
        let curve = plan.curve.unwrap();
        let all = curve.pieces();
        assert_eq!((all.ties.len(), all.left.len(), all.right.len()), (23, 23, 23));
        assert_eq!((all.beams.len(), all.tops.len(), all.bottoms.len(), curve.girders()), (46, 46, 46, 24));
        // The first tie lies on the end of the track before it, across the way.
        let tie = all.ties[0];
        let at = |p: Vec3| -> Vec3 {
            std::array::from_fn(|r| (0..3).map(|c| f64::from(tie[r * 4 + c]) * p[c]).sum::<f64>() + f64::from(tie[r * 4 + 3]))
        };
        let middle = at([0.5, 0.0, 0.0]);
        assert!((middle[0] - 1.0).abs() < 1e-6 && (middle[2] - 0.5).abs() < 1e-6, "{middle:?}");
        let up = sub(at([0.5, 1.0, 0.0]), middle);
        assert!(up[1] > 0.999, "{up:?}");
        let ahead = sub(at([0.5, 0.0, 1.0]), middle);
        assert!(ahead[0] > 0.99 && ahead[2] > 0.0, "{ahead:?}");
        assert_eq!(curve.secondary().secondary(), curve);
    }

    #[test]
    fn paving_is_three_wide() {
        let (ground, from) = from(Shape::Xo, EAST);
        let plan = connect(&ground, from, [9, 0, 0], Shape::Xo, EAST, false, false);
        let plain = plan.pave(Paving::Block, |_| true);
        assert_eq!((plain.items, plain.blocks.len()), (30, 30));
        assert!(plain.blocks.iter().all(|(p, _)| p[1] == -1 && (-1..=1).contains(&p[2])));
        assert_eq!(plan.pave(Paving::Slab, |_| true).items, 60);
        let girders = plan.pave(Paving::Girder, |_| true);
        assert_eq!((girders.items, girders.blocks[0].1), (20, Lies::Along { x: true }));
        assert_eq!(plan.pave(Paving::Block, |_| false).items, 0);
    }
}
