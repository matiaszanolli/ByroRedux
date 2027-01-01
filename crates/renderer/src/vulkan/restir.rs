//! ReSTIR-DI direct-shadow reservoir buffers (Bitterli et al. 2020).
//!
//! Owns the screen-sized, per-frame-in-flight reservoir SSBOs the fragment
//! shader reads (previous frame) and writes (current frame) to reuse
//! direct soft-shadow samples temporally — fixing the un-denoised
//! per-frame WRS shadow crawl. One [`Reservoir`] per screen pixel, indexed
//! `pixelY * screenWidth + pixelX` (matching `triangle.frag`).
//!
//! This holder follows the **screen-sized-resource-in-set-1 precedent**
//! already used for the SSAO texture (binding 7) and depth-history
//! (binding 15): the buffer memory lives here (with its own
//! recreate-on-resize), and is *written into* the scene descriptor set
//! (set 1, bindings 16 = curr, 17 = prev) via
//! [`super::scene_buffer::SceneBuffers::write_reservoir_buffers`]. The
//! scene descriptor set itself stays content-sized and is not recreated on
//! resize — only the reservoir descriptor writes are refreshed.
//!
//! ## Ownership claim (#5765)
//!
//! Each slot's buffer also carries one `u32` claim word per pixel, after the
//! reservoirs at [`ReservoirBuffers::claim_offset`] (set 1, binding 22). The
//! fragment shader `atomicMin`s its camera distance into it and stores its
//! reservoir only if it won, so binding 16 stays `writeonly` (#5062) and the
//! shader never loads through it.
//!
//! ## Ping-pong
//!
//! With `MAX_FRAMES_IN_FLIGHT == 2`, frame N writes slot N and reads slot
//! `(N+1) % 2` as its temporal history — identical to the SVGF history
//! scheme. Frame acquisition waits both slots; `begin_frame` publishes the
//! preceding frame's writes and clears the current slot before reuse.

use super::allocator::SharedAllocator;
use super::buffer::GpuBuffer;
use super::sync::MAX_FRAMES_IN_FLIGHT;
use super::texture::with_one_time_commands;
use anyhow::Result;
use ash::vk;

/// Bytes per [`Reservoir`] — must match the `struct Reservoir` std430 layout
/// in `shaders/include/reservoir.glsl`: 9 × 4-byte scalars (the pre-#6250
/// 32-B record plus the recorded blocker's stable surface ID).
/// Pinned by [`tests::reservoir_stride_matches_shader`].
pub const RESERVOIR_STRIDE: vk::DeviceSize = 36;

/// Bytes per pixel claim word (`uint reservoirClaim[]`, binding 22).
pub(crate) const CLAIM_STRIDE: vk::DeviceSize = 4;

/// Start of the claim region inside a slot's buffer is rounded up to this:
/// the Vulkan spec caps `minStorageBufferOffsetAlignment` at 256, so a
/// descriptor offset aligned to it is valid on every device.
const CLAIM_OFFSET_ALIGN: vk::DeviceSize = 256;

/// Bytes per pixel of unshadowed direct radiance (binding 23): RGB as three
/// half floats packed into two `uint`s, written by the claim winner beside its
/// reservoir. The shadow filter pass multiplies it by the filtered-minus-raw
/// shadow ratio.
pub(crate) const UNSHADOWED_STRIDE: vk::DeviceSize = 8;

/// Render-extent bytes one frame-in-flight slot holds per pixel: the
/// reservoir, its claim word and its unshadowed radiance (#5765), without the
/// at most two `CLAIM_OFFSET_ALIGN` paddings between the regions. The BLAS
/// residency reservation bills this per slot (#6035), and
/// `memory-budget.md`'s "ReSTIR Reservoirs" formula publishes the same sum.
pub const RESERVOIR_BYTES_PER_PIXEL_PER_SLOT: vk::DeviceSize =
    RESERVOIR_STRIDE + CLAIM_STRIDE + UNSHADOWED_STRIDE;

/// The claim word a slot starts each frame with: farther than any distance,
/// so the first claiming fragment always wins its `atomicMin`.
const UNCLAIMED: u32 = u32::MAX;

/// Screen-sized, per-frame-in-flight reservoir storage buffers.
pub struct ReservoirBuffers {
    /// One GPU-only STORAGE buffer per frame-in-flight: the reservoirs,
    /// then the claim words at [`Self::claim_offset`], then the unshadowed
    /// direct radiance at [`Self::unshadowed_offset`].
    buffers: Vec<GpuBuffer>,
    width: u32,
    height: u32,
}

impl ReservoirBuffers {
    pub fn new(
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        pool: vk::CommandPool,
        width: u32,
        height: u32,
    ) -> Result<Self> {
        let mut buffers: Vec<GpuBuffer> = Vec::with_capacity(MAX_FRAMES_IN_FLIGHT);
        for _ in 0..MAX_FRAMES_IN_FLIGHT {
            match GpuBuffer::create_device_local_uninit(
                device,
                allocator,
                Self::total_size(width, height),
                // TRANSFER_DST for the zero-fill below (#2152 / CHAIN-D2-05).
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            ) {
                Ok(buffer) => buffers.push(buffer),
                Err(error) => {
                    // #7905 — the slots made so far: no command has referenced them.
                    for buffer in &mut buffers {
                        buffer.destroy(device, allocator);
                    }
                    return Err(error);
                }
            }
        }
        // #2152 / CHAIN-D2-05 — zero both slots on creation. Without this,
        // the temporal ping-pong's first-use read (and every read after a
        // resize, see `recreate_on_resize`) samples undefined device memory,
        // relying entirely on the shader-side surface/W/M/nan gate to reject
        // it. SVGF and TAA (the analogous history consumers) both clear
        // their history on init; this brings ReSTIR in line, near-free
        // (one-time, once per swapchain generation).
        // #7905 — on failure the slots are released by the #4891 rule: destroyed when the fill never reached
        // the GPU, forgotten when it may be pending. Dropping them ran `GpuBuffer::Drop`'s leak net, which
        // destroys regardless and asserts in a debug build.
        if let Err(error) = Self::zero_fill(device, queue, pool, &buffers) {
            super::texture::release_after_failed_submit(buffers, &error, |buffers| {
                for mut buffer in buffers {
                    buffer.destroy(device, allocator);
                }
            });
            return Err(error);
        }
        // PERF-D5-NEW-04 / #1814 — this is the largest single VRAM
        // addition of the Session 49 denoiser overhaul (~182 MB at
        // 1080p, ~324 MB at 1440p, ~730 MB at 4K across both FIF
        // slots with #5765's tails) and had no attributing telemetry; see
        // docs/engine/memory-budget.md's "ReSTIR Reservoirs" section.
        log::info!(
            "ReSTIR reservoir buffers created: {}x{}, {:.1} MB/slot × {} slots = {:.1} MB total",
            width,
            height,
            Self::total_size(width, height) as f64 / (1024.0 * 1024.0),
            MAX_FRAMES_IN_FLIGHT,
            (Self::total_size(width, height) * MAX_FRAMES_IN_FLIGHT as vk::DeviceSize) as f64
                / (1024.0 * 1024.0),
        );
        Ok(Self {
            buffers,
            width,
            height,
        })
    }

    fn byte_size(width: u32, height: u32) -> vk::DeviceSize {
        (width as vk::DeviceSize) * (height as vk::DeviceSize) * RESERVOIR_STRIDE
    }

    fn claim_offset_for(width: u32, height: u32) -> vk::DeviceSize {
        Self::byte_size(width, height).next_multiple_of(CLAIM_OFFSET_ALIGN)
    }

    fn claim_size_for(width: u32, height: u32) -> vk::DeviceSize {
        (width as vk::DeviceSize) * (height as vk::DeviceSize) * CLAIM_STRIDE
    }

    fn unshadowed_offset_for(width: u32, height: u32) -> vk::DeviceSize {
        (Self::claim_offset_for(width, height) + Self::claim_size_for(width, height))
            .next_multiple_of(CLAIM_OFFSET_ALIGN)
    }

    fn unshadowed_size_for(width: u32, height: u32) -> vk::DeviceSize {
        (width as vk::DeviceSize) * (height as vk::DeviceSize) * UNSHADOWED_STRIDE
    }

    fn total_size(width: u32, height: u32) -> vk::DeviceSize {
        Self::unshadowed_offset_for(width, height) + Self::unshadowed_size_for(width, height)
    }

    /// The reservoir buffer this frame writes (set-1 binding 16).
    pub fn curr_buffer(&self, frame: usize) -> vk::Buffer {
        self.buffers[frame].buffer
    }

    /// The reservoir buffer this frame reads as temporal history (binding 17):
    /// the previous frame-in-flight slot, mirroring the SVGF ping-pong.
    ///
    /// #2771 — general `(f + N - 1) % N` form, like `taa.rs` / `svgf.rs` /
    /// `volumetrics.rs`. Identical to `(f + 1) % N` at today's
    /// `MAX_FRAMES_IN_FLIGHT == 2`, but that one names the frame *two* steps
    /// back at 3, which is a slot that may still be in flight.
    pub fn prev_buffer(&self, frame: usize) -> vk::Buffer {
        self.buffers[(frame + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT].buffer
    }

    /// Byte size of one slot's reservoir array (bindings 16/17 range).
    pub fn buffer_size(&self) -> vk::DeviceSize {
        Self::byte_size(self.width, self.height)
    }

    /// Byte offset of the claim words inside [`Self::curr_buffer`]
    /// (binding 22's descriptor offset).
    pub fn claim_offset(&self) -> vk::DeviceSize {
        Self::claim_offset_for(self.width, self.height)
    }

    /// Byte size of the claim words (binding 22's descriptor range).
    pub fn claim_size(&self) -> vk::DeviceSize {
        Self::claim_size_for(self.width, self.height)
    }

    /// Byte offset of the unshadowed direct radiance inside
    /// [`Self::curr_buffer`] (binding 23's descriptor offset).
    pub fn unshadowed_offset(&self) -> vk::DeviceSize {
        Self::unshadowed_offset_for(self.width, self.height)
    }

    /// Byte size of the unshadowed direct radiance (binding 23's range).
    pub fn unshadowed_size(&self) -> vk::DeviceSize {
        Self::unshadowed_size_for(self.width, self.height)
    }

    /// Start a fresh history image. Pixels with no eligible fragment this
    /// frame must not retain an older light index: the remap describes only
    /// the immediately preceding frame. Also publish its shader writes, and
    /// reset every claim word to [`UNCLAIMED`] (#5765).
    pub fn begin_frame(&self, device: &ash::Device, cmd: vk::CommandBuffer, frame: usize) {
        let buffer_barrier = |buffer| {
            vk::BufferMemoryBarrier::default()
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .buffer(buffer)
                .offset(0)
                .size(vk::WHOLE_SIZE)
        };
        let before = [
            buffer_barrier(self.curr_buffer(frame))
                .src_access_mask(
                    vk::AccessFlags::SHADER_READ
                        | vk::AccessFlags::SHADER_WRITE
                        | vk::AccessFlags::TRANSFER_WRITE,
                )
                .dst_access_mask(vk::AccessFlags::TRANSFER_WRITE),
            buffer_barrier(self.prev_buffer(frame))
                .src_access_mask(vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::TRANSFER_WRITE)
                .dst_access_mask(vk::AccessFlags::SHADER_READ),
        ];
        let after = [buffer_barrier(self.curr_buffer(frame))
            .src_access_mask(vk::AccessFlags::TRANSFER_WRITE)
            .dst_access_mask(vk::AccessFlags::SHADER_WRITE | vk::AccessFlags::SHADER_READ)];
        // SAFETY: called after beginning this slot's fenced command buffer,
        // outside a render pass. Both buffers remain live through submission;
        // the barriers order prior reads/writes, the clear, and new writes.
        unsafe {
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::FRAGMENT_SHADER | vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::TRANSFER | vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &before,
                &[],
            );
            device.cmd_fill_buffer(cmd, self.curr_buffer(frame), 0, self.buffer_size(), 0);
            device.cmd_fill_buffer(
                cmd,
                self.curr_buffer(frame),
                self.claim_offset(),
                self.claim_size(),
                UNCLAIMED,
            );
            device.cmd_pipeline_barrier(
                cmd,
                vk::PipelineStageFlags::TRANSFER,
                vk::PipelineStageFlags::FRAGMENT_SHADER,
                vk::DependencyFlags::empty(),
                &[],
                &after,
                &[],
            );
        }
    }

    /// Recreate at a new extent after a swapchain resize. History is
    /// meaningless across a resize, and the temporal pass's shader-side
    /// packed surface-ID + normal check already rejects a stale slot's
    /// contents — but the freshly-allocated slot at the new extent is
    /// undefined device memory until zeroed below (#2152 / CHAIN-D2-05:
    /// same reasoning as `new()`, this is the other point where the
    /// resource is (re)created without ever being written first).
    pub fn recreate_on_resize(
        &mut self,
        device: &ash::Device,
        allocator: &SharedAllocator,
        queue: &std::sync::Mutex<vk::Queue>,
        pool: vk::CommandPool,
        width: u32,
        height: u32,
    ) -> Result<()> {
        // SAFETY: called from the fenced swapchain-resize path
        // (`recreate_swapchain` waits both frames-in-flight first), so no
        // in-flight command references these buffers.
        for mut buf in self.buffers.drain(..) {
            buf.destroy(device, allocator);
        }
        self.width = width;
        self.height = height;
        for _ in 0..MAX_FRAMES_IN_FLIGHT {
            self.buffers.push(GpuBuffer::create_device_local_uninit(
                device,
                allocator,
                Self::total_size(width, height),
                vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::TRANSFER_DST,
            )?);
        }
        Self::zero_fill(device, queue, pool, &self.buffers)?;
        // PERF-D5-NEW-04 / #1814 — same telemetry as `new()`; a resize
        // is exactly when this footprint changes, so it's the other
        // point where under-tracked VRAM growth would otherwise go
        // unnoticed.
        log::info!(
            "ReSTIR reservoir buffers recreated: {}x{}, {:.1} MB/slot × {} slots = {:.1} MB total",
            width,
            height,
            Self::total_size(width, height) as f64 / (1024.0 * 1024.0),
            MAX_FRAMES_IN_FLIGHT,
            (Self::total_size(width, height) * MAX_FRAMES_IN_FLIGHT as vk::DeviceSize) as f64
                / (1024.0 * 1024.0),
        );
        Ok(())
    }

    /// Zero every reservoir slot via `vkCmdFillBuffer`, submitted as a
    /// one-time command and fence-waited before returning. #2152 /
    /// CHAIN-D2-05 — called once from `new()` and once from
    /// `recreate_on_resize()`, both of which only ever run outside the
    /// per-frame hot path (startup / swapchain resize), so the extra
    /// submit + wait here is not a per-frame cost.
    fn zero_fill(
        device: &ash::Device,
        queue: &std::sync::Mutex<vk::Queue>,
        pool: vk::CommandPool,
        buffers: &[GpuBuffer],
    ) -> Result<()> {
        with_one_time_commands(device, queue, pool, |cmd| {
            for buf in buffers {
                // SAFETY: `cmd` is a valid, recording primary command buffer
                // (guaranteed by `with_one_time_commands`); `buf.buffer` was
                // just created on this `device` with TRANSFER_DST usage and
                // is not yet referenced by any in-flight submission.
                unsafe {
                    device.cmd_fill_buffer(cmd, buf.buffer, 0, vk::WHOLE_SIZE, 0);
                }
            }
            Ok(())
        })
    }

    /// Destroy all reservoir buffers.
    ///
    /// # Safety
    /// Caller must ensure no in-flight command buffer references these
    /// buffers (device idle or both frames-in-flight fenced).
    pub unsafe fn destroy(&mut self, device: &ash::Device, allocator: &SharedAllocator) {
        for mut buf in self.buffers.drain(..) {
            buf.destroy(device, allocator);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The Rust-side stride must match the std430 `struct Reservoir` in
    /// `include/reservoir.glsl` (9 scalars × 4 bytes). If the shader struct grows,
    /// this and the GLSL must move together.
    #[test]
    fn reservoir_stride_matches_shader() {
        // lightAndSurface + W + M + packed(histLen, depth) + accumR/G/B
        // + pad0 (packed geometric normal) + blocker ID and A3 sequence key.
        // 9 scalars × 4 bytes.
        assert_eq!(RESERVOIR_STRIDE, 9 * 4);
    }

    /// #6035 — the published per-pixel figure must cover every region a slot
    /// allocates. A fourth region added to `total_size` without a stride term
    /// here pushes the slot past the sum plus padding and fails.
    #[test]
    fn per_slot_bytes_per_pixel_covers_every_region() {
        for (w, h) in [(1, 1), (7, 3), (1920, 1080), (2560, 1440), (3840, 2160)] {
            let pixels = u64::from(w) * u64::from(h);
            let total = ReservoirBuffers::total_size(w, h);
            let tight = pixels * RESERVOIR_BYTES_PER_PIXEL_PER_SLOT;
            assert!(
                total >= tight && total - tight < 2 * CLAIM_OFFSET_ALIGN,
                "{w}x{h}: slot is {total} B, per-pixel figure bills {tight} B"
            );
        }
    }

    /// #2152 / CHAIN-D2-05 — both `new()` and `recreate_on_resize()` must
    /// allocate with TRANSFER_DST and route through `zero_fill` so neither
    /// slot's first-use read (nor its first read after a resize) samples
    /// undefined device memory. A real Vulkan device is out of scope for
    /// `cargo test`, so this pins the source shape instead — mirrors the
    /// project's established pattern for GPU-only behavior (see the
    /// `include_str!`-based tests above).
    #[test]
    fn reservoir_buffers_zero_fill_on_create_and_resize() {
        let src = crate::source_scan::production_text(include_str!("restir.rs"));
        assert!(
            src.contains("Self::zero_fill(device, queue, pool, &buffers)"),
            "new() must zero-fill its freshly allocated slots"
        );
        assert!(
            src.contains("Self::zero_fill(device, queue, pool, &self.buffers)?;"),
            "recreate_on_resize() must zero-fill its freshly allocated slots"
        );
        // Built from two literals (rather than one) so this assertion's own
        // text — read back via the `include_str!` above — doesn't count
        // itself as a third match.
        let usage_flags = format!(
            "{}{}",
            "vk::BufferUsageFlags::STORAGE_BUFFER | vk::BufferUsageFlags::", "TRANSFER_DST"
        );
        assert_eq!(
            src.matches(&usage_flags).count(),
            2,
            "both allocation sites must add TRANSFER_DST for the zero-fill"
        );
    }

    #[test]
    fn temporal_reuse_validates_surface_depth_and_does_not_seed_neighbor_radiance() {
        let src = include_str!("../../shaders/triangle.frag");
        assert!(
            src.contains("rpSurfaceId == surfaceId")
                && src.contains("temporalDepthCompatible")
                // #2777 / REN-D2-01 — `worldDist` is now clamped to match
                // the packHalf2x16-clamped `rpHistoryDepth.y` before
                // differencing (see `restir_depth_compatibility_gates_
                // clamp_world_dist_to_match_packed_history`).
                && src.contains("abs(rpHistoryDepth.y - min(worldDist, 65504.0))")
                && src.contains("dot(geomN, rpGeomN) >= RESTIR_SURFACE_NORMAL_COS"),
            "ReSTIR temporal history must validate surface identity, depth, and normal"
        );
        assert!(
            !src.contains("SPATIAL_SEED_HIST") && !src.contains("spatColSum"),
            "spatial reuse may borrow light candidates, never old surface radiance"
        );
        assert!(
            src.contains("bool sceneStatic = dofParams.w > HISTORY_MODE_SCENE_STATIC - 0.5;")
                && src.contains("? RESTIR_HISTORY_CAP_PARKED : RESTIR_HISTORY_CAP_MOVING")
                // Reserve the faster moving-blocker floor for tainted pixels.
                && src.contains("bool deep = sceneStatic && !tainted;")
                && src.contains("float movingAlphaFloor = tainted")
                && src.contains("? RESTIR_ALPHA_FLOOR_MOVER_TAINTED : RESTIR_ALPHA_FLOOR_MOVING;")
                && src.contains("max(1.0 / histLen, RESTIR_ALPHA_FLOOR_PARKED)")
                && src.contains("movingAlphaFloor);")
                && src.contains("clamp(abs(rpHistLen), 0.0, RESTIR_HISTORY_CAP_PARKED)"),
            "direct-light history must converge when camera AND scene are static and \
             remain responsive otherwise (#4942: not the bare camera flag; #5369: \
             the parked tail is deep enough that the standing MC speckle sits \
             under one perceivable level, and mode 3 keeps it under flicker)"
        );
    }

    #[test]
    fn restir_substrate_and_surface_gates_use_generated_constants() {
        use crate::shader_constants::{
            render_shader_constants_header, RESTIR_DEPTH_REL_TOL,
            RESTIR_SUBSTRATE_DEPTH_FLOOR, RESTIR_SURFACE_NORMAL_COS,
            RESTIR_TEMPORAL_DEPTH_FLOOR, RESTIR_VIEW_COS_FLOOR,
        };

        assert_eq!(RESTIR_SURFACE_NORMAL_COS, 0.906);
        assert_eq!(RESTIR_TEMPORAL_DEPTH_FLOOR, 2.0);
        assert_eq!(RESTIR_SUBSTRATE_DEPTH_FLOOR, 8.0);
        assert_eq!(RESTIR_DEPTH_REL_TOL, 0.005);
        assert_eq!(RESTIR_VIEW_COS_FLOOR, 0.1);

        let header = render_shader_constants_header();
        for name in [
            "RESTIR_SURFACE_NORMAL_COS",
            "RESTIR_TEMPORAL_DEPTH_FLOOR",
            "RESTIR_SUBSTRATE_DEPTH_FLOOR",
            "RESTIR_DEPTH_REL_TOL",
            "RESTIR_VIEW_COS_FLOOR",
        ] {
            assert!(header.contains(&format!("#define {name} ")));
        }

        let src = include_str!("../../shaders/triangle.frag");
        assert!(src.contains("dot(geomN, rsGeomN) >= RESTIR_SURFACE_NORMAL_COS"));
        assert!(src.contains("max(worldDist, rsHistoryDepth.y) * RESTIR_DEPTH_REL_TOL"));
        assert!(src.contains("RESTIR_SUBSTRATE_DEPTH_FLOOR"));
        assert!(src.contains("max(abs(dot(geomN, V)), RESTIR_VIEW_COS_FLOOR)"));
        assert!(!src.contains(">= 0.906"));
        assert!(!src.contains("TEMPORAL_NORMAL_COS ="));
        assert!(!src.contains("SPATIAL_NORMAL_COS ="));
    }

    /// #6250 — the mover taint must also fire on the PREVIOUS frame's
    /// occluder, or a mover's first moving frame (and a teleport) leaves the
    /// pixels it un-occludes blending away the old shadow edge at the parked
    /// floor (~346-frame half-life). Three source shapes pin the mechanism
    /// (the GPU behaviour needs RenderDoc):
    /// 1. the reservoir records the selected ray's blocker by STABLE surface
    ///    ID (low bits of `occluderAndShadowSequence`) — instance indices follow the per-frame
    ///    sort order and cannot be resolved across frames;
    /// 2. the taint ORs a prev-occluder arm matching the CPU-built moved set
    ///    (scene binding 25), uploaded every frame with a clamped count;
    /// 3. `committedInstance` names the instance that actually blocked the
    ///    ray, not the first committed candidate (an alpha hole or effect
    ///    card in front of a mover must not shield it).
    #[test]
    fn mover_taint_covers_the_previous_frames_occluder() {
        let frag = include_str!("../../shaders/triangle.frag");
        let transport = include_str!("../../shaders/include/shadow_transport.glsl");
        let bindings = include_str!("../../shaders/include/bindings.glsl");

        assert!(
            frag.contains("uint prevOccluderSid = 0u;")
                && frag.contains("prevOccluderSid = rp.occluderAndShadowSequence & RESERVOIR_SURFACE_MASK;")
                && frag.contains("uint occluderSurface = selectedRayHitInstance != 0xFFFFFFFFu")
                && frag.contains("rc.occluderAndShadowSequence = occluderSurface")
                && frag.contains("& RESERVOIR_SURFACE_MASK"),
            "the reservoir must record the blocker's masked stable surface ID and \
             the reprojection must carry it to the taint"
        );
        assert!(
            frag.contains("|| (reprojValid && prevOccluderSid != 0u")
                && frag.contains("movedSurfaceSetContains(prevOccluderSid));")
                && bindings.contains("layout(std430, set = 1, binding = 25) readonly buffer MovedSurfaceSet"),
            "the taint must OR the prev-occluder arm against the moved set"
        );
        assert!(
            frag.contains("uint count = min(movedSurfaceSet[0], RESTIR_MAX_MOVED_SURFACES);"),
            "the moved-set scan must clamp the count to the uploaded capacity"
        );
        assert!(
            !transport.contains("if (committedInstance == 0xFFFFFFFFu) {"),
            "the transport must not record the first committed candidate — only the \
             hit that actually blocked (see the recording at the zero-visibility \
             returns)"
        );
        assert!(
            transport.contains("committedInstance = uint(hitIdx);\n            committedDistance = hitDist;\n            return vec3(0.0);"),
            "the opaque and covered blocking returns must record the blocker"
        );

        // `upload.rs` carries an early `#[cfg(test)] mod` (bone-world slot
        // tests, line 31), so `production_text` would cut the file open at
        // it and hide this fn; the raw source is scanned directly.
        let upload = include_str!("scene_buffer/upload.rs");
        assert!(
            upload.contains("pub fn upload_moved_surface_ids(")
                && upload.contains("moved_surface_ids.len().min(RESTIR_MAX_MOVED_SURFACES as usize)"),
            "the CPU upload must clamp the moved list to the shader's capacity"
        );
    }

    #[test]
    fn restir_only_stores_visible_opaque_surface_reservoirs() {
        let src = include_str!("../../shaders/triangle.frag");
        assert!(src.contains("bool stableTemporalSurface = !isAlphaBlend && !isGlass;"));

        // #7958 — the reservoir write moved into main()'s interlocked section
        // so the compare-and-store is atomic under begin/endInvocationInterlockARB.
        let write = src
            .find("reservoirsCurr[g_rs_pixelIdx] = g_rs_rc;")
            .expect("the current reservoir write must exist");
        assert_eq!(
            src.matches("reservoirsCurr[g_rs_pixelIdx] = g_rs_rc;").count(),
            1,
            "all current-frame reservoir writes must remain behind the ownership gate"
        );
        // The write is in main(), after shade_fragment() publishes the claim data.
        let main_start = src.find("void main() {").expect("main must exist");
        assert!(main_start < write, "the write must be in main()");
        // The interlock wraps the claim+store.
        assert!(src.contains("beginInvocationInterlockARB();"));
        assert!(src.contains("endInvocationInterlockARB();"));
        let interlock_start = src.find("beginInvocationInterlockARB();").expect("interlock must exist");
        let interlock_end = src.find("endInvocationInterlockARB();").expect("interlock must end");
        assert!(interlock_start < write && write < interlock_end,
                "the write must be inside the interlock section");
        let gate_body = &src[main_start..write];
        assert!(gate_body.contains("atomicMin(reservoirClaim[g_rs_pixelIdx], g_rs_claimKey)"));
        assert_eq!(
            gate_body.matches('{').count() - gate_body.matches('}').count(),
            3,
            "the write must remain nested inside main(), the interlock, and the winning-claim gate"
        );

        let substrate_start = src
            .find("bool substrateValid = false;")
            .expect("the decal substrate path must exist");
        let substrate_end = src[substrate_start..]
            .find("// ── ReSTIR-DI spatial reuse")
            .map(|offset| substrate_start + offset)
            .expect("the substrate path must end before spatial reuse");
        let substrate = &src[substrate_start..substrate_end];
        assert!(substrate.contains("if (useTemporal && isAlphaBlend && !isGlass"));
        assert!(substrate.contains("reservoirsPrev[uint(prevFrag.y) * scrW + uint(prevFrag.x)]"));
        assert!(!substrate.contains("reservoirsCurr["));
    }

    #[test]
    fn raw_restir_views_bypass_portal_and_thick_glass_early_returns() {
        let src = include_str!("../../shaders/triangle.frag");
        assert!(src.contains("bool viewRestirRaw = viewRestirHistory || viewRestirLight;"));
        assert!(src.contains("if (isWindow && reflectionGlassRayEnabled && !viewRestirRaw)"));
        assert!(src.contains(
            "bool glassIORAllowed = isGlass && !isThinGlass\n        && reflectionGlassRayEnabled && !isWindow && !viewRestirRaw;"
        ));

        let portal = src
            .find("if (isWindow && reflectionGlassRayEnabled && !viewRestirRaw)")
            .expect("window portal path must be bypassed for raw ReSTIR views");
        let thick_glass = src
            .find("bool glassIORAllowed = isGlass && !isThinGlass")
            .expect("thick-glass IOR path must be bypassed for raw ReSTIR views");
        let history_view = src
            .find("if (viewRestirHistory)")
            .expect("raw ReSTIR history view must remain at the finalized output");
        assert!(portal < history_view && thick_glass < history_view);

        // ReSTIR debug views are triangle-fragment diagnostics; water and
        // composite shaders have no corresponding late raw-view branch.
        for sibling in [
            include_str!("../../shaders/water.frag"),
            include_str!("../../shaders/composite.frag"),
        ] {
            assert!(!sibling.contains("RENDER_DEBUG_RESTIR_HISTORY"));
            assert!(!sibling.contains("RENDER_DEBUG_RESTIR_LIGHT"));
        }
    }

    /// #5617 — the numbers behind those names. The shader reads them from the
    /// generated header, so the values are pinned here (not as literals in
    /// `triangle.frag`) and the header must carry every one; a retune is one
    /// edit in `shader_constants_data.rs` plus this pin. The half-float
    /// integer-exact ceiling for the history length is a compile-time assert
    /// beside the constants.
    #[test]
    fn restir_direct_light_ema_constants_come_from_the_generated_header() {
        use crate::shader_constants::{
            RESTIR_ALPHA_FLOOR_MOVER_TAINTED, RESTIR_ALPHA_FLOOR_MOVING, RESTIR_ALPHA_FLOOR_PARKED,
            RESTIR_HISTORY_CAP_MOVING, RESTIR_HISTORY_CAP_PARKED, render_shader_constants_header,
        };
        // #5369: deep enough that the standing MC speckle sits under one
        // perceivable level; the moving tail stays responsive.
        assert_eq!(RESTIR_HISTORY_CAP_PARKED, 1024.0);
        assert_eq!(RESTIR_HISTORY_CAP_MOVING, 16.0);
        assert_eq!(RESTIR_ALPHA_FLOOR_PARKED, 0.002);
        assert_eq!(RESTIR_ALPHA_FLOOR_MOVING, 0.1);
        assert_eq!(RESTIR_ALPHA_FLOOR_MOVER_TAINTED, 0.3);
        let header = render_shader_constants_header();
        for define in [
            "#define RESTIR_HISTORY_CAP_PARKED 1024.0\n",
            "#define RESTIR_HISTORY_CAP_MOVING 16.0\n",
            "#define RESTIR_ALPHA_FLOOR_PARKED 0.002\n",
            "#define RESTIR_ALPHA_FLOOR_MOVING 0.1\n",
            "#define RESTIR_ALPHA_FLOOR_MOVER_TAINTED 0.3\n",
            "#define HISTORY_MODE_PARKED 1.0\n",
            "#define HISTORY_MODE_SCENE_STATIC 2.0\n",
        ] {
            assert!(header.contains(define), "generated header lacks {define:?}");
        }
        // No bare copy of the numbers may creep back into the shader's
        // EMA/guard sites.
        let src = include_str!("../../shaders/triangle.frag");
        assert!(
            !src.contains("? 1024.0 : 16.0") && !src.contains("clamp(rpHistLen, 0.0, 1024.0)"),
            "triangle.frag must name the ReSTIR history caps"
        );
    }

    /// #4940 (REN-D2-2026-09-27-01) — the fresh stream enumerates each
    /// shadow-casting light once. The scale after the loop must sit between
    /// the stream and the reuse combines, so every reused reservoir combines
    /// against the corrected fresh weight.
    #[test]
    fn fresh_enumeration_is_weighted_by_candidate_count() {
        let src = include_str!("../../shaders/triangle.frag");
        let stream = src.find("restirM += 1.0;").expect("fresh stream");
        let scale = src.find("restirWSum *= restirM;").expect("#4940 scale");
        let temporal = src.find("float wPrev = rp.W * rpPHat * mPrev;").expect("temporal combine");
        let finalize = src
            .find("restirW = min(restirWSum / (restirM * restirPHat), reservoirWClamp);")
            .expect("finalize");
        assert!(stream < scale && scale < temporal && temporal < finalize);
    }

    #[test]
    fn fresh_and_reused_lights_share_the_receiver_target() {
        let src = include_str!("../../shaders/triangle.frag");
        for required in [
            "float sourceRadius = lights[index].params.y;",
            "score *= 1.0 + min(diskFraction, 1.0);",
            "return max(score, 1e-6);",
            "float w_i = restirTarget(i, fullRadiance, fragWorldPos);",
            "float rpPHat = restirTarget(rpLightIndex, rpFull, fragWorldPos);",
            "float rnPHat = restirTarget(rnLightIndex, rnFull, fragWorldPos);",
            "restirM > 0.0 && restirPHat > 0.0",
            "const float RESERVOIR_W_CLAMP = 64.0;",
        ] {
            assert!(src.contains(required), "missing ReSTIR contract: {required}");
        }
    }

    // #8193 — enumerate every possible winner for an unoccluded grey
    // receiver. History represents a previous enumeration of the same
    // cluster, with its own selection probabilities and clamped W.
    #[test]
    fn point_light_energy_survives_distance_and_reuse() {
        let target = |radiance: f32, radius: f32, distance: f32| {
            let fraction = radius * radius / (distance * distance).max(0.001);
            (radiance * (1.0 + fraction.min(1.0))).max(1e-6)
        };
        let check = |lights: &[(f32, f32, f32)]| {
            let m = lights.len() as f32;
            let truth: f32 = lights.iter().map(|l| l.0).sum();
            let sum: f32 = lights.iter().map(|&(r, a, d)| target(r, a, d)).sum();
            let mut fresh = 0.0;
            let mut reused = 0.0;
            for &(radiance, radius, distance) in lights {
                let p = target(radiance, radius, distance);
                let w = (sum / p).min(64.0);
                fresh += p / sum * w * radiance;

                // Conditional on this history winner, combine it with the
                // fresh stream and average over all final selections.
                let incoming = w * p * m;
                let total = sum * m + incoming;
                let contribution = |weight: f32, score: f32, r: f32| {
                    weight / total * (total / (2.0 * m * score)).min(64.0) * r
                };
                let mut conditional = contribution(incoming, p, radiance);
                for &(r, a, d) in lights {
                    let score = target(r, a, d);
                    conditional += contribution(score * m, score, r);
                }
                reused += p / sum * conditional;
            }
            for estimate in [fresh, reused] {
                assert!((estimate - truth).abs() <= truth * 1e-5, "{estimate} vs {truth}");
            }
        };
        for distance in [1.0, 200.0, 2000.0, 20_000.0] {
            check(&[(0.01, 10.0, distance)]);
        }
        check(&[(1e-7, 0.0, 200.0)]);
        check(&[(0.01, 10.0, 2000.0), (0.02, 30.0, 12.0), (0.01, 0.0, 200.0)]);
    }

    /// CPU mirror of the fresh stream + finalize: streaming WRS over the
    /// enumerated lights (selection ∝ pHat), then `W = wSum·M / (M·pHat_y)`.
    /// Returns the exact expectation of `rad_y · W` over the selection.
    fn fresh_estimate(rads: &[[f32; 3]], count_factor: bool) -> [f32; 3] {
        let luma = |c: [f32; 3]| 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
        let p_hat: Vec<f32> = rads.iter().map(|&r| luma(r).max(1e-6)).collect();
        let w_sum: f32 = p_hat.iter().sum();
        let m = rads.len() as f32;
        let scaled = if count_factor { w_sum * m } else { w_sum };
        let mut expected = [0.0f32; 3];
        for (y, rad) in rads.iter().enumerate() {
            let probability = p_hat[y] / w_sum;
            let w = scaled / (m * p_hat[y]);
            for c in 0..3 {
                expected[c] += probability * rad[c] * w;
            }
        }
        expected
    }

    #[test]
    fn fresh_estimator_expectation_is_the_sum_of_light_radiance() {
        for rads in [
            vec![[1.0, 1.0, 1.0], [1.0, 1.0, 1.0]],
            vec![[2.0, 0.5, 0.1], [0.3, 0.3, 0.9], [5.0, 4.0, 3.0]],
            vec![[0.7, 0.2, 0.1]],
        ] {
            let truth = rads.iter().fold([0.0f32; 3], |acc, r| {
                [acc[0] + r[0], acc[1] + r[1], acc[2] + r[2]]
            });
            let got = fresh_estimate(&rads, true);
            for c in 0..3 {
                assert!(
                    (got[c] - truth[c]).abs() <= 1e-4 * truth[c].max(1.0),
                    "E[rad·W] must equal Σ rad ({rads:?}): {got:?} vs {truth:?}"
                );
            }
            // Fixture sanity: without the count factor the estimate is the
            // mean — exactly the defect, and invisible with one light.
            let biased = fresh_estimate(&rads, false);
            let n = rads.len() as f32;
            for c in 0..3 {
                assert!((biased[c] - truth[c] / n).abs() <= 1e-4 * truth[c].max(1.0));
            }
        }
    }

    /// #4942 (REN-D7-2026-09-27-01) — the accumulator filters the shadow
    /// RATIO and rescales by the current frame's unshadowed sum, so the
    /// light's own intensity animation passes through undelayed.
    #[test]
    fn direct_history_accumulates_a_shadow_ratio_not_radiance() {
        let src = include_str!("../../shaders/triangle.frag");
        // #5192 — the unshadowed sum accumulates the recombined FULL
        // radiance (reflection + transmission halves).
        assert!(src.contains("restirUnshadowedSum += fullRadiance;"));
        assert!(src.contains("frameContribution / max(restirUnshadowedSum, vec3(1e-6))"));
        assert!(src.contains("accum = mix(prevAccum, ratioFrame, alpha);"));
        assert!(
            src.contains("Lo += restirUnshadowedSum * accum;"),
            "the pixel is shaded by the accumulated ratio times THIS frame's unshadowed sum"
        );
        assert!(
            !src.contains("accum = mix(prevAccum, frameContribution, alpha);"),
            "accumulating the shaded colour low-pass filters light flicker (#4942)"
        );

        // Mirror: a 12 Hz flicker at 60 fps under a constant 50 % shadow,
        // parked at the live deep tail. The shaded result must track
        // intensity × 0.5 every frame; the retired colour EMA flattened the
        // flicker to a few % of its amplitude.
        let alpha = parked_steady_state_alpha();
        let visibility = 0.5f32;
        let (mut ratio, mut colour) = (visibility, visibility);
        let mut colour_swing = (f32::MAX, f32::MIN);
        for frame in 0..600 {
            let intensity = 1.0 + 0.5 * (frame as f32 * std::f32::consts::TAU / 5.0).sin();
            let shaded = intensity * visibility; // this frame's rad·W·V
            ratio += (shaded / intensity - ratio) * alpha;
            colour += (shaded - colour) * alpha;
            assert!((intensity * ratio - shaded).abs() < 1e-4);
            if frame > 300 {
                colour_swing = (colour_swing.0.min(colour), colour_swing.1.max(colour));
            }
        }
        assert!(
            colour_swing.1 - colour_swing.0 < 0.05,
            "fixture sanity: the colour EMA really did flatten the flicker"
        );
    }

    /// #5020 — the #4942 ratio is ONE Σrad·V / Σrad for the whole
    /// cluster, not Heitz's per-light ratio, so it passes animation through
    /// exactly only when every streamed light shares one visibility. This
    /// pins the documented limit with two lights: A visible and flickering,
    /// B equally bright and fully occluded. The shader comment at
    /// `restirUnshadowedSum` states the same numbers; a per-light history
    /// would change both.
    #[test]
    fn mixed_visibility_clusters_keep_a_documented_ratio_lag() {
        let src = include_str!("../../shaders/triangle.frag");
        assert!(
            src.contains("#5020 — the ratio is one")
                && src.contains("~48 % of a 12 Hz flicker's amplitude"),
            "the shader must state the mixed-visibility limit, not claim flicker is always undelayed"
        );

        // Mirror of the finalize, on the estimator's expectation
        // (E[rad·W·V] = Σ rad_i·V_i): 12 Hz at 60 fps, parked at the live
        // deep tail (#5567: the fixture used to hard-code the retired
        // α = 0.025, 13× faster than the shader's α).
        let alpha = parked_steady_state_alpha();
        let shade = |lights: &[(f32, f32)], ratio: &mut f32| {
            let unshadowed: f32 = lights.iter().map(|(rad, _)| rad).sum();
            let frame: f32 = lights.iter().map(|(rad, vis)| rad * vis).sum();
            *ratio += (frame / unshadowed - *ratio) * alpha;
            (unshadowed * *ratio, frame)
        };
        let flicker = |frame: u32| 1.0 + 0.5 * (frame as f32 * std::f32::consts::TAU / 5.0).sin();
        let swing = |(lo, hi): (f32, f32)| hi - lo;
        let widen = |(lo, hi): (f32, f32), v: f32| (lo.min(v), hi.max(v));

        // Shared visibility: both lights half shadowed — passes through exactly.
        let mut ratio = 0.5;
        for frame in 0..600 {
            let (out, truth) = shade(&[(flicker(frame), 0.5), (1.0, 0.5)], &mut ratio);
            assert!((out - truth).abs() < 1e-4, "shared visibility must not lag");
        }

        // Mixed visibility: A visible, B occluded — the ratio lags.
        let mut ratio = 0.5;
        let (mut out_range, mut truth_range) = ((f32::MAX, f32::MIN), (f32::MAX, f32::MIN));
        for frame in 0..600 {
            let (out, truth) = shade(&[(flicker(frame), 1.0), (1.0, 0.0)], &mut ratio);
            if frame > 300 {
                out_range = widen(out_range, out);
                truth_range = widen(truth_range, truth);
            }
        }
        let passed = swing(out_range) / swing(truth_range);
        assert!(
            (0.40..0.56).contains(&passed),
            "mixed-visibility flicker passes ~48 % of its amplitude, got {passed}"
        );

        // A switched off beside occluded B: truth is 0, the ratio fades
        // geometrically from 0.5 — a phantom 50 % contribution from the
        // occluded neighbour. Mode 3 keeps the deep tail through the switch
        // (the rig key is intensity-blind), so the half-life is set by the
        // parked floor: ln ½ / ln(1 − 0.002) ≈ 346 frames (~6 s at 60 fps).
        // The shader comment at `restirUnshadowedSum` states the same.
        let mut ratio = 0.5;
        let mut half_life = None;
        for frame in 1..=2000u32 {
            let (out, truth) = shade(&[(0.0, 1.0), (1.0, 0.0)], &mut ratio);
            assert_eq!(truth, 0.0);
            if out <= 0.25 {
                half_life = Some(frame);
                break;
            }
        }
        let half_life = half_life.expect("the phantom contribution never halved");
        let analytic = (0.5f32.ln() / (1.0 - alpha).ln()).ceil() as u32;
        assert!(
            half_life.abs_diff(analytic) <= 1,
            "fade half-life {half_life} frames vs analytic {analytic}"
        );
        assert!(
            (330..=360).contains(&half_life),
            "the shader documents a ~346-frame half-life; got {half_life} — \
             a parked-floor retune must update the `restirUnshadowedSum` comment"
        );
        assert!(
            src.contains("~346-frame half-life"),
            "the shader comment must state the switched-off fade half-life"
        );
    }

    /// The parked direct-light EMA's steady-state blend weight, mirroring
    /// the finalize's `max(1.0 / histLen, alphaFloor)` at `histLen` = the
    /// parked cap. Read from the generated-header constants, never retyped.
    fn parked_steady_state_alpha() -> f32 {
        use crate::shader_constants::{RESTIR_ALPHA_FLOOR_PARKED, RESTIR_HISTORY_CAP_PARKED};
        (1.0 / RESTIR_HISTORY_CAP_PARKED).max(RESTIR_ALPHA_FLOOR_PARKED)
    }

    #[test]
    fn spatial_reuse_requires_same_surface_depth_and_normal() {
        let src = include_str!("../../shaders/triangle.frag");
        let reservoir = include_str!("../../shaders/include/reservoir.glsl");
        assert!(reservoir.contains("float histLenAndDepth;"));
        assert!(
            src.contains("rnSurfaceId == surfaceId")
                && src.contains("spatialDepthCompatible")
                && src.contains("dot(geomN, nGeomN) >= RESTIR_SURFACE_NORMAL_COS"),
            "spatial reservoir reuse must not cross stable receiver, depth, or normal edges"
        );
        assert!(
            src.contains("packHalf2x16(vec2(")
                && src.contains("floatBitsToUint(rn.histLenAndDepth)"),
            "depth compatibility must stay inside the existing 36-byte reservoir stride"
        );
    }

    #[test]
    fn authored_non_shadow_lights_keep_structural_restir_visibility() {
        let src = include_str!("../../shaders/triangle.frag");
        let lighting = include_str!("../../shaders/include/lighting.glsl");
        let common = include_str!("../../shaders/include/shadow_common.glsl");
        assert!(
            src.contains("bool needsVisibility = visibilityMaskNeedsTrace(")
                && src.contains("if (!useRestir || !needsVisibility)")
                // #2554 — the `&& shadowFade > 0.01` clause this used to pin
                // was removed from the streaming gate. It was incidental to
                // this test's subject (structural visibility for
                // no-prop-shadow LIGH sources); gating the stream on the
                // distance fade is what zeroed those lights outright past
                // SHADOW_FADE_END. See `restir_far_field_converges_to_
                // unshadowed_radiance` for the pin that now owns the fade.
                && src.contains("if (directShadowRayEnabled && needsVisibility)"),
            "no-prop-shadow LIGH sources must retain structural ReSTIR visibility"
        );
        assert!(
            src.contains("visibilityMaskNeedsTrace(lights[rpLightIndex].params.z)")
                && src.contains("visibilityMaskNeedsTrace(lights[rnLightIndex].params.z)")
                && src.contains("visibilityMaskNeedsTrace(lights[restirY].params.z)")
                && src.contains("traceLightTransmittance("),
            "temporal, spatial, and final ReSTIR stages must preserve structural selections"
        );
        assert!(
            common.contains("uint visibilityOpaqueMask(")
                && common.contains("VISIBILITY_MASK_ALL_OPAQUE")
                && lighting.contains("vec3 traceLightTransmittance("),
            "direct-light visibility must preserve the explicit layer mask"
        );
    }

    /// #2554 / FNV-D3-01 — `shadowFade` must fade the SHADOW term, never the
    /// light itself.
    ///
    /// Lights that need visibility contribute nothing to `Lo` under ReSTIR
    /// (`if (!useRestir || !needsVisibility)`), so the reservoir estimate is
    /// their entire direct term. Pre-fix, both the streaming gate and the
    /// finalize scale keyed on `shadowFade`, so past `SHADOW_FADE_END` the
    /// estimate went to zero and every FNV light — including the sun, since
    /// `render/lights.rs` never emits `SHADOW_POLICY_NONE` — blacked out
    /// beyond ~171 m.
    ///
    /// The invariant: `shadowFade == 0` ⇒ direct light == the unshadowed BRDF
    /// value. That holds iff (a) the reservoir keeps streaming at any
    /// distance, and (b) the fade is applied to the visibility factor via
    /// `mix(vec3(1.0), transmissionFrame, shadowFade)` rather than as a bare
    /// multiply on the contribution. This is the same semantics the retired
    /// legacy-WRS arm implements by scaling only its shadow subtraction.
    #[test]
    fn restir_far_field_converges_to_unshadowed_radiance() {
        let src = include_str!("../../shaders/triangle.frag");

        // (a) Neither the stream nor its temporal/spatial reuse may be gated
        //     on the distance fade — a dead reservoir cannot carry the term.
        assert!(
            !src.contains("needsVisibility && shadowFade > 0.01")
                && !src.contains("useTemporal && shadowFade > 0.01")
                && !src.contains("useSpatial && shadowFade > 0.01"),
            "reservoir streaming/reuse must not be gated on shadowFade — that \
             is what zeroed distant lights instead of fading their shadows"
        );

        // (b) The fade lands on the visibility factor, and the finalize is a
        //     plain rad·W·V product with no residual `* shadowFade`.
        assert!(
            src.contains("visibility = mix(vec3(1.0), transmissionFrame, shadowFade);"),
            "shadowFade must interpolate visibility toward fully-lit, so the \
             far-field estimate converges to the unshadowed BRDF value"
        );
        assert!(
            // #5192/#5249 — the finalize shades the reflection half with
            // the shared traced visibility and the transmission half with
            // its own own-instance-skipping visibility, whose fade is
            // already folded into `transmissionVisibility` via the same
            // mix-toward-fully-lit form above; at visibility == 1 the sum
            // is the full unshadowed rad·W.
            src.contains("frameContribution = rad * restirW * visibility")
                && src.contains("+ restirSelectedTransmission * restirW * transmissionVisibility;"),
            "the ReSTIR finalize must not re-apply shadowFade to the whole \
             contribution — that fades the light, not the shadow"
        );
        assert!(
            src.contains("transmissionVisibility = mix(vec3(1.0),"),
            "the transmission half's fade must interpolate its own visibility \
             toward fully lit, exactly like the reflection half's (#5249)"
        );
        assert!(
            !src.contains("rad * restirW * transmissionFrame * shadowFade"),
            "the pre-#2554 finalize form must not return"
        );

        // The shadow RAYS stay fade-gated: skipping them at range is the
        // intended perf saving, and is what makes the default visibility of
        // 1.0 load-bearing rather than merely defensive.
        assert!(
            src.contains("vec3 visibility = vec3(1.0);")
                && src.contains("if (shadowFade > 0.01) {"),
            "shadow rays must still be skipped past the fade, defaulting \
             visibility to fully lit"
        );

        // The legacy-WRS arm is the reference semantics being matched here,
        // not an independent re-derivation (issue's SIBLING check).
        assert!(
            src.contains("Lo - shadowable * W * (vec3(1.0) - transmission) * shadowFade"),
            "legacy-WRS reference semantics (fade applied only to the shadow \
             subtraction) must remain present as the comparison point"
        );
    }

    /// Ping-pong: curr/prev are always different slots (else temporal
    /// history aliases the write). #2771 — asserted against the general
    /// previous-slot form the accessor now uses, so this stays meaningful
    /// if `MAX_FRAMES_IN_FLIGHT` is ever raised past 2.
    #[test]
    fn ping_pong_slots_differ() {
        const {
            assert!(MAX_FRAMES_IN_FLIGHT >= 2);
        }
        for f in 0..MAX_FRAMES_IN_FLIGHT {
            assert_ne!(f, (f + MAX_FRAMES_IN_FLIGHT - 1) % MAX_FRAMES_IN_FLIGHT);
        }
    }

    /// PERF-D5-NEW-04 / #1814 — pins the exact per-resolution byte totals
    /// documented in docs/engine/memory-budget.md's "ReSTIR Reservoirs"
    /// section against the live `RESERVOIR_STRIDE` / `MAX_FRAMES_IN_FLIGHT`
    /// constants. If either constant changes, this fails as the nudge to
    /// update the doc's table alongside the code (the whole point of the
    /// fix — the doc had silently drifted out of existence before #1814).
    /// #6250 — the stride grew 32 → 36 B (the reservoir's recorded blocker
    /// surface ID); figures below are the reservoir region only, matching
    /// `byte_size`.
    #[test]
    fn byte_size_matches_documented_memory_budget_figures() {
        // (width, height, expected per-slot MB, expected 2-FIF total MB)
        // MB here is decimal (bytes / 1_000_000), matching every other
        // entry in memory-budget.md.
        let cases = [
            (1920u32, 1080u32, 74.6, 149.3),
            (2560, 1440, 132.7, 265.4),
            (3840, 2160, 298.6, 597.2),
        ];
        for (w, h, expected_per_slot_mb, expected_total_mb) in cases {
            let per_slot = ReservoirBuffers::byte_size(w, h) as f64 / 1_000_000.0;
            let total = per_slot * MAX_FRAMES_IN_FLIGHT as f64;
            assert!(
                (per_slot - expected_per_slot_mb).abs() < 0.1,
                "{w}x{h}: per-slot {per_slot:.1} MB != documented {expected_per_slot_mb} MB"
            );
            assert!(
                (total - expected_total_mb).abs() < 0.1,
                "{w}x{h}: total {total:.1} MB != documented {expected_total_mb} MB"
            );
        }
    }

    /// #7968 — the VRAM rough-budget table's ReSTIR row kept 44 B/px for
    /// weeks after #6250 moved the formula section to 48, and that row feeds
    /// the page's estimated totals. Both places state
    /// `RESERVOIR_BYTES_PER_PIXEL_PER_SLOT`, and the row's 1080p / 4K figures
    /// are its two-slot sum in whole decimal MB.
    #[test]
    fn memory_budget_summary_row_bills_the_live_bytes_per_pixel() {
        const DOC: &str = include_str!("../../../../docs/engine/memory-budget.md");
        let bpp = RESERVOIR_BYTES_PER_PIXEL_PER_SLOT;
        let row = DOC
            .lines()
            .find(|l| l.starts_with("| ReSTIR reservoirs"))
            .expect("memory-budget.md's VRAM rough budget has a ReSTIR row");
        let mb = |w: u64, h: u64| (w * h * bpp * MAX_FRAMES_IN_FLIGHT as u64) as f64 / 1.0e6;
        for needle in [
            format!("{bpp} B/px"),
            format!("~{:.0} MB (1080p)", mb(1920, 1080)),
            format!("~{:.0} MB (4K)", mb(3840, 2160)),
        ] {
            assert!(
                row.contains(&needle),
                "memory-budget.md's ReSTIR budget row lacks `{needle}`: {row}"
            );
        }
        assert!(
            DOC.contains(&format!("= **{bpp} B/px**")),
            "memory-budget.md's ReSTIR formula section no longer states {bpp} B/px"
        );
    }
}
