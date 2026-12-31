# concordia-playtest

Playing a networked project with several players on one machine: the engine becomes the server and starts 1 to 4 `concordia run --connect` clients, each with its own window and its own simulated connection. The editor's Play and agents use the same `net.playtest.*` methods. Games don't link it.

See `AGENTS.md` for invariants, tests and references.
