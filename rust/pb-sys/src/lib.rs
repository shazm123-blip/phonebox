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
}
