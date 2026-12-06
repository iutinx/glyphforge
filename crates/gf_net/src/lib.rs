//! Reserved: networking (not implemented in v1).
//!
//! Layer L6 (docs/architecture.md section 4.3).
//!
//! Reserved placeholder. See ADR 0002 and architecture.md section 6.7.
//!
//! Intended model: server-authoritative. Clients send `SimInput`; the server
//! sends state snapshots or deltas; clients predict by re-simulating, which
//! requires the deterministic sim and the snapshots the engine already
//! provides.
//!
//! Do not implement in v1.
