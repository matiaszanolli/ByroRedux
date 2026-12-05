//! Reader tests through the public [`parse`]: hostile and malformed input
//! (R1, R2, R5's reader half in the clean-room brief).

use crate::test_support::PexWriter;
use crate::*;

/// The string table every fixture here starts from.
const TABLE: [&str; 6] = ["Foo", "ObjectReference", "", "None", "F", "::t"];

/// Header and string table, little-endian (or big-endian when `be`).
fn start(be: bool, game_id: u16, table: &[&str]) -> PexWriter {
    let mut w = if be {
        PexWriter::new_be()
    } else {
        PexWriter::new()
    };
    for s in table {
        w.intern(s);
    }
    w.magic(if be { 0xDEC0_57FA } else { 0xFA57_C0DE });
    w.u8(3);
    w.u8(2);
    w.u16(game_id);
    w.i64(0);
    w.string("Foo.psc");
    w.string("user");
    w.string("computer");
    let table = w.strings.clone();
    w.u16(table.len() as u16);
    for s in &table {
        w.string(s);
    }
    w
}

/// One FO4-layout object `Foo` with a single function `F` whose body is
/// `instruction_count` instructions written by `body`.
fn one_function(
    game_id: u16,
    instruction_count: u16,
    body: impl FnOnce(&mut PexWriter),
) -> Vec<u8> {
    let mut w = start(false, game_id, &TABLE);
    w.u8(0); // debug info: absent
    w.u16(0); // user flags
    w.u16(1); // objects
    w.sidx("Foo");
    w.u32(0); // size
    w.sidx("ObjectReference");
    w.sidx(""); // doc
    w.u8(0); // const flag
    w.u32(0); // user flags
    w.sidx(""); // auto state
    w.u16(0); // struct infos
    w.u16(0); // variables
    w.u16(0); // properties
    w.u16(1); // states
    w.sidx("");
    w.u16(1); // functions
    w.sidx("F");
    w.sidx("None"); // return type
    w.sidx(""); // doc
    w.u32(0); // user flags
    w.u8(0); // flags
    w.u16(0); // params
    w.u16(0); // locals
    w.u16(instruction_count);
    body(&mut w);
    w.buf
}

fn int(w: &mut PexWriter, v: i32) {
    w.u8(3);
    w.u32(v as u32);
}

fn ident(w: &mut PexWriter, s: &str) {
    w.u8(1);
    w.sidx(s);
}

/// `callmethod F, Foo, ::t` followed by `varargs` written by the caller.
fn call_head(w: &mut PexWriter) {
    w.u8(OpCode::CallMethod as u8);
    for s in ["F", "Foo", "::t"] {
        ident(w, s);
    }
}

fn parse_call(varargs: impl FnOnce(&mut PexWriter)) -> Result<Pex, PexError> {
    parse(&one_function(2, 1, |w| {
        call_head(w);
        varargs(w);
    }))
}

fn first_instruction(pex: &Pex) -> &Instruction {
    &pex.main_object().unwrap().states[0].functions[0].instructions[0]
}

#[test]
fn a_well_formed_call_with_varargs_parses() {
    let pex = parse_call(|w| {
        int(w, 2);
        w.u8(5);
        w.u8(1);
        w.u8(0);
    })
    .expect("parses");
    let call = first_instruction(&pex);
    assert_eq!(call.op, OpCode::CallMethod);
    assert_eq!(call.args.len(), 3);
    assert_eq!(call.var_args, vec![Value::Bool(true), Value::None]);
}

#[test]
fn a_huge_vararg_count_is_an_error_not_an_allocation() {
    for count in [i32::MAX, 0x00FF_FFFF, 70_000] {
        let result = parse_call(|w| int(w, count));
        assert!(
            matches!(result, Err(PexError::UnexpectedEof { .. })),
            "count {count}: {result:?}"
        );
    }
    // A few real arguments do not make the rest of the count appear.
    let result = parse_call(|w| {
        int(w, i32::MAX);
        w.u8(5);
        w.u8(1);
        w.u8(5);
        w.u8(0);
    });
    assert!(matches!(result, Err(PexError::UnexpectedEof { .. })));
}

#[test]
fn a_vararg_count_must_be_a_non_negative_integer() {
    let negative = parse_call(|w| int(w, -1));
    assert_eq!(negative.unwrap_err(), PexError::BadVarArgCount);
    let negative = parse_call(|w| int(w, i32::MIN));
    assert_eq!(negative.unwrap_err(), PexError::BadVarArgCount);
    let none = parse_call(|w| w.u8(0));
    assert_eq!(none.unwrap_err(), PexError::BadVarArgCount);
    let string = parse_call(|w| {
        w.u8(2);
        w.sidx("F");
    });
    assert_eq!(string.unwrap_err(), PexError::BadVarArgCount);
    let float = parse_call(|w| {
        w.u8(4);
        w.u32(2.0f32.to_bits());
    });
    assert_eq!(float.unwrap_err(), PexError::BadVarArgCount);
    let boolean = parse_call(|w| {
        w.u8(5);
        w.u8(1);
    });
    assert_eq!(boolean.unwrap_err(), PexError::BadVarArgCount);
}

#[test]
fn guard_opcodes_carry_only_varargs_or_one_operand() {
    for op in [OpCode::LockGuards, OpCode::UnlockGuards] {
        let bytes = one_function(2, 1, |w| {
            w.u8(op as u8);
            int(w, 0);
        });
        let pex = parse(&bytes).expect("an empty guard list parses");
        let ins = first_instruction(&pex);
        assert!(ins.args.is_empty() && ins.var_args.is_empty());

        let bytes = one_function(2, 1, |w| {
            w.u8(op as u8);
            int(w, i32::MAX);
        });
        assert!(matches!(parse(&bytes), Err(PexError::UnexpectedEof { .. })));
    }
}

#[test]
fn an_invalid_opcode_byte_is_rejected() {
    for byte in [MAX_OPCODE, MAX_OPCODE + 1, 0x7F, 0xFF] {
        let bytes = one_function(2, 1, |w| w.u8(byte));
        assert_eq!(parse(&bytes).unwrap_err(), PexError::BadOpcode { byte });
    }
    // The last valid one is accepted.
    let bytes = one_function(2, 1, |w| {
        w.u8(MAX_OPCODE - 1);
        int(w, 0); // the one fixed operand
        int(w, 0); // no var-args
    });
    assert!(parse(&bytes).is_ok());
}

#[test]
fn an_invalid_value_tag_is_rejected_everywhere_a_value_can_sit() {
    for ty in [6u8, 7, 0x80, 0xFF] {
        // a fixed operand
        let bytes = one_function(2, 1, |w| {
            w.u8(OpCode::IAdd as u8);
            w.u8(ty);
        });
        assert_eq!(parse(&bytes).unwrap_err(), PexError::BadValueType { ty });
        // a vararg
        let result = parse_call(|w| {
            int(w, 1);
            w.u8(ty);
        });
        assert_eq!(result.unwrap_err(), PexError::BadValueType { ty });
        // the count operand itself
        let result = parse_call(|w| w.u8(ty));
        assert_eq!(result.unwrap_err(), PexError::BadValueType { ty });
    }
}

#[test]
fn string_indices_past_the_table_are_rejected() {
    let table_len = TABLE.len();
    for index in [table_len as u16, 100, u16::MAX] {
        let bytes = one_function(2, 1, |w| {
            w.u8(OpCode::Assign as u8);
            w.u8(1);
            w.u16(index);
            w.u8(0);
        });
        assert_eq!(
            parse(&bytes).unwrap_err(),
            PexError::BadStringIndex {
                index: usize::from(index),
                table_len
            }
        );
    }
    // The last valid index is fine.
    let bytes = one_function(2, 1, |w| {
        w.u8(OpCode::Assign as u8);
        w.u8(1);
        w.u16((table_len - 1) as u16);
        w.u8(0);
    });
    assert!(parse(&bytes).is_ok());
}

#[test]
fn string_references_into_an_empty_table_are_rejected() {
    // Object name.
    let mut w = start(false, 2, &[]);
    w.u8(0);
    w.u16(0);
    w.u16(1);
    w.u16(0);
    assert_eq!(
        parse(&w.buf).unwrap_err(),
        PexError::BadStringIndex {
            index: 0,
            table_len: 0
        }
    );
    // A user-flag name.
    let mut w = start(false, 2, &[]);
    w.u8(0);
    w.u16(1);
    w.u16(0);
    w.u8(0);
    assert_eq!(
        parse(&w.buf).unwrap_err(),
        PexError::BadStringIndex {
            index: 0,
            table_len: 0
        }
    );
    // A debug-info function name.
    let mut w = start(false, 2, &[]);
    w.u8(1);
    w.i64(0);
    w.u16(1);
    w.u16(0);
    assert_eq!(
        parse(&w.buf).unwrap_err(),
        PexError::BadStringIndex {
            index: 0,
            table_len: 0
        }
    );
}

#[test]
fn counts_that_the_file_cannot_back_are_errors() {
    // A table of 65 535 strings with no bytes behind it.
    let mut w = PexWriter::new();
    w.magic(0xFA57_C0DE);
    w.u8(3);
    w.u8(2);
    w.u16(2);
    w.i64(0);
    for s in ["a", "b", "c"] {
        w.string(s);
    }
    w.u16(u16::MAX);
    assert!(matches!(parse(&w.buf), Err(PexError::UnexpectedEof { .. })));

    // 65 535 objects, 65 535 instructions, ... each without a body.
    let bytes = one_function(2, u16::MAX, |_| {});
    assert!(matches!(parse(&bytes), Err(PexError::UnexpectedEof { .. })));
}

#[test]
fn bad_magic_and_short_headers_are_rejected() {
    assert!(matches!(parse(&[]), Err(PexError::UnexpectedEof { .. })));
    for len in 0..4 {
        assert!(matches!(
            parse(&[0xDE; 4][..len]),
            Err(PexError::UnexpectedEof { .. })
        ));
    }
    assert_eq!(
        parse(&[0, 0, 0, 0]).unwrap_err(),
        PexError::BadMagic { magic: 0 }
    );
    // One bit off either magic is not a magic.
    for magic in [0xFA57_C0DEu32, 0xDEC0_57FA] {
        let off = magic ^ 1;
        assert_eq!(
            parse(&off.to_le_bytes()).unwrap_err(),
            PexError::BadMagic { magic: off }
        );
    }
    // A valid magic and nothing else.
    for magic in [0xFA57_C0DEu32, 0xDEC0_57FA] {
        assert!(matches!(
            parse(&magic.to_le_bytes()),
            Err(PexError::UnexpectedEof { .. })
        ));
    }
}

#[test]
fn the_dialect_comes_from_the_magic_and_the_game_id() {
    let kind = |game_id| {
        parse(&one_function(game_id, 0, |_| {}))
            .unwrap()
            .script_type
    };
    assert_eq!(kind(0), ScriptType::Fallout4);
    assert_eq!(kind(2), ScriptType::Fallout4);
    assert_eq!(kind(3), ScriptType::Fallout76);
    assert_eq!(kind(0x7777), ScriptType::Fallout4);

    // A big-endian file is Skyrim whatever its game id says.
    let mut w = start(true, 4, &["Foo", "None"]);
    w.u8(0);
    w.u16(0);
    w.u16(0);
    let pex = parse(&w.buf).expect("a Skyrim file with no objects parses");
    assert_eq!(pex.script_type, ScriptType::Skyrim);
    assert_eq!(pex.header.game_id, 4);
    assert!(pex.main_object().is_none());
}

// ---- the string budget (#4317) -----------------------------------------

/// A file with `refs` var-args that each name one 65 535-byte string.
fn amplifying_calls(refs: usize) -> Vec<u8> {
    let big = "x".repeat(65_535);
    let mut w = start(
        false,
        2,
        &["Foo", "ObjectReference", "", "None", "F", "::t", &big],
    );
    w.u8(0);
    w.u16(0);
    w.u16(1);
    w.sidx("Foo");
    w.u32(0);
    w.sidx("ObjectReference");
    w.sidx("");
    w.u8(0);
    w.u32(0);
    w.sidx("");
    w.u16(0);
    w.u16(0);
    w.u16(0);
    w.u16(1);
    w.sidx("");
    w.u16(1);
    w.sidx("F");
    w.sidx("None");
    w.sidx("");
    w.u32(0);
    w.u8(0);
    w.u16(0);
    w.u16(0);
    w.u16(1);
    call_head(&mut w);
    int(&mut w, refs as i32);
    for _ in 0..refs {
        w.u8(2);
        w.sidx(&big);
    }
    w.buf
}

#[test]
fn string_copies_through_operands_are_budgeted() {
    // 300 x 65 535 bytes is about 19.7 MB from a ~65 KB file.
    let bytes = amplifying_calls(300);
    assert!(bytes.len() < 70_000);
    let budget = string_byte_budget(bytes.len());
    assert!(300 * 65_535 > budget);
    assert_eq!(
        parse(&bytes).unwrap_err(),
        PexError::StringBudgetExceeded { budget }
    );
}

#[test]
fn string_copies_under_the_budget_are_allowed() {
    let bytes = amplifying_calls(200);
    let budget = string_byte_budget(bytes.len());
    assert!(200 * 65_535 < budget);
    let pex = parse(&bytes).expect("under budget");
    assert_eq!(first_instruction(&pex).var_args.len(), 200);
}

// ---- every opcode, every prefix, every corrupted byte --------------------

/// One instruction per opcode, with operand tags cycling through all six
/// kinds, and every var-arg opcode carrying a few var-args.
fn every_opcode(be: bool) -> Vec<u8> {
    let mut w = start(be, 2, &TABLE);
    w.u8(0);
    w.u16(0);
    w.u16(1);
    w.sidx("Foo");
    w.u32(0);
    w.sidx("ObjectReference");
    w.sidx("");
    if !be {
        w.u8(0); // const flag: every dialect but Skyrim
    }
    w.u32(0);
    w.sidx("");
    if !be {
        w.u16(0); // struct infos: every dialect but Skyrim
    }
    w.u16(0); // variables
    w.u16(0); // properties
    w.u16(1);
    w.sidx("");
    w.u16(1);
    w.sidx("F");
    w.sidx("None");
    w.sidx("");
    w.u32(0);
    w.u8(0);
    w.u16(0);
    w.u16(0);
    w.u16(u16::from(MAX_OPCODE));
    let value = |w: &mut PexWriter, k: usize| match k % 6 {
        0 => w.u8(0),
        1 => ident(w, "::t"),
        2 => {
            w.u8(2);
            w.sidx("F");
        }
        3 => int(w, k as i32),
        4 => {
            w.u8(4);
            w.u32(1.25f32.to_bits());
        }
        _ => {
            w.u8(5);
            w.u8(1);
        }
    };
    for byte in 0..MAX_OPCODE {
        let op = OpCode::from_u8(byte).unwrap();
        w.u8(byte);
        for k in 0..op.arg_count() {
            value(&mut w, k + usize::from(byte));
        }
        if op.has_varargs() {
            int(&mut w, 3);
            for k in 0..3 {
                value(&mut w, k);
            }
        }
    }
    w.buf
}

#[test]
fn every_opcode_reads_exactly_its_operands() {
    for be in [false, true] {
        let pex = parse(&every_opcode(be)).expect("parses");
        let f = &pex.main_object().unwrap().states[0].functions[0];
        assert_eq!(f.instructions.len(), usize::from(MAX_OPCODE));
        for (byte, ins) in f.instructions.iter().enumerate() {
            assert_eq!(ins.op as usize, byte);
            assert_eq!(ins.args.len(), ins.op.arg_count(), "{}", ins.op.name());
            assert_eq!(
                ins.var_args.len(),
                if ins.op.has_varargs() { 3 } else { 0 },
                "{}",
                ins.op.name()
            );
        }
    }
}

#[test]
fn every_prefix_of_the_every_opcode_file_is_rejected() {
    for be in [false, true] {
        let full = every_opcode(be);
        for cut in 0..full.len() {
            assert!(parse(&full[..cut]).is_err(), "be={be}: {cut}-byte prefix");
        }
    }
}

#[test]
fn corrupting_any_byte_never_panics() {
    for be in [false, true] {
        let full = every_opcode(be);
        for at in 0..full.len() {
            for replacement in [0x00, 0x01, 0x7F, 0x80, 0xFF] {
                let mut bytes = full.clone();
                bytes[at] = replacement;
                let _ = parse(&bytes);
            }
        }
    }
}
