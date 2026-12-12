//! A separate phone-facing projection. Never serialize the local shortcut or command definition.
use super::*;

fn pick(src: &Value, keys: &[&str]) -> Value {
    Value::Object(
        keys.iter()
            .filter_map(|&k| src.get(k).map(|v| (k.into(), v.clone())))
            .collect(),
    )
}

fn rows(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}

fn widget_inner(w: &Value, stack_child_idx: Option<usize>) -> Option<Value> {
    let kind = w["type"].as_str()?;
    if !widget_bounds().contains_key(kind) {
        return None;
    }
    let mut out = if stack_child_idx.is_some() {
        pick(w, &["id", "type", "enabled", "attentionOnly"])
    } else {
        pick(
            w,
            &[
                "id",
                "type",
                "x",
                "y",
                "w",
                "h",
                "appearance",
                "upright",
                "landscapeHidden",
                "enabled",
                "attentionOnly",
            ],
        )
    };
    if let Some(idx) = stack_child_idx {
        if out
            .get("id")
            .and_then(Value::as_str)
            .is_none_or(str::is_empty)
        {
            out["id"] = json!(format!("card-{idx}"));
        }
        if out.get("enabled").is_none() {
            out["enabled"] = json!(true);
        }
        if out.get("attentionOnly").is_none() {
            out["attentionOnly"] = json!(false);
        }
    }
    if w["active"] == false {
        out["enabled"] = json!(false);
    }
    if let Some(opts) = w.get("options").filter(|v| v.is_object()) {
        out["options"] = match kind {
            "command" => pick(opts, &["title", "interval"]),
            "ha-voice" => pick(opts, &["title", "control", "language", "offline", "tts"]),
            "stack" => {
                let mut o = pick(opts, &["interval", "showDots"]);
                let parsed = opts["widgets"]
                    .as_str()
                    .and_then(|s| serde_json::from_str::<Value>(s).ok());
                let children: Vec<_> = rows(parsed.as_ref().unwrap_or(&opts["widgets"]))
                    .iter()
                    .filter(|c| !matches!(c["type"].as_str(), Some("stack" | "command")))
                    .take(12)
                    .enumerate()
                    .filter_map(|(i, c)| widget_inner(c, Some(i)))
                    .collect();
                o["widgets"] = json!(children);
                o
            }
            _ => opts.clone(),
        };
    }
    Some(out)
}

fn widget(w: &Value) -> Option<Value> {
    widget_inner(w, None)
}

const PUBLIC_CACHE_MAX_ENTRIES: usize = 16;
const PUBLIC_CACHE_TTL: std::time::Duration = std::time::Duration::from_millis(1500);

fn dir_mtime(p: &Path) -> Option<std::time::SystemTime> {
    fs::metadata(p).ok().and_then(|m| m.modified().ok())
}

fn asset_dir_mtimes(config_dir: &Path) -> [Option<std::time::SystemTime>; 5] {
    [
        dir_mtime(config_dir),
        dir_mtime(&config_dir.join("icons")),
        dir_mtime(&config_dir.join("shortcut-icons")),
        dir_mtime(&config_dir.join("page-pictures")),
        dir_mtime(&config_dir.join("sounds")),
    ]
}

impl ConfigStore {
    pub fn get_public_config_json(&self, device: Option<&str>) -> String {
        self.get_public_config_json_for(device, false)
    }

    pub fn get_public_config_json_for(
        &self,
        device: Option<&str>,
        standby_allowed: bool,
    ) -> String {
        let (cfg, version) = self.get_cached();
        let seq = self.change_seq();
        let dir = self.config_dir();
        let dir_mtimes = asset_dir_mtimes(&dir);
        let cache_key = (device.map(str::to_string), standby_allowed);
        if let Ok(pc) = self.public_cache.lock()
            && let Some(entry) = pc.get(&cache_key)
            && entry.cfg_ver == version
            && entry.change_seq == seq
            && entry.dir_mtimes == dir_mtimes
            && entry.cached_at.elapsed() < PUBLIC_CACHE_TTL
        {
            return (*entry.json).clone();
        }
        let get = |k: &str| cfg.get(k).unwrap_or(&Value::Null);
        let phone = rows(get("phones"))
            .iter()
            .find(|p| device.is_some() && p["id"].as_str() == device)
            .unwrap_or(&Value::Null);
        let selected = rows(&phone["pages"]);
        let all = rows(get("pages"));
        let filtered = all.iter().any(|p| selected.contains(&p["id"]));
        let pages: Vec<_> = all
            .iter()
            .filter(|p| !filtered || selected.contains(&p["id"]))
            .map(|p| {
                let mut page = pick(
                    p,
                    &[
                        "id",
                        "title",
                        "icon",
                        "enabled",
                        "idleSec",
                        "appearance",
                        "photoBg",
                        "upright",
                    ],
                );
                if p.get("photoBg")
                    .and_then(Value::as_object)
                    .is_some_and(|bg| {
                        bg.get("enabled").and_then(Value::as_bool) == Some(true)
                            && bg.get("source").and_then(Value::as_str) == Some("image")
                    })
                    && let Some(pid) = p.get("id").and_then(Value::as_str)
                    && let Some(rev) = self.page_pictures.revision(pid)
                {
                    page["pictureRev"] = json!(rev.to_string());
                }
                page["widgets"] =
                    Value::Array(rows(&p["widgets"]).iter().filter_map(widget).collect());
                page
            })
            .collect();
        let mut display = get("display").clone();
        if display.is_object() {
            for k in ["pixelShift", "idleDimMin"] {
                if let Some(v) = phone.get(k) {
                    display[k] = v.clone();
                }
            }
            if !standby_allowed {
                display["standby"] = json!("off");
            }
        }
        let shortcuts: Vec<_> = rows(get("shortcuts"))
            .iter()
            .map(|s| {
                let mut key = pick(s, &["id", "label", "icon", "iconSize", "color"]);
                if key
                    .get("color")
                    .and_then(Value::as_str)
                    .is_none_or(str::is_empty)
                {
                    key["color"] = json!("#6b7280");
                }
                key["toggle"] = json!(
                    s["toggle"] == true
                        || matches!(
                            s["cmd"].as_str(),
                            Some("builtin:mute" | "builtin:phone-mic")
                        )
                );
                key["hold"] = json!(s["longPress"].as_str().is_some_and(|v| !v.is_empty()));
                key["cycle"] = json!(s["cmd"] == "builtin:cycle" && !rows(&s["cycle"]).is_empty());
                let icon_rev = s["id"].as_str().and_then(|id| icons::revision(&dir, id));
                key["iconUpload"] = json!(icon_rev.is_some());
                if let Some(rev) = icon_rev {
                    key["iconRev"] = json!(rev);
                }
                key
            })
            .collect();
        let rules: Vec<_> = rows(get("rules"))
            .iter()
            .map(|r| pick(r, &["id", "name", "enabled", "when", "then"]))
            .collect();
        let mut bridge = pick(get("bridge"), &["clipboard", "notifications", "copyCodes"]);
        bridge["supported"] = json!(cfg!(target_os = "macos"));
        let cameras: Vec<_> = rows(&get("cameras")["sources"])
            .iter()
            .map(|c| {
                let mut item = pick(c, &["id", "fps"]);
                if item.get("fps").is_none() {
                    item["fps"] = json!(5);
                }
                item["screen"] = json!(matches!(c["kind"].as_str(), Some("desktop" | "tab")));
                item
            })
            .collect();
        let wallpaper_rev = self.wallpaper.revision().map(|r| r.to_string());
        let custom_font = self.font.info().map(|f| f.to_public_json());
        let sound_revs = json!({
            "finish": self.sounds.revision("finish").map(|r| r.to_string()),
            "approval": self.sounds.revision("approval").map(|r| r.to_string()),
            "notify": self.sounds.revision("notify").map(|r| r.to_string()),
        });
        // Collect MQTT actions referenced by enabled `mqtt` widgets with `control: true`
        let mut allowed_mqtt_ids: HashSet<String> = HashSet::new();
        let mut has_hadash = false;
        for p in &pages {
            let page_enabled = p.get("enabled").and_then(Value::as_bool) != Some(false);
            for w in rows(&p["widgets"]) {
                let wt = w.get("type").and_then(Value::as_str).unwrap_or("");
                if wt == "hadash" {
                    has_hadash = true;
                }
                if page_enabled
                    && wt == "mqtt"
                    && w.get("options")
                        .and_then(|o| o.get("control"))
                        .and_then(Value::as_bool)
                        == Some(true)
                    && let Some(act_csv) = w
                        .get("options")
                        .and_then(|o| o.get("actions"))
                        .and_then(Value::as_str)
                {
                    for id in act_csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                        allowed_mqtt_ids.insert(id.to_string());
                    }
                }
                if wt == "stack" {
                    for child in rows(&w["options"]["widgets"]) {
                        let ct = child.get("type").and_then(Value::as_str).unwrap_or("");
                        if ct == "hadash" {
                            has_hadash = true;
                        }
                        if page_enabled
                            && child.get("enabled").and_then(Value::as_bool) != Some(false)
                            && ct == "mqtt"
                            && child
                                .get("options")
                                .and_then(|o| o.get("control"))
                                .and_then(Value::as_bool)
                                == Some(true)
                            && let Some(act_csv) = child
                                .get("options")
                                .and_then(|o| o.get("actions"))
                                .and_then(Value::as_str)
                        {
                            for id in act_csv.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                                allowed_mqtt_ids.insert(id.to_string());
                            }
                        }
                    }
                }
            }
        }
        let mqtt_actions: Vec<Value> = rows(&get("mqtt")["actions"])
            .iter()
            .filter(|a| {
                a.get("id")
                    .and_then(Value::as_str)
                    .is_some_and(|id| allowed_mqtt_ids.contains(id))
            })
            .map(|a| {
                let kind = a.get("kind").and_then(Value::as_str).unwrap_or("button");
                let mut item = json!({
                    "id": a["id"],
                    "name": a.get("name").and_then(Value::as_str).filter(|s| !s.is_empty()).unwrap_or_else(|| a["id"].as_str().unwrap_or("")),
                    "kind": kind,
                    "askFirst": a.get("askFirst").and_then(Value::as_bool) != Some(false),
                });
                if kind != "button"
                    && let Some(sk) = a.get("stateKey").filter(|v| !v.is_null())
                {
                    item["stateKey"] = sk.clone();
                }
                if kind == "slider"
                    && let Some(rng) = a.get("range").filter(|v| v.is_object())
                {
                    item["range"] = rng.clone();
                }
                item
            })
            .collect();
        let ha_public = if has_hadash {
            let raw = cfg
                .get("homeAssistant")
                .and_then(|h| h.get("url"))
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| s.starts_with("http://") || s.starts_with("https://"))
                .map(|s| {
                    // Strip userinfo if present
                    if let Some((sc, rest)) = s.split_once("://") {
                        let host_and_path = match rest.find('@') {
                            Some(at) if rest[..at].find('/').is_none() => &rest[at + 1..],
                            _ => rest,
                        };
                        format!("{sc}://{host_and_path}")
                    } else {
                        s.to_string()
                    }
                });
            Some(json!({ "url": raw, "alternatives": [] }))
        } else {
            None
        };
        let mut panel = json!({
            "codexBar":pick(get("codexBar"), &["providers","rotate","pageSize","rotateInterval","codexLiveQuota"]),
            "bridge":bridge, "cameras":cameras,
            "weather": pick(get("weather"), &["city","lat","lon","unit","model"]),
            "night": pick(get("night"), &["enabled","start","end","brightness","torch","torchMin"]),
            "display":display,"pages":pages,"shortcuts":shortcuts,"rules":rules,
            "wallpaperRev": wallpaper_rev,
            "customFont": custom_font,
            "soundRevs": sound_revs,
            "charge":pick(get("charge"), &["enabled","min","max","reminders","reminderAutoDismiss"]),
            "opencode":pick(get("opencode"), &["alwaysCountdownSec"]),
            "workBuddy":pick(get("workBuddy"), &["phoneApprovals","sessions","onlyWhenAway","showProgress","shareSessionTitles","alwaysCountdownSec","progressDetail"])
        });
        if !mqtt_actions.is_empty() {
            panel["mqttActions"] = Value::Array(mqtt_actions);
        }
        if let Some(ha_val) = ha_public {
            panel["homeAssistant"] = ha_val;
        }
        if pages
            .iter()
            .any(|p| p["id"] == phone["homePage"] && p["enabled"] == true)
        {
            panel["homePage"] = phone["homePage"].clone();
        }
        let encoded = jsonc::to_dotnet_json(
            &json!({"version":version.to_string(),"config":panel}),
            false,
            true,
        );
        if self.change_seq() == seq
            && let Ok(mut pc) = self.public_cache.lock()
        {
            if pc.len() >= PUBLIC_CACHE_MAX_ENTRIES && !pc.contains_key(&cache_key) {
                pc.clear();
            }
            pc.insert(
                cache_key,
                PublicCacheEntry {
                    cfg_ver: version,
                    change_seq: seq,
                    dir_mtimes,
                    cached_at: std::time::Instant::now(),
                    json: Arc::new(encoded.clone()),
                },
            );
        }
        encoded
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn mixed_case_credentials_survive_redacted_save() {
        let dir = std::env::temp_dir().join(new_token());
        fs::create_dir_all(&dir).unwrap();
        let store = ConfigStore::new(dir.join("config.json"));
        let input = json!({"Lan":{"Token":"PRIVATE1"},"Mail":{"Accounts":[{"Host":"mail","Username":"user","Password":"PRIVATE2"}]},"Mqtt":{"Password":"PRIVATE3"}});
        fs::write(store.path(), input.to_string()).unwrap();
        let (body, version) = store.get_settings_json(false);
        assert!(!body.contains("PRIVATE"));
        store.save_settings(&body, Some(version), &[8765]).unwrap();
        let (saved, _) = store.get_live();
        assert_eq!(saved["lan"]["token"], "PRIVATE1");
        assert_eq!(saved["mail"]["accounts"][0]["password"], "PRIVATE2");
        assert_eq!(saved["mqtt"]["password"], "PRIVATE3");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_roundtrip_and_phone_projection() {
        let dir = std::env::temp_dir().join(format!("phonebox-config-{}", new_token()));
        fs::create_dir_all(&dir).unwrap();
        let store = ConfigStore::new(dir.join("config.json"));
        let mut input = json!({
            "pages":[{"id":"p","idleSec":40,"appearance":{"color":"red"},"widgets":[
                {"type":"command","landscapeHidden":true,"options":{"commandUnix":"PRIVATE","title":"hi"}},
                {"type":"stack","options":{"widgets":"[{\"type\":\"command\",\"options\":{\"command\":\"PRIVATE\"}}]"}}]},
                {"id":"q","widgets":[]}],
            "phones":[{"id":"test","pages":["p"],"homePage":"p"}],
            "shortcuts":[{"id":"key","cmd":"PRIVATE","args":"PRIVATE","steps":["PRIVATE"],"longPress":"other","cycle":["other"],"stateKey":"state","offCmd":"PRIVATE","cwd":"PRIVATE"}],
            "cameras":{"sources":[{"id":"demo","kind":"tab","url":"PRIVATE","name":"PRIVATE"}]},
            "rules":[{"name":"rule","match":"PRIVATE"}],"charge":{"entity":"PRIVATE"}
        });
        for (section, list, secret, _) in ROW_SECRETS {
            input[section][list] = json!([{"host":"one","serial":"a","username":"name",secret:"PRIVATE"},{"host":"two","serial":"b","username":"name",secret:"second"}]);
        }
        fs::write(store.path(), input.to_string()).unwrap();
        store.persist_generated().unwrap();
        let (body, version) = store.get_settings_json(true);
        let mut settings: Value = serde_json::from_str(&body).unwrap();
        for (section, list, secret, flag) in ROW_SECRETS {
            let rows = settings[section][list].as_array_mut().unwrap();
            assert!(rows[0][secret].is_null() && rows[0][flag] == true);
            rows.reverse();
        }
        store
            .save_settings(&settings.to_string(), Some(version), &[8765])
            .unwrap();
        let (saved, _) = store.get_live();
        for (section, list, secret, flag) in ROW_SECRETS {
            assert_eq!(saved[section][list][1][secret], "PRIVATE");
            assert!(saved[section][list][1].get(flag).is_none());
            settings[section][list][0][secret] = json!("");
            settings[section][list][1]["host"] = json!("new");
        }
        for (k, v) in input["shortcuts"][0].as_object().unwrap() {
            assert_eq!(&saved["shortcuts"][0][k], v);
        }
        assert_eq!(saved["pages"][0]["widgets"][0]["landscapeHidden"], true);
        let body = store.get_public_config_json(Some("test"));
        assert!(!body.contains("PRIVATE"));
        let response: Value = serde_json::from_str(&body).unwrap();
        assert_eq!(response["config"]["cameras"][0]["screen"], true);
        assert_eq!(response["config"]["shortcuts"][0]["hold"], true);
        assert_eq!(response["config"]["pages"].as_array().unwrap().len(), 1);
        assert_eq!(
            response["config"]["pages"][0]["widgets"][0]["options"],
            json!({"title":"hi"})
        );
        store
            .save_settings(&settings.to_string(), None, &[8765])
            .unwrap();
        let (saved, _) = store.get_live();
        for (section, list, secret, _) in ROW_SECRETS {
            assert_eq!(saved[section][list][0][secret], "");
            assert!(saved[section][list][1][secret].is_null());
        }
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn public_config_cache_hits_and_invalidates_on_save() {
        let dir = std::env::temp_dir().join(format!("phonebox-pcache-{}", new_token()));
        fs::create_dir_all(&dir).unwrap();
        let store = ConfigStore::new(dir.join("config.json"));
        fs::write(
            store.path(),
            json!({"weather":{"city":"Tokyo"},"pages":[{"id":"p1","widgets":[]}]}).to_string(),
        )
        .unwrap();
        let first = store.get_public_config_json(None);
        let second = store.get_public_config_json(None);
        assert_eq!(first, second);
        assert!(first.contains("Tokyo"));

        let (body, ver) = store.get_settings_json(true);
        let mut settings: Value = serde_json::from_str(&body).unwrap();
        settings["weather"]["city"] = json!("Kyoto");
        store
            .save_settings(&settings.to_string(), Some(ver), &[8765])
            .unwrap();

        let third = store.get_public_config_json(None);
        assert!(third.contains("Kyoto"));
        assert!(!third.contains("Tokyo"));
        fs::remove_dir_all(dir).unwrap();
    }
}
