//! herdr-core for Roamgate, done as the Herdr app does it.
//!
//! | Module | What | The app's |
//! |---|---|---|
//! | [`bin`] | finding `hc`, its version, its owner, the official installer, `hc update` | core_bin.rs |
//! | [`hello`] | the API generation, the methods Roamgate calls, the oldest core it runs (`core-version`) | hc.rs `check` |
//! | [`update`] | the update plan: at least the minimum, never a downgrade, never a package manager's core | update.rs |
//! | [`frame`] | framed mode: the frame codec, credit, JSON lines of a stream | hc.rs's frames |
//! | [`types`] | the core's records (terminals, status, documents) and error kinds | (serde_json values) |
//! | [`events`] | the event stream folded into a snapshot: seq, heartbeat, missed | hc.rs `EventLines` |
//! | [`client`] | a connection: hello, calls side by side, documents, subscriptions | hc.rs `Core` |
//! | [`watch`] | a subscription that reconnects, each time with a fresh snapshot | mirror_sync.rs's loop |
//! | [`layout`] | the `herdr-app` layout document, its edits and its one writer | mirror.rs, layout.rs |
//! | [`labels`] | `herdr.seen`, `herdr.pinned`, `herdr.space` and `herdr.tab` | docs/labels.md |
//!
//! Nothing in the server calls this crate yet: it is the herdr-core
//! migration's foundation, used by `roamgate doctor` only.

pub mod bin;
pub mod client;
pub mod events;
pub mod frame;
pub mod hello;
pub mod labels;
pub mod layout;
pub mod types;
pub mod update;
pub mod watch;

#[cfg(all(test, unix))]
mod testing;
#[cfg(test)]
mod vectors;
