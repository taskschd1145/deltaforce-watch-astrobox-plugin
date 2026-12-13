//! File interchange and one-at-a-time commands for opted-in game writes.
use crate::{
    contracts::*,
    export, store,
    sync::{PACKAGE, digest},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::HashSet;

pub type Command = (&'static str, usize, String, Option<Value>);
type Files = Vec<(String, String)>;
const SAVE: &str = "deltaforce-vela-save";
const FILE_LIMIT: usize = 512 * 1024;
const TOTAL_LIMIT: usize = 12 * 1024 * 1024;

#[derive(Debug, Deserialize, Clone, Eq, PartialEq)]
pub struct Review {
    pub summary: String,
    pub detail: Vec<String>,
    pub token: String,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Portable {
    format: String,
    version: u32,
    package: String,
    game_version: String,
    captured_at: i64,
    files: Files,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    save: Portable,
    sha256: String,
}
fn hash(save: &Portable) -> Result<String, String> {
    let encoded = serde_json::to_vec(save).map_err(|e| e.to_string())?;
    Ok(format!("{:x}", Sha256::digest(encoded)))
}
fn paths_valid<'a>(paths: impl Iterator<Item = &'a str>) -> bool {
    let mut seen = HashSet::new();
    for path in paths {
        let Some((dir, file)) = path.split_once('/') else {
            return false;
        };
        if path.len() > 200
            || !seen.insert(path)
            || !file.ends_with(".json")
            || file.contains("..")
            || !file
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b"-_.~".contains(&b))
        {
            return false;
        }
        if !match dir {
            "tutorial" | "profile" | "battlefield" => file == "current.json",
            "operations" => {
                file == "current.json" || file.starts_with("log-") || file.starts_with("container-")
            }
            "match-history" | "battle-history" => {
                matches!(file, "index-a.json" | "index-b.json") || file.starts_with("match-v1-")
            }
            _ => false,
        } {
            return false;
        }
    }
    (1..=4096).contains(&seen.len()) && seen.iter().any(|p| p.ends_with("/current.json"))
}
fn valid_files(files: &Files) -> Result<(), String> {
    let mut size = 0;
    if !paths_valid(files.iter().map(|(name, _)| name.as_str())) {
        return Err("存档文件清单无效".into());
    }
    for (_, text) in files {
        let n = text.encode_utf16().count();
        size += n;
        if n == 0 || n > FILE_LIMIT || size > TOTAL_LIMIT {
            return Err("存档超出手表传输上限".into());
        }
    }
    Ok(())
}
fn encode(files: Files, game_version: String, captured_at: i64) -> Result<Vec<u8>, String> {
    valid_files(&files)?;
    let save = Portable {
        format: SAVE.into(),
        version: 1,
        package: PACKAGE.into(),
        game_version,
        captured_at,
        files,
    };
    let bytes = serde_json::to_vec(&Envelope {
        sha256: hash(&save)?,
        save,
    })
    .map_err(|e| e.to_string())?;
    if bytes.len() > store::MAX_DOCUMENT_BYTES {
        return Err("完整存档超过 16 MiB".into());
    }
    Ok(bytes)
}
fn cmd(op: &'static str) -> Command {
    (op, 0, String::new(), None)
}
fn acknowledge(body: &str) -> Result<(), String> {
    if serde_json::from_str::<Value>(body).map_err(|e| e.to_string())?["ok"] != true {
        return Err("手表没有确认此次请求".into());
    }
    Ok(())
}

pub enum Transfer {
    List,
    Download {
        paths: Vec<String>,
        files: Files,
        bytes: usize,
    },
    Upload {
        files: Files,
        index: usize,
        cursor: usize,
        piece: usize,
    },
    Review,
    Apply,
    Dismiss,
}
pub enum Step {
    Next(Command),
    Confirm(Review),
    Export(Vec<u8>),
    Applied,
    Cancelled,
}
impl Transfer {
    pub fn download() -> (Self, Command) {
        (Self::List, cmd("save-list"))
    }
    fn upload(kind: &'static str, files: Files) -> (Self, Command) {
        let begin = ("prepare", files.len(), kind.into(), None);
        (
            Self::Upload {
                files,
                index: 0,
                cursor: 0,
                piece: 0,
            },
            begin,
        )
    }
    pub fn undo() -> (Self, Command) {
        Self::upload("undo", vec![])
    }
    pub fn sale(state: &AppState) -> Result<(Self, Command), String> {
        let selected: Vec<_> = state.link.sale.iter().collect();
        if selected.is_empty() {
            return Err("请先选择物资".into());
        }
        for (id, n) in &selected {
            if !state
                .data
                .snapshot
                .inventory
                .iter()
                .any(|i| i.id == **id && !i.locked && **n > 0 && **n <= i.quantity)
            {
                return Err("出售数量无效或物资已锁定".into());
            }
        }
        Ok(Self::upload(
            "sale",
            vec![("sale".into(), json!(selected).to_string())],
        ))
    }
    pub fn assets(record: &BackupRecord) -> Result<(Self, Command), String> {
        store::validate_backup(record)?;
        if record.source != "vela" {
            return Err("演示备份不能写入手表".into());
        }
        let s = &record.snapshot;
        let level = |id: &str| {
            s.facilities
                .iter()
                .find(|f| f.id == id)
                .map(|f| f.level)
                .ok_or("缺少设施信息")
        };
        let mut items = vec![];
        for i in &s.inventory {
            let id = i.catalog_id.as_deref().ok_or("缺少物资编号")?;
            items.push(json!([id, i.quantity, i.durability, i.locked]));
        }
        let data = json!({"items":items,"funds":s.player.funds,"used":s.player.warehouse_used,"warehouse":level("warehouse")?,"training":level("training-center")?});
        Ok(Self::upload(
            "assets",
            vec![("assets".into(), data.to_string())],
        ))
    }
    pub fn import(bytes: &[u8]) -> Result<(Self, Command), String> {
        if bytes.len() > store::MAX_DOCUMENT_BYTES {
            return Err("导入文件超过 16 MiB".into());
        }
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        if let Ok(envelope) = serde_json::from_slice::<Envelope>(bytes) {
            let s = envelope.save;
            if s.format != SAVE
                || s.version != 1
                || s.package != PACKAGE
                || s.captured_at <= 0
                || hash(&s)? != envelope.sha256
            {
                return Err("存档格式、包名或 SHA-256 校验失败".into());
            }
            valid_files(&s.files)?;
            return Ok(Self::upload("save", s.files));
        }
        Self::assets(&export::verify_export(bytes)?)
    }
    pub fn decision(token: Option<String>) -> (Self, Command) {
        match token {
            Some(t) => (Self::Apply, ("apply", 0, t, None)),
            None => (Self::Dismiss, cmd("dismiss")),
        }
    }
    pub fn notice(&self) -> String {
        match self {
            Self::List => "正在整理手表存档…".into(),
            Self::Download { paths, files, .. } => {
                format!("读取完整存档 · {}/{}", files.len(), paths.len())
            }
            Self::Upload { files, index, .. } => {
                format!("发送至手表暂存 · {}/{}", index, files.len())
            }
            Self::Review => "正在等待游戏核对数据…".into(),
            Self::Apply => "请在手表同步器页面确认或取消，60 秒内有效。".into(),
            Self::Dismiss => "正在取消…".into(),
        }
    }
    pub fn advance(&mut self, body: &str, version: &str, now: i64) -> Result<Step, String> {
        let invalid = |e: serde_json::Error| format!("设备数据无效 {e}");
        match self {
            Self::List => {
                let paths: Vec<String> = serde_json::from_str(body).map_err(invalid)?;
                if !paths_valid(paths.iter().map(String::as_str)) {
                    return Err("游戏返回的文件清单无效".into());
                }
                *self = Self::Download {
                    paths,
                    files: vec![],
                    bytes: 0,
                };
                Ok(Step::Next(cmd("save-read")))
            }
            Self::Download {
                paths,
                files,
                bytes,
            } => {
                #[derive(Deserialize)]
                struct File {
                    text: String,
                }
                let file: File = serde_json::from_str(body).map_err(invalid)?;
                *bytes += file.text.len();
                if *bytes > store::MAX_DOCUMENT_BYTES {
                    return Err("存档超过 16 MiB".into());
                }
                files.push((paths[files.len()].clone(), file.text));
                if files.len() == paths.len() {
                    return Ok(Step::Export(encode(
                        std::mem::take(files),
                        version.into(),
                        now,
                    )?));
                }
                Ok(Step::Next(("save-read", files.len(), String::new(), None)))
            }
            Self::Upload {
                files,
                index,
                cursor,
                piece,
            } => {
                acknowledge(body)?;
                if *index == files.len() {
                    *self = Self::Review;
                    return Ok(Step::Next(cmd("review")));
                }
                let (path, text) = &files[*index];
                // Bound actual escaped UTF-8 length without splitting a Unicode scalar.
                let mut length = 0;
                let mut end = *cursor;
                for c in text[*cursor..].chars() {
                    length += match c {
                        '"' | '\\' => 2,
                        '\0'..='\u{1f}' => 6,
                        _ => c.len_utf8(),
                    };
                    if length > 580 {
                        break;
                    }
                    end += c.len_utf8();
                }
                let data = &text[*cursor..end];
                let last = end == text.len();
                let msg = json!({"piece":*piece,"hash":digest(data),"data":data,"last":last,"sum":if last {digest(text)} else {0}});
                let command = ("upload", *index, path.clone(), Some(msg));
                if last {
                    *index += 1;
                    *cursor = 0;
                    *piece = 0
                } else {
                    *cursor = end;
                    *piece += 1
                }
                Ok(Step::Next(command))
            }
            Self::Review => {
                let review: Review = serde_json::from_str(body).map_err(invalid)?;
                if review.token.len() != 8
                    || !review.token.bytes().all(|c| c.is_ascii_hexdigit())
                    || review.detail.len() > 4096
                {
                    return Err("操作预览无效".into());
                }
                Ok(Step::Confirm(review))
            }
            Self::Apply => {
                if serde_json::from_str::<Value>(body).map_err(invalid)?["cancelled"] == true {
                    return Ok(Step::Cancelled);
                }
                acknowledge(body)?;
                Ok(Step::Applied)
            }
            Self::Dismiss => {
                acknowledge(body)?;
                Ok(Step::Cancelled)
            }
        }
    }
}
