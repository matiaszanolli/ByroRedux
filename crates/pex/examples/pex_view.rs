//! Dev tool: disassemble every function of a script found in a source.
//! `pex_view <source> <path-substring> [function-substring]`
use std::fs;
use std::path::Path;

use byroredux_bsa::{Ba2Archive, BsaArchive};
use byroredux_pex::{Function, Value, parse};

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
                } else if path
                    .extension()
                    .is_some_and(|e| e.eq_ignore_ascii_case("pex"))
                {
                    let rel = path
                        .strip_prefix(source)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/");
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
    out
}

fn val(v: &Value) -> String {
    match v {
        Value::Integer(i) => format!("{i}"),
        Value::Float(f) => format!("{f:?}f"),
        Value::Str(s) => format!("{s:?}"),
        Value::Identifier(s) => format!("%{s}"),
        Value::None => "none".into(),
        Value::Bool(b) => format!("{b}"),
    }
}

fn dump(label: &str, f: &Function) {
    println!(
        "\n== {label} {} -> {} flags={} uf={}",
        f.name, f.return_type_name, f.flags, f.user_flags
    );
    println!(
        "   params: {:?}",
        f.params
            .iter()
            .map(|p| format!("{} {}", p.type_name, p.name))
            .collect::<Vec<_>>()
    );
    println!(
        "   locals: {:?}",
        f.locals
            .iter()
            .map(|p| format!("{} {}", p.type_name, p.name))
            .collect::<Vec<_>>()
    );
    for (i, ins) in f.instructions.iter().enumerate() {
        let mut line = format!("  {i:3} {:<14}", ins.op.name());
        for a in &ins.args {
            line.push(' ');
            line.push_str(&val(a));
        }
        if !ins.var_args.is_empty() {
            line.push_str(" |");
            for a in &ins.var_args {
                line.push(' ');
                line.push_str(&val(a));
            }
        }
        println!("{line}");
    }
}

fn main() {
    let a: Vec<String> = std::env::args().skip(1).collect();
    let want = a[1].to_ascii_lowercase();
    let want_fn = a.get(2).map(|s| s.to_ascii_lowercase());
    for (path, bytes) in scripts(Path::new(&a[0])) {
        if !path.to_ascii_lowercase().contains(&want) {
            continue;
        }
        println!("##### {path}");
        let pex = parse(&bytes).unwrap();
        println!("{:?} {:?}", pex.script_type, pex.header);
        println!("user_flags: {:?}", pex.user_flags);
        for o in &pex.objects {
            println!(
                "object {} : {} doc={:?} const={} uf={} auto={:?}",
                o.name,
                o.parent_class_name,
                o.doc_string,
                o.const_flag,
                o.user_flags,
                o.auto_state_name
            );
            for s in &o.struct_infos {
                println!(
                    "  struct {} {:?}",
                    s.name,
                    s.members
                        .iter()
                        .map(|m| (&m.name, &m.type_name, &m.value))
                        .collect::<Vec<_>>()
                );
            }
            for v in &o.variables {
                println!(
                    "  var {} {} uf={} def={} const={}",
                    v.type_name,
                    v.name,
                    v.user_flags,
                    val(&v.default_value),
                    v.const_flag
                );
            }
            for g in &o.guards {
                println!("  guard {}", g.name);
            }
            for p in &o.properties {
                println!(
                    "  prop {} {} flags={} uf={} auto={:?} doc={:?}",
                    p.type_name, p.name, p.flags, p.user_flags, p.auto_var_name, p.doc_string
                );
            }
            for p in &o.properties {
                let wanted = want_fn
                    .as_deref()
                    .is_none_or(|w| p.name.to_ascii_lowercase().contains(w));
                if let Some(f) = &p.read_function
                    && wanted
                {
                    dump(&format!("get {}", p.name), f);
                }
                if let Some(f) = &p.write_function
                    && wanted
                {
                    dump(&format!("set {}", p.name), f);
                }
            }
            for s in &o.states {
                for f in &s.functions {
                    if want_fn
                        .as_deref()
                        .is_none_or(|w| f.name.to_ascii_lowercase().contains(w))
                    {
                        dump(&format!("state {:?}", s.name), f);
                    }
                }
            }
        }
    }
}
