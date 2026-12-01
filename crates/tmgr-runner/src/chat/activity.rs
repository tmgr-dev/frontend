use super::lock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use tmgr_ipc::chat::{ActivityState, ChatActivity, RoomRef};

const MAX_ROOMS: usize = 256;

pub(crate) fn blank_idle(room: &RoomRef) -> ChatActivity {
    ChatActivity {
        v: 1,
        room: room.clone(),
        state: ActivityState::Idle,
        current: None,
        used: Vec::new(),
        calls: Vec::new(),
    }
}

fn carries_nothing(e: &ChatActivity) -> bool {
    e.state == ActivityState::Idle && e.current.is_none() && e.used.is_empty() && e.calls.is_empty()
}

pub(super) struct Slot {
    latest: Mutex<Vec<(u64, ChatActivity)>>,
    wake: Condvar,
    consent: Arc<AtomicU64>,
}

impl Slot {
    pub(super) fn new(consent: Arc<AtomicU64>) -> Slot {
        Slot {
            latest: Mutex::new(Vec::new()),
            wake: Condvar::new(),
            consent,
        }
    }

    pub(super) fn put(&self, seq: u64, event: &ChatActivity) {
        if self.consent.load(Ordering::SeqCst) & 1 == 0 {
            return;
        }
        self.store(seq, event);
    }

    pub(super) fn put_blank_idle(&self, room: &RoomRef) {
        self.store(0, &blank_idle(room));
    }

    fn store(&self, seq: u64, event: &ChatActivity) {
        let mut latest = lock(&self.latest);
        latest.retain(|(_, e)| e.room != event.room);
        if latest.len() >= MAX_ROOMS {
            latest.remove(0);
        }
        latest.push((seq, event.clone()));
        self.wake.notify_one();
    }

    pub(super) fn clear(&self) {
        lock(&self.latest).retain(|(_, e)| carries_nothing(e));
    }

    pub(super) fn forget(&self, room: &RoomRef) {
        lock(&self.latest).retain(|(_, e)| e.room != *room);
    }
}

pub struct ActivityRx(pub(super) Arc<Slot>);

impl ActivityRx {
    pub fn consented(&self) -> bool {
        self.0.consent.load(Ordering::SeqCst) & 1 == 1
    }

    pub fn consent_epoch(&self) -> Option<u64> {
        let v = self.0.consent.load(Ordering::SeqCst);
        (v & 1 == 1).then_some(v)
    }

    pub fn take(&self, wait: Duration) -> Vec<ChatActivity> {
        self.take_with_seq(wait)
            .into_iter()
            .map(|(_, e)| e)
            .collect()
    }

    pub(crate) fn take_with_seq(&self, wait: Duration) -> Vec<(u64, ChatActivity)> {
        let mut latest = lock(&self.0.latest);
        if latest.is_empty() && !wait.is_zero() {
            latest = self
                .0
                .wake
                .wait_timeout(latest, wait)
                .unwrap_or_else(|e| e.into_inner())
                .0;
        }
        let mut taken = std::mem::take(&mut *latest);
        if self.0.consent.load(Ordering::SeqCst) & 1 == 0 {
            taken.retain(|(_, e)| carries_nothing(e));
        }
        taken
    }
}
