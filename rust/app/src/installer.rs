//! Installer probes run before the runtime, listeners, and menu bar are started.
use std::collections::HashSet;
use std::fs::{self, OpenOptions, Permissions};
use std::io::{ErrorKind, Write};
use std::net::Ipv4Addr;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use pb_config::{endpoint, jsonc};
use serde_json::{Map, Value, json};

fn backup(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".bak");
    name.into()
}

/// Apply permissions to the open file, including when the parent is read-only.
/// A missing file is expected at first launch. Never follow a replacement symlink.
pub fn protect_settings(path: &Path) -> Result<(), String> {
    for file in [path, &backup(path)] {
        let result = (|| -> std::io::Result<()> {
            let handle = match OpenOptions::new()
                .read(true)
                .custom_flags(libc::O_NOFOLLOW | libc::O_NONBLOCK)
                .open(file)
            {
                Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
                other => other?,
            };
            let meta = handle.metadata()?;
            if !meta.is_file() {
                return Err(std::io::Error::other("expected a regular settings file"));
            }
            if meta.permissions().mode() & 0o7777 != 0o600 {
                handle.set_permissions(Permissions::from_mode(0o600))?;
            }
            Ok(())
        })();
        result.map_err(|e| format!("Cannot protect {}: {e}", file.display()))?;
    }
    Ok(())
}

fn option<'a>(args: &'a [String], flag: &str) -> Result<Option<&'a str>, String> {
    let Some(index) = args.iter().position(|arg| arg == flag) else {
        return Ok(None);
    };
    args.get(index + 1)
        .filter(|s| !s.is_empty() && !s.starts_with("--"))
        .map(|s| Some(s.as_str()))
        .ok_or_else(|| format!("{flag} needs a value"))
}

fn port(text: &str) -> Result<u16, String> {
    text.parse::<u16>()
        .ok()
        .filter(|p| text.bytes().all(|b| b.is_ascii_digit()) && endpoint::valid_port((*p).into()))
        .ok_or_else(|| format!("The local port must be {}", endpoint::RULE))
}

fn field<'a>(map: &'a Map<String, Value>, name: &str) -> Option<&'a Value> {
    map.iter()
        .rev()
        .find(|(k, _)| k.eq_ignore_ascii_case(name))
        .map(|(_, v)| v)
}

fn read(path: &Path) -> Result<Map<String, Value>, String> {
    let raw = match fs::read_to_string(path) {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(Map::new()),
        r => r.map_err(|e| format!("Could not read the settings ({}): {e}", path.display()))?,
    };
    match serde_json::from_str(&jsonc::strip_jsonc(raw.trim_start_matches('\u{feff}'))) {
        Ok(Value::Object(map)) => Ok(map),
        _ => Err(format!(
            "Could not read the settings ({}): expected a JSON object",
            path.display()
        )),
    }
}

pub fn wifi_port(cfg: &Map<String, Value>) -> u16 {
    field(cfg, "lan")
        .and_then(Value::as_object)
        .and_then(|lan| field(lan, "port"))
        .and_then(Value::as_i64)
        .unwrap_or(8766)
        .clamp(1024, 65535) as u16
}

fn describe(saved: u16, wanted: u16, wifi: u16) -> String {
    let probe = |p| pb_tls::lan::port_problem(p, Ipv4Addr::LOCALHOST.into());
    let mut report = format!("saved={saved}\nport={wanted}\n");
    let problem = if wanted == wifi {
        Some("wifi")
    } else {
        probe(wanted)
    };
    if let Some(reason) = problem {
        report.push_str(&format!("problem={reason}\n"));
        if let Some(free) = (endpoint::DEFAULT_PORT + 1..=endpoint::DEFAULT_PORT + 100)
            .find(|&p| p != wanted && p != wifi && probe(p).is_none())
        {
            report.push_str(&format!("free={free}\n"));
        }
    }
    report
}

fn ignored(cfg: &Map<String, Value>) -> Result<String, String> {
    let mut out = String::new();
    let mut seen = HashSet::new();
    if let Some(value) = field(cfg, "ignoredDeviceSerials").filter(|v| !v.is_null()) {
        for item in value
            .as_array()
            .ok_or("Expected an array of ignored USB devices")?
        {
            if item.is_null() {
                continue;
            }
            let serial = item.as_str().ok_or("Invalid USB serial")?.trim();
            if !serial.is_empty() && !serial.contains(char::is_whitespace) && seen.insert(serial) {
                out.push_str(serial);
                out.push('\n');
            }
        }
    }
    Ok(out)
}

fn write_report(file: &str, text: &str, exclusive: bool) -> Result<(), String> {
    OpenOptions::new()
        .write(true)
        .mode(0o600)
        .custom_flags(libc::O_NOFOLLOW)
        .create(true)
        .create_new(exclusive)
        .truncate(!exclusive)
        .open(file)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|e| format!("Could not write {file}: {e}"))
}

pub fn run(args: &[String], path: &Path) -> Result<(), String> {
    let report = option(args, "--write-port")?;
    let usb = option(args, "--write-ignored-usb")?;
    let wanted = option(args, "--wanted-port")?.map(port).transpose()?;
    let save = option(args, "--save-port")?.map(port).transpose()?;
    if report.is_none() && usb.is_none() && save.is_none() {
        return Ok(());
    }
    option(args, "--config")?;
    if save.is_some() {
        protect_settings(path)?;
    }
    for file in [usb, report].into_iter().flatten() {
        if [path, &backup(path)]
            .iter()
            .any(|f| same_file(f, Path::new(file)))
        {
            return Err("Report cannot replace settings or backup".into());
        }
    }
    let mut cfg = read(path)?;
    let wifi = wifi_port(&cfg);
    if let Some(file) = usb {
        write_report(file, &ignored(&cfg)?, true)?;
    }
    if let Some(file) = report {
        let saved = field(&cfg, "port")
            .and_then(Value::as_i64)
            .filter(|&p| endpoint::valid_port(p))
            .map(|p| p as u16)
            .unwrap_or(endpoint::DEFAULT_PORT);
        write_report(file, &describe(saved, wanted.unwrap_or(saved), wifi), false)?;
    }
    if let Some(p) = save {
        if p == wifi {
            return Err(format!(
                "Port {p} is the Wi-Fi port (Settings › Wi-Fi): choose another one"
            ));
        }
        cfg.retain(|key, _| !key.eq_ignore_ascii_case("port"));
        cfg.insert("port".into(), json!(p));
        // Use the normal settings transaction for port availability, backups, and private writes.
        pb_config::ConfigStore::new(path.to_owned())
            .save_settings(&Value::Object(cfg).to_string(), None, &[])
            .map_err(|(_, error)| error)?;
        protect_settings(path)?;
    }
    Ok(())
}

fn same_file(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt;
    match (fs::metadata(a), fs::metadata(b)) {
        (Ok(x), Ok(y)) => x.dev() == y.dev() && x.ino() == y.ino(),
        _ => std::path::absolute(a).ok() == std::path::absolute(b).ok(),
    }
}
