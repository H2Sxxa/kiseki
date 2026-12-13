//! Pure simulation and collision kernel for kiseki.
//!
//! This crate is deliberately independent of graphics APIs, hosts, and
//! rendering backends. It owns continuous-time analytic evaluation, immutable
//! lifecycle truncation, storage layout, and unified SDF collision.

pub mod collision;
pub mod math;
pub mod simulation;
pub mod storage;

pub use math::SimTime;
