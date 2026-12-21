//! User-managed price book. Only the initial seed and reset action use the bundled snapshot.
use super::*;
use sha2::{Digest, Sha256};
use std::io::{self, Read};

const SEED: &str = include_str!("prices.json");
const MAX_SIZE: u64 = 512 * 1024;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Rates {
    input: f64,
    output: f64,
    cache_read: f64,
    cache_write: f64,
}
impl Rates {
    pub(super) fn values(&self) -> [f64; 4] {
        [self.input, self.output, self.cache_read, self.cache_write]
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct ModelPrice {
    name: String,
    pub(super) standard: Rates,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) long: Option<Rates>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) hour_write: Option<f64>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct PriceBook {
    version: u32,
    pub(super) as_of: String,
    pub(super) long_context_above: i64,
    models: Vec<ModelPrice>,
    #[serde(skip)]
    index: HashMap<String, usize>,
}

impl Default for PriceBook {
    fn default() -> Self {
        Self::parse(SEED.as_bytes()).expect("bundled prices.json")
    }
}

impl PriceBook {
    fn parse(data: &[u8]) -> Result<Self, String> {
        if data.len() > MAX_SIZE as usize {
            return Err("文件超过 512 KB".into());
        }
        let mut book: Self =
            serde_json::from_slice(data).map_err(|e| format!("价目表格式有误，{e}"))?;
        if book.version != 1
            || book.models.is_empty()
            || book.long_context_above <= 0
            || parse_ymd_days(&book.as_of).map(format_ymd_days).as_ref() != Some(&book.as_of)
        {
            return Err("请检查版本、价格日期、长上下文阈值和模型列表".into());
        }
        for (i, row) in book.models.iter().enumerate() {
            let name = row.name.trim();
            if name.is_empty()
                || name != row.name
                || name.len() > 160
                || name.chars().any(char::is_control)
                || book.index.insert(name.to_ascii_lowercase(), i).is_some()
            {
                return Err(format!("第 {} 行模型名为空、重复或格式错误", i + 1));
            }
            if row.long.is_some() && row.hour_write.is_some() {
                return Err(format!(
                    "{name} 请选择长上下文或一小时写入计价，不能同时启用"
                ));
            }
            if row
                .standard
                .values()
                .into_iter()
                .chain(row.long.iter().flat_map(Rates::values))
                .chain(row.hour_write)
                .any(|x| !x.is_finite() || !(0.0..=1_000_000.0).contains(&x))
            {
                return Err(format!("{name} 单价应在 0 到 1,000,000 美元之间"));
            }
        }
        Ok(book)
    }
    pub(super) fn find(&self, name: &str) -> Option<&ModelPrice> {
        self.index
            .get(&name.to_ascii_lowercase())
            .map(|i| &self.models[*i])
    }
}

fn write_atomic(path: &Path, data: &[u8]) -> io::Result<()> {
    let tmp = path.with_extension(format!("{}.tmp", std::process::id()));
    let mut opts = OpenOptions::new();
    opts.create_new(true).write(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    let result = (|| {
        file.write_all(data)?;
        file.sync_all()?;
        fs::rename(&tmp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(tmp);
    }
    result
}

fn read(path: &Path) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    File::open(path)
        .and_then(|f| f.take(MAX_SIZE + 1).read_to_end(&mut data))
        .map_err(|e| e.to_string())?;
    Ok(data)
}

pub(super) struct Store {
    path: Option<PathBuf>,
    pub(super) active: PriceBook,
    revision: String,
    warning: Option<String>,
}

impl Store {
    pub(super) fn new(path: Option<PathBuf>) -> Self {
        let mut s = Self {
            path,
            active: PriceBook::default(),
            revision: String::new(),
            warning: None,
        };
        if let Some(path) = &s.path {
            if let Some(parent) = path.parent() {
                let _ = fs::create_dir_all(parent);
            }
            if let Some(bak) = s.backup() {
                s.active = bak;
            }
            if !path.exists() {
                let _ = write_atomic(path, &serde_json::to_vec_pretty(&s.active).unwrap());
            }
            s.reload();
        }
        s
    }
    fn backup(&self) -> Option<PriceBook> {
        PriceBook::parse(&read(&self.path.as_ref()?.with_extension("json.bak")).ok()?).ok()
    }
    pub(super) fn reload(&mut self) {
        let Some(path) = &self.path else { return };
        let data = match read(path) {
            Ok(data) => data,
            Err(e) => {
                self.warning = Some(format!("读不到价目表，沿用上次可用价格。{e}"));
                self.revision.clear();
                return;
            }
        };
        let revision = hex::encode(Sha256::digest(&data));
        if revision == self.revision {
            return;
        }
        self.revision = revision;
        match PriceBook::parse(&data) {
            Ok(book) => {
                self.active = book;
                self.warning = None;
            }
            Err(e) => self.warning = Some(format!("沿用上次可用价格。{e}")),
        }
    }
    fn status(&self) -> Value {
        json!({"book":self.active,"revision":self.revision,"warning":self.warning,
            "backup":self.backup(),"defaults":PriceBook::default()})
    }
    fn save(&mut self, input: &Value) -> Result<(), String> {
        self.reload();
        if input["revision"].as_str() != Some(&self.revision) {
            return Err("价目表已在其他位置更改，请重新载入再保存".into());
        }
        let next = PriceBook::parse(&serde_json::to_vec(&input["book"]).unwrap())?;
        let data = serde_json::to_vec_pretty(&next).unwrap();
        PriceBook::parse(&data)?;
        let path = self.path.as_ref().ok_or("未设置保存路径")?;
        if self.warning.is_none() {
            write_atomic(
                &path.with_extension("json.bak"),
                &serde_json::to_vec_pretty(&self.active).unwrap(),
            )
            .map_err(|e| format!("备份失败，{e}"))?;
        }
        write_atomic(path, &data).map_err(|e| format!("保存失败，{e}"))?;
        self.active = next;
        self.revision = hex::encode(Sha256::digest(&data));
        self.warning = None;
        Ok(())
    }
}

impl UsageMonitor {
    pub fn price_settings(&self) -> Value {
        let mut store = self.prices.lock().unwrap_or_else(|e| e.into_inner());
        store.reload();
        store.status()
    }
    pub fn save_prices(&self, input: &Value) -> Result<Value, String> {
        let response = {
            let mut store = self.prices.lock().unwrap_or_else(|e| e.into_inner());
            store.save(input)?;
            store.status()
        };
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .last_refresh = None;
        Ok(response)
    }
}
