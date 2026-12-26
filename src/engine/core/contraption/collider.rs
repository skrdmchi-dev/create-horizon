// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! `ContinuousOBBCollider` and the arithmetic of `ContraptionCollider.collideEntities`: how an
//! entity is pushed, carried and stopped by blocks that move. The host reads the entity, moves it
//! against the world and writes its velocity back.
use crate::kinetics::Axis;

type Vec3 = [f64; 3];

const ZERO: Vec3 = [0.0; 3];

fn add(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] + b[i])
}

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn scale(a: Vec3, by: f64) -> Vec3 {
    a.map(|v| v * by)
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn length(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

fn normalize(a: Vec3) -> Vec3 {
    let length = length(a);
    if length < 1.0e-5 { ZERO } else { scale(a, 1.0 / length) }
}

/// `Math.signum`, which is zero for zero.
fn signum(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v.signum() }
}

/// A box between two corners.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

impl Bounds {
    pub fn new(min: Vec3, max: Vec3) -> Self {
        Self { min, max }
    }

    pub fn moved(self, by: Vec3) -> Self {
        Self { min: add(self.min, by), max: add(self.max, by) }
    }

    pub fn grown(self, by: f64) -> Self {
        Self { min: self.min.map(|v| v - by), max: self.max.map(|v| v + by) }
    }

    pub fn joined(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].min(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].max(other.max[i])),
        }
    }

    pub fn intersects(self, other: Self) -> bool {
        (0..3).all(|i| self.min[i] < other.max[i] && self.max[i] > other.min[i])
    }

    pub fn centre(self) -> Vec3 {
        scale(add(self.min, self.max), 0.5)
    }

    fn extents(self) -> Vec3 {
        scale(sub(self.max, self.min), 0.5)
    }
}

/// Where a structure is: the lower corner of its anchor, turned about the middle of that block.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place {
    pub at: Vec3,
    pub axis: Axis,
    pub angle: f32,
}

impl Default for Place {
    fn default() -> Self {
        Self { at: ZERO, axis: Axis::Y, angle: 0.0 }
    }
}

impl Place {
    pub fn still(at: Vec3) -> Self {
        Self { at, ..Self::default() }
    }

    fn sin_cos(self) -> (f64, f64) {
        f64::from(self.angle).to_radians().sin_cos()
    }

    fn turn(self, [x, y, z]: Vec3, (sin, cos): (f64, f64)) -> Vec3 {
        match self.axis {
            Axis::X => [x, y * cos - z * sin, y * sin + z * cos],
            Axis::Y => [x * cos + z * sin, y, z * cos - x * sin],
            Axis::Z => [x * cos - y * sin, x * sin + y * cos, z],
        }
    }

    pub fn rotate(self, v: Vec3) -> Vec3 {
        self.turn(v, self.sin_cos())
    }

    pub fn unrotate(self, v: Vec3) -> Vec3 {
        let (sin, cos) = self.sin_cos();
        self.turn(v, (-sin, cos))
    }

    pub fn to_world(self, local: Vec3) -> Vec3 {
        add(add(self.rotate(local.map(|v| v - 0.5)), [0.5; 3]), self.at)
    }

    pub fn to_local(self, world: Vec3) -> Vec3 {
        add(self.unrotate(sub(sub(world, self.at), [0.5; 3])), [0.5; 3])
    }

    /// Between `self` and `next`, the short way round.
    pub fn towards(self, next: Self, partial: f32) -> Self {
        let turn = (next.angle - self.angle + 180.0).rem_euclid(360.0) - 180.0;
        Self {
            at: std::array::from_fn(|i| self.at[i] + (next.at[i] - self.at[i]) * f64::from(partial)),
            axis: next.axis,
            angle: self.angle + turn * partial,
        }
    }

    /// `getContactPointMotion`: how far what is at `point` was carried since `before`.
    pub fn carried(self, before: Self, point: Vec3) -> Vec3 {
        sub(self.to_world(before.to_local(point)), point)
    }

    /// `ContraptionRotationState.hasVerticalRotation`
    fn upends(self) -> bool {
        self.axis != Axis::Y && self.angle != 0.0
    }
}

/// `ContinuousOBBCollider.CollisionResponse`, in the structure's own frame.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Hit {
    surface: bool,
    response: Vec3,
    normal: Vec3,
    location: Vec3,
    time: f64,
}

/// `ContinuousSeparationManifold`
struct Manifold {
    entry: Option<f64>,
    exit: f64,
    discrete: bool,
    location: Vec3,
    step_axis: Vec3,
    step: f64,
    normal_axis: Vec3,
    normal: f64,
    axis: Vec3,
    separation: f64,
}

fn past(separation: f64) -> f64 {
    separation + signum(separation) * 1.0e-4
}

impl Manifold {
    fn new(step_axis: Vec3) -> Self {
        Self {
            entry: None,
            exit: f64::MAX,
            discrete: true,
            location: ZERO,
            step_axis,
            step: f64::MAX,
            normal_axis: ZERO,
            normal: f64::MAX,
            axis: ZERO,
            separation: f64::MAX,
        }
    }

    /// True when the two are apart along `axis`.
    fn separate(&mut self, axis: Vec3, tl: f64, ra: f64, rb: f64, motion: f64, of_blocks: bool) -> bool {
        let diff = tl.abs() - (ra + rb);
        let discrete = diff <= 0.0;
        if !discrete && signum(motion) == signum(tl) {
            return true;
        }
        let side = 1.0_f64.copysign(tl);
        let separation = side * diff.abs();
        if !discrete {
            self.discrete = false;
            if separation.abs() > motion.abs() {
                return true;
            }
            let entry = separation.abs() / motion.abs();
            self.entry = Some(self.entry.map_or(entry, |e| e.max(entry)));
            self.exit = self.exit.min((diff + ra.abs() + rb.abs()) / motion.abs());
        }
        if of_blocks && -diff <= self.normal.abs() {
            self.normal_axis = axis;
            self.normal = separation;
        }
        let along = dot(self.step_axis, axis);
        if along != 0.0 && discrete {
            let across = cross(axis, self.step_axis);
            let apart = signum(along) * tl - (ra + rb);
            if across == ZERO {
                if self.step.abs() > -apart {
                    self.step = -apart;
                }
            } else {
                let sep = scale(axis, apart);
                let axis_plane = cross(axis, across);
                let step_plane = cross(self.step_axis, across);
                let step = sub(sep, scale(axis_plane, dot(sep, step_plane) / dot(axis_plane, step_plane)));
                let step = length(step);
                if self.step.abs() > step && step != 0.0 {
                    self.step = step;
                }
            }
        }
        if -diff <= self.separation.abs() {
            self.axis = axis;
            self.separation = separation;
            self.location = scale(axis, side * if of_blocks { -ra } else { -rb } - signum(separation) * 0.125);
        }
        false
    }

    fn time(&self) -> f64 {
        self.entry.filter(|entry| *entry <= self.exit).unwrap_or(-1.0)
    }
}

/// `collideMany`: a box of `extents` around `centre`, turned by the inverse of `place`.
fn collide_many(blocks: &[Bounds], centre: Vec3, extents: Vec3, place: Place, motion: Vec3, step: f64) -> Hit {
    // The matrix takes the level's axes into the structure's frame: these are its columns.
    let turned = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]].map(|v| place.unrotate(v));
    let a: [[f64; 3]; 3] = std::array::from_fn(|row| std::array::from_fn(|col| turned[col][row].abs()));
    let axes = turned.map(normalize);
    let reach: Vec3 = std::array::from_fn(|i| dot(a[i], [1.0; 3]) * extents[i] + 0.5);
    let near: Vec<(Vec3, Vec3)> = blocks
        .iter()
        .map(|b| (b.centre(), b.extents()))
        .filter(|(c, e)| (0..3).all(|i| (centre[i] + motion[i] - c[i]).abs() <= e[i] + reach[i]))
        .collect();
    let mut hit = Hit { surface: false, response: ZERO, normal: ZERO, location: ZERO, time: 1.0 };
    let own_motion = turned.map(|axis| dot(axis, motion));
    let passes: &[bool] = if place.upends() { &[true] } else { &[false, true] };
    for &vertical in passes {
        for (c, e) in &near {
            let delta = sub(add(centre, hit.response), *c);
            let mut m = Manifold::new(axes[1]);
            let level = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
            let apart = (0..3).any(|i| m.separate(level[i], delta[i], e[i], dot(a[i], extents), motion[i], true))
                || (0..3).any(|i| {
                    let ra = (0..3).map(|row| e[row] * a[row][i]).sum();
                    m.separate(axes[i], dot(turned[i], delta), ra, extents[i], own_motion[i], false)
                });
            if apart {
                continue;
            }
            hit.surface |= vertical;
            let mut time = m.time();
            let temporal = time > 0.0 && time < 1.0;
            if !temporal && m.discrete {
                let push = if m.step <= step {
                    scale(m.step_axis, past(m.step))
                } else {
                    scale(m.axis, past(m.separation))
                };
                hit.response = add(hit.response, push);
                time = 0.0;
            }
            if time >= 0.0 && hit.time > time {
                hit.normal = scale(m.normal_axis, past(m.normal));
                hit.location = m.location;
            }
            if temporal && hit.time > time {
                hit.time = time;
            }
        }
        if vertical || hit.response[1] == 0.0 && hit.time == 1.0 {
            break;
        }
        // Again, a little to the side.
        hit.response[0] *= 129.0 / 128.0;
        hit.response[2] *= 129.0 / 128.0;
    }
    hit
}

/// What the block that was touched does to whoever touches it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Touched {
    pub climbable: bool,
    /// `BlockHelper.getBounceMultiplier`
    pub bounce: f64,
    pub friction: f64,
}

/// An entity as it is before a structure pushes it.
#[derive(Clone, Copy, Debug)]
pub struct Body {
    pub bounds: Bounds,
    pub at: Vec3,
    pub velocity: Vec3,
    pub step: f64,
    /// The player of this client, who is taken to be a little shorter.
    pub local_player: bool,
    pub no_bounce: bool,
}

/// What is to happen to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Push {
    pub velocity: Vec3,
    /// A way to move against the world, before being carried along.
    pub by: Option<Vec3>,
    /// It stands on or against the structure: fall distance starts again.
    pub surface: bool,
    pub on_ground: bool,
    pub bounced: bool,
}

/// `collideEntities` for one entity. `block` looks up what is at a cell of the structure. `None`
/// when nothing changes.
pub fn push(
    body: Body,
    blocks: &[Bounds],
    before: Place,
    now: Place,
    block: impl Fn([i32; 3]) -> Option<Touched>,
) -> Option<Push> {
    let carried = sub(now.at, before.at);
    let mut bounds = body.bounds;
    if body.local_player && bounds.max[1] - bounds.min[1] > 1.0 {
        // `AABB.contract` takes positive amounts off the top.
        bounds.max[1] -= 2.0 / 16.0;
    }
    // The middle of the whole entity goes into the structure's frame, not that of the shorter one.
    let up = [0.0, (body.bounds.max[1] - body.bounds.min[1]) / 2.0, 0.0];
    let shift = sub(sub(now.to_local(add(body.at, up)), up), body.at);
    let bounds = bounds.moved(shift).grown(1.0e-7);
    let motion = now.unrotate(sub(body.velocity, carried));
    let hit = collide_many(blocks, bounds.centre(), bounds.extents(), now, motion, body.step);

    let hard = hit.response != ZERO;
    let temporal = hit.time != 1.0;
    let motion = if temporal { scale(normalize(motion), length(motion) * hit.time) } else { motion };
    let motion = add(now.rotate(motion), carried);
    let mut response = now.rotate(hit.response);
    let normal = normalize(now.rotate(hit.normal));
    let mut surface = hit.surface;
    let (mut bounce, mut slide) = (0.0, 0.0);
    if hit.location != ZERO {
        let cell = |at: Vec3| now.to_local(at).map(|v| v.floor() as i32);
        let mut at = add(now.rotate(hit.location), scale(add(body.at, body.bounds.centre()), 0.5));
        if temporal {
            at[1] += motion[1];
        }
        if block(cell(body.at)).is_some_and(|b| b.climbable) {
            surface = true;
            response[1] += 0.1;
        }
        if let Some(touched) = block(cell(at)) {
            bounce = touched.bounce;
            slide = (touched.friction - 0.6_f32 as f64).max(0.0);
        }
    }

    let mut velocity = body.velocity;
    let touching = normal != ZERO && (hard || temporal);
    if bounce > 0.0 && touching && !body.no_bounce {
        let relative = sub(velocity, now.carried(before, body.at));
        let away = scale(normal, bounce * 2.0 * dot(relative, normal));
        if dot(away, away) >= 0.1 {
            velocity = sub(velocity, away);
            return Some(Push { velocity, by: None, surface: false, on_ground: false, bounced: true });
        }
    }
    if temporal {
        velocity[1] = motion[1];
    }
    if hard {
        let against = |v: f64, push: f64| v != 0.0 && (v > 0.0) == (push < 0.0);
        let horizontal = 1.0 / 128.0;
        let was = velocity;
        if response[0].abs() > horizontal && against(was[0], response[0]) {
            velocity[0] = 0.0;
        }
        if response[1] != 0.0 && against(was[1], response[1]) {
            velocity[1] = carried[1];
        }
        if response[2].abs() > horizontal && against(was[2], response[2]) {
            velocity[2] = 0.0;
        }
    }
    if bounce == 0.0 && slide > 0.0 && touching && now.upends() {
        let factor = length([normal[0], 0.0, normal[2]]) * 1.25;
        let falling = [0.0, body.velocity[1] * 0.9 - 0.01, 0.0];
        let down = normalize(cross(normal, cross(falling, normal)));
        let slip = scale(down, (0.2 + slide) * length(falling) * factor);
        velocity = [
            velocity[0] * 0.85 + slip[0],
            slip[1] - 0.1 - normal[1] * 0.125,
            velocity[2] * 0.85 + slip[2],
        ];
    }
    if !hard && !surface {
        return (velocity != body.velocity)
            .then_some(Push { velocity, by: None, surface: false, on_ground: false, bounced: false });
    }
    Some(Push {
        velocity,
        by: Some(response),
        surface,
        on_ground: surface && (bounce != 0.0 || slide == 0.0),
        bounced: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const CUBE: Bounds = Bounds { min: [0.0; 3], max: [1.0; 3] };

    fn player(at: Vec3, velocity: Vec3) -> Body {
        Body {
            bounds: Bounds::new([at[0] - 0.3, at[1], at[2] - 0.3], [at[0] + 0.3, at[1] + 1.8, at[2] + 0.3]),
            at,
            velocity,
            step: 0.6,
            local_player: true,
            no_bounce: false,
        }
    }

    fn plain(_: [i32; 3]) -> Option<Touched> {
        Some(Touched { friction: 0.6, ..Touched::default() })
    }

    #[test]
    fn a_rising_floor_lifts_who_stands_on_it() {
        let before = Place::still([10.0, 5.0, 10.0]);
        let now = Place::still([10.0, 5.25, 10.0]);
        let push = push(player([10.5, 6.0, 10.5], [0.0, -0.0784, 0.0]), &[CUBE], before, now, plain).unwrap();
        let by = push.by.unwrap();
        assert!((by[1] - 0.25).abs() < 1.0e-3 && by[0].abs() < 1.0e-6, "{push:?}");
        assert!(push.surface && push.on_ground);
        assert!((push.velocity[1] - 0.25).abs() < 1.0e-3, "{push:?}");
    }

    #[test]
    fn a_wall_that_moves_pushes_ahead_of_it() {
        let before = Place::still([10.0, 5.0, 10.0]);
        let now = Place::still([10.25, 5.0, 10.0]);
        let tall = Bounds::new([0.0; 3], [1.0, 3.0, 1.0]);
        let push = push(player([11.4, 5.0, 10.5], [0.0; 3]), &[tall], before, now, plain).unwrap();
        let by = push.by.unwrap();
        assert!((by[0] - 0.15).abs() < 1.0e-3 && by[1].abs() < 1.0e-6, "{push:?}");
    }

    #[test]
    fn a_fall_ends_on_top() {
        let place = Place::still([10.0, 5.0, 10.0]);
        let push = push(player([10.5, 6.3, 10.5], [0.0, -0.6, 0.0]), &[CUBE], place, place, plain).unwrap();
        assert!((push.velocity[1] + 0.3).abs() < 1.0e-3, "{push:?}");
        assert!(push.on_ground);
    }

    #[test]
    fn far_away_nothing_happens() {
        let place = Place::still([10.0, 5.0, 10.0]);
        assert_eq!(push(player([14.5, 6.3, 10.5], [0.0, -0.6, 0.0]), &[CUBE], place, place, plain), None);
    }

    #[test]
    fn a_turning_floor_carries_round_its_middle() {
        let before = Place { at: [0.0; 3], axis: Axis::Y, angle: 0.0 };
        let now = Place { angle: 9.0, ..before };
        let carried = now.carried(before, [3.5, 1.0, 0.5]);
        let (sin, cos) = 9.0_f64.to_radians().sin_cos();
        assert!((carried[0] - 3.0 * (cos - 1.0)).abs() < 1.0e-6 && (carried[2] + 3.0 * sin).abs() < 1.0e-6);
        let floor = Bounds::new([-4.0, 0.0, -4.0], [5.0, 1.0, 5.0]);
        let push = push(player([3.5, 1.0, 0.5], [0.0, -0.0784, 0.0]), &[floor], before, now, plain).unwrap();
        assert!(push.on_ground && push.by.unwrap()[1].abs() < 0.01, "{push:?}");
    }

    #[test]
    fn a_tilted_floor_pushes_out_of_it() {
        let place = Place { at: [0.0; 3], axis: Axis::Z, angle: 30.0 };
        let floor = Bounds::new([-4.0, 0.0, -4.0], [5.0, 1.0, 5.0]);
        let top = place.to_world([0.5, 1.0, 0.5]);
        let sunk = [top[0], top[1] - 0.2, top[2]];
        let push = push(player(sunk, [0.0, -0.1, 0.0]), &[floor], place, place, plain).unwrap();
        assert!(push.surface && push.by.unwrap()[1] > 0.1, "{push:?}");
    }

    #[test]
    fn slime_throws_back() {
        let place = Place::still([10.0, 5.0, 10.0]);
        let slime = |_: [i32; 3]| Some(Touched { bounce: 0.8, friction: 0.8, ..Touched::default() });
        let push = push(player([10.5, 6.1, 10.5], [0.0, -0.6, 0.0]), &[CUBE], place, place, slime).unwrap();
        assert!(push.bounced && push.velocity[1] > 0.3, "{push:?}");
    }

    #[test]
    fn places_go_there_and_back() {
        for axis in [Axis::X, Axis::Y, Axis::Z] {
            let place = Place { at: [3.0, -2.0, 7.0], axis, angle: 77.0 };
            let back = place.to_local(place.to_world([1.5, 2.5, -3.5]));
            assert!((0..3).all(|i| (back[i] - [1.5, 2.5, -3.5][i]).abs() < 1.0e-9));
        }
        let from = Place { angle: 350.0, ..Place::default() };
        assert_eq!(from.towards(Place { angle: 10.0, ..from }, 0.5).angle, 360.0);
    }
}
