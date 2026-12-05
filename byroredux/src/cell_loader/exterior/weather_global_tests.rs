//! #7573 — the bootstrap's region weather reads a row's global the way the per-cell re-resolve
//! does: from the live `Globals` table once the session has one, else from the authored GLOB.

use super::worldspace::weather_global_value;
use byroredux_plugin::esm::records::{global::SettingValue, GlobalRecord};
use byroredux_scripting::Globals;
use std::collections::HashMap;

fn authored(form: u32, value: f32) -> HashMap<u32, GlobalRecord> {
    HashMap::from([(
        form,
        GlobalRecord { form_id: form, editor_id: "VNight".into(), value: SettingValue::Float(value) },
    )])
}

#[test]
fn a_live_global_outranks_the_authored_value() {
    let authored = authored(0x10, 0.0);
    let live = Globals(HashMap::from([(0x10, 1.0)]));
    assert_eq!(weather_global_value(Some(&live), &authored, 0x10), Some(1.0));
}

#[test]
fn without_a_table_the_authored_value_stands() {
    assert_eq!(weather_global_value(None, &authored(0x10, 100.0), 0x10), Some(100.0));
    assert_eq!(weather_global_value(None, &authored(0x10, 100.0), 0x11), None);
}

#[test]
fn a_table_that_lacks_the_form_reads_it_as_absent() {
    // The per-cell re-resolve has always read a missing key as absent once the table exists.
    let live = Globals::new();
    assert_eq!(weather_global_value(Some(&live), &authored(0x10, 100.0), 0x10), None);
}

/// The bootstrap must not go back to authored-only values: both its callers that have a table
/// hand it in, and the lookup is the shared one.
#[test]
fn the_bootstrap_reads_globals_through_the_shared_lookup() {
    let production = super::production_source();
    assert!(production.contains("weather_global_value(globals, &record_index.globals"));
    assert!(!production.contains("authored_global"), "the authored-only closure is gone");
}
