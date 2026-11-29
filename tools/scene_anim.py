"""Guide scenes: animate each pour as the game does it (casting_render::animated reads the result).

For every scene with a pouring faucet, the chain under it (the casting table or basin right below, or channels that
lead to one) is simulated with Java's tick rules:

- FaucetBlockEntity: a packet of up to 90 mB that the block below can take (it must take a 10 mB pour), poured
  10 mB a tick; with nothing taken, the faucet resets (OFF);
- ChannelBlockEntity / ChannelTank: 40 mB; the way down first (10 mB a tick), else the `out` sides share what is
  usable; what came in this tick is locked until the channel's next tick (a tick per channel);
- CastingBlockEntity: fills to the recipe's amount, then cools for its `cooling_time` and shows the result.

Each block entity gets `hz_anim` = {p: loop, a, b: its window, ...} and the scene's static fields; the table gets
the gold ingot cast, as a table needs one for an ingot. Run from the repo root: python tools/scene_anim.py
"""
import glob
import json
import os

SCENES = "assets/tconstruct/ae2guide/scenes"
START = 20  # ticks before the pour, then the result shows this long before the loop starts again
SHOW = 40
FAUCET_PACKET, MB_PER_TICK, CHANNEL_CAP = 90, 10, 40
# (fluid, casting kind) -> (amount, cooling_time, result): the recipes in data/tconstruct/recipe/smeltery/casting/metal.
RECIPES = {
    ("tconstruct:molten_iron", "table"): (90, 60, "minecraft:iron_ingot"),
    ("tconstruct:molten_iron", "basin"): (810, 180, "minecraft:iron_block"),
    ("tconstruct:molten_copper", "table"): (90, 50, "minecraft:copper_ingot"),
    ("tconstruct:molten_copper", "basin"): (810, 150, "minecraft:copper_block"),
}
SIDES = {"north": (0, 0, -1), "south": (0, 0, 1), "west": (-1, 0, 0), "east": (1, 0, 0)}
FLOW_BIT = {"down": 0, "north": 1, "south": 2, "west": 3, "east": 4}
OPPOSITE = {"north": "south", "south": "north", "west": "east", "east": "west"}


def snbt(v):
    if isinstance(v, dict):
        return "{" + ",".join(f"{k}:{snbt(x)}" for k, x in v.items()) + "}"
    if isinstance(v, list):
        return "[" + ",".join(snbt(x) for x in v) + "]"
    if isinstance(v, str):
        return json.dumps(v)
    return str(v)


def parse_faucet_nbt(text):
    """The few fields the scenes' faucet SNBT carries: render fluid and hz_scene_bottom."""
    fluid = text.split('FluidName:"', 1)[1].split('"', 1)[0]
    bottom = int(text.split("hz_scene_bottom:", 1)[1].rstrip("}").split(",")[0])
    return fluid, bottom


def kind(block_id):
    path = block_id.split(":", 1)[1]
    for k in ("faucet", "channel", "table", "basin"):
        if path.endswith(k):
            return k
    return None


class Channel:
    def __init__(self, pos, props):
        self.pos, self.props = pos, props
        self.amount = self.locked = 0
        self.first = None
        self.last_move = None
        self.flows = 0
        self.down = props.get("down") == "true"
        self.outs = [s for s in SIDES if props.get(s) == "out"]


class Casting:
    def __init__(self, pos, cap):
        self.pos, self.cap = pos, cap
        self.amount = 0
        self.first = self.full = None


def simulate(chain, cast):
    """chain: the channels from the faucet's target on, in flow order (may be empty); cast: the Casting at the end."""
    target = chain[0] if chain else cast
    space = lambda b: (CHANNEL_CAP if isinstance(b, Channel) else b.cap) - b.amount if not (isinstance(b, Casting) and b.full is not None) else 0
    by_pos = {c.pos: c for c in chain}

    def fill(b, n, t, side=None):
        n = min(n, space(b))
        if n <= 0:
            return 0
        b.amount += n
        if isinstance(b, Channel):
            b.locked += n
            if b.first is None:
                b.first = t
            if side:
                b.flows |= 1 << FLOW_BIT[side]
        else:
            if b.first is None:
                b.first = t
            if b.amount >= b.cap:
                b.full = t + 1
        return n

    drained, on, faucet = 0, True, [START, None]
    t = START
    while t < START + 2000:
        # FaucetBlockEntity.tick: pour the packet, else a new one, else reset.
        if on:
            if drained == 0:
                d = min(FAUCET_PACKET, space(target))
                if d > 0 and (d <= MB_PER_TICK or space(target) >= MB_PER_TICK):
                    drained = d
                else:
                    on = False
                    faucet[1] = t
            if drained:
                drained -= fill(target, min(drained, MB_PER_TICK), t)
        # ChannelBlockEntity.tick, in flow order.
        for c in chain:
            if c.amount > 0:
                usable = lambda: max(c.amount - c.locked, 0)
                flown = False
                if c.down:
                    below = cast if cast.pos == (c.pos[0], c.pos[1] - 1, c.pos[2]) else None
                    if below:
                        n = fill(below, min(usable(), MB_PER_TICK), t)
                        if n:
                            c.amount -= n
                            c.flows |= 1
                            c.last_move = t
                            flown = True
                if not flown and c.outs:
                    rate = max(1, min(usable() // len(c.outs), MB_PER_TICK))
                    for s in c.outs:
                        dx, dy, dz = SIDES[s]
                        nxt = by_pos.get((c.pos[0] + dx, c.pos[1] + dy, c.pos[2] + dz))
                        if nxt and nxt.props.get(OPPOSITE[s]) == "in" and usable() > 0:
                            n = fill(nxt, min(usable(), rate), t, OPPOSITE[s])
                            if n:
                                c.amount -= n
                                c.flows |= 1 << FLOW_BIT[s]
                                c.last_move = t
            c.locked = 0
        if not on and all(c.last_move is None or c.last_move < t - 2 for c in chain):
            break
        t += 1
    return faucet


def chain_under(blocks, faucet_pos):
    """The channels from below the faucet to the one that flows down, and the casting below that (or right below)."""
    at = {tuple(b[:3]): b for b in blocks}
    x, y, z = faucet_pos
    below = at.get((x, y - 1, z))
    chain, seen = [], set()
    while below is not None and kind(below[3]) == "channel":
        props = below[4] if len(below) > 4 and isinstance(below[4], dict) else {}
        c = Channel(tuple(below[:3]), props)
        chain.append(c)
        seen.add(c.pos)
        if c.down:
            below = at.get((c.pos[0], c.pos[1] - 1, c.pos[2]))
            break
        nxt = None
        for s in c.outs:
            dx, dy, dz = SIDES[s]
            p = (c.pos[0] + dx, c.pos[1] + dy, c.pos[2] + dz)
            if p in at and p not in seen:
                nxt = at[p]
        below = nxt
    if below is None or kind(below[3]) not in ("table", "basin"):
        return chain, None
    return chain, below


def entity_slot(entry):
    """The entry's {"entity", "nbt"} element, made if missing (after the properties)."""
    if len(entry) < 5:
        entry.append({})
    if len(entry) < 6:
        entry.append({"entity": "", "nbt": "{}"})
    return entry[5]


def run():
    changed = 0
    for path in sorted(glob.glob(os.path.join(SCENES, "*.json"))):
        scene = json.load(open(path, encoding="utf-8"))
        blocks = scene.get("blocks", [])
        touched = False
        for f in [b for b in blocks if kind(b[3]) == "faucet" and len(b) > 5]:
            fluid, bottom = parse_faucet_nbt(f[5]["nbt"])
            chain, cast_entry = chain_under(blocks, tuple(f[:3]))
            if cast_entry is None:
                continue
            ck = kind(cast_entry[3])
            amount, cooling, result = RECIPES[(fluid, ck)]
            cast = Casting(tuple(cast_entry[:3]), amount)
            fa, fb = simulate(chain, cast)
            end = cast.full + cooling
            period = end + SHOW
            ns = f[3].split(":")[0]
            f[5]["nbt"] = snbt({"state": 1, "stop": 0, "render_fluid": {"FluidName": fluid, "Amount": 1},
                                "hz_scene_bottom": bottom, "hz_anim": {"p": period, "a": fa, "b": fb}})
            at = {tuple(b[:3]): b for b in blocks}
            for c in chain:
                below = at.get((c.pos[0], c.pos[1] - 1, c.pos[2]))
                cb = {"table": 15, "basin": 4, "channel": 8}.get(kind(below[3]) if below else None, 1)
                slot = entity_slot(at[c.pos])
                slot["entity"] = f"{ns}:channel"
                slot["nbt"] = snbt({"tank": {"FluidName": fluid, "Amount": CHANNEL_CAP, "locked": 0},
                                    "hz_scene_bottom": cb,
                                    "hz_anim": {"p": period, "a": c.first, "b": period, "e": (c.last_move or c.first) + 2, "fl": c.flows}})
            slot = entity_slot(cast_entry)
            slot["entity"] = f"{ns}:{ck}"
            anim = {"p": period, "a": cast.first, "b": cast.full, "c": cooling, "cap": amount, "fluid": fluid,
                    "out": {"id": result, "count": 1}}
            nbt = {"hz_anim": anim}
            if ck == "table":
                nbt["hz_items"] = [{"id": "tconstruct:ingot_cast", "count": 1}, {}]
            slot["nbt"] = snbt(nbt)
            touched = True
            print(f"{os.path.basename(path)}: faucet {fa}..{fb}, {len(chain)} channel(s), {ck} fills {cast.first}..{cast.full}, cools {cooling}, loop {period}")
        if touched:
            with open(path, "w", encoding="utf-8", newline="") as out:
                out.write(json.dumps(scene, separators=(", ", ": ")))
            changed += 1
    print(f"{changed} scenes animated")


if __name__ == "__main__":
    run()
