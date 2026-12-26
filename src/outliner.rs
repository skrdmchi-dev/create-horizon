//! Catnip's `Outliner`: the outlines a client tick asks for, and how they fade once it stops.

use std::collections::HashSet;

use crate::engine::contraption::glue::Volume;
use crate::world_kinetics::Pos;

/// What an outline belongs to; asking again replaces the one before.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Glue(Volume),
    Selection,
    Cluster,
    /// What a Display Link in hand points at.
    Link,
    /// What a chassis takes along.
    Chassis,
    /// Where the track in hand can go on to, and where not.
    TrackGood,
    TrackBad,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// Not made of whole blocks, and without faces.
    Part([f64; 3], [f64; 3]),
    /// `AABBOutline`, whose faces are half as opaque.
    Box(Volume),
    /// `BlockClusterOutline`
    Cluster(HashSet<Pos>),
}

#[derive(Clone, Debug)]
pub struct Outline {
    pub shape: Shape,
    pub color: u32,
    pub width: f64,
    /// Whether the faces show a texture.
    pub faces: bool,
}

/// `OutlineEntry.FADE_TICKS`
const FADE_TICKS: i32 = 8;

#[derive(Default)]
pub struct Outliner {
    entries: Vec<(Slot, Outline, i32)>,
}

impl Outliner {
    pub fn show(&mut self, slot: Slot, outline: Outline) {
        match self.entries.iter_mut().find(|(s, ..)| *s == slot) {
            Some(entry) => *entry = (slot, outline, 1),
            None => self.entries.push((slot, outline, 1)),
        }
    }

    pub fn keep(&mut self, slot: Slot) {
        for entry in self.entries.iter_mut().filter(|(s, ..)| *s == slot) {
            entry.2 = 1;
        }
    }

    pub fn tick(&mut self) {
        self.entries.retain_mut(|(.., left)| {
            *left -= 1;
            *left >= -FADE_TICKS
        });
    }

    /// Each outline with how opaque it is.
    pub fn shown(&self, partial: f32) -> impl Iterator<Item = (&Outline, f32)> {
        self.entries.iter().filter_map(move |(_, outline, left)| {
            let share = |left: i32| if left >= 0 { 1.0 } else { 1.0 + left as f32 / FADE_TICKS as f32 };
            let alpha = (share(left + 1) + (share(*left) - share(left + 1)) * partial).powi(3);
            (alpha >= 1.0 / 8.0).then_some((outline, alpha))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn outlines_fade_once_nothing_asks_for_them() {
        let mut outliner = Outliner::default();
        let volume = Volume::span([0; 3], [0; 3]);
        let outline = Outline { shape: Shape::Box(volume), color: 0, width: 1.0, faces: false };
        for _ in 0..3 {
            outliner.show(Slot::Selection, outline.clone());
            outliner.tick();
            assert_eq!(outliner.shown(0.5).next().map(|(_, a)| a), Some(1.0));
        }
        outliner.tick();
        assert_eq!(outliner.shown(0.0).next().map(|(_, a)| a), Some(1.0));
        assert_eq!(outliner.shown(1.0).next().map(|(_, a)| a), Some(0.875f32.powi(3)));
        for _ in 0..3 {
            outliner.tick();
        }
        assert_eq!(outliner.shown(1.0).next().map(|(_, a)| a), Some(0.125));
        assert!(outliner.shown(0.0).next().is_some());
        outliner.tick();
        assert!(outliner.shown(0.5).next().is_none());
    }
}
