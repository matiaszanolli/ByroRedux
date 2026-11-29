//! `.spt` tag table: the payload shape that follows each tag.
//!
//! This is the one table. The reader ([`crate::parser`]) and the corpus
//! census (`recon::census`) both use it.
//!
//! ## Provenance
//!
//! The shapes of the tags the first dictionary lacked, or mis-sized, started
//! from the format notes of the third-party
//! [spttools](https://github.com/anahuj/spttools) project (`FORMAT`, read
//! 2026-11-28). Its README declares the code GPL, so no spttools code or text
//! is copied here (TREE-DEC-007). A shape is supported by our own corpus: all
//! 159 vanilla `.spt` files walk to exactly their last byte with no tag
//! outside this table (`docs/tag-census.md`). That supports the sizes; it says
//! nothing about what a tag means.

/// On-wire payload shape of a tag.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SptTagKind {
    /// No payload: the next 4 bytes are another tag. Section markers.
    Bare,
    /// 1 byte (`u8` / `bool`).
    U8,
    /// 4 bytes. Whether they are an integer or a float is per tag; the reader
    /// keeps the raw bits.
    U32,
    /// 12 bytes: three floats.
    Vec3,
    /// A fixed number of bytes whose layout is not decoded.
    FixedBytes(u8),
    /// `u32` length, then that many bytes: texture paths, curve text.
    String,
    /// `u32` count, then `count * stride` bytes.
    ArrayBytes { stride: u8 },
    /// Not in the table. The reader stops here and names the tag
    /// (TREE-DEC-010); mod content may carry later-version sections.
    Unknown,
}

/// The payload shape of `tag`.
pub fn dispatch_tag(tag: u32) -> SptTagKind {
    use SptTagKind::*;
    match tag {
        // Section markers.
        1001..=1005
        | 1007..=1012
        | 1015..=1017
        | 8000
        | 8001
        | 9000
        | 9001
        | 9005
        | 9006
        | 10000
        | 10001
        | 11000
        | 11001
        | 12000
        | 12001
        | 13000
        | 13001
        | 14000
        | 14001
        | 15000
        | 15001
        | 16000
        | 16001
        | 18000
        | 18001
        | 19000
        | 19001
        | 20000
        | 20001 => Bare,

        2002 | 3003 | 3006 | 3009 | 4000 | 5006 | 6015 | 6016 | 13007 | 15002 | 20003 | 20004
        | 22000 => U8,

        1006
        | 1014
        | 2001
        | 2003
        | 2005..=2007
        | 3000..=3002
        | 3004
        | 3005
        | 3007
        | 3008
        | 3010
        | 4002
        | 4007
        | 5005
        | 6008..=6014
        | 8002
        | 8004
        | 8006..=8008
        | 9002..=9004
        | 9007..=9014
        | 11002
        | 13002..=13004
        | 13006
        | 13008..=13013
        | 14003..=14008
        | 15003
        | 16002..=16014
        | 19002
        | 21000
        | 21001 => U32,

        4001 | 4004..=4006 | 5000..=5004 | 18002..=18004 => Vec3,

        12002 => FixedBytes(16),
        12003 => FixedBytes(20),
        20005 => FixedBytes(32),
        8003 | 8005 | 8009 => FixedBytes(52),

        1000 | 2000 | 4003 | 6000..=6007 | 6017 | 13005 | 14002 | 18005 | 20002 => String,

        // Texture quads, eight floats each.
        10002..=10004 => ArrayBytes { stride: 32 },

        _ => Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_carry_no_payload() {
        for tag in [1001, 1002, 1016, 1017, 8000, 9000, 13000, 13001, 20001] {
            assert_eq!(dispatch_tag(tag), SptTagKind::Bare, "tag {tag}");
        }
    }

    #[test]
    fn each_fixed_size_shape() {
        for tag in [2002, 3003, 4000, 13007, 15002, 22000] {
            assert_eq!(dispatch_tag(tag), SptTagKind::U8, "tag {tag}");
        }
        for tag in [1006, 1014, 2006, 6008, 6012, 13008, 13013, 16013, 21001] {
            assert_eq!(dispatch_tag(tag), SptTagKind::U32, "tag {tag}");
        }
        for tag in [4001, 4006, 5000, 5004, 18002] {
            assert_eq!(dispatch_tag(tag), SptTagKind::Vec3, "tag {tag}");
        }
        for (tag, size) in [(12002, 16), (12003, 20), (20005, 32), (8003, 52)] {
            assert_eq!(dispatch_tag(tag), SptTagKind::FixedBytes(size), "{tag}");
        }
    }

    #[test]
    fn counted_shapes() {
        for tag in [2000, 4003, 6000, 6007, 6017, 13005, 14002, 18005, 20002] {
            assert_eq!(dispatch_tag(tag), SptTagKind::String, "tag {tag}");
        }
        for tag in [10002, 10003, 10004] {
            assert_eq!(
                dispatch_tag(tag),
                SptTagKind::ArrayBytes { stride: 32 },
                "tag {tag}"
            );
        }
    }

    #[test]
    fn tags_outside_the_table_are_unknown() {
        // Curve lengths and hex-aligned values an earlier analysis took for
        // tags, the 23000-and-up later-version bands, and out-of-range words.
        for tag in [0, 104, 4096, 5376, 5644, 23002, 71001, u32::MAX] {
            assert_eq!(dispatch_tag(tag), SptTagKind::Unknown, "tag {tag}");
        }
    }
}
