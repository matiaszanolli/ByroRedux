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

/// Every opcode, indexed by its on-disk byte value.
const ALL: [OpCode; MAX_OPCODE as usize] = [
    OpCode::Nop,
    OpCode::IAdd,
    OpCode::FAdd,
    OpCode::ISub,
    OpCode::FSub,
    OpCode::IMul,
    OpCode::FMul,
    OpCode::IDiv,
    OpCode::FDiv,
    OpCode::IMod,
    OpCode::Not,
    OpCode::INeg,
    OpCode::FNeg,
    OpCode::Assign,
    OpCode::Cast,
    OpCode::CmpEq,
    OpCode::CmpLt,
    OpCode::CmpLte,
    OpCode::CmpGt,
    OpCode::CmpGte,
    OpCode::Jmp,
    OpCode::JmpT,
    OpCode::JmpF,
    OpCode::CallMethod,
    OpCode::CallParent,
    OpCode::CallStatic,
    OpCode::Return,
    OpCode::StrCat,
    OpCode::PropGet,
    OpCode::PropSet,
    OpCode::ArrayCreate,
    OpCode::ArrayLength,
    OpCode::ArrayGetElement,
    OpCode::ArraySetElement,
    OpCode::ArrayFindElement,
    OpCode::ArrayRFindElement,
    OpCode::Is,
    OpCode::StructCreate,
    OpCode::StructGet,
    OpCode::StructSet,
    OpCode::ArrayFindStruct,
    OpCode::ArrayRFindStruct,
    OpCode::ArrayAdd,
    OpCode::ArrayInsert,
    OpCode::ArrayRemoveLast,
    OpCode::ArrayRemove,
    OpCode::ArrayClear,
    OpCode::ArrayGetAllMatchingStructs,
    OpCode::LockGuards,
    OpCode::UnlockGuards,
    OpCode::TryLockGuards,
];

impl OpCode {
    /// Decode a leading opcode byte; `None` if it is not a valid opcode.
    pub fn from_u8(byte: u8) -> Option<OpCode> {
        ALL.get(usize::from(byte)).copied()
    }

    /// The opcode's mnemonic, e.g. `"callmethod"`, `"iadd"`.
    pub fn name(self) -> &'static str {
        match self {
            OpCode::Nop => "nop",
            OpCode::IAdd => "iadd",
            OpCode::FAdd => "fadd",
            OpCode::ISub => "isub",
            OpCode::FSub => "fsub",
            OpCode::IMul => "imul",
            OpCode::FMul => "fmul",
            OpCode::IDiv => "idiv",
            OpCode::FDiv => "fdiv",
            OpCode::IMod => "imod",
            OpCode::Not => "not",
            OpCode::INeg => "ineg",
            OpCode::FNeg => "fneg",
            OpCode::Assign => "assign",
            OpCode::Cast => "cast",
            OpCode::CmpEq => "cmp_eq",
            OpCode::CmpLt => "cmp_lt",
            OpCode::CmpLte => "cmp_le",
            OpCode::CmpGt => "cmp_gt",
            OpCode::CmpGte => "cmp_ge",
            OpCode::Jmp => "jmp",
            OpCode::JmpT => "jmpt",
            OpCode::JmpF => "jmpf",
            OpCode::CallMethod => "callmethod",
            OpCode::CallParent => "callparent",
            OpCode::CallStatic => "callstatic",
            OpCode::Return => "return",
            OpCode::StrCat => "strcat",
            OpCode::PropGet => "propget",
            OpCode::PropSet => "propset",
            OpCode::ArrayCreate => "array_create",
            OpCode::ArrayLength => "array_length",
            OpCode::ArrayGetElement => "array_getelement",
            OpCode::ArraySetElement => "array_setelement",
            OpCode::ArrayFindElement => "array_findelement",
            OpCode::ArrayRFindElement => "array_rfindelement",
            OpCode::Is => "is",
            OpCode::StructCreate => "struct_create",
            OpCode::StructGet => "struct_get",
            OpCode::StructSet => "struct_set",
            OpCode::ArrayFindStruct => "array_findstruct",
            OpCode::ArrayRFindStruct => "array_rfindstruct",
            OpCode::ArrayAdd => "array_add",
            OpCode::ArrayInsert => "array_insert",
            OpCode::ArrayRemoveLast => "array_removelast",
            OpCode::ArrayRemove => "array_remove",
            OpCode::ArrayClear => "array_clear",
            OpCode::ArrayGetAllMatchingStructs => "array_getallmatchingstructs",
            OpCode::LockGuards => "lockguards",
            OpCode::UnlockGuards => "unlockguards",
            OpCode::TryLockGuards => "trylockguards",
        }
    }

    /// Number of fixed operands the instruction carries.
    pub fn arg_count(self) -> usize {
        match self {
            OpCode::Nop | OpCode::LockGuards | OpCode::UnlockGuards => 0,
            OpCode::Jmp
            | OpCode::Return
            | OpCode::StructCreate
            | OpCode::ArrayRemoveLast
            | OpCode::ArrayClear
            | OpCode::TryLockGuards => 1,
            OpCode::Not
            | OpCode::INeg
            | OpCode::FNeg
            | OpCode::Assign
            | OpCode::Cast
            | OpCode::JmpT
            | OpCode::JmpF
            | OpCode::CallParent
            | OpCode::ArrayCreate
            | OpCode::ArrayLength => 2,
            OpCode::IAdd
            | OpCode::FAdd
            | OpCode::ISub
            | OpCode::FSub
            | OpCode::IMul
            | OpCode::FMul
            | OpCode::IDiv
            | OpCode::FDiv
            | OpCode::IMod
            | OpCode::CmpEq
            | OpCode::CmpLt
            | OpCode::CmpLte
            | OpCode::CmpGt
            | OpCode::CmpGte
            | OpCode::CallMethod
            | OpCode::CallStatic
            | OpCode::StrCat
            | OpCode::PropGet
            | OpCode::PropSet
            | OpCode::ArrayGetElement
            | OpCode::ArraySetElement
            | OpCode::Is
            | OpCode::StructGet
            | OpCode::StructSet
            | OpCode::ArrayAdd
            | OpCode::ArrayInsert
            | OpCode::ArrayRemove => 3,
            OpCode::ArrayFindElement | OpCode::ArrayRFindElement => 4,
            OpCode::ArrayFindStruct | OpCode::ArrayRFindStruct => 5,
            OpCode::ArrayGetAllMatchingStructs => 6,
        }
    }

    /// Whether a variable-length operand list follows the fixed operands.
    pub fn has_varargs(self) -> bool {
        matches!(
            self,
            OpCode::CallMethod
                | OpCode::CallParent
                | OpCode::CallStatic
                | OpCode::LockGuards
                | OpCode::UnlockGuards
                | OpCode::TryLockGuards
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_u8_round_trips_every_valid_byte_and_rejects_the_rest() {
        for byte in 0..=u8::MAX {
            match OpCode::from_u8(byte) {
                Some(op) => {
                    assert!(byte < MAX_OPCODE);
                    assert_eq!(op as u8, byte);
                }
                None => assert!(byte >= MAX_OPCODE),
            }
        }
    }

    #[test]
    fn names_are_unique() {
        let mut names: Vec<_> = ALL.iter().map(|op| op.name()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), ALL.len());
    }
}
