// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! Redstone logic blocks from Create 6.0.10: Analog Lever, Pulse Repeater,
//! Pulse Extender, Pulse Timer, Powered Latch, Powered Toggle Latch, and
//! Rose Quartz Lamp.

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AnalogLeverState {
    pub state: u8,
}

impl AnalogLeverState {
    pub fn adjust(&mut self, sneak: bool) -> u8 {
        if sneak {
            self.state = self.state.saturating_sub(1);
        } else {
            self.state = (self.state + 1).min(15);
        }
        self.state
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PulseRepeaterState {
    pub delay_ticks: u32,
    pub timer: u32,
    pub charging: bool,
    pub powered: bool,
    pub last_input: bool,
}

impl Default for PulseRepeaterState {
    fn default() -> Self {
        Self {
            delay_ticks: 2,
            timer: 0,
            charging: false,
            powered: false,
            last_input: false,
        }
    }
}

impl PulseRepeaterState {
    pub fn tick(&mut self, input: bool) -> bool {
        let rising = input && !self.last_input;
        self.last_input = input;
        let prev = self.powered;

        if rising && !self.charging && !self.powered {
            self.charging = true;
            self.timer = self.delay_ticks.max(1);
        }

        if self.charging {
            if self.timer <= 1 {
                self.charging = false;
                self.powered = true;
                self.timer = 2; // 2-tick output pulse
            } else {
                self.timer -= 1;
            }
        } else if self.powered {
            if self.timer <= 1 {
                self.powered = false;
                self.timer = 0;
            } else {
                self.timer -= 1;
            }
        }
        self.powered != prev
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PulseExtenderState {
    pub hold_ticks: u32,
    pub remaining: u32,
}

impl Default for PulseExtenderState {
    fn default() -> Self {
        Self {
            hold_ticks: 20,
            remaining: 0,
        }
    }
}

impl PulseExtenderState {
    pub fn is_powered(&self) -> bool {
        self.remaining > 0
    }

    pub fn tick(&mut self, input: bool) -> bool {
        let prev = self.is_powered();
        if input {
            self.remaining = self.hold_ticks.max(1);
        } else if self.remaining > 0 {
            self.remaining -= 1;
        }
        self.is_powered() != prev
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PulseTimerState {
    pub period_ticks: u32,
    pub elapsed: u32,
    pub powered: bool,
}

impl Default for PulseTimerState {
    fn default() -> Self {
        Self {
            period_ticks: 20,
            elapsed: 0,
            powered: false,
        }
    }
}

impl PulseTimerState {
    /// Advances the timer unless paused by redstone input.
    pub fn tick(&mut self, paused: bool) -> bool {
        let prev = self.powered;
        if paused {
            self.powered = false;
            return self.powered != prev;
        }
        let period = self.period_ticks.max(2);
        self.elapsed = (self.elapsed + 1) % period;
        self.powered = self.elapsed < 2;
        self.powered != prev
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoweredLatchState {
    pub powered: bool,
}

impl PoweredLatchState {
    pub fn tick(&mut self, set: bool, reset: bool) -> bool {
        let prev = self.powered;
        if reset {
            self.powered = false;
        } else if set {
            self.powered = true;
        }
        self.powered != prev
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PoweredToggleLatchState {
    pub powered: bool,
    pub last_input: bool,
}

impl PoweredToggleLatchState {
    pub fn tick(&mut self, input: bool) -> bool {
        let rising = input && !self.last_input;
        self.last_input = input;
        if rising {
            self.powered = !self.powered;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analog_lever_clamps_between_0_and_15() {
        let mut lever = AnalogLeverState::default();
        for i in 1..=15 {
            assert_eq!(lever.adjust(false), i);
        }
        assert_eq!(lever.adjust(false), 15);
        assert_eq!(lever.adjust(true), 14);
    }

    #[test]
    fn pulse_repeater_delays_then_emits_two_tick_pulse() {
        let mut rep = PulseRepeaterState {
            delay_ticks: 3,
            ..Default::default()
        };
        assert!(!rep.tick(true));
        assert!(!rep.tick(false));
        assert!(rep.tick(false));
        assert!(rep.powered);
        assert!(!rep.tick(false));
        assert!(rep.powered);
        assert!(rep.tick(false));
        assert!(!rep.powered);
    }

    #[test]
    fn pulse_extender_holds_and_decays() {
        let mut ext = PulseExtenderState {
            hold_ticks: 3,
            remaining: 0,
        };
        assert!(ext.tick(true));
        assert!(ext.is_powered());
        assert!(!ext.tick(false));
        assert!(!ext.tick(false));
        assert!(ext.tick(false));
        assert!(!ext.is_powered());
    }

    #[test]
    fn latch_and_toggle_latch_behave_as_sr_and_t_flip_flops() {
        let mut sr = PoweredLatchState::default();
        assert!(sr.tick(true, false));
        assert!(sr.powered);
        assert!(!sr.tick(false, false));
        assert!(sr.powered);
        assert!(sr.tick(true, true));
        assert!(!sr.powered);

        let mut tff = PoweredToggleLatchState::default();
        assert!(tff.tick(true));
        assert!(tff.powered);
        assert!(!tff.tick(true));
        assert!(!tff.tick(false));
        assert!(tff.tick(true));
        assert!(!tff.powered);
    }
}
