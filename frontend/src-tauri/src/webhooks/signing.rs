use hmac::{Hmac, Mac};
use sha2::Sha256;

type HmacSha256 = Hmac<Sha256>;

/// Signs `"{timestamp}.{body}"` with HMAC-SHA256 keyed by the webhook's secret,
/// following the GitHub/Stripe convention. Receivers should recompute this over
/// the raw request body and compare against the `X-Skjald-Signature` header,
/// and reject requests whose `X-Skjald-Timestamp` is too far from "now" (replay
/// mitigation) — both documented for webhook consumers.
pub fn sign_payload(secret: &str, timestamp: i64, body: &str) -> String {
    let signed_string = format!("{}.{}", timestamp, body);
    let mut mac =
        HmacSha256::new_from_slice(secret.as_bytes()).expect("HMAC accepts a key of any size");
    mac.update(signed_string.as_bytes());
    format!("sha256={}", hex::encode(mac.finalize().into_bytes()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_independently_computed_hmac_sha256_vector() {
        // HMAC-SHA256(key="secret", msg="1700000000.hello"), computed
        // independently via .NET's HMACSHA256 to cross-check this
        // implementation against a second library.
        let sig = sign_payload("secret", 1700000000, "hello");
        assert_eq!(
            sig,
            "sha256=47b1df0ab12338b2685470b0d2b37033add7c3b2bc8172f313e77413f1bb78c8"
        );
    }

    #[test]
    fn has_expected_shape() {
        let sig = sign_payload("my-secret", 1700000000, r#"{"a":1}"#);
        assert!(sig.starts_with("sha256="));
        assert_eq!(sig.len(), "sha256=".len() + 64);
        assert!(sig["sha256=".len()..]
            .chars()
            .all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn differs_when_body_changes() {
        let a = sign_payload("secret", 1700000000, "hello");
        let b = sign_payload("secret", 1700000000, "hello!");
        assert_ne!(a, b);
    }

    #[test]
    fn differs_when_timestamp_changes() {
        let a = sign_payload("secret", 1700000000, "hello");
        let b = sign_payload("secret", 1700000001, "hello");
        assert_ne!(a, b);
    }

    #[test]
    fn differs_when_secret_changes() {
        let a = sign_payload("secret-a", 1700000000, "hello");
        let b = sign_payload("secret-b", 1700000000, "hello");
        assert_ne!(a, b);
    }

    #[test]
    fn is_deterministic() {
        let a = sign_payload("secret", 1700000000, "hello");
        let b = sign_payload("secret", 1700000000, "hello");
        assert_eq!(a, b);
    }
}
