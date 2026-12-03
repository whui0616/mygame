struct Particle { pos: vec2<f32>, vel: vec2<f32>, color: u32, mat: u32, pad: vec2<u32> };
struct Params { size: vec2<f32>, gravity: f32, dt: f32, count: u32, p0: u32, p1: u32, p2: u32 };

@group(0) @binding(0) var<storage, read_write> ps: array<Particle>;
@group(0) @binding(1) var<uniform> prm: Params;

@compute @workgroup_size(256)
fn step(@builtin(global_invocation_id) gid: vec3<u32>) {
    let i = gid.x;
    if (i >= prm.count) { return; }
    var p = ps[i];
    if (p.mat == 0u) { return; } // 0 = 고정
    p.vel.y += prm.gravity;
    p.pos += p.vel * prm.dt;
    if (p.pos.y > prm.size.y - 1.0) { p.pos.y = prm.size.y - 1.0; p.vel.y *= -0.3; p.vel.x *= 0.9; }
    if (p.pos.y < 0.0) { p.pos.y = 0.0; p.vel.y = abs(p.vel.y) * 0.3; }
    if (p.pos.x < 0.0) { p.pos.x = 0.0; p.vel.x = abs(p.vel.x) * 0.3; }
    if (p.pos.x > prm.size.x - 1.0) { p.pos.x = prm.size.x - 1.0; p.vel.x = -abs(p.vel.x) * 0.3; }
    ps[i] = p;
}

struct VOut { @builtin(position) pos: vec4<f32>, @location(0) col: vec4<f32> };

@group(0) @binding(0) var<storage, read> ps_r: array<Particle>;

@vertex
fn vs_draw(@builtin(vertex_index) vi: u32) -> VOut {
    let p = ps_r[vi];
    let uv = (p.pos + 0.5) / prm.size;
    var o: VOut;
    o.pos = vec4<f32>(uv.x * 2.0 - 1.0, 1.0 - uv.y * 2.0, 0.0, 1.0);
    o.col = unpack4x8unorm(p.color);
    return o;
}

@fragment
fn fs_draw(i: VOut) -> @location(0) vec4<f32> { return i.col; }
