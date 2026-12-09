use super::*;

use byroredux_audio::SoundFailures;
use byroredux_core::settings::builtin::TextureStreamingMode;
use byroredux_nif::import::{MaterialTextureSet, MeshResolver};
use super::constant_texture::{constant_texture_dds, constant_texture_value};
use crate::memory_report::dead_textures::{role_is_sampled, RoleGates};
use byroredux_renderer::{TextureColorSpace, VulkanContext};

/// Provides file data by searching BSA/BA2 archives.
pub(crate) struct TextureProvider {
    texture_archives: ArchiveSet,
    mesh_archives: ArchiveSet,
    /// The archive generation this provider opened. An unstable build reads full textures.
    archive_generation: Option<u64>,
    /// Prefix for this provider's texture-registry cache keys — never for
    /// archive lookups. The registry keys bindless slots by path alone, which
    /// is exact for one game per process; the Studio gallery keeps several
    /// titles resident at once and they ship *different* files under one path
    /// (FO76 re-authors FO4's, SE re-exports LE's). `None` everywhere else.
    registry_namespace: Option<String>,
    /// Archive reads + inflates on the texture-resolve miss path — the DDS
    /// extraction the main thread pays when a REFR names a texture the
    /// registry hasn't loaded yet. Cumulative; streaming telemetry diffs it
    /// around each apply slice to attribute that slice's extract cost.
    resolve_extract: ResolveExtractCounters,
    /// Background-read results the resolve miss path takes before reading
    /// the archive itself — see `texture_prefetch`.
    pub(super) prefetch: super::texture_prefetch::PrefetchStore,
}

/// Cumulative texture-resolve extraction cost. Atomics because the provider
/// is shared (`Arc`) with the streaming worker, though only the main thread's
/// resolve path records into it.
#[derive(Default)]
struct ResolveExtractCounters {
    nanos: std::sync::atomic::AtomicU64,
    count: std::sync::atomic::AtomicU64,
    prefetched: std::sync::atomic::AtomicU64,
}

/// Snapshot of [`TextureProvider::resolve_extract_totals`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct ResolveExtractTotals {
    pub elapsed: std::time::Duration,
    pub count: u64,
    /// Of `count`, how many a background prefetch had already read.
    pub prefetched: u64,
}

impl ResolveExtractTotals {
    /// Cost accrued since `earlier`.
    pub(crate) fn since(self, earlier: Self) -> Self {
        Self {
            elapsed: self.elapsed.saturating_sub(earlier.elapsed),
            count: self.count.saturating_sub(earlier.count),
            prefetched: self.prefetched.saturating_sub(earlier.prefetched),
        }
    }
}

impl TextureProvider {
    pub(crate) fn new() -> Self {
        Self {
            texture_archives: ArchiveSet::new(),
            mesh_archives: ArchiveSet::new(),
            archive_generation: Some(super::archive_replacements()),
            registry_namespace: None,
            resolve_extract: ResolveExtractCounters::default(),
            prefetch: Default::default(),
        }
    }

    /// Total texture-resolve extraction cost so far (see `resolve_extract`).
    pub(crate) fn resolve_extract_totals(&self) -> ResolveExtractTotals {
        use std::sync::atomic::Ordering::Relaxed;
        ResolveExtractTotals {
            elapsed: std::time::Duration::from_nanos(self.resolve_extract.nanos.load(Relaxed)),
            count: self.resolve_extract.count.load(Relaxed),
            prefetched: self.resolve_extract.prefetched.load(Relaxed),
        }
    }

    /// Extract a texture on the resolve miss path, charging the read +
    /// inflate time (or the wait for a prefetch already reading it) to
    /// [`Self::resolve_extract_totals`].
    fn extract_for_resolve(&self, path: &str, floors: bool) -> Option<Vec<u8>> {
        use super::texture_prefetch::Staged;
        use std::sync::atomic::Ordering::Relaxed;
        let started = std::time::Instant::now();
        let (bytes, prefetched) = match self.prefetch.take(path) {
            Staged::Bytes(bytes) => (Some(bytes), true),
            Staged::Missing => (None, true),
            Staged::NotStaged => (self.extract_for_registry(path, floors), false),
        };
        let nanos = started.elapsed().as_nanos().min(u64::MAX as u128) as u64;
        self.resolve_extract.nanos.fetch_add(nanos, Relaxed);
        self.resolve_extract.count.fetch_add(1, Relaxed);
        if prefetched {
            self.resolve_extract.prefetched.fetch_add(1, Relaxed);
        }
        bytes
    }

    pub(crate) fn prefetch_stats(&self) -> super::PrefetchStats {
        self.prefetch.stats()
    }

    /// Drop staged prefetch results — see `texture_prefetch`.
    pub(crate) fn clear_prefetch(&self) {
        self.prefetch.clear();
    }

    /// Whether the registry already holds any view of `path` — the resolve
    /// would hit its cache, so prefetching the bytes would be wasted.
    pub(crate) fn texture_resident(&self, ctx: &VulkanContext, canonical: &str) -> bool {
        ctx.texture_registry
            .has_any_view_of_path(&self.registry_key(canonical))
    }

    /// Scope this provider's texture-registry entries to `namespace`.
    pub(crate) fn with_registry_namespace(mut self, namespace: &str) -> Self {
        self.registry_namespace = Some(format!("{namespace}@"));
        self
    }

    fn registry_key<'a>(&self, canonical: &'a str) -> std::borrow::Cow<'a, str> {
        match &self.registry_namespace {
            Some(namespace) => std::borrow::Cow::Owned(format!("{namespace}{canonical}")),
            None => std::borrow::Cow::Borrowed(canonical),
        }
    }

    /// The texture pool in lookup order (last wins), as cheap shared handles
    /// a background job can own — terrain height generation (#6195) reads
    /// its sources off the main thread through these.
    pub(crate) fn texture_archive_snapshot(&self) -> ArchiveSet {
        self.texture_archives.clone()
    }

    /// The mesh pool in lookup order (last wins), as cheap shared handles a
    /// worker job can own: archetype idle clips (MRS-ANM-002) read their
    /// behavior graphs, rigs and clips off the frame thread through these.
    pub(crate) fn mesh_archive_snapshot(&self) -> MeshArchives {
        MeshArchives(self.mesh_archives.clone())
    }

    /// Every importable model (`.nif`, plus SpeedTree `.spt`) across the mesh
    /// archives, sorted and de-duplicated, as exact archive keys.
    ///
    /// Reads each backend's own file table (`Archive::all_paths`):
    /// `Archive::list_files` is blank for BSAs on purpose (see its doc), which
    /// would hide every pre-FO4 game.
    pub(crate) fn mesh_asset_paths(&self) -> Vec<String> {
        let mut paths: Vec<String> = self
            .mesh_archives
            .iter()
            .flat_map(|archive| archive.all_paths())
            .filter(|path| path.ends_with(".nif") || path.ends_with(".spt"))
            .map(str::to_owned)
            .collect();
        paths.sort_unstable();
        paths.dedup();
        paths
    }

    /// Extract a texture (DDS) from texture archives.
    ///
    /// Paths are normalized before lookup: anything that doesn't already
    /// start with `textures\` gets the prefix prepended. Bethesda WTHR /
    /// CLMT / LTEX records author paths relative to the `textures\`
    /// root (e.g. `sky\cloudsnoon.dds`, `landscape\dirt02.dds`) but
    /// the archive layer stores them with the full `textures\` prefix.
    /// Pre-#468 every such lookup silently missed and clouds / sun
    /// textures rendered as disabled. Callers that already supply a
    /// fully-qualified path (the cell loader's `textures\landscape\…`
    /// path-building sites) go through unchanged.
    pub(crate) fn extract(&self, path: &str) -> Option<Vec<u8>> {
        let normalized = normalize_texture_path(path);
        // A material Constant's reserved path has no archive entry.
        if let Some(value) = constant_texture_value(&normalized) {
            return Some(constant_texture_dds(value));
        }
        // #3637 — last-listed archive wins, matching Bethesda's own load-
        // order precedence (a later `--textures-bsa` overrides an earlier
        // one). Checking from the end and returning on first hit means the
        // last-listed archive that actually carries the path answers.
        // #4658 — a present-but-corrupt entry is named, not silently missed.
        self.texture_archives
            .extract_first(normalized.as_ref())
            .or_else(|| self.extract_via_facegen_tool_path_fallback(&normalized))
    }

    /// M39 — whether this provider's registry uploads ask for floor reads:
    /// unless streaming is off, and never for a namespaced (Studio)
    /// provider, whose registry keys are not archive keys. Only a BA2 DX10
    /// record answers with less than the whole file, so `Auto` needs no
    /// per-path decision here.
    pub(crate) fn streams_floors(&self, mode: TextureStreamingMode) -> bool {
        mode.enabled() && self.registry_namespace.is_none() && self.archive_generation.is_some()
    }

    pub(crate) fn archive_generation(&self) -> Option<u64> {
        self.archive_generation
    }

    /// The one archive a streamed texture's floor and promotions are read from: the last-listed
    /// archive that carries it (#3637's precedence). #7144 — each read used to search the
    /// archives on its own and fall through on a failure, so a floor and a promotion that failed
    /// in different archives gave one resident texture mips from two files.
    fn streaming_source(&self, normalized: &str) -> Option<&Archive> {
        self.texture_archives.winner(normalized)
    }

    /// TXS-SRC-004 — whether the archive a streamed read of `path` comes from
    /// ([`Self::streaming_source`]) holds it as a BA2 DX10 record, for the
    /// registry's count of DX10 records resolved.
    pub(crate) fn streams_from_dx10_record(&self, path: &str) -> bool {
        let normalized = normalize_texture_path(path);
        self.streaming_source(normalized.as_ref())
            .is_some_and(|archive| archive.has_dx10_record(normalized.as_ref()))
    }

    /// M39 — [`Self::extract`] for a texture registry upload: with
    /// `floors`, the floor read the archive allows
    /// ([`Archive::extract_texture_floor_or_warn`]), from
    /// [`Self::streaming_source`] only. When that read fails the texture is
    /// read whole ([`Self::extract`]): every level from one file, so nothing
    /// is left for a promotion to fetch from another.
    pub(crate) fn extract_for_registry(&self, path: &str, floors: bool) -> Option<Vec<u8>> {
        if !floors {
            return self.extract(path);
        }
        let normalized = normalize_texture_path(path);
        self.streaming_source(normalized.as_ref())
            .and_then(|archive| archive.extract_texture_floor_or_warn(normalized.as_ref()))
            .or_else(|| self.extract(path))
    }

    /// M39 — a promotion's re-read of a registry texture from chain level
    /// `first` down ([`Archive::extract_texture_from_or_warn`]): a BA2 DX10
    /// record inflates only the chunks that reach `first`, anything else
    /// reads whole. Read from [`Self::streaming_source`] only, the archive
    /// the floor came from: a failure there leaves the floor (warned once;
    /// the streamer backs off, #7129) rather than taking a lower-precedence
    /// copy's levels (#7144). A path no archive lists (the FaceGen tool-path
    /// fallback) was uploaded whole, and reads whole.
    pub(crate) fn extract_texture_from(&self, path: &str, first: u32) -> Option<Vec<u8>> {
        let normalized = normalize_texture_path(path);
        match self.streaming_source(normalized.as_ref()) {
            Some(archive) => archive.extract_texture_from_or_warn(normalized.as_ref(), first),
            None => self.extract(path),
        }
    }

    /// Whether a texture exists, without extracting or decompressing it.
    pub(crate) fn has_texture(&self, path: &str) -> bool {
        let normalized = normalize_texture_path(path);
        constant_texture_value(&normalized).is_some()
            || self.texture_archives.contains(normalized.as_ref())
            || (is_facegen_tool_path(&normalized)
                && self
                    .texture_archives
                    .iter()
                    .any(|archive| archive.find_by_basename(&normalized).is_some()))
    }

    /// #3555 — see [`is_facegen_tool_path`]'s doc. Only tried once every
    /// archive's canonical-key lookup above has already missed, so it
    /// changes nothing for a texture that already resolves normally.
    fn extract_via_facegen_tool_path_fallback(&self, normalized: &str) -> Option<Vec<u8>> {
        if !is_facegen_tool_path(normalized) {
            return None;
        }
        // #3637 — same last-listed-wins precedence as the primary lookup
        // above.
        for archive in self.texture_archives.iter().rev() {
            if let Some(data) = archive
                .find_by_basename(normalized)
                .and_then(|key| archive.extract_or_warn(&key))
            {
                return Some(data);
            }
        }
        None
    }

    /// Extract a mesh (NIF) from mesh archives. Path is normalised
    /// via [`normalize_mesh_path`] so authored references that omit
    /// the `meshes\` root segment (every ARMO `MODL`, every RACE
    /// `MODL`, every NPC_ `MODL`, etc.) resolve against the BSA's
    /// fully-prefixed keys. Pre-normalisation only ARMO meshes for
    /// the small set of records authored *with* the prefix were
    /// loading — the rest landed at the "not in archives" log path
    /// and NPCs spawned unclothed.
    pub(crate) fn extract_mesh(&self, path: &str) -> Option<Vec<u8>> {
        let normalised = normalize_mesh_path(path);
        // #3637 — last-listed archive wins; see `extract`'s doc for why.
        self.mesh_archives.extract_first(normalised.as_ref())
    }

    /// The decoded size [`Self::extract_mesh`] returns for `path`, read from
    /// the archive index of the archive that extraction would use
    /// (last-listed wins) — so a caller can budget memory before paying for
    /// the read + inflate. `None` when no mesh archive has it.
    pub(crate) fn mesh_declared_size(&self, path: &str) -> Option<usize> {
        let normalised = normalize_mesh_path(path);
        self.mesh_archives.declared_size(normalised.as_ref())
    }

    /// The size a texture's archive index declares for `path`.
    pub(crate) fn texture_declared_size(&self, path: &str) -> Option<usize> {
        let normalized = normalize_texture_path(path);
        self.texture_archives.declared_size(normalized.as_ref())
    }

    /// Whether a mesh exists, without paying for extraction + decompression.
    ///
    /// The baked-LOD band selector (`cell_loader::lod_bands`) probes one
    /// `.btr` / `.bto` per candidate quad on every reconcile purely to decide
    /// which level to draw; going through [`Self::extract_mesh`] for that
    /// would inflate + discard a whole macro-mesh per probe.
    pub(crate) fn has_mesh(&self, path: &str) -> bool {
        let normalised = normalize_mesh_path(path);
        self.mesh_archives.contains(normalised.as_ref())
    }

    /// Whether a mesh exists at *exactly* this archive key — no `meshes\`
    /// rooting.
    ///
    /// #3735 — SpeedTree `.spt` binaries live outside the `meshes\` root
    /// (`trees\` is itself a top-level archive folder in Oblivion, FO3 and
    /// FNV), so [`normalize_mesh_path`]'s rooting — correct for every other
    /// mesh consumer — turns a correct `trees\<name>.spt` key into a
    /// guaranteed miss. The `.spt` route resolves its own archive key
    /// through `references::import::resolve_spt_model_path` and then needs a
    /// lookup that takes it literally. Archive-internal case and separator
    /// folding still happens inside `BsaArchive`.
    ///
    /// Deliberately additive: `normalize_mesh_path` is shared by every mesh
    /// consumer in the engine and stays untouched, so this cannot change any
    /// other lookup.
    pub(crate) fn has_mesh_exact(&self, path: &str) -> bool {
        self.mesh_archives.contains(path)
    }

    /// #5222 — every file name in every open mesh and texture archive,
    /// borrowed raw (the consumer normalises case/separator). Consumed once
    /// per streaming state by the Fallout-legacy authored-LOD-quad index
    /// (`cell_loader::legacy_lod_index`); never call this per frame. Uses
    /// [`Archive::all_paths`] (honest for both BSA and BA2), not the
    /// BA2-only [`Archive::list_files`].
    pub(crate) fn all_archive_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.mesh_archives
            .iter()
            .chain(self.texture_archives.iter())
            .flat_map(|archive| archive.all_paths())
    }

    /// [`Self::extract_mesh`]'s exact-key counterpart. See
    /// [`Self::has_mesh_exact`] for why the `.spt` route needs it.
    pub(crate) fn extract_mesh_exact(&self, path: &str) -> Option<Vec<u8>> {
        // #3637 — last-listed archive wins; see `extract`'s doc for why.
        self.mesh_archives.extract_first(path)
    }
}

/// A [`TextureProvider`]'s mesh archives, detached from it: [`TextureProvider::extract_mesh`] and
/// [`TextureProvider::has_mesh`] with the same path normalisation, for a job that must own them.
#[derive(Clone)]
pub(crate) struct MeshArchives(ArchiveSet);

impl MeshArchives {
    pub(crate) fn extract_mesh(&self, path: &str) -> Option<Vec<u8>> {
        self.0.extract_first(normalize_mesh_path(path).as_ref())
    }

    pub(crate) fn has_mesh(&self, path: &str) -> bool {
        self.0.contains(normalize_mesh_path(path).as_ref())
    }
}

impl MeshResolver for TextureProvider {
    fn resolve(&self, mesh_name: &str) -> Option<Vec<u8>> {
        self.extract_mesh(mesh_name)
    }
}

/// M44 Phase 3.5 — try to populate `FootstepConfig.default_sound`
/// from the `--sounds-bsa` archive(s) (if any were provided). Decodes the
/// canonical FNV dirt-walk left-foot WAV — every kf-era humanoid
/// hits this on every other step. Future Phase 3.5b replaces the
/// single-sound fallback with FOOT-record-driven per-material lookup.
///
/// #3776 — takes the already-built [`SoundArchiveProvider`]
/// rather than re-parsing `args` itself. `--sounds-bsa` is repeatable
/// and last-listed wins (#3917 — list override/mod archives after the
/// vanilla one), but this function used to stop at the *first* `--sounds-bsa`
/// occurrence, so a user who followed that documented ordering got a
/// footstep sound that silently never loaded whenever the canonical path
/// lived only in a later archive. Sharing the provider fixes that by
/// construction: it already searches every opened archive in order.
///
/// Silently skips when:
///   - No `--sounds-bsa` archive opened successfully (flag absent, or
///     every occurrence failed to open — already logged by
///     [`build_sound_archive_provider`]).
///   - No [`FOOTSTEP_CANDIDATES`] key is present in any opened archive.
///   - The shared sound failure report records a decode error.
///
/// Each failure logs at WARN; engine boot continues regardless.
pub(crate) fn try_load_default_footstep(
    world: &mut byroredux_core::ecs::World,
    sounds: &SoundArchiveProvider,
) {
    if sounds.is_empty() {
        // #3788 — a boot-time, once-only log distinguishing "no --sounds-bsa
        // was supplied at all" from the CANONICAL-not-found warn below, so a
        // silent footstep audio isn't indistinguishable from "not
        // implemented" when auditing a launch that omitted the flag.
        log::info!("M44 Phase 3.5: no --sounds-bsa archive supplied — footstep sound skipped");
        return;
    }
    // Vanilla dirt-walk footsteps ship with left/right alternation; pick
    // one entry per game as the default until FOOT records land.
    let Some((candidate, bytes)) = first_default_sound_hit(sounds, FOOTSTEP_CANDIDATES) else {
        log::warn!("M44 Phase 3.5: no --sounds-bsa archive carries any default footstep candidate");
        return;
    };
    let chosen = format!("{} ({})", candidate.key, candidate.games.join("/"));
    let Some(sound) = world
        .resource::<SoundFailures>()
        .decode(candidate.key, bytes)
    else {
        return;
    };
    let mut config = world.resource_mut::<crate::components::FootstepConfig>();
    config.default_sound = Some(std::sync::Arc::new(sound));
    log::info!("M44 Phase 3.5: footstep sound loaded from --sounds-bsa ('{chosen}')");
}

/// One boot-time default-sound candidate: an archive key plus the vanilla
/// games whose sound archive was verified — by exact key, against the real
/// file listing — to carry it.
///
/// #3913 — the pre-fix splash list documented itself as covering "the
/// Skyrim and Fallout naming variants" while none of its three keys existed
/// in any Fallout archive (each was one path segment off: FNV nests the
/// medium splash under `splash_m\`, FO3 under `medium\`, and Skyrim's
/// footstep folders are `l\`/`r\` where Fallout's are `left\`/`right\`).
/// A source-only test cannot catch a mistyped archive key, so every row
/// here carries its game tag and
/// `default_sound_candidates_hit_their_tagged_game_archive` (`#[ignore]`,
/// needs game data) re-asserts each row against the archive on disk.
/// Verified 2026-09-06 against `Fallout - Sound.bsa` (FNV 6,465 entries /
/// FO3 2,709), `Skyrim - Sounds.bsa` (6,198) and `Oblivion - Sounds.bsa`
/// (1,533), and `Fallout4 - Sounds.ba2` (6,922 `.xwm`; its rows are #7414's).
pub(crate) struct DefaultSoundCandidate {
    /// Sound-candidate game tags whose vanilla sound archive carries
    /// `key` (for example, `skyrimse`; the matching debug profile is
    /// named `skyrim_se`).
    pub(crate) games: &'static [&'static str],
    /// Archive-relative key, exactly as [`SoundArchiveProvider::extract`]
    /// expects it.
    pub(crate) key: &'static str,
}

/// Default footstep one-shot per game — see [`DefaultSoundCandidate`].
pub(crate) const FOOTSTEP_CANDIDATES: &[DefaultSoundCandidate] = &[
    DefaultSoundCandidate {
        games: &["fnv", "fo3"],
        key: r"sound\fx\fst\dirt\walk\left\fst_dirt_walk_01.wav",
    },
    DefaultSoundCandidate {
        games: &["skyrimse"],
        key: r"sound\fx\fst\dirt\walk\l\fst_dirt_walk_01.wav",
    },
    // Oblivion calls dirt "earth" and has no walk/sneak split at this
    // level (sneak variants live one folder down, `earth\sneak\`).
    DefaultSoundCandidate {
        games: &["oblivion"],
        key: r"sound\fx\fst\earth\fst_earth_01.wav",
    },
    // Fallout 4 ships its effects as xWMA (#7414); the dirt walk keeps the `l\` / `r\` alternation.
    DefaultSoundCandidate {
        games: &["fo4"],
        key: r"sound\fx\fst\player\dirt\walk\l\fst_dirt_walk_player_03.xwm",
    },
];

/// Default medium water-splash one-shot per game — see
/// [`DefaultSoundCandidate`]. Siblings not used here: FNV's `splash_l\` /
/// `splash_h\` and `human\npc_human_splash_0{1,2,3}.wav`; FO3's `light\` /
/// `heavy\`; Skyrim's `phy_water_{l,h}_0N.wav`.
pub(crate) const WATER_SPLASH_CANDIDATES: &[DefaultSoundCandidate] = &[
    DefaultSoundCandidate {
        games: &["fnv"],
        key: r"sound\fx\phy\water\splash_m\phy_water_m_01.wav",
    },
    DefaultSoundCandidate {
        games: &["fo3"],
        key: r"sound\fx\phy\water\medium\phy_water_m_01.wav",
    },
    DefaultSoundCandidate {
        games: &["skyrimse"],
        key: r"sound\fx\phy\water\phy_water_m_01.wav",
    },
    DefaultSoundCandidate {
        games: &["oblivion"],
        key: r"sound\fx\phy\genericcollisions\water\medium\phy_water_m_01.wav",
    },
    DefaultSoundCandidate {
        games: &["fo4"],
        key: r"sound\fx\phy\generic\phy_generic_water_medium_01.xwm",
    },
];

/// First candidate (in table order) that extracts from any opened
/// `--sounds-bsa` archive, plus its bytes.
fn first_default_sound_hit(
    sounds: &SoundArchiveProvider,
    candidates: &'static [DefaultSoundCandidate],
) -> Option<(&'static DefaultSoundCandidate, Vec<u8>)> {
    candidates.iter().find_map(|candidate| {
        sounds
            .extract(candidate.key)
            .map(|bytes| (candidate, bytes))
    })
}

/// M44 water acoustics — load a physical splash one-shot from the
/// `--sounds-bsa` archive(s) (if any were provided). The candidate keys in
/// [`WATER_SPLASH_CANDIDATES`] are verified per game (#3913); the first
/// CANDIDATE whose path resolves wins, archives resolved by the shared
/// provider's last-listed-wins order (#3917), and missing audio remains
/// a silent no-op.
///
/// #3776 — same fix and rationale as [`try_load_default_footstep`]: takes
/// the shared, already-multi-archive [`SoundArchiveProvider`]
/// instead of stopping at the first `--sounds-bsa` occurrence itself.
pub(crate) fn try_load_default_water_splash(
    world: &mut byroredux_core::ecs::World,
    sounds: &SoundArchiveProvider,
) {
    if sounds.is_empty() {
        // #3788 — same rationale as try_load_default_footstep's info log.
        log::info!("water acoustics: no --sounds-bsa archive supplied — splash sound skipped");
        return;
    }
    let Some((candidate, bytes)) = first_default_sound_hit(sounds, WATER_SPLASH_CANDIDATES) else {
        log::warn!("water acoustics: no splash candidate found in any --sounds-bsa archive");
        return;
    };
    let chosen = format!("{} ({})", candidate.key, candidate.games.join("/"));
    let Some(sound) = world
        .resource::<SoundFailures>()
        .decode(candidate.key, bytes)
    else {
        return;
    };
    world
        .resource_mut::<crate::components::WaterAudioConfig>()
        .splash_sound = Some(std::sync::Arc::new(sound));
    log::info!("water acoustics: loaded '{chosen}' from --sounds-bsa");
}

/// #1776 — the aggregate "requested but zero opened" check, pulled out pure so
/// the guard is unit-testable. Returns one error line per archive kind that was
/// requested on the CLI yet resolved to zero opened archives — the wrong-CWD /
/// mistyped-path trap (bare `--bsa` names resolve against the current
/// directory, not the `--esm` folder). A kind that wasn't requested at all (a
/// loose-NIF run with no `--bsa`) is never flagged.
fn missing_archive_errors(
    mesh_requested: bool,
    mesh_empty: bool,
    textures_requested: bool,
    textures_empty: bool,
) -> Vec<&'static str> {
    let mut errs = Vec::new();
    if mesh_requested && mesh_empty {
        errs.push(
            "--bsa was specified but 0 mesh archives opened — check the path / CWD \
             (bare names resolve against the current directory, not the --esm folder). \
             The scene will load near-empty.",
        );
    }
    if textures_requested && textures_empty {
        errs.push(
            "--textures-bsa was specified but 0 texture archives opened — check the \
             path / CWD. Surfaces will render with placeholder textures.",
        );
    }
    errs
}

/// Build a TextureProvider from CLI arguments.
pub(crate) fn build_texture_provider(args: &[String]) -> TextureProvider {
    let provider = open_texture_provider(args);
    // An open can discover a replacement. Reopen against the updated archive cache.
    // If the generation moves again, use full textures until a stable provider is built.
    if provider.archive_generation().is_none() {
        return open_texture_provider(args);
    }
    provider
}

fn open_texture_provider(args: &[String]) -> TextureProvider {
    let mut provider = TextureProvider::new();
    let mut mesh_requested = false;
    let mut textures_requested = false;
    // #2584 — one already-opened-paths set per pool, reused across every
    // `--bsa` / `--textures-bsa` occurrence in this run, so a sibling
    // auto-loaded from an earlier archive is recognised if the user also
    // lists it explicitly later.
    let mut mesh_opened: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut textures_opened: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "--textures-bsa" => {
                if let Some(path) = args.get(i + 1) {
                    textures_requested = true;
                    open_with_numeric_siblings(
                        path,
                        "textures",
                        &mut provider.texture_archives,
                        &mut textures_opened,
                    );
                    i += 2;
                    continue;
                }
            }
            "--bsa" => {
                if let Some(path) = args.get(i + 1) {
                    mesh_requested = true;
                    open_with_numeric_siblings(
                        path,
                        "mesh",
                        &mut provider.mesh_archives,
                        &mut mesh_opened,
                    );
                    i += 2;
                    continue;
                }
            }
            _ => {}
        }
        i += 1;
    }
    // #6200 — mod/user assets win: the `Data` directory's loose files go on
    // top of every archive in both pools, then each mod root's in root order
    // (LMC-AST-010), so a later root wins a path.
    for loose in open_loose_tiers(args) {
        for (kind, pool) in [
            ("loose texture", &mut provider.texture_archives),
            ("loose mesh", &mut provider.mesh_archives),
        ] {
            log_opened_archive(kind, loose.path(), &loose, pool, false);
            pool.push(loose.clone());
        }
    }
    // #1776 — `open_with_numeric_siblings` already warns per failed archive, but
    // a run that requested archives yet opened NONE loads near-empty and prints
    // a spurious bench FPS (~36 entities / ~1792 FPS) that reads as real data.
    // Escalate the aggregate "0 opened despite a request" to a loud error so a
    // misconfigured (wrong-CWD / mistyped) invocation is self-evident in the log.
    for err in missing_archive_errors(
        mesh_requested,
        provider.mesh_archives.is_empty(),
        textures_requested,
        provider.texture_archives.is_empty(),
    ) {
        log::error!("{err}");
    }
    provider.archive_generation = provider.archive_generation
        .filter(|&generation| generation == super::archive_replacements());
    provider
}

/// Resolve a texture path to a texture handle, with BSA/BA2 lookup and caching.
///
/// Derive the Bethesda load-time normal-map sibling of a diffuse texture
/// path: `<base_stem>_n.dds`. Oblivion (and FO3/FNV) ship tangent-space
/// normal maps via this filename convention rather than an explicit NIF
/// texture slot, so a `NiTexturingProperty` mesh with a base texture but
/// no normal/bump slot still has a normal map on disk under this name
/// (#1303 / OBL-D4-NEW-01).
///
/// The extension is preserved (`.dds` → `_n.dds`, `.DDS` → `_n.DDS`) and
/// the suffix inserted before it. Callers apply this only when the mesh
/// left `normal_map` empty; the candidate is then resolved like any other
/// texture, so a non-existent sibling fails soft (resolves to the
/// fallback handle and is skipped) — modern meshes that already carry an
/// explicit normal slot never reach this path.
pub(crate) fn derive_normal_map_path(diffuse: &str) -> String {
    match diffuse.rfind('.') {
        Some(dot) => format!("{}_n{}", &diffuse[..dot], &diffuse[dot..]),
        None => format!("{diffuse}_n.dds"),
    }
}

/// The `<base>_n.dds` sibling of `diffuse`, but only when it is actually
/// present in the loaded texture archives (#3551).
///
/// The derive used to fire on every game. FO4 and Skyrim author normals
/// explicitly (BGSM, `BSLightingShaderProperty`) and have no `_n.dds`
/// load-time convention at all, so an empty normal slot there is a mesh that
/// genuinely has no normal map — every fabricated path was an archive lookup
/// that could only miss, plus a phantom `src=derived-normal` row in
/// `tex.missing` that drowned the real misses (measured: 13/16 of FO4's,
/// 8/10 of Skyrim's).
///
/// This gates on presence rather than on [`GameKind`], which is both cheaper
/// and does not need a per-game answer — the convention's exact reach across
/// FNV was the open question a game gate would have had to settle. A mesh on
/// any title that really does ship the sibling still gets it.
///
/// Canonicalises with [`canonical_texture_key`] — the SAME key
/// `resolve_texture_view_with_clamp` derives before its own lookup. Probing
/// the raw path instead would reintroduce the #3334 key drift here as a
/// silently dropped normal map: an authored `Data\Textures\…` diffuse
/// normalises to `textures\data\textures\…`, which is present in no
/// archive, so a present sibling would test absent.
pub(crate) fn derive_present_normal_map_path(
    provider: &TextureProvider,
    diffuse: &str,
) -> Option<String> {
    derive_present_normal_map_path_with(diffuse, |key| provider.has_texture(key))
}

/// The decision behind [`derive_present_normal_map_path`], with the archive
/// answer passed in (#3551 / #3334, #6686). The probe is handed the same
/// canonical key `resolve_texture_view_with_clamp` derives before its own
/// lookup: probing the raw path would reintroduce the #3334 key drift here as
/// a silently dropped normal map, because an authored `Data\Textures\…`
/// diffuse normalises to `textures\data\textures\…`, present in no archive.
pub(crate) fn derive_present_normal_map_path_with(
    diffuse: &str,
    present: impl FnOnce(&str) -> bool,
) -> Option<String> {
    let derived = derive_normal_map_path(diffuse);
    present(&canonical_texture_key(&derived)).then_some(derived)
}

/// Uses Gamebryo's default `WRAP_S_WRAP_T` clamp mode (`3` per
/// nif.xml's `TexClampMode`). Call [`resolve_texture_with_clamp`] when
/// the source material's `texture_clamp_mode` is non-default — decals
/// / scope reticles / skybox seams need `0 = CLAMP_S_CLAMP_T` to
/// avoid edge bleed. See #610.
pub(crate) fn resolve_texture(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    tex_path: Option<&str>,
) -> u32 {
    // 3 = WRAP_S_WRAP_T per nif.xml — the legacy REPEAT default.
    resolve_texture_with_clamp(ctx, tex_provider, tex_path, 3)
}

/// `resolve_texture` for data textures — normal, noise, and flow maps whose
/// texels are vectors, not colours. Uploads with a linear (UNORM) format so
/// the GPU does not apply the sRGB decode curve: a flat tangent-space normal
/// texel of 125/255 must read back as ≈0.49, not ≈0.21. Material normal slots
/// already take this path through the per-role color-space table; this is the
/// entry point for callers that resolve a single data texture directly.
pub(crate) fn resolve_linear_texture(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    tex_path: Option<&str>,
) -> u32 {
    resolve_linear_texture_with_clamp(ctx, tex_provider, tex_path, 3)
}

/// #4912 — `resolve_texture_with_clamp`'s data-texture twin: vector texels
/// uploaded linear AND sampled with the authored clamp. The texture-only
/// LOD families (`.btr` distant terrain's per-quad `_n` maps) author
/// `0 = CLAMP_S_CLAMP_T`; resolving them at the WRAP default bleeds the
/// opposite edge in at quad borders, 2^mip texels wide, in the normals.
pub(crate) fn resolve_linear_texture_with_clamp(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    tex_path: Option<&str>,
    clamp_mode: u8,
) -> u32 {
    resolve_texture_with_clamp_and_color_space(
        ctx,
        tex_provider,
        tex_path,
        clamp_mode,
        TextureColorSpace::Linear,
    )
}

/// `resolve_texture`'s clamp-aware variant (#610 / D4-NEW-02). Routes
/// through the registry's per-`(path, clamp_mode)` cache so the same
/// DDS path requested with two different `TexClampMode` values gets
/// two distinct bindless entries with the right `VkSamplerAddressMode`
/// pair attached. `clamp_mode` values outside `0..=3` are clamped to
/// `3` (REPEAT) by the registry — defensive default for upstream
/// parser garbage.
pub(crate) fn resolve_texture_with_clamp(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    tex_path: Option<&str>,
    clamp_mode: u8,
) -> u32 {
    resolve_texture_with_clamp_and_color_space(
        ctx,
        tex_provider,
        tex_path,
        clamp_mode,
        TextureColorSpace::Srgb,
    )
}

fn resolve_texture_with_clamp_and_color_space(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    tex_path: Option<&str>,
    clamp_mode: u8,
    color_space: TextureColorSpace,
) -> u32 {
    resolve_texture_view_with_clamp(ctx, tex_provider, tex_path, clamp_mode, false, color_space)
}

fn resolve_environment_texture_with_clamp(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    tex_path: Option<&str>,
    clamp_mode: u8,
) -> u32 {
    resolve_texture_view_with_clamp(
        ctx,
        tex_provider,
        tex_path,
        clamp_mode,
        true,
        TextureColorSpace::Srgb,
    )
}

fn resolve_texture_view_with_clamp(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    tex_path: Option<&str>,
    clamp_mode: u8,
    cubemap: bool,
    color_space: TextureColorSpace,
) -> u32 {
    // F2 (2026-05-26 sweep) — "no path authored" is semantically
    // different from "path authored but lookup failed." The former is
    // a Bethesda artist deliberately shipping a surface that the
    // material's emissive / alpha / vertex-color terms colour
    // directly (alpha-blend overlays on the vigor-tester glass cover,
    // emissive light halos in saloon interiors, vertex-color clutter).
    // Route those to the white 1×1 neutral fallback so the shader's
    // multiply yields the authored look instead of magenta checker.
    // The magenta checker stays exclusive to "this path existed but
    // the file wasn't in the archive," which is the diagnostic we
    // want to keep visible.
    let Some(tex_path) = tex_path else {
        return if cubemap {
            0
        } else {
            ctx.texture_registry.neutral_fallback()
        };
    };
    // Canonicalise the path BEFORE it is used as either a cache key or an
    // archive key, so the two agree by construction.
    //
    // 1. `strip_build_prefix` drops an embedded build-server root
    //    (`skyrimhd\build\pc\data\…`). Without it Skyrim AE's HD-bundle
    //    juniper / reach branches / driftwood / mountain clutter all render
    //    as magenta placeholders.
    // 2. `normalize_texture_path` drops a *leading* `data\` (which
    //    `strip_build_prefix` deliberately does not — it requires a
    //    separator BEFORE `data`) and prepends the `textures\` root.
    //
    // Step 2 is the #3334 half. `TextureProvider::extract` below already
    // normalises internally, so extraction always succeeded; only the key
    // was wrong-shaped. Every FNV `WATR.NNAM` authors
    // `Data\Textures\Water\…`, which the registry's own `normalize_path`
    // then turned into `textures/data/textures/water/…` — a second bindless
    // slot and a second GPU upload for a DDS the REFR walk had already
    // loaded under its canonical key, and a cache the WATR resolve could
    // never hit. Same key-drift shape as #3038 / #3412, one layer down.
    let canonical = canonical_texture_key(tex_path);
    let tex_path: &str = &canonical;
    let registry_key = tex_provider.registry_key(tex_path);
    // `acquire_by_path` (not `get_by_path`) — bumps the refcount on a
    // cache hit so each resolve pairs with one drop_texture on cell
    // unload. `load_dds` on the miss path bumps from 0→1 on fresh
    // uploads; both routes produce exactly one outstanding ref per
    // caller. See #524.
    let cached = if cubemap {
        ctx.texture_registry
            .acquire_cubemap_by_path_with_clamp(&registry_key, clamp_mode)
    } else {
        ctx.texture_registry
            .acquire_by_path_with_clamp_and_color_space(&registry_key, clamp_mode, color_space)
    };
    if let Some(cached) = cached {
        return cached;
    }
    // M39 — unless streaming is off, a 2D texture's first read is its floor
    // (docs/engine/texture-streaming.md §4).
    let streaming = tex_provider.streams_floors(ctx.texture_registry.streaming());
    let floors = !cubemap && streaming;
    if let Some(dds_bytes) = tex_provider.extract_for_resolve(tex_path, floors) {
        // #881 / CELL-PERF-03 — enqueue rather than upload
        // synchronously. The bindless slot is reserved eagerly with
        // the descriptor pointing at the fallback so this REFR's
        // material can attach the returned handle immediately; the
        // real GPU upload + descriptor write happens in the batched
        // `flush_pending_uploads` call at the end of the cell load
        // (`load_references`). Pre-fix every fresh DDS paid its own
        // `with_one_time_commands` (submit + fence-wait) — ~50 ms
        // per ~100-DDS edge crossing.
        let queued = if cubemap {
            ctx.texture_registry.enqueue_cubemap_dds_with_clamp(
                &ctx.device,
                &registry_key,
                dds_bytes,
                clamp_mode,
            )
        } else {
            ctx.texture_registry.enqueue_dds_from_generation(
                &ctx.device,
                &registry_key,
                dds_bytes,
                clamp_mode,
                color_space,
                tex_provider.archive_generation().unwrap_or(byroredux_renderer::TextureRegistry::UNSTABLE_SOURCE_GENERATION),
            )
        };
        match queued {
            Ok(h) => {
                // TXS-SRC-004 — cubemaps count as resolved records too.
                if streaming && tex_provider.streams_from_dx10_record(tex_path) {
                    ctx.texture_registry.mark_queued_dx10_record(h);
                }
                log::debug!(
                    "Queued DDS {}texture: '{}' (clamp_mode {}, handle {h})",
                    if cubemap { "cube " } else { "" },
                    tex_path,
                    clamp_mode,
                );
                bound_upload_queue(ctx);
                return h;
            }
            Err(e) => {
                log::warn!("Failed to enqueue DDS '{}': {}", tex_path, e);
            }
        }
    } else {
        log::debug!("Texture not found in archive: '{}'", tex_path);
    }
    if cubemap {
        0
    } else {
        ctx.texture_registry.fallback()
    }
}

/// Resolve every non-base texture role with the material's authored sampler
/// addressing mode, then re-attach the already-resolved base handle.
///
/// A NIF material owns one `TexClampMode` for its texture set. Keeping this
/// walk here prevents the cell and loose-NIF spawn paths from drifting, and
/// guarantees that normal/detail/gloss/height/mask textures use the same
/// addressing profile as their base colour. Missing secondary roles stay at
/// handle 0; an authored-but-missing secondary texture also collapses to 0 so
/// the shader treats that optional contribution as absent instead of sampling
/// the diagnostic magenta fallback.
///
/// A role no shader samples under `gates` is not resolved at all
/// (MRS-TEX-001; see `map_secondary_texture_handles`).
pub(crate) fn resolve_material_texture_handles_with_clamp(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    textures: &MaterialTextureSet<Option<String>>,
    base_handle: u32,
    clamp_mode: u8,
    gates: RoleGates,
) -> MaterialTextureSet<u32> {
    let fallback = ctx.texture_registry.fallback();
    map_secondary_texture_handles(textures, base_handle, gates, |path, cubemap, color_space| {
        let handle = if cubemap {
            resolve_environment_texture_with_clamp(ctx, tex_provider, Some(path), clamp_mode)
        } else {
            resolve_texture_with_clamp_and_color_space(
                ctx,
                tex_provider,
                Some(path),
                clamp_mode,
                color_space,
            )
        };
        if handle == fallback {
            0
        } else {
            handle
        }
    })
}

/// REN-6-2026-09-20-02 (#4529) — the single producer of the
/// [`crate::components::MaterialTextureHandles`] component: resolve every
/// secondary role with the material's authored clamp mode, then derive the
/// channel-presence flags from the handles actually acquired. Both static
/// spawn paths construct through here, by way of their shared step
/// (`scene/mesh_entity.rs`), so a new presence lane lands on NIF-loaded and
/// REFR-overlaid meshes together — the divergence this closes was the audit's
/// finding.
///
/// The clamp mode, the parallax values and the [`RoleGates`] deciding which
/// roles a shader samples (MRS-TEX-001) all come from the canonical `material`.
pub(crate) fn build_material_texture_handles(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    textures: &MaterialTextureSet<Option<String>>,
    base_handle: u32,
    material: &byroredux_core::ecs::components::material::Material,
) -> crate::components::MaterialTextureHandles {
    let texture_handles = resolve_material_texture_handles_with_clamp(
        ctx,
        tex_provider,
        textures,
        base_handle,
        material.texture_clamp_mode,
        RoleGates::of(Some(material), material.is_water_shader, false),
    );
    let normal_has_alpha = texture_handles.normal != 0
        && ctx.texture_registry.handle_has_alpha(texture_handles.normal);
    // #4423 — the tint multiply may only fire on an alpha-bearing tint
    // texture; see `MaterialTextureHandles::tint_has_alpha`.
    let tint_has_alpha = texture_handles.tint != 0
        && ctx.texture_registry.handle_has_alpha(texture_handles.tint);
    crate::components::MaterialTextureHandles {
        textures: texture_handles,
        normal_has_alpha,
        tint_has_alpha,
        parallax_height_scale: material.parallax_height_scale,
        parallax_max_passes: material.parallax_max_passes,
    }
}

fn map_secondary_texture_handles(
    textures: &MaterialTextureSet<Option<String>>,
    base_handle: u32,
    gates: RoleGates,
    mut resolve: impl FnMut(&str, bool, TextureColorSpace) -> u32,
) -> MaterialTextureSet<u32> {
    let srgb = TextureColorSpace::Srgb;
    let linear = TextureColorSpace::Linear;
    let environment = textures
        .environment
        .as_deref()
        .map(|path| resolve(path, true, srgb))
        .unwrap_or(0);
    let mut slot = |path: &Option<String>, color_space| {
        path.as_deref()
            .map(|path| resolve(path, false, color_space))
            .unwrap_or(0)
    };
    // MRS-TEX-001 — a role no shader samples is never handed to `resolve`.
    // The rule is `role_is_sampled`'s, the table behind the owner-12 telemetry
    // (`memory_report/dead_textures.rs`), so what the report calls dead and
    // what a spawn does not upload cannot drift apart. Only the four roles
    // below are gated: `environment` and `emissive` read values a later write
    // can change (an enchantment glow, an animated colour), so they stay
    // resolved and the report counts them.
    let mut live = |role: &str, path: &Option<String>, color_space| {
        if role_is_sampled(role, gates) {
            slot(path, color_space)
        } else {
            0
        }
    };
    let lighting = live("lighting", &textures.lighting, linear);
    let flow = live("flow", &textures.flow, linear);
    let wrinkle = live("wrinkle", &textures.wrinkle, linear);
    let greyscale_lut = live("greyscale_lut", &textures.greyscale_lut, srgb);

    MaterialTextureSet {
        base_color: base_handle,
        normal: slot(&textures.normal, linear),
        emissive: slot(&textures.emissive, srgb),
        // #4422 — the detail combine divides by the producer-declared
        // neutral in ENCODED space, so the view must be raw UNORM (no
        // sRGB linearisation at sample time). The old Srgb binding made
        // the shader's neutral point a linear 0.5 (encoded ≈188/255) and
        // darkened every FaceTint head to ≈11% albedo.
        detail: slot(&textures.detail, linear),
        smooth_spec: slot(&textures.smooth_spec, linear),
        dark: slot(&textures.dark, srgb),
        height: slot(&textures.height, linear),
        environment,
        environment_mask: slot(&textures.environment_mask, linear),
        tint: slot(&textures.tint, srgb),
        inner_layer: slot(&textures.inner_layer, srgb),
        specular: slot(&textures.specular, linear),
        lighting_mask: slot(&textures.lighting_mask, linear),
        back_lighting: slot(&textures.back_lighting, srgb),
        lighting,
        flow,
        wrinkle,
        greyscale_lut,
        reflectance: slot(&textures.reflectance, linear),
        emittance_gradient: slot(&textures.emittance_gradient, srgb),
        glass_roughness_scratch: slot(&textures.glass_roughness_scratch, linear),
        glass_dirt_overlay: slot(&textures.glass_dirt_overlay, srgb),
        // SMM-SRC-003 — sampled in the file's own colour space.
        opacity: slot(&textures.opacity, TextureColorSpace::AsAuthored),
        roughness: slot(&textures.roughness, TextureColorSpace::AsAuthored),
        metalness: slot(&textures.metalness, TextureColorSpace::AsAuthored),
        occlusion: slot(&textures.occlusion, TextureColorSpace::AsAuthored),
        decals: std::array::from_fn(|i| slot(&textures.decals[i], srgb)),
    }
}

/// #4426 — the per-role texture profile a flipbook frame must resolve
/// under: `(colour space, is the base role)`. This is the single-role
/// entry into `map_secondary_texture_handles`' decision table, kept beside
/// it so the two cannot drift — the lockstep test below drives both from
/// the same role list.
///
/// `is_base` carries the missing-texture rule: the base keeps the magenta
/// checker diagnostic on a miss (the static base path's rule), while every
/// secondary role collapses an authored-but-missing texture to `0` so the
/// shader treats that contribution as absent.
pub(crate) fn flip_role_texture_profile(
    role: byroredux_core::ecs::components::FlipTextureRole,
) -> (TextureColorSpace, bool) {
    use byroredux_core::ecs::components::FlipTextureRole;
    match role {
        FlipTextureRole::BaseColor => (TextureColorSpace::Srgb, true),
        FlipTextureRole::Dark | FlipTextureRole::Emissive | FlipTextureRole::Decal(_) => {
            (TextureColorSpace::Srgb, false)
        }
        // Data textures — the latent half of the audit: a mod-authored
        // Normal/Height/SmoothSpec flipbook uploaded through the sRGB
        // curve would decode a flat 125/255 normal texel to ≈0.21.
        FlipTextureRole::Detail | FlipTextureRole::SmoothSpec | FlipTextureRole::Normal
        | FlipTextureRole::Height => (TextureColorSpace::Linear, false),
    }
}

/// #4426 — resolve one flipbook frame under the same per-role rules the
/// static spawn path applies to the slot this flip replaces: the material's
/// authored `clamp_mode` (not the fixed REPEAT the old
/// `resolve_texture` call hardcoded — the vanilla Oblivion gates author
/// CLAMP and their portal surfaces bled opposite-edge texels along the UV
/// border, exactly what #610's clamp plumbling exists to prevent), the
/// role's colour space, and the missing-role fallback rule. No flip role
/// is an environment cubemap.
pub(crate) fn resolve_flip_texture_for_role(
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    path: &str,
    role: byroredux_core::ecs::components::FlipTextureRole,
    clamp_mode: u8,
) -> u32 {
    let (color_space, is_base) = flip_role_texture_profile(role);
    let handle = resolve_texture_with_clamp_and_color_space(
        ctx,
        tex_provider,
        Some(path),
        clamp_mode,
        color_space,
    );
    if is_base {
        handle
    } else {
        let fallback = ctx.texture_registry.fallback();
        if handle == fallback { 0 } else { handle }
    }
}

/// The archive path of a texture a script names (`SwapTexture`'s `interface\endgame\endscrn_PF05`): under
/// `textures\`, with the `.dds` the archive stores.
pub(crate) fn script_texture_path(name: &str) -> String {
    let mut path = name.trim().replace('/', "\\");
    if !path.to_ascii_lowercase().starts_with("textures\\") {
        path = format!("textures\\{path}");
    }
    if !path.to_ascii_lowercase().ends_with(".dds") {
        path.push_str(".dds");
    }
    path
}

/// Give back a `resolve_texture` ref that ended up attached to nothing - an
/// emitter's greyscale LUT, resolved up front, when the emitter turns out to
/// spawn no entity that carries it (#6109). `None`, `0` and the fallback are
/// never refcounted per holder, so they are not released.
pub(crate) fn release_unattached_texture(ctx: &mut VulkanContext, handle: Option<u32>) {
    let fallback = ctx.texture_registry.fallback();
    if let Some(handle) = displaced_texture(handle, fallback) {
        ctx.texture_registry.drop_texture(&ctx.device, handle);
    }
}

/// The texture ref a mesh gives up when its `TextureHandle` is overwritten: the
/// previous handle, unless it was none, the null handle `0` or the fallback
/// checkerboard - the ones unload never releases either (#6110).
fn displaced_texture(previous: Option<u32>, fallback: u32) -> Option<u32> {
    previous.filter(|&handle| handle != 0 && handle != fallback)
}

/// Record a runtime base-colour swap on a mesh's provenance oracle: `mat.dump` and
/// `tex.*` would otherwise keep reporting the pre-swap path under the NIF slot's
/// `nif-texture-set` label (#6305).
fn mark_base_color_swapped(info: &mut crate::components::MaterialTextureDebugInfo, path: &str) {
    info.paths.base_color = Some(path.to_owned());
    info.sources.base_color = crate::components::MaterialTextureSource::RuntimeOverride;
}

/// Give every mesh under `swap.target` whose material texture is named `swap.slot` the texture
/// `swap.texture`. Returns how many meshes changed.
pub(crate) fn apply_texture_swap(
    world: &byroredux_core::ecs::World,
    ctx: &mut VulkanContext,
    tex_provider: &TextureProvider,
    swap: &byroredux_scripting::obscript_more::TextureSwap,
) -> usize {
    use byroredux_core::ecs::components::{Material, TextureHandle};
    let slot = swap.slot.to_ascii_lowercase();
    let meshes: Vec<_> = crate::npc_spawn::loot_appearance::mesh_entities_under(world, swap.target)
        .into_iter()
        .filter(|&mesh| {
            world
                .get::<Material>(mesh)
                .and_then(|material| material.texture_path.as_ref().map(|path| path.to_ascii_lowercase().contains(&slot)))
                .unwrap_or(false)
        })
        .collect();
    if meshes.is_empty() {
        return 0;
    }
    let path = script_texture_path(&swap.texture);
    let fallback = ctx.texture_registry.fallback();
    for &mesh in &meshes {
        // #6110 — one `resolve_texture` takes one ref and unload releases one
        // per `TextureHandle` holder, so each matched mesh acquires its own;
        // sharing one ref across M meshes released M-1 refs it never took
        // (freeing a texture other meshes still bind, or underflowing).
        // #6305 — and with the mesh's own authored clamp mode, as the spawn
        // path does: a CLAMP slide or decal must not sample as REPEAT.
        let clamp_mode = world
            .get::<Material>(mesh)
            .map_or(3, |material| material.texture_clamp_mode);
        let handle = resolve_texture_with_clamp(ctx, tex_provider, Some(&path), clamp_mode);
        let previous = world.get::<TextureHandle>(mesh).map(|held| held.0);
        if let Some(mut handles) = world.query_mut::<TextureHandle>() {
            handles.insert(mesh, TextureHandle(handle));
        }
        // ... and the displaced original's ref (taken at spawn) goes back, or
        // each swap leaked it.
        if let Some(displaced) = displaced_texture(previous, fallback) {
            ctx.texture_registry.drop_texture(&ctx.device, displaced);
        }
        if let Some(mut materials) = world.query_mut::<Material>()
            && let Some(material) = materials.get_mut(mesh) {
                material.texture_path = Some(path.clone());
            }
        if let Some(mut infos) = world.query_mut::<crate::components::MaterialTextureDebugInfo>()
            && let Some(info) = infos.get_mut(mesh) {
                mark_base_color_swapped(info, &path);
            }
    }
    meshes.len()
}

/// Upload every queued DDS now: one batched submit and fence wait per
/// sub-batch of at most `MAX_UPLOAD_BATCH_BYTES` (#4197). `label` names the
/// caller in the log line. A no-op when nothing is queued. The one place the
/// engine calls `flush_pending_uploads`, so its contract changes in one site.
pub(crate) fn flush_queued_texture_uploads(ctx: &mut VulkanContext, label: &str) {
    let pending = ctx.texture_registry.pending_dds_upload_count();
    if pending == 0 {
        return;
    }
    let Some(allocator) = ctx.allocator.clone() else {
        log::warn!("{label} texture upload skipped: no allocator ({pending} pending)");
        return;
    };
    let started = std::time::Instant::now();
    match ctx.texture_registry.flush_pending_uploads(
        &ctx.device,
        &allocator,
        &ctx.graphics_queue,
        ctx.transfer_pool,
        &ctx.transfer_fence,
    ) {
        Ok(n) => log::info!(
            "  {label} texture upload batch: {n}/{pending} DDS textures uploaded in {:.2} ms",
            started.elapsed().as_secs_f64() * 1000.0,
        ),
        Err(e) => log::warn!("{label} texture upload batch failed ({pending} pending): {e}"),
    }
}

/// MRS-UPL-001/002 — call after a DDS is queued. Records the queue's high
/// water, and uploads the queue once it reaches `MAX_UPLOAD_BATCH_BYTES`, so
/// the bytes held for upload never exceed that bound plus the one texture just
/// queued, on every load path, yielding or not. The cell loader's own
/// yield-time batching (`should_flush_pending_cell_textures`) still applies
/// below the bound.
pub(crate) fn bound_upload_queue(ctx: &mut VulkanContext) {
    let bytes = ctx.texture_registry.pending_dds_upload_bytes();
    crate::memory_report::note_upload_queue_bytes(bytes);
    if bytes >= byroredux_renderer::texture_registry::MAX_UPLOAD_BATCH_BYTES {
        flush_queued_texture_uploads(ctx, "Bounded");
    }
}

#[cfg(test)]
mod tests {
    /// #7144 - a streamed texture's floor and promotions come from one archive, the last-listed
    /// one that carries it: a promotion that fails there leaves the floor instead of reading a
    /// lower-precedence copy's levels, and a floor that fails there reads the texture whole.
    #[test]
    fn streamed_reads_stay_in_the_archive_the_floor_came_from() {
        let (lower, winner) = (tempfile::tempdir().unwrap(), tempfile::tempdir().unwrap());
        for (dir, bytes) in [(&lower, b"lower"), (&winner, b"upper")] {
            std::fs::create_dir_all(dir.path().join("textures")).unwrap();
            std::fs::write(dir.path().join("textures/x.dds"), bytes).unwrap();
        }
        let open = |dir: &tempfile::TempDir| super::Archive::open_loose(dir.path()).expect("loose tier");
        let provider = super::TextureProvider { texture_archives: vec![open(&lower), open(&winner)].into(), ..super::TextureProvider::new() };
        assert_eq!(provider.extract_for_registry(r"textures\x.dds", true).as_deref(), Some(&b"upper"[..]));
        assert_eq!(provider.extract_texture_from(r"textures\x.dds", 1).as_deref(), Some(&b"upper"[..]));

        // The winner still lists the file but can no longer read it.
        std::fs::remove_file(winner.path().join("textures/x.dds")).unwrap();
        assert_eq!(provider.extract_texture_from(r"textures\x.dds", 1), None, "no levels from the lower archive");
        assert_eq!(
            provider.extract_for_registry(r"textures\x.dds", true).as_deref(),
            Some(&b"lower"[..]),
            "a floor the winner cannot give is read whole"
        );
    }

    /// #6110 - the displaced original goes back unless it is a handle unload
    /// never releases (none, `0`, the fallback checkerboard).
    #[test]
    fn a_swap_releases_only_a_real_displaced_texture() {
        use super::displaced_texture;
        assert_eq!(displaced_texture(Some(7), 3), Some(7));
        assert_eq!(displaced_texture(None, 3), None);
        assert_eq!(displaced_texture(Some(0), 3), None);
        assert_eq!(displaced_texture(Some(3), 3), None);
    }

    /// #6305 - a swapped base colour is reported as a runtime override on the
    /// new path, not as the NIF slot's pre-swap texture.
    #[test]
    fn a_swap_rewrites_the_base_color_provenance() {
        use crate::components::{MaterialTextureDebugInfo, MaterialTextureSource};
        let mut info = MaterialTextureDebugInfo {
            paths: Default::default(),
            sources: Default::default(),
            clamp_mode: 0,
            opacity_held: None,
            pbr_sources: [None; 2],
        };
        info.paths.base_color = Some("textures/old.dds".to_string());
        info.sources.base_color = MaterialTextureSource::NifTextureSet;
        info.paths.normal = Some("textures/old_n.dds".to_string());
        super::mark_base_color_swapped(&mut info, "textures/interface/endgame/endscrn_1.dds");
        assert_eq!(info.paths.base_color.as_deref(), Some("textures/interface/endgame/endscrn_1.dds"));
        assert_eq!(info.sources.base_color, MaterialTextureSource::RuntimeOverride);
        assert_eq!(info.paths.normal.as_deref(), Some("textures/old_n.dds"), "other roles are untouched");
        assert_eq!(info.clamp_mode, 0);
    }

    /// #6110 - the swap acquires one ref per matched mesh (inside the loop), not
    /// one shared across them: unload releases one per holder. `apply_texture_swap`
    /// needs a Vulkan device, so the placement is pinned on the source.
    #[test]
    fn a_swap_resolves_its_texture_once_per_matched_mesh() {
        let source = byroredux_core::source_scan::strip_test_modules(include_str!("texture.rs"));
        let body = source
            .split_once("pub(crate) fn apply_texture_swap(")
            .map(|(_, rest)| rest)
            .expect("apply_texture_swap must exist");
        let body = body.split_once("\n}\n").map(|(body, _)| body).unwrap_or(body);
        let loop_start = body.find("for &mesh in &meshes").expect("the per-mesh loop");
        // #6305 — the per-role clamp variant; a bare `resolve_texture(` would
        // hard-code WRAP and drop the mesh's authored clamp mode.
        let resolve = body.find("resolve_texture_with_clamp(").expect("the resolve call");
        assert_eq!(body.matches("resolve_texture_with_clamp(").count(), 1);
        assert_eq!(body.matches("resolve_texture(").count(), 0, "a swap must not resolve with the WRAP default (#6305)");
        assert!(body.contains("texture_clamp_mode"), "the swap resolves with the mesh's own clamp mode (#6305)");
        assert!(resolve > loop_start, "resolve_texture must be inside the per-mesh loop (#6110)");
        assert!(body.contains("drop_texture(&ctx.device, displaced)"), "the displaced original is released");
    }

    use super::{
        flip_role_texture_profile, map_secondary_texture_handles, missing_archive_errors,
        RoleGates, FOOTSTEP_CANDIDATES, WATER_SPLASH_CANDIDATES,
    };
    use byroredux_core::ecs::components::FlipTextureRole;
    use byroredux_nif::import::MaterialTextureSet;
    use byroredux_renderer::TextureColorSpace;

    /// #4426 — for every role a flipbook can replace, the flip resolve's
    /// colour-space profile must equal what the static spawn path's
    /// per-role table applies to that same slot. This is the lockstep that
    /// makes `resolve_flip_texture_for_role` a single-role entry into
    /// `map_secondary_texture_handles` rather than a second table that can
    /// drift: before the fix, frames went through `resolve_texture`, which
    /// fixed every role to sRGB (a mod-authored Normal/Height/SmoothSpec
    /// flip would decode a flat 125/255 normal texel to ≈0.21) and REPEAT
    /// (the vanilla Oblivion gate flipbooks author CLAMP).
    #[test]
    fn flip_role_profiles_match_the_static_role_table() {
        for role in [
            FlipTextureRole::Dark,
            FlipTextureRole::Detail,
            FlipTextureRole::SmoothSpec,
            FlipTextureRole::Emissive,
            FlipTextureRole::Normal,
            FlipTextureRole::Height,
            FlipTextureRole::Decal(2),
        ] {
            let mut textures = MaterialTextureSet::<Option<String>>::default();
            let probe = "textures/probe.dds".to_string();
            match role {
                FlipTextureRole::Dark => textures.dark = Some(probe),
                FlipTextureRole::Detail => textures.detail = Some(probe),
                FlipTextureRole::SmoothSpec => textures.smooth_spec = Some(probe),
                FlipTextureRole::Emissive => textures.emissive = Some(probe),
                FlipTextureRole::Normal => textures.normal = Some(probe),
                FlipTextureRole::Height => textures.height = Some(probe),
                FlipTextureRole::Decal(i) => textures.decals[i as usize] = Some(probe),
                FlipTextureRole::BaseColor => unreachable!("handled below"),
            }
            let mut static_profile = None;
            let resolved = map_secondary_texture_handles(&textures, 7, RoleGates::default(), |_, cubemap, cs| {
                assert!(!cubemap, "no flip role is an environment cubemap");
                static_profile = Some(cs);
                9
            });
            // The probe must land in exactly the slot the role names, so
            // the colour space observed is genuinely that slot's.
            let filled = [
                resolved.dark,
                resolved.detail,
                resolved.smooth_spec,
                resolved.emissive,
                resolved.normal,
                resolved.height,
                resolved.decals[2],
            ]
            .iter()
            .filter(|&&h| h == 9)
            .count();
            assert_eq!(filled, 1, "probe landed in {resolved:?} for role {role:?}");

            let (flip_cs, is_base) = flip_role_texture_profile(role);
            assert!(!is_base, "{role:?} is not the base role");
            assert_eq!(
                Some(flip_cs),
                static_profile,
                "flip role {role:?} must use the static table's colour space"
            );
        }

        // Base keeps the static base rule: sRGB, and the magenta checker
        // diagnostic on a miss (not the secondary roles' collapse-to-0).
        let (cs, is_base) = flip_role_texture_profile(FlipTextureRole::BaseColor);
        assert_eq!(cs, TextureColorSpace::Srgb);
        assert!(is_base);
    }

    /// #3913 — every default-sound candidate must exist, by exact key, in
    /// the vanilla sound archive of each game it is tagged with, and every
    /// game with a row must get at least one hit. This is the test that
    /// would have caught the original defect: the pre-fix splash list's
    /// three keys were all Skyrim-shaped or mistyped, so the M44 water
    /// acoustics subsystem was a guaranteed silent no-op on FNV and FO3.
    /// A source-only test cannot know whether an archive key is real.
    ///
    /// Gated on game data; each game is skipped independently when its
    /// archive isn't on disk. Run with:
    /// ```sh
    /// BYROREDUX_FNV_DATA=<path> BYROREDUX_FO3_DATA=<path> \
    /// BYROREDUX_SKYRIMSE_DATA=<path> BYROREDUX_OBLIVION_DATA=<path> \
    ///     cargo test -p byroredux --bin byroredux \
    ///     default_sound_candidates_hit_their_tagged_game_archive -- --ignored --nocapture
    /// ```
    #[test]
    #[ignore = "needs vanilla game sound archives on disk"]
    fn default_sound_candidates_hit_their_tagged_game_archive() {
        use super::super::audio::build_sound_archive_provider;
        use std::path::PathBuf;

        use byroredux_plugin::esm::test_paths;
        type GameArchiveCase<'a> = (&'a str, fn() -> PathBuf, &'a str);
        let games: [GameArchiveCase; 5] = [
            ("fnv", test_paths::fnv_data_dir, "Fallout - Sound.bsa"),
            ("fo3", test_paths::fo3_data_dir, "Fallout - Sound.bsa"),
            ("skyrimse", test_paths::skyrim_se_data_dir, "Skyrim - Sounds.bsa"),
            ("oblivion", test_paths::oblivion_data_dir, "Oblivion - Sounds.bsa"),
            ("fo4", test_paths::fo4_data_dir, "Fallout4 - Sounds.ba2"),
        ];
        let tables = [
            ("FOOTSTEP_CANDIDATES", FOOTSTEP_CANDIDATES),
            ("WATER_SPLASH_CANDIDATES", WATER_SPLASH_CANDIDATES),
        ];

        let mut checked = 0usize;
        for (game, data_dir, archive_name) in games {
            let archive = data_dir().join(archive_name);
            if !archive.is_file() {
                test_paths::require_or_skip(&format!("{game}: {}", archive.display()));
                continue;
            }
            let provider = build_sound_archive_provider(&[
                "--sounds-bsa".to_string(),
                archive.to_string_lossy().into_owned(),
            ]);
            assert!(
                !provider.is_empty(),
                "{game}: failed to open {}",
                archive.display()
            );
            for (table_name, table) in tables {
                let tagged: Vec<_> = table.iter().filter(|c| c.games.contains(&game)).collect();
                assert!(
                    !tagged.is_empty(),
                    "{table_name} has no candidate tagged for {game}"
                );
                for candidate in tagged {
                    assert!(
                        provider.extract(candidate.key).is_some(),
                        "{table_name}: key '{}' is tagged {game} but is not in {}",
                        candidate.key,
                        archive.display()
                    );
                    checked += 1;
                }
            }
        }
        eprintln!("verified {checked} default-sound candidate keys against real archives");
    }

    /// #1776 — the aggregate guard must fire exactly for a kind that was
    /// requested on the CLI yet opened zero archives (the wrong-CWD / mistyped
    /// trap), and never for a kind that wasn't requested (a loose-NIF run).
    #[test]
    fn missing_archive_errors_fires_only_for_requested_empty_kinds() {
        // --bsa given but nothing opened → one error.
        assert_eq!(missing_archive_errors(true, true, false, false).len(), 1);
        // both kinds requested + both empty → two errors.
        assert_eq!(missing_archive_errors(true, true, true, true).len(), 2);
        // requested AND opened (non-empty) → no error (the happy path).
        assert!(missing_archive_errors(true, false, true, false).is_empty());
        // not requested at all (loose-NIF run, no --bsa) → no error even though
        // the provider is empty — the pre-#1776 behaviour for that case.
        assert!(missing_archive_errors(false, true, false, true).is_empty());
        // mixed: meshes opened, textures requested-but-empty → one error.
        assert_eq!(missing_archive_errors(true, false, true, true).len(), 1);
    }

    #[test]
    fn common_material_texture_walk_covers_every_secondary_role_once() {
        let some = |name: &str| Some(name.to_string());
        let textures = MaterialTextureSet {
            base_color: some("base"),
            normal: some("normal"),
            emissive: some("emissive"),
            detail: some("detail"),
            smooth_spec: some("smooth_spec"),
            dark: some("dark"),
            height: some("height"),
            environment: some("environment"),
            environment_mask: some("environment_mask"),
            tint: some("tint"),
            inner_layer: some("inner_layer"),
            specular: some("specular"),
            lighting_mask: some("lighting_mask"),
            back_lighting: some("back_lighting"),
            lighting: some("lighting"),
            flow: some("flow"),
            wrinkle: some("wrinkle"),
            greyscale_lut: some("greyscale_lut"),
            reflectance: some("reflectance"),
            emittance_gradient: some("emittance_gradient"),
            glass_roughness_scratch: some("glass_roughness_scratch"),
            glass_dirt_overlay: some("glass_dirt_overlay"),
            opacity: some("opacity"),
            roughness: some("roughness"),
            metalness: some("metalness"),
            occlusion: some("occlusion"),
            decals: [
                some("decal_0"),
                some("decal_1"),
                some("decal_2"),
                some("decal_3"),
            ],
        };

        let mut seen = Vec::new();
        let mut next_handle = 1u32;
        // Mesh water and the palette bit make `flow` and the greyscale lookup
        // live; `lighting` and `wrinkle` are dead under any gates
        // (MRS-TEX-001), so the walk covers every secondary role but those two.
        let gates = RoleGates { mesh_water: true, palette: true, ..RoleGates::default() };
        let dead = ["lighting", "wrinkle"];
        let handles = map_secondary_texture_handles(
            &textures,
            777,
            gates,
            |path, cubemap, color_space| {
                seen.push((path.to_string(), cubemap, color_space));
                let handle = next_handle;
                next_handle += 1;
                handle
            },
        );

        assert_eq!(handles.base_color, 777);
        assert!(!seen.iter().any(|(path, _, _)| path == "base"));
        assert_eq!(seen.len(), textures.secondary_values().count() - dead.len());
        assert_eq!(
            seen.iter()
                .filter(|(_, cubemap, _)| *cubemap)
                .map(|(path, _, _)| path.as_str())
                .collect::<Vec<_>>(),
            vec!["environment"],
        );
        // #4432 — the FULL colour-space table, pinned per role, replacing
        // the partial loops that covered 13 of the 25 secondary roles. A
        // role-table edit that flips a data map to sRGB (a wrinkle normal
        // or flow vector sampled through an sRGB view is garbage), or a
        // new role walked without a pinned space, fails here — the
        // remaining unpinned half of #3814's GPU-lane pin.
        let expected: &[(&str, bool, TextureColorSpace)] = &[
            ("normal", false, TextureColorSpace::Linear),
            ("emissive", false, TextureColorSpace::Srgb),
            // #4422 — the detail combine divides by the declared neutral in
            // encoded space, so the view must be raw UNORM (was Srgb).
            ("detail", false, TextureColorSpace::Linear),
            ("smooth_spec", false, TextureColorSpace::Linear),
            ("dark", false, TextureColorSpace::Srgb),
            ("height", false, TextureColorSpace::Linear),
            ("environment", true, TextureColorSpace::Srgb),
            ("environment_mask", false, TextureColorSpace::Linear),
            ("tint", false, TextureColorSpace::Srgb),
            ("inner_layer", false, TextureColorSpace::Srgb),
            ("specular", false, TextureColorSpace::Linear),
            ("lighting_mask", false, TextureColorSpace::Linear),
            ("back_lighting", false, TextureColorSpace::Srgb),
            ("lighting", false, TextureColorSpace::Linear),
            ("flow", false, TextureColorSpace::Linear),
            // #2999 — wrinkle is an `_n` normal map: a data texture.
            ("wrinkle", false, TextureColorSpace::Linear),
            ("greyscale_lut", false, TextureColorSpace::Srgb),
            ("reflectance", false, TextureColorSpace::Linear),
            ("emittance_gradient", false, TextureColorSpace::Srgb),
            ("glass_roughness_scratch", false, TextureColorSpace::Linear),
            ("glass_dirt_overlay", false, TextureColorSpace::Srgb),
            // SMM-SRC-003 — the file's own colour space.
            ("opacity", false, TextureColorSpace::AsAuthored),
            ("roughness", false, TextureColorSpace::AsAuthored),
            ("metalness", false, TextureColorSpace::AsAuthored),
            ("occlusion", false, TextureColorSpace::AsAuthored),
            ("decal_0", false, TextureColorSpace::Srgb),
            ("decal_1", false, TextureColorSpace::Srgb),
            ("decal_2", false, TextureColorSpace::Srgb),
            ("decal_3", false, TextureColorSpace::Srgb),
        ];
        assert_eq!(
            expected.len(),
            textures.secondary_values().count(),
            "the pinned table must cover every secondary role — extend it \
             when a role is added to MaterialTextureSet"
        );
        for (path, cubemap, color_space) in &seen {
            let (_, want_cubemap, want_space) = expected
                .iter()
                .copied()
                .find(|(name, _, _)| *name == path.as_str())
                .unwrap_or_else(|| {
                    panic!("role {path:?} was walked but is not in the pinned colour-space table")
                });
            assert_eq!((cubemap, color_space), (&want_cubemap, &want_space));
        }
        for (name, _, _) in expected {
            if dead.contains(name) {
                assert!(
                    !seen.iter().any(|(path, _, _)| path == *name),
                    "dead role {name} was resolved (MRS-TEX-001)"
                );
                continue;
            }
            assert!(
                seen.iter().any(|(path, _, _)| path == *name),
                "pinned role {name} was never walked"
            );
        }
        let zero = [handles.lighting, handles.wrinkle];
        assert_eq!(zero, [0; 2]);
        assert_eq!(
            handles.secondary_values().filter(|&&handle| handle == 0).count(),
            dead.len()
        );
    }

    /// MRS-TEX-001 — no texture role is resolved, and so none is uploaded,
    /// that no shader reads under the material's flags. Both halves are pinned
    /// so one cannot move without the other: the resolver half drives
    /// `map_secondary_texture_handles` with every role authored; the shader
    /// half reads the GLSL for the lanes #2712 left unsampled and for the
    /// greyscale lookup's flag gate. Starfield's emissive map is the same
    /// rule on the `.mat` side (`cdb_emissive_settings_are_parked_not_forwarded_raw`,
    /// `material/merge.rs`).
    #[test]
    fn dead_roles_are_not_resolved() {
        let some = |name: &str| Some(name.to_string());
        let textures = MaterialTextureSet {
            lighting: some("lighting"),
            flow: some("flow"),
            wrinkle: some("wrinkle"),
            greyscale_lut: some("greyscale_lut"),
            normal: some("normal"),
            ..Default::default()
        };
        let resolved_under = |gates: RoleGates| {
            let mut seen = Vec::new();
            let handles = map_secondary_texture_handles(&textures, 1, gates, |path, _, _| {
                seen.push(path.to_string());
                5
            });
            (seen, handles)
        };
        let every_gate = [
            RoleGates::default(),
            RoleGates { palette: true, ..RoleGates::default() },
            RoleGates { mesh_water: true, ..RoleGates::default() },
            RoleGates { mesh_water: true, palette: true, environment_off: true, emissive_off: true },
        ];

        // Lighting and wrinkle: sampled by no shader (#2712), so not resolved
        // under any gate.
        for gates in every_gate {
            let (seen, handles) = resolved_under(gates);
            for dead in ["lighting", "wrinkle"] {
                assert!(!seen.iter().any(|p| p == dead), "{dead} resolved under {gates:?}");
            }
            assert_eq!([handles.lighting, handles.wrinkle], [0; 2]);
            assert_eq!(handles.normal, 5, "a role a shader reads is still resolved");
        }
        // Flow: `water.frag` samples it for mesh water, `triangle.frag` never.
        let (seen, handles) = resolved_under(RoleGates::default());
        assert!(!seen.iter().any(|p| p == "flow") && handles.flow == 0);
        let (seen, handles) = resolved_under(RoleGates { mesh_water: true, ..RoleGates::default() });
        assert!(seen.iter().any(|p| p == "flow") && handles.flow == 5);
        // The greyscale lookup: only under a palette bit.
        let (seen, handles) = resolved_under(RoleGates::default());
        assert!(!seen.iter().any(|p| p == "greyscale_lut") && handles.greyscale_lut == 0);
        let (seen, handles) = resolved_under(RoleGates { palette: true, ..RoleGates::default() });
        assert!(seen.iter().any(|p| p == "greyscale_lut") && handles.greyscale_lut == 5);

        // The shader half. A role this file calls dead must have no sampler
        // read, and the greyscale read must sit under the palette flags.
        let shaders = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../crates/renderer/shaders");
        let mut sources = Vec::new();
        let mut dirs = vec![shaders];
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).expect("the shader directory") {
                let path = entry.expect("a directory entry").path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e != "spv")
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    sources.push((path, text));
                }
            }
        }
        assert!(sources.len() > 10, "the scan found the shaders");
        let code_lines = |text: &str| -> Vec<String> {
            text.lines()
                .map(|line| line.split("//").next().unwrap_or("").to_string())
                .collect()
        };
        for (path, text) in &sources {
            let lines = code_lines(text);
            for member in [".lightingMapIndex", ".flowMapIndex", ".wrinkleMapIndex"] {
                assert!(
                    !lines.iter().any(|l| l.contains(member)),
                    "{} reads `{member}`, which `role_is_read_by_a_shader` reports dead: \
                     un-park it there in the same change (MRS-TEX-001)",
                    path.display()
                );
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let reads: Vec<usize> = lines
                .iter()
                .enumerate()
                .filter(|(_, l)| l.contains(".greyscaleLutIndex)]"))
                .map(|(i, _)| i)
                .collect();
            if name != "triangle.frag" {
                assert!(reads.is_empty(), "{name} samples the greyscale lookup");
                continue;
            }
            assert_eq!(reads.len(), 2, "the two palette remaps are the only readers");
            for at in reads {
                let gate = lines[at.saturating_sub(8)..at]
                    .iter()
                    .any(|l| l.contains("MAT_FLAG_EFFECT_PALETTE_COLOR"));
                assert!(
                    gate,
                    "triangle.frag line {} samples the greyscale lookup outside the palette flags",
                    at + 1
                );
            }
        }
    }

    /// REN-6-2026-09-20-02 (#4529) — the channel-presence lanes are derived here,
    /// from the handles this producer resolved itself, so a new lane lands on
    /// NIF-loaded and REFR-overlaid meshes together (the #2444/#2300
    /// duplicate-construction class). A text pin because the producer needs a
    /// `VulkanContext`; #6692 moved it here from the two-file spawn-parity guard.
    #[test]
    fn the_producer_derives_presence_from_the_handles_it_resolved() {
        let producer = byroredux_core::source_scan::function_text(
            include_str!("texture.rs"),
            "pub(crate) fn build_material_texture_handles(",
        );
        for needle in [
            "handle_has_alpha(texture_handles.normal)",
            "handle_has_alpha(texture_handles.tint)",
        ] {
            assert!(
                producer.contains(needle),
                "build_material_texture_handles must derive its presence lane through \
                 `{needle}` (#4529)"
            );
        }
    }
}
