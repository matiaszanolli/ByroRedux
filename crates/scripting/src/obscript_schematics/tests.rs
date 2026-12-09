//! The reader and the VM hooks over the [`fixture`](super::fixture) workbench. The seven vanilla
//! branches are checked against `Fallout3.esm` by `tests/schematics_real_data.rs`.

use byroredux_plugin::esm::records::ScriptRecord;

use super::fixture::*;
use super::*;
use crate::obscript_vm::{ObScriptValue, VmState};

#[test]
fn a_branch_is_read_as_its_gate_cost_and_output() {
    let script = workbench(Vec::new(), 10);
    let branches = recognize(&script).expect("a dispatcher");
    // The two removals and the add are the transaction's; the offsets name their statements.
    let (commit, mutations) = match &branches[0].1 {
        Ok(schematic) => (schematic.commit, schematic.mutations.clone()),
        Err(reason) => panic!("declined: {reason}"),
    };
    assert_eq!(mutations.len(), 3);
    assert!(mutations.iter().all(|&at| at > commit && script.compiled[at] == 0x1c), "{mutations:?}");
    assert_eq!(
        branches,
        vec![(
            2,
            Ok(Schematic {
                button: 2,
                notes: vec![NOTE],
                ingredients: vec![(SCRAP, 1), (CAPS, 10)],
                output: WEAPON,
                result: SchematicResult::Repaired { bonus: BONUS },
                commit,
                mutations,
            })
        )]
    );
}

#[test]
fn a_branch_that_does_anything_unaccounted_is_declined() {
    let declined = |script: ScriptRecord| recognize(&script).expect("a dispatcher")[0].1.clone().expect_err("declined");
    // A second, unmodeled command in the commit (`player.RewardXP`).
    assert_eq!(declined(workbench(on_player(0x1204, &[1, 0, 5, 0]), 10)), "an unmodeled statement in the commit");
    // It checks for ten caps and spends nine.
    assert_eq!(declined(workbench(Vec::new(), 9)), "the removals do not match the component check");
}

#[test]
fn a_script_without_the_dispatcher_is_not_a_workbench() {
    let mut script = workbench(Vec::new(), 10);
    script.compiled = [statement(0x1d, &[]), statement(0x10, &[0, 0, 0, 0, 0, 0]), show(), statement(0x11, &[])].concat();
    assert_eq!(recognize(&script), None);
}

/// Runs the workbench with every gate passing, recording the commands that reach the host and
/// standing in for the crafting transaction at the commit arm.
struct Bench {
    commit: usize,
    mutations: Vec<usize>,
    /// What the transaction answers.
    made: bool,
    entered: bool,
    ran: Vec<u16>,
}

impl crate::obscript_vm::ObScriptHost for Bench {
    fn call(&mut self, cmd: u16, _args: &[ObScriptValue], _caller: Option<u32>) -> Option<ObScriptValue> {
        self.ran.push(cmd);
        match cmd {
            GET_BUTTON_PRESSED => Some(ObScriptValue::Num(2.0)),
            GET_HAS_NOTE => Some(ObScriptValue::Num(1.0)),
            GET_ITEM_COUNT => Some(ObScriptValue::Num(10.0)),
            GET_ACTOR_VALUE => Some(ObScriptValue::Num(50.0)),
            _ => None,
        }
    }

    fn enters_arm(&mut self, offset: usize) -> bool {
        if offset != self.commit {
            return true;
        }
        self.entered = true;
        self.made
    }

    fn skips_statement(&mut self, offset: usize) -> bool {
        self.entered && self.mutations.contains(&offset)
    }
}

fn run_commit(made: bool) -> Vec<u16> {
    let script = workbench(Vec::new(), 10);
    let Ok(schematic) = recognize(&script).expect("a dispatcher").remove(0).1 else {
        panic!("declined");
    };
    let mut bench = Bench { commit: schematic.commit, mutations: schematic.mutations, made, entered: false, ran: Vec::new() };
    ObScriptProgram::new(&script).run_block(BLOCK_GAME_MODE, &mut VmState::default(), &mut bench);
    assert!(bench.entered, "the commit arm was reached");
    bench.ran
}

#[test]
fn a_taken_commit_runs_everything_but_its_item_statements() {
    let ran = run_commit(true);
    assert!(ran.contains(&SHOW_MESSAGE), "{ran:04x?}");
    assert!(!ran.contains(&REMOVE_ITEM) && !ran.contains(&ADD_ITEM_HEALTH_PERCENT), "{ran:04x?}");
}

#[test]
fn a_refused_commit_runs_nothing_of_the_arm() {
    let ran = run_commit(false);
    assert!(!ran.contains(&SHOW_MESSAGE), "no success is reported: {ran:04x?}");
    assert!(!ran.contains(&REMOVE_ITEM) && !ran.contains(&ADD_ITEM_HEALTH_PERCENT), "{ran:04x?}");
}

/// A `GameMode` block of `depth` nested `if 1` / `endif`.
fn nested_ifs(depth: usize) -> ScriptRecord {
    let mut script = workbench(Vec::new(), 10);
    let open = statement(0x16, &[0, 0, 2, 0, b' ', b'1']);
    script.compiled = [
        statement(0x1d, &[]),
        statement(0x10, &[0, 0, 0, 0, 0, 0]),
        open.repeat(depth),
        statement(0x19, &[]).repeat(depth),
        statement(0x11, &[]),
    ]
    .concat();
    script
}

fn read_body(script: &ScriptRecord) -> Option<Vec<Node>> {
    let blocks = ObScriptProgram::new(script).blocks()?;
    Reader { script }.body(blocks[0].body_offset())
}

/// `1 1 +` then `operands - 1` more `1 +`: a left-leaning tree `operands` operators deep.
fn operator_chain(operators: usize) -> Vec<u8> {
    [&b" 1 1 +"[..], &b" 1 +".repeat(operators - 1)].concat()
}

#[test]
fn an_if_nest_past_the_vm_bound_is_declined_not_built() {
    // The bound itself still reads (the control), one more does not, and a script nested far past
    // anything a stack survives (#7823: 200,000 aborted the process) is declined the same way.
    assert!(read_body(&nested_ifs(MAX_OBSCRIPT_VM_NESTING)).is_some());
    assert!(read_body(&nested_ifs(MAX_OBSCRIPT_VM_NESTING + 1)).is_none());
    assert!(read_body(&nested_ifs(200_000)).is_none());
}

#[test]
fn an_expression_nested_past_the_vm_bound_is_declined_not_built() {
    let script = workbench(Vec::new(), 10);
    let reader = Reader { script: &script };
    assert!(reader.expr(&operator_chain(MAX_OBSCRIPT_VM_NESTING)).is_some());
    assert!(reader.expr(&operator_chain(MAX_OBSCRIPT_VM_NESTING + 1)).is_none());
    // The longest chain a `u16` expression length can carry.
    assert!(reader.expr(&operator_chain(16_000)).is_none());
}
