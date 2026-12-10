//! Owner-authorized agent switch. The relay envelope authenticates the transport;
//! this signature binds the requested mutation to an approved owner key.

use serde::{Deserialize, Deserializer, Serialize};

use crate::tokens::{
    is_hex_lower, is_session_id, is_target_id, is_token, parse_p256_key, MAX_SAFE_INT,
};
use crate::verify::{verify_der_b64, PinnedKey, TrustStatus, TrustView};

pub const MAX_SWITCH_TTL_MS: u64 = 60_000;
const MAX_CLOCK_SKEW_MS: u64 = 30_000;

fn safe_int<'de, D: Deserializer<'de>>(d: D) -> Result<u64, D::Error> {
    let n = u64::deserialize(d)?;
    if n > MAX_SAFE_INT {
        return Err(serde::de::Error::custom("integer above 2^53-1"));
    }
    Ok(n)
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SignedSwitch {
    pub v: u32,
    pub user_id: String,
    pub device_fp: String,
    pub runner_id: String,
    pub runner_fp: String,
    pub request_id: String,
    pub session: String,
    pub from_profile: String,
    pub from_model: String,
    pub to_profile: String,
    pub to_model: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep_bypass: bool,
    pub nonce: String,
    #[serde(deserialize_with = "safe_int")]
    pub ts_ms: u64,
    #[serde(deserialize_with = "safe_int")]
    pub exp_ms: u64,
    pub alg: String,
    pub sig: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SwitchRefusal {
    Sender,
    Trust,
    Key,
    Target,
    Token,
    Time,
    Signature,
    Version,
}

impl SwitchRefusal {
    pub fn code(self) -> &'static str {
        match self {
            Self::Sender => "sender",
            Self::Trust => "trust",
            Self::Key => "key",
            Self::Target => "target",
            Self::Token => "token",
            Self::Time => "time",
            Self::Signature => "signature",
            Self::Version => "version",
        }
    }
}

fn source_model_token(model: &str) -> bool {
    (1..=128).contains(&model.len())
        && model.trim() == model
        && !model.starts_with('-')
        && model.bytes().all(|b| {
            b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/' | b' ' | b'(' | b')')
        })
}

fn model_token(model: &str) -> bool {
    (1..=64).contains(&model.len())
        && !model.starts_with('-')
        && model
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'/'))
}

pub fn switch_signed_string(s: &SignedSwitch) -> String {
    let base = format!(
        "tmgr-switch:v1:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
        s.user_id,
        s.device_fp,
        s.runner_id,
        s.runner_fp,
        s.request_id,
        s.session,
        s.from_profile,
        s.from_model,
        s.to_profile,
        s.to_model,
        s.nonce,
        s.ts_ms,
        s.exp_ms
    );
    if s.keep_bypass {
        format!("{base}:keep_bypass")
    } else {
        base
    }
}

/// The caller must additionally compare the live session profile/model under its
/// per-session switch lock and deduplicate by request_id before mutating state.
#[allow(clippy::too_many_arguments)]
pub fn verify_switch(
    s: &SignedSwitch,
    key: &PinnedKey,
    trust: &dyn TrustView,
    sender_device: &str,
    sender_fp: &str,
    owner_device: bool,
    runner_id: &str,
    runner_fp: &str,
    now_ms: u64,
) -> Result<(), SwitchRefusal> {
    verify_switch_inner(
        s,
        key,
        trust,
        sender_device,
        sender_fp,
        owner_device,
        runner_id,
        runner_fp,
        now_ms,
        false,
    )
}

/// Only for looking up a previously persisted request by its exact signed
/// content. This must never authorize a new switch after expiry.
#[allow(clippy::too_many_arguments)]
pub fn verify_switch_replay(
    s: &SignedSwitch,
    key: &PinnedKey,
    trust: &dyn TrustView,
    sender_device: &str,
    sender_fp: &str,
    owner_device: bool,
    runner_id: &str,
    runner_fp: &str,
    now_ms: u64,
) -> Result<(), SwitchRefusal> {
    verify_switch_inner(
        s,
        key,
        trust,
        sender_device,
        sender_fp,
        owner_device,
        runner_id,
        runner_fp,
        now_ms,
        true,
    )
}

#[allow(clippy::too_many_arguments)]
fn verify_switch_inner(
    s: &SignedSwitch,
    key: &PinnedKey,
    trust: &dyn TrustView,
    sender_device: &str,
    sender_fp: &str,
    owner_device: bool,
    runner_id: &str,
    runner_fp: &str,
    now_ms: u64,
    replay: bool,
) -> Result<(), SwitchRefusal> {
    if !owner_device
        || key.device_id != sender_device
        || key.device_fp != sender_fp
        || s.device_fp != sender_fp
    {
        return Err(SwitchRefusal::Sender);
    }
    if trust.status(sender_device, sender_fp) != TrustStatus::Trusted {
        return Err(SwitchRefusal::Trust);
    }
    if s.user_id != key.user_id || s.runner_id != runner_id || s.runner_fp != runner_fp {
        return Err(SwitchRefusal::Target);
    }
    if s.v != 1 || s.alg != "es256" {
        return Err(SwitchRefusal::Version);
    }
    if !is_token(&s.user_id)
        || !is_target_id(&s.runner_id)
        || !is_session_id(&s.session)
        || !is_hex_lower(&s.device_fp, 64)
        || !is_hex_lower(&s.runner_fp, 64)
        || !is_hex_lower(&s.request_id, 32)
        || !is_hex_lower(&s.nonce, 32)
        || !matches!(
            s.from_profile.as_str(),
            "claude-code" | "codex" | "opencode" | "agy"
        )
        || !matches!(
            s.to_profile.as_str(),
            "claude-code" | "codex" | "opencode" | "agy"
        )
        || !source_model_token(&s.from_model)
        || !model_token(&s.to_model)
    {
        return Err(SwitchRefusal::Token);
    }
    if s.ts_ms > MAX_SAFE_INT
        || s.exp_ms > MAX_SAFE_INT
        || s.exp_ms <= s.ts_ms
        || s.exp_ms > s.ts_ms.saturating_add(MAX_SWITCH_TTL_MS)
        || s.ts_ms > now_ms.saturating_add(MAX_CLOCK_SKEW_MS)
        || (!replay && now_ms >= s.exp_ms)
    {
        return Err(SwitchRefusal::Time);
    }
    let verifying = parse_p256_key(&key.spawn_pub).ok_or(SwitchRefusal::Key)?;
    verify_der_b64(&verifying, &switch_signed_string(s), &s.sig)
        .map_err(|_| SwitchRefusal::Signature)
}

#[cfg(test)]
mod tests {
    use super::*;
    use base64::Engine;
    use p256::ecdsa::{signature::Signer, Signature, SigningKey};

    struct Trusted;
    impl TrustView for Trusted {
        fn status(&self, _: &str, _: &str) -> TrustStatus {
            TrustStatus::Trusted
        }
    }

    fn fixture() -> (SignedSwitch, PinnedKey, SigningKey) {
        let signing = SigningKey::from_slice(&[9; 32]).unwrap();
        let key = PinnedKey {
            user_id: "u_1".into(),
            device_id: "phone".into(),
            device_fp: "a".repeat(64),
            spawn_pub: signing
                .verifying_key()
                .to_encoded_point(false)
                .as_bytes()
                .to_vec(),
        };
        let mut s = SignedSwitch {
            v: 1,
            user_id: key.user_id.clone(),
            device_fp: key.device_fp.clone(),
            runner_id: "mx_0123456789abcdef".into(),
            runner_fp: "b".repeat(64),
            request_id: "c".repeat(32),
            session: "s_abcdefghij".into(),
            from_profile: "codex".into(),
            from_model: "default".into(),
            to_profile: "claude-code".into(),
            to_model: "sonnet".into(),
            keep_bypass: false,
            nonce: "d".repeat(32),
            ts_ms: 1_000_000,
            exp_ms: 1_060_000,
            alg: "es256".into(),
            sig: String::new(),
        };
        resign(&mut s, &signing);
        (s, key, signing)
    }

    fn resign(s: &mut SignedSwitch, key: &SigningKey) {
        let sig: Signature = key.sign(switch_signed_string(s).as_bytes());
        s.sig = base64::engine::general_purpose::STANDARD.encode(sig.to_der().as_bytes());
    }

    fn check(s: &SignedSwitch, key: &PinnedKey) -> Result<(), SwitchRefusal> {
        verify_switch(
            s,
            key,
            &Trusted,
            "phone",
            &"a".repeat(64),
            true,
            "mx_0123456789abcdef",
            &"b".repeat(64),
            1_000_100,
        )
    }

    #[test]
    fn signed_switch_is_bound_to_target_session_model_and_request() {
        let (s, key, _) = fixture();
        assert_eq!(check(&s, &key), Ok(()));
        for changed in [
            {
                let mut x = s.clone();
                x.session = "s_aaaaaaaaaa".into();
                x
            },
            {
                let mut x = s.clone();
                x.from_model = "other".into();
                x
            },
            {
                let mut x = s.clone();
                x.to_model = "opus".into();
                x
            },
            {
                let mut x = s.clone();
                x.request_id = "e".repeat(32);
                x
            },
        ] {
            assert_eq!(check(&changed, &key), Err(SwitchRefusal::Signature));
        }
        assert_eq!(
            verify_switch(
                &s,
                &key,
                &Trusted,
                "phone",
                &"a".repeat(64),
                false,
                "mx_0123456789abcdef",
                &"b".repeat(64),
                1_000_100
            ),
            Err(SwitchRefusal::Sender)
        );
    }

    #[test]
    fn mobile_and_runner_share_the_same_canonical_string() {
        let (mut s, _, _) = fixture();
        s.user_id = "42".into();
        s.from_profile = "claude-code".into();
        s.from_model = "opus".into();
        s.to_profile = "codex".into();
        s.to_model = "gpt-6.2-astra".into();
        s.ts_ms = 1_800_000_000_000;
        s.exp_ms = 1_800_000_060_000;
        assert_eq!(
            switch_signed_string(&s),
            format!(
                "tmgr-switch:v1:42:{}:mx_0123456789abcdef:{}:{}:s_abcdefghij:claude-code:opus:codex:gpt-6.2-astra:{}:1800000000000:1800000060000",
                "a".repeat(64),
                "b".repeat(64),
                "c".repeat(32),
                "d".repeat(32)
            )
        );
    }

    #[test]
    fn wrong_runner_expiry_and_invalid_model_are_refused() {
        let (mut s, key, signing) = fixture();
        assert_eq!(
            verify_switch(
                &s,
                &key,
                &Trusted,
                "phone",
                &"a".repeat(64),
                true,
                "mx_aaaaaaaaaaaaaaaa",
                &"b".repeat(64),
                1_000_100
            ),
            Err(SwitchRefusal::Target)
        );
        assert_eq!(
            verify_switch(
                &s,
                &key,
                &Trusted,
                "phone",
                &"a".repeat(64),
                true,
                "mx_0123456789abcdef",
                &"b".repeat(64),
                1_060_000
            ),
            Err(SwitchRefusal::Time)
        );
        assert_eq!(
            verify_switch_replay(
                &s,
                &key,
                &Trusted,
                "phone",
                &"a".repeat(64),
                true,
                "mx_0123456789abcdef",
                &"b".repeat(64),
                1_060_000,
            ),
            Ok(())
        );
        for bad in ["bad:model", "-leading-dash", "--flag", &"x".repeat(65)] {
            s.to_model = bad.into();
            resign(&mut s, &signing);
            assert_eq!(check(&s, &key), Err(SwitchRefusal::Token), "model={bad}");
        }
    }

    #[test]
    fn from_model_accepts_display_labels_with_spaces_and_parens() {
        let (mut s, key, signing) = fixture();
        s.from_model = "Gemini 4 Neon (Medium)".into();
        resign(&mut s, &signing);
        assert_eq!(check(&s, &key), Ok(()));
        for bad in [
            "bad:model",
            " leading",
            "trailing ",
            "-leading-dash",
            &"x".repeat(129),
        ] {
            s.from_model = bad.into();
            resign(&mut s, &signing);
            assert_eq!(check(&s, &key), Err(SwitchRefusal::Token), "from={bad}");
        }
    }

    #[test]
    fn keep_bypass_is_cryptographically_bound_and_omitted_when_false() {
        let (mut s, key, signing) = fixture();
        assert!(serde_json::to_value(&s)
            .unwrap()
            .get("keep_bypass")
            .is_none());
        let mut flipped = s.clone();
        flipped.keep_bypass = true;
        assert_eq!(check(&flipped, &key), Err(SwitchRefusal::Signature));

        s.keep_bypass = true;
        resign(&mut s, &signing);
        assert_eq!(check(&s, &key), Ok(()));
        assert!(switch_signed_string(&s).ends_with(":keep_bypass"));
        let mut stripped = s.clone();
        stripped.keep_bypass = false;
        assert_eq!(check(&stripped, &key), Err(SwitchRefusal::Signature));
    }
}
