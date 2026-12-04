//! M30.2 Phase 2+3 — top-level item parser + `parse_script` driver.
//!
//! Top-level item grammar (informal):
//!
//! ```text
//! script ::= NEWLINE* script_header NEWLINE script_item*
//! script_header ::= "ScriptName" qualified_ident ("Extends" qualified_ident)? script_flag*
//! script_item ::= import | property | function | event | state |
//!                 struct | custom_event | group | variable
//! property ::= type "Property" IDENT (
//!                 ("=" expr)? property_flag* NEWLINE |
//!                 NEWLINE function_or_event* "EndProperty" NEWLINE
//!              )
//! function ::= type? "Function" IDENT "(" param_list? ")" function_flag*
//!              NEWLINE block "EndFunction" NEWLINE
//! event ::= "Event" (qualified_ident ".")? IDENT "(" param_list? ")" function_flag*
//!           NEWLINE block "EndEvent" NEWLINE
//! state ::= "Auto"? "State" IDENT NEWLINE state_item* "EndState" NEWLINE
//! struct ::= "Struct" IDENT NEWLINE variable* "EndStruct" NEWLINE
//! custom_event ::= "CustomEvent" IDENT NEWLINE
//! group ::= "Group" IDENT group_flag* NEWLINE property* "EndGroup" NEWLINE
//! variable ::= type IDENT ("=" expr)? var_flag* NEWLINE
//! import ::= "Import" qualified_ident NEWLINE
//! ```
//!
//! Flag tokens are parsed loosely — any unknown identifier after a
//! recognised item form is preserved as a parse error rather than
//! silently dropped, since flag drift across game versions (FO4
//! adds `Const`, `Hidden`, `Mandatory`, `BetaOnly`, …) is the
//! number-one breakage source for a Papyrus parser.

use crate::ast::*;
use crate::error::ParseError;
use crate::span::{Span, Spanned};
use crate::token::Token;

use super::Parser;

/// Parsed `ScriptName <ident> [Extends <ident>] [flags…]` header:
/// `(script name, optional parent, flags)`. Aliased to satisfy
/// `clippy::type_complexity` on `parse_script_header`'s return.
type ScriptHeader = (
    Spanned<Identifier>,
    Option<Spanned<Identifier>>,
    ScriptFlags,
);

impl Parser {
    /// Parse a complete `.psc` source into a [`Script`]. The
    /// canonical M30.2 entry point.
    ///
    /// Errors recovered along the way are accessible via
    /// [`Parser::errors`] after the call returns; a hard failure
    /// (the script header couldn't be parsed) returns `Err`.
    pub fn parse_script(&mut self) -> Result<Script, ParseError> {
        // Skip leading newlines / preamble doc-comments. ScriptName
        // is the first significant token in every Papyrus script.
        self.skip_newlines();
        let (name, parent, flags) = self.parse_script_header()?;
        self.expect_eol()?;
        // #5325 — the script's own doc comment trails the header; `Script`
        // carries no doc field, so it is consumed here rather than left for
        // the item loop to mistake for a leading doc of the first item.
        self.take_trailing_doc();

        let mut body = Vec::new();
        loop {
            // `skip_newlines_collect_doc` over `skip_newlines`: doc
            // comments at the top of a script (after the ScriptName
            // line) or between items would otherwise sit at the next
            // peek and crash the type-prefix dispatcher. The collected
            // doc is dropped: the documented form trails the item header
            // and is taken by `take_trailing_doc`, so a leading `{…}`
            // attaches to nothing.
            self.skip_newlines_collect_doc();
            if self.at_eof() {
                break;
            }
            match self.parse_script_item() {
                Ok(item) => body.push(item),
                Err(e) => {
                    self.push_error(e);
                    // Recover: skip to next line and continue, so
                    // one malformed item doesn't sink the whole file.
                    self.skip_to_next_line();
                }
            }
        }

        Ok(Script {
            name,
            parent,
            flags,
            body,
        })
    }

    /// Parse the `ScriptName <ident> [Extends <ident>] [flags…]`
    /// header line. Caller has already skipped leading newlines.
    fn parse_script_header(&mut self) -> Result<ScriptHeader, ParseError> {
        self.expect(&Token::KwScriptName, "ScriptName")?;
        // #5328 — FO4+ namespaced names (`DLC01:Foo`) are qualified idents
        // here as in type positions; a bare ident read only `DLC01` and left
        // `:Foo` as a stray token (a wrong parent, not just a missing one).
        self.expect_same_line("identifier (script name)")?;
        let name = self.parse_qualified_ident("script name")?;
        // #4763 — raw: `Extends Bar` on the next line is not this header's.
        let parent = if matches!(self.peek_raw(), Some(Token::KwExtends)) {
            self.advance().unwrap();
            self.expect_same_line("identifier (parent script name)")?;
            Some(self.parse_qualified_ident("parent script name")?)
        } else {
            None
        };
        // Flag loop — read any number of script-level flags. Unknown
        // flag tokens stop the loop (the caller will hit them at the
        // body-item dispatcher and emit a sensible error there).
        let mut flags = ScriptFlags::empty();
        loop {
            // #4472 — raw: a function's own `Native` on the next line must
            // not be consumed as a script flag (and silently stripped from
            // the function it belongs to).
            match self.peek_raw() {
                Some(Token::KwNative) => {
                    self.advance().unwrap();
                    flags |= ScriptFlags::NATIVE;
                }
                Some(Token::KwConst) => {
                    self.advance().unwrap();
                    flags |= ScriptFlags::CONST;
                }
                Some(Token::KwDebugOnly) => {
                    self.advance().unwrap();
                    flags |= ScriptFlags::DEBUG_ONLY;
                }
                Some(Token::KwHidden) => {
                    self.advance().unwrap();
                    flags |= ScriptFlags::HIDDEN;
                }
                // #5398 — `Conditional` is the standard Skyrim/FO4 script
                // flag; `BetaOnly` and `Default` are FO4's.
                Some(Token::KwConditional) => {
                    self.advance().unwrap();
                    flags |= ScriptFlags::CONDITIONAL;
                }
                Some(Token::KwBetaOnly) => {
                    self.advance().unwrap();
                    flags |= ScriptFlags::BETA_ONLY;
                }
                // `Default` is contextual, not a lexer keyword, so a
                // variable named `Default` stays an identifier everywhere
                // else.
                Some(Token::Ident(word)) if word.eq_ignore_ascii_case("default") => {
                    self.advance().unwrap();
                    flags |= ScriptFlags::DEFAULT;
                }
                _ => break,
            }
        }
        Ok((name, parent, flags))
    }

    /// Parse one top-level script item. Dispatches on the leading
    /// keyword (Import / Function / Event / Property / State / etc.)
    /// or falls through to the type-prefix path for variable and
    /// type-prefixed-property declarations.
    fn parse_script_item(&mut self) -> Result<Spanned<ScriptItem>, ParseError> {
        let (tok, start_span) = self
            .peek_with_span()
            .ok_or_else(|| ParseError::unexpected_eof("script item", self.current_span()))?;
        let tok = tok.clone();
        match tok {
            Token::KwImport => self.parse_import(start_span),
            Token::KwEvent => {
                let event = self.parse_event()?;
                let span = event.name.span;
                Ok(Spanned::new(ScriptItem::Event(event), span))
            }
            Token::KwState | Token::KwAuto => {
                let state = self.parse_state()?;
                let span = state.name.span;
                Ok(Spanned::new(ScriptItem::State(state), span))
            }
            Token::KwStruct => {
                let s = self.parse_struct()?;
                let span = s.name.span;
                Ok(Spanned::new(ScriptItem::Struct(s), span))
            }
            Token::KwCustomEvent => {
                self.advance().unwrap();
                let name = self.expect_ident_raw("custom event name")?;
                let span = name.span;
                self.expect_eol()?;
                Ok(Spanned::new(ScriptItem::CustomEvent(name.node), span))
            }
            Token::KwGroup => {
                let g = self.parse_group()?;
                let span = g.name.span;
                Ok(Spanned::new(ScriptItem::Group(g), span))
            }
            // Function form WITHOUT return type — `Function Foo()`.
            // Function form WITH return type comes through the
            // type-prefix path below.
            Token::KwFunction => {
                let func = self.parse_function(None)?;
                let span = func.name.span;
                Ok(Spanned::new(ScriptItem::Function(func), span))
            }
            // Type-prefix path — could be Variable, Property, or
            // typed Function. Disambiguate by what follows the type.
            _ => self.parse_type_prefixed_item(),
        }
    }

    /// `Import <qualified_ident> NEWLINE`.
    fn parse_import(&mut self, start_span: Span) -> Result<Spanned<ScriptItem>, ParseError> {
        self.advance().unwrap(); // `Import`
                                 // #5328 — `Import DLC01:Utils` names a namespaced script.
        self.expect_same_line("identifier (import target)")?;
        let name = self.parse_qualified_ident("import target")?;
        let span = start_span.merge(name.span);
        self.expect_eol()?;
        Ok(Spanned::new(ScriptItem::Import(name.node), span))
    }

    /// Disambiguate type-prefixed items. After parsing a type, the
    /// next token is:
    ///   - `Function` → typed Function (`Int Function Foo()`)
    ///   - `Property` → Property declaration
    ///   - `Ident` → Variable declaration (top-level field)
    fn parse_type_prefixed_item(&mut self) -> Result<Spanned<ScriptItem>, ParseError> {
        let ty = self.parse_type()?;
        // #4472 — raw: `Int` ⏎ `Property P = 5` must not glue into a
        // Property of type Int (nor the Function / variable variants).
        match self.peek_raw() {
            Some(Token::KwFunction) => {
                let func = self.parse_function(Some(ty))?;
                let span = func.name.span;
                Ok(Spanned::new(ScriptItem::Function(func), span))
            }
            Some(Token::KwProperty) => {
                let prop = self.parse_property(ty)?;
                let span = prop.name.span;
                Ok(Spanned::new(ScriptItem::Property(Box::new(prop)), span))
            }
            Some(Token::Ident(_)) => {
                // Top-level variable declaration.
                let name = self.expect_ident("variable name")?;
                // #4472 — raw: `Int Foo` ⏎ `= 5` must not glue the next
                // line's initializer onto the field.
                let initial_value = if self.check_raw(&Token::Eq) {
                    self.advance().unwrap();
                    Some(self.parse_expr()?)
                } else {
                    None
                };
                let (is_conditional, is_const) = self.parse_variable_flags();
                self.expect_eol()?;
                let span = ty.span.merge(name.span);
                Ok(Spanned::new(
                    ScriptItem::Variable(Variable {
                        ty,
                        name,
                        initial_value,
                        is_conditional,
                        is_const,
                        is_hidden: false,
                    }),
                    span,
                ))
            }
            other => {
                let span = self.current_span();
                Err(ParseError::unexpected_token(
                    "Function, Property, or variable name after type",
                    other.cloned(),
                    span,
                ))
            }
        }
    }

    fn parse_variable_flags(&mut self) -> (bool, bool) {
        let mut is_conditional = false;
        let mut is_const = false;
        loop {
            // #4763 — raw: a flag on the next line is not this variable's.
            match self.peek_raw() {
                Some(Token::KwConditional) => {
                    self.advance().unwrap();
                    is_conditional = true;
                }
                Some(Token::KwConst) => {
                    self.advance().unwrap();
                    is_const = true;
                }
                _ => break,
            }
        }
        (is_conditional, is_const)
    }

    /// `[type] Function IDENT ( [param_list] ) [flags] NEWLINE
    ///  block EndFunction NEWLINE`
    ///
    /// `Native` functions have no body — the EndFunction is omitted
    /// (and there's no NEWLINE before EndFunction either since the
    /// declaration ends after the flags).
    fn parse_function(
        &mut self,
        return_type: Option<Spanned<Type>>,
    ) -> Result<Function, ParseError> {
        let doc_comment = self.skip_newlines_collect_doc();
        self.expect(&Token::KwFunction, "Function")?;
        let name = self.expect_ident_raw("function name")?;
        let params = self.parse_param_list()?;
        let flags = self.parse_function_flags();
        self.expect_eol()?;
        // #5325 — the documented position is after the header. (The
        // `doc_comment` collected above is always `None` in practice: the
        // top-level item loop has already consumed any leading `{…}`.)
        let doc_comment = self.take_trailing_doc().or(doc_comment);
        let body = if flags.contains(FunctionFlags::NATIVE) {
            // Native functions have no body. The header is the
            // entire item.
            Vec::new()
        } else {
            let body = self.parse_block(&[Token::KwEndFunction])?;
            self.expect(&Token::KwEndFunction, "EndFunction")?;
            self.expect_eol()?;
            body
        };
        Ok(Function {
            return_type,
            name,
            params,
            flags,
            body,
            doc_comment,
        })
    }

    /// `Event IDENT ( [param_list] ) [flags] NEWLINE block EndEvent NEWLINE`.
    /// Events follow the same shape as functions but always return
    /// void and don't allow `Global` / `Native` (per Bethesda spec —
    /// but we accept the flags anyway and let semantic analysis flag
    /// the violation).
    fn parse_event(&mut self) -> Result<Event, ParseError> {
        let doc_comment = self.skip_newlines_collect_doc();
        self.expect(&Token::KwEvent, "Event")?;
        let name = self.parse_event_name()?;
        let params = self.parse_param_list()?;
        let flags = self.parse_function_flags();
        self.expect_eol()?;
        let doc_comment = self.take_trailing_doc().or(doc_comment);
        let body = self.parse_block(&[Token::KwEndEvent])?;
        self.expect(&Token::KwEndEvent, "EndEvent")?;
        self.expect_eol()?;
        Ok(Event {
            name,
            params,
            flags,
            body,
            doc_comment,
        })
    }

    /// An event's name: `IDENT`, or FO4's remote-event handler form
    /// `Sender.EventName` (`Event Actor.OnDeath(Actor akSender, …)`, also a
    /// custom event `Event MyQuestScript.MyEvent(…)`; the sender may be
    /// namespaced). #5328 / #5887 — the remote form is normalised to the
    /// compiler's mangled `Sender_EventName` spelling, which is what the
    /// `.pex` frontend (`::remote_Sender_Event`, prefix stripped) and the
    /// VM's handler matcher (`handler_in`) both use. A name-matching
    /// consumer looking for the script's own `OnDeath` still declines it
    /// (`Actor_OnDeath` ≠ `OnDeath`), and a `.psc`-sourced remote handler
    /// now binds exactly like its `.pex` twin.
    fn parse_event_name(&mut self) -> Result<Spanned<Identifier>, ParseError> {
        self.expect_same_line("identifier (event name)")?;
        let first = self.parse_qualified_ident("event name")?;
        if !self.check_raw(&Token::Dot) {
            return Ok(first);
        }
        self.advance_raw().unwrap(); // `.`
        let event = self.expect_ident_raw("remote event name")?;
        Ok(Spanned::new(
            Identifier::new(format!("{}_{}", first.node.0, event.node.0)),
            first.span.merge(event.span),
        ))
    }

    /// `( [Type IDENT ("=" expr)? ("," ...)?] )`
    fn parse_param_list(&mut self) -> Result<Vec<Param>, ParseError> {
        self.expect_raw(&Token::LParen, "(")?;
        let mut params = Vec::new();
        if matches!(self.peek(), Some(Token::RParen)) {
            self.advance().unwrap();
            return Ok(params);
        }
        loop {
            let ty = self.parse_type()?;
            let name = self.expect_ident("parameter name")?;
            let default = if matches!(self.peek(), Some(Token::Eq)) {
                self.advance().unwrap();
                Some(self.parse_expr()?)
            } else {
                None
            };
            params.push(Param { ty, name, default });
            match self.peek() {
                Some(Token::Comma) => {
                    self.advance().unwrap();
                }
                _ => break,
            }
        }
        self.expect(&Token::RParen, ")")?;
        Ok(params)
    }

    fn parse_function_flags(&mut self) -> FunctionFlags {
        let mut flags = FunctionFlags::empty();
        loop {
            // #4763 — raw: a flag on the next line is the body's, not the
            // signature's.
            match self.peek_raw() {
                Some(Token::KwGlobal) => {
                    self.advance().unwrap();
                    flags |= FunctionFlags::GLOBAL;
                }
                Some(Token::KwNative) => {
                    self.advance().unwrap();
                    flags |= FunctionFlags::NATIVE;
                }
                Some(Token::KwDebugOnly) => {
                    self.advance().unwrap();
                    flags |= FunctionFlags::DEBUG_ONLY;
                }
                Some(Token::KwBetaOnly) => {
                    self.advance().unwrap();
                    flags |= FunctionFlags::BETA_ONLY;
                }
                _ => break,
            }
        }
        flags
    }

    /// `type Property IDENT (= expr)? property_flag* NEWLINE` (short form)
    /// or
    /// `type Property IDENT NEWLINE function_or_event* EndProperty NEWLINE` (full form).
    fn parse_property(&mut self, ty: Spanned<Type>) -> Result<Property, ParseError> {
        let doc_comment = self.skip_newlines_collect_doc();
        self.expect(&Token::KwProperty, "Property")?;
        let name = self.expect_ident_raw("property name")?;
        // #4763 — raw: `P` ⏎ `= 5` must not glue into an initializer.
        let initial_value = if matches!(self.peek_raw(), Some(Token::Eq)) {
            self.advance().unwrap();
            Some(self.parse_expr()?)
        } else {
            None
        };
        let flags = self.parse_property_flags();
        self.expect_eol()?;
        let doc_comment = self.take_trailing_doc().or(doc_comment);

        // Auto / AutoReadOnly properties have no body — the
        // declaration ends with the newline. Full-form properties
        // have getter / setter functions between Property and
        // EndProperty.
        let (getter, setter) = if flags.contains(PropertyFlags::AUTO)
            || flags.contains(PropertyFlags::AUTO_READ_ONLY)
        {
            (None, None)
        } else {
            self.parse_property_accessors()?
        };

        Ok(Property {
            ty,
            name,
            flags,
            initial_value,
            getter,
            setter,
            doc_comment,
        })
    }

    /// #2656 (SCR-D4-NEW11-01) — matches on [`Self::peek_raw`], NOT
    /// [`Self::peek`]. `peek` skips `Token::Newline`, so a loop driven by
    /// it doesn't stop at the end of the property declaration line — it
    /// scans into subsequent lines looking for more flags. `Auto` is both
    /// a property flag AND the leading token of a top-level `Auto State`
    /// item, so a short-form property declaration immediately followed by
    /// `Auto State` had its `Auto` swallowed here, and `parse_state` built
    /// the state with `is_auto: false` — silently, no diagnostic. Per the
    /// grammar (`type Property IDENT (= expr)? property_flag* NEWLINE`),
    /// every flag is on the property's own line, so stopping at the raw
    /// next token being a `Newline` (rather than skipping past it) is
    /// exactly the intended boundary.
    fn parse_property_flags(&mut self) -> PropertyFlags {
        let mut flags = PropertyFlags::empty();
        loop {
            match self.peek_raw() {
                Some(Token::KwAuto) => {
                    self.advance_raw().unwrap();
                    flags |= PropertyFlags::AUTO;
                }
                Some(Token::KwAutoReadOnly) => {
                    self.advance_raw().unwrap();
                    flags |= PropertyFlags::AUTO_READ_ONLY;
                }
                Some(Token::KwConst) => {
                    self.advance_raw().unwrap();
                    flags |= PropertyFlags::CONST;
                }
                Some(Token::KwMandatory) => {
                    self.advance_raw().unwrap();
                    flags |= PropertyFlags::MANDATORY;
                }
                Some(Token::KwHidden) => {
                    self.advance_raw().unwrap();
                    flags |= PropertyFlags::HIDDEN;
                }
                Some(Token::KwConditional) => {
                    self.advance_raw().unwrap();
                    flags |= PropertyFlags::CONDITIONAL;
                }
                _ => break,
            }
        }
        flags
    }

    /// Full-form property: walk `Function` / `Event` accessors until
    /// `EndProperty`. A property has at most one getter + one setter;
    /// the parser identifies which is which by name convention
    /// (Get / Set) AND by signature (getter takes 0 args + returns
    /// the property type; setter takes 1 arg + returns void).
    /// M30.2's first iteration accepts any two functions and stores
    /// the first as `getter`, second as `setter` — semantic
    /// validation is M47.2 territory.
    fn parse_property_accessors(
        &mut self,
    ) -> Result<(Option<Function>, Option<Function>), ParseError> {
        let mut getter = None;
        let mut setter = None;
        // Accept an accessor into the first free slot. Shared by both
        // arms so the third-accessor diagnostic can't drift between them.
        fn place(
            getter: &mut Option<Function>,
            setter: &mut Option<Function>,
            func: Function,
        ) -> Option<ParseError> {
            if getter.is_none() {
                *getter = Some(func);
                None
            } else if setter.is_none() {
                *setter = Some(func);
                None
            } else {
                // Third accessor — error but keep parsing so the rest
                // of the script still loads.
                let span = func.name.span;
                Some(ParseError::unexpected_token(
                    "EndProperty after second accessor",
                    None,
                    span,
                ))
            }
        }

        loop {
            self.skip_newlines();
            // #2185 — must precede the catch-all arm, which cannot make
            // progress at EOF. Return the accessors parsed so far.
            if self.container_body_at_eof("EndProperty") {
                return Ok((getter, setter));
            }
            match self.peek() {
                Some(Token::KwEndProperty) => {
                    self.advance().unwrap();
                    self.expect_eol()?;
                    return Ok((getter, setter));
                }
                // #2188 — recover per accessor rather than propagating
                // via `?`. The bare `?` here discarded the entire
                // Property on a malformed setter, taking a getter that
                // had parsed with zero errors down with it — the same
                // shape #2125 fixed for State/Struct/Group but never
                // reached in this fourth container.
                Some(Token::KwFunction) => match self.parse_function(None) {
                    Ok(func) => {
                        if let Some(e) = place(&mut getter, &mut setter, func) {
                            self.push_error(e);
                        }
                    }
                    Err(e) => {
                        self.push_error(e);
                        self.skip_to_next_line();
                    }
                },
                // Type-prefixed function inside a property — `Int Function Get()`.
                _ => {
                    let ty = match self.parse_type() {
                        Ok(ty) => ty,
                        Err(e) => {
                            self.push_error(e);
                            self.skip_to_next_line();
                            continue;
                        }
                    };
                    match self.parse_function(Some(ty)) {
                        Ok(func) => {
                            if let Some(e) = place(&mut getter, &mut setter, func) {
                                self.push_error(e);
                            }
                        }
                        Err(e) => {
                            self.push_error(e);
                            self.skip_to_next_line();
                        }
                    }
                }
            }
        }
    }

    /// `[Auto] State IDENT NEWLINE state_item* EndState NEWLINE`.
    /// State items are functions or events.
    fn parse_state(&mut self) -> Result<State, ParseError> {
        let is_auto = if matches!(self.peek(), Some(Token::KwAuto)) {
            self.advance().unwrap();
            true
        } else {
            false
        };
        // #5021 — `Auto` ⏎ `State S` is not an auto state.
        if is_auto {
            self.expect_raw(&Token::KwState, "State")?;
        } else {
            self.expect(&Token::KwState, "State")?;
        }
        let name = self.expect_ident_raw("state name")?;
        self.expect_eol()?;
        let mut body = Vec::new();
        loop {
            self.skip_newlines();
            // #2185 — must precede the catch-all arm, which cannot make
            // progress at EOF. Return the members parsed so far.
            if self.container_body_at_eof("EndState") {
                return Ok(State {
                    name,
                    is_auto,
                    body,
                });
            }
            match self.peek() {
                Some(Token::KwEndState) => {
                    self.advance().unwrap();
                    self.expect_eol()?;
                    return Ok(State {
                        name,
                        is_auto,
                        body,
                    });
                }
                Some(Token::KwEvent) => match self.parse_event() {
                    Ok(ev) => {
                        let span = ev.name.span;
                        body.push(Spanned::new(StateItem::Event(ev), span));
                    }
                    // #2125 — recover per-item, mirroring parse_script's
                    // top-level loop: one bad function must not discard
                    // the whole State (including sibling functions parsed
                    // fine before/after it).
                    Err(e) => {
                        self.push_error(e);
                        self.skip_to_next_line();
                    }
                },
                Some(Token::KwFunction) => match self.parse_function(None) {
                    Ok(func) => {
                        let span = func.name.span;
                        body.push(Spanned::new(StateItem::Function(func), span));
                    }
                    Err(e) => {
                        self.push_error(e);
                        self.skip_to_next_line();
                    }
                },
                _ => {
                    // Try type-prefixed function (returning function).
                    let ty = match self.parse_type() {
                        Ok(ty) => ty,
                        Err(e) => {
                            self.push_error(e);
                            self.skip_to_next_line();
                            continue;
                        }
                    };
                    match self.parse_function(Some(ty)) {
                        Ok(func) => {
                            let span = func.name.span;
                            body.push(Spanned::new(StateItem::Function(func), span));
                        }
                        Err(e) => {
                            self.push_error(e);
                            self.skip_to_next_line();
                        }
                    }
                }
            }
        }
    }

    /// `Struct IDENT NEWLINE variable* EndStruct NEWLINE`.
    /// Struct members are typed fields; `Hidden` (#5398, the FO4 CK
    /// *Flag Reference*) is the one member-level flag annotation, set
    /// onto `Variable::is_hidden` here.
    fn parse_struct(&mut self) -> Result<Struct, ParseError> {
        self.expect(&Token::KwStruct, "Struct")?;
        let name = self.expect_ident_raw("struct name")?;
        self.expect_eol()?;
        // #5325 — trailing docs on the struct and on each member are
        // consumed (the AST has no field for them); left in place, the
        // member loop read each one as a malformed member.
        self.take_trailing_doc();
        let mut members = Vec::new();
        loop {
            self.skip_newlines();
            // #2185 — must precede the catch-all arm, which cannot make
            // progress at EOF. Return the members parsed so far.
            if self.container_body_at_eof("EndStruct") {
                return Ok(Struct { name, members });
            }
            match self.peek() {
                Some(Token::KwEndStruct) => {
                    self.advance().unwrap();
                    self.expect_eol()?;
                    return Ok(Struct { name, members });
                }
                _ => {
                    // #2125 — recover per-member rather than propagating
                    // via `?`, which would discard the whole Struct
                    // (including members parsed fine before/after it).
                    let mut var = match self.parse_variable_body(true) {
                        Ok(var) => var,
                        Err(e) => {
                            self.push_error(e);
                            self.skip_to_next_line();
                            continue;
                        }
                    };
                    // #5398 — a struct member may be `Hidden`; raw, so a
                    // flag on the next line is not this member's.
                    while matches!(self.peek_raw(), Some(Token::KwHidden)) {
                        self.advance().unwrap();
                        var.is_hidden = true;
                    }
                    if let Err(e) = self.expect_eol() {
                        self.push_error(e);
                        self.skip_to_next_line();
                        continue;
                    }
                    self.take_trailing_doc();
                    members.push(var);
                }
            }
        }
    }

    /// `Group IDENT [group_flag]* NEWLINE property* EndGroup NEWLINE`.
    fn parse_group(&mut self) -> Result<Group, ParseError> {
        self.expect(&Token::KwGroup, "Group")?;
        let name = self.expect_ident_raw("group name")?;
        let mut flags = GroupFlags::empty();
        loop {
            // #4763 — raw: a flag on the next line is not this group's.
            match self.peek_raw() {
                Some(Token::KwCollapsedOnRef) => {
                    self.advance().unwrap();
                    flags |= GroupFlags::COLLAPSED_ON_REF;
                }
                Some(Token::KwCollapsedOnBase) => {
                    self.advance().unwrap();
                    flags |= GroupFlags::COLLAPSED_ON_BASE;
                }
                // #5398 — contextual like the header's `Default`.
                Some(Token::Ident(word)) if word.eq_ignore_ascii_case("collapsed") => {
                    self.advance().unwrap();
                    flags |= GroupFlags::COLLAPSED;
                }
                _ => break,
            }
        }
        self.expect_eol()?;
        // #5325 — consumed like a struct's: `Group` has no doc field.
        self.take_trailing_doc();

        let mut properties = Vec::new();
        loop {
            self.skip_newlines();
            // #2185 — must precede the catch-all arm, which cannot make
            // progress at EOF. Return the properties parsed so far.
            if self.container_body_at_eof("EndGroup") {
                return Ok(Group {
                    name,
                    flags,
                    properties,
                });
            }
            match self.peek() {
                Some(Token::KwEndGroup) => {
                    self.advance().unwrap();
                    self.expect_eol()?;
                    return Ok(Group {
                        name,
                        flags,
                        properties,
                    });
                }
                _ => {
                    // #2125 — recover per-property rather than
                    // propagating via `?`, which would discard the whole
                    // Group (including properties parsed fine before/
                    // after it).
                    let ty = match self.parse_type() {
                        Ok(ty) => ty,
                        Err(e) => {
                            self.push_error(e);
                            self.skip_to_next_line();
                            continue;
                        }
                    };
                    match self.parse_property(ty) {
                        Ok(prop) => {
                            let span = prop.name.span;
                            properties.push(Spanned::new(prop, span));
                        }
                        Err(e) => {
                            self.push_error(e);
                            self.skip_to_next_line();
                        }
                    }
                }
            }
        }
    }

    // ── Recovery helpers ───────────────────────────────────────────

    /// Termination guard for a container-body recovery loop
    /// (`State` / `Struct` / `Group` / `Property`).
    ///
    /// Returns `true` — meaning "stop looping" — when the token stream
    /// ran out before the container's closing keyword. Callers must
    /// `break` on `true` and return whatever children they collected;
    /// the pushed error carries the diagnostic.
    ///
    /// # Why this has to exist (#2185)
    ///
    /// Each of those loops recovers *per child* rather than propagating
    /// via `?` (#2125), so one bad member no longer discards its
    /// siblings. But the bare `?` those loops used to have was also
    /// their only termination condition at EOF, and #2125 removed it
    /// without replacing it. At genuine EOF `peek()` returns `None`,
    /// which falls into the catch-all arm; that arm calls `parse_type`
    /// / `parse_variable_body`, which fail *without consuming a token*
    /// (`parse_base_type` returns `unexpected_eof` before touching
    /// `self.pos`); the handler then calls [`skip_to_next_line`], whose
    /// `advance_raw` also returns `None` immediately at EOF. Nothing
    /// advances `self.pos`, so the loop spins at 100% CPU forever —
    /// reachable from any truncated `.psc`, i.e. a denial of service on
    /// untrusted input.
    ///
    /// [`skip_to_next_line`]: Self::skip_to_next_line
    fn container_body_at_eof(&mut self, expected_end: &str) -> bool {
        if self.at_eof() {
            let span = self.current_span();
            self.push_error(ParseError::unexpected_eof(expected_end, span));
            true
        } else {
            false
        }
    }

    /// Skip to the start of the next line after an error. Consumes raw
    /// tokens up to and including the next `Newline` (or EOF).
    ///
    /// SCR-D4-02: this used `peek()`/`advance()`, which skip Newlines — so the
    /// `Newline` arm was dead and recovery ran to EOF, discarding the whole
    /// rest of the file after one recoverable error. Walk *raw* tokens so the
    /// line boundary is actually found and the next top-level item still
    /// parses.
    fn skip_to_next_line(&mut self) {
        while let Some((tok, _)) = self.advance_raw() {
            if matches!(tok, Token::Newline) {
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lexer::lex;

    fn parse(src: &str) -> Script {
        let (tokens, _errs) = lex(src);
        let mut parser = Parser::new(tokens);
        let script = parser.parse_script().expect("parse_script must succeed");
        if !parser.errors().is_empty() {
            panic!(
                "parse_script left {} recovered errors: {:#?}",
                parser.errors().len(),
                parser.errors()
            );
        }
        script
    }

    // #4472 — the six newline-gluing regression shapes. Each input has at
    // least one line that is INVALID as a continuation; the parser must
    // never glue it into the previous construct with zero errors. The
    // assertions pin the non-glued shape (and, for the header-flag case,
    // that the flag stays on its own construct).
    /// #4472 — like `parse`, but tolerant of recovered errors: the
    /// newline-gluing fixtures deliberately contain invalid lines, and the
    /// fix's contract is "no glue, errors recovered per-statement", not
    /// "zero errors".
    fn parse_recovering(src: &str) -> Script {
        let (tokens, _errs) = lex(src);
        let mut parser = Parser::new(tokens);
        parser
            .parse_script()
            .expect("parse_script must not fail fatally")
    }

    #[test]
    fn minimal_script_header() {
        let src = "ScriptName Foo\n";
        let s = parse(src);
        assert_eq!(s.name.node.0, "Foo");
        assert!(s.parent.is_none());
        assert!(s.flags.is_empty());
        assert!(s.body.is_empty());
    }

    /// #5322 (PEX-D4-2026-10-05-01) — the audit probe: `If f is Actor`
    /// documented FO4 syntax. Pre-fix `is` lexed as an identifier, the
    /// condition ended at `f`, and the tail was glued into a fabricated
    /// `VarDecl { ty: "is", name: "Actor" }` with ZERO errors. Now `is`
    /// is the type-test operator and the `If` body stays empty.
    #[test]
    fn fo4_is_condition_parses_as_a_type_test() {
        let s = parse(
            "ScriptName T\n\
             Function F()\n\
             If f is Actor\n\
             EndIf\n\
             EndFunction\n",
        );
        let Some(ScriptItem::Function(func)) = s.body.first().map(|item| &item.node) else {
            panic!("expected a function item");
        };
        let Some(stmt) = func.body.first() else {
            panic!("expected the If statement");
        };
        let Stmt::If {
            condition,
            body,
            elseif_clauses,
            else_body,
        } = &stmt.node
        else {
            panic!("expected Stmt::If, got {:?}", stmt.node);
        };
        assert!(
            matches!(&condition.node, Expr::Is { .. }),
            "condition must be the type-test form, got {:?}",
            condition.node
        );
        assert!(body.is_empty(), "no fabricated statements in the If body");
        assert!(elseif_clauses.is_empty() && else_body.is_none());
    }

    /// SCR-D4-02 (#1734) — after a recoverable error in the FIRST top-level
    /// item, recovery must resume at the next line so the SECOND item still
    /// parses. Pre-fix `skip_to_next_line` walked to EOF and dropped it.
    #[test]
    fn recovers_at_next_line_after_first_item_errors() {
        let src = "\
ScriptName Foo

Int Property = 5 Auto
Int Property GoodProp = 5 Auto
";
        let (tokens, _errs) = lex(src);
        let mut parser = Parser::new(tokens);
        let script = parser.parse_script().expect("header parses");

        // The first item (`Int Property = …`, missing name) errored…
        assert!(
            !parser.errors().is_empty(),
            "the malformed first item should have recovered an error"
        );
        // …and the second item still parsed (would be empty if recovery ran
        // to EOF).
        assert!(
            !script.body.is_empty(),
            "the second top-level item must parse after recovery, not be \
             skipped to EOF"
        );
    }

    #[test]
    fn script_header_with_extends_and_flags() {
        let src = "ScriptName Foo Extends Quest Native Hidden\n";
        let s = parse(src);
        assert_eq!(s.name.node.0, "Foo");
        assert_eq!(s.parent.unwrap().node.0, "Quest");
        assert!(s.flags.contains(ScriptFlags::NATIVE));
        assert!(s.flags.contains(ScriptFlags::HIDDEN));
    }

    /// #5398 (PEX-D4-2026-10-08-01) — the CK script flags the header loop
    /// rejected: `Conditional` (1,182 vanilla script objects), `BetaOnly`
    /// and `Default`, each parsing with zero errors and landing in the AST.
    #[test]
    fn script_header_accepts_conditional_beta_only_and_default() {
        let s = parse("ScriptName DialogueFollowerScript extends Quest Conditional\n");
        assert!(s.flags.contains(ScriptFlags::CONDITIONAL));
        let s = parse("ScriptName T extends Quest Const Hidden Conditional\n");
        assert_eq!(
            s.flags,
            ScriptFlags::CONST | ScriptFlags::HIDDEN | ScriptFlags::CONDITIONAL
        );
        assert!(parse("ScriptName T BetaOnly\n")
            .flags
            .contains(ScriptFlags::BETA_ONLY));
        assert!(parse("ScriptName T default\n")
            .flags
            .contains(ScriptFlags::DEFAULT));
    }

    /// #5398 — `Default` / `Collapsed` are contextual, so they stay valid
    /// identifiers outside their flag positions.
    #[test]
    fn default_and_collapsed_remain_identifiers() {
        let s = parse(
            "ScriptName T\nInt Default = 1\nInt Collapsed\nFunction F()\nCollapsed = Default + 1\nEndFunction\n",
        );
        assert!(s.flags.is_empty());
    }

    /// #5398 — group `Collapsed` and struct-member `Hidden` (FO4 CK *Flag
    /// Reference*) parse with zero errors.
    #[test]
    fn group_collapsed_and_hidden_struct_members_parse() {
        let s = parse(
            "ScriptName T\nGroup G Collapsed\nInt Property P Auto\nEndGroup\nStruct S\nFloat a\nFloat b Hidden\nEndStruct\n",
        );
        let mut saw_group = false;
        let mut saw_struct = false;
        for item in &s.body {
            match &item.node {
                ScriptItem::Group(g) => {
                    saw_group = true;
                    assert_eq!(g.flags, GroupFlags::COLLAPSED);
                }
                ScriptItem::Struct(st) => {
                    saw_struct = true;
                    let hidden: Vec<bool> = st.members.iter().map(|m| m.is_hidden).collect();
                    assert_eq!(hidden, vec![false, true]);
                }
                _ => {}
            }
        }
        assert!(saw_group && saw_struct);
    }

    #[test]
    fn parse_event_with_body() {
        let src = "\
ScriptName Foo

Event OnActivate(ObjectReference akActionRef)
  Return
EndEvent
";
        let s = parse(src);
        assert_eq!(s.body.len(), 1);
        match &s.body[0].node {
            ScriptItem::Event(ev) => {
                assert_eq!(ev.name.node.0, "OnActivate");
                assert_eq!(ev.params.len(), 1);
                assert_eq!(ev.params[0].name.node.0, "akActionRef");
                assert_eq!(ev.body.len(), 1);
            }
            other => panic!("expected Event, got {other:?}"),
        }
    }

    #[test]
    fn parse_typed_function_with_return() {
        let src = "\
ScriptName Foo

Int Function Add(Int a, Int b)
  Return a + b
EndFunction
";
        let s = parse(src);
        assert_eq!(s.body.len(), 1);
        match &s.body[0].node {
            ScriptItem::Function(func) => {
                assert_eq!(func.name.node.0, "Add");
                assert!(matches!(
                    func.return_type.as_ref().map(|t| &t.node),
                    Some(Type::Int)
                ));
                assert_eq!(func.params.len(), 2);
            }
            other => panic!("expected Function, got {other:?}"),
        }
    }

    #[test]
    fn parse_native_function_no_body() {
        let src = "\
ScriptName Foo

Float Function GetRange() Native Global
";
        let s = parse(src);
        match &s.body[0].node {
            ScriptItem::Function(func) => {
                assert_eq!(func.name.node.0, "GetRange");
                assert!(func.flags.contains(FunctionFlags::NATIVE));
                assert!(func.flags.contains(FunctionFlags::GLOBAL));
                assert!(func.body.is_empty());
            }
            other => panic!("expected Native Function, got {other:?}"),
        }
    }

    #[test]
    fn parse_auto_property_with_initializer() {
        let src = "\
ScriptName Foo

Float Property duration = 0.25 Auto
";
        let s = parse(src);
        match &s.body[0].node {
            ScriptItem::Property(p) => {
                assert_eq!(p.name.node.0, "duration");
                assert!(p.flags.contains(PropertyFlags::AUTO));
                let init = p.initial_value.as_ref().unwrap();
                assert!(matches!(init.node, Expr::FloatLit(_)));
            }
            other => panic!("expected Property, got {other:?}"),
        }
    }

    #[test]
    fn parse_state_with_event() {
        let src = "\
ScriptName Foo

Auto State waiting
  Event OnActivate(ObjectReference a)
    Return
  EndEvent
EndState
";
        let s = parse(src);
        match &s.body[0].node {
            ScriptItem::State(state) => {
                assert!(state.is_auto);
                assert_eq!(state.name.node.0, "waiting");
                assert_eq!(state.body.len(), 1);
                assert!(matches!(state.body[0].node, StateItem::Event(_)));
            }
            other => panic!("expected State, got {other:?}"),
        }
    }

    // ── #2656 (SCR-D4-NEW11-01) — short-form property flags must not
    // reach across the newline into a following `Auto State` ──────

    fn find_state<'a>(s: &'a Script, name: &str) -> &'a State {
        s.body
            .iter()
            .find_map(|item| match &item.node {
                ScriptItem::State(state) if state.name.node.0 == name => Some(state),
                _ => None,
            })
            .unwrap_or_else(|| panic!("no state named {name:?} in parsed script"))
    }

    /// Case A (the bug). A short-form `Auto` property immediately
    /// followed by `Auto State` — pre-fix, `parse_property_flags`
    /// scanned past the property's own newline and consumed the
    /// state's `Auto`, so `Waiting.is_auto` came out `false` with zero
    /// reported errors.
    #[test]
    fn property_immediately_before_auto_state_does_not_swallow_its_auto() {
        let src = "\
ScriptName Foo

Int Property Bar = 5 Auto

Auto State Waiting
EndState
";
        let s = parse(src);
        assert!(
            find_state(&s, "Waiting").is_auto,
            "the state's own Auto must not be consumed by the preceding \
             property's flag loop (#2656)"
        );
    }

    /// Case B (control). The same adjacency, but a plain (non-Auto)
    /// `State` — must read `is_auto == false`, so this and case A are
    /// verified to produce genuinely DIFFERENT ASTs. Pre-fix, A and B
    /// produced byte-identical ASTs (both `false`) because the bug
    /// swallowed A's `Auto` regardless of what state followed.
    #[test]
    fn property_immediately_before_plain_state_reports_not_auto() {
        let src = "\
ScriptName Foo

Int Property Bar = 5 Auto

State Waiting
EndState
";
        let s = parse(src);
        assert!(!find_state(&s, "Waiting").is_auto);
    }

    /// Case C. A `Function` item between the property and the `Auto
    /// State` already broke the buggy loop pre-fix (`Function` isn't a
    /// flag token) — pinned so a future refactor can't silently
    /// reintroduce a wider reach that this case would have caught.
    #[test]
    fn property_before_auto_state_separated_by_function_stays_auto() {
        let src = "\
ScriptName Foo

Int Property Bar = 5 Auto

Function DoNothing()
EndFunction

Auto State Waiting
EndState
";
        let s = parse(src);
        assert!(find_state(&s, "Waiting").is_auto);
    }

    /// Case D. A full-form property (its own `EndProperty` terminates
    /// `parse_property_accessors` before `parse_state` ever runs) — was
    /// already safe pre-fix, pinned as a control.
    #[test]
    fn full_form_property_before_auto_state_stays_auto() {
        let src = "\
ScriptName Foo

Int Property Bar
  Int Function GetBar()
    Return 5
  EndFunction
EndProperty

Auto State Waiting
EndState
";
        let s = parse(src);
        assert!(find_state(&s, "Waiting").is_auto);
    }

    /// Case E. A top-level variable declaration between the property
    /// and the `Auto State` — also already safe pre-fix (`Ident` isn't
    /// a flag token either), pinned as a control.
    #[test]
    fn property_before_auto_state_separated_by_variable_stays_auto() {
        let src = "\
ScriptName Foo

Int Property Bar = 5 Auto

Int SomeVar = 0

Auto State Waiting
EndState
";
        let s = parse(src);
        assert!(find_state(&s, "Waiting").is_auto);
    }

    /// #2125 — a parser-level error in ONE function inside a `State` must
    /// not discard the whole `State`. Pre-fix, `parse_state`'s bare `?`
    /// propagation on the child-function parse unwound the entire
    /// `ScriptItem::State`, including `FunctionA` (which parses with zero
    /// errors) — the state never appeared in `s.body` at all, and
    /// `FunctionC` only survived by accident (misparsed as a top-level
    /// function outside the state once line-recovery happened to resync
    /// on its `Function` keyword).
    #[test]
    fn parser_error_in_one_state_function_does_not_drop_sibling_functions_or_the_state() {
        let src = "\
ScriptName Test Extends ObjectReference

State MyState
    Function FunctionA()
        int a = 1
    EndFunction
    Function FunctionB()
        int x = )
    EndFunction
    Function FunctionC()
        int c = 3
    EndFunction
EndState
";
        let (tokens, _errs) = lex(src);
        let mut parser = Parser::new(tokens);
        let script = parser.parse_script().expect("header parses");

        assert!(
            !parser.errors().is_empty(),
            "FunctionB's malformed literal must still recover an error"
        );

        let state = script
            .body
            .iter()
            .find_map(|item| match &item.node {
                ScriptItem::State(state) if state.name.node.0 == "MyState" => Some(state),
                _ => None,
            })
            .expect(
                "MyState must still appear in the script body — a bad function \
                 inside it must not discard the whole State",
            );

        let fn_names: Vec<&str> = state
            .body
            .iter()
            .filter_map(|item| match &item.node {
                StateItem::Function(f) => Some(f.name.node.0.as_str()),
                _ => None,
            })
            .collect();
        assert!(
            fn_names.contains(&"FunctionA"),
            "FunctionA has zero errors and must survive inside MyState; got {fn_names:?}"
        );
        assert!(
            fn_names.contains(&"FunctionC"),
            "FunctionC must survive inside MyState (not re-parented to \
             top level); got {fn_names:?}"
        );
    }

    #[test]
    fn parse_import_statement() {
        let src = "\
ScriptName Foo

Import Debug
";
        let s = parse(src);
        match &s.body[0].node {
            ScriptItem::Import(name) => assert_eq!(name.0, "Debug"),
            other => panic!("expected Import, got {other:?}"),
        }
    }

    #[test]
    fn parse_full_rumble_on_activate_translation() {
        // A skeleton with the shape of the script that motivated M30.2.
        let src = "\
ScriptName defaultRumbleOnActivate Extends ObjectReference

Float Property cameraIntensity = 0.4 Auto
Float Property duration = 0.5 Auto
Bool Property repeatable = True Auto
Float Property shakeLeft = 0.3 Auto
Float Property shakeRight = 0.6 Auto

Auto State active
  Event OnActivate(ObjectReference actronaut)
    Return
  EndEvent
EndState

State busy
  Event OnActivate(ObjectReference actronaut)
  EndEvent
EndState

State inactive
  Event OnActivate(ObjectReference actronaut)
  EndEvent
EndState
";
        let s = parse(src);
        assert_eq!(s.name.node.0, "defaultRumbleOnActivate");
        assert_eq!(s.parent.unwrap().node.0, "ObjectReference");
        // 5 properties + 3 states = 8 items.
        assert_eq!(s.body.len(), 8);
        let prop_count = s
            .body
            .iter()
            .filter(|i| matches!(i.node, ScriptItem::Property(_)))
            .count();
        let state_count = s
            .body
            .iter()
            .filter(|i| matches!(i.node, ScriptItem::State(_)))
            .count();
        assert_eq!(prop_count, 5);
        assert_eq!(state_count, 3);
    }

    // ── #2185 / #2188 — container-body recovery-loop termination ────

    /// Parse `src` on a worker thread, failing the test if it does not
    /// finish within `SECS`. The #2185 bug is an *infinite loop*, not a
    /// wrong result, so a plain call would hang the whole suite forever
    /// rather than fail — the bounded harness is the assertion.
    fn parse_bounded(src: &'static str) -> (Script, Vec<ParseError>) {
        use std::sync::mpsc;
        use std::time::Duration;

        const SECS: u64 = 10;
        let (tx, rx) = mpsc::channel();
        let handle = std::thread::spawn(move || {
            let (tokens, _errs) = lex(src);
            let mut parser = Parser::new(tokens);
            let script = parser.parse_script();
            let _ = tx.send((script, parser.errors().to_vec()));
        });

        match rx.recv_timeout(Duration::from_secs(SECS)) {
            Ok((Ok(script), errors)) => {
                handle.join().expect("parser thread panicked");
                (script, errors)
            }
            Ok((Err(e), _)) => panic!("parse_script returned a hard error: {e:?}"),
            Err(_) => panic!(
                "parse_script did not terminate within {SECS}s — the container-body \
                 recovery loop is spinning without consuming a token (#2185). At EOF the \
                 catch-all arm's parse_type/parse_variable_body fails without advancing \
                 self.pos, and skip_to_next_line consumes nothing either."
            ),
        }
    }

    /// #2185 — an unterminated `State` must terminate the parse, not spin.
    ///
    /// Reachable from any truncated `.psc` (transfer cutoff, disk
    /// corruption, a mod author omitting one keyword), so the pre-fix
    /// behaviour was a denial of service on untrusted input. Note this
    /// did *not* hang before #2125: the bare `?` propagated the EOF
    /// error and unwound: that fix removed the loop's only termination
    /// condition without replacing it.
    #[test]
    fn unterminated_state_terminates_instead_of_hanging() {
        let (script, errors) = parse_bounded("ScriptName Foo\n\nState MyState\n");
        assert!(
            !errors.is_empty(),
            "the missing EndState must surface a recovered error"
        );
        assert_eq!(script.name.node.0, "Foo");
    }

    /// #2185 — same shape for `Struct` / `EndStruct`.
    #[test]
    fn unterminated_struct_terminates_instead_of_hanging() {
        let (_script, errors) = parse_bounded("ScriptName Foo\n\nStruct Point\n    Int X\n");
        assert!(
            !errors.is_empty(),
            "the missing EndStruct must surface a recovered error"
        );
    }

    /// #2185 — same shape for `Group` / `EndGroup`.
    #[test]
    fn unterminated_group_terminates_instead_of_hanging() {
        let (_script, errors) = parse_bounded("ScriptName Foo\n\nGroup MyGroup\n");
        assert!(
            !errors.is_empty(),
            "the missing EndGroup must surface a recovered error"
        );
    }

    /// #2185 — `parse_property_accessors` is the fourth container, which
    /// the #2125 fix never reached; it must not hang either.
    #[test]
    fn unterminated_property_accessors_terminate_instead_of_hanging() {
        let (_script, errors) =
            parse_bounded("ScriptName Foo\n\nInt Property Foo\n    Int Function Get()\n");
        assert!(
            !errors.is_empty(),
            "the missing EndProperty must surface a recovered error"
        );
    }

    /// #2188 — a malformed setter must not take a valid getter with it.
    ///
    /// Pre-fix, `parse_property_accessors`'s bare `?` propagated up
    /// through `parse_property` -> `parse_type_prefixed_item` ->
    /// `parse_script_item`, discarding the entire `ScriptItem::Property`
    /// — so a `Get()` that parsed with zero errors vanished from the AST
    /// and no diagnostic named the property.
    #[test]
    fn malformed_setter_keeps_the_valid_getter() {
        let src = "\
ScriptName Test

Int Property MyProp
    Int Function Get()
        return 42
    EndFunction
    Function Set(Int value)
        int x = )
    EndFunction
EndProperty
";
        let (script, errors) = parse_bounded(src);
        assert!(
            !errors.is_empty(),
            "the malformed setter body must still recover an error"
        );

        let prop = script
            .body
            .iter()
            .find_map(|item| match &item.node {
                ScriptItem::Property(p) => Some(p),
                _ => None,
            })
            .expect(
                "the Property must survive a malformed setter — pre-#2188 the bare `?` \
                 discarded the whole property, valid getter included",
            );

        assert_eq!(prop.name.node.0, "MyProp");
        assert!(
            prop.getter.is_some(),
            "the getter parsed with zero errors and must be retained"
        );
    }

    // ── #4472 — newline-gluing regressions ──
    // Each fixture has at least one line that is INVALID as a continuation;
    // the parser must never glue it into the previous construct with zero
    // errors. The assertions pin the non-glued shape.

    /// Site 1 (mod.rs): `foo` on one line, `:bar()` on the next must not
    /// merge into the qualified name `foo:bar`.
    #[test]
    fn a_colon_on_the_next_line_does_not_qualify_the_previous_ident() {
        // `:bar()` alone is invalid source, so recovered errors are
        // EXPECTED — the assertion is that no glued `foo:bar()` call
        // materialises.
        let script = parse_recovering("ScriptName T\nEvent E()\nfoo\n:bar()\nEndEvent\n");
        // The glued call would carry the merged qualified identifier
        // `foo:bar` somewhere in the AST — search the whole script's debug
        // render so the assertion is shape-agnostic to how the recovery
        // partitions the (invalid) body.
        let rendered = format!("{script:?}");
        assert!(
            !rendered.contains("foo:bar"),
            "the two lines must not merge into one `foo:bar()` call (#4472)"
        );
    }

    /// Site 2 (mod.rs): `Actor` ending a line must not take a next-line
    /// array suffix.
    #[test]
    fn brackets_on_the_next_line_do_not_array_type_the_previous_type() {
        let script = parse("ScriptName T\nEvent E()\nActor\nx = None\nEndEvent\n");
        let ScriptItem::Event(ev) = &script.body[0].node else {
            panic!("expected the event");
        };
        for stmt in &ev.body {
            if let Stmt::VarDecl(v) = &stmt.node {
                assert!(
                    !matches!(&v.ty.node, Type::Array(_)),
                    "the next line's brackets must not array-type `Actor` (#4472)"
                );
            }
        }
    }

    /// Site 3 (stmt.rs): `x` ending a line must not take `= 5` from the
    /// next line — a recovered error must surface, not a glued Assign.
    #[test]
    fn an_assign_operator_on_the_next_line_does_not_assign_the_previous_expr() {
        let (tokens, _errs) = lex("ScriptName T\nEvent E()\nx\n= 5\nEndEvent\n");
        let mut parser = Parser::new(tokens);
        let _ = parser.parse_script();
        assert!(
            !parser.errors().is_empty(),
            "`x` on one line and `= 5` on the next must surface a recovered error, \
             not a silently-glued Assign (#4472)"
        );
    }

    /// Site 4 (stmt.rs): `Foo` ending a line must not claim `bar = 1` from
    /// the next line as a Foo-typed variable declaration.
    #[test]
    fn a_type_name_on_its_own_line_does_not_declare_the_next_lines_variable() {
        let script = parse("ScriptName T\nEvent E()\nFoo\nbar = 1\nEndEvent\n");
        let ScriptItem::Event(ev) = &script.body[0].node else {
            panic!("expected the event");
        };
        for stmt in &ev.body {
            if let Stmt::VarDecl(v) = &stmt.node {
                assert_ne!(
                    v.ty.node,
                    Type::Object(Identifier::new(String::from("Foo"))),
                    "`Foo` must not become a VarDecl's type across the line break (#4472)"
                );
            }
        }
    }

    /// Site 5 (script.rs): a `Native` on its own line belongs to the
    /// FUNCTION that follows it, not to the script header's flag set.
    #[test]
    fn a_flag_on_the_next_line_belongs_to_the_function_not_the_header() {
        // `Native` on its own line is malformed (the compiler authors
        // `Native Function F()` on one line), so recovered errors are
        // expected. The MISATTRIBUTION is what must be gone: the header
        // keeps no NATIVE bit.
        let script = parse_recovering("ScriptName T\nNative\nFunction F()\nEndFunction\n");
        assert!(
            !script.flags.contains(ScriptFlags::NATIVE),
            "the header must not swallow the next line's Native flag (#4472)"
        );
    }

    /// Site 6 (script.rs): `Property` on the next line is not the
    /// continuation of a lone `Int`.
    #[test]
    fn a_property_on_the_next_line_is_not_a_lone_types_continuation() {
        let script = parse_recovering("ScriptName T\nInt\nProperty P = 5 Auto\nEndProperty\n");
        for item in &script.body {
            if let ScriptItem::Property(prop) = &item.node {
                assert!(
                    !matches!(&prop.ty.node, Type::Int),
                    "`Int` on its own line must not become the property's type (#4472)"
                );
            }
        }
    }

    // ── #4763 — the seven newline-gluing sites #4472 left behind ──
    // Same contract as the #4472 block above: each fixture has a line that is
    // INVALID as a continuation, so a recovered error is required AND the
    // glued shape must be absent.

    /// Parse, returning the recovered script and how many errors surfaced.
    fn parse_counting_errors(src: &str) -> (Script, usize) {
        let (tokens, _errs) = lex(src);
        let mut parser = Parser::new(tokens);
        let script = parser
            .parse_script()
            .expect("parse_script must not fail fatally");
        let errors = parser.errors().len();
        (script, errors)
    }

    fn function_bodies(script: &Script) -> impl Iterator<Item = &Spanned<Stmt>> {
        script.body.iter().flat_map(|item| match &item.node {
            ScriptItem::Function(f) => f.body.iter(),
            _ => [].iter(),
        })
    }

    #[test]
    fn extends_on_the_next_line_does_not_set_the_parent() {
        let (script, errors) =
            parse_counting_errors("ScriptName Foo\nExtends Bar\nFunction F()\nEndFunction\n");
        assert!(
            script.parent.is_none(),
            "next-line `Extends` glued into the header (#4763)"
        );
        assert!(errors > 0, "the stray `Extends` line must surface an error");
    }

    #[test]
    fn a_const_on_the_next_line_does_not_flag_the_variable() {
        let (script, errors) =
            parse_counting_errors("ScriptName T\nInt Foo\nConst\nFunction F()\nEndFunction\n");
        for item in &script.body {
            if let ScriptItem::Variable(v) = &item.node {
                assert!(
                    !v.is_const,
                    "next-line `Const` glued into `Int Foo` (#4763)"
                );
            }
        }
        assert!(errors > 0, "the stray `Const` line must surface an error");
    }

    #[test]
    fn a_global_on_the_next_line_does_not_flag_the_function() {
        let (script, errors) =
            parse_counting_errors("ScriptName T\nFunction F()\nGlobal\nEndFunction\n");
        for item in &script.body {
            if let ScriptItem::Function(f) = &item.node {
                assert!(
                    !f.flags.contains(FunctionFlags::GLOBAL),
                    "next-line `Global` glued into the signature (#4763)"
                );
            }
        }
        assert!(errors > 0, "the stray `Global` line must surface an error");
    }

    #[test]
    fn an_initializer_on_the_next_line_does_not_init_the_property() {
        let (script, errors) = parse_counting_errors(
            "ScriptName T\nInt Property P\n= 5 Auto\nFunction F()\nEndFunction\n",
        );
        for item in &script.body {
            if let ScriptItem::Property(p) = &item.node {
                assert!(
                    p.initial_value.is_none(),
                    "next-line `= 5` glued into P (#4763)"
                );
                assert!(
                    !p.flags.contains(PropertyFlags::AUTO),
                    "next-line `Auto` glued into P"
                );
            }
        }
        assert!(
            errors > 0,
            "the stray `= 5 Auto` line must surface an error"
        );
    }

    #[test]
    fn a_collapsed_flag_on_the_next_line_does_not_flag_the_group() {
        let (script, errors) = parse_counting_errors(
            "ScriptName T\nGroup G\nCollapsedOnRef\nInt Property P Auto\nEndGroup\n",
        );
        for item in &script.body {
            if let ScriptItem::Group(g) = &item.node {
                assert!(
                    g.flags.is_empty(),
                    "next-line `CollapsedOnRef` glued into G (#4763)"
                );
            }
        }
        assert!(
            errors > 0,
            "the stray `CollapsedOnRef` line must surface an error"
        );
    }

    #[test]
    fn an_initializer_on_the_next_line_does_not_init_an_object_typed_local() {
        let (script, errors) =
            parse_counting_errors("ScriptName T\nFunction F()\nActor x\n= None\nEndFunction\n");
        for stmt in function_bodies(&script) {
            if let Stmt::VarDecl(v) = &stmt.node {
                assert!(
                    v.initial_value.is_none(),
                    "next-line `= None` glued into x (#4763)"
                );
            }
        }
        assert!(errors > 0, "the stray `= None` line must surface an error");
    }

    /// `parse_variable_body` backs both of these call sites.
    #[test]
    fn an_initializer_on_the_next_line_does_not_init_a_keyword_local_or_struct_member() {
        let (script, errors) =
            parse_counting_errors("ScriptName T\nFunction F()\nInt x\n= 5\nEndFunction\n");
        for stmt in function_bodies(&script) {
            if let Stmt::VarDecl(v) = &stmt.node {
                assert!(
                    v.initial_value.is_none(),
                    "next-line `= 5` glued into x (#4763)"
                );
            }
        }
        assert!(
            errors > 0,
            "the stray local `= 5` line must surface an error"
        );

        let (script, errors) =
            parse_counting_errors("ScriptName T\nStruct S\nInt a\n= 5\nEndStruct\n");
        for item in &script.body {
            if let ScriptItem::Struct(s) = &item.node {
                for member in &s.members {
                    assert!(
                        member.initial_value.is_none(),
                        "next-line `= 5` glued into a"
                    );
                }
            }
        }
        assert!(
            errors > 0,
            "the stray struct `= 5` line must surface an error"
        );
    }

    /// Guard the other direction: the single-line forms still parse clean.
    #[test]
    fn single_line_forms_of_the_4763_sites_still_parse() {
        let src = "ScriptName Foo Extends Bar\n\
                   Int V = 1 Const\n\
                   Int Property P = 5 Auto\n\
                   Group G CollapsedOnRef\nInt Property Q Auto\nEndGroup\n\
                   Struct S\nInt a = 5\nEndStruct\n\
                   Function F() Global\nActor x = None\nInt y = 2\nEndFunction\n";
        let (script, errors) = parse_counting_errors(src);
        assert_eq!(errors, 0, "{script:#?}");
        assert!(script.parent.is_some());
    }

    // ── #5021 — a keyword's mandatory operand must share its line ──
    // `expect` / `expect_ident` skip newlines, so each keyword below used to
    // pull its operand up from the next line with zero errors.

    /// Every probe from the #5021 report: each must now surface an error.
    #[test]
    fn a_mandatory_operand_on_the_next_line_is_an_error() {
        let fn_body = |line: &str| format!("ScriptName T\nFunction F()\n{line}\nEndFunction\n");
        let probes = [
            "ScriptName\nFoo\n".to_string(),
            "ScriptName Foo Extends\nBar\n".to_string(),
            "ScriptName T\nImport\nDebug\n".to_string(),
            "ScriptName T\nFunction\nF()\nEndFunction\n".to_string(),
            "ScriptName T\nFunction F\n()\nEndFunction\n".to_string(),
            "ScriptName T\nEvent\nOnInit()\nEndEvent\n".to_string(),
            "ScriptName T\nInt Property\nP Auto\n".to_string(),
            "ScriptName T\nAuto\nState S\nEndState\n".to_string(),
            "ScriptName T\nState\nS\nEndState\n".to_string(),
            "ScriptName T\nStruct\nS\nEndStruct\n".to_string(),
            "ScriptName T\nGroup\nG\nEndGroup\n".to_string(),
            "ScriptName T\nCustomEvent\nE\n".to_string(),
            fn_body("Int\nx = 5"),
            fn_body("If\ntrue\nEndIf"),
            fn_body("If false\nElseIf\ntrue\nEndIf"),
            fn_body("While\nfalse\nEndWhile"),
            // #5331 — `New` is a prefix keyword with a mandatory operand
            // and a mandatory `[`: neither may sit on the next line.
            fn_body("Int[] a = New Int\n[5]"),
            fn_body("Int[] a = New\nInt[5]"),
            // #5445 — the type operand of `as` / `is` is just as mandatory.
            fn_body("Bool b = x as\nActor"),
            fn_body("Bool b = x is\nActor"),
            // #5885 — the segment after a line-ending `:` is as mandatory
            // as the first one, in every qualified-name position.
            "ScriptName DLC01:\nFoo\n".to_string(),
            "ScriptName Foo Extends DLC01:\nBase\n".to_string(),
            "ScriptName T\nImport DLC01:\nUtils\n".to_string(),
            "ScriptName T\nEvent DLC01:\nQ.OnX()\nEndEvent\n".to_string(),
            fn_body("DLC01:\nBar x"),
        ];
        for src in &probes {
            let (tokens, _errs) = lex(src);
            let mut parser = Parser::new(tokens);
            let fatal = parser.parse_script().is_err();
            assert!(
                fatal || !parser.errors().is_empty(),
                "next-line operand glued with zero errors (#5021): {src:?}"
            );
        }
    }

    #[test]
    fn auto_on_its_own_line_does_not_make_an_auto_state() {
        let (script, errors) = parse_counting_errors("ScriptName T\nAuto\nState S\nEndState\n");
        for item in &script.body {
            if let ScriptItem::State(st) = &item.node {
                assert!(!st.is_auto, "`Auto` ⏎ `State S` glued (#5021)");
            }
        }
        assert!(errors > 0);
    }

    #[test]
    fn extends_with_its_target_on_the_next_line_sets_no_parent() {
        let (tokens, _errs) = lex("ScriptName Foo Extends\nBar\n");
        let mut parser = Parser::new(tokens);
        if let Ok(script) = parser.parse_script() {
            assert!(script.parent.is_none(), "`Extends` ⏎ `Bar` glued (#5021)");
        }
    }

    /// Guard the other direction: the single-line forms still parse clean.
    #[test]
    fn single_line_forms_of_the_5021_sites_still_parse() {
        let src = "ScriptName Foo Extends Bar\n\
                   Import Debug\n\
                   CustomEvent E\n\
                   Int Property P Auto\n\
                   Group G\nInt Property Q Auto\nEndGroup\n\
                   Struct S\nInt a\nEndStruct\n\
                   Event OnInit()\nEndEvent\n\
                   Function F()\nInt x = 5\nIf x\nElseIf true\nEndIf\nWhile false\nEndWhile\nEndFunction\n\
                   Auto State S\nEndState\n";
        let (script, errors) = parse_counting_errors(src);
        assert_eq!(errors, 0, "{script:#?}");
        assert!(script
            .body
            .iter()
            .any(|i| matches!(&i.node, ScriptItem::State(s) if s.is_auto)));
    }

    // ── #5325: doc comments trail the item they document ────────────

    /// `Location.psc:39-41` (FO4 F4SE shape): a bodied function whose doc
    /// comment sits on the line after its header. Pre-fix the doc became
    /// the first body "statement", `F` was dropped and its local `x` was
    /// re-parsed as a script variable.
    #[test]
    fn a_doc_comment_after_a_bodied_function_header_documents_it() {
        let src = "ScriptName Foo\n\
                   Bool Function F(Location akOther)\n\
                   {Returns true if the calling location is the same}\n\
                   Int x = 1\n\
                   Return x == 1\n\
                   EndFunction\n\
                   Function G()\n\
                   EndFunction\n";
        let (script, errors) = parse_counting_errors(src);
        assert_eq!(errors, 0, "{script:#?}");
        let names: Vec<_> = script
            .body
            .iter()
            .map(|item| match &item.node {
                ScriptItem::Function(f) => f.name.node.0.as_str(),
                other => panic!("only functions expected, got {other:?}"),
            })
            .collect();
        assert_eq!(names, ["F", "G"]);
        let ScriptItem::Function(f) = &script.body[0].node else {
            unreachable!()
        };
        assert_eq!(
            f.doc_comment.as_deref(),
            Some("Returns true if the calling location is the same")
        );
        assert_eq!(f.body.len(), 2, "the local and the return stay in F's body");
    }

    #[test]
    fn a_doc_comment_after_an_event_header_documents_it() {
        let (script, errors) =
            parse_counting_errors("ScriptName Foo\nEvent OnInit()\n{doc}\nEndEvent\n");
        assert_eq!(errors, 0, "{script:#?}");
        let [item] = script.body.as_slice() else {
            panic!("one event expected: {script:#?}");
        };
        let ScriptItem::Event(e) = &item.node else {
            panic!("{item:#?}")
        };
        assert_eq!(e.doc_comment.as_deref(), Some("doc"));
    }

    #[test]
    fn a_doc_comment_after_a_native_function_or_property_documents_it() {
        let src = "ScriptName Foo\n\
                   Function F() native\n\
                   {doc for F}\n\
                   Int Property P Auto\n\
                   {doc for P}\n";
        let (script, errors) = parse_counting_errors(src);
        assert_eq!(errors, 0, "{script:#?}");
        let ScriptItem::Function(f) = &script.body[0].node else {
            panic!("{script:#?}")
        };
        assert_eq!(f.doc_comment.as_deref(), Some("doc for F"));
        let ScriptItem::Property(p) = &script.body[1].node else {
            panic!("{script:#?}")
        };
        assert_eq!(p.doc_comment.as_deref(), Some("doc for P"));
    }

    /// The header, group and struct-member positions have no AST field,
    /// but their docs must not break the parse: inside a `Group` / `Struct`
    /// a stray doc read as a malformed member.
    #[test]
    fn docs_after_the_header_group_and_struct_members_parse_clean() {
        let src = "ScriptName Foo Extends Quest\n\
                   {the script's doc}\n\
                   Group G\n\
                   {group doc}\n\
                   Int Property P Auto\n\
                   {property doc}\n\
                   EndGroup\n\
                   Struct S\n\
                   {struct doc}\n\
                   Int a\n\
                   {member doc}\n\
                   Float b\n\
                   EndStruct\n";
        let (script, errors) = parse_counting_errors(src);
        assert_eq!(errors, 0, "{script:#?}");
        let ScriptItem::Group(g) = &script.body[0].node else {
            panic!("{script:#?}")
        };
        assert_eq!(g.properties.len(), 1);
        assert_eq!(
            g.properties[0].node.doc_comment.as_deref(),
            Some("property doc")
        );
        let ScriptItem::Struct(st) = &script.body[1].node else {
            panic!("{script:#?}")
        };
        assert_eq!(st.members.len(), 2);
    }

    // ── #5328: FO4+ namespaced headers and remote events ────────────

    #[test]
    fn namespaced_script_name_parent_and_import_keep_every_segment() {
        let (script, errors) =
            parse_counting_errors("ScriptName DLC01:Foo Extends DLC01:Base\nImport DLC01:Utils\n");
        assert_eq!(errors, 0, "{script:#?}");
        assert_eq!(script.name.node.0, "DLC01:Foo");
        assert_eq!(
            script.parent.as_ref().map(|p| p.node.0.as_str()),
            Some("DLC01:Base")
        );
        assert!(
            matches!(&script.body[0].node, ScriptItem::Import(i) if i.0 == "DLC01:Utils"),
            "{script:#?}"
        );
    }

    #[test]
    fn a_namespaced_parent_on_the_next_line_is_still_not_the_parent() {
        let (tokens, _errs) = lex("ScriptName Foo Extends\nDLC01:Base\n");
        let mut parser = Parser::new(tokens);
        if let Ok(script) = parser.parse_script() {
            assert!(
                script.parent.is_none(),
                "`Extends` ⏎ `DLC01:Base` glued (#5021)"
            );
        }
    }

    /// `Event <Sender>.<Event>(…)` is spelled `Sender_Event` (#5887, the
    /// `.pex` mangling), so a consumer matching the script's own `OnDeath`
    /// does not bind it while the VM's remote-event matcher does.
    #[test]
    fn remote_event_handlers_parse_with_their_sender_in_the_name() {
        let src = "ScriptName Foo\n\
                   Event Actor.OnDeath(Actor akSender, Actor akKiller)\n\
                   EndEvent\n\
                   Event DLC01:QuestScript.MyEvent(DLC01:QuestScript akSender, Var[] akArgs)\n\
                   EndEvent\n";
        let (script, errors) = parse_counting_errors(src);
        assert_eq!(errors, 0, "{script:#?}");
        let names: Vec<_> = script
            .body
            .iter()
            .map(|item| match &item.node {
                ScriptItem::Event(e) => (e.name.node.0.as_str(), e.params.len()),
                other => panic!("{other:?}"),
            })
            .collect();
        assert_eq!(
            names,
            [("Actor_OnDeath", 2), ("DLC01:QuestScript_MyEvent", 2)]
        );
    }

    #[test]
    fn a_struct_created_without_a_size_parses() {
        let (script, errors) = parse_counting_errors(
            "ScriptName Foo\nFunction F()\nInstanceData:Owner o = new InstanceData:Owner\nEndFunction\n",
        );
        assert_eq!(errors, 0, "{script:#?}");
        assert_eq!(function_bodies(&script).count(), 1);
    }

    /// #5886 — a same-line `{doc}` is a terminator only when it ends the
    /// line: whatever follows it on that line must not parse as the next
    /// body statement / item with 0 errors.
    #[test]
    fn a_same_line_doc_comment_cannot_share_its_line_with_the_next_item() {
        for src in [
            "ScriptName T\nFunction F() {d} Int x = 1\nEndFunction\n",
            "ScriptName T\nFunction F() native {d} Int Property P Auto\n",
            "ScriptName T\nInt a {doc} Int b\n",
        ] {
            let (tokens, _errs) = lex(src);
            let mut parser = Parser::new(tokens);
            let fatal = parser.parse_script().is_err();
            assert!(
                fatal || !parser.errors().is_empty(),
                "a same-line doc let the tail glue with 0 errors: {src:?}"
            );
        }
        // The documented forms stay clean: doc on the next line, and a doc
        // on the header line followed by a line break.
        for src in [
            "ScriptName T\nFunction F()\n{d}\nInt x = 1\nEndFunction\n",
            "ScriptName T\nFunction F() {d}\nInt x = 1\nEndFunction\n",
            "ScriptName T {d}\nInt Property P Auto {d}\n",
        ] {
            let (_, errors) = parse_counting_errors(src);
            assert_eq!(errors, 0, "{src:?}");
        }
    }

    /// #5888 — `Parent` is a keyword only in expression-primary position;
    /// F4SE's `ObjectReference.psc` has `struct ConnectPoint { string parent }`.
    #[test]
    fn parent_is_a_legal_member_name() {
        let src = "ScriptName T\nStruct ConnectPoint\nString parent\nString name\nEndStruct\n\
                   Function F(ConnectPoint cp)\nString s = cp.parent\nParent.OnInit()\nEndFunction\n";
        let (script, errors) = parse_counting_errors(src);
        assert_eq!(errors, 0);
        let ScriptItem::Struct(st) = &script.body[0].node else {
            panic!("struct")
        };
        let names: Vec<_> = st.members.iter().map(|m| m.name.node.0.as_str()).collect();
        assert_eq!(names, ["Parent", "name"]);
    }

    /// #6263 — outside a struct member or `.member`, `Parent` is not a
    /// name: a local or parameter so named could never be referred to
    /// (every use parses as `ParentAccess`), so declaring one is an error
    /// rather than a silently wrong tree.
    #[test]
    fn parent_is_not_a_local_or_parameter_name() {
        for src in [
            "ScriptName T\nFunction F()\nInt Parent = 1\nParent = 2\nEndFunction\n",
            "ScriptName T\nFunction F()\nActor Parent\nEndFunction\n",
            "ScriptName T\nFunction F(Actor Parent)\nParent.Kill()\nEndFunction\n",
            "ScriptName T\nInt Parent\n",
            "ScriptName T\nInt Property Parent Auto\n",
        ] {
            let (_, errors) = parse_counting_errors(src);
            assert!(errors > 0, "{src:?} must not declare `Parent`");
        }
    }

    /// #5890 — there is no leading-doc form: a top-level `{lead}` before a
    /// `Function` is discarded (not attached, not an error). Pins the
    /// behaviour the docs now describe.
    #[test]
    fn a_leading_doc_comment_attaches_to_nothing() {
        let (script, errors) =
            parse_counting_errors("ScriptName T\n{lead}\nFunction F()\nEndFunction\n");
        assert_eq!(errors, 0);
        let ScriptItem::Function(f) = &script.body[0].node else {
            panic!("function")
        };
        assert_eq!(f.doc_comment, None);
    }

    /// Opt-in corpus gate: every vanilla + F4SE `.psc` under
    /// `$FO4_PSC_DIR` (e.g. `Fallout 4/Data/Scripts/Source`) parses with no
    /// errors, apart from `KNOWN_GAPS`. Pre-#5325/#5328, 5 of the 29 F4SE
    /// files failed.
    #[test]
    fn fo4_script_sources_parse_clean_when_present() {
        /// Files with a known parse gap. A listed file that starts parsing
        /// clean fails the gate too, so this cannot rot. Empty since #5888
        /// (`Parent` in a name position).
        const KNOWN_GAPS: &[(&str, &str)] = &[];
        let Some(dir) = std::env::var_os("FO4_PSC_DIR") else {
            return;
        };
        let mut failures = Vec::new();
        let mut seen = 0;
        for entry in std::fs::read_dir(dir).expect("FO4_PSC_DIR must be readable") {
            let path = entry.unwrap().path();
            if !path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("psc"))
            {
                continue;
            }
            seen += 1;
            let bytes = std::fs::read(&path).unwrap();
            let (_, errors) = parse_counting_errors(&String::from_utf8_lossy(&bytes));
            let name = path.file_name().unwrap().to_string_lossy().into_owned();
            let known = KNOWN_GAPS
                .iter()
                .any(|(file, _)| file.eq_ignore_ascii_case(&name));
            if (errors > 0) != known {
                failures.push(format!("{name}: {errors} error(s), known gap: {known}"));
            }
        }
        assert!(seen > 0, "no .psc files found");
        assert!(failures.is_empty(), "{seen} files, failures: {failures:#?}");
    }
}
