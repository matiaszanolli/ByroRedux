//! Response pretty-printing for the debug CLI.

use byroredux_debug_protocol::DebugResponse;
use std::fmt::Write;

/// `println!` into the response text; writing to a `String` cannot fail.
macro_rules! outln {
    ($out:expr, $($arg:tt)*) => {{
        let _ = writeln!($out, $($arg)*);
    }};
}

pub fn print_response(response: &DebugResponse) {
    match response {
        DebugResponse::Error { .. } => eprint!("{}", format_response(response)),
        _ => print!("{}", format_response(response)),
    }
}

/// The text of a response, one line per row: what the REPL prints and the TUI
/// console logs (#7750).
pub fn format_response(response: &DebugResponse) -> String {
    let mut text = String::new();
    let out = &mut text;
    match response {
        DebugResponse::Value { data } => {
            outln!(out, "{}", serde_json::to_string_pretty(data).unwrap());
        }
        response @ DebugResponse::EntityList { .. } => write_entity_list(out, response),
        DebugResponse::ComponentList { components } => {
            for name in components {
                outln!(out, "  {}", name);
            }
            outln!(out, "({} components)", components.len());
        }
        DebugResponse::SystemList { systems } => {
            for (i, name) in systems.iter().enumerate() {
                outln!(out, "  [{}] {}", i, name);
            }
        }
        response @ DebugResponse::Stats { .. } => write_stats(out, response),
        DebugResponse::ScreenshotSaved { path } => {
            outln!(out, "Screenshot saved: {}", path);
        }
        DebugResponse::Ok => {
            outln!(out, "OK");
        }
        DebugResponse::Pong => {
            outln!(out, "pong");
        }
        response @ DebugResponse::Hierarchy { .. } => write_hierarchy(out, response),
        response @ DebugResponse::SkinnedMesh { .. } => write_skinned_mesh(out, response),
        response @ DebugResponse::Inspect { .. } => write_inspect(out, response),
        response @ DebugResponse::Metrics(..) => write_metrics(out, response),
        response @ DebugResponse::GameProfiles { .. } => write_game_profiles(out, response),
        DebugResponse::Error { message } => {
            outln!(out, "Error: {}", message);
        }
    }
    text
}

fn write_entity_list(out: &mut String, response: &DebugResponse) {
    let DebugResponse::EntityList { entities } = response else {
        return;
    };
    if entities.is_empty() {
        outln!(out, "(no entities)");
        return;
    }
    for e in entities {
        match &e.name {
            Some(name) => outln!(out, "  Entity {} \"{}\"", e.id, name),
            None => outln!(out, "  Entity {}", e.id),
        }
    }
    outln!(out, "({} entities)", entities.len());
}

fn write_stats(out: &mut String, response: &DebugResponse) {
    let DebugResponse::Stats {
        fps,
        avg_fps,
        frame_time_ms,
        entity_count,
        mesh_count,
        texture_count,
        meshes_in_use,
        textures_in_use,
        draw_command_count,
        batch_count,
        indirect_call_count,
    } = response
    else {
        return;
    };
    // #637 / FNV-D5-02 — show registry-wide AND scene-scoped
    // counts for meshes / textures so a leak that holds the
    // last reference past cell unload is visible as
    // `<registry>` larger than `<in_use>`.
    // #1258 / PERF-D3-NEW-03 — three-stage draw pipeline
    // (commands → batches → GPU calls) so the real cost
    // number is visible, not just the input to the batcher.
    outln!(
        out,
        "FPS: {:.1} (avg {:.1}) | Frame: {:.2}ms | Entities: {} | \
         Meshes: {}/{} | Textures: {}/{} | Draws: {} cmds → {} batches → {} GPU calls",
        fps,
        avg_fps,
        frame_time_ms,
        entity_count,
        mesh_count,
        meshes_in_use,
        texture_count,
        textures_in_use,
        draw_command_count,
        batch_count,
        indirect_call_count
    );
}

fn write_hierarchy(out: &mut String, response: &DebugResponse) {
    let DebugResponse::Hierarchy { nodes } = response else {
        return;
    };
    if nodes.is_empty() {
        outln!(out, "(empty hierarchy)");
        return;
    }
    outln!(
        out,
        "{:>5} {:>5} {:>6} {:>30} {:>30} {:>5}  name",
        "depth",
        "id",
        "parent",
        "GT.t",
        "local.t",
        "flags"
    );
    for n in nodes {
        let fmt_t = |t: &Option<[f32; 3]>| -> String {
            t.map_or("                             ?".into(), |v| {
                format!("({:8.1},{:8.1},{:8.1})", v[0], v[1], v[2])
            })
        };
        let mut flags = String::new();
        if n.has_skinned_mesh {
            flags.push('S');
        }
        if n.has_mesh_handle {
            flags.push('M');
        }
        let parent = n.parent.map_or("·".to_string(), |p| p.to_string());
        let indent = "  ".repeat(n.depth as usize);
        let name = n.name.as_deref().unwrap_or("");
        outln!(
            out,
            "{:>5} {:>5} {:>6} {:>30} {:>30} {:>5}  {}{}",
            n.depth,
            n.id,
            parent,
            fmt_t(&n.gt_translation),
            fmt_t(&n.local_translation),
            flags,
            indent,
            name,
        );
    }
    outln!(out, "({} nodes)", nodes.len());
}

fn write_skinned_mesh(out: &mut String, response: &DebugResponse) {
    let DebugResponse::SkinnedMesh {
        skeleton_root,
        bones,
        bone_names,
        bind_inverses,
        global_skin_transform: _,
        bone_world_matrices,
        palette,
    } = response
    else {
        return;
    };
    outln!(out, "skeleton_root: {:?}", skeleton_root);
    outln!(
        out,
        "{} bones (col 1 bind.t · col 2 world.t · col 3 palette.t · ✗ = identity):",
        bones.len()
    );
    // Column 4x4 matrix translation lives at indices 12/13/14.
    let t_of = |m: &[f32; 16]| (m[12], m[13], m[14]);
    let is_identity = |m: &[f32; 16]| {
        (m[0] - 1.0).abs() < 1e-5
            && (m[5] - 1.0).abs() < 1e-5
            && (m[10] - 1.0).abs() < 1e-5
            && (m[15] - 1.0).abs() < 1e-5
            && m[12].abs() < 1e-5
            && m[13].abs() < 1e-5
            && m[14].abs() < 1e-5
    };
    let mut dropouts = 0usize;
    for (i, ((((b, name), bind), world), pal)) in bones
        .iter()
        .zip(bone_names.iter())
        .zip(bind_inverses.iter())
        .zip(bone_world_matrices.iter())
        .zip(palette.iter())
        .enumerate()
    {
        let nm = name.as_deref().unwrap_or("?");
        let bt = t_of(bind);
        let wt = world.map(|m| t_of(&m));
        let pt = t_of(pal);
        let pal_drop = is_identity(pal);
        if pal_drop {
            dropouts += 1;
        }
        let world_str = match wt {
            Some((x, y, z)) => format!("({:>7.2},{:>7.2},{:>7.2})", x, y, z),
            None => "(   none           )".to_string(),
        };
        outln!(
            out,
            "  [{:>3}] entity={:>10} name={:<24} bind=({:>7.2},{:>7.2},{:>7.2}) world={} pal=({:>7.2},{:>7.2},{:>7.2}){}",
            i,
            b.map(|e| e.to_string())
                .unwrap_or_else(|| "None".to_string()),
            format!("{:?}", nm),
            bt.0,
            bt.1,
            bt.2,
            world_str,
            pt.0,
            pt.1,
            pt.2,
            if pal_drop { "  ✗" } else { "" }
        );
    }
    if dropouts > 0 {
        outln!(
            out,
            "({} of {} palette slots are IDENTITY — likely #841 dropout)",
            dropouts,
            bones.len()
        );
    }
}

fn write_inspect(out: &mut String, response: &DebugResponse) {
    let DebugResponse::Inspect {
        entity,
        name,
        components,
    } = response
    else {
        return;
    };
    // Header line: entity id + resolved Name (when present).
    match name {
        Some(n) => outln!(out, "Entity {} \"{}\":", entity, n),
        None => outln!(out, "Entity {}:", entity),
    }
    if components.is_empty() {
        outln!(
            out,
            "  (no registered components present — entity may not exist, or only \
             carries unregistered components)"
        );
        return;
    }
    for (cname, json) in components {
        // serde_json::to_string_pretty produces a JSON-RFC-compliant
        // multi-line form. Re-indent so each component is visually
        // grouped under the type header.
        let pretty = serde_json::to_string_pretty(json).unwrap_or_else(|_| json.to_string());
        let indented = pretty
            .lines()
            .map(|l| format!("    {l}"))
            .collect::<Vec<_>>()
            .join("\n");
        outln!(out, "  {}:", cname);
        outln!(out, "{}", indented);
    }
    outln!(out, "({} components)", components.len());
}

fn write_metrics(out: &mut String, response: &DebugResponse) {
    let DebugResponse::Metrics(payload) = response else {
        return;
    };
    let byroredux_debug_protocol::MetricsPayload {
        sampled_at_secs,

        cpu_pct,
        ram_used_mb,
        ram_total_mb,
        process_ram_mb,
        vram_used_mb,
        vram_reserved_mb,
        vram_budget_mb,
        gpu_busy_pct,
        gpu_memory_busy_pct,
        driver_vram_used_mb,
        driver_vram_total_mb,
        vulkan_heap_used_mb,
        vulkan_heap_budget_mb,
        gpu_pass_ms,
        cpu_pass_ms,
        top_systems_ms,
    } = payload;

    outln!(out, "Metrics (sampled at unix={}):", sampled_at_secs);
    outln!(out, "  CPU: {:.1}% (whole-process)", cpu_pct);
    outln!(
        out,
        "  RAM: {} / {} MB system  |  process RSS: {} MB",
        ram_used_mb,
        ram_total_mb,
        process_ram_mb,
    );
    let vram_label = if *vram_budget_mb > 0 {
        format!("{} MB", vram_budget_mb)
    } else {
        "?".to_string()
    };
    outln!(
        out,
        "  VRAM: {} used / {} reserved / {} budget",
        vram_used_mb,
        vram_reserved_mb,
        vram_label,
    );
    if let (Some(used), Some(budget)) = (vulkan_heap_used_mb, vulkan_heap_budget_mb) {
        outln!(out, "  Vulkan heap: {} / {} MB (live)", used, budget);
    }
    if let (Some(used), Some(total)) = (driver_vram_used_mb, driver_vram_total_mb) {
        outln!(out, "  NVIDIA VRAM: {} / {} MB (driver-wide)", used, total);
    }
    if let Some(busy) = gpu_busy_pct {
        outln!(out, "  GPU busy (NVIDIA): {:.0}%", busy);
    }
    if let Some(busy) = gpu_memory_busy_pct {
        outln!(out, "  GPU memory-controller busy (NVIDIA): {:.0}%", busy);
    }
    if gpu_pass_ms.is_empty() {
        outln!(out, "  GPU passes: (none reported)");
    } else {
        outln!(out, "  GPU passes:");
        for (name, ms) in gpu_pass_ms {
            match ms {
                // #2513 / REN-D20-NEW-03 — a bracket that didn't
                // run this cycle prints "n/a", not an
                // indistinguishable `0.000 ms`.
                Some(ms) => outln!(out, "    {:<20} {:>6.3} ms", name, ms),
                None => outln!(out, "    {:<20} {:>10}", name, "n/a"),
            }
        }
    }
    // #6278 — Phase 8 / Phase 11 breakdowns that the GPU brackets above
    // cannot see: where the CPU frame time goes.
    if !cpu_pass_ms.is_empty() {
        outln!(out, "  CPU passes:");
        for (name, ms) in cpu_pass_ms {
            outln!(out, "    {:<20} {:>6.3} ms", name, ms);
        }
    }
    if !top_systems_ms.is_empty() {
        outln!(out, "  Slowest systems:");
        for (name, ms) in top_systems_ms.iter().take(10) {
            outln!(out, "    {:<32} {:>6.3} ms", name, ms);
        }
    }
}

fn write_game_profiles(out: &mut String, response: &DebugResponse) {
    let DebugResponse::GameProfiles { profiles } = response else {
        return;
    };
    if profiles.is_empty() {
        outln!(out, "(no game profiles configured)");
        return;
    }
    outln!(out, "{} game profile(s):", profiles.len());
    for p in profiles {
        outln!(out, "  [{}] {}", p.key, p.name);
        outln!(out, "    root: {}", p.root);
        outln!(out, "    esm:  {}", p.esm);
        if !p.default_bsas.is_empty() {
            outln!(out, "    bsas: {}", p.default_bsas.join(", "));
        }
        if !p.default_textures_bsas.is_empty() {
            outln!(out, "    txbsas: {}", p.default_textures_bsas.join(", "));
        }
        if !p.sample_cells.is_empty() {
            outln!(out, "    sample cells: {}", p.sample_cells.join(", "));
        }
    }
}

pub fn print_help() {
    println!("byro-dbg — ByroRedux Debug CLI");
    println!();
    println!("Engine state:");
    println!("  stats              Engine stats (FPS, entities, draws)");
    println!("  components         List inspectable component types");
    println!("  systems            List registered ECS systems");
    println!("  entities           List all entities with names");
    println!("  entities(Comp)     List entities with a specific component");
    println!("  help               List every registered console command");
    println!();
    println!("Picked reference + per-entity inspection:");
    println!("  prid <id>          Pick a reference (Bethesda-console style)");
    println!("  prid               Print current selection");
    println!("  inspect [<id>]     Dump every registered component on <id> or picked ref");
    println!("  skin <id>          Dump SkinnedMesh palette + per-bone world (#841 diag)");
    println!();
    println!("Camera control:");
    println!("  cam.where          Print active camera position + yaw/pitch");
    println!("  cam.pos <x> <y> <z>  Teleport to absolute world position");
    println!("  cam.tp [<id>]      Frame an entity (or picked ref) over-the-shoulder");
    println!();
    println!("Renderer telemetry:");
    println!("  ctx.scratch        Per-Vec scratch growth (R6)");
    println!("  skin.coverage      Skinned BLAS coverage — green-bar `coverage: full`");
    println!("  sys.accesses       Scheduler access conflicts (R7 — pre-M27)");
    println!("  mem.frag           GPU memory fragmentation");
    println!();
    println!("Asset diagnostics:");
    println!("  tex.missing        Entities falling back on the magenta checker");
    println!("  tex.loaded         Currently-resident textures + byte size");
    println!("  tex.dump <bsa> <tex> [out.png]  Extract + decode one archive");
    println!("                     texture to PNG (menu sets + font atlases)");
    println!(
        "  mesh.info [id]     MeshHandle / TextureHandle / Material paths (default: prid selection)"
    );
    println!("  mesh.cache         NIF import cache stats");
    println!();
    println!("Capture:");
    println!("  screenshot          Capture screenshot (auto-named)");
    println!("  screenshot <name>  Capture screenshot to screenshots/<name> (bare filename)");
    println!();
    println!("Other:");
    println!("  ping               Check connection");
    println!("  .help              This help");
    println!("  .quit              Exit");
    println!();
    println!("Expression queries (fall through when no command matches):");
    println!("  find(\"name\")       Find entity by name");
    println!("  42.Transform       Get component on entity 42");
    println!("  42.Transform.translation.x   Get a specific field");
    println!("  42.Transform.translation.x = 100.0   Set a field");
    println!();
    println!("See docs/engine/debug-cli.md for the wire protocol, picked-ref");
    println!("workflow, telemetry green-bars, and canonical workflows.");
}
