# #7965: PERF-2026-12-09-D8-01: one `mem` report walks every collider's shape three times, and `OtherParts` runs the whole ECS owner sample for two audio fields

**Labels**: low,performance,bug
**Report**: docs/audits/AUDIT_PERFORMANCE_2026-12-09.md

From `docs/audits/AUDIT_PERFORMANCE_2026-12-09.md` (audited HEAD `724642b5e`; code re-checked at `05c83883c`).

- **Severity**: LOW
- **Dimension**: Telemetry & Origin Cost
- **Location**: `byroredux/src/memory_report/other.rs:34-36`; `byroredux/src/memory_report/mod.rs:280-285`; `byroredux/src/commands/memory.rs:15-17`; `byroredux/src/app_events/harness.rs:291-294`
- **Status**: NEW. Next to D1-01, on a different call path.
- **Description**: `OtherParts::take` builds a throwaway `OwnershipSnapshot` with `sample_ecs_owners` only to read `sound_cache_bytes + voice_cache_bytes`. Since `70251a454` that sample includes `shape_census`. One report therefore walks the collider set three times:
  1. `memory_report::collect` runs `CollisionCensus::take`, which calls `shape_census` (`collision.rs:93`).
  2. `collect` then runs `OtherParts::take(world).total()`, a second walk.
  3. The `mem` command and the bench summary call `OtherParts::take(..).line()` again, a third walk.
  - That third call also walks every ECS storage a second time for `storage_heap_bytes`.
- **Impact**: report-time only: the bench summary after the timed window, the `mem` command, and `p5-soak.sh`'s poll each cycle. Unmeasured; it scales with collider count.
- **Related**: D1-01, #7720.
- **Suggested Fix**: read the two sound caches directly in `OtherParts::take`, and reuse one `OtherParts` value for both the owner total and the `mem.other:` line. Once D1-01 takes the census out of the sampler, two of the three walks go with it.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files (the other `memory_report` parts that call a sampler only for a field or two)
- [ ] **TESTS**: A regression test pins this specific fix
