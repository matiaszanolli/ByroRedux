use super::*;

const STATUS: &str = "Name:\tbyroredux\nVmPeak:\t 9000000 kB\nVmHWM:\t  2048 kB\nVmRSS:\t  1024 kB\nVmSwap:\t     4 kB\n";

#[test]
fn status_fields_are_read_in_bytes() {
    let p = ProcessMemory::parse(STATUS).expect("all fields present");
    assert_eq!(p, ProcessMemory { rss: 1024 * 1024, peak_rss: 2048 * 1024, swap: 4 * 1024 });
}

#[test]
fn missing_swap_reads_zero_and_missing_rss_reads_nothing() {
    let no_swap = STATUS.replace("VmSwap:\t     4 kB\n", "");
    assert_eq!(ProcessMemory::parse(&no_swap).map(|p| p.swap), Some(0));
    assert_eq!(ProcessMemory::parse("VmHWM:\t 1 kB\n"), None);
}

#[test]
fn the_live_process_reads_on_linux() {
    if cfg!(target_os = "linux") {
        let p = ProcessMemory::read().expect("/proc/self/status");
        assert!(p.rss > 0 && p.peak_rss >= p.rss, "{p:?}");
    }
}

#[test]
fn every_owner_prints_once_with_its_disposition() {
    let line = MemoryReport::default().line();
    for owner in Owner::ALL {
        let key = format!(" {}_mib=?:{} ", owner.key(), owner.disposition().token());
        assert_eq!(format!("{line} ").matches(&key).count(), 1, "{key} in {line}");
    }
    assert!(line.starts_with("mem: rss_mib=? "), "{line}");
    assert!(line.contains(" unattributed_share=? "), "{line}");
}

#[test]
fn unattributed_is_rss_less_host_owners_and_free_allocator_bytes() {
    let mut report = MemoryReport {
        process: Some(ProcessMemory { rss: 100 * 1024 * 1024, peak_rss: 0, swap: 0 }),
        allocator: Some(AllocatorStats { free: 10 * 1024 * 1024, in_use: 0 }),
        ..Default::default()
    };
    report.set_owner(Owner::PlacedRefs, 30 * 1024 * 1024);
    // Device memory is printed but not taken from RSS.
    report.set_owner(Owner::DeadTextureRoles, 500 * 1024 * 1024);
    assert_eq!(report.unattributed(), Some(60 * 1024 * 1024));
    let line = report.line();
    assert!(line.contains(" unattributed_mib=60.0 unattributed_share=0.600 "), "{line}");
    assert!(line.contains(" placed_refs_mib=30.0:deferrable "), "{line}");
    assert!(line.contains(" dead_texture_roles_mib=500.0:dupdead "), "{line}");
}

#[test]
fn the_allocator_reports_on_glibc() {
    if cfg!(all(target_os = "linux", target_env = "gnu")) {
        let held = vec![0u8; 1 << 20];
        let stats = allocator::stats().expect("mallinfo2 on glibc");
        assert!(stats.in_use >= held.len() as u64, "{stats:?}");
        assert!(allocator::trim().is_some());
    }
}

#[test]
fn a_load_delta_prints_signed_mib_and_unknowns_as_question_marks() {
    let start = MemoryMark { rss: Some(100 * 1024 * 1024), vram: None };
    let end = MemoryMark { rss: Some(90 * 1024 * 1024), vram: Some(1024 * 1024) };
    assert_eq!(
        end.delta_since(start),
        "rss_mib=90.0 rss_delta_mib=-10.0 vram_mib=1.0 vram_delta_mib=?"
    );
}
