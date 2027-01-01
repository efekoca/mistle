//! HLSL translated from the WGSL sources at build time, one module per entry point, with
//! optional build-time precompiled SM 5.0 DXBC bytecode.

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stage {
    Compute,
    Vertex,
    Fragment,
}

impl Stage {
    /// Shader Model 5.0 FXC target profile for this stage.
    pub const fn profile(self) -> &'static str {
        match self {
            Self::Compute => "cs_5_0",
            Self::Vertex => "vs_5_0",
            Self::Fragment => "ps_5_0",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegisterClass {
    Cbv,
    Srv,
    Uav,
    Sampler,
}

impl RegisterClass {
    pub const fn prefix(self) -> char {
        match self {
            Self::Cbv => 'b',
            Self::Srv => 't',
            Self::Uav => 'u',
            Self::Sampler => 's',
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Binding {
    pub group: u32,
    pub binding: u32,
    pub class: RegisterClass,
    pub register: u32,
}

#[derive(Clone, Copy, Debug)]
pub struct EntryPoint {
    pub wgsl_name: &'static str,
    pub stage: Stage,
    pub hlsl_name: &'static str,
    pub source: &'static str,
    pub precompiled: Option<&'static [u8]>,
    pub bindings: &'static [Binding],
}

include!(concat!(env!("OUT_DIR"), "/shaders.rs"));

/// Looks up a build-time translated entry point by its WGSL function name.
pub fn entry_point(wgsl_name: &str) -> Option<&'static EntryPoint> {
    ENTRY_POINTS.iter().find(|ep| ep.wgsl_name == wgsl_name)
}

#[cfg(windows)]
mod sys {
    use std::ffi::CString;

    use windows::Win32::Graphics::Direct3D::Fxc::{D3DCOMPILE_OPTIMIZATION_LEVEL3, D3DCompile};
    use windows::Win32::Graphics::Direct3D::{ID3DBlob, ID3DInclude};
    use windows::core::PCSTR;

    use super::EntryPoint;

    pub(super) fn compile(entry: &EntryPoint) -> Result<Vec<u8>, String> {
        let source_name = CString::new(entry.wgsl_name)
            .map_err(|e| format!("invalid source name {}: {e}", entry.wgsl_name))?;
        let ep_name = CString::new(entry.hlsl_name)
            .map_err(|e| format!("invalid entry point {}: {e}", entry.hlsl_name))?;
        let target = CString::new(entry.stage.profile())
            .map_err(|e| format!("invalid target {}: {e}", entry.stage.profile()))?;

        let mut code: Option<ID3DBlob> = None;
        let mut errors: Option<ID3DBlob> = None;

        // SAFETY: `entry.source` is valid for its length and all C strings are NUL-terminated.
        let result = unsafe {
            D3DCompile(
                entry.source.as_ptr().cast(),
                entry.source.len(),
                PCSTR::from_raw(source_name.as_ptr().cast()),
                None,
                None::<&ID3DInclude>,
                PCSTR::from_raw(ep_name.as_ptr().cast()),
                PCSTR::from_raw(target.as_ptr().cast()),
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code,
                Some(&mut errors),
            )
        };

        if let Err(err) = result {
            let text = errors.as_ref().map(blob_text).unwrap_or_default();
            if text.is_empty() {
                return Err(format!(
                    "D3DCompile failed for {} ({}): {err}",
                    entry.wgsl_name,
                    entry.stage.profile()
                ));
            }
            return Err(format!(
                "D3DCompile failed for {} ({}): {text}",
                entry.wgsl_name,
                entry.stage.profile()
            ));
        }

        let blob =
            code.ok_or_else(|| format!("D3DCompile returned no bytecode for {}", entry.wgsl_name))?;
        Ok(blob_bytes(&blob).to_vec())
    }

    fn blob_bytes(blob: &ID3DBlob) -> &[u8] {
        // SAFETY: D3DCompile guarantees `GetBufferPointer` is valid for `GetBufferSize` bytes
        // for the lifetime of the blob.
        unsafe {
            let len = blob.GetBufferSize();
            if len == 0 {
                return &[];
            }
            std::slice::from_raw_parts(blob.GetBufferPointer().cast::<u8>(), len)
        }
    }

    fn blob_text(blob: &ID3DBlob) -> String {
        let bytes = blob_bytes(blob);
        let trimmed = bytes.strip_suffix(&[0]).unwrap_or(bytes);
        String::from_utf8_lossy(trimmed).trim().to_owned()
    }
}

/// Returns build-time precompiled SM 5.0 DXBC bytecode when available, falling back to
/// runtime FXC compilation via `D3DCompile`.
#[cfg(windows)]
pub fn compile(entry: &EntryPoint) -> Result<Vec<u8>, String> {
    if let Some(bytes) = entry.precompiled {
        return Ok(bytes.to_vec());
    }
    sys::compile(entry)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    /// Every entry point referenced by `crates/platform-mac/src/snow.rs` and its submodules.
    const MAC_ENTRY_POINTS: &[(&str, Stage)] = &[
        // Core snow compute and drawing
        ("init", Stage::Compute),
        ("update", Stage::Compute),
        ("relax", Stage::Compute),
        ("gather", Stage::Compute),
        ("press_boot", Stage::Compute),
        ("press_paw", Stage::Compute),
        ("snow_vs", Stage::Vertex),
        ("snow_fs", Stage::Fragment),
        ("ball_vs", Stage::Vertex),
        ("ball_fs", Stage::Fragment),
        ("flake_vs", Stage::Vertex),
        ("flake_fs", Stage::Fragment),
        // Plow and granular snow
        ("plow_step", Stage::Compute),
        ("plow_snow_vs", Stage::Vertex),
        ("plow_snow_fs", Stage::Fragment),
        ("plow_vs", Stage::Vertex),
        ("plow_fs", Stage::Fragment),
        // Characters, objects and star path
        ("visitor_vs", Stage::Vertex),
        ("visitor_fs", Stage::Fragment),
        ("visitor_layer_vs", Stage::Vertex),
        ("visitor_layer_fs", Stage::Fragment),
        ("cat_vs", Stage::Vertex),
        ("cat_fs", Stage::Fragment),
        ("cat_ball_fs", Stage::Fragment),
        ("path_vs", Stage::Vertex),
        ("path_fs", Stage::Fragment),
        ("tree_vs", Stage::Vertex),
        ("tree_fs", Stage::Fragment),
        ("cozy_box_fs", Stage::Fragment),
        ("snowman_vs", Stage::Vertex),
        ("snowman_fs", Stage::Fragment),
        // Wallpaper motion
        ("aurora_vs", Stage::Vertex),
        ("aurora_fs", Stage::Fragment),
        ("air_vs", Stage::Vertex),
        ("air_fs", Stage::Fragment),
        ("cozy_vs", Stage::Vertex),
        ("cozy_fs", Stage::Fragment),
        ("water_detail_vs", Stage::Vertex),
        ("water_detail_fs", Stage::Fragment),
        ("snow_detail_vs", Stage::Vertex),
        ("snow_detail_fs", Stage::Fragment),
        ("skein_vs", Stage::Vertex),
        ("skein_fs", Stage::Fragment),
        ("deposit_shatter", Stage::Compute),
        ("shatter_clump_vs", Stage::Vertex),
        ("shatter_clump_fs", Stage::Fragment),
        ("shatter_powder_vs", Stage::Vertex),
        ("shatter_powder_fs", Stage::Fragment),
        ("shatter_acc_vs", Stage::Vertex),
        ("shatter_acc_fs", Stage::Fragment),
    ];

    fn parse_declared_registers(hlsl: &str) -> Vec<(RegisterClass, u32)> {
        let mut found = Vec::new();
        let mut rest = hlsl;
        while let Some(idx) = rest.find("register(") {
            let after = &rest[idx + "register(".len()..];
            let end = after.find(')').expect("unterminated register(...)");
            let spec = after[..end].trim();
            assert!(
                !spec.contains(','),
                "register({spec}) contains register space syntax unsupported in SM 5.0"
            );
            let mut chars = spec.chars();
            let prefix = chars.next().expect("empty register spec");
            let class = match prefix {
                'b' => RegisterClass::Cbv,
                't' => RegisterClass::Srv,
                'u' => RegisterClass::Uav,
                's' => RegisterClass::Sampler,
                other => panic!("unexpected register class {other:?} in register({spec})"),
            };
            let register: u32 = chars
                .as_str()
                .parse()
                .unwrap_or_else(|_| panic!("invalid register index in register({spec})"));
            found.push((class, register));
            rest = &after[end + 1..];
        }
        found
    }

    #[test]
    fn every_mac_entry_point_is_translated_with_matching_stage() {
        use effects_render::cat::model::Pen;
        let mut expected = MAC_ENTRY_POINTS.to_vec();
        for pen in Pen::ALL {
            let nib = pen.nib();
            expected.push((nib.vertex, Stage::Vertex));
            if let Some(fragment) = nib.fragment {
                expected.push((fragment, Stage::Fragment));
            }
        }
        expected.sort_by_key(|&(name, _)| name);
        expected.dedup();
        for &(name, stage) in &expected {
            let ep = entry_point(name).unwrap_or_else(|| panic!("missing entry point {name}"));
            assert_eq!(ep.stage, stage, "stage mismatch for {name}");
            assert!(!ep.hlsl_name.is_empty(), "empty HLSL name for {name}");
            assert!(!ep.source.is_empty(), "empty HLSL source for {name}");
        }
        assert_eq!(
            ENTRY_POINTS.len(),
            expected.len(),
            "unexpected extra or missing entry points"
        );
        assert!(entry_point("no_such_entry_point").is_none());
    }

    #[test]
    fn binding_tables_match_declared_hlsl_registers_and_sm5_limits() {
        for ep in ENTRY_POINTS {
            let declared = parse_declared_registers(ep.source);
            let table: Vec<(RegisterClass, u32)> =
                ep.bindings.iter().map(|b| (b.class, b.register)).collect();

            // Register indices must be unique per class within an entry point.
            let mut seen = BTreeSet::new();
            for &(class, reg) in &table {
                assert!(
                    seen.insert((class.prefix(), reg)),
                    "duplicate register {}{reg} in {}",
                    class.prefix(),
                    ep.wgsl_name
                );
                let limit = match class {
                    RegisterClass::Cbv => 14,
                    RegisterClass::Srv => 128,
                    RegisterClass::Uav => 8,
                    RegisterClass::Sampler => 16,
                };
                assert!(
                    reg < limit,
                    "register {}{reg} exceeds SM 5.0 limit ({limit}) in {}",
                    class.prefix(),
                    ep.wgsl_name
                );
            }

            let mut declared_sorted = declared.clone();
            declared_sorted.sort_by_key(|&(c, r)| (c.prefix(), r));
            let mut table_sorted = table.clone();
            table_sorted.sort_by_key(|&(c, r)| (c.prefix(), r));
            assert_eq!(
                declared_sorted, table_sorted,
                "declared HLSL registers differ from binding table for {}",
                ep.wgsl_name
            );
        }
    }

    #[test]
    fn vertex_and_fragment_shaders_have_no_uavs_atomics_or_rw_resources() {
        // Feature level 11_0 allows no VS UAVs and at most 8 PS+OM UAVs.
        const FL_11_0_PS_UAV_LIMIT: usize = 8;

        for ep in ENTRY_POINTS {
            let uavs = ep
                .bindings
                .iter()
                .filter(|b| b.class == RegisterClass::Uav)
                .count();
            match ep.stage {
                Stage::Vertex => {
                    assert_eq!(uavs, 0, "vertex shader {} uses a UAV", ep.wgsl_name);
                }
                Stage::Fragment => {
                    assert!(
                        uavs <= FL_11_0_PS_UAV_LIMIT,
                        "fragment shader {} exceeds FL 11_0 UAV limit ({uavs} > {FL_11_0_PS_UAV_LIMIT})",
                        ep.wgsl_name
                    );
                }
                Stage::Compute => continue,
            }
            assert!(
                !ep.source.contains("Interlocked"),
                "graphics shader {} contains Interlocked intrinsic",
                ep.wgsl_name
            );
            for rw in [
                "RWByteAddressBuffer",
                "RWStructuredBuffer",
                "RWTexture",
                "RWBuffer",
            ] {
                assert!(
                    !ep.source.contains(rw),
                    "graphics shader {} declares unused RW resource {rw}",
                    ep.wgsl_name
                );
            }
        }
    }

    #[test]
    fn generated_hlsl_contains_no_sm51_constructs() {
        for ep in ENTRY_POINTS {
            for forbidden in [
                ", space",
                "nagaSamplerHeap",
                "nagaComparisonSamplerHeap",
                "SamplerIndexArray",
                "ConstantBuffer<",
            ] {
                assert!(
                    !ep.source.contains(forbidden),
                    "entry point {} contains non-SM5.0 construct {forbidden:?}",
                    ep.wgsl_name
                );
            }
        }
    }

    #[test]
    fn layout_constants_match_rust_and_sm5_limits() {
        const {
            assert!(PARAMS_WGSL_BYTES == size_of::<effects_render::Params>());
            assert!(PARAMS_WGSL_BYTES.is_multiple_of(16));
            assert!(PLOW_SCRATCH_BYTES > 0);
            assert!(PLOW_SCRATCH_BYTES <= 32_768);
        }
    }

    #[test]
    fn generated_hlsl_uses_srgb_color_constants() {
        let cases: &[(&str, &[&str], &[&str])] = &[
            (
                "snow_fs",
                &[
                    "float3(0.7220048, 0.82336456, 0.9643466)",
                    "float3(0.017750598, 0.03042057, 0.06314459)",
                    "float3(0.34400958, 0.5467291, 0.7847622)",
                ],
                &[
                    "float3(0.74, 0.82, 0.95)",
                    "float3(0.02, 0.03, 0.06)",
                    "float3(0.38, 0.54, 0.76)",
                ],
            ),
            (
                "ball_fs",
                &[
                    "float3(0.7220048, 0.82336456, 0.9643466)",
                    "float3(0.017750598, 0.03042057, 0.06314459)",
                    "float3(0.52300715, 0.67504686, 0.859063)",
                ],
                &[
                    "float3(0.74, 0.82, 0.95)",
                    "float3(0.02, 0.03, 0.06)",
                    "float3(0.55, 0.67, 0.84)",
                ],
            ),
            (
                "shatter_clump_fs",
                &["float3(0.28300717, 0.43504682, 0.5861148)"],
                &["float3(0.31, 0.43, 0.57)"],
            ),
            (
                "flake_fs",
                &["float3(0.9336009, 0.97431546, 1.0)"],
                &["float3(0.941, 0.973, 1.0)"],
            ),
            (
                "plow_snow_fs",
                &["float3(0.56625897, 0.75630856, 0.9506349)"],
                &["float3(0.6, 0.75, 0.93)", "float3(0.60, 0.75, 0.93)"],
            ),
            (
                "cat_fs",
                &["float3(0.4513396, 0.21357277, 0.02237235)"],
                &["float3(0.4, 0.22, 0.04)", "float3(0.40, 0.22, 0.04)"],
            ),
            (
                "path_fs",
                &[
                    // star-gate.wgsl converted hex constants (u32 decimal in Naga HLSL)
                    "gate_ice = 1047536u;", // 0x0ffbf0
                    "530245u",              // 0x081745 (from 0x0c1742)
                    "65494u",               // 0x00ffd6 (from 0x72ffd8)
                    "44287u",               // 0x00acff (from 0x2ca9f8)
                    "16760146u",            // 0xffbd52 (from 0xffc066)
                    // star-path.wgsl converted hex constants (all 6)
                    "16363871u", // 0xf9b15f (from 0xeeb46d)
                    "16771764u", // 0xffeab4 (from 0xffebba)
                    "16767895u", // 0xffdb97 (from 0xffdda0)
                    "9306106u",  // 0x8dfffa (from 0xaafff9)
                    "15727615u", // 0xeffbff (from 0xf1fbff)
                    "9486571u",  // 0x90c0eb (from 0x9abfe7)
                ],
                &[
                    // Unconverted Display P3 hex values must not appear in path_fs
                    "7665647u",  // 0x74f7ef
                    "792386u",   // 0x0c1742
                    "7536600u",  // 0x72ffd8
                    "2927096u",  // 0x2ca9f8
                    "16760934u", // 0xffc066
                    "15643757u", // 0xeeb46d
                    "16772026u", // 0xffebba
                    "16768416u", // 0xffdda0
                    "11206649u", // 0xaafff9
                    "15858687u", // 0xf1fbff
                    "10141671u", // 0x9abfe7
                ],
            ),
            (
                "aurora_fs",
                &[
                    "float3(1.0, 0.81124943, 0.4432804)",
                    "float3(0.5115783, 1.0, 0.8290456)",
                    "float3(0.0, 1.0, 0.65000767)",
                    "float3(0.14184627, 0.79146254, 1.0)",
                ],
                &[
                    "float3(1.0, 0.82, 0.5)",
                    "float3(1.0, 0.82, 0.50)",
                    "float3(0.64, 1.0, 0.84)",
                    "float3(0.4, 1.0, 0.68)",
                    "float3(0.40, 1.0, 0.68)",
                    "float3(0.38, 0.78, 1.0)",
                ],
            ),
            (
                "cozy_fs",
                &[
                    "float3(0.8657403, 0.9424137, 1.0)",
                    "float3(1.0, 0.65110326, 0.20405707)",
                    "float3(1.0, 0.91643095, 0.600065)",
                    "float3(1.0, 0.7262925, 0.26595044)",
                    "float3(1.0, 0.9478201, 0.70184636)",
                ],
                &[
                    "float3(0.88, 0.94, 1.0)",
                    "float3(1.0, 0.67, 0.31)",
                    "float3(1.0, 0.92, 0.64)",
                    "float3(1.0, 0.74, 0.36)",
                    "float3(1.0, 0.95, 0.73)",
                ],
            ),
            (
                "snow_detail_fs",
                &[
                    "float3(0.5618632, 0.8270681, 1.0)",
                    "float3(0.87322176, 0.96279776, 1.0)",
                    "float3(1.0, 0.8006754, 0.0)",
                    "float3(1.0, 0.9687112, 0.48015767)",
                    "float3(0.8832329, 0.9727992, 1.0)",
                ],
                &[
                    "float3(0.62, 0.82, 1.0)",
                    "float3(0.89, 0.96, 1.0)",
                    "float3(1.0, 0.81, 0.2)",
                    "float3(1.0, 0.81, 0.20)",
                    "float3(1.0, 0.97, 0.55)",
                    "float3(0.9, 0.97, 1.0)",
                    "float3(0.90, 0.97, 1.0)",
                ],
            ),
            (
                "water_detail_fs",
                &[
                    "float3(1.0, 0.8744693, 0.48376244)",
                    "float3(0.6468993, 0.8968624, 1.0)",
                ],
                &[
                    "float3(1.0, 0.88, 0.54)",
                    "float3(0.7, 0.89, 1.0)",
                    "float3(0.70, 0.89, 1.0)",
                ],
            ),
        ];

        for &(name, expected_srgb, forbidden_p3) in cases {
            let ep = entry_point(name).unwrap_or_else(|| panic!("missing entry point {name}"));
            for &needle in expected_srgb {
                assert!(
                    ep.source.contains(needle),
                    "{name} HLSL missing converted sRGB constant `{needle}`"
                );
            }
            for &needle in forbidden_p3 {
                assert!(
                    !ep.source.contains(needle),
                    "{name} HLSL still contains unconverted Display P3 constant `{needle}`"
                );
            }
        }
    }

    #[test]
    fn embedded_color_atlases_satisfy_premultiplied_srgb_invariant() {
        use std::path::Path;

        use effects_render::atlas::{
            self, PLOW_SIZE, SNOWMAN_SIZE, STAR_FIR_SIZE, TREE_SIZE, VISITOR_SIZE,
        };

        let star_fir_embedded: &[u8] =
            include_bytes!(concat!(env!("OUT_DIR"), "/star-fir.deflate"));
        let atlases: [(&str, &[u8], [usize; 2]); 5] = [
            (
                "tree",
                include_bytes!(concat!(env!("OUT_DIR"), "/tree.deflate")),
                TREE_SIZE,
            ),
            (
                "plow",
                include_bytes!(concat!(env!("OUT_DIR"), "/plow.deflate")),
                PLOW_SIZE,
            ),
            (
                "visitor",
                include_bytes!(concat!(env!("OUT_DIR"), "/visitor.deflate")),
                VISITOR_SIZE,
            ),
            (
                "snowman",
                include_bytes!(concat!(env!("OUT_DIR"), "/snowman.deflate")),
                SNOWMAN_SIZE,
            ),
            ("star-fir", star_fir_embedded, STAR_FIR_SIZE),
        ];

        for (name, deflated, [width, height]) in atlases {
            let pixels = atlas::decompress(deflated, width * height * 4);
            let mut opaque_or_partial = 0usize;
            for (idx, px) in pixels.chunks_exact(4).enumerate() {
                let a = px[3];
                if a > 0 {
                    opaque_or_partial += 1;
                }
                assert!(
                    px[0] <= a && px[1] <= a && px[2] <= a,
                    "{name} pixel {idx} violates premultiplied invariant: BGRA={px:?}"
                );
            }
            assert!(opaque_or_partial > 0, "{name} atlas has no visible pixels");
        }

        // Confirm `star-fir.deflate` was actually converted from the committed Display P3 asset.
        let p3_path =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/art/baked/star-fir.deflate");
        let p3_deflated = std::fs::read(&p3_path).expect("read committed star-fir.deflate");
        let byte_len = STAR_FIR_SIZE[0] * STAR_FIR_SIZE[1] * 4;
        let p3_pixels = atlas::decompress(&p3_deflated, byte_len);
        let srgb_pixels = atlas::decompress(star_fir_embedded, byte_len);
        let mut color_diffs = 0usize;
        for (idx, (p, s)) in p3_pixels
            .chunks_exact(4)
            .zip(srgb_pixels.chunks_exact(4))
            .enumerate()
        {
            assert_eq!(p[3], s[3], "star-fir alpha changed at pixel {idx}");
            if p[0..3] != s[0..3] {
                color_diffs += 1;
            }
        }
        assert!(
            color_diffs > 0,
            "star-fir.deflate should differ from committed Display P3 asset after sRGB conversion"
        );
    }

    #[cfg(windows)]
    #[test]
    fn every_entry_point_compiles_with_fxc() {
        for ep in ENTRY_POINTS {
            let precompiled = ep
                .precompiled
                .unwrap_or_else(|| panic!("missing precompiled DXBC for {}", ep.wgsl_name));
            assert!(
                precompiled.starts_with(b"DXBC"),
                "invalid precompiled DXBC magic for {}",
                ep.wgsl_name
            );

            let bytecode =
                compile(ep).unwrap_or_else(|e| panic!("compile() failed on {}: {e}", ep.wgsl_name));
            assert_eq!(
                bytecode.as_slice(),
                precompiled,
                "compile() did not return precompiled DXBC for {}",
                ep.wgsl_name
            );

            let runtime = sys::compile(ep)
                .unwrap_or_else(|e| panic!("runtime FXC failed on {}: {e}", ep.wgsl_name));
            assert!(
                runtime.starts_with(b"DXBC"),
                "invalid runtime FXC DXBC magic for {}",
                ep.wgsl_name
            );
        }
    }
}
