//! FUZE (`.fuz`) container parsing (#5912).
//!
//! Skyrim/FO4/FO76 voice lines ship as `.fuz`: a 12-byte `FUZE` header, the raw
//! `.lip` sync bytes, then a complete `RIFF`/`XWMA` stream. The header may
//! declare zero lip bytes. The container layout was verified by
//! `skyrim_fuz_container_shape` (#5464).
//!
//! The voice cache decodes the embedded WMA v2 in process through the
//! statically linked xWMA decoder (#7415). It applies the static PCM limit
//! and records failures for the dialogue caller's subtitle fallback.

/// Static xWMA decoded PCM limit and default voice cache budget (64 MiB).
pub const MAX_PCM_BYTES: usize = 64 * 1024 * 1024;

/// Per-segment limit for retained lip data, whether embedded or standalone.
pub const MAX_LIP_BYTES: usize = 1024 * 1024;

/// A parsed FUZE container: the `.lip` payload and the whole embedded
/// `RIFF`/`XWMA` image (it is a complete RIFF file of its own).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FuzContainer<'a> {
    /// The `FUZE` header's version field (1 on every observed file).
    pub version: u32,
    /// The raw sync bytes, with a validated range in the container.
    pub lip: &'a [u8],
    /// The complete `RIFF`/`XWMA` audio stream.
    pub xwma: &'a [u8],
}

/// Parse the FUZE container: magic + version + `.lip` size, the `.lip`
/// payload, then the whole remaining tail as the xWMA image (validated
/// to at least open as `RIFF....XWMA`).
pub fn parse_fuz(data: &[u8]) -> Option<FuzContainer<'_>> {
    if data.len() < 16 || &data[0..4] != b"FUZE" {
        return None;
    }
    let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
    let lip_size = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
    // The header is exactly 12 bytes; the `.lip` payload follows
    // immediately (its own `01 00 00 00` version word is INSIDE the lip
    // data, not container padding — the empirical probe that pinned the
    // layout put the RIFF at 12 + lip_size and found it there).
    let lip_end = 12usize.checked_add(lip_size)?;
    let lip = data.get(12..lip_end)?;
    let xwma = data.get(lip_end..)?;
    if xwma.len() < 12 || &xwma[0..4] != b"RIFF" || &xwma[8..12] != b"XWMA" {
        return None;
    }
    Some(FuzContainer {
        version,
        lip,
        xwma,
    })
}

/// The container of a FUZE-marked voice asset, `None` for any other format, and an error for a
/// marked one that does not parse.
pub(crate) fn voice_container(bytes: &[u8]) -> std::io::Result<Option<FuzContainer<'_>>> {
    if !bytes.starts_with(b"FUZE") {
        return Ok(None);
    }
    parse_fuz(bytes).map(Some).ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid FUZE container or missing RIFF/XWMA",
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn container_preserves_lip_and_inner_stream() {
        let xwma = b"RIFF\x04\0\0\0XWMA";
        let mut fuz = b"FUZE\x01\0\0\0\x09\0\0\0LIPSLIPSY".to_vec();
        fuz.extend_from_slice(xwma);

        let container = parse_fuz(&fuz).expect("container parses");
        assert_eq!(container.version, 1);
        assert_eq!(container.lip, b"LIPSLIPSY");
        assert_eq!(container.xwma, xwma);
    }

    #[test]
    fn malformed_containers_decline() {
        assert_eq!(parse_fuz(b"NOPE"), None, "bad magic");
        assert_eq!(parse_fuz(b"FUZE\x01"), None, "truncated header");
        assert_eq!(
            parse_fuz(b"FUZE\x01\0\0\0\xff\xff\xff\xffRIFF\x04\0\0\0XWMA"),
            None,
            "lip size exceeds input"
        );
        assert_eq!(
            parse_fuz(b"FUZE\x01\0\0\0\0\0\0\0RIFF\x04\0\0\0WAVE"),
            None,
            "non-XWMA form"
        );
    }

    fn voice_data_dir<'a>(
        configured: Option<&'a Path>,
        fallback: &'a Path,
        strict: bool,
    ) -> Option<&'a Path> {
        // Select before validating so a broken override cannot test another install (#8174).
        let dir = configured
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or(fallback);
        if dir.is_dir() {
            return Some(dir);
        }
        assert!(
            !strict,
            "BYROREDUX_REQUIRE_GAME_DATA set but {dir:?} is not a directory"
        );
        eprintln!("[fuz] skipping: no Skyrim SE data at {dir:?}");
        None
    }

    #[test]
    fn strict_voice_data_uses_fallback_only_for_absent_or_empty_override() {
        let fallback = Path::new(env!("CARGO_MANIFEST_DIR"));
        let configured = fallback.join("src");
        assert_eq!(voice_data_dir(None, fallback, true), Some(fallback));
        assert_eq!(
            voice_data_dir(Some(Path::new("")), fallback, true),
            Some(fallback)
        );
        assert_eq!(
            voice_data_dir(Some(&configured), fallback, true),
            Some(configured.as_path())
        );
    }

    #[test]
    #[should_panic(expected = "missing-skyrim-data")]
    fn strict_voice_data_rejects_invalid_override_even_with_fallback() {
        let fallback = Path::new(env!("CARGO_MANIFEST_DIR"));
        let missing = fallback.join("Cargo.toml").join("missing-skyrim-data");
        voice_data_dir(Some(&missing), fallback, true);
    }

    /// A vanilla SE line parses and the shared static loader decodes it.
    #[test]
    fn real_voice_line_parses_and_decodes() {
        // The strict lane fails both skips, not only the missing directory (#7890).
        let strict = std::env::var("BYROREDUX_REQUIRE_GAME_DATA").is_ok_and(|v| v != "0");
        let configured = std::env::var_os("BYROREDUX_SKYRIMSE_DATA");
        let fallback =
            Path::new("/mnt/data/SteamLibrary/steamapps/common/Skyrim Special Edition/Data");
        let Some(data_dir) = voice_data_dir(configured.as_deref().map(Path::new), fallback, strict)
        else {
            return;
        };
        let bsa_path = data_dir.join("Skyrim - Voices_en0.bsa");
        if !bsa_path.is_file() {
            assert!(!strict, "BYROREDUX_REQUIRE_GAME_DATA set but {bsa_path:?} is not a file");
            eprintln!("[fuz] skipping: no Voices archive");
            return;
        }
        let archive = byroredux_bsa::BsaArchive::open(&bsa_path).expect("open voices bsa");
        let path = archive
            .list_files()
            .into_iter()
            .find(|f| f.to_ascii_lowercase().ends_with(".fuz"))
            .expect("the voice archive ships .fuz lines");
        let bytes = archive.extract(path).expect("extract");
        let container = parse_fuz(&bytes).expect("vanilla container parses");
        let metadata = byroredux_xwma::Decoder::open(container.xwma)
            .expect("vanilla xWMA parses")
            .metadata();
        let duration = f64::from(metadata.frame_count) / f64::from(metadata.sample_rate);
        assert!(
            duration > 0.2 && duration < 60.0,
            "a dialogue line lasts a sane span, got {duration}s"
        );
        let sound = crate::load_named_sound_from_bytes(path, container.xwma.to_vec())
            .expect("vanilla xWMA decodes");
        assert!(
            (sound.duration().as_secs_f64() - duration).abs() < 0.5,
            "decoded duration {:.3} ~= dpds duration {duration:.3}",
            sound.duration().as_secs_f64()
        );
    }
}
