//! Building a module description from Rust types.

use concordia_reflect::{Reflect, TypeDesc};
use concordia_script_protocol::{NetSide, Phase, ProcessorDesc, lookup_access, subsystem_access};

/// The description of reflected type `T`, for [`ModuleDesc`](crate::ModuleDesc) lists.
pub fn describe_type<T: Reflect>() -> TypeDesc {
    T::type_info().to_desc()
}

/// Starts a processor named `name` in `phase`.
pub fn processor(name: &str, phase: Phase) -> ProcessorBuilder {
    ProcessorBuilder(ProcessorDesc {
        name: name.to_owned(),
        phase,
        ..ProcessorDesc::default()
    })
}

/// Declares a processor's access with Rust types; finish with [`build`](Self::build).
#[derive(Debug, Clone)]
pub struct ProcessorBuilder(ProcessorDesc);

fn name_of<T: Reflect>() -> String {
    T::type_info().name.to_owned()
}

impl ProcessorBuilder {
    /// Reads component `T` (delivered in the batch).
    #[must_use]
    pub fn reads<T: Reflect>(mut self) -> Self {
        self.0.reads.push(name_of::<T>());
        self
    }

    /// Writes component `T` (delivered, and written back if the run writes it).
    #[must_use]
    pub fn writes<T: Reflect>(mut self) -> Self {
        self.0.writes.push(name_of::<T>());
        self
    }

    /// Requires component `T` without delivering it.
    #[must_use]
    pub fn with<T: Reflect>(mut self) -> Self {
        self.0.with.push(name_of::<T>());
        self
    }

    /// Excludes entities with component `T`.
    #[must_use]
    pub fn without<T: Reflect>(mut self) -> Self {
        self.0.without.push(name_of::<T>());
        self
    }

    /// Receives signal `T`.
    #[must_use]
    pub fn receives<T: Reflect>(mut self) -> Self {
        self.0.receives.push(name_of::<T>());
        self
    }

    /// Reads subsystem `T` (Unreal's `GetSubsystem<T>()`, a Godot autoload): its one row is in
    /// the batch beside the query's rows, as of this run ([`RunCtx::subsystem`](crate::RunCtx::subsystem)).
    #[must_use]
    pub fn reads_subsystem<T: Reflect>(mut self) -> Self {
        self.0.reads.push(subsystem_access(T::type_info().name));
        self
    }

    /// Reads and writes subsystem `T` ([`RunCtx::set_subsystem`](crate::RunCtx::set_subsystem));
    /// the scheduler runs its writers one at a time, in plan order.
    #[must_use]
    pub fn writes_subsystem<T: Reflect>(mut self) -> Self {
        self.0.writes.push(subsystem_access(T::type_info().name));
        self
    }

    /// Reads every entity's component `T` by id, read only
    /// ([`RunCtx::find_component`](crate::RunCtx::find_component)).
    #[must_use]
    pub fn looks_up<T: Reflect>(mut self) -> Self {
        self.0.reads.push(lookup_access(T::type_info().name));
        self
    }

    /// Reads a component by stable name (e.g. an engine component).
    #[must_use]
    pub fn reads_named(mut self, name: &str) -> Self {
        self.0.reads.push(name.to_owned());
        self
    }

    /// Writes a component by stable name.
    #[must_use]
    pub fn writes_named(mut self, name: &str) -> Self {
        self.0.writes.push(name.to_owned());
        self
    }

    /// Runs after processor `name`.
    #[must_use]
    pub fn after(mut self, name: &str) -> Self {
        self.0.after.push(name.to_owned());
        self
    }

    /// Runs before processor `name`.
    #[must_use]
    pub fn before(mut self, name: &str) -> Self {
        self.0.before.push(name.to_owned());
        self
    }

    /// Runs on the server (and standalone) only, never on clients (Unreal's `HasAuthority`).
    #[must_use]
    pub fn server_only(mut self) -> Self {
        self.0.side = NetSide::Server;
        self
    }

    /// Runs on clients (and standalone) only, never on the server.
    #[must_use]
    pub fn client_only(mut self) -> Self {
        self.0.side = NetSide::Client;
        self
    }

    /// Predicts on clients: runs on the server (and standalone) as usual, and on a client only over
    /// the entities it predicts, re-run after a correction. Read and write only declared
    /// components, and no clock or random numbers.
    #[must_use]
    pub fn predicted(mut self) -> Self {
        self.0.side = NetSide::Predicted;
        self
    }

    /// The finished description.
    pub fn build(self) -> ProcessorDesc {
        self.0
    }
}
