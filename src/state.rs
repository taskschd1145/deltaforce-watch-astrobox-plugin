//! Pure UI state transitions. Persistence/export I/O is performed by the host adapter.
use crate::{contracts::*, store};
use chrono::{DateTime, FixedOffset};
use serde_json::Value;

fn sort_snapshot(snapshot: &mut Snapshot) {
    snapshot.matches.sort_by(|a, b| {
        b.settled_at
            .or(b.started_at)
            .cmp(&a.settled_at.or(a.started_at))
            .then_with(|| a.id.cmp(&b.id))
    });
}
fn normalize(data: &mut PersistedData) {
    sort_snapshot(&mut data.snapshot);
    for backup in &mut data.backups {
        sort_snapshot(&mut backup.snapshot);
    }
    data.backups.sort_by(|a, b| {
        b.created_at
            .cmp(&a.created_at)
            .then_with(|| b.id.cmp(&a.id))
    });
}
fn quality_rank(quality: &str) -> u8 {
    match quality {
        "红" => 6,
        "金" => 5,
        "紫" => 4,
        "蓝" => 3,
        "绿" => 2,
        "白" => 1,
        _ => 0,
    }
}

impl AppState {
    /// Each launch starts disconnected. Automatic backup waits for a successful sync.
    pub fn new(mut data: PersistedData) -> AppState {
        normalize(&mut data);
        let notice = match store::validate_data(&data) {
            Ok(()) => "".into(),
            Err(error) => format!("本地模型需要检查：{error}"),
        };
        AppState {
            link: LinkUi::default(),
            auto_backup_pending: data.settings.auto_backup_on_launch,
            auto_backup_done: false,
            retention_input: data.settings.retention_count.to_string(),
            data,
            page: Page::Matches,
            history_filter: "all".into(),
            selected_match_id: None,
            viewed_backup_id: None,
            services_tab: "inventory".into(),
            inventory_query: String::new(),
            inventory_quality: "all".into(),
            inventory_category: "all".into(),
            selected_item_id: None,
            connected: false,
            busy: false,
            notice,
            confirmation: None,
            timezone_offset_minutes: 480,
        }
    }
    /// Preview is purely ephemeral and never replaces the persisted active snapshot.
    pub fn display_snapshot(&self) -> &Snapshot {
        self.viewed_backup_id
            .as_ref()
            .and_then(|id| self.data.backups.iter().find(|backup| &backup.id == id))
            .map(|backup| &backup.snapshot)
            .unwrap_or(&self.data.snapshot)
    }
    pub fn filtered_matches(&self) -> Vec<&MatchRecord> {
        let mut records: Vec<_> = self
            .display_snapshot()
            .matches
            .iter()
            .filter(|record| self.history_filter == "all" || record.mode == self.history_filter)
            .collect();
        records.sort_by(|a, b| {
            b.settled_at
                .or(b.started_at)
                .cmp(&a.settled_at.or(a.started_at))
                .then_with(|| a.id.cmp(&b.id))
        });
        records
    }
    pub fn selected_match(&self) -> Option<&MatchRecord> {
        self.selected_match_id.as_ref().and_then(|id| {
            self.display_snapshot()
                .matches
                .iter()
                .find(|record| &record.id == id)
        })
    }
    pub fn filtered_inventory(&self) -> Vec<&Item> {
        let query = self.inventory_query.trim().to_lowercase();
        let mut items: Vec<_> = self
            .display_snapshot()
            .inventory
            .iter()
            .filter(|item| {
                (self.inventory_quality == "all" || item.quality == self.inventory_quality)
                    && (self.inventory_category == "all"
                        || item.category == self.inventory_category)
                    && (query.is_empty()
                        || item.name.to_lowercase().contains(&query)
                        || item
                            .catalog_id
                            .as_deref()
                            .is_some_and(|v| v.to_lowercase().contains(&query))
                        || item.id.to_lowercase().contains(&query))
            })
            .collect();
        items.sort_by(|a, b| {
            quality_rank(&b.quality)
                .cmp(&quality_rank(&a.quality))
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.cmp(&b.id))
        });
        items
    }
    pub fn selected_item(&self) -> Option<&Item> {
        let id = self.selected_item_id.as_ref()?;
        let snapshot = self.display_snapshot();
        if self.page == Page::MatchDetail {
            if let Some(v) = self
                .selected_match()?
                .loot
                .iter()
                .find(|item| &item.id == id)
            {
                return Some(v);
            }
        }
        snapshot
            .inventory
            .iter()
            .chain(
                snapshot
                    .matches
                    .iter()
                    .flat_map(|record| record.loot.iter()),
            )
            .find(|item| &item.id == id)
    }
}

pub fn money(value: u64) -> String {
    let digits = value.to_string();
    let mut output = String::with_capacity(digits.len() + digits.len() / 3);
    for (index, ch) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index) % 3 == 0 {
            output.push(',');
        }
        output.push(ch);
    }
    output
}

pub fn format_time(ms: Option<i64>, offset: i32) -> String {
    let Some(ms) = ms else {
        return "时间未知".into();
    };
    let Some(seconds) = offset.checked_mul(60) else {
        return "时间无效".into();
    };
    if FixedOffset::east_opt(seconds).is_none() {
        return "时区无效".into();
    }
    let Some(time) = DateTime::from_timestamp_millis(ms) else {
        return "时间无效".into();
    };
    let Some(local) = time
        .naive_utc()
        .checked_add_signed(chrono::Duration::seconds(i64::from(seconds)))
    else {
        return "时间无效".into();
    };
    local.format("%Y-%m-%d %H:%M").to_string()
}

pub fn outcome_label(record: &MatchRecord) -> &'static str {
    match record.outcome.as_str() {
        "extracted" => "撤离成功",
        "killed" => "撤离失败",
        "timeout" => "撤离失败 · 超时",
        "victory" => "胜利",
        "defeat" => "失败",
        "draw" => "平局",
        "practice" => "训练",
        "aborted" => "已中止",
        _ => "未知结果",
    }
}

pub(crate) fn input_text(payload: &str, limit: usize) -> Result<String, String> {
    let trimmed = payload.trim();
    let value = match serde_json::from_str::<Value>(trimmed) {
        Ok(Value::String(value)) => value,
        Ok(Value::Object(object)) => object
            .get("value")
            .and_then(Value::as_str)
            .ok_or_else(|| "输入事件需要字符串 value 字段".to_string())?
            .to_string(),
        Ok(Value::Array(_)) => return Err("输入事件需要文本或含 value 的对象".into()),
        Ok(Value::Number(_)) | Ok(Value::Bool(_)) | Ok(Value::Null) => trimmed.into(),
        Err(_)
            if trimmed.starts_with('{') || trimmed.starts_with('[') || trimmed.starts_with('"') =>
        {
            return Err("输入事件 JSON 格式错误".into());
        }
        Err(_) => payload.into(),
    };
    if value.chars().count() > limit || value.chars().any(char::is_control) {
        return Err(format!("输入最多 {limit} 个有效字符"));
    }
    Ok(value)
}
fn persist() -> Effect {
    Effect {
        persist: true,
        export_backup: None,
    }
}
fn clear_selection(s: &mut AppState) {
    s.selected_match_id = None;
    s.selected_item_id = None;
}
fn cleanup_preview(s: &mut AppState) {
    if s.viewed_backup_id
        .as_ref()
        .is_some_and(|id| !s.data.backups.iter().any(|backup| &backup.id == id))
    {
        s.viewed_backup_id = None;
        clear_selection(s);
    }
}
fn create_backup(s: &mut AppState, now: i64) -> Result<String, String> {
    if !(0..=253_402_300_799_999).contains(&now)
        || now < s.data.snapshot.captured_at
        || s.data.backups.iter().any(|backup| now < backup.created_at)
    {
        return Err("当前时间无效或早于已有数据，请检查宿主时间".into());
    }
    let prefix = format!("backup-{now}-");
    let last = s
        .data
        .backups
        .iter()
        .filter_map(|backup| {
            backup
                .id
                .strip_prefix(&prefix)
                .and_then(|suffix| suffix.parse::<u32>().ok())
        })
        .max()
        .unwrap_or(0);
    let sequence = last
        .checked_add(1)
        .ok_or_else(|| "备份序号超出范围".to_string())?;
    let id = format!("{prefix}{sequence:010}");
    let record = BackupRecord {
        id: id.clone(),
        created_at: now,
        source: s.data.snapshot.source.clone(),
        device_name: s
            .data
            .snapshot
            .device
            .clone()
            .unwrap_or_else(|| "本地设备".into()),
        snapshot: s.data.snapshot.clone(),
    };
    store::validate_backup(&record)?;
    s.data.backups.push(record);
    normalize(&mut s.data);
    s.data
        .backups
        .truncate(s.data.settings.retention_count as usize);
    cleanup_preview(s);
    Ok(id)
}
fn existing_backup<'a>(s: &'a AppState, id: &str) -> Result<&'a BackupRecord, String> {
    s.data
        .backups
        .iter()
        .find(|backup| backup.id == id)
        .ok_or_else(|| "备份已不存在，请刷新列表".into())
}
fn set_retention(s: &mut AppState, count: u32) -> Result<Effect, String> {
    if !(1..=50).contains(&count) {
        return Err("备份保留数量必须为 1..50 的整数".into());
    }
    let before = s.data.backups.len();
    normalize(&mut s.data);
    s.data.settings.retention_count = count;
    s.data.backups.truncate(count as usize);
    s.retention_input = count.to_string();
    cleanup_preview(s);
    s.notice = format!(
        "保留策略已设为 {count} 份备份，清理 {} 份旧备份。",
        before - s.data.backups.len()
    );
    Ok(persist())
}

fn dispatch_inner(s: &mut AppState, id: &str, payload: &str, now: i64) -> Result<Effect, String> {
    if s.busy
        && (id.starts_with("backup:") || id.starts_with("settings:") || id.starts_with("confirm:"))
    {
        return Err("正在导出备份，请等待当前操作完成。".into());
    }
    if s.confirmation.is_some() && !["confirm:accept", "confirm:cancel"].contains(&id) {
        return Err("请先确认或取消当前操作。".into());
    }
    if id.starts_with("filter:")
        || id.starts_with("category:")
        || id.starts_with("quality:")
        || id.starts_with("nav:")
        || id.starts_with("services:")
        || id.starts_with("backup:view:")
        || id == "preview:exit"
        || id == "query:inventory"
    {
        s.link.list_page = 0;
    }
    match id {
        "list:prev" => s.link.list_page = s.link.list_page.saturating_sub(1),
        "list:next" => {
            let count = if s.page == Page::Matches {
                s.filtered_matches().len()
            } else {
                s.filtered_inventory().len()
            };
            s.link.list_page = s
                .link
                .list_page
                .saturating_add(1)
                .min(count.saturating_sub(1) / 24);
        }
        "nav:matches" | "back:matches" => {
            s.page = Page::Matches;
            clear_selection(s);
        }
        "nav:services" => {
            s.page = Page::Services;
            s.selected_item_id = None;
        }
        "nav:settings" => {
            s.page = Page::Settings;
            s.selected_item_id = None;
        }
        "preview:exit" => {
            s.viewed_backup_id = None;
            clear_selection(s);
            s.page = Page::Matches;
            s.notice = "已回到当前快照。".into();
        }
        "filter:all" | "filter:operations" | "filter:battlefield" => {
            s.history_filter = id.trim_start_matches("filter:").into();
            s.page = Page::Matches;
            s.selected_match_id = None;
        }
        "services:inventory" | "services:facilities" => {
            s.services_tab = id.trim_start_matches("services:").into();
            s.page = Page::Services;
            s.selected_item_id = None;
        }
        "query:inventory" => {
            s.inventory_query = input_text(payload, 120)?;
        }
        "quality:all" | "quality:白" | "quality:绿" | "quality:蓝" | "quality:紫"
        | "quality:金" | "quality:红" => {
            s.inventory_quality = id.trim_start_matches("quality:").into();
        }
        "category:all" | "category:装备" | "category:弹药" | "category:药品"
        | "category:贵重品" | "category:房卡" => {
            s.inventory_category = id.trim_start_matches("category:").into();
        }
        "item:close" => {
            s.selected_item_id = None;
        }
        "backup:create" => {
            if s.data.snapshot.captured_at == 0 || s.viewed_backup_id.is_some() {
                return Err("请退出预览，使用已同步的当前快照。".into());
            }
            let id = create_backup(s, now)?;
            s.notice = format!("已创建当前快照备份：{id}。");
            return Ok(persist());
        }
        "settings:auto-backup" => {
            s.data.settings.auto_backup_on_launch = !s.data.settings.auto_backup_on_launch;
            s.auto_backup_pending = s.data.settings.auto_backup_on_launch && !s.auto_backup_done;
            s.notice = if s.data.settings.auto_backup_on_launch {
                "已开启启动自动备份，等待首次成功同步；每次启动最多自动备份一次。"
            } else {
                "已关闭启动自动备份。"
            }
            .into();
            return Ok(persist());
        }
        "settings:retention-input" => {
            s.retention_input = input_text(payload, 32)?;
        }
        "settings:retention-apply" => {
            let value = s.retention_input.trim();
            if value.is_empty() || !value.bytes().all(|v| v.is_ascii_digit()) {
                return Err("备份保留数量必须为 1..50 的整数".into());
            }
            let count = value
                .parse::<u32>()
                .map_err(|_| "备份保留数量必须为 1..50 的整数".to_string())?;
            if !(1..=50).contains(&count) {
                return Err("备份保留数量必须为 1..50 的整数".into());
            }
            if (count as usize) < s.data.backups.len() {
                s.confirmation = Some(Confirmation::SetRetention(count));
                s.notice = format!(
                    "调整为 {count} 份将清理 {} 份最旧备份，请确认。",
                    s.data.backups.len() - count as usize
                );
            } else if s.data.settings.retention_count != count {
                return set_retention(s, count);
            } else {
                s.retention_input = count.to_string();
                s.notice = "当前保留策略已生效。".into();
            }
        }
        "confirm:cancel" => {
            s.confirmation = None;
            s.notice = "已取消操作，数据保持原样。".into();
        }
        "confirm:accept" => {
            let confirmation = s
                .confirmation
                .take()
                .ok_or_else(|| "当前没有待确认的操作".to_string())?;
            match confirmation {
                Confirmation::DeleteBackup(id) => {
                    existing_backup(s, &id)?;
                    s.data.backups.retain(|backup| backup.id != id);
                    cleanup_preview(s);
                    s.notice = format!("已删除备份：{id}。");
                }
                Confirmation::SetRetention(count) => return set_retention(s, count),
            }
            return Ok(persist());
        }
        _ => {
            if let Some(match_id) = id.strip_prefix("match:") {
                if !s
                    .display_snapshot()
                    .matches
                    .iter()
                    .any(|record| record.id == match_id)
                {
                    return Err("对局已不存在，请返回战绩列表".into());
                }
                s.link.log_page = s
                    .display_snapshot()
                    .matches
                    .iter()
                    .find(|m| m.id == match_id && m.log_count.unwrap_or(0) > 0)
                    .map(|_| 0);
                s.selected_match_id = Some(match_id.into());
                s.page = Page::MatchDetail;
                s.selected_item_id = None;
            } else if let Some(item_id) = id.strip_prefix("item:") {
                let snapshot = s.display_snapshot();
                if !snapshot
                    .inventory
                    .iter()
                    .chain(
                        snapshot
                            .matches
                            .iter()
                            .flat_map(|record| record.loot.iter()),
                    )
                    .any(|item| item.id == item_id)
                {
                    return Err("物资已不存在，请刷新列表".into());
                }
                s.selected_item_id = Some(item_id.into());
            } else if let Some(backup_id) = id.strip_prefix("backup:view:") {
                existing_backup(s, backup_id)?;
                s.viewed_backup_id = Some(backup_id.into());
                s.page = Page::Matches;
                clear_selection(s);
                s.notice = format!("正在预览备份 {backup_id}；当前快照保持原样。");
            } else if let Some(backup_id) = id.strip_prefix("backup:delete:") {
                existing_backup(s, backup_id)?;
                s.confirmation = Some(Confirmation::DeleteBackup(backup_id.into()));
                s.notice = "将删除这份备份，请确认。".into();
            } else if let Some(backup_id) = id.strip_prefix("backup:export:") {
                store::validate_backup(existing_backup(s, backup_id)?)?;
                s.busy = true;
                s.notice = "正在导出并校验备份…".into();
                return Ok(Effect {
                    persist: false,
                    export_backup: Some(backup_id.into()),
                });
            } else {
                return Err(format!("未识别事件：{id}"));
            }
        }
    }
    Ok(Effect::default())
}

/// Transactional, error-safe dispatcher. A failed event changes only the notice.
/// Commit the candidate only after validation and any requested disk write.
pub fn dispatch(s: &mut AppState, id: &str, payload: &str, now: i64) -> Effect {
    dispatch_with_save(s, id, payload, now, |_| Ok(()))
}

pub fn dispatch_with_save(
    s: &mut AppState,
    id: &str,
    payload: &str,
    now: i64,
    save: impl FnOnce(&AppState) -> Result<(), String>,
) -> Effect {
    if id.is_empty() || id.len() > 256 || id.chars().any(char::is_control) || payload.len() > 8_192
    {
        s.notice = "事件 ID 或载荷超过边界，请重试。".into();
        return Effect::default();
    }
    let mut candidate = s.clone();
    match dispatch_inner(&mut candidate, id, payload, now).and_then(|effect| {
        if effect.persist {
            store::validate_data(&candidate.data)?;
            save(&candidate)?;
        }
        Ok(effect)
    }) {
        Ok(effect) => {
            *s = candidate;
            effect
        }
        Err(error) => {
            s.notice = format!("操作提示：{error}");
            Effect::default()
        }
    }
}

/// Merge a completed device read only after every page has been validated.
pub fn synced(s: &AppState, mut snapshot: Snapshot, now: i64) -> Result<AppState, String> {
    store::validate_snapshot(&snapshot)?;
    if snapshot.source != "vela" || snapshot.captured_at == 0 {
        return Err("快照来源无效".into());
    }
    let old: std::collections::HashMap<_, _> =
        s.data.snapshot.matches.iter().map(|m| (&m.id, m)).collect();
    for record in &mut snapshot.matches {
        if let Some(prior) = old.get(&record.id) {
            if prior.settled_at == record.settled_at
                && prior.log_count == record.log_count
                && prior.started_at == record.started_at
            {
                record.logs = prior.logs.clone();
            }
        }
    }
    let mut next = s.clone();
    next.data.snapshot = snapshot;
    next.viewed_backup_id = None;
    next.confirmation = None;
    next.page = Page::Matches;
    next.link.list_page = 0;
    next.link.log_page = None;
    next.link.transferring = false;
    next.link.sale.clear();
    next.link.review = None;
    next.connected = true;
    clear_selection(&mut next);
    normalize(&mut next.data);
    next.notice = format!(
        "同步完成 · {} 场对局 · {} 条库存",
        next.data.snapshot.matches.len(),
        next.data.snapshot.inventory.len()
    );
    if next.auto_backup_pending && !next.auto_backup_done {
        create_backup(&mut next, now)?;
        next.auto_backup_pending = false;
        next.auto_backup_done = true;
        next.notice.push_str(" · 已自动备份");
    }
    Ok(next)
}

/// Selection is session-only and keyed by the exact row (including durability).
pub fn sale_selection(s: &mut AppState, id: &str, payload: &str) -> Result<(), String> {
    if !s.connected
        || !s.link.extended
        || s.viewed_backup_id.is_some()
        || s.page != Page::Services
        || s.services_tab != "inventory"
    {
        return Err("请连接支持出售的游戏并退出备份预览".into());
    }
    match id {
        "sale:clear" => s.link.sale.clear(),
        "sale:page" | "sale:filtered" => {
            let current = id == "sale:page";
            let rows: Vec<_> = s
                .filtered_inventory()
                .into_iter()
                .skip(if current { s.link.list_page * 24 } else { 0 })
                .take(if current { 24 } else { usize::MAX })
                .filter(|i| !i.locked && i.catalog_id.is_some())
                .map(|i| (i.id.clone(), i.quantity))
                .collect();
            for (key, n) in rows {
                s.link.sale.insert(key, n);
            }
        }
        _ => {
            let (op, key) = id
                .strip_prefix("sale:")
                .and_then(|v| v.split_once(':'))
                .ok_or("无效选择")?;
            let item = s
                .data
                .snapshot
                .inventory
                .iter()
                .find(|i| i.id == key && !i.locked && i.catalog_id.is_some())
                .ok_or("物资已锁定或不在仓库")?;
            let old = s.link.sale.get(key).copied().unwrap_or(0);
            let n = match op {
                "toggle" => {
                    if old > 0 {
                        0
                    } else {
                        1
                    }
                }
                "all" => item.quantity,
                "minus" => old.saturating_sub(1),
                "plus" => old.saturating_add(1).min(item.quantity),
                "count" => input_text(payload, 12)?
                    .trim()
                    .parse::<u32>()
                    .map_err(|_| "请输入有效的出售数量")?,
                _ => return Err("无效选择".into()),
            };
            if n > item.quantity {
                return Err(format!("最多可选 {} 件", item.quantity));
            }
            if n == 0 {
                s.link.sale.remove(key);
            } else {
                s.link.sale.insert(key.into(), n);
            }
        }
    }
    s.notice.clear();
    Ok(())
}
