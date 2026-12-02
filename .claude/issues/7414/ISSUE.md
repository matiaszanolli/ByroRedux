# #7414: xWMA Phase 2: Fallout 4 effects and a mod's .xwm (XWMA-STAT, XWMA-MOD, XWMA-REP)

Phase 2 of the xWMA PRD ([`docs/prd/xwma-audio.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/xwma-audio.md) §9; parent #7411): Fallout 4 effects (the Static route) and a mod's `.xwm`. Depends on Phase 1 (#7413).

**State (2026-11-24):** implemented and committed (`7ac104ff5`, `cfbbd2b1e`, `057584112`). The static loader decodes `.xwm` through `byroredux-xwma`; `SoundFailures` and `snd.failed` report failures; Fallout 4 now has a default footstep and splash (`.xwm`); `docs/smoke-tests/xwma-effects.sh` passed on the dev machine against the real Fallout 4 data. What is left needs a machine with an audio device.

## Acceptance Criteria
- [x] XWMA-STAT-001 (decode): a Fallout 4 `.xwm` effect named by a sound record or a default-sound lookup loads into a `StaticSoundData`, as a `.wav` one does. Unit-tested on synthetic streams; on the real archive the default footstep (`sound\fx\fst\player\dirt\walk\l\fst_dirt_walk_player_03.xwm`) and splash (`sound\fx\phy\generic\phy_generic_water_medium_01.xwm`) decode (smoke gate)
- [ ] XWMA-STAT-001 (audible): the footstep and splash are heard in Fallout 4 on a machine with an audio device (the smoke gate does not hear audio)
- [x] XWMA-STAT-002: a decoded effect is cached by its path, so a second request decodes nothing (the second loader call panics in the test)
- [x] XWMA-MOD-001 (resolution and decode): a loose root's `.xwm` wins over an earlier root and over the archive and goes through the same loader; a mod BA2's `.xwm` decodes through it; the smoke gate shows a loose broken file replacing the vanilla footstep and being listed
- [ ] XWMA-MOD-001 (audible): a loose `.xwm` placed in the data directory plays (PRD scenario 7)
- [x] XWMA-REP-001: a static sound that fails to decode logs once per session per path (case and slash variants are one path) with the reason. Short decodes (627 vanilla entries) play and log one WARN per decode; they are not failures under the policy below
- [x] XWMA-REP-002: `snd.failed` lists every static sound that failed to decode with path and reason, and prints "No sound failed to decode" when none did
- [ ] Short-decode policy: playing a short entry's decoded audio and not listing it is provisional; it is one function (`accept_short_xwma_decode`) and #7413's Windows adjudication decides it
- [ ] PRD wording (owner): 43 of the 6,463 `sound\fx` entries are radio songs (34 under `mus\radio`, 9 under `mus\magnolia`, up to 40,448,000 frames) over the 64 MiB static limit; a static load refuses them with "exceeds the static PCM limit" and `snd.failed` lists them. XWMA-G-001's "all 6,463 effects play (Static route)" needs rewording to the 6,420 within the budget, the other 43 being streamed

**Exit:** PRD §7.2 scenario 3 (a Fallout 4 cell plays a `.xwm` effect and the failure listing is empty for it): the decode and listing legs pass in `xwma-effects.sh`, the audible leg is open; and scenario 7 (a loose `.xwm` plays): the override and listing legs pass, the audible leg is open.
