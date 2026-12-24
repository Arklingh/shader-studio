// Raymarching: a smooth blend of spheres and a torus. Hold the mouse on the preview to orbit the camera.

struct Params {
    blend: f32,      // @range(0.01, 1) @default(0.45)
    radius: f32,     // @range(0.1, 1) @default(0.55)
    distance: f32,   // @range(2, 8) @default(4)
    shadows: u32,    // @toggle @default(1)
    base: vec3f,     // @color @default(0.95, 0.4, 0.2)
    sky: vec3f,      // @color @default(0.35, 0.55, 0.85)
}
@group(0) @binding(1) var<uniform> params: Params;

fn smooth_min(a: f32, b: f32, k: f32) -> f32 {
    let h = max(k - abs(a - b), 0.0) / k;
    return min(a, b) - h * h * k * 0.25;
}

fn scene(p: vec3f) -> f32 {
    let t = frame.time;
    let a = length(p - vec3f(sin(t) * 0.9, 0.1, 0.0)) - params.radius;
    let b = length(p - vec3f(0.0, cos(t * 1.3) * 0.6 + 0.2, sin(t * 0.7) * 0.8)) - params.radius * 0.8;
    let ring = length(vec2f(length(p.xz) - 1.4, p.y)) - 0.14;
    let blob = smooth_min(smooth_min(a, b, params.blend), ring, params.blend);
    return min(blob, p.y + 1.0);
}

fn normal_at(p: vec3f) -> vec3f {
    let e = vec2f(0.001, 0.0);
    return normalize(vec3f(
        scene(p + e.xyy) - scene(p - e.xyy),
        scene(p + e.yxy) - scene(p - e.yxy),
        scene(p + e.yyx) - scene(p - e.yyx),
    ));
}

fn shadow(origin: vec3f, dir: vec3f) -> f32 {
    var light = 1.0;
    var t = 0.03;
    for (var i = 0; i < 40; i++) {
        let d = scene(origin + dir * t);
        light = min(light, 10.0 * d / t);
        t += clamp(d, 0.02, 0.25);
        if light < 0.01 || t > 6.0 { break; }
    }
    return clamp(light, 0.0, 1.0);
}

@fragment
fn main(@location(0) uv: vec2f) -> @location(0) vec4f {
    let aspect = frame.resolution.x / frame.resolution.y;
    let screen = (uv * 2.0 - 1.0) * vec2f(aspect, 1.0);

    let yaw = frame.mouse.x * 6.283 + frame.time * 0.15;
    let pitch = mix(0.1, 1.2, frame.mouse.y);
    let eye = params.distance * vec3f(cos(yaw) * cos(pitch), sin(pitch), sin(yaw) * cos(pitch));
    let forward = normalize(-eye);
    let right = normalize(cross(forward, vec3f(0.0, 1.0, 0.0)));
    let dir = normalize(forward * 1.6 + right * screen.x + cross(right, forward) * screen.y);

    // Lighting is computed in linear space, while slider colors are in sRGB.
    let base = pow(params.base, vec3f(2.2));
    let sky = pow(params.sky, vec3f(2.2));
    let background = mix(sky, vec3f(0.95), pow(1.0 - max(dir.y, 0.0), 6.0));
    var color = background;
    var t = 0.0;
    for (var i = 0; i < 128; i++) {
        let p = eye + dir * t;
        let d = scene(p);
        if d < 0.001 {
            let n = normal_at(p);
            let light = normalize(vec3f(0.6, 0.9, 0.35));
            var lit = max(dot(n, light), 0.0);
            if params.shadows != 0u { lit *= shadow(p + n * 0.01, light); }
            let checker = f32((i32(floor(p.x)) + i32(floor(p.z))) & 1) * 0.12;
            let albedo = select(base, vec3f(0.3 + checker), p.y < -0.99);
            let ambient = sky * (0.35 + 0.25 * n.y);
            let shine = pow(max(dot(reflect(dir, n), light), 0.0), 40.0) * lit * 0.6;
            color = albedo * (lit * 1.4 + ambient) + shine;
            color = mix(color, background, 1.0 - exp(-0.004 * t * t));
            break;
        }
        t += d;
        if t > 30.0 { break; }
    }
    return vec4f(pow(color / (1.0 + color * 0.35), vec3f(0.4545)), 1.0);
}
