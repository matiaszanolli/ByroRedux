# #7735 — VATS HitEvent schedule tests still name vats_confirm as the producer and omit vats_playback_system

URL: https://github.com/matiaszanolli/ByroRedux/issues/7735
Labels: bug,ecs,low,doc-rot,test-gap

Found by reading the code at `33521fddf` during the 2026-12-05 audit-skill sync. Not reproduced in a running engine.

**Problem.** `byroredux/src/boot/schedule/mod.rs` still assumes `vats_confirm` raises VATS `HitEvent`s, from the console command only:

- the comment in `hit_event_consumers_run_after_every_producer`;
- the doc comment and assertion message of `console_raised_hits_are_queued_after_the_frame_cleanup`.

Neither is true now. `vats_confirm` only starts playback, and is also called from the VATS menu (`byroredux/src/menuxml_vats.rs`). The hits are raised by `vats_playback_system`.

`vats_playback_system` is also missing from the producer lists of that test and of `provocation_follows_the_damage_pass_and_precedes_the_hit_cleanup`. Only its registration in the Early stage orders it; no test names it.

**Suggested fix.** Add it to both producer lists, and retire or rewrite the console-drain test, which guards a path that no longer raises hits.

