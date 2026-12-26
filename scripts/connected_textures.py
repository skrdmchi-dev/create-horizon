"""Create's connected textures in the Fusion format, which the game's own mesher draws.

`AllSpriteShifts` and the `ConnectedTextureBehaviour`s say which sheet a side of a block has, how
the sheet lies on it, and what it joins. Here each sheet is laid out again as Fusion's `full`
template, and each model of such a block gets a copy that shows it and says what it joins. The
copies are for the blocks in the world only: items keep the plain models.

Left out: the framed glass trapdoor, and how a roof tile between two higher ones joins.
"""
import json
import os

U, UR, R, DR, D, DL, L, UL = (1 << i for i in range(8))
SIDES, CORNERS = U | R | D | L, UR | DR | DL | UL
# The neighbours that the tiles of the template join, row by row; the empty one is never drawn.
FULL = [
    0, R, R | L, L, R | D, D | L, U | R | D, R | D | L,
    D, R | DR | D, R | DR | D | DL | L, D | DL | L, U | R, U | L, U | R | L, U | D | L,
    U | D, U | UR | R | DR | D, SIDES | CORNERS, U | D | DL | L | UL, U | UR | R | D, R | DR | D | L,
    U | R | DR | D, R | D | DL | L,
    U, U | UR | R, U | UR | R | L | UL, U | L | UL, U | R | L | UL, U | D | DL | L, U | UR | R | L, U | D | L | UL,
    SIDES | UR | DL, SIDES, SIDES | UR | DR, SIDES | DR | DL, SIDES | DR, SIDES | DL,
    SIDES | UL | UR | DL, SIDES | UL | UR | DR,
    SIDES | UL | DR, None, SIDES | UL | UR, SIDES | UL | DL, SIDES | UR, SIDES | UL,
    SIDES | UL | DL | DR, SIDES | UR | DL | DR,
]
VECTORS = {"down": (0, -1, 0), "up": (0, 1, 0), "north": (0, 0, -1), "south": (0, 0, 1),
           "west": (-1, 0, 0), "east": (1, 0, 0)}
NAMES = {v: k for k, v in VECTORS.items()}
# `Axes::cube`: where the game takes the right and the top of a side's texture to be.
CUBE = {"down": ("east", "south"), "up": ("east", "north"), "north": ("west", "up"),
        "south": ("east", "up"), "west": ("south", "up"), "east": ("north", "up")}


def neg(v):
    return tuple(-c for c in v)


def plus(*vs):
    return tuple(map(sum, zip(*vs)))


def axis_of(side):
    return "xyz"[[c != 0 for c in VECTORS[side]].index(True)]


def positive(side):
    return sum(VECTORS[side]) > 0


# ------------------------------------------------------------------------------------------------
# `AllCTTypes`
# ------------------------------------------------------------------------------------------------

def horizontal(c):
    return c["right"] + 2 * c["left"]


def kryppers(c):
    return 0 if not c["right"] and not c["left"] else 3 if not c["right"] else 2 if not c["left"] else 1


def vertical(c):
    return c["up"] + 2 * c["down"]


def rectangle(c):
    x = 2 if c["left"] and c["right"] else 3 if c["left"] else 1 if c["right"] else 0
    y = 1 if c["up"] and c["down"] else 2 if c["up"] else 0 if c["down"] else 3
    return x + y * 4


def omni(c):
    x, y = c["up"] + 2 * c["down"], c["left"] + 2 * c["right"]
    tl, tr, bl, br = c["tl"], c["tr"], c["bl"], c["br"]
    borders = 4 - c["up"] - c["down"] - c["left"] - c["right"]
    if borders == 0:
        x += tr + 2 * tl
        y += 2 * br + bl
    if borders == 1:
        if not c["right"] and (tl or bl):
            x, y = -1 + bl + 2 * tl, 4
        if not c["left"] and (tr or br):
            x, y = -1 + br + 2 * tr, 5
        if not c["down"] and (tl or tr):
            x, y = -1 + tl + 2 * tr, 6
        if not c["up"] and (bl or br):
            x, y = -1 + bl + 2 * br, 7
    if borders == 2 and (tl or bl or tr or br):
        x += 3
    return x + 8 * y


def roof(c):
    up, down, left, right = c["up"], c["down"], c["left"], c["right"]
    tl, tr, bl, br = c["tl"], c["tr"], c["bl"], c["br"]
    left_drops, right_drops = not left and right and (up or down), left and not right and (up or down)
    if down and not up and (left or right):
        return (0 if br else 5) if left_drops else (2 if bl else 5) if right_drops else 1
    if up and not down and (left or right):
        return (8 if tr else 5) if left_drops else (10 if tl else 5) if right_drops else 9
    if left_drops:
        return 4
    if right_drops:
        return 6
    if not (up and down and left and right):
        return 5
    if bl and tr:
        if tl != br:
            return 12 if tl else 15
        if not tl:
            return 7
    if br and tl:
        if tr != bl:
            return 13 if tr else 14
        if not tr:
            return 11
    return 5


GRID = {horizontal: 2, kryppers: 2, vertical: 2, rectangle: 4, omni: 8, roof: 4}
ROOF_STAIR = [[1, 6, 9, 4], [14, 12, 13, 15], [2, 10, 8, 0], [5, 5, 5, 5]]


# ------------------------------------------------------------------------------------------------
# How a sheet lies on a side
# ------------------------------------------------------------------------------------------------

def frame(side, up=None, right=None, flip_h=False, flip_v=False):
    """`buildContext`: the ways right and up on the sheet, as directions in the world."""
    v = VECTORS[up or ("north" if axis_of(side) == "y" else "up")]
    h = VECTORS[right or ("south" if axis_of(side) == "x" else "west")]
    if positive(side):
        h = neg(h)
    if side == "down":
        h, v = neg(h), neg(v)
    return (neg(h) if flip_h else h, neg(v) if flip_v else v)


def context(mask, side, axes):
    """What joins on the sheet when the neighbours in `mask`, by the game's directions, do."""
    r0, u0 = (VECTORS[n] for n in CUBE[side])
    offsets = {U: u0, UR: plus(u0, r0), R: r0, DR: plus(neg(u0), r0), D: neg(u0), DL: plus(neg(u0), neg(r0)),
               L: neg(r0), UL: plus(u0, neg(r0))}
    joined = {offsets[bit] for bit in offsets if mask & bit}
    h, v = axes
    at = {"up": v, "down": neg(v), "left": neg(h), "right": h}
    at.update(tl=plus(v, neg(h)), tr=plus(v, h), bl=plus(neg(v), neg(h)), br=plus(neg(v), h))
    return {name: offset in joined for name, offset in at.items()}


def tiles(kind, side, axes):
    return tuple(None if mask is None else kind(context(mask, side, axes)) for mask in FULL)


# ------------------------------------------------------------------------------------------------
# What joins
# ------------------------------------------------------------------------------------------------

def match(blocks, front=False):
    """`blocks`: names, each with the properties it needs."""
    where = "_in_front" if front else ""
    out = [{"type": "match_state" + where, "block": f"create:{name}" if ":" not in name else name, "properties": props}
           for name, props in blocks]
    return out[0] if len(out) == 1 else {"type": "or", "predicates": out}


def unless_covered(blocks):
    """`isBeingBlocked`"""
    return {"type": "and", "predicates": [match(blocks), {"type": "not", "predicate": match(blocks, True)}]}


AXES = ("x", "y", "z")


def casing_blocks(casing, side):
    """`CasingConnectivity`: the blocks whose `side` is this casing."""
    axis = axis_of(side)
    if casing == "copper":
        return [("copper_casing", {}), ("encased_fluid_pipe", {side: "false"})]
    out = [(casing + "_casing", {})]
    if casing in ("andesite", "brass"):
        out.append((casing + "_encased_shaft", {"axis": [a for a in AXES if a != axis]}))
        shaft = "top_shaft" if positive(side) else "bottom_shaft"
        out += [(f"{casing}_encased_{cog}", {"axis": axis, shaft: "false"}) for cog in ("cogwheel", "large_cogwheel")]
    if casing == "andesite":
        out.append(("gearbox", {"axis": axis}))
    return out


def fits(blocks, name, state):
    for other, props in blocks:
        if other == name:
            return all(state.get(k) in (v if isinstance(v, list) else [v]) for k, v in props.items())
    return False


WEATHER = ("", "exposed_", "weathered_", "oxidized_")
STONES = ("andesite", "asurine", "calcite", "crimsite", "deepslate", "diorite", "dripstone", "granite", "limestone",
          "ochrum", "scorchia", "scoria", "tuff", "veridium")
WOODS = ("oak", "spruce", "birch", "acacia", "jungle", "dark_oak", "mangrove", "crimson", "warped", "cherry", "bamboo")


def roofs(shape):
    return [f"{wax}{w}copper_{kind}{shape}" for wax in ("", "waxed_") for w in WEATHER for kind in
            (("shingles", "tiles") if not shape else ("shingle", "tile"))]


# What stands on a roof without making it join: the common ones that nothing collides with.
FLAT = ("air", "cave_air", "void_air", "water", "lava", "light", "torch", "wall_torch", "soul_torch", "soul_wall_torch",
        "copper_torch", "copper_wall_torch", "redstone_torch", "redstone_wall_torch", "redstone_wire", "lever", "vine",
        "tripwire", "tripwire_hook", "rail", "powered_rail", "detector_rail", "activator_rail", "fire")


def full_roofs():
    vanilla = [f"minecraft:{wax}{w}{b}" for wax in ("", "waxed_") for w in WEATHER
               for b in (["cut_copper"] + (["copper_block"] if not w else ["copper"]))]
    return ([(n, {}) for n in roofs("") + vanilla] + [(n, {"type": ["top", "double"]}) for n in roofs("_slab")]
            + [(n, {}) for n in roofs("_stairs")])


def texture(name):
    return f"create:block/{name}"


def behaviour(name, state, side, shown, model):
    """The sheet of a side of a block that shows the texture `shown`, or None: the sheet's name, its
    type, how it lies and what it joins."""
    axis, end = state.get("axis"), axis_of(side) == "y"
    same = [(name, {})]
    if name.endswith("_encased_cogwheel") and axis_of(side) != axis and shown == texture(name + "_side"):
        upright = axis == "x" or axis == "z" and axis_of(side) == "x"
        back = axis != "y" and not end and positive(side)
        flip_h = axis == "y" or axis == "z" and side == "down" or back
        flip_v = side != "south" if axis == "x" and axis_of(side) == "z" else back
        large = [(n, {"axis": axis}) for n in
                 ("large_cogwheel", "andesite_encased_large_cogwheel", "brass_encased_large_cogwheel")]
        joins = {"type": "or", "predicates": [match([(name, {"axis": axis})]), match(large, True)]}
        return name + "_side", vertical if upright else horizontal, frame(side, flip_h=flip_h, flip_v=flip_v), joins
    if name.endswith("_scaffolding"):
        metal = name.removesuffix("_scaffolding")
        own = [(name, {"bottom": "true"})]
        if state["bottom"] == "false":
            return None
        if end:
            if shown != texture(metal + "_casing"):
                return None
            return metal + "_casing", omni, frame(side), unless_covered(own)
        for sheet in (f"scaffold/{metal}_scaffold", f"scaffold/{metal}_scaffold_inside"):
            if shown == texture(sheet):
                return sheet, horizontal, frame(side), match(own)
        return None
    if name == "metal_girder":
        if state != {"x": "false", "z": "false"} or end or shown != texture("girder_pole_side"):
            return None
        return "girder_pole_side", vertical, frame(side), match([(name, state)])
    if name.endswith("_pillar"):
        return pillar(name, axis, side, shown.split("block/")[1])
    if name.startswith("layered_"):
        sheet = shown.split("block/")[1]
        return sheet, omni if end else kryppers, frame(side), unless_covered(same)
    for casing in ("andesite", "brass", "copper", "shadow_steel", "refined_radiance"):
        blocks = casing_blocks(casing, side)
        if name in [b for b, _ in blocks]:
            if shown != texture(casing + "_casing") or not fits(blocks, name, state):
                return None
            flip = "cogwheel" in name and axis != "y" and not end and positive(side)
            return casing + "_casing", omni, frame(side, flip_h=flip, flip_v=flip), unless_covered(blocks)
    if name == "railway_casing":
        sheet = "railway_casing" if end else "railway_casing_side"
        return sheet, omni, frame(side), unless_covered(same)
    if name.endswith("linear_chassis"):
        along = axis_of(side) == axis
        up, right = None, None
        if not along:
            up = NAMES[tuple(int(a == axis) for a in AXES)]
            if axis != "y":
                right = "down" if not end else "north" if axis == "x" else "east"
        flip = axis != "y" and (along and positive(side) or not along and side == "down")
        flip_h = flip or not along and axis == "x" and not end
        own = [(name, {"axis": axis})]
        joins = unless_covered(own) if along else match(own)
        return shown.split("block/")[1], omni, frame(side, up, right, flip_h, flip), joins
    pane = name.endswith("_pane")
    base = name.removesuffix("_pane")
    sheets = {"framed_glass": (omni, "framed_glass"), "horizontal_framed_glass": (kryppers, "horizontal_framed_glass"),
              "vertical_framed_glass": (vertical, "vertical_framed_glass"),
              "industrial_iron_window": (rectangle, "industrial_iron_window"),
              "ornate_iron_window": (vertical, "ornate_iron_window")}
    sheets.update({f"{w}_window": (vertical, f"{w}_window") for w in WOODS})
    if base == "weathered_iron_window" and not pane:
        sheets[base] = (rectangle, model.split("/")[-1])
    if base in sheets:
        kind, sheet = sheets[base]
        original = "framed_glass" if "framed" in base else base
        if shown != texture("palettes/" + original):
            return None
        if pane:
            return "palettes/" + sheet, kind, frame(side, flip_h=not positive(side)), match(same)
        if end:
            if base not in ("framed_glass", "horizontal_framed_glass"):
                return None
            kind, sheet = omni, "framed_glass"
        return "palettes/" + sheet, kind, frame(side), unless_covered(same)
    plain = name.removeprefix("waxed_")
    for kind in ("shingle", "tile"):
        for w in WEATHER:
            stem = f"{w}copper_{kind}"
            if plain.removesuffix("_slab").removesuffix("_stairs") not in (stem, stem + "s"):
                continue
            if side != "up" or not shown.endswith("roof_top"):
                return None
            sheet = f"copper/{stem}s_top"
            if name.endswith("_stairs") and state.get("half") == "bottom":
                return sheet, stair_tile(state), None, None
            solid = {"type": "not", "predicate": match([("minecraft:" + n, {}) for n in FLAT], True)}
            if name.endswith("_slab") and state.get("type") == "bottom":
                # Every higher block and every other low slab.
                solid = {"type": "not", "predicate": match([("minecraft:" + n, {}) for n in FLAT])}
            joins = {"type": "or", "predicates": [match(full_roofs()), solid]}
            return sheet, roof, frame(side), joins
    return None


def clockwise(side):
    return NAMES[(-VECTORS[side][2], VECTORS[side][1], VECTORS[side][0])]


# `ConnectedPillarBlock.connection`: the property that says whether a side is joined.
PILLAR_SIDES = {"x": {"up": "east", "north": "north", "south": "south", "down": "west"},
                "y": {s: s for s in ("east", "north", "south", "west")},
                "z": {"up": "west", "west": "south", "east": "north", "down": "east"}}


def pillar(name, axis, side, sheet):
    """`RotatedPillarCTBehaviour`"""
    end, flat = axis_of(side) == axis, axis_of(side) == "y"
    # The kept sides of a pillar and of the one beside it agree, so the other one's tells it.
    joins = []
    r0, u0 = CUBE[side]
    ways = {"top": u0, "right": r0, "bottom": NAMES[neg(VECTORS[u0])], "left": NAMES[neg(VECTORS[r0])]}
    for places in (("top",), ("right",), ("bottom",), ("left",), ("top", "right"), ("bottom", "right"),
                   ("bottom", "left"), ("top", "left")):
        needs = {PILLAR_SIDES[axis][NAMES[neg(VECTORS[ways[p]])]]: "true" for p in places if axis_of(ways[p]) != axis}
        joins.append({"type": "and", "predicates": [{"type": "is_direction", "direction": "_".join(places)},
                                                    match([(name, dict(axis=axis, **needs))])]})
    joins = {"type": "or", "predicates": joins}
    if end:
        joins = {"type": "and", "predicates": [
            joins, {"type": "not", "predicate": match([(name, {"axis": axis})], True)}]}
    up = "north" if flat else "up"
    right = "south" if axis_of(side) == "x" else "west"
    if axis == "x" and flat:
        up, right = clockwise(up), clockwise(right)
    elif axis != "y" and not end and not flat:
        up = "east" if axis == "x" else "north"
        right = "up" if positive(side) else "down"
    back = {"x": not positive(side) and axis_of(side) != "x", "y": False,
            "z": side != "north" and not positive(side)}[axis]
    upside = back and not (axis == "x" and side == "north" or axis == "z" and side == "west")
    return sheet, omni if end else rectangle, frame(side, up, right, back, upside), joins


def stair_tile(state):
    """`getStairMapping`"""
    turn = ["south", "west", "north", "east"].index(state["facing"])
    shape = state["shape"]
    if shape.endswith("left"):
        turn = (turn - 1) % 4
    kind = 0 if shape == "straight" else 1 if shape.startswith("inner") else 2
    return ROOF_STAIR[(2 if kind >= 2 else 0) + kind % 2][(2 if turn >= 2 else 0) + turn % 2]


BLOCKS = (
    [f"{c}_casing" for c in ("andesite", "brass", "copper", "shadow_steel", "refined_radiance", "railway")]
    + [f"{c}_encased_{b}" for c in ("andesite", "brass") for b in ("shaft", "cogwheel", "large_cogwheel")]
    + ["gearbox", "encased_fluid_pipe", "linear_chassis", "secondary_linear_chassis"]
    + [b + p for b in ["framed_glass", "horizontal_framed_glass", "vertical_framed_glass", "industrial_iron_window",
                       "ornate_iron_window"] + [f"{w}_window" for w in WOODS] for p in ("", "_pane")]
    + [f"layered_{stone}" for stone in STONES] + [f"{stone}_pillar" for stone in STONES] + ["metal_girder"]
    + [f"{metal}_scaffolding" for metal in ("andesite", "brass", "copper")]
    + ["weathered_iron_window"] + roofs("") + roofs("_slab") + roofs("_stairs")
)

# ------------------------------------------------------------------------------------------------
# Models
# ------------------------------------------------------------------------------------------------

CUBE_SIDES = {
    "cube_all": dict.fromkeys(VECTORS, "all"),
    "cube_column": {s: "end" if s in ("up", "down") else "side" for s in VECTORS},
    "cube_column_horizontal": {s: "end" if s in ("up", "down") else "side" for s in VECTORS},
    "cube_bottom_top": {s: {"up": "top", "down": "bottom"}.get(s, "side") for s in VECTORS},
}
# Parents that stay: only what shows on top of them changes.
TOPS = {"slab": "top", "slab_top": "top", "stairs": "top", "inner_stairs": "top", "outer_stairs": "top"}


def turned(side, x, y):
    n = VECTORS[side]
    for _ in range(x // 90 % 4):
        n = (n[0], n[2], -n[1])
    for _ in range(y // 90 % 4):
        n = (-n[2], n[1], n[0])
    return NAMES[n]


class Importer:
    def __init__(self, source, create_assets, decode, encode):
        self.assets, self.decode, self.encode = create_assets, decode, encode
        self.roots = [os.path.join(source, "src", part, "resources", "assets", "create")
                      for part in ("generated", "main")] + [create_assets]
        self.sheets, self.models, self.cache = {}, {}, {}

    def find(self, *path):
        for root in self.roots:
            file = os.path.join(root, *path)
            if os.path.isfile(file):
                return file
        raise FileNotFoundError(os.path.join(*path))

    def model(self, name):
        """The textures of a model and either its elements or the vanilla shape it is of."""
        with open(self.find("models", *(name.split(":")[-1] + ".json").split("/")), encoding="utf-8") as f:
            data = json.load(f)
        parent, textures, elements = data.get("parent"), {}, None
        shape = None
        if parent and parent.startswith("create:"):
            textures, elements, shape = self.model(parent)
            textures = dict(textures)
        elif parent:
            shape = parent.split("/")[-1]
        textures.update(data.get("textures", {}))
        return textures, data.get("elements", elements), shape

    def sheet_image(self, sheet):
        if sheet not in self.cache:
            with open(self.find("textures", "block", *(sheet + "_connected.png").split("/")), "rb") as f:
                self.cache[sheet] = self.decode(f.read())
        return self.cache[sheet]

    def write_image(self, name, rows, meta):
        file = os.path.join(self.assets, "textures", "block", "connected", *name.split("/")) + ".png"
        os.makedirs(os.path.dirname(file), exist_ok=True)
        with open(file, "wb") as f:
            f.write(self.encode(rows))
        if meta:
            with open(file + ".mcmeta", "w", encoding="utf-8") as f:
                json.dump({"fusion": {"type": "connecting", "layout": "full"}}, f)

    def sheet(self, sheet, kind, side, axes):
        """The texture to show; sheets that come out the same are written once."""
        if isinstance(kind, int):
            order, grid = kind, GRID[roof]
        else:
            order, grid = tiles(kind, side, axes), GRID[kind]
        key = (sheet, order)
        if key not in self.sheets:
            number = sum(1 for s, _ in self.sheets if s == sheet)
            name = f"{sheet}_{number}"
            self.sheets[key] = name
            rows = self.sheet_image(sheet)
            size = len(rows) // grid
            pick = lambda tile, y: rows[tile // grid * size + y][tile % grid * size : (tile % grid + 1) * size]
            if isinstance(kind, int):
                self.write_image(name, [pick(kind, y) for y in range(size)], False)
            else:
                empty = [(0, 0, 0, 0)] * size
                out = [sum((list(empty if t is None else pick(t, y)) for t in order[row * 8 : row * 8 + 8]), [])
                       for row in range(6) for y in range(size)]
                self.write_image(name, out, True)
        return f"create:block/connected/{self.sheets[key]}"

    def connect(self, name, state, entry):
        """A blockstate's model as it shows in the world."""
        original = entry["model"]
        textures, elements, shape = self.model(original)
        x, y = entry.get("x", 0), entry.get("y", 0)

        def resolve(key):
            value = key
            while value.startswith("#"):
                value = textures[value[1:]]
            return value

        out = {"loader": "fusion:model", "type": "fusion:connecting", "textures": dict(textures), "connections": {}}
        if elements is None and shape in TOPS:
            sides = {"up": "#" + TOPS[shape]}
            out["parent"] = "minecraft:block/" + shape
        elif elements is None:
            sides = {side: "#" + key for side, key in CUBE_SIDES[shape].items()}
            out["parent"] = "minecraft:block/block"
            out["textures"].setdefault("particle", resolve(sides["north"]))
        changed = False

        def join(side, key):
            nonlocal changed
            world = turned(side, x, y)
            found = behaviour(name, state, world, resolve(key), original)
            if found is None:
                return key
            sheet, kind, axes, joins = found
            changed = True
            new = f"ct_{side}"
            out["textures"][new] = self.sheet(sheet, kind, world, axes)
            if joins:
                out["connections"][new] = joins
            return "#" + new

        if elements is None and shape in TOPS:
            new = join("up", sides["up"])
            if changed:
                key = new[1:]
                out["textures"][TOPS[shape]] = out["textures"].pop(key)
                if key in out["connections"]:
                    out["connections"][TOPS[shape]] = out["connections"].pop(key)
        elif elements is None:
            faces = {side: {"texture": join(side, key), "cullface": side} for side, key in sides.items()}
            if shape == "cube_column_horizontal":
                faces["up"]["rotation"] = 180
            out["elements"] = [{"from": [0, 0, 0], "to": [16, 16, 16], "faces": faces}]
        else:
            out["parent"] = "minecraft:block/block"
            out["elements"] = []
            for element in elements:
                faces = {side: dict(face, texture=join(side, face["texture"])) for side, face in element["faces"].items()}
                out["elements"].append(dict(element, faces=faces))
        if not changed:
            return entry
        if not out["connections"]:
            out = {k: v for k, v in out.items() if k not in ("loader", "type", "connections")}
        text = json.dumps(out, sort_keys=True)
        if text not in self.models:
            number = sum(1 for n in self.models.values() if n.rsplit("_", 1)[0] == name)
            self.models[text] = f"{name}_{number}"
            file = os.path.join(self.assets, "models", "block", "connected", f"{name}_{number}.json")
            os.makedirs(os.path.dirname(file), exist_ok=True)
            with open(file, "w", encoding="utf-8") as f:
                json.dump(out, f, indent=1)
        return dict(entry, model=f"create:block/connected/{self.models[text]}")

    def block(self, name):
        with open(self.find("blockstates", name + ".json"), encoding="utf-8") as f:
            table = json.load(f)

        def every(state, value):
            if isinstance(value, list):
                return [self.connect(name, state, v) for v in value]
            return self.connect(name, state, value)

        if "variants" in table:
            for key, value in table["variants"].items():
                table["variants"][key] = every(dict(p.split("=") for p in key.split(",") if p), value)
        for part in table.get("multipart", []):
            part["apply"] = every(part.get("when", {}), part["apply"])
        with open(os.path.join(self.assets, "blockstates", name + ".json"), "w", encoding="utf-8") as f:
            json.dump(table, f, indent=2)


def import_connected(source, create_assets, decode, encode):
    """`--connected <Create source>`"""
    work = Importer(source, create_assets, decode, encode)
    for name in BLOCKS:
        work.block(name)
    return len(work.sheets) + len(work.models) + len(BLOCKS)
