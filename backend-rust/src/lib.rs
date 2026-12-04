//! BaseGO backend (Rust port of `backend-go`): Axum + SQLx + Redis.
pub mod activity_logs;
pub mod auth;
pub mod authcache;
pub mod config;
pub mod ctx;
pub mod dev_tickets;
pub mod files;
pub mod guard;
pub mod menus;
pub mod middleware;
pub mod migrate;
pub mod permissions;
pub mod response;
pub mod roles;
pub mod seed;
pub mod session;
pub mod settings;
pub mod state;
pub mod storage;
pub mod users;
pub mod utils;

pub const APP_VERSION: &str = "1.2.0";
