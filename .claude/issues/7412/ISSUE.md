# #7412: xWMA Phase 0 residuals: Fallout 4 music behaviour, zero loop count, XAudio2 use

Parent #7411. Phase 0 residuals of the xWMA PRD ([`docs/prd/xwma-audio.md`](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/xwma-audio.md) §9). None blocks Phase 1; each is a **Phase 0: verify** marker still in the PRD, to be closed with a source or recorded as a declared gap before the phase that depends on it exits.

## Acceptance Criteria
- [ ] §5.5 intro (XWMA-MUSC-002 to -009): whether the Fallout 4 `MUSC` / `MUST` behaviour is the same as Skyrim's in the original runtime, beyond the shared fields the V4 comparison covers. Blocks Phase 4's Fallout 4 leg.
- [ ] XWMA-MUSC-007: what the original runtime does with a zero loop count and a present loop range.
- [ ] §6 row 1: whether the original games play xWMA through the XAudio2 API (V1 verifies the platform support, not the games' use of it).

Each criterion is closed by replacing its marker in the PRD with its source, or by a log row declaring the gap. Source rules: PRD §5 R3 (UESP, CK wikis, xEdit definitions; this repository is not a source).
