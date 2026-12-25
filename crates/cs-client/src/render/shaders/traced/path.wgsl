// Path tracer for still pictures and for fitting the lamps to the baked light. It follows
// `common.wgsl`. All light comes from traced paths.

@group(0) @binding(9) var<storage, read_write> accum: array<vec4<f32>>;
@group(0) @binding(10) var<storage, read_write> aux: array<vec4<f32>>;
@group(0) @binding(11) var<storage, read> probes: array<vec4<f32>>;

const OPT_HAZE: u32 = 1u;
const OPT_PRIMARY: u32 = 2u;

fn left_out(flags: u32) -> bool {
    return false;
}

// Light of each emitter group on its own, for the calibration.
var<private> split: bool;
var<private> by_group: array<vec3<f32>, 64>;
var<private> total: vec3<f32>;
// Colour, direction and distance of the first thing seen, for the last filter.
var<private> noted: bool;
var<private> note_color: vec3<f32>;
var<private> note_shape: vec4<f32>;

fn note(color: vec3<f32>, normal: vec3<f32>) {
    if !noted {
        noted = true;
        note_color += color;
        note_shape += vec4<f32>(normal, 0.0);
    }
}

// ---- lamps ----------------------------------------------------------------------------------

fn give(group: u32, c: vec3<f32>, depth: u32) {
    if split {
        by_group[group] += c;
        return;
    }
    var v = c * P.group[group].rgb;
    if depth > 0u && P.haze.z > 0.0 {
        let l = lum(v);
        v *= min(1.0, P.haze.z / max(l, 1e-6));
    }
    total += v;
}

// ---- the path -------------------------------------------------------------------------------

fn phase(c: f32) -> f32 {
    let g = P.haze.y;
    let d = 1.0 + g * g - 2.0 * g * c;
    return (1.0 - g * g) / (4.0 * PI * d * sqrt(d));
}

// Light that dust in the air sends into the eye along a part of the ray.
fn haze(ro: vec3<f32>, rd: vec3<f32>, len: f32, thr: vec3<f32>, depth: u32) {
    let s = P.haze.x;
    let t = rnd() * len;
    let p = ro + rd * t;
    let w = thr * s * exp(-s * t) * len;
    let d = sun_sample();
    if P.group[0].w > 0.0 && sees_sky(p, d) {
        give(0u, w * trans * phase(dot(rd, d)), depth);
    }
    let l = pick_light(p);
    if any(l.c > vec3<f32>(0.0)) && free_to(p, l.dir, l.dist) {
        // One lamp close to the ray would leave a bright dot.
        give(l.group, w * trans * min(l.c * phase(dot(rd, l.dir)), vec3<f32>(1e3)), depth + 1u);
    }
}

fn path(ro0: vec3<f32>, rd0: vec3<f32>, first_depth: u32, first_pdf: f32) {
    var ro = ro0;
    var rd = rd0;
    var thr = vec3<f32>(1.0);
    var pdf = first_pdf; // of the last bounce; below 0 = a mirror or the eye
    var depth = first_depth;
    var wet = false;
    var src = ro0;
    var rough_seen = 0.0;
    let max_depth = P.tile.w;
    for (var step = 0u; step < max_depth + 10u; step++) {
        let h = trace(ro, rd, 1e6, false, false);
        if h.tri == NONE {
            note(vec3<f32>(1.0), vec3<f32>(0.0));
            return;
        }
        if step == 0u {
            note_shape.w += min(h.t, 1e5);
        }
        if (P.counts.w & OPT_HAZE) != 0u && step == 0u && !split {
            let len = min(h.t, 6000.0);
            haze(ro, rd, len, thr, depth);
            thr *= exp(-P.haze.x * len);
        }
        if wet {
            thr *= exp(-P.water.xyz * h.t);
        }
        let flags = bitcast<u32>(geo[h.tri * 3u + 1u].w);
        if (flags & F_SKY) != 0u {
            note(vec3<f32>(1.0), vec3<f32>(0.0));
            give(1u, thr * sky_color(rd), depth);
            if pdf < 0.0 && depth > 0u && dot(rd, P.sun_dir.xyz) > P.sun_dir.w {
                give(0u, thr / (2.0 * PI * (1.0 - P.sun_dir.w)), depth);
            }
            return;
        }
        var s = surface(h, ro, rd);
        let v = -rd;
        if (flags & F_WATER) != 0u {
            let w = waves(s.pos.xy, P.eye.w) * P.water.w;
            var n = normalize(vec3<f32>(-w, 1.0));
            if abs(s.ng.z) < 0.5 {
                n = s.ng;
            } else if s.ng.z < 0.0 {
                n = -n;
            }
            if dot(n, v) < 0.02 {
                n = s.ng;
            }
            let c = max(dot(n, v), 0.0);
            let eta = select(1.0 / 1.33, 1.33, wet);
            let r = refract(rd, n, eta);
            var f = schlick(0.02, c);
            if wet {
                f = select(schlick(0.02, max(dot(-r, n), 0.0)), 1.0, dot(r, r) < 0.5);
            }
            if rnd() < f {
                rd = reflect(rd, n);
                if dot(rd, s.ng) < 0.0 {
                    rd = reflect(rd, s.ng);
                }
                ro = s.pos + s.ng * 0.05;
            } else {
                rd = r;
                ro = s.pos - s.ng * 0.05;
                wet = !wet;
            }
            depth = max(depth, 1u);
            continue;
        }
        if (flags & F_GLASS) != 0u {
            let m = mats[s.mat];
            let f = glass_fresnel(abs(dot(s.ng, v)));
            var dirt = false;
            if rnd() < f {
                rd = reflect(rd, s.ng);
                ro = s.pos + s.ng * 0.05;
            } else if rnd() < m.b.z {
                let c = sample_color(m.tex, tri_uv(h.tri, h.uv)).rgb;
                thr *= glass_tint(c, 1.0);
                ro = s.pos - s.ng * 0.05;
            } else {
                dirt = true;
            }
            if !dirt {
                if depth > max_depth {
                    return;
                }
                continue;
            }
            // Dirt on the pane is a matt surface like any other.
            s.coat = 0.0;
            s.f0 = vec3<f32>(0.0);
        }
        if any(s.glow > vec3<f32>(0.0)) {
            note(vec3<f32>(1.0), vec3<f32>(0.0));
        }
        note(s.base + s.f0, s.n);
        if (flags & F_EMIT) != 0u && any(s.glow > vec3<f32>(0.0)) {
            var w = 1.0;
            if pdf >= 0.0 {
                let li = bitcast<u32>(attr[h.tri * 3u + 1u].z);
                let g1 = geo[h.tri * 3u + 1u];
                let g2 = geo[h.tri * 3u + 2u];
                let area = 0.5 * length(cross(g1.xyz, g2.xyz));
                let d = s.pos - src;
                let lp = light_share(cell_of(src), li) * dot(d, d) / max(area * dot(s.ng, v), 1e-6);
                w = pdf * pdf / (pdf * pdf + lp * lp);
            }
            give(s.group, thr * s.glow * w, depth);
        }
        if depth >= max_depth || (P.counts.w & OPT_PRIMARY) != 0u {
            return;
        }
        // Bounces need no fine reflections: this keeps bright dots away.
        var q = s;
        q.rough = max(q.rough, rough_seen);
        q.coat_rough = max(q.coat_rough, rough_seen);
        let p = s.pos + s.ng * 0.05;
        if P.group[0].w > 0.0 {
            let d = sun_sample();
            let e = eval(q, v, d);
            if e.w > 0.0 && sees_sky(p, d) {
                give(0u, thr * e.rgb * trans, depth);
            }
        }
        let l = pick_light(p);
        if any(l.c > vec3<f32>(0.0)) {
            let e = eval(q, v, l.dir);
            if e.w > 0.0 && free_to(p, l.dir, l.dist) {
                let w = select(1.0, l.pdf * l.pdf / (l.pdf * l.pdf + e.w * e.w), l.pdf > 0.0);
                give(l.group, thr * e.rgb * l.c * trans * w, depth);
            }
        }
        let d = sample_dir(q, v);
        let e = eval(q, v, d);
        if e.w <= 1e-6 {
            return;
        }
        thr *= e.rgb / e.w;
        pdf = e.w;
        rd = d;
        ro = p;
        src = p;
        rough_seen = max(rough_seen, 0.35 * min(1.0, 2.0 / max(pdf, 1e-3)));
        depth += 1u;
        if depth > 2u {
            let keep = clamp(max(thr.r, max(thr.g, thr.b)), 0.05, 0.95);
            if rnd() > keep {
                return;
            }
            thr /= keep;
        }
    }
}

@compute @workgroup_size(8, 8)
fn render(@builtin(global_invocation_id) id: vec3<u32>) {
    let px = id.xy + P.tile.xy;
    if px.x >= P.size.x || px.y >= P.size.y {
        return;
    }
    let index = px.y * P.size.x + px.x;
    var sum = vec3<f32>(0.0);
    var sq = 0.0;
    rays = 0u;
    split = false;
    note_color = vec3<f32>(0.0);
    note_shape = vec4<f32>(0.0);
    for (var i = 0u; i < P.size.w; i++) {
        seed(index, P.size.z + i);
        total = vec3<f32>(0.0);
        noted = false;
        // A tent two pixels wide.
        let a = vec2<f32>(rnd(), rnd());
        let b = vec2<f32>(rnd(), rnd());
        let at = (vec2<f32>(px) + 0.5 + (a + b - 1.0) * 0.8) / vec2<f32>(P.size.xy);
        let far = P.inv_view_proj * vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.5, 1.0);
        path(P.eye.xyz, normalize(far.xyz / far.w - P.eye.xyz), 0u, -1.0);
        if all(total == total) && all(total < vec3<f32>(1e20)) {
            sum += total;
            let l = lum(total);
            sq += l * l;
        }
    }
    accum[index] += vec4<f32>(sum, sq);
    aux[index] += vec4<f32>(note_color, f32(rays));
    aux[P.size.x * P.size.y + index] += note_shape;
}

// Colour and direction of the first surface, for the last filter.
@compute @workgroup_size(8, 8)
fn guide(@builtin(global_invocation_id) id: vec3<u32>) {
    let px = id.xy + P.tile.xy;
    if px.x >= P.size.x || px.y >= P.size.y {
        return;
    }
    let index = px.y * P.size.x + px.x;
    let at = (vec2<f32>(px) + 0.5) / vec2<f32>(P.size.xy);
    let far = P.inv_view_proj * vec4<f32>(at.x * 2.0 - 1.0, 1.0 - at.y * 2.0, 0.5, 1.0);
    let rd = normalize(far.xyz / far.w - P.eye.xyz);
    let h = trace(P.eye.xyz, rd, 1e6, false, false);
    aux[index] = vec4<f32>(f32(h.tri), h.t, 0.0, aux[index].w);
}

// The light that reaches luxels of the baked map, one sum for each emitter group.
@compute @workgroup_size(64)
fn calibrate(@builtin(global_invocation_id) id: vec3<u32>) {
    let i = id.x + P.tile.z;
    let n = arrayLength(&probes) / 2u;
    if i >= n {
        return;
    }
    let p = probes[i * 2u].xyz;
    let ng = probes[i * 2u + 1u].xyz;
    split = true;
    for (var g = 0u; g < 64u; g++) {
        by_group[g] = vec3<f32>(0.0);
    }
    for (var k = 0u; k < P.size.w; k++) {
        seed(i, P.size.z + k);
        // A white matt surface seen from in front: light / pi, straight and by a bounce.
        var s: Surface;
        s.pos = p;
        s.ng = ng;
        s.n = ng;
        s.nc = ng;
        let d = sun_sample();
        if dot(d, ng) > 0.0 && sees_sky(p, d) {
            give(0u, trans * dot(d, ng) / PI, 1u);
        }
        let l = pick_light(p);
        let c = dot(l.dir, ng);
        if c > 0.0 && any(l.c > vec3<f32>(0.0)) && free_to(p, l.dir, l.dist) {
            let w = select(1.0, l.pdf * l.pdf / (l.pdf * l.pdf + c * c / (PI * PI)), l.pdf > 0.0);
            give(l.group, l.c * trans * w * c / PI, 1u);
        }
        let u = vec2<f32>(rnd(), rnd());
        let r = sqrt(u.y);
        let rd = frame(ng) * vec3<f32>(cos(2.0 * PI * u.x) * r, sin(2.0 * PI * u.x) * r, sqrt(1.0 - u.y));
        path(p, rd, 1u, max(dot(rd, ng), 1e-4) / PI);
    }
    for (var g = 0u; g < P.counts.y; g++) {
        accum[i * P.counts.y + g] += vec4<f32>(by_group[g], f32(P.size.w));
    }
}
