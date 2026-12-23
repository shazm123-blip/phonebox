pub mod pb_ai;
pub mod pb_assets;
pub mod pb_bridge;
pub mod pb_config;
pub mod pb_gate;
pub mod pb_mac;
pub mod pb_pair;
pub mod pb_push;
pub mod pb_sys;
pub mod pb_widgets;
pub mod phones;

use axum::Router;
use axum::http::StatusCode;
use axum::middleware;
use axum::routing::{any, get, post};

pub struct AppUnits {
    pub gate: pb_gate::GateState,
    pub cfg: pb_config::ConfigState,
    pub push: pb_push::PushState,
    pub pair: pb_pair::PairState,
    pub bridge: pb_bridge::BridgeState,
    pub sys: pb_sys::SysState,
    pub ai: pb_ai::AiState,
    pub mac: pb_mac::MacState,
    pub widgets: pb_widgets::WidgetsState,
}

fn config_router(cfg: pb_config::ConfigState) -> Router {
    Router::new()
        .route(
            "/api/settings",
            get(pb_config::get_settings).put(pb_config::put_settings),
        )
        .route(
            "/api/settings/",
            get(pb_config::get_settings).put(pb_config::put_settings),
        )
        .route(
            "/api/settings/font",
            get(pb_config::get_settings_font)
                .post(pb_config::post_settings_font)
                .delete(pb_config::delete_settings_font),
        )
        .route("/api/font", get(pb_config::get_font))
        .route("/api/wallpaper", get(pb_config::get_wallpaper))
        .route(
            "/api/settings/wallpaper",
            post(pb_config::post_settings_wallpaper).delete(pb_config::delete_settings_wallpaper),
        )
        .route("/api/sound/{kind}", get(pb_config::get_sound))
        .route(
            "/api/settings/sound",
            post(pb_config::post_settings_sound).delete(pb_config::delete_settings_sound),
        )
        .route(
            "/api/widget/{pageId}/{widgetId}/note",
            post(pb_config::post_widget_note),
        )
        .route(
            "/api/widget/{pageId}/{widgetId}/checklist",
            post(pb_config::post_widget_checklist),
        )
        .route(
            "/api/settings/shortcut-icon",
            post(pb_config::post_shortcut_icon).delete(pb_config::delete_shortcut_icon),
        )
        .route("/api/shortcuts/icon", get(pb_config::get_shortcut_icon))
        .route("/api/config", get(pb_config::get_config))
        .route("/api/phones", get(phones::get_phones))
        .route("/api/phones/{id}/disconnect", post(phones::disconnect))
        .route("/api/phones/{id}/allow", post(phones::allow))
        .route("/api/phone/battery", post(phones::battery))
        .route("/api/clipboard", get(pb_config::get_clipboard))
        .route("/api/charge", get(phones::get_charge))
        .route("/api/restart", post(pb_config::post_restart))
        .with_state(cfg)
}

pub fn router(u: AppUnits) -> Router {
    let AppUnits {
        gate,
        cfg,
        push,
        pair,
        bridge,
        sys,
        ai,
        mac,
        widgets,
    } = u;

    let latency_router = Router::new()
        .route("/api/latency", get(pb_gate::get_latency))
        .with_state(gate.clone());

    let pair_router = Router::new()
        .route("/api/lan", get(pb_pair::get_lan))
        .route("/api/wake/macs", get(pb_pair::get_wake_macs))
        .route("/api/pair", get(pb_pair::get_pair))
        .route("/api/pair/", get(pb_pair::get_pair))
        .route("/api/pair/start", post(pb_pair::post_pair_start))
        .route("/api/pair/cancel", post(pb_pair::post_pair_cancel))
        .route("/api/pair/status", get(pb_pair::get_pair_status))
        .route("/api/pair/claim", post(pb_pair::post_pair_claim))
        .route("/api/pair/{*sub}", get(pb_pair::pair_unknown_subpath))
        .with_state(pair);

    let bridge_router = Router::new()
        .route("/api/info", get(pb_bridge::get_info))
        .route("/api/adb/wifi/pair", post(pb_bridge::post_adb_wifi_pair))
        .route(
            "/api/adb/wifi/connect",
            post(pb_bridge::post_adb_wifi_connect),
        )
        .route("/api/adb/wifi/phone", post(pb_bridge::post_adb_wifi_phone))
        .route(
            "/api/adb/wifi/forget",
            post(pb_bridge::post_adb_wifi_forget),
        )
        .route(
            "/api/adb/wifi/disconnect",
            post(pb_bridge::post_adb_wifi_disconnect),
        )
        .route("/api/phone/open", post(pb_bridge::post_phone_open))
        .with_state(bridge);

    let sys_router = Router::new()
        .route("/api/procs", get(pb_sys::get_procs))
        .route("/api/procs/detail", get(pb_sys::get_procs_detail))
        .route("/api/procs/icon", get(pb_sys::get_procs_icon))
        .route("/api/procs/kill", post(pb_sys::post_procs_kill))
        .route("/api/apps", get(pb_sys::get_apps))
        .route("/api/apps/icon", get(pb_sys::get_apps_icon))
        .route("/api/apps/open", post(pb_sys::post_apps_open))
        .route("/api/network/adapters", get(pb_sys::get_network_adapters))
        .route("/api/thermal", get(pb_sys::get_thermal))
        .with_state(sys);

    let ai_router = Router::new()
        .route("/api/work", get(pb_ai::get_work))
        .route("/api/work/conversation", get(pb_ai::get_work_conversation))
        .route("/api/quotas", get(pb_ai::get_quotas))
        .route("/api/quotas/refresh", post(pb_ai::post_quota_refresh))
        .route("/api/ai-usage", get(pb_ai::get_ai_usage))
        .route("/ai-prices", get(pb_ai::price_editor))
        .route("/api/settings/ai-prices", get(pb_ai::get_prices).put(pb_ai::put_prices))
        .route("/api/github-stars", get(pb_ai::get_github_stars))
        .route("/api/approvals", get(pb_ai::get_approvals))
        .route("/api/approvals/{id}", post(pb_ai::post_approval_decide))
        .route(
            "/api/claude/hook",
            get(pb_ai::get_claude_hook)
                .post(pb_ai::post_claude_hook)
                .delete(pb_ai::delete_claude_hook),
        )
        .route(
            "/api/codex/hook",
            get(pb_ai::get_codex_hook)
                .post(pb_ai::post_codex_hook)
                .delete(pb_ai::delete_codex_hook),
        )
        .route(
            "/api/cursor/hook",
            get(pb_ai::get_cursor_hook)
                .post(pb_ai::post_cursor_hook)
                .delete(pb_ai::delete_cursor_hook),
        )
        .route(
            "/api/pi/hook",
            get(pb_ai::get_pi_hook)
                .post(pb_ai::post_pi_hook)
                .delete(pb_ai::delete_pi_hook),
        )
        .route(
            "/api/workbuddy/hook",
            get(pb_ai::get_workbuddy_hook)
                .post(pb_ai::post_workbuddy_hook)
                .delete(pb_ai::delete_workbuddy_hook),
        )
        .route(
            "/api/workbuddy/always",
            get(pb_ai::get_workbuddy_always).delete(pb_ai::delete_workbuddy_always),
        )
        .route(
            "/api/pet/hook",
            get(pb_ai::get_pet_hook)
                .post(pb_ai::post_pet_hook)
                .delete(pb_ai::delete_pet_hook),
        )
        .route(
            ::pb_ai::hooks::CLAUDE_ENDPOINT,
            post(pb_ai::post_hook_claude_permission),
        )
        .route(
            ::pb_ai::hooks::CLAUDE_CONTINUED_ENDPOINT,
            post(pb_ai::post_hook_claude_continued),
        )
        .route(
            ::pb_ai::hooks::CLAUDE_STOP_ENDPOINT,
            post(pb_ai::post_hook_claude_stop),
        )
        .route(
            ::pb_ai::ai_activity::CLAUDE_ACTIVITY_ENDPOINT,
            post(pb_ai::post_hook_claude_activity),
        )
        .route(
            ::pb_ai::hooks::CODEX_ENDPOINT,
            post(pb_ai::post_hook_codex_permission),
        )
        .route(
            ::pb_ai::hooks::CURSOR_ENDPOINT,
            post(pb_ai::post_hook_cursor_permission),
        )
        .route(
            ::pb_ai::hooks::PI_ENDPOINT,
            post(pb_ai::post_hook_pi_permission),
        )
        .route(
            ::pb_ai::hooks::WORKBUDDY_ENDPOINT,
            post(pb_ai::post_hook_workbuddy_permission),
        )
        .route(
            ::pb_ai::hooks::WORKBUDDY_ELICITATION_ENDPOINT,
            post(pb_ai::post_hook_workbuddy_elicitation),
        )
        .route(
            ::pb_ai::copilot::COPILOT_ENDPOINT,
            post(pb_ai::post_hook_copilot_permission),
        )
        .route(
            "/api/hooks/copilot/permission/history",
            get(pb_ai::get_hook_copilot_history),
        )
        .route(
            "/api/hooks/copilot/permission/{id}",
            get(pb_ai::get_hook_copilot_poll).delete(pb_ai::delete_hook_copilot_cancel),
        )
        .with_state(ai);

    let push_router = Router::new()
        .route(
            "/api/push",
            get(pb_push::get_push_all)
                .delete(pb_push::delete_push_all)
                .fallback(pb_push::push_root_method_not_allowed),
        )
        .route(
            "/api/push/",
            get(pb_push::get_push_all)
                .delete(pb_push::delete_push_all)
                .fallback(pb_push::push_root_method_not_allowed),
        )
        .route(
            "/api/push/{key}",
            get(pb_push::get_push_key)
                .post(pb_push::set_push_key)
                .put(pb_push::set_push_key)
                .delete(pb_push::delete_push_key),
        )
        .route("/api/notify", post(pb_push::post_notify))
        .route("/api/goto/", any(pb_push::post_goto_empty))
        .route("/api/goto/next", post(pb_push::post_goto_next))
        .route("/api/goto/prev", post(pb_push::post_goto_prev))
        .route("/api/goto/{page}", post(pb_push::post_goto_page))
        .route("/api/refresh", post(pb_push::post_refresh))
        .with_state(push);

    let mac_router = Router::new()
        .route("/api/state", get(pb_mac::get_state))
        .route("/api/stream", get(pb_mac::get_stream))
        .route("/api/media", get(pb_mac::get_media))
        .route("/api/art", get(pb_mac::get_art))
        .route("/api/batteries", get(pb_mac::get_batteries))
        .route("/api/lyrics", get(pb_mac::get_lyrics))
        .route("/api/media/select", post(pb_mac::post_media_select))
        .route("/api/media/volume", post(pb_mac::post_media_volume))
        .route("/api/media/{action}", post(pb_mac::post_media_action))
        .route("/api/volume", post(pb_mac::post_volume))
        .route("/api/spectrum", get(pb_mac::get_spectrum))
        .route("/api/run/{id}", post(pb_mac::post_run_shortcut))
        .route("/api/shortcuts/test", post(pb_mac::post_shortcuts_test))
        .route("/api/rules/pause", post(pb_mac::post_rules_pause))
        .route("/api/rules/test", post(pb_mac::post_rules_test))
        .route("/api/trackpad", any(pb_mac::handle_trackpad))
        .route("/api/clipboard/clear", post(pb_mac::post_clipboard_clear))
        .route("/api/clipboard/{id}", post(pb_mac::post_clipboard_use))
        .route("/api/bridge/clipboard", post(pb_mac::post_bridge_clipboard))
        .route(
            "/api/bridge/notification",
            post(pb_mac::post_bridge_notification),
        )
        .route(
            "/api/bridge/notification/test",
            post(pb_mac::post_bridge_notification_test),
        )
        .route("/api/bridge/stream", get(pb_mac::get_bridge_stream))
        .route("/api/phone-mic", get(pb_mac::get_phone_mic))
        .route("/api/phone-mic/mute", post(pb_mac::post_phone_mic_mute))
        .route("/api/phone-mic/setup", post(pb_mac::post_phone_mic_setup))
        .with_state(mac);

    let widgets_router = Router::new()
        .route("/api/stocks", get(pb_widgets::get_stocks))
        .route("/api/stocks/minutes", get(pb_widgets::get_stocks_minutes))
        .route("/api/guba", get(pb_widgets::get_guba))
        .route("/api/proxy", get(pb_widgets::get_proxy))
        .route(
            "/api/widget/{page}/{widget}",
            get(pb_widgets::get_command_widget),
        )
        .route("/api/calendar", get(pb_widgets::get_calendar))
        .route("/api/feeds", get(pb_widgets::get_feeds))
        .route("/api/feeds/open", post(pb_widgets::post_feeds_open))
        .route("/api/websites", get(pb_widgets::get_websites))
        .route("/api/websites/test", post(pb_widgets::post_websites_test))
        .route("/api/photos", get(pb_widgets::get_photos))
        .route("/api/photos/{id}", get(pb_widgets::get_photo_by_id))
        .route("/api/photos/{id}/name", get(pb_widgets::get_photo_name))
        .route("/api/immich/albums", post(pb_widgets::post_immich_albums))
        .route("/api/computer-time", get(pb_widgets::get_computer_time))
        .route(
            "/api/computer-time/apps",
            get(pb_widgets::get_computer_time_apps),
        )
        .route(
            "/api/computer-time/clear",
            post(pb_widgets::post_computer_time_clear),
        )
        .route("/api/docker", get(pb_widgets::get_docker))
        .route(
            "/api/docker/{id}/{action}",
            post(pb_widgets::post_docker_action),
        )
        .route("/api/mail", get(pb_widgets::get_mail))
        .route("/api/mail/test", post(pb_widgets::post_mail_test))
        .route("/api/llamaswap", get(pb_widgets::get_llamaswap))
        .route("/api/slack", get(pb_widgets::get_slack))
        .route("/api/slack/scopes", get(pb_widgets::get_slack_scopes))
        .route("/api/slack/refresh", post(pb_widgets::post_slack_refresh))
        .route("/api/trello", get(pb_widgets::get_trello))
        .route("/api/trello/open", post(pb_widgets::post_trello_open))
        .route("/api/gitea", get(pb_widgets::get_gitea))
        .route("/api/ha/states", get(pb_widgets::get_ha_states))
        .route("/api/ha/entities", get(pb_widgets::get_ha_entities))
        .route("/api/ha/dashboards", get(pb_widgets::get_ha_dashboards))
        .route("/api/ha/toggle/{id}", post(pb_widgets::post_ha_toggle))
        .route("/api/ha/test", post(pb_widgets::post_ha_test))
        .route(
            "/api/conversation/process",
            post(pb_widgets::post_conversation_process),
        )
        .route("/api/charge/test", post(pb_widgets::post_charge_test))
        .route("/api/mqtt/status", get(pb_widgets::get_mqtt_status))
        .route("/api/mqtt/test", post(pb_widgets::post_mqtt_test))
        .route("/api/mqtt/action/{id}", post(pb_widgets::post_mqtt_action))
        .route("/api/obs", get(pb_widgets::get_obs))
        .route("/api/obs/{action}", post(pb_widgets::post_obs_action))
        .route("/api/obs-test", post(pb_widgets::post_obs_test))
        .route("/api/controls/obs", get(pb_widgets::get_controls_obs))
        .route(
            "/api/controls/obs/{action}",
            post(pb_widgets::post_controls_obs_action),
        )
        .route("/api/jellyfin", get(pb_widgets::get_jellyfin))
        .route("/api/jellyfin/poster", get(pb_widgets::get_jellyfin_poster))
        .route("/api/jellyfin/test", post(pb_widgets::post_jellyfin_test))
        .route("/api/steam", get(pb_widgets::get_steam))
        .route("/api/steam/avatar", get(pb_widgets::get_steam_avatar))
        .route("/api/steam/library", get(pb_widgets::get_steam_library))
        .route("/api/steam/games", get(pb_widgets::get_steam_games))
        .route("/api/steam/cover", get(pb_widgets::get_steam_cover))
        .route("/api/steam/launch", post(pb_widgets::post_steam_launch))
        .route("/api/discord", get(pb_widgets::get_discord))
        .route("/api/discord/share", get(pb_widgets::get_discord_share))
        .route(
            "/api/discord/share/{action}",
            post(pb_widgets::post_discord_share_action),
        )
        .route("/api/discord/chat", get(pb_widgets::get_discord_chat))
        .route(
            "/api/discord/chat/choose",
            post(pb_widgets::post_discord_chat_choose),
        )
        .route(
            "/api/discord/chat/open",
            post(pb_widgets::post_discord_chat_open),
        )
        .route("/api/discord/sounds", get(pb_widgets::get_discord_sounds))
        .route("/api/discord/sound", post(pb_widgets::post_discord_sound))
        .route("/api/discord/img", get(pb_widgets::get_discord_img))
        .route("/api/discord/watch", post(pb_widgets::post_discord_watch))
        .route(
            "/api/discord/{action}",
            post(pb_widgets::post_discord_action),
        )
        .route(
            "/api/widget/{pageId}/{widgetId}/discord-favorite",
            post(pb_widgets::post_widget_discord_favorite),
        )
        .route("/api/klipper", get(pb_widgets::get_klipper))
        .route("/api/klipper/test", post(pb_widgets::post_klipper_test))
        .route("/api/octoprint", get(pb_widgets::get_octoprint))
        .route("/api/octoprint/test", post(pb_widgets::post_octoprint_test))
        .route("/api/bambu", get(pb_widgets::get_bambu))
        .route("/api/bambu/test", post(pb_widgets::post_bambu_test))
        .route("/api/bambu/camera", get(pb_widgets::get_bambu_camera))
        .route("/api/controls/state", get(pb_widgets::get_controls_state))
        .route("/api/controls/levels", get(pb_widgets::get_controls_levels))
        .route("/api/controls/listen", get(pb_widgets::get_controls_listen))
        .route(
            "/api/controls/command/{kind}",
            post(pb_widgets::post_controls_command),
        )
        .route(
            "/api/controls/capture",
            post(pb_widgets::post_controls_capture),
        )
        .route(
            "/api/controls/task-output/{id}",
            get(pb_widgets::get_controls_task_output),
        )
        .route(
            "/api/controls/radio-logo",
            get(pb_widgets::get_controls_radio_logo),
        )
        .route(
            "/api/controls/radio-directory/countries",
            get(pb_widgets::get_radio_directory_countries),
        )
        .route(
            "/api/controls/radio-directory/stations",
            get(pb_widgets::get_radio_directory_stations),
        )
        .route(
            "/api/controls/radio-directory/check",
            post(pb_widgets::post_radio_directory_check),
        )
        .route(
            "/api/controls/spotify/state",
            get(pb_widgets::get_spotify_state),
        )
        .route(
            "/api/controls/spotify/library",
            get(pb_widgets::get_spotify_library),
        )
        .route(
            "/api/controls/spotify/action/{action}",
            post(pb_widgets::post_spotify_action),
        )
        .route(
            "/api/controls/spotify/connect",
            get(pb_widgets::get_spotify_connect),
        )
        .route(
            "/api/controls/spotify/disconnect",
            post(pb_widgets::post_spotify_disconnect),
        )
        .route(
            "/api/controls/spotify/callback",
            get(pb_widgets::get_spotify_callback),
        )
        .route("/api/controls/plex/state", get(pb_widgets::get_plex_state))
        .route(
            "/api/controls/plex/action/{action}",
            post(pb_widgets::post_plex_action),
        )
        .route("/api/controls/plex/check", get(pb_widgets::get_plex_check))
        .route(
            "/api/controls/plex/playlists",
            get(pb_widgets::get_plex_playlists),
        )
        .route("/api/console", get(pb_widgets::get_console))
        .route(
            "/api/console/{profile}/{slot}",
            post(pb_widgets::post_console_act),
        )
        .route("/api/camera", get(pb_widgets::get_camera))
        .route("/api/camera/tab", post(pb_widgets::post_camera_tab))
        .route("/api/camera/tabs", get(pb_widgets::get_camera_tabs))
        .route("/api/dictate", post(pb_widgets::post_dictate))
        .route("/api/update", get(pb_widgets::get_update))
        .route("/api/update/check", post(pb_widgets::post_update_check))
        .route(
            "/api/update/changelog",
            get(pb_widgets::get_update_changelog),
        )
        .route("/api/update/apply", post(pb_widgets::post_update_apply))
        .route("/api/phone/install", post(pb_widgets::post_phone_install))
        .route("/api/app/apk", get(pb_widgets::get_app_apk))
        .route("/api/pets", get(pb_widgets::get_pets))
        .route("/api/pets/{name}", get(pb_widgets::get_pet_manifest))
        .route("/api/pets/{name}/{file}", get(pb_widgets::get_pet_frame))
        .with_state(widgets);

    let main_router = Router::new()
        .route("/", get(pb_assets::get_root))
        .route("/cast", get(pb_assets::get_cast))
        .route("/favicon.ico", get(pb_assets::get_favicon))
        .route("/panel", get(pb_assets::get_panel_bare))
        .route("/panel/", get(pb_assets::get_panel_index))
        .route("/panel/{*file}", get(pb_assets::get_panel_file))
        .route("/api/catalog", get(pb_assets::get_catalog))
        .fallback(|| async { StatusCode::NOT_FOUND });

    main_router
        .merge(latency_router)
        .merge(config_router(cfg))
        .merge(pair_router)
        .merge(bridge_router)
        .merge(sys_router)
        .merge(ai_router)
        .merge(push_router)
        .merge(mac_router)
        .merge(widgets_router)
        .layer(middleware::from_fn_with_state(
            gate,
            pb_gate::gate_middleware,
        ))
}
