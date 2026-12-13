//! AI coding session monitoring, quota tracking, phone approvals, and IDE/CLI hooks.

pub mod ai_activity;
pub mod always;
pub mod antigravity;
pub mod antigravity_sessions;
pub mod approvals;
pub mod claude_quota;
pub mod codex_quota;
pub mod codexbar;
pub mod copilot;
pub mod github;
pub mod github_stars;
pub mod grok_quota;
pub mod hooks;
pub mod http_client;
pub mod http_pool;
pub mod quotas;
pub mod sessions;
pub mod time_util;
pub mod usage;
pub mod vibe_quota;

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;
    use std::sync::Arc;

    #[test]
    fn iso_parser_and_streaming_for_each_line_work() {
        assert_eq!(
            time_util::parse_iso_ms("2026-12-12T01:47:42.716Z"),
            Some(1_797_040_062_716)
        );
        assert_eq!(
            time_util::parse_iso_ms("2026-12-12T09:47:42.716+08:00"),
            Some(1_797_040_062_716)
        );

        let data = b"line1\n0123456789overflow\nline3\nincomplete";
        let mut cursor = Cursor::new(data.as_slice());
        let mut seen = Vec::new();
        let consumed = sessions::for_each_line(&mut cursor, 8, |line| {
            seen.push(String::from_utf8_lossy(line).into_owned());
        });
        assert_eq!(seen, vec!["line1", "line3"]);
        assert_eq!(
            consumed as usize,
            b"line1\n0123456789overflow\nline3\n".len()
        );
    }

    #[test]
    fn codex_session_monitor_reads_host_sessions_and_work_feed_shape() {
        let tmp = std::env::temp_dir().join(format!("pb-ai-sess-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.join("config.json")));
        let mon = sessions::SessionMonitor::new(cfg);
        let feed = mon.build_work_feed(false);
        assert!(feed.get("sessions").and_then(|v| v.as_array()).is_some());
        assert_eq!(feed["github"], serde_json::Value::Null);
        assert_eq!(feed["hermes"], serde_json::Value::Null);
        assert_eq!(feed["workbuddy"]["installed"], false);
        assert_eq!(feed["workbuddy"]["progressDetail"], "off");
        assert_eq!(mon.conversation_for_phone("claude:abc")["enabled"], false);
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn quota_monitor_formats_and_rolls_limits_like_dotnet() {
        assert_eq!(quotas::format_thousands(66312), "66,312");
        assert_eq!(quotas::format_thousands(1000000), "1,000,000");

        let p = quotas::QuotaProvider {
            id: "codex".to_string(),
            name: "Codex".to_string(),
            plan: "Plus".to_string(),
            limits: vec![
                quotas::QuotaLimit {
                    label: "5-hour".to_string(),
                    percent: 100.0,
                    resets_at: Some(2000),
                    window_sec: Some(18000),
                    severity: "critical".to_string(),
                    reset_description: None,
                    delta_percent: None,
                    expected_percent: None,
                    pace_on_track: None,
                },
                quotas::QuotaLimit {
                    label: "Weekly".to_string(),
                    percent: 17.0,
                    resets_at: Some(1000),
                    window_sec: Some(604800),
                    severity: "normal".to_string(),
                    reset_description: None,
                    delta_percent: None,
                    expected_percent: None,
                    pace_on_track: None,
                },
            ],
            extra: Some("Limit reached · Credits: 66,312".to_string()),
            updated_at: Some(1500),
            error: None,
            codex: None,
            source: "local".to_string(),
        };
        let r = quotas::rolled(p.clone(), 1500);
        assert_eq!(r.limits[0].percent, 100.0);
        assert_eq!(r.limits[1].percent, 0.0);
        assert_eq!(r.limits[1].resets_at, None);
        // 5-hour still 100% -> keeps Limit reached
        assert_eq!(r.extra.as_deref(), Some("Limit reached · Credits: 66,312"));
        // Both windows rolled past 2000 -> strips "Limit reached · " cleanly without leading space
        let r2 = quotas::rolled(p.clone(), 2500);
        assert_eq!(r2.limits[0].percent, 0.0);
        assert_eq!(r2.extra.as_deref(), Some("Credits: 66,312"));
        // "Limit reached" without credits -> None
        let mut p_only = p;
        p_only.extra = Some("Limit reached".to_string());
        assert_eq!(quotas::rolled(p_only, 2500).extra, None);
        let json_str = serde_json::to_string(&r).expect("json");
        assert!(
            json_str.contains("\"percent\":100,"),
            "no .0 on integer percent: {json_str}"
        );
        assert!(
            json_str.contains("\"percent\":0,"),
            "no .0 on 0 percent: {json_str}"
        );

        let mon = quotas::QuotaMonitor::new();
        let resp = mon.api_response();
        assert!(resp.get("providers").and_then(|v| v.as_array()).is_some());
        assert_eq!(resp["overview"], serde_json::Value::Null);
    }

    #[tokio::test]
    async fn approval_store_ask_decide_and_withdraw_work() {
        let tmp = std::env::temp_dir().join(format!("pb-ai-appr-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.join("config.json")));
        let push = pb_push::PushStore::new(tmp.join("data.json"));
        let store = approvals::ApprovalStore::new(push, cfg);
        assert!(!store.phone_connected());
        store.mark_phone_seen();
        assert!(store.phone_connected());
        assert_eq!(store.link_via(false), Some("Wi-Fi"));
        assert_eq!(store.link_via(true), Some("USB"));

        let now = time_util::now_epoch_ms();
        let a = approvals::Approval {
            id: "test01".to_string(),
            source: "Claude Code".to_string(),
            session: "s1".to_string(),
            project: "PhoneBox".to_string(),
            cwd: "/tmp".to_string(),
            tool: "Bash".to_string(),
            detail: "echo hi".to_string(),
            description: None,
            created_at: now,
            expires_at: now + 5000,
            kind: "permission".to_string(),
            options: None,
            custom: false,
            always: false,
            always_not_before: 0,
            always_pattern: None,
            high_risk: false,
            reply: false,
            untitled_project: None,
        };
        let store_bg = Arc::clone(&store);
        let waiter = tokio::spawn(async move { store_bg.ask(a).await });
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert_eq!(store.snapshot().len(), 1);
        assert!(!store.decide("test01", "always", None)); // always=false rejected
        assert!(store.decide("test01", "allow", None));
        assert_eq!(waiter.await.expect("join"), Some("allow".to_string()));
        assert!(store.snapshot().is_empty());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn all_five_hook_status_shapes_match_recorded_bodies_and_install_roundtrip() {
        let tmp_cfg = std::env::temp_dir().join(format!("pb-ai-hook-cfg-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp_cfg);
        let cfg = pb_config::ConfigStore::new(tmp_cfg.join("config.json"));
        let (live, _) = cfg.get_live();

        let checks = [
            ("api-claude-hook-get.body", hooks::claude_status(&live)),
            ("api-codex-hook-get.body", hooks::codex_status()),
            ("api-cursor-hook-get.body", hooks::cursor_status()),
            ("api-pi-hook-get.body", hooks::pi_status()),
            ("api-workbuddy-hook-get.body", hooks::workbuddy_status()),
        ];
        for (file, actual_val) in checks {
            assert!(
                actual_val
                    .get("installed")
                    .and_then(|v| v.as_bool())
                    .is_some(),
                "missing installed bool for {file}"
            );
            let recorded_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join(format!("../app-cases/http/{file}"));
            if recorded_path.exists() {
                let expected = std::fs::read_to_string(&recorded_path).expect(file);
                let actual = pb_config::jsonc::to_dotnet_json(&actual_val, false, true);
                assert_eq!(actual, expected, "hook status mismatch for {file}");
            }
        }
        let _ = std::fs::remove_dir_all(&tmp_cfg);

        // Install / remove round-trip in isolated temp file
        let tmp = std::env::temp_dir().join(format!("pb-ai-hooks-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let claude_f = tmp.join("settings.json");
        std::fs::write(&claude_f, r#"{"theme":"dark"}"#).expect("seed");
        hooks::configure_claude_style(true, 8765, 120, &claude_f, hooks::CLAUDE_ENDPOINT)
            .expect("install");
        assert!(hooks::claude_style_installed(
            &claude_f,
            hooks::CLAUDE_ENDPOINT
        ));
        hooks::configure_claude_style(false, 8765, 120, &claude_f, hooks::CLAUDE_ENDPOINT)
            .expect("remove");
        assert!(!hooks::claude_style_installed(
            &claude_f,
            hooks::CLAUDE_ENDPOINT
        ));

        let cursor_f = tmp.join("hooks.json");
        hooks::cursor_configure(true, 8765, 120, &cursor_f).expect("cursor install");
        let txt = std::fs::read_to_string(&cursor_f).expect("read");
        assert!(txt.contains("beforeShellExecution") && txt.contains("beforeMCPExecution"));
        hooks::cursor_configure(false, 8765, 120, &cursor_f).expect("cursor remove");
        let _ = std::fs::remove_dir_all(&tmp);
        assert!(approvals::macos_idle_seconds() >= 0.0);
    }

    #[test]
    fn ai_activity_classification_state_machine_and_pet_hook_roundtrip() {
        let tracker = ai_activity::AiActivityTracker::new();
        assert_eq!(
            ai_activity::decide(&serde_json::json!({
                "hook_event_name": "PreToolUse",
                "tool_name": "Read"
            })),
            Some("reading")
        );
        assert_eq!(
            ai_activity::decide(&serde_json::json!({
                "hook_event_name": "PreToolUse",
                "tool_name": "WebSearch"
            })),
            Some("searching")
        );
        assert_eq!(
            ai_activity::decide(&serde_json::json!({
                "hook_event_name": "PreToolUse",
                "tool_name": "Bash",
                "tool_input": { "command": "cargo test --lib" }
            })),
            Some("testing")
        );
        assert_eq!(
            ai_activity::decide(&serde_json::json!({
                "hook_event_name": "PostToolUse",
                "tool_name": "Bash",
                "tool_input": { "command": "pytest -q" },
                "tool_response": "2 passed"
            })),
            Some("tests_ok")
        );
        assert_eq!(
            ai_activity::decide(&serde_json::json!({
                "hook_event_name": "PostToolUse",
                "tool_name": "Bash",
                "tool_input": { "command": "pytest -q" },
                "tool_response": "1 failed in 0.2s"
            })),
            Some("tests_fail")
        );

        tracker.record_at(
            &serde_json::json!({
                "session_id": "s1",
                "hook_event_name": "PostToolUse",
                "tool_name": "Bash",
                "tool_input": { "command": "cargo test" },
                "tool_response": "ok"
            }),
            10_000,
        );
        assert_eq!(tracker.of("s1", 11_000), (Some("tests_ok"), Some(10_000)));
        assert_eq!(tracker.of("s1", 15_000), (Some("thinking"), None));
        tracker.record_at(
            &serde_json::json!({ "session_id": "s1", "hook_event_name": "Stop" }),
            16_000,
        );
        assert_eq!(tracker.of("s1", 16_500), (None, None));

        // Pet hook install / remove roundtrip
        let tmp = std::env::temp_dir().join(format!("pb-pet-hook-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let settings = tmp.join("settings.json");
        std::fs::write(&settings, r#"{"theme":"dark"}"#).expect("seed");
        assert!(!ai_activity::pet_installed(&settings));
        ai_activity::configure_pet_file(true, 8765, &settings).expect("install pet hook");
        assert!(ai_activity::pet_installed(&settings));
        let txt = std::fs::read_to_string(&settings).expect("read");
        assert!(txt.contains("/api/hooks/claude/activity"));
        assert!(txt.contains("\"matcher\": \"*\""));
        ai_activity::configure_pet_file(false, 8765, &settings).expect("remove pet hook");
        assert!(!ai_activity::pet_installed(&settings));
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[tokio::test]
    async fn copilot_approvals_claude_stop_and_workbuddy_elicitation() {
        let tmp = std::env::temp_dir().join(format!("pb-ai-edge-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg_path = tmp.join("config.json");
        std::fs::write(
            &cfg_path,
            r#"{
                "claude": { "phoneApprovals": true, "replyOnStop": true, "shareConversation": true, "timeoutSec": 30 },
                "workBuddy": { "phoneApprovals": true, "answerElicitations": true, "timeoutSec": 30 },
                "pages": [{ "id": "p1", "enabled": true, "widgets": [{ "type": "sessions", "options": { "workBuddyApprovals": true } }] }]
            }"#,
        )
        .expect("write cfg");
        let cfg = Arc::new(pb_config::ConfigStore::new(cfg_path));
        let push = pb_push::PushStore::new(tmp.join("data.json"));
        let approvals = approvals::ApprovalStore::new(push, Arc::clone(&cfg));
        let sessions = sessions::SessionMonitor::new(Arc::clone(&cfg));
        let copilot = copilot::CopilotApprovals::new(
            Arc::clone(&cfg),
            Arc::clone(&approvals),
            Arc::clone(&sessions),
        );

        approvals.mark_phone_seen();

        // 1. Copilot create + poll + phone allow + history
        let uuid = "11111111-2222-3333-4444-555555555555";
        let created = copilot
            .create(
                serde_json::json!({
                    "request_id": uuid,
                    "tool_name": "bash",
                    "session_id": "cs1",
                    "cwd": "/tmp/demo",
                    "tool_args": { "command": "echo hi", "requestSandboxBypass": true },
                    "timeout_sec": 30
                })
                .to_string()
                .as_bytes(),
            )
            .expect("create copilot");
        assert_eq!(created["status"], "pending");
        assert!(copilot.poll(uuid, "wrong").is_none());
        assert!(copilot.poll(uuid, "cs1").is_some());
        // Duplicate UUID rejected with 409
        let dup = copilot.create(
            serde_json::json!({ "request_id": uuid, "tool_name": "bash" })
                .to_string()
                .as_bytes(),
        );
        assert_eq!(dup.unwrap_err().status, 409);

        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let cards = approvals.snapshot();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].source, "Copilot CLI");
        assert!(cards[0].high_risk);
        assert!(
            cards[0]
                .description
                .as_deref()
                .unwrap_or("")
                .starts_with("Asks to run outside the sandbox.")
        );
        assert!(approvals.decide(&cards[0].id, "allow", None));
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let done = copilot.poll(uuid, "cs1").expect("poll done");
        assert_eq!(done["status"], "approved");
        assert_eq!(done["decision"], "approved");
        assert_eq!(copilot.history()["items"].as_array().unwrap().len(), 1);

        // 2. Copilot cancel
        let uuid2 = "aaaaaaaa-bbbb-cccc-dddd-eeeeeeeeeeee";
        copilot
            .create(
                serde_json::json!({ "request_id": uuid2, "tool_name": "view", "session_id": "s2" })
                    .to_string()
                    .as_bytes(),
            )
            .expect("create2");
        tokio::time::sleep(std::time::Duration::from_millis(30)).await;
        assert!(copilot.cancel(uuid2, "s2"));
        let cancelled = copilot.poll(uuid2, "s2").expect("cancelled");
        assert_eq!(cancelled["status"], "denied");
        assert_eq!(cancelled["reason"], "cancelled");

        // 3. Claude Stop reply
        let cfg_c = Arc::clone(&cfg);
        let appr_c = Arc::clone(&approvals);
        let sess_c = Arc::clone(&sessions);
        let stop_task = tokio::spawn(async move {
            hooks::handle_claude_stop(
                &serde_json::json!({
                    "session_id": "cl1",
                    "cwd": "/tmp/demo",
                    "last_assistant_message": "All done!"
                }),
                &cfg_c,
                &appr_c,
                &sess_c,
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let cards = approvals.snapshot();
        assert_eq!(cards.len(), 1);
        assert!(cards[0].reply);
        assert_eq!(cards[0].detail, "All done!");
        assert!(approvals.decide(&cards[0].id, "answer", Some("Run cargo test")));
        let stop_res = stop_task.await.expect("join stop").expect("reply json");
        assert_eq!(stop_res["decision"], "block");
        assert_eq!(stop_res["reason"], "Run cargo test");

        // 4. WorkBuddy Elicitation (enum choice)
        let cfg_w = Arc::clone(&cfg);
        let appr_w = Arc::clone(&approvals);
        let sess_w = Arc::clone(&sessions);
        let wb_task = tokio::spawn(async move {
            hooks::handle_workbuddy_elicitation(
                &serde_json::json!({
                    "session_id": "wb1",
                    "message": "Pick a deploy env",
                    "requested_schema": {
                        "type": "object",
                        "properties": {
                            "env": { "type": "string", "enum": ["staging", "prod"] }
                        }
                    }
                }),
                &cfg_w,
                &appr_w,
                &sess_w,
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let cards = approvals.snapshot();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].source, "WorkBuddy");
        assert_eq!(cards[0].session, ""); // privacy: never leaves host
        assert!(approvals.decide(&cards[0].id, "answer", Some("staging")));
        let wb_res = wb_task.await.expect("join wb").expect("wb json");
        assert_eq!(wb_res["hookSpecificOutput"]["action"], "accept");
        assert_eq!(wb_res["hookSpecificOutput"]["content"]["env"], "staging");

        // 5. Claude AskUserQuestion interactive answer + WorkBuddy permission switches & deny message
        let cfg_q_path = tmp.join("config_q.json");
        std::fs::write(
            &cfg_q_path,
            r#"{
                "claude": { "phoneApprovals": true, "answerQuestions": true, "typedAnswers": true, "timeoutSec": 30 },
                "workBuddy": { "phoneApprovals": true, "alwaysAllow": true, "alwaysCountdownSec": 0, "timeoutSec": 30 },
                "pages": [{ "id": "p1", "enabled": true, "widgets": [{ "type": "sessions", "options": { "workBuddyApprovals": true } }] }]
            }"#,
        )
        .expect("write cfg_q");
        let cfg_q = Arc::new(pb_config::ConfigStore::new(cfg_q_path));
        let appr_q = approvals::ApprovalStore::new(
            pb_push::PushStore::new(tmp.join("data_q.json")),
            Arc::clone(&cfg_q),
        );
        let sess_q = sessions::SessionMonitor::new(Arc::clone(&cfg_q));
        appr_q.mark_phone_seen();

        let (cq1, aq1, sq1) = (Arc::clone(&cfg_q), Arc::clone(&appr_q), Arc::clone(&sess_q));
        let q_task = tokio::spawn(async move {
            hooks::handle_claude_permission(
                &serde_json::json!({
                    "session_id": "clq1",
                    "cwd": "/tmp/demo",
                    "tool_name": "AskUserQuestion",
                    "tool_input": {
                        "questions": [{
                            "header": "Mode",
                            "question": "Which build?",
                            "options": [{ "label": "Debug" }, { "label": "Release" }]
                        }]
                    }
                }),
                &cq1,
                &aq1,
                &sq1,
                "Claude Code",
                Some("claude:"),
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let q_cards = appr_q.snapshot();
        assert_eq!(q_cards.len(), 1);
        assert_eq!(q_cards[0].kind, "question");
        assert!(!q_cards[0].high_risk);
        assert!(q_cards[0].custom);
        assert!(appr_q.decide(&q_cards[0].id, "answer", Some("Release")));
        let q_res = q_task.await.expect("join q").expect("q json");
        assert_eq!(q_res["hookSpecificOutput"]["decision"]["behavior"], "allow");
        assert_eq!(
            q_res["hookSpecificOutput"]["decision"]["updatedInput"]["answers"]["Which build?"],
            "Release"
        );

        // WorkBuddy deny includes exact message and honors workBuddy.alwaysAllow on read-only Read
        let (cq2, aq2, sq2) = (Arc::clone(&cfg_q), Arc::clone(&appr_q), Arc::clone(&sess_q));
        let wb_perm_task = tokio::spawn(async move {
            hooks::handle_workbuddy_permission(
                &serde_json::json!({
                    "session_id": "wbp1",
                    "cwd": "/tmp/demo",
                    "tool_name": "Read",
                    "tool_input": { "file_path": "/tmp/demo/README.md" }
                }),
                &cq2,
                &aq2,
                &sq2,
            )
            .await
        });
        tokio::time::sleep(std::time::Duration::from_millis(40)).await;
        let wb_cards = appr_q.snapshot();
        assert_eq!(wb_cards.len(), 1);
        assert!(wb_cards[0].always);
        assert!(appr_q.decide(&wb_cards[0].id, "deny", None));
        let wb_perm_res = wb_perm_task.await.expect("join wbp").expect("wbp json");
        assert_eq!(
            wb_perm_res["hookSpecificOutput"]["decision"]["behavior"],
            "deny"
        );
        assert_eq!(
            wb_perm_res["hookSpecificOutput"]["decision"]["message"],
            "Denied from the PhoneBox panel."
        );

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
