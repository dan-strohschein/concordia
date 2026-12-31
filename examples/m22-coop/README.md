# Ember yard

A small co-op game for one to four players (M22 step 22.3e). Husks come in from the edge; shoot them
and pick up the embers they leave. The server decides everything; your own character walks and shoots
at once, without waiting for it.

## Play it on one machine

From the repository's root:

```sh
just coop                  # a server and two windows, no lag
just coop 4                # four windows
just coop 2 75 10 0.01     # 75 ms each way (150 ms round trip), 10 ms jitter, 1% loss
```

The numbers are for **one way**, so the round trip gets twice as much. Closing every window, or
Ctrl-C in the terminal, stops the server too.

Or from the editor (`just coop-build`, then `just editor examples/m22-coop`): choose how many client windows beside Play. The
editor is then the server, and its Network panel changes each window's lag while you play.

By hand, one terminal each (`just coop-build` and `cargo build --release -p concordia-cli` first):

```sh
target/release/concordia run --project examples/m22-coop --server
target/release/concordia run --project examples/m22-coop --connect
target/release/concordia run --project examples/m22-coop --connect --latency-ms 75 --jitter-ms 10 --loss 0.01
```

Start the server first: clients read the certificate it writes. `--no-window` joins without a window,
and `--exit-after-ms 10000` ends by itself.

| Key | Does |
|---|---|
| WASD or arrows | Walk |
| Mouse | Aim |
| Left button or Space | Shoot |
| E | Pick up an ember close by: 5 points, 15 health |

Blue, orange, green and violet boxes are players; the dark nose shows where they face. Dark red balls
are husks: they glow and swell before they strike. Small yellow ones are embers. Whoever runs out of
health lies down for three seconds, then starts again.

## What to look for
- **Your own character answers at once**, also at 150 ms. It should not jump or slide back.
- **Aim at a husk where you see it.** The server checks the shot against what you saw, so no need to
  lead it. White means hit. "late" on the screen counts shots it couldn't check that way.
- **Others move smoothly**, a moment behind.
- **Close a window and open another**: the character goes at once, and a late one sees everything.

## How it is made
`scripts/coop-rules/src` has one file for each side: `server.rs` decides, `predicted.rs` is what your
client runs ahead of the server, `client.rs` is keys, camera, shapes and text.

How far back a shot may be checked (`rewind_cap_ms`, 350 by default) has to cover the round trip and
the 100 ms that others are shown behind.
Measured on one machine over a real connection: with a simulated round trip of 190 ms (or 180 ms with
10 ms jitter) every shot was checked against what the player saw; from 200 ms on none was, and shots
are checked against where the husks are by then ("late").
