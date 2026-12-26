//! `ValveHandleBlock` and `ValveHandleBlockEntity`: a click turns whatever it is on by a set angle.
use std::collections::HashMap;
use std::sync::Mutex;

use mod_api::*;

use crate::belt_hooks::{block_string, set_state};
use crate::dims::{self, PerLevel};
use crate::engine::kinetics::Pos;
use crate::engine::placement::Direction as Dir;
use crate::sequenced_gearshift::{Context, Kind};
use crate::funnels::{Slot, horizontal_angle};
use crate::gearshifts::prop;
use crate::observers::{dir, id_of};
use crate::persistence::{int, put_int};
use crate::state;
use crate::steam_hooks::vertical_angle;

/// `getRotationSpeed`
pub const RPM: f32 = 32.0;
const COLOURS: [&str; 17] = [
    "copper", "white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan",
    "purple", "blue", "brown", "green", "red", "black",
];

/// Its place among `COLOURS`.
pub fn colour(id: &str) -> Option<usize> {
    let name = id.strip_prefix("create:")?.strip_suffix("_valve_handle")?;
    COLOURS.iter().position(|c| *c == name)
}

pub fn is(id: &str) -> bool {
    colour(id).is_some()
}

pub fn ids() -> Vec<String> {
    COLOURS.map(|c| format!("create:{c}_valve_handle")).to_vec()
}

pub fn model_ids() -> Vec<String> {
    COLOURS.map(|c| format!("create:block/{c}_valve_handle")).to_vec()
}

/// The fields of the block entity. `inUse` is the record's `crank_ticks`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Valve {
    pub angle: i32,
    target: i32,
    total: i32,
    backwards: bool,
    cooldown: i32,
    /// Kept here too: drawing already holds the lock on the machines.
    in_use: bool,
}

impl Default for Valve {
    fn default() -> Self {
        Self { angle: 45, target: 0, total: 0, backwards: false, cooldown: 0, in_use: false }
    }
}

impl Valve {
    /// `activate`: for how many ticks it turns, how fast, and how far what it drives may go.
    fn activate(&mut self, back: bool) -> (u32, f32, Context) {
        let far = self.angle.abs();
        // It overshoots; what it turns stops on its own.
        let ticks = (f64::from(far) / f64::from(RPM * 0.3)).ceil() as i32 + 2;
        self.target = if far > 135 { 180 } else { 90 } * self.angle.signum();
        self.total = ticks;
        self.backwards = back;
        self.cooldown = 4;
        self.in_use = true;
        let rpm = if (self.angle < 0) ^ back { -RPM } else { RPM };
        (ticks as u32, rpm, self.context())
    }

    /// How far what it drives may turn.
    pub fn context(&self) -> Context {
        Context::from_parts(Kind::TurnAngle, f64::from(self.angle.abs()) / f64::from(RPM))
    }

    /// `getIndependentAngle`, in degrees about the positive axis.
    pub fn shown(&self, in_use: u32, facing: Dir, partial: f32) -> f32 {
        let step = facing.vector().iter().sum::<i32>() as f32;
        let target = self.target as f32;
        let total = self.total as f32;
        let angle = if in_use > 0 && self.total > 0 {
            total.min(total - in_use as f32 + partial) / total * target
        } else {
            target
        };
        angle * if self.backwards { -step } else { step }
    }

    /// `getValueSettings`
    pub fn setting(&self) -> (i32, i32) {
        (i32::from(self.angle >= 0), self.angle.abs())
    }

    pub fn label(&self) -> String {
        format!("{}°", self.angle.abs())
    }
}

#[derive(Default)]
struct Valves {
    all: HashMap<Pos, Valve>,
    clicks: Vec<(Pos, bool)>,
}

static VALVES: PerLevel<Option<Valves>> = PerLevel::new([const { Mutex::new(None) }; dims::SLOTS]);

fn here<R>(f: impl FnOnce(&mut Valves) -> R) -> R {
    f(VALVES.lock().get_or_insert_default())
}

pub fn forget_world() {
    *VALVES.lock() = None;
}

pub fn get(pos: Pos) -> Valve {
    here(|v| v.all.get(&pos).copied()).unwrap_or_default()
}

/// `setValueSettings`. True when that changes it.
pub fn set(pos: Pos, row: i32, value: i32) -> bool {
    let value = value.clamp(1, 180);
    let angle = if row == 0 { -value } else { value };
    here(|v| std::mem::replace(&mut v.all.entry(pos).or_default().angle, angle)) != angle
}

/// `onShortInteract`
pub fn press(pos: Pos) {
    here(|v| v.clicks.push((pos, false)));
}

pub fn save(pos: Pos, c: &mut Compound) {
    let valve = get(pos);
    put_int(c, "ScrollValue", valve.angle);
    put_int(c, "TotalUseTicks", valve.total);
    put_int(c, "TargetAngle", valve.target);
    put_int(c, "ValveBackwards", i32::from(valve.backwards));
}

pub fn load(pos: Pos, c: &Compound) {
    let read = |key: &str| int(c, key).unwrap_or(0);
    let valve = Valve {
        angle: int(c, "ScrollValue").unwrap_or(45).clamp(-180, 180),
        target: read("TargetAngle"),
        total: read("TotalUseTicks"),
        backwards: read("ValveBackwards") != 0,
        cooldown: 0,
        in_use: read("InUse") > 0,
    };
    here(|v| v.all.insert(pos, valve));
}

/// What a click does. `None` leaves it to the item.
#[derive(Clone, Debug, PartialEq)]
pub enum Click {
    /// The board opens if the button is held.
    Slot,
    Dye(String),
    Turn { back: bool },
}

fn facing(state: &str) -> Dir {
    prop(state, "facing").and_then(dir).unwrap_or(Dir::Up)
}

/// `ValveHandleValueBox`
pub fn slot(facing: Dir) -> Slot {
    let out = facing.vector().map(|v| v as f32 * (4.5 - 8.0) / 16.0);
    let (y_rot, x_rot) = (horizontal_angle(facing) + 180.0, -vertical_angle(facing));
    Slot { centre: out.map(|v| 0.5 + v), y_rot, x_rot }
}

fn on_slot(state: &str, pos: Pos, side: Dir, hit: [f64; 3]) -> bool {
    let facing = facing(state);
    let away: f64 = (0..3).map(|i| (hit[i] - f64::from(pos[i]) - f64::from(slot(facing).centre[i])).powi(2)).sum();
    side == facing && away.sqrt() < 0.5 / 1.5
}

fn resting(pos: Pos) -> bool {
    !get(pos).in_use
}

pub fn classify(state: &str, held: Option<&str>, sneaking: bool, pos: Pos, side: Dir, hit: [f64; 3]) -> Option<Click> {
    let id = id_of(state);
    let its = colour(id)?;
    if held == Some("create:wrench") && sneaking {
        return None;
    }
    let dye = held.and_then(|h| h.strip_prefix("minecraft:")?.strip_suffix("_dye"));
    if let Some(dye) = dye.filter(|d| COLOURS[1..].contains(d) && COLOURS[its] != *d) {
        return Some(Click::Dye(dye.to_owned()));
    }
    if !sneaking && held != Some("create:wrench") && on_slot(state, pos, side, hit) && resting(pos) {
        return Some(Click::Slot);
    }
    Some(Click::Turn { back: sneaking })
}

pub fn click_server(host: &mut dyn ServerHost, level: LevelRef, pos: Pos, text: &str, player: u128, click: Click) {
    if host.player(player).and_then(|p| p.may_build(&*host)) == Some(false) {
        return;
    }
    match click {
        // The client opens the board, or presses the handle.
        Click::Slot => {}
        Click::Dye(dye) => {
            set_state(host, level, pos, &text.replacen(id_of(text), &format!("create:{dye}_valve_handle"), 1));
        }
        Click::Turn { back } => here(|v| v.clicks.push((pos, back))),
    }
}

/// The handles that were used turn, and the others rest.
pub fn tick(host: &dyn ServerHost, level: LevelRef) {
    let clicks = here(|v| std::mem::take(&mut v.clicks));
    let Ok(mut st) = state().lock() else { return };
    let kinetics = &mut st.kinetics;
    for (pos, back) in clicks {
        let Some(rec) = kinetics.nodes.get_mut(&pos).filter(|r| is(&r.block_id)) else { continue };
        let mut valve = get(pos);
        if rec.theoretical != 0.0 || rec.crank_ticks > 0 || valve.cooldown > 0 {
            continue;
        }
        let (ticks, rpm, context) = valve.activate(back);
        (rec.crank_ticks, rec.source_rpm, rec.shift.turn) = (ticks, rpm, Some(context));
        here(|v| v.all.insert(pos, valve));
        kinetics.mark_dirty();
    }
    here(|v| {
        v.all.retain(|pos, valve| {
            let Some(rec) = kinetics.nodes.get(pos) else {
                // Dyeing one takes its record away for a moment.
                return block_string(host, level, *pos).is_none_or(|s| is(id_of(&s)));
            };
            valve.in_use = rec.crank_ticks > 0;
            if !valve.in_use && valve.cooldown > 0 {
                valve.cooldown -= 1;
            }
            is(&rec.block_id)
        });
    });
}

/// The handle whose number shows: any that is looked at from its open side.
pub fn shown(host: &dyn ClientHost) -> Option<(Pos, Dir)> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else {
        return None;
    };
    let facing = facing(&host.block_state_string(state).filter(|s| is(id_of(s)))?);
    let pos = [pos.x, pos.y, pos.z];
    (Dir::from_vector(hit.face)? == facing && resting(pos)).then_some((pos, facing))
}

/// The handle whose number a player points at.
pub fn aimed(host: &dyn ClientHost) -> Option<Pos> {
    let CrosshairTarget::Block { pos, hit, state, .. } = crate::contraptions::crosshair(host)? else {
        return None;
    };
    let text = host.block_state_string(state).filter(|s| is(id_of(s)))?;
    let pos = [pos.x, pos.y, pos.z];
    (on_slot(&text, pos, Dir::from_vector(hit.face)?, hit.point) && resting(pos)).then_some(pos)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_handle_turns_as_far_as_it_is_set() {
        let mut valve = Valve::default();
        let (ticks, rpm, context) = valve.activate(false);
        assert_eq!((ticks, rpm), (7, 32.0));
        assert!((context.effective(16.0) - 22.5).abs() < 1e-6);
        assert_eq!(valve.shown(7, Dir::Up, 0.0), 0.0);
        assert_eq!(valve.shown(0, Dir::Up, 0.0), 90.0);
        assert_eq!(valve.shown(0, Dir::North, 0.0), -90.0);
        valve.angle = -180;
        assert_eq!(valve.activate(true).1, 32.0);
        assert_eq!(valve.shown(0, Dir::Up, 0.0), 180.0);
        assert_eq!(valve.setting(), (0, 180));
    }

    #[test]
    fn a_click_is_for_the_number_the_dye_or_the_handle() {
        let state = "create:copper_valve_handle[facing=up,waterlogged=false]";
        let at = [0.95, 0.3, 0.95];
        let click = |held, sneaking| classify(state, held, sneaking, [0; 3], Dir::Up, at);
        assert_eq!(click(None, false), Some(Click::Turn { back: false }));
        assert_eq!(click(None, true), Some(Click::Turn { back: true }));
        assert_eq!(click(Some("minecraft:red_dye"), false), Some(Click::Dye("red".into())));
        assert_eq!(click(Some("create:wrench"), true), None);
        assert!(on_slot(state, [0; 3], Dir::Up, [0.5, 0.3, 0.6]));
        assert!(!on_slot(state, [0; 3], Dir::East, [0.5, 0.3, 0.6]));
    }
}
