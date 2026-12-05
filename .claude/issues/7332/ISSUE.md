# #7332: Music doc: Oblivion/FO3 music rules rest on executable traces (owner decision)

**State**: OPEN · **Labels**: documentation low game:oblivion audio 

**Severity**: LOW · **Domain**: audio (music) · **Kind**: provenance, **needs owner decisions**

## Problem
`docs/engine/music.md` §3 (the Location layer), §4 (the Script layer) and §5 (Battle and stings) state Oblivion's and Fallout 3's music rules from executable traces. The doc has 25 addresses, for example:
- "The Oblivion order is `Oblivion.exe`'s (#6903)", and `GetMusicType` at `0x4cad00`.
- The folder switch at `0x6a8e80`.
- `StreamMusic` run at `0x509610`.
- The battle fade in the music update at `0x8e2fe0`.
- The cell-change handlers.

Under the owner's 2026-11-20 rule, no rule is sourced from a decoded executable. Each rule must cite a documented source or be declared an engine choice. #7310 set the pattern: align with the nearest documented rule, or keep the behaviour and label it.

## What the documented sources cover (local dumps)
- CS *StreamMusic*:
  - the keyword forms (Public / Explore / Dungeon / Battle / Random) and the quoted-path form;
  - "At the end of the file, a new random music will be chosen according to the current location";
  - a missing file restarts the current song;
  - in a Default-type cell it only restarts the current track;
  - it "will also not override combat music";
  - the path is relative to the game folder.
- CS *GetCellMusicType* / *SetCellMusicType* (OBSE): the music types 0 Default, 1 Public, 2 Dungeon.
- Not covered by any source found: the cell / region / worldspace lookup order, the default-music fallback, the 1.7 s transition, the battle trigger and its fade, the stings, and Fallout 3's equivalents.

## Decision needed (per rule)
For each executable-only rule in §3 to §5, choose one:
- (a) align it with a documented rule;
- (b) keep it and declare it an engine choice;
- (c) re-source it from another documented source.

Owner review needed. No code change until then.

Related: #7310 (the pattern), #6903 (where the order was decoded), #7331 (the same cleanup on the skill-use path).


---

## Owner decisions (2026-12-05)

- Unsourced rules (source order, missing folder silent, instant cell change, stream into its
  own category, Battle ending scripted music, sting side effects): keep, label engine choice.
- `StreamMusic` quoted path: follow the CS wiki (the place's music is chosen again).
- `StreamMusic Random`: one in three.
- Align with the documented behaviour: a missing file restarts the song, a Default cell
  refuses a stream, Fallout 3 reads a region's music type.

Not covered: `music.md` §7 timing values still cite the executables (outside §3-§5).
