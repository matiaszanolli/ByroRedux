# #7535: Skinning: bone-palette slots reserve 144 bones whatever a mesh binds (variable-stride packing, deferred)

State: OPEN
Labels: renderer, low, performance, tech-debt

**Deferred work, not scheduled.** This records the debt so the code comments have a live owner. It is not an implementation issue: the change reaches `crates/core`, `crates/renderer` (shaders included) and `byroredux`, so the PRD gate ([docs/prd/README.md](../blob/main/docs/prd/README.md)) applies. It needs an approved PRD, or the owner's `no PRD:` waiver here, before implementation work is filed.

## Current state
- Every skinned mesh gets one bone-palette slot of `MAX_BONES_PER_MESH` (144) bones, however many bones it binds. The unused tail of the slot is padding.
- `MAX_TOTAL_BONES` is 196608, which gives 1364 allocatable slots. When `SkinSlotPool` is exhausted, further skinned entities fall back to bind pose.
- The per-game maxima recorded beside `MAX_BONES_PER_MESH` run from 47 (Fallout 3) to 133 (Fallout 76).
- The bone-world upload copies only changed slots, but each copy is a full slot, padding included.

## History
- #1135 (closed): raised the per-mesh ceiling to 144 and left the padding.
- #1794 (closed): removed the per-frame CPU refill only (c7c1fe1d).
- #3665 (closed): narrowed the staging and GPU copies to dirty slot strides.
- #1284 (closed): raised the slot pool.
- Code comments called this work "M29.5". M29.5 shipped GPU bone-palette compute without packing.

## Possible approaches (from #1794, not evaluated since)
- Variable-stride packing: prefix-summed offsets sized by each mesh's bone count, or a few size buckets.
- A smaller step: copy only each mesh's own bone count per slot. This needs per-slot bone counts passed from `byroredux` to the renderer.

## Not measured
No memory or bandwidth figures were taken when this was filed. The figures in #1794 predate #3665.

Filed while fixing #7518.

