//! A plugin's bytes mapped from its file and released behind the record walk (Memory Residency PRD MRS-IDX-008).
//!
//! A parse reads a plugin once, front to back. Read into a `Vec`, the whole file stayed resident until the walk ended,
//! so a parse's peak was the index it builds plus about the file's size. Mapped, the pages a walk has passed are handed
//! back as it goes (`MADV_DONTNEED`), and a parse holds about one step of the file at a time. The pages stay in the page
//! cache, so a walker that reads a passed range again (a parent record's sub-records, borrowed before its children were
//! walked) takes a fault, not a disk read, and reads the same bytes.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// What a release is rounded to: a multiple of every page size of the engine's targets (4 KiB, and 16 KiB on some
/// arm64 kernels), so a release never asks for part of a page.
const RELEASE_GRANULE: usize = 64 * 1024;
/// The largest step a walk passes before it releases what it passed.
const MAX_RELEASE_STEP: usize = 8 * 1024 * 1024;

/// A plugin file mapped read-only, whose passed pages a walk releases ([`super::EsmReader::over_file`]).
pub struct PluginFile {
    map: memmap2::Mmap,
    path: Arc<PathBuf>,
    /// How far a walk reads before it releases: a sixteenth of the file, within one granule and
    /// [`MAX_RELEASE_STEP`], so the resident part of the file stays a small share of it at every size.
    step: usize,
}

impl std::fmt::Debug for PluginFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginFile").field("path", &self.path).field("len", &self.map.len()).finish()
    }
}

impl PluginFile {
    /// Map the plugin at `path`.
    pub fn open(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref();
        let file = File::open(path)?;
        // SAFETY: the map is read-only and the engine never writes a plugin. The bytes a slice of it reads can change
        // only if another process writes the file while the session loads it, and a truncation then faults the reading
        // thread (SIGBUS) instead of handing it short data; a mod manager that replaces a plugin writes a new file and
        // renames it, which leaves this mapping on the old one.
        let map = unsafe { memmap2::Mmap::map(&file)? };
        // Read-ahead suits a front-to-back walk; a refusal only loses the hint.
        #[cfg(unix)]
        let _ = map.advise(memmap2::Advice::Sequential);
        let step = (map.len() / 16).clamp(RELEASE_GRANULE, MAX_RELEASE_STEP) / RELEASE_GRANULE * RELEASE_GRANULE;
        Ok(Self { map, path: Arc::new(path.to_path_buf()), step })
    }

    /// The file's bytes.
    pub fn bytes(&self) -> &[u8] {
        &self.map
    }

    pub fn len(&self) -> usize {
        self.map.len()
    }

    pub fn is_empty(&self) -> bool {
        self.map.is_empty()
    }

    /// The file this maps, as the locator's decoder reads it again ([`super::cell::PluginSource::File`]).
    pub fn path(&self) -> &Arc<PathBuf> {
        &self.path
    }

    /// How far a walk reads past its last release before it releases again.
    pub(crate) fn release_step(&self) -> usize {
        self.step
    }

    /// Release the mapped pages from `from`, a mark this returned before (or 0), up to the last granule boundary at or
    /// before `to`, and return that boundary as the next mark. Nothing is released past `to`, so the record a walk is
    /// reading stays mapped. A kernel that refuses the advice leaves the pages resident; nothing else changes.
    pub(crate) fn release(&self, from: usize, to: usize) -> usize {
        let end = to.min(self.map.len()) / RELEASE_GRANULE * RELEASE_GRANULE;
        if end <= from {
            return from;
        }
        #[cfg(unix)]
        // SAFETY: `MADV_DONTNEED` drops this process's mapping of the pages, not their contents. memmap2 maps a
        // read-only file `MAP_SHARED`, so a later read of the range — a slice a walker still borrows included — faults
        // the same file bytes back in from the page cache. The map is never written, so no private copy of a page
        // exists for the advice to discard. `from` is a granule boundary (0 or a mark this returned) and `end` one at
        // or below the map's length, so the range is page-aligned and in bounds.
        unsafe {
            let _ = self.map.unchecked_advise_range(memmap2::UncheckedAdvice::DontNeed, from, end - from);
        }
        end
    }

    /// Visit the file's bytes in order, one step at a time, releasing each step once it is visited: for a pass over the
    /// whole file that is not a record walk (the content hash, LMC-ID-007).
    pub fn read_through(&self, mut visit: impl FnMut(&[u8])) {
        let mut mark = 0;
        let mut end = 0;
        for chunk in self.bytes().chunks(self.step) {
            visit(chunk);
            end += chunk.len();
            mark = self.release(mark, end);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn file_of(bytes: &[u8]) -> tempfile::NamedTempFile {
        let mut file = tempfile::NamedTempFile::new().expect("temp file");
        file.write_all(bytes).expect("write temp file");
        file.flush().expect("flush temp file");
        file
    }

    /// The resident bytes of the mapping that starts at `start`, from `/proc/self/smaps`.
    #[cfg(target_os = "linux")]
    fn resident_bytes(start: *const u8) -> usize {
        let smaps = std::fs::read_to_string("/proc/self/smaps").expect("read smaps");
        let start = format!("{:x}-", start as usize);
        let mut lines = smaps.lines().skip_while(|line| !line.starts_with(&start));
        lines.next().expect("the mapping is listed");
        let rss = lines.find(|line| line.starts_with("Rss:")).expect("the mapping has an Rss line");
        let kib: usize = rss.split_whitespace().nth(1).and_then(|n| n.parse().ok()).expect("Rss in kB");
        kib * 1024
    }

    #[test]
    fn a_mapped_file_reads_as_the_file() {
        let bytes: Vec<u8> = (0..300_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let file = file_of(&bytes);
        let mapped = PluginFile::open(file.path()).expect("map");
        assert_eq!(mapped.bytes(), &bytes[..]);
        assert_eq!(mapped.path().as_path(), file.path());
        let mut visited = Vec::new();
        mapped.read_through(|chunk| visited.extend_from_slice(chunk));
        assert_eq!(visited, bytes, "a pass visits every byte once, in order");
        // A passed range reads the same after its release.
        assert_eq!(mapped.bytes(), &bytes[..]);
    }

    #[test]
    fn an_empty_file_maps_to_no_bytes() {
        let file = file_of(&[]);
        let mapped = PluginFile::open(file.path()).expect("map an empty file");
        assert!(mapped.is_empty());
        mapped.read_through(|_| panic!("an empty file has nothing to visit"));
        assert_eq!(mapped.release(0, 10), 0);
    }

    #[test]
    fn a_release_stops_at_the_granule_at_or_before_its_end() {
        let file = file_of(&vec![1u8; 5 * RELEASE_GRANULE + 100]);
        let mapped = PluginFile::open(file.path()).expect("map");
        assert_eq!(mapped.release(0, RELEASE_GRANULE - 1), 0, "less than a granule releases nothing");
        assert_eq!(mapped.release(0, 2 * RELEASE_GRANULE + 5), 2 * RELEASE_GRANULE);
        assert_eq!(mapped.release(2 * RELEASE_GRANULE, usize::MAX), 5 * RELEASE_GRANULE, "never past the map");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn a_pass_leaves_at_most_a_step_of_the_file_resident() {
        let len = 8 * 1024 * 1024;
        let file = file_of(&vec![3u8; len]);
        let mapped = PluginFile::open(file.path()).expect("map");
        let touched: u64 = mapped.bytes().iter().step_by(4096).map(|&b| b as u64).sum();
        assert_eq!(touched, 3 * (len / 4096) as u64);
        assert!(resident_bytes(mapped.bytes().as_ptr()) > len / 2, "reading the map makes it resident");
        mapped.release(0, len);
        assert_eq!(resident_bytes(mapped.bytes().as_ptr()), 0, "a release drops what it covers");

        let mut sum = 0u64;
        mapped.read_through(|chunk| sum += chunk.iter().map(|&b| b as u64).sum::<u64>());
        assert_eq!(sum, 3 * len as u64);
        let resident = resident_bytes(mapped.bytes().as_ptr());
        assert!(resident <= mapped.release_step(), "{resident} bytes resident after a pass, step {}", mapped.release_step());
    }
}
