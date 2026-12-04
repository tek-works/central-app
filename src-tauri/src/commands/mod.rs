//! The IPC surface: exactly the table in docs/contract.md. No command returns a
//! token and none takes a URL or a path.

pub mod account;
pub mod app;
pub mod auth;
pub mod autostart;
pub mod console;
pub mod data;
pub mod discover;
pub mod logs;
pub mod notifications;
pub mod settings;
pub mod tools;
pub mod update;
