use super::permitrelay::clean;
use super::*;
use std::collections::VecDeque;
use tmgr_ipc::chat::{
    limits, Author, AuthorKind, ChatMessage, DialogRef, InteractiveDialog, MessageKind, CHAT_V,
};

const POSTED_CAP: usize = 128;
const LINE_MAX: usize = 700;
const NAME_MAX: usize = 80;

#[derive(Default)]
pub(super) struct DialogRelay {
    posted: Mutex<VecDeque<(String, String)>>,
}

fn dialog_body(name: &str, d: &InteractiveDialog) -> String {
    let mut lines = vec![clean(
        &format!("Waiting in {}: {}", clean(name, NAME_MAX), d.question),
        LINE_MAX,
    )];
    for o in &d.options {
        lines.push(clean(
            &format!("{}. {}", usize::from(o.index) + 1, o.label),
            LINE_MAX,
        ));
    }
    lines.push("Answer in the session or update the app".into());
    lines
        .join("\n")
        .chars()
        .scan(0, |n, c| {
            *n += c.len_utf8();
            (*n <= limits::MAX_BODY).then_some(c)
        })
        .collect()
}

impl Runner {
    pub(super) fn dialog_post_tick(&self) {
        for s in self.all() {
            if s.is_exited() || !s.has_shim() {
                continue;
            }
            let Some(d) = s.active_dialog() else {
                continue;
            };
            if self.dialog_was_posted(&s.id, &d.dialog_id) {
                continue;
            }
            let msg = self.dialog_message(&s.id, dialog_body(&s.info().name, &d), &d.dialog_id);
            match self.chat.append(msg) {
                Ok(_) => self.mark_dialog_posted(&s.id, &d.dialog_id),
                Err(e) => log(&format!("dialog relay: the card was not posted: {e}")),
            }
        }
    }

    fn dialog_was_posted(&self, session: &str, dialog_id: &str) -> bool {
        lock(&self.dialog_relay.posted)
            .iter()
            .any(|(s, d)| s == session && d == dialog_id)
    }

    fn mark_dialog_posted(&self, session: &str, dialog_id: &str) {
        let mut posted = lock(&self.dialog_relay.posted);
        if posted.len() >= POSTED_CAP {
            posted.pop_front();
        }
        posted.push_back((session.to_owned(), dialog_id.to_owned()));
    }

    fn dialog_message(&self, session: &str, body_md: String, dialog_id: &str) -> ChatMessage {
        ChatMessage {
            secret_drop: None,
            artifact: None,
            poll: None,
            dialog_ref: Some(DialogRef {
                session: session.to_owned(),
                dialog_id: dialog_id.to_owned(),
            }),
            v: CHAT_V,
            id: self.chat.mint_id(),
            room: self.chat.manager_room(),
            author: Author {
                kind: AuthorKind::Manager,
                id: "manager".into(),
                machine: Some(self.chat.machine().to_owned()),
                device: None,
                agent: None,
            },
            ts_ms: now_ms(),
            kind: MessageKind::Text,
            body_md,
            attachments: Vec::new(),
            reply_to: None,
            decision: None,
            session_meta: None,
            user_turn: false,
            mention: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::manager::tests::{add_meta, runner};
    use super::*;

    const SID: &str = "s_aaaaaaaaaa";

    struct Env {
        _t: tempfile::TempDir,
        rt: Arc<Runner>,
        s: Arc<Session>,
    }

    fn env(profile: &str) -> Env {
        let t = tempfile::Builder::new()
            .prefix("dr")
            .tempdir_in("/tmp")
            .unwrap();
        let rt = runner(t.path());
        add_meta(
            &rt,
            t.path(),
            SID,
            serde_json::json!({"rows": 40, "cols": 160, "profile": profile, "cwd": "/work/proj"}),
        );
        let s = rt.session(SID).unwrap();
        let (tx, rx) = mpsc::sync_channel::<Frame>(SHIM_QUEUE);
        std::mem::forget(rx);
        *lock(&s.shim) = Some(ShimLink {
            tx,
            queued_bytes: Arc::new(AtomicUsize::new(0)),
            queued_frames: Arc::new(AtomicUsize::new(0)),
            credit: None,
        });
        Env { _t: t, rt, s }
    }

    fn show(e: &Env, screen: &str) {
        e.s.feed(b"\x1b[2J\x1b[H", true);
        e.s.feed(screen.replace('\n', "\r\n").as_bytes(), true);
    }

    fn dialog_msgs(e: &Env) -> Vec<ChatMessage> {
        e.rt.chat
            .history(&e.rt.chat.manager_room(), None, Some(100))
            .unwrap()
            .into_iter()
            .filter(|m| m.dialog_ref.is_some())
            .collect()
    }

    const CLAUDE: &str = include_str!("../../profiles/screens/claude-bash-approval.txt");
    const CLAUDE_WRITE: &str = include_str!("../../profiles/screens/claude-write-approval.txt");
    const CODEX: &str = include_str!("../../profiles/screens/codex-approval.txt");

    #[test]
    fn a_claude_permission_dialog_posts_one_manager_card() {
        let e = env("claude-code");
        show(&e, CLAUDE);
        let d = e.s.active_dialog().expect("dialog");
        e.rt.dialog_post_tick();
        let msgs = dialog_msgs(&e);
        assert_eq!(msgs.len(), 1);
        let m = &msgs[0];
        m.validate().unwrap();
        assert_eq!(m.author.kind, AuthorKind::Manager);
        assert_eq!(m.kind, MessageKind::Text);
        assert_eq!(m.room, e.rt.chat.manager_room());
        let r = m.dialog_ref.as_ref().unwrap();
        assert_eq!(r.session, SID);
        assert_eq!(r.dialog_id, d.dialog_id);
        assert!(m.body_md.contains(SID));
        assert!(m.body_md.contains(&d.question));
        assert!(m.body_md.contains("1. Yes"));
        assert!(m.body_md.contains("3. No"));
        assert!(m
            .body_md
            .contains("Answer in the session or update the app"));
    }

    #[test]
    fn the_same_dialog_is_not_posted_twice() {
        let e = env("claude-code");
        show(&e, CLAUDE);
        e.rt.dialog_post_tick();
        e.rt.dialog_post_tick();
        e.rt.dialog_post_tick();
        assert_eq!(dialog_msgs(&e).len(), 1);
    }

    #[test]
    fn a_new_dialog_posts_a_second_card() {
        let e = env("claude-code");
        show(&e, CLAUDE);
        e.rt.dialog_post_tick();
        show(&e, CLAUDE_WRITE);
        e.rt.dialog_post_tick();
        let msgs = dialog_msgs(&e);
        assert_eq!(msgs.len(), 2);
        assert_ne!(
            msgs[0].dialog_ref.as_ref().unwrap().dialog_id,
            msgs[1].dialog_ref.as_ref().unwrap().dialog_id
        );
    }

    #[test]
    fn no_dialog_posts_nothing() {
        let e = env("claude-code");
        show(&e, include_str!("../../profiles/screens/claude-idle.txt"));
        e.rt.dialog_post_tick();
        assert!(dialog_msgs(&e).is_empty());
    }

    #[test]
    fn a_codex_approval_posts_a_card() {
        let e = env("codex");
        show(&e, CODEX);
        let d = e.s.active_dialog().expect("dialog");
        e.rt.dialog_post_tick();
        let msgs = dialog_msgs(&e);
        assert_eq!(msgs.len(), 1);
        assert_eq!(msgs[0].dialog_ref.as_ref().unwrap().dialog_id, d.dialog_id);
    }

    #[test]
    fn the_posted_ring_is_bounded() {
        let e = env("claude-code");
        for i in 0..(POSTED_CAP + 5) {
            e.rt.mark_dialog_posted(SID, &format!("{i:016x}"));
        }
        assert_eq!(lock(&e.rt.dialog_relay.posted).len(), POSTED_CAP);
    }
}
