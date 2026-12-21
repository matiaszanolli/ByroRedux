//! The deterministic mixing functions the workspace shares: SplitMix64
//! (#7972) and 64-bit FNV-1a (#7973).
//!
//! Both are part of on-disk and replay contracts (the save schema fingerprint,
//! condition string IDs, seeded picks), so their output for a given input must
//! not change.

/// SplitMix64's state increment (the golden-ratio constant). A generator that
/// keeps state adds this to it once per draw.
pub const SPLITMIX64_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;

/// SplitMix64's output mix alone, with no increment.
#[must_use]
pub fn splitmix64_finalize(z: u64) -> u64 {
    let z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    let z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z ^ (z >> 31)
}

/// One SplitMix64 step: add [`SPLITMIX64_GAMMA`], then mix. The state is not
/// stored here, so a caller that wants a sequence advances its own.
#[must_use]
pub fn splitmix64(state: u64) -> u64 {
    splitmix64_finalize(state.wrapping_add(SPLITMIX64_GAMMA))
}

/// The state a 64-bit FNV-1a hash starts from.
pub const FNV1A_64_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

const FNV1A_64_PRIME: u64 = 0x0000_0100_0000_01b3;

/// Continue a 64-bit FNV-1a hash. Takes any byte iterator, so a caller can
/// fold case or hash several pieces without building a buffer.
#[must_use]
pub fn fnv1a_64_extend(state: u64, bytes: impl IntoIterator<Item = u8>) -> u64 {
    bytes.into_iter().fold(state, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(FNV1A_64_PRIME)
    })
}

/// The 64-bit FNV-1a hash of `bytes`.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    fnv1a_64_extend(FNV1A_64_OFFSET, bytes.iter().copied())
}

/// A 64-bit FNV-1a [`Hasher`](std::hash::Hasher). Unlike `DefaultHasher`, whose
/// algorithm `std` leaves unspecified, its output is fixed, so a caller can
/// write a fingerprint to disk or compare one across builds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fnv1a64(u64);

impl Fnv1a64 {
    #[must_use]
    pub fn new() -> Self {
        Self(FNV1A_64_OFFSET)
    }
}

impl Default for Fnv1a64 {
    fn default() -> Self {
        Self::new()
    }
}

impl std::hash::Hasher for Fnv1a64 {
    fn finish(&self) -> u64 {
        self.0
    }

    fn write(&mut self, bytes: &[u8]) {
        self.0 = fnv1a_64_extend(self.0, bytes.iter().copied());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The `Hasher` form agrees with the free functions, however the input is split.
    #[test]
    fn fnv1a_64_hasher_matches_the_free_function() {
        use std::hash::Hasher;
        let mut whole = Fnv1a64::new();
        whole.write(b"foobar");
        let mut split = Fnv1a64::default();
        split.write(b"foo");
        split.write(b"bar");
        assert_eq!(whole.finish(), fnv1a_64(b"foobar"));
        assert_eq!(split.finish(), whole.finish());
        assert_eq!(Fnv1a64::new().finish(), FNV1A_64_OFFSET);
    }

    /// The first two outputs of the SplitMix64 reference generator seeded 0.
    #[test]
    fn splitmix64_matches_the_reference_sequence() {
        assert_eq!(splitmix64(0), 0xE220_A839_7B1D_CDAF);
        assert_eq!(splitmix64(SPLITMIX64_GAMMA), 0x6E78_9E6A_A1B9_65F4);
    }

    /// Published FNV-1a 64 test vectors, whole and continued.
    #[test]
    fn fnv1a_64_matches_the_published_vectors() {
        assert_eq!(fnv1a_64(b""), FNV1A_64_OFFSET);
        assert_eq!(fnv1a_64(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert_eq!(fnv1a_64(b"foobar"), 0x8594_4171_f739_67e8);
        assert_eq!(fnv1a_64_extend(fnv1a_64(b"foo"), *b"bar"), fnv1a_64(b"foobar"));
    }
}
