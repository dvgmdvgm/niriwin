//! NiriWin - a scrollable-strip window manager for Windows.
//!
//! The crate has exactly one seam: domain events in -> placement intents out.
//!
//! * [`model`] is pure, synchronous and single-threaded. It does no I/O, reads no
//!   clock, spawns no thread and never names a Win32 type. Time arrives as event
//!   payloads; windows are opaque [`model::ids::WindowId`]s.
//! * [`shell`] translates Win32 into domain events and applies placement intents.
//!   It makes no decisions.

pub mod model;
pub mod shell;

// The shared file names this crate as the integration tests do.
#[cfg(test)]
extern crate self as niriwin;
#[cfg(test)]
#[path = "../tests/headless/mod.rs"]
mod headless;
