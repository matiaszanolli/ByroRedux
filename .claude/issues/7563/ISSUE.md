# #7563 — EXT-D5-2026-11-30-01: The time-varying wind gust is multiplied by session time in the water scroll, so the surface pattern sloshes faster the longer the session runs

**Labels**: high,water,renderer,bug

**Source**: `docs/audits/AUDIT_EXTERIOR_2026-11-30.md` (HEAD `0c93644fd`)

- **Severity**: HIGH
- **Dimension**: Water translation (WATAL)
- **Location**: `crates/physics/src/water.rs:631-657` (`weather_wave_adjustment`); `crates/core/src/ecs/components/water.rs:572-581` (`weather_wind`) and `:818-902` (`wave_scrolls`); `crates/renderer/shaders/water.frag:257` and `:301` (`... - scroll * time`); `crates/renderer/shaders/water.vert:145-158`
- **Status**: NEW. The mechanism predates the window; `63630335a` rescaled it inside the window without removing it.
- **Description**: `weather_wave_adjustment` folds `speed + gust_amplitude * sin(2*pi*f*t)` into the weather scroll. `weather_wind` decodes strength from that vector's instantaneous length (`len / K / MAX_WIND_SPEED`, clamped), so the gust survives intact. `wave_scrolls` turns it into a per-layer UV velocity `S(t)`: the wind-driven arm uses `drift = 2.1 + 24.15*wind(t)`; the authored/flowing arm adds `24.15*wind(t)` of the damped scroll. The host uploads `S(t)` with `timing[0] = TotalTime`, and the shader treats it as a constant velocity: `offset = S(t) * t`. The real pattern velocity is `S(t) + t * S'(t)`, and the second term grows linearly with uptime. `TotalTime` only accumulates (`byroredux/src/app_events.rs:1693`). `WindField::from_weather_byte` gives a non-zero gust for every non-zero WTHR wind byte (`amplitude = speed*(0.25+0.55n)`, 0.15-0.6 Hz; `crates/core/src/ecs/components/groundcover.rs:662-670`), so steady weather is affected.
- **Evidence**: The audit re-implemented the four HEAD formulas in a throwaway script (not kept) and differentiated `drift(t)*t` over one gust period. The layer UV scale cancels in world units. Calm water, wind byte 25 (the Skyrim.esm WTHR median):

  | Uptime | Intended mean | Actual pattern velocity range |
  |---|---|---|
  | 0 s | 4.5 BU/s | +2 to +9 BU/s |
  | 60 s | 4.5 BU/s | -52 to +59 BU/s |
  | 600 s | 4.5 BU/s | -522 to +533 BU/s |
  | 3600 s | 4.5 BU/s | -3158 to +3165 BU/s |

  At byte 50 (FNV median) and 600 s the range is about +/-1520 BU/s; at byte 115 (FO4 median), about +/-7230 BU/s. Damped rivers at byte 25 and 600 s: +/-185 BU/s against an intended 0.8. These figures use freqScale 1; EXT-D5-2026-11-30-02 rescales the textured path by `0.6 / wave_frequency`. WTHR wind byte > 0: 65/84 Skyrim.esm, 59/63 FalloutNV.esm, 58/71 Fallout4.esm.

  The same `t` factor applies to any other change of wind. In a WTHR cross-fade the wind is lerped and truncated to a `u8` (`byroredux/src/systems/weather.rs:962-971`, applied at `:1019-1020`). Each one-byte step moves a calm pattern by about 0.095 BU/s * t, roughly 57 BU in one frame at 10 minutes.

  The vertex ripple has the same shape: `phase = k*x - t * frequency * waveRate(t) * 2*pi`, where `waveRate = |S(t)| / default`. It applies only while the rate sits inside its 0.25-4 clamp, e.g. calm water on the default 1/256 scale; on Skyrim's much finer scales the rate is usually pinned at the minimum. The CPU crest sampler (`crates/physics/src/water.rs:597-624`) reads the same `wave_scrolls`, so it shares this. The swell does not: its angular frequency is constant and only its amplitude follows the gust.
- **Why guards miss it**: every WindField in `byroredux/src/render/water_wave_params_tests.rs` that checks scroll values has `gust_amplitude: 0.0` (`:377`, `:428`, `:667`), and the core tests call `wave_scrolls(.., 0.0)` with a fixed weather scroll. All check `S` and never `S*t` across two times.
- **Impact**: in any exterior with non-zero WTHR wind, on every game, the water normal pattern swings back and forth at the gust period (about 2-6 s), with an amplitude that grows without bound with session length. After a few minutes it is far above the authored or intended drift. Weather transitions add jumps. Whether this reads on screen as sliding, strobing or noise was not verified on GPU.
- **Related**: #6939 (same `speed(t) * session time` pattern, fixed for the cloud deck by host integration); #4930 and `04983e906` (bounded phases for flow maps and per-fragment river current; the uniform scroll was deliberately left on the unbounded term as "it shears nothing", which holds spatially but not when `S` varies in time). `AUDIT_RENDERER_2026-09-27.md:1043` notes only the unbounded wave time term, not a time-varying rate. No recorded decision in `watal.md`; closed-issue searches (gust / water scroll / uptime) returned #5354, #4729 and #3207, none about this.
- **Age**: the gust entered the uploaded water scroll with `73896726f` (2026-08-19; it added `mat.scroll_a + weather_scroll`, later consolidated by `373590380`). `4f2596bf6` (2026-10-26) built the calm arm on the instantaneous wind magnitude. `63630335a` (2026-11-16) kept both and converted the authored/flowing arm to world units. That lowers the swing on fine-scale layers compared with the raw-UV addition, but leaves the mechanism.
- **Suggested Fix**: integrate wind drift distance on the host (`D += drift(t)*dt`, one undamped and one damped, per heading) and upload per-layer UV offsets, as #6939 did for clouds. Keep only the time-constant authored/flow scroll on `scroll * time`, and treat the vertex ripple rate the same way. Add a guard that compares the effective offset at two nearby late times with a non-zero gust. Removing only the gust from the scroll would still leave the transition jumps.
- **Tier Violated**: n/a
- **Game Affected**: all (Oblivion, FO3, FNV, Skyrim, FO4, FO76, Starfield wherever a WTHR wind byte is non-zero)
- **Verification at publish (2026-11-30)**: CONFIRMED against current code. Traced `weather_wave_adjustment` -> `wave_scrolls` -> the `GpuWaterParams` upload -> `water.frag` `- scroll * time`. The wind-byte-25 case was recomputed from the current constants (mean 4.47 BU/s, gust 0.194 Hz, about -521 to +531 BU/s at 600 s) and matches the table. Not seen on screen.

## Completeness Checks
- [ ] **SIBLING**: Same pattern checked in related files
- [ ] **LOCK_ORDER**: If a RwLock scope changes, TypeId-sorted acquisition is preserved
- [ ] **TESTS**: A regression test (or gate self-test row) pins this specific fix
