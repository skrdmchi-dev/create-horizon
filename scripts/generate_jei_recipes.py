"""Writes src/jei/create_recipes.rs: Create's own recipes as the recipe viewer shows them.

    python scripts/generate_jei_recipes.py <Create source> <Horizon's 26.3 resource folder>

One line per recipe, its fields separated by tabs: page, id, ingredients, fluids in, results, fluids
out, heat, extra. Recipes that need items of other mods are left out, as is what comes from the game's
own recipes (blasting, smoking, stonecutting, crafting), which the viewer reads from the game.
"""
import json, sys
from pathlib import Path

repo = Path(__file__).resolve().parent.parent
create, game = Path(sys.argv[1]), Path(sys.argv[2])
made = create / "src/generated/resources/data/create/recipe"
NEOFORGE = {"c:obsidians": "minecraft:obsidian", "c:ender_pearls": "minecraft:ender_pearl", "c:eggs": "#minecraft:eggs", "c:feathers": "minecraft:feather"}
FLUID_TAGS = {"c:milk": "minecraft:milk", "c:honey": "create:honey", "minecraft:water": "minecraft:water", "minecraft:lava": "minecraft:lava"}
known = {"create:" + p.stem for p in (repo / "data/create/horizon").glob("*/*.json")}
groups, lines, left_out = {}, [], []


def load(path):
    return json.loads(path.read_text(encoding="utf8"))


def expand(ingredient, kind="item"):
    """Every item an ingredient takes."""
    if isinstance(ingredient, list):
        return list(dict.fromkeys(i for part in ingredient for i in expand(part)))
    if isinstance(ingredient, dict):
        if ingredient.get("type") == "neoforge:block_tag":
            return expand("#" + ingredient["tag"], "block")
        ingredient = ingredient.get("item") or "#" + ingredient["tag"]
    if not ingredient.startswith("#"):
        ours = ingredient.startswith("minecraft:") or ingredient in known
        return [ingredient] if ours else []
    if ingredient[1:] in NEOFORGE:
        return expand(NEOFORGE[ingredient[1:]])
    if ingredient.startswith("#c:dyes/"):
        return [f"minecraft:{ingredient[8:]}_dye"]
    space, path = ingredient[1:].split(":")
    found = []
    for data in (repo / "data", game / "data", made.parents[1]):
        tag = data / space / "tags" / kind / (path + ".json")
        if tag.exists():
            for value in load(tag)["values"]:
                found += expand(value if isinstance(value, str) else value["id"], kind)
    return list(dict.fromkeys(found))


def items(ingredient):
    found = expand(ingredient)
    if not found:
        raise LookupError(ingredient)
    text = ",".join(found)
    return text if len(found) < 3 else groups.setdefault(text, f"@{len(groups)}")


def fluid(part):
    name = part.get("fluid") or part.get("id")
    if part.get("type") == "neoforge:components":
        name = "potion:" + part["components"]["minecraft:potion_contents"]["potion"]
    return f"{name or FLUID_TAGS[part['tag']]}*{part['amount']}"


def result(part, chance=None):
    if not part["id"].startswith("minecraft:") and part["id"] not in known:
        raise LookupError(part["id"])
    if "components" in part:
        raise LookupError("components")
    return f"{part['id']}*{part.get('count', 1)}*{part.get('chance', 1) if chance is None else chance}"


def add(page, name, ins, fluids="", outs="", fluids_out="", heat="", extra=""):
    lines.append("\t".join((page, name, ins, fluids, outs, fluids_out, heat, extra)))


def fields(r):
    parts = r["ingredients"]
    return (
        [items(i) for i in parts if not (isinstance(i, dict) and "amount" in i)],
        [fluid(i) for i in parts if isinstance(i, dict) and "amount" in i],
        [result(o) for o in r["results"] if "amount" not in o],
        [fluid(o) for o in r["results"] if "amount" in o],
    )


def recipes(kind):
    for path in sorted((made / kind).rglob("*.json")):
        r = load(path)
        if "neoforge:conditions" in r:  # needs another mod
            continue
        name = "create:" + path.relative_to(made).with_suffix("").as_posix()
        try:
            yield name, r, *(fields(r) if "ingredients" in r else ([],) * 4)
        except LookupError as missing:
            left_out.append(f"{name}: {missing}")


def simple(page, kind):
    for name, r, ins, fins, outs, fouts in recipes(kind):
        heat = r.get("heat_requirement", "none").replace("none", "")
        add(page, name, ";".join(ins), ";".join(fins), ";".join(outs), ";".join(fouts), heat, "keep" if r.get("keep_held_item") else "")


def automated(name):
    return not name.endswith("_manual_only")


simple("milling", "milling")
simple("crushing", "crushing")
for page, kind in ("pressing", "pressing"), ("fan_washing", "splashing"), ("fan_haunting", "haunting"), ("mixing", "mixing"), \
        ("packing", "compacting"), ("sawing", "cutting"), ("sandpaper_polishing", "sandpaper_polishing"), ("item_application", "item_application"):
    simple(page, kind)
simple("deploying", "deploying")
# `DeployerApplicationRecipe.convert` and `ManualApplicationRecipe.asDeploying`
for name, r, ins, _, outs, _ in recipes("sandpaper_polishing"):
    add("deploying", name + "_using_deployer", ins[0] + ";" + items({"tag": "create:sandpaper"}), "", ";".join(outs))
for name, r, ins, _, outs, _ in recipes("item_application"):
    add("deploying", name + "_using_deployer", ";".join(ins), "", ";".join(outs), extra="keep" if r.get("keep_held_item") else "")
lines[:] = [line for line in lines if not (line.startswith("deploying\t") and not automated(line.split("\t")[1].removesuffix("_using_deployer")))]
simple("spout_filling", "filling")
simple("draining", "emptying")

for name, r, *_ in recipes("mechanical_crafting"):
    try:
        cells = [items(r["key"][c]) if c != " " else "" for row in r["pattern"] for c in row]
        add("mechanical_crafting", name, ";".join(cells), outs=result(r["result"]), extra=str(len(r["pattern"][0])))
    except LookupError as missing:
        left_out.append(f"{name}: {missing}")

for name, r, *_ in recipes("sequenced_assembly"):
    try:
        ins, fluids, steps = [items(r["ingredient"])], [], ""
        for step in r["sequence"]:
            kind = step["type"].removeprefix("create:")
            if kind == "deploying":
                ins.append(items(step["ingredients"][1]))
                steps += "D" if step.get("keep_held_item") else "d"
            elif kind == "filling":
                fluids.append(fluid(step["ingredients"][1]))
                steps += "f"
            else:
                steps += {"pressing": "p", "cutting": "c"}[kind]
        pool = r["results"]
        total = sum(o.get("chance", 1) for o in pool)
        add("sequenced_assembly", name, ";".join(ins), ";".join(fluids), result(pool[0], pool[0].get("chance", 1) / total),
            extra=f"{r.get("loops", 1)},{steps}")
    except LookupError as missing:
        left_out.append(f"{name}: {missing}")

text = "".join(f"{tag}\t{group}\n" for group, tag in groups.items()) + "\n".join(lines) + "\n"
(repo / "src/jei/create_recipes.rs").write_text(
    "//! Written by `scripts/generate_jei_recipes.py`.\n\n"
    "/// Create's own recipes, one per line, tabs between: page, id, ingredients, fluids, results,\n"
    "/// fluid results, heat, extra. `@N` lines are lists of items that several recipes name.\n"
    f'pub const TABLE: &str = r#"{text}"#;\n', encoding="utf8", newline="\n")
print(len(lines), "recipes,", len(text), "bytes; left out:", *left_out, sep="\n  ")
