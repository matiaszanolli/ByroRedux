#[test]
fn dead_actor_reconciler_stops_the_actors_voice_line() {
    let src = include_str!("death.rs");
    let start = src
        .find("pub(crate) fn reconcile_dead_actor(")
        .expect("the shared death reconciler must exist");
    let body = &src[start..];
    let body = &body[..body.find("\n}\n").expect("function closes at column 0")];
    assert!(
        body.contains("dialogue_voice::stop_line_voice(world, actor)"),
        "reconcile_dead_actor must cut the dead actor's voice line (#5432)"
    );
}
