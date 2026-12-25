"""Gives every vanilla and Create item the model it is drawn with on belts, Depots and in slots.

The world drawing API only takes models with elements or an OBJ file, so this writes, from the
item definitions of the installed game and of Create:
  * flat items (`builtin/generated`): the extruded sprite, as `ItemModelGenerator` builds it;
  * special items (chests, banners, heads, shields...): an OBJ of the entity model;
  * beds: head and foot in one model;
  * see-through blocks: a copy that is drawn solid, since see-through models are refused;
  * `src/item_models.rs`: item id -> model, tint, displays and whether it stands upright.
Models go to `assets/create/models/item_3d/`, which is never committed.

Run: python scripts/generate_item_models.py   (the importer runs it too)
"""
import glob
import json
import math
import os
import shutil
import struct
import sys
import zlib

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
CREATE = os.path.join(ROOT, "assets", "create")
# Items differ between versions: change this with the version the mod is built for.
GAME = "nightly-2026-12-20-c666da0"
IDENTITY = [[float(r == c) for c in range(4)] for r in range(4)]
# `DyeColor.getTextureDiffuseColor`
DYES = {
    "white": 0xF9FFFE, "orange": 0xF9801D, "magenta": 0xC74EBD, "light_blue": 0x3AB3DA,
    "yellow": 0xFED83D, "lime": 0x80C71F, "pink": 0xF38BAA, "gray": 0x474F52,
    "light_gray": 0x9D9D97, "cyan": 0x169C9C, "purple": 0x8932B8, "blue": 0x3C44AA,
    "brown": 0x835432, "green": 0x5E7C16, "red": 0xB02E26, "black": 0x1D1D21,
}
SKULLS = {
    "skeleton": ("skeleton_skull", "skeleton/skeleton"),
    "wither_skeleton": ("wither_skeleton_skull", "skeleton/wither_skeleton"),
    "zombie": ("zombie_head", "zombie/zombie"),
    "creeper": ("creeper_head", "creeper/creeper"),
    "dragon": ("dragon_skull", "enderdragon/dragon"),
    "piglin": ("piglin_head", "piglin/piglin"),
    "player": ("player_head", "player/wide/steve"),
}
# `FluidHandler.ITEM` in NeoForge: every bucket of a fluid, and the empty one.
FLUID_ITEMS = {"minecraft:bucket", "minecraft:water_bucket", "minecraft:lava_bucket", "minecraft:milk_bucket",
               "create:honey_bucket", "create:chocolate_bucket"}


def find_game():
    """The unpacked resources of the game this mod is built for (`.../horizon-client/26.x`)."""
    versions = os.path.join(os.environ.get("APPDATA", ""), "horizon-launcher", "versions")
    found = glob.glob(os.path.join(versions, GAME, ".local", "horizon-client", "*", "entity-models.json"))
    if len(found) != 1:
        raise SystemExit(f"the resources of {GAME} are not installed ({len(found)} found in {versions})")
    return os.path.dirname(found[0])


def read_png(path):
    """(width, height, rows of RGBA tuples)."""
    with open(path, "rb") as f:
        data = f.read()
    pos, idat, plte, trns = 8, bytearray(), b"", b""
    while pos < len(data):
        size, tag = struct.unpack(">I4s", data[pos : pos + 8])
        chunk = data[pos + 8 : pos + 8 + size]
        pos += size + 12
        if tag == b"IHDR":
            w, h, bit, ctype = struct.unpack(">IIBB", chunk[:10])
        elif tag == b"PLTE":
            plte = chunk
        elif tag == b"tRNS":
            trns = chunk
        elif tag == b"IDAT":
            idat += chunk
    raw = zlib.decompress(bytes(idat))
    channels = {0: 1, 2: 3, 3: 1, 4: 2, 6: 4}[ctype]
    bpp, stride = max(1, channels * bit // 8), (w * channels * bit + 7) // 8
    prev, rows, pos = bytearray(stride), [], 0
    for _ in range(h):
        kind, cur = raw[pos], bytearray(raw[pos + 1 : pos + 1 + stride])
        pos += 1 + stride
        if kind:
            for x in range(stride):
                a = cur[x - bpp] if x >= bpp else 0
                b = prev[x]
                c = prev[x - bpp] if x >= bpp else 0
                if kind == 1:
                    p = a
                elif kind == 2:
                    p = b
                elif kind == 3:
                    p = (a + b) >> 1
                else:
                    e = a + b - c
                    pa, pb, pc = abs(e - a), abs(e - b), abs(e - c)
                    p = a if pa <= pb and pa <= pc else b if pb <= pc else c
                cur[x] = (cur[x] + p) & 255
        prev = cur
        row = []
        for x in range(w):
            if bit < 8:
                per = 8 // bit
                v = [(cur[x // per] >> (8 - bit * (x % per + 1))) & ((1 << bit) - 1)]
            else:
                step = bit // 8
                v = [cur[(x * channels + i) * step] for i in range(channels)]
            if ctype == 3:
                i = v[0]
                row.append((*plte[i * 3 : i * 3 + 3], trns[i] if i < len(trns) else 255))
            elif ctype in (0, 4):
                g = v[0] * 255 // ((1 << bit) - 1) if bit < 8 else v[0]
                alpha = v[1] if ctype == 4 else 255
                if ctype == 0 and len(trns) == 2 and v[0] == struct.unpack(">H", trns)[0]:
                    alpha = 0
                row.append((g, g, g, alpha))
            else:
                row.append((*v[:3], v[3] if ctype == 6 else 255))
        rows.append(row)
    return w, h, rows


def write_png(path, rows):
    raw = b"".join(b"\0" + bytes(v for px in row for v in px) for row in rows)
    chunk = lambda t, d: struct.pack(">I", len(d)) + t + d + struct.pack(">I", zlib.crc32(t + d))
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", len(rows[0]), len(rows), 8, 6, 0, 0, 0))
                + chunk(b"IDAT", zlib.compress(raw)) + chunk(b"IEND", b""))


def mul(a, b):
    return [[sum(a[r][k] * b[k][c] for k in range(4)) for c in range(4)] for r in range(4)]


def move(x, y, z):
    return [[1, 0, 0, x], [0, 1, 0, y], [0, 0, 1, z], [0, 0, 0, 1]]


def scaled(x, y, z):
    return [[x, 0, 0, 0], [0, y, 0, 0], [0, 0, z, 0], [0, 0, 0, 1]]


def turned(axis, a):
    c, s = math.cos(a), math.sin(a)
    m = [row[:] for row in IDENTITY]
    i, j = {"x": (1, 2), "y": (2, 0), "z": (0, 1)}[axis]
    m[i][i], m[i][j], m[j][i], m[j][j] = c, -s, s, c
    return m


def quaternion(q):
    x, y, z, w = q
    return [
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w), 0],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w), 0],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y), 0],
        [0, 0, 0, 1],
    ]


def transformation(node):
    t = node.get("transformation")
    if not t:
        return IDENTITY
    m = mul(move(*t["translation"]), quaternion(t["left_rotation"]))
    return mul(mul(m, scaled(*t["scale"])), quaternion(t["right_rotation"]))


def ident(name):
    return name if ":" in name else "minecraft:" + name


class Pack:
    def __init__(self, game):
        self.roots = {"minecraft": os.path.join(game, "assets", "minecraft"), "create": CREATE}
        with open(os.path.join(game, "entity-models.json"), encoding="utf-8") as f:
            self.entities = json.load(f)
        self.models, self.images = {}, {}

    def path(self, kind, name, ext):
        ns, path = ident(name).split(":")
        return os.path.join(self.roots[ns], kind, path + ext) if ns in self.roots else None

    def model(self, name):
        """The model with its parents' textures and FIXED display filled in, or None."""
        name = ident(name)
        if name in self.models:
            return self.models[name]
        path = self.path("models", name, ".json")
        if name.endswith("builtin/generated"):
            out = {"textures": {}, "generated": True}
        elif not path or not os.path.isfile(path):
            out = None
        else:
            with open(path, encoding="utf-8-sig") as f:
                own = json.load(f)
            parent = self.model(own["parent"]) if own.get("parent") else {"textures": {}}
            if parent is None:
                out = None
            else:
                out = dict(parent)
                out["textures"] = {**parent["textures"], **own.get("textures", {})}
                for key in ("render_type", "elements"):
                    if own.get(key):
                        out[key] = own[key]
                if own.get("elements") or own.get("loader"):
                    out["generated"] = False
                    out["solid"] = True
                if own.get("loader"):
                    out["loader"] = own["loader"]
                out["display"] = {**parent.get("display", {}), **own.get("display", {})}
        self.models[name] = out
        return out

    def texture(self, model, slot):
        """The sprite a texture slot leads to, and whether it is forced see-through."""
        value, forced = model["textures"].get(slot), False
        for _ in range(20):
            if isinstance(value, dict):
                forced |= bool(value.get("force_translucent"))
                value = value.get("sprite")
            if not isinstance(value, str):
                return None, forced
            if not value.startswith("#"):
                return ident(value), forced
            value = model["textures"].get(value[1:])
        return None, forced

    def image(self, sprite):
        """The first frame of a sprite, or None."""
        if sprite not in self.images:
            path = self.path("textures", sprite, ".png")
            image = None
            if path and os.path.isfile(path):
                w, h, rows = read_png(path)
                if os.path.isfile(path + ".mcmeta"):
                    with open(path + ".mcmeta", encoding="utf-8") as f:
                        anim = json.load(f).get("animation")
                    if anim is not None:
                        h = anim.get("height", min(w, h))
                image = (w, h, rows[:h])
            self.images[sprite] = image
        return self.images[sprite]


def see_through(pack, model):
    """None, or the `render_type` that draws a see-through model solid."""
    if str(model.get("render_type", "")).split(":")[-1] in ("translucent", "tripwire"):
        found = True
    elif model.get("render_type"):
        return None
    else:
        found = False
    holes = False
    slots = {f["texture"].lstrip("#") for e in model.get("elements", []) for f in e.get("faces", {}).values()}
    for slot in slots or model["textures"]:
        sprite, forced = pack.texture(model, slot)
        image = pack.image(sprite) if sprite else None
        alphas = {px[3] for row in image[2] for px in row} if image else set()
        found |= forced or any(0 < a < 255 for a in alphas)
        holes |= 0 in alphas
    return ("minecraft:cutout" if holes else "minecraft:solid") if found else None


def extrude(pack, model, tints):
    """`ItemModelGenerator`: each layer's front and back, and an edge where a texel ends."""
    elements, textures, tinted = [], {}, []
    for layer in range(5):
        slot = f"layer{layer}"
        sprite, _ = pack.texture(model, slot)
        image = pack.image(sprite) if sprite else None
        if image is None:
            if sprite:
                return None
            break
        w, h, rows = image
        textures[slot] = sprite
        solid = [[rows[y][x][3] != 0 for x in range(w)] for y in range(h)]
        sx, sy = 16 / w, 16 / h

        def add(x0, y0, x1, y1, faces, shade=True):
            uv = [x0 * sx, y0 * sy, x1 * sx, y1 * sy]
            box = {"from": [x0 * sx, 16 - y1 * sy, 7.5], "to": [x1 * sx, 16 - y0 * sy, 8.5]}
            face = {"texture": "#" + slot}
            if layer < len(tints) and tint_of({"tints": [tints[layer]]}) != 0xFFFFFFFF:
                face["tintindex"] = layer
            box["faces"] = {
                side: dict(face, uv=[uv[2], uv[1], uv[0], uv[3]] if side == "north" else uv) for side in faces
            }
            if not shade:
                box["shade"] = False
            elements.append(box)

        add(0, 0, w, h, ("south", "north"), False)

        def edge(side, dx, dy):
            open_at = lambda x, y: solid[y][x] and not (
                0 <= x + dx < w and 0 <= y + dy < h and solid[y + dy][x + dx])
            outer, inner = (h, w) if dy else (w, h)
            for o in range(outer):
                run = None
                for i in range(inner + 1):
                    here = i < inner and (open_at(i, o) if dy else open_at(o, i))
                    if here and run is None:
                        run = i
                    elif not here and run is not None:
                        if dy:
                            add(run, o, i, o + 1, (side,))
                        else:
                            add(o, run, o + 1, i, (side,))
                        run = None

        for side, dx, dy in (("up", 0, -1), ("down", 0, 1), ("west", -1, 0), ("east", 1, 0)):
            edge(side, dx, dy)
    if not elements:
        return None
    textures["particle"] = textures["layer0"]
    return {"render_type": "minecraft:cutout", "textures": textures, "elements": elements}


class Obj:
    def __init__(self):
        self.lines, self.textures, self.count = [], [], 0

    def part(self, part, name, matrix, texture, adjust=None):
        p = list(part["pose"])
        if adjust:
            adjust(name, p)
        m = mul(matrix, move(p[0] / 16, p[1] / 16, p[2] / 16))
        for axis, i in (("z", 5), ("y", 4), ("x", 3)):
            m = mul(m, turned(axis, p[i]))
        m = mul(m, scaled(*p[6:9]))
        if texture not in self.textures:
            self.textures.append(texture)
        self.lines.append(f"usemtl m{self.textures.index(texture)}")
        for poly, normal in zip(part["polygons"], part["normals"]):
            points = [[sum(m[r][c] * v[c] / 16 for c in range(3)) + m[r][3] for r in range(3)] for v in poly]
            a, b = ([points[i][k] - points[0][k] for k in range(3)] for i in (1, 2))
            cross = [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
            size = math.sqrt(sum(v * v for v in cross))
            if size < 1e-9:
                continue
            # The scales here keep directions, so turning the normal is enough.
            n = [sum(m[r][c] * normal[c] for c in range(3)) for r in range(3)]
            length = math.sqrt(sum(v * v for v in n))
            order = list(range(4))
            if sum(x * y for x, y in zip(n, cross)) < 0:
                order.reverse()
            for point in points:
                self.lines.append("v " + " ".join(f"{v:.6f}" for v in point))
            for v in poly:
                self.lines.append(f"vt {v[3]:.6f} {1 - v[4]:.6f}")
            self.lines.append("vn " + " ".join(f"{v / length:.5f}" for v in n))
            self.count += 1
            first = (self.count - 1) * 4 + 1
            self.lines.append("f " + " ".join(f"{first + i}/{first + i}/{self.count}" for i in order))
        for child, node in (part["children"] or {}).items():
            self.part(node, child, m, texture, adjust)


def special(pack, kind, matrix, name):
    """`SpecialModelRenderer.submit` of a stack without components, as an OBJ."""
    obj, what = Obj(), kind["type"].split(":")[-1]
    entity = lambda key: pack.entities["minecraft:" + key]
    strip = lambda key: kind[key].split(":")[-1]
    if what == "chest":
        obj.part(entity("chest#main"), "root", matrix, "minecraft:entity/chest/" + strip("texture"))
    elif what == "shulker_box":
        obj.part(entity("shulker_box#main"), "root", matrix, "minecraft:entity/shulker/" + strip("texture"))
    elif what == "conduit":
        obj.part(entity("conduit#shell"), "root", matrix, "minecraft:entity/conduit/base")
    elif what == "shield":
        obj.part(entity("shield#main"), "root", matrix, "minecraft:entity/shield/shield_base_nopattern")
    elif what in ("head", "player_head"):
        skull = kind.get("kind", "player").split(":")[-1]
        model, texture = SKULLS[skull]

        def pose(part, p):
            if skull == "dragon" and part == "jaw":
                p[3] = 0.2
            elif skull == "piglin" and part in ("left_ear", "right_ear"):
                p[5] = 0.7 if part == "right_ear" else -0.7

        obj.part(entity(model + "#main"), "root", matrix, "minecraft:entity/" + texture, pose)
    elif what == "decorated_pot":
        obj.part(entity("decorated_pot_base#main"), "root", matrix, "minecraft:entity/decorated_pot/decorated_pot_base")
        obj.part(entity("decorated_pot_sides#main"), "root", matrix, "minecraft:entity/decorated_pot/decorated_pot_side")
    elif what == "copper_golem_statue":
        def pose(part, p):
            if part == "root":
                p[1], p[5] = 0.0, math.pi

        state = strip("pose")
        key = "copper_golem" + ("" if state == "standing" else "_" + state)
        texture = strip("texture").removeprefix("textures/").removesuffix(".png")
        obj.part(entity(key + "#main"), "root", matrix, "minecraft:" + texture, pose)
    elif what == "banner":
        # The flag is dyed, and an OBJ face takes no tint, so the dye goes into a texture.
        colour = strip("color")
        dye = [DYES[colour] >> s & 255 for s in (16, 8, 0)]
        _, _, rows = pack.image("minecraft:entity/banner/base")
        write_png(os.path.join(CREATE, "textures", "block", "item_3d", f"banner_{colour}.png"),
                  [[(*(px[i] * dye[i] // 255 for i in range(3)), px[3]) for px in row] for row in rows])
        obj.part(entity("standing_banner#main"), "root", matrix, "minecraft:entity/banner/banner_base")

        def pose(part, p):
            if part == "flag":
                p[3] = -0.0025 * math.pi

        obj.part(entity("standing_banner#flag"), "root", matrix, f"create:block/item_3d/banner_{colour}", pose)
    else:
        return None
    base = os.path.join(CREATE, "models", "item_3d", name)
    os.makedirs(os.path.dirname(base), exist_ok=True)
    with open(base + ".mtl", "w", encoding="utf-8", newline="\n") as f:
        f.write("".join(f"newmtl m{i}\nmap_Kd #t{i}\n" for i in range(len(obj.textures))))
    with open(base + ".obj", "w", encoding="utf-8", newline="\n") as f:
        f.write(f"mtllib {os.path.basename(base)}.mtl\n" + "\n".join(obj.lines) + "\n")
    return {
        "loader": "neoforge:obj", "flip_v": True, "render_type": "minecraft:cutout",
        "model": f"create:models/item_3d/{name}.obj",
        "textures": {**{f"t{i}": t for i, t in enumerate(obj.textures)}, "particle": obj.textures[0]},
    }


def joined(pack, layers):
    """A bed's head and foot as one model; each is moved, and turned by 0 or 180 degrees."""
    elements, textures = [], {}
    for i, (name, matrix, _) in enumerate(layers):
        model = pack.model(name)
        half = matrix[0][0] < 0
        shift = [matrix[r][3] * 16 for r in range(3)]
        for slot in model["textures"]:
            textures[f"l{i}_{slot}"] = pack.texture(model, slot)[0]
        for element in model["elements"]:
            e = json.loads(json.dumps(element))
            a, b = e["from"], e["to"]
            if half:
                a[0], b[0], a[2], b[2] = -b[0], -a[0], -b[2], -a[2]
                swap = {"north": "south", "south": "north", "east": "west", "west": "east"}
                e["faces"] = {swap.get(side, side): face for side, face in e["faces"].items()}
                for side in ("up", "down"):
                    if side in e["faces"]:
                        e["faces"][side]["rotation"] = (e["faces"][side].get("rotation", 0) + 180) % 360
            e["from"], e["to"] = ([v + s for v, s in zip(p, shift)] for p in (a, b))
            turn = e.get("rotation")
            if turn:
                origin = turn["origin"]
                if half:
                    origin = [-origin[0], origin[1], -origin[2]]
                    for key in ("x", "z"):
                        if key in turn:
                            turn[key] = -turn[key]
                    if turn.get("axis") in ("x", "z"):
                        turn["angle"] = -turn["angle"]
                turn["origin"] = [v + s for v, s in zip(origin, shift)]
            for face in e["faces"].values():
                face["texture"] = f"#l{i}_" + face["texture"].lstrip("#")
                face.pop("cullface", None)
            elements.append(e)
    # Elements end at 32 texels: a model that reaches further is stored at half its size.
    size = 1
    if any(not -16 <= v <= 32 for e in elements for v in e["from"] + e["to"]):
        size = 2
        for e in elements:
            assert all("uv" in face for face in e["faces"].values())
            for box in (e, e.get("rotation", {})):
                for key in ("from", "to", "origin"):
                    if key in box:
                        box[key] = [8 + (v - 8) / 2 for v in box[key]]
    return {"render_type": "minecraft:cutout", "textures": textures, "elements": elements}, size


def layers_of(node, matrix=IDENTITY):
    """What an item definition shows of a plain stack in a FIXED display."""
    kind, m = node["type"].split(":")[-1], mul(matrix, transformation(node))
    if kind == "model":
        return [(node["model"], m, node)]
    if kind == "special":
        return [(node["base"], m, node)]
    if kind == "composite":
        return [layer for part in node["models"] for layer in layers_of(part, m)]
    if kind == "condition":
        return layers_of(node["on_false"], m)
    if kind == "range_dispatch":
        return layers_of(node.get("fallback") or node["entries"][0]["model"], m)
    if kind == "select":
        if node["property"].split(":")[-1] == "display_context":
            for case in node["cases"]:
                if "fixed" in (case["when"] if isinstance(case["when"], list) else [case["when"]]):
                    return layers_of(case["model"], m)
        return layers_of(node.get("fallback") or node["cases"][0]["model"], m)
    return []


def tint_of(node):
    """The one colour a definition tints its tinted layers with (no item here has two)."""
    for tint in node.get("tints", []):
        kind = tint["type"].split(":")[-1]
        if kind == "grass":
            return 0xFF7CBD6B  # `GrassColor.get(0.5, 1.0)`
        value = tint.get("value", tint.get("default", -1)) & 0xFFFFFFFF
        if value & 0xFFFFFF != 0xFFFFFF and value:
            return value | 0xFF000000
    return 0xFFFFFFFF


def generate(rust_path=os.path.join(ROOT, "src", "item_models.rs")):
    pack = Pack(find_game())
    out_dir = os.path.join(CREATE, "models", "item_3d")
    for old in (out_dir, os.path.join(CREATE, "models", "block", "item_3d"), os.path.join(CREATE, "textures", "block", "item_3d")):
        shutil.rmtree(old, ignore_errors=True)
    upright = set(FLUID_ITEMS)
    with open(os.path.join(ROOT, "data", "create", "tags", "item", "upright_on_belt.json"), encoding="utf-8") as f:
        upright |= {v if isinstance(v, str) else v["id"] for v in json.load(f)["values"]}
    displays, rows, missing, solid_drawn = [], [], [], []
    for ns in ("create", "minecraft"):
        items = os.path.join(pack.roots[ns], "items")
        for file in sorted(os.listdir(items)):
            name = file[:-5]
            if name == "air":
                continue
            with open(os.path.join(items, file), encoding="utf-8-sig") as f:
                layers = layers_of(json.load(f)["model"])
            base = pack.model(layers[0][0]) if layers else None
            written, flat, size = None, False, 1
            if base is None:
                missing.append(f"{ns}:{name}")
                continue
            target = ident(layers[0][0])
            node = layers[0][2]
            if node["type"].endswith("special"):
                written = special(pack, node["model"], layers[0][1], f"{ns}/{name}")
            elif len(layers) > 1:
                written, size = joined(pack, layers)
            elif base.get("generated"):
                written, flat = extrude(pack, base, node.get("tints", [])), True
            elif base.get("solid"):
                render_type = see_through(pack, base)
                if render_type:
                    written = {"parent": target, "render_type": render_type}
                    solid_drawn.append(name)
            if written:
                target = f"create:item_3d/{ns}/{name}"
                path = os.path.join(out_dir, ns, name + ".json")
                os.makedirs(os.path.dirname(path), exist_ok=True)
                with open(path, "w", encoding="utf-8", newline="\n") as f:
                    json.dump(written, f, separators=(",", ":"))
            elif node["type"].endswith("special") or not base.get("solid"):
                missing.append(f"{ns}:{name}")
                continue
            shown = []
            for context in ("fixed", "ground", "thirdperson_righthand"):
                own = base.get("display", {}).get(context, {})
                display = (tuple(own.get("translation", (0, 0, 0))), tuple(own.get("rotation", (0, 0, 0))),
                           tuple(v * size for v in own.get("scale", (1, 1, 1))))
                if display not in displays:
                    displays.append(display)
                shown.append(displays.index(display))
            is_block = os.path.isfile(pack.path("blockstates", f"{ns}:{name}", ".json"))
            flags = [flat, f"{ns}:{name}" in upright, is_block]
            rows.append((f"{ns}:{name}", target, tint_of(node), shown, sum(1 << i for i, on in enumerate(flags) if on)))
    rows.sort()
    number = lambda v: repr(float(v))
    with open(rust_path, "w", encoding="utf-8", newline="\n") as f:
        f.write("//! Generated by `scripts/generate_item_models.py`: what every item is drawn with.\n\n"
                "/// Translation in texels, rotation in degrees and scale: the displays models use.\n"
                "#[rustfmt::skip]\npub const DISPLAYS: &[[[f32; 3]; 3]] = &[\n")
        for display in displays:
            f.write("    [" + ", ".join("[" + ", ".join(map(number, v)) + "]" for v in display) + "],\n")
        f.write("];\n\n/// A sprite, not a 3D model (`!BakedModel.isGui3d`).\npub const FLAT: u8 = 1;\n"
                "/// `BeltHelper.isItemUpright`\npub const UPRIGHT: u8 = 2;\n"
                "/// The item of a block.\npub const BLOCK: u8 = 4;\n\n"
                "/// Item, model, tint, FIXED, GROUND and THIRD_PERSON_RIGHT_HAND in [`DISPLAYS`], flags.\n"
                "#[rustfmt::skip]\npub const ITEMS: &[(&str, &str, u32, [u8; 3], u8)] = &[\n")
        for item, model, tint, shown, flags in rows:
            f.write(f'    ("{item}", "{model}", 0x{tint:08X}, {shown}, {flags}),\n')
        f.write("];\n\n/// Whether an item has one of the flags above.\npub fn is(item: &str, flag: u8) -> bool {\n"
                "    ITEMS.binary_search_by(|i| i.0.cmp(item)).is_ok_and(|i| ITEMS[i].4 & flag != 0)\n}\n")
    print(f"item models: {len(rows)} items, {len(displays)} displays; no model: {missing or 'none'}")
    print(f"  drawn solid though see-through ({len(solid_drawn)}): {' '.join(solid_drawn)}")
    return len(rows)


if __name__ == "__main__":
    sys.exit(0 if generate() else 1)
