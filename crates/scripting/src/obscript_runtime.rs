//! Conservative ECS runtime for engine-native legacy load-order probes.
//!
//! This translator intentionally accepts only exact supported load-order calls,
//! assignments, and bounded `if`/`elseif`/`else` trees. Any other executable
//! statement rejects its handler as a unit, so partial ObScript support cannot
//! silently change the meaning of a real script.

use std::collections::BTreeMap;
use std::sync::Arc;

use byroredux_core::ecs::sparse_set::SparseSetStorage;
use byroredux_core::ecs::storage::{Component, EntityId};
use byroredux_core::ecs::{Resource, World};
use byroredux_plugin::esm::records::ScriptRecord;
use byroredux_sdk::compatibility::{
    adapt_legacy_obscript_load_order, LegacyObscriptLoadOrderCall, LegacyObscriptLoadOrderResult,
};
use byroredux_sdk::content::ContentCatalog;
use byroredux_sdk::legacy_script::{
    decode_legacy_obscript_sdk_call, LEGACY_OBSCRIPT_SDK_CALL_OPCODE,
};
use byroredux_sdk::script_function::{ScriptValue, MAX_SCRIPT_CALL_BYTES, MAX_SCRIPT_STRING_BYTES};

use crate::events::OnCellLoadEvent;
use crate::obscript::{decode_exact_load_order_expression, ObscriptDialect};
use crate::vm_state::ScriptVariables;

use crate::obscript::opcode::{BEGIN, ELSE, ELSE_IF, END, END_IF, FLOAT, IF, LONG, REF, SCRIPT_NAME, SET_TO, SHORT};
const MAX_LEGACY_OBSCRIPT_NESTING: usize = 32;

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum LegacyObscriptEvent {
    GameMode,
    OnLoad,
    OnActivate,
}

#[derive(Clone, Debug, PartialEq)]
pub struct LegacyObscriptAssignment {
    pub target: String,
    pub call: LegacyObscriptCall,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LegacyObscriptCall {
    LoadOrder(LegacyObscriptLoadOrderCall),
    Extension {
        qualified_name: String,
        arguments: Vec<ScriptValue>,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub enum LegacyObscriptStatement {
    Assignment(LegacyObscriptAssignment),
    If {
        condition: LegacyObscriptCall,
        then_branch: Vec<LegacyObscriptStatement>,
        else_branch: Vec<LegacyObscriptStatement>,
    },
}

/// Static translated behavior attached to one legacy scripted entity.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LegacyObscriptProgram {
    handlers: BTreeMap<LegacyObscriptEvent, Vec<LegacyObscriptStatement>>,
}

impl Component for LegacyObscriptProgram {
    type Storage = SparseSetStorage<Self>;
}

impl LegacyObscriptProgram {
    pub fn handler(&self, event: LegacyObscriptEvent) -> &[LegacyObscriptStatement] {
        self.handlers.get(&event).map_or(&[], Vec::as_slice)
    }

    pub fn is_empty(&self) -> bool {
        self.handlers.values().all(Vec::is_empty)
    }
}

/// Live immutable content snapshot used by built-in ObScript compatibility.
#[derive(Clone, Debug, Default)]
pub struct LegacyObscriptContentCatalog(pub Arc<ContentCatalog>);

/// Resource holding the virtual legacy index for OBSE/xNVSE load-order queries (LMC-ID-005).
#[derive(Default)]
pub struct LegacyObscriptVirtualLegacyIndex(pub Arc<byroredux_sdk::virtual_legacy_index::VirtualLegacyIndex>);

impl Resource for LegacyObscriptContentCatalog {}
impl Resource for LegacyObscriptVirtualLegacyIndex {}

pub type ExtensionScriptFunctionCallback =
    dyn Fn(&str, &[ScriptValue]) -> Result<ScriptValue, String> + Send + Sync;

/// Engine-installed bridge from source ObScript into principal-qualified SDK
/// functions. The callback owns no ECS guards and may enter the sandbox.
#[derive(Clone, Default)]
pub struct ExtensionScriptFunctionInvoker(Option<Arc<ExtensionScriptFunctionCallback>>);

impl Resource for ExtensionScriptFunctionInvoker {}

pub fn set_extension_script_function_invoker(
    world: &World,
    callback: Option<Arc<ExtensionScriptFunctionCallback>>,
) {
    if let Some(mut invoker) = world.try_resource_mut::<ExtensionScriptFunctionInvoker>() {
        invoker.0 = callback;
    }
}

pub fn set_legacy_obscript_content_catalog(world: &World, catalog: Arc<ContentCatalog>) {
    if let Some(mut current) = world.try_resource_mut::<LegacyObscriptContentCatalog>()
        && !Arc::ptr_eq(&current.0, &catalog) && *current.0 != *catalog {
            current.0 = catalog;
        }
}

/// Set the virtual legacy index for OBSE/xNVSE load-order compatibility (LMC-ID-005).
pub fn set_legacy_obscript_virtual_legacy_index(
    world: &World,
    index: Arc<byroredux_sdk::virtual_legacy_index::VirtualLegacyIndex>,
) {
    if let Some(mut current) = world.try_resource_mut::<LegacyObscriptVirtualLegacyIndex>()
        && !Arc::ptr_eq(&current.0, &index) && *current.0 != *index {
            current.0 = index;
        }
}

pub fn register(world: &mut World) {
    world.register::<LegacyObscriptProgram>();
    world.insert_resource(LegacyObscriptContentCatalog::default());
    world.insert_resource(LegacyObscriptVirtualLegacyIndex::default());
    world.insert_resource(ExtensionScriptFunctionInvoker::default());
}

/// Translate supported source handlers and attach their static program plus
/// the existing save-backed numeric variable state.
pub fn attach_legacy_obscript_program(
    world: &mut World,
    entity: EntityId,
    script: &ScriptRecord,
    dialect: Option<ObscriptDialect>,
) -> bool {
    let program = if let Some(source) = script.source.as_deref() {
        compile_legacy_obscript_program(script, source)
    } else {
        dialect.and_then(|dialect| compile_legacy_obscript_bytecode_program(script, dialect))
    };
    let Some(program) = program else {
        return false;
    };
    world.insert(entity, program);
    if !world.has::<ScriptVariables>(entity) {
        world.insert(entity, ScriptVariables::default());
    }
    true
}

/// Compile source-less `SCDA` only when every statement in a supported event
/// block is an exact supported assignment or bounded conditional statement.
pub fn compile_legacy_obscript_bytecode_program(
    script: &ScriptRecord,
    dialect: ObscriptDialect,
) -> Option<LegacyObscriptProgram> {
    let mut program = LegacyObscriptProgram::default();
    let mut block: Option<(Option<LegacyObscriptEvent>, Vec<CompiledLine<'_>>)> = None;
    let mut offset = 0usize;

    while offset < script.compiled.len() {
        let (opcode, payload, next) = compiled_line(&script.compiled, offset)?;
        offset = next;

        if opcode == BEGIN {
            if block.is_some() {
                return None;
            }
            if payload.len() < 6 {
                return None;
            }
            let event = compiled_event(byroredux_core::bytes::le_u16_at(payload, 0)?).filter(|_| payload.len() == 6);
            block = Some((event, Vec::new()));
            continue;
        }
        if opcode == END {
            if !payload.is_empty() {
                return None;
            }
            let (event, lines) = block.take()?;
            if let Some(event) = event {
                let statements = parse_compiled_statements(script, dialect, &lines)?;
                if !statements.is_empty() {
                    program
                        .handlers
                        .entry(event)
                        .or_default()
                        .extend(statements);
                }
            }
            continue;
        }

        let Some((event, lines)) = block.as_mut() else {
            if !matches!(opcode, SHORT | LONG | FLOAT | SCRIPT_NAME | REF) {
                return None;
            }
            continue;
        };
        if event.is_some() {
            lines.push(CompiledLine { opcode, payload });
        }
    }

    if block.is_some() || program.is_empty() {
        None
    } else {
        Some(program)
    }
}

#[derive(Clone, Copy)]
struct CompiledLine<'a> {
    opcode: u16,
    payload: &'a [u8],
}

#[derive(Clone, Debug, PartialEq)]
enum StatementTerminator {
    End,
    Else,
    ElseIf(LegacyObscriptCall),
    EndIf,
}

/// One statement run and what ended it.
type ParsedSequence = (Vec<LegacyObscriptStatement>, StatementTerminator);

/// The rest of an `If` whose condition is already read, for either line form (compiled
/// SCDA lines or source tokens): `parse_sequence` reads one statement run from `cursor` at
/// a nesting depth and reports what ended it. The nesting cap lives here, once.
fn parse_conditional(
    parse_sequence: &mut dyn FnMut(&mut usize, usize) -> Option<ParsedSequence>,
    cursor: &mut usize,
    depth: usize,
    condition: LegacyObscriptCall,
) -> Option<LegacyObscriptStatement> {
    if depth >= MAX_LEGACY_OBSCRIPT_NESTING {
        return None;
    }
    let (then_branch, terminator) = parse_sequence(cursor, depth + 1)?;
    let else_branch = match terminator {
        StatementTerminator::EndIf => Vec::new(),
        StatementTerminator::Else => {
            let (else_branch, terminator) = parse_sequence(cursor, depth + 1)?;
            matches!(terminator, StatementTerminator::EndIf).then_some(else_branch)?
        }
        StatementTerminator::ElseIf(next_condition) => {
            vec![parse_conditional(parse_sequence, cursor, depth + 1, next_condition)?]
        }
        StatementTerminator::End => return None,
    };
    Some(LegacyObscriptStatement::If {
        condition,
        then_branch,
        else_branch,
    })
}

fn parse_compiled_statements(
    script: &ScriptRecord,
    dialect: ObscriptDialect,
    lines: &[CompiledLine<'_>],
) -> Option<Vec<LegacyObscriptStatement>> {
    let mut cursor = 0;
    let (statements, terminator) = parse_compiled_sequence(script, dialect, lines, &mut cursor, 0)?;
    (matches!(terminator, StatementTerminator::End) && cursor == lines.len()).then_some(statements)
}

fn parse_compiled_sequence(
    script: &ScriptRecord,
    dialect: ObscriptDialect,
    lines: &[CompiledLine<'_>],
    cursor: &mut usize,
    depth: usize,
) -> Option<(Vec<LegacyObscriptStatement>, StatementTerminator)> {
    let mut statements = Vec::new();
    while let Some(line) = lines.get(*cursor).copied() {
        *cursor += 1;
        match line.opcode {
            SET_TO => statements.push(LegacyObscriptStatement::Assignment(
                parse_compiled_assignment(script, line.payload, dialect)?,
            )),
            IF => statements.push(parse_conditional(
                &mut |cursor, depth| parse_compiled_sequence(script, dialect, lines, cursor, depth),
                cursor,
                depth,
                parse_compiled_condition(line.payload, dialect)?,
            )?),
            ELSE if line.payload.len() == 2 => {
                return Some((statements, StatementTerminator::Else));
            }
            END_IF if line.payload.is_empty() => {
                return Some((statements, StatementTerminator::EndIf));
            }
            ELSE_IF => {
                return Some((
                    statements,
                    StatementTerminator::ElseIf(parse_compiled_condition(line.payload, dialect)?),
                ));
            }
            _ => return None,
        }
    }
    Some((statements, StatementTerminator::End))
}

fn parse_compiled_condition(
    payload: &[u8],
    dialect: ObscriptDialect,
) -> Option<LegacyObscriptCall> {
    let expression_len = usize::from(byroredux_core::bytes::le_u16_at(payload, 2)?);
    let expression_end = 4usize.checked_add(expression_len)?;
    if expression_end != payload.len() {
        return None;
    }
    decode_compiled_call(&payload[4..expression_end], dialect)
}

fn compiled_line(bytes: &[u8], offset: usize) -> Option<(u16, &[u8], usize)> {
    let frame = crate::obscript::statement_frame(bytes, offset).ok()?;
    Some((frame.opcode, &bytes[frame.payload], frame.next))
}

fn compiled_event(opcode: u16) -> Option<LegacyObscriptEvent> {
    match opcode {
        0 => Some(LegacyObscriptEvent::GameMode),
        2 => Some(LegacyObscriptEvent::OnActivate),
        21 => Some(LegacyObscriptEvent::OnLoad),
        _ => None,
    }
}

fn parse_compiled_assignment(
    script: &ScriptRecord,
    payload: &[u8],
    dialect: ObscriptDialect,
) -> Option<LegacyObscriptAssignment> {
    if !matches!(payload.first(), Some(b's' | b'f')) {
        return None;
    }
    let local_index = u32::from(byroredux_core::bytes::le_u16_at(payload, 1)?);
    let expression_len = usize::from(byroredux_core::bytes::le_u16_at(payload, 3)?);
    let expression_end = 5usize.checked_add(expression_len)?;
    if expression_end != payload.len() {
        return None;
    }
    let local = script
        .locals
        .iter()
        .find(|local| local.index == local_index)?;
    let call = decode_compiled_call(&payload[5..expression_end], dialect)?;
    Some(LegacyObscriptAssignment {
        target: local.name.clone(),
        call,
    })
}

fn decode_compiled_call(expression: &[u8], dialect: ObscriptDialect) -> Option<LegacyObscriptCall> {
    if let Some(call) = decode_exact_load_order_expression(expression, dialect) {
        return Some(LegacyObscriptCall::LoadOrder(call));
    }
    let payload = exact_expression_payload(expression, LEGACY_OBSCRIPT_SDK_CALL_OPCODE)?;
    let call = decode_legacy_obscript_sdk_call(payload).ok()?;
    Some(LegacyObscriptCall::Extension {
        qualified_name: call.qualified_name,
        arguments: call.arguments,
    })
}

fn exact_expression_payload(expression: &[u8], opcode: u16) -> Option<&[u8]> {
    if expression.first() != Some(&b'X') || byroredux_core::bytes::le_u16_at(expression, 1)? != opcode {
        return None;
    }
    let payload_len = usize::from(byroredux_core::bytes::le_u16_at(expression, 3)?);
    let payload_end = 5usize.checked_add(payload_len)?;
    (payload_end == expression.len()).then(|| &expression[5..payload_end])
}

/// Compile exact load-order-query assignments and bounded conditional trees.
/// Any unsupported statement invalidates its enclosing handler.
pub fn compile_legacy_obscript_program(
    script: &ScriptRecord,
    source: &str,
) -> Option<LegacyObscriptProgram> {
    let mut program = LegacyObscriptProgram::default();
    let mut block: Option<(Option<LegacyObscriptEvent>, Vec<Vec<String>>)> = None;

    for raw_line in source.lines() {
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        let tokens = tokenize(line)?;
        if tokens.is_empty() {
            continue;
        }

        if tokens[0].eq_ignore_ascii_case("begin") {
            if block.is_some() {
                return None;
            }
            let event = (tokens.len() == 2)
                .then(|| event_from_name(&tokens[1]))
                .flatten();
            block = Some((event, Vec::new()));
            continue;
        }
        if tokens[0].eq_ignore_ascii_case("end") {
            if tokens.len() != 1 {
                return None;
            }
            let Some((event, lines)) = block.take() else {
                continue;
            };
            if let Some(event) = event {
                let statements = parse_source_statements(script, &lines)?;
                if !statements.is_empty() {
                    program
                        .handlers
                        .entry(event)
                        .or_default()
                        .extend(statements);
                }
            }
            continue;
        }

        let Some((event, lines)) = block.as_mut() else {
            continue;
        };
        if event.is_some() {
            lines.push(tokens);
        }
    }

    if block.is_some() || program.is_empty() {
        None
    } else {
        Some(program)
    }
}

fn parse_source_statements(
    script: &ScriptRecord,
    lines: &[Vec<String>],
) -> Option<Vec<LegacyObscriptStatement>> {
    let mut cursor = 0;
    let (statements, terminator) = parse_source_sequence(script, lines, &mut cursor, 0)?;
    (matches!(terminator, StatementTerminator::End) && cursor == lines.len()).then_some(statements)
}

fn parse_source_sequence(
    script: &ScriptRecord,
    lines: &[Vec<String>],
    cursor: &mut usize,
    depth: usize,
) -> Option<(Vec<LegacyObscriptStatement>, StatementTerminator)> {
    let mut statements = Vec::new();
    while let Some(tokens) = lines.get(*cursor) {
        *cursor += 1;
        let keyword = tokens.first()?;
        if keyword.eq_ignore_ascii_case("if") {
            statements.push(parse_conditional(
                &mut |cursor, depth| parse_source_sequence(script, lines, cursor, depth),
                cursor,
                depth,
                parse_source_call(&tokens[1..])?,
            )?);
        } else if keyword.eq_ignore_ascii_case("else") && tokens.len() == 1 {
            return Some((statements, StatementTerminator::Else));
        } else if keyword.eq_ignore_ascii_case("endif") && tokens.len() == 1 {
            return Some((statements, StatementTerminator::EndIf));
        } else if keyword.eq_ignore_ascii_case("elseif") {
            return Some((
                statements,
                StatementTerminator::ElseIf(parse_source_call(&tokens[1..])?),
            ));
        } else {
            statements.push(LegacyObscriptStatement::Assignment(parse_assignment(
                script, tokens,
            )?));
        }
    }
    Some((statements, StatementTerminator::End))
}

fn event_from_name(name: &str) -> Option<LegacyObscriptEvent> {
    if name.eq_ignore_ascii_case("gamemode") {
        Some(LegacyObscriptEvent::GameMode)
    } else if name.eq_ignore_ascii_case("onload") {
        Some(LegacyObscriptEvent::OnLoad)
    } else if name.eq_ignore_ascii_case("onactivate") {
        Some(LegacyObscriptEvent::OnActivate)
    } else {
        None
    }
}

fn parse_assignment(script: &ScriptRecord, tokens: &[String]) -> Option<LegacyObscriptAssignment> {
    if tokens.len() < 4
        || !tokens[0].eq_ignore_ascii_case("set")
        || !tokens[2].eq_ignore_ascii_case("to")
    {
        return None;
    }
    let local = script
        .locals
        .iter()
        .find(|local| local.name.eq_ignore_ascii_case(&tokens[1]))?;
    let call = parse_source_call(&tokens[3..])?;
    Some(LegacyObscriptAssignment {
        target: local.name.clone(),
        call,
    })
}

fn parse_source_call(tokens: &[String]) -> Option<LegacyObscriptCall> {
    let command = tokens.first()?;
    if command.eq_ignore_ascii_case("IsModLoaded") && tokens.len() == 2 {
        Some(LegacyObscriptCall::LoadOrder(
            LegacyObscriptLoadOrderCall::IsModLoaded {
                plugin: tokens[1].clone(),
            },
        ))
    } else if command.eq_ignore_ascii_case("GetModIndex") && tokens.len() == 2 {
        Some(LegacyObscriptCall::LoadOrder(
            LegacyObscriptLoadOrderCall::GetModIndex {
                plugin: tokens[1].clone(),
            },
        ))
    } else if command.eq_ignore_ascii_case("GetNumLoadedMods") && tokens.len() == 1 {
        Some(LegacyObscriptCall::LoadOrder(
            LegacyObscriptLoadOrderCall::GetNumLoadedMods,
        ))
    } else if command.eq_ignore_ascii_case("GetNumLoadedPlugins") && tokens.len() == 1 {
        Some(LegacyObscriptCall::LoadOrder(
            LegacyObscriptLoadOrderCall::GetNumLoadedPlugins,
        ))
    } else if command.eq_ignore_ascii_case("GetNthModName") && tokens.len() == 2 {
        Some(LegacyObscriptCall::LoadOrder(
            LegacyObscriptLoadOrderCall::GetNthModName {
                index: tokens[1].parse().ok()?,
            },
        ))
    } else if command.starts_with("ext.") {
        let arguments = tokens[1..]
            .iter()
            .map(|token| parse_extension_argument(token))
            .collect::<Option<Vec<_>>>()?;
        let bytes = arguments.iter().fold(0usize, |bytes, value| {
            bytes.saturating_add(match value {
                ScriptValue::String(value) => value.len(),
                _ => 0,
            })
        });
        (bytes <= MAX_SCRIPT_CALL_BYTES).then(|| LegacyObscriptCall::Extension {
            qualified_name: command.clone(),
            arguments,
        })
    } else {
        None
    }
}

fn parse_extension_argument(token: &str) -> Option<ScriptValue> {
    if token.eq_ignore_ascii_case("none") {
        return Some(ScriptValue::None);
    }
    let (kind, value) = token.split_once(':')?;
    if kind.eq_ignore_ascii_case("boolean") {
        if value.eq_ignore_ascii_case("true") {
            Some(ScriptValue::Boolean(true))
        } else if value.eq_ignore_ascii_case("false") {
            Some(ScriptValue::Boolean(false))
        } else {
            None
        }
    } else if kind.eq_ignore_ascii_case("integer") {
        value.parse().ok().map(ScriptValue::Integer)
    } else if kind.eq_ignore_ascii_case("float") {
        value
            .parse::<f32>()
            .ok()
            .filter(|value| value.is_finite())
            .map(ScriptValue::Float)
    } else if kind.eq_ignore_ascii_case("string") && value.len() <= MAX_SCRIPT_STRING_BYTES {
        Some(ScriptValue::String(value.to_owned()))
    } else {
        None
    }
}

fn strip_comment(line: &str) -> &str {
    let mut quoted = false;
    for (index, byte) in line.bytes().enumerate() {
        match byte {
            b'"' => quoted = !quoted,
            b';' if !quoted => return &line[..index],
            _ => {}
        }
    }
    line
}

fn tokenize(line: &str) -> Option<Vec<String>> {
    let mut tokens = Vec::new();
    let mut token = String::new();
    let mut quoted = false;
    for character in line.chars() {
        match character {
            '"' => quoted = !quoted,
            character if character.is_whitespace() && !quoted => {
                if !token.is_empty() {
                    tokens.push(std::mem::take(&mut token));
                }
            }
            _ => token.push(character),
        }
    }
    if quoted {
        return None;
    }
    if !token.is_empty() {
        tokens.push(token);
    }
    Some(tokens)
}

/// Execute translated load-order handlers against the live engine catalog.
pub fn legacy_obscript_load_order_system(world: &World, _dt: f32) {
    let catalog = match world.try_resource::<LegacyObscriptContentCatalog>() {
        Some(catalog) => Arc::clone(&catalog.0),
        None => return,
    };
    // Get virtual legacy index for LMC-ID-005 (overflow-safe load-order queries).
    let virtual_legacy_index = match world.try_resource::<LegacyObscriptVirtualLegacyIndex>() {
        Some(index) => Arc::clone(&index.0),
        None => return,
    };
    let extension_functions = world
        .try_resource::<ExtensionScriptFunctionInvoker>()
        .and_then(|invoker| invoker.0.clone());
    let loaded = world
        .query::<OnCellLoadEvent>()
        .map(|events| events.iter().map(|(entity, _)| entity).collect::<Vec<_>>())
        .unwrap_or_default();
    // #6218 — a `NativeActivation` (default processing only, including the one this
    // script's own `Activate` queued) sends no `OnActivate`.
    let activated: Vec<EntityId> = crate::papyrus_activations(world).into_iter().map(|(entity, _)| entity).collect();

    let Some(programs) = world.query::<LegacyObscriptProgram>() else {
        return;
    };
    let mut handlers = Vec::new();
    for (entity, program) in programs.iter() {
        handlers.push((
            entity,
            program.handler(LegacyObscriptEvent::GameMode).to_vec(),
        ));
        if loaded.contains(&entity) {
            handlers.push((
                entity,
                program.handler(LegacyObscriptEvent::OnLoad).to_vec(),
            ));
        }
        if activated.contains(&entity) {
            handlers.push((
                entity,
                program.handler(LegacyObscriptEvent::OnActivate).to_vec(),
            ));
        }
    }
    drop(programs);

    // Guest entry may call engine services, so snapshot the static program
    // first and hold no ECS query/resource guard across the host callback.
    let mut writes = Vec::new();
    for (entity, statements) in handlers {
        collect_writes(
            &catalog,
            &virtual_legacy_index,
            extension_functions.as_deref(),
            entity,
            &statements,
            &mut writes,
        );
    }

    let Some(mut variables) = world.query_mut::<ScriptVariables>() else {
        return;
    };
    for (entity, target, value) in writes {
        if let Some(variables) = variables.get_mut(entity) {
            variables.set_by_name(&target, value);
        }
    }
}

fn collect_writes(
    catalog: &ContentCatalog,
    virtual_legacy_index: &byroredux_sdk::virtual_legacy_index::VirtualLegacyIndex,
    extension_functions: Option<&ExtensionScriptFunctionCallback>,
    entity: EntityId,
    statements: &[LegacyObscriptStatement],
    writes: &mut Vec<(EntityId, String, f32)>,
) {
    for statement in statements {
        match statement {
            LegacyObscriptStatement::Assignment(assignment) => {
                let Some(value) = evaluate_call(catalog, virtual_legacy_index, extension_functions, &assignment.call)
                    .and_then(script_value_number)
                else {
                    continue;
                };
                writes.push((entity, assignment.target.clone(), value));
            }
            LegacyObscriptStatement::If {
                condition,
                then_branch,
                else_branch,
            } => {
                let branch = if evaluate_call(catalog, virtual_legacy_index, extension_functions, condition)
                    .is_some_and(script_value_truthy)
                {
                    then_branch
                } else {
                    else_branch
                };
                collect_writes(catalog, virtual_legacy_index, extension_functions, entity, branch, writes);
            }
        }
    }
}

fn evaluate_call(
    catalog: &ContentCatalog,
    virtual_legacy_index: &byroredux_sdk::virtual_legacy_index::VirtualLegacyIndex,
    extension_functions: Option<&ExtensionScriptFunctionCallback>,
    call: &LegacyObscriptCall,
) -> Option<ScriptValue> {
    match call {
        LegacyObscriptCall::LoadOrder(call) => {
            // Use virtual legacy index for LMC-ID-005: never rejects catalog, returns sentinels for overflow.
            // Convert from LegacyObscriptLoadOrderCall to VirtualLegacyObscriptCall.
            let virtual_call = match call {
                byroredux_sdk::compatibility::LegacyObscriptLoadOrderCall::IsModLoaded { plugin } => {
                    byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptCall::IsModLoaded { plugin: plugin.clone() }
                }
                byroredux_sdk::compatibility::LegacyObscriptLoadOrderCall::GetModIndex { plugin } => {
                    byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptCall::GetModIndex { plugin: plugin.clone() }
                }
                byroredux_sdk::compatibility::LegacyObscriptLoadOrderCall::GetNumLoadedMods => {
                    byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptCall::GetNumLoadedMods
                }
                byroredux_sdk::compatibility::LegacyObscriptLoadOrderCall::GetNumLoadedPlugins => {
                    byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptCall::GetNumLoadedPlugins
                }
                byroredux_sdk::compatibility::LegacyObscriptLoadOrderCall::GetNthModName { index } => {
                    byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptCall::GetNthModName { index: *index }
                }
            };
            let result = byroredux_sdk::virtual_legacy_index::adapt_virtual_legacy_obscript_load_order(
                virtual_legacy_index, catalog, virtual_call,
            );
            Some(match result {
                byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptResult::Bool(value) => ScriptValue::Boolean(value),
                byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptResult::Integer(value) => {
                    ScriptValue::Integer(i64::from(value))
                }
                byroredux_sdk::virtual_legacy_index::VirtualLegacyObscriptResult::String(value) => ScriptValue::String(value),
            })
        }
        LegacyObscriptCall::Extension {
            qualified_name,
            arguments,
        } => {
            let Some(invoke) = extension_functions else {
                log::warn!("ObScript SDK function {qualified_name} has no live extension host");
                return None;
            };
            match invoke(qualified_name, arguments) {
                Ok(value) => Some(value),
                Err(error) => {
                    log::warn!("ObScript SDK function {qualified_name} failed: {error}");
                    None
                }
            }
        }
    }
}

fn script_value_number(result: ScriptValue) -> Option<f32> {
    match result {
        ScriptValue::Boolean(value) => Some(f32::from(value)),
        ScriptValue::Integer(value) => Some(value as f32),
        ScriptValue::Float(value) => Some(value),
        ScriptValue::None
        | ScriptValue::String(_)
        | ScriptValue::Form(_)
        | ScriptValue::Entity(_)
        | ScriptValue::BooleanArray(_)
        | ScriptValue::IntegerArray(_)
        | ScriptValue::FloatArray(_)
        | ScriptValue::StringArray(_)
        | ScriptValue::FormArray(_)
        | ScriptValue::EntityArray(_) => None,
    }
}

fn script_value_truthy(result: ScriptValue) -> bool {
    match result {
        ScriptValue::None => false,
        ScriptValue::Boolean(value) => value,
        ScriptValue::Integer(value) => value != 0,
        ScriptValue::Float(value) => value != 0.0,
        ScriptValue::String(value) => !value.is_empty(),
        ScriptValue::Form(_) | ScriptValue::Entity(_) => true,
        ScriptValue::BooleanArray(values) => !values.is_empty(),
        ScriptValue::IntegerArray(values) => !values.is_empty(),
        ScriptValue::FloatArray(values) => !values.is_empty(),
        ScriptValue::StringArray(values) => !values.is_empty(),
        ScriptValue::FormArray(values) => !values.is_empty(),
        ScriptValue::EntityArray(values) => !values.is_empty(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use byroredux_plugin::esm::records::ScriptLocalVar;
    use byroredux_sdk::content::{PluginInfo, PluginKind};
    use byroredux_sdk::legacy_script::encode_legacy_obscript_sdk_call;
    use byroredux_sdk::virtual_legacy_index::{GlobalSlot, VirtualLegacyIndex};
    use std::sync::Mutex;

    fn script(source: &str) -> ScriptRecord {
        ScriptRecord {
            source: Some(source.to_owned()),
            locals: vec![
                ScriptLocalVar {
                    index: 0,
                    var_type: 2,
                    name: "loaded".to_owned(),
                },
                ScriptLocalVar {
                    index: 1,
                    var_type: 2,
                    name: "index".to_owned(),
                },
            ],
            ..Default::default()
        }
    }

    fn catalog() -> Arc<ContentCatalog> {
        Arc::new(
            ContentCatalog::new(vec![
                PluginInfo::new("FalloutNV.esm", [1; 16], PluginKind::Regular).unwrap(),
                PluginInfo::new("Companion Pack.esp", [2; 16], PluginKind::Regular).unwrap(),
            ])
            .unwrap(),
        )
    }

    fn framed(opcode: u16, payload: &[u8]) -> Vec<u8> {
        let mut bytes = opcode.to_le_bytes().to_vec();
        bytes.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        bytes.extend_from_slice(payload);
        bytes
    }

    fn compiled_expression(command: u16, plugin: &str) -> Vec<u8> {
        let mut arguments = 1u16.to_le_bytes().to_vec();
        arguments.extend_from_slice(&(plugin.len() as u16).to_le_bytes());
        arguments.extend_from_slice(plugin.as_bytes());
        let mut expression = vec![b'X'];
        expression.extend_from_slice(&command.to_le_bytes());
        expression.extend_from_slice(&(arguments.len() as u16).to_le_bytes());
        expression.extend_from_slice(&arguments);
        expression
    }

    fn compiled_numeric_expression(command: u16, value: i32) -> Vec<u8> {
        let mut arguments = 1u16.to_le_bytes().to_vec();
        arguments.push(b'n');
        arguments.extend_from_slice(&value.to_le_bytes());
        let mut expression = vec![b'X'];
        expression.extend_from_slice(&command.to_le_bytes());
        expression.extend_from_slice(&(arguments.len() as u16).to_le_bytes());
        expression.extend_from_slice(&arguments);
        expression
    }

    fn compiled_sdk_expression(qualified_name: &str, arguments: &[ScriptValue]) -> Vec<u8> {
        let payload = encode_legacy_obscript_sdk_call(qualified_name, arguments).unwrap();
        let mut expression = vec![b'X'];
        expression.extend_from_slice(&LEGACY_OBSCRIPT_SDK_CALL_OPCODE.to_le_bytes());
        expression.extend_from_slice(&(payload.len() as u16).to_le_bytes());
        expression.extend_from_slice(&payload);
        expression
    }

    fn compiled_sdk_assignment(
        event: u16,
        local_index: u16,
        qualified_name: &str,
        arguments: &[ScriptValue],
    ) -> Vec<u8> {
        let expression = compiled_sdk_expression(qualified_name, arguments);
        let mut assignment = vec![b's'];
        assignment.extend_from_slice(&local_index.to_le_bytes());
        assignment.extend_from_slice(&(expression.len() as u16).to_le_bytes());
        assignment.extend_from_slice(&expression);

        let mut begin = event.to_le_bytes().to_vec();
        begin.extend_from_slice(&0u32.to_le_bytes());
        let mut compiled = framed(BEGIN, &begin);
        compiled.extend(framed(SET_TO, &assignment));
        compiled.extend(framed(END, &[]));
        compiled
    }

    fn compiled_assignment_payload(local_index: u16, command: u16, plugin: &str) -> Vec<u8> {
        let expression = compiled_expression(command, plugin);
        let mut assignment = vec![b's'];
        assignment.extend_from_slice(&local_index.to_le_bytes());
        assignment.extend_from_slice(&(expression.len() as u16).to_le_bytes());
        assignment.extend_from_slice(&expression);
        assignment
    }

    fn compiled_assignment(event: u16, local_index: u16, command: u16, plugin: &str) -> Vec<u8> {
        let mut begin = event.to_le_bytes().to_vec();
        begin.extend_from_slice(&0u32.to_le_bytes());

        let mut compiled = framed(BEGIN, &begin);
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(local_index, command, plugin),
        ));
        compiled.extend(framed(END, &[]));
        compiled
    }

    fn compiled_condition_payload(plugin: &str) -> Vec<u8> {
        let expression = compiled_expression(0x14ae, plugin);
        let mut condition = 0u16.to_le_bytes().to_vec();
        condition.extend_from_slice(&(expression.len() as u16).to_le_bytes());
        condition.extend_from_slice(&expression);
        condition
    }

    fn compiled_numeric_condition_payload(command: u16, value: i32) -> Vec<u8> {
        let expression = compiled_numeric_expression(command, value);
        let mut condition = 0u16.to_le_bytes().to_vec();
        condition.extend_from_slice(&(expression.len() as u16).to_le_bytes());
        condition.extend_from_slice(&expression);
        condition
    }

    fn compiled_conditional(event: u16, condition_plugin: &str) -> Vec<u8> {
        let mut begin = event.to_le_bytes().to_vec();
        begin.extend_from_slice(&0u32.to_le_bytes());

        let mut compiled = framed(BEGIN, &begin);
        compiled.extend(framed(IF, &compiled_condition_payload(condition_plugin)));
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(7, 0x14af, "Missing.esp"),
        ));
        compiled.extend(framed(
            ELSE_IF,
            &compiled_condition_payload("Companion Pack.esp"),
        ));
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(7, 0x14af, "Companion Pack.esp"),
        ));
        compiled.extend(framed(ELSE, &[0, 0]));
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(7, 0x14af, "Missing.esp"),
        ));
        compiled.extend(framed(END_IF, &[]));
        compiled.extend(framed(END, &[]));
        compiled
    }

    #[test]
    fn source_compiler_accepts_assignments_and_bounded_conditionals() {
        let source = r#"
            scn CompatibilityGate
            begin GameMode
                set loaded to IsModLoaded "Companion Pack.esp" ; exact basename
                set index to GetModIndex "Companion Pack.esp"
                set pluginCount to GetNumLoadedPlugins
            end
        "#;
        let mut source_record = script(source);
        source_record.locals.push(ScriptLocalVar {
            index: 2,
            var_type: 2,
            name: "pluginCount".to_owned(),
        });
        let program = compile_legacy_obscript_program(&source_record, source).unwrap();
        assert_eq!(program.handler(LegacyObscriptEvent::GameMode).len(), 3);

        let nth_name = r#"
            begin GameMode
                if GetNthModName 1
                    set index to GetModIndex "Companion Pack.esp"
                endif
            end
        "#;
        assert!(compile_legacy_obscript_program(&script(nth_name), nth_name).is_some());
        let invalid_nth_name = nth_name.replace("GetNthModName 1", "GetNthModName one");
        assert!(
            compile_legacy_obscript_program(&script(&invalid_nth_name), &invalid_nth_name)
                .is_none()
        );

        let conditional = r#"
            begin GameMode
                if IsModLoaded "Companion Pack.esp"
                    set index to GetModIndex "Companion Pack.esp"
                else
                    set index to GetModIndex "Missing.esp"
                endif
            end
        "#;
        let conditional_program =
            compile_legacy_obscript_program(&script(conditional), conditional).unwrap();
        assert!(matches!(
            conditional_program.handler(LegacyObscriptEvent::GameMode),
            [LegacyObscriptStatement::If { .. }]
        ));

        let else_if = r#"
            begin GameMode
                if IsModLoaded "Missing.esp"
                    set index to GetModIndex "Missing.esp"
                elseif IsModLoaded "Companion Pack.esp"
                    set index to GetModIndex "Companion Pack.esp"
                endif
            end
        "#;
        let else_if_program = compile_legacy_obscript_program(&script(else_if), else_if).unwrap();
        assert!(matches!(
            else_if_program.handler(LegacyObscriptEvent::GameMode),
            [LegacyObscriptStatement::If { else_branch, .. }]
                if matches!(else_branch.as_slice(), [LegacyObscriptStatement::If { .. }])
        ));

        let unsupported_else_if = else_if.replace(
            "elseif IsModLoaded \"Companion Pack.esp\"",
            "elseif loaded == 1",
        );
        assert!(compile_legacy_obscript_program(
            &script(&unsupported_else_if),
            &unsupported_else_if
        )
        .is_none());

        let filtered = r#"
            begin OnActivate Player
                set index to GetModIndex "Companion Pack.esp"
            end
        "#;
        assert!(compile_legacy_obscript_program(&script(filtered), filtered).is_none());
    }

    #[test]
    fn source_get_num_loaded_plugins_executes_against_engine_content_catalog() {
        let source = r#"
            scn CompatibilityGate
            begin GameMode
                set pluginCount to GetNumLoadedPlugins
            end
        "#;
        let mut world = World::new();
        crate::register(&mut world);
        let catalog = catalog();
        set_legacy_obscript_content_catalog(&world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&world, virtual_index);
        let entity = world.spawn();
        let mut record = script(source);
        record.locals.push(ScriptLocalVar {
            index: 2,
            var_type: 2,
            name: "pluginCount".to_owned(),
        });
        assert!(compile_legacy_obscript_program(&record, source).is_some());
        assert!(attach_legacy_obscript_program(
            &mut world, entity, &record, None,
        ));

        legacy_obscript_load_order_system(&world, 0.0);

        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("pluginCount"),
            Some(2.0)
        );
    }

    #[test]
    fn source_compiler_rejects_excessive_nesting() {
        let mut source = "begin GameMode\n".to_owned();
        for _ in 0..=MAX_LEGACY_OBSCRIPT_NESTING {
            source.push_str("if IsModLoaded \"Companion Pack.esp\"\n");
        }
        source.push_str("set index to GetModIndex \"Companion Pack.esp\"\n");
        for _ in 0..=MAX_LEGACY_OBSCRIPT_NESTING {
            source.push_str("endif\n");
        }
        source.push_str("end\n");

        assert!(compile_legacy_obscript_program(&script(&source), &source).is_none());

        let mut chain = "begin GameMode\nif IsModLoaded \"Missing.esp\"\n".to_owned();
        chain.push_str("set index to GetModIndex \"Missing.esp\"\n");
        for _ in 0..MAX_LEGACY_OBSCRIPT_NESTING {
            chain.push_str("elseif IsModLoaded \"Missing.esp\"\n");
            chain.push_str("set index to GetModIndex \"Missing.esp\"\n");
        }
        chain.push_str("endif\nend\n");
        assert!(compile_legacy_obscript_program(&script(&chain), &chain).is_none());
    }

    #[test]
    fn source_obscript_invokes_typed_principal_qualified_sdk_function() {
        let source = r#"
            begin GameMode
                set index to ext.org.example.math.answer integer:7 string:hello
            end
        "#;
        let mut world = World::new();
        crate::register(&mut world);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&calls);
        set_extension_script_function_invoker(
            &world,
            Some(Arc::new(move |name, arguments| {
                observed
                    .lock()
                    .unwrap()
                    .push((name.to_owned(), arguments.to_vec()));
                Ok(ScriptValue::Float(42.5))
            })),
        );
        let entity = world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut world,
            entity,
            &script(source),
            None,
        ));

        legacy_obscript_load_order_system(&world, 0.0);
        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            Some(42.5)
        );
        assert_eq!(
            calls.lock().unwrap().as_slice(),
            [(
                "ext.org.example.math.answer".to_owned(),
                vec![
                    ScriptValue::Integer(7),
                    ScriptValue::String("hello".to_owned()),
                ],
            )]
        );

        let ambiguous = source.replace("integer:7", "7");
        assert!(compile_legacy_obscript_program(&script(&ambiguous), &ambiguous).is_none());
    }

    #[test]
    fn compiled_obscript_invokes_typed_principal_qualified_sdk_function() {
        let qualified_name = "ext.org.example.math.answer";
        let arguments = vec![
            ScriptValue::Integer(7),
            ScriptValue::String("hello world".to_owned()),
        ];
        let mut record = script("");
        record.source = None;
        record.locals[1].index = 7;
        record.compiled = compiled_sdk_assignment(21, 7, qualified_name, &arguments);

        let mut world = World::new();
        crate::register(&mut world);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&calls);
        set_extension_script_function_invoker(
            &world,
            Some(Arc::new(move |name, arguments| {
                observed
                    .lock()
                    .unwrap()
                    .push((name.to_owned(), arguments.to_vec()));
                Ok(ScriptValue::Float(42.5))
            })),
        );
        let entity = world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut world,
            entity,
            &record,
            Some(ObscriptDialect::Xnvse),
        ));
        world.insert(entity, OnCellLoadEvent);

        legacy_obscript_load_order_system(&world, 0.0);

        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            Some(42.5)
        );
        assert_eq!(
            calls.lock().unwrap().as_slice(),
            [(qualified_name.to_owned(), arguments)]
        );

        let magic_offset = record
            .compiled
            .windows(8)
            .position(|bytes| bytes == b"BYROSDK\0")
            .expect("fixture contains the SDK payload");
        record.compiled[magic_offset + 8] = 99;
        assert!(
            compile_legacy_obscript_bytecode_program(&record, ObscriptDialect::Xnvse).is_none(),
            "an unsupported payload version rejects the complete handler"
        );
    }

    #[test]
    fn compiled_sdk_call_selects_a_conditional_branch() {
        let qualified_name = "ext.org.example.flags.is-ready";
        let expression = compiled_sdk_expression(
            qualified_name,
            &[ScriptValue::Boolean(true), ScriptValue::Integer(3)],
        );
        let mut condition = 0u16.to_le_bytes().to_vec();
        condition.extend_from_slice(&(expression.len() as u16).to_le_bytes());
        condition.extend_from_slice(&expression);
        let mut begin = 21u16.to_le_bytes().to_vec();
        begin.extend_from_slice(&0u32.to_le_bytes());
        let mut compiled = framed(BEGIN, &begin);
        compiled.extend(framed(IF, &condition));
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(7, 0x14af, "Companion Pack.esp"),
        ));
        compiled.extend(framed(ELSE, &[0, 0]));
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(7, 0x14af, "Missing.esp"),
        ));
        compiled.extend(framed(END_IF, &[]));
        compiled.extend(framed(END, &[]));

        let mut record = script("");
        record.source = None;
        record.locals[1].index = 7;
        record.compiled = compiled;
        let mut world = World::new();
        crate::register(&mut world);
        let catalog = catalog();
        set_legacy_obscript_content_catalog(&world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&world, virtual_index);
        let calls = Arc::new(Mutex::new(Vec::new()));
        let observed = Arc::clone(&calls);
        set_extension_script_function_invoker(
            &world,
            Some(Arc::new(move |name, arguments| {
                observed
                    .lock()
                    .unwrap()
                    .push((name.to_owned(), arguments.to_vec()));
                Ok(ScriptValue::Boolean(true))
            })),
        );
        let entity = world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut world,
            entity,
            &record,
            Some(ObscriptDialect::Xnvse),
        ));
        world.insert(entity, OnCellLoadEvent);

        legacy_obscript_load_order_system(&world, 0.0);

        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            Some(1.0)
        );
        assert_eq!(calls.lock().unwrap().len(), 1);
    }

    #[test]
    fn source_conditionals_execute_only_the_selected_branch() {
        let source = r#"
            begin OnLoad
                if IsModLoaded "Missing.esp"
                    set index to GetModIndex "Missing.esp"
                elseif IsModLoaded "Companion Pack.esp"
                    set index to GetModIndex "Companion Pack.esp"
                else
                    set index to GetModIndex "Missing.esp"
                endif
            end
        "#;
        let mut world = World::new();
        crate::register(&mut world);
        let catalog = catalog();
        set_legacy_obscript_content_catalog(&world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&world, virtual_index);
        let entity = world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut world,
            entity,
            &script(source),
            None,
        ));
        world.insert(entity, OnCellLoadEvent);

        legacy_obscript_load_order_system(&world, 0.0);
        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            Some(1.0)
        );
    }

    #[test]
    fn source_and_source_less_nth_mod_name_conditions_share_content_semantics() {
        let source = r#"
            begin GameMode
                if GetNthModName 1
                    set index to GetModIndex "Companion Pack.esp"
                else
                    set index to GetModIndex "Missing.esp"
                endif
            end
        "#;
        let mut source_world = World::new();
        crate::register(&mut source_world);
        let catalog = catalog();
        set_legacy_obscript_content_catalog(&source_world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&source_world, virtual_index);
        let source_entity = source_world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut source_world,
            source_entity,
            &script(source),
            None,
        ));
        source_world.insert(source_entity, OnCellLoadEvent);
        legacy_obscript_load_order_system(&source_world, 0.0);

        let mut begin = 21u16.to_le_bytes().to_vec();
        begin.extend_from_slice(&0u32.to_le_bytes());
        let mut compiled = framed(BEGIN, &begin);
        compiled.extend(framed(IF, &compiled_numeric_condition_payload(0x1586, 1)));
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(7, 0x14af, "Companion Pack.esp"),
        ));
        compiled.extend(framed(ELSE, &[0, 0]));
        compiled.extend(framed(
            SET_TO,
            &compiled_assignment_payload(7, 0x14af, "Missing.esp"),
        ));
        compiled.extend(framed(END_IF, &[]));
        compiled.extend(framed(END, &[]));

        let mut record = script("");
        record.source = None;
        record.locals[1].index = 7;
        record.compiled = compiled;
        let mut bytecode_world = World::new();
        crate::register(&mut bytecode_world);
        set_legacy_obscript_content_catalog(&bytecode_world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&bytecode_world, virtual_index);
        let bytecode_entity = bytecode_world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut bytecode_world,
            bytecode_entity,
            &record,
            Some(ObscriptDialect::Xnvse),
        ));
        bytecode_world.insert(bytecode_entity, OnCellLoadEvent);
        legacy_obscript_load_order_system(&bytecode_world, 0.0);

        assert_eq!(
            source_world
                .get::<ScriptVariables>(source_entity)
                .unwrap()
                .get_by_name("index"),
            Some(1.0)
        );
        assert_eq!(
            bytecode_world
                .get::<ScriptVariables>(bytecode_entity)
                .unwrap()
                .get_by_name("index"),
            Some(1.0)
        );
    }

    #[test]
    fn live_handlers_write_existing_save_backed_script_variables() {
        let source = r#"
            begin OnLoad
                set loaded to IsModLoaded "Companion Pack.esp"
            end
            begin OnActivate
                set index to GetModIndex "Companion Pack.esp"
            end
        "#;
        let mut world = World::new();
        crate::register(&mut world);
        let catalog = catalog();
        set_legacy_obscript_content_catalog(&world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&world, virtual_index);
        let entity = world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut world,
            entity,
            &script(source),
            None,
        ));
        world.insert(entity, OnCellLoadEvent);

        legacy_obscript_load_order_system(&world, 0.0);
        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("loaded"),
            Some(1.0)
        );
        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            None
        );

        // #6218 — a default-processing-only activation runs no OnActivate handler.
        world.insert(entity, crate::events::ActivateEvent { activator: entity });
        world.insert(entity, crate::events::NativeActivation);
        legacy_obscript_load_order_system(&world, 0.0);
        assert_eq!(world.get::<ScriptVariables>(entity).unwrap().get_by_name("index"), None);
        world.remove::<crate::events::NativeActivation>(entity);
        legacy_obscript_load_order_system(&world, 0.0);
        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            Some(1.0)
        );
    }

    #[test]
    fn compiled_handler_lowers_assignments_and_conditionals() {
        let mut record = script("");
        record.source = None;
        record.locals[1].index = 7;
        record.compiled = compiled_assignment(21, 7, 0x14af, "Companion Pack.esp");

        let program =
            compile_legacy_obscript_bytecode_program(&record, ObscriptDialect::Xnvse).unwrap();
        assert_eq!(program.handler(LegacyObscriptEvent::OnLoad).len(), 1);
        assert!(matches!(
            program.handler(LegacyObscriptEvent::OnLoad),
            [LegacyObscriptStatement::Assignment(LegacyObscriptAssignment {
                target,
                ..
            })] if target == "index"
        ));

        record.compiled = compiled_conditional(21, "Missing.esp");
        let program =
            compile_legacy_obscript_bytecode_program(&record, ObscriptDialect::Xnvse).unwrap();
        assert!(matches!(
            program.handler(LegacyObscriptEvent::OnLoad),
            [LegacyObscriptStatement::If { .. }]
        ));

        let begin_len = framed(BEGIN, &[21, 0, 0, 0, 0, 0]).len();
        record
            .compiled
            .splice(begin_len..begin_len, framed(ELSE_IF, &[0, 0, 0, 0]));
        assert!(
            compile_legacy_obscript_bytecode_program(&record, ObscriptDialect::Xnvse).is_none()
        );

        record.compiled = compiled_conditional(21, "Missing.esp");
        record.compiled[begin_len + 6] += 1;
        assert!(
            compile_legacy_obscript_bytecode_program(&record, ObscriptDialect::Xnvse).is_none()
        );
    }

    #[test]
    fn compiled_conditionals_execute_only_the_selected_branch() {
        let mut record = script("");
        record.source = None;
        record.locals[1].index = 7;
        record.compiled = compiled_conditional(21, "Missing.esp");

        let mut world = World::new();
        crate::register(&mut world);
        let catalog = catalog();
        set_legacy_obscript_content_catalog(&world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&world, virtual_index);
        let entity = world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut world,
            entity,
            &record,
            Some(ObscriptDialect::Xnvse),
        ));
        world.insert(entity, OnCellLoadEvent);

        legacy_obscript_load_order_system(&world, 0.0);
        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            Some(1.0)
        );
    }

    #[test]
    fn source_less_compiled_handler_attaches_and_executes() {
        let mut record = script("");
        record.source = None;
        record.locals[1].index = 7;
        record.compiled = compiled_assignment(21, 7, 0x14af, "Companion Pack.esp");

        let mut world = World::new();
        crate::register(&mut world);
        let catalog = catalog();
        set_legacy_obscript_content_catalog(&world, catalog.clone());
        // Build virtual legacy index for LMC-ID-005.
        let slots = vec![Some(GlobalSlot::Regular(0)), Some(GlobalSlot::Regular(1))];
        let virtual_index = std::sync::Arc::new(VirtualLegacyIndex::new(&catalog, &slots));
        set_legacy_obscript_virtual_legacy_index(&world, virtual_index);
        let entity = world.spawn();
        assert!(attach_legacy_obscript_program(
            &mut world,
            entity,
            &record,
            Some(ObscriptDialect::Xnvse),
        ));
        world.insert(entity, OnCellLoadEvent);

        legacy_obscript_load_order_system(&world, 0.0);
        assert_eq!(
            world
                .get::<ScriptVariables>(entity)
                .unwrap()
                .get_by_name("index"),
            Some(1.0)
        );
    }

    #[test]
    fn preserved_source_rejection_does_not_fall_back_to_compiled_bytes() {
        let source = r#"
            begin OnLoad
                if loaded == 1
                    set index to GetModIndex "Companion Pack.esp"
                endif
            end
        "#;
        let mut record = script(source);
        record.locals[1].index = 7;
        record.compiled = compiled_assignment(21, 7, 0x14af, "Companion Pack.esp");

        let mut world = World::new();
        crate::register(&mut world);
        let entity = world.spawn();
        assert!(!attach_legacy_obscript_program(
            &mut world,
            entity,
            &record,
            Some(ObscriptDialect::Xnvse),
        ));
        assert!(!world.has::<LegacyObscriptProgram>(entity));
    }
}
