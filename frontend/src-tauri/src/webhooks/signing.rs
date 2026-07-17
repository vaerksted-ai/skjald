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
