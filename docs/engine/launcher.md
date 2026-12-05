# ByroRedux Launcher — public-facing front end

**Status**: PARTIAL. **P1 landed on 2026-08-30** with [`crates/boot-request/`](../../crates/boot-request/) (the
contract, 16 tests), the `expand_boot_request` seam in
[`boot/cli.rs`](../../byroredux/src/boot/cli.rs) (7 tests, including argv equivalence
against the documented CLI), [`crates/game-detect/`](../../crates/game-detect/)
(Steam discovery + validation + `[roots]` write-back, 38 tests), and
[`tools/byro-detect/`](../../tools/byro-detect/). Verified against six real
installs. **P2 landed too**: [`tools/byro-launcher/`](../../tools/byro-launcher/)
opens on eframe/glow with the Library, Play, and Details screens and supervises
the engine (window verified rendering all six detected games under a virtual
display). **P3 landed**: the settings model moved into `core`, persistence into
[`crates/settings-io/`](../../crates/settings-io/), and the launcher now has a
Settings screen with presets and a GPU pre-flight (24 launcher tests, 8 in
settings-io). **Library management landed**: adding or relinking an install
saves its data path immediately, opens its validation report, and keeps the
entry across restarts. Windows-registry and GOG discovery (§3.1), Continue and
compatibility (P4), and Mods (P5) remain open.

The **launcher** is the first thing a non-developer sees. It uses the shared
game profile registry to discover, check, and start installed games. The
[launcher guide](../../tools/byro-launcher/README.md) describes the current
workflow. This document records the design and remaining phases.

**Goal**: a person who owns Skyrim SE, has never opened a terminal, and has
never heard of a BSA can download ByroRedux, double-click it, and be walking
around Whiterun — with a clear, honest account of what works, what does not, and
what their machine can run.

**Non-goal**: replacing the argv surface. Development flags
(`--cornell-oracle`, `--bench-mode`, `--sf-smoke`, …) stay exactly as they are
and are never surfaced in the UI. The launcher targets *intent*; argv stays the
power/dev path. See §2.

---

## 0. The architectural decision: a separate process

**Decision: `byro-launcher` is a separate binary, rendering through `eframe`
on the `glow` (OpenGL) backend, that hands the engine a `BootRequest` file.**

Three independent arguments, in descending order of force.

### 0.1 The launcher must work when the engine does not

This is decisive on its own. The existing egui overlay
([`crates/debug-ui/`](../../crates/debug-ui/)) draws through
`egui-ash-renderer` **inside the Vulkan swapchain**, sequenced in `draw_frame`
right after the composite pass. It structurally cannot render a single pixel
until entry → instance → surface → physical device → logical device → allocator
→ swapchain → render pass → pipeline have all succeeded.

That makes it unusable as the screen where a user fixes a broken GPU
configuration, because the class of user who needs that screen is exactly the
class for whom device creation failed. An in-engine launcher would present, on
an unsupported GPU, as a process that exits to a terminal the user never opened.

The `glow` backend also matters here and not only for dependency hygiene: a
launcher on OpenGL 3.3 opens on machines where our Vulkan 1.3 + ray-query
requirement does not hold, which is precisely where it must open to say *why*.

### 0.2 Dependency isolation

A `wgpu` is already in the tree, pulled by `ruffle_render_wgpu`
([`crates/ui/Cargo.toml`](../../crates/ui/Cargo.toml)). The workspace's `egui`
series is whatever `egui-ash-renderer` admits without a second `egui` in the
tree (0.36 with `egui-ash-renderer` 0.13 since the 2026-10 dependency update).
`eframe` on the wgpu backend would pull a *third* GPU stack at a different wgpu
major; `eframe` on `glow` shares the `egui` pin, adds no wgpu, and links no
Vulkan. Re-confirmed on that update: the lockfile holds one `egui` (0.36.2) and
one `wgpu` (30.0.1), and `cargo tree -p byro-launcher -i wgpu` finds nothing.

**One cost this did not avoid, found by building it.** eframe hard-codes
`egui-winit`'s `clipboard` feature with no way to opt out, and Cargo unifies
features across a workspace build. `clipboard` pulls `smithay-clipboard`, whose
`Clipboard` holds a non-`Sync` `Receiver` — which broke `impl Resource for
DebugUiState` in a file that had not changed, because the workspace's own
`egui-winit` deliberately disables that feature. The fix was to wrap
`DebugUiState`'s `egui_winit::State` in a `Mutex` for `Sync` alone (every access
already holds `&mut self`, so `get_mut` takes no lock), plus a static assertion
naming the reason. That removes a latent fragility rather than working around
one: before this, any dependency anywhere in the workspace enabling an
egui-winit feature could break the engine build.

### 0.3 It matches what the audience already knows

Every game in the target lineage ships a launcher window with a Play button.
Meeting that expectation is free UX.

### 0.4 Refuted alternatives (recorded so they are not re-litigated)

| Alternative | Why rejected |
|---|---|
| In-engine pre-window state, reusing the egui overlay | Cannot render before device init (§0.1). Fatal. |
| A second `winit` window opened before `VulkanContext::new` | Solves ordering but not the *failure* case — a device-creation panic still kills the launcher window, and we would own two event loops in one process. |
| Extend the existing `--menu` Scaleform route into a main menu | Ruffle needs a wgpu device, so it inherits §0.1. `--menu` remains what it is: a *content* route for rendering game SWF menus. |
| GUI that composes an argv string | The flag surface is developer-shaped and changes constantly; the launcher would need a new widget every time a bench flag lands. §2 replaces this. |
| Web/Electron shell | A second runtime and an install-size regression for a native game. |

**Cost accepted**: a process boundary, and therefore a handoff contract that
must be designed rather than assumed. §2 is that contract.

---

## 1. Inventory — what already exists

The launcher is substantially a second, friendlier skin over two registries
that are already built, tested, and persisted. This section is the honest
accounting so the plan does not re-implement any of it.

| Piece | Location | State |
|---|---|---|
| **Game profile registry** | [`assets/debug_profiles.toml`](../../assets/debug_profiles.toml), [`byroredux/src/game_profiles.rs`](../../byroredux/src/game_profiles.rs), `GameProfileEntry` in [`crates/core/src/ecs/game_profiles.rs`](../../crates/core/src/ecs/game_profiles.rs) | **Done.** 6 profiles (`fnv`, `fo3`, `oblivion`, `skyrim_se`, `fo4`, `starfield`), each with `root`/`subdir`, `esm`, five archive categories (`default_bsas`, `_textures_`, `_scripts_`, `_sounds_`, `_materials_`), `new_game_cell` (a cell) or `new_game_worldspace`/`_grid`/`_radius` (an exterior grid), and `sample_cells`. Per-user override at `~/.byroredux/profiles.toml` already layers over the shipped file. |
| **Profile → argv expander** | [`byroredux/src/boot/cli.rs`](../../byroredux/src/boot/cli.rs) `expand_game_profile_args` | **Done.** `--game skyrim_se --new-game` already fans out to the full flag vector, with a `[defaults]` table that boots straight into a game/cell. |
| **Settings model** | [`crates/core/src/settings/`](../../crates/core/src/settings/) | **Done, and built for this.** `SettingEntry { id, section, label, description, value, default, control, restart_required }`; `SettingControl` is `Toggle` / `Slider{min,max,step,unit}` / `Choice{options}`; `SettingsRegistry` validates on `register` and `set`. Its module doc already states it exists so that "native game menus later" need not depend on a menu implementation. |
| **Settings persistence** | [`byroredux/src/settings_io.rs`](../../byroredux/src/settings_io.rs) | **Done.** Versioned TOML (`SETTINGS_VERSION = 1`), `(id, value)` pairs overlaid onto freshly-registered defaults, unknown/stale keys skipped individually. Path overridable via `BYROREDUX_SETTINGS_PATH`. Atomic write shared with the save container (#3472). |
| **Settings applied pre-device** | [`byroredux/src/main.rs`](../../byroredux/src/main.rs) `install_universal_settings` | **Done, and load-bearing for §4.** The registry is loaded *before* `VulkanContext` is created, and the persisted `render.upscaler` choice already drives renderer config at that point specifically to avoid a first-frame upscaler rebuild. A launcher that writes the settings file therefore already steers device setup with zero engine changes. |
| **Panel harness** | [`crates/debug-ui/src/panels/`](../../crates/debug-ui/src/panels/) | **Reusable pattern, not reusable code.** Snapshot-in (`PanelSnapshot`) / outputs-out (`PanelOutputs`) with a player-facing `GameMenuState`/`GameMenuPage` pause menu and a `draw_player_setting` renderer. The *shape* is what §4 adopts. |
| **Save slots on disk** | [`crates/save/src/disk.rs`](../../crates/save/src/disk.rs) | **Partly done.** `save_<slot>.ess`, atomic write + ring, `list_slots`, `slots_by_recency`. Root from `BYROREDUX_SAVE_DIR`, default `saves`. |
| **Per-game compatibility data** | [`ROADMAP.md`](../../ROADMAP.md) compat matrix | **Done as prose.** Per-game archive format, NIF clean/recoverable parse rates, and which cells are known-good. Not machine-readable — see §5. |
| **Mod runtime** | [`crates/mod-runtime/`](../../crates/mod-runtime/) | **Early.** `PrincipalId` / `Principal` / `CapabilityId` / `CapabilitySet` identity and capability plumbing. No load-order model. Deferred to P4. |

**What genuinely does not exist**, and is therefore the actual work:

1. Install detection (§3). `DEFAULT_GAMES_ROOT` is
   `/mnt/data/SteamLibrary/steamapps/common` — one developer's box.
2. Pre-launch validation and a readable report (§3.2).
3. A stable, intent-shaped boot contract (§2).
4. Machine-readable per-game compatibility (§5).
5. Save-slot display metadata (§6) — the `.ess` container has a 32-byte binary
   header with no human-readable fields.
6. Graphics presets and a hardware pre-flight (§4.3).

---

## 2. The `BootRequest` contract

**This is the most important new artifact and the one most expensive to get
wrong**, because it is the boundary between a UI we want to keep simple and a
flag surface we want to keep free.

### 2.1 Rule

> The launcher emits **intent**, never flags. The engine owns the translation
> from intent to its own internals.

A GUI over argv would have to grow whenever a development flag lands. A GUI
over intent does not: `--cornell-oracle` is not an intent a player can hold.

### 2.2 Shape

New crate `crates/boot-request/`, depended on by both `byro-launcher` and
`byroredux`, so the two cannot drift. Serde-derived, TOML on disk.

```toml
# The request shape, read via `--boot <path>`.
# Every path is absolute: nothing in the engine expands `~`.
version = 1

[game]
profile   = "skyrim_se"                              # GameProfileEntry key
data_dir  = "/games/Skyrim Special Edition/Data"     # already resolved, absolute
esm       = "Dawnguard.esm"                          # main plugin
masters   = ["Skyrim.esm", "Update.esm"]             # ordered; joined against data_dir

[game.archives]
meshes    = ["Skyrim - Meshes0.bsa"]
textures  = ["Skyrim - Textures0.bsa"]
scripts   = ["Skyrim - Misc.bsa"]
sounds    = ["Skyrim - Sounds.bsa"]
materials = []

[action]
kind = "new_game"
# kind = "continue";  slot = 3
# kind = "cell";      edid = "WhiterunBanneredMare"
# kind = "grid";      worldspace = "Tamriel"; x = 5; y = -24; radius = 1

[settings]
path = "/home/u/.config/byroredux/settings.toml"     # §4; the registry file

[mods]                                               # LMC-ID-006; written by --import-load-order
load_order = ["FalloutNV.esm", "YUP.esm", "WMX.esp"]  # active plugins in load order, by file name
roots = ["/mo2/mods/YUP", "/mo2/mods/WMX"]           # mod roots, lowest priority first
imported_from = "/mo2/profiles/Default"              # display only
```

Two files beside `profiles.toml` hold a request (#7746). `boot.toml` is the
player's: `--import-load-order --write` puts `[mods]` there. The launcher only
reads it, and writes each Play click to `launcher-boot.toml`, which takes
`boot.toml`'s `[mods]` and `[settings]` when both name the same install.

### 2.3 Engine side

One new flag, `--boot <path>`, handled in
[`boot/cli.rs`](../../byroredux/src/boot/cli.rs) at the **same seam** as
`expand_game_profile_args` and by the same mechanism: a `BootRequest` expands
into the argv vector the rest of the binary already consumes. Nothing
downstream of that function learns the launcher exists.

```
run()
  └── args = expand_boot_request(args)      # NEW — --boot <path> → argv
      └── args = expand_game_profile_args(args)   # existing — --game <key> → argv
```

Placing `expand_boot_request` *before* the profile expander means a
`BootRequest` may legitimately emit `--game <key>` and let the existing,
already-tested expander do the archive fan-out. The launcher only writes
explicit paths when it detected an install the shipped profile does not
describe.

### 2.4 Precedence

Explicit argv always wins over `--boot` and `--game`, so a developer can
override one field of a launcher-written request without editing TOML. Most
flags are read at their first occurrence, so generated ones follow the typed
ones. Mesh, texture, sound and material archives and `--mod-root` give a later
entry priority, so generated ones go ahead of the typed ones (#7747):

```
cargo run -- --boot ~/.byroredux/launcher-boot.toml --cell WhiterunBanneredMare
```

This mirrors the precedence `expand_game_profile_args` already implements
(`--game` beats `[defaults].game`; other load flags suppress the default).

### 2.5 Versioning

`version = 1` is checked strictly. An unknown version is a launcher/engine
mismatch, which is a *user-visible install problem*, not a parse warning — the
engine refuses with a message naming both versions rather than half-loading.

### 2.6 Profiles-file agreement (#5294)

The launcher's `--profiles <path>` flag selects the file detection validates
against and `[roots]` writes land in. The engine it spawns receives that same
path as `$BYRO_PROFILES`, which `profiles::load_default` honours for *every*
per-user layer — the profile merge and both `[roots]` passes — so a game shown
"ready" in a `--profiles` launcher resolves through the same file in the
engine. Without the env var the engine reads `~/.byroredux/profiles.toml`
only; `byro-detect --write --profiles <path>` edits a file the engine never
reads unless the engine is started with `BYRO_PROFILES=<path>` (its `--help`
says so). Pre-#5294 the engine ignored a custom path entirely and the
launcher's argument scan was loose — a typo like `--profile x` silently
retargeted real writes at the default file.

The engine inherits the launcher's working directory when that directory
provides `assets/debug_profiles.toml`. This keeps both processes on the same
catalog in a source checkout, where Cargo puts the binaries under
`target/<profile>/`. Otherwise, the engine starts from its executable directory.

---

## 3. Install detection and validation

The single largest UX gap, and the highest-value early work.

### 3.1 Detection

A saved `[roots]` entry takes precedence over Steam discovery for the same
game profile. The library shows one install per profile.

| Source | Method |
|---|---|
| **Steam** | Parse `steamapps/libraryfolders.vdf` for every library path, then each library's `steamapps/appmanifest_<appid>.acf` for `installdir`. Known appids: Oblivion 22330, FO3 GOTY 22370, FNV 22380, Skyrim SE 489830, FO4 377160, Starfield 1716740. |
| **Steam root** | Linux: `~/.steam/steam`, `~/.local/share/Steam`, plus Flatpak `~/.var/app/com.valvesoftware.Steam/data/Steam`. Windows: `HKCU\Software\Valve\Steam\SteamPath`. macOS: out of scope. |
| **GOG** | Windows registry `HKLM\SOFTWARE\WOW6432Node\GOG.com\Games\<id>\path`. Linux: Heroic/Lutris config JSON. |
| **Bethesda registry keys** | Windows `HKLM\SOFTWARE\WOW6432Node\Bethesda Softworks\<Game>\Installed Path` — still present for older titles. |
| **Manual** | **Add game…** opens the native folder picker (`rfd`). The launcher checks for a known main plugin in the chosen folder or its `Data` subfolder. |
| **Existing config** | Read the selected profiles file's `[roots]` entries before Steam discovery. The engine's separate shared-root resolution follows `--games-root`, `[defaults].games_root`, `BYROREDUX_GAMES_ROOT`, then the built-in default (`resolve_games_root`, #7189). |

Steam discovery, existing config, and manual selection are available today.
Automatic GOG and Windows registry probes remain design work. Use **Add game…**
for an install from another source.

Adding a recognized game or changing its folder writes that profile's path
under `[roots]` in the selected profiles file. **Change folder…** requires the
same game's main plugin in the replacement folder. A recognized install with
missing archives can still be saved and repaired later. Launch rechecks the
files and records the selected path for the engine. The headless equivalent
uses `byro-detect --write` to save discovered paths.

**How the write-back is shaped, and why it is not a profile block.** The obvious
form — emit a full `[profiles.<key>]` block with the detected `root` — is wrong.
`merge_from` merges by *whole-entry replacement*, so a user block shadows the
shipped one entirely; a write-back carrying a copy of today's archive lists
would silently freeze them, and a later engine update that adds an archive to a
shipped profile would have no effect on any machine detection had ever touched.

So detection writes a narrower thing, a `[roots]` table applied over the merged
registry and touching only `root`:

```toml
[roots]
fnv = "/mnt/data/SteamLibrary/steamapps/common/Fallout New Vegas/Data"
```

It cannot clobber curated profile data, which is also what makes it safe to
write without asking (§12 Q3). `apply_root_overrides` in
[`profiles.rs`](../../crates/game-detect/src/profiles.rs) is the whole rule, and
is unit-tested against a registry whose archive lists must survive.

`DEFAULT_GAMES_ROOT` should stop being a Linux-Steam-specific literal and
become a last-resort after detection fails — the constant stays for
compatibility, but it is no longer the first answer.

### 3.2 Validation

Detection alone is not user-friendly; *validation with a readable verdict* is.
For a candidate install, before enabling Play:

1. `data_dir` exists and is readable.
2. The profile's `esm` exists; record its size and mtime.
3. Every archive in all five categories exists — **accounting for the
   sibling auto-load rule**: a `…0`-suffixed archive opens the whole
   zero-based series (`Textures0.bsa` → `Textures1..8`), per
   [`asset_provider/archive.rs`](../../byroredux/src/asset_provider/), so
   absent `Textures1.bsa` beside a present `Textures0.bsa` is not a finding.
4. Optional archives (Creation Club / Anniversary, DLC) are reported as
   present/absent, never as errors — the CC set varies per account.
5. Archive headers parse: open each with `byroredux-bsa` and read the header
   only. This catches a truncated download or a mod-manager-mangled archive
   *before* the engine renders an empty cell.
6. Free disk space for saves; write-permission probe on the save directory.

The result is a `ValidationReport` with one row per check at
`Ok` / `Warn` / `Fail`, rendered as plain sentences:

> **Fallout 4** — ready, with warnings
> ✓ `Fallout4.esm` (base game)
> ✓ Meshes: 2 archives · Textures: 9 archives
> ⚠ `DLCCoast - Main.ba2` missing — Far Harbor content will not load
> ✗ Materials archive `Fallout4 - Materials.ba2` missing — surfaces will render untextured

The current behaviour for every one of those rows is a line on stderr, or
silence followed by a visually broken scene. Converting them into a pre-launch
report is the plan's clearest single improvement.

### 3.3 Reuse, not duplication

Validation must call the real readers (`byroredux-bsa` for headers,
`byroredux-plugin` for the ESM `HEDR`), not re-implement file sniffing. Both
crates are renderer-independent and already build without Vulkan, so the
launcher can link them directly. **A validator that disagrees with the engine
is worse than no validator**, so there must be exactly one implementation of
"can this archive be opened".

---

## 4. Settings: one model, two skins

### 4.1 Rule

> Launcher and in-game menu share the **model** (`SettingsRegistry` snapshot in,
> `SettingChange` out), never the **widgets**.

This is already the architecture of
[`panels/`](../../crates/debug-ui/src/panels/) — `PanelSnapshot` in,
`PanelOutputs` out — and it is already the stated purpose of
`crates/core/src/settings/`. The launcher adopts it rather than inventing a
parallel notion of "graphics options".

### 4.2 Mechanism

The obstacle: settings are registered by *engine* code
(`byroredux_debug_ui::register_builtin_settings`,
`interaction::register_input_settings`) that the launcher must not link, since
`debug-ui` pulls `egui-ash-renderer` and therefore Vulkan.

Resolution — move registration down, not up. All three steps landed:

1. The built-in registrations are now
   [`core::settings::builtin`](../../crates/core/src/settings/builtin.rs) —
   pure `SettingEntry` constructions, nothing about them needed `egui`.
   `debug-ui` re-exports the names it used to own.
2. Persistence became [`crates/settings-io/`](../../crates/settings-io/) rather
   than a module in `core`: it needs `toml`, and `core` is depended on by
   everything. That required moving `atomic_write` from `save::disk` into
   [`core::atomic_file`](../../crates/core/src/atomic_file.rs) — it is plain
   `std` file IO with no save-format knowledge, and three writers now share the
   durability contract #3472 established for two.
3. The engine, unchanged, reads that file before `VulkanContext::new`
   ([`install_universal_settings`](../../byroredux/src/main.rs), `main.rs`).

**A data-loss bug this exposed.** The two front ends do not register the same
settings: the engine registers the built-ins *and* the input bindings, the
launcher only the built-ins (key rebinding is not a launcher feature). Saving
replaced the file wholesale, so opening the launcher once would have silently
erased every key the player had rebound. `save_to_path` now merges over the
stored keys it does not recognise, which protects the engine from itself too — a
subsystem that has not registered yet at save time no longer costs the user its
values.

**Its sequel, for keys both sides know (#5162).** Each front end loads the file
once, and both still wrote *every* entry they registered: change FOV in game,
toggle anything in the launcher afterwards, and the launcher's boot-time FOV
was written back (and the engine did the same to launcher edits made while it
ran). `SettingsPersistence` now keeps a baseline — the value each id had when
this front end last loaded or saved it, shared by every clone — and `save`
writes only the ids whose value moved off it. The launcher also reloads the
file when its Settings screen opens and when the engine exits, so it never
shows, or edits from, a stale value.

The `restart_required` flag on `SettingEntry` becomes meaningful for the first
time: in the launcher, *nothing* is restart-required, because the process has
not started. The launcher can therefore expose settings the in-game menu must
grey out.

### 4.3 Presets and hardware pre-flight

Two additions that are launcher-specific and do not belong in the registry:

**Presets.** `Low` / `Medium` / `High` / `Ultra` / `Custom` as named bundles of
`(id, value)` pairs shipped in
[`assets/graphics_presets.toml`](../../assets/graphics_presets.toml). Selecting a
preset applies its pairs through `SettingsRegistry::set`, so preset values are
validated by the same bounds as manual edits — a preset cannot smuggle an
out-of-range slider past the registry. Editing any control afterwards switches
the label to `Custom` without discarding values.

**Honest scope**: a preset can only move settings that are *registered*, and the
shipped file sets a rung only where its trade has been measured. Today the presets
move the upscaler and the terrain displacement patches: Low turns them off
(`render.terrain_patch_amplitude_m` = 0) and Medium raises their fine-mesh threshold
(`render.terrain_patch_fine_threshold_px2` = 512, every patch coarse at 480 render
lines), as measured in [terrain-displacement.md §8.7–§8.9](terrain-displacement.md). The mechanism is general — adding a
shadow-distance or texture-quality setting extends the presets by editing the
TOML, no code change — but this is not yet a quality ladder. Tests fail the build
if a preset names a setting the registry refuses or does not have, or if the
presets don't all name the same settings (a setting one rung leaves out would
keep the previous rung's value).

**Pre-flight.** Query the GPU before offering presets. The launcher links
`ash` (already a workspace dep, and enumerating adapters does not require a
successful logical device) to read:

- Vulkan API version ≥ 1.3.
- `VK_KHR_ray_query` / `VK_KHR_acceleration_structure` present.
- `VkPhysicalDeviceMemoryProperties` device-local heap size.

Then state the verdict plainly. The project's own floor is ~6 GB VRAM for the
RT path; below it the launcher should default to the non-RT configuration and
say so, rather than let the user pick Ultra and meet a device loss:

> Detected: NVIDIA RTX 3060 (6 GB) · Vulkan 1.3 · ray query supported
> Recommended preset: **Medium**. Ray-traced GI is enabled but reflections are
> off at this VRAM budget.

A machine that fails the API/extension check gets an explicit, non-fatal
screen naming the missing capability — the §0.1 scenario, and the reason the
launcher renders on OpenGL. The blocker is also surfaced on the Library screen,
since it should be read *before* Play is pressed.

**A selection bug the first real probe caught.** Choosing the adapter with the
most device-local memory picked Mesa's **llvmpipe** over an RTX 4070 Ti and
reported "30.0 GB", because a software rasterizer maps all of system RAM as
device-local — and then recommended a preset off that fiction. Selection now
ranks by device *class* first (`Discrete > Integrated > Virtual > Other > Cpu`)
and only then by memory, and a CPU-type adapter is reported as its own blocker:
the engine would run, far too slowly to play. Q5 below is answered by the same
run — instance-level enumeration works with no logical device.

---

### 4.4 Adding a gameplay setting (the registration contract)

The contract a subsystem follows to add one setting, written down because no other design owns it
(Player archery PRD, BOW-SET; the first setting whose default differs per game and whose consumer is
gameplay code, not a renderer). The facts are those of `crates/core/src/settings/`, `settings_io.rs` and
`install_universal_settings`:

- **One typed entry.** A `SettingEntry` built with `toggle`, `slider` or `choice` carries the id
  (`section.name`, such as `gameplay.field_of_view`), label, description, default and control. `register`
  validates it and rejects a duplicate id. A choice's allowed values are its `SettingChoice` list, and `set`
  rejects any other value.
- **Registered before load.** The owning module registers in `install_universal_settings`
  (`interaction::register_input_settings` is the pattern), before the stored file is read, so a stored
  value overlays the freshly registered default.
- **A default known only at launch** is seeded with `SettingsRegistry::set_default`, as the music level is
  (`MUSIC_VOLUME_SETTING_ID`, seeded before `settings_io::load` from the CLI arguments): a value still at the old
  default follows the new one and a value the player moved stays. A default that needs the loaded plugin (the
  per-game trajectory of BOW-SET-002) is only known after the index loads, so `bow::install_bow_model` seeds it
  then, after the stored values; the same rule holds, so a stored choice that differs from the registered default
  wins, and one equal to it follows the game's.
- **Persisted in the settings file, never in a save.** `settings.toml` (`SETTINGS_VERSION = 1`) holds
  `(id, value)` pairs and only the ids whose value moved off the loaded baseline are written; a stale or
  unknown key is skipped on load. A setting that changes where an arrow lands is a player preference, so it
  rides this file and not the `BYRSAVE` snapshot.
- **Read where it is used.** Gameplay code reads `SettingsRegistry` (`world.resource::<SettingsRegistry>()`)
  at the point of use; it holds no copy. A choice the engine cannot honour yet (ballistic arrows) stays in
  the list and the reader resolves it to the supported value and says so, rather than the entry being
  withheld, so the stored choice survives until the feature exists.
- **Shown by `settings.status`** (every registered entry and the persistence path). Whether a menu page lists a new
  section is checked when the entry lands (§4.1: the menus render the registry snapshot, not hand-written rows).

## 5. Compatibility, surfaced honestly

The project supports seven titles at genuinely different maturity. A launcher
that shows six identical Play buttons is lying by omission.

Add *assets/compatibility.toml* (not yet built), machine-readable, one block per profile,
authored from the [`ROADMAP.md`](../../ROADMAP.md) compat matrix:

```toml
[skyrim_se]
tier         = "playable"          # playable | partial | experimental
summary      = "Interiors and exteriors load. NPCs, combat, and saves work."
known_issues = ["No dialogue", "Weather is static"]
verified     = ["WhiterunBanneredMare", "BleakFallsBarrow01"]

[starfield]
tier         = "experimental"
summary      = "A single interior loads. Most systems are untested."
known_issues = ["Materials require materialsbeta.cdb", "No exterior support"]
verified     = ["Cydonia interior"]
```

Rendered as a badge plus one sentence on each game card, with the issue list
one click away. The tier gates nothing — an experimental game still launches —
it only sets expectation.

**Maintenance rule**: this file is a `/session-close` sync target alongside
ROADMAP/HISTORY. A compatibility claim that rots is worse than none, and this
is the one launcher artifact whose accuracy decays on its own.

---

## 6. Continue — save slots

### 6.1 The constraint

`.ess` is a 32-byte binary header (magic, `FORMAT_MAJOR`, `FORMAT_MINOR`,
schema fingerprint, CRC32, payload length) followed by a `serde_json` dump of
the entire world
([`crates/save/src/snapshot.rs`](../../crates/save/src/snapshot.rs)). There is
**no** human-readable metadata: no game, no cell, no timestamp, no playtime, no
player name. Producing a save list means either decoding a whole-world JSON
blob in the launcher — while holding the engine's schema fingerprint, which the
launcher cannot compute without linking the save registry — or changing the
format.

### 6.2 Resolution: a sidecar, not a format bump

Write `save_<slot>.json` beside `save_<slot>.ess`, through the same
`disk::atomic_write` already shared with `settings_io` (#3472):

```json
{ "version": 1, "slot": 3, "profile": "skyrim_se", "game_name": "Skyrim Special Edition",
  "location": "Whiterun", "cell": "WhiterunBanneredMare", "level": 4,
  "playtime_secs": 8134, "saved_at": "2026-08-30T14:02:11Z",
  "engine_format_major": 10, "schema_fingerprint": "0x…", "screenshot": "save_3.png" }
```

Rationale for the sidecar over extending the container: `FORMAT_MAJOR` is
already at 10, `decode` refuses any mismatch, and **no migrator chain exists** —
a bump invalidates every existing save for a cosmetic feature. The sidecar
touches nothing. A missing or corrupt sidecar degrades to "Slot 3 — no details",
never to a failed listing.

The launcher compares `engine_format_major` and `schema_fingerprint` against its
own build and marks incompatible slots as *unloadable, with the reason*, instead
of letting the user press Continue into a `SchemaMismatch` error.

Screenshot capture reuses the existing debug-server screenshot path
([`crates/debug-server/src/system.rs`](../../crates/debug-server/src/system.rs)).

---

## 7. Mods — deferred, but not designed away

`crates/mod-runtime` today carries identity and capability primitives
(`Principal`, `CapabilityId`, `CapabilitySet`) and no load-order model. Given
[`docs/engine/sandboxed-linked-mods.md`](sandboxed-linked-mods.md) and the
content-addressed-FormId direction, load order is a design question in its own
right and must not be improvised inside a launcher sprint.

P4 scope, when it comes: enumerate plugins in `data_dir`, read each `TES4`
header for its `MAST` list, topologically sort by declared masters, let the user
reorder within that constraint, and write the result to
`BootRequest.mods.load_order`. The `[mods]` table exists in the v1 contract from
day one, empty, so adding it later is not a `version` bump.

---

## 8. Screens

The current library shows each game's path and file status. **Manage** and
**Fix install** open its file report with **Check files** and **Change folder…**.
A single launch action appears directly on the card and report. Multiple
actions appear in **Launch…**. **Explore** opens a profile's sample cell.

The following diagram shows the planned layout with compatibility and saves.

```
┌─ Library ──────────────────────────────────────────────┐
│  ┌──────────┐ ┌──────────┐ ┌──────────┐               │
│  │ Skyrim SE│ │ Fallout 4│ │ Starfield│  [+ Add game] │
│  │ PLAYABLE │ │ PARTIAL  │ │  EXPERIM.│               │
│  │ ✓ ready  │ │ ⚠ 1 warn │ │ ✓ ready  │               │
│  └──────────┘ └──────────┘ └──────────┘               │
└────────────────────────────────────────────────────────┘
        │                    │                  │
   [Play ▸]            [Details]          [Settings]
        │                    │                  │
   ┌────┴─────┐    ┌─────────┴────────┐  ┌──────┴──────┐
   │ New game │    │ Validation report│  │ Graphics    │
   │ Continue │    │ Known issues     │  │ Audio       │
   │ Load ▸   │    │ Paths / archives │  │ Controls    │
   └──────────┘    └──────────────────┘  │ Advanced    │
                                          └─────────────┘
```

Rules:

- A single start action is one click away when validation passes.
- A failed validation surfaces **Fix install**, which opens the file report.
- Advanced settings are behind a disclosure, not a separate mode. The console
  and debug overlay are never mentioned.
- The launcher stays open behind the engine and shows a log tail on abnormal
  exit, so a crash produces a readable window rather than a vanished process.
  This is the §0.1 promise carried through the whole session.

---

## 9. Crate layout

```
crates/boot-request/        NEW — BootRequest types + TOML (de)serialisation.
                                 Serde only; no GPU, no engine deps.
                                 Linked by both launcher and byroredux.
crates/game-detect/         NEW — Steam probing + ValidationReport + the
                                 `[roots]` override format + the game-profile
                                 loader (moved out of the binary, §12 Q6).
                                 Links byroredux-bsa for header-only checks
                                 and for the numeric-sibling naming rule
                                 (§3.3). No GPU.
tools/byro-launcher/        NEW — the eframe/glow binary. UI only; all logic
                                 lives in the two crates above so it is testable
                                 without a window.
crates/core/src/settings/   MOVED — built-in SettingEntry registrations, out of
                                 debug-ui, so the launcher can build the same
                                 registry without linking Vulkan (§4.2).
crates/core/src/atomic_file.rs  MOVED — durable file replace, out of save::disk,
                                 now shared by the save ring, the settings
                                 registry, and the launcher.
crates/settings-io/         NEW — settings persistence + graphics presets. Its
                                 own crate so `core` does not gain `toml`.
```

New dependencies: `eframe 0.33` (`glow` feature, `default-features = false`),
`rfd` (native file dialogs), `keyvalues-parser` or equivalent for VDF, and on
Windows `winreg`. `ash` and `serde` are already workspace deps.

**Invariant**: `byro-launcher` must contain no logic that is not also reachable
from a unit test without a window or a GPU. Detection, validation, preset
application, and `BootRequest` round-tripping are all pure functions over paths
and structs.

---

## 10. Rollout

Each phase ends at a gate that is demonstrable to someone who is not us.

### P1 — Boot contract and detection *(no GUI)*

1. ~~`crates/boot-request` with round-trip tests and strict `version`
   handling.~~ **Landed.** Every `Action` variant round-trips; an unknown
   version is refused *by version*, not by a field-level parse error, so the
   user is told to reinstall rather than shown a confusing schema complaint.
2. ~~`expand_boot_request` in `boot/cli.rs`, ahead of `expand_game_profile_args`;
   argv precedence per §2.4.~~ **Landed.** Argv without `--boot` passes through
   byte-for-byte, so the seam is inert for every existing invocation.
3. ~~`crates/game-detect`: Steam VDF/ACF walk, GOG and registry probes, the
   `ValidationReport`, and profile write-back to
   `~/.byroredux/profiles.toml`.~~ **Landed, except the GOG and registry
   probes** (see §3.1). The profile loader moved here from the binary so the
   launcher reads the same registry the engine launches from (§12 Q6).
4. ~~A `byro-dbg`-style CLI front end (`byro-detect`) that prints the
   report.~~ **Landed.** `--write` records the `[roots]` table.

**Gate**: on a machine with no `BYROREDUX_GAMES_ROOT` and no hand-edited
profile, `byro-detect` finds every installed target title and
`cargo run -- --boot <written file>` reaches a rendered cell. This is the phase
that makes `--game <key>` correct off the dev box, and it ships value before any
window exists.

### P2 — The launcher window

1. ~~`tools/byro-launcher`, eframe/glow, Library + Play + Details screens.~~
   **Landed.** `eframe 0.33` on `glow` shares the pinned `egui 0.33` and pulls
   no wgpu — verified with `cargo tree`, one `egui` and one `wgpu` in the
   lockfile.
2. ~~Detection on first run and a manual folder picker.~~ **Landed** (`rfd`
   on `xdg-portal`). **Add game…** and **Change folder…** persist the selected
   game path and open its validation report.
3. ~~Launch by spawning `byroredux --boot <path>`; stay resident; tail the log
   and surface a non-zero exit.~~ **Landed**, with the argv shape, exit
   classification, and bounded log tail tested against a stub engine.

**Gate**: a clean machine, no terminal, double-click to a walkable Whiterun.
The clean-machine Whiterun check remains open. On 2026-11-29, the source-built
launcher passed an end-to-end trial on a virtual X11 display with real Fallout:
New Vegas data and temporary profiles, settings, and save paths. The trial
added the install through the native folder picker, rejected an empty
replacement folder, saved a valid replacement, and reopened the library with
that path. **Launch… → Explore GSProspectorSaloonInterior** rendered the
Prospector Saloon from the relinked folder.

### P3 — Settings and pre-flight

1. ~~Extract built-in settings registration out of `debug-ui` (§4.2).~~
   **Landed**, along with the persistence crate and the unknown-key
   preservation fix that the two-registry split made necessary.
2. ~~Settings screen driven by the shared registry; write through
   `settings_io`.~~ **Landed.**
3. ~~`assets/graphics_presets.toml` + preset application.~~ **Landed**, with the
   scope caveat in §4.3.
4. ~~`ash` adapter enumeration, VRAM/extension pre-flight, recommended
   preset.~~ **Landed**, after fixing the llvmpipe selection bug in §4.3.

**Gate**: changing a graphics setting in the launcher measurably changes the
next launch, with no engine code aware the launcher exists. A machine without
ray-query gets a clear explanation instead of a failed launch. *Structurally
met, not yet demonstrated end-to-end*: the launcher writes through the same
persistence the engine reads before `VulkanContext::new`, and the pre-flight
reports the real adapter (verified: `NVIDIA GeForce RTX 4070 Ti · 12.0 GB ·
Vulkan 1.4 · ray query`) — but no run has yet changed a setting in the launcher
and observed the engine come up differently.

### P4 — Continue and compatibility

1. `save_<slot>.json` sidecar written at save time; screenshot capture.
2. Save list with metadata, thumbnails, and explicit incompatible-slot marking.
3. *assets/compatibility.toml* + badges; added to the `/session-close` sync set.

**Gate**: quit mid-cell, relaunch, Continue, resume in place.

### P5 — Mods

Per §7, after the load-order design lands.

---

## 11. Out of scope

- Downloading, installing, or patching game content. ByroRedux redistributes no
  Bethesda data and the launcher must not appear to source any.
- A mod browser or any network service. P1–P4 make zero network requests; this
  is a deliberate property worth stating in the UI.
- Self-update. Distribution is unsolved and orthogonal.
- Controller remapping UI. Input settings are exposed through the shared
  registry; a binding capture UI is separate work.
- macOS. No Vulkan target today.

---

## 12. Open questions

| # | Question | Why it matters | Proposed answer |
|---|---|---|---|
| Q1 | Does the launcher stay resident, or exec-and-exit? | Resident gives crash reporting (§8); exec-and-exit is simpler and frees ~40 MB. | **Resident.** The crash-visibility argument is the same one that produced §0.1. |
| Q2 | Where does `~/.byroredux/` live on Windows? | Config path portability. | **Half answered already**: `settings_io::discover_settings_path` resolves `%APPDATA%` / `~/Library/Application Support` / `$XDG_CONFIG_HOME` / `~/.config` today. Only `profiles.toml` still hard-codes `~/.byroredux`. Move it onto the same resolver, keeping `~/.byroredux` as an honoured legacy path so no dev box breaks. |
| Q3 | Should detection auto-write profile overrides, or ask? | Silent writes to a file a developer hand-edits are hostile. | **Answered by the `[roots]` design** (§3.1): the write cannot touch a `[profiles.*]` block or `[defaults]`, and previously-remembered roots survive a run that finds fewer games, so it is safe without asking. `byro-detect` still requires an explicit `--write`. |
| Q4 | One `settings.toml` for all games, or per-profile? | Different games plausibly want different presets. | Start global (matches today). Add a per-profile overlay only when a concrete need appears. |
| Q5 | Can `ash` enumerate adapters when `vkCreateDevice` would fail? | The §4.3 pre-flight depends on it. | **Yes, verified.** `probe_describes_this_machine` (ignored by default; needs a driver) enumerates and reads properties, memory heaps, and extensions with no logical device. Still unverified on a machine that genuinely lacks ray-query — the blocker *decision* is unit-tested, the driver behaviour there is not. |
| Q6 | Does the shipped `debug_profiles.toml` become the launcher's catalogue, or does the launcher get its own? | Two catalogues would drift. | **Settled: one file.** The loader moved out of the binary into `game-detect::profiles`, and `catalog_matches_shipped_profiles` pins each Steam `installdir` against its profile's `subdir` so detection and `--game <key>` cannot resolve to different folders. The "debug" name should still be retired. |

---

## 13. Testing

- **Unit**: `BootRequest` round-trip; version-mismatch refusal; argv precedence;
  VDF/ACF parsing against checked-in fixture files; `ValidationReport` over a
  synthetic data dir with each failure mode injected; preset application through
  registry bounds.
- **Integration**: `expand_boot_request` → argv equivalence against the
  hand-written flag vectors in [`README.md`](../../README.md#run), so the
  contract provably reaches the same engine state as the documented CLI.
- **Smoke** (`docs/smoke-tests/`, per the existing `--bench-hold` + `byro-dbg`
  pattern): write a `BootRequest` for Skyrim SE `WhiterunBanneredMare`, launch
  through it, assert entity count and a clean `tex.missing`.
- **Library trial**: use the [separate profiles file](../../tools/byro-launcher/README.md)
  from the launcher guide. Add an install, close and reopen the library,
  and check the saved path. Use **Change folder…** with a replacement folder
  for the same game, then **Check files** and an **Explore** action. Verify the
  selected cell renders in the engine window.
- **Manual matrix**: each of the six profiles, detected and validated, on the
  dev box; at minimum one clean-machine pass before P2's gate is claimed.
