// Хмари з фрактального шуму (fbm) з викривленням координат.

struct Params {
    coverage: f32, // @range(0, 1) @default(0.5)
    softness: f32, // @range(0.05, 1) @default(0.45)
    wind: vec2f,   // @range(-1, 1) @default(0.25, 0.05)
    scale: f32,    // @range(0.5, 10) @default(3)
    octaves: i32,  // @range(1, 8) @default(6)
    sky: vec3f,    // @color @default(0.18, 0.42, 0.78)
    cloud: vec3f,  // @color @default(1, 0.97, 0.93)
}
@group(0) @binding(1) var<uniform> params: Params;

fn hash(p: vec2f) -> f32 {
    var q = fract(vec3f(p.xyx) * 0.1031);
    q += dot(q, q.yzx + 33.33);
    return fract((q.x + q.y) * q.z);
}

fn noise(p: vec2f) -> f32 {
    let i = floor(p);
    let f = fract(p);
    let u = f * f * (3.0 - 2.0 * f);
    return mix(
        mix(hash(i), hash(i + vec2f(1.0, 0.0)), u.x),
        mix(hash(i + vec2f(0.0, 1.0)), hash(i + vec2f(1.0, 1.0)), u.x),
        u.y,
    );
}

fn fbm(start: vec2f) -> f32 {
    var p = start;
    var sum = 0.0;
    var amplitude = 0.5;
    for (var i = 0; i < params.octaves; i++) {
        sum += amplitude * noise(p);
        p = mat2x2f(1.6, 1.2, -1.2, 1.6) * p + 17.0;
        amplitude *= 0.5;
    }
    return sum;
}

@fragment
fn main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let aspect = frame.resolution.x / frame.resolution.y;
    let p = uv * vec2f(aspect, 1.0) * params.scale - params.wind * frame.time;
    let q = vec2f(fbm(p), fbm(p + vec2f(5.2, 1.3) + frame.time * 0.05));
    let density = fbm(p + 1.8 * q);
    let edge = 1.0 - params.coverage;
    let amount = smoothstep(edge - params.softness * 0.5, edge + params.softness * 0.5, density + 0.05);
    let shade = mix(0.65, 1.0, smoothstep(0.2, 0.9, q.x + 0.3));
    let sky = mix(params.sky * 1.35, params.sky, uv.y);
    return vec4f(mix(sky, params.cloud * shade, amount), 1.0);
}
