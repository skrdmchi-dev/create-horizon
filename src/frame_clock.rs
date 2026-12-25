//! Frame-rate clocks for drawing.
//!
//! The renderer's `game_time + partial_tick` is the client's clock. The mod's machines are stepped
//! by the server, which ticks on its own schedule, so interpolating them with the client's partial
//! tick jumps whenever the two are out of step. And the client's game time itself is corrected by
//! the server, which shows as a hitch in everything that spins.
use std::time::Instant;

/// How far the present frame is between the last two server ticks.
#[derive(Debug, Default)]
pub struct ServerClock {
    /// Smoothed time of the last tick, and smoothed tick length, in seconds.
    last: Option<f64>,
    interval: f64,
    start: Option<Instant>,
}

impl ServerClock {
    fn seconds(&mut self) -> f64 {
        self.start.get_or_insert_with(Instant::now).elapsed().as_secs_f64()
    }

    /// Call after a server tick has written its new machine state.
    pub fn tick(&mut self) {
        let now = self.seconds();
        self.tick_at(now);
    }

    pub fn partial(&mut self) -> f32 {
        let now = self.seconds();
        self.partial_at(now)
    }

    fn tick_at(&mut self, now: f64) {
        let Some(last) = self.last else {
            self.last = Some(now);
            self.interval = 0.05;
            return;
        };
        let late = now - (last + self.interval);
        if late.abs() > 0.1 {
            // Paused, frozen or badly behind: start over from here.
            self.last = Some(now);
            return;
        }
        // Follow the real ticks slowly so one late tick doesn't show.
        self.last = Some(last + self.interval + late * 0.2);
        self.interval = (self.interval + late * 0.02).clamp(0.005, 0.25);
    }

    fn partial_at(&self, now: f64) -> f32 {
        self.last
            .map_or(1.0, |last| ((now - last) / self.interval).clamp(0.0, 1.0) as f32)
    }
}

/// Game time in ticks that advances evenly from frame to frame.
#[derive(Debug, Default)]
pub struct SmoothTime {
    time: f64,
    frame: Option<Instant>,
    target: f64,
    /// Seconds since the game's own time last moved.
    idle: f64,
}

impl SmoothTime {
    pub fn frame(&mut self, target: f64) -> f64 {
        let now = Instant::now();
        let dt = self
            .frame
            .replace(now)
            .map_or(f64::INFINITY, |last| (now - last).as_secs_f64());
        self.advance(target, dt)
    }

    fn advance(&mut self, target: f64, dt: f64) -> f64 {
        self.idle = if target == self.target { self.idle + dt } else { 0.0 };
        self.target = target;
        let error = target - self.time;
        if dt > 0.25 || error.abs() > 4.0 {
            self.time = target;
        } else if self.idle < 0.1 {
            // At most 8 ticks/s of correction against 20 ticks/s of motion: never backwards.
            self.time += dt * 20.0 + error * (dt * 2.0);
        }
        self.time
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Largest frame-to-frame deviation from steady motion, in ticks, at 144 FPS.
    fn worst(position: impl FnMut(f64) -> f64) -> f64 {
        let at: Vec<f64> = (0..1440).map(|i| i as f64 / 144.0).map(position).collect();
        at.windows(2)
            .skip(288)
            .map(|w| (w[1] - w[0] - 20.0 / 144.0).abs())
            .fold(0.0, f64::max)
    }

    #[test]
    fn server_motion_is_even_when_ticks_jitter() {
        // A machine moving one unit per tick, ticks landing up to 6ms late.
        let jitter = |n: i64| 0.013 + n as f64 * 0.05 + (n * 7 % 4) as f64 * 0.002;
        let mut clock = ServerClock::default();
        let mut ticks = 0;
        let smooth = worst(|now| {
            while jitter(ticks) <= now {
                clock.tick_at(jitter(ticks));
                ticks += 1;
            }
            ticks as f64 - 1.0 + f64::from(clock.partial_at(now))
        });
        // The old way: the client's partial tick, a quarter tick out of phase.
        let mut ticks = 0;
        let old = worst(|now| {
            while jitter(ticks) <= now {
                ticks += 1;
            }
            ticks as f64 - 1.0 + (now * 20.0).fract()
        });
        assert!(old > 0.5, "{old}");
        assert!(smooth < 0.15, "{smooth}");
    }

    #[test]
    fn a_stopped_server_holds_the_last_state() {
        let mut clock = ServerClock::default();
        for n in 0..50 {
            clock.tick_at(f64::from(n) * 0.05);
        }
        assert_eq!(clock.partial_at(60.0), 1.0);
        clock.tick_at(60.0);
        assert!(clock.partial_at(60.001) < 0.1);
    }

    #[test]
    fn game_time_corrections_do_not_show_and_pausing_stops() {
        let mut clock = SmoothTime::default();
        clock.advance(1000.0, f64::INFINITY);
        let dt = 1.0 / 144.0;
        let mut previous = 1000.0;
        for i in 1..1440 {
            // Once a second the server pulls the client's clock back or forward a tick.
            let step = f64::from((i / 144) % 2);
            let now = clock.advance(1000.0 + f64::from(i) * dt * 20.0 + step, dt);
            assert!((now - previous - dt * 20.0).abs() < 0.02, "frame {i}");
            previous = now;
        }
        let paused = clock.target;
        for _ in 0..144 {
            clock.advance(paused, dt);
        }
        let held = clock.time;
        assert_eq!(clock.advance(paused, dt), held);
        assert_eq!(clock.advance(50.0, dt), 50.0);
    }
}
