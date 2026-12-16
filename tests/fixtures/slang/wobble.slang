/* concordia:material
(
    parameters: {
        "tint": (default: Color((0.9, 0.3, 0.1, 1.0)), label: Some("Tint")),
        "amplitude": (
            default: Float(0.25),
            label: Some("Wobble"),
            docs: Some("How far the surface sways along x, in metres."),
            min: Some(0.0),
            max: Some(0.5),
        ),
        "speed": (default: Float(2.0), label: Some("Speed"), min: Some(0.0), max: Some(10.0)),
    },
    drives: ["surface.base_color", "surface.roughness", "vertex.world_position_offset"],
    per_frame: true,
    max_world_position_offset: 0.5,
)
*/
// A tinted surface that sways along x (M21 21.14a's example Slang material).

void material_pixel<D : IShaderData>(ShaderCx<D> cx, MaterialParams p, inout MaterialDrives o)
{
    o.surface_base_color = p.tint;
    o.surface_roughness = 0.6;
}

float3 material_vertex<D : IShaderData>(ShaderCx<D> cx, MaterialParams p)
{
    return float3(p.amplitude * sin(cx.i.time * p.speed), 0.0, 0.0);
}
