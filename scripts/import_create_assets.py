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


def read_png_alpha(path: str):
    data = open(path, "rb").read()
    if data[:8] != b"\x89PNG\r\n\x1a\n":
        return None
    i = 8
    w = h = bit = ctype = 0
    idat = bytearray()
    trns = None
    while i < len(data):
        ln = struct.unpack(">I", data[i : i + 4])[0]
        tag = data[i + 4 : i + 8]
        chunk = data[i + 8 : i + 8 + ln]
        i += 12 + ln
        if tag == b"IHDR":
            w, h, bit, ctype, _, _, _ = struct.unpack(">IIBBBBB", chunk)
        elif tag == b"tRNS":
            trns = chunk
        elif tag == b"IDAT":
            idat.extend(chunk)
        elif tag == b"IEND":
            break
    raw = zlib.decompress(bytes(idat))
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]
    bpp = max(1, (channels * bit + 7) // 8)
    stride = (w * channels * bit + 7) // 8
    rows = []
    pos = 0
    prev = bytearray(stride)
    for _ in range(h):
        flt = raw[pos]
        pos += 1
        cur = bytearray(raw[pos : pos + stride])
        pos += stride
        for x in range(stride):
            a = cur[x - bpp] if x >= bpp else 0
            b = prev[x]
            c = prev[x - bpp] if x >= bpp else 0
            if flt == 1:
                cur[x] = (cur[x] + a) & 0xFF
            elif flt == 2:
                cur[x] = (cur[x] + b) & 0xFF
            elif flt == 3:
                cur[x] = (cur[x] + ((a + b) >> 1)) & 0xFF
            elif flt == 4:
                p = a + b - c
                pa, pb, pc = abs(p - a), abs(p - b), abs(p - c)
                pr = a if (pa <= pb and pa <= pc) else (b if pb <= pc else c)
                cur[x] = (cur[x] + pr) & 0xFF
        rows.append(cur)
        prev = cur
    frame_h = min(h, w)
    out = [[False] * 16 for _ in range(16)]
    for oy in range(16):
        sy = min(frame_h - 1, int(oy * frame_h / 16))
        row = rows[sy]
        for ox in range(16):
            sx = min(w - 1, int(ox * w / 16))
            if ctype == 6 and bit == 8:
                a = row[sx * 4 + 3]
            elif ctype == 4 and bit == 8:
                a = row[sx * 2 + 1]
            elif ctype == 3:
                if bit == 8:
                    idx = row[sx]
                elif bit == 4:
                    idx = (row[sx >> 1] >> (4 if (sx & 1) == 0 else 0)) & 0xF
                elif bit == 2:
                    idx = (row[sx >> 2] >> (6 - 2 * (sx & 3))) & 0x3
                else:
                    idx = (row[sx >> 3] >> (7 - (sx & 7))) & 0x1
                a = trns[idx] if (trns and idx < len(trns)) else 255
            else:
                a = 255
            out[oy][ox] = a >= 128
    return out


def build_extruded_item_model(tex_id: str, png_path):
    elements = []
    opaque = read_png_alpha(png_path) if png_path else None
    if opaque:
        for y in range(16):
            x = 0
            while x < 16:
                if not opaque[y][x]:
                    x += 1
                    continue
                x0 = x
                while x < 16 and opaque[y][x]:
                    x += 1
                x1 = x
                elements.append(
                    {
                        "from": [x0, 7.5, y],
                        "to": [x1, 8.5, y + 1],
                        "shade": False,
                        "faces": {
                            "up": {"uv": [x0, y, x1, y + 1], "texture": "#layer0"},
                            "down": {"uv": [x0, y + 1, x1, y], "texture": "#layer0"},
                        },
                    }
                )
        for y in range(16):
            x = 0
            while x < 16:
                if not (opaque[y][x] and (y == 0 or not opaque[y - 1][x])):
                    x += 1
                    continue
                x0 = x
                while x < 16 and opaque[y][x] and (y == 0 or not opaque[y - 1][x]):
                    x += 1
                elements.append(
                    {
                        "from": [x0, 7.5, y],
                        "to": [x, 8.5, y],
                        "faces": {"north": {"uv": [x0, y, x, y + 1], "texture": "#layer0"}},
                    }
                )
            x = 0
            while x < 16:
                if not (opaque[y][x] and (y == 15 or not opaque[y + 1][x])):
                    x += 1
                    continue
                x0 = x
                while x < 16 and opaque[y][x] and (y == 15 or not opaque[y + 1][x]):
                    x += 1
                elements.append(
                    {
                        "from": [x0, 7.5, y + 1],
                        "to": [x, 8.5, y + 1],
                        "faces": {"south": {"uv": [x0, y, x, y + 1], "texture": "#layer0"}},
                    }
                )
        for x in range(16):
            y = 0
            while y < 16:
                if not (opaque[y][x] and (x == 0 or not opaque[y][x - 1])):
                    y += 1
                    continue
                y0 = y
                while y < 16 and opaque[y][x] and (x == 0 or not opaque[y][x - 1]):
                    y += 1
                elements.append(
                    {
                        "from": [x, 7.5, y0],
                        "to": [x, 8.5, y],
                        "faces": {"west": {"uv": [x, y0, x + 1, y], "texture": "#layer0"}},
                    }
                )
            y = 0
            while y < 16:
                if not (opaque[y][x] and (x == 15 or not opaque[y][x + 1])):
                    y += 1
                    continue
                y0 = y
                while y < 16 and opaque[y][x] and (x == 15 or not opaque[y][x + 1]):
                    y += 1
                elements.append(
                    {
                        "from": [x + 1, 7.5, y0],
                        "to": [x + 1, 8.5, y],
                        "faces": {"east": {"uv": [x, y0, x + 1, y], "texture": "#layer0"}},
                    }
                )
    else:
        elements.append(
            {
                "from": [2, 7.5, 2],
                "to": [14, 8.5, 14],
                "shade": False,
                "faces": {
                    "up": {"uv": [0, 0, 16, 16], "texture": "#layer0"},
                    "down": {"uv": [0, 16, 16, 0], "texture": "#layer0"},
                },
            }
        )
    return {"ambientocclusion": False, "textures": {"layer0": tex_id}, "elements": elements}


def find_vanilla_item_dirs():
    dirs = []
    appdata = os.environ.get("APPDATA")
    if appdata:
        dirs.extend(
            glob.glob(
                os.path.join(
                    appdata,
                    "horizon",
                    ".horizon-cache",
                    "resourcepacks",
                    "*",
                    "assets",
                    "minecraft",
                    "textures",
                    "item",
                )
            )
        )
    home = os.path.expanduser("~")
    for base in [
        os.path.join(home, ".local", "share", "horizon"),
        os.path.join(home, "Library", "Application Support", "horizon"),
    ]:
        dirs.extend(
            glob.glob(
                os.path.join(
                    base,
                    ".horizon-cache",
                    "resourcepacks",
                    "*",
                    "assets",
                    "minecraft",
                    "textures",
                    "item",
                )
            )
        )
    return dirs


# Create scrolls belts by sliding the UVs through `belt_scroll.png` (AllSpriteShifts.BELT*,
# BeltVisual). Horizon model instances have no UV offset, so each step is its own model.
# Keep in sync with `BELT_SCROLL_FRAMES` in src/render.rs.
BELT_SCROLL_FRAMES = 128
BELT_FLAT_PARTS = ["start", "middle", "end", "start_bottom", "middle_bottom", "end_bottom"]
BELT_DIAGONAL_PARTS = ["diagonal_start", "diagonal_middle", "diagonal_end"]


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
    """Decodes an 8-bit RGBA or palette PNG into rows of (r, g, b, a)."""
    i, idat, palette, alpha = 8, bytearray(), b"", b""
    width = height = kind = 0
    while i < len(data):
        size, tag = struct.unpack(">I4s", data[i : i + 8])
        chunk = data[i + 8 : i + 8 + size]
        i += 12 + size
        if tag == b"IHDR":
            width, height, bits, kind = struct.unpack(">IIBB", chunk[:10])
            if bits != 8 or kind not in (3, 6):
                raise ValueError("Only 8-bit RGBA and palette PNGs are supported")
        elif tag == b"PLTE":
            palette = chunk
        elif tag == b"tRNS":
            alpha = chunk
        elif tag == b"IDAT":
            idat += chunk
    raw = zlib.decompress(bytes(idat))
    step = 4 if kind == 6 else 1
    stride = width * step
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
        else:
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

    # The world icon is tinted 0x592424, the screen's cursor icon (0.265625, 0.125, 0).
    for index, name in enumerate(TUNNEL_MODES):
        x = (4 + index) * 16
        icon = [row[x : x + 16] for row in icons[3 * 16 : 4 * 16]]

        def tinted(tint):
            return encode_png(
                [[(*(c * t // 255 for c, t in zip(p, tint)), p[3]) for p in row] for row in icon]
            )

        write(f"textures/block/tunnel_mode/{name}.png", tinted((0x59, 0x24, 0x24)))
        write(f"textures/gui/sprites/tunnel_mode/{name}.png", tinted((68, 32, 0)))
        face = {"uv": [0, 0, 16, 16], "texture": "#icon"}
        texture = f"create:block/tunnel_mode/{name}"
        model = {
            "ambientocclusion": False,
            "textures": {"icon": texture, "particle": texture},
            "elements": [
                {"from": [0, 0, 0], "to": [16, 16, 0], "shade": False, "faces": {"north": face}}
            ],
        }
        write(f"models/block/tunnel_mode/{name}.json", model)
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
def generate_item_models(create_assets):
    """Zero-seam 3D extruded models for items on Basins and Depots and in Deployers."""
    create_item_tex = os.path.join(create_assets, "textures", "item")
    mc_item_dirs = find_vanilla_item_dirs()
    out_items = os.path.join(create_assets, "models", "block", "item_3d")
    os.makedirs(out_items, exist_ok=True)
    items = [
        ("copper_ingot", "minecraft:item/copper_ingot"),
        ("iron_ingot", "minecraft:item/iron_ingot"),
        ("gold_ingot", "minecraft:item/gold_ingot"),
        ("iron_nugget", "minecraft:item/iron_nugget"),
        ("raw_copper", "minecraft:item/raw_copper"),
        ("raw_iron", "minecraft:item/raw_iron"),
        ("raw_gold", "minecraft:item/raw_gold"),
        ("wheat", "minecraft:item/wheat"),
        ("sugar_cane", "minecraft:item/sugar_cane"),
        ("paper", "minecraft:item/paper"),
        ("zinc_ingot", "create:item/zinc_ingot"),
        ("zinc_nugget", "create:item/zinc_nugget"),
        ("raw_zinc", "create:item/raw_zinc"),
        ("brass_ingot", "create:item/brass_ingot"),
        ("iron_sheet", "create:item/iron_sheet"),
        ("golden_sheet", "create:item/golden_sheet"),
        ("copper_sheet", "create:item/copper_sheet"),
        ("brass_sheet", "create:item/brass_sheet"),
        ("andesite_alloy", "create:item/andesite_alloy"),
        ("wheat_flour", "create:item/wheat_flour"),
        ("dough", "create:item/dough"),
        ("crushed_raw_copper", "create:item/crushed_raw_copper"),
        ("crushed_raw_zinc", "create:item/crushed_raw_zinc"),
        ("crushed_raw_iron", "create:item/crushed_raw_iron"),
        ("crushed_raw_gold", "create:item/crushed_raw_gold"),
    ]
    # What a Deployer is likely to hold.
    for name in (
        "honeycomb", "string", "stick", "shears", "flint_and_steel",
        "bone_meal", "bucket", "water_bucket", "lava_bucket", "wheat_seeds",
        "apple", "bread", "cooked_beef", "iron_sword", "iron_pickaxe",
        "iron_axe", "iron_shovel", "iron_hoe", "diamond_sword", "diamond_pickaxe",
        "diamond_axe", "diamond_shovel", "netherite_pickaxe", "netherite_sword", "stone_pickaxe",
        "golden_pickaxe", "wooden_pickaxe", "copper_pickaxe",
    ):
        items.append((name, f"minecraft:item/{name}"))
    for name in ("sand_paper", "red_sand_paper", "rose_quartz", "polished_rose_quartz", "sturdy_sheet"):
        items.append((name, f"create:item/{name}"))
    for name, tex_id in items:
        ns, path = tex_id.split(":")
        fname = path.split("/")[-1] + ".png"
        png = None
        if ns == "create":
            cand = os.path.join(create_item_tex, fname)
            if os.path.isfile(cand):
                png = cand
        else:
            for d in mc_item_dirs:
                cand = os.path.join(d, fname)
                if os.path.isfile(cand):
                    png = cand
                    break
        model = build_extruded_item_model(tex_id, png)
        with open(os.path.join(out_items, f"{name}.json"), "w", encoding="utf-8") as f:
            json.dump(model, f, separators=(",", ":"))
    return len(items)


def main():
    repo_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    if "--belt-frames" in sys.argv[1:]:
        # Only needs an `assets/` folder that was already imported, not the JAR.
        n = generate_belt_frames(os.path.join(repo_root, "assets", "create"))
        print(f"Generated {n} belt scroll models in assets/create/models/block/belt_scroll/")
        return
    if "--items" in sys.argv[1:]:
        n = generate_item_models(os.path.join(repo_root, "assets", "create"))
        print(f"Generated {n} extruded item models")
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

    print(f"  Generated {generate_item_models(create_assets)} 3D extruded item/ore models + the fluid surface models")
    print(f"  Generated {generate_belt_frames(create_assets)} belt scroll models")
    print(f"  Wrote {import_tunnels(jar_path, create_assets)} tunnel and belt casing files")
    print("Done! You can now build with `horizon-launcher native-build . ...`")


if __name__ == "__main__":
    main()
