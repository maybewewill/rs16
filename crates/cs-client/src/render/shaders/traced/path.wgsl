// Path tracer for fitting the lamps to the baked light. It follows
// `common.wgsl`. All light comes from traced paths.

@group(0) @binding(9) var<storage, read_write> accum: array<vec4<f32>>;
@group(0) @binding(10) var<storage, read> probes: array<vec4<f32>>;

fn left_out(flags: u32) -> bool {
    return false;
}

// Where the sums of the probe begin, one for each emitter group. They go straight into the buffer:
// with a private array for them the driver of NVIDIA counted every lamp about 70 times.
var<private> sums: u32;

// ---- lamps ----------------------------------------------------------------------------------

fn give(group: u32, c: vec3<f32>) {
    accum[sums + group] += vec4<f32>(c, 0.0);
}

// ---- the path -------------------------------------------------------------------------------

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
            return;
        }
        if wet {
            thr *= exp(-P.water.xyz * h.t);
        }
        let flags = bitcast<u32>(geo[h.tri * 3u + 1u].w);
        if (flags & F_SKY) != 0u {
            give(1u, thr * sky_color(rd));
            if pdf < 0.0 && depth > 0u && dot(rd, P.sun_dir.xyz) > P.sun_dir.w {
                give(0u, thr / (2.0 * PI * (1.0 - P.sun_dir.w)));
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
            give(s.group, thr * s.glow * w);
        }
        if depth >= max_depth {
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
                give(0u, thr * e.rgb * trans);
            }
        }
        let l = pick_light(p);
        if any(l.c > vec3<f32>(0.0)) {
            let e = eval(q, v, l.dir);
            if e.w > 0.0 && free_to(p, l.dir, l.dist) {
                let w = select(1.0, l.pdf * l.pdf / (l.pdf * l.pdf + e.w * e.w), l.pdf > 0.0);
                give(l.group, thr * e.rgb * l.c * trans * w);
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
    sums = i * P.counts.y;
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
            give(0u, trans * dot(d, ng) / PI);
        }
        let l = pick_light(p);
        let c = dot(l.dir, ng);
        if c > 0.0 && any(l.c > vec3<f32>(0.0)) && free_to(p, l.dir, l.dist) {
            let w = select(1.0, l.pdf * l.pdf / (l.pdf * l.pdf + c * c / (PI * PI)), l.pdf > 0.0);
            give(l.group, l.c * trans * w * c / PI);
        }
        let u = vec2<f32>(rnd(), rnd());
        let r = sqrt(u.y);
        let rd = frame(ng) * vec3<f32>(cos(2.0 * PI * u.x) * r, sin(2.0 * PI * u.x) * r, sqrt(1.0 - u.y));
        path(p, rd, 1u, max(dot(rd, ng), 1e-4) / PI);
    }
}
