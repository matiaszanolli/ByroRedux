# #7804 — AUD-2026-12-07-01: Skyrim `Sound.Play` is mostly silent, because a `SOUN` record's `SDSC` descriptor link is never followed

Labels: high, audio, scripting, game:skyrim, bug

**Source**: `docs/audits/AUDIT_AUDIO_2026-12-07.md` · audited at `325a9f05f` · filed against `656a3d804`
**Check at filing**: Cited code spot-checked at filing; the reported condition is still present.

- **Severity**: HIGH
- **Dimension**: Engine Consumers
- **Location**: `crates/plugin/src/esm/records/soun.rs:132-158` (`parse_soun`), `byroredux/src/systems/scripted_sound.rs:137-162` (`play_sound_record`), `crates/scripting/src/fragment/vm/natives/forms.rs:25-42` (`Sound.Play`)
- **Description**: On Skyrim, a Papyrus `Sound` property is bound to a `SOUN` record, and that
  record names its audio through `SDSC`, the form of a `SNDR` descriptor. `parse_soun` reads
  only `EDID`, `FNAM` and `SNDD`/`SNDX`. The VM queues the `SOUN` form as it is, and
  `play_sound_record` plays the record's own `FNAM`. Where that is absent, a folder, or a
  file no archive holds, nothing is heard and only a `debug` line says so.
  The module doc of `scripted_sound.rs` and `docs/engine/scripting.md` §Sound.Play both
  assume the script's form already is, or carries, the files.
- **Evidence**: A probe over the installed `Skyrim.esm` using the real `parse_esm` and
  `Skyrim - Sounds.bsa`:

  | `SOUN` records | 997 |
  |---|---|
  | own `FNAM` absent | 445 |
  | own `FNAM` is a folder (refused) | 391 |
  | own `FNAM` names a file not in the sounds archive | 25 |
  | own `FNAM` names a file in the sounds archive | 136 |
  | `SDSC` target has `ANAM` files | 997 |
  | `SDSC` target has at least one file in the sounds archive | 844 |

  A raw byte scan for `VMAD` object properties (uncompressed records only) finds 103
  distinct `SOUN` forms bound to scripts and no `SNDR` forms. 95 of those 103 have no
  playable `FNAM` of their own.
- **Impact**: Most Skyrim script sounds do not play (traps, quest and object scripts). The
  136 records that do have a playable `FNAM` play that one file, not the descriptor's list.
  Fallout 4 is not affected on this route: the same scan finds 229 `SNDR` forms and no
  `SOUN` forms bound to scripts. Animation-graph `SoundPlay.<name>` events look a
  descriptor up by editor ID and are a separate path. FNV, FO3 and Oblivion `SOUN` records
  have no `SDSC`.
- **Related**: #3914 (folder-form `FNAM` is refused by design), #3816.
- **Suggested Fix**: Decode `SDSC` in `parse_soun`, remapped through the plugin's load order
  like other FormID fields (the function passes no remap today). In `play_sound_record`,
  follow the link to the descriptor in `index.sounds` before choosing a file and the loop
  flag. 203 of the targets loop, and those stay unplayed under the current one-shot rule.
  Add a Skyrim data test that a script-bound `SOUN` resolves to a file.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or the repaired gate) pins this specific fix
