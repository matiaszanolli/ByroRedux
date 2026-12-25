use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use super::archive_set::ArchiveSet;

/// A game archive that can extract files by path.
/// Wraps either a BSA (Oblivion–Skyrim SE) or BA2 (FO4–Starfield) archive.
///
/// A cheap-clone handle (#5288): the opened file table lives behind an
/// `Arc`, so [`Archive::open_shared`] can hand every provider rebuild the
/// archives the previous one already parsed. Everything but construction is
/// reached through `Deref` to [`ArchiveInner`].
#[derive(Clone)]
pub(crate) struct Archive {
    inner: Arc<ArchiveInner>,
}

impl Archive {
    /// Which opened archive this is: the same for every clone of a handle, different for any other archive. A pool's
    /// index is memoised by the identities of its archives in order ([`ArchiveSet`]).
    pub(crate) fn identity(&self) -> usize {
        Arc::as_ptr(&self.inner) as usize
    }
}

impl std::ops::Deref for Archive {
    type Target = ArchiveInner;

    fn deref(&self) -> &ArchiveInner {
        &self.inner
    }
}

pub(crate) struct ArchiveInner {
    backend: Backend,
    /// The path the archive was opened from — named in extract diagnostics
    /// (#4658), since neither backend reader keeps it.
    path: String,
    /// Entries whose extraction already failed with something other than
    /// `NotFound`, so [`Archive::extract_or_warn`] warns once per
    /// (archive, entry) rather than once per lookup.
    warned: Mutex<HashSet<String>>,
    /// Starfield component-database entries this archive holds — a full
    /// scan of the file table, so done once per opened archive rather than
    /// once per provider rebuild (#5288).
    cdb_paths: OnceLock<Vec<String>>,
}

enum Backend {
    Bsa(byroredux_bsa::BsaArchive),
    Ba2(byroredux_bsa::Ba2Archive),
    Loose(LooseDir),
}

/// The asset folders a game's `Data` directory can carry loose overrides in:
/// the same top-level roots the archives store their entries under.
/// `trees` serves legacy SpeedTree definitions and `distantlod` serves Oblivion
/// placement LOD, both through the mesh provider's exact-key lookups (#7617).
/// `geometries` is Starfield's external `.mesh` data (`geometries\<hash>.mesh`,
/// no `meshes\` prefix — see [`normalize_mesh_path`](byroredux_core::paths::normalize_mesh_path)); without it a loose NIF
/// override that names new `.mesh` bodies resolves none of them (#6330).
/// `music` is where Oblivion, Fallout 3 and New Vegas ship all their music,
/// loose (Game Music MUS-SRC-011): the sound provider's loose tier reads it.
/// `sound` (effects and voice), `scripts` (compiled Papyrus) and `lodsettings`
/// are the roots a mod overrides loose that the sound provider, the script
/// provider and the LOD reader look up (LMC-AST-005, measured 2026-11-23:
/// before them a mod's loose sound, `.pex` or LOD settings never reached a
/// consumer). `interface` feeds the Scaleform sources
/// ([`LayeredSources`](super::LayeredSources), #7336), and `menus` and `fonts`
/// the MenuXml ones: a mod's loose menu and font replacements. `mcm` feeds
/// the loose config and hotkey files read by MCM Helper and Fallout 4 MCM.
/// A script's mod data (JsonUtil, JContainers) can sit in any folder, so it
/// is not read through this index: [`loose_matches`] resolves it (#7592).
const LOOSE_ASSET_ROOTS: [&str; 14] = [
    "textures", "meshes", "materials", "geometries", "music", "sound", "scripts", "lodsettings", "interface", "menus",
    "fonts", "mcm", "trees", "distantlod",
];

/// Whether a file relative to Data belongs to the runtime loose asset index.
pub(crate) fn is_loose_asset_path(relative: &str) -> bool {
    relative
        .split_once('/')
        .is_some_and(|(root, _)| LOOSE_ASSET_ROOTS.contains(&root.to_ascii_lowercase().as_str()))
}

/// How many directory levels below an asset root the loose index descends.
/// Archive paths are shallow (vanilla nests a handful deep), so this only
/// ever stops a tree no game could address (#6243).
const MAX_LOOSE_DEPTH: usize = 32;

/// How many directory entries one loose index examines in total, links followed: every file and
/// directory a `read_dir` yields costs one, before it is stat'ed or indexed. Cycles are cut by the
/// ancestor stack ([`WalkState`]), which leaves one shape unbounded: a chain of directories that
/// each link twice to the next walks 2^n times with no cycle in it (#6243, #6483). The budget used
/// to count directories, which left the files in each one as a multiplier on keys and stat calls
/// (#7141); counting entries bounds both. The installed vanilla games carry at most 239 loose
/// entries (New Vegas, 2026-11-21) and a deployed mod list a few hundred thousand, so the cap
/// only ends a tree built to blow it — at ~2 M keys rather than 262,144 x the files per directory.
const MAX_LOOSE_ENTRIES: usize = 1 << 21;

/// The loose walk's cycle and work bookkeeping.
struct WalkState {
    /// Canonical paths of the directories currently being walked, root first.
    /// A directory reached again while it is on this stack is a link loop.
    ancestors: Vec<std::path::PathBuf>,
    /// Entries examined so far, against [`MAX_LOOSE_ENTRIES`] (or a test's budget).
    examined: usize,
    budget: usize,
    /// Links cut because they pointed back at an ancestor.
    loops_cut: usize,
    budget_hit: bool,
}

impl WalkState {
    fn new(budget: usize) -> Self {
        Self { ancestors: Vec::new(), examined: 0, budget, loops_cut: 0, budget_hit: false }
    }

    /// Follow deployed directory links, cutting only ancestor cycles so that
    /// distinct aliases still resolve under their own paths (#6243, #6483).
    fn walk(
        &mut self,
        dir: &Path,
        depth: usize,
        skip: &impl Fn(&Path) -> bool,
        file: &mut impl FnMut(PathBuf),
        omitted: &mut impl FnMut(&Path, &dyn std::fmt::Display),
    ) {
        if depth > MAX_LOOSE_DEPTH {
            omitted(dir, &"directory depth limit reached");
            return;
        }
        let canonical = match std::fs::canonicalize(dir) {
            Ok(path) => path,
            Err(error) => {
                omitted(dir, &error);
                return;
            }
        };
        if self.ancestors.contains(&canonical) {
            self.loops_cut += 1;
            omitted(dir, &"directory link points back to an ancestor");
            return;
        }
        let entries = sorted_entries(dir, self.budget.saturating_sub(self.examined), |error| omitted(dir, &error));
        let (entries, dropped) = match entries {
            Ok(entries) => entries,
            Err(error) => {
                omitted(dir, &error);
                return;
            }
        };
        self.budget_hit |= dropped;
        self.ancestors.push(canonical);
        for entry in entries {
            if self.examined >= self.budget {
                self.budget_hit = true;
                break;
            }
            self.examined += 1;
            let path = entry.path();
            if skip(&path) {
                continue;
            }
            match std::fs::metadata(&path) {
                Ok(metadata) if metadata.is_dir() => self.walk(&path, depth + 1, skip, file, omitted),
                Ok(metadata) if metadata.is_file() => file(path),
                Ok(_) => {}
                Err(error) => omitted(&path, &error),
            }
        }
        self.ancestors.pop();
    }
}

/// Walk all files under a root for preflight, using the loose index's traversal limits.
pub(crate) fn walk_mod_files(
    root: &Path,
    skip: impl Fn(&Path) -> bool,
    mut file: impl FnMut(PathBuf),
    mut omitted: impl FnMut(&Path, &dyn std::fmt::Display),
) {
    let mut state = WalkState::new(MAX_LOOSE_ENTRIES);
    state.walk(root, 0, &skip, &mut file, &mut omitted);
    if state.budget_hit {
        omitted(root, &format_args!("directory entry limit ({}) reached", state.budget));
    }
}

/// Loose files under a game's `Data` directory, indexed by the archive-style
/// key they override (`textures\landscape\dirt01_d.dds`: lowercase,
/// backslash-separated, relative to `Data`).
///
/// Mod and user assets win (#6200): every Bethesda title this engine loads
/// lets a loose file shadow the archived copy at the same path, so the loose
/// tier is appended after every archive and #3637's last-listed-wins order
/// puts it on top. The tree is indexed once, when it is opened — the games
/// themselves index `Data` at startup too, so a file added mid-session is
/// picked up by the next launch, not the next lookup.
struct LooseDir {
    files: HashMap<String, std::path::PathBuf>,
}

/// The keys a loose index of `data_dir` holds under an entry budget, sorted. Test hook for the
/// bound, which a real tree would need 2^21 entries to reach (#6483, #7141).
#[cfg(test)]
pub(super) fn loose_keys_bounded(data_dir: &std::path::Path, budget: usize) -> Vec<String> {
    let mut keys: Vec<String> = LooseDir::index_bounded(data_dir, budget).files.into_keys().collect();
    keys.sort();
    keys
}

/// The first `keep` of `dir`'s entries in name order, and whether it held more (#7141: `read_dir`'s
/// own order is the filesystem's, so a walk the budget cuts short would keep a different subset
/// from run to run). #7156 — never more than `2 * keep` entries are held while the listing streams,
/// so a directory of millions of files costs what the budget left allows, not what it holds; each
/// name is read once, not per comparison.
fn sorted_entries(
    dir: &Path,
    keep: usize,
    mut omitted: impl FnMut(std::io::Error),
) -> std::io::Result<(Vec<std::fs::DirEntry>, bool)> {
    let mut listing = std::fs::read_dir(dir)?;
    if keep == 0 {
        // #7171 — an exhausted budget keeps nothing: one entry answers whether any were left
        // out, where streaming the whole listing to find out cost a directory's worth of reads.
        return Ok((Vec::new(), listing.next().is_some()));
    }
    let mut entries: Vec<(std::ffi::OsString, std::fs::DirEntry)> = Vec::new();
    let mut dropped = false;
    let mut trim = |entries: &mut Vec<(std::ffi::OsString, std::fs::DirEntry)>| {
        // Names are unique within a directory, so an unstable sort is a total order.
        entries.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        dropped |= entries.len() > keep;
        entries.truncate(keep);
    };
    for entry in listing {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                omitted(error);
                continue;
            }
        };
        entries.push((entry.file_name(), entry));
        if entries.len() >= keep.saturating_mul(2).max(64) {
            trim(&mut entries);
        }
    }
    trim(&mut entries);
    Ok((entries.into_iter().map(|(_, entry)| entry).collect(), dropped))
}

impl LooseDir {
    /// Index the asset roots under `data_dir`. Directory-name case is
    /// whatever the install happens to use, so the roots match
    /// case-insensitively.
    fn index(data_dir: &std::path::Path) -> Self {
        Self::index_bounded(data_dir, MAX_LOOSE_ENTRIES)
    }

    fn index_bounded(data_dir: &std::path::Path, budget: usize) -> Self {
        let mut files = HashMap::new();
        // `Data` itself is not charged: only its asset roots are kept while it streams (#7156), so
        // a top level of many plugin or loose files costs nothing, and they walk in name order.
        let Ok(listing) = std::fs::read_dir(data_dir) else {
            return Self { files };
        };
        let mut entries: Vec<_> = listing
            .flatten()
            .filter(|entry| LOOSE_ASSET_ROOTS.contains(&entry.file_name().to_string_lossy().to_ascii_lowercase().as_str()))
            .collect();
        entries.sort_by_cached_key(std::fs::DirEntry::file_name);
        let mut state = WalkState::new(budget);
        let mut collisions = Vec::new();
        for entry in entries {
            let path = entry.path();
            if path.is_dir() {
                state.walk(&path, 0, &|_| false, &mut |path| {
                    let relative = path.strip_prefix(data_dir).expect("walk stays under Data by path");
                    let key = byroredux_bsa::normalize_path(&relative.to_string_lossy());
                    // A colliding key resolves to the lexicographically last path.
                    match files.entry(key) {
                        std::collections::hash_map::Entry::Vacant(slot) => {
                            slot.insert(path);
                        }
                        std::collections::hash_map::Entry::Occupied(mut slot) => {
                            collisions.push(slot.key().clone());
                            if path > *slot.get() {
                                slot.insert(path);
                            }
                        }
                    }
                }, &mut |_, _| {});
            }
        }
        if state.budget_hit {
            log::warn!(
                "loose index of '{}' stopped after {} entries; links make the tree larger than \
                 any real layout, so files past that point (in name order) are not indexed",
                data_dir.display(),
                state.budget
            );
        }
        if state.loops_cut > 0 {
            log::debug!(
                "loose index of '{}' cut {} link(s) that point back at a directory being walked",
                data_dir.display(),
                state.loops_cut
            );
        }
        if let Some(example) = collisions.first() {
            // The archive readers count and warn on in-archive duplicates
            // (#4671); a loose tree on a case-sensitive filesystem can fold
            // two files onto one key just the same.
            log::warn!(
                "{} loose files in '{}' share an archive key after case folding; the \
                 lexicographically last path of each wins (first: '{example}')",
                collisions.len(),
                data_dir.display()
            );
        }
        Self { files }
    }

    fn key(path: &str) -> String {
        byroredux_bsa::normalize_path(path.trim_start_matches(['\\', '/']))
    }

    fn file(&self, path: &str) -> Result<&std::path::PathBuf, std::io::Error> {
        self.files.get(&Self::key(path)).ok_or_else(|| {
            std::io::Error::new(std::io::ErrorKind::NotFound, format!("'{path}' is not loose"))
        })
    }

    fn declared_size(&self, path: &str) -> Result<usize, std::io::Error> {
        let len = std::fs::metadata(self.file(path)?)?.len();
        usize::try_from(len)
            .ok()
            .filter(|&len| len <= byroredux_bsa::MAX_CHUNK_BYTES)
            .ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    format!("loose '{path}' is {len} bytes, over the archive extract cap"),
                )
            })
    }

    fn extract(&self, path: &str) -> Result<Vec<u8>, std::io::Error> {
        // Same ceiling an archive entry is held to, checked before reading.
        self.declared_size(path)?;
        std::fs::read(self.file(path)?)
    }

    fn list_files(&self) -> Vec<&str> {
        self.files.keys().map(String::as_str).collect()
    }
}

/// Extract `path` from the first of `archives` that yields it, in iteration
/// order — callers pass `.iter().rev()` for #3637's last-listed-wins
/// precedence.
///
/// #4658 — every archive fall-through loop used to be
/// `if let Ok(data) = archive.extract(..)`, which dropped every error on the
/// floor: a decompression-bomb rejection (#3410), a size-guard trip (#586), a
/// corrupt LZ4/zlib body and a truncated archive all read as "missing", so a
/// corrupt override silently resolved to the lower-precedence copy beneath it
/// (or to the checkerboard), with nothing in the log and `tex.missing`
/// calling a present file missing. The fall-through policy is kept, and now
/// explicit: a corrupt entry is skipped in favour of the next archive's copy,
/// since serving the vanilla asset beats a checkerboard, but it is named once
/// via [`Archive::extract_or_warn`].
pub(crate) fn extract_first<'a>(
    archives: impl IntoIterator<Item = &'a Archive>,
    path: &str,
) -> Option<Vec<u8>> {
    archives
        .into_iter()
        .find_map(|archive| archive.extract_or_warn(path))
}

/// Read exactly the 4 magic bytes from `r` — the testable core of
/// [`Archive::open`]'s dispatch sniff. Split out so a byte-counting
/// `Read` wrapper can prove the caller never reads past this fixed
/// window, without needing a real (potentially multi-GB) file on disk.
/// See #2615 / SF-D3-03.
fn sniff_magic_from<R: std::io::Read>(mut r: R) -> std::io::Result<[u8; 4]> {
    let mut m = [0u8; 4];
    r.read_exact(&mut m)?;
    Ok(m)
}

impl Archive {
    /// Open an archive file, auto-detecting BSA vs BA2 from the file magic.
    pub(crate) fn open(path: &str) -> Result<Self, String> {
        // #2615 / SF-D3-03 — sample just the magic bytes instead of
        // `std::fs::read`ing the whole archive into a transient `Vec<u8>`.
        // Starfield's mesh archives run multi-GB; the old sniff allocated
        // and filled the entire file (twice per provider build, per
        // `build_material_provider`'s own doc — the archive is re-opened
        // for its file table via a second `Archive::open` call) purely to
        // read 4 bytes. `BsaArchive::open`/`Ba2Archive::open` below do
        // their own real (streamed) file-table read.
        let magic = std::fs::File::open(path)
            .and_then(sniff_magic_from)
            .map_err(|e| format!("read '{}': {}", path, e))?;
        if &magic == b"BTDX" {
            byroredux_bsa::Ba2Archive::open(path)
                .map(Backend::Ba2)
                .map_err(|e| format!("BA2 '{}': {}", path, e))
        } else {
            byroredux_bsa::BsaArchive::open(path)
                .map(Backend::Bsa)
                .map_err(|e| format!("BSA '{}': {}", path, e))
        }
        .map(|backend| Archive {
            inner: Arc::new(ArchiveInner {
                backend,
                path: path.to_string(),
                warned: Mutex::new(HashSet::new()),
                cdb_paths: OnceLock::new(),
            }),
        })
    }

    /// [`Self::open`] through a process-wide registry (#5288): the file table
    /// parse is paid once per archive per process instead of once per
    /// `build_texture_provider` / `build_material_provider` call — and the
    /// door cover, the destination apply and a save-load each make their own
    /// pair. Returns the handle and whether it was reused.
    ///
    /// A cached entry is only reused while the file's length and mtime still
    /// match what was opened, so an archive replaced on disk mid-session is
    /// re-read rather than served stale. The lock is held for map access
    /// only, never across the open itself.
    pub(crate) fn open_shared(path: &str) -> Result<(Self, bool), String> {
        // A source that names a directory is the loose tier (its `path()` is the
        // game `Data` directory): re-opening it by path, as the Starfield CDB index
        // build does, must hand back that tier, not try to sniff a directory's
        // magic (#6330). `open_loose` keeps its own per-directory registry.
        if std::path::Path::new(path).is_dir() {
            return Self::open_loose(std::path::Path::new(path))
                .map(|loose| (loose, true))
                .ok_or_else(|| format!("'{path}' holds no loose assets"));
        }
        let stamp = ArchiveStamp::of(path);
        if let Some(stamp) = stamp {
            let registry = shared_archives().lock().unwrap_or_else(|e| e.into_inner());
            if let Some((cached_stamp, archive)) = registry.get(path)
                && *cached_stamp == stamp {
                    return Ok((archive.clone(), true));
                }
        }
        let archive = Self::open(path)?;
        if let Some(stamp) = stamp {
            let mut registry = shared_archives().lock().unwrap_or_else(|e| e.into_inner());
            if !registry.contains_key(path) && registry.len() >= SHARED_ARCHIVE_MAX
                && let Some(evicted) = registry.keys().next().cloned() {
                    registry.remove(&evicted);
                }
            // #7144 — an entry under a different stamp is a file replaced on disk: holders that
            // never come back through here (the texture streamer's provider) watch the count.
            if let Some((old_stamp, _)) = registry.insert(path.to_owned(), (stamp, archive.clone()))
                && old_stamp != stamp
            {
                ARCHIVE_REPLACEMENTS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            }
        }
        Ok((archive, false))
    }
}

/// How many times [`Archive::open_shared`] has re-read an archive whose file changed on disk since
/// it was cached (#7144).
static ARCHIVE_REPLACEMENTS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// [`ARCHIVE_REPLACEMENTS`]: a holder of `Archive` handles that is not rebuilt per cell transition
/// (the texture streamer's provider) compares it with the count it was built at, and rebuilds when
/// it moves, so it never reads a replaced archive through the old file table (#5663, #7144).
pub(crate) fn archive_replacements() -> u64 {
    ARCHIVE_REPLACEMENTS.load(std::sync::atomic::Ordering::Relaxed)
}

/// [`ARCHIVE_REPLACEMENTS`] itself, for the texture registry to stamp each queued floor with
/// the generation its bytes were read under (#7169).
pub(crate) fn archive_replacement_counter() -> &'static std::sync::atomic::AtomicU64 {
    &ARCHIVE_REPLACEMENTS
}

impl Archive {
    /// Files a loose tier indexed; 0 for a packed archive.
    fn loose_len(&self) -> usize {
        match &self.inner.backend {
            Backend::Loose(dir) => dir.files.len(),
            _ => 0,
        }
    }

    /// The loose-file tier of the game `Data` directory `data_dir` (#6200),
    /// or `None` when it holds no loose assets — the common case for a
    /// vanilla install, which then pays nothing on any lookup.
    ///
    /// Indexed once per directory per process, like [`Self::open_shared`]:
    /// every provider rebuild (door cover, destination apply, save-load)
    /// asks again, and re-walking a heavily modded tree each time would put
    /// a directory scan on the cell-transition path.
    pub(crate) fn open_loose(data_dir: &std::path::Path) -> Option<Self> {
        let key = data_dir.canonicalize().unwrap_or_else(|_| data_dir.to_path_buf());
        let registry = loose_archives();
        if let Some(cached) = registry.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return cached.clone();
        }
        let dir = LooseDir::index(&key);
        let archive = (!dir.files.is_empty()).then(|| Archive {
            inner: Arc::new(ArchiveInner {
                backend: Backend::Loose(dir),
                path: key.to_string_lossy().into_owned(),
                warned: Mutex::new(HashSet::new()),
                cdb_paths: OnceLock::new(),
            }),
        });
        registry
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, archive.clone());
        archive
    }
}

/// The directory of the `--esm` plugin, used by the loose tier of a single-directory launch.
pub(crate) fn loose_data_dir(args: &[String]) -> Option<std::path::PathBuf> {
    let esm = args.windows(2).find(|pair| pair[0] == "--esm")?;
    plugin_directory(&esm[1])
}

fn plugin_directory(plugin: &str) -> Option<PathBuf> {
    let dir = Path::new(plugin).parent().filter(|dir| !dir.as_os_str().is_empty()).unwrap_or(Path::new("."));
    dir.is_dir().then(|| dir.to_path_buf())
}

/// The install's Data directory, as opposed to the directory of a session plugin in a mod root.
/// Activation puts the unmanaged root first. For launches without a profile, the first master
/// anchors the install if one is given.
pub(crate) fn game_data_dir(args: &[String]) -> Option<PathBuf> {
    profile_loose_dirs(args).next().or_else(|| {
        crate::cli_args::parse_all_string_args(args, "--master").first().and_then(|master| plugin_directory(master))
    }).or_else(|| loose_data_dir(args))
}

fn profile_loose_dirs(args: &[String]) -> impl Iterator<Item = PathBuf> {
    crate::cli_args::parse_all_string_args(args, crate::mod_roots::LOOSE_ROOT_FLAG)
        .into_iter()
        .map(PathBuf::from)
        .filter(|dir| dir.is_dir())
}

/// The directories whose loose files an invocation layers, lowest priority first: the `--loose-root` flags boot
/// activation writes for a profile with mod roots (the unmanaged `Data` root, then each enabled mod root, LMC-AST-010,
/// LMC-ID-012), else the [`loose_data_dir`] alone.
pub(crate) fn loose_dirs(args: &[String]) -> Vec<std::path::PathBuf> {
    let roots: Vec<_> = profile_loose_dirs(args).collect();
    if roots.is_empty() { loose_data_dir(args).into_iter().collect() } else { roots }
}

/// How many loose files the invocation's loose tiers hold, counted per tier (a path two mod roots
/// both carry counts twice). A `--bench-frames` run prints it, so a capture from a modded install
/// is told apart from a vanilla one (#8110); vanilla installs carry some loose files of their own.
pub(crate) fn loose_file_count(args: &[String]) -> usize {
    open_loose_tiers(args).iter().map(Archive::loose_len).sum()
}

/// Every entry at `relative` (a `/`-separated path under `Data/`) in the loose directory `dir`, in path order, so
/// that of several files the last is the one a [`LooseDir`] would keep. Components match as a loose key folds them
/// (`normalize_path`), and every spelling of a folder is searched: on a case-sensitive filesystem, mods unpacked into
/// one `Data/` can leave both `SKSE/` and `skse/`. For loose files outside [`LOOSE_ASSET_ROOTS`], which no index
/// holds (#7592). A component that is not a bare name (`.`, `..`, a drive) matches nothing, so no path leaves `dir`.
pub(crate) fn loose_matches(dir: &std::path::Path, relative: &str) -> Vec<std::path::PathBuf> {
    let mut found = vec![dir.to_path_buf()];
    for component in relative.split('/') {
        if !byroredux_core::paths::is_bare_component(component) {
            return Vec::new();
        }
        let wanted = byroredux_bsa::normalize_path(component);
        found = found
            .iter()
            .filter_map(|parent| std::fs::read_dir(parent).ok())
            .flat_map(|listing| listing.flatten())
            .filter(|entry| byroredux_bsa::normalize_path(&entry.file_name().to_string_lossy()) == wanted)
            .map(|entry| entry.path())
            .collect();
    }
    found.sort();
    found
}

/// The loose tiers of [`loose_dirs`], opened (each from the shared cache), lowest priority first; a root with no
/// loose file opens none.
pub(crate) fn open_loose_tiers(args: &[String]) -> Vec<Archive> {
    loose_dirs(args).iter().filter_map(|dir| Archive::open_loose(dir)).collect()
}

/// What identifies an on-disk archive's content for [`Archive::open_shared`].
///
/// Length and mtime alone miss a same-length rewrite that keeps the mtime
/// (`cp -p`, `rsync -t --inplace`, `touch -r`) or whose mtime cannot be read:
/// the cached reader keeps its fd and parsed table, so a stored entry then
/// returns *another entry's bytes* as `Ok` — neither BSA nor BA2 carries a
/// checksum (#5663). On Unix the stamp therefore also carries the device,
/// inode and ctime; a writer can set mtime back but not ctime, and a rename
/// replacement changes the inode. Other platforms keep length + mtime (std
/// exposes no stable file index there).
#[derive(Clone, Copy, PartialEq, Eq)]
struct ArchiveStamp {
    len: u64,
    modified: Option<std::time::SystemTime>,
    /// `(dev, ino, ctime secs, ctime nanos)`; all zero off Unix.
    identity: (u64, u64, i64, i64),
}

impl ArchiveStamp {
    fn of(path: &str) -> Option<Self> {
        let meta = std::fs::metadata(path).ok()?;
        Some(Self {
            len: meta.len(),
            modified: meta.modified().ok(),
            identity: Self::identity_of(&meta),
        })
    }

    #[cfg(unix)]
    fn identity_of(meta: &std::fs::Metadata) -> (u64, u64, i64, i64) {
        use std::os::unix::fs::MetadataExt;
        (meta.dev(), meta.ino(), meta.ctime(), meta.ctime_nsec())
    }

    #[cfg(not(unix))]
    fn identity_of(_meta: &std::fs::Metadata) -> (u64, u64, i64, i64) {
        (0, 0, 0, 0)
    }
}

/// Cap on [`shared_archives`]: far above any real load order (a
/// Creation-heavy Starfield install is ~130 archives), so it only bounds a
/// pathological or Studio-gallery run.
const SHARED_ARCHIVE_MAX: usize = 1024;

fn shared_archives() -> &'static Mutex<HashMap<String, (ArchiveStamp, Archive)>> {
    static REGISTRY: OnceLock<Mutex<HashMap<String, (ArchiveStamp, Archive)>>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// [`Archive::open_loose`]'s per-directory registry; `None` is a directory
/// that holds no loose assets.
fn loose_archives() -> &'static Mutex<HashMap<std::path::PathBuf, Option<Archive>>> {
    static REGISTRY: OnceLock<Mutex<HashMap<std::path::PathBuf, Option<Archive>>>> =
        OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Bytes the opened archives' file tables hold, for the memory report
/// (MRS-TEL-001, owner row 14): every archive in the shared and loose
/// registries, each once. An archive a provider still holds after the shared
/// registry evicted it is not counted.
pub(crate) fn resident_archive_table_bytes() -> u64 {
    let mut seen = HashSet::new();
    let mut bytes = 0usize;
    let mut count = |archive: &Archive| {
        if seen.insert(archive.identity()) {
            bytes += archive.heap_bytes();
        }
    };
    // Not a lookup, so no precedence: every opened table counts once.
    for (_, opened) in shared_archives().lock().unwrap_or_else(|e| e.into_inner()).values() {
        count(opened);
    }
    for opened in loose_archives().lock().unwrap_or_else(|e| e.into_inner()).values().flatten() {
        count(opened);
    }
    bytes as u64
}

impl ArchiveInner {
    /// Bytes this archive's file table holds (see
    /// [`resident_archive_table_bytes`]).
    fn heap_bytes(&self) -> usize {
        let table = match &self.backend {
            Backend::Bsa(archive) => archive.heap_bytes(),
            Backend::Ba2(archive) => archive.heap_bytes(),
            Backend::Loose(dir) => {
                dir.files.capacity() * std::mem::size_of::<(String, std::path::PathBuf)>()
                    + dir
                        .files
                        .iter()
                        .map(|(key, path)| key.capacity() + path.as_os_str().len())
                        .sum::<usize>()
            }
        };
        let cdb = self.cdb_paths.get().map_or(0, |paths| {
            paths.capacity() * std::mem::size_of::<String>()
                + paths.iter().map(String::capacity).sum::<usize>()
        });
        table + cdb
    }

    /// The file (or, for the loose tier, directory) this was opened from.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// Paths of the Starfield component databases this archive holds
    /// (#1571), memoised on the archive: scanning the file table for them is
    /// O(entries) and the answer cannot change for an opened archive.
    pub(crate) fn cdb_paths(&self) -> &[String] {
        self.cdb_paths.get_or_init(|| {
            self.list_files()
                .into_iter()
                .filter(|p| crate::asset_provider::is_materialsbeta_cdb_path(p))
                .map(|p| p.to_owned())
                .collect()
        })
    }
    pub(crate) fn extract(&self, path: &str) -> Result<Vec<u8>, std::io::Error> {
        match &self.backend {
            Backend::Bsa(a) => a.extract(path),
            Backend::Ba2(a) => a.extract(path),
            Backend::Loose(d) => d.extract(path),
        }
    }

    /// [`Self::extract`] for a caller that falls through to another archive
    /// on failure (see [`extract_first`]). `NotFound` is the ordinary "not in
    /// this archive" answer and stays silent; any other error means the entry
    /// is present but unreadable, and is warned once per entry with the
    /// archive path and the reader's own labelled error (#4658).
    pub(crate) fn extract_or_warn(&self, path: &str) -> Option<Vec<u8>> {
        self.or_warn(path, self.extract(path))
    }

    /// TXS-SRC-004 — whether this archive holds `path` as a BA2 DX10 record.
    pub(crate) fn has_dx10_record(&self, path: &str) -> bool {
        matches!(&self.backend, Backend::Ba2(archive) if archive.dx10_layout(path).is_some())
    }

    /// M39 — a texture's floor read (docs/engine/texture-streaming.md §4): a
    /// multi-chunk 2D BA2 DX10 record reads only its last chunk, under the
    /// full-chain header (the registry infers the payload's first level
    /// from its length); a cubemap, a single-chunk record, a BSA or a loose
    /// file reads whole. Warns like [`Self::extract_or_warn`].
    pub(crate) fn extract_texture_floor_or_warn(&self, path: &str) -> Option<Vec<u8>> {
        if let Backend::Ba2(archive) = &self.backend
            && let Some(layout) = archive.dx10_layout(path)
                && let (false, [_, .., last]) = (layout.is_cubemap, layout.chunks.as_slice()) {
                    let read = archive
                        .extract_dx10_mips(path, u32::from(last.start_mip))
                        .map(|(dds, _)| dds);
                    return self.or_warn(path, read);
                }
        self.extract_or_warn(path)
    }

    /// M39 — `path` from chain level `first` down, for a promotion's
    /// re-read: a BA2 DX10 record inflates only the chunks that reach
    /// `first`; anything else reads whole. Warns like
    /// [`Self::extract_or_warn`].
    pub(crate) fn extract_texture_from_or_warn(&self, path: &str, first: u32) -> Option<Vec<u8>> {
        match &self.backend {
            Backend::Ba2(archive) if first > 0 && archive.dx10_layout(path).is_some() => {
                let read = archive.extract_dx10_mips(path, first).map(|(dds, _)| dds);
                self.or_warn(path, read)
            }
            _ => self.extract_or_warn(path),
        }
    }

    /// `NotFound` is silent; any other error is warned once per entry.
    fn or_warn(&self, path: &str, read: Result<Vec<u8>, std::io::Error>) -> Option<Vec<u8>> {
        match read {
            Ok(data) => Some(data),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => {
                let first = self
                    .warned
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(path.to_ascii_lowercase());
                if first {
                    log::warn!(
                        "'{}' is present in '{}' but failed to extract: {} — treating it \
                         as absent from this archive (a lower-precedence copy, if any, \
                         is used instead)",
                        path,
                        self.path,
                        e,
                    );
                }
                None
            }
        }
    }

    /// The decoded size `path` extracts to, from the archive's own index —
    /// see `BsaArchive::declared_size` / `Ba2Archive::declared_size`.
    pub(crate) fn declared_size(&self, path: &str) -> Result<usize, std::io::Error> {
        match &self.backend {
            Backend::Bsa(a) => a.declared_size(path),
            Backend::Ba2(a) => a.declared_size(path),
            Backend::Loose(d) => d.declared_size(path),
        }
    }

    /// Whether `path` is present, without extracting (and decompressing)
    /// it. Both backends answer from their in-memory file table, so this is
    /// a hash lookup — cheap enough for the per-quad availability probe the
    /// baked-LOD band selector runs every reconcile
    /// (`cell_loader::lod_bands`).
    pub(crate) fn contains(&self, path: &str) -> bool {
        match &self.backend {
            Backend::Bsa(a) => a.contains(path),
            Backend::Ba2(a) => a.contains(path),
            Backend::Loose(d) => d.file(path).is_ok(),
        }
    }

    /// Enumerate entry paths (BA2 paths are already lowercase +
    /// backslash-separated, per `Ba2Archive::list_files`). BSA archives
    /// return empty: Starfield's component databases ship only in BA2s,
    /// so a BSA can't carry one. Used by Starfield CDB discovery (#1571).
    pub(crate) fn list_files(&self) -> Vec<&str> {
        match &self.backend {
            Backend::Bsa(_) => Vec::new(),
            Backend::Ba2(a) => a.list_files(),
            Backend::Loose(d) => d.list_files(),
        }
    }

    /// Find an entry by basename only, ignoring its stored folder path,
    /// case-insensitively. Unlike [`Self::list_files`] (deliberately blank
    /// for BSA — see that method's doc), this uses each backend's own real
    /// file table: `BsaArchive::list_files` and `Ba2Archive::list_files`
    /// both return every entry.
    ///
    /// #3555 — exists for exactly one caller, [`is_facegen_tool_path`]'s
    /// fallback in `texture.rs`. A handful of vanilla Oblivion head-part
    /// NIFs author a FaceGen SDK export-tool path instead of the real
    /// archive path; there is no cheap hashed key for "the file with this
    /// name, wherever it actually lives," so this does a full scan. Only
    /// call it on an already-confirmed miss from the normal `contains`/
    /// `extract` fast path — never as a general-purpose lookup.
    pub(crate) fn find_by_basename(&self, path: &str) -> Option<String> {
        let basename = path.rsplit(['\\', '/']).next().unwrap_or(path);
        self.all_paths()
            .into_iter()
            .find(|f| {
                f.rsplit(['\\', '/'])
                    .next()
                    .unwrap_or(f)
                    .eq_ignore_ascii_case(basename)
            })
            .map(str::to_string)
    }

    /// Every entry path this archive actually holds, for either backend.
    ///
    /// Unlike [`Self::list_files`] (deliberately blank for BSA — that
    /// method exists only for Starfield CDB discovery, which is BA2-only),
    /// this is honest for both variants. Factored out of
    /// [`Self::find_by_basename`]'s own lookup; also used by the #3637
    /// shadow-count diagnostic in [`open_with_numeric_siblings`].
    pub(crate) fn all_paths(&self) -> Vec<&str> {
        match &self.backend {
            Backend::Bsa(a) => a.list_files(),
            Backend::Ba2(a) => a.list_files(),
            Backend::Loose(d) => d.list_files(),
        }
    }
}

/// Whether a canonicalised texture path carries a FaceGen SDK
/// export-tool prefix instead of a real Data-relative one.
///
/// #3555 — three vanilla Oblivion head-part NIFs (`earshuman.nif`,
/// `earshighelf.nif`, `earswoodelf.nif`) author their shared ear texture as
/// `facegen\ears\human\EarsHuman.dds` — the FaceGen tool's own internal
/// export path, baked in uncorrected — instead of the archive's real
/// `textures\characters\imperial\earshuman.dds`. Verified against the
/// shipped BSAs directly (not guessed): unlike the `.spt` `trees\` case
/// (#3528), where `trees\` really is a top-level archive folder, there is
/// **no** `facegen\` folder anywhere in Oblivion's archives — rooting or
/// unrooting the prefix can never resolve it. [`TextureProvider`]'s
/// basename fallback is the correct recovery instead.
///
/// Checked on the already-canonicalised key (post [`normalize_texture_path`],
/// which always prepends `textures\` when missing) so it matches regardless
/// of whether the caller's `path` was the raw authored string or an
/// already-canonical one — see the two call sites in `texture.rs`.
pub(crate) fn is_facegen_tool_path(canonical: &str) -> bool {
    let bytes = canonical.as_bytes();
    bytes.len() >= 17 && bytes[..17].eq_ignore_ascii_case(b"textures\\facegen\\")
}

impl byroredux_ui::ScaleformResourceProvider for Archive {
    fn load(&self, path: &str) -> std::io::Result<Option<Vec<u8>>> {
        if self.contains(path) {
            self.extract(path).map(Some)
        } else {
            Ok(None)
        }
    }
}

/// Strip the Bethesda build-server prefix from an asset path.
///
/// Some shipping Bethesda content — most notably the Skyrim Anniversary
/// Edition's "Skyrim HD" trees, plants, and landscape clutter — embeds
/// texture and model paths with the full pipeline-internal prefix
/// `skyrimhd\build\pc\data\textures\…`. The real Bethesda engine
/// resolves these against a `Data\` root by stripping everything up to
/// and including the last `\data\` (or `/data/`) segment in the path.
/// Without that step the BSA lookup misses every affected asset and
/// the renderer falls back to the magenta-checker placeholder — the
/// symptom that prompted this fix on a Markarth grid (juniper, reach
/// branches, driftwood, plus a long tail of landscape clutter).
///
/// Returns `Cow::Borrowed` on the common case (no embedded `\data\`).
/// Case-insensitive on the `data` token; matches `\` or `/` separators
/// on either side (mod-authoring tools sometimes export forward
/// slashes).
pub(crate) fn strip_build_prefix(path: &str) -> std::borrow::Cow<'_, str> {
    let bytes = path.as_bytes();
    // We need at least `\data\X` (7 bytes) to even have a useful strip,
    // and that the strip leaves a non-empty trailer.
    if bytes.len() < 7 {
        return std::borrow::Cow::Borrowed(path);
    }
    // Scan left-to-right for the LAST `\data\` boundary so we tolerate
    // future build-server prefixes that nest a `data\` directory
    // elsewhere in the path. Pre-#945 fix used a hardcoded
    // `skyrimhd\build\pc\data\` strip but that's brittle: AE post-launch
    // patches and Creation Club mods author new prefixes
    // (`fishingrod\data\`, `survivalmode\data\`, etc.) and the engine
    // strips all of them.
    let mut last: Option<usize> = None;
    let mut i = 0;
    while i + 6 <= bytes.len() {
        let l = bytes[i];
        let r = bytes[i + 5];
        if (l == b'\\' || l == b'/')
            && (r == b'\\' || r == b'/')
            && bytes[i + 1..i + 5].eq_ignore_ascii_case(b"data")
        {
            last = Some(i + 6);
        }
        i += 1;
    }
    match last {
        Some(start) if start < bytes.len() => std::borrow::Cow::Owned(path[start..].to_string()),
        _ => std::borrow::Cow::Borrowed(path),
    }
}

/// Normalize a BGSM/BGEM material path into the archive's canonical
/// `materials\…` backslashed form. Four transformations applied in
/// order:
///
/// 1. **Build-pipeline prefix strip**: drop everything up to and
///    including the last `\data\` (or `/data/`) segment. Covers
///    `c:\projects\fallout4\build\pc\data\materials\…` — the form
///    Bethesda authors into vanilla FO4 BGSM file paths (live
///    observation on MedTek Research: 11/12 unique missing-material
///    entries used this form).
/// 2. **Leading `data\` strip**: when the path begins with `data\`
///    or `data/` (no preceding separator), trim that off. Some
///    BGSM template parents author this form (observed:
///    `data\materials\setdressing\metaltrashcan01alpha.bgsm`).
///    `strip_build_prefix` doesn't catch this case because it
///    requires a separator BEFORE `data`.
/// 3. **Forward-slash → backslash**: BA2 archives index with
///    backslashes; some BGSM `root_material_path` fields author
///    with forward slashes (observed: `template/defaulttemplate_wet.bgsm`).
///    Mod-authoring tools and DLC content also mix the two.
/// 4. **Prepend `materials\`**: when the path doesn't already start
///    with `materials\` (after the above strips), add it. BGSM
///    template parents author relative-to-materials-root paths
///    like `template/defaulttemplate_wet.bgsm`; the BA2 index has
///    them at `materials\template\…`.
///
/// Returns `Cow::Borrowed` only on the already-canonical case
/// (starts with `materials\`, no slashes/data/build-prefix). Every
/// authored-non-canonical path returns a single owned allocation.
///
/// See #FO4-D6-NEW (this issue body) for the live `tex.missing`
/// evidence that motivated each of the four transformations.
pub(crate) fn normalize_material_path(path: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    // Step 1 — build-pipeline strip.
    let after_build = strip_build_prefix(path);

    // Step 2 — leading separators and a leading `data\` / `data/` (case-insensitive), the one shared rule
    // (`byroredux_core::paths::strip_data_root`, LMC-AST-005). A borrowed input stays borrowed.
    let after_data: Cow<'_, str> = match after_build {
        Cow::Borrowed(s) => Cow::Borrowed(byroredux_core::paths::strip_data_root(s)),
        Cow::Owned(s) => Cow::Owned(byroredux_core::paths::strip_data_root(&s).to_owned()),
    };

    // Step 3 — forward-slash → backslash. Only allocate when at
    // least one `/` is present.
    let after_sep: Cow<'_, str> = if after_data.contains('/') {
        Cow::Owned(after_data.replace('/', "\\"))
    } else {
        after_data
    };

    // Step 4 — prepend `materials\` if missing. Case-insensitive
    // on the prefix check so `Materials\foo.bgsm` doesn't get
    // double-prefixed.
    let bytes = after_sep.as_bytes();
    let has_materials =
        bytes.len() >= 10 && bytes[..9].eq_ignore_ascii_case(b"materials") && bytes[9] == b'\\';
    if has_materials {
        after_sep
    } else {
        Cow::Owned(format!("materials\\{}", after_sep))
    }
}

/// Normalize a texture path into the archive's canonical
/// `textures\…` backslashed form. Mirrors the BGSM-side
/// [`normalize_material_path`] but is texture-specific.
///
/// Two transformations applied in order:
///
/// 1. **Leading `data\` strip** (case-insensitive): when the path
///    begins with `data\` or `data/`, trim that off. FO4 head NIFs'
///    `BSShaderTextureSet` authors per-NPC FaceGen textures with
///    this form (live observation 2026-05-26 on InstituteBioScience:
///    9 / 10 unique missing-texture entries were
///    `data\textures\actors\character\facecustomization\…\<formid>_d.dds`;
///    the archive stores them at `textures\…` without the `data\`
///    prefix). `strip_build_prefix` does not catch this case because
///    it requires a separator BEFORE `data`.
/// 2. **Prepend `textures\`**: when the path doesn't already start
///    with `textures\` (after the strip above), add it. Bethesda
///    WTHR cloud / CLMT sun / LTEX landscape records all author
///    paths relative to the `textures\` root.
///
/// Returns `Cow::Borrowed` only on the canonical case (starts with
/// `textures\`, no leading `data\` prefix). Every authored-non-
/// canonical path returns a single owned allocation.
///
/// See #468 (the original `textures\` prefix issue) and F1.1 from
/// the 2026-05-26 Fallout symptom sweep (the FaceGen leading-data
/// case).
pub(crate) fn normalize_texture_path(path: &str) -> std::borrow::Cow<'_, str> {
    use std::borrow::Cow;
    // Step 1 — leading separators and a leading `data\` / `data/`, the one shared rule
    // (`byroredux_core::paths::strip_data_root`, LMC-AST-005). Borrows.
    let after_data: Cow<'_, str> = Cow::Borrowed(byroredux_core::paths::strip_data_root(path));

    // Step 2 — prepend `textures\` if missing. Case-insensitive on
    // the first 8 bytes; matches `/` or `\` as the separator after.
    let bytes = after_data.as_bytes();
    let has_prefix = bytes.len() >= 9
        && bytes[..8].eq_ignore_ascii_case(b"textures")
        && (bytes[8] == b'\\' || bytes[8] == b'/');
    if has_prefix {
        after_data
    } else {
        Cow::Owned(format!("textures\\{}", after_data))
    }
}

/// The one canonical form a texture path takes before it is used as either a
/// bindless cache key or a BSA/BA2 lookup key.
///
/// Composition of the two independent canonicalisations that already existed:
/// [`strip_build_prefix`] (drop an *embedded* `\data\` build-server root) and
/// [`normalize_texture_path`] (drop a *leading* `data\`, then guarantee the
/// `textures\` root). Neither subsumes the other — `strip_build_prefix`
/// requires a separator before `data`, so a path that *starts* with `Data\`
/// falls straight through it.
///
/// #3334 — `resolve_texture_view_with_clamp` used to key on
/// `strip_build_prefix` alone while `TextureProvider::extract` looked up
/// through `normalize_texture_path`. Extraction therefore always succeeded,
/// but the key was wrong-shaped: every FNV `WATR.NNAM` authors
/// `Data\Textures\Water\WastelandWaterPotomac.dds`, which the registry's own
/// `normalize_path` then expanded to
/// `textures/data/textures/water/wastelandwaterpotomac.dds` — a duplicate
/// bindless slot and a duplicate GPU upload, and a cache entry the REFR walk
/// could never populate. Routing both through one function makes the two keys
/// agree by construction rather than by two call sites staying in step.
pub(crate) fn canonical_texture_key(path: &str) -> String {
    normalize_texture_path(&strip_build_prefix(path)).into_owned()
}

/// Parse grid coordinates from a "x,y" string.
pub(crate) fn parse_grid_coords(s: &str) -> (i32, i32) {
    let parts: Vec<&str> = s.split(',').collect();
    if parts.len() == 2 {
        let x = parts[0].trim().parse::<i32>().unwrap_or(0);
        let y = parts[1].trim().parse::<i32>().unwrap_or(0);
        (x, y)
    } else {
        log::warn!("Invalid grid format '{}', using (0,0)", s);
        (0, 0)
    }
}

/// Open the requested archive plus any numeric-suffixed siblings.
///
/// FNV ships its base textures across `Fallout - Textures.bsa` and
/// `Fallout - Textures2.bsa`; passing only the first leaves Doc
/// Mitchell's plaster and floor textures resolving to the
/// missing-texture checkerboard placeholder, which compositing with
/// the (correctly loaded) tangent-space normal map produced the
/// "chrome posterized walls" diagnosis chased through R1 / #783 /
/// #784. By auto-loading `<stem>2.bsa` … `<stem>9.bsa` siblings when
/// the explicitly named archive ends in an unsuffixed `.bsa`, FNV's
/// split is transparent.
///
/// Skyrim splits its assets across a **zero-based** numbered series
/// instead — `Skyrim - Textures0.bsa` … `Textures8.bsa`,
/// `Skyrim - Meshes0.bsa` / `Meshes1.bsa`. The distant-LOD pipeline made
/// this load-bearing: the object-LOD atlas (`<world>.objects.dds`) and the
/// per-quad `.btr` terrain diffuse live in `Textures7.bsa`, and the `.btr` /
/// `.bto` meshes in `Meshes1.bsa` — none of which the user passes when they
/// name only the `…0` archive, so distant LOD rendered untextured (M35).
/// So when the named archive ends in `…0` (and the char before the `0` is
/// not itself a digit — i.e. it is the series START, not `…10`), auto-load
/// `…1.bsa` … `…9.bsa`. A non-zero trailing digit (`…2.bsa`, `…3.bsa`) still
/// auto-loads nothing — that path is a user listing each member explicitly,
/// or a mid-series archive we must not re-expand.
///
/// A **two-digit** zero-padded series start (`…01`) auto-loads the same
/// way (`…02` … `…09`). Two shipped titles use it: Starfield, and FO76 —
/// whose `.bto` object-LOD family spans `SeventySix -
/// GeneratedMeshes01.ba2` (1,001 files) and the auto-loaded
/// `GeneratedMeshes02.ba2` sibling (2,055 more, including the whole
/// level-8 band; #4736 census).
///
/// All cases are harmless when a sibling simply doesn't exist (skipped).
///
/// `opened_paths` tracks every archive path (ASCII-lowercased, matching
/// Bethesda's own filesystem case-insensitivity) this pool has already
/// opened, across every call for this pool in the current
/// `build_texture_provider` run. #2584 (SK-D5-LZ4-LOW-01): a user who
/// still explicitly lists every series member (e.g. both `Meshes0.bsa`
/// and `Meshes1.bsa`) would otherwise get `Meshes1.bsa` opened twice —
/// once explicitly, once as the auto-loaded sibling of `Meshes0.bsa` —
/// wasting a directory `HashMap` + file handle and leaving lookup order
/// between the two copies non-deterministic. Checked before both the
/// primary open and each sibling open, per the issue's own suggested fix.
pub(crate) fn open_with_numeric_siblings(
    path: &str,
    kind: &str,
    archives: &mut ArchiveSet,
    opened_paths: &mut HashSet<String>,
) {
    if !mark_opened(path, opened_paths) {
        log::info!(
            "Skipping {} archive '{}' — already opened (explicit re-list of an \
             auto-loaded sibling, or a repeated CLI argument)",
            kind,
            path
        );
        return;
    }
    match Archive::open_shared(path) {
        Ok((a, reused)) => {
            log_opened_archive(kind, path, &a, archives, reused);
            archives.push(a);
        }
        Err(e) => {
            log::warn!("Failed to open {} archive: {}", kind, e);
            return;
        }
    }
    for sibling in numeric_sibling_paths(path) {
        if !std::path::Path::new(&sibling).is_file() {
            continue;
        }
        if !mark_opened(&sibling, opened_paths) {
            log::info!(
                "Skipping sibling {} archive '{}' — already opened",
                kind,
                sibling
            );
            continue;
        }
        match Archive::open_shared(&sibling) {
            Ok((a, reused)) => {
                log_opened_archive(kind, &sibling, &a, archives, reused);
                archives.push(a);
            }
            Err(e) => {
                log::warn!("Failed to open sibling {} archive: {}", kind, e);
            }
        }
    }
}

/// Upper bound on [`shadow_count_cache`]: one entry per distinct (archive,
/// preceding-pool) pair a process has built. A game boots a handful of pools
/// and each provider rebuild repeats them, so this is never approached in
/// practice; past it the cache simply restarts rather than growing.
const SHADOW_COUNT_CACHE_MAX: usize = 512;

fn shadow_count_cache() -> &'static Mutex<HashMap<String, usize>> {
    static CACHE: OnceLock<Mutex<HashMap<String, usize>>> = OnceLock::new();
    CACHE.get_or_init(|| Mutex::new(HashMap::new()))
}

/// Times [`shadow_count_for_open`] actually walked the file tables (not served
/// from the cache) — the observable behind the #5288 cost guarantee.
#[cfg(test)]
pub(crate) static SHADOW_COUNT_WALKS: std::sync::atomic::AtomicUsize =
    std::sync::atomic::AtomicUsize::new(0);

/// #5664 — how many of `new`'s entries an earlier archive in `archives` also
/// carries, memoised per **(archive, the ordered pool that precedes it)**.
///
/// The count is a function of both. #5288 skipped it whenever the shared
/// registry handed back a reused handle, on the reasoning that it "was already
/// reported when this archive was first opened" — true within one pool, but the
/// registry is keyed by path and the mesh, texture and sound pools differ: the
/// `--bsa P` open computed it against the mesh chain, and the `--textures-bsa P`
/// open was then a registry hit that never computed it against the textures
/// chain (Oblivion `DLCShiveringIsles - Textures.bsa`: 0 against meshes, 5
/// against textures). The memo keeps #5288's saving — a rebuild of the same
/// pool in the same order is a cache hit, not an O(entries × archives) walk —
/// while a different pool, or a replaced file (which is never `reused`),
/// recomputes.
pub(crate) fn shadow_count_for_open(new: &Archive, archives: &mut ArchiveSet, reused: bool) -> usize {
    let mut key = String::from(new.path());
    for a in archives.iter() {
        key.push('\0');
        key.push_str(a.path());
    }
    if reused
        && let Some(&n) = shadow_count_cache()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(&key)
        {
            return n;
        }
    #[cfg(test)]
    SHADOW_COUNT_WALKS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let n = archives.count_shadowed(new);
    let mut cache = shadow_count_cache().lock().unwrap_or_else(|e| e.into_inner());
    if cache.len() >= SHADOW_COUNT_CACHE_MAX {
        cache.clear();
    }
    cache.insert(key, n);
    n
}

/// #3637 — the "Opened … archive" log line, upgraded to name how many of
/// the newly-opened archive's entries collide with (and, since later-listed
/// archives win, now override) content already opened earlier in `archives`.
/// Called before the new archive is pushed, so `archives` is exactly "every
/// archive opened before this one" — the precedence group `new` is about to
/// join and start outranking.
///
/// A `reused` handle still reports its count for *this* pool (#5664) — from
/// the memo when the pool was seen before, by a walk when it was not.
pub(crate) fn log_opened_archive(
    kind: &str,
    path: &str,
    new: &Archive,
    archives: &mut ArchiveSet,
    reused: bool,
) {
    let shadow_count = shadow_count_for_open(new, archives, reused);
    let shared = if reused { " (shared handle)" } else { "" };
    if shadow_count > 0 {
        log::info!(
            "Opened {kind} archive: '{path}'{shared} — overrides {shadow_count} entries also \
             present in an earlier-opened {kind} archive (last-listed wins, #3637)"
        );
    } else {
        log::info!("Opened {kind} archive: '{path}'{shared}");
    }
}

/// Case-fold `path` and record it as opened. Returns `true` the first
/// time a given (case-insensitive) path is seen, `false` on every
/// subsequent call for the same path — the de-dup decision
/// [`open_with_numeric_siblings`] gates both its primary and sibling
/// opens on. Split out as a pure `HashSet` operation (#2584) so the
/// de-dup logic itself is unit-testable without needing real archive
/// files on disk — `open_with_numeric_siblings` needs a genuine BSA/BA2
/// file to reach its `Archive::open` calls, but this decision doesn't.
///
/// Case-insensitive comparison matches Bethesda's own filesystem
/// case-insensitivity convention (the same one `numeric_sibling_paths`
/// and this codebase's other path-keyed lookups already follow) — a user
/// typing `"skyrim - meshes1.bsa"` where the auto-loaded sibling computed
/// `"Skyrim - Meshes1.bsa"` must still be recognised as the same archive.
fn mark_opened(path: &str, opened_paths: &mut HashSet<String>) -> bool {
    opened_paths.insert(path.to_ascii_lowercase())
}

/// The numeric-sibling naming rule, re-exported from `byroredux-bsa`.
///
/// Moved out of this module (#launcher P1) so the launcher's install
/// validator can apply the *same* rule when deciding whether an absent
/// `…1.bsa` beside a present `…0.bsa` is a finding. Two implementations of
/// "which archives does this one drag in" would let the validator disagree
/// with the loader, which is worse than having no validator at all.
pub(crate) use byroredux_bsa::numeric_sibling_paths;

#[cfg(test)]
mod tests {
    use super::{extract_first, mark_opened, sniff_magic_from, Archive};
    use std::collections::HashSet;
    use std::io::Read;

    /// #7156 — a listing keeps the first `keep` names in name order and says whether it held
    /// more, whatever the filesystem's order; it holds at most `2 * keep` entries while it streams,
    /// so a directory far larger than the budget left costs the budget, not the directory.
    #[test]
    fn a_listing_keeps_the_first_names_the_budget_allows() {
        let dir = tempfile::tempdir().unwrap();
        for i in (0..300).rev() {
            std::fs::write(dir.path().join(format!("f{i:03}")), b"").unwrap();
        }
        let names = |keep| {
            let (entries, dropped) = super::sorted_entries(dir.path(), keep, |_| {}).unwrap();
            let names: Vec<String> = entries.iter().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            (names, dropped)
        };
        let (first, dropped) = names(10);
        assert_eq!(first, (0..10).map(|i| format!("f{i:03}")).collect::<Vec<_>>());
        assert!(dropped, "290 names were left out");
        let (all, dropped) = names(300);
        assert_eq!(all.len(), 300);
        assert!(!dropped);
        assert_eq!(names(0), (Vec::new(), true), "an exhausted budget keeps nothing and says so");
        let empty = tempfile::tempdir().unwrap();
        let (entries, dropped) = super::sorted_entries(empty.path(), 0, |_| {}).unwrap();
        assert!(entries.is_empty() && !dropped);
    }

    /// #2584 (SK-D5-LZ4-LOW-01) — the exact scenario the issue describes:
    /// a user who explicitly lists every series member. Simulates
    /// `open_with_numeric_siblings` opening `Meshes0.bsa` and
    /// auto-loading its sibling `Meshes1.bsa`, then the user's own
    /// explicit `--bsa "Skyrim - Meshes1.bsa"` argument arriving later —
    /// must be recognised as already opened, not opened a second time.
    #[test]
    fn explicitly_relisted_auto_loaded_sibling_is_recognised_as_already_opened() {
        let mut opened = HashSet::new();
        assert!(
            mark_opened("Skyrim - Meshes0.bsa", &mut opened),
            "the primary archive is new — first call must return true"
        );
        assert!(
            mark_opened("Skyrim - Meshes1.bsa", &mut opened),
            "the auto-loaded sibling is new — first call must return true"
        );
        assert!(
            !mark_opened("Skyrim - Meshes1.bsa", &mut opened),
            "the user's explicit re-list of the same sibling must be recognised \
             as already opened, not opened a second time"
        );
    }

    /// Case-insensitive: Bethesda's own filesystem convention. A user
    /// typing a different case than the auto-computed sibling path must
    /// still be caught by the de-dup check.
    #[test]
    fn mark_opened_is_case_insensitive() {
        let mut opened = HashSet::new();
        assert!(mark_opened("Skyrim - Meshes1.bsa", &mut opened));
        assert!(
            !mark_opened("skyrim - meshes1.bsa", &mut opened),
            "a case-different re-list of the same path must still de-dup"
        );
        assert!(
            !mark_opened("SKYRIM - MESHES1.BSA", &mut opened),
            "case-insensitivity must hold for any case variant, not just lowercase"
        );
    }

    /// Distinct paths — including mid-series digits, which
    /// `numeric_sibling_paths` deliberately does not auto-expand — must
    /// never collide in the de-dup set.
    #[test]
    fn distinct_paths_are_independent() {
        let mut opened = HashSet::new();
        assert!(mark_opened("Skyrim - Meshes1.bsa", &mut opened));
        assert!(mark_opened("Skyrim - Meshes2.bsa", &mut opened));
        assert!(mark_opened("Skyrim - Textures0.bsa", &mut opened));
        assert_eq!(opened.len(), 3);
    }

    /// Wraps a `Read` and counts every byte actually pulled through it —
    /// the "byte-counting reader wrapper" from #2615's completeness
    /// check. Lets the test prove the magic sniff never reads past its
    /// fixed 4-byte window without needing a real multi-GB file on disk.
    struct CountingReader<R> {
        inner: R,
        bytes_read: usize,
    }

    impl<R: Read> Read for CountingReader<R> {
        fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
            let n = self.inner.read(buf)?;
            self.bytes_read += n;
            Ok(n)
        }
    }

    /// Regression: #2615 / SF-D3-03 — pre-fix, `Archive::open` sniffed
    /// the dispatch magic via `std::fs::read`, pulling the ENTIRE file
    /// through before ever looking at the first 4 bytes. A 100 MB
    /// in-memory stand-in (no real file needed — the point is proving
    /// the *reader*, not exercising the filesystem) with a counting
    /// wrapper confirms the fixed-size sniff reads exactly 4 bytes
    /// regardless of how much data follows.
    #[test]
    fn magic_sniff_reads_at_most_four_bytes_from_a_huge_source() {
        let mut source = vec![0x42u8; 100 * 1024 * 1024]; // 100 MB
        source[0..4].copy_from_slice(b"BTDX");
        let mut counting = CountingReader {
            inner: std::io::Cursor::new(&source),
            bytes_read: 0,
        };
        let magic = sniff_magic_from(&mut counting).expect("100 MB source has plenty of bytes");
        assert_eq!(&magic, b"BTDX");
        assert_eq!(
            counting.bytes_read, 4,
            "the magic sniff must read exactly 4 bytes, not the whole 100 MB source"
        );
    }

    /// A source shorter than 4 bytes fails — same "too small" rejection
    /// the pre-fix `data.len() < 4` check enforced, now surfaced as a
    /// bounds-checked `UnexpectedEof` from `read_exact` instead.
    #[test]
    fn magic_sniff_errors_on_a_too_short_source() {
        let source: &[u8] = b"ab";
        assert!(sniff_magic_from(source).is_err());
    }

    /// A one-entry v1 GNRL BA2 at a unique temp path. `packed_size == 0`
    /// stores `payload` raw; non-zero declares it zlib-compressed.
    fn write_one_entry_ba2(tag: &str, name: &str, payload: &[u8], packed: bool) -> String {
        let path =
            std::env::temp_dir().join(format!("byroredux_4658_{tag}_{}.ba2", std::process::id()));
        crate::asset_provider::tests::write_ba2(&path, &[(name, payload, packed)]);
        path.to_string_lossy().into_owned()
    }

    /// #4658 — a present-but-corrupt entry in the higher-precedence archive
    /// falls through to the lower one (the explicit policy), but is now
    /// recorded for a once-per-entry warning instead of being dropped as if
    /// it were missing; a plain `NotFound` stays silent.
    #[test]
    fn corrupt_override_falls_through_and_is_named_once() {
        let entry = r"textures\override.dds";
        let base_path = write_one_entry_ba2("base", entry, b"vanilla bytes", false);
        let over_path = write_one_entry_ba2("over", entry, b"not a zlib stream", true);
        let base = Archive::open(&base_path);
        let over = Archive::open(&over_path);
        let _ = std::fs::remove_file(&base_path);
        let _ = std::fs::remove_file(&over_path);
        let archives = [base.expect("open base"), over.expect("open override")];

        assert!(
            archives[1].extract(entry).is_err(),
            "fixture must be corrupt"
        );
        let got = extract_first(archives.iter().rev(), entry);
        assert_eq!(got.as_deref(), Some(&b"vanilla bytes"[..]));
        assert!(
            archives[1].warned.lock().unwrap().contains(entry),
            "the corrupt override must be recorded for its warning"
        );
        assert!(archives[0].warned.lock().unwrap().is_empty());

        // A second lookup warns no further (one entry, still one record).
        extract_first(archives.iter().rev(), entry);
        assert_eq!(archives[1].warned.lock().unwrap().len(), 1);

        // Absent everywhere: `NotFound` is not a warning.
        assert!(extract_first(archives.iter().rev(), r"textures\absent.dds").is_none());
        assert_eq!(archives[1].warned.lock().unwrap().len(), 1);
        assert!(archives[0].warned.lock().unwrap().is_empty());
    }

    /// #5288 — every provider rebuild (door cover, destination apply,
    /// save-load) used to re-parse every archive's file table. `open_shared`
    /// hands back the handle the previous build already parsed, and only
    /// while the file still has the length and mtime it was opened with.
    #[test]
    fn open_shared_reuses_an_unchanged_archive_and_rereads_a_replaced_one() {
        let entry = r"textures\shared.dds";
        let path = write_one_entry_ba2("shared", entry, b"first contents", false);

        let (first, reused) = Archive::open_shared(&path).expect("first open");
        assert!(!reused, "nothing to reuse on the first open");
        let (second, reused) = Archive::open_shared(&path).expect("second open");
        assert!(reused, "an unchanged archive must come from the registry");
        assert!(
            std::sync::Arc::ptr_eq(&first.inner, &second.inner),
            "reuse must share the opened file table, not copy it"
        );

        // Replaced on disk with different content (and length): the stale
        // handle must not be served.
        let path2 = write_one_entry_ba2("shared", entry, b"replacement bytes, longer", false);
        assert_eq!(path, path2, "fixture rewrites the same path");
        let replacements = super::archive_replacements();
        let (third, reused) = Archive::open_shared(&path).expect("reopen after replace");
        assert!(!reused, "a replaced archive must be re-read");
        // #7144 — and the replacement is counted, for holders that never re-open.
        assert!(super::archive_replacements() > replacements, "a replaced archive moves the count");
        assert_eq!(
            third.extract(entry).expect("extract").as_slice(),
            b"replacement bytes, longer"
        );
        let _ = std::fs::remove_file(&path);
    }

    /// #5663 — a same-length rewrite that restores the mtime (`cp -p`,
    /// `rsync -t --inplace`, `touch -r`) used to pass the (length, mtime) stamp,
    /// so the reused reader returned the old table's view of the new bytes.
    #[cfg(unix)]
    #[test]
    fn open_shared_rereads_a_same_length_rewrite_that_restores_the_mtime() {
        let entry = r"textures\samelen.dds";
        let path = write_one_entry_ba2("samelen", entry, b"aaaaaaaa", false);
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).expect("mtime");

        let (first, reused) = Archive::open_shared(&path).expect("first open");
        assert!(!reused);
        assert_eq!(first.extract(entry).expect("extract").as_slice(), b"aaaaaaaa");

        // Rewrite in place with a payload of the same length, then put the
        // mtime back. The inode is unchanged; only the ctime moved.
        std::thread::sleep(std::time::Duration::from_millis(20));
        let bytes = std::fs::read(&path).expect("read");
        let rewritten: Vec<u8> = bytes
            .windows(8)
            .position(|w| w == b"aaaaaaaa")
            .map(|at| {
                let mut copy = bytes.clone();
                copy[at..at + 8].copy_from_slice(b"bbbbbbbb");
                copy
            })
            .expect("payload present");
        let file = std::fs::OpenOptions::new().write(true).open(&path).expect("open for rewrite");
        std::io::Write::write_all(&mut &file, &rewritten).expect("rewrite in place");
        file.set_modified(mtime).expect("restore mtime");
        drop(file);
        let meta = std::fs::metadata(&path).expect("metadata");
        assert_eq!(meta.len() as usize, rewritten.len(), "same length");
        assert_eq!(meta.modified().expect("mtime"), mtime, "mtime restored");

        let (second, reused) = Archive::open_shared(&path).expect("reopen");
        assert!(!reused, "the ctime moved, so the cached reader must not be reused");
        assert_eq!(second.extract(entry).expect("extract").as_slice(), b"bbbbbbbb");
        let _ = std::fs::remove_file(&path);
    }

    /// #5288 — the Starfield CDB scan of a file table is O(entries); it is
    /// memoised on the archive, so a provider rebuild over the shared handle
    /// does not repeat it.
    #[test]
    fn cdb_paths_are_scanned_once_per_opened_archive() {
        let path = write_one_entry_ba2(
            "cdbscan",
            r"materials\materialsbeta.cdb",
            b"BETH not really a cdb",
            false,
        );
        let archive = Archive::open(&path).expect("open");
        let _ = std::fs::remove_file(&path);

        let first = archive.cdb_paths();
        assert_eq!(first, [r"materials\materialsbeta.cdb".to_string()]);
        let second = archive.cdb_paths();
        assert!(
            std::ptr::eq(first.as_ptr(), second.as_ptr()),
            "the second call must return the memoised scan"
        );
    }
}
