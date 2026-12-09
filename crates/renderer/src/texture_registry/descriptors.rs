//! The bindless descriptor layer: the set-0 layout and pool builders, the
//! per-slot descriptor writes (immediate, or queued until the slot's fence
//! has signalled), the first-level table writes, and the rebuild of the
//! pool and sets after a swapchain change.

use super::*;

/// One queued `vkUpdateDescriptorSets` payload for a slot whose
/// descriptor set is not currently being recorded. The write is
/// replayed on the slot's next `begin_frame` after its fence
/// signals. See #92.
#[derive(Debug, Clone, Copy)]
pub(super) struct PendingSetWrite {
    pub(super) handle: TextureHandle,
    pub(super) binding: u32,
    pub(super) image_view: vk::ImageView,
    pub(super) sampler: vk::Sampler,
    /// [`Texture::first_level`] of the image behind `image_view`, written
    /// into the slot's first-level table with the descriptor (binding 2).
    pub(super) first_level: u32,
}

/// Build the bindless texture descriptor-set-layout bindings consumed by the
/// raster pipelines. Binding 0 is the ordinary 2D array; binding 1 is the
/// authored environment cubemap array; binding 2 is the per-slot first-level
/// table (`TextureFirstLevels`) that `residentLod` reads to clamp a streamed
/// texture's sampled mip to its resident range (M39, #6629). Pure data — no
/// Vulkan device required — so the
/// `cargo test` reflection check can validate against the
/// include_bytes!'d SPIR-V before the first frame runs. Production
/// `TextureRegistry::new` routes through the same helper so test and
/// runtime can't drift. See #427 / #950.
pub(crate) fn build_bindless_descriptor_bindings(
    max_textures: u32,
) -> [vk::DescriptorSetLayoutBinding<'static>; 3] {
    // FRAGMENT | COMPUTE. The fragment stage is the historical consumer
    // (`triangle.frag`, `water.frag`, `composite.frag`); COMPUTE was added
    // for the SKYAL sky-cubemap bake (`sky_cube.comp`), which samples the
    // WTHR cloud layers and the CLMT sun sprite through `include/sky.glsl`
    // exactly as the background pass does.
    //
    // Stage flags only widen where a descriptor is *visible*; they bind
    // nothing extra and cost nothing. Omitting the stage is accepted by the
    // shader compiler and rejected at pipeline creation
    // (VUID-VkComputePipelineCreateInfo-layout-07988) — validation-layer-only,
    // invisible to `cargo test`.
    let stages = vk::ShaderStageFlags::FRAGMENT | vk::ShaderStageFlags::COMPUTE;
    let sampler_array = |binding| {
        vk::DescriptorSetLayoutBinding::default()
            .binding(binding)
            .descriptor_type(vk::DescriptorType::COMBINED_IMAGE_SAMPLER)
            .descriptor_count(max_textures)
            .stage_flags(stages)
    };
    [
        sampler_array(0),
        sampler_array(1),
        // M39 — the per-slot first-level table (`first_level_tables`).
        crate::vulkan::descriptors::layout_binding(
            FIRST_LEVEL_BINDING,
            vk::DescriptorType::STORAGE_BUFFER,
            stages,
        ),
    ]
}

/// Set 0 binding of the first-level table (`textureFirstLevel[]` in
/// `bindings.glsl`).
pub(super) const FIRST_LEVEL_BINDING: u32 = 2;

/// Binding flags matching [`build_bindless_descriptor_bindings`]. The two
/// sampler arrays are written while earlier frames are in flight, so they are
/// `UPDATE_AFTER_BIND` and `PARTIALLY_BOUND`. The first-level table's
/// descriptor is written once per set, before the set is first bound (`new`,
/// `recreate_descriptor_sets`); only the buffer's contents change afterwards.
/// So it needs neither flag, nor the device feature
/// `descriptorBindingStorageBufferUpdateAfterBind`.
pub(super) const BINDLESS_BINDING_FLAGS: [vk::DescriptorBindingFlags; 3] = [
    vk::DescriptorBindingFlags::from_raw(
        vk::DescriptorBindingFlags::PARTIALLY_BOUND.as_raw()
            | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND.as_raw(),
    ),
    vk::DescriptorBindingFlags::from_raw(
        vk::DescriptorBindingFlags::PARTIALLY_BOUND.as_raw()
            | vk::DescriptorBindingFlags::UPDATE_AFTER_BIND.as_raw(),
    ),
    vk::DescriptorBindingFlags::empty(),
];

/// One frame slot's first-level table: `max_textures` zeroed `u32`s in
/// host-visible memory, so a write lands without a transfer. 128 KiB at the
/// usual 32 767 slots (`docs/engine/memory-budget.md` § Texture Registry).
pub(super) fn create_first_level_table(
    device: &ash::Device,
    allocator: &SharedAllocator,
    max_textures: u32,
) -> Result<GpuBuffer> {
    let size = max_textures as vk::DeviceSize * std::mem::size_of::<u32>() as vk::DeviceSize;
    let mut table = GpuBuffer::create_host_visible(
        device,
        allocator,
        size,
        vk::BufferUsageFlags::STORAGE_BUFFER,
    )
    .context("Failed to create the bindless first-level table")?;
    if let Err(e) = table.write_mapped(device, &vec![0u32; max_textures as usize]) {
        table.destroy(device, allocator);
        return Err(e).context("Failed to zero the bindless first-level table");
    }
    Ok(table)
}

/// Pool sizes for `MAX_FRAMES_IN_FLIGHT` bindless sets: two
/// `max_textures`-sized sampler arrays and one first-level table each. One
/// definition for `new` and `recreate_descriptor_sets`.
pub(super) fn bindless_pool_sizes(max_textures: u32) -> [vk::DescriptorPoolSize; 2] {
    [
        vk::DescriptorPoolSize {
            ty: vk::DescriptorType::COMBINED_IMAGE_SAMPLER,
            descriptor_count: max_textures * 2 * MAX_FRAMES_IN_FLIGHT as u32,
        },
        vk::DescriptorPoolSize {
            ty: vk::DescriptorType::STORAGE_BUFFER,
            descriptor_count: MAX_FRAMES_IN_FLIGHT as u32,
        },
    ]
}

impl TextureRegistry {
    /// Bring queued descriptor writes up to date before they replay: for each
    /// `(handle, binding)` keep only the latest write, and point it at the
    /// view and sampler the handle's entry holds now — the fallback of its
    /// kind when the handle has been released. The pinned cube fallback
    /// written to slot 0 of the cube binding resolves to itself. Nothing
    /// returned names an image that is not live, however many frames the
    /// deferred-destroy ring has advanced since the write was queued.
    pub(super) fn resolve_pending_set_writes(&self, drained: Vec<PendingSetWrite>) -> Vec<PendingSetWrite> {
        let cube_binding = TextureViewKind::Cube.descriptor_binding();
        let live = |handle: TextureHandle| {
            self.textures
                .get(handle as usize)
                .and_then(|entry| entry.texture.as_ref())
        };
        let fallback = |binding: u32| {
            if binding == cube_binding {
                self.cube_fallback_handle.and_then(live)
            } else {
                live(self.fallback_handle)
            }
        };
        let mut seen: HashSet<(TextureHandle, u32)> = HashSet::with_capacity(drained.len());
        let mut resolved = Vec::with_capacity(drained.len());
        for write in drained.into_iter().rev() {
            if !seen.insert((write.handle, write.binding)) {
                continue;
            }
            let texture = if write.handle == 0 && write.binding == cube_binding {
                fallback(cube_binding)
            } else {
                live(write.handle)
                    .filter(|texture| texture.view_kind.descriptor_binding() == write.binding)
                    .or_else(|| fallback(write.binding))
            };
            if let Some(texture) = texture {
                resolved.push(PendingSetWrite {
                    handle: write.handle,
                    binding: write.binding,
                    image_view: texture.image_view,
                    sampler: texture.sampler,
                    first_level: texture.first_level(),
                });
            }
        }
        resolved.reverse();
        resolved
    }

    /// Apply every queued descriptor write for `slot` via a single
    /// `vkUpdateDescriptorSets` batch. Safe to call only when the
    /// caller has waited on `slot`'s fence.
    pub(super) fn flush_pending_set_writes(&mut self, device: &ash::Device, slot: usize) {
        if self.pending_set_writes[slot].is_empty() {
            return;
        }
        // Snapshot the queue so we can drain without holding a borrow
        // on `self.pending_set_writes` while we read `self.bindless_sets`.
        let drained: Vec<PendingSetWrite> = std::mem::take(&mut self.pending_set_writes[slot]);
        // A queued write carries the view that was current when it was
        // queued. That view may have been replaced (a promotion, a demotion)
        // and destroyed since: the deferred-destroy ring ages by frames
        // begun, and this slot is only replayed on its own turn. Replay what
        // each slot entry holds now instead, so no write names a freed view.
        let drained = self.resolve_pending_set_writes(drained);
        if drained.is_empty() {
            return;
        }
        let set = self.bindless_sets[slot];
        // `DescriptorImageInfo` must outlive the `WriteDescriptorSet`
        // referencing it, so we build parallel vectors and index in
        // lockstep.
        let image_infos: Vec<vk::DescriptorImageInfo> = drained
            .iter()
            .map(|w| sampled_image_info(w.sampler, w.image_view))
            .collect();
        let writes: Vec<vk::WriteDescriptorSet> = drained
            .iter()
            .enumerate()
            .map(|(i, w)| {
                write_combined_image_sampler_at(set, w.binding, w.handle, &image_infos[i])
            })
            .collect();
        // SAFETY: caller contract (see doc comment above) guarantees the
        // caller already waited on `slot`'s fence, so no in-flight command
        // buffer references `set` right now; `image_infos` outlives `writes`.
        unsafe {
            device.update_descriptor_sets(&writes, &[]);
        }
        for write in &drained {
            self.write_first_level(device, slot, write.handle, write.binding, write.first_level);
        }
    }

    /// Record `first_level` for `handle` in `slot`'s first-level table, beside
    /// the descriptor write it belongs to. Only the 2D binding has a table
    /// entry: cubemaps are never streamed and the shaders read the table for
    /// `textures[]` only. Callers hold the same idle-slot guarantee the
    /// descriptor write needs; a device-free test registry has no tables.
    fn write_first_level(
        &mut self,
        device: &ash::Device,
        slot: usize,
        handle: TextureHandle,
        binding: u32,
        first_level: u32,
    ) {
        if binding != TextureViewKind::D2.descriptor_binding() {
            return;
        }
        let Some(table) = self.first_level_tables.get_mut(slot) else {
            return;
        };
        let offset = handle as usize * std::mem::size_of::<u32>();
        if let Err(e) = table.write_mapped_at(device, offset, &[first_level]) {
            log::warn!("first-level table write for handle {handle} on slot {slot} failed: {e:#}");
        }
    }

    /// Point binding 2 of each of `sets` at the first-level table of the same
    /// frame slot. Run before any of `sets` is bound: the binding is not
    /// `UPDATE_AFTER_BIND` (see [`BINDLESS_BINDING_FLAGS`]).
    pub(super) fn write_first_level_table_descriptors(
        &self,
        device: &ash::Device,
        sets: &[vk::DescriptorSet],
    ) {
        let infos: Vec<[vk::DescriptorBufferInfo; 1]> = self
            .first_level_tables
            .iter()
            .map(|table| {
                [vk::DescriptorBufferInfo {
                    buffer: table.buffer,
                    offset: 0,
                    range: vk::WHOLE_SIZE,
                }]
            })
            .collect();
        let writes: Vec<vk::WriteDescriptorSet> = sets
            .iter()
            .zip(&infos)
            .map(|(&set, info)| {
                crate::vulkan::descriptors::write_storage_buffer(set, FIRST_LEVEL_BINDING, info)
            })
            .collect();
        // SAFETY: `sets` are freshly allocated and not yet bound by any
        // command buffer (caller contract above); `infos` outlives `writes`.
        unsafe {
            device.update_descriptor_sets(&writes, &[]);
        }
    }

    /// Apply a descriptor write by writing to the current recording
    /// slot immediately and queuing the same payload for every other
    /// slot. The deferred writes fire from `begin_frame` on each slot's
    /// next turn, after the caller has waited on that slot's fence.
    /// See #92.
    ///
    /// `first_level` is [`Texture::first_level`] of the image behind
    /// `image_view`; it lands in the same slot's first-level table at the same
    /// time as the descriptor (M39).
    pub(super) fn apply_descriptor_write(
        &mut self,
        device: &ash::Device,
        handle: TextureHandle,
        binding: u32,
        image_view: vk::ImageView,
        sampler: vk::Sampler,
        first_level: u32,
    ) {
        // #2715 (CONC-D7-UI-01) — the immediate-write fast path is safe
        // ONLY while a completed fence wait has proven `current_slot`
        // idle (see `fence_confirmed_idle_slot`'s doc comment). A caller
        // outside that window — e.g. the UI overlay's texture upload,
        // which runs before its iteration's `draw_frame`/fence-wait —
        // would otherwise write into a slot whose command buffer from the
        // *previous* iteration is still pending, racing a live shader
        // read (`VUID-vkUpdateDescriptorSets-None-03047`). Queue for
        // every slot, `current_slot` included, in that case; the next
        // `begin_frame` flush applies it before that frame records.
        if self.fence_confirmed_idle_slot != Some(self.current_slot) {
            self.record_pending_write_for_all_slots(
                handle,
                binding,
                image_view,
                sampler,
                first_level,
            );
            return;
        }

        // Immediate write on the current slot — safe: a completed fence
        // wait has just proven no submitted command buffer can be reading
        // `bindless_sets[self.current_slot]`.
        let image_info = sampled_image_info(sampler, image_view);
        let write = write_combined_image_sampler_at(
            self.bindless_sets[self.current_slot],
            binding,
            handle,
            &image_info,
        );
        // SAFETY: `self.fence_confirmed_idle_slot == Some(self.current_slot)`
        // (checked above) — a completed fence wait has proven no submitted
        // command buffer can be reading `bindless_sets[self.current_slot]`.
        unsafe {
            device.update_descriptor_sets(&[write], &[]);
        }
        self.write_first_level(device, self.current_slot, handle, binding, first_level);
        self.record_pending_writes_for_other_slots(
            handle,
            binding,
            image_view,
            sampler,
            first_level,
        );
    }

    /// Pure queue bookkeeping: push a pending write onto every slot
    /// except `current_slot`. Split out of `apply_descriptor_write`
    /// so unit tests can exercise the queue mechanics without a real
    /// Vulkan device. See #92.
    pub(super) fn record_pending_writes_for_other_slots(
        &mut self,
        handle: TextureHandle,
        binding: u32,
        image_view: vk::ImageView,
        sampler: vk::Sampler,
        first_level: u32,
    ) {
        for (slot, queue) in self.pending_set_writes.iter_mut().enumerate() {
            if slot == self.current_slot {
                continue;
            }
            queue.push(PendingSetWrite {
                handle,
                binding,
                image_view,
                sampler,
                first_level,
            });
        }
    }

    /// #2715 (CONC-D7-UI-01) — pure queue bookkeeping: push a pending
    /// write onto EVERY slot, `current_slot` included. Used by
    /// `apply_descriptor_write` when `fence_confirmed_idle_slot` doesn't
    /// prove `current_slot` idle, so the immediate-write fast path isn't
    /// safe for it either this call. Split out (mirroring
    /// `record_pending_writes_for_other_slots`) so unit tests can
    /// exercise the queue mechanics without a real Vulkan device.
    pub(super) fn record_pending_write_for_all_slots(
        &mut self,
        handle: TextureHandle,
        binding: u32,
        image_view: vk::ImageView,
        sampler: vk::Sampler,
        first_level: u32,
    ) {
        for queue in &mut self.pending_set_writes {
            queue.push(PendingSetWrite {
                handle,
                binding,
                image_view,
                sampler,
                first_level,
            });
        }
    }

    /// The descriptor write one freshly recreated bindless set needs for
    /// `handle`. #4885 — the decision is split out as pure data so a
    /// device-free test can pin that `texture: None` slots get a fallback
    /// redirect instead of being skipped.
    pub(super) fn slot_rewrite(&self, handle: TextureHandle) -> Option<SlotRewrite> {
        let entry = self.textures.get(handle as usize)?;
        let binding = entry.view_kind.descriptor_binding();
        match entry.texture.as_ref() {
            Some(texture) => Some(SlotRewrite::Live {
                binding,
                view: texture.image_view,
                sampler: texture.sampler,
                first_level: texture.first_level(),
            }),
            None => {
                // Same dimension-matched fallback `drop_released_texture`
                // and `enqueue_dds_for_view` redirect through. `None` only
                // on a registry whose engine-owned cube fallback was never
                // registered (`set_cube_fallback`; a device-free test).
                self.reserved_slot_fallback(entry.view_kind)
            }
        }
    }

    /// Recreate descriptor sets for a new swapchain.
    ///
    /// With bindless textures, the descriptor sets are independent of swapchain
    /// image count, so the count is not a parameter. This method recreates them
    /// to ensure a clean state and re-writes all texture bindings at the new
    /// `mip_lod_bias`.
    ///
    /// #4886 — transactional: the replacement pool and sets are created (the
    /// only fallible steps) BEFORE the old pool is destroyed. Destroy-first
    /// left `self.descriptor_pool` naming a destroyed pool and
    /// `self.bindless_sets` naming freed sets on an allocation failure, and
    /// both re-entry paths destroyed the dead handle again: the #2156
    /// rollback in `set_upscaler_mode` re-enters via `recreate_swapchain` →
    /// here, and a fatal resize failure reaches `TextureRegistry::destroy` —
    /// a third destroy. Now an `Err` return leaves the registry exactly as it
    /// was: old pool and sets still live, re-entry safe, `destroy()` correct.
    pub fn recreate_descriptor_sets(
        &mut self,
        device: &ash::Device,
        mip_lod_bias: f32,
    ) -> Result<()> {
        // Recreate pool + sets (must match new() flags: UPDATE_AFTER_BIND).
        // #4886 — allocate into locals first; `self.descriptor_pool` and
        // `self.bindless_sets` keep naming the live old objects until every
        // fallible step below has succeeded.
        let pool_sizes = bindless_pool_sizes(self.max_textures);
        let pool_info = vk::DescriptorPoolCreateInfo::default()
            .flags(vk::DescriptorPoolCreateFlags::UPDATE_AFTER_BIND)
            .pool_sizes(&pool_sizes)
            .max_sets(MAX_FRAMES_IN_FLIGHT as u32);
        // SAFETY: `device` is live; sizes mirror `new()`'s pool exactly.
        let new_pool = unsafe {
            device
                .create_descriptor_pool(&pool_info, None)
                .context("Failed to recreate bindless texture descriptor pool")?
        };
        let layouts = vec![self.descriptor_set_layout; MAX_FRAMES_IN_FLIGHT];
        let alloc_info = vk::DescriptorSetAllocateInfo::default()
            .descriptor_pool(new_pool)
            .set_layouts(&layouts);
        // SAFETY: `new_pool` was just created above with capacity for
        // exactly `layouts.len()` sets of `descriptor_set_layout`.
        let new_sets = match unsafe { device.allocate_descriptor_sets(&alloc_info) } {
            Ok(sets) => sets,
            Err(e) => {
                // Destroy only the pool THIS call created. The old pool and
                // sets are untouched, so the registry stays usable and the
                // rollback / destroy re-entry paths stay safe (#4886).
                // SAFETY: `new_pool` is the live pool created above; its
                // failed allocation freed no sets.
                unsafe {
                    device.destroy_descriptor_pool(new_pool, None);
                }
                return Err(e)
                    .context("Failed to reallocate bindless texture descriptor sets");
            }
        };

        // #5207 — the replacement samplers are the LAST fallible step, not
        // the first. Created up top they were a local
        // `Option<[vk::Sampler; 4]>` with no Drop and no error-arm consumer,
        // so a pool-creation or set-allocation failure leaked all four
        // handles (and #2156's `set_upscaler_mode` rollback re-enters this
        // function — four more per retry). `create_material_samplers`
        // unwinds its own partial failure; this arm frees the pool+sets it
        // created so the registry is still left exactly as it was.
        let replacement_samplers = if (self.mip_lod_bias - mip_lod_bias).abs() > f32::EPSILON {
            match create_material_samplers(
                device,
                self.max_sampler_anisotropy,
                mip_lod_bias,
            ) {
                Ok(samplers) => Some(samplers),
                Err(e) => {
                    // SAFETY: `new_pool` is the live pool created above;
                    // destroying it implicitly frees `new_sets`, which was
                    // allocated from it and never committed.
                    unsafe {
                        device.destroy_descriptor_pool(new_pool, None);
                    }
                    return Err(e);
                }
            }
        } else {
            None
        };

        // Past the last fallible step — retire the old pool (destroying it
        // implicitly frees the old sets) and commit the replacement.
        // SAFETY: caller contract (swapchain recreation only runs after
        // `device_wait_idle`) guarantees no command buffer is still
        // referencing the old pool's sets.
        unsafe {
            device.destroy_descriptor_pool(self.descriptor_pool, None);
        }
        self.descriptor_pool = new_pool;
        self.bindless_sets = new_sets;
        // M39 — the tables outlive the sets and keep their contents; the
        // fresh sets only need pointing at them. Every slot's level is
        // rewritten below with its descriptor anyway.
        self.write_first_level_table_descriptors(device, &self.bindless_sets);

        if let Some(new_samplers) = replacement_samplers {
            let old_samplers = self.samplers;
            for entry in &mut self.textures {
                if let Some(texture) = entry.texture.as_mut() {
                    let clamp_mode = old_samplers
                        .iter()
                        .position(|&sampler| sampler == texture.sampler)
                        .unwrap_or(3);
                    texture.sampler = new_samplers[clamp_mode];
                }
            }
            self.samplers = new_samplers;
            self.shared_sampler = self.samplers[3];
            self.mip_lod_bias = mip_lod_bias;

            // SAFETY: swapchain recreation waits for device idle before this
            // method and the old descriptor pool (whose sets held these
            // sampler handles) was destroyed above. No live descriptor or
            // command buffer can still reference these handles.
            unsafe {
                for sampler in old_samplers {
                    device.destroy_sampler(sampler, None);
                }
            }
        }

        // Fresh sets have no stale pending writes to replay — the
        // per-slot queue is invalid against the new `VkDescriptorSet`
        // handles so discard it. The re-write loop below writes every
        // live texture directly. See #92.
        for queue in &mut self.pending_set_writes {
            queue.clear();
        }

        // Re-write every texture binding. #4885 — the fresh sets start with
        // EVERY element unwritten, and `texture: None` slots are still
        // sampled by live draws: reserved-but-unflushed slots (a resize
        // during a multi-frame streaming apply — `enqueue_dds_for_view`
        // explicitly writes the fallback "so a draw before the flush samples
        // the checkerboard") and dead handles from a failed flush (#1922),
        // which remain cache-hit targets. `drop_released_texture`'s redirect
        // is one-shot at drop time and the queued writes were just cleared,
        // so the rewrite pass itself must re-point every `None` slot at the
        // dimension-matched fallback. Collect into a Vec first so the
        // `self.textures` immutable borrow doesn't alias
        // `apply_descriptor_write`'s `&mut self`.
        let rewrites: Vec<(TextureHandle, u32, vk::ImageView, vk::Sampler, u32)> =
            (0..self.textures.len() as TextureHandle)
                .filter_map(|handle| match self.slot_rewrite(handle)? {
                    SlotRewrite::Live {
                        binding,
                        view,
                        sampler,
                        first_level,
                    } => Some((handle, binding, view, sampler, first_level)),
                    SlotRewrite::Fallback { binding, source } => {
                        let fallback = self.textures[source as usize].texture.as_ref()?;
                        Some((
                            handle,
                            binding,
                            fallback.image_view,
                            fallback.sampler,
                            fallback.first_level(),
                        ))
                    }
                })
                .collect();
        for (handle, binding, image_view, sampler, first_level) in rewrites {
            self.apply_descriptor_write(device, handle, binding, image_view, sampler, first_level);
        }
        if let Some(cube_fallback_handle) = self.cube_fallback_handle
            && let Some(cube) = self
                .textures
                .get(cube_fallback_handle as usize)
                .and_then(|entry| entry.texture.as_ref())
            {
                let image_view = cube.image_view;
                let sampler = cube.sampler;
                let first_level = cube.first_level();
                self.apply_descriptor_write(device, 0, 1, image_view, sampler, first_level);
            }

        log::info!(
            "TextureRegistry descriptor sets recreated: {} textures (bindless), mip bias {:.3}",
            self.textures.len(),
            self.mip_lod_bias,
        );

        Ok(())
    }

    /// Write a texture's image view + sampler to the bindless array.
    ///
    /// Writes the current recording slot immediately and queues the
    /// same payload on the remaining slots, which flush in their next
    /// `begin_frame` after the caller waits on that slot's fence. See
    /// `apply_descriptor_write` + #92.
    pub(super) fn write_texture_to_all_sets(
        &mut self,
        device: &ash::Device,
        handle: TextureHandle,
        texture: &Texture,
    ) {
        self.write_texture_to_sets_inner(device, handle, texture);
    }

    fn write_texture_to_sets_inner(
        &mut self,
        device: &ash::Device,
        handle: TextureHandle,
        texture: &Texture,
    ) {
        self.apply_descriptor_write(
            device,
            handle,
            texture.view_kind.descriptor_binding(),
            texture.image_view,
            texture.sampler,
            texture.first_level(),
        );
    }
}
