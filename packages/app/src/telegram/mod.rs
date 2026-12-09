//! Telegram bot bridge — lets a phone receive agent-chat notifications
//! and reply/approve permissions remotely. Holds the keychain wrapper
//! for the bot token (non-secret settings live in
//! `daruda_config::TelegramConfig`), the pure routing state machine, and the
//! GPUI poll/send wiring. The Bot API client, Markdown conversion and update
//! tracing live in `crate::remote_channel::transport::telegram`, shared with
//! the remote-channel transport.

pub mod bridge;
pub mod global;
pub mod keychain;
