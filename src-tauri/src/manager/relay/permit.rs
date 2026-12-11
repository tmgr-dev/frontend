//! Remote permission cards received from a runner, and the answers this desktop signs for them.
//! The webview names a card and a choice; everything that gets signed comes from the stored card.

use serde::Deserialize;
use tmgr_ipc::chat::PermitCardMsg;
use tmgr_spawn_auth::{
  dialog_presence_signed_string, is_hex_lower, is_target_id, is_token, permit_signed_string, sha256_hex, signed_string, ChallengeRecord, DialogPresenceRecord, PermitChoice, PermitKey,
  PermitRecord, PermitScreen, PinnedKey, SignedPermit, SignedSpawn, SpawnProposal,
};

use super::super::backend::{RoomRef, SpawnCardWire};

pub const MAX_PERMITS: usize = 64;
pub const MAX_SPAWNS: usize = 64;

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum PermitAnswer {
  Once,
  Always,
  Deny,
}

#[derive(Clone, Debug)]
pub struct StoredPermit {
  pub card_id: String,
  pub from: String,
  pub room: RoomRef,
  pub card: PermitCardMsg,
}

#[derive(Default)]
pub struct PermitBook {
  cards: Vec<StoredPermit>,
}

pub fn screen_of(card: &PermitCardMsg) -> PermitScreen {
  PermitScreen {
    agent: card.agent.clone(),
    tool: card.tool.clone(),
    text: card.text.clone(),
    path: card.path.clone(),
    reason: card.reason.clone(),
    from: card.from.clone(),
    warning: card.warning.clone(),
    danger: card.danger.clone(),
    always_label: card.always_label.clone(),
  }
}

fn well_formed(card_id: &str, card: &PermitCardMsg) -> bool {
  let screen = screen_of(card);
  is_token(card_id)
    && is_hex_lower(&card.nonce, 32)
    && is_hex_lower(&card.runner_fp, 64)
    && is_hex_lower(&card.req_sha256, 64)
    && screen.validate().is_ok()
    && screen.req_sha256() == card.req_sha256
}

impl PermitBook {
  pub fn accept(&mut self, card_id: &str, from: &str, room: &RoomRef, card: &PermitCardMsg, now: u64) -> bool {
    if !well_formed(card_id, card) {
      return false;
    }
    let stored = StoredPermit { card_id: card_id.to_owned(), from: from.to_owned(), room: room.clone(), card: card.clone() };
    if let Some(i) = self.cards.iter().position(|c| c.card_id == card_id) {
      if self.cards[i].from != from {
        return false;
      }
      self.cards[i] = stored;
      return true;
    }
    if self.cards.len() >= MAX_PERMITS {
      let victim = self.cards.iter().position(|c| c.card.exp_ms < now).or_else(|| self.cards.iter().enumerate().min_by_key(|(_, c)| c.card.exp_ms).map(|(i, _)| i));
      if let Some(i) = victim {
        self.cards.remove(i);
      }
    }
    self.cards.push(stored);
    true
  }

  pub fn close(&mut self, card_id: &str, from: &str) {
    self.cards.retain(|c| !(c.card_id == card_id && c.from == from));
  }

  pub fn get(&self, card_id: &str) -> Option<&StoredPermit> {
    self.cards.iter().find(|c| c.card_id == card_id)
  }

  pub fn remove(&mut self, card_id: &str) {
    self.cards.retain(|c| c.card_id != card_id);
  }

  #[cfg(test)]
  pub fn len(&self) -> usize {
    self.cards.len()
  }
}

pub fn dialog_presence_message(user_id: &str, own_fp: &str, challenge: &tmgr_ipc::chat::DialogPresence, session: &str, dialog_id: &str, option: u8) -> Result<Option<String>, String> {
  if !challenge.fps.iter().any(|fp| fp == own_fp) {
    return Ok(None);
  }
  let record = DialogPresenceRecord {
    user_id: user_id.to_owned(),
    runner_id: challenge.runner_id.clone(),
    runner_fp: challenge.runner_fp.clone(),
    session: session.to_owned(),
    dialog_id: dialog_id.to_owned(),
    option,
    nonce: challenge.nonce.clone(),
    exp_ms: challenge.exp_ms,
  };
  dialog_presence_signed_string(&record, own_fp).map(Some).ok_or_else(|| "This prompt cannot be confirmed with Touch ID".to_owned())
}

pub fn needs_presence(card: &PermitCardMsg, own_fp: &str) -> bool {
  card.presence_fps.iter().any(|fp| fp == own_fp)
}

#[allow(clippy::too_many_arguments)]
pub fn sign_answer(stored: &StoredPermit, answer: PermitAnswer, confirmed: bool, user_id: &str, own_fp: &str, now: u64, k: PermitKey, sign: impl FnOnce(&str) -> Result<String, String>) -> Result<SignedPermit, String> {
  let card = &stored.card;
  let allowed = match k {
    PermitKey::Chat => card.desktop_ok,
    PermitKey::Presence => needs_presence(card, own_fp),
  };
  if !allowed {
    return Err("Answer on your phone or in tmgr attach".into());
  }
  if now > card.exp_ms {
    return Err("This permission card has expired".into());
  }
  let screen = screen_of(card);
  if answer == PermitAnswer::Always && !screen.always_offered() {
    return Err("Always is not offered for this card".into());
  }
  let needs_confirm = answer == PermitAnswer::Always || (screen.is_danger() && answer == PermitAnswer::Once);
  if needs_confirm && !confirmed {
    return Err("This answer needs an explicit confirmation".into());
  }
  let choice = match answer {
    PermitAnswer::Once => PermitChoice::Yes,
    PermitAnswer::Always => PermitChoice::Always,
    PermitAnswer::Deny => PermitChoice::No,
  };
  let record = PermitRecord {
    user_id: user_id.to_owned(),
    runner_id: card.runner_id.clone(),
    runner_fp: card.runner_fp.clone(),
    card_id: stored.card_id.clone(),
    session: card.session.clone(),
    nonce: card.nonce.clone(),
    issued_ms: 0,
    exp_ms: card.exp_ms,
    screen: screen.clone(),
  };
  let key = PinnedKey { user_id: user_id.to_owned(), device_id: String::new(), device_fp: own_fp.to_owned(), spawn_pub: Vec::new() };
  let mut signed = SignedPermit {
    v: 1,
    user_id: user_id.to_owned(),
    device_fp: own_fp.to_owned(),
    runner_id: card.runner_id.clone(),
    runner_fp: card.runner_fp.clone(),
    card_id: stored.card_id.clone(),
    session: card.session.clone(),
    choice,
    confirmed: u8::from(confirmed),
    nonce: card.nonce.clone(),
    ts_ms: now,
    exp_ms: card.exp_ms,
    req_sha256: screen.req_sha256(),
    alg: "es256".into(),
    k,
    sig: String::new(),
  };
  let message = permit_signed_string(&record, &key, &signed);
  signed.sig = sign(&message)?;
  Ok(signed)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredSpawn {
  pub card_id: String,
  pub from: String,
  pub room: RoomRef,
  pub card: SpawnCardWire,
}

#[derive(Default)]
pub struct SpawnBook {
  cards: Vec<StoredSpawn>,
}

fn prompt_matches(proposal: &SpawnProposal, prompt: Option<&str>) -> bool {
  if proposal.kind == tmgr_spawn_auth::ProposalKind::Send {
    return match prompt {
      None => true,
      Some(p) => proposal.text.as_deref() == Some(p),
    };
  }
  match (proposal.prompt_sha256.as_deref(), prompt) {
    (None, None) => true,
    (Some(h), Some(p)) => sha256_hex(p.as_bytes()) == h,
    (Some(_), None) => true,
    (None, Some(_)) => false,
  }
}

fn spawn_well_formed(card_id: &str, machine: &str, runner_fp: &str, card: &SpawnCardWire) -> bool {
  if !is_token(card_id)
    || !is_hex_lower(&card.nonce, 32)
    || !is_hex_lower(&card.target_fp, 64)
    || !is_target_id(&card.target_id)
    || card.target_id != machine
    || card.target_fp != runner_fp
  {
    return false;
  }
  let Ok(proposal) = serde_json::from_str::<SpawnProposal>(&card.request) else {
    return false;
  };
  proposal.validate().is_ok()
    && proposal.target_id == card.target_id
    && proposal.req_sha256() == sha256_hex(card.request.as_bytes())
    && prompt_matches(&proposal, card.prompt.as_deref())
}

impl SpawnBook {
  pub fn accept(&mut self, card_id: &str, from: &str, runner_fp: &str, room: &RoomRef, card: &SpawnCardWire, now: u64) -> bool {
    if !spawn_well_formed(card_id, &room.machine, runner_fp, card) {
      return false;
    }
    let stored = StoredSpawn { card_id: card_id.to_owned(), from: from.to_owned(), room: room.clone(), card: card.clone() };
    if let Some(existing) = self.cards.iter().find(|c| c.card_id == card_id) {
      return *existing == stored;
    }
    if self.cards.len() >= MAX_SPAWNS {
      let victim = self.cards.iter().position(|c| c.card.exp_ms < now).or_else(|| self.cards.iter().enumerate().min_by_key(|(_, c)| c.card.exp_ms).map(|(i, _)| i));
      if let Some(i) = victim {
        self.cards.remove(i);
      }
    }
    self.cards.push(stored);
    true
  }

  pub fn get(&self, card_id: &str) -> Option<&StoredSpawn> {
    self.cards.iter().find(|c| c.card_id == card_id)
  }

  pub fn remove(&mut self, card_id: &str) {
    self.cards.retain(|c| c.card_id != card_id);
  }
}

pub fn sign_spawn_card(stored: &StoredSpawn, user_id: &str, own_fp: &str, now: u64, sign: impl FnOnce(&str) -> Result<String, String>) -> Result<SignedSpawn, String> {
  let card = &stored.card;
  if now > card.exp_ms {
    return Err("This approval card has expired".into());
  }
  let proposal: SpawnProposal = serde_json::from_str(&card.request).map_err(|_| "This approval card is malformed".to_owned())?;
  proposal.validate().map_err(|_| "This approval card is malformed".to_owned())?;
  let req_sha256 = proposal.req_sha256();
  if req_sha256 != sha256_hex(card.request.as_bytes()) || !prompt_matches(&proposal, card.prompt.as_deref()) {
    return Err("This approval card is malformed".into());
  }
  let record = ChallengeRecord {
    user_id: user_id.to_owned(),
    target_id: card.target_id.clone(),
    target_fp: card.target_fp.clone(),
    card_id: stored.card_id.clone(),
    nonce: card.nonce.clone(),
    issued_ms: 0,
    exp_ms: card.exp_ms,
    proposal,
  };
  let key = PinnedKey { user_id: user_id.to_owned(), device_id: String::new(), device_fp: own_fp.to_owned(), spawn_pub: Vec::new() };
  let message = signed_string(&record, &key, now);
  let sig = sign(&message)?;
  Ok(SignedSpawn {
    v: 1,
    user_id: user_id.to_owned(),
    device_fp: own_fp.to_owned(),
    target_id: card.target_id.clone(),
    target_fp: card.target_fp.clone(),
    card_id: stored.card_id.clone(),
    nonce: card.nonce.clone(),
    ts_ms: now,
    exp_ms: card.exp_ms,
    req_sha256,
    alg: "es256".into(),
    sig,
  })
}

#[cfg(test)]
mod tests {
  use super::*;
  use tmgr_spawn_auth::SpawnMode;

  fn spawn_card(proposal: &SpawnProposal, prompt: Option<&str>) -> SpawnCardWire {
    let request = String::from_utf8(proposal.canonical_bytes()).unwrap();
    SpawnCardWire {
      summary: "Start claude".into(),
      request,
      nonce: "a".repeat(32),
      exp_ms: 2_000,
      target_id: proposal.target_id.clone(),
      target_fp: "b".repeat(64),
      proposed_by: None,
      prompt: prompt.map(String::from),
    }
  }

  #[test]
  fn spawn_book_rejects_mismatched_prompt_and_is_immutable_per_card_id() {
    let mut book = SpawnBook::default();
    let room = RoomRef { kind: crate::manager::backend::RoomKind::Manager, machine: "mx_0123456789abcdef".into(), session: None };
    let fp = "b".repeat(64);
    let no_hash = SpawnProposal {
      v: 1,
      profile: "claude".into(),
      cwd: "/work/app".into(),
      mode: SpawnMode::Ask,
      target_id: room.machine.clone(),
      ..Default::default()
    };
    assert!(!book.accept("card_1", "runner", &fp, &room, &spawn_card(&no_hash, Some("spoofed")), 1_000));

    let with_hash = SpawnProposal {
      prompt_sha256: Some(sha256_hex(b"real prompt")),
      ..no_hash.clone()
    };
    assert!(!book.accept("card_1", "runner", &fp, &room, &spawn_card(&with_hash, Some("tampered")), 1_000));

    let good = spawn_card(&with_hash, Some("real prompt"));
    assert!(book.accept("card_1", "runner", &fp, &room, &good, 1_000));
    assert!(book.accept("card_1", "runner", &fp, &room, &good, 1_000));

    let mutated = spawn_card(&SpawnProposal { mode: SpawnMode::Bypass, ..no_hash }, None);
    assert!(!book.accept("card_1", "runner", &fp, &room, &mutated, 1_000));
    assert_eq!(book.get("card_1").unwrap().card, good);
  }
}
