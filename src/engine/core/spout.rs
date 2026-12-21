// Copyright (c) The Create Team / The Creators of Create
// Copyright (c) 2026 create-horizon contributors
// SPDX-License-Identifier: MIT

//! SpoutBlockEntity, FillingBySpout, GenericItemFilling and SpoutRenderer rules
//! from Create 6.0.10.

use crate::fluid_transport::Fluid;
use crate::placement::Direction;

/// Internal buffer capacity in millibuckets (`SpoutBlockEntity.TANK_CAPACITY`).
pub const TANK_CAPACITY: u32 = 1_000;

/// Total ticks for one spout filling cycle (`SpoutBlockEntity.FILLING_TIME`).
pub const FILLING_TIME: u32 = 20;

/// Countdown tick at which the fluid is consumed and the item is converted.
/// In Create, `processingTicks` counts down from 20 to 0 and triggers at 5.
pub const ACTION_TICK: u32 = 5;

/// Vertical offset from the spout block to the target Depot or Belt below it.
pub const TARGET_OFFSET_Y: i32 = -2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FluidAmount {
    pub fluid: Fluid,
    pub amount: u32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FillingRecipe {
    pub input_item: String,
    pub fluid: Fluid,
    pub fluid_amount: u32,
    pub output_item: String,
    /// Optional potion ID when producing `minecraft:potion` (e.g. `"minecraft:water"`).
    pub output_potion: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpoutAction {
    /// No valid recipe or insufficient fluid; item can pass freely on a belt.
    Pass,
    /// Spout is actively filling; hold the item in place on the belt/depot.
    Hold {
        processing_ticks: u32,
        stream_active: bool,
    },
    /// Spout reached `ACTION_TICK` and produced the filled output.
    Complete {
        output_item: String,
        output_potion: Option<String>,
        fluid: Fluid,
        fluid_consumed: u32,
        processing_ticks: u32,
    },
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SpoutState {
    pub tank: Option<FluidAmount>,
    pub processing_ticks: u32,
}

impl SpoutState {
    /// Spouts accept pipe connections on top and all four horizontal sides,
    /// never on the bottom nozzle face.
    pub fn accepts_pipe(side: Direction) -> bool {
        side != Direction::Down
    }

    pub fn fluid(&self) -> Option<Fluid> {
        self.tank.filter(|t| t.amount > 0).map(|t| t.fluid)
    }

    pub fn amount(&self) -> u32 {
        self.tank.map_or(0, |t| t.amount)
    }

    /// Fill the internal 1000 mB buffer. Returns the amount accepted.
    pub fn fill(&mut self, fluid: Fluid, amount: u32, simulate: bool) -> u32 {
        if amount == 0 {
            return 0;
        }
        let current = match self.tank {
            Some(existing) if existing.amount > 0 => {
                if existing.fluid != fluid {
                    return 0;
                }
                existing.amount
            }
            _ => 0,
        };
        let accepted = amount.min(TANK_CAPACITY.saturating_sub(current));
        if !simulate && accepted > 0 {
            self.tank = Some(FluidAmount {
                fluid,
                amount: current + accepted,
            });
        }
        accepted
    }

    /// Spout tanks cannot be drained externally by pipes (`SmartFluidTankBehaviour` input-only).
    pub fn drain_external(&mut self, _max_amount: u32, _simulate: bool) -> Option<FluidAmount> {
        None
    }

    /// Consume fluid internally when a filling operation completes.
    fn consume_internal(&mut self, amount: u32) -> Option<Fluid> {
        let tank = self.tank?;
        if tank.amount < amount || amount == 0 {
            return None;
        }
        let fluid = tank.fluid;
        let remaining = tank.amount - amount;
        self.tank = (remaining > 0).then_some(FluidAmount {
            fluid,
            amount: remaining,
        });
        Some(fluid)
    }

    /// Comparator signal strength (0..=15) based on internal tank fill fraction.
    pub fn comparator(&self) -> i32 {
        let amt = self.amount();
        if amt == 0 {
            return 0;
        }
        1 + ((amt.saturating_mul(14)) / TANK_CAPACITY) as i32
    }

    /// Advance the spout by one server tick against an item on the Depot or Belt
    /// two blocks below. Returns the action the caller should apply to the target.
    pub fn tick(
        &mut self,
        target_item: Option<&str>,
        custom_recipes: &[FillingRecipe],
    ) -> SpoutAction {
        // Finish the post-action retraction animation (ticks 4..=1 -> 0) even if the
        // target item already moved away on a belt.
        if self.processing_ticks > 0 && self.processing_ticks < ACTION_TICK {
            self.processing_ticks -= 1;
            return SpoutAction::Pass;
        }

        let Some(item_id) = target_item else {
            self.processing_ticks = 0;
            return SpoutAction::Pass;
        };

        let Some(tank) = self.tank.filter(|t| t.amount > 0) else {
            self.processing_ticks = 0;
            return SpoutAction::Pass;
        };

        let Some(recipe) = find_filling_recipe(item_id, tank.fluid, tank.amount, custom_recipes)
        else {
            self.processing_ticks = 0;
            return SpoutAction::Pass;
        };

        if self.processing_ticks == 0 {
            self.processing_ticks = FILLING_TIME;
            return SpoutAction::Hold {
                processing_ticks: self.processing_ticks,
                stream_active: is_stream_active(self.processing_ticks),
            };
        }

        self.processing_ticks -= 1;

        if self.processing_ticks == ACTION_TICK {
            if let Some(fluid) = self.consume_internal(recipe.fluid_amount) {
                return SpoutAction::Complete {
                    output_item: recipe.output_item,
                    output_potion: recipe.output_potion,
                    fluid,
                    fluid_consumed: recipe.fluid_amount,
                    processing_ticks: self.processing_ticks,
                };
            }
            self.processing_ticks = 0;
            return SpoutAction::Pass;
        }

        SpoutAction::Hold {
            processing_ticks: self.processing_ticks,
            stream_active: is_stream_active(self.processing_ticks),
        }
    }

    /// Convenience helper for belt-transported stacks: splits 1 item to fill while
    /// preserving any remaining count in the stack.
    pub fn tick_belt_stack(
        &mut self,
        item_id: &str,
        item_count: u32,
        custom_recipes: &[FillingRecipe],
    ) -> (SpoutAction, u32) {
        if item_count == 0 {
            self.processing_ticks = 0;
            return (SpoutAction::Pass, 0);
        }
        let action = self.tick(Some(item_id), custom_recipes);
        let remainder = match &action {
            SpoutAction::Complete { .. } => item_count.saturating_sub(1),
            _ => item_count,
        };
        (action, remainder)
    }
}

/// Whether the vertical fluid stream is visible between the spout nozzle and
/// the item below (matches `SpoutRenderer`: active during ticks 5..=15).
pub fn is_stream_active(processing_ticks: u32) -> bool {
    (ACTION_TICK..=15).contains(&processing_ticks)
}

/// Nozzle compression factor in `[0.0, 1.0]` for `SpoutRenderer` partial models
/// (`spout/top`, `spout/middle`, `spout/bottom`).
pub fn nozzle_squeeze(processing_ticks: u32, partial_tick: f32) -> f32 {
    if processing_ticks == 0 {
        return 0.0;
    }
    let pt = partial_tick.clamp(0.0, 1.0);
    let ticks = (processing_ticks as f32 - pt).max(0.0);
    // Create's SpoutRenderer uses a sine wave peaking around the middle of the cycle.
    let progress = (ticks / FILLING_TIME as f32).clamp(0.0, 1.0);
    (progress * std::f32::consts::PI).sin().clamp(0.0, 1.0)
}

/// Match a filling operation: first checks custom/datapack recipes, then Create's
/// built-in `create:filling` recipes, then `GenericItemFilling` (buckets & bottles).
pub fn find_filling_recipe(
    item_id: &str,
    fluid: Fluid,
    available_amount: u32,
    custom_recipes: &[FillingRecipe],
) -> Option<FillingRecipe> {
    if let Some(found) = custom_recipes
        .iter()
        .find(|r| r.input_item == item_id && r.fluid == fluid && r.fluid_amount <= available_amount)
    {
        return Some(found.clone());
    }

    if let Some(stock) = stock_filling_recipe(item_id, fluid)
        && stock.fluid_amount <= available_amount
    {
        return Some(stock);
    }

    if let Some(generic) = generic_item_filling(item_id, fluid)
        && generic.fluid_amount <= available_amount
    {
        return Some(generic);
    }

    None
}

/// Stock Create 6.0.10 `data/create/recipe/filling/*.json` recipes for fluids
/// currently supported by the Horizon port.
pub fn stock_filling_recipe(item_id: &str, fluid: Fluid) -> Option<FillingRecipe> {
    match (item_id, fluid) {
        ("minecraft:dirt", Fluid::Water) => Some(FillingRecipe {
            input_item: "minecraft:dirt".to_owned(),
            fluid: Fluid::Water,
            fluid_amount: 500,
            output_item: "minecraft:grass_block".to_owned(),
            output_potion: None,
        }),
        ("minecraft:glass_bottle", Fluid::Honey) => Some(FillingRecipe {
            input_item: "minecraft:glass_bottle".to_owned(),
            fluid: Fluid::Honey,
            fluid_amount: 250,
            output_item: "minecraft:honey_bottle".to_owned(),
            output_potion: None,
        }),
        ("create:blaze_cake_base", Fluid::Lava) => Some(FillingRecipe {
            input_item: "create:blaze_cake_base".to_owned(),
            fluid: Fluid::Lava,
            fluid_amount: 250,
            output_item: "create:blaze_cake".to_owned(),
            output_potion: None,
        }),
        ("minecraft:sweet_berries", Fluid::Chocolate) => Some(FillingRecipe {
            input_item: "minecraft:sweet_berries".to_owned(),
            fluid: Fluid::Chocolate,
            fluid_amount: 250,
            output_item: "create:chocolate_glazed_berries".to_owned(),
            output_potion: None,
        }),
        ("minecraft:apple", Fluid::Honey) => Some(FillingRecipe {
            input_item: "minecraft:apple".to_owned(),
            fluid: Fluid::Honey,
            fluid_amount: 250,
            output_item: "create:honeyed_apple".to_owned(),
            output_potion: None,
        }),
        _ => None,
    }
}

/// Vanilla container filling (`GenericItemFilling`) for buckets and glass bottles.
pub fn generic_item_filling(item_id: &str, fluid: Fluid) -> Option<FillingRecipe> {
    match (item_id, fluid) {
        ("minecraft:bucket", Fluid::Water) => Some(FillingRecipe {
            input_item: "minecraft:bucket".to_owned(),
            fluid: Fluid::Water,
            fluid_amount: 1_000,
            output_item: "minecraft:water_bucket".to_owned(),
            output_potion: None,
        }),
        ("minecraft:bucket", Fluid::Lava) => Some(FillingRecipe {
            input_item: "minecraft:bucket".to_owned(),
            fluid: Fluid::Lava,
            fluid_amount: 1_000,
            output_item: "minecraft:lava_bucket".to_owned(),
            output_potion: None,
        }),
        ("minecraft:glass_bottle", Fluid::Water) => Some(FillingRecipe {
            input_item: "minecraft:glass_bottle".to_owned(),
            fluid: Fluid::Water,
            fluid_amount: 250,
            output_item: "minecraft:potion".to_owned(),
            output_potion: Some("minecraft:water".to_owned()),
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tank_accepts_matching_fluid_up_to_capacity_and_blocks_external_drain() {
        let mut spout = SpoutState::default();
        assert!(SpoutState::accepts_pipe(Direction::Up));
        assert!(SpoutState::accepts_pipe(Direction::North));
        assert!(!SpoutState::accepts_pipe(Direction::Down));

        assert_eq!(spout.fill(Fluid::Water, 600, true), 600);
        assert_eq!(spout.amount(), 0);

        assert_eq!(spout.fill(Fluid::Water, 600, false), 600);
        assert_eq!(spout.fill(Fluid::Lava, 100, false), 0);
        assert_eq!(spout.fill(Fluid::Water, 700, false), 400);
        assert_eq!(spout.amount(), TANK_CAPACITY);
        assert_eq!(spout.comparator(), 15);
        assert_eq!(spout.drain_external(500, false), None);
    }

    #[test]
    fn full_spout_lifecycle_completes_at_action_tick_and_retracts() {
        let mut spout = SpoutState::default();
        spout.fill(Fluid::Water, 1_000, false);

        // First tick starts the 20-tick cycle.
        assert_eq!(
            spout.tick(Some("minecraft:dirt"), &[]),
            SpoutAction::Hold {
                processing_ticks: 20,
                stream_active: false,
            }
        );

        // Countdown from 20 down to 6 holds the item.
        for expected in (6..20).rev() {
            assert_eq!(
                spout.tick(Some("minecraft:dirt"), &[]),
                SpoutAction::Hold {
                    processing_ticks: expected,
                    stream_active: is_stream_active(expected),
                }
            );
        }

        // Tick 5 applies the recipe and consumes 500 mB water.
        assert_eq!(
            spout.tick(Some("minecraft:dirt"), &[]),
            SpoutAction::Complete {
                output_item: "minecraft:grass_block".to_owned(),
                output_potion: None,
                fluid: Fluid::Water,
                fluid_consumed: 500,
                processing_ticks: ACTION_TICK,
            }
        );
        assert_eq!(spout.amount(), 500);

        // Ticks 4..=0 retract the nozzle without holding the converted item.
        for _ in 0..ACTION_TICK {
            assert_eq!(
                spout.tick(Some("minecraft:grass_block"), &[]),
                SpoutAction::Pass
            );
        }
        assert_eq!(spout.processing_ticks, 0);
    }

    #[test]
    fn generic_bucket_and_bottle_filling_respects_fluid_amounts() {
        assert_eq!(
            find_filling_recipe("minecraft:bucket", Fluid::Water, 999, &[]),
            None
        );
        let bucket = find_filling_recipe("minecraft:bucket", Fluid::Water, 1_000, &[]).unwrap();
        assert_eq!(bucket.output_item, "minecraft:water_bucket");

        let bottle = find_filling_recipe("minecraft:glass_bottle", Fluid::Water, 250, &[]).unwrap();
        assert_eq!(bottle.output_item, "minecraft:potion");
        assert_eq!(bottle.output_potion.as_deref(), Some("minecraft:water"));

        let honey = find_filling_recipe("minecraft:glass_bottle", Fluid::Honey, 250, &[]).unwrap();
        assert_eq!(honey.output_item, "minecraft:honey_bottle");
    }

    #[test]
    fn nozzle_squeeze_peaks_mid_cycle_and_zeroes_when_idle() {
        assert_eq!(nozzle_squeeze(0, 0.0), 0.0);
        let mid = nozzle_squeeze(10, 0.0);
        let edge = nozzle_squeeze(19, 0.0);
        assert!(mid > 0.99);
        assert!(edge < mid);
    }
}
