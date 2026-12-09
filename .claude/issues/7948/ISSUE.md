# #7948 — FO3/FNV interiors: make the white 'outside' behind windows transparent, keeping the glass's dirt alpha

Labels: medium, enhancement, renderer, nifal, shaders, game:fnv, game:fo3

## What we want

In Fallout 3 and New Vegas **interiors**, the white "outside" seen through a window should be treated as transparent, so the window shows the real outdoors, with the glass drawn over it at its proper alpha so the dirt stays.

## How the white is authored

Many window meshes have a flat two-triangle card behind the pane: opaque, white emissive, and either untextured or textured plain white. Window meshes in `Fallout - Meshes.bsa` that carry one:

**New Vegas (15)**

| Meshes | Card | Pane texture |
|---|---|---|
| `dungeons\nv_goodsprings\*window*` (6), `architecture\goodsprings\nv_genstorewindow` | `architecture\barracks\white.dds` (16×16, pure white) | e.g. `architecture\goodsprings\nv_storeglass.dds` |
| `dungeons\nv_ushome\*window*` (6) | untextured, or `white.dds` (`ushomrmcornerwindow02`) | e.g. `architecture\generic\apartmentpre01gla.dds` |
| `architecture\jacobstown\jtownlodge_window` | untextured | `architecture\jacobstown\jtownwindow.dds` |
| `architecture\suburban\interior\subrmwindowseperate01_glows` | untextured | untextured blended shape |

**Fallout 3 (2):** `dungeons\office\room\officermwindowbmid02` and `...bmidlit02`: shape `FXSquareWhiteSky`, `effects\fxwhite.dds`.

This census only read NIFs with `window` in the file name, so it is a floor, not the full list. Fallout 3 in particular is likely to have windows built another way (for example, other office windows have a view painted into an opaque shape with a glow map). Vault windows look into other rooms rather than outdoors and should not be swept up.

## Why the engine's window portal does not already do this

`triangle.frag` has a portal branch for architectural glass: if a ray cast through the pane escapes the cell, it shows the exterior sky behind the glass. Two things stop it on these meshes:

1. **The card is geometry.** The portal ray hits it a few units behind the pane, so the surface is demoted to ordinary glass and the card is what you see.
2. **The alpha gate is too narrow for dirty glass.** The branch needs texture alpha between 0.02 and 0.5. In `nv_storeglass.dds`, 62 % of texels are at 0.5 or higher (mean 0.64), so most of that pane never takes the portal path even with the card gone.

## Notes for whoever picks this up

- Identify the card at the NIFAL import / translate boundary and hand the renderer a canonical fact; no per-game branch in shaders.
- The card is also in the ray-traced scene, so check what it blocks (sun, sky) and what it currently lights (it is a white emitter). Removing it should not leave the room darker than the real outdoors would.
- Decide how pane alpha maps to dirt coverage over the sky, replacing the 0.02–0.5 window test for these panes.
- Size it first: if it reaches the PRD gate (`docs/prd/README.md`), it needs a PRD before implementation.

Related: #4832 and #4950 (portal ray and sky sampling), #7767 (blended surfaces ignoring texture alpha).

Not checked in a running engine for this write-up: the lists and alpha figures come from the shipped meshes and textures, and the portal behaviour from the shader source.

## Completeness Checks
- [ ] **SIBLING**: Census extended beyond `*window*` file names, for both games
- [ ] **CANONICAL-BOUNDARY**: Card detection stays at the parser → canonical boundary
- [ ] **TESTS**: Real-data test that the listed cards are recognised and vault windows are not
- [ ] **VISUAL**: Before/after capture in at least one FNV and one FO3 interior, day and night
