//! Bots against bots: side A and side B, each with its own settings, play on a server without a
//! window or a port, as fast as the processor allows. The report says who won, how sure that is,
//! and what the bots did: kills, bombs, hostages, trades, time stuck and where, shots at enemies
//! nobody could see.
//!
//! A match has two halves with the sides changed. Each half is a server of its own with its own
//! random numbers, so halves run side by side, and a run gives the same table again with the
//! same seed, whatever the number of jobs.

pub mod honest;
pub mod options;
pub mod play;
pub mod report;
pub mod stats;
pub mod watch;

pub use options::{Command, Options, USAGE};
pub use play::{Half, MapReport, run, run_on};
