# hello-native

Evolve's example native plugin (M6 6.3, id `concordia.hello-native`, MIT OR Apache-2.0): a `Greeter` component, a `PostPhysics` system that counts ticks on every greeter, and the method `hello-native.greet` (an MCP tool once the plugin is enabled) that spawns a greeter in the open scene.

```sh
just hello-native-build                      # builds the library into build/
concordia plugin add examples/plugins/hello-native
concordia plugin approve concordia.hello-native
```

See `AGENTS.md` for its invariants and tests.
