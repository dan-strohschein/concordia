# concordia-gen-api

The content-provider interface Concordia's generators and plugins share: the `ContentProvider` trait, the provider registry, the out-of-process runner, `[gen]`'s settings and wearers' skins. The generators themselves are in `concordia-gen`, which re-exports all of this.

See `AGENTS.md` for invariants, tests and references.
