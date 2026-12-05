//! `.pex` corpus smoke test — parse every compiled script in one or more
//! real game archives and report coverage, to shake out format edge cases
//! in the reader and the decompiler.
//!
//! Handles both BSA (Skyrim) and BA2 (FO4 / FO76 / Starfield) by file
//! extension. For each `.pex` it runs [`byroredux_pex::parse`] and tallies
//! successes/failures, the script-type distribution, an opcode histogram
//! (so we can see which opcodes vanilla content actually exercises), and
//! the first handful of failures verbatim.
//!
//! Usage:
//! ```bash
//! cargo run --release -p byroredux-pex --example pex_corpus_smoke -- \
//!     "/path/to/Skyrim Special Edition/Data/Skyrim - Misc.bsa" \
//!     "/path/to/Fallout 4/Data/Fallout4 - Misc.ba2"
//! ```

use std::collections::BTreeMap;

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_pex::{
    decompile::decompile_script, parse, CallScope, CallTarget, OpCode, ScriptType, MAX_OPCODE,
};

/// Minimal archive abstraction over the two container formats — both
/// expose `list_files` + `extract`.
enum Archive {
    Bsa(BsaArchive),
    Ba2(Ba2Archive),
}

impl Archive {
    fn open(path: &str) -> std::io::Result<Self> {
        if path.to_ascii_lowercase().ends_with(".ba2") {
            Ok(Archive::Ba2(Ba2Archive::open(path)?))
        } else {
            Ok(Archive::Bsa(BsaArchive::open(path)?))
        }
    }
    fn list_files(&self) -> Vec<&str> {
        match self {
            Archive::Bsa(a) => a.list_files(),
            Archive::Ba2(a) => a.list_files(),
        }
    }
    fn extract(&self, path: &str) -> std::io::Result<Vec<u8>> {
        match self {
            Archive::Bsa(a) => a.extract(path),
            Archive::Ba2(a) => a.extract(path),
        }
    }
}

#[derive(Default)]
struct Stats {
    total: usize,
    ok: usize,
    failed: usize,
    by_type: BTreeMap<&'static str, usize>,
    opcode_hist: BTreeMap<u8, u64>,
    failures: Vec<(String, String)>,
    max_instr_fn: (String, usize),
    objects_with_no_object: usize,
    // The call-site scan must reach the end of every vanilla script: a stop at
    // its copy budget means the budget is too small for real content.
    max_call_copy: (String, usize),
    call_scan_stopped: usize,
    // Decompiler pass (parse → CFG → lift → reconstruct → lower to AST).
    decompiled_ok: usize,
    decompiled_err: usize,
    decompiled_panic: usize,
    decompile_failures: Vec<(String, String)>,
    // #3017 — a decompile that returns `Ok` with a wrong-shaped tree
    // previously scored identically to a correct one (`decompiled_ok`
    // just counts `Ok(Ok(_))`, throwing the `Script` away unread). This
    // tracks decompiles whose top-level item count doesn't match what
    // `decompile_script`'s own documented item-production rule predicts
    // from the source `Pex` object — a real, if coarse, shape check.
    decompiled_shape_mismatch: usize,
    shape_mismatch_examples: Vec<(String, String)>,
}

/// The exact number of top-level [`byroredux_papyrus::ast::ScriptItem`]s
/// `decompile_script` produces for `object`, derived from its own
/// rule (`decompile/script.rs::lower`): one item per struct definition
/// (FO4+ — Skyrim objects carry none, and the reader models that with an
/// always-empty `struct_infos`), one item per variable that does not back an
/// auto property (the property item carries it), one per property,
/// one per function in the auto/default state, and one per NAMED state
/// (bundling that whole state's functions into a single `State` item,
/// however many functions it holds). A `Script.body.len()` that disagrees
/// with this count — while `decompile_script` still returned `Ok` — means
/// the tree shape drifted from what the source actually authored, exactly
/// the "wrong AST scores as a success" gap #3017 filed.
fn expected_top_level_item_count(object: &byroredux_pex::Object) -> usize {
    let non_synthetic_vars = object
        .variables
        .iter()
        .filter(|v| {
            !object.properties.iter().any(|p| {
                p.auto_var_name
                    .as_deref()
                    .is_some_and(|n| n.eq_ignore_ascii_case(&v.name))
            })
        })
        .count();
    let mut items = non_synthetic_vars + object.properties.len() + object.struct_infos.len();
    for state in &object.states {
        // #4319 — script scope is the empty-named state, not the auto state.
        // This used to call the decompiler's own auto-state predicate
        // (#3943), which kept the two in agreement — on the same wrong rule,
        // so the 983 inverted vanilla scripts never showed as a mismatch.
        if state.name.is_empty() {
            items += state.functions.len();
        } else {
            items += 1;
        }
    }
    items
}

fn type_name(t: ScriptType) -> &'static str {
    match t {
        ScriptType::Skyrim => "Skyrim",
        ScriptType::Fallout4 => "Fallout4",
        ScriptType::Fallout76 => "Fallout76",
        ScriptType::Starfield => "Starfield",
    }
}

/// Run the call-site scan and measure the string bytes its records hold.
fn tally_call_sites(pex: &byroredux_pex::Pex, name: &str, stats: &mut Stats) {
    let scan = pex.call_sites();
    if scan.diagnostics.iter().any(|d| d.message.contains("copy budget")) {
        stats.call_scan_stopped += 1;
        eprintln!("!! {name}: call-site scan stopped at its copy budget");
    }
    let copied: usize = scan
        .calls
        .iter()
        .map(|call| {
            let scope = match &call.scope {
                CallScope::StateFunction { state, function } => state.len() + function.len(),
                CallScope::PropertyGetter { property } | CallScope::PropertySetter { property } => property.len(),
            };
            let target = match &call.target {
                CallTarget::StaticType(t) | CallTarget::ParentType(t) => t.len(),
                CallTarget::Receiver(r) => r.as_ref().map_or(0, String::len),
            };
            let receiver_type = call.receiver_type.as_ref().map_or(0, String::len);
            call.source_file.len() + call.object.len() + scope + target + call.function.len() + receiver_type
        })
        .sum();
    if copied > stats.max_call_copy.1 {
        stats.max_call_copy = (name.to_owned(), copied);
    }
}

fn tally(pex: &byroredux_pex::Pex, name: &str, stats: &mut Stats) {
    *stats.by_type.entry(type_name(pex.script_type)).or_default() += 1;
    if pex.objects.is_empty() {
        stats.objects_with_no_object += 1;
    }
    for obj in &pex.objects {
        let func_iter = obj.states.iter().flat_map(|s| s.functions.iter()).chain(
            obj.properties
                .iter()
                .flat_map(|p| p.read_function.iter().chain(p.write_function.iter())),
        );
        for f in func_iter {
            if f.instructions.len() > stats.max_instr_fn.1 {
                stats.max_instr_fn = (format!("{name}:{}", f.name), f.instructions.len());
            }
            for ins in &f.instructions {
                *stats.opcode_hist.entry(ins.op as u8).or_default() += 1;
            }
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.is_empty() {
        eprintln!("usage: pex_corpus_smoke <archive.bsa|archive.ba2> [more...]");
        std::process::exit(2);
    }

    let mut stats = Stats::default();
    for path in &args {
        let arch = match Archive::open(path) {
            Ok(a) => a,
            Err(e) => {
                eprintln!("!! could not open {path}: {e}");
                continue;
            }
        };
        let pex_files: Vec<String> = arch
            .list_files()
            .into_iter()
            .filter(|f| f.to_ascii_lowercase().ends_with(".pex"))
            .map(|s| s.to_string())
            .collect();
        eprintln!("{path}: {} .pex files", pex_files.len());

        for f in pex_files {
            stats.total += 1;
            let data = match arch.extract(&f) {
                Ok(d) => d,
                Err(e) => {
                    stats.failed += 1;
                    if stats.failures.len() < 25 {
                        stats.failures.push((f.clone(), format!("extract: {e}")));
                    }
                    continue;
                }
            };
            match parse(&data) {
                Ok(pex) => {
                    stats.ok += 1;
                    tally(&pex, &f, &mut stats);
                    tally_call_sites(&pex, &f, &mut stats);
                    // Decompile too — catch panics so one bad script can't
                    // abort the whole corpus sweep.
                    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        decompile_script(&pex)
                    })) {
                        Ok(Ok(script)) => {
                            stats.decompiled_ok += 1;
                            // #3017 — inspect the returned Script instead
                            // of discarding it: a decompile that "succeeds"
                            // but produces the wrong number of top-level
                            // items (a dropped function, a state collapsed
                            // into nothing, …) must not score identically
                            // to a correct one.
                            if let Some(object) = pex.main_object() {
                                let expected = expected_top_level_item_count(object);
                                if script.body.len() != expected {
                                    stats.decompiled_shape_mismatch += 1;
                                    if stats.shape_mismatch_examples.len() < 25 {
                                        stats.shape_mismatch_examples.push((
                                            f.clone(),
                                            format!(
                                                "expected {expected} top-level items, got {}",
                                                script.body.len()
                                            ),
                                        ));
                                    }
                                }
                            }
                        }
                        Ok(Err(e)) => {
                            stats.decompiled_err += 1;
                            if stats.decompile_failures.len() < 25 {
                                stats.decompile_failures.push((f.clone(), e.to_string()));
                            }
                        }
                        Err(_) => {
                            stats.decompiled_panic += 1;
                            if stats.decompile_failures.len() < 25 {
                                stats
                                    .decompile_failures
                                    .push((f.clone(), "PANIC".to_string()));
                            }
                        }
                    }
                }
                Err(e) => {
                    stats.failed += 1;
                    if stats.failures.len() < 25 {
                        stats.failures.push((f.clone(), e.to_string()));
                    }
                }
            }
        }
    }

    println!("\n==== .pex corpus smoke ====");
    println!(
        "total {}  ok {}  failed {}",
        stats.total, stats.ok, stats.failed
    );
    println!("by script type: {:?}", stats.by_type);
    println!(
        "largest function: {} ({} instructions)",
        stats.max_instr_fn.0, stats.max_instr_fn.1
    );
    println!(
        "call-site scan: {} stopped at the copy budget; most copied {} bytes ({})",
        stats.call_scan_stopped, stats.max_call_copy.1, stats.max_call_copy.0
    );
    if stats.objects_with_no_object > 0 {
        println!("files with zero objects: {}", stats.objects_with_no_object);
    }

    println!("\nopcode coverage (count across corpus):");
    let mut unseen = Vec::new();
    for b in 0..MAX_OPCODE {
        let op = OpCode::from_u8(b).unwrap();
        let n = stats.opcode_hist.get(&b).copied().unwrap_or(0);
        if n == 0 {
            unseen.push(op.name());
        } else {
            println!("  {:<28} {}", op.name(), n);
        }
    }
    if !unseen.is_empty() {
        println!("  (never seen: {})", unseen.join(", "));
    }

    if !stats.failures.is_empty() {
        println!("\nfirst {} parse failures:", stats.failures.len());
        for (name, err) in &stats.failures {
            println!("  {name}: {err}");
        }
    }

    let dtot = stats.decompiled_ok + stats.decompiled_err + stats.decompiled_panic;
    if dtot > 0 {
        let pct = 100.0 * stats.decompiled_ok as f64 / dtot as f64;
        println!(
            "\ndecompile → AST: ok {} ({pct:.1}%)  err {}  panic {}",
            stats.decompiled_ok, stats.decompiled_err, stats.decompiled_panic
        );
        if !stats.decompile_failures.is_empty() {
            println!(
                "first {} decompile failures:",
                stats.decompile_failures.len()
            );
            for (name, err) in &stats.decompile_failures {
                println!("  {name}: {err}");
            }
        }
        if stats.decompiled_shape_mismatch > 0 {
            println!(
                "\ndecompile shape mismatches (Ok but wrong top-level item count): {}",
                stats.decompiled_shape_mismatch
            );
            for (name, detail) in &stats.shape_mismatch_examples {
                println!("  {name}: {detail}");
            }
        }
    }

    // Non-zero exit on any parse failure, decompile error, decompile panic,
    // shape mismatch or call-site scan stopped at its budget so this is usable as a gate for the "100% decompile,
    // zero shape mismatches" claim (#5883) — not just for the parse rate.
    let regressions = stats.decompiled_err + stats.decompiled_panic + stats.decompiled_shape_mismatch;
    if stats.failed > 0 || regressions > 0 || stats.call_scan_stopped > 0 {
        if regressions > 0 {
            eprintln!(
                "FAIL: {} decompile error(s), {} panic(s), {} shape mismatch(es)",
                stats.decompiled_err, stats.decompiled_panic, stats.decompiled_shape_mismatch
            );
        }
        std::process::exit(1);
    }
}
