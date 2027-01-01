# Fallout 3 package condition check (#8185)

In the original Fallout 3, Crimson chose `ParadiseFallsCrimsonAccompanyEulogy`
(`000389D3`) only while Eulogy Jones was outside his pad. The package has one
`CTDA` term, `GetInCellParam(PFallsEulogysPad, EulogyJonesRef) == 0`.
Function 230 is outside ByroRedux's M47.1 catalog. This checks the original
game for [M42 §6 row 3](../prd/ai-packages-completion.md#6-deliberate-deviations-and-risks).

## Reproduce

Use a disposable profile with only `Fallout3.esm` active. Open the console
at the main menu and run `coc PFallsEulogysPad`. Stay in that cell. These
commands move an NPC and change a script variable. Quit without saving.

1. Skip the higher-priority balcony introduction. With the variable at zero,
   Crimson ran `000B8D4C` even when the Accompany condition passed.

   ```text
   prid 00026010
   set "00026010".PlayerEnteredEulogysPad to 1
   ```

2. Select Eulogy with `prid 00026010`. Run `moveto 0002D2BC` to put him
   beside Moira Brown in Craterside Supply, or `moveto player` for the pad.
   Close the console for three seconds so the move takes effect. Reading
   immediately after `moveto` can still give the previous cell.
3. Reopen the console, select Crimson with `prid 00034226` and run `evp`.
   Close the console for another three seconds to let her reevaluate.
4. Read the five values below. The console prints `GetInCell` for both
   `GetInCellParam` calls. Repeat steps 2–4 for each row.

   ```text
   prid 00034226
   GetInCellParam 00024D71 00026010
   GetInCellParam 00003A2A 00026010
   GetIsCurrentPackage 000B8D4C
   GetIsCurrentPackage 000389D3
   player.GetInCell 00024D71
   ```

## Observed on 2027-01-01

| Eulogy's destination | In pad | In Craterside Supply | Balcony active | Accompany active | Player in pad |
|---|---:|---:|---:|---:|---:|
| Craterside Supply | 0.00 | 1.00 | 0.00 | 1.00 | 1.00 |
| Pad | 1.00 | 0.00 | 0.00 | 0.00 | 1.00 |
| Craterside Supply again | 0.00 | 1.00 | 0.00 | 1.00 | 1.00 |

The two cell checks followed the explicit reference while the player stayed
in the pad. The package result tracked the authored comparison to zero.
This verifies these two interior cells in Fallout 3. Other functions and
games need their own observations.

Steam Fallout 3 GOTY under Wine 10.0, SHA-256 digests

- `Fallout3.exe` — `c3f97c2255fa041a851c17cf372d69aaadd8694e2dc4230ba556001bbfbd2f3e`
- `Fallout3.esm` — `d9fb0a33af495ddb43992b96ea74f2741b123fefdb1fcdcea28096f7649b0d06`
