#!/usr/bin/env python3
"""Re-check the FO3 / FNV hair tint against the shader packages of an installed game.

PRD hair-shading §6 row 2. `fallout_hair_tint_factor` states that the shipped
HairTint pixel shaders compute `2 * lerp(0.5, HairTint, vertexColour.g)`. This
reads every package of the given `Data/Shaders` folders, runs the few
instructions that consume the `HairTint` constant with sample inputs and compares
the result with that formula. It prints counts only: no shader code.

The bytecode layout is the documented Direct3D 9 token format.

  python3 scripts/hair-tint-shader-check.py "<game>/Data/Shaders" ...
"""
import random
import struct
import sys
from pathlib import Path

ADD, MOV, MAD, DEF, DCL, COMMENT = 2, 1, 4, 81, 31, 0xFFFE
TEMP, INPUT, CONST, COLOUR_OUT, OUTPUT = 0, 1, 2, 5, 6
USAGE_COLOUR = 10


def shaders(path):
    data = path.read_bytes()
    _, count, _ = struct.unpack_from("<III", data)
    offset = 12
    for _ in range(count):
        name = data[offset:offset + 256].split(b"\0")[0].decode("latin1")
        (length,) = struct.unpack_from("<I", data, offset + 256)
        offset += 260
        yield name, data[offset:offset + length]
        offset += length


def register(token):
    return ((token >> 28) & 7) | ((token >> 8) & 0x18), token & 0x7FF


def parse(blob):
    """(constant name -> register index, [(opcode, argument tokens)])."""
    tokens = struct.unpack(f"<{len(blob) // 4}I", blob)
    names, code, i = {}, [], 1
    while i < len(tokens) and tokens[i] != 0x0000FFFF:
        opcode = tokens[i] & 0xFFFF
        if opcode == COMMENT:
            length = (tokens[i] >> 16) & 0x7FFF
            body = blob[4 * (i + 1):4 * (i + 1 + length)]
            if body[:4] == b"CTAB":
                table = body[4:]
                count, start = struct.unpack_from("<II", table, 12)
                for k in range(count):
                    name, _, index = struct.unpack_from("<IHH", table, start + 20 * k)
                    names[table[name:table.index(b"\0", name)].decode()] = index
        else:
            length = (tokens[i] >> 24) & 15
            code.append((opcode, tokens[i + 1:i + 1 + length]))
        i += 1 + length
    return names, code


def read(token, registers):
    value = registers[register(token)]
    swizzled = [value[(token >> (16 + 2 * k)) & 3] for k in range(4)]
    modifier = (token >> 24) & 15
    if modifier not in (0, 1):
        raise ValueError(f"source modifier {modifier}")
    return [-v for v in swizzled] if modifier else swizzled


def written(destination, new, old):
    """A register after a write of `new` through the destination token's mask."""
    mask = (destination >> 16) & 15
    return [new[k] if mask >> k & 1 else old[k] for k in range(4)]


def defined(code):
    return {register(args[0]): list(struct.unpack("<4f", struct.pack("<4I", *args[1:])))
            for opcode, args in code if opcode == DEF}


def tint_matches(blob, samples=64):
    """True when the instructions consuming HairTint give the stated formula."""
    names, code = parse(blob)
    tint = (CONST, names["HairTint"])
    uses = [k for k, (op, args) in enumerate(code)
            if op not in (DEF, DCL) and any(register(a) == tint for a in args[1:])]
    if len(uses) != 1:
        return False
    start = uses[0]
    if [op for op, _ in code[start:start + 2]] != [ADD, MAD]:
        return False
    blend = register(code[start + 1][1][0])
    # The next write of the blend must be its doubling. Some shader model 3 variants
    # read the undoubled blend first, for a second term of their own.
    doubling = next((c for c in code[start + 2:] if c[1] and register(c[1][0]) == blend), None)
    if doubling is None or doubling[0] != ADD or any(register(a) != blend for a in doubling[1][1:]):
        return False
    steps = code[start:start + 2] + [doubling]
    # Shader model 3 declares which input holds the vertex colour; before it, v0 does.
    declared = [register(args[1]) for op, args in code
                if op == DCL and args[0] & 31 == USAGE_COLOUR and register(args[1])[0] == INPUT]
    colour_input = declared[0] if declared else (INPUT, 0)
    # Values of constant moves made before the tint (the -0.5 arrives that way).
    base = defined(code)
    for opcode, args in code[:start]:
        if not args or opcode in (DEF, DCL) or register(args[0])[0] != TEMP:
            continue
        old = base.get(register(args[0]), [None] * 4)
        new = read(args[1], base) if opcode == MOV and register(args[1]) in base else [None] * 4
        base[register(args[0])] = written(args[0], new, old)
    # The tint's three channels may sit in any components of the result (xyw, a
    # reversed yzw, ...): follow the swizzle that read the constant.
    token = next(a for a in code[start][1][1:] if register(a) == tint)
    mask = (doubling[1][0] >> 16) & 15
    channels = [(k, (token >> (16 + 2 * k)) & 3) for k in range(4) if mask >> k & 1]
    if {channel for _, channel in channels} != {0, 1, 2}:
        return False
    rng = random.Random(7774)
    for _ in range(samples):
        colour = [rng.random() for _ in range(4)]
        vertex = [rng.random() for _ in range(4)]
        registers = dict(base)
        registers[tint] = colour
        registers[colour_input] = vertex
        for opcode, args in steps:
            source = [read(a, registers) for a in args[1:]]
            if opcode == ADD:
                result = [None if None in (a, b) else a + b for a, b in zip(*source)]
            else:
                result = [None if None in (a, b, c) else a * b + c for a, b, c in zip(*source)]
            old = registers.get(register(args[0]), [None] * 4)
            registers[register(args[0])] = written(args[0], result, old)
        for component, channel in channels:
            want = 2 * (0.5 + vertex[1] * (colour[channel] - 0.5))
            got = registers[blend][component]
            if got is None or abs(got - want) > 1e-6:
                return False
    return True


def colour_source(blob):
    """What a vertex shader puts in the colour register the pixel shader reads."""
    _, code = parse(blob)
    colour_inputs = {register(args[1]) for op, args in code
                     if op == DCL and args[0] & 31 == USAGE_COLOUR and register(args[1])[0] == INPUT}
    constants = defined(code)
    # Shader model 3 declares its colour output; before it, the colour register is fixed.
    outputs = {register(args[1]) for op, args in code
               if op == DCL and args[0] & 31 == USAGE_COLOUR and register(args[1])[0] == OUTPUT}
    outputs.add((COLOUR_OUT, 0))
    for opcode, args in code:
        if opcode == MOV and register(args[0]) in outputs:
            source = register(args[1])
            if source in colour_inputs:
                return "vertex colour"
            if source in constants and read(args[1], constants)[1] == 1.0:
                return "constant 1"
            return "something else"
    return None


def main():
    if len(sys.argv) < 2:
        sys.exit(__doc__)
    for folder in map(Path, sys.argv[1:]):
        print(folder)
        for package in sorted(folder.glob("*.sdp")):
            pixel, vertex = [], {}
            for name, blob in shaders(package):
                if name.endswith(".pso") and b"HairTint" in blob:
                    pixel.append(tint_matches(blob))
                # The lighting families the HairTint pixel shaders are numbered in.
                if name.endswith(".vso") and name[:3] == "SM3" and name[3:6].isdigit() and int(name[3:6]) <= 15:
                    kind = colour_source(blob)
                    vertex[kind] = vertex.get(kind, 0) + 1
            counts = ", ".join(f"{n} {kind}" for kind, n in sorted(vertex.items(), key=str) if kind)
            print(f"  {package.name}: {sum(pixel)}/{len(pixel)} HairTint pixel shaders match; "
                  f"vertex shaders 000-015: {counts or 'none write the colour'}")


if __name__ == "__main__":
    main()
