// Puts the light on the unlit picture. The colours stay as the textures have them: what is as
// bright as the map was made for looks as it does in the normal picture.

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let p = vec2<f32>(f32((i << 1u) & 2u), f32(i & 2u));
    return vec4<f32>(p * 2.0 - 1.0, 0.0, 1.0);
}

// Depth of the relief in units, from black to white.
const RELIEF: f32 = 2.0;

struct Found {
    light: vec3<f32>,
    short: vec3<f32>,   // of fire and shots
    gloss: vec3<f32>,
};

// The light of the places of the half picture that lie on the same surface.
fn found_near(o: Spot, at: vec2<f32>) -> Found {
    let n_all = half_len();
    let src = (PING + u32(L.look.w) * 2u) * n_all;
    let mid = (at - vec2<f32>(turn(L.frame.x)) - 0.5) / f32(L.most.x);
    let base = floor(mid);
    let part = mid - base;
    var f = Found(vec3<f32>(0.0), vec3<f32>(0.0), vec3<f32>(0.0));
    var weight = 0.0;
    // The four around, and when none fits the ring outside them.
    for (var ring = 0; ring < 2 && weight < 1e-3; ring++) {
        for (var y = -ring; y <= 1 + ring; y++) {
            for (var x = -ring; x <= 1 + ring; x++) {
                let q = vec2<i32>(base) + vec2<i32>(x, y);
                if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
                    continue;
                }
                let j = u32(q.y) * L.size.z + u32(q.x);
                let e = work[SHAPE * n_all + j];
                if u32(length(e.xyz) + 0.5) != o.kind {
                    continue;
                }
                var w = 0.01;
                if ring == 0 {
                    let b = mix(1.0 - part, part, vec2<f32>(f32(x), f32(y)));
                    w = b.x * b.y + 0.01;
                }
                if o.kind == WORLD {
                    let p = P.eye.xyz + way(vec2<f32>(point_of(vec2<u32>(q))) + sample_at(0)) * e.w;
                    let off = abs(dot(o.n, p - o.p)) / (0.4 + o.z * 0.003);
                    w *= max(1.0 - off, 0.0) * step(0.8, dot(o.n, e.xyz));
                } else {
                    let off = abs(e.w - o.z);
                    // What runs away from the eye steeply has nothing as near as that.
                    let steep = select(0.0, 0.01 / (1.0 + off), L.most.y == 1u);
                    w *= max(max(1.0 - off / (3.0 + o.z * 0.01), 0.0), steep);
                }
                f.light += work[src + j].rgb * w;
                if L.frame.z > 0u {
                    f.short += work[(SHORT + 1u) * n_all + j].rgb * w;
                }
                f.gloss += work[src + n_all + j].rgb * w;
                weight += w;
            }
        }
    }
    if weight >= 1e-5 {
        f.light /= weight;
        f.short /= weight;
        f.gloss /= weight;
        return f;
    }
    // Too thin for the half picture.
    f.gloss = vec3<f32>(0.0);
    if o.kind == WORLD {
        let k = kept_soft(o.tri, part_of(o.tri, o.p));
        f.light = k.bounce + k.lamps;
        if L.most.y == 0u {
            f.light += P.group[0].rgb * k.sun * max(dot(o.n, P.sun_dir.xyz), 0.0) / PI;
        }
    } else {
        f.light = probe_light(probe_at(PROBE_COUNT - 1u), normalize(P.eye.xyz - o.p));
    }
    return f;
}

// The sun on a sample: that of its pixel, or of the one beside it that is on the same thing.
fn sun_near(o: Spot, px: vec2<i32>) -> vec3<f32> {
    var beside = array<vec2<i32>, 5>(
        vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
    var best = 1e9;
    var sun = vec3<f32>(0.0);
    for (var k = 0; k < 5; k++) {
        let q = clamp(px + beside[k], vec2<i32>(0), vec2<i32>(L.size.xy) - 1);
        let e = work[sun_part(2u) + u32(q.y) * L.size.x + u32(q.x)];
        let off = abs(e.w - o.z);
        if e.w > 0.0 && off < best {
            best = off;
            sun = e.rgb;
        }
        if best < 0.2 + o.z * 0.005 {
            break;
        }
    }
    return P.group[0].rgb * sun / PI;
}

// The light on stones, joints and rust that the texture only paints: dark is deep. The light is
// known for the flat wall, and from where it comes.
fn in_relief(o: Spot, f: Found, sun: vec3<f32>) -> vec3<f32> {
    let g0 = geo[o.tri * 3u];
    let g1 = geo[o.tri * 3u + 1u];
    let g2 = geo[o.tri * 3u + 2u];
    let m = mats[bitcast<u32>(g0.w)];
    let a0 = attr[o.tri * 3u];
    let a1 = attr[o.tri * 3u + 1u];
    let det = a0.z * a1.y - a0.w * a1.x;
    let part = part_of(o.tri, o.p);
    if m.a.w <= 0.0 || abs(det) < 1e-12 {
        return f.light + f.short + sun;
    }
    let du = (g1.xyz * a1.y - g2.xyz * a0.w) / det;
    let dv = (g2.xyz * a0.z - g1.xyz * a1.x) / det;
    // World units per texel.
    let su = max(length(du) / f32(m.tex.y), 1e-4);
    let sv = max(length(dv) / f32(m.tex.z), 1e-4);
    // Nothing smaller than a pixel.
    let to_eye = normalize(P.eye.xyz - o.p);
    let pixel = o.z * length(L.rayx.xyz) / max(dot(o.n, to_eye), 0.15);
    let fade = 1.0 - smoothstep(0.7, 2.2, pixel / min(su, sv));
    if fade <= 0.0 {
        return f.light + f.short + sun;
    }
    let sf = sample_surf(m.tex, tri_uv(o.tri, part));
    let k = m.a.w * RELIEF * fade;
    let n = normalize(o.n - normalize(du) * (sf.x * k / su) - normalize(dv) * (sf.y * k / sv));
    let turned = n - o.n;
    let kept = kept_soft(o.tri, part);
    let around = max(lum(kept.bounce + kept.lamps), 1e-7);
    let sides = along(select(o.n, -o.n, dot(o.n, cross(g1.xyz, g2.xyz)) < 0.0));
    let gain = dot(sides * kept.lean, turned) / around;
    var sum = f.light * clamp(1.0 + gain, 0.15, 2.5);
    sum += sun * clamp(1.0 + dot(turned, P.sun_dir.xyz) / max(dot(o.n, P.sun_dir.xyz), 0.2), 0.15, 2.5);
    if L.frame.z > 0u {
        var flat = 1e-9;
        var rough = 0.0;
        for (var i = 0u; i < L.frame.z; i++) {
            var to = L.lamp_at[i].xyz - o.p;
            if L.lamp_to[i].w == -1.0 {
                let way = L.lamp_to[i].xyz - L.lamp_at[i].xyz;
                to += way * clamp(-dot(to, way) / max(dot(way, way), 1.0), 0.0, 1.0);
            }
            let d2 = max(dot(to, to), 64.0);
            let d = to / sqrt(d2);
            let c = lum(L.lamp_color[i].rgb) / d2;
            flat += c * max(dot(o.n, d), 0.1);
            rough += c * max(dot(n, d), 0.0);
        }
        sum += f.short * clamp(rough / flat, 0.15, 2.5);
    }
    return sum;
}

// Only what is brighter than the textures gets weaker.
fn neutral(c: vec3<f32>) -> vec3<f32> {
    let start = 0.8;
    let peak = max(c.r, max(c.g, c.b));
    if peak <= start {
        return c;
    }
    let d = 1.0 - start;
    let top = 1.0 - d * d / (peak + d - start);
    let g = 1.0 - 1.0 / (0.12 * (peak - top) + 1.0);
    return mix(c * top / peak, vec3<f32>(top), g);
}

fn shown(c: vec3<f32>) -> vec3<f32> {
    return pow(neutral(max(c, vec3<f32>(0.0))), vec3<f32>(1.0 / 2.2));
}

// `c`: the unlit colour. Both that and the result are as the screen has them.
fn lit_solid(o: Spot, px: vec2<i32>, s: i32, c: vec3<f32>) -> vec3<f32> {
    if o.kind == SKY {
        return c;
    }
    let scale = state[0].x;
    let f = found_near(o, vec2<f32>(px) + sample_at(s));
    var light = (f.light + f.short) * scale;
    if L.most.y == 1u {
        if o.kind == WORLD {
            let sun = sun_near(o, px);
            light = (f.light + f.short + sun) * scale;
            if L.most.w == 0u {
                light = in_relief(o, f, sun) * scale;
            }
        }
    }
    var paint = pow(c, vec3<f32>(2.2));
    if L.most.z == 1u {
        paint = vec3<f32>(0.4);
    }
    if o.kind != WORLD {
        // Never quite black, as in the normal picture.
        light = max(light, vec3<f32>(L.tune.w));
        var gloss = f.gloss * scale;
        if L.most.y == 1u && o.kind == GUN {
            // A blurred picture of a bright floor on a gun that stands in the dark looks like fog
            // before it: the gun mirrors no more than its own light can stand.
            gloss *= min(1.0, 0.05 * lum(light) / max(lum(gloss), 1e-9));
        }
        return shown(paint * light + gloss);
    }
    var gloss = f.gloss * scale;
    if L.most.y == 1u {
        // Snow in the sun stays below white, so that one sees what is in it.
        let white = smoothstep(0.4, 0.65, lum(paint));
        light *= mix(1.0, min(0.85 / max(lum(light), 1e-6), 1.0), white);
        // Black paint that is not smooth stays black.
        let m = mats[bitcast<u32>(geo[o.tri * 3u].w)];
        // Tiles on a slope are the clay of a roof, those that shine lie flat or on a wall.
        let slope = abs(o.n.z) > 0.2 && abs(o.n.z) < 0.97;
        let rough = max(max(m.b.y, select(0.0, 0.25, slope)), select(0.0, m.a.x * 0.7, m.a.z > 0.1));
        gloss *= mix(1.0, clamp(lum(paint) * 10.0, 0.0, 1.0), smoothstep(0.12, 0.25, rough));
    }
    var sum = paint * light + gloss;
    if (bitcast<u32>(geo[o.tri * 3u + 1u].w) & F_EMIT) != 0u {
        let t = mats[bitcast<u32>(geo[o.tri * 3u].w)].tex;
        // A lamp has the colour of its light. One that is off is a wall like any other.
        let c = P.group[u32(mats[bitcast<u32>(geo[o.tri * 3u].w)].b.w + 0.5) - 1u].rgb;
        let on = select(0.0, 1.0, any(c > vec3<f32>(0.0)));
        var glow = sample_surf(t, tri_uv(o.tri, part_of(o.tri, o.p))).w * on;
        if L.most.y == 1u {
            // One with a dark picture does not shine white.
            let hot = mix(4.0, 1.2, mats[bitcast<u32>(geo[o.tri * 3u].w)].b.z);
            glow = max(glow, mats[bitcast<u32>(geo[o.tri * 3u].w)].b.z * on);
            sum = mix(sum, paint * hot * c / max(max(c.r, c.g), max(c.b, 1e-6)), glow);
        } else {
            sum = max(sum, paint * 1.6 * glow);
        }
    }
    return shown(sum);
}

// Water or glass before what the pixel shows.
fn behind_pane(o: Spot, tri: u32, px: vec2<i32>, s: i32, c: vec3<f32>) -> vec3<f32> {
    let rd = way(vec2<f32>(px) + sample_at(s));
    let g0 = geo[tri * 3u];
    var ng = normalize(cross(geo[tri * 3u + 1u].xyz, geo[tri * 3u + 2u].xyz));
    ng = select(ng, -ng, dot(ng, rd) > 0.0);
    let z = dot(g0.xyz - P.eye.xyz, ng) / min(dot(rd, ng), -1e-5);
    if o.kind == GUN || (o.kind != SKY && o.z < z) {
        return c;
    }
    let p = P.eye.xyz + rd * z;
    let n_all = half_len();
    let mid = (vec2<f32>(px) - vec2<f32>(turn(L.frame.x))) / f32(L.most.x);
    let base = floor(mid);
    var mirror = vec3<f32>(0.0);
    var day = vec3<f32>(0.0);
    var weight = 0.0;
    for (var k = 0u; k < 4u; k++) {
        let e2 = vec2<f32>(f32(k & 1u), f32(k >> 1u));
        let q = vec2<i32>(base + e2);
        if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
            continue;
        }
        let j = u32(q.y) * L.size.z + u32(q.x);
        let e = work[PANE * n_all + j];
        if e.w <= 0.0 || abs(e.w - z) > 2.0 + z * 0.1 {
            continue;
        }
        let b = mix(1.0 - (mid - base), mid - base, e2);
        let w = b.x * b.y + 1e-3;
        mirror += e.rgb * w;
        day += work[DAY * n_all + j].rgb * w;
        weight += w;
    }
    let scale = state[0].x;
    mirror *= scale / max(weight, 1e-6);
    day *= scale / max(weight, 1e-6);
    let m = mats[bitcast<u32>(g0.w)];
    let paint = sample_color(m.tex, tri_uv(tri, part_of(tri, p)));
    let color = paint.rgb;
    let behind = pow(c, vec3<f32>(2.2));
    let see = -normalize(rd);
    // How much of it the map paints over what is behind: all of it for the water of the world.
    let share = clamp(2.0 - 2.0 * m.b.z, 0.0, 1.0);
    let flags = bitcast<u32>(geo[tri * 3u + 1u].w);
    if (flags & F_WATER) == 0u {
        // Nothing is where its picture has a hole.
        let there = select(1.0, paint.a, (flags & F_CUT) != 0u);
        let f = glass_fresnel(abs(dot(ng, see)));
        let clean = shown(behind * glass_tint(color, m.b.z) * (1.0 - f) + mirror * f);
        // No glass, or hardly to be seen through: a wall, not a pane.
        let film = (flags & F_FILM) != 0u;
        let wall = select(smoothstep(0.5, 0.75, share), 1.0, film);
        if wall <= 0.0 {
            return mix(c, clean, there);
        }
        // The pane of a lantern has the light of the lamp in it.
        let lantern = o.kind == WORLD && (bitcast<u32>(geo[o.tri * 3u + 1u].w) & F_EMIT) != 0u;
        let least = select(0.3, 1.0, lantern);
        let painted = mix(c, shown(color * max(day, vec3<f32>(least))), share);
        return mix(c, mix(clean, painted, wall), there);
    }
    let f = schlick(0.02, abs(dot(waves_of(p, ng), see)));
    if share < 1.0 {
        // As thin as the game blends it.
        let thin = mix(c, shown(color * max(day, vec3<f32>(0.3))), share);
        return mix(thin, shown(mirror), f);
    }
    let deep = select((o.z - z) * length(rd), 1000.0, o.kind == SKY);
    let clear = exp(-P.water.xyz * max(deep, 0.0));
    // The picture of the water is what floats in it.
    if L.most.y == 1u {
        let body = color * max(day, vec3<f32>(1.0));
        return shown(mix(behind * clear * 0.5 + body * (1.0 - clear.g * 0.2), mirror, f));
    }
    let body = color * max(day, vec3<f32>(0.25));
    return shown(mix(behind * clear * 0.75 + body * (1.0 - clear.g * 0.6), mirror, f));
}

fn lit(px: vec2<i32>, s: i32, c: vec3<f32>, pane: u32) -> vec3<f32> {
    let o = spot_at(px, s);
    let solid = lit_solid(o, px, s, c);
    if pane == 0u {
        return solid;
    }
    return behind_pane(o, pane - 1u, px, s, solid);
}

@fragment
fn fs_main(@builtin(position) at: vec4<f32>) -> @location(0) vec4<f32> {
    let px = vec2<i32>(at.xy);
    let c0 = textureLoad(picture, px, 0).rgb;
    let c1 = textureLoad(picture, px, 1).rgb;
    let c2 = textureLoad(picture, px, 2).rgb;
    let c3 = textureLoad(picture, px, 3).rgb;
    let pane = textureLoad(panes, px, 0).x;
    if L.most.z == 2u {
        // Only what is painted on the walls.
        return vec4<f32>(select(vec3<f32>(1.0), c0, pane == 0u && spot_at(px, 0).kind == WORLD), 1.0);
    }
    var c = lit(px, 0, c0, pane);
    // Every sample has the same colour unless an edge goes through the pixel.
    if any(c0 != c1) || any(c0 != c2) || any(c0 != c3) {
        c = (c + lit(px, 1, c1, pane) + lit(px, 2, c2, pane) + lit(px, 3, c3, pane)) * 0.25;
    }
    return vec4<f32>(c, 1.0);
}
