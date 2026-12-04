//! **The app's own runtime state, naming no substrate** (plan §3b Q4, review §2.2): what the last
//! manual connect, file offer and pull did (`connect_attempt`, `offer_attempt`, `pull_attempt`), and
//! what this session tried to bring current, and who set it (`refresh_ledger`, D25).

pub mod connect_attempt;
// The visible outcome of the Offer button — the counterpart of
// `connect_attempt` for the other control that could complete in silence.
pub mod offer_attempt;
pub mod press_owner;
pub mod pull_attempt;
pub mod refresh_ledger;
