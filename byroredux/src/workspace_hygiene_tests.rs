//! #3746 (TD8-2026-08-30-01) — self-enforcing companion to the
//! `.gitignore` rule added alongside it. The `.gitignore` entry
//! (`crates/*/examples/_tmp_*`) stops a *fresh* scratch probe from ever
//! reaching `git add`, but it can't catch one that was force-added
//! (`git add -f`) or that predates the rule reappearing after a revert.
//! This test scans the actual on-disk tree the same way `cargo
//! build --examples` would discover targets, independent of git, so it
//! also holds for a tarball checkout with no `.git` directory at all.
//!
//! #3150/#3746 swept 98 accumulated `_tmp_*` probes tree-wide
//! (2026-09-02); this is what keeps that count at zero going forward.

/// Recursively collect every `examples/tmp_*` / `examples/_tmp_*` path
/// under `dir` (#5114 — the bare `tmp_` spelling used to slip past the
/// `_tmp_`-only match).
fn collect_tmp_examples(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        // A workspace with no `examples/` directory at all (most crates)
        // is not an error — nothing to scan.
        return;
    };
    for entry in entries {
        let path = entry.expect("workspace hygiene guard: unreadable dir entry").path();
        if path.is_dir() {
            collect_tmp_examples(&path, out);
            continue;
        }
        let is_tmp_probe = path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| {
                (name.starts_with("_tmp_") || name.starts_with("tmp_")) && name.ends_with(".rs")
            });
        if is_tmp_probe {
            out.push(path);
        }
    }
}

/// #5114 — collect every example file whose leading `//!` module doc
/// self-describes it as disposable. Three `tmp_fo4_d4_*` probes were
/// routed to issue reports three times (09-14, 09-16, 09-21) while no
/// tech-debt sweep picked them up, because the filename guard only
/// matched `_tmp_`; eleven committed examples said some variant of
/// "Throwaway" / "One-off" / "TEMP … not for commit" in plain text and
/// stayed. A self-description is the machine-readable half of the rule
/// the `.gitignore` entry and `collect_tmp_examples` enforce by name.
fn collect_self_described_disposable_examples(
    dir: &std::path::Path,
    out: &mut Vec<std::path::PathBuf>,
) {
    // Matched as the *start* of a doc line (`//! Throwaway …`), per the
    // audit's regex — prose that merely mentions the words mid-sentence
    // ("hundreds of one-off values", spt_tail.rs) is describing data, not
    // the file, and must not trip the guard.
    //
    // #5475 / #5330 — the marker list is the class, not the commit: the
    // M42 `cond_dump.rs` probe landed as `//! TEMP:` and three census
    // examples as `//! Scratch:` while the guard only knew "temp
    // scratch" (one phrase). "temp:" / "temp " / "scratch" cover the
    // spellings that have actually shipped; a word merely *containing*
    // them ("temporal") does not match — every entry is a prefix of the
    // trimmed doc text, so "temporal" fails "temp " (no space) and
    // "temp:" (no colon).
    const LINE_START_MARKERS: &[&str] = &[
        "throwaway",
        "one-off",
        "temp scratch",
        "temp:",
        "temp ",
        "scratch",
    ];
    // Stronger than anything the audit named — the file itself says it
    // never belonged in the tree — so it matches anywhere in the doc.
    const ANYWHERE_MARKERS: &[&str] = &["not for commit"];
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry.expect("workspace hygiene guard: unreadable dir entry").path();
        if path.is_dir() {
            collect_self_described_disposable_examples(&path, out);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        let Ok(contents) = std::fs::read_to_string(&path) else {
            continue;
        };
        // The leading `//!` block only: a keeper that cites a deleted
        // throwaway in a later comment (provenance notes, historic
        // framing) is not self-describing.
        let flagged = contents
            .lines()
            .take_while(|line| line.starts_with("//!"))
            .any(|line| {
                let text = line
                    .trim_start_matches("//!")
                    .trim_start()
                    .to_lowercase();
                LINE_START_MARKERS.iter().any(|m| text.starts_with(m))
                    || ANYWHERE_MARKERS.iter().any(|m| text.contains(m))
            });
        if flagged {
            out.push(path);
        }
    }
}

/// Visit every `.rs` file under `dir` with its contents, skipping `target/`
/// (generated + vendored sources — build scripts, proc-macro expansions —
/// that dwarf the real tree by orders of magnitude) and `.git/`.
fn visit_workspace_rs_files(dir: &std::path::Path, visit: &mut dyn FnMut(&std::path::Path, &str)) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry
            .expect("workspace hygiene scan: unreadable dir entry")
            .path();
        if path.is_dir() {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // `third_party` holds vendored upstream code (the patched `ruffle_core`, #6665): its
            // conventions are upstream's, not this workspace's.
            if name == "target" || name == ".git" || name == "third_party" {
                continue;
            }
            visit_workspace_rs_files(&path, visit);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("rs") {
            continue;
        }
        if let Ok(contents) = std::fs::read_to_string(&path) {
            visit(&path, &contents);
        }
    }
}

/// #6522 — the one "bin + every crate + every tool" root walk the workspace-wide
/// scans share: the binary's `src`, then each `crates/*` and `tools/*` member
/// (vendored `nifskope` excluded). `whole_crate` visits the member directory
/// itself (its `tests/`, `examples/` and `benches/` too, for the scans whose idiom
/// had fixture copies); otherwise only its `src`. Enumerated from the manifest
/// outward, so a new crate or tool is covered without widening a list, and a
/// directory that is not a crate (no `src`) drops out.
fn production_scan_roots(whole_crate: bool) -> Vec<std::path::PathBuf> {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut roots = vec![manifest.join("src")];
    for group in ["../crates", "../tools"] {
        let Ok(entries) = std::fs::read_dir(manifest.join(group)) else {
            continue;
        };
        let mut members: Vec<_> = entries
            .flatten()
            .map(|entry| entry.path())
            .filter(|path| path.is_dir() && path.file_name().is_some_and(|n| n != "nifskope"))
            .filter(|path| path.join("src").is_dir())
            .collect();
        members.sort();
        for member in members {
            roots.push(if whole_crate { member } else { member.join("src") });
        }
    }
    roots
}

#[test]
fn the_shared_scan_roots_cover_the_bin_every_crate_and_every_tool() {
    // #6522 — five scans claimed workspace-wide coverage while walking `crates/` only.
    let roots: Vec<String> = production_scan_roots(false)
        .iter()
        .map(|root| root.to_string_lossy().replace('\\', "/"))
        .collect();
    for needle in ["/src", "crates/core/src", "tools/byro-dbg/src", "tools/texture-upscale/src"] {
        assert!(
            roots.iter().any(|root| root.ends_with(needle)),
            "production_scan_roots(false) lacks `{needle}`: {roots:?}"
        );
    }
    assert!(
        !roots.iter().any(|root| root.contains("nifskope")),
        "the vendored nifskope tree is out of scope: {roots:?}"
    );
    let whole = production_scan_roots(true);
    assert!(
        whole.iter().any(|root| root.ends_with("tools/byro-dbg")),
        "whole-crate roots visit the member directory itself: {whole:?}"
    );
}

/// Whether `path` is test-only source (`*_tests.rs`, `tests.rs`, anything under `tests/`),
/// which the production-code scans skip: fixtures may spell an idiom out on purpose.
fn is_test_source(path: &std::path::Path) -> bool {
    let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
    name.ends_with("_tests.rs")
        || name == "tests.rs"
        || path.components().any(|c| c.as_os_str() == "tests")
}

/// #3749 (TD9-2026-08-30-01) — collect every source file line whose bare
/// `#[ignore]` (no `= "reason"`) makes a gated test's skip condition
/// undiscoverable without reading the function body. Only exact
/// `#[ignore]` attribute lines count — doc-comment prose that merely
/// *mentions* `` `#[ignore]` `` (there are ~20 of these, explaining the
/// convention to a reader) is deliberately excluded by requiring the
/// trimmed line to equal the attribute token itself, not just contain it.
fn collect_bare_ignores(dir: &std::path::Path, out: &mut Vec<(std::path::PathBuf, usize)>) {
    visit_workspace_rs_files(dir, &mut |path, contents| {
        for (idx, line) in contents.lines().enumerate() {
            if line.trim() == "#[ignore]" {
                out.push((path.to_path_buf(), idx + 1));
            }
        }
    });
}

/// #4766 (TD9-2026-09-22-01) — collect every `#[test]` attribute line that
/// follows another `#[test]` with only comments, blank lines or other
/// attributes in between. That shape is what a new test inserted *between*
/// an existing test's attribute and its `fn` produces: the new function
/// gets two `#[test]`s (harmless) and the old one loses its attribute and
/// silently leaves the test registry. rustc only warns
/// (`duplicate_macro_attributes`), and the CI clippy gate never builds
/// `#[cfg(test)]` code.
fn collect_stacked_test_attributes(
    dir: &std::path::Path,
    out: &mut Vec<(std::path::PathBuf, usize)>,
) {
    visit_workspace_rs_files(dir, &mut |path, contents| {
        let mut open_test_attribute = false;
        for (idx, line) in contents.lines().enumerate() {
            let line = line.trim();
            if line == "#[test]" {
                if open_test_attribute {
                    out.push((path.to_path_buf(), idx + 1));
                }
                open_test_attribute = true;
            } else if !(line.is_empty() || line.starts_with("//") || line.starts_with("#[")) {
                open_test_attribute = false;
            }
        }
    });
}

#[test]
fn no_test_attribute_is_stacked_on_another() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut found = Vec::new();
    collect_stacked_test_attributes(&manifest.join(".."), &mut found);
    assert!(
        found.is_empty(),
        "found {} `#[test]` attribute(s) stacked on another `#[test]` — the \
         function that lost its attribute is no longer a test (#4766):\n{}",
        found.len(),
        found
            .iter()
            .map(|(p, line)| format!("{}:{line}", p.display()))
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// #3749 — the fix *is* the test: TD9-2026-08-30-01 found 80% of
/// `#[ignore]`d tests carried no machine-readable reason, which had
/// already produced two wrong audit baselines (#3440, #3456) built by
/// someone who couldn't tell "environment-dependent bench" from "needs
/// Starfield's 9 GB CDB on disk" without opening every function body.
/// 138 bare sites across 27 files were converted to `#[ignore = "..."]`
/// in the fix commit; this scan is what keeps that count at zero for
/// every `#[ignore]` added after it, workspace-wide.
#[test]
fn every_ignore_attribute_carries_a_reason() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest.join("..");

    let mut found = Vec::new();
    collect_bare_ignores(&workspace_root, &mut found);

    assert!(
        found.is_empty(),
        "found {} bare `#[ignore]` attribute(s) with no reason string — \
         give each one `#[ignore = \"needs <GAME> game data on disk\"]` (or \
         whatever the true skip condition is; see the ~20 existing reason \
         strings for the established phrasing) so a reader — or an audit \
         building a baseline from `--ignored` output — doesn't have to open \
         the function body to learn why it's gated (#3749):\n{}",
        found.len(),
        found
            .iter()
            .map(|(p, line)| format!("{}:{line}", p.display()))
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// 1-based lines of `#[allow(clippy::…)]` attributes in `source` that carry no
/// reason comment (#5622): none trailing the attribute, none on the contiguous
/// comment / attribute lines above it, and none within the three lines below.
/// A bare `too_many_arguments` allow hides whether the signature is a deliberate
/// Vulkan / FFI shape or a parameter struct somebody skipped.
fn bare_clippy_allows(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().collect();
    // The audit's standard (#5622): any comment line counts, a doc comment included — 64
    // of the 94 `too_many_arguments` allows lean on the item's own docs to explain the
    // signature.
    let is_comment = |line: &str| line.trim_start().starts_with("//");
    let mut bare = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if !line.trim_start().starts_with("#[allow(clippy::") {
            continue;
        }
        let mut reasoned = line.contains("//");
        let mut above = at;
        while !reasoned && above > 0 {
            let previous = lines[above - 1].trim_start();
            if !(previous.starts_with("//") || previous.starts_with("#[")) {
                break;
            }
            reasoned = is_comment(previous);
            above -= 1;
        }
        reasoned |= lines[at + 1..lines.len().min(at + 4)].iter().any(|next| is_comment(next));
        if !reasoned {
            bare.push(at + 1);
        }
    }
    bare
}

#[test]
fn every_clippy_allow_carries_a_reason() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut offenders = Vec::new();
    visit_workspace_rs_files(&manifest.join(".."), &mut |path, contents| {
        // Vendored third-party tooling is not ours to annotate.
        if path.components().any(|part| part.as_os_str() == "nifskope") {
            return;
        }
        for line in bare_clippy_allows(contents) {
            offenders.push(format!("{}:{line}", path.display()));
        }
    });
    assert!(
        offenders.is_empty(),
        "{} `#[allow(clippy::…)]` attribute(s) with no reason comment — add a trailing \
         `// why` (or fold a long argument list into a parameter struct) so a reader can \
         tell a deliberate signature from a skipped refactor (#5622):\n{}",
        offenders.len(),
        offenders.join("\n"),
    );
}

#[test]
fn bare_clippy_allow_scanner_reads_the_comment_placements() {
    let trailing = "#[allow(clippy::too_many_arguments)] // why\nfn a() {}";
    let above = "// why\n#[allow(clippy::too_many_arguments)]\nfn a() {}";
    let stacked = "// why\n#[inline]\n#[allow(clippy::too_many_arguments)]\nfn a() {}";
    let below = "#[allow(clippy::manual_clamp)]\n// why\nlet x = 1;";
    let bare = "fn a() {}\n\n#[allow(clippy::too_many_arguments)]\nfn b() {}";
    let doc_only = "/// docs\n#[allow(clippy::too_many_arguments)]\nfn b() {}";
    for reasoned in [trailing, above, stacked, below] {
        assert!(bare_clippy_allows(reasoned).is_empty(), "{reasoned}");
    }
    assert_eq!(bare_clippy_allows(bare), vec![3]);
    assert!(bare_clippy_allows(doc_only).is_empty(), "the item's own docs are a reason");
}

/// #3746 — every `crates/*/examples/` directory in the workspace, plus
/// `byroredux/examples` (none exist there today, but a future one should
/// be covered automatically rather than needing this test widened).
/// Enumerated the same way `discover_scan_roots` in
/// `save_io/registry_completeness_tests.rs` discovers `src/` roots — from
/// the manifest directory outward, not a hand-maintained list.
fn hygiene_scan_roots() -> Vec<std::path::PathBuf> {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_crates = manifest.join("../crates");

    let mut roots = vec![manifest.join("examples")];
    let entries = std::fs::read_dir(&workspace_crates).unwrap_or_else(|e| {
        panic!(
            "workspace hygiene guard can't read {} ({e}); the workspace \
             crates/ directory moved.",
            workspace_crates.display()
        )
    });
    for entry in entries {
        let path = entry.expect("workspace hygiene guard: unreadable crates/ entry").path();
        if path.is_dir() {
            roots.push(path.join("examples"));
        }
    }
    roots
}

#[test]
fn no_tmp_scratch_examples_are_committed() {
    let mut found = Vec::new();
    for root in hygiene_scan_roots() {
        collect_tmp_examples(&root, &mut found);
    }

    assert!(
        found.is_empty(),
        "found {} committed `tmp_*`/`_tmp_*` scratch example(s), which \
         #3150/#3746 swept to zero — either delete them or, if genuinely \
         worth keeping, drop the `_tmp_` prefix and give them a real \
         documented purpose (see watr_wind_census.rs / esm_dim8_bench.rs / \
         sf_smoke.rs):\n{}",
        found.len(),
        found
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// #5114 — the module-doc half of the probe guard. `dump_bgsm.rs`,
/// `roof_probe.rs` and friends predate the `_tmp_` filename rule and
/// announced their own disposability in their first doc lines; the
/// filename guard could never see them.
#[test]
fn no_committed_example_self_describes_as_disposable() {
    let mut found = Vec::new();
    for root in hygiene_scan_roots() {
        collect_self_described_disposable_examples(&root, &mut found);
    }

    assert!(
        found.is_empty(),
        "found {} committed example(s) whose module doc self-describes as \
         throwaway / one-off / TEMP / Scratch / \"not for commit\" — either \
         delete them or give them a real documented purpose like \
         watr_wind_census.rs (a probe that states what it measures and \
         why it stays), and drop the self-description (#5114, #5475):\n{}",
        found.len(),
        found
            .iter()
            .map(|p| p.display().to_string())
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// #5475 / #5330 — the classifier knows the marker spellings that have
/// actually shipped (`//! TEMP:`, `//! Scratch:`), not just the one
/// phrase the #5114 guard debuted with, and still leaves prose that
/// merely contains a marker word ("temporal", a cited historic doc)
/// alone. Fixture lives in a process-temp dir — the guard's other tests
/// scan the real tree, which cannot contain the flagged shapes (their
/// own assertions forbid it).
#[test]
fn disposable_example_classifier_knows_the_shipped_marker_spellings() {
    let root = std::env::temp_dir().join(format!(
        "byro-hygiene-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .expect("clock")
            .as_nanos()
    ));
    std::fs::create_dir_all(&root).expect("temp fixture dir");
    let write = |name: &str, doc: &str| {
        std::fs::write(root.join(name), format!("{doc}\nfn main() {{}}\n"))
            .expect("temp fixture file")
    };
    write("temp_colon.rs", "//! TEMP: dump one PACK's conditions.");
    write("scratch.rs", "//! Scratch: dump every NiAlphaProperty.");
    write("temp_word.rs", "//! One-off probe with a temp scratch prefix.");
    write("keeper.rs", "//! Census of XCLW heights; kept for WATAL follow-ups.");
    // A keeper whose LATER comment cites the historic marker wording —
    // only the leading `//!` block is scanned.
    write(
        "provenance.rs",
        "//! Census probe; the payload above is the point.\n//! (The old doc said \"Scratch:\" — provenance note only.)\nfn main() {}",
    );

    let mut found = Vec::new();
    collect_self_described_disposable_examples(&root, &mut found);
    let mut names: Vec<String> = found
        .iter()
        .map(|p| p.file_name().unwrap_or_default().to_string_lossy().into_owned())
        .collect();
    names.sort();

    // Drop the trailing-slash root naming variance by comparing basenames.
    assert_eq!(
        names,
        vec![
            "scratch.rs".to_string(),
            "temp_colon.rs".to_string(),
            "temp_word.rs".to_string(),
        ],
        "TEMP:/Scratch:/temp-scratch doc lines must flag; prose and \
         provenance notes must not (#5475/#5330)"
    );

    std::fs::remove_dir_all(&root).expect("temp fixture cleanup");
}

/// #5470 — no string literal embeds a run of 6+ spaces. A Rust `"…\⏎
///    …"` continuation strips the newline and the leading whitespace,
/// but prose literals were authored (or re-flowed) as one physical line
/// with the continuation's indentation left inside — rendered text
/// reading `stamped onto loaded              exterior cell roots`. The
/// sweep collapsed every prose run; this gate keeps the class out.
///
/// Exemptions, each a real shape this scan must not touch:
/// - content containing `\n` — source-scan needles, whose spaces match
///   aligned code (`.find("pub fn new(\n        buffer: …")`);
/// - literals on a `.contains(` / `.find(` line — output-matching
///   needles against rendered or aligned text;
/// - the aligned-table files below — column-aligned help/output tables
///   where the run IS the formatting (the audit's `display.rs` /
///   `nif_stats.rs` / `probe_form.rs` trio, plus the same shape
///   elsewhere).
#[test]
fn no_string_literal_embeds_a_space_run() {
    let exempt: Vec<std::path::PathBuf> = [
        "tools/byro-dbg/src/display.rs",
        "crates/nif/examples/nif_stats.rs",
        "crates/plugin/examples/probe_form.rs",
        "byroredux/src/commands/assets.rs",
        "byroredux/src/commands/scene.rs",
        "byroredux/src/commands/world_info.rs",
        "byroredux/src/commands/view.rs",
        "byroredux/src/commands/depth.rs",
        "byroredux/src/commands_tests.rs",
        "byroredux/src/sf_smoke.rs",
        "crates/renderer/src/vulkan/groundcover.rs",
        "crates/renderer/src/vulkan/groundcover/construct.rs",
        "crates/nif/examples/ambient_light_census.rs",
        "crates/nif/examples/d5_coverage.rs",
        "crates/nif/examples/import_probe.rs",
        "crates/plugin/examples/dump_navmesh.rs",
        "crates/plugin/examples/obl_info_probe.rs",
        "crates/plugin/examples/sf_smoke.rs",
        "crates/scripting/examples/mq101_conformance/fragments.rs",
        "crates/scripting/examples/mq101_conformance/report.rs",
        "crates/scripting/examples/quest_fragment_populate.rs",
        "tools/byro-detect/src/main.rs",
        "tools/byro-launcher/src/main.rs",
    ]
    .iter()
    .map(|rel| {
        // Canonicalise: `visit` receives `..`-free paths from the walks,
        // and a textual `byroredux/../byroredux/...` never compares equal.
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join(rel)
            .canonicalize()
            .unwrap_or_else(|_| std::path::PathBuf::from(rel))
    })
    .collect();

    let mut offenders: Vec<String> = Vec::new();
    let mut visit = |path: &std::path::Path, contents: &str| {
        // Both sides canonicalised: the walks build `..`-bearing paths
        // (`byroredux/../crates/…`), which never compare equal textually.
        let Ok(path) = path.canonicalize() else {
            return;
        };
        if exempt.contains(&path) {
            return;
        }
        for (index, line) in contents.lines().enumerate() {
            if line.contains(".contains(\"") || line.contains(".find(\"") {
                continue;
            }
            for span in string_literal_spans(line) {
                if span.contains("\\n") || span.starts_with(' ') {
                    continue;
                }
                if let Some(start) = embedded_space_run(&span) {
                    offenders.push(format!(
                        "{}:{}: …{}…",
                        path.display(),
                        index + 1,
                        &span[start.0..start.1],
                    ));
                }
            }
        }
    };
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    visit_workspace_rs_files(&manifest.join("src"), &mut visit);
    visit_workspace_rs_files(&manifest.join("examples"), &mut visit);
    visit_workspace_rs_files(&manifest.join("tests"), &mut visit);
    for root in [
        manifest.join("../crates"),
        manifest.join("../tools"),
    ] {
        let Ok(entries) = std::fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                visit_workspace_rs_files(&path, &mut visit);
            } else if path.extension().and_then(|e| e.to_str()) == Some("rs")
                && let Ok(contents) = std::fs::read_to_string(&path) {
                    visit(&path, &contents);
                }
        }
    }

    assert!(
        offenders.is_empty(),
        "found {} string literal(s) embedding a run of 6+ spaces — the \
         collapsed-continuation shape of #5470. Re-wrap the literal with a \
         backslash line continuation; if the run is column-aligned table \
         formatting, extend the exemption list with the file and a one-line \
         reason:\n{}",
        offenders.len(),
        offenders.join("\n"),
    );
}

/// Byte range of a run of 6+ spaces with a non-space on both sides,
/// inside one string-literal body. `None` when no such run exists.
fn embedded_space_run(span: &str) -> Option<(usize, usize)> {
    let bytes = span.as_bytes();
    let mut run_start = None;
    for (i, byte) in bytes.iter().enumerate() {
        if *byte == b' ' {
            if run_start.is_none() {
                run_start = Some(i);
            }
        } else if let Some(start) = run_start {
            if i - start >= 6 && start > 0 {
                return Some((start, i));
            }
            run_start = None;
        }
    }
    None
}

/// The double-quoted spans of one source line. Single-file helper for
/// [`no_string_literal_embeds_a_space_run`] — no escape handling beyond
/// a closing quote, which no scanned literal pairs mid-span.
fn string_literal_spans(line: &str) -> Vec<String> {
    let mut spans = Vec::new();
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            if let Some(end) = line[i + 1..].find('"') {
                spans.push(line[i + 1..i + 1 + end].to_string());
                i += end + 2;
                continue;
            }
            break;
        }
        i += 1;
    }
    spans
}

/// #3869 — every mention of the deleted render-time `Material::classify_pbr`
/// must be framed as historic.
///
/// PBR resolves once at the parse-time `translate_material` boundary; the
/// per-draw classifier was removed in the NIFAL refactor and the live
/// symbol is the free function `classify_pbr_keyword`. A doc that says the
/// classifier "is shared with `Material::classify_pbr`" asserts a
/// render-time consumer that does not exist, which contradicts
/// `docs/engine/nifal.md`'s no-render-time-fallback rule — the rule whose
/// violation `_audit-severity.md` scores HIGH.
///
/// This has now been fixed four times as a single-file edit (#1321, #1522,
/// #1624, #3869) and come back each time; #1624's own SIBLING check
/// asserted "no other doc names the deleted `Material::classify_pbr` as
/// live" while this very file falsified it. A tree-wide gate is what turns
/// that check from a claim into a fact.
fn collect_live_classify_pbr_claims(
    dir: &std::path::Path,
    out: &mut Vec<(std::path::PathBuf, usize, String)>,
) {
    const HISTORIC_MARKERS: &[&str] = &[
        "deleted",
        "removed",
        "was ",
        "used to",
        "no longer",
        "former",
        "pre-canonical",
        "no per-draw",
        "once mirrored",
    ];
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries {
        let path = entry
            .expect("classify_pbr guard: unreadable dir entry")
            .path();
        if path.is_dir() {
            // `target/` is build output and `.claude/issues/` holds
            // immutable issue snapshots (TD10-001 / #1156) — neither is
            // source this gate can or should ask anyone to edit.
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if name != "target" && name != ".git" {
                collect_live_classify_pbr_claims(&path, out);
            }
            continue;
        }
        // #4042 — `.rs`-only missed the one file where this claim is most
        // damaging: `triangle.frag`, the shader whose own module doc block
        // it sits four lines below. Extended to the GLSL shader
        // extensions; the match logic below is plain text scanning, not
        // Rust-syntax-aware, so it generalizes to GLSL comments unchanged.
        // Deliberately NOT `.md`: `docs/audits/*.md` alone carries dozens
        // of accurate, dated, historical `classify_pbr` mentions in free
        // narrative prose the HISTORIC_MARKERS heuristic was never
        // designed to parse (verified — adding it turns this into a
        // several-dozen-report cleanup unrelated to this fix's actual
        // finding, not a one-line correction).
        let ext = path.extension().and_then(|e| e.to_str());
        if !matches!(ext, Some("rs" | "vert" | "frag" | "comp" | "glsl")) {
            continue;
        }
        // This guard's own doc prose necessarily quotes the dead name to
        // explain what it forbids.
        if path.file_name().and_then(|n| n.to_str()) == Some("workspace_hygiene_tests.rs") {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&path) else {
            continue;
        };
        let lines: Vec<&str> = source.lines().collect();
        for (idx, line) in lines.iter().enumerate() {
            // Match `classify_pbr` only as a whole identifier. That
            // excludes the live `classify_pbr_keyword`, the test names
            // derived from it (`classify_pbr_scrap_metal_is_...`), and this
            // guard's own helpers — all of which merely contain the
            // substring and assert nothing about a render-time classifier.
            let is_ident = |c: char| c.is_alphanumeric() || c == '_';
            let bytes = line.as_bytes();
            let Some(at) = line.match_indices("classify_pbr").find(|(i, _)| {
                let before_ok = *i == 0 || !is_ident(bytes[i - 1] as char);
                let after = i + "classify_pbr".len();
                let after_ok = after >= bytes.len() || !is_ident(bytes[after] as char);
                before_ok && after_ok
            }) else {
                continue;
            };
            let _ = at;
            // A wrapped doc comment can carry its marker on the line above.
            let context = format!("{} {}", lines.get(idx.wrapping_sub(1)).unwrap_or(&""), line)
                .to_lowercase();
            if HISTORIC_MARKERS.iter().any(|m| context.contains(m)) {
                continue;
            }
            out.push((path.clone(), idx + 1, line.trim().to_owned()));
        }
    }
}

#[test]
fn no_source_file_frames_the_deleted_classify_pbr_as_live() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest.join("..");

    let mut found = Vec::new();
    collect_live_classify_pbr_claims(&workspace_root, &mut found);

    assert!(
        found.is_empty(),
        "found {} mention(s) of the deleted render-time `Material::classify_pbr` \
         with no historic framing. The live symbol is the free function \
         `classify_pbr_keyword`; PBR resolves once at the parse-time \
         `translate_material` boundary and there is no per-draw fallback. \
         Either name `classify_pbr_keyword` or say the render-time one was \
         deleted/removed (#3869, the fourth recurrence of #1321/#1522/#1624):\n{}",
        found.len(),
        found
            .iter()
            .map(|(p, line, text)| format!("{}:{line}  {text}", p.display()))
            .collect::<Vec<_>>()
            .join("\n"),
    );
}

/// #4552 — #3073/#4444 put the parallax defaults behind
/// `DEFAULT_PARALLAX_HEIGHT_SCALE` / `DEFAULT_PARALLAX_MAX_PASSES` so a retune
/// moves every synthetic `MaterialTextureHandles` producer together. #4444's
/// sweep missed the `.btr` distant-terrain spawner and the Cornell harness,
/// which would have split distant terrain by game on the next retune. No
/// production source may restate either literal; tests may.
#[test]
fn no_production_source_restates_the_parallax_default_literals() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest.join("..");
    let mut found = Vec::new();
    visit_workspace_rs_files(&workspace_root, &mut |path, contents| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_test_dir = path.components().any(|c| c.as_os_str() == "tests");
        if name.ends_with("_tests.rs") || in_test_dir {
            return;
        }
        // Tolerant cut (most files have no test module) on the strong
        // needle: a `#[cfg(test)] fn` / `use` must not truncate the scan
        // (#5469).
        let production = byroredux_core::source_scan::production_text_or_whole(contents);
        for (idx, line) in production.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            let compact: String = code.split_whitespace().collect();
            if compact.contains("parallax_height_scale:0.04")
                || compact.contains("parallax_max_passes:4.0")
            {
                found.push(format!("{}:{}  {}", path.display(), idx + 1, line.trim()));
            }
        }
    });
    assert!(
        found.is_empty(),
        "restate the parallax defaults through DEFAULT_PARALLAX_HEIGHT_SCALE / \
         DEFAULT_PARALLAX_MAX_PASSES, not literals (#4444 / #4552):\n{}",
        found.join("\n")
    );
}

/// #5469 — #5100 centralised the source-scan cut in `core::source_scan`
/// (`production_text` / `production_text_or_whole` / `strip_test_modules`),
/// but 25+ inline copies survived it with the WEAK needle: a bare
/// `find`/`split` on `#[cfg(test)]` also truncates at a `#[cfg(test)] fn` or
/// `use` (the hazard the core doc warns about), and several kept the
/// whole-file fallback #4842 removed. A guard that copies a neighbour
/// inherits whichever needle it finds, so no source may spell the weak cut
/// outside the helper itself; use the helper (strong needle
/// `\n#[cfg(test)]\nmod `). A needle split across `concat!` counts (#7534).
///
/// The allowlist is exactly the sites that cannot or should not use it:
/// the helper's own home, `boot/mod.rs`'s module-name lister (not a cut),
/// `texture_registry_tests.rs` + `dynamic_rgba.rs` (`mod.rs` declares its
/// test modules block-less via `#[path]`, which the strong needle cannot
/// see), the `facegen` crate, which does not depend on `byroredux-core`
/// (a new dependency needs approval), and `ui/src/prepare.rs`, which spells
/// the strong needle itself.
#[test]
fn no_source_scan_cuts_with_the_weak_cfg_test_needle() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let workspace_root = manifest.join("..");
    // Composed at run time so this file does not contain the needles it
    // searches for.
    let attr = ["#[cfg(", "test)]"].concat();
    // #6370 — the `mod tests {` spelling of the same weak cut: it also
    // truncates at any earlier `mod tests {` in a string or comment.
    let test_mod = ["mod ", "tests {"].concat();
    let weak: Vec<String> = [
        format!("find(\"{test_mod}\")"),
        format!("split(\"\\n{test_mod}\")"),
        format!("find(\"{attr}\")"),
        format!("rfind(\"{attr}\")"),
        format!("split(\"{attr}\")"),
        // #5824 — the bare (no leading newline) split_once was the 18-site
        // survivor spelling: it truncates at a `#[cfg(test)] fn` / `use`
        // too, which is the hazard the strong needle exists to avoid.
        format!("split_once(\"{attr}\")"),
        format!("split_once(\"\\n{attr}\")"),
        // #6149 — the newline-prefixed weak spellings (9 sites the list above missed).
        format!("split(\"\\n{attr}\")"),
        format!("find(\"\\n{attr}\")"),
        // #6149 — the strong needle spelled inline instead of calling
        // `production_text` / `production_text_or_whole` (one home, #5100).
        format!("(\"\\n{attr}\\nmod "),
        format!("(\"{attr}\\nmod "),
    ]
    .to_vec();
    const ALLOWED: &[&str] = &[
        "crates/core/src/source_scan.rs",
        "byroredux/src/boot/mod.rs",
        "crates/renderer/src/texture_registry_tests.rs",
        "crates/renderer/src/texture_registry/dynamic_rgba.rs",
        "crates/facegen/src/lib.rs",
        // `byroredux-ui` does not depend on `byroredux-core`; its one scan
        // spells the strong needle itself (#6149).
        "crates/ui/src/prepare.rs",
    ];
    let mut found = Vec::new();
    visit_workspace_rs_files(&workspace_root, &mut |path, contents| {
        let relative = path
            .strip_prefix(&workspace_root)
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        let relative = relative.trim_start_matches("./");
        if ALLOWED.iter().any(|allowed| relative.ends_with(allowed)) {
            return;
        }
        for (line, text) in lines_holding(contents, &weak) {
            found.push(format!("{relative}:{line}  {text}"));
        }
    });
    assert!(
        found.is_empty(),
        "weak `#[cfg(test)]` source cut outside core::source_scan — use \
         `production_text` (file known to carry a test module),\
         `production_text_or_whole` (may have none) or `strip_test_modules` \
         (interleaved test modules) (#5469):\n{}",
        found.join("\n")
    );
}

/// The non-comment lines of `source` that hold one of `needles`, as `(line number, text)`.
/// A `concat!` of string literals is read as the literal it makes ([`join_concat_literals`]).
fn lines_holding(source: &str, needles: &[String]) -> Vec<(usize, String)> {
    join_concat_literals(source)
        .lines()
        .enumerate()
        .map(|(idx, line)| (idx + 1, line.trim_start()))
        // A comment is prose mentioning the old cut.
        .filter(|(_, line)| !line.starts_with("//") && needles.iter().any(|needle| line.contains(needle.as_str())))
        .map(|(number, line)| (number, line.to_string()))
        .collect()
}

/// `source` with each `concat!` of plain string literals written as the one literal it makes,
/// so a needle split in two is still found (#7534). Escapes stay as spelled. Any other
/// `concat!` is left alone. Later lines keep their numbers.
fn join_concat_literals(source: &str) -> String {
    /// The joined text of the literals at the start of `args`, and the bytes up to and
    /// including the call's `)`. `None` when an argument is not a plain string literal.
    fn literals(args: &str) -> Option<(String, usize)> {
        let mut rest = args.trim_start();
        let mut joined = String::new();
        loop {
            let body = rest.strip_prefix('"')?;
            let mut escaped = false;
            let (end, _) = body.char_indices().find(|&(_, c)| {
                let closes = c == '"' && !escaped;
                escaped = c == '\\' && !escaped;
                closes
            })?;
            joined.push_str(&body[..end]);
            rest = body[end + 1..].trim_start();
            let comma = rest.strip_prefix(',');
            rest = comma.unwrap_or(rest).trim_start();
            if let Some(after) = rest.strip_prefix(')') {
                return Some((joined, args.len() - after.len()));
            }
            comma?;
        }
    }

    /// Appends `text`, first paying `owed` line breaks at the end of its first line.
    fn copy(out: &mut String, text: &str, owed: &mut usize) {
        let Some((line, tail)) = text.split_once('\n') else {
            out.push_str(text);
            return;
        };
        out.push_str(line);
        out.extend(std::iter::repeat_n('\n', *owed + 1));
        out.push_str(tail);
        *owed = 0;
    }

    let mut out = String::with_capacity(source.len());
    let mut rest = source;
    // Line breaks a joined call swallowed, put back at the end of the line it now ends on.
    let mut owed = 0;
    const CALL: &str = "concat!(";
    while let Some(at) = rest.find(CALL) {
        let args = &rest[at + CALL.len()..];
        match literals(args) {
            Some((joined, used)) => {
                copy(&mut out, &rest[..at], &mut owed);
                out.push('"');
                out.push_str(&joined);
                out.push('"');
                owed += args[..used].matches('\n').count();
                rest = &args[used..];
            }
            None => {
                copy(&mut out, &rest[..at + CALL.len()], &mut owed);
                rest = args;
            }
        }
    }
    copy(&mut out, rest, &mut owed);
    out.extend(std::iter::repeat_n('\n', owed));
    out
}

/// #7534 — `video` spelled the weak cut as a `concat!` of two halves, which a search for the
/// contiguous text could not see.
#[test]
fn a_needle_split_across_concat_is_still_found() {
    let needle = ["find(\"alpha-", "omega\")"].concat();
    let needles = [needle];
    // Built at run time, so this file's own text holds no joinable sample.
    let call = |pieces: &str| ["x.find(con", "cat!(", pieces, ")).unwrap();"].concat();

    let one_line = call("\"alpha-\", \"omega\"");
    assert_eq!(lines_holding(&one_line, &needles).len(), 1, "{one_line}");

    // Spread over lines with a trailing comma: found on the first line, and the lines
    // after the call keep their numbers.
    let spread = format!("{}\n{one_line}\n", call("\n    \"alpha-\",\n    \"omega\",\n"));
    let lines: Vec<usize> = lines_holding(&spread, &needles).into_iter().map(|(line, _)| line).collect();
    assert_eq!(lines, [1, 5], "{spread}");

    // An escaped quote does not end a piece, and a call with a non-literal stays as written.
    let escaped = call("\"a\\\"b\", \"c\"");
    assert!(join_concat_literals(&escaped).contains("\"a\\\"bc\""), "{}", join_concat_literals(&escaped));
    let mixed = call("\"alpha-\", env!(\"HOME\")");
    assert_eq!(join_concat_literals(&mixed), mixed);

    assert!(lines_holding(&format!("// {one_line}"), &needles).is_empty(), "a comment is not a cut");
}

/// #5332 — README ≤ 600 and ROADMAP ≤ 800 are measured ceilings (#5111),
/// but the `wc -l` check lived only in session-close Step 6: a `Fix #N`
/// commit that edits the docs between closes could breach the cap
/// silently (ROADMAP hit 818 through `1dc538108`), and the next close
/// inherited the trim. `include_str!` files are cargo-fingerprinted, so
/// this runs on every `cargo test -p byroredux` — the cap now holds per
/// commit. When a legitimate addition crosses a ceiling, trim before the
/// commit lands rather than deferring to the next close.
#[test]
fn readme_and_roadmap_hold_their_line_ceilings() {
    let readme = include_str!("../../README.md");
    let roadmap = include_str!("../../ROADMAP.md");
    let readme_lines = readme.lines().count();
    let roadmap_lines = roadmap.lines().count();
    assert!(
        readme_lines <= 600,
        "README.md is {readme_lines} lines against its 600-line ceiling (#5111) — \
         trim before committing (#5332)"
    );
    assert!(
        roadmap_lines <= 800,
        "ROADMAP.md is {roadmap_lines} lines against its 800-line ceiling (#5111) — \
         trim before committing (#5332)"
    );
}

/// #7505 — the index and the design's own header report the same delivery status.
#[test]
fn engine_index_agrees_with_design_status_headers() {
    let index = include_str!("../../docs/engine/index.md");
    for (page, text) in [
        ("door-runtime.md", include_str!("../../docs/engine/door-runtime.md")),
        ("launcher.md", include_str!("../../docs/engine/launcher.md")),
        ("mcm-host.md", include_str!("../../docs/engine/mcm-host.md")),
        ("navmesh-pathfinding.md", include_str!("../../docs/engine/navmesh-pathfinding.md")),
        ("penumbra-aware-shadow-filter.md", include_str!("../../docs/engine/penumbra-aware-shadow-filter.md")),
        ("xwma-decoding.md", include_str!("../../docs/engine/xwma-decoding.md")),
    ] {
        let status = text
            .lines()
            .find_map(|line| line.strip_prefix("**Status**:"))
            .and_then(|line| line.split_ascii_whitespace().next())
            .unwrap_or_else(|| panic!("{page} has no Status header"));
        let index_link = format!("]({page}) |");
        let indexed_status = index
            .lines()
            .find(|row| row.starts_with('|') && row.contains(&index_link))
            .and_then(|row| row.split('|').nth(3))
            .and_then(|column| column.split_ascii_whitespace().next())
            .unwrap_or_else(|| panic!("{page} has no status in the engine index"));
        assert_eq!(indexed_status.trim_end_matches('.'), status.trim_end_matches('.'), "{page}");
    }
}

/// #6969, #7508 — keep the workspace tree and the table of direct workspace
/// dependencies in sync with the manifests. Cargo metadata includes inherited,
/// optional, and target-specific declarations without building or fetching them.
#[test]
fn workspace_dependency_docs_match_the_manifests() {
    use std::collections::{BTreeMap, BTreeSet};
    use std::path::{Path, PathBuf};

    #[derive(serde::Deserialize)]
    struct Metadata {
        packages: Vec<Package>,
    }

    #[derive(serde::Deserialize)]
    struct Package {
        name: String,
        manifest_path: PathBuf,
        dependencies: Vec<Dependency>,
    }

    #[derive(serde::Deserialize)]
    struct Dependency {
        name: String,
        path: Option<PathBuf>,
        kind: Option<String>,
        optional: bool,
    }

    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let output = std::process::Command::new(env!("CARGO"))
        .args(["metadata", "--format-version", "1", "--no-deps", "--offline"])
        .current_dir(root)
        .output()
        .expect("could not run cargo metadata");
    assert!(
        output.status.success(),
        "cargo metadata failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let metadata: Metadata = serde_json::from_slice(&output.stdout).expect("invalid cargo metadata");
    let member_dirs: BTreeSet<_> = metadata.packages.iter()
        .map(|package| package.manifest_path.parent().unwrap())
        .collect();

    let dependencies = std::fs::read_to_string(root.join("docs/engine/dependencies.md")).unwrap();
    let architecture = std::fs::read_to_string(root.join("docs/engine/architecture.md")).unwrap();
    let (_, table) = dependencies.split_once("## Internal Crate Dependencies\n").unwrap();
    let mut rows = BTreeMap::new();
    let table_rows = table.lines().take_while(|line| !line.starts_with("## "))
        .filter_map(|line| line.strip_prefix('|')?.strip_suffix('|'));
    for row in table_rows.skip(2) {
        let [name, runtime, build, dev]: [&str; 4] = row.split('|').map(str::trim)
            .collect::<Vec<_>>().try_into()
            .unwrap_or_else(|_| panic!("invalid internal dependency row: {row}"));
        assert!(rows.insert(name, [runtime, build, dev]).is_none(), "duplicate dependency row for {name}");
    }

    let mut mismatches = Vec::new();
    for package in &metadata.packages {
        let name = package.name.as_str();
        let dir = package.manifest_path.parent().unwrap();
        let dir_name = dir.file_name().unwrap().to_string_lossy();
        if dir.starts_with(root.join("crates")) && !architecture.contains(&format!("── {dir_name}/ ")) {
            mismatches.push(format!("architecture.md's workspace tree has no `{dir_name}/`"));
        }
        let Some(cells) = rows.remove(name) else {
            mismatches.push(format!("dependencies.md has no row for `{name}`"));
            continue;
        };
        let columns = [("Runtime", None), ("Build", Some("build")), ("Development", Some("dev"))];
        for ((label, kind), cell) in columns.into_iter().zip(cells) {
            let expected: BTreeSet<_> = package.dependencies.iter().filter(|dep| {
                dep.kind.as_deref() == kind && dep.path.as_deref().is_some_and(|path| member_dirs.contains(path))
            })
                .map(|dep| if dep.optional { format!("{} (optional)", dep.name) } else { dep.name.clone() })
                .collect();
            let mut actual: Vec<_> = if cell == "—" { Vec::new() } else { cell.split(',').map(str::trim).collect() };
            actual.sort_unstable();
            if actual.into_iter().ne(expected.iter().map(String::as_str)) {
                let expected = expected.into_iter().collect::<Vec<_>>().join(", ");
                let expected = if expected.is_empty() { "—" } else { &expected };
                mismatches.push(format!("`{name}` {label}: expected `{expected}`, found `{cell}`"));
            }
        }
    }
    mismatches.extend(rows.keys().map(|name| format!("dependencies.md has a row for non-member `{name}`")));
    assert!(mismatches.is_empty(), "workspace dependency docs are out of sync:\n{}", mismatches.join("\n"));
}

/// #5009 — production code in the bin crate must resolve archive content
/// through the `asset_provider` layer, never by opening `BsaArchive` /
/// `Ba2Archive` directly. The two stragglers this swept (debug_load's
/// `resolve_nif_bytes`, `load_nif_from_args`' `--mesh` arm) both carried the
/// pre-#4658 loop shape: first-listed-wins (inverting #3637), extract
/// errors dropped on the floor, a re-open per request, and BSA-only
/// dispatch — so a BA2 `--bsa` never resolved at all. The provider route
/// (`TextureProvider::extract_mesh` / `extract_mesh_exact`) carries
/// last-wins precedence, #4658's named corrupt-entry fall-through, BA2
/// dispatch and the `Archive::open_shared` handle cache. `asset_provider`
/// itself is the layer that owns the raw readers; everything under
/// `#[cfg(test)]` is exempt (fixture builders legitimately open archives
/// directly to construct ground truth).
#[test]
fn no_production_code_opens_archives_outside_the_provider_layer() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // Composed at run time so this file does not contain the needles it
    // searches for.
    let needles: Vec<String> = [
        ["byroredux_bsa::Bsa", "Archive::open("].concat(),
        ["byroredux_bsa::Ba2", "Archive::open("].concat(),
        ["Bsa", "Archive::open("].concat(),
        ["Ba2", "Archive::open("].concat(),
    ]
    .to_vec();
    let mut found = Vec::new();
    visit_workspace_rs_files(&manifest.join("src"), &mut |path, contents| {
        let relative = path
            .strip_prefix(manifest.parent().unwrap_or(manifest))
            .unwrap_or(path)
            .to_string_lossy()
            .replace('\\', "/");
        if relative.contains("asset_provider/") {
            return; // the provider layer owns the raw readers
        }
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_test_dir = path.components().any(|c| c.as_os_str() == "tests");
        // `npc_spawn/tests.rs` — a bare `#[cfg(test)] mod tests;` sibling
        // file, not a directory.
        if name.ends_with("_tests.rs") || name == "tests.rs" || in_test_dir {
            return; // fixture / ground-truth builders
        }
        // Strip interleaved `#[cfg(test)] mod` blocks; a `#[cfg(test)] fn`
        // or `use` must not truncate the scan (#5469's strong needle).
        let production = byroredux_core::source_scan::production_text_or_whole(contents);
        for (idx, line) in production.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if needles.iter().any(|needle| line.contains(needle.as_str())) {
                found.push(format!("{}:{}  {}", relative, idx + 1, line.trim()));
            }
        }
    });
    assert!(
        found.is_empty(),
        "raw archive open outside the provider layer — resolve through \
         TextureProvider::extract_mesh / extract_mesh_exact (BA2 dispatch, \
         #3637 last-listed-wins, #4658 named corrupt entries, open_shared \
         caching) instead of BsaArchive/Ba2Archive::open (#5009):\n{}",
        found.join("\n"),
    );
}

/// #5818 / #5596 — little-endian reads in the bin crate go through
/// `byroredux_core::bytes` (`le_u32_at` and friends), whose slice bound
/// cannot overflow the way a hand-rolled `bytes.get(at..at + 4)` or a
/// raw `from_le_bytes` fed by a file-declared offset can. tree_lod.rs
/// re-grew the raw form three days after #5596 swept it; this keeps the
/// class out. (Crates below the bin may use `from_le_bytes` where they
/// own fixed-size header buffers — `core::bytes` itself is the seam.)
#[test]
fn no_production_code_reads_le_ints_by_hand() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let needle = ["from_", "le_bytes("].concat();
    let mut found = Vec::new();
    visit_workspace_rs_files(&manifest.join("src"), &mut |path, contents| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_test_dir = path.components().any(|c| c.as_os_str() == "tests");
        if name.ends_with("_tests.rs") || name == "tests.rs" || in_test_dir {
            return;
        }
        let production = byroredux_core::source_scan::production_text_or_whole(contents);
        for (idx, line) in production.lines().enumerate() {
            if line.trim_start().starts_with("//") {
                continue;
            }
            if line.contains(&needle) {
                found.push(format!("{}:{}  {}", path.display(), idx + 1, line.trim()));
            }
        }
    });
    assert!(
        found.is_empty(),
        "raw from_le_bytes read in bin-crate production code — use the \
         byroredux_core::bytes::le_*_at helpers so a file-declared offset \
         near usize::MAX is a miss, not an overflow (#5596/#5818):\n{}",
        found.join("\n"),
    );
}

/// #6351 — the runtime `FormId` → global (plugin-local) form id walk is
/// `FormIdPool::local_of`. `papyrus_provider::owner_form_id` was a re-copy of
/// `entity_global_form_id` that lacked its player arm (a player-owned script
/// keyed under local 1 instead of `PlayerRef`), and the bare pool step was
/// spelled eight more ways; #5588's guard only greps for a fn *name*, so a
/// copy under another name passed. Scan every production file for the
/// spelled-out step, and for the deleted copy's name.
#[test]
fn no_production_code_spells_the_pool_to_local_walk_by_hand() {
    let roots = production_scan_roots(false);
    let mut found = Vec::new();
    for root in roots {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if is_test_source(path) || name == "form_id.rs" {
                return;
            }
            let production = byroredux_core::source_scan::production_text_or_whole(contents);
            for (idx, line) in production.lines().enumerate() {
                if line.trim_start().starts_with("//") {
                    continue;
                }
                let walks_pool = line.contains(".resolve(") && line.contains(".map(") && line.contains(".local.0)");
                if walks_pool || line.contains("fn owner_form_id(") {
                    found.push(format!("{}:{}  {}", path.display(), idx + 1, line.trim()));
                }
            }
        });
    }
    assert!(
        found.is_empty(),
        "hand-spelled FormId -> local walk (or the deleted `owner_form_id` copy) — use \
         `FormIdPool::local_of`, or `condition::entity_global_form_id` for an entity (which \
         also maps the player to PlayerRef) (#6351):\n{}",
        found.join("\n"),
    );
}

/// #6366 — 1-based line numbers where `source` spells the "insert the default
/// if absent" idiom by hand: an `if <w>.try_resource::<T>().is_none() {` whose
/// next line is `<w>.insert_resource(T::new())` / `T::default()`. That is
/// `World::init_resource::<T>()` (#5806/#6136); a hand-spelled copy still
/// compiles, so only a scan keeps a fourth from growing back. Inserts of a
/// non-default value (`TerrainHeightService::new(dir)`) do not match.
fn hand_spelled_default_inserts(source: &str) -> Vec<usize> {
    let lines: Vec<&str> = source.lines().collect();
    let mut hits = Vec::new();
    for (idx, line) in lines.iter().enumerate() {
        let line = line.trim();
        let Some(rest) = line.strip_prefix("if ") else { continue };
        let Some((world, rest)) = rest.split_once(".try_resource::<") else { continue };
        let Some((ty, tail)) = rest.split_once(">()") else { continue };
        if tail.trim() != ".is_none() {" {
            continue;
        }
        let Some(next) = lines.get(idx + 1) else { continue };
        let next = next.trim();
        let new = format!("{world}.insert_resource({ty}::new());");
        let default = format!("{world}.insert_resource({ty}::default());");
        if next == new || next == default {
            hits.push(idx + 1);
        }
    }
    hits
}

/// #6366 — every workspace source file (tests included: the idiom had test
/// copies too) goes through `init_resource` for insert-if-absent defaults.
#[test]
fn no_source_spells_insert_default_if_absent_by_hand() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let roots = production_scan_roots(true);
    let mut found = Vec::new();
    for root in roots {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            // `World::init_resource` is the idiom's one legitimate spelling;
            // this file quotes the shape to test the scanner.
            if name == "world.rs" || name == "workspace_hygiene_tests.rs" {
                return;
            }
            for line in hand_spelled_default_inserts(contents) {
                found.push(format!("{}:{line}", path.strip_prefix(manifest).unwrap_or(path).display()));
            }
        });
    }
    assert!(
        found.is_empty(),
        "hand-spelled insert-default-if-absent — use `world.init_resource::<T>()` \
         (#5806/#6136/#6366):\n{}",
        found.join("\n"),
    );
}

#[test]
fn default_insert_scanner_matches_only_the_default_shape() {
    let shape = |ty: &str, ctor: &str| {
        format!("if w.try_resource::<{ty}>().is_none() {{\n    w.insert_resource({ty}::{ctor});\n}}\n")
    };
    assert_eq!(hand_spelled_default_inserts(&shape("Pool", "new()")), vec![1]);
    assert_eq!(hand_spelled_default_inserts(&shape("Pool", "default()")), vec![1]);
    // A configured value is not the default idiom.
    assert!(hand_spelled_default_inserts(&shape("Svc", "new(dir)")).is_empty());
    // A different type on the insert line is a different statement.
    let mismatched = "if w.try_resource::<A>().is_none() {\n    w.insert_resource(B::new());\n}\n";
    assert!(hand_spelled_default_inserts(mismatched).is_empty());
}

/// #6373 — a `///` block whose first backticked name is a sibling declared just
/// below, not the item it heads, is a doc spliced onto the wrong item: the
/// #5809 / #6064 / #6268 class, which recurred eight times in four days once
/// the renderer-only guard (`no_item_is_spliced_into_another_items_doc_block`)
/// stopped covering the new code. Runs the shared heuristic
/// (`core::source_scan::spliced_doc_blocks`) over the bin and every crate.
///
/// Two signals, both narrow by design. The first sees a doc that LEADS with the
/// name of a sibling declared just below; a looser first-name rule flagged 126
/// sites, nearly all ordinary prose naming a neighbour. The second (#6585) sees
/// two docs fused into one block above an inserted item, with the old item left
/// undocumented below it: the shape four splices took in four days by opening
/// with an issue number, a record name or prose instead of a name. Taken alone,
/// "the lead names the undocumented neighbour" matched 60 sites; the fused-block
/// requirement (a later sentence opening on a name the item below carries)
/// leaves the three real ones.
#[test]
fn no_doc_block_is_spliced_onto_the_wrong_item() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let roots = production_scan_roots(false);
    let mut found = Vec::new();
    for root in roots {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            for line in byroredux_core::source_scan::spliced_doc_blocks(contents) {
                found.push(format!("{}:{line}", path.strip_prefix(manifest).unwrap_or(path).display()));
            }
        });
    }
    assert!(
        found.is_empty(),
        "doc block whose first `name` is a sibling item declared just below — the doc was \
         spliced onto the wrong item. Move it to `name`, or lead the doc with its own subject \
         (#6373):\n{}",
        found.join("\n"),
    );
}

/// #6362 — the player entity is read through `PlayerEntity::get`. The bin had
/// 66 hand-spelled `try_resource::<PlayerEntity>().and_then(..)` reads while
/// the scripting crate's twin resource already had an accessor (#5813); two
/// resources that differ in FlyCam are only safe to reason about if each has
/// exactly one read.
#[test]
fn no_source_hand_spells_the_player_entity_read() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let needle = ["PlayerEntity>()", ".and_then("].concat();
    let mut found = Vec::new();
    visit_workspace_rs_files(&manifest.join("src"), &mut |path, contents| {
        // The accessor itself is the one legitimate spelling (it moved from `systems/character.rs`
        // to `components/player.rs` in #6714); this file quotes the shape.
        if path.ends_with("components/player.rs") || path.ends_with("workspace_hygiene_tests.rs") {
            return;
        }
        // Whitespace-insensitive: rustfmt splits the chain across lines.
        let flat: String = contents.split_whitespace().collect();
        // #6958 — any `try_resource::<…PlayerEntity>()` read, not only the
        // `.and_then(` spelling: a `let Some(res) = …; res.0` ladder or an
        // `.is_some_and(|p| p.0 == Some(x))` compare is the same hand-spelled read.
        // The path's last segment must be exactly `PlayerEntity`, so the scripting
        // crate's `PapyrusPlayerEntity` does not match.
        let reads_by_hand = flat.split("try_resource::<").skip(1).any(|rest| {
            rest.split_once(">()").is_some_and(|(path, _)| {
                path.rsplit("::").next() == Some("PlayerEntity")
            })
        });
        if flat.contains(&needle) || reads_by_hand {
            found.push(path.strip_prefix(manifest).unwrap_or(path).display().to_string());
        }
    });
    assert!(
        found.is_empty(),
        "hand-spelled PlayerEntity read — use `PlayerEntity::get(world)` (#6362):\n{}",
        found.join("\n"),
    );
}

/// #6956 — "prepend `meshes\` unless present" has one home,
/// `byroredux_core::paths::normalize_mesh_path` (with its owned forms `archive_mesh_path` and
/// `canonical_mesh_key`; re-exported by `asset_provider`). Ten hand-written copies had grown five behaviours between
/// them (case, separators, a leading separator, the #1292 `geometries\` exemption
/// none of them carried). A production `format!("meshes\\{name}")` that prefixes a
/// whole variable outside `core/src/paths.rs` is a new copy; a fixed archive path such as
/// `meshes\terrain\…` is not.
#[test]
fn no_production_code_prefixes_meshes_by_hand() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    // Not archive keys: the Cornell harness writes its own Mitsuba scene, whose meshes folder is
    // `meshes/<hash>.ply` beside the scene file. Allowed by file and literal, not file-wide (#7179).
    let allowed = [("byroredux/src/cornell/mitsuba_export.rs", "\"meshes/{:016x}.ply\"")];
    let mut found = Vec::new();
    // #7145 — the binary and every library crate; the renderer cannot call the binary's helper,
    // which is why the rule now lives in `byroredux_core::paths`.
    for root in [manifest.join("src"), manifest.join("../crates")] {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            // Library source only: an example or bench is a probe (`nif`'s `d5_starfield_import`
            // tries non-canonical spellings on purpose to show which ones miss).
            let probe = path.components().any(|c| c.as_os_str() == "examples" || c.as_os_str() == "benches");
            if path.ends_with("core/src/paths.rs") || is_test_source(path) || probe {
                return;
            }
            let file = path.to_string_lossy().replace('\\', "/");
            // ASCII lowering keeps every byte offset, so the sites index `production` too.
            let production = byroredux_core::source_scan::production_text_or_whole(contents).to_ascii_lowercase();
            let copies = meshes_prefix_sites(&production).into_iter().filter(|&(literal, _)| {
                !allowed
                    .iter()
                    .any(|(allowed_file, text)| file.ends_with(allowed_file) && production[literal..].starts_with(text))
            });
            if copies.count() > 0 {
                found.push(path.display().to_string());
            }
        });
    }
    assert!(
        found.is_empty(),
        "hand-written `meshes\\` prefix — use `byroredux_core::paths::{{normalize_mesh_path, archive_mesh_path, canonical_mesh_key}}` (#6956, #7145):\n{}",
        found.join("\n"),
    );
}

/// Where `text` (lower-cased source) prepends the `meshes` root by hand, as `(literal start,
/// `meshes` offset)` pairs (#7166, #7179):
///
/// * a string literal — plain or raw (`r"…"`, `r#"…"#`), optionally opening with a separator
///   (`"\\meshes…"`) or a placeholder (`"{base}meshes…"`) — that has `meshes`, a separator (`\\`,
///   `\` in a raw string, or `/`), and then interpolates (`{name}`, `{}`, `{:x}`, whatever follows
///   the placeholder, but not an escaped `{{`) or ends right there, unless that separator-ended
///   literal is the argument of a prefix test (`strip_prefix(` and the like);
/// * a bare `"meshes"` that a path is built from: `Path::new("meshes").join(…)`, or a non-final
///   argument followed by a variable in a `format!(` or a `[…].join(` on the same line.
///
/// A fixed archive path (`meshes\\terrain\\…`: a name after the separator) and a bare root name in a
/// list, a comparison or a label tuple are not prefixing.
fn meshes_prefix_sites(text: &str) -> Vec<(usize, usize)> {
    const PREFIX_TESTS: [&str; 5] = ["strip_prefix(", "starts_with(", "trim_start_matches(", "contains(", "find("];
    let bytes = text.as_bytes();
    let mut sites = Vec::new();
    for (at, _) in text.match_indices("meshes") {
        let end = at + "meshes".len();
        if bytes[..at].ends_with(b"\"") && bytes[end..].starts_with(b"\"") {
            // A bare `"meshes"` literal: prefixing only where a path is built from it.
            let literal = at - 1;
            let after = text[end + 1..].trim_start();
            let line_start = text[..literal].rfind('\n').map_or(0, |n| n + 1);
            let line_end = text[end..].find('\n').map_or(text.len(), |n| end + n);
            let next_is_variable = after
                .strip_prefix(',')
                .map(str::trim_start)
                .and_then(|rest| rest.chars().next())
                .is_some_and(|c| c.is_ascii_lowercase() || c == '&' || c == '_');
            let joined = after.starts_with(").join(");
            let built = next_is_variable
                && (text[line_start..literal].contains("format!(")
                    || (bytes[..literal].ends_with(b"[") && text[line_start..line_end].contains("].join(")));
            if joined || built {
                sites.push((literal, at));
            }
            continue;
        }
        // The literal's opening quote, behind an optional placeholder or leading separator.
        let mut open = at;
        if bytes[..open].ends_with(b"}") {
            match text[..open].rfind('{') {
                Some(brace) => open = brace,
                None => continue,
            }
        } else if bytes[..open].ends_with(b"\\\\") {
            open -= 2;
        } else if bytes[..open].ends_with(b"\\") || bytes[..open].ends_with(b"/") {
            open -= 1;
        }
        if !bytes[..open].ends_with(b"\"") {
            continue;
        }
        let literal = open - 1;
        let raw = text[..literal].trim_end_matches('#').ends_with('r');
        let rest = &text[end..];
        let separator = if rest.starts_with("\\\\") {
            2
        } else if rest.starts_with('/') || (raw && rest.starts_with('\\')) {
            1
        } else {
            continue;
        };
        let after = &rest[separator..];
        let interpolates = after.starts_with('{') && !after.starts_with("{{");
        let ends_at_separator = after.starts_with('"')
            && !PREFIX_TESTS.iter().any(|call| text[..literal].trim_end_matches(['r', '#']).trim_end().ends_with(call));
        if interpolates || ends_at_separator {
            sites.push((literal, at));
        }
    }
    sites
}

/// #7179 — the matcher behind `no_production_code_prefixes_meshes_by_hand`, case by case: every
/// spelling that prepends the root is found, and the ones that name it or test for it are not.
#[test]
fn the_meshes_prefix_matcher_tells_prefixing_from_naming() {
    let prefixing = [
        r#"format!("meshes\\{name}")"#,
        r#"format!("meshes\\{stem}.nif")"#,
        r#"format!("meshes\\{}.nif", x)"#,
        r#"format!("meshes\\{dir}\\{file}")"#,
        r#"format!("meshes/{x}.nif")"#,
        r#"format!(r"meshes\{x}")"#,
        r##"format!(r#"meshes\{x}"#)"##,
        r#"format!("\\meshes\\{x}")"#,
        r#"format!("/meshes/{x}")"#,
        r#"format!("{base}meshes\\{x}")"#,
        r#"s.push_str("meshes\\");"#,
        r#"let p = "meshes\\".to_owned() + x;"#,
        r#"format!("{}\\{}", "meshes", x)"#,
        r#"["meshes", x].join("\\")"#,
        r#"Path::new("meshes").join(x)"#,
    ];
    for code in prefixing {
        assert!(!meshes_prefix_sites(&code.to_ascii_lowercase()).is_empty(), "missed: {code}");
    }
    let naming = [
        r#"format!("meshes\\terrain\\{x}.nif")"#,
        r#"x.strip_prefix("meshes\\")"#,
        r#"x.starts_with("meshes/")"#,
        r#"const ROOTS: [&str; 3] = ["textures", "meshes", "music"];"#,
        r#"if root == "meshes" { }"#,
        r#"("Meshes", &entry.default_bsas, Severity::Fail),"#,
        r#"let meshes_dir = dir.join("meshes");"#,
        r#"format!("meshes\\{{literal}}")"#,
        r#"// prepends `meshes\{name}` by hand"#,
        r#"starts_with_root(path, "meshes")"#,
    ];
    for code in naming {
        assert!(meshes_prefix_sites(&code.to_ascii_lowercase()).is_empty(), "flagged: {code}");
    }
}

fn raw_children_worklist_extensions(src: &str) -> usize {
    use byroredux_core::source_scan::{count_identifier, strip_comments};
    if count_identifier(src, "Children") == 0 {
        return 0;
    }
    let code = strip_comments(src);
    let flat: String = code.split_whitespace().collect();
    flat.match_indices(".extend(")
        .filter(|(offset, needle)| {
            let argument = &flat[offset + needle.len()..];
            let Some((binding, _)) = argument.split_once(".0.iter()") else {
                return false;
            };
            let mut chars = binding.chars();
            chars.next().is_some_and(|first| first == '_' || first.is_alphabetic())
                && chars.all(|ch| ch == '_' || ch.is_alphanumeric())
        })
        .count()
}

#[test]
fn the_children_walk_guard_detects_renamed_bindings() {
    let source = r#"
        if let Some(kids) = world.get::<Children>(entity) {
            pending.extend(kids.0.iter().copied());
        }
    "#;
    assert_eq!(raw_children_worklist_extensions(source), 1);
    assert_eq!(raw_children_worklist_extensions(&source.replace("kids", "offspring")), 1);
}

/// #6577 / #7477 — whole-`Children` walks go through the shared subtree collectors,
/// which carries the visited set and `HierarchyTraversalGuard` budget that #5513 added
/// after unguarded stack walks hung streaming adoption and loading-cover setup on a
/// cyclic, save-loaded hierarchy. `mines.rs::hide` re-spelled the unguarded walk a
/// month later and no scan saw it. The spelling every such walk shares is pushing a
/// node's `Children` vector onto the worklist. The scan matches tuple-field iteration
/// independently of the local binding name. The allowed
/// sites are the collector itself and ragdoll's two guarded BFS walks (#4572), pinned
/// by count so a third walk in `ragdoll.rs` fails too, and `ragdoll_pose.rs::body_tree_ranks`
/// (#6065), the one walk that needs the children visited in their stored order, which
/// `collect_subtree` (reverse sibling order) cannot give; it carries a visited set and the
/// same traversal budget.
#[test]
fn no_production_code_hand_rolls_a_children_walk() {
    const ALLOWED: &[(&str, usize)] = &[
        ("crates/core/src/ecs/hierarchy.rs", 1),
        ("byroredux/src/ragdoll.rs", 4),
        ("byroredux/src/ragdoll_pose.rs", 1),
    ];
    let mut found = Vec::new();
    let mut seen_allowed = 0;
    for root in production_scan_roots(false) {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            if is_test_source(path) {
                return;
            }
            let production = byroredux_core::source_scan::production_text_or_whole(contents);
            let count = raw_children_worklist_extensions(production);
            let allowed = ALLOWED.iter().find(|(file, _)| path.ends_with(file)).map(|(_, n)| *n);
            seen_allowed += usize::from(allowed.is_some());
            if count != allowed.unwrap_or(0) {
                found.push(format!("{}: {count} walk(s), {} allowed", path.display(), allowed.unwrap_or(0)));
            }
        });
    }
    assert_eq!(seen_allowed, ALLOWED.len(), "an allowlisted file moved; re-point ALLOWED");
    assert!(
        found.is_empty(),
        "hand-rolled `Children` walk — use `byroredux_core::ecs::collect_subtree`, or carry a \
         visited set plus `HierarchyTraversalGuard` and update this count (#5513/#6577):\n{}",
        found.join("\n"),
    );
}

/// #6372 — `ItemKind::Weapon` has fourteen fields and ten test fixtures spelled
/// all of them; the VATS work touched four of those literals to add one. The
/// parser is the one place that builds the variant field by field; a fixture
/// goes through `ItemKind::weapon_stub`. The field name `reload_anim:` only
/// appears in a field-by-field literal, so it stands for the shape.
#[test]
fn weapon_fixtures_go_through_weapon_stub() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let needle = ["reload_", "anim:"].concat();
    let roots = production_scan_roots(true);
    let mut found = Vec::new();
    for root in roots {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            // The variant's own definition and parser.
            if path.ends_with("esm/records/items.rs") {
                return;
            }
            for (idx, line) in contents.lines().enumerate() {
                if line.contains(&needle) && !line.trim_start().starts_with("//") {
                    found.push(format!("{}:{}", path.strip_prefix(manifest).unwrap_or(path).display(), idx + 1));
                }
            }
        });
    }
    assert!(
        found.is_empty(),
        "field-by-field `ItemKind::Weapon` literal outside the parser — use \
         `ItemKind::weapon_stub(damage, clip_size)` plus its setters (#6372):\n{}",
        found.join("\n"),
    );
}

/// #5856 — count a crate's example *targets* the way cargo discovers them:
/// every top-level `examples/*.rs` plus every `examples/<name>/main.rs`.
/// Non-target files (`examples/common/archives.rs`, a shared module) are
/// not counted and not linked.
fn count_example_targets(root: &std::path::Path) -> (usize, usize) {
    let Ok(entries) = std::fs::read_dir(root) else {
        return (0, 0);
    };
    let (mut files, mut loc) = (0, 0);
    for entry in entries.flatten() {
        let path = entry.path();
        let is_target = if path.is_dir() {
            path.join("main.rs").is_file()
        } else {
            path.extension().and_then(|e| e.to_str()) == Some("rs")
        };
        if !is_target {
            continue;
        }
        let source = path.join("main.rs");
        let source = if source.is_file() { source } else { path };
        if let Ok(contents) = std::fs::read_to_string(&source) {
            files += 1;
            loc += contents.lines().count();
        }
    }
    (files, loc)
}

/// #5856 (TD9-2026-10-15-04) — 44 one-liner examples accreted in three
/// days (+35%) because the disposable-probe guards (#3746/#5114) only see
/// the `tmp_` prefix and throwaway markers, not purposeful-but-tiny
/// duplicates. The fix folded each crate's open-archive-print-one-thing
/// family into one `inspect.rs` with subcommands; these measured ceilings
/// (files / LOC per crate, at the fold commit) keep accretion from
/// silently recurring — the same per-commit contract as the README /
/// ROADMAP ceilings above (#5332). A new one-liner belongs in the crate's
/// `inspect.rs` subcommand table; a genuinely new multi-page census raises
/// its ceiling here, re-measured, in the same commit.
///
/// Crates are listed by their `crates/<name>` directory (or the bin's
/// `byroredux`); a crate whose `examples/` appears with no entry fails —
/// add the measured pair.
#[test]
fn example_targets_hold_their_per_crate_ceilings() {
    const CEILINGS: &[(&str, usize, usize)] = &[
        // Door Runtime Phase 0 (#7058) re-measure: +1 file / +141 LOC — `door_motion_census.rs`, the in-cell door motion
        // census of PRD door-runtime DRT-REC-003; it needs the plugin, bsa and nif crates together, which only the binary has.
        // Door Runtime Phase 1 (#7059) re-measure: +14 LOC for the locked-door rows in the existing census.
        // Hair shading Phase 0 (#7774) re-measure: +1 file / +427 LOC — `hair_signal_census.rs`, the
        // census PRD hair-shading names as acceptance A2; it needs the nif, bsa, bgsm and plugin
        // crates together, which only the binary has.
        // Hair shading Phase 0 (#7774) re-measure: +47 LOC, no new target — the census gained the
        // `Hair` material-name signal (S12), the head-part identity link and the texture column.
        // Hair shading Phase 0 (#7774) re-measure: +1 target — `hair_input_census.rs`, which PRD
        // acceptance A10 names. What it shares with the signal census moved to
        // `examples/hair_census/mod.rs`, which this count (targets only) does not include.
        // Hair shading Phase 0 (#7774) re-measure: +82 LOC, no new target — `--export`, which feeds
        // the labelling page (`scripts/hair-card-label.py`) from the census's own card selection.
        // Hair shading Phase 0 (#7774) re-measure: +1 LOC, no new target — the signal census prints the
        // alpha-test reference (`ref`), the input of the core-threshold rule (HAIR-EDGE-003).
        // Hair shading Phase 0 (#7774) re-measure: +1 target / +326 LOC — `hair_scalp_gap.rs`, the
        // card-to-head distance HAIR-SHD-010 asks for (it needs the plugin, bsa, nif and bgsm crates
        // together); the classing rule it shares with the input census moved to `hair_census/mod.rs`.
        // Hair shading Phase 1 (#7775) re-measure: +53 LOC, no new target — the signal census also
        // runs the engine's classification on every imported mesh and reports any disagreement with
        // the raw signals, which is how acceptance A2 is read.
        ("byroredux", 8, 1932),
        // #6818 — near_mirror_gloss_census measures the archive bindings behind the BGSM fallback.
        ("bgsm", 1, 118),
        // #5912 — +1: `fuz_census.rs`, the grounding probe for the .fuz
        // payload census (40/40 SE voice files = WMAUDIO2 in an xWMA
        // container), kept alongside the crate's other archive probes.
        // M39 Phase 0 (#6627) re-measure: +2 — `ba2_mip_chunk_census.rs` (the
        // PRD's A4 census, named in docs/prd/texture-streaming.md) and
        // `texture_read_cost.rs` (the Q2 (b) read-cost measurement), plus
        // `dds_mip_scan --floor-edge`; all three produce the tables in
        // docs/engine/texture-streaming.md §2.
        // M48 Phase 0 (#6643) re-measure: +1 — `archive_list_all.rs`, which lists every path of a BSA
        // or BA2 (the menu inventories in docs/data/game-ui/ name it as their source).
        ("bsa", 19, 1745),
        ("fsr3-sys", 1, 284),
        ("hkx", 14, 863),
        ("menuxml", 1, 197),
        // #6636 — `bto_segment_census` reads BA2 and gains `--blocks` and `--textures` (V6, V7, V13).
        // NIFAL synthetic-height census (2026-11-08) re-measure: +1 — `synthetic_height_census.rs`, the static-mesh
        // population a normal-integrated height map could displace (docs/audits/AUDIT_NIFAL_2026-11-08.md);
        // its `--emit-normals` TSV feeds terrain-height's `tileability_census`. #6065: `skeleton_tree_dump` grew.
        // AIP-DX-003 re-measure: +2 files / +110 LOC — `furniture_marker_census.rs` (legacy `BsFurnitureMarker` refs,
        // AIP-SEAT-002) and `kf_root_probe.rs` (an enter clip's accumulation root, AIP-SIT-001), the probes behind
        // the figures in docs/prd/ai-packages-completion.md; each states its re-run command.
        // MOT-DX-005 (character movement Phase 0) re-measure: +1 target — `locomotion_census/`, the
        // tool whose report the PRD's clip tables now link (`docs/engine/locomotion-census.md`). It
        // reads KF, HKX and archives across eight installs, so no existing probe can absorb it; its
        // name and contact rules carry unit tests `cargo test` runs.
        // Bone-palette packing Phase 0 (#7673) re-measure: +129 LOC — `r6_bone_count_survey.rs` pools several
        // archives, prints the full bound-bones histogram and an actor-path subset, and reports the padding
        // and capacity of any `--classes` list (docs/engine/bone-palette-distribution.md); no new target.
        // Natural movement Phase 1 (#7437) re-measure: +75 LOC for independent plant-window
        // export and its fixture tests within the existing locomotion census target.
        // #6816 — env_mask_census compares the reflection threshold crossings by material kind.
        // #7784 (reference-lighting V14) re-measure: +298 LOC — env_mask_census counts the
        // `legacy_no_signal` shapes by what their normal map's alpha carries (`--textures`); no new target.
        // Reference-lighting Phase 4b entry: +49 LOC — `--list-high` and `--list-mean` list the base
        // textures behind a mask bucket or a path word, to name A20's controls; no new target.
        // Reference-lighting rev 78 re-measure: +28 LOC — env_mask_census counts and lists the masked
        // shapes that author a separate height map (RLT-IBL-012's change declaration); no new target.
        ("nif", 43, 5679),
        // M43 — +1: `pex_list_fns.rs`, which prints a script's typed function signatures; it read the
        // FO4 `OnStory*` event payloads out of `Quest.pex` (docs/engine/story-manager.md §6.4).
        // M48 Phase 0 (#6643) re-measure: +1 — `pex_find_call.rs`, which lists every call site of a
        // function across an archive's scripts (the race-menu caller census, race-menu-caller-wait.tsv).
        // Rust 1.100 clippy re-measure: +1 — a `type Extract` alias in `pex_find_call.rs` (`type_complexity`).
        // Clean-room pex rewrite: +1 — `pex_golden.rs`, the golden-output comparison tool; +6 LOC —
        // `pex_corpus_smoke.rs` counts variables the way `script::lower` lowers them.
        // #7729 re-measure: +39 LOC — `pex_corpus_smoke.rs` runs the call-site scan over each script and
        // fails if one stops at its copy budget; no new target.
        ("pex", 6, 1537),
        // #6350 re-measure: +3 corpus probes (probe_bptd — the BPTD spike,
        // probe_weap_dnam — DNAM VATS-slot alignment, probe_gmst_vats — the
        // fVATS/fActionPoints defaults dump). All three carry wiki-pinned
        // evidence cited from items.rs / equipment.rs / vats.rs docs.
        // 2026-10-26 re-measure: +1 `shore_probe.rs`, the grounding tool for the
        // WATAL W1 shore transects (LAND descent into swimmable water that
        // continues inland across a cell edge), cited from the Skyrim W1 fixture.
        // #6223 re-measure: `inspect wthr-dump`, the byte-for-byte WTHR decode pin
        // (a subcommand of the existing probe, no new target).
        // #6724 Phase 0 re-measure: +2 census probes, `region_weather_census.rs` (the region
        // weather rules the Volumetric Lighting PRD's VLM-REG verify items rest on) and
        // `fog_godray_census.rs` (the VOLI / GDRY / height-fog findings of VLM-HF-003, -010, -011),
        // both cited from the PRD and the fog design's corpus findings; the former now calls
        // `RegnRecord::covers_cell` instead of carrying its own geometry (#6725).
        // M48 Phase 0 (#6643) `info_result_census.rs` (INFO result-script greps `obscript_tools` cannot reach) and
        // M24.2 Phase 2 (#6654) `perk_body_census.rs` (Ability / Quest ranks, DATA level and NNAM per master),
        // both cited from their PRDs.
        // M48 Phase 0 (#6643) re-measure: +1 — `menu_gmst_census.rs`, the MenuXml document inventory
        // and the `&-s` setting-reference census (docs/data/game-ui/menu-string-refs-*.tsv).
        // PERK-HOOK-007 re-measure: `perk_entry_census` lists an activate entry's `EPF2` label, flags, spell
        // and embedded script (source and bytes) under `CENSUS_ENTRY_POINT` (no new target; the census grew).
        // #6851 (cross-cell actor travel Phase 0) re-measure: `inspect cross-space-census`, the PRD §8
        // cross-space / multi-hop census over PKID Near Reference destinations and XTEL load doors (a
        // subcommand of the existing probe, no new target; `wthr-dump`'s game parse became shared).
        // #6865 (game music Phase 0) re-measure: +1 — `music_census.rs`, the per-game music-source census
        // (cell `XCMO`, worldspace `ZNAM`, region `RDMO`, `MUSC` / `MUST` resolution under `Data\Music`) whose
        // output ROADMAP's compatibility matrix publishes. #6851 moved `cross-space-census` onto the shared
        // `SpaceGraph` (-44 LOC).
        // #6909 (M65 Phase 0) re-measure: +1 — `stealth_gmst_census.rs`, the per-master stealth /
        // detection GMST census the PRD's §7.2 scenario 3 reads (+67 LOC).
        // #6666 (M48 GUI-PAGE-005) re-measure: +38 LOC — `menu_gmst_census gmst` parses the master as
        // the engine does, so a localized master's (Skyrim's) string settings resolve.
        // #7099 re-measure: +16 LOC — `esm_dim8_coverage`'s recursive GRUP walk takes the shared
        // `MAX_GRUP_NESTING_DEPTH` cap (no new target).
        // LMC-REC-010 re-measure: +25 LOC — the `inspect decoded-subrecords` subcommand, which regenerates
        // `data/decoded_subrecords.toml` (no new target: it joined `inspect.rs` rather than becoming an example).
        // TREE Phase 0 (#7446) re-measure: +400 LOC, no new target — `dump_tree_stats.rs` grew into the
        // record and placement census that regenerates `crates/spt/docs/tree-record-census.md`.
        // TREE Phase 0 (#7446) re-measure: +116 LOC, no new target — the same census now reports the most placed
        // trees per main world and the fixed test placements of acceptance scenario 4.
        // TREE Phase 0 (#7446) re-measure: +108 LOC, no new target — the same census now reports tree density
        // and record–seed pairs at the densest windows, the basis of the proposed tree budgets.
        // TREE Phase 1 (#7447) re-measure: +2 LOC, no new target — `dump_tree_stats.rs` reads definitions
        // through the shared `byroredux_spt::walk`, and rustfmt wraps the longer call.
        // TREE Phase 1 (#7447) re-measure: -10 LOC — the same census reads `CNAM` as named fields.
        // Memory Residency Phase 0 (#7716) re-measure: +487 LOC, no new target — `esm_dim8_bench` gained
        // `--memory` (record-index bytes by category, the `PlacedRef` census, the parse's RSS peak;
        // MRS-IDX-011) and `--land` (stored `LAND` payload sizes, MRS-IDX-003).
        // Memory Residency Phase 3 (#7719) re-measure: +11 LOC, no new target — `esm_dim8_bench --digest`
        // prints the record digest A5 compares before and after each change (MRS-IDX-005).
        // Hair shading Phase 0 (#7774) re-measure: +33 LOC, no new target — `probe_cells --actors`,
        // which ranks interior cells by placed actors to name the crowd scene of acceptance A14.
        // Cloud styles Phase 0 (#7939) re-measure: +42 LOC, no new target —
        // `weather_coverage_census` also counts each master's rain, snow, thunder
        // and wind, and lists its worldspaces with their climates.
        // Memory residency MRS-IDX-008 (8f082597c) re-measure: +11 LOC, no new target — `esm_dim8_bench`
        // parses a mapped plugin.
        // FO3/FNV `XATR` re-measure: +1 LOC, no new target — `esm_dim8_bench`
        // names the new `PlacedRefExtra` field.
        // #7801 re-measure: +2 LOC, no new target — `probe_combat_fixture` prints
        // the Health AVIF key a fixture's `setav` takes.
        // VLM-INT-006 (#6727) re-measure: +150 LOC, no new target — `baked_beam_census --refs`, the live
        // coverage script's denominator. #8098 took 1 LOC back out of `esm_dim8_bench`.
        // #6655 added ambient_package_census.rs (+1 target, +357 LOC) to regenerate
        // the per-master M42 package tables for AIP-DX-003.
        ("plugin", 77, 12572),
        // M47.3 result scripts — `obscript_tools avcodes` aligns the Fallout
        // misc-stat codes and `live` names the quests a script advanced
        // (no new target; the existing triage tool grew).
        ("scripting", 13, 4875),
        // #7420 (Starfield material maps Phase 0) re-measure: +1 — `sf_material_census.rs`, the census the
        // PRD's SMM-OBS-004 / -005 require: per-layer opacity / roughness / metalness / occlusion counts,
        // texture formats and added bytes. The two #3398 probes are one-off research tools it cannot join.
        ("sfmaterial", 3, 1617),
        // TREE Phase 0 (#7446) re-measure: +1 — `spt_census.rs`, which regenerates
        // `crates/spt/docs/tag-census.md`; the crate has no `inspect.rs` for it to join.
        // TREE Phase 0 (#7446) re-measure: +1 — `spt_billboard_census.rs`, which regenerates
        // `crates/spt/docs/billboard-census.md` (billboard framing and the silhouette calibration).
        // TREE Phase 0 (#7446) re-measure: +249 LOC, no new target — the billboard census gained
        // `--split`, which regenerates `crates/spt/docs/species-split.md` (TREE-VER-011).
        // TREE Phase 0 (#7446) re-measure: +382 LOC, no new target — the billboard census gained
        // `--foliage`, which regenerates `crates/spt/docs/foliage-census.md`.
        // TREE Phase 0 (#7446) re-measure: +19 LOC, no new target — the foliage census now reports whether
        // bark texture names ship.
        // TREE Phase 1 (#7447) re-measure: -1 — `spt_tail.rs` examined the bytes past the old reader's stop,
        // and the shared reader now walks to end of file.
        // TREE Phase 1 (#7447) re-measure: +29 LOC, no new target — the tag census gained `--coverage`,
        // which regenerates `crates/spt/docs/coverage.md` (TREE-DEC-005).
        // TREE Phase 2 (#7448) re-measure: +70 LOC, no new target — `--coverage` now reads the masters' `TREE`
        // records and generates every variant (TREE-DEC-008); the billboard census shares its game table.
        // TREE Phase 2 (#7448) re-measure: +1 file / +471 LOC — `spt_compare.rs`, the comparison tool
        // (TREE-VER-001/-016): it reads archives and writes review sheets, so it cannot live in the library.
        // The loading all three report commands share is in `examples/common/corpus.rs`.
        // TREE Phase 2 (#7448) re-measure: +100 LOC, no new target — `spt_compare --readings` loads the tuning
        // models for the search over readings (`recon/fit.rs`).
        // TREE Phase 3 (#7449) re-measure: +1 file / +249 LOC — `spt_review.rs`, the owner's review ledger and the
        // manifest of original trees (TREE-VER-017/-018/-024): it reads the masters and archives, so it cannot
        // live in the library; its hashing and file formats are in `review.rs`.
        // TREE Phase 3 (#7449) re-measure: +297 LOC, no new target — `spt_compare --score` runs self-recognition,
        // recognition and the default-on gate and appends each held-out run to the score record
        // (TREE-VER-019 to -023); `spt_review` checks that record before a held-out verdict (TREE-VER-022).
        // TREE Phase 3 (#7449) re-measure: +31 LOC, no new target — `spt_compare <dir> --held-out` writes the
        // held-out sheets for owner review, refused until the generator version's held-out score is recorded.
        // TREE Phase 3 (#7449) re-measure: +7 LOC, no new target — `spt_review status` ends with each set's
        // approval tally (TREE-VER-012); the counting is `review::Tally`.
        ("spt", 9, 3285),
        // #6195 — `layer_census.rs`, the real-data check that measured each
        // game's normal-map green convention for terrain height generation.
        // NIFAL synthetic-height census (2026-11-08) re-measure: +1 — `tileability_census.rs`, which scores each
        // normal map's wrap-seam exceedance (`Gradients::seam_exceedance`) to decide which materials tile.
        ("terrain-height", 2, 285),
        // M48 Phase 0 (#6643) — three read-only Scaleform censuses whose output is checked in under
        // docs/data/game-ui/: `host_call_sites.rs` (GUI-HOST-001 call sites), `gfx_extension_census.rs`
        // (GUI-GFX-003) and `hud_feed_paths.rs` (GUI-HUD-003); each states its re-run command.
        // Rust 1.100 clippy re-measure: +3 — `type_complexity` aliases and reasoned allows in `host_call_sites.rs` and
        // `hud_feed_paths.rs`, net of a collapsed `if_same_then_else`.
        // #7036 re-measure: +109 — `hud_feed_paths` `layout` / `fonts` / `cat` subcommands (a widget's
        // display list with bounds, the text fields' font classes, an archive entry's bytes), the
        // evidence for the Fallout 4 compass driver and its TSV row (no new target; the tool grew).
        // #6665 re-measure: +15 — `hud_feed_paths` `skyrim cat` / `skyrim fonts` and the font
        // census's `ExportAssets` rows (the evidence for the fontconfig-built font library).
        ("ui", 3, 2403),
    ];
    let by_entry = |root: &std::path::Path| {
        // `crates/<name>/examples` or `byroredux/examples` → crate name.
        root.parent()
            .and_then(|c| c.file_name())
            .and_then(|n| n.to_str())
            .unwrap_or("?")
            .to_string()
    };
    let mut measured: Vec<(String, usize, usize)> = Vec::new();
    for root in hygiene_scan_roots() {
        if !root.is_dir() {
            continue;
        }
        let (files, loc) = count_example_targets(&root);
        measured.push((by_entry(&root), files, loc));
    }
    let mut failures = Vec::new();
    for (name, files, loc) in &measured {
        let Some(&(_, file_cap, loc_cap)) = CEILINGS.iter().find(|(n, _, _)| n == name) else {
            failures.push(format!(
                "{name}: no ceiling entry (measured {files} files / {loc} LOC) — \
                 add the measured pair to CEILINGS (#5856)"
            ));
            continue;
        };
        if *files > file_cap || *loc > loc_cap {
            failures.push(format!(
                "{name}: {files} files / {loc} LOC exceeds ceiling \
                 {file_cap} files / {loc_cap} LOC — fold the new one-liner \
                 into this crate's inspect.rs subcommands, or re-measure and \
                 raise the ceiling here in the same commit (#5856)"
            ));
        }
    }
    assert!(
        failures.is_empty(),
        "example-target ceilings breached:\n{}",
        failures.join("\n"),
    );
}

/// #6183 — every `fn` in `source` as `(name, carries_an_ignore_attribute)`.
///
/// The attribute block above a `fn` is the run of `#[…]` / `//` lines
/// directly over it; the scan walks back until it reaches the previous item
/// (a line ending in `}` or `;` that is not itself an attribute or comment).
fn fns_with_ignore_flag(source: &str) -> Vec<(String, bool)> {
    let lines: Vec<&str> = source.lines().collect();
    let mut out = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        let t = line.trim_start();
        let t = t
            .strip_prefix("pub(crate) ")
            .or_else(|| t.strip_prefix("pub "))
            .unwrap_or(t);
        let Some(rest) = t.strip_prefix("fn ") else {
            continue;
        };
        let name: String = rest
            .chars()
            .take_while(|c| c.is_alphanumeric() || *c == '_')
            .collect();
        let mut ignored = false;
        for prev in lines[..i].iter().rev().take(12) {
            let p = prev.trim();
            if p.starts_with("#[ignore") {
                ignored = true;
                break;
            }
            let is_attr_or_comment = p.starts_with("#[") || p.starts_with("//");
            if !is_attr_or_comment && (p.ends_with('}') || p.ends_with(';')) {
                break;
            }
        }
        out.push((name, ignored));
    }
    out
}

/// #6183 — the source files a `real-data-pins.txt` lane's cargo target compiles
/// its tests from (the same lane → target map as `scripts/run-real-data-pins.sh`).
fn real_data_pin_lane_sources(root: &std::path::Path, lane: &str) -> Option<Vec<String>> {
    let mut sources = Vec::new();
    let mut add_dir = |dir: &str| {
        visit_workspace_rs_files(&root.join(dir), &mut |_, contents| {
            sources.push(contents.to_string());
        });
    };
    match lane {
        "plugin-lib" => add_dir("crates/plugin/src"),
        "scripting-lib" => add_dir("crates/scripting/src"),
        "bin" => add_dir("byroredux/src"),
        "plugin-esm" | "nif-corpus" | "scripting-catalog" => {
            let files: &[&str] = if lane == "plugin-esm" {
                &["crates/plugin/tests/parse_real_esm.rs"]
            } else if lane == "scripting-catalog" {
                &["crates/scripting/tests/condition_catalog_real_data.rs"]
            } else {
                &[
                    "crates/nif/tests/normal_synthesis_corpus.rs",
                    "crates/nif/tests/translation_completeness.rs",
                    "crates/nif/tests/parse_real_nifs.rs",
                ]
            };
            for f in files {
                sources.push(std::fs::read_to_string(root.join(f)).unwrap_or_default());
            }
        }
        _ => return None,
    }
    Some(sources)
}

/// #6183 (TD9-2026-10-19-02) — `.github/real-data-pins.txt` is the closed-HIGH
/// regression net: real-data tests that no default lane runs. Nothing executes it
/// on a hosted runner (the repo has no self-hosted runner, #6182), so a pin that
/// names the wrong lane or a renamed test is invisible until someone runs the
/// pins by hand — two rows had named the `bin` lane for tests that live in
/// `byroredux-nif`. This hosted-runnable guard keeps the list honest: every pin's
/// title must be (a substring of) a real `fn` in the sources its lane's cargo
/// target compiles, and that `fn` must be `#[ignore]`d (else `--ignored` runs
/// nothing and the runner's green-no-op refusal turns the lane red forever).
#[test]
fn every_real_data_pin_names_an_ignored_test_in_its_lane() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let pins = std::fs::read_to_string(root.join(".github/real-data-pins.txt"))
        .expect("`.github/real-data-pins.txt` is the closed-HIGH pin list (#6182); it moved");
    let mut failures = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let mut count = 0usize;
    let mut sources_by_lane: std::collections::HashMap<String, Vec<String>> = Default::default();
    for (idx, raw) in pins.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        count += 1;
        let at = idx + 1;
        let Some((lane, title)) = line.split_once(' ') else {
            failures.push(format!("line {at}: `{line}` is not `<lane> <title>`"));
            continue;
        };
        let title = title.trim();
        if !seen.insert((lane.to_string(), title.to_string())) {
            failures.push(format!("line {at}: duplicate pin `{lane} {title}`"));
            continue;
        }
        if !sources_by_lane.contains_key(lane) {
            match real_data_pin_lane_sources(&root, lane) {
                Some(s) => {
                    sources_by_lane.insert(lane.to_string(), s);
                }
                None => {
                    failures.push(format!("line {at}: unknown lane `{lane}` (pin `{title}`)"));
                    continue;
                }
            }
        }
        let fns: Vec<(String, bool)> = sources_by_lane[lane]
            .iter()
            .flat_map(|src| fns_with_ignore_flag(src))
            .filter(|(name, _)| name.contains(title))
            .collect();
        if fns.is_empty() {
            failures.push(format!(
                "line {at}: no `fn` containing `{title}` in the `{lane}` lane's sources — \
                 the test was renamed, or the pin names the wrong lane"
            ));
        } else if !fns.iter().any(|(_, ignored)| *ignored) {
            failures.push(format!(
                "line {at}: `{title}` matches {} `fn`(s) in the `{lane}` lane but none is \
                 `#[ignore]`d, so the pin's `--ignored` run would match nothing",
                fns.len()
            ));
        }
    }
    assert!(count > 0, "the pin list is empty");
    assert!(
        failures.is_empty(),
        "{} of {count} real-data pin(s) in `.github/real-data-pins.txt` do not resolve:\n{}",
        failures.len(),
        failures.join("\n"),
    );
}

/// #7533 — gates that only their own line of `real-data-gates.yml` runs. The workflow is
/// manual-only (#5905), so a hosted run never executes it: a dropped line or a renamed test
/// would go unnoticed until the next dispatch.
#[test]
fn the_real_data_workflow_runs_the_xwma_audio_and_decode_table_gates() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let read = |path: &str| std::fs::read_to_string(root.join(path)).unwrap_or_else(|e| panic!("{path}: {e}"));
    let workflow = read(".github/workflows/real-data-gates.yml");
    let crates = workflow
        .lines()
        .find_map(|line| line.trim().strip_prefix("for crate in ")?.strip_suffix("; do"))
        .expect("the parsers job loops over its crates");
    assert!(crates.split_whitespace().any(|name| name == "xwma"), "the parsers loop dropped xwma: {crates}");
    // (what the `gate` line runs, the source of its tests, one test it must still run)
    let audio_streams = "crates/audio/tests/support/xwma_stream.rs";
    for (target, source, test) in [
        ("-p byroredux-audio --test voice_corpus", "crates/audio/tests/voice_corpus.rs", "vanilla_fuz_voice_corpus"),
        ("-p byroredux-audio --lib vanilla_xwma_music_corpus", audio_streams, "vanilla_xwma_music_corpus"),
        (
            "-p byroredux-audio --lib vanilla_authored_music_loops_match_source_pcm_at_wraps_and_tail",
            audio_streams,
            "vanilla_authored_music_loops_match_source_pcm_at_wraps_and_tail",
        ),
        (
            "-p byroredux-plugin --test decoded_table_real_data",
            "crates/plugin/tests/decoded_table_real_data.rs",
            "the_skyrim_section_is_current",
        ),
    ] {
        assert!(
            workflow.lines().any(|line| line.trim().starts_with("gate ") && line.trim().ends_with(target)),
            "no `gate` line of real-data-gates.yml runs `{target}`"
        );
        assert!(
            fns_with_ignore_flag(&read(source)).iter().any(|(name, ignored)| *ignored && name == test),
            "`{test}` is no longer an ignored test of {source}, so `{target}` would not run it"
        );
    }
}

/// #6183 — the guard above is only worth having if its scanner tells an
/// `#[ignore]`d test from a plain one and does not bleed across items.
#[test]
fn real_data_pin_scanner_distinguishes_ignored_from_plain_tests() {
    let src = r#"
#[test]
fn plain_unit_test() {}

/// Needs the install.
#[test]
#[ignore = "needs FNV game data on disk"]
fn gated_real_data_test() {}

fn helper_after_a_gated_test() {}

#[test]
#[ignore = "needs installed data"]
pub(crate) fn crate_visible_ignored() {}
"#;
    let fns = fns_with_ignore_flag(src);
    let flag = |name: &str| fns.iter().find(|(n, _)| n == name).map(|(_, f)| *f);
    assert_eq!(flag("plain_unit_test"), Some(false));
    assert_eq!(flag("gated_real_data_test"), Some(true));
    assert_eq!(
        flag("helper_after_a_gated_test"),
        Some(false),
        "an ignore must not leak onto the next item"
    );
    assert_eq!(flag("crate_visible_ignored"), Some(true));
}

/// #6321 — the Z-up → Y-up position swap has one home,
/// `byroredux_core::math::coord::zup_to_yup_pos` (the #1044 consolidation).
/// Tree-LOD billboards and scripted Havok impulses had re-grown inline
/// `Vec3::new(x, z, -y)` copies that a future change to the canonical
/// conversion would miss. Matches the field form (`x, z, -y`, `p.x, p.z,
/// -p.y`) and the index form (`p[0], p[2], -p[1]`) in production code: files
/// named `*_tests.rs` / `tests.rs`, `tests/` directories and `#[cfg(test)]`
/// modules (`source_scan::strip_test_modules`) are skipped, since fixtures may
/// spell the swap out on purpose.
#[test]
fn no_production_vec3_hand_rolls_the_zup_to_yup_swap() {
    let roots = production_scan_roots(false);

    let mut found = Vec::new();
    for root in &roots {
        visit_workspace_rs_files(root, &mut |path, contents| {
            if is_test_source(path) {
                return;
            }
            // Line numbers would be of the stripped text, so name the line.
            let production = byroredux_core::source_scan::strip_test_modules(contents);
            for (_, line) in hand_rolled_zup_swaps(&production) {
                found.push(format!("{}: {}", path.display(), line.trim()));
            }
        });
    }
    assert!(
        found.is_empty(),
        "route these through `byroredux_core::math::coord::zup_to_yup_pos` \
         (`Vec3::from(zup_to_yup_pos(p))`) instead of swapping inline:\n{}",
        found.join("\n"),
    );
}

/// Every `Vec3::new(a, b, -c)` in `src` whose arguments are one value's
/// `(x, z, y)` fields or `[0], [2], [1]` indices, as `(line, text)`.
fn hand_rolled_zup_swaps(src: &str) -> Vec<(usize, &str)> {
    const SUFFIXES: [[&str; 3]; 2] = [["x", "z", "y"], ["[0]", "[2]", "[1]"]];
    let mut hits = Vec::new();
    for (start, _) in src.match_indices("Vec3::new(") {
        let line_start = src[..start].rfind('\n').map_or(0, |i| i + 1);
        let line = src[line_start..].lines().next().unwrap_or("");
        if line.trim_start().starts_with("//") {
            continue;
        }
        let Some(args) = top_level_args(&src[start + "Vec3::new(".len()..]) else {
            continue;
        };
        let [a, b, c] = args.as_slice() else {
            continue;
        };
        let Some(c) = c.strip_prefix('-') else {
            continue;
        };
        let swapped = SUFFIXES.iter().any(|[sx, sz, sy]| {
            match (a.strip_suffix(sx), b.strip_suffix(sz), c.strip_suffix(sy)) {
                (Some(pa), Some(pb), Some(pc)) => pa == pb && pb == pc,
                _ => false,
            }
        }) || scattered_name_swap(a, c);
        if swapped {
            hits.push((src[..start].matches('\n').count() + 1, line));
        }
    }
    hits
}

/// #6472 — the scattered-name spelling: the swap's three arguments share no
/// prefix (`world_x, mid_height + 200.0, -world_y`). Matches an `a` that is a
/// bare `x` or ends in `_x` against a `c` that is a bare `y` or ends in `_y`;
/// a real Y-up literal that happens to look like this must be rewritten or
/// the matcher narrowed, not allowlisted blind.
fn scattered_name_swap(a: &str, c: &str) -> bool {
    let ends = |arg: &str, axis: &str| arg == axis || arg.ends_with(&format!("_{axis}"));
    ends(a, "x") && ends(c, "y")
}

/// The whitespace-stripped top-level arguments of a call whose opening paren
/// has already been consumed, or `None` if it never closes.
fn top_level_args(rest: &str) -> Option<Vec<String>> {
    let (mut depth, mut args, mut current) = (0usize, Vec::new(), String::new());
    for ch in rest.chars() {
        match ch {
            '(' | '[' | '{' => depth += 1,
            ')' if depth == 0 => {
                args.push(current);
                return Some(args);
            }
            ')' | ']' | '}' => depth = depth.saturating_sub(1),
            ',' if depth == 0 => {
                args.push(std::mem::take(&mut current));
                continue;
            }
            _ => {}
        }
        if !ch.is_whitespace() {
            current.push(ch);
        }
    }
    None
}

/// #6321 — the scanner above recognises both spellings the tree used and
/// leaves look-alikes alone.
#[test]
fn zup_swap_scanner_recognises_both_spellings() {
    let src = "let a = Vec3::new(x, z, -y);\n\
               let b = glam::Vec3::new(p[0], p[2],\n    -p[1]);\n\
               let c = Vec3::new(v.x, v.z, -v.y) * f;\n\
               // let d = Vec3::new(x, z, -y);\n\
               let e = Vec3::new(x, y, -z);\n\
               let f = Vec3::new(p[0], q[2], -p[1]);\n\
               let g = Vec3::new(cos, 0.0, -sin);\n\
               let h = Vec3::new(world_x, mid_height + 200.0, -world_y);\n\
               let i = Vec3::new(world_x, h, -world_z);\n";
    let lines: Vec<usize> = hand_rolled_zup_swaps(src).into_iter().map(|(n, _)| n).collect();
    assert_eq!(lines, vec![1, 2, 4, 9]);
}

/// Test files that still hold the dev machine's Steam library root. Every other
/// test region resolves a game through `byroredux_plugin::esm::test_paths`
/// (`*_data_dir()` + `require_or_skip`, #6184), which makes an explicit
/// `BYROREDUX_*_DATA` binding win and lets the strict lane's
/// `BYROREDUX_REQUIRE_GAME_DATA` fail an absent install instead of reporting `ok`.
/// A ratchet: it only shrinks. The crates below `plugin` (`pex`, `audio`, `bsa`,
/// `spt`, …) cannot reach `test_paths` without a new dev-dependency edge, so
/// their files wait here until that is decided.
const HARDCODED_GAME_PATH_ALLOWLIST: &[&str] = &[
    "byroredux/src/asset_provider/material/cdb.rs",
    "byroredux/src/asset_provider/tests/archive_precedence.rs",
    "byroredux/src/asset_provider/tests/facegen_texture_fallback.rs",
    "byroredux/src/asset_provider/tests/fo4_palette_corpus.rs",
    "byroredux/src/asset_provider/tests/loose_override.rs",
    "byroredux/src/cell_loader/lod_support.rs",
    "byroredux/src/cell_loader/precombined.rs",
    "byroredux/src/cell_loader/reference_enable_gate_tests.rs",
    "byroredux/src/cell_loader/references/attach.rs",
    "byroredux/src/cell_loader/references/import_tests.rs",
    "byroredux/src/cell_loader/terrain.rs",
    "byroredux/src/cell_loader/tree_lod_tests.rs",
    "byroredux/src/cell_loader/water.rs",
    "byroredux/src/env_translate/water.rs",
    "byroredux/src/groundcover_translate_tests.rs",
    "byroredux/src/npc_spawn/ai_package.rs",
    "byroredux/src/npc_spawn/tests.rs",
    "byroredux/src/ragdoll_installed_tests.rs",
    "byroredux/src/ragdoll_pose_tests.rs",
    "byroredux/src/systems/animation.rs",
    "byroredux/src/systems/combat_anim.rs",
    "byroredux/src/systems/dialogue_voice.rs",
    "byroredux/tests/m41_phase1bx_skinning.rs",
    "byroredux/tests/skinning_e2e.rs",
    "crates/audio/src/fuz.rs",
    "crates/audio/src/tests.rs",
    "crates/bgsm/tests/parse_all.rs",
    "crates/bsa/src/archive/tests.rs",
    "crates/bsa/tests/ba2_real.rs",
    "crates/bsa/tests/bsa_real.rs",
    "crates/bsa/tests/csg_real.rs",
    "crates/facegen/tests/parse_real_facegen.rs",
    "crates/game-detect/src/vdf.rs",
    "crates/menuxml/tests/fnv_corpus.rs",
    "crates/menuxml/tests/fo3_corpus.rs",
    "crates/menuxml/tests/vanilla_corpus.rs",
    "crates/nif/src/import/mesh/sse_skin_index_space_tests.rs",
    "crates/nif/tests/common/mod.rs",
    "crates/pex/tests/r5_fidelity.rs",
    "crates/scripting/tests/extender_compat_e2e.rs",
    "crates/scripting/tests/pex_recognize_e2e.rs",
    "crates/sfmaterial/tests/real_cdb.rs",
    "crates/spt/tests/parse_real_spt.rs",
    "crates/ui/src/host/tests.rs",
];

/// #6184 — no test region may embed the dev machine's Steam library root: ~35 real-data
/// tests re-inlined it, so a typo'd `BYROREDUX_*_DATA` skipped silently and the
/// strict lane saw `ok` for an absent install (#3850's false green, re-grown).
#[test]
fn no_test_region_hardcodes_the_dev_machine_game_path() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let needle = ["/mnt/data/", "SteamLibrary"].concat();
    let mut offenders = std::collections::BTreeSet::new();
    for scan_root in [root.join("crates"), root.join("byroredux")] {
        visit_workspace_rs_files(&scan_root, &mut |path, contents| {
            let rel = path
                .strip_prefix(&root)
                .unwrap_or(path)
                .components()
                .filter(|c| !matches!(c, std::path::Component::ParentDir | std::path::Component::CurDir))
                .collect::<std::path::PathBuf>();
            let rel = rel.to_string_lossy().replace('\\', "/");
            // `test_paths` owns the literals; examples are dev tools, not tests.
            if rel.ends_with("esm/test_paths.rs") || rel.contains("/examples/") {
                return;
            }
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let in_test_dir = path.components().any(|c| c.as_os_str() == "tests");
            let test_region = if name.ends_with("_tests.rs") || name == "tests.rs" || in_test_dir {
                contents.to_owned()
            } else {
                byroredux_core::source_scan::test_module_text(contents)
            };
            if test_region.contains(&needle) {
                offenders.insert(rel);
            }
        });
    }
    let allowed: std::collections::BTreeSet<String> =
        HARDCODED_GAME_PATH_ALLOWLIST.iter().map(|s| s.to_string()).collect();
    let new: Vec<_> = offenders.difference(&allowed).collect();
    let stale: Vec<_> = allowed.difference(&offenders).collect();
    assert!(
        new.is_empty(),
        "test code hardcodes the dev machine's game path — resolve it with \
         `byroredux_plugin::esm::test_paths::{{fnv,fo3,skyrim_se,…}}_data_dir()` and report a \
         missing install with `test_paths::require_or_skip` (#6184):\n{}",
        new.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"),
    );
    assert!(
        stale.is_empty(),
        "these files no longer hardcode the path — drop them from HARDCODED_GAME_PATH_ALLOWLIST:\n{}",
        stale.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n"),
    );
}

/// The system each `scheduler.add*(stage, system, …)` call in `source` registers: the last
/// path segment of its second argument (`crate::systems::mines::mine_system` →
/// `mine_system`, `crate::systems::make_wander_system()` → `make_wander_system`). Line
/// comments are dropped first so prose that names a call is not read as one.
fn registered_system_names(source: &str) -> Vec<String> {
    let code: String = source
        .lines()
        .map(|line| line.split("//").next().unwrap_or(""))
        .collect::<Vec<_>>()
        .join("\n");
    let mut names = Vec::new();
    let mut rest = code.as_str();
    while let Some(at) = rest.find("scheduler.add") {
        rest = &rest[at + "scheduler.add".len()..];
        let Some(open) = rest.find('(') else { break };
        let mut depth = 0usize;
        let mut close = open;
        for (offset, c) in rest[open..].char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        close = open + offset;
                        break;
                    }
                }
                _ => {}
            }
        }
        let args = &rest[open + 1..close];
        if let Some((_stage, system)) = args.split_once(',') {
            let path: String = system
                .trim_start()
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | ':'))
                .collect();
            if let Some(name) = path.rsplit("::").next().filter(|name| !name.is_empty()) {
                names.push(name.to_string());
            }
        }
        rest = &rest[close..];
    }
    names
}

/// Whether `text` names `ident` as a whole identifier: `make_eat_sleep_system` does not
/// name `sleep_system`.
fn names_identifier(text: &str, ident: &str) -> bool {
    let is_ident = |c: char| c.is_ascii_alphanumeric() || c == '_';
    text.match_indices(ident).any(|(at, _)| {
        !text[..at].chars().next_back().is_some_and(is_ident)
            && !text[at + ident.len()..].chars().next().is_some_and(is_ident)
    })
}

/// #6378 / #6583 — `docs/engine/game-loop.md`'s live-schedule table is the reference an
/// auditor reads for stage order, and it fell behind twice. #6378 found the VATS,
/// AI-package and crime systems missing and pinned those seven by name. The next family
/// (seven M43 story producers) got past that list within a week, and by then 128 of 172
/// registrations were unnamed. The pin is now derived: every system a `scheduler.add*`
/// call under `boot/schedule/` registers (each stage file and Update segment, found on
/// disk) must be named in the table as a whole identifier.
#[test]
fn every_registered_system_is_named_in_the_live_schedule_table() {
    const GAME_LOOP_DOC: &str = include_str!("../../docs/engine/game-loop.md");
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut registered = Vec::new();
    visit_workspace_rs_files(&manifest.join("src/boot/schedule"), &mut |path, contents| {
        let production = byroredux_core::source_scan::production_text_or_whole(contents);
        for name in registered_system_names(production) {
            registered.push((path.strip_prefix(manifest).unwrap_or(path).display().to_string(), name));
        }
    });
    // A scanner that stopped matching would pass on nothing.
    assert!(registered.len() >= 150, "found only {} registrations under boot/schedule/", registered.len());
    let missing: Vec<String> = registered
        .iter()
        .filter(|(_, name)| !names_identifier(GAME_LOOP_DOC, name))
        .map(|(file, name)| format!("{file}: `{name}`"))
        .collect();
    assert!(
        missing.is_empty(),
        "docs/engine/game-loop.md's live-schedule table does not name these registered \
         systems; add each to its stage's row (#6378/#6583):\n{}",
        missing.join("\n"),
    );
}

#[test]
fn schedule_scanner_reads_the_registered_system_and_matches_whole_identifiers() {
    let source = "\
        // scheduler.add_exclusive(Stage::Update, commented_out_system);\n\
        scheduler.add_exclusive(Stage::Update, crate::systems::mines::mine_system);\n\
        scheduler.add_exclusive_with_access(\n    Stage::Late,\n    crate::systems::make_billboard_system(),\n    Access::new().reads::<Foo>(),\n);\n\
        scheduler.add_to_with_access(Stage::Early, player_controller_system, access(a, b));\n";
    assert_eq!(
        registered_system_names(source),
        vec!["mine_system", "make_billboard_system", "player_controller_system"]
    );
    assert!(names_identifier("the `sleep_system` row", "sleep_system"));
    assert!(!names_identifier("`make_eat_sleep_system()`", "sleep_system"));
    assert!(!names_identifier("sleep_systems", "sleep_system"));
}

/// #7113 — `World::find_by_form_id` scans every `FormIdComponent` per call. Production code in the
/// binary resolves a placement through the cached index (`FormIdPool::entity_with_local`, via
/// `resolve_entity_by_global_form_id`) instead; tests may still use the scan.
#[test]
fn no_binary_production_source_scans_for_a_form_id() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let mut found = Vec::new();
    visit_workspace_rs_files(&src, &mut |path, contents| {
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        let in_test_dir = path.components().any(|c| c.as_os_str() == "tests");
        if name.ends_with("_tests.rs") || name == "tests.rs" || in_test_dir {
            return;
        }
        let production = byroredux_core::source_scan::production_text_or_whole(contents);
        for (idx, line) in production.lines().enumerate() {
            let code = line.split("//").next().unwrap_or("");
            if code.contains(".find_by_form_id(") {
                found.push(format!("{}:{}  {}", path.display(), idx + 1, line.trim()));
            }
        }
    });
    assert!(found.is_empty(), "resolve through FormIdPool's index, not a scan (#7113):\n{}", found.join("\n"));
}

/// #7415 — audio decoding runs in process, including test fixtures under the audio source tree.
#[test]
fn audio_source_does_not_spawn_commands() {
    let src = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../crates/audio/src");
    assert!(src.is_dir(), "audio source directory must exist");
    let mut found = Vec::new();
    visit_workspace_rs_files(&src, &mut |path, contents| {
        for (idx, line) in contents.lines().enumerate() {
            if line.contains("Command::new") {
                found.push(format!("{}:{}  {}", path.display(), idx + 1, line.trim()));
            }
        }
    });
    assert!(found.is_empty(), "audio must decode in process (#7415):\n{}", found.join("\n"));
}

/// #7218 — Oblivion's actor values, ruleset and regen lanes are wired (#7010, #7197), so no production source may
/// still name the closed #3768 "pre-AVIF resolver" as what they wait on: that wording had rotted into a dozen
/// comments. The needles are built at run time so this test's own text cannot match.
#[test]
fn no_production_source_names_the_closed_pre_avif_resolver_as_a_blocker() {
    let needles = [format!("pre-{}", "AVIF resolver"), format!("#{}", 3768)];
    let mut found = Vec::new();
    for root in production_scan_roots(false) {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            if is_test_source(path) {
                return;
            }
            let production = byroredux_core::source_scan::strip_test_modules(contents);
            for (n, line) in production.lines().enumerate() {
                if needles.iter().any(|needle| line.contains(needle.as_str())) {
                    found.push(format!("{}:{}  {}", path.display(), n + 1, line.trim()));
                }
            }
        });
    }
    assert!(
        found.is_empty(),
        "production source still names the closed #3768 pre-AVIF resolver as a blocker; Oblivion's actor values \
         are engine-supplied and wired (#7010):\n{}",
        found.join("\n")
    );
}

/// Keep production file replacement on the shared durability path (#7483).
#[test]
fn production_file_replacement_uses_the_shared_atomic_writer() {
    use byroredux_core::source_scan::{strip_comments, strip_test_modules};

    let rename = concat!("fs::", "rename");
    let mut found = Vec::new();
    for root in production_scan_roots(false) {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            if is_test_source(path)
                || path.ends_with("crates/core/src/atomic_file.rs")
                || !contents.contains(rename)
            {
                return;
            }
            let production = strip_comments(&strip_test_modules(contents));
            if production.split(rename).skip(1).any(|tail| tail.trim_start().starts_with('(')) {
                found.push(path.display().to_string());
            }
        });
    }
    assert!(
        found.is_empty(),
        "use atomic_file::atomic_write for production file replacement (#7483):\n{}",
        found.join("\n")
    );
}

/// #7927 / #7928 (regression of #7527) — the player's reference `0x14` and the
/// currency form `0x0F` each have one definition
/// (`byroredux_plugin::esm::records::actor::PLAYER_REFERENCE`,
/// `byroredux_scripting::guards::CURRENCY_FORM`). Private copies kept returning
/// with each new consumer, so no production source may declare a `u32` constant
/// with either value besides those two; a per-game name aliases the shared one
/// (`use … CURRENCY_FORM as CAPS;`). Test modules may spell the values out.
#[test]
fn no_production_source_redeclares_the_player_reference_or_currency_form() {
    let canonical = [
        "crates/plugin/src/esm/records/actor/mod.rs",
        "crates/scripting/src/guards.rs",
    ];
    let mut found = Vec::new();
    for root in production_scan_roots(false) {
        visit_workspace_rs_files(&root, &mut |path, contents| {
            let shown = path.to_string_lossy().replace('\\', "/");
            if is_test_source(path) || canonical.iter().any(|c| shown.ends_with(c)) {
                return;
            }
            let production = byroredux_core::source_scan::production_text_or_whole(contents);
            for (idx, line) in production.lines().enumerate() {
                let code = line.split("//").next().unwrap_or("");
                let compact: String = code.split_whitespace().collect::<String>().to_ascii_lowercase();
                if !compact.contains("const") || !compact.contains(":u32=") {
                    continue;
                }
                let value = compact.rsplit(":u32=").next().unwrap_or("").trim_end_matches(';');
                let digits: String = value.trim_start_matches("0x").chars().filter(|c| *c != '_').collect();
                if value.starts_with("0x") && matches!(digits.trim_start_matches('0'), "14" | "f") {
                    found.push(format!("{shown}:{}  {}", idx + 1, line.trim()));
                }
            }
        });
    }
    assert!(
        found.is_empty(),
        "use PLAYER_REFERENCE / CURRENCY_FORM (alias it for a per-game name), \
         not a private copy (#7527, #7927, #7928):\n{}",
        found.join("\n")
    );
}

/// The `.rs` files `source` pulls into the build through `include!("x.rs")`,
/// `#[path = "x.rs"]` and `mod x;` (also inside inline `mod x { … }` blocks),
/// each with whether its own child modules sit beside it, as for `mod.rs`.
/// `file_dir` is where `source` lives; `child_dir` is where its `mod x;` resolves.
fn linked_sources(
    source: &str,
    file_dir: &std::path::Path,
    child_dir: &std::path::Path,
) -> Vec<(std::path::PathBuf, bool)> {
    let mut found = Vec::new();
    let mut mounted: Option<String> = None;
    // Open inline modules as (indentation, name); rustfmt closes each with a
    // `}` at the indentation of its `mod` line.
    let mut inline: Vec<(usize, String)> = Vec::new();
    for raw in source.lines() {
        let mut line = raw.trim();
        let indent = raw.len() - raw.trim_start().len();
        if line.starts_with("//") {
            continue;
        }
        if line == "}" && inline.last().is_some_and(|(open, _)| *open == indent) {
            inline.pop();
            continue;
        }
        if let Some((_, rest)) = line.split_once("include!(\"") {
            if let Some((path, _)) = rest.split_once('"') {
                found.push((file_dir.join(path), true));
            }
        }
        // Attributes may share the line with the `mod` they apply to.
        while line.starts_with("#[") {
            if let Some(rest) = line.strip_prefix("#[path = \"") {
                mounted = rest.split_once('"').map(|(path, _)| path.to_string());
            }
            line = line.split_once(']').map_or("", |(_, rest)| rest.trim_start());
        }
        if line.is_empty() {
            continue;
        }
        let item = match line.strip_prefix("pub") {
            Some(rest) if rest.starts_with('(') => {
                rest.split_once(')').map_or("", |(_, item)| item)
            }
            Some(rest) => rest,
            None => line,
        };
        let path = mounted.take();
        let Some(rest) = item.trim_start().strip_prefix("mod ") else {
            continue;
        };
        let dir = inline
            .iter()
            .fold(child_dir.to_path_buf(), |dir, (_, name)| dir.join(name));
        if let Some((name, _)) = rest.split_once(';') {
            let name = name.trim().trim_start_matches("r#");
            match path {
                // Outside an inline block a path is relative to the file's own directory.
                Some(path) if inline.is_empty() => found.push((file_dir.join(path), true)),
                Some(path) => found.push((dir.join(path), true)),
                None => {
                    found.push((dir.join(format!("{name}.rs")), false));
                    found.push((dir.join(name).join("mod.rs"), true));
                }
            }
        } else if let Some(name) = rest.strip_suffix('{') {
            inline.push((indent, name.trim().to_string()));
        }
    }
    found
}

/// The root files of a package's Cargo targets: the auto-discovered layout plus
/// every `path = "….rs"` its manifest names.
fn cargo_target_roots(package: &std::path::Path) -> Vec<std::path::PathBuf> {
    let mut roots: Vec<_> = ["build.rs", "src/lib.rs", "src/main.rs"]
        .iter()
        .map(|file| package.join(file))
        .collect();
    for dir in ["src/bin", "examples", "tests", "benches"] {
        let Ok(entries) = std::fs::read_dir(package.join(dir)) else {
            continue;
        };
        for path in entries.flatten().map(|entry| entry.path()) {
            if path.is_dir() {
                roots.push(path.join("main.rs"));
            } else {
                roots.push(path);
            }
        }
    }
    let manifest = std::fs::read_to_string(package.join("Cargo.toml")).unwrap_or_default();
    roots.extend(manifest.lines().filter_map(|line| {
        let value = line.trim().strip_prefix("path")?.trim_start().strip_prefix('=')?;
        let path = value.trim().trim_matches('"');
        path.ends_with(".rs").then(|| package.join(path))
    }));
    roots.retain(|root| root.extension().is_some_and(|ext| ext == "rs") && root.is_file());
    roots
}

/// The `.rs` files under `package` that no Cargo target reaches.
fn uncompiled_sources(package: &std::path::Path) -> Vec<std::path::PathBuf> {
    let canonical = |path: &std::path::Path| path.canonicalize().ok();
    let mut reached = std::collections::HashSet::new();
    // (file, whether its child modules sit beside it, as for `mod.rs`)
    let mut open: Vec<_> = cargo_target_roots(package)
        .iter()
        .filter_map(|root| canonical(root))
        .map(|root| (root, true))
        .collect();
    while let Some((file, beside)) = open.pop() {
        if !reached.insert(file.clone()) {
            continue;
        }
        let Ok(source) = std::fs::read_to_string(&file) else {
            continue;
        };
        let file_dir = file.parent().expect("a source file has a directory");
        let is_mod_rs = beside || file.file_name().is_some_and(|name| name == "mod.rs");
        let child_dir = if is_mod_rs {
            file_dir.to_path_buf()
        } else {
            file.with_extension("")
        };
        open.extend(
            linked_sources(&source, file_dir, &child_dir)
                .into_iter()
                .filter_map(|(linked, beside)| Some((canonical(&linked)?, beside))),
        );
    }
    let mut orphans = Vec::new();
    visit_workspace_rs_files(package, &mut |path, _| {
        if canonical(path).is_some_and(|path| !reached.contains(&path)) {
            orphans.push(path.to_path_buf());
        }
    });
    orphans.sort();
    orphans
}

/// #8087 (second occurrence of #8002's class) — a `.rs` file no `mod` line
/// reaches is never compiled, so it can cite requirement IDs and fail to build
/// for weeks while reading as shipped code.
#[test]
fn every_rust_source_file_is_compiled() {
    let manifest = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut packages = vec![manifest.to_path_buf()];
    for group in ["../crates", "../tools"] {
        let entries = std::fs::read_dir(manifest.join(group)).expect("workspace member directory");
        packages.extend(
            entries
                .flatten()
                .map(|entry| entry.path())
                .filter(|path| path.join("Cargo.toml").is_file()),
        );
    }
    let orphans: Vec<String> = packages
        .iter()
        .flat_map(|package| uncompiled_sources(package))
        .map(|path| path.display().to_string())
        .collect();
    assert!(
        orphans.is_empty(),
        "{} `.rs` file(s) no Cargo target reaches, so they are never compiled — \
         declare each with a `mod` line or delete it (#8087):\n{}",
        orphans.len(),
        orphans.join("\n"),
    );
}

#[test]
fn the_uncompiled_source_scan_follows_every_mount_and_names_the_rest() {
    let package = std::env::temp_dir().join(format!("byro-orphan-scan-{}", std::process::id()));
    let write = |file: &str, lines: &[&str]| {
        let path = package.join(file);
        std::fs::create_dir_all(path.parent().expect("fixture dir")).expect("fixture dir");
        std::fs::write(path, lines.join("\n")).expect("fixture file");
    };
    write("Cargo.toml", &["[[example]]", "path = \"examples/census/run.rs\""]);
    write(
        "src/lib.rs",
        &["pub(crate) mod plain;", "#[cfg(test)] mod folder;", "// mod commented;"],
    );
    write(
        "src/plain.rs",
        &[
            "mod child;",
            "#[cfg(test)]",
            "#[path = \"mounted.rs\"]",
            "mod tests;",
            "mod inline {",
            "    mod nested;",
            "}",
            "mod after;",
        ],
    );
    write("src/plain/inline/nested.rs", &[""]);
    write("src/plain/after.rs", &[""]);
    write("src/plain/child.rs", &[""]);
    write("src/mounted.rs", &["mod beside;"]);
    write("src/beside.rs", &[""]);
    write("src/folder/mod.rs", &["include!(\"pasted.rs\");"]);
    write("src/folder/pasted.rs", &[""]);
    write("examples/census/run.rs", &[""]);
    write("src/commented.rs", &[""]);
    write("src/orphan.rs", &["mod only_from_the_orphan;"]);
    write("src/orphan/only_from_the_orphan.rs", &[""]);

    let found = uncompiled_sources(&package);
    let found: Vec<_> = found
        .iter()
        .map(|path| path.strip_prefix(&package).expect("inside the fixture"))
        .collect();
    std::fs::remove_dir_all(&package).expect("fixture cleanup");

    // Path order: the `orphan/` directory sorts before `orphan.rs`.
    let expected = ["src/commented.rs", "src/orphan/only_from_the_orphan.rs", "src/orphan.rs"];
    assert_eq!(found, expected.map(std::path::Path::new));
}
