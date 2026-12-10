# #8014: SVGF progressive accumulation darkens indirect light while the camera is parked

Labels: high, renderer, shaders, bug

**Severity**: HIGH (rendering correctness)
**Component**: renderer, SVGF temporal accumulation
**Location**: `crates/renderer/shaders/svgf_temporal.comp` (`outIndirect`, the progressive-accumulation branch) and `crates/renderer/src/vulkan/svgf.rs` (`INDIRECT_HIST_FORMAT`)
**Measured**: 2026-12-10, renderer at `b2b327d2b`, release build, RTX 4070 Ti, headless under Xvfb

## What happens

With the camera still and the scene unchanged, the image gets darker over the first few hundred frames and then stays there. In this state (`params.w` set) the SVGF history is meant to converge towards the true mean.

## Evidence

Mean linear luminance of the pre-bloom scene image (`--linear-capture`), default pipeline (FSR 3.1 Quality), ray tier 3, `--bench-mode renderer-static`. "Bypass" is `BYROREDUX_RENDER_DEBUG=0x20` (`DBG_DISABLE_SVGF`), which only the SVGF temporal and à-trous passes act on.

**Cornell box**, relative to a 1024-frame float average with SVGF bypassed:

| Frame | Default | Bypass control at the same frame |
|---|---|---|
| 16 | 0.992 | 1.010 |
| 64 | 0.957 | 1.004 |
| 256 | 0.879 | 1.002 |
| 512 | 0.840 | 0.999 |
| 2048 | 0.832 | 0.998 |

**FNV `GSProspectorSaloonInterior`**, default divided by bypass at the same frame (installed game data, not checked to be vanilla; `--fly --camera-pos 300,3560,750 --camera-forward -0.587,-0.059,-0.807`):

| Frame | 16 | 64 | 256 | 512 | 1024 |
|---|---|---|---|---|---|
| Default / bypass | 0.989 | 0.984 | 0.961 | 0.958 | 0.959 |

Further Cornell checks, on a binary built the day before (its default-pipeline figures match the table above):

- TAA with `--rt-test-no-jitter` and à-trous disabled (`0x4000`) ends at the same 0.832, so neither the upscaler nor the spatial filter is the cause.
- A second RT seed (`--rt-test-seed-offset 1000`) reproduces the reference mean to 1.0000.

## Likely cause (not confirmed)

The history is `B10G11R11_UFLOAT_PACK32` (6, 6 and 5 mantissa bits). In the progressive state `alpha` falls to 1/256, where most updates are smaller than one step of the format, so what the history keeps depends on how the store rounds. The loss here is downward, which is what truncation would do. This has not been confirmed by changing the format.

**Moving to `RGBA16F` alone is probably not enough.** A simulation of the same alpha schedule with a truncating 10-bit-mantissa history still ends 7 to 8 % low. A 32-bit float history ends at 1.000. Rounding that is unbiased on average (stochastic rounding before the store) is another route and was not simulated.

## Impact

- Standing still dims the indirect light by up to the amounts above. It should recover when the camera moves and the `alpha` floor returns (not measured).
- "Converged" captures read from a parked SVGF history are biased. The neural-denoiser PRD had planned to use that history as its interim training target.
- Not measured with live `dt` (light flicker, NPC motion), which may end the progressive state before the drift builds up.

## Reproduce

```bash
ARGS=(--cornell --rt-test-ray-quality-tier 3 --bench-mode renderer-static)

# reference: SVGF off, 1024-frame float average
BYROREDUX_RENDER_DEBUG=0x20 cargo run --release -- "${ARGS[@]}" --bench-frames 64 \
  --linear-capture truth.exr --linear-capture-frames 1024

# bypass control, then the default pipeline
BYROREDUX_RENDER_DEBUG=0x20 cargo run --release -- "${ARGS[@]}" --bench-frames 2100 \
  --linear-capture 'ctl_{frame}.exr' --linear-capture-at 16,64,256,512,2048
cargo run --release -- "${ARGS[@]}" --bench-frames 2100 \
  --linear-capture 'def_{frame}.exr' --linear-capture-at 16,64,256,512,2048
```

Compare mean Rec.709 luminance over the pixels where the reference exceeds 0.002. `--render-debug-mode indirect_only` shows the pre-SVGF signal by design, so it cannot show this drift.

## Acceptance Criteria

- On the Cornell reproduction, default divided by reference is within 2 % of 1 at frames 16, 256 and 2048.
- On the Prospector pose, default divided by bypass is within 2 % of 1 at frames 16, 256 and 1024.
- A test or gate script fails if a parked accumulation drifts past that bound again.
- If the history format changes, `SVGF_BYTES_PER_PIXEL` and the SVGF section of `docs/engine/memory-budget.md` change in the same commit.

## Completeness Checks

- [ ] **SIBLING**: other long-running accumulators checked for the same rounding loss (TAA, caustic, direct-light and volumetric histories)
- [ ] **DROP**: if Vulkan objects change, the Drop impl is still reverse-order correct
- [ ] **TESTS**: a regression test or gate pins this fix
