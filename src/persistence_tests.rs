use super::*;
use crate::chutes::{ChuteState, Chutes};

struct Names;

/// For items without anything special.
struct Plain;

impl Items<ItemStack> for Plain {
    fn write(&self, _: &ItemStack) -> Option<Compound> {
        None
    }

    fn read(&self, _: &Compound) -> Option<ItemStack> {
        None
    }
}

impl Items<&'static str> for Names {
    fn write(&self, item: &&'static str) -> Option<Compound> {
        let mut c = Compound::new();
        put_text(&mut c, "id", item);
        Some(c)
    }

    fn read(&self, tag: &Compound) -> Option<&'static str> {
        ["dirt", "sand"].into_iter().find(|name| text(tag, "id").as_deref() == Some(name))
    }
}

fn moving(name: &'static str, count: u32, position: f32) -> Transported<&'static str> {
    Transported {
        stack: Stack { payload: name, count, maximum: 64 },
        position,
        previous_position: position - 0.25,
        side_offset: 0.5,
        previous_side_offset: 0.25,
        angle: 90,
        inserted_at: 1,
        inserted_from: Dir::West,
        locked: true,
        externally_locked: false,
        fan: Processing { kind: Some(ProcessingType::Splashing), time: 7 },
        scheduled_removal: false,
    }
}

#[test]
fn a_belt_keeps_its_items() {
    let inventory = Inventory {
        items: vec![moving("dirt", 5, 3.5), moving("sand", 1, 1.5)],
        pending: Vec::new(),
        positive: true,
    };
    let read = read_belt(&Names, &write_belt(&Names, &inventory).unwrap());
    assert_eq!(read.items, inventory.items);
    assert!(read.positive && read.pending.is_empty());
}

#[test]
fn items_on_their_way_in_take_their_place_on_the_belt() {
    for positive in [true, false] {
        let inventory = Inventory {
            items: vec![moving("dirt", 1, 2.0)],
            pending: vec![moving("sand", 1, 3.0), moving("sand", 1, 1.0)],
            positive,
        };
        let read = read_belt(&Names, &write_belt(&Names, &inventory).unwrap());
        let positions: Vec<f32> = read.items.iter().map(|i| i.position).collect();
        assert_eq!(positions, if positive { [3.0, 2.0, 1.0] } else { [1.0, 2.0, 3.0] });
    }
}

#[test]
fn items_leaving_a_belt_are_not_saved() {
    let mut gone = moving("dirt", 5, 3.5);
    gone.scheduled_removal = true;
    let inventory = Inventory { items: vec![gone], pending: Vec::new(), positive: false };
    assert!(write_belt(&Names, &inventory).is_none());
}

#[test]
fn an_unknown_item_does_not_take_the_others_with_it() {
    let inventory = Inventory {
        items: vec![moving("removed_mod_item", 5, 3.5), moving("sand", 1, 1.5)],
        pending: Vec::new(),
        positive: true,
    };
    let read = read_belt(&Names, &write_belt(&Names, &inventory).unwrap());
    assert_eq!(read.items.len(), 1);
    assert_eq!(read.items[0].stack.payload, "sand");
}

#[test]
fn a_moving_piston_keeps_the_blocks_it_carries() {
    let kind = Drives::Piston { facing: Dir::South, sticky: true };
    let mut piston = Actuator::new(kind);
    piston.set_mode(1);
    let run = Run { initial: 1, limit: 4, offset: 1.75, waiting: false, sequence_left: Some(0.5), payload: true };
    piston.resume(run);
    let held = Held { at: [0, 1, 0], state: "minecraft:oak_log[axis=x]".into(), ..Held::default() };
    let body = Body::loaded(vec![held], Vec::new(), kind.place([1, 2, 3], 1.75));
    let saved = write_actuator(&piston, Some(&body)).unwrap();
    let mut read = Actuator::new(kind);
    let loaded = read_actuator(&saved, [1, 2, 3], &mut read).unwrap();
    assert_eq!((read.run(), read.setting()), (Some(run), 1));
    assert_eq!(loaded.blocks[0].state, "minecraft:oak_log[axis=x]");
    assert_eq!(loaded.base.map(|b| b.pos), Some([1, 2, 3]));
    assert!(write_actuator(&Actuator::new(kind), None).is_none());
}

#[test]
fn machines_keep_what_they_hold() {
    let held = |id: &str, count| HeldItem::new(id, count);
    let mut basin = BasinState::default();
    assert!(write_basin(&Plain, &basin).is_none());
    basin.insert("minecraft:sand", 3, 64, false);
    basin.fill("minecraft:water", 250);
    basin.fill("minecraft:lava", 100);
    basin.filter = Some(HeldItem::new("minecraft:andesite", 1));
    basin.preferred = Some(Dir::East);
    basin.disabled = vec![Dir::North];
    let again = read_basin(&Plain, &write_basin(&Plain, &basin).unwrap());
    assert_eq!(again.core, basin.core);
    assert_eq!(again.filter.unwrap().item_id, "minecraft:andesite");
    assert_eq!((again.preferred, again.disabled), (basin.preferred, basin.disabled));

    let mill = MillstoneState {
        input: Some(held("minecraft:wheat", 9)),
        outputs: vec![held("create:wheat_flour", 2)],
        timer: 55,
    };
    let mill = read_millstone(&Plain, &write_millstone(&Plain, &mill).unwrap());
    assert_eq!((mill.input.unwrap().count, mill.outputs[0].count, mill.timer), (9, 2, 55));

    let burner = Burner { fuel: Fuel::Special, remaining: 1234, ..Burner::default() };
    let mut read = Burner::default();
    read_burner(&write_burner(&burner), &mut read);
    assert_eq!((read.fuel, read.remaining, read.creative), (Fuel::Special, 1234, false));
}

#[test]
fn chunks_follow_negative_positions() {
    assert_eq!(chunk_of([-1, 64, 16]), [-1, 1]);
    assert_eq!(chunk_of([-16, 64, -17]), [-1, -2]);
}

#[test]
fn a_chute_keeps_its_item_and_filter() {
    let smart = ChuteState { smart: true, ..ChuteState::DEFAULT };
    let mut chutes = Chutes::<&'static str>::default();
    chutes.set_state([0, 0, 0], Some(smart));
    let chute = chutes.get_mut([0, 0, 0]).unwrap();
    chute.put(Stack { payload: "sand", count: 9, maximum: 64 }, 0.375);
    chute.pull = -8.0;
    chute.filter.item = Some("sand");
    chute.filter.count = 7;
    chute.filter.up_to = false;
    let saved = write_chute(&Names, chute);

    let mut chutes = Chutes::<&'static str>::default();
    chutes.set_state([0, 0, 0], Some(smart));
    let chute = chutes.get_mut([0, 0, 0]).unwrap();
    read_chute(&Names, &saved, chute);
    assert_eq!(chute.item.as_ref().map(|s| (s.payload, s.count)), Some(("sand", 9)));
    assert_eq!((chute.position(), chute.pull), (0.375, -8.0));
    assert_eq!((chute.filter.item, chute.filter.count, chute.filter.up_to), (Some("sand"), 7, false));
}

#[test]
fn a_saw_goes_on_where_it_stopped() {
    let mut saw = SawState::default();
    assert!(saw.insert(HeldItem::new("minecraft:oak_log", 1), &|_, _| true));
    saw.cycle.remaining = 12.5;
    saw.cycle.recipe_index = 3;
    saw.filter = Some(HeldItem::new("minecraft:oak_planks", 1));
    let read = read_saw(&Plain, &write_saw(&Plain, &saw).unwrap());
    assert_eq!(read.input.unwrap().item_id, "minecraft:oak_log");
    assert_eq!((read.cycle, read.filter.unwrap().item_id.as_str()), (saw.cycle, "minecraft:oak_planks"));
    assert!(write_saw(&Plain, &SawState::default()).is_none());

    let mut crusher = Crusher::default();
    assert!(write_crusher(&Plain, &crusher).is_none());
    crusher.insert(HeldItem::new("minecraft:gravel", 7));
    crusher.cycle.remaining = 31.0;
    let read = read_crusher(&Plain, &write_crusher(&Plain, &crusher).unwrap());
    assert_eq!(read.input.map(|h| (h.item_id, h.count)), Some(("minecraft:gravel".into(), 7)));
    assert_eq!(read.cycle, crusher.cycle);
}

#[test]
fn a_sequenced_gearshift_goes_on_where_it_was() {
    let mut s = Sequencer::default();
    s.instructions.insert(1, Instruction::new(Kind::Delay, Modifier::BackFast, 40));
    s.redstone(true, false, -32.0, -32.0);
    s.detached = false;
    s.tick(-32.0, true);
    s.seen = (-32.0, 0.0);
    assert_eq!(read_sequencer(&write_sequencer(&s)), s);
    assert_eq!(read_sequencer(&write_sequencer(&Sequencer::default())), Sequencer::default());
}
