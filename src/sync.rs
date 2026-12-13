//! Device sync protocol shared by the host adapter and cross-runtime tests.
use crate::{contracts::*, store};
use serde::Deserialize;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const PACKAGE: &str = "com.taskschd.dfwatch";
pub const ROUTE: &str = "pages/sync";
pub const MIN_BUILD: u32 = 34;
pub const TIMEOUT: i64 = 5000;

pub fn empty() -> PersistedData {
    PersistedData {
        schema_version: LIVE_VERSION,
        settings: PluginSettings {
            retention_count: 5,
            auto_backup_on_launch: false,
        },
        backups: vec![],
        snapshot: Snapshot {
            device: None,
            schema_version: LIVE_VERSION,
            source: "vela".into(),
            captured_at: 0,
            source_game_version: "—".into(),
            matches: vec![],
            inventory: vec![],
            facilities: vec![],
            missions: vec![],
            player: Player {
                name: "未同步".into(),
                level: 1,
                funds: 0,
                warehouse_capacity: 1,
                warehouse_used: 0,
                completed_runs: 0,
                experience: None,
                lifetime_kd: Default::default(),
            },
        },
    }
}

pub fn device_key(addr: &str) -> String {
    format!(
        "{:x}",
        Sha256::digest(
            addr.trim()
                .replace('-', ":")
                .to_ascii_uppercase()
                .as_bytes()
        )
    )
}
pub fn folder(root: &Path, key: &str) -> Result<PathBuf, String> {
    if key.len() != 64 || !key.bytes().all(|v| v.is_ascii_hexdigit()) {
        return Err("请选择设备".into());
    }
    let data = root.join("data");
    let dir = data.join(key);
    for path in [&data, &dir] {
        if let Ok(meta) = fs::symlink_metadata(path) {
            if !meta.is_dir() || meta.is_symlink() {
                return Err("本地目录异常".into());
            }
        }
    }
    Ok(dir)
}
pub fn load_device(root: &Path, key: &str) -> Result<PersistedData, String> {
    let data = store::load(&folder(root, key)?)?;
    if data.schema_version != LIVE_VERSION {
        return Err("设备快照格式不兼容".into());
    }
    Ok(data)
}
pub fn save_device(root: &Path, s: &AppState) -> Result<(), String> {
    let dir = folder(root, &s.link.selected)?;
    if s.data.schema_version != LIVE_VERSION {
        return Err("设备数据版本错误".into());
    }
    fs::create_dir_all(&dir).map_err(|e| format!("设备目录创建失败 {e}"))?;
    store::save(&dir, &s.data)
}
pub fn offline_devices(root: &Path) -> Vec<Device> {
    let mut items = vec![];
    if let Ok(paths) = fs::read_dir(root.join("data")) {
        for path in paths.flatten() {
            let key = path.file_name().to_string_lossy().to_string();
            if folder(root, &key).is_err() {
                continue;
            }
            let name = load_device(root, &key)
                .ok()
                .and_then(|d| d.snapshot.device)
                .unwrap_or_else(|| "离线设备".into());
            items.push(Device {
                key,
                name,
                address: None,
            });
        }
    }
    items.sort_by(|a, b| a.key.cmp(&b.key));
    items
}
pub fn select(state: &mut AppState, root: &Path, key: &str, backed_up: bool) -> Result<(), String> {
    if !state.link.devices.iter().any(|d| d.key == key) {
        return Err("设备已变化，请刷新".into());
    }
    let mut next = AppState::new(load_device(root, key)?);
    next.auto_backup_done = backed_up;
    next.auto_backup_pending &= !backed_up;
    next.timezone_offset_minutes = state.timezone_offset_minutes;
    next.link.devices = std::mem::take(&mut state.link.devices);
    next.link.legacy = std::mem::take(&mut state.link.legacy);
    next.link.selected = key.into();
    *state = next;
    Ok(())
}
pub fn digest(text: &str) -> u32 {
    text.encode_utf16().fold(0x811c9dc5, |h, c| {
        (h ^ u32::from(c)).wrapping_mul(0x01000193)
    })
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Header {
    game_version: String,
    #[serde(default)]
    transfers: u8,
    #[serde(default)]
    can_undo: bool,
    inventory: usize,
    matches: usize,
    player: Player,
    facilities: Vec<Facility>,
}
#[derive(Deserialize)]
struct Packet {
    v: u8,
    s: String,
    n: u32,
    part: u32,
    more: bool,
    data: String,
    hash: u32,
    error: String,
}
#[derive(Deserialize)]
struct Log {
    index: u32,
    count: u32,
    start: u32,
    lines: Vec<String>,
}
pub enum Received {
    Ignore,
    Send,
    Pong,
    Complete(Snapshot),
    Lines(String, u32, Vec<String>),
    Reply(String),
}

pub struct Link {
    pub address: String,
    pub key: String,
    pub ready: bool,
    pub extended: bool,
    pub can_undo: bool,
    extra: Option<Value>,
    queued: Option<crate::transfer::Command>,
    pub deadline: i64,
    pub op: &'static str,
    name: String,
    session: String,
    seq: u32,
    part: u32,
    offset: usize,
    id: String,
    retries: u8,
    queued_log: Option<(String, u32)>,
    body: String,
    inventory: usize,
    matches: usize,
    draft: Option<Snapshot>,
}
impl Link {
    pub fn start(address: String, name: String, session: String, now: i64) -> Self {
        Self {
            key: device_key(&address),
            address,
            name,
            session,
            ready: false,
            extended: false,
            can_undo: false,
            extra: None,
            queued: None,
            seq: 1,
            op: "hello",
            part: 0,
            offset: 0,
            id: String::new(),
            deadline: now + TIMEOUT,
            retries: 0,
            queued_log: None,
            body: String::new(),
            inventory: 0,
            matches: 0,
            draft: None,
        }
    }
    pub fn request(&self) -> String {
        let mut msg = json!({"v":1,"s":self.session,"n":self.seq,"part":self.part,"op":self.op,"offset":self.offset,"id":self.id});
        if let Some(extra) = &self.extra {
            msg["extra"] = extra.clone()
        }
        msg.to_string()
    }
    pub fn bye(&self) -> String {
        json!({"v":1,"s":self.session,"n":self.seq+1,"part":0,"op":"bye"}).to_string()
    }
    pub fn progress(&self) -> String {
        match &self.draft {
            Some(d) => format!(
                "同步中 · 仓库 {}/{} · 战绩 {}/{}",
                d.inventory.len(),
                self.inventory,
                d.matches.len(),
                self.matches
            ),
            None if self.op == "log" => "正在读取对局日志…".into(),
            _ => "正在连接游戏，请保持手表亮屏。如未自动打开，请进入「系统 → 同步器」。".into(),
        }
    }
    fn next(&mut self, op: &'static str, offset: usize, now: i64) {
        self.extra = None;
        self.seq += 1;
        self.part = 0;
        self.retries = 0;
        self.op = op;
        self.offset = offset;
        self.deadline = now + TIMEOUT;
    }
    pub fn command(&mut self, command: crate::transfer::Command, now: i64) -> Result<bool, String> {
        if !self.extended {
            return Err("此操作需要游戏 2.0.0-pre.2 或更新版本".into());
        }
        if self.op == "ping" && self.queued.is_none() && self.queued_log.is_none() {
            self.queued = Some(command);
            return Ok(false);
        }
        if self.op != "idle" {
            return Err("通信中，请稍后重试".into());
        }
        let (op, offset, id, extra) = command;
        self.next(op, offset, now);
        self.id = id;
        self.extra = extra;
        if matches!(op, "review" | "save-list" | "prepare" | "apply") {
            self.deadline = now + 90000;
        }
        if self.request().len() > 1024 {
            return Err("发送分片过长".into());
        }
        Ok(true)
    }
    pub fn log(&mut self, id: String, page: u32, now: i64) -> Result<(), String> {
        // A detail can open while a keepalive is outstanding. Preserve request order.
        if self.op == "ping" && self.queued_log.is_none() {
            self.queued_log = Some((id, page));
            return Ok(());
        }
        if self.op != "idle" {
            return Err("通信中，请稍后重试".into());
        }
        self.id = id;
        self.next("log", page as usize, now);
        Ok(())
    }
    pub fn tick(&mut self, now: i64) -> Result<bool, String> {
        if now < self.deadline {
            return Ok(false);
        }
        if self.op == "idle" {
            self.next("ping", 0, now)
        } else {
            if self.retries >= 3 {
                return Err("通信超时。请在手表打开「系统 → 同步器」再连接。".into());
            }
            self.retries += 1;
            self.deadline = now + TIMEOUT;
        }
        Ok(true)
    }
    pub fn receive(&mut self, raw: &str, now: i64) -> Result<Received, String> {
        if raw.len() > 16384 {
            return Ok(Received::Ignore);
        }
        let Ok(mut value) = serde_json::from_str::<Value>(raw) else {
            return Ok(Received::Ignore);
        };
        if value
            .get("addr")
            .is_some_and(|a| a.as_str().map(device_key).as_ref() != Some(&self.key))
            || value
                .get("pkgName")
                .is_some_and(|p| p.as_str() != Some(PACKAGE))
        {
            return Ok(Received::Ignore);
        }
        if let Some(inner) = value
            .get("payloadText")
            .filter(|v| v.is_string())
            .or_else(|| value.get("payload"))
        {
            value = inner.clone()
        }
        for _ in 0..2 {
            if let Some(text) = value.as_str() {
                value = serde_json::from_str(text).unwrap_or(Value::Null)
            }
        }
        let Ok(packet) = serde_json::from_value::<Packet>(value) else {
            return Ok(Received::Ignore);
        };
        if packet.s != self.session {
            return Ok(Received::Ignore);
        }
        if packet.n == 0 && !packet.error.is_empty() {
            return Err(packet.error);
        }
        if self.op == "idle" || packet.n != self.seq || packet.part != self.part {
            return Ok(Received::Ignore);
        }
        if packet.v != 1 {
            return Err("请更新游戏和同步器".into());
        }
        if digest(&packet.data) != packet.hash {
            return Ok(Received::Ignore);
        }
        if !packet.error.is_empty() {
            return Err(packet.error);
        }
        if packet.data.is_empty() || self.body.len() + packet.data.len() > store::MAX_DOCUMENT_BYTES
        {
            return Err("回包长度异常".into());
        }
        self.body.push_str(&packet.data);
        if packet.more {
            self.part += 1;
            self.retries = 0;
            self.deadline = now + TIMEOUT;
            return Ok(Received::Send);
        }
        let body = std::mem::take(&mut self.body);
        let invalid = |e: serde_json::Error| format!("设备数据格式错误 {e}");
        match self.op {
            "hello" => {
                let h: Header = serde_json::from_str(&body).map_err(invalid)?;
                if h.inventory > 4096 || h.matches > 100_000 {
                    return Err("快照过大，请调整手表保留上限".into());
                }
                self.ready = true;
                self.extended = h.transfers == 1;
                self.can_undo = h.can_undo;
                self.inventory = h.inventory;
                self.matches = h.matches;
                self.draft = Some(Snapshot {
                    schema_version: LIVE_VERSION,
                    device: Some(self.name.clone()),
                    source: "vela".into(),
                    captured_at: now,
                    source_game_version: h.game_version,
                    player: h.player,
                    facilities: h.facilities,
                    inventory: vec![],
                    matches: vec![],
                    missions: vec![],
                });
            }
            "items" => {
                let rows: Vec<Item> = serde_json::from_str(&body).map_err(invalid)?;
                if rows.is_empty() || rows.len() > 8 || self.offset + rows.len() > self.inventory {
                    return Err("仓库分页异常".into());
                }
                self.draft
                    .as_mut()
                    .ok_or("快照已过期")?
                    .inventory
                    .extend(rows)
            }
            "matches" => {
                let rows: Vec<MatchRecord> = serde_json::from_str(&body).map_err(invalid)?;
                if rows.is_empty()
                    || rows.len() > 4
                    || self.offset + rows.len() > self.matches
                    || rows.iter().any(|m| !m.logs.is_empty())
                {
                    return Err("战绩分页异常".into());
                }
                self.draft
                    .as_mut()
                    .ok_or("快照已过期")?
                    .matches
                    .extend(rows)
            }
            "log" => {
                let l: Log = serde_json::from_str(&body).map_err(invalid)?;
                if l.index as usize != self.offset
                    || l.index >= l.count
                    || l.index.checked_mul(24) != Some(l.start)
                    || l.lines.len() > 24
                {
                    return Err("日志分页异常".into());
                }
                self.op = "idle";
                self.deadline = now + 10000;
                return Ok(Received::Lines(self.id.clone(), l.index, l.lines));
            }
            "ping" | "end" => {
                if serde_json::from_str::<Value>(&body).map_err(invalid)?["ok"] != true {
                    return Err("读取未完成".into());
                }
                self.op = "idle";
                self.deadline = now + 10000;
                if let Some(mut snapshot) = self.draft.take() {
                    snapshot.captured_at = now;
                    store::validate_snapshot(&snapshot)?;
                    return Ok(Received::Complete(snapshot));
                }
                if let Some(command) = self.queued.take() {
                    self.command(command, now)?;
                    return Ok(Received::Send);
                }
                if let Some((id, page)) = self.queued_log.take() {
                    self.log(id, page, now)?;
                    return Ok(Received::Send);
                }
                return Ok(Received::Pong);
            }
            "prepare" | "upload" | "review" | "apply" | "dismiss" | "save-list" | "save-read" => {
                self.op = "idle";
                self.id.clear();
                self.extra = None;
                self.deadline = now + 10000;
                return Ok(Received::Reply(body));
            }
            _ => return Ok(Received::Ignore),
        }
        let d = self.draft.as_ref().ok_or("缺少快照")?;
        if d.inventory.len() < self.inventory {
            self.next("items", d.inventory.len(), now)
        } else if d.matches.len() < self.matches {
            self.next("matches", d.matches.len(), now)
        } else {
            self.next("end", 0, now)
        }
        Ok(Received::Send)
    }
}
