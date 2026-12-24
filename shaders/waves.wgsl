// Waves: move the sliders on the right or edit the code, and the result updates itself.

struct Params {
    speed: f32,     // @range(0, 4) @default(1)
    scale: f32,     // @range(1, 20) @default(6)
    warp: f32,      // @range(0, 3) @default(1.2)
    layers: i32,    // @range(1, 8) @default(5)
    color_a: vec3f, // @color @default(0.05, 0.1, 0.35)
    color_b: vec3f, // @color @default(1, 0.45, 0.3)
}
@group(0) @binding(1) var<uniform> params: Params;

@fragment
fn main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let aspect = frame.resolution.x / frame.resolution.y;
    var p = (uv - 0.5) * vec2f(aspect, 1.0) * params.scale;
    let t = frame.time * params.speed;

    for (var i = 1; i <= params.layers; i++) {
        let k = f32(i);
        p += params.warp / k * sin(p.yx * k * 0.7 + t * vec2f(0.6, 0.45) + k);
    }

    let v = 0.5 + 0.5 * sin(p.x + p.y);
    let glow = pow(v, 6.0) * 0.35;
    return vec4f(mix(params.color_a, params.color_b, v) + glow, 1.0);
}
