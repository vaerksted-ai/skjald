//! Hybrid logical clock (docs/SYNC_DESIGN.md section 4, contract v4 section 4.1).
//!
//! An [`Hlc`] is `(wall_ms, counter, node)`. It is serialized fixed width, so the text form sorts
//! exactly like the value: `0001760000000-00001-ab12cd34`. Ordering is by wall time, then counter,
//! then node, which makes it a total order across devices (two devices never produce the same
//! value, because the node is the first 8 hex digits of the random device id).
//!
//! Everything here is pure: the caller passes `now_ms`, so the rules are testable without a clock
//! and the persisted state (`journal::next_hlc`) is the only place that touches the database.

use std::fmt;
use std::str::FromStr;

/// How far ahead of this device's own clock a remote stamp may be before it is clamped. Matches the
/// server's `clock_ahead` rejection (contract v4 H1: 24 h ahead, no limit behind).
pub const MAX_SKEW_MS: u64 = 24 * 60 * 60 * 1000;

/// The largest wall time the 13-digit text form can hold.
pub const MAX_WALL_MS: u64 = 9_999_999_999_999;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Hlc {
    pub wall_ms: u64,
    pub counter: u16,
    pub node: [u8; 4],
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HlcError {
    #[error("not a hybrid logical clock value: {0:?}")]
    Malformed(String),
    #[error("a device id needs at least 8 hex digits")]
    BadNode,
}

/// The node part of a clock: the first 8 hex digits of the device id.
pub fn node_from_device_id(device_id: &str) -> Result<[u8; 4], HlcError> {
    let head = device_id.get(..8).ok_or(HlcError::BadNode)?;
    let bytes = hex::decode(head.to_ascii_lowercase()).map_err(|_| HlcError::BadNode)?;
    bytes.try_into().map_err(|_| HlcError::BadNode)
}

/// The result of taking a remote stamp into account.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Observed {
    /// The new local clock value: greater than the previous local value, and than the remote one
    /// unless that was clamped.
    pub clock: Hlc,
    /// The remote stamp was more than [`MAX_SKEW_MS`] ahead of `now`, so its wall time was clamped.
    pub clamped: bool,
}

impl Hlc {
    /// The stamp for a local write. Strictly greater than `last` (when given), whatever the wall
    /// clock did: a clock set backwards keeps the old wall time and counts up.
    pub fn tick(last: Option<Hlc>, now_ms: u64, node: [u8; 4]) -> Hlc {
        let now = now_ms.min(MAX_WALL_MS);
        let (last_wall, last_counter) = last.map(|l| (l.wall_ms, Some(l.counter))).unwrap_or((0, None));
        let wall = now.max(last_wall);
        let counter = if wall == last_wall { last_counter } else { None };
        Self::next(wall, counter, node)
    }

    /// Takes a remote stamp into account (the standard HLC receive rule) and returns the new local
    /// value. A remote wall time more than 24 h past `now_ms` is clamped, not trusted: one device
    /// with a wrong clock must not push everyone else's stamps into the future.
    pub fn observe(last: Option<Hlc>, remote: Hlc, now_ms: u64, node: [u8; 4]) -> Observed {
        let now = now_ms.min(MAX_WALL_MS);
        let ceiling = now.saturating_add(MAX_SKEW_MS).min(MAX_WALL_MS);
        let clamped = remote.wall_ms > ceiling;
        let remote_wall = remote.wall_ms.min(ceiling);
        let (last_wall, last_counter) = last.map(|l| (l.wall_ms, Some(l.counter))).unwrap_or((0, None));
        let wall = now.max(last_wall).max(remote_wall);
        let mut counter: Option<u16> = None;
        if wall == last_wall {
            counter = last_counter;
        }
        if wall == remote_wall {
            counter = Some(counter.map_or(remote.counter, |c| c.max(remote.counter)));
        }
        Observed { clock: Self::next(wall, counter, node), clamped }
    }

    /// `wall` with the counter after `prev` (0 when this wall time is new). A full counter moves the
    /// wall time on by a millisecond instead of wrapping.
    fn next(wall: u64, prev: Option<u16>, node: [u8; 4]) -> Hlc {
        match prev {
            None => Hlc { wall_ms: wall, counter: 0, node },
            Some(c) => match c.checked_add(1) {
                Some(counter) => Hlc { wall_ms: wall, counter, node },
                None => Hlc { wall_ms: (wall + 1).min(MAX_WALL_MS), counter: 0, node },
            },
        }
    }

    /// True when `self` is more than the allowed skew ahead of `now_ms` (the server would answer
    /// `clock_ahead`).
    pub fn is_too_far_ahead(&self, now_ms: u64) -> bool {
        self.wall_ms > now_ms.saturating_add(MAX_SKEW_MS)
    }
}

impl fmt::Display for Hlc {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:013}-{:05}-{}", self.wall_ms.min(MAX_WALL_MS), self.counter, hex::encode(self.node))
    }
}

impl FromStr for Hlc {
    type Err = HlcError;

    /// Strict: exactly the form `Display` writes (13 digits, 5 digits, 8 lowercase hex).
    fn from_str(s: &str) -> Result<Self, HlcError> {
        let bad = || HlcError::Malformed(s.to_string());
        let mut parts = s.split('-');
        let (wall, counter, node) = (parts.next().ok_or_else(bad)?, parts.next().ok_or_else(bad)?, parts.next().ok_or_else(bad)?);
        if parts.next().is_some() || wall.len() != 13 || counter.len() != 5 || node.len() != 8 {
            return Err(bad());
        }
        let digits = |t: &str| t.bytes().all(|b| b.is_ascii_digit());
        if !digits(wall) || !digits(counter) || !node.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)) {
            return Err(bad());
        }
        let counter: u16 = counter.parse().map_err(|_| bad())?;
        let node: [u8; 4] = hex::decode(node).map_err(|_| bad())?.try_into().map_err(|_| bad())?;
        Ok(Hlc { wall_ms: wall.parse().map_err(|_| bad())?, counter, node })
    }
}

impl serde::Serialize for Hlc {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> serde::Deserialize<'de> for Hlc {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = <std::borrow::Cow<'de, str> as serde::Deserialize>::deserialize(d)?;
        text.parse().map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::rngs::StdRng;
    use rand::{Rng, SeedableRng};

    const A: [u8; 4] = [0xab, 0x12, 0xcd, 0x34];
    const B: [u8; 4] = [0x00, 0x00, 0x00, 0x01];

    fn h(wall: u64, counter: u16, node: [u8; 4]) -> Hlc {
        Hlc { wall_ms: wall, counter, node }
    }

    #[test]
    fn formats_fixed_width_and_parses_back() {
        let c = h(1_760_000_000_000, 1, A);
        assert_eq!(c.to_string(), "1760000000000-00001-ab12cd34");
        assert_eq!("1760000000000-00001-ab12cd34".parse::<Hlc>().unwrap(), c);
        assert_eq!(h(5, 0, B).to_string(), "0000000000005-00000-00000001");
    }

    #[test]
    fn refuses_anything_but_the_exact_form() {
        for bad in [
            "", "x", "1760000000000-00001", "1760000000000-00001-ab12cd3", "1760000000000-00001-ab12cd345",
            "176000000000-00001-ab12cd34", "1760000000000-0001-ab12cd34", "1760000000000-00001-AB12CD34",
            "1760000000000-00001-ab12cd3g", "1760000000000-70000-ab12cd34", "1760000000000-00001-ab12cd34-0",
            "-760000000000-00001-ab12cd34", "+760000000000-00001-ab12cd34", " 760000000000-00001-ab12cd34",
        ] {
            assert!(bad.parse::<Hlc>().is_err(), "{bad:?} must not parse");
        }
    }

    #[test]
    fn the_node_is_the_first_eight_hex_digits_of_the_device_id() {
        assert_eq!(node_from_device_id("ab12cd34ffffffffffffffffffffffff").unwrap(), A);
        assert_eq!(node_from_device_id("AB12CD34").unwrap(), A);
        assert!(node_from_device_id("ab12cd3").is_err());
        assert!(node_from_device_id("zzzzzzzz").is_err());
    }

    #[test]
    fn the_first_tick_takes_the_wall_clock_with_counter_zero() {
        assert_eq!(Hlc::tick(None, 1000, A), h(1000, 0, A));
    }

    #[test]
    fn ticks_in_the_same_millisecond_count_up() {
        let a = Hlc::tick(None, 1000, A);
        let b = Hlc::tick(Some(a), 1000, A);
        let c = Hlc::tick(Some(b), 1000, A);
        assert_eq!((b.counter, c.counter), (1, 2));
        assert!(a < b && b < c);
    }

    #[test]
    fn a_clock_set_backwards_never_makes_a_stamp_smaller() {
        let a = Hlc::tick(None, 5000, A);
        let b = Hlc::tick(Some(a), 1000, A);
        assert!(b > a);
        assert_eq!(b.wall_ms, 5000);
    }

    #[test]
    fn a_full_counter_moves_the_wall_time_on_instead_of_wrapping() {
        let a = h(1000, u16::MAX, A);
        let b = Hlc::tick(Some(a), 1000, A);
        assert_eq!((b.wall_ms, b.counter), (1001, 0));
        assert!(b > a);
    }

    #[test]
    fn the_text_form_stays_valid_at_the_largest_counter() {
        let c = h(1000, u16::MAX, A);
        assert_eq!(c.to_string().parse::<Hlc>().unwrap(), c);
    }

    #[test]
    fn observing_a_remote_stamp_goes_past_it() {
        let local = Hlc::tick(None, 1000, A);
        let remote = h(1500, 3, B);
        let o = Hlc::observe(Some(local), remote, 1000, A);
        assert!(!o.clamped);
        assert!(o.clock > remote && o.clock > local);
        assert_eq!((o.clock.wall_ms, o.clock.counter), (1500, 4));
    }

    #[test]
    fn observing_with_equal_wall_times_takes_the_larger_counter() {
        let local = h(2000, 7, A);
        let remote = h(2000, 2, B);
        let o = Hlc::observe(Some(local), remote, 2000, A);
        assert_eq!(o.clock.counter, 8);
        let o = Hlc::observe(Some(h(2000, 1, A)), h(2000, 9, B), 2000, A);
        assert_eq!(o.clock.counter, 10);
    }

    #[test]
    fn a_stamp_from_the_past_does_not_move_the_clock_back() {
        let local = h(9000, 0, A);
        let o = Hlc::observe(Some(local), h(100, 50, B), 9000, A);
        assert_eq!((o.clock.wall_ms, o.clock.counter), (9000, 1));
    }

    #[test]
    fn a_remote_stamp_more_than_24_hours_ahead_is_clamped_and_reported() {
        let now = 1_000_000_000_000;
        let far = h(now + MAX_SKEW_MS + 1, 0, B);
        assert!(far.is_too_far_ahead(now));
        let o = Hlc::observe(None, far, now, A);
        assert!(o.clamped);
        assert_eq!(o.clock.wall_ms, now + MAX_SKEW_MS);
        let edge = h(now + MAX_SKEW_MS, 0, B);
        assert!(!edge.is_too_far_ahead(now));
        assert!(!Hlc::observe(None, edge, now, A).clamped);
    }

    #[test]
    fn ordering_breaks_ties_by_node_and_is_deterministic() {
        let x = h(10, 0, A);
        let y = h(10, 0, B);
        assert!(y < x);
        assert_eq!(x.cmp(&y), x.cmp(&y));
        assert!(h(10, 1, B) > x, "counter outranks node");
        assert!(h(11, 0, B) > h(10, 65535, A), "wall time outranks counter");
    }

    fn random_clock(rng: &mut StdRng) -> Hlc {
        Hlc { wall_ms: rng.gen_range(0..=MAX_WALL_MS), counter: rng.gen_range(0..=u16::MAX), node: rng.gen() }
    }

    #[test]
    fn property_text_order_equals_value_order_and_round_trips() {
        let mut rng = StdRng::seed_from_u64(1);
        for _ in 0..5000 {
            let (a, b) = (random_clock(&mut rng), random_clock(&mut rng));
            assert_eq!(a.to_string().parse::<Hlc>().unwrap(), a);
            assert_eq!(a.cmp(&b), a.to_string().cmp(&b.to_string()), "{a} vs {b}");
        }
    }

    #[test]
    fn property_ticks_are_strictly_increasing_whatever_the_wall_clock_does() {
        let mut rng = StdRng::seed_from_u64(2);
        for _ in 0..50 {
            let mut last: Option<Hlc> = None;
            let mut now: u64 = rng.gen_range(1..1_800_000_000_000);
            for _ in 0..400 {
                // Mostly forward, sometimes frozen, sometimes far backwards.
                match rng.gen_range(0..4) {
                    0 => now += rng.gen_range(0..50),
                    1 => {}
                    2 => now = now.saturating_sub(rng.gen_range(0..100_000)),
                    _ => now += rng.gen_range(0..10_000_000),
                }
                let next = Hlc::tick(last, now, A);
                if let Some(l) = last {
                    assert!(next > l, "{next} must follow {l}");
                }
                last = Some(next);
            }
        }
    }

    #[test]
    fn property_observe_is_always_past_the_local_clock_and_the_unclamped_remote() {
        let mut rng = StdRng::seed_from_u64(3);
        for _ in 0..5000 {
            let now = rng.gen_range(1_000_000..1_800_000_000_000u64);
            let last = if rng.gen_bool(0.8) {
                Some(Hlc { wall_ms: now + rng.gen_range(0..100_000) - 50_000, counter: rng.gen_range(0..1000), node: A })
            } else {
                None
            };
            let remote = Hlc {
                wall_ms: (now as i64 + rng.gen_range(-100_000i64..(2 * MAX_SKEW_MS as i64))) as u64,
                counter: rng.gen_range(0..1000),
                node: B,
            };
            let o = Hlc::observe(last, remote, now, A);
            if let Some(l) = last {
                assert!(o.clock > l);
            }
            assert_eq!(o.clamped, remote.is_too_far_ahead(now));
            if !o.clamped {
                assert!(o.clock > remote);
            }
            assert!(o.clock.wall_ms <= now.max(last.map_or(0, |l| l.wall_ms)).max(remote.wall_ms.min(now + MAX_SKEW_MS)));
        }
    }

    #[test]
    fn property_devices_exchanging_stamps_respect_causality_and_never_collide() {
        let mut rng = StdRng::seed_from_u64(4);
        let nodes = [[1, 0, 0, 0], [2, 0, 0, 0], [3, 0, 0, 0]];
        for _ in 0..30 {
            let mut clocks: [Option<Hlc>; 3] = [None; 3];
            let mut walls = [rng.gen_range(1_000_000..2_000_000u64), rng.gen_range(1_000_000..2_000_000u64), rng.gen_range(1_000_000..2_000_000u64)];
            let mut seen = std::collections::HashSet::new();
            let mut sent: Vec<Hlc> = vec![];
            for _ in 0..300 {
                let d = rng.gen_range(0..3);
                walls[d] += rng.gen_range(0..3);
                if !sent.is_empty() && rng.gen_bool(0.4) {
                    let remote = sent[rng.gen_range(0..sent.len())];
                    let o = Hlc::observe(clocks[d], remote, walls[d], nodes[d]);
                    assert!(!o.clamped);
                    assert!(o.clock > remote);
                    clocks[d] = Some(o.clock);
                }
                let stamp = Hlc::tick(clocks[d], walls[d], nodes[d]);
                assert!(clocks[d].map_or(true, |c| stamp > c));
                assert!(seen.insert(stamp), "{stamp} was issued twice");
                clocks[d] = Some(stamp);
                sent.push(stamp);
            }
        }
    }

    #[test]
    fn property_ordering_is_a_total_order() {
        let mut rng = StdRng::seed_from_u64(5);
        let v: Vec<Hlc> = (0..60).map(|_| Hlc { wall_ms: rng.gen_range(0..3), counter: rng.gen_range(0..3), node: [rng.gen_range(0..2), 0, 0, 0] }).collect();
        for a in &v {
            for b in &v {
                assert_eq!(a.cmp(b), b.cmp(a).reverse());
                assert_eq!(a == b, a.cmp(b) == std::cmp::Ordering::Equal);
                for c in &v {
                    if a <= b && b <= c {
                        assert!(a <= c);
                    }
                }
            }
        }
    }
}
