//! Object-level lowering: variables, properties, states and functions of
//! the main object become the items of a `Script`.

use std::collections::HashSet;

use byroredux_papyrus::ast::{
    Event, Expr, Function as AstFunction, FunctionFlags, Identifier, Param, Property,
    PropertyFlags, Script, ScriptFlags, ScriptItem, State as AstState, StateItem, Struct, Variable,
};
use byroredux_papyrus::span::Spanned;

use super::events::is_event;
use super::function::{FnCx, Res, ScriptCx, sp};
use super::types::{is_void, parse_type};
use crate::{Function, Object, Pex, Property as PexProperty, Value};

const HIDDEN: u16 = 1;
const CONDITIONAL: u16 = 2;
const MANDATORY: u16 = 4;
const DEFAULT: u16 = 8;
const BETA_ONLY: u16 = 16;
const DEBUG_ONLY: u16 = 32;
const COLLAPSED_ON_REF: u16 = 64;
const COLLAPSED_ON_BASE: u16 = 128;

/// The file's user-flag table, indexed by bit.
struct FlagTable {
    bits: [u16; 32],
}

impl FlagTable {
    fn new(pex: &Pex) -> Self {
        let mut bits = [0u16; 32];
        for f in &pex.user_flags {
            let kind = match f.name.to_ascii_lowercase().as_str() {
                "hidden" => HIDDEN,
                "conditional" => CONDITIONAL,
                "mandatory" => MANDATORY,
                "default" => DEFAULT,
                "betaonly" => BETA_ONLY,
                "debugonly" => DEBUG_ONLY,
                "collapsedonref" => COLLAPSED_ON_REF,
                "collapsedonbase" => COLLAPSED_ON_BASE,
                _ => 0,
            };
            if let Some(slot) = bits.get_mut(usize::from(f.flag_index)) {
                *slot |= kind;
            }
        }
        FlagTable { bits }
    }

    /// The flag kinds set in a user-flag bit mask.
    fn kinds(&self, mask: u32) -> u16 {
        let mut out = 0;
        for (bit, kinds) in self.bits.iter().enumerate() {
            if mask & (1u32 << bit) != 0 {
                out |= kinds;
            }
        }
        out
    }
}

fn literal(v: &Value) -> Option<Expr> {
    Some(match v {
        Value::None => return None,
        Value::Identifier(s) => Expr::Ident(Identifier::new(s.clone())),
        Value::Str(s) => Expr::StringLit(s.clone()),
        Value::Integer(i) => Expr::IntLit(i64::from(*i)),
        Value::Float(f) => Expr::FloatLit(f64::from(*f)),
        Value::Bool(b) => Expr::BoolLit(*b),
    })
}

fn variable(table: &FlagTable, v: &crate::Variable) -> Variable {
    let kinds = table.kinds(v.user_flags);
    Variable {
        ty: sp(parse_type(&v.type_name)),
        name: sp(Identifier::new(v.name.clone())),
        initial_value: literal(&v.default_value).map(sp),
        is_conditional: kinds & CONDITIONAL != 0,
        is_const: v.const_flag != 0,
        is_hidden: kinds & HIDDEN != 0,
    }
}

/// Lower one function body. `name` overrides the stored name (accessors).
fn function_parts(
    object: &Object,
    f: &Function,
    shared: &ScriptCx,
) -> Res<(Vec<Param>, Vec<Spanned<byroredux_papyrus::ast::Stmt>>)> {
    let params = f
        .params
        .iter()
        .map(|p| Param {
            ty: sp(parse_type(&p.type_name)),
            name: sp(Identifier::new(p.name.clone())),
            default: None,
        })
        .collect();
    let mut body = FnCx::var_decls(f);
    if !f.instructions.is_empty() {
        let mut cx = FnCx::new(object, f, shared)?;
        let n = cx.n;
        body.extend(cx.block(0, n)?);
    }
    Ok((params, body))
}

fn function_flags(f: &Function) -> FunctionFlags {
    let mut flags = FunctionFlags::empty();
    if f.is_global() {
        flags |= FunctionFlags::GLOBAL;
    }
    if f.is_native() {
        flags |= FunctionFlags::NATIVE;
    }
    flags
}

fn lower_function(object: &Object, f: &Function, name: &str, shared: &ScriptCx) -> Res<AstFunction> {
    let (params, body) = function_parts(object, f, shared)?;
    Ok(AstFunction {
        return_type: (!is_void(&f.return_type_name)).then(|| sp(parse_type(&f.return_type_name))),
        name: sp(Identifier::new(name)),
        params,
        flags: function_flags(f),
        body,
        doc_comment: None,
    })
}

/// The event name of a function, if it is an event handler: an engine
/// event, or a handler for another script's event (`::remote_<Type>_<Event>`
/// is compiled from `Event <Type>.<Event>`).
fn event_name(name: &str) -> Option<&str> {
    const REMOTE: &str = "::remote_";
    match name.get(..REMOTE.len()) {
        Some(p) if p.eq_ignore_ascii_case(REMOTE) => Some(&name[REMOTE.len()..]),
        _ => is_event(name).then_some(name),
    }
}

fn state_item(object: &Object, f: &Function, shared: &ScriptCx) -> Res<StateItem> {
    if let Some(name) = event_name(&f.name) {
        let (params, body) = function_parts(object, f, shared)?;
        Ok(StateItem::Event(Event {
            name: sp(Identifier::new(name)),
            params,
            flags: function_flags(f),
            body,
            doc_comment: None,
        }))
    } else {
        Ok(StateItem::Function(lower_function(object, f, &f.name, shared)?))
    }
}

fn property(
    object: &Object,
    table: &FlagTable,
    p: &PexProperty,
    auto_var: Option<&crate::Variable>,
    shared: &ScriptCx,
) -> Res<Property> {
    let mut flags = PropertyFlags::empty();
    let mut kinds = table.kinds(p.user_flags);
    if let Some(v) = auto_var {
        kinds |= table.kinds(v.user_flags);
        if v.const_flag != 0 {
            flags |= PropertyFlags::CONST;
        }
    }
    if p.has_auto_var() {
        flags |= if p.is_writable() {
            PropertyFlags::AUTO
        } else {
            PropertyFlags::AUTO_READ_ONLY
        };
    }
    if kinds & HIDDEN != 0 {
        flags |= PropertyFlags::HIDDEN;
    }
    if kinds & CONDITIONAL != 0 {
        flags |= PropertyFlags::CONDITIONAL;
    }
    if kinds & MANDATORY != 0 {
        flags |= PropertyFlags::MANDATORY;
    }
    let getter = match &p.read_function {
        Some(f) => Some(lower_function(object, f, "Get", shared)?),
        None => None,
    };
    let setter = match &p.write_function {
        Some(f) => Some(lower_function(object, f, "Set", shared)?),
        None => None,
    };
    // The default belongs to the backing variable, and any number of
    // properties can name the same one.
    if let Some(Value::Str(s) | Value::Identifier(s)) = auto_var.map(|v| &v.default_value) {
        shared.copies.charge(s.len())?;
    }
    Ok(Property {
        ty: sp(parse_type(&p.type_name)),
        name: sp(Identifier::new(p.name.clone())),
        flags,
        initial_value: auto_var.and_then(|v| literal(&v.default_value)).map(sp),
        getter,
        setter,
        doc_comment: None,
    })
}

pub(super) fn lower(pex: &Pex, object: &Object) -> Res<Script> {
    let table = FlagTable::new(pex);
    let shared = ScriptCx::new(object, crate::string_byte_budget(pex.string_table.iter().map(String::len).sum()));
    let kinds = table.kinds(object.user_flags);
    let mut flags = ScriptFlags::empty();
    if object.const_flag != 0 {
        flags |= ScriptFlags::CONST;
    }
    if kinds & HIDDEN != 0 {
        flags |= ScriptFlags::HIDDEN;
    }
    if kinds & CONDITIONAL != 0 {
        flags |= ScriptFlags::CONDITIONAL;
    }
    if kinds & DEFAULT != 0 {
        flags |= ScriptFlags::DEFAULT;
    }
    if kinds & BETA_ONLY != 0 {
        flags |= ScriptFlags::BETA_ONLY;
    }
    if kinds & DEBUG_ONLY != 0 {
        flags |= ScriptFlags::DEBUG_ONLY;
    }

    let mut body: Vec<Spanned<ScriptItem>> = Vec::new();

    for s in &object.struct_infos {
        body.push(sp(ScriptItem::Struct(Struct {
            name: sp(Identifier::new(s.name.clone())),
            members: s
                .members
                .iter()
                .map(|m| Variable {
                    ty: sp(parse_type(&m.type_name)),
                    name: sp(Identifier::new(m.name.clone())),
                    initial_value: literal(&m.value).map(sp),
                    is_conditional: table.kinds(m.user_flags) & CONDITIONAL != 0,
                    is_const: m.const_flag != 0,
                    is_hidden: table.kinds(m.user_flags) & HIDDEN != 0,
                })
                .collect(),
        })));
    }

    // Variables that back an auto property are part of the property.
    let auto_names: HashSet<String> = object
        .properties
        .iter()
        .filter_map(|p| p.auto_var_name.as_ref())
        .map(|n| n.to_ascii_lowercase())
        .collect();
    let by_name: std::collections::HashMap<String, &crate::Variable> = object
        .variables
        .iter()
        .map(|v| (v.name.to_ascii_lowercase(), v))
        .collect();

    for v in &object.variables {
        if auto_names.contains(&v.name.to_ascii_lowercase()) {
            continue;
        }
        body.push(sp(ScriptItem::Variable(variable(&table, v))));
    }

    for p in &object.properties {
        let auto_var = p
            .auto_var_name
            .as_ref()
            .and_then(|n| by_name.get(&n.to_ascii_lowercase()).copied());
        body.push(sp(ScriptItem::Property(Box::new(property(
            object, &table, p, auto_var, &shared,
        )?))));
    }

    let mut auto_taken = false;
    for state in &object.states {
        if state.name.is_empty() {
            for f in &state.functions {
                body.push(sp(match state_item(object, f, &shared)? {
                    StateItem::Function(f) => ScriptItem::Function(f),
                    StateItem::Event(e) => ScriptItem::Event(e),
                }));
            }
            continue;
        }
        let mut items = Vec::with_capacity(state.functions.len());
        for f in &state.functions {
            items.push(sp(state_item(object, f, &shared)?));
        }
        let is_auto = !auto_taken && state.name.eq_ignore_ascii_case(&object.auto_state_name);
        auto_taken |= is_auto;
        body.push(sp(ScriptItem::State(AstState {
            name: sp(Identifier::new(state.name.clone())),
            is_auto,
            body: items,
        })));
    }

    Ok(Script {
        name: sp(Identifier::new(object.name.clone())),
        parent: (!object.parent_class_name.is_empty())
            .then(|| sp(Identifier::new(object.parent_class_name.clone()))),
        flags,
        body,
    })
}
