fn guarded_region<'a>(source: &'a str, guard: &str, end: &str) -> &'a str {
    let from = source.find(guard).expect("the HitEvent guard");
    let rest = &source[from..];
    &rest[..rest.find(end).expect("the guarded region ends")]
}

#[test]
fn melee_hit_producers_resolve_resistance_before_the_events_guard() {
    let player = guarded_region(include_str!("input.rs"), "let Some(mut events) = world.query_mut::<byroredux_scripting::HitEvent>() else {", "drop(events);");
    let npc = guarded_region(include_str!("../systems/combat_ai.rs"), "if let Some(mut events) = world.query_mut::<byroredux_scripting::HitEvent>() {", "\n    }\n");
    for (name, region) in [("input.rs", player), ("combat_ai.rs", npc)] {
        assert!(!region.contains("weapon_ignores_resistance("), "{name}: resolved under the HitEvent guard");
        assert!(region.contains("ignores_resistance,"), "{name}: the event takes the value resolved before the guard");
    }
}
