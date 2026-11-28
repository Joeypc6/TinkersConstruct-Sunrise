"""One-off (sunrise#6118, main rollup 241+): world fluids name their liquid blocks as Java does (`<fluid>_fluid`).

- every world fluid gets `"block": "tconstruct:<path>_fluid"`;
- the five that were tank-only because their own name was taken by a block or item (sky and ender slime, seared and
  scorched stone, meat soup) become world fluids, their bucket items generated like the others';
- the island structures get Java's fluid blocks back: the earlier rename (`earth_slime_fluid` -> `earth_slime`,
  `magma_fluid` -> `magma`, sky and ender slime -> water) is undone from the jar's palettes.

Run from the repo root: python tools/apply_6118.py
"""
import gzip
import json
import os
import sys
import zipfile



def _nbt_helpers():
    """nbt_read / nbt_write from make_fork_content.py (which can't be imported outside its generator setup)."""
    import ast
    src = open(os.path.join(os.path.dirname(__file__), "make_fork_content.py"), encoding="utf-8").read()
    tree = ast.parse(src)
    keep = [n for n in tree.body if isinstance(n, ast.FunctionDef) and n.name in ("nbt_read", "nbt_write")]
    scope = {}
    exec(compile(ast.Module(body=keep, type_ignores=[]), "make_fork_content.py", "exec"), scope)
    return scope["nbt_read"], scope["nbt_write"]


nbt_read, nbt_write = _nbt_helpers()

ID = "tconstruct"
JAR = r"Z:\AE2 Converter\TConstruct-1.20.1-3.12.1.231.jar"
FLUIDS = f"data/{ID}/sunrise/fluid"
NEW_WORLD = ["sky_slime", "ender_slime", "seared_stone", "scorched_stone", "meat_soup"]


def write_json(path, value):
    with open(path, "w", encoding="utf-8", newline="\n") as f:
        f.write(json.dumps(value, indent=1))


def fluids():
    n = 0
    for name in sorted(os.listdir(FLUIDS)):
        path = os.path.join(FLUIDS, name)
        fluid = name[:-5]
        decl = json.load(open(path, encoding="utf-8"))
        if fluid in NEW_WORLD and "world" not in decl:
            decl["world"] = {"tick_delay": 5, "bucket": True}
            item = f"data/{ID}/sunrise/item/{fluid}_bucket.json"
            if os.path.exists(item):
                os.remove(item)
        if "world" in decl:
            decl["world"]["block"] = f"{ID}:{fluid}_fluid"
            write_json(path, decl)
            n += 1
    print(f"{n} world fluids name their block")


def palettes(top):
    if "palette" in top:
        yield top["palette"][1][1]
    else:
        for p in top["palettes"][1][1]:
            yield p[1] if isinstance(p, tuple) else p


def islands():
    jar = zipfile.ZipFile(JAR)
    pre = f"data/{ID}/structures/islands/"
    names = [n for n in jar.namelist() if n.startswith(pre) and n.endswith(".nbt")]
    if not names:
        pre = f"data/{ID}/structure/islands/"
        names = [n for n in jar.namelist() if n.startswith(pre) and n.endswith(".nbt")]
    fixed = 0
    for name in names:
        local = f"data/{ID}/structure/islands/" + name[len(pre):]
        if not os.path.exists(local):
            print("missing", local)
            continue
        java = nbt_read(gzip.decompress(jar.read(name)))[1][1]
        raw = open(local, "rb").read()
        root = nbt_read(gzip.decompress(raw))
        ours = root[1][1]
        for jp, op in zip(palettes(java), palettes(ours)):
            assert len(jp) == len(op), local
            for je, oe in zip(jp, op):
                want = je["Name"][1]
                if want.endswith("_fluid") and oe["Name"][1] != want:
                    oe["Name"] = (8, want)
                    fixed += 1
        open(local, "wb").write(gzip.compress(nbt_write(root), mtime=0))
    print(f"{fixed} palette entries back to Java's fluid blocks in {len(names)} islands")


def fluid_table():
    """The compiled fluid table's `world` list (flowing models) gains the five new world fluids."""
    path = "src/gen_fluids.rs"
    src = open(path, encoding="utf-8", newline="").read()
    head = '"world":['
    i = src.index(head) + len(head)
    j = src.index("]", i)
    have = json.loads("[" + src[i:j] + "]")
    want = sorted(set(have) | {f"{ID}:{f}" for f in NEW_WORLD})
    open(path, "w", encoding="utf-8", newline="").write(src[:i] + json.dumps(want, separators=(",", ":"))[1:-1] + src[j:])
    print(f"fluid table world list: {len(have)} -> {len(want)}")


if __name__ == "__main__":
    fluids()
    islands()
    fluid_table()
