use std::collections::HashMap;

use super::*;

type S = Stack<&'static str>;

fn stack(payload: &'static str, count: u32) -> S {
    Stack { payload, count, maximum: 64 }
}

#[derive(Default)]
struct World {
    fans: HashMap<Pos, (Dir, f32)>,
    chests: HashMap<Pos, Vec<S>>,
    full: Vec<Pos>,
    solid: Vec<Pos>,
    belts: HashMap<Pos, S>,
    entities: Vec<(S, [f64; 3])>,
    dropped: Vec<(S, [f64; 3], [f64; 3])>,
}

impl ChuteAccess<&'static str> for World {
    fn fan(&self, pos: Pos, facing: Dir) -> Option<f32> {
        self.fans.get(&pos).filter(|f| f.0 == facing).map(|f| f.1)
    }
    fn pull(
        &mut self,
        pos: Pos,
        _: Dir,
        filter: Option<&&'static str>,
        amount: u32,
        exact: bool,
    ) -> Option<S> {
        let slot = self.chests.get_mut(&pos)?.iter_mut().find(|s| s.count > 0 && filter.is_none_or(|f| *f == s.payload))?;
        if exact && slot.count < amount {
            return None;
        }
        let count = slot.count.min(amount);
        slot.count -= count;
        Some(Stack { count, ..slot.clone() })
    }
    fn insert(&mut self, pos: Pos, _: Dir, stack: &S, simulate: bool) -> Option<S> {
        let full = self.full.contains(&pos);
        let chest = self.chests.get_mut(&pos)?;
        if !full && !simulate {
            chest.push(stack.clone());
        }
        Some(Stack { count: if full { stack.count } else { 0 }, ..stack.clone() })
    }
    fn blocks_drop_below(&self, pos: Pos) -> bool {
        self.solid.contains(&pos)
    }
    fn blocks_drop_above(&self, pos: Pos) -> bool {
        self.solid.contains(&pos)
    }
    fn flow_limit(&self, _: Pos, max: f32) -> f32 {
        max
    }
    fn transports(&self, pos: Pos) -> bool {
        self.belts.contains_key(&pos)
    }
    fn take_transported(&mut self, pos: Pos, filter: Option<&&'static str>) -> Option<S> {
        let found = self.belts.get_mut(&pos).filter(|s| s.count > 0 && filter.is_none_or(|f| *f == s.payload))?;
        let taken = found.clone();
        found.count = 0;
        Some(taken)
    }
    fn take_entity(
        &mut self,
        low: [f64; 3],
        high: [f64; 3],
        filter: Option<&&'static str>,
    ) -> Option<(S, f64)> {
        let i = self.entities.iter().position(|(s, at)| {
            filter.is_none_or(|f| *f == s.payload) && (0..3).all(|i| at[i] > low[i] && at[i] < high[i])
        })?;
        let (stack, at) = self.entities.remove(i);
        Some((stack, at[1]))
    }
    fn drop(&mut self, stack: S, at: [f64; 3], motion: [f64; 3]) {
        self.dropped.push((stack, at, motion));
    }
    fn solid_neighbour(&self, pos: Pos) -> bool {
        self.chests.contains_key(&pos) || self.solid.contains(&pos)
    }
}

fn chutes(states: &[(Pos, ChuteState)]) -> Chutes<&'static str> {
    let mut out = Chutes::default();
    for (pos, state) in states {
        assert!(out.set_state(*pos, Some(*state)).is_none());
    }
    out
}

const PLAIN: ChuteState = ChuteState::DEFAULT;
const SMART: ChuteState = ChuteState { smart: true, ..PLAIN };

fn facing(facing: Dir) -> ChuteState {
    ChuteState { facing, ..PLAIN }
}

fn run(chutes: &mut Chutes<&'static str>, world: &mut World, ticks: usize) {
    for _ in 0..ticks {
        chutes.tick(world);
    }
}

#[test]
fn states_survive_a_round_trip() {
    for facing in [Dir::Down, Dir::South, Dir::West, Dir::North, Dir::East] {
        for shape in Shape::ALL {
            let s = ChuteState { facing, shape, waterlogged: true, ..PLAIN };
            assert_eq!(ChuteState::from_state(&s.state_string()), Some(s));
        }
    }
    let smart = ChuteState { powered: true, ..SMART };
    assert_eq!(ChuteState::from_state("create:smart_chute[powered=true]"), Some(smart));
    assert_eq!(ChuteState::from_state(&smart.state_string()), Some(smart));
}

#[test]
fn shapes_follow_update_chute_state() {
    let mut blocks: HashMap<Pos, String> = HashMap::new();
    let up = [0, 1, 0];
    // Without a chute to lean on, a bent chute straightens.
    let bent = facing(Dir::East);
    assert_eq!(bent.updated(up, |p| blocks.get(&p).cloned()), PLAIN);
    // Clicking the east side of [0, 0, 0] puts the chute one up and one over.
    blocks.insert([0, 0, 0], PLAIN.state_string());
    let read = |blocks: &HashMap<Pos, String>, p: Pos| {
        Some(blocks.get(&p).cloned().unwrap_or_else(|| "minecraft:air".to_owned()))
    };
    let (pos, state, new) =
        place_against([0, 0, 0], Dir::East, |p| !blocks.contains_key(&p), |p| read(&blocks, p))
            .unwrap();
    assert_eq!((pos, new), ([1, 1, 0], true));
    assert_eq!(state, ChuteState { shape: Shape::Intersection, ..bent });
    assert_eq!(state.target(pos), [0, 0, 0]);
    blocks.insert(pos, state.state_string());
    // The chute below becomes an intersection, and goes back when the bent one leaves.
    let joined = PLAIN.updated([0, 0, 0], |p| read(&blocks, p));
    assert_eq!(joined.shape, Shape::Intersection);
    // Another bent chute in line makes this one plain.
    blocks.insert([2, 2, 0], bent.state_string());
    assert_eq!(state.updated(pos, |p| read(&blocks, p)).shape, Shape::Normal);
    let encased = ChuteState { shape: Shape::Encased, ..bent };
    assert_eq!(encased.updated(pos, |p| read(&blocks, p)).shape, Shape::Encased);
    // A chute above makes it an intersection again.
    blocks.insert([1, 2, 0], PLAIN.state_string());
    assert_eq!(state.updated(pos, |p| read(&blocks, p)).shape, Shape::Intersection);
    blocks.remove(&pos);
    assert_eq!(joined.updated([0, 0, 0], |p| read(&blocks, p)), PLAIN);
    // Clicking beside an existing straight chute bends it, and a bent one refuses.
    blocks.insert([1, 1, 0], PLAIN.state_string());
    blocks.remove(&[1, 2, 0]);
    let turn = |blocks: &HashMap<Pos, String>| {
        place_against([0, 0, 0], Dir::East, |p| !blocks.contains_key(&p), |p| read(blocks, p))
    };
    assert_eq!(turn(&blocks).map(|(p, s, new)| (p, s.facing, new)), Some(([1, 1, 0], Dir::East, false)));
    blocks.insert([1, 1, 0], bent.state_string());
    assert_eq!(turn(&blocks), None);
}

#[test]
fn a_plain_chute_moves_sixteen_from_chest_to_chest() {
    let mut chutes = chutes(&[([0, 1, 0], PLAIN), ([0, 2, 0], PLAIN)]);
    let mut world = World::default();
    world.chests.insert([0, 3, 0], vec![stack("cobble", 20)]);
    world.chests.insert([0, 0, 0], Vec::new());
    run(&mut chutes, &mut world, 1);
    assert_eq!(chutes.get([0, 2, 0]).unwrap().item, Some(stack("cobble", 16)));
    run(&mut chutes, &mut world, 6);
    assert_eq!(chutes.get([0, 1, 0]).unwrap().item, Some(stack("cobble", 16)));
    run(&mut chutes, &mut world, 20);
    assert_eq!(world.chests[&[0, 0, 0]], [stack("cobble", 16), stack("cobble", 4)]);
}

#[test]
fn a_blocked_chute_waits_in_the_middle_and_an_open_one_drops() {
    let mut line = chutes(&[([0, 1, 0], PLAIN)]);
    let mut world = World { solid: vec![[0, 0, 0]], ..World::default() };
    line.get_mut([0, 1, 0]).unwrap().put(stack("iron", 3), 1.0);
    run(&mut line, &mut world, 20);
    assert_eq!(line.get([0, 1, 0]).unwrap().drawn_at(1.0), 0.5);
    world.solid.clear();
    run(&mut line, &mut world, 4);
    assert_eq!(world.dropped, [(stack("iron", 3), [0.5, 0.75, 0.5], [0.0, -0.25, 0.0])]);
}

#[test]
fn bent_chutes_hand_over_halfway_and_never_drop() {
    let bent = facing(Dir::East);
    let mut line = chutes(&[([0, 0, 0], PLAIN), ([1, 1, 0], bent)]);
    let mut world = World { solid: vec![[0, -1, 0]], ..World::default() };
    line.get_mut([1, 1, 0]).unwrap().put(stack("iron", 1), 1.0);
    let mut handed = None;
    for _ in 0..10 {
        line.tick(&mut world);
        handed = handed.or(line.get([0, 0, 0]).unwrap().item.as_ref().map(|_| {
            line.get([0, 0, 0]).unwrap().position
        }));
    }
    assert_eq!(handed, Some(0.51));
    line.set_state([0, 0, 0], None);
    line.get_mut([1, 1, 0]).unwrap().put(stack("iron", 1), 1.0);
    run(&mut line, &mut world, 10);
    assert!(world.dropped.is_empty());
}

#[test]
fn fans_reach_every_chute_and_split_their_push() {
    // One column that forks: a straight chute and a bent one feed [0, 1, 0].
    let mut fork = chutes(&[
        ([0, 1, 0], PLAIN),
        ([0, 2, 0], PLAIN),
        ([1, 2, 0], facing(Dir::East)),
    ]);
    let mut world = World::default();
    world.fans.insert([0, 0, 0], (Dir::Up, 128.0));
    fork.tick(&mut world);
    let push = |c: &Chutes<_>, p: Pos| c.get(p).unwrap().push;
    assert_eq!(push(&fork, [0, 1, 0]), 128.0);
    assert_eq!((push(&fork, [0, 2, 0]), push(&fork, [1, 2, 0])), (64.0, 64.0));
    // A fan on top pulls through the straight arm only.
    world.fans.clear();
    world.fans.insert([0, 3, 0], (Dir::Down, 64.0));
    fork.tick(&mut world);
    let pull = |p: Pos| fork.get(p).unwrap().pull;
    assert_eq!((pull([0, 2, 0]), pull([1, 2, 0]), pull([0, 1, 0])), (64.0, 0.0, 64.0));
    // Facing the wrong way it does nothing.
    world.fans.insert([0, 3, 0], (Dir::Up, 64.0));
    fork.tick(&mut world);
    assert_eq!(fork.get([0, 1, 0]).unwrap().pull, 0.0);
}

#[test]
fn an_upward_chute_lifts_belt_items_entities_and_chests() {
    let mut line = chutes(&[([0, 3, 0], PLAIN)]);
    let mut world = World::default();
    world.fans.insert([0, 4, 0], (Dir::Down, 128.0));
    world.belts.insert([0, 1, 0], stack("iron", 5));
    line.tick(&mut world);
    // The belt is two blocks down, so the item starts one below the chute.
    let chute = line.get([0, 3, 0]).unwrap();
    assert_eq!(chute.item, Some(stack("iron", 5)));
    assert!((chute.position - -0.9).abs() < 1e-6, "{}", chute.position);
    assert!(chute.shows_item(chute.position) && !chute.shows_item(0.6));

    let mut line = chutes(&[([0, 3, 0], PLAIN)]);
    world.entities.push((stack("gold", 2), [0.5, 0.6, 0.5]));
    world.entities.push((stack("far", 2), [0.5, -1.0, 0.5]));
    line.tick(&mut world);
    assert_eq!(line.get([0, 3, 0]).unwrap().item, Some(stack("gold", 2)));

    // Pushed from below, items leave through the top.
    let mut line = chutes(&[([0, 1, 0], PLAIN)]);
    let mut world = World::default();
    world.fans.insert([0, 0, 0], (Dir::Up, 128.0));
    line.tick(&mut world);
    line.get_mut([0, 1, 0]).unwrap().put(stack("iron", 1), 0.0);
    run(&mut line, &mut world, 12);
    assert_eq!(world.dropped.len(), 1);
    assert_eq!(world.dropped[0].1, [0.5, 2.0, 0.5]);
    assert!((world.dropped[0].2[1] - 0.2).abs() < 1e-6);
}

#[test]
fn a_smart_chute_filters_counts_and_stops_on_redstone() {
    let at = [0, 1, 0];
    let mut line = chutes(&[(at, SMART)]);
    let mut world = World::default();
    world.chests.insert([0, 2, 0], vec![stack("cobble", 64), stack("iron", 10)]);
    world.chests.insert([0, 0, 0], Vec::new());
    let c = line.get_mut(at).unwrap();
    c.filter = Filter { item: Some("iron"), count: 4, up_to: false, max: 64 };
    run(&mut line, &mut world, 40);
    // Exactly four at a time leaves two behind.
    assert_eq!(world.chests[&[0, 0, 0]], [stack("iron", 4), stack("iron", 4)]);
    assert_eq!(world.chests[&[0, 2, 0]][1].count, 2);
    assert_eq!(line.get(at).unwrap().count_label(), "4");

    line.get_mut(at).unwrap().filter = Filter { item: None, count: 99, up_to: true, max: 99 };
    assert_eq!(line.get(at).unwrap().count_label(), "*");
    line.set_state(at, Some(ChuteState { powered: true, ..SMART }));
    run(&mut line, &mut world, 20);
    assert_eq!(world.chests[&[0, 2, 0]][0].count, 64);
    assert_eq!(line.get_mut(at).unwrap().insert(&stack("iron", 1), true, &|f, i| f == i), 0);
    line.set_state(at, Some(SMART));
    run(&mut line, &mut world, 1);
    assert_eq!(line.get(at).unwrap().item, Some(stack("cobble", 64)));
}

#[test]
fn input_from_above_follows_the_airflow() {
    let mut line = chutes(&[([0, 1, 0], PLAIN), ([0, 2, 0], PLAIN), ([1, 3, 0], facing(Dir::East))]);
    let mut world = World::default();
    line.tick(&mut world);
    let open = |c: &Chutes<_>, p: Pos| c.get(p).unwrap().open_to_input;
    // Not under another chute, and not through the side of a bent one.
    assert!(!open(&line, [0, 1, 0]) && open(&line, [0, 2, 0]) && !open(&line, [1, 3, 0]));
    // Blowing up, only where other chutes take over.
    world.fans.insert([0, 0, 0], (Dir::Up, 64.0));
    line.tick(&mut world);
    assert!(open(&line, [0, 2, 0]));
    line.set_state([1, 3, 0], None);
    line.tick(&mut world);
    assert!(!open(&line, [0, 2, 0]));
}

#[test]
fn removing_a_chute_drops_its_item_and_wakes_its_neighbours() {
    let bent = facing(Dir::East);
    let mut line = chutes(&[([0, 0, 0], PLAIN), ([1, 1, 0], bent)]);
    line.get_mut([0, 0, 0]).unwrap().put(stack("iron", 2), 0.5);
    line.take_reshaped(|_| None);
    assert_eq!(line.set_state([0, 0, 0], None), Some(stack("iron", 2)));
    assert_eq!(line.take_reshaped(|_| None), [([1, 1, 0], PLAIN)]);
    // A new shape of the same chute keeps the item.
    line.get_mut([1, 1, 0]).unwrap().put(stack("iron", 2), 0.5);
    assert_eq!(line.set_state([1, 1, 0], Some(PLAIN)), None);
    assert!(line.get([1, 1, 0]).unwrap().item.is_some());
}

#[test]
fn air_particles_rise_to_their_target() {
    let end = air_particle_at([0.0; 3], 2.0, 0.5, (0.0, 0.0, true), 20, 20);
    assert_eq!(end, ([0.0, 2.0, 0.0], 7));
    let (at, frame) = air_particle_at([0.0; 3], 2.0, 0.5, (0.1, 90.0, false), 5, 20);
    assert!((at[1] - 1.0).abs() < 0.1 && at[0].abs() <= 0.1 && frame == 1);

    let mut line = chutes(&[([0, 1, 0], ChuteState { shape: Shape::Window, ..PLAIN })]);
    let mut world = World::default();
    line.tick(&mut world);
    let count = |c: &Chutes<_>| air_particles([0, 1, 0], c.get([0, 1, 0]).unwrap(), |_| true, || 0.0).len();
    assert_eq!(count(&line), 0);
    world.fans.insert([0, 2, 0], (Dir::Down, 128.0));
    line.tick(&mut world);
    // Out of the top, through the window and twice up from below.
    assert_eq!(count(&line), 4);
}

#[test]
fn air_survives_packing() {
    for travel in [-1.0, 1.0, 0.25, 3.0] {
        for drag in [0.5, 1.0, 2.0] {
            let (t, d) = unpack_air(pack_air(travel, drag));
            assert!((t - travel).abs() < 1e-9 && d == drag, "{travel} {drag}");
        }
    }
}
