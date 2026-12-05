//! Instruction handlers: turn one straight-line instruction into a pending
//! temporary or a statement.

use byroredux_papyrus::ast::{
    AssignOp, BinaryOp, CallArg, Expr, Identifier, Stmt, UnaryOp,
};

use super::function::{sp, Ex, FnCx, Res, Stmts, MAX_EXPR_DEPTH};
use super::types::parse_type;
use super::DecompileError;
use crate::{Instruction, OpCode, Value};

impl<'a> FnCx<'a> {
    fn arg(&self, ip: usize, i: usize) -> Res<&'a Value> {
        let all = self.ins;
        all[ip].args.get(i).ok_or_else(|| self.rebuild_failed(ip))
    }

    fn ident_arg(&self, ip: usize, i: usize) -> Res<&'a str> {
        match self.arg(ip, i)? {
            Value::Identifier(s) => Ok(s.as_str()),
            _ => Err(DecompileError::ExpectedIdentifier { ip }),
        }
    }

    pub(super) fn node(&self, ip: usize, e: Expr, d: usize) -> Res<Ex> {
        if d > MAX_EXPR_DEPTH {
            return Err(DecompileError::ExpressionTooDeep {
                function: self.fname.to_string(),
                ip,
                limit: MAX_EXPR_DEPTH,
            });
        }
        Ok(Ex { e: sp(e), d })
    }

    /// An operand as an expression; a pending temporary is consumed.
    pub(super) fn operand(&mut self, ip: usize, v: &Value) -> Res<Ex> {
        let e = match v {
            Value::Identifier(name) => {
                if name.starts_with("::") {
                    if let Some(ex) = self.take_pending(&name.to_ascii_lowercase()) {
                        return Ok(ex);
                    }
                }
                Expr::Ident(Identifier::new(name.clone()))
            }
            Value::Str(s) => Expr::StringLit(s.clone()),
            Value::Integer(i) => Expr::IntLit(i64::from(*i)),
            Value::Float(f) => Expr::FloatLit(f64::from(*f)),
            Value::Bool(b) => Expr::BoolLit(*b),
            Value::None => Expr::NoneLit,
        };
        self.node(ip, e, 1)
    }

    /// Static type (lower case) of an operand, when it is known.
    fn type_of(&self, v: &Value) -> Option<String> {
        match v {
            Value::Identifier(name) => self
                .syms
                .get(&name.to_ascii_lowercase())
                .map(|s| s.ty.clone()),
            Value::Integer(_) => Some("int".into()),
            Value::Float(_) => Some("float".into()),
            Value::Bool(_) => Some("bool".into()),
            Value::Str(_) => Some("string".into()),
            Value::None => None,
        }
    }

    fn member(&self, ip: usize, object: Ex, name: &str) -> Res<Ex> {
        let d = object.d + 1;
        self.node(
            ip,
            Expr::MemberAccess {
                object: Box::new(object.e),
                member: sp(Identifier::new(name)),
            },
            d,
        )
    }

    fn call(&mut self, ip: usize, callee: Ex, args: Vec<Ex>) -> Res<Ex> {
        let d = args.iter().map(|a| a.d).fold(callee.d, usize::max) + 1;
        self.node(
            ip,
            Expr::Call {
                callee: Box::new(callee.e),
                args: args
                    .into_iter()
                    .map(|a| CallArg {
                        name: None,
                        value: a.e,
                    })
                    .collect(),
            },
            d,
        )
    }

    fn varargs(&mut self, ip: usize, ins: &'a Instruction) -> Res<Vec<Ex>> {
        ins.var_args.iter().map(|v| self.operand(ip, v)).collect()
    }

    /// `Guard.<name>(guards...)`, the form the language gives guard operations.
    fn guard_call(&mut self, ip: usize, name: &str, ins: &'a Instruction) -> Res<Ex> {
        let object = self.node(ip, Expr::Ident(Identifier::new("Guard")), 1)?;
        let callee = self.member(ip, object, name)?;
        let args = self.varargs(ip, ins)?;
        self.call(ip, callee, args)
    }

    fn binary(&mut self, ip: usize, op: BinaryOp) -> Res<Ex> {
        let (a, b) = (self.arg(ip, 1)?, self.arg(ip, 2)?);
        let left = self.operand(ip, a)?;
        let right = self.operand(ip, b)?;
        let d = left.d.max(right.d) + 1;
        self.node(
            ip,
            Expr::BinaryOp {
                left: Box::new(left.e),
                op,
                right: Box::new(right.e),
            },
            d,
        )
    }

    pub(super) fn binary_exprs(&self, ip: usize, op: BinaryOp, left: Ex, right: Ex) -> Res<Ex> {
        let d = left.d.max(right.d) + 1;
        self.node(
            ip,
            Expr::BinaryOp {
                left: Box::new(left.e),
                op,
                right: Box::new(right.e),
            },
            d,
        )
    }

    pub(super) fn not_expr(&self, ip: usize, operand: Ex) -> Res<Ex> {
        let d = operand.d + 1;
        self.node(
            ip,
            Expr::UnaryOp {
                op: UnaryOp::Not,
                operand: Box::new(operand.e),
            },
            d,
        )
    }

    fn unary(&mut self, ip: usize, op: UnaryOp) -> Res<Ex> {
        let a = self.arg(ip, 1)?;
        let operand = self.operand(ip, a)?;
        let d = operand.d + 1;
        self.node(
            ip,
            Expr::UnaryOp {
                op,
                operand: Box::new(operand.e),
            },
            d,
        )
    }

    /// Bind a produced value: a temporary stays pending, anything else
    /// becomes an assignment (or a bare expression for a discarded result).
    fn define(&mut self, ip: usize, dest: &str, ex: Ex, out: &mut Stmts) {
        let lc = dest.to_ascii_lowercase();
        if !self.is_temp(&lc) && self.merge_ahead(ip, &lc) {
            self.forced.insert(lc.clone());
        }
        if self.is_temp(&lc) {
            self.flush_through(&lc, out);
            self.set_pending(lc, ex);
        } else {
            self.flush(out);
            out.push(sp(Stmt::Assign {
                target: sp(Expr::Ident(Identifier::new(dest))),
                op: AssignOp::Eq,
                value: ex.e,
            }));
        }
    }

    /// A statement with no result: operands are already consumed.
    fn statement(&mut self, out: &mut Stmts, stmt: Stmt) {
        self.flush(out);
        out.push(sp(stmt));
    }

    fn array_method(&mut self, ip: usize, name: &str, array: &Value, rest: &[usize]) -> Res<Ex> {
        let arr = self.operand(ip, array)?;
        let callee = self.member(ip, arr, name)?;
        let mut args = Vec::with_capacity(rest.len());
        for &i in rest {
            let v = self.arg(ip, i)?;
            args.push(self.operand(ip, v)?);
        }
        self.call(ip, callee, args)
    }

    /// Execute one straight-line instruction.
    pub(super) fn exec(&mut self, ip: usize, out: &mut Stmts) -> Res<()> {
        let all = self.ins;
        let ins = &all[ip];
        use OpCode::*;
        match ins.op {
            Nop => {}
            LockGuards | UnlockGuards => {
                let name = if ins.op == LockGuards { "lock" } else { "unlock" };
                let ex = self.guard_call(ip, name, ins)?;
                self.statement(out, Stmt::ExprStmt(ex.e));
            }
            TryLockGuards => {
                let dest = self.ident_arg(ip, 0)?;
                let ex = self.guard_call(ip, "trylock", ins)?;
                self.define(ip, dest, ex, out);
            }
            IAdd | FAdd => {
                let ex = self.binary(ip, BinaryOp::Add)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            ISub | FSub => {
                let ex = self.binary(ip, BinaryOp::Sub)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            IMul | FMul => {
                let ex = self.binary(ip, BinaryOp::Mul)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            IDiv | FDiv => {
                let ex = self.binary(ip, BinaryOp::Div)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            IMod => {
                let ex = self.binary(ip, BinaryOp::Mod)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            StrCat => {
                let ex = self.binary(ip, BinaryOp::Add)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            CmpEq | CmpLt | CmpLte | CmpGt | CmpGte => {
                let op = match ins.op {
                    CmpEq => BinaryOp::Eq,
                    CmpLt => BinaryOp::Lt,
                    CmpLte => BinaryOp::Le,
                    CmpGt => BinaryOp::Gt,
                    _ => BinaryOp::Ge,
                };
                let ex = self.binary(ip, op)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            Not => {
                let ex = self.unary(ip, UnaryOp::Not)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            INeg | FNeg => {
                let ex = self.unary(ip, UnaryOp::Neg)?;
                self.define(ip, self.ident_arg(ip, 0)?, ex, out);
            }
            Assign => {
                let dest = self.ident_arg(ip, 0)?;
                let ex = self.operand(ip, self.arg(ip, 1)?)?;
                self.define(ip, dest, ex, out);
            }
            Cast => {
                let dest = self.ident_arg(ip, 0)?;
                let src = self.arg(ip, 1)?;
                let dest_ty = self
                    .syms
                    .get(&dest.to_ascii_lowercase())
                    .map(|s| s.ty.clone());
                let src_ty = self.type_of(src);
                let inner = self.operand(ip, src)?;
                let same = matches!((&dest_ty, &src_ty), (Some(a), Some(b)) if a == b);
                let ex = if matches!(src, Value::None) || same {
                    inner
                } else {
                    let raw = self.raw_type(dest).ok_or_else(|| self.rebuild_failed(ip))?;
                    let d = inner.d + 1;
                    self.node(
                        ip,
                        Expr::Cast {
                            expr: Box::new(inner.e),
                            target_type: sp(parse_type(&raw)),
                        },
                        d,
                    )?
                };
                self.define(ip, dest, ex, out);
            }
            Is => {
                let dest = self.ident_arg(ip, 0)?;
                let inner = self.operand(ip, self.arg(ip, 1)?)?;
                let ty = self.ident_arg(ip, 2)?;
                let d = inner.d + 1;
                let ex = self.node(
                    ip,
                    Expr::Is {
                        expr: Box::new(inner.e),
                        target_type: sp(parse_type(ty)),
                    },
                    d,
                )?;
                self.define(ip, dest, ex, out);
            }
            CallMethod => {
                let name = self.ident_arg(ip, 0)?;
                let dest = self.ident_arg(ip, 2)?;
                let obj = self.operand(ip, self.arg(ip, 1)?)?;
                let callee = self.member(ip, obj, name)?;
                let args = self.varargs(ip, ins)?;
                let ex = self.call(ip, callee, args)?;
                self.define(ip, dest, ex, out);
            }
            CallParent => {
                let name = self.ident_arg(ip, 0)?;
                let dest = self.ident_arg(ip, 1)?;
                let obj = self.node(ip, Expr::ParentAccess, 1)?;
                let callee = self.member(ip, obj, name)?;
                let args = self.varargs(ip, ins)?;
                let ex = self.call(ip, callee, args)?;
                self.define(ip, dest, ex, out);
            }
            CallStatic => {
                let class = self.ident_arg(ip, 0)?;
                let name = self.ident_arg(ip, 1)?;
                let dest = self.ident_arg(ip, 2)?;
                let obj = self.node(ip, Expr::Ident(Identifier::new(class)), 1)?;
                let callee = self.member(ip, obj, name)?;
                let args = self.varargs(ip, ins)?;
                let ex = self.call(ip, callee, args)?;
                self.define(ip, dest, ex, out);
            }
            PropGet => {
                let name = self.ident_arg(ip, 0)?;
                let dest = self.ident_arg(ip, 2)?;
                let obj = self.operand(ip, self.arg(ip, 1)?)?;
                let ex = self.member(ip, obj, name)?;
                self.define(ip, dest, ex, out);
            }
            PropSet => {
                let name = self.ident_arg(ip, 0)?;
                let obj = self.operand(ip, self.arg(ip, 1)?)?;
                let target = self.member(ip, obj, name)?;
                let value = self.operand(ip, self.arg(ip, 2)?)?;
                self.statement(
                    out,
                    Stmt::Assign {
                        target: target.e,
                        op: AssignOp::Eq,
                        value: value.e,
                    },
                );
            }
            ArrayCreate => {
                let dest = self.ident_arg(ip, 0)?;
                let raw = self.raw_type(dest).ok_or_else(|| self.rebuild_failed(ip))?;
                let size = self.operand(ip, self.arg(ip, 1)?)?;
                let d = size.d + 1;
                let ex = self.node(
                    ip,
                    Expr::New {
                        ty: sp(parse_type(&raw)),
                        size: Box::new(size.e),
                    },
                    d,
                )?;
                self.define(ip, dest, ex, out);
            }
            ArrayLength => {
                let dest = self.ident_arg(ip, 0)?;
                let arr = self.operand(ip, self.arg(ip, 1)?)?;
                let ex = self.member(ip, arr, "Length")?;
                self.define(ip, dest, ex, out);
            }
            ArrayGetElement => {
                let dest = self.ident_arg(ip, 0)?;
                let arr = self.operand(ip, self.arg(ip, 1)?)?;
                let idx = self.operand(ip, self.arg(ip, 2)?)?;
                let d = arr.d.max(idx.d) + 1;
                let ex = self.node(
                    ip,
                    Expr::Index {
                        object: Box::new(arr.e),
                        index: Box::new(idx.e),
                    },
                    d,
                )?;
                self.define(ip, dest, ex, out);
            }
            ArraySetElement => {
                let arr = self.operand(ip, self.arg(ip, 0)?)?;
                let idx = self.operand(ip, self.arg(ip, 1)?)?;
                let d = arr.d.max(idx.d) + 1;
                let target = self.node(
                    ip,
                    Expr::Index {
                        object: Box::new(arr.e),
                        index: Box::new(idx.e),
                    },
                    d,
                )?;
                let value = self.operand(ip, self.arg(ip, 2)?)?;
                self.statement(
                    out,
                    Stmt::Assign {
                        target: target.e,
                        op: AssignOp::Eq,
                        value: value.e,
                    },
                );
            }
            ArrayFindElement | ArrayRFindElement => {
                let dest = self.ident_arg(ip, 1)?;
                let name = if ins.op == ArrayFindElement { "find" } else { "rfind" };
                let ex = self.array_method(ip, name, self.arg(ip, 0)?, &[2, 3])?;
                self.define(ip, dest, ex, out);
            }
            ArrayFindStruct | ArrayRFindStruct => {
                let dest = self.ident_arg(ip, 1)?;
                let name = if ins.op == ArrayFindStruct { "findstruct" } else { "rfindstruct" };
                let ex = self.array_method(ip, name, self.arg(ip, 0)?, &[2, 3, 4])?;
                self.define(ip, dest, ex, out);
            }
            ArrayGetAllMatchingStructs => {
                let dest = self.ident_arg(ip, 1)?;
                let ex = self.array_method(
                    ip,
                    "getallmatchingstructs",
                    self.arg(ip, 0)?,
                    &[2, 3, 4, 5],
                )?;
                self.define(ip, dest, ex, out);
            }
            ArrayAdd => {
                let ex = self.array_method(ip, "add", self.arg(ip, 0)?, &[1, 2])?;
                self.statement(out, Stmt::ExprStmt(ex.e));
            }
            ArrayInsert => {
                let ex = self.array_method(ip, "insert", self.arg(ip, 0)?, &[1, 2])?;
                self.statement(out, Stmt::ExprStmt(ex.e));
            }
            ArrayRemove => {
                let ex = self.array_method(ip, "remove", self.arg(ip, 0)?, &[1, 2])?;
                self.statement(out, Stmt::ExprStmt(ex.e));
            }
            ArrayRemoveLast => {
                let ex = self.array_method(ip, "removelast", self.arg(ip, 0)?, &[])?;
                self.statement(out, Stmt::ExprStmt(ex.e));
            }
            ArrayClear => {
                let ex = self.array_method(ip, "clear", self.arg(ip, 0)?, &[])?;
                self.statement(out, Stmt::ExprStmt(ex.e));
            }
            StructCreate => {
                let dest = self.ident_arg(ip, 0)?;
                let raw = self.raw_type(dest).ok_or_else(|| self.rebuild_failed(ip))?;
                let ex = self.node(
                    ip,
                    Expr::NewStruct {
                        ty: sp(parse_type(&raw)),
                    },
                    1,
                )?;
                self.define(ip, dest, ex, out);
            }
            StructGet => {
                let dest = self.ident_arg(ip, 0)?;
                let obj = self.operand(ip, self.arg(ip, 1)?)?;
                let name = self.ident_arg(ip, 2)?;
                let ex = self.member(ip, obj, name)?;
                self.define(ip, dest, ex, out);
            }
            StructSet => {
                let obj = self.operand(ip, self.arg(ip, 0)?)?;
                let name = self.ident_arg(ip, 1)?;
                let target = self.member(ip, obj, name)?;
                let value = self.operand(ip, self.arg(ip, 2)?)?;
                self.statement(
                    out,
                    Stmt::Assign {
                        target: target.e,
                        op: AssignOp::Eq,
                        value: value.e,
                    },
                );
            }
            Jmp | JmpT | JmpF | Return => return Err(self.flow_failed()),
        }
        Ok(())
    }

    /// The declared type name of a local, parameter or variable, as written.
    fn raw_type(&self, name: &str) -> Option<String> {
        self.syms
            .get(&name.to_ascii_lowercase())
            .map(|s| s.raw.clone())
    }
}
