#!/usr/bin/env python3
"""Genera las anchuras de rust/core/src/unicode_tables.rs y los trazos de BoxTable.swift con unicodedata."""
import unicodedata as u, re, os
root = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "Sources")

def width(c):
    ch, cat = chr(c), u.category(chr(c))
    if c == 0xAD: return 1
    if cat in ("Mn", "Me", "Cf") or 0x1160 <= c <= 0x11FF or 0xD7B0 <= c <= 0xD7FF: return 0
    if u.east_asian_width(ch) in "WF": return 2
    if 0x20000 <= c <= 0x3FFFD: return 2
    return 1

def ranges(w):
    out, start = [], None
    for c in range(0xA0, 0x110001):
        hit = c < 0x110000 and not 0xD800 <= c < 0xE000 and width(c) == w
        if hit and start is None: start = c
        if not hit and start is not None: out += [start, c - 1]; start = None
    return out

def fmt(v):
    s = ["0x%X" % x for x in v]
    return ",\n".join("    " + ", ".join(s[i:i+12]) for i in range(0, len(s), 12))

def table(name, v):
    p = ["(0x%x, 0x%x)" % x for x in zip(v[::2], v[1::2])]
    return "#[rustfmt::skip]\npub const %s: &[(u32, u32)] = &[\n" % name + "".join("    " + ", ".join(p[i:i+6]) + ",\n" for i in range(0, len(p), 6)) + "];\n"

# Las tablas de emoji del mismo archivo salen de Tools/gen_emoji.swift y se conservan.
path = root + "/../rust/core/src/unicode_tables.rs"
emoji = open(path).read(); emoji = emoji[emoji.index("#[rustfmt::skip]\npub const EMOJI:"):]
with open(path, "w") as f:
    f.write("// Anchuras: Tools/gen_unicode.py. Emoji: Tools/gen_emoji.swift. No editar.\n"
            + table("ZERO_WIDTH", ranges(0)) + table("WIDE", ranges(2)) + emoji)

# Trazos: 2 bits por brazo (arriba, derecha, abajo, izquierda); 1 fino, 2 grueso, 3 doble.
SHIFT = {"UP": [0], "RIGHT": [2], "DOWN": [4], "LEFT": [6], "VERTICAL": [0, 4], "HORIZONTAL": [2, 6]}
W = {"LIGHT": 1, "HEAVY": 2, "DOUBLE": 3, "SINGLE": 1}
vals = []
for c in range(0x2500, 0x2580):
    words = u.name(chr(c)).replace("BOX DRAWINGS ", "").split()
    if "DIAGONAL" in words or "ARC" in words: vals.append(0); continue
    v, done = 0, {}
    # Agrupa cada "AND": el peso puede ir antes o después de las direcciones.
    base = next((W[w] for w in words if w in W), 1)
    for part in " ".join(words).split(" AND "):
        ws = part.split()
        weight = next((W[w] for w in ws if w in W), None)
        for w in ws:
            for s in SHIFT.get(w, []): done[s] = weight if weight else base
    for s, w in done.items(): v |= w << s
    vals.append(v)
with open(root + "/antTerm/BoxTable.swift", "w") as f:
    f.write("// Generado por Tools/gen_unicode.py. Brazos de U+2500…U+257F, 2 bits cada uno.\n"
            "let boxArms: [UInt8] = [\n" + fmt(vals) + "\n]\n")
