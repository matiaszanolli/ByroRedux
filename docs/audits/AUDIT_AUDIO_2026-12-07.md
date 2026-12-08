**HEAD**: 325a9f05f · **Baseline**: AUDIT_AUDIO_2026-11-15.md (3c065f6a7) · **Audited**: Spatial Dispatch & Listener, Send Graph, Music & SoundCache, Manager & ECS Lifecycle, Engine Consumers · **Unchanged since baseline (skimmed)**: none

# Audio Audit: 2026-12-07

## Executive Summary

Counts: CRITICAL 0, HIGH 1, MEDIUM 1, LOW 1.

93 commits touched audio paths since the baseline. All five dimensions changed.

**Headless boot: PASS** (headless and no-device guards green).

| Run | Result |
|---|---|
| `byroredux-audio` | 70 passed, 12 ignored |
| `byroredux-xwma` | 8 passed, 5 ignored |
| Ignored `vanilla_` audio tests (Skyrim SE and Fallout 4 data) | 2 passed |
| `byroredux` binary, audio / music / sound filters | 122 passed, 5 ignored |

The device-gated ignored lifecycle tests were not run, because they play sound on the
machine. Nothing here is verified by ear.

The new `byroredux-xwma` crate (RIFF parser, FFmpeg `wmav2` FFI, build script) and the
`.fuz` reader were read in full: bounds checks, FFI safety comments and decode-loop
termination hold. No finding there.

## Lifecycle Invariant Matrix

| Invariant | State |
|---|---|
| `AudioWorld` field-drop order | Verified |
| Sticky listener | Verified |
| Despawn truncation | Verified |
| Schedule order (`audio_system` exclusive in Late; reverb zone parallel; dialogue face after audio) | Verified |
| Music lock order `MusicCatalog` → `MusicController` → `AudioWorld` → `SoundArchiveProvider` | Verified |

## Findings

### AUD-2026-12-07-01: Skyrim `Sound.Play` is mostly silent, because a `SOUN` record's `SDSC` descriptor link is never followed

- **Severity**: HIGH
- **Dimension**: Engine Consumers
- **Location**: `crates/plugin/src/esm/records/soun.rs:132-158` (`parse_soun`), `byroredux/src/systems/scripted_sound.rs:137-162` (`play_sound_record`), `crates/scripting/src/fragment/vm/natives/forms.rs:25-42` (`Sound.Play`)
- **Status**: NEW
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

### AUD-2026-12-07-02: A decode error during streaming playback is never read, so a broken music or movie stream fails without a log

- **Severity**: MEDIUM
- **Dimension**: Music & SoundCache
- **Location**: `byroredux/src/music/mod.rs:31-55` (`play_stream`), `byroredux/src/music/controller.rs:927-1050` (`play`), `crates/audio/src/world.rs` (music voices and `play_movie_sound`)
- **Status**: NEW (the xWMA reporting requirement is an unchecked box in #7416)
- **Description**: `ClaimCheckedDecoder` and `XwmaStream` turn a short or corrupt stream into a
  decode error, which stops the kira sound. kira hands that error back only through
  `pop_error()`, and no production code calls it. The only calls are in
  `crates/audio/tests/support/xwma_stream.rs`. Only open and read failures are logged.
- **Evidence**: `rg pop_error crates byroredux` returns test lines only. 227 vanilla MP3s
  were cut to 64 KB and run through the real decoder: 16 with Xing headers opened normally
  and then ran out early (for example, 10,777,822 frames claimed, data ending at 177,455).
  What the controller then does follows from `play`:
  - A one-file Location or Battle playlist whose directive is not `looping` sees the voice
    stopped and starts the same file again, for ever. Each restart extracts the whole file on
    the main thread and starts a decode thread.
  - A directive with `looping` set, and New Vegas media-set stems, are not re-checked. They
    stay silent while `music.status` says Playing.
  - An authored playlist treats the error as a normal end of track.
- **Impact**: A damaged or truncated mod track, movie soundtrack included, gives silence or a
  restart loop with nothing to diagnose it from. `docs/engine/xwma-decoding.md` says "A music
  decoder error ends the stream and changes the directive to Unresolved with its reason", and
  XWMA-REP-001 and XWMA-REP-003 require it. Vanilla data is not affected: all 285 FNV, FO3
  and Oblivion music MP3s reach their claimed length, and the vanilla xWMA corpus test passes.
- **Related**: #7416 (XWMA-REP-003; PRD scenario 6, truncated-file leg).
- **Suggested Fix**: Drain `pop_error()` for each music voice and the movie sound once a frame.
  On an error, log the path and reason once, add it to the failure list `snd.failed` prints,
  and mark that track unplayable for the directive, so the existing next-track and Unresolved
  handling takes over.

### AUD-2026-12-07-03: A movie hold does not hold a delayed dialogue segment's start timer

- **Severity**: LOW
- **Dimension**: Manager & ECS Lifecycle
- **Location**: `crates/audio/src/world.rs:692-717` (`hold_for_movie`, `release_movie_hold`), `crates/audio/src/cache.rs:154-160` (`with_start_delay`)
- **Status**: NEW
- **Description**: A multi-part line queues every segment at once, each later one with
  `StartTime::Delayed`. The movie hold pauses the sound handles. In kira 0.12.6
  `StaticSound::process` advances `start_time` before it checks the playback state, so the
  delay keeps counting down while the sound is paused.
- **Evidence**: `kira-0.12.6/src/sound/static_sound/sound.rs`: `self.start_time.update(..)`
  precedes the `is_advancing()` return.
- **Impact**: After a muting movie, the first segment resumes where it stopped, and later
  segments whose delay ran out meanwhile start on top of it. It needs a movie to start while a
  multi-part line is playing.
- **Related**: AUD-2 of the 2026-11-15 audit (a different fault in the same hold).
- **Suggested Fix**: Pause and resume the sound's spatial track instead of the sound handle. A
  paused track does not process its sounds, so the delay freezes with it.

## Checked and not reported

- MP3 length estimates against looping playlists: disproved on all 285 vanilla music files.
- Movie hold release: every path that takes the hold releases it.
- Silent `.tri` / `.lip` decode failures and the repeating water ripple sound: already filed
  in this run as PAR-D2-2026-12-07-01 and PHYS-2026-12-07-02.
- #7800 (Oblivion soak, `audio_active_sounds`) is open and was not investigated further.
- `Cargo.lock` resolves kira 0.12.6, while several comments describe 0.12.5 behaviour. The
  claim-checked decoder is still in use either way.

## Future-Phase Readiness

| Area | State |
|---|---|
| FOOT per-material footsteps | Selection and surface probe shipped; the FOOT to IPDS table is not decoded, so every surface plays the default |
| REGN incidental sound | Not implemented (#3301) |
| Open `MUST` behaviours | Authored track conditions and the zero case remain open (`docs/engine/music.md`); Skyrim and Fallout 4 music tracked in #7416 and #3816 |
| Occlusion | No audio occlusion |

Next step: `/audit-publish docs/audits/AUDIT_AUDIO_2026-12-07.md` (label `audio`, plus
`game:skyrim` for AUD-2026-12-07-01).
