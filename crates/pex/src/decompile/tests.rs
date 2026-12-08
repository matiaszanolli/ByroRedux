//! Requirement tests for the decompiler (R1, R3-R10 of the clean-room brief),
//! driven through the public API (`parse`, `decompile_script`) with
//! hand-built `.pex` bytes.

use std::time::{Duration, Instant};

use byroredux_papyrus::ast::{
    BinaryOp, Expr, FunctionFlags, PropertyFlags, Script, ScriptFlags, ScriptItem, StateItem, Stmt,
    Type,
};
use byroredux_papyrus::span::Spanned;

use super::{DecompileError, decompile_script};
use crate::test_support::PexWriter;
use crate::{OpCode, parse, property_flag};

// ── a small declarative `.pex` builder ───────────────────────────────

#[derive(Clone)]
enum V {
    None,
    Id(String),
    Str(String),
    Int(i32),
    Float(f32),
    Bool(bool),
}

fn id(s: &str) -> V {
    V::Id(s.to_string())
}
fn int(i: i32) -> V {
    V::Int(i)
}

struct Ins {
    op: OpCode,
    args: Vec<V>,
    var_args: Vec<V>,
}

fn ins(op: OpCode, args: Vec<V>) -> Ins {
    Ins {
        op,
        args,
        var_args: Vec::new(),
    }
}

fn call(op: OpCode, args: Vec<V>, var_args: Vec<V>) -> Ins {
    Ins { op, args, var_args }
}

#[derive(Default)]
struct Func {
    name: String,
    ret: String,
    user_flags: u32,
    flags: u8,
    params: Vec<(String, String)>,
    locals: Vec<(String, String)>,
    code: Vec<Ins>,
}

fn func(name: &str, code: Vec<Ins>) -> Func {
    Func {
        name: name.to_string(),
        ret: "None".to_string(),
        code,
        ..Func::default()
    }
}

impl Func {
    fn local(mut self, name: &str, ty: &str) -> Self {
        self.locals.push((name.to_string(), ty.to_string()));
        self
    }
    fn param(mut self, name: &str, ty: &str) -> Self {
        self.params.push((name.to_string(), ty.to_string()));
        self
    }
    fn returns(mut self, ty: &str) -> Self {
        self.ret = ty.to_string();
        self
    }
}

struct Var {
    name: String,
    ty: String,
    user_flags: u32,
    default: V,
    konst: u8,
}

struct Prop {
    name: String,
    ty: String,
    user_flags: u32,
    flags: u8,
    auto_var: Option<String>,
    get: Option<Func>,
    set: Option<Func>,
}

struct State {
    name: String,
    funcs: Vec<Func>,
}

struct Spec {
    user_flags: Vec<(String, u8)>,
    name: String,
    parent: String,
    auto_state: String,
    user_flag_mask: u32,
    konst: u8,
    vars: Vec<Var>,
    props: Vec<Prop>,
    states: Vec<State>,
}

impl Spec {
    fn new() -> Self {
        Spec {
            user_flags: Vec::new(),
            name: "Foo".to_string(),
            parent: "ObjectReference".to_string(),
            auto_state: String::new(),
            user_flag_mask: 0,
            konst: 0,
            vars: Vec::new(),
            props: Vec::new(),
            states: Vec::new(),
        }
    }

    /// One script with the given functions in the empty default state.
    fn with(funcs: Vec<Func>) -> Self {
        let mut s = Spec::new();
        s.states.push(State {
            name: String::new(),
            funcs,
        });
        s
    }
}

fn put_value(w: &mut PexWriter, v: &V) {
    match v {
        V::None => w.u8(0),
        V::Id(s) => {
            w.u8(1);
            w.sidx(s);
        }
        V::Str(s) => {
            w.u8(2);
            w.sidx(s);
        }
        V::Int(i) => {
            w.u8(3);
            w.u32(*i as u32);
        }
        V::Float(f) => {
            w.u8(4);
            w.u32(f.to_bits());
        }
        V::Bool(b) => {
            w.u8(5);
            w.u8(u8::from(*b));
        }
    }
}

fn put_function(w: &mut PexWriter, f: &Func) {
    w.sidx(&f.ret);
    w.sidx("");
    w.u32(f.user_flags);
    w.u8(f.flags);
    for list in [&f.params, &f.locals] {
        w.u16(list.len() as u16);
        for (n, t) in list {
            w.sidx(n);
            w.sidx(t);
        }
    }
    w.u16(f.code.len() as u16);
    for i in &f.code {
        w.u8(i.op as u8);
        for a in &i.args {
            put_value(w, a);
        }
        if i.op.has_varargs() {
            put_value(w, &V::Int(i.var_args.len() as i32));
            for a in &i.var_args {
                put_value(w, a);
            }
        }
    }
}

/// Serialise to a Fallout 4 dialect `.pex`.
fn build(spec: &Spec) -> Vec<u8> {
    // The string table precedes everything that refers to it, so the body is
    // written first (interning as it goes) and the file assembled after.
    let mut b = PexWriter::new();
    b.sidx(&spec.name);
    b.u32(0);
    b.sidx(&spec.parent);
    b.sidx("");
    b.u8(spec.konst);
    b.u32(spec.user_flag_mask);
    b.sidx(&spec.auto_state);
    b.u16(0); // struct infos
    b.u16(spec.vars.len() as u16);
    for v in &spec.vars {
        b.sidx(&v.name);
        b.sidx(&v.ty);
        b.u32(v.user_flags);
        put_value(&mut b, &v.default);
        b.u8(v.konst);
    }
    b.u16(spec.props.len() as u16);
    for p in &spec.props {
        b.sidx(&p.name);
        b.sidx(&p.ty);
        b.sidx("");
        b.u32(p.user_flags);
        b.u8(p.flags);
        if let Some(a) = &p.auto_var {
            b.sidx(a);
        }
        if let Some(f) = &p.get {
            put_function(&mut b, f);
        }
        if let Some(f) = &p.set {
            put_function(&mut b, f);
        }
    }
    b.u16(spec.states.len() as u16);
    for s in &spec.states {
        b.sidx(&s.name);
        b.u16(s.funcs.len() as u16);
        for f in &s.funcs {
            b.sidx(&f.name);
            put_function(&mut b, f);
        }
    }
    let flag_names: Vec<_> = spec
        .user_flags
        .iter()
        .map(|(n, i)| (b.intern(n), *i))
        .collect();

    let mut w = PexWriter::new();
    w.magic(0xFA57_C0DE);
    w.u8(3);
    w.u8(2);
    w.u16(0);
    w.i64(0);
    w.string("Foo.psc");
    w.string("user");
    w.string("computer");
    w.u16(b.strings.len() as u16);
    for s in &b.strings {
        w.string(s);
    }
    w.u8(0); // no debug info
    w.u16(flag_names.len() as u16);
    for (n, i) in flag_names {
        w.u16(n);
        w.u8(i);
    }
    w.u16(1);
    w.buf.extend_from_slice(&b.buf);
    w.buf
}

fn run(spec: &Spec) -> Result<Script, DecompileError> {
    let pex = parse(&build(spec)).expect("the hand-built file parses");
    decompile_script(&pex)
}

fn ok(spec: &Spec) -> Script {
    run(spec).expect("decompiles")
}

/// The body of the one function of `spec`, whatever its item kind.
fn body_of(script: &Script) -> &[Spanned<Stmt>] {
    for item in &script.body {
        match &item.node {
            ScriptItem::Function(f) => return &f.body,
            ScriptItem::Event(e) => return &e.body,
            _ => {}
        }
    }
    panic!("no function in {script:?}");
}

/// The statements of a function without its local declarations.
fn stmts_of(script: &Script) -> Vec<&Stmt> {
    body_of(script)
        .iter()
        .map(|s| &s.node)
        .filter(|s| !matches!(s, Stmt::VarDecl(_)))
        .collect()
}

fn run_on_small_stack<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> T {
    std::thread::Builder::new()
        .stack_size(2 * 1024 * 1024)
        .spawn(f)
        .expect("spawn")
        .join()
        .expect("no panic, no stack overflow")
}

// ── R1 / R5: malformed jumps and operands are errors ─────────────────

#[test]
fn r5_jump_out_of_range_is_an_error() {
    for offset in [5, -2, i32::MAX, i32::MIN] {
        let f = func("Run", vec![ins(OpCode::Jmp, vec![int(offset)])]);
        let err = run(&Spec::with(vec![f])).expect_err("out of range");
        assert!(
            matches!(err, DecompileError::JumpOutOfRange { ip: 0, .. }),
            "offset {offset}: {err:?}"
        );
    }
    // The end of the function itself is a valid target.
    let f = func("Run", vec![ins(OpCode::Jmp, vec![int(1)])]);
    assert!(run(&Spec::with(vec![f])).is_ok());
}

#[test]
fn r5_conditional_jump_out_of_range_is_an_error() {
    let f = func("Run", vec![ins(OpCode::JmpF, vec![id("b"), int(40)])]).local("b", "Bool");
    assert!(matches!(
        run(&Spec::with(vec![f])),
        Err(DecompileError::JumpOutOfRange { ip: 0, .. })
    ));
}

#[test]
fn r5_jump_offset_must_be_an_integer() {
    let f = func("Run", vec![ins(OpCode::Jmp, vec![V::Str("x".into())])]);
    assert_eq!(
        run(&Spec::with(vec![f])).unwrap_err(),
        DecompileError::BadJumpOffset { ip: 0 }
    );
    let f = func("Run", vec![ins(OpCode::JmpT, vec![id("b"), V::Float(1.0)])]).local("b", "Bool");
    assert_eq!(
        run(&Spec::with(vec![f])).unwrap_err(),
        DecompileError::BadJumpOffset { ip: 0 }
    );
}

#[test]
fn r5_jump_condition_must_be_a_value() {
    for cond in [V::None, V::Float(1.0), V::Str("s".into())] {
        let f = func("Run", vec![ins(OpCode::JmpF, vec![cond, int(1)])]);
        assert_eq!(
            run(&Spec::with(vec![f])).unwrap_err(),
            DecompileError::BadJumpCondition { ip: 0 }
        );
    }
}

#[test]
fn r5_destination_operands_must_be_identifiers() {
    let f = func("Run", vec![ins(OpCode::Assign, vec![int(1), int(2)])]);
    assert_eq!(
        run(&Spec::with(vec![f])).unwrap_err(),
        DecompileError::ExpectedIdentifier { ip: 0 }
    );
    let f = func(
        "Run",
        vec![ins(OpCode::IAdd, vec![V::Bool(true), int(1), int(2)])],
    );
    assert_eq!(
        run(&Spec::with(vec![f])).unwrap_err(),
        DecompileError::ExpectedIdentifier { ip: 0 }
    );
    let f = func(
        "Run",
        vec![call(
            OpCode::CallMethod,
            vec![V::Int(3), id("self"), id("r")],
            vec![],
        )],
    );
    assert!(run(&Spec::with(vec![f])).is_err());
}

#[test]
fn r1_a_file_with_no_object_is_an_error() {
    let mut pex = parse(&build(&Spec::new())).unwrap();
    pex.objects.clear();
    assert_eq!(
        decompile_script(&pex).unwrap_err(),
        DecompileError::EmptyPex
    );
}

/// A small deterministic generator for the fuzz-style tests.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

fn random_function(rng: &mut Rng, len: usize) -> Func {
    const NAMES: [&str; 8] = [
        "::temp0",
        "::temp1",
        "::temp2",
        "a",
        "b",
        "::NoneVar",
        "self",
        "::mangled_x_1",
    ];
    const OPS: [OpCode; 22] = [
        OpCode::Nop,
        OpCode::IAdd,
        OpCode::Not,
        OpCode::Assign,
        OpCode::Cast,
        OpCode::CmpEq,
        OpCode::CmpLt,
        OpCode::Jmp,
        OpCode::JmpT,
        OpCode::JmpF,
        OpCode::JmpT,
        OpCode::JmpF,
        OpCode::CallMethod,
        OpCode::CallStatic,
        OpCode::Return,
        OpCode::PropGet,
        OpCode::ArrayLength,
        OpCode::ArrayGetElement,
        OpCode::ArrayFindElement,
        OpCode::StructGet,
        OpCode::Is,
        OpCode::StrCat,
    ];
    let mut code = Vec::new();
    for _ in 0..len {
        let op = OPS[rng.below(OPS.len())];
        let operand = |rng: &mut Rng| -> V {
            match rng.below(6) {
                0 => V::Int(rng.below(5) as i32 - 1),
                1 => V::Bool(rng.below(2) == 0),
                2 => V::None,
                _ => id(NAMES[rng.below(NAMES.len())]),
            }
        };
        let args = (0..op.arg_count())
            .map(|k| {
                let jump = matches!(op, OpCode::Jmp) && k == 0
                    || matches!(op, OpCode::JmpT | OpCode::JmpF) && k == 1;
                if jump {
                    int(rng.below(2 * len + 1) as i32 - len as i32)
                } else if rng.below(4) != 0 {
                    id(NAMES[rng.below(NAMES.len())])
                } else {
                    operand(rng)
                }
            })
            .collect();
        let var_args = if op.has_varargs() {
            (0..rng.below(3)).map(|_| operand(rng)).collect()
        } else {
            Vec::new()
        };
        code.push(Ins { op, args, var_args });
    }
    func("Run", code)
        .local("::temp0", "Int")
        .local("::temp1", "Bool")
        .local("::temp2", "Float")
        .local("a", "Int")
        .local("b", "Bool")
}

#[test]
fn r1_random_bytecode_never_panics_or_hangs() {
    run_on_small_stack(|| {
        let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
        let start = Instant::now();
        let (mut passed, mut failed) = (0, 0);
        for round in 0..1500 {
            let len = 1 + rng.below(60);
            let spec = Spec::with(vec![random_function(&mut rng, len)]);
            match run(&spec) {
                Ok(_) => passed += 1,
                Err(_) => failed += 1,
            }
            assert!(
                start.elapsed() < Duration::from_secs(60),
                "round {round} took too long"
            );
        }
        assert!(passed > 0 && failed > 0, "{passed} ok / {failed} err");
    });
}

#[test]
fn r1_corrupting_any_byte_never_panics() {
    let mut spec = Spec::with(vec![
        func(
            "Run",
            vec![
                ins(OpCode::IAdd, vec![id("::temp0"), id("a"), int(1)]),
                ins(OpCode::JmpF, vec![id("b"), int(3)]),
                ins(OpCode::Assign, vec![id("a"), id("::temp0")]),
                ins(OpCode::Jmp, vec![int(1)]),
                ins(OpCode::Return, vec![id("a")]),
            ],
        )
        .param("b", "Bool")
        .local("::temp0", "Int")
        .local("a", "Int")
        .returns("Int"),
    ]);
    spec.vars.push(Var {
        name: "v".into(),
        ty: "Int".into(),
        user_flags: 0,
        default: int(1),
        konst: 0,
    });
    let bytes = build(&spec);
    for at in 0..bytes.len() {
        for byte in [0u8, 0xFF, 0x7F, 0x80] {
            let mut copy = bytes.clone();
            copy[at] = byte;
            if let Ok(pex) = parse(&copy) {
                let _ = decompile_script(&pex);
            }
        }
    }
}

// ── R3 / R4: depth and cost ──────────────────────────────────────────

const MAX_INSTRUCTIONS: usize = 65_535;

type Shape = (&'static str, fn(usize) -> Func);

/// Two temporaries used in turn, each feeding the next:
/// `::tempA = a + 1; ::tempB = ::tempA + 1; ::tempA = ::tempB + 1; ...`.
/// A file holds at most 65 535 distinct strings, so the names repeat.
fn temp_name(k: usize) -> String {
    format!("::temp{}", k % 2)
}

fn temp_chain(n: usize) -> Func {
    let mut code = Vec::with_capacity(n + 1);
    let mut f = func("Run", Vec::new())
        .returns("Int")
        .param("a", "Int")
        .local("::temp0", "Int")
        .local("::temp1", "Int");
    for k in 0..n {
        let src = if k == 0 {
            id("a")
        } else {
            id(&temp_name(k - 1))
        };
        code.push(ins(OpCode::IAdd, vec![id(&temp_name(k)), src, int(1)]));
    }
    code.push(ins(OpCode::Return, vec![id(&temp_name(n - 1))]));
    f.code = code;
    f
}

fn is_depth_error(e: &DecompileError) -> bool {
    matches!(
        e,
        DecompileError::ExpressionTooDeep { .. } | DecompileError::RecursionLimit { .. }
    )
}

#[test]
fn r3_a_temp_chain_of_max_length_is_an_error_not_a_stack_overflow() {
    run_on_small_stack(|| {
        let spec = Spec::with(vec![temp_chain(MAX_INSTRUCTIONS - 1)]);
        let pex = parse(&build(&spec)).unwrap();
        let start = Instant::now();
        let result = decompile_script(&pex);
        let err = result.expect_err("far too deep");
        assert!(is_depth_error(&err), "{err:?}");
        // Printing and dropping the outcome must not recurse either.
        let _ = format!("{err:?}");
        assert!(start.elapsed() < Duration::from_secs(10));
    });
}

#[test]
fn r3_shorter_chains_decompile_and_drop_on_a_small_stack() {
    run_on_small_stack(|| {
        for n in [1, 10, 100] {
            let script = ok(&Spec::with(vec![temp_chain(n)]));
            let _ = format!("{script:?}");
        }
    });
}

/// `d` nested `if`s: `jmpf b` × d, one statement, `jmp +1` × d.
fn nested_ifs(d: usize) -> Func {
    let mut code = Vec::new();
    for i in 0..d {
        // The closing jump of level i is at d + 1 + (d - 1 - i); the branch
        // lands just after it.
        let target = d + 1 + (d - 1 - i) + 1;
        code.push(ins(OpCode::JmpF, vec![id("b"), int((target - i) as i32)]));
    }
    code.push(ins(OpCode::Assign, vec![id("a"), int(1)]));
    for _ in 0..d {
        code.push(ins(OpCode::Jmp, vec![int(1)]));
    }
    func("Run", code).param("b", "Bool").local("a", "Int")
}

#[test]
fn r3_deeply_nested_blocks_are_an_error_not_a_stack_overflow() {
    run_on_small_stack(|| {
        for d in [100, 1_000, 20_000, 32_000] {
            let spec = Spec::with(vec![nested_ifs(d)]);
            let result = run(&spec);
            if d >= 1_000 {
                let err = result.expect_err("nesting this deep is refused");
                assert!(is_depth_error(&err), "depth {d}: {err:?}");
            } else {
                drop(result);
            }
        }
    });
}

/// `d` nested loops.
fn nested_whiles(d: usize) -> Func {
    let mut code = Vec::new();
    for i in 0..d {
        // header i at i; closing jmp of loop i at 2d - i ... lands after it
        let close = 2 * d - i;
        code.push(ins(
            OpCode::JmpF,
            vec![id("b"), int((close + 1 - i) as i32)],
        ));
    }
    code.push(ins(OpCode::Assign, vec![id("a"), int(1)]));
    for i in (0..d).rev() {
        let at = 2 * d - i;
        code.push(ins(OpCode::Jmp, vec![int(i as i32 - at as i32)]));
    }
    func("Run", code).param("b", "Bool").local("a", "Int")
}

#[test]
fn r3_deeply_nested_loops_are_an_error_not_a_stack_overflow() {
    run_on_small_stack(|| {
        for d in [10, 1_000, 20_000] {
            let result = run(&Spec::with(vec![nested_whiles(d)]));
            if d >= 1_000 {
                assert!(is_depth_error(&result.expect_err("too deep")));
            } else {
                drop(result);
            }
        }
    });
}

/// `d` nested calls: `::t(k) = ::t(k-1).f()`.
fn call_chain(d: usize) -> Func {
    let mut f = func("Run", Vec::new())
        .returns("Int")
        .local("::temp0", "Int")
        .local("::temp1", "Int");
    for k in 0..d {
        let obj = if k == 0 {
            id("self")
        } else {
            id(&temp_name(k - 1))
        };
        f.code.push(call(
            OpCode::CallMethod,
            vec![id("f"), obj, id(&temp_name(k))],
            vec![],
        ));
    }
    f.code
        .push(ins(OpCode::Return, vec![id(&temp_name(d - 1))]));
    f
}

#[test]
fn r3_long_call_chains_are_an_error_not_a_stack_overflow() {
    run_on_small_stack(|| {
        let result = run(&Spec::with(vec![call_chain(MAX_INSTRUCTIONS - 1)]));
        assert!(is_depth_error(&result.expect_err("too deep")));
    });
}

/// `n` separate statements.
fn flat(n: usize) -> Func {
    let mut f = func("Run", Vec::new()).local("a", "Int");
    for k in 0..n {
        f.code
            .push(ins(OpCode::Assign, vec![id("a"), int(k as i32)]));
    }
    f
}

/// `n / 3` sequential `if`s over one variable.
fn sequential_ifs(n: usize) -> Func {
    let mut f = func("Run", Vec::new()).param("b", "Bool").local("a", "Int");
    for k in 0..n / 3 {
        f.code.push(ins(OpCode::JmpF, vec![id("b"), int(3)]));
        f.code
            .push(ins(OpCode::Assign, vec![id("a"), int(k as i32)]));
        f.code.push(ins(OpCode::Jmp, vec![int(1)]));
    }
    f
}

/// `n / 3` sequential short-circuit merges into one temporary.
fn sequential_merges(n: usize) -> Func {
    let mut f = func("Run", Vec::new())
        .param("a", "Bool")
        .param("b", "Bool")
        .local("::temp0", "Bool")
        .local("::temp1", "Bool");
    for k in 0..n / 4 {
        let t = format!("::temp{}", k % 2);
        f.code.push(ins(OpCode::Cast, vec![id(&t), id("a")]));
        f.code.push(ins(OpCode::JmpF, vec![id(&t), int(2)]));
        f.code.push(ins(OpCode::Cast, vec![id(&t), id("b")]));
        f.code.push(ins(OpCode::Assign, vec![id("a"), id(&t)]));
    }
    f
}

/// Many temporaries, each defined once and read once much later.
fn far_reads(n: usize) -> Func {
    let half = n / 2;
    let mut f = func("Run", Vec::new()).param("a", "Int").local("x", "Int");
    for k in 0..half {
        let t = format!("::temp{k}");
        f.code.push(call(
            OpCode::CallMethod,
            vec![id("f"), id("self"), id(&t)],
            vec![id("a")],
        ));
        f.locals.push((t, "Int".into()));
    }
    for k in (0..half).rev() {
        f.code.push(ins(
            OpCode::Assign,
            vec![id("x"), id(&format!("::temp{k}"))],
        ));
    }
    f
}

/// Every instruction mentions the same few names.
fn hot_names(n: usize) -> Func {
    let mut f = func("Run", Vec::new())
        .param("a", "Int")
        .local("::temp0", "Int")
        .local("::temp1", "Int");
    for _ in 0..n / 2 {
        f.code
            .push(ins(OpCode::IAdd, vec![id("::temp0"), id("a"), int(1)]));
        f.code
            .push(ins(OpCode::Assign, vec![id("a"), id("::temp0")]));
    }
    f
}

/// A ladder of conditional jumps that all land on the same far target.
fn shared_target(n: usize) -> Func {
    let mut f = func("Run", Vec::new()).param("b", "Bool").local("a", "Int");
    for k in 0..n - 1 {
        f.code
            .push(ins(OpCode::JmpT, vec![id("b"), int((n - 1 - k) as i32)]));
    }
    f.code.push(ins(OpCode::Return, vec![V::None]));
    f
}

/// A flat run of loops, one after another.
fn sequential_loops(n: usize) -> Func {
    let mut f = func("Run", Vec::new()).param("b", "Bool").local("a", "Int");
    for _ in 0..n / 3 {
        f.code.push(ins(OpCode::JmpF, vec![id("b"), int(3)]));
        f.code.push(ins(OpCode::Assign, vec![id("a"), int(1)]));
        f.code.push(ins(OpCode::Jmp, vec![int(-2)]));
    }
    f
}

/// `d` nested `if`s whose conditions are compiler temporaries, with merges
/// (`&&`) in the conditions; depth stays inside the block limit.
fn nested_temp_ifs(d: usize) -> Func {
    let mut code = Vec::new();
    // Each level is `cast t b; jmpf t 2; cast t b; jmpf t X` (an `&&`
    // condition) followed by its body.
    let level = 4;
    for i in 0..d {
        let at = i * level;
        code.push(ins(OpCode::Cast, vec![id("::temp0"), id("b")]));
        code.push(ins(OpCode::JmpF, vec![id("::temp0"), int(2)]));
        code.push(ins(OpCode::Cast, vec![id("::temp0"), id("b")]));
        let close = d * level + 1 + (d - 1 - i);
        code.push(ins(
            OpCode::JmpF,
            vec![id("::temp0"), int((close + 1 - (at + 3)) as i32)],
        ));
    }
    code.push(ins(OpCode::Assign, vec![id("a"), int(1)]));
    for _ in 0..d {
        code.push(ins(OpCode::Jmp, vec![int(1)]));
    }
    func("Run", code)
        .param("b", "Bool")
        .local("::temp0", "Bool")
        .local("a", "Int")
}

#[test]
fn r4_nesting_inside_the_limit_is_not_exponential() {
    let start = Instant::now();
    for d in [10, 40, 100, 120] {
        assert!(
            run(&Spec::with(vec![nested_temp_ifs(d)])).is_ok(),
            "depth {d}"
        );
        assert!(run(&Spec::with(vec![nested_ifs(d)])).is_ok(), "depth {d}");
        assert!(
            run(&Spec::with(vec![nested_whiles(d)])).is_ok(),
            "depth {d}"
        );
    }
    assert!(
        start.elapsed() < Duration::from_secs(5),
        "{:?}",
        start.elapsed()
    );
}

#[test]
fn r4_large_functions_cost_near_linear_time() {
    let shapes: [Shape; 7] = [
        ("flat", flat),
        ("sequential ifs", sequential_ifs),
        ("sequential merges", sequential_merges),
        ("far reads", far_reads),
        ("hot names", hot_names),
        ("shared target", shared_target),
        ("sequential loops", sequential_loops),
    ];
    for (name, make) in shapes {
        let big = build(&Spec::with(vec![make(MAX_INSTRUCTIONS - 1)]));
        let pex = parse(&big).unwrap();
        let start = Instant::now();
        let result = run_on_small_stack(move || decompile_script(&pex).map(|_| ()));
        let took = start.elapsed();
        // A debug build, on a loaded machine: quadratic behaviour would be
        // minutes, so this bound is generous but still decisive.
        assert!(
            took < Duration::from_secs(8),
            "{name}: {took:?} ({result:?})"
        );
        eprintln!(
            "{name}: {took:?} {}",
            if result.is_ok() { "ok" } else { "err" }
        );
    }
}

/// #7845 — functions and script variables are independent counts, so a symbol
/// map rebuilt per function was their product.
#[test]
fn r4_many_functions_over_many_variables_cost_near_linear_time() {
    const N: usize = 16_000;
    let funcs = (0..N)
        .map(|i| func(&format!("F{i}"), vec![ins(OpCode::Return, vec![V::None])]))
        .collect();
    let mut spec = Spec::with(funcs);
    spec.vars = (0..N)
        .map(|i| Var {
            name: format!("::v{i}_var"),
            ty: "Int".to_string(),
            user_flags: 0,
            default: V::None,
            konst: 0,
        })
        .collect();
    assert_decompiles_quickly(&spec);
}

/// #7845 — many `&&` merges whose results are all read by one long call: each
/// merge rescanned that call's operand list.
#[test]
fn r4_merges_read_by_one_long_call_cost_near_linear_time() {
    const MERGES: usize = 16_000;
    let temp = |i: usize| format!("::temp{i}");
    let mut code = Vec::new();
    for i in 0..MERGES {
        code.push(ins(OpCode::CmpEq, vec![id(&temp(i)), int(1), int(2)]));
        code.push(ins(OpCode::JmpF, vec![id(&temp(i)), int(2)]));
        code.push(ins(OpCode::CmpEq, vec![id(&temp(i)), int(3), int(4)]));
    }
    let mut var_args = vec![int(0); 800_000];
    var_args.extend((0..MERGES).map(|i| id(&temp(i))));
    code.push(call(OpCode::CallStatic, vec![id("Debug"), id("Trace"), id("::nonevar")], var_args));
    let mut run = func("Run", code);
    for i in 0..MERGES {
        run = run.local(&temp(i), "Bool");
    }
    assert_decompiles_quickly(&Spec::with(vec![run]));
}

/// A debug build on a loaded machine: the quadratic paths took far longer, so
/// the bound is generous but still decisive.
fn assert_decompiles_quickly(spec: &Spec) {
    let pex = parse(&build(spec)).unwrap();
    let start = Instant::now();
    run_on_small_stack(move || decompile_script(&pex).map(|_| ())).unwrap();
    let took = start.elapsed();
    eprintln!("{took:?}");
    assert!(took < Duration::from_secs(8), "{took:?}");
}

// ── R6: case-insensitive states ──────────────────────────────────────

fn state_items(script: &Script) -> Vec<(&str, bool)> {
    script
        .body
        .iter()
        .filter_map(|i| match &i.node {
            ScriptItem::State(s) => Some((s.name.node.0.as_str(), s.is_auto)),
            _ => None,
        })
        .collect()
}

fn state(name: &str) -> State {
    State {
        name: name.to_string(),
        funcs: vec![func("Run", vec![])],
    }
}

#[test]
fn r6_the_auto_state_is_found_case_insensitively() {
    let mut spec = Spec::new();
    spec.auto_state = "WAITING".into();
    spec.states = vec![state("Busy"), state("Waiting")];
    assert_eq!(
        state_items(&ok(&spec)),
        [("Busy", false), ("Waiting", true)]
    );
}

#[test]
fn r6_states_that_differ_only_in_case_are_not_both_auto() {
    let mut spec = Spec::new();
    spec.auto_state = "idle".into();
    spec.states = vec![state("Idle"), state("IDLE"), state("idle")];
    let script = ok(&spec);
    let items = state_items(&script);
    assert_eq!(items.len(), 3);
    assert_eq!(
        items.iter().filter(|(_, auto)| *auto).count(),
        1,
        "{items:?}"
    );
}

#[test]
fn r6_no_auto_state_name_means_no_auto_state() {
    let mut spec = Spec::new();
    spec.states = vec![state("A"), state("B")];
    assert!(state_items(&ok(&spec)).iter().all(|(_, auto)| !auto));
}

#[test]
fn r6_the_empty_state_is_script_scope_and_never_a_state_item() {
    let mut spec = Spec::new();
    spec.auto_state = "Busy".into();
    spec.states = vec![
        State {
            name: String::new(),
            funcs: vec![func("Top", vec![])],
        },
        state("Busy"),
    ];
    let script = ok(&spec);
    assert_eq!(state_items(&script), [("Busy", true)]);
    assert!(
        script
            .body
            .iter()
            .any(|i| matches!(&i.node, ScriptItem::Function(f) if f.name.node.0 == "Top"))
    );
}

#[test]
fn r6_identifiers_match_case_insensitively_in_temporaries() {
    // `::TEMP0` written, `::temp0` read: one temporary.
    let f = func(
        "Run",
        vec![
            ins(OpCode::IAdd, vec![id("::TEMP0"), id("a"), int(1)]),
            ins(OpCode::Return, vec![id("::temp0")]),
        ],
    )
    .param("a", "Int")
    .local("::TEMP0", "Int")
    .returns("Int");
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    assert_eq!(stmts.len(), 1, "{stmts:?}");
    let Stmt::Return(Some(e)) = stmts[0] else {
        panic!("{stmts:?}");
    };
    assert!(matches!(
        &e.node,
        Expr::BinaryOp {
            op: BinaryOp::Add,
            ..
        }
    ));
}

// ── R7: loops that rewrite their own condition ───────────────────────

#[test]
fn r7_a_while_whose_body_writes_the_condition_variable_stays_a_loop() {
    // while (b) { b = Self.Next() }
    let f = func(
        "Run",
        vec![
            ins(OpCode::JmpF, vec![id("b"), int(3)]),
            call(
                OpCode::CallMethod,
                vec![id("Next"), id("self"), id("b")],
                vec![],
            ),
            ins(OpCode::Jmp, vec![int(-2)]),
            ins(OpCode::Return, vec![V::None]),
        ],
    )
    .param("b", "Bool");
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    let Stmt::While { condition, body } = stmts[0] else {
        panic!("expected a loop: {stmts:?}");
    };
    assert!(matches!(&condition.node, Expr::Ident(i) if i.0 == "b"));
    assert_eq!(body.len(), 1);
    assert!(matches!(&body[0].node, Stmt::Assign { target, .. }
        if matches!(&target.node, Expr::Ident(i) if i.0 == "b")));
}

#[test]
fn r7_a_counting_loop_keeps_its_one_statement_body() {
    // while (i < 10) { i += 1 }
    let f = func(
        "Run",
        vec![
            ins(OpCode::Assign, vec![id("i"), int(0)]),
            ins(OpCode::CmpLt, vec![id("::temp0"), id("i"), int(10)]),
            ins(OpCode::JmpF, vec![id("::temp0"), int(3)]),
            ins(OpCode::IAdd, vec![id("i"), id("i"), int(1)]),
            ins(OpCode::Jmp, vec![int(-3)]),
            ins(OpCode::Return, vec![V::None]),
        ],
    )
    .local("::temp0", "Bool")
    .local("i", "Int");
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    let Some(Stmt::While { condition, body }) =
        stmts.iter().find(|s| matches!(s, Stmt::While { .. }))
    else {
        panic!("expected a loop: {stmts:?}");
    };
    assert!(matches!(
        &condition.node,
        Expr::BinaryOp {
            op: BinaryOp::Lt,
            ..
        }
    ));
    assert_eq!(body.len(), 1, "{body:?}");
}

#[test]
fn r7_a_conditional_block_keeps_all_its_statements() {
    // if (b) { a = 1; a = 2; a = 3 }
    let f = func(
        "Run",
        vec![
            ins(OpCode::JmpF, vec![id("b"), int(5)]),
            ins(OpCode::Assign, vec![id("a"), int(1)]),
            ins(OpCode::Assign, vec![id("a"), int(2)]),
            ins(OpCode::Assign, vec![id("a"), int(3)]),
            ins(OpCode::Jmp, vec![int(1)]),
            ins(OpCode::Return, vec![V::None]),
        ],
    )
    .param("b", "Bool")
    .local("a", "Int");
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    let Stmt::If {
        body, else_body, ..
    } = stmts[0]
    else {
        panic!("{stmts:?}");
    };
    assert_eq!(body.len(), 3);
    assert!(else_body.is_none());
}

// ── R8: which assignments survive ────────────────────────────────────

#[test]
fn r8_assignments_to_script_variables_and_properties_are_kept() {
    let mut spec = Spec::with(vec![func(
        "Run",
        vec![
            ins(OpCode::Assign, vec![id("::counter_var"), int(7)]),
            ins(OpCode::Assign, vec![id("total"), int(8)]),
            ins(OpCode::PropSet, vec![id("Count"), id("self"), int(9)]),
        ],
    )]);
    spec.vars.push(Var {
        name: "::counter_var".into(),
        ty: "Int".into(),
        user_flags: 0,
        default: int(0),
        konst: 0,
    });
    spec.vars.push(Var {
        name: "total".into(),
        ty: "Int".into(),
        user_flags: 0,
        default: int(0),
        konst: 0,
    });
    let script = ok(&spec);
    let stmts = stmts_of(&script);
    assert_eq!(stmts.len(), 3, "{stmts:?}");
    assert!(stmts.iter().all(|s| matches!(s, Stmt::Assign { .. })));
}

#[test]
fn r8_mangled_locals_are_kept_and_temporaries_are_not() {
    let f = func(
        "Run",
        vec![
            ins(OpCode::Assign, vec![id("::mangled_x_1"), int(5)]),
            ins(
                OpCode::IAdd,
                vec![id("::temp0"), id("::mangled_x_1"), int(1)],
            ),
            ins(OpCode::Assign, vec![id("y"), id("::temp0")]),
        ],
    )
    .local("::mangled_x_1", "Int")
    .local("::temp0", "Int")
    .local("y", "Int");
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    assert_eq!(stmts.len(), 2, "{stmts:?}");
    let Stmt::Assign { target, .. } = stmts[0] else {
        panic!("{stmts:?}");
    };
    assert!(matches!(&target.node, Expr::Ident(i) if i.0 == "::mangled_x_1"));
    let Stmt::Assign { target, value, .. } = stmts[1] else {
        panic!("{stmts:?}");
    };
    assert!(matches!(&target.node, Expr::Ident(i) if i.0 == "y"));
    // The temporary is folded into its one reader.
    assert!(matches!(
        &value.node,
        Expr::BinaryOp {
            op: BinaryOp::Add,
            ..
        }
    ));
    // No declaration or mention of the temporary survives.
    let dump = format!("{script:?}");
    assert!(!dump.contains("::temp0"), "{dump}");
}

/// #7812 — `If c: DoA() Else: b = x`, then `If b: b = Other()`, then `b = c`.
/// The write that ends the `else` block cannot open a merge with the jump past
/// the block's end, so `b` stays a variable and every assignment survives.
#[test]
fn r8_a_write_ending_a_block_does_not_hide_later_assignments() {
    let f = func(
        "Run",
        vec![
            ins(OpCode::JmpF, vec![id("c"), int(3)]),
            call(OpCode::CallMethod, vec![id("DoA"), id("self"), id("::NoneVar")], vec![]),
            ins(OpCode::Jmp, vec![int(2)]),
            ins(OpCode::Assign, vec![id("b"), id("x")]),
            ins(OpCode::JmpF, vec![id("b"), int(2)]),
            call(OpCode::CallMethod, vec![id("Other"), id("self"), id("b")], vec![]),
            ins(OpCode::Assign, vec![id("b"), id("c")]),
        ],
    )
    .param("c", "Bool")
    .param("x", "Bool")
    .local("b", "Bool")
    .local("::NoneVar", "None");
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    assert_eq!(stmts.len(), 3, "{stmts:?}");
    let assigns_b = |stmt: &Stmt| matches!(stmt, Stmt::Assign { target, .. } if matches!(&target.node, Expr::Ident(i) if i.0 == "b"));
    let Stmt::If { else_body: Some(else_body), .. } = stmts[0] else {
        panic!("{stmts:?}");
    };
    assert!(assigns_b(&else_body[0].node), "{stmts:?}");
    let Stmt::If { body, .. } = stmts[1] else {
        panic!("{stmts:?}");
    };
    assert!(assigns_b(&body[0].node), "{stmts:?}");
    assert!(assigns_b(stmts[2]), "{stmts:?}");
}

/// #7813 — `r = GetLinkedRef()` / `If r: r = r.GetLinkedRef()` is an `if` that
/// advances a reference, not `r = a && b`: only a Bool can hold that result.
#[test]
fn r8_only_a_bool_variable_takes_a_value_merge() {
    let advance = |ty: &str| {
        let f = func(
            "Run",
            vec![
                call(OpCode::CallMethod, vec![id("GetLinkedRef"), id("self"), id("r")], vec![]),
                ins(OpCode::JmpF, vec![id("r"), int(2)]),
                call(OpCode::CallMethod, vec![id("GetLinkedRef"), id("r"), id("r")], vec![]),
                call(OpCode::CallMethod, vec![id("Activate"), id("r"), id("::NoneVar")], vec![]),
            ],
        )
        .local("r", ty)
        .local("::NoneVar", "None");
        ok(&Spec::with(vec![f]))
    };
    for ty in ["ObjectReference", "Int"] {
        let script = advance(ty);
        let stmts = stmts_of(&script);
        assert!(
            matches!(stmts[..], [Stmt::Assign { .. }, Stmt::If { .. }, Stmt::ExprStmt(_)]),
            "{ty}: {stmts:?}"
        );
    }
    // The same code on a Bool is the compiler's `&&`, and `Bool` is matched
    // without regard to case.
    let script = advance("BOOL");
    let stmts = stmts_of(&script);
    assert!(
        matches!(stmts[..], [Stmt::Assign { value, .. }, Stmt::ExprStmt(_)]
            if matches!(value.node, Expr::BinaryOp { op: BinaryOp::And, .. })),
        "{stmts:?}"
    );
}

/// #7814 — the tree repeats a variable's declared type at every `cast`,
/// `array_create` and `struct_create` into it, and its default at every
/// property backed by it. The file holds each string once, so the repeats are
/// charged against their own budget.
#[test]
fn r1_repeating_a_stored_string_is_budgeted() {
    let big = "x".repeat(60_000);
    let over = |script: Result<Script, DecompileError>| {
        assert!(matches!(script, Err(DecompileError::StringBudgetExceeded { .. })), "{:?}", script.map(|_| ()));
    };
    // 400 repeats are 24 MB, past the 16 MiB floor; 10 are not.
    for (op, extra) in [(OpCode::Cast, Some(id("b"))), (OpCode::ArrayCreate, Some(int(1))), (OpCode::StructCreate, None)] {
        let repeated = |count: usize| {
            let code = (0..count)
                .map(|_| {
                    let mut args = vec![id("a")];
                    args.extend(extra.clone());
                    ins(op, args)
                })
                .collect();
            run(&Spec::with(vec![func("Run", code).local("a", &big).local("b", "Int")]))
        };
        assert!(repeated(10).is_ok(), "{op:?}");
        over(repeated(400));
    }
    let backed = |count: usize| {
        let mut spec = Spec::new();
        spec.vars.push(Var {
            name: "::v".into(),
            ty: "String".into(),
            user_flags: 0,
            default: V::Str(big.clone()),
            konst: 0,
        });
        spec.props = (0..count)
            .map(|k| Prop {
                name: format!("P{k}"),
                ty: "String".into(),
                user_flags: 0,
                flags: property_flag::READ | property_flag::AUTOVAR,
                auto_var: Some("::v".into()),
                get: None,
                set: None,
            })
            .collect();
        run(&spec)
    };
    assert!(backed(10).is_ok());
    over(backed(400));
}

// ── R9: user flags ───────────────────────────────────────────────────

fn flag_table(entries: &[(&str, u8)]) -> Vec<(String, u8)> {
    entries.iter().map(|(n, i)| (n.to_string(), *i)).collect()
}

fn the_property(script: &Script) -> &byroredux_papyrus::ast::Property {
    script
        .body
        .iter()
        .find_map(|i| match &i.node {
            ScriptItem::Property(p) => Some(&**p),
            _ => None,
        })
        .expect("a property")
}

#[test]
fn r9_script_flags_come_from_the_file_flag_table() {
    let mut spec = Spec::new();
    // The bit positions are the file's choice, not fixed by the language.
    spec.user_flags = flag_table(&[("Conditional", 0), ("Hidden", 5), ("Default", 9)]);
    spec.user_flag_mask = (1 << 5) | (1 << 9);
    let script = ok(&spec);
    assert!(script.flags.contains(ScriptFlags::HIDDEN));
    assert!(script.flags.contains(ScriptFlags::DEFAULT));
    assert!(!script.flags.contains(ScriptFlags::CONDITIONAL));

    spec.user_flag_mask = 1;
    let script = ok(&spec);
    assert!(script.flags.contains(ScriptFlags::CONDITIONAL));
    assert!(!script.flags.contains(ScriptFlags::HIDDEN));

    spec.user_flag_mask = 0;
    assert!(ok(&spec).flags.is_empty());

    spec.konst = 1;
    assert!(ok(&spec).flags.contains(ScriptFlags::CONST));
}

#[test]
fn r9_flag_names_match_case_insensitively() {
    let mut spec = Spec::new();
    spec.user_flags = flag_table(&[("HIDDEN", 3)]);
    spec.user_flag_mask = 1 << 3;
    assert!(ok(&spec).flags.contains(ScriptFlags::HIDDEN));
}

#[test]
fn r9_variable_flags_map() {
    let mut spec = Spec::new();
    spec.user_flags = flag_table(&[("Hidden", 0), ("Conditional", 1)]);
    for (flags, hidden, conditional) in [
        (0, false, false),
        (1, true, false),
        (2, false, true),
        (3, true, true),
    ] {
        spec.vars = vec![Var {
            name: "v".into(),
            ty: "Int".into(),
            user_flags: flags,
            default: int(3),
            konst: 0,
        }];
        let script = ok(&spec);
        let ScriptItem::Variable(v) = &script.body[0].node else {
            panic!("{:?}", script.body);
        };
        assert_eq!((v.is_hidden, v.is_conditional), (hidden, conditional));
    }
}

#[test]
fn r9_property_flags_map() {
    let mut spec = Spec::new();
    spec.user_flags = flag_table(&[("Hidden", 0), ("Conditional", 1), ("Mandatory", 2)]);
    for (mask, expect) in [
        (0, PropertyFlags::AUTO),
        (1, PropertyFlags::AUTO | PropertyFlags::HIDDEN),
        (2, PropertyFlags::AUTO | PropertyFlags::CONDITIONAL),
        (4, PropertyFlags::AUTO | PropertyFlags::MANDATORY),
        (
            7,
            PropertyFlags::AUTO
                | PropertyFlags::HIDDEN
                | PropertyFlags::CONDITIONAL
                | PropertyFlags::MANDATORY,
        ),
    ] {
        spec.vars = vec![Var {
            name: "::P_var".into(),
            ty: "Int".into(),
            user_flags: 0,
            default: int(0),
            konst: 0,
        }];
        spec.props = vec![Prop {
            name: "P".into(),
            ty: "Int".into(),
            user_flags: mask,
            flags: property_flag::READ | property_flag::WRITE | property_flag::AUTOVAR,
            auto_var: Some("::P_var".into()),
            get: None,
            set: None,
        }];
        let script = ok(&spec);
        assert_eq!(the_property(&script).flags, expect, "mask {mask}");
    }
}

#[test]
fn r9_read_only_and_const_auto_properties() {
    let mut spec = Spec::new();
    spec.vars = vec![Var {
        name: "::P_var".into(),
        ty: "Int".into(),
        user_flags: 0,
        default: int(5),
        konst: 1,
    }];
    spec.props = vec![Prop {
        name: "P".into(),
        ty: "Int".into(),
        user_flags: 0,
        flags: property_flag::READ | property_flag::AUTOVAR,
        auto_var: Some("::P_var".into()),
        get: None,
        set: None,
    }];
    let script = ok(&spec);
    let p = the_property(&script);
    assert!(p.flags.contains(PropertyFlags::AUTO_READ_ONLY));
    assert!(p.flags.contains(PropertyFlags::CONST));
    assert!(!p.flags.contains(PropertyFlags::AUTO));
    assert!(matches!(
        p.initial_value.as_ref().map(|v| &v.node),
        Some(Expr::IntLit(5))
    ));
}

#[test]
fn r9_function_flags_global_and_native() {
    let mut f = func("Util", vec![]);
    f.flags = 0b11;
    let script = ok(&Spec::with(vec![f]));
    let ScriptItem::Function(f) = &script.body[0].node else {
        panic!("{:?}", script.body);
    };
    assert!(f.flags.contains(FunctionFlags::GLOBAL));
    assert!(f.flags.contains(FunctionFlags::NATIVE));
}

// ── R10: the `is` opcode ─────────────────────────────────────────────

#[test]
fn r10_opcode_is_lowers_to_expr_is() {
    let f = func(
        "Run",
        vec![
            ins(OpCode::Is, vec![id("::temp0"), id("x"), id("Actor")]),
            ins(OpCode::Return, vec![id("::temp0")]),
        ],
    )
    .param("x", "Form")
    .local("::temp0", "Bool")
    .returns("Bool");
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    let Stmt::Return(Some(e)) = stmts[0] else {
        panic!("{stmts:?}");
    };
    let Expr::Is { expr, target_type } = &e.node else {
        panic!("expected `is`, got {:?}", e.node);
    };
    assert!(matches!(&expr.node, Expr::Ident(i) if i.0 == "x"));
    assert!(matches!(&target_type.node, Type::Object(n) if n.0 == "Actor"));
}

// ── events and accessors ─────────────────────────────────────────────

#[test]
fn engine_events_become_events_and_the_rest_functions() {
    let script = ok(&Spec::with(vec![
        func("OnInit", vec![]),
        func("OnCritterDied", vec![]),
        func("::remote_Quest_OnStageSet", vec![]),
    ]));
    let kinds: Vec<_> = script
        .body
        .iter()
        .map(|i| match &i.node {
            ScriptItem::Event(e) => ("event", e.name.node.0.clone()),
            ScriptItem::Function(f) => ("function", f.name.node.0.clone()),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        kinds,
        [
            ("event", "OnInit".to_string()),
            ("function", "OnCritterDied".to_string()),
            ("event", "Quest_OnStageSet".to_string()),
        ]
    );
}

#[test]
fn full_property_accessors_are_lowered() {
    let mut spec = Spec::new();
    spec.props = vec![Prop {
        name: "Full".into(),
        ty: "Int".into(),
        user_flags: 0,
        flags: property_flag::READ | property_flag::WRITE,
        auto_var: None,
        get: Some(func("", vec![ins(OpCode::Return, vec![int(4)])]).returns("Int")),
        set: Some(func("", vec![]).param("value", "Int")),
    }];
    let script = ok(&spec);
    let p = the_property(&script);
    assert!(p.flags.is_empty());
    assert!(p.getter.is_some() && p.setter.is_some());
    let g = p.getter.as_ref().unwrap();
    assert!(matches!(
        &g.body.last().unwrap().node,
        Stmt::Return(Some(e)) if matches!(e.node, Expr::IntLit(4))
    ));
}

#[test]
fn a_state_item_kind_is_preserved() {
    let mut spec = Spec::new();
    spec.states = vec![State {
        name: "Busy".into(),
        funcs: vec![func("OnInit", vec![]), func("Work", vec![])],
    }];
    let script = ok(&spec);
    let ScriptItem::State(s) = &script.body[0].node else {
        panic!("{:?}", script.body);
    };
    assert!(matches!(&s.body[0].node, StateItem::Event(_)));
    assert!(matches!(&s.body[1].node, StateItem::Function(_)));
}

#[test]
fn r8_an_undeclared_void_result_is_a_discarded_temporary() {
    // Some compilers leave `::nonevar` out of the locals table.
    let f = func(
        "OnLoad",
        vec![
            call(
                OpCode::CallStatic,
                vec![id("WeatherNative"), id("WeatherAt"), id("::nonevar")],
                vec![int(4), V::Str("clear".into())],
            ),
            ins(OpCode::Return, vec![V::None]),
        ],
    );
    let script = ok(&Spec::with(vec![f]));
    let stmts = stmts_of(&script);
    assert!(matches!(stmts[0], Stmt::ExprStmt(_)), "{stmts:?}");
    assert!(matches!(stmts[1], Stmt::Return(None)));
}
