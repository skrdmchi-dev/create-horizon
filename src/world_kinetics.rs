use std::collections::{HashMap, HashSet};

pub use crate::engine::kinetics::{Axis, Kind, Node, Pos, Status};
pub use crate::engine::placement::Direction as Dir;
use crate::belts::{BeltLink, BeltSegment};
use crate::engine::sequenced_gearshift::Context;
use crate::engine::pressing::{PressCycle, PressMode};
use crate::engine::visual::{CrankMotion, FlywheelMotion, speed_dial, stress_dial};

pub fn dir_from_str(s: &str) -> Dir {
    match s {
        "up" => Dir::Up,
        "down" => Dir::Down,
        "south" => Dir::South,
        "east" => Dir::East,
        "west" => Dir::West,
        _ => Dir::North,
    }
}

pub fn axis_from_str(s: &str) -> Axis {
    match s {
        "x" | "east" | "west" => Axis::X,
        "z" | "north" | "south" => Axis::Z,
        _ => Axis::Y,
    }
}

pub fn axis_next(a: Axis) -> Axis {
    match a {
        Axis::X => Axis::Y,
        Axis::Y => Axis::Z,
        Axis::Z => Axis::X,
    }
}

pub fn is_kinetic_block(id: &str) -> bool {
    matches!(
        id,
        "create:cogwheel"
            | "create:large_cogwheel"
            | "create:andesite_encased_cogwheel"
            | "create:brass_encased_cogwheel"
            | "create:andesite_encased_large_cogwheel"
            | "create:brass_encased_large_cogwheel"
            | "create:shaft"
            | "create:andesite_encased_shaft"
            | "create:brass_encased_shaft"
            | "create:water_wheel"
            | "create:large_water_wheel"
            | "create:hand_crank"
            | "create:creative_motor"
            | "create:gearbox"
            | "create:clutch"
            | "create:gearshift"
            | "create:sequenced_gearshift"
            | "create:mechanical_press"
            | "create:mechanical_mixer"
            | "create:mechanical_saw"
            | "create:mechanical_drill"
            | "create:flywheel"
            | "create:crushing_wheel"
            | "create:millstone"
            | "create:deployer"
            | "create:encased_fan"
            | "create:speedometer"
            | "create:stressometer"
            | "create:rotation_speed_controller"
            | "create:mechanical_pump"
            | "create:fluid_valve"
            | crate::hoses::ID
            | "create:mechanical_crafter"
            | "create:mechanical_arm"
            | "create:encased_chain_drive"
            | "create:adjustable_chain_gearshift"
            | "create:mechanical_piston"
            | "create:sticky_mechanical_piston"
            | "create:rope_pulley"
            | "create:mechanical_bearing"
            | "create:clockwork_bearing"
            | "create:gantry_shaft"
            | "create:gantry_carriage"
            | "create:powered_shaft"
            | "create:windmill_bearing"
            | crate::boards::ID
            | crate::fixtures::CLOCK
            | crate::fixtures::SURPRISE_CLOCK
            | crate::conveyor_hooks::ID
            | crate::turntables::ID
    ) || crate::valves::is(id)
}

/// Exact 1:1 `DirectionalAxisKineticBlock.getRotationAxis(BlockState)` (`Create-mc1.21.1-dev`):
/// shaft axis is perpendicular to `facing`, chosen by `axis_along_first`.
pub fn directional_axis(facing: Dir, axis_along_first: bool) -> Axis {
    match facing.axis() {
        Axis::X => if axis_along_first { Axis::Y } else { Axis::Z },
        Axis::Y => if axis_along_first { Axis::X } else { Axis::Z },
        Axis::Z => if axis_along_first { Axis::X } else { Axis::Y },
    }
}

#[derive(Clone, Debug)]
pub struct KineticRecord {
    pub block_id: String,
    pub pos: Pos,
    pub axis: Axis,
    pub facing: Dir,
    pub powered: bool,
    pub top_shaft: bool,
    pub bottom_shaft: bool,
    pub extension: bool,
    pub placed_seq: u64,
    pub source_rpm: f32,
    /// Stress capacity per RPM of a powered shaft.
    pub engine_capacity: f32,
    pub crank_ticks: u32,
    pub crank_motion: CrankMotion,
    pub flywheel_motion: FlywheelMotion,
    pub press_cycle: PressCycle,
    pub press_mode: PressMode,
    pub prev_press_ticks: i32,
    pub mixer: crate::engine::basin::Mixer,
    pub operator: crate::basin_hooks::Operator,
    /// `GaugeBlockEntity.dialState` and its previous tick.
    pub dial: f32,
    pub prev_dial: f32,
    pub rpm: f32,
    /// `KineticBlockEntity.speed`: the same without overstress.
    pub theoretical: f32,
    pub prev_rpm: f32,
    pub speed_burst_ticks: u8,
    pub port_rpms: [f32; 6],
    pub stress_capacity: f32,
    pub stress_used: f32,
    pub status: Status,
    /// Set for `create:belt` segments only.
    pub belt: Option<BeltLink>,
    pub shift: Shift,
}

/// What only gearshifts and chain drives have.
#[derive(Clone, Copy, Debug)]
pub struct Shift {
    /// How a chain drive is joined to its neighbours.
    pub chain: Option<crate::chain_drive::State>,
    /// The analog signal an Adjustable Chain Gearshift goes by.
    pub signal: u8,
    pub signal_changed: bool,
    /// What a Sequenced Gearshift does to its input now, 0 at rest.
    pub modifier: i32,
    /// The side it drives, the one its input isn't on: 1 or -1 along its axis.
    pub output: i32,
    /// `sequenceContext`: how far whatever it drives may turn.
    pub context: Option<Context>,
    /// How far a Valve Handle in use lets things turn.
    pub turn: Option<Context>,
    /// Where the chains of a Chain Conveyor lead.
    pub links: [Option<Pos>; crate::chain_conveyor::MAX_CONNECTIONS],
}

impl Default for Shift {
    fn default() -> Self {
        Self { chain: None, signal: 0, signal_changed: true, modifier: 0, output: -1, context: None, turn: None, links: Default::default() }
    }
}

impl KineticRecord {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        pos: Pos,
        block_id: &str,
        axis: Axis,
        facing: Dir,
        powered: bool,
        top_shaft: bool,
        bottom_shaft: bool,
        extension: bool,
        placed_seq: u64,
    ) -> Self {
        let source_rpm = match block_id {
            "create:creative_motor" => 16.0,
            "create:rotation_speed_controller" => 16.0,
            _ => 0.0,
        };
        Self {
            block_id: block_id.to_owned(),
            pos,
            axis,
            facing,
            powered,
            top_shaft,
            bottom_shaft,
            extension,
            placed_seq,
            source_rpm,
            engine_capacity: 0.0,
            crank_ticks: 0,
            crank_motion: CrankMotion::default(),
            flywheel_motion: FlywheelMotion::default(),
            press_cycle: PressCycle::default(),
            press_mode: PressMode::World,
            prev_press_ticks: 0,
            mixer: Default::default(),
            operator: Default::default(),
            dial: 0.0,
            prev_dial: 0.0,
            rpm: 0.0,
            theoretical: 0.0,
            prev_rpm: 0.0,
            speed_burst_ticks: 0,
            port_rpms: [0.0; 6],
            stress_capacity: 0.0,
            stress_used: 0.0,
            status: Status::Idle,
            belt: None,
            shift: Shift::default(),
        }
    }

    /// `GaugeBlockEntity.tick`. `roll` supplies its two random draws.
    fn tick_dial(&mut self, roll: u32) {
        let target = if self.block_id == "create:speedometer" {
            speed_dial(self.rpm)
        } else {
            stress_dial(
                self.stress_capacity,
                self.stress_used,
                self.status == Status::Overstressed,
            )
        };
        self.prev_dial = self.dial;
        self.dial += (target - self.dial) * 0.125;
        if self.dial > 1.0 && roll >> 31 == 0 {
            self.dial -= (self.dial - 1.0) * ((roll >> 8) & 0xFFFF) as f32 / 65536.0;
        }
    }

    pub fn is_generator(&self) -> bool {
        matches!(
            self.block_id.as_str(),
            "create:creative_motor"
                | "create:hand_crank"
                | "create:water_wheel"
                | "create:large_water_wheel"
                | "create:powered_shaft"
                | "create:windmill_bearing"
        ) || crate::valves::is(&self.block_id)
    }

    /// Build the exact 1:1 `crate::engine::kinetics::Node` for this block.
    pub fn to_engine_node(&self) -> Node {
        if let Some(link) = self.belt {
            return Node {
                pos: self.pos,
                axis: self.axis,
                kind: Kind::Belt {
                    controller: link.controller,
                    index: link.index,
                    pulley: link.pulley,
                    diagonal: link.diagonal,
                },
            };
        }
        let kind = match self.block_id.as_str() {
            "create:creative_motor" => Kind::Motor {
                facing: self.facing.vector(),
                rpm: directed(self.source_rpm, self.facing),
                capacity: 16384.0,
            },
            id if id == "create:hand_crank" || crate::valves::is(id) => Kind::Motor {
                facing: self.facing.opposite().vector(),
                rpm: if self.crank_ticks > 0 {
                    directed(self.source_rpm, self.facing)
                } else {
                    0.0
                },
                capacity: 8.0,
            },
            "create:windmill_bearing" => Kind::Motor {
                facing: self.facing.opposite().vector(),
                rpm: self.source_rpm,
                capacity: crate::engine::contraption::windmill::CAPACITY_PER_RPM,
            },
            "create:water_wheel" => Kind::WaterWheel {
                rpm: self.source_rpm,
                capacity: 32.0,
            },
            "create:large_water_wheel" => Kind::WaterWheel {
                rpm: self.source_rpm,
                capacity: 128.0,
            },
            "create:powered_shaft" => Kind::WaterWheel {
                rpm: self.source_rpm,
                capacity: self.engine_capacity,
            },
            "create:cogwheel" => Kind::Cog { large: false },
            "create:large_cogwheel" => Kind::Cog { large: true },
            "create:andesite_encased_cogwheel" | "create:brass_encased_cogwheel" => {
                Kind::EncasedCog {
                    large: false,
                    top_shaft: self.top_shaft,
                    bottom_shaft: self.bottom_shaft,
                }
            }
            "create:andesite_encased_large_cogwheel" | "create:brass_encased_large_cogwheel" => {
                Kind::EncasedCog {
                    large: true,
                    top_shaft: self.top_shaft,
                    bottom_shaft: self.bottom_shaft,
                }
            }
            // A cogwheel without a shaft, and without impact.
            crate::boards::ID => Kind::EncasedCog { large: false, top_shaft: false, bottom_shaft: false },
            "create:gearbox" => Kind::Gearbox,
            "create:clutch" => Kind::Clutch {
                powered: self.powered,
            },
            "create:gearshift" => Kind::Gearshift {
                powered: self.powered,
            },
            "create:sequenced_gearshift" => Kind::SequencedGearshift {
                modifier: self.shift.modifier as f32,
                output: self.shift.output,
            },
            "create:encased_chain_drive" | "create:adjustable_chain_gearshift" => match self.shift.chain {
                Some(state) => Kind::Chain { state, signal: self.shift.signal },
                None => Kind::Shaft,
            },
            crate::conveyor_hooks::ID => Kind::ChainConveyor { links: self.shift.links },
            "create:mechanical_press" => Kind::Press,
            "create:mechanical_mixer" => Kind::Mixer,
            "create:millstone" => Kind::Millstone,
            "create:mechanical_crafter" => Kind::Crafter,
            "create:mechanical_pump" => Kind::Pump,
            "create:mechanical_arm" => Kind::MechanicalArm,
            "create:crushing_wheel" => Kind::CrushingWheel,
            "create:rotation_speed_controller" => Kind::SpeedController {
                target_rpm: self.source_rpm,
            },
            "create:mechanical_saw" if self.facing.axis() == Axis::Y => Kind::VerticalSaw,
            // The same shaft through the block and the same impact.
            "create:deployer" => Kind::VerticalSaw,
            "create:mechanical_drill" | "create:mechanical_saw" | "create:mechanical_bearing" | "create:clockwork_bearing" => Kind::Consumer {
                facing: self.facing.opposite().vector(),
                impact: 4.0,
            },
            crate::fixtures::CLOCK | crate::fixtures::SURPRISE_CLOCK => Kind::Consumer {
                facing: self.facing.opposite().vector(),
                impact: 1.0,
            },
            crate::turntables::ID => Kind::Consumer { facing: Dir::Down.vector(), impact: 4.0 },
            crate::hoses::ID => Kind::Consumer {
                facing: self.facing.vector(),
                impact: 4.0,
            },
            "create:encased_fan" => Kind::Consumer {
                facing: self.facing.opposite().vector(),
                impact: 2.0,
            },
            "create:mechanical_piston" | "create:sticky_mechanical_piston" | "create:rope_pulley" => Kind::LinearActuator,
            "create:gantry_shaft" => Kind::GantryShaft { facing: self.facing, powered: self.powered },
            "create:gantry_carriage" => Kind::GantryCarriage { facing: self.facing },
            _ => Kind::Shaft,
        };
        let axis = match self.block_id.as_str() {
            "create:mechanical_mixer" | "create:millstone" | "create:mechanical_arm" => Axis::Y,
            _ => self.axis,
        };
        Node {
            pos: self.pos,
            axis,
            kind,
        }
    }

    pub fn port_speed(&self, d: Dir) -> f32 {
        self.port_rpms[d as usize]
    }
}

#[derive(Default)]
pub struct KineticWorld {
    pub nodes: HashMap<Pos, KineticRecord>,
    pub dirty: bool,
    pub next_seq: u64,
    pub pending_breaks: Vec<Pos>,
    next_dial_roll: u32,
}

impl KineticWorld {
    #[allow(clippy::too_many_arguments)]
    pub fn set_block(
        &mut self,
        pos: Pos,
        block_id: &str,
        axis_prop: Option<&str>,
        facing_prop: Option<&str>,
        powered_prop: Option<&str>,
        top_shaft_prop: Option<&str>,
        bottom_shaft_prop: Option<&str>,
    ) {
        self.set_block_ext(
            pos,
            block_id,
            axis_prop,
            facing_prop,
            powered_prop,
            top_shaft_prop,
            bottom_shaft_prop,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_block_ext(
        &mut self,
        pos: Pos,
        block_id: &str,
        axis_prop: Option<&str>,
        facing_prop: Option<&str>,
        powered_prop: Option<&str>,
        top_shaft_prop: Option<&str>,
        bottom_shaft_prop: Option<&str>,
        extension_prop: Option<&str>,
    ) {
        self.set_block_full(
            pos,
            block_id,
            axis_prop,
            facing_prop,
            powered_prop,
            top_shaft_prop,
            bottom_shaft_prop,
            extension_prop,
            None,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn set_block_full(
        &mut self,
        pos: Pos,
        block_id: &str,
        axis_prop: Option<&str>,
        facing_prop: Option<&str>,
        powered_prop: Option<&str>,
        top_shaft_prop: Option<&str>,
        bottom_shaft_prop: Option<&str>,
        extension_prop: Option<&str>,
        axis_along_first_prop: Option<&str>,
    ) {
        if is_kinetic_block(block_id) {
            let facing = match facing_prop {
                Some(f) => dir_from_str(f),
                None => match axis_prop {
                    Some("x") => Dir::East,
                    Some("z") => Dir::South,
                    _ => Dir::Up,
                },
            };
            // Everything here goes by the side its shaft is on.
            let facing = if block_id == crate::hoses::ID { crate::hose_hooks::shaft_side(facing) } else { facing };
            let along_first = axis_along_first_prop == Some("true");
            let axis = match block_id {
                "create:mechanical_mixer" | "create:millstone" | "create:mechanical_arm" => {
                    Axis::Y
                }
                "create:mechanical_piston"
                | "create:sticky_mechanical_piston"
                | "create:deployer"
                | "create:gantry_carriage"
                | "create:fluid_valve"
                | "create:stressometer"
                | "create:speedometer" => directional_axis(facing, along_first),
                "create:mechanical_saw" if facing.axis() == Axis::Y => {
                    directional_axis(facing, along_first)
                }
                _ => match axis_prop {
                    Some(a) => axis_from_str(a),
                    None => facing.axis(),
                },
            };
            let powered = powered_prop == Some("true");
            let top_shaft = top_shaft_prop != Some("false");
            let bottom_shaft = bottom_shaft_prop != Some("false");
            let extension = extension_prop == Some("true");

            if let Some(existing) = self.nodes.get_mut(&pos) {
                if existing.block_id == block_id {
                    if existing.axis != axis
                        || existing.facing != facing
                        || existing.powered != powered
                        || existing.top_shaft != top_shaft
                        || existing.bottom_shaft != bottom_shaft
                        || existing.extension != extension
                    {
                        existing.axis = axis;
                        existing.facing = facing;
                        existing.powered = powered;
                        existing.top_shaft = top_shaft;
                        existing.bottom_shaft = bottom_shaft;
                        existing.extension = extension;
                        self.dirty = true;
                    }
                    return;
                }
            }
            self.next_seq = self.next_seq.wrapping_add(1);
            let seq = self.next_seq;
            self.nodes.insert(
                pos,
                KineticRecord::new(
                    pos,
                    block_id,
                    axis,
                    facing,
                    powered,
                    top_shaft,
                    bottom_shaft,
                    extension,
                    seq,
                ),
            );
            self.dirty = true;
        } else if self.nodes.remove(&pos).is_some() {
            self.dirty = true;
        }
    }

    /// Registers one belt segment. Belts are not in `is_kinetic_block`: a segment only joins the
    /// graph once its whole chain is known.
    pub fn set_belt(&mut self, pos: Pos, segment: BeltSegment, link: BeltLink) {
        let axis = segment.rotation_axis();
        if let Some(rec) = self.nodes.get(&pos) {
            if rec.belt == Some(link) && rec.axis == axis && rec.facing == segment.facing {
                return;
            }
        }
        self.next_seq = self.next_seq.wrapping_add(1);
        let mut rec = KineticRecord::new(
            pos,
            "create:belt",
            axis,
            segment.facing,
            false,
            true,
            true,
            false,
            self.next_seq,
        );
        rec.belt = Some(link);
        self.nodes.insert(pos, rec);
        self.dirty = true;
    }

    pub fn mark_dirty(&mut self) {
        self.dirty = true;
    }

    pub fn crank(&mut self, pos: Pos, reverse: bool) -> Option<f32> {
        let rec = self.nodes.get_mut(&pos)?;
        if rec.block_id != "create:hand_crank" {
            return None;
        }
        rec.source_rpm = if reverse { -32.0 } else { 32.0 };
        // `HandCrankBlockEntity.turn`: `inUse = 10`; a held button renews it every 4 ticks.
        rec.crank_ticks = 10;
        self.dirty = true;
        Some(rec.source_rpm)
    }

    pub fn set_motor_rpm(&mut self, pos: Pos, rpm: f32) -> Option<f32> {
        let rec = self.nodes.get_mut(&pos)?;
        if !matches!(
            rec.block_id.as_str(),
            "create:creative_motor" | "create:rotation_speed_controller"
        ) {
            return None;
        }
        rec.source_rpm = rpm.round().clamp(-256.0, 256.0);
        self.dirty = true;
        Some(rec.source_rpm)
    }

    /// Adjust Creative Motor or Speed Controller RPM with clean Create snapping.
    pub fn adjust_motor_rpm(&mut self, pos: Pos, step: f32, snap_to_step: bool) -> Option<f32> {
        let rec = self.nodes.get_mut(&pos)?;
        if !matches!(
            rec.block_id.as_str(),
            "create:creative_motor" | "create:rotation_speed_controller"
        ) {
            return None;
        }
        let next = if snap_to_step && step.abs() >= 2.0 {
            let s = step.abs();
            if step > 0.0 {
                ((rec.source_rpm / s).floor() + 1.0) * s
            } else {
                ((rec.source_rpm / s).ceil() - 1.0) * s
            }
        } else {
            rec.source_rpm + step
        };
        rec.source_rpm = next.round().clamp(-256.0, 256.0);
        self.dirty = true;
        Some(rec.source_rpm)
    }

    pub fn reverse_motor(&mut self, pos: Pos) -> Option<f32> {
        let rec = self.nodes.get_mut(&pos)?;
        if !matches!(
            rec.block_id.as_str(),
            "create:creative_motor" | "create:rotation_speed_controller"
        ) {
            return None;
        }
        rec.source_rpm = -rec.source_rpm;
        self.dirty = true;
        Some(rec.source_rpm)
    }

    /// `WindmillBearingBlockEntity.updateGeneratedRotation`
    pub fn set_windmill_rpm(&mut self, pos: Pos, rpm: f32) {
        if let Some(rec) = self.nodes.get_mut(&pos).filter(|r| r.source_rpm != rpm) {
            rec.source_rpm = rpm;
            self.dirty = true;
        }
    }

    /// `PoweredShaftBlockEntity.updateGeneratedRotation`
    pub fn set_engine_output(&mut self, pos: Pos, rpm: f32, capacity: f32) {
        let rec = self.nodes.get_mut(&pos).filter(|r| r.block_id == "create:powered_shaft");
        if let Some(rec) = rec.filter(|r| (r.source_rpm, r.engine_capacity) != (rpm, capacity)) {
            (rec.source_rpm, rec.engine_capacity) = (rpm, capacity);
            self.dirty = true;
        }
    }

    /// Set Water Wheel / Large Water Wheel RPM using exact Create `waterwheel::rpm(score, large)`.
    pub fn set_water_wheel_flow(&mut self, pos: Pos, flow_score: i32) {
        if let Some(rec) = self.nodes.get_mut(&pos) {
            let large = match rec.block_id.as_str() {
                "create:water_wheel" => false,
                "create:large_water_wheel" => true,
                _ => return,
            };
            let target = crate::engine::waterwheel::rpm(flow_score, large);
            if (rec.source_rpm - target).abs() > 0.01 {
                rec.source_rpm = target;
                self.dirty = true;
            }
        }
    }

    /// Tick Hand Crank timers, CrankMotion, FlywheelMotion, and recompute dirty networks.
    /// Returns any newly broken block positions (over-speed > 256 RPM or conflicting rotation).
    pub fn tick_sources(&mut self) -> Vec<Pos> {
        for rec in self.nodes.values_mut() {
            if rec.speed_burst_ticks > 0 {
                rec.speed_burst_ticks -= 1;
            }
            // Every tick, running or not, or a stopped machine would replay its last step.
            rec.prev_press_ticks = rec.press_cycle.ticks;
            if matches!(rec.block_id.as_str(), "create:speedometer" | "create:stressometer") {
                rec.tick_dial(self.next_dial_roll);
                self.next_dial_roll = self
                    .next_dial_roll
                    .wrapping_mul(1_664_525)
                    .wrapping_add(1_013_904_223);
            }
            if rec.block_id == "create:hand_crank" || crate::valves::is(&rec.block_id) {
                if rec.crank_ticks > 0 {
                    rec.crank_ticks -= 1;
                    if rec.crank_ticks == 0 {
                        rec.source_rpm = 0.0;
                        rec.shift.turn = None;
                        self.dirty = true;
                    }
                }
                rec.crank_motion.tick(rec.rpm);
            } else if rec.block_id == "create:flywheel" {
                rec.flywheel_motion.tick(rec.rpm);
            }
        }
        if self.dirty {
            self.recompute();
            self.dirty = false;
        }
        std::mem::take(&mut self.pending_breaks)
    }

    /// Solve every connected kinetic network using the exact 1:1 `crate::engine::kinetics::solve`.
    /// Exactly like Create 6.0.10 `RotationPropagator`, any block forced above `256 RPM`
    /// (`Status::TooFast`) or creating a rotational conflict (`ConflictingSources` /
    /// `InconsistentCycle`) pops off & breaks instead of deadlocking the entire network at 0 RPM!
    pub fn recompute(&mut self) {
        for rec in self.nodes.values_mut() {
            rec.prev_rpm = rec.rpm;
        }
        for _pass in 0..8 {
            for rec in self.nodes.values_mut() {
                rec.rpm = 0.0;
                rec.theoretical = 0.0;
                rec.port_rpms = [0.0; 6];
                rec.stress_capacity = 0.0;
                rec.stress_used = 0.0;
                rec.status = Status::Idle;
            }

            let engine_nodes: HashMap<Pos, Node> = self
                .nodes
                .iter()
                .map(|(&p, r)| (p, r.to_engine_node()))
                .collect();

            let mut visited: HashSet<(Pos, u8)> = HashSet::new();
            let all_positions: Vec<Pos> = engine_nodes.keys().copied().collect();
            let mut break_this_pass: Vec<Pos> = Vec::new();

            for pos in all_positions {
                if visited.contains(&(pos, 0)) {
                    continue;
                }
                let Some(&start) = engine_nodes.get(&pos) else {
                    continue;
                };
                let net = crate::engine::kinetics::solve(start, |p| engine_nodes.get(&p).copied());
                for &(vpos, vhalf) in &net.vertices {
                    visited.insert((vpos, vhalf));
                }

                match net.status {
                    Status::TooFast => {
                        // Break the offending over-speed block(s) (|speed| > 256 RPM),
                        // preferring the most recently placed non-generator block!
                        let victim = net
                            .theoretical
                            .iter()
                            .filter(|&(_, &spd)| !spd.is_finite() || spd.abs() > 256.01)
                            .filter_map(|(&p, &spd)| {
                                let rec = self.nodes.get(&p)?;
                                Some((!rec.is_generator(), rec.placed_seq, spd.abs(), p))
                            })
                            .max_by(|a, b| {
                                a.0.cmp(&b.0)
                                    .then_with(|| a.1.cmp(&b.1))
                                    .then_with(|| a.2.total_cmp(&b.2))
                            })
                            .map(|(_, _, _, p)| p);
                        if let Some(vp) = victim {
                            break_this_pass.push(vp);
                            continue;
                        }
                    }
                    Status::ConflictingSources | Status::InconsistentCycle => {
                        // Break the most recently placed block in the conflicting loop
                        // (preferring non-generators so the motor stays alive!)
                        let victim = net
                            .vertices
                            .iter()
                            .filter_map(|&(p, _)| {
                                let rec = self.nodes.get(&p)?;
                                Some((!rec.is_generator(), rec.placed_seq, p))
                            })
                            .max_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.cmp(&b.1)))
                            .map(|(_, _, p)| p);
                        if let Some(vp) = victim {
                            break_this_pass.push(vp);
                            continue;
                        }
                    }
                    _ => {}
                }

                for &(vpos, vhalf) in &net.vertices {
                    if let Some(rec) = self.nodes.get_mut(&vpos) {
                        // Of a block whose halves are apart, the one that turns counts.
                        let speed = net.theoretical.get(&vpos).copied().unwrap_or(0.0);
                        if rec.theoretical == 0.0 || vhalf == 0 && speed != 0.0 {
                            rec.rpm = net.speed(vpos);
                            rec.theoretical = speed;
                            if rec.shift.modifier == 0 && speed != 0.0 {
                                rec.shift.output = if vhalf == 0 { -1 } else { 1 };
                            }
                            rec.stress_capacity = net.capacity;
                            rec.stress_used = net.stress;
                            rec.status = net.status;
                        }
                        for dir in Dir::ALL {
                            let ps = net.port_speed(vpos, dir.vector());
                            if ps.abs() > 0.001 {
                                rec.port_rpms[dir as usize] = ps;
                            }
                        }
                    }
                }
            }

            if break_this_pass.is_empty() {
                break;
            }
            for bp in break_this_pass {
                if self.nodes.remove(&bp).is_some() {
                    self.pending_breaks.push(bp);
                }
            }
        }
        self.spread_contexts();
        // Trigger Create's iconic speed-colored RotationIndicatorParticle arc burst whenever
        // a kinetic block starts spinning or changes speed (`00_06_motor_box.png`, `00_33_cog_helper.png`)!
        for rec in self.nodes.values_mut() {
            if rec.rpm.abs() > 0.5 && (rec.rpm - rec.prev_rpm).abs() > 0.5 {
                rec.speed_burst_ticks = 40;
            }
        }
    }
}
impl KineticWorld {
    /// `copySequenceContextFrom`: all that a turning Sequenced Gearshift drives knows how far.
    fn spread_contexts(&mut self) {
        let is_sequenced = |r: &KineticRecord| r.block_id == "create:sequenced_gearshift";
        let mut sources = Vec::new();
        for rec in self.nodes.values_mut() {
            if let Some(context) = rec.shift.turn {
                rec.shift.context = Some(context);
                sources.push((rec.pos, rec.facing.opposite().vector(), context));
            } else if !is_sequenced(rec) {
                rec.shift.context = None;
            } else if let (true, Some(context)) = (rec.shift.modifier != 0, rec.shift.context) {
                let mut out = [0; 3];
                out[rec.axis.index()] = rec.shift.output;
                sources.push((rec.pos, out, context));
            }
        }
        for (start, out, context) in sources {
            let mut seen = HashSet::from([start]);
            let mut queue = vec![(start, Some(out))];
            while let Some((from, only)) = queue.pop() {
                let Some(node) = self.nodes.get(&from).map(KineticRecord::to_engine_node) else { continue };
                for offset in (0..27).map(|i| [i / 9 - 1, i / 3 % 3 - 1, i % 3 - 1]) {
                    let to: Pos = std::array::from_fn(|i| from[i] + offset[i]);
                    if only.is_some_and(|o| o != offset) || seen.contains(&to) {
                        continue;
                    }
                    let Some(rec) = self.nodes.get_mut(&to).filter(|r| !is_sequenced(r)) else { continue };
                    let next = rec.to_engine_node();
                    let joined = crate::engine::kinetics::ratio(node, next).is_some()
                        || crate::engine::kinetics::speed_controller_link(node, next).is_some();
                    if joined {
                        seen.insert(to);
                        rec.shift.context = Some(context);
                        // An open clutch passes nothing on.
                        if !matches!(next.kind, Kind::Clutch { powered: true }) {
                            queue.push((to, None));
                        }
                    }
                }
            }
        }
    }

    /// What a Sequenced Gearshift does now, and how far.
    pub fn set_modifier(&mut self, pos: Pos, modifier: i32, context: Option<Context>) {
        if let Some(rec) = self.nodes.get_mut(&pos)
            && (rec.shift.modifier, rec.shift.context) != (modifier, context)
        {
            (rec.shift.modifier, rec.shift.context) = (modifier, context);
            self.dirty = true;
        }
    }

    pub fn set_links(&mut self, pos: Pos, links: [Option<Pos>; crate::chain_conveyor::MAX_CONNECTIONS]) {
        if let Some(rec) = self.nodes.get_mut(&pos).filter(|r| r.shift.links != links) {
            rec.shift.links = links;
            self.dirty = true;
        }
    }

    pub fn set_chain(&mut self, pos: Pos, state: crate::chain_drive::State) {
        if let Some(rec) = self.nodes.get_mut(&pos).filter(|r| r.shift.chain != Some(state)) {
            rec.shift.chain = Some(state);
            self.dirty = true;
        }
    }
}

/// `KineticBlockEntity.convertToDirection`: sources facing down, north or west turn the other way.
fn directed(rpm: f32, facing: Dir) -> f32 {
    if facing.vector().iter().sum::<i32>() > 0 { rpm } else { -rpm }
}
