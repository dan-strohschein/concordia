//! 22.2c: the session drivers. Each tick the server polls its session, dispatches RPCs, builds
//! replication packets and sends them; a client sends its RPCs and applies what arrives. They work
//! on a `World` directly, so tests run a server and clients in one process over memory.

use concordia_net::Transport;

/// The server side of a running session.
pub struct NetServer {
    _transport: Box<dyn Transport>,
}

/// The client side of a running session.
pub struct NetClient {
    _transport: Box<dyn Transport>,
}
