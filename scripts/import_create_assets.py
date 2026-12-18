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


def main():
    repo_root = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
    jar_path = find_create_jar(repo_root)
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

    # Stitch custom fluid textures into terrain atlas
    atlas_dst = os.path.join(assets_root, "minecraft", "atlases", "blocks.json")
    os.makedirs(os.path.dirname(atlas_dst), exist_ok=True)
    with open(atlas_dst, "w", encoding="utf-8") as f:
        json.dump(
            {
                "sources": [
                    {"resource": "create:fluid/honey_still", "type": "single"},
                    {"resource": "create:fluid/chocolate_still", "type": "single"},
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

    # Generate zero-seam 3D extruded Basin/Depot item & ore models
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
    print(f"  Generated {len(items)} 3D extruded item/ore models + 4 fluid surface models")
    print("Done! You can now build with `horizon-launcher native-build . ...`")


if __name__ == "__main__":
    main()
