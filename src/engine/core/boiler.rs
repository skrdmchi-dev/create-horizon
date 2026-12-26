// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! `BoilerData`, and the rules of `SteamEngineBlockEntity` and `PoweredShaftBlockEntity`.

const SAMPLE_RATE: u32 = 5;
const WATER_PER_LEVEL: i32 = 10;
const PASSIVE_EFFICIENCY: f32 = 1.0 / 8.0;
pub const MAX_LEVEL: i32 = 18;

/// What a tank becomes while an engine or whistle sits on it.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Boiler {
    /// Water that came in since the last sample, in mB.
    gathered: u32,
    samples: [f32; 10],
    wait: u32,
    index: usize,
    pub passive: bool,
    pub heat: i32,
    /// In mB per tick.
    pub supply: f32,
    pub engines: u32,
    pub whistles: u32,
}

/// `BoilerHeaters`: None gives no heat, `Some(0)` a little.
pub fn burner_heat(level: &str) -> Option<i32> {
    match level {
        "none" => None,
        "seething" => Some(2),
        "fading" | "kindled" => Some(1),
        _ => Some(0),
    }
}

impl Boiler {
    pub fn active(&self) -> bool {
        self.engines + self.whistles > 0
    }

    /// `BoilerFluidHandler.fill`: it takes all the water it is given.
    pub fn fill(&mut self, amount: u32) {
        self.gathered = self.gathered.saturating_add(amount);
    }

    /// `updateTemperature`: `below` is the heat of every block under the tank.
    pub fn warm(&mut self, below: impl IntoIterator<Item = Option<i32>>) {
        (self.passive, self.heat) = (false, 0);
        for heat in below.into_iter().flatten() {
            if heat == 0 {
                self.passive = true;
            } else {
                self.heat += heat;
            }
        }
        self.passive &= self.heat == 0;
    }

    /// One tick's sampling. True: the supply was measured anew.
    pub fn sample(&mut self, creative: bool) -> bool {
        self.wait = self.wait.saturating_sub(1);
        if self.wait > 0 {
            return false;
        }
        self.wait = SAMPLE_RATE;
        self.samples[self.index] = self.gathered as f32 / SAMPLE_RATE as f32;
        self.supply = self.supply.max(self.samples[self.index]);
        self.index = (self.index + 1) % self.samples.len();
        self.gathered = 0;
        if self.index == 0 {
            self.supply = self.samples.iter().copied().fold(0.0, f32::max);
        }
        if creative {
            self.supply = (WATER_PER_LEVEL * 20) as f32;
        }
        true
    }

    /// `read`: every sample starts at the saved supply.
    pub fn restore(supply: f32, heat: i32, passive: bool, engines: u32) -> Self {
        Self { samples: [supply.trunc(); 10], supply, heat, passive, engines, ..Self::default() }
    }

    /// `clear`
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// `getMaxHeatLevelForBoilerSize`; `size` is the number of tank blocks.
    pub fn for_size(size: i32) -> i32 {
        (size / 4).min(MAX_LEVEL)
    }

    /// `getMaxHeatLevelForWaterSupply`
    pub fn for_water(&self) -> i32 {
        (self.supply.ceil() as i32 / WATER_PER_LEVEL).min(MAX_LEVEL)
    }

    pub fn is_passive(&self, size: i32) -> bool {
        self.passive && Self::for_size(size) > 0 && self.for_water() > 0
    }

    pub fn level(&self, size: i32) -> i32 {
        self.heat.min(self.for_water()).min(Self::for_size(size))
    }

    /// `getEngineEfficiency`, clamped as the engine does.
    pub fn efficiency(&self, size: i32) -> f32 {
        if self.engines == 0 {
            return 0.0;
        }
        let engines = self.engines as f32;
        if self.is_passive(size) {
            return PASSIVE_EFFICIENCY / engines;
        }
        (self.level(size) as f32 / engines).clamp(0.0, 1.0)
    }

    /// Where the needle goes.
    pub fn gauge(&self, size: i32) -> f32 {
        match Self::for_size(size) {
            _ if self.is_passive(size) => PASSIVE_EFFICIENCY,
            0 => 0.0,
            most => self.level(size) as f32 / most as f32,
        }
    }

    /// `barComponent`'s five runs of bars: dark green, green, dark green, dark red, dark gray.
    pub fn bars(&self, size: i32, value: i32) -> [i32; 5] {
        let heat = if self.passive { 1 } else { self.heat };
        let (water, room) = (self.for_water(), Self::for_size(size));
        let (low, high) = (heat.min(water).min(room), heat.max(water).max(room));
        [
            (low - 1).max(0),
            i32::from(low > 0),
            (value - low).max(0),
            (high - value).max(0),
            (MAX_LEVEL - high).min((high / 5 + 1) * 5 - high).max(0),
        ]
    }
}

/// `PoweredShaftBlockEntity.getSpeedModifier`
pub fn speed_modifier(efficiency: f32) -> i32 {
    1 + if efficiency >= 1.0 { 3 } else { ((efficiency * 4.0).floor() as i32).min(2) }
}

/// Speed, and stress capacity per RPM. `per_rpm` is the engine's `BlockStressValues` capacity.
pub fn output(direction: i32, efficiency: f32, per_rpm: f32) -> (f32, f32) {
    let capacity = efficiency * per_rpm;
    if capacity <= 0.0 {
        return (0.0, 0.0);
    }
    let modifier = speed_modifier(efficiency);
    ((direction * 16 * modifier) as f32, capacity / modifier as f32)
}

/// `conveyedSpeedLevel`. `facing` points from the tank to the shaft; for an engine on a floor or
/// a ceiling it is the block's own `facing`. `convertToDirection` turns it round towards the
/// north, west and down.
pub fn direction(facing: [i32; 3], shaft_axis: char, efficiency: f32, counter_clockwise: bool) -> i32 {
    let positive = facing.iter().sum::<i32>() > 0;
    let mut way = if efficiency == 0.0 || shaft_axis == 'y' || positive { 1 } else { -1 };
    if shaft_axis == 'z' {
        way = -way;
    }
    if counter_clockwise { -way } else { way }
}

/// The piston's height and the linkage's turn, both for the shaft's `angle` in radians.
pub fn crank(angle: f32) -> (f32, f32) {
    let (arm, rod) = (6.0 / 16.0, 14.0 / 16.0);
    let piston = arm * angle.sin() - (rod * rod - arm * arm * angle.cos().powi(2)).sqrt();
    let distance = (piston - arm * angle.sin()).abs();
    let turn = (distance / rod).min(1.0).acos() * if angle.cos() >= 0.0 { 1.0 } else { -1.0 };
    (piston, turn)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fed(water: u32, heat: i32, engines: u32) -> Boiler {
        let mut b = Boiler { heat, engines, ..Boiler::default() };
        for _ in 0..60 {
            b.fill(water);
            b.sample(false);
        }
        b
    }

    #[test]
    fn a_level_needs_heat_water_and_room() {
        assert_eq!(fed(10, 1, 1).level(4), 1);
        assert_eq!(fed(9, 1, 1).level(4), 0);
        assert_eq!(fed(10, 1, 1).level(3), 0);
        assert_eq!(fed(180, 18, 9).level(72), 18);
        assert_eq!(fed(500, 36, 9).level(200), 18);
        assert_eq!(fed(180, 0, 9).level(72), 0);
    }

    #[test]
    fn engines_share_the_level() {
        assert_eq!(fed(20, 2, 2).efficiency(8), 1.0);
        assert_eq!(fed(20, 2, 4).efficiency(8), 0.5);
        assert_eq!(fed(20, 2, 0).efficiency(8), 0.0);
        let mut b = fed(10, 0, 1);
        b.warm([Some(0), None]);
        assert_eq!(b.efficiency(4), 0.125);
        b.engines = 2;
        assert_eq!(b.efficiency(4), 0.0625);
    }

    #[test]
    fn any_burning_heater_ends_passive_heat() {
        let mut b = Boiler::default();
        b.warm([Some(0), Some(2), Some(1), None]);
        assert_eq!((b.passive, b.heat), (false, 3));
        b.warm([None]);
        assert_eq!((b.passive, b.heat), (false, 0));
        assert_eq!(burner_heat("smouldering"), Some(0));
    }

    #[test]
    fn the_supply_is_the_best_of_ten_samples() {
        let mut b = fed(20, 1, 1);
        assert_eq!(b.supply, 20.0);
        for _ in 0..40 {
            b.sample(false);
        }
        assert_eq!(b.supply, 20.0);
        for _ in 0..60 {
            b.sample(false);
        }
        assert_eq!(b.supply, 0.0);
        while !b.sample(true) {}
        assert_eq!(b.for_water(), 18);
    }

    #[test]
    fn a_full_engine_turns_at_64() {
        assert_eq!(output(1, 1.0, 1024.0), (64.0, 256.0));
        assert_eq!(output(-1, 0.5, 1024.0), (-48.0, 512.0 / 3.0));
        assert_eq!(output(1, 0.125, 1024.0), (16.0, 128.0));
        assert_eq!(output(1, 0.0, 1024.0), (0.0, 0.0));
    }

    #[test]
    fn it_turns_by_the_side_it_is_on() {
        assert_eq!(direction([1, 0, 0], 'y', 1.0, false), 1);
        assert_eq!(direction([-1, 0, 0], 'y', 1.0, false), 1);
        assert_eq!(direction([-1, 0, 0], 'z', 1.0, false), 1);
        assert_eq!(direction([1, 0, 0], 'z', 1.0, false), -1);
        assert_eq!(direction([0, 0, -1], 'x', 1.0, false), -1);
        assert_eq!(direction([0, 0, -1], 'x', 1.0, true), 1);
    }

    #[test]
    fn the_crank_reaches_a_block() {
        let (low, turn) = crank(-std::f32::consts::FRAC_PI_2);
        let (high, _) = crank(std::f32::consts::FRAC_PI_2);
        assert!((low + 20.0 / 16.0).abs() < 1e-5 && (high + 0.5).abs() < 1e-5 && turn.abs() < 1e-3);
    }

    #[test]
    fn the_bars_fill_up_to_the_next_five() {
        let b = fed(20, 3, 1);
        assert_eq!(b.bars(16, 3), [1, 1, 1, 1, 1]);
        assert_eq!(b.bars(16, 2), [1, 1, 0, 2, 1]);
    }
}
