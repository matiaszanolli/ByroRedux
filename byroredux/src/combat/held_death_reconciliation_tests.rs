use super::*;
use byroredux_core::ecs::World;


#[test]
fn a_held_corpse_joins_the_queue_only_on_release() {
    let mut world = World::new();
    world.insert_resource(PendingDeathReconciliations::default());
    let late_static_corpse = world.spawn();
    let combat_kill = world.spawn();

    queue_dead_actor_reconciliation_after_cell_load(&world, late_static_corpse);
    // A second stamp of the same corpse (restore then apply_starts_dead) is one entry.
    queue_dead_actor_reconciliation_after_cell_load(&world, late_static_corpse);
    // A runtime death is never held.
    queue_dead_actor_reconciliation(&world, combat_kill);
    {
        let pending = world.resource::<PendingDeathReconciliations>();
        assert_eq!(pending.held(), &[late_static_corpse]);
        assert_eq!(pending.queued(), &[combat_kill]);
    }

    release_held_dead_actor_reconciliations(&world);
    release_held_dead_actor_reconciliations(&world);
    let pending = world.resource::<PendingDeathReconciliations>();
    assert!(pending.held().is_empty());
    assert_eq!(pending.queued(), &[combat_kill, late_static_corpse]);
}
