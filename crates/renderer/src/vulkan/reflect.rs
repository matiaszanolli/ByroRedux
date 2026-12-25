//! SPIR-V → descriptor layout reflection (issue #427).
//!
//! Hand-written `DescriptorSetLayoutBinding` arrays in pipeline modules drift
//! silently against `layout(set=N, binding=M)` declarations in the GLSL
//! source, because Vulkan only validates count/type overlap at pipeline
//! creation — a binding-index mismatch passes `vkCreateDescriptorSetLayout`
//! without warning and only surfaces as a wrong-read at draw time.
//!
//! This module parses the SPIR-V at startup and cross-checks every descriptor
//! declared in the shader against the hand-written layout. Every pipeline
//! calls [`validate_set_layout`] before `vkCreateDescriptorSetLayout`; a
//! mismatch returns a descriptive `anyhow::Error` which the caller `.expect()`s
//! so startup fails loudly.
//!
//! Supported descriptor types (the full set the engine uses today):
//! - `UNIFORM_BUFFER` — `OpTypeStruct` with `Block`, storage class `Uniform`
//! - `STORAGE_BUFFER` — `OpTypeStruct` with `BufferBlock` or storage class
//!   `StorageBuffer`
//! - `COMBINED_IMAGE_SAMPLER` — `OpTypeSampledImage`
//! - `SAMPLED_IMAGE` — `OpTypeImage` with `sampled=1`
//! - `STORAGE_IMAGE` — `OpTypeImage` with `sampled=2`
//! - `ACCELERATION_STRUCTURE_KHR` — `OpTypeAccelerationStructureKHR`
//! - `SAMPLER` — `OpTypeSampler`
//!
//! A `descriptor_count` of 0 in the reflected output means the shader declared
//! an `OpTypeRuntimeArray` (bindless); the Vulkan layout can declare any
//! count in that case.

#[cfg(test)]
use crate::vulkan::descriptors::compute_binding;
use anyhow::{anyhow, bail, Result};
use ash::vk;
use rspirv::binary;
use rspirv::dr::{Instruction, Loader, Module};
use rspirv::spirv::{Decoration, Op, StorageClass};
use std::collections::HashMap;

/// A single descriptor declaration extracted from a SPIR-V shader module.
#[derive(Debug, Clone, Copy)]
pub struct ReflectedBinding {
    pub set: u32,
    pub binding: u32,
    pub descriptor_type: vk::DescriptorType,
    /// 0 = `OpTypeRuntimeArray` (bindless); otherwise the fixed array length
    /// (or 1 for scalar descriptors).
    pub count: u32,
    /// Whether any function body refers to the variable. An included header
    /// declares bindings a given stage never touches, and Vulkan asks for a
    /// layout stage flag only where a binding is used. A function nothing calls
    /// counts too, which errs towards requiring the flag.
    pub used: bool,
}

/// One shader stage passed to [`validate_set_layout`].
pub struct ReflectedShader<'a> {
    pub name: &'a str,
    pub spirv: &'a [u8],
}

#[derive(Default)]
struct DecoInfo {
    set: Option<u32>,
    binding: Option<u32>,
    is_block: bool,
    is_buffer_block: bool,
}

/// #5736 — the shared parse prologue every public reflect entry opens
/// with: a word-length check (SPIR-V is a stream of u32s) then the module
/// parse. The error messages live here so a reword lands in one place —
/// the newest function was a paste of an older one (`a5a0b2598`), which is
/// exactly how the copies drift.
fn parse_module(spirv_bytes: &[u8]) -> Result<Module> {
    if !spirv_bytes.len().is_multiple_of(4) {
        bail!(
            "SPIR-V byte length {} is not a multiple of 4",
            spirv_bytes.len()
        );
    }
    let mut loader = Loader::new();
    binary::parse_bytes(spirv_bytes, &mut loader)
        .map_err(|e| anyhow!("SPIR-V parse failed: {e:?}"))?;
    Ok(loader.module())
}

/// The id/type-instruction table every lookup pass rebuilds: every
/// `types_global_values` instruction that carries a result id.
fn type_table(module: &Module) -> HashMap<u32, Instruction> {
    let mut types: HashMap<u32, Instruction> = HashMap::new();
    for inst in &module.types_global_values {
        if let Some(id) = inst.result_id {
            types.insert(id, inst.clone());
        }
    }
    types
}

/// (struct id, its `OpTypeStruct` instruction, the module's id→type
/// instruction table) — what [`named_struct`] resolves a debug name to.
type NamedStructLookup = (u32, Instruction, HashMap<u32, Instruction>);

/// #5736 — the byte-for-byte named-struct lookup
/// `uniform_block_size_by_name` and
/// `uniform_block_member_offsets_by_name` shared: the `OpName` scan for
/// the GLSL block-type name, the type table, and the `OpTypeStruct`
/// check. `Ok(None)` = no such name (the caller's "block absent"
/// contract); `Err` = a name that resolves to something that is not a
/// struct, or a dangling id.
fn named_struct(module: &Module, name: &str) -> Result<Option<NamedStructLookup>> {
    let mut struct_id = None;
    for inst in &module.debug_names {
        if inst.class.opcode != Op::Name {
            continue;
        }
        if inst.operands[1].unwrap_literal_string() == name {
            struct_id = Some(inst.operands[0].unwrap_id_ref());
            break;
        }
    }
    let Some(struct_id) = struct_id else {
        return Ok(None);
    };

    let types = type_table(module);
    let struct_inst = types
        .get(&struct_id)
        .ok_or_else(|| anyhow!("struct id={struct_id} ({name}) not in type table"))?
        .clone();
    if struct_inst.class.opcode != Op::TypeStruct {
        bail!("id={struct_id} named {name} is not an OpTypeStruct");
    }
    Ok(Some((struct_id, struct_inst, types)))
}

/// Parse the SPIR-V module and return every `(set, binding, type, count)` it
/// declares. Non-descriptor `OpVariable`s (inputs, outputs, push constants,
/// private workgroup data) are skipped.
pub fn reflect_bindings(spirv_bytes: &[u8]) -> Result<Vec<ReflectedBinding>> {
    let module = parse_module(spirv_bytes)?;

    // Pass 1: collect DescriptorSet/Binding/Block/BufferBlock decorations.
    let mut decos: HashMap<u32, DecoInfo> = HashMap::new();
    for inst in &module.annotations {
        if inst.class.opcode != Op::Decorate {
            continue;
        }
        if inst.operands.len() < 2 {
            continue;
        }
        let target = inst.operands[0].unwrap_id_ref();
        let deco = inst.operands[1].unwrap_decoration();
        let entry = decos.entry(target).or_default();
        match deco {
            Decoration::DescriptorSet => {
                if let Some(op) = inst.operands.get(2) {
                    entry.set = Some(op.unwrap_literal_bit32());
                }
            }
            Decoration::Binding => {
                if let Some(op) = inst.operands.get(2) {
                    entry.binding = Some(op.unwrap_literal_bit32());
                }
            }
            Decoration::Block => entry.is_block = true,
            Decoration::BufferBlock => entry.is_buffer_block = true,
            _ => {}
        }
    }

    // Pass 2: index every type / constant / global variable by id.
    let types = type_table(&module);

    let referenced: std::collections::HashSet<u32> = module
        .functions
        .iter()
        .flat_map(|f| &f.blocks)
        .flat_map(|b| &b.instructions)
        .flat_map(|i| &i.operands)
        .filter_map(|op| op.id_ref_any())
        .collect();

    // Pass 3: resolve each decorated OpVariable to a ReflectedBinding.
    let mut out = Vec::new();
    for inst in &module.types_global_values {
        if inst.class.opcode != Op::Variable {
            continue;
        }
        let Some(var_id) = inst.result_id else {
            continue;
        };
        let Some(deco) = decos.get(&var_id) else {
            continue;
        };
        let (Some(set), Some(binding)) = (deco.set, deco.binding) else {
            continue;
        };

        let storage_class = inst.operands[0].unwrap_storage_class();
        let ptr_type_id = inst
            .result_type
            .ok_or_else(|| anyhow!("OpVariable id={var_id} has no result_type"))?;
        let ptr_ty = types
            .get(&ptr_type_id)
            .ok_or_else(|| anyhow!("pointer type id={ptr_type_id} not found"))?;
        if ptr_ty.class.opcode != Op::TypePointer {
            bail!(
                "OpVariable id={var_id} result_type is not OpTypePointer (got {:?})",
                ptr_ty.class.opcode
            );
        }
        // OpTypePointer operands: [storage_class, pointee_type_id]
        let pointee_id = ptr_ty.operands[1].unwrap_id_ref();
        let (descriptor_type, count) =
            resolve_descriptor_type(pointee_id, storage_class, &types, &decos)?;

        out.push(ReflectedBinding {
            set,
            binding,
            descriptor_type,
            count,
            used: referenced.contains(&var_id),
        });
    }
    Ok(out)
}

/// Reflect the `Location`-decorated **output** variables of a SPIR-V module,
/// returning their sorted, de-duplicated locations. Built-in outputs
/// (`gl_FragDepth` etc.) carry a `BuiltIn` decoration rather than `Location`
/// and are excluded — so for a fragment shader this is exactly the set of
/// user-declared color outputs, which must match the render pass's color
/// attachment count or pipeline creation fails at runtime. Guards #1583's
/// removal of the dead ReSTIR reservoir output (location 6) from silently
/// drifting back out of sync with the G-buffer (cross-link #1564).
pub fn reflect_output_locations(spirv_bytes: &[u8]) -> Result<Vec<u32>> {
    let module = parse_module(spirv_bytes)?;

    // `Location` decorations keyed by target variable id.
    let mut locations: HashMap<u32, u32> = HashMap::new();
    for inst in &module.annotations {
        if inst.class.opcode != Op::Decorate || inst.operands.len() < 3 {
            continue;
        }
        if inst.operands[1].unwrap_decoration() == Decoration::Location {
            locations.insert(
                inst.operands[0].unwrap_id_ref(),
                inst.operands[2].unwrap_literal_bit32(),
            );
        }
    }

    let mut out = Vec::new();
    for inst in &module.types_global_values {
        if inst.class.opcode != Op::Variable {
            continue;
        }
        if inst.operands[0].unwrap_storage_class() != StorageClass::Output {
            continue;
        }
        if let Some(var_id) = inst.result_id
            && let Some(&loc) = locations.get(&var_id) {
                out.push(loc);
            }
    }
    out.sort_unstable();
    out.dedup();
    Ok(out)
}

/// Read the (major, minor) SPIR-V version stamp from a module's header.
///
/// Read directly from the committed SPIR-V header word — no recompile, no
/// `glslangValidator`. Every shader in this engine is compiled with plain
/// `glslangValidator -V` (no `--target-env`), which stamps SPIR-V 1.0; a
/// stray `--target-env` flag bumps the emitted version (e.g. `vulkan1.2` →
/// 1.5) without changing anything a byte-diff of I/O semantics would catch.
/// See #1929 / REN-D11-01.
pub fn spirv_version(spirv_bytes: &[u8]) -> Result<(u8, u8)> {
    let header = parse_module(spirv_bytes)?
        .header
        .ok_or_else(|| anyhow!("SPIR-V module has no header"))?;
    // Version word layout: 0x00MMmmpp (MM = major, mm = minor, pp = 0).
    let major = ((header.version >> 16) & 0xff) as u8;
    let minor = ((header.version >> 8) & 0xff) as u8;
    Ok((major, minor))
}

/// Compute the std140 byte size of a named uniform block from a SPIR-V module.
///
/// Returns `Ok(None)` if the module declares no `OpTypeStruct` named `name`.
/// The size is `last_member_offset + last_member_size`, rounded up to 16 (the
/// std140 base alignment of a UBO block). It is read directly from the
/// committed SPIR-V — no recompile, no `glslangValidator` — so unlike a
/// byte-for-byte `.spv` diff it is **independent of the GLSL compiler version**.
///
/// This is the guard for the #1447 / DoF-`CameraUBO` hazard: a `#[repr(C)]`
/// Rust UBO struct (e.g. `GpuCamera`) growing while the shaders that read it
/// are not recompiled leaves the `.spv` block at the old size — silent
/// per-frame corruption with no validation-layer coverage. Asserting the
/// block size against `size_of::<GpuStruct>()` catches exactly that drift.
pub fn uniform_block_size_by_name(spirv_bytes: &[u8], name: &str) -> Result<Option<u32>> {
    let module = parse_module(spirv_bytes)?;
    let Some((struct_id, struct_inst, types)) = named_struct(&module, name)? else {
        return Ok(None);
    };
    let member_count = struct_inst.operands.len();
    if member_count == 0 {
        return Ok(Some(0));
    }
    let last_member_type = struct_inst.operands[member_count - 1].unwrap_id_ref();

    // Offset decoration of the final member.
    let mut last_offset = None;
    for inst in &module.annotations {
        if inst.class.opcode != Op::MemberDecorate {
            continue;
        }
        if inst.operands[0].unwrap_id_ref() != struct_id {
            continue;
        }
        if inst.operands[1].unwrap_literal_bit32() as usize != member_count - 1 {
            continue;
        }
        if inst.operands[2].unwrap_decoration() == Decoration::Offset {
            last_offset = Some(inst.operands[3].unwrap_literal_bit32());
        }
    }
    let last_offset =
        last_offset.ok_or_else(|| anyhow!("{name}: final member has no Offset decoration"))?;

    let last_size = std140_type_size(last_member_type, &types, &module.annotations)?;
    Ok(Some((last_offset + last_size).div_ceil(16) * 16))
}

/// Member-name → std140 byte offset pairs for a named uniform block, in
/// declaration order, read from the committed SPIR-V.
///
/// The sibling of [`uniform_block_size_by_name`] for the hazard a size-only
/// pin cannot see (#4778 / REN-D3-2026-09-23-01): transposing two same-typed
/// members keeps the block size identical while silently re-routing every
/// lane after the swap. Offsets come from the same `OpMemberDecorate …
/// Offset` decorations the size check trusts and names from `OpMemberName`,
/// so a pin built on this checks the *shipped binary* — no GLSL text scan,
/// compiler-version-stable.
pub fn uniform_block_member_offsets_by_name(
    spirv_bytes: &[u8],
    name: &str,
) -> Result<Option<Vec<(String, u32)>>> {
    let module = parse_module(spirv_bytes)?;

    let Some((struct_id, struct_inst, _types)) = named_struct(&module, name)? else {
        return Ok(None);
    };
    let member_count = struct_inst.operands.len();
    if member_count == 0 {
        return Ok(Some(Vec::new()));
    }

    let mut member_names: HashMap<u32, &str> = HashMap::new();
    for inst in &module.debug_names {
        if inst.class.opcode != Op::MemberName {
            continue;
        }
        if inst.operands[0].unwrap_id_ref() != struct_id {
            continue;
        }
        member_names.insert(
            inst.operands[1].unwrap_literal_bit32(),
            inst.operands[2].unwrap_literal_string(),
        );
    }
    let mut offsets: HashMap<u32, u32> = HashMap::new();
    for inst in &module.annotations {
        if inst.class.opcode != Op::MemberDecorate {
            continue;
        }
        if inst.operands[0].unwrap_id_ref() != struct_id {
            continue;
        }
        if inst.operands[2].unwrap_decoration() == Decoration::Offset {
            offsets.insert(
                inst.operands[1].unwrap_literal_bit32(),
                inst.operands[3].unwrap_literal_bit32(),
            );
        }
    }

    let mut members = Vec::with_capacity(member_count);
    for index in 0..member_count as u32 {
        let member_name = member_names
            .get(&index)
            .copied()
            .ok_or_else(|| anyhow!("{name}: member {index} has no OpMemberName"))?;
        let offset = offsets.get(&index).copied().ok_or_else(|| {
            anyhow!("{name}: member {index} ({member_name}) has no Offset decoration")
        })?;
        members.push((member_name.to_string(), offset));
    }
    Ok(Some(members))
}

/// Count `OpBranchConditional` instructions in a SPIR-V module.
///
/// Read directly from the committed SPIR-V — no recompile, no
/// `glslangValidator` — so unlike a byte-for-byte `.spv` diff (which the
/// #1447 doc comment already notes false-positives across glslang versions
/// on complex shaders) this is independent of the compiler version. A GLSL
/// `if`/`else` compiles to exactly one `OpBranchConditional`, so removing a
/// runtime branch is visible here even when it changes no struct layout and
/// no descriptor binding — the failure mode `uniform_block_size_by_name`
/// and `reflect_bindings` can't catch. See #1917.
pub fn count_branch_conditionals(spirv_bytes: &[u8]) -> Result<usize> {
    let module = parse_module(spirv_bytes)?;
    Ok(module
        .all_inst_iter()
        .filter(|inst| inst.class.opcode == Op::BranchConditional)
        .count())
}

/// Largest `u32` literal compared as the RHS of an `OpUGreaterThan` in a
/// SPIR-V module, or `None` if the module contains no such comparison.
///
/// Read directly from the committed SPIR-V — no recompile, no
/// `glslangValidator` — the same compiler-version-independent approach as
/// [`count_branch_conditionals`]. `#define`d GLSL constants like
/// `RENDER_DEBUG_MODE_MAX` leave no `OpName` behind (macros are pure text
/// substitution before compilation), so unlike [`uniform_block_size_by_name`]
/// this can't look the constant up by name — but the compiled comparison
/// `debugMode > RENDER_DEBUG_MODE_MAX` bakes the literal in as the RHS
/// operand of exactly one `OpUGreaterThan`, which is enough to pin it. See
/// #3120: `triangle.frag.spv` shipped stale against a `RENDER_DEBUG_MODE_MAX`
/// bump (7 → 8) with no test noticing — this guard closes that gap.
pub fn max_u_greater_than_rhs_constant(spirv_bytes: &[u8]) -> Result<Option<u32>> {
    let module = parse_module(spirv_bytes)?;

    // Only trust the literal as a plain 32-bit value when the constant's own
    // type is a 32-bit `OpTypeInt` — `OpConstant`'s literal operand encoding
    // otherwise varies (e.g. `LiteralFloat`, `LiteralBit64`), and blindly
    // calling `unwrap_literal_bit32()` on those panics.
    let mut int32_types: std::collections::HashSet<u32> = std::collections::HashSet::new();
    for inst in &module.types_global_values {
        if inst.class.opcode == Op::TypeInt
            && let (Some(id), Some(width)) = (inst.result_id, inst.operands.first())
                && width.unwrap_literal_bit32() == 32 {
                    int32_types.insert(id);
                }
    }
    let mut constants: HashMap<u32, u32> = HashMap::new();
    for inst in &module.types_global_values {
        if inst.class.opcode == Op::Constant {
            let is_int32 = inst.result_type.is_some_and(|t| int32_types.contains(&t));
            if let (Some(id), Some(op), true) = (inst.result_id, inst.operands.first(), is_int32) {
                constants.insert(id, op.unwrap_literal_bit32());
            }
        }
    }

    let mut max = None;
    for inst in module.all_inst_iter() {
        if inst.class.opcode != Op::UGreaterThan {
            continue;
        }
        let Some(rhs) = inst.operands.get(1) else {
            continue;
        };
        let Some(&value) = constants.get(&rhs.unwrap_id_ref()) else {
            continue;
        };
        max = Some(max.map_or(value, |m: u32| m.max(value)));
    }
    Ok(max)
}

/// std140 size in bytes of a scalar, vector, matrix, or fixed array. Array
/// size comes from SPIR-V's explicit ArrayStride decoration; guessing the
/// stride from the element type would miss padding and silently under-report
/// a host/shader layout mismatch.
fn std140_type_size(
    type_id: u32,
    types: &HashMap<u32, Instruction>,
    annotations: &[Instruction],
) -> Result<u32> {
    let inst = types
        .get(&type_id)
        .ok_or_else(|| anyhow!("type id={type_id} not in type table"))?;
    match inst.class.opcode {
        // OpTypeFloat / OpTypeInt: [width].
        Op::TypeFloat | Op::TypeInt => Ok(inst.operands[0].unwrap_literal_bit32() / 8),
        // OpTypeVector: [component_type <id>, component_count].
        Op::TypeVector => {
            let comp = inst.operands[0].unwrap_id_ref();
            let count = inst.operands[1].unwrap_literal_bit32();
            Ok(count * std140_type_size(comp, types, annotations)?)
        }
        // OpTypeMatrix: [column_type <id>, column_count]. std140 column stride
        // is 16 for the float matrices the engine uses (mat4 → 4×16 = 64).
        Op::TypeMatrix => Ok(inst.operands[1].unwrap_literal_bit32() * 16),
        Op::TypeArray => {
            let length_id = inst.operands[1].unwrap_id_ref();
            let length = types
                .get(&length_id)
                .filter(|constant| constant.class.opcode == Op::Constant)
                .ok_or_else(|| anyhow!("array length id={length_id} is not a constant"))?
                .operands[0]
                .unwrap_literal_bit32();
            let stride = annotations
                .iter()
                .find(|decoration| {
                    decoration.class.opcode == Op::Decorate
                        && decoration.operands[0].unwrap_id_ref() == type_id
                        && decoration.operands[1].unwrap_decoration() == Decoration::ArrayStride
                })
                .ok_or_else(|| anyhow!("array id={type_id} has no ArrayStride decoration"))?
                .operands[2]
                .unwrap_literal_bit32();
            Ok(length * stride)
        }
        other => bail!("unsupported UBO member type {other:?} (id={type_id})"),
    }
}

fn resolve_descriptor_type(
    type_id: u32,
    storage_class: StorageClass,
    types: &HashMap<u32, Instruction>,
    decos: &HashMap<u32, DecoInfo>,
) -> Result<(vk::DescriptorType, u32)> {
    let inst = types
        .get(&type_id)
        .ok_or_else(|| anyhow!("type id={type_id} not found"))?;
    match inst.class.opcode {
        Op::TypeArray => {
            // OpTypeArray: [element_type_id, length_const_id]
            let elem_id = inst.operands[0].unwrap_id_ref();
            let len_const_id = inst.operands[1].unwrap_id_ref();
            let len_inst = types
                .get(&len_const_id)
                .ok_or_else(|| anyhow!("array length const id={len_const_id} not found"))?;
            // OpConstant operands: [literal_value] (result_type is on the instruction).
            let len = len_inst.operands[0].unwrap_literal_bit32();
            let (descriptor_type, _) =
                resolve_descriptor_type(elem_id, storage_class, types, decos)?;
            Ok((descriptor_type, len))
        }
        Op::TypeRuntimeArray => {
            let elem_id = inst.operands[0].unwrap_id_ref();
            let (descriptor_type, _) =
                resolve_descriptor_type(elem_id, storage_class, types, decos)?;
            // 0 = bindless / VARIABLE_DESCRIPTOR_COUNT. Layout can pick any size.
            Ok((descriptor_type, 0))
        }
        Op::TypeStruct => {
            let d = decos.get(&type_id);
            let is_block = d.is_some_and(|d| d.is_block);
            let is_buffer_block = d.is_some_and(|d| d.is_buffer_block);
            match (storage_class, is_buffer_block, is_block) {
                // Legacy SPIR-V 1.0: uniform buffers are Block+Uniform,
                // storage buffers are BufferBlock+Uniform.
                (StorageClass::Uniform, false, true) => {
                    Ok((vk::DescriptorType::UNIFORM_BUFFER, 1))
                }
                (StorageClass::Uniform, true, _) => Ok((vk::DescriptorType::STORAGE_BUFFER, 1)),
                // SPIR-V 1.3+: storage buffers use StorageBuffer storage class + Block.
                (StorageClass::StorageBuffer, _, _) => Ok((vk::DescriptorType::STORAGE_BUFFER, 1)),
                _ => bail!(
                    "unsupported struct descriptor at type id={type_id}: storage_class={storage_class:?}, block={is_block}, buffer_block={is_buffer_block}"
                ),
            }
        }
        Op::TypeSampledImage => Ok((vk::DescriptorType::COMBINED_IMAGE_SAMPLER, 1)),
        Op::TypeImage => {
            // OpTypeImage: sampled_type, dim, depth, arrayed, ms, sampled, format, [access_qualifier]
            let sampled = inst.operands[5].unwrap_literal_bit32();
            match sampled {
                1 => Ok((vk::DescriptorType::SAMPLED_IMAGE, 1)),
                2 => Ok((vk::DescriptorType::STORAGE_IMAGE, 1)),
                other => bail!(
                    "OpTypeImage id={type_id} has unsupported `sampled` value {other} (expected 1 or 2)"
                ),
            }
        }
        Op::TypeAccelerationStructureKHR => Ok((vk::DescriptorType::ACCELERATION_STRUCTURE_KHR, 1)),
        Op::TypeSampler => Ok((vk::DescriptorType::SAMPLER, 1)),
        other => bail!("unsupported descriptor type opcode {other:?} at type id={type_id}"),
    }
}

/// Cross-check every binding in `expected` (for descriptor set `set`) against
/// the SPIR-V declarations in `shaders`. Called from pipeline modules right
/// before `vkCreateDescriptorSetLayout`.
///
/// Fails if:
/// - a shader declares a binding at `(set, binding)` that is not in `expected`
///   (unless that binding is listed in `optional_shader_bindings`)
/// - an `expected` binding is not declared in any shader
/// - a shader declares a binding with a different `VkDescriptorType` than `expected`
/// - a shader declares a fixed-length array with a length different from `expected.descriptor_count`
///
/// `SPIR-V descriptor_count == 0` (runtime array / bindless) is compatible
/// with any `expected.descriptor_count`.
///
/// `optional_shader_bindings` is for shader bindings that are always declared
/// in source but only populated by the engine at runtime (e.g. the TLAS
/// binding in `triangle.frag` when ray tracing is disabled at device level).
pub fn validate_set_layout(
    set: u32,
    expected: &[vk::DescriptorSetLayoutBinding],
    shaders: &[ReflectedShader],
    layout_name: &str,
    optional_shader_bindings: &[u32],
) -> Result<()> {
    let mut declared: HashMap<u32, Vec<(ReflectedBinding, String)>> = HashMap::new();
    for shader in shaders {
        let reflected = reflect_bindings(shader.spirv).map_err(|e| {
            anyhow!(
                "{layout_name}: reflection failed for shader '{}': {e}",
                shader.name
            )
        })?;
        for b in reflected {
            if b.set != set {
                continue;
            }
            declared
                .entry(b.binding)
                .or_default()
                .push((b, shader.name.to_string()));
        }
    }

    for e in expected {
        let Some(found) = declared.get(&e.binding) else {
            bail!(
                "{layout_name}: expected binding set={set} binding={} is not declared in any shader",
                e.binding
            );
        };
        for (b, shader_name) in found {
            if b.descriptor_type != e.descriptor_type {
                bail!(
                    "{layout_name}: shader '{shader_name}' declares set={set} binding={} as {:?}, but layout specifies {:?}",
                    e.binding,
                    b.descriptor_type,
                    e.descriptor_type
                );
            }
            if b.count != 0 && b.count != e.descriptor_count {
                bail!(
                    "{layout_name}: shader '{shader_name}' declares set={set} binding={} with count {}, but layout specifies {}",
                    e.binding,
                    b.count,
                    e.descriptor_count
                );
            }
        }
    }

    for (binding, found) in &declared {
        if expected.iter().any(|e| e.binding == *binding) {
            continue;
        }
        if optional_shader_bindings.contains(binding) {
            continue;
        }
        let shader_name = &found[0].1;
        bail!(
            "{layout_name}: shader '{shader_name}' declares set={set} binding={binding} but the hand-written layout has no such entry"
        );
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    // Tiny helper: build a trivial SPIR-V module exposing exactly one descriptor.
    // Not reproduced here — real tests use the actual engine shaders via
    // crates/renderer/shaders/*.spv loaded at test time. See the validation
    // test below.
    const SSAO_SPV: &[u8] = include_bytes!("../../shaders/ssao.comp.spv");

    /// Regression: #1447. Every committed `.spv` that reads `CameraUBO` must
    /// agree on its byte size with the Rust `GpuCamera` it is uploaded from.
    /// The DoF commit (`400fa68f`) grew `GpuCamera` 304→320 B and edited the
    /// GLSL but shipped stale `.spv`; the fix (`e6df0f5b`) recompiled them.
    /// This guard catches the next such drift directly from the binary — no
    /// `glslangValidator` and no byte-diff, so it is compiler-version-stable.
    /// (A naïve "recompile and `cmp`" test false-positives across glslang
    /// versions on complex shaders; the semantic block-size check does not.)
    #[test]
    fn camera_ubo_size_matches_gpu_camera_in_every_shader() {
        use crate::vulkan::scene_buffer::GpuCamera;
        let expected = std::mem::size_of::<GpuCamera>() as u32;
        // #3564 / REN-2026-08-30-D3-02 — this used to enumerate six `.spv`
        // by hand, with a comment asking the next person to add new readers.
        // A guard whose coverage depends on remembering to extend it is the
        // convention it was built to replace, so walk every committed `.spv`
        // instead and pin each one that actually reflects a `CameraUBO`
        // block. A new camera reader is then covered the moment it is
        // compiled, with no list to update.
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("shaders");
        let mut checked: Vec<String> = Vec::new();
        for entry in std::fs::read_dir(&dir).expect("shaders dir") {
            let path = entry.expect("shaders dir entry").path();
            if path.extension().and_then(|e| e.to_str()) != Some("spv") {
                continue;
            }
            let name = path
                .file_stem()
                .and_then(|n| n.to_str())
                .expect("spv file stem")
                .to_string();
            let spv = std::fs::read(&path).expect("read .spv");
            let Some(size) = uniform_block_size_by_name(&spv, "CameraUBO")
                .unwrap_or_else(|e| panic!("{name}: reflect CameraUBO failed: {e}"))
            else {
                continue; // not a camera reader
            };
            assert_eq!(
                size, expected,
                "{name}.spv CameraUBO is {size} B but GpuCamera is {expected} B — \
                 the shader's committed .spv is stale; recompile it \
                 (glslangValidator -V {name} -o {name}.spv from crates/renderer/shaders). See #1447."
            );
            checked.push(name);
        }
        checked.sort();
        // Sanity floor on the walk itself: if the discovery ever silently
        // matched nothing (wrong directory, renamed block), the loop above
        // would pass vacuously.
        assert!(
            checked.len() >= 6,
            "only {} committed .spv reflect a CameraUBO block ({checked:?}) — expected at \
             least the six known readers; the discovery walk is broken, not the shaders",
            checked.len()
        );
    }

    /// #6742 — `LocalGridParams` (`include/local_grid_params.glsl`) is the
    /// combustion local grid's hand-mirrored std140 block, read by the froxel
    /// inject pass (binding 26) and by composite's local fire march
    /// (binding 12) from one host struct, `GpuLocalGridParams`. Its six
    /// members are all vec4-class, so a transposition or a retyped lane would
    /// keep the size and every binding shape intact: pin the block size in
    /// both shaders and each member's offset and order against `offset_of!`,
    /// as `volumetrics_params_member_offsets_match_host_struct` does for
    /// `VolumetricsParams`.
    #[test]
    fn local_grid_params_block_matches_the_host_struct_in_both_consumers() {
        use std::mem::offset_of;

        use crate::vulkan::volumetrics::GpuLocalGridParams;
        let host_size = std::mem::size_of::<GpuLocalGridParams>() as u32;
        let consumers: &[(&str, &[u8])] = &[
            (
                "volumetrics_inject.comp",
                include_bytes!("../../shaders/volumetrics_inject.comp.spv"),
            ),
            (
                "composite.frag",
                include_bytes!("../../shaders/composite.frag.spv"),
            ),
        ];
        let host: [(&str, u32); 6] = [
            ("boxes", offset_of!(GpuLocalGridParams, boxes) as u32),
            ("info", offset_of!(GpuLocalGridParams, info) as u32),
            ("sun_dir", offset_of!(GpuLocalGridParams, sun_dir) as u32),
            ("sun_radiance", offset_of!(GpuLocalGridParams, sun_radiance) as u32),
            ("phase", offset_of!(GpuLocalGridParams, phase) as u32),
            ("render_origin", offset_of!(GpuLocalGridParams, render_origin) as u32),
        ];
        for (name, spv) in consumers {
            let size = uniform_block_size_by_name(spv, "LocalGridParams")
                .unwrap_or_else(|e| panic!("{name}: reflect LocalGridParams failed: {e}"))
                .unwrap_or_else(|| panic!("{name}: declares no LocalGridParams block"));
            assert_eq!(
                size, host_size,
                "{name}.spv LocalGridParams is {size} B but GpuLocalGridParams is {host_size} B"
            );
            let members = uniform_block_member_offsets_by_name(spv, "LocalGridParams")
                .unwrap_or_else(|e| panic!("{name}: reflect LocalGridParams members failed: {e}"))
                .unwrap_or_else(|| panic!("{name}: declares no LocalGridParams block"));
            assert_eq!(
                members.len(),
                host.len(),
                "{name}: LocalGridParams grew or lost a member — update this pin, the \
                 host struct and local_grid_params.glsl together"
            );
            for ((shader_name, shader_offset), (rust_name, rust_offset)) in
                members.iter().zip(host)
            {
                assert_eq!(
                    shader_name, rust_name,
                    "{name}: member order diverged where the host writes {rust_name}"
                );
                assert_eq!(
                    *shader_offset, rust_offset,
                    "{name}: {rust_name} is read at {shader_offset} B but written at {rust_offset} B"
                );
            }
        }
    }

    /// Regression: #1493. The volumetrics UBOs grew a `render_origin`
    /// vec4 for #markarth-precision but — unlike `CameraUBO` (#1447) —
    /// had no committed-`.spv` block-size pin, only `validate_set_layout`
    /// (binding shape, not block size). That is exactly the stale-`.spv`
    /// drift mode that bit the DoF commit. Pin each volumetrics UBO's
    /// std140 block size against the Rust struct it is uploaded from, the
    /// same semantic way the camera test does (compiler-version-stable).
    #[test]
    fn volumetrics_ubo_sizes_match_host_structs_in_every_shader() {
        use crate::vulkan::volumetrics::{IntegrationParams, VolumetricsParams};
        // (shader, .spv, GLSL block name, expected host size)
        let cases: &[(&str, &[u8], &str, u32)] = &[
            (
                "volumetrics_inject.comp",
                include_bytes!("../../shaders/volumetrics_inject.comp.spv"),
                "VolumetricsParams",
                std::mem::size_of::<VolumetricsParams>() as u32,
            ),
            (
                "volumetrics_integrate.comp",
                include_bytes!("../../shaders/volumetrics_integrate.comp.spv"),
                "IntegrationParams",
                std::mem::size_of::<IntegrationParams>() as u32,
            ),
        ];
        for (name, spv, block, expected) in cases {
            let size = uniform_block_size_by_name(spv, block)
                .unwrap_or_else(|e| panic!("{name}: reflect {block} failed: {e}"))
                .unwrap_or_else(|| panic!("{name}: declares no {block} block"));
            assert_eq!(
                size, *expected,
                "{name}.spv {block} is {size} B but the host struct is {expected} B — \
                 the shader's committed .spv is stale; recompile it \
                 (glslangValidator -V {name} -o {name}.spv from crates/renderer/shaders). See #1493."
            );
        }
    }

    /// Regression: #4778 / REN-D3-2026-09-23-01. The size pin above is blind
    /// to a lane transposition inside `VolumetricsParams`: 13 of its 15
    /// members are same-typed vec4s whose `.w` slots are overloaded
    /// (`render_origin.w` = open-sky bit, `fog_reference.w` = simulation dt,
    /// `wind_gust.y` = the BYRO_BFECC switch, `wind_gust.z` = the exterior sun
    /// trace mode, `wind_gust.w` = the BYRO_SUN_DUST strength), so swapping any two compiles
    /// clean, keeps the size, and silently re-routes every lane after the
    /// swap — the exact failure mode REN-D8-01 caught in this plumbing. Pin
    /// every member's name and std140 offset in the committed `.spv` against
    /// the Rust struct's declaration order and `offset_of!`. (`GpuFogVolume`
    /// has the text-scan twin of this pin in volumetrics.rs; this one checks
    /// the shipped binary instead. `IntegrationParams` is single-member, so
    /// it has no transposition surface.)
    #[test]
    fn volumetrics_params_member_offsets_match_host_struct() {
        use std::mem::offset_of;

        use crate::vulkan::volumetrics::VolumetricsParams;
        let members = uniform_block_member_offsets_by_name(
            include_bytes!("../../shaders/volumetrics_inject.comp.spv"),
            "VolumetricsParams",
        )
        .expect("reflect VolumetricsParams")
        .expect("volumetrics_inject.comp.spv declares a VolumetricsParams block");

        let host: [(&str, u32); 15] = [
            ("inv_view_proj", offset_of!(VolumetricsParams, inv_view_proj) as u32),
            ("prev_view_proj", offset_of!(VolumetricsParams, prev_view_proj) as u32),
            ("camera_pos", offset_of!(VolumetricsParams, camera_pos) as u32),
            ("prev_camera_pos", offset_of!(VolumetricsParams, prev_camera_pos) as u32),
            ("sun_dir", offset_of!(VolumetricsParams, sun_dir) as u32),
            ("sun_color", offset_of!(VolumetricsParams, sun_color) as u32),
            ("volume_params", offset_of!(VolumetricsParams, volume_params) as u32),
            ("render_origin", offset_of!(VolumetricsParams, render_origin) as u32),
            ("medium_params", offset_of!(VolumetricsParams, medium_params) as u32),
            ("fog_tint", offset_of!(VolumetricsParams, fog_tint) as u32),
            ("temporal_params", offset_of!(VolumetricsParams, temporal_params) as u32),
            (
                "local_volume_grid",
                offset_of!(VolumetricsParams, local_volume_grid) as u32,
            ),
            ("fog_reference", offset_of!(VolumetricsParams, fog_reference) as u32),
            ("wind_params", offset_of!(VolumetricsParams, wind_params) as u32),
            ("wind_gust", offset_of!(VolumetricsParams, wind_gust) as u32),
        ];

        assert_eq!(
            members.len(),
            host.len(),
            "VolumetricsParams grew or lost a member — update both this pin \
             and the GLSL block together"
        );
        for ((shader_name, shader_offset), (rust_name, rust_offset)) in
            members.iter().zip(host)
        {
            assert_eq!(
                shader_name, rust_name,
                "member order diverged where the host writes {rust_name} at \
                 {rust_offset} B — a transposition keeps the size pin green \
                 while re-routing every lane after it (#4778)"
            );
            assert_eq!(
                *shader_offset, rust_offset,
                "{rust_name}: the shader reads this member at {shader_offset} B \
                 but the host writes it at {rust_offset} B"
            );
        }
    }

    /// Regression: #2464. `GpuDalcCube` is a `#[repr(C)]` UBO uploaded to
    /// set 1 / binding 14, mirrored by a hand-written GLSL block — the exact
    /// shape #1447 built this reflection guard for — but it was never added
    /// to the pinned list, and there was no Rust-side `size_of` pin either.
    ///
    /// The hazard is live rather than theoretical: `specular_fresnel` is
    /// documented as "reserved for future per-cell specular tint plumbing",
    /// i.e. a field expected to grow a consumer. A Rust-side append that
    /// missed the GLSL block would shift every ambient-cube axis the
    /// fragment shader reads, mis-tinting interior ambient on every Skyrim
    /// `WTHR.DALC` cell — with no validation error, because the binding
    /// shape would still match.
    ///
    /// Note `water.frag` reads the block too, not just `triangle.frag`.
    #[test]
    fn dalc_cube_ubo_size_matches_gpu_dalc_cube_in_every_shader() {
        use crate::vulkan::scene_buffer::GpuDalcCube;
        let expected = std::mem::size_of::<GpuDalcCube>() as u32;
        let shaders: &[(&str, &[u8])] = &[
            (
                "triangle.frag",
                include_bytes!("../../shaders/triangle.frag.spv"),
            ),
            (
                "triangle_early.frag",
                include_bytes!("../../shaders/triangle_early.frag.spv"),
            ),
            ("water.frag", include_bytes!("../../shaders/water.frag.spv")),
        ];
        for (name, spv) in shaders {
            let size = uniform_block_size_by_name(spv, "DalcCubeUBO")
                .unwrap_or_else(|e| panic!("{name}: reflect DalcCubeUBO failed: {e}"))
                .unwrap_or_else(|| panic!("{name}: declares no DalcCubeUBO block"));
            assert_eq!(
                size, expected,
                "{name}.spv DalcCubeUBO is {size} B but GpuDalcCube is {expected} B — \
                 the shader's committed .spv is stale; recompile it \
                 (glslangValidator -V {name} -o {name}.spv from crates/renderer/shaders). See #2464."
            );
        }
    }

    /// Regression: #2464 (sibling sweep). Auditing #2464 showed `DalcCubeUBO`
    /// was not the only unpinned uniform block — every other UBO in the tree
    /// had the same gap, while the three pinned ones (`CameraUBO`,
    /// `VolumetricsParams`, `IntegrationParams`) each got their guard only
    /// after a stale-`.spv` bug had already shipped (#1447, #1493).
    ///
    /// This closes the set: every `layout(set = …) uniform` block that has a
    /// `#[repr(C)]` host struct behind it is now size-pinned, so the next
    /// drift is caught by the suite rather than by a rendering artifact.
    /// Push constants are deliberately out of scope — they are bounded by
    /// `VkPhysicalDeviceLimits::maxPushConstantsSize` and validated at pipeline
    /// creation, so they fail loudly rather than silently.
    ///
    /// Both bloom passes name their block `Params`; they are distinct structs
    /// and are pinned separately.
    #[test]
    fn every_remaining_uniform_block_size_matches_its_host_struct() {
        use crate::vulkan::bloom::{DownsampleParams, UpsampleParams};
        use crate::vulkan::caustic::CausticParams;
        use crate::vulkan::composite::CompositeParams;
        use crate::vulkan::exposure_meter::MeterParams;
        use crate::vulkan::ssao::SsaoParams;
        use crate::vulkan::svgf::SvgfTemporalParams;
        use crate::vulkan::taa::TaaParams;

        // (shader, .spv, GLSL block name, expected host size)
        let cases: &[(&str, &[u8], &str, u32)] = &[
            (
                "composite.frag",
                include_bytes!("../../shaders/composite.frag.spv"),
                "CompositeParams",
                std::mem::size_of::<CompositeParams>() as u32,
            ),
            (
                "taa.comp",
                include_bytes!("../../shaders/taa.comp.spv"),
                "TaaParams",
                std::mem::size_of::<TaaParams>() as u32,
            ),
            (
                "caustic_splat.comp",
                include_bytes!("../../shaders/caustic_splat.comp.spv"),
                "CausticParams",
                std::mem::size_of::<CausticParams>() as u32,
            ),
            (
                "svgf_temporal.comp",
                include_bytes!("../../shaders/svgf_temporal.comp.spv"),
                "SvgfTemporalParams",
                std::mem::size_of::<SvgfTemporalParams>() as u32,
            ),
            (
                "ssao.comp",
                SSAO_SPV,
                "SSAOParams",
                std::mem::size_of::<SsaoParams>() as u32,
            ),
            (
                "bloom_downsample.comp",
                include_bytes!("../../shaders/bloom_downsample.comp.spv"),
                "Params",
                std::mem::size_of::<DownsampleParams>() as u32,
            ),
            (
                "bloom_upsample.comp",
                include_bytes!("../../shaders/bloom_upsample.comp.spv"),
                "Params",
                std::mem::size_of::<UpsampleParams>() as u32,
            ),
            // #4585 — the Stage-1 exposure meter's UBO joined the table:
            // meter_params_are_two_vec4s pins only the Rust size, so a
            // GLSL-side Params change or a stale .spv passed every test.
            (
                "exposure_meter.comp",
                include_bytes!("../../shaders/exposure_meter.comp.spv"),
                "Params",
                std::mem::size_of::<MeterParams>() as u32,
            ),
        ];
        for (name, spv, block, expected) in cases {
            let size = uniform_block_size_by_name(spv, block)
                .unwrap_or_else(|e| panic!("{name}: reflect {block} failed: {e}"))
                .unwrap_or_else(|| panic!("{name}: declares no {block} block"));
            assert_eq!(
                size, *expected,
                "{name}.spv {block} is {size} B but the host struct is {expected} B — \
                 the shader's committed .spv is stale; recompile it \
                 (glslangValidator -V {name} -o {name}.spv from crates/renderer/shaders). See #2464."
            );
        }
    }

    /// Regression: #1917 / #1926. Commit `977eb95a` rewrote `composite.frag`'s
    /// volumetric-apply block from a runtime `if (params.depth_params.z >
    /// 0.5) {...} else {...}` branch to the unconditional
    /// `combined = combined * vol.a + vol.rgb;`, but shipped the stale
    /// pre-fix `.spv` (only `triangle.frag.spv` and the volumetrics `.spv`s
    /// were recompiled that commit). Unlike #1447/#1493 this drift changes
    /// no UBO/struct size, so `uniform_block_size_by_name` can't see it —
    /// the GLSL `if`/`else` removal drops exactly one `OpBranchConditional`
    /// from the compiled module (17 → 16, confirmed via `spirv-dis` against
    /// both the pre- and post-fix binaries). #1926 then removed the
    /// aerial-perspective fog fallback branch entirely (dead since
    /// `VOLUMETRIC_OUTPUT_CONSUMED` pinned `depth_params.z` to 1.0),
    /// dropping the count further to 12 at that time (confirmed via
    /// `spirv-dis` before/after that recompile). Subsequent features
    /// (height fog, cloud layers, etc.) added their own conditionals
    /// since, bringing the pinned count to 16 pre-#2508. #2508 added the
    /// `caustic_flags.x > 0.5 ? … : 0u` gate on `waterCausticTex`, one
    /// more `OpBranchConditional`, bumping the count to 17. The
    /// depth-aware bilateral XY froxel reconstruction then added five
    /// sample-selection conditionals, bringing the count to 29. The isolated
    /// volumetric-term correctness view adds one post-integration mode branch,
    /// bringing the count to 30. The bounded underwater shaft term adds its
    /// gate plus the surface/volume depth selection, bringing the count to 33.
    /// The beyond-grid tail's boundary-radiance continuation adds its
    /// sufficient-opacity gate, bringing the count to 34. #2978 then folded
    /// the four hand-written raw-debug clauses into the generated
    /// `DBG_VIZ_REQUIRES_RAW_OUTPUT(flags)` macro — one any-of mask test plus
    /// one all-of compound test in place of four `||`-chained clauses —
    /// removing two short-circuit branches and bringing the count to 32.
    /// The authored weather sky/cloud, moon, aurora, precipitation, and
    /// lightning branches added after that baseline bring the module to 40.
    /// SKYAL then replaced the branch-free 2D procedural cloud body inside
    /// `sky_radiance` with the volumetric cloud march (`include/clouds.glsl`):
    /// its coverage/horizon and shell-miss early-outs, the view and light
    /// loops, the transmittance break, the empty-sample skip and the alpha-cap
    /// ternary bring the module to 49 (confirmed via `spirv-dis`, matching
    /// this test's own count). Hillaire's multiple-scattering octaves then
    /// added the per-sample octave loop and the one-time `sum(a^n)` loop for
    /// the diffuse-surface calibration, bringing the module to 51 (again
    /// confirmed via `spirv-dis`). The adaptive cloud march (Schneider & Vos
    /// cheap/full sampling) then added its cheap-mode, iso-surface, step-size
    /// and zero-density branches, bringing the current module to 54
    /// (confirmed via `spirv-dis`). Shared medium transport adds the
    /// cancellation-safe thin-slab branch, bringing the count to 55. The
    /// authored Show Sky interior background gate adds one (56), and the
    /// bounded-opening depth probes add seventeen more, then the interior
    /// underwater-sun guard adds one (74). Authored window-plane intersection
    /// and its bounded surface-depth gate add fourteen (88). The projected
    /// aperture screen-bound reject adds one (89, #4806). The clear-depth
    /// aperture sentinel adds one more branch (90, #4857). The night-detail
    /// gate in `sky.glsl`'s `weather_sky_details` became a two-term `&&`
    /// (Show Sky / aperture as well as exterior), adding one (91, #4908). The
    /// direct-shadow filter's `caustic_flags.y` correction gate adds one (92).
    /// SKYAL's far-to-near cloud composite replaced the four flat-plane layer
    /// gates with the upper-shell plane and added the deck's aerial-perspective
    /// and mean-depth gates: 97, measured by this test's own counter on the
    /// recompiled module. The stratiform regime (column coverage mix, overcast
    /// storm blend) and the authored-cloud-colour layer loop then bring it to 100,
    /// measured the same way. The underwater god-ray march (surface-entry
    /// early-outs, the 24-step loop, its surface break and the two noise
    /// lattice mixes) replaced the screen-space streak loop (106), and the depth-buffer sun
    /// visibility taps add seven (113), and the above-surface sun-ray taps one more
    /// (114). The local fire march's species phase then moved from per-ray lazy
    /// analytic lobes to the baked phase table (two lazy-evaluation flags and
    /// the steam gate out, the table's steam-share gate in): 159, measured by
    /// this test's own counter on the recompiled module. The M-LIGHT
    /// filtered-direct oracle's select in the raw-view return adds one (160,
    /// RLT-SHD-009), measured the same way. The tail's height term became the piecewise
    /// integral that clamps at the reference height like the grid's (VLM-HF-007), which adds
    /// three branches (164); the sky-air fade of distant geometry (`sky_clear_radiance` shares the
    /// clear-sky branches with the clouds' haze, VLM-AP-001) adds two (166),
    /// the penumbra-radius debug view adds three (169), and the far-sun
    /// correction's eligibility adds three (172). The local-fire
    /// specialization adds one branch before driver specialization (173).
    /// The cloud height profile's choice between its two type intervals
    /// (CLD-SHAPE-005) adds one (174), and the early exit for a sample the
    /// cumulus creases cut away one more (175); the sheet-cloud shape, which
    /// cumulus skips, one more (176); the empty-sample early exit and the
    /// cloud-ceiling gate on the light march four more (180), and the sunward
    /// roll-off one more (181).
    /// Pins the current
    /// count so a future stale-recompile of this file fails
    /// loudly instead of shipping silently, the same failure mode #1447
    /// fixed for `CameraUBO` size.
    #[test]
    fn composite_frag_spv_matches_recompiled_branch_count() {
        let spv = include_bytes!("../../shaders/composite.frag.spv");
        let count = count_branch_conditionals(spv).expect("reflect composite.frag.spv");
        assert_eq!(
            count, 181,
            "composite.frag.spv has {count} OpBranchConditional instructions, expected 181 — \
             the committed .spv looks stale relative to composite.frag; recompile it \
             (glslangValidator -V composite.frag -o composite.frag.spv from \
             crates/renderer/shaders). The raw correctness-debug guard is intentionally \
             included so transport/material classifications and direct/indirect term \
             isolation bypass composite post-processing. See #1917 / #2508."
        );
    }

    /// Regression: #1929 / REN-D11-01. `triangle.vert.spv` (and, discovered
    /// by the same sweep, `taa.comp.spv`) had drifted to SPIR-V 1.5 while
    /// every other committed shader is 1.0 — evidence someone recompiled
    /// with a stray `--target-env` flag instead of the documented plain
    /// `glslangValidator -V`. That breaks the "the documented command
    /// reproduces every binary" invariant even though the drift is
    /// functionally silent (I/O semantics unaffected). Pins every shipped
    /// `.spv` to (1, 0) so a future stray `--target-env` recompile fails
    /// `cargo test` instead of shipping a quietly non-uniform binary.
    #[test]
    fn every_committed_spv_is_spirv_1_0() {
        let shaders: &[(&str, &[u8])] = &[
            (
                "bloom_downsample.comp",
                include_bytes!("../../shaders/bloom_downsample.comp.spv"),
            ),
            (
                "bloom_upsample.comp",
                include_bytes!("../../shaders/bloom_upsample.comp.spv"),
            ),
            (
                "caustic_splat.comp",
                include_bytes!("../../shaders/caustic_splat.comp.spv"),
            ),
            (
                "cluster_cull.comp",
                include_bytes!("../../shaders/cluster_cull.comp.spv"),
            ),
            (
                "composite.frag",
                include_bytes!("../../shaders/composite.frag.spv"),
            ),
            (
                "composite.vert",
                include_bytes!("../../shaders/composite.vert.spv"),
            ),
            (
                "groundcover_bench.comp",
                include_bytes!("../../shaders/groundcover_bench.comp.spv"),
            ),
            (
                "groundcover_bench.frag",
                include_bytes!("../../shaders/groundcover_bench.frag.spv"),
            ),
            (
                "groundcover_bench.vert",
                include_bytes!("../../shaders/groundcover_bench.vert.spv"),
            ),
            (
                "groundcover_bench_bake.comp",
                include_bytes!("../../shaders/groundcover_bench_bake.comp.spv"),
            ),
            (
                "groundcover_blade.frag",
                include_bytes!("../../shaders/groundcover_blade.frag.spv"),
            ),
            (
                "groundcover_blade.vert",
                include_bytes!("../../shaders/groundcover_blade.vert.spv"),
            ),
            (
                "groundcover_debug.frag",
                include_bytes!("../../shaders/groundcover_debug.frag.spv"),
            ),
            (
                "groundcover_scatter.comp",
                include_bytes!("../../shaders/groundcover_scatter.comp.spv"),
            ),
            (
                "skin_palette.comp",
                include_bytes!("../../shaders/skin_palette.comp.spv"),
            ),
            (
                "skin_vertices.comp",
                include_bytes!("../../shaders/skin_vertices.comp.spv"),
            ),
            ("ssao.comp", include_bytes!("../../shaders/ssao.comp.spv")),
            (
                "svgf_atrous.comp",
                include_bytes!("../../shaders/svgf_atrous.comp.spv"),
            ),
            (
                "svgf_temporal.comp",
                include_bytes!("../../shaders/svgf_temporal.comp.spv"),
            ),
            ("taa.comp", include_bytes!("../../shaders/taa.comp.spv")),
            (
                "triangle.frag",
                include_bytes!("../../shaders/triangle.frag.spv"),
            ),
            (
                "triangle.vert",
                include_bytes!("../../shaders/triangle.vert.spv"),
            ),
            ("ui.frag", include_bytes!("../../shaders/ui.frag.spv")),
            ("ui.vert", include_bytes!("../../shaders/ui.vert.spv")),
            (
                "volumetrics_inject.comp",
                include_bytes!("../../shaders/volumetrics_inject.comp.spv"),
            ),
            (
                "volumetrics_integrate.comp",
                include_bytes!("../../shaders/volumetrics_integrate.comp.spv"),
            ),
            ("water.frag", include_bytes!("../../shaders/water.frag.spv")),
            ("water.vert", include_bytes!("../../shaders/water.vert.spv")),
        ];
        for (name, spv) in shaders {
            let (major, minor) = spirv_version(spv)
                .unwrap_or_else(|e| panic!("{name}: reflect version failed: {e}"));
            assert_eq!(
                (major, minor),
                (1, 0),
                "{name}.spv is SPIR-V {major}.{minor}, expected 1.0 — recompile with plain \
                 `glslangValidator -V {name} -o {name}.spv` (no `--target-env`) from \
                 crates/renderer/shaders. See #1929 / REN-D11-01."
            );
        }
    }

    /// Regression: #3120. `2325c1de` bumped `RENDER_DEBUG_MODE_MAX` 7 → 8 and
    /// recompiled `composite.frag` but not `triangle.frag`, so the shipped
    /// `triangle.frag.spv` still encoded the "unrecognised structured debug
    /// mode" guard against the old bound (`OpUGreaterThan %bool %debugMode
    /// %uint_7`) — every fragment in `r.debug volumetric` (mode 8) took the
    /// magenta contract-failure early-out in the shipped binary even though
    /// GLSL source said mode 8 was valid. Neither existing guard could see
    /// it: `uniform_block_size_by_name` is blind to `#define` value drift
    /// (no struct changed shape) and `shader_constants.rs`'s
    /// `1..=RENDER_DEBUG_MODE_MAX` loop reads GLSL source, not SPIR-V. This
    /// pins the compiled guard's literal directly against the Rust constant
    /// it must track.
    #[test]
    fn triangle_frag_spv_debug_mode_guard_matches_render_debug_mode_max() {
        use crate::shader_constants::RENDER_DEBUG_MODE_MAX;
        let spv = include_bytes!("../../shaders/triangle.frag.spv");
        let max = max_u_greater_than_rhs_constant(spv)
            .expect("reflect triangle.frag.spv")
            .expect("triangle.frag.spv has no OpUGreaterThan comparison");
        assert_eq!(
            max, RENDER_DEBUG_MODE_MAX,
            "triangle.frag.spv's largest OpUGreaterThan RHS constant is {max}, but \
             RENDER_DEBUG_MODE_MAX is {RENDER_DEBUG_MODE_MAX} — the shader's committed \
             .spv looks stale relative to shader_constants_data.rs; recompile it \
             (glslangValidator -V triangle.frag -o triangle.frag.spv from \
             crates/renderer/shaders). See #3120."
        );
    }

    /// #4577 — #3120's pin covered only triangle; composite.frag compiles
    /// the SAME generated constants (RENDER_DEBUG_MODE_MAX and the raw-output
    /// viz mask) through its own debug-guard, and shipped stale for two
    /// consecutive constant bumps (DBG_VIZ_AO, modes 14/15) with the magenta
    /// failure #3120 already described. Mirror the pin on composite's
    /// binary: the largest OpUGreaterThan RHS must equal
    /// RENDER_DEBUG_MODE_MAX.
    #[test]
    fn composite_frag_spv_debug_mode_guard_matches_render_debug_mode_max() {
        use crate::shader_constants::RENDER_DEBUG_MODE_MAX;
        let spv = include_bytes!("../../shaders/composite.frag.spv");
        let max = max_u_greater_than_rhs_constant(spv)
            .expect("reflect composite.frag.spv")
            .expect("composite.frag.spv has no OpUGreaterThan comparison");
        assert_eq!(
            max, RENDER_DEBUG_MODE_MAX,
            "composite.frag.spv's largest OpUGreaterThan RHS constant is {max}, but \
             RENDER_DEBUG_MODE_MAX is {RENDER_DEBUG_MODE_MAX} — the shipped composite \
             binary is stale against shader_constants_data.rs (both new debug views \
             render magenta through the out-of-range guard); recompile it \
             (glslangValidator -V composite.frag -o composite.frag.spv from \
             crates/renderer/shaders). See #4577 / #3120."
        );
    }

    #[test]
    fn reflect_ssao_bindings() {
        // ssao.comp:
        //   set=0 binding=0 uniform sampler2D depthTex
        //   set=0 binding=1, r8 uniform writeonly image2D aoOutput
        //   set=0 binding=2 uniform SSAOParams { ... }
        let bindings = reflect_bindings(SSAO_SPV).expect("reflect ssao.comp");
        let mut by_binding: HashMap<u32, ReflectedBinding> =
            bindings.iter().map(|b| (b.binding, *b)).collect();
        let depth = by_binding.remove(&0).expect("binding 0 present");
        assert_eq!(depth.set, 0);
        assert_eq!(
            depth.descriptor_type,
            vk::DescriptorType::COMBINED_IMAGE_SAMPLER
        );
        let ao = by_binding.remove(&1).expect("binding 1 present");
        assert_eq!(ao.descriptor_type, vk::DescriptorType::STORAGE_IMAGE);
        let params = by_binding.remove(&2).expect("binding 2 present");
        assert_eq!(params.descriptor_type, vk::DescriptorType::UNIFORM_BUFFER);
        assert!(by_binding.is_empty(), "unexpected extra bindings");
    }

    #[test]
    fn validate_ssao_layout_matches() {
        validate_set_layout(
            0,
            &crate::vulkan::ssao::ssao_layout_bindings(),
            &[ReflectedShader {
                name: "ssao.comp",
                spirv: crate::vulkan::ssao::SSAO_COMP_SPV,
            }],
            "ssao",
            &[],
        )
        .expect("ssao layout should match its shader");
    }

    #[test]
    fn refactored_pipeline_layouts_match_their_committed_shaders() {
        macro_rules! assert_layout {
            ($name:literal, $bindings:expr, $($shader:literal => $spirv:expr),+ $(,)?) => {
                validate_set_layout(
                    0,
                    &$bindings,
                    &[$(ReflectedShader { name: $shader, spirv: $spirv }),+],
                    $name,
                    &[],
                )
                .unwrap_or_else(|error| panic!("{0} layout drifted: {error:#}", $name));
            };
        }

        assert_layout!(
            "cluster_cull",
            crate::vulkan::compute::cluster_cull_layout_bindings(),
            "cluster_cull.comp" => crate::vulkan::compute::CLUSTER_CULL_COMP_SPV,
        );
        assert_layout!(
            "taa",
            crate::vulkan::taa::taa_layout_bindings(),
            "taa.comp" => crate::vulkan::taa::TAA_COMP_SPV,
        );
        assert_layout!(
            "svgf",
            crate::vulkan::svgf::svgf_temporal_layout_bindings(),
            "svgf_temporal.comp" => crate::vulkan::svgf::SVGF_TEMPORAL_COMP_SPV,
        );
        assert_layout!(
            "svgf_atrous",
            crate::vulkan::svgf::svgf_atrous_layout_bindings(),
            "svgf_atrous.comp" => crate::vulkan::svgf::SVGF_ATROUS_COMP_SPV,
        );
        assert_layout!(
            "exposure_meter",
            crate::vulkan::exposure_meter::exposure_meter_layout_bindings(),
            "exposure_meter.comp" => crate::vulkan::exposure_meter::EXPOSURE_METER_COMP_SPV,
        );
        assert_layout!(
            "caustic",
            crate::vulkan::caustic::caustic_layout_bindings(),
            "caustic_splat.comp" => crate::vulkan::caustic::CAUSTIC_SPLAT_COMP_SPV,
        );
        assert_layout!(
            "bloom_downsample",
            crate::vulkan::bloom::bloom_downsample_layout_bindings(),
            "bloom_downsample.comp" => crate::vulkan::bloom::BLOOM_DOWNSAMPLE_COMP_SPV,
        );
        assert_layout!(
            "bloom_upsample",
            crate::vulkan::bloom::bloom_upsample_layout_bindings(),
            "bloom_upsample.comp" => crate::vulkan::bloom::BLOOM_UPSAMPLE_COMP_SPV,
        );
        assert_layout!(
            "bloom_apply",
            crate::vulkan::bloom::bloom_apply_layout_bindings(),
            "bloom_apply.comp" => crate::vulkan::bloom::BLOOM_APPLY_COMP_SPV,
        );
        assert_layout!(
            "composite",
            crate::vulkan::composite::composite_layout_bindings(),
            "composite.vert" => crate::vulkan::composite::COMPOSITE_VERT_SPV,
            "composite.frag" => crate::vulkan::composite::COMPOSITE_FRAG_SPV,
            "far_sun_shadow.comp" => crate::vulkan::composite::FAR_SUN_COMP_SPV,
        );
        assert_layout!(
            "skin_compute",
            crate::vulkan::skin_compute::skin_vertices_layout_bindings(),
            "skin_vertices.comp" => crate::vulkan::skin_compute::SKIN_VERTICES_COMP_SPV,
        );
        assert_layout!(
            "terrain_patch",
            crate::vulkan::terrain_patch::terrain_patch_layout_bindings(),
            "terrain_patch.comp" => crate::vulkan::terrain_patch::TERRAIN_PATCH_COMP_SPV,
        );
        assert_layout!(
            "skin_palette",
            crate::vulkan::skin_compute::skin_palette_layout_bindings(),
            "skin_palette.comp" => crate::vulkan::skin_compute::SKIN_PALETTE_COMP_SPV,
        );
        assert_layout!(
            "volumetrics",
            crate::vulkan::volumetrics::init::volumetrics_inject_layout_bindings(),
            "volumetrics_inject.comp" => crate::vulkan::volumetrics::VOLUMETRICS_INJECT_COMP_SPV,
        );
        assert_layout!(
            "volumetrics_integrate",
            crate::vulkan::volumetrics::init::volumetrics_integrate_layout_bindings(),
            "volumetrics_integrate.comp" => crate::vulkan::volumetrics::VOLUMETRICS_INTEGRATE_COMP_SPV,
        );
        // #6752 — the local combustion grid's own set 1 (the sim and the phase
        // bake share it); set 0 of the sim is the inject layout checked above.
        crate::vulkan::volumetrics::validate_local_grid_layout()
            .unwrap_or_else(|error| panic!("volumetrics_local_grid layout drifted: {error:#}"));
    }

    #[test]
    fn validate_rejects_wrong_descriptor_type() {
        // Swap binding 1 from STORAGE_IMAGE to STORAGE_BUFFER — the synthetic
        // mismatch the issue calls for.
        let mismatched = [
            compute_binding(0, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
            vk::DescriptorSetLayoutBinding::default()
                .binding(1)
                .descriptor_type(vk::DescriptorType::STORAGE_BUFFER) // wrong
                .descriptor_count(1)
                .stage_flags(vk::ShaderStageFlags::COMPUTE),
            compute_binding(2, vk::DescriptorType::UNIFORM_BUFFER),
        ];
        let err = validate_set_layout(
            0,
            &mismatched,
            &[ReflectedShader {
                name: "ssao.comp",
                spirv: SSAO_SPV,
            }],
            "ssao",
            &[],
        )
        .expect_err("swapped descriptor type must fail");
        let msg = format!("{err}");
        assert!(msg.contains("ssao.comp"), "message names the shader: {msg}");
        assert!(
            msg.contains("binding=1"),
            "message names the wrong binding: {msg}"
        );
        assert!(
            msg.contains("STORAGE_IMAGE"),
            "message mentions declared type: {msg}"
        );
        assert!(
            msg.contains("STORAGE_BUFFER"),
            "message mentions expected type: {msg}"
        );
    }

    #[test]
    fn validate_rejects_missing_layout_entry() {
        // Layout drops binding 2 — shader still declares it.
        let short = [
            compute_binding(0, vk::DescriptorType::COMBINED_IMAGE_SAMPLER),
            compute_binding(1, vk::DescriptorType::STORAGE_IMAGE),
        ];
        let err = validate_set_layout(
            0,
            &short,
            &[ReflectedShader {
                name: "ssao.comp",
                spirv: SSAO_SPV,
            }],
            "ssao",
            &[],
        )
        .expect_err("dropped binding must fail");
        let msg = format!("{err}");
        assert!(
            msg.contains("binding=2"),
            "message names missing binding: {msg}"
        );
    }

    /// REN-D11-03 / #1564 (count updated by #1583, then by the FSR Phase-5
    /// masks): the main geometry pass writes 8 color attachments — HDR,
    /// normal, motion, mesh_id, raw_indirect, albedo, and the FSR reactive /
    /// transparency-and-composition masks. (The write-only ReSTIR-DI
    /// reservoir attachment that once sat at location 6 was removed under
    /// #1583; the masks are unrelated new attachments, not its return.)
    ///
    /// The count is hand-replicated across the render pass
    /// (`context/helpers.rs` `color_refs`) and the blend arrays in
    /// `pipeline.rs` / `water.rs`, all of which live inside device-requiring
    /// factories and so aren't host-readable. The compiled fragment shader is
    /// the single source of truth those sites must match; reflect its
    /// `Location`-decorated Output variables and pin them. A G-buffer
    /// add/remove that forgets to mirror the blend arrays fails here at
    /// `cargo test` instead of as a runtime VUID / OOB blend read.
    #[test]
    fn triangle_frag_declares_eight_color_outputs() {
        let spv: &[u8] = include_bytes!("../../shaders/triangle.frag.spv");
        let locs = reflect_output_locations(spv).expect("reflect triangle.frag.spv outputs");
        assert_eq!(
            locs,
            vec![0, 1, 2, 3, 4, 5, 6, 7],
            "triangle.frag.spv declares color outputs at {locs:?} but the main render pass has \
             8 color attachments at locations 0..=7 — a G-buffer attachment was added/removed \
             without mirroring the blend arrays in pipeline.rs / water.rs and color_refs in \
             context/helpers.rs (#1564 / #1583)."
        );
    }

    #[test]
    fn opaque_early_test_module_preserves_outputs_and_selects_execution_mode() {
        let late = include_bytes!("../../shaders/triangle.frag.spv").as_slice();
        let early = include_bytes!("../../shaders/triangle_early.frag.spv").as_slice();
        assert_eq!(
            reflect_output_locations(late).unwrap(),
            reflect_output_locations(early).unwrap()
        );
        fn without_early_tests(bytes: &[u8]) -> (Vec<u32>, bool) {
            let words: Vec<_> = bytes
                .as_chunks::<4>().0
                .iter()
                .map(|&b| u32::from_le_bytes(b))
                .collect();
            let mut offset = 5;
            let mut found = false;
            let mut stripped = words[..5].to_vec();
            while offset < words.len() {
                let count = (words[offset] >> 16) as usize;
                assert!(count > 0 && offset + count <= words.len());
                // OpExecutionMode=16, EarlyFragmentTests=9 (SPIR-V).
                if words[offset] & 0xffff == 16 && count >= 3 && words[offset + 2] == 9 {
                    found = true;
                } else {
                    stripped.extend_from_slice(&words[offset..offset + count]);
                }
                offset += count;
            }
            (stripped, found)
        }
        let (late_code, late_mode) = without_early_tests(late);
        let (early_code, early_mode) = without_early_tests(early);
        assert!(!late_mode, "cutouts must keep late depth writes");
        assert!(
            early_mode,
            "eligible opaque draws must reject hidden fragments early"
        );
        assert_eq!(
            late_code, early_code,
            "only execution ordering may differ, not shading or resource interfaces"
        );
        // A new discard needs a fresh review of the CPU eligibility certificate.
        // The seventh (M57 hair views) is behind INSTANCE_FLAG_ALPHA_BLEND, which
        // the certificate excludes.
        assert_eq!(
            include_str!("../../shaders/triangle.frag")
                .matches("discard;")
                .count(),
            7,
            "review DrawCommand::allows_early_fragment_tests for the new coverage path"
        );
    }

    /// Water shares the main render pass, so its fragment shader must also
    /// account for the FSR mask attachments. It writes HDR (0), the
    /// demodulated-indirect coverage slot (4) and both masks (6, 7), leaving
    /// the remaining G-buffer slots to the opaque pass — a gap in the declared
    /// locations that is intentional, and that the blend array in `water.rs`
    /// masks off.
    ///
    /// #3977 (REN-2026-09-06-D11-01) — 4 is in this list because #3821 gave
    /// attachments 4 AND 5 a live RGBA coverage blend without adding either
    /// fragment output. An enabled colour attachment the fragment interface
    /// omits receives UNDEFINED values, and with blending on both the
    /// undefined source colour and its alpha feed the blend equation. 4 now
    /// has a real output (coverage in the alpha lane); 5 went back to
    /// `masked_off`, because composite reassembles `direct + indirect *
    /// albedo` and attenuating both factors would apply water's coverage
    /// twice. The gap must stay exactly the set `water.rs` masks off —
    /// `water::attachment_doc_pin_tests` holds the two to each other.
    #[test]
    fn water_frag_declares_hdr_raw_indirect_and_both_fsr_masks() {
        let spv: &[u8] = include_bytes!("../../shaders/water.frag.spv");
        let locs = reflect_output_locations(spv).expect("reflect water.frag.spv outputs");
        assert_eq!(
            locs,
            vec![0, 4, 6, 7],
            "water.frag.spv declares color outputs at {locs:?}; water must write HDR, the \
             demodulated-indirect coverage slot and the two FSR masks, and its 8-entry blend \
             array in water.rs must enable writes on exactly those (#3977)."
        );
    }
}
