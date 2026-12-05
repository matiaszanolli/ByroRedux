//! Deterministic Papyrus call-site extraction for compatibility preflight.

use std::collections::HashMap;

use crate::{Function, FunctionType, Instruction, OpCode, Pex, Value};

/// Lexical owner of a bytecode call.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CallScope {
    StateFunction { state: String, function: String },
    PropertyGetter { property: String },
    PropertySetter { property: String },
}

/// Dispatch form encoded by one Papyrus call opcode.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum CallTarget {
    StaticType(String),
    Receiver(Option<String>),
    ParentType(String),
}

/// One structurally valid call found in a decoded PEX instruction stream.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CallSite {
    pub source_file: String,
    pub object: String,
    pub scope: CallScope,
    pub instruction_index: usize,
    pub source_line: Option<u16>,
    pub target: CallTarget,
    pub function: String,
    pub argument_count: usize,
    /// The receiver's declared type, where the PEX says it: the provider of a static call, the parent of a parent
    /// call, and for a method call `Self`'s object or the declared type of the parameter, local or object variable
    /// the receiver names (LMC-SCR-005 resolves extender calls by it). `None` when the receiver is undeclared.
    pub receiver_type: Option<String>,
}

/// Malformed call metadata retained as an actionable preflight diagnostic.
#[derive(Clone, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub struct CallSiteDiagnostic {
    pub source_file: String,
    pub object: String,
    pub scope: CallScope,
    pub instruction_index: usize,
    pub source_line: Option<u16>,
    pub message: String,
}

/// Complete extraction result. Calls preserve object/property/state order and
/// instruction order from the PEX rather than being alphabetically reordered.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct CallSiteScan {
    pub calls: Vec<CallSite>,
    pub diagnostics: Vec<CallSiteDiagnostic>,
}

impl Pex {
    /// Extract every method, parent, and static call from every object,
    /// including full-property getter and setter bodies.
    pub fn call_sites(&self) -> CallSiteScan {
        let mut scan = CallSiteScan::default();
        // #3938 — built ONCE, in O(D), instead of a linear `find` over the
        // whole debug-info table per function. Both dimensions are
        // attacker-controlled and independently `u16`-bounded per container,
        // and this runs synchronously on the cell-load attach path for every
        // scripted REFR / quest `.pex`, so the old O(F·D) shape was a CPU
        // denial-of-service from a file that passes every reader check:
        // 11.6 s at F = D = 65 535 (release, single thread) against 15 µs for
        // the vanilla-shaped F = D = 60.
        let debug_lines = debug_line_index(self);
        // #4317 — see `ScanBudget`.
        let mut budget = ScanBudget {
            remaining: crate::string_byte_budget(self.string_table.iter().map(String::len).sum()),
            exhausted: false,
        };
        for object in &self.objects {
            let owner = ScannedObject {
                object,
                variables: type_index(
                    object
                        .variables
                        .iter()
                        .map(|variable| (variable.name.as_str(), variable.type_name.as_str())),
                ),
            };
            for property in &object.properties {
                if let Some(function) = &property.read_function {
                    let scope = CallScope::PropertyGetter {
                        property: property.name.clone(),
                    };
                    scan_function(
                        self,
                        &owner,
                        function,
                        scope,
                        &debug_lines,
                        &mut budget,
                        &mut scan,
                    );
                }
                if let Some(function) = &property.write_function {
                    let scope = CallScope::PropertySetter {
                        property: property.name.clone(),
                    };
                    scan_function(
                        self,
                        &owner,
                        function,
                        scope,
                        &debug_lines,
                        &mut budget,
                        &mut scan,
                    );
                }
            }
            for state in &object.states {
                for function in &state.functions {
                    let scope = CallScope::StateFunction {
                        state: state.name.clone(),
                        function: function.name.clone(),
                    };
                    scan_function(
                        self,
                        &owner,
                        function,
                        scope,
                        &debug_lines,
                        &mut budget,
                        &mut scan,
                    );
                }
            }
            if budget.exhausted {
                break;
            }
        }
        scan
    }
}

/// #4317 — every [`CallSite`] / [`CallSiteDiagnostic`] copies the source-file,
/// object and scope names plus the call's own strings. `parse` bounds what a
/// file can reference, but not how many times this scan copies it: one
/// 65 535-byte `source_file_name` and 20 000 calls asked for 3.8 GB here from
/// a 366 KB file. Every record is charged against one budget sized from the
/// file's own string table; the scan stops at the first record that would
/// exceed it and reports that it did. Each copied string is charged, the
/// receiver's declared type included (#7729): the declaration names it, not
/// the call, so nothing else in the record grows with it.
struct ScanBudget {
    remaining: usize,
    exhausted: bool,
}

impl ScanBudget {
    fn charge(&mut self, bytes: usize) -> bool {
        match self.remaining.checked_sub(bytes) {
            Some(left) => {
                self.remaining = left;
                true
            }
            None => {
                self.exhausted = true;
                false
            }
        }
    }
}

fn scope_bytes(scope: &CallScope) -> usize {
    match scope {
        CallScope::StateFunction { state, function } => state.len() + function.len(),
        CallScope::PropertyGetter { property } | CallScope::PropertySetter { property } => {
            property.len()
        }
    }
}

fn target_bytes(target: &CallTarget) -> usize {
    match target {
        CallTarget::StaticType(name) | CallTarget::ParentType(name) => name.len(),
        CallTarget::Receiver(receiver) => receiver.as_ref().map_or(0, String::len),
    }
}

/// One object under scan, with its variables indexed.
struct ScannedObject<'a> {
    object: &'a crate::Object,
    variables: TypeIndex<'a>,
}

/// Declared types by lower-cased variable name. Built once per object and once
/// per function, so that no call searches the declarations: both counts are
/// attacker-controlled, the shape of #3938.
type TypeIndex<'a> = HashMap<String, &'a str>;

/// `or_insert`: the first declaration of a name wins.
fn type_index<'a>(declared: impl Iterator<Item = (&'a str, &'a str)>) -> TypeIndex<'a> {
    let mut index = HashMap::new();
    for (name, type_name) in declared {
        index.entry(name.to_ascii_lowercase()).or_insert(type_name);
    }
    index
}

/// The declared type of a call's receiver (see [`CallSite::receiver_type`]), borrowed so that the caller can charge
/// it before copying it. `locals` holds the function's parameters and locals, which shadow the object's variables.
fn receiver_type<'a>(
    owner: &ScannedObject<'a>,
    locals: &TypeIndex<'a>,
    target: &'a CallTarget,
) -> Option<&'a str> {
    match target {
        CallTarget::StaticType(provider) => Some(provider),
        CallTarget::ParentType(parent) => Some(parent),
        CallTarget::Receiver(None) => None,
        CallTarget::Receiver(Some(variable)) => {
            if variable.eq_ignore_ascii_case("self") {
                return Some(&owner.object.name);
            }
            let name = variable.to_ascii_lowercase();
            locals.get(&name).or_else(|| owner.variables.get(&name)).copied()
        }
    }
}

fn scan_function(
    pex: &Pex,
    owner: &ScannedObject<'_>,
    function: &Function,
    scope: CallScope,
    debug_lines: &DebugLineIndex<'_>,
    budget: &mut ScanBudget,
    scan: &mut CallSiteScan,
) {
    if budget.exhausted {
        return;
    }
    let object = owner.object;
    let line_numbers = lookup_debug_lines(debug_lines, &object.name, &scope);
    let locals = type_index(
        function
            .params
            .iter()
            .chain(&function.locals)
            .map(|variable| (variable.name.as_str(), variable.type_name.as_str())),
    );
    for (instruction_index, instruction) in function.instructions.iter().enumerate() {
        if !matches!(
            instruction.op,
            OpCode::CallMethod | OpCode::CallParent | OpCode::CallStatic
        ) {
            continue;
        }
        let source_line = line_numbers.and_then(|lines| lines.get(instruction_index).copied());
        let decoded = decode_call(instruction, &object.parent_class_name);
        let declared_type = match &decoded {
            Ok((target, _)) => receiver_type(owner, &locals, target),
            Err(_) => None,
        };
        let record_bytes = pex.header.source_file_name.len()
            + object.name.len()
            + scope_bytes(&scope)
            + match &decoded {
                Ok((target, called_function)) => {
                    target_bytes(target) + called_function.len() + declared_type.map_or(0, str::len)
                }
                Err(message) => message.len(),
            };
        if !budget.charge(record_bytes) {
            scan.diagnostics.push(CallSiteDiagnostic {
                source_file: pex.header.source_file_name.clone(),
                object: object.name.clone(),
                scope,
                instruction_index,
                source_line,
                message: "call-site scan stopped: this file's string data exceeds the \
                          copy budget for its size, so later calls were not extracted"
                    .to_owned(),
            });
            return;
        }
        let receiver_type = declared_type.map(str::to_owned);
        match decoded {
            Ok((target, called_function)) => scan.calls.push(CallSite {
                source_file: pex.header.source_file_name.clone(),
                object: object.name.clone(),
                scope: scope.clone(),
                instruction_index,
                source_line,
                receiver_type,
                target,
                function: called_function.to_owned(),
                argument_count: instruction.var_args.len(),
            }),
            Err(message) => scan.diagnostics.push(CallSiteDiagnostic {
                source_file: pex.header.source_file_name.clone(),
                object: object.name.clone(),
                scope: scope.clone(),
                instruction_index,
                source_line,
                message: message.to_owned(),
            }),
        }
    }
}

fn decode_call<'a>(
    instruction: &'a Instruction,
    parent_class_name: &str,
) -> Result<(CallTarget, &'a str), &'static str> {
    match instruction.op {
        OpCode::CallStatic => {
            let provider = identifier(
                instruction.args.first(),
                "static call has no identifier provider",
            )?;
            let function = identifier(
                instruction.args.get(1),
                "static call has no identifier function",
            )?;
            Ok((CallTarget::StaticType(provider.to_owned()), function))
        }
        OpCode::CallMethod => {
            let function = identifier(
                instruction.args.first(),
                "method call has no identifier function",
            )?;
            let receiver = instruction
                .args
                .get(1)
                .and_then(Value::as_identifier)
                .map(str::to_owned);
            Ok((CallTarget::Receiver(receiver), function))
        }
        OpCode::CallParent => {
            let function = identifier(
                instruction.args.first(),
                "parent call has no identifier function",
            )?;
            Ok((
                CallTarget::ParentType(parent_class_name.to_owned()),
                function,
            ))
        }
        _ => Err("instruction is not a Papyrus call opcode"),
    }
}

fn identifier<'a>(value: Option<&'a Value>, role: &'static str) -> Result<&'a str, &'static str> {
    value.and_then(Value::as_identifier).ok_or(role)
}

/// Debug-info line tables keyed by the tuple the scan matches on, with the
/// three names lower-cased because the original lookup compared them with
/// `eq_ignore_ascii_case` (#3938).
type DebugLineIndex<'a> = HashMap<(String, String, String, FunctionType), &'a [u16]>;

/// One O(D) pass over `function_infos`.
///
/// `or_insert` rather than `insert`: the linear `find` this replaces stopped
/// at the FIRST match, so a `.pex` carrying duplicate `(object, state,
/// function, type)` entries — nothing in the format forbids it — must still
/// resolve to the first one. Entries whose `function_type` byte was unknown
/// (`None`) are skipped, because the old predicate's `== Some(..)` could
/// never match them either.
fn debug_line_index(pex: &Pex) -> DebugLineIndex<'_> {
    let mut index = HashMap::with_capacity(pex.debug_info.function_infos.len());
    for info in &pex.debug_info.function_infos {
        let Some(function_type) = info.function_type else {
            continue;
        };
        index
            .entry((
                info.object_name.to_ascii_lowercase(),
                info.state_name.to_ascii_lowercase(),
                info.function_name.to_ascii_lowercase(),
                function_type,
            ))
            .or_insert(info.line_numbers.as_slice());
    }
    index
}

fn lookup_debug_lines<'a>(
    index: &DebugLineIndex<'a>,
    object: &str,
    scope: &CallScope,
) -> Option<&'a [u16]> {
    let (state, function, function_type) = match scope {
        CallScope::StateFunction { state, function } => {
            (state.as_str(), function.as_str(), FunctionType::Method)
        }
        CallScope::PropertyGetter { property } => ("", property.as_str(), FunctionType::Getter),
        CallScope::PropertySetter { property } => ("", property.as_str(), FunctionType::Setter),
    };
    index
        .get(&(
            object.to_ascii_lowercase(),
            state.to_ascii_lowercase(),
            function.to_ascii_lowercase(),
            function_type,
        ))
        .copied()
}

#[cfg(test)]
mod tests {
    use crate::{DebugInfo, FunctionInfo, Header, Object, Property, ScriptType, State, TypedName, Variable};

    use super::*;

    fn call(op: OpCode, args: &[&str], argument_count: usize) -> Instruction {
        Instruction {
            op,
            args: args
                .iter()
                .map(|value| Value::Identifier((*value).to_owned()))
                .collect(),
            var_args: vec![Value::None; argument_count],
        }
    }

    /// Regression for #3938. `call_sites` re-scanned the whole debug-info
    /// table once per function, before any call instruction had been found:
    /// O(F·D) with both dimensions attacker-controlled and independently
    /// `u16`-bounded, running synchronously on the cell-load attach path for
    /// every scripted REFR / quest `.pex`. Measured at 11.6 s for
    /// F = D = 65 535 in release against 15 µs for a vanilla-shaped
    /// F = D = 60 — a CPU denial-of-service from a file that passes every
    /// reader check.
    ///
    /// The shape is what matters, so this is built to be maximally hostile
    /// to the old code and cheap for the new: every debug entry matches the
    /// object and state but no function name, so each of the F lookups used
    /// to walk all D entries and find nothing.
    ///
    /// The bound is wall-clock and deliberately loose — this runs in debug
    /// under `cargo test` on a loaded machine, and it only has to separate
    /// "indexed" from "quadratic", which are three orders of magnitude apart
    /// at this size. A regression fails it by minutes, not milliseconds.
    #[test]
    fn call_sites_does_not_rescan_the_debug_table_per_function() {
        const COUNT: usize = 20_000;

        let functions: Vec<Function> = (0..COUNT)
            .map(|index| Function {
                name: format!("Fn{index}"),
                instructions: vec![call(
                    OpCode::CallStatic,
                    &["StorageUtil", "GetIntValue", "::temp0"],
                    2,
                )],
                ..Default::default()
            })
            .collect();
        // Same object and state, never a matching function name: the worst
        // case for a linear `find`, which has to reject all D every time.
        let function_infos: Vec<FunctionInfo> = (0..COUNT)
            .map(|index| FunctionInfo {
                object_name: "Hostile".to_owned(),
                state_name: String::new(),
                function_name: format!("Absent{index}"),
                function_type: Some(FunctionType::Method),
                line_numbers: vec![1],
            })
            .collect();

        let pex = Pex {
            script_type: ScriptType::Skyrim,
            header: Header {
                source_file_name: "Hostile.psc".to_owned(),
                ..Default::default()
            },
            string_table: Vec::new(),
            debug_info: DebugInfo {
                present: true,
                function_infos,
                ..Default::default()
            },
            user_flags: Vec::new(),
            objects: vec![Object {
                name: "Hostile".to_owned(),
                states: vec![State {
                    name: String::new(),
                    functions,
                }],
                ..Default::default()
            }],
        };

        let started = std::time::Instant::now();
        let scan = pex.call_sites();
        let elapsed = started.elapsed();

        assert_eq!(scan.calls.len(), COUNT, "every call must still be found");
        assert!(
            scan.calls.iter().all(|site| site.source_line.is_none()),
            "no debug entry names any of these functions, so no call may \
             resolve a source line — otherwise this measures the wrong path"
        );
        assert!(
            elapsed < std::time::Duration::from_secs(10),
            "call_sites took {elapsed:?} for {COUNT} functions against \
             {COUNT} debug entries — the per-function rescan is back (#3938)"
        );
    }

    /// Regression for #4317. One 65 535-byte `source_file_name` is copied
    /// into every record, so 400 calls ask for ~26 MB of copies against the
    /// 16 MiB floor (the string table is empty). The scan must stop short and
    /// say so rather than copy without bound — the shape that reached 3.8 GB
    /// from a 366 KB file.
    #[test]
    fn call_site_copies_are_bounded_by_the_string_budget() {
        const CALLS: usize = 400;
        let pex = Pex {
            script_type: ScriptType::Fallout4,
            header: Header {
                source_file_name: "x".repeat(65_535),
                ..Default::default()
            },
            string_table: Vec::new(),
            debug_info: DebugInfo::default(),
            user_flags: Vec::new(),
            objects: vec![Object {
                name: "Hostile".to_owned(),
                states: vec![State {
                    functions: vec![Function {
                        name: "OnInit".to_owned(),
                        instructions: (0..CALLS)
                            .map(|_| {
                                call(
                                    OpCode::CallStatic,
                                    &["StorageUtil", "GetIntValue", "::temp0"],
                                    0,
                                )
                            })
                            .collect(),
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };

        let scan = pex.call_sites();
        let copied: usize = scan.calls.iter().map(|site| site.source_file.len()).sum();
        assert!(
            scan.calls.len() < CALLS,
            "the scan must stop before copying all {CALLS} records"
        );
        assert!(
            copied <= crate::string_byte_budget(0),
            "copied {copied} source-file bytes, past the budget"
        );
        assert_eq!(scan.diagnostics.len(), 1, "the truncation must be reported");
        assert!(scan.diagnostics[0].message.contains("copy budget"));
    }

    /// Regression for #7729. The receiver's declared type is copied into every
    /// record but the declaration names it, not the call, so it was the one
    /// string the budget never saw: here the charged strings came to a few
    /// bytes a call while each copy of the type was 65 535.
    #[test]
    fn receiver_type_copies_are_bounded_by_the_string_budget() {
        const CALLS: usize = 400;
        let long = || "T".repeat(65_535);
        // A local's type and an object variable's: the two places a method
        // call's receiver is declared.
        for (locals, variables) in [
            (vec![TypedName { name: "v".to_owned(), type_name: long() }], Vec::new()),
            (Vec::new(), vec![Variable { name: "v".to_owned(), type_name: long(), ..Default::default() }]),
        ] {
            let pex = Pex {
                script_type: ScriptType::Skyrim,
                header: Header::default(),
                string_table: Vec::new(),
                debug_info: DebugInfo::default(),
                user_flags: Vec::new(),
                objects: vec![Object {
                    name: "H".to_owned(),
                    variables,
                    states: vec![State {
                        functions: vec![Function {
                            name: "F".to_owned(),
                            locals,
                            instructions: (0..CALLS)
                                .map(|_| call(OpCode::CallMethod, &["G", "v", "::nonevar"], 0))
                                .collect(),
                            ..Default::default()
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
            };

            let scan = pex.call_sites();
            let copied: usize = scan
                .calls
                .iter()
                .filter_map(|site| site.receiver_type.as_ref().map(String::len))
                .sum();
            assert!(
                (1..CALLS).contains(&scan.calls.len()),
                "kept {} of {CALLS} calls",
                scan.calls.len()
            );
            assert!(
                copied <= crate::string_byte_budget(0),
                "copied {copied} receiver-type bytes, past the budget"
            );
            assert_eq!(scan.diagnostics.len(), 1, "the truncation must be reported");
            assert!(scan.diagnostics[0].message.contains("copy budget"));
        }
    }

    #[test]
    fn scans_static_method_parent_and_property_calls_with_lines() {
        let getter = Function {
            instructions: vec![call(
                OpCode::CallStatic,
                &["StorageUtil", "GetIntValue", "::temp0"],
                2,
            )],
            ..Default::default()
        };
        let event = Function {
            name: "OnInit".to_owned(),
            instructions: vec![
                call(
                    OpCode::CallMethod,
                    &["RegisterForModEvent", "Self", "::nonevar"],
                    2,
                ),
                call(OpCode::CallParent, &["OnInit", "::nonevar"], 0),
            ],
            ..Default::default()
        };
        let pex = Pex {
            script_type: ScriptType::Skyrim,
            header: Header {
                source_file_name: "ExtenderFixture.psc".to_owned(),
                ..Default::default()
            },
            string_table: Vec::new(),
            debug_info: DebugInfo {
                present: true,
                function_infos: vec![
                    FunctionInfo {
                        object_name: "ExtenderFixture".to_owned(),
                        state_name: "".to_owned(),
                        function_name: "Count".to_owned(),
                        function_type: Some(FunctionType::Getter),
                        line_numbers: vec![7],
                    },
                    FunctionInfo {
                        object_name: "ExtenderFixture".to_owned(),
                        state_name: "".to_owned(),
                        function_name: "OnInit".to_owned(),
                        function_type: Some(FunctionType::Method),
                        line_numbers: vec![12, 13],
                    },
                ],
                ..Default::default()
            },
            user_flags: Vec::new(),
            objects: vec![Object {
                name: "ExtenderFixture".to_owned(),
                parent_class_name: "Quest".to_owned(),
                properties: vec![Property {
                    name: "Count".to_owned(),
                    read_function: Some(getter),
                    ..Default::default()
                }],
                states: vec![State {
                    functions: vec![event],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };

        let scan = pex.call_sites();
        assert!(scan.diagnostics.is_empty());
        assert_eq!(scan.calls.len(), 3);
        assert_eq!(scan.calls[0].source_line, Some(7));
        assert_eq!(
            scan.calls[0].target,
            CallTarget::StaticType("StorageUtil".to_owned())
        );
        assert_eq!(scan.calls[0].function, "GetIntValue");
        assert_eq!(scan.calls[0].argument_count, 2);
        assert_eq!(scan.calls[1].source_line, Some(12));
        assert_eq!(
            scan.calls[1].target,
            CallTarget::Receiver(Some("Self".to_owned()))
        );
        assert_eq!(
            scan.calls[2].target,
            CallTarget::ParentType("Quest".to_owned())
        );
    }

    /// LMC-SCR-005 — each call carries its receiver's declared type: a static call's provider, a parent call's
    /// parent, and for a method call `Self`'s object or the parameter, local or object variable it names.
    #[test]
    fn calls_carry_the_receivers_declared_type() {
        let event = Function {
            name: "OnInit".to_owned(),
            params: vec![TypedName { name: "akActor".to_owned(), type_name: "Actor".to_owned() }],
            locals: vec![TypedName { name: "::temp1".to_owned(), type_name: "Form".to_owned() }],
            instructions: vec![
                call(OpCode::CallMethod, &["GetName", "akActor", "::temp0"], 0),
                call(OpCode::CallMethod, &["GetType", "::temp1", "::temp0"], 0),
                call(OpCode::CallMethod, &["GetWornForm", "::Target_var", "::temp0"], 1),
                call(OpCode::CallMethod, &["Stop", "Self", "::nonevar"], 0),
                call(OpCode::CallMethod, &["Mystery", "undeclared", "::nonevar"], 0),
                call(OpCode::CallStatic, &["StringUtil", "Split", "::temp0"], 2),
                call(OpCode::CallParent, &["OnInit", "::nonevar"], 0),
            ],
            ..Default::default()
        };
        let pex = Pex {
            script_type: ScriptType::Skyrim,
            header: Header { source_file_name: "Typed.psc".to_owned(), ..Default::default() },
            string_table: Vec::new(),
            debug_info: DebugInfo::default(),
            user_flags: Vec::new(),
            objects: vec![Object {
                name: "TypedQuest".to_owned(),
                parent_class_name: "Quest".to_owned(),
                variables: vec![
                    Variable { name: "::Target_var".to_owned(), type_name: "Actor".to_owned(), ..Default::default() },
                    // Shadowed by the parameter of the same name, whatever its case.
                    Variable { name: "AKACTOR".to_owned(), type_name: "Weapon".to_owned(), ..Default::default() },
                ],
                states: vec![State { functions: vec![event], ..Default::default() }],
                ..Default::default()
            }],
        };
        let scan = pex.call_sites();
        let types: Vec<Option<&str>> = scan.calls.iter().map(|call| call.receiver_type.as_deref()).collect();
        assert_eq!(
            types,
            [Some("Actor"), Some("Form"), Some("Actor"), Some("TypedQuest"), None, Some("StringUtil"), Some("Quest")]
        );
    }

    #[test]
    fn malformed_calls_are_diagnostics_instead_of_silent_omissions() {
        let pex = Pex {
            script_type: ScriptType::Fallout4,
            header: Header {
                source_file_name: "Broken.psc".to_owned(),
                ..Default::default()
            },
            string_table: Vec::new(),
            debug_info: DebugInfo::default(),
            user_flags: Vec::new(),
            objects: vec![Object {
                name: "Broken".to_owned(),
                states: vec![State {
                    functions: vec![Function {
                        name: "OnInit".to_owned(),
                        instructions: vec![Instruction {
                            op: OpCode::CallStatic,
                            args: vec![Value::Integer(1)],
                            var_args: Vec::new(),
                        }],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        };
        let scan = pex.call_sites();
        assert!(scan.calls.is_empty());
        assert_eq!(scan.diagnostics.len(), 1);
        assert_eq!(scan.diagnostics[0].instruction_index, 0);
        assert_eq!(
            scan.diagnostics[0].message,
            "static call has no identifier provider"
        );
    }
}
