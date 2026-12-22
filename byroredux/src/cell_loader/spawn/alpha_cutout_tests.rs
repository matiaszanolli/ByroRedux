//! `alpha_cutout`: the alpha test's discarded share of a mesh's surface, from synthetic textures
//! and quads. The real-data pins (the Med-Tek floor, a barrel, a tree canopy) live in
//! `synthesize_trimesh_tests`.

use super::alpha_cutout::{
    alpha_test_can_discard, measure_discarded_surface, SurfaceKey, MAX_DISCARDED_SURFACE,
};
use byroredux_nif::import::{ImportedMaterial, ImportedMesh};

fn put32(bytes: &mut [u8], at: usize, value: u32) {
    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

/// A DDS header (magic + `DDS_HEADER`) for a `width` x `height` single-mip texture.
fn header(width: u32, height: u32) -> Vec<u8> {
    let mut bytes = vec![0u8; 128];
    bytes[0..4].copy_from_slice(b"DDS ");
    put32(&mut bytes, 4, 124);
    put32(&mut bytes, 12, height);
    put32(&mut bytes, 16, width);
    put32(&mut bytes, 76, 32); // DDS_PIXELFORMAT.dwSize
    bytes
}

/// A 32-bit RGBA DDS whose alpha at `(x, y)` is `alpha(x, y)`; colour is mid-grey.
fn rgba_dds(width: u32, height: u32, alpha: impl Fn(u32, u32) -> u8) -> Vec<u8> {
    let mut bytes = header(width, height);
    put32(&mut bytes, 80, 0x41); // DDPF_RGB | DDPF_ALPHAPIXELS
    put32(&mut bytes, 88, 32);
    put32(&mut bytes, 92, 0x0000_00FF);
    put32(&mut bytes, 96, 0x0000_FF00);
    put32(&mut bytes, 100, 0x00FF_0000);
    put32(&mut bytes, 104, 0xFF00_0000);
    for y in 0..height {
        for x in 0..width {
            bytes.extend_from_slice(&[128, 128, 128, alpha(x, y)]);
        }
    }
    bytes
}

/// An 8x4 DXT1 texture: the left block opaque, the right block's four-by-four texels all
/// punch-through transparent (`c0 <= c1`, every index 3).
fn dxt1_half_punch_through() -> Vec<u8> {
    let mut bytes = header(8, 4);
    put32(&mut bytes, 80, 0x4); // DDPF_FOURCC
    bytes[84..88].copy_from_slice(b"DXT1");
    bytes.extend_from_slice(&[0xFF, 0xFF, 0x00, 0x00, 0, 0, 0, 0]); // c0 > c1, index 0
    bytes.extend_from_slice(&[0x00, 0x00, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF, 0xFF]); // c0 <= c1, index 3
    bytes
}

/// The left half of a texture opaque, the right half transparent.
fn left_half_opaque(width: u32, height: u32) -> Vec<u8> {
    rgba_dds(width, height, |x, _| if x < width / 2 { 255 } else { 0 })
}

/// A unit quad in the XY plane, UVs `[u0, v0]` at the origin corner to `[u1, v1]` at the far one.
fn quad(uv0: [f32; 2], uv1: [f32; 2]) -> ImportedMesh {
    ImportedMesh::from_geometry(
        vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 0.0], [0.0, 1.0, 0.0]],
        Vec::new(),
        Vec::new(),
        Vec::new(),
        vec![uv0, [uv1[0], uv0[1]], uv1, [uv0[0], uv1[1]]],
        vec![0, 1, 2, 0, 2, 3],
    )
}

fn tested(threshold: f32, func: u8) -> ImportedMaterial {
    ImportedMaterial {
        alpha_test: true,
        alpha_threshold: threshold,
        alpha_test_func: func,
        mat_alpha: 1.0,
        uv_scale: [1.0, 1.0],
        uv_offset: [0.0, 0.0],
        ..Default::default()
    }
}

fn measure(mesh: &ImportedMesh, material: &ImportedMaterial, dds: &[u8]) -> Option<f32> {
    measure_discarded_surface(mesh, material, dds)
}

/// The Med-Tek floor case: a plate whose texture alpha never fails its test is a body.
#[test]
fn a_surface_the_test_leaves_whole_discards_nothing() {
    let opaque = rgba_dds(8, 8, |_, _| 255);
    let fraction = measure(&quad([0.0, 0.0], [1.0, 1.0]), &tested(0.5, 6), &opaque).unwrap();
    assert_eq!(fraction, 0.0);
    assert!(fraction <= MAX_DISCARDED_SURFACE);
}

/// The measure reads the texels the mesh samples, not the texture: this is why an atlas with
/// padding does not read as a cutout.
#[test]
fn the_measure_follows_the_uvs_across_the_texture() {
    let dds = left_half_opaque(16, 16);
    let material = tested(0.5, 6);

    let whole = measure(&quad([0.0, 0.0], [1.0, 1.0]), &material, &dds).unwrap();
    assert!((0.35..0.65).contains(&whole), "half the surface is transparent, read {whole}");

    assert_eq!(measure(&quad([0.0, 0.0], [0.5, 1.0]), &material, &dds), Some(0.0), "the opaque half");
    assert_eq!(measure(&quad([0.5, 0.0], [1.0, 1.0]), &material, &dds), Some(1.0), "the transparent half");
}

/// NIF UVs are D3D-style and nothing between the importer and the sampler flips V: v = 0 is the
/// first row of the DDS, the top. Pinned because getting it backwards swaps solid and cutout.
#[test]
fn v_zero_is_the_first_row_of_the_texture() {
    let top_opaque = rgba_dds(16, 16, |_, y| if y < 8 { 255 } else { 0 });
    let material = tested(0.5, 6);
    assert_eq!(measure(&quad([0.0, 0.0], [1.0, 0.5]), &material, &top_opaque), Some(0.0), "v in 0..0.5: top rows");
    assert_eq!(measure(&quad([0.0, 0.5], [1.0, 1.0]), &material, &top_opaque), Some(1.0), "v in 0.5..1: bottom rows");
}

/// `triangle.frag` samples `uv * scale + offset` with wrap addressing; so does the measure.
#[test]
fn the_uv_transform_and_wrap_addressing_apply() {
    let dds = left_half_opaque(16, 16);
    let left = quad([0.0, 0.0], [0.5, 1.0]);

    let shifted = ImportedMaterial { uv_offset: [0.5, 0.0], ..tested(0.5, 6) };
    assert_eq!(measure(&left, &shifted, &dds), Some(1.0), "offset slides it onto the transparent half");

    let wrapped = ImportedMaterial { uv_offset: [3.0, -2.0], ..tested(0.5, 6) };
    assert_eq!(measure(&left, &wrapped, &dds), Some(0.0), "whole-number offsets wrap to the same texels");

    let scaled = ImportedMaterial { uv_scale: [0.5, 1.0], ..tested(0.5, 6) };
    assert_eq!(measure(&quad([0.0, 0.0], [1.0, 1.0]), &scaled, &dds), Some(0.0), "scale halves the range");
}

/// The tested value is scaled by the material's alpha: an opaque texture under a translucent
/// material is still discarded. Vertex alpha, which the shader multiplies in too, is left out: on
/// these bodies it is an authored fade (the Med-Tek floor plate's runs 0.18 to 1.0), and counting
/// it would read the plate this rule exists for as a cutout.
#[test]
fn material_alpha_scales_the_tested_value_and_vertex_alpha_does_not() {
    let opaque = rgba_dds(4, 4, |_, _| 255);
    let mesh = quad([0.0, 0.0], [1.0, 1.0]);

    let faint = ImportedMaterial { mat_alpha: 0.4, ..tested(0.5, 6) };
    assert_eq!(measure(&mesh, &faint, &opaque), Some(1.0));

    let mut faded = quad([0.0, 0.0], [1.0, 1.0]);
    faded.colors = vec![[1.0, 1.0, 1.0, 0.18]; 4];
    assert_eq!(measure(&faded, &tested(0.5, 6), &opaque), Some(0.0), "a vertex fade is not coverage");
}

/// A mesh's share is of its *surface*, not its triangles: a large opaque quad beside a small
/// transparent one with the same triangle count is almost all body.
#[test]
fn the_share_is_area_weighted() {
    let positions = vec![
        [0.0, 0.0, 0.0], [10.0, 0.0, 0.0], [10.0, 10.0, 0.0], [0.0, 10.0, 0.0],
        [20.0, 0.0, 0.0], [21.0, 0.0, 0.0], [21.0, 1.0, 0.0], [20.0, 1.0, 0.0],
    ];
    let uvs = vec![
        [0.0, 0.0], [0.4, 0.0], [0.4, 1.0], [0.0, 1.0], // 100 units of the opaque half
        [0.6, 0.0], [1.0, 0.0], [1.0, 1.0], [0.6, 1.0], // 1 unit of the transparent half
    ];
    let mesh = ImportedMesh::from_geometry(
        positions,
        Vec::new(),
        Vec::new(),
        Vec::new(),
        uvs,
        vec![0, 1, 2, 0, 2, 3, 4, 5, 6, 4, 6, 7],
    );
    let fraction = measure(&mesh, &tested(0.5, 6), &left_half_opaque(32, 32)).unwrap();
    assert!(fraction < MAX_DISCARDED_SURFACE, "1 of 101 units is transparent, read {fraction}");
    assert!(fraction > 0.0, "the transparent quad is still sampled");
}

/// `alphaComparePass`: GREATER fails a texel at exactly the threshold, GEQUAL passes it.
#[test]
fn compare_functions_follow_the_shader() {
    let at_threshold = rgba_dds(4, 4, |_, _| 128);
    let mesh = quad([0.0, 0.0], [1.0, 1.0]);
    let threshold = 128.0 / 255.0;
    assert_eq!(measure(&mesh, &tested(threshold, 4), &at_threshold), Some(1.0), "GREATER");
    assert_eq!(measure(&mesh, &tested(threshold, 6), &at_threshold), Some(0.0), "GEQUAL");
    assert_eq!(measure(&mesh, &tested(threshold, 1), &at_threshold), Some(1.0), "LESS");
    assert_eq!(measure(&mesh, &tested(threshold, 3), &at_threshold), Some(0.0), "LESSEQUAL");
    assert_eq!(measure(&mesh, &tested(threshold, 2), &at_threshold), Some(0.0), "EQUAL");
    assert_eq!(measure(&mesh, &tested(threshold, 5), &at_threshold), Some(1.0), "NOTEQUAL");
    assert_eq!(measure(&mesh, &tested(threshold, 7), &at_threshold), Some(1.0), "NEVER");
}

/// 986 FO4 alpha-tested meshes author compare function ALWAYS and 31 a zero threshold: the
/// shader passes every texel, so the flag is inert whatever the texture holds.
#[test]
fn an_inert_alpha_test_discards_nothing_and_needs_no_texture() {
    assert!(!alpha_test_can_discard(&tested(0.5, 0)), "ALWAYS");
    assert!(!alpha_test_can_discard(&tested(0.0, 6)), "zero threshold");
    assert!(alpha_test_can_discard(&tested(0.5, 6)));

    let transparent = rgba_dds(4, 4, |_, _| 0);
    let mesh = quad([0.0, 0.0], [1.0, 1.0]);
    assert_eq!(measure(&mesh, &tested(0.5, 0), &transparent), Some(0.0));
    assert_eq!(measure(&mesh, &tested(0.0, 6), &transparent), Some(0.0));
}

/// BC1 carries alpha only as punch-through; with an alpha test live the shader reads it, so the
/// measure does too (#1653 pins alpha to 1.0 only when the test is off).
#[test]
fn bc1_punch_through_counts_as_transparent() {
    let fraction = measure(&quad([0.0, 0.0], [1.0, 1.0]), &tested(0.5, 6), &dxt1_half_punch_through()).unwrap();
    assert!((0.35..0.65).contains(&fraction), "one of two blocks is cut out, read {fraction}");
}

/// What cannot be measured is `None`, which the gate treats as a cutout.
#[test]
fn an_unmeasurable_mesh_or_texture_reads_none() {
    let dds = rgba_dds(4, 4, |_, _| 255);
    let material = tested(0.5, 6);

    let mut no_uvs = quad([0.0, 0.0], [1.0, 1.0]);
    no_uvs.uvs.clear();
    assert_eq!(measure(&no_uvs, &material, &dds), None, "no UVs");

    let mut no_triangles = quad([0.0, 0.0], [1.0, 1.0]);
    no_triangles.indices.clear();
    assert_eq!(measure(&no_triangles, &material, &dds), None, "no triangles");

    let mut nan_uvs = quad([0.0, 0.0], [1.0, 1.0]);
    nan_uvs.uvs = vec![[f32::NAN, 0.0]; 4];
    assert_eq!(measure(&nan_uvs, &material, &dds), None, "nothing finite to sample");

    assert_eq!(measure(&quad([0.0, 0.0], [1.0, 1.0]), &material, b"not a texture"), None);

    // BC7 (DXGI 98) is not decoded on the CPU.
    let mut bc7 = header(4, 4);
    put32(&mut bc7, 80, 0x4);
    bc7[84..88].copy_from_slice(b"DX10");
    bc7.extend_from_slice(&98u32.to_le_bytes());
    bc7.extend_from_slice(&[0u8; 16 + 16]);
    assert_eq!(measure(&quad([0.0, 0.0], [1.0, 1.0]), &material, &bc7), None);
}

/// One mesh always measures the same: the cache and the spawn must agree run to run.
#[test]
fn a_measurement_is_deterministic() {
    let dds = left_half_opaque(16, 16);
    let mesh = quad([0.0, 0.0], [1.0, 1.0]);
    assert_eq!(measure(&mesh, &tested(0.5, 6), &dds), measure(&mesh, &tested(0.5, 6), &dds));
}

/// A cached measurement is valid for the inputs it was made from only.
#[test]
fn the_surface_key_names_every_input_a_swap_can_change() {
    let base = tested(0.5, 6);
    let key = SurfaceKey::new("textures\\a_d.dds", &base);
    assert_eq!(key, SurfaceKey::new("textures\\a_d.dds", &base));
    assert_ne!(key, SurfaceKey::new("textures\\b_d.dds", &base), "texture swap");
    assert_ne!(key, SurfaceKey::new("textures\\a_d.dds", &tested(0.6, 6)), "threshold");
    assert_ne!(key, SurfaceKey::new("textures\\a_d.dds", &tested(0.5, 4)), "function");
    assert_ne!(key, SurfaceKey::new("textures\\a_d.dds", &ImportedMaterial { mat_alpha: 0.5, ..base.clone() }));
    assert_ne!(key, SurfaceKey::new("textures\\a_d.dds", &ImportedMaterial { uv_offset: [0.5, 0.0], ..base.clone() }));
    assert_ne!(key, SurfaceKey::new("textures\\a_d.dds", &ImportedMaterial { uv_scale: [2.0, 1.0], ..base }));
}

/// Against the shipped data (Fallout 4): the measure puts the Med-Tek floor plates and tree
/// trunks under the 5% line, and the foliage cards and canopies over it. These are the meshes the
/// census (13,033 alpha-rejected meshes over the masters) read at the extremes; the barrel is the
/// one the rule knowingly holds back (it reads about 15%).
///
///   cargo test -p byroredux --bin byroredux fo4_alpha_tested_bodies -- --ignored
#[test]
#[ignore = "needs Fallout 4 game data on disk"]
fn fo4_alpha_tested_bodies_measure_under_the_line_and_cutouts_over_it() {
    use crate::asset_provider::{build_material_provider, build_texture_provider};
    use crate::cell_loader::references::parse_and_import_nif_pub;

    let data = byroredux_plugin::esm::test_paths::fo4_data_dir();
    if !data.join("Fallout4.esm").is_file() {
        byroredux_plugin::esm::test_paths::require_or_skip(&format!("{data:?}"));
        return;
    }
    let mut archives: Vec<String> = std::fs::read_dir(&data)
        .unwrap()
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e.eq_ignore_ascii_case("ba2")))
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    archives.sort();
    let (mut mesh_args, mut texture_args) = (Vec::<String>::new(), Vec::<String>::new());
    for archive in &archives {
        let name = archive.rsplit('/').next().unwrap_or(archive).to_ascii_lowercase();
        if name.contains("materials") {
            mesh_args.extend(["--materials-ba2".into(), archive.clone()]);
        } else if name.contains("textures") {
            texture_args.extend(["--textures-bsa".into(), archive.clone()]);
        } else if ["voice", "sound", "wwise", "shader"].iter().all(|skip| !name.contains(skip)) {
            mesh_args.extend(["--bsa".into(), archive.clone()]);
        }
    }
    let meshes = build_texture_provider(&mesh_args);
    let textures = build_texture_provider(&texture_args);
    let mut materials = build_material_provider(&mesh_args);
    let mut pool = byroredux_core::string::StringPool::new();

    // (model, mesh index, must read at most the line?)
    let census: [(&str, usize, bool); 7] = [
        ("interiors\\hightech\\floors\\hitfloorthrufull01.nif", 0, true),
        ("interiors\\hightech\\floors\\hitfloorsolidtop01.nif", 0, true),
        ("landscape\\trees\\treemapleforest6.nif", 1, true), // the trunk
        ("landscape\\trees\\treemapleforest6.nif", 0, false), // the canopy
        ("dlc03\\landscape\\plants\\treefern01_dlc03.nif", 0, false),
        ("landscape\\rocks\\rockpilel01.nif", 0, false),
        ("setdressing\\metalbarrel\\metalbarrel01.nif", 0, false), // solid, held back at about 15%
    ];
    for (model, index, under) in census {
        let bytes = meshes.extract_mesh(model).unwrap_or_else(|| panic!("{model} missing from the meshes archives"));
        let cached = parse_and_import_nif_pub(&bytes, model, Some(&mut materials), &mut pool, Some(&meshes), &|_| true, false)
            .unwrap_or_else(|| panic!("{model} did not import"));
        let mesh = &cached.meshes[index];
        let diffuse = mesh.material.textures.base_color.and_then(|s| pool.resolve(s)).expect("a diffuse path").to_owned();
        let dds = textures.extract(&diffuse).unwrap_or_else(|| panic!("{diffuse} missing from the textures archives"));
        let fraction = measure_discarded_surface(cached.geometry_source(index), &mesh.material, &dds)
            .unwrap_or_else(|| panic!("{model}[{index}] could not be measured"));
        eprintln!("{model}[{index}]: {:.1}% of the surface discarded ({diffuse})", fraction * 100.0);
        assert!(mesh.material.alpha_test, "{model}[{index}] is not alpha-tested any more");
        assert!(cached.collision_authoring.new_physics > 0, "{model} no longer authors packed collision");
        assert_eq!(
            fraction <= MAX_DISCARDED_SURFACE,
            under,
            "{model}[{index}] reads {:.1}% discarded against the {:.0}% line",
            fraction * 100.0,
            MAX_DISCARDED_SURFACE * 100.0
        );
    }
}
