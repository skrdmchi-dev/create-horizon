use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::world_kinetics::KineticWorld;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementTarget {
    pub pos: Pos,
    pub axis: Axis,
    pub block_id: &'static str,
    pub is_large_cog: bool,
}

pub fn cog_size_of_id(id: &str) -> Option<bool> {
    match id {
        "create:cogwheel"
        | "create:andesite_encased_cogwheel"
        | "create:brass_encased_cogwheel"
        | "create:mechanical_mixer"
        | "create:millstone"
        | "create:mechanical_crafter"
        | "create:mechanical_pump"
        | crate::boards::ID
        | "create:mechanical_arm" => Some(false),
        "create:large_cogwheel"
        | "create:andesite_encased_large_cogwheel"
        | "create:brass_encased_large_cogwheel" => Some(true),
        _ => None,
    }
}

/// Exact 1:1 Create `CogWheelBlock.isValidCogwheelPosition` (`placement_runtime::cog_survives`)
/// plus symmetric protection so a Small Cogwheel cannot be placed orthogonally into the protruding
/// teeth of an adjacent Large Cogwheel!
pub fn cog_survives(pos: Pos, axis: Axis, large: bool, kinetics: &KineticWorld) -> bool {
    Dir::ALL.into_iter().all(|side| {
        let d = side.vector();
        let npos = [pos[0] + d[0], pos[1] + d[1], pos[2] + d[2]];
        let Some(adj) = kinetics.nodes.get(&npos) else {
            return true;
        };
        let Some(other_large) = cog_size_of_id(&adj.block_id) else {
            return true;
        };
        let adj_axis = adj.to_engine_node().axis;

        // If `side` is along the NEW cog's axis, the new cog's teeth do not protrude toward `npos`,
        // EXCEPT if the adjacent cog at `npos` is a LARGE cogwheel whose axis != `side.axis()`:
        // its rim teeth protrude straight into `pos` and collide with our shaft/wheel!
        if side.axis() == axis {
            return !(other_large && adj_axis != side.axis());
        }

        // `side` is perpendicular to the NEW cog's axis:
        // - If `large`, our protruding rim teeth extend into `npos`, colliding with ANY cogwheel
        //   adjacent to us (even one coaxial to `side`, whose wheel sits in `npos`!).
        // - If `!large` and `adj_axis == side.axis()`, a coaxial small cog on `side` is allowed
        //   (Wait: its rim is in the perpendicular plane and misses our small cog);
        //   if `adj_axis != side.axis()`, only two small cogs may mesh side-by-side (`!other_large`).
        if large {
            false
        } else if adj_axis == side.axis() {
            !other_large
        } else {
            !other_large
        }
    })
}

fn perp_axes(axis: Axis) -> (usize, usize) {
    match axis {
        Axis::X => (1, 2),
        Axis::Y => (0, 2),
        Axis::Z => (0, 1),
    }
}

fn dir_along_axis(axis_idx: usize, positive: bool) -> Dir {
    match (axis_idx, positive) {
        (0, true) => Dir::East,
        (0, false) => Dir::West,
        (1, true) => Dir::Up,
        (1, false) => Dir::Down,
        (2, true) => Dir::South,
        _ => Dir::North,
    }
}

/// Exact 1:1 Create 6.0.10 Placement Helpers (`CogWheelBlock.SmallCogHelper`,
/// `LargeCogHelper`, `IntegratedLargeCogHelper`, and `ShaftBlock.PlacementHelper`).
///
/// Computes the ghost-preview / snap-placement destination when holding a Cogwheel,
/// Large Cogwheel, or Shaft and aiming at an existing Cogwheel, Large Cogwheel, or Shaft.
pub fn compute_helper(
    held_id: &str,
    target_pos: Pos,
    target_id: &str,
    target_axis: Axis,
    hit_point: [f64; 3],
    hit_face: Dir,
    kinetics: &KineticWorld,
    mut is_replaceable: impl FnMut(Pos) -> bool,
) -> Option<PlacementTarget> {
    let rel = [
        hit_point[0] - (target_pos[0] as f64 + 0.5),
        hit_point[1] - (target_pos[1] as f64 + 0.5),
        hit_point[2] - (target_pos[2] as f64 + 0.5),
    ];

    let held_cog = match held_id {
        "create:cogwheel" => Some(false),
        "create:large_cogwheel" => Some(true),
        _ => None,
    };
    let target_cog = cog_size_of_id(target_id);
    let (a1, a2) = perp_axes(target_axis);
    let ax = target_axis.index();

    // Case 1b: Large Cogwheel aimed at Rotation Speed Controller -> snap vertically into top bracket!
    if held_id == "create:large_cogwheel" && target_id == "create:rotation_speed_controller" {
        let dest = [target_pos[0], target_pos[1] + 1, target_pos[2]];
        let cog_axis = match target_axis {
            Axis::X => Axis::Z,
            _ => Axis::X,
        };
        if is_replaceable(dest) && cog_survives(dest, cog_axis, true, kinetics) {
            return Some(PlacementTarget {
                pos: dest,
                axis: cog_axis,
                block_id: "create:large_cogwheel",
                is_large_cog: true,
            });
        }
        return None;
    }

    // Case 1: Shaft aimed at Shaft/Cogwheel -> extend coaxially along target_axis
    if held_id == "create:shaft"
        && (target_id == "create:shaft"
            || target_id == "create:powered_shaft"
            || target_id == "create:cogwheel"
            || target_id == "create:large_cogwheel")
    {
        let dir = if hit_face.axis() == target_axis {
            hit_face
        } else {
            dir_along_axis(ax, rel[ax] >= 0.0)
        };
        let off = dir.vector();
        let dest = [target_pos[0] + off[0], target_pos[1] + off[1], target_pos[2] + off[2]];
        if is_replaceable(dest) {
            return Some(PlacementTarget {
                pos: dest,
                axis: target_axis,
                block_id: "create:shaft",
                is_large_cog: false,
            });
        }
        return None;
    }

    let (held_large, target_large) = (held_cog?, target_cog?);
    let block_id = if held_large {
        "create:large_cogwheel"
    } else {
        "create:cogwheel"
    };

    // If clicking right on the center shaft stub of an axial face, let coaxial stacking work!
    let radial_sq = rel[a1] * rel[a1] + rel[a2] * rel[a2];
    if hit_face.axis() == target_axis && radial_sq < 0.14 * 0.14 {
        let off = hit_face.vector();
        let dest = [target_pos[0] + off[0], target_pos[1] + off[1], target_pos[2] + off[2]];
        if is_replaceable(dest) && cog_survives(dest, target_axis, held_large, kinetics) {
            return Some(PlacementTarget {
                pos: dest,
                axis: target_axis,
                block_id,
                is_large_cog: held_large,
            });
        }
    }

    // Closest perpendicular cardinal direction from click location
    let perp_dir = if rel[a1].abs() >= rel[a2].abs() {
        dir_along_axis(a1, rel[a1] >= 0.0)
    } else {
        dir_along_axis(a2, rel[a2] >= 0.0)
    };

    match (held_large, target_large) {
        // Small Cogwheel -> Small Cogwheel: snap orthogonally beside it on SAME axis!
        (false, false) => {
            let candidates = [
                perp_dir,
                if rel[a1].abs() >= rel[a2].abs() {
                    dir_along_axis(a2, rel[a2] >= 0.0)
                } else {
                    dir_along_axis(a1, rel[a1] >= 0.0)
                },
            ];
            for d in candidates {
                let off = d.vector();
                let dest = [
                    target_pos[0] + off[0],
                    target_pos[1] + off[1],
                    target_pos[2] + off[2],
                ];
                if is_replaceable(dest) && cog_survives(dest, target_axis, false, kinetics) {
                    return Some(PlacementTarget {
                        pos: dest,
                        axis: target_axis,
                        block_id,
                        is_large_cog: false,
                    });
                }
            }
            None
        }

        // Large <-> Small Cogwheel: snap DIAGONALLY in the plane perpendicular to target_axis!
        (true, false) | (false, true) => {
            let s1 = if rel[a1] >= 0.0 { 1 } else { -1 };
            let s2 = if rel[a2] >= 0.0 { 1 } else { -1 };
            let mut off = [0i32; 3];
            off[a1] = s1;
            off[a2] = s2;
            let dest = [
                target_pos[0] + off[0],
                target_pos[1] + off[1],
                target_pos[2] + off[2],
            ];
            if is_replaceable(dest) && cog_survives(dest, target_axis, held_large, kinetics) {
                return Some(PlacementTarget {
                    pos: dest,
                    axis: target_axis,
                    block_id,
                    is_large_cog: held_large,
                });
            }
            None
        }

        // Large Cogwheel -> Large Cogwheel: snap PERPENDICULARLY at 90 degrees!
        // Offset = 1 along target_axis + 1 along perp_dir, dest_axis = perp_dir.axis()!
        (true, true) => {
            let axial_pos = if hit_face.axis() == target_axis {
                hit_face.vector()[ax] > 0
            } else {
                rel[ax] >= -0.05
            };
            let ax_dirs = [
                dir_along_axis(ax, axial_pos),
                dir_along_axis(ax, !axial_pos),
            ];
            for ax_dir in ax_dirs {
                let o1 = ax_dir.vector();
                let o2 = perp_dir.vector();
                let dest = [
                    target_pos[0] + o1[0] + o2[0],
                    target_pos[1] + o1[1] + o2[1],
                    target_pos[2] + o1[2] + o2[2],
                ];
                let dest_axis = perp_dir.axis();
                if is_replaceable(dest) && cog_survives(dest, dest_axis, true, kinetics) {
                    return Some(PlacementTarget {
                        pos: dest,
                        axis: dest_axis,
                        block_id,
                        is_large_cog: true,
                    });
                }
            }
            None
        }
    }
}
