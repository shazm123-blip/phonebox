//! Runtime status shared by the local settings API, pairing flow and menu.
use serde_json::{Value, json};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Endpoint {
    port: u16,
    enabled: bool,
    problem: Arc<Mutex<Option<&'static str>>>,
}

impl Endpoint {
    pub fn new(port: u16, enabled: bool, problem: Option<&'static str>) -> Self {
        Self {
            port,
            enabled,
            problem: Arc::new(Mutex::new(problem)),
        }
    }
    pub fn problem(&self) -> Option<&'static str> {
        *self.problem.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn failed(&self) {
        *self.problem.lock().unwrap_or_else(|e| e.into_inner()) = Some("stopped");
    }
    pub fn active(&self) -> bool {
        self.enabled && self.problem().is_none()
    }
    fn label(&self) -> &'static str {
        if !self.enabled {
            "off"
        } else {
            self.problem().unwrap_or("ready")
        }
    }
    fn json(&self) -> Value {
        json!({"port":self.port,"status":self.label()})
    }
}

#[derive(Clone)]
pub struct Listeners {
    pub local: u16,
    pub usb: Endpoint,
    pub lan: Endpoint,
}
impl Listeners {
    pub fn summary(&self) -> String {
        format!(
            "Local {} · USB {} · Wi-Fi {}",
            self.local,
            self.usb.label(),
            self.lan.label()
        )
    }
    pub fn json(&self) -> Value {
        json!({"local":{"port":self.local,"status":"ready"},"usb":self.usb.json(),"lan":self.lan.json()})
    }
}
