use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Read;
use std::path::Path;

use platform_win::login::STARTUP_TASK_ID;
use platform_win::wallpaper::Library;

struct Element {
    tag: String,
    attrs: BTreeMap<String, String>,
    text: String,
}

fn parse_xml(raw: &str) -> Vec<Element> {
    assert!(raw.starts_with("<?xml version=\"1.0\" encoding=\"utf-8\"?>"));
    let mut xml = String::with_capacity(raw.len());
    let mut s = raw;
    while let Some(start) = s.find("<!--") {
        xml.push_str(&s[..start]);
        let body = &s[start + 4..];
        let end = body.find("-->").expect("unclosed XML comment");
        assert!(!body[..end].contains("--"), "illegal `--` in XML comment");
        s = &body[end + 3..];
    }
    assert!(!s.contains("-->"), "stray XML comment closer");
    xml.push_str(s);

    let mut elements: Vec<Element> = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    let mut cur = xml.as_str();
    while let Some(lt) = cur.find('<') {
        let text = cur[..lt].trim();
        if !text.is_empty()
            && let Some(last) = elements.last_mut()
            && stack.last() == Some(&last.tag)
        {
            last.text.push_str(text);
        }
        let after = &cur[lt + 1..];
        let gt = after.find('>').expect("unclosed XML tag");
        let inner = after[..gt].trim();
        cur = &after[gt + 1..];
        if inner.starts_with('?') {
            assert!(inner.ends_with('?'), "malformed processing instruction");
            continue;
        }
        if let Some(closing) = inner.strip_prefix('/') {
            assert_eq!(stack.pop().as_deref(), Some(closing.trim()));
            continue;
        }
        let self_closing = inner.ends_with('/');
        let body = inner.trim_end_matches('/').trim();
        let split = body.find(char::is_whitespace).unwrap_or(body.len());
        let tag = body[..split].to_owned();
        assert!(!tag.is_empty(), "empty XML tag name");
        let mut attrs = BTreeMap::new();
        let mut attr_s = body[split..].trim();
        while !attr_s.is_empty() {
            let eq = attr_s.find('=').expect("expected `=` in XML attribute");
            let key = attr_s[..eq].trim();
            let after_q = attr_s[eq + 1..]
                .trim_start()
                .strip_prefix('"')
                .expect("expected opening quote");
            let end_q = after_q.find('"').expect("unclosed attribute quote");
            assert!(
                attrs
                    .insert(key.to_owned(), after_q[..end_q].to_owned())
                    .is_none()
            );
            attr_s = after_q[end_q + 1..].trim();
        }
        if !self_closing {
            stack.push(tag.clone());
        }
        elements.push(Element {
            tag,
            attrs,
            text: String::new(),
        });
    }
    assert!(stack.is_empty(), "unclosed XML tags: {stack:?}");
    assert_eq!(elements.first().map(|e| e.tag.as_str()), Some("Package"));
    elements
}

fn png_dims(path: &Path) -> (u32, u32) {
    let bytes = fs::read(path).unwrap_or_else(|e| panic!("missing {}: {e}", path.display()));
    assert!(
        bytes.len() >= 24 && &bytes[..8] == b"\x89PNG\r\n\x1a\n" && &bytes[12..16] == b"IHDR",
        "invalid PNG header in {}",
        path.display()
    );
    (
        u32::from_be_bytes(bytes[16..20].try_into().unwrap()),
        u32::from_be_bytes(bytes[20..24].try_into().unwrap()),
    )
}

#[test]
fn msix_manifest_template_and_logo_assets_are_well_formed_and_consistent() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/windows");
    let raw = fs::read_to_string(root.join("AppxManifest.xml")).expect("read AppxManifest.xml");

    let known: BTreeSet<&str> = [
        "IDENTITY_NAME",
        "PUBLISHER",
        "PUBLISHER_DISPLAY_NAME",
        "VERSION",
        "ARCH",
    ]
    .into_iter()
    .collect();
    let mut seen = BTreeSet::new();
    let mut rest = raw.as_str();
    while let Some(open) = rest.find("{{") {
        assert!(!rest[..open].contains("}}"), "stray closing braces");
        let after = &rest[open + 2..];
        let close = after.find("}}").expect("unclosed placeholder");
        let name = &after[..close];
        assert!(known.contains(name), "unknown placeholder {{{{{name}}}}}");
        seen.insert(name);
        rest = &after[close + 2..];
    }
    assert!(!rest.contains("}}"), "stray closing braces");
    assert_eq!(seen, known);

    let elements = parse_xml(&raw);
    let one = |tag: &str| {
        let found: Vec<_> = elements.iter().filter(|e| e.tag == tag).collect();
        assert_eq!(found.len(), 1, "expected exactly one <{tag}>");
        found[0]
    };

    let id = one("Identity");
    assert_eq!(id.attrs["Name"], "{{IDENTITY_NAME}}");
    assert_eq!(id.attrs["Publisher"], "{{PUBLISHER}}");
    assert_eq!(id.attrs["Version"], "{{VERSION}}");
    assert_eq!(id.attrs["ProcessorArchitecture"], "{{ARCH}}");
    assert_eq!(one("DisplayName").text, "Mistle");
    assert_eq!(
        one("PublisherDisplayName").text,
        "{{PUBLISHER_DISPLAY_NAME}}"
    );

    let parse_ver = |v: &str| -> [u16; 4] {
        v.split('.')
            .map(|p| p.parse().expect("u16 version part"))
            .collect::<Vec<_>>()
            .try_into()
            .expect("4-part MSIX version")
    };
    let tdf = one("TargetDeviceFamily");
    assert_eq!(tdf.attrs["Name"], "Windows.Desktop");
    assert!(parse_ver(&tdf.attrs["MinVersion"]) <= [10, 0, 19045, 0]);
    assert!(parse_ver(&tdf.attrs["MaxVersionTested"]) >= [10, 0, 22621, 0]);
    assert_eq!(one("rescap:Capability").attrs["Name"], "runFullTrust");

    let app = one("Application");
    assert_eq!(app.attrs["Executable"], "Mistle.exe");
    assert_eq!(app.attrs["EntryPoint"], "Windows.FullTrustApplication");

    let ext = one("desktop:Extension");
    assert_eq!(ext.attrs["Category"], "windows.startupTask");
    assert_eq!(ext.attrs["Executable"], "Mistle.exe");
    assert_eq!(ext.attrs["EntryPoint"], "Windows.FullTrustApplication");

    let task = one("desktop:StartupTask");
    assert_eq!(task.attrs["TaskId"], STARTUP_TASK_ID);
    assert_eq!(task.attrs["Enabled"], "false");

    let mut logos = BTreeSet::new();
    for el in &elements {
        if el.tag == "Logo" {
            logos.insert(el.text.as_str());
        }
        for (k, v) in &el.attrs {
            if k.ends_with("Logo") {
                logos.insert(v.as_str());
            }
        }
    }
    assert!(logos.len() >= 3, "expected Store + 44x44 + 150x150 logos");

    let assets = root.join("Assets");
    let expected: &[(&str, &[(&str, u32)])] = &[
        (
            "StoreLogo",
            &[
                ("100", 50),
                ("125", 63),
                ("150", 75),
                ("200", 100),
                ("400", 200),
            ],
        ),
        (
            "Square44x44Logo",
            &[
                ("100", 44),
                ("125", 55),
                ("150", 66),
                ("200", 88),
                ("400", 176),
            ],
        ),
        (
            "Square71x71Logo",
            &[
                ("100", 71),
                ("125", 89),
                ("150", 107),
                ("200", 142),
                ("400", 284),
            ],
        ),
        (
            "Square150x150Logo",
            &[
                ("100", 150),
                ("125", 188),
                ("150", 225),
                ("200", 300),
                ("400", 600),
            ],
        ),
    ];
    for logo in logos {
        let stem = logo
            .strip_prefix(r"Assets\")
            .and_then(|s| s.strip_suffix(".png"))
            .unwrap_or_else(|| panic!("unexpected logo path: {logo}"));
        // Avoid makepri PRI175 duplicates: qualified scale files must not sit beside an unqualified copy.
        assert!(!assets.join(format!("{stem}.png")).exists());
        let (_, scales) = expected
            .iter()
            .find(|(s, _)| *s == stem)
            .unwrap_or_else(|| panic!("unexpected logo stem: {stem}"));
        for &(scale, px) in *scales {
            let file = assets.join(format!("{stem}.scale-{scale}.png"));
            assert_eq!(png_dims(&file), (px, px), "{}", file.display());
        }
    }
    for px in [16u32, 24, 32, 48, 256] {
        for suffix in ["", "_altform-unplated", "_altform-lightunplated"] {
            let file = assets.join(format!("Square44x44Logo.targetsize-{px}{suffix}.png"));
            assert_eq!(png_dims(&file), (px, px), "{}", file.display());
        }
    }
}

#[test]
fn package_script_stages_wallpapers_matching_runtime_layout_and_exporter_default() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ps1 = fs::read_to_string(repo.join("scripts/package-windows.ps1"))
        .expect("read scripts/package-windows.ps1");
    let exporter = fs::read_to_string(repo.join("scripts/export-windows-wallpapers.sh"))
        .expect("read scripts/export-windows-wallpapers.sh");

    let param_start = ps1
        .find("param(")
        .expect("param block in package-windows.ps1");
    let param_end = ps1[param_start..]
        .find("\n)")
        .expect("closing paren of param block");
    let param_block = &ps1[param_start..param_start + param_end];

    assert!(
        param_block.contains(r#"[string]$Wallpapers = "target/windows-wallpapers""#),
        "expected -Wallpapers default in param block:\n{param_block}"
    );
    assert!(
        param_block.contains("[switch]$NoWallpapers"),
        "expected -NoWallpapers switch in param block:\n{param_block}"
    );
    assert!(
        exporter.contains("output=target/windows-wallpapers"),
        "exporter default must match package-windows.ps1 -Wallpapers default"
    );

    let folder_name = Library::default_folder()
        .expect("default wallpaper folder")
        .file_name()
        .and_then(|n| n.to_str())
        .expect("UTF-8 wallpaper folder name")
        .to_owned();
    assert_eq!(folder_name, "Wallpapers");
    assert!(ps1.contains(r#"Join-Path $layout "Mistle.exe""#));
    assert!(ps1.contains(&format!(r#"Join-Path $layout "{folder_name}""#)));

    assert!(ps1.contains("Cannot combine -Wallpapers and -NoWallpapers."));
    assert!(ps1.contains(r"'^(.+)-([0-9]+)x([0-9]+)\.json\z'"));
    assert!(ps1.contains("Get-ValidatedWallpapers"));
}

#[test]
fn package_script_builds_monolithic_resources_pri_without_split_packaging() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ps1 = fs::read_to_string(repo.join("scripts/package-windows.ps1"))
        .expect("read scripts/package-windows.ps1");

    let createconfig = ps1
        .find(r#"Invoke-Checked $makePri @("createconfig""#)
        .expect("makepri createconfig call");
    let makepri_new = ps1
        .find(r#"Invoke-Checked $makePri @("new""#)
        .expect("makepri new call");
    let makeappx_pack = ps1
        .find(r#"Invoke-Checked $makeAppx @("pack""#)
        .expect("makeappx pack call");
    assert!(createconfig < makepri_new && makepri_new < makeappx_pack);

    let between_create_and_new = &ps1[createconfig..makepri_new];
    assert!(
        between_create_and_new.contains("[xml]"),
        "expected XML loading of $priConfig before makepri new"
    );
    assert!(
        between_create_and_new.contains("/resources")
            && between_create_and_new.contains(r#"SelectNodes("packaging")"#)
            && between_create_and_new.contains("RemoveChild("),
        "expected <packaging> removal under <resources> before makepri new"
    );
    assert!(
        between_create_and_new.contains(".Save("),
        "expected modified $priConfig to be saved before makepri new"
    );

    let between_new_and_pack = &ps1[makepri_new..makeappx_pack];
    assert!(
        between_new_and_pack.contains("Get-ChildItem -LiteralPath $layout")
            && between_new_and_pack.contains(r#"-Filter "*.pri""#)
            && between_new_and_pack.contains(r#""resources.pri""#)
            && between_new_and_pack.contains("throw "),
        "expected post-makepri check that only resources.pri exists before makeappx pack"
    );

    // Value-returning PowerShell functions must not call Write-Output, which pollutes their return value.
    let resolve_start = ps1
        .find("function Resolve-PackageVersion")
        .expect("Resolve-PackageVersion function");
    let resolve_end = ps1[resolve_start..]
        .find("\nfunction ")
        .map_or(ps1.len(), |offset| resolve_start + offset);
    assert!(
        !ps1[resolve_start..resolve_end].contains("Write-Output"),
        "Resolve-PackageVersion must not write logs to the output pipeline"
    );
}

fn workflow_job<'a>(yml: &'a str, name: &str) -> &'a str {
    let jobs_start = yml.find("\njobs:\n").expect("jobs section in windows.yml");
    let jobs = &yml[jobs_start..];
    let header = format!("\n  {name}:\n");
    let start = jobs
        .find(&header)
        .unwrap_or_else(|| panic!("missing `{name}` job in windows.yml"));
    let rest = &jobs[start + header.len()..];
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        if line.starts_with("  ")
            && !line.starts_with("   ")
            && !line.trim_start().starts_with('#')
            && line.trim_end().ends_with(':')
        {
            return &rest[..offset];
        }
        offset += line.len();
    }
    rest
}

fn ps1_function_body<'a>(ps1: &'a str, name: &str) -> &'a str {
    let header = format!("function {name} {{");
    let start = ps1
        .find(&header)
        .unwrap_or_else(|| panic!("missing PowerShell function `{name}`"));
    let rest = &ps1[start..];
    let mut offset = 0;
    for line in rest.split_inclusive('\n') {
        offset += line.len();
        if line.trim_end() == "}" {
            return &rest[..offset];
        }
    }
    panic!("unclosed PowerShell function `{name}`");
}

fn strip_ps1_comment_lines(section: &str) -> String {
    section
        .lines()
        .filter(|line| !line.trim_start().starts_with('#'))
        .collect::<Vec<_>>()
        .join("\n")
}

#[test]
fn package_script_builds_and_stages_home_assets_after_makepri() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ps1_path = repo.join("scripts/package-windows.ps1");
    let ps1_bytes = fs::read(&ps1_path).expect("read scripts/package-windows.ps1 bytes");
    assert!(
        !ps1_bytes.starts_with(b"\xef\xbb\xbf"),
        "scripts/package-windows.ps1 must be UTF-8 without BOM"
    );
    let ps1 = String::from_utf8(ps1_bytes)
        .expect("scripts/package-windows.ps1 must be valid UTF-8")
        .replace("\r\n", "\n");

    assert!(ps1.contains("Set-StrictMode -Version Latest"));

    let comment_end = ps1.find("#>").expect("synopsis/description comment block");
    let header_doc = &ps1[..comment_end];
    for documented in [
        r"Helpers\Home.exe",
        r"Helpers\Home\ui\",
        r"Helpers\Home\art\",
    ] {
        assert!(
            header_doc.contains(documented),
            "expected `{documented}` in package-windows.ps1 header comments"
        );
    }

    assert!(
        ps1.contains(
            r#"Invoke-Checked "cargo" @("build", "--locked", "--release", "-p", "agent", "--bin", "agent", "-p", "home-win", "--bin", "home-win", "--target-dir", $targetDir, "--target", $rustTarget)"#
        ),
        "expected release build of both agent and home-win per target"
    );
    assert!(ps1.contains(r#"Join-Path (Join-Path $targetDir $rustTarget) "release""#));
    assert!(ps1.contains(r#""agent.exe""#));
    assert!(ps1.contains(r#""home-win.exe""#));

    let home_ui_fn = ps1_function_body(&ps1, "Get-ValidatedHomeUi");
    assert!(home_ui_fn.contains(r#"Join-Path $Dir "index.html""#));
    assert!(home_ui_fn.contains("@(Get-ChildItem -LiteralPath $Dir -File -Recurse"));

    let home_art_fn = ps1_function_body(&ps1, "Get-ValidatedHomeArt");
    for required in [
        r#""tokens.json""#,
        r#""Tree.png""#,
        r#""Snowman.png""#,
        r#""flakes.svg""#,
        r#""flakes.json""#,
        r#"Join-Path (Join-Path $Dir "ui") "icons""#,
        r#"-Filter "*.svg""#,
        r#"Join-Path (Join-Path $Dir "ui") "png""#,
        r#"-Filter "eolin*.png""#,
    ] {
        assert!(
            home_art_fn.contains(required),
            "Get-ValidatedHomeArt must validate `{required}`"
        );
    }
    assert!(home_art_fn.contains("@(Get-ChildItem -LiteralPath $iconsDir"));
    assert!(home_art_fn.contains("@(Get-ChildItem -LiteralPath $pngDir"));

    // Verify strict staging order: only Assets and AppxManifest.xml exist in $layout when
    // makepri new runs; binaries, Helpers\Home\*, and Wallpapers are staged AFTER makepri new.
    let layout_start = ps1
        .find(r#"$layout = Join-Path $staging "layout-$arch""#)
        .expect("per-arch $layout setup");
    let makepri_new = ps1
        .find(r#"Invoke-Checked $makePri @("new""#)
        .expect("makepri new call");
    let makeappx_pack = ps1
        .find(r#"Invoke-Checked $makeAppx @("pack""#)
        .expect("makeappx pack call");
    assert!(layout_start < makepri_new && makepri_new < makeappx_pack);

    let before_makepri = strip_ps1_comment_lines(&ps1[layout_start..makepri_new]);
    assert!(before_makepri.contains(r#"Join-Path $layout "Assets""#));
    assert!(before_makepri.contains(r#"Join-Path $layout "AppxManifest.xml""#));
    for forbidden_before_pri in [
        "Mistle.exe",
        "Helpers",
        "Home.exe",
        "Wallpapers",
        "$homeUiSet",
        "$homeArtSet",
    ] {
        assert!(
            !before_makepri.contains(forbidden_before_pri),
            "`{forbidden_before_pri}` must not be staged before makepri new"
        );
    }

    let between_new_and_pack = &ps1[makepri_new..makeappx_pack];
    let pri_check = between_new_and_pack
        .find(r#"$priFiles = @(Get-ChildItem -LiteralPath $layout -File -Filter "*.pri""#)
        .expect("post-makepri resources.pri verification");
    let after_pri_check = &between_new_and_pack[pri_check..];
    for expected_after_pri in [
        r#"Join-Path $layout "Mistle.exe""#,
        r#"Join-Path $layout "Helpers""#,
        r#"Join-Path $layoutHelpers "Home.exe""#,
        r#"Join-Path $layoutHelpers "Home""#,
        r#"Join-Path $layoutHome "ui""#,
        r#"Copy-DirectoryContents -SourceDir $homeUiSet.Dir -DestinationDir $layoutHomeUi"#,
        r#"Join-Path $layoutHomeUi "index.html""#,
        r#"Join-Path $layoutHome "art""#,
        r#"Join-Path $layoutHomeArt "ui""#,
        r#"Join-Path $layoutHomeArtUi "icons""#,
        r#"Join-Path $layoutHomeArtUi "png""#,
        r#"$homeArtSet.RootFiles"#,
        r#"$homeArtSet.IconFiles"#,
        r#"$homeArtSet.EolinFiles"#,
        r#"Join-Path $layout "Wallpapers""#,
    ] {
        assert!(
            after_pri_check.contains(expected_after_pri),
            "expected `{expected_after_pri}` to be staged after makepri new and before makeappx pack"
        );
    }

    for fn_name in [
        "Find-SdkTool",
        "Resolve-PackageVersion",
        "Format-Manifest",
        "Get-ValidatedWallpapers",
        "Get-ValidatedHomeUi",
        "Get-ValidatedHomeArt",
        "Copy-DirectoryContents",
    ] {
        let body = ps1_function_body(&ps1, fn_name);
        assert!(
            !body.contains("Write-Output"),
            "helper function `{fn_name}` must not call Write-Output"
        );
    }
}

#[test]
fn home_packaged_ui_and_art_assets_exist_in_repo() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ps1 = fs::read_to_string(repo.join("scripts/package-windows.ps1"))
        .expect("read scripts/package-windows.ps1")
        .replace("\r\n", "\n");

    let home_art_fn = ps1_function_body(&ps1, "Get-ValidatedHomeArt");
    let list_start = home_art_fn
        .find("$rootFileNames = @(")
        .expect("$rootFileNames array in Get-ValidatedHomeArt");
    let after_open = &home_art_fn[list_start + "$rootFileNames = @(".len()..];
    let list_end = after_open
        .find(')')
        .expect("closing paren of $rootFileNames");
    let mut referenced_root_files = BTreeSet::new();
    for line in after_open[..list_end].lines() {
        let trimmed = line.trim().trim_end_matches(',');
        if trimmed.is_empty() {
            continue;
        }
        let name = trimmed
            .strip_prefix('"')
            .and_then(|s| s.strip_suffix('"'))
            .unwrap_or_else(|| panic!("expected quoted filename in $rootFileNames, got: {line}"));
        assert!(
            referenced_root_files.insert(name),
            "duplicate entry `{name}` in $rootFileNames"
        );
    }

    let expected_root_files: BTreeSet<&str> = [
        "tokens.json",
        "Tree.png",
        "Gifts.png",
        "Snowman.png",
        "flakes.svg",
        "flakes.json",
    ]
    .into_iter()
    .collect();
    assert_eq!(referenced_root_files, expected_root_files);

    let art_dir = repo.join("assets/art");
    for name in &referenced_root_files {
        let path = art_dir.join(name);
        let meta = fs::metadata(&path)
            .unwrap_or_else(|e| panic!("missing Home art asset {}: {e}", path.display()));
        assert!(meta.is_file() && meta.len() > 0, "empty {}", path.display());
        if name.ends_with(".png") {
            let (w, h) = png_dims(&path);
            assert!(
                w > 0 && h > 0,
                "invalid PNG dimensions in {}",
                path.display()
            );
        } else if name.ends_with(".svg") {
            let text = fs::read_to_string(&path).expect("read SVG art asset");
            assert!(text.contains("<svg"), "invalid SVG in {}", path.display());
        } else if name.ends_with(".json") {
            let text = fs::read_to_string(&path).expect("read JSON art asset");
            let first = text.trim_start().chars().next();
            assert!(
                matches!(first, Some('{') | Some('[')),
                "invalid JSON start in {}",
                path.display()
            );
        }
    }

    let icons_dir = art_dir.join("ui/icons");
    let mut icon_svgs = Vec::new();
    for entry in fs::read_dir(&icons_dir).expect("read assets/art/ui/icons") {
        let entry = entry.expect("dir entry in assets/art/ui/icons");
        let path = entry.path();
        if path.is_file() && path.extension().and_then(|e| e.to_str()) == Some("svg") {
            let text = fs::read_to_string(&path).expect("read icon SVG");
            assert!(text.contains("<svg"), "invalid SVG in {}", path.display());
            icon_svgs.push(path);
        }
    }
    assert!(
        !icon_svgs.is_empty(),
        "expected at least one SVG under {}",
        icons_dir.display()
    );

    let png_dir = art_dir.join("ui/png");
    let mut eolin_pngs = Vec::new();
    for entry in fs::read_dir(&png_dir).expect("read assets/art/ui/png") {
        let entry = entry.expect("dir entry in assets/art/ui/png");
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
            continue;
        };
        if path.is_file() && name.starts_with("eolin") && name.ends_with(".png") {
            let (w, h) = png_dims(&path);
            assert!(
                w > 0 && h > 0,
                "invalid PNG dimensions in {}",
                path.display()
            );
            eolin_pngs.push(name.to_owned());
        }
    }
    assert!(
        !eolin_pngs.is_empty(),
        "expected at least one eolin*.png under {}",
        png_dir.display()
    );
    assert!(
        eolin_pngs.iter().any(|n| n.starts_with("eolin-on-dark")),
        "expected eolin-on-dark PNGs under {}",
        png_dir.display()
    );
    assert!(
        eolin_pngs.iter().any(|n| n.starts_with("eolin-on-light")),
        "expected eolin-on-light PNGs under {}",
        png_dir.display()
    );

    let home_ui_index = repo.join("crates/home-win/ui/index.html");
    let index_meta = fs::metadata(&home_ui_index).expect("crates/home-win/ui/index.html");
    assert!(index_meta.is_file() && index_meta.len() > 0);
}

#[test]
fn windows_workflow_tests_builds_lints_and_cross_builds_home_win() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let yml = fs::read_to_string(repo.join(".github/workflows/windows.yml"))
        .expect("read .github/workflows/windows.yml")
        .replace("\r\n", "\n");

    let windows = workflow_job(&yml, "windows");
    assert!(windows.contains("timeout-minutes: 45"));
    assert!(windows.contains("arch: [x64, ARM64]"));
    assert!(windows.contains(
        "      - name: Test (x64)\n        if: matrix.arch == 'x64'\n        shell: pwsh\n        run: cargo test --locked -p effects-core -p effects-render -p agent -p home-win && cargo test --locked -p platform-win -- --show-output\n"
    ));
    assert!(windows.contains(
        "      - name: Build binaries (x64)\n        if: matrix.arch == 'x64'\n        run: cargo build --locked -p agent -p home-win\n"
    ));
    assert!(windows.contains(
        "      - name: Lint (x64)\n        if: matrix.arch == 'x64'\n        run: cargo clippy --locked -p effects-core -p effects-render -p platform-win -p agent -p home-win --all-targets -- -D warnings\n"
    ));
    assert!(windows.contains(
        "      - name: Build (ARM64)\n        if: matrix.arch == 'ARM64'\n        run: cargo build --locked -p effects-core -p effects-render -p platform-win -p agent -p home-win --all-targets --target aarch64-pc-windows-msvc\n"
    ));
}

#[test]
fn windows_workflow_exports_wallpapers_on_macos_and_packages_them_into_msix() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let yml = fs::read_to_string(repo.join(".github/workflows/windows.yml"))
        .expect("read .github/workflows/windows.yml")
        .replace("\r\n", "\n");

    let export = workflow_job(&yml, "export-wallpapers");
    assert!(export.contains("if: ${{ inputs.package }}"));
    assert!(export.contains("runs-on: macos-latest"));
    assert!(export.contains("timeout-minutes: 15"));
    assert!(export.contains("uses: actions/checkout@"));
    assert!(
        export.contains("run: ./scripts/export-windows-wallpapers.sh target/windows-wallpapers")
    );
    assert!(export.contains("uses: actions/upload-artifact@"));
    assert!(export.contains("name: windows-wallpapers"));
    assert!(export.contains("path: target/windows-wallpapers"));
    assert!(export.contains("retention-days: 1"));
    assert!(export.contains("if-no-files-found: error"));

    let package = workflow_job(&yml, "package");
    assert!(package.contains("if: ${{ inputs.package }}"));
    assert!(package.contains("needs: export-wallpapers"));
    let download = package
        .find("uses: actions/download-artifact@")
        .expect("download-artifact step in package job");
    let pack = package
        .find("run: ./scripts/package-windows.ps1\n")
        .expect("package-windows.ps1 invocation without -NoWallpapers");
    assert!(
        download < pack,
        "wallpaper artifact must be downloaded before invoking package-windows.ps1"
    );
    let download_block = &package[download..pack];
    assert!(download_block.contains("name: windows-wallpapers"));
    assert!(download_block.contains("path: target/windows-wallpapers"));
    assert!(
        !package.contains("-NoWallpapers"),
        "CI package job must bundle exported wallpapers rather than passing -NoWallpapers"
    );
}

#[test]
fn package_script_validates_and_stages_optional_cat3d_assets_after_makepri() {
    let repo = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let ps1 = fs::read_to_string(repo.join("scripts/package-windows.ps1"))
        .expect("read scripts/package-windows.ps1")
        .replace("\r\n", "\n");

    let comment_end = ps1.find("#>").expect("synopsis/description comment block");
    assert!(
        ps1[..comment_end].contains(r"Cat3D\"),
        "expected `Cat3D\\` in package-windows.ps1 header comments"
    );

    let cat3d_fn = ps1_function_body(&ps1, "Get-ValidatedCat3D");
    assert!(
        !cat3d_fn.contains("Write-Output"),
        "Get-ValidatedCat3D must not write logs to the output pipeline"
    );
    for required in [
        "if (-not (Test-Path -LiteralPath $Dir))",
        "return $null",
        "-PathType Container",
        r#""ginger", "grey", "black", "white""#,
        ".mcat",
        "-PathType Leaf",
        "Incomplete 3D cat asset set",
        "Length -le 0",
        r#""MCAT3D19""#,
        "[System.IO.File]::OpenRead",
        "-cne $expectedMagic",
    ] {
        assert!(
            cat3d_fn.contains(required),
            "Get-ValidatedCat3D must contain `{required}`"
        );
    }

    assert!(ps1.contains(r#"$cat3dSource = Join-Path $homeArtSource "cat-3d""#));
    assert!(ps1.contains("$cat3dSet = Get-ValidatedCat3D -Dir $cat3dSource"));

    let layout_start = ps1
        .find(r#"$layout = Join-Path $staging "layout-$arch""#)
        .expect("per-arch $layout setup");
    let makepri_new = ps1
        .find(r#"Invoke-Checked $makePri @("new""#)
        .expect("makepri new call");
    let makeappx_pack = ps1
        .find(r#"Invoke-Checked $makeAppx @("pack""#)
        .expect("makeappx pack call");
    assert!(layout_start < makepri_new && makepri_new < makeappx_pack);

    let before_makepri = strip_ps1_comment_lines(&ps1[layout_start..makepri_new]);
    for forbidden in ["Cat3D", "$cat3dSet"] {
        assert!(
            !before_makepri.contains(forbidden),
            "`{forbidden}` must not be staged before makepri new"
        );
    }

    let between_new_and_pack = &ps1[makepri_new..makeappx_pack];
    let pri_check = between_new_and_pack
        .find(r#"$priFiles = @(Get-ChildItem -LiteralPath $layout -File -Filter "*.pri""#)
        .expect("post-makepri resources.pri verification");
    let after_pri_check = &between_new_and_pack[pri_check..];
    for expected in [
        r#"Join-Path $layout "Mistle.exe""#,
        "if ($null -ne $cat3dSet)",
        r#"$layoutCat3d = Join-Path $layout "Cat3D""#,
        r#"$stagedCatPath = Join-Path $layoutCat3d $catFile.FileName"#,
        "Copy-Item -LiteralPath $catFile.FullName -Destination $stagedCatPath -Force",
        "$verifiedCat3d = Get-ValidatedCat3D -Dir $layoutCat3d",
    ] {
        assert!(
            after_pri_check.contains(expected),
            "expected `{expected}` after makepri new and before makeappx pack"
        );
    }

    let cat3d_dir = std::env::var_os("MISTLE_CAT_CAPTURES")
        .map_or_else(|| repo.join("assets/art/cat-3d"), std::path::PathBuf::from);
    if cat3d_dir.exists() {
        assert!(
            cat3d_dir.is_dir(),
            "expected {} to be a directory",
            cat3d_dir.display()
        );
        for coat in ["ginger", "grey", "black", "white"] {
            let path = cat3d_dir.join(format!("{coat}.mcat"));
            let meta = fs::metadata(&path)
                .unwrap_or_else(|e| panic!("missing 3D cat asset {}: {e}", path.display()));
            assert!(
                meta.is_file() && meta.len() >= 8,
                "invalid or empty 3D cat asset {}",
                path.display()
            );
            let mut file = fs::File::open(&path).expect("open 3D cat asset");
            let mut magic = [0u8; 8];
            file.read_exact(&mut magic)
                .unwrap_or_else(|e| panic!("read header of {}: {e}", path.display()));
            assert_eq!(
                &magic,
                b"MCAT3D19",
                "unexpected magic in {}",
                path.display()
            );
        }
    }
}
