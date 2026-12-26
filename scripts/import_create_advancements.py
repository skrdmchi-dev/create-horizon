#!/usr/bin/env python3
"""
Bring Create 6.0.10's advancements to Horizon 26.3.

Reads Create's MIT-licensed source tree. An advancement whose icon or items don't exist here yet is
left out, and those behind it hang on the one before it: run this again once they do.

Usage:
    python scripts/import_create_advancements.py [path/to/Create-mc1.21.1-dev]
"""

import glob
import json
import os
import sys

ROOT = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
OUT = os.path.join(ROOT, "data", "create", "advancement")


def load(path):
    with open(path, encoding="utf8") as f:
        return json.load(f)


def main():
    tree = sys.argv[1] if len(sys.argv) > 1 else os.path.join(os.path.dirname(ROOT), "Create-mc1.21.1-dev")
    data = os.path.join(ROOT, "data", "create")
    names = lambda *folder: {os.path.basename(p)[:-5] for p in glob.glob(os.path.join(data, *folder, "*.json"))}
    items = names("horizon", "item") | names("horizon", "block")
    tags = names("tags", "item")

    def exists(item):
        if item.startswith("#create:"):
            return item[8:] in tags
        return not item.startswith("create:") or item[7:] in items

    def complete(advancement):
        wanted = [advancement["display"]["icon"]["id"]]
        for criterion in advancement["criteria"].values():
            wanted += [i["items"] for i in criterion.get("conditions", {}).get("items", [])]
        return all(map(exists, wanted))

    source = os.path.join(tree, "src", "generated", "resources", "data", "create", "advancement")
    found = {"create:" + os.path.basename(p)[:-5]: load(p) for p in glob.glob(os.path.join(source, "*.json"))}
    left_out = {name for name, a in found.items() if not complete(a)}
    os.makedirs(OUT, exist_ok=True)
    for name, advancement in found.items():
        if name in left_out:
            continue
        while advancement.get("parent") in left_out:
            advancement["parent"] = found[advancement["parent"]]["parent"]
        display = advancement["display"]
        if "background" in display:
            display["background"] = display["background"].replace("textures/", "").removesuffix(".png")
        with open(os.path.join(OUT, name[7:] + ".json"), "w", encoding="utf8", newline="\n") as f:
            json.dump(advancement, f, indent=2)
            f.write("\n")
    print(f"{len(found) - len(left_out)} advancements, left out: {', '.join(sorted(left_out)) or 'none'}")


if __name__ == "__main__":
    main()
