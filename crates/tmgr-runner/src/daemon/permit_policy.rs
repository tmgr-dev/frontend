use super::permitrelay::{load_desktop_policy, write_desktop_policy};
use super::remote_policy::{is_local_control, outside_sessions, parent_of};
use super::*;
use tmgr_ipc::api::{PermitPolicyInfo, PermitPolicySetReq};
use tmgr_spawn_auth::DesktopPolicy;

const REFUSED_CLIENT: &str = "desktop answers are changed only from the tmgr CLI or the desktop";
const REFUSED_SESSION: &str = "desktop answers cannot be changed from inside an agent session";

static PERMIT_WRITE: Mutex<()> = Mutex::new(());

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

    fn permit_policy_set_with(
        &self,
        client: &str,
        peer_pid: Option<i32>,
        roots: &HashSet<i32>,
        parent: impl Fn(i32) -> Option<i32>,
        p: &Value,
    ) -> Result<Value, ApiErr> {
        if !is_local_control(client) {
            return Err(api(ErrorCode::Forbidden, REFUSED_CLIENT));
        }
        let Some(pid) = peer_pid else {
            return Err(api(ErrorCode::Forbidden, REFUSED_SESSION));
        };
        if !outside_sessions(pid, roots, parent) {
            return Err(api(ErrorCode::Forbidden, REFUSED_SESSION));
        }
        let PermitPolicySetReq { desktop } = params(p)?;
        let policy: DesktopPolicy = desktop.parse().map_err(|_| {
            api(
                ErrorCode::InvalidParams,
                "desktop must be none, safe, presence or all",
            )
        })?;
        let _one_writer = lock(&PERMIT_WRITE);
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

    pub(super) fn desktop_cards_run(
        &self,
        client: &str,
        peer_pid: Option<i32>,
        req: &RunCreateReq,
    ) -> bool {
        desktop_cards_run_with(client, peer_pid, req, &self.session_roots(), parent_of)
    }
}

fn desktop_cards_run_with(
    client: &str,
    peer_pid: Option<i32>,
    req: &RunCreateReq,
    roots: &HashSet<i32>,
    parent: impl Fn(i32) -> Option<i32>,
) -> bool {
    client == CLIENT_DESKTOP
        && !req.manager
        && local_interactive(req)
        && req.clone_of.is_none()
        && req.task.is_none()
        && req.team.is_none()
        && req.parent_session.is_none()
        && !req.agent_work
        && req.permission_mode.as_deref() != Some("bypass")
        && peer_pid.is_some_and(|pid| outside_sessions(pid, roots, parent))
}

pub(super) fn admit_cards(
    req: &RunCreateReq,
    cli: bool,
    link: bool,
    desktop: bool,
) -> Result<(), ApiErr> {
    if req.permission_cards && !cli && !link && !desktop {
        return Err(api(
            ErrorCode::Forbidden,
            "permission_cards is accepted only for a manual run from the tmgr CLI, the desktop app, or a linked machine",
        ));
    }
    Ok(())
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
    fn admit_cards_accepts_cli_link_and_desktop_and_refuses_others() {
        let mut link = req();
        link.permission_cards = true;
        link.origin = Some(tmgr_ipc::api::Origin {
            link: "laptop".into(),
            generation: 3,
        });
        admit_cards(&link, false, true, false).unwrap();
        assert!(link.permission_cards);
        let e = admit_cards(&link, false, false, false).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);

        let mut plain = req();
        plain.permission_cards = true;
        let e = admit_cards(&plain, false, false, false).unwrap_err();
        assert_eq!(e.code, ErrorCode::Forbidden);
        for (cli, link_ok, desktop) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            let mut ok = req();
            ok.permission_cards = true;
            admit_cards(&ok, cli, link_ok, desktop).unwrap();
            assert!(ok.permission_cards);
        }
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
        set(&rt, CLIENT_CLI, Some(500), &[], "all").unwrap();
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

    type Change = fn(&mut RunCreateReq);

    fn cards(client: &str, pid: Option<i32>, roots: &[i32], req: &RunCreateReq) -> bool {
        let roots: HashSet<i32> = roots.iter().copied().collect();
        desktop_cards_run_with(client, pid, req, &roots, tree())
    }

    #[test]
    fn approvals_go_only_to_a_plain_desktop_run_started_outside_sessions() {
        let plain = req();
        assert!(cards(CLIENT_DESKTOP, Some(500), &[], &plain));
        assert!(!cards(CLIENT_DESKTOP, Some(500), &[400], &plain));
        assert!(!cards(CLIENT_DESKTOP, Some(500), &[500], &plain));
        assert!(!cards(CLIENT_DESKTOP, None, &[], &plain));
        assert!(!cards(CLIENT_DESKTOP, Some(999), &[], &plain));
        for client in [CLIENT_WORKER, CLIENT_CLI, "mobile", "relay"] {
            assert!(!cards(client, Some(500), &[], &plain), "{client}");
        }
    }

    #[test]
    fn approvals_are_refused_for_every_excluded_desktop_origin() {
        let variants: [(&str, Change); 12] = [
            ("manager", |r| r.manager = true),
            ("autopilot", |r| r.unattended = true),
            ("queue", |r| r.start_key = Some("k".into())),
            ("link", |r| {
                r.origin = Some(tmgr_ipc::api::Origin {
                    link: "l_1".into(),
                    generation: 1,
                })
            }),
            ("clones", |r| {
                r.clones = vec![tmgr_ipc::api::CloneSpec {
                    name: "b".into(),
                    clone_of: "s".into(),
                }]
            }),
            ("clone_of", |r| r.clone_of = Some("s_parent".into())),
            ("task", |r| {
                r.task = Some(TaskRef {
                    workspace_id: 1,
                    task_id: 7,
                })
            }),
            ("team", |r| {
                r.team = Some(TeamLink {
                    role: TeamRole::Lead,
                    of: "t1".into(),
                })
            }),
            ("handoff", |r| r.parent_session = Some("s_parent".into())),
            ("agent_work", |r| r.agent_work = true),
            ("bypass", |r| r.permission_mode = Some("bypass".into())),
            ("bypass+no_sandbox", |r| {
                r.permission_mode = Some("bypass".into());
                r.no_sandbox = Some(tmgr_ipc::api::NoSandbox::default());
            }),
        ];
        for (name, change) in variants {
            let mut r = req();
            change(&mut r);
            assert!(!cards(CLIENT_DESKTOP, Some(500), &[], &r), "{name}: {r:?}");
        }
    }
}
