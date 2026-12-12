# save-guest

A gameplay module (`saver`) for M21 21.26's tests (`concordia-app`'s `tests/save_guest.rs`). On an entity holding `saver.Book` it steps through the save API, one step a tick, reading synchronously from the `SaveCache` it declares: read slot `slot1`, write it (a `Progress` struct as JSON) and the settings (`audio.volume` = 0.5), and read both straight back; read the slot again; delete it and read it again. A PostPhysics processor notes whether the slot exists the same tick. Built by `just wasm` as `save_guest.wasm`.
