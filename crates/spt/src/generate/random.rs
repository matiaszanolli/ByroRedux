//! Repeatable random numbers keyed by a branch's path (TREE-GEN-001).
//!
//! Nothing here keeps a running state. A value is a function of the variant
//! seed, the path of child indices down to the branch, what the value is for
//! and a step number. So adding or reordering work at one branch cannot
//! change what any other draws, and the order of generation does not matter.
//! The mixing function is SplitMix64's (**choice**).

/// What a random value is used for. Each use draws its own sequence.
#[derive(Debug, Clone, Copy)]
pub(super) enum Use {
    Size,
    Length,
    Radius,
    StartAngle,
    Gravity,
    DisturbanceSize,
    DisturbanceDirection,
    Attach,
    Azimuth,
    AzimuthOffset,
    BarkOffset,
    FlareAngle,
    FlareInfluence,
    FlareDistance,
    FlareLength,
    LeafMap,
    LeafDistance,
    LeafTilt,
    LeafSpin,
}

fn mix(value: u64) -> u64 {
    let mut z = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// The random values of one branch, or of the variant as a whole.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Stream(u64);

impl Stream {
    pub(super) fn variant(seed: u32) -> Self {
        Self(mix(u64::from(seed)))
    }

    /// The stream of child `index` of this branch.
    pub(super) fn child(self, index: u32) -> Self {
        Self(mix(self.0 ^ mix(u64::from(index) + 1)))
    }

    /// A value in 0 ≤ v < 1.
    pub(super) fn unit(self, what: Use, step: u32) -> f32 {
        let slot = (u64::from(what as u8) << 32) | u64::from(step);
        // 24 bits: every result is exact in an `f32` and below 1.
        (mix(self.0 ^ mix(slot)) >> 40) as f32 / (1u32 << 24) as f32
    }

    /// A value in −1 ≤ v < 1.
    pub(super) fn signed(self, what: Use, step: u32) -> f32 {
        self.unit(what, step) * 2.0 - 1.0
    }
}
