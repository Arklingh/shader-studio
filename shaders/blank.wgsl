// Blank template. Add a field to Params, and its slider appears by itself.

struct Params {
    brightness: f32, // @range(0, 2) @default(1)
}
@group(0) @binding(1) var<uniform> params: Params;

@fragment
fn main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let color = vec3f(uv, 0.5 + 0.5 * sin(frame.time));
    return vec4f(color * params.brightness, 1.0);
}
