# Contributing

How to build, test, and run the engine. No game data is required for
the unit tests and CI checks; real game files are only needed for
integration tests and the Vulkan renderer.

## Where to start

New to the codebase? Read in this order:

1. [Getting Started](getting-started.md) — get a build running, the test
   suite green, and optionally launch real content.
2. **This doc** — learn the development loop and contribution checks.
3. [`docs/engine/index.md`](engine/index.md) — architecture reading order
   (start with [Architecture Overview](engine/architecture.md) → [ECS](engine/ecs.md) → [Game Loop](engine/game-loop.md)
   for the fastest path to understanding the whole engine).
4. [`CLAUDE.md`](../CLAUDE.md) — repo conventions (commit style, ECS
   patterns, git workflow) an agent or contributor is expected to follow.

---

## Prerequisites

### Required

| Tool | Minimum | Notes |
|---|---|---|
| **Rust** | rustc ≥ 1.97 (2024 edition; pinned by rust-toolchain.toml) | `rustup toolchain install stable` |
| **Vulkan driver** | 1.3 with `VK_KHR_ray_query` | Any RTX 20xx+ / RX 6000+ / Intel Arc GPU works |
| **C++17 compiler** | GCC 10+ / Clang 14+ | For the `cxx` bridge (`crates/cxx-bridge`) |
| **Linux** | — | Primary target. Windows/macOS untested. |

### Optional

| Tool | For what |
|---|---|
| `glslangValidator` | Recompiling GLSL shaders to SPIR-V (pre-compiled binaries are committed) |
| Mesa lavapipe | CI / headless Vulkan validation without a GPU (`mesa-vulkan-drivers` package) |
| `vulkan-validationlayers` | Debug builds; enabled automatically in debug mode |
| Game data | Integration tests and the renderer (see [Game data paths](#game-data-paths)) |

### Install on Ubuntu 24.04

```bash
# Rust
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
rustup toolchain install stable

# Vulkan dev headers (for gpu-allocator / ash)
sudo apt-get install libvulkan-dev

# C++ compiler
sudo apt-get install g++

# Optional: shader recompile
sudo apt-get install glslang-tools

# Optional: CI / headless Vulkan
sudo apt-get install mesa-vulkan-drivers vulkan-validationlayers xvfb
```

---

## Build

```bash
# Type-check only (fastest feedback)
cargo check --workspace

# Build debug binary
cargo build -p byroredux

# Build release binary
cargo build --release -p byroredux

# Build everything (all crates)
cargo build --workspace
```

The `target/` directory grows large, and nothing in the build warns you: it
reached ~390 GB on disk (534 GiB by cargo's own count) before being noticed. The
budget is **100 GiB**. `scripts/target-size-guard.sh` checks it, names the
largest entries and the cheapest ways to give the space back (the debug
`incremental/` directory first); set `BYRO_TARGET_LIMIT_GB` to check a different
budget. Run it before a long session, and use `cargo clean` when it fails.

---

## API Reference

`docs/engine/*.md` covers architecture and design — why a subsystem is
built the way it is. For per-type/per-function reference (what a struct's
fields are, what a function returns), generate rustdoc from the inline doc
comments already in the source:

```bash
cargo doc --workspace --no-deps --open
```

Most crates carry a crate-level `//!` doc comment (see `crates/nif/src/lib.rs`
for the style to follow) plus doc comments on public items. If you add a
public type or function without one, add a short one — `cargo doc` is only
as useful as the comments feeding it.

---
## Comments

A comment states the rule the code follows **today**, and why. Add the issue number
when it helps a reader find the discussion (`(#3976)`), but leave the story of how
the code got here to `git log` and the issue itself: no "used to", "pre-#NNNN this
did", "the first fix added", or before/after narration, and no restating what the
next line plainly does.

- Apply this as you touch code. Do not rewrite comments in bulk; a comment-only
  commit should be one file (or one function) at a time, and its diff should show
  only comment lines changing.
- Some tests pin comment text (`get_distance_variant_keeps_its_doc_comment`,
  `module_doc_covers_the_buoyancy_phase_and_its_ordering`, and the scans listed in the
  `CLASSIFICATION.md` of the source-scan triage issues #6686 to #6689). Search for the
  file name in `include_str!` / `read_to_string` before editing, and run the tests that
  read it afterwards.
- Function-size budgets count code lines only (blank and comment-only lines are free,
  #6720), so documenting a function never breaks its pin.

## Tests

### Unit tests (no GPU, no game data — run in CI)

```bash
# Full workspace (the live test count is tracked in ROADMAP.md)
cargo test --workspace

# Single crate (core needs `--features inspect`: a bare run silently drops
# the animation inspect_tests round-trips, #3895 — see CLAUDE.md)
cargo test -p byroredux-core --features inspect
cargo test -p byroredux-nif
cargo test -p byroredux-plugin

# With the ABBA lock-order detector active (also runs in CI)
BYRO_LOCK_ORDER_CHECK=1 cargo test --workspace
```

No Vulkan device or game files required. `cargo test` is the daily
development loop.

### Toolchain note — the `byroredux` binary crate needs rustc ≥ 1.97 (#4466)

The engine binary depends on wasmtime 51 and cranelift 0.138 (via
`mod-runtime`), whose MSRV is 1.97 (1.96 under wasmtime 49, 1.94 before the
2026-10 wasmtime 47 → 49 bump); the repo pins 1.100.0 via `rust-toolchain.toml` (bumped from 1.96.0 on
2026-11-14). With the rustup shims first on PATH, bare `cargo` picks up the
pin. If the default `cargo`/`rustc` on PATH is older (e.g. a
distro 1.93.1), every `cargo` invocation that resolves the full workspace —
including `cargo check` and `cargo test -p byroredux-core`'s workspace
walk — fails at dependency resolution with a wall of
`requires rustc 1.97.0` errors, and the binary crate silently
gets **no compile or test feedback at all** (this is how a broken
`byroredux/src` shipped to `main` unnoticed on 2026-09-19; #4466).

If a rustup toolchain ≥ 1.97 is installed, invoke its cargo directly —
`cargo +<toolchain>` does **not** work when a distro `cargo` shadows the
rustup shims (the `+toolchain` directive is rejected and the distro binary
runs anyway):

```bash
TC=$(rustup which --toolchain 1.100.0 cargo)
PATH="$(dirname "$TC"):$PATH" "$TC" test -p byroredux --bin byroredux
```

Any change under `byroredux/src/` should be verified with that invocation
before pushing.

### Integration tests (require game data, `#[ignore]`d by default)

These parse real BSA/BA2 archives and NIF files. They are excluded from
`cargo test` and must be opted in explicitly:

```bash
# NIF parse-rate sweep (validates against per-game per-block-type baselines)
cargo test -p byroredux-nif --release --test parse_real_nifs -- --ignored

# BSA extraction
cargo test -p byroredux-bsa -- --ignored

# Per-game ESM structured-record counts
cargo test -p byroredux-plugin -- --ignored

# Regenerate NIF baselines after intentional parser changes
BYROREDUX_REGEN_BASELINES=1 cargo test -p byroredux-nif --release --test parse_real_nifs -- --ignored
```

### Vulkan validation test (requires Mesa lavapipe, runs in CI)

```bash
export VK_ICD_FILENAMES=/usr/share/vulkan/icd.d/lvp_icd.x86_64.json
export VK_INSTANCE_LAYERS=VK_LAYER_KHRONOS_validation
export RUST_LOG=error
xvfb-run --auto-servernum \
  cargo run -p byroredux -- --bench-frames 5
```

Fails if the Vulkan debug-messenger callback fires any `ERROR`-severity
message (printed as `[Vulkan] ...`).

### Smoke tests (require game data + a real GPU)

Manual end-to-end checks that can't run in CI. See
[`docs/smoke-tests/README.md`](smoke-tests/README.md). Currently:
- `m41-equip.sh` — FNV/Skyrim NPC equip pipeline
- `m-trees.sh` — SpeedTree billboard fallback

Pattern: launch engine with `--bench-frames N --bench-hold`, attach
`byro-dbg`, assert on console output.

---

## Running the Engine

The engine requires a Vulkan-capable display. Pre-compiled SPIR-V
shaders are embedded; no shader compilation step is needed unless you
edit GLSL.

### Single mesh

```bash
cargo run -- path/to/mesh.nif
cargo run -- mesh.nif --kf anim.kf
```

### Interior cell (game data required)

Run from each game's `Data/` directory — bare `--bsa` names resolve
against the current working directory, not the `--esm` location.

```bash
# Fallout New Vegas
cd ".../Fallout New Vegas/Data"
cargo run --release -- \
  --esm FalloutNV.esm \
  --cell GSProspectorSaloonInterior \
  --bsa "Fallout - Meshes.bsa" \
  --textures-bsa "Fallout - Textures.bsa" \
  --textures-bsa "Fallout - Textures2.bsa"

# Skyrim SE (the zero-suffixed archive discovers its numbered siblings)
cd ".../Skyrim Special Edition/Data"
cargo run --release -- \
  --esm Skyrim.esm \
  --cell WhiterunBanneredMare \
  --bsa "Skyrim - Meshes0.bsa" \
  --textures-bsa "Skyrim - Textures0.bsa"
```

For the full set of repro commands (including FO3, FO4, Oblivion,
Starfield), see [ROADMAP — Repro commands](../ROADMAP.md#repro-commands-for-every-bench-claim).

### Benchmarking + debug attach

```bash
# Run 300 frames, then hold open so byro-dbg can attach
cargo run --release -- \
  --esm FalloutNV.esm --cell GSProspectorSaloonInterior \
  --bsa "Fallout - Meshes.bsa" --textures-bsa "Fallout - Textures.bsa" \
  --bench-frames 300 --bench-hold

# In a second terminal
cargo run -p byro-dbg
# Commands: entities, tex.missing, tex.loaded, stats, screenshot, sys.accesses
```

---

## Recompiling Shaders

SPIR-V binaries in `crates/renderer/shaders/*.spv` are committed.
They are **not** recompiled automatically by `cargo build`. After
editing any `.vert`, `.frag`, or `.comp` file:

```bash
cd crates/renderer/shaders
glslangValidator -V <file>.vert -o <file>.vert.spv
glslangValidator -V <file>.frag -o <file>.frag.spv
glslangValidator -V <file>.comp -o <file>.comp.spv
```

Then commit both the GLSL and the `.spv`. **Mismatched SPIR-V is a HIGH
bug** (see #1447) — CI validates layout consistency but does not recompile.

---

## Game Data Paths

Integration tests and the renderer resolve game archives via environment
variables, falling back to canonical Steam install paths on Linux:

| Variable | Default fallback |
|---|---|
| `BYROREDUX_OBLIVION_DATA` | `~/.local/share/Steam/…/Oblivion/Data` |
| `BYROREDUX_FO3_DATA` | `~/.local/share/Steam/…/Fallout 3 goty/Data` |
| `BYROREDUX_FNV_DATA` | `~/.local/share/Steam/…/Fallout New Vegas/Data` |
| `BYROREDUX_SKYRIMSE_DATA` | `~/.local/share/Steam/…/Skyrim Special Edition/Data` |
| `BYROREDUX_FO4_DATA` | `~/.local/share/Steam/…/Fallout 4/Data` |
| `BYROREDUX_FO76_DATA` | `~/.local/share/Steam/…/Fallout76/Data` |
| `BYROREDUX_STARFIELD_DATA` | `~/.local/share/Steam/…/Starfield/Data` |

Setting the variable makes the corresponding `#[ignore]`d integration
tests runnable. The renderer also uses these paths when `--bsa` names
are relative (CWD must still be the game's `Data/` directory for the
engine binary itself).

---

## CI

The following jobs run on pushes and/or pull requests:

| Job | What it checks | GPU? |
|---|---|---|
| `issue-traceability` | Every issue a PR closes has a commit carrying `Fix #N` (or another GitHub closing keyword) | No |
| `source-integrity` | Tracked source/docs contain no raw NUL bytes that make grep treat a file as binary; every PRD under `docs/prd/` passes `scripts/check-prd-conformance.py` (self-test first) | No |
| `shader-artifacts` | Recompiles every first-party `.spv` from source and diffs against the checked-in binary (shader/artifact parity) | No |
| `cargo-test` | `cargo test --workspace`, then the same tests again with `BYRO_LOCK_ORDER_CHECK=1` (dynamic ABBA detector; supplements the always-enforced scheduler access-report proof) | No |
| `cargo-lint` | `cargo clippy --workspace --keep-going -D warnings`, the renderer unsafe-block gate, and the feature-gated `cargo check` / `cargo test` lanes | No |
| `nif-heap-allocation-bounds` | `cargo test` under `dhat-heap` — NIF parser heap-allocation budget regression | No |
| `vulkan-validation` | 5-frame headless bench through lavapipe + `VK_LAYER_KHRONOS_validation` | No (lavapipe) |

CI passes if: all unit tests pass (including the scheduler's zero-conflict /
zero-unknown static lock proof), no clippy warnings, no dynamically exercised
ABBA cycles are detected, no Vulkan `ERROR`-severity validation messages fire,
no shader source/artifact drift, and NIF heap allocation stays within budget.

The integration tests (`--ignored`) are not in CI — they require game
data files that cannot be redistributed.

The real-data corpus workflow (`.github/workflows/real-data-gates.yml`) is
manual-only because this repository currently has no registered
`byroredux-game-data` self-hosted runner. Its scheduled trigger is disabled;
dispatching it without that runner will queue the data jobs without executing
them. Run the suites above locally, and do not treat a queued or cancelled
workflow run as a passing gate. Restore the schedule after registering the
runner (#5905).

The closed-HIGH/CRITICAL regression pins — the `#[ignore]`d real-data tests behind
fixed HIGH issues — are listed in `.github/real-data-pins.txt` and run, one cargo
process per pin, by `scripts/run-real-data-pins.sh [filter]` (`--list` prints
them). The workflow's `closed-high-pins` job calls the same script, so a local run
is the same command. A new closed-HIGH real-data test appends one
`<lane> <test title>` line there; the hosted test
`every_real_data_pin_names_an_ignored_test_in_its_lane` fails if a title does not
resolve to an `#[ignore]`d `fn` in its lane (#6182, #6183). The
`rt-correctness.yml` golden-frame/Cornell gates are likewise manual-only (no
`byroredux-rt` runner): run `cargo test --release -p byroredux --test golden_frames
-- --ignored` on the RT dev box and regenerate with `BYROREDUX_REGEN_GOLDEN=1`
when a shader change moves a golden.

---

## Conventions

- **Commit messages**: Conventional Commits (`feat(nif): …`, `fix(renderer): …`, `docs: …`). Every issue closed by a PR needs its own commit-body closing line (`Fix #123`); CI prints and rejects the zero-citation set. No `Co-Authored-By` trailers.
- **Side-effect closures**: if one issue is manually closed because another fix resolved it incidentally, leave a GitHub close comment in the form `Resolved as a side effect of #123 in commit abcdef12`. This keeps the relationship discoverable even though no second fix commit exists.
- **Tests**: every new parser feature needs at least one unit test; every bug fix needs a regression test. Integration tests (`#[ignore]`) for real-data validation.
- **No unsafe without a SAFETY comment** explaining the invariant that makes it sound.
- **No per-game branches past the NIFAL / EXAL translation boundary** — new game quirks belong in the `Imported*` → `Canonical` translate step, not in the renderer or gameplay code.
- **PRD before development**: work that meets a trigger in [docs/prd/README.md §1](prd/README.md#1-when-a-prd-is-required) (new milestone, layer, crate or host contract; per-game promise change; ≥3 crates or ≥5 issues) has an APPROVED PRD before its first implementation issue. `python3 scripts/check-prd-conformance.py --strict docs/prd/<slug>.md` is the automatic half; the §8 rubric is the manual half; `/prd new` scaffolds and `/prd review` runs both.
- **Session-close ritual**: run `/session-close` before ending a working session to sync ROADMAP / HISTORY / README / docs/.

---

## See Also

- [Architecture Overview](engine/architecture.md) — workspace layout, design principles
- [ECS](engine/ecs.md) — how to add components, systems, and resources
- [NIF Parser](engine/nif-parser.md) — how to add a new block type
- [Testing](engine/testing.md) — test inventory and how to add tests
- [Debug CLI](engine/debug-cli.md) — live ECS inspection while the engine runs
- [ROADMAP.md](../ROADMAP.md) — active milestones and known issues
