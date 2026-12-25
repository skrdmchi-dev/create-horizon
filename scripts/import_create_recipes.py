"""Adds Create's crafting-table, stonecutter, furnace and smithing recipes, and the item tags they use.

    python scripts/import_create_recipes.py <Create source>

Files that exist are kept, except that tags get the entries they lack. Every recipe is then
compared with Create's and differences are printed. Horizon has the common `c:` tags of vanilla
items itself; ours only add Create's items to them.
"""
import glob
import json
import os
import sys

RENAMED = {"minecraft:chain": "minecraft:iron_chain"}
STATIONS = {"crafting_shaped", "crafting_shapeless", "stonecutting", "smelting", "blasting", "smoking",
            "campfire_cooking", "smithing_transform"}


def load(path):
    with open(path, encoding="utf-8") as f:
        return json.load(f)


def save(path, value):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        json.dump(value, f, indent=2)
        f.write("\n")


def files(root):
    for path in glob.glob(os.path.join(root, "**", "*.json"), recursive=True):
        yield os.path.relpath(path, root).replace("\\", "/"), path


def ingredient(value):
    """Create's `{"item": ..}` and `{"tag": ..}` as the plain strings of newer versions."""
    if isinstance(value, list):
        return [ingredient(v) for v in value]
    if isinstance(value, dict):
        return "#" + value["tag"] if "tag" in value else RENAMED.get(value["item"], value["item"])
    return value


def converted(recipe):
    out = dict(recipe)
    for key in ("ingredient", "base", "addition", "template", "ingredients"):
        if key in out:
            out[key] = ingredient(out[key])
    if "key" in out:
        out["key"] = {k: ingredient(v) for k, v in out["key"].items()}
    result = out["result"]
    if isinstance(result, dict):
        out["result"] = {**result, "id": RENAMED.get(result["id"], result["id"])}
    return out


def essence(recipe):
    """What decides how a recipe works, without the order of its keys."""
    r = converted(recipe)
    result = r["result"] if isinstance(r["result"], dict) else {"id": r["result"]}
    parts = {k: r[k] for k in ("type", "ingredient", "base", "addition", "template", "key", "pattern",
                               "cookingtime", "experience") if k in r}
    parts["ingredients"] = sorted(map(json.dumps, r.get("ingredients", [])))
    parts["result"] = (result["id"], result.get("count", 1), json.dumps(result.get("components")))
    return json.dumps(parts, sort_keys=True)


def main():
    source = os.path.join(sys.argv[1], "src", "{}", "resources", "data")
    roots = [source.format("main"), source.format("generated")]
    data = os.path.join(os.path.dirname(os.path.dirname(os.path.abspath(__file__))), "data")

    recipes = {}
    for root in roots:
        for name, path in files(os.path.join(root, "create", "recipe")):
            recipe = load(path)
            space, _, kind = recipe.get("type", "").partition(":")
            # Conditions name other mods.
            if space == "minecraft" and kind in STATIONS and "neoforge:conditions" not in recipe:
                recipes[name] = recipe
    ours = {name: load(path) for name, path in files(os.path.join(data, "create", "recipe"))}
    known = {essence(r) for r in ours.values() if r["type"].partition(":")[2] in STATIONS}
    added = 0
    for name, recipe in sorted(recipes.items()):
        if name in ours:
            if essence(ours[name]) != essence(recipe):
                print("differs from Create:", name)
        elif essence(recipe) not in known:
            save(os.path.join(data, "create", "recipe", *name.split("/")), converted(recipe))
            added += 1
    print(f"{len(recipes)} recipes in Create, {added} added")

    tags = {}
    for root in roots:
        for space in ("create", "c"):
            for name, path in files(os.path.join(root, space, "tags", "item")):
                tags.setdefault(f"{space}:{name[:-5]}", []).extend(load(path)["values"])
    used = set()

    def use(value):
        if isinstance(value, str) and value.startswith("#") and value[1:] in tags and value[1:] not in used:
            used.add(value[1:])
            for entry in tags[value[1:]]:
                use(entry)
        elif isinstance(value, dict):
            for v in value.values():
                use(v)
        elif isinstance(value, list):
            for v in value:
                use(v)

    for recipe in recipes.values():
        use(converted(recipe))
    # Create's own tags are also read by its machines.
    for tag in tags:
        if tag.startswith("create:"):
            use("#" + tag)
    # One unknown item, and the game drops the whole tag.
    registered = {"create:" + name[:-5] for kind in ("item", "block")
                  for name, _ in files(os.path.join(data, "create", "horizon", kind))}
    for tag in sorted(used):
        # Optional entries belong to other mods.
        values = [v for v in tags[tag] if isinstance(v, str)]
        unknown = [v for v in values if v.startswith("create:") and v not in registered]
        if unknown:
            print(f"tag {tag}: left out, not in the mod: {', '.join(unknown)}")
        values = [v for v in values if v not in unknown]
        space, _, name = tag.partition(":")
        path = os.path.join(data, space, "tags", "item", *name.split("/")) + ".json"
        old = load(path) if os.path.exists(path) else {"values": []}
        have = {v if isinstance(v, str) else v["id"] for v in old["values"]}
        new = [v for v in dict.fromkeys(values) if v not in have]
        if new:
            old["values"] += new
            save(path, old)
            print(f"tag {tag}: {len(new)} added")


if __name__ == "__main__":
    main()
