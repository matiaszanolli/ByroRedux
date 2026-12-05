# #7329 — ESM fold: a FormID whose mod index points past its plugin's master list aliases another plugin's slot

`FormIdRemap::remap` (`crates/plugin/src/esm/reader.rs`) passes a plugin-local FormID through unchanged when its top byte is greater than the plugin's master count (#1308). The comment there calls the pass-through a harmless dangling id. In a multi-plugin load it is not: the unchanged top byte names whichever plugin holds that global slot, so the form silently becomes *another plugin's* form.

**Measured** with the fold conformance oracle (LMC-REC-011, `scripts/lmc-fold-oracle.py`) on the FNV official load order (FalloutNV + 4 DLC + GRA + 4 packs):

- `GunRunnersArsenal.esm` (1 master) authors REFR `02000801` with base `02000800` under FalloutNV's test cell `TestMentats` (`00108BED`).
- The engine keeps it as HonestHearts.esm `000801` (HH holds slot 02), and its base resolves to HonestHearts' `WeapNVDLC00Faderator` ("The Faderator") instead of GRA's own form `000800`.

**Open question, needs a source:** what the game does with an index past the master list. The likely rule is that it resolves to the plugin itself, but #1308 deliberately did not clamp without evidence, and the policy is no guessing. A source (xEdit's handling, the CS/GECK/CK wiki, or extender headers) decides between clamping to self, dropping the form, or keeping the pass-through with a reported diagnostic.

The fold conformance gate reports these forms under "known" so they do not fail the run; this issue is the reference it cites.

Refs #6670 (LMC Phase 1)
