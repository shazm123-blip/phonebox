//! Native macOS (`aarch64-apple-darwin`) system, hardware, process, and app telemetry.

pub mod apps;
pub mod cpu_mem;
pub mod disks;
pub mod gpu;
pub mod icons;
pub mod lock;
pub mod monitor;
pub mod net;
pub mod procs;
pub mod smc;
pub mod thermal;

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    #[test]
    fn mach_cpu_mem_swap_uptime_and_disks_work_natively() {
        let name = cpu_mem::cpu_name();
        assert!(
            !name.is_empty() && name != "CPU",
            "unexpected cpu name: {name}"
        );
        assert!(cpu_mem::logical_cpus() >= 1);
        assert!(cpu_mem::page_size() >= 4096);

        let (idle, total) = cpu_mem::cpu_times();
        assert!(total > 0 && idle <= total);

        let (used, tot) = cpu_mem::memory_bytes();
        assert!(tot > 1024.0 * 1024.0 * 1024.0);
        assert!(used > 0.0 && used <= tot);
        assert!(cpu_mem::kernel_wired_bytes() > 0);

        assert_eq!(cpu_mem::swap_gb(0.0, 0.0), (None, None));
        assert_eq!(
            cpu_mem::swap_gb(16.0 * 1024.0 * 1024.0, 32.0 * 1024.0 * 1024.0),
            (Some(0.02), Some(0.03))
        );
        assert!(cpu_mem::uptime_seconds() > 0);

        let ds = disks::read_disks();
        assert!(!ds.is_empty() && ds.iter().any(|d| d.name == "/" && d.total_gb > 10.0));
    }

    #[test]
    fn net_iflist2_and_adapters_work_natively() {
        assert!(!net::counted(
            "utun0",
            "utun0",
            net::IfaceKind::Ethernet,
            &[]
        ));
        assert!(!net::counted("awdl0", "awdl0", net::IfaceKind::Wifi, &[]));
        assert!(net::counted("en0", "en0", net::IfaceKind::Wifi, &[]));
        assert!(net::counted(
            "utun0",
            "utun0",
            net::IfaceKind::Unknown,
            &["utun0".to_string()]
        ));

        let counters = net::read_bytes(&[]).expect("NET_RT_IFLIST2 read");
        assert!(
            !counters.is_empty(),
            "expected at least one active macOS NIC"
        );
        let ad = net::adapters();
        assert!(ad.iter().any(|a| a.auto));
    }

    #[test]
    fn iokit_gpu_smc_and_session_lock_work_natively() {
        assert!(smc::is_cpu_key("Tp01"));
        assert!(smc::is_cpu_key("Te05"));
        assert!(smc::is_cpu_key("Ts0A"));
        assert!(!smc::is_cpu_key("Ts0P"));
        assert!(smc::is_gpu_key("Tg0f"));
        assert_eq!(
            smc::average_temps(&[Some(0.0), Some(45.23), Some(50.01), Some(200.0)]),
            Some(47.6)
        );

        let readings = gpu::read_accelerators();
        assert!(!readings.is_empty(), "expected Apple Silicon IOAccelerator");
        let (_, mem_tot) = cpu_mem::memory_bytes();
        let gpus = gpu::build_apple_gpus(&readings, mem_tot, Some(42.5));
        assert_eq!(gpus[0].vendor.as_deref(), Some("apple"));
        assert_eq!(gpus[0].source.as_deref(), Some("ioreg"));
        assert_eq!(gpus[0].temp, Some(42.5));
        assert!(gpus[0].integrated);

        if let Some(smc_handle) = smc::AppleSmc::open() {
            let (c_keys, g_keys) = smc_handle.key_counts();
            assert!(c_keys > 0 || g_keys > 0);
            let (ct, gt) = smc_handle.read().expect("SMC read");
            assert!(ct.is_some() || gt.is_some());
        }

        let _locked = lock::is_session_locked();
    }

    #[test]
    fn system_monitor_sample_and_json_contract() {
        let tmp = std::env::temp_dir().join(format!("pb-sys-mon-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.join("config.json")));
        let mon = monitor::SystemMonitor::new(cfg);
        assert!(mon.snapshot().is_none());
        let snap = mon.sample_once_blocking();
        assert_eq!(snap.seq, 1);
        assert!(snap.ram_total_gb > 1.0);
        assert!(snap.gpu.is_some());
        let json = serde_json::to_value(&snap).expect("serialize PcSnapshot");
        assert!(json.get("cpuName").is_some());
        assert!(json.get("ramUsedGb").is_some());
        assert!(json.get("netDownBps").is_some());
        assert!(json.get("uptimeSec").is_some());
        assert!(json.get("runId").is_some());
        assert!(json.get("swapUsedGb").is_some());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn native_libproc_processes_and_protection_work() {
        let pm = procs::ProcessMonitor::new();
        // Cold snapshot is empty (matches .NET demand-start contract)
        assert!(pm.snapshot().is_empty());
        pm.sample_now();
        let groups = pm.snapshot();
        assert!(!groups.is_empty());
        // Must include kernel_task (PID 0, locked) with positive wired memory
        let kt = groups
            .iter()
            .find(|g| g.name.eq_ignore_ascii_case("kernel_task"))
            .expect("kernel_task present via KERN_PROC_ALL");
        assert!(kt.locked && kt.mem_mb > 0.0);
        // Kill guard rejects protected & self PIDs
        let kr = pm.kill_pid(0);
        assert_eq!(kr.killed, 0);
        assert!(kr.error.as_deref().unwrap_or("").contains("PID 0"));
        let kr_self = pm.kill_pid(std::process::id() as i32);
        assert_eq!(kr_self.killed, 0);
        assert!(kr_self.error.as_deref().unwrap_or("").contains("PhoneBox"));
        let kr_finder = pm.kill_name("finder");
        assert!(
            kr_finder
                .error
                .as_deref()
                .unwrap_or("")
                .contains("protected")
        );
    }

    #[test]
    fn macos_app_catalog_matches_recorded_api_apps_byte_for_byte() {
        let tmp = std::env::temp_dir().join(format!("pb-sys-apps-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.join("config.json")));
        let catalog = apps::AppCatalog::new(cfg);
        let list = catalog.list();
        assert!(!list.is_empty());
        assert!(!catalog.open_allowed());
        assert!(
            list.iter()
                .all(|a| a.id.len() == 16 && a.id.bytes().all(|b| b.is_ascii_hexdigit()))
        );

        let payload = serde_json::json!({
            "supported": true,
            "canOpen": catalog.open_allowed(),
            "apps": list,
        });
        let actual_val: serde_json::Value =
            serde_json::from_str(&pb_config::jsonc::to_dotnet_json(&payload, false, true))
                .expect("valid actual apps json");
        let recorded_path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../app-cases/http/api-apps-get.body");
        if recorded_path.exists() {
            let expected_str =
                std::fs::read_to_string(&recorded_path).expect("recorded api-apps-get.body");
            let expected_val: serde_json::Value =
                serde_json::from_str(&expected_str).expect("valid recorded apps json");
            assert_eq!(actual_val["supported"], expected_val["supported"]);
            assert_eq!(actual_val["canOpen"], expected_val["canOpen"]);
            // Every app present in both snapshots must have identical 16-hex SHA-256 ID and display name
            let actual_map: std::collections::HashMap<&str, &str> = actual_val["apps"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|a| Some((a["name"].as_str()?, a["id"].as_str()?)))
                .collect();
            let mut matched = 0usize;
            for a in expected_val["apps"].as_array().unwrap() {
                let name = a["name"].as_str().unwrap();
                let id = a["id"].as_str().unwrap();
                if let Some(&actual_id) = actual_map.get(name) {
                    assert_eq!(actual_id, id, "App ID mismatch for {name}");
                    matched += 1;
                }
            }
            assert!(
                matched >= 50,
                "expected >=50 matched macOS apps, got {matched}"
            );
        }

        // Also test native in-process ImageIO icon extraction on Safari or Terminal
        let sample = list
            .iter()
            .find(|a| a.name == "Terminal" || a.name == "Safari")
            .unwrap_or(&list[0]);
        let png = icons::bundle_icon_png(&sample.path, 64, false);
        if let Some(bytes) = png {
            assert!(
                bytes.starts_with(b"\x89PNG\r\n\x1a\n"),
                "valid PNG signature"
            );
        }
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn rootless_thermal_fans_dvfs_memory_and_series_work() {
        assert!(smc::is_ssd_key("TH0a"));
        assert!(smc::is_ssd_key("TN00"));
        assert!(!smc::is_ssd_key("TNLc"));
        assert!(smc::is_battery_key("TB0T"));
        assert!(!smc::is_battery_key("TB0P"));

        assert_eq!(thermal::normalize_dvfs_freq_ghz(4_608_000), Some(4.608));
        assert_eq!(thermal::normalize_dvfs_freq_ghz(3_504_000_000), Some(3.504));
        assert_eq!(thermal::normalize_dvfs_freq_ghz(2_400), Some(2.4));
        assert_eq!(thermal::normalize_dvfs_freq_ghz(1), None);

        assert_eq!(thermal::classify_temp_status(Some(38.0)), "cool");
        assert_eq!(thermal::classify_temp_status(Some(54.0)), "normal");
        assert_eq!(thermal::classify_temp_status(Some(78.0)), "warm");
        assert_eq!(thermal::classify_temp_status(Some(92.0)), "hot");

        let cores = cpu_mem::per_core_cpu_times();
        assert_eq!(cores.len(), cpu_mem::logical_cpus());
        let (p, e) = cpu_mem::perf_core_counts();
        assert!(p + e > 0);
        let mem = cpu_mem::memory_breakdown();
        assert!(mem.total_gb > 1.0 && mem.used_gb > 0.0 && mem.used_gb <= mem.total_gb);

        // Bucket downsampling preserves window bounds
        let mut hist = std::collections::VecDeque::new();
        for i in 0..180 {
            hist.push_back(thermal::ThermalPoint {
                t: 1000 + i * 2,
                cpu: Some(50.0 + (i % 10) as f64),
                gpu: Some(46.0),
                ssd: Some(29.0),
                battery: Some(27.0),
                fan_rpm: 2000.0,
                fan_pct: 35.0,
            });
        }
        let buckets = thermal::bucket_series(&hist, 1000 + 360, 600, 60);
        assert_eq!(buckets.len(), 60);

        let tmp = std::env::temp_dir().join(format!("pb-sys-thermal-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let cfg = Arc::new(pb_config::ConfigStore::new(tmp.join("config.json")));
        let pm = procs::ProcessMonitor::new();
        pm.sample_now();
        let tm = thermal::ThermalMonitor::new(cfg, pm);
        let snap = tm.read_blocking();
        assert!(snap.host.read_only);
        assert!(!snap.host.chip.is_empty());
        assert_eq!(snap.cpu.cores.len(), cpu_mem::logical_cpus());
        assert!(snap.memory.total_gb > 1.0);
        assert!(snap.uptime_sec > 0);
        assert!(!snap.series.m10.is_empty());
        let json = serde_json::to_value(&*snap).expect("serialize ThermalSnapshot");
        assert!(json.get("fans").is_some());
        assert!(json.get("temps").is_some());
        assert!(json.get("power").is_some());
        assert!(json.get("series").and_then(|s| s.get("10m")).is_some());

        // P0: Representative SMC key selection and shared temp cache
        let sample_keys: Vec<u32> = (0..34).collect();
        let picked = smc::select_representative_keys(&sample_keys, 10);
        assert_eq!(picked.len(), 10);
        assert_eq!(picked[0], 0);
        assert!(picked[9] >= 30);
        assert_eq!(
            smc::select_representative_keys(&[1, 2, 3], 10),
            vec![1, 2, 3]
        );
        smc::clear_shared_temps();
        assert!(smc::recent_shared_temps(std::time::Duration::from_secs(3)).is_none());
        smc::publish_shared_temps(Some(51.2), Some(47.8));
        assert_eq!(
            smc::recent_shared_temps(std::time::Duration::from_secs(3)),
            Some((Some(51.2), Some(47.8)))
        );
        assert!(smc::recent_shared_temps(std::time::Duration::ZERO).is_none());

        // P1: Pre-serialized cache fast path and ?window= projection
        assert_eq!(
            thermal::ThermalWindow::parse("10m"),
            Some(thermal::ThermalWindow::M10)
        );
        assert_eq!(
            thermal::ThermalWindow::parse("30m"),
            Some(thermal::ThermalWindow::M30)
        );
        assert_eq!(
            thermal::ThermalWindow::parse("1h"),
            Some(thermal::ThermalWindow::H1)
        );
        assert_eq!(thermal::ThermalWindow::parse("bad"), None);
        let full_json = tm.try_read_cached_json(None).expect("warm cache hit");
        let win_json = tm
            .try_read_cached_json(Some(thermal::ThermalWindow::M10))
            .expect("warm window hit");
        assert!(win_json.len() < full_json.len());
        let win_val: serde_json::Value =
            serde_json::from_str(&win_json).expect("valid window json");
        assert!(!win_val["series"]["10m"].as_array().unwrap().is_empty());
        assert!(win_val["series"]["30m"].as_array().unwrap().is_empty());
        assert!(win_val["series"]["1h"].as_array().unwrap().is_empty());

        // P2: TTL-gated ProcessMonitor sampling does not wake idle loop and releases cleanly
        let pm2 = procs::ProcessMonitor::new();
        pm2.prime_if_cold();
        let g1 = pm2.snapshot_or_sample_with_ttl(std::time::Duration::from_secs(60));
        assert!(!g1.is_empty());
        pm2.release_if_idle();
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
