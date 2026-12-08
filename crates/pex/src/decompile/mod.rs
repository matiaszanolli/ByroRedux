//! Decompiler: `.pex` bytecode → `byroredux_papyrus::ast::Script`.
//!
//! Per function: the instructions are indexed (jump targets, loop headers),
//! then recovered in one recursive pass over instruction ranges. Straight-line
//! instructions build expression trees out of the compiler's temporaries
//! (`ops`), the compiler's jump patterns become `if` / `else` / `while` and
//! `&&` / `||` (`flow`), and `script` lowers the object around them.

mod events;
mod flow;
mod function;
mod ops;
mod script;
mod types;

#[cfg(test)]
mod tests;

use byroredux_papyrus::ast::Script;
use thiserror::Error;

use crate::Pex;

/// Decompile the main object of a parsed `.pex` into a Papyrus script AST.
pub fn decompile_script(pex: &Pex) -> Result<Script, DecompileError> {
    let object = pex.main_object().ok_or(DecompileError::EmptyPex)?;
    script::lower(pex, object)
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
    /// The tree would repeat more bytes of stored strings than the file's
    /// string table allows (#7814).
    #[error("repeated strings exceed the {budget}-byte budget for this file")]
    StringBudgetExceeded { budget: usize },
    #[error(".pex has no object to decompile")]
    EmptyPex,
}
