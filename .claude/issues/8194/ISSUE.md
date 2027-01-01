# REN-2026-12-31-D2-01: [working tree] The cache view labels skipped lookups as misses

[GitHub issue #8194](https://github.com/matiaszanolli/ByroRedux/issues/8194) · medium, renderer, bug, shaders

**Scope** Local snapshot based on `b0debaa2a`, modified file only, blob `3c515c572`. This change is absent from that commit.

With telemetry off, the short circuit prevents `radianceCacheQuery` from running. The false arm still increments `rtCacheMisses`. For a path with a surface, the debug view sets state 1, the miss colour, despite RCG-DBG-001 (`docs/engine/radiance-cache.md`) reserving magenta for no lookup.

**Location** `crates/renderer/shaders/triangle.frag` (`shade_fragment`, `cacheResolved`, `cacheViewState`), `crates/renderer/src/vulkan/render_debug.rs` (`the_radiance_cache_view_reports_the_lookups_level_and_hit`)

## Evidence

The guard starts its slice at the query call, excluding the predicate to its left. I ran `--cornell --bench-mode renderer-static --bench-frames 10 --upscaler taa --rt-test-ray-quality-tier 2 --render-debug-mode radiance_cache` with screenshots, toggling only `--rt-test-lod-telemetry`. Exactly 535,900 pixels went from black (level-zero miss colour) to blue (level-zero hit), including (640, 360). The same 259,184 pixels stayed magenta. The disabled query and the incorrect state assignment are confirmed in the shader.

## Impact

The view confuses disabled work with a failed lookup. The host reads the counters only under telemetry, so the comparison does not imply a bogus default `gi.cache` fraction.

## Suggested fix

Base both the counter update and view state on whether a lookup ran. Check disabled, no-surface, miss and hit cases and repeat the paired capture.

**Related** #7849 already tracks the atomic cost. This finding concerns the newly misleading diagnostic.

## Completeness Checks
- [ ] **SIBLING** Use the same lookup predicate for counters and the cache view.
- [ ] **TESTS** Cover disabled, no-surface, hit and miss cases, then compare the two Cornell captures.

Source audit `docs/audits/AUDIT_RENDERER_2026-12-31.md` · REN-2026-12-31-D2-01 · Debug/Telemetry
