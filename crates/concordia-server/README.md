# concordia-server

Hosts a packaged Concordia game for the players who join it, on a machine that needs no graphics card, screen or sound.

```sh
concordia-server --package path/to/package --bind 0.0.0.0:7777
```

`concordia package --server` (on Linux) makes a folder and a `.tar.gz` with the server, the game and `server.toml`; unpack it on the server and run the binary in it. It needs a server built alone first: `cargo build --release -p concordia-server --bin concordia-server`.

Settings go in `server.toml` beside the package; all are optional:

```toml
bind = "0.0.0.0:7777"        # UDP
max_players = 8
budget_bytes_per_tick = 1200 # to each player
relevance_radius = 60.0      # metres
reconnect_grace_secs = 30
```

The server writes its log and its certificate to `server-data` beside the package (`--data` changes that). Players need the certificate: ship `server.cert.der` beside the game's package, or pass it.

```sh
concordia-player --connect 203.0.113.5:7777 --server-cert server.cert.der
```

See `AGENTS.md` for invariants and tests.
