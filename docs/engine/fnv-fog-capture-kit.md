# Original-engine fog captures (VLM-HF-001, #7428)

The engine fits authored fog as `saturate((d - near) / (far - near))^power`
([EXAL §3.3](exal.md#33-engine-choice-fog-curve-and-distance-metric-vlm-hf-001)). The GECK documents the
direction of the power, not the formula. This kit measures what Fallout: New Vegas itself draws. Captures
from ByroRedux cannot answer the question, because they only show ByroRedux's own formula.

## What it builds

`python3 scripts/fnv-fog-kit.py build` writes `target/fnv-fog-kit/ByroFogKit.esp`: nine interior cells,
`FogKit00` to `FogKit08`. Each holds the same eight closed doors at fixed distances (800 to 4500 units)
against black, and a short row of small doors above them that encodes the cell number.

| Cells | Ambient light | Near / far / power | Purpose |
|---|---|---|---|
| `FogKit00`–`03` | 100, 75, 50, 25 % | no fog | Measures how the display maps light to pixels |
| `FogKit04` | 100 % | 1000 / 4000 / 1 | Base |
| `FogKit05`, `06` | 100 % | power 0.5, power 2 | Role of the power |
| `FogKit07` | 100 % | near 2000 | Role of the near distance |
| `FogKit08` | 100 % | far 6000 | Role of the far distance |

The fog is black, so a door keeps the share `1 - fog` of its unfogged light.

## Capture

1. Copy `ByroFogKit.esp` into the game's `Data` folder and enable it under *Data Files* in the launcher.
   Disable other mods and any ENB or ReShade.
2. Check that `Fallout.ini` has `bAllowScreenShot=1` under `[Display]`. *PrtScn* then writes
   `ScreenShot<n>.bmp` into the game folder.
3. Load any save. Open the console and type `tcl` **first**: the cells have no floor.
4. For each cell from `00` to `08`: `coc FogKit00`, close the console, wait about five seconds, press
   *PrtScn*. Do not move the mouse or walk; `coc` resets the view. `tm` hides the HUD but is not needed.
5. Move the nine screenshots into an empty folder. Their order does not matter, since each shows its cell
   number. A later retake of a cell replaces the earlier one.

## Analyse

```bash
python3 scripts/fnv-fog-kit.py analyze <folder>
```

It reads the fog fraction on each door in each fog cell and ranks six formulas over three distance
measures (radial distance, view depth, clip-space length). The `VERDICT` line says one of:

- **follows the engine's form** — the roles of near, far and power are confirmed;
- **follows another formula** — correct the fit and VLM-HF-001 to the one named;
- **none / inconclusive** — nothing is confirmed. The line gives the reason.

An exposure change between captures means the game's HDR adaptation is moving. Set
`bDoHighDynamicRange=0` under `[BlurShaderHDR]`, or `bImageSpaceEffects=0` under `[Display]`, and take all
nine again.

Record the screenshots' values and the program's output on #7428.

`python3 scripts/fnv-fog-kit.py selftest` draws synthetic captures that follow a chosen formula and checks
that `analyze` recovers it.

## Limits

- The plugin has been loaded by ByroRedux, **not yet by Fallout: New Vegas**. If the game rejects it or the
  view is wrong, report that instead of working round it.
- It sets fog through interior cell lighting (`XCLL`), which removes the sky, sun and clock. #7428 also
  names a pinned weather and hour: weather fog (`WTHR` `FNAM`) is not captured here. ByroRedux fits both
  with one formula; that the original treats both alike is assumed, not measured.
