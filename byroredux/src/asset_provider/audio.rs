//! FormID → archive-relative audio path resolution, and the sound provider:
//! the sound archives plus the loose `Data` tier, which the music controller
//! (`byroredux/src/music`, `docs/engine/music.md`) resolves every music path
//! through, loose first (Game Music MUS-SRC-011, MUS-SRC-013).
//!
//! EX-16 item 1 (#2372) named the FormID→path gap as the missing half of
//! REGN ambient-sound consumption: `RegionDataKind::Sound` carries a
//! `sound_form: u32` pointing at a `SOUN` record, but until
//! `soun::parse_soun` there was no decoded file path to resolve it to.
//! [`resolve_sound_path`]/[`sound_archive_path`] are the pure
//! lookup/normalization pair (mirroring `script::pex_archive_path`'s shape for
//! Papyrus `.pex` names). REGN background music is the music controller's
//! now: the region path that played a `SOUN` from `--sounds-bsa` is gone.
//!
//! Deliberately still NOT covered: the `incidental`/`sounds` ambient-loop
//! fields, or a spatial REGN-keyed `AudioEmitter` (#3301).

use super::*;
use byroredux_core::ecs::Resource;
use byroredux_plugin::esm::records::SounRecord;
use std::collections::HashMap;

/// Look up a `SOUN` FormID's decoded `FNAM` path, verbatim. Returns `None`
/// when the FormID isn't a known SOUN (bad data) or the record omitted
/// `FNAM` (rare placeholder records — see `soun::parse_soun`'s doc).
///
/// #3914 — the path is a **file or a folder** (`SounRecord::is_folder`;
/// 50.8 % of FNV's `SOUN` records author a folder of variants). Callers
/// must check [`sound_is_folder`] before handing the result to
/// [`sound_archive_path`] + [`SoundArchiveProvider::extract`]: a folder is
/// never an archive entry, so extracting it is a guaranteed miss that
/// looks exactly like missing content.
pub(crate) fn resolve_sound_path(sounds: &HashMap<u32, SounRecord>, form_id: u32) -> Option<&str> {
    sounds
        .get(&form_id)
        .map(|s| s.sound_path.as_str())
        .filter(|p| !p.is_empty())
}

/// Whether a `SOUN` FormID's `FNAM` names a folder of variant files rather
/// than one file (#3914; see [`SounRecord::is_folder`]). `false` for an
/// unresolved FormID, same fail-closed posture as [`resolve_sound_path`] —
/// kept as its own pure lookup, mirroring [`resolve_sound_path`].
pub(crate) fn sound_is_folder(sounds: &HashMap<u32, SounRecord>, form_id: u32) -> bool {
    sounds.get(&form_id).is_some_and(|s| s.is_folder())
}

/// Normalise a `SOUN.FNAM` value to its archive form: lowercase,
/// backslash-separated, under the `sound\` folder. `FNAM` is authored
/// relative to `Data\Sound\` without that prefix, the way `MODL` is
/// relative to `Meshes\` and `ICON` to `Textures\` — but unlike those,
/// `FNAM` is not always a file (#3914): a folder-form value keeps its
/// trailing separator here (`fx\amb\ceilingcrumble\` →
/// `sound\fx\amb\ceilingcrumble\`), which is an entry *prefix*, never an
/// entry key — only a file-form result is valid input to
/// [`SoundArchiveProvider::extract`]. A path that already carries the
/// folder, or uses forward slashes, is accepted unchanged in meaning.
/// Mirrors `script::pex_archive_path`.
pub(crate) fn sound_archive_path(sound_path: &str) -> String {
    let mut path = sound_path.replace('/', "\\").to_ascii_lowercase();
    // Some records author the path from the game root (`Data\Sound\FX\OBJ\PullChain\…`,
    // Skyrim.esm's pull-chain descriptors); the archive key is `sound\fx\…`.
    if let Some(rest) = path.strip_prefix("data\\") {
        path = rest.to_owned();
    }
    if !path.starts_with("sound\\") {
        path = format!("sound\\{path}");
    }
    path
}

/// Searches loose roots and game archives for sound files by archive-relative path.
/// `--sounds-bsa` is repeatable — LAST-listed wins (#3917 flipped the
/// lookup from #3776's first-wins; list override/mod archives after the
/// vanilla one), the opposite precedence of `ScriptProvider`. A provider
/// with neither loose roots nor archives makes every lookup a clean miss so callers
/// fall through to "nothing to play" the same way an unregistered SOUN
/// would.
///
/// This is a different animal from the ad hoc `Archive::open` calls in
/// `try_load_default_footstep`/`try_load_default_water_splash`: those each
/// resolve exactly one hardcoded canonical path once at boot, so reopening
/// the archive on the spot is fine. REGN ambient dispatch resolves an
/// arbitrary FormID-driven path on every cell/tile change for the whole
/// engine session, which needs a persistent handle — the same reason
/// `ScriptProvider` exists instead of every VMAD attach reopening
/// `--scripts-bsa` from scratch.
pub(crate) struct SoundArchiveProvider {
    archives: ArchiveSet,
    /// The loose tiers (#6200's shared index, which includes the `music`
    /// root): `Data`, then each mod root in root order (LMC-AST-010), the
    /// later winning; all of them win over every archive, as loose files do
    /// for every other asset (Game Music MUS-SRC-013).
    loose: ArchiveSet,
}

impl SoundArchiveProvider {
    pub(crate) fn new() -> Self {
        Self {
            archives: ArchiveSet::new(),
            loose: ArchiveSet::new(),
        }
    }

    /// True when neither the loose nor archived tier can serve a lookup.
    pub(crate) fn is_empty(&self) -> bool {
        self.loose.is_empty() && self.archives.is_empty()
    }

    /// Extract raw bytes for an archive-relative **file** path (as produced
    /// by [`sound_archive_path`] from a file-form `FNAM`).
    ///
    /// **Precedence: last-listed archive wins**, matching Bethesda load order
    /// and the mesh / texture / material pools #3637 (`3562401b`) inverted.
    /// Sound archives are plain content archives like those three, so they
    /// follow the same rule; `ScriptProvider` is first-wins deliberately and
    /// for a different reason (`--scripts-bsa` carries a mod principal and
    /// override archives are listed first — #1743 / SCR-D7-03), which is why
    /// that one says so in its own doc.
    ///
    /// #3917 — this provider was missed by #3637's sweep and stayed
    /// first-wins. That was inert while the FNV profile listed one sound
    /// archive, but `[profiles.fnv]` now lists
    /// `["Fallout - Sound.bsa", "Update.bsa"]` with a comment stating the
    /// patch goes last "under last-wins" — which this function was not
    /// honouring. Measured on the shipped archives: the two overlap on
    /// exactly one key, `sound\fx\wpn\minigun\wpn_minigun_spin_lpm.wav`,
    /// and the copies differ (267 774 B in `Fallout - Sound.bsa` vs 210 534 B
    /// in `Update.bsa`), so first-wins really was serving the unpatched
    /// audio. `--game skyrim_se` supplies two sound archives as well.
    ///
    /// A folder-form path (#3914) is never an entry key — it always misses
    /// here, so callers gate on [`sound_is_folder`] first rather than reading
    /// that miss as missing content. Variant selection inside a folder is a
    /// policy decision no consumer has made yet, so there is deliberately no
    /// `extract_any_in(folder)` sibling.
    pub(crate) fn extract(&self, archive_path: &str) -> Option<Vec<u8>> {
        self.loose.extract_first(archive_path).or_else(|| self.archives.extract_first(archive_path))
    }

    /// Resolve dialogue audio and its same-stem lip sidecar. An embedded lip
    /// payload stays in effect unless a sidecar is at least as high in the
    /// profile order as the selected audio.
    pub(crate) fn extract_dialogue(&self, path: &str) -> Option<(Vec<u8>, Option<Vec<u8>>)> {
        use byroredux_audio::fuz::{MAX_LIP_BYTES, parse_fuz};

        let (rank, audio) = self.extract_ranked(path, 0, None, |_| true)?;
        let fuz = parse_fuz(&audio);
        let embedded = fuz.map(|container| container.lip).filter(|bytes| {
            (1..=MAX_LIP_BYTES).contains(&bytes.len()) && lip_is_not_defective(path, bytes)
        });
        let minimum_rank = if embedded.is_some() { rank } else { 0 };
        let sidecar = path.rsplit_once('.').and_then(|(stem, _)| {
            let lip_path = format!("{stem}.lip");
            self.extract_ranked(&lip_path, minimum_rank, Some(MAX_LIP_BYTES), |bytes| {
                lip_is_not_defective(&lip_path, bytes)
            })
            .map(|(_, bytes)| bytes)
        });

        // Give the cache the final selection. Passing the original FUZE with
        // no sidecar would let it recover a rejected embedded lip (#8172).
        match fuz {
            Some(container) => {
                let lip = sidecar.or_else(|| embedded.map(|bytes| bytes.to_vec()));
                Some((container.xwma.to_vec(), lip))
            }
            None => Some((audio, sidecar)),
        }
    }

    /// Report the source that actually supplied the bytes, including when an
    /// unreadable top entry fell through. Both pools are indexed by path.
    fn extract_ranked(
        &self,
        path: &str,
        minimum_rank: usize,
        limit: Option<usize>,
        accept: impl Fn(&[u8]) -> bool,
    ) -> Option<(usize, Vec<u8>)> {
        for (pool, base) in [(&self.loose, self.archives.len()), (&self.archives, 0)] {
            let first = minimum_rank.saturating_sub(base);
            let Some(last) = pool.locate(path) else { continue };
            let Some(sources) = pool.get(first..=last) else { continue };
            for (offset, archive) in sources.iter().enumerate().rev() {
                let allowed = |size| limit.is_none_or(|max| (1..=max).contains(&size));
                if limit.is_some() && !archive.declared_size(path).is_ok_and(allowed) {
                    continue;
                }
                if let Some(bytes) = archive.extract_or_warn(path)
                    && allowed(bytes.len())
                    && accept(&bytes)
                {
                    return Some((base + first + offset, bytes));
                }
            }
        }
        None
    }

    /// Every entry under `music\` the loose tier and the archives hold, lower-cased and
    /// backslash-separated: what a music path or folder form resolves against
    /// (`docs/engine/music.md` §1).
    pub(crate) fn music_keys(&self) -> std::collections::BTreeSet<String> {
        self.loose
            .iter()
            .chain(self.archives.iter())
            .flat_map(|archive| archive.all_paths())
            .map(|path| path.replace('/', "\\").to_ascii_lowercase())
            .filter(|path| path.starts_with("music\\"))
            .collect()
    }
}

impl Resource for SoundArchiveProvider {}

/// Build a [`SoundArchiveProvider`] from CLI arguments. Accepts repeated
/// `--sounds-bsa <path>` flags (the same flag `try_load_default_footstep`/
/// `try_load_default_water_splash` already consume for their one-off
/// canonical-path loads — opening the archives here again is cheap:
/// `BsaArchive`/`Ba2Archive::open` reads only the file table, not the
/// payload). The loose tiers (the game's `Data` folder and each enabled mod
/// root) are consulted before the archives (MUS-SRC-011, -013).
pub(crate) fn build_sound_archive_provider(args: &[String]) -> SoundArchiveProvider {
    let mut provider = SoundArchiveProvider::new();
    provider.loose = super::archive::open_loose_tiers(args).into();
    let mut i = 0;
    while i < args.len() {
        if args[i] == "--sounds-bsa"
            && let Some(path) = args.get(i + 1) {
                match Archive::open(path) {
                    Ok(a) => {
                        log::info!("Opened sound archive: '{path}'");
                        provider.archives.push(a);
                    }
                    Err(e) => log::warn!("Failed to open sound archive '{path}': {e}"),
                }
                i += 2;
                continue;
            }
        i += 1;
    }
    provider
}


/// Whether `bytes`, the lip data of `path` (a `.lip` sidecar or a FUZE voice file), are not
/// defective. A clip whose bytes do not decode in its own layout is warned about once per path and
/// dropped, so an embedded FUZE lip under a broken sidecar still moves the face (#7889). A clip in a
/// layout the reader does not take (Skyrim's creature voices, #7890) is kept as it was.
fn lip_is_not_defective(path: &str, bytes: &[u8]) -> bool {
    let Err(byroredux_facegen::SpeechRefusal::Defective(why)) = byroredux_facegen::lip::LipClip::parse(bytes) else {
        return true;
    };
    if super::report_once("lip-parse", path) {
        log::warn!("voice '{path}': its lip data does not decode ({why}); skipping this candidate");
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;


    fn soun(form_id: u32, path: &str) -> SounRecord {
        SounRecord {
            form_id,
            editor_id: String::new(),
            sound_path: path.to_string(),
            looping: false,
            variants: Vec::new(),
            ..Default::default()
        }
    }

    #[test]
    fn resolve_sound_path_finds_known_form_id() {
        let mut sounds = HashMap::new();
        sounds.insert(0x1234, soun(0x1234, "fx\\explosion01.wav"));
        assert_eq!(
            resolve_sound_path(&sounds, 0x1234),
            Some("fx\\explosion01.wav")
        );
    }

    #[test]
    fn resolve_sound_path_missing_form_id_returns_none() {
        let sounds = HashMap::new();
        assert_eq!(resolve_sound_path(&sounds, 0xDEAD_BEEF), None);
    }

    #[test]
    fn resolve_sound_path_empty_fnam_returns_none() {
        // Placeholder SOUN with no FNAM decodes to an empty path — treat
        // it the same as "not found" rather than handing callers an
        // archive lookup that can never hit.
        let mut sounds = HashMap::new();
        sounds.insert(0x5, soun(0x5, ""));
        assert_eq!(resolve_sound_path(&sounds, 0x5), None);
    }




    /// #3914 — the folder form is carried through the FormID lookup
    /// unchanged, and the sibling predicate reports it, so a consumer can
    /// branch before it ever reaches `extract`.
    #[test]
    fn sound_is_folder_true_for_a_folder_form_record() {
        let mut sounds = HashMap::new();
        sounds.insert(0x77, soun(0x77, "fx\\amb\\ceilingcrumble\\"));
        assert!(sound_is_folder(&sounds, 0x77));
        assert_eq!(
            resolve_sound_path(&sounds, 0x77),
            Some("fx\\amb\\ceilingcrumble\\"),
            "the folder path itself still resolves — only its kind differs"
        );
    }

    #[test]
    fn sound_is_folder_false_for_a_file_form_record_and_unknown_form_id() {
        let mut sounds = HashMap::new();
        sounds.insert(0x1234, soun(0x1234, "fx\\explosion01.wav"));
        assert!(!sound_is_folder(&sounds, 0x1234));
        assert!(!sound_is_folder(&sounds, 0xDEAD_BEEF));
    }

    /// Skyrim.esm authors the pull-chain descriptors from the game root
    /// (`Data\Sound\FX\OBJ\PullChain\…`); the archive key has neither prefix.
    #[test]
    fn sound_archive_path_drops_a_game_root_prefix() {
        assert_eq!(
            sound_archive_path("Data\\Sound\\FX\\OBJ\\PullChain\\OBJ_PullChain_Down_01.wav"),
            "sound\\fx\\obj\\pullchain\\obj_pullchain_down_01.wav"
        );
        assert_eq!(sound_archive_path("fx\\a.wav"), "sound\\fx\\a.wav");
    }

    /// #3914 — a folder-form value keeps its trailing separator through
    /// normalisation: the result is an entry prefix, never an entry key.
    #[test]
    fn sound_archive_path_keeps_folder_form_trailing_separator() {
        assert_eq!(
            sound_archive_path("FX\\Amb\\CeilingCrumble\\"),
            "sound\\fx\\amb\\ceilingcrumble\\"
        );
        assert_eq!(
            sound_archive_path("fx/amb/ceilingcrumble/"),
            "sound\\fx\\amb\\ceilingcrumble\\"
        );
    }

    #[test]
    fn sound_archive_path_prepends_folder_and_lowercases() {
        assert_eq!(
            sound_archive_path("FX\\Explosion01.wav"),
            "sound\\fx\\explosion01.wav"
        );
    }

    #[test]
    fn sound_archive_path_normalizes_forward_slashes() {
        assert_eq!(
            sound_archive_path("amb/wind_loop.wav"),
            "sound\\amb\\wind_loop.wav"
        );
    }

    #[test]
    fn sound_archive_path_does_not_double_prefix() {
        // Defensive: a path already authored with the `sound\` folder
        // (non-vanilla authoring) must not become `sound\sound\...`.
        assert_eq!(
            sound_archive_path("sound\\fx\\explosion01.wav"),
            "sound\\fx\\explosion01.wav"
        );
    }

    #[test]
    fn sound_archive_provider_starts_empty() {
        let provider = SoundArchiveProvider::new();
        assert!(provider.is_empty());
        assert!(provider.extract("sound\\fx\\explosion01.wav").is_none());
    }

    #[test]
    fn build_sound_archive_provider_without_flag_is_empty() {
        let provider = build_sound_archive_provider(&["byroredux".to_string()]);
        assert!(provider.is_empty());
    }

    #[test]
    fn build_sound_archive_provider_with_unopenable_path_stays_empty() {
        // A bad/missing path must warn and skip, not panic the whole boot.
        let provider = build_sound_archive_provider(&[
            "--sounds-bsa".to_string(),
            "/nonexistent/path/does-not-exist.bsa".to_string(),
        ]);
        assert!(provider.is_empty());
    }

    /// #8172 — exercise both tiers and the cache's embedded fallback.
    #[test]
    fn rejected_lips_fall_through_only_to_eligible_sources() {
        use crate::xwma_fixture;

        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path().join("base.ba2");
        let patch = tmp.path().join("patch.ba2");
        let loose = tmp.path().join("loose");
        std::fs::create_dir_all(loose.join("sound/voice")).unwrap();
        let path = r"sound\voice\line.fuz";
        let lip_path = r"sound\voice\line.lip";
        let broken = [1_u32, 16 + 8 + 132, 1].map(u32::to_le_bytes).concat();
        let clip = |marker| {
            let mut bytes = broken.clone();
            bytes.extend_from_slice(&[1, 0, 3, 0, marker, 0, 3, 0, 0, 132, 0]);
            assert!(byroredux_facegen::lip::LipClip::parse(&bytes).is_ok());
            bytes
        };
        let standalone = clip(1);
        let embedded = clip(2);
        crate::asset_provider::tests::write_ba2(&base, &[(lip_path, &standalone, false)]);
        std::fs::write(loose.join("sound/voice/line.lip"), &broken).unwrap();

        let load = |payload: &[u8], include_base: bool| {
            let mut voice = b"FUZE\x01\0\0\0".to_vec();
            voice.extend_from_slice(&(payload.len() as u32).to_le_bytes());
            voice.extend_from_slice(payload);
            voice.extend(xwma_fixture::stream(&xwma_fixture::format(1), 6_144));
            crate::asset_provider::tests::write_ba2(
                &patch,
                &[(path, &voice, false), (lip_path, &broken, false)],
            );
            let mut provider = build_sound_archive_provider(&[
                crate::mod_roots::LOOSE_ROOT_FLAG.to_owned(),
                loose.to_string_lossy().into_owned(),
            ]);
            assert!(provider.loose.locate(lip_path).is_some());
            if include_base {
                provider.archives.push(Archive::open(&base.to_string_lossy()).unwrap());
            }
            provider.archives.push(Archive::open(&patch.to_string_lossy()).unwrap());
            byroredux_audio::VoiceSoundCache::default()
                .get_or_load_dialogue(path, || provider.extract_dialogue(path))
                .expect("audio still decodes")
                .lip
        };

        assert_eq!(load(&[], true).as_deref(), Some(standalone.as_slice()));
        assert_eq!(load(&broken, true).as_deref(), Some(standalone.as_slice()));
        assert_eq!(load(&embedded, true).as_deref(), Some(embedded.as_slice()));
        assert!(load(&broken, false).is_none());
    }

    /// #7889 — only lip bytes defective in their own layout are dropped (so an embedded FUZE lip
    /// under them is used); a clip in another layout, as Skyrim's creature voices ship, is kept.
    #[test]
    fn only_a_defective_lip_is_dropped() {
        let header = |flags: u32| [1_u32, 16 + 8 + 132, flags].map(u32::to_le_bytes).concat();
        let mut decodes = header(1);
        decodes.extend_from_slice(&[1, 0, 7, 0, 0, 132, 0]);
        assert!(lip_is_not_defective("sound\\voice\\a.lip", &decodes));

        assert!(lip_is_not_defective("sound\\voice\\dragon.fuz", &header(9)), "another layout is kept");
        assert!(!lip_is_not_defective("sound\\voice\\broken.lip", &header(1)), "a truncated clip is dropped");
    }
}
