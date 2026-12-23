//! Local HTTP security guard (`BrowserGuard` + local branch of `RequestGate`)
//! and route latency tracker (`RequestTimings`).

use std::sync::Mutex;

use indexmap::IndexMap;
use serde::Serialize;

pub mod port {
    use super::*;

    /// Exact port of `BrowserGuard.IsForeign` (`agent/PhoneBox.Agent/BrowserGuard.cs`).
    pub fn is_foreign_browser_request(
        sec_fetch_site: Option<&str>,
        sec_fetch_mode: Option<&str>,
        method: &str,
        path: &str,
    ) -> bool {
        let Some(site) = sec_fetch_site else {
            return false;
        };
        if site != "cross-site" && site != "same-site" {
            return false;
        }
        let page_navigation = sec_fetch_mode == Some("navigate")
            && method.eq_ignore_ascii_case("GET")
            && !starts_with_segment(path, "/api");
        !page_navigation
    }

    /// ASP.NET Core `PathString.StartsWithSegments` semantics (case-insensitive segment match).
    pub fn starts_with_segment(path: &str, segment: &str) -> bool {
        if path.len() < segment.len() {
            return false;
        }
        let prefix = &path.as_bytes()[..segment.len()];
        if !prefix.eq_ignore_ascii_case(segment.as_bytes()) {
            return false;
        }
        path.len() == segment.len() || path.as_bytes()[segment.len()] == b'/'
    }

    /// Exact port of `RequestGate.IsBridgePath` (`agent/PhoneBox.Agent/RequestGate.cs:46`).
    pub fn is_bridge_path(path: &str) -> bool {
        starts_with_segment(path, "/api/bridge")
            && !path.eq_ignore_ascii_case("/api/bridge/notification/test")
    }

    /// Rewrites `/agent/api...` to `/api...` on the local port (`Program.cs:350-355`).
    pub fn rewrite_agent_api_path(path: &str) -> Option<String> {
        if !starts_with_segment(path, "/agent/api") {
            return None;
        }
        let rest = &path["/agent/api".len()..];
        Some(format!("/api{rest}"))
    }

    /// Extracts the bare hostname from an HTTP `Host` header (`127.0.0.1:8765` -> `127.0.0.1`).
    pub fn host_without_port(host_header: &str) -> &str {
        let trimmed = host_header.trim();
        if let Some(rest) = trimmed.strip_prefix('[') {
            return rest.split(']').next().unwrap_or(trimmed);
        }
        trimmed.split(':').next().unwrap_or(trimmed)
    }

    /// Decision for a local-port HTTP request matching `RequestGate.InvokeAsync` lines 133-142.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub enum LocalGateDecision {
        Allow,
        Forbidden,
    }

    pub fn check_local_request(
        port: u16,
        host_header: Option<&str>,
        origin_header: Option<&str>,
        sec_fetch_site: Option<&str>,
        sec_fetch_mode: Option<&str>,
        method: &str,
        path: &str,
    ) -> LocalGateDecision {
        let host = host_header.map(host_without_port).unwrap_or("");
        if host != "127.0.0.1" && host != "localhost" {
            return LocalGateDecision::Forbidden;
        }
        if let Some(origin) = origin_header
            && !origin.is_empty()
        {
            let matches_port = |prefix: &str| {
                origin
                    .strip_prefix(prefix)
                    .and_then(|rest| rest.parse::<u16>().ok())
                    .is_some_and(|p| p == port)
            };
            if !matches_port("http://127.0.0.1:") && !matches_port("http://localhost:") {
                return LocalGateDecision::Forbidden;
            }
        }
        if is_bridge_path(path) {
            return LocalGateDecision::Forbidden;
        }
        if is_foreign_browser_request(sec_fetch_site, sec_fetch_mode, method, path) {
            return LocalGateDecision::Forbidden;
        }
        LocalGateDecision::Allow
    }

    /// Returns the `X-Frame-Options` header value (`RequestGate.cs:193`).
    pub fn x_frame_options(path: &str) -> &'static str {
        if starts_with_segment(path, "/panel") {
            "SAMEORIGIN"
        } else {
            "DENY"
        }
    }

    pub const SLOW_MS: i64 = 300;
    pub const OTHER_ROUTE: &str = "(other)";

    #[derive(Debug, Clone, PartialEq, Eq, Serialize)]
    #[serde(rename_all = "camelCase")]
    pub struct TimingRow {
        pub route: String,
        pub count: i64,
        pub p50_ms: i64,
        pub p95_ms: i64,
        pub max_ms: i64,
        pub slow: i64,
    }

    struct Series {
        count: i64,
        slow: i64,
        max: i64,
        recent: Vec<i64>,
        next: usize,
        filled: usize,
    }

    impl Series {
        fn new(keep: usize) -> Self {
            Self {
                count: 0,
                slow: 0,
                max: 0,
                recent: vec![0; keep],
                next: 0,
                filled: 0,
            }
        }
    }

    /// Exact port of `RequestTimings` (`agent/PhoneBox.Agent/RequestTimings.cs`).
    /// Uses `IndexMap` so tie-breaking on `count` preserves insertion order just like .NET LINQ `OrderByDescending`.
    pub struct RequestTimings {
        keep: usize,
        max_routes: usize,
        routes: Mutex<IndexMap<String, Series>>,
    }

    impl Default for RequestTimings {
        fn default() -> Self {
            Self::new(200, 64)
        }
    }

    impl RequestTimings {
        pub fn new(keep: usize, max_routes: usize) -> Self {
            Self {
                keep,
                max_routes,
                routes: Mutex::new(IndexMap::new()),
            }
        }

        pub fn should_track(path: &str) -> bool {
            starts_with_segment(path, "/api")
                && !starts_with_segment(path, "/api/stream")
                && !path.eq_ignore_ascii_case("/api/bridge/stream")
        }

        pub fn add(&self, route: &str, ms: i64) {
            let mut map = self.routes.lock().unwrap_or_else(|e| e.into_inner());
            let s = if let Some(existing) = map.get_mut(route) {
                existing
            } else {
                let key = if map.len() >= self.max_routes && route != OTHER_ROUTE {
                    OTHER_ROUTE
                } else {
                    route
                };
                if let Some(existing) = map.get_mut(key) {
                    existing
                } else {
                    map.entry(key.to_string())
                        .or_insert_with(|| Series::new(self.keep))
                }
            };
            s.count += 1;
            if ms >= SLOW_MS {
                s.slow += 1;
            }
            if ms > s.max {
                s.max = ms;
            }
            if self.keep > 0 {
                s.recent[s.next] = ms;
                s.next = (s.next + 1) % self.keep;
                if s.filled < self.keep {
                    s.filled += 1;
                }
            }
        }

        pub fn summary(&self) -> Vec<TimingRow> {
            let map = self.routes.lock().unwrap_or_else(|e| e.into_inner());
            let mut rows: Vec<TimingRow> = map
                .iter()
                .map(|(route, s)| {
                    let mut sorted = s.recent[..s.filled].to_vec();
                    sorted.sort_unstable();
                    let at = |q: f64| -> i64 {
                        if sorted.is_empty() {
                            return 0;
                        }
                        let idx = ((q * (sorted.len() - 1) as f64) + 0.5).floor() as usize;
                        sorted[idx.min(sorted.len() - 1)]
                    };
                    let p50 = if !sorted.is_empty() && sorted.len() % 2 == 0 {
                        (sorted[sorted.len() / 2 - 1] + sorted[sorted.len() / 2]) / 2
                    } else {
                        at(0.5)
                    };
                    TimingRow {
                        route: route.clone(),
                        count: s.count,
                        p50_ms: p50,
                        p95_ms: at(0.95),
                        max_ms: s.max,
                        slow: s.slow,
                    }
                })
                .collect();
            // Stable sort descending by count (matches LINQ OrderByDescending)
            rows.sort_by_key(|r| std::cmp::Reverse(r.count));
            rows
        }
    }

    /// Maps an incoming `(method, path)` to the canonical ASP.NET Core route pattern
    /// recorded by `RequestTimings.RouteOf`, or `None` when no PhoneBox API endpoint matches.
    pub fn canonical_api_route(method: &str, path: &str) -> Option<&'static str> {
        let trimmed = if path.len() > 1 {
            path.trim_end_matches('/')
        } else {
            path
        };
        if !starts_with_segment(trimmed, "/api") {
            return None;
        }
        let m = if method.eq_ignore_ascii_case("GET") {
            "GET"
        } else if method.eq_ignore_ascii_case("POST") {
            "POST"
        } else if method.eq_ignore_ascii_case("PUT") {
            "PUT"
        } else if method.eq_ignore_ascii_case("DELETE") {
            "DELETE"
        } else {
            return None;
        };
        let route = match (m, trimmed) {
            ("POST", "/api/adb/wifi/pair") => "POST /api/adb/wifi/pair",
            ("POST", "/api/adb/wifi/connect") => "POST /api/adb/wifi/connect",
            ("POST", "/api/adb/wifi/phone") => "POST /api/adb/wifi/phone",
            ("POST", "/api/adb/wifi/forget") => "POST /api/adb/wifi/forget",
            ("POST", "/api/adb/wifi/disconnect") => "POST /api/adb/wifi/disconnect",
            ("GET", "/api/app/apk") => "GET /api/app/apk",
            ("GET", "/api/approvals") => "GET /api/approvals",
            ("GET", "/api/apps") => "GET /api/apps",
            ("GET", "/api/apps/icon") => "GET /api/apps/icon",
            ("POST", "/api/apps/open") => "POST /api/apps/open",
            ("GET", "/api/art") => "GET /api/art",
            ("GET", "/api/bambu") => "GET /api/bambu",
            ("GET", "/api/bambu/camera") => "GET /api/bambu/camera",
            ("POST", "/api/bambu/test") => "POST /api/bambu/test",
            ("GET", "/api/batteries") => "GET /api/batteries",
            ("GET", "/api/calendar") => "GET /api/calendar",
            ("GET", "/api/camera") => "GET /api/camera",
            ("POST", "/api/camera/tab") => "POST /api/camera/tab",
            ("GET", "/api/camera/tabs") => "GET /api/camera/tabs",
            ("GET", "/api/catalog") => "GET /api/catalog",
            ("GET", "/api/charge") => "GET /api/charge",
            ("POST", "/api/charge/test") => "POST /api/charge/test",
            ("GET", "/api/claude/hook") => "GET /api/claude/hook",
            ("POST", "/api/claude/hook") => "POST /api/claude/hook",
            ("DELETE", "/api/claude/hook") => "DELETE /api/claude/hook",
            ("GET", "/api/clipboard") => "GET /api/clipboard",
            ("POST", "/api/clipboard/clear") => "POST /api/clipboard/clear",
            ("GET", "/api/codex/hook") => "GET /api/codex/hook",
            ("POST", "/api/codex/hook") => "POST /api/codex/hook",
            ("DELETE", "/api/codex/hook") => "DELETE /api/codex/hook",
            ("GET", "/api/computer-time") => "GET /api/computer-time",
            ("GET", "/api/computer-time/apps") => "GET /api/computer-time/apps",
            ("POST", "/api/computer-time/clear") => "POST /api/computer-time/clear",
            ("GET", "/api/config") => "GET /api/config",
            ("GET", "/api/console") => "GET /api/console",
            ("POST", "/api/controls/capture") => "POST /api/controls/capture",
            ("GET", "/api/controls/levels") => "GET /api/controls/levels",
            ("GET", "/api/controls/listen") => "GET /api/controls/listen",
            ("GET", "/api/controls/obs") => "GET /api/controls/obs",
            ("GET", "/api/controls/plex/check") => "GET /api/controls/plex/check",
            ("GET", "/api/controls/plex/playlists") => "GET /api/controls/plex/playlists",
            ("GET", "/api/controls/plex/state") => "GET /api/controls/plex/state",
            ("POST", "/api/controls/radio-directory/check") => {
                "POST /api/controls/radio-directory/check"
            }
            ("GET", "/api/controls/radio-directory/countries") => {
                "GET /api/controls/radio-directory/countries"
            }
            ("GET", "/api/controls/radio-directory/stations") => {
                "GET /api/controls/radio-directory/stations"
            }
            ("GET", "/api/controls/radio-logo") => "GET /api/controls/radio-logo",
            ("GET", "/api/controls/spotify/callback") => "GET /api/controls/spotify/callback",
            ("GET", "/api/controls/spotify/connect") => "GET /api/controls/spotify/connect",
            ("POST", "/api/controls/spotify/disconnect") => "POST /api/controls/spotify/disconnect",
            ("GET", "/api/controls/spotify/library") => "GET /api/controls/spotify/library",
            ("GET", "/api/controls/spotify/state") => "GET /api/controls/spotify/state",
            ("GET", "/api/controls/state") => "GET /api/controls/state",
            ("POST", "/api/conversation/process") => "POST /api/conversation/process",
            ("GET", "/api/cursor/hook") => "GET /api/cursor/hook",
            ("POST", "/api/cursor/hook") => "POST /api/cursor/hook",
            ("DELETE", "/api/cursor/hook") => "DELETE /api/cursor/hook",
            ("POST", "/api/dictate") => "POST /api/dictate",
            ("GET", "/api/discord") => "GET /api/discord",
            ("GET", "/api/discord/chat") => "GET /api/discord/chat",
            ("POST", "/api/discord/chat/choose") => "POST /api/discord/chat/choose",
            ("POST", "/api/discord/chat/open") => "POST /api/discord/chat/open",
            ("GET", "/api/discord/img") => "GET /api/discord/img",
            ("GET", "/api/discord/share") => "GET /api/discord/share",
            ("POST", "/api/discord/sound") => "POST /api/discord/sound",
            ("GET", "/api/discord/sounds") => "GET /api/discord/sounds",
            ("POST", "/api/discord/watch") => "POST /api/discord/watch",
            ("GET", "/api/docker") => "GET /api/docker",
            ("GET", "/api/feeds") => "GET /api/feeds",
            ("POST", "/api/feeds/open") => "POST /api/feeds/open",
            ("GET", "/api/font") => "GET /api/font",
            ("GET", "/api/gitea") => "GET /api/gitea",
            ("GET", "/api/github-stars") => "GET /api/github-stars",
            ("POST", "/api/goto/next") => "POST /api/goto/next",
            ("POST", "/api/goto/prev") => "POST /api/goto/prev",
            ("GET", "/api/guba") => "GET /api/guba",
            ("GET", "/api/ha/dashboards") => "GET /api/ha/dashboards",
            ("GET", "/api/ha/entities") => "GET /api/ha/entities",
            ("GET", "/api/ha/states") => "GET /api/ha/states",
            ("POST", "/api/ha/test") => "POST /api/ha/test",
            ("POST", "/api/hooks/claude/activity") => "POST /api/hooks/claude/activity",
            ("POST", "/api/hooks/claude/continued") => "POST /api/hooks/claude/continued",
            ("POST", "/api/hooks/claude/permission") => "POST /api/hooks/claude/permission",
            ("POST", "/api/hooks/claude/stop") => "POST /api/hooks/claude/stop",
            ("POST", "/api/hooks/codex/permission") => "POST /api/hooks/codex/permission",
            ("POST", "/api/hooks/copilot/permission") => "POST /api/hooks/copilot/permission",
            ("GET", "/api/hooks/copilot/permission/history") => {
                "GET /api/hooks/copilot/permission/history"
            }
            ("POST", "/api/hooks/cursor/permission") => "POST /api/hooks/cursor/permission",
            ("POST", "/api/hooks/pi/permission") => "POST /api/hooks/pi/permission",
            ("POST", "/api/hooks/workbuddy/elicitation") => "POST /api/hooks/workbuddy/elicitation",
            ("POST", "/api/hooks/workbuddy/permission") => "POST /api/hooks/workbuddy/permission",
            ("POST", "/api/immich/albums") => "POST /api/immich/albums",
            ("GET", "/api/info") => "GET /api/info",
            ("GET", "/api/jellyfin") => "GET /api/jellyfin",
            ("GET", "/api/jellyfin/poster") => "GET /api/jellyfin/poster",
            ("POST", "/api/jellyfin/test") => "POST /api/jellyfin/test",
            ("GET", "/api/klipper") => "GET /api/klipper",
            ("POST", "/api/klipper/test") => "POST /api/klipper/test",
            ("GET", "/api/lan") => "GET /api/lan",
            ("GET", "/api/latency") => "GET /api/latency",
            ("GET", "/api/llamaswap") => "GET /api/llamaswap",
            ("GET", "/api/lyrics") => "GET /api/lyrics",
            ("GET", "/api/mail") => "GET /api/mail",
            ("POST", "/api/mail/test") => "POST /api/mail/test",
            ("GET", "/api/media") => "GET /api/media",
            ("POST", "/api/media/select") => "POST /api/media/select",
            ("POST", "/api/media/volume") => "POST /api/media/volume",
            ("GET", "/api/mqtt/status") => "GET /api/mqtt/status",
            ("POST", "/api/mqtt/test") => "POST /api/mqtt/test",
            ("GET", "/api/network/adapters") => "GET /api/network/adapters",
            ("POST", "/api/notify") => "POST /api/notify",
            ("GET", "/api/obs") => "GET /api/obs",
            ("POST", "/api/obs-test") => "POST /api/obs-test",
            ("GET", "/api/octoprint") => "GET /api/octoprint",
            ("POST", "/api/octoprint/test") => "POST /api/octoprint/test",
            ("GET", "/api/pair") => "GET /api/pair",
            ("POST", "/api/pair/start") => "POST /api/pair/start",
            ("POST", "/api/pair/cancel") => "POST /api/pair/cancel",
            ("GET", "/api/pair/status") => "GET /api/pair/status",
            ("POST", "/api/pair/claim") => "POST /api/pair/claim",
            ("GET", "/api/pet/hook") => "GET /api/pet/hook",
            ("POST", "/api/pet/hook") => "POST /api/pet/hook",
            ("DELETE", "/api/pet/hook") => "DELETE /api/pet/hook",
            ("GET", "/api/pets") => "GET /api/pets",
            ("GET", "/api/phone-mic") => "GET /api/phone-mic",
            ("POST", "/api/phone-mic/mute") => "POST /api/phone-mic/mute",
            ("POST", "/api/phone-mic/setup") => "POST /api/phone-mic/setup",
            ("POST", "/api/phone/battery") => "POST /api/phone/battery",
            ("POST", "/api/phone/install") => "POST /api/phone/install",
            ("POST", "/api/phone/open") => "POST /api/phone/open",
            ("GET", "/api/phones") => "GET /api/phones",
            ("GET", "/api/photos") => "GET /api/photos",
            ("GET", "/api/pi/hook") => "GET /api/pi/hook",
            ("POST", "/api/pi/hook") => "POST /api/pi/hook",
            ("DELETE", "/api/pi/hook") => "DELETE /api/pi/hook",
            ("GET", "/api/procs") => "GET /api/procs",
            ("GET", "/api/procs/icon") => "GET /api/procs/icon",
            ("GET", "/api/procs/detail") => "GET /api/procs/detail",
            ("POST", "/api/procs/kill") => "POST /api/procs/kill",
            ("GET", "/api/proxy") => "GET /api/proxy",
            ("GET", "/api/push") => "GET /api/push",
            ("DELETE", "/api/push") => "DELETE /api/push",
            ("GET", "/api/quotas") => "GET /api/quotas",
            ("POST", "/api/quotas/refresh") => "POST /api/quotas/refresh",
            ("GET", "/api/ai-usage") => "GET /api/ai-usage",
            ("GET", "/api/thermal") => "GET /api/thermal",
            ("POST", "/api/refresh") => "POST /api/refresh",
            ("POST", "/api/restart") => "POST /api/restart",
            ("POST", "/api/rules/pause") => "POST /api/rules/pause",
            ("POST", "/api/rules/test") => "POST /api/rules/test",
            ("GET", "/api/settings") => "GET /api/settings",
            ("PUT", "/api/settings") => "PUT /api/settings",
            ("GET", "/api/settings/font") => "GET /api/settings/font",
            ("POST", "/api/settings/font") => "POST /api/settings/font",
            ("DELETE", "/api/settings/font") => "DELETE /api/settings/font",
            ("POST", "/api/settings/shortcut-icon") => "POST /api/settings/shortcut-icon",
            ("DELETE", "/api/settings/shortcut-icon") => "DELETE /api/settings/shortcut-icon",
            ("POST", "/api/settings/sound") => "POST /api/settings/sound",
            ("DELETE", "/api/settings/sound") => "DELETE /api/settings/sound",
            ("POST", "/api/settings/wallpaper") => "POST /api/settings/wallpaper",
            ("DELETE", "/api/settings/wallpaper") => "DELETE /api/settings/wallpaper",
            ("GET", "/api/shortcuts/icon") => "GET /api/shortcuts/icon",
            ("POST", "/api/shortcuts/test") => "POST /api/shortcuts/test",
            ("GET", "/api/slack") => "GET /api/slack",
            ("GET", "/api/slack/scopes") => "GET /api/slack/scopes",
            ("POST", "/api/slack/refresh") => "POST /api/slack/refresh",
            ("GET", "/api/spectrum") => "GET /api/spectrum",
            ("GET", "/api/state") => "GET /api/state",
            ("GET", "/api/steam") => "GET /api/steam",
            ("GET", "/api/steam/avatar") => "GET /api/steam/avatar",
            ("GET", "/api/steam/cover") => "GET /api/steam/cover",
            ("GET", "/api/steam/games") => "GET /api/steam/games",
            ("POST", "/api/steam/launch") => "POST /api/steam/launch",
            ("GET", "/api/steam/library") => "GET /api/steam/library",
            ("GET", "/api/stocks") => "GET /api/stocks",
            ("GET", "/api/stocks/minutes") => "GET /api/stocks/minutes",
            ("GET", "/api/trackpad") => "GET /api/trackpad",
            ("POST", "/api/trackpad") => "POST /api/trackpad",
            ("GET", "/api/trello") => "GET /api/trello",
            ("POST", "/api/trello/open") => "POST /api/trello/open",
            ("GET", "/api/update") => "GET /api/update",
            ("POST", "/api/update/apply") => "POST /api/update/apply",
            ("GET", "/api/update/changelog") => "GET /api/update/changelog",
            ("POST", "/api/update/check") => "POST /api/update/check",
            ("POST", "/api/volume") => "POST /api/volume",
            ("GET", "/api/wake/macs") => "GET /api/wake/macs",
            ("GET", "/api/wallpaper") => "GET /api/wallpaper",
            ("GET", "/api/websites") => "GET /api/websites",
            ("POST", "/api/websites/test") => "POST /api/websites/test",
            ("GET", "/api/work") => "GET /api/work",
            ("GET", "/api/work/conversation") => "GET /api/work/conversation",
            ("GET", "/api/workbuddy/always") => "GET /api/workbuddy/always",
            ("DELETE", "/api/workbuddy/always") => "DELETE /api/workbuddy/always",
            ("GET", "/api/workbuddy/hook") => "GET /api/workbuddy/hook",
            ("POST", "/api/workbuddy/hook") => "POST /api/workbuddy/hook",
            ("DELETE", "/api/workbuddy/hook") => "DELETE /api/workbuddy/hook",
            ("POST", "/api/bridge/clipboard") => "POST /api/bridge/clipboard",
            ("POST", "/api/bridge/notification") => "POST /api/bridge/notification",
            ("POST", "/api/bridge/notification/test") => "POST /api/bridge/notification/test",
            ("POST", p)
                if p.starts_with("/api/controls/obs/")
                    && !p["/api/controls/obs/".len()..].contains('/') =>
            {
                "POST /api/controls/obs/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/controls/command/")
                    && !p["/api/controls/command/".len()..].contains('/') =>
            {
                "POST /api/controls/command/{kind}"
            }
            ("GET", p)
                if p.starts_with("/api/controls/task-output/")
                    && !p["/api/controls/task-output/".len()..].contains('/') =>
            {
                "GET /api/controls/task-output/{id}"
            }
            ("POST", p)
                if p.starts_with("/api/controls/spotify/action/")
                    && !p["/api/controls/spotify/action/".len()..].contains('/') =>
            {
                "POST /api/controls/spotify/action/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/controls/plex/action/")
                    && !p["/api/controls/plex/action/".len()..].contains('/') =>
            {
                "POST /api/controls/plex/action/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/console/")
                    && p["/api/console/".len()..].matches('/').count() == 1 =>
            {
                "POST /api/console/{profile}/{slot}"
            }
            ("POST", p)
                if p.starts_with("/api/obs/") && !p["/api/obs/".len()..].contains('/') =>
            {
                "POST /api/obs/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/discord/share/")
                    && !p["/api/discord/share/".len()..].contains('/') =>
            {
                "POST /api/discord/share/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/discord/")
                    && !p["/api/discord/".len()..].contains('/') =>
            {
                "POST /api/discord/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/ha/toggle/")
                    && !p["/api/ha/toggle/".len()..].contains('/') =>
            {
                "POST /api/ha/toggle/{id}"
            }
            ("POST", p)
                if p.starts_with("/api/mqtt/action/")
                    && !p["/api/mqtt/action/".len()..].contains('/') =>
            {
                "POST /api/mqtt/action/{id}"
            }
            ("POST", p)
                if p.starts_with("/api/docker/")
                    && p["/api/docker/".len()..].matches('/').count() == 1 =>
            {
                "POST /api/docker/{id}/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/media/") && !p["/api/media/".len()..].contains('/') =>
            {
                "POST /api/media/{action}"
            }
            ("POST", p) if p.starts_with("/api/run/") && !p["/api/run/".len()..].contains('/') => {
                "POST /api/run/{id}"
            }
            ("POST", p) if p.starts_with("/api/goto/") && !p["/api/goto/".len()..].contains('/') => {
                "POST /api/goto/{page}"
            }
            ("GET", p) if p.starts_with("/api/push/") && !p["/api/push/".len()..].contains('/') => {
                "GET /api/push/{key}"
            }
            ("POST", p)
                if p.starts_with("/api/push/") && !p["/api/push/".len()..].contains('/') =>
            {
                "POST /api/push/{key}"
            }
            ("PUT", p) if p.starts_with("/api/push/") && !p["/api/push/".len()..].contains('/') => {
                "PUT /api/push/{key}"
            }
            ("DELETE", p)
                if p.starts_with("/api/push/") && !p["/api/push/".len()..].contains('/') =>
            {
                "DELETE /api/push/{key}"
            }
            ("POST", p)
                if p.starts_with("/api/approvals/")
                    && !p["/api/approvals/".len()..].contains('/') =>
            {
                "POST /api/approvals/{id}"
            }
            ("GET", p)
                if p.starts_with("/api/sound/") && !p["/api/sound/".len()..].contains('/') =>
            {
                "GET /api/sound/{kind}"
            }
            ("GET", p) if p.starts_with("/api/photos/") => {
                let rest = &p["/api/photos/".len()..];
                if !rest.contains('/') {
                    "GET /api/photos/{id}"
                } else if rest.ends_with("/name")
                    && !rest[..rest.len() - "/name".len()].contains('/')
                {
                    "GET /api/photos/{id}/name"
                } else {
                    return None;
                }
            }
            ("GET", p)
                if p.starts_with("/api/widget/")
                    && p["/api/widget/".len()..].matches('/').count() == 1 =>
            {
                "GET /api/widget/{page}/{widget}"
            }
            ("POST", p)
                if p.strip_prefix("/api/widget/")
                    .and_then(|r| r.strip_suffix("/note"))
                    .is_some_and(|mid| {
                        let mut parts = mid.split('/');
                        matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty())
                    }) =>
            {
                "POST /api/widget/{pageId}/{widgetId}/note"
            }
            ("POST", p)
                if p.strip_prefix("/api/widget/")
                    .and_then(|r| r.strip_suffix("/checklist"))
                    .is_some_and(|mid| {
                        let mut parts = mid.split('/');
                        matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty())
                    }) =>
            {
                "POST /api/widget/{pageId}/{widgetId}/checklist"
            }
            ("POST", p)
                if p.strip_prefix("/api/widget/")
                    .and_then(|r| r.strip_suffix("/discord-favorite"))
                    .is_some_and(|mid| {
                        let mut parts = mid.split('/');
                        matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty())
                    }) =>
            {
                "POST /api/widget/{pageId}/{widgetId}/discord-favorite"
            }
            ("GET", p)
                if p.strip_prefix("/api/hooks/copilot/permission/")
                    .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
            {
                "GET /api/hooks/copilot/permission/{id}"
            }
            ("DELETE", p)
                if p.strip_prefix("/api/hooks/copilot/permission/")
                    .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
            {
                "DELETE /api/hooks/copilot/permission/{id}"
            }
            ("GET", p) if p.starts_with("/api/pets/") => {
                let rest = &p["/api/pets/".len()..];
                match rest.matches('/').count() {
                    0 if !rest.is_empty() => "GET /api/pets/{name}",
                    1 if !rest.starts_with('/') && !rest.ends_with('/') => {
                        "GET /api/pets/{name}/{file}"
                    }
                    _ => return None,
                }
            }
            ("POST", p)
                if p.strip_prefix("/api/clipboard/")
                    .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())) =>
            {
                "POST /api/clipboard/{id:int}"
            }
            ("POST", p)
                if p.strip_prefix("/api/phones/")
                    .and_then(|r| r.strip_suffix("/disconnect"))
                    .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
            {
                "POST /api/phones/{id}/disconnect"
            }
            ("POST", p)
                if p.strip_prefix("/api/phones/")
                    .and_then(|r| r.strip_suffix("/allow"))
                    .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
            {
                "POST /api/phones/{id}/allow"
            }
            _ => return None,
        };
        Some(route)
    }
}

pub use port::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_gate_checks_origin_host_and_bridge() {
        assert_eq!(
            check_local_request(
                8765,
                Some("127.0.0.1:8765"),
                None,
                None,
                None,
                "GET",
                "/api/settings"
            ),
            LocalGateDecision::Allow
        );
        assert_eq!(
            check_local_request(
                8765,
                Some("127.0.0.1:8765"),
                Some("https://evil.example.com"),
                None,
                None,
                "GET",
                "/api/settings"
            ),
            LocalGateDecision::Forbidden
        );
        assert_eq!(
            check_local_request(
                8765,
                Some("127.0.0.1:8765"),
                None,
                None,
                None,
                "GET",
                "/api/bridge/clipboard"
            ),
            LocalGateDecision::Forbidden
        );
        assert_eq!(
            check_local_request(
                8765,
                Some("127.0.0.1:8765"),
                None,
                None,
                None,
                "POST",
                "/api/bridge/notification/test"
            ),
            LocalGateDecision::Allow
        );
        assert_eq!(
            check_local_request(8765, Some("evil.local:8765"), None, None, None, "GET", "/"),
            LocalGateDecision::Forbidden
        );
    }

    #[test]
    fn browser_guard_allows_top_level_page_navigation_only() {
        assert!(!is_foreign_browser_request(
            Some("cross-site"),
            Some("navigate"),
            "GET",
            "/"
        ));
        assert!(is_foreign_browser_request(
            Some("cross-site"),
            Some("navigate"),
            "GET",
            "/api/settings"
        ));
        assert!(is_foreign_browser_request(
            Some("cross-site"),
            Some("no-cors"),
            "GET",
            "/"
        ));
        assert!(is_foreign_browser_request(
            Some("same-site"),
            Some("cors"),
            "POST",
            "/api/notify"
        ));
        assert!(!is_foreign_browser_request(
            Some("same-origin"),
            Some("cors"),
            "POST",
            "/api/notify"
        ));
    }

    #[test]
    fn agent_api_rewrite_and_frame_headers() {
        assert_eq!(
            rewrite_agent_api_path("/agent/api/state"),
            Some("/api/state".to_string())
        );
        assert_eq!(
            rewrite_agent_api_path("/agent/api"),
            Some("/api".to_string())
        );
        assert_eq!(rewrite_agent_api_path("/api/state"), None);
        assert_eq!(x_frame_options("/panel/main.js"), "SAMEORIGIN");
        assert_eq!(x_frame_options("/panel"), "SAMEORIGIN");
        assert_eq!(x_frame_options("/"), "DENY");
        assert_eq!(x_frame_options("/api/settings"), "DENY");
    }

    #[test]
    fn timings_median_and_insertion_order() {
        let t = RequestTimings::new(200, 64);
        t.add("GET /api/a", 10);
        t.add("GET /api/a", 20);
        t.add("GET /api/b", 5);
        t.add("GET /api/c", 350);
        let rows = t.summary();
        assert_eq!(rows[0].route, "GET /api/a");
        assert_eq!(rows[0].count, 2);
        assert_eq!(rows[0].p50_ms, 15);
        assert_eq!(rows[1].route, "GET /api/b");
        assert_eq!(rows[2].route, "GET /api/c");
        assert_eq!(rows[2].slow, 1);
    }

    #[test]
    fn batch_3d_canonical_routes() {
        assert_eq!(canonical_api_route("GET", "/api/obs"), Some("GET /api/obs"));
        assert_eq!(
            canonical_api_route("POST", "/api/obs/record"),
            Some("POST /api/obs/{action}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/obs-test"),
            Some("POST /api/obs-test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/obs"),
            Some("GET /api/controls/obs")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/obs/volume"),
            Some("POST /api/controls/obs/{action}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/jellyfin"),
            Some("GET /api/jellyfin")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/jellyfin/poster"),
            Some("GET /api/jellyfin/poster")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/jellyfin/test"),
            Some("POST /api/jellyfin/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/steam/library"),
            Some("GET /api/steam/library")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/steam/launch"),
            Some("POST /api/steam/launch")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/sound"),
            Some("POST /api/discord/sound")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/watch"),
            Some("POST /api/discord/watch")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/mute"),
            Some("POST /api/discord/{action}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/share/stop"),
            Some("POST /api/discord/share/{action}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/widget/p1/w1/discord-favorite"),
            Some("POST /api/widget/{pageId}/{widgetId}/discord-favorite")
        );
    }

    #[test]
    fn batch_3e_canonical_routes() {
        assert_eq!(
            canonical_api_route("GET", "/api/klipper"),
            Some("GET /api/klipper")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/klipper/test"),
            Some("POST /api/klipper/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/bambu"),
            Some("GET /api/bambu")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/bambu/camera"),
            Some("GET /api/bambu/camera")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/bambu/test"),
            Some("POST /api/bambu/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/octoprint"),
            Some("GET /api/octoprint")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/octoprint/test"),
            Some("POST /api/octoprint/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/state"),
            Some("GET /api/controls/state")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/levels"),
            Some("GET /api/controls/levels")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/listen"),
            Some("GET /api/controls/listen")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/command/radio"),
            Some("POST /api/controls/command/{kind}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/task-output/t1"),
            Some("GET /api/controls/task-output/{id}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/spotify/action/play"),
            Some("POST /api/controls/spotify/action/{action}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/spotify/callback"),
            Some("GET /api/controls/spotify/callback")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/plex/action/playlist"),
            Some("POST /api/controls/plex/action/{action}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/console"),
            Some("GET /api/console")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/console/ps/k0"),
            Some("POST /api/console/{profile}/{slot}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/camera"),
            Some("GET /api/camera")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/camera/tab"),
            Some("POST /api/camera/tab")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/camera/tabs"),
            Some("GET /api/camera/tabs")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/dictate"),
            Some("POST /api/dictate")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/update/check"),
            Some("POST /api/update/check")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/update/changelog"),
            Some("GET /api/update/changelog")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/update/apply"),
            Some("POST /api/update/apply")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone/install"),
            Some("POST /api/phone/install")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/app/apk"),
            Some("GET /api/app/apk")
        );
    }

    #[test]
    fn edge_routes_canonical_patterns() {
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/claude/stop"),
            Some("POST /api/hooks/claude/stop")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/claude/activity"),
            Some("POST /api/hooks/claude/activity")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/workbuddy/elicitation"),
            Some("POST /api/hooks/workbuddy/elicitation")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/copilot/permission"),
            Some("POST /api/hooks/copilot/permission")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/hooks/copilot/permission/history"),
            Some("GET /api/hooks/copilot/permission/history")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/hooks/copilot/permission/abc-123"),
            Some("GET /api/hooks/copilot/permission/{id}")
        );
        assert_eq!(
            canonical_api_route("DELETE", "/api/hooks/copilot/permission/abc-123"),
            Some("DELETE /api/hooks/copilot/permission/{id}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pet/hook"),
            Some("GET /api/pet/hook")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/pet/hook"),
            Some("POST /api/pet/hook")
        );
        assert_eq!(
            canonical_api_route("DELETE", "/api/pet/hook"),
            Some("DELETE /api/pet/hook")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pets"),
            Some("GET /api/pets")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pets/cat"),
            Some("GET /api/pets/{name}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pets/cat/idle_0.png"),
            Some("GET /api/pets/{name}/{file}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/pair"),
            Some("POST /api/adb/wifi/pair")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/connect"),
            Some("POST /api/adb/wifi/connect")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/phone"),
            Some("POST /api/adb/wifi/phone")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/forget"),
            Some("POST /api/adb/wifi/forget")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/disconnect"),
            Some("POST /api/adb/wifi/disconnect")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone/open"),
            Some("POST /api/phone/open")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/phone-mic"),
            Some("GET /api/phone-mic")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone-mic/mute"),
            Some("POST /api/phone-mic/mute")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone-mic/setup"),
            Some("POST /api/phone-mic/setup")
        );
        // Regression: malformed / short paths must NEVER panic and must return None
        assert_eq!(canonical_api_route("POST", "/api/phones/disconnect"), None);
        assert_eq!(canonical_api_route("POST", "/api/phones/allow"), None);
        assert_eq!(
            canonical_api_route("POST", "/api/phones/p1/disconnect"),
            Some("POST /api/phones/{id}/disconnect")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phones/p1/allow"),
            Some("POST /api/phones/{id}/allow")
        );
        assert_eq!(canonical_api_route("GET", "/api/settings/wallpaper"), None);
        assert_eq!(canonical_api_route("POST", "/api/widget/note"), None);
        assert_eq!(canonical_api_route("POST", "/api/widget/a/b/c/note"), None);
        assert_eq!(canonical_api_route("POST", "/api/clipboard/abc"), None);
        assert_eq!(
            canonical_api_route("POST", "/api/clipboard/42"),
            Some("POST /api/clipboard/{id:int}")
        );
    }

    #[test]
    fn canonical_api_route_handles_mixed_case_methods_and_multi_method_routes() {
        assert_eq!(
            canonical_api_route("get", "/api/state"),
            Some("GET /api/state")
        );
        assert_eq!(
            canonical_api_route("Put", "/api/settings"),
            Some("PUT /api/settings")
        );
        assert_eq!(
            canonical_api_route("get", "/api/push/alert"),
            Some("GET /api/push/{key}")
        );
        assert_eq!(
            canonical_api_route("post", "/api/push/alert"),
            Some("POST /api/push/{key}")
        );
        assert_eq!(
            canonical_api_route("put", "/api/push/alert"),
            Some("PUT /api/push/{key}")
        );
        assert_eq!(
            canonical_api_route("delete", "/api/push/alert"),
            Some("DELETE /api/push/{key}")
        );
        assert_eq!(
            canonical_api_route("delete", "/api/hooks/copilot/permission/req-9"),
            Some("DELETE /api/hooks/copilot/permission/{id}")
        );
        assert_eq!(canonical_api_route("PATCH", "/api/settings"), None);
    }
}
