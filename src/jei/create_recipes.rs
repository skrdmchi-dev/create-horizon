//! Written by `scripts/generate_jei_recipes.py`.

/// Create's own recipes, one per line, tabs between: page, id, ingredients, fluids, results,
/// fluid results, heat, extra. `@N` lines are lists of items that several recipes name.
pub const TABLE: &str = r#"@0	minecraft:white_wool,minecraft:orange_wool,minecraft:magenta_wool,minecraft:light_blue_wool,minecraft:yellow_wool,minecraft:lime_wool,minecraft:pink_wool,minecraft:gray_wool,minecraft:light_gray_wool,minecraft:cyan_wool,minecraft:purple_wool,minecraft:blue_wool,minecraft:brown_wool,minecraft:green_wool,minecraft:red_wool,minecraft:black_wool
@1	create:cut_asurine,create:cut_asurine_stairs,create:cut_asurine_wall,create:polished_cut_asurine,create:polished_cut_asurine_stairs,create:polished_cut_asurine_wall,create:cut_asurine_bricks,create:cut_asurine_brick_stairs,create:cut_asurine_brick_wall,create:small_asurine_bricks,create:small_asurine_brick_stairs,create:small_asurine_brick_wall,create:layered_asurine,create:asurine_pillar,create:asurine
@2	create:cut_crimsite,create:cut_crimsite_stairs,create:cut_crimsite_wall,create:polished_cut_crimsite,create:polished_cut_crimsite_stairs,create:polished_cut_crimsite_wall,create:cut_crimsite_bricks,create:cut_crimsite_brick_stairs,create:cut_crimsite_brick_wall,create:small_crimsite_bricks,create:small_crimsite_brick_stairs,create:small_crimsite_brick_wall,create:layered_crimsite,create:crimsite_pillar,create:crimsite
@3	create:cut_diorite,create:cut_diorite_stairs,create:cut_diorite_wall,create:polished_cut_diorite,create:polished_cut_diorite_stairs,create:polished_cut_diorite_wall,create:cut_diorite_bricks,create:cut_diorite_brick_stairs,create:cut_diorite_brick_wall,create:small_diorite_bricks,create:small_diorite_brick_stairs,create:small_diorite_brick_wall,create:layered_diorite,create:diorite_pillar,minecraft:diorite
@4	create:cut_ochrum,create:cut_ochrum_stairs,create:cut_ochrum_wall,create:polished_cut_ochrum,create:polished_cut_ochrum_stairs,create:polished_cut_ochrum_wall,create:cut_ochrum_bricks,create:cut_ochrum_brick_stairs,create:cut_ochrum_brick_wall,create:small_ochrum_bricks,create:small_ochrum_brick_stairs,create:small_ochrum_brick_wall,create:layered_ochrum,create:ochrum_pillar,create:ochrum
@5	create:cut_tuff,create:cut_tuff_stairs,create:cut_tuff_wall,create:polished_cut_tuff,create:polished_cut_tuff_stairs,create:polished_cut_tuff_wall,create:cut_tuff_bricks,create:cut_tuff_brick_stairs,create:cut_tuff_brick_wall,create:small_tuff_bricks,create:small_tuff_brick_stairs,create:small_tuff_brick_wall,create:layered_tuff,create:tuff_pillar,minecraft:tuff
@6	create:cut_veridium,create:cut_veridium_stairs,create:cut_veridium_wall,create:polished_cut_veridium,create:polished_cut_veridium_stairs,create:polished_cut_veridium_wall,create:cut_veridium_bricks,create:cut_veridium_brick_stairs,create:cut_veridium_brick_wall,create:small_veridium_bricks,create:small_veridium_brick_stairs,create:small_veridium_brick_wall,create:layered_veridium,create:veridium_pillar,create:veridium
@7	minecraft:glass,minecraft:tinted_glass,minecraft:white_stained_glass,minecraft:orange_stained_glass,minecraft:magenta_stained_glass,minecraft:light_blue_stained_glass,minecraft:yellow_stained_glass,minecraft:lime_stained_glass,minecraft:pink_stained_glass,minecraft:gray_stained_glass,minecraft:light_gray_stained_glass,minecraft:cyan_stained_glass,minecraft:purple_stained_glass,minecraft:blue_stained_glass,minecraft:brown_stained_glass,minecraft:green_stained_glass,minecraft:red_stained_glass,minecraft:black_stained_glass
@8	create:tiled_glass_pane,create:framed_glass_pane,create:horizontal_framed_glass_pane,create:vertical_framed_glass_pane,create:oak_window_pane,create:spruce_window_pane,create:birch_window_pane,create:jungle_window_pane,create:acacia_window_pane,create:dark_oak_window_pane,create:mangrove_window_pane,create:crimson_window_pane,create:warped_window_pane,create:cherry_window_pane,create:bamboo_window_pane,create:ornate_iron_window_pane,create:industrial_iron_window_pane,create:weathered_iron_window_pane,minecraft:glass_pane,minecraft:white_stained_glass_pane,minecraft:orange_stained_glass_pane,minecraft:magenta_stained_glass_pane,minecraft:light_blue_stained_glass_pane,minecraft:yellow_stained_glass_pane,minecraft:lime_stained_glass_pane,minecraft:pink_stained_glass_pane,minecraft:gray_stained_glass_pane,minecraft:light_gray_stained_glass_pane,minecraft:cyan_stained_glass_pane,minecraft:purple_stained_glass_pane,minecraft:blue_stained_glass_pane,minecraft:brown_stained_glass_pane,minecraft:green_stained_glass_pane,minecraft:red_stained_glass_pane,minecraft:black_stained_glass_pane
@9	minecraft:cobblestone,minecraft:mossy_cobblestone,minecraft:cobbled_deepslate
@10	minecraft:sand,minecraft:red_sand,minecraft:suspicious_sand
@11	minecraft:dirt,minecraft:coarse_dirt,minecraft:rooted_dirt
@12	minecraft:bamboo,minecraft:sugar_cane,minecraft:oak_sapling,minecraft:spruce_sapling,minecraft:birch_sapling,minecraft:jungle_sapling,minecraft:acacia_sapling,minecraft:dark_oak_sapling,minecraft:pale_oak_sapling,minecraft:azalea,minecraft:flowering_azalea,minecraft:mangrove_propagule,minecraft:cherry_sapling,minecraft:poplar_sapling
@13	minecraft:jungle_leaves,minecraft:oak_leaves,minecraft:spruce_leaves,minecraft:pale_oak_leaves,minecraft:dark_oak_leaves,minecraft:acacia_leaves,minecraft:birch_leaves,minecraft:azalea_leaves,minecraft:flowering_azalea_leaves,minecraft:mangrove_leaves,minecraft:cherry_leaves,minecraft:red_poplar_leaves,minecraft:orange_poplar_leaves,minecraft:yellow_poplar_leaves
@14	minecraft:egg,minecraft:blue_egg,minecraft:brown_egg
@15	minecraft:stripped_acacia_log,minecraft:stripped_birch_log,minecraft:stripped_cherry_log,minecraft:stripped_dark_oak_log,minecraft:stripped_jungle_log,minecraft:stripped_mangrove_log,minecraft:stripped_oak_log,minecraft:stripped_spruce_log,minecraft:stripped_bamboo_block,minecraft:stripped_crimson_stem,minecraft:stripped_warped_stem
@16	minecraft:stripped_acacia_wood,minecraft:stripped_birch_wood,minecraft:stripped_cherry_wood,minecraft:stripped_dark_oak_wood,minecraft:stripped_jungle_wood,minecraft:stripped_mangrove_wood,minecraft:stripped_oak_wood,minecraft:stripped_spruce_wood,minecraft:stripped_crimson_hyphae,minecraft:stripped_warped_hyphae
@17	minecraft:diamond_axe,minecraft:stone_axe,minecraft:golden_axe,minecraft:netherite_axe,minecraft:wooden_axe,minecraft:iron_axe,minecraft:copper_axe
@18	minecraft:oak_planks,minecraft:spruce_planks,minecraft:birch_planks,minecraft:jungle_planks,minecraft:acacia_planks,minecraft:dark_oak_planks,minecraft:pale_oak_planks,minecraft:crimson_planks,minecraft:warped_planks,minecraft:mangrove_planks,minecraft:bamboo_planks,minecraft:cherry_planks,minecraft:poplar_planks
@19	minecraft:stone,minecraft:granite,minecraft:diorite,minecraft:andesite,minecraft:deepslate,minecraft:tuff
@20	minecraft:stone_slab,minecraft:smooth_stone_slab,minecraft:andesite_slab
milling	create:milling/allium	minecraft:allium		minecraft:magenta_dye*2*1;minecraft:purple_dye*2*0.1;minecraft:pink_dye*1*0.1			
milling	create:milling/andesite	minecraft:andesite		minecraft:cobblestone*1*1			
milling	create:milling/azure_bluet	minecraft:azure_bluet		minecraft:light_gray_dye*2*1;minecraft:white_dye*2*0.1			
milling	create:milling/beetroot	minecraft:beetroot		minecraft:red_dye*2*1;minecraft:beetroot_seeds*1*0.1			
milling	create:milling/blue_orchid	minecraft:blue_orchid		minecraft:light_blue_dye*2*1;minecraft:light_gray_dye*1*0.05			
milling	create:milling/bone	minecraft:bone		minecraft:bone_meal*3*1;minecraft:white_dye*1*0.25;minecraft:bone_meal*3*0.25			
milling	create:milling/bone_meal	minecraft:bone_meal		minecraft:white_dye*2*1;minecraft:light_gray_dye*1*0.1			
milling	create:milling/cactus	minecraft:cactus		minecraft:green_dye*2*1;minecraft:green_dye*1*0.1			
milling	create:milling/calcite	minecraft:calcite		minecraft:bone_meal*1*0.75			
milling	create:milling/charcoal	minecraft:charcoal		minecraft:black_dye*1*1;minecraft:gray_dye*2*0.1			
milling	create:milling/clay	minecraft:clay		minecraft:clay_ball*4*1			
milling	create:milling/coal	minecraft:coal		minecraft:black_dye*2*1;minecraft:gray_dye*1*0.1			
milling	create:milling/cobblestone	minecraft:cobblestone		minecraft:gravel*1*1			
milling	create:milling/cocoa_beans	minecraft:cocoa_beans		minecraft:brown_dye*2*1;minecraft:brown_dye*1*0.1			
milling	create:milling/cornflower	minecraft:cornflower		minecraft:blue_dye*2*1			
milling	create:milling/dandelion	minecraft:dandelion		minecraft:yellow_dye*2*1;minecraft:yellow_dye*1*0.05			
milling	create:milling/dripstone_block	minecraft:dripstone_block		minecraft:clay_ball*1*1			
milling	create:milling/fern	minecraft:fern		minecraft:green_dye*1*1;minecraft:wheat_seeds*1*0.1			
milling	create:milling/granite	minecraft:granite		minecraft:red_sand*1*1			
milling	create:milling/gravel	minecraft:gravel		minecraft:flint*1*1			
milling	create:milling/ink_sac	minecraft:ink_sac		minecraft:black_dye*2*1;minecraft:gray_dye*1*0.1			
milling	create:milling/lapis_lazuli	minecraft:lapis_lazuli		minecraft:blue_dye*2*1;minecraft:blue_dye*1*0.1			
milling	create:milling/large_fern	minecraft:large_fern		minecraft:green_dye*2*1;minecraft:green_dye*1*0.5;minecraft:wheat_seeds*1*0.1			
milling	create:milling/lilac	minecraft:lilac		minecraft:magenta_dye*3*1;minecraft:magenta_dye*1*0.25;minecraft:purple_dye*1*0.25			
milling	create:milling/lily_of_the_valley	minecraft:lily_of_the_valley		minecraft:white_dye*2*1;minecraft:lime_dye*1*0.1;minecraft:white_dye*1*0.1			
milling	create:milling/orange_tulip	minecraft:orange_tulip		minecraft:orange_dye*2*1;minecraft:lime_dye*1*0.1			
milling	create:milling/oxeye_daisy	minecraft:oxeye_daisy		minecraft:light_gray_dye*2*1;minecraft:white_dye*1*0.2;minecraft:yellow_dye*1*0.05			
milling	create:milling/peony	minecraft:peony		minecraft:pink_dye*3*1;minecraft:magenta_dye*1*0.25;minecraft:pink_dye*1*0.25			
milling	create:milling/pink_petals	minecraft:pink_petals		minecraft:pink_dye*2*1;minecraft:lime_dye*1*0.1			
milling	create:milling/pink_tulip	minecraft:pink_tulip		minecraft:pink_dye*2*1;minecraft:lime_dye*1*0.1			
milling	create:milling/pitcher_plant	minecraft:pitcher_plant		minecraft:cyan_dye*4*1;minecraft:purple_dye*1*0.1			
milling	create:milling/poppy	minecraft:poppy		minecraft:red_dye*2*1;minecraft:green_dye*1*0.05			
milling	create:milling/red_tulip	minecraft:red_tulip		minecraft:red_dye*2*1;minecraft:lime_dye*1*0.1			
milling	create:milling/rose_bush	minecraft:rose_bush		minecraft:red_dye*3*1;minecraft:green_dye*2*0.05;minecraft:red_dye*2*0.25			
milling	create:milling/saddle	minecraft:saddle		minecraft:leather*2*1;minecraft:leather*2*0.5			
milling	create:milling/sandstone	minecraft:sandstone		minecraft:sand*1*1			
milling	create:milling/sea_pickle	minecraft:sea_pickle		minecraft:lime_dye*2*1;minecraft:green_dye*1*0.1			
milling	create:milling/short_grass	minecraft:short_grass		minecraft:wheat_seeds*1*0.25			
milling	create:milling/sugar_cane	minecraft:sugar_cane		minecraft:sugar*2*1;minecraft:sugar*1*0.1			
milling	create:milling/sunflower	minecraft:sunflower		minecraft:yellow_dye*3*1;minecraft:orange_dye*1*0.25;minecraft:yellow_dye*1*0.25			
milling	create:milling/tall_grass	minecraft:tall_grass		minecraft:wheat_seeds*1*0.5			
milling	create:milling/terracotta	minecraft:terracotta		minecraft:red_sand*1*1			
milling	create:milling/torchflower	minecraft:torchflower		minecraft:orange_dye*2*1;minecraft:green_dye*1*0.1			
milling	create:milling/wheat	minecraft:wheat		create:wheat_flour*1*1;create:wheat_flour*2*0.25;minecraft:wheat_seeds*1*0.25			
milling	create:milling/white_tulip	minecraft:white_tulip		minecraft:white_dye*2*1;minecraft:lime_dye*1*0.1			
milling	create:milling/wither_rose	minecraft:wither_rose		minecraft:black_dye*2*1;minecraft:black_dye*1*0.1			
milling	create:milling/wool	@0		minecraft:string*1*1			
crushing	create:crushing/amethyst_block	minecraft:amethyst_block		minecraft:amethyst_shard*3*1;minecraft:amethyst_shard*1*0.5			
crushing	create:crushing/amethyst_cluster	minecraft:amethyst_cluster		minecraft:amethyst_shard*7*1;minecraft:amethyst_shard*1*0.5			
crushing	create:crushing/asurine	create:asurine		create:crushed_raw_zinc*1*0.3;create:zinc_nugget*1*0.3			
crushing	create:crushing/asurine_recycling	@1		create:crushed_raw_zinc*1*0.3;create:zinc_nugget*1*0.3			
crushing	create:crushing/blaze_rod	minecraft:blaze_rod		minecraft:blaze_powder*3*1;minecraft:blaze_powder*3*0.25			
crushing	create:crushing/coal_ore	minecraft:coal_ore		minecraft:coal*1*1;minecraft:coal*1*0.75;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/copper_ore	minecraft:copper_ore		create:crushed_raw_copper*5*1;create:crushed_raw_copper*1*0.25;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/crimsite	create:crimsite		create:crushed_raw_iron*1*0.4;minecraft:iron_nugget*1*0.4			
crushing	create:crushing/crimsite_recycling	@2		create:crushed_raw_iron*1*0.4;minecraft:iron_nugget*1*0.4			
crushing	create:crushing/deepslate_coal_ore	minecraft:deepslate_coal_ore		minecraft:coal*2*1;minecraft:coal*1*0.25;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_copper_ore	minecraft:deepslate_copper_ore		create:crushed_raw_copper*7*1;create:crushed_raw_copper*1*0.25;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_diamond_ore	minecraft:deepslate_diamond_ore		minecraft:diamond*2*1;minecraft:diamond*1*0.25;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_emerald_ore	minecraft:deepslate_emerald_ore		minecraft:emerald*2*1;minecraft:emerald*1*0.25;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_gold_ore	minecraft:deepslate_gold_ore		create:crushed_raw_gold*2*1;create:crushed_raw_gold*1*0.25;create:experience_nugget*2*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_iron_ore	minecraft:deepslate_iron_ore		create:crushed_raw_iron*2*1;create:crushed_raw_iron*1*0.25;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_lapis_ore	minecraft:deepslate_lapis_ore		minecraft:lapis_lazuli*12*1;minecraft:lapis_lazuli*1*0.5;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_redstone_ore	minecraft:deepslate_redstone_ore		minecraft:redstone*7*1;minecraft:redstone*1*0.5;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/deepslate_zinc_ore	create:deepslate_zinc_ore		create:crushed_raw_zinc*2*1;create:crushed_raw_zinc*1*0.25;create:experience_nugget*1*0.75;minecraft:cobbled_deepslate*1*0.125			
crushing	create:crushing/diamond_horse_armor	minecraft:diamond_horse_armor		minecraft:diamond*1*1;minecraft:leather*2*0.5;minecraft:diamond*3*0.1;minecraft:string*2*0.25			
crushing	create:crushing/diamond_ore	minecraft:diamond_ore		minecraft:diamond*1*1;minecraft:diamond*1*0.75;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/diorite_recycling	@3		minecraft:quartz*1*0.25			
crushing	create:crushing/emerald_ore	minecraft:emerald_ore		minecraft:emerald*1*1;minecraft:emerald*1*0.75;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/gilded_blackstone	minecraft:gilded_blackstone		minecraft:gold_nugget*18*1;create:experience_nugget*1*0.75;minecraft:blackstone*1*0.125			
crushing	create:crushing/glowstone	minecraft:glowstone		minecraft:glowstone_dust*3*1;minecraft:glowstone_dust*1*0.5			
crushing	create:crushing/gold_ore	minecraft:gold_ore		create:crushed_raw_gold*1*1;create:crushed_raw_gold*1*0.75;create:experience_nugget*2*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/golden_horse_armor	minecraft:golden_horse_armor		minecraft:gold_ingot*2*1;minecraft:leather*2*0.5;minecraft:gold_ingot*2*0.5;minecraft:string*2*0.25;minecraft:gold_nugget*8*0.25			
crushing	create:crushing/gravel	minecraft:gravel		minecraft:sand*1*1;minecraft:flint*1*0.1;minecraft:clay_ball*1*0.05			
crushing	create:crushing/iron_horse_armor	minecraft:iron_horse_armor		minecraft:iron_ingot*2*1;minecraft:leather*1*0.5;minecraft:iron_ingot*1*0.5;minecraft:string*2*0.25;minecraft:iron_nugget*4*0.25			
crushing	create:crushing/iron_ore	minecraft:iron_ore		create:crushed_raw_iron*1*1;create:crushed_raw_iron*1*0.75;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/lapis_ore	minecraft:lapis_ore		minecraft:lapis_lazuli*10*1;minecraft:lapis_lazuli*1*0.5;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/leather_horse_armor	minecraft:leather_horse_armor		minecraft:leather*2*1;minecraft:leather*2*0.5			
crushing	create:crushing/nether_gold_ore	minecraft:nether_gold_ore		minecraft:gold_nugget*18*1;create:experience_nugget*1*0.75;minecraft:netherrack*1*0.125			
crushing	create:crushing/nether_quartz_ore	minecraft:nether_quartz_ore		minecraft:quartz*2*1;minecraft:quartz*1*0.25;create:experience_nugget*1*0.75;minecraft:netherrack*1*0.125			
crushing	create:crushing/nether_wart_block	minecraft:nether_wart_block		minecraft:nether_wart*1*0.25			
crushing	create:crushing/obsidian	minecraft:obsidian		create:powdered_obsidian*1*1;minecraft:obsidian*1*0.75			
crushing	create:crushing/ochrum	create:ochrum		create:crushed_raw_gold*1*0.2;minecraft:gold_nugget*1*0.2			
crushing	create:crushing/ochrum_recycling	@4		create:crushed_raw_gold*1*0.2;minecraft:gold_nugget*1*0.2			
crushing	create:crushing/prismarine_crystals	minecraft:prismarine_crystals		minecraft:quartz*1*1;minecraft:quartz*2*0.5;minecraft:glowstone_dust*2*0.1			
crushing	create:crushing/raw_copper	minecraft:raw_copper		create:crushed_raw_copper*1*1;create:experience_nugget*1*0.75			
crushing	create:crushing/raw_copper_block	minecraft:raw_copper_block		create:crushed_raw_copper*9*1;create:experience_nugget*9*0.75			
crushing	create:crushing/raw_gold	minecraft:raw_gold		create:crushed_raw_gold*1*1;create:experience_nugget*2*0.75			
crushing	create:crushing/raw_gold_block	minecraft:raw_gold_block		create:crushed_raw_gold*9*1;create:experience_nugget*18*0.75			
crushing	create:crushing/raw_iron	minecraft:raw_iron		create:crushed_raw_iron*1*1;create:experience_nugget*1*0.75			
crushing	create:crushing/raw_iron_block	minecraft:raw_iron_block		create:crushed_raw_iron*9*1;create:experience_nugget*9*0.75			
crushing	create:crushing/raw_zinc	create:raw_zinc		create:crushed_raw_zinc*1*1;create:experience_nugget*1*0.75			
crushing	create:crushing/raw_zinc_block	create:raw_zinc_block		create:crushed_raw_zinc*9*1;create:experience_nugget*9*0.75			
crushing	create:crushing/redstone_ore	minecraft:redstone_ore		minecraft:redstone*6*1;minecraft:redstone*1*0.5;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
crushing	create:crushing/tuff	minecraft:tuff		minecraft:flint*1*0.25;minecraft:gold_nugget*1*0.1;create:copper_nugget*1*0.1;create:zinc_nugget*1*0.1;minecraft:iron_nugget*1*0.1			
crushing	create:crushing/tuff_recycling	@5		minecraft:flint*1*0.25;minecraft:gold_nugget*1*0.1;create:copper_nugget*1*0.1;create:zinc_nugget*1*0.1;minecraft:iron_nugget*1*0.1			
crushing	create:crushing/veridium	create:veridium		create:crushed_raw_copper*1*0.8;create:copper_nugget*1*0.8			
crushing	create:crushing/veridium_recycling	@6		create:crushed_raw_copper*1*0.8;create:copper_nugget*1*0.8			
crushing	create:crushing/wool	@0		minecraft:string*2*1;minecraft:string*1*0.5			
crushing	create:crushing/zinc_ore	create:zinc_ore		create:crushed_raw_zinc*1*1;create:crushed_raw_zinc*1*0.75;create:experience_nugget*1*0.75;minecraft:cobblestone*1*0.125			
pressing	create:pressing/brass_ingot	create:brass_ingot		create:brass_sheet*1*1			
pressing	create:pressing/cardboard	create:pulp		create:cardboard*1*1			
pressing	create:pressing/copper_ingot	minecraft:copper_ingot		create:copper_sheet*1*1			
pressing	create:pressing/gold_ingot	minecraft:gold_ingot		create:golden_sheet*1*1			
pressing	create:pressing/iron_ingot	minecraft:iron_ingot		create:iron_sheet*1*1			
pressing	create:pressing/path_from_grass	minecraft:grass_block		minecraft:dirt_path*1*1			
pressing	create:pressing/sugar_cane	minecraft:sugar_cane		minecraft:paper*1*1			
fan_washing	create:splashing/crushed_raw_copper	create:crushed_raw_copper		create:copper_nugget*9*1;minecraft:clay_ball*1*0.5			
fan_washing	create:splashing/crushed_raw_gold	create:crushed_raw_gold		minecraft:gold_nugget*9*1;minecraft:quartz*1*0.5			
fan_washing	create:splashing/crushed_raw_iron	create:crushed_raw_iron		minecraft:iron_nugget*9*1;minecraft:redstone*1*0.75			
fan_washing	create:splashing/crushed_raw_zinc	create:crushed_raw_zinc		create:zinc_nugget*9*1;minecraft:gunpowder*1*0.25			
fan_washing	create:splashing/gravel	minecraft:gravel		minecraft:flint*1*0.25;minecraft:iron_nugget*1*0.125			
fan_washing	create:splashing/ice	minecraft:ice		minecraft:packed_ice*1*1			
fan_washing	create:splashing/industrial_iron_block	create:industrial_iron_block		create:weathered_iron_block*1*1			
fan_washing	create:splashing/industrial_iron_window	create:industrial_iron_window		create:weathered_iron_window*1*1			
fan_washing	create:splashing/industrial_iron_window_pane	create:industrial_iron_window_pane		create:weathered_iron_window_pane*1*1			
fan_washing	create:splashing/magma_block	minecraft:magma_block		minecraft:obsidian*1*1			
fan_washing	create:splashing/red_sand	minecraft:red_sand		minecraft:gold_nugget*3*0.125;minecraft:dead_bush*1*0.05			
fan_washing	create:splashing/sand	minecraft:sand		minecraft:clay_ball*1*0.25			
fan_washing	create:splashing/soul_sand	minecraft:soul_sand		minecraft:quartz*4*0.125;minecraft:gold_nugget*1*0.02			
fan_washing	create:splashing/stained_glass	@7		minecraft:glass*1*1			
fan_washing	create:splashing/stained_glass_pane	@8		minecraft:glass_pane*1*1			
fan_washing	create:splashing/wheat_flour	create:wheat_flour		create:dough*1*1			
fan_washing	create:splashing/wool	@0		minecraft:white_wool*1*1			
fan_haunting	create:haunting/blackstone	@9		minecraft:blackstone*1*1			
fan_haunting	create:haunting/crimson_fungus	minecraft:red_mushroom		minecraft:crimson_fungus*1*1			
fan_haunting	create:haunting/glow_berries	minecraft:sweet_berries		minecraft:glow_berries*1*1			
fan_haunting	create:haunting/glow_ink_sac	minecraft:ink_sac		minecraft:glow_ink_sac*1*1			
fan_haunting	create:haunting/haunted_bell	create:peculiar_bell		create:haunted_bell*1*1			
fan_haunting	create:haunting/infested_chiseled_stone_bricks	minecraft:chiseled_stone_bricks		minecraft:infested_chiseled_stone_bricks*1*1			
fan_haunting	create:haunting/infested_cracked_stone_bricks	minecraft:cracked_stone_bricks		minecraft:infested_cracked_stone_bricks*1*1			
fan_haunting	create:haunting/infested_deepslate	minecraft:deepslate		minecraft:infested_deepslate*1*1			
fan_haunting	create:haunting/infested_mossy_stone_bricks	minecraft:mossy_stone_bricks		minecraft:infested_mossy_stone_bricks*1*1			
fan_haunting	create:haunting/infested_stone	minecraft:stone		minecraft:infested_stone*1*1			
fan_haunting	create:haunting/infested_stone_bricks	minecraft:stone_bricks		minecraft:infested_stone_bricks*1*1			
fan_haunting	create:haunting/lapis_recycling	minecraft:lapis_lazuli		minecraft:prismarine_shard*1*0.75;minecraft:prismarine_crystals*1*0.125			
fan_haunting	create:haunting/nether_brick	minecraft:brick		minecraft:nether_brick*1*1			
fan_haunting	create:haunting/poisonous_potato	minecraft:potato		minecraft:poisonous_potato*1*1			
fan_haunting	create:haunting/soul_campfire	minecraft:campfire		minecraft:soul_campfire*1*1			
fan_haunting	create:haunting/soul_lantern	minecraft:lantern		minecraft:soul_lantern*1*1			
fan_haunting	create:haunting/soul_sand	@10		minecraft:soul_sand*1*1			
fan_haunting	create:haunting/soul_soil	@11		minecraft:soul_soil*1*1			
fan_haunting	create:haunting/soul_torch	minecraft:torch		minecraft:soul_torch*1*1			
fan_haunting	create:haunting/warped_fungus	minecraft:brown_mushroom		minecraft:warped_fungus*1*1			
mixing	create:mixing/andesite_alloy	minecraft:andesite;minecraft:iron_nugget		create:andesite_alloy*1*1			
mixing	create:mixing/andesite_alloy_from_zinc	minecraft:andesite;create:zinc_nugget		create:andesite_alloy*1*1			
mixing	create:mixing/brass_ingot	minecraft:copper_ingot;create:zinc_ingot		create:brass_ingot*2*1		heated	
mixing	create:mixing/cardboard_pulp	@12;@12;@12;@12	minecraft:water*250	create:pulp*1*1			
mixing	create:mixing/chocolate	minecraft:sugar;minecraft:cocoa_beans	minecraft:milk*250		create:chocolate*250	heated	
mixing	create:mixing/chocolate_melting	create:bar_of_chocolate			create:chocolate*250	heated	
mixing	create:mixing/dough_by_mixing	create:wheat_flour	minecraft:water*1000	create:dough*1*1			
mixing	create:mixing/honey	minecraft:honey_block			create:honey*1000	heated	
mixing	create:mixing/lava_from_cobble	@9			minecraft:lava*50	superheated	
mixing	create:mixing/mud_by_mixing	@11	minecraft:water*250	minecraft:mud*1*1			
mixing	create:mixing/tea	@13	minecraft:water*250;minecraft:milk*250		create:tea*500	heated	
packing	create:compacting/andesite_from_flint	minecraft:flint;minecraft:flint;minecraft:gravel	minecraft:lava*100	minecraft:andesite*1*1			
packing	create:compacting/blaze_cake	@14;minecraft:sugar;create:cinder_flour		create:blaze_cake_base*1*1			
packing	create:compacting/chocolate		create:chocolate*250	create:bar_of_chocolate*1*1			
packing	create:compacting/diorite_from_flint	minecraft:flint;minecraft:flint;minecraft:calcite	minecraft:lava*100	minecraft:diorite*1*1			
packing	create:compacting/granite_from_flint	minecraft:flint;minecraft:flint;minecraft:red_sand	minecraft:lava*100	minecraft:granite*1*1			
packing	create:compacting/honey		create:honey*1000	minecraft:honey_block*1*1			
packing	create:compacting/ice	minecraft:snow_block;minecraft:snow_block;minecraft:snow_block;minecraft:snow_block;minecraft:snow_block;minecraft:snow_block;minecraft:snow_block;minecraft:snow_block;minecraft:snow_block		minecraft:ice*1*1			
sawing	create:cutting/andesite_alloy	create:andesite_alloy		create:shaft*6*1			
sawing	create:cutting/bamboo_planks	minecraft:bamboo_planks		minecraft:bamboo_mosaic*1*1			
sandpaper_polishing	create:sandpaper_polishing/rose_quartz	create:rose_quartz		create:polished_rose_quartz*1*1			
item_application	create:item_application/andesite_casing_from_log	@15;create:andesite_alloy		create:andesite_casing*1*1			
item_application	create:item_application/andesite_casing_from_wood	@16;create:andesite_alloy		create:andesite_casing*1*1			
item_application	create:item_application/bound_cardboard_inworld	create:cardboard_block;minecraft:string		create:bound_cardboard_block*1*1			
item_application	create:item_application/brass_casing_from_log	@15;create:brass_ingot		create:brass_casing*1*1			
item_application	create:item_application/brass_casing_from_wood	@16;create:brass_ingot		create:brass_casing*1*1			
item_application	create:item_application/copper_casing_from_log	@15;minecraft:copper_ingot		create:copper_casing*1*1			
item_application	create:item_application/copper_casing_from_wood	@16;minecraft:copper_ingot		create:copper_casing*1*1			
item_application	create:item_application/railway_casing	create:brass_casing;create:sturdy_sheet		create:railway_casing*1*1			
deploying	create:deploying/chiseled_copper_from_deoxidising	minecraft:exposed_chiseled_copper;@17		minecraft:chiseled_copper*1*1			keep
deploying	create:deploying/chiseled_copper_from_removing_wax	minecraft:waxed_chiseled_copper;@17		minecraft:chiseled_copper*1*1			keep
deploying	create:deploying/cogwheel	create:shaft;@18		create:cogwheel*1*1			
deploying	create:deploying/copper_block_from_deoxidising	minecraft:exposed_copper;@17		minecraft:copper_block*1*1			keep
deploying	create:deploying/copper_block_from_removing_wax	minecraft:waxed_copper_block;@17		minecraft:copper_block*1*1			keep
deploying	create:deploying/copper_bulb_from_deoxidising	minecraft:exposed_copper_bulb;@17		minecraft:copper_bulb*1*1			keep
deploying	create:deploying/copper_bulb_from_removing_wax	minecraft:waxed_copper_bulb;@17		minecraft:copper_bulb*1*1			keep
deploying	create:deploying/copper_door_from_deoxidising	minecraft:exposed_copper_door;@17		minecraft:copper_door*1*1			keep
deploying	create:deploying/copper_door_from_removing_wax	minecraft:waxed_copper_door;@17		minecraft:copper_door*1*1			keep
deploying	create:deploying/copper_grate_from_deoxidising	minecraft:exposed_copper_grate;@17		minecraft:copper_grate*1*1			keep
deploying	create:deploying/copper_grate_from_removing_wax	minecraft:waxed_copper_grate;@17		minecraft:copper_grate*1*1			keep
deploying	create:deploying/copper_shingle_slab_from_deoxidising	create:exposed_copper_shingle_slab;@17		create:copper_shingle_slab*1*1			keep
deploying	create:deploying/copper_shingle_slab_from_removing_wax	create:waxed_copper_shingle_slab;@17		create:copper_shingle_slab*1*1			keep
deploying	create:deploying/copper_shingle_stairs_from_deoxidising	create:exposed_copper_shingle_stairs;@17		create:copper_shingle_stairs*1*1			keep
deploying	create:deploying/copper_shingle_stairs_from_removing_wax	create:waxed_copper_shingle_stairs;@17		create:copper_shingle_stairs*1*1			keep
deploying	create:deploying/copper_shingles_from_deoxidising	create:exposed_copper_shingles;@17		create:copper_shingles*1*1			keep
deploying	create:deploying/copper_shingles_from_removing_wax	create:waxed_copper_shingles;@17		create:copper_shingles*1*1			keep
deploying	create:deploying/copper_tile_slab_from_deoxidising	create:exposed_copper_tile_slab;@17		create:copper_tile_slab*1*1			keep
deploying	create:deploying/copper_tile_slab_from_removing_wax	create:waxed_copper_tile_slab;@17		create:copper_tile_slab*1*1			keep
deploying	create:deploying/copper_tile_stairs_from_deoxidising	create:exposed_copper_tile_stairs;@17		create:copper_tile_stairs*1*1			keep
deploying	create:deploying/copper_tile_stairs_from_removing_wax	create:waxed_copper_tile_stairs;@17		create:copper_tile_stairs*1*1			keep
deploying	create:deploying/copper_tiles_from_deoxidising	create:exposed_copper_tiles;@17		create:copper_tiles*1*1			keep
deploying	create:deploying/copper_tiles_from_removing_wax	create:waxed_copper_tiles;@17		create:copper_tiles*1*1			keep
deploying	create:deploying/copper_trapdoor_from_deoxidising	minecraft:exposed_copper_trapdoor;@17		minecraft:copper_trapdoor*1*1			keep
deploying	create:deploying/copper_trapdoor_from_removing_wax	minecraft:waxed_copper_trapdoor;@17		minecraft:copper_trapdoor*1*1			keep
deploying	create:deploying/cut_copper_from_deoxidising	minecraft:exposed_cut_copper;@17		minecraft:cut_copper*1*1			keep
deploying	create:deploying/cut_copper_from_removing_wax	minecraft:waxed_cut_copper;@17		minecraft:cut_copper*1*1			keep
deploying	create:deploying/cut_copper_slab_from_deoxidising	minecraft:exposed_cut_copper_slab;@17		minecraft:cut_copper_slab*1*1			keep
deploying	create:deploying/cut_copper_slab_from_removing_wax	minecraft:waxed_cut_copper_slab;@17		minecraft:cut_copper_slab*1*1			keep
deploying	create:deploying/cut_copper_stairs_from_deoxidising	minecraft:exposed_cut_copper_stairs;@17		minecraft:cut_copper_stairs*1*1			keep
deploying	create:deploying/cut_copper_stairs_from_removing_wax	minecraft:waxed_cut_copper_stairs;@17		minecraft:cut_copper_stairs*1*1			keep
deploying	create:deploying/exposed_chiseled_copper_from_deoxidising	minecraft:weathered_chiseled_copper;@17		minecraft:exposed_chiseled_copper*1*1			keep
deploying	create:deploying/exposed_chiseled_copper_from_removing_wax	minecraft:waxed_exposed_chiseled_copper;@17		minecraft:exposed_chiseled_copper*1*1			keep
deploying	create:deploying/exposed_copper_bulb_from_deoxidising	minecraft:weathered_copper_bulb;@17		minecraft:exposed_copper_bulb*1*1			keep
deploying	create:deploying/exposed_copper_bulb_from_removing_wax	minecraft:waxed_exposed_copper_bulb;@17		minecraft:exposed_copper_bulb*1*1			keep
deploying	create:deploying/exposed_copper_door_from_deoxidising	minecraft:weathered_copper_door;@17		minecraft:exposed_copper_door*1*1			keep
deploying	create:deploying/exposed_copper_door_from_removing_wax	minecraft:waxed_exposed_copper_door;@17		minecraft:exposed_copper_door*1*1			keep
deploying	create:deploying/exposed_copper_from_deoxidising	minecraft:weathered_copper;@17		minecraft:exposed_copper*1*1			keep
deploying	create:deploying/exposed_copper_from_removing_wax	minecraft:waxed_exposed_copper;@17		minecraft:exposed_copper*1*1			keep
deploying	create:deploying/exposed_copper_grate_from_deoxidising	minecraft:weathered_copper_grate;@17		minecraft:exposed_copper_grate*1*1			keep
deploying	create:deploying/exposed_copper_grate_from_removing_wax	minecraft:waxed_exposed_copper_grate;@17		minecraft:exposed_copper_grate*1*1			keep
deploying	create:deploying/exposed_copper_shingle_slab_from_deoxidising	create:weathered_copper_shingle_slab;@17		create:exposed_copper_shingle_slab*1*1			keep
deploying	create:deploying/exposed_copper_shingle_slab_from_removing_wax	create:waxed_exposed_copper_shingle_slab;@17		create:exposed_copper_shingle_slab*1*1			keep
deploying	create:deploying/exposed_copper_shingle_stairs_from_deoxidising	create:weathered_copper_shingle_stairs;@17		create:exposed_copper_shingle_stairs*1*1			keep
deploying	create:deploying/exposed_copper_shingle_stairs_from_removing_wax	create:waxed_exposed_copper_shingle_stairs;@17		create:exposed_copper_shingle_stairs*1*1			keep
deploying	create:deploying/exposed_copper_shingles_from_deoxidising	create:weathered_copper_shingles;@17		create:exposed_copper_shingles*1*1			keep
deploying	create:deploying/exposed_copper_shingles_from_removing_wax	create:waxed_exposed_copper_shingles;@17		create:exposed_copper_shingles*1*1			keep
deploying	create:deploying/exposed_copper_tile_slab_from_deoxidising	create:weathered_copper_tile_slab;@17		create:exposed_copper_tile_slab*1*1			keep
deploying	create:deploying/exposed_copper_tile_slab_from_removing_wax	create:waxed_exposed_copper_tile_slab;@17		create:exposed_copper_tile_slab*1*1			keep
deploying	create:deploying/exposed_copper_tile_stairs_from_deoxidising	create:weathered_copper_tile_stairs;@17		create:exposed_copper_tile_stairs*1*1			keep
deploying	create:deploying/exposed_copper_tile_stairs_from_removing_wax	create:waxed_exposed_copper_tile_stairs;@17		create:exposed_copper_tile_stairs*1*1			keep
deploying	create:deploying/exposed_copper_tiles_from_deoxidising	create:weathered_copper_tiles;@17		create:exposed_copper_tiles*1*1			keep
deploying	create:deploying/exposed_copper_tiles_from_removing_wax	create:waxed_exposed_copper_tiles;@17		create:exposed_copper_tiles*1*1			keep
deploying	create:deploying/exposed_copper_trapdoor_from_deoxidising	minecraft:weathered_copper_trapdoor;@17		minecraft:exposed_copper_trapdoor*1*1			keep
deploying	create:deploying/exposed_copper_trapdoor_from_removing_wax	minecraft:waxed_exposed_copper_trapdoor;@17		minecraft:exposed_copper_trapdoor*1*1			keep
deploying	create:deploying/exposed_cut_copper_from_deoxidising	minecraft:weathered_cut_copper;@17		minecraft:exposed_cut_copper*1*1			keep
deploying	create:deploying/exposed_cut_copper_from_removing_wax	minecraft:waxed_exposed_cut_copper;@17		minecraft:exposed_cut_copper*1*1			keep
deploying	create:deploying/exposed_cut_copper_slab_from_deoxidising	minecraft:weathered_cut_copper_slab;@17		minecraft:exposed_cut_copper_slab*1*1			keep
deploying	create:deploying/exposed_cut_copper_slab_from_removing_wax	minecraft:waxed_exposed_cut_copper_slab;@17		minecraft:exposed_cut_copper_slab*1*1			keep
deploying	create:deploying/exposed_cut_copper_stairs_from_deoxidising	minecraft:weathered_cut_copper_stairs;@17		minecraft:exposed_cut_copper_stairs*1*1			keep
deploying	create:deploying/exposed_cut_copper_stairs_from_removing_wax	minecraft:waxed_exposed_cut_copper_stairs;@17		minecraft:exposed_cut_copper_stairs*1*1			keep
deploying	create:deploying/large_cogwheel	create:cogwheel;@18		create:large_cogwheel*1*1			
deploying	create:deploying/oxidized_chiseled_copper_from_removing_wax	minecraft:waxed_oxidized_chiseled_copper;@17		minecraft:oxidized_chiseled_copper*1*1			keep
deploying	create:deploying/oxidized_copper_bulb_from_removing_wax	minecraft:waxed_oxidized_copper_bulb;@17		minecraft:oxidized_copper_bulb*1*1			keep
deploying	create:deploying/oxidized_copper_door_from_removing_wax	minecraft:waxed_oxidized_copper_door;@17		minecraft:oxidized_copper_door*1*1			keep
deploying	create:deploying/oxidized_copper_from_removing_wax	minecraft:waxed_oxidized_copper;@17		minecraft:oxidized_copper*1*1			keep
deploying	create:deploying/oxidized_copper_grate_from_removing_wax	minecraft:waxed_oxidized_copper_grate;@17		minecraft:oxidized_copper_grate*1*1			keep
deploying	create:deploying/oxidized_copper_shingle_slab_from_removing_wax	create:waxed_oxidized_copper_shingle_slab;@17		create:oxidized_copper_shingle_slab*1*1			keep
deploying	create:deploying/oxidized_copper_shingle_stairs_from_removing_wax	create:waxed_oxidized_copper_shingle_stairs;@17		create:oxidized_copper_shingle_stairs*1*1			keep
deploying	create:deploying/oxidized_copper_shingles_from_removing_wax	create:waxed_oxidized_copper_shingles;@17		create:oxidized_copper_shingles*1*1			keep
deploying	create:deploying/oxidized_copper_tile_slab_from_removing_wax	create:waxed_oxidized_copper_tile_slab;@17		create:oxidized_copper_tile_slab*1*1			keep
deploying	create:deploying/oxidized_copper_tile_stairs_from_removing_wax	create:waxed_oxidized_copper_tile_stairs;@17		create:oxidized_copper_tile_stairs*1*1			keep
deploying	create:deploying/oxidized_copper_tiles_from_removing_wax	create:waxed_oxidized_copper_tiles;@17		create:oxidized_copper_tiles*1*1			keep
deploying	create:deploying/oxidized_copper_trapdoor_from_removing_wax	minecraft:waxed_oxidized_copper_trapdoor;@17		minecraft:oxidized_copper_trapdoor*1*1			keep
deploying	create:deploying/oxidized_cut_copper_from_removing_wax	minecraft:waxed_oxidized_cut_copper;@17		minecraft:oxidized_cut_copper*1*1			keep
deploying	create:deploying/oxidized_cut_copper_slab_from_removing_wax	minecraft:waxed_oxidized_cut_copper_slab;@17		minecraft:oxidized_cut_copper_slab*1*1			keep
deploying	create:deploying/oxidized_cut_copper_stairs_from_removing_wax	minecraft:waxed_oxidized_cut_copper_stairs;@17		minecraft:oxidized_cut_copper_stairs*1*1			keep
deploying	create:deploying/waxed_chiseled_copper_from_adding_wax	minecraft:chiseled_copper;minecraft:honeycomb_block		minecraft:waxed_chiseled_copper*1*1			keep
deploying	create:deploying/waxed_copper_block_from_adding_wax	minecraft:copper_block;minecraft:honeycomb_block		minecraft:waxed_copper_block*1*1			keep
deploying	create:deploying/waxed_copper_bulb_from_adding_wax	minecraft:copper_bulb;minecraft:honeycomb_block		minecraft:waxed_copper_bulb*1*1			keep
deploying	create:deploying/waxed_copper_door_from_adding_wax	minecraft:copper_door;minecraft:honeycomb_block		minecraft:waxed_copper_door*1*1			keep
deploying	create:deploying/waxed_copper_grate_from_adding_wax	minecraft:copper_grate;minecraft:honeycomb_block		minecraft:waxed_copper_grate*1*1			keep
deploying	create:deploying/waxed_copper_shingle_slab_from_adding_wax	create:copper_shingle_slab;minecraft:honeycomb_block		create:waxed_copper_shingle_slab*1*1			keep
deploying	create:deploying/waxed_copper_shingle_stairs_from_adding_wax	create:copper_shingle_stairs;minecraft:honeycomb_block		create:waxed_copper_shingle_stairs*1*1			keep
deploying	create:deploying/waxed_copper_shingles_from_adding_wax	create:copper_shingles;minecraft:honeycomb_block		create:waxed_copper_shingles*1*1			keep
deploying	create:deploying/waxed_copper_tile_slab_from_adding_wax	create:copper_tile_slab;minecraft:honeycomb_block		create:waxed_copper_tile_slab*1*1			keep
deploying	create:deploying/waxed_copper_tile_stairs_from_adding_wax	create:copper_tile_stairs;minecraft:honeycomb_block		create:waxed_copper_tile_stairs*1*1			keep
deploying	create:deploying/waxed_copper_tiles_from_adding_wax	create:copper_tiles;minecraft:honeycomb_block		create:waxed_copper_tiles*1*1			keep
deploying	create:deploying/waxed_copper_trapdoor_from_adding_wax	minecraft:copper_trapdoor;minecraft:honeycomb_block		minecraft:waxed_copper_trapdoor*1*1			keep
deploying	create:deploying/waxed_cut_copper_from_adding_wax	minecraft:cut_copper;minecraft:honeycomb_block		minecraft:waxed_cut_copper*1*1			keep
deploying	create:deploying/waxed_cut_copper_slab_from_adding_wax	minecraft:cut_copper_slab;minecraft:honeycomb_block		minecraft:waxed_cut_copper_slab*1*1			keep
deploying	create:deploying/waxed_cut_copper_stairs_from_adding_wax	minecraft:cut_copper_stairs;minecraft:honeycomb_block		minecraft:waxed_cut_copper_stairs*1*1			keep
deploying	create:deploying/waxed_exposed_chiseled_copper_from_adding_wax	minecraft:exposed_chiseled_copper;minecraft:honeycomb_block		minecraft:waxed_exposed_chiseled_copper*1*1			keep
deploying	create:deploying/waxed_exposed_copper_bulb_from_adding_wax	minecraft:exposed_copper_bulb;minecraft:honeycomb_block		minecraft:waxed_exposed_copper_bulb*1*1			keep
deploying	create:deploying/waxed_exposed_copper_door_from_adding_wax	minecraft:exposed_copper_door;minecraft:honeycomb_block		minecraft:waxed_exposed_copper_door*1*1			keep
deploying	create:deploying/waxed_exposed_copper_from_adding_wax	minecraft:exposed_copper;minecraft:honeycomb_block		minecraft:waxed_exposed_copper*1*1			keep
deploying	create:deploying/waxed_exposed_copper_grate_from_adding_wax	minecraft:exposed_copper_grate;minecraft:honeycomb_block		minecraft:waxed_exposed_copper_grate*1*1			keep
deploying	create:deploying/waxed_exposed_copper_shingle_slab_from_adding_wax	create:exposed_copper_shingle_slab;minecraft:honeycomb_block		create:waxed_exposed_copper_shingle_slab*1*1			keep
deploying	create:deploying/waxed_exposed_copper_shingle_stairs_from_adding_wax	create:exposed_copper_shingle_stairs;minecraft:honeycomb_block		create:waxed_exposed_copper_shingle_stairs*1*1			keep
deploying	create:deploying/waxed_exposed_copper_shingles_from_adding_wax	create:exposed_copper_shingles;minecraft:honeycomb_block		create:waxed_exposed_copper_shingles*1*1			keep
deploying	create:deploying/waxed_exposed_copper_tile_slab_from_adding_wax	create:exposed_copper_tile_slab;minecraft:honeycomb_block		create:waxed_exposed_copper_tile_slab*1*1			keep
deploying	create:deploying/waxed_exposed_copper_tile_stairs_from_adding_wax	create:exposed_copper_tile_stairs;minecraft:honeycomb_block		create:waxed_exposed_copper_tile_stairs*1*1			keep
deploying	create:deploying/waxed_exposed_copper_tiles_from_adding_wax	create:exposed_copper_tiles;minecraft:honeycomb_block		create:waxed_exposed_copper_tiles*1*1			keep
deploying	create:deploying/waxed_exposed_copper_trapdoor_from_adding_wax	minecraft:exposed_copper_trapdoor;minecraft:honeycomb_block		minecraft:waxed_exposed_copper_trapdoor*1*1			keep
deploying	create:deploying/waxed_exposed_cut_copper_from_adding_wax	minecraft:exposed_cut_copper;minecraft:honeycomb_block		minecraft:waxed_exposed_cut_copper*1*1			keep
deploying	create:deploying/waxed_exposed_cut_copper_slab_from_adding_wax	minecraft:exposed_cut_copper_slab;minecraft:honeycomb_block		minecraft:waxed_exposed_cut_copper_slab*1*1			keep
deploying	create:deploying/waxed_exposed_cut_copper_stairs_from_adding_wax	minecraft:exposed_cut_copper_stairs;minecraft:honeycomb_block		minecraft:waxed_exposed_cut_copper_stairs*1*1			keep
deploying	create:deploying/waxed_oxidized_chiseled_copper_from_adding_wax	minecraft:oxidized_chiseled_copper;minecraft:honeycomb_block		minecraft:waxed_oxidized_chiseled_copper*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_bulb_from_adding_wax	minecraft:oxidized_copper_bulb;minecraft:honeycomb_block		minecraft:waxed_oxidized_copper_bulb*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_door_from_adding_wax	minecraft:oxidized_copper_door;minecraft:honeycomb_block		minecraft:waxed_oxidized_copper_door*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_from_adding_wax	minecraft:oxidized_copper;minecraft:honeycomb_block		minecraft:waxed_oxidized_copper*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_grate_from_adding_wax	minecraft:oxidized_copper_grate;minecraft:honeycomb_block		minecraft:waxed_oxidized_copper_grate*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_shingle_slab_from_adding_wax	create:oxidized_copper_shingle_slab;minecraft:honeycomb_block		create:waxed_oxidized_copper_shingle_slab*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_shingle_stairs_from_adding_wax	create:oxidized_copper_shingle_stairs;minecraft:honeycomb_block		create:waxed_oxidized_copper_shingle_stairs*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_shingles_from_adding_wax	create:oxidized_copper_shingles;minecraft:honeycomb_block		create:waxed_oxidized_copper_shingles*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_tile_slab_from_adding_wax	create:oxidized_copper_tile_slab;minecraft:honeycomb_block		create:waxed_oxidized_copper_tile_slab*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_tile_stairs_from_adding_wax	create:oxidized_copper_tile_stairs;minecraft:honeycomb_block		create:waxed_oxidized_copper_tile_stairs*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_tiles_from_adding_wax	create:oxidized_copper_tiles;minecraft:honeycomb_block		create:waxed_oxidized_copper_tiles*1*1			keep
deploying	create:deploying/waxed_oxidized_copper_trapdoor_from_adding_wax	minecraft:oxidized_copper_trapdoor;minecraft:honeycomb_block		minecraft:waxed_oxidized_copper_trapdoor*1*1			keep
deploying	create:deploying/waxed_oxidized_cut_copper_from_adding_wax	minecraft:oxidized_cut_copper;minecraft:honeycomb_block		minecraft:waxed_oxidized_cut_copper*1*1			keep
deploying	create:deploying/waxed_oxidized_cut_copper_slab_from_adding_wax	minecraft:oxidized_cut_copper_slab;minecraft:honeycomb_block		minecraft:waxed_oxidized_cut_copper_slab*1*1			keep
deploying	create:deploying/waxed_oxidized_cut_copper_stairs_from_adding_wax	minecraft:oxidized_cut_copper_stairs;minecraft:honeycomb_block		minecraft:waxed_oxidized_cut_copper_stairs*1*1			keep
deploying	create:deploying/waxed_weathered_chiseled_copper_from_adding_wax	minecraft:weathered_chiseled_copper;minecraft:honeycomb_block		minecraft:waxed_weathered_chiseled_copper*1*1			keep
deploying	create:deploying/waxed_weathered_copper_bulb_from_adding_wax	minecraft:weathered_copper_bulb;minecraft:honeycomb_block		minecraft:waxed_weathered_copper_bulb*1*1			keep
deploying	create:deploying/waxed_weathered_copper_door_from_adding_wax	minecraft:weathered_copper_door;minecraft:honeycomb_block		minecraft:waxed_weathered_copper_door*1*1			keep
deploying	create:deploying/waxed_weathered_copper_from_adding_wax	minecraft:weathered_copper;minecraft:honeycomb_block		minecraft:waxed_weathered_copper*1*1			keep
deploying	create:deploying/waxed_weathered_copper_grate_from_adding_wax	minecraft:weathered_copper_grate;minecraft:honeycomb_block		minecraft:waxed_weathered_copper_grate*1*1			keep
deploying	create:deploying/waxed_weathered_copper_shingle_slab_from_adding_wax	create:weathered_copper_shingle_slab;minecraft:honeycomb_block		create:waxed_weathered_copper_shingle_slab*1*1			keep
deploying	create:deploying/waxed_weathered_copper_shingle_stairs_from_adding_wax	create:weathered_copper_shingle_stairs;minecraft:honeycomb_block		create:waxed_weathered_copper_shingle_stairs*1*1			keep
deploying	create:deploying/waxed_weathered_copper_shingles_from_adding_wax	create:weathered_copper_shingles;minecraft:honeycomb_block		create:waxed_weathered_copper_shingles*1*1			keep
deploying	create:deploying/waxed_weathered_copper_tile_slab_from_adding_wax	create:weathered_copper_tile_slab;minecraft:honeycomb_block		create:waxed_weathered_copper_tile_slab*1*1			keep
deploying	create:deploying/waxed_weathered_copper_tile_stairs_from_adding_wax	create:weathered_copper_tile_stairs;minecraft:honeycomb_block		create:waxed_weathered_copper_tile_stairs*1*1			keep
deploying	create:deploying/waxed_weathered_copper_tiles_from_adding_wax	create:weathered_copper_tiles;minecraft:honeycomb_block		create:waxed_weathered_copper_tiles*1*1			keep
deploying	create:deploying/waxed_weathered_copper_trapdoor_from_adding_wax	minecraft:weathered_copper_trapdoor;minecraft:honeycomb_block		minecraft:waxed_weathered_copper_trapdoor*1*1			keep
deploying	create:deploying/waxed_weathered_cut_copper_from_adding_wax	minecraft:weathered_cut_copper;minecraft:honeycomb_block		minecraft:waxed_weathered_cut_copper*1*1			keep
deploying	create:deploying/waxed_weathered_cut_copper_slab_from_adding_wax	minecraft:weathered_cut_copper_slab;minecraft:honeycomb_block		minecraft:waxed_weathered_cut_copper_slab*1*1			keep
deploying	create:deploying/waxed_weathered_cut_copper_stairs_from_adding_wax	minecraft:weathered_cut_copper_stairs;minecraft:honeycomb_block		minecraft:waxed_weathered_cut_copper_stairs*1*1			keep
deploying	create:deploying/weathered_chiseled_copper_from_deoxidising	minecraft:oxidized_chiseled_copper;@17		minecraft:weathered_chiseled_copper*1*1			keep
deploying	create:deploying/weathered_chiseled_copper_from_removing_wax	minecraft:waxed_weathered_chiseled_copper;@17		minecraft:weathered_chiseled_copper*1*1			keep
deploying	create:deploying/weathered_copper_bulb_from_deoxidising	minecraft:oxidized_copper_bulb;@17		minecraft:weathered_copper_bulb*1*1			keep
deploying	create:deploying/weathered_copper_bulb_from_removing_wax	minecraft:waxed_weathered_copper_bulb;@17		minecraft:weathered_copper_bulb*1*1			keep
deploying	create:deploying/weathered_copper_door_from_deoxidising	minecraft:oxidized_copper_door;@17		minecraft:weathered_copper_door*1*1			keep
deploying	create:deploying/weathered_copper_door_from_removing_wax	minecraft:waxed_weathered_copper_door;@17		minecraft:weathered_copper_door*1*1			keep
deploying	create:deploying/weathered_copper_from_deoxidising	minecraft:oxidized_copper;@17		minecraft:weathered_copper*1*1			keep
deploying	create:deploying/weathered_copper_from_removing_wax	minecraft:waxed_weathered_copper;@17		minecraft:weathered_copper*1*1			keep
deploying	create:deploying/weathered_copper_grate_from_deoxidising	minecraft:oxidized_copper_grate;@17		minecraft:weathered_copper_grate*1*1			keep
deploying	create:deploying/weathered_copper_grate_from_removing_wax	minecraft:waxed_weathered_copper_grate;@17		minecraft:weathered_copper_grate*1*1			keep
deploying	create:deploying/weathered_copper_shingle_slab_from_deoxidising	create:oxidized_copper_shingle_slab;@17		create:weathered_copper_shingle_slab*1*1			keep
deploying	create:deploying/weathered_copper_shingle_slab_from_removing_wax	create:waxed_weathered_copper_shingle_slab;@17		create:weathered_copper_shingle_slab*1*1			keep
deploying	create:deploying/weathered_copper_shingle_stairs_from_deoxidising	create:oxidized_copper_shingle_stairs;@17		create:weathered_copper_shingle_stairs*1*1			keep
deploying	create:deploying/weathered_copper_shingle_stairs_from_removing_wax	create:waxed_weathered_copper_shingle_stairs;@17		create:weathered_copper_shingle_stairs*1*1			keep
deploying	create:deploying/weathered_copper_shingles_from_deoxidising	create:oxidized_copper_shingles;@17		create:weathered_copper_shingles*1*1			keep
deploying	create:deploying/weathered_copper_shingles_from_removing_wax	create:waxed_weathered_copper_shingles;@17		create:weathered_copper_shingles*1*1			keep
deploying	create:deploying/weathered_copper_tile_slab_from_deoxidising	create:oxidized_copper_tile_slab;@17		create:weathered_copper_tile_slab*1*1			keep
deploying	create:deploying/weathered_copper_tile_slab_from_removing_wax	create:waxed_weathered_copper_tile_slab;@17		create:weathered_copper_tile_slab*1*1			keep
deploying	create:deploying/weathered_copper_tile_stairs_from_deoxidising	create:oxidized_copper_tile_stairs;@17		create:weathered_copper_tile_stairs*1*1			keep
deploying	create:deploying/weathered_copper_tile_stairs_from_removing_wax	create:waxed_weathered_copper_tile_stairs;@17		create:weathered_copper_tile_stairs*1*1			keep
deploying	create:deploying/weathered_copper_tiles_from_deoxidising	create:oxidized_copper_tiles;@17		create:weathered_copper_tiles*1*1			keep
deploying	create:deploying/weathered_copper_tiles_from_removing_wax	create:waxed_weathered_copper_tiles;@17		create:weathered_copper_tiles*1*1			keep
deploying	create:deploying/weathered_copper_trapdoor_from_deoxidising	minecraft:oxidized_copper_trapdoor;@17		minecraft:weathered_copper_trapdoor*1*1			keep
deploying	create:deploying/weathered_copper_trapdoor_from_removing_wax	minecraft:waxed_weathered_copper_trapdoor;@17		minecraft:weathered_copper_trapdoor*1*1			keep
deploying	create:deploying/weathered_cut_copper_from_deoxidising	minecraft:oxidized_cut_copper;@17		minecraft:weathered_cut_copper*1*1			keep
deploying	create:deploying/weathered_cut_copper_from_removing_wax	minecraft:waxed_weathered_cut_copper;@17		minecraft:weathered_cut_copper*1*1			keep
deploying	create:deploying/weathered_cut_copper_slab_from_deoxidising	minecraft:oxidized_cut_copper_slab;@17		minecraft:weathered_cut_copper_slab*1*1			keep
deploying	create:deploying/weathered_cut_copper_slab_from_removing_wax	minecraft:waxed_weathered_cut_copper_slab;@17		minecraft:weathered_cut_copper_slab*1*1			keep
deploying	create:deploying/weathered_cut_copper_stairs_from_deoxidising	minecraft:oxidized_cut_copper_stairs;@17		minecraft:weathered_cut_copper_stairs*1*1			keep
deploying	create:deploying/weathered_cut_copper_stairs_from_removing_wax	minecraft:waxed_weathered_cut_copper_stairs;@17		minecraft:weathered_cut_copper_stairs*1*1			keep
deploying	create:sandpaper_polishing/rose_quartz_using_deployer	create:rose_quartz;create:sand_paper,create:red_sand_paper		create:polished_rose_quartz*1*1			
deploying	create:item_application/andesite_casing_from_log_using_deployer	@15;create:andesite_alloy		create:andesite_casing*1*1			
deploying	create:item_application/andesite_casing_from_wood_using_deployer	@16;create:andesite_alloy		create:andesite_casing*1*1			
deploying	create:item_application/bound_cardboard_inworld_using_deployer	create:cardboard_block;minecraft:string		create:bound_cardboard_block*1*1			
deploying	create:item_application/brass_casing_from_log_using_deployer	@15;create:brass_ingot		create:brass_casing*1*1			
deploying	create:item_application/brass_casing_from_wood_using_deployer	@16;create:brass_ingot		create:brass_casing*1*1			
deploying	create:item_application/copper_casing_from_log_using_deployer	@15;minecraft:copper_ingot		create:copper_casing*1*1			
deploying	create:item_application/copper_casing_from_wood_using_deployer	@16;minecraft:copper_ingot		create:copper_casing*1*1			
deploying	create:item_application/railway_casing_using_deployer	create:brass_casing;create:sturdy_sheet		create:railway_casing*1*1			
spout_filling	create:filling/blaze_cake	create:blaze_cake_base	minecraft:lava*250	create:blaze_cake*1*1			
spout_filling	create:filling/builders_tea	minecraft:glass_bottle	create:tea*250	create:builders_tea*1*1			
spout_filling	create:filling/chocolate_glazed_berries	minecraft:sweet_berries	create:chocolate*250	create:chocolate_glazed_berries*1*1			
spout_filling	create:filling/glowstone	create:cinder_flour	potion:minecraft:night_vision*25	minecraft:glowstone_dust*1*1			
spout_filling	create:filling/grass_block	minecraft:dirt	minecraft:water*500	minecraft:grass_block*1*1			
spout_filling	create:filling/gunpowder	create:cinder_flour	potion:minecraft:harming*25	minecraft:gunpowder*1*1			
spout_filling	create:filling/honey_bottle	minecraft:glass_bottle	create:honey*250	minecraft:honey_bottle*1*1			
spout_filling	create:filling/honeyed_apple	minecraft:apple	create:honey*250	create:honeyed_apple*1*1			
spout_filling	create:filling/redstone	create:cinder_flour	potion:minecraft:strength*25	minecraft:redstone*1*1			
spout_filling	create:filling/sweet_roll	minecraft:bread	minecraft:milk*250	create:sweet_roll*1*1			
draining	create:emptying/builders_tea	create:builders_tea		minecraft:glass_bottle*1*1	create:tea*250		
draining	create:emptying/honey_bottle	minecraft:honey_bottle		minecraft:glass_bottle*1*1	create:honey*250		
mechanical_crafting	create:mechanical_crafting/crushing_wheel	;create:andesite_alloy;create:andesite_alloy;create:andesite_alloy;;create:andesite_alloy;create:andesite_alloy;@18;create:andesite_alloy;create:andesite_alloy;create:andesite_alloy;@18;@19;@18;create:andesite_alloy;create:andesite_alloy;create:andesite_alloy;@18;create:andesite_alloy;create:andesite_alloy;;create:andesite_alloy;create:andesite_alloy;create:andesite_alloy;		create:crushing_wheel*2*1			5
mechanical_crafting	create:mechanical_crafting/extendo_grip	;create:brass_ingot;;;create:precision_mechanism;;minecraft:stick;minecraft:stick;minecraft:stick;minecraft:stick;minecraft:stick;minecraft:stick;;create:brass_hand;		create:extendo_grip*1*1			3
mechanical_crafting	create:mechanical_crafting/potato_cannon	create:andesite_alloy;create:precision_mechanism;create:fluid_pipe;create:fluid_pipe;create:fluid_pipe;minecraft:copper_ingot;minecraft:copper_ingot;;;		create:potato_cannon*1*1			5
mechanical_crafting	create:mechanical_crafting/wand_of_symmetry	;@7;;@7;minecraft:ender_pearl;@7;;create:precision_mechanism;;;create:brass_ingot;;;minecraft:obsidian;		create:wand_of_symmetry*1*1			3
sequenced_assembly	create:sequenced_assembly/precision_mechanism	create:golden_sheet;create:cogwheel;create:large_cogwheel;minecraft:iron_nugget		create:precision_mechanism*1*0.8			5,ddd
sequenced_assembly	create:sequenced_assembly/sturdy_sheet	create:powdered_obsidian	minecraft:lava*500	create:sturdy_sheet*1*1.0			1,fpp
sequenced_assembly	create:sequenced_assembly/track	@20;minecraft:iron_nugget,create:zinc_nugget;minecraft:iron_nugget,create:zinc_nugget		create:track*1*1.0			1,ddp
"#;
