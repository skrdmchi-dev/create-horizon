use super::*;
use crate::engine::kinetics::{Kind, Node, solve};
use crate::engine::pressing::{
    BeltDecision, BeltPressContext, BeltPressState, PressCycle, belt_held, belt_received,
};
use crate::engine::transport::{Chain, Pulley, Space, connect};

impl SameItem for &'static str {
    fn same_item(&self, other: &Self) -> bool {
        self == other
    }
}

/// Just enough world for belts: block states plus one input block and one processor.
#[derive(Default)]
struct World {
    blocks: HashMap<Pos, BeltSegment>,
    unloaded: HashSet<Pos>,
    solid: HashSet<Pos>,
    input: Option<Pos>,
    received: Vec<(Pos, u32)>,
    press: Option<(Pos, PressCycle)>,
}

/// Turns one "wheat" into one "sheet".
struct Recipe;
impl BeltPressContext<&'static str> for Recipe {
    fn process(&mut self, input: &Transported<&'static str>) -> Option<Vec<Stack<&'static str>>> {
        (input.stack.payload == "wheat").then(|| {
            vec![Stack {
                payload: "sheet",
                count: 1,
                maximum: 64,
            }]
        })
    }
    fn upright(&mut self, _: &Stack<&'static str>) -> bool {
        false
    }
    fn create_angle(&mut self) -> i32 {
        90
    }
    fn on_source_copy(&mut self, _: &Stack<&'static str>) {}
}

fn decide(d: BeltDecision) -> ProcessingResult {
    match d {
        BeltDecision::Pass => ProcessingResult::Pass,
        BeltDecision::Hold => ProcessingResult::Hold,
    }
}

impl World {
    fn read(&self, pos: Pos) -> Lookup {
        if self.unloaded.contains(&pos) {
            return Lookup::Unloaded;
        }
        self.blocks.get(&pos).map_or(Lookup::Other, |s| Lookup::Belt(*s))
    }
}

impl BeltAccess<&'static str> for World {
    fn accepts_input(&self, pos: Pos) -> bool {
        self.input == Some(pos)
    }
    fn insert(
        &mut self,
        pos: Pos,
        item: &Transported<&'static str>,
        _: Dir,
        _: bool,
    ) -> Stack<&'static str> {
        self.received.push((pos, item.stack.count));
        Stack {
            count: 0,
            ..item.stack.clone()
        }
    }
    fn solid_side(&self, pos: Pos, _: Dir) -> bool {
        self.solid.contains(&pos)
    }
    fn has_processor(&self, pos: Pos) -> bool {
        self.press.is_some_and(|(p, _)| p == pos)
    }
    fn processing_blocked(&self, _: Pos) -> bool {
        false
    }
    fn received(&mut self, _: Pos, item: &mut Transported<&'static str>) -> ProcessingUpdate<&'static str> {
        let (_, cycle) = self.press.as_mut().unwrap();
        let valid = item.stack.payload == "wheat";
        decide(belt_received(cycle, 64.0, || valid).decision).into()
    }
    fn held(&mut self, _: Pos, item: &mut Transported<&'static str>) -> ProcessingUpdate<&'static str> {
        let (_, cycle) = self.press.unwrap();
        let state = BeltPressState {
            running: cycle.running,
            ticks: cycle.ticks,
            rpm: 64.0,
            bulk: false,
        };
        let held = belt_held(item, state, &mut Recipe);
        ProcessingUpdate {
            decision: decide(held.decision),
            conversion: Some(held.conversion),
        }
    }
}

fn chain(first: Pos, last: Pos, axis: Axis) -> Chain {
    let pulley = |pos| Pulley {
        pos,
        axis,
        rpm: 0.0,
        loaded: true,
        shaft: true,
    };
    connect(pulley(first), pulley(last), 20.0, |_| Space::Replaceable).unwrap()
}

/// Every way two shafts can be joined: last position, shaft axis.
const LAYOUTS: [(Pos, Axis); 16] = [
    ([4, 0, 0], Axis::Z),
    ([-4, 0, 0], Axis::Z),
    ([0, 0, 4], Axis::X),
    ([0, 0, -4], Axis::X),
    ([4, 4, 0], Axis::Z),
    ([-4, 4, 0], Axis::Z),
    ([0, 4, 4], Axis::X),
    ([0, 4, -4], Axis::X),
    ([4, -4, 0], Axis::Z),
    ([-4, -4, 0], Axis::Z),
    ([0, -4, 4], Axis::X),
    ([0, -4, -4], Axis::X),
    ([0, 4, 0], Axis::X),
    ([0, -4, 0], Axis::Z),
    ([4, 0, 0], Axis::Y),
    ([0, 0, 4], Axis::Y),
];

fn place(world: &mut World, belts: &mut BeltWorld<&'static str>, c: &Chain) {
    for s in &c.segments {
        let segment = BeltSegment {
            facing: c.facing,
            slope: c.slope,
            part: s.part,
            casing: Casing::None,
            covered: false,
        };
        world.blocks.insert(s.pos, segment);
        belts.set_state(s.pos, Some(segment));
    }
}

fn built(last: Pos, axis: Axis) -> (World, BeltWorld<&'static str>, Rebuilt) {
    let (mut world, mut belts) = (World::default(), BeltWorld::default());
    place(&mut world, &mut belts, &chain([0; 3], last, axis));
    let rebuilt = belts.rebuild(|p| world.read(p));
    (world, belts, rebuilt)
}

fn stack(count: u32) -> Stack<&'static str> {
    Stack {
        payload: "wheat",
        count,
        maximum: 64,
    }
}

#[test]
fn block_state_strings_round_trip() {
    for facing in [Dir::North, Dir::South, Dir::East, Dir::West] {
        for slope in [Slope::Horizontal, Slope::Upward, Slope::Downward, Slope::Vertical, Slope::Sideways] {
            for part in [Part::Start, Part::Middle, Part::End, Part::Pulley] {
                let s = BeltSegment { facing, slope, part, casing: Casing::Andesite, covered: true };
                assert_eq!(BeltSegment::from_state(&s.state_string(true)), Some(s));
            }
        }
    }
    assert_eq!(BeltSegment::from_state("create:shaft[axis=x]"), None);
    assert_eq!(BeltSegment::from_state("minecraft:air"), None);
}

#[test]
fn every_layout_builds_one_chain_that_turns_from_either_pulley() {
    for (last, axis) in LAYOUTS {
        let (_, _, rebuilt) = built(last, axis);
        assert!(rebuilt.orphans.is_empty(), "{last:?} {axis:?}");
        assert_eq!(rebuilt.links.len(), 5, "{last:?}");
        let nodes: Vec<Node> = rebuilt
            .links
            .iter()
            .map(|(pos, segment, link)| {
                assert_eq!(segment.rotation_axis(), axis, "{last:?}");
                assert_eq!(link.controller, [0; 3]);
                Node {
                    pos: *pos,
                    axis,
                    kind: Kind::Belt {
                        controller: link.controller,
                        index: link.index,
                        pulley: link.pulley,
                        diagonal: link.diagonal,
                    },
                }
            })
            .collect();
        for driven in [[0; 3], last] {
            let mut out = [0; 3];
            out[axis.index()] = 1;
            let motor = Node {
                pos: add(driven, out),
                axis,
                kind: Kind::Motor {
                    facing: out.map(|v| -v),
                    rpm: 64.0,
                    capacity: 1.0,
                },
            };
            let net = solve(motor, |p| {
                nodes.iter().chain([&motor]).find(|n| n.pos == p).copied()
            });
            for n in &nodes {
                assert_eq!(net.speed(n.pos), 64.0, "{last:?} {axis:?} from {driven:?}");
            }
        }
    }
}

#[test]
fn breaking_any_segment_takes_the_chain_and_returns_only_pulleys_and_items() {
    for broken in 0..5 {
        let (_, mut belts, _) = built([4, 0, 0], Axis::Z);
        assert_eq!(belts.insert_item([2, 0, 0], stack(7), 0, false).count, 0);
        belts.set_state([broken, 0, 0], None);
        let out = belts.take_broken();
        assert_eq!(out.remains.len(), 4);
        let shafts = out.remains.iter().filter(|(_, s)| s.has_pulley()).count();
        assert_eq!(shafts, if broken == 0 || broken == 4 { 1 } else { 2 });
        assert_eq!(out.ejected.len(), 1);
        assert_eq!(out.ejected[0].0.count, 7);
        assert!(belts.is_empty());
        // Clearing the leftovers in the world must not start a second round.
        for x in 0..5 {
            belts.set_state([x, 0, 0], None);
        }
        assert!(belts.take_broken().remains.is_empty());
    }
}

#[test]
fn a_chain_broken_before_its_first_tick_is_still_cleaned_up() {
    let (mut world, mut belts) = (World::default(), BeltWorld::default());
    place(&mut world, &mut belts, &chain([0; 3], [0, 4, 4], Axis::X));
    belts.set_state([0, 2, 2], None);
    assert_eq!(belts.take_broken().remains.len(), 4);
}

#[test]
fn unloaded_neighbours_wait_and_stray_segments_are_orphaned() {
    let (mut world, mut belts) = (World::default(), BeltWorld::<&'static str>::default());
    let c = chain([0; 3], [4, 0, 0], Axis::Z);
    place(&mut world, &mut belts, &c);
    let end = belts.segments.remove(&[4, 0, 0]).unwrap();
    belts.dirty.remove(&[4, 0, 0]);
    world.unloaded.insert([4, 0, 0]);
    let first = belts.rebuild(|p| world.read(p));
    assert!(first.links.is_empty() && first.orphans.is_empty());
    // The rest of the chain is read from the world, not only from what was scanned.
    world.unloaded.clear();
    assert_eq!(belts.rebuild(|p| world.read(p)).links.len(), 5);
    assert_eq!(belts.segment([4, 0, 0]), Some(end));

    let mut lonely = BeltWorld::<&'static str>::default();
    lonely.set_state([9; 3], Some(end));
    assert_eq!(lonely.rebuild(|_| Lookup::Other).orphans, vec![[9; 3]]);
}

#[test]
fn adding_a_pulley_keeps_the_items() {
    let (mut world, mut belts, _) = built([4, 0, 0], Axis::Z);
    belts.insert_item([2, 0, 0], stack(3), 0, false);
    let mut segment = belts.segment([2, 0, 0]).unwrap();
    segment.part = Part::Pulley;
    world.blocks.insert([2, 0, 0], segment);
    belts.set_state([2, 0, 0], Some(segment));
    let links = belts.rebuild(|p| world.read(p)).links;
    assert!(links.iter().any(|(p, _, l)| *p == [2, 0, 0] && l.pulley && l.index == 2));
    belts.tick(|_| 0.0, &mut world);
    assert_eq!(belts.take_items([2, 0, 0]), vec![stack(3)]);
}

/// The way an item really travels must match what the kinetics say, for every layout and sign.
#[test]
fn items_leave_the_end_the_belt_moves_towards() {
    for (last, axis) in LAYOUTS.into_iter().filter(|(l, a)| *a != Axis::Y && l[0] + l[2] != 0) {
        for rpm in [64.0, -64.0] {
            let (mut world, mut belts, _) = built(last, axis);
            let middle = last.map(|v| v / 2);
            assert_eq!(belts.insert_item(middle, stack(5), 180, false).count, 0);
            let mut out = Vec::new();
            for _ in 0..200 {
                out.extend(belts.tick(|_| rpm, &mut world));
            }
            assert_eq!(out.len(), 1, "{last:?} {rpm}");
            let (left, at, velocity) = &out[0];
            assert_eq!(left.count, 5);
            let along = if last[0] != 0 { 0 } else { 2 };
            // `BeltMovementHandler`: +Z for positive speed, -X for positive speed.
            let sign = if along == 0 { -rpm } else { rpm }.signum();
            assert_eq!(velocity[along].signum() as f32, sign, "{last:?} {rpm}");
            let to_last = (last[along] as f32).signum() == sign;
            let expected = if to_last { last } else { [0; 3] };
            for i in 0..3 {
                let d = at[i] - (f64::from(expected[i]) + 0.5);
                assert!(d.abs() < 1.01, "{last:?} {rpm}: {at:?}");
            }
            // And passengers are carried the same way.
            let segment = belts.segment(middle).unwrap();
            let on = [
                f64::from(middle[0]) + 0.5,
                f64::from(middle[1]) + 0.9,
                f64::from(middle[2]) + 0.5,
            ];
            let c = carry(segment, rpm as f32, middle, on, false).unwrap();
            assert_eq!(c.direction[along].signum() as f32, sign);
            let rise = f64::from(last[1].signum()) * if to_last { 1.0 } else { -1.0 };
            if last[1] != 0 {
                assert_eq!(c.direction[1].signum(), rise, "{last:?} {rpm}");
                assert_eq!(velocity[1] > 0.125, rise > 0.0);
            } else {
                assert_eq!(c.direction[1], 0.0);
            }
        }
    }
}

#[test]
fn a_belt_hands_items_to_the_next_belt_or_block_and_stops_at_a_wall() {
    let (mut world, mut belts) = (World::default(), BeltWorld::default());
    place(&mut world, &mut belts, &chain([0; 3], [0, 0, 3], Axis::X));
    place(&mut world, &mut belts, &chain([0, 0, 4], [0, 0, 7], Axis::X));
    assert_eq!(belts.rebuild(|p| world.read(p)).links.len(), 8);
    world.input = Some([0, 0, 8]);
    belts.insert_item([0, 0, 0], stack(9), 180, false);
    for _ in 0..200 {
        assert!(belts.tick(|_| 64.0, &mut world).is_empty());
    }
    assert_eq!(world.received, vec![([0, 0, 8], 9)]);

    world.input = None;
    world.solid.insert([0, 0, 8]);
    belts.insert_item([0, 0, 5], stack(2), 180, false);
    for _ in 0..200 {
        assert!(belts.tick(|_| 64.0, &mut world).is_empty());
    }
    let waiting: Vec<f32> = belts
        .chains()
        .flat_map(|(_, c)| c.inventory.items.iter().map(|i| i.position))
        .collect();
    assert_eq!(waiting.len(), 1);
    assert!((waiting[0] - 3.55).abs() < 1e-4, "{waiting:?}");
}

#[test]
fn passengers_need_speed_height_and_a_centred_stance() {
    let flat = BeltSegment {
        facing: Dir::South,
        slope: Slope::Horizontal,
        part: Part::Middle,
        casing: Casing::None,
        covered: false,
    };
    let on = [0.5, 0.8125, 0.5];
    assert!(carry(flat, 0.5, [0; 3], on, false).is_none());
    assert!(carry(flat, 64.0, [0; 3], [0.5, 0.1, 0.5], false).is_none());
    assert!(carry(flat, 64.0, [0; 3], [1.3, 0.8125, 0.5], false).is_none());
    let off = [0.2, 0.8125, 0.5];
    assert_eq!(carry(flat, 48.0, [0; 3], off, true).unwrap().moves[0], [0.0, 0.0, f64::from(0.1f32)]);
    assert!(carry(flat, 48.0, [0; 3], off, false).unwrap().moves[0][0] > 0.0);
    let vertical = BeltSegment { slope: Slope::Vertical, ..flat };
    assert!(carry(vertical, 64.0, [0; 3], on, false).is_none());
}

#[test]
fn a_different_save_forgets_belts_without_breaking_blocks() {
    let (_, mut belts, _) = built([4, 0, 0], Axis::Z);
    assert_eq!(belts.forget_missing(|_| Lookup::Other).len(), 5);
    assert!(belts.is_empty() && belts.take_broken().remains.is_empty());
}

/// The press advances first and the belt runs after it, as in `server_tick`.
#[test]
fn a_press_over_the_belt_converts_the_whole_stack_one_at_a_time() {
    for rpm in [64.0, -64.0] {
        let (mut world, mut belts, _) = built([6, 0, 0], Axis::Z);
        world.press = Some(([3, 2, 0], PressCycle::default()));
        let start = if rpm > 0.0 { [5, 0, 0] } else { [1, 0, 0] };
        belts.insert_item(start, stack(3), 180, false);
        let mut out: Vec<(&str, u32)> = Vec::new();
        for _ in 0..1500 {
            world.press.as_mut().unwrap().1.tick(64.0, false);
            let ejected = belts.tick(|_| rpm, &mut world);
            out.extend(ejected.into_iter().map(|(s, _, _)| (s.payload, s.count)));
        }
        assert_eq!(out, vec![("sheet", 1); 3], "{rpm}");
    }
}
