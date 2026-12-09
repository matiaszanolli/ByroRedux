//! GPU buffer abstraction backed by `gpu_allocator`.

use super::allocator::{free_allocation_recovering, SharedAllocator};
use super::texture::{with_one_time_commands, with_one_time_commands_reuse_fence};
use super::GpuUploadCtx;
use anyhow::{bail, Context, Result};
use ash::vk;
use gpu_allocator::vulkan;
use gpu_allocator::MemoryLocation;

/// #3761 (SAFE-2026-08-30-D4-01) — `GpuBuffer::write_mapped` used to bound
/// its generic parameter on `T: Copy` and claim in its SAFETY comment that
/// this "guarantees no padding" — false: `Copy` says nothing about padding,
/// only about the absence of `Drop` glue. A `Copy` `#[repr(C)]` type whose
/// fields don't tile its size has uninitialised padding bytes, and viewing
/// it as `&[u8]` (as `write_mapped` does) reads those bytes — UB by Rust's
/// uninit-byte rules, and simultaneously uploads indeterminate padding to
/// the GPU.
///
/// This pins the requirement at the type level instead: adding a new
/// `write_mapped` call site now forces an explicit, auditable `unsafe impl`
/// rather than compiling by accident on the strength of `Copy` alone.
/// (Equivalent in intent to `bytemuck::NoUninit`; kept local rather than
/// adding `bytemuck` as a new workspace dependency, mirroring
/// `crates/nif/src/stream.rs`'s own local `AnyBitPattern` trait — the two
/// traits encode different directions of the same "no uninit bytes"
/// invariant: `AnyBitPattern` is for reading arbitrary bytes INTO a `T`,
/// `NoUninit` is for treating an already-valid `T`'s bytes as exportable
/// `u8` data, which is what `write_mapped` does. `NoUninit` therefore does
/// NOT require `Default` the way `AnyBitPattern` does.)
///
/// # Safety
/// Implement only for types where every byte of a valid instance is
/// initialised — i.e. a `#[repr(C)]` (or primitive/array) type whose
/// declared fields tile its full size with no implicit padding.
// `pub`, not `pub(crate)`: `write_mapped` itself is `pub` (external
// crates may call it in principle, even though today's only caller is
// within this crate), and a `pub` method's generic bound cannot be a
// less-visible trait — see `private_bounds` below if this regresses.
pub unsafe trait NoUninit: Copy {}

/// Byte view of a `NoUninit` slice — the single place `write_mapped`,
/// `write_mapped_prefix`, and the material-table byte views (#4445:
/// `GpuMaterial::as_bytes` / `hash_material_slice`) obtain their `&[u8]`,
/// so the safety argument lives once rather than once per entry point.
///
/// #6270 — the push-constant blocks (shadow filter, à-trous, presentation,
/// water, both skinning dispatches) and the bulk geometry / morph-weight /
/// bind-inverse uploads route through here too, so the "no hand-rolled
/// `from_raw_parts`" claim holds crate-wide bar the exemption below.
///
/// #4521 — the scene_buffer dirty-gate hash views (`hash_instance_slice` /
/// `hash_previous_model_slice` / `hash_light_upload`) also route through
/// here. One documented exemption keeps this claim true:
/// `hash_indirect_slice` (`scene_buffer/descriptors.rs`) hand-rolls its
/// `from_raw_parts` because `VkDrawIndexedIndirectCommand` is ash-owned
/// and this crate's `NoUninit` impls for foreign Vulkan types stay the
/// single audited entry in the list below rather than accreting per call
/// site.
#[inline]
pub(crate) fn byte_view<T: NoUninit>(data: &[T]) -> &[u8] {
    // SAFETY: `T: NoUninit` guarantees every byte of `T` is initialised (no
    // implicit `#[repr(C)]` padding), so the byte view contains no
    // uninitialised bytes — the class of UB `T: Copy` alone does NOT rule out
    // (#3761 / SAFE-2026-08-30-D4-01). The pointer is valid and aligned (from
    // a live slice), `size_of_val` gives the exact byte length, and the
    // returned slice borrows `data` so it cannot outlive it.
    unsafe { std::slice::from_raw_parts(data.as_ptr() as *const u8, std::mem::size_of_val(data)) }
}

/// Marker: every bit pattern of the type's size is a valid value, so a vector
/// of it may be filled straight from device-read bytes (the read-back path,
/// MRS-GEO-003). Implemented by hand, like [`NoUninit`], for plain-data types
/// whose fields are all integers or floats.
///
/// # Safety
/// No byte sequence of `size_of::<Self>()` may be invalid for `Self`: no
/// `bool`, `char`, enum, reference or niche-bearing field anywhere in it.
pub(crate) unsafe trait AnyBitPattern: NoUninit {}

// SAFETY: a primitive integer has no invalid bit pattern.
unsafe impl AnyBitPattern for u32 {}

/// Append `bytes`, a whole number of `T`, to `out`.
///
/// Panics if `bytes.len()` is not a multiple of `size_of::<T>()`.
pub(crate) fn extend_from_bytes<T: AnyBitPattern>(out: &mut Vec<T>, bytes: &[u8]) {
    let element = std::mem::size_of::<T>();
    assert!(element != 0 && bytes.len().is_multiple_of(element), "a whole number of elements");
    let count = bytes.len() / element;
    out.reserve(count);
    let len = out.len();
    // SAFETY: `reserve` made room for `count` more elements past `len`, so the
    // destination is valid for `bytes.len()` writes and cannot overlap
    // `bytes` (a live slice the vector does not own); copying bytes imposes no
    // alignment requirement on the source, and `T: AnyBitPattern` makes every
    // copied element valid, so extending the length over them is sound.
    unsafe {
        std::ptr::copy_nonoverlapping(
            bytes.as_ptr(),
            out.as_mut_ptr().add(len).cast::<u8>(),
            bytes.len(),
        );
        out.set_len(len + count);
    }
}

macro_rules! impl_no_uninit {
    ($($t:ty),+ $(,)?) => {
        $(
            // SAFETY: each of these is a primitive, or a `#[repr(C)]`
            // aggregate whose fields are themselves all scalars/arrays
            // that tile the struct's declared size with no padding —
            // verified per-type at the call site this trait exists to
            // guard (#3761).
            unsafe impl NoUninit for $t {}
        )+
    };
}

impl_no_uninit!(u8, u32, f32, vk::AccelerationStructureInstanceKHR);

// A fixed-size array of a `NoUninit` element has no padding either — an
// array's layout is exactly `N` copies of the element's own layout, with no
// bytes between them (`std::mem::size_of::<[T; N]>() == N *
// size_of::<T>()` always holds in Rust). Several `write_mapped` call sites
// pass an owned array directly as `T` (e.g. `&[[GpuFogClusterEntry; 4096]]`
// via `slice::from_ref`) rather than a slice of the element type.
// SAFETY: see the reasoning above — `[T; N]`'s layout is `N` copies of
// `T`'s layout with no gaps, so if `T` has no uninit bytes, neither does
// `[T; N]`.
unsafe impl<T: NoUninit, const N: usize> NoUninit for [T; N] {}

/// MEM-2-5 / #680 — startup assertion that a freshly-allocated
/// `MemoryLocation::CpuToGpu` allocation came back with a persistent
/// host mapping. `gpu-allocator` 0.27 maps `CpuToGpu` linear
/// allocations once at `allocate()` and keeps them mapped for the
/// allocation's lifetime; that contract is documented but not asserted
/// at our buffer construction. A future allocator-config flag (or a
/// backend swap) that defers mapping would silently make every
/// downstream `.mapped_slice_mut()` panic on "Buffer not mapped"
/// the first time the renderer tries to upload — instead of failing
/// loudly at startup. Calling this helper after every CpuToGpu
/// `allocate()` is the cheap belt-and-braces guard the audit asked
/// for. `debug_assert!` so release builds pay zero cycles.
#[inline]
pub(crate) fn debug_assert_cpu_to_gpu_mapped(
    allocation: &vulkan::Allocation,
    context: &'static str,
) {
    debug_assert!(
        allocation.mapped_slice().is_some(),
        "{context}: gpu-allocator returned a CpuToGpu allocation with no \
         persistent mapping — `mapped_slice_mut()` will panic on the first \
         write. See MEM-2-5 / #680."
    );
}

/// Default upper bound on total staging-pool capacity.
///
/// Sized for a typical interior → exterior transition burst: ~20 BC7
/// textures at 4K with full mips (~22 MB each), plus a handful of 2K
/// BC7 (~5 MB), plus mesh staging headroom. 128 MB absorbs that
/// without forcing mid-burst eviction (which destroys buffers the
/// next texture in the same burst could have reused — exactly the
/// pool's purpose at its worst moment). Long sessions still cap
/// retained capacity so RSS doesn't balloon — the budget only
/// bounds *retained* size, not in-flight allocations.
///
/// Pre-#511 default was 64 MB, sized for mesh streaming only
/// (average mesh ~50 KB). Bumped after texture uploads were wired
/// into the pool (#239).
///
/// Callers with atypical working sets (large cell batches, modded
/// content) can override via `StagingPool::with_budget`.
pub const DEFAULT_STAGING_BUDGET_BYTES: vk::DeviceSize = 128 * 1024 * 1024;

/// Pool of reusable staging buffers to avoid per-upload allocate/free cycles.
///
/// On a cell load with 500 meshes + 200 textures, this eliminates ~1200
/// staging buffer creation/destruction cycles through gpu_allocator.
///
/// The pool enforces a total-capacity budget on [`release`](Self::release):
/// when a returned buffer would push the total over the budget, the pool
/// evicts its largest entries (destroying the underlying Vulkan resources)
/// until it fits. Callers doing bulk streaming can also call
/// [`trim_to`](Self::trim_to) after a loading phase to force aggressive
/// eviction down to any target size (often `0` after a cell load). See #99.
pub struct StagingPool {
    /// Available staging buffers sorted by size (ascending).
    free_list: Vec<StagingEntry>,
    /// Maximum total capacity retained across all free entries. New
    /// `release` calls that would exceed this trigger eviction of the
    /// largest entries first.
    budget_bytes: vk::DeviceSize,
    device: ash::Device,
    /// `Option` so [`destroy`](Self::destroy) can drop the `Arc` clone
    /// before `VulkanContext::Drop` reaches its `Arc::try_unwrap` — the
    /// same #927 contract `GpuBuffer` and `Texture` follow. A bare field
    /// stayed alive until the owning struct dropped, which for a pool held
    /// by value (`SceneBuffers::terrain_tile_staging_pool`, #4187) is after
    /// that unwrap, so every shutdown took the leak-guard branch.
    allocator: Option<SharedAllocator>,
}

struct StagingEntry {
    buffer: vk::Buffer,
    allocation: vulkan::Allocation,
    /// The `VkBuffer`'s create size — never a later request's size and
    /// never the allocation footprint (#4881). Carried through the
    /// [`StagingGuard`] that held the buffer, so the label is fixed for the
    /// buffer's whole life and `total_capacity` sums real bytes.
    capacity: vk::DeviceSize,
}

impl StagingPool {
    /// Create a pool with the default retained-capacity budget
    /// ([`DEFAULT_STAGING_BUDGET_BYTES`]).
    pub fn new(device: ash::Device, allocator: SharedAllocator) -> Self {
        Self::with_budget(device, allocator, DEFAULT_STAGING_BUDGET_BYTES)
    }

    /// Create a pool with an explicit retained-capacity budget.
    ///
    /// `budget_bytes = 0` disables retention entirely — every release
    /// destroys its buffer immediately, which is useful for debugging
    /// memory footprint.
    pub fn with_budget(
        device: ash::Device,
        allocator: SharedAllocator,
        budget_bytes: vk::DeviceSize,
    ) -> Self {
        Self {
            free_list: Vec::new(),
            budget_bytes,
            device,
            allocator: Some(allocator),
        }
    }

    /// Total capacity currently held in the free list: the sum of the
    /// retained entries' `VkBuffer` create sizes (#4881 — real bytes, not
    /// the sizes of the requests the buffers last served).
    pub fn total_capacity(&self) -> vk::DeviceSize {
        self.free_list.iter().map(|e| e.capacity).sum()
    }

    /// Number of entries currently held.
    pub fn len(&self) -> usize {
        self.free_list.len()
    }

    /// Configured budget.
    pub fn budget_bytes(&self) -> vk::DeviceSize {
        self.budget_bytes
    }

    /// True when there are no retained entries.
    pub fn is_empty(&self) -> bool {
        self.free_list.is_empty()
    }

    /// Acquire a mapped staging buffer with at least `size` bytes, wrapped
    /// in a [`StagingGuard`] labelled with the buffer's create size.
    /// Returns a reused buffer from the pool or creates a new one.
    ///
    /// #4881 — the guard, not the caller, carries the capacity back to
    /// [`StagingGuard::release_to`]. Releasing at the caller's request size
    /// relabelled a reused 64 MiB buffer as a 3 MiB one, so labels only
    /// ever decayed, `total_capacity` under-counted, and the budget trim
    /// never fired. #4882 — the fresh path goes through
    /// [`create_staging_buffer`], which unwinds its own create → allocate →
    /// bind window instead of leaking the `VkBuffer` on an allocator error.
    pub(crate) fn acquire(&mut self, size: vk::DeviceSize) -> Result<StagingGuard> {
        let Some(allocator) = self.allocator.clone() else {
            anyhow::bail!("StagingPool::acquire called after destroy()");
        };

        // Find the smallest free buffer that fits.
        if let Some(idx) = self.free_list.iter().position(|e| e.capacity >= size) {
            let entry = self.free_list.remove(idx);
            return Ok(StagingGuard::new(
                entry.buffer,
                entry.allocation,
                entry.capacity,
                self.device.clone(),
                allocator,
            ));
        }

        // No suitable buffer — create a new one at exactly `size`.
        let (buffer, allocation) =
            create_staging_buffer(&self.device, &allocator, size, "staging_pool")?;
        Ok(StagingGuard::new(
            buffer,
            allocation,
            size,
            self.device.clone(),
            allocator,
        ))
    }

    /// Return a staging buffer to the pool for reuse. `capacity` must be the
    /// buffer's create size; [`StagingGuard::release_to`] is the only
    /// caller and supplies it from the guard (#4881).
    ///
    /// After insertion, if the total retained capacity exceeds the
    /// configured budget, the pool evicts its largest entries until it
    /// fits — see [`trim_to`](Self::trim_to). This keeps bulk loads
    /// (cells, archives) from retaining hundreds of megabytes of host
    /// memory forever.
    fn release(
        &mut self,
        buffer: vk::Buffer,
        allocation: vulkan::Allocation,
        capacity: vk::DeviceSize,
    ) {
        // Insert sorted by capacity for best-fit search.
        let pos = self.free_list.partition_point(|e| e.capacity < capacity);
        self.free_list.insert(
            pos,
            StagingEntry {
                buffer,
                allocation,
                capacity,
            },
        );

        // Auto-trim: if this release pushed us over budget, evict
        // largest-first until we fit. This absorbs the bulk-load case
        // described in #99 without requiring callers to remember.
        if self.total_capacity() > self.budget_bytes {
            self.trim_to(self.budget_bytes);
        }
    }

    /// Evict retained staging buffers until total capacity ≤ `target`.
    ///
    /// Evicts the largest entries first — maximum bytes freed per
    /// destroyed Vulkan resource. Pass `0` to drop the pool back to
    /// empty (useful after a cell load or archive flush).
    pub fn trim_to(&mut self, target: vk::DeviceSize) {
        let capacities: Vec<vk::DeviceSize> = self.free_list.iter().map(|e| e.capacity).collect();
        let evict = select_evictions(&capacities, target);
        if evict == 0 {
            return;
        }
        // Entries only enter the free list through `release`, which requires
        // a live pool, and `destroy` empties the list before dropping the
        // allocator — so a non-empty eviction always has one.
        let Some(allocator) = self.allocator.as_ref() else {
            debug_assert!(false, "StagingPool holds entries after destroy()");
            return;
        };
        for _ in 0..evict {
            // `free_list` is sorted ascending by capacity, so the last
            // entry is always the largest — the one the policy wants
            // next. Pop + destroy, no index shifting.
            let Some(entry) = self.free_list.pop() else {
                break;
            };
            unsafe {
                // SAFETY: entry.buffer was created by this device via
                // `acquire` / `release`, not yet destroyed, and not
                // currently bound to any in-flight command buffer
                // (callers call `release` only after the upload
                // command's fence has signalled).
                self.device.destroy_buffer(entry.buffer, None);
            }
            // #4599 — poison-recovered + logged, not `expect`ed: this loop
            // runs on every teardown (`destroy` → `trim_to(0)`), where a
            // poisoned lock must not skip the remaining subsystem destroys.
            free_allocation_recovering(allocator, entry.allocation, "StagingPool::trim_to");
        }
    }

    /// Trim the pool back to its configured budget. Intended for
    /// end-of-phase cleanup points (post-cell-load, post-BSA-load)
    /// where the caller wants to force eviction without raising or
    /// lowering the steady-state budget.
    pub fn trim(&mut self) {
        self.trim_to(self.budget_bytes);
    }

    /// Destroy all pooled staging buffers and release the pool's allocator
    /// reference. Call before device destruction.
    ///
    /// #4187 — the `take()` is load-bearing: `trim_to(0)` alone frees the
    /// buffers but leaves the `Arc` clone alive in any pool its owner holds
    /// by value, so `VulkanContext::Drop`'s `Arc::try_unwrap` fails.
    pub fn destroy(&mut self) {
        self.trim_to(0);
        self.allocator.take();
    }
}

/// Compute how many entries to evict from a capacity-sorted free list
/// (ascending) so the total drops to `target` or below. Always pops
/// largest-first (from the end) because that minimizes destroyed
/// entries for a given number of freed bytes. Pure, deterministic, and
/// independent of Vulkan so it can be unit-tested without a device.
fn select_evictions(capacities_ascending: &[vk::DeviceSize], target: vk::DeviceSize) -> usize {
    let mut total: vk::DeviceSize = capacities_ascending.iter().sum();
    if total <= target {
        return 0;
    }
    let mut evict = 0usize;
    for &cap in capacities_ascending.iter().rev() {
        if total <= target {
            break;
        }
        total = total.saturating_sub(cap);
        evict += 1;
    }
    evict
}

impl Drop for StagingPool {
    fn drop(&mut self) {
        if !self.free_list.is_empty() {
            log::warn!(
                "StagingPool dropped with {} unreleased buffers — call destroy() before drop",
                self.free_list.len(),
            );
            debug_assert!(
                self.free_list.is_empty(),
                "StagingPool leaked {} staging buffers",
                self.free_list.len(),
            );
        }
    }
}

/// Create a buffer, allocate memory for it at `location`, and bind the two.
///
/// Every fallible step unwinds internally, so a failure leaks nothing:
/// an `allocate` failure destroys the just-created `VkBuffer`, and a
/// `bind_buffer_memory` failure destroys the buffer *and* frees the
/// allocation. Callers own both on success and must hand them to an owner
/// (a [`StagingGuard`] or a [`GpuBuffer`]) before the next fallible step.
///
/// Extracted for REN-LOW L-5 / #2164: this create → allocate → bind
/// prologue was open-coded at three staging sites, and the window between
/// `create_buffer` and the guard was unprotected at all of them. Doing
/// the unwinding once, here, is what closes it — a guard alone can't,
/// since it cannot exist until after the allocation succeeds. #4882 —
/// widened from staging-only to every `GpuBuffer` constructor: the host-
/// visible, readback and device-local ones had kept their own open-coded
/// prologue with bare `?` on allocate and bind, leaking a `VkBuffer` (and
/// on a bind failure an allocation) per attempt — once per frame under the
/// geometry-rebuild and instance-SSBO retry loops.
fn create_bound_buffer(
    device: &ash::Device,
    allocator: &SharedAllocator,
    info: &vk::BufferCreateInfo<'_>,
    location: MemoryLocation,
    name: &'static str,
) -> Result<(vk::Buffer, vulkan::Allocation)> {
    let buffer = unsafe {
        // SAFETY: `device` is the caller's live logical device, valid for the
        // call; `info` is a fully-populated valid VkBufferCreateInfo whose
        // borrows outlive it; the None allocation callback is always valid.
        device
            .create_buffer(info, None)
            .with_context(|| format!("Failed to create {name} buffer"))?
    };

    // From here on, every early return must destroy `buffer` by hand —
    // there is no owner for it until the allocation lands and binds.
    let destroy = || unsafe {
        // SAFETY: `buffer` was created by `device` immediately above, has
        // never been bound or referenced by a command buffer, and is
        // destroyed exactly once on each of these unwind paths.
        device.destroy_buffer(buffer, None);
    };

    let reqs = unsafe {
        // SAFETY: pure query — `buffer` was just created by this same live
        // `device` and has not been destroyed.
        device.get_buffer_memory_requirements(buffer)
    };

    let allocation = match allocator.lock().expect("allocator lock poisoned").allocate(
        &vulkan::AllocationCreateDesc {
            name,
            requirements: reqs,
            location,
            linear: true,
            allocation_scheme: vulkan::AllocationScheme::GpuAllocatorManaged,
        },
    ) {
        Ok(a) => a,
        Err(e) => {
            destroy();
            return Err(e).with_context(|| format!("Failed to allocate {name} memory"));
        }
    };

    let bind = unsafe {
        // SAFETY: `device` is live; `buffer` was created by it above and is
        // not yet bound; `allocation`'s memory + offset come from the
        // allocator's successful allocation against this buffer's own memory
        // requirements, so the binding satisfies size/alignment.
        device.bind_buffer_memory(buffer, allocation.memory(), allocation.offset())
    };
    if let Err(e) = bind {
        destroy();
        // #4599 — unwind arm: poison-recovered so a poisoned lock surfaces
        // as the bind error being returned, not as a second panic.
        free_allocation_recovering(allocator, allocation, name);
        return Err(e).with_context(|| format!("Failed to bind {name} buffer"));
    }

    Ok((buffer, allocation))
}

/// Create a fresh host-visible staging buffer and bind memory to it,
/// unwinding internally on failure (see [`create_bound_buffer`]).
pub(crate) fn create_staging_buffer(
    device: &ash::Device,
    allocator: &SharedAllocator,
    size: vk::DeviceSize,
    name: &'static str,
) -> Result<(vk::Buffer, vulkan::Allocation)> {
    let info = vk::BufferCreateInfo::default()
        .size(size)
        .usage(vk::BufferUsageFlags::TRANSFER_SRC)
        .sharing_mode(vk::SharingMode::EXCLUSIVE);
    let (buffer, allocation) =
        create_bound_buffer(device, allocator, &info, MemoryLocation::CpuToGpu, name)?;
    debug_assert_cpu_to_gpu_mapped(&allocation, name);
    Ok((buffer, allocation))
}

/// RAII guard for a staging buffer. Destroys on drop if not explicitly released.
/// Used to ensure cleanup on early return from upload paths.
pub(crate) struct StagingGuard {
    pub buffer: vk::Buffer,
    pub allocation: Option<vulkan::Allocation>,
    /// The `VkBuffer`'s create size — the only label a pool may file it
    /// under (#4881; see [`release_to`](Self::release_to)).
    capacity: vk::DeviceSize,
    device: ash::Device,
    allocator: SharedAllocator,
}

impl StagingGuard {
    fn new(
        buffer: vk::Buffer,
        allocation: vulkan::Allocation,
        capacity: vk::DeviceSize,
        device: ash::Device,
        allocator: SharedAllocator,
    ) -> Self {
        Self {
            buffer,
            allocation: Some(allocation),
            capacity,
            device,
            allocator,
        }
    }

    /// A fresh, unpooled staging buffer of exactly `size` bytes — the
    /// no-pool twin of [`StagingPool::acquire`]. Creation unwinds inside
    /// [`create_staging_buffer`] (#2164); the guard covers everything after.
    pub fn create(
        device: &ash::Device,
        allocator: &SharedAllocator,
        size: vk::DeviceSize,
        name: &'static str,
    ) -> Result<Self> {
        let (buffer, allocation) = create_staging_buffer(device, allocator, size, name)?;
        Ok(Self::new(
            buffer,
            allocation,
            size,
            device.clone(),
            allocator.clone(),
        ))
    }

    /// Consume the guard, destroying staging resources.
    pub fn destroy(mut self) {
        self.cleanup();
    }

    /// The `VkBuffer`'s create size, the most bytes a copy may read from it.
    pub fn capacity(&self) -> vk::DeviceSize {
        self.capacity
    }

    /// Host-visible bytes of the guarded allocation.
    ///
    /// Exists so upload paths can fill staging *through* the guard rather
    /// than holding the raw `Allocation` alongside it — the `?` here
    /// unwinds into `Drop`, where the pre-#2164 spelling (mapping before
    /// constructing the guard) leaked both buffer and allocation.
    pub fn mapped_slice_mut(&mut self) -> Result<&mut [u8]> {
        self.allocation
            .as_mut()
            .context("StagingGuard allocation already released")?
            .mapped_slice_mut()
            .context("Staging buffer not host-mapped")
    }

    /// Publish host writes before a staged transfer when the allocator chose
    /// non-coherent memory. Most desktop upload heaps are coherent, but the
    /// batched mesh path fills one large arena directly and must not inherit
    /// that hardware assumption.
    pub fn flush_if_needed(&self, device: &ash::Device) -> Result<()> {
        let alloc = self
            .allocation
            .as_ref()
            .context("StagingGuard allocation already released")?;
        if alloc
            .memory_properties()
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
        {
            return Ok(());
        }

        let (aligned_offset, aligned_size) = aligned_flush_range(alloc.offset(), alloc.size());
        debug_assert_flush_range_bounded(alloc, aligned_offset, aligned_size);
        unsafe {
            // SAFETY: `alloc` is live and persistently mapped; the outward-
            // aligned range follows the same GpuAllocatorManaged contract as
            // `GpuBuffer::flush_if_needed`, and the staging allocation stays
            // alive until the transfer fence signals.
            device
                .flush_mapped_memory_ranges(&[vk::MappedMemoryRange::default()
                    .memory(alloc.memory())
                    .offset(aligned_offset)
                    .size(aligned_size)])
                .context("Failed to flush staging memory")?;
        }
        Ok(())
    }

    /// Publish a bounded host-write range before a staged transfer. The
    /// range is expanded to Vulkan's non-coherent atom boundaries, matching
    /// [`GpuBuffer::flush_range`], while the caller keeps this guard alive
    /// until the transfer's frame fence retires.
    pub fn flush_range(
        &self,
        device: &ash::Device,
        offset: vk::DeviceSize,
        size: vk::DeviceSize,
    ) -> Result<()> {
        let alloc = self
            .allocation
            .as_ref()
            .context("StagingGuard allocation already released")?;
        if alloc
            .memory_properties()
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT)
            || size == 0
        {
            return Ok(());
        }

        let (aligned_offset, aligned_size) = aligned_flush_range(alloc.offset() + offset, size);
        debug_assert_flush_range_bounded(alloc, aligned_offset, aligned_size);
        unsafe {
            // SAFETY: `alloc` is live and persistently mapped; the outward-
            // aligned range follows the same GpuAllocatorManaged contract as
            // `GpuBuffer::flush_range`, and the guard stays alive until the
            // frame fence retires.
            device
                .flush_mapped_memory_ranges(&[vk::MappedMemoryRange::default()
                    .memory(alloc.memory())
                    .offset(aligned_offset)
                    .size(aligned_size)])
                .context("Failed to flush staging memory range")?;
        }
        Ok(())
    }

    /// Consume the guard and return the staging buffer + allocation to
    /// a pool for reuse instead of destroying them. Pre-#239 the pool's
    /// release arm was unreachable — every upload path called
    /// [`destroy`] at the end, so acquired buffers went straight to
    /// gpu-allocator's free list rather than the pool's. This method
    /// disarms the guard (clears `allocation`) before handing the
    /// resources off, so the subsequent `Drop` is a no-op.
    ///
    /// The pool entry is labelled with the guard's `capacity`, the
    /// `VkBuffer` create size, which satisfies both constraints this label
    /// has carried:
    /// - never the allocation footprint (#4512): gpu-allocator rounds the
    ///   allocation up above the create size, and `acquire`'s best-fit
    ///   trusts the label as the buffer's usable size, so a footprint label
    ///   handed out buffers smaller than a later request;
    /// - never the size of the request the buffer last served (#4881 /
    ///   #1921): best-fit only reuses an entry for a request ≤ its label, so
    ///   relabelling at the request made labels decay monotonically while
    ///   the real buffers stayed large, and retained memory escaped
    ///   [`DEFAULT_STAGING_BUDGET_BYTES`].
    pub fn release_to(mut self, pool: &mut StagingPool) {
        if let Some(alloc) = self.allocation.take() {
            debug_assert!(
                self.capacity <= alloc.size(),
                "staging capacity {} exceeds the allocation footprint {}",
                self.capacity,
                alloc.size()
            );
            pool.release(self.buffer, alloc, self.capacity);
        }
        // `self` drops here; `allocation` is `None` so `Drop` is a no-op.
    }

    fn cleanup(&mut self) {
        unsafe {
            // SAFETY: buffer was created by this device and has not been destroyed yet.
            self.device.destroy_buffer(self.buffer, None);
        }
        if let Some(alloc) = self.allocation.take() {
            // #4599 — `cleanup` runs from `Drop`: a poisoned lock here was a
            // double-panic → abort during unwind, and a `free` failure must
            // not panic out of `Drop` either. Recover + log.
            free_allocation_recovering(&self.allocator, alloc, "StagingGuard::cleanup");
        }
    }
}

impl Drop for StagingGuard {
    fn drop(&mut self) {
        if self.allocation.is_some() {
            self.cleanup();
        }
    }
}

/// A GPU buffer with its backing allocation.
///
/// Destruction requires the allocator, so call [`destroy`](Self::destroy)
/// explicitly before dropping. Dropping without destroy will leak.
/// Conservative upper bound for nonCoherentAtomSize across all GPUs.
/// Typical: 64 bytes (NVIDIA/AMD desktop), max observed: 256 bytes
/// (Intel iGPU, some older mobile parts). Used to align flush
/// offsets when the exact device value isn't plumbed through.
///
/// Worst-case fallback: REN-D2-NEW-03 (audit 2026-05-09, INFO).
/// Replacing this with the queried
/// `VkPhysicalDeviceLimits::nonCoherentAtomSize` would cut every
/// `aligned_flush_range` call's rounded-up size by 2–4× on the
/// typical desktop case (64 vs 256 B). Skipped pending the
/// device-limits-plumbing groundwork (`PhysicalDeviceLimits` isn't
/// stashed on `VulkanContext` today; adding it touches every flush
/// site). Visible cost is bounded — each persistent host-visible
/// mapping (UBOs, instance staging, bone palette staging) sees one
/// flush per frame at most, so the wasted bytes per frame are
/// O(num_mapped_buffers × 192) on the worst case ≈ a few KB.
///
/// The 256 here is an *upper bound* on every real device, but rounding
/// to it is only valid if the actual `nonCoherentAtomSize` never exceeds
/// it — a smaller value over-aligns (safe), a larger value would
/// under-align and silently corrupt the flushed range
/// (VUID-VkMappedMemoryRange-size-01390). `device::create_logical_device`
/// holds a `debug_assert!` against this constant so an exotic future
/// device that reports a larger atom size fails loudly at init rather
/// than under-flushing. Exported `pub(crate)` so that guard pins to this
/// exact value instead of re-hardcoding 256. #1759 / TD7-002.
pub(crate) const NON_COHERENT_ATOM_SIZE: vk::DeviceSize = 256;

/// Compute a `(offset, size)` pair that fully covers `[offset, offset+size)`
/// and satisfies `VkMappedMemoryRange` alignment requirements: offset rounded
/// down and size rounded up to `NON_COHERENT_ATOM_SIZE`.
///
/// Used instead of `VK_WHOLE_SIZE` so flushes don't extend past the
/// gpu-allocator sub-allocation into unrelated memory.
pub(crate) fn aligned_flush_range(
    offset: vk::DeviceSize,
    size: vk::DeviceSize,
) -> (vk::DeviceSize, vk::DeviceSize) {
    let aligned_offset = offset & !(NON_COHERENT_ATOM_SIZE - 1);
    let extra = offset - aligned_offset;
    let unaligned_size = extra + size;
    let aligned_size =
        (unaligned_size + NON_COHERENT_ATOM_SIZE - 1) & !(NON_COHERENT_ATOM_SIZE - 1);
    (aligned_offset, aligned_size)
}

/// #2683 (SAFE-D4-01) — best-effort guard against `aligned_flush_range`'s
/// outward rounding pushing a flush past the end of the memory object it's
/// flushing into. `Allocation` doesn't expose the parent gpu-allocator
/// block's size through any public API (verified against the vendored
/// `gpu-allocator 0.28.0` source — `memory_block_index` is private and
/// there is no accessor), so this can only check the one case gpu-allocator
/// DOES make checkable: `Allocation::is_dedicated()` — an allocation made
/// with an explicit `AllocationScheme::Dedicated{Buffer,Image}` gets its
/// OWN `VkDeviceMemory` object sized to exactly `alloc.size()`, so for that
/// case `alloc.offset() + alloc.size()` IS the true end of the memory
/// object and a widened flush past it is a real
/// VUID-VkMappedMemoryRange-size-01389 violation, not just an
/// over-generous flush into a sibling sub-allocation. This is exactly the
/// escalation path the SAFETY comments at the three call sites warn about:
/// a future refactor switching a host-visible buffer to a dedicated
/// allocation scheme.
///
/// Does NOT catch the OTHER escalation those comments warn about — a
/// `GpuAllocatorManaged` allocation whose requested size exceeds
/// gpu-allocator's shared-block threshold also gets a personal block sized
/// to fit exactly it, with the identical VUID exposure, but
/// `is_dedicated()` reports `false` for that case too (it reflects the
/// requested `AllocationScheme`, not whether gpu-allocator's internal
/// bin-packing happened to hand this allocation its own block) — nothing
/// in the public API distinguishes it from an ordinary shared-block
/// sub-allocation. That gap needs either an upstream gpu-allocator API
/// addition or validation-layer verification per the issue; not fixable
/// from this side of the crate boundary.
fn debug_assert_flush_range_bounded(
    alloc: &vulkan::Allocation,
    aligned_offset: vk::DeviceSize,
    aligned_size: vk::DeviceSize,
) {
    if alloc.is_dedicated() {
        debug_assert!(
            flush_range_within(aligned_offset, aligned_size, alloc.offset(), alloc.size()),
            "flush range [{aligned_offset}, {}) escapes the dedicated allocation's \
             [{}, {}) — VUID-VkMappedMemoryRange-size-01389 (#2683)",
            aligned_offset + aligned_size,
            alloc.offset(),
            alloc.offset() + alloc.size(),
        );
    }
}

/// Invalidate a host-mapped allocation so a CPU read after a GPU write sees
/// the GPU's bytes (#2740 / REN-D4-04). A no-op when the memory is
/// `HOST_COHERENT`; otherwise the range is widened to `NON_COHERENT_ATOM_SIZE`
/// by [`aligned_flush_range`] and bounded by the #2683 dedicated-allocation
/// check. The one home for the invalidate: [`GpuBuffer::invalidate_if_needed`]
/// and the raw-`Allocation` readbacks (screenshot, depth capture, linear
/// capture) all call it, and each caller decides how to report an error.
pub(crate) fn invalidate_allocation(
    device: &ash::Device,
    alloc: &vulkan::Allocation,
) -> std::result::Result<(), vk::Result> {
    if alloc.memory_properties().contains(vk::MemoryPropertyFlags::HOST_COHERENT) {
        return Ok(());
    }
    let (aligned_offset, aligned_size) = aligned_flush_range(alloc.offset(), alloc.size());
    debug_assert_flush_range_bounded(alloc, aligned_offset, aligned_size);
    // SAFETY: `alloc` is live for the call (the caller owns it), and
    // `aligned_flush_range` rounds the offset DOWN and the size UP to
    // `NON_COHERENT_ATOM_SIZE`, producing a superset of this allocation that
    // stays inside the parent `GpuAllocatorManaged` block. Invalidating a
    // superset is safe in a way flushing one is not: it discards
    // possibly-stale host cache lines for a neighbouring suballocation,
    // forcing a re-read from memory, rather than publishing anything.
    // `Allocation::memory` only names the memory object for the range; the
    // handle is neither freed, mapped nor bound through this call.
    unsafe {
        let range = vk::MappedMemoryRange::default()
            .memory(alloc.memory())
            .offset(aligned_offset)
            .size(aligned_size);
        device.invalidate_mapped_memory_ranges(&[range])
    }
}

/// Pure bound check `debug_assert_flush_range_bounded` relies on, split out
/// so the arithmetic is unit-testable without a live `Allocation` —
/// `gpu_allocator::vulkan::Allocation`'s fields are all private with no
/// public setters, only `Default` (all-zero), so a meaningful populated
/// instance can't be constructed outside the crate that owns it.
fn flush_range_within(
    aligned_offset: vk::DeviceSize,
    aligned_size: vk::DeviceSize,
    alloc_offset: vk::DeviceSize,
    alloc_size: vk::DeviceSize,
) -> bool {
    aligned_offset >= alloc_offset && aligned_offset + aligned_size <= alloc_offset + alloc_size
}

pub struct GpuBuffer {
    pub buffer: vk::Buffer,
    pub size: vk::DeviceSize,
    allocation: Option<vulkan::Allocation>,
    // Cached `HOST_COHERENT` flag from the allocation's memory type.
    // Fixed at bind time — querying it per flush cost ~5–15 µs/frame
    // across the ~10 per-frame mapped writes (#498).
    is_coherent: bool,
    /// Stashed at construction so `Drop` can self-free if the
    /// canonical `destroy(device, allocator)` path is missed.
    /// `ash::Device` is **not** a shared handle: it holds the device
    /// function-pointer tables inline (about 1.6 KB, most of this struct),
    /// so a table that keeps dead entries must not keep a `GpuBuffer` inline
    /// (#7718). Sibling fix to `Texture` (#656) — same release-build leak
    /// otherwise.
    device: ash::Device,
    /// `Option` so `destroy()` can release the Arc clone immediately
    /// after freeing the underlying allocation. Pre-#927 this was a
    /// bare `SharedAllocator`; the Arc stayed alive until the
    /// GpuBuffer struct itself naturally dropped, which on
    /// `VulkanContext::Drop` happens *after* `Arc::try_unwrap` has
    /// already given up — driving the "GPU allocator has N
    /// outstanding references" leak path. Once `allocation` is `None`
    /// the allocator is no longer needed (`Drop` short-circuits the
    /// self-clean), so dropping the Arc here is safe.
    allocator: Option<SharedAllocator>,
}

impl GpuBuffer {
    /// Create several device-local buffers through one packed staging arena
    /// and one submit/fence cycle.
    ///
    /// Exterior precombined NIFs routinely contain 100-200 submeshes. The
    /// scalar upload path submits once for each vertex buffer and once for
    /// each index buffer; this helper preserves distinct destination buffers
    /// for BLAS ownership while collapsing all of their copies into one GPU
    /// transaction.
    pub fn create_device_local_buffers_batched(
        ctx: GpuUploadCtx,
        uploads: &[DeviceLocalBufferUpload<'_>],
        mut staging_pool: Option<&mut StagingPool>,
        transfer_fence: &std::sync::Mutex<vk::Fence>,
    ) -> Result<Vec<Self>> {
        if uploads.is_empty() {
            return Ok(Vec::new());
        }
        let sizes = uploads
            .iter()
            .map(|upload| upload.bytes.len() as vk::DeviceSize)
            .collect::<Vec<_>>();
        let (offsets, staging_size) = packed_copy_layout(&sizes)?;

        let GpuUploadCtx {
            device,
            allocator,
            queue,
            command_pool,
        } = ctx;
        let mut staging = if let Some(pool) = staging_pool.as_deref_mut() {
            pool.acquire(staging_size)?
        } else {
            StagingGuard::create(device, allocator, staging_size, "batched_buffer_staging")?
        };
        {
            let mapped = staging.mapped_slice_mut()?;
            for (upload, &offset) in uploads.iter().zip(&offsets) {
                let start = offset as usize;
                let end = start + upload.bytes.len();
                mapped[start..end].copy_from_slice(upload.bytes);
            }
        }
        staging.flush_if_needed(device)?;

        let mut buffers = Vec::with_capacity(uploads.len());
        for (index, upload) in uploads.iter().enumerate() {
            match Self::create_device_local_uninit(
                device,
                allocator,
                sizes[index],
                upload.usage | vk::BufferUsageFlags::TRANSFER_DST,
            ) {
                Ok(buffer) => buffers.push(buffer),
                Err(error) => {
                    for mut buffer in buffers {
                        buffer.destroy(device, allocator);
                    }
                    return Err(error).context("create batched device-local destination");
                }
            }
        }

        let record_result = with_one_time_commands_reuse_fence(
            device,
            queue,
            command_pool,
            transfer_fence,
            |cmd| {
                for ((buffer, &src_offset), &size) in buffers.iter().zip(&offsets).zip(&sizes) {
                    unsafe {
                        // SAFETY: `cmd` is recording; staging and every
                        // destination are live with TRANSFER_SRC/DST usage;
                        // `packed_copy_layout` produces 4-byte-aligned,
                        // non-overlapping source ranges whose sizes match the
                        // corresponding destination buffers.
                        device.cmd_copy_buffer(
                            cmd,
                            staging.buffer,
                            buffer.buffer,
                            &[vk::BufferCopy {
                                src_offset,
                                dst_offset: 0,
                                size,
                            }],
                        );
                    }
                }
                Ok(())
            },
        );
        if let Err(error) = record_result {
            if super::texture::OneTimeCommandError::may_be_in_flight(&error) {
                // A submit/wait failure does not tell us whether the command
                // is still executing. Conservatively leak both sides instead
                // of risking a host-side destroy racing an in-flight
                // transfer. This is a fatal-style GPU failure path; retaining
                // the allocations is safer than attempting recovery with
                // ambiguous queue ownership.
                std::mem::forget(staging);
                std::mem::forget(buffers);
            } else {
                // #4891 — failed before `vkQueueSubmit` (allocate / begin /
                // end / fence setup): the GPU never saw the copies, so
                // reclaim everything. Forgetting here stranded each
                // buffer's allocator `Arc` clone and defeated
                // `Arc::try_unwrap` at shutdown for no safety gain.
                for mut buffer in buffers {
                    buffer.destroy(device, allocator);
                }
                if let Some(pool) = staging_pool {
                    staging.release_to(pool);
                } else {
                    staging.destroy();
                }
            }
            return Err(error).context("submit batched device-local uploads");
        }

        if let Some(pool) = staging_pool {
            // The guard carries the buffer's create size (#4512 / #4881).
            staging.release_to(pool);
        } else {
            staging.destroy();
        }
        Ok(buffers)
    }

    /// Create a vertex buffer in DEVICE_LOCAL memory via staging upload.
    /// When `rt_enabled` is true, adds usage flags needed for BLAS builds.
    pub fn create_vertex_buffer<T: NoUninit>(
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        data: &[T],
        rt_enabled: bool,
        staging_pool: Option<&mut StagingPool>,
    ) -> Result<Self> {
        let size = std::mem::size_of_val(data) as vk::DeviceSize;
        let mut usage = vk::BufferUsageFlags::VERTEX_BUFFER;
        if rt_enabled {
            usage |= vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        }
        Self::create_device_local_buffer(
            GpuUploadCtx {
                device,
                allocator,
                queue,
                command_pool,
            },
            size,
            usage,
            data,
            staging_pool,
        )
    }

    /// Create an index buffer in DEVICE_LOCAL memory via staging upload.
    /// When `rt_enabled` is true, adds usage flags needed for BLAS builds.
    pub fn create_index_buffer(
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        command_pool: vk::CommandPool,
        data: &[u32],
        rt_enabled: bool,
        staging_pool: Option<&mut StagingPool>,
    ) -> Result<Self> {
        let size = std::mem::size_of_val(data) as vk::DeviceSize;
        let mut usage = vk::BufferUsageFlags::INDEX_BUFFER;
        if rt_enabled {
            usage |= vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR
                | vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
        }
        Self::create_device_local_buffer(
            GpuUploadCtx {
                device,
                allocator,
                queue,
                command_pool,
            },
            size,
            usage,
            data,
            staging_pool,
        )
    }

    /// Create an exclusive buffer of `size` bytes bound to fresh memory at
    /// `location`, through the unwinding [`create_bound_buffer`] prologue
    /// (#4882). The shared body of every non-staging constructor.
    fn create_bound(
        device: &ash::Device,
        allocator: &SharedAllocator,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
        location: MemoryLocation,
        name: &'static str,
    ) -> Result<Self> {
        let info = vk::BufferCreateInfo::default()
            .size(size)
            .usage(usage)
            .sharing_mode(vk::SharingMode::EXCLUSIVE);
        let (buffer, allocation) = create_bound_buffer(device, allocator, &info, location, name)?;
        // Inert for DEVICE_LOCAL-only memory: it is never mapped, so no
        // flush path consults it.
        let is_coherent = allocation
            .memory_properties()
            .contains(vk::MemoryPropertyFlags::HOST_COHERENT);
        Ok(Self {
            buffer,
            size,
            allocation: Some(allocation),
            is_coherent,
            device: device.clone(),
            allocator: Some(allocator.clone()),
        })
    }

    /// Create a host-visible buffer for per-frame CPU writes (no staging needed).
    /// Used for SSBO/UBO data that changes every frame.
    ///
    /// **Audit guard (#423):** every call site of this function MUST be
    /// per-frame mutable (UBOs / per-frame SSBOs / instance buffers).
    /// Static-data buffers (vertex / index / global geometry SSBO)
    /// must instead use [`Self::create_device_local_buffer`] (or the
    /// `create_vertex_buffer` / `create_index_buffer` wrappers), which
    /// stage→copy to `MemoryLocation::GpuOnly` and avoid the small
    /// pinned-host-visible BAR heap (~256 MB on most NVIDIA parts).
    /// Routing static data through this function would exhaust the BAR
    /// heap on cells with thousands of unique meshes long before VRAM
    /// runs out. Verified survey 2026-04-18: every caller (ssao /
    /// taa / caustic / svgf / composite param_buffers, scene_buffer's
    /// light/camera/bone/instance/indirect, acceleration's TLAS
    /// instance staging) is per-frame mutable.
    pub fn create_host_visible(
        device: &ash::Device,
        allocator: &SharedAllocator,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self> {
        let this = Self::create_bound(
            device,
            allocator,
            size,
            usage,
            MemoryLocation::CpuToGpu,
            "host_visible_buffer",
        )?;
        // MEM-2-5 / #680 — every per-frame buffer (lights, camera, bones,
        // instances, indirect, ray-budget, TLAS instance staging) reaches
        // `mapped_slice_mut` on its hot path. Catch a regression in the
        // allocator's mapping policy at construction, not on the first
        // write.
        if let Some(allocation) = this.allocation.as_ref() {
            debug_assert_cpu_to_gpu_mapped(allocation, "create_host_visible");
        }
        Ok(this)
    }

    /// `frames` host-visible uniform buffers, each sized for one `T` — the
    /// per-frame-in-flight parameter UBO every compute/post pass keeps (#5594).
    /// Seven pass constructors restated the same create-and-push loop; a failure
    /// part-way destroys the buffers already made, so the caller's own partial
    /// teardown only ever sees the whole set or none of it.
    pub fn create_per_frame_uniforms<T>(
        device: &ash::Device,
        allocator: &SharedAllocator,
        frames: usize,
    ) -> Result<Vec<Self>> {
        let size = std::mem::size_of::<T>() as vk::DeviceSize;
        let mut buffers = Vec::with_capacity(frames);
        for _ in 0..frames {
            match Self::create_host_visible(
                device,
                allocator,
                size,
                vk::BufferUsageFlags::UNIFORM_BUFFER,
            ) {
                Ok(buffer) => buffers.push(buffer),
                Err(error) => {
                    for buffer in &mut buffers {
                        buffer.destroy(device, allocator);
                    }
                    return Err(error);
                }
            }
        }
        Ok(buffers)
    }

    /// Create a host-visible buffer for device→host **readback**.
    ///
    /// #2752 / REN-D4-05 — the readback sibling of [`Self::create_host_visible`],
    /// which pins `MemoryLocation::CpuToGpu`. The two locations are not
    /// interchangeable: `CpuToGpu` exists for staging *uploads*, and
    /// gpu-allocator resolves it toward `HOST_VISIBLE | HOST_COHERENT` —
    /// frequently device-local BAR memory on a discrete card, i.e. uncached
    /// write-combined from the CPU's point of view. `GpuToCpu` is the
    /// readback preset and additionally prefers `HOST_CACHED`, which is what
    /// a buffer the host drains every frame on the hot path actually wants.
    ///
    /// Kept as a separate constructor rather than a `location` parameter on
    /// `create_host_visible` so that function's #423 audit guard ("every call
    /// site MUST be per-frame mutable upload") keeps its meaning — a reader
    /// checking either constructor's call sites is checking one intent, not
    /// two.
    ///
    /// **`HOST_CACHED` is exactly the case where a missing invalidate becomes
    /// observable**, so every caller must run [`Self::invalidate_if_needed`]
    /// after the fence wait and before reading through
    /// [`Self::mapped_slice_mut`]. That ordering is the whole point of this
    /// pair — see #2740 (REN-D4-04) for why a fence alone does not make
    /// device writes visible to the host.
    pub fn create_host_readback(
        device: &ash::Device,
        allocator: &SharedAllocator,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self> {
        let this = Self::create_bound(
            device,
            allocator,
            size,
            usage,
            MemoryLocation::GpuToCpu,
            "host_readback_buffer",
        )?;
        // Same mapping-policy tripwire as the upload path: every reader
        // reaches `mapped_slice_mut` on its hot path, so catch a regression
        // at construction rather than on the first drain.
        if let Some(allocation) = this.allocation.as_ref() {
            debug_assert_cpu_to_gpu_mapped(allocation, "create_host_readback");
        }
        Ok(this)
    }

    /// Create a DEVICE_LOCAL buffer without initial data.
    ///
    /// Used for GPU-only buffers that are populated by device commands
    /// (e.g. acceleration structure result/scratch buffers). Not
    /// host-visible — cannot be mapped or written from CPU.
    pub fn create_device_local_uninit(
        device: &ash::Device,
        allocator: &SharedAllocator,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self> {
        Self::create_bound(
            device,
            allocator,
            size,
            usage,
            MemoryLocation::GpuOnly,
            "device_local_buffer",
        )
    }

    /// Get the mapped memory slice for direct writes (no intermediate Vec).
    /// Call `flush_if_needed()` after writing to ensure GPU visibility.
    ///
    /// #2793 (REN-D5-05) described the gap that #2752 then closed: a caller
    /// that READS GPU-written bytes back through this slice (an
    /// atomic-counter buffer the shader writes and the host later drains)
    /// needs the device→host counterpart, not `flush_if_needed()`. That
    /// counterpart now exists — [`Self::invalidate_if_needed`] — and every
    /// reader must call it after the fence wait and before reading here.
    /// The image-health buffers were the case in point: they are allocated
    /// via [`Self::create_host_readback`] (`GpuToCpu`, which prefers
    /// `HOST_CACHED`) precisely because they are drained every frame, and
    /// `HOST_CACHED` is the memory type where skipping the invalidate stops
    /// being theoretical.
    pub fn mapped_slice_mut(&mut self) -> Result<&mut [u8]> {
        let alloc = self
            .allocation
            .as_mut()
            .context("Buffer has no allocation")?;
        alloc.mapped_slice_mut().context("Buffer not mapped")
    }

    /// Flush mapped memory if not HOST_COHERENT. Call after direct writes
    /// via `mapped_slice_mut()` to ensure GPU visibility.
    pub fn flush_if_needed(&mut self, device: &ash::Device) -> Result<()> {
        let alloc = self
            .allocation
            .as_ref()
            .context("Buffer has no allocation")?;

        if !self.is_coherent {
            let (aligned_offset, aligned_size) = aligned_flush_range(alloc.offset(), alloc.size());
            debug_assert_flush_range_bounded(alloc, aligned_offset, aligned_size);
            // SAFETY: alloc.memory() is valid and mapped. `aligned_flush_range`
            // rounds the offset DOWN and the size UP to `NON_COHERENT_ATOM_SIZE`,
            // so the flushed range is a strict SUPERSET of this allocation, not a
            // subset — it is bounded only by the parent gpu-allocator memory
            // block, not by `alloc`'s own `[offset, offset+size)` slice.
            // gpu-allocator 0.28 has no `nonCoherentAtomSize` awareness at all
            // (verified against the vendored source — zero occurrences of
            // `non_coherent`/`atom_size`); it sub-allocates purely on
            // `VkMemoryRequirements.alignment`, so nothing pads sub-allocations
            // to this boundary on its behalf. What actually keeps this sound
            // today: every call site here uses `AllocationScheme::
            // GpuAllocatorManaged`, so `alloc.memory()` backs a multi-MB shared
            // block and the widened range still lands inside it — see #2683 /
            // SAFE-D4-01 and `debug_assert_flush_range_bounded`'s doc for the
            // one case (a dedicated allocation) that's actually checkable.
            unsafe {
                let range = vk::MappedMemoryRange::default()
                    .memory(alloc.memory())
                    .offset(aligned_offset)
                    .size(aligned_size);
                device
                    .flush_mapped_memory_ranges(&[range])
                    .context("Failed to flush mapped memory")?;
            }
        }
        Ok(())
    }

    /// Invalidate mapped memory if not HOST_COHERENT. Call BEFORE reading
    /// device-written bytes back through [`Self::mapped_slice_mut`].
    ///
    /// #2752 / REN-D4-05 — the device→host counterpart to
    /// [`Self::flush_if_needed`], and the prerequisite that let the
    /// image-health buffers move to `MemoryLocation::GpuToCpu`. Waiting on a
    /// fence proves the submission *completed*; it does not make the device's
    /// writes *visible to the host*, because a fence's memory-dependency
    /// access scope covers device access only (#2740 / REN-D4-04). On a
    /// `HOST_CACHED` allocation — exactly what `GpuToCpu` prefers — the host
    /// can otherwise read stale cache lines.
    ///
    /// A no-op on coherent memory, which is what the dev card resolves to, so
    /// this is insurance against a memory-type change rather than something
    /// observable here. That is also why it cannot be falsified by
    /// `cargo test`: it needs a device that hands back a non-coherent
    /// readback type, or a validation-layer run.
    pub fn invalidate_if_needed(&mut self, device: &ash::Device) -> Result<()> {
        let alloc = self
            .allocation
            .as_ref()
            .context("Buffer has no allocation")?;

        if !self.is_coherent {
            // `IMAGE_HEALTH_BUFFER_BYTES` is 8, far below a typical 64-byte
            // `nonCoherentAtomSize`, so the range widening inside
            // `invalidate_allocation` is the normal case here, not the edge case.
            invalidate_allocation(device, alloc).context("Failed to invalidate mapped memory")?;
        }
        Ok(())
    }

    /// Write data to a host-visible buffer's mapped memory.
    ///
    /// If the allocation is not HOST_COHERENT, an explicit flush is
    /// performed to make the write visible to the GPU.
    pub fn write_mapped<T: NoUninit>(&mut self, device: &ash::Device, data: &[T]) -> Result<()> {
        self.write_mapped_bytes(device, byte_view(data))
    }

    /// Write a typed slice at a byte offset, preserving all bytes outside
    /// the range. Unlike prefix writes, an out-of-bounds range is an error.
    pub fn write_mapped_at<T: NoUninit>(
        &mut self,
        device: &ash::Device,
        byte_offset: usize,
        data: &[T],
    ) -> Result<()> {
        let bytes = byte_view(data);
        let end = byte_offset.checked_add(bytes.len()).context("Mapped write range overflow")?;
        let mapped = self.allocation.as_mut().context("Buffer has no allocation")?
            .mapped_slice_mut().context("Buffer not mapped")?;
        mapped.get_mut(byte_offset..end).context("Mapped write range exceeds buffer capacity")?
            .copy_from_slice(bytes);
        self.flush_range(device, byte_offset as vk::DeviceSize, bytes.len() as vk::DeviceSize)
    }

    /// Write only the first `prefix_bytes` of `data` to the buffer, starting
    /// at offset 0. Caps at the true byte length, so an over-large request
    /// degrades to a full `write_mapped` rather than reading out of bounds.
    ///
    /// For a slice, prefer `write_mapped(device, &slice[..n])` — subslicing is
    /// clearer and needs no byte arithmetic. This exists for the case a
    /// subslice cannot express: a prefix that ends *inside* a `#[repr(C)]`
    /// struct, e.g. a header plus the populated leading elements of its
    /// trailing fixed-size array (`GpuFogVolumeUpload`, #3834).
    ///
    /// The caller owns the argument that the bytes past `prefix_bytes` are
    /// never read by the shader; this method only bounds the write. The
    /// non-coherent flush range narrows to match, as it already did for a
    /// short `write_mapped` (#301).
    pub fn write_mapped_prefix<T: NoUninit>(
        &mut self,
        device: &ash::Device,
        data: &[T],
        prefix_bytes: usize,
    ) -> Result<()> {
        let bytes = byte_view(data);
        let prefix = prefix_bytes.min(bytes.len());
        self.write_mapped_bytes(device, &bytes[..prefix])
    }

    fn write_mapped_bytes(&mut self, device: &ash::Device, bytes: &[u8]) -> Result<()> {
        let is_coherent = self.is_coherent;
        let alloc = self
            .allocation
            .as_mut()
            .context("Buffer has no allocation")?;

        let mapped = alloc.mapped_slice_mut().context("Buffer not mapped")?;
        if bytes.len() > mapped.len() {
            log::warn!(
                "write_mapped: data ({} bytes) exceeds buffer capacity ({} bytes) — truncating",
                bytes.len(),
                mapped.len()
            );
        }
        let len = bytes.len().min(mapped.len());
        mapped[..len].copy_from_slice(&bytes[..len]);

        // Flush explicitly if the memory is not HOST_COHERENT.
        if !is_coherent {
            // Flush only the range actually written (capped at `len`), not
            // the entire allocation. The instance SSBO is 1.28 MB but a
            // typical frame writes only a few KB — flushing the full range
            // wastes bandwidth on non-coherent memory (#301).
            //
            // Vulkan spec requires both offset and size to be multiples of
            // nonCoherentAtomSize (or size == VK_WHOLE_SIZE); aligned_flush_range
            // rounds outward to satisfy that.
            let (aligned_offset, aligned_size) =
                aligned_flush_range(alloc.offset(), len as vk::DeviceSize);
            debug_assert_flush_range_bounded(alloc, aligned_offset, aligned_size);

            // SAFETY: alloc.memory() returns the VkDeviceMemory backing this
            // allocation, which is valid and mapped (verified above).
            // `aligned_size` is rounded UP from `len` (the written length) to
            // `NON_COHERENT_ATOM_SIZE` with no cap — `aligned_flush_range`
            // never clamps to `alloc.size()` — so the flushed range can extend
            // past this allocation's own end, bounded only by the parent
            // gpu-allocator memory block (see #2683 / SAFE-D4-01 and
            // `debug_assert_flush_range_bounded`'s doc). Sound today because
            // every call site uses `AllocationScheme::GpuAllocatorManaged`,
            // whose shared multi-MB block absorbs the overshoot.
            unsafe {
                let range = vk::MappedMemoryRange::default()
                    .memory(alloc.memory())
                    .offset(aligned_offset)
                    .size(aligned_size);
                device
                    .flush_mapped_memory_ranges(&[range])
                    .context("Failed to flush mapped memory")?;
            }
        }

        Ok(())
    }

    /// Flush a specific range of mapped memory if not HOST_COHERENT.
    ///
    /// Use this after direct writes via [`mapped_slice_mut`] when you know
    /// how many bytes were actually written — avoids flushing the entire
    /// allocation. `offset` and `size` are relative to the start of this
    /// buffer's allocation (not absolute device memory).
    pub fn flush_range(
        &mut self,
        device: &ash::Device,
        offset: vk::DeviceSize,
        size: vk::DeviceSize,
    ) -> Result<()> {
        let alloc = self
            .allocation
            .as_ref()
            .context("Buffer has no allocation")?;

        if self.is_coherent || size == 0 {
            return Ok(());
        }

        let (aligned_offset, aligned_size) = aligned_flush_range(alloc.offset() + offset, size);
        debug_assert_flush_range_bounded(alloc, aligned_offset, aligned_size);

        // SAFETY: alloc.memory() is valid and mapped. Caller is responsible
        // for `offset + size <= alloc.size()`, but the ACTUALLY flushed range
        // is `aligned_flush_range`'s outward-rounded superset of
        // `[offset, offset+size)`, not that range itself — it can extend past
        // this allocation's own end, bounded only by the parent gpu-allocator
        // memory block (see #2683 / SAFE-D4-01 and
        // `debug_assert_flush_range_bounded`'s doc). Sound today because
        // every call site uses `AllocationScheme::GpuAllocatorManaged`, whose
        // shared multi-MB block absorbs the overshoot.
        unsafe {
            let range = vk::MappedMemoryRange::default()
                .memory(alloc.memory())
                .offset(aligned_offset)
                .size(aligned_size);
            device
                .flush_mapped_memory_ranges(&[range])
                .context("Failed to flush mapped memory")?;
        }
        Ok(())
    }

    /// Destroy the buffer and free its GPU memory.
    /// Must be called before the device is destroyed.
    pub fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        if let Some(allocation) = self.allocation.take() {
            // SAFETY: `self.buffer` was created by this device and has not yet
            // been destroyed (guarded by the `allocation.take()` above, which
            // runs once); the caller guarantees the device is idle before destroy.
            unsafe {
                device.destroy_buffer(self.buffer, None);
            }
            // #2487 / D5-02 — null the handle, matching the convention the
            // sibling helpers already follow (`destroy_depth_resources`,
            // `TextureRegistry::destroy`). The `allocation.take()` above
            // already prevents a double-free, and Drop already short-circuits;
            // what was undefended was a *read*. A caller that destroys through
            // a long-lived `&mut GpuBuffer` and later binds `.buffer` (a `pub`
            // field) got a destroyed handle with no way to tell — a class of
            // bug invisible to `cargo test` and visible only as a
            // validation-layer complaint or a GPU fault. `VK_NULL_HANDLE` at
            // least makes the misuse loud and its own destroy a documented
            // no-op.
            self.buffer = vk::Buffer::null();
            // #4599 — destroy path: poison-recovered + logged, so a poisoned
            // allocator cannot abort here and skip the teardown that follows.
            free_allocation_recovering(allocator, allocation, "GpuBuffer::destroy");
        }
        // #927 — release the stored allocator Arc clone now that the
        // GPU side is freed. Without this, the struct's Arc clone
        // outlives `destroy()` and only releases on natural Drop of
        // the owning container — which on shutdown happens *after*
        // `VulkanContext::Drop`'s `Arc::try_unwrap`, triggering the
        // outstanding-refs leak path. Drop's safety-net branch
        // (only hit when destroy() was skipped) handles the None case.
        self.allocator = None;
    }

    // ── Internal ────────────────────────────────────────────────────────

    /// Create a DEVICE_LOCAL buffer and upload data via a CpuToGpu staging buffer.
    pub fn create_device_local_buffer<T: NoUninit>(
        ctx: GpuUploadCtx,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
        data: &[T],
        mut staging_pool: Option<&mut StagingPool>,
    ) -> Result<Self> {
        let GpuUploadCtx {
            device,
            allocator,
            queue,
            command_pool,
        } = ctx;
        // 1. Acquire staging buffer — from pool (reuse) or create fresh.
        // #2164 / L-5 — the fresh path unwinds its own create/allocate/bind
        // window inside `create_staging_buffer`; the guard below covers
        // everything after.
        //
        // The RAII guard ensures cleanup on early return. It exists BEFORE
        // the host write (#2164 / L-5): the `mapped_slice_mut` failure path
        // used to run while both the buffer and the allocation were still
        // owned by bare locals.
        let mut staging = if let Some(pool) = staging_pool.as_deref_mut() {
            pool.acquire(size)?
        } else {
            StagingGuard::create(device, allocator, size, "buffer_staging")?
        };

        // `T: NoUninit` is what makes the byte view sound (#3761 / SAFE-2026-08-30-D4-01);
        // `byte_view` carries that argument, so no second hand-rolled cast lives here (#6349).
        let bytes: &[u8] = byte_view(data);

        staging.mapped_slice_mut()?[..bytes.len()].copy_from_slice(bytes);

        // 2. Create the device-local buffer (GPU_ONLY). From here on it is
        //    owned by a `GpuBuffer`, whose error arms below destroy or
        //    deliberately retain it (#4882).
        let mut dst = Self::create_bound(
            device,
            allocator,
            size,
            usage | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
            "gpu_buffer",
        )?;

        // 3. Copy staging → device-local via one-time command buffer.
        let copy_region = vk::BufferCopy {
            src_offset: 0,
            dst_offset: 0,
            size,
        };
        let copy_result = with_one_time_commands(device, queue, command_pool, |cmd| {
            // SAFETY: `cmd` is in the recording state for the duration of the
            // `with_one_time_commands` closure; `staging.buffer` and `dst` are
            // both live, distinct, and have matching TRANSFER_SRC/DST usage; the
            // copy region (offset 0, `size` bytes) was sized to both allocations
            // and no other access to either buffer races this command.
            unsafe {
                device.cmd_copy_buffer(cmd, staging.buffer, dst.buffer, &[copy_region]);
            }
            Ok(())
        });
        if let Err(error) = copy_result {
            // #4882 — the same split as `create_device_local_buffers_batched`:
            // a copy that may still be executing keeps both buffers alive
            // (leaked, never destroyed under the GPU); one that never reached
            // the queue releases both. The bare `?` used to drop the
            // destination's `VkBuffer` + allocation on every failure and
            // destroy staging under a possibly in-flight copy.
            if super::texture::OneTimeCommandError::may_be_in_flight(&error) {
                std::mem::forget(staging);
                std::mem::forget(dst);
            } else {
                dst.destroy(device, allocator);
                if let Some(pool) = staging_pool {
                    staging.release_to(pool);
                } else {
                    staging.destroy();
                }
            }
            return Err(error).context("submit device-local upload");
        }

        // 4. Release staging resources. When a pool was provided, hand
        //    the buffer back for reuse; otherwise destroy outright.
        //    Pre-#239 this always called `destroy` — which meant even
        //    callers that passed a pool never got any reuse, because
        //    each "pooled" acquire was followed by a destroy. See the
        //    #239 investigation for the full premise verification.
        if let Some(pool) = staging_pool {
            // The guard carries the buffer's create size (#4512 / #4881).
            staging.release_to(pool);
        } else {
            staging.destroy();
        }

        Ok(dst)
    }

    /// Create an empty (uninitialized) device-local buffer of `size` bytes —
    /// no staging, no copy. Paired with [`copy_bytes_range`](Self::copy_bytes_range)
    /// for callers that fill the buffer incrementally across many calls
    /// instead of one atomic upload (#3298 — resumable global geometry SSBO
    /// rebuild). Every byte is left whatever the allocator/driver handed
    /// back; the caller must not read any range before a `copy_bytes_range`
    /// call has covered it.
    pub fn create_empty_device_local_buffer(
        device: &ash::Device,
        allocator: &SharedAllocator,
        size: vk::DeviceSize,
        usage: vk::BufferUsageFlags,
    ) -> Result<Self> {
        // The allocate/bind unwind lives in `create_bound_buffer`: an
        // allocation-failure caller (the resumable rebuild's OOM fallback,
        // #3298) must not leak a Vulkan object on every retry.
        Self::create_bound(
            device,
            allocator,
            size,
            usage | vk::BufferUsageFlags::TRANSFER_DST,
            MemoryLocation::GpuOnly,
            "gpu_buffer_resumable",
        )
    }

    /// Copy one byte range of `bytes` into `self` at `dst_offset`, through a
    /// pooled staging buffer, as one submit + fence-wait. Paired with
    /// [`create_empty_device_local_buffer`](Self::create_empty_device_local_buffer)
    /// — the resumable counterpart of [`create_device_local_buffer`](Self::create_device_local_buffer)'s
    /// single-shot staging/copy, called once per chunk across several frames
    /// instead of once for the whole buffer (#3298).
    ///
    /// `dst_offset` and `bytes.len()` must both be 4-byte aligned
    /// (`vkCmdCopyBuffer` requires it) — callers chunk by whole elements
    /// (`Vertex` / `u32`), which already satisfies this.
    pub fn copy_bytes_range(
        &self,
        ctx: GpuUploadCtx,
        dst_offset: vk::DeviceSize,
        bytes: &[u8],
        staging_pool: &mut StagingPool,
    ) -> Result<()> {
        let GpuUploadCtx {
            device,
            allocator: _,
            queue,
            command_pool,
        } = ctx;
        let size = bytes.len() as vk::DeviceSize;

        let mut staging = staging_pool.acquire(size)?;
        staging.mapped_slice_mut()?[..bytes.len()].copy_from_slice(bytes);

        let copy_region = vk::BufferCopy {
            src_offset: 0,
            dst_offset,
            size,
        };
        let copy_result = with_one_time_commands(device, queue, command_pool, |cmd| {
            // SAFETY: `cmd` is in the recording state for the duration of the
            // `with_one_time_commands` closure; `staging.buffer` and
            // `self.buffer` are both live, distinct, and have matching
            // TRANSFER_SRC/DST usage; the copy region was sized to the
            // caller-supplied `bytes` and is within `self`'s bounds (the
            // caller tracks a monotonic per-buffer write cursor); no other
            // access to either buffer races this command.
            unsafe {
                device.cmd_copy_buffer(cmd, staging.buffer, self.buffer, &[copy_region]);
            }
            Ok(())
        });
        if let Err(error) = copy_result {
            // #4882 sibling — never destroy staging under a copy that may
            // still be executing; a copy that never reached the queue hands
            // the buffer back to the pool.
            if super::texture::OneTimeCommandError::may_be_in_flight(&error) {
                std::mem::forget(staging);
            } else {
                staging.release_to(staging_pool);
            }
            return Err(error).context("submit staged range copy");
        }

        staging.release_to(staging_pool);

        Ok(())
    }

    /// Copy `regions` from `src` into `self`, device to device, as one submit
    /// and one fence wait. No host memory is touched: this is how the global geometry
    /// buffers grow and compact without a host copy of what they already hold
    /// (MRS-GEO-002). Several regions share the one command, so a compaction's
    /// many small survivor runs cost one wait per chunk, not one per run.
    ///
    /// `src` must carry `TRANSFER_SRC` and `self` `TRANSFER_DST`; every offset
    /// and size must be 4-byte aligned and inside both buffers, and the
    /// regions must not overlap one another in `self`. `src` is only read, so
    /// draws that still use it are unaffected.
    pub fn copy_ranges_from(
        &self,
        ctx: GpuUploadCtx,
        src: &GpuBuffer,
        regions: &[vk::BufferCopy],
    ) -> Result<()> {
        let GpuUploadCtx {
            device,
            allocator: _,
            queue,
            command_pool,
        } = ctx;
        for region in regions {
            anyhow::ensure!(
                region.src_offset + region.size <= src.size
                    && region.dst_offset + region.size <= self.size,
                "device copy of {} bytes ({} -> {}) leaves a {} / {} byte buffer",
                region.size,
                region.src_offset,
                region.dst_offset,
                src.size,
                self.size,
            );
        }
        if regions.is_empty() {
            return Ok(());
        }
        with_one_time_commands(device, queue, command_pool, |cmd| {
            // SAFETY: `cmd` is in the recording state for the duration of the
            // `with_one_time_commands` closure; `src.buffer` and `self.buffer`
            // are live, distinct buffers (the caller never copies a buffer
            // onto itself) with TRANSFER_SRC / TRANSFER_DST usage; every region
            // was bounds-checked against both sizes above; `src` is only read
            // and nothing else writes `self` until the fence wait returns.
            unsafe {
                device.cmd_copy_buffer(cmd, src.buffer, self.buffer, regions);
            }
            Ok(())
        })
        .context("submit device-to-device range copy")
    }

    /// Read `out.len()` bytes of `self`, starting at `src_offset`, into host
    /// memory, through `readback` (a [`Self::create_host_readback`] buffer at
    /// least `out.len()` bytes long, which the caller reuses across chunks).
    /// One submit + fence-wait, then the invalidate the host read needs
    /// (#2740). This is the only path that reads a global geometry buffer
    /// back, and it runs only for a rebuild that cannot hold two generations
    /// (MRS-GEO-003).
    ///
    /// `self` must carry `TRANSFER_SRC` and `readback` `TRANSFER_DST`; the
    /// offset and length must be 4-byte aligned.
    pub fn read_range_to_host(
        &self,
        ctx: GpuUploadCtx,
        src_offset: vk::DeviceSize,
        out: &mut [u8],
        readback: &mut GpuBuffer,
    ) -> Result<()> {
        let GpuUploadCtx {
            device,
            allocator: _,
            queue,
            command_pool,
        } = ctx;
        let size = out.len() as vk::DeviceSize;
        anyhow::ensure!(
            src_offset + size <= self.size && size <= readback.size,
            "read-back of {size} bytes at {src_offset} leaves a {} byte source or a {} byte \
             readback buffer",
            self.size,
            readback.size,
        );
        let copy_region = vk::BufferCopy {
            src_offset,
            dst_offset: 0,
            size,
        };
        with_one_time_commands(device, queue, command_pool, |cmd| {
            // SAFETY: `cmd` is in the recording state for the duration of the
            // `with_one_time_commands` closure; `self.buffer` and
            // `readback.buffer` are live, distinct buffers with TRANSFER_SRC /
            // TRANSFER_DST usage; the region was bounds-checked against both
            // sizes above; nothing writes either buffer concurrently (the
            // source is immutable once built, the readback is the caller's).
            unsafe {
                device.cmd_copy_buffer(cmd, self.buffer, readback.buffer, &[copy_region]);
            }
            Ok(())
        })
        .context("submit device-to-host range copy")?;
        readback.invalidate_if_needed(device)?;
        out.copy_from_slice(&readback.mapped_slice_mut()?[..out.len()]);
        Ok(())
    }
}

/// One destination buffer in a packed upload transaction.
pub struct DeviceLocalBufferUpload<'a> {
    pub bytes: &'a [u8],
    pub usage: vk::BufferUsageFlags,
}

/// Four-byte-align packed copy regions and return `(offsets, total_size)`.
/// `vkCmdCopyBuffer` requires source/destination offsets and sizes to be
/// multiples of four; mesh vertex/index payloads naturally satisfy the size
/// half of that contract.
fn packed_copy_layout(sizes: &[vk::DeviceSize]) -> Result<(Vec<vk::DeviceSize>, vk::DeviceSize)> {
    let mut offsets = Vec::with_capacity(sizes.len());
    let mut cursor = 0u64;
    for &size in sizes {
        if size == 0 || size % 4 != 0 {
            bail!("batched buffer upload size must be non-zero and 4-byte aligned (got {size})");
        }
        cursor = cursor
            .checked_add(3)
            .context("batched buffer upload offset overflow")?
            & !3;
        offsets.push(cursor);
        cursor = cursor
            .checked_add(size)
            .context("batched buffer upload size overflow")?;
    }
    Ok((offsets, cursor))
}

impl Drop for GpuBuffer {
    /// Safety net mirroring `Texture::Drop` (#656). When the canonical
    /// path called `destroy(device, allocator)`, `allocation` is None
    /// and Drop is a no-op. When something escapes the canonical
    /// destroy chain (panic, ad-hoc construction, future code path)
    /// Drop self-cleans using the stashed handles. Pre-fix release
    /// builds dropped the `Allocation` on the floor and leaked the
    /// VkBuffer plus the gpu_allocator slab.
    fn drop(&mut self) {
        if self.allocation.is_none() {
            return;
        }
        log::warn!(
            "GpuBuffer dropped without destroy() — running cleanup from Drop (#656 safety net)",
        );
        // Skip the assert during unwind so a panic mid-construction (e.g.
        // allocator lock poisoned partway through a multi-buffer init) doesn't
        // compound into N nested debug_assert panics that clobber the original
        // panic's stack. See #1128 / REN-D4-NEW-01.
        if !std::thread::panicking() {
            debug_assert!(false, "GpuBuffer leaked into Drop: call destroy() first");
        }
        // SAFETY: `self.buffer` was created by this device and has not been
        // destroyed (this Drop arm only runs when `allocation` is still
        // `Some`, i.e. `destroy()` was never called); reached only on the
        // leak-safety-net path, where the device is still alive.
        unsafe {
            self.device.destroy_buffer(self.buffer, None);
        }
        // #2487 / D5-02 — same nulling as `destroy()`. Redundant on the Drop
        // path (nothing can read the field afterwards), kept so the two
        // teardown arms stay literally identical and neither can drift into
        // being the one that leaves a live-looking handle behind.
        self.buffer = vk::Buffer::null();
        if let Some(alloc) = self.allocation.take() {
            // Invariant: if `allocation` was `Some`, `allocator` is
            // also `Some` — `destroy()` clears them together. Hitting
            // None here would mean the buffer escaped destroy() AND
            // had its allocator cleared independently, which is not
            // a path the rest of the code takes.
            let Some(allocator) = self.allocator.as_ref() else {
                log::error!(
                    "GpuBuffer::Drop has live allocation but no allocator — \
                     slab leaks (was destroy() partially invoked?)",
                );
                return;
            };
            // Drop must not panic. #4599 — a poisoned lock is recovered
            // (`into_inner`) rather than leaked: poison only means another
            // thread panicked mid-allocation, the allocator itself is still
            // structurally valid, and this Drop arm is exactly where the old
            // deliberate leak would strand the slab for the process lifetime.
            free_allocation_recovering(allocator, alloc, "GpuBuffer::Drop");
        }
    }
}

#[cfg(test)]
mod staging_guard_coverage_tests {
    //! REN-LOW L-5 / #2164 — every staging upload path must funnel its
    //! buffer through [`create_staging_buffer`] (which unwinds the
    //! pre-guard create/allocate/bind window) and then a
    //! [`StagingGuard`] (which covers every `?` after it).
    //!
    //! Static source checks: the real failure needs an allocator OOM or a
    //! `vkBindBufferMemory` failure against a live device, neither of
    //! which is reachable from `cargo test`. Pinning the *shape* is what
    //! stops the pattern being open-coded back in — the leak existed for
    //! as long as it did precisely because nothing flagged the shape.

    const UPLOAD_SRC: &str = include_str!("scene_buffer/upload.rs");
    const TEXTURE_SRC: &str = include_str!("texture.rs");

    /// The two consumer sites. `buffer.rs` itself is excluded: it *hosts*
    /// `create_staging_buffer` and `StagingPool`, the two legitimate
    /// creators of a `TRANSFER_SRC` buffer in this crate.
    fn consumer_sites() -> [(&'static str, &'static str); 2] {
        [
            ("scene_buffer/upload.rs", UPLOAD_SRC),
            ("texture.rs", TEXTURE_SRC),
        ]
    }

    /// No consumer may open-code the staging prologue. A direct
    /// `device.create_buffer` in one of these upload consumers is the exact
    /// shape that leaks: the `VkBuffer` exists, but nothing owns it until the
    /// allocation lands several fallible steps later.
    #[test]
    fn no_consumer_open_codes_the_staging_prologue() {
        for (name, src) in consumer_sites() {
            assert!(
                !src.contains("device.create_buffer("),
                "{name}: a staging buffer is created outside `create_staging_buffer` — \
                 the create→allocate→bind window leaks the VkBuffer on any failure \
                 (REN-LOW L-5 / #2164). Route it through `create_staging_buffer`."
            );
        }
    }

    /// `upload_terrain_tiles` — the site the audit named — must record its
    /// copy into the caller's frame command buffer. It must not reintroduce
    /// a transient staging allocation or a blocking one-time submit (#3664).
    #[test]
    fn upload_terrain_tiles_records_nonblocking_frame_copy() {
        let fn_start = UPLOAD_SRC
            .find("pub fn upload_terrain_tiles")
            .expect("upload_terrain_tiles not found");
        let body = &UPLOAD_SRC[fn_start..];
        let fn_end = body
            .find("\n    /// Get the light buffers")
            .unwrap_or(body.len());
        let body = &body[..fn_end];

        assert!(
            body.contains("cmd_copy_buffer"),
            "upload_terrain_tiles must record a staging-to-device copy"
        );
        assert!(
            body.contains("cmd_pipeline_barrier"),
            "upload_terrain_tiles must make the transfer visible to fragment reads"
        );
        assert!(
            !body.contains("with_one_time_commands")
                && !body.contains("create_staging_buffer"),
            "terrain tile uploads must not allocate transient staging resources or \
             submit a blocking one-time command buffer (#3664)"
        );
        assert!(
            body.contains("terrain_tile_staging_pool") && body.contains("release_to"),
            "terrain tile uploads must retain pool-backed staging until the frame \
             slot's fence retires (#3664)"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, Mutex};

    /// MRS-GEO-003 — device bytes come back as the same vertices and indices
    /// the host wrote, in chunks of any size, appended in order.
    #[test]
    fn read_back_bytes_decode_to_the_elements_that_were_uploaded() {
        let vertices: Vec<crate::vertex::Vertex> = (0..7)
            .map(|n| {
                let mut v = crate::vertex::Vertex::new_rgba(
                    [n as f32, 1.0, 2.0],
                    [0.5; 4],
                    [0.0, 1.0, 0.0],
                    [0.25, 0.75],
                );
                v.bone_indices = [n, 2, 3, 4];
                v.splat_weights_1 = [n as u8, 1, 2, 3];
                v
            })
            .collect();
        let bytes = byte_view(&vertices);
        let size = std::mem::size_of::<crate::vertex::Vertex>();
        for chunk_elems in [1usize, 2, 3, 7] {
            let mut out: Vec<crate::vertex::Vertex> = Vec::new();
            for piece in bytes.chunks(chunk_elems * size) {
                extend_from_bytes(&mut out, piece);
            }
            assert_eq!(byte_view(&out), bytes, "chunk of {chunk_elems} elements");
        }
        let indices: Vec<u32> = vec![0, 5, 4_000_000_000, 7];
        let mut out: Vec<u32> = vec![9];
        extend_from_bytes(&mut out, byte_view(&indices));
        assert_eq!(out, [9, 0, 5, 4_000_000_000, 7], "appended behind what was there");
    }

    /// A byte run that is not a whole number of elements is a caller bug, not
    /// a partial element to guess at.
    #[test]
    #[should_panic(expected = "a whole number of elements")]
    fn a_partial_element_is_refused() {
        extend_from_bytes::<u32>(&mut Vec::new(), &[1, 2, 3]);
    }

    /// #4187 — `StagingPool` must hold its allocator as an `Option` and
    /// `destroy()` must `take()` it. The pool can't be built without a live
    /// device, so this pins the shape: a bare field made the "outstanding
    /// references" shutdown log permanent for every pool held by value
    /// (`SceneBuffers::terrain_tile_staging_pool`), masking any real leak.
    #[test]
    fn staging_pool_destroy_releases_its_allocator_arc() {
        const SRC: &str = include_str!("buffer.rs");
        let struct_start = SRC
            .find("pub struct StagingPool {")
            .expect("StagingPool struct not found");
        let struct_body = &SRC[struct_start..];
        let struct_body = &struct_body[..struct_body.find("\n}").unwrap()];
        assert!(
            struct_body.contains("allocator: Option<SharedAllocator>,"),
            "StagingPool::allocator must be Option<SharedAllocator> so destroy() can drop the Arc (#4187)"
        );

        let destroy_start = SRC
            .find("    pub fn destroy(&mut self) {\n        self.trim_to(0);")
            .expect("StagingPool::destroy not found");
        let destroy_body = &SRC[destroy_start..];
        let destroy_body = &destroy_body[..destroy_body.find("\n    }").unwrap()];
        assert!(
            destroy_body.contains("self.allocator.take();"),
            "StagingPool::destroy must take() the allocator after trimming (#4187)"
        );
    }

    /// #927 — pins the `Option<SharedAllocator>` mechanism that
    /// `GpuBuffer::destroy()` and `Texture::destroy()` rely on. When
    /// `destroy()` sets the Option to `None`, the wrapped `Arc` must
    /// drop immediately, releasing the strong-count slot. Pre-fix the
    /// field was a bare `SharedAllocator`, so the Arc stayed alive
    /// until the GpuBuffer struct itself naturally dropped — which on
    /// shutdown happens *after* `VulkanContext::Drop`'s
    /// `Arc::try_unwrap`, contributing to the "GPU allocator has N
    /// outstanding references" leak path. This test pins the language
    /// semantics; the real regression check is the absence of the
    /// "outstanding references" error log on engine shutdown.
    #[test]
    fn option_arc_dropped_when_set_to_none() {
        let shared: Arc<Mutex<()>> = Arc::new(Mutex::new(()));
        let mut held: Option<Arc<Mutex<()>>> = Some(Arc::clone(&shared));
        assert!(held.is_some(), "fixture: Option holds the cloned Arc");
        assert_eq!(
            Arc::strong_count(&shared),
            2,
            "test fixture: original + Option's clone"
        );
        held = None;
        assert!(held.is_none(), "destroy() sets the Option to None");
        assert_eq!(
            Arc::strong_count(&shared),
            1,
            "setting Option<Arc<_>> to None must drop the wrapped Arc immediately — \
             the contract `GpuBuffer::destroy()` and `Texture::destroy()` rely on"
        );
    }

    #[test]
    fn aligned_flush_range_already_aligned() {
        // Offset and size both already on atom boundary.
        let (off, sz) = aligned_flush_range(512, 1024);
        assert_eq!(off, 512);
        assert_eq!(sz, 1024);
        assert!(sz % NON_COHERENT_ATOM_SIZE == 0);
    }

    #[test]
    fn aligned_flush_range_unaligned_offset() {
        // Offset 100 → rounds down to 0; size grows to cover original end.
        let (off, sz) = aligned_flush_range(100, 200);
        assert_eq!(off, 0);
        // Original range: [100, 300). Aligned: [0, ?), size must be >= 300.
        assert!(off + sz >= 300);
        assert!(sz % NON_COHERENT_ATOM_SIZE == 0);
    }

    #[test]
    fn aligned_flush_range_unaligned_size() {
        // Offset aligned, size 300 → rounds up to 512.
        let (off, sz) = aligned_flush_range(0, 300);
        assert_eq!(off, 0);
        assert_eq!(sz, 512);
    }

    #[test]
    fn aligned_flush_range_small_allocation() {
        // 48-byte allocation at offset 0 → rounds size up to 256.
        let (off, sz) = aligned_flush_range(0, 48);
        assert_eq!(off, 0);
        assert_eq!(sz, NON_COHERENT_ATOM_SIZE);
    }

    #[test]
    fn aligned_flush_range_offset_inside_atom() {
        // Offset 50, size 50 → covers [50, 100). Aligned: [0, 256).
        let (off, sz) = aligned_flush_range(50, 50);
        assert_eq!(off, 0);
        assert_eq!(sz, NON_COHERENT_ATOM_SIZE);
        assert!(off + sz >= 100);
    }

    #[test]
    fn aligned_flush_range_does_not_use_whole_size() {
        // Whatever the input, the result must be a finite size — never WHOLE_SIZE.
        let (_, sz) = aligned_flush_range(0, 1);
        assert_ne!(sz, vk::WHOLE_SIZE);
        let (_, sz) = aligned_flush_range(1024 * 1024, 4096);
        assert_ne!(sz, vk::WHOLE_SIZE);
    }

    #[test]
    fn packed_copy_layout_aligns_and_preserves_order() {
        let (offsets, total) = packed_copy_layout(&[104, 12, 208, 24]).unwrap();
        assert_eq!(offsets, vec![0, 104, 116, 324]);
        assert_eq!(total, 348);
        assert!(offsets.iter().all(|offset| offset % 4 == 0));
    }

    #[test]
    fn packed_copy_layout_rejects_invalid_copy_sizes() {
        assert!(packed_copy_layout(&[0]).is_err());
        assert!(packed_copy_layout(&[6]).is_err());
    }

    /// Regression for #2683 (SAFE-D4-01) — `aligned_flush_range`'s outward
    /// rounding produces a range that is a strict SUPERSET of the input
    /// `[offset, offset+size)`, never a subset. The pre-fix SAFETY comments
    /// claimed the opposite ("contained within this allocation's slice").
    /// Pin the actual relationship directly against the function under
    /// test, independent of any `Allocation` fixture.
    #[test]
    fn aligned_flush_range_widens_outward_never_inward() {
        for (offset, size) in [(100u64, 200u64), (50, 50), (0, 48), (37, 999)] {
            let (aligned_offset, aligned_size) = aligned_flush_range(offset, size);
            assert!(
                aligned_offset <= offset,
                "aligned_offset must round DOWN, never up past the real start"
            );
            assert!(
                aligned_offset + aligned_size >= offset + size,
                "aligned end must round UP, never down past the real end"
            );
        }
    }

    /// #2752 (REN-D4-05) — `IMAGE_HEALTH_BUFFER_BYTES` is 8, far below the
    /// 256-byte `NON_COHERENT_ATOM_SIZE`, so for the readback buffer this fix
    /// is about, the widening is the *normal* case rather than an edge case:
    /// an 8-byte invalidate always covers a whole atom. That is sound for an
    /// invalidate (it only discards possibly-stale host cache lines, forcing
    /// a re-read) in a way it would not be for a flush, and it is why the
    /// invalidate path can share `aligned_flush_range` unchanged.
    #[test]
    fn eight_byte_readback_range_widens_to_a_whole_atom() {
        let (aligned_offset, aligned_size) = aligned_flush_range(0, 8);
        assert_eq!(aligned_offset, 0);
        assert_eq!(
            aligned_size, NON_COHERENT_ATOM_SIZE,
            "an 8-byte counter buffer invalidates a full atom, not 8 bytes"
        );

        // Mid-block placement: gpu-allocator suballocates on
        // `VkMemoryRequirements.alignment`, so the image-health buffer will
        // not generally start atom-aligned.
        let (aligned_offset, aligned_size) = aligned_flush_range(NON_COHERENT_ATOM_SIZE + 8, 8);
        assert_eq!(aligned_offset, NON_COHERENT_ATOM_SIZE);
        assert!(
            aligned_offset + aligned_size >= NON_COHERENT_ATOM_SIZE + 16,
            "the widened range must still cover the real 8 bytes"
        );
    }

    /// #2752 — the readback pair has to stay wired the way the fix left it,
    /// and none of it is reachable from a unit test: the allocation location
    /// needs a device, and on the dev card gpu-allocator resolves both
    /// presets to coherent memory, so a missing invalidate is invisible
    /// anyway (that's what #2740 means by "needs a device to falsify").
    /// Source-scan is the honest pin — it catches the realistic regression,
    /// which is someone copying `create_host_visible` into a new readback
    /// site or dropping the invalidate as redundant.
    #[test]
    fn readback_constructor_uses_the_readback_memory_location() {
        // Production text only: `include_str!` pulls in this module too, and
        // every definition asserted below is also spelled out in its literals,
        // so a deleted `invalidate_if_needed` would still be "found" in the
        // test's own text.
        let src = crate::source_scan::production_text(include_str!("buffer.rs"));
        let start = src
            .find("pub fn create_host_readback(")
            .expect("create_host_readback must still exist (#2752)");
        let body = &src[start..];
        let end = body
            .find("pub fn create_device_local_uninit(")
            .expect("create_host_readback must still be followed by its sibling");
        let body = &body[..end];
        assert!(
            body.contains("MemoryLocation::GpuToCpu"),
            "the readback constructor must allocate GpuToCpu — CpuToGpu is \
             the upload preset and steers toward uncached write-combined BAR"
        );
        assert!(
            !body.contains("MemoryLocation::CpuToGpu"),
            "no CpuToGpu allocation may survive inside the readback constructor"
        );

        // The invalidate primitive is the prerequisite that made the location
        // switch safe; it must not be deleted as an apparent no-op.
        let invalidate = src
            .find("pub fn invalidate_if_needed(")
            .expect(
                "GpuBuffer::invalidate_if_needed is what makes a non-coherent \
                 readback allocation sound (#2740 / REN-D4-04)",
            );
        let invalidate_body = &src[invalidate..];
        let invalidate_body = &invalidate_body[..invalidate_body
            .find("\n    }\n")
            .expect("invalidate_if_needed must close at impl indentation")];
        assert!(
            invalidate_body.contains("invalidate_allocation("),
            "invalidate_if_needed must route through invalidate_allocation (#6960)"
        );
        let shared = src
            .find("pub(crate) fn invalidate_allocation(")
            .expect("invalidate_allocation is the one home for the readback invalidate (#6960)");
        let shared_body = &src[shared..];
        let shared_body = &shared_body[..shared_body
            .find("\n}\n")
            .expect("invalidate_allocation must close at column zero")];
        assert!(
            shared_body.contains(".invalidate_mapped_memory_ranges("),
            "invalidate_allocation must actually issue vkInvalidateMappedMemoryRanges"
        );
    }

    /// Regression for #2683 (SAFE-D4-01) — `flush_range_within` (the pure
    /// arithmetic `debug_assert_flush_range_bounded` gates its assert on)
    /// must accept a range that stays inside `[alloc_offset,
    /// alloc_offset+alloc_size)` and reject one that overshoots either end.
    #[test]
    fn flush_range_within_accepts_contained_and_rejects_overshoot() {
        // Exact match — the tightest possible "contained" case.
        assert!(flush_range_within(0, 256, 0, 256));
        // Strictly inside.
        assert!(flush_range_within(64, 128, 0, 256));
        // Overshoots the end — exactly the bug `aligned_flush_range`'s
        // outward-rounding size can produce against a dedicated allocation.
        assert!(!flush_range_within(0, 512, 0, 256));
        // Undershoots the start — defensive; not reachable via
        // `aligned_flush_range` today (offset is unsigned and
        // `alloc_offset` is always 0 for a dedicated allocation, per the
        // block-sizing argument in `debug_assert_flush_range_bounded`'s
        // doc), but the helper must still catch it if that invariant ever
        // changes upstream.
        assert!(!flush_range_within(0, 128, 64, 256));
    }

    /// #1759 / TD7-002 — `aligned_flush_range` rounds with the bitmask trick
    /// `offset & !(N-1)` / `(size + N-1) & !(N-1)`, which is only a correct
    /// round-down / round-up when `N` is a power of two. Pin that invariant
    /// on the constant so a future "round number" tweak (e.g. 192) that
    /// breaks the masking can't ship silently. The companion device-create
    /// `debug_assert!` (device.rs) pins the other half: every real device's
    /// reported `nonCoherentAtomSize` stays `<=` this value.
    #[test]
    fn non_coherent_atom_size_is_power_of_two() {
        assert!(
            NON_COHERENT_ATOM_SIZE.is_power_of_two(),
            "aligned_flush_range's `& !(N-1)` masking requires a power-of-two \
             NON_COHERENT_ATOM_SIZE; got {NON_COHERENT_ATOM_SIZE}",
        );
    }

    // ── StagingPool eviction policy tests (#99) ─────────────────────
    //
    // These exercise `select_evictions` directly instead of spinning up
    // a real Vulkan device. The policy is pure arithmetic so it can be
    // validated in isolation; the trim_to / release integration on top
    // of it is a straight mapping (pop largest, destroy).

    #[test]
    fn select_evictions_under_budget_is_noop() {
        // Sum 30 ≤ budget 100 → nothing to evict.
        let caps = [10u64, 10, 10];
        assert_eq!(select_evictions(&caps, 100), 0);
    }

    #[test]
    fn select_evictions_exactly_at_budget_is_noop() {
        // Boundary — 30 == 30 still passes.
        let caps = [10u64, 10, 10];
        assert_eq!(select_evictions(&caps, 30), 0);
    }

    #[test]
    fn select_evictions_evicts_largest_first() {
        // Ascending: [10, 20, 30, 40]. Total 100, target 50.
        // Popping the 40 gives 60 (still > 50); then the 30 gives 30.
        // Must evict exactly 2 entries.
        let caps = [10u64, 20, 30, 40];
        assert_eq!(select_evictions(&caps, 50), 2);
    }

    #[test]
    fn select_evictions_target_zero_evicts_everything() {
        let caps = [10u64, 20, 30];
        assert_eq!(select_evictions(&caps, 0), 3);
    }

    #[test]
    fn select_evictions_handles_empty_list() {
        let caps: [u64; 0] = [];
        assert_eq!(select_evictions(&caps, 0), 0);
        assert_eq!(select_evictions(&caps, 100), 0);
    }

    #[test]
    fn select_evictions_cell_load_scenario() {
        // Simulate the cell-load case from #99: 700 small staging buffers
        // averaging 256 KiB each = 175 MiB retained. Default budget is
        // 128 MiB (#511, was 64 MiB pre-#239) → must evict enough to
        // fit under the budget.
        let caps: Vec<u64> = (0..700).map(|_| 256 * 1024).collect();
        let budget = DEFAULT_STAGING_BUDGET_BYTES;
        let evict = select_evictions(&caps, budget);

        // Post-eviction total must be ≤ budget.
        let remaining: u64 = caps.iter().take(caps.len() - evict).copied().sum();
        assert!(
            remaining <= budget,
            "remaining {} bytes should fit under {} byte budget after evicting {} entries",
            remaining,
            budget,
            evict,
        );

        // And we should not over-evict: one fewer eviction must exceed
        // the budget. Otherwise the policy is wasteful.
        if evict > 0 {
            let over: u64 = caps.iter().take(caps.len() - (evict - 1)).copied().sum();
            assert!(
                over > budget,
                "evicting {} entries left {} bytes — could have evicted one fewer",
                evict - 1,
                over,
            );
        }
    }
}

#[cfg(test)]
mod destroyed_handle_nulling_tests {
    //! #2487 / D5-02 — after `destroy()`, a `GpuBuffer`'s `pub buffer` field
    //! (and a `Texture`'s `pub image` / `image_view`) must read as
    //! `VK_NULL_HANDLE`, not as the destroyed handle. Constructing either
    //! type needs a live `ash::Device` and allocator, so this pins the shape
    //! at the source level — the same approach `staging_guard_coverage_tests`
    //! above takes for the leak window it guards.

    /// Everything before the first test module, so this file's own
    /// assertion needles cannot match themselves.
    fn production_src(src: &'static str) -> &'static str {
        crate::source_scan::production_text(src)
    }

    /// Both teardown arms of each type: the explicit `destroy()` and the
    /// `Drop` safety net. Counting occurrences (rather than just checking
    /// for one) is what keeps the two arms in lockstep — the defect was
    /// exactly one arm having the nulling the other lacked.
    #[test]
    fn every_teardown_arm_nulls_its_handles() {
        let buffer_src = production_src(include_str!("buffer.rs"));
        let texture_src = production_src(include_str!("texture.rs"));
        for (name, src, needle, expected) in [
            (
                "buffer.rs",
                buffer_src,
                "self.buffer = vk::Buffer::null();",
                2,
            ),
            (
                "texture.rs",
                texture_src,
                "self.image = vk::Image::null();",
                2,
            ),
            (
                "texture.rs",
                texture_src,
                "self.image_view = vk::ImageView::null();",
                2,
            ),
        ] {
            assert_eq!(
                src.matches(needle).count(),
                expected,
                "{name}: expected {expected} `{needle}` (one per teardown arm: \
                 destroy() and the Drop safety net). A destroyed handle left in \
                 a pub field is invisible to cargo test and surfaces only as a \
                 validation-layer complaint or a GPU fault (#2487)."
            );
        }
    }
}

#[cfg(test)]
mod bound_buffer_unwind_tests {
    //! #4882 — every buffer this file creates goes through the one
    //! unwinding create → allocate → bind prologue. The four `GpuBuffer`
    //! constructors that open-coded it with bare `?` leaked a `VkBuffer` on
    //! an allocator error (and an allocation on a bind error), repeated per
    //! frame by the geometry-rebuild and instance-SSBO retry loops. The
    //! failure needs an allocator OOM or a bind failure on a live device, so
    //! this pins the shape.

    fn production() -> &'static str {
        crate::source_scan::production_text(include_str!("buffer.rs"))
    }

    fn body_of<'a>(src: &'a str, signature: &str) -> &'a str {
        let at = src.find(signature).unwrap_or_else(|| panic!("`{signature}` not found"));
        let body = &src[at..];
        &body[..body.find("\n}\n").or(body.find("\n    }\n")).expect("body end")]
    }

    #[test]
    fn one_prologue_owns_every_buffer_creation_and_its_unwind() {
        let production = production();
        let create = [".create_", "buffer("].concat();
        assert_eq!(
            production.matches(&create).count(),
            1,
            "a second create_buffer call in buffer.rs re-opens the #4882 leak: \
             route it through `create_bound_buffer`"
        );
        let helper = body_of(production, "fn create_bound_buffer(");
        assert!(helper.contains(&create), "the one create_buffer lives in the helper");
        let allocate_err = helper.find("Err(e) => {").expect("allocate error arm");
        assert!(helper[allocate_err..].trim_start_matches("Err(e) => {").trim_start().starts_with("destroy();"));
        let bind_err = helper.find("if let Err(e) = bind {").expect("bind error arm");
        let bind_arm = &helper[bind_err..];
        assert!(
            bind_arm.contains("destroy();")
                // #4599 — the free goes through the shared poison-recovery
                // helper; a bare `.free(allocation)` here would mean the
                // old `.expect`ing spelling crept back.
                && bind_arm.contains("free_allocation_recovering(allocator, allocation, name)")
        );

        for constructor in [
            "pub fn create_host_visible(",
            "pub fn create_host_readback(",
            "pub fn create_device_local_uninit(",
            "pub fn create_empty_device_local_buffer(",
            "pub fn create_device_local_buffer<T: NoUninit>(",
        ] {
            let at = production.find(constructor).expect(constructor);
            let next = production[at + 1..].find("\n    pub fn ").map_or(production.len(), |i| at + 1 + i);
            assert!(
                production[at..next].contains("Self::create_bound("),
                "{constructor} must build through `create_bound` (#4882)"
            );
        }
    }

    /// The copy-submit arm of `create_device_local_buffer`: a copy that never
    /// reached the queue must free the destination, one that may be in
    /// flight must retain both buffers rather than destroy them under it.
    #[test]
    fn device_local_upload_unwinds_its_copy_submit_failure() {
        let production = production();
        let at = production
            .find("pub fn create_device_local_buffer<T: NoUninit>(")
            .expect("create_device_local_buffer");
        let next = production[at + 1..].find("\n    pub fn ").map_or(production.len(), |i| at + 1 + i);
        let body = &production[at..next];
        assert!(!body.contains("})?;"), "the copy submit must not be a bare `?`");
        let arm = &body[body.find("if let Err(error) = copy_result {").expect("copy failure arm")..];
        assert!(arm.contains("may_be_in_flight(&error)"));
        assert!(arm.contains("std::mem::forget(dst);"));
        assert!(arm.contains("dst.destroy(device, allocator);"));
    }
}

#[cfg(test)]
mod staging_release_capacity_tests {
    //! #4881 (regression of #1921; #4512 constraint) — a pooled staging
    //! buffer must be filed under its `VkBuffer` create size, carried by the
    //! `StagingGuard` from the moment `acquire` hands it out. Two wrong
    //! labels have shipped: the allocation footprint (#4512 — too large, so
    //! best-fit served a buffer smaller than the request) and the request
    //! size (#4881 — too small after a reuse, so labels decayed, the budget
    //! trim never fired, and retained BAR memory was unbounded). Needs a live
    //! device to exercise, so this pins the shape that makes a caller-chosen
    //! label impossible.

    fn production() -> &'static str {
        crate::source_scan::production_text(include_str!("buffer.rs"))
    }

    fn body_of<'a>(src: &'a str, signature: &str) -> &'a str {
        let at = src.find(signature).unwrap_or_else(|| panic!("`{signature}` not found"));
        let body = &src[at..];
        &body[..body.find("\n    }\n").expect("function body end")]
    }

    #[test]
    fn release_label_is_the_guard_carried_create_size() {
        let production = production();
        // No caller supplies a label: `release_to` takes none, and the raw
        // `release` / `StagingGuard::new` (which do take one) are private.
        assert!(production.contains("pub fn release_to(mut self, pool: &mut StagingPool) {"));
        assert!(production.contains("\n    fn release(\n"));
        assert!(!production.contains("pub fn release("));
        assert!(!production.contains("pub fn new(\n        buffer: vk::Buffer,"));
        let release_to = body_of(production, "pub fn release_to(");
        assert!(release_to.contains("pool.release(self.buffer, alloc, self.capacity);"));
        assert!(!release_to.contains("alloc.size());\n            pool.release"));

        // `acquire` labels a reused buffer with the entry's own label and a
        // fresh one with exactly the size it was created at.
        let acquire = body_of(production, "pub(crate) fn acquire(&mut self, size: vk::DeviceSize)");
        assert!(acquire.contains("entry.capacity,"), "reuse must keep the entry's label");
        let fresh = &acquire[acquire.find("create_staging_buffer(").expect("fresh path")..];
        assert!(
            fresh.contains("size,\n            self.device.clone(),"),
            "a fresh buffer's label is its create size"
        );
        // Neither label may ever be the allocation footprint (#4512).
        assert!(!production.contains(".map(|allocation| allocation.size())"));
        assert!(!production.contains(".map(|a| a.size())"));
    }

    /// The consumers in other files cannot pass a label any more; pin that
    /// none reintroduced one alongside the guard (#4790's terrain ring,
    /// #4512's DDS path): every `release_to` call takes the pool alone.
    #[test]
    fn consumers_release_without_a_label() {
        let call = ["release_to", "("].concat();
        for (name, src) in [
            ("buffer.rs", production()),
            ("scene_buffer/upload.rs", include_str!("scene_buffer/upload.rs")),
            ("texture.rs", include_str!("texture.rs")),
            ("texture_registry/upload.rs", include_str!("../texture_registry/upload.rs")),
        ] {
            let mut calls = 0;
            for (at, _) in src.match_indices(&call) {
                let args = &src[at + call.len()..];
                let args = &args[..args.find(')').expect("call close")];
                if args.starts_with("mut self") {
                    continue; // the definition
                }
                calls += 1;
                assert!(!args.contains(','), "{name}: `release_to({args})` passes a label");
            }
            assert!(calls > 0, "{name}: no release_to call found — the scan broke");
        }
        assert!(!include_str!("scene_buffer/buffers.rs")
            .contains("Option<(StagingGuard, vk::DeviceSize)>"));
    }
}
