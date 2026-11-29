//! PostgreSQL access: one module per table family. Queries are plain
//! `sqlx::query` / `query_as` (no compile-time checking, so the crate builds
//! without a database).

pub mod connection;
pub mod events;
pub mod gateway_tokens;
pub mod moderation;
pub mod npcs;
pub mod settings;

#[cfg(test)]
pub mod testdb;
#[cfg(test)]
mod it;
