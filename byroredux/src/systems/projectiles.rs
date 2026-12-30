//! M47.2 — projectiles launched by `Weapon.Fire` (the host half of
//! [`byroredux_scripting::PendingProjectileLaunches`]).
//!
//! CK *Fire - Weapon*: "Fires the weapon from the specified object reference,
//! using the specified ammo", `akAmmo` None being the reference's current ammo.
//! The ammo (`AMMO.DATA`) names its projectile (`PROJ`); the projectile record
//! (xEdit `wbPROJ`) gives the speed in game units per second, the range in game
//! units, a lifetime in seconds (0: live out the range) and a gravity the CK
//! describes only as "how much gravity has an effect on the projectile".
//!
//! What flies here: a straight line along the source reference's forward, at the
//! record's speed, until it hits a solid, travels its range or outlives its
//! lifetime. A hit on a live actor queues a [`HitEvent`] for the damage pipeline
//! (so health, death, bleedout, `OnHit` and the story events all follow) worth
//! the weapon's damage plus the ammo's (Skyrim: a bow's damage and its arrow's
//! add). A projectile whose `PROJ` `DATA` carries the *Explosion* flag and an
//! `EXPL` detonates on impact or when its authored fuse runs out: every living
//! actor in the blast takes the record's damage through the same trap-hit queue
//! (with the linear falloff of `mines::blast_damage`), and the player's
//! explosion radius is composed through *Adjust Explosion Radius* (FNV hook 72,
//! #8143). Not modelled, and said so: a non-hitscan projectile with a non-zero
//! gravity (the unit is unspecified, so it is refused rather than guessed; a
//! Hitscan one ray-traces and ignores it outside VATS, GECK *Projectile*), the
//! projectile model, impact force on bodies, bouncing and explosion visuals.
//!
//! The player's gun fires the same projectile (`player_shot`), along the
//! camera's aim, spending a round of the ammunition the player carries. A thrown
//! weapon (`thrown_shot`) follows the same flight straight-line from the camera
//! with its `PROJ` speed composed through *Modify Throwing Velocity* (FNV hook
//! 59, #8143); its gravity field is not applied because the unit is unspecified.
//!
//! Projectiles are plain data in [`ActiveProjectiles`], not entities: systems
//! cannot spawn, and nothing here needs a scene node. Transient, never saved.

use byroredux_core::ecs::components::{Dead, GlobalTransform};
use byroredux_core::ecs::resource::Resource;
use byroredux_core::ecs::{EntityId, World};
use byroredux_core::math::Vec3;
use byroredux_plugin::esm::records::ItemKind;

/// The corridor a flying projectile sweeps, at least: authored actor bone
/// colliders are small boxes with gaps between them (the melee sweep measured
/// 16-18 BU boxes on FNV humanoids), and a zero-width segment can thread them.
/// An engine approximation, like the melee corridor — not game data.
const MIN_HIT_CORRIDOR_BU: f32 = 4.0;

/// `PROJ` `DATA` Flags bit 0, Hitscan (xEdit `wbDefinitionsFNV.pas` / `TES5`).
const PROJ_FLAG_HITSCAN: u32 = 0x1;

/// How far past the source the projectile starts, so a ray that starts at a wall
/// opening does not begin inside the wall's own collider.
const MUZZLE_OFFSET_BU: f32 = 2.0;

/// One projectile in flight.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Projectile {
    pub position: Vec3,
    pub velocity: Vec3,
    pub range_left: f32,
    /// Seconds left; `None` for a lifetime of 0 (the CK: "arrows are set to 0.00
    /// to live forever" — they end on range or impact).
    pub lifetime_left: Option<f32>,
    pub damage: f32,
    pub weapon_base_damage: Option<f32>,
    pub shooter: EntityId,
    /// The weapon base form that launched the shot, for conditions that name the weapon (`0` when the
    /// shot is not a weapon's, #8143).
    pub weapon: u32,
    /// The `EXPL` form detonated on impact or fuse expiry, `0` for a non-explosive shot (#8143).
    pub explosion: u32,
    pub radius: f32,
    /// A Target spell's projectile (player-spellcasting PRD PSC-TGT-003): on a live actor it starts the spell's Target
    /// effects as the shooter's cast and queues no damage; `None` for a weapon's shot.
    pub spell: Option<u32>,
    /// The player's own arrow from the bow shot path (player-archery BOW-USE-005): its hit carries the provenance the
    /// skill-use emitter reads. `false` for a gun's shot, a script's projectile and a spell.
    pub arrow: bool,
    /// The shot's weapon ignores the target's Resist Normal Weapons (Oblivion: a silver, daedric or enchanted bow or arrow).
    pub ignores_resistance: bool,
    /// Bodies owned by the shooter when this projectile launched. This list is
    /// stable for the projectile's flight and avoids walking every physics
    /// entity to rebuild it each frame.
    launcher_bodies: std::sync::Arc<[byroredux_physics::RigidBodyHandle]>,
}

/// Every projectile in flight.
#[derive(Debug, Default)]
pub(crate) struct ActiveProjectiles(pub Vec<Projectile>);

impl Resource for ActiveProjectiles {}

/// How far above its placement an actor's body centre is: an NPC's placement root stands at its feet, the
/// player body's transform is already its capsule centre.
fn body_centre_offset(world: &World, entity: EntityId) -> Vec3 {
    let player = crate::systems::PlayerEntity::get(world);
    if Some(entity) == player || world.get::<byroredux_core::ecs::components::ActorVitals>(entity).is_none() {
        return Vec3::ZERO;
    }
    Vec3::Y * crate::npc_spawn::FALLBACK_ACTOR_CAPSULE_CENTRE_HEIGHT
}

/// What a shot with `weapon` (and `ammo`, 0 for the weapon's own) is made of: the weapon's damage, the
/// ammunition's, and the projectile record the ammunition names.
pub(crate) fn resolve_shot(
    index: &byroredux_plugin::esm::records::EsmIndex,
    weapon: u32,
    ammo: u32,
) -> Result<(f32, f32, &byroredux_plugin::esm::records::ProjRecord), String> {
    let (weapon_damage, ammo_damage, ammo_form, projectile_form) = resolve_ammunition(index, weapon, ammo)?;
    let proj = index
        .projectiles
        .get(&projectile_form)
        .ok_or_else(|| format!("ammo {ammo_form:08X} names no projectile record"))?;
    // GECK *Projectile*: a Hitscan projectile "will instantly ray-trace whether the target is
    // impacted or not without performing in-flight collision detection and ballistic simulation"
    // (xEdit: `DATA` Flags bit 0) — its gravity applies only in VATS, so its shot is the straight
    // line. FNV's bullets are hitscan with a gravity (`9mmBulletProjectile`: 3.0).
    if proj.gravity != 0.0 && proj.flags & PROJ_FLAG_HITSCAN == 0 {
        return Err(format!(
            "{} has gravity {} and the gravity unit is unspecified",
            proj.editor_id, proj.gravity
        ));
    }
    if !(proj.muzzle_speed.is_finite() && proj.muzzle_speed > 0.0) {
        return Err(format!("{} has no speed", proj.editor_id));
    }
    Ok((weapon_damage, ammo_damage, proj))
}

/// The weapon's damage, the ammunition's, the ammunition's form and the projectile form. Fallout's
/// weapons name a form list of the ammo they take (`AmmoList10mm`): the first entry is the ammunition
/// used when none is named (the GECK says only that the list is what the weapon accepts). The
/// projectile is the ammunition's when it names one (Skyrim and later; Fallout's optional `DAT2`),
/// else the weapon's (FO3/FNV `WEAP` `DNAM` offset 36 — FNV's `Ammo9mm` names none).
pub(crate) fn resolve_ammunition(
    index: &byroredux_plugin::esm::records::EsmIndex,
    weapon: u32,
    ammo: u32,
) -> Result<(f32, f32, u32, u32), String> {
    let (weapon_damage, weapon_ammo, weapon_projectile) = match index.items.get(&weapon).map(|item| &item.kind) {
        Some(ItemKind::Weapon { damage, ammo_form, projectile_form, .. }) => (*damage as f32, *ammo_form, *projectile_form),
        _ => return Err(format!("{weapon:08X} is not a weapon")),
    };
    let ammo_form = if ammo != 0 { ammo } else { weapon_ammo };
    let ammo_form = index.form_lists.get(&ammo_form).and_then(|list| list.entries.first().copied()).unwrap_or(ammo_form);
    if ammo_form == 0 {
        return Err("no ammo named and the weapon carries none".into());
    }
    match index.items.get(&ammo_form).map(|item| &item.kind) {
        Some(ItemKind::Ammo { damage, projectile_form, .. }) => {
            let projectile = if *projectile_form != 0 { *projectile_form } else { weapon_projectile };
            Ok((weapon_damage, *damage, ammo_form, projectile))
        }
        _ => Err(format!("{ammo_form:08X} is not ammunition")),
    }
}

/// The projectile's authored lifetime (Skyrim+), or its alternate-trigger fuse when it is an exploding
/// projectile with no separate lifetime (FNV's grenades and dynamite carry a 2.5 s timer). `None` means it
/// flies until it hits something or spends its range.
fn projectile_lifetime(proj: &byroredux_plugin::esm::records::ProjRecord) -> Option<f32> {
    if proj.lifetime > 0.0 {
        Some(proj.lifetime)
    } else if proj.explosion_form() != 0 && proj.alt_trigger_timer > 0.0 {
        Some(proj.alt_trigger_timer)
    } else {
        None
    }
}

/// Why a launch did not start (logged at debug).
fn launch_of(
    world: &World,
    index: &byroredux_plugin::esm::records::EsmIndex,
    launch: byroredux_scripting::ProjectileLaunch,
) -> Result<Projectile, String> {
    let (weapon_damage, ammo_damage, proj) = resolve_shot(index, launch.weapon, launch.ammo)?;
    // (`resolve_entity_by_global_form_id` maps PlayerRef `0x14` to the player.)
    let source = byroredux_scripting::condition::resolve_entity_by_global_form_id(world, launch.source)
        .ok_or_else(|| format!("source {:08X} is not loaded", launch.source))?;
    let transform = world
        .get::<GlobalTransform>(source)
        .map(|t| (t.translation, t.rotation, t.scale))
        .ok_or("the source has no placement")?;
    let forward = (transform.1 * -Vec3::Z).normalize_or_zero();
    if forward == Vec3::ZERO {
        return Err("the source has no forward".into());
    }
    // `UseWeapon` aims at its target's centre from the shooter's, instead of along the shooter's forward.
    let aim = if launch.aim_at != 0 {
        byroredux_scripting::condition::resolve_entity_by_global_form_id(world, launch.aim_at)
            .and_then(|target| world.get::<GlobalTransform>(target).map(|t| (target, t.translation)))
            .map(|(target, position)| (position + body_centre_offset(world, target), body_centre_offset(world, source)))
    } else {
        None
    };
    let direction = match aim {
        Some((target_point, shooter_offset)) => (target_point - (transform.0 + shooter_offset)).normalize_or_zero(),
        None => forward,
    };
    let direction = if direction == Vec3::ZERO { forward } else { direction };
    // The model's own `ProjectileNode` when it authors one (a dart port's muzzle is
    // 16 units ahead of its origin, outside the wall it is mounted in); else a
    // short step past the source.
    let start = match world.get::<crate::components::ProjectileMuzzle>(source) {
        Some(muzzle) => transform.0 + transform.1 * (muzzle.0 * transform.2),
        None => transform.0 + aim.map_or(Vec3::ZERO, |(_, shooter_offset)| shooter_offset) + direction * MUZZLE_OFFSET_BU,
    };
    Ok(Projectile {
        position: start,
        velocity: direction * proj.muzzle_speed,
        range_left: if proj.range > 0.0 { proj.range } else { f32::INFINITY },
        lifetime_left: projectile_lifetime(proj),
        damage: if launch.harmless { 0.0 } else { weapon_damage + ammo_damage.max(0.0) },
        weapon_base_damage: (!launch.harmless).then_some(weapon_damage),
        shooter: source,
        weapon: launch.weapon,
        explosion: if launch.harmless { 0 } else { proj.explosion_form() },
        radius: proj.collision_radius.max(0.0),
        spell: None,
        arrow: false,
        ignores_resistance: false,
        launcher_bodies: std::sync::Arc::from([]),
    })
}

/// The ammunition `player` would load into `weapon`: the first entry of the weapon's ammo list
/// (or its one ammo form) that the player carries. `None` when they carry none — the gun is empty.
pub(crate) fn player_ammo_for(
    world: &World,
    index: &byroredux_plugin::esm::records::EsmIndex,
    player: EntityId,
    weapon: u32,
) -> Option<u32> {
    let ammo_form = match index.items.get(&weapon).map(|item| &item.kind) {
        Some(ItemKind::Weapon { ammo_form, .. }) if *ammo_form != 0 => *ammo_form,
        _ => return None,
    };
    let accepted: Vec<u32> = index.form_lists.get(&ammo_form).map_or_else(|| vec![ammo_form], |list| list.entries.clone());
    let inventory = world.get::<byroredux_core::ecs::components::Inventory>(player)?;
    accepted.into_iter().find(|&ammo| inventory.count_of(ammo) > 0)
}

/// The player's shot with `weapon` and `ammo`, from `origin` along `direction` (the camera's aim:
/// the player capsule keeps an identity rotation, so its forward is not where the player looks).
/// The same projectile a `Weapon.Fire` makes — the ammunition's `PROJ` speed and range, the
/// weapon's damage plus the ammunition's — so the hit takes the shared damage path.
pub(crate) fn player_shot(
    world: &World,
    index: &byroredux_plugin::esm::records::EsmIndex,
    player: EntityId,
    weapon: u32,
    ammo: u32,
    origin: Vec3,
    direction: Vec3,
) -> Result<Projectile, String> {
    let (weapon_damage, ammo_damage, proj) = resolve_shot(index, weapon, ammo)?;
    let direction = direction.normalize_or_zero();
    if direction == Vec3::ZERO {
        return Err("no aim direction".into());
    }
    Ok(Projectile {
        position: origin + direction * MUZZLE_OFFSET_BU,
        velocity: direction * proj.muzzle_speed,
        range_left: if proj.range > 0.0 { proj.range } else { f32::INFINITY },
        lifetime_left: projectile_lifetime(proj),
        damage: weapon_damage + ammo_damage.max(0.0),
        weapon_base_damage: Some(weapon_damage),
        shooter: player,
        weapon,
        explosion: proj.explosion_form(),
        radius: proj.collision_radius.max(0.0),
        spell: None,
        arrow: false,
        ignores_resistance: false,
        launcher_bodies: bodies_of(world, player),
    })
}

/// The player's thrown shot with `weapon` from `origin` along `direction` (#8143): the weapon's `PROJ` record
/// gives the range, collision radius and explosion, and `speed` is its authored speed already composed through
/// *Modify Throwing Velocity* (hook 59). The flight is straight: the projectile's gravity field is not applied
/// (its unit is unspecified, #8143). `None` for a zero direction or non-positive speed.
pub(crate) fn thrown_shot(
    world: &World,
    player: EntityId,
    weapon: u32,
    damage: f32,
    proj: &byroredux_plugin::esm::records::ProjRecord,
    speed: f32,
    origin: Vec3,
    direction: Vec3,
) -> Option<Projectile> {
    let direction = direction.normalize_or_zero();
    if direction == Vec3::ZERO || !(speed.is_finite() && speed > 0.0) {
        return None;
    }
    Some(Projectile {
        position: origin + direction * MUZZLE_OFFSET_BU,
        velocity: direction * speed,
        range_left: if proj.range > 0.0 { proj.range } else { f32::INFINITY },
        lifetime_left: projectile_lifetime(proj),
        damage: damage.max(0.0),
        weapon_base_damage: Some(damage.max(0.0)),
        shooter: player,
        weapon,
        explosion: proj.explosion_form(),
        radius: proj.collision_radius.max(0.0),
        spell: None,
        arrow: false,
        ignores_resistance: false,
        launcher_bodies: bodies_of(world, player),
    })
}

/// What a bow's arrow is made of, as the bow rules resolved it (player-archery BOW-FLT-001 to -005): the host builds
/// this from the `BowModel`, the draw and the records, and the shared flight takes it from here.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ArrowSpec {
    pub damage: f32,
    pub weapon_base_damage: f32,
    pub speed: f32,
    pub range: f32,
    /// The `PROJ` collision radius, 0 where the game has no `PROJ` (Oblivion).
    pub radius: f32,
    /// The `PROJ` lifetime in seconds, `None` to live out the range.
    pub lifetime: Option<f32>,
    /// The bow or the arrow ignores Resist Normal Weapons.
    pub ignores_resistance: bool,
}

/// The player's arrow from `origin` along `direction` (the camera's aim, tilted by the caller): the same projectile
/// the gun's shot and a script's `Weapon.Fire` make, so it takes the shared flight and damage path (BOW-G-004). It
/// builds from an [`ArrowSpec`] rather than through [`resolve_shot`] because that refuses a `PROJ` with gravity, and a
/// straight arrow ignores the gravity field (BOW-FLT-004); `None` for a launch with no aim or no speed.
pub(crate) fn arrow_shot(world: &World, player: EntityId, arrow: ArrowSpec, origin: Vec3, direction: Vec3) -> Option<Projectile> {
    let direction = direction.normalize_or_zero();
    if direction == Vec3::ZERO || !(arrow.speed.is_finite() && arrow.speed > 0.0) {
        return None;
    }
    Some(Projectile {
        position: origin + direction * MUZZLE_OFFSET_BU,
        velocity: direction * arrow.speed,
        range_left: arrow.range,
        lifetime_left: arrow.lifetime,
        damage: arrow.damage,
        weapon_base_damage: Some(arrow.weapon_base_damage),
        shooter: player,
        weapon: 0,
        explosion: 0,
        radius: arrow.radius.max(0.0),
        spell: None,
        arrow: true,
        ignores_resistance: arrow.ignores_resistance,
        launcher_bodies: bodies_of(world, player),
    })
}

/// The bodies `shooter` owns, stable for a projectile's flight (see [`Projectile::launcher_bodies`]).
fn bodies_of(world: &World, shooter: EntityId) -> std::sync::Arc<[byroredux_physics::RigidBodyHandle]> {
    let owners: Vec<_> = world
        .query::<byroredux_physics::RapierHandles>()
        .map(|handles| handles.iter().map(|(entity, handles)| (entity, handles.body)).collect())
        .unwrap_or_default();
    std::sync::Arc::from(launcher_bodies(world, shooter, &owners))
}

/// The player's Target spell in flight (PSC-TGT-003): from `origin` along `direction` (the camera's aim) at the
/// `MGEF`'s speed, a straight line on the weapon projectile's path, ending on the first solid or actor or at the
/// launch's range (`fMagicProjectileMaxDistance`). The projectile's gravity, model and explosion are not modelled (module docs).
/// `None` for a launch with no aim direction.
pub(crate) fn spell_shot(
    world: &World,
    player: EntityId,
    launch: byroredux_scripting::player_cast::TargetLaunch,
    origin: Vec3,
    direction: Vec3,
) -> Option<Projectile> {
    let direction = direction.normalize_or_zero();
    if direction == Vec3::ZERO || !(launch.speed.is_finite() && launch.speed > 0.0) {
        return None;
    }
    Some(Projectile {
        position: origin + direction * MUZZLE_OFFSET_BU,
        velocity: direction * launch.speed,
        range_left: launch.range,
        lifetime_left: None,
        damage: 0.0,
        weapon_base_damage: None,
        shooter: player,
        weapon: 0,
        explosion: 0,
        radius: 0.0,
        spell: Some(launch.spell),
        arrow: false,
        ignores_resistance: false,
        launcher_bodies: bodies_of(world, player),
    })
}

/// Start this frame's `Weapon.Fire` requests.
pub(crate) fn projectile_launch_system(world: &World, _dt: f32) {
    let launches = world
        .try_resource_mut::<byroredux_scripting::PendingProjectileLaunches>()
        .map(|mut pending| std::mem::take(&mut pending.0))
        .unwrap_or_default();
    if launches.is_empty() {
        return;
    }
    let Some(index) = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone())
    else {
        return;
    };
    let owners: Vec<_> = world
        .query::<byroredux_physics::RapierHandles>()
        .map(|handles| handles.iter().map(|(entity, handles)| (entity, handles.body)).collect())
        .unwrap_or_default();
    let mut launcher_cache = std::collections::HashMap::new();
    let mut started = Vec::new();
    for launch in launches {
        match launch_of(world, &index, launch) {
            Ok(mut projectile) => {
                let bodies = launcher_cache
                    .entry(projectile.shooter)
                    .or_insert_with(|| std::sync::Arc::from(launcher_bodies(world, projectile.shooter, &owners)));
                projectile.launcher_bodies = std::sync::Arc::clone(bodies);
                log::debug!(
                    "Weapon.Fire {:08X} from {:08X}: {} damage at {} u/s",
                    launch.weapon,
                    launch.source,
                    projectile.damage,
                    projectile.velocity.length()
                );
                started.push(projectile);
            }
            Err(why) => log::debug!("Weapon.Fire {:08X} from {:08X}: {why}", launch.weapon, launch.source),
        }
    }
    if let Some(mut active) = world.try_resource_mut::<ActiveProjectiles>() {
        active.0.extend(started);
    }
}

/// What a projectile's step did.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Step {
    /// Still flying, now at this projectile.
    Flying(Projectile),
    /// Ended without hitting anything (range or lifetime), at this position.
    Expired { position: Vec3 },
    /// Ended on a hit `distance` along its step, on this body.
    Hit { distance: f32 },
}

/// Advance `projectile` by `dt`, given the distance to the first solid its step
/// meets (`None`: clear air).
pub(crate) fn advance(projectile: Projectile, dt: f32, mut first_hit: impl FnMut(Vec3, Vec3, f32) -> Option<f32>) -> Step {
    let speed = projectile.velocity.length();
    if speed == 0.0 || dt <= 0.0 {
        return Step::Flying(projectile);
    }
    let length = (speed * dt).min(projectile.range_left);
    let direction = projectile.velocity / speed;
    if let Some(distance) = first_hit(projectile.position, direction, length) {
        return Step::Hit { distance };
    }
    let range_left = projectile.range_left - length;
    let lifetime_left = projectile.lifetime_left.map(|left| left - dt);
    let end = projectile.position + direction * length;
    if range_left <= 0.0 || lifetime_left.is_some_and(|left| left <= 0.0) {
        return Step::Expired { position: end };
    }
    Step::Flying(Projectile {
        position: end,
        range_left,
        lifetime_left,
        ..projectile
    })
}

/// Fly every projectile one step; a hit on a live actor queues its `HitEvent`.
pub(crate) fn projectile_flight_system(world: &World, dt: f32) {
    let flying = match world.try_resource_mut::<ActiveProjectiles>() {
        Some(mut active) if !active.0.is_empty() => std::mem::take(&mut active.0),
        _ => return,
    };
    let index = world
        .try_resource::<crate::components::LoadedCellIndex>()
        .map(|index| index.0.clone());
    // Resolve body ownership before taking the physics world (the melee sweep's
    // lock order).
    let owners: std::collections::HashMap<_, _> = world
        .query::<byroredux_physics::RapierHandles>()
        .map(|handles| handles.iter().map(|(entity, handles)| (handles.body, entity)).collect())
        .unwrap_or_default();
    // #5955 — actors' bodies, resolved once per frame before the physics world
    // is taken. `resolve_actor` reads `ActorColliderOwner` / `ActorVitals`, and
    // `PhysicsWorld` is a sink in the canonical lock order: resolving lazily
    // from the ray-cast filter recorded `ActorVitals` → … → `PhysicsWorld` →
    // `ActorVitals`. Per-frame, not per-projectile-step, so the cost is
    // O(owners) once however many projectiles are flying.
    let actor_bodies: std::collections::HashSet<byroredux_physics::RigidBodyHandle> = owners
        .iter()
        .filter(|(_, entity)| resolve_actor(world, **entity).is_some())
        .map(|(body, _)| *body)
        .collect();
    let mut remaining = Vec::with_capacity(flying.len());
    let mut hits = Vec::new();
    // A Target spell's projectile ends in a landing on a live actor or a miss (player_cast::land_target, missed_target).
    let mut landings: Vec<(EntityId, EntityId, u32)> = Vec::new();
    let mut misses: Vec<u32> = Vec::new();
    // Explosive projectiles (PROJ Explosion flag + EXPL): (blast centre, EXPL form, shooter, weapon).
    let mut blasts: Vec<(Vec3, u32, EntityId, u32)> = Vec::new();
    for projectile in flying {
        let excluded = projectile.launcher_bodies.as_ref();
        let is_actor_body = |body| actor_bodies.contains(&body);
        let mut hit_body = None;
        let step = {
            let physics = world.try_resource::<byroredux_physics::PhysicsWorld>();
            advance(projectile.clone(), dt, |origin, direction, length| {
                let physics = physics.as_ref()?;
                // Solid geometry with a thin ray (the projectile's own radius): a
                // corridor as wide as an actor's bone boxes would start inside the
                // wall the launcher is mounted in. Actors with the wider corridor.
                let solid = physics.cast_ray_corridor_where(origin, direction, length, projectile.radius, &|body| {
                    !is_actor_body(body) && !excluded.contains(&body)
                });
                let actor = physics.cast_ray_corridor_where(
                    origin,
                    direction,
                    length,
                    projectile.radius.max(MIN_HIT_CORRIDOR_BU),
                    &|body| is_actor_body(body) && !excluded.contains(&body),
                );
                let hit = match (solid, actor) {
                    (Some(solid), Some(actor)) => Some(if actor.distance <= solid.distance { actor } else { solid }),
                    (solid, actor) => solid.or(actor),
                }?;
                hit_body = hit.body;
                Some(hit.distance)
            })
        };
        let explodes = projectile.explosion != 0 && projectile.spell.is_none();
        match step {
            Step::Flying(next) => remaining.push(next),
            Step::Expired { position } => {
                log::debug!("projectile from {} expired at {position:?}", projectile.shooter);
                if explodes {
                    blasts.push((position, projectile.explosion, projectile.shooter, projectile.weapon));
                } else {
                    misses.extend(projectile.spell);
                }
            }
            Step::Hit { distance } => {
                let impact = projectile.position
                    + projectile.velocity.normalize_or_zero() * distance;
                let target = hit_body.and_then(|body| {
                    owners.get(&body).and_then(|collider| resolve_actor(world, *collider))
                });
                log::debug!(
                    "projectile from {} hit entity {:?} after {distance:.0} u: actor {target:?}",
                    projectile.shooter,
                    hit_body.and_then(|body| owners.get(&body).copied())
                );
                if explodes {
                    // An exploding projectile's impact is its blast, not a separate direct hit (#8143).
                    blasts.push((impact, projectile.explosion, projectile.shooter, projectile.weapon));
                    continue;
                }
                // A hit on an object reaches the object script above the collider: New Vegas's
                // shooting tutorial counts sarsaparilla bottles in their `Begin OnHitWith` block.
                let target = target.or_else(|| {
                    hit_body.and_then(|body| owners.get(&body)).and_then(|collider| scripted_hit_target(world, *collider))
                });
                match (projectile.spell, target) {
                    // A spell lands its effects on a live actor it did not cast it, and is spent on anything else.
                    (Some(spell), Some(target)) if target != projectile.shooter && world.get::<Dead>(target).is_none() => {
                        landings.push((projectile.shooter, target, spell))
                    }
                    (Some(spell), _) => misses.push(spell),
                    (None, Some(target)) => hits.push((byroredux_scripting::TrapHit {
                        target,
                        trap: projectile.shooter,
                        damage: projectile.damage,
                        physical: projectile.weapon_base_damage.map(|weapon_base_damage| byroredux_scripting::events::PhysicalHit {
                            weapon_base_damage,
                            toward_source: Some(-projectile.velocity),
                        }),
                        sneak_attack: false,
                        arrow: projectile.arrow,
                        ignores_resistance: projectile.ignores_resistance,
                    }, projectile.weapon)),
                    (None, None) => {}
                }
            }
        }
    }
    for (at, explosion, shooter, weapon) in blasts {
        detonate_projectile(world, index.as_deref(), at, explosion, shooter, weapon);
    }
    for (caster, target, spell) in landings {
        byroredux_scripting::player_cast::land_target(world, caster, target, spell);
    }
    for spell in misses {
        byroredux_scripting::player_cast::missed_target(world, spell);
    }
    if let Some(mut active) = world.try_resource_mut::<ActiveProjectiles>() {
        // New launches may have been added meanwhile (none can: this system owns
        // the take), so the survivors simply come back.
        active.0.extend(remaining);
    }
    hits.retain(|(hit, _)| hit.target != hit.trap && world.get::<Dead>(hit.target).is_none());
    if hits.is_empty() {
        return;
    }
    // #5860 — queued, not inserted: `HitEvent` is one row per target, and a
    // direct insert replaced a same-frame melee hit. The trap-hit flush, which
    // runs right after this, lands the queue and holds a hit whose target was
    // already struck this frame.
    // M65 (SNK-ATK-001, -003) — a shot from the sneaking player on a target unaware of them. Resolved before
    // the queue's write guard is taken: the detection test takes its own locks.
    // #8139 — the projectile's critical roll and on-hit knockdown chance use the firing weapon form.
    for (hit, weapon) in &mut hits {
        (hit.damage, hit.sneak_attack) = crate::combat::sneak_strike(world, hit.trap, hit.target, hit.damage);
        let weapon_form = (*weapon != 0).then_some(*weapon);
        let (damage, _critical) = crate::combat::resolve_critical_hit(
            world, hit.trap, hit.target, weapon_form, hit.damage, hit.sneak_attack, false,
        );
        hit.damage = damage;
        crate::combat::roll_knockdown(world, hit.trap, hit.target, weapon_form);
    }
    if let Some(mut pending) = world.try_resource_mut::<byroredux_scripting::PendingTrapHits>() {
        pending.0.extend(hits.into_iter().map(|(hit, _)| hit));
    }
}

/// Detonate a projectile's `EXPL` at `at` (#8143). Every living actor in the blast — the player included — takes
/// the record's damage scaled by the two-radius falloff (`mines::blast_damage`); hits queue through
/// `PendingTrapHits` so they land through the one damage funnel. For the player's explosions the radius is
/// composed through *Adjust Explosion Radius* (FNV hook 72) with the launching weapon on tab 1, scaling the
/// inner and outer radii together. Explosion visuals, force and ragdoll impulse are not modelled.
fn detonate_projectile(
    world: &World,
    index: Option<&byroredux_plugin::esm::records::EsmIndex>,
    at: Vec3,
    explosion: u32,
    shooter: EntityId,
    weapon: u32,
) {
    let Some(blast) = index.and_then(|index| index.explosions.get(&explosion)) else {
        log::debug!("projectile explosion {explosion:08X} has no EXPL record");
        return;
    };
    let base_inner = blast.inner_radius.max(0.0);
    let base_outer = blast.radius.max(base_inner).max(0.0);
    let outer = if crate::systems::PlayerEntity::get(world) == Some(shooter) {
        byroredux_scripting::perk_entry_points::compose_explosion_radius(
            world,
            shooter,
            (weapon != 0).then_some(weapon),
            base_outer,
        )
        .max(base_inner)
    } else {
        base_outer
    };
    let scale = if base_outer > 0.0 { outer / base_outer } else { 1.0 };
    let inner = (base_inner * scale).min(outer);
    let damage = blast.damage.max(0.0);
    let mut actors = crate::systems::faction_hostility::living_actors(world);
    if let Some(player) = crate::systems::PlayerEntity::get(world)
        && !actors.contains(&player)
    {
        actors.push(player);
    }
    let mut hits = Vec::new();
    for actor in actors {
        if world.has::<Dead>(actor) {
            continue;
        }
        let Some(position) = world.get::<GlobalTransform>(actor).map(|transform| transform.translation) else {
            continue;
        };
        let hit = crate::systems::mines::blast_damage(damage, inner, outer, position.distance(at));
        if hit > 0.0 {
            hits.push((actor, hit));
        }
    }
    if hits.is_empty() {
        return;
    }
    let hit_count = hits.len();
    if let Some(mut pending) = world.try_resource_mut::<byroredux_scripting::PendingTrapHits>() {
        for (target, damage) in hits {
            pending.0.push(byroredux_scripting::TrapHit {
                target,
                trap: shooter,
                damage,
                physical: None,
                sneak_attack: false,
                arrow: false,
                ignores_resistance: false,
            });
        }
    }
    log::info!("projectile explosion {explosion:08X} at {at:?}: {damage} damage over {outer:.0} units ({hit_count} hit(s))");
}

/// How many parents up a collider entity is searched for its launcher.
const MAX_LAUNCHER_HOPS: usize = 16;

/// Every body that belongs to `shooter`'s reference: its own, those of entities
/// beneath it, and those of the bare collision entities whose `PhysicsSourceForm`
/// names it.
fn launcher_bodies(
    world: &World,
    shooter: EntityId,
    owners: &[(EntityId, byroredux_physics::RigidBodyHandle)],
) -> Vec<byroredux_physics::RigidBodyHandle> {
    let form = world.get::<byroredux_core::ecs::components::FormIdComponent>(shooter).map(|id| id.0);
    owners
        .iter()
        .filter(|(entity, _)| {
            if *entity == shooter {
                return true;
            }
            let mut at = *entity;
            for _ in 0..MAX_LAUNCHER_HOPS {
                let Some(parent) = world.get::<byroredux_core::ecs::Parent>(at).map(|parent| parent.0) else {
                    break;
                };
                if parent == shooter {
                    return true;
                }
                at = parent;
            }
            form.is_some_and(|form| {
                world
                    .get::<byroredux_core::ecs::components::PhysicsSourceForm>(*entity)
                    .is_some_and(|source| source.0 == form)
            })
        })
        .map(|(_, body)| *body)
        .collect()
}

/// The placed reference at or above `collider_entity` (its `Parent` chain) whose ObScript has an
/// `OnHit` or `OnHitWith` block: the object a projectile that stopped on a non-actor hit, as the
/// script sees it. `None` for scenery no script listens on.
///
/// A NIF's root collision is a bare entity with no `Parent`: it names its placement by
/// `PhysicsSourceForm` (#1698), so that is followed first — a sarsaparilla bottle's body is one.
fn scripted_hit_target(world: &World, collider_entity: EntityId) -> Option<EntityId> {
    use byroredux_scripting::obscript_vm::{BLOCK_ON_HIT, BLOCK_ON_HIT_WITH};
    // The placement resolves through the cached FormID index every other lookup uses, not a scan of
    // every `FormIdComponent` per scenery impact (#7113). The pool guard is released before the
    // resolver takes `FormIdComponent` then `FormIdPool`, the established order (#313).
    let placement = world
        .get::<byroredux_core::ecs::components::PhysicsSourceForm>(collider_entity)
        .and_then(|source| world.try_resource::<byroredux_core::form_id::FormIdPool>()?.local_of(source.0));
    let mut at = placement
        .and_then(|form_id| byroredux_scripting::condition::resolve_entity_by_global_form_id(world, form_id))
        .unwrap_or(collider_entity);
    for _ in 0..MAX_LAUNCHER_HOPS {
        if let Some(script) = world.get::<byroredux_scripting::obscript_objects::ObScriptInstance>(at).map(|instance| instance.script) {
            let listens = world.try_resource::<byroredux_scripting::obscript_objects::ObScriptObjectTable>().is_some_and(|table| {
                table.scripts.get(&script).is_some_and(|object| object.blocks.iter().any(|block| matches!(block.block_type, BLOCK_ON_HIT | BLOCK_ON_HIT_WITH)))
            });
            return listens.then_some(at);
        }
        at = world.get::<byroredux_core::ecs::Parent>(at)?.0;
    }
    None
}

/// The actor a collider belongs to, if it belongs to one.
fn resolve_actor(world: &World, collider_entity: EntityId) -> Option<EntityId> {
    world
        .get::<byroredux_physics::ActorColliderOwner>(collider_entity)
        .map(|owner| owner.0)
        .or_else(|| {
            world
                .get::<byroredux_core::ecs::components::ActorVitals>(collider_entity)
                .map(|_| collider_entity)
        })
        .filter(|actor| world.get::<byroredux_core::ecs::components::ActorVitals>(*actor).is_some())
}

/// A projectile in flight from `shooter`, for tests outside this module (the launcher bodies are private).
#[cfg(test)]
impl Projectile {
    pub(crate) fn in_flight_from(shooter: EntityId) -> Self {
        Self {
            position: Vec3::ZERO,
            velocity: Vec3::new(0.0, 0.0, -1300.0),
            range_left: 10000.0,
            lifetime_left: None,
            damage: 12.0,
            weapon_base_damage: Some(9.0),
            shooter,
            weapon: 0,
            explosion: 0,
            radius: 1.0,
            spell: None,
            arrow: true,
            ignores_resistance: false,
            launcher_bodies: std::sync::Arc::from([]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A NIF's root collision is a bare entity that names its placement by `PhysicsSourceForm`
    /// (no `Parent`): a stopped shot on it reaches the placement's `OnHitWith` script — New Vegas's
    /// tutorial bottles — while a body no script listens on reaches nothing.
    #[test]
    fn a_hit_on_a_bare_collider_reaches_its_placements_hit_script() {
        use byroredux_core::ecs::components::{FormIdComponent, PhysicsSourceForm};
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        use byroredux_plugin::esm::records::{ScriptRecord, ScriptType};
        use byroredux_scripting::obscript_objects::{attach_object_script, install_object_scripts};
        const SCRIPT: u32 = 0x0010_A1EF;
        fn statement(op: u16, payload: &[u8]) -> Vec<u8> {
            let mut out = op.to_le_bytes().to_vec();
            out.extend_from_slice(&(payload.len() as u16).to_le_bytes());
            out.extend_from_slice(payload);
            out
        }
        // `ScriptName` / `Begin OnHitWith` / `End`.
        let mut begin = byroredux_scripting::obscript_vm::BLOCK_ON_HIT_WITH.to_le_bytes().to_vec();
        begin.extend_from_slice(&0u32.to_le_bytes());
        let compiled = [statement(0x1d, &[]), statement(0x10, &begin), statement(0x11, &[])].concat();
        let script = ScriptRecord {
            form_id: SCRIPT,
            editor_id: "VCG02TargetSCRIPT".into(),
            script_type: ScriptType::Object,
            compiled_size: compiled.len() as u32,
            compiled,
            ..Default::default()
        };
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        assert_eq!(install_object_scripts(&mut world, &std::collections::HashMap::from([(SCRIPT, script)])), 1);
        let mut pool = FormIdPool::new();
        let fid = pool.intern(FormIdPair { plugin: PluginId::from_filename("FalloutNV.esm"), local: LocalFormId(0x0010_A202) });
        world.insert_resource(pool);
        let bottle = world.spawn();
        world.insert(bottle, FormIdComponent(fid));
        assert!(attach_object_script(&mut world, bottle, SCRIPT));
        let body = world.spawn();
        world.insert(body, PhysicsSourceForm(fid));
        assert_eq!(scripted_hit_target(&world, body), Some(bottle));
        let rock = world.spawn();
        assert_eq!(scripted_hit_target(&world, rock), None);
    }

    fn dart() -> Projectile {
        Projectile {
            position: Vec3::ZERO,
            velocity: Vec3::new(0.0, 0.0, -1300.0),
            range_left: 10000.0,
            lifetime_left: None,
            damage: 12.0,
            weapon_base_damage: Some(9.0),
            shooter: 7,
            weapon: 0,
            explosion: 0,
            radius: 1.0,
            spell: None,
            arrow: false,
            ignores_resistance: false,
            launcher_bodies: std::sync::Arc::from([]),
        }
    }

    fn index_with_dart(gravity: f32) -> byroredux_plugin::esm::records::EsmIndex {
        use byroredux_plugin::esm::records::{common::CommonItemFields, EsmIndex, ItemRecord, ProjRecord};
        let mut index = EsmIndex::default();
        index.items.insert(
            0xA1,
            ItemRecord {
                form_id: 0xA1,
                common: CommonItemFields::default(),
                kind: ItemKind::weapon_stub(3, 0).with_weapon_speed(1.0),
            },
        );
        index.items.insert(
            0xA2,
            ItemRecord {
                form_id: 0xA2,
                common: CommonItemFields::default(),
                kind: ItemKind::Ammo {
                    damage: 2.0,
                    dt_mult: 1.0,
                    spread: 0.0,
                    projectile_form: 0xA3,
                    casing_form: 0,
                    casing_chance: 0.0,
                    health: 0,
                    clip_rounds: 0,
                    speed: 0.0,
                    flags: 0,
                },
            },
        );
        index.projectiles.insert(
            0xA3,
            ProjRecord {
                form_id: 0xA3,
                editor_id: "TrapDartWooden01".into(),
                muzzle_speed: 1300.0,
                range: 10000.0,
                gravity,
                collision_radius: 1.0,
                ..Default::default()
            },
        );
        index
    }

    /// A launch resolves weapon + ammo + projectile into a straight flight along
    /// the source's forward, worth the weapon's damage plus the ammo's; a
    /// projectile with gravity is refused (the unit is unspecified), as is a
    /// weapon that names no ammo when none is passed.
    #[test]
    fn a_launch_resolves_the_records_into_a_flight() {
        use byroredux_core::ecs::components::FormIdComponent;
        use byroredux_core::form_id::{FormIdPair, FormIdPool, LocalFormId, PluginId};
        use byroredux_scripting::ProjectileLaunch;
        let mut world = World::new();
        world.register::<GlobalTransform>();
        world.register::<FormIdComponent>();
        let mut pool = FormIdPool::default();
        let id = pool.intern(FormIdPair { plugin: PluginId::from_filename("Skyrim.esm"), local: LocalFormId(0xB1) });
        world.insert_resource(pool);
        let port = world.spawn();
        world.insert(port, FormIdComponent(id));
        world.insert(
            port,
            GlobalTransform { translation: Vec3::new(10.0, 20.0, 30.0), ..GlobalTransform::IDENTITY },
        );
        let launch = ProjectileLaunch { source: 0xB1, weapon: 0xA1, ammo: 0xA2, aim_at: 0, harmless: false };
        let flight = launch_of(&world, &index_with_dart(0.0), launch).expect("a dart flies");
        assert_eq!(flight.shooter, port);
        assert_eq!(flight.damage, 5.0, "weapon 3 + ammo 2");
        assert_eq!(flight.velocity, Vec3::new(0.0, 0.0, -1300.0), "speed along the source's forward");
        assert_eq!(flight.position, Vec3::new(10.0, 20.0, 28.0), "starts past the source");
        assert_eq!((flight.range_left, flight.lifetime_left), (10000.0, None));
        // A launcher whose model authors a `ProjectileNode` starts there (a dart port's
        // is 16 units ahead of its origin, outside the wall it is mounted in).
        world.register::<crate::components::ProjectileMuzzle>();
        world
            .query_mut::<crate::components::ProjectileMuzzle>()
            .unwrap()
            .insert(port, crate::components::ProjectileMuzzle(Vec3::new(0.0, 0.0, -16.0)));
        let muzzled = launch_of(&world, &index_with_dart(0.0), launch).expect("a dart flies");
        assert_eq!(muzzled.position, Vec3::new(10.0, 20.0, 14.0), "the ProjectileNode, 16 units along forward");
        // Gravity has no specified unit: refused. No ammo anywhere: refused.
        assert!(launch_of(&world, &index_with_dart(0.8), launch).is_err());
        assert!(launch_of(&world, &index_with_dart(0.0), ProjectileLaunch { ammo: 0, ..launch }).is_err());
    }

    /// FO3/FNV: an ammunition that names no projectile fires the weapon's (`WEAP` `DNAM` offset 36),
    /// and a Hitscan projectile flies straight whatever its gravity — New Vegas's `Ammo9mm` names
    /// none, and the 9mm pistol's `9mmBulletProjectile` is Hitscan with gravity 3.0.
    #[test]
    fn a_hitscan_bullet_from_the_weapons_projectile_flies_straight() {
        let mut index = index_with_dart(3.0);
        if let Some(byroredux_plugin::esm::records::ItemRecord { kind: ItemKind::Ammo { projectile_form, .. }, .. }) = index.items.get_mut(&0xA2) {
            *projectile_form = 0;
        }
        assert!(resolve_shot(&index, 0xA1, 0xA2).is_err(), "no projectile anywhere");
        if let Some(byroredux_plugin::esm::records::ItemRecord { kind: ItemKind::Weapon { projectile_form, .. }, .. }) = index.items.get_mut(&0xA1) {
            *projectile_form = 0xA3;
        }
        assert!(resolve_shot(&index, 0xA1, 0xA2).is_err(), "gravity without Hitscan is still refused");
        index.projectiles.get_mut(&0xA3).unwrap().flags = PROJ_FLAG_HITSCAN;
        let (weapon_damage, ammo_damage, proj) = resolve_shot(&index, 0xA1, 0xA2).expect("a hitscan bullet fires");
        assert_eq!((weapon_damage, ammo_damage, proj.form_id), (3.0, 2.0, 0xA3));
    }

    /// A dart flying into a live actor's collider queues the hit the flush lands
    /// as its `HitEvent` (shooter as the aggressor, the launch's damage); into a
    /// bare wall it only ends; and into the open it flies on.
    #[test]
    fn flight_into_an_actor_queues_a_hit_and_into_a_wall_only_ends() {
        use byroredux_core::ecs::components::ActorVitals;
        use byroredux_physics::PhysicsWorld;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<byroredux_physics::RapierHandles>();
        world.register::<ActorVitals>();
        world.register::<Dead>();
        world.register::<byroredux_physics::ActorColliderOwner>();
        world.insert_resource(ActiveProjectiles::default());
        let mut physics = PhysicsWorld::new();
        let actor_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(0.0, 0.0, -500.0));
        let wall_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(300.0, 0.0, -500.0));
        world.insert_resource(physics);
        let shooter = world.spawn();
        let actor = world.spawn();
        let wall = world.spawn();
        world.insert(actor, actor_handles);
        world.insert(wall, wall_handles);
        world.insert(actor, ActorVitals { health: 0x3E8 });
        let shot = |x: f32| Projectile { position: Vec3::new(x, 0.0, 0.0), ..Projectile { shooter, ..dart() } };
        world.resource_mut::<ActiveProjectiles>().0 = vec![shot(0.0), shot(300.0), shot(-300.0)];
        // 0.5 s at 1300 u/s is 650 units: past both slabs at z -500, short of range.
        projectile_flight_system(&world, 0.5);
        assert!(world.resource::<ActiveProjectiles>().0.iter().all(|p| p.position.x == -300.0), "only the dart that missed flies on");
        byroredux_scripting::pending_trap_hit_flush_system(&world, 0.0);
        let events = world.query::<byroredux_scripting::HitEvent>().unwrap();
        let hit = events.get(actor).expect("the actor was hit");
        assert_eq!((hit.aggressor, hit.damage), (shooter, 12.0));
        let physical = hit.physical.expect("the shot carries its base weapon damage and impact direction");
        assert_eq!(physical.weapon_base_damage, 9.0);
        assert_eq!(physical.toward_source.map(Vec3::normalize), Some(Vec3::Z));
        assert!(events.get(wall).is_none(), "a bare wall takes no HitEvent");
    }

    /// PSC-TGT-003: a Target spell's projectile flies the weapon path; into a live actor it starts the spell's Target
    /// effects as the shooter's cast and queues no damage, into a wall or the open it is a miss, and a corpse stops it
    /// without landing.
    #[test]
    fn a_spell_projectile_lands_its_effects_on_an_actor_and_a_wall_is_a_miss() {
        use byroredux_core::ecs::components::ActorVitals;
        use byroredux_core::character::EffectRange;
        use byroredux_physics::PhysicsWorld;
        use byroredux_plugin::esm::records::SpellType;
        use byroredux_scripting::magic::{CanonicalSpell, SpellCastData, SpellCatalog};
        use byroredux_scripting::magic_effects::{ActiveMagicEffects, CastEffect};
        use byroredux_scripting::player_cast::{CastState, Impact};
        const SPELL: u32 = 0x77;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<byroredux_physics::RapierHandles>();
        world.register::<ActorVitals>();
        world.register::<Dead>();
        world.register::<ActiveMagicEffects>();
        world.register::<byroredux_physics::ActorColliderOwner>();
        world.insert_resource(ActiveProjectiles::default());
        world.insert_resource(CastState::default());
        let mut spells = std::collections::HashMap::new();
        spells.insert(
            SPELL,
            CanonicalSpell {
                effects: vec![CastEffect { mgef: 1, script: 0, duration: 30.0, magnitude: 1.0, value: None, conditions: None, range: EffectRange::Target, area: 0.0 }],
                cast: Some(SpellCastData { name: "Flare".into(), spell_type: SpellType::Spell, ..Default::default() }),
                ..Default::default()
            },
        );
        world.insert_resource(SpellCatalog::from_canonical(spells));
        let mut physics = PhysicsWorld::new();
        let actor_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(0.0, 0.0, -500.0));
        let wall_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(300.0, 0.0, -500.0));
        let corpse_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(-300.0, 0.0, -500.0));
        world.insert_resource(physics);
        let (shooter, actor, wall, corpse) = (world.spawn(), world.spawn(), world.spawn(), world.spawn());
        world.insert(actor, actor_handles);
        world.insert(wall, wall_handles);
        world.insert(corpse, corpse_handles);
        world.insert(actor, ActorVitals { health: 0x3E8 });
        world.insert(corpse, ActorVitals { health: 0 });
        world.insert(corpse, Dead);
        let spell_shot = |x: f32| Projectile { position: Vec3::new(x, 0.0, 0.0), spell: Some(SPELL), damage: 0.0, shooter, ..dart() };
        let fly = |world: &World, x: f32| {
            world.resource_mut::<ActiveProjectiles>().0 = vec![spell_shot(x)];
            projectile_flight_system(world, 0.5);
        };
        fly(&world, 0.0);
        assert!(world.get::<ActiveMagicEffects>(actor).is_some(), "the effect started on the actor the projectile hit");
        assert_eq!(world.resource::<CastState>().impact, Some(Impact::Landed { target: actor, started: true, fed: None }));
        byroredux_scripting::pending_trap_hit_flush_system(&world, 0.0);
        assert!(world.query::<byroredux_scripting::HitEvent>().unwrap().get(actor).is_none(), "a spell queues no weapon damage");
        assert!(world.resource::<ActiveProjectiles>().0.is_empty(), "the projectile is spent");
        fly(&world, 300.0);
        assert_eq!(world.resource::<CastState>().impact, Some(Impact::Missed), "a wall is a miss");
        fly(&world, -300.0);
        assert_eq!(world.resource::<CastState>().impact, Some(Impact::Missed), "a corpse stops it without landing");
        assert!(world.get::<ActiveMagicEffects>(corpse).is_none());
        // Open air to the end of its range: a miss too.
        world.resource_mut::<ActiveProjectiles>().0 = vec![Projectile { range_left: 100.0, ..spell_shot(600.0) }];
        world.resource_mut::<CastState>().impact = Some(Impact::Flying);
        projectile_flight_system(&world, 0.5);
        assert_eq!(world.resource::<CastState>().impact, Some(Impact::Missed));
    }

    #[test]
    fn flight_ignores_the_launchers_cached_body() {
        use byroredux_core::ecs::components::ActorVitals;
        use byroredux_physics::PhysicsWorld;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<byroredux_physics::RapierHandles>();
        world.register::<ActorVitals>();
        world.register::<Dead>();
        world.register::<byroredux_physics::ActorColliderOwner>();
        world.insert_resource(ActiveProjectiles::default());

        let mut physics = PhysicsWorld::new();
        let launcher_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(0.0, 0.0, -50.0));
        let actor_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(0.0, 0.0, -500.0));
        world.insert_resource(physics);

        let shooter = world.spawn();
        let actor = world.spawn();
        world.insert(shooter, launcher_handles);
        world.insert(actor, actor_handles);
        world.insert(actor, ActorVitals { health: 0x3E8 });
        world.resource_mut::<ActiveProjectiles>().0.push(Projectile {
            shooter,
            launcher_bodies: std::sync::Arc::from([launcher_handles.body]),
            ..dart()
        });

        projectile_flight_system(&world, 0.5);
        byroredux_scripting::pending_trap_hit_flush_system(&world, 0.0);
        let hit = world.get::<byroredux_scripting::HitEvent>(actor).expect("the actor beyond the launcher is hit");
        assert_eq!(hit.aggressor, shooter);
    }

    /// #5860 — a dart landing the frame a melee strike hit the same actor waits
    /// a frame rather than replacing the strike, so both hits reach the damage
    /// pipeline.
    #[test]
    fn a_same_frame_melee_hit_survives_a_projectile_hit() {
        use byroredux_core::ecs::components::ActorVitals;
        use byroredux_physics::PhysicsWorld;
        use byroredux_scripting::HitEvent;
        let mut world = World::new();
        byroredux_scripting::register(&mut world);
        world.register::<byroredux_physics::RapierHandles>();
        world.register::<ActorVitals>();
        world.register::<Dead>();
        world.register::<byroredux_physics::ActorColliderOwner>();
        world.insert_resource(ActiveProjectiles::default());
        let mut physics = PhysicsWorld::new();
        let actor_handles = physics.spawn_fixed_cuboid_handles(Vec3::splat(20.0), Vec3::new(0.0, 0.0, -500.0));
        world.insert_resource(physics);
        let (shooter, swordsman, actor) = (world.spawn(), world.spawn(), world.spawn());
        world.insert(actor, actor_handles);
        world.insert(actor, ActorVitals { health: 0x3E8 });
        world.insert(
            actor,
            HitEvent {
                aggressor: swordsman,
                source: swordsman,
                projectile: 0,
                damage: 25.0,
                power_attack: false,
                sneak_attack: false,
                bash_attack: false,
                blocked: false,
                arrow: false,
                physical: None,
                ignores_resistance: false,
            },
        );
        world.resource_mut::<ActiveProjectiles>().0 = vec![Projectile { shooter, ..dart() }];
        let landed = |world: &World| {
            world
                .query::<HitEvent>()
                .unwrap()
                .get(actor)
                .map(|event| (event.aggressor, event.damage))
        };

        projectile_flight_system(&world, 0.5);
        byroredux_scripting::pending_trap_hit_flush_system(&world, 0.0);
        assert_eq!(landed(&world), Some((swordsman, 25.0)), "the melee hit stands");

        // `event_cleanup_system` drains the frame's hits; the dart lands next.
        world.remove::<HitEvent>(actor);
        byroredux_scripting::pending_trap_hit_flush_system(&world, 0.0);
        assert_eq!(landed(&world), Some((shooter, 12.0)));
    }

    /// #8143 — an exploding projectile detonates when its range/fuse runs out, and a player's blast radius
    /// composes `Adjust Explosion Radius` (FNV hook 72): `SplashDamage` ×1.25 reaches an actor outside the
    /// authored 100-unit radius, while the same shot without the perk leaves that actor unhurt.
    #[test]
    fn an_exploding_projectile_detonates_and_composes_the_explosion_radius_hook() {
        use byroredux_core::character::{CharacterRulesProfile, Perks};
        use byroredux_core::ecs::components::ActorVitals;
        use byroredux_plugin::esm::records::common::CommonItemFields;
        use byroredux_plugin::esm::records::{
            ActorAiData, Aggression, Confidence, EsmIndex, ExplRecord, ItemRecord, PerkEntry, PerkEntryBody,
            PerkFunctionData, PerkRecord,
        };
        use byroredux_scripting::perk_entry_points::{fnv, install_perk_entry_points};
        use byroredux_scripting::PendingTrapHits;
        const BLAST: u32 = 0x600;
        const SPLASH_DAMAGE: u32 = 0x601;
        let run = |with_perk: bool| {
            let mut index = EsmIndex {
                game: byroredux_plugin::esm::reader::GameKind::Fallout3NV,
                character_rules: CharacterRulesProfile::FALLOUT_NEW_VEGAS,
                ..Default::default()
            };
            index.items.insert(
                0x500,
                ItemRecord {
                    form_id: 0x500,
                    common: CommonItemFields { editor_id: "Launcher".into(), ..Default::default() },
                    kind: ItemKind::weapon_stub(1, 0),
                },
            );
            index.explosions.insert(
                BLAST,
                ExplRecord { form_id: BLAST, damage: 100.0, radius: 100.0, inner_radius: 100.0, ..Default::default() },
            );
            index.perks.insert(
                SPLASH_DAMAGE,
                PerkRecord {
                    form_id: SPLASH_DAMAGE,
                    entries: vec![PerkEntry {
                        rank: 0,
                        priority: 0,
                        body: PerkEntryBody::EntryPoint {
                            entry_point_index: fnv::ADJUST_EXPLOSION_RADIUS,
                            function: 3,
                            tab_count: 2,
                            param_type: 1,
                            function_data: PerkFunctionData::Float(1.25),
                            formatter: Vec::new(),
                            extra_flags: Vec::new(),
                            details: Default::default(),
                        },
                        condition_tabs: Vec::new(),
                    }],
                    ..Default::default()
                },
            );
            let mut world = World::new();
            byroredux_scripting::register(&mut world);
            world.register::<Perks>();
            world.register::<GlobalTransform>();
            world.register::<crate::systems::faction_hostility::CombatDisposition>();
            world.register::<Dead>();
            world.register::<ActorVitals>();
            let index = std::sync::Arc::new(index);
            world.insert_resource(crate::components::LoadedCellIndex::from_arc(index.clone()));
            world.insert_resource(ActiveProjectiles::default());
            install_perk_entry_points(&mut world, &index);
            let player = world.spawn();
            let mut perks = Perks::default();
            if with_perk {
                perks.set_rank(SPLASH_DAMAGE, 1);
            }
            world.insert(player, perks);
            world.insert_resource(crate::systems::PlayerEntity(Some(player)));
            let target = world.spawn();
            world.insert(target, GlobalTransform { translation: Vec3::new(120.0, 0.0, 0.0), ..Default::default() });
            world.insert(
                target,
                crate::systems::faction_hostility::CombatDisposition(ActorAiData {
                    aggression: Aggression::Unaggressive,
                    confidence: Confidence::Average,
                    responsibility: None,
                    attack_radius: None,
                }),
            );
            world.resource_mut::<ActiveProjectiles>().0.push(Projectile {
                position: Vec3::new(0.0, 0.0, 100.0),
                velocity: Vec3::new(0.0, 0.0, -1000.0),
                range_left: 100.0,
                lifetime_left: None,
                damage: 0.0,
                weapon_base_damage: None,
                shooter: player,
                weapon: 0x500,
                explosion: BLAST,
                radius: 0.0,
                spell: None,
                arrow: false,
                ignores_resistance: false,
                launcher_bodies: std::sync::Arc::from([]),
            });
            projectile_flight_system(&world, 1.0);
            world.resource::<PendingTrapHits>().0.iter().map(|hit| (hit.target, hit.damage)).collect::<Vec<_>>()
        };
        let hits = run(true);
        assert_eq!(hits, vec![(hits[0].0, 100.0)], "SplashDamage ×1.25 reaches the actor at 120 units");
        assert!(run(false).is_empty(), "without the perk the 100-unit radius misses the actor at 120 units");
    }

    /// A projectile advances speed × dt along its velocity, spending range, and
    /// ends on range or lifetime.
    #[test]
    fn flight_advances_and_expires() {
        let Step::Flying(next) = advance(dart(), 0.1, |_, _, _| None) else { panic!("still flying") };
        assert!((next.position.z + 130.0).abs() < 1e-3, "{:?}", next.position);
        assert!((next.range_left - 9870.0).abs() < 1e-3);
        let short = Projectile { range_left: 100.0, ..dart() };
        assert_eq!(
            advance(short, 0.1, |_, _, _| None),
            Step::Expired { position: Vec3::new(0.0, 0.0, -100.0) },
            "130 units spend a 100 unit range"
        );
        let timed = Projectile { lifetime_left: Some(0.05), ..dart() };
        assert_eq!(
            advance(timed, 0.1, |_, _, _| None),
            Step::Expired { position: Vec3::new(0.0, 0.0, -130.0) }
        );
    }

    /// The sweep asks about exactly the step ahead, and a hit ends the flight.
    #[test]
    fn a_solid_in_the_step_ends_the_flight() {
        let seen = std::cell::Cell::new((Vec3::ZERO, Vec3::ZERO, 0.0));
        let step = advance(dart(), 0.1, |origin, direction, length| {
            seen.set((origin, direction, length));
            Some(40.0)
        });
        assert_eq!(step, Step::Hit { distance: 40.0 });
        let (origin, direction, length) = seen.get();
        assert_eq!(origin, Vec3::ZERO);
        assert!((direction - Vec3::NEG_Z).length() < 1e-6);
        assert!((length - 130.0).abs() < 1e-3);
    }
}
