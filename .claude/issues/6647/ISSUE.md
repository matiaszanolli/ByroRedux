# #6647 VATS Phase 3: playback and the authored camera (CAMS/CPTH)

Part of #6350. PRD [§9 Phase 3](https://github.com/matiaszanolli/ByroRedux/blob/main/docs/prd/vats.md#9-delivery-sequence). Depends on Phase 0 (the playback fallback and delay answers) and Phase 2 (per-part hits, which playback applies attack by attack). Wave 1: Fallout 3 and Fallout: New Vegas.

Q5 is decided (2026-11-03): the authored `CPTH` / `CAMS` camera selection ships in this phase, not first-person-only playback. A-numbers are the PRD's §7.2 acceptance scenarios.

## Acceptance Criteria
- [ ] VATS-PLAY-001: confirm enters `Playback` (value 4) and executes the queue in order, returning to `None` after the last attack
- [ ] VATS-PLAY-002: each attack applies its rolled outcome when that attack lands during playback, not at confirm; the target's health changes attack by attack and a rolled miss never damages it
- [ ] VATS-PLAY-003: `CAMS` and `CPTH` decode the fields the GECK *CameraShot* and *Camera Paths* pages list (model path, location, target, action, flags, time multipliers, min/max time, image-space modifier; shot list and conditions) at xEdit's byte layout for FNV, FO3 and FO4, replacing the EDID + FULL stubs
- [ ] VATS-PLAY-004: playback picks "the first, deepest path whose conditions are met", with `GetVATSValue` available to those conditions
- [ ] VATS-PLAY-005: during playback the world, player and target time scales follow the active shot's Global / Player / Target multipliers
- [ ] VATS-PLAY-006: the camera and the menu advance on `VatsClock` while the world is paused (`VatsClock` gains its first reader)
- [ ] VATS-PLAY-007: a shot whose camera path resolves no shot falls back to the first-person view, per the vanilla fallback Phase 0 recorded
- [ ] VATS-PLAY-008: an automatic weapon's VATS attack fires for `fVATSShotBurstTime` (`fVATSShotLongBurstTime` with Long Bursts set)
- [ ] VATS-PLAY-009: `fVATSPlaybackDelay` gaps consecutive attacks if Phase 0 established that meaning (MAY)
- [ ] VATS-PLAY-010: each queued attack plays the player's attack animation for the equipped weapon, observable as the player's animation state naming that attack while `vats.status` reports `mode=playback`
- [ ] VATS-PERK-002 (camera-path half): VATS exposes its per-action context (weapon, target, targeted part, action, distance, success, critical, fatal) for the `GetVATSValue` queries (condition function 408 on FO3/FNV, 407 on FO4), catalogued and readable by camera-path conditions; the Calculate To Hit Chance consumer lands in Phase 5
- [ ] A5: new `vats-playback.sh` passes on FNV (`mode=playback` with the active shot's time scale, then `mode=none`; `ActionPoints` drops once, by the reservation) and is indexed in `docs/smoke-tests/README.md`

**Exit:** scenario 5 passes on FNV.

