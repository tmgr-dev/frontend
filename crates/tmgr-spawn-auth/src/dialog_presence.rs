use crate::tokens::{
    is_hex_lower, is_session_id, is_target_id, is_token, parse_p256_key, MAX_SAFE_INT,
};
use crate::verify::{verify_der_b64, PinnedKey, TrustStatus, TrustView};
use std::fmt;

pub const DIALOG_PRESENCE_DOMAIN: &str = "tmgr-dialog-presence:v1";
pub const MAX_DIALOG_PRESENCE_TTL_MS: u64 = 120_000;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialogPresenceRecord {
    pub user_id: String,
    pub runner_id: String,
    pub runner_fp: String,
    pub session: String,
    pub dialog_id: String,
    pub option: u8,
    pub nonce: String,
    pub exp_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DialogPresenceRefusal {
    UnknownKey,
    SenderMismatch,
    NotTrusted,
    BadToken,
    BadTtl,
    Expired,
    BadSig,
}

impl fmt::Display for DialogPresenceRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            DialogPresenceRefusal::UnknownKey => "no approved Touch ID key for this desktop",
            DialogPresenceRefusal::SenderMismatch => {
                "the Touch ID signature is from another device"
            }
            DialogPresenceRefusal::NotTrusted => "the signing desktop is not trusted",
            DialogPresenceRefusal::BadToken => "the Touch ID confirmation has an invalid format",
            DialogPresenceRefusal::BadTtl => "the Touch ID confirmation lifetime is invalid",
            DialogPresenceRefusal::Expired => "the Touch ID confirmation expired; answer again",
            DialogPresenceRefusal::BadSig => {
                "the Touch ID confirmation does not match this prompt; answer again"
            }
        })
    }
}

impl std::error::Error for DialogPresenceRefusal {}

pub fn is_dialog_id(s: &str) -> bool {
    is_hex_lower(s, 16)
}

pub fn is_dialog_nonce(s: &str) -> bool {
    is_hex_lower(s, 32)
}

fn record_ok(r: &DialogPresenceRecord) -> bool {
    is_token(&r.user_id)
        && is_target_id(&r.runner_id)
        && is_hex_lower(&r.runner_fp, 64)
        && is_session_id(&r.session)
        && is_dialog_id(&r.dialog_id)
        && is_dialog_nonce(&r.nonce)
        && r.exp_ms <= MAX_SAFE_INT
}

/// None when any field has an invalid format, so no field can smuggle a `:`.
pub fn dialog_presence_signed_string(r: &DialogPresenceRecord, device_fp: &str) -> Option<String> {
    if !record_ok(r) || !is_hex_lower(device_fp, 64) {
        return None;
    }
    Some(format!(
        "{DIALOG_PRESENCE_DOMAIN}:{}:{device_fp}:{}:{}:{}:{}:{}:{}:{}",
        r.user_id, r.runner_id, r.runner_fp, r.session, r.dialog_id, r.option, r.nonce, r.exp_ms
    ))
}

/// `record` is the runner's own live record (current nonce, requested option); `key` is the approved
/// presence key pinned for `device_fp`; `sender_fp` is the relay-authenticated sender when known.
/// The caller burns the nonce only after the answer is delivered.
pub fn verify_dialog_presence(
    record: &DialogPresenceRecord,
    device_fp: &str,
    sig_b64: &str,
    key: Option<&PinnedKey>,
    sender_fp: Option<&str>,
    trust: &dyn TrustView,
    now_ms: u64,
) -> Result<(), DialogPresenceRefusal> {
    let key = key.ok_or(DialogPresenceRefusal::UnknownKey)?;
    if key.device_fp != device_fp || sender_fp.is_some_and(|s| s != device_fp) {
        return Err(DialogPresenceRefusal::SenderMismatch);
    }
    if key.user_id != record.user_id {
        return Err(DialogPresenceRefusal::SenderMismatch);
    }
    if trust.status(&key.device_id, &key.device_fp) != TrustStatus::Trusted {
        return Err(DialogPresenceRefusal::NotTrusted);
    }
    let message =
        dialog_presence_signed_string(record, device_fp).ok_or(DialogPresenceRefusal::BadToken)?;
    if record.exp_ms > now_ms.saturating_add(MAX_DIALOG_PRESENCE_TTL_MS) {
        return Err(DialogPresenceRefusal::BadTtl);
    }
    let verifying = parse_p256_key(&key.spawn_pub).ok_or(DialogPresenceRefusal::UnknownKey)?;
    verify_der_b64(&verifying, &message, sig_b64).map_err(|_| DialogPresenceRefusal::BadSig)?;
    if now_ms > record.exp_ms {
        return Err(DialogPresenceRefusal::Expired);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tokens::b64_encode;
    use p256::ecdsa::signature::Signer;
    use p256::ecdsa::{Signature, SigningKey};

    struct Trust(TrustStatus);
    impl TrustView for Trust {
        fn status(&self, _: &str, _: &str) -> TrustStatus {
            self.0
        }
    }
    const T: Trust = Trust(TrustStatus::Trusted);
    const NOW: u64 = 1_000_000;

    fn sk(b: u8) -> SigningKey {
        SigningKey::from_slice(&[b; 32]).unwrap()
    }

    fn fp() -> String {
        "d".repeat(64)
    }

    fn key_of(b: u8, fp: &str) -> PinnedKey {
        PinnedKey {
            user_id: "42".into(),
            device_id: "dev-1".into(),
            device_fp: fp.into(),
            spawn_pub: sk(b)
                .verifying_key()
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
        }
    }

    fn record() -> DialogPresenceRecord {
        DialogPresenceRecord {
            user_id: "42".into(),
            runner_id: "mx_00aa".into(),
            runner_fp: "f".repeat(64),
            session: "s_abcdefghij".into(),
            dialog_id: "0123456789abcdef".into(),
            option: 0,
            nonce: "ab".repeat(16),
            exp_ms: NOW + 60_000,
        }
    }

    fn sign(r: &DialogPresenceRecord, b: u8, fp: &str) -> String {
        let msg = dialog_presence_signed_string(r, fp).unwrap();
        let sig: Signature = sk(b).sign(msg.as_bytes());
        b64_encode(sig.to_der().as_bytes())
    }

    fn check(
        signed_for: &DialogPresenceRecord,
        live: &DialogPresenceRecord,
    ) -> Result<(), DialogPresenceRefusal> {
        let sig = sign(signed_for, 3, &fp());
        verify_dialog_presence(live, &fp(), &sig, Some(&key_of(3, &fp())), None, &T, NOW)
    }

    #[test]
    fn the_signed_string_has_the_documented_layout() {
        assert_eq!(
            dialog_presence_signed_string(&record(), &fp()).unwrap(),
            format!(
                "tmgr-dialog-presence:v1:42:{}:mx_00aa:{}:s_abcdefghij:0123456789abcdef:0:{}:{}",
                fp(),
                "f".repeat(64),
                "ab".repeat(16),
                NOW + 60_000
            )
        );
    }

    #[test]
    fn a_valid_confirmation_is_accepted() {
        assert_eq!(check(&record(), &record()), Ok(()));
        let sig = sign(&record(), 3, &fp());
        let via_relay = verify_dialog_presence(
            &record(),
            &fp(),
            &sig,
            Some(&key_of(3, &fp())),
            Some(&fp()),
            &T,
            NOW,
        );
        assert_eq!(via_relay, Ok(()));
    }

    #[test]
    fn no_approved_key_is_refused() {
        let sig = sign(&record(), 3, &fp());
        assert_eq!(
            verify_dialog_presence(&record(), &fp(), &sig, None, None, &T, NOW),
            Err(DialogPresenceRefusal::UnknownKey)
        );
    }

    #[test]
    fn a_foreign_device_or_key_is_refused() {
        let other = "e".repeat(64);
        let sig = sign(&record(), 4, &other);
        assert_eq!(
            verify_dialog_presence(
                &record(),
                &other,
                &sig,
                Some(&key_of(3, &fp())),
                None,
                &T,
                NOW
            ),
            Err(DialogPresenceRefusal::SenderMismatch)
        );
        let sig = sign(&record(), 3, &fp());
        assert_eq!(
            verify_dialog_presence(
                &record(),
                &fp(),
                &sig,
                Some(&key_of(3, &fp())),
                Some(&other),
                &T,
                NOW
            ),
            Err(DialogPresenceRefusal::SenderMismatch)
        );
        let sig = sign(&record(), 4, &fp());
        assert_eq!(
            verify_dialog_presence(
                &record(),
                &fp(),
                &sig,
                Some(&key_of(3, &fp())),
                None,
                &T,
                NOW
            ),
            Err(DialogPresenceRefusal::BadSig)
        );
        let mut k = key_of(3, &fp());
        k.user_id = "43".into();
        let sig = sign(&record(), 3, &fp());
        assert_eq!(
            verify_dialog_presence(&record(), &fp(), &sig, Some(&k), None, &T, NOW),
            Err(DialogPresenceRefusal::SenderMismatch)
        );
    }

    #[test]
    fn an_untrusted_device_is_refused() {
        let sig = sign(&record(), 3, &fp());
        for st in [
            TrustStatus::NotTrusted,
            TrustStatus::Revoked,
            TrustStatus::Unknown,
        ] {
            assert_eq!(
                verify_dialog_presence(
                    &record(),
                    &fp(),
                    &sig,
                    Some(&key_of(3, &fp())),
                    None,
                    &Trust(st),
                    NOW
                ),
                Err(DialogPresenceRefusal::NotTrusted)
            );
        }
    }

    #[test]
    fn an_expired_confirmation_is_refused() {
        let mut r = record();
        r.exp_ms = NOW - 1;
        assert_eq!(check(&r, &r), Err(DialogPresenceRefusal::Expired));
        r.exp_ms = NOW + MAX_DIALOG_PRESENCE_TTL_MS + 1;
        assert_eq!(check(&r, &r), Err(DialogPresenceRefusal::BadTtl));
    }

    #[test]
    fn a_confirmation_for_another_option_dialog_nonce_session_or_runner_is_refused() {
        let edits: Vec<Box<dyn Fn(&mut DialogPresenceRecord)>> = vec![
            Box::new(|r| r.option = 1),
            Box::new(|r| r.dialog_id = "fedcba9876543210".into()),
            Box::new(|r| r.nonce = "cd".repeat(16)),
            Box::new(|r| r.session = "s_zzzzzzzzzz".into()),
            Box::new(|r| r.runner_id = "mx_00bb".into()),
            Box::new(|r| r.runner_fp = "e".repeat(64)),
            Box::new(|r| r.exp_ms -= 1),
        ];
        for edit in edits {
            let mut live = record();
            edit(&mut live);
            assert_eq!(check(&record(), &live), Err(DialogPresenceRefusal::BadSig));
        }
    }

    #[test]
    fn a_field_with_a_colon_or_bad_format_never_builds_a_string() {
        let edits: Vec<Box<dyn Fn(&mut DialogPresenceRecord)>> = vec![
            Box::new(|r| r.user_id = "4:2".into()),
            Box::new(|r| r.runner_id = "mx_00aa:x".into()),
            Box::new(|r| r.session = "s_abc:efghij".into()),
            Box::new(|r| r.dialog_id = "0123456789abcde:".into()),
            Box::new(|r| r.nonce = "AB".repeat(16)),
            Box::new(|r| r.exp_ms = MAX_SAFE_INT + 1),
        ];
        for edit in edits {
            let mut r = record();
            edit(&mut r);
            assert_eq!(dialog_presence_signed_string(&r, &fp()), None);
        }
        assert_eq!(dialog_presence_signed_string(&record(), "d:d"), None);
        let sig = sign(&record(), 3, &fp());
        let mut bad = record();
        bad.nonce = "x".into();
        assert_eq!(
            verify_dialog_presence(&bad, &fp(), &sig, Some(&key_of(3, &fp())), None, &T, NOW),
            Err(DialogPresenceRefusal::BadToken)
        );
    }

    #[test]
    fn garbage_signatures_are_refused() {
        for sig in ["", "not base64", &"A".repeat(4096)] {
            assert_eq!(
                verify_dialog_presence(
                    &record(),
                    &fp(),
                    sig,
                    Some(&key_of(3, &fp())),
                    None,
                    &T,
                    NOW
                ),
                Err(DialogPresenceRefusal::BadSig)
            );
        }
    }
}
