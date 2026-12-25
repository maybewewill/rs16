// What every shader of the traced light shares: the scene, rays, surfaces and lamps. The box tree and
// the textures live in storage buffers, so no ray-tracing extension is needed.
//
// The file that follows says which triangles do not count: `fn left_out(flags: u32) -> bool`.

struct Params {
    inv_view_proj: mat4x4<f32>,
    eye: vec4<f32>,          // xyz, w = time
    size: vec4<u32>,         // width, height, first sample, samples per dispatch
    tile: vec4<u32>,         // x, y, first probe, max bounces
    counts: vec4<u32>,       // lights, groups, sky material, flags
    sun_dir: vec4<f32>,      // to the sun, w = cosine of the angular radius
    cell_min: vec4<f32>,     // xyz, w = size of a cell
    cell_dim: vec4<u32>,     // cells per axis, w = first word of the table
    haze: vec4<f32>,         // density, anisotropy, firefly clamp, bump scale
    water: vec4<f32>,        // absorption per unit, w = wave slope
    group: array<vec4<f32>, 64>, // colour of a unit of each emitter group
};

struct Mat {
    tex: vec4<u32>,   // first texel, width, height, flags
    a: vec4<f32>,     // roughness, reflectance at 0 degrees, metalness, bump depth in units
    b: vec4<f32>,     // clear coat (0..1), its roughness, transmission, emitter group + 1
};

struct Light {
    p: vec4<f32>,     // point: position, radius;    triangle: number, area
    d: vec4<f32>,     // spot: direction, cosine of the outer cone (-2 = all around)
    c: vec4<f32>,     // intensity, cosine of the inner cone
    k: vec4<u32>,     // kind (0 triangle, 1 point), group, -, -
};

@group(0) @binding(0) var<uniform> P: Params;
@group(0) @binding(1) var<storage, read> nodes: array<vec4<f32>>;
@group(0) @binding(2) var<storage, read> geo: array<vec4<f32>>;
@group(0) @binding(3) var<storage, read> attr: array<vec4<f32>>;
@group(0) @binding(4) var<storage, read> mats: array<Mat>;
@group(0) @binding(5) var<storage, read> texels: array<u32>;
@group(0) @binding(6) var<storage, read> surf: array<u32>;
@group(0) @binding(7) var<storage, read> lights: array<Light>;
@group(0) @binding(8) var<storage, read> cells: array<f32>;
const PI: f32 = 3.14159265;
const F_SKY: u32 = 1u;
const F_CUT: u32 = 2u;
const F_GLASS: u32 = 4u;
const F_WATER: u32 = 8u;
const F_EMIT: u32 = 16u;
const F_SMOOTH: u32 = 32u;
const F_FILM: u32 = 64u;

var<private> rng: vec2<u32>;
var<private> rays: u32;
var<private> trans: vec3<f32>;

fn rnd() -> f32 {
    rng.x = rng.x * 747796405u + rng.y;
    let w = ((rng.x >> ((rng.x >> 28u) + 4u)) ^ rng.x) * 277803737u;
    return f32(((w >> 22u) ^ w) >> 8u) * (1.0 / 16777216.0);
}

fn hash(v: u32) -> u32 {
    let s = v * 747796405u + 2891336453u;
    let w = ((s >> ((s >> 28u) + 4u)) ^ s) * 277803737u;
    return (w >> 22u) ^ w;
}

fn seed(a: u32, b: u32) {
    rng = vec2<u32>(hash(a ^ hash(b)), hash(a * 31u + b * 7919u) | 1u);
}

fn lum(c: vec3<f32>) -> f32 {
    return dot(c, vec3<f32>(0.2126, 0.7152, 0.0722));
}

// ---- textures -------------------------------------------------------------------------------

fn texel_index(t: vec4<u32>, x: i32, y: i32) -> u32 {
    let w = i32(t.y);
    let h = i32(t.z);
    let xx = u32(((x % w) + w) % w);
    let yy = u32(((y % h) + h) % h);
    return t.x + yy * t.y + xx;
}

// Colours are stored as square roots of linear values.
fn sample_color(t: vec4<u32>, uv: vec2<f32>) -> vec4<f32> {
    let p = (uv - floor(uv)) * vec2<f32>(f32(t.y), f32(t.z)) - 0.5;
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    var c = array<vec4<f32>, 4>(
        unpack4x8unorm(texels[texel_index(t, i.x, i.y)]),
        unpack4x8unorm(texels[texel_index(t, i.x + 1, i.y)]),
        unpack4x8unorm(texels[texel_index(t, i.x, i.y + 1)]),
        unpack4x8unorm(texels[texel_index(t, i.x + 1, i.y + 1)]),
    );
    let m = mix(mix(c[0], c[1], f.x), mix(c[2], c[3], f.x), f.y);
    return vec4<f32>(m.rgb * m.rgb, m.a);
}

// xy = slope of the surface, z = roughness factor, w = how much it glows.
fn sample_surf(t: vec4<u32>, uv: vec2<f32>) -> vec4<f32> {
    let p = (uv - floor(uv)) * vec2<f32>(f32(t.y), f32(t.z)) - 0.5;
    let i = vec2<i32>(floor(p));
    let f = p - floor(p);
    let a = unpack4x8unorm(surf[texel_index(t, i.x, i.y)]);
    let b = unpack4x8unorm(surf[texel_index(t, i.x + 1, i.y)]);
    let c = unpack4x8unorm(surf[texel_index(t, i.x, i.y + 1)]);
    let d = unpack4x8unorm(surf[texel_index(t, i.x + 1, i.y + 1)]);
    let m = mix(mix(a, b, f.x), mix(c, d, f.x), f.y);
    return vec4<f32>((m.xy * 255.0 - 128.0) / 64.0, m.zw);
}

fn sky_color(d: vec3<f32>) -> vec3<f32> {
    let a = abs(d);
    var face = 0u;
    var uv = vec2<f32>(0.0);
    if a.z >= a.x && a.z >= a.y {
        if d.z > 0.0 {
            face = 4u;
            uv = vec2<f32>(-d.y, d.x) / a.z;
        } else {
            face = 5u;
            uv = vec2<f32>(-d.y, -d.x) / a.z;
        }
    } else if a.x >= a.y {
        face = select(2u, 0u, d.x > 0.0);
        uv = vec2<f32>(select(d.y, -d.y, d.x > 0.0), -d.z) / a.x;
    } else {
        face = select(3u, 1u, d.y > 0.0);
        uv = vec2<f32>(select(-d.x, d.x, d.y > 0.0), -d.z) / a.y;
    }
    let t = mats[P.counts.z + face].tex;
    // Half a texel inside, or the edge would mix with the far side of the picture.
    let s = vec2<f32>(f32(t.y), f32(t.z));
    let q = clamp(uv * 0.5 + 0.5, 0.5 / s, 1.0 - 0.5 / s);
    return sample_color(t, q).rgb;
}

// ---- rays -----------------------------------------------------------------------------------

struct Hit {
    t: f32,
    tri: u32,
    uv: vec2<f32>,
};

const NONE: u32 = 0xffffffffu;

fn tri_uv(tri: u32, b: vec2<f32>) -> vec2<f32> {
    let a0 = attr[tri * 3u];
    let a1 = attr[tri * 3u + 1u];
    return a0.xy + a0.zw * b.x + a1.xy * b.y;
}

fn box_near(lo: vec3<f32>, hi: vec3<f32>, ro: vec3<f32>, inv: vec3<f32>, tmax: f32) -> f32 {
    let a = (lo - ro) * inv;
    let b = (hi - ro) * inv;
    let n = min(a, b);
    let f = max(a, b);
    let t0 = max(max(n.x, n.y), max(n.z, 0.0));
    let t1 = min(min(f.x, f.y), min(f.z, tmax));
    return select(1e30, t0, t0 <= t1);
}

// A place in the tree: an inner node, or with a count above it the first triangle of a leaf.
fn branch(first: f32, count: f32) -> u32 {
    return bitcast<u32>(first) | (min(bitcast<u32>(count), 63u) << 26u);
}

// The nearest surface. A shadow ray goes through glass and water, which dim `trans`, and with
// `first` it ends at the first surface found.
fn trace(ro: vec3<f32>, rd: vec3<f32>, tmax: f32, shadow: bool, first: bool) -> Hit {
    rays += 1u;
    var hit = Hit(tmax, NONE, vec2<f32>(0.0));
    let safe = select(rd, vec3<f32>(1e-9), abs(rd) < vec3<f32>(1e-9));
    let inv = 1.0 / safe;
    var stack: array<u32, 32>;
    var sp = 0u;
    var at = 0u;
    loop {
        if at < 0x4000000u {
            let n0 = nodes[at * 4u];
            let n1 = nodes[at * 4u + 1u];
            let n2 = nodes[at * 4u + 2u];
            let n3 = nodes[at * 4u + 3u];
            let tl = box_near(n0.xyz, n1.xyz, ro, inv, hit.t);
            let tr = box_near(n2.xyz, n3.xyz, ro, inv, hit.t);
            if min(tl, tr) < 1e29 {
                let l = branch(n0.w, n1.w);
                let r = branch(n2.w, n3.w);
                at = select(r, l, tl <= tr);
                if max(tl, tr) < 1e29 {
                    stack[sp] = select(l, r, tl <= tr);
                    sp += 1u;
                }
                continue;
            }
        } else {
            let begin = at & 0x3ffffffu;
            for (var i = begin; i < begin + (at >> 26u); i++) {
                let g1 = geo[i * 3u + 1u];
                let g2 = geo[i * 3u + 2u];
                let g0 = geo[i * 3u];
                let pv = cross(rd, g2.xyz);
                let det = dot(g1.xyz, pv);
                let id = 1.0 / det;
                let tv = ro - g0.xyz;
                let u = dot(tv, pv) * id;
                let qv = cross(tv, g1.xyz);
                let v = dot(rd, qv) * id;
                let t = dot(g2.xyz, qv) * id;
                if abs(det) < 1e-9 || u < 0.0 || v < 0.0 || u + v > 1.0 || t <= 0.0 || t >= hit.t {
                    continue;
                }
                let flags = bitcast<u32>(g1.w);
                // Nearly every triangle is plain.
                if (flags & 0xffff000eu) != 0u {
                    if left_out(flags) {
                        continue;
                    }
                    if (flags & F_CUT) != 0u {
                        let m = mats[bitcast<u32>(g0.w)].tex;
                        if sample_color(m, tri_uv(i, vec2<f32>(u, v))).a < 0.5 {
                            continue;
                        }
                    }
                    if shadow && (flags & (F_GLASS | F_WATER)) != 0u {
                        if (flags & F_WATER) != 0u {
                            // Water the map draws thin takes less.
                            let share = clamp(2.0 - 2.0 * mats[bitcast<u32>(g0.w)].b.z, 0.0, 1.0);
                            trans *= mix(vec3<f32>(1.0), vec3<f32>(0.75, 0.85, 0.8), share);
                        } else {
                            let m = mats[bitcast<u32>(g0.w)];
                            let c = sample_color(m.tex, tri_uv(i, vec2<f32>(u, v))).rgb;
                            let cs = abs(dot(rd, normalize(cross(g1.xyz, g2.xyz))));
                            trans *= glass_tint(c, m.b.z) * (1.0 - glass_fresnel(cs));
                        }
                        continue;
                    }
                }
                hit = Hit(t, i, vec2<f32>(u, v));
                if first {
                    return hit;
                }
            }
        }
        if sp == 0u {
            break;
        }
        sp -= 1u;
        at = stack[sp];
    }
    return hit;
}

fn glass_tint(c: vec3<f32>, through: f32) -> vec3<f32> {
    let m = max(max(c.r, c.g), max(c.b, 1e-3));
    return mix(c / m, vec3<f32>(1.0), 0.85) * through;
}

fn schlick(f0: f32, c: f32) -> f32 {
    let k = clamp(1.0 - c, 0.0, 1.0);
    let k2 = k * k;
    return f0 + (1.0 - f0) * k2 * k2 * k;
}

// Both sides of a thin pane.
fn glass_fresnel(c: f32) -> f32 {
    let f = schlick(0.04, c);
    return 2.0 * f / (1.0 + f);
}

// ---- surfaces -------------------------------------------------------------------------------

struct Surface {
    pos: vec3<f32>,
    ng: vec3<f32>,
    n: vec3<f32>,
    nc: vec3<f32>, // of the clear coat, which fills most of the relief
    base: vec3<f32>,
    rough: f32,
    f0: vec3<f32>,
    coat: f32,
    coat_rough: f32,
    glow: vec3<f32>,
    flags: u32,
    mat: u32,
    group: u32,
};

fn unoct(v: u32) -> vec3<f32> {
    let e = unpack2x16snorm(v);
    var n = vec3<f32>(e, 1.0 - abs(e.x) - abs(e.y));
    if n.z < 0.0 {
        let s = select(vec2<f32>(-1.0), vec2<f32>(1.0), n.xy >= vec2<f32>(0.0));
        n = vec3<f32>((1.0 - abs(n.yx)) * s, n.z);
    }
    return normalize(n);
}

fn surface(h: Hit, ro: vec3<f32>, rd: vec3<f32>) -> Surface {
    var s: Surface;
    let g0 = geo[h.tri * 3u];
    let g1 = geo[h.tri * 3u + 1u];
    let g2 = geo[h.tri * 3u + 2u];
    s.flags = bitcast<u32>(g1.w);
    s.mat = bitcast<u32>(g0.w);
    let m = mats[s.mat];
    s.pos = g0.xyz + g1.xyz * h.uv.x + g2.xyz * h.uv.y;
    s.ng = normalize(cross(g1.xyz, g2.xyz));
    let back = dot(s.ng, rd) > 0.0;
    if back {
        s.ng = -s.ng;
    }
    s.n = s.ng;
    if (s.flags & F_SMOOTH) != 0u {
        let a2 = attr[h.tri * 3u + 2u];
        let n = unoct(bitcast<u32>(a2.x)) * (1.0 - h.uv.x - h.uv.y)
            + unoct(bitcast<u32>(a2.y)) * h.uv.x + unoct(bitcast<u32>(a2.z)) * h.uv.y;
        s.n = normalize(n);
        if dot(s.n, s.ng) < 0.0 {
            s.n = -s.n;
        }
    }
    let smooth_n = s.n;
    let a0 = attr[h.tri * 3u];
    let a1 = attr[h.tri * 3u + 1u];
    let uv = a0.xy + a0.zw * h.uv.x + a1.xy * h.uv.y;
    let col = sample_color(m.tex, uv).rgb;
    let sf = sample_surf(m.tex, uv);
    // The slope of the picture's height in the directions of its axes.
    let det = a0.z * a1.y - a0.w * a1.x;
    if m.a.w * P.haze.w > 0.0 && abs(det) > 1e-12 {
        let du = (g1.xyz * a1.y - g2.xyz * a0.w) / det;
        let dv = (g2.xyz * a0.z - g1.xyz * a1.x) / det;
        // World units per texel.
        let su = max(length(du) / f32(m.tex.y), 1e-4);
        let sv = max(length(dv) / f32(m.tex.z), 1e-4);
        let k = m.a.w * P.haze.w;
        var n = s.n - normalize(du) * (sf.x * k / su) - normalize(dv) * (sf.y * k / sv);
        n = normalize(n);
        if dot(n, -rd) > 0.02 {
            s.n = n;
        }
    }
    s.nc = normalize(mix(smooth_n, s.n, 0.25));
    s.base = col * (1.0 - m.a.z);
    s.rough = clamp(m.a.x * (0.6 + 0.8 * sf.z), 0.04, 1.0);
    s.f0 = mix(vec3<f32>(m.a.y), col, m.a.z);
    s.coat = m.b.x * clamp(1.6 - 1.2 * sf.z, 0.0, 1.0);
    s.coat_rough = clamp(m.b.y * (0.6 + 0.8 * sf.z), 0.02, 1.0);
    s.group = 0u;
    s.glow = vec3<f32>(0.0);
    if (s.flags & F_EMIT) != 0u && !back {
        s.glow = col * sf.w;
        s.group = u32(m.b.w + 0.5) - 1u;
    }
    return s;
}

fn frame(n: vec3<f32>) -> mat3x3<f32> {
    let s = select(-1.0, 1.0, n.z >= 0.0);
    let a = -1.0 / (s + n.z);
    let b = n.x * n.y * a;
    return mat3x3<f32>(
        vec3<f32>(1.0 + s * n.x * n.x * a, s * b, -s * n.x),
        vec3<f32>(b, s + n.y * n.y * a, -n.y),
        n,
    );
}

fn ggx_d(a: f32, nh: f32) -> f32 {
    let a2 = a * a;
    let d = nh * nh * (a2 - 1.0) + 1.0;
    return a2 / (PI * d * d);
}

fn smith_v(a: f32, nv: f32, nl: f32) -> f32 {
    let a2 = a * a;
    let gv = nl * sqrt(nv * nv * (1.0 - a2) + a2);
    let gl = nv * sqrt(nl * nl * (1.0 - a2) + a2);
    return 0.5 / max(gv + gl, 1e-6);
}

struct Lobes {
    spec: f32,
    coat: f32,
};

fn lobes(s: Surface, nv: f32) -> Lobes {
    let fs = lum(s.f0 + (1.0 - s.f0) * schlick(0.0, nv) * (1.0 - s.rough));
    let fc = s.coat * schlick(0.04, nv);
    let d = lum(s.base);
    let sum = max(fs + fc + d, 1e-4);
    let c = select(0.0, clamp(fc / sum, 0.1, 0.8), s.coat > 0.01);
    return Lobes((1.0 - c) * clamp(fs / sum, 0.05, 0.95), c);
}

// Reflected share times cosine; w is the density `sample_dir` has for that direction.
fn eval(s: Surface, v: vec3<f32>, l: vec3<f32>) -> vec4<f32> {
    let nl = dot(s.n, l);
    let nv = max(dot(s.n, v), 1e-3);
    if nl <= 0.0 || dot(s.ng, l) <= 0.0 {
        return vec4<f32>(0.0);
    }
    let h = normalize(l + v);
    let nh = max(dot(s.n, h), 0.0);
    let vh = max(dot(v, h), 1e-4);
    let q = lobes(s, nv);
    let a = s.rough * s.rough;
    let d = ggx_d(a, nh);
    let f = s.f0 + (1.0 - s.f0) * schlick(0.0, vh) * (1.0 - 0.7 * s.rough);
    var r = s.base * (1.0 - f) / PI + f * d * smith_v(a, nv, nl);
    var pdf = q.spec * d * nh / (4.0 * vh) + (1.0 - q.spec - q.coat) * nl / PI;
    if s.coat > 0.01 {
        let ca = s.coat_rough * s.coat_rough;
        let ch = max(dot(s.nc, h), 0.0);
        let cl = max(dot(s.nc, l), 0.0);
        let cd = ggx_d(ca, ch);
        let cf = s.coat * schlick(0.04, vh);
        r = r * (1.0 - cf)
            + cf * cd * smith_v(ca, max(dot(s.nc, v), 1e-3), max(cl, 1e-4)) * cl / nl;
        pdf += q.coat * cd * ch / (4.0 * vh);
    }
    return vec4<f32>(r * nl, pdf);
}

fn sample_dir(s: Surface, v: vec3<f32>) -> vec3<f32> {
    let q = lobes(s, max(dot(s.n, v), 1e-3));
    let pick = rnd();
    let u = vec2<f32>(rnd(), rnd());
    let phi = 2.0 * PI * u.x;
    if pick < q.spec + q.coat {
        let m = frame(select(s.n, s.nc, pick < q.coat));
        let r = select(s.rough, s.coat_rough, pick < q.coat);
        let a = r * r;
        let c = sqrt((1.0 - u.y) / (1.0 + (a * a - 1.0) * u.y));
        let sn = sqrt(max(1.0 - c * c, 0.0));
        let h = m * vec3<f32>(cos(phi) * sn, sin(phi) * sn, c);
        return reflect(-v, h);
    }
    let r = sqrt(u.y);
    return frame(s.n) * vec3<f32>(cos(phi) * r, sin(phi) * r, sqrt(max(1.0 - u.y, 0.0)));
}

// ---- lamps ----------------------------------------------------------------------------------

fn cell_of(p: vec3<f32>) -> u32 {
    let c = vec3<u32>(clamp((p - P.cell_min.xyz) / P.cell_min.w, vec3<f32>(0.0), vec3<f32>(P.cell_dim.xyz) - 1.0));
    return ((c.z * P.cell_dim.y + c.y) * P.cell_dim.x + c.x) * P.counts.x;
}

fn light_share(cell: u32, i: u32) -> f32 {
    return cells[cell + i] - select(0.0, cells[cell + i - 1u], i > 0u);
}

struct LightSample {
    dir: vec3<f32>,
    dist: f32,
    c: vec3<f32>,  // light divided by the density
    pdf: f32,      // over the solid angle, 0 = a lamp no bounce can find
    group: u32,
};

fn pick_light(p: vec3<f32>) -> LightSample {
    var o = LightSample(vec3<f32>(0.0), 0.0, vec3<f32>(0.0), 0.0, 0u);
    let n = P.counts.x;
    if n == 0u {
        return o;
    }
    let cell = cell_of(p);
    let r = rnd();
    if cells[cell + n - 1u] < 0.5 {
        return o;
    }
    var lo = 0u;
    var hi = n - 1u;
    while lo < hi {
        let mid = (lo + hi) / 2u;
        if cells[cell + mid] > r {
            hi = mid;
        } else {
            lo = mid + 1u;
        }
    }
    let share = light_share(cell, lo);
    if share <= 0.0 {
        return o;
    }
    let l = lights[lo];
    o.group = l.k.y;
    if l.k.x == 0u {
        let tri = u32(l.p.x);
        let g0 = geo[tri * 3u];
        let g1 = geo[tri * 3u + 1u];
        let g2 = geo[tri * 3u + 2u];
        let su = sqrt(rnd());
        let w = rnd();
        let b = vec2<f32>(su * (1.0 - w), su * w);
        let q = g0.xyz + g1.xyz * b.x + g2.xyz * b.y;
        let d = q - p;
        let d2 = max(dot(d, d), 1e-4);
        o.dist = sqrt(d2);
        o.dir = d / o.dist;
        let c = -dot(normalize(cross(g1.xyz, g2.xyz)), o.dir);
        if c <= 1e-4 {
            return o;
        }
        let m = mats[bitcast<u32>(g0.w)].tex;
        let uv = tri_uv(tri, b);
        let e = sample_color(m, uv).rgb * sample_surf(m, uv).w;
        o.pdf = share * d2 / (l.p.y * c);
        o.c = e / o.pdf;
        return o;
    }
    // A small ball: any point of the disc that faces us.
    let to = l.p.xyz - p;
    let m = frame(normalize(-to));
    let a = 2.0 * PI * rnd();
    let r2 = l.p.w * sqrt(rnd());
    let q = l.p.xyz + m * vec3<f32>(cos(a) * r2, sin(a) * r2, 0.0);
    let d = q - p;
    let d2 = max(dot(d, d), 1.0);
    o.dist = sqrt(d2);
    o.dir = d / o.dist;
    var k = 1.0;
    if l.d.w > -1.5 {
        k = smoothstep(l.d.w, max(l.c.w, l.d.w + 1e-3), -dot(o.dir, l.d.xyz));
    }
    o.c = l.c.rgb * k / (d2 * share);
    return o;
}

// ---- sun and sky ----------------------------------------------------------------------------

fn sun_sample() -> vec3<f32> {
    let m = frame(P.sun_dir.xyz);
    let c = mix(1.0, P.sun_dir.w, rnd());
    let s = sqrt(max(1.0 - c * c, 0.0));
    let a = 2.0 * PI * rnd();
    return m * vec3<f32>(cos(a) * s, sin(a) * s, c);
}

fn sees_sky(p: vec3<f32>, d: vec3<f32>) -> bool {
    trans = vec3<f32>(1.0);
    let h = trace(p, d, 1e6, true, false);
    if h.tri == NONE {
        return false;
    }
    return (bitcast<u32>(geo[h.tri * 3u + 1u].w) & F_SKY) != 0u;
}

fn free_to(p: vec3<f32>, d: vec3<f32>, dist: f32) -> bool {
    trans = vec3<f32>(1.0);
    return trace(p, d, dist - 0.06, true, true).tri == NONE;
}

fn waves(p: vec2<f32>, t: f32) -> vec2<f32> {
    var g = vec2<f32>(0.0);
    var a = 0.9;
    var k = 0.035;
    var amp = 1.0;
    for (var i = 0; i < 7; i++) {
        let d = vec2<f32>(cos(a), sin(a));
        let ph = dot(p, d) * k + t * sqrt(k * 90.0) + f32(i) * 1.7;
        g += d * cos(ph + 0.6 * sin(ph * 0.5 + f32(i))) * amp;
        a += 2.399;
        k *= 1.62;
        amp *= 0.82;
    }
    return g;
}

