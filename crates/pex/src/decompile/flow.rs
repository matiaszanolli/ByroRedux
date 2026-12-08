//! Structured control flow: `if` / `else` / `while` recovered from the
//! compiler's jump patterns, and the `&&` / `||` value merges.

use byroredux_papyrus::ast::{AssignOp, BinaryOp, Expr, Identifier, Stmt};

use super::function::{Ex, FnCx, NONE_IP, Res, Stmts, sp};
use crate::{OpCode, Value};

impl<'a> FnCx<'a> {
    /// Statements for the instructions in `lo..hi`.
    pub(super) fn block(&mut self, lo: usize, hi: usize) -> Res<Stmts> {
        self.enter("control-flow")?;
        let outer = std::mem::replace(&mut self.limit, hi);
        let mut out = Stmts::new();
        let mut ip = lo;
        while ip < hi {
            self.tick()?;
            let back = self.back_edge[ip];
            if back != NONE_IP && back < hi {
                ip = self.while_loop(ip, hi, &mut out)?;
                continue;
            }
            let all = self.ins;
            match all[ip].op {
                OpCode::Jmp => {
                    if self.targets[ip] != ip + 1 {
                        return Err(self.flow_failed());
                    }
                    ip += 1;
                }
                OpCode::JmpT | OpCode::JmpF => {
                    if let Some(next) = self.short_circuit(ip, hi, &mut out)? {
                        ip = next;
                    } else {
                        ip = self.if_stmt(ip, hi, &mut out)?;
                    }
                }
                OpCode::Return => {
                    self.return_stmt(ip, &mut out)?;
                    ip += 1;
                }
                _ => {
                    self.exec(ip, &mut out)?;
                    ip += 1;
                }
            }
        }
        self.flush(&mut out);
        self.limit = outer;
        self.leave();
        Ok(out)
    }

    fn return_stmt(&mut self, ip: usize, out: &mut Stmts) -> Res<()> {
        let all = self.ins;
        let v = all[ip]
            .args
            .first()
            .ok_or_else(|| self.rebuild_failed(ip))?;
        let ex = self.operand(ip, v)?;
        self.flush(out);
        let value = if matches!(v, Value::None) && self.void_return {
            None
        } else {
            Some(ex.e)
        };
        out.push(sp(Stmt::Return(value)));
        Ok(())
    }

    /// The condition a conditional jump tests, consumed from the pending
    /// temporaries. A jump taken on `true` skips the guarded code when the
    /// condition holds, so the guard is its negation.
    fn jump_condition(&mut self, ip: usize) -> Res<Ex> {
        let all = self.ins;
        let ins = &all[ip];
        let v = ins.args.first().ok_or_else(|| self.rebuild_failed(ip))?;
        let ex = match v {
            // A numeric condition is carried through as a name, as written.
            Value::Integer(i) => self.node(ip, Expr::Ident(Identifier::new(i.to_string())), 1)?,
            _ => self.operand(ip, v)?,
        };
        if ins.op == OpCode::JmpT {
            self.not_expr(ip, ex)
        } else {
            Ok(ex)
        }
    }

    fn if_stmt(&mut self, j: usize, hi: usize, out: &mut Stmts) -> Res<usize> {
        let cond = self.jump_condition(j)?;
        self.flush(out);
        let tgt = self.targets[j];
        if tgt <= j || tgt > hi {
            return Err(self.flow_failed());
        }
        let all = self.ins;
        let last = tgt - 1;
        let (then_hi, end) = if last > j
            && all[last].op == OpCode::Jmp
            && self.targets[last] >= tgt
            && self.targets[last] <= hi
        {
            (last, self.targets[last])
        } else {
            (tgt, tgt)
        };
        let body = self.block(j + 1, then_hi)?;
        let else_body = if end > tgt {
            Some(self.block(tgt, end)?)
        } else {
            None
        };
        out.push(sp(Stmt::If {
            condition: cond.e,
            body,
            elseif_clauses: Vec::new(),
            else_body,
        }));
        Ok(end)
    }

    fn while_loop(&mut self, h: usize, hi: usize, out: &mut Stmts) -> Res<usize> {
        let k = self.back_edge[h];
        let _ = hi;
        self.flush(out);
        let outer = std::mem::replace(&mut self.limit, k);
        let mut ip = h;
        let j = loop {
            self.tick()?;
            if ip >= k {
                return Err(self.flow_failed());
            }
            let all = self.ins;
            match all[ip].op {
                OpCode::JmpT | OpCode::JmpF => match self.short_circuit(ip, k, out)? {
                    Some(next) => ip = next,
                    None => break ip,
                },
                OpCode::Jmp | OpCode::Return => return Err(self.flow_failed()),
                _ => {
                    self.exec(ip, out)?;
                    ip += 1;
                }
            }
        };
        self.limit = outer;
        if self.targets[j] != k + 1 {
            return Err(self.flow_failed());
        }
        let cond = self.jump_condition(j)?;
        self.flush(out);
        let body = self.block(j + 1, k)?;
        out.push(sp(Stmt::While {
            condition: cond.e,
            body,
        }));
        Ok(k + 1)
    }

    /// Whether instruction `ip` writes temporary `lc`.
    fn defines(&self, ip: usize, lc: &str) -> bool {
        let all = self.ins;
        let i = &all[ip];
        super::function::dest_index(i.op)
            .and_then(|d| i.args.get(d))
            .is_some_and(|v| matches!(v, Value::Identifier(n) if n.eq_ignore_ascii_case(lc)))
    }

    /// Whether instruction `ip` reads temporary `lc`.
    fn uses(&self, ip: usize, lc: &str) -> bool {
        let all = self.ins;
        let i = &all[ip];
        let is = |v: &Value| matches!(v, Value::Identifier(n) if n.eq_ignore_ascii_case(lc));
        let skip = super::function::dest_index(i.op);
        i.args
            .iter()
            .enumerate()
            .any(|(k, v)| Some(k) != skip && is(v))
            || i.var_args.iter().any(is)
    }

    /// The jump target of `jmpt v L` / `jmpf v L` at `jp` when it opens a
    /// value merge for `lc`: forward, and the code up to `L` is a pure
    /// recomputation of `lc` that ends by writing it (`last` is the index
    /// of that final write, which may itself be an assignment).
    fn merge_target(&self, jp: usize, hi: usize, lc: &str) -> Option<usize> {
        let all = self.ins;
        let j = all.get(jp)?;
        if !matches!(j.op, OpCode::JmpT | OpCode::JmpF) {
            return None;
        }
        let Some(Value::Identifier(c)) = j.args.first() else {
            return None;
        };
        if !c.eq_ignore_ascii_case(lc) {
            return None;
        }
        let tgt = self.targets[jp];
        if tgt <= jp + 1 || tgt > hi || tgt > self.n {
            return None;
        }
        let last = self.region_end(jp, tgt) - 1;
        (self.impure[last] == self.impure[jp + 1] && self.defines(last, lc)).then_some(tgt)
    }

    /// End (exclusive) of the code a merge opened at `jp` computes before
    /// its join point `tgt`: a closing `jmp +1` is the `if` bookkeeping the
    /// compiler adds after the last write, not part of the value.
    fn region_end(&self, jp: usize, tgt: usize) -> usize {
        let last = tgt - 1;
        if last > jp + 1 && self.ins[last].op == OpCode::Jmp && self.targets[last] == tgt {
            last
        } else {
            tgt
        }
    }

    /// Whether the `cast` at `ip` into a plain variable starts a value
    /// merge. `v = a || f()` is compiled as `cast v a; jmpt v L; ...;
    /// cast v t`: the result is built in `v` itself.
    ///
    /// Bounded by [`Self::limit`] like the fold in `short_circuit`: a mark
    /// that no fold consumes would hide every later write to `v` (#7812).
    ///
    /// Only a Bool can hold the result. The compiler also jumps straight on
    /// object and number variables, so `r = x; if r; r = r.next()` has the
    /// same shape and is an ordinary `if` (#7813).
    pub(super) fn merge_ahead(&self, ip: usize, lc: &str) -> bool {
        let is_bool = self.syms.get(lc).is_some_and(|s| s.raw.eq_ignore_ascii_case("bool"));
        is_bool
            && self.merge_target(ip + 1, self.limit, lc).is_some_and(|tgt| {
                // Other jumps into the join point make it an `if`, not a merge.
                let end = self.region_end(ip + 1, tgt);
                self.incoming[tgt] == 1 + (tgt - end) as u32
            })
    }

    /// `jmpf t L` / `jmpt t L` where the code up to `L` only recomputes `t`
    /// is the compiler's `&&` / `||`: fold it into one pending expression
    /// and return the index to continue from.
    fn short_circuit(&mut self, ip: usize, hi: usize, out: &mut Stmts) -> Res<Option<usize>> {
        let all = self.ins;
        let ins = &all[ip];
        let Some(Value::Identifier(name)) = ins.args.first() else {
            return Ok(None);
        };
        let lc = name.to_ascii_lowercase();
        if !self.is_temp(&lc) || !self.has_pending(&lc) {
            return Ok(None);
        }
        let Some(tgt) = self.merge_target(ip, hi, &lc) else {
            return Ok(None);
        };
        let plain = self.forced.contains(&lc);
        // A temporary that is merged is read afterwards; one that is simply
        // reused by the guarded code is written first.
        if !plain {
            match self.next_mention(&lc, tgt) {
                Some(next) if self.uses(next, &lc) => {}
                // The merged value may go unused (`a || b();` as a statement):
                // the closing copy marks it, plain reuse ends in a call.
                _ if all[self.region_end(ip, tgt) - 1].op == OpCode::Cast => {}
                _ => return Ok(None),
            }
        }
        self.enter("short-circuit")?;
        let left = self
            .take_pending(&lc)
            .ok_or_else(|| self.rebuild_failed(ip))?;
        // The right-hand side is computed by the instructions up to `tgt`.
        let mut at = ip + 1;
        let end = self.region_end(ip, tgt);
        let outer = std::mem::replace(&mut self.limit, end);
        while at < end {
            self.tick()?;
            match all[at].op {
                OpCode::JmpT | OpCode::JmpF => match self.short_circuit(at, end, out)? {
                    Some(next) => at = next,
                    None => return Err(self.flow_failed()),
                },
                _ => {
                    self.exec(at, out)?;
                    at += 1;
                }
            }
        }
        self.limit = outer;
        let right = self
            .take_pending(&lc)
            .ok_or_else(|| self.rebuild_failed(ip))?;
        let op = if ins.op == OpCode::JmpF {
            BinaryOp::And
        } else {
            BinaryOp::Or
        };
        let merged = self.binary_exprs(ip, op, left, right)?;
        // `a || b && f()` builds one value in a variable across several
        // jumps: keep it pending while another merge on it follows.
        let chained = plain
            && tgt < hi
            && matches!(all[tgt].op, OpCode::JmpT | OpCode::JmpF)
            && matches!(all[tgt].args.first(), Some(Value::Identifier(c)) if c.eq_ignore_ascii_case(&lc))
            && self.merge_target(tgt, hi, &lc).is_some();
        if chained {
            self.set_pending(lc, merged);
        } else if plain {
            self.forced.remove(&lc);
            self.flush(out);
            out.push(sp(Stmt::Assign {
                target: sp(Expr::Ident(Identifier::new(name.clone()))),
                op: AssignOp::Eq,
                value: merged.e,
            }));
        } else {
            self.set_pending(lc, merged);
        }
        self.leave();
        Ok(Some(tgt))
    }
}
