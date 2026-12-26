//! `TurntableBlock` and `TurntableHandler`: turns whoever stands on it.
use mod_api::*;

use crate::engine::kinetics::Pos;
use crate::state;

pub const ID: &str = "create:turntable";
pub const MODEL: &str = "create:block/turntable";

/// The Turntables that turn in this level, and how fast.
fn turning() -> Vec<(Pos, f32)> {
    let Ok(st) = state().lock() else { return Vec::new() };
    st.kinetics.nodes.values().filter(|n| n.block_id == ID && n.rpm != 0.0).map(|n| (n.pos, n.rpm)).collect()
}

fn speed_at(pos: Pos) -> f32 {
    state().lock().ok().and_then(|st| st.kinetics.nodes.get(&pos).filter(|n| n.block_id == ID).map(|n| n.rpm)).unwrap_or(0.0)
}

/// `VecHelper.rotate` about the vertical axis.
fn turned([x, y, z]: [f64; 3], degrees: f64) -> [f64; 3] {
    let (sin, cos) = degrees.to_radians().sin_cos();
    [x * cos + z * sin, y, z * cos - x * sin]
}

/// `entityInside`, for all but players: they turn themselves.
pub fn tick(host: &mut dyn ServerHost, level: LevelRef) {
    for (pos, rpm) in turning() {
        let speed = rpm * 3.0 / 10.0;
        let (low, high) = (pos.map(f64::from), pos.map(|v| f64::from(v) + 1.0));
        for entity in level.entities_in(&*host, low, high).unwrap_or_default() {
            let above = entity.position(&*host).is_some_and(|at| at[1] >= low[1] + 0.5);
            let falls = entity.velocity(&*host).is_none_or(|v| v[1] <= 0.0);
            if !above || !falls || entity.on_ground(&*host) != Some(true) {
                continue;
            }
            if host.living(entity).is_some_and(|l| l.player(&*host).is_some()) {
                continue;
            }
            if let Some(head) = entity.head_yaw(&*host).filter(|_| host.living(entity).is_some()) {
                let _ = entity.set_body_yaw(host, head - speed);
                let _ = entity.set_head_yaw(host, head - speed);
            }
            if let Some([yaw, pitch]) = entity.rotation(&*host) {
                let _ = entity.set_rotation(host, yaw - speed, pitch);
            }
        }
    }
}

/// Whether the player of this window stands on something: the game tells only the server.
fn stands(at: [f64; 3], pos: Pos, velocity: [f64; 3]) -> bool {
    velocity[1] <= 0.0 && (at[1] - f64::from(pos[1]) - 0.5).abs() < 0.01
}

/// `entityInside` for the player: whoever stands on the rim is carried round.
pub fn client_tick(host: &mut dyn ClientHost) {
    let Some(entity) = host.local_player().map(|p| p.entity()) else { return };
    let (Some(at), Some(velocity), Some([low, high])) =
        (entity.position(&*host), entity.velocity(&*host), entity.bounding_box(&*host))
    else {
        return;
    };
    let feet = at.map(|v| v.floor() as i32);
    if speed_at(feet) != 0.0 {
        return;
    }
    let mut push = [0.0; 3];
    for x in low[0].floor() as i32..=high[0].floor() as i32 {
        for z in low[2].floor() as i32..=high[2].floor() as i32 {
            let pos = [x, feet[1], z];
            let speed = f64::from(speed_at(pos)) * 0.3;
            if speed == 0.0 || !stands(at, pos, velocity) {
                continue;
            }
            let offset = std::array::from_fn(|i| at[i] - f64::from(pos[i]) - 0.5);
            let to = turned(offset, speed.clamp(-16.0, 16.0));
            push = std::array::from_fn(|i| push[i] + to[i] - offset[i]);
        }
    }
    if push != [0.0; 3] {
        host.set_local_player_velocity(std::array::from_fn(|i| velocity[i] + push[i]));
    }
}

/// `gameRenderFrame`: the view turns along. `ticks` is how long the last frame took.
pub fn frame(host: &mut dyn ClientHost, ticks: f32, partial: f32) {
    if host.is_paused() {
        return;
    }
    let Some(player) = host.local_player() else { return };
    let entity = player.entity();
    let (Some(at), Some(velocity)) = (entity.position(&*host), entity.velocity(&*host)) else { return };
    let pos = [at[0].floor() as i32, (at[1] - 1e-5).floor() as i32, at[2].floor() as i32];
    let speed = speed_at(pos);
    if speed == 0.0 || !stands(at, pos, velocity) {
        return;
    }
    let away = (0..3).map(|i| (at[i] - f64::from(pos[i]) - 0.5).powi(2)).sum::<f64>().sqrt() as f32;
    let hold = if away > 0.25 { ((0.5 - away) * 2.0).clamp(0.0, 1.0) } else { 1.0 };
    let by = speed * (2.0 / 3.0) * ticks * hold * partial;
    let Some([yaw, pitch]) = host.local_rotation() else { return };
    let _ = host.set_local_rotation(yaw - by, pitch);
    if let Some(body) = entity.body_yaw(&*host) {
        let _ = player.set_body_yaw(host, body - by);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quarter_turn() {
        let [x, y, z] = turned([0.0, 0.5, 1.0], 90.0);
        assert!((x - 1.0).abs() < 1e-9 && y == 0.5 && z.abs() < 1e-9);
        assert!(stands([0.5, 64.5, 0.5], [0, 64, 0], [0.0, -0.08, 0.0]));
        assert!(!stands([0.5, 64.9, 0.5], [0, 64, 0], [0.0, 0.2, 0.0]));
    }
}
