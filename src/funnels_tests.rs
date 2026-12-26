use super::*;

fn stack(payload: &'static str, count: u32) -> Stack<&'static str> {
    Stack {
        payload,
        count,
        maximum: 64,
    }
}

#[derive(Default)]
struct Chest(Vec<Option<Stack<&'static str>>>);

impl Slots<&'static str> for Chest {
    fn slots(&mut self) -> usize {
        self.0.len()
    }
    fn stack(&mut self, slot: usize) -> Option<Stack<&'static str>> {
        self.0[slot].clone()
    }
    fn take(&mut self, slot: usize, amount: u32, simulate: bool) -> u32 {
        let have = self.0[slot].as_ref().map_or(0, |s| s.count);
        let n = have.min(amount);
        if !simulate && n > 0 {
            self.0[slot] = (have > n).then(|| stack(self.0[slot].as_ref().unwrap().payload, have - n));
        }
        n
    }
    fn put(&mut self, slot: usize, new: &Stack<&'static str>, simulate: bool) -> u32 {
        let have = self.0[slot].as_ref().map_or(0, |s| s.count);
        let n = new.count.min(64 - have);
        if !simulate && n > 0 {
            self.0[slot] = Some(stack(new.payload, have + n));
        }
        n
    }
}

fn chest(items: &[(&'static str, u32)]) -> Chest {
    Chest(items.iter().map(|&(p, n)| (n > 0).then(|| stack(p, n))).collect())
}

fn funnel(facing: Dir) -> FunnelState {
    FunnelState {
        brass: false,
        belt: None,
        facing,
        extracting: true,
        powered: false,
        waterlogged: false,
    }
}

const BELT_X: Support = Support::Belt {
    facing: Dir::East,
    slope: Slope::Horizontal,
};

#[test]
fn states_round_trip() {
    for s in [
        "create:andesite_funnel[extracting=true,facing=up,powered=false,waterlogged=false]",
        "create:brass_belt_funnel[facing=west,powered=true,shape=extended,waterlogged=true]",
    ] {
        assert_eq!(FunnelState::from_state(s).unwrap().state_string(), s);
    }
    assert_eq!(FunnelState::from_state("create:depot"), None);
}

#[test]
fn a_belt_below_turns_a_funnel_into_a_belt_funnel_and_back() {
    let along = funnel(Dir::West).update(BELT_X);
    assert_eq!(along.belt, Some(Shape::Retracted));
    assert_eq!(funnel(Dir::North).update(BELT_X).belt, Some(Shape::Pushing));
    assert_eq!(funnel(Dir::Up).update(BELT_X).belt, None);
    let collecting = FunnelState {
        extracting: false,
        ..funnel(Dir::North)
    };
    let pulling = collecting.update(BELT_X);
    assert_eq!(pulling.belt, Some(Shape::Pulling));
    assert_eq!(pulling.update(Support::None), collecting);
    assert_eq!(funnel(Dir::North).update(BELT_X).update(Support::None), funnel(Dir::North));
    assert_eq!(funnel(Dir::West).update(Support::Machine).belt, Some(Shape::Pushing));
}

#[test]
fn wrenched_shapes_survive_updates() {
    let extended = funnel(Dir::West).update(BELT_X).wrenched(BELT_X);
    assert_eq!(extended.belt, Some(Shape::Extended));
    assert_eq!(extended.update(BELT_X), extended);
    let pulling = funnel(Dir::North).update(BELT_X).wrenched(BELT_X);
    assert_eq!(pulling.belt, Some(Shape::Pulling));
    assert_eq!(pulling.update(BELT_X), pulling);
    let slope = Support::Belt {
        facing: Dir::East,
        slope: Slope::Upward,
    };
    let on_slope = funnel(Dir::West).update(slope);
    assert_eq!(on_slope.wrenched(slope), on_slope);
}

#[test]
fn modes_follow_the_belt_direction() {
    let along = funnel(Dir::West).update(BELT_X);
    assert_eq!(along.mode(Some(Dir::West)), Mode::PushingToBelt);
    assert_eq!(along.mode(Some(Dir::East)), Mode::TakingFromBelt);
    assert_eq!(along.mode(None), Mode::Invalid);
    let powered = FunnelState {
        powered: true,
        ..along
    };
    assert_eq!(powered.mode(Some(Dir::West)), Mode::Paused);
}

#[test]
fn placement_faces_away_from_the_clicked_block() {
    let look = nearest_looking_directions(0.0, 10.0, Some(Dir::North));
    assert_eq!(look[0], Dir::South);
    let place = |behind: Option<Dir>, below, sneaking| {
        placement(false, &look, |d| Some(d) == behind, below, Dir::North, Dir::South, sneaking)
            .unwrap()
    };
    let plain = place(None, Support::None, false);
    assert_eq!((plain.facing, plain.extracting), (Dir::North, true));
    assert!(!place(None, Support::None, true).extracting);
    assert_eq!(place(None, BELT_X, false).belt, Some(Shape::Pushing));
    assert_eq!(place(None, BELT_X, true).belt, Some(Shape::Pulling));
    // A funnel can't hang on a funnel, so the next direction is used.
    assert_ne!(place(Some(Dir::North), Support::None, false).facing, Dir::North);
}

#[test]
fn looking_directions_match_vanilla_order() {
    assert_eq!(
        nearest_looking_directions(0.0, 0.0, None)[0],
        Dir::South
    );
    assert_eq!(nearest_looking_directions(90.0, 0.0, None)[0], Dir::West);
    assert_eq!(nearest_looking_directions(-90.0, 80.0, None)[0], Dir::Down);
}

#[test]
fn amounts() {
    let andesite = funnel(Dir::Down);
    let brass = FunnelState {
        brass: true,
        ..andesite
    };
    assert_eq!(andesite.amount(false, 99, true), (1, false));
    assert_eq!(brass.amount(false, 99, true), (99, false));
    assert_eq!(brass.amount(false, 8, false), (8, true));
    let collecting = FunnelState {
        extracting: false,
        ..brass
    };
    assert_eq!(collecting.amount(false, 8, false), (64, false));
}

#[test]
fn extract_up_to_merges_slots_and_stops_at_a_full_stack() {
    let mut c = chest(&[("a", 40), ("b", 5), ("a", 10), ("a", 64)]);
    assert_eq!(extract(&mut c, |_, _| true, false, 99, true), Some(stack("a", 50)));
    assert_eq!(c.0[0], Some(stack("a", 40)));
    assert_eq!(extract(&mut c, |_, _| true, false, 1, false), Some(stack("a", 1)));
    assert_eq!(c.0[0], Some(stack("a", 39)));
    assert_eq!(extract(&mut c, |_, s| s.payload == "b", false, 99, false), Some(stack("b", 5)));
    assert_eq!(c.0[1], None);
}

#[test]
fn extract_exactly_is_all_or_nothing() {
    let mut c = chest(&[("a", 3), ("b", 5), ("a", 3)]);
    assert_eq!(extract(&mut c, |_, s| s.payload == "a", true, 7, false), None);
    assert_eq!(c.0[0], Some(stack("a", 3)));
    // Not enough "a", so it goes on to "b".
    let mut c = chest(&[("a", 3), ("b", 8)]);
    assert_eq!(extract(&mut c, |_, _| true, true, 8, false), Some(stack("b", 8)));
    assert_eq!(c.0, vec![Some(stack("a", 3)), None]);
}

#[test]
fn insert_prefers_matching_stacks() {
    let mut c = chest(&[("", 0), ("a", 60), ("b", 1)]);
    assert_eq!(insert_stacked(&mut c, &stack("a", 10), false).count, 0);
    assert_eq!(c.0, vec![Some(stack("a", 6)), Some(stack("a", 64)), Some(stack("b", 1))]);
}

#[test]
fn belt_funnels_take_what_fits_or_the_exact_amount() {
    let mut c = chest(&[("a", 60)]);
    assert_eq!(take_from_belt(&mut c, &stack("a", 10), 1, false), Some(stack("a", 6)));
    assert_eq!(take_from_belt(&mut c, &stack("a", 6), 1, false), None);
    let mut c = chest(&[("", 0)]);
    assert_eq!(take_from_belt(&mut c, &stack("a", 5), 8, true), None);
    assert_eq!(take_from_belt(&mut c, &stack("a", 10), 8, true), Some(stack("a", 2)));
}

#[test]
fn flaps_swing_and_settle() {
    let mut flap = Flap::default();
    flap.swing(true);
    assert_eq!(flap_angle(-1.0, 0).abs() < 1e-3, true);
    flap.tick();
    assert_eq!(flap.at(0.0), -1.0);
    for _ in 0..400 {
        flap.tick();
    }
    assert_eq!(flap_angle(flap.at(1.0), 2), 0.0);
}

#[test]
fn filter_slots_sit_on_the_open_side() {
    let brass = FunnelState {
        brass: true,
        ..funnel(Dir::East)
    };
    let slot = brass.slot(Dir::East);
    assert!((slot.centre[0] - 8.55 / 16.0).abs() < 1e-5 && (slot.centre[2] - 0.5).abs() < 1e-5);
    assert!(brass.hits_slot(Dir::East, slot.centre.map(f64::from)));
    assert!(!brass.hits_slot(Dir::North, slot.centre.map(f64::from)));
    assert!(!funnel(Dir::East).hits_slot(Dir::East, slot.centre.map(f64::from)));
}
