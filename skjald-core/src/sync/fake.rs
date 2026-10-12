//! An in-memory sync service for the engine's unit tests. It follows the contract's accept rule
//! (equal clock: duplicate; stored newer: superseded; else accept), orders by `seq`, keeps tombstones,
//! has a compaction watermark, a keyring, quotas, a freeze, device revocation and an erase, and can be
//! told to fail so crashes and outages can be rehearsed. It is NOT the real service: the end-to-end
//! test (`scripts/test-sync-e2e.sh`) runs the same scenarios against that.

use super::transport::*;
use async_trait::async_trait;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

#[derive(Clone)]
struct Obj {
    kind: String,
    hlc: String,
    deleted: bool,
    ciphertext: Vec<u8>,
    seq: i64,
}

#[derive(Default)]
struct State {
    account: String,
    objects: BTreeMap<String, Obj>,
    next_seq: i64,
    compacted_through: i64,
    keyring: Option<Keyring>,
    devices: BTreeMap<String, DevState>,
    sync_hours: Option<i64>,
    frozen: bool,
    byte_ceiling: Option<usize>,
    fail_pushes: usize,
    /// Apply the next push but lose the answer (the process died / the network dropped).
    lose_next_push_answer: bool,
    pushes: usize,
    last_seen: BTreeMap<String, i64>,
}

#[derive(Default, Clone)]
struct DevState {
    name: String,
    revoked: bool,
    erased: bool,
}

#[derive(Clone)]
pub struct MemoryService {
    inner: Arc<Mutex<State>>,
}

impl MemoryService {
    pub fn new() -> Self {
        let s = State { account: "acct-test".into(), next_seq: 1, sync_hours: Some(200), ..Default::default() };
        MemoryService { inner: Arc::new(Mutex::new(s)) }
    }

    /// A device's view of the service (its own session).
    pub fn device(&self, name: &str) -> Arc<FakeTransport> {
        let id = format!("dev-{name}");
        self.inner.lock().unwrap().devices.entry(id.clone()).or_insert_with(|| DevState { name: name.into(), ..Default::default() });
        Arc::new(FakeTransport { svc: self.clone(), device: id })
    }

    pub fn object_count(&self) -> usize {
        self.inner.lock().unwrap().objects.len()
    }
    pub fn live_count(&self) -> usize {
        self.inner.lock().unwrap().objects.values().filter(|o| !o.deleted).count()
    }
    pub fn tombstones(&self) -> usize {
        self.inner.lock().unwrap().objects.values().filter(|o| o.deleted).count()
    }
    pub fn pushes(&self) -> usize {
        self.inner.lock().unwrap().pushes
    }
    pub fn has(&self, object_id: &str) -> Option<bool> {
        self.inner.lock().unwrap().objects.get(object_id).map(|o| o.deleted)
    }
    /// Every byte the service holds, for "the server sees only ciphertext" checks.
    pub fn all_bytes(&self) -> Vec<u8> {
        let s = self.inner.lock().unwrap();
        s.objects.iter().flat_map(|(id, o)| id.bytes().chain(o.kind.bytes()).chain(o.hlc.bytes()).chain(o.ciphertext.iter().copied())).collect()
    }
    pub fn set_sync_hours(&self, hours: Option<i64>) {
        self.inner.lock().unwrap().sync_hours = hours;
    }
    pub fn set_frozen(&self, frozen: bool) {
        self.inner.lock().unwrap().frozen = frozen;
    }
    pub fn set_byte_ceiling(&self, bytes: Option<usize>) {
        self.inner.lock().unwrap().byte_ceiling = bytes;
    }
    pub fn fail_next_pushes(&self, n: usize) {
        self.inner.lock().unwrap().fail_pushes = n;
    }
    pub fn lose_next_push_answer(&self) {
        self.inner.lock().unwrap().lose_next_push_answer = true;
    }
    pub fn revoke(&self, device: &str) {
        if let Some(d) = self.inner.lock().unwrap().devices.get_mut(&format!("dev-{device}")) {
            d.revoked = true;
        }
    }
    /// Removes every tombstone and moves the watermark: devices behind it need a snapshot.
    pub fn compact_tombstones(&self) {
        let mut s = self.inner.lock().unwrap();
        let top = s.objects.values().filter(|o| o.deleted).map(|o| o.seq).max().unwrap_or(0);
        s.objects.retain(|_, o| !o.deleted);
        s.compacted_through = s.compacted_through.max(top);
    }
    pub fn account(&self) -> String {
        self.inner.lock().unwrap().account.clone()
    }
}

pub struct FakeTransport {
    svc: MemoryService,
    device: String,
}

fn http(status: u16, code: &str) -> TransportError {
    TransportError::http(status, code)
}

impl FakeTransport {
    fn check(&self, s: &mut State, need_write: bool) -> Result<(), TransportError> {
        let d = s.devices.get_mut(&self.device).ok_or_else(|| http(400, "device_required"))?;
        if d.revoked {
            return Err(http(403, "device_revoked"));
        }
        if d.erased {
            return Err(http(410, "sync_erased"));
        }
        if need_write && s.frozen {
            return Err(TransportError::Http { status: 402, code: "sync_frozen".into(), message: String::new(), retry_after: None, frozen_until: Some("2027-01-01T00:00:00Z".into()), export_until: Some("2027-02-01T00:00:00Z".into()) });
        }
        if need_write && s.sync_hours.is_none() {
            return Err(http(402, "no_plan"));
        }
        Ok(())
    }
}

#[async_trait]
impl Transport for FakeTransport {
    async fn account_id(&self) -> Result<String, TransportError> {
        Ok(self.svc.account())
    }

    async fn register_device(&self, name: &str, platform: &str, app_version: &str) -> Result<RemoteDevice, TransportError> {
        let _ = (platform, app_version);
        let mut s = self.svc.inner.lock().unwrap();
        let d = s.devices.get_mut(&self.device).ok_or_else(|| http(400, "device_required"))?;
        if d.revoked {
            return Err(TransportError::SignInRequired);
        }
        d.name = name.to_string();
        Ok(RemoteDevice { id: self.device.clone(), name: name.into(), platform: "ios".into(), app_version: "1".into(), last_seen_at: None, current: true, sync_enabled_at: None })
    }

    async fn list_devices(&self, _device: &str) -> Result<Vec<RemoteDevice>, TransportError> {
        let s = self.svc.inner.lock().unwrap();
        Ok(s.devices.iter().filter(|(_, d)| !d.revoked).map(|(id, d)| RemoteDevice { id: id.clone(), name: d.name.clone(), platform: "ios".into(), app_version: "1".into(), last_seen_at: None, current: *id == self.device, sync_enabled_at: None }).collect())
    }

    async fn revoke_device(&self, _device: &str, target: &str) -> Result<(), TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        s.devices.get_mut(target).ok_or_else(|| http(404, "not_found"))?.revoked = true;
        Ok(())
    }

    async fn pull(&self, _device: &str, since: &str, limit: u32) -> Result<PullPage, TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        self.check(&mut s, false)?;
        let (snapshot, seq) = match since.strip_prefix('s') {
            Some(n) => (true, n.parse::<i64>().unwrap_or(0)),
            None => (false, since.parse::<i64>().unwrap_or(0)),
        };
        if !snapshot && seq > 0 && seq < s.compacted_through {
            return Ok(PullPage { changes: vec![], cursor: since.into(), has_more: false, snapshot_required: true });
        }
        let mut all: Vec<RemoteChange> = s
            .objects
            .iter()
            .filter(|(_, o)| o.seq > seq)
            .map(|(id, o)| RemoteChange { object_id: id.clone(), kind: o.kind.clone(), hlc: o.hlc.clone(), deleted: o.deleted, ciphertext: o.ciphertext.clone(), seq: o.seq })
            .collect();
        all.sort_by_key(|c| c.seq);
        let has_more = all.len() > limit as usize;
        all.truncate(limit as usize);
        let last = all.last().map(|c| c.seq).unwrap_or(seq);
        let from_zero = snapshot || seq == 0;
        let cursor = if has_more {
            if from_zero { format!("s{last}") } else { last.to_string() }
        } else {
            last.max(s.compacted_through).to_string()
        };
        let dev = self.device.clone();
        let seen = if has_more { if snapshot { 0 } else { seq } } else { last.max(s.compacted_through) };
        let e = s.last_seen.entry(dev).or_insert(0);
        *e = (*e).max(seen);
        Ok(PullPage { changes: all, cursor, has_more, snapshot_required: false })
    }

    async fn push(&self, _device: &str, changes: &[PushChange]) -> Result<PushResponse, TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        s.pushes += 1;
        if s.fail_pushes > 0 {
            s.fail_pushes -= 1;
            return Err(TransportError::Network("connection reset".into()));
        }
        self.check(&mut s, true)?;
        if s.compacted_through > 0 && s.last_seen.get(&self.device).copied().unwrap_or(0) < s.compacted_through {
            return Err(http(409, "snapshot_required"));
        }
        let mut results = Vec::new();
        let mut bytes: usize = s.objects.values().map(|o| o.ciphertext.len()).sum();
        for c in changes {
            let cur = s.objects.get(&c.object_id).cloned();
            if let Some(cur) = &cur {
                if cur.hlc == c.hlc {
                    results.push(PushResult { object_id: c.object_id.clone(), hlc: c.hlc.clone(), status: PushStatus::Duplicate, seq: Some(cur.seq), code: None, stored_hlc: None });
                    continue;
                }
                if cur.hlc > c.hlc {
                    results.push(PushResult { object_id: c.object_id.clone(), hlc: c.hlc.clone(), status: PushStatus::Superseded, seq: Some(cur.seq), code: None, stored_hlc: Some(cur.hlc.clone()) });
                    continue;
                }
            }
            let data = if c.deleted { vec![] } else { c.ciphertext.clone() };
            let old = cur.as_ref().map(|o| o.ciphertext.len()).unwrap_or(0);
            if let Some(ceiling) = s.byte_ceiling {
                if data.len() > old && bytes + data.len() - old > ceiling {
                    results.push(PushResult { object_id: c.object_id.clone(), hlc: c.hlc.clone(), status: PushStatus::Rejected, seq: None, code: Some("quota_bytes".into()), stored_hlc: None });
                    continue;
                }
            }
            bytes = bytes + data.len() - old;
            let seq = s.next_seq;
            s.next_seq += 1;
            s.objects.insert(c.object_id.clone(), Obj { kind: c.kind.clone(), hlc: c.hlc.clone(), deleted: c.deleted, ciphertext: data, seq });
            results.push(PushResult { object_id: c.object_id.clone(), hlc: c.hlc.clone(), status: PushStatus::Accepted, seq: Some(seq), code: None, stored_hlc: None });
        }
        if s.lose_next_push_answer {
            s.lose_next_push_answer = false;
            return Err(TransportError::Network("the connection dropped before the answer".into()));
        }
        Ok(PushResponse { results, cursor: (s.next_seq - 1).to_string() })
    }

    async fn status(&self, _device: &str) -> Result<ServerStatus, TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        self.check(&mut s, false)?;
        let frozen = s.frozen;
        Ok(ServerStatus {
            object_count: s.objects.len() as i64,
            bytes_stored: s.objects.values().map(|o| o.ciphertext.len() as i64).sum(),
            byte_ceiling: s.byte_ceiling.map(|b| b as i64),
            sync_hours: if frozen { None } else { s.sync_hours },
            frozen_until: frozen.then(|| "2027-01-01T00:00:00Z".to_string()),
            export_until: frozen.then(|| "2027-02-01T00:00:00Z".to_string()),
            cursor: (s.next_seq - 1).to_string(),
            device_count: s.devices.values().filter(|d| !d.revoked).count() as i64,
        })
    }

    async fn put_keyring(&self, _device: &str, keyring: &Keyring) -> Result<(), TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        self.check(&mut s, true)?;
        s.keyring = Some(keyring.clone());
        Ok(())
    }

    async fn get_keyring(&self, _device: &str) -> Result<Option<Keyring>, TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        self.check(&mut s, false)?;
        Ok(s.keyring.clone())
    }

    async fn delete_data(&self, _device: &str) -> Result<(), TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        s.objects.clear();
        s.keyring = None;
        s.compacted_through = s.next_seq - 1;
        for (id, d) in s.devices.iter_mut() {
            d.erased = *id != self.device;
        }
        Ok(())
    }

    async fn enable(&self, _device: &str) -> Result<(), TransportError> {
        let mut s = self.svc.inner.lock().unwrap();
        let compacted = s.compacted_through;
        s.last_seen.entry(self.device.clone()).and_modify(|v| *v = (*v).max(compacted)).or_insert(compacted);
        if let Some(d) = s.devices.get_mut(&self.device) {
            d.erased = false;
        }
        Ok(())
    }
}
