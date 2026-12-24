pub mod actions;
pub mod api;
pub mod artifacts;
pub mod chat;
pub mod folders;
pub mod fs_rpc;
pub mod manager;
pub mod mgr_rpc;
#[cfg(unix)]
pub mod outbox;
pub mod proto;
pub mod pty_relay;
pub mod session_ctrl;

#[cfg(unix)]
pub mod auth;
#[cfg(unix)]
pub mod decisions;
#[cfg(unix)]
pub mod dirs;
#[cfg(unix)]
pub mod endpoint;
#[cfg(unix)]
pub mod frame;
#[cfg(unix)]
pub mod loopback;
#[cfg(unix)]
pub mod peer;
#[cfg(unix)]
pub mod secret;
#[cfg(unix)]
pub mod server;
#[cfg(unix)]
pub mod stt;

#[cfg(unix)]
pub(crate) fn euid() -> u32 {
    unsafe { libc::geteuid() }
}
