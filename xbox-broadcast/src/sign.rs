// Copyright (C) rtm516, Tim203, Pierpaolo Coletta, Marc Simon, Kas-tle (https://github.com/MCXboxBroadcast/Broadcaster)
// Copyright (C) MinecraftAuth authors (https://github.com/RaphiMC/MinecraftAuth, LGPL-3.0): RaphiMC, RK_01, 3arthqu4ke, dima_dencep, Kas-tle, Joshua Castle
// Copyright (C) 2026 Perforizon contributors
// SPDX-License-Identifier: GPL-3.0-only
// Derived from MCXboxBroadcast commit b8f1c3bc7290c8c5bdf4ba6b203af40db46ffa8d. See README.md.
//! Xbox "proof of possession" request signing (ES256, P1363 signatures).
//! Ported from MinecraftAuth `SignedXblPostRequest` (RaphiMC, LGPL-3.0, GPL-3.0 compatible).
//! Copyright (C) 2022-2026 RK_01/RaphiMC and contributors.
//! Part of perforizon-xbox-broadcast, GPL-3.0-only.

use crate::http::Request;
use base64::{
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
    Engine,
};
use p256::ecdsa::{signature::Signer, Signature, SigningKey};
use serde_json::{json, Value};

pub fn windows_timestamp(unix_secs: i64) -> u64 {
    ((unix_secs + 11_644_473_600) as u64) * 10_000_000
}

pub fn signature_header(
    key: &SigningKey,
    method: &str,
    path_and_query: &str,
    auth: &str,
    body: &[u8],
    ts: u64,
) -> String {
    let mut m = Vec::new();
    m.extend_from_slice(&1i32.to_be_bytes());
    m.push(0);
    m.extend_from_slice(&ts.to_be_bytes());
    m.push(0);
    m.extend_from_slice(method.as_bytes());
    m.push(0);
    m.extend_from_slice(path_and_query.as_bytes());
    m.push(0);
    m.extend_from_slice(auth.as_bytes());
    m.push(0);
    m.extend_from_slice(body);
    m.push(0);
    let sig: Signature = key.sign(&m);
    let mut out = Vec::new();
    out.extend_from_slice(&1i32.to_be_bytes());
    out.extend_from_slice(&ts.to_be_bytes());
    out.extend_from_slice(&sig.to_bytes());
    STANDARD.encode(out)
}

/// Adds the `Signature` header; call after the body and Authorization are final.
pub fn sign_request(req: Request, key: &SigningKey, unix_secs: i64) -> Request {
    let sig = signature_header(
        key,
        req.method,
        &req.path_and_query(),
        req.get_header("Authorization").unwrap_or(""),
        &req.body,
        windows_timestamp(unix_secs),
    );
    req.header("Signature", sig)
}

pub fn proof_key(key: &SigningKey) -> Value {
    let pt = key.verifying_key().to_encoded_point(false);
    json!({
        "kty": "EC", "alg": "ES256", "crv": "P-256", "use": "sig",
        "x": URL_SAFE_NO_PAD.encode(pt.x().expect("x")),
        "y": URL_SAFE_NO_PAD.encode(pt.y().expect("y")),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::{signature::Verifier, VerifyingKey};

    fn key() -> SigningKey {
        SigningKey::from_slice(&[7u8; 32]).unwrap()
    }

    #[test]
    fn header_layout_and_signature_verifies() {
        let k = key();
        let ts = windows_timestamp(1_700_000_000);
        let h = signature_header(&k, "POST", "/authorize", "", b"{\"a\":1}", ts);
        let raw = STANDARD.decode(h).unwrap();
        assert_eq!(raw.len(), 4 + 8 + 64);
        assert_eq!(&raw[..4], &[0, 0, 0, 1]);
        assert_eq!(u64::from_be_bytes(raw[4..12].try_into().unwrap()), ts);
        // Rebuild the signed message independently and verify.
        let mut m = vec![0, 0, 0, 1, 0];
        m.extend_from_slice(&ts.to_be_bytes());
        m.extend_from_slice(b"\0POST\0/authorize\0\0{\"a\":1}\0");
        let sig = Signature::from_slice(&raw[12..]).unwrap();
        VerifyingKey::from(&k).verify(&m, &sig).unwrap();
    }

    #[test]
    fn windows_epoch_conversion() {
        assert_eq!(windows_timestamp(0), 116_444_736_000_000_000);
    }

    #[test]
    fn proof_key_is_p256_jwk_with_32_byte_coords() {
        let j = proof_key(&key());
        assert_eq!(j["crv"], "P-256");
        for c in ["x", "y"] {
            assert_eq!(
                URL_SAFE_NO_PAD
                    .decode(j[c].as_str().unwrap())
                    .unwrap()
                    .len(),
                32
            );
        }
    }

    #[test]
    fn sign_request_uses_request_fields() {
        let r = Request::post("https://sisu.xboxlive.com/authorize").json(&json!({"x": 1}));
        let r = sign_request(r, &key(), 1_700_000_000);
        assert!(r.get_header("Signature").is_some());
    }
}
