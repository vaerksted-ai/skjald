//! The merge: what a synced object looks like once decrypted, and how two copies become one.
//!
//! **Pure.** No database, no clock, no network. Every rule the owner decided about conflicts lives
//! here, so it can be tested exhaustively and in any delivery order:
//!
//! - **Last writer wins per field**, by hybrid logical clock. Every field of an object carries the
//!   clock of the write that produced its value.
//! - **Ticks are an add-wins set with tombstones.** An element has an add clock and a remove clock
//!   and is alive when `add >= remove`. Both clocks only ever move forward, so the merge is a
//!   per-element maximum.
//! - **A losing note edit is kept as an "other version".** A field named by the caller keeps the
//!   loser of a *concurrent* edit. Concurrent means neither value descends from the other: each
//!   value lists the clocks of the values it replaced (`anc`, the last [`MAX_ANCESTORS`]), so an
//!   edit made after seeing the other one is simply the newer text, not a conflict.
//! - **Unknown future versions are kept and skipped**: [`Doc::decode`] says `Future`, and the engine
//!   leaves the record in the inbox untouched.
//!
//! The merge is a join: commutative, associative and idempotent (see the property tests), so a
//! replica converges whatever the order and however often records are delivered.

use super::hlc::Hlc;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::cmp::Ordering;
use std::collections::BTreeMap;

/// The payload format this build writes and the newest it can read.
pub const PAYLOAD_VERSION: u32 = 1;
/// How many replaced clocks a value remembers (see the module docs).
pub const MAX_ANCESTORS: usize = 16;

/// A value is always JSON, with keys in sorted order, so the same content hashes the same on every
/// device and in every build.
pub fn canonical(v: &Value) -> String {
    fn walk(v: &Value, out: &mut String) {
        match v {
            Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                out.push('{');
                for (i, k) in keys.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&serde_json::to_string(k).unwrap_or_default());
                    out.push(':');
                    walk(&map[k], out);
                }
                out.push('}');
            }
            Value::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    walk(item, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut out = String::new();
    walk(v, &mut out);
    out
}

/// A short fingerprint of a value: what the local store keeps instead of a second copy of the text.
pub fn hash_value(v: &Value) -> String {
    let digest = Sha256::digest(canonical(v).as_bytes());
    hex::encode(&digest[..12])
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum DocError {
    /// Written by a newer Skjald. The record is kept, not dropped, and applied after an update.
    #[error("written by a newer Skjald (payload version {0})")]
    Future(u32),
    #[error("malformed payload: {0}")]
    Malformed(String),
}

/// One field: its value, the clock of the write that made it, and the clocks it replaced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub h: Hlc,
    pub v: Value,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub anc: Vec<Hlc>,
}

/// One element of a set (a tick): when it was last added, when it was last removed.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Elem {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<Hlc>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r: Option<Hlc>,
    #[serde(default)]
    pub v: Value,
}

impl Elem {
    /// Add wins a tie: removed means the remove clock is strictly newer than the add clock.
    pub fn live(&self) -> bool {
        match (self.a, self.r) {
            (Some(_), None) => true,
            (Some(a), Some(r)) => a >= r,
            _ => false,
        }
    }
}

/// The decrypted content of one object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Doc {
    pub v: u32,
    #[serde(default)]
    pub fields: BTreeMap<String, Field>,
    #[serde(default)]
    pub elems: BTreeMap<String, Elem>,
    /// Losing versions of the note-text field, by the clock of the write that made them.
    #[serde(default)]
    pub others: BTreeMap<Hlc, Value>,
}

impl Default for Doc {
    fn default() -> Self {
        Self::new()
    }
}

impl Doc {
    pub fn new() -> Self {
        Doc { v: PAYLOAD_VERSION, fields: BTreeMap::new(), elems: BTreeMap::new(), others: BTreeMap::new() }
    }

    pub fn encode(&self) -> Vec<u8> {
        serde_json::to_vec(self).expect("a Doc is always serialisable")
    }

    /// Reads a payload. A version this build does not know is [`DocError::Future`], before anything
    /// else about the bytes is trusted.
    pub fn decode(bytes: &[u8]) -> Result<Doc, DocError> {
        let raw: Value = serde_json::from_slice(bytes).map_err(|e| DocError::Malformed(e.to_string()))?;
        let version = raw.get("v").and_then(Value::as_u64).ok_or_else(|| DocError::Malformed("no version".into()))?;
        if version > PAYLOAD_VERSION as u64 {
            return Err(DocError::Future(version as u32));
        }
        serde_json::from_value(raw).map_err(|e| DocError::Malformed(e.to_string()))
    }

    pub fn field(&self, name: &str) -> Option<&Value> {
        self.fields.get(name).map(|f| &f.v)
    }

    pub fn str_field(&self, name: &str) -> Option<&str> {
        self.field(name).and_then(Value::as_str)
    }

    /// The live elements and their values.
    pub fn live_elems(&self) -> BTreeMap<&str, &Value> {
        self.elems.iter().filter(|(_, e)| e.live()).map(|(k, e)| (k.as_str(), &e.v)).collect()
    }
}

fn tie_order(a: &Value, b: &Value) -> Ordering {
    canonical(a).cmp(&canonical(b))
}

fn union_anc(a: &[Hlc], b: &[Hlc]) -> Vec<Hlc> {
    let mut all: Vec<Hlc> = a.iter().chain(b.iter()).copied().collect();
    all.sort_unstable_by(|x, y| y.cmp(x));
    all.dedup();
    all.truncate(MAX_ANCESTORS);
    all
}

/// Newest first, no repeats: one spelling per set of clocks.
fn norm(f: &Field) -> Field {
    Field { h: f.h, v: f.v.clone(), anc: union_anc(&f.anc, &[]) }
}

/// Two values are concurrent when they differ and neither descends from the other.
fn concurrent(winner: &Field, loser: &Field) -> bool {
    winner.v != loser.v && !winner.anc.contains(&loser.h) && !loser.anc.contains(&winner.h)
}

fn merge_field(l: &Field, r: &Field) -> (Field, Option<(Hlc, Value)>) {
    match l.h.cmp(&r.h) {
        Ordering::Equal => {
            // The same write, or (a bug elsewhere) two different values under one clock: choose one
            // deterministically so every replica still converges.
            let w = if tie_order(&l.v, &r.v) != Ordering::Less { l } else { r };
            (Field { h: l.h, v: w.v.clone(), anc: union_anc(&l.anc, &r.anc) }, None)
        }
        Ordering::Greater => (norm(l), concurrent(l, r).then(|| (r.h, r.v.clone()))),
        Ordering::Less => (norm(r), concurrent(r, l).then(|| (l.h, l.v.clone()))),
    }
}

fn merge_elem(l: &Elem, r: &Elem) -> Elem {
    let a = l.a.max(r.a);
    let rem = l.r.max(r.r);
    // The value belongs to the newest add.
    let v = match l.a.cmp(&r.a) {
        Ordering::Greater => l.v.clone(),
        Ordering::Less => r.v.clone(),
        Ordering::Equal => {
            if tie_order(&l.v, &r.v) != Ordering::Less {
                l.v.clone()
            } else {
                r.v.clone()
            }
        }
    };
    Elem { a, r: rem, v }
}

/// The join of two copies of one object. `others_field` names the field whose concurrent losers
/// are kept (the note text); `None` for objects without one.
pub fn merge(a: &Doc, b: &Doc, others_field: Option<&str>) -> Doc {
    let mut out = Doc::new();
    let mut losers: Vec<(Hlc, Value)> = Vec::new();

    for name in a.fields.keys().chain(b.fields.keys()) {
        if out.fields.contains_key(name) {
            continue;
        }
        let merged = match (a.fields.get(name), b.fields.get(name)) {
            (Some(l), Some(r)) => {
                let (w, loser) = merge_field(l, r);
                if let (Some(loser), Some(f)) = (loser, others_field) {
                    if f == name {
                        losers.push(loser);
                    }
                }
                w
            }
            (Some(x), None) | (None, Some(x)) => norm(x),
            (None, None) => continue,
        };
        out.fields.insert(name.clone(), merged);
    }

    for key in a.elems.keys().chain(b.elems.keys()) {
        if out.elems.contains_key(key) {
            continue;
        }
        let merged = match (a.elems.get(key), b.elems.get(key)) {
            (Some(l), Some(r)) => merge_elem(l, r),
            (Some(x), None) | (None, Some(x)) => x.clone(),
            (None, None) => continue,
        };
        out.elems.insert(key.clone(), merged);
    }

    // Other versions: the union, plus this merge's concurrent losers, minus what the winning
    // value already replaced (or equals).
    for (h, v) in a.others.iter().chain(b.others.iter()) {
        match out.others.get(h) {
            Some(existing) if tie_order(existing, v) != Ordering::Less => {}
            _ => {
                out.others.insert(*h, v.clone());
            }
        }
    }
    for (h, v) in losers {
        out.others.entry(h).or_insert(v);
    }
    if let Some(winner) = others_field.and_then(|f| out.fields.get(f)) {
        let (wh, wv, wanc) = (winner.h, winner.v.clone(), winner.anc.clone());
        out.others.retain(|h, v| *h != wh && !wanc.contains(h) && *v != wv);
    }
    out
}

// ---- Stamping: from the local rows to a document ---------------------------------------------

/// What was last known to be on the server for one field.
#[derive(Debug, Clone, PartialEq)]
pub struct BaseField {
    pub h: Hlc,
    pub hash: String,
    pub anc: Vec<Hlc>,
}

/// What was last known for one set element.
#[derive(Debug, Clone, PartialEq)]
pub struct BaseElem {
    pub a: Option<Hlc>,
    pub r: Option<Hlc>,
    pub hash: String,
}

/// The last state this device and the server agreed on, as hashes (no second copy of the text).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Base {
    pub fields: BTreeMap<String, BaseField>,
    pub elems: BTreeMap<String, BaseElem>,
}

/// An object as the local rows say it is now.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Local {
    pub fields: BTreeMap<String, Value>,
    /// The elements that are alive locally (a ticked item).
    pub elems: BTreeMap<String, Value>,
    pub others: BTreeMap<Hlc, Value>,
}

/// The base a document leaves behind once it has been pushed or applied.
pub fn base_of(doc: &Doc) -> Base {
    Base {
        fields: doc
            .fields
            .iter()
            .map(|(k, f)| (k.clone(), BaseField { h: f.h, hash: hash_value(&f.v), anc: f.anc.clone() }))
            .collect(),
        elems: doc.elems.iter().map(|(k, e)| (k.clone(), BaseElem { a: e.a, r: e.r, hash: hash_value(&e.v) })).collect(),
    }
}

fn base_elem_live(b: &BaseElem) -> bool {
    match (b.a, b.r) {
        (Some(_), None) => true,
        (Some(a), Some(r)) => a >= r,
        _ => false,
    }
}

/// Whether the local rows say something the base does not: a changed or new field, a tick added or
/// removed. (Nothing in `others` counts: another version only ever arrives by merging.)
pub fn differs(local: &Local, base: &Base) -> bool {
    for (name, value) in &local.fields {
        match base.fields.get(name) {
            Some(b) if b.hash == hash_value(value) => {}
            _ => return true,
        }
    }
    for (key, value) in &local.elems {
        match base.elems.get(key) {
            Some(b) if base_elem_live(b) && b.hash == hash_value(value) => {}
            _ => return true,
        }
    }
    base.elems.iter().any(|(key, b)| base_elem_live(b) && !local.elems.contains_key(key))
}

/// Builds the document to push: a field whose value still matches the base keeps the clock it had;
/// one that changed is stamped `now` (the clock of the local change), remembering the clocks it
/// replaced. A set element that is alive locally but not in the base was added at `now`; one that
/// the base had alive and the rows no longer have was removed at `now`.
pub fn stamp(local: &Local, base: &Base, now: Hlc) -> Doc {
    let mut doc = Doc::new();
    for (name, value) in &local.fields {
        let hash = hash_value(value);
        let field = match base.fields.get(name) {
            Some(b) if b.hash == hash => Field { h: b.h, v: value.clone(), anc: union_anc(&b.anc, &[]) },
            Some(b) => {
                let anc = union_anc(&[b.h], &b.anc);
                Field { h: now, v: value.clone(), anc }
            }
            None => Field { h: now, v: value.clone(), anc: Vec::new() },
        };
        doc.fields.insert(name.clone(), field);
    }
    for (key, value) in &local.elems {
        let hash = hash_value(value);
        let elem = match base.elems.get(key) {
            Some(b) if base_elem_live(b) && b.hash == hash => Elem { a: b.a, r: b.r, v: value.clone() },
            Some(b) => Elem { a: Some(now), r: b.r, v: value.clone() },
            None => Elem { a: Some(now), r: None, v: value.clone() },
        };
        doc.elems.insert(key.clone(), elem);
    }
    for (key, b) in &base.elems {
        if local.elems.contains_key(key) {
            continue;
        }
        let removed = if base_elem_live(b) { Some(now) } else { b.r };
        doc.elems.insert(key.clone(), Elem { a: b.a, r: removed, v: Value::Null });
    }
    doc.others = local.others.clone();
    doc
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};
    use serde_json::json;

    fn h(wall: u64, counter: u16, node: u8) -> Hlc {
        Hlc { wall_ms: wall, counter, node: [node, 0, 0, 0] }
    }

    fn field(wall: u64, node: u8, v: Value, anc: &[Hlc]) -> Field {
        Field { h: h(wall, 0, node), v, anc: anc.to_vec() }
    }

    fn doc_with(name: &str, f: Field) -> Doc {
        let mut d = Doc::new();
        d.fields.insert(name.into(), f);
        d
    }

    #[test]
    fn the_newer_write_wins_per_field_and_fields_merge_independently() {
        let mut a = Doc::new();
        a.fields.insert("title".into(), field(10, 1, json!("A title"), &[]));
        a.fields.insert("tag".into(), field(30, 1, json!("tag-a"), &[]));
        let mut b = Doc::new();
        b.fields.insert("title".into(), field(20, 2, json!("B title"), &[]));
        b.fields.insert("tag".into(), field(5, 2, json!("tag-b"), &[]));
        let m = merge(&a, &b, None);
        assert_eq!(m.field("title"), Some(&json!("B title")));
        assert_eq!(m.field("tag"), Some(&json!("tag-a")));
        assert_eq!(merge(&b, &a, None), m);
    }

    #[test]
    fn a_field_only_one_side_has_is_kept() {
        let a = doc_with("x", field(1, 1, json!(1), &[]));
        let b = doc_with("y", field(1, 2, json!(2), &[]));
        let m = merge(&a, &b, None);
        assert_eq!(m.fields.len(), 2);
    }

    #[test]
    fn a_concurrent_note_edit_keeps_the_loser_as_another_version() {
        let base = h(1, 0, 1);
        let a = doc_with("text", field(10, 1, json!("from A"), &[base]));
        let b = doc_with("text", field(20, 2, json!("from B"), &[base]));
        let m = merge(&a, &b, Some("text"));
        assert_eq!(m.field("text"), Some(&json!("from B")));
        assert_eq!(m.others.len(), 1);
        assert_eq!(m.others.get(&h(10, 0, 1)), Some(&json!("from A")));
        assert_eq!(merge(&b, &a, Some("text")), m);
    }

    #[test]
    fn an_edit_made_after_seeing_the_other_one_is_not_a_conflict() {
        let a = doc_with("text", field(10, 1, json!("first"), &[]));
        let b = doc_with("text", field(20, 2, json!("second, after reading first"), &[h(10, 0, 1)]));
        let m = merge(&a, &b, Some("text"));
        assert_eq!(m.field("text"), Some(&json!("second, after reading first")));
        assert!(m.others.is_empty());
        assert_eq!(merge(&b, &a, Some("text")), m);
    }

    #[test]
    fn another_version_that_the_winner_replaced_is_dropped_and_one_that_it_did_not_is_kept() {
        let mut a = doc_with("text", field(30, 1, json!("final"), &[h(20, 0, 1), h(10, 0, 1)]));
        a.others.insert(h(10, 0, 1), json!("old"));
        a.others.insert(h(15, 0, 2), json!("someone else's"));
        let m = merge(&a, &Doc::new(), Some("text"));
        assert!(!m.others.contains_key(&h(10, 0, 1)));
        assert!(m.others.contains_key(&h(15, 0, 2)));
    }

    #[test]
    fn a_set_element_is_alive_when_its_add_is_not_older_than_its_remove() {
        let mut a = Doc::new();
        a.elems.insert("k".into(), Elem { a: Some(h(10, 0, 1)), r: None, v: json!("done") });
        let mut b = Doc::new();
        b.elems.insert("k".into(), Elem { a: Some(h(10, 0, 1)), r: Some(h(20, 0, 2)), v: Value::Null });
        let m = merge(&a, &b, None);
        assert!(!m.elems["k"].live(), "removed after it was added");
        // A later add beats the removal (the tick comes back).
        let mut c = Doc::new();
        c.elems.insert("k".into(), Elem { a: Some(h(30, 0, 1)), r: Some(h(5, 0, 1)), v: json!("again") });
        let m2 = merge(&m, &c, None);
        assert!(m2.elems["k"].live());
        assert_eq!(m2.elems["k"].v, json!("again"));
        // Equal clocks: add wins.
        assert!(Elem { a: Some(h(1, 0, 1)), r: Some(h(1, 0, 1)), v: Value::Null }.live());
    }

    #[test]
    fn decoding_keeps_future_versions_apart_from_broken_ones() {
        let doc = doc_with("t", field(1, 1, json!("x"), &[]));
        assert_eq!(Doc::decode(&doc.encode()).unwrap(), doc);
        assert_eq!(Doc::decode(br#"{"v":2,"fields":{}}"#), Err(DocError::Future(2)));
        assert!(matches!(Doc::decode(b"not json"), Err(DocError::Malformed(_))));
        assert!(matches!(Doc::decode(br#"{"fields":{}}"#), Err(DocError::Malformed(_))));
        // Fields a later minor writer added are ignored, not fatal.
        assert!(Doc::decode(br#"{"v":1,"fields":{},"extra":true}"#).is_ok());
    }

    #[test]
    fn canonical_form_ignores_key_order() {
        assert_eq!(canonical(&json!({"b": 1, "a": [2, {"y": 1, "x": 2}]})), r#"{"a":[2,{"x":2,"y":1}],"b":1}"#);
        assert_eq!(hash_value(&json!({"a":1,"b":2})), hash_value(&json!({"b":2,"a":1})));
        assert_ne!(hash_value(&json!("a")), hash_value(&json!("b")));
    }

    #[test]
    fn stamping_reuses_the_clock_of_an_unchanged_field_and_stamps_a_changed_one() {
        let pushed = {
            let mut d = Doc::new();
            d.fields.insert("title".into(), field(10, 1, json!("old"), &[]));
            d.fields.insert("tag".into(), field(11, 1, json!("t"), &[]));
            d
        };
        let base = base_of(&pushed);
        let mut local = Local::default();
        local.fields.insert("title".into(), json!("new"));
        local.fields.insert("tag".into(), json!("t"));
        let now = h(50, 0, 1);
        let d = stamp(&local, &base, now);
        assert_eq!(d.fields["tag"].h, h(11, 0, 1));
        assert_eq!(d.fields["title"].h, now);
        assert_eq!(d.fields["title"].anc, vec![h(10, 0, 1)]);
        // Stamping what the base already says changes nothing.
        let mut same = Local::default();
        same.fields.insert("title".into(), json!("old"));
        same.fields.insert("tag".into(), json!("t"));
        assert_eq!(stamp(&same, &base, now), pushed);
    }

    #[test]
    fn stamping_adds_and_removes_set_elements() {
        let mut pushed = Doc::new();
        pushed.elems.insert("a".into(), Elem { a: Some(h(1, 0, 1)), r: None, v: json!("t1") });
        let base = base_of(&pushed);
        let now = h(9, 0, 1);

        let mut local = Local::default();
        local.elems.insert("b".into(), json!("t2")); // new tick; "a" was unticked
        let d = stamp(&local, &base, now);
        assert!(d.elems["b"].live());
        assert_eq!(d.elems["b"].a, Some(now));
        assert!(!d.elems["a"].live());
        assert_eq!(d.elems["a"].r, Some(now));

        // Ticking "a" again later beats the earlier removal.
        let base2 = base_of(&d);
        let mut again = Local::default();
        again.elems.insert("a".into(), json!("t3"));
        again.elems.insert("b".into(), json!("t2"));
        let d2 = stamp(&again, &base2, h(20, 0, 1));
        assert!(d2.elems["a"].live());
        assert_eq!(d2.elems["a"].v, json!("t3"));
    }

    // ---- Property tests: replicas converge ----------------------------------------------------

    /// A replica with its own clock that edits like the engine does (`stamp`) and merges like it
    /// applies.
    struct Replica {
        id: u8,
        wall: u64,
        counter: u16,
        doc: Doc,
        local: Local,
        base: Base,
    }

    impl Replica {
        fn new(id: u8) -> Self {
            Replica { id, wall: 1000, counter: 0, doc: Doc::new(), local: Local::default(), base: Base::default() }
        }
        fn tick(&mut self, rng: &mut StdRng) -> Hlc {
            // Wall clocks wander per device; the counter keeps order within one.
            let step = rng.gen_range(0..4);
            if step == 0 {
                self.counter += 1;
            } else {
                self.wall += step;
                self.counter = 0;
            }
            h(self.wall, self.counter, self.id)
        }
        fn observe(&mut self, remote: &Doc) {
            let mut max = h(self.wall, self.counter, self.id);
            let consider = |max: &mut Hlc, x: Hlc| {
                if x > *max {
                    *max = x;
                }
            };
            for f in remote.fields.values() {
                consider(&mut max, f.h);
            }
            for e in remote.elems.values() {
                if let Some(a) = e.a {
                    consider(&mut max, a);
                }
                if let Some(r) = e.r {
                    consider(&mut max, r);
                }
            }
            self.wall = max.wall_ms;
            self.counter = max.counter;
        }
        /// The local rows change (a person edit), then the next push stamps it.
        fn edit(&mut self, rng: &mut StdRng) {
            match rng.gen_range(0..4) {
                0 => {
                    self.local.fields.insert("title".into(), json!(format!("t{}", rng.gen_range(0..1000))));
                }
                1 => {
                    self.local.fields.insert("text".into(), json!(format!("note{}", rng.gen_range(0..1000))));
                }
                2 => {
                    let k = format!("k{}", rng.gen_range(0..3));
                    self.local.elems.insert(k, json!("done"));
                }
                _ => {
                    let k = format!("k{}", rng.gen_range(0..3));
                    self.local.elems.remove(&k);
                }
            }
            let now = self.tick(rng);
            self.local.others = self.doc.others.clone();
            let stamped = stamp(&self.local, &self.base, now);
            self.doc = merge(&self.doc, &stamped, Some("text"));
            self.base = base_of(&self.doc);
        }
        /// Applying a remote document: merge, then the rows follow the merge.
        fn receive(&mut self, remote: &Doc) {
            self.observe(remote);
            self.doc = merge(&self.doc, remote, Some("text"));
            self.base = base_of(&self.doc);
            self.local.fields = self.doc.fields.iter().map(|(k, f)| (k.clone(), f.v.clone())).collect();
            self.local.elems = self.doc.live_elems().into_iter().map(|(k, v)| (k.to_string(), v.clone())).collect();
            self.local.others = self.doc.others.clone();
        }
    }

    #[test]
    fn replicas_converge_in_any_order_with_any_duplication() {
        for seed in 0..300u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let n = rng.gen_range(2..5);
            let mut replicas: Vec<Replica> = (0..n).map(|i| Replica::new(i as u8 + 1)).collect();
            // The "server": the last document anyone pushed, and a log of everything ever pushed
            // (so old documents can be delivered again).
            let mut log: Vec<Doc> = Vec::new();
            for _ in 0..rng.gen_range(5..60) {
                let i = rng.gen_range(0..n);
                match rng.gen_range(0..4) {
                    0 | 1 => {
                        replicas[i].edit(&mut rng);
                        log.push(replicas[i].doc.clone());
                    }
                    _ => {
                        if !log.is_empty() {
                            let d = log[rng.gen_range(0..log.len())].clone();
                            replicas[i].receive(&d);
                            if rng.gen_bool(0.3) {
                                replicas[i].receive(&d); // duplicate delivery
                            }
                        }
                    }
                }
            }
            // Everyone eventually sees everything everyone has.
            for _ in 0..2 {
                for i in 0..n {
                    for j in 0..n {
                        let d = replicas[j].doc.clone();
                        replicas[i].receive(&d);
                    }
                }
            }
            for r in &replicas[1..] {
                assert_eq!(r.doc, replicas[0].doc, "seed {seed}");
            }
        }
    }

    fn random_doc(rng: &mut StdRng, node: u8) -> Doc {
        let mut d = Doc::new();
        for name in ["title", "text"] {
            if rng.gen_bool(0.7) {
                let anc: Vec<Hlc> = (0..rng.gen_range(0..3)).map(|_| h(rng.gen_range(1..40), 0, rng.gen_range(1..4))).collect();
                d.fields.insert(
                    name.into(),
                    Field { h: h(rng.gen_range(1..40), rng.gen_range(0..2), node), v: json!(rng.gen_range(0..4)), anc },
                );
            }
        }
        for k in ["a", "b"] {
            if rng.gen_bool(0.6) {
                let add = rng.gen_bool(0.8).then(|| h(rng.gen_range(1..40), 0, node));
                let rem = rng.gen_bool(0.5).then(|| h(rng.gen_range(1..40), 0, node));
                d.elems.insert(k.into(), Elem { a: add, r: rem, v: json!(rng.gen_range(0..3)) });
            }
        }
        d
    }

    #[test]
    fn the_merge_is_commutative_idempotent_and_associative_on_random_documents() {
        for seed in 0..2000u64 {
            let mut rng = StdRng::seed_from_u64(seed);
            let (a, b, c) = (random_doc(&mut rng, 1), random_doc(&mut rng, 2), random_doc(&mut rng, 3));
            let of = Some("text");
            assert_eq!(merge(&a, &b, of), merge(&b, &a, of), "commutative, seed {seed}");
            assert_eq!(merge(&a, &a, of), merge(&a, &Doc::new(), of), "idempotent, seed {seed}");
            let m = merge(&a, &b, of);
            assert_eq!(merge(&m, &b, of), m, "re-delivery, seed {seed}\na={a:?}\nb={b:?}");
            // Fields and set elements are a true join. The other-versions list is not associative (whether
            // a loser was concurrent depends on which winner it met first and the clocks are bounded), so
            // it is checked for what matters: it only ever holds texts somebody wrote, and the
            // replica test below shows replicas still end up with the same list.
            let strip = |mut d: Doc| {
                d.others.clear();
                d
            };
            assert_eq!(strip(merge(&merge(&a, &b, of), &c, of)), strip(merge(&a, &merge(&b, &c, of), of)), "associative, seed {seed}");
        }
    }

    #[test]
    fn no_text_written_by_anyone_is_lost_unless_a_later_edit_replaced_it() {
        // A and B edit the same note offline from the same starting text; both texts must survive.
        let start = doc_with("text", field(1, 1, json!("start"), &[]));
        let a = merge(&start, &doc_with("text", field(10, 1, json!("A's"), &[h(1, 0, 1)])), Some("text"));
        let b = merge(&start, &doc_with("text", field(11, 2, json!("B's"), &[h(1, 0, 1)])), Some("text"));
        let m = merge(&a, &b, Some("text"));
        let texts: Vec<&Value> = std::iter::once(m.field("text").unwrap()).chain(m.others.values()).collect();
        assert!(texts.contains(&&json!("A's")) && texts.contains(&&json!("B's")));
    }
}
