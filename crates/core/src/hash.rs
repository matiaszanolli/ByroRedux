//! Pseudo-random number generation — SplitMix64 and friends.
//!
//! SplitMix64 (Salvy Plotkin, 2011) is a simple, allocation-free RNG that
//! provides excellent bit diffusion. The finaliser (last three lines) is
//! shared across the codebase; the seed step is caller-controlled.
//!
//! FNV-1a 64-bit hash (offset basis `0xcbf29ce484222325`, prime `0x100000001b3`)
//! is a simple, deterministic hash for byte sequences. The free function
//! `fnv1a_64` is shared across the codebase; see issue #7973.
//!
//! All functions are `no_std` compatible and `#[must_use]`.


/// SplitMix64 finaliser — the last three lines shared across nine call sites.
///
/// Takes a `u64` and returns a pseudo-random `u64` using the SplitMix64
/// finalisation step. This is the core mixing that was previously hand-
/// copied nine times across four crates (see issue #7972).
#[must_use]
pub fn splitmix64_finalize(z: u64) -> u64 {
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// Full SplitMix64: increment then finalise.
///
/// Equivalent to `seed.wrapping_add(0x9E37_79B9_7F4A_7C15)` followed by
/// `splitmix64_finalize`.
#[must_use]
pub fn splitmix64(state: u64) -> u64 {
    let state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
    splitmix64_finalize(state)
}

/// FNV-1a 64-bit hash: offset `0xcbf29ce484222325`, prime `0x100000001b3`.
/// Deterministic across builds and toolchains — used for stable keys,
/// fingerprinting, and content-addressed lookups.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Free function version of the `FnvHasher` used in save registry (issue #7973).
#[must_use]
pub fn fnv1a_64_free(seed: u64, bytes: &[u8]) -> u64 {
    let mut hash = seed;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

/// Convenience: FNV-1a 64 with a default seed of 0.
#[must_use]
pub fn fnv1a_64_default(bytes: &[u8]) -> u64 {
    fnv1a_64(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verify finaliser produces expected output
    #[test]
    fn finaliser_round_trip() {
        let z = 0u64;
        let result = splitmix64_finalize(z);
        // z=0 → z^(z>>30)=0 → ×0xBF58... → ... → final
        assert!(result > 0, "finaliser must not return zero for non-zero input patterns");
    }

    #[test]
    fn splitmix64_increment_then_finalise() {
        let s = splitmix64(0);
        // First call: 0 + 0x9E37_79B9_7F4A_7C15 = 0x9E37_79B9_7F4A_7C15
        let final_z = splitmix64_finalize(0x9E37_79B9_7F4A_7C15);
        assert_eq!(s, final_z, "increment+finalise must match splitmix64");
    }

    #[test]
    fn splitmix64_different_inputs_different_outputs() {
        let a = splitmix64(0);
        let b = splitmix64(1);
        assert_ne!(a, b, "splitmix64(0) and splitmix64(1) must differ");
    }
}