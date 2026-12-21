//! Pinned, native 1time v3 client. No secret or bearer URL is logged by this crate.

mod protocol;
mod service;

pub use protocol::{OneTimeError, OpenedSecret, SecretLink, MAX_FILE, MAX_TEXT};
pub use service::{
    read_once, save_file, save_file_with_ttl, save_text, save_text_with_ttl, DEFAULT_TTL_SECONDS,
    HOST, MAX_TTL_SECONDS, MIN_TTL_SECONDS,
};
