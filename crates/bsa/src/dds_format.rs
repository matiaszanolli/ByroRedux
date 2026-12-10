/// DXGI block geometry: (texels-per-block-edge, bytes-per-block) for
/// Bethesda texture formats. Covers the union of the BA2 DX10 reader's
/// table and the BSA floor reader's table, including typeless formats
/// and edge cases that each formerly handled separately.
///
/// Returns `None` for formats not recognised by either reader.
#[must_use]
pub fn dxgi_block_geometry(format: u32) -> Option<(u32, u32)> {
    // Block-compressed formats (BC1..BC7) — same in both tables.
    let bc = match format {
        70..=72 | 79..=81 => Some((4, 8)),  // BC1, BC4
        73..=78 | 82..=84 | 94..=99 => Some((4, 16)), // BC2, BC3, BC5, BC6H, BC7
        _ => None,
    };

    // Uncompressed typeless / BGRA / R16 / R8 formats.
    let typeless = match format {
        27..=29 | 87 | 88 | 90..=93 => Some((1, 4)), // R8G8B8A8, B8G8R8X8 etc.
        56 => Some((1, 2)),                         // R16_UNORM
        61 => Some((1, 1)),                         // R8_UNORM
        10 | 11 => Some((1, 8)),                    // R16G16B16A16_FLOAT / UNORM
        31 => Some((1, 4)),                         // R8G8B8A8_SNORM
        _ => None,
    };

    bc.or(typeless)
}

#[cfg(test)]
mod tests {
    use super::*;

    // BC1 at 256×256 → 64×64 blocks × 8 bytes = 32768.
    #[test]
    fn bc1_256x256() {
        assert_eq!(dxgi_block_geometry(71), Some((4, 8)));
    }

    // BC7 at 512×256 → 128×64 blocks × 16 bytes = 131072.
    #[test]
    fn bc7_512x256() {
        assert_eq!(dxgi_block_geometry(98), Some((4, 16)));
    }

    // R8G8B8A8_UNORM typeless.
    #[test]
    fn rgba8_unorm_typeless() {
        assert_eq!(dxgi_block_geometry(28), Some((1, 4)));
    }

    // R16_UNORM.
    #[test]
    fn r16_unorm() {
        assert_eq!(dxgi_block_geometry(56), Some((1, 2)));
    }

    // R8_UNORM.
    #[test]
    fn r8_unorm() {
        assert_eq!(dxgi_block_geometry(61), Some((1, 1)));
    }

    // Unknown format.
    #[test]
    fn unknown_format() {
        assert_eq!(dxgi_block_geometry(0), None);
    }
}
