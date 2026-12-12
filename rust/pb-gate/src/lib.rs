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
            let ok_ip = format!("http://127.0.0.1:{port}");
            let ok_lh = format!("http://localhost:{port}");
            if origin != ok_ip && origin != ok_lh {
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
            let key =
                if !map.contains_key(route) && map.len() >= self.max_routes && route != OTHER_ROUTE
                {
                    OTHER_ROUTE
                } else {
                    route
                };
            let s = map
                .entry(key.to_string())
                .or_insert_with(|| Series::new(self.keep));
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
    pub fn canonical_api_route(method: &str, path: &str) -> Option<String> {
        let trimmed = if path.len() > 1 {
            path.trim_end_matches('/')
        } else {
            path
        };
        if !starts_with_segment(trimmed, "/api") {
            return None;
        }
        let m = method.to_ascii_uppercase();
        let pattern = match (m.as_str(), trimmed) {
            ("POST", "/api/adb/wifi/pair") => "/api/adb/wifi/pair",
            ("POST", "/api/adb/wifi/connect") => "/api/adb/wifi/connect",
            ("POST", "/api/adb/wifi/phone") => "/api/adb/wifi/phone",
            ("POST", "/api/adb/wifi/forget") => "/api/adb/wifi/forget",
            ("POST", "/api/adb/wifi/disconnect") => "/api/adb/wifi/disconnect",
            ("GET", "/api/app/apk") => "/api/app/apk",
            ("GET", "/api/approvals") => "/api/approvals",
            ("GET", "/api/apps") => "/api/apps",
            ("GET", "/api/apps/icon") => "/api/apps/icon",
            ("POST", "/api/apps/open") => "/api/apps/open",
            ("GET", "/api/art") => "/api/art",
            ("GET", "/api/bambu") => "/api/bambu",
            ("GET", "/api/bambu/camera") => "/api/bambu/camera",
            ("POST", "/api/bambu/test") => "/api/bambu/test",
            ("GET", "/api/batteries") => "/api/batteries",
            ("GET", "/api/calendar") => "/api/calendar",
            ("GET", "/api/camera") => "/api/camera",
            ("POST", "/api/camera/tab") => "/api/camera/tab",
            ("GET", "/api/camera/tabs") => "/api/camera/tabs",
            ("GET", "/api/catalog") => "/api/catalog",
            ("GET", "/api/charge") => "/api/charge",
            ("POST", "/api/charge/test") => "/api/charge/test",
            ("GET" | "POST" | "DELETE", "/api/claude/hook") => "/api/claude/hook",
            ("GET", "/api/clipboard") => "/api/clipboard",
            ("POST", "/api/clipboard/clear") => "/api/clipboard/clear",
            ("GET" | "POST" | "DELETE", "/api/codex/hook") => "/api/codex/hook",
            ("GET", "/api/computer-time") => "/api/computer-time",
            ("GET", "/api/computer-time/apps") => "/api/computer-time/apps",
            ("POST", "/api/computer-time/clear") => "/api/computer-time/clear",
            ("GET", "/api/config") => "/api/config",
            ("GET", "/api/console") => "/api/console",
            ("POST", "/api/controls/capture") => "/api/controls/capture",
            ("GET", "/api/controls/levels") => "/api/controls/levels",
            ("GET", "/api/controls/listen") => "/api/controls/listen",
            ("GET", "/api/controls/obs") => "/api/controls/obs",
            ("GET", "/api/controls/plex/check") => "/api/controls/plex/check",
            ("GET", "/api/controls/plex/playlists") => "/api/controls/plex/playlists",
            ("GET", "/api/controls/plex/state") => "/api/controls/plex/state",
            ("POST", "/api/controls/radio-directory/check") => {
                "/api/controls/radio-directory/check"
            }
            ("GET", "/api/controls/radio-directory/countries") => {
                "/api/controls/radio-directory/countries"
            }
            ("GET", "/api/controls/radio-directory/stations") => {
                "/api/controls/radio-directory/stations"
            }
            ("GET", "/api/controls/radio-logo") => "/api/controls/radio-logo",
            ("GET", "/api/controls/spotify/callback") => "/api/controls/spotify/callback",
            ("GET", "/api/controls/spotify/connect") => "/api/controls/spotify/connect",
            ("POST", "/api/controls/spotify/disconnect") => "/api/controls/spotify/disconnect",
            ("GET", "/api/controls/spotify/library") => "/api/controls/spotify/library",
            ("GET", "/api/controls/spotify/state") => "/api/controls/spotify/state",
            ("GET", "/api/controls/state") => "/api/controls/state",
            ("POST", "/api/conversation/process") => "/api/conversation/process",
            ("GET" | "POST" | "DELETE", "/api/cursor/hook") => "/api/cursor/hook",
            ("POST", "/api/dictate") => "/api/dictate",
            ("GET", "/api/discord") => "/api/discord",
            ("GET", "/api/discord/chat") => "/api/discord/chat",
            ("POST", "/api/discord/chat/choose") => "/api/discord/chat/choose",
            ("POST", "/api/discord/chat/open") => "/api/discord/chat/open",
            ("GET", "/api/discord/img") => "/api/discord/img",
            ("GET", "/api/discord/share") => "/api/discord/share",
            ("POST", "/api/discord/sound") => "/api/discord/sound",
            ("GET", "/api/discord/sounds") => "/api/discord/sounds",
            ("POST", "/api/discord/watch") => "/api/discord/watch",
            ("GET", "/api/docker") => "/api/docker",
            ("GET", "/api/feeds") => "/api/feeds",
            ("POST", "/api/feeds/open") => "/api/feeds/open",
            ("GET", "/api/font") => "/api/font",
            ("GET", "/api/gitea") => "/api/gitea",
            ("GET", "/api/github-stars") => "/api/github-stars",
            ("POST", "/api/goto/next") => "/api/goto/next",
            ("POST", "/api/goto/prev") => "/api/goto/prev",
            ("GET", "/api/guba") => "/api/guba",
            ("GET", "/api/ha/dashboards") => "/api/ha/dashboards",
            ("GET", "/api/ha/entities") => "/api/ha/entities",
            ("GET", "/api/ha/states") => "/api/ha/states",
            ("POST", "/api/ha/test") => "/api/ha/test",
            ("POST", "/api/hooks/claude/activity") => "/api/hooks/claude/activity",
            ("POST", "/api/hooks/claude/continued") => "/api/hooks/claude/continued",
            ("POST", "/api/hooks/claude/permission") => "/api/hooks/claude/permission",
            ("POST", "/api/hooks/claude/stop") => "/api/hooks/claude/stop",
            ("POST", "/api/hooks/codex/permission") => "/api/hooks/codex/permission",
            ("POST", "/api/hooks/copilot/permission") => "/api/hooks/copilot/permission",
            ("GET", "/api/hooks/copilot/permission/history") => {
                "/api/hooks/copilot/permission/history"
            }
            ("POST", "/api/hooks/cursor/permission") => "/api/hooks/cursor/permission",
            ("POST", "/api/hooks/pi/permission") => "/api/hooks/pi/permission",
            ("POST", "/api/hooks/workbuddy/elicitation") => "/api/hooks/workbuddy/elicitation",
            ("POST", "/api/hooks/workbuddy/permission") => "/api/hooks/workbuddy/permission",
            ("POST", "/api/immich/albums") => "/api/immich/albums",
            ("GET", "/api/info") => "/api/info",
            ("GET", "/api/jellyfin") => "/api/jellyfin",
            ("GET", "/api/jellyfin/poster") => "/api/jellyfin/poster",
            ("POST", "/api/jellyfin/test") => "/api/jellyfin/test",
            ("GET", "/api/klipper") => "/api/klipper",
            ("POST", "/api/klipper/test") => "/api/klipper/test",
            ("GET", "/api/lan") => "/api/lan",
            ("GET", "/api/latency") => "/api/latency",
            ("GET", "/api/llamaswap") => "/api/llamaswap",
            ("GET", "/api/lyrics") => "/api/lyrics",
            ("GET", "/api/mail") => "/api/mail",
            ("POST", "/api/mail/test") => "/api/mail/test",
            ("GET", "/api/media") => "/api/media",
            ("POST", "/api/media/select") => "/api/media/select",
            ("POST", "/api/media/volume") => "/api/media/volume",
            ("GET", "/api/mqtt/status") => "/api/mqtt/status",
            ("POST", "/api/mqtt/test") => "/api/mqtt/test",
            ("GET", "/api/network/adapters") => "/api/network/adapters",
            ("POST", "/api/notify") => "/api/notify",
            ("GET", "/api/obs") => "/api/obs",
            ("POST", "/api/obs-test") => "/api/obs-test",
            ("GET", "/api/octoprint") => "/api/octoprint",
            ("POST", "/api/octoprint/test") => "/api/octoprint/test",
            ("GET", "/api/pair") => "/api/pair",
            ("POST", "/api/pair/start") => "/api/pair/start",
            ("POST", "/api/pair/cancel") => "/api/pair/cancel",
            ("GET", "/api/pair/status") => "/api/pair/status",
            ("POST", "/api/pair/claim") => "/api/pair/claim",
            ("GET" | "POST" | "DELETE", "/api/pet/hook") => "/api/pet/hook",
            ("GET", "/api/pets") => "/api/pets",
            ("GET", "/api/phone-mic") => "/api/phone-mic",
            ("POST", "/api/phone-mic/mute") => "/api/phone-mic/mute",
            ("POST", "/api/phone-mic/setup") => "/api/phone-mic/setup",
            ("POST", "/api/phone/battery") => "/api/phone/battery",
            ("POST", "/api/phone/install") => "/api/phone/install",
            ("POST", "/api/phone/open") => "/api/phone/open",
            ("GET", "/api/phones") => "/api/phones",
            ("GET", "/api/photos") => "/api/photos",
            ("GET" | "POST" | "DELETE", "/api/pi/hook") => "/api/pi/hook",
            ("GET", "/api/procs") => "/api/procs",
            ("GET", "/api/procs/icon") => "/api/procs/icon",
            ("GET", "/api/procs/detail") => "/api/procs/detail",
            ("POST", "/api/procs/kill") => "/api/procs/kill",
            ("GET", "/api/proxy") => "/api/proxy",
            ("GET" | "DELETE", "/api/push") => "/api/push",
            ("GET", "/api/quotas") => "/api/quotas",
            ("POST", "/api/refresh") => "/api/refresh",
            ("POST", "/api/restart") => "/api/restart",
            ("POST", "/api/rules/pause") => "/api/rules/pause",
            ("POST", "/api/rules/test") => "/api/rules/test",
            ("GET" | "PUT", "/api/settings") => "/api/settings",
            ("GET" | "POST" | "DELETE", "/api/settings/font") => "/api/settings/font",
            ("POST" | "DELETE", "/api/settings/shortcut-icon") => "/api/settings/shortcut-icon",
            ("POST" | "DELETE", "/api/settings/sound") => "/api/settings/sound",
            ("POST" | "DELETE", "/api/settings/wallpaper") => "/api/settings/wallpaper",
            ("GET", "/api/shortcuts/icon") => "/api/shortcuts/icon",
            ("POST", "/api/shortcuts/test") => "/api/shortcuts/test",
            ("GET", "/api/slack") => "/api/slack",
            ("GET", "/api/slack/scopes") => "/api/slack/scopes",
            ("POST", "/api/slack/refresh") => "/api/slack/refresh",
            ("GET", "/api/spectrum") => "/api/spectrum",
            ("GET", "/api/state") => "/api/state",
            ("GET", "/api/steam") => "/api/steam",
            ("GET", "/api/steam/avatar") => "/api/steam/avatar",
            ("GET", "/api/steam/cover") => "/api/steam/cover",
            ("GET", "/api/steam/games") => "/api/steam/games",
            ("POST", "/api/steam/launch") => "/api/steam/launch",
            ("GET", "/api/steam/library") => "/api/steam/library",
            ("GET", "/api/stocks") => "/api/stocks",
            ("GET", "/api/stocks/minutes") => "/api/stocks/minutes",
            ("GET" | "POST", "/api/trackpad") => "/api/trackpad",
            ("GET", "/api/trello") => "/api/trello",
            ("POST", "/api/trello/open") => "/api/trello/open",
            ("GET", "/api/update") => "/api/update",
            ("POST", "/api/update/apply") => "/api/update/apply",
            ("GET", "/api/update/changelog") => "/api/update/changelog",
            ("POST", "/api/update/check") => "/api/update/check",
            ("POST", "/api/volume") => "/api/volume",
            ("GET", "/api/wake/macs") => "/api/wake/macs",
            ("GET", "/api/wallpaper") => "/api/wallpaper",
            ("GET", "/api/websites") => "/api/websites",
            ("POST", "/api/websites/test") => "/api/websites/test",
            ("GET", "/api/work") => "/api/work",
            ("GET", "/api/work/conversation") => "/api/work/conversation",
            ("GET" | "DELETE", "/api/workbuddy/always") => "/api/workbuddy/always",
            ("GET" | "POST" | "DELETE", "/api/workbuddy/hook") => "/api/workbuddy/hook",
            ("POST", "/api/bridge/clipboard") => "/api/bridge/clipboard",
            ("POST", "/api/bridge/notification") => "/api/bridge/notification",
            ("POST", "/api/bridge/notification/test") => "/api/bridge/notification/test",
            ("POST", p)
                if p.starts_with("/api/controls/obs/")
                    && !p["/api/controls/obs/".len()..].contains('/') =>
            {
                "/api/controls/obs/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/controls/command/")
                    && !p["/api/controls/command/".len()..].contains('/') =>
            {
                "/api/controls/command/{kind}"
            }
            ("GET", p)
                if p.starts_with("/api/controls/task-output/")
                    && !p["/api/controls/task-output/".len()..].contains('/') =>
            {
                "/api/controls/task-output/{id}"
            }
            ("POST", p)
                if p.starts_with("/api/controls/spotify/action/")
                    && !p["/api/controls/spotify/action/".len()..].contains('/') =>
            {
                "/api/controls/spotify/action/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/controls/plex/action/")
                    && !p["/api/controls/plex/action/".len()..].contains('/') =>
            {
                "/api/controls/plex/action/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/console/")
                    && p["/api/console/".len()..].matches('/').count() == 1 =>
            {
                "/api/console/{profile}/{slot}"
            }
            ("POST", p)
                if p.starts_with("/api/obs/") && !p["/api/obs/".len()..].contains('/') =>
            {
                "/api/obs/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/discord/share/")
                    && !p["/api/discord/share/".len()..].contains('/') =>
            {
                "/api/discord/share/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/discord/")
                    && !p["/api/discord/".len()..].contains('/') =>
            {
                "/api/discord/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/ha/toggle/")
                    && !p["/api/ha/toggle/".len()..].contains('/') =>
            {
                "/api/ha/toggle/{id}"
            }
            ("POST", p)
                if p.starts_with("/api/mqtt/action/")
                    && !p["/api/mqtt/action/".len()..].contains('/') =>
            {
                "/api/mqtt/action/{id}"
            }
            ("POST", p)
                if p.starts_with("/api/docker/")
                    && p["/api/docker/".len()..].matches('/').count() == 1 =>
            {
                "/api/docker/{id}/{action}"
            }
            ("POST", p)
                if p.starts_with("/api/media/") && !p["/api/media/".len()..].contains('/') =>
            {
                "/api/media/{action}"
            }
            ("POST", p) if p.starts_with("/api/run/") && !p["/api/run/".len()..].contains('/') => {
                "/api/run/{id}"
            }
            ("POST", p) if p.starts_with("/api/goto/") && !p["/api/goto/".len()..].contains('/') => {
                "/api/goto/{page}"
            }
            ("GET" | "POST" | "PUT" | "DELETE", p)
                if p.starts_with("/api/push/") && !p["/api/push/".len()..].contains('/') =>
            {
                "/api/push/{key}"
            }
            ("POST", p)
                if p.starts_with("/api/approvals/")
                    && !p["/api/approvals/".len()..].contains('/') =>
            {
                "/api/approvals/{id}"
            }
            ("GET", p) if p.starts_with("/api/sound/") && !p["/api/sound/".len()..].contains('/') => {
                "/api/sound/{kind}"
            }
            ("GET", p) if p.starts_with("/api/photos/") => {
                let rest = &p["/api/photos/".len()..];
                if !rest.contains('/') {
                    "/api/photos/{id}"
                } else if rest.ends_with("/name") && !rest[..rest.len() - "/name".len()].contains('/') {
                    "/api/photos/{id}/name"
                } else {
                    return None;
                }
            }
            ("GET", p)
                if p.starts_with("/api/widget/")
                    && p["/api/widget/".len()..].matches('/').count() == 1 =>
            {
                "/api/widget/{page}/{widget}"
            }
            ("POST", p)
                if p.strip_prefix("/api/widget/")
                    .and_then(|r| r.strip_suffix("/note"))
                    .is_some_and(|mid| {
                        let mut parts = mid.split('/');
                        matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty())
                    }) =>
            {
                "/api/widget/{pageId}/{widgetId}/note"
            }
            ("POST", p)
                if p.strip_prefix("/api/widget/")
                    .and_then(|r| r.strip_suffix("/checklist"))
                    .is_some_and(|mid| {
                        let mut parts = mid.split('/');
                        matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty())
                    }) =>
            {
                "/api/widget/{pageId}/{widgetId}/checklist"
            }
            ("POST", p)
                if p.strip_prefix("/api/widget/")
                    .and_then(|r| r.strip_suffix("/discord-favorite"))
                    .is_some_and(|mid| {
                        let mut parts = mid.split('/');
                        matches!((parts.next(), parts.next(), parts.next()), (Some(a), Some(b), None) if !a.is_empty() && !b.is_empty())
                    }) =>
            {
                "/api/widget/{pageId}/{widgetId}/discord-favorite"
            }
            ("GET" | "DELETE", p)
                if p.strip_prefix("/api/hooks/copilot/permission/")
                    .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
            {
                "/api/hooks/copilot/permission/{id}"
            }
            ("GET", p) if p.starts_with("/api/pets/") => {
                let rest = &p["/api/pets/".len()..];
                match rest.matches('/').count() {
                    0 if !rest.is_empty() => "/api/pets/{name}",
                    1 if !rest.starts_with('/') && !rest.ends_with('/') => "/api/pets/{name}/{file}",
                    _ => return None,
                }
            }
            ("POST", p)
                if p.strip_prefix("/api/clipboard/")
                    .is_some_and(|id| !id.is_empty() && id.bytes().all(|b| b.is_ascii_digit())) =>
            {
                "/api/clipboard/{id:int}"
            }
            ("POST", p)
                if p.strip_prefix("/api/phones/")
                    .and_then(|r| r.strip_suffix("/disconnect"))
                    .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
            {
                "/api/phones/{id}/disconnect"
            }
            ("POST", p)
                if p.strip_prefix("/api/phones/")
                    .and_then(|r| r.strip_suffix("/allow"))
                    .is_some_and(|id| !id.is_empty() && !id.contains('/')) =>
            {
                "/api/phones/{id}/allow"
            }
            _ => return None,
        };
        Some(format!("{m} {pattern}"))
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
        assert_eq!(
            canonical_api_route("GET", "/api/obs").as_deref(),
            Some("GET /api/obs")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/obs/record").as_deref(),
            Some("POST /api/obs/{action}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/obs-test").as_deref(),
            Some("POST /api/obs-test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/obs").as_deref(),
            Some("GET /api/controls/obs")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/obs/volume").as_deref(),
            Some("POST /api/controls/obs/{action}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/jellyfin").as_deref(),
            Some("GET /api/jellyfin")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/jellyfin/poster").as_deref(),
            Some("GET /api/jellyfin/poster")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/jellyfin/test").as_deref(),
            Some("POST /api/jellyfin/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/steam/library").as_deref(),
            Some("GET /api/steam/library")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/steam/launch").as_deref(),
            Some("POST /api/steam/launch")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/sound").as_deref(),
            Some("POST /api/discord/sound")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/watch").as_deref(),
            Some("POST /api/discord/watch")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/mute").as_deref(),
            Some("POST /api/discord/{action}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/discord/share/stop").as_deref(),
            Some("POST /api/discord/share/{action}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/widget/p1/w1/discord-favorite").as_deref(),
            Some("POST /api/widget/{pageId}/{widgetId}/discord-favorite")
        );
    }

    #[test]
    fn batch_3e_canonical_routes() {
        assert_eq!(
            canonical_api_route("GET", "/api/klipper").as_deref(),
            Some("GET /api/klipper")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/klipper/test").as_deref(),
            Some("POST /api/klipper/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/bambu").as_deref(),
            Some("GET /api/bambu")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/bambu/camera").as_deref(),
            Some("GET /api/bambu/camera")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/bambu/test").as_deref(),
            Some("POST /api/bambu/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/octoprint").as_deref(),
            Some("GET /api/octoprint")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/octoprint/test").as_deref(),
            Some("POST /api/octoprint/test")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/state").as_deref(),
            Some("GET /api/controls/state")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/levels").as_deref(),
            Some("GET /api/controls/levels")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/listen").as_deref(),
            Some("GET /api/controls/listen")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/command/radio").as_deref(),
            Some("POST /api/controls/command/{kind}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/task-output/t1").as_deref(),
            Some("GET /api/controls/task-output/{id}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/spotify/action/play").as_deref(),
            Some("POST /api/controls/spotify/action/{action}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/controls/spotify/callback").as_deref(),
            Some("GET /api/controls/spotify/callback")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/controls/plex/action/playlist").as_deref(),
            Some("POST /api/controls/plex/action/{action}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/console").as_deref(),
            Some("GET /api/console")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/console/ps/k0").as_deref(),
            Some("POST /api/console/{profile}/{slot}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/camera").as_deref(),
            Some("GET /api/camera")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/camera/tab").as_deref(),
            Some("POST /api/camera/tab")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/camera/tabs").as_deref(),
            Some("GET /api/camera/tabs")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/dictate").as_deref(),
            Some("POST /api/dictate")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/update/check").as_deref(),
            Some("POST /api/update/check")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/update/changelog").as_deref(),
            Some("GET /api/update/changelog")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/update/apply").as_deref(),
            Some("POST /api/update/apply")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone/install").as_deref(),
            Some("POST /api/phone/install")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/app/apk").as_deref(),
            Some("GET /api/app/apk")
        );
    }

    #[test]
    fn edge_routes_canonical_patterns() {
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/claude/stop").as_deref(),
            Some("POST /api/hooks/claude/stop")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/claude/activity").as_deref(),
            Some("POST /api/hooks/claude/activity")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/workbuddy/elicitation").as_deref(),
            Some("POST /api/hooks/workbuddy/elicitation")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/hooks/copilot/permission").as_deref(),
            Some("POST /api/hooks/copilot/permission")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/hooks/copilot/permission/history").as_deref(),
            Some("GET /api/hooks/copilot/permission/history")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/hooks/copilot/permission/abc-123").as_deref(),
            Some("GET /api/hooks/copilot/permission/{id}")
        );
        assert_eq!(
            canonical_api_route("DELETE", "/api/hooks/copilot/permission/abc-123").as_deref(),
            Some("DELETE /api/hooks/copilot/permission/{id}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pet/hook").as_deref(),
            Some("GET /api/pet/hook")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/pet/hook").as_deref(),
            Some("POST /api/pet/hook")
        );
        assert_eq!(
            canonical_api_route("DELETE", "/api/pet/hook").as_deref(),
            Some("DELETE /api/pet/hook")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pets").as_deref(),
            Some("GET /api/pets")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pets/cat").as_deref(),
            Some("GET /api/pets/{name}")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/pets/cat/idle_0.png").as_deref(),
            Some("GET /api/pets/{name}/{file}")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/pair").as_deref(),
            Some("POST /api/adb/wifi/pair")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/connect").as_deref(),
            Some("POST /api/adb/wifi/connect")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/phone").as_deref(),
            Some("POST /api/adb/wifi/phone")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/forget").as_deref(),
            Some("POST /api/adb/wifi/forget")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/adb/wifi/disconnect").as_deref(),
            Some("POST /api/adb/wifi/disconnect")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone/open").as_deref(),
            Some("POST /api/phone/open")
        );
        assert_eq!(
            canonical_api_route("GET", "/api/phone-mic").as_deref(),
            Some("GET /api/phone-mic")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone-mic/mute").as_deref(),
            Some("POST /api/phone-mic/mute")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phone-mic/setup").as_deref(),
            Some("POST /api/phone-mic/setup")
        );
        // Regression: malformed / short paths must NEVER panic and must return None
        assert_eq!(canonical_api_route("POST", "/api/phones/disconnect"), None);
        assert_eq!(canonical_api_route("POST", "/api/phones/allow"), None);
        assert_eq!(
            canonical_api_route("POST", "/api/phones/p1/disconnect").as_deref(),
            Some("POST /api/phones/{id}/disconnect")
        );
        assert_eq!(
            canonical_api_route("POST", "/api/phones/p1/allow").as_deref(),
            Some("POST /api/phones/{id}/allow")
        );
        assert_eq!(canonical_api_route("GET", "/api/settings/wallpaper"), None);
        assert_eq!(canonical_api_route("POST", "/api/widget/note"), None);
        assert_eq!(canonical_api_route("POST", "/api/widget/a/b/c/note"), None);
        assert_eq!(canonical_api_route("POST", "/api/clipboard/abc"), None);
        assert_eq!(
            canonical_api_route("POST", "/api/clipboard/42").as_deref(),
            Some("POST /api/clipboard/{id:int}")
        );
    }
}
