use super::*;
use crate::belts::{BeltAccess, Casing, Lookup};
use crate::engine::transport::{Part, ProcessingUpdate};
use crate::funnels::Shape as FunnelShape;

type Item = &'static str;

fn belt(facing: Dir, part: Part) -> BeltSegment {
    BeltSegment {
        facing,
        slope: Slope::Horizontal,
        part,
        casing: Casing::Brass,
        covered: false,
    }
}

fn straight(brass: bool, axis: Axis) -> TunnelState {
    TunnelState {
        brass,
        axis,
        shape: Shape::Straight,
    }
}

#[test]
fn states_round_trip() {
    for (shape, _) in SHAPES {
        let state = TunnelState {
            shape,
            ..straight(true, Axis::Z)
        };
        assert_eq!(TunnelState::from_state(&state.state_string()), Some(state));
    }
    assert_eq!(TunnelState::from_state("create:brass_casing"), None);
}

fn shape_with(blocks: &[(Pos, &str)]) -> Shape {
    let mut all = vec![([0, 0, 0], belt(Dir::East, Part::Middle).state_string(false))];
    all.extend(blocks.iter().map(|(p, s)| (*p, (*s).to_owned())));
    TunnelState::at(true, [0, 1, 0], |p| all.iter().find(|(q, _)| *q == p).map(|(_, s)| s.clone())).shape
}

#[test]
fn shapes_follow_the_blocks_beside_the_belt() {
    let (depot, chest) = ("create:depot[waterlogged=false]", "minecraft:chest");
    assert_eq!(shape_with(&[]), Shape::Straight);
    assert_eq!(shape_with(&[([0, 0, 1], chest)]), Shape::Straight);
    // Along +X the left is south.
    assert_eq!(shape_with(&[([0, 0, 1], depot)]), Shape::TLeft);
    assert_eq!(shape_with(&[([0, 0, -1], depot)]), Shape::TRight);
    // Chutes count while their top is free (`ChuteBlockEntity.canDirectlyInsert`).
    let chute = "create:chute[facing=down,shape=normal,waterlogged=false]";
    let slide = "create:chute[facing=east,shape=normal,waterlogged=false]";
    assert_eq!(shape_with(&[([0, 0, 1], chute), ([0, 0, -1], chute)]), Shape::Cross);
    assert_eq!(shape_with(&[([0, 0, 1], chute), ([0, 1, 1], chute)]), Shape::Straight);
    assert_eq!(shape_with(&[([0, 0, 1], slide)]), Shape::Straight);
    let saw = |facing: &str| format!("create:mechanical_saw[axis_along_first=false,facing={facing}]");
    assert_eq!(shape_with(&[([0, 0, 1], &saw("up"))]), Shape::TLeft);
    assert_eq!(shape_with(&[([0, 0, 1], &saw("east"))]), Shape::Straight);
    let away = belt(Dir::South, Part::Start).state_string(false);
    let beside = belt(Dir::East, Part::Middle).state_string(false);
    assert_eq!(shape_with(&[([0, 0, 1], depot), ([0, 0, -1], &away)]), Shape::Cross);
    assert_eq!(shape_with(&[([0, 0, 1], &beside)]), Shape::Straight);
}

#[test]
fn windows_need_a_tunnel_at_one_end() {
    let tunnel = "create:brass_tunnel[axis=x,shape=straight]";
    let funnel = |facing: &str| {
        format!("create:brass_belt_funnel[facing={facing},powered=false,shape=extended,waterlogged=false]")
    };
    let (west, east) = (funnel("west"), funnel("east"));
    let (ahead, behind) = ([1, 1, 0], [-1, 1, 0]);
    assert_eq!(shape_with(&[(ahead, tunnel), (behind, tunnel)]), Shape::Window);
    assert_eq!(shape_with(&[(ahead, &west), (behind, tunnel)]), Shape::Window);
    assert_eq!(shape_with(&[(ahead, &east), (behind, tunnel)]), Shape::Straight);
    assert_eq!(shape_with(&[(ahead, &west), (behind, &east)]), Shape::Straight);

    let window = TunnelState {
        shape: Shape::Window,
        ..straight(true, Axis::X)
    };
    let closed = window.wrenched().unwrap();
    assert_eq!(closed.shape, Shape::Closed);
    assert_eq!(closed.updated(window), closed);
    assert_eq!(closed.updated(straight(true, Axis::X)).shape, Shape::Straight);
    assert_eq!(straight(true, Axis::X).wrenched(), None);
}

#[test]
fn open_sides() {
    let sides = |axis, shape| {
        let state = TunnelState {
            shape,
            ..straight(true, axis)
        };
        state.sides().collect::<Vec<_>>()
    };
    assert_eq!(sides(Axis::X, Shape::Window), [Dir::West, Dir::East]);
    assert_eq!(sides(Axis::X, Shape::TLeft), [Dir::South, Dir::West, Dir::East]);
    assert_eq!(sides(Axis::X, Shape::TRight), [Dir::West, Dir::North, Dir::East]);
    // Along +Z the left is west.
    assert_eq!(sides(Axis::Z, Shape::TLeft), [Dir::South, Dir::West, Dir::North]);
    assert_eq!(sides(Axis::Z, Shape::TRight), [Dir::South, Dir::North, Dir::East]);
    assert_eq!(sides(Axis::Z, Shape::Cross), HORIZONTAL);
}

/// Runs `distribute` against outputs with the given room, returning what each got and what stays.
fn share(mode: Mode, total: u32, room: &[u32], start: usize) -> (Option<u32>, Vec<u32>) {
    let mut got = vec![0; room.len()];
    let left = distribute(mode, total, room.len(), start, |i, count, simulate| {
        let taken = count.min(room[i] - got[i]);
        if !simulate {
            got[i] += taken;
        }
        (room[i] > 0).then_some(count - taken)
    });
    (left, got)
}

#[test]
fn split_shares_evenly_and_moves_on_what_is_refused() {
    assert_eq!(share(Mode::Split, 64, &[64, 64], 0), (Some(0), vec![32, 32]));
    assert_eq!(share(Mode::Split, 10, &[64, 64, 64], 0), (Some(0), vec![4, 3, 3]));
    assert_eq!(share(Mode::Split, 10, &[64, 64, 64], 1), (Some(0), vec![3, 4, 3]));
    assert_eq!(share(Mode::Split, 1, &[64, 64], 1), (Some(0), vec![0, 1]));
    assert_eq!(share(Mode::Split, 9, &[0, 64, 64], 0), (Some(0), vec![0, 5, 4]));
    assert_eq!(share(Mode::Split, 9, &[0, 0], 0), (Some(9), vec![0, 0]));
}

#[test]
fn forced_modes_wait_for_every_output() {
    assert_eq!(share(Mode::ForcedSplit, 64, &[64, 64], 0), (Some(0), vec![32, 32]));
    assert_eq!(share(Mode::ForcedSplit, 64, &[64, 0], 0), (None, vec![0, 0]));
    assert_eq!(share(Mode::ForcedRoundRobin, 5, &[0, 64], 0), (None, vec![0, 0]));
    assert_eq!(share(Mode::ForcedRoundRobin, 5, &[0, 64], 1), (Some(0), vec![0, 5]));
}

#[test]
fn whole_stack_modes() {
    assert_eq!(share(Mode::RoundRobin, 64, &[64, 64], 1), (Some(0), vec![0, 64]));
    // A blocked output keeps its turn: the stack goes out on the next try.
    assert_eq!(share(Mode::RoundRobin, 64, &[0, 64], 0), (Some(64), vec![0, 0]));
    assert_eq!(share(Mode::PreferNearest, 64, &[0, 64], 0), (Some(0), vec![0, 64]));
}

/// Depots at fixed places: each holds one stack.
#[derive(Default)]
struct World {
    tunnels: Tunnels<Item>,
    depots: HashMap<Pos, u32>,
}

impl BeltAccess<Item> for World {
    fn accepts_input(&self, pos: Pos) -> bool {
        self.depots.contains_key(&pos)
    }
    fn insert(&mut self, pos: Pos, item: &Transported<Item>, _: Dir, simulate: bool) -> Stack<Item> {
        let mut left = item.stack.clone();
        let held = self.depots.get_mut(&pos).unwrap();
        if *held == 0 {
            if !simulate {
                *held = left.count;
            }
            left.count = 0;
        }
        left
    }
    fn solid_side(&self, _: Pos, _: Dir) -> bool {
        false
    }
    fn has_processor(&self, _: Pos) -> bool {
        false
    }
    fn processing_blocked(&self, _: Pos) -> bool {
        false
    }
    fn received(&mut self, _: Pos, _: &mut Transported<Item>) -> ProcessingUpdate<Item> {
        unreachable!()
    }
    fn held(&mut self, _: Pos, _: &mut Transported<Item>) -> ProcessingUpdate<Item> {
        unreachable!()
    }
    fn tunnels(&mut self) -> Option<&mut Tunnels<Item>> {
        Some(&mut self.tunnels)
    }
}

/// A belt from x = 0 to x = 4 with a tunnel over x = 2 and depots on some sides of it.
fn line(brass: bool, shape: Shape, depots: &[Pos]) -> (BeltWorld<Item>, World) {
    let mut belts = BeltWorld::default();
    for x in 0..5 {
        let part = match x {
            0 => Part::Start,
            4 => Part::End,
            _ => Part::Middle,
        };
        belts.set_state([x, 0, 0], Some(belt(Dir::East, part)));
    }
    belts.rebuild(|_| Lookup::Other);
    let mut world = World::default();
    let state = TunnelState {
        shape,
        ..straight(brass, Axis::X)
    };
    world.tunnels.set_state([2, 1, 0], Some(state));
    world.tunnels.connect(|_| None);
    world.depots = depots.iter().map(|p| (*p, 0)).collect();
    (belts, world)
}

fn run(belts: &mut BeltWorld<Item>, world: &mut World, ticks: u32) -> Vec<u32> {
    let mut thrown = Vec::new();
    for _ in 0..ticks {
        thrown.extend(belts.tick(|_| 64.0, world));
        thrown.extend(tick(belts, world));
    }
    thrown.into_iter().map(|(s, ..)| s.count).collect()
}

fn iron(count: u32) -> Stack<Item> {
    Stack {
        payload: "iron",
        count,
        maximum: 64,
    }
}

fn start_of(belts: &BeltWorld<Item>) -> (Pos, Dir) {
    let movement = belts.movement([0, 0, 0]).unwrap();
    (if movement == Dir::East { [0, 0, 0] } else { [4, 0, 0] }, movement)
}

const DEPOTS: [Pos; 2] = [[2, 0, 1], [2, 0, -1]];

#[test]
fn an_andesite_junction_drops_one_item_on_each_side() {
    let (mut belts, mut world) = line(false, Shape::Cross, &DEPOTS);
    belts.tick(|_| 64.0, &mut world);
    let (start, _) = start_of(&belts);
    belts.insert_item(start, iron(10), 0, false);
    assert_eq!(run(&mut belts, &mut world, 200), [8]);
    assert_eq!(DEPOTS.map(|p| world.depots[&p]), [1, 1]);
}

#[test]
fn a_full_side_stops_an_andesite_junction() {
    let (mut belts, mut world) = line(false, Shape::Cross, &DEPOTS);
    world.depots.insert(DEPOTS[1], 5);
    belts.tick(|_| 64.0, &mut world);
    let (start, _) = start_of(&belts);
    belts.insert_item(start, iron(1), 0, false);
    // A single item never leaves sideways.
    assert_eq!(run(&mut belts, &mut world, 200), [1]);
    belts.insert_item(start, iron(10), 0, false);
    assert!(run(&mut belts, &mut world, 200).is_empty());
}

#[test]
fn a_brass_junction_splits_three_ways() {
    let (mut belts, mut world) = line(true, Shape::Cross, &DEPOTS);
    belts.tick(|_| 64.0, &mut world);
    let (start, _) = start_of(&belts);
    belts.insert_item(start, iron(30), 0, false);
    assert_eq!(run(&mut belts, &mut world, 200), [10]);
    assert_eq!(DEPOTS.map(|p| world.depots[&p]), [10, 10]);
}

#[test]
fn filters_come_first_and_keep_others_out() {
    let (mut belts, mut world) = line(true, Shape::Cross, &DEPOTS);
    let tunnel = world.tunnels.get_mut([2, 1, 0]).unwrap();
    tunnel.filters.push((Dir::South, "iron"));
    belts.tick(|_| 64.0, &mut world);
    let (start, _) = start_of(&belts);
    belts.insert_item(start, iron(30), 0, false);
    assert!(run(&mut belts, &mut world, 200).is_empty());
    assert_eq!(DEPOTS.map(|p| world.depots[&p]), [30, 0]);

    let gold = Stack {
        payload: "gold",
        ..iron(8)
    };
    belts.insert_item(start, gold, 0, false);
    assert_eq!(run(&mut belts, &mut world, 200), [4]);
    assert_eq!(DEPOTS.map(|p| world.depots[&p]), [30, 4]);
}

#[test]
fn a_filter_on_the_way_in_blocks_the_belt() {
    let (mut belts, mut world) = line(true, Shape::Straight, &[]);
    belts.tick(|_| 64.0, &mut world);
    let (start, movement) = start_of(&belts);
    world
        .tunnels
        .get_mut([2, 1, 0])
        .unwrap()
        .filters
        .push((movement.opposite(), "gold"));
    belts.insert_item(start, iron(3), 0, false);
    assert!(run(&mut belts, &mut world, 200).is_empty());
}

#[test]
fn neighbours_connect_and_share_their_mode() {
    let mut tunnels: Tunnels<Item> = Tunnels::default();
    let state = straight(true, Axis::X);
    tunnels.set_state([0, 0, 0], Some(state));
    tunnels.connect(|_| None);
    assert!(!tunnels.get([0, 0, 0]).unwrap().has_distribution());
    tunnels.set_mode([0, 0, 0], Mode::RoundRobin);
    for z in 1..3 {
        tunnels.set_state([0, 0, z], Some(state));
        tunnels.connect(|_| None);
    }
    for z in 0..3 {
        let tunnel = tunnels.get([0, 0, z]).unwrap();
        assert!(tunnel.has_distribution());
        assert_eq!(tunnel.mode, Mode::RoundRobin);
        // Along +X the left is north.
        assert_eq!(tunnel.connected, [z > 0, z < 2]);
    }
    tunnels.set_mode([0, 0, 2], Mode::Synchronize);
    assert_eq!(tunnels.get([0, 0, 0]).unwrap().mode, Mode::Synchronize);

    tunnels.get_mut([0, 0, 1]).unwrap().set_stack(Some(iron(5)), None);
    assert_eq!(tunnels.held_by_row([0, 0, 0]).len(), 1);
    assert_eq!(tunnels.take_from_row([0, 0, 2]), [iron(5)]);
    assert!(tunnels.held_by_row([0, 0, 0]).is_empty());
}

#[test]
fn flaps_hide_behind_tunnels_and_extended_funnels() {
    let mut tunnels: Tunnels<Item> = Tunnels::default();
    let state = straight(false, Axis::X);
    tunnels.set_state([0, 0, 0], Some(state));
    tunnels.set_state([1, 0, 0], Some(state));
    let funnel = FunnelState {
        brass: false,
        belt: Some(FunnelShape::Extended),
        facing: Dir::West,
        extracting: false,
        powered: false,
        waterlogged: false,
    };
    tunnels.connect(|p| (p == [2, 0, 0]).then_some(funnel));
    assert!(tunnels.get([0, 0, 0]).unwrap().has_flap(Dir::West));
    assert!(!tunnels.get([0, 0, 0]).unwrap().has_flap(Dir::East));
    assert!(tunnels.get([1, 0, 0]).unwrap().flaps.is_empty());
}

#[test]
fn synchronized_tunnels_wait_for_each_other() {
    let mut belts = BeltWorld::default();
    let mut world = World::default();
    for z in 0..2 {
        for x in 0..5 {
            let part = match x {
                0 => Part::Start,
                4 => Part::End,
                _ => Part::Middle,
            };
            belts.set_state([x, 0, z], Some(belt(Dir::East, part)));
        }
        world.tunnels.set_state([2, 1, z], Some(straight(true, Axis::X)));
    }
    belts.rebuild(|_| Lookup::Other);
    world.tunnels.connect(|_| None);
    world.tunnels.set_mode([2, 1, 0], Mode::Synchronize);
    belts.tick(|_| 64.0, &mut world);
    let ([x, ..], _) = start_of(&belts);
    belts.insert_item([x, 0, 0], iron(6), 0, false);
    assert!(run(&mut belts, &mut world, 200).is_empty());
    belts.insert_item([x, 0, 1], iron(7), 0, false);
    let mut thrown = run(&mut belts, &mut world, 200);
    thrown.sort_unstable();
    assert_eq!(thrown, [6, 7]);
}
