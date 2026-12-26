"""Bring data/**/tags up to Create's own lists. Only ever adds.

    python scripts/fill_tags.py [--create ../Create-mc1.21.1-dev]

What this port does not have (yet) goes in as optional, so a missing block never breaks a tag.
"""
import argparse, json, os

KINDS = ("block", "item", "fluid", "entity_type", "enchantment", "damage_type")
HERE = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..")


def name(v):
    return v if isinstance(v, str) else v["id"]


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--create", default=os.path.join(HERE, "..", "Create-mc1.21.1-dev"))
    root = os.path.join(ap.parse_args().create, "src", "generated", "resources", "data")
    ours = {k: {f[:-5] for f in os.listdir(os.path.join(HERE, "data/create/horizon", k))} for k in ("block", "item")}
    ours["item"] |= ours["block"]
    files = added = 0
    for space in ("c", "create", "minecraft"):
        for kind in KINDS:
            for at, _, names in os.walk(os.path.join(root, space, "tags", kind)):
                for f in sorted(names):
                    src = os.path.join(at, f)
                    out = os.path.join(HERE, "data", os.path.relpath(src, root))
                    with open(src, encoding="utf8") as h:
                        theirs = [name(v) for v in json.load(h)["values"]]
                    tag = {"values": []}
                    if os.path.exists(out):
                        with open(out, encoding="utf8") as h:
                            tag = json.load(h)
                    have = {name(v) for v in tag["values"]}
                    new = [v for v in theirs if v not in have]
                    if not new:
                        continue
                    for v in new:
                        sure = v.startswith("create:") and v[7:] in ours.get(kind, ())
                        tag["values"].append(v if sure else {"id": v, "required": False})
                    os.makedirs(os.path.dirname(out), exist_ok=True)
                    with open(out, "w", encoding="utf8", newline="\n") as h:
                        json.dump(tag, h, indent=2)
                        h.write("\n")
                    files, added = files + 1, added + len(new)
    print(f"{added} entries added in {files} tags")


main()
