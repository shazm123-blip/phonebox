use std::env;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use flate2::Compression;
use flate2::write::GzEncoder;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir
        .parent()
        .and_then(Path::parent)
        .expect("repo root two levels above rust/pb-assets")
        .to_path_buf();
    let agent_dir = repo_root.join("agent/PhoneBox.Agent");
    let www_dir = repo_root.join("android/app/src/main/assets/www");
    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let gz_dir = out_dir.join("gz");
    fs::create_dir_all(&gz_dir).expect("create gz out dir");

    let mut entries: Vec<(String, String, PathBuf, usize)> = Vec::new();

    // Top-level agent embedded resources matching PhoneBox.Agent.csproj
    let agent_files: &[(&str, &str)] = &[
        ("settings.html", "text/html; charset=utf-8"),
        ("cast.html", "text/html; charset=utf-8"),
        ("phonebox.ico", "image/x-icon"),
        ("widgets.json", "application/json; charset=utf-8"),
        ("templates.json", "application/json; charset=utf-8"),
        (
            "config.default.macos.json",
            "application/json; charset=utf-8",
        ),
    ];

    for (name, mime) in agent_files {
        let src = agent_dir.join(name);
        println!("cargo:rerun-if-changed={}", src.display());
        let bytes = fs::read(&src).unwrap_or_else(|e| panic!("read {}: {e}", src.display()));
        let gz_path = write_gz(&gz_dir, entries.len(), &bytes);
        entries.push((
            (*name).to_string(),
            (*mime).to_string(),
            gz_path,
            bytes.len(),
        ));
    }

    // Pre-build exact /api/catalog response payload:
    // {"cols":12,"rows":6,"maxRows":18,"widgets":<widgets.json>,"templates":<templates.json>}
    let widgets_json =
        fs::read_to_string(agent_dir.join("widgets.json")).expect("read widgets.json");
    let templates_json =
        fs::read_to_string(agent_dir.join("templates.json")).expect("read templates.json");
    let catalog_json = format!(
        "{{\"cols\":12,\"rows\":6,\"maxRows\":18,\"widgets\":{widgets_json},\"templates\":{templates_json}}}"
    );
    let catalog_gz = write_gz(&gz_dir, entries.len(), catalog_json.as_bytes());
    entries.push((
        "__catalog__.json".to_string(),
        "application/json; charset=utf-8".to_string(),
        catalog_gz,
        catalog_json.len(),
    ));

    // Panel web assets matching PhoneBox.Agent.csproj + PanelFiles.cs allowlist:
    // - www/*.*
    // - www/widgets/*.*
    // - www/fonts/*.ttf and *.woff2 (excludes OFL-*.txt!)
    collect_dir(&www_dir, "www", false, &gz_dir, &mut entries);
    collect_dir(
        &www_dir.join("widgets"),
        "www/widgets",
        false,
        &gz_dir,
        &mut entries,
    );
    collect_dir(
        &www_dir.join("fonts"),
        "www/fonts",
        true,
        &gz_dir,
        &mut entries,
    );

    entries.sort_by(|a, b| a.0.cmp(&b.0));

    let mut code = String::new();
    code.push_str("pub struct EmbeddedAsset {\n");
    code.push_str("    pub name: &'static str,\n");
    code.push_str("    pub content_type: &'static str,\n");
    code.push_str("    pub gzipped: &'static [u8],\n");
    code.push_str("    pub uncompressed_len: usize,\n");
    code.push_str("}\n\n");
    code.push_str("pub static ASSETS: &[EmbeddedAsset] = &[\n");
    for (name, mime, gz_path, raw_len) in &entries {
        code.push_str(&format!(
            "    EmbeddedAsset {{ name: {name:?}, content_type: {mime:?}, gzipped: include_bytes!({:?}), uncompressed_len: {raw_len} }},\n",
            gz_path.to_string_lossy()
        ));
    }
    code.push_str("];\n");

    let mut out = File::create(out_dir.join("assets_table.rs")).expect("create assets_table.rs");
    out.write_all(code.as_bytes())
        .expect("write assets_table.rs");
}

fn collect_dir(
    dir: &Path,
    prefix: &str,
    fonts_only: bool,
    gz_dir: &Path,
    entries: &mut Vec<(String, String, PathBuf, usize)>,
) {
    println!("cargo:rerun-if-changed={}", dir.display());
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read_dir {}: {e}", dir.display()))
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.is_file())
        .collect();
    files.sort();

    for path in files {
        let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
            continue;
        };
        if fonts_only && !(fname.ends_with(".ttf") || fname.ends_with(".woff2")) {
            continue;
        }
        println!("cargo:rerun-if-changed={}", path.display());
        let mut raw = Vec::new();
        File::open(&path)
            .expect("open asset")
            .read_to_end(&mut raw)
            .expect("read asset");
        let logical = format!("{prefix}/{fname}");
        let mime = panel_mime(fname);
        let gz_path = write_gz(gz_dir, entries.len(), &raw);
        entries.push((logical, mime.to_string(), gz_path, raw.len()));
    }
}

fn panel_mime(name: &str) -> &'static str {
    match Path::new(name).extension().and_then(|e| e.to_str()) {
        Some("html") => "text/html; charset=utf-8",
        Some("js") => "text/javascript; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("ttf") => "font/ttf",
        Some("woff2") => "font/woff2",
        _ => "application/octet-stream",
    }
}

fn write_gz(gz_dir: &Path, idx: usize, raw: &[u8]) -> PathBuf {
    let dest = gz_dir.join(format!("asset_{idx:04}.gz"));
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    enc.write_all(raw).expect("gzip write");
    let compressed = enc.finish().expect("gzip finish");
    fs::write(&dest, compressed).expect("write gz file");
    dest
}
