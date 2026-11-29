# #7466: Playing a .kf on a loose skeleton logs a false #2458 bone-name warning and uses one of its limited slots

https://github.com/matiaszanolli/ByroRedux/issues/7466
labels: bug, animation, low

Playing a `.kf` on a loose skeleton (`--mesh ... --kf ...`) logs a #2458 bone-name warning that does not point to any mismatch in the files. It comes from the code added for #7444.

## Observed (2026-11-28, FNV)
`--mesh 'meshes\characters\_male\skeleton.nif' --kf 'meshes\characters\_male\locomotion\male\mtforward.kf'` logged:

```
WARN byroredux::name_lookup] bone/node name 'bip01 NonAccum' resolved only via case-insensitive fallback (matched 'bip01 nonaccum') — #2458 ...
```

Settling still worked in that run: `Bip01` ended at identity and `Bip01 NonAccum` carried the 88 degree turn.

## Cause
`settle_loaded_subtree` (`byroredux/src/npc_spawn/resumable/mod.rs`) rebuilds the name map with `StringPool::resolve`, which returns lowercased names. `settle_accumulation_roots` then looks up `"{name} NonAccum"`, with a mixed-case suffix, through `name_lookup::get_case_insensitive`. The exact lookup misses, so the fallback runs, logs the warning and takes one of the 20 warning slots the process has. Those slots exist to measure real case mismatches between game files (#2458).

Only the loose-file path calls `settle_loaded_subtree`. The NPC spawn path's map keeps the authored names.

Lowercasing just the suffix would move the false warning to the NPC spawn path. This lookup needs to ignore case without going through the helper that reports mismatches.

## Related
#7444, #2458.

## Acceptance Criteria
- [ ] Playing a `.kf` on a loose FNV skeleton logs no #2458 warning and takes no warning slot
- [ ] The NPC spawn path logs none from this lookup either
- [ ] The accumulation root is still settled on both paths, and a test covers the lowercased name map

