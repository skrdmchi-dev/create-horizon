//! `ConnectedPillarBlock` and `LayeredBlock`: stone pillars that show as one wide pillar when they
//! stand side by side over their whole length. Which sides are joined is kept in the block.
use std::sync::Arc;

use mod_api::*;

use crate::dir_from_api;
use crate::engine::kinetics::{Axis, Pos};
use crate::engine::placement::Direction as Dir;
use crate::gearshifts::prop;
use crate::observers::id_of;
use crate::replace_prop_in_state_str as with;
use crate::tunnels::add;

pub const STONES: [&str; 14] = [
    "andesite", "asurine", "calcite", "crimsite", "deepslate", "diorite", "dripstone", "granite", "limestone", "ochrum",
    "scorchia", "scoria", "tuff", "veridium",
];
const SIDES: [Dir; 6] = [Dir::Down, Dir::Up, Dir::North, Dir::South, Dir::West, Dir::East];
/// How far a pillar is followed.
const REACH: usize = 1000;

fn axis_in(text: &str) -> Option<Axis> {
    match prop(text, "axis")? {
        "x" => Some(Axis::X),
        "y" => Some(Axis::Y),
        "z" => Some(Axis::Z),
        _ => None,
    }
}

/// `ConnectedPillarBlock.connection`: the property that keeps whether a side is joined.
fn property(axis: Axis, side: Dir) -> Option<&'static str> {
    Some(match (axis, side) {
        (Axis::X, Dir::Up) | (Axis::Y, Dir::East) | (Axis::Z, Dir::Down) => "east",
        (Axis::X | Axis::Y, Dir::North) | (Axis::Z, Dir::East) => "north",
        (Axis::X | Axis::Y, Dir::South) | (Axis::Z, Dir::West) => "south",
        (Axis::X, Dir::Down) | (Axis::Y, Dir::West) | (Axis::Z, Dir::Up) => "west",
        _ => return None,
    })
}

/// Whether a pillar is joined on a side of its own. Its ends always go on.
pub fn joined(text: &str, side: Dir) -> bool {
    axis_in(text).is_some_and(|axis| property(axis, side).is_none_or(|key| prop(text, key) == Some("true")))
}

/// `canConnect`
fn joins(text: &str, other: Option<&str>) -> bool {
    other.is_some_and(|o| id_of(o) == id_of(text) && axis_in(o) == axis_in(text))
}

/// `updateColumn`: a side is joined when the pillar there starts and ends where this one does.
/// `read` gives `None` where nothing is loaded.
fn measured(pos: Pos, text: &str, read: impl Fn(Pos) -> Option<String>) -> Option<String> {
    let axis = axis_in(text)?;
    let along = SIDES.into_iter().filter(|d| d.axis() == axis);
    let mut out = text.to_owned();
    for side in SIDES {
        let Some(key) = property(axis, side) else { continue };
        let even = along.clone().all(|way| {
            let mut at = pos;
            for _ in 0..REACH {
                let own = if at == pos { Some(text.to_owned()) } else { read(at) };
                let Some(own) = own else { return true };
                let here = joins(text, Some(&own));
                let there = joins(text, read(add(at, side.vector())).as_deref());
                if here != there {
                    return false;
                }
                if !here {
                    return true;
                }
                at = add(at, way.vector());
            }
            true
        });
        out = with(&out, key, if even { "true" } else { "false" });
    }
    Some(out)
}

/// `updateShape`
fn beside(text: &str, side: Dir, next: Option<&str>) -> Option<String> {
    let axis = axis_in(text)?;
    let Some(next) = next.filter(|n| joins(text, Some(n))) else {
        return Some(with(text, property(axis, side)?, "false"));
    };
    if side.axis() == axis {
        return Some(next.to_owned());
    }
    let theirs = prop(next, property(axis, side.opposite())?)?;
    Some(with(text, property(axis, side)?, theirs))
}

pub fn register(registrar: &mut dyn Registrar) {
    let part: Arc<dyn BlockPart> = Arc::new(PillarPart);
    for stone in STONES {
        let key = registrar.block_key(&format!("create:{stone}_pillar"));
        registrar.attach_block_part(key, "create_pillar", Arc::clone(&part));
    }
}

fn at_of(pos: BlockPos) -> Pos {
    [pos.x, pos.y, pos.z]
}

struct PillarPart;

impl BlockPart for PillarPart {
    fn block_subscribed(&self) -> &'static [Option<HookId>] {
        &[Some(HookId::StateForPlacement), Some(HookId::UpdateShape), Some(HookId::OnPlace), Some(HookId::TickBlock)]
    }

    fn state_for_placement(
        &self,
        level: &dyn LevelHost,
        event: &mut StateForPlacementEvent<'_>,
    ) -> Option<Option<BlockState>> {
        let text = level.state_string(event.state)?;
        let read = |at: Pos| level.block_state(at).and_then(|s| level.state_string(s));
        let (pos, face) = (at_of(event.context.pos), dir_from_api(event.context.face));
        // One that is put on another goes the same way.
        let on = read(add(pos, face.opposite().vector())).filter(|t| id_of(t) == id_of(&text));
        let sneaking = matches!(event.context.source, PlacementSource::Player { sneaking: true, .. });
        let axis = on.filter(|_| !sneaking).and_then(|t| axis_in(&t)).unwrap_or(face.axis());
        let placed = measured(pos, &with(&text, "axis", axis.name()), read)?;
        Some(level.block_state_id(&placed))
    }

    fn update_shape(&self, level: &mut dyn LevelTicksHost, event: &mut UpdateShapeEvent) -> Option<BlockState> {
        let text = level.state_string(event.state)?;
        let side = dir_from_api(event.direction);
        let next = level.state_string(event.neighbour);
        // `onRemove`: what is left of a pillar measures itself again.
        if axis_in(&text) == Some(side.axis()) && !joins(&text, next.as_deref()) {
            level.schedule_block_tick(at_of(event.pos), event.state.block(), 1);
        }
        let new = beside(&text, side, next.as_deref())?;
        (new != text).then(|| level.block_state_id(&new))?
    }

    fn on_place(&self, level: &mut dyn LevelWriteHost, event: &mut OnPlaceEvent) -> Flow {
        let id = |s: BlockState| level.state_string(s).map(|t| id_of(&t).to_owned());
        if id(event.old) != id(event.state) {
            level.schedule_block_tick(at_of(event.pos), event.state.block(), 1);
        }
        Flow::Continue
    }

    /// Only an end does: the others follow it.
    fn tick_block(&self, level: &mut dyn LevelWriteHost, event: &mut TickBlockEvent) -> Flow {
        let pos = at_of(event.pos);
        let Some(text) = level.state_string(event.state) else { return Flow::Cancel };
        let read = |at: Pos| level.block_state(at).and_then(|s| level.state_string(s));
        let end = SIDES
            .into_iter()
            .filter(|d| Some(d.axis()) == axis_in(&text))
            .any(|d| !joins(&text, read(add(pos, d.vector())).as_deref()));
        let new = measured(pos, &text, read).filter(|new| end && *new != text);
        if let Some(new) = new.and_then(|t| level.block_state_id(&t)) {
            level.set_block(pos, new, BlockUpdateFlags::NEIGHBORS | BlockUpdateFlags::CLIENTS);
        }
        Flow::Cancel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    const ALONE: &str = "create:granite_pillar[axis=y,east=false,north=false,south=false,west=false]";

    fn columns(blocks: &[(Pos, &str)]) -> impl Fn(Pos) -> Option<String> {
        let all: HashMap<Pos, String> = blocks.iter().map(|(p, t)| (*p, (*t).to_owned())).collect();
        move |p| Some(all.get(&p).cloned().unwrap_or_else(|| "minecraft:air".to_owned()))
    }

    #[test]
    fn pillars_of_one_length_join() {
        let even = [([0, 0, 0], ALONE), ([0, 1, 0], ALONE), ([1, 0, 0], ALONE), ([1, 1, 0], ALONE)];
        let new = measured([0, 0, 0], ALONE, columns(&even)).unwrap();
        assert_eq!(new, with(ALONE, "east", "true"));
        // Not when the one beside it is shorter, or longer.
        assert_eq!(measured([0, 0, 0], ALONE, columns(&even[..3])).unwrap(), ALONE);
        assert_eq!(measured([1, 0, 0], ALONE, columns(&even[..3])).unwrap(), ALONE);
    }

    #[test]
    fn a_pillar_follows_its_own_and_its_neighbours() {
        let joined = with(ALONE, "east", "true");
        assert_eq!(beside(ALONE, Dir::Down, Some(&joined)).unwrap(), joined);
        assert_eq!(beside(&joined, Dir::East, Some("minecraft:air")).unwrap(), ALONE);
        assert_eq!(beside(ALONE, Dir::East, Some(&with(ALONE, "west", "true"))).unwrap(), joined);
        // Above and below there is nothing to keep.
        assert_eq!(beside(&joined, Dir::Up, Some("minecraft:air")), None);
    }

    #[test]
    fn a_lying_pillar_names_its_sides_otherwise() {
        assert_eq!(property(Axis::Z, Dir::Up), Some("west"));
        assert_eq!(property(Axis::X, Dir::Up), Some("east"));
        assert_eq!(property(Axis::X, Dir::East), None);
    }
}
