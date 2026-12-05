//! Decompiler: `.pex` bytecode → `byroredux_papyrus::ast::Script`.
//! INTERFACE ONLY: `decompile_script` and `DecompileError` are public API
//! (other crates match on the error variants); the rest is to be implemented.

use byroredux_papyrus::ast::Script;
use thiserror::Error;

use crate::Pex;

/// Decompile the main object of a parsed `.pex` into a Papyrus script AST.
pub fn decompile_script(pex: &Pex) -> Result<Script, DecompileError> {
    todo!()
}

#[derive(Debug, Error, PartialEq, Eq)]
pub enum DecompileError {
    #[error("jump at instruction {ip} targets {target}, outside 0..={max}")]
    JumpOutOfRange { ip: usize, target: i64, max: usize },
    #[error("jump at instruction {ip} has a non-integer offset operand")]
    BadJumpOffset { ip: usize },
    #[error("conditional jump at instruction {ip} has an unsupported condition operand")]
    BadJumpCondition { ip: usize },
    #[error("instruction {ip} expected an identifier operand")]
    ExpectedIdentifier { ip: usize },
    #[error("failed to rebuild expression in '{function}' at instruction {ip}")]
    ExpressionRebuildFailed { function: String, ip: usize },
    #[error("failed to rebuild control flow in '{function}'")]
    ControlFlowFailed { function: String },
    #[error("{pass} reconstruction in '{function}' exceeded the recursion limit ({limit})")]
    RecursionLimit {
        pass: &'static str,
        function: String,
        limit: usize,
    },
    #[error("expression in '{function}' at instruction {ip} nests deeper than {limit}")]
    ExpressionTooDeep {
        function: String,
        ip: usize,
        limit: usize,
    },
    #[error(".pex has no object to decompile")]
    EmptyPex,
}
