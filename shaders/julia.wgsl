// Фрактал Жюліа зі згладженим кольором.

struct Params {
    c: vec2f,         // @range(-1, 1) @default(-0.78, 0.14)
    zoom: f32,        // @range(0.3, 40) @default(0.7)
    center: vec2f,    // @range(-1.5, 1.5)
    iterations: u32,  // @range(16, 600) @default(220)
    animate: f32,     // @range(0, 0.1) @default(0.02)
    palette: vec3f,   // @range(0, 1) @default(0, 0.1, 0.22)
}
@group(0) @binding(1) var<uniform> params: Params;

@fragment
fn main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let aspect = frame.resolution.x / frame.resolution.y;
    var z = (uv - 0.5) * vec2f(aspect, 1.0) * 2.0 / params.zoom + params.center;
    let c = params.c + params.animate * vec2f(cos(frame.time * 0.7), sin(frame.time));

    var i = 0u;
    while i < params.iterations && dot(z, z) < 256.0 {
        z = vec2f(z.x * z.x - z.y * z.y, 2.0 * z.x * z.y) + c;
        i++;
    }
    if i >= params.iterations {
        return vec4f(0.0, 0.0, 0.0, 1.0);
    }
    let smooth_i = f32(i) - log2(log2(dot(z, z)) * 0.5);
    let color = 0.5 + 0.5 * cos(6.283 * (smooth_i * 0.025 + params.palette) + 3.0);
    return vec4f(color, 1.0);
}
