//! Database access. Rows are serialised in camelCase, like the other game services' APIs.

pub mod game_map;
pub mod catalog;
pub mod connection;
pub mod damages;
pub mod doings;
pub mod history;
pub mod issuers;
pub mod inspections;
pub mod machines;
pub mod moves;
pub mod orders;
pub mod planned;
pub mod population;
pub mod past;
pub mod roads;
pub mod scenarios;
pub mod world;
pub mod written;
