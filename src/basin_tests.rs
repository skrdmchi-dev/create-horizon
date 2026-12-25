use super::*;

fn names(recipes: &'static [BasinRecipe], id: &str) -> &'static BasinRecipe {
    recipes.iter().find(|r| r.id == id).unwrap()
}

#[test]
fn a_basin_keeps_one_stack_of_each_item() {
    let mut basin = BasinState::default();
    assert_eq!(basin.insert("minecraft:sand", 40, 64, false), 0);
    assert_eq!(basin.insert("minecraft:sand", 40, 64, true), 16);
    assert_eq!(basin.insert("minecraft:sand", 40, 64, false), 16);
    for i in 0..8 {
        assert_eq!(basin.insert(&format!("a:{i}"), 1, 64, false), 0);
    }
    assert_eq!(basin.insert("a:9", 1, 64, false), 1);
    assert_eq!((basin.take(0, 10, true), basin.take(0, 99, false), basin.take(0, 1, false)), (10, 64, 0));
}

#[test]
fn two_fluids_fit_and_a_third_does_not() {
    let mut basin = BasinState::default();
    assert!(basin.fill("minecraft:water", 1000));
    assert!(!basin.fill("minecraft:water", 1000));
    assert!(basin.fill("minecraft:milk", 250));
    assert!(!basin.fill("minecraft:lava", 250));
    assert_eq!(basin.first_fluid(), Some(("minecraft:water".into(), 1000)));
    basin.drain("minecraft:water", 1000);
    assert_eq!(basin.first_fluid(), Some(("minecraft:milk".into(), 250)));
}

#[test]
fn the_wrench_turns_a_spout_off_and_picks_another() {
    let mut basin = BasinState { facing: Some(Dir::East), preferred: Some(Dir::East), ..Default::default() };
    basin.wrenched(Dir::East);
    assert_eq!((basin.preferred, basin.disabled.clone()), (None, vec![Dir::East]));
    basin.facing = None;
    basin.wrenched(Dir::East);
    assert_eq!((basin.preferred, basin.disabled.clone()), (Some(Dir::East), vec![]));
}

#[test]
fn clicks_pour_fill_take_and_otherwise_pass() {
    let click = |item, sneaking| classify("create:basin[facing=down]", [0; 3], item, sneaking, Dir::Up, [0.5, 1.0, 0.5]);
    assert_eq!(click(Some("minecraft:milk_bucket"), false), Some(BasinClick::Fluid));
    assert_eq!(click(Some("minecraft:glass_bottle"), false), Some(BasinClick::Fluid));
    assert_eq!(click(Some("minecraft:iron_ingot"), false), None);
    assert_eq!(click(Some("create:mechanical_mixer"), false), None);
    assert_eq!(click(None, true), Some(BasinClick::Take));
    assert_eq!(click(Some("create:wrench"), false), Some(BasinClick::Wrench(Dir::Up)));
    let side = classify("create:basin[facing=down]", [0; 3], Some("minecraft:dirt"), false, Dir::North, [0.5, 0.75, 0.0]);
    assert_eq!(side, Some(BasinClick::Filter));
}

#[test]
fn recipes_are_all_there_with_the_longest_first() {
    for list in [MIXING, COMPACTING] {
        assert!(list.windows(2).all(|w| w[0].items.len() >= w[1].items.len()));
        // The engine's own limits.
        assert!(list.iter().all(|r| r.items.len() <= 9 && r.fluids.len() <= 2 && r.items.iter().all(|i| !i.is_empty())));
    }
    assert_eq!(names(MIXING, "create:mixing/tea").fluids.len(), 2);
    assert_eq!(names(COMPACTING, "minecraft:iron_block").items.len(), 9);
    assert!(names(COMPACTING, "create:compacting/blaze_cake").items[0].contains(&"minecraft:egg"));
    assert!(!MIXING.iter().any(|r| r.id == "minecraft:iron_block"));
    assert_eq!(crate::recipes::pressing_result("minecraft:sugar_cane"), Some(("minecraft:paper", 1)));
    assert_eq!(crate::recipes::pressing_result("minecraft:stone"), None);
}

#[test]
fn stirring_speeds_up_and_dies_down() {
    let mut basin = BasinState::default();
    basin.tick_display(true);
    assert_eq!(basin.rotation, [0.0, 2.0]);
    for _ in 0..200 {
        basin.tick_display(true);
    }
    assert!((basin.rotation[1] - basin.rotation[0] - 20.0).abs() < 0.01);
    for _ in 0..200 {
        basin.tick_display(false);
    }
    assert!(basin.rotation[1] - basin.rotation[0] < 0.01);
}
