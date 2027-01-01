# Skyrim weekday on a fresh start (#8184)

[M42 AIP-SCHED-004](../prd/ai-packages-completion.md#56-schedules-aip-sched)
uses the version in `Skyrim.esm` to choose ByroRedux's starting weekday.
Only a fresh run of the original game can settle the weekday for that build.

## Evidence from 2027-01-01

| Installation | Master HEDR | Form version | ByroRedux Q2 | Original game |
| --- | --- | --- | --- | --- |
| Classic Skyrim, LE check | 0.94 | 40 | Morndas | No observation. The installation lacked `TESV.exe`. |
| Special Edition, Steam build 24914197, `SkyrimSE.exe` 1.7.104.0 | 1.71 | 44 | Sundas | Inconclusive. The run ended before the calendar appeared. |
| Anniversary Edition | Unknown | Unknown | Sundas for HEDR ≥ 1.6 | No AE installation available. |

The SE run used Proton 11 and Xvfb with an empty profile. **Load** was
disabled. Confirming **New** reached the loading screen with no prior save
loaded. The installation included the four free Creations and offered the
Anniversary Upgrade. Keep the AE check separate even if both editions report
the same HEDR.

Master SHA-256 values identify the files checked above.

- Classic Skyrim `bc84992ac392672ae38dfa400307baef1e5c84d7c19aea3a7caf552916a5b6ed`
- SE `e198c3b85e5e48e0c92a6580d8f66e644256b68d812ee32b61735cf9b753df73`

## Repeat for each edition

1. Record the executable version, edition and installed content. Read the
   base master from that installation with Python 3.11 or later. Use
   `Skyrim.esm` even when `Update.esm` is present.

```sh
python3 - "/path/to/Data/Skyrim.esm" <<'PY'
import hashlib, pathlib, struct, sys
with pathlib.Path(sys.argv[1]).open("rb") as f:
    h = f.read(34)
    if h[:4] != b"TES4" or h[24:30] != b"HEDR\x0c\x00":
        raise SystemExit("Expected a Skyrim TES4 header followed by HEDR")
    print("HEDR", round(struct.unpack_from("<f", h, 30)[0], 6))
    print("Form version", struct.unpack_from("<H", h, 20)[0])
    f.seek(0)
    print("SHA-256", hashlib.file_digest(f, "sha256").hexdigest())
PY
```

2. Start the unmodified game in a new process with an empty save directory
   and no mods. Choose **New** and confirm. Discard the run if any save
   was loaded, including before returning to the main menu.
3. Open the journal as soon as the introduction permits. Capture the
   displayed weekday, date and time on 17th of Last Seed, 4E 201. Do
   not wait, sleep, travel or set the clock. If the date has advanced,
   start over in a new process.
4. Pair that reading with the matching master and build. Record any
   disagreement with Q2 for owner review. A header alone leaves the
   original weekday unknown.
