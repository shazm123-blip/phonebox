//! Narrow phone-side widget write paths (`NoteEdit.cs`, `ChecklistEdit.cs`) and per-phone widget
//! resolution (`PanelWidgets.cs`) including Smart Stack cards (`pageId/stackId:cardId`).

use serde_json::{Map, Value, json};

use crate::{CONFLICT_ERROR, ConfigStore};

pub const NOTE_MAX_LEN: usize = 500;
pub const CHECKLIST_MAX_LEN: usize = 120;
pub const CHECKLIST_MAX_ITEMS: usize = 50;
pub const CHECKLIST_DEFAULT: &[&str] = &["Water the plants", "Stretch", "Inbox zero"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteEditResult {
    pub status: u16,
    pub error: Option<String>,
    pub version: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChecklistEditResult {
    pub status: u16,
    pub error: Option<String>,
    pub version: Option<String>,
    pub items: Option<Vec<String>>,
}

/// Exact port of `NoteEdit.Apply` (`agent/PhoneBox.Agent/NoteEdit.cs`).
pub fn apply_note_edit(
    cfg: &ConfigStore,
    page_id: &str,
    widget_id: &str,
    text: Option<&str>,
    expected_version: Option<i64>,
    our_ports: &[u16],
) -> NoteEditResult {
    let Some(text) = text else {
        return NoteEditResult {
            status: 400,
            error: Some("text expected".to_string()),
            version: None,
        };
    };
    if text.encode_utf16().count() > NOTE_MAX_LEN {
        return NoteEditResult {
            status: 400,
            error: Some("text too long".to_string()),
            version: None,
        };
    }

    let (mut copy, live_version) = cfg.get_live();
    let version = expected_version.unwrap_or(live_version);
    let Some(widget) = find_widget_mut(&mut copy, page_id, widget_id) else {
        return NoteEditResult {
            status: 404,
            error: Some("widget not found".to_string()),
            version: None,
        };
    };
    if widget.get("type").and_then(Value::as_str) != Some("note") {
        return NoteEditResult {
            status: 400,
            error: Some("option not allowed".to_string()),
            version: None,
        };
    }
    set_widget_option(widget, "text", json!(text));
    let body = serde_json::to_string(&Value::Object(copy)).unwrap_or_default();
    match cfg.save_settings(&body, Some(version), our_ports) {
        Ok(saved_ver) => NoteEditResult {
            status: 200,
            error: None,
            version: Some(saved_ver.to_string()),
        },
        Err((409, msg)) => NoteEditResult {
            status: 409,
            error: Some(msg),
            version: None,
        },
        Err((_, msg)) => NoteEditResult {
            status: 400,
            error: Some(msg),
            version: None,
        },
    }
}

/// Exact port of `ChecklistEdit.Read` (`ChecklistEdit.cs:27-37`).
pub fn read_checklist_items(widget: &Map<String, Value>) -> Vec<String> {
    let opt = widget.get("options").and_then(|o| o.get("items"));
    match opt {
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(|e| match e {
                Value::String(s) => Some(s.clone()),
                Value::Number(_) | Value::Bool(_) => Some(e.to_string()),
                _ => None,
            })
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
            .collect(),
        Some(Value::String(s)) => s
            .split('\n')
            .map(|line| line.trim().to_string())
            .filter(|line| !line.is_empty())
            .collect(),
        _ => CHECKLIST_DEFAULT.iter().map(|s| (*s).to_string()).collect(),
    }
}

/// Exact port of `ChecklistEdit.TextError` (`ChecklistEdit.cs:43-51`).
pub fn checklist_text_error(text: Option<&str>) -> Option<&'static str> {
    let text = text?;
    if text
        .chars()
        .any(|c| c.is_control() || c == '\u{2028}' || c == '\u{2029}')
    {
        return Some("text has a line break or control character");
    }
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Some("text is empty");
    }
    if trimmed.encode_utf16().count() > CHECKLIST_MAX_LEN {
        return Some("text too long");
    }
    None
}

/// Exact port of `ChecklistEdit.Apply` (`agent/PhoneBox.Agent/ChecklistEdit.cs`).
#[allow(clippy::too_many_arguments)]
pub fn apply_checklist_edit(
    cfg: &ConfigStore,
    page_id: &str,
    widget_id: &str,
    op: Option<&str>,
    index: Option<&str>,
    text: Option<&str>,
    expect: Option<&str>,
    expected_version: Option<i64>,
    our_ports: &[u16],
) -> ChecklistEditResult {
    let fail = |status: u16, msg: &str| ChecklistEditResult {
        status,
        error: Some(msg.to_string()),
        version: None,
        items: None,
    };

    let Some(version) = expected_version else {
        return fail(400, "version is missing");
    };
    let Some(op) = op.filter(|o| matches!(*o, "add" | "rename" | "remove")) else {
        return fail(400, "op must be add, rename or remove");
    };
    if matches!(op, "add" | "rename") {
        if text.is_none() {
            return fail(400, "text expected");
        }
        if let Some(bad) = checklist_text_error(text) {
            return fail(400, bad);
        }
    }
    let mut at: usize = 0;
    if matches!(op, "rename" | "remove") {
        let parsed = index
            .filter(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
            .and_then(|s| s.parse::<usize>().ok());
        let Some(idx) = parsed else {
            return fail(400, "index expected");
        };
        at = idx;
        if expect.is_none() {
            return fail(400, "expect is missing");
        }
    }

    let (mut copy, live_version) = cfg.get_live();
    let Some(widget) = find_widget_mut(&mut copy, page_id, widget_id) else {
        return fail(404, "widget not found");
    };
    if widget.get("type").and_then(Value::as_str) != Some("checklist") {
        return fail(400, "option not allowed");
    }
    if version != live_version {
        return fail(409, CONFLICT_ERROR);
    }

    let mut list = read_checklist_items(widget);
    if matches!(op, "rename" | "remove")
        && (at >= list.len() || list[at] != expect.unwrap_or("").trim())
    {
        return fail(409, "the list changed");
    }
    match op {
        "add" => {
            if list.len() >= CHECKLIST_MAX_ITEMS {
                return fail(400, "too many items");
            }
            list.push(text.unwrap_or("").trim().to_string());
        }
        "rename" => {
            list[at] = text.unwrap_or("").trim().to_string();
        }
        _ => {
            list.remove(at);
        }
    }

    set_widget_option(widget, "items", json!(list));
    let body = serde_json::to_string(&Value::Object(copy)).unwrap_or_default();
    match cfg.save_settings(&body, Some(version), our_ports) {
        Ok(saved_ver) => ChecklistEditResult {
            status: 200,
            error: None,
            version: Some(saved_ver.to_string()),
            items: Some(list),
        },
        Err((409, msg)) => ChecklistEditResult {
            status: 409,
            error: Some(msg),
            version: None,
            items: None,
        },
        Err((_, msg)) => ChecklistEditResult {
            status: 400,
            error: Some(msg),
            version: None,
            items: None,
        },
    }
}

fn find_widget_mut<'a>(
    cfg: &'a mut Map<String, Value>,
    page_id: &str,
    widget_id: &str,
) -> Option<&'a mut Map<String, Value>> {
    let pages = cfg.get_mut("pages")?.as_array_mut()?;
    let page = pages
        .iter_mut()
        .find(|p| p.get("id").and_then(Value::as_str) == Some(page_id))?;
    let widgets = page.get_mut("widgets")?.as_array_mut()?;
    widgets
        .iter_mut()
        .find(|w| w.get("id").and_then(Value::as_str) == Some(widget_id))?
        .as_object_mut()
}

fn set_widget_option(widget: &mut Map<String, Value>, key: &str, val: Value) {
    let entry = widget
        .entry("options".to_string())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    if let Some(opts) = entry.as_object_mut() {
        opts.insert(key.to_string(), val);
    }
}

/// Exact port of `PanelWidgets.Find` (`agent/PhoneBox.Agent/PanelWidgets.cs`).
///
/// Looks up `"pageId/widgetId"` or Smart Stack card `"pageId/stackId:cardId"` among the enabled
/// pages shown by `device_id`, returning its options object if the widget's type matches `kind`.
pub fn find_panel_widget_options(
    cfg: &Map<String, Value>,
    device_id: Option<&str>,
    key: Option<&str>,
    kind: &str,
) -> Option<Map<String, Value>> {
    let key = key?.trim();
    if key.is_empty() {
        return None;
    }
    let all_pages = cfg.get("pages").and_then(Value::as_array)?;
    let selected: Option<Vec<&str>> = device_id
        .map(str::trim)
        .filter(|id| !id.is_empty())
        .and_then(|id| {
            cfg.get("phones")
                .and_then(Value::as_array)?
                .iter()
                .find(|p| p.get("id").and_then(Value::as_str) == Some(id))
                .and_then(|p| p.get("pages").and_then(Value::as_array))
                .map(|arr| arr.iter().filter_map(Value::as_str).collect::<Vec<_>>())
                .filter(|v| !v.is_empty())
        });
    let filtered = selected.as_ref().is_some_and(|sel| {
        all_pages.iter().any(|p| {
            p.get("id")
                .and_then(Value::as_str)
                .is_some_and(|pid| sel.contains(&pid))
        })
    });

    for page in all_pages {
        let Some(pobj) = page.as_object() else {
            continue;
        };
        if pobj.get("enabled").and_then(Value::as_bool) == Some(false) {
            continue;
        }
        let Some(pid) = pobj.get("id").and_then(Value::as_str) else {
            continue;
        };
        if filtered && selected.as_ref().is_some_and(|sel| !sel.contains(&pid)) {
            continue;
        }
        let Some(widgets) = pobj.get("widgets").and_then(Value::as_array) else {
            continue;
        };
        for w in widgets {
            let Some(wobj) = w.as_object() else {
                continue;
            };
            let Some(wid) = wobj.get("id").and_then(Value::as_str) else {
                continue;
            };
            let Some(wtype) = wobj.get("type").and_then(Value::as_str) else {
                continue;
            };
            if wtype == kind && format!("{pid}/{wid}") == key {
                return Some(
                    wobj.get("options")
                        .and_then(Value::as_object)
                        .cloned()
                        .unwrap_or_default(),
                );
            }
            if wtype == "stack" {
                let raw_children = wobj.get("options").and_then(|o| o.get("widgets")).cloned();
                let parsed = match raw_children {
                    Some(Value::String(s)) => serde_json::from_str::<Value>(&s).ok(),
                    other => other,
                };
                if let Some(Value::Array(arr)) = parsed {
                    for (idx, child) in arr.into_iter().take(12).enumerate() {
                        let Some(cobj) = child.as_object() else {
                            continue;
                        };
                        let enabled = cobj.get("enabled").and_then(Value::as_bool) != Some(false)
                            && cobj.get("active").and_then(Value::as_bool) != Some(false);
                        if !enabled {
                            continue;
                        }
                        let Some(ctype) = cobj.get("type").and_then(Value::as_str) else {
                            continue;
                        };
                        if ctype != kind {
                            continue;
                        }
                        let cid = cobj
                            .get("id")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                            .unwrap_or_else(|| format!("card-{idx}"));
                        if format!("{pid}/{wid}:{cid}") == key {
                            return Some(
                                cobj.get("options")
                                    .and_then(Value::as_object)
                                    .cloned()
                                    .unwrap_or_default(),
                            );
                        }
                    }
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn note_and_checklist_edits_honor_validation_and_conflicts() {
        let dir = std::env::temp_dir().join(format!("pb-widget-edit-{}", crate::new_token()));
        fs::create_dir_all(&dir).unwrap();
        let cfg_path = dir.join("config.json");
        let initial = json!({
            "pages": [{
                "id": "p1",
                "enabled": true,
                "widgets": [
                    { "id": "n1", "type": "note", "options": { "text": "hello" } },
                    { "id": "c1", "type": "checklist", "options": {} },
                    {
                        "id": "s1",
                        "type": "stack",
                        "options": {
                            "widgets": [
                                { "id": "lyr1", "type": "lyrics", "enabled": true, "options": { "lookup": true } }
                            ]
                        }
                    }
                ]
            }]
        });
        fs::write(&cfg_path, initial.to_string()).unwrap();
        let store = ConfigStore::new(cfg_path);

        // Note edit OK
        let (_, ver) = store.get_live();
        let r = apply_note_edit(&store, "p1", "n1", Some("updated note"), Some(ver), &[8765]);
        assert_eq!(r.status, 200);
        assert!(r.version.is_some());
        // Wrong type -> 400
        let bad = apply_note_edit(&store, "p1", "c1", Some("x"), None, &[8765]);
        assert_eq!(bad.status, 400);
        // Too long -> 400
        let long = "a".repeat(501);
        assert_eq!(
            apply_note_edit(&store, "p1", "n1", Some(&long), None, &[8765]).status,
            400
        );

        // Checklist add -> rename -> remove
        let (_, ver2) = store.get_live();
        let add = apply_checklist_edit(
            &store,
            "p1",
            "c1",
            Some("add"),
            None,
            Some("Buy milk"),
            None,
            Some(ver2),
            &[8765],
        );
        assert_eq!(add.status, 200);
        assert_eq!(add.items.as_ref().unwrap().len(), 4);
        assert_eq!(add.items.as_ref().unwrap()[3], "Buy milk");

        let ver3: i64 = add.version.unwrap().parse().unwrap();
        // Wrong expect -> 409
        let conflict = apply_checklist_edit(
            &store,
            "p1",
            "c1",
            Some("rename"),
            Some("3"),
            Some("Buy oat milk"),
            Some("Wrong"),
            Some(ver3),
            &[8765],
        );
        assert_eq!(conflict.status, 409);

        let ren = apply_checklist_edit(
            &store,
            "p1",
            "c1",
            Some("rename"),
            Some("3"),
            Some("Buy oat milk"),
            Some("Buy milk"),
            Some(ver3),
            &[8765],
        );
        assert_eq!(ren.status, 200);
        assert_eq!(ren.items.as_ref().unwrap()[3], "Buy oat milk");

        let ver4: i64 = ren.version.unwrap().parse().unwrap();
        let rem = apply_checklist_edit(
            &store,
            "p1",
            "c1",
            Some("remove"),
            Some("3"),
            None,
            Some("Buy oat milk"),
            Some(ver4),
            &[8765],
        );
        assert_eq!(rem.status, 200);
        assert_eq!(rem.items.as_ref().unwrap().len(), 3);

        // Smart Stack PanelWidgets lookup
        let (live, _) = store.get_live();
        let opts = find_panel_widget_options(&live, None, Some("p1/s1:lyr1"), "lyrics").unwrap();
        assert_eq!(opts.get("lookup").and_then(Value::as_bool), Some(true));
        assert!(find_panel_widget_options(&live, None, Some("p1/s1:missing"), "lyrics").is_none());

        let _ = fs::remove_dir_all(&dir);
    }
}
