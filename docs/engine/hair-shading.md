# Hair shading

The design for [PRD hair-shading](../prd/hair-shading.md) (M57, tracking
#7773). Phase 0 (#7774) is under way: **only the signal census is written**.
The classification rules, the edge method, the shadow rule, the fibre model
and the derived inputs are not designed yet.

## Signal census (2026-12-05)

Reproduce with `byroredux/examples/hair_signal_census.rs`:

```bash
cargo run --release -p byroredux --example hair_signal_census -- \
    --esm <Master.esm>... --materials <materials.ba2>... <meshes.bsa|.ba2>...
```

Inputs: base game and official DLC archives and masters of the installed
copies, no mods. Fallout 4 also reads `Fallout4 - MeshesExtra.ba2`. Every
mesh parsed. Signal names S1 to S11 are those of PRD §3.1. A *classed* shape
carries S1, S5, S6, S9 or S11. Counts are per shape in an archive, not per
placed actor.

### Coverage

| Game | Meshes parsed | Classed shapes | Classed models | of which FaceGen | Signals that class |
|---|---|---|---|---|---|
| Fallout: New Vegas | 20,691 | 159 | 92 | 2 | S6 |
| Fallout 3 | 17,172 | 158 | 90 | 2 | S6 |
| Oblivion | 9,537 | 0 | 0 | 0 | none |
| Skyrim SE | 32,709 | 10,817 | 3,485 | 3,042 | S1 |
| Fallout 4 | 235,082 | 3,335 | 1,699 | 1,235 | S1, S5, S11 |
| Starfield | 108,816 | 0 | 0 | 0 | none in the meshes |

Starfield material files and the material database were not read, so S10
stays open.

### Models a hair record names

| Game | Record | Models | with a class signal |
|---|---|---|---|
| Fallout: New Vegas | `HAIR` | 61 | 61 |
| Fallout 3 | `HAIR` | 61 | 61 |
| Oblivion | `HAIR` | 57 | 0 |
| Skyrim SE | `HDPT` type 3 (hair) | 189 | 171 |
| Skyrim SE | `HDPT` type 4 (facial hair) | 50 | 50 |
| Skyrim SE | `HDPT` type 6 (eyebrows) | 4 | 2 |
| Fallout 4 | `HDPT` type 3 | 91 | 67 |
| Fallout 4 | `HDPT` type 4 | 42 | 3 |

Every model a record names was found in the archives. The Fallout 4 masters
hold no `HDPT` of type 5 or 6; their type 3 models all sit in `hair` folders
and type 4 in `beards`. That is consistent with Skyrim's numbering but is not
the xEdit check PRD S7 asks for.

### Alpha state as authored

`NiAlphaProperty` bits on classed shapes (for Oblivion, on `HAIR` models),
before the importer's own rules. Every one of these shapes writes depth.

| Game | Shapes | test only | blend only | test and blend | neither |
|---|---|---|---|---|---|
| Fallout: New Vegas | 159 | 0 | 107 | 52 | 0 |
| Fallout 3 | 158 | 0 | 105 | 53 | 0 |
| Oblivion | 57 | 6 | 7 | 44 | 0 |
| Skyrim SE | 10,817 | 3,400 | 6,889 | 500 | 28 |
| Fallout 4 | 3,335 | 1,204 | 1,396 | 607 | 128 |

Fallout 4 material files carry their own alpha state, which this table does
not include. A shape with both test and blend is imported today as a cut-out
with no soft edge (PRD P9).

### What the census contradicts

These need a PRD revision before Phase 1 builds on them. None is decided.

1. **Fallout 4: S1 is not reliable on its own** (HAIR-CLS-002). 133 shapes in
   100 architecture, crate and power-armour models carry shader type 6 while
   the material file they name has `bHair` off (six material files, mostly
   high-tech metal panels). Where a material file is named it has to decide;
   S1 can speak only where there is none. Two effect example meshes carry S1
   with no material file.
2. **Skyrim: S1 also marks shapes whose names are not hair.** 28 Khajiit earring
   shapes, 3 Falmer cuirass shapes and 2 shapes of a Stalhrim load-screen
   model carry it. They have not been looked at on screen, so some may hold fur
   or hair cards. Acceptance A2 asks for no false classification.
3. **Skyrim: the record source would class horns as hair** (HAIR-CLS-005,
   Q3). The 18 type 3 models with no signal are Argonian horns, and the two
   type 6 models are Argonian brows.
4. **Fallout 4 FaceGen heads lack the signal on many shapes** (PRD S7,
   HAIR-CLS-005). Of 4,086 hair- or beard-named FaceGen shapes, 2,795 carry
   S1 or S11 and 1,291 carry neither, with no material file for S5. The PRD
   says these shapes can rely on the signals alone.
5. **Fallout 4 beards mostly have no signal.** 39 of 42 type 4 models, and 24
   of 91 type 3 models.

### Verify items

| Item | Finding |
|---|---|
| S5 / S11 / S1 agreement (FO4) | They do not agree. Hair assets mostly carry S5 alone (345 shapes); FaceGen hair carries S11, with S1 on 1,765 and without it on 1,030 |
| S9, HAIR-CLS-005 (Oblivion) | No `HairShaderProperty` block in any mesh of any game. Oblivion hair carries no signal; the `HAIR` record is the only source |
| HAIR-CLS-007 (creature fur) | No creature mesh carries a class signal in any game |
| HAIR-CLS-010 (overlap) | No classed shape also carries a skin or eye signal |
| S10 (Starfield) | Open: material data not read |
| S7 (FO4 `PNAM` numbering) | Open: needs the xEdit definitions |

### Limits of the method

- S5 is read from the named material file only, not through its template.
  25 Fallout 4 material files were not found in the archives given.
- Depth write comes from the imported shape of the same name, without the
  material-file merge.
- "Hair- or beard-named" matches words in the mesh path and shape name. It is
  the census denominator, never a classification input (HAIR-CLS-006).
- Whether today's build tints the Fallout 4 architecture of item 1 as hair was
  not checked on screen.
