//! Fallout 3's schematic workbench, read out of its compiled script (crafting-support PRD Phase 2,
//! #7657; design `docs/engine/crafting.md` §6; flow `docs/engine/crafting-corpus.md` §4).
//!
//! Fallout 3 has no recipe record: `SchematicsWorkbenchScript`'s `GameMode` block reads
//! `GetButtonPressed` and holds one branch per weapon. This reads each branch's **mutation** (what it
//! gates on, what it removes, what it adds) so the crafting transaction can own it
//! (CRFT-DATA-007). The reader runs nothing; the VM stays the authority for the rest of the
//! script, and [`takeover`] is where it hands the mutation over.
//!
//! **Decline on anything unmodeled.** A branch is recognized only when every statement of it is one
//! this module accounts for. A declined branch keeps its ObScript route.

use byroredux_plugin::esm::records::{ScriptRecord, ScriptRef};

#[cfg(any(test, feature = "test-support"))]
pub mod fixture;
pub mod takeover;

use crate::obscript::{opcode, statement_frame};
use crate::PLAYER_REFERENCE;
use crate::obscript_vm::{ObScriptProgram, BLOCK_GAME_MODE, MAX_OBSCRIPT_VM_NESTING};

const GET_ACTOR_VALUE: u16 = 0x100e;
const PLAY_SOUND: u16 = 0x1026;
const GET_ITEM_COUNT: u16 = 0x102f;
const REMOVE_ITEM: u16 = 0x1052;
const SHOW_MESSAGE: u16 = 0x1059;
const GET_BUTTON_PRESSED: u16 = 0x101f;
const MOD_PC_MISC_STAT: u16 = 0x1137;
const ADD_ACHIEVEMENT: u16 = 0x114a;
const GET_HAS_NOTE: u16 = 0x117e;
const ADD_ITEM_HEALTH_PERCENT: u16 = 0x11bc;
/// The Repair actor value's ObScript code.
const REPAIR: f32 = 39.0;

/// One weapon the workbench makes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Schematic {
    /// The button of the workbench's box that selects it; with the script, the branch's identity.
    pub button: i32,
    /// Holding any one of these notes unlocks the branch.
    pub notes: Vec<u32>,
    /// What it takes, and how many: each is both checked for and removed.
    pub ingredients: Vec<(u32, u32)>,
    pub output: u32,
    pub result: SchematicResult,
    /// Where the commit arm's body starts in the compiled stream.
    pub commit: usize,
    /// The statements that remove or add items: the ones the transaction performs instead.
    pub mutations: Vec<usize>,
}

/// How many are made, and in what condition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchematicResult {
    /// Full condition; the first of these notes the player holds sets the count (mines, grenades).
    CountByNote(Vec<(u32, u32)>),
    /// One, at `Repair / 100` times the global `bonus`.
    Repaired { bonus: u32 },
}

/// A dispatcher branch by its button: the schematic, or why it is left to the script.
pub type Branch = (i32, Result<Schematic, &'static str>);

/// The branches of `script`'s workbench dispatcher, or `None` when its `GameMode` block is not one.
pub fn recognize(script: &ScriptRecord) -> Option<Vec<Branch>> {
    let blocks = ObScriptProgram::new(script).blocks()?;
    let [block] = blocks.iter().filter(|block| block.block_type == BLOCK_GAME_MODE).collect::<Vec<_>>()[..] else {
        return None;
    };
    let body = Reader { script }.body(block.body_offset())?;

    // `set button to GetButtonPressed` `if button > 0` `set condition to Repair / 100` `if button == n` ...
    let [Node::Set { variable: button, value }, Node::If(outer)] = &body[..] else {
        return None;
    };
    if !matches!(value, Expr::Call { cmd: GET_BUTTON_PRESSED, .. }) {
        return None;
    }
    let [Arm { condition: Some(pressed), body: pressed_body, .. }] = &outer[..] else {
        return None;
    };
    if *pressed != op(">", Expr::Var(*button), Expr::Num(0.0)) {
        return None;
    }
    let [Node::Set { variable: condition, value: base }, Node::If(dispatch)] = &pressed_body[..] else {
        return None;
    };
    let repair = Expr::Call { caller: Some(PLAYER_REFERENCE), cmd: GET_ACTOR_VALUE, args: vec![Arg::Num(REPAIR)] };
    if *base != op("/", repair, Expr::Num(100.0)) {
        return None;
    }
    dispatch
        .iter()
        .map(|arm| {
            let Some(Expr::Op("==", left, right)) = &arm.condition else {
                return None;
            };
            let (Expr::Var(variable), Expr::Num(number)) = (&**left, &**right) else {
                return None;
            };
            let number = *number as i32;
            (variable == button).then(|| (number, branch(number, &arm.body, *condition)))
        })
        .collect()
}

/// One branch: `if <no note> { message } else { if <components> { commit } else { messages } }`.
fn branch(button: i32, body: &[Node], condition: Variable) -> Result<Schematic, &'static str> {
    let [Node::If(gate)] = body else {
        return Err("the branch is not one note gate");
    };
    let [Arm { condition: Some(locked), body: refusal, .. }, Arm { condition: None, body: unlocked, .. }] = &gate[..] else {
        return Err("the note gate is not if / else");
    };
    let notes = conjuncts(locked)
        .into_iter()
        .map(|term| match term {
            Expr::Op("==", call, zero) if **zero == Expr::Num(0.0) => has_note(call),
            _ => None,
        })
        .collect::<Option<Vec<u32>>>()
        .ok_or("the gate is not a note test")?;
    if !only_messages(refusal) {
        return Err("the locked arm does more than report");
    }
    let [Node::If(stock)] = &unlocked[..] else {
        return Err("the unlocked arm is not one component check");
    };
    let [Arm { condition: Some(enough), body: commit, at: commit_at }, Arm { condition: None, body: short, .. }] = &stock[..] else {
        return Err("the component check is not if / else");
    };
    let required = conjuncts(enough)
        .into_iter()
        .map(requirement)
        .collect::<Option<Vec<_>>>()
        .ok_or("the component check is not item counts")?;
    if !only_messages(short) {
        return Err("the short arm does more than report");
    }

    let mut removed = Vec::new();
    let mut mutations = Vec::new();
    let mut output = None;
    // `set condition to condition * bonus`, seen before the add that reads it.
    let mut bonus = None;
    for node in commit {
        match node {
            Node::Call { caller: Some(PLAYER_REFERENCE), cmd: REMOVE_ITEM, args, at } => match args[..] {
                [Arg::Form(item), Arg::Num(count), ..] => {
                    removed.push((item, count as u32));
                    mutations.push(*at);
                }
                _ => return Err("a removal without a literal item and count"),
            },
            Node::Call { caller: Some(PLAYER_REFERENCE), cmd: ADD_ITEM_HEALTH_PERCENT, args, at } => {
                mutations.push(*at);
                let [Arg::Form(item), Arg::Num(count), Arg::Var(variable)] = args[..] else {
                    return Err("an add that is not one item at the computed condition");
                };
                let bonus = bonus.filter(|_| variable == condition && count == 1.0).ok_or("an add that is not the computed condition")?;
                if output.replace((item, SchematicResult::Repaired { bonus })).is_some() {
                    return Err("two adds");
                }
            }
            Node::Set { variable, value } if *variable == condition => match value {
                Expr::Op("*", left, right) if **left == Expr::Var(condition) => match **right {
                    Expr::Global(global) => bonus = Some(global),
                    _ => return Err("a condition factor that is not a global"),
                },
                _ => return Err("an unmodeled condition formula"),
            },
            // `if condition > 100 { set condition to 100 }`: the transaction clamps (design §6).
            Node::If(arms) if is_clamp(arms, condition) => {}
            Node::If(arms) if adds_by_note(arms).is_some() => {
                let (item, counts) = adds_by_note(arms).ok_or("an unmodeled add chain")?;
                mutations.extend(arms.iter().flat_map(|arm| &arm.body).filter_map(|node| match node {
                    Node::Call { at, .. } => Some(*at),
                    _ => None,
                }));
                if counts.iter().any(|(note, _)| !notes.contains(note)) {
                    return Err("the add chain names a note the gate does not");
                }
                if output.replace((item, SchematicResult::CountByNote(counts))).is_some() {
                    return Err("two adds");
                }
            }
            Node::If(arms) if only_bookkeeping(arms) => {}
            Node::Call { caller: None, cmd: SHOW_MESSAGE | PLAY_SOUND | MOD_PC_MISC_STAT, .. } => {}
            Node::Set { variable: Variable::Global(_), .. } => {}
            _ => return Err("an unmodeled statement in the commit"),
        }
    }
    let (output, result) = output.ok_or("the commit adds nothing")?;
    // What is checked for is what is spent, no more and no less.
    let mut required = required;
    let mut spent = removed.clone();
    required.sort_unstable();
    spent.sort_unstable();
    if required != spent || spent.is_empty() {
        return Err("the removals do not match the component check");
    }
    Ok(Schematic { button, notes, ingredients: removed, output, result, commit: *commit_at, mutations })
}

fn has_note(expr: &Expr) -> Option<u32> {
    match expr {
        Expr::Call { caller: None | Some(PLAYER_REFERENCE), cmd: GET_HAS_NOTE, args } => match args[..] {
            [Arg::Form(note)] => Some(note),
            _ => None,
        },
        _ => None,
    }
}

/// `player.GetItemCount item > 0` or `>= n`, as the item and the least count that passes.
fn requirement(expr: &Expr) -> Option<(u32, u32)> {
    let Expr::Op(comparison, call, bound) = expr else {
        return None;
    };
    let (Expr::Call { caller: Some(PLAYER_REFERENCE), cmd: GET_ITEM_COUNT, args }, Expr::Num(bound)) = (&**call, &**bound) else {
        return None;
    };
    let [Arg::Form(item)] = args[..] else {
        return None;
    };
    match (*comparison, *bound as u32) {
        (">", 0) => Some((item, 1)),
        (">=", least) if least > 0 => Some((item, least)),
        _ => None,
    }
}

fn is_clamp(arms: &[Arm], condition: Variable) -> bool {
    let [Arm { condition: Some(test), body, .. }] = arms else {
        return false;
    };
    *test == op(">", Expr::Var(condition), Expr::Num(100.0))
        && matches!(&body[..], [Node::Set { variable, value: Expr::Num(v) }] if *variable == condition && *v == 100.0)
}

/// `if player.GetHasNote a { player.AddItemHealthPercent w 1 100 } elseif ...`: one item, a count by note.
fn adds_by_note(arms: &[Arm]) -> Option<(u32, Vec<(u32, u32)>)> {
    let mut item = None;
    let counts = arms
        .iter()
        .map(|arm| {
            let note = has_note(arm.condition.as_ref()?)?;
            let [Node::Call { caller: Some(PLAYER_REFERENCE), cmd: ADD_ITEM_HEALTH_PERCENT, args, .. }] = &arm.body[..] else {
                return None;
            };
            let [Arg::Form(added), Arg::Num(count), Arg::Num(percent)] = args[..] else {
                return None;
            };
            (percent == 100.0 && *item.get_or_insert(added) == added).then_some((note, count as u32))
        })
        .collect::<Option<Vec<_>>>()?;
    Some((item?, counts))
}

fn only_messages(body: &[Node]) -> bool {
    body.iter().all(|node| {
        matches!(
            node,
            Node::Call { caller: None, cmd: SHOW_MESSAGE, .. } | Node::Set { variable: Variable::Local(_), value: Expr::Call { cmd: GET_ITEM_COUNT, .. } }
        )
    })
}

/// The achievement bookkeeping: global writes and `AddAchievement`, at any depth of `if`.
fn only_bookkeeping(arms: &[Arm]) -> bool {
    arms.iter().flat_map(|arm| &arm.body).all(|node| match node {
        Node::Set { variable: Variable::Global(_), .. } => true,
        Node::Call { cmd: ADD_ACHIEVEMENT, .. } => true,
        Node::If(inner) => only_bookkeeping(inner),
        _ => false,
    })
}

fn conjuncts(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::Op("&&", left, right) => {
            let mut terms = conjuncts(left);
            terms.extend(conjuncts(right));
            terms
        }
        other => vec![other],
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variable {
    Local(u16),
    Global(u32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Arg {
    Form(u32),
    Num(f32),
    Var(Variable),
}

#[derive(Debug, Clone, PartialEq)]
enum Expr {
    Num(f32),
    Var(Variable),
    Global(u32),
    Call { caller: Option<u32>, cmd: u16, args: Vec<Arg> },
    Op(&'static str, Box<Expr>, Box<Expr>),
}

fn op(name: &'static str, left: Expr, right: Expr) -> Expr {
    Expr::Op(name, Box::new(left), Box::new(right))
}

#[derive(Debug)]
enum Node {
    Set { variable: Variable, value: Expr },
    /// `at` is the statement's offset, the caller escape included.
    Call { caller: Option<u32>, cmd: u16, args: Vec<Arg>, at: usize },
    If(Vec<Arm>),
}

#[derive(Debug)]
struct Arm {
    /// `None` for `else`.
    condition: Option<Expr>,
    body: Vec<Node>,
    /// Where the body starts.
    at: usize,
}

/// An `if` still being read.
struct OpenIf {
    /// The statement list it was found in.
    outer: Vec<Node>,
    arms: Vec<Arm>,
    /// The current arm's condition and body offset.
    condition: Option<Expr>,
    at: usize,
}

/// The compiled stream as a tree. Every method answers `None` on a shape it does not read.
struct Reader<'a> {
    script: &'a ScriptRecord,
}

impl Reader<'_> {
    fn word(&self, bytes: &[u8], at: usize) -> Option<u16> {
        byroredux_core::bytes::le_u16_at(bytes, at)
    }

    /// The object a 1-based `SCRO` slot names.
    fn form(&self, slot: u16) -> Option<u32> {
        match self.script.refs.get(usize::from(slot).checked_sub(1)?)? {
            ScriptRef::Object(form) => Some(*form),
            ScriptRef::Variable(_) => None,
        }
    }

    /// The statements from `offset` to the block's `End`.
    fn body(&self, mut offset: usize) -> Option<Vec<Node>> {
        let mut open: Vec<OpenIf> = Vec::new();
        let mut nodes = Vec::new();
        let bytes = &self.script.compiled;
        loop {
            let frame = statement_frame(bytes, offset).ok()?;
            let payload = bytes.get(frame.payload.clone())?;
            // A reference function: `[1c][caller slot]` ahead of the command.
            let escaped = frame.command_offset != offset;
            match frame.opcode {
                opcode::END => return open.is_empty().then_some(nodes),
                opcode::IF => {
                    // The tree is dropped and walked recursively, so it nests no deeper than the VM
                    // lets a script (#7823).
                    if open.len() >= MAX_OBSCRIPT_VM_NESTING {
                        return None;
                    }
                    let condition = self.condition(payload)?;
                    open.push(OpenIf { outer: std::mem::take(&mut nodes), arms: Vec::new(), condition: Some(condition), at: frame.next });
                }
                opcode::ELSE_IF | opcode::ELSE => {
                    let next = if frame.opcode == opcode::ELSE { None } else { Some(self.condition(payload)?) };
                    let current = open.last_mut()?;
                    current.arms.push(Arm { condition: current.condition.take(), body: std::mem::take(&mut nodes), at: current.at });
                    current.condition = next;
                    current.at = frame.next;
                }
                opcode::END_IF => {
                    let OpenIf { outer, mut arms, condition, at } = open.pop()?;
                    arms.push(Arm { condition, body: std::mem::replace(&mut nodes, outer), at });
                    nodes.push(Node::If(arms));
                }
                opcode::SET_TO => {
                    let tag = *payload.first()?;
                    let slot = self.word(payload, 1)?;
                    let variable = match tag {
                        b's' | b'f' => Variable::Local(slot),
                        b'G' => Variable::Global(self.form(slot)?),
                        _ => return None,
                    };
                    let length = usize::from(self.word(payload, 3)?);
                    let value = self.expr(payload.get(5..5 + length)?)?;
                    nodes.push(Node::Set { variable, value });
                }
                opcode::BEGIN | opcode::RETURN => return None,
                cmd => {
                    let caller = if escaped { Some(self.form(self.word(bytes, offset + 2)?)?) } else { None };
                    // Only the commands whose arguments are read are decoded.
                    let args = match cmd {
                        REMOVE_ITEM | ADD_ITEM_HEALTH_PERCENT => self.args(payload)?,
                        _ => Vec::new(),
                    };
                    nodes.push(Node::Call { caller, cmd, args, at: offset });
                }
            }
            offset = frame.next;
        }
    }

    /// An `if` / `elseif` payload: `[u16 jump][u16 length][expression]`.
    fn condition(&self, payload: &[u8]) -> Option<Expr> {
        let length = usize::from(self.word(payload, 2)?);
        self.expr(payload.get(4..4 + length)?)
    }

    /// `[u16 count]` then each argument, tagged or a bare `u16`.
    fn args(&self, bytes: &[u8]) -> Option<Vec<Arg>> {
        if bytes.is_empty() {
            return Some(Vec::new());
        }
        let count = self.word(bytes, 0)?;
        let mut at = 2;
        (0..count)
            .map(|_| {
                let (arg, width) = match *bytes.get(at)? {
                    b'r' => (Arg::Form(self.form(self.word(bytes, at + 1)?)?), 3),
                    b's' | b'f' => (Arg::Var(Variable::Local(self.word(bytes, at + 1)?)), 3),
                    b'G' => (Arg::Var(Variable::Global(self.form(self.word(bytes, at + 1)?)?)), 3),
                    b'n' => (Arg::Num(i32::from_le_bytes(bytes.get(at + 1..at + 5)?.try_into().ok()?) as f32), 5),
                    b'z' => (Arg::Num(f64::from_le_bytes(bytes.get(at + 1..at + 9)?.try_into().ok()?) as f32), 9),
                    _ => (Arg::Num(f32::from(self.word(bytes, at)?)), 2),
                };
                at += width;
                Some(arg)
            })
            .collect()
    }

    /// A reverse-polish expression: space-prefixed escapes between ASCII numbers and operators.
    /// An operand chain deeper than [`MAX_OBSCRIPT_VM_NESTING`] is declined: [`Expr`] is dropped,
    /// compared and walked recursively (#7823).
    fn expr(&self, bytes: &[u8]) -> Option<Expr> {
        // Each operand with the depth of the tree under it.
        let mut stack: Vec<(Expr, usize)> = Vec::new();
        let mut at = 0;
        while at < bytes.len() {
            if bytes[at] == b' ' {
                at += 1;
                continue;
            }
            // An escape is the byte after a space.
            let escaped = at > 0 && bytes[at - 1] == b' ';
            match bytes[at] {
                b'r' | b'X' if escaped => {
                    let (caller, x) = match bytes[at] {
                        b'r' => (Some(self.form(self.word(bytes, at + 1)?)?), at + 3),
                        _ => (None, at),
                    };
                    if *bytes.get(x)? != b'X' {
                        return None;
                    }
                    let cmd = self.word(bytes, x + 1)?;
                    let length = usize::from(self.word(bytes, x + 3)?);
                    let args = self.args(bytes.get(x + 5..x + 5 + length)?)?;
                    stack.push((Expr::Call { caller, cmd, args }, 0));
                    at = x + 5 + length;
                }
                b's' | b'f' if escaped => {
                    stack.push((Expr::Var(Variable::Local(self.word(bytes, at + 1)?)), 0));
                    at += 3;
                }
                b'G' if escaped => {
                    stack.push((Expr::Global(self.form(self.word(bytes, at + 1)?)?), 0));
                    at += 3;
                }
                b'n' if escaped => {
                    stack.push((Expr::Num(i32::from_le_bytes(bytes.get(at + 1..at + 5)?.try_into().ok()?) as f32), 0));
                    at += 5;
                }
                _ => {
                    let end = bytes[at..].iter().position(|&b| b == b' ').map_or(bytes.len(), |n| at + n);
                    let token = std::str::from_utf8(&bytes[at..end]).ok()?;
                    if let Ok(number) = token.parse::<f32>() {
                        stack.push((Expr::Num(number), 0));
                    } else {
                        let name = ["==", "!=", ">=", "<=", ">", "<", "&&", "||", "+", "-", "*", "/"].into_iter().find(|&name| name == token)?;
                        let (right, right_depth) = stack.pop()?;
                        let (left, left_depth) = stack.pop()?;
                        let depth = left_depth.max(right_depth) + 1;
                        if depth > MAX_OBSCRIPT_VM_NESTING {
                            return None;
                        }
                        stack.push((op(name, left, right), depth));
                    }
                    at = end;
                }
            }
        }
        match stack.len() {
            1 => stack.pop().map(|(expr, _)| expr),
            _ => None,
        }
    }
}

#[cfg(test)]
mod tests;
