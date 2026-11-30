//! B-spline interpolator evaluation (issue #155).
//!
//! Dequantise + de-Boor sampling at 30 Hz for compressed transform / float /
//! point3 interpolators.

use super::*;
use byroredux_core::animation::types::KeyType as CoreKeyType;
use byroredux_core::math::{Quat, Vec3};
use crate::blocks::interpolator::{
    NiBSplineBasisData, NiBSplineCompFloatInterpolator,
    NiBSplineCompTransformInterpolator, NiBSplineData,
};
use crate::scene::NifScene;

// ── B-spline evaluation (issue #155) ──────────────────────────────────────
//
// NiBSplineCompTransformInterpolator stores quantized control points for
// three sub-curves (translation, rotation, scale) that drive one node's
// transform. The data block contains a flat array of i16 control points;
// per-channel handles index into that array. Decompression:
//
//     value = offset + (short / 32767) * half_range
//
// Each channel is an open uniform cubic B-spline (degree 3). Evaluation
// uses a simple De Boor step: given `N` control points (N >= 4), the
// curve is parametrized over `[0, N - 3]` with knots
//     0, 0, 0, 0, 1, 2, ..., N-4, N-3, N-3, N-3, N-3.
// We sample the parameter `u ∈ [0, N - 3]` uniformly in time over
// `[start_time, stop_time]` and emit linear TQS keys — downstream
// evaluation interpolates linearly between samples, which is a visible
// but acceptable approximation of the continuous cubic curve at 30 Hz.
//
// This is the minimum viable implementation. A follow-up could sample
// non-uniformly at tangent breakpoints or emit Hermite tangents instead
// of linear keys.

/// Number of channels a comp-transform interpolator stores per control
/// point per channel: 3 for translation (x,y,z), 4 for rotation
/// (w,x,y,z), 1 for scale.
pub const BSPLINE_TRANS_STRIDE: usize = 3;
pub const BSPLINE_ROT_STRIDE: usize = 4;
pub const BSPLINE_SCALE_STRIDE: usize = 1;

/// #5486 — per-channel sample ceiling: 30 Hz × 1 hour. #408's 1 M
/// ceiling was sized for "usize::MAX slots" and let one interpolator
/// with an authored-huge `stop_time` cost ~118 MiB per ~29-byte
/// controlled block (~124 B of TQS keys per sample). Real animations
/// top out at a few thousand samples even for the longest cinematics;
/// an hour per channel is already ~400× that.
pub const BSPLINE_MAX_SAMPLES_PER_CHANNEL: usize = 108_000;

/// #5486 — aggregate B-spline key budget for one whole `import_kf`
/// pass. Controlled blocks can all reference one shared interpolator,
/// each producing its own channel, and `import_kf` builds every
/// sequence before the first is chosen — so per-channel ceilings alone
/// still allow a ~4 KB file to demand gigabytes. Once the budget is
/// spent, further B-spline channels fall back to their static pose
/// (with a warn) instead of allocating. 1 M keys ≈ 124 MB absolute
/// worst case, ~10× the largest vanilla `.kf`.
pub const BSPLINE_IMPORT_KEY_BUDGET: usize = 1_000_000;

/// #7555 — the most keys one XYZ-Euler channel's densification may add. The
/// additions are charged against [`BSPLINE_IMPORT_KEY_BUDGET`] too: controlled
/// blocks sharing one high-travel `NiTransformData` would otherwise each add
/// this many.
pub(crate) const EULER_MAX_ADDED_KEYS_PER_CHANNEL: usize = 4_096;

/// #5486 — per-import synthesized-key context (B-spline and path
/// resampling, XYZ-Euler densification), threaded through the
/// channel extractors. Owns the two aggregate bounds the per-channel
/// ceiling cannot express: the owning sequence's span (a sequence with
/// `stop_time = 1.0` must not pay for an interpolator that claims
/// `1e9`) and the cross-sequence key budget.
pub struct BsplineSampling {
    /// Owning `NiControllerSequence`'s `[start, stop]`, intersected into
    /// every interpolator span. `None` on the mesh-embedded controller
    /// path, where no sequence exists and only the per-channel ceiling
    /// applies.
    pub seq_span: Option<(f32, f32)>,
    remaining_keys: usize,
    /// #5577 — channels the aggregate budget declined (they fell back
    /// to a one-key static pose). Charged in import order, so which
    /// channels degrade depends on sequence / block order.
    degraded: usize,
    /// #7555 — XYZ-Euler channels the budget left with fewer added samples
    /// than they wanted.
    thinned: usize,
}

impl Default for BsplineSampling {
    fn default() -> Self {
        Self::new()
    }
}

impl BsplineSampling {
    pub fn new() -> Self {
        Self {
            seq_span: None,
            remaining_keys: BSPLINE_IMPORT_KEY_BUDGET,
            degraded: 0,
            thinned: 0,
        }
    }

    /// Reserve one channel's worth of samples: clamps the interpolator's
    /// `[start, stop]` into the owning sequence's span, derives the
    /// bounded sample count, and charges `keys_per_sample × n_samples`
    /// against the aggregate budget. `None` when the budget is spent —
    /// the caller falls back to the interpolator's static pose.
    ///
    /// The returned window keeps the interpolator's *own* span as the
    /// curve's parameter domain (#5572): clamping decides which times
    /// are emitted, never which part of the curve a time maps to.
    pub fn reserve(
        &mut self,
        interp_start: f32,
        interp_stop: f32,
        keys_per_sample: usize,
    ) -> Option<BsplineWindow> {
        let (mut start, mut stop) = (interp_start, interp_stop);
        if let Some((seq_start, seq_stop)) = self.seq_span {
            start = start.max(seq_start);
            stop = stop.min(seq_stop);
        }
        let duration = (stop - start).max(0.0);
        // Non-finite spans saturate the cast to usize::MAX and then
        // clamp to the ceiling (Rust's float→int `as` is saturating).
        let n_samples = ((duration * BSPLINE_SAMPLE_HZ).ceil() as usize)
            .clamp(2, BSPLINE_MAX_SAMPLES_PER_CHANNEL);
        let cost = n_samples.saturating_mul(keys_per_sample);
        if cost > self.remaining_keys {
            self.degraded += 1;
            return None;
        }
        self.remaining_keys -= cost;
        Some(BsplineWindow {
            start,
            stop,
            n_samples,
            interp_start,
            interp_stop,
        })
    }
}

impl BsplineSampling {
    /// Channels the aggregate budget declined so far (#5577).
    pub fn degraded(&self) -> usize {
        self.degraded
    }

    /// #7555 — how many keys one XYZ-Euler channel may add: its own cap, within
    /// what is left of the import budget.
    pub(crate) fn densify_allowance(&self) -> usize {
        EULER_MAX_ADDED_KEYS_PER_CHANNEL.min(self.remaining_keys)
    }

    /// Charge the keys a channel added, at most its [`Self::densify_allowance`].
    /// `cut_short` says it wanted more than that allowance.
    pub(crate) fn charge_densified(&mut self, added: usize, cut_short: bool) {
        if cut_short && self.densify_allowance() < EULER_MAX_ADDED_KEYS_PER_CHANNEL {
            self.thinned += 1;
        }
        self.remaining_keys = self.remaining_keys.saturating_sub(added);
    }

    /// XYZ-Euler channels the budget cut short so far (#7555).
    pub fn thinned(&self) -> usize {
        self.thinned
    }

    /// Log once, at the end of an import, how many channels the
    /// aggregate budget degraded to their static pose. Silent when none.
    pub fn log_degraded(&self) {
        if self.thinned > 0 {
            log::warn!(
                "animation import key budget ({}) exhausted — {} XYZ-Euler channel(s) \
                 got fewer intermediate rotation samples (#7555)",
                BSPLINE_IMPORT_KEY_BUDGET,
                self.thinned,
            );
        }
        if self.degraded > 0 {
            log::warn!(
                "B-spline import key budget ({}) exhausted — {} channel(s) fell \
                 back to their static pose; which channels degrade depends on \
                 sequence/block order (#5486, #5577)",
                BSPLINE_IMPORT_KEY_BUDGET,
                self.degraded,
            );
        }
    }
}

/// One channel's reserved sampling window (#5572). `start..stop` is the
/// interpolator's span intersected with the owning sequence's; the
/// spline's parameter `u ∈ [0, u_max]` always spans the interpolator's
/// *own* `[interp_start, interp_stop]`. Mapping `u` over the clamped
/// window instead (the #5486 first cut) stretched the whole curve into
/// the trimmed window and time-warped every interpolator wider than its
/// sequence.
#[derive(Debug, Clone, Copy)]
pub struct BsplineWindow {
    pub start: f32,
    pub stop: f32,
    pub n_samples: usize,
    interp_start: f32,
    interp_stop: f32,
}

impl BsplineWindow {
    /// Key time and curve parameter of sample `i`. A window the sequence
    /// leaves empty (disjoint spans) holds the curve's nearest end —
    /// `u` is clamped to `[0, u_max]`.
    pub fn sample(&self, i: usize, u_max: f32) -> (f32, f32) {
        let duration = (self.stop - self.start).max(0.0);
        let t = if self.n_samples > 1 {
            self.start + duration * (i as f32 / (self.n_samples - 1) as f32)
        } else {
            self.start
        };
        let interp_duration = self.interp_stop - self.interp_start;
        let u = if interp_duration.is_finite() && interp_duration > f32::EPSILON {
            (((t - self.interp_start) / interp_duration) * u_max).clamp(0.0, u_max)
        } else {
            0.0
        };
        (t, u)
    }
}

/// Dequantize a single compact control point to an f32.
#[inline]
pub fn dequant(raw: i16, offset: f32, half_range: f32) -> f32 {
    offset + (raw as f32 / 32767.0) * half_range
}

/// Evaluate an open uniform cubic B-spline at parameter `u ∈ [0, N - 3]`
/// given `n` control points (each point is `stride` floats packed
/// contiguously in `control_points`).
///
/// Uses De Boor's algorithm restricted to degree 3. For an open uniform
/// knot vector with clamped endpoints, `u == 0` evaluates exactly to the
/// first control point and `u == n - 3` evaluates exactly to the last.
pub fn deboor_cubic(control_points: &[f32], n: usize, stride: usize, u: f32) -> Vec<f32> {
    debug_assert!(stride > 0);
    if n < BSPLINE_DEGREE + 1 {
        // Underdetermined — just return the first CP (or zeros if empty).
        return control_points
            .get(0..stride)
            .map(|s| s.to_vec())
            .unwrap_or_else(|| vec![0.0; stride]);
    }

    // Clamp u to the valid parameter range.
    let u_max = (n - BSPLINE_DEGREE) as f32;
    let u = u.clamp(0.0, u_max);

    // Find the knot span k such that knots[k] <= u < knots[k+1].
    // For the open uniform knot vector:
    //   knots = [0, 0, 0, 0, 1, 2, ..., n-4, n-3, n-3, n-3, n-3]
    // Internal knots 1..=n-4 correspond to parameter values 1..=n-4.
    // k is in [3, n-1].
    let k = {
        let mut k = (u.floor() as usize) + BSPLINE_DEGREE;
        if k >= n {
            k = n - 1;
        }
        if k < BSPLINE_DEGREE {
            k = BSPLINE_DEGREE;
        }
        k
    };

    // De Boor triangle: start with control points P[k-d..=k] and
    // fold them toward the evaluation point.
    // For the open uniform knot vector, the spans between interior
    // knots are all length 1, so the alpha values simplify.
    let mut d: [Vec<f32>; BSPLINE_DEGREE + 1] = [
        vec![0.0; stride],
        vec![0.0; stride],
        vec![0.0; stride],
        vec![0.0; stride],
    ];
    for (j, dj) in d.iter_mut().enumerate() {
        let cp_idx = k + j - BSPLINE_DEGREE;
        let cp_idx = cp_idx.min(n - 1);
        let start = cp_idx * stride;
        dj.copy_from_slice(&control_points[start..start + stride]);
    }

    // Open uniform clamped knot vector for `n` control points and
    // degree `d = BSPLINE_DEGREE`:
    //     knots = [0, 0, 0, 0, 1, 2, ..., n-d-1, n-d, n-d, n-d, n-d]
    // with `n + d + 1` total entries.
    //   - Indices 0..=d all map to value 0 (left clamp).
    //   - Indices d+1..=n-1 are interior knots at values 1..n-d-1.
    //   - Indices n..=n+d all map to value n-d (right clamp).
    let knot_at = |idx: isize| -> f32 {
        let d = BSPLINE_DEGREE as isize;
        let n_d = (n - BSPLINE_DEGREE) as isize;
        if idx <= d {
            0.0
        } else {
            (idx - d).min(n_d) as f32
        }
    };

    for r in 1..=BSPLINE_DEGREE {
        for j in (r..=BSPLINE_DEGREE).rev() {
            let k_i = k as isize;
            let left = knot_at(k_i + j as isize - BSPLINE_DEGREE as isize);
            let right = knot_at(k_i + j as isize - (r as isize - 1));
            let span = right - left;
            let alpha = if span > f32::EPSILON {
                (u - left) / span
            } else {
                0.0
            };
            let (prev, curr) = d.split_at_mut(j);
            for (dst, &src) in curr[0].iter_mut().zip(prev[j - 1].iter()) {
                *dst = (1.0 - alpha) * src + alpha * *dst;
            }
        }
    }

    d[BSPLINE_DEGREE].clone()
}

/// Dequantize a range of compact control points into a flat f32 vector,
/// preserving the given channel stride.
pub fn dequantize_channel(
    raw: &[i16],
    start: usize,
    count: usize,
    stride: usize,
    offset: f32,
    half_range: f32,
) -> Vec<f32> {
    let end = start + count * stride;
    // #408 — `count` and `stride` originate from `NiBSplineBasisData`
    // / per-channel STRIDE constants. Caller already validates `end`
    // against `raw.len()` via the `channel_slice` callers above, but
    // pre-allocate against the input slice length so a malformed
    // basis can't request more capacity than the data could justify.
    let mut out = Vec::with_capacity((count * stride).min(raw.len()));
    for &r in &raw[start..end] {
        out.push(dequant(r, offset, half_range));
    }
    out
}

/// Extract a `FloatChannel` by sampling a
/// `NiBSplineCompFloatInterpolator`. Same de Boor + `BSPLINE_SAMPLE_HZ`
/// recipe as `extract_transform_channel_bspline` — restricted to a
/// stride-1 scalar channel. Returns `None` when the spline data is
/// missing or under-defined (fewer than `degree + 1` control points,
/// invalid handle, off-end slice) and the caller's downstream behaviour
/// is to leave the channel at its bind value. See #936.
pub fn extract_float_channel_bspline(
    scene: &NifScene,
    interp: &NiBSplineCompFloatInterpolator,
    target: FloatTarget,
    sampling: &mut BsplineSampling,
) -> Option<FloatChannel> {
    // Single-key static fallback used by every "no usable spline data"
    // branch below (null refs, missing data blocks, under-defined basis,
    // invalid handle). Returns None when the fallback `value` is also
    // FLT_MAX-sentinel or otherwise insane (#4397 — NaN is invisible to
    // the bare sentinel check), in which case the caller treats it as
    // "no animation" and the channel stays at its bind value.
    let static_fallback = || -> Option<FloatChannel> {
        if !is_key_value_sane(interp.value) {
            return None;
        }
        Some(FloatChannel {
            target,
            keys: vec![AnimFloatKey {
                time: interp.start_time,
                value: interp.value,
            }],
        })
    };

    let (Some(basis_idx), Some(data_idx)) = (
        interp.basis_data_ref.index(),
        interp.spline_data_ref.index(),
    ) else {
        return static_fallback();
    };
    let (Some(basis), Some(data)) = (
        scene.get_as::<NiBSplineBasisData>(basis_idx),
        scene.get_as::<NiBSplineData>(data_idx),
    ) else {
        return static_fallback();
    };

    let n_cp = basis.num_control_points as usize;
    if n_cp < BSPLINE_DEGREE + 1 {
        return static_fallback();
    }

    let channel = channel_slice(
        interp.handle,
        &data.compact_control_points,
        n_cp,
        1, // scalar — stride 1
        interp.float_offset,
        interp.float_half_range,
    );

    let Some(cps) = channel else {
        return static_fallback();
    };

    // #5486 — the sampled span is the interpolator's own ∩ the owning
    // sequence's, bounded by the per-channel ceiling and the per-import
    // aggregate budget. Budget exhaustion takes the static pose.
    let Some(window) = sampling.reserve(interp.start_time, interp.stop_time, 1) else {
        return static_fallback();
    };
    let u_max = (n_cp - BSPLINE_DEGREE) as f32;

    let mut keys = Vec::with_capacity(window.n_samples);
    for i in 0..window.n_samples {
        let (t, u) = window.sample(i, u_max);
        let p = deboor_cubic(&cps, n_cp, 1, u);
        // #3765 (SAFE-2026-08-30-D9-01) belt-and-braces — `channel_slice`
        // already rejects a non-finite offset/half_range before this
        // point, but a pathologically large (still finite) half_range
        // can overflow to non-finite through `deboor_cubic`'s repeated
        // blending. Skip the sample rather than push a poisoned key; the
        // sampler interpolates across the gap from its finite neighbors.
        if is_key_value_sane(p[0]) {
            keys.push(AnimFloatKey { time: t, value: p[0] });
        }
    }

    if keys.is_empty() {
        return None;
    }
    Some(FloatChannel { target, keys })
}

/// Extract a TransformChannel by sampling a NiBSplineCompTransformInterpolator.
pub fn extract_transform_channel_bspline(
    scene: &NifScene,
    interp: &NiBSplineCompTransformInterpolator,
    sampling: &mut BsplineSampling,
) -> Option<TransformChannel> {
    let basis_idx = interp.basis_data_ref.index()?;
    let basis = scene.get_as::<NiBSplineBasisData>(basis_idx)?;
    let data_idx = interp.spline_data_ref.index()?;
    let data = scene.get_as::<NiBSplineData>(data_idx)?;

    let n_cp = basis.num_control_points as usize;
    if n_cp < BSPLINE_DEGREE + 1 {
        // Not enough control points for a cubic B-spline — fall back to
        // the static transform stored on the interpolator.
        return Some(static_transform_channel(interp));
    }

    // #5486 — the sampled span is the interpolator's own ∩ the owning
    // sequence's, bounded by the per-channel ceiling and the per-import
    // aggregate budget. Budget exhaustion takes the static pose (same
    // fallback as an under-defined basis below).

    // Per-channel setup. Each handle is an offset in i16 units into
    // `data.compact_control_points` where that channel's run of
    // `n_cp * stride` quantized values begins. INVALID = u32::MAX.
    let trans_q = channel_slice(
        interp.translation_handle,
        &data.compact_control_points,
        n_cp,
        BSPLINE_TRANS_STRIDE,
        interp.translation_offset,
        interp.translation_half_range,
    );
    let rot_q = channel_slice(
        interp.rotation_handle,
        &data.compact_control_points,
        n_cp,
        BSPLINE_ROT_STRIDE,
        interp.rotation_offset,
        interp.rotation_half_range,
    );
    let scale_q = channel_slice(
        interp.scale_handle,
        &data.compact_control_points,
        n_cp,
        BSPLINE_SCALE_STRIDE,
        interp.scale_offset,
        interp.scale_half_range,
    );

    // A transform channel emits three key vectors (T/R/S) per sample.
    let Some(window) = sampling.reserve(interp.start_time, interp.stop_time, 3) else {
        return Some(static_transform_channel(interp));
    };
    let u_max = (n_cp - BSPLINE_DEGREE) as f32;

    let mut translation_keys = Vec::with_capacity(window.n_samples);
    let mut rotation_keys = Vec::with_capacity(window.n_samples);
    let mut scale_keys = Vec::with_capacity(window.n_samples);

    for i in 0..window.n_samples {
        // Parameter u in [0, n-d] over the interpolator's own span (#5572).
        let (t, u) = window.sample(i, u_max);

        // Translation. Bspline payload absent → pose-value fallback. If
        // the pose itself is the FLT_MAX sentinel ("axis inactive"),
        // skip the key so `sample_translation` returns None and the
        // bone keeps its bind-pose translation.
        if let Some(ref cps) = trans_q {
            let p = deboor_cubic(cps, n_cp, BSPLINE_TRANS_STRIDE, u);
            let zup = [p[0], p[1], p[2]];
            // #3765 (SAFE-2026-08-30-D9-01) belt-and-braces — see the
            // matching comment in `extract_float_channel_bspline`.
            if zup.iter().all(|v| is_key_value_sane(*v)) {
                translation_keys.push(TranslationKey {
                    time: t,
                    value: Vec3::from_array(zup_to_yup_pos(zup)),
                    forward: Vec3::ZERO,
                    backward: Vec3::ZERO,
                    tbc: None,
                });
            }
        } else {
            let pose = [
                interp.transform.translation.x,
                interp.transform.translation.y,
                interp.transform.translation.z,
            ];
            // #4397 — sane, not bare is_flt_max: NaN passes the sentinel
            // check and would ride the swizzle straight into a key.
            if pose.iter().all(|v| is_key_value_sane(*v)) {
                translation_keys.push(TranslationKey {
                    time: t,
                    value: Vec3::from_array(zup_to_yup_pos(pose)),
                    forward: Vec3::ZERO,
                    backward: Vec3::ZERO,
                    tbc: None,
                });
            }
        }

        // Rotation. See [`normalized_rotation_sample`] (keys.rs — the
        // single rotation sanitizer since #4396) for the guard and why it
        // is shaped the way it is (#4166/#4406).
        if let Some(ref cps) = rot_q {
            let p = deboor_cubic(cps, n_cp, BSPLINE_ROT_STRIDE, u);
            if let Some(q) = normalized_rotation_sample([p[0], p[1], p[2], p[3]]) {
                rotation_keys.push(RotationKey {
                    time: t,
                    value: Quat::from_array(zup_to_yup_quat(q)),
                    tbc: None,
                });
            }
        } else {
            // #4397 — `is_key_value_sane`, not bare `is_flt_max`: NaN is
            // invisible to the sentinel check. #4396 — the pose quaternion
            // normalizes through the shared sanitizer, so the zero /
            // overflow classes skip instead of reaching a key.
            let q = interp.transform.rotation;
            if let Some(qn) = normalized_rotation_sample(q) {
                rotation_keys.push(RotationKey {
                    time: t,
                    value: Quat::from_array(zup_to_yup_quat(qn)),
                    tbc: None,
                });
            }
        }

        // Scale. Same gate. (#4397 — sane, not bare is_flt_max.)
        if let Some(ref cps) = scale_q {
            let p = deboor_cubic(cps, n_cp, BSPLINE_SCALE_STRIDE, u);
            // #3765 (SAFE-2026-08-30-D9-01) belt-and-braces — see the
            // matching comment in `extract_float_channel_bspline`.
            if is_key_value_sane(p[0]) {
                scale_keys.push(ScaleKey {
                    time: t,
                    value: p[0],
                    forward: 0.0,
                    backward: 0.0,
                    tbc: None,
                });
            }
        } else if is_key_value_sane(interp.transform.scale) {
            scale_keys.push(ScaleKey {
                time: t,
                value: interp.transform.scale,
                forward: 0.0,
                backward: 0.0,
                tbc: None,
            });
        }
    }

    Some(TransformChannel {
        translation_keys,
        translation_type: CoreKeyType::Linear,
        rotation_keys,
        rotation_type: CoreKeyType::Linear,
        scale_keys,
        scale_type: CoreKeyType::Linear,
        priority: 0,
    })
}

/// Build a static single-key TransformChannel from an interpolator's
/// fallback `NiQuatTransform`. FLT_MAX-encoded axes drop to empty key
/// lists so the bone keeps its bind-pose value (see FLT_MAX_SENTINEL).
/// #4397 — the gates read [`is_key_value_sane`] (NaN-inclusive), not bare
/// `is_flt_max`; #4396 — the rotation normalizes through the shared
/// sanitizer instead of a raw copy.
pub fn static_transform_channel(interp: &NiBSplineCompTransformInterpolator) -> TransformChannel {
    let pose_t = [
        interp.transform.translation.x,
        interp.transform.translation.y,
        interp.transform.translation.z,
    ];
    let translation_keys = if [pose_t[0], pose_t[1], pose_t[2]]
        .iter()
        .any(|v| !is_key_value_sane(*v))
    {
        Vec::new()
    } else {
        vec![TranslationKey {
            time: interp.start_time,
            value: Vec3::from_array(zup_to_yup_pos(pose_t)),
            forward: Vec3::ZERO,
            backward: Vec3::ZERO,
            tbc: None,
        }]
    };
    let rotation_keys = match normalized_rotation_sample(interp.transform.rotation) {
        None => Vec::new(),
        Some(q) => vec![RotationKey {
            time: interp.start_time,
            value: Quat::from_array(zup_to_yup_quat(q)),
            tbc: None,
        }],
    };
    let scale_keys = if !is_key_value_sane(interp.transform.scale) {
        Vec::new()
    } else {
        vec![ScaleKey {
            time: interp.start_time,
            value: interp.transform.scale,
            forward: 0.0,
            backward: 0.0,
            tbc: None,
        }]
    };
    TransformChannel {
        translation_keys,
        translation_type: CoreKeyType::Linear,
        rotation_keys,
        rotation_type: CoreKeyType::Linear,
        scale_keys,
        scale_type: CoreKeyType::Linear,
        priority: 0,
    }
}

/// Slice the compact control-point array for a single channel and
/// dequantize it. Returns `None` when the handle is invalid (`u32::MAX`),
/// when the slice would run off the end of the data buffer, or when the
/// quantization parameters themselves are non-finite.
///
/// #3765 (SAFE-2026-08-30-D9-01) — `offset`/`half_range` are raw `f32`s
/// read off disk with no validation (`interpolator.rs`). `dequant`
/// multiplies every control point by `half_range` and adds `offset`, so a
/// NaN/±Inf in either poisons every dequantized control point, and
/// `deboor_cubic` propagates it into the sampled channel unfiltered — the
/// mainline keyframe converters are gated by `is_key_value_sane` (#1443)
/// and the pose-fallback branches too (#4397, sane-gates; #4396, the
/// rotation sanitizer), but this sampled path (the whole point of the
/// block) had neither. This is the single choke
/// point all four callers (`extract_float_channel_bspline`'s scalar
/// channel, `extract_transform_channel_bspline`'s translation/rotation/
/// scale channels) funnel through, so gating here covers all of them —
/// a rejected channel returns `None`, which the caller already routes to
/// the existing, correctly-gated pose fallback.
pub fn channel_slice(
    handle: u32,
    raw: &[i16],
    n_cp: usize,
    stride: usize,
    offset: f32,
    half_range: f32,
) -> Option<Vec<f32>> {
    if handle == u32::MAX {
        return None;
    }
    if !is_key_value_sane(offset) || !is_key_value_sane(half_range) {
        log::debug!(
            "NiBSplineCompTransformInterpolator: non-finite quantization \
             parameter (offset={offset}, half_range={half_range}) — \
             dropping channel to the pose fallback",
        );
        return None;
    }
    let start = handle as usize;
    let needed = n_cp * stride;
    if start.checked_add(needed).is_none_or(|end| end > raw.len()) {
        log::debug!(
            "NiBSplineCompTransformInterpolator: handle {} + {} > data len {}",
            handle,
            needed,
            raw.len(),
        );
        return None;
    }
    Some(dequantize_channel(
        raw, start, n_cp, stride, offset, half_range,
    ))
}
