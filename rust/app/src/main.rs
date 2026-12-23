mod installer;
mod listeners;
use listeners::{Endpoint, Listeners};
mod units;

use std::io::Write;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use axum::Extension;
use axum::serve::ListenerExt;
use axum_server::accept::{TcpConfigAcceptor, TcpKeepaliveConfig, TcpSocketConfig};
use axum_server::tls_rustls::{RustlsAcceptor, RustlsConfig};
use tokio::sync::{oneshot, watch};
use units::pb_gate::{ListenerCtx, ListenerKind};

fn build_tokio_runtime() -> tokio::runtime::Runtime {
    let workers = std::thread::available_parallelism()
        .map(|n| n.get().clamp(2, 4))
        .unwrap_or(2);
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(workers)
        .max_blocking_threads(16)
        .thread_keep_alive(Duration::from_secs(15))
        .enable_all()
        .build()
        .expect("build tokio runtime")
}

/// Zero-wakeup macOS `kqueue` watcher on `config_dir` so external edits to `config.json`
/// wake all event-driven monitors immediately without polling timers.
#[cfg(target_os = "macos")]
fn spawn_config_dir_watcher(
    config_dir: PathBuf,
    config_store: Arc<pb_config::ConfigStore>,
    mut shutdown: watch::Receiver<bool>,
) {
    use std::ffi::CString;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
    use std::os::unix::ffi::OsStrExt;
    use tokio::io::unix::AsyncFd;

    let open_evtonly = |p: &std::path::Path| -> Option<OwnedFd> {
        let c = CString::new(p.as_os_str().as_bytes()).ok()?;
        // SAFETY: `O_EVTONLY` opens a descriptor solely for `kqueue` vnode event delivery.
        let raw = unsafe { libc::open(c.as_ptr(), libc::O_EVTONLY | libc::O_CLOEXEC) };
        if raw < 0 {
            None
        } else {
            // SAFETY: `raw >= 0` is a freshly opened owned descriptor.
            Some(unsafe { OwnedFd::from_raw_fd(raw) })
        }
    };
    let register_vnode = |kq: i32, fd: &OwnedFd, fflags: u32| -> bool {
        let change = libc::kevent {
            ident: fd.as_raw_fd() as usize,
            filter: libc::EVFILT_VNODE,
            flags: libc::EV_ADD | libc::EV_CLEAR,
            fflags,
            data: 0,
            udata: std::ptr::null_mut(),
        };
        // SAFETY: registers a single `EVFILT_VNODE` filter on `fd` with `kq`.
        unsafe { libc::kevent(kq, &change, 1, std::ptr::null_mut(), 0, std::ptr::null()) >= 0 }
    };

    let Some(dir_fd) = open_evtonly(&config_dir) else {
        return;
    };

    // SAFETY: `kqueue()` allocates a new kernel event queue descriptor.
    let kq_raw = unsafe { libc::kqueue() };
    if kq_raw < 0 {
        return;
    }
    // SAFETY: `kq_raw >= 0` is a freshly created owned kqueue descriptor.
    let kq_fd = unsafe { OwnedFd::from_raw_fd(kq_raw) };
    // SAFETY: set `FD_CLOEXEC` and `O_NONBLOCK` on our owned kqueue descriptor.
    unsafe {
        let flags = libc::fcntl(kq_fd.as_raw_fd(), libc::F_GETFL);
        if flags >= 0 {
            libc::fcntl(kq_fd.as_raw_fd(), libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        libc::fcntl(kq_fd.as_raw_fd(), libc::F_SETFD, libc::FD_CLOEXEC);
    }

    let dir_flags = libc::NOTE_WRITE | libc::NOTE_EXTEND | libc::NOTE_RENAME | libc::NOTE_ATTRIB;
    let file_flags = dir_flags | libc::NOTE_DELETE;
    if !register_vnode(kq_fd.as_raw_fd(), &dir_fd, dir_flags) {
        return;
    }
    let mut file_fd = open_evtonly(config_store.path());
    if let Some(ref f) = file_fd {
        let _ = register_vnode(kq_fd.as_raw_fd(), f, file_flags);
    }

    // SAFETY: `kq_fd` is an exclusively owned `OwnedFd` that remains valid for the lifetime of `async_kq`.
    let Ok(async_kq) = (unsafe { AsyncFd::register(kq_fd) }) else {
        return;
    };
    tokio::spawn(async move {
        let _keep_dir = dir_fd;
        let mut last_ticks = config_store.cached_version();
        let zero = libc::timespec {
            tv_sec: 0,
            tv_nsec: 0,
        };
        loop {
            if *shutdown.borrow() {
                break;
            }
            let mut guard = tokio::select! {
                res = async_kq.readable() => match res {
                    Ok(g) => g,
                    Err(_) => break,
                },
                _ = shutdown.changed() => {
                    if *shutdown.borrow() {
                        break;
                    }
                    continue;
                }
            };
            let mut ev = libc::kevent {
                ident: 0,
                filter: 0,
                flags: 0,
                fflags: 0,
                data: 0,
                udata: std::ptr::null_mut(),
            };
            let mut got = false;
            let mut file_touched = false;
            let mut rebind_file = false;
            let cur_file_ident = file_fd.as_ref().map(|f| f.as_raw_fd() as usize);
            loop {
                // SAFETY: non-blocking poll (`zero` timeout) draining pending vnode events.
                let n = unsafe {
                    libc::kevent(
                        async_kq.get_ref().as_raw_fd(),
                        std::ptr::null(),
                        0,
                        &mut ev,
                        1,
                        &zero,
                    )
                };
                if n > 0 {
                    got = true;
                    if Some(ev.ident) == cur_file_ident {
                        file_touched = true;
                        if (ev.fflags & (libc::NOTE_DELETE | libc::NOTE_RENAME)) != 0 {
                            rebind_file = true;
                        }
                    }
                } else {
                    break;
                }
            }
            guard.clear_ready();
            if rebind_file || file_fd.is_none() {
                file_fd = open_evtonly(config_store.path());
                if let Some(ref f) = file_fd {
                    let _ = register_vnode(async_kq.get_ref().as_raw_fd(), f, file_flags);
                }
            }
            if got {
                let ticks = pb_config::paths::file_mtime_dotnet_ticks(config_store.path());
                if file_touched || ticks != last_ticks {
                    last_ticks = ticks;
                    config_store.notify_changed();
                }
            }
        }
    });
}

/// Touches `RUST_ANYTHING_FALLBACK_LOG` if set so `rust-anything app replay`
/// records a 0.0% fallback rate for this standalone Rust binary.
fn touch_fallback_log() {
    if let Some(path) = std::env::var_os("RUST_ANYTHING_FALLBACK_LOG")
        && !path.is_empty()
    {
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path);
    }
}

fn resolve_config_path(args: &[String]) -> (PathBuf, bool) {
    if let Some(pos) = args.iter().position(|a| a == "--config")
        && let Some(p) = args.get(pos + 1)
    {
        let path = PathBuf::from(p);
        let abs = std::path::absolute(&path).unwrap_or(path);
        return (abs, true);
    }
    (pb_config::paths::config_path(), false)
}

fn machine_name() -> String {
    let mut buf = [0u8; 256];
    // SAFETY: `gethostname` writes a NUL-terminated string up to `buf.len()` bytes.
    let rc = unsafe { libc::gethostname(buf.as_mut_ptr().cast(), buf.len()) };
    if rc == 0 {
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        if let Ok(s) = std::str::from_utf8(&buf[..end]) {
            let host = s.strip_suffix(".local").unwrap_or(s);
            if !host.is_empty() {
                return host.to_string();
            }
        }
    }
    "Mac".to_string()
}

/// Ignore SIGHUP when launched without a controlling terminal (launchd / PhoneBox.app).
#[cfg(unix)]
fn install_hangup_guard() {
    // SAFETY: POSIX `isatty` and `signal(SIGHUP, SIG_IGN)` are async-signal-safe process calls.
    unsafe {
        if libc::isatty(libc::STDIN_FILENO) == 0 {
            libc::signal(libc::SIGHUP, libc::SIG_IGN);
        }
    }
}

async fn wait_shutdown(mut rx: watch::Receiver<bool>) {
    if *rx.borrow() {
        return;
    }
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("a SIGTERM handler");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
            _ = async {
                while rx.changed().await.is_ok() {
                    if *rx.borrow() {
                        break;
                    }
                }
            } => {}
        }
    }
    #[cfg(not(unix))]
    {
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = async {
                while rx.changed().await.is_ok() {
                    if *rx.borrow() {
                        break;
                    }
                }
            } => {}
        }
    }
}

struct MenuHandles {
    listeners: Listeners,
    phones: Arc<units::phones::Registry>,
    settings_url: String,
    config_dir: String,
    adb: Arc<pb_bridge::adb::AdbTracker>,
    approvals: Arc<pb_ai::approvals::ApprovalStore>,
}

async fn run_server(
    args: Vec<String>,
    shutdown_tx: watch::Sender<bool>,
    shutdown_rx: watch::Receiver<bool>,
    restart_requested: Arc<AtomicBool>,
    menu_ready: Option<oneshot::Sender<MenuHandles>>,
) -> Result<(), String> {
    let (config_path, explicit_config) = resolve_config_path(&args);
    let config_dir = config_path
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(pb_config::paths::config_dir);
    if !explicit_config && !config_path.exists() {
        std::fs::create_dir_all(&config_dir)
            .map_err(|e| format!("Cannot create settings folder: {e}"))?;
        let default_json = pb_config::jsonc::to_dotnet_json(
            &serde_json::Value::Object(pb_config::default_config_object()),
            true,
            false,
        );
        pb_config::paths::write_all_private(&config_path, default_json.as_bytes())
            .map_err(|e| format!("Cannot create settings: {e}"))?;
    }
    let data_path = config_dir.join("data.json");

    let config_store = Arc::new(pb_config::ConfigStore::new(config_path.clone()));
    config_store
        .persist_generated()
        .map_err(|e| format!("Cannot persist settings: {e}"))?;
    let (live, _) = config_store.get_live();
    #[cfg(target_os = "macos")]
    spawn_config_dir_watcher(
        config_dir.clone(),
        config_store.clone(),
        shutdown_rx.clone(),
    );

    let cli_port = args
        .iter()
        .position(|a| a == "--port")
        .and_then(|i| args.get(i + 1))
        .and_then(|p| p.parse::<u16>().ok());
    let env_port = std::env::var("PORT")
        .ok()
        .and_then(|p| p.parse::<u16>().ok());
    let saved_port = live
        .get("port")
        .and_then(|v| v.as_u64())
        .and_then(|p| u16::try_from(p).ok())
        .filter(|&p| pb_config::endpoint::valid_port(i64::from(p)));
    let port_from_arg = cli_port.is_some() || env_port.is_some();
    let port = cli_port
        .or(env_port)
        .or(saved_port)
        .unwrap_or(pb_config::endpoint::DEFAULT_PORT);

    let lan_obj = live.get("lan").and_then(|v| v.as_object());
    let lan_enabled = lan_obj
        .and_then(|m| m.get("enabled"))
        .and_then(|v| v.as_bool())
        .unwrap_or(false);
    let lan_port = installer::wifi_port(&live);

    // Claim the required socket before starting background work or announcing readiness.
    let listener = tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port)))
        .await
        .map_err(|e| format!("Cannot bind local HTTP port {port}: {e}. Choose another --port."))?;
    let port = listener.local_addr().map_err(|e| e.to_string())?.port();
    let host_name = machine_name();
    let tls = pb_tls::cert::load_or_create_cert(&config_dir, &host_name)
        .and_then(|cert| Ok((cert.server_config()?, Arc::new(cert))))
        .map_err(|e| {
            eprintln!("TLS unavailable: {e}");
            "certificate"
        });
    let prepare = |socket: std::net::TcpListener| {
        let (cfg, _) = tls.as_ref().map_err(|err| *err)?;
        socket.set_nonblocking(true).map_err(|_| "failed")?;
        let tcp_cfg = TcpSocketConfig::new().nodelay(true).keepalive(
            TcpKeepaliveConfig::new()
                .time(Duration::from_secs(30))
                .interval(Duration::from_secs(10))
                .retries(3),
        );
        let acceptor = RustlsAcceptor::new(RustlsConfig::from_config(cfg.clone()))
            .acceptor(TcpConfigAcceptor::new(tcp_cfg));
        axum_server::from_tcp(socket)
            .map(|srv| srv.acceptor(acceptor))
            .map_err(|e| {
                eprintln!("TLS listener setup failed: {e}");
                "failed"
            })
    };
    let lan = if !lan_enabled {
        Ok(None)
    } else if lan_port == port {
        Err("local-port")
    } else {
        std::net::TcpListener::bind(SocketAddr::from(([0, 0, 0, 0], lan_port)))
            .map_err(|e| match e.kind() {
                std::io::ErrorKind::AddrInUse => "in-use",
                std::io::ErrorKind::PermissionDenied => "reserved",
                _ => "failed",
            })
            .and_then(prepare)
            .map(Some)
    };
    let usb = pb_tls::usb::bind_free_loopback(port)
        .map_err(|e| {
            eprintln!("Cannot bind USB: {e}");
            "failed"
        })
        .and_then(|(socket, p)| prepare(socket).map(|srv| (srv, p)));
    let usb_port = usb.as_ref().map(|(_, p)| *p).unwrap_or_default();
    let listeners = Listeners {
        local: port,
        usb: Endpoint::new(usb_port, true, usb.as_ref().err().copied()),
        lan: Endpoint::new(lan_port, lan_enabled, lan.as_ref().err().copied()),
    };
    let shared_cert = tls.as_ref().ok().map(|(_, cert)| cert.clone());
    let lan_cert = shared_cert.clone().filter(|_| listeners.lan.active());
    let usb_pin = shared_cert
        .as_ref()
        .filter(|_| listeners.usb.active())
        .map(|c| c.fingerprint.clone())
        .unwrap_or_default();
    let usb_link = Arc::new(pb_tls::usb::UsbLink::new(usb_port, usb_pin));
    usb_link.use_devices_file(config_dir.join("usb-phones.json"));
    usb_link.use_blocked_file(config_dir.join("blocked-usb.json"), |id| {
        units::pb_gate::blocked(&live, id)
    });

    let adb_tracker = pb_bridge::adb::AdbTracker::new(config_store.clone(), usb_link.clone());
    adb_tracker.spawn();
    let wifi_adb = pb_bridge::wifi_adb::WifiAdbManager::new(
        config_store.clone(),
        adb_tracker.clone(),
        config_dir.clone(),
    );
    wifi_adb.spawn_auto_connect();
    pb_bridge::ios_usb::spawn_if_enabled(config_store.clone(), lan_cert.as_ref().map(|_| lan_port));

    let push_store = pb_push::PushStore::new(data_path);
    let sys_monitor = pb_sys::monitor::SystemMonitor::new(config_store.clone());
    sys_monitor.spawn();
    let proc_monitor = pb_sys::procs::ProcessMonitor::new();
    proc_monitor.spawn();
    let thermal_monitor =
        pb_sys::thermal::ThermalMonitor::new(config_store.clone(), proc_monitor.clone());
    thermal_monitor.spawn();
    let app_catalog = pb_sys::apps::AppCatalog::new(config_store.clone());
    let session_monitor = pb_ai::sessions::SessionMonitor::new(config_store.clone());
    let ai_activity = pb_ai::ai_activity::AiActivityTracker::new();
    session_monitor.set_ai_activity(ai_activity.clone());
    let github_monitor = pb_ai::github::GitHubMonitor::new(config_store.clone());
    session_monitor.set_github(github_monitor.clone());
    let github_stars = pb_ai::github_stars::GitHubStarsMonitor::new(
        config_store.clone(),
        config_dir.join("github-stars.json"),
    );
    let quota_monitor = pb_ai::quotas::QuotaMonitor::with_config(config_store.clone());
    let usage_monitor =
        pb_ai::usage::UsageMonitor::new(Some(config_dir.join("ai-usage-cache.json")));
    let approval_store =
        pb_ai::approvals::ApprovalStore::new(push_store.clone(), config_store.clone());
    let copilot_approvals = pb_ai::copilot::CopilotApprovals::new(
        config_store.clone(),
        approval_store.clone(),
        session_monitor.clone(),
    );

    let phones = Arc::new(units::phones::Registry::default());
    let handles = menu_ready.map(|tx| {
        (
            tx,
            MenuHandles {
                listeners: listeners.clone(),
                phones: phones.clone(),
                settings_url: format!("http://127.0.0.1:{port}"),
                config_dir: config_dir.to_string_lossy().into_owned(),
                adb: adb_tracker.clone(),
                approvals: approval_store.clone(),
            },
        )
    });

    let state_poke = Arc::new(units::pb_mac::StateFrames::default());
    {
        let poke = state_poke.clone();
        github_monitor.set_on_update(Arc::new(move || poke.notify_waiters()));
    }
    {
        let poke = state_poke.clone();
        quota_monitor.set_on_update(Arc::new(move || poke.notify_waiters()));
    }
    github_monitor.warm_if_enabled();
    quota_monitor.warm_if_enabled();
    let audio_ctrl = pb_mac::audio::AudioControl::new();
    {
        let poke = state_poke.clone();
        audio_ctrl.set_on_change(Arc::new(move || poke.notify_waiters()));
    }
    let media_mon = pb_mac::media::MediaMonitor::new();
    {
        let poke = state_poke.clone();
        media_mon.set_on_change(Arc::new(move || poke.notify_waiters()));
    }
    let privacy_mon = pb_mac::privacy::PrivacyMonitor::new(config_store.clone());
    {
        let poke = state_poke.clone();
        privacy_mon.set_on_change(Arc::new(move || poke.notify_waiters()));
    }
    let spectrum_mon = pb_mac::spectrum::SpectrumAnalyzer::new(config_store.clone());
    let ping_mon = pb_mac::ping::PingMonitor::new(config_store.clone());
    ping_mon.spawn();
    let shortcut_runner = pb_mac::shortcuts::ShortcutRunner::new();
    let bridge_stream = pb_mac::clipboard::BridgeStream::new();
    let clipboard_bridge = pb_mac::clipboard::MacPasteboard::general().ok().map(|pb| {
        pb_mac::clipboard::ClipboardBridge::new(pb, config_store.clone(), bridge_stream.clone())
    });
    if let Some(ref clip) = clipboard_bridge {
        clip.spawn();
        let clip_io = clip.clone();
        shortcut_runner.set_clipboard_io(Arc::new(move |op| match op {
            pb_mac::shortcuts::ClipboardOp::Get => Ok(clip_io.read_local_text()),
            pb_mac::shortcuts::ClipboardOp::Set(text) => {
                if clip_io.write_local_sensitive(&text) {
                    Ok(String::new())
                } else {
                    Err("could not write the clipboard".to_string())
                }
            }
        }));
    }
    let notification_bridge =
        pb_mac::notify::NotificationBridge::new(config_store.clone(), clipboard_bridge.clone());
    notification_bridge.spawn();
    let rule_engine = pb_mac::rules::RuleEngine::new(pb_mac::rules::RuleDeps {
        config: config_store.clone(),
        push: push_store.clone(),
        sessions: session_monitor.clone(),
        quotas: quota_monitor.clone(),
        system: sys_monitor.clone(),
        media: media_mon.clone(),
        privacy: privacy_mon.clone(),
        ping: ping_mon.clone(),
        audio: audio_ctrl.clone(),
        shortcuts: shortcut_runner.clone(),
    });
    rule_engine.spawn();

    let stock_service = Arc::new(pb_widgets::stocks::StockService::new(config_store.clone()));
    let guba_feed = Arc::new(pb_widgets::guba::GubaFeed::new(config_store.clone()));
    let command_runner = Arc::new(pb_widgets::command::CommandRunner::new(
        config_store.clone(),
    ));
    let calendar_monitor = Arc::new(pb_widgets::calendar::CalendarMonitor::new(
        config_store.clone(),
    ));
    calendar_monitor.spawn(shutdown_rx.clone());
    let feed_monitor = Arc::new(pb_widgets::feeds::FeedMonitor::new(config_store.clone()));
    feed_monitor.spawn(shutdown_rx.clone());
    let website_monitor = Arc::new(pb_widgets::websites::WebsiteMonitor::new(
        config_store.clone(),
    ));
    website_monitor.spawn(shutdown_rx.clone());
    let photo_frame = Arc::new(pb_widgets::photos::PhotoFrame::new(config_store.clone()));
    let computer_time = Arc::new(pb_widgets::computer_time::ComputerTime::new(
        config_store.clone(),
    ));
    computer_time.spawn(shutdown_rx.clone());
    let docker_monitor = Arc::new(pb_widgets::docker::DockerMonitor::new(config_store.clone()));
    docker_monitor.spawn(shutdown_rx.clone());
    let mail_monitor = Arc::new(pb_widgets::mail::MailMonitor::new(config_store.clone()));
    mail_monitor.spawn(shutdown_rx.clone());
    let llamaswap_monitor = Arc::new(pb_widgets::llamaswap::LlamaSwapMonitor::new(
        config_store.clone(),
    ));
    llamaswap_monitor.spawn(shutdown_rx.clone());
    let slack_monitor = Arc::new(pb_widgets::slack::SlackMonitor::new(
        config_store.clone(),
        push_store.clone(),
    ));
    slack_monitor.spawn(shutdown_rx.clone());
    let trello_monitor = Arc::new(pb_widgets::trello::TrelloMonitor::new(config_store.clone()));
    trello_monitor.spawn(shutdown_rx.clone());
    let gitea_monitor = Arc::new(pb_widgets::gitea::GiteaMonitor::new(config_store.clone()));
    gitea_monitor.spawn(shutdown_rx.clone());
    let home_assistant = Arc::new(pb_widgets::ha::HomeAssistant::new(config_store.clone()));
    let charge_shortcut_fn: pb_widgets::charge::ShortcutExecFn = {
        let cfg_s = config_store.clone();
        let sc_s = shortcut_runner.clone();
        let push_s = push_store.clone();
        let audio_s = audio_ctrl.clone();
        Arc::new(move |id: &str| {
            let (live, _) = cfg_s.get_cached();
            let exists = live
                .get("shortcuts")
                .and_then(serde_json::Value::as_array)
                .is_some_and(|arr| {
                    arr.iter()
                        .any(|s| s.get("id").and_then(serde_json::Value::as_str) == Some(id))
                });
            match sc_s.run(&live, id, &push_s, &audio_s, false, None) {
                Ok(()) => (exists, None),
                Err(e) => (exists, Some(e)),
            }
        })
    };
    let charge_guard = Arc::new(pb_widgets::charge::ChargeGuard::new(
        config_store.clone(),
        home_assistant.clone(),
        charge_shortcut_fn,
    ));
    charge_guard.spawn(shutdown_rx.clone());
    let mqtt_service = Arc::new(pb_widgets::mqtt::MqttService::new(
        config_store.clone(),
        push_store.clone(),
    ));
    mqtt_service.spawn(shutdown_rx.clone());
    let obs_monitor = Arc::new(pb_widgets::obs::ObsMonitor::new(config_store.clone()));
    obs_monitor.spawn(shutdown_rx.clone());
    let jellyfin_monitor = Arc::new(pb_widgets::jellyfin::JellyfinMonitor::new(
        config_store.clone(),
    ));
    let steam_monitor = Arc::new(pb_widgets::steam::SteamMonitor::new(config_store.clone()));
    steam_monitor.spawn(shutdown_rx.clone());
    let steam_library = Arc::new(pb_widgets::steam::SteamLibrary::new(config_store.clone()));
    let discord_monitor = Arc::new(pb_widgets::discord::DiscordMonitor::new(
        config_store.clone(),
    ));
    discord_monitor.spawn(shutdown_rx.clone());
    let klipper_monitor = Arc::new(pb_widgets::klipper::KlipperMonitor::new(
        config_store.clone(),
    ));
    klipper_monitor.spawn(shutdown_rx.clone());
    let octoprint_monitor = Arc::new(pb_widgets::octoprint::OctoPrintMonitor::new(
        config_store.clone(),
    ));
    octoprint_monitor.spawn(shutdown_rx.clone());
    let bambu_monitor = Arc::new(pb_widgets::bambu::BambuMonitor::new(config_store.clone()));
    bambu_monitor.spawn(shutdown_rx.clone());
    let bambu_camera = Arc::new(pb_widgets::bambu::BambuCamera::new(
        config_store.clone(),
        bambu_monitor.clone(),
    ));
    bambu_camera.spawn(shutdown_rx.clone());
    let spotify_control = Arc::new(pb_widgets::spotify::SpotifyControl::new(
        config_store.clone(),
        port,
    ));
    let plex_control = Arc::new(pb_widgets::plex::PlexControl::new(config_store.clone()));
    let control_deck = Arc::new(pb_widgets::deck::ControlDeck::new(
        config_store.clone(),
        audio_ctrl.clone(),
        media_mon.clone(),
        shortcut_runner.clone(),
        push_store.clone(),
        obs_monitor.clone(),
        spotify_control.clone(),
        plex_control.clone(),
    ));
    control_deck.spawn(shutdown_rx.clone());
    let camera_feeds = Arc::new(pb_widgets::camera::CameraFeeds::new(config_store.clone()));
    camera_feeds.spawn(shutdown_rx.clone());
    let dictation_service = Arc::new(pb_widgets::dictation::DictationService::new(
        config_store.clone(),
    ));
    let on_restart: Option<Arc<dyn Fn() + Send + Sync>> = {
        let rr = restart_requested.clone();
        let tx = shutdown_tx.clone();
        Some(Arc::new(move || {
            rr.store(true, Ordering::SeqCst);
            let _ = tx.send(true);
        }))
    };
    let update_service = Arc::new(pb_widgets::update::UpdateService::new(
        config_store.clone(),
        adb_tracker.clone(),
        on_restart.clone(),
    ));
    update_service.spawn(shutdown_rx.clone());
    let pet_sprites = Arc::new(pb_widgets::pets::PetSpritesStore::new(config_dir.clone()));
    let phone_mic = pb_mac::phone_mic::PhoneMicState::new(config_store.clone());

    let gate = units::pb_gate::GateState {
        local_port: port,
        timings: Arc::new(pb_gate::RequestTimings::default()),
        usb: usb_link.clone(),
        phones: phones.clone(),
        changed: Arc::default(),
        config: config_store.clone(),
        approvals: Some(approval_store.clone()),
        spotify: Some(spotify_control.clone()),
        update: Some(update_service.clone()),
    };
    let on_saved: Option<Arc<dyn Fn() + Send + Sync>> = {
        let clip_w = clipboard_bridge.clone();
        let bridge_w = bridge_stream.clone();
        let poke_w = state_poke.clone();
        let changed = gate.changed.clone();
        let gh_w = github_monitor.clone();
        let q_w = quota_monitor.clone();
        let photos_w = photo_frame.clone();
        let cal_w = calendar_monitor.clone();
        let deck_w = control_deck.clone();
        let cam_w = camera_feeds.clone();
        let rt_handle = tokio::runtime::Handle::current();
        Some(Arc::new(move || {
            if let Some(ref c) = clip_w {
                c.wake_poll();
            }
            bridge_w.wake_waiters();
            gh_w.warm_if_enabled();
            q_w.warm_if_enabled();
            photos_w.settings_saved();
            cam_w.settings_saved();
            deck_w.stop_disabled_controls();
            let dw = deck_w.clone();
            rt_handle.spawn(async move {
                dw.reconcile_radios(true).await;
            });
            cal_w.wake_now();
            changed.notify_waiters();
            poke_w.notify_waiters();
        }))
    };
    let cfg = units::pb_config::ConfigState {
        store: config_store.clone(),
        charge: Some(charge_guard.clone()),
        gate: gate.clone(),
        adb: adb_tracker.clone(),
        local_port: port,
        active_lan_port: lan_cert.as_ref().map(|_| lan_port),
        on_saved: on_saved.clone(),
        on_restart,
    };
    let on_refresh: Option<Arc<dyn Fn() + Send + Sync>> = {
        let q_r = quota_monitor.clone();
        let gh_r = github_monitor.clone();
        let cal_r = calendar_monitor.clone();
        let poke_r = state_poke.clone();
        Some(Arc::new(move || {
            q_r.on_manual_refresh();
            gh_r.on_manual_refresh();
            cal_r.wake_now();
            poke_r.notify_waiters();
        }))
    };
    let push = units::pb_push::PushState {
        store: push_store.clone(),
        on_refresh,
    };
    let bridge = units::pb_bridge::BridgeState {
        listeners: listeners.clone(),
        phones,
        adb: adb_tracker,
        wifi_adb,
        approvals: approval_store.clone(),
        config: config_store.clone(),
        clipboard: clipboard_bridge.clone(),
    };
    let sys = units::pb_sys::SysState {
        procs: proc_monitor,
        apps: app_catalog,
        thermal: thermal_monitor,
        config: config_store.clone(),
    };
    let ai = units::pb_ai::AiState {
        sessions: session_monitor.clone(),
        quotas: quota_monitor,
        usage: usage_monitor,
        github_stars,
        approvals: approval_store.clone(),
        copilot: copilot_approvals,
        ai_activity,
        config: config_store.clone(),
        local_port: port,
    };
    let mac = units::pb_mac::MacState {
        config: config_store.clone(),
        push: push_store.clone(),
        sys: sys_monitor,
        sessions: session_monitor,
        approvals: approval_store,
        audio: audio_ctrl,
        media: media_mon,
        privacy: privacy_mon,
        spectrum: spectrum_mon,
        ping: ping_mon,
        shortcuts: shortcut_runner,
        rules: rule_engine,
        clipboard: clipboard_bridge,
        bridge_stream,
        notifications: notification_bridge,
        batteries: pb_mac::batteries::BatteryMonitor::new(),
        lyrics: pb_mac::lyrics::LyricsService::new(config_store.clone()),
        phone_mic,
        obs: Some(obs_monitor.clone()),
        deck: Some(control_deck.clone()),
        update: Some(update_service.clone()),
        state_poke,
        shutdown: shutdown_rx.clone(),
        machine_name: host_name.clone(),
    };
    let widgets = units::pb_widgets::WidgetsState {
        stocks: stock_service,
        guba: guba_feed,
        command: command_runner,
        calendar: calendar_monitor,
        feeds: feed_monitor,
        websites: website_monitor,
        photos: photo_frame,
        computer_time,
        docker: docker_monitor,
        mail: mail_monitor,
        llamaswap: llamaswap_monitor,
        slack: slack_monitor,
        trello: trello_monitor,
        gitea: gitea_monitor,
        ha: home_assistant,
        charge: charge_guard,
        mqtt: mqtt_service,
        obs: obs_monitor,
        jellyfin: jellyfin_monitor,
        steam: steam_monitor,
        steam_library,
        discord: discord_monitor,
        klipper: klipper_monitor,
        octoprint: octoprint_monitor,
        bambu: bambu_monitor,
        bambu_camera,
        spotify: spotify_control,
        plex: plex_control,
        deck: control_deck,
        camera: camera_feeds,
        dictation: dictation_service,
        update: update_service,
        pets: pet_sprites,
        usb: usb_link,
        config: config_store.clone(),
        local_port: port,
        on_saved,
    };
    let pair = units::pb_pair::PairState {
        config: config_store,
        codes: Arc::new(pb_pair::pairing::PairingCodes::new()),
        lan_cert: lan_cert.clone(),
        lan_port_initial: lan_port,
        lan_status: listeners.lan.clone(),
        local_port: port,
        port_from_arg,
        machine_name: host_name,
    };

    let base_router = units::router(units::AppUnits {
        gate,
        cfg,
        push,
        pair,
        bridge,
        sys,
        ai,
        mac,
        widgets,
    });

    let mut tls_handles = Vec::new();
    for (kind, server, status) in [
        (
            ListenerKind::UsbTls,
            usb.ok().map(|(server, _)| server),
            listeners.usb.clone(),
        ),
        (
            ListenerKind::LanTls,
            lan.ok().flatten(),
            listeners.lan.clone(),
        ),
    ] {
        let Some(server) = server else { continue };
        let handle = axum_server::Handle::new();
        let srv = server.handle(handle.clone());
        let app = base_router.clone().layer(Extension(ListenerCtx {
            kind,
            is_https: true,
        }));
        tokio::spawn(async move {
            if let Err(e) = srv.serve(app.into_make_service()).await {
                status.failed();
                eprintln!("{kind:?} listener stopped: {e}. Check the port and restart.");
            }
        });
        tls_handles.push(handle);
    }

    let local_app = units::pb_gate::local_router(base_router).layer(Extension(ListenerCtx {
        kind: ListenerKind::LocalHttp,
        is_https: false,
    }));
    let listener = listener.tap_io(|tcp| {
        let _ = tcp.set_nodelay(true);
    });
    if let Some((tx, handles)) = handles {
        let _ = tx.send(handles);
    }
    println!("{}", listeners.summary());
    println!(
        "PhoneBox agent {} ready on http://127.0.0.1:{}, phone USB port {} (config: {})",
        pb_config::paths::VERSION,
        port,
        usb_port,
        config_path.display()
    );
    let _ = std::io::stdout().flush();

    let stop_tx = shutdown_tx;
    axum::serve(listener, local_app)
        .with_graceful_shutdown(async move {
            wait_shutdown(shutdown_rx).await;
            let _ = stop_tx.send(true);
        })
        .await
        .map_err(|e| format!("Local HTTP stopped: {e}"))?;
    for h in &tls_handles {
        h.graceful_shutdown(Some(Duration::from_secs(2)));
    }
    let deadline = Instant::now() + Duration::from_secs(2);
    while tls_handles.iter().any(|h| h.connection_count() > 0) && Instant::now() < deadline {
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    if let Err(e) = push_store.flush() {
        eprintln!("saving push data on shutdown: {e}");
    }
    Ok(())
}

fn fatal(error: String) -> ! {
    eprintln!("{error}");
    std::process::exit(1)
}

fn main() {
    touch_fallback_log();
    #[cfg(unix)]
    install_hangup_guard();

    let args: Vec<String> = std::env::args().collect();
    let (config_path, _) = resolve_config_path(&args);
    let probe = args.iter().any(|a| a == "--print-install-dir");
    let result = if probe {
        installer::run(&args, &config_path)
    } else {
        installer::protect_settings(&config_path)
    };
    if let Err(error) = result {
        eprintln!("{error}");
        std::process::exit(1);
    }
    if probe {
        println!("{}", pb_config::paths::install_dir().display());
        return;
    }

    let in_bundle = pb_mac::menubar::running_in_bundle();
    let env_no_bar = std::env::var("PHONEBOX_NO_MENU_BAR").ok();
    let use_menubar = pb_mac::menubar::wanted(&args, in_bundle, env_no_bar.as_deref())
        && pb_mac::menubar::can_run();

    let (shutdown_tx, shutdown_rx) = watch::channel(false);
    let restart_requested = Arc::new(AtomicBool::new(false));

    if !use_menubar {
        let rt = build_tokio_runtime();
        if let Err(error) = rt.block_on(run_server(
            args.clone(),
            shutdown_tx,
            shutdown_rx,
            restart_requested.clone(),
            None,
        )) {
            fatal(error)
        }
        if restart_requested.load(Ordering::SeqCst) {
            if std::env::var("XPC_SERVICE_NAME").as_deref() == Ok("net.oxog.phonebox.agent") {
                std::process::exit(75);
            }
            if let Ok(exe) = std::env::current_exe() {
                let mut forward: Vec<String> = args.into_iter().skip(1).collect();
                if !forward.iter().any(|a| a == "--restart") {
                    forward.push("--restart".to_string());
                }
                let _ = Command::new(exe)
                    .args(&forward)
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .stderr(Stdio::null())
                    .spawn();
            }
        }
        return;
    }

    let server_done = Arc::new(AtomicBool::new(false));
    let (ready_tx, ready_rx) = oneshot::channel();

    let server_args = args.clone();
    let server_done_bg = server_done.clone();
    let shutdown_tx_bg = shutdown_tx.clone();
    let rr_bg = restart_requested.clone();
    let server_thread = std::thread::Builder::new()
        .name("phonebox-server".to_string())
        .spawn(move || {
            let rt = build_tokio_runtime();
            if let Err(error) = rt.block_on(run_server(
                server_args,
                shutdown_tx_bg,
                shutdown_rx,
                rr_bg,
                Some(ready_tx),
            )) {
                fatal(error)
            }
            server_done_bg.store(true, Ordering::SeqCst);
            pb_mac::menubar::stop();
        })
        .expect("spawn server thread");

    if let Ok(handles) = ready_rx.blocking_recv() {
        let log_path = pb_config::paths::log_path().to_string_lossy().into_owned();
        let adb = handles.adb;
        let approvals = handles.approvals;
        let tx_restart = shutdown_tx.clone();
        let rr_click = restart_requested.clone();
        let tx_quit = shutdown_tx.clone();
        let tx_term = shutdown_tx;
        let rr_term = restart_requested.clone();
        let done_term = server_done;

        pb_mac::menubar::run(pb_mac::menubar::MenuBarCallbacks {
            version: pb_config::paths::VERSION.to_string(),
            in_bundle,
            settings_url: handles.settings_url,
            log_path,
            config_dir: handles.config_dir,
            listener_status: Arc::new(move || handles.listeners.summary()),
            phone_via: Arc::new(move || {
                let connected = adb.is_connected() || handles.phones.usb_connected();
                approvals.link_via(connected).map(str::to_string)
            }),
            on_restart: Arc::new(move || {
                rr_click.store(true, Ordering::SeqCst);
                let _ = tx_restart.send(true);
            }),
            on_quit: Arc::new(move || {
                let _ = tx_quit.send(true);
            }),
            on_system_terminate: Arc::new(move || {
                let _ = tx_term.send(true);
                let deadline = Instant::now() + Duration::from_secs(10);
                while !done_term.load(Ordering::SeqCst) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(50));
                }
                rr_term.load(Ordering::SeqCst)
            }),
        });
    }

    let _ = server_thread.join();

    if restart_requested.load(Ordering::SeqCst)
        && let Ok(exe) = std::env::current_exe()
    {
        let mut forward: Vec<String> = args.into_iter().skip(1).collect();
        if !forward.iter().any(|a| a == "--restart") {
            forward.push("--restart".to_string());
        }
        let _ = Command::new(exe)
            .args(&forward)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
    }
}
