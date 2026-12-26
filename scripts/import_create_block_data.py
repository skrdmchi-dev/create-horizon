#!/usr/bin/env python3
"""
Bring Create 6.0.10's block data to Horizon 26.3: the mining tool tags, the loot tables
and the block shapes of AllShapes.java.

Reads Create's MIT-licensed source tree, not its art assets. Existing loot tables are kept
and only written in 26.3's form, because some differ on purpose (the belt's shafts).

Usage:
    python scripts/import_create_block_data.py [path/to/Create-mc1.21.1-dev]
"""

import glob
import itertools
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BLOCKS = os.path.join(ROOT, "data", "create", "horizon", "block")
LOOT = os.path.join(ROOT, "data", "create", "loot_table", "blocks")
TAGS = os.path.join(ROOT, "data", "minecraft", "tags", "block")


def load(path):
    with open(path, encoding="utf8") as f:
        return json.load(f)


def save(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    if os.path.exists(path) and load(path) == value:
        return False
    with open(path, "w", encoding="utf8", newline="\n") as f:
        json.dump(value, f, indent=2)
        f.write("\n")
    return True


# --- Tags -----------------------------------------------------------------------------------


def import_tags(source, blocks):
    for tag in ("mineable/pickaxe", "mineable/axe", "needs_stone_tool", "needs_iron_tool"):
        path = os.path.join(TAGS, tag + ".json")
        ours = load(path) if os.path.exists(path) else {"values": []}
        known = {v if isinstance(v, str) else v["id"] for v in ours["values"]}
        added = [
            v
            for v in load(os.path.join(source, "minecraft", "tags", "block", tag + ".json"))["values"]
            if v.split(":")[1] in blocks and v not in known
        ]
        ours["values"] += added
        save(path, ours)
        print(f"{tag}: {len(added)} added, {len(ours['values'])} in total")


# --- Loot tables ----------------------------------------------------------------------------

SILK_TOUCH = [{"enchantments": "minecraft:silk_touch", "levels": {"min": 1}}]


def upgrade_condition(c):
    if "condition" in c:
        c = {"type": c.pop("condition"), **c}
    if "term" in c:
        c["term"] = upgrade_condition(c["term"])
    if "terms" in c:
        c["terms"] = [upgrade_condition(t) for t in c["terms"]]
    if c["type"] == "minecraft:match_tool":
        if c["predicate"] == {"predicates": {"minecraft:enchantments": SILK_TOUCH}}:
            return "minecraft:tool/can_silk_touch"
    if c["type"] == "minecraft:block_state_property":
        return {"type": "minecraft:match_block", "blocks": c["block"], "state": c["properties"]}
    return c


def upgrade_loot(v):
    """1.21.1's `conditions` and `functions` lists as 26.3's `condition` and `modifier`, which are
    the only names the game reads for functions."""
    if isinstance(v, list):
        return [upgrade_loot(x) for x in v]
    if not isinstance(v, dict):
        return v
    out = {}
    for key, x in v.items():
        if key == "conditions":
            terms = [upgrade_condition(c) for c in x]
            out["condition"] = terms[0] if len(terms) == 1 else {"type": "minecraft:all_of", "terms": terms}
        elif key == "functions":
            out["modifier"] = [
                upgrade_loot({"type": f["function"], **{k: y for k, y in f.items() if k != "function"}})
                if "function" in f
                else upgrade_loot(f)
                for f in x
            ]
        elif key in ("condition", "modifier"):
            out[key] = x
        else:
            out[key] = upgrade_loot(x)
    return out


def import_loot(source, blocks):
    added = changed = 0
    for path in sorted(glob.glob(os.path.join(source, "create", "loot_table", "blocks", "*.json"))):
        name = os.path.basename(path)
        ours = os.path.join(LOOT, name)
        if os.path.exists(ours) or name[:-5] not in blocks:
            continue
        added += save(ours, upgrade_loot(load(path)))
    for path in glob.glob(os.path.join(LOOT, "*.json")):
        changed += save(path, upgrade_loot(load(path)))
    print(f"loot tables: {added} added, {changed} rewritten for 26.3")


DYES = {"white": 8, "magenta": 16, "light_blue": 17, "yellow": 18, "lime": 19, "pink": 20, "gray": 21, "light_gray": 22,
        "cyan": 23, "purple": 24, "blue": 25, "brown": 26, "green": 27, "red": 28, "black": 29}


def import_nixie_tubes(blocks):
    """`AllBlocks.NIXIE_TUBES`: the orange one in the other colours, without an item."""
    orange = blocks["nixie_tube"]
    faces = orange["state_properties"]["double_face"]["values"]
    orange["default_state"] = {"double_face": "floor", "facing": "north", "waterlogged": "false"}
    orange["state_light"] = {"property": "double_face", "values": {face: 5 for face in faces}}
    save(os.path.join(BLOCKS, "nixie_tube.json"), orange)
    for dye, color in DYES.items():
        tube = {k: v for k, v in orange.items() if k != "item"}
        tube["properties"] = {**orange["properties"], "map_color": color}
        blocks[f"{dye}_nixie_tube"] = tube
        save(os.path.join(BLOCKS, f"{dye}_nixie_tube.json"), tube)


# --- Shapes ---------------------------------------------------------------------------------
# Boxes are (x1, y1, z1, x2, y2, z2) in sixteenths of a block, as in AllShapes.java.

YAW = {"south": 0, "west": 90, "north": 180, "east": 270, "up": 0, "down": 0}
HORIZONTAL = ("east", "north", "south", "west")
DIRECTIONS = ("down", "east", "north", "south", "up", "west")
OPPOSITE = {"north": "south", "south": "north", "east": "west", "west": "east", "up": "down", "down": "up"}
CLOCKWISE = {"north": "east", "east": "south", "south": "west", "west": "north"}
AXIS = {"north": "z", "south": "z", "east": "x", "west": "x", "up": "y", "down": "y"}
FULL = [(0, 0, 0, 16, 16, 16)]


def turn(box, axis, quarters):
    """The box turned about the block's middle, with the signs of catnip's VecHelper.rotate."""
    for _ in range(quarters % 4):
        points = []
        for x, y, z in (box[:3], box[3:]):
            x, y, z = x - 8, y - 8, z - 8
            if axis == "x":
                x, y, z = x, -z, y
            else:
                x, y, z = z, y, -x
            points.append((x + 8, y + 8, z + 8))
        a, b = points
        box = tuple(min(p) for p in zip(a, b)) + tuple(max(p) for p in zip(a, b))
    return box


def horizontal(boxes, base):
    """VoxelShaper.forHorizontal: `boxes` is how the block looks facing `base`."""
    return lambda to: [turn(b, "y", (YAW[base] - YAW[to]) // 90) for b in boxes]


def directional(boxes, base="up"):
    """VoxelShaper.forDirectional."""

    def pitch(d):
        return {"up": 0, "down": 2}.get(d, 1)

    def shape(to):
        out = []
        for b in boxes:
            b = turn(turn(b, "y", YAW[base] // 90), "x", -pitch(base))
            out.append(turn(turn(b, "x", pitch(to)), "y", -YAW[to] // 90))
        return out

    return shape


def horizontal_axis(boxes):
    """VoxelShaper.forHorizontalAxis: `boxes` lies along z."""
    shape = horizontal(boxes, "south")
    return lambda axis: shape({"z": "south", "x": "east"}[axis])


def cut(boxes, hole):
    """`boxes` without `hole`."""
    out = []
    for box in boxes:
        lo = [max(box[i], hole[i]) for i in range(3)]
        hi = [min(box[i + 3], hole[i + 3]) for i in range(3)]
        if any(a >= b for a, b in zip(lo, hi)):
            out.append(box)
            continue
        rest = list(box)
        for i in range(3):
            if rest[i] < lo[i]:
                out.append(tuple(rest[: i + 3] + [lo[i]] + rest[i + 4 :]))
                rest[i] = lo[i]
            if rest[i + 3] > hi[i]:
                out.append(tuple(rest[:i] + [hi[i]] + rest[i + 1 :]))
                rest[i + 3] = hi[i]
    return out


def connected(state):
    """FaceAttachedHorizontalDirectionalBlock.getConnectedDirection."""
    return {"ceiling": "down", "floor": "up"}.get(state["face"], state["facing"])


POLE = [(5, 0, 5, 11, 16, 11)]
BEAM = horizontal_axis([(4, 2, 0, 12, 14, 16)])
NIXIE = horizontal_axis([(9, 0, 5, 15, 12, 11), (1, 0, 5, 7, 12, 11)])
NIXIE_CEILING = horizontal_axis([(9, 4, 5, 15, 16, 11), (1, 4, 5, 7, 16, 11)])
NIXIE_WALL = horizontal([(5, 9, 0, 11, 15, 12), (5, 1, 0, 11, 7, 12)], "south")
BELL = {
    "floor": horizontal([(0, 0, 5, 16, 11, 11), (3, 1, 3, 13, 13, 13)], "south"),
    "single_wall": horizontal([(5, 5, 8, 11, 11, 16), (3, 1, 3, 13, 13, 13)], "south"),
    "double_wall": horizontal([(5, 5, 0, 11, 11, 16), (3, 1, 3, 13, 13, 13)], "south"),
    "ceiling": horizontal([(0, 5, 5, 16, 16, 11), (3, 1, 3, 13, 13, 13)], "south"),
}
SMART_PIPE = {
    "floor": horizontal(
        [(4, 4, 0, 12, 12, 16), (3, 3, 3, 13, 13, 13), (5, 13, 3, 11, 14, 11), (5, 14, 4, 11, 15, 10),
         (5, 15, 5, 11, 16, 9), (5, 16, 6, 11, 17, 8)], "south"),
    "wall": horizontal(
        [(4, 0, 4, 12, 16, 12), (3, 3, 3, 13, 13, 13), (5, 5, 13, 11, 13, 14), (5, 6, 14, 11, 12, 15),
         (5, 7, 15, 11, 11, 16), (5, 8, 16, 11, 10, 17)], "south"),
    "ceiling": horizontal(
        [(4, 4, 0, 12, 12, 16), (3, 3, 3, 13, 13, 13), (5, 2, 3, 11, 3, 11), (5, 1, 4, 11, 2, 10),
         (5, 0, 5, 11, 1, 9), (5, -1, 6, 11, 0, 8)], "south"),
}
CLIPBOARD = {
    "floor": horizontal([(3, 0, 1, 13, 1, 15)], "south"),
    "ceiling": horizontal([(3, 15, 1, 13, 16, 15)], "south"),
    "wall": horizontal([(3, 1, 0, 13, 15, 1)], "south"),
}
STEAM_ENGINE = {
    "floor": horizontal_axis([(1, 0, 1, 15, 3, 15), (3, 0, 3, 13, 15, 13), (1, 5, 4, 15, 13, 12)]),
    "ceiling": horizontal_axis([(1, 13, 1, 15, 16, 15), (3, 1, 3, 13, 16, 13), (1, 3, 4, 15, 11, 12)]),
}
STEAM_ENGINE_WALL = horizontal([(1, 1, 0, 15, 15, 3), (3, 3, 0, 13, 13, 15), (1, 4, 5, 15, 12, 13)], "south")
WHISTLE_BASE = directional([(1, 0, 1, 15, 3, 15), (5, 0, 5, 11, 8, 11)])
WHISTLE = {"small": (4, 3, 4, 12, 16, 12), "medium": (3, 3, 3, 13, 16, 13), "large": (2, 3, 2, 14, 16, 14)}
CONTROLS_SIDES = [(0, 0, 6, 2, 16, 16), (14, 0, 6, 16, 16, 16), (0, 0, 14, 16, 16, 16)]
TABLE_CLOTH = ([(-1, -9, -1, 17, 1, 17)], [(0, 0, 0, 16, 1, 16)])


def lever(state):
    """Vanilla's LeverBlock, which the Analog Lever borrows its shape from."""
    if state["face"] == "wall":
        return horizontal([(5, 4, 10, 11, 12, 16)], "north")(state["facing"])
    x = AXIS[state["facing"]] == "x"
    low, high = (0, 6) if state["face"] == "floor" else (10, 16)
    return [(4, low, 5, 12, high, 11) if x else (5, low, 4, 11, high, 12)]


def nixie(state):
    axis = AXIS[CLOCKWISE[state["facing"]]]
    if state["double_face"] == "ceiling":
        return NIXIE_CEILING(axis)
    return NIXIE(axis) if state["double_face"] == "floor" else NIXIE_WALL(state["facing"])


def steam_engine(state):
    if state["face"] == "wall":
        return STEAM_ENGINE_WALL(state["facing"])
    return STEAM_ENGINE[state["face"]](AXIS[state["facing"]])


def whistle(state):
    pipe = WHISTLE[state["size"]]
    if state["wall"] == "false":
        return [pipe] + WHISTLE_BASE("up")
    return horizontal([pipe] + WHISTLE_BASE("north"), "south")(state["facing"])


def girder(state):
    x, z = state["x"] == "true", state["z"] == "true"
    if x and z:
        return [(3, 0, 3, 13, 16, 13)] + BEAM("x") + BEAM("z")
    return BEAM("x") if x else BEAM("z") if z else [(4, 0, 4, 12, 16, 12)]


def rail(state):
    return [(0, 0, 0, 16, 8 if state["shape"].startswith("ascending") else 2, 16)]


def track(state):
    ortho = horizontal([(-14, 0, 0, 30, 4, 16)], "north")
    longer = horizontal([(-14, 0, 0, 30, 4, 24)], "south")
    rising = horizontal([(-14, 0, 0, 30, 4, 4)] + [(-14, i, i, 30, i + 4, i + 4) for i in range(2, 14, 2)], "south")
    # Create steps by 2; Horizon takes at most 16 boxes a shape, so ours steps by 4.
    steps = [(i, 0, i, 16 + i, 4, 16 + i) for i in range(-8, 9, 4)]
    for i, far in ((12, 20), (-12, -20)):
        steps += cut([(i, 0, i, 16 + i, 4, 16 + i)], (far, 0, far, 16 + far, 4, 16 + far))
    diagonal = horizontal(steps, "south")
    across = {  # TRACK_CROSS_ORTHO_DIAG and TRACK_CROSS_DIAG_ORTHO, turned as wholes
        "ortho_diag": horizontal(diagonal("south") + ortho("east"), "south"),
        "diag_ortho": horizontal(diagonal("south") + ortho("south"), "south"),
    }
    return {
        "ae": lambda: rising("east"), "aw": lambda: rising("west"),
        "an": lambda: rising("north"), "as": lambda: rising("south"),
        "cr_d": lambda: [b for b in diagonal("south") + diagonal("east") if b[0] or b[2]],
        "cr_ndx": lambda: across["ortho_diag"]("south"), "cr_ndz": lambda: across["diag_ortho"]("south"),
        "cr_o": lambda: ortho("south") + ortho("east"),
        "cr_pdx": lambda: across["diag_ortho"]("east"), "cr_pdz": lambda: across["ortho_diag"]("east"),
        "nd": lambda: diagonal("south"), "pd": lambda: diagonal("east"),
        "xo": lambda: ortho("east"), "zo": lambda: ortho("south"),
        "te": lambda: longer("east"), "tw": lambda: longer("west"),
        "ts": lambda: longer("south"), "tn": lambda: longer("north"),
        "none": lambda: [(0, 0, 0, 16, 4, 16)],
    }[state["shape"]]()


def facing(shape, key="facing"):
    return (key,), lambda s: shape(s[key])


def fixed(*boxes):
    return (), lambda s: list(boxes)


BACKTANK = fixed((3, 0, 3, 13, 12, 13), *POLE)
CUCKOO = fixed((1, 0, 1, 15, 19, 15))
INTERFACE = facing(directional([(0, 0, 0, 16, 14, 16)]))
CONNECTED = ("face", "facing")
VALVE = facing(directional([(5, 0, 5, 11, 4, 11), (1, 3, 1, 15, 8, 15)]))
TOOLBOX = facing(horizontal([(1, 0, 4, 15, 9, 12)], "north"))
POSTBOX = facing(horizontal([(2, 0, 0, 14, 14, 16)], "south"))
CLOTH = (fixed(*TABLE_CLOTH[0]), fixed(*TABLE_CLOTH[1]))
NOZZLE = cut([(2, 0, 2, 14, 14, 14), (1, 13, 1, 15, 15, 15)], (3, 13, 3, 13, 15, 13))
NOTHING = fixed()

# Each block's getShape, or a pair of getShape and getCollisionShape.
SHAPES = {
    "andesite_table_cloth": CLOTH, "brass_table_cloth": CLOTH, "copper_table_cloth": CLOTH,
    "copper_backtank": BACKTANK, "netherite_backtank": BACKTANK,
    "cuckoo_clock": CUCKOO, "mysterious_cuckoo_clock": CUCKOO,
    "display_board": facing(horizontal([(0, 0, 3, 16, 16, 13)], "south")),
    "haunted_bell": (("attachment", "facing"), lambda s: BELL[s["attachment"]](s["facing"])),
    "peculiar_bell": (("attachment", "facing"), lambda s: BELL[s["attachment"]](s["facing"])),
    "smart_fluid_pipe": (CONNECTED, lambda s: SMART_PIPE[s["face"]](s["facing"])),
    "stock_link": (CONNECTED, lambda s: directional([(1, 0, 1, 15, 5, 15)])(connected(s))),
    "stock_ticker": fixed((1, 0, 1, 15, 4, 15), (2, 0, 2, 14, 16, 14)),
    "track_station": fixed((0, 0, 0, 16, 2, 16), (1, 0, 1, 15, 13, 15)),
    "rotation_speed_controller": fixed((0, 0, 0, 16, 4, 16), (1, 1, 1, 15, 13, 15), (0, 8, 0, 16, 14, 16)),
    "portable_fluid_interface": INTERFACE,
    "nixie_tube": (("double_face", "facing"), nixie),
    "desk_bell": facing(directional([(3, 0, 3, 13, 3, 13), (4, 0, 4, 12, 9, 12)])),
    "display_link": facing(directional([(1, 0, 1, 15, 6, 15), (3, 5, 3, 13, 9, 13)])),
    # Players walk through it.
    "factory_gauge": ((CONNECTED, lambda s: directional([(0, 0, 0, 16, 2, 16)])(connected(s))), NOTHING),
    "analog_lever": ((CONNECTED, lever), NOTHING),
    "clipboard": (CONNECTED, lambda s: CLIPBOARD[s["face"]](s["facing"])),
    "placard": (CONNECTED, lambda s: directional([(2, 0, 2, 14, 3, 14)])(connected(s))),
    "item_hatch": facing(lambda d: horizontal(
        [(1, 0, 0, 15, 16, 2), (2, 2, 0, 14, 13, 3.8), (2, 4, 0, 14, 11, 5.8), (2, 6, 0, 14, 9, 7.8)],
        "south")(OPPOSITE[d])),
    "steam_whistle": (("size", "wall", "facing"), whistle),
    "steam_engine": (CONNECTED, steam_engine),
    "mechanical_arm": (("ceiling",), lambda s:
        [(2, 6, 2, 14, 16, 14), (3, 2, 3, 13, 16, 13), (0, 10, 0, 16, 16, 16)] if s["ceiling"] == "true"
        else [(2, 0, 2, 14, 10, 14), (3, 0, 3, 13, 14, 13), (0, 0, 0, 16, 6, 16)]),
    "spout": fixed((1, 2, 1, 15, 14, 15), (2, 0, 2, 14, 16, 14)),
    "turntable": fixed((1, 4, 1, 15, 8, 15), (5, 0, 5, 11, 4, 11)),
    "creative_crate": fixed((1, 0, 1, 15, 14, 15)),
    "nozzle": facing(directional(NOZZLE)),
    "metal_girder": (("x", "z"), girder),
    "package_frogport": fixed((0, 0, 0, 16, 4, 16), (2, 2, 2, 14, 14, 14)),
    "schematicannon": fixed((1, 0, 1, 15, 8, 15), (0.5, 8, 0.5, 15.5, 11, 15.5)),
    "schematic_table": (facing(horizontal([(4, 0, 4, 12, 12, 12), (0, 11, 2, 16, 14, 14)], "south")),
                        fixed((4, 0, 4, 12, 2, 12), (5, 2, 5, 11, 14, 11))),
    "weighted_ejector": fixed((0, 0, 0, 16, 13, 16)),
    "elevator_pulley": facing(horizontal(
        [(0, 0, 0, 16, 16, 2), (0, 0, 14, 16, 16, 16), (2, 0, 2, 14, 14, 14)], "east")),
    "controls": (facing(horizontal([(0, 0, 6, 16, 16, 16), (0, 0, 4, 16, 2, 16)], "north")),
                 facing(horizontal([(0, 0, 6, 16, 16, 16)], "north"))),
    "contraption_controls": (
        facing(horizontal(CONTROLS_SIDES + [(0, 0, 6, 16, 12, 16), (0, 0, 4, 16, 2, 16)], "north")),
        facing(horizontal(CONTROLS_SIDES + [(0, 0, 7, 16, 12, 16)], "north"))),
    "chain_conveyor": (fixed((-10, 2, 0, 26, 14, 16), (0, 2, -10, 16, 14, 26), (-5, 2, -5, 21, 14, 21), *FULL),
                       fixed(*FULL)),
    # Players collide with a narrower box than other entities; minecarts pass, which data can't say.
    "cart_assembler": (
        (("shape",), lambda s: horizontal_axis([(0, 12, 0, 16, 16, 16), (-2, 0, 1, 18, 14, 15)])(
            "z" if s["shape"] == "north_south" else "x")),
        (("shape",), lambda s: horizontal_axis([(0, 0, 1, 16, 16, 15)])(
            "z" if s["shape"] == "north_south" else "x"))),
    "controller_rail": ((("shape",), rail), NOTHING),
    "track": ((("shape",), track),
              (("shape",), lambda s: [] if s["shape"] in ("ae", "aw", "an", "as") else [(0, 0, 0, 16, 2, 16)])),
    "redstone_contact": fixed(*FULL),
    "copycat_panel": facing(directional([(0, 0, 0, 16, 3, 16)])),
    "copycat_step": (("facing", "half"), lambda s: horizontal(
        [(0, 8, 8, 16, 16, 16) if s["half"] == "top" else (0, 0, 8, 16, 8, 16)], "south")(s["facing"])),
}
for colour in ("white", "orange", "magenta", "light_blue", "yellow", "lime", "pink", "gray", "light_gray", "cyan",
               "purple", "blue", "brown", "green", "red", "black"):
    SHAPES[f"{colour}_table_cloth"] = CLOTH
    SHAPES[f"{colour}_toolbox"] = TOOLBOX
    SHAPES[f"{colour}_postbox"] = POSTBOX
    SHAPES[f"{colour}_valve_handle"] = VALVE
    # `SEAT_COLLISION`: the game can't tell who stands on it. Create has 3 for players, too low for
    # the game to notice a mob landing.
    SHAPES[f"{colour}_seat"] = (((), lambda s: [(0, 0, 0, 16, 8, 16)]), ((), lambda s: [(0, 0, 0, 16, 6, 16)]))
SHAPES["copper_valve_handle"] = VALVE

# `SlidingDoorShapes`, by facing: with the hinge on the right, and on the left.
SLIDING = {
    "east": ((0, 0, 13, 3, 16, 29), (0, 0, -13, 3, 16, 3)), "south": ((-13, 0, 0, 3, 16, 3), (13, 0, 0, 29, 16, 3)),
    "west": ((13, 0, -13, 16, 16, 3), (13, 0, 13, 16, 16, 29)),
    "north": ((13, 0, 13, 29, 16, 16), (-13, 0, 13, 3, 16, 16))}
FOLDING = {
    "east": ((0, 0, 13, 9, 16, 19), (0, 0, -3, 9, 16, 3)), "south": ((-3, 0, 0, 3, 16, 9), (13, 0, 0, 19, 16, 9)),
    "west": ((7, 0, -3, 16, 16, 3), (7, 0, 13, 16, 16, 19)),
    "north": ((13, 0, 7, 19, 16, 16), (-3, 0, 7, 3, 16, 16))}


def sliding_door(folds):
    def shape(s):
        if s["open"] == "false" and s["visible"] == "true":
            return horizontal([(0, 0, 0, 3, 16, 16)], "east")(s["facing"])
        return [(FOLDING if folds else SLIDING)[s["facing"]][s["hinge"] == "left"]]
    return ("facing", "hinge", "open", "visible"), shape


for name in ("andesite", "brass", "copper", "train", "framed_glass"):
    SHAPES[f"{name}_door"] = sliding_door(name in ("andesite", "copper"))


def number(v):
    v = round(v / 16, 6)
    return int(v) if v == int(v) else v


def shape_table(block, keys, shape):
    states = block.get("state_properties") or {}
    values = {}
    # A door's own, from the game's.
    known = {"facing": ["north", "south", "west", "east"], "hinge": ["left", "right"], "open": ["false", "true"]}
    for combo in itertools.product(*(
            states[k].get("values", ["false", "true"]) if k in states else known[k] for k in keys)):
        boxes = shape(dict(zip(keys, combo)))
        # Boxes inside another box add nothing but outline work.
        boxes = [b for i, b in enumerate(boxes) if not any(
            j != i and all(o[k] <= b[k] and b[k + 3] <= o[k + 3] for k in range(3)) and (o != b or j < i)
            for j, o in enumerate(boxes))]
        assert len(boxes) <= 16, (keys, combo, len(boxes))
        values[",".join(combo)] = [[number(v) for v in b] for b in boxes]
    if not keys:
        return {"default": values[""]}
    return {"property": keys[0], "values": values} if len(keys) == 1 else {"properties": list(keys), "values": values}


def import_shapes(blocks):
    changed = 0
    for name, entry in SHAPES.items():
        outline, collision = entry if isinstance(entry[1], tuple) else (entry, entry)
        path = os.path.join(BLOCKS, name + ".json")
        block = blocks[name]
        block["shapes"] = shape_table(block, *outline)
        block["collision_shapes"] = shape_table(block, *collision)
        if name == "factory_gauge":
            # Until its block entity tells which of its four gauges are there.
            block["shapes_from_block_entity"] = True
        changed += save(path, block)
    print(f"shapes: {changed} of {len(SHAPES)} blocks changed")


def hide_drawn_blocks(blocks):
    """Blocks whose whole model turns: `RenderShape.ENTITYBLOCK_ANIMATED`."""
    for name, block in blocks.items():
        if name == "turntable" or name.endswith("_valve_handle"):
            block["properties"]["render_shape"] = "ENTITYBLOCK_ANIMATED"


def import_copycats(blocks):
    """`BuilderTransformers.copycat`: as gold, but it lights up as its material does."""
    for name, states in (
        ("copycat_panel", {"facing": ["down", "east", "north", "south", "up", "west"]}),
        ("copycat_step", {"facing": ["east", "north", "south", "west"], "half": ["bottom", "top"]}),
    ):
        block = blocks[name]
        block["properties"].update({
            "hardness": 3.0, "explosion_resistance": 6.0, "occludes": False, "requires_tool": True,
            "sounds": "minecraft:gold_block", "dynamic_light": True, "skip_same_block_faces": False, "map_color": 0})
        block["state_properties"] = {k: {"type": "enum", "values": v} for k, v in states.items()}
        # Not in Create: the game asks for a block's light only when its state changes.
        block["state_properties"]["light"] = {"type": "enum", "values": [str(n) for n in range(16)]}
        block["state_properties"]["waterlogged"] = {"type": "boolean"}
        block["default_state"] = {"facing": "up", "light": "0", "waterlogged": "false"} if name == "copycat_panel" else {
            "facing": "south", "half": "bottom", "light": "0", "waterlogged": "false"}


    # The look of one without a material. Create has no item for it either.
    path = os.path.join(BLOCKS, "copycat_base.json")
    blocks["copycat_base"] = {"template": "minecraft:stone", "item": False, "properties": {
        "hardness": 3.0, "explosion_resistance": 6.0, "requires_tool": True, "sounds": "minecraft:gold_block"}}
    save(path, blocks["copycat_base"])


DOORS = {"andesite_door": "stone", "brass_door": "stone", "copper_door": "stone", "train_door": "netherite_block",
         "framed_glass_door": "glass"}


def import_doors(blocks):
    """`BuilderTransformers.slidingDoor`"""
    for name, sounds in DOORS.items():
        block = blocks[name]
        block["template"] = "minecraft:iron_door"
        block["properties"].update({
            "hardness": 3.0, "explosion_resistance": 6.0, "occludes": False, "requires_tool": True,
            "sounds": f"minecraft:{sounds}"})
        block["state_properties"] = {"visible": {"type": "boolean"}}
        # What `registerDefaultState` leaves out is the first value: true.
        block["default_state"] = {"visible": "true"}


def main():
    java = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(ROOT), "Create-mc1.21.1-dev")
    source = os.path.join(java, "src", "generated", "resources", "data")
    blocks = {os.path.basename(p)[:-5]: load(p) for p in glob.glob(os.path.join(BLOCKS, "*.json"))}
    import_nixie_tubes(blocks)
    hide_drawn_blocks(blocks)
    import_copycats(blocks)
    import_doors(blocks)
    import_tags(source, blocks)
    import_loot(source, blocks)
    import_shapes(blocks)


if __name__ == "__main__":
    main()
