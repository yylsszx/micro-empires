//! MicroEmpires simulation core.
//!
//! Dependency-free by design: everything the engine needs lives in `std`.
//! The crate is deterministic — given the same seed and the same sequence of
//! commands, every machine produces the identical world, tick for tick.

pub mod art;
pub mod brain;
pub mod combat;
pub mod consts;
pub mod controllers;
pub mod econ;
pub mod json;
pub mod movement;
pub mod names;
pub mod ops;
pub mod path;
pub mod render;
pub mod rng;
pub mod saveload;
pub mod sim;
pub mod world;
pub mod worldgen;

pub const VERSION: u32 = 1;
pub const VERSION_STR: &str = "0.1.0";

/// Re-exported fundamentals used across subsystems.
pub use consts::*;
