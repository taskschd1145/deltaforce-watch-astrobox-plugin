//! The fixture is emitted by the watch project's scripts/sync-fixture.cjs.
use deltaforce_watch_astrobox_plugin::{
    contracts::*,
    demo, export, state, store,
    sync::{self, Link, Received},
};
use serde_json::{Value, json};
use std::{fs, path::PathBuf};

const NOW: i64 = 1794717631000;
const ADDR: &str = "AA:BB:CC:DD:EE:FF";
fn link() -> Link {
    Link::start(ADDR.into(), "Band".into(), "test-1234".into(), NOW)
}
fn trace() -> Vec<Value> {
    serde_json::from_str(include_str!("fixtures/vela-v1.json")).unwrap()
}
struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "vela-sync-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn replay_real_watch_frames_with_log_cache_backup_and_reconnect() {
    let tmp = Temp::new();
    let mut l = link();
    let mut s = AppState::new(sync::empty());
    s.link.selected = l.key.clone();
    let mut completed = None;
    for (index, frame) in trace().into_iter().enumerate() {
        let req = &frame["request"];
        if req["part"] == 0 && req["op"] == "log" {
            let id = req["id"].as_str().unwrap();
            let m = s.data.snapshot.matches.iter().find(|m| m.id == id).unwrap();
            assert!(m.log_count.unwrap() > 0);
            l.log(id.into(), req["offset"].as_u64().unwrap() as u32, NOW)
                .unwrap();
        } else if req["op"] == "ping" {
            assert!(l.tick(NOW + 10000).unwrap());
        }
        assert_eq!(serde_json::from_str::<Value>(&l.request()).unwrap(), *req);
        let raw = frame["response"].to_string();
        assert!(raw.len() <= 1024);
        let wrapped = json!({"addr":ADDR,"pkgName":sync::PACKAGE,"payloadText":raw}).to_string();
        match l
            .receive(if index % 2 == 0 { &wrapped } else { &raw }, NOW)
            .unwrap()
        {
            Received::Complete(snapshot) => {
                assert_eq!(req["op"], "end");
                assert_eq!(snapshot.matches.len(), 3);
                assert!(snapshot.matches.iter().all(|m| m.logs.is_empty()));
                assert_eq!(snapshot.inventory.len(), 11);
                assert_eq!(
                    snapshot
                        .inventory
                        .iter()
                        .filter(|i| i.locked && i.durability.is_some())
                        .count(),
                    2
                );
                assert!(snapshot.matches.iter().any(|m| m.id == "o.old"
                    && m.started_at.is_none()
                    && m.damage_taken.is_none()));
                assert_eq!(snapshot.player.lifetime_kd["normal"].deaths, 2);
                completed = Some(snapshot.clone());
                s = state::synced(&s, snapshot, NOW).unwrap();
                sync::save_device(&tmp.0, &s).unwrap();
            }
            Received::Lines(id, page, lines) => {
                let record = s
                    .data
                    .snapshot
                    .matches
                    .iter_mut()
                    .find(|m| m.id == id)
                    .unwrap();
                assert!(record.logs.insert(page, lines).is_none());
                sync::save_device(&tmp.0, &s).unwrap();
            }
            Received::Send => {
                if completed.is_none() {
                    assert_eq!(s.data, sync::empty());
                }
            }
            Received::Pong => assert_eq!(req["op"], "ping"),
            Received::Reply(_) => panic!("unexpected transfer"),
            Received::Ignore => panic!("ignored frame {index}"),
        }
        assert!(matches!(l.receive(&raw, NOW), Ok(Received::Ignore)));
    }
    assert_eq!(
        s.data
            .snapshot
            .matches
            .iter()
            .map(|m| m.logs.len())
            .sum::<usize>(),
        3
    );
    let loaded = sync::load_device(&tmp.0, &l.key).unwrap();
    assert_eq!(loaded, s.data);
    let mut live = completed.unwrap();
    let mut next = state::synced(&AppState::new(loaded), live.clone(), NOW).unwrap();
    assert_eq!(next.data.snapshot, s.data.snapshot);
    assert!(state::dispatch(&mut next, "backup:create", "", NOW).persist);
    let record = &next.data.backups[0];
    let bytes = export::export_backup(record, NOW).unwrap();
    assert_eq!(&export::verify_export(&bytes).unwrap(), record);
    let id = record.id.clone();
    assert!(!state::dispatch(&mut next, &format!("backup:restore:{id}"), "", NOW).persist);
    assert!(next.confirmation.is_none());
    for row in &mut live.matches {
        row.log_count = Some(0);
    }
    let cleared = state::synced(&next, live, NOW).unwrap();
    assert!(
        cleared
            .data
            .snapshot
            .matches
            .iter()
            .all(|m| m.logs.is_empty())
    );
    assert!(
        cleared.data.backups[0]
            .snapshot
            .matches
            .iter()
            .any(|m| !m.logs.is_empty())
    );
}

#[test]
fn retries_corruption_wrong_devices_stale_sessions_and_partial_snapshots() {
    let mut l = link();
    let first = trace()[0]["response"].clone();
    let initial = l.request();
    for bad in [
        json!({"addr":"different", "payload":first}),
        json!({"pkgName":"other", "payload":first}),
    ] {
        assert!(matches!(
            l.receive(&bad.to_string(), NOW),
            Ok(Received::Ignore)
        ));
    }
    for (key, value) in [
        ("hash", json!(0)),
        ("part", json!(1)),
        ("n", json!(2)),
        ("s", json!("test-0000")),
    ] {
        let mut bad = first.clone();
        bad[key] = value;
        assert!(matches!(
            l.receive(&bad.to_string(), NOW),
            Ok(Received::Ignore)
        ));
    }
    assert!(!l.tick(NOW + 1).unwrap());
    for _ in 0..3 {
        assert!(l.tick(l.deadline).unwrap());
        assert_eq!(l.request(), initial);
    }
    assert!(l.tick(l.deadline).is_err());
    let mut l = link();
    assert!(matches!(
        l.receive(&first.to_string(), NOW),
        Ok(Received::Send)
    ));
    let mut bad = trace()[1]["response"].clone();
    bad["data"] = json!("[]");
    bad["hash"] = json!(sync::digest("[]"));
    bad["more"] = json!(false);
    assert!(l.receive(&bad.to_string(), NOW).is_err());
    assert!(l.receive(&json!({"n":0,"error":"已断开","v":1,"s":"test-1234","part":0,"data":"","hash":0,"more":false}).to_string(),NOW).is_err());
}

#[test]
fn device_stores_are_isolated_from_each_other_and_from_old_demo_backups() {
    let tmp = Temp::new();
    let old = demo::initial_data();
    store::save(&tmp.0, &old).unwrap();
    let mut s = AppState::new(sync::empty());
    assert_eq!(
        sync::device_key(ADDR),
        sync::device_key("aa-bb-cc-dd-ee-ff")
    );
    assert!(sync::load_device(&tmp.0, "../").is_err());
    for (i, address) in [ADDR, "other"].iter().enumerate() {
        s.link.selected = sync::device_key(address);
        s.data.settings.retention_count = 1 + i as u32;
        sync::save_device(&tmp.0, &s).unwrap();
    }
    s.link.devices = sync::offline_devices(&tmp.0);
    assert_eq!(s.link.devices.len(), 2);
    sync::select(&mut s, &tmp.0, &sync::device_key(ADDR), true).unwrap();
    assert_eq!(s.data.settings.retention_count, 1);
    assert!(s.auto_backup_done);
    assert_eq!(store::load(&tmp.0).unwrap(), old);
    let exported = export::export_backup(&old.backups[0], NOW).unwrap();
    assert_eq!(export::verify_export(&exported).unwrap(), old.backups[0]);
}
