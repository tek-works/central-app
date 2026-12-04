//! Everything the TekWorks app does that is not "being a window". No Tauri.
//!
//! The first block is shared with the `twc` command line client, which builds
//! this crate with `default-features = false`.

pub mod api;
pub mod auth;
pub mod base;
pub mod catalogue;
pub mod error;
pub mod fsx;
pub mod models;
pub mod permission;
pub mod secure;
pub mod site;

#[cfg(feature = "app")]
pub mod console;
#[cfg(feature = "app")]
pub mod crash;
#[cfg(feature = "app")]
pub mod data;
#[cfg(feature = "app")]
pub mod logging;
#[cfg(feature = "app")]
pub mod settings;
#[cfg(feature = "app")]
pub mod signature;
#[cfg(feature = "app")]
pub mod tools;
#[cfg(feature = "app")]
pub mod update_memory;
#[cfg(feature = "app")]
pub mod updater;
#[cfg(feature = "app")]
pub mod window;
