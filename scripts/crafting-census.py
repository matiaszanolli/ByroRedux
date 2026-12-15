#!/usr/bin/env python3
"""Crafting record census over the installed masters (PRD crafting-support, Phase 0, #7655).

Reads the masters as bytes and prints, per title, the numbers that
docs/engine/crafting-corpus.md publishes: recipe counts, the shapes the
engine's translation has to handle (no ingredients, no output, default count,
NULL category), station bench data, condition functions, and the Skyrim LE vs SE
difference. It never writes, never imports game data, and needs only the stdlib.

    python3 scripts/crafting-census.py [skyrim|le-vs-se|fnv|fnv-stats|fo3|fo4|fo4-omod|fo4-xp|fo4-xp-fit|fo4-stats|fnv-pins|fo3-pins|fo4-pins|starfield|starfield-perks|starfield-pins|fo76|hash|all]

Data roots come from the environment, defaulting to this machine's Steam library:
    BYRO_STEAM (…/steamapps/common), SKYRIM_LE_DATA (the Wine install's Data dir).
Output is deterministic for a given install, so a diff against the published
tables is the regression check.
"""
import glob
import hashlib
import math
import os
import re
import struct
import sys
import zlib
from collections import Counter

STEAM = os.environ.get("BYRO_STEAM", "/mnt/data/SteamLibrary/steamapps/common")
SE = f"{STEAM}/Skyrim Special Edition/Data"
LE = os.environ.get(
    "SKYRIM_LE_DATA",
    "/home/matias/Games/skyrim-original/drive_c/Program Files (x86)/The Elder Scrolls V Skyrim/Data",
)
FNV = f"{STEAM}/Fallout New Vegas/Data"
FO3 = f"{STEAM}/Fallout 3 goty/Data"
FO4 = f"{STEAM}/Fallout 4/Data"
SF = f"{STEAM}/Starfield/Data"
FO76 = f"{STEAM}/Fallout76/Data"
FNV_MASTERS = ["FalloutNV.esm", "DeadMoney.esm", "HonestHearts.esm", "OldWorldBlues.esm",
               "LonesomeRoad.esm", "GunRunnersArsenal.esm"]


def subs(data):
    """Sub-records of one record body, honouring the XXXX oversize marker."""
    i, out = 0, []
    while i + 6 <= len(data):
        tag, n = data[i:i + 4], struct.unpack_from("<H", data, i + 4)[0]
        if tag == b"XXXX":
            big = struct.unpack_from("<I", data, i + 6)[0]
            i += 10
            tag = data[i:i + 4]
            out.append((tag, data[i + 6:i + 6 + big]))
            i += 6 + big
            continue
        out.append((tag, data[i + 6:i + 6 + n]))
        i += 6 + n
    return out


def _walk(buf, off, end, want, out):
    while off < end:
        tag, size = buf[off:off + 4], struct.unpack_from("<I", buf, off + 4)[0]
        if tag == b"GRUP":
            label, kind = buf[off + 8:off + 12], struct.unpack_from("<i", buf, off + 12)[0]
            if kind != 0 or label in want:
                _walk(buf, off + 24, off + size, want, out)
            off += size
            continue
        flags, fid = struct.unpack_from("<II", buf, off + 8)
        if tag in want:
            body = buf[off + 24:off + 24 + size]
            if flags & 0x40000:
                try:
                    body = zlib.decompress(body[4:])
                except zlib.error:
                    body = None
            out.append((tag, fid, body))
        off += 24 + size


def load(path, want):
    buf = open(path, "rb").read()
    out = []
    _walk(buf, 24 + struct.unpack_from("<I", buf, 4)[0], len(buf), set(want), out)
    return out


def record_types(path):
    """FormID → record type for every record, without decompressing any body."""
    buf = open(path, "rb").read()
    types = {}

    def go(off, end):
        while off < end:
            tag, size = buf[off:off + 4], struct.unpack_from("<I", buf, off + 4)[0]
            if tag == b"GRUP":
                go(off + 24, off + size)
            else:
                types[struct.unpack_from("<I", buf, off + 12)[0]] = tag.decode("latin1")
            off += size if tag == b"GRUP" else 24 + size

    go(24 + struct.unpack_from("<I", buf, 4)[0], len(buf))
    return types


def edids(recs):
    names = {}
    for _t, fid, body in recs:
        for tag, data in subs(body or b""):
            if tag == b"EDID":
                names[fid] = data.rstrip(b"\0").decode("latin1")
                break
    return names


def func_of(ctda):
    """Condition function index: u16 at offset 8 of a CTDA in every title here."""
    return struct.unpack_from("<H", ctda, 8)[0]


def u32(b):
    return struct.unpack_from("<I", b)[0]


def lstrings(data, prefixed):
    """(id, text) of a localised string table: a count and size, (id, offset) pairs, then the strings,
    length-prefixed in a .dlstrings / .ilstrings and null-terminated in a .strings."""
    count = u32(data)
    for i in range(count):
        string_id, offset = struct.unpack_from("<II", data, 8 + 8 * i)
        at = 8 + 8 * count + offset
        if prefixed:
            yield string_id, data[at + 4:at + 4 + u32(data[at:])].rstrip(b"\0").decode("utf-8", "replace")
        else:
            yield string_id, data[at:data.index(b"\0", at)].decode("utf-8", "replace")


def skyrim():
    recs = load(f"{SE}/Skyrim.esm", [b"COBJ", b"KYWD", b"FURN"])
    names = edids(recs)
    cobj = [r for r in recs if r[0] == b"COBJ"]
    count, miss, bench, funcs, with_cond, qc = len(cobj), Counter(), Counter(), Counter(), 0, []
    for _t, fid, body in cobj:
        kinds = Counter(t for t, _ in subs(body))
        for need in (b"CNTO", b"CNAM", b"NAM1", b"BNAM"):
            if not kinds[need]:
                miss[need.decode()] += 1
        conds = [d for t, d in subs(body) if t == b"CTDA"]
        with_cond += bool(conds)
        for d in conds:
            funcs[func_of(d)] += 1
        for t, d in subs(body):
            if t == b"BNAM":
                bench[names.get(u32(d), "?")] += 1
        if any(func_of(d) == 543 for d in conds):
            qc.append(names.get(fid, hex(fid)))
    print(f"Skyrim.esm (SE): COBJ {count}; without CNTO {miss['CNTO']}, CNAM {miss['CNAM']}, "
          f"NAM1 {miss['NAM1']}, BNAM {miss['BNAM']}; with conditions {with_cond}")
    print("  bench keyword:", dict(bench.most_common()))
    print("  condition functions (index: uses):", dict(sorted(funcs.items(), key=lambda kv: -kv[1])))
    print(f"  GetQuestCompleted (543, not in the engine catalog) gates {len(qc)}: {', '.join(qc)}")
    rows = Counter()
    bt = ["None", "Create object", "Smithing Weapon", "Enchanting", "Enchanting Experiment",
          "Alchemy", "Alchemy Experiment", "Smithing Armor"]
    for t, fid, body in recs:
        if t != b"FURN":
            continue
        d = dict(subs(body))
        if b"WBDT" not in d:
            continue
        kw = d.get(b"KWDA", b"")
        keys = [names.get(u32(kw[i:i + 4]), "?") for i in range(0, len(kw), 4)]
        craft = tuple(sorted(k for k in keys if k.startswith(("Crafting", "isCook")) or "Smelter" in k or "Tanning" in k))
        skill = struct.unpack_from("<b", d[b"WBDT"], 1)[0]
        if d[b"WBDT"][0] or craft:
            rows[(bt[d[b"WBDT"][0]], skill, craft)] += 1
    print("  FURN WBDT (bench type, Uses Skill, crafting keywords): count")
    for (b, s, k), n in sorted(rows.items(), key=lambda kv: (kv[0][0], kv[0][1])):
        print(f"    {n:3d}  {b:20s} skill={s:3d}  {', '.join(k)}")


def le_vs_se():
    a, b = load(f"{LE}/Skyrim.esm", [b"COBJ", b"FURN"]), load(f"{SE}/Skyrim.esm", [b"COBJ", b"FURN"])
    A = {(t, f): subs(x) for t, f, x in a}
    B = {(t, f): subs(x) for t, f, x in b}
    for typ in (b"COBJ", b"FURN"):
        ka, kb = {k for k in A if k[0] == typ}, {k for k in B if k[0] == typ}
        diff = [k for k in ka & kb if A[k] != B[k]]
        which = Counter()
        for k in diff:
            da, db = dict(A[k]), dict(B[k])
            which.update(t.decode("latin1") for t in set(da) | set(db) if da.get(t) != db.get(t))
        print(f"{typ.decode()}: LE {len(ka)}, SE {len(kb)}, only-LE {len(ka - kb)}, only-SE {len(kb - ka)}, "
              f"differing {len(diff)} {dict(which)}")


def fnv():
    for m in FNV_MASTERS:
        p = f"{FNV}/{m}"
        if not os.path.exists(p):
            continue
        recs = load(p, [b"RCPE", b"RCCT"])
        names = edids(recs)
        rc = [r for r in recs if r[0] == b"RCPE"]
        stats, cats, funcs = Counter(), Counter(), Counter()
        for _t, _f, body in rc:
            s = subs(body)
            kinds = Counter(t for t, _ in s)
            stats["no ingredient"] += not kinds[b"RCIL"]
            stats["no output"] += not kinds[b"RCOD"]
            stats["multi-output"] += kinds[b"RCOD"] > 1
            stats["with conditions"] += bool(kinds[b"CTDA"])
            for t, d in s:
                if t == b"RCQY" and u32(d) == 0:
                    stats["zero quantity"] += 1
                if t == b"CTDA":
                    funcs[func_of(d)] += 1
                if t == b"DATA" and len(d) >= 16:
                    cat = struct.unpack_from("<iIII", d)[2]
                    if cat == 0:
                        stats["NULL category"] += 1
                    else:
                        cats[names.get(cat, f"{cat:08X}")] += 1
        print(f"{m}: RCPE {len(rc)}, RCCT {sum(1 for r in recs if r[0] == b'RCCT')}; {dict(stats)}")
        print(f"  category (FormID without an EDID here is a master's RCCT): {dict(cats)}")
        print(f"  condition functions: {dict(funcs)}")


def fnv_stats():
    """What advances the Items Crafted misc stat (index 32): the challenges keyed to it, and any shipped
    script that modifies it; and what the data says about experience: the reward settings authored and
    each of those challenges' scripts (corpus §6, #7760). CHAL DATA type 11 is xEdit's Miscellaneous Stat."""
    modify = re.compile(r'(?im)^[^;\r\n]*ModPCMiscStat\W+(Items ?Crafted|32)\b')
    sources, writers, rewards = 0, [], set()
    for m in FNV_MASTERS:
        p = f"{FNV}/{m}"
        if not os.path.exists(p):
            continue
        scripts, challenges = {}, []
        for t, fid, body in load(p, [b"CHAL", b"SCPT", b"INFO", b"QUST", b"TERM", b"PACK", b"MESG", b"GMST"]):
            s = subs(body or b"")
            fields = dict(s)
            for tag, data in s:
                if tag == b"SCTX":
                    sources += 1
                    if modify.search(data.decode("latin1")):
                        writers.append(f"{m} {t.decode()} {fid:08X}")
            if t == b"SCPT":
                scripts[fid] = fields.get(b"SCTX", b"").decode("latin1")
            if t == b"GMST":
                edid = fields.get(b"EDID", b"").rstrip(b"\0").decode("latin1")
                if edid.startswith("iXPReward") or edid.endswith("Experience"):
                    rewards.add(re.sub(r"(VeryEasy|VeryHard|Easy|Average|Hard)$", "", edid))
            if t == b"CHAL" and len(fields.get(b"DATA", b"")) >= 24:
                kind, threshold = struct.unpack_from("<II", fields[b"DATA"])
                if kind == 11 and struct.unpack_from("<H", fields[b"DATA"], 16)[0] == 32:
                    text = fields.get(b"DESC", b"").rstrip(b"\0").decode("latin1")
                    edid = fields[b"EDID"].rstrip(b"\0").decode("latin1")
                    print(f"{m}: {edid} {fid:08X} threshold {threshold}: {text}")
                    challenges.append((edid, u32(fields.get(b"SCRI", bytes(4)))))
        for edid, script in challenges:
            lines = [line.strip() for line in scripts.get(script, "").splitlines()]
            run = [x for x in lines if x and not x.lower().startswith(("scn", "scriptname", "begin", "end", ";"))]
            print(f"  {edid} on completion: {'; '.join(run) or 'no script'}")
    print(f"script sources scanned: {sources}; calls to ModPCMiscStat on Items Crafted: {writers or 'none'}")
    print(f"experience reward settings authored: {', '.join(sorted(rewards))}")


def fo3():
    p = f"{FO3}/Fallout3.esm"
    recs = load(p, [b"SCPT", b"COBJ", b"RCPE", b"RCCT"])
    kinds = Counter(t.decode() for t, _, _ in recs)
    print(f"Fallout3.esm: COBJ {kinds['COBJ']}, RCPE {kinds['RCPE']}, RCCT {kinds['RCCT']}, SCPT {kinds['SCPT']}")
    names = edids(recs)
    out = os.environ.get("FO3_SCRIPT_DIR")
    for t, fid, body in recs:
        if t == b"SCPT" and "chematic" in names.get(fid, ""):
            src = dict(subs(body)).get(b"SCTX", b"").decode("latin1")
            print(f"  {names[fid]} ({fid:08X}): {src.count(chr(10)) + 1} lines")
            if out:
                open(f"{out}/{names[fid]}.txt", "w").write(src)


CATALOG_RS = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..",
                          "crates", "scripting", "src", "condition", "catalog.rs")


def catalog_indices(game):
    """CTDA function indices the engine's condition catalog models for `game`.

    Parsed from catalog.rs: every `Row { ..., indices: &[...] }` minus the
    FOREIGN_INDICES entries that name `game` (`GameKind::<game>`). This is the
    pure part of `is_modeled`: catalogued and not foreign. The dynamic parts it
    cannot see are listed in docs/engine/crafting-corpus.md.
    """
    import re
    src = open(CATALOG_RS).read()
    rows = {int(i) for m in re.finditer(r"Row \{[^\n]*?indices: &\[([0-9, ]*)\]", src)
            for i in m.group(1).replace(" ", "").split(",") if i}
    foreign = set()
    block = src[src.index("const FOREIGN_INDICES"):]
    block = block[:block.index("];")]
    for m in re.finditer(r"\((\d+), &\[([^\]]*)\]\)", block):
        if f"GameKind::{game}" in m.group(2):
            foreign.add(int(m.group(1)))
    return rows - foreign


def _constructible(path, label, count_tag, game):
    recs = load(path, [b"COBJ", b"KYWD", b"FURN", b"RSPJ", b"OMOD"])
    types = record_types(path)
    names = edids(recs)
    cobj = [r for r in recs if r[0] == b"COBJ"]
    stats, target, bench, funcs, learn = Counter(), Counter(), Counter(), Counter(), Counter()
    per_recipe, recipes_using = [], Counter()
    for _t, _f, body in cobj:
        s = subs(body)
        kinds, d = Counter(t for t, _ in s), dict(s)
        stats["no FVPA components"] += not kinds[b"FVPA"]
        stats[f"no {count_tag.decode()} count"] += not kinds[count_tag]
        stats["with RQPK perks"] += bool(kinds[b"RQPK"])
        stats["with FNAM category"] += bool(kinds[b"FNAM"])
        if b"CNAM" in d:
            target[types.get(u32(d[b"CNAM"]), "?")] += 1
        if b"BNAM" in d:
            bench[names.get(u32(d[b"BNAM"]), "NULL" if u32(d[b"BNAM"]) == 0 else "?")] += 1
        else:
            bench["none"] += 1
        if b"LRNM" in d and len(d[b"LRNM"]) == 1:
            learn[d[b"LRNM"][0]] += 1
        seen = set()
        for t, x in s:
            if t == b"CTDA":
                funcs[func_of(x)] += 1
                seen.add(func_of(x))
        per_recipe.append(seen)
        recipes_using.update(seen)
    wb = Counter()
    for t, _f, body in recs:
        if t == b"FURN":
            d = dict(subs(body))
            if b"WBDT" in d:
                wb[d[b"WBDT"][0]] += 1
    print(f"{label}: COBJ {len(cobj)}, OMOD {sum(1 for r in recs if r[0] == b'OMOD')}, "
          f"RSPJ {sum(1 for r in recs if r[0] == b'RSPJ')}; {dict(stats)}")
    print("  COBJ target record type:", dict(target.most_common(12)))
    print("  bench keyword:", dict(bench.most_common(16)))
    modeled = catalog_indices(game)
    print("  condition functions (index: conditions / recipes), * = not modeled by the engine catalog:")
    print("   ", ", ".join(f"{i}{'' if i in modeled else '*'}: {funcs[i]}/{recipes_using[i]}"
                          for i in sorted(funcs, key=lambda i: -funcs[i])))
    unmodeled = {i for i in funcs if i not in modeled}
    blocked = sum(1 for s in per_recipe if s & unmodeled)
    print(f"  recipes with at least one unmodeled condition: {blocked} of {len(cobj)}")
    if learn:
        print("  LRNM learn method:", dict(learn))
    print("  FURN WBDT bench type:", dict(sorted(wb.items())))
    return recs, names


def fo4():
    _constructible(f"{FO4}/Fallout4.esm", "Fallout4.esm", b"INTV", "Fallout4")


def ba2_entries(path, wanted):
    """(lower-case archive path, bytes) of each file of a BA2 general archive that `wanted(path)` accepts;
    nothing for a texture archive."""
    with open(path, "rb") as f:
        magic, version, kind, count, names_at = struct.unpack("<4sI4sIQ", f.read(24))
        assert magic == b"BTDX", path
        if kind != b"GNRL":
            return
        f.read({2: 8, 3: 12}.get(version, 0))
        records = [struct.unpack("<I4sIIQIII", f.read(36)) for _ in range(count)]
        f.seek(names_at)
        names = [f.read(struct.unpack("<H", f.read(2))[0]).decode("latin1").lower() for _ in range(count)]
        for record, name in zip(records, names):
            if wanted(name):
                offset, packed, unpacked = record[4:7]
                f.seek(offset)
                yield name, zlib.decompress(f.read(packed)) if packed else f.read(unpacked)


def ba2_file(path, name):
    """One file out of a BA2 general archive, by its lower-case archive path."""
    for _name, data in ba2_entries(path, lambda entry: entry == name):
        return data
    sys.exit(f"{name} is not in {path}")


def fo4_xp():
    """That Fallout 4 awards experience for crafting (corpus §6, #7761): the settings the master authors
    and the shipped help text that names crafting among the ways to gain it."""
    settings = re.compile(r"f(WorkbenchExperience|CookingExp|WorkshopExperience|RobotExp)(Base|Mult|Max)$")
    for m in ("Fallout4.esm", "DLCRobot.esm"):
        p = f"{FO4}/{m}"
        if not os.path.exists(p):
            continue
        for _t, _fid, body in load(p, [b"GMST"]):
            fields = dict(subs(body or b""))
            edid = fields.get(b"EDID", b"").rstrip(b"\0").decode("latin1")
            if settings.match(edid):
                print(f"{m}: {edid} = {struct.unpack('<f', fields[b'DATA'])[0]:g}")
    data = ba2_file(f"{FO4}/Fallout4 - Interface.ba2", "strings\\fallout4_en.dlstrings")
    for string_id, text in lstrings(data, True):
        if "XP can be gained" in text:
            print(f"Fallout4 - Interface.ba2 fallout4_en.dlstrings {string_id:08X}:")
            print("\n".join(f"  {line}" for line in text.splitlines() if line.strip()))


# Experience per crafted item at Intelligence 1, from the Fallout wiki's Chemistry station and Cooking station pages
# (https://fallout.fandom.com/wiki/Chemistry_station_(Fallout_4), .../Cooking_station_(Fallout_4), read 2026-12-15,
# #7761): every row whose item has a recipe in Fallout4.esm. A community source. The other rows (fireworks and the
# Far Harbor and Nuka-World items) are not records of that master and are not checked.
FO4_XP_WIKI = {
    "Berry Mentats": 10, "Buffjet": 10, "Bufftats": 10, "Fury": 10, "Grape Mentats": 10, "Jet": 2,
    "Jet Fuel": 9, "Mentats": 4, "Orange Mentats": 10, "Overdrive": 10, "Psycho": 10, "Psycho jet": 10,
    "Psychobuff": 10, "Ultra jet": 10, "Dirty Wastelander": 6, "Purified water": 3, "Baked bloatfly": 3,
    "Bloodbug steak": 3, "Cooked softshell meat": 7, "Crispy squirrel bits": 1,
    "Deathclaw egg omelette": 10, "Deathclaw steak": 10, "Grilled radroach": 2, "Grilled radstag": 8,
    "Iguana on a stick": 2, "Mirelurk cake": 10, "Mirelurk egg omelette": 4, "Mirelurk queen steak": 4,
    "Mole rat chunks": 2, "Mutant hound chops": 2, "Mutt chops": 2, "Radscorpion egg omelette": 10,
    "Radscorpion steak": 9, "Roasted mirelurk meat": 6, "Squirrel on a stick": 1, "Stingwing filet": 5,
    "Yao guai ribs": 10, "Yao guai roast": 10, "Iguana soup": 5, "Noodle cup": 2, "Radstag stew": 10,
    "Squirrel stew": 5, "Vegetable soup": 3, "Baseball grenade": 10, "Cryogenic grenade": 10,
    "Fragmentation grenade": 10, "HalluciGen gas grenade": 10, "Molotov cocktail": 10, "Plasma grenade": 10,
    "Pulse grenade": 10, "Vegetable starch": 10,
}


def fo4_xp_fit():
    """Whether the community table FO4_XP_WIKI follows the cooking settings the master authors (corpus §6,
    #7761): floor(min(Base + Mult x the summed value of the recipe's ingredients, Max)). The workbench settings
    are scored on the same rows for contrast."""
    path = f"{FO4}/Fallout4.esm"
    settings = {}
    for _t, _fid, body in load(path, [b"GMST"]):
        fields = dict(subs(body or b""))
        edid = fields.get(b"EDID", b"").rstrip(b"\0").decode("latin1")
        if edid.startswith(("fCookingExp", "fWorkbenchExperience")):
            settings[edid] = struct.unpack("<f", fields[b"DATA"])[0]
    data = ba2_file(f"{FO4}/Fallout4 - Interface.ba2", "strings\\fallout4_en.strings")
    names = dict(lstrings(data, False))
    value, product, recipes = {}, {}, {}
    for t, fid, body in load(path, [b"ALCH", b"MISC", b"AMMO", b"WEAP", b"CMPO", b"COBJ"]):
        fields = dict(subs(body or b""))
        if t in (b"ALCH", b"MISC", b"AMMO", b"WEAP") and len(fields.get(b"FULL", b"")) == 4:
            product.setdefault(names.get(u32(fields[b"FULL"]), "").lower(), []).append(fid)
        if t == b"ALCH" and b"ENIT" in fields:
            value[fid] = struct.unpack_from("<i", fields[b"ENIT"])[0]
        elif t in (b"MISC", b"AMMO", b"CMPO") and b"DATA" in fields:
            value[fid] = struct.unpack_from("<i", fields[b"DATA"])[0]
        elif t == b"COBJ" and b"CNAM" in fields:
            pairs = fields.get(b"FVPA", b"")
            recipes.setdefault(u32(fields[b"CNAM"]), [struct.unpack_from("<II", pairs, i)
                                                       for i in range(0, len(pairs) - 7, 8)])

    def award(prefix, cost):
        return math.floor(min(settings[f"{prefix}Base"] + settings[f"{prefix}Mult"] * cost,
                              settings[f"{prefix}Max"]))

    rows = []
    for name, xp in FO4_XP_WIKI.items():
        fid = next((f for f in product.get(name.lower(), []) if f in recipes), None)
        if fid is None:
            print(f"  {name}: no recipe for an item of that name")
            continue
        cost = sum(value.get(f, 0) * n for f, n in recipes[fid])
        unvalued = sum(1 for f, _n in recipes[fid] if f not in value)
        rows.append((name, xp, cost, unvalued))
    for label, prefix in (("cooking", "fCookingExp"), ("workbench", "fWorkbenchExperience")):
        base, mult, top = (settings[f"{prefix}{k}"] for k in ("Base", "Mult", "Max"))
        exact = [r for r in rows if award(prefix, r[2]) == r[1]]
        print(f"{label} settings (Base {base:g}, Mult {mult:g}, Max {top:g}): {len(exact)} of {len(rows)} rows exact")
        if prefix == "fCookingExp":
            for name, xp, cost, unvalued in rows:
                if award(prefix, cost) != xp:
                    print(f"  differs: {name}: table {xp}, rule {award(prefix, cost)} (ingredient value {cost}"
                          f"{f', {unvalued} ingredient(s) without a value read' if unvalued else ''})")
    print(f"ingredients without a value read, over all rows: {sum(r[3] for r in rows)}")


def fo4_stats():
    """Whether a shipped script raises one of the six crafting stats (corpus §6, #7761): every PEX in the
    installed archives that names one and whether it also names IncrementStat, and every quest whose script
    properties name one."""
    stats = ["Chems Crafted", "Food Cooked", "Weapons Improved", "Armor Improved", "Objects Built",
             "Items Scrapped"]
    scripts, callers, naming = 0, 0, {}
    for path in sorted(glob.glob(f"{FO4}/*.ba2")):
        for name, data in ba2_entries(path, lambda entry: entry.endswith(".pex")):
            scripts += 1
            low = data.lower()  # Papyrus strings are case-insensitive
            calls = b"incrementstat" in low
            callers += calls
            named = [stat for stat in stats if stat.lower().encode() in low]
            if named:
                naming[f"{os.path.basename(path)} {name}"] = (named, calls)
    print(f"compiled scripts scanned: {scripts}; naming IncrementStat: {callers}")
    for script, (named, calls) in naming.items():
        print(f"{script}: names {', '.join(named)}; {'also' if calls else 'no'} IncrementStat")
    for m in ("Fallout4.esm", "DLCRobot.esm", "DLCworkshop01.esm", "DLCCoast.esm", "DLCworkshop02.esm",
              "DLCworkshop03.esm", "DLCNukaWorld.esm"):
        if not os.path.exists(f"{FO4}/{m}"):
            continue
        for _t, fid, body in load(f"{FO4}/{m}", [b"QUST"]):
            fields = dict(subs(body or b""))
            low = fields.get(b"VMAD", b"").lower()
            named = [stat for stat in stats if stat.lower().encode() in low]
            if named:
                edid = fields[b"EDID"].rstrip(b"\0").decode("latin1")
                print(f"{m}: quest {edid} {fid:08X} script properties name {', '.join(named)}")


def starfield():
    recs, _names = _constructible(f"{SF}/Starfield.esm", "Starfield.esm", b"NNAM", "Starfield")
    research = Counter()
    names = edids(load(f"{SF}/Starfield.esm", [b"KYWD"]))
    for t, _f, body in recs:
        if t == b"RSPJ":
            d = dict(subs(body))
            research[names.get(u32(d[b"BNAM"]), "?") if b"BNAM" in d else "none"] += 1
    print("  RSPJ workbench keyword:", dict(research))


def fo4_omod():
    """Fallout 4 modification recipes (#7665): how a COBJ that creates an OMOD reaches an item.
    OMOD DATA {include count u32, property count u32, 2 bool, form type u32 sig, max rank u8, tier u8,
    attach point form, ...}; MNAM target mod-association keywords, LNAM loose mod; an item's attach
    points are its APPR and its mod associations are in its KWDA (xEdit's wbDefinitionsFO4.pas)."""
    recs = load(f"{FO4}/Fallout4.esm", [b"COBJ", b"OMOD", b"KYWD", b"ARMO", b"WEAP", b"FURN"])
    names = edids(recs)
    nm = lambda f: names.get(f, "%08X" % f)
    forms = lambda blob: [u32(blob[i:i + 4]) for i in range(0, len(blob), 4)]
    omod = {f: dict(subs(b)) for t, f, b in recs if t == b"OMOD"}
    items = {f: (t, dict(subs(b))) for t, f, b in recs if t in (b"ARMO", b"WEAP")}
    recipe = {}
    for t, f, b in recs:
        d = dict(subs(b)) if t == b"COBJ" else {}
        if b"CNAM" in d and u32(d[b"CNAM"]) in omod:
            recipe.setdefault(u32(d[b"CNAM"]), []).append(subs(b))
    flat = [s for ss in recipe.values() for s in ss]
    kind, loose, funcs, kw = Counter(), Counter(), Counter(), Counter()
    ap_class = {}
    for of, ss in recipe.items():
        data = omod[of][b"DATA"]
        ftype, ap = data[10:14].decode(), u32(data[16:20])
        power = nm(ap).startswith("ap_PowerArmor")
        ap_class.setdefault(ap, set()).add("power armor" if power else ftype)
        for _ in ss:
            kind["power armor" if power else ftype] += 1
            loose["loose mod" if b"LNAM" in omod[of] else "no loose mod"] += 1
    for s in flat:
        for t, x in s:
            if t == b"CTDA":
                funcs[func_of(x)] += 1
                if func_of(x) == 749:
                    kw[nm(u32(x[12:16]))] += 1
    print(f"modification recipes: {len(flat)} (workbench keyword: {sum(1 for s in flat if b'BNAM' in dict(s))}, "
          f"recipe-filter FNAM: {sum(1 for s in flat if b'FNAM' in dict(s))})")
    print("  by item class (attach point decides power armor):", dict(kind))
    print("  loose-mod link (OMOD LNAM):", dict(loose))
    print("  attach points used by recipes:", len(ap_class),
          "; spanning more than one class:", {nm(k): sorted(v) for k, v in ap_class.items() if len(v) > 1})
    print("  condition functions (FO4 index: conditions): ", dict(funcs.most_common()),
          "(448 HasPerk, 749 ModdedItemHasKeyword, 74 GetGlobalValue, 59 GetStageDone)")
    print("  ModdedItemHasKeyword keywords:", dict(kw.most_common(6)))
    for key, want in (("10mm", b"WEAP"), ("Armor_Leather_Torso", b"ARMO")):
        fid = next(f for f in items if nm(f) == key)
        _t, d = items[fid]
        item_kw, item_ap = forms(d.get(b"KWDA", b"")), forms(d.get(b"APPR", b""))
        offered = []
        for of in omod:
            data = omod[of][b"DATA"]
            ap, targets = u32(data[16:20]), forms(omod[of].get(b"MNAM", b""))
            if data[10:14] == want and ap in item_ap and all(t in item_kw for t in targets):
                offered.append(of)
        listed = [of for of in offered if of in recipe]
        per_ap = Counter(nm(u32(omod[of][b"DATA"][16:20])) for of in listed)
        print(f"  {key}: attach points {[nm(a) for a in item_ap]}; mod associations "
              f"{[nm(k) for k in item_kw if nm(k).startswith('ma_')]}")
        print(f"    OMODs whose form type, attach point and mod association match: {len(offered)}; "
              f"with a recipe: {len(listed)} {dict(per_ap)}")
    benches = {}
    for t, f, b in recs:
        if t == b"FURN":
            d = dict(subs(b))
            if b"WBDT" in d and d[b"WBDT"][0] in (1, 2, 5, 7, 8):
                benches.setdefault(d[b"WBDT"][0], []).append(nm(f))
    print("  FURN Bench Type 1 Create / 2 Weapons / 7 Armor:",
          {k: v for k, v in benches.items() if k not in (5, 8)}, "; 5 Alchemy:", len(benches.get(5, [])),
          "; 8 Power Armor:", len(benches.get(8, [])))


SF_CRAFT_ENTRY_POINTS = {
    161: "Mod Workshop Production Timer", 168: "Mod Research Crit Chance", 169: "Mod Research Cost",
    174: "Mod Workshop Build Cost", 175: "Mod Workshop Repair Cost", 178: "Mod Crafting Dupe Chance",
    179: "Mod Crafting Return Quantity", 181: "Mod Crafting Creation Recipe Level",
    204: "Mod Crafting Freebie Chance", 225: "Mod Crafting Cost", 243: "Mod Crafting Mod Freebie Chance",
}


def starfield_perks():
    """Starfield perks that touch crafting (#7666), against xEdit's wbDefinitionsSF1.pas: a PERK effect is
    PRKE {type u8 (2 = entry point), rank, priority} then DATA whose first byte is the entry point; a rank's
    activity tracker is ATAN (activity type) .. ATAV (JSON configuration: Repetitions, OnlyUniqueItems)."""
    recs = load(f"{SF}/Starfield.esm", [b"PERK"])
    names = edids(recs)
    per_point = {point: set() for point in SF_CRAFT_ENTRY_POINTS}
    activities, craft_perks, repetitions = Counter(), set(), Counter()
    for _t, fid, body in recs:
        s = subs(body)
        for i, (tag, data) in enumerate(s):
            if tag == b"PRKE" and data[0] == 2 and i + 1 < len(s) and s[i + 1][0] == b"DATA":
                if s[i + 1][1][0] in per_point:
                    per_point[s[i + 1][1][0]].add(fid)
            if tag == b"ATAN":
                kind = data.rstrip(b"\0").decode("latin1")
                activities[kind] += 1
                if kind == "Craft":
                    craft_perks.add(fid)
                    config = next((d for t, d in s[i + 1:] if t == b"ATAV"), b"").decode("latin1")
                    repetitions["unique items only" if '"OnlyUniqueItems" : "true"' in config else "any item"] += 1
    print(f"{len(recs)} perks; activity trackers by type:", dict(activities.most_common()))
    print(f"  Craft activities: {activities['Craft']} on {len(craft_perks)} perks "
          f"({', '.join(sorted(names.get(f, '?') for f in craft_perks))}); {dict(repetitions)}")
    print("  crafting perk entry points (point: perks):")
    for point, name in SF_CRAFT_ENTRY_POINTS.items():
        print(f"    {point} {name}: {len(per_point[point])}",
              sorted(names.get(f, "?") for f in per_point[point]))


def placements(path, bases):
    """Every REFR whose base form (NAME) is in `bases`: its FormID, base, cell, worldspace and position.
    A REFR belongs to the cell whose children GRUP (type 6, 8, 9 or 10) holds it, and an exterior cell to
    the worldspace whose GRUP (type 1) holds it; DATA's first three floats are the position (Z-up)."""
    buf = open(path, "rb").read()
    out = []

    def go(off, end, cell, world):
        while off < end:
            tag, size = buf[off:off + 4], struct.unpack_from("<I", buf, off + 4)[0]
            if tag == b"GRUP":
                kind, label = struct.unpack_from("<i", buf, off + 12)[0], struct.unpack_from("<I", buf, off + 8)[0]
                go(off + 24, off + size, label if kind in (6, 8, 9, 10) else cell, label if kind == 1 else world)
                off += size
                continue
            if tag == b"REFR":
                flags, fid = struct.unpack_from("<II", buf, off + 8)
                body = buf[off + 24:off + 24 + size]
                if flags & 0x40000:
                    body = zlib.decompress(body[4:])
                d = dict(subs(body))
                if b"NAME" in d and u32(d[b"NAME"]) in bases:
                    pos = struct.unpack_from("<3f", d[b"DATA"]) if len(d.get(b"DATA", b"")) >= 12 else None
                    out.append({"ref": fid, "base": u32(d[b"NAME"]), "cell": cell, "world": world, "pos": pos,
                                "flags": flags})
            off += 24 + size

    go(24 + struct.unpack_from("<I", buf, 4)[0], len(buf), 0, 0)
    return out


def _bench_pins(path, bench_names, cells, extra=()):
    """The placed references of the named bench bases in the named cells: FormID, base and Z-up position."""
    recs = load(path, [b"ACTI", b"FURN", b"CELL"] + list(extra))
    names = edids(recs)
    bases = {f for f, n in names.items() if n in bench_names}
    by_cell = {}
    for ref in placements(path, bases):
        by_cell.setdefault(names.get(ref["cell"], f"{ref['cell']:08X}"), []).append(ref)
    for cell in cells:
        print(f"  {cell}:")
        for ref in by_cell.get(cell, []):
            x, y, z = ref["pos"]
            print(f"    {names[ref['base']]} ref {ref['ref']:08X} at ({x:.0f}, {y:.0f}, {z:.0f})")
    return by_cell


def fnv_pins():
    """crafting-fnv.sh: Goodsprings' workbench and reloading bench (grid -17,0) and the VCG03 campfire, a
    persistent reference of WastelandNV's persistent cell (its position puts it in grid -16,-5)."""
    by_cell = _bench_pins(f"{FNV}/FalloutNV.esm", {"WorkBench", "ReloadingBench", "VCG03CampfireCrafting03"},
                          ["000DAEB9"])
    for refs in by_cell.values():
        for ref in refs:
            if ref["ref"] == 0x000CDB95:
                print(f"  VCG03CampfireCrafting03 ref 000CDB95 at {tuple(round(v) for v in ref['pos'])}, "
                      f"cell {ref['cell']:08X}")


def fo3_pins():
    """crafting-fo3.sh: the schematic workbench (base `WorkBench`, script SchematicsWorkbenchScript) in
    Moira's shop."""
    _bench_pins(f"{FO3}/Fallout3.esm", {"WorkBench"}, ["MegatonCratersideSupply"])


def fo4_pins():
    """crafting-fo4.sh: the cooking stove, weapons workbench and armor workbench in the Railroad HQ, and the
    Bench Type (`FURN` `WBDT`, one byte in Fallout4.esm; xEdit: 5 Alchemy covers chemistry and cooking) of each."""
    pinned = {"WorkbenchCookingStove", "workbenchWeaponsB", "WorkbenchArmorA"}
    _bench_pins(f"{FO4}/Fallout4.esm", pinned, ["RailroadHQ01"])
    recs = load(f"{FO4}/Fallout4.esm", [b"FURN"])
    names = edids(recs)
    kinds = {0: "None", 1: "Create Object", 2: "Weapons", 5: "Alchemy", 7: "Armor", 8: "Power Armor", 9: "Robot Mod"}
    for _t, f, body in recs:
        wbdt = dict(subs(body)).get(b"WBDT")
        if names.get(f) in pinned and wbdt:
            print(f"  {names[f]} {f:08X}: WBDT {wbdt.hex()} = {kinds.get(wbdt[0], wbdt[0])} ({len(wbdt)} byte)")


SF_PIN_BENCHES = ("WorkbenchResearch", "WorkbenchResearchStation", "WorkbenchIndustrial", "WorkbenchArmor",
                  "WorkbenchWeapon")
SF_PIN_CELLS = ("POI064RedDevilHq01", "SettleHopeTech", "CityCydoniaMainLevel", "CityCydoniaMainLevel02")


def starfield_pins():
    """Starfield acceptance pins (#7667): the placed bench references per cell, and the recipe that
    `Equipment_Research_Backpack_01` unlocks. A REFR is placed in the cell whose GRUP (type 6, 8, 9 or 10)
    holds it; its base form is NAME; a recipe's research gate is a CTDA of function 874
    (IsResearchComplete) whose first parameter is the project."""
    path = f"{SF}/Starfield.esm"
    recs = load(path, [b"COBJ", b"RSPJ", b"FURN", b"CELL", b"OMOD", b"KYWD"])
    names = edids(recs)
    nm = lambda f: names.get(f, "%08X" % f)
    wanted = {f for f in names if names[f] in SF_PIN_BENCHES}
    project = next(f for f in names if names[f] == "Equipment_Research_Backpack_01")
    print(f"research project {nm(project)} {project:08X}")
    for _t, f, body in recs:
        if _t == b"COBJ":
            ctda = [x for t, x in subs(body) if t == b"CTDA" and func_of(x) == 874 and u32(x[12:16]) == project]
            if ctda:
                d = dict(subs(body))
                print(f"  recipe {nm(f)} {f:08X}: creates {nm(u32(d[b'CNAM']))}, bench {nm(u32(d[b'BNAM']))}, "
                      f"conditions {sum(1 for t, _ in subs(body) if t == b'CTDA')}, perks {len(d.get(b'RQPK', b'')) // 12}")
    placed = {}
    for ref in placements(path, wanted):
        placed.setdefault(ref["cell"], {}).setdefault(nm(ref["base"]), []).append(ref["ref"])
    cells = {nm(f): f for t, f, _ in recs if t == b"CELL"}
    for name in SF_PIN_CELLS:
        found = placed.get(cells[name], {})
        print(f"  {name} {cells[name]:08X}:", {k: [f"{r:08X}" for r in v] for k, v in sorted(found.items())} or "no bench")
    both = [n for c, d in placed.items() for n in [nm(c)]
            if ("WorkbenchResearch" in d or "WorkbenchResearchStation" in d) and "WorkbenchIndustrial" in d]
    print(f"  cells with a research and an industrial bench: {len(both)} of {len(placed)} cells with any pinned bench")


FO76_LEARN = {0: "picked up or by script", 1: "scrapping", 2: "ingested", 3: "known by default or when conditions are met",
              4: "plan", 5: "challenge"}


def fo76():
    """Fallout 76 COBJ, decoded against xEdit's wbDefinitionsFO76.pas (the commit the PRD pins):
    REPM repair method u8, LRNM learn method u8, DNAM {priority f32, created count u16, 2 unused},
    GNAM learn-recipe-from form, FVPA components {form, count u32, curve table form (v152+)}."""
    recs = load(f"{FO76}/SeventySix.esm", [b"COBJ", b"CMPO", b"OMOD"])
    kinds = Counter(t.decode() for t, _, _ in recs)
    sub, learn, repair, counts, recf, fvpa, funcs = Counter(), Counter(), Counter(), Counter(), Counter(), Counter(), Counter()
    plan_without_source = no_bench = 0
    for t, _f, body in recs:
        if t != b"COBJ":
            continue
        s = subs(body)
        d = dict(s)
        sub.update(tag.decode("latin1") for tag, _ in s)
        if b"LRNM" in d:
            learn[d[b"LRNM"][0]] += 1
            plan_without_source += d[b"LRNM"][0] == 4 and b"GNAM" not in d
        if b"REPM" in d:
            repair[d[b"REPM"][0]] += 1
        if b"DNAM" in d and len(d[b"DNAM"]) >= 6:
            counts[struct.unpack_from("<H", d[b"DNAM"], 4)[0]] += 1
        if b"RECF" in d:
            recf[d[b"RECF"].hex()] += 1
        if b"FVPA" in d:
            fvpa[len(d[b"FVPA"]) % 12 == 0 and "12-byte rows" or "other"] += 1
        no_bench += b"BNAM" not in d or u32(d[b"BNAM"]) == 0
        for tag, x in s:
            if tag == b"CTDA":
                funcs[func_of(x)] += 1
    print(f"SeventySix.esm: COBJ {kinds['COBJ']}, CMPO {kinds['CMPO']}, OMOD {kinds['OMOD']}")
    print("  COBJ sub-records (all):", dict(sub.most_common()))
    print("  LRNM learn method:", {f"{k} {FO76_LEARN.get(k, '?')}": v for k, v in sorted(learn.items())})
    print(f"  LRNM plan (4) without a GNAM source: {plan_without_source}")
    print("  REPM repair method:", dict(sorted(repair.items())))
    print("  DNAM created count (top):", dict(counts.most_common(6)))
    print("  RECF bytes (all):", dict(recf.most_common()))
    print("  FVPA layout:", dict(fvpa), "| no workbench keyword (absent or NULL):", no_bench)
    print("  condition functions (index: conditions), top 8:", dict(funcs.most_common(8)))


def hashes():
    paths = [f"{SE}/Skyrim.esm", f"{LE}/Skyrim.esm"] + [f"{FNV}/{m}" for m in FNV_MASTERS] + [
        f"{FO3}/Fallout3.esm", f"{FO4}/Fallout4.esm", f"{SF}/Starfield.esm", f"{FO76}/SeventySix.esm"]
    for p in paths:
        if os.path.exists(p):
            h = hashlib.sha256()
            with open(p, "rb") as f:
                for chunk in iter(lambda: f.read(1 << 22), b""):
                    h.update(chunk)
            print(f"{h.hexdigest()[:16]}  {os.path.getsize(p):>11d}  {os.path.basename(os.path.dirname(os.path.dirname(p)))}/{os.path.basename(p)}"
                  if os.path.basename(p) != "Skyrim.esm" else
                  f"{h.hexdigest()[:16]}  {os.path.getsize(p):>11d}  {'Skyrim LE' if p.startswith(LE) else 'Skyrim SE'}/Skyrim.esm")


JOBS = {"skyrim": skyrim, "le-vs-se": le_vs_se, "fnv": fnv, "fnv-stats": fnv_stats, "fo3": fo3, "fo4": fo4, "fo4-omod": fo4_omod, "fo4-xp": fo4_xp,
        "fo4-xp-fit": fo4_xp_fit, "fo4-stats": fo4_stats,
        "starfield": starfield, "starfield-perks": starfield_perks, "fo76": fo76, "hash": hashes,
        "fnv-pins": fnv_pins, "fo3-pins": fo3_pins, "fo4-pins": fo4_pins, "starfield-pins": starfield_pins}

if __name__ == "__main__":
    pick = sys.argv[1] if len(sys.argv) > 1 else "all"
    if pick != "all" and pick not in JOBS:
        sys.exit(f"unknown job {pick!r}; one of {', '.join(JOBS)} or all")
    for name, job in JOBS.items():
        if pick in ("all", name):
            print(f"== {name}")
            job()
