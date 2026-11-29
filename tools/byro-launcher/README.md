# byro-launcher

Find and manage installed games, then launch them with ByroRedux.

```bash
cargo build --release -p byroredux -p byro-launcher
./target/release/byro-launcher
```

Run those commands from the checkout root. In a prebuilt release, run
`./byro-launcher` from the extracted folder. For a trial with a separate game
library from a source build, use:

```bash
trial_dir=$(mktemp -d)
./target/release/byro-launcher --profiles "$trial_dir/profiles.toml"
```

`--profiles` parsing is strict (#5294): a typo (`--profile x`), a bare
trailing `--profiles`, or a flag where the path belongs is a usage error
(exit 2), never a silent fall-back to `~/.byroredux/profiles.toml`. Adding a
game, changing its folder, or launching it records its data path under
`[roots]` in the selected file. The engine is spawned with
`BYRO_PROFILES=<path>` so it resolves profiles through the same file
(`docs/engine/launcher.md` §2.6).

On Linux, the launcher normally follows the desktop's native window backend.
For X11-only or headless environments that expose an X server alongside a
stale Wayland variable, set `BYROREDUX_LAUNCHER_X11=1`.

## Why it is a separate process on OpenGL

The engine's in-window egui overlay draws through `egui-ash-renderer` *inside
the Vulkan swapchain*, so it cannot render a pixel until the full device chain
succeeds. That makes it useless as the screen where someone fixes a broken GPU
configuration — the people who need that screen are exactly the ones for whom
device creation failed.

So the launcher is its own process on eframe's **glow** (OpenGL) backend. It
opens on machines that fail the engine's Vulkan 1.3 + ray-query requirement,
which is where it must open to explain why, and it adds no second wgpu beside
the one Ruffle already brings.

It also stays resident behind the engine. If the engine dies during startup, the
launcher shows the exit code and the last 200 lines of its stderr — a user who
double-clicked an icon has no terminal to read a panic out of.

## Manage games

The library discovers Steam installs and shows one install per game profile.
Use **Add game…** to select an install folder or its `Data` folder. The launcher
saves recognized paths immediately and opens the file report, including any
missing plugins or archives. A configured path takes precedence over Steam
discovery for that profile.

Use **Manage** or **Fix install** to open a game's report again. **Check files**
refreshes that report. **Change folder…** updates the saved path after finding
the selected game's main plugin in the replacement folder. **Rescan** reloads
the profiles file and checks for Steam installs again.

## Launch a game

The launcher offers **New game** and **Explore** actions according to the
selected game's profile. When you choose one, the launcher:

1. Checks the game's files again and saves its path in the profiles file.
2. Writes a `BootRequest` naming the **profile key**, not paths.
3. Spawns `byroredux --boot <path>`.

Step 2 is deliberate: the engine's own profile expander resolves the ESM and all
five archive categories, so there is one implementation of "which archives does
this game need" rather than a second one living in the launcher.

## Structure

| File | Contains |
|---|---|
| `state.rs` | Detection, file validation, install persistence, and launch requests. Tested without a window. |
| `engine.rs` | Locating the engine binary and supervising it. Tested against a stub engine. |
| `app.rs` | Layout and event handling. |

The invariant is that `app.rs` holds no logic that is not also reachable from a
unit test without a window or a GPU.

## Scope

The game library includes install management, file validation, launch,
settings, and GPU pre-flight. The [launcher design](../../docs/engine/launcher.md)
tracks save selection, per-game compatibility notes, and mod load order.
