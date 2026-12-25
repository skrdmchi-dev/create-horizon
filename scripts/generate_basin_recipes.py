"""Writes src/basin_recipes.rs: what the Mechanical Mixer and Press make, as plain item ids.

    python scripts/generate_basin_recipes.py <Create source> <Horizon's 26.3 resource folder>

Mixing, compacting and pressing come from Create. As in Create, the Mixer also takes shapeless
crafting recipes and the Press those of 4 or 9 of the same ingredient. Recipes that need items of
other mods, or whose result carries components, are left out.
"""
import json, sys
from pathlib import Path

repo = Path(__file__).resolve().parent.parent
create, game = Path(sys.argv[1]), Path(sys.argv[2])
made = create / "src/generated/resources/data/create/recipe"
# NeoForge's own tags that Create's recipes use.
NEOFORGE = {"c:eggs": "#minecraft:eggs", "c:feathers": "minecraft:feather"}
FLUID_TAGS = {"c:milk": "minecraft:milk", "c:honey": "create:honey"}
known = {"create:" + p.stem for p in (repo / "data/create/horizon").glob("*/*.json")}


def load(path):
    return json.loads(path.read_text(encoding="utf8"))


def expand(ingredient, kind="item"):
    """Every item an ingredient takes."""
    if isinstance(ingredient, list):
        return [i for part in ingredient for i in expand(part)]
    if isinstance(ingredient, dict):
        if ingredient.get("type") == "neoforge:block_tag":
            return expand("#" + ingredient["tag"], "block")
        ingredient = ingredient.get("item") or "#" + ingredient["tag"]
    if not ingredient.startswith("#"):
        # Items of other mods, and Create items this port has not registered.
        ours = ingredient.startswith("minecraft:") or ingredient in known
        return [ingredient] if ours else []
    if ingredient[1:] in NEOFORGE:
        return expand(NEOFORGE[ingredient[1:]])
    if ingredient.startswith("#c:dyes/"):
        return [f"minecraft:{ingredient[8:]}_dye"]
    space, path = ingredient[1:].split(":")
    found = []
    # Tags of several packs add up.
    for data in (repo / "data", game / "data", made.parents[1]):
        tag = data / space / "tags" / kind / (path + ".json")
        if tag.exists():
            for value in load(tag)["values"]:
                found += expand(value if isinstance(value, str) else value["id"], kind)
    return list(dict.fromkeys(found))


def is_fluid(part):
    return isinstance(part, dict) and "amount" in part


def processing(kind):
    for path in sorted((made / kind).glob("*.json")):
        r = load(path)
        name = f"create:{kind}/{path.stem}"
        items = [expand(i) for i in r["ingredients"] if not is_fluid(i)]
        fluids = [(i.get("fluid") or FLUID_TAGS[i["tag"]], i["amount"]) for i in r["ingredients"] if is_fluid(i)]
        out = [(o["id"], o.get("count", 1)) for o in r["results"] if "amount" not in o]
        fluid_out = [(o["id"], o["amount"]) for o in r["results"] if "amount" in o]
        assert not any("chance" in o for o in r["results"]), name
        yield name, False, items, fluids, out, fluid_out, r.get("heat_requirement", "none"), r.get("processing_time", 0)


def crafting():
    """`(name, shapeless, ingredients, result)`"""
    for data in (game / "data", repo / "data"):
        for path in sorted(data.glob("*/recipe/**/*.json")):
            r = load(path)
            # Recipes for when another mod is installed.
            if "neoforge:conditions" in r:
                continue
            if r.get("type") not in ("minecraft:crafting_shaped", "minecraft:crafting_shapeless"):
                continue
            space = path.relative_to(data).parts[0]
            name = space + ":" + path.relative_to(data / space / "recipe").with_suffix("").as_posix()
            # `AllRecipeTypes.CAN_BE_AUTOMATED`
            if name.endswith("_manual_only"):
                continue
            shapeless = r["type"].endswith("shapeless")
            if shapeless:
                parts = [expand(i) for i in r["ingredients"]]
            else:
                parts = [expand(r["key"][c]) if c != " " else None for row in r["pattern"] for c in row]
            result = r["result"]
            if "components" in result:
                print("left out, components:", name)
                continue
            yield name, shapeless, parts, (result["id"], result.get("count", 1))


def compresses(parts):
    return len(parts) in (4, 9) and None not in parts and all(sorted(p) == sorted(parts[0]) for p in parts)


mixing, compacting = list(processing("mixing")), list(processing("compacting"))
for name, shapeless, parts, out in crafting():
    row = (name, True, parts, [], [out], [], "none", 0)
    if compresses(parts):
        compacting.append(row)
    elif shapeless and len(parts) > 1:
        mixing.append(row)

tags, lines = {}, []


def usable(row):
    missing = any(not i for i in row[2] if i is not None) or any(i.startswith("create:") and i not in known for i, _ in row[4])
    if missing:
        print("left out, unknown items:", row[0])
    return not missing


def items_of(ingredient):
    text = "&[" + ", ".join(f'"{i}"' for i in ingredient) + "]"
    return text if len(ingredient) == 1 else tags.setdefault(text, f"ANY_{len(tags)}")


def pairs(list_):
    return "&[" + ", ".join(f'("{i}", {n})' for i, n in list_) + "]"


for title, rows in ("MIXING", mixing), ("COMPACTING", compacting):
    rows = [r for r in rows if usable(r)]
    # `BasinOperatingBlockEntity.getMatchingRecipes`: the most ingredients first.
    rows.sort(key=lambda r: -len(r[2]))
    lines += ["", f"pub const {title}: &[BasinRecipe] = &["]
    for name, craft, items, fluids, out, fluid_out, heat, ticks in rows:
        parts = "&[" + ", ".join(items_of(i) for i in items) + "]"
        heat = {"none": "None", "heated": "Heated", "superheated": "Superheated"}[heat]
        lines += [
            f'    BasinRecipe {{ id: "{name}", crafting: {str(craft).lower()}, items: {parts}, fluids: {pairs(fluids)}, '
            f"results: {pairs(out)}, fluid_results: {pairs(fluid_out)}, heat: HeatRequirement::{heat}, duration: {ticks} }},"
        ]
    lines.append("];")
    print(title, len(rows))

pressing = {}
for path in sorted((made / "pressing").glob("*.json")):
    r = load(path)
    for source in expand(r["ingredients"][0]):
        pressing.setdefault(source, (r["results"][0]["id"], r["results"][0].get("count", 1)))
lines += ["", "/// `(input, output, count)`, sorted by input.", "pub const PRESSING: &[(&str, &str, u32)] = &["]
lines += [f'    ("{i}", "{o}", {n}),' for i, (o, n) in sorted(pressing.items())] + ["];"]
print("PRESSING", len(pressing))

head = [
    "// Generated by scripts/generate_basin_recipes.py. Do not edit.",
    "use crate::basin_hooks::BasinRecipe;",
    "use crate::engine::basin::HeatRequirement;",
    "",
] + [f"const {name}: &[&str] = {text};" for text, name in tags.items()]
(repo / "src/basin_recipes.rs").write_text("\n".join(head + lines) + "\n", encoding="utf8", newline="\n")
