//! Population engine (reflexions 2026-12-10): pure computation, no database and no network, so it is
//! testable and reusable for fauna. `simulation::population` is the tick step that feeds it.
//!
//! A place is identified by the uuid of its POI (a village today, a district later); the cohorts do not
//! change shape when places do.

pub mod clock;
pub mod migration;
pub mod rng;
pub mod settings;
pub mod vital;

pub use settings::Settings;
pub use vital::Cohorts;
