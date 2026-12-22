//! herdr-core for Roamgate, done as the Herdr app does it.
//!
//! | Module | What | The app's |
//! |---|---|---|
//! | [`bin`] | finding `hc`, its version, its owner, the official installer, `hc update` | core_bin.rs |
//! | [`hello`] | the API generation, the methods Roamgate calls, the oldest core it runs (`core-version`) | hc.rs `check` |
//! | [`update`] | the update plan: at least the minimum, never a downgrade, never a package manager's core | update.rs |
//!
//! Nothing in the server calls this crate yet: it is the herdr-core
//! migration's foundation, used by `roamgate doctor` only.

pub mod bin;
pub mod hello;
pub mod update;

#[cfg(all(test, unix))]
mod testing;
#[cfg(test)]
mod vectors;
