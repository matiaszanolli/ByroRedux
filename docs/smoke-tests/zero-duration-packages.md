# Zero-duration packages (#8183)

[M42 AIP-SCHED-003](../prd/ai-packages-completion.md#56-schedules-aip-sched) concerns
a real starting hour and zero duration. An unspecified starting hour is a
different case.

## Vanilla records

Run the six-master census with game data installed.

```sh
BYROREDUX_REQUIRE_GAME_DATA=1 cargo test -p byroredux-plugin --test package_schedule_census -- --ignored --nocapture --test-threads=1
```

On 2027-01-01 it reported 273 Oblivion, 34 Fallout 3, 12 New Vegas, 7
Skyrim SE, 1 Fallout 4 and 0 Starfield records. To reproduce the breakdown
below, filter vanilla `PACK` records for an eight-byte `PSDT` with byte 3
in 0–23 and a zero final word (four bytes). Group by `PKDT` byte 4, using
byte 2 for Oblivion's four-byte `PKDT` (offsets start at zero).

| Master | Package counts |
|---|---|
| Oblivion | 129 Find, 4 Escort, 2 Eat, 7 Wander, 61 Travel, 1 Accompany, 69 UseItemAt |
| Fallout 3 | 11 Find, 2 Escort, 9 Travel, 1 Sandbox, 11 Dialogue |
| New Vegas | 4 Find, 5 Travel, 3 UseWeapon |

Counts include unused records. They do not establish selection or lifetime.

## Rivet City guard in the original Fallout 3

Use a disposable profile with only `Fallout3.esm` active. From the main menu
run `coc RCTower`. The day guard's first two packages both start at 06:00
and have zero duration. `RCSecurityHangarReliefDay` (Find, `000239DF`) has
two conditions. `RCSecurityUnlockHangar6x0` (Travel, `000B8973`) has none.

1. Set the hour with `set GameHour to 5.5`, select the guard with
   `prid 0001F1E0` and run `evp`.
2. Close the console for two seconds. Reopen it and read the results.

   ```text
   prid 0001F1E0
   show GameHour
   GetIsCurrentPackage 000B8973
   GetIsCurrentPackage 000239DF
   ```

3. Repeat with 6.5 and 7.5 in the same session. Quit without saving.

Observed on 2027-01-01 under Wine 10.0 with the same
[Steam GOTY executable and master](fo3-package-condition.md#observed-on-2027-01-01).

| GameHour | Travel | Find |
|---:|---:|---:|
| 5.5339 | 0 | 0 |
| 6.5113 | 1 | 0 |
| 7.5166 | 0 | 0 |

The guard ran Travel partway through its starting hour. The last sample
cannot distinguish a schedule cutoff from completion of the trip. The
inactive Find package has conditions, so this run cannot settle its timing.
No result here establishes a general one-hour rule or an FNV equivalent.
