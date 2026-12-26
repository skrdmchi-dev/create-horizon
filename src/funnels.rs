//! Funnel rules that need no world: block states, modes, transfer amounts, item handler walks,
//! flap motion and the filter slot.
//!
//! Ported from Create `AbstractFunnelBlock`, `FunnelBlock`, `BeltFunnelBlock`,
//! `FunnelBlockEntity`, `FunnelFilterSlotPositioning`, `FlapStuffs` and `ItemHelper`.
use crate::engine::kinetics::Axis;
use crate::engine::placement::Direction as Dir;
use crate::engine::transport::{Slope, Stack};

/// `BeltFunnelBlock.Shape`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Shape {
    Retracted,
    Extended,
    Pushing,
    Pulling,
}

impl Shape {
    fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "retracted" => Self::Retracted,
            "extended" => Self::Extended,
            "pushing" => Self::Pushing,
            "pulling" => Self::Pulling,
            _ => return None,
        })
    }

    fn name(self) -> &'static str {
        match self {
            Self::Retracted => "retracted",
            Self::Extended => "extended",
            Self::Pushing => "pushing",
            Self::Pulling => "pulling",
        }
    }
}

fn parse_dir(s: &str) -> Option<Dir> {
    Dir::ALL.into_iter().find(|d| d.name() == s)
}

/// The block state of a funnel (`belt` is `None`) or of a belt funnel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FunnelState {
    pub brass: bool,
    pub belt: Option<Shape>,
    pub facing: Dir,
    pub extracting: bool,
    pub powered: bool,
    pub waterlogged: bool,
}

impl FunnelState {
    pub fn from_props<'a>(id: &str, prop: impl Fn(&str) -> Option<&'a str>) -> Option<Self> {
        let (brass, on_belt) = match id {
            "create:andesite_funnel" => (false, false),
            "create:brass_funnel" => (true, false),
            "create:andesite_belt_funnel" => (false, true),
            "create:brass_belt_funnel" => (true, true),
            _ => return None,
        };
        let on = |key: &str| prop(key) == Some("true");
        Some(Self {
            brass,
            belt: if on_belt { Some(Shape::parse(prop("shape")?)?) } else { None },
            facing: parse_dir(prop("facing")?)?,
            extracting: on("extracting"),
            powered: on("powered"),
            waterlogged: on("waterlogged"),
        })
    }

    pub fn from_state(state: &str) -> Option<Self> {
        let (id, rest) = state.split_once('[')?;
        Self::from_props(id, |key| {
            rest.trim_end_matches(']')
                .split(',')
                .filter_map(|p| p.split_once('='))
                .find_map(|(k, v)| (k == key).then_some(v))
        })
    }

    pub fn state_string(self) -> String {
        let material = if self.brass { "brass" } else { "andesite" };
        let (facing, powered, wet) = (self.facing.name(), self.powered, self.waterlogged);
        match self.belt {
            Some(shape) => format!(
                "create:{material}_belt_funnel[facing={facing},powered={powered},shape={},waterlogged={wet}]",
                shape.name()
            ),
            None => format!(
                "create:{material}_funnel[extracting={},facing={facing},powered={powered},waterlogged={wet}]",
                self.extracting
            ),
        }
    }

    /// `FunnelBlock.canInsertIntoFunnel`.
    pub fn accepts_items(self) -> bool {
        self.belt.is_none() && !self.powered && !self.extracting
    }

    pub fn has_flap(self) -> bool {
        self.facing.axis() != Axis::Y
    }

    /// `FunnelBlockEntity.getFlapOffset`.
    pub fn flap_offset(self) -> f32 {
        match self.belt {
            None => -1.0 / 16.0,
            Some(Shape::Extended) => 8.0 / 16.0,
            Some(Shape::Pulling | Shape::Pushing) => -2.0 / 16.0,
            Some(Shape::Retracted) => 0.0,
        }
    }

    /// `FunnelBlock.updateShape` / `BeltFunnelBlock.updateShape`, for a change below the funnel
    /// or, for belt funnels, on any side.
    pub fn update(self, below: Support) -> Self {
        match self.belt {
            None => {
                if !self.has_flap() || !below.valid() {
                    return self;
                }
                Self {
                    belt: Some(shape_for(below, self.facing, self.extracting)),
                    extracting: false,
                    ..self
                }
            }
            Some(shape) if !below.valid() => Self {
                belt: None,
                extracting: shape == Shape::Pushing,
                ..self
            },
            Some(shape) => {
                let updated = shape_for(below, self.facing, shape == Shape::Pushing);
                // Don't revert wrenched states.
                let kept = updated == Shape::Pushing && shape == Shape::Pulling
                    || updated == Shape::Retracted && shape == Shape::Extended;
                Self {
                    belt: Some(if kept { shape } else { updated }),
                    ..self
                }
            }
        }
    }

    /// `onWrenched` of both blocks.
    pub fn wrenched(self, below: Support) -> Self {
        let Some(shape) = self.belt else {
            return Self {
                extracting: !self.extracting,
                ..self
            };
        };
        let sloped = matches!(below, Support::Belt { slope, .. } if slope != Slope::Horizontal);
        Self {
            belt: Some(match shape {
                Shape::Pulling => Shape::Pushing,
                Shape::Pushing => Shape::Pulling,
                Shape::Extended => Shape::Retracted,
                Shape::Retracted if sloped => Shape::Retracted,
                Shape::Retracted => Shape::Extended,
            }),
            ..self
        }
    }

    /// `FunnelBlockEntity.determineCurrentMode`; `movement` is the movement facing of the belt
    /// below, if there is one.
    pub fn mode(self, movement: Option<Dir>) -> Mode {
        if self.powered {
            return Mode::Paused;
        }
        match self.belt {
            None if self.extracting => Mode::Extract,
            None => Mode::Collect,
            Some(Shape::Pulling) => Mode::TakingFromBelt,
            Some(Shape::Pushing) => Mode::PushingToBelt,
            Some(_) => match movement {
                Some(m) if m == self.facing => Mode::PushingToBelt,
                Some(_) => Mode::TakingFromBelt,
                None => Mode::Invalid,
            },
        }
    }

    /// `supportsAmountOnFilter`.
    pub fn supports_amount(self, above_belt: bool) -> bool {
        match self.belt {
            Some(Shape::Pushing) => true,
            Some(_) => above_belt,
            None => self.extracting,
        }
    }

    /// `getAmountToExtract` and `getModeToExtract`: the amount, and whether it must be exact.
    pub fn amount(self, above_belt: bool, count: u32, up_to: bool) -> (u32, bool) {
        if !self.supports_amount(above_belt) {
            (64, false)
        } else if !self.brass {
            (1, false)
        } else {
            (count, !up_to)
        }
    }

    /// `FunnelFilterSlotPositioning.isSideActive`; only brass funnels have a slot.
    pub fn slot_side_active(self, side: Dir) -> bool {
        self.brass
            && if !self.has_flap() {
                side.axis() != Axis::Y
            } else if self.belt == Some(Shape::Extended) {
                side == Dir::Up
            } else {
                side == self.facing
            }
    }

    /// The filter slot on `side`: its centre in the block, its turn about Y and then X, in
    /// degrees. The slot's outside is local -Z.
    pub fn slot(self, side: Dir) -> Slot {
        let turned = |x: f32, y: f32, z: f32, degrees: f32| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (x, z) = (x / 16.0 - 0.5, z / 16.0 - 0.5);
            [x * cos + z * sin + 0.5, y / 16.0, z * cos - x * sin + 0.5]
        };
        let angle = horizontal_angle(side);
        let (centre, y_rot, x_rot) = match self.belt {
            _ if !self.has_flap() => {
                let y = if self.facing == Dir::Down { 14.0 } else { 2.0 };
                (turned(8.0, y, 15.5, angle), angle + 180.0, 0.0)
            }
            Some(Shape::Extended) => {
                let angle = horizontal_angle(self.facing);
                (turned(8.0, 15.5, 13.0, angle), angle, 90.0)
            }
            Some(Shape::Pulling | Shape::Pushing) => {
                (turned(8.0, 12.0, 8.675, angle), angle + 180.0, -22.5)
            }
            Some(Shape::Retracted) => (turned(8.0, 13.0, 7.5, angle), angle + 180.0, 0.0),
            None => (turned(8.0, 12.2, 8.55, angle), angle + 180.0, -22.5),
        };
        Slot {
            centre,
            y_rot,
            x_rot,
        }
    }

    /// `ValueBoxTransform.Sided.testHit`; `hit` is local to the block.
    pub fn hits_slot(self, side: Dir, hit: [f64; 3]) -> bool {
        self.slot_side_active(side) && {
            let centre = self.slot(side).centre;
            (0..3).map(|i| (hit[i] - f64::from(centre[i])).powi(2)).sum::<f64>().sqrt() < 0.25
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Slot {
    pub centre: [f32; 3],
    pub y_rot: f32,
    pub x_rot: f32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Invalid,
    Paused,
    Collect,
    PushingToBelt,
    TakingFromBelt,
    Extract,
}

/// The block below a funnel, as `BeltFunnelBlock.isOnValidBelt` sees it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    None,
    Belt { facing: Dir, slope: Slope },
    /// Has a `DirectBeltInputBehaviour` that allows belt funnels.
    Machine,
}

impl Support {
    pub fn from_state(state: &str) -> Self {
        if let Some(belt) = crate::belts::BeltSegment::from_state(state) {
            return Self::Belt {
                facing: belt.facing,
                slope: belt.slope,
            };
        }
        match state.split('[').next().unwrap_or(state) {
            "create:depot" | "create:item_drain" => Self::Machine,
            // `SawBlockEntity.canProcess`
            "create:mechanical_saw" if state.contains("facing=up") => Self::Machine,
            _ => Self::None,
        }
    }

    fn valid(self) -> bool {
        match self {
            Self::None => false,
            Self::Belt { slope, .. } => slope.transports(),
            Self::Machine => true,
        }
    }
}

/// `BeltFunnelBlock.getShapeForPosition`.
pub fn shape_for(below: Support, facing: Dir, extracting: bool) -> Shape {
    match below {
        Support::Belt { facing: belt, .. } if belt.axis() == facing.axis() => Shape::Retracted,
        _ if extracting => Shape::Pushing,
        _ => Shape::Pulling,
    }
}

/// `FunnelItem.getPlacementState`. `directions` are the nearest looking directions in order,
/// `behind_is_funnel` tells whether the block a funnel facing that way would hang on is one.
pub fn placement(
    brass: bool,
    directions: &[Dir],
    behind_is_funnel: impl Fn(Dir) -> bool,
    below: Support,
    clicked: Dir,
    horizontal_look: Dir,
    sneaking: bool,
) -> Option<FunnelState> {
    let facing = directions
        .iter()
        .map(|d| d.opposite())
        .find(|facing| !behind_is_funnel(*facing))?;
    let state = FunnelState {
        brass,
        belt: None,
        facing,
        extracting: !sneaking,
        powered: false,
        waterlogged: false,
    };
    if !state.has_flap() || !below.valid() {
        return Some(state);
    }
    let shape_facing = if clicked.axis() == Axis::Y { horizontal_look } else { clicked };
    Some(FunnelState {
        belt: Some(shape_for(below, shape_facing, !sneaking)),
        extracting: false,
        ..state
    })
}

/// `BlockPlaceContext.getNearestLookingDirections`.
pub fn nearest_looking_directions(yaw: f32, pitch: f32, clicked: Option<Dir>) -> Vec<Dir> {
    let (f2, f3) = pitch.to_radians().sin_cos();
    let (f4, f5) = (-yaw).to_radians().sin_cos();
    let x = if f4 > 0.0 { Dir::East } else { Dir::West };
    let y = if f2 < 0.0 { Dir::Up } else { Dir::Down };
    let z = if f5 > 0.0 { Dir::South } else { Dir::North };
    let (f6, f7, f8) = (f4.abs(), f2.abs(), f5.abs());
    let (f9, f10) = (f6 * f3, f8 * f3);
    let [a, b, c] = if f6 > f8 {
        if f7 > f9 {
            [y, x, z]
        } else if f10 > f7 {
            [x, z, y]
        } else {
            [x, y, z]
        }
    } else if f7 > f10 {
        [y, z, x]
    } else if f9 > f7 {
        [z, x, y]
    } else {
        [z, y, x]
    };
    let mut out = vec![a, b, c, c.opposite(), b.opposite(), a.opposite()];
    if let Some(into) = clicked.map(|d| d.opposite()) {
        out.retain(|d| *d != into);
        out.insert(0, into);
    }
    out
}

/// `AngleHelper.horizontalAngle`.
pub fn horizontal_angle(d: Dir) -> f32 {
    match d {
        Dir::North => 180.0,
        Dir::West => -90.0,
        Dir::East => 90.0,
        _ => 0.0,
    }
}

/// `FunnelBlockEntity.flap`, a `LerpedFloat` that always eases back to rest.
#[derive(Clone, Copy, Debug)]
pub struct Flap {
    previous: f32,
    value: f32,
}

impl Default for Flap {
    fn default() -> Self {
        Self {
            previous: 0.25,
            value: 0.25,
        }
    }
}

impl Flap {
    pub fn tick(&mut self) {
        self.previous = self.value;
        self.value -= self.value * 0.05;
        if self.value.abs() < 1e-5 {
            self.value = 0.0;
        }
    }

    pub fn swing(&mut self, inward: bool) {
        self.value = if inward { -1.0 } else { 1.0 };
    }

    pub fn at(self, partial: f32) -> f32 {
        self.previous + (self.value - self.previous) * partial
    }
}

/// `FlapStuffs.flapAngle`, in degrees.
pub fn flap_angle(flapness: f32, segment: usize) -> f32 {
    let intensity = if segment == 3 { 1.5 } else { segment as f32 + 1.0 };
    let angle = ((1.0 - flapness.abs()) * std::f32::consts::PI * intensity).sin() * 30.0 * flapness;
    if flapness < 0.0 { angle * 0.5 } else { angle }
}

/// The `IItemHandler` calls funnels make.
pub trait Slots<T> {
    fn slots(&mut self) -> usize;
    fn stack(&mut self, slot: usize) -> Option<Stack<T>>;
    /// `extractItem`: how many came out.
    fn take(&mut self, slot: usize, amount: u32, simulate: bool) -> u32;
    /// `insertItem`: how many went in.
    fn put(&mut self, slot: usize, stack: &Stack<T>, simulate: bool) -> u32;
}

/// `ItemHelper.extract` with an `ExtractionCountMode`.
pub fn extract<T: Clone + PartialEq, I: Slots<T>>(
    inventory: &mut I,
    mut test: impl FnMut(&I, &Stack<T>) -> bool,
    exact: bool,
    amount: u32,
    simulate: bool,
) -> Option<Stack<T>> {
    let mut check_enough = exact;
    let mut enough = !exact;
    let mut other_match = false;
    let mut rejected: Vec<T> = Vec::new();
    let mut found: Option<Stack<T>>;
    'extraction: loop {
        found = None;
        for slot in 0..inventory.slots() {
            let Some(in_slot) = inventory.stack(slot).filter(|s| s.count > 0) else {
                continue;
            };
            let have = found.as_ref().map_or(0, |s| s.count);
            let count = inventory.take(slot, (amount - have).min(in_slot.maximum), true);
            let stack = Stack { count, ..in_slot };
            if count == 0 || rejected.contains(&stack.payload) || !test(inventory, &stack) {
                continue;
            }
            match &mut found {
                Some(f) if f.payload != stack.payload || f.count + count > f.maximum => {
                    other_match = true;
                    continue;
                }
                Some(f) => f.count += count,
                None => found = Some(stack),
            }
            if !simulate && enough {
                inventory.take(slot, count, false);
            }
            if have + count >= amount {
                if check_enough {
                    enough = true;
                    check_enough = false;
                    continue 'extraction;
                }
                break 'extraction;
            }
        }
        if let Some(f) = found.as_ref().filter(|_| !enough && other_match) {
            rejected.push(f.payload.clone());
            continue;
        }
        if !check_enough {
            break;
        }
        check_enough = false;
    }
    found.filter(|f| !exact || f.count >= amount)
}

/// `ItemHandlerHelper.insertItemStacked`: matching stacks first, then empty slots. Returns what
/// did not fit.
pub fn insert_stacked<T: Clone + PartialEq>(
    inventory: &mut impl Slots<T>,
    stack: &Stack<T>,
    simulate: bool,
) -> Stack<T> {
    let mut left = stack.clone();
    let slots = inventory.slots();
    for merging in [true, false] {
        for slot in 0..slots {
            if left.count == 0 {
                return left;
            }
            let held = inventory.stack(slot).filter(|s| s.count > 0);
            let fits = match &held {
                Some(h) => merging && left.maximum > 1 && h.payload == left.payload,
                None => !merging,
            };
            if fits {
                left.count -= inventory.put(slot, &left, simulate).min(left.count);
            }
        }
    }
    left
}

/// The middle of `BeltFunnelInteractionHandler.checkForFunnels`: what is left of `stack` after a
/// belt funnel took from it, or `None` when it takes nothing.
pub fn take_from_belt<T: Clone + PartialEq>(
    inventory: &mut impl Slots<T>,
    stack: &Stack<T>,
    amount: u32,
    exact: bool,
) -> Option<Stack<T>> {
    let mut offered = stack.clone();
    if exact {
        if amount > stack.count {
            return None;
        }
        offered.count = amount;
        if insert_stacked(inventory, &offered, true).count > 0 {
            return None;
        }
    }
    let remainder = insert_stacked(inventory, &offered, false);
    (remainder.count != offered.count).then(|| Stack {
        count: remainder.count + stack.count - offered.count,
        ..stack.clone()
    })
}

#[cfg(test)]
#[path = "funnels_tests.rs"]
mod tests;
