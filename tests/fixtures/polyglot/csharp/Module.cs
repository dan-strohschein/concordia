// The C# polyglot module (`polyglot_csharp`): the conformance module's `conf.integrate`, written
// against the WIT world `concordia:game/gameplay` through componentize-dotnet's bindings. It must
// behave bit for bit like the Rust module (`crates/concordia-script-wasm/tests/polyglot.rs`).
using System;
using System.Buffers.Binary;
using System.Collections.Generic;
using GameplayWorld.wit.Imports.concordia.game.v0_1_0;
using static GameplayWorld.wit.Imports.concordia.game.v0_1_0.ITypesImports;

namespace GameplayWorld;

public class GameplayWorldExportsImpl : IGameplayWorldExports
{
    // Type descriptions: canonical JSON of `concordia_reflect::TypeDesc`, as the Rust module declares them.
    const string Position =
        """{"name":"conf.Position","docs":"A 2D position.","shape":{"Struct":{"fields":[{"name":"x","ty":{"Named":"f32"},"docs":"X.","optional":false},{"name":"y","ty":{"Named":"f32"},"docs":"Y.","optional":false}],"deny_unknown":false}},"default":{"x":0.0,"y":0.0}}""";
    const string Velocity =
        """{"name":"conf.Velocity","docs":"A 2D velocity (units per simulated second).","shape":{"Struct":{"fields":[{"name":"x","ty":{"Named":"f32"},"docs":"X.","optional":false},{"name":"y","ty":{"Named":"f32"},"docs":"Y (not in the `layout2` build).","optional":false}],"deny_unknown":false}},"default":{"x":0.0,"y":0.0}}""";

    // A row of `conf.Position` or `conf.Velocity`: two little-endian f32, no padding.
    const int RowBytes = 8;
    const int IdBytes = 16;

    public static ModuleDesc Describe() =>
        new("polyglot_csharp", 1, [], [Position, Velocity], [], [],
            [new ProcessorDesc("conf.integrate", Phase.POST_PHYSICS, ["conf.Velocity"], ["conf.Position"], [], [], [], [], [])]);

    public static RunOutput Run(string processor, TickContext ctx, Batch batch) =>
        processor == "conf.integrate" ? Integrate(ctx, batch) : throw Fail("unknown processor");

    static RunOutput Integrate(TickContext ctx, Batch batch)
    {
        if (batch.ids.Length % IdBytes != 0) throw Fail("batch ids are not 16-byte rows");
        int rows = batch.ids.Length / IdBytes;
        byte[] velocities = Read(batch, "conf.Velocity", rows);
        byte[] positions = (byte[])Read(batch, "conf.Position", rows).Clone();
        for (int i = 0; i < rows * 2; i++)
        {
            float p = BinaryPrimitives.ReadSingleLittleEndian(positions.AsSpan(i * 4));
            float v = BinaryPrimitives.ReadSingleLittleEndian(velocities.AsSpan(i * 4));
            BinaryPrimitives.WriteSingleLittleEndian(positions.AsSpan(i * 4), p + v * ctx.dt);
        }
        return new RunOutput([new Column("conf.Position", positions)], []);
    }

    static byte[] Read(Batch batch, string name, int rows)
    {
        foreach (var column in batch.columns)
            if (column.name == name && column.data.Length == rows * RowBytes) return column.data;
        throw Fail($"{name} column is missing or malformed");
    }

    static WitException Fail(string message) => new(message, 0);
}
