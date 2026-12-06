//! Transports: newline-delimited JSON over stdio, and WebSocket on localhost.

pub mod connection;
mod mirror;
pub mod remote;
pub mod stdio;
pub mod ws;
