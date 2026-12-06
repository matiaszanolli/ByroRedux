## What

#7780 (commit 9f083d5f3) makes NPC hair take the HAIR record's `ICON` texture when the hair NIF's own base texture is in no archive. Two Oblivion records are not covered by that rule, and the FO3/FNV records that differ are unproven.

## Oblivion: texture exists but the UVs are authored for the record's texture

Measured on vanilla data (fraction of mesh vertices whose UV lands on an opaque texel):

| Record | NIF texture | on ICON texture | on NIF texture |
|---|---|---|---|
| KhajiitEarrings | `characters\hair\grey.dds` | 1.00 | 0.24 |
| KhajiitJeweled | `characters\hair\grey.dds` | 0.81 | 0.38 |

`KhajiitEarrings` UVs are [0.52,0.51]-[0.77,0.75], the jewel region of `Characters\Hair\Khajiit.dds` (ICON). The NIF names a plain hair texture that exists, so the missing-texture rule skips both. They spawn with the wrong region of the wrong texture.

## FO3 / FNV: 7 records differ, evidence not decisive

FemaleC, HairBalding(+Old), HairCombOver(+Old), HairAfricanAmericanBase(+Old): ICON differs from the NIF texture (`hairf01` / `hairbase`). HairBalding's vertices land on 31% opaque texels in the ICON texture against 51% in the NIF's; FemaleC's ICON texture is near-identical to the NIF's (mean pixel difference 0.7 of 255).

## To decide / verify

- Whether ICON should replace the NIF texture unconditionally (as eyes do), which fixes the two Oblivion records but changes the 7 FO3/FNV ones on unconfirmed evidence. Needs a source or an on-screen comparison.
- No wiki or xEdit text documents what the engine does with HAIR `ICON`; xEdit names it the required "Texture" field.

Refs #7780, hair-shading PRD #7773.

## Completeness Checks
- [ ] SIBLING: other records whose `ICON` is read by spawn (EYES applies it; HAIR now only when the NIF texture is absent)
- [ ] TESTS: a spawn test pins whichever rule is chosen
