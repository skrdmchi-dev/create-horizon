#!/usr/bin/env python3
"""
Extract Create 6.0.10 assets locally from a user-provided Create JAR into `assets/`
and generate Horizon 26.3 compatibility definitions (item definitions, GUI sprite
mirrors, spruce water wheel variants, animated Basin fluid surfaces, and 3D extruded
Basin item/ore models).

Create's art assets are All Rights Reserved by The Create Team and are NEVER committed
to this repository. Every developer/builder supplies their own legitimately downloaded
`create-1.21.1-6.0.10.jar`.

Usage:
    python scripts/import_create_assets.py [path/to/create-1.21.1-6.0.10.jar]
"""

import glob
import io
import json
import os
import re
import shutil
import struct
import sys
import zipfile
import zlib


def find_create_jar(repo_root: str) -> str:
    if len(sys.argv) >= 2 and sys.argv[1] and not sys.argv[1].startswith("--"):
        p = os.path.abspath(sys.argv[1])
        if os.path.isfile(p):
            return p
        sys.exit(f"Error: JAR file not found: {p}")
    candidates = sorted(glob.glob(os.path.join(repo_root, "create-assets", "*.jar")))
    if candidates:
        return candidates[-1]
    sys.exit(
        "No Create JAR found.\n"
        "Download create-1.21.1-6.0.10.jar from Modrinth or CurseForge, drop it into\n"
        "  create-assets/\n"
        "and run:\n"
        "  python scripts/import_create_assets.py"
    )


BELT_SCROLL_FRAMES = 128
BELT_FLAT_PARTS = ["start", "middle", "end", "start_bottom", "middle_bottom", "end_bottom"]
BELT_DIAGONAL_PARTS = ["diagonal_start", "diagonal_middle", "diagonal_end"]
ROPE_COIL_FRAMES = 64


def scroll_belt_model(model, texture, shift_px):
    """Retarget a belt model onto a 16x32 scroll strip, `shift_px` pixels along it."""
    out = {
        "parent": model.get("parent", "block/block"),
        "textures": {"belt": texture, "particle": texture},
        "elements": [],
    }
    for element in model["elements"]:
        element = dict(element)
        faces = {}
        for side, face in element["faces"].items():
            face = dict(face)
            u0, v0, u1, v1 = face["uv"]
            # The strip is twice as tall as the 16x16 original, so v units cover two pixels.
            face["uv"] = [u0, (v0 + shift_px) / 2, u1, (v1 + shift_px) / 2]
            face["texture"] = "#belt"
            faces[side] = face
        element["faces"] = faces
        out["elements"].append(element)
    return out


def generate_belt_frames(create_assets: str) -> int:
    src_dir = os.path.join(create_assets, "models", "block", "belt")
    out_dir = os.path.join(create_assets, "models", "block", "belt_scroll")
    written = 0
    for parts, texture, loop_px in [
        # BeltVisual.SCROLL_FACTOR_OTHERWISE (1/2) and SCROLL_FACTOR_DIAGONAL (3/8) of 32px
        (BELT_FLAT_PARTS, "create:block/belt_scroll", 16.0),
        (BELT_DIAGONAL_PARTS, "create:block/belt_diagonal_scroll", 12.0),
    ]:
        for part in parts:
            src = os.path.join(src_dir, f"{part}.json")
            with open(src, "r", encoding="utf-8") as f:
                model = json.load(f)
            part_dir = os.path.join(out_dir, part)
            os.makedirs(part_dir, exist_ok=True)
            for frame in range(BELT_SCROLL_FRAMES):
                body = scroll_belt_model(model, texture, loop_px * frame / BELT_SCROLL_FRAMES)
                with open(os.path.join(part_dir, f"{frame}.json"), "w", encoding="utf-8") as f:
                    json.dump(body, f, separators=(",", ":"))
                written += 1
    return written


def generate_rope_coils(create_assets: str) -> int:
    """`AbstractPulleyRenderer.scrollCoil`: the coil of a Rope Pulley at every step of its scroll."""
    folder = os.path.join(create_assets, "models", "block", "rope_pulley")
    with open(os.path.join(folder, "rope_coil.json"), "r", encoding="utf-8") as f:
        model = json.load(f)
    out = os.path.join(folder, "coil_scroll")
    os.makedirs(out, exist_ok=True)
    for frame in range(ROPE_COIL_FRAMES):
        body = scroll_belt_model(model, "create:block/rope_pulley_coil_scroll", 16.0 * frame / ROPE_COIL_FRAMES)
        with open(os.path.join(out, f"{frame}.json"), "w", encoding="utf-8") as f:
            json.dump(body, f, separators=(",", ":"))
    return ROPE_COIL_FRAMES


def generate_crafter_belts(create_assets: str) -> int:
    """`MechanicalCrafterRenderer` shifts the belt by a quarter of its texture per frame."""
    folder = os.path.join(create_assets, "models", "block", "mechanical_crafter")
    with open(os.path.join(folder, "belt_animated.json"), "r", encoding="utf-8") as f:
        source = f.read()
    for frame in range(4):
        model = json.loads(source)
        for element in model["elements"]:
            for face in element["faces"].values():
                u0, v0, u1, v1 = face["uv"]
                face["uv"] = [u0 + 4 * frame, v0, u1 + 4 * frame, v1]
        with open(os.path.join(folder, f"belt_animated_{frame}.json"), "w", encoding="utf-8") as f:
            json.dump(model, f, separators=(",", ":"))

    # `CrafterCTBehaviour`: the casing of crafters filled together, one model per face and tile.
    # They lie just above the block's own faces.
    textures = os.path.join(create_assets, "textures", "block")
    names = ("brass_casing_connected", "crafter_side_connected")
    missing = [n for n in names if not os.path.exists(os.path.join(textures, f"{n}.png"))]
    if missing:
        jar_path = find_create_jar(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        with zipfile.ZipFile(jar_path) as jar:
            for name in missing:
                with open(os.path.join(textures, f"{name}.png"), "wb") as f:
                    f.write(jar.read(f"assets/create/textures/block/{name}.png"))
    with open(os.path.join(folder, "block.json"), "r", encoding="utf-8") as f:
        elements = json.load(f)["elements"]
    out = os.path.join(folder, "connected")
    os.makedirs(out, exist_ok=True)
    lift = 0.05
    for side in ("north", "south", "up", "down", "east", "west"):
        front = side in ("north", "south")
        sheet, texture = (8, "brass_casing_connected") if front else (2, "crafter_side_connected")
        for tile in range(sheet * sheet):
            shift = (tile % sheet * 16, tile // sheet * 16) * 2
            shell = []
            for element in elements:
                face = element["faces"].get(side)
                low, high = element["from"], element["to"]
                spans = [high[i] - low[i] for i in ((0, 1) if front else (0, 2) if side in ("up", "down") else (1, 2))]
                axis, end = {"west": (0, 0), "east": (0, 16), "down": (1, 0), "up": (1, 16),
                             "north": (2, 0), "south": (2, 16)}[side]
                at = high[axis] if end else low[axis]
                if not face or spans[0] < 16 or at != end or (front and spans[1] < 16):
                    continue
                low, high, by = list(low), list(high), lift if end else -lift
                low[axis] += by
                high[axis] += by
                # A hair inside the tile, so that its edge never shows the next one.
                u0, v0, u1, v1 = face["uv"]
                inset = [0.02 if a < b else -0.02 for a, b in ((u0, u1), (v0, v1))]
                inset += [-i for i in inset]
                uv = [(v + i + s) / sheet for v, i, s in zip(face["uv"], inset, shift)]
                shell.append({"from": low, "to": high, "faces": {side: {**face, "uv": uv, "texture": "#0"}}})
            model = {"parent": "block/block", "textures": {"0": f"create:block/{texture}"}, "elements": shell}
            with open(os.path.join(out, f"{side}_{tile}.json"), "w", encoding="utf-8") as f:
                json.dump(model, f, separators=(",", ":"))
    return 4 + 2 * 64 + 4 * 4


def generate_vault_models(create_assets: str) -> int:
    """`ItemVaultCTBehaviour`: one model per place in a vault, and the block state choosing it.

    The block state says where the block sits across, up and along its vault, so the game's own
    chunk drawing shows the connected textures."""
    textures = os.path.join(create_assets, "textures", "block", "vault")
    names = [f"vault_{side}_{size}" for side in ("top", "bottom", "front", "side") for size in ("medium", "large")]
    missing = [n for n in names if not os.path.exists(os.path.join(textures, f"{n}.png"))]
    if missing:
        jar_path = find_create_jar(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        with zipfile.ZipFile(jar_path) as jar:
            for name in missing:
                with open(os.path.join(textures, f"{name}.png"), "wb") as f:
                    f.write(jar.read(f"assets/create/textures/block/vault/{name}.png"))
    with open(os.path.join(create_assets, "models", "block", "item_vault.json"), "r", encoding="utf-8") as f:
        faces = json.load(f)["elements"][0]["faces"]

    vectors = {"east": (1, 0, 0), "west": (-1, 0, 0), "up": (0, 1, 0), "down": (0, -1, 0),
               "south": (0, 0, 1), "north": (0, 0, -1)}
    opposite = {"east": "west", "west": "east", "up": "down", "down": "up", "south": "north", "north": "south"}
    clockwise = {"north": "east", "east": "south", "south": "west", "west": "north"}

    def axis_of(side):
        return "xyz"[[bool(v) for v in vectors[side]].index(True)]

    def tile(axis, face, place):
        """`buildContext` and `AllCTTypes.RECTANGLE` for one face of a vault in the world."""
        positive = sum(vectors[face]) > 0
        if axis_of(face) == "y":
            up, right = ("east", "north") if axis == "x" else ("north", "west")
        elif axis_of(face) == axis:
            up, right = "up", "south" if axis == "x" else "west"
        else:
            up, right = "east" if axis == "x" else "north", "up" if positive else "down"
        if positive:
            right = opposite[right]
        if face == "down":
            up, right = opposite[up], opposite[right]

        def joined(side):
            at = place["height" if axis_of(side) == "y" else "length" if axis_of(side) == axis else "across"]
            return at in (("start", "middle") if sum(vectors[side]) > 0 else ("middle", "end"))

        u, d, r, l = joined(up), joined(opposite[up]), joined(right), joined(opposite[right])
        return 2 if l and r else 3 if l else 1 if r else 0, 1 if u and d else 2 if u else 0 if d else 3

    out = os.path.join(create_assets, "models", "block", "item_vault")
    os.makedirs(out, exist_ok=True)
    variants, written = {}, 0
    places = ("single", "start", "middle", "end")
    for axis in ("x", "z"):
        for large in (False, True):
            for across in places:
                for height in places:
                    for length in places:
                        key = f"axis={axis},large={str(large).lower()},across={across},height={height},length={length}"
                        size = "large" if large else "medium"
                        name = f"{axis}_{size}_{across}_{height}_{length}"
                        model = {}
                        for side, face in faces.items():
                            # Vaults along X are turned by a quarter.
                            world = clockwise.get(side, side) if axis == "x" else side
                            kind = side if side in ("up", "down") else "front" if side in ("north", "south") else "side"
                            kind = {"up": "top", "down": "bottom"}.get(kind, kind)
                            shift = tile(axis, world, {"across": across, "height": height, "length": length}) * 2
                            u0, v0, u1, v1 = face["uv"]
                            inset = [0.02 if a < b else -0.02 for a, b in ((u0, u1), (v0, v1))]
                            inset += [-i for i in inset]
                            uv = [(v + i + 16 * s) / 4 for v, i, s in zip(face["uv"], inset, shift)]
                            model[side] = {**face, "uv": uv, "texture": f"#{kind}", "cullface": side}
                        body = {
                            "parent": "block/block",
                            "textures": {
                                "particle": "create:block/vault/vault_top_small",
                                **{k: f"create:block/vault/vault_{k}_{size}" for k in ("top", "bottom", "front", "side")},
                            },
                            "elements": [{"from": [0, 0, 0], "to": [16, 16, 16], "faces": model}],
                        }
                        with open(os.path.join(out, f"{name}.json"), "w", encoding="utf-8") as f:
                            json.dump(body, f, separators=(",", ":"))
                        written += 1
                        variants[key] = {"model": f"create:block/item_vault/{name}", **({"y": 90} if axis == "x" else {})}
    with open(os.path.join(create_assets, "blockstates", "item_vault.json"), "w", encoding="utf-8") as f:
        json.dump({"variants": variants}, f, separators=(",", ":"))
    return written


def generate_tank_models(create_assets: str, source: str | None = None) -> int:
    """`FluidTankModel` and `FluidTankCTBehaviour`: one model per look of a tank block, and the block
    states choosing it, so the game's own chunk drawing shows the joined textures."""
    textures = os.path.join(create_assets, "textures", "block")
    joined_names = ("fluid_tank", "fluid_tank_top", "fluid_tank_inner", "creative_fluid_tank", "creative_casing")
    missing = [f"{n}_connected.png" for n in joined_names if not os.path.exists(os.path.join(textures, f"{n}_connected.png"))]
    if missing and source:
        for name in missing:
            shutil.copy(os.path.join(source, "textures", "block", name), textures)
    elif missing:
        with zipfile.ZipFile(find_create_jar(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))) as jar:
            for name in missing:
                with open(os.path.join(textures, name), "wb") as f:
                    f.write(jar.read(f"assets/create/textures/block/{name}"))

    def load(name):
        with open(os.path.join(create_assets, "models", "block", f"{name}.json"), encoding="utf-8") as f:
            return json.load(f)

    # `buildContext`: what is up and right on each face, and `create_connections`.
    around = {"north": ("up", "west"), "south": ("up", "east"), "east": ("up", "north"), "west": ("up", "south"),
              "up": ("north", "east"), "down": ("south", "east")}
    opposite = {"east": "west", "west": "east", "up": "down", "down": "up", "south": "north", "north": "south"}
    bits = {"west": 1, "east": 2, "north": 4, "south": 8}
    shapes = {"plain": "", **{w: f"_{w}" for w in ("window", "window_nw", "window_sw", "window_ne", "window_se")}}
    written = 0
    for block, prefix in (("fluid_tank", "fluid_tank/block_"), ("creative_fluid_tank", "creative_")):
        out = os.path.join(create_assets, "models", "block", block + "_joined")
        os.makedirs(out, exist_ok=True)
        shifted = {"side": f"create:block/{block}", "flat": ("create:block/fluid_tank_top", "create:block/fluid_tank_inner")
                   if block == "fluid_tank" else ("create:block/creative_casing",)}
        variants = {}
        for bottom in (False, True):
            for top in (False, True):
                part = "single" if top and bottom else "top" if top else "bottom" if bottom else "middle"
                for shape, suffix in shapes.items():
                    base = load(f"{prefix}{part}{suffix}")
                    names = base["textures"]
                    elements = base.get("elements") or load(f"fluid_tank/block_{part}{suffix}")["elements"]
                    for mask in (0, 5, 6, 7, 9, 10, 11, 13, 14, 15):
                        joins = {side: bool(mask & bit) for side, bit in bits.items()}
                        joins.update(up=not top, down=not bottom)
                        extra, parts = {}, []
                        for element in elements:
                            faces = {}
                            for side, face in element["faces"].items():
                                # Walls inside a tank are left out; nothing else is ever hidden.
                                if joins.get(face.get("cullface"), False) and face["cullface"] in bits:
                                    continue
                                face = {k: v for k, v in face.items() if k != "cullface"}
                                key = face["texture"].lstrip("#")
                                texture = names[key]
                                if texture == shifted["side"] if side in bits else texture in shifted["flat"]:
                                    up, right = around[side]
                                    u, d, r, l = joins[up], joins[opposite[up]], joins[right], joins[opposite[right]]
                                    x = 2 if l and r else 3 if l else 1 if r else 0
                                    y = 1 if u and d else 2 if u else 0 if d else 3
                                    u0, v0, u1, v1 = face["uv"]
                                    inset = [0.02 if a < b else -0.02 for a, b in ((u0, u1), (v0, v1))]
                                    inset += [-i for i in inset]
                                    face["uv"] = [(v + i + 16 * at) / 4 for v, i, at in zip(face["uv"], inset, (x, y) * 2)]
                                    face["texture"] = f"#{key}c"
                                    extra[f"{key}c"] = f"{texture}_connected"
                                faces[side] = face
                            if faces:
                                parts.append({**element, "faces": faces})
                        name = f"{part}_{shape}_{mask}"
                        with open(os.path.join(out, f"{name}.json"), "w", encoding="utf-8") as f:
                            json.dump({"parent": "block/block", "textures": {**names, **extra}, "elements": parts}, f,
                                      separators=(",", ":"))
                        written += 1
                        key = f"bottom={str(bottom).lower()},create_connections={mask},shape={shape},top={str(top).lower()}"
                        variants[key] = {"model": f"create:block/{block}_joined/{name}"}
        with open(os.path.join(create_assets, "blockstates", f"{block}.json"), "w", encoding="utf-8") as f:
            json.dump({"variants": variants}, f, separators=(",", ":"))

    # The fluid behind the windows, in tiles: its surface, and a side of 1 to 16 pixels.
    out = os.path.join(create_assets, "models", "block", "fluid_tile")
    os.makedirs(out, exist_ok=True)
    for name, texture in (("water", "minecraft:block/water_still"), ("lava", "minecraft:block/lava_still"),
                          ("chocolate", "create:fluid/chocolate_still"), ("honey", "create:fluid/honey_still"),
                          ("tea", "create:fluid/tea_still"), ("milk", "create:fluid/milk_still")):
        for n in range(17):
            face = {"uv": [0, 0, 16, n or 16], "texture": "#fluid", **({"tintindex": 0} if name == "water" else {})}
            box = {"from": [0, 0, 0], "to": [16, n, 16 if n == 0 else 0], "shade": False,
                   "faces": {"up" if n == 0 else "north": face}}
            with open(os.path.join(out, f"{name}_{n or 'top'}.json"), "w", encoding="utf-8") as f:
                json.dump({"ambientocclusion": False, "textures": {"fluid": texture, "particle": texture}, "elements": [box]}, f,
                          separators=(",", ":"))
            written += 1
    return written


def import_pipes(source: str, create_assets: str) -> int:
    """Glass and encased pipes, and the fluid streaming through a glass pipe."""
    main = os.path.join(source, "src/main/resources/assets/create")
    states = os.path.join(source, "src/generated/resources/assets/create/blockstates")
    files = {f"models/block/{n}.json": main for n in (
        "fluid_pipe/window", "encased_fluid_pipe/block_flat", "encased_fluid_pipe/block_open")}
    files.update({f"textures/block/{n}.png": main for n in ("glass_fluid_pipe", "encased_pipe", "copper_casing")})
    files.update({f"blockstates/{n}.json": os.path.dirname(states) for n in ("glass_fluid_pipe", "encased_fluid_pipe")})
    for f in ("chocolate", "honey", "tea", "milk"):
        files.update({f"textures/fluid/{f}_flow.png{e}": main for e in ("", ".mcmeta")})
    for name, root in files.items():
        target = os.path.join(create_assets, name)
        if os.path.exists(os.path.join(root, name)):
            os.makedirs(os.path.dirname(target), exist_ok=True)
            shutil.copy(os.path.join(root, name), target)

    # `FluidRenderer.renderFluidStream`, running up from the floor: 1 to 8 pixels of it, the half
    # before the middle of the block and the half after it, and its front.
    out = os.path.join(create_assets, "models", "block", "fluid_tile")
    os.makedirs(out, exist_ok=True)
    written = len(files)

    def write(name, texture, tinted, elements):
        for element in elements:
            for face in element["faces"].values():
                face.update({"texture": "#fluid", **({"tintindex": 0} if tinted else {})})
        with open(os.path.join(out, name + ".json"), "w", encoding="utf-8") as f:
            json.dump({"ambientocclusion": False, "textures": {"fluid": texture, "particle": texture},
                       "elements": elements}, f, separators=(",", ":"))

    for name, still in (("water", "minecraft:block/water_still"), ("lava", "minecraft:block/lava_still"),
                        ("chocolate", "create:fluid/chocolate_still"), ("honey", "create:fluid/honey_still"),
                        ("tea", "create:fluid/tea_still"), ("milk", "create:fluid/milk_still")):
        halves = ((5, 8, 13, 16), (8, 11, 0, 3))
        front = [{"from": [x0, 0, z0], "to": [x1, 0, z1], "shade": False, "faces": {"up": {"uv": [u0, v0, u1, v1]}}}
                 for x0, x1, u0, u1 in halves for z0, z1, v0, v1 in halves]
        write(f"{name}_end", still, name == "water", front)
        for half in range(2):
            for n in range(1, 9):
                v = half * 4
                sides = []
                for lo, hi, u0, u1 in ((5, 8, 6.5, 8), (8, 11, 0, 1.5)):
                    uv = {"uv": [u0, v + n / 2, u1, v]}
                    back = 16 - hi, 16 - lo
                    for face, start, end in (("south", (lo, 11), (hi, 11)), ("north", (back[0], 5), (back[1], 5)),
                                             ("east", (11, back[0]), (11, back[1])), ("west", (5, lo), (5, hi))):
                        sides.append({"from": [start[0], 0, start[1]], "to": [end[0], n, end[1]], "shade": False,
                                      "faces": {face: dict(uv)}})
                write(f"{name}_stream_{half}_{n}", still.replace("_still", "_flow"), name == "water", sides)
        written += 17
    return written


def import_funnels(jar_path: str, create_assets: str) -> int:
    """Copies the funnel files that are missing here; existing files stay as they are."""
    wanted = re.compile(
        r"assets/create/(blockstates/\w+_belt_funnel\.json"
        r"|models/block/(\w+_belt_funnel_\w+|belt_funnel/\w+|funnel/flap)\.json"
        r"|textures/block/(funnel/\w+|funnel_open|funnel_closed)\.png(\.mcmeta)?)"
    )
    count = 0
    with zipfile.ZipFile(jar_path) as jar:
        for name in jar.namelist():
            if not wanted.fullmatch(name):
                continue
            target = os.path.join(create_assets, *name.split("/")[2:])
            if os.path.exists(target):
                continue
            os.makedirs(os.path.dirname(target), exist_ok=True)
            with open(target, "wb") as f:
                f.write(jar.read(name))
            count += 1
    return count


def decode_png(data: bytes):
    """Decodes an 8-bit RGB(A) or a palette PNG into rows of (r, g, b, a)."""
    i, idat, palette, alpha = 8, bytearray(), b"", b""
    width = height = kind = bits = 0
    while i < len(data):
        size, tag = struct.unpack(">I4s", data[i : i + 8])
        chunk = data[i + 8 : i + 8 + size]
        i += 12 + size
        if tag == b"IHDR":
            width, height, bits, kind = struct.unpack(">IIBB", chunk[:10])
            if kind not in (2, 3, 6) or bits != 8 and kind != 3:
                raise ValueError("Only 8-bit RGB(A) and palette PNGs are supported")
        elif tag == b"PLTE":
            palette = chunk
        elif tag == b"tRNS":
            alpha = chunk
        elif tag == b"IDAT":
            idat += chunk
    raw = zlib.decompress(bytes(idat))
    step = {6: 4, 2: 3}.get(kind, 1)
    stride = width * step if bits == 8 else (width * bits + 7) // 8
    previous, rows = bytearray(stride), []
    for y in range(height):
        start = y * (stride + 1)
        method, line = raw[start], bytearray(raw[start + 1 : start + 1 + stride])
        for x in range(stride):
            a = line[x - step] if x >= step else 0
            b = previous[x]
            c = previous[x - step] if x >= step else 0
            nearest = min((a, b, c), key=lambda v: abs(a + b - c - v))
            line[x] = (line[x] + (0, a, b, (a + b) // 2, nearest)[method]) & 255
        previous = line
        if kind == 6:
            rows.append([tuple(line[x : x + 4]) for x in range(0, stride, 4)])
        elif kind == 2:
            rows.append([(*line[x : x + 3], 255) for x in range(0, stride, 3)])
        else:
            if bits != 8:
                each = 8 // bits
                line = [line[x // each] >> (each - 1 - x % each) * bits & (1 << bits) - 1 for x in range(width)]
            rows.append(
                [(*palette[v * 3 : v * 3 + 3], alpha[v] if v < len(alpha) else 255) for v in line]
            )
    return rows


def encode_png(rows) -> bytes:
    def chunk(tag, body):
        return struct.pack(">I", len(body)) + tag + body + struct.pack(">I", zlib.crc32(tag + body))

    raw = b"".join(b"\0" + bytes(v for pixel in row for v in pixel) for row in rows)
    header = struct.pack(">IIBBBBB", len(rows[0]), len(rows), 8, 6, 0, 0, 0)
    return (
        b"\x89PNG\r\n\x1a\n"
        + chunk(b"IHDR", header)
        + chunk(b"IDAT", zlib.compress(raw))
        + chunk(b"IEND", b"")
    )


# `AllIcons.I_TUNNEL_*`: columns 4 to 10 of the fourth row.
TUNNEL_MODES = [
    "split",
    "forced_split",
    "round_robin",
    "forced_round_robin",
    "prefer_nearest",
    "randomize",
    "synchronize",
]
# In `ArmBlockEntity.SelectionMode` order.
ARM_MODES = ("round_robin", "forced_round_robin", "prefer_first")
# `WindmillBearingBlockEntity.RotationDirection`: the icon's column and row.
ROTATION_MODES = {"clockwise": (3, 1), "counter_clockwise": (4, 5)}
MOVEMENT_MODES = {"rotate_place": (6, 1), "rotate_place_returned": (7, 1), "rotate_never_place": (8, 1),
                  "move_place": (9, 1), "move_place_returned": (10, 1), "move_never_place": (11, 1)}

CLOCK_HANDS = {"hour_first": (5, 5), "minute_first": (6, 5), "hour_first_24": (7, 5)}


def write_mode_icon(write, icons, folder, name, column, row):
    """An icon of `AllIcons` for a value box in the world and for the board's cursor."""
    icon = [line[column * 16 : (column + 1) * 16] for line in icons[row * 16 : (row + 1) * 16]]

    def tinted(tint):
        return encode_png([[(*(c * t // 255 for c, t in zip(p, tint)), p[3]) for p in line] for line in icon])

    # The world icon is tinted 0x592424, the screen's cursor icon (0.265625, 0.125, 0).
    write(f"textures/block/{folder}/{name}.png", tinted((0x59, 0x24, 0x24)))
    write(f"textures/gui/sprites/{folder}/{name}.png", tinted((68, 32, 0)))
    face = {"uv": [0, 0, 16, 16], "texture": "#icon"}
    texture = f"create:block/{folder}/{name}"
    model = {
        "ambientocclusion": False,
        "textures": {"icon": texture, "particle": texture},
        "elements": [{"from": [0, 0, 0], "to": [16, 16, 0], "shade": False, "faces": {"north": face}}],
    }
    write(f"models/block/{folder}/{name}.json", model)


def import_nixies(source: str, create_assets: str) -> int:
    """`--nixies <Create source>`: the Nixie Tubes of every colour."""
    made = os.path.join(source, "src", "generated", "resources", "assets", "create")
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    files = [os.path.join(made, f) for d in ("blockstates", os.path.join("models", "block"))
             for f in (os.path.join(d, n) for n in os.listdir(os.path.join(made, d))) if f.endswith("nixie_tube.json")]
    files += [os.path.join(main, "models", "block", "nixie_tube", f"{n}.json") for n in ("block", "item")]
    for path in files:
        target = os.path.join(create_assets, os.path.relpath(path, made if path.startswith(made) else main))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(path, target)
    return len(files)


def import_hose(source: str, create_assets: str) -> int:
    """`--hose <Create source>`: the Hose Pulley's moving parts, and its coil at every step of
    `HOSE_PULLEY_COIL`, which goes round once per block of hose (`AbstractPulleyVisual`)."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    models = os.path.join("models", "block", "hose_pulley")
    parts = ("block", "item", "rope", "rope_half", "pulley_magnet", "rope_half_magnet")
    files = [os.path.join(models, f"{n}.json") for n in parts]
    files += [os.path.join("textures", "block", f"{n}.png") for n in ("hose", "hose_pulley", "hose_pulley_coil_scroll")]
    for name in files:
        os.makedirs(os.path.dirname(os.path.join(create_assets, name)), exist_ok=True)
        shutil.copy(os.path.join(main, name), os.path.join(create_assets, name))
    with open(os.path.join(main, models, "hose_coil.json"), encoding="utf-8") as f:
        coil = json.load(f)
    out = os.path.join(create_assets, models, "coil_scroll")
    os.makedirs(out, exist_ok=True)
    frames = 32
    for frame in range(frames):
        shifted = scroll_belt_model(coil, "create:block/hose_pulley_coil_scroll", frame * 16.0 / frames)
        with open(os.path.join(out, f"{frame}.json"), "w", encoding="utf-8") as f:
            json.dump(shifted, f, separators=(",", ":"))
    return len(files) + frames


def import_arm(source: str, create_assets: str) -> int:
    """`--arm <Create source>`: the Mechanical Arm's models, their textures and the mode icons."""
    source = os.path.join(source, "src", "main", "resources", "assets", "create")
    count = 0

    def write(path, body):
        nonlocal count
        target = os.path.join(create_assets, *path.split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(target, "wb") as f:
            f.write(body if isinstance(body, bytes) else json.dumps(body).encode())
        count += 1

    for path in glob.glob(os.path.join(source, "models", "block", "mechanical_arm", "*.json")):
        with open(path, "rb") as f:
            body = f.read()
        write(f"models/block/mechanical_arm/{os.path.basename(path)}", body)
        for texture in json.loads(body).get("textures", {}).values():
            name = f"textures/{texture.removeprefix('create:')}.png"
            origin = os.path.join(source, *name.split("/"))
            if not os.path.exists(os.path.join(create_assets, *name.split("/"))) and os.path.exists(origin):
                with open(origin, "rb") as f:
                    write(name, f.read())
    with open(os.path.join(source, "textures", "gui", "icons.png"), "rb") as f:
        icons = decode_png(f.read())
    for index, name in enumerate(ARM_MODES):
        write_mode_icon(write, icons, "arm_mode", name, 4 + index, 4)
    return count


def import_windmill(source: str, create_assets: str) -> int:
    """`--windmill <Create source>`: the icons of a Windmill Bearing's rotation direction, and
    the light of the pulse blocks."""
    count = 0

    def write(path, body):
        nonlocal count
        target = os.path.join(create_assets, *path.split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(target, "wb") as f:
            f.write(body if isinstance(body, bytes) else json.dumps(body).encode())
        count += 1

    icons_path = os.path.join(source, "src", "main", "resources", "assets", "create", "textures", "gui", "icons.png")
    with open(icons_path, "rb") as f:
        icons = decode_png(f.read())
    for name, (column, row) in ROTATION_MODES.items():
        write_mode_icon(write, icons, "rotation_mode", name, column, row)
    for name, (column, row) in MOVEMENT_MODES.items():
        write_mode_icon(write, icons, "movement_mode", name, column, row)
    for name, (column, row) in CLOCK_HANDS.items():
        write_mode_icon(write, icons, "clock_hands", name, column, row)
    # One block face of the box shown around glued blocks.
    glue = os.path.join(source, "src", "main", "resources", "assets", "create", "textures", "special", "glue.png")
    with open(glue, "rb") as f:
        write("textures/block/super_glue_face.png", f.read())
    texture = "create:block/super_glue_face"
    write("models/block/super_glue_face.json", {
        "ambientocclusion": False,
        "textures": {"glue": texture, "particle": texture},
        "elements": [{
            "from": [0, 16, 0], "to": [16, 16, 16], "shade": False,
            "faces": {"up": {"uv": [0, 0, 16, 16], "texture": "#glue"}},
        }],
    })
    # The light of the pulse blocks, which no block state uses.
    indicator = "models/block/diodes/indicator.json"
    with open(os.path.join(source, "src", "main", "resources", "assets", "create", *indicator.split("/")), "rb") as f:
        write(indicator, f.read())
    return count


def import_steam(source: str, create_assets: str) -> int:
    """`--steam <Create source>`: the moving parts of a Steam Engine, its powered shaft, the boiler
    gauges, and the sheets of steam `SteamJetParticle` draws, as a model for each frame."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    made = os.path.join(source, "src", "generated", "resources", "assets", "create")
    copies = [(main, f"models/block/steam_engine/{n}.json", None)
              for n in ("piston", "linkage", "shaft_connector", "gauge", "gauge_dial")]
    whistle = "models/block/steam_whistle"
    copies += [(main, f"{whistle}/{n}_mouth.json", None) for n in ("small", "medium", "large")]
    copies += [(main, f"{whistle}/extension/{os.path.basename(p)}", None)
               for p in glob.glob(os.path.join(main, *whistle.split("/"), "extension", "*.json"))]
    copies.append((made, "blockstates/steam_whistle_extension.json", None))
    copies += [(main, "models/block/powered_shaft.json", None), (made, "blockstates/powered_shaft.json", None),
               (main, "textures/block/boiler_gauge.png", None)]
    frames = range(23)
    copies += [(main, f"textures/particle/steam_jet_{n}.png", f"textures/block/steam_jet/{n}.png") for n in frames]
    for root, name, to in copies:
        target = os.path.join(create_assets, *(to or name).split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(root, *name.split("/")), target)
    face = {"uv": [0, 0, 16, 16], "texture": "#jet"}
    models = os.path.join(create_assets, "models", "block", "steam_jet")
    os.makedirs(models, exist_ok=True)
    for n in frames:
        texture = f"create:block/steam_jet/{n}"
        # Two crossed sheets, seen from both sides. quadSize is 0.375.
        model = {
            "ambientocclusion": False,
            "textures": {"jet": texture, "particle": texture},
            "elements": [
                {"from": [2, 0, 8], "to": [14, 12, 8], "shade": False, "faces": {"north": face, "south": face}},
                {"from": [8, 0, 2], "to": [8, 12, 14], "shade": False, "faces": {"east": face, "west": face}},
            ],
        }
        with open(os.path.join(models, f"{n}.json"), "w") as f:
            json.dump(model, f)
    return len(copies) + len(frames)


def import_packages(source: str, create_assets: str) -> int:
    """`--packages <Create source>`: package models and textures, and the Packager's moving parts."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    made = os.path.join(source, "src", "generated", "resources", "assets", "create")
    copies = [(main, f"textures/item/package/{os.path.basename(p)}")
              for p in glob.glob(os.path.join(main, "textures", "item", "package", "*.png"))]
    copies += [(main, f"models/item/package/{os.path.basename(p)}")
               for p in glob.glob(os.path.join(main, "models", "item", "package", "*.json"))]
    copies.append((main, "models/item/package_transforms.json"))
    copies += [(main, f"models/block/packager/{n}.json") for n in ("tray", "hatch_open", "hatch_closed")]
    copies.append((main, "models/block/repackager/tray.json"))
    copies += [(main, f"textures/block/{os.path.basename(p)}")
               for p in glob.glob(os.path.join(main, "textures", "block", "packager_*.png"))]
    items = [os.path.basename(p)[:-5] for p in glob.glob(os.path.join(made, "models", "item", "*_package*.json"))]
    copies += [(made, f"models/item/{n}.json") for n in items]
    for root, name in copies:
        target = os.path.join(create_assets, *name.split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(root, *name.split("/")), target)
    for name in items:
        with open(os.path.join(create_assets, "items", f"{name}.json"), "w") as f:
            json.dump({"model": {"type": "minecraft:model", "model": f"create:item/{name}"}}, f)
    return len(copies) + len(items)


def import_fixtures(source: str, create_assets: str) -> int:
    """`--fixtures <Create source>`: what moves on the Analog Lever, Desk Bell and Cuckoo Clocks."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create", "models", "block")
    parts = {
        "analog_lever": ("handle", "indicator"),
        "desk_bell": ("bell", "plunger"),
        "cuckoo_clock": ("hour_hand", "minute_hand", "left_door", "right_door", "pig", "creeper"),
    }
    files = [(folder, f"{name}.json") for folder, names in parts.items() for name in names]
    for folder, name in files:
        target = os.path.join(create_assets, "models", "block", folder, name)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(os.path.join(main, folder, name)) as f:
            model = json.load(f)
        # Create turns some boxes inside out to show their inner faces, which the game refuses.
        model["elements"] = [e for e in model["elements"] if all(a <= b for a, b in zip(e["from"], e["to"]))]
        with open(target, "w") as f:
            json.dump(model, f)
    return len(files)


def import_souls(source: str, create_assets: str) -> int:
    """`--souls <Create source>`: the frames of `SoulParticle` and `SoulBaseParticle` as sheets one
    block wide. The back of a soul is its mirror image."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create", "textures", "particle")
    stages = (("start", 17), ("anim", 16), ("end", 20))
    frames = [("soul", f"soul_sprite_{s}_{n}") for s, count in stages for n in range(1, count + 1)]
    frames += [("soul_base", f"soul_base_{n}") for n in range(8)]
    index = {}
    for folder, name in frames:
        n = index[folder] = index.get(folder, -1) + 1
        for kind in ("textures", "models"):
            os.makedirs(os.path.join(create_assets, kind, "block", folder), exist_ok=True)
        shutil.copy(os.path.join(main, f"{name}.png"), os.path.join(create_assets, "textures", "block", folder, f"{n}.png"))
        texture = f"create:block/{folder}/{n}"
        faces = {"south": {"uv": [0, 0, 16, 16], "texture": "#soul"}, "north": {"uv": [16, 0, 0, 16], "texture": "#soul"}}
        sheet = {"from": [0, 0, 8], "to": [16, 16, 8], "shade": False, "faces": faces}
        model = {"ambientocclusion": False, "render_type": "minecraft:translucent",
                 "textures": {"soul": texture, "particle": texture}, "elements": [sheet]}
        with open(os.path.join(create_assets, "models", "block", folder, f"{n}.json"), "w") as f:
            json.dump(model, f)
    return len(frames)


def import_copycats(source: str, create_assets: str) -> int:
    """`--copycats <Create source>`: `copycat_base`, which one without a material looks like."""
    files = (("main", "models/block/copycat_base/block.json"), ("generated", "blockstates/copycat_base.json"))
    for part, name in files:
        target = os.path.join(create_assets, *name.split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(source, "src", part, "resources", "assets", "create", *name.split("/")), target)
    return len(files)


def import_tracks(source: str, create_assets: str) -> int:
    """`--tracks <Create source>`: the ties, rails and girders that curves of tracks are drawn with."""
    models = os.path.join(source, "src", "main", "resources", "assets", "create", "models", "block")
    names = [f"track/{n}.{end}" for n in ("tie", "segment_left", "segment_right") for end in ("json", "obj")]
    names += [f"metal_girder/segment_{n}.json" for n in ("top", "middle", "bottom")]
    for name in names:
        target = os.path.join(create_assets, "models", "block", *name.split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(models, *name.split("/")), target)
    # One block face of the hints for where a track can go on to.
    special = os.path.join(source, "src", "main", "resources", "assets", "create", "textures", "special")
    texture = "create:block/thin_checkerboard_face"
    target = os.path.join(create_assets, "textures", "block", "thin_checkerboard_face.png")
    shutil.copy(os.path.join(special, "thin_checkerboard.png"), target)
    with open(os.path.join(create_assets, "models", "block", "thin_checkerboard_face.json"), "w") as f:
        json.dump({
            "ambientocclusion": False,
            "textures": {"tile": texture, "particle": texture},
            "elements": [{
                "from": [0, 16, 0], "to": [16, 16, 16], "shade": False,
                "faces": {"up": {"uv": [0, 0, 16, 16], "texture": "#tile"}},
            }],
        }, f)
    return len(names) + 2


def import_doors(source: str, create_assets: str) -> int:
    """`--doors <Create source>`: sliding doors, which are drawn apart from the world while they move."""
    written = 0
    for door in ("andesite_door", "brass_door", "copper_door", "train_door", "framed_glass_door"):
        models = os.path.join(source, "src", "main", "resources", "assets", "create", "models", "block", door)
        target = os.path.join(create_assets, "models", "block", door)
        os.makedirs(target, exist_ok=True)
        for name in os.listdir(models):
            shutil.copy(os.path.join(models, name), target)
            written += 1
        with open(os.path.join(models, "block_bottom.json"), encoding="utf-8") as f:
            textures = json.load(f)["textures"]
        # Only what its broken bits look like.
        hidden = {"textures": {"particle": textures["particle"]}, "elements": []}
        with open(os.path.join(target, "hidden.json"), "w", encoding="utf-8") as f:
            json.dump(hidden, f, indent=2)
        states = os.path.join("resources", "assets", "create", "blockstates", door + ".json")
        with open(os.path.join(source, "src", "generated", states), encoding="utf-8") as f:
            table = json.load(f)
        for key in table["variants"]:
            if "open=true" in key or "visible=false" in key:
                table["variants"][key] = {"model": f"create:block/{door}/hidden"}
        with open(os.path.join(create_assets, "blockstates", door + ".json"), "w", encoding="utf-8") as f:
            json.dump(table, f, indent=2)
        written += 2
    return written


def import_stock(source: str, create_assets: str) -> int:
    """`--stock <Create source>`: the order screen, the bulb and rings of a Stock Link, the hat of
    a Stock Keeper, and the network's sounds."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    frames = range(16)
    copies = [
        ("textures/gui/stock_keeper.png", "textures/gui/sprites/gui/stock_keeper.png"),
        ("textures/gui/requester.png", "textures/gui/sprites/gui/requester.png"),
        ("textures/gui/filters.png", "textures/gui/sprites/gui/filters.png"),
        ("textures/gui/filters_2.png", "textures/gui/sprites/gui/filters_2.png"),
        ("textures/gui/stock_keeper_categories.png", "textures/gui/sprites/gui/stock_keeper_categories.png"),
        ("textures/gui/clipboard.png", "textures/gui/sprites/gui/clipboard.png"),
        ("textures/gui/player_inventory.png", "textures/gui/sprites/gui/player_inventory.png"),
        ("textures/entity/logistics_hat.png", "textures/block/logistics_hat.png"),
        ("textures/block/link_details.png", None),
        ("models/block/display_link/tube.json", None),
        ("models/block/display_link/glow.json", None),
    ]
    copies += [(f"sounds/{n}.ogg", None) for n in ("stock_link", "stock_ticker_request", "stock_ticker_trade")]
    copies += [(f"textures/particle/wifi_{n}.png", f"textures/block/wifi/{n}.png") for n in frames]
    for name, to in copies:
        target = os.path.join(create_assets, *(to or name).split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(main, *name.split("/")), target)

    def write(name, model):
        path = os.path.join(create_assets, "models", "block", *f"{name}.json".split("/"))
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w") as f:
            json.dump(model, f)

    with open(os.path.join(main, "models", "entity", "train_hat.json")) as f:
        hat = json.load(f)
    hat["textures"] = {"0": "create:block/logistics_hat", "particle": "create:block/logistics_hat"}
    # Create turns some boxes inside out to show their inner faces, which the game refuses.
    hat["elements"] = [e for e in hat["elements"] if all(a <= b for a, b in zip(e["from"], e["to"]))]
    write("logistics_hat", hat)
    # The clipboard's picture says whether something is written on it: `ClipboardOverrides`.
    def look(n):
        return {"type": "minecraft:model", "model": f"create:item/clipboard_{n}"}

    cases = [{"when": kind, "model": look(n)} for n, kind in ((1, "written"), (2, "editing"))]
    select = {"type": "minecraft:select", "property": "minecraft:custom_model_data", "index": 0,
              "cases": cases, "fallback": look(0)}
    with open(os.path.join(create_assets, "items", "clipboard.json"), "w") as f:
        json.dump({"model": select}, f, indent=2)
    face = {"uv": [0, 0, 16, 16], "texture": "#ring"}
    for n in frames:
        texture = f"create:block/wifi/{n}"
        # quadSize is 0.5: a sheet one block wide, seen from both sides.
        sheet = {"from": [0, 0, 8], "to": [16, 16, 8], "shade": False, "faces": {"north": face, "south": face}}
        write(f"wifi/{n}", {"ambientocclusion": False, "textures": {"ring": texture, "particle": texture},
                            "elements": [sheet]})
    return len(copies) + len(frames) + 1


def import_chains(source: str, create_assets: str) -> int:
    """`--chains <Create source>`: the moving parts of a Chain Conveyor, and pieces of chain: Create
    slides the chain's texture along one long sheet, here one-block pieces slide, cut at the ends."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    folder = os.path.join(create_assets, "models", "block", "chain_conveyor")
    os.makedirs(folder, exist_ok=True)
    files = [f"{n}.json" for n in ("guard", "shaft", "wheel", "textures")]
    files += [f"conveyor_{n}.{e}" for n in ("ports", "shaft", "wheel") for e in ("obj", "mtl")]
    for name in files:
        shutil.copy(os.path.join(main, "models", "block", "chain_conveyor", name), os.path.join(folder, name))
    textures = [f"{n}.png" for n in ("bullwheel", "conveyor_casing", "conveyor_port")]
    for name in textures:
        shutil.copy(os.path.join(main, "textures", "block", name), os.path.join(create_assets, "textures", "block", name))

    def piece(name, low, high, v, radius=1.5, us=((0, 3), (3, 6))):
        """Two crossed sheets from `low` to `high`, with the texture's rows `v`."""
        (a, b), (c, d) = us
        sheets = [
            {"from": [8, low, 8 - radius], "to": [8, high, 8 + radius],
             "faces": {"west": [a, v[0], b, v[1]], "east": [b, v[0], a, v[1]]}},
            {"from": [8 - radius, low, 8], "to": [8 + radius, high, 8],
             "faces": {"south": [c, v[0], d, v[1]], "north": [d, v[0], c, v[1]]}},
        ]
        for sheet in sheets:
            sheet["shade"] = False
            sheet["faces"] = {side: {"uv": uv, "texture": "#chain"} for side, uv in sheet["faces"].items()}
        texture = "minecraft:block/iron_chain"
        model = {"ambientocclusion": False, "render_type": "minecraft:cutout",
                 "textures": {"chain": texture, "particle": texture}, "elements": sheets}
        with open(os.path.join(folder, f"{name}.json"), "w") as f:
            json.dump(model, f)

    for k in range(1, 17):
        piece(f"chain_bottom_{k}", 0, k, (16 - k, 16))
        piece(f"chain_top_{k}", 16 - k, 16, (0, k))
    piece("chain_far", 0, 16, (0, 1), 1, ((3, 4), (3, 4)))
    return len(files) + len(textures) + 33


def import_frogport(source: str, create_assets: str) -> int:
    """`--frogport <Create source>`: the parts of a Package Frogport, its screen and its sounds."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    copies = [(f"models/block/package_frogport/{n}.json", None) for n in ("body", "head", "head_goggles", "tongue")]
    copies += [(f"textures/block/{n}.png", None) for n in ("port", "port2", "froggles")]
    copies += [(f"sounds/{n}.ogg", None) for n in ("frogport_close", "frogport_catch_1", "frogport_catch_2", "frogport_catch_3")]
    copies.append(("textures/gui/frogport_and_mailbox.png", "textures/gui/sprites/gui/frogport_and_mailbox.png"))
    for name, to in copies:
        target = os.path.join(create_assets, *(to or name).split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(main, *name.split("/")), target)
    return len(copies)


def import_cloths(source: str, create_assets: str) -> int:
    """`--cloths <Create source>`: the corners of a Table Cloth in every look, and the price tags."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    models = os.path.join(main, "models", "block", "table_cloth")
    textures = os.path.join(main, "textures", "block", "table_cloth")
    for name in os.listdir(textures):
        target = os.path.join(create_assets, "textures", "block", "table_cloth", name)
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(textures, name), target)
    looks = sorted(n[:-4] for n in os.listdir(textures) if n.endswith(".png") and n != "price_tag.png")
    count = 0

    def write(name, model):
        nonlocal count
        with open(os.path.join(create_assets, "models", "block", "table_cloth", f"{name}.json"), "w") as f:
            json.dump(model, f)
        count += 1

    def load(name):
        with open(os.path.join(models, f"{name}.json")) as f:
            return json.load(f)

    os.makedirs(os.path.join(create_assets, "models", "block", "table_cloth"), exist_ok=True)
    for corner in ("south_west", "north_west", "north_east", "south_east"):
        model = load(corner)
        for look in looks:
            texture = f"create:block/table_cloth/{look}"
            write(f"{look}_{corner}", model | {
                "render_type": "minecraft:cutout_mipped", "textures": {"0": texture, "particle": texture}})
    for name in ("price_tag_side", "price_tag_top"):
        write(name, load(name) | {"render_type": "minecraft:cutout"})
    return count


def import_gauge(source: str, create_assets: str) -> int:
    """`--gauge <Create source>`: the panels, lights and arrows of a Factory Gauge, and its window."""
    main = os.path.join(source, "src", "main", "resources", "assets", "create")
    folder = os.path.join(main, "models", "block", "factory_gauge")
    textures = ["", "_connections", "_connections_animated", "_dotted_connections", "_packager_mode"]
    copies = [(f"textures/block/factory_panel{n}.png", None) for n in textures]
    copies.append(("textures/block/factory_panel_connections_animated.png.mcmeta", None))
    copies.append(("textures/gui/factory_gauge.png", "textures/gui/sprites/gui/factory_gauge.png"))
    copies.append(("sounds/confirm_2.ogg", None))
    for name, to in copies:
        target = os.path.join(create_assets, *(to or name).split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        shutil.copy(os.path.join(main, *name.split("/")), target)

    def load(name):
        with open(os.path.join(folder, *f"{name}.json".split("/"))) as f:
            return json.load(f)

    def inner(box):
        """A box turned upside down shows its inner faces: the dial below the rim. The game refuses
        such a box, so each face becomes a sheet that looks inwards."""
        (x0, high, z0), (x1, low, z1) = box["from"], box["to"]
        sheets = {
            "north": ([x0, low, z0], [x1, high, z0], "south"),
            "south": ([x0, low, z1], [x1, high, z1], "north"),
            "west": ([x0, low, z0], [x0, high, z1], "east"),
            "east": ([x1, low, z0], [x1, high, z1], "west"),
            "up": ([x0, low, z0], [x1, low, z1], "up"),
        }
        return [{"from": a, "to": b, "faces": {to: box["faces"][side]}} for side, (a, b, to) in sheets.items()]

    count = 0

    def write(name, model):
        nonlocal count
        path = os.path.join(create_assets, "models", "block", "factory_gauge", *f"{name}.json".split("/"))
        os.makedirs(os.path.dirname(path), exist_ok=True)
        elements = []
        for box in model.get("elements", []):
            elements += inner(box) if box["from"][1] > box["to"][1] else [box]
        with open(path, "w") as f:
            json.dump(model | {"render_type": "minecraft:cutout", "elements": elements}, f)
        count += 1

    for name in ("panel", "panel_with_bulb", "bulb_light", "bulb_red", "item"):
        write(name, load(name))
    for name in ("panel_restocker", "panel_restocker_with_bulb"):
        write(name, load(name.replace("_restocker", "")) | {"textures": load(name)["textures"]})
    for side in ("north", "east", "south", "west"):
        for kind in ("arrow", "line", "dotted"):
            model = load(f"connections/{kind}_{side}")
            write(f"connections/{kind}_{side}", model)
            if kind != "dotted":
                moving = "create:block/factory_panel_connections_animated"
                write(f"connections/{kind}_moving_{side}", model | {"textures": {"0": moving, "particle": moving}})
    return len(copies) + count


def import_tunnels(jar_path: str, create_assets: str) -> int:
    """Copies the tunnel and belt casing files, and makes the models Create builds in code:
    cased belts, connected tunnel tops and distribution mode icons."""
    copied = re.compile(
        r"assets/create/(models/block/(belt_tunnel|belt_casing|belt_cover)/\w+\.json"
        r"|models/block/tunnel/\w+/\w+\.json|blockstates/\w+_tunnel\.json"
        r"|textures/block/(tunnel/\w+|belt/\w+_belt_casing|\w+_belt_cover)\.png(\.mcmeta)?)"
    )
    count = 0

    def write(path, body):
        nonlocal count
        target = os.path.join(create_assets, *path.split("/"))
        os.makedirs(os.path.dirname(target), exist_ok=True)
        with open(target, "wb") as f:
            f.write(body if isinstance(body, bytes) else json.dumps(body).encode())
        count += 1

    with zipfile.ZipFile(jar_path) as jar:
        for name in jar.namelist():
            if copied.fullmatch(name):
                write(name.removeprefix("assets/create/"), jar.read(name))
            # `BeltModel` swaps the brass casing sprite for the andesite one.
            casing = re.fullmatch(r"assets/create/models/block/belt_casing/(\w+)\.json", name)
            if casing:
                model = json.loads(jar.read(name))
                model["textures"] = {
                    key: value.replace("belt/brass_belt_casing", "belt/andesite_belt_casing").replace(
                        "block/brass_casing", "block/andesite_casing"
                    )
                    for key, value in model["textures"].items()
                }
                write(f"models/block/belt_casing/andesite/{casing[1]}.json", model)
        icons = decode_png(jar.read("assets/create/textures/gui/icons.png"))

    # `BeltGenerator`, plus the covers `BeltModel` adds.
    angle = {"south": 0, "west": 90, "north": 180, "east": 270}
    parts = [
        {"when": {"casing": "false"}, "apply": {"model": "create:block/belt/particle"}},
    ]
    for facing in angle:
        negative = facing in ("north", "west")
        for slope in ("horizontal", "upward", "downward", "vertical", "sideways"):
            vertical, sideways = slope == "vertical", slope == "sideways"
            flips = vertical and negative or slope == "downward" or sideways and negative
            shape = {"upward": "diagonal", "downward": "diagonal", "vertical": "sideways"}
            x = 90 if vertical else 180 if sideways and negative else 0
            y = angle[facing] + (180 if slope == "upward" else 0) + (90 if vertical else 0)
            for part in ("start", "middle", "end", "pulley"):
                shown = {"start": "end", "end": "start"}.get(part, part) if flips else part
                for casing, folder in (("brass", ""), ("andesite", "andesite/")):
                    model = f"create:block/belt_casing/{folder}{shape.get(slope, slope)}_{shown}"
                    apply = {"model": model}
                    if x:
                        apply["x"] = x
                    if y % 360:
                        apply["y"] = y % 360
                    when = {
                        "casing": "true",
                        "casing_type": casing,
                        "facing": facing,
                        "slope": slope,
                        "part": part,
                    }
                    parts.append({"when": when, "apply": apply})
    for casing in ("andesite", "brass"):
        for axis, facings in (("x", "east|west"), ("z", "north|south")):
            when = {
                "casing": "true",
                "casing_type": casing,
                "covered": "true",
                "slope": "horizontal",
                "facing": facings,
            }
            model = f"create:block/belt_cover/{casing}_belt_cover_{axis}"
            parts.append({"when": when, "apply": {"model": model}})
    write("blockstates/belt.json", {"multipart": parts})

    # `BrassTunnelCTBehaviour`: one quarter of the sheet per set of joined sides.
    for index in range(4):
        u, v = index % 2 * 8, index // 2 * 8
        top = {"uv": [u, v, u + 8, v + 8], "texture": "#top"}
        model = {
            "ambientocclusion": False,
            "textures": {
                "top": "create:block/tunnel/brass_tunnel_top_connected",
                "particle": "create:block/brass_block",
            },
            "elements": [{"from": [0, 16.02, 0], "to": [16, 16.02, 16], "faces": {"up": top}}],
        }
        write(f"models/block/tunnel/brass_tunnel/top_{index}.json", model)

    for index, name in enumerate(TUNNEL_MODES):
        write_mode_icon(write, icons, "tunnel_mode", name, 4 + index, 3)
    return count


def write_air_spawn_values(create_assets: str) -> int:
    """Gives `AirParticle` and `AirFlowParticle` their opacity and size from the moment they
    spawn. The mod can only set them on a particle's first tick, and a frame drawn before
    that would show it as a solid white puff."""
    for name in ("air", "air_flow"):
        path = os.path.join(create_assets, "particles", f"{name}.json")
        with open(path, encoding="utf-8") as f:
            body = json.load(f)
        # Each is a range. The game logs "Invalid particle behaviour" and ignores a bad section.
        # quadSize is 0.1 * (0.5 to 1) * 2, and both classes multiply it by 0.75.
        body["horizon:behaviour"] = {"alpha": [0.25, 0.25], "size": [0.075, 0.15], "animation": "first"}
        with open(path, "w", encoding="utf-8") as f:
            json.dump(body, f, indent=2)
    return 2


def write_fluid_models(assets_root: str) -> None:
    create_assets = os.path.join(assets_root, "create")
    # Stitch custom fluid textures into terrain atlas
    atlas_dst = os.path.join(assets_root, "minecraft", "atlases", "blocks.json")
    os.makedirs(os.path.dirname(atlas_dst), exist_ok=True)
    with open(atlas_dst, "w", encoding="utf-8") as f:
        json.dump(
            {
                "sources": [
                    {"resource": "create:fluid/honey_still", "type": "single"},
                    {"resource": "create:fluid/chocolate_still", "type": "single"},
                    {"resource": "create:fluid/tea_still", "type": "single"},
                    {"resource": "create:fluid/milk_still", "type": "single"},
                    {"resource": "create:fluid/potion_still", "type": "single"},
                    {"resource": "create:block/blaze_burner_flame_scroll", "type": "single"},
                    {"resource": "create:block/blaze_burner_flame_superheated_scroll", "type": "single"},
                ]
            },
            f,
            separators=(",", ":"),
        )

    # Generate animated Basin fluid surface models
    fluid_dir = os.path.join(create_assets, "models", "block", "fluid_surface")
    os.makedirs(fluid_dir, exist_ok=True)
    for fname, ftex, tinted in [
        ("water", "minecraft:block/water_still", True),
        ("lava", "minecraft:block/lava_still", False),
        ("chocolate", "create:fluid/chocolate_still", False),
        ("honey", "create:fluid/honey_still", False),
        ("tea", "create:fluid/tea_still", False),
        ("milk", "create:fluid/milk_still", False),
    ]:
        up_face = {"uv": [2, 2, 14, 14], "texture": "#fluid"}
        side_face = {"uv": [2, 0, 14, 16], "texture": "#fluid"}
        if tinted:
            up_face["tintindex"] = 0
            side_face["tintindex"] = 0
        fmodel = {
            "ambientocclusion": False,
            "textures": {"fluid": ftex},
            "elements": [
                {
                    "from": [2.02, 0.0, 2.02],
                    "to": [13.98, 16.0, 13.98],
                    "shade": False,
                    "faces": {
                        "up": up_face,
                        "down": up_face,
                        "north": side_face,
                        "south": side_face,
                        "east": side_face,
                        "west": side_face,
                    },
                }
            ],
        }
        with open(os.path.join(fluid_dir, f"{fname}.json"), "w", encoding="utf-8") as f:
            json.dump(fmodel, f, separators=(",", ":"))


def generate_item_models(_create_assets):
    """What every item is drawn with on belts, Depots and in slots."""
    sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
    import generate_item_models as models

    return models.generate()


def import_jei(repo_root):
    """JEI's textures and texts (MIT, kept in third_party/jei) where the game looks for them."""
    for part in ("textures", "lang"):
        shutil.copytree(
            os.path.join(repo_root, "third_party", "jei", part),
            os.path.join(repo_root, "assets", "create_jei", part),
            dirs_exist_ok=True,
        )


def import_jei_pages(repo_root, source=None):
    """The textures Create's recipe pages draw, from `source` (an `assets/create` folder)."""
    textures = os.path.join(repo_root, "assets", "create", "textures")
    source = os.path.join(source, "textures") if source else textures
    for name, target in (
        ("gui/jei/widgets.png", "gui/sprites/gui/jei_widgets.png"),
        ("gui/icons.png", "gui/sprites/gui/icons.png"),
        ("gui/sequencer.png", "gui/sprites/gui/sequencer.png"),
        ("gui/threshold_switch.png", "gui/sprites/gui/threshold_switch.png"),
        ("gui/display_link.png", "gui/sprites/gui/display_link.png"),
        ("gui/widgets.png", "gui/sprites/gui/widgets.png"),
        ("gui/advancements.png", "gui/advancements.png"),
        ("fluid/potion_still.png", "fluid/potion_still.png"),
        ("fluid/potion_still.png.mcmeta", "fluid/potion_still.png.mcmeta"),
    ):
        src, dst = os.path.join(source, name), os.path.join(textures, target)
        if os.path.abspath(src) != os.path.abspath(dst) and os.path.isfile(src):
            os.makedirs(os.path.dirname(dst), exist_ok=True)
            shutil.copy2(src, dst)
    write_fluid_models(os.path.join(repo_root, "assets"))


def main():
    repo_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    if "--belt-frames" in sys.argv[1:]:
        # Only needs an `assets/` folder that was already imported, not the JAR.
        n = generate_belt_frames(os.path.join(repo_root, "assets", "create"))
        print(f"Generated {n} belt scroll models in assets/create/models/block/belt_scroll/")
        return
    if "--gantry" in sys.argv[1:]:
        # `--gantry <Create source>`: the cogs of a Gantry Carriage, `AllPartialModels.GANTRY_COGS`
        source = os.path.join(sys.argv[sys.argv.index("--gantry") + 1], "src/main/resources/assets/create")
        name = "models/block/gantry_carriage/wheels.json"
        shutil.copy(os.path.join(source, name), os.path.join(repo_root, "assets", "create", name))
        print("Copied the Gantry Carriage cogs")
        return
    if "--pulley" in sys.argv[1:]:
        print(f"Generated {generate_rope_coils(os.path.join(repo_root, 'assets', 'create'))} rope coil models")
        return
    if "--crafter" in sys.argv[1:]:
        n = generate_crafter_belts(os.path.join(repo_root, "assets", "create"))
        print(f"Generated {n} Mechanical Crafter models")
        return
    if "--vault" in sys.argv[1:]:
        n = generate_vault_models(os.path.join(repo_root, "assets", "create"))
        print(f"Generated {n} Item Vault models")
        return
    if "--tanks" in sys.argv[1:]:
        # `--tanks [Create source]`
        rest = sys.argv[sys.argv.index("--tanks") + 1 :]
        source = os.path.join(rest[0], "src/main/resources/assets/create") if rest else None
        print(f"Generated {generate_tank_models(os.path.join(repo_root, 'assets', 'create'), source)} Fluid Tank models")
        return
    if "--nixies" in sys.argv[1:]:
        n = import_nixies(sys.argv[sys.argv.index("--nixies") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Copied {n} Nixie Tube files")
        return
    if "--pipes" in sys.argv[1:]:
        n = import_pipes(sys.argv[sys.argv.index("--pipes") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} pipe files")
        return
    if "--items" in sys.argv[1:]:
        n = generate_item_models(os.path.join(repo_root, "assets", "create"))
        print(f"Generated {n} extruded item models")
        return
    if "--jei" in sys.argv[1:]:
        # `--jei [Create source]`
        import_jei(repo_root)
        rest = sys.argv[sys.argv.index("--jei") + 1 :]
        import_jei_pages(repo_root, os.path.join(rest[0], "src/main/resources/assets/create") if rest else None)
        print("Copied JEI's textures and texts into assets/create_jei")
        return
    if "--air" in sys.argv[1:]:
        n = write_air_spawn_values(os.path.join(repo_root, "assets", "create"))
        print(f"Wrote spawn values for {n} air particles")
        return
    if "--fluids" in sys.argv[1:]:
        # `--fluids <Create source>`: the fluid models, and textures missing from `assets/`.
        source = os.path.join(sys.argv[sys.argv.index("--fluids") + 1], "src/main/resources/assets/create/textures/fluid")
        target = os.path.join(repo_root, "assets", "create", "textures", "fluid")
        for path in (p for f in ("tea", "milk") for p in glob.glob(os.path.join(source, f + "_still.png*"))):
            if not os.path.exists(os.path.join(target, os.path.basename(path))):
                shutil.copy(path, target)
        write_fluid_models(os.path.join(repo_root, "assets"))
        print("Wrote the fluid models")
        return
    if "--arm" in sys.argv[1:]:
        n = import_arm(sys.argv[sys.argv.index("--arm") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Mechanical Arm files")
        return
    if "--hose" in sys.argv[1:]:
        n = import_hose(sys.argv[sys.argv.index("--hose") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Hose Pulley files")
        return
    if "--windmill" in sys.argv[1:]:
        n = import_windmill(sys.argv[sys.argv.index("--windmill") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Windmill Bearing files")
        return
    if "--steam" in sys.argv[1:]:
        n = import_steam(sys.argv[sys.argv.index("--steam") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Steam Engine files")
        return
    if "--fixtures" in sys.argv[1:]:
        n = import_fixtures(sys.argv[sys.argv.index("--fixtures") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} lever, bell and clock models")
        return
    if "--souls" in sys.argv[1:]:
        n = import_souls(sys.argv[sys.argv.index("--souls") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} soul frames")
        return
    if "--copycats" in sys.argv[1:]:
        n = import_copycats(sys.argv[sys.argv.index("--copycats") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} copycat files")
        return
    if "--connected" in sys.argv[1:]:
        from connected_textures import import_connected

        source = sys.argv[sys.argv.index("--connected") + 1]
        n = import_connected(source, os.path.join(repo_root, "assets", "create"), decode_png, encode_png)
        print(f"Wrote {n} connected texture files")
        return
    if "--doors" in sys.argv[1:]:
        n = import_doors(sys.argv[sys.argv.index("--doors") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} sliding door files")
        return
    if "--tracks" in sys.argv[1:]:
        n = import_tracks(sys.argv[sys.argv.index("--tracks") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} track files")
        return
    if "--stock" in sys.argv[1:]:
        n = import_stock(sys.argv[sys.argv.index("--stock") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} stock network files")
        return
    if "--chains" in sys.argv[1:]:
        n = import_chains(sys.argv[sys.argv.index("--chains") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Chain Conveyor files")
        return
    if "--frogport" in sys.argv[1:]:
        n = import_frogport(sys.argv[sys.argv.index("--frogport") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Frogport files")
        return
    if "--cloths" in sys.argv[1:]:
        n = import_cloths(sys.argv[sys.argv.index("--cloths") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Table Cloth models")
        return
    if "--gauge" in sys.argv[1:]:
        n = import_gauge(sys.argv[sys.argv.index("--gauge") + 1], os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} Factory Gauge files")
        return
    if "--packages" in sys.argv[1:]:
        n = import_packages(sys.argv[sys.argv.index("--packages") + 1], os.path.join(repo_root, "assets", "create"))
        generate_item_models(os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} package files")
        return
    jar_path = find_create_jar(repo_root)
    if "--funnels" in sys.argv[1:]:
        n = import_funnels(jar_path, os.path.join(repo_root, "assets", "create"))
        print(f"Imported {n} missing funnel files")
        return
    if "--tunnels" in sys.argv[1:]:
        n = import_tunnels(jar_path, os.path.join(repo_root, "assets", "create"))
        print(f"Wrote {n} tunnel and belt casing files")
        return
    assets_root = os.path.join(repo_root, "assets")
    create_assets = os.path.join(assets_root, "create")

    print(f"Extracting Create assets from: {jar_path}")
    extracted = 0
    ponder_bytes = None
    with zipfile.ZipFile(jar_path, "r") as zf:
        for info in zf.infolist():
            if info.is_dir():
                continue
            name = info.filename
            if name.startswith("assets/create/"):
                dst = os.path.join(repo_root, *name.split("/"))
                os.makedirs(os.path.dirname(dst), exist_ok=True)
                with zf.open(info) as src, open(dst, "wb") as out:
                    shutil.copyfileobj(src, out)
                extracted += 1
            elif name.startswith("META-INF/jarjar/ponder-") and name.endswith(".jar"):
                ponder_bytes = zf.read(info)
    print(f"  Extracted {extracted} files into assets/create/")
    write_air_spawn_values(create_assets)
    import_jei(repo_root)
    import_jei_pages(repo_root)

    # Extract placement_indicator.png from embedded Ponder JAR
    gui_dir = os.path.join(create_assets, "textures", "gui")
    if ponder_bytes:
        with zipfile.ZipFile(io.BytesIO(ponder_bytes)) as pzf:
            for pname in pzf.namelist():
                if pname.endswith("placement_indicator.png"):
                    data = pzf.read(pname)
                    for sub in [
                        os.path.join(gui_dir, "placement_indicator.png"),
                        os.path.join(gui_dir, "sprites", "placement_indicator.png"),
                        os.path.join(gui_dir, "sprites", "gui", "placement_indicator.png"),
                    ]:
                        os.makedirs(os.path.dirname(sub), exist_ok=True)
                        with open(sub, "wb") as f:
                            f.write(data)
                    print("  Extracted placement_indicator.png from embedded Ponder JAR")
                    break

    # Mirror value_settings.png into Horizon GUI sprite lookup paths
    vs_src = os.path.join(gui_dir, "value_settings.png")
    if os.path.isfile(vs_src):
        for sub in [
            os.path.join(gui_dir, "sprites", "value_settings.png"),
            os.path.join(gui_dir, "sprites", "gui", "value_settings.png"),
        ]:
            os.makedirs(os.path.dirname(sub), exist_ok=True)
            shutil.copy2(vs_src, sub)

    # Generate Horizon 26.3 `assets/create/items/*.json` item definitions
    models_item_dir = os.path.join(create_assets, "models", "item")
    items_def_dir = os.path.join(create_assets, "items")
    os.makedirs(items_def_dir, exist_ok=True)
    item_defs = 0
    if os.path.isdir(models_item_dir):
        for fn in os.listdir(models_item_dir):
            if not fn.endswith(".json"):
                continue
            item_name = fn[:-5]
            dst = os.path.join(items_def_dir, fn)
            with open(dst, "w", encoding="utf-8") as f:
                json.dump(
                    {"model": {"type": "minecraft:model", "model": f"create:item/{item_name}"}},
                    f,
                    indent=2,
                )
            item_defs += 1
    print(f"  Generated {item_defs} Horizon item definitions in assets/create/items/")

    # Generate spruce Water Wheel & Large Water Wheel variants
    spruce_variants = {
        "water_wheel/wheel_material_spruce.json": {
            "parent": "create:block/water_wheel/wheel",
            "textures": {
                "log": "minecraft:block/spruce_log",
                "log_top": "minecraft:block/spruce_log_top",
                "planks": "minecraft:block/spruce_planks",
            },
        },
        "large_water_wheel/block_material_spruce.json": {
            "parent": "create:block/large_water_wheel/block",
            "textures": {
                "log": "minecraft:block/spruce_log",
                "log_top": "minecraft:block/spruce_log_top",
                "planks": "minecraft:block/spruce_planks",
            },
        },
        "large_water_wheel/block_extension_material_spruce.json": {
            "parent": "create:block/large_water_wheel/block_extension",
            "textures": {
                "log": "minecraft:block/spruce_log",
                "log_top": "minecraft:block/spruce_log_top",
                "planks": "minecraft:block/spruce_planks",
            },
        },
    }
    for rel, body in spruce_variants.items():
        dst = os.path.join(create_assets, "models", "block", *rel.split("/"))
        os.makedirs(os.path.dirname(dst), exist_ok=True)
        with open(dst, "w", encoding="utf-8") as f:
            json.dump(body, f, separators=(",", ":"))

    write_fluid_models(assets_root)

    print(f"  Generated {generate_item_models(create_assets)} item models + the fluid surface models")
    print(f"  Generated {generate_belt_frames(create_assets)} belt scroll models")
    print(f"  Generated {generate_rope_coils(create_assets)} rope coil models")
    print(f"  Generated {generate_crafter_belts(create_assets)} Mechanical Crafter models")
    print(f"  Generated {generate_vault_models(create_assets)} Item Vault models")
    print(f"  Generated {generate_tank_models(create_assets)} Fluid Tank models")
    print(f"  Wrote {import_tunnels(jar_path, create_assets)} tunnel and belt casing files")
    print("Done! You can now build with `horizon-launcher native-build . ...`")


if __name__ == "__main__":
    main()
