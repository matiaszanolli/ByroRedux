//! Fallout 4's AVM2 native-object adapter.
//!
//! Vanilla menus create `root.BGSCodeObj` themselves. The game populates that
//! dynamic object with native functions, then calls `onCodeObjCreate` when
//! the class declares it. Ruffle intentionally keeps its AVM2 object model private, so the
//! adapter is injected as ordinary ABC bytecode before Ruffle parses the SWF.
//! The lifecycle class constructor is patched immediately after it initializes
//! `BGSCodeObj`; that bootstrap fills the object and forwards each call through
//! ExternalInterface without relying on Ruffle's private AVM2 object model.

use std::collections::BTreeSet;

use swf::avm2::read::Reader;
use swf::avm2::types::{
    AbcFile, ConstantPool, Index, Method, MethodBody, MethodFlags, MethodParam, Multiname,
    Namespace, Op, Script, Trait, TraitKind,
};
use swf::avm2::write::Writer;
use swf::extensions::ReadSwfExt;
#[cfg(test)]
use swf::{decompress_swf, parse_swf};
use swf::{write_swf, DoAbc2, DoAbc2Flag, SwfStr, Tag};

use crate::ScaleformHostCatalog;

mod path_helpers;

const HELPER_PREFIX: &str = "__byro_fallout4_host_";
pub(crate) const INSTALL_HELPER: &str = "__byro_fallout4_install";
const READY_HELPER: &str = "__byro_fallout4_ready";
const DESTROY_HELPER: &str = "__byro_fallout4_destroy";
pub(crate) const READY_CALLBACK: &str = "__byroBGSCodeObjReady";
pub(crate) const LOADED_CALLBACK: &str = "__byroBGSAdapterLoaded";
pub(crate) const DESTROY_CALLBACK: &str = "__byroBGSCodeObjDestroy";
pub(crate) const DESTROYED_EVENT: &str = "__byroBGSCodeObjDestroyed";
const ADAPTER_NAME: &str = "byroredux.fallout4.BGSCodeObj";

// M48 GUI-GFX-002/-003 — the Fallout 4 `scaleform.gfx.Extensions` members the
// AVM2 profile serves, from docs/data/game-ui/gfx-extensions-fallout4.tsv.
// H1 members compute real answers; H2 members return fixed values. Both need
// forwarders so the movie's stub class doesn't silently swallow calls.
// GUI-GFX-004: an extension member a movie reads that the profile lacks
// produces one diagnostic per (menu, member).
pub(crate) const EXTENSION_MEMBERS: &[&str] = &[
    "Extensions.visibleRect",
    "Extensions.enabled",
    "Extensions.isScaleform",
    "Extensions.numControllers",
    "Extensions.noInvisibleAdvance",
    "Extensions.getMouseTopMostEntity",
    "FocusManager.alwaysEnableArrowKeys",
    "FocusManager.disableFocusKeys",
    "FocusManager.findFocus",
    "FocusManager.getControllerFocusGroup",
    "FocusManager.getControllerMaskByFocusGroup",
    "FocusManager.getFocus",
    "FocusManager.numFocusGroups",
    "FocusManager.setFocus",
    "FocusManager.setModalClip",
    "TextFieldEx.TEXTAUTOSZ_SHRINK",
    "TextFieldEx.TEXTAUTOSZ_NONE",
    "TextFieldEx.VALIGN_BOTTOM",
    "TextFieldEx.VALIGN_CENTER",
    "TextFieldEx.setTextAutoSize",
    "TextFieldEx.setVerticalAlign",
    "TextFieldEx.appendHtml",
    "TextFieldEx.setNoTranslate",
];

/// Preparation state for a profile's native ActionScript host object.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ScaleformHostObjectState {
    /// The selected profile communicates without an injected root object.
    NotRequired,
    /// This AVM2 movie does not declare Fallout 4's root-object contract.
    NotPresent,
    /// A callable adapter was injected and will install on the next AVM2 turn.
    AdapterInjected,
    /// The callable adapter was injected, but the movie's lifecycle class
    /// does not declare `onCodeObjDestruction`, so no destroy hook exists.
    AdapterInjectedWithoutDestroyHook,
}

impl ScaleformHostObjectState {
    pub const fn adapter_injected(self) -> bool {
        matches!(
            self,
            Self::AdapterInjected | Self::AdapterInjectedWithoutDestroyHook
        )
    }

    pub const fn has_destroy_hook(self) -> bool {
        matches!(self, Self::AdapterInjected)
    }
}

/// Byte-taking wrapper over [`inject_into_parsed_movie`].
///
/// The load path no longer goes through here — it prepares the movie once and
/// injects off that decode (#2968) — but the injection corpus sweeps and
/// idempotency tests are written against bytes, and re-decoding is exactly
/// what they mean to exercise.
#[cfg(test)]
pub(crate) fn inject_host_object_adapter(
    swf_data: &[u8],
    catalog: ScaleformHostCatalog,
) -> Result<(Vec<u8>, ScaleformHostObjectState), String> {
    if catalog.host_object().is_none() {
        return Ok((swf_data.to_vec(), ScaleformHostObjectState::NotRequired));
    }

    crate::prepare::ensure_declared_len_within_ceiling(swf_data)?;
    let decompressed =
        decompress_swf(swf_data).map_err(|error| format!("decompressing SWF: {error}"))?;
    let movie = parse_swf(&decompressed).map_err(|error| format!("parsing SWF: {error}"))?;
    let (patched, state) = inject_into_parsed_movie(movie, catalog)?;
    Ok((patched.unwrap_or_else(|| swf_data.to_vec()), state))
}

/// [`inject_host_object_adapter`]'s body over a movie the caller already
/// decompressed and tag-parsed (#2968).
///
/// `Ok((None, state))` means nothing was rewritten — the caller keeps the
/// bytes it already has, which is also why this returns an `Option` rather
/// than re-serialising an untouched movie just to hand back a `Vec`.
///
/// Split out because the archive load path needs the same parse for
/// `ImportAssets` extraction and profile detection; taking bytes here forced
/// every stage to inflate the whole stream again, four times per menu open on
/// a multi-megabyte Fallout 4 movie.
pub(crate) fn inject_into_parsed_movie(
    movie: swf::Swf<'_>,
    catalog: ScaleformHostCatalog,
) -> Result<(Option<Vec<u8>>, ScaleformHostObjectState), String> {
    if catalog.host_object().is_none() {
        return Ok((None, ScaleformHostObjectState::NotRequired));
    }
    // Taken by value: `Tag` is not `Clone`, and the injection splices in tags
    // backed by this function's own locals, which a borrow of the caller's
    // longer-lived tag list could not hold.
    let swf::Swf { header, mut tags } = movie;
    // #2970 — idempotency. `ADAPTER_NAME` was written as the injected tag's
    // name and never read back (a workspace grep found the `const` and one
    // write site, no read). Feeding already-patched bytes through would emit a
    // SECOND adapter script with the same trait names into the same domain and
    // call the installer twice, re-firing `onCodeObjCreate`. No live
    // double-injection path exists today — each `SwfPlayer` constructor injects
    // once on bytes freshly read from disk or archive — but caching patched
    // bytes (the obvious response to UI-D1-01) or rebuilding a player from its
    // current movie makes it reachable. Cheap scan over tags already in hand.
    if tags.iter().any(|tag| {
        matches!(tag, Tag::DoAbc2(do_abc)
                if do_abc.name == SwfStr::from_utf8_str(ADAPTER_NAME))
    }) {
        log::debug!(
            "Fallout 4 AVM2 adapter '{ADAPTER_NAME}' is already present; \
             skipping injection (#2970)"
        );
        // #3435 — probe on `DESTROYED_EVENT`, not `DESTROY_CALLBACK`.
        // `DESTROY_CALLBACK` ("__byroBGSCodeObjDestroy") is a strict prefix
        // of `DESTROYED_EVENT` ("__byroBGSCodeObjDestroyed"), so a raw byte
        // scan for the shorter one also matches a pool that carries only the
        // longer one — it cannot tell the two states apart on its own terms.
        // It was correct anyway, but only because `build_adapter_abc` emits
        // all four destroy strings together or none (`has_destroy_trait`),
        // an invariant held two functions away with nothing pinning it.
        // The longer needle has no such ambiguity: nothing else in the pool
        // contains it. `destroy_string_pair_cannot_be_probed_by_prefix` and
        // `destroy_strings_are_emitted_together_or_not_at_all` pin both
        // halves so neither can drift.
        let state = if tags.iter().any(|tag| {
            abc_payload(tag).is_some_and(|abc| contains_bytes(abc, DESTROYED_EVENT.as_bytes()))
        }) {
            ScaleformHostObjectState::AdapterInjected
        } else {
            ScaleformHostObjectState::AdapterInjectedWithoutDestroyHook
        };
        return Ok((None, state));
    }

    // The installed ContainerMenu supplies a code-object slot in its
    // constructor and uses it immediately. Its display class has no create
    // or destroy hook. Require the actual symbol binding for this variant.
    let container_symbol = tags.iter().any(|tag| {
        matches!(tag, Tag::SymbolClass(symbols)
            if symbols.iter().any(|symbol| symbol.class_name.as_bytes() == b"ContainerMenu"))
    });
    let declares_contract = tags.iter().any(|tag| {
        abc_payload(tag).is_some_and(|abc| {
            contains_bytes(abc, b"BGSCodeObj")
                && (contains_bytes(abc, b"onCodeObjCreate") || container_symbol)
        })
    });
    if !declares_contract {
        return Ok((None, ScaleformHostObjectState::NotPresent));
    }

    let object = catalog
        .host_object()
        .expect("contract scan requires a host-object profile");
    let mut root_abc_index = None;
    let mut root_class = None;
    // #2963 — the standard lifecycle class declares `property` and `on_create`. `on_destroy` (`onCodeObjDestruction`) is real, shipped
    // ABC's own choice to omit: DialogueMenu, MultiActivateMenu, SPECIALMenu
    // and Terminal all declare `BGSCodeObj` + `onCodeObjCreate` but never
    // their own `onCodeObjDestruction` trait. Requiring it here used to make
    // the whole menu fail to load (`Err` propagates through `SwfPlayer::new`)
    // over a hook nothing but the adapter's own optional destroy callback
    // ever calls. `has_destroy_trait` records whether this movie's class
    // carries the hook, so `build_adapter_abc` can wire (or skip) it.
    let mut has_create_trait = false;
    let mut has_destroy_trait = false;
    for (index, tag) in tags.iter().enumerate() {
        let Some(data) = abc_payload(tag) else {
            continue;
        };
        // #3428 — a single ABC tag this reader cannot walk used to abort the
        // whole scan via `?`, refusing the menu even when the lifecycle
        // class lives in a different tag. Skip the unparseable candidate
        // instead and keep looking, matching `referenced_host_methods_in_tags`'s
        // non-fatal policy a few lines below.
        let abc = match Reader::new(data).read() {
            Ok(abc) => abc,
            Err(error) => {
                log::warn!(
                    "Fallout 4 AVM2 adapter: ABC tag {index} did not parse while scanning for \
                     the BGSCodeObj lifecycle class ({error}); skipping it"
                );
                continue;
            }
        };
        let has_trait = |instance: &swf::avm2::types::Instance, name: &str| {
            instance.traits.iter().any(|trait_| {
                multiname_local_name(&abc, trait_.name).as_deref() == Some(name.as_bytes())
            })
        };
        let contract_class = abc.instances.iter().find(|instance| {
            has_trait(instance, object.property)
                && (has_trait(instance, object.on_create)
                    || (container_symbol
                        && qualified_name(&abc, instance.name).as_deref() == Some(b"ContainerMenu")))
        });
        if let Some(contract_class) = contract_class {
            root_abc_index = Some(index);
            root_class = qualified_name(&abc, contract_class.name);
            has_create_trait = has_trait(contract_class, object.on_create);
            has_destroy_trait = has_trait(contract_class, object.on_destroy);
            break;
        }
    }
    // #3428 — a movie that declares the BGSCodeObj contract by name (the
    // cheap byte scan above) but whose ABC never actually resolves to an
    // instance carrying both required traits as instance-level traits
    // (e.g. they're declared as static class traits instead, or only appear
    // as constants) used to be a hard `Err`, refusing the whole menu load.
    // `ScaleformHostObjectState::NotPresent` exists precisely for "this
    // movie has no host object" — degrade into it instead, the same policy
    // `referenced_host_methods_in_tags` already takes a few lines below.
    // The hard `Err` is kept only for `patch_root_constructor`, where a
    // partial rewrite really would hand Ruffle a corrupt SWF.
    let (Some(root_abc_index), Some(root_class)) = (root_abc_index, root_class) else {
        log::warn!(
            "Fallout 4 AVM2 adapter: movie declares the BGSCodeObj contract but no lifecycle \
             class with a resolvable qualified name carries both required traits; treating as \
             NotPresent"
        );
        return Ok((None, ScaleformHostObjectState::NotPresent));
    };
    let root_abc = abc_payload(&tags[root_abc_index])
        .ok_or_else(|| "Fallout 4 root ABC index does not reference an ABC tag".to_string())?;
    let patched_root_abc = patch_root_constructor(root_abc, &root_class)?;

    // #2718 (SAFEUI-04) — the catalog is a hand-transcribed inventory of a
    // third-party reconstruction of the vanilla sources, and it is the ONLY
    // thing that used to decide which properties exist on `BGSCodeObj`. A
    // method the catalog missed resolves to an absent property on a dynamic
    // object, which AVM2 reports as a call on `undefined` (Error #1006) — it
    // aborts the executing frame handler, so the menu renders and then stops
    // responding, with the true cause (a missing string in a Rust table)
    // invisible from the failure. Take the union with what this movie
    // actually calls, so an uncataloged method still gets a forwarder and
    // degrades into a recorded `ScaleformHostDispatch::Unknown` returning
    // null instead of throwing — which is also what makes the bridge's
    // `unknown_methods()` diagnostic reachable at all.
    //
    // A scan failure is deliberately non-fatal: the inventory is a bonus on
    // top of the catalog, and refusing to load a menu because its bytecode
    // has a shape the scanner cannot walk would be strictly worse than the
    // pre-fix behaviour.
    let referenced = match referenced_host_methods_in_tags(&tags) {
        Ok(referenced) => referenced,
        Err(error) => {
            log::warn!(
                "Fallout 4 host-call inventory scan failed ({error}); installing the \
                 catalog's {} forwarders only",
                catalog.len()
            );
            BTreeSet::new()
        }
    };
    let uncataloged = uncataloged_host_methods(catalog, &referenced);
    if !uncataloged.is_empty() {
        log::info!(
            "Fallout 4 menu calls {} BGSCodeObj method(s) outside the {}-entry catalog; \
             forwarding them too (#2718): {:?}",
            uncataloged.len(),
            catalog.len(),
            uncataloged,
        );
    }

    let adapter = build_adapter_abc(
        catalog,
        &uncataloged,
        EXTENSION_MEMBERS,
        has_create_trait,
        has_destroy_trait,
    )
    .map_err(|error| format!("building Fallout 4 AVM2 adapter: {error}"))?;
    let replacement = match &tags[root_abc_index] {
        Tag::DoAbc(_) => Tag::DoAbc(&patched_root_abc),
        Tag::DoAbc2(do_abc) => Tag::DoAbc2(DoAbc2 {
            flags: do_abc.flags,
            name: do_abc.name,
            data: &patched_root_abc,
        }),
        _ => unreachable!("root ABC index must reference an ABC tag"),
    };
    tags[root_abc_index] = replacement;
    let tag = Tag::DoAbc2(DoAbc2 {
        flags: DoAbc2Flag::empty(),
        name: SwfStr::from_utf8_str(ADAPTER_NAME),
        data: &adapter,
    });
    tags.insert(root_abc_index, tag);

    let mut patched = Vec::new();
    write_swf(header.swf_header(), &tags, &mut patched)
        .map_err(|error| format!("serializing patched SWF: {error}"))?;
    let state = if has_destroy_trait {
        ScaleformHostObjectState::AdapterInjected
    } else {
        log::info!(
            "Fallout 4 host adapter injected without onCodeObjDestruction; \
             menu teardown has no destroy acknowledgement (#3149)"
        );
        ScaleformHostObjectState::AdapterInjectedWithoutDestroyHook
    };
    Ok((Some(patched), state))
}

fn qualified_name(abc: &AbcFile, index: Index<Multiname>) -> Option<Vec<u8>> {
    let multiname = abc
        .constant_pool
        .multinames
        .get(index.as_u30().checked_sub(1)? as usize)?;
    let (namespace, name) = match multiname {
        Multiname::QName { namespace, name } | Multiname::QNameA { namespace, name } => {
            (*namespace, *name)
        }
        _ => return None,
    };
    let name = abc
        .constant_pool
        .strings
        .get(name.as_u30().checked_sub(1)? as usize)?;
    let namespace = abc
        .constant_pool
        .namespaces
        .get(namespace.as_u30().checked_sub(1)? as usize)?;
    let namespace = match namespace {
        Namespace::Namespace(name)
        | Namespace::Package(name)
        | Namespace::PackageInternal(name)
        | Namespace::Protected(name)
        | Namespace::Explicit(name)
        | Namespace::StaticProtected(name)
        | Namespace::Private(name) => abc
            .constant_pool
            .strings
            .get(name.as_u30().checked_sub(1)? as usize)?,
    };

    if namespace.is_empty() {
        return Some(name.clone());
    }
    let mut qualified = namespace.clone();
    qualified.push(b'.');
    qualified.extend_from_slice(name);
    Some(qualified)
}

fn multiname_local_name(abc: &AbcFile, index: Index<Multiname>) -> Option<Vec<u8>> {
    let multiname = abc
        .constant_pool
        .multinames
        .get(index.as_u30().checked_sub(1)? as usize)?;
    let name = match multiname {
        Multiname::QName { name, .. }
        | Multiname::QNameA { name, .. }
        | Multiname::RTQName { name }
        | Multiname::RTQNameA { name }
        | Multiname::Multiname { name, .. }
        | Multiname::MultinameA { name, .. } => *name,
        _ => return None,
    };
    abc.constant_pool
        .strings
        .get(name.as_u30().checked_sub(1)? as usize)
        .cloned()
}

/// Every `BGSCodeObj.<method>(…)` call site a movie's bytecode contains, from
/// its raw (still compressed) bytes — the corpus sweeps' entry point.
/// Injection itself scans the movie it has already parsed, through
/// [`referenced_host_methods_in_tags`].
#[cfg(test)]
pub(crate) fn referenced_host_methods(swf_data: &[u8]) -> Result<BTreeSet<String>, String> {
    crate::prepare::ensure_declared_len_within_ceiling(swf_data)?;
    let decompressed =
        decompress_swf(swf_data).map_err(|error| format!("decompressing SWF: {error}"))?;
    let movie = parse_swf(&decompressed).map_err(|error| format!("parsing SWF: {error}"))?;
    referenced_host_methods_in_tags(&movie.tags)
}

/// [`referenced_host_methods`] over already-parsed tags, so the injection path
/// scans the movie it has in hand instead of decompressing it a second time.
fn referenced_host_methods_in_tags(tags: &[Tag<'_>]) -> Result<BTreeSet<String>, String> {
    let mut methods = BTreeSet::new();

    for tag in tags {
        let Some(data) = abc_payload(tag) else {
            continue;
        };
        let abc = Reader::new(data)
            .read()
            .map_err(|error| format!("parsing AVM2 host-call inventory: {error}"))?;
        for body in &abc.method_bodies {
            let mut reader = Reader::new(&body.code);
            let mut ops = Vec::new();
            while !reader.as_slice().is_empty() {
                ops.push(
                    reader
                        .read_op()
                        .map_err(|error| format!("reading AVM2 host-call inventory: {error}"))?,
                );
            }
            for (index, op) in ops.iter().enumerate() {
                let receiver = match op {
                    Op::GetProperty { index }
                    | Op::GetLex { index }
                    | Op::FindPropStrict { index } => Some(*index),
                    _ => None,
                };
                if !receiver.is_some_and(|receiver| {
                    multiname_local_name(&abc, receiver).as_deref() == Some(b"BGSCodeObj")
                }) {
                    continue;
                }

                let method = method_called_with_bgs_receiver(&abc, &ops[index + 1..]);
                let Some(method) = method else {
                    continue;
                };
                let method = String::from_utf8(method)
                    .map_err(|_| "non-UTF-8 BGSCodeObj method name".to_string())?;
                methods.insert(method);
            }
        }
    }
    Ok(methods)
}

/// Members every AVM2 `Object` already answers. A forwarder installed over one
/// of these would shadow the real thing for any menu that legitimately calls
/// it on `BGSCodeObj`, so a call site naming one is never taken as evidence of
/// a host method — unlike a genuinely uncataloged name, whose only possible
/// meaning is "the game filled this in natively".
const OBJECT_PROTOTYPE_MEMBERS: &[&str] = &[
    "hasOwnProperty",
    "isPrototypeOf",
    "propertyIsEnumerable",
    "setPropertyIsEnumerable",
    "toLocaleString",
    "toString",
    "valueOf",
];

/// Referenced host methods the catalog does not already cover, in the order
/// their forwarders get installed. Split out (pure, `&str`-only) so the union
/// rule can be pinned without building an ABC.
fn uncataloged_host_methods(
    catalog: ScaleformHostCatalog,
    referenced: &BTreeSet<String>,
) -> Vec<String> {
    referenced
        .iter()
        .filter(|method| !catalog.contains(method))
        .filter(|method| !OBJECT_PROTOTYPE_MEMBERS.contains(&method.as_str()))
        .cloned()
        .collect()
}

#[derive(Clone)]
enum InventoryStackValue {
    BgsCodeObj,
    String(Vec<u8>),
    Other,
}

fn method_called_with_bgs_receiver(abc: &AbcFile, ops: &[Op]) -> Option<Vec<u8>> {
    for mut stack in [
        vec![InventoryStackValue::BgsCodeObj],
        vec![InventoryStackValue::Other, InventoryStackValue::BgsCodeObj],
    ] {
        for op in ops.iter().take(32) {
            match op {
                Op::PushString { value } => {
                    let value = abc
                        .constant_pool
                        .strings
                        .get(value.as_u30().checked_sub(1)? as usize)?
                        .clone();
                    stack.push(InventoryStackValue::String(value));
                }
                Op::GetLocal { .. }
                | Op::GetLex { .. }
                | Op::FindPropStrict { .. }
                | Op::GetGlobalScope
                | Op::GetScopeObject { .. }
                | Op::PushByte { .. }
                | Op::PushShort { .. }
                | Op::PushInt { .. }
                | Op::PushUint { .. }
                | Op::PushDouble { .. }
                | Op::PushTrue
                | Op::PushFalse
                | Op::PushNull
                | Op::PushUndefined
                | Op::PushNaN => stack.push(InventoryStackValue::Other),
                Op::GetProperty { .. } | Op::GetSlot { .. } => {
                    stack.pop()?;
                    stack.push(InventoryStackValue::Other);
                }
                Op::SetLocal { .. } | Op::Pop => {
                    stack.pop()?;
                }
                Op::Dup => stack.push(stack.last()?.clone()),
                Op::Swap => {
                    let length = stack.len();
                    if length < 2 {
                        break;
                    }
                    stack.swap(length - 1, length - 2);
                }
                Op::CallProperty { index, num_args } | Op::CallPropVoid { index, num_args } => {
                    let num_args = *num_args as usize;
                    if stack.len() < num_args + 1 {
                        break;
                    }
                    let arguments = stack.split_off(stack.len() - num_args);
                    let receiver = stack.pop()?;
                    let call_name = multiname_local_name(abc, *index)?;
                    if matches!(receiver, InventoryStackValue::BgsCodeObj) && call_name != b"call" {
                        return Some(call_name);
                    }
                    if call_name == b"call"
                        && matches!(arguments.first(), Some(InventoryStackValue::BgsCodeObj))
                        && let Some(InventoryStackValue::String(method)) = arguments.get(1) {
                            return Some(method.clone());
                        }
                    if matches!(op, Op::CallProperty { .. }) {
                        stack.push(InventoryStackValue::Other);
                    }
                }
                Op::Coerce { .. }
                | Op::CoerceA
                | Op::CoerceB
                | Op::CoerceD
                | Op::CoerceI
                | Op::CoerceO
                | Op::CoerceS
                | Op::CoerceU
                | Op::ConvertB
                | Op::ConvertD
                | Op::ConvertI
                | Op::ConvertO
                | Op::ConvertS
                | Op::ConvertU
                | Op::AsType { .. } => {}
                _ => break,
            }
        }
    }
    None
}

/// #2716 (SAFEUI-02) — the injected 3-op bootstrap (`FindPropStrict` +1,
/// `GetLocal` +1 -> peak +2, `CallPropVoid`) needs two slots ABOVE
/// whatever depth `D` the operand stack is already at when it splices in,
/// i.e. `max_stack` must become at least `D + 2`. The pre-fix
/// `existing_max_stack.max(2)` only guarantees `max_stack >= 2`, which
/// every real constructor already satisfies on its own (an `InitProperty`
/// alone consumes three operands) — a no-op that happened to be correct
/// only because BGSCodeObj's init is emitted at statement level (`D == 0`)
/// by the compiler in every corpus example seen so far. A constructor
/// that initializes BGSCodeObj inside an expression (legal ABC, `D > 0`)
/// would overflow the AVM2 operand stack — a Rust index-out-of-bounds
/// panic in Ruffle's interpreter, since Ruffle's verifier does not
/// reconcile declared `max_stack` against actual (`core/src/avm2/verify.rs`
/// has no reference to `max_stack`; the frame is sized once from it in
/// `Stack::get_stack_frame`). `saturating_add` is correct for any `D`:
/// `existing_max_stack` already reflects the deepest point BEFORE the
/// splice, so adding the injection's own peak growth on top bounds the
/// deepest point AFTER it, regardless of where in the body that peak was.
/// Split out (pure, no `MethodBody`) so unit tests can pin the arithmetic
/// without reconstructing a full ABC.
fn max_stack_with_injected_bootstrap_headroom(existing_max_stack: u32) -> u32 {
    existing_max_stack.saturating_add(2)
}

fn patch_root_constructor(abc_data: &[u8], root_class: &[u8]) -> Result<Vec<u8>, String> {
    let mut abc = Reader::new(abc_data)
        .read()
        .map_err(|error| format!("parsing Fallout 4 root ABC: {error}"))?;
    let instance = abc
        .instances
        .iter()
        .find(|instance| qualified_name(&abc, instance.name).as_deref() == Some(root_class))
        .ok_or_else(|| "root class disappeared while patching its ABC".to_string())?;
    let init_method = instance.init_method.as_u30() as usize;
    let body_index = abc
        .methods
        .get(init_method)
        .and_then(|method| method.body)
        .ok_or_else(|| "Fallout 4 root constructor has no method body".to_string())?
        .as_u30() as usize;
    // #2970 — SIBLING guard, and it needs its OWN full pass over the body.
    // The insertion-offset scan below `break`s at the first `InitProperty` /
    // `SetProperty` naming `BGSCodeObj`, and the bootstrap is spliced at the
    // offset *after* that op — so a guard folded into that loop would never
    // reach its own call site. The outer tag scan in
    // `inject_host_object_adapter` short-circuits the normal re-injection
    // path; this catches a caller that reaches here directly, or a movie whose
    // adapter tag was renamed or stripped while its root ABC stayed patched.
    {
        let body = abc
            .method_bodies
            .get(body_index)
            .ok_or_else(|| "Fallout 4 root constructor body index is invalid".to_string())?;
        let mut reader = Reader::new(&body.code);
        while !reader.as_slice().is_empty() {
            let op = reader
                .read_op()
                .map_err(|error| format!("scanning Fallout 4 root constructor: {error}"))?;
            if let Op::CallPropVoid { index, .. } | Op::CallProperty { index, .. } = op
                && multiname_local_name(&abc, index).as_deref() == Some(INSTALL_HELPER.as_bytes()) {
                    return Err(format!(
                        "Fallout 4 root constructor already calls {INSTALL_HELPER}; \
                         these bytes are already patched (#2970)"
                    ));
                }
        }
    }
    let insertion_offset = {
        let body = abc
            .method_bodies
            .get(body_index)
            .ok_or_else(|| "Fallout 4 root constructor body index is invalid".to_string())?;
        let mut reader = Reader::new(&body.code);
        let mut insertion_offset = None;
        while !reader.as_slice().is_empty() {
            let op = reader
                .read_op()
                .map_err(|error| format!("reading Fallout 4 root constructor: {error}"))?;
            let property = match op {
                Op::InitProperty { index } | Op::SetProperty { index } => Some(index),
                _ => None,
            };
            if property.is_some_and(|property| {
                multiname_local_name(&abc, property).as_deref() == Some(b"BGSCodeObj")
            }) {
                insertion_offset = Some(body.code.len() - reader.as_slice().len());
                break;
            }
        }
        insertion_offset.ok_or_else(|| {
            "Fallout 4 root constructor does not initialize BGSCodeObj".to_string()
        })?
    };
    {
        let body = &abc.method_bodies[body_index];
        let mut reader = Reader::new(&body.code);
        while !reader.as_slice().is_empty() {
            let start = body.code.len() - reader.as_slice().len();
            let op = reader
                .read_op()
                .map_err(|error| format!("validating Fallout 4 root constructor: {error}"))?;
            let end = body.code.len() - reader.as_slice().len();
            let crosses_insertion = |target: i64| {
                (start < insertion_offset && target >= insertion_offset as i64)
                    || (start >= insertion_offset && target < insertion_offset as i64)
            };
            let crosses = match op {
                Op::IfEq { offset }
                | Op::IfFalse { offset }
                | Op::IfGe { offset }
                | Op::IfGt { offset }
                | Op::IfLe { offset }
                | Op::IfLt { offset }
                | Op::IfNe { offset }
                | Op::IfNge { offset }
                | Op::IfNgt { offset }
                | Op::IfNle { offset }
                | Op::IfNlt { offset }
                | Op::IfStrictEq { offset }
                | Op::IfStrictNe { offset }
                | Op::IfTrue { offset }
                | Op::Jump { offset } => crosses_insertion(end as i64 + offset as i64),
                Op::LookupSwitch(switch) => {
                    crosses_insertion(start as i64 + switch.default_offset as i64)
                        || switch
                            .case_offsets
                            .iter()
                            .any(|offset| crosses_insertion(start as i64 + *offset as i64))
                }
                _ => false,
            };
            if crosses {
                return Err(
                    "Fallout 4 root constructor branches across BGSCodeObj initialization"
                        .to_string(),
                );
            }
        }
    }

    let empty_string = add_string(&mut abc.constant_pool.strings, Vec::new());
    let public_namespace = add_namespace(
        &mut abc.constant_pool.namespaces,
        Namespace::Package(empty_string),
    );
    let install_string = add_string(
        &mut abc.constant_pool.strings,
        INSTALL_HELPER.as_bytes().to_vec(),
    );
    let install = add_multiname(
        &mut abc.constant_pool.multinames,
        qname(public_namespace, install_string),
    );

    let body = abc
        .method_bodies
        .get_mut(body_index)
        .ok_or_else(|| "Fallout 4 root constructor body index is invalid".to_string())?;
    let injection = write_ops(&[
        Op::FindPropStrict { index: install },
        Op::GetLocal { index: 0 },
        Op::CallPropVoid {
            index: install,
            num_args: 1,
        },
    ])
    .map_err(|error| format!("writing Fallout 4 root bootstrap: {error}"))?;
    body.code.splice(
        insertion_offset..insertion_offset,
        injection.iter().copied(),
    );
    body.max_stack = max_stack_with_injected_bootstrap_headroom(body.max_stack);
    let inserted = injection.len() as u32;
    let insertion_offset = insertion_offset as u32;
    for exception in &mut body.exceptions {
        if exception.from_offset >= insertion_offset {
            exception.from_offset += inserted;
        }
        if exception.to_offset >= insertion_offset {
            exception.to_offset += inserted;
        }
        if exception.target_offset >= insertion_offset {
            exception.target_offset += inserted;
        }
    }

    let mut bytes = Vec::new();
    Writer::new(&mut bytes)
        .write(abc)
        .map_err(|error| format!("serializing patched Fallout 4 root ABC: {error}"))?;
    Ok(bytes)
}

/// #2728 — the single place that knows which SWF tags carry ABC bytecode.
/// Both `DoAbc` (SWF 9) and `DoAbc2` (SWF 10+, the form Fallout 4 ships) hold
/// a raw ABC payload; every reader in this module wants that payload and
/// nothing else. Keeping one match means a future ABC-bearing tag is added
/// here, not in four places two of which used to `unreachable!()`.
fn abc_payload<'a>(tag: &Tag<'a>) -> Option<&'a [u8]> {
    match tag {
        Tag::DoAbc(data) => Some(data),
        Tag::DoAbc2(do_abc) => Some(do_abc.data),
        _ => None,
    }
}

fn contains_bytes(haystack: &[u8], needle: &[u8]) -> bool {
    haystack
        .windows(needle.len())
        .any(|window| window == needle)
}

fn helper_name(index: usize) -> String {
    format!("{HELPER_PREFIX}{index}")
}

/// Names the adapter installs on the host object: the catalog, plus whatever
/// #2718's per-movie scan found that the catalog missed. One flat list because
/// each installed method's trait carries a sequential `disp_id`.
fn installed_method_names<'a>(
    catalog: ScaleformHostCatalog,
    uncataloged: &'a [String],
) -> Vec<&'a str>
where
    'static: 'a,
{
    catalog
        .methods()
        .iter()
        .map(|method| method.name)
        .chain(uncataloged.iter().map(String::as_str))
        .collect()
}

fn build_adapter_abc(
    catalog: ScaleformHostCatalog,
    uncataloged: &[String],
    extension_members: &[&str],
    has_create_trait: bool,
    has_destroy_trait: bool,
) -> std::io::Result<Vec<u8>> {
    let object = catalog
        .host_object()
        .expect("AVM2 adapter requires a host-object profile");
    let (mut pools, names) = build_adapter_pools(&object, has_destroy_trait);
    let installed = installed_method_names(catalog, uncataloged);
    let mut out = AdapterMethods::with_capacity(installed.len() + extension_members.len() + 4);
    out.traits.push(Trait {
        name: names.root_slot,
        kind: TraitKind::Slot {
            slot_id: 1,
            type_name: Index::new(0),
            value: None,
        },
        metadata: Vec::new(),
        is_final: false,
        is_override: false,
    });

    let forwarders = add_forwarding_helpers(&mut pools, &names, object.property, &installed, &mut out)?;
    let mut next_disp_id = installed.len() as u32 + 1;
    // M48 GUI-GFX-002 — forwarders for the `scaleform.gfx.Extensions` members,
    // installed on `root.Extensions.<member>` (the movie defines `Extensions`
    // as an SDK stub; the forwarders replace its stub members with real ones).
    let extension_forwarders = add_extension_forwarders(
        &mut pools,
        &names,
        extension_members,
        next_disp_id,
        installed.len(),
        &mut out,
    )?;
    next_disp_id += extension_members.len() as u32;
    let ready_method = add_ready_method(&names, &mut out)?;
    out.traits.push(method_trait(names.ready_helper, ready_method, next_disp_id));
    next_disp_id += 1;
    // #2963 — only wire the destroy helper (and its `addCallback`
    // registration in the installer) when the movie's lifecycle class actually
    // declared `onCodeObjDestruction`. Omitting it entirely leaves
    // `DESTROY_CALLBACK` unregistered, which `SwfPlayer`'s close path already
    // treats as optional (`has_callback(DESTROY_CALLBACK)`, `player.rs`) rather
    // than an error.
    if let Some(destroy) = &names.destroy {
        let destroy_method = add_destroy_method(&names, destroy, &mut out)?;
        out.traits.push(method_trait(destroy.helper, destroy_method, next_disp_id));
        next_disp_id += 1;
    }
    // M48 GUI-PATH-001 — the path service's get / set / call: their pool entries now (the installer
    // registers them), their methods after the fixed tail, which keeps its indices.
    let paths = path_helpers::prepare(&mut pools, &names);
    let installer_method = add_installer_method(
        &names,
        &forwarders,
        &extension_forwarders,
        &paths.registrations,
        has_create_trait,
        &mut out,
    )?;
    out.traits.push(method_trait(names.install_helper, installer_method, next_disp_id));
    let init_method = add_init_method(&names, &mut out)?;
    next_disp_id += 1;
    path_helpers::emit(&paths, &mut out, &mut next_disp_id)?;

    let abc = AbcFile {
        major_version: 46,
        minor_version: 16,
        constant_pool: ConstantPool {
            ints: Vec::new(),
            uints: Vec::new(),
            doubles: Vec::new(),
            strings: pools.strings,
            namespaces: pools.namespaces,
            namespace_sets: pools.namespace_sets,
            multinames: pools.multinames,
        },
        methods: out.methods,
        metadata: Vec::new(),
        instances: Vec::new(),
        classes: Vec::new(),
        scripts: vec![Script {
            init_method,
            traits: out.traits,
        }],
        method_bodies: out.bodies,
    };

    let mut bytes = Vec::new();
    Writer::new(&mut bytes).write(abc)?;
    Ok(bytes)
}

/// The adapter's constant pools. Built by [`build_adapter_pools`]; the forwarding helpers
/// append their own names after the fixed entries.
struct AdapterPools {
    strings: Vec<Vec<u8>>,
    namespaces: Vec<Namespace>,
    /// Only the path walker's runtime-named access (`o[k]`) needs one (M48 GUI-PATH-001).
    namespace_sets: Vec<swf::avm2::types::NamespaceSet>,
    multinames: Vec<Multiname>,
    public_namespace: Index<Namespace>,
}

/// The pool entries the adapter's fixed methods name.
struct AdapterNames {
    external_interface: Index<Multiname>,
    call: Index<Multiname>,
    apply: Index<Multiname>,
    unshift: Index<Multiname>,
    code_object: Index<Multiname>,
    on_create: Index<Multiname>,
    install_helper: Index<Multiname>,
    add_callback: Index<Multiname>,
    ready_helper: Index<Multiname>,
    root_slot: Index<Multiname>,
    /// The `Extensions` class object multiname (M48 GUI-GFX-002), used by the
    // installer to set `Extensions.<member> = forwarder` for each extension
    // forwarder.
    extensions_class: Index<Multiname>,
    /// The `_global` object multiname, used by the installer to store
    // the movie root on the global object so path helpers can find it
    // regardless of `this` binding.
    _global: Index<Multiname>,
    install_helper_string: Index<String>,
    ready_helper_string: Index<String>,
    ready_callback_string: Index<String>,
    loaded_callback_string: Index<String>,
    /// `None` when this movie's lifecycle class has no `onCodeObjDestruction` trait (#2963).
    destroy: Option<DestroyNames>,
}

/// The destroy helper's pool entries (#2963).
struct DestroyNames {
    on_destroy: Index<Multiname>,
    helper: Index<Multiname>,
    helper_string: Index<String>,
    callback_string: Index<String>,
    destroyed_event_string: Index<String>,
}

/// The fixed constant-pool entries, in the order the emitted ABC has always carried them.
fn build_adapter_pools(
    object: &crate::catalog::ScaleformHostObject,
    has_destroy_trait: bool,
) -> (AdapterPools, AdapterNames) {
    // #2724 / #2725 — every constant-pool entry is *derived* from the push that
    // creates it, never transcribed as a positional `Index::new(N)` literal. The
    // pools are 1-based (ABC index 0 is the "any" sentinel), so an off-by-one or
    // a mid-pool insertion would produce a valid-but-wrong ABC that still
    // parsed and still passed every count-based test, while forwarding calls
    // under the wrong names. Only `Index::new(0)` — the sentinel itself — is
    // written literally in this module.
    let mut strings = Vec::new();
    let empty_string = add_string(&mut strings, Vec::new());
    let flash_external_string = add_string(&mut strings, b"flash.external".to_vec());
    let external_interface_string = add_string(&mut strings, b"ExternalInterface".to_vec());
    let call_string = add_string(&mut strings, b"call".to_vec());
    let apply_string = add_string(&mut strings, b"apply".to_vec());
    let unshift_string = add_string(&mut strings, b"unshift".to_vec());
    let code_object_string = add_string(&mut strings, object.property.as_bytes().to_vec());
    let on_create_string = add_string(&mut strings, object.on_create.as_bytes().to_vec());
    let install_helper_string = add_string(&mut strings, INSTALL_HELPER.as_bytes().to_vec());
    let add_callback_string = add_string(&mut strings, b"addCallback".to_vec());
    let ready_helper_string = add_string(&mut strings, READY_HELPER.as_bytes().to_vec());
    let ready_callback_string = add_string(&mut strings, READY_CALLBACK.as_bytes().to_vec());
    let loaded_callback_string = add_string(&mut strings, LOADED_CALLBACK.as_bytes().to_vec());
    // Two namespaces: the public (empty-name) package every helper lives in,
    // and `flash.external` for `ExternalInterface` (#2725).
    let mut namespaces = Vec::new();
    let public_namespace = add_namespace(&mut namespaces, Namespace::Package(empty_string));
    let flash_external_namespace =
        add_namespace(&mut namespaces, Namespace::Package(flash_external_string));

    let mut multinames = Vec::new();
    let external_interface = add_multiname(
        &mut multinames,
        qname(flash_external_namespace, external_interface_string),
    );
    let call = add_multiname(&mut multinames, qname(public_namespace, call_string));
    let apply = add_multiname(&mut multinames, qname(public_namespace, apply_string));
    let unshift = add_multiname(&mut multinames, qname(public_namespace, unshift_string));
    let code_object = add_multiname(&mut multinames, qname(public_namespace, code_object_string));
    let on_create = add_multiname(&mut multinames, qname(public_namespace, on_create_string));
    let install_helper = add_multiname(&mut multinames, qname(public_namespace, install_helper_string));
    let add_callback = add_multiname(&mut multinames, qname(public_namespace, add_callback_string));
    let ready_helper = add_multiname(&mut multinames, qname(public_namespace, ready_helper_string));
    // lifecycle class never declared `onCodeObjDestruction` gets no destroy
    // machinery at all: emitting a `CallPropVoid` against a property the
    // class doesn't have would just move the "menu fails to load" failure into
    // a runtime AVM2 error on close instead of fixing it.
    let destroy_strings = has_destroy_trait.then(|| {
        (
            add_string(&mut strings, object.on_destroy.as_bytes().to_vec()),
            add_string(&mut strings, DESTROY_HELPER.as_bytes().to_vec()),
            add_string(&mut strings, DESTROY_CALLBACK.as_bytes().to_vec()),
            add_string(&mut strings, DESTROYED_EVENT.as_bytes().to_vec()),
        )
    });
    let root_slot_string = add_string(&mut strings, b"__byro_fallout4_root".to_vec());

    // Two namespaces: the public (empty-name) package every helper lives in,
    // and `flash.external` for `ExternalInterface` (#2725).
    let mut namespaces = Vec::new();
    let public_namespace = add_namespace(&mut namespaces, Namespace::Package(empty_string));
    let flash_external_namespace =
        add_namespace(&mut namespaces, Namespace::Package(flash_external_string));

    let mut multinames = Vec::new();
    let external_interface = add_multiname(
        &mut multinames,
        qname(flash_external_namespace, external_interface_string),
    );
    let call = add_multiname(&mut multinames, qname(public_namespace, call_string));
    let apply = add_multiname(&mut multinames, qname(public_namespace, apply_string));
    let unshift = add_multiname(&mut multinames, qname(public_namespace, unshift_string));
    let code_object = add_multiname(&mut multinames, qname(public_namespace, code_object_string));
    let on_create = add_multiname(&mut multinames, qname(public_namespace, on_create_string));
    let install_helper = add_multiname(&mut multinames, qname(public_namespace, install_helper_string));
    let add_callback = add_multiname(&mut multinames, qname(public_namespace, add_callback_string));
    let ready_helper = add_multiname(&mut multinames, qname(public_namespace, ready_helper_string));
    // M48 GUI-GFX-002 — the `Extensions` class multiname, used by the
    // installer to resolve `Extensions.<member>`.
    let extensions_class_string = add_string(&mut strings, b"Extensions".to_vec());
    let extensions_class = add_multiname(
        &mut multinames,
        qname(public_namespace, extensions_class_string),
    );
    // M48 GUI-GFX-002 — the `_global` object multiname, used by the installer
    // to store the movie root on the global object so path helpers can find it
    // regardless of `this` binding.
    let _global_string = add_string(&mut strings, b"_global".to_vec());
    let _global = add_multiname(
        &mut multinames,
        qname(public_namespace, _global_string),
    );
    let destroy = destroy_strings.map(
        |(on_destroy_string, helper_string, callback_string, destroyed_event_string)| DestroyNames {
            on_destroy: add_multiname(&mut multinames, qname(public_namespace, on_destroy_string)),
            helper: add_multiname(&mut multinames, qname(public_namespace, helper_string)),
            helper_string,
            callback_string,
            destroyed_event_string,
        },
    );
    let root_slot = add_multiname(&mut multinames, qname(public_namespace, root_slot_string));
    (
        AdapterPools {
            strings,
            namespaces,
            namespace_sets: Vec::new(),
            multinames,
            public_namespace,
        },
        AdapterNames {
            external_interface,
            call,
            apply,
            unshift,
            code_object,
            on_create,
            install_helper,
            add_callback,
            ready_helper,
            root_slot,
            extensions_class,
            _global,
            install_helper_string,
            ready_helper_string,
            ready_callback_string,
            loaded_callback_string,
            destroy,
        },
    )
}

/// The adapter's method, body and script-trait tables, appended to in ABC index order.
struct AdapterMethods {
    methods: Vec<Method>,
    bodies: Vec<MethodBody>,
    traits: Vec<Trait>,
}

impl AdapterMethods {
    fn with_capacity(capacity: usize) -> Self {
        Self {
            methods: Vec::with_capacity(capacity),
            bodies: Vec::with_capacity(capacity),
            traits: Vec::with_capacity(capacity),
        }
    }

    /// Append one method and its body; every adapter method runs at scope depth 1..2.
    fn add(
        &mut self,
        name: Index<String>,
        params: Vec<MethodParam>,
        flags: MethodFlags,
        (max_stack, num_locals): (u32, u32),
        code: Vec<u8>,
    ) -> Index<Method> {
        let method = Index::new(self.methods.len() as u32);
        let body = Index::new(self.bodies.len() as u32);
        self.methods.push(Method {
            name,
            params,
            return_type: Index::new(0),
            flags,
            body: Some(body),
        });
        self.bodies.push(MethodBody {
            method,
            max_stack,
            num_locals,
            init_scope_depth: 1,
            max_scope_depth: 2,
            code,
            exceptions: Vec::new(),
            traits: Vec::new(),
        });
        method
    }
}

/// One forwarding helper per installed method: it prepends `"<object>.<method>"` to its
/// arguments and hands them to `ExternalInterface.call`. Returns each helper's multiname with
/// the property the installer sets it on.
fn add_forwarding_helpers(
    pools: &mut AdapterPools,
    names: &AdapterNames,
    object_property: &str,
    installed: &[&str],
    out: &mut AdapterMethods,
) -> std::io::Result<Vec<(Index<Multiname>, Index<Multiname>)>> {
    let mut forwarders = Vec::with_capacity(installed.len());
    for (index, method) in installed.iter().enumerate() {
        let helper_string = add_string(&mut pools.strings, helper_name(index));
        let transport_string = add_string(&mut pools.strings, format!("{object_property}.{method}"));
        let method_property_string = add_string(&mut pools.strings, *method);
        let helper_multiname =
            add_multiname(&mut pools.multinames, qname(pools.public_namespace, helper_string));
        let method_property = add_multiname(
            &mut pools.multinames,
            qname(pools.public_namespace, method_property_string),
        );
        forwarders.push((helper_multiname, method_property));
        let code = write_ops(&[
            Op::GetLocal { index: 0 },
            Op::PushScope,
            Op::GetLocal { index: 1 },
            Op::PushString {
                value: transport_string,
            },
            Op::CallPropVoid {
                index: names.unshift,
                num_args: 1,
            },
            Op::GetLex {
                index: names.external_interface,
            },
            Op::GetProperty { index: names.call },
            Op::PushNull,
            Op::GetLocal { index: 1 },
            Op::CallProperty {
                index: names.apply,
                num_args: 2,
            },
            Op::ReturnValue,
        ])?;
        let method_index = out.add(helper_string, Vec::new(), MethodFlags::NEED_REST, (3, 2), code);
        out.traits.push(method_trait(helper_multiname, method_index, index as u32 + 1));
    }
    Ok(forwarders)
}

/// One forwarding helper per `scaleform.gfx.Extensions` member (M48 GUI-GFX-002):
/// it prepends `"Extensions.<member>"` to its arguments and hands them to
/// `ExternalInterface.call`. Returns each helper's multiname with the property
/// the installer sets it on (just `<member>`, since `Extensions` is resolved
/// by `getLex` in the installer).
///
/// `first_disp_id` is the first sequential `disp_id` to assign (one past the
/// last BGSCodeObj forwarder's disp_id). `helper_name_offset` is added to each
/// helper's index so extension helper names don't collide with BGSCodeObj helper
/// names.
fn add_extension_forwarders(
    pools: &mut AdapterPools,
    names: &AdapterNames,
    members: &[&str],
    first_disp_id: u32,
    helper_name_offset: usize,
    out: &mut AdapterMethods,
) -> std::io::Result<Vec<(Index<Multiname>, Index<Multiname>)>> {
    let mut forwarders = Vec::with_capacity(members.len());
    for (index, member) in members.iter().enumerate() {
        let helper_string = add_string(
            &mut pools.strings,
            helper_name(helper_name_offset + index),
        );
        let transport_string = add_string(
            &mut pools.strings,
            format!("Extensions.{member}").as_bytes().to_vec(),
        );
        let method_property_string = add_string(&mut pools.strings, member.as_bytes().to_vec());
        let helper_multiname =
            add_multiname(&mut pools.multinames, qname(pools.public_namespace, helper_string));
        let method_property = add_multiname(
            &mut pools.multinames,
            qname(pools.public_namespace, method_property_string),
        );
        forwarders.push((helper_multiname, method_property));
        let code = write_ops(&[
            Op::GetLocal { index: 0 },
            Op::PushScope,
            Op::GetLocal { index: 1 },
            Op::PushString {
                value: transport_string,
            },
            Op::CallPropVoid {
                index: names.unshift,
                num_args: 1,
            },
            Op::GetLex {
                index: names.external_interface,
            },
            Op::GetProperty { index: names.call },
            Op::PushNull,
            Op::GetLocal { index: 1 },
            Op::CallProperty {
                index: names.apply,
                num_args: 2,
            },
            Op::ReturnValue,
        ])?;
        let method_index = out.add(helper_string, Vec::new(), MethodFlags::NEED_REST, (3, 2), code);
        out.traits.push(method_trait(helper_multiname, method_index, first_disp_id + index as u32));
    }
    Ok(forwarders)
}
fn add_ready_method(names: &AdapterNames, out: &mut AdapterMethods) -> std::io::Result<Index<Method>> {
    let code = write_ops(&[
        Op::GetLocal { index: 0 },
        Op::PushScope,
        Op::PushTrue,
        Op::ReturnValue,
    ])?;
    Ok(out.add(names.ready_helper_string, Vec::new(), MethodFlags::empty(), (1, 1), code))
}

/// The destroy helper (#2963): calls the lifecycle class's `onCodeObjDestruction` on the stored
/// root, then reports `DESTROYED_EVENT` to the host.
fn add_destroy_method(
    names: &AdapterNames,
    destroy: &DestroyNames,
    out: &mut AdapterMethods,
) -> std::io::Result<Index<Method>> {
    let code = write_ops(&[
        Op::GetLocal { index: 0 },
        Op::PushScope,
        Op::GetLex {
            index: names.root_slot,
        },
        Op::CallPropVoid {
            index: destroy.on_destroy,
            num_args: 0,
        },
        Op::GetLex {
            index: names.external_interface,
        },
        Op::PushString {
            value: destroy.destroyed_event_string,
        },
        Op::CallPropVoid {
            index: names.call,
            num_args: 1,
        },
        Op::ReturnVoid,
    ])?;
    Ok(out.add(destroy.helper_string, Vec::new(), MethodFlags::empty(), (2, 1), code))
}

/// The installer: stores the movie root, sets every forwarding helper on the code object, runs
/// the lifecycle class's `onCodeObjCreate` when declared, and registers the ready (and destroy)
/// callbacks with the host.
fn add_installer_method(
    names: &AdapterNames,
    forwarders: &[(Index<Multiname>, Index<Multiname>)],
    extension_forwarders: &[(Index<Multiname>, Index<Multiname>)],
    paths: &path_helpers::PathHelpers,
    has_create_trait: bool,
    out: &mut AdapterMethods,
) -> std::io::Result<Index<Method>> {
    let mut install_ops = vec![
        Op::GetLocal { index: 0 },
        Op::PushScope,
        Op::GetGlobalScope,
        Op::GetLocal { index: 1 },
        Op::SetProperty {
            index: names.root_slot,
        },
        Op::GetLocal { index: 1 },
        Op::GetProperty {
            index: names.code_object,
        },
        Op::SetLocal { index: 2 },
    ];
    for (helper, property) in forwarders {
        install_ops.extend([
            Op::GetLocal { index: 2 },
            Op::GetLex { index: *helper },
            Op::SetProperty { index: *property },
        ]);
    }
    // M48 GUI-GFX-002 — install each extension forwarder on the `Extensions`
    // class object: `Extensions.<member> = helper`. `getLocal(1)` is the movie
    // root (the installer's argument), and `getProperty(Extensions)` resolves
    // the movie's stub class from it.
    for (helper, property) in extension_forwarders {
        install_ops.extend([
            Op::GetLocal { index: 1 },
            Op::GetProperty {
                index: names.extensions_class,
            },
            Op::GetLex { index: *helper },
            Op::SetProperty { index: *property },
        ]);
    }
    if has_create_trait {
        install_ops.extend([
            Op::GetLocal { index: 1 },
            Op::CallPropVoid {
                index: names.on_create,
                num_args: 0,
            },
        ]);
    }
    install_ops.extend([
        Op::GetLex {
            index: names.external_interface,
        },
        Op::PushString {
            value: names.ready_callback_string,
        },
        Op::GetLex {
            index: names.ready_helper,
        },
        Op::CallPropVoid {
            index: names.add_callback,
            num_args: 2,
        },
    ]);
    // #2963 — only register the destroy callback when this movie's lifecycle
    // class carries the trait the destroy helper was built to call.
    if let Some(destroy) = &names.destroy {
        install_ops.extend([
            Op::GetLex {
                index: names.external_interface,
            },
            Op::PushString {
                value: destroy.callback_string,
            },
            Op::GetLex {
                index: destroy.helper,
            },
            Op::CallPropVoid {
                index: names.add_callback,
                num_args: 2,
            },
        ]);
    }
    // M48 GUI-PATH-001 — the path callbacks, once the root they walk from is stored.
    for (callback, helper) in &paths.registrations {
        install_ops.extend([
            Op::GetLex {
                index: names.external_interface,
            },
            Op::PushString { value: *callback },
            Op::GetLex { index: *helper },
            Op::CallPropVoid {
                index: names.add_callback,
                num_args: 2,
            },
        ]);
    }
    install_ops.push(Op::ReturnVoid);
    let params = vec![MethodParam {
        name: None,
        kind: Index::new(0),
        default_value: None,
    }];
    Ok(out.add(names.install_helper_string, params, MethodFlags::empty(), (3, 3), write_ops(&install_ops)?))
}

/// The script initialiser: registers the ready helper under `LOADED_CALLBACK`.
fn add_init_method(names: &AdapterNames, out: &mut AdapterMethods) -> std::io::Result<Index<Method>> {
    let code = write_ops(&[
        Op::GetLocal { index: 0 },
        Op::PushScope,
        Op::GetLex {
            index: names.external_interface,
        },
        Op::PushString {
            value: names.loaded_callback_string,
        },
        Op::GetLex {
            index: names.ready_helper,
        },
        Op::CallPropVoid {
            index: names.add_callback,
            num_args: 2,
        },
        Op::ReturnVoid,
    ])?;
    Ok(out.add(Index::new(0), Vec::new(), MethodFlags::empty(), (3, 1), code))
}

fn qname(namespace: Index<Namespace>, name: Index<String>) -> Multiname {
    Multiname::QName { namespace, name }
}

fn add_string(strings: &mut Vec<Vec<u8>>, value: impl Into<Vec<u8>>) -> Index<String> {
    strings.push(value.into());
    Index::new(strings.len() as u32)
}

fn add_namespace(namespaces: &mut Vec<Namespace>, value: Namespace) -> Index<Namespace> {
    namespaces.push(value);
    Index::new(namespaces.len() as u32)
}

fn add_multiname(multinames: &mut Vec<Multiname>, value: Multiname) -> Index<Multiname> {
    multinames.push(value);
    Index::new(multinames.len() as u32)
}

fn method_trait(name: Index<Multiname>, method: Index<Method>, disp_id: u32) -> Trait {
    Trait {
        name,
        kind: TraitKind::Method { disp_id, method },
        metadata: Vec::new(),
        is_final: false,
        is_override: false,
    }
}

fn write_ops(ops: &[Op]) -> std::io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    let mut writer = Writer::new(&mut bytes);
    for op in ops {
        writer.write_op(op)?;
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    /// #3435 — the prefix relationship that made the old state probe
    /// ambiguous. Pinned so a future rename cannot quietly restore it: if
    /// these ever stop overlapping, the comment at the probe explaining why
    /// it uses the longer needle becomes misleading, and if a *third*
    /// destroy string is added with `DESTROYED_EVENT` as ITS prefix the
    /// probe silently becomes ambiguous again.
    #[test]
    fn destroy_string_pair_cannot_be_probed_by_prefix() {
        assert!(
            super::DESTROYED_EVENT.starts_with(super::DESTROY_CALLBACK),
            "the probe's choice of needle assumes this overlap"
        );
        assert_ne!(super::DESTROYED_EVENT, super::DESTROY_CALLBACK);
        // The direction that matters: scanning for the SHORTER string finds
        // a pool carrying only the longer one, so it cannot distinguish the
        // two states. Scanning for the longer one can.
        let only_the_event = super::DESTROYED_EVENT.as_bytes();
        assert!(
            super::contains_bytes(only_the_event, super::DESTROY_CALLBACK.as_bytes()),
            "the short needle matches a pool that has only the long string \
             — this is exactly the ambiguity #3435 removed"
        );
        assert!(
            !super::contains_bytes(
                super::DESTROY_CALLBACK.as_bytes(),
                super::DESTROYED_EVENT.as_bytes()
            ),
            "the long needle must not match a pool that has only the short \
             string, or swapping to it would have bought nothing"
        );
    }

    /// The needle choice itself. No behavioural test can hold it — given
    /// `destroy_strings_are_emitted_together_or_not_at_all`, both needles
    /// agree on every pool this code can actually see, which is exactly why
    /// the ambiguity survived unnoticed. So pin it at the source.
    #[test]
    fn the_reinjection_state_probe_uses_the_unambiguous_needle() {
        let src = include_str!("avm2_host.rs");
        let start = src
            .find("let state = if tags.iter().any(|tag| {")
            .expect("the re-injection state probe must still exist");
        let probe = &src[start..start + 200];
        assert!(
            probe.contains("DESTROYED_EVENT.as_bytes()"),
            "the state probe must scan for DESTROYED_EVENT — DESTROY_CALLBACK \
             is its strict prefix, so scanning for the shorter name cannot \
             distinguish AdapterInjected from \
             AdapterInjectedWithoutDestroyHook (#3435)"
        );
    }

    /// SIBLING (#3435), made permanent. A raw byte scan for any of these
    /// names is only a sound state probe while no name is a prefix of
    /// another; `DESTROY_CALLBACK`/`DESTROYED_EVENT` were the only such
    /// pair and the probe now uses the longer one. A new constant that
    /// extends an existing name would silently re-open the same hole in
    /// whichever scan reaches it first, so fail here instead.
    #[test]
    fn no_other_injected_name_is_a_prefix_of_another() {
        let names = [
            ("INSTALL_HELPER", super::INSTALL_HELPER),
            ("READY_HELPER", super::READY_HELPER),
            ("DESTROY_HELPER", super::DESTROY_HELPER),
            ("READY_CALLBACK", super::READY_CALLBACK),
            ("LOADED_CALLBACK", super::LOADED_CALLBACK),
            ("DESTROY_CALLBACK", super::DESTROY_CALLBACK),
            ("DESTROYED_EVENT", super::DESTROYED_EVENT),
        ];
        for (a_name, a) in names {
            for (b_name, b) in names {
                if a_name == b_name || (a_name, b_name) == ("DESTROY_CALLBACK", "DESTROYED_EVENT") {
                    // The known, handled pair — see the test above.
                    continue;
                }
                assert!(
                    !b.starts_with(a),
                    "`{a_name}` is a prefix of `{b_name}`: a byte scan for \
                     {a_name} also matches a pool carrying only {b_name}. \
                     Either probe the longer name or give them disjoint \
                     spellings (#3435)"
                );
            }
        }
    }

    /// The invariant the old probe was silently relying on, now asserted at
    /// its source rather than two functions away: `build_adapter_abc` adds
    /// all four destroy strings under one `has_destroy_trait` guard, so a
    /// pool never carries a proper subset of them.
    ///
    /// Scope, measured rather than assumed: *deleting* one of the four is
    /// already a compile error — the group is a 4-tuple and its consumer
    /// destructures all four. What the type system does not catch is one of
    /// them being hoisted OUT of the `has_destroy_trait` closure and added
    /// unconditionally, which keeps the tuple shape and would let a pool
    /// carry that string without the others. That relocation is what this
    /// test sees, so it complements the tuple rather than duplicating it.
    #[test]
    fn destroy_strings_are_emitted_together_or_not_at_all() {
        let src = include_str!("avm2_host.rs");
        let start = src
            .find("let destroy_strings = has_destroy_trait.then(|| {")
            .expect("build_adapter_abc must still gate the destroy strings as a group");
        let group = &src[start..start + 400];
        for needle in ["DESTROY_HELPER", "DESTROY_CALLBACK", "DESTROYED_EVENT"] {
            assert!(
                group.contains(needle),
                "{needle} must be added inside the same `has_destroy_trait` \
                 group — splitting them is what would make the state probe \
                 able to observe a partial pool (#3435)"
            );
        }
    }

    use byroredux_bsa::Ba2Archive;
    use ruffle_core::swf::avm2::read::Reader;
    use swf::avm2::types::{
        AbcFile, ConstantPool, Index, Method, MethodBody, MethodFlags, Multiname, Namespace, Op,
        Script, TraitKind,
    };
    use swf::avm2::write::Writer;
    use swf::extensions::ReadSwfExt;
    use swf::{DoAbc2, DoAbc2Flag, FileAttributes, SwfStr, Tag};

    use super::{
        build_adapter_abc, helper_name, inject_host_object_adapter, installed_method_names,
        max_stack_with_injected_bootstrap_headroom, multiname_local_name, referenced_host_methods,
        referenced_host_methods_in_tags, uncataloged_host_methods, write_ops, DESTROYED_EVENT,
        DESTROY_CALLBACK, DESTROY_HELPER, LOADED_CALLBACK,
    };
    use crate::{ScaleformHostCatalog, ScaleformHostObjectState, ScaleformProfile};

    /// FO4 interface archive the corpus sweeps read. The sweeps are
    /// `#[ignore]`d (the corpus is multi-gigabyte game data that can't ship
    /// with the repo, #2717), so they run only in the real-data lane, where a
    /// missing archive is a failure, not a green skip (#6999, as #6993 did for
    /// the Skyrim sweep).
    fn fallout4_interface_archive() -> Ba2Archive {
        use byroredux_plugin::esm::test_paths::{data_dir, FO4_DEFAULT, FO4_ENV};
        let archive_path = data_dir(FO4_ENV, FO4_DEFAULT).join("Fallout4 - Interface.ba2");
        Ba2Archive::open(&archive_path)
            .unwrap_or_else(|error| panic!("open {archive_path:?}: {error} (set {FO4_ENV})"))
    }

    fn fallout4_swf_paths(archive: &Ba2Archive) -> Vec<String> {
        let mut swf_paths: Vec<String> = archive
            .list_files()
            .into_iter()
            .filter(|path| path.ends_with(".swf"))
            .map(str::to_string)
            .collect();
        swf_paths.sort();
        assert!(
            !swf_paths.is_empty(),
            "expected .swf files in the FO4 interface archive"
        );
        swf_paths
    }

    #[test]
    fn generated_adapter_is_valid_abc_with_one_helper_per_method() {
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let bytes = build_adapter_abc(catalog, &[], super::EXTENSION_MEMBERS, true, true).unwrap();
        let abc = Reader::new(&bytes).read().unwrap();

        // + the M48 path service's walker and get / set / call, after the fixed tail.
        let path = super::path_helpers::PATH_ADAPTER_METHODS;
        let ext = super::EXTENSION_MEMBERS.len();
        assert_eq!(abc.scripts.len(), 1);
        assert_eq!(
            abc.scripts[0].traits.len(),
            catalog.len() + ext + 4 + path
        );
        assert_eq!(
            abc.methods.len(),
            catalog.len() + ext + 3 + path + 1
        );
        assert_eq!(
            abc.method_bodies.len(),
            catalog.len() + ext + 4 + path
        );

        let installer = &abc.method_bodies[catalog.len() + ext + 2];
        let mut reader = Reader::new(&installer.code);
        let mut installed_properties = 0;
        let mut void_calls = 0;
        while !reader.as_slice().is_empty() {
            match reader.read_op().unwrap() {
                swf::avm2::types::Op::SetProperty { .. } => installed_properties += 1,
                swf::avm2::types::Op::CallPropVoid { .. } => void_calls += 1,
                _ => {}
            }
        }
        assert_eq!(
            installed_properties,
            catalog.len() + ext + 1
        );
        // on_create + addCallback(ready) + addCallback(destroy) + the four path callbacks.
        assert_eq!(void_calls, 3 + 4);

        let destroy = &abc.method_bodies[catalog.len() + ext + 1];
        let mut reader = Reader::new(&destroy.code);
        let mut void_calls = 0;
        while !reader.as_slice().is_empty() {
            if matches!(
                reader.read_op().unwrap(),
                swf::avm2::types::Op::CallPropVoid { .. }
            ) {
                void_calls += 1;
            }
        }
        assert_eq!(void_calls, 2);
        assert!(abc
            .constant_pool
            .strings
            .iter()
            .any(|string| string.as_slice() == DESTROYED_EVENT.as_bytes()));

        let init = &abc.method_bodies[catalog.len() + ext + 3];
        let mut reader = Reader::new(&init.code);
        let mut callback_names = Vec::new();
        while !reader.as_slice().is_empty() {
            if let swf::avm2::types::Op::PushString { value } = reader.read_op().unwrap() {
                callback_names.push(value.0);
            }
        }
        // #2724 — assert the *identity* of the pushed callback name, not the
        // raw pool position it happens to occupy. The old `== [22]` could only
        // report "expected 22, got 23" for a whole-pool shift, and said nothing
        // about the other sixteen indices.
        assert_eq!(callback_names.len(), 1);
        let pushed = &abc.constant_pool.strings[callback_names[0] as usize - 1];
        assert_eq!(pushed.as_slice(), LOADED_CALLBACK.as_bytes());
    }

    /// #2963 — DialogueMenu / MultiActivateMenu / SPECIALMenu / Terminal all
    /// declare `BGSCodeObj` + `onCodeObjCreate` but never their own
    /// `onCodeObjDestruction` trait. `inject_host_object_adapter` now injects
    /// for these movies anyway (`has_destroy_trait: false`); this pins that
    /// `build_adapter_abc` responds by dropping the whole destroy helper —
    /// one fewer method/trait than the `true` case above, no reference to
    /// `DESTROYED_EVENT`/`DESTROY_CALLBACK` anywhere in the pool, and no
    /// `addCallback` registration for it in the installer — rather than
    /// emitting a `CallPropVoid` against a property this movie's class
    /// doesn't have.
    #[test]
    fn generated_adapter_omits_destroy_helper_when_class_lacks_the_trait() {
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let bytes = build_adapter_abc(catalog, &[], super::EXTENSION_MEMBERS, true, false).unwrap();
        let abc = Reader::new(&bytes).read().unwrap();

        // One fewer method/body/trait than the has-destroy-trait case: no
        // destroy helper.
        let path = super::path_helpers::PATH_ADAPTER_METHODS;
        let ext = super::EXTENSION_MEMBERS.len();
        assert_eq!(abc.scripts[0].traits.len(), catalog.len() + ext + 3 + path);
        assert_eq!(abc.methods.len(), catalog.len() + ext + 3 + path);
        assert_eq!(abc.method_bodies.len(), catalog.len() + ext + 3 + path);

        for absent in [DESTROYED_EVENT, DESTROY_CALLBACK] {
            assert!(
                !abc.constant_pool
                    .strings
                    .iter()
                    .any(|string| string.as_slice() == absent.as_bytes()),
                "adapter pool still carries {absent:?} with no destroy trait to call"
            );
        }

        // The installer (now at `catalog.len() + ext + 1`, since the destroy
        // helper that used to sit before it is gone) registers exactly one
        // callback — `READY_CALLBACK` — not two.
        let installer = &abc.method_bodies[catalog.len() + ext + 1];
        let mut reader = Reader::new(&installer.code);
        let mut add_callback_calls = 0;
        while !reader.as_slice().is_empty() {
            if matches!(
                reader.read_op().unwrap(),
                swf::avm2::types::Op::CallPropVoid { .. }
            ) {
                add_callback_calls += 1;
            }
        }
        // on_create + addCallback(ready) + the four path callbacks — no addCallback(destroy).
        assert_eq!(add_callback_calls, 2 + 4);
    }

    fn ops(code: &[u8]) -> Vec<Op> {
        let mut reader = Reader::new(code);
        let mut out = Vec::new();
        while !reader.as_slice().is_empty() {
            out.push(reader.read_op().unwrap());
        }
        out
    }

    /// #6998 — per-forwarder identity, not counts. A wrong constant-pool index
    /// yields a movie that loads and calls the wrong host method, and every
    /// count-based guard above stays green, so this pins each installed name
    /// end to end: installer pair `i` is (`helper_name(i)`, `<method_i>`),
    /// script trait `i + 1` is that helper with `disp_id == i + 1`, its body
    /// pushes exactly `"BGSCodeObj.<method_i>"` and takes `...rest`, and the
    /// destroy strings are in the pool iff the class declares the trait.
    /// Two uncataloged names (deliberately unsorted) ride along so the
    /// per-movie tail is covered too.
    #[test]
    fn every_forwarder_is_wired_to_its_own_name() {
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let object = catalog.host_object().unwrap();
        let extra = vec!["ZetaExtra".to_string(), "AlphaExtra".to_string()];
        let names = installed_method_names(catalog, &extra);
        for destroy in [false, true] {
            let bytes = build_adapter_abc(catalog, &extra, super::EXTENSION_MEMBERS, true, destroy).unwrap();
            let abc = Reader::new(&bytes).read().unwrap();
            let strings = &abc.constant_pool.strings;
            let string = |i: Index<String>| strings[i.as_u30() as usize - 1].clone();
            let script = &abc.scripts[0];

            // The installer is the second-to-last body of the fixed tail with or
            // without the destroy helper (the init body follows it); the M48 path
            // service's bodies come after the tail.
            let tail = abc.method_bodies.len() - super::path_helpers::PATH_ADAPTER_METHODS;
            let installer = ops(&abc.method_bodies[tail - 2].code);
            let pairs: Vec<_> = installer
                .windows(3)
                .filter_map(|w| match w {
                    [Op::GetLocal { index: 2 }, Op::GetLex { index: helper }, Op::SetProperty { index: property }] => {
                        Some((*helper, *property))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(pairs.len(), names.len(), "destroy={destroy}");

            for (i, name) in names.iter().enumerate() {
                let (helper, property) = &pairs[i];
                assert_eq!(
                    multiname_local_name(&abc, *helper).unwrap(),
                    helper_name(i).into_bytes(),
                    "installer pair {i} ({name}) names the wrong helper"
                );
                assert_eq!(
                    multiname_local_name(&abc, *property).unwrap(),
                    name.as_bytes(),
                    "installer pair {i} sets the wrong property"
                );
                let script_trait = &script.traits[i + 1];
                assert_eq!(
                    script_trait.name,
                    *helper,
                    "trait {} is not helper {i}",
                    i + 1
                );
                let TraitKind::Method { disp_id, method } = &script_trait.kind else {
                    panic!("trait {} ({name}) is not a method", i + 1);
                };
                assert_eq!(*disp_id as usize, i + 1, "{name}");
                let body = abc
                    .method_bodies
                    .iter()
                    .find(|body| body.method == *method)
                    .unwrap();
                let pushed: Vec<_> = ops(&body.code)
                    .into_iter()
                    .filter_map(|op| match op {
                        Op::PushString { value } => Some(string(value)),
                        _ => None,
                    })
                    .collect();
                assert_eq!(
                    pushed,
                    vec![format!("{}.{}", object.property, name).into_bytes()],
                    "forwarder {i} pushes the wrong transport name"
                );
                assert!(abc.methods[method.as_u30() as usize]
                    .flags
                    .contains(MethodFlags::NEED_REST));
            }

            let has = |n: &str| strings.iter().any(|x| x.as_slice() == n.as_bytes());
            for n in [
                DESTROYED_EVENT,
                DESTROY_CALLBACK,
                DESTROY_HELPER,
                object.on_destroy,
            ] {
                assert_eq!(has(n), destroy, "{n:?} with destroy={destroy}");
            }
        }
    }

    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn installed_menus_without_destroy_trait_report_the_partial_lifecycle() {
        let archive = fallout4_interface_archive();
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        for path in [
            "interface\\dialoguemenu.swf",
            "interface\\containermenu.swf",
            "interface\\multiactivatemenu.swf",
            "interface\\specialmenu.swf",
            "interface\\terminalmenu.swf",
        ] {
            let swf = archive
                .extract(path)
                .unwrap_or_else(|error| panic!("extract {path}: {error}"));
            let (_, state) = inject_host_object_adapter(&swf, catalog)
                .unwrap_or_else(|error| panic!("inject {path}: {error}"));
            assert_eq!(
                state,
                super::ScaleformHostObjectState::AdapterInjectedWithoutDestroyHook,
                "{path} must not claim a destroy hook it does not declare"
            );
        }
    }

    /// Regression for #2725: the adapter's constant pool once carried the
    /// vocabulary of a superseded install strategy — a `LoaderInfo` /
    /// `getLoaderInfoByDefinition` / `addEventListener` / `complete` root
    /// lookup and a `flash.utils::setTimeout` deferral — that no emitted op
    /// ever referenced, shipped inside every FO4 menu the engine patches. The
    /// adapter reaches the root through the patched lifecycle constructor
    /// instead, so none of it is reachable. Exact pool sizes are pinned too:
    /// the dead entries accumulated silently precisely because nothing counted.
    #[test]
    fn generated_adapter_pool_carries_no_abandoned_loader_strategy() {
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let bytes = build_adapter_abc(catalog, &[], super::EXTENSION_MEMBERS, true, true).unwrap();
        let abc = Reader::new(&bytes).read().unwrap();

        // `flash.display` is not here: since #7036 the path service's attach names
        // `flash.display.DisplayObject` for its type check — none of the loader strategy below.
        for abandoned in [
            "flash.utils",
            "LoaderInfo",
            "getLoaderInfoByDefinition",
            "addEventListener",
            "setTimeout",
            "target",
            "content",
            "complete",
        ] {
            assert!(
                !abc.constant_pool
                    .strings
                    .iter()
                    .any(|string| string.as_slice() == abandoned.as_bytes()),
                "adapter constant pool still ships the abandoned {abandoned:?} entry"
            );
        }

        // 18 fixed strings + 3 per catalog method (helper name, `BGSCodeObj.X`
        // transport name, bare method name); 12 fixed multinames + 2 per method
        // (helper, installed property); public + `flash.external` namespaces.
        // + the M48 path service's entries, its two namespaces (#7036 attach) and its one
        // namespace set (`o[k]`).
        // + M48 GUI-GFX-002: `Extensions` class name (1 string, 1 multiname) +
        //   `_global` (1 string, 1 multiname) + per extension member:
        //   transport string, property string (2 strings) and helper + property
        //   multinames (2 multinames).
        use super::path_helpers::{PATH_ADAPTER_MULTINAMES, PATH_ADAPTER_NAMESPACES, PATH_ADAPTER_STRINGS};
        let ext = super::EXTENSION_MEMBERS.len();
        assert_eq!(abc.constant_pool.strings.len(), 20 + catalog.len() * 3 + ext * 3 + PATH_ADAPTER_STRINGS);
        assert_eq!(abc.constant_pool.multinames.len(), 14 + catalog.len() * 2 + ext * 2 + PATH_ADAPTER_MULTINAMES);
        assert_eq!(abc.constant_pool.namespaces.len(), 2 + PATH_ADAPTER_NAMESPACES);
        assert_eq!(abc.constant_pool.namespace_sets.len(), 1);
    }

    /// #2718 (SAFEUI-04) — the corpus sweep the pre-fix version of this test
    /// could not be: it inspected **three** movies out of 311 and was
    /// `#[ignore]`d, so 308 shipped menus were unverified against the catalog
    /// and nothing ran in a normal `cargo test`. It now walks every `.swf` in
    /// the interface archive. It is `#[ignore]`d again since #6999, now that
    /// the real-data lane runs the crate's `--ignored` suite: a self-skip
    /// reported green wherever the archive was missing, CI included.
    ///
    /// The assertion also changed shape with the fix. `referenced ⊆ catalog`
    /// is no longer the safety property — an uncataloged method is no longer
    /// fatal, because injection installs a forwarder for the *union* of the
    /// catalog and this movie's own call sites. What must hold now is that
    /// the scan those forwarders come from actually succeeds on every real
    /// menu: a scan failure silently degrades injection back to catalog-only
    /// and re-arms the Error #1006 the fix removes. The catalog gap itself is
    /// reported rather than asserted — it is a to-do list for the catalog's
    /// `kind`/response metadata, not a load-blocker.
    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn installed_fallout4_host_calls_are_all_forwarded() {
        let archive = fallout4_interface_archive();
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let swf_paths = fallout4_swf_paths(&archive);

        let mut referenced = std::collections::BTreeSet::new();
        let mut uncataloged = std::collections::BTreeSet::new();
        let mut failures = Vec::new();
        let mut scanned = 0usize;
        for movie in &swf_paths {
            let swf = match archive.extract(movie) {
                Ok(swf) => swf,
                Err(error) => {
                    failures.push(format!("{movie}: extract failed: {error}"));
                    continue;
                }
            };
            match referenced_host_methods(&swf) {
                Ok(methods) => {
                    scanned += 1;
                    uncataloged.extend(uncataloged_host_methods(catalog, &methods));
                    referenced.extend(methods);
                }
                Err(error) => failures.push(format!("{movie}: host-call scan failed: {error}")),
            }
        }

        assert!(
            failures.is_empty(),
            "{} of {} FO4 SWFs could not be scanned for BGSCodeObj call sites — injection \
             falls back to catalog-only forwarders for these, which is exactly the \
             Error #1006 exposure #2718 removes:\n{}",
            failures.len(),
            swf_paths.len(),
            failures.join("\n"),
        );

        // #2966 — was a `note:`-only warning list; the catalog is now
        // regenerated FROM this sweep's own inventory (269 entries: the
        // original 138 F4CF-sourced ones plus every one of the 131 real call
        // sites this measurement found outside them), so a non-empty
        // `uncataloged` here is a real regression — the catalog falling
        // behind the corpus again — not an expected steady state.
        assert!(
            uncataloged.is_empty(),
            "{} BGSCodeObj method(s) called by the {scanned}-movie corpus are outside the \
             {}-entry catalog (forwarded, but land as `ScaleformHostDispatch::Unknown` with \
             no catalog `kind`) — add them to FALLOUT4_BGS_CODE_OBJECT_METHODS: {uncataloged:?}",
            uncataloged.len(),
            catalog.len(),
        );

        // #2727 — the reverse direction. `referenced ⊆ catalog` alone can never
        // fail on a *bogus* catalog entry, which is how the mangled
        // `functiononGPSModeButtonClicked` (#2726) survived into a checked-in
        // 138-method catalog.
        let unreferenced = catalog
            .methods()
            .iter()
            .map(|method| method.name)
            .filter(|name| !referenced.contains(*name))
            .collect::<Vec<_>>();
        // #2966 — an upper bound, not an exact pin: menus outside this one
        // archive (DLC/Creation Club content this repo has no on-disk archive
        // to sweep, per FALLOUT4_BGS_CODE_OBJECT_METHODS's doc comment) can
        // legitimately reference an entry this corpus alone never calls, so
        // the count can drop. It must not grow past the 45 measured on
        // 2026-08-19 without a human deciding whether the new entry is
        // DLC/mod surface (keep) or another scraping artifact (fix).
        assert!(
            unreferenced.len() <= 45,
            "{} of {} catalog entries are unreferenced by the whole {scanned}-movie corpus, \
             more than the 45 measured on 2026-08-19 — a new entry here is either real DLC/mod \
             surface (update this bound) or a scraping artifact (fix the catalog): \
             {unreferenced:?}",
            unreferenced.len(),
            catalog.len()
        );
    }

    /// #2718 — the union rule itself. A method the movie calls but the catalog
    /// lacks must be installed; one the catalog already has must not be
    /// installed twice (each forwarder's trait carries a sequential `disp_id`);
    /// and a plain `Object` member must never be shadowed by a forwarder that
    /// would send `toString()` to the engine.
    #[test]
    fn uncataloged_methods_are_the_union_minus_catalog_and_object_members() {
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let referenced = ["PlaySound", "SomeUnknownFO4Method", "toString", "valueOf"]
            .into_iter()
            .map(str::to_string)
            .collect::<std::collections::BTreeSet<_>>();
        assert!(catalog.contains("PlaySound"), "test premise");

        assert_eq!(
            uncataloged_host_methods(catalog, &referenced),
            vec!["SomeUnknownFO4Method".to_string()]
        );
    }

    /// #3151 — these lifecycle-looking names used to be silently discarded
    /// inside the bytecode inventory. Keep the regression at the scanner
    /// boundary: reverting the old skip makes this fail even if the catalog
    /// and adapter-generator tests remain green.
    #[test]
    fn init_and_release_code_obj_calls_are_reported_by_inventory() {
        let public_name = Index::new(0);
        let namespace = Index::new(1);
        let bgs_name = Index::new(1);
        let init_name = Index::new(2);
        let release_name = Index::new(3);
        let bgs_qname = Index::new(1);
        let init_qname = Index::new(2);
        let release_qname = Index::new(3);
        let method = Method {
            name: Index::new(0),
            params: Vec::new(),
            return_type: Index::new(0),
            flags: MethodFlags::empty(),
            body: Some(Index::new(0)),
        };
        let abc = AbcFile {
            major_version: 46,
            minor_version: 16,
            constant_pool: ConstantPool {
                ints: Vec::new(),
                uints: Vec::new(),
                doubles: Vec::new(),
                strings: vec![
                    b"BGSCodeObj".to_vec(),
                    b"InitCodeObj".to_vec(),
                    b"ReleaseCodeObj".to_vec(),
                ],
                namespaces: vec![Namespace::Package(public_name)],
                namespace_sets: Vec::new(),
                multinames: vec![
                    Multiname::QName {
                        namespace,
                        name: bgs_name,
                    },
                    Multiname::QName {
                        namespace,
                        name: init_name,
                    },
                    Multiname::QName {
                        namespace,
                        name: release_name,
                    },
                ],
            },
            methods: vec![method],
            metadata: Vec::new(),
            instances: Vec::new(),
            classes: Vec::new(),
            scripts: Vec::new(),
            method_bodies: vec![MethodBody {
                method: Index::new(0),
                max_stack: 1,
                num_locals: 1,
                init_scope_depth: 0,
                max_scope_depth: 0,
                code: write_ops(&[
                    swf::avm2::types::Op::GetLex { index: bgs_qname },
                    swf::avm2::types::Op::CallPropVoid {
                        index: init_qname,
                        num_args: 0,
                    },
                    swf::avm2::types::Op::GetLex { index: bgs_qname },
                    swf::avm2::types::Op::CallPropVoid {
                        index: release_qname,
                        num_args: 0,
                    },
                    swf::avm2::types::Op::ReturnVoid,
                ])
                .unwrap(),
                exceptions: Vec::new(),
                traits: Vec::new(),
            }],
        };
        let mut abc_bytes = Vec::new();
        Writer::new(&mut abc_bytes).write(abc).unwrap();
        let tags = [Tag::DoAbc2(DoAbc2 {
            flags: DoAbc2Flag::empty(),
            name: SwfStr::from_utf8_str("inventory-regression"),
            data: &abc_bytes,
        })];

        assert_eq!(
            referenced_host_methods_in_tags(&tags).unwrap(),
            ["InitCodeObj".to_string(), "ReleaseCodeObj".to_string()]
                .into_iter()
                .collect()
        );
    }

    /// #2718 — and the union really reaches the emitted bytecode: an extra
    /// method adds one more forwarder, one more installed property, and its
    /// name to the transport strings, without disturbing the fixed tail
    /// (ready / destroy / installer / script init).
    #[test]
    fn an_uncataloged_method_gets_its_own_installed_forwarder() {
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let extra = vec!["SomeUnknownFO4Method".to_string()];
        let bytes = build_adapter_abc(catalog, &extra, super::EXTENSION_MEMBERS, true, true).unwrap();
        let abc = Reader::new(&bytes).read().unwrap();
        let installed = catalog.len() + extra.len();
        let ext = super::EXTENSION_MEMBERS.len();

        let path = super::path_helpers::PATH_ADAPTER_METHODS;
        assert_eq!(abc.methods.len(), installed + ext + 4 + path);
        assert_eq!(abc.method_bodies.len(), installed + ext + 4 + path);
        assert_eq!(abc.scripts[0].traits.len(), installed + ext + 4 + path);

        let installer = &abc.method_bodies[installed + ext + 2];
        let mut reader = Reader::new(&installer.code);
        let mut installed_properties = 0;
        while !reader.as_slice().is_empty() {
            if matches!(
                reader.read_op().unwrap(),
                swf::avm2::types::Op::SetProperty { .. }
            ) {
                installed_properties += 1;
            }
        }
        // One per installed method (BGSCodeObj + extension members), plus the root-slot store.
        assert_eq!(installed_properties, installed + ext + 1);

        for expected in ["SomeUnknownFO4Method", "BGSCodeObj.SomeUnknownFO4Method"] {
            assert!(
                abc.constant_pool
                    .strings
                    .iter()
                    .any(|string| string.as_slice() == expected.as_bytes()),
                "adapter pool is missing {expected:?}"
            );
        }
    }

    /// Regression for #2717 / SAFEUI-03: `inject_host_object_adapter`
    /// fully parses and re-serializes the ENTIRE movie (every font,
    /// bitmap, sprite, sound, shape tag decoded and re-encoded, not
    /// copied) rather than the raw-tag-splice strategy its sibling
    /// `navigator.rs::prepare_import_asset_swf` uses. Before this test the
    /// only real-data evidence for "lossless on FO4 content" was 2 of 311
    /// menus, checked by an `#[ignore]`d test that never runs in CI. This
    /// sweeps every `.swf` in the FO4 interface archive through
    /// injection and asserts the output re-parses. #6999 — `#[ignore]`d,
    /// because the corpus is multi-gigabyte game data that can't ship with
    /// the repo; the real-data lane's `--ignored` run sweeps it and fails on a
    /// missing archive (the earlier self-skip reported green without one).
    ///
    /// #2963 — `DialogueMenu`, `MultiActivateMenu`, `SPECIALMenu` and
    /// `Terminal` used to be excluded here (`KNOWN_MISSING_ON_DESTROY_TRAIT`):
    /// their lifecycle class declares `BGSCodeObj` + `onCodeObjCreate` but no
    /// `onCodeObjDestruction` trait of its own — legal, real, shipped ABC —
    /// and the old three-trait class predicate made that a hard `Err` that
    /// every caller (`SwfPlayer::new` / `new_with_profile` /
    /// `from_resource_provider`) propagated, so these 4 real Fallout 4 menus
    /// failed to load entirely. `inject_host_object_adapter` now only
    /// requires `BGSCodeObj` + `onCodeObjCreate` to find the lifecycle class,
    /// and skips wiring the destroy helper when the class lacks the trait —
    /// so all four now inject with no exclusion needed. If this assertion
    /// starts failing on a real corpus, that is a new, real regression, not
    /// a resurfaced on-destroy gap.
    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn all_installed_fallout4_swfs_round_trip_through_injection() {
        let archive = fallout4_interface_archive();
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);
        let swf_paths = fallout4_swf_paths(&archive);

        let mut injected_count = 0usize;
        let mut failures = Vec::new();
        for movie_path in &swf_paths {
            let swf = match archive.extract(movie_path) {
                Ok(data) => data,
                Err(error) => {
                    failures.push(format!("{movie_path}: extract failed: {error}"));
                    continue;
                }
            };
            match inject_host_object_adapter(&swf, catalog) {
                Ok((patched, state)) => {
                    if state.adapter_injected() {
                        injected_count += 1;
                        // The structural sanity check #2717 asks for: the
                        // fully re-serialized movie must still be a valid
                        // SWF. This does NOT prove byte-for-byte losslessness
                        // (that needs the raw-tag-splice rewrite the issue's
                        // primary suggested fix describes) — it proves the
                        // `swf` crate's write path didn't produce a movie
                        // that can no longer be parsed at all, which is the
                        // failure mode a corrupted re-encode would produce.
                        let reparsed = swf::decompress_swf(patched.as_slice())
                            .map_err(|error| error.to_string())
                            .and_then(|decompressed| {
                                swf::parse_swf(&decompressed)
                                    .map_err(|error| error.to_string())
                                    .map(|_movie| ())
                            });
                        if let Err(error) = reparsed {
                            failures.push(format!(
                                "{movie_path}: patched output failed to re-parse: {error}"
                            ));
                        }
                    }
                }
                Err(error) => {
                    failures.push(format!("{movie_path}: injection failed: {error}"));
                }
            }
        }

        assert!(
            failures.is_empty(),
            "{} of {} FO4 SWFs failed the injection round-trip ({injected_count} actually \
             went through AVM2 adapter injection):\n{}",
            failures.len(),
            swf_paths.len(),
            failures.join("\n"),
        );
    }

    #[test]
    fn marker_without_a_lifecycle_class_degrades_to_not_present() {
        // #3428 — this used to be a hard `Err` (`.unwrap_err()`, asserting
        // the error mentioned "lifecycle class"). The byte scan hits
        // ("BGSCodeObj"/"onCodeObjCreate" are present as constant-pool
        // strings, via `marker_abc`'s `instances: Vec::new()`), but no
        // instance carries either trait, so no lifecycle class can ever be
        // found. That is exactly the "movie has no host object" case
        // `ScaleformHostObjectState::NotPresent` exists for, not a reason to
        // refuse the whole menu load.
        let source = synthetic_movie(marker_abc());
        let (bytes, state) = inject_host_object_adapter(
            &source,
            ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2),
        )
        .expect("a movie with no resolvable lifecycle class must degrade, not fail");
        assert_eq!(state, ScaleformHostObjectState::NotPresent);
        assert_eq!(bytes, source);
    }

    /// #7487 — exercise class discovery and constructor patching for the #2963 lifecycle.
    #[test]
    fn lifecycle_class_with_only_a_create_hook_gets_the_adapter() {
        use super::{add_multiname, add_namespace, add_string, method_trait, qname};
        use swf::avm2::types::{Class, Instance, Trait};

        let mut abc = marker_abc();
        let pool = &mut abc.constant_pool;
        let empty = add_string(&mut pool.strings, Vec::new());
        let public = add_namespace(&mut pool.namespaces, Namespace::Package(empty));
        let root = add_string(&mut pool.strings, b"TestMenu".to_vec());
        let root = add_multiname(&mut pool.multinames, qname(public, root));
        let property = add_multiname(&mut pool.multinames, qname(public, Index::new(1)));
        let create = add_multiname(&mut pool.multinames, qname(public, Index::new(2)));
        let create_method = Index::new(1);
        let mut method = abc.methods[0].clone();
        method.body = Some(Index::new(1));
        abc.methods.push(method);
        let mut body = abc.method_bodies[0].clone();
        body.method = create_method;
        abc.method_bodies.push(body);
        abc.instances.push(Instance {
            name: root,
            super_name: Index::new(0),
            is_sealed: true,
            is_final: false,
            is_interface: false,
            protected_namespace: None,
            interfaces: Vec::new(),
            init_method: Index::new(0),
            traits: vec![
                Trait {
                    name: property,
                    kind: TraitKind::Slot { slot_id: 1, type_name: Index::new(0), value: None },
                    metadata: Vec::new(),
                    is_final: false,
                    is_override: false,
                },
                method_trait(create, create_method, 0),
            ],
        });
        abc.classes.push(Class { init_method: create_method, traits: Vec::new() });
        let constructor = &mut abc.method_bodies[0];
        constructor.max_stack = 2;
        constructor.code = write_ops(&[
            Op::GetLocal { index: 0 },
            Op::PushNull,
            Op::InitProperty { index: property },
            Op::ReturnVoid,
        ]).unwrap();

        let source = synthetic_movie(abc);
        let (bytes, state) = inject_host_object_adapter(
            &source,
            ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2),
        ).unwrap();
        assert_eq!(state, ScaleformHostObjectState::AdapterInjectedWithoutDestroyHook);
        assert_ne!(bytes, source);
    }

    fn synthetic_movie(abc: AbcFile) -> Vec<u8> {
        let mut bytes = Vec::new();
        Writer::new(&mut bytes).write(abc).unwrap();
        let mut header = swf::Header::default_with_swf_version(15);
        header.num_frames = 1;
        header.frame_rate = swf::Fixed8::from_f32(30.0);
        let tags = [
            Tag::FileAttributes(FileAttributes::IS_ACTION_SCRIPT_3),
            Tag::DoAbc2(DoAbc2 {
                flags: DoAbc2Flag::empty(),
                name: SwfStr::from_utf8_str("contract-marker"),
                data: &bytes,
            }),
            Tag::ShowFrame,
        ];
        let mut source = Vec::new();
        swf::write_swf(&header, &tags, &mut source).unwrap();

        source
    }

    fn marker_abc() -> AbcFile {
        let method = Method {
            name: Index::new(0),
            params: Vec::new(),
            return_type: Index::new(0),
            flags: MethodFlags::empty(),
            body: Some(Index::new(0)),
        };
        AbcFile {
            major_version: 46,
            minor_version: 16,
            constant_pool: ConstantPool {
                ints: Vec::new(),
                uints: Vec::new(),
                doubles: Vec::new(),
                strings: vec![b"BGSCodeObj".to_vec(), b"onCodeObjCreate".to_vec()],
                namespaces: Vec::new(),
                namespace_sets: Vec::new(),
                multinames: Vec::new(),
            },
            methods: vec![method],
            metadata: Vec::new(),
            instances: Vec::new(),
            classes: Vec::new(),
            scripts: vec![Script {
                init_method: Index::new(0),
                traits: Vec::new(),
            }],
            method_bodies: vec![MethodBody {
                method: Index::new(0),
                max_stack: 1,
                num_locals: 1,
                init_scope_depth: 1,
                max_scope_depth: 2,
                code: write_ops(&[
                    swf::avm2::types::Op::GetLocal { index: 0 },
                    swf::avm2::types::Op::PushScope,
                    swf::avm2::types::Op::ReturnVoid,
                ])
                .unwrap(),
                exceptions: Vec::new(),
                traits: Vec::new(),
            }],
        }
    }

    /// Regression for #2716 / SAFEUI-02: the injected bootstrap needs
    /// `existing_max_stack + 2` headroom for ANY existing depth, not just
    /// `max(existing_max_stack, 2)`. The pre-fix formula was a no-op for
    /// every constructor that already declares `max_stack >= 2` — which is
    /// every real one (an `InitProperty` alone needs three operands) — so
    /// pin the case that formula silently got wrong: a constructor whose
    /// declared depth already exceeds 2 must still grow by exactly 2, not
    /// stay unchanged.
    #[test]
    fn injected_bootstrap_headroom_adds_two_regardless_of_existing_depth() {
        for existing in [0u32, 1, 2, 3, 5, 10] {
            let fixed = max_stack_with_injected_bootstrap_headroom(existing);
            assert_eq!(
                fixed,
                existing + 2,
                "existing_max_stack={existing}: bootstrap needs exactly 2 \
                 slots of headroom above whatever depth the constructor \
                 already reaches"
            );

            // The retired `.max(2)` formula this replaces: correct only by
            // coincidence at existing <= 2, and silently wrong (stays flat
            // instead of growing) for every existing depth above that —
            // exactly the BGSCodeObj-inside-an-expression (D > 0) shape
            // #2716 describes.
            let retired_formula = existing.max(2);
            if existing > 2 {
                assert_ne!(
                    fixed, retired_formula,
                    "existing_max_stack={existing}: the fixed formula must \
                     diverge from the retired one here, or this test isn't \
                     actually exercising the bug #2716 fixes"
                );
            }
        }
    }

    /// `saturating_add` must not wrap even at the type's ceiling — ABC
    /// `max_stack` is a `u30` in the format (so real inputs never
    /// approach `u32::MAX`), but the Rust field is a plain `u32` and the
    /// arithmetic operator must stay a deliberate, safe choice rather
    /// than an overflow-panicking `+`.
    #[test]
    fn injected_bootstrap_headroom_saturates_instead_of_wrapping() {
        assert_eq!(
            max_stack_with_injected_bootstrap_headroom(u32::MAX),
            u32::MAX
        );
        assert_eq!(
            max_stack_with_injected_bootstrap_headroom(u32::MAX - 1),
            u32::MAX
        );
    }

    /// #2970 — `ADAPTER_NAME` was written as the injected tag's name and never
    /// read back, and `patch_root_constructor` simply spliced in front of the
    /// first `InitProperty`/`SetProperty` naming `BGSCodeObj`. Feeding
    /// already-patched bytes back through would emit a second adapter script
    /// with the same trait names into the same domain and call the installer
    /// twice, re-firing `onCodeObjCreate`.
    ///
    /// No live double-injection path exists today, which is why it was LOW —
    /// so this is pinned on real shipped movies rather than a synthetic one,
    /// because the whole risk is that a future caller (byte caching, or
    /// rebuilding a player from its current movie) reaches it with real bytes.
    /// Needs FO4 installed, like its corpus siblings (`#[ignore]`d, #6999).
    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn re_injecting_already_patched_bytes_is_a_no_op() {
        let archive = fallout4_interface_archive();
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);

        let adapter_tag_count = |bytes: &[u8]| -> usize {
            let decompressed = swf::decompress_swf(bytes).expect("decompress patched movie");
            let movie = swf::parse_swf(&decompressed).expect("parse patched movie");
            movie
                .tags
                .iter()
                .filter(|tag| {
                    matches!(tag, Tag::DoAbc2(do_abc)
                        if do_abc.name == SwfStr::from_utf8_str(super::ADAPTER_NAME))
                })
                .count()
        };

        let mut checked = 0usize;
        for movie_path in fallout4_swf_paths(&archive) {
            let Ok(swf) = archive.extract(&movie_path) else {
                continue;
            };
            let Ok((once, state)) = inject_host_object_adapter(&swf, catalog) else {
                continue;
            };
            if !state.adapter_injected() {
                continue;
            }
            checked += 1;

            assert_eq!(
                adapter_tag_count(&once),
                1,
                "{movie_path}: first pass should install exactly one adapter tag"
            );

            let (twice, second_state) = inject_host_object_adapter(&once, catalog)
                .unwrap_or_else(|error| panic!("{movie_path}: second pass errored: {error}"));

            assert_eq!(
                second_state, state,
                "{movie_path}: an already-patched movie is still 'adapter injected'"
            );
            assert_eq!(
                adapter_tag_count(&twice),
                1,
                "{movie_path}: second pass duplicated the adapter script (#2970)"
            );
            // The strongest form of the guarantee: injection is idempotent
            // byte-for-byte, so nothing downstream can observe a second pass.
            assert_eq!(
                twice, once,
                "{movie_path}: re-injection changed the bytes — the guard is not \
                 short-circuiting before the splice (#2970)"
            );

            if checked >= 12 {
                break; // A dozen real movies is ample; the corpus sweep is elsewhere.
            }
        }

        assert!(
            checked > 0,
            "no FO4 movie reached AdapterInjected — this guard proved nothing"
        );
        eprintln!("[#2970] idempotency verified on {checked} shipped FO4 movie(s)");
    }

    /// #2970 SIBLING — the tag scan short-circuits before `patch_root_constructor`
    /// on the normal path, so this pins the inner guard independently: called
    /// directly on an already-patched root ABC it must refuse rather than
    /// splice a second bootstrap in front of the same `BGSCodeObj` init.
    #[test]
    #[ignore = "needs Fallout 4 game data on disk"]
    fn patching_an_already_patched_root_constructor_is_rejected() {
        let archive = fallout4_interface_archive();
        let catalog = ScaleformHostCatalog::for_profile(ScaleformProfile::Fallout4Avm2);

        for movie_path in fallout4_swf_paths(&archive) {
            let Ok(swf) = archive.extract(&movie_path) else {
                continue;
            };
            let Ok((once, state)) = inject_host_object_adapter(&swf, catalog) else {
                continue;
            };
            if !state.adapter_injected() {
                continue;
            }

            // Strip the adapter tag so the outer guard cannot short-circuit,
            // leaving a root ABC that is still patched.
            let decompressed = swf::decompress_swf(&*once).expect("decompress");
            let mut movie = swf::parse_swf(&decompressed).expect("parse");
            movie.tags.retain(|tag| {
                !matches!(tag, Tag::DoAbc2(do_abc)
                    if do_abc.name == SwfStr::from_utf8_str(super::ADAPTER_NAME))
            });
            let mut stripped = Vec::new();
            swf::write_swf(movie.header.swf_header(), &movie.tags, &mut stripped)
                .expect("re-serialize");

            let error = inject_host_object_adapter(&stripped, catalog)
                .expect_err("a patched root constructor must be refused (#2970)");
            assert!(
                error.contains(super::INSTALL_HELPER),
                "expected the refusal to name {}, got: {error}",
                super::INSTALL_HELPER
            );
            eprintln!("[#2970] inner guard verified on {movie_path}");
            return;
        }
        eprintln!("[#2970] no FO4 movie reached AdapterInjected; inner guard unverified");
    }
}
