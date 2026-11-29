//! Pinned, native 1time v3 client. No secret or bearer URL is logged by this crate.

mod protocol;
mod service;

pub use protocol::{OneTimeError, OpenedSecret, SecretLink, MAX_FILE, MAX_TEXT};
pub use service::{read_once, save_file, save_text, HOST};
