//! Papyrus bytecode opcodes. INTERFACE ONLY: the variants, their order and
//! their discriminants are the on-disk byte values and are fixed; the methods
//! are to be implemented (without `unsafe`).

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum OpCode {
    Nop = 0,
    IAdd,
    FAdd,
    ISub,
    FSub,
    IMul,
    FMul,
    IDiv,
    FDiv,
    IMod,
    Not,
    INeg,
    FNeg,
    Assign,
    Cast,
    CmpEq,
    CmpLt,
    CmpLte,
    CmpGt,
    CmpGte,
    Jmp,
    JmpT,
    JmpF,
    CallMethod,
    CallParent,
    CallStatic,
    Return,
    StrCat,
    PropGet,
    PropSet,
    ArrayCreate,
    ArrayLength,
    ArrayGetElement,
    ArraySetElement,
    ArrayFindElement,
    ArrayRFindElement,
    Is,
    StructCreate,
    StructGet,
    StructSet,
    ArrayFindStruct,
    ArrayRFindStruct,
    ArrayAdd,
    ArrayInsert,
    ArrayRemoveLast,
    ArrayRemove,
    ArrayClear,
    ArrayGetAllMatchingStructs,
    LockGuards,
    UnlockGuards,
    TryLockGuards,
}


/// One past the last valid opcode byte.
pub const MAX_OPCODE: u8 = 51;

impl OpCode {
    /// Decode a leading opcode byte; `None` if it is not a valid opcode.
    pub fn from_u8(byte: u8) -> Option<OpCode> {
        todo!()
    }

    /// The opcode's mnemonic, e.g. `"callmethod"`, `"iadd"`.
    pub fn name(self) -> &'static str {
        todo!()
    }

    /// Number of fixed operands the instruction carries.
    pub fn arg_count(self) -> usize {
        todo!()
    }

    /// Whether a variable-length operand list follows the fixed operands.
    pub fn has_varargs(self) -> bool {
        todo!()
    }
}
