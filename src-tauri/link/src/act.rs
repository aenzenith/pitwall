//! What an act's signature covers. The phone's Keystore act key (P-256, biometric on every use)
//! signs these bytes with ECDSA/SHA-256; the Mac verifies them with the key it stored at pairing.
//! The connection's handshake hash and the request's id are in them, so a signature is good for
//! one request on one connection only.

use serde_json::Value;

/// The bytes of request `id`, verb `verb` with `args`, from `device` on the connection whose
/// handshake hash is `hash`.
pub fn act_bytes(device: &str, hash: &[u8; 32], id: u64, verb: &str, args: &Value) -> Vec<u8> {
    format!("pitwall-act/1\n{device}\n{}\n{id}\n{verb}\n{}", crate::hex(hash), canonical(args)).into_bytes()
}

/// `value` as compact JSON with every object's keys in order, however it was built: both ends
/// write the same bytes for the same value.
pub fn canonical(value: &Value) -> String {
    let mut out = String::new();
    write(value, &mut out);
    out
}

fn write(value: &Value, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut keys: Vec<&String> = map.keys().collect();
            keys.sort();
            out.push('{');
            for (at, key) in keys.into_iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                out.push_str(&serde_json::to_string(key).unwrap_or_default());
                out.push(':');
                write(&map[key], out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            for (at, item) in items.iter().enumerate() {
                if at > 0 {
                    out.push(',');
                }
                write(item, out);
            }
            out.push(']');
        }
        other => out.push_str(&serde_json::to_string(other).unwrap_or_default()),
    }
}

/// Whether `signature` (DER) is the act key `key`'s (SubjectPublicKeyInfo DER, as Android's
/// Keystore gives it) over `bytes`.
pub fn verify(key: &[u8], bytes: &[u8], signature: &[u8]) -> bool {
    use p256::ecdsa::signature::Verifier;
    use p256::ecdsa::{Signature, VerifyingKey};
    use p256::pkcs8::DecodePublicKey;
    let Ok(key) = VerifyingKey::from_public_key_der(key) else {
        return false;
    };
    let Ok(signature) = Signature::from_der(signature) else {
        return false;
    };
    // A high-S signature is as good as its low-S twin; take either, as Android may give either.
    let signature = signature.normalize_s().unwrap_or(signature);
    key.verify(bytes, &signature).is_ok()
}

/// Whether `key` is a P-256 public key in SubjectPublicKeyInfo DER.
pub fn key_ok(key: &[u8]) -> bool {
    use p256::pkcs8::DecodePublicKey;
    p256::ecdsa::VerifyingKey::from_public_key_der(key).is_ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::{Signature, SigningKey};
    use p256::pkcs8::EncodePublicKey;
    use serde_json::json;

    #[test]
    fn canonical_sorts_keys_at_every_depth() {
        let value = json!({"b": 1, "a": {"d": [3, {"z": 1, "y": 2}], "c": "x"}});
        assert_eq!(canonical(&value), r#"{"a":{"c":"x","d":[3,{"y":2,"z":1}]},"b":1}"#);
    }

    #[test]
    fn a_signature_holds_for_its_own_request_only() {
        let signing = SigningKey::from_slice(&[7u8; 32]).unwrap();
        let public = signing.verifying_key().to_public_key_der().unwrap();
        let hash = [9u8; 32];
        let bytes = act_bytes("dev1", &hash, 4, "server.start", &json!({"project": "p1"}));
        let signature: Signature = signing.sign(&bytes);
        let der = signature.to_der();
        assert!(verify(public.as_bytes(), &bytes, der.as_bytes()));
        // Another id, verb, argument, connection or device: refused.
        for other in [
            act_bytes("dev1", &hash, 5, "server.start", &json!({"project": "p1"})),
            act_bytes("dev1", &hash, 4, "server.stop", &json!({"project": "p1"})),
            act_bytes("dev1", &hash, 4, "server.start", &json!({"project": "p2"})),
            act_bytes("dev1", &[8u8; 32], 4, "server.start", &json!({"project": "p1"})),
            act_bytes("dev2", &hash, 4, "server.start", &json!({"project": "p1"})),
        ] {
            assert!(!verify(public.as_bytes(), &other, der.as_bytes()));
        }
        assert!(!verify(b"not a key", &bytes, der.as_bytes()));
        assert!(!verify(public.as_bytes(), &bytes, b"not a signature"));
    }
}
