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
mesh parsed. Signal names S1 to S12 are those of PRD §3.1. A *classed* shape
carries S1, S5, S6, S9, S11 or S12, before the overrule of HAIR-CLS-011. Counts are per shape in an archive, not per
placed actor.

### Coverage

| Game | Meshes parsed | Classed shapes | Classed models | of which FaceGen | Signals that class |
|---|---|---|---|---|---|
| Fallout: New Vegas | 20,691 | 159 | 92 | 2 | S6 |
| Fallout 3 | 17,172 | 158 | 90 | 2 | S6 |
| Oblivion | 9,537 | 52 | 51 | 0 | S12 |
| Skyrim SE | 32,709 | 10,817 | 3,485 | 3,042 | S1 |
| Skyrim LE (base game only) | 22,466 | 8,748 | 2,897 | 2,462 | S1 |
| Fallout 4 | 235,082 | 3,335 | 1,699 | 1,235 | S1, S5, S11 |
| Starfield | 108,816 | 0 | 0 | 0 | none in the meshes |

Starfield material files and the material database were not read, so S10
stays open.

### Models a hair record names

| Game | Record | Models | with a class signal |
|---|---|---|---|
| Fallout: New Vegas | `HAIR` | 61 | 61 |
| Fallout 3 | `HAIR` | 61 | 61 |
| Oblivion | `HAIR` | 57 | 45 |
| Skyrim SE | `HDPT` type 3 (hair) | 189 | 171 |
| Skyrim SE | `HDPT` type 4 (facial hair) | 50 | 50 |
| Skyrim SE | `HDPT` type 6 (eyebrows) | 4 | 2 |
| Skyrim LE | `HDPT` types 3 / 4 / 6 | 187 / 50 / 4 | 169 / 50 / 2 |
| Fallout 4 | `HDPT` type 3 | 91 | 67 |
| Fallout 4 | `HDPT` type 4 | 42 | 3 |

Every model a record names was found in the archives. The Fallout 4 masters
hold no `HDPT` of type 5 or 6; their type 3 models all sit in `hair` folders
and type 4 in `beards`. That is consistent with Skyrim's numbering but is not
the xEdit check PRD S7 asks for.

### Alpha state as authored

`NiAlphaProperty` bits on classed shapes, before the importer's own rules. Every one of these shapes writes depth.

| Game | Shapes | test only | blend only | test and blend | neither |
|---|---|---|---|---|---|
| Fallout: New Vegas | 159 | 0 | 107 | 52 | 0 |
| Fallout 3 | 158 | 0 | 105 | 53 | 0 |
| Oblivion | 52 | 0 | 2 | 49 | 1 |
| Skyrim SE | 10,817 | 3,400 | 6,889 | 500 | 28 |
| Skyrim LE | 8,748 | 2,756 | 5,559 | 406 | 27 |
| Fallout 4 | 3,335 | 1,204 | 1,396 | 607 | 128 |

Fallout 4 material files carry their own alpha state, which this table does
not include. A shape with both test and blend is imported today as a cut-out
with no soft edge (PRD P9).

### Findings behind PRD revision 7

The rules drawn from these are in the PRD (revision 7, approved 2026-12-05).

1. **Fallout 4: S1 is not reliable on its own.** 133 shapes in 100
   architecture, crate and power-armour models carry shader type 6 while the
   material file they name has `bHair` off (six material files, mostly
   high-tech metal panels). Letting that file overrule S1 and S11
   (HAIR-CLS-011) removes them. It also drops three hair shapes that no
   head-part record loads (two in `hairlong03` / `hairlong05`, one on a load
   screen). Two effect example meshes carry S1 with no material file.
2. **Oblivion authors a signal the first PRD missed.** 52 shapes in 51 models
   name their `NiMaterialProperty` `Hair` (S12), 45 of the 57 `HAIR` models
   among them. Of the other 12, six are Argonian spikes, fins, ridges and
   spines, and six are Khajiit manes whose material is named `skin`.
3. **A hair record does not mean hair.** Oblivion's `HAIR` records also name
   the Argonian parts, a blindfold and headbands, and their `DATA` flags do
   not separate them. On Skyrim the 18 type 3 head parts without S1 are
   Argonian horns, and the two type 6 parts are Argonian brows (LE agrees).
4. **Fallout 4 needs the record.** 24 of 91 type 3 and 39 of 42 type 4 models
   have no class signal; their names are all hair or beard names, and the
   beard material files have `bHair` off.
5. **Fallout 4 FaceGen shapes can be linked to their head part.** Of 4,086
   hair- or beard-named FaceGen shapes, 2,795 carry S1 or S11 and 1,291 carry
   neither, with no material file for S5. All 4,086 names equal, exactly, the
   editor ID of a type 3 or 4 head part or of a part one lists in `HNAM`
   (the 1,291: 346 type 3, 485 type 4, 152 and 308 extras of each). The match
   was against every head part in the masters, not each NPC's own list.
6. **Skyrim: S1 also marks shapes not named as hair.** 28 Khajiit earring
   shapes use the long-hair texture, and 2 shapes of a Stalhrim load-screen
   model use hair and beard textures. 3 Falmer cuirass shapes use the cuirass
   texture. None was looked at on screen.

### Verify items

| Item | Finding |
|---|---|
| S5 / S11 / S1 agreement (FO4) | They do not agree. Hair assets mostly carry S5 alone (345 shapes); FaceGen hair carries S11, with S1 on 1,765 and without it on 1,030 |
| S9 (Oblivion) | No `HairShaderProperty` block in any censused mesh of any game. Oblivion's signal is S12 |
| HAIR-CLS-007 (creature fur) | Only Oblivion: S12 on zombie hair and the land dreugh's tail fin |
| HAIR-CLS-010 (overlap) | No classed shape also carries a skin or eye signal |
| S10 (Starfield) | Open: material data not read |
| S7 (FO4 `PNAM` numbering) | Open: needs the xEdit definitions. The data agrees with Skyrim's: type 3 models sit in `hair` folders, type 4 in `beards`, and there is no type 5 or 6 |
| HAIR-CLS-013 | Open: match against each NPC's own part list |

### Limits of the method

- S5 is read from the named material file only, not through its template.
  25 Fallout 4 material files were not found in the archives given.
- Depth write comes from the imported shape of the same name, without the
  material-file merge.
- "Hair- or beard-named" matches words in the mesh path and shape name. It is
  the census denominator, never a classification input (HAIR-CLS-006).
- Whether today's build tints the Fallout 4 architecture of finding 1 as hair
  was not checked on screen.
- Textures and head-part names are printed for reading rows by hand and for
  testing the identity link. Neither sets a class.
