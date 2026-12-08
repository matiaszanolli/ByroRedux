//! Per-function decompilation state: the symbol table, the jump tables and
//! the store of not-yet-consumed temporaries. The instruction handlers live
//! in `ops.rs` and the control-flow recovery in `flow.rs`.

use std::cell::Cell;
use std::collections::HashMap;

use byroredux_papyrus::ast::{Expr, Identifier, Stmt, Variable};
use byroredux_papyrus::span::{Span, Spanned};

use super::DecompileError;
use super::types::parse_type;
use crate::{Function, Instruction, Object, OpCode, Value};

/// Deepest expression tree the decompiler will build.
pub(super) const MAX_EXPR_DEPTH: usize = 256;
/// Deepest statement nesting (`if` / `while` / condition regions).
pub(super) const MAX_BLOCK_DEPTH: usize = 128;
/// Work units (one per instruction visit) allowed per instruction of input.
const BUDGET_PER_INSTRUCTION: usize = 64;
pub(super) const NONE_IP: usize = usize::MAX;

pub(super) type Res<T> = Result<T, DecompileError>;
pub(super) type Stmts = Vec<Spanned<Stmt>>;

pub(super) fn sp<T>(node: T) -> Spanned<T> {
    Spanned::new(node, Span::new(0, 0))
}

/// An expression under construction and its nesting depth.
pub(super) struct Ex {
    pub e: Spanned<Expr>,
    pub d: usize,
}

/// Bytes of stored strings the whole tree may repeat.
///
/// The reader bounds what one parse copies out of the string table, but the
/// decompiler can copy a model string again for every instruction or property
/// that merely refers to it: a 60 000-byte type name and 4 000 casts grew an
/// 88 KB file into 230 MB, linearly (#7814). Sized like the call-site scan's
/// budget, from the file's string table.
pub(super) struct CopyBudget {
    remaining: Cell<usize>,
    total: usize,
}

impl CopyBudget {
    pub fn new(total: usize) -> Self {
        CopyBudget {
            remaining: Cell::new(total),
            total,
        }
    }

    pub fn charge(&self, bytes: usize) -> Res<()> {
        let left = self.remaining.get().checked_sub(bytes);
        self.remaining.set(left.ok_or(DecompileError::StringBudgetExceeded { budget: self.total })?);
        Ok(())
    }
}

pub(super) struct Sym<'a> {
    /// Declared type name, as written.
    pub raw: &'a str,
    pub temp: bool,
}

/// What every function of one script shares.
pub(super) struct ScriptCx<'a> {
    pub copies: CopyBudget,
    /// The script's variables by lower-cased name. Built once: functions and
    /// variables are independent counts, so a copy per function cost their
    /// product (#7845).
    variables: HashMap<String, Sym<'a>>,
}

impl<'a> ScriptCx<'a> {
    pub fn new(object: &'a Object, copy_budget: usize) -> Self {
        let variables = object
            .variables
            .iter()
            .map(|v| {
                let sym = Sym {
                    raw: &v.type_name,
                    temp: false,
                };
                (v.name.to_ascii_lowercase(), sym)
            })
            .collect();
        ScriptCx {
            copies: CopyBudget::new(copy_budget),
            variables,
        }
    }
}

pub(super) struct Slot {
    pub name: String,
    pub ex: Ex,
}

pub(super) struct FnCx<'a> {
    pub fname: &'a str,
    pub ins: &'a [Instruction],
    pub n: usize,
    /// Absolute target of each jump instruction (`NONE_IP` elsewhere).
    pub targets: Vec<usize>,
    /// For a loop header, the index of the (last) jump back to it.
    pub back_edge: Vec<usize>,
    /// How many jumps target each instruction index (`0..=n`).
    pub incoming: Vec<u32>,
    /// For each temporary, the instructions that mention it, ascending, and
    /// whether each one reads it.
    mentions: HashMap<String, Vec<(u32, bool)>>,
    /// `impure[i]` counts the instructions before `i` that cannot belong to
    /// a pure expression region.
    pub impure: Vec<u32>,
    /// This function's own names (parameters, locals, `self`), which shadow
    /// the script's variables.
    own_syms: HashMap<String, Sym<'a>>,
    pub script: &'a ScriptCx<'a>,
    pub void_return: bool,
    /// Non-temporary variables currently acting as the merge variable of a
    /// `&&` / `||` (the compiler may write the result straight into them).
    pub forced: std::collections::HashSet<String>,
    /// End (exclusive) of the instructions being decompiled together: a
    /// block, a loop's condition or a merge region. A value merge can only
    /// open when it also closes before this.
    pub limit: usize,
    slots: Vec<Option<Slot>>,
    /// Every slot before this index is empty (keeps `flush_through` linear).
    low: usize,
    live: HashMap<String, usize>,
    budget: usize,
    depth: usize,
}

fn is_temp_name(name: &str) -> bool {
    name.starts_with("::") && !name.to_ascii_lowercase().starts_with("::mangled_")
}

/// Index of the operand an instruction writes its result to, if any.
pub(super) fn dest_index(op: OpCode) -> Option<usize> {
    use OpCode::*;
    match op {
        IAdd | FAdd | ISub | FSub | IMul | FMul | IDiv | FDiv | IMod | Not | INeg | FNeg
        | Assign | Cast | CmpEq | CmpLt | CmpLte | CmpGt | CmpGte | StrCat | ArrayCreate
        | ArrayLength | ArrayGetElement | Is | StructCreate | StructGet => Some(0),
        CallMethod | CallStatic | PropGet => Some(2),
        CallParent => Some(1),
        ArrayFindElement
        | ArrayRFindElement
        | ArrayFindStruct
        | ArrayRFindStruct
        | ArrayGetAllMatchingStructs => Some(1),
        _ => None,
    }
}

impl<'a> FnCx<'a> {
    pub fn new(object: &'a Object, f: &'a Function, script: &'a ScriptCx<'a>) -> Res<Self> {
        let n = f.instructions.len();
        let mut syms: HashMap<String, Sym<'a>> = HashMap::new();
        for p in &f.params {
            syms.insert(
                p.name.to_ascii_lowercase(),
                Sym {
                    raw: &p.type_name,
                    temp: false,
                },
            );
        }
        for l in &f.locals {
            syms.insert(
                l.name.to_ascii_lowercase(),
                Sym {
                    raw: &l.type_name,
                    temp: is_temp_name(&l.name),
                },
            );
        }
        syms.insert(
            "self".to_string(),
            Sym {
                raw: &object.name,
                temp: false,
            },
        );

        let mut cx = FnCx {
            fname: &f.name,
            ins: &f.instructions,
            n,
            targets: vec![NONE_IP; n],
            back_edge: vec![NONE_IP; n],
            impure: vec![0; n + 1],
            mentions: HashMap::new(),
            incoming: vec![0; n + 1],
            own_syms: syms,
            script,
            void_return: super::types::is_void(&f.return_type_name),
            forced: std::collections::HashSet::new(),
            limit: n,
            slots: Vec::new(),
            low: 0,
            live: HashMap::new(),
            budget: n
                .saturating_mul(BUDGET_PER_INSTRUCTION)
                .saturating_add(4096),
            depth: 0,
        };
        cx.index_jumps()?;
        cx.index_purity();
        cx.index_mentions();
        Ok(cx)
    }

    /// Validate every jump and fill `targets` / `back_edge`.
    fn index_jumps(&mut self) -> Res<()> {
        let ins = self.ins;
        for (ip, i) in ins.iter().enumerate() {
            let off_at = match i.op {
                OpCode::Jmp => 0,
                OpCode::JmpT | OpCode::JmpF => 1,
                _ => continue,
            };
            if off_at == 1 {
                match i.args.first() {
                    Some(Value::Identifier(_)) | Some(Value::Bool(_)) | Some(Value::Integer(_)) => {
                    }
                    _ => return Err(DecompileError::BadJumpCondition { ip }),
                }
            }
            let Some(Value::Integer(off)) = i.args.get(off_at) else {
                return Err(DecompileError::BadJumpOffset { ip });
            };
            let target = ip as i64 + i64::from(*off);
            if target < 0 || target > self.n as i64 {
                return Err(DecompileError::JumpOutOfRange {
                    ip,
                    target,
                    max: self.n,
                });
            }
            let target = target as usize;
            self.targets[ip] = target;
            self.incoming[target] += 1;
            if i.op == OpCode::Jmp && target <= ip {
                let slot = &mut self.back_edge[target];
                if *slot == NONE_IP || *slot < ip {
                    *slot = ip;
                }
            }
        }
        Ok(())
    }

    fn index_purity(&mut self) {
        let ins = self.ins;
        for (ip, i) in ins.iter().enumerate() {
            let pure = match i.op {
                OpCode::JmpT | OpCode::JmpF => true,
                OpCode::Jmp | OpCode::Return => false,
                op => match dest_index(op).and_then(|d| i.args.get(d)) {
                    Some(Value::Identifier(name)) => {
                        let lc = name.to_ascii_lowercase();
                        lc != "::nonevar" && self.temp_named(&lc)
                    }
                    _ => op == OpCode::Nop,
                },
            };
            self.impure[ip + 1] = self.impure[ip] + u32::from(!pure);
        }
    }

    fn index_mentions(&mut self) {
        let ins = self.ins;
        for (ip, i) in ins.iter().enumerate() {
            let dest = dest_index(i.op);
            for (k, v) in i.args.iter().chain(&i.var_args).enumerate() {
                let Value::Identifier(name) = v else { continue };
                if !name.starts_with("::") {
                    continue;
                }
                let lc = name.to_ascii_lowercase();
                if !self.temp_named(&lc) {
                    continue;
                }
                // Only a fixed operand can be the destination.
                let read = k >= i.args.len() || Some(k) != dest;
                let list = self.mentions.entry(lc).or_default();
                match list.last_mut() {
                    Some((at, reads)) if *at == ip as u32 => *reads |= read,
                    _ => list.push((ip as u32, read)),
                }
            }
        }
    }

    /// Whether the first instruction at or after `from` that mentions
    /// temporary `lc` reads it; `false` when none mentions it. Answered from
    /// the index: many merges can point at one long call (#7845).
    pub fn read_next(&self, lc: &str, from: usize) -> bool {
        let Some(list) = self.mentions.get(lc) else {
            return false;
        };
        let at = list.partition_point(|&(p, _)| (p as usize) < from);
        list.get(at).is_some_and(|&(_, reads)| reads)
    }

    /// The declaration `lc` (lower case) refers to inside this function.
    pub fn sym(&self, lc: &str) -> Option<&Sym<'a>> {
        self.own_syms.get(lc).or_else(|| self.script.variables.get(lc))
    }

    pub fn tick(&mut self) -> Res<()> {
        if self.budget == 0 {
            return Err(self.flow_failed());
        }
        self.budget -= 1;
        Ok(())
    }

    pub fn flow_failed(&self) -> DecompileError {
        DecompileError::ControlFlowFailed {
            function: self.fname.to_string(),
        }
    }

    pub fn rebuild_failed(&self, ip: usize) -> DecompileError {
        DecompileError::ExpressionRebuildFailed {
            function: self.fname.to_string(),
            ip,
        }
    }

    pub fn enter(&mut self, pass: &'static str) -> Res<()> {
        if self.depth >= MAX_BLOCK_DEPTH {
            return Err(DecompileError::RecursionLimit {
                pass,
                function: self.fname.to_string(),
                limit: MAX_BLOCK_DEPTH,
            });
        }
        self.depth += 1;
        Ok(())
    }

    pub fn leave(&mut self) {
        self.depth -= 1;
    }

    /// Whether `lc` (lower case) names a compiler temporary: a declared
    /// local with a temporary's name, or an undeclared `::temp<N>` /
    /// `::nonevar` (other undeclared `::` names are inherited variables).
    fn temp_named(&self, lc: &str) -> bool {
        match self.sym(lc) {
            Some(s) => s.temp,
            None => lc == "::nonevar" || lc.starts_with("::temp"),
        }
    }

    pub fn is_temp(&self, lc: &str) -> bool {
        self.temp_named(lc) || self.forced.contains(lc)
    }

    // ── pending temporaries ─────────────────────────────────────

    pub fn has_pending(&self, lc: &str) -> bool {
        self.live.contains_key(lc)
    }

    pub fn take_pending(&mut self, lc: &str) -> Option<Ex> {
        let idx = self.live.remove(lc)?;
        self.slots[idx].take().map(|s| s.ex)
    }

    pub fn set_pending(&mut self, lc: String, ex: Ex) {
        self.slots.push(Some(Slot {
            name: lc.clone(),
            ex,
        }));
        self.live.insert(lc, self.slots.len() - 1);
    }

    /// A temporary is being overwritten: if its value was never read, emit
    /// it, and everything defined before it, as expression statements.
    pub fn flush_through(&mut self, lc: &str, out: &mut Stmts) {
        let Some(&idx) = self.live.get(lc) else {
            return;
        };
        for slot in self.slots[self.low..=idx].iter_mut() {
            if let Some(s) = slot.take() {
                self.live.remove(&s.name);
                out.push(sp(Stmt::ExprStmt(s.ex.e)));
            }
        }
        self.low = idx + 1;
    }

    /// Emit every temporary nobody consumed as an expression statement.
    pub fn flush(&mut self, out: &mut Stmts) {
        self.low = 0;
        if self.live.is_empty() {
            self.slots.clear();
            return;
        }
        for s in self.slots.drain(..).flatten() {
            out.push(sp(Stmt::ExprStmt(s.ex.e)));
            let _ = s.name;
        }
        self.live.clear();
    }

    // ── declarations ────────────────────────────────────────────

    /// `VarDecl`s for the user locals, in declaration order.
    pub fn var_decls(f: &Function) -> Vec<Spanned<Stmt>> {
        f.locals
            .iter()
            .filter(|l| !is_temp_name(&l.name))
            .map(|l| {
                sp(Stmt::VarDecl(Variable {
                    ty: sp(parse_type(&l.type_name)),
                    name: sp(Identifier::new(l.name.clone())),
                    initial_value: None,
                    is_conditional: false,
                    is_const: false,
                    is_hidden: false,
                }))
            })
            .collect()
    }
}
