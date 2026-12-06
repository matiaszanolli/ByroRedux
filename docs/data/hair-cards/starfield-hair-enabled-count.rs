// One-off count behind engine doc "Starfield hair signal": how often each *SettingsComponent authors
// `Enabled`. Reproduce: save materials\materialsbeta.cdb from Starfield - Materials.ba2 to
// target/tmp/materialsbeta.cdb, copy this to crates/sfmaterial/examples/, run it, delete it.
use byroredux_sfmaterial::{ComponentDatabaseFile, Value};
use std::collections::BTreeMap;
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cdb = std::fs::read("target/tmp/materialsbeta.cdb")?;
    let f = ComponentDatabaseFile::parse(&cdb)?;
    let mut t: BTreeMap<String, [usize; 4]> = BTreeMap::new(); // instances, absent, true, false
    for v in &f.instances {
        let Value::Object(o) = v else { continue };
        if !o.class_name.ends_with("SettingsComponent") { continue }
        let e = t.entry(o.class_name.clone()).or_default();
        e[0] += 1;
        match o.fields.get("Enabled") { None => e[1] += 1, Some(Value::Bool(true)) => e[2] += 1, Some(Value::Bool(false)) => e[3] += 1, _ => {} }
    }
    for (k, v) in &t { println!("{k}\tinst {}\tEnabled absent {}\ttrue {}\tfalse {}", v[0], v[1], v[2], v[3]); }
    Ok(())
}
