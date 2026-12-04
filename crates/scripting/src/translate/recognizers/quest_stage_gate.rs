//! Recognizer: quest-advance-on-activate → [`QuestAdvanceOnActivate`].
//!
//! A **generic** recognizer — the abstraction payoff. It matches a
//! behavior *family*, not one named script: an `OnActivate` handler whose
//! whole job is to advance a quest. Three shapes are covered, spanning
//! the bulk of the Skyrim/FO4 quest-door / quest-activator / `default*`
//! script population — one recognizer, many scripts:
//!
//! 1. **Guarded** — `SetStage(Z)` behind one-or-more `GetStageDone(N) == E`
//!    predicates (DA10MainDoorScript, the canonical member).
//! 2. **Player-gated** — any of the above wrapped in, or conjoined with,
//!    `akActionRef == Game.GetPlayer()` (MG07 / TG05 doors, the common
//!    `default*` player-only idiom) → [`ActivatorGate::PlayerOnly`].
//! 3. **Unconditional** — the handler body is *exactly* one `SetStage(Z)`
//!    call (the `defaultSetStageOnActivate` family) → an empty
//!    [`ConditionList`] (which the dispatch system advances unconditionally).
//!
//! It extracts the stage logic (`N`, `E`, `Z`) from the AST literals and
//! resolves the *owning quest* from the attach context:
//! - `Self.GetOwningQuest()` (alias-attached, DA10) → `ctx.owning_quest`.
//! - `MyQuest.SetStage(..)` (a `Quest Property`) → the VMAD-bound FormID
//!   of that property in `ctx.script_instance`.
//!
//! Per the M47.1 lowering, the predicates become a generic
//! [`ConditionList`] of `GetStageDone` CTDAs — the same data shape the
//! `da10_main_door` hand-builder produces.
//!
//! **Correctness is conservative.** The extractor declines (a silent
//! miss) the instant it meets a condition term it doesn't model — a
//! `GetStage() < N` comparison, a `HasPerk`, an `||` — or a body that
//! carries logic beyond the advance. A missed script is harmless (no
//! behavior attached); a *misread* one would change gameplay, so the
//! recognizer never guesses past what it fully understands.

use byroredux_papyrus::ast::{Event, Script, ScriptItem, StateItem, Stmt};
use byroredux_papyrus::span::Spanned;

use crate::papyrus_demo::quest_advance::{ActivatorGate, QuestAdvanceOnActivate};
use crate::quest_stages::QuestFormId;
use crate::translate::archetype::{RecognizeCtx, Recognized};
use crate::translate::compose::{
    classify_guard_atom, int_arg, method_call, quest_via, split_and, GuardMatch, QuestRef,
};
use crate::translate::source::ScriptSource;
use crate::translate::tables::CanonicalEvent;
use byroredux_plugin::esm::records::condition::{ComparisonOp, Condition, ConditionValue, RunOn};
use byroredux_plugin::esm::records::script_instance::PropertyValue;

/// The extracted gate: predicates + target stage + how the quest is
/// named + whether activation is player-gated.
struct StageGate {
    /// `(stage, expected)` pairs from the `GetStageDone` predicates.
    /// Empty for the unconditional `defaultSetStageOnActivate` family.
    conditions: Vec<(u16, f32)>,
    target_stage: u16,
    quest_via: QuestRef,
    /// True when the advance is wrapped in `If akActionRef == Game.GetPlayer()`
    /// — the MG07 / TG05 / `default*` player-only idiom. Lowers to
    /// [`ActivatorGate::PlayerOnly`].
    player_only: bool,
}

pub fn recognize(ctx: &RecognizeCtx<'_>) -> Option<Recognized> {
    let ScriptSource::PapyrusSource(script) = ctx.source else {
        return None;
    };
    if script
        .name
        .node
        .0
        .eq_ignore_ascii_case("defaultSetStageTRIGSpecificActor")
    {
        return recognize_set_stage_trigger(ctx, script, SetStageTrigger::SpecificActor);
    }
    // M47.2 — the player-entering sibling, the most-placed quest trigger in
    // Skyrim.esm (603 references).
    if script
        .name
        .node
        .0
        .eq_ignore_ascii_case("defaultSetStageTrigScript")
    {
        return recognize_set_stage_trigger(ctx, script, SetStageTrigger::Player);
    }
    let event = find_advance_event(script)?;
    let gate = extract_stage_gate(event)?;

    // Resolve the owning quest by how the script named it.
    let owning_quest = match &gate.quest_via {
        QuestRef::OwningQuest => ctx.owning_quest?,
        // `Self` as a quest only arises in quest stage/scene fragments
        // (handled by the fragment lowerer), never in a REFR's
        // `OnActivate`/`OnTriggerEnter` handler — a REFR's `Self` is the
        // reference, which has no `SetStage`. Decline if it ever appears.
        QuestRef::SelfRef => return None,
        QuestRef::Property(name) => ctx
            .script_instance?
            .scripts
            .iter()
            .find_map(|s| {
                s.object_form_id(crate::translate::compose::vmad_property_name(name))
            })?,
    };

    let conditions: Vec<Condition> = gate
        .conditions
        .iter()
        .map(|(stage, expected)| Condition {
            function_index: 59, // GetStageDone
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(*expected),
            param_1: owning_quest,
            param_2: *stage as u32,
            run_on: RunOn::Subject,
            reference_form_id: 0,
            extra_data_id: 0,
            or_next: false,
            ..Default::default()
        })
        .collect();

    let component = QuestAdvanceOnActivate {
        owning_quest: QuestFormId(owning_quest),
        conditions,
        target_stage: gate.target_stage,
        activator_gate: if gate.player_only {
            ActivatorGate::PlayerOnly
        } else {
            ActivatorGate::Any
        },
        disable_after_advance: false,
        disable_reference_after_advance: false,
        start_if_stopped: false,
    };

    Some(Recognized::new(
        format!("quest_stage_gate@{}", script.name.node),
        move |world, entity| {
            if let Some(mut q) = world.query_mut::<QuestAdvanceOnActivate>() {
                q.insert(entity, component.clone());
            }
        },
    ))
}

/// Vanilla's reusable actor-base-gated stage trigger. Its handler casts the
/// entering reference to Actor, compares `GetActorBase()` with the VMAD-bound
/// `TriggerActor`, checks an optional prerequisite stage, sets `stage`, then
/// optionally disables itself. The script name selects this exact shipped
/// contract; every gameplay value still comes from the attached instance.
/// The two vanilla `defaultSetStageTrig*` scripts this recognizer reads off
/// their VMAD. Both set `stage` on `myQuest` when the gating actor enters,
/// behind an optional `prereqStageOPT` stage-done test, and stop on
/// `disableWhenDone` (`Disable(false)`) or their once-only option.
#[derive(Clone, Copy, PartialEq, Eq)]
enum SetStageTrigger {
    /// `defaultSetStageTRIGSpecificActor` — gated on `TriggerActor`'s base
    /// record; once-only option `onlyOnce`.
    SpecificActor,
    /// `defaultSetStageTrigScript` — gated on the player
    /// (`triggerRef == Game.GetPlayer()`); once-only option `doOnce`; starts
    /// `myQuest` first when it is not running.
    Player,
}

fn recognize_set_stage_trigger(
    ctx: &RecognizeCtx<'_>,
    script: &Script,
    variant: SetStageTrigger,
) -> Option<Recognized> {
    // Require the canonical event to exist so a corrupt/replaced PEX with the
    // same name does not gain behavior solely from its property table.
    let event = find_advance_event(script)?;
    // #3947 — same table as `find_advance_event`, so this shape check and
    // the search above cannot drift apart on casing or aliases.
    if CanonicalEvent::from_papyrus(&event.name.node.0) != CanonicalEvent::TriggerEnter {
        return None;
    }
    let instance = ctx
        .script_instance?
        .scripts
        .iter()
        .find(|instance| instance.name.eq_ignore_ascii_case(&script.name.node.0))?;
    let int_property = |name: &str| match &instance.property(name)?.value {
        PropertyValue::Int32(value) => Some(*value),
        _ => None,
    };
    // #3940 — three-case reads for the OPTIONAL properties. `Some(None)` is
    // "absent", so the caller applies its own default; `Some(Some(v))` is
    // "present and correctly typed"; `None` is "present but wrong type", which
    // must DECLINE rather than collapse onto the default.
    //
    // The required properties above (`stage`, `myQuest`, `TriggerActor`) need
    // no such split: declining is already the right answer for both absent and
    // mistyped, which is what their `?` does. It is only the optional ones that
    // have a third state to lose, and `.unwrap_or(..)` on a two-case `Option`
    // is exactly how it gets lost — a mistyped `prereqStageOPT` silently became
    // "no prerequisite", dropping the `GetStageDone(prereq) == 1` condition so
    // the trigger fires without its prerequisite; a mistyped `disableWhenDone`
    // or `onlyOnce` silently became `false`, so it re-fires on every entry.
    //
    // Mirrors `vmad_bool` (`two_state_activator.rs`), the crate's canonical
    // spelling of this contract. Same shape as #2669 / #2023 / #1909.
    let opt_int_property = |name: &str| -> Option<Option<i32>> {
        let Some(property) = instance.property(name) else {
            return Some(None);
        };
        match &property.value {
            PropertyValue::Int32(value) => Some(Some(*value)),
            _ => None,
        }
    };
    let opt_bool_property = |name: &str| -> Option<Option<bool>> {
        let Some(property) = instance.property(name) else {
            return Some(None);
        };
        match &property.value {
            PropertyValue::Bool(value) => Some(Some(*value)),
            _ => None,
        }
    };
    let object_property = |name: &str| match &instance.property(name)?.value {
        PropertyValue::Object { form_id, alias: -1 } => Some(*form_id),
        _ => None,
    };

    let owning_quest = object_property("myQuest")?;
    let activator_gate = match variant {
        SetStageTrigger::SpecificActor => ActivatorGate::BaseForm(object_property("TriggerActor")?),
        SetStageTrigger::Player => ActivatorGate::PlayerOnly,
    };
    let target_stage = u16::try_from(int_property("stage")?).ok()?;
    // An absent VMAD value falls back to the script's own initializer (the
    // decompiler restores it from the backing variable: `-1`, "no
    // prerequisite", on the vanilla script), then to `-1`.
    let script_int = |name: &str| -> Option<i32> {
        script.body.iter().find_map(|item| match &item.node {
            ScriptItem::Property(p) if p.name.node.0.eq_ignore_ascii_case(name) => {
                match p.initial_value.as_ref().map(|v| &v.node) {
                    Some(byroredux_papyrus::ast::Expr::IntLit(n)) => i32::try_from(*n).ok(),
                    _ => None,
                }
            }
            _ => None,
        })
    };
    let prerequisite = opt_int_property("prereqStageOPT")?
        .or_else(|| script_int("prereqStageOPT"))
        .unwrap_or(-1);
    let conditions = if prerequisite >= 0 {
        vec![Condition {
            function_index: 59,
            comparator: ComparisonOp::Eq,
            comparand: ConditionValue::Literal(1.0),
            param_1: owning_quest,
            param_2: prerequisite as u32,
            run_on: RunOn::Subject,
            reference_form_id: 0,
            extra_data_id: 0,
            or_next: false,
            ..Default::default()
        }]
    } else {
        Vec::new()
    };
    // #4326 — the shipped script's two options differ: `disableWhenDone` calls
    // `self.Disable(false)`, `onlyOnce` calls `GotoState("hasBeenTriggered")`.
    // Both stop the trigger in-session; only the first disables the reference.
    //
    // #5969 — an option the placement's VMAD omits keeps the *script's*
    // declared default, as `prereqStageOPT` does above: the shipped scripts
    // declare `doOnce` / `disableWhenDone` / `onlyOnce` `= True`, and most
    // vanilla placements omit them. Only a script that declares no
    // initializer falls back to `false`.
    let script_bool = |name: &str| -> bool {
        script
            .body
            .iter()
            .find_map(|item| match &item.node {
                ScriptItem::Property(p) if p.name.node.0.eq_ignore_ascii_case(name) => {
                    match p.initial_value.as_ref().map(|v| &v.node) {
                        Some(byroredux_papyrus::ast::Expr::BoolLit(value)) => Some(*value),
                        _ => None,
                    }
                }
                _ => None,
            })
            .unwrap_or(false)
    };
    let disable_when_done = opt_bool_property("disableWhenDone")?
        .unwrap_or_else(|| script_bool("disableWhenDone"));
    let once_only = match variant {
        SetStageTrigger::SpecificActor => "onlyOnce",
        SetStageTrigger::Player => "doOnce",
    };
    let component = QuestAdvanceOnActivate {
        owning_quest: QuestFormId(owning_quest),
        conditions,
        target_stage,
        activator_gate,
        disable_after_advance: disable_when_done
            || opt_bool_property(once_only)?.unwrap_or_else(|| script_bool(once_only)),
        disable_reference_after_advance: disable_when_done,
        start_if_stopped: variant == SetStageTrigger::Player,
    };
    Some(Recognized::new(
        format!("quest_stage_gate@{}", script.name.node),
        move |world, entity| {
            // #4334 — the reload consult. Removing the live component in
            // `quest_advance_system` lasted only until the cell reloaded:
            // this spawn closure ran again off the re-decompiled script and
            // re-armed the trigger, letting an `onlyOnce` placement fire
            // `SetStage` a second time (the stage can move backward and the
            // fragment re-runs). A reference whose script already parked in
            // its terminal `GotoState` — recorded in the persistent
            // `ReferenceScriptState` ledger — stays disarmed here, exactly
            // as vanilla's empty `hasBeenTriggered` state disarms its
            // handlers. The reference itself stays enabled either way;
            // `disableWhenDone`'s separate Disable-ledger handling is
            // untouched.
            let already_parked = world
                .get::<crate::scene::SceneAliasCandidate>(entity)
                .and_then(|identity| {
                    world
                        .try_resource::<crate::ReferenceScriptState>()
                        .map(|scripts| scripts.is_parked(identity.reference_form_id))
                })
                .unwrap_or(false);
            if already_parked {
                log::debug!(
                    "quest_stage_gate: reference already parked in its terminal script \
                     state — not re-arming the once-only trigger (#4334)"
                );
                return;
            }
            if let Some(mut query) = world.query_mut::<QuestAdvanceOnActivate>() {
                query.insert(entity, component.clone());
            }
        },
    ))
}

/// The script's quest-advance handler — an `OnActivate` (use-key) or
/// `OnTriggerEnter` (volume-crossing) event that is in effect **in the
/// state the script boots into**. Returns the [`Event`] (not just its body)
/// so the activator/triggerer parameter name is available for player-gate
/// detection. Both handlers take the entering reference as their first
/// parameter (`akActionRef`), so the same extraction serves both.
///
/// "Armed from spawn" is only true of the boot state's handler: the
/// `Auto State`'s own definition when it has one, otherwise the script-scope
/// (empty default state) definition the auto state inherits. A handler that
/// lives only in a non-auto state is dead until a `GotoState` the recognizer
/// never models, so it must not arm the trigger at spawn (#5639) — the
/// decompiler keys script scope on the empty state and marks the boot state
/// `is_auto` (#4319), which is the distinction used here.
///
/// `OnActivate` is preferred when a script declares both — the
/// interactive path is the more common authored intent; a script with
/// distinct advance logic per handler is rare and falls to whichever the
/// extractor fully understands.
fn find_advance_event(script: &Script) -> Option<&Event> {
    // #3947 — the handler names are interpreted by
    // `CanonicalEvent::from_papyrus`, not compared as strings here, so the
    // catalog in `translate/tables.rs` stays the single place a Papyrus
    // event name acquires meaning for the recognizer chain. Behaviour is
    // unchanged: `from_papyrus` lower-cases before matching, exactly as
    // the `eq_ignore_case` compares it replaces did.
    //
    // Iteration order is the preference documented above — `OnActivate`
    // wins over `OnTriggerEnter` when a script declares both — so this
    // stays an outer loop over the wanted events, not a membership test
    // inside the item walk.
    const PREFERENCE: [CanonicalEvent; 2] =
        [CanonicalEvent::Activate, CanonicalEvent::TriggerEnter];
    for wanted in PREFERENCE {
        // The auto state overrides the script-scope definition at boot.
        let in_auto_state = script.body.iter().find_map(|item| match &item.node {
            ScriptItem::State(st) if st.is_auto => st.body.iter().find_map(|si| match &si.node {
                StateItem::Event(e) if CanonicalEvent::from_papyrus(&e.name.node.0) == wanted => {
                    Some(e)
                }
                _ => None,
            }),
            _ => None,
        });
        if in_auto_state.is_some() {
            return in_auto_state;
        }
        let at_script_scope = script.body.iter().find_map(|item| match &item.node {
            ScriptItem::Event(e) if CanonicalEvent::from_papyrus(&e.name.node.0) == wanted => {
                Some(e)
            }
            _ => None,
        });
        if at_script_scope.is_some() {
            return at_script_scope;
        }
    }
    None
}

/// Extract the stage gate from an `OnActivate` handler. Covers three
/// shapes in the quest-advance-on-activate family, each conservative —
/// any term the extractor doesn't fully understand makes it decline
/// (a silent miss is always safe; a misread is not):
///
/// 1. **Guarded** — `If <GetStageDone-conjunction> … SetStage(Z) …` (the
///    DA10 family).
/// 2. **Player-gated** — any of the above wrapped in (or conjoined with)
///    `akActionRef == Game.GetPlayer()` (MG07 / TG05 / many `default*`).
/// 3. **Unconditional** — the body (after peeling an optional player
///    gate) is *exactly* one `SetStage(Z)` call (`defaultSetStageOnActivate`).
fn extract_stage_gate(event: &Event) -> Option<StageGate> {
    let player_param = event.params.first().map(|p| p.name.node.0.as_str());

    // Peel an outer `If akActionRef == Game.GetPlayer()` wrapper, if the
    // whole handler body is exactly that guard.
    let (body, player_only) = peel_player_gate(&event.body, player_param);

    // Shape 1/2: a guarded SetStage inside an `If`. Mirroring shape 3's
    // single-statement invariant, the post-peel body must be EXACTLY the
    // guarded `If` — a sibling statement (a `Self.Disable()` before or
    // after the gate) means the handler carries logic beyond the advance,
    // so decline rather than emit and silently drop the sibling.
    if let [only] = body
        && let Some(gate) = match_guarded_if(&only.node, player_param, player_only) {
            return Some(gate);
        }

    // Shape 3: unconditional — the body is exactly one `SetStage(Z)`.
    if let Some((target_stage, quest_via)) = single_set_stage(body) {
        return Some(StageGate {
            conditions: Vec::new(),
            target_stage,
            quest_via,
            player_only,
        });
    }

    None
}

/// If the handler body is exactly `If <player-gate> … EndIf` (no elseif /
/// else), return the inner body and `true`. Otherwise the body unchanged
/// and `false`. Only peels a *pure* player gate — a condition that also
/// carries stage predicates is left for [`classify_condition`] to handle.
fn peel_player_gate<'a>(
    body: &'a [Spanned<Stmt>],
    player_param: Option<&str>,
) -> (&'a [Spanned<Stmt>], bool) {
    if let [only] = body
        && let Stmt::If {
            condition,
            body: inner,
            elseif_clauses,
            else_body,
        } = &only.node
            && elseif_clauses.is_empty()
                && else_body.is_none()
                && crate::translate::compose::is_player_gate(&condition.node, player_param)
            {
                return (inner, true);
            }
    (body, false)
}

/// Match a single guarded `If <GetStageDone-conjunction> SetStage(Z) EndIf`
/// statement (shapes 1/2). The condition must classify cleanly through the
/// guard-primitive table and the `If` body must be *exactly* one `SetStage`
/// call — same exactly-one-statement invariant as shape 3 ([`single_set_stage`]).
/// A guarded body with any sibling statement (before or after the advance)
/// carries logic beyond the advance, so decline rather than emit and silently
/// drop it. Otherwise `None` (the caller then declines). `outer_player`
/// carries a peeled outer player gate so it folds into the returned gate.
fn match_guarded_if(
    stmt: &Stmt,
    player_param: Option<&str>,
    outer_player: bool,
) -> Option<StageGate> {
    let Stmt::If {
        condition, body, ..
    } = stmt
    else {
        return None;
    };
    // Decline if the condition mixes in any term we don't model
    // (e.g. `GetStage() < N`, a `HasPerk`, an `||`) — recognizing it
    // as a plain AND-of-GetStageDone would change its behavior.
    let (conditions, quest_via, inner_player) =
        classify_if_condition(&condition.node, player_param)?;
    let (target_stage, set_via) = single_set_stage(body)?;
    let quest_via = quest_via.unwrap_or_else(|| set_via.clone());
    // If both the predicate and the SetStage name a quest, they must
    // agree (a sane quest-gate script writes the quest it gates on).
    if quest_via != set_via {
        return None;
    }
    Some(StageGate {
        conditions,
        target_stage,
        quest_via,
        player_only: outer_player || inner_player,
    })
}

/// Classify an `If` condition through the [`compose`] guard-primitive
/// table. Splits the condition into atomic predicates on `&&` (a `||` is
/// left as one atom that no primitive claims), runs each atom through the
/// table, and accumulates the result. Returns `None` the moment it meets
/// an atom no primitive models — the caller then declines rather than
/// silently dropping the unmodeled guard. Also declines if two predicates
/// name *different* quests (#1905), since only one quest is resolved and
/// stamped onto every emitted Condition. On success: the
/// `(stage, expected)` predicates, the single quest all predicates name,
/// and whether a player-gate term was present.
///
/// [`compose`]: crate::translate::compose
type StageGateGuards = (Vec<(u16, f32)>, Option<QuestRef>, bool);

fn classify_if_condition(
    cond: &byroredux_papyrus::ast::Expr,
    player_param: Option<&str>,
) -> Option<StageGateGuards> {
    let mut atoms = Vec::new();
    split_and(cond, &mut atoms);

    let mut conditions = Vec::new();
    let mut quest_via: Option<QuestRef> = None;
    let mut player = false;
    for atom in atoms {
        // First match wins; an atom the table can't claim → decline whole.
        match classify_guard_atom(atom, player_param)? {
            GuardMatch::PlayerGate => player = true,
            GuardMatch::StageDone {
                via,
                stage,
                expected,
            } => {
                conditions.push((stage, expected));
                // All predicates must name the SAME quest. `recognize`
                // resolves one `owning_quest` and stamps it onto every
                // emitted Condition's param_1, so a mixed-quest gate (e.g.
                // `Self.GetOwningQuest().GetStageDone(37) && Other.GetStageDone(5)`)
                // would silently retarget the second predicate to the first
                // quest. Decline rather than mis-attribute (#1905).
                match &quest_via {
                    Some(existing) if *existing != via => return None,
                    Some(_) => {}
                    None => quest_via = Some(via),
                }
            }
        }
    }
    Some((conditions, quest_via, player))
}

/// The single `SetStage(Z)` of a body that contains *only* that call —
/// the conservative unconditional shape. `None` if the body has any
/// other statement (which might be a guard we don't model).
fn single_set_stage(body: &[Spanned<Stmt>]) -> Option<(u16, QuestRef)> {
    let [only] = body else {
        return None;
    };
    let Stmt::ExprStmt(e) = &only.node else {
        return None;
    };
    let (object, args) = method_call(&e.node, "SetStage")?;
    let target = u16::try_from(int_arg(args, 0)?).ok()?;
    Some((target, quest_via(object)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::papyrus_demo::quest_advance::da10_main_door;
    use crate::translate::translate_script;
    use byroredux_papyrus::parse_script;
    use byroredux_plugin::esm::reader::GameKind;
    use byroredux_plugin::esm::records::script_instance::{
        PropertyValue, ScriptInstance, ScriptInstanceData, ScriptProperty,
    };

    const GATE_SRC: &str = include_str!("../../../../../docs/r5/source/ExampleStageGate.psc");
    const DA10_QUEST: u32 = 0x0002_2f08; // the real DA10 quest FormID

    #[test]
    fn recognizes_the_stage_gate_and_matches_the_hand_builder_shape() {
        let (script, errors) = parse_script(GATE_SRC).expect("stage-gate .psc parses");
        assert!(errors.is_empty(), "clean parse: {errors:?}");
        let source = ScriptSource::PapyrusSource(&script);

        // The script uses GetOwningQuest → owning quest comes from the alias
        // attach context (here the real DA10 quest FormID).
        let recognized = translate_script(&source, GameKind::Skyrim, None, Some(DA10_QUEST))
            .expect("quest_stage_gate recognized");
        assert_eq!(recognized.archetype, "quest_stage_gate@ExampleStageGate");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);

        let q = world
            .query::<QuestAdvanceOnActivate>()
            .expect("QuestAdvanceOnActivate registered");
        let got = q.get(entity).expect("component spawned");
        // The hand builder's shape with the test script's own stages (60 done,
        // 70 not yet, set 70).
        let mut expected = da10_main_door(QuestFormId(DA10_QUEST));
        expected.target_stage = 70;
        expected.conditions[0].param_2 = 60;
        expected.conditions[1].param_2 = 70;

        assert_eq!(got.owning_quest, expected.owning_quest);
        assert_eq!(got.target_stage, expected.target_stage); // 70
        assert_eq!(got.conditions.len(), expected.conditions.len()); // 2
        for (g, e) in got.conditions.iter().zip(expected.conditions.iter()) {
            assert_eq!(g.function_index, e.function_index); // 59
            assert_eq!(g.param_1, e.param_1); // quest
            assert_eq!(g.param_2, e.param_2); // stage 60 / 70
            assert_eq!(g.comparand, e.comparand); // 1.0 / 0.0
        }
    }

    #[test]
    fn declines_when_owning_quest_unavailable() {
        // Same DA10 shape, but the alias-owning quest isn't supplied:
        // the recognizer can read the stage logic but can't bind the
        // quest, so it declines (silent miss until the attach context
        // provides it).
        let (script, _) = parse_script(GATE_SRC).unwrap();
        let source = ScriptSource::PapyrusSource(&script);
        assert!(translate_script(&source, GameKind::Skyrim, None, None).is_none());
    }

    #[test]
    fn binds_quest_property_form_via_vmad() {
        // The other quest-gate form: `MyQuest.SetStage(20)` gated on
        // `MyQuest.GetStageDone(10)`, where MyQuest is a Quest Property
        // bound by VMAD to a FormID.
        let src = "ScriptName GenericDoor extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If MyQuest.GetStageDone(10) == 1\n\
                   MyQuest.SetStage(20)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);

        // VMAD binds MyQuest → FormID 0x00012345.
        let instance = ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "GenericDoor".into(),
                status: 1,
                properties: vec![ScriptProperty {
                    name: "MyQuest".into(),
                    status: 1,
                    value: PropertyValue::Object {
                        form_id: 0x0001_2345,
                        alias: -1,
                    },
                }],
            }],
        };

        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("recognized via VMAD quest-property binding");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        let got = q.get(entity).unwrap();
        assert_eq!(got.owning_quest, QuestFormId(0x0001_2345));
        assert_eq!(got.target_stage, 20);
        assert_eq!(got.conditions.len(), 1);
        assert_eq!(got.conditions[0].param_2, 10); // stage 10
    }

    #[test]
    fn recognizes_specific_actor_stage_trigger_from_vmad() {
        let src = "ScriptName defaultSetStageTRIGSpecificActor extends ObjectReference\n\
                   Event OnTriggerEnter(ObjectReference triggerRef)\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("specific actor trigger parses");
        assert!(errors.is_empty(), "{errors:?}");
        let instance = ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "defaultSetStageTRIGSpecificActor".into(),
                status: 1,
                properties: vec![
                    ScriptProperty {
                        name: "myQuest".into(),
                        status: 1,
                        value: PropertyValue::Object {
                            form_id: 0x3372B,
                            alias: -1,
                        },
                    },
                    ScriptProperty {
                        name: "TriggerActor".into(),
                        status: 1,
                        value: PropertyValue::Object {
                            form_id: 0x654E5,
                            alias: -1,
                        },
                    },
                    ScriptProperty {
                        name: "prereqStageOPT".into(),
                        status: 1,
                        value: PropertyValue::Int32(15),
                    },
                    ScriptProperty {
                        name: "stage".into(),
                        status: 1,
                        value: PropertyValue::Int32(22),
                    },
                    ScriptProperty {
                        name: "disableWhenDone".into(),
                        status: 1,
                        value: PropertyValue::Bool(true),
                    },
                ],
            }],
        };
        let source = ScriptSource::PapyrusSource(&script);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("specific actor trigger recognized");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let component = world
            .get::<QuestAdvanceOnActivate>(entity)
            .expect("quest stage trigger component");
        assert_eq!(component.owning_quest, QuestFormId(0x3372B));
        assert_eq!(component.target_stage, 22);
        assert_eq!(component.conditions.len(), 1);
        assert_eq!(component.conditions[0].param_2, 15);
        assert!(matches!(
            component.activator_gate,
            ActivatorGate::BaseForm(0x654E5)
        ));
        assert!(component.disable_after_advance);
        assert!(
            component.disable_reference_after_advance,
            "disableWhenDone is the shipped script's self.Disable(false) (#4326)"
        );
    }

    /// The vanilla `defaultSetStageTrigScript` property shape, defaults as
    /// the decompiler restores them from the backing variables.
    const PLAYER_TRIGGER_SRC: &str = "ScriptName defaultSetStageTrigScript extends ObjectReference\n\
        Bool Property doOnce = True Auto\n\
        Bool Property disableWhenDone = True Auto\n\
        Int Property prereqStageOPT = -1 Auto\n\
        Quest Property myQuest Auto\n\
        Int Property stage Auto\n\
        Auto State waitingForPlayer\n\
        Event OnTriggerEnter(ObjectReference triggerRef)\n\
        EndEvent\n\
        EndState\n";

    fn player_trigger_instance(extra: Vec<ScriptProperty>) -> ScriptInstanceData {
        let mut properties = vec![
            ScriptProperty {
                name: "myQuest".into(),
                status: 1,
                value: PropertyValue::Object {
                    form_id: 0x0001_F251,
                    alias: -1,
                },
            },
            ScriptProperty {
                name: "stage".into(),
                status: 1,
                value: PropertyValue::Int32(10),
            },
        ];
        properties.extend(extra);
        ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "defaultSetStageTrigScript".into(),
                status: 1,
                properties,
            }],
        }
    }

    /// M47.2 — `defaultSetStageTrigScript` (603 Skyrim.esm references):
    /// player-gated, the prerequisite defaulting to the script's own `-1`
    /// ("none") when the VMAD omits it, `doOnce` stopping the trigger, and
    /// the quest started first when it is not running.
    #[test]
    fn recognizes_the_player_set_stage_trigger() {
        let (script, errors) = parse_script(PLAYER_TRIGGER_SRC).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);
        let recognized = translate_script(
            &source,
            GameKind::Skyrim,
            Some(&player_trigger_instance(vec![])),
            None,
        )
        .expect("recognized");
        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let component = world.get::<QuestAdvanceOnActivate>(entity).unwrap().clone();
        assert_eq!(component.owning_quest, QuestFormId(0x0001_F251));
        assert_eq!(component.target_stage, 10);
        assert!(component.conditions.is_empty(), "prereq -1: no prerequisite");
        assert!(matches!(component.activator_gate, ActivatorGate::PlayerOnly));
        assert!(component.start_if_stopped);
        assert!(
            component.disable_after_advance && component.disable_reference_after_advance,
            "an omitted `doOnce` / `disableWhenDone` keep the script's `= True` (#5969)"
        );

        // A VMAD that sets both options false overrides the script defaults.
        let recognized = translate_script(
            &source,
            GameKind::Skyrim,
            Some(&player_trigger_instance(vec![
                ScriptProperty {
                    name: "doOnce".into(),
                    status: 1,
                    value: PropertyValue::Bool(false),
                },
                ScriptProperty {
                    name: "disableWhenDone".into(),
                    status: 1,
                    value: PropertyValue::Bool(false),
                },
            ])),
            None,
        )
        .expect("recognized");
        let explicit = world.spawn();
        (recognized.spawn)(&mut world, explicit);
        let component = world.get::<QuestAdvanceOnActivate>(explicit).unwrap().clone();
        assert!(!component.disable_after_advance, "doOnce = False in the VMAD wins");
        assert!(!component.disable_reference_after_advance);

        // A VMAD prerequisite and doOnce.
        let recognized = translate_script(
            &source,
            GameKind::Skyrim,
            Some(&player_trigger_instance(vec![
                ScriptProperty {
                    name: "prereqStageOPT".into(),
                    status: 1,
                    value: PropertyValue::Int32(5),
                },
                ScriptProperty {
                    name: "doOnce".into(),
                    status: 1,
                    value: PropertyValue::Bool(true),
                },
            ])),
            None,
        )
        .expect("recognized");
        let other = world.spawn();
        (recognized.spawn)(&mut world, other);
        let component = world.get::<QuestAdvanceOnActivate>(other).unwrap().clone();
        assert_eq!(component.conditions[0].param_2, 5);
        assert!(component.disable_after_advance);
        assert!(component.disable_reference_after_advance, "disableWhenDone defaults to True");
    }

    /// M47.2 — the player entering starts the stopped quest and sets the
    /// stage; another actor entering does nothing.
    #[test]
    fn the_player_set_stage_trigger_starts_and_advances_its_quest() {
        use crate::quest_stages::QuestStageState;
        let (script, _) = parse_script(PLAYER_TRIGGER_SRC).expect("parses");
        let recognized = translate_script(
            &ScriptSource::PapyrusSource(&script),
            GameKind::Skyrim,
            Some(&player_trigger_instance(vec![])),
            None,
        )
        .expect("recognized");
        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        world.insert_resource(QuestStageState::default());
        let player = world.spawn();
        world.insert_resource(crate::papyrus_demo::PapyrusPlayerEntity(player));
        let npc = world.spawn();
        let trigger = world.spawn();
        (recognized.spawn)(&mut world, trigger);
        let quest = QuestFormId(0x0001_F251);

        let enter = |world: &byroredux_core::ecs::world::World, who| {
            world
                .query_mut::<crate::OnTriggerEnterEvent>()
                .unwrap()
                .insert(trigger, crate::OnTriggerEnterEvent { triggerers: vec![who] });
            crate::papyrus_demo::quest_advance::quest_advance_system(world);
            world.query_mut::<crate::OnTriggerEnterEvent>().unwrap().remove(trigger);
        };
        enter(&world, npc);
        assert!(!world.resource::<QuestStageState>().is_running(quest));
        enter(&world, player);
        let stages = world.resource::<QuestStageState>();
        assert!(stages.is_running(quest), "started first");
        assert_eq!(stages.get_stage(quest), 10);
    }

    /// #4326 — `onlyOnce` stops the trigger (the shipped script's
    /// `GotoState("hasBeenTriggered")`) but never disables the reference, so
    /// it must not reach `ReferenceEnableState` the way `disableWhenDone` does.
    #[test]
    fn only_once_stops_the_trigger_without_disabling_the_reference() {
        let script = specific_actor_source();
        let instance = specific_actor_instance(Some(("onlyOnce", PropertyValue::Bool(true))));
        let source = ScriptSource::PapyrusSource(&script);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("onlyOnce trigger recognized");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let component = world
            .get::<QuestAdvanceOnActivate>(entity)
            .expect("quest stage trigger component");
        assert!(component.disable_after_advance);
        assert!(!component.disable_reference_after_advance);
    }

    /// #4334 — the reload leg the test above can't reach: after the advance
    /// parked the script's terminal state in `ReferenceScriptState`, a cell
    /// reload runs this spawn closure again on a fresh entity for the SAME
    /// reference — exactly what `attach_vmad_scripts` produces from the
    /// re-decompiled `.pex` — and it must not re-arm the trigger. This is
    /// the failure the issue was filed on: `SetStage` firing a second time
    /// could move the stage backward and re-run its fragment.
    #[test]
    fn parked_only_once_trigger_does_not_rearm_on_reload() {
        let script = specific_actor_source();
        let instance = specific_actor_instance(Some(("onlyOnce", PropertyValue::Bool(true))));
        let source = ScriptSource::PapyrusSource(&script);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("onlyOnce trigger recognized");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        world.insert(
            entity,
            crate::scene::SceneAliasCandidate {
                reference_form_id: 0x0008_4070,
                ..Default::default()
            },
        );
        // The earlier advance already parked the script's terminal state.
        world
            .resource_mut::<crate::ReferenceScriptState>()
            .park(0x0008_4070);

        (recognized.spawn)(&mut world, entity);
        assert!(
            world.get::<QuestAdvanceOnActivate>(entity).is_none(),
            "a reload must not re-arm an onlyOnce trigger whose script is \
             parked in its terminal state (#4334)"
        );
    }

    /// #3940 — build the `defaultSetStageTRIGSpecificActor` VMAD shape with
    /// the three required properties well-typed, then let the caller override
    /// or omit one optional property. Used by the pair of tests below.
    fn specific_actor_instance(optional: Option<(&str, PropertyValue)>) -> ScriptInstanceData {
        let mut properties = vec![
            ScriptProperty {
                name: "myQuest".into(),
                status: 1,
                value: PropertyValue::Object {
                    form_id: 0x3372B,
                    alias: -1,
                },
            },
            ScriptProperty {
                name: "TriggerActor".into(),
                status: 1,
                value: PropertyValue::Object {
                    form_id: 0x654E5,
                    alias: -1,
                },
            },
            ScriptProperty {
                name: "stage".into(),
                status: 1,
                value: PropertyValue::Int32(22),
            },
        ];
        if let Some((name, value)) = optional {
            properties.push(ScriptProperty {
                name: name.into(),
                status: 1,
                value,
            });
        }
        ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "defaultSetStageTRIGSpecificActor".into(),
                status: 1,
                properties,
            }],
        }
    }

    /// `defaultSetStageTRIGSpecificActor` as shipped: both options declare
    /// `= True` (#5969), unlike [`specific_actor_source`]'s bare event.
    fn specific_actor_source_with_shipped_defaults() -> byroredux_papyrus::ast::Script {
        let src = "ScriptName defaultSetStageTRIGSpecificActor extends ObjectReference\n\
                   Bool Property disableWhenDone = True Auto\n\
                   Bool Property onlyOnce = True Auto\n\
                   Event OnTriggerEnter(ObjectReference triggerRef)\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("specific actor trigger parses");
        assert!(errors.is_empty(), "{errors:?}");
        script
    }

    fn specific_actor_source() -> byroredux_papyrus::ast::Script {
        let src = "ScriptName defaultSetStageTRIGSpecificActor extends ObjectReference\n\
                   Event OnTriggerEnter(ObjectReference triggerRef)\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("specific actor trigger parses");
        assert!(errors.is_empty(), "{errors:?}");
        script
    }

    /// #3940 — a present-but-wrong-typed OPTIONAL property must make the
    /// recognizer DECLINE, not silently collapse onto its default.
    ///
    /// Before the fix, `int_property("prereqStageOPT").unwrap_or(-1)` and
    /// `bool_property(name, false)` mapped "present but wrong type" onto the
    /// same value as "absent". The consequences are not cosmetic: a mistyped
    /// `prereqStageOPT` drops the `GetStageDone(prereq) == 1` condition
    /// entirely, so the trigger advances the quest without its prerequisite;
    /// a mistyped `disableWhenDone` / `onlyOnce` leaves
    /// `disable_after_advance` false, so the trigger re-fires on every entry.
    ///
    /// This is the two-case collapse #2669 fixed in `two_state_activator.rs`
    /// and #2023 / #1909 fixed in their own recognizers.
    #[test]
    fn declines_specific_actor_trigger_on_mistyped_optional_property() {
        // Each optional property, given a value of the wrong PropertyValue
        // variant. `prereqStageOPT` wants Int32, the other two want Bool.
        let mistyped = [
            ("prereqStageOPT", PropertyValue::Bool(true)),
            ("disableWhenDone", PropertyValue::Int32(1)),
            ("onlyOnce", PropertyValue::Int32(1)),
        ];
        let script = specific_actor_source();
        for (name, value) in mistyped {
            let instance = specific_actor_instance(Some((name, value)));
            let source = ScriptSource::PapyrusSource(&script);
            assert!(
                translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
                "a present-but-wrong-typed `{name}` must decline, not collapse onto \
                 its default (#3940)"
            );
        }
    }

    /// #3940 companion — the fix must not turn ABSENCE into a decline. An
    /// omitted optional property is legitimate and keeps its default: no
    /// prerequisite condition, and `disable_after_advance == false`.
    #[test]
    fn absent_optional_properties_still_recognize_with_defaults() {
        let script = specific_actor_source();
        let instance = specific_actor_instance(None);
        let source = ScriptSource::PapyrusSource(&script);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("omitting every optional property must still recognize (#3940)");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let component = world
            .get::<QuestAdvanceOnActivate>(entity)
            .expect("quest stage trigger component")
            .clone();
        assert_eq!(component.target_stage, 22);
        assert!(
            component.conditions.is_empty(),
            "an absent `prereqStageOPT` means no prerequisite condition"
        );
        assert!(
            !component.disable_after_advance,
            "absent options on a script that declares no initializer default to false"
        );
        assert!(!component.disable_reference_after_advance);

        // #5969 — the shipped script declares both `= True`, so a placement
        // that omits them fires once and disables itself.
        let shipped = specific_actor_source_with_shipped_defaults();
        let source = ScriptSource::PapyrusSource(&shipped);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("recognized with the shipped script");
        let other = world.spawn();
        (recognized.spawn)(&mut world, other);
        let component = world.get::<QuestAdvanceOnActivate>(other).unwrap().clone();
        assert!(component.disable_after_advance);
        assert!(component.disable_reference_after_advance);
    }

    /// #2186 — the same shape, but the `Quest Property` is alias-bound.
    ///
    /// The recognizer must DECLINE rather than bind `owning_quest` to the
    /// raw `form_id` sitting beside the alias index; resolving an
    /// alias-bound property needs the quest-alias-fill subsystem, and the
    /// stored `form_id` is not the intended target. Emitting the component
    /// anyway stamps every condition's `param_1` with the wrong quest.
    ///
    /// `ObjectRef::Property` already declined this way; `QuestRef::Property`
    /// went through the lax `object_form_id`, which discarded `alias`.
    #[test]
    fn declines_alias_bound_quest_property() {
        let src = "ScriptName GenericDoor extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If MyQuest.GetStageDone(10) == 1\n\
                   MyQuest.SetStage(20)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);

        // Identical to `binds_quest_property_form_via_vmad` except the
        // property is alias-bound (alias = 3, not the -1 sentinel).
        let instance = ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "GenericDoor".into(),
                status: 1,
                properties: vec![ScriptProperty {
                    name: "MyQuest".into(),
                    status: 1,
                    value: PropertyValue::Object {
                        form_id: 0x0001_2345,
                        alias: 3,
                    },
                }],
            }],
        };

        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "an alias-bound Quest property must decline, not resolve to the raw \
             form_id beside the alias index (#2186)"
        );
    }

    #[test]
    fn declines_mixed_quest_conjunction() {
        // A gate whose AND-conjunction predicates on TWO different quests
        // must be DECLINED, not emitted with the second predicate silently
        // retargeted onto the first quest (#1905). The SetStage receiver
        // matches the first predicate's quest, so the same-quest cross-check
        // at `match_guarded_if` passes — only the per-atom compare catches it.
        let src = "ScriptName MixedGate extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Quest Property OtherQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If MyQuest.GetStageDone(37) == 1 && OtherQuest.GetStageDone(5) == 1\n\
                   MyQuest.SetStage(40)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);

        // Bind BOTH quests so the decline is provably on the mixed-quest
        // guard, not on an unresolved FormID.
        let instance = ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "MixedGate".into(),
                status: 1,
                properties: vec![
                    ScriptProperty {
                        name: "MyQuest".into(),
                        status: 1,
                        value: PropertyValue::Object {
                            form_id: 0x0001_2345,
                            alias: -1,
                        },
                    },
                    ScriptProperty {
                        name: "OtherQuest".into(),
                        status: 1,
                        value: PropertyValue::Object {
                            form_id: 0x0006_789A,
                            alias: -1,
                        },
                    },
                ],
            }],
        };

        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "mixed-quest gate must be declined, not retargeted"
        );
    }

    /// A VMAD-bound `Quest Property` instance for the synthetic
    /// `default*`-shaped tests below (binds `MyQuest` → a FormID).
    fn quest_property_instance(script_name: &str, form_id: u32) -> ScriptInstanceData {
        ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: script_name.into(),
                status: 1,
                properties: vec![ScriptProperty {
                    name: "MyQuest".into(),
                    status: 1,
                    value: PropertyValue::Object { form_id, alias: -1 },
                }],
            }],
        }
    }

    /// Unconditional `defaultSetStageOnActivate` shape: the handler body
    /// is a single `MyQuest.SetStage(30)` with no guard. Recognized as a
    /// quest advance with an empty `ConditionList` (the system treats an
    /// empty list as "advance unconditionally").
    #[test]
    fn recognizes_unconditional_set_stage() {
        let src = "ScriptName SetStageActi extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   MyQuest.SetStage(30)\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("SetStageActi", 0x0000_ABCD);

        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("unconditional SetStage recognized");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        let got = q.get(entity).unwrap();
        assert_eq!(got.owning_quest, QuestFormId(0x0000_ABCD));
        assert_eq!(got.target_stage, 30);
        assert!(got.conditions.is_empty(), "unconditional → no predicates");
        assert!(matches!(got.activator_gate, ActivatorGate::Any));
    }

    /// Player-gated shape: `If akActionRef == Game.GetPlayer()` wrapping a
    /// guarded SetStage (MG07 / TG05 / `default*` door idiom). The gate
    /// lowers to `ActivatorGate::PlayerOnly`; the inner stage predicate is
    /// still extracted.
    #[test]
    fn recognizes_player_gated_advance() {
        let src = "ScriptName PlayerDoor extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If akActionRef == Game.GetPlayer()\n\
                   If MyQuest.GetStageDone(10) == 1\n\
                   MyQuest.SetStage(20)\n\
                   EndIf\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("PlayerDoor", 0x0000_1111);

        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("player-gated advance recognized");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        let got = q.get(entity).unwrap();
        assert_eq!(got.target_stage, 20);
        assert_eq!(got.conditions.len(), 1);
        assert_eq!(got.conditions[0].param_2, 10);
        assert!(
            matches!(got.activator_gate, ActivatorGate::PlayerOnly),
            "the player gate lowers to PlayerOnly",
        );
    }

    /// Player-gate term conjoined inline (not nested):
    /// `If akActionRef == Game.GetPlayer() && MyQuest.GetStageDone(5) == 1`.
    #[test]
    fn recognizes_inline_player_gate_conjunction() {
        let src = "ScriptName InlineGate extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If akActionRef == Game.GetPlayer() && MyQuest.GetStageDone(5) == 1\n\
                   MyQuest.SetStage(15)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("InlineGate", 0x0000_2222);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("inline player-gate conjunction recognized");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        let got = q.get(entity).unwrap();
        assert_eq!(got.target_stage, 15);
        assert_eq!(got.conditions.len(), 1);
        assert_eq!(got.conditions[0].param_2, 5);
        assert!(matches!(got.activator_gate, ActivatorGate::PlayerOnly));
    }

    /// The player gate is recognized regardless of operand order and
    /// through an `as Actor` cast — `Game.GetPlayer() as Actor == akActionRef`
    /// is the same gate as `akActionRef == Game.GetPlayer()`. Exercises the
    /// reversed-pair and cast-unwrap branches of the gate detector.
    #[test]
    fn player_gate_reversed_order_and_cast() {
        let src = "ScriptName RevGate extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If (Game.GetPlayer() as Actor) == akActionRef\n\
                   MyQuest.SetStage(7)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("RevGate", 0x0000_7777);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("reversed/cast player gate recognized");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        let got = q.get(entity).unwrap();
        assert_eq!(got.target_stage, 7);
        assert!(
            matches!(got.activator_gate, ActivatorGate::PlayerOnly),
            "reversed-order / cast player gate still lowers to PlayerOnly",
        );
    }

    /// Correctness guard: a condition that mixes in a term the extractor
    /// doesn't model (`MyQuest.GetStage() >= 10`) must DECLINE, not get
    /// misread as an unconditional or partial advance. A silent miss is
    /// always safe; a behavior change is not.
    #[test]
    fn declines_unmodeled_condition_term() {
        let src = "ScriptName CmpDoor extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If MyQuest.GetStage() >= 10\n\
                   MyQuest.SetStage(20)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("CmpDoor", 0x0000_3333);
        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "an unmodeled GetStage comparison must decline, not misread",
        );
    }

    /// Trigger-volume shape: the advance lives in an `OnTriggerEnter`
    /// handler (the `default*Trigger` family) rather than `OnActivate`.
    /// The same extraction applies — the entering reference is the first
    /// parameter either way — so the recognizer claims it and produces the
    /// same `QuestAdvanceOnActivate`, which the dispatch system fires from
    /// an `OnTriggerEnterEvent`.
    #[test]
    fn recognizes_on_trigger_enter_advance() {
        let src = "ScriptName TriggerBox extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnTriggerEnter(ObjectReference akActionRef)\n\
                   If akActionRef == Game.GetPlayer()\n\
                   MyQuest.SetStage(25)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("TriggerBox", 0x0000_5555);

        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("OnTriggerEnter advance recognized");
        assert_eq!(recognized.archetype, "quest_stage_gate@TriggerBox");

        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        let got = q.get(entity).unwrap();
        assert_eq!(got.target_stage, 25);
        assert!(got.conditions.is_empty());
        assert!(
            matches!(got.activator_gate, ActivatorGate::PlayerOnly),
            "the player gate lowers to PlayerOnly even on the trigger path",
        );
    }

    /// Unconditional advance via the alias-owning quest: the receiver is
    /// `Self.GetOwningQuest()` (not a Quest Property), so the owning quest
    /// comes from the attach context, and there are no stage predicates.
    #[test]
    fn recognizes_unconditional_owning_quest_advance() {
        let src = "ScriptName AliasDoor extends ReferenceAlias\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   Self.GetOwningQuest().SetStage(50)\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);

        // No quest property — resolves only with the alias-owning quest.
        assert!(
            translate_script(&source, GameKind::Skyrim, None, None).is_none(),
            "without the owning quest the advance can't bind — declines",
        );
        let recognized = translate_script(&source, GameKind::Skyrim, None, Some(0x0001_9999))
            .expect("owning-quest unconditional advance recognized");
        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        let got = q.get(entity).unwrap();
        assert_eq!(got.owning_quest, QuestFormId(0x0001_9999));
        assert_eq!(got.target_stage, 50);
        assert!(got.conditions.is_empty());
    }

    /// When a script declares BOTH handlers, `OnActivate` wins (the
    /// interactive path is the authored intent; the priority is fixed).
    #[test]
    fn on_activate_wins_over_on_trigger_enter() {
        let src = "ScriptName DualHandler extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnTriggerEnter(ObjectReference akActionRef)\n\
                   MyQuest.SetStage(99)\n\
                   EndEvent\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   MyQuest.SetStage(10)\n\
                   EndEvent\n";
        let (script, errors) = parse_script(src).expect("parses");
        assert!(errors.is_empty(), "{errors:?}");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("DualHandler", 0x0000_6666);
        let recognized = translate_script(&source, GameKind::Skyrim, Some(&instance), None)
            .expect("dual-handler recognized");
        let mut world = byroredux_core::ecs::world::World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        (recognized.spawn)(&mut world, entity);
        let q = world.query::<QuestAdvanceOnActivate>().unwrap();
        assert_eq!(
            q.get(entity).unwrap().target_stage,
            10,
            "OnActivate's SetStage(10) must win over OnTriggerEnter's SetStage(99)",
        );
    }

    /// #5639: the advance handler must be the one in effect in the state the
    /// script boots into. A handler that exists only in a non-auto state is
    /// dead until a `GotoState` the recognizer does not model, so it must not
    /// arm the trigger at spawn; the `Auto State`'s own handler (the shipped
    /// `default*` shape) still does, and overrides a script-scope definition.
    #[test]
    fn advance_handler_must_be_in_the_boot_state() {
        let recognize = |src: &str| {
            let (script, errors) = parse_script(src).expect("parses");
            assert!(errors.is_empty(), "{errors:?}");
            let source = ScriptSource::PapyrusSource(&script);
            let instance = quest_property_instance("StateScript", 0x0000_7777);
            let recognized =
                translate_script(&source, GameKind::Skyrim, Some(&instance), None)?;
            let mut world = byroredux_core::ecs::world::World::new();
            crate::register(&mut world);
            let entity = world.spawn();
            (recognized.spawn)(&mut world, entity);
            let q = world.query::<QuestAdvanceOnActivate>().unwrap();
            Some(q.get(entity).unwrap().target_stage)
        };

        // The only OnActivate lives in a state the script never boots into.
        assert_eq!(
            recognize(
                "ScriptName StateScript extends ObjectReference\n\
                 Quest Property MyQuest Auto\n\
                 Auto State Waiting\n\
                 EndState\n\
                 State Armed\n\
                 Event OnActivate(ObjectReference akActionRef)\n\
                 MyQuest.SetStage(10)\n\
                 EndEvent\n\
                 EndState\n"
            ),
            None,
            "a non-auto state's handler is not armed from spawn"
        );

        // The Auto State's own handler is the boot-state one.
        assert_eq!(
            recognize(
                "ScriptName StateScript extends ObjectReference\n\
                 Quest Property MyQuest Auto\n\
                 Auto State Waiting\n\
                 Event OnActivate(ObjectReference akActionRef)\n\
                 MyQuest.SetStage(10)\n\
                 EndEvent\n\
                 EndState\n"
            ),
            Some(10)
        );

        // ... and it overrides a script-scope definition of the same event.
        assert_eq!(
            recognize(
                "ScriptName StateScript extends ObjectReference\n\
                 Quest Property MyQuest Auto\n\
                 Event OnActivate(ObjectReference akActionRef)\n\
                 MyQuest.SetStage(99)\n\
                 EndEvent\n\
                 Auto State Waiting\n\
                 Event OnActivate(ObjectReference akActionRef)\n\
                 MyQuest.SetStage(10)\n\
                 EndEvent\n\
                 EndState\n"
            ),
            Some(10),
            "the auto state's handler overrides the script-scope one at boot"
        );

        // A script-scope handler (no auto state) is the boot handler.
        assert_eq!(
            recognize(
                "ScriptName StateScript extends ObjectReference\n\
                 Quest Property MyQuest Auto\n\
                 Event OnActivate(ObjectReference akActionRef)\n\
                 MyQuest.SetStage(10)\n\
                 EndEvent\n"
            ),
            Some(10)
        );
    }

    /// A handler with no `SetStage` at all isn't a quest advance — decline.
    #[test]
    fn declines_handler_without_set_stage() {
        let src = "ScriptName Chatty extends ObjectReference\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   Debug.Notification(\"hi\")\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        assert!(translate_script(&source, GameKind::Skyrim, None, None).is_none());
    }

    /// The advance names a `Quest Property`, but the VMAD instance doesn't
    /// bind it (property absent) — the quest can't be resolved, so decline
    /// rather than attach an advance pointing at form 0.
    #[test]
    fn declines_when_quest_property_unbound() {
        let src = "ScriptName UnboundQuest extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   MyQuest.SetStage(20)\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);

        // VMAD present but binds a DIFFERENT property name.
        let instance = ScriptInstanceData {
            version: 5,
            object_format: 2,
            scripts: vec![ScriptInstance {
                name: "UnboundQuest".into(),
                status: 1,
                properties: vec![ScriptProperty {
                    name: "SomeOtherQuest".into(),
                    status: 1,
                    value: PropertyValue::Object {
                        form_id: 0x0001_2345,
                        alias: -1,
                    },
                }],
            }],
        };
        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "an unbound Quest property can't resolve — must decline",
        );
        // And with no VMAD at all: also declines.
        assert!(translate_script(&source, GameKind::Skyrim, None, None).is_none());
    }

    /// A body with extra logic alongside the SetStage is NOT treated as
    /// unconditional — `single_set_stage` requires the body be exactly the
    /// one call, so a script that also does something we don't model
    /// declines rather than dropping that behavior.
    /// The guarded shape holds the same exactly-one-statement invariant
    /// as shape 3: a guarded `If guard / SetStage / EndIf` followed by a
    /// sibling `Self.Disable()` carries logic beyond the advance, so it
    /// must DECLINE rather than emit the advance and silently drop the
    /// sibling. Pins SCR-D5-01.
    #[test]
    fn declines_guarded_with_extra_statements() {
        let src = "ScriptName NoisyGate extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If MyQuest.GetStageDone(10) == 1\n\
                   MyQuest.SetStage(20)\n\
                   EndIf\n\
                   Self.Disable()\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("NoisyGate", 0x0000_8888);
        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "a sibling statement beside the guarded If must decline, not silently drop",
        );
    }

    #[test]
    fn declines_unconditional_with_extra_statements() {
        let src = "ScriptName NoisyActi extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   MyQuest.SetStage(30)\n\
                   Self.Disable()\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("NoisyActi", 0x0000_4444);
        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "extra unmodeled statements must decline, not silently drop",
        );
    }

    /// SCR-D5-NEW-01: the sibling lives *inside* the guarded `If`, AFTER the
    /// advance. #1719 only closed the handler-body level; the guarded `If`
    /// body must hold the same exactly-one-statement invariant, so a trailing
    /// `Self.Disable()` must decline rather than emit and drop it.
    #[test]
    fn declines_guarded_inner_sibling_after() {
        let src = "ScriptName InnerAfter extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If MyQuest.GetStageDone(10) == 1\n\
                   MyQuest.SetStage(20)\n\
                   Self.Disable()\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("InnerAfter", 0x0000_8881);
        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "a sibling inside the guarded If (after the advance) must decline",
        );
    }

    /// SCR-D5-NEW-01, worse half: the sibling is *before* the advance. The
    /// old `find_set_stage` scanned the whole inner body and would have
    /// found the SetStage regardless, dropping the leading statement.
    #[test]
    fn declines_guarded_inner_sibling_before() {
        let src = "ScriptName InnerBefore extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If MyQuest.GetStageDone(10) == 1\n\
                   Self.Disable()\n\
                   MyQuest.SetStage(20)\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("InnerBefore", 0x0000_8882);
        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "a sibling inside the guarded If (before the advance) must decline",
        );
    }

    /// SCR-D5-NEW-01: the leak survives one nesting level deeper through a
    /// peeled outer player gate — `If player / If guard / SetStage / sibling`.
    #[test]
    fn declines_player_gated_inner_sibling() {
        let src = "ScriptName PlayerInner extends ObjectReference\n\
                   Quest Property MyQuest Auto\n\
                   Event OnActivate(ObjectReference akActionRef)\n\
                   If akActionRef == Game.GetPlayer()\n\
                   If MyQuest.GetStageDone(10) == 1\n\
                   MyQuest.SetStage(20)\n\
                   Self.Disable()\n\
                   EndIf\n\
                   EndIf\n\
                   EndEvent\n";
        let (script, _) = parse_script(src).expect("parses");
        let source = ScriptSource::PapyrusSource(&script);
        let instance = quest_property_instance("PlayerInner", 0x0000_8883);
        assert!(
            translate_script(&source, GameKind::Skyrim, Some(&instance), None).is_none(),
            "a sibling inside a player-gated guarded If must decline",
        );
    }
}
