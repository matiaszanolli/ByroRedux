# #7724: Texture slots are never reused: repeated transitions fill all 32 767, then new textures draw the checkerboard

State: OPEN. Labels: bug, high, renderer, memory.

**Severity**: HIGH. A resource leak that compounds with every cell transition, reached on vanilla content.

## Summary

`TextureRegistry` never reuses the slot of a dropped texture. Repeated cell transitions use up all 32 767 bindless slots, and from then until restart every texture that needs a new slot fails to load and draws the checkerboard.

#2030 reported this leak. It was closed with a capacity warning and documentation; the leak itself was not fixed.

## Measured

FNV `docs/smoke-tests/p5-soak.sh` (each cycle: quickload in the cell, one door transition, quickload back), streaming off, release build, engine code of `9a2f2518c`, RTX 4070 Ti, 2026-12-03:

```
TextureRegistry approaching capacity: 29491 of 32767 bindless slots used (169 live, 29322 dead/retired ...)
Failed to enqueue DDS '...': TextureRegistry is full: 32767 of 32767 bindless slots in use ...
```

- Full after the 59th of 158 quickloads, about cycle 30, 8.3 minutes after the first one.
- At the 90 % warning, 99.4 % of the used slots were dead.
- Roughly 1 000 slots are consumed per cycle. #2030 estimated about 150 textures per cell and about 430 transitions to exhaustion.

The streaming-on run of 2026-11-29 (the texture-streaming A10 pass) also ran out after its 59th quickload, of 140. Every kept soak log of 47 cycles or more, back to 2026-11-24, contains the same error.

## Mechanism

- `crates/renderer/src/texture_registry/release.rs`: `drop_texture` frees the image and purges the `path_map` entry, and keeps the slot index retired (#372: a reused index would corrupt a dangling `GpuInstance.texture_index`).
- `crates/renderer/src/texture_registry/upload.rs`: loading the same path again therefore misses the cache and takes a new index.
- `crates/renderer/src/texture_registry/mod.rs`: `check_slot_available` compares `textures.len()`, dead slots included, against `max_textures`.

## Impact

- Every new path draws the checkerboard once the array is full. Paths still live keep working through the cache.
- `register_rgba` goes through the same check, so a HUD, menu, video or tree-LOD texture registered after that point fails too.
- The soak does not fail on it, so long-run results past about cycle 30 describe a session that is no longer loading textures. That affects the texture-streaming A10 record and the session-growth measurements of the Memory Residency work (#7715, #7718).

## Suggested fix

A free list for dropped slots, releasing an index only once nothing can still sample it: past the deferred-destroy window for in-flight frames, as #2030 proposed. CPU-side holders of a dropped handle need checking as well (not yet done).

## Acceptance

- [ ] Used slots stay bounded across repeated load and unload of the same cells.
- [ ] A regression test asserts that a released slot is reused, and not before it is safe.
- [ ] `p5-soak.sh` fails if the log contains `TextureRegistry is full`.
- [ ] The 30-minute FNV soak finishes without that line, with streaming off and on.
- [ ] `docs/engine/memory-budget.md` § Texture Registry describes the new behaviour.

## Reproduce

```bash
BYROREDUX_SOAK_TEXTURE_STREAMING=0 docs/smoke-tests/p5-soak.sh fnv
grep -m1 'TextureRegistry is full' /tmp/byro-p5-soak.*/session.stderr
```

The harness fix that lets this run past an early restore race is part of the Memory Residency Phase 0 commit (#7716).
