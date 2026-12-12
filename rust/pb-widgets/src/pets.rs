//! Custom pet widget sprite loader (`agent/PhoneBox.Agent/PetSprites.cs`).
//!
//! Serves user-provided PNG animation sequences from `<configDir>/pets/<name>/`
//! with strict filename validation, PNG IHDR dimension bounds, and deterministic SHA-1 stamps.

use std::collections::{BTreeMap, HashMap};
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::UNIX_EPOCH;

use regex::Regex;
use serde_json::{Map, Value, json};
use sha1::{Digest, Sha1};

pub const MAX_ANIMS: usize = 64;
pub const MAX_FRAMES: usize = 240;
pub const MAX_FRAME_BYTES: u64 = 4 * 1024 * 1024;
pub const MAX_SIDE: u32 = 2048;
pub const MAX_META_BYTES: u64 = 64 * 1024;

const DOTNET_UNIX_EPOCH_TICKS: i64 = 621_355_968_000_000_000;
const PNG_IHDR_PREFIX: [u8; 16] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, // PNG signature
    0x00, 0x00, 0x00, 0x0D, // IHDR length = 13
    0x49, 0x48, 0x44, 0x52, // "IHDR"
];

fn pet_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\A[a-z0-9][a-z0-9_-]{0,39}\z").expect("pet name regex"))
}

fn frame_file_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"\A([a-z0-9][a-z0-9-]{0,39})_(0|[1-9]\d{0,2})\.png\z")
            .expect("frame file regex")
    })
}

pub fn valid_name(name: &str) -> bool {
    pet_name_re().is_match(name)
}

fn parse_frame_file(file: &str) -> Option<(String, usize)> {
    let caps = frame_file_re().captures(file)?;
    let anim = caps.get(1)?.as_str().to_string();
    let idx = caps.get(2)?.as_str().parse::<usize>().ok()?;
    Some((anim, idx))
}

/// Validates PNG header + 13-byte IHDR and extracts `(width, height)` (`PetSprites.PngSize`).
pub fn png_size(path: &Path) -> Option<(u32, u32)> {
    let meta = fs::metadata(path).ok()?;
    if meta.len() < 33 || meta.len() > MAX_FRAME_BYTES {
        return None;
    }
    let mut f = File::open(path).ok()?;
    let mut hdr = [0u8; 24];
    f.read_exact(&mut hdr).ok()?;
    if hdr[..16] != PNG_IHDR_PREFIX {
        return None;
    }
    let w = u32::from_be_bytes([hdr[16], hdr[17], hdr[18], hdr[19]]);
    let h = u32::from_be_bytes([hdr[20], hdr[21], hdr[22], hdr[23]]);
    if (1..=MAX_SIDE).contains(&w) && (1..=MAX_SIDE).contains(&h) {
        Some((w, h))
    } else {
        None
    }
}

fn dotnet_utc_ticks(meta: &fs::Metadata) -> i64 {
    let Ok(mtime) = meta.modified() else {
        return DOTNET_UNIX_EPOCH_TICKS;
    };
    match mtime.duration_since(UNIX_EPOCH) {
        Ok(d) => {
            DOTNET_UNIX_EPOCH_TICKS
                + (d.as_secs() as i64).saturating_mul(10_000_000)
                + (d.subsec_nanos() as i64 / 100)
        }
        Err(e) => {
            let d = e.duration();
            DOTNET_UNIX_EPOCH_TICKS
                - (d.as_secs() as i64).saturating_mul(10_000_000)
                - (d.subsec_nanos() as i64 / 100)
        }
    }
}

fn valid_fps(v: Option<&Value>) -> Option<f64> {
    let f = v?.as_f64()?;
    if f.is_finite() && f > 0.0 && f <= 60.0 {
        Some(f)
    } else {
        None
    }
}

fn clean_json_number(n: f64) -> Value {
    if n.fract() == 0.0 && n >= i64::MIN as f64 && n <= i64::MAX as f64 {
        json!(n as i64)
    } else {
        json!(n)
    }
}

pub struct PetSpritesStore {
    root: PathBuf,
}

impl PetSpritesStore {
    pub fn new(config_dir: PathBuf) -> Self {
        Self {
            root: config_dir.join("pets"),
        }
    }

    /// Lists valid pet character folder names (`GET /api/pets`).
    pub fn list(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.root) else {
            return Vec::new();
        };
        let mut names = Vec::new();
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let Some(name) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if !valid_name(name) {
                continue;
            }
            let has_frame = fs::read_dir(&path).ok().is_some_and(|files| {
                files.flatten().any(|f| {
                    f.path().is_file()
                        && f.file_name()
                            .to_str()
                            .is_some_and(|s| frame_file_re().is_match(s))
                })
            });
            if has_frame {
                names.push(name.to_string());
            }
        }
        names.sort();
        names
    }

    /// Builds the sprite manifest JSON for `<name>` (`GET /api/pets/{name}`).
    pub fn manifest(&self, name: &str) -> Option<Value> {
        if !valid_name(name) {
            return None;
        }
        let dir = self.root.join(name);
        if !dir.is_dir() {
            return None;
        }

        let mut relevant: Vec<(String, PathBuf, fs::Metadata)> = Vec::new();
        for entry in fs::read_dir(&dir).ok()?.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(fname) = path.file_name().and_then(|s| s.to_str()) else {
                continue;
            };
            if (fname == "pet.json" || frame_file_re().is_match(fname))
                && let Ok(meta) = fs::metadata(&path)
            {
                relevant.push((fname.to_string(), path, meta));
            }
        }
        relevant.sort_by(|a, b| a.0.cmp(&b.0));

        // Deterministic version stamp: first 12 lowercase hex chars of SHA-1 of "{file}{len}{ticks}|"
        let mut hasher = Sha1::new();
        let mut grouped: BTreeMap<String, HashMap<usize, (u32, u32)>> = BTreeMap::new();
        for (fname, path, meta) in &relevant {
            let stamp_part = format!("{fname}{}{}|", meta.len(), dotnet_utc_ticks(meta));
            hasher.update(stamp_part.as_bytes());
            if let Some((anim, idx)) = parse_frame_file(fname)
                && meta.len() <= MAX_FRAME_BYTES
                && let Some(sz) = png_size(path)
            {
                grouped.entry(anim).or_default().insert(idx, sz);
            }
        }
        let digest = hex::encode(hasher.finalize());
        let version = digest[..12].to_string();

        // Optional pet.json metadata
        let meta_obj: Option<Map<String, Value>> = {
            let mp = dir.join("pet.json");
            fs::metadata(&mp)
                .ok()
                .filter(|m| m.is_file() && m.len() <= MAX_META_BYTES)
                .and_then(|_| fs::read_to_string(&mp).ok())
                .and_then(|txt| serde_json::from_str::<Value>(&txt).ok())
                .and_then(|v| v.as_object().cloned())
        };

        let base_fps = meta_obj
            .as_ref()
            .and_then(|m| valid_fps(m.get("fps")))
            .unwrap_or(6.0);
        let anchor = match meta_obj
            .as_ref()
            .and_then(|m| m.get("anchor"))
            .and_then(Value::as_str)
        {
            Some("center") => "center",
            _ => "bottom",
        };
        let anim_overrides = meta_obj
            .as_ref()
            .and_then(|m| m.get("anims"))
            .and_then(Value::as_object);

        let mut anims_out = Map::new();
        let mut first_size: Option<(u32, u32)> = None;

        for (anim_name, frames) in grouped {
            if anims_out.len() >= MAX_ANIMS {
                break;
            }
            let Some(&sz0) = frames.get(&0) else {
                continue;
            };
            if first_size.is_none() {
                first_size = Some(sz0);
            }
            let mut n = 0usize;
            let mut max_px = 0u64;
            while n < MAX_FRAMES {
                let Some(&(fw, fh)) = frames.get(&n) else {
                    break;
                };
                let px = u64::from(fw) * u64::from(fh);
                if px > max_px {
                    max_px = px;
                }
                n += 1;
            }
            let fps = anim_overrides
                .and_then(|o| o.get(&anim_name))
                .and_then(Value::as_object)
                .and_then(|a| valid_fps(a.get("fps")))
                .unwrap_or(base_fps);
            anims_out.insert(
                anim_name,
                json!({
                    "n": n,
                    "fps": clean_json_number(fps),
                    "px": max_px,
                }),
            );
        }

        let (w, h) = first_size?;

        let mut transitions_out = Map::new();
        if let Some(trans) = meta_obj
            .as_ref()
            .and_then(|m| m.get("transitions"))
            .and_then(Value::as_object)
        {
            for (k, v) in trans {
                if k.chars().count() <= 90
                    && let Some(target) = v.as_str()
                    && anims_out.contains_key(target)
                {
                    transitions_out.insert(k.clone(), Value::String(target.to_string()));
                }
            }
        }

        Some(json!({
            "w": w,
            "h": h,
            "fps": clean_json_number(base_fps),
            "anchor": anchor,
            "v": version,
            "anims": Value::Object(anims_out),
            "transitions": Value::Object(transitions_out),
        }))
    }

    /// Validates and loads PNG bytes for `<name>/<file>` (`GET /api/pets/{name}/{file}`).
    pub fn frame_bytes(&self, name: &str, file: &str) -> Option<Vec<u8>> {
        if !valid_name(name) || !frame_file_re().is_match(file) {
            return None;
        }
        let path = self.root.join(name).join(file);
        if !path.is_file() {
            return None;
        }
        let _ = png_size(&path)?;
        fs::read(&path).ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fake_png(w: u32, h: u32) -> Vec<u8> {
        let mut buf = Vec::with_capacity(40);
        buf.extend_from_slice(&PNG_IHDR_PREFIX);
        buf.extend_from_slice(&w.to_be_bytes());
        buf.extend_from_slice(&h.to_be_bytes());
        buf.extend_from_slice(&[8, 6, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]);
        buf
    }

    #[test]
    fn pet_sprites_list_manifest_frame_and_traversal_guards() {
        let tmp = std::env::temp_dir().join(format!("pb-pets-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let cat = tmp.join("pets").join("cat_01");
        fs::create_dir_all(&cat).expect("mkdir");
        fs::write(cat.join("idle_0.png"), fake_png(64, 48)).expect("idle0");
        fs::write(cat.join("idle_1.png"), fake_png(64, 48)).expect("idle1");
        fs::write(cat.join("idle_3.png"), fake_png(64, 48)).expect("idle3 gap");
        fs::write(cat.join("work_0.png"), fake_png(128, 64)).expect("work0");
        fs::write(
            cat.join("bad_0.png"),
            b"not-a-png-at-all-01234567890123456789",
        )
        .expect("bad");
        fs::write(
            cat.join("pet.json"),
            r#"{"fps":8,"anchor":"center","anims":{"work":{"fps":12}},"transitions":{"idle>working":"work","bad":"missing"}}"#,
        )
        .expect("meta");

        // Invalid dir name ignored
        let bad_dir = tmp.join("pets").join("BadUpper");
        fs::create_dir_all(&bad_dir).expect("mkdir bad");
        fs::write(bad_dir.join("idle_0.png"), fake_png(32, 32)).expect("bad upper png");

        let store = PetSpritesStore::new(tmp.clone());
        assert_eq!(store.list(), vec!["cat_01"]);

        let manifest = store.manifest("cat_01").expect("manifest");
        assert_eq!(manifest["w"], 64);
        assert_eq!(manifest["h"], 48);
        assert_eq!(manifest["fps"], 8);
        assert_eq!(manifest["anchor"], "center");
        assert_eq!(manifest["v"].as_str().unwrap().len(), 12);
        assert_eq!(manifest["anims"]["idle"]["n"], 2); // gap at 2 stops contiguous count
        assert_eq!(manifest["anims"]["idle"]["px"], 64 * 48);
        assert_eq!(manifest["anims"]["work"]["fps"], 12);
        assert_eq!(manifest["anims"].get("bad"), None); // invalid PNG excluded
        assert_eq!(manifest["transitions"]["idle>working"], "work");
        assert_eq!(manifest["transitions"].get("bad"), None);

        assert!(store.frame_bytes("cat_01", "idle_0.png").is_some());
        assert!(store.frame_bytes("cat_01", "bad_0.png").is_none());
        assert!(store.frame_bytes("cat_01", "pet.json").is_none());
        assert!(store.frame_bytes("cat_01", "idle_00.png").is_none());
        assert!(store.frame_bytes("../pets", "idle_0.png").is_none());
        assert!(store.frame_bytes("cat_01", "../idle_0.png").is_none());

        let _ = fs::remove_dir_all(&tmp);
    }
}
