//! Zero-dependency shell kernel primitives for Simpul.
//!
//! Provides explicit state-machine fencing tokens and stack-inline effect lists
//! ([`machine`]), O(1) dense-indexed typed state slots ([`slots`]), and a
//! declarative command registry ([`commands`]) so desktop features stay decoupled
//! from a monolithic editor struct.

#![forbid(unsafe_code)]

pub mod commands;
pub mod machine;
pub mod slots;

pub use commands::{CommandRegistry, CommandSpec};
pub use machine::{Effects, EffectsIter, Seq, Token};
pub use slots::{Slot, StateSlots};
