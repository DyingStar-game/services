//! The NPC's mind (`docs/NPC_CERVEAU.md`): needs, a goal chosen by utility, a
//! plan by HTN with GOAP for the gaps, all declared as data. Pure: inputs in,
//! decisions out; carrying them out in game is `exec`'s.

pub mod affinity;
pub mod agent;
pub mod bench;
pub mod exec;
pub mod knowledge;
pub mod model;
pub mod needs;
pub mod plan;
pub mod promise;
pub mod regard;
pub mod rules;
pub mod rumor;
pub mod social;
pub mod utility;

pub use model::Mind;
