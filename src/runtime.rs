//! Native AstroBox API Level 4 adapter. Only explicit user actions start device sessions.
use crate::{
    contracts::*,
    export, state, store,
    sync::{self, Link, PACKAGE, Received},
    transfer::{Command, Step, Transfer},
    ui,
    view::Node,
};
use std::{
    cell::RefCell,
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

wit_bindgen::generate!({ path: "wit", world: "psys-world-v4", generate_all });
use astrobox::psys_host_v4::{
    device, dialog, interconnect, os, register, thirdpartyapp, timer, ui as host_ui,
};
use exports::astrobox::psys_plugin_v4::{event, lifecycle};

struct Runtime {
    state: AppState,
    link: Option<Link>,
    transfer: Option<Transfer>,
    portable: Option<Vec<u8>>,
    applied: bool,
    generation: u64,
    refresh_id: u64,
    setup_deadline: Option<i64>,
    legacy: Vec<BackupRecord>,
    backed_up: std::collections::HashSet<String>,
    element_id: Option<String>,
    size: (u32, u32),
    resize_timer: Option<u64>,
}
impl Runtime {
    fn new() -> Self {
        let mut state = AppState::new(sync::empty());
        let root = Path::new(".");
        state.link.devices = sync::offline_devices(root);
        let legacy = match store::load(root) {
            Ok(old) if old.schema_version == STORE_VERSION => old.backups,
            Err(error) => {
                state.notice = format!("旧版备份读取失败，文件已保留。{error}");
                vec![]
            }
            _ => vec![],
        };
        state.link.legacy = legacy.iter().map(|b| b.id.clone()).collect();
        if state.link.devices.len() == 1 {
            let key = state.link.devices[0].key.clone();
            if let Err(e) = sync::select(&mut state, root, &key, false) {
                state.notice = e
            }
        }
        Self {
            state,
            legacy,
            link: None,
            transfer: None,
            portable: None,
            applied: false,
            generation: 0,
            refresh_id: 0,
            setup_deadline: None,
            backed_up: Default::default(),
            element_id: None,
            size: (0, 0),
            resize_timer: None,
        }
    }
}
thread_local! { static RUNTIME: RefCell<Runtime> = RefCell::new(Runtime::new()); }
struct Synchronizer;

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|v| i64::try_from(v.as_millis()).unwrap_or(i64::MAX))
        .unwrap_or(0)
}
fn px(value: &str) -> Option<u32> {
    value.trim().trim_end_matches("px").parse().ok()
}
fn sides(value: &str) -> Option<[u32; 4]> {
    let parts: Vec<_> = value
        .split_whitespace()
        .map(px)
        .collect::<Option<Vec<_>>>()?;
    match parts.as_slice() {
        [a] => Some([*a; 4]),
        [a, b] => Some([*a, *b, *a, *b]),
        [a, b, c] => Some([*a, *b, *c, *b]),
        [a, b, c, d] => Some([*a, *b, *c, *d]),
        _ => None,
    }
}

/// Map the reviewed serializable view to the public Host builder API only.
fn host_node(node: Node) -> host_ui::Element {
    use host_ui::{Element, ElementType as T, Event as E, FlexDirection as F};
    let is_grid = node.styles.get("display").is_some_and(|v| v == "grid");
    let kind = match node.tag.as_str() {
        "button" => T::Button,
        "input" => T::Input,
        "select" => T::Select,
        "option" => T::Option,
        "p" => T::P,
        "span" => T::Span,
        "svg" => T::Svg,
        "scroll-area" => T::ScrollArea,
        "progress" => T::Progress,
        "checkbox" => T::Checkbox,
        "switch" => T::Switch,
        _ if is_grid => T::Grid,
        _ => T::Div,
    };
    let mut element = Element::new(kind, node.text.as_deref());
    // Grid/scroll primitives retain their native display/overflow behavior.
    // Other nodes use the game's explicit colors, spacing and shape.
    if !is_grid && node.tag != "scroll-area" {
        element = element.without_default_styles();
    }
    if is_grid { /* GRID supplies its native grid display role. */ }
    for (key, value) in &node.styles {
        match key.as_str() {
            "background" => element = element.bg(value),
            "color" => element = element.text_color(value),
            "font-size" => {
                if let Some(v) = px(value) {
                    element = element.size(v);
                }
            }
            "display" if value == "flex" => element = element.flex(),
            "flex-direction" => {
                element = element.flex_direction(match value.as_str() {
                    "row" => F::Row,
                    "row-reverse" => F::RowReverse,
                    "column-reverse" => F::ColumnReverse,
                    _ => F::Column,
                })
            }
            "align-items" => {
                element = match value.as_str() {
                    "center" => element.align_center(),
                    "flex-end" => element.align_end(),
                    _ => element.align_start(),
                }
            }
            "justify-content" => {
                element = match value.as_str() {
                    "center" => element.justify_center(),
                    "flex-end" => element.justify_end(),
                    _ => element.justify_start(),
                }
            }
            "width" => {
                if value == "100%" {
                    element = element.width_full();
                } else if value == "50%" {
                    element = element.width_half();
                } else if let Some(v) = px(value) {
                    element = element.width(v);
                }
            }
            "height" => {
                if value == "100%" {
                    element = element.height_full();
                } else if value == "50%" {
                    element = element.height_half();
                } else if let Some(v) = px(value) {
                    element = element.height(v);
                }
            }
            "min-width" => {
                if let Some(v) = px(value) {
                    element = element.min_width(v);
                }
            }
            "max-width" => {
                if let Some(v) = px(value) {
                    element = element.max_width(v);
                }
            }
            "min-height" => {
                if let Some(v) = px(value) {
                    element = element.min_height(v);
                }
            }
            "max-height" => {
                if let Some(v) = px(value) {
                    element = element.max_height(v);
                }
            }
            "padding" => {
                if let Some([t, r, b, l]) = sides(value) {
                    element = element
                        .padding_top(t)
                        .padding_right(r)
                        .padding_bottom(b)
                        .padding_left(l);
                }
            }
            "margin" => {
                if let Some([t, r, b, l]) = sides(value) {
                    element = element
                        .margin_top(t)
                        .margin_right(r)
                        .margin_bottom(b)
                        .margin_left(l);
                }
            }
            "padding-top" => {
                if let Some(v) = px(value) {
                    element = element.padding_top(v);
                }
            }
            "padding-right" => {
                if let Some(v) = px(value) {
                    element = element.padding_right(v);
                }
            }
            "padding-bottom" => {
                if let Some(v) = px(value) {
                    element = element.padding_bottom(v);
                }
            }
            "padding-left" => {
                if let Some(v) = px(value) {
                    element = element.padding_left(v);
                }
            }
            "margin-top" => {
                if let Some(v) = px(value) {
                    element = element.margin_top(v);
                }
            }
            "margin-right" => {
                if let Some(v) = px(value) {
                    element = element.margin_right(v);
                }
            }
            "margin-bottom" => {
                if let Some(v) = px(value) {
                    element = element.margin_bottom(v);
                }
            }
            "margin-left" => {
                if let Some(v) = px(value) {
                    element = element.margin_left(v);
                }
            }
            "border-radius" => {
                if let Some(v) = px(value) {
                    element = element.radius(v);
                }
            }
            "border" => {
                let fields: Vec<_> = value.split_whitespace().collect();
                if fields.len() == 3 {
                    if let Some(v) = px(fields[0]) {
                        element = element.border(v, fields[2]);
                    }
                }
            }
            "gap" => {
                if let Some(v) = px(value) {
                    element = element.gap(v);
                }
            }
            "grid-template-columns" => element = element.grid_template_columns(value),
            "flex-grow" => {
                if let Ok(v) = value.parse() {
                    element = element.flex_grow(v);
                }
            }
            "flex-shrink" => {
                if let Ok(v) = value.parse() {
                    element = element.flex_shrink(v);
                }
            }
            "position" => {
                element = if value == "absolute" {
                    element.absolute()
                } else {
                    element.relative()
                }
            }
            "top" => {
                if let Some(v) = px(value) {
                    element = element.top(v);
                }
            }
            "right" => {
                if let Some(v) = px(value) {
                    element = element.right(v);
                }
            }
            "bottom" => {
                if let Some(v) = px(value) {
                    element = element.bottom(v);
                }
            }
            "left" => {
                if let Some(v) = px(value) {
                    element = element.left(v);
                }
            }
            "z-index" => {
                if let Ok(v) = value.parse() {
                    element = element.z_index(v);
                }
            }
            "opacity" => {
                if let Ok(v) = value.parse() {
                    element = element.opacity(v);
                }
            }
            _ => {}
        }
    }
    for (key, value) in &node.props {
        element = element.prop(key, value);
        if key == "disabled" && value == "true" {
            element = element.disabled();
        }
    }
    if let Some(id) = &node.event_id {
        let event = match node.tag.as_str() {
            "input" | "textarea" => E::Input,
            "select" | "checkbox" | "switch" => E::Change,
            _ => E::Click,
        };
        element = element.on(event, id);
    }
    for child in node.children {
        element = element.child(host_node(child));
    }
    element
}
fn render_current() {
    let output = RUNTIME.with(|runtime| {
        let runtime = runtime.borrow();
        runtime.element_id.clone().map(|id| {
            (
                id,
                ui::render(&runtime.state, runtime.size.0, runtime.size.1),
            )
        })
    });
    if let Some((id, node)) = output {
        host_ui::render(&id, host_node(crate::view::lower_native_layout(node)));
    }
}
async fn read_dimensions() -> (u32, u32) {
    let size = host_ui::get_render_size().await;
    (size.width, size.height)
}
async fn export_record(id: &str) -> Result<String, String> {
    let record = RUNTIME
        .with(|cell| {
            let rt = cell.borrow();
            if let Some(key) = id.strip_prefix("legacy:") {
                rt.legacy.iter().find(|b| b.id == key).cloned()
            } else {
                rt.state.data.backups.iter().find(|b| b.id == id).cloned()
            }
        })
        .ok_or_else(|| "所选备份已变化，请重新选择。".to_string())?;
    let stamp = now();
    let bytes = export::export_backup(&record, stamp)?;
    export::verify_export(&bytes)?;
    let time = chrono::DateTime::from_timestamp_millis(stamp)
        .map(|v| v.format("%Y%m%d-%H%M%S").to_string())
        .unwrap_or_else(|| stamp.to_string());
    let short_id: String = record
        .id
        .chars()
        .filter(|v| v.is_ascii_alphanumeric())
        .rev()
        .take(8)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let file_name = format!("deltaforce-sync-{}-{time}-{short_id}.json", record.source);
    save_bytes(file_name, bytes).await
}
async fn save_bytes(file_name: String, bytes: Vec<u8>) -> Result<String, String> {
    let session = dialog::save_file_start(dialog::FilterConfig {
        multiple: false,
        extensions: vec!["json".into()],
        default_directory: String::new(),
        default_file_name: file_name,
    })
    .await
    .map_err(|e| format!("保存选择已结束：{e}"))?;
    for chunk in bytes.chunks(64 * 1024) {
        if let Err(error) = dialog::save_file_write_chunk(session.session_id, chunk.to_vec()).await
        {
            dialog::save_file_abort(session.session_id).await;
            return Err(format!("保存文件时遇到问题：{error}"));
        }
    }
    if let Err(error) = dialog::save_file_finish(session.session_id).await {
        dialog::save_file_abort(session.session_id).await;
        return Err(format!("完成文件保存时遇到问题：{error}"));
    }
    Ok(format!(
        "备份已导出：{} · {} 字节 · SHA-256 校验完成。",
        session.name,
        bytes.len()
    ))
}

fn update<T>(work: impl FnOnce(&mut Runtime) -> T) -> T {
    RUNTIME.with(|r| work(&mut r.borrow_mut()))
}
fn disconnect(rt: &mut Runtime, notice: String) -> Option<(String, String)> {
    rt.generation += 1;
    rt.setup_deadline = None;
    rt.state.connected = false;
    rt.state.link.sale.clear();
    rt.state.link.review = None;
    rt.state.link.extended = false;
    rt.state.link.can_undo = false;
    rt.transfer = None;
    rt.applied = false;
    rt.state.link.transferring = false;
    rt.state.notice = notice;
    rt.link.take().map(|l| (l.address.clone(), l.bye()))
}
fn fail(generation: u64, notice: String) {
    update(|rt| {
        if rt.generation == generation {
            let message = if rt.applied {
                format!("手表已保存，刷新失败，请重新连接。{notice}")
            } else if matches!(rt.transfer, Some(Transfer::Apply)) {
                format!("{notice} 请重新连接核对存档与余额，勿重复提交。")
            } else {
                notice
            };
            disconnect(rt, message);
        }
    });
    render_current()
}
async fn refresh() {
    let serial = update(|rt| {
        rt.refresh_id += 1;
        rt.refresh_id
    });
    let list = device::get_connected_device_list().await;
    update(|rt| {
        if rt.refresh_id != serial {
            return;
        }
        let mut devices = std::mem::take(&mut rt.state.link.devices);
        for d in &mut devices {
            d.address = None
        }
        for info in list {
            let key = sync::device_key(&info.addr);
            if info.addr.trim().is_empty() {
                continue;
            }
            let name = if info.name.trim().is_empty() {
                "Vela 设备".into()
            } else {
                info.name
            };
            let next = Device {
                key: key.clone(),
                name,
                address: Some(info.addr),
            };
            if let Some(d) = devices.iter_mut().find(|d| d.key == key) {
                *d = next
            } else {
                devices.push(next)
            }
        }
        devices.retain(|d| {
            d.address.is_some()
                || d.key == rt.state.link.selected
                || sync::folder(Path::new("."), &d.key).is_ok_and(|dir| dir.is_dir())
        });
        let online: Vec<_> = devices
            .iter()
            .filter(|d| d.address.is_some())
            .map(|d| d.key.clone())
            .collect();
        if !online.contains(&rt.state.link.selected)
            && (rt.state.connected || rt.state.link.transferring)
        {
            disconnect(rt, "设备已离线，保留最近快照。".into());
        }
        rt.state.link.devices = devices;
        if online.len() == 1
            && !online.contains(&rt.state.link.selected)
            && !rt.state.busy
            && rt.state.confirmation.is_none()
        {
            let key = &online[0];
            if let Err(error) = sync::select(
                &mut rt.state,
                Path::new("."),
                key,
                rt.backed_up.contains(key),
            ) {
                rt.state.notice = error
            }
        }
        if online.is_empty() && rt.state.notice.is_empty() {
            rt.state.notice = "未检测到已连接设备，请检查 AstroBox 的连接和设备权限。".into()
        }
    });
    render_current();
}
async fn send(generation: u64) {
    let packet = update(|rt| {
        if rt.generation == generation {
            rt.link.as_ref().map(|l| (l.address.clone(), l.request()))
        } else {
            None
        }
    });
    if let Some((addr, body)) = packet {
        let pending = body.clone();
        if let Err(e) = interconnect::send_qaic_message(addr, PACKAGE.into(), body).await {
            // Launch can complete before the watch has registered its page callback.
            update(|rt| {
                if rt.generation == generation
                    && rt.link.as_ref().is_some_and(|l| l.request() == pending)
                {
                    rt.state.notice =
                        format!("发送失败，正在重试。请检查通信权限并打开「系统 → 同步器」。{e}");
                }
            });
            render_current();
        }
    }
}

async fn connect() {
    let picked = update(|rt| {
        let d = rt
            .state
            .link
            .devices
            .iter()
            .find(|d| d.key == rt.state.link.selected)?
            .clone();
        let addr = d.address?;
        disconnect(rt, "正在检查游戏…".into());
        rt.state.link.transferring = true;
        rt.setup_deadline = Some(now() + 30_000);
        rt.state.viewed_backup_id = None;
        Some((addr, d.name, rt.generation))
    });
    let Some((addr, name, generation)) = picked else {
        return;
    };
    render_current();
    let active = || update(|rt| rt.generation == generation);
    let apps = thirdpartyapp::get_thirdparty_app_list(addr.clone()).await;
    if !active() {
        return;
    }
    let mut launch = false;
    let mut app = None;
    if let Ok(list) = apps {
        let Some(info) = list.into_iter().find(|v| v.package_name == PACKAGE) else {
            return fail(
                generation,
                "设备未安装三角洲行动，请安装游戏后重试。".into(),
            );
        };
        if info.version_code != 0 && info.version_code < sync::MIN_BUILD {
            return fail(
                generation,
                "请将手表游戏升级至 2.0.0-pre.1 或更新版本。".into(),
            );
        }
        app = Some(info);
    }
    if let Err(e) = register::register_interconnect_recv(addr.clone(), PACKAGE.into()).await {
        return fail(generation, format!("无法订阅游戏消息，请允许接收权限。{e}"));
    }
    if !active() {
        return;
    }
    if let Some(info) = app {
        launch = thirdpartyapp::launch_qa(addr.clone(), info, sync::ROUTE.into())
            .await
            .is_ok()
    }
    if !active() {
        return;
    }
    update(|rt| {
        let session = format!("{:x}-{:x}", now(), generation);
        let l = Link::start(addr, name, session, now());
        rt.state.notice = if launch {
            l.progress()
        } else {
            "请在手表上打开「系统 → 同步器」，正在等待握手…".into()
        };
        rt.setup_deadline = None;
        rt.link = Some(l)
    });
    render_current();
    send(generation).await
}

// Host callbacks may reenter while an async import is pending. Never hold a
// RefCell borrow across await, and fence stale completions by generation.
fn consume(rt: &mut Runtime, payload: &str) -> Result<(bool, bool), String> {
    let Some(link) = &mut rt.link else {
        return Ok((false, false));
    };
    let stamp = now();
    match link.receive(payload, stamp)? {
        Received::Ignore | Received::Pong => Ok((false, false)),
        Received::Send => {
            let notice = rt
                .transfer
                .as_ref()
                .map(Transfer::notice)
                .unwrap_or_else(|| link.progress());
            let repaint = link.op != "ping" && rt.state.notice != notice;
            if repaint {
                rt.state.notice = notice
            }
            rt.state.connected = link.ready;
            Ok((true, repaint))
        }
        Received::Complete(snapshot) => {
            let mut next = state::synced(&rt.state, snapshot, stamp)?;
            next.link.extended = link.extended;
            next.link.can_undo = link.can_undo;
            if rt.applied {
                next.notice = format!("手表已保存 · {}", next.notice);
                next.page = rt.state.page;
            }
            sync::save_device(Path::new("."), &next)?;
            rt.applied = false;
            if next.auto_backup_done {
                rt.backed_up.insert(next.link.selected.clone());
            }
            rt.state = next;
            Ok((false, true))
        }
        Received::Reply(body) => {
            let flow = rt.transfer.as_mut().ok_or("传输已取消")?;
            let step = flow.advance(&body, &rt.state.data.snapshot.source_game_version, stamp)?;
            if let Step::Next(command) = step {
                let notice = flow.notice();
                let paint = rt.state.notice != notice;
                rt.state.notice = notice;
                return Ok((link.command(command, stamp)?, paint));
            }
            rt.transfer = None;
            rt.state.link.transferring = false;
            match step {
                Step::Confirm(review) => {
                    rt.state.notice.clear();
                    rt.state.link.review_page = 0;
                    rt.state.link.review = Some(review);
                }
                Step::Export(bytes) => {
                    rt.state.notice = "完整存档已读取，请选择保存位置。".into();
                    rt.state.busy = true;
                    rt.portable = Some(bytes);
                }
                Step::Cancelled => rt.state.notice = "操作已取消，手表数据未修改。".into(),
                Step::Applied => {
                    rt.applied = true;
                    rt.state.connected = false;
                    rt.state.link.transferring = true;
                    rt.state.link.sale.clear();
                    rt.state.notice = "手表已保存，正在重新读取…".into();
                    // A fresh session pins the new revision. No second launch or
                    // replay of a write if the subsequent refresh is interrupted.
                    let session = format!("{:x}-{:x}-r", stamp, rt.generation);
                    *link = Link::start(
                        link.address.clone(),
                        rt.state
                            .data
                            .snapshot
                            .device
                            .clone()
                            .unwrap_or_else(|| "Vela 设备".into()),
                        session,
                        stamp,
                    );
                    return Ok((true, true));
                }
                Step::Next(_) => unreachable!(),
            }
            Ok((false, true))
        }
        Received::Lines(id, page, lines) => {
            let mut next = rt.state.clone();
            let m = next
                .data
                .snapshot
                .matches
                .iter_mut()
                .find(|m| m.id == id)
                .ok_or("对局已变化")?;
            m.logs.insert(page, lines);
            next.link.transferring = false;
            next.notice = "日志已缓存到本机。".into();
            sync::save_device(Path::new("."), &next)?;
            rt.state = next;
            Ok((false, true))
        }
    }
}
fn start_transfer(rt: &mut Runtime, (flow, command): (Transfer, Command)) -> Result<bool, String> {
    let link = rt.link.as_mut().ok_or("请连接游戏")?;
    let send_now = link.command(command, now())?;
    rt.state.link.review = None;
    rt.state.link.transferring = true;
    rt.state.notice = flow.notice();
    rt.transfer = Some(flow);
    Ok(send_now)
}
fn available(rt: &Runtime) -> bool {
    let s = &rt.state;
    s.connected
        && s.link.extended
        && !s.link.transferring
        && s.confirmation.is_none()
        && s.selected_item_id.is_none()
        && s.viewed_backup_id.is_none()
        && !s.busy
}
fn handle_action(rt: &mut Runtime, id: &str, payload: &str) -> Result<bool, String> {
    if !available(rt) {
        return Ok(false);
    }
    let task = if let Some(ref review) = rt.state.link.review {
        match id {
            "xfer:prev" => {
                rt.state.link.review_page = rt.state.link.review_page.saturating_sub(1);
                return Ok(false);
            }
            "xfer:next" => {
                rt.state.link.review_page =
                    (rt.state.link.review_page + 1).min(review.detail.len().saturating_sub(1) / 16);
                return Ok(false);
            }
            "xfer:cancel" => Transfer::decision(None),
            _ if id.strip_prefix("xfer:apply:") == Some(&review.token) => {
                Transfer::decision(Some(review.token.clone()))
            }
            _ => return Ok(false),
        }
    } else if id.starts_with("sale:") {
        state::sale_selection(&mut rt.state, id, payload)?;
        return Ok(false);
    } else if id == "xfer:sale"
        && rt.state.page == Page::Services
        && rt.state.services_tab == "inventory"
    {
        Transfer::sale(&rt.state)?
    } else if rt.state.page == Page::Settings {
        match id {
            "xfer:download" => Transfer::download(),
            "xfer:undo" if rt.state.link.can_undo => Transfer::undo(),
            _ => {
                let key = id.strip_prefix("xfer:assets:").ok_or("无效的操作")?;
                let backup = rt
                    .state
                    .data
                    .backups
                    .iter()
                    .find(|b| b.id == key)
                    .ok_or("备份已变化")?;
                Transfer::assets(backup)?
            }
        }
    } else {
        return Ok(false);
    };
    start_transfer(rt, task)
}
async fn transfer_action(id: &str, payload: &str) {
    let generation = update(|rt| rt.generation);
    let result = if id == "xfer:import" {
        let allowed = update(|rt| {
            if !available(rt) || rt.state.link.review.is_some() || rt.state.page != Page::Settings {
                return false;
            }
            rt.state.busy = true;
            true
        });
        if !allowed {
            return;
        }
        render_current();
        let picked = dialog::pick_file(
            dialog::PickConfig {
                read: true,
                copy_to: None,
            },
            dialog::FilterConfig {
                multiple: false,
                extensions: vec!["json".into()],
                default_directory: String::new(),
                default_file_name: String::new(),
            },
        )
        .await;
        update(|rt| {
            rt.state.busy = false;
            if generation != rt.generation || !available(rt) {
                return Ok(false);
            }
            let file = picked.map_err(|e| format!("无法打开文件：{e}"))?;
            if file.name.is_empty() && file.data.is_empty() {
                rt.state.notice = "已取消选择文件".into();
                return Ok(false);
            }
            start_transfer(rt, Transfer::import(&file.data)?)
        })
    } else {
        update(|rt| handle_action(rt, id, payload))
    };
    let again = result.unwrap_or_else(|e| {
        update(|rt| rt.state.notice = e);
        false
    });
    render_current();
    if again {
        send(generation).await
    }
}
async fn controls(id: &str) {
    if update(|rt| {
        rt.state.busy || rt.state.confirmation.is_some() || rt.state.selected_item().is_some()
    }) {
        return;
    }
    if id == "sync:refresh" {
        return refresh().await;
    }
    if id == "sync:connect" {
        if !update(|rt| rt.state.link.transferring) {
            connect().await
        }
        return;
    }
    if let Some(page) = id.strip_prefix("log:").and_then(|v| v.parse::<u32>().ok()) {
        let work = update(|rt| {
            let Some(m) = rt.state.selected_match() else {
                return None;
            };
            if page >= m.log_count.unwrap_or(0).div_ceil(24) || rt.state.link.transferring {
                return None;
            }
            let cached = m.logs.contains_key(&page);
            let key = m.id.clone();
            rt.state.link.log_page = Some(page);
            if cached {
                rt.state.notice.clear();
                return None;
            }
            if rt.state.viewed_backup_id.is_some() || !rt.state.connected {
                rt.state.notice = "未缓存该页，请退出预览并连接手表。".into();
                return None;
            }
            let link = rt.link.as_mut()?;
            match link.log(key, page, now()) {
                Err(e) => {
                    rt.state.notice = e;
                    None
                }
                Ok(()) => {
                    rt.state.notice = "读取日志中…".into();
                    rt.state.link.transferring = true;
                    (link.op == "log").then_some(rt.generation)
                }
            }
        });
        render_current();
        if let Some(g) = work {
            send(g).await
        }
        return;
    }
    let bye = update(|rt| {
        if let Some(key) = id.strip_prefix("sync:select:") {
            if key == rt.state.link.selected {
                return None;
            }
            let old = disconnect(rt, "切换设备".into());
            if let Err(e) = sync::select(
                &mut rt.state,
                Path::new("."),
                key,
                rt.backed_up.contains(key),
            ) {
                rt.state.notice = e
            }
            return old;
        }
        if id == "sync:disconnect" {
            let notice = if matches!(rt.transfer, Some(Transfer::Apply)) || rt.applied {
                "同步已断开，请重新连接以核对手表最新存档和余额。"
            } else {
                "同步已断开，当前快照已保留。"
            };
            return disconnect(rt, notice.into());
        }
        None
    });
    render_current();
    if let Some((addr, body)) = bye {
        let _ = interconnect::send_qaic_message(addr, PACKAGE.into(), body).await;
    }
}

impl lifecycle::Guest for Synchronizer {
    async fn on_load() {
        let zone = os::timezone_offset_minutes().await;
        update(|rt| rt.state.timezone_offset_minutes = zone);
    }
}
impl event::Guest for Synchronizer {
    async fn on_event(event_type: event::EventType, payload: String) -> String {
        match event_type {
            event::EventType::InterconnectMessage => {
                let (g, result) = update(|rt| (rt.generation, consume(rt, &payload)));
                match result {
                    Ok((again, repaint)) => {
                        if repaint {
                            render_current()
                        }
                        if let Some(bytes) = update(|rt| rt.portable.take()) {
                            let saved =
                                save_bytes(format!("deltaforce-save-{}.json", now()), bytes).await;
                            update(|rt| {
                                rt.state.busy = false;
                                rt.state.notice =
                                    saved.unwrap_or_else(|e| format!("存档导出未完成：{e}"));
                            });
                            render_current();
                        }
                        if again {
                            send(g).await
                        }
                    }
                    Err(e) => fail(g, format!("{e}。本机完整快照已保留。")),
                }
            }
            event::EventType::DeviceAction => {
                if update(|rt| rt.element_id.is_some()) {
                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(&payload) {
                        if v["action"] == "disconnected" {
                            update(|rt| {
                                if v["addr"].as_str().map(sync::device_key).as_ref()
                                    == Some(&rt.state.link.selected)
                                {
                                    disconnect(rt, "设备已离线。".into());
                                }
                            });
                        }
                    }
                    refresh().await
                }
            }
            event::EventType::Timer => {
                if update(|rt| {
                    if rt.setup_deadline.is_some_and(|deadline| now() >= deadline) {
                        disconnect(rt, "检查游戏超时，请检查设备连接后重试。".into());
                        true
                    } else {
                        false
                    }
                }) {
                    render_current()
                }
                let (g, tick) =
                    update(|rt| (rt.generation, rt.link.as_mut().map(|l| l.tick(now()))));
                match tick {
                    Some(Ok(true)) => send(g).await,
                    Some(Err(e)) => fail(g, e),
                    _ => {}
                }
                if update(|rt| rt.element_id.is_some()) {
                    let size = read_dimensions().await;
                    if update(|rt| {
                        if rt.size != size {
                            rt.size = size;
                            true
                        } else {
                            false
                        }
                    }) {
                        render_current()
                    }
                }
            }
            _ => {}
        }
        String::new()
    }
    async fn on_ui_event(event_id: String, _event: host_ui::Event, payload: String) -> String {
        if event_id.starts_with("xfer:") || event_id.starts_with("sale:") {
            transfer_action(&event_id, &payload).await;
            return String::new();
        }
        if update(|rt| rt.state.link.review.is_some()) {
            return String::new();
        }
        if event_id.starts_with("sync:") || event_id.starts_with("log:") {
            controls(&event_id).await;
            return String::new();
        }
        let effect = update(|rt| {
            if rt.state.link.transferring || rt.state.busy {
                return Effect::default();
            }
            if let Some(key) = event_id.strip_prefix("legacy:") {
                if rt.legacy.iter().any(|b| b.id == key) {
                    rt.state.busy = true;
                    return Effect {
                        persist: false,
                        export_backup: Some(event_id.clone()),
                    };
                }
                return Effect::default();
            }
            state::dispatch_with_save(&mut rt.state, &event_id, &payload, now(), |candidate| {
                sync::save_device(Path::new("."), candidate)
            })
        });
        if let Some(id) = event_id.strip_prefix("match:") {
            let fetch = update(|rt| {
                rt.state.page == Page::MatchDetail
                    && rt.state.selected_match_id.as_deref() == Some(id)
                    && rt.state.connected
                    && rt.state.viewed_backup_id.is_none()
                    && rt.state.link.log_page == Some(0)
                    && rt
                        .state
                        .selected_match()
                        .is_some_and(|m| !m.logs.contains_key(&0))
            });
            if fetch {
                controls("log:0").await;
                return String::new();
            }
        }
        render_current();
        if let Some(id) = effect.export_backup {
            let result = export_record(&id).await;
            RUNTIME.with(|runtime| {
                let mut rt = runtime.borrow_mut();
                rt.state.busy = false;
                rt.state.notice = match result {
                    Ok(message) => message,
                    Err(error) => format!("导出提示：{error}；插件内备份已保留。"),
                };
            });
            render_current();
        }
        String::new()
    }
    async fn on_ui_render(element_id: String) {
        let size = read_dimensions().await;
        RUNTIME.with(|runtime| {
            let mut rt = runtime.borrow_mut();
            rt.element_id = Some(element_id);
            rt.size = size;
            if rt.resize_timer.is_none() {
                rt.resize_timer = Some(timer::set_interval(500, "deltaforce-ui-resize"));
            }
        });
        render_current();
        refresh().await;
    }
    async fn on_card_render(card_id: String) {
        host_ui::render_to_text_card(
            &card_id,
            "三角洲行动同步器 · 打开插件连接游戏、查看战绩和本地备份。",
        );
    }
}
export!(Synchronizer);
