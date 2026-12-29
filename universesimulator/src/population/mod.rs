//! Population engine (reflexions 2026-12-10): pure computation, no database and no network, so it is
//! testable and reusable for fauna. `simulation::population` is the tick step that feeds it.
//!
//! A place is identified by the uuid of its POI (a village today, a district later); the cohorts do not
//! change shape when places do.

pub mod clock;
pub mod economy;
pub mod events;
pub mod forecast;
pub mod funds;
pub mod migration;
#[cfg(test)]
mod perf;
pub mod posts;
pub mod roster;
pub mod rng;
pub mod settings;
pub mod succession;
pub mod vital;

pub use settings::Settings;
pub use vital::Cohorts;
