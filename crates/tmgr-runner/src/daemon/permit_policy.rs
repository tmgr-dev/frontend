use super::permitrelay::{fresh_nonce, load_desktop_policy, write_desktop_policy};
use super::remote_policy::{is_local_control, outside_sessions, parent_of};
use super::*;
use tmgr_ipc::api::{
    PermitPolicyChallenge, PermitPolicyInfo, PermitPolicyPresence, PermitPolicySetReq,
};
use tmgr_spawn_auth::{verify_policy_raise, DesktopPolicy, PolicyRaise};

const REFUSED_CLIENT: &str = "desktop answers are changed only from the tmgr CLI or the desktop";
const REFUSED_SESSION: &str = "desktop answers cannot be changed from inside an agent session";

const REFUSED_UNLINKED: &str =
    "raising Desktop may answer to All needs this runner linked to your account";
const RAISE_HINT: &str = "raising Desktop may answer to All needs Touch ID on this desktop: set up Desktop approvals with Touch ID and approve its key on this runner, or set desktop_may_answer in permit.toml from a terminal";
const CHALLENGE_TTL_MS: u64 = 120_000;
const CHALLENGES_MAX: usize = 8;

static PERMIT_WRITE: Mutex<()> = Mutex::new(());

fn local_outside(
    client: &str,
    peer_pid: Option<i32>,
    roots: &HashSet<i32>,
    parent: impl Fn(i32) -> Option<i32>,
) -> Result<(), ApiErr> {
    if !is_local_control(client) {
        return Err(api(ErrorCode::Forbidden, REFUSED_CLIENT));
    }
    match peer_pid {
        Some(pid) if outside_sessions(pid, roots, parent) => Ok(()),
        _ => Err(api(ErrorCode::Forbidden, REFUSED_SESSION)),
    }
}

pub(super) fn local_interactive(req: &RunCreateReq) -> bool {
    req.origin.is_none() && req.start_key.is_none() && !req.unattended && req.clones.is_empty()
}

impl Runner {
    pub(super) fn permit_policy(&self, client: &str) -> Result<Value, ApiErr> {
        if !is_local_control(client) {
            return Err(api(ErrorCode::Forbidden, REFUSED_CLIENT));
        }
        Ok(to_json(&self.permit_policy_info()))
    }

    pub(super) fn permit_policy_set(
        &self,
        client: &str,
        peer_pid: Option<i32>,
        p: &Value,
    ) -> Result<Value, ApiErr> {
        self.permit_policy_set_with(client, peer_pid, &self.session_roots(), parent_of, p)
    }

    pub(super) fn permit_policy_challenge(
        &self,
        client: &str,
        peer_pid: Option<i32>,
    ) -> Result<Value, ApiErr> {
        self.permit_policy_challenge_with(client, peer_pid, &self.session_roots(), parent_of)
    }

    pub(super) fn permit_policy_challenge_with(
        &self,
        client: &str,
        peer_pid: Option<i32>,
        roots: &HashSet<i32>,
        parent: impl Fn(i32) -> Option<i32>,
    ) -> Result<Value, ApiErr> {
        local_outside(client, peer_pid, roots, parent)?;
        let Some((_, ids)) = self.permit_ids() else {
            return Err(api(ErrorCode::Forbidden, REFUSED_UNLINKED));
        };
        let nonce = fresh_nonce().ok_or_else(|| api(ErrorCode::Internal, "no random source"))?;
        let now = now_ms();
        let mut held = lock(&self.permit_relay.policy_nonces);
        held.retain(|(_, exp)| *exp > now);
        if held.len() >= CHALLENGES_MAX {
            held.remove(0);
        }
        held.push((nonce.clone(), now + CHALLENGE_TTL_MS));
        Ok(to_json(&PermitPolicyChallenge {
            user_id: ids.user_id,
            runner_id: ids.runner_id,
            runner_fp: ids.runner_fp,
            nonce,
        }))
    }

    fn check_raise(&self, proof: Option<&PermitPolicyPresence>) -> Result<(), ApiErr> {
        let refuse = |m: String| api(ErrorCode::Forbidden, m);
        let proof = proof.ok_or_else(|| refuse(RAISE_HINT.into()))?;
        let fresh = {
            let mut held = lock(&self.permit_relay.policy_nonces);
            let hit = held.iter().position(|(n, _)| *n == proof.nonce);
            hit.is_some_and(|i| held.remove(i).1 > now_ms())
        };
        if !fresh {
            return Err(refuse(
                "the Touch ID request expired or was already used; try again".into(),
            ));
        }
        let (auth, ids) = self
            .permit_ids()
            .ok_or_else(|| refuse(REFUSED_UNLINKED.into()))?;
        let key = auth
            .presence_key(&proof.device_fp)
            .ok()
            .flatten()
            .ok_or_else(|| refuse(RAISE_HINT.into()))?;
        let raise = PolicyRaise {
            user_id: &ids.user_id,
            runner_id: &ids.runner_id,
            runner_fp: &ids.runner_fp,
            nonce: &proof.nonce,
            policy: DesktopPolicy::All,
        };
        verify_policy_raise(&raise, &key, &auth.trust_view(), &proof.sig)
            .map_err(|e| refuse(format!("the Touch ID proof was refused ({})", e.code())))
    }

    pub(super) fn permit_policy_set_with(
        &self,
        client: &str,
        peer_pid: Option<i32>,
        roots: &HashSet<i32>,
        parent: impl Fn(i32) -> Option<i32>,
        p: &Value,
    ) -> Result<Value, ApiErr> {
        local_outside(client, peer_pid, roots, parent)?;
        let PermitPolicySetReq { desktop, presence } = params(p)?;
        let policy: DesktopPolicy = desktop.parse().map_err(|_| {
            api(
                ErrorCode::InvalidParams,
                "desktop must be none, safe, presence or all",
            )
        })?;
        let _one_writer = lock(&PERMIT_WRITE);
        if policy == DesktopPolicy::All && self.desktop_policy() != DesktopPolicy::All {
            self.check_raise(presence.as_ref())?;
        }
        write_desktop_policy(&self.cfg.dir, policy).map_err(|e| {
            api(
                ErrorCode::Internal,
                format!("permit.toml cannot be written: {e}"),
            )
        })?;
        self.permit_apply_desktop(policy);
        log(&format!(
            "permit: desktop answers set to {} from {client}",
            policy.as_str()
        ));
        Ok(to_json(&self.permit_policy_info()))
    }

    fn permit_policy_info(&self) -> PermitPolicyInfo {
        let (policy, warning) = load_desktop_policy(&self.cfg.dir);
        PermitPolicyInfo {
            desktop: policy.as_str().to_string(),
            warning,
        }
    }

    pub(super) fn desktop_privileged_run(
        &self,
        client: &str,
        peer_pid: Option<i32>,
        req: &RunCreateReq,
    ) -> bool {
        self.desktop_privileged_run_with(client, peer_pid, req, &self.session_roots(), parent_of)
    }

    fn desktop_privileged_run_with(
        &self,
        client: &str,
        peer_pid: Option<i32>,
        req: &RunCreateReq,
        roots: &HashSet<i32>,
        parent: impl Fn(i32) -> Option<i32>,
    ) -> bool {
        client == CLIENT_DESKTOP
            && !req.manager
            && local_interactive(req)
            && self.desktop_policy() == DesktopPolicy::All
            && peer_pid.is_some_and(|pid| outside_sessions(pid, roots, parent))
    }
}

#[cfg(test)]
mod tests {
    use super::super::manager::tests::runner_with;
    use super::*;
    use serde_json::json;
    use std::collections::HashMap;
    use std::os::unix::fs::PermissionsExt;

    fn env() -> (tempfile::TempDir, Arc<Runner>) {
        let t = tempfile::Builder::new()
            .prefix("pp")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner_with(t.path(), None);
        std::fs::create_dir_all(&rt.cfg.dir).unwrap();
        std::fs::set_permissions(&rt.cfg.dir, std::fs::Permissions::from_mode(0o700)).unwrap();
        (t, rt)
    }

    fn tree() -> impl Fn(i32) -> Option<i32> {
        let m: HashMap<i32, i32> = [(500, 400), (400, 300), (300, 1)].into();
        move |p| m.get(&p).copied()
    }

    fn set(
        rt: &Runner,
        client: &str,
        pid: Option<i32>,
        roots: &[i32],
        v: &str,
    ) -> Result<Value, ApiErr> {
        let roots: HashSet<i32> = roots.iter().copied().collect();
        rt.permit_policy_set_with(client, pid, &roots, tree(), &json!({ "desktop": v }))
    }

    fn raise_by_file(rt: &Runner) {
        write_desktop_policy(&rt.cfg.dir, DesktopPolicy::All).unwrap();
        rt.permit_apply_desktop(DesktopPolicy::All);
    }

    fn privileged(
        rt: &Runner,
        client: &str,
        pid: Option<i32>,
        roots: &[i32],
        req: &RunCreateReq,
    ) -> bool {
        let roots: HashSet<i32> = roots.iter().copied().collect();
        rt.desktop_privileged_run_with(client, pid, req, &roots, tree())
    }

    fn req() -> RunCreateReq {
        serde_json::from_value(
            json!({"profile": "claude-code", "cwd": "/w", "cols": 80, "rows": 24}),
        )
        .unwrap()
    }

    #[test]
    fn only_a_local_client_outside_sessions_changes_desktop_answers() {
        let (_t, rt) = env();
        for (client, pid, roots) in [
            (CLIENT_WORKER, Some(500), vec![]),
            ("mobile", Some(500), vec![]),
            (CLIENT_DESKTOP, None, vec![]),
            (CLIENT_CLI, Some(500), vec![400]),
            (CLIENT_DESKTOP, Some(999), vec![]),
        ] {
            let e = set(&rt, client, pid, &roots, "all").unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{client} {pid:?}");
            assert_eq!(rt.desktop_policy(), DesktopPolicy::Presence);
        }
        assert_eq!(
            rt.permit_policy(CLIENT_WORKER).unwrap_err().code,
            ErrorCode::Forbidden
        );
        let e = set(&rt, CLIENT_DESKTOP, Some(500), &[], "All the things").unwrap_err();
        assert_eq!(e.code, ErrorCode::InvalidParams);
        for client in [CLIENT_DESKTOP, CLIENT_CLI] {
            let e = set(&rt, client, Some(500), &[], "all").unwrap_err();
            assert_eq!(e.code, ErrorCode::Forbidden, "{client}");
            assert!(e.msg.contains("Touch ID"), "{}", e.msg);
            assert_eq!(rt.desktop_policy(), DesktopPolicy::Presence);
        }
        raise_by_file(&rt);
        for (client, v) in [
            (CLIENT_DESKTOP, "all"),
            (CLIENT_CLI, "none"),
            (CLIENT_DESKTOP, "safe"),
        ] {
            let got = set(&rt, client, Some(500), &[777], v).unwrap();
            assert_eq!(got["desktop"], v);
            assert_eq!(rt.permit_policy(client).unwrap()["desktop"], v);
        }
    }

    #[test]
    fn privileged_desktop_runs_need_all_a_plain_run_and_a_peer_outside_sessions() {
        let (_t, rt) = env();
        let plain = req();
        for v in ["none", "safe", "presence"] {
            set(&rt, CLIENT_CLI, Some(500), &[], v).unwrap();
            assert!(
                !privileged(&rt, CLIENT_DESKTOP, Some(500), &[], &plain),
                "{v}"
            );
        }
        raise_by_file(&rt);
        assert!(privileged(&rt, CLIENT_DESKTOP, Some(500), &[], &plain));
        assert!(!privileged(&rt, CLIENT_DESKTOP, Some(500), &[400], &plain));
        assert!(!privileged(&rt, CLIENT_DESKTOP, None, &[], &plain));
        assert!(!privileged(&rt, CLIENT_WORKER, Some(500), &[], &plain));
        assert!(!privileged(&rt, CLIENT_CLI, Some(500), &[], &plain));
        let variants: [fn(&mut RunCreateReq); 4] = [
            |r| r.manager = true,
            |r| r.unattended = true,
            |r| r.start_key = Some("k".into()),
            |r| {
                r.clones = vec![tmgr_ipc::api::CloneSpec {
                    name: "b".into(),
                    clone_of: "s".into(),
                }]
            },
        ];
        for change in variants {
            let mut r = plain.clone();
            change(&mut r);
            assert!(
                !privileged(&rt, CLIENT_DESKTOP, Some(500), &[], &r),
                "{r:?}"
            );
        }
    }
}
