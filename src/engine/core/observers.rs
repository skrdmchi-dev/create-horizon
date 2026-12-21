// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! ContentObserverBlockEntity (Smart Observer) and ThresholdSwitchBlockEntity
//! (Stockpile Switch) rules from Create 6.0.10.

/// Redstone turn-off delay in ticks for Smart Observer (`turnOffTicks`).
pub const OBSERVER_PULSE_TICKS: u32 = 4;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SmartObserverState {
    /// Optional item or fluid ID filter (`None` matches any non-empty content).
    pub filter: Option<String>,
    pub powered: bool,
    pub turn_off_ticks: u32,
}

impl SmartObserverState {
    /// Advance by one tick given an iterator of observed item/fluid IDs in the target block.
    /// Returns `true` if `powered` changed.
    pub fn tick<'a>(&mut self, observed: impl IntoIterator<Item = &'a str>) -> bool {
        let matched = match &self.filter {
            Some(wanted) => observed.into_iter().any(|id| id == wanted),
            None => observed.into_iter().next().is_some(),
        };
        let prev = self.powered;
        if matched {
            self.powered = true;
            self.turn_off_ticks = OBSERVER_PULSE_TICKS;
        } else if self.turn_off_ticks > 0 {
            self.turn_off_ticks -= 1;
            if self.turn_off_ticks == 0 {
                self.powered = false;
            }
        } else {
            self.powered = false;
        }
        self.powered != prev
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ThresholdSwitchState {
    /// Lower threshold in `[0.0, 1.0]` (default 0.25).
    pub off_below: f32,
    /// Upper threshold in `[0.0, 1.0]` (default 0.75).
    pub on_above: f32,
    /// If true, emits signal when fill drops below `off_below` instead of rising above `on_above`.
    pub inverted: bool,
    pub active: bool,
    pub last_level: f32,
}

impl Default for ThresholdSwitchState {
    fn default() -> Self {
        Self {
            off_below: 0.25,
            on_above: 0.75,
            inverted: false,
            active: false,
            last_level: 0.0,
        }
    }
}

impl ThresholdSwitchState {
    /// Visual blockstate indicator level `0..=5` (`ThresholdSwitchBlock.LEVEL`).
    pub fn display_level(&self) -> u8 {
        (self.last_level.clamp(0.0, 1.0) * 5.0).round() as u8
    }

    /// Whether the switch currently outputs redstone power.
    pub fn is_powered(&self) -> bool {
        if self.inverted {
            !self.active
        } else {
            self.active
        }
    }

    /// Update the hysteresis latch with a new measured fill fraction in `[0.0, 1.0]`.
    /// Returns `true` if either `is_powered()` or `display_level()` changed.
    pub fn update(&mut self, fill_fraction: f32) -> bool {
        let prev_powered = self.is_powered();
        let prev_display = self.display_level();
        let level = fill_fraction.clamp(0.0, 1.0);
        self.last_level = level;

        if level >= self.on_above {
            self.active = true;
        } else if level <= self.off_below {
            self.active = false;
        }

        self.is_powered() != prev_powered || self.display_level() != prev_display
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn smart_observer_matches_filter_and_holds_four_tick_pulse() {
        let mut obs = SmartObserverState {
            filter: Some("minecraft:iron_ingot".to_owned()),
            ..Default::default()
        };
        assert!(!obs.tick(["minecraft:copper_ingot"]));
        assert!(!obs.powered);

        assert!(obs.tick(["minecraft:iron_ingot"]));
        assert!(obs.powered);

        // Stays powered for 3 ticks after item leaves, turns off on tick 4.
        for _ in 0..3 {
            assert!(!obs.tick(std::iter::empty()));
            assert!(obs.powered);
        }
        assert!(obs.tick(std::iter::empty()));
        assert!(!obs.powered);
    }

    #[test]
    fn threshold_switch_hysteresis_and_display_levels() {
        let mut sw = ThresholdSwitchState::default();
        assert!(!sw.is_powered());
        assert_eq!(sw.display_level(), 0);

        // Rising into deadband (0.5) does not turn on yet.
        sw.update(0.5);
        assert!(!sw.is_powered());
        assert_eq!(sw.display_level(), 3);

        // Crossing upper threshold (0.8 >= 0.75) turns on.
        sw.update(0.8);
        assert!(sw.is_powered());
        assert_eq!(sw.display_level(), 4);

        // Dropping into deadband (0.4) stays on.
        sw.update(0.4);
        assert!(sw.is_powered());

        // Dropping below lower threshold (0.2 <= 0.25) turns off.
        sw.update(0.2);
        assert!(!sw.is_powered());
        assert_eq!(sw.display_level(), 1);

        // Inverted mode flips output while preserving hysteresis.
        sw.inverted = true;
        assert!(sw.is_powered());
    }
}
