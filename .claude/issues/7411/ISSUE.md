# #7411: xWMA Audio Decoding — tracking (PRD xwma-audio)

Tracking issue for **xWMA Audio Decoding**, the promise in [`docs/prd/xwma-audio.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/xwma-audio.md) (APPROVED 2026-11-24). Design: [`docs/engine/xwma-decoding.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/xwma-decoding.md); evidence: [`docs/engine/xwma-phase0-findings.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/engine/xwma-phase0-findings.md).

The engine decodes every xWMA (`.xwm`) stream Skyrim and Fallout 4 ship, and a mod's, in process: Fallout 4's 6,463 effects (Static), Skyrim's 269 and Fallout 4's 459 music tracks with the `MUSC` / `MUST` priority and ducking stack (Streamed), and the 191,509 `.fuz` voice streams that decode through the host's `ffmpeg` today (Voice). A file the engine cannot decode is reported by path.

**Why:** on these two games the music never plays and three of every four Fallout 4 effects are silent; the game-music PRD left the decoder to this one (MUS-NG-001). A mod's `.xwm` is catalogued unsupported (LMC A7.xwma, D5, target D1).

**Decisions (PRD §10, owner, 2026-11-24):**
- Q1: link an existing decoder, narrowed to FFmpeg's `wmav2`, linked statically (`oxideav-wma` and Rockbox's GPL decoder were examined and set aside). Amended by the owner: the source is not committed; the build fetches the pinned release and SHA-256, compiles it and deletes it.
- Q2: voices move to the same in-process decoder.
- Q3: effects, then voices, then music with its stack.
- Q4: decode in the engine at play time.

**Phase 0** (sources, oracle, design, V7 build) is done: PRD revisions 3 to 5, the findings and the design.

**State (2026-11-24):** Phase 1's build, wrapper and corpus checks are in (PRD revision 8; commits `04c6eef82`, `9eba39ca4`). 198,073 of 198,700 vanilla entries decode to their declared end; 627 decode fewer frames than their `dpds` declaration (82 in `Fallout4 - Sounds.ba2`, 389 in `Skyrim - Voices_en0.bsa`, 156 in `Fallout4 - Voices.ba2`) and wait on a Windows measurement against Microsoft's decoder. Phase 2 (effects and a mod's `.xwm`) is implemented and committed (`7ac104ff5`, `cfbbd2b1e`, `057584112`): the static loader decodes `.xwm`, `snd.failed` lists failures, Fallout 4 has a default footstep and splash, and `docs/smoke-tests/xwma-effects.sh` passes on the real Fallout 4 data; its audible checks need a machine with an audio device. 43 of Fallout 4's 6,463 `sound\fx` entries are radio songs over the 64 MiB static limit and are refused by the static route (PRD wording for the owner, in #7414). Phase 3 (voices) is implemented and committed (`cd7988507`, `72d8d5183`, `361c9d49d`; PRD revision 9, `2409e5555`): the host-`ffmpeg` route is deleted and, with `ffmpeg` unreachable, 191,494 of 191,509 vanilla `.fuz` lines decode to playable PCM (75,408 of 75,408 Skyrim, 116,086 of 116,101 Fallout 4). The other 15 are Fallout 4's Magnolia songs, over the static budget by owner decision (XWMA-VOX-003); they wait on the Streamed route in Phase 4. The voice rate is not yet published in ROADMAP. Phase 4 (music and the `MUSC` / `MUST` stack) has not started.

| Phase | Issue |
|---|---|
| Phase 0 residuals | #7412 |
| Phase 1: the decoder (built; the 627 short entries and decode coverage are open) | #7413 |
| Phase 2: effects and a mod's `.xwm` (implemented; the audible checks, the short-decode policy and the 43-radio-song wording are open) | #7414 |
| Phase 3: voices (implemented; the ROADMAP voice rate, the `dt2` smoke run and the 15 Magnolia songs' playback are open) | #7415 |
| Phase 4: music and the stack | #7416 |

The parent closes when PRD §9's last phase exit holds.
