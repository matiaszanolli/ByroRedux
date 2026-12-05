//! Record, or compare against, what `parse` and `decompile_script` produce
//! for every `.pex` in a set of script sources.
//!
//! ```bash
//! # record
//! cargo run --release -p byroredux-pex --example pex_golden -- \
//!     record <out_dir> <source>...
//! # compare a build against a recording; writes the differing outputs and a report
//! cargo run --release -p byroredux-pex --example pex_golden -- \
//!     compare <golden_dir> <out_dir> <source>...
//! ```
//!
//! A source is a `.bsa` / `.ba2` archive or a directory searched for loose
//! `.pex` files. Each source's outputs go under a folder named after it.
//! For each script `<path>`, `<path>.parse` holds `{:#?}` of `parse`'s
//! result and `<path>.decompile` holds `{:#?}` of `decompile_script`'s
//! (spans included; decompiled spans are all zero). A panic is recorded as
//! `PANIC: <message>`. Each script runs on its own 2 MiB-stack thread, the
//! size of a worker thread, so a stack overflow aborts the run.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_pex::{decompile::decompile_script, parse};

fn label_of(source: &Path) -> String {
    let name = source.file_name().unwrap().to_string_lossy().to_string();
    let parent = source
        .parent()
        .and_then(|p| p.parent())
        .and_then(|p| p.file_name())
        .map(|s| s.to_string_lossy().to_string())
        .unwrap_or_default();
    format!("{parent}__{name}").replace([' ', '\'', '[', ']', '(', ')'], "_")
}

/// `(path inside the source, bytes)` for every `.pex`, sorted by path.
fn scripts(source: &Path) -> Vec<(String, Vec<u8>)> {
    let lower = source.to_string_lossy().to_ascii_lowercase();
    let mut out = Vec::new();
    if source.is_dir() {
        let mut stack = vec![source.to_path_buf()];
        while let Some(dir) = stack.pop() {
            for entry in fs::read_dir(&dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    stack.push(path);
                } else if path.extension().is_some_and(|e| e.eq_ignore_ascii_case("pex")) {
                    let rel = path.strip_prefix(source).unwrap().to_string_lossy().replace('\\', "/");
                    out.push((rel, fs::read(&path).unwrap()));
                }
            }
        }
    } else if lower.ends_with(".ba2") {
        let archive = Ba2Archive::open(source).expect("ba2 opens");
        for f in archive.list_files() {
            if f.to_ascii_lowercase().ends_with(".pex") {
                out.push((f.replace('\\', "/"), archive.extract(f).expect("extract")));
            }
        }
    } else {
        let archive = BsaArchive::open(source).expect("bsa opens");
        for f in archive.list_files() {
            if f.to_ascii_lowercase().ends_with(".pex") {
                out.push((f.replace('\\', "/"), archive.extract(f).expect("extract")));
            }
        }
    }
    out.sort_by(|a, b| a.0.to_ascii_lowercase().cmp(&b.0.to_ascii_lowercase()));
    out
}

fn panic_text(e: Box<dyn std::any::Any + Send>) -> String {
    let msg = e
        .downcast_ref::<String>()
        .cloned()
        .or_else(|| e.downcast_ref::<&str>().map(|s| s.to_string()))
        .unwrap_or_else(|| "<non-string panic>".into());
    format!("PANIC: {msg}")
}

/// `(parse text, decompile text)` for one script.
fn run(bytes: Vec<u8>) -> (String, String) {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(move || {
            let parsed = std::panic::catch_unwind(|| parse(&bytes));
            match parsed {
                Err(e) => (panic_text(e), "NOT RUN: parse panicked".into()),
                Ok(Err(e)) => (format!("{:#?}", Err::<(), _>(e)), "NOT RUN: parse failed".into()),
                Ok(Ok(pex)) => {
                    let parse_text = format!("{:#?}", Ok::<_, ()>(&pex));
                    let dec = std::panic::catch_unwind(|| decompile_script(&pex));
                    let dec_text = match dec {
                        Err(e) => panic_text(e),
                        Ok(r) => format!("{r:#?}"),
                    };
                    (parse_text, dec_text)
                }
            }
        })
        .unwrap()
        .join()
        .unwrap()
}

fn write(path: &Path, text: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, text).unwrap();
}

fn main() {
    std::panic::set_hook(Box::new(|_| {}));
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, golden, out, sources): (&str, Option<PathBuf>, PathBuf, &[String]) = match args[0].as_str() {
        "record" => ("record", None, PathBuf::from(&args[1]), &args[2..]),
        "compare" => ("compare", Some(PathBuf::from(&args[1])), PathBuf::from(&args[2]), &args[3..]),
        _ => panic!("usage: pex_golden record <out> <source>... | compare <golden> <out> <source>..."),
    };
    let threads = std::thread::available_parallelism().map_or(8, |n| n.get());
    let mut report = String::new();
    let mut totals: BTreeMap<&str, usize> = BTreeMap::new();
    for source in sources {
        let source = Path::new(source);
        let label = label_of(source);
        let list = scripts(source);
        let next = AtomicUsize::new(0);
        let results: Mutex<Vec<(usize, &'static str)>> = Mutex::new(Vec::new());
        std::thread::scope(|s| {
            for _ in 0..threads {
                s.spawn(|| loop {
                    let i = next.fetch_add(1, Ordering::Relaxed);
                    let Some((path, bytes)) = list.get(i) else { break };
                    let (p, d) = run(bytes.clone());
                    let base = out.join(&label).join(path);
                    let verdict = match &golden {
                        None => {
                            write(&base.with_extension("pex.parse"), &p);
                            write(&base.with_extension("pex.decompile"), &d);
                            "recorded"
                        }
                        Some(g) => {
                            let gbase = g.join(&label).join(path);
                            let gp = fs::read_to_string(gbase.with_extension("pex.parse")).unwrap_or_default();
                            let gd = fs::read_to_string(gbase.with_extension("pex.decompile")).unwrap_or_default();
                            let parse_same = gp == p;
                            let dec_same = gd == d;
                            if !parse_same {
                                write(&base.with_extension("pex.parse"), &p);
                            }
                            if !dec_same {
                                write(&base.with_extension("pex.decompile"), &d);
                            }
                            let golden_ok = gd.starts_with("Ok(");
                            let new_ok = d.starts_with("Ok(");
                            match (parse_same, dec_same) {
                                (true, true) => "same",
                                (false, _) => "parse differs",
                                (true, false) if golden_ok && new_ok => "decompile differs",
                                (true, false) if golden_ok => "decompile now fails",
                                (true, false) if new_ok => "decompile now succeeds",
                                (true, false) => "decompile error differs",
                            }
                        }
                    };
                    results.lock().unwrap().push((i, verdict));
                });
            }
        });
        let mut results = results.into_inner().unwrap();
        results.sort();
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (i, verdict) in &results {
            *counts.entry(verdict).or_default() += 1;
            *totals.entry(verdict).or_default() += 1;
            if !matches!(*verdict, "same" | "recorded") {
                report.push_str(&format!("{verdict}\t{label}/{}\n", list[*i].0));
            }
        }
        println!("{label}: {} scripts {counts:?}", list.len());
    }
    println!("TOTAL ({mode}): {totals:?}");
    write(&out.join("report.txt"), &report);
}
