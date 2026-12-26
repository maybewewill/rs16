// The light of a picture of the running game, by rays: for one of every four pixels, kept from
// picture to picture, and with the grain taken out.

@group(1) @binding(0) var<uniform> L: Live;
// Players and doors: [0] = count; two for each (ball; first box, boxes), then four for each box
// (three rows into the box of -1..1, colour).
@group(1) @binding(1) var<storage, read> movers: array<vec4<f32>>;
@group(1) @binding(2) var<storage, read> luxels: array<vec4<f32>>;  // place + number, direction, corners of its face
@group(1) @binding(3) var<storage, read> spots: array<vec4<f32>>;   // two for each triangle
// `KEPT` for each place of the light atlas: all light + rounds, light from walls and sky + share
// of the sun, light of the lamps; the last two again without grain, with the side they come from; that
// side with its grain.
@group(1) @binding(4) var<storage, read_write> cache: array<vec4<f32>>;
@group(1) @binding(5) var<storage, read_write> work: array<vec4<f32>>;
@group(1) @binding(6) var<storage, read_write> past: array<vec4<f32>>;
// Exposure; brightness of 576 points; light on things.
@group(1) @binding(7) var<storage, read_write> state: array<vec4<f32>>;
@group(1) @binding(8) var picture: texture_multisampled_2d<f32>;
@group(1) @binding(9) var depth: texture_depth_multisampled_2d;
@group(1) @binding(10) var ids: texture_2d<u32>;
@group(1) @binding(11) var panes: texture_2d<u32>;
// The finished picture before this one, and what it was without the sprites.
@group(1) @binding(12) var before: texture_2d<f32>;
@group(1) @binding(13) var bare: texture_2d<f32>;

override STRIDE: u32 = 1u;
override FROM: u32 = 0u;

// Parts of `past`, twice.
const P_LIGHT: u32 = 0u;  // light, pictures
const P_GLOSS: u32 = 1u;  // gloss, square of the brightness of the light
const P_SHAPE: u32 = 2u;

// ---- things that move -------------------------------------------------------------------------

struct Bump {
    t: f32,
    n: vec3<f32>,
    color: vec3<f32>,
};

// Light passes the boxes of the thing it falls on: they are wider than its skin.
var<private> own_free = false;

fn movers_hit(ro: vec3<f32>, rd: vec3<f32>, tmax: f32, stop: bool) -> Bump {
    var best = Bump(tmax, vec3<f32>(0.0), vec3<f32>(0.0));
    let count = u32(movers[0].x);
    for (var e = 0u; e < count; e++) {
        let ball = movers[1u + e * 2u];
        let to = ball.xyz - ro;
        let along = dot(to, rd);
        if along < -ball.w || along > best.t + ball.w || dot(to, to) - along * along > ball.w * ball.w {
            continue;
        }
        if own_free && dot(to, to) < ball.w * ball.w {
            continue;
        }
        let part = movers[2u + e * 2u];
        for (var b = u32(part.x); b < u32(part.x + part.y); b++) {
            let at = MOVER_BOXES + b * 4u;
            let r0 = movers[at];
            let r1 = movers[at + 1u];
            let r2 = movers[at + 2u];
            let o = vec3<f32>(dot(r0.xyz, ro) + r0.w, dot(r1.xyz, ro) + r1.w, dot(r2.xyz, ro) + r2.w);
            var d = vec3<f32>(dot(r0.xyz, rd), dot(r1.xyz, rd), dot(r2.xyz, rd));
            d = select(d, vec3<f32>(1e-9), abs(d) < vec3<f32>(1e-9));
            let near = (-sign(d) - o) / d;
            let far = (sign(d) - o) / d;
            let t0 = max(near.x, max(near.y, near.z));
            let t1 = min(far.x, min(far.y, far.z));
            // Rays that start inside a box go out: the surface drawn there is not the box's.
            if t0 <= t1 && t0 > 0.0 && t0 < best.t {
                var n = r2.xyz * -sign(d.z);
                if t0 == near.x {
                    n = r0.xyz * -sign(d.x);
                } else if t0 == near.y {
                    n = r1.xyz * -sign(d.y);
                }
                best = Bump(t0, normalize(n), movers[at + 3u].rgb);
                if stop {
                    return best;
                }
            }
        }
    }
    return best;
}

// Is a thing that moves near the way to the sun, or was it a moment ago?
fn may_shade(p: vec3<f32>) -> bool {
    let count = u32(movers[0].x);
    for (var e = 0u; e < count; e++) {
        let ball = movers[1u + e * 2u];
        let to = ball.xyz - p;
        let along = dot(to, P.sun_dir.xyz);
        // Room for a step, and for the soft edge that gets wider with the way.
        let r = ball.w + 24.0 + 0.04 * max(along, 0.0);
        if along > -r && dot(to, to) - along * along < r * r {
            return true;
        }
    }
    return false;
}

fn sky_open(p: vec3<f32>, d: vec3<f32>) -> bool {
    return movers_hit(p, d, 1e5, true).t >= 1e5 && sees_sky(p, d);
}

fn way_free(p: vec3<f32>, d: vec3<f32>, dist: f32) -> bool {
    return movers_hit(p, d, dist, true).t >= dist && free_to(p, d, dist);
}

// ---- light kept on the walls ------------------------------------------------------------------

// Glass and water mirror without a filter after them: no grain there.
var<private> even = false;

fn kept(tri: u32, b: vec2<f32>) -> vec3<f32> {
    let s0 = spots[tri * 2u];
    let s1 = spots[tri * 2u + 1u];
    let lo = bitcast<u32>(s1.z);
    let hi = bitcast<u32>(s1.w);
    if hi == 0u {
        return vec3<f32>(0.0);
    }
    if even {
        let mid = s0.xy + s0.zw * b.x + s1.xy * b.y - 0.5;
        let base = floor(mid);
        let least = vec2<i32>(vec2<u32>(lo & 0xffffu, lo >> 16u));
        let most = vec2<i32>(vec2<u32>(hi & 0xffffu, hi >> 16u));
        var sum = vec3<f32>(0.0);
        for (var k = 0u; k < 4u; k++) {
            let e = vec2<f32>(f32(k & 1u), f32(k >> 1u));
            let w = mix(1.0 - (mid - base), mid - base, e);
            let q = clamp(vec2<i32>(base + e), least, most);
            sum += cache[(u32(q.y) * L.work.w + u32(q.x)) * KEPT].rgb * w.x * w.y;
        }
        return sum;
    }
    let at = s0.xy + s0.zw * b.x + s1.xy * b.y + vec2<f32>(rnd(), rnd()) - 0.5;
    let q = clamp(vec2<i32>(floor(at)), vec2<i32>(vec2<u32>(lo & 0xffffu, lo >> 16u)),
        vec2<i32>(vec2<u32>(hi & 0xffffu, hi >> 16u)));
    return cache[(u32(q.y) * L.work.w + u32(q.x)) * KEPT].rgb;
}

// What a ray that leaves a surface sees. `lamps` = false: lamps are counted apart.
var<private> seen_at: f32;
var<private> seen_thing: bool;

fn seen(ro: vec3<f32>, rd: vec3<f32>, lamps: bool) -> vec3<f32> {
    let h = trace(ro, rd, 1e5, false, false);
    seen_at = h.t;
    let m = movers_hit(ro, rd, h.t, false);
    seen_thing = m.t < h.t;
    if h.tri == NONE {
        return vec3<f32>(0.0);
    }
    let g1 = geo[h.tri * 3u + 1u];
    let flags = bitcast<u32>(g1.w);
    let sky = (flags & F_SKY) != 0u;
    if m.t < h.t {
        seen_at = m.t;
        // The box stands for the thing: as bright as the wall behind it would make it.
        if sky {
            return m.color * sky_color(rd) * P.group[1].rgb;
        }
        return m.color * kept(h.tri, h.uv);
    }
    if sky {
        return sky_color(rd) * P.group[1].rgb;
    }
    let mat = mats[bitcast<u32>(geo[h.tri * 3u].w)];
    let uv = tri_uv(h.tri, h.uv);
    let c = sample_color(mat.tex, uv).rgb;
    // The painted colours are stronger than those of real walls; from wall to wall that adds up.
    var o = mix(vec3<f32>(lum(c)), c, L.tune.x) * kept(h.tri, h.uv) * select(1.0, 0.75, L.most.y == 1u);
    if lamps && (flags & F_EMIT) != 0u && dot(cross(g1.xyz, geo[h.tri * 3u + 2u].xyz), rd) < 0.0 {
        o += c * sample_surf(mat.tex, uv).w * P.group[u32(mat.b.w + 0.5) - 1u].rgb * (1.0 - 0.8 * mat.b.z);
    }
    return o;
}

struct Lamp {
    dir: vec3<f32>,
    dist: f32,
    c: vec3<f32>,
};

// Skin and cloth are lit a little around the edge.
var<private> skin = 0.0;

// The one of a few lamps that gives most here, still right on average.
fn best_lamp(p: vec3<f32>, n: vec3<f32>, tries: u32) -> Lamp {
    var o = Lamp(vec3<f32>(0.0), 0.0, vec3<f32>(0.0));
    var sum = 0.0;
    var mine = 0.0;
    for (var i = 0u; i < tries; i++) {
        let l = pick_light(p);
        let c = l.c * P.group[l.group].rgb * max((dot(l.dir, n) + skin) / (1.0 + skin), 0.0);
        let w = lum(c);
        sum += w;
        if w > 0.0 && rnd() * sum <= w {
            o = Lamp(l.dir, l.dist, c);
            mine = w;
        }
    }
    if mine > 0.0 {
        o.c *= sum / (f32(tries) * mine);
    }
    return o;
}

fn cos_dir(n: vec3<f32>) -> vec3<f32> {
    let a = 2.0 * PI * rnd();
    let u = rnd();
    let r = sqrt(u);
    return frame(n) * vec3<f32>(cos(a) * r, sin(a) * r, sqrt(1.0 - u));
}

fn no_spikes(c: vec3<f32>, top: f32) -> vec3<f32> {
    if !all(c == c) {
        return vec3<f32>(0.0);
    }
    return c * min(1.0, top / max(lum(c), 1e-9));
}

// The exposure; nobody has looked yet before the first picture.
fn eye() -> f32 {
    return select(state[0].x, PI, state[0].x <= 0.0);
}

fn brightest() -> f32 {
    return 6.0 / eye();
}

// Light of the map on its walls, more exact with every picture.
@compute @workgroup_size(64)
fn keep(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= L.work.y {
        return;
    }
    let i = (L.work.x + id.x) % L.frame.w;
    let at = luxels[i * 3u];
    let p = at.xyz;
    let slot = bitcast<u32>(at.w) * KEPT;
    let n = luxels[i * 3u + 1u].xyz;
    // The rounds fill the half ball evenly, each place from a start of its own.
    let turned = vec2<f32>(f32(hash(i) >> 8u), f32(hash(i + 977u) >> 8u)) / 16777216.0;
    let u = fract(turned + fract(f32(L.work.z & 0xffffu) * vec2<f32>(0.7548777, 0.5698403)));
    seed(i, L.work.z);
    var sun = vec3<f32>(0.0);
    var open = 0.0;
    var lamps = vec3<f32>(0.0);
    if P.group[0].w > 0.0 {
        let d = sun_sample();
        let c = dot(d, n);
        if c > 0.0 && sees_sky(p, d) {
            sun = P.group[0].rgb * trans * c / PI;
            open = 1.0;
        }
    }
    let l = best_lamp(p, n, 2u);
    let sides = along(n);
    var lean = vec2<f32>(0.0);
    if any(l.c > vec3<f32>(0.0)) && free_to(p, l.dir, l.dist) {
        lamps = no_spikes(l.c * trans / PI, 1e4);
        lean = (l.dir * sides) * lum(lamps) / max(dot(l.dir, n), 0.2);
    }
    let a = 2.0 * PI * u.x;
    let r = sqrt(u.y);
    let from_there = frame(n) * vec3<f32>(cos(a) * r, sin(a) * r, sqrt(1.0 - u.y));
    // A room that rays leave dark although the map has light there has a little of its own.
    let own = unpack4x8unorm(bitcast<u32>(luxels[i * 3u + 1u].w));
    let more = own.rgb * own.rgb * min(own.a * 255.0 / 126.0, 1.0) * select(0.8, 1.5, L.most.y == 1u) / PI;
    let bounce = no_spikes(seen(p, from_there, false), 1e4) + more;
    lean += (from_there * sides) * lum(bounce) / max(dot(from_there, n), 0.2);
    let old = cache[slot];
    // The first rounds see dark walls: their share fades.
    let weight = min(old.w + 1.0, f32(L.more.z));
    let part = 1.0 / weight;
    cache[slot] = vec4<f32>(mix(old.rgb, sun + lamps + bounce, part), weight);
    cache[slot + 1u] = mix(cache[slot + 1u], vec4<f32>(bounce, open), part);
    cache[slot + 2u] = mix(cache[slot + 2u], vec4<f32>(lamps, 0.0), part);
    cache[slot + 5u] = mix(cache[slot + 5u], vec4<f32>(lean, 0.0, 0.0), part);
    if L.more.w == 1u {
        return;
    }
    // What a few hundred rays leave of the grain is gone when the places around on the same wall
    // help out.
    let face = luxels[i * 3u + 2u];
    let mid = vec2<i32>(vec2<u32>(bitcast<u32>(at.w) % L.work.w, bitcast<u32>(at.w) / L.work.w));
    let least = vec2<i32>(face.xy);
    let most = vec2<i32>(face.zw);
    var b = array<f32, 3>(0.375, 0.25, 0.0625);
    var sum1 = vec3<f32>(0.0);
    var sum2 = vec3<f32>(0.0);
    var sum3 = vec2<f32>(0.0);
    var sum = 0.0;
    for (var y = -2; y <= 2; y++) {
        for (var x = -2; x <= 2; x++) {
            let q = mid + vec2<i32>(x, y);
            if any(q < least) || any(q > most) {
                continue;
            }
            let j = (u32(q.y) * L.work.w + u32(q.x)) * KEPT;
            let w = b[abs(x)] * b[abs(y)];
            sum1 += cache[j + 1u].rgb * w;
            sum2 += cache[j + 2u].rgb * w;
            sum3 += cache[j + 5u].xy * w;
            sum += w;
        }
    }
    cache[slot + 3u] = vec4<f32>(sum1, sum3.x) / sum;
    cache[slot + 4u] = vec4<f32>(sum2, sum3.y) / sum;
}

// ---- light on things --------------------------------------------------------------------------

// Players and the gun are small: the light around each is found once for all of it, from six
// sides, and changes slowly. So they carry no grain and leave no trail.
const PROBE_RAYS: u32 = 64u;
// What the rays found, and where they went: from walls and sky, then from lamps.
var<workgroup> found: array<vec3<f32>, 128>;
var<workgroup> went: array<vec3<f32>, 128>;
var<workgroup> open: array<f32, 64>;
// The same for what burns only now.
var<workgroup> burning: array<vec3<f32>, 64>;
var<workgroup> burning_at: array<vec3<f32>, 64>;

// The light of fire on a wall that is seen from `p`. The ways stay the same, so that nothing
// flickers but the fire. Shots reach things only by `splash`: they come ten times a second.
fn fire_from(p: vec3<f32>, d: vec3<f32>) -> vec3<f32> {
    let h = trace(p, d, 4000.0, false, false);
    if h.tri == NONE || (bitcast<u32>(geo[h.tri * 3u + 1u].w) & F_SKY) != 0u {
        return vec3<f32>(0.0);
    }
    var n = normalize(cross(geo[h.tri * 3u + 1u].xyz, geo[h.tri * 3u + 2u].xyz));
    n = select(n, -n, dot(n, d) > 0.0);
    let at = p + d * h.t + n;
    var sum = vec3<f32>(0.0);
    for (var k = 0u; k < L.frame.z; k++) {
        if L.lamp_color[k].w > 0.0 {
            continue;
        }
        let f = falling(k, at, n, 0.0);
        let to = f.at - at;
        let far = max(length(to), 8.0);
        if f.much > 0.01 / eye() && free_to(at, to / far, far - 1.0) {
            sum += f.c * trans;
        }
    }
    return sum * sample_color(mats[bitcast<u32>(geo[h.tri * 3u].w)].tex, tri_uv(h.tri, h.uv)).rgb;
}

@compute @workgroup_size(64)
fn probe(@builtin(workgroup_id) group: vec3<u32>, @builtin(local_invocation_index) ray: u32) {
    let me = group.x;
    let at_eye = me == PROBE_COUNT - 1u;
    let to = probe_at(me);
    if !at_eye && me >= u32(movers[0].x) {
        if ray == 0u {
            state[to] = vec4<f32>(0.0);
        }
        return;
    }
    let burns = L.frame.z > 0u;
    var p = P.eye.xyz;
    if !at_eye {
        p = movers[1u + me * 2u].xyz;
    }
    seed(me + 77u, L.frame.x);
    let turned = rnd();
    seed(me * 64u + ray, L.frame.x);
    own_free = true;
    {
        let z = 1.0 - (2.0 * f32(ray) + 1.0) / f32(PROBE_RAYS);
        let r = sqrt(1.0 - z * z);
        let a = fract(f32(ray) * 0.618034 + turned) * 2.0 * PI;
        let d = vec3<f32>(cos(a) * r, sin(a) * r, z);
        found[ray] = seen(p, d, false) * 4.0 / f32(PROBE_RAYS);
        went[ray] = d;
    }
    let l = pick_light(p);
    let c = l.c * P.group[l.group].rgb / (PI * f32(PROBE_RAYS));
    found[64u + ray] = vec3<f32>(0.0);
    went[64u + ray] = l.dir;
    // At the highest level each pixel looks for the lamps itself.
    if L.most.y == 0u && lum(c) > 0.0 && free_to(p, l.dir, l.dist) {
        found[64u + ray] = c * trans;
    }
    burning[ray] = vec3<f32>(0.0);
    if burns {
        let z = 1.0 - (2.0 * f32(ray) + 1.0) / f32(PROBE_RAYS);
        let r = sqrt(1.0 - z * z);
        let a = f32(ray) * 2.399963;
        let d = vec3<f32>(cos(a) * r, sin(a) * r, z);
        seed(ray, 5u);
        burning[ray] = fire_from(p, d) * 4.0 / f32(PROBE_RAYS);
        burning_at[ray] = d;
        seed(me * 64u + ray + 9000u, L.frame.x);
    }
    open[ray] = 0.0;
    if P.group[0].w > 0.0 && ray < 16u {
        let q = p + (vec3<f32>(rnd(), rnd(), rnd()) - 0.5) * 16.0;
        open[ray] = select(0.0, 1.0 / 16.0, sees_sky(q, P.sun_dir.xyz));
    }
    workgroupBarrier();
    if ray != 0u {
        return;
    }
    var fire: array<vec3<f32>, 6>;
    for (var k = 0u; k < 64u && burns; k++) {
        let d = burning_at[k];
        fire[select(0u, 1u, d.x < 0.0)] += burning[k] * abs(d.x);
        fire[select(2u, 3u, d.y < 0.0)] += burning[k] * abs(d.y);
        fire[select(4u, 5u, d.z < 0.0)] += burning[k] * abs(d.z);
    }
    for (var i = 0u; i < 6u; i++) {
        state[to + 8u + i] = vec4<f32>(fire[i], 0.0);
    }
    // What stood nearest in the picture before was the same thing.
    var near = 48.0;
    var prior_at = 0xffffffffu;
    let before = PROBES + (1u - (L.frame.x & 1u)) * PROBE_COUNT * PROBE;
    for (var i = select(0u, PROBE_COUNT - 1u, at_eye); i < PROBE_COUNT - select(1u, 0u, at_eye); i++) {
        let o = state[before + i * PROBE];
        if o.w > 0.5 && distance(o.xyz, p) < near {
            near = distance(o.xyz, p);
            prior_at = before + i * PROBE;
        }
    }
    let fresh = prior_at == 0xffffffffu || L.more.w == 1u;
    var side: array<vec3<f32>, 6>;
    var sun = 0.0;
    for (var k = 0u; k < 128u; k++) {
        let d = went[k];
        side[select(0u, 1u, d.x < 0.0)] += found[k] * abs(d.x);
        side[select(2u, 3u, d.y < 0.0)] += found[k] * abs(d.y);
        side[select(4u, 5u, d.z < 0.0)] += found[k] * abs(d.z);
    }
    for (var k = 0u; k < 16u; k++) {
        sun += open[k];
    }
    // The skin of a thing is as bright as the ground it stands on, not as a far window.
    let below = trace(p, vec3<f32>(0.0, 0.0, -1.0), 512.0, false, false);
    if below.tri != NONE {
        let k = kept_soft(below.tri, below.uv);
        var mean = 0.0;
        for (var i = 0u; i < 6u; i++) {
            mean += lum(side[i]) / 6.0;
        }
        let ground = lum(k.bounce + k.lamps * f32(1u - L.most.y));
        if k.any && mean > 0.0 {
            let dim = clamp(pow(ground / mean, 0.7), 0.35, 1.0);
            for (var i = 0u; i < 6u; i++) {
                side[i] *= dim;
            }
        }
    }
    let share = select(L.look.z, 1.0, fresh);
    state[to] = vec4<f32>(p, 1.0);
    if fresh {
        state[to + 1u] = vec4<f32>(sun, 0.0, 0.0, 0.0);
        for (var i = 0u; i < 6u; i++) {
            state[to + 2u + i] = vec4<f32>(side[i], 0.0);
        }
        return;
    }
    state[to + 1u] = mix(state[prior_at + 1u], vec4<f32>(sun, 0.0, 0.0, 0.0), share);
    for (var i = 0u; i < 6u; i++) {
        state[to + 2u + i] = mix(state[prior_at + 2u + i], vec4<f32>(side[i], 0.0), share);
    }
}

// Which of four neighbours this one is.
var<private> my_quarter = 0u;
// The probe of the thing a pixel shows.
var<private> my_probe = PROBES;

fn light_on_thing(p: vec3<f32>, n: vec3<f32>) -> vec3<f32> {
    var best = 1.2;
    var mine = 0xffffffffu;
    for (var e = 0u; e < u32(movers[0].x); e++) {
        let ball = movers[1u + e * 2u];
        let far = distance(ball.xyz, p) / ball.w;
        if far < best {
            best = far;
            mine = e;
        }
    }
    my_probe = probe_at(min(mine, PROBE_COUNT - 1u));
    if mine != 0xffffffffu {
        return probe_light(probe_at(mine), n);
    }
    // A weapon on the ground.
    let h = trace(p + vec3<f32>(0.0, 0.0, 6.0), vec3<f32>(0.0, 0.0, -1.0), 512.0, false, false);
    if h.tri == NONE {
        return probe_light(probe_at(PROBE_COUNT - 1u), n);
    }
    let k = kept_soft(h.tri, h.uv);
    return k.bounce + k.lamps;
}

// ---- light, for one of every four pixels ------------------------------------------------------

// The way a thing faces, from the points beside it on the side without a step.
fn facing(px: vec2<i32>, o: Spot) -> vec3<f32> {
    let l = place_at(px - vec2<i32>(1, 0), 0).p;
    let r = place_at(px + vec2<i32>(1, 0), 0).p;
    let u = place_at(px - vec2<i32>(0, 1), 0).p;
    let d = place_at(px + vec2<i32>(0, 1), 0).p;
    let dx = select(r - o.p, o.p - l, distance(l, o.p) < distance(r, o.p));
    let dy = select(d - o.p, o.p - u, distance(u, o.p) < distance(d, o.p));
    let n = normalize(cross(dy, dx) + vec3<f32>(0.0, 0.0, 1e-9));
    return select(-n, n, dot(n, P.eye.xyz - o.p) >= 0.0);
}

// Skin and steel are painted much brighter than walls: in a light place they would glow.
fn held_back(c: vec3<f32>) -> vec3<f32> {
    return c / (1.0 + 0.7 * lum(c) * state[0].x);
}

// The gun fills much of the picture, and a lamp close by would light it far more than all around.
// The original gives it the light of the floor below: it gets little more from lamps than that
// floor, and hardly another colour. `other` is how bright the rest of its light is.
fn as_on_floor(c: vec3<f32>, other: f32) -> vec3<f32> {
    let h = trace(P.eye.xyz, vec3<f32>(0.0, 0.0, -1.0), 512.0, false, false);
    if h.tri == NONE || lum(c) <= 0.0 {
        return c;
    }
    let k = kept_soft(h.tri, h.uv);
    let below = k.lamps + k.bounce;
    if !k.any || lum(below) <= 0.0 {
        return c;
    }
    let most = max(lum(below) * 1.1 - other, lum(k.lamps) * 0.6);
    let much = min(lum(c), mix(most, lum(c), 0.1));
    let own = c / lum(c);
    let its = below / lum(below);
    let off = abs(own - its);
    let far = smoothstep(0.3, 1.0, max(off.r, max(off.g, off.b)));
    return much * mix(own, its, far * 0.8);
}

fn mirror_of_pane(px: vec2<u32>, o: u32) {
    let n_all = half_len();
    let id = textureLoad(panes, px, 0).x;
    if id == 0u {
        work[PANE * n_all + o] = vec4<f32>(0.0);
        return;
    }
    let tri = id - 1u;
    let far = way(vec2<f32>(px) + 0.5);
    let rd = normalize(far);
    var ng = normalize(cross(geo[tri * 3u + 1u].xyz, geo[tri * 3u + 2u].xyz));
    ng = select(ng, -ng, dot(ng, rd) > 0.0);
    let z = dot(geo[tri * 3u].xyz - P.eye.xyz, ng) / min(dot(far, ng), -1e-5);
    let p = P.eye.xyz + far * z + ng * 0.2;
    var d = reflect(rd, ng);
    if (bitcast<u32>(geo[tri * 3u + 1u].w) & F_WATER) != 0u {
        d = reflect(rd, waves_of(p, ng));
        if dot(d, ng) < 0.02 {
            d = normalize(d + ng * (0.04 - dot(d, ng)));
        }
    }
    let share = 2.0 - 2.0 * mats[bitcast<u32>(geo[tri * 3u].w)].b.z;
    let water = (bitcast<u32>(geo[tri * 3u + 1u].w) & F_WATER) != 0u;
    var day = vec3<f32>(0.0);
    if water && share < 1.0 {
        // Thin water has the light of the ground below it.
        even = true;
        var start = p - vec3<f32>(0.0, 0.0, 0.4);
        for (var k = 0; k < 3; k++) {
            let h = trace(start, vec3<f32>(0.0, 0.0, -1.0), 1e4, false, false);
            if h.tri == NONE {
                break;
            }
            if (bitcast<u32>(geo[h.tri * 3u + 1u].w) & (F_GLASS | F_WATER)) == 0u {
                day = kept(h.tri, h.uv);
                break;
            }
            start.z -= h.t + 0.1;
        }
    } else if water {
        day = seen(p, ng, false);
        if P.group[0].w > 0.0 && sees_sky(p, P.sun_dir.xyz) {
            day += P.group[0].rgb * max(P.sun_dir.z, 0.0) / PI;
        }
    } else {
        even = true;
        day = kept(tri, part_of(tri, p));
    }
    even = false;
    work[DAY * n_all + o] = vec4<f32>(day, 0.0);
    if L.most.y == 1u {
        even = true;
        work[PANE * n_all + o] = vec4<f32>(mirrored(p, d), z);
        even = false;
        return;
    }
    work[PANE * n_all + o] = vec4<f32>(seen(p, d, true), z);
}

@compute @workgroup_size(8, 8)
fn light(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= L.size.z || id.y >= L.size.w {
        return;
    }
    let i = id.y * L.size.z + id.x;
    let px = point_of(id.xy);
    let n_all = half_len();
    seed(i, L.frame.x);
    mirror_of_pane(px, i);
    let o = spot_at(vec2<i32>(px), 0);
    work[GLOSS * n_all + i] = vec4<f32>(0.0, 0.0, 0.0, -1.0);
    work[SHORT * n_all + i] = vec4<f32>(0.0);
    if o.kind == SKY {
        work[LIGHT * n_all + i] = vec4<f32>(0.0);
        work[SHAPE * n_all + i] = vec4<f32>(0.0);
        return;
    }
    let to_eye = P.eye.xyz - o.p;
    let v = normalize(to_eye);
    var n = o.n;
    var sum = vec3<f32>(0.0);
    var lamps = vec3<f32>(0.0);
    var sun = 1.0;
    if o.kind == WORLD {
        if (bitcast<u32>(geo[o.tri * 3u + 1u].w) & F_SMOOTH) != 0u {
            let b = part_of(o.tri, o.p);
            let a2 = attr[o.tri * 3u + 2u];
            n = normalize(unoct(bitcast<u32>(a2.x)) * (1.0 - b.x - b.y)
                + unoct(bitcast<u32>(a2.y)) * b.x + unoct(bitcast<u32>(a2.z)) * b.y);
            n = select(-n, n, dot(n, o.n) >= 0.0);
        }
    } else {
        n = facing(vec2<i32>(px), o);
        own_free = true;
    }
    let p = o.p + n * 0.1 + v * (0.05 + o.z * 0.0005);
    if o.kind == WORLD {
        let k = kept_soft(o.tri, part_of(o.tri, o.p));
        if k.any {
            sum = k.bounce;
            lamps = k.lamps;
            sun = k.sun;
            // What stands close takes some of the light from around.
            if movers_hit(p, cos_dir(n), 72.0, true).t < 72.0 {
                sum = vec3<f32>(0.0);
            }
        } else {
            sum = seen(p, cos_dir(n), false);
        }
    } else if o.kind == THING {
        sum = held_back(light_on_thing(p, n));
    } else {
        let at = probe_at(PROBE_COUNT - 1u);
        my_probe = at;
        sum = held_back(probe_light(at, n) + P.group[0].rgb * max(dot(n, P.sun_dir.xyz), 0.0) / PI * state[at + 1u].x);
    }
    var gloss = vec3<f32>(0.0);
    var mirrored = -1.0;
    if o.kind != GUN && P.group[0].w > 0.0 && sun > 0.0 {
        let d = sun_sample();
        let c = dot(d, n);
        if c > 0.0 && sky_open(p, d) {
            sum += P.group[0].rgb * trans * c / PI;
        }
    }
    if L.frame.z > 0u {
        work[SHORT * n_all + i] = vec4<f32>(no_spikes(short_light(p, n, o.kind, lum(sum + lamps)), brightest() * 8.0), 0.0);
    }
    let known = sum + lamps;
    let top = brightest();
    if o.kind == WORLD {
        var traced = lamps;
        if L.more.x > 0u && lum(lamps) * state[0].x > 0.004 {
            traced = vec3<f32>(0.0);
            for (var ray = 0u; ray < L.more.x; ray++) {
                let l = best_lamp(p, n, 4u);
                if any(l.c > vec3<f32>(0.0)) && way_free(p, l.dir, l.dist) {
                    traced += l.c * trans / PI;
                }
            }
            traced = no_spikes(traced / f32(L.more.x), max(lum(lamps) * 6.0, top * 0.1));
        }
        sum += traced;
        let m = mats[bitcast<u32>(geo[o.tri * 3u].w)];
        let share = m.b.x * schlick(0.04, max(dot(n, v), 0.0)) + m.a.z * 0.1;
        if L.more.y > 0u && share > 0.012 {
            // A worn floor is no mirror.
            let rough = clamp(select(m.b.y, m.a.x, m.a.z > 0.1) * 1.5, 0.08, 0.6);
            let a = 2.0 * PI * rnd();
            let u = rnd() * 0.8;
            let r2 = rough * rough * rough * rough;
            let c = sqrt((1.0 - u) / (1.0 + (r2 - 1.0) * u));
            let s = sqrt(max(1.0 - c * c, 0.0));
            let d = reflect(-v, frame(n) * vec3<f32>(cos(a) * s, sin(a) * s, c));
            if dot(d, n) > 0.0 {
                gloss = no_spikes(seen(p, d, true), top) * share;
                mirrored = seen_at;
            }
        }
    }
    work[LIGHT * n_all + i] = vec4<f32>(no_spikes(sum, top), 1.0);
    work[GLOSS * n_all + i] = vec4<f32>(gloss, mirrored);
    work[SHAPE * n_all + i] = vec4<f32>(n * f32(o.kind), o.z);
    work[PRIOR * n_all + i] = vec4<f32>(no_spikes(known, top), 0.0);
}

// ---- the highest level ------------------------------------------------------------------------

// The way a thing faces, without the edges between its few triangles.
fn facing_soft(px: vec2<i32>, o: Spot) -> vec3<f32> {
    // On an edge the points beside it lie on two triangles and tell nothing: those around know.
    var near = facing(px, o);
    for (var k = 0; k < 4; k++) {
        let q = px + vec2<i32>(select(-3, 3, (k & 1) == 0), select(-3, 3, k < 2));
        let e = place_at(q, 0);
        if e.kind == o.kind && distance(e.p, o.p) < 3.0 {
            near += facing(q, e);
        }
    }
    let first = normalize(near + vec3<f32>(0.0, 0.0, 1e-6));
    var sum = first;
    let wide = clamp(select(3500.0, 900.0, o.kind == GUN) / max(o.z, 1.0), 1.0, 40.0);
    for (var k = 0; k < 16; k++) {
        let a = f32(k) * 2.399963;
        let q = px + vec2<i32>(vec2<f32>(cos(a), sin(a)) * wide * sqrt((f32(k) + 0.5) / 16.0));
        let e = place_at(q, 0);
        if e.kind != o.kind || distance(e.p, o.p) > 9.0 {
            continue;
        }
        let n = facing(q, e);
        sum += n * max(dot(n, first), 0.0);
    }
    return normalize(sum);
}

// How rough the mirror is.
var<private> dull = 0.0;

// The fire as it is drawn: a flat picture that faces the eye. What is rough only shines.
fn fire_in_mirror(ro: vec3<f32>, rd: vec3<f32>, t: f32, at: vec4<f32>, c: vec3<f32>) -> vec3<f32> {
    let scale = 1.0 / eye();
    let sharp = 1.0 - smoothstep(0.15, 0.25, dull);
    if sharp <= 0.0 {
        let to = at.xyz - ro;
        let near = length(to);
        let glow = pow(max(dot(rd, to) / max(near, 1.0), 0.0), 12.0) * min(wide_of(at) / max(near, 1.0), 1.0);
        return c + vec3<f32>(1.0, 0.45, 0.14) * scale * 0.7 * glow;
    }
    let slant = dot(rd, L.forward.xyz);
    let far = dot(at.xyz - ro, L.forward.xyz) / select(slant, 1e-4, abs(slant) < 1e-4);
    let wide = wide_of(at);
    let p = ro + rd * far;
    let off = distance(p, at.xyz) / wide;
    if far <= 0.0 || far > t + wide || off >= 1.0 {
        return c;
    }
    let edge = (1.0 - smoothstep(0.6, 1.0, off)) * sharp;
    let q = L.prev_view_proj * vec4<f32>(p, 1.0);
    let px = vec2<i32>((vec2<f32>(q.x, -q.y) / max(q.w, 1e-3) * 0.5 + 0.5) * vec2<f32>(L.size.xy));
    if q.w > 1.0 && all(px >= vec2<i32>(0)) && all(px < vec2<i32>(L.size.xy)) && place_at(px, 0).kind != GUN {
        let burns = max(textureLoad(before, px, 0).rgb - textureLoad(bare, px, 0).rgb, vec3<f32>(0.0));
        // White on the screen is more than white.
        return c + pow(burns, vec3<f32>(1.8)) * scale * (1.0 + lum(burns)) * edge;
    }
    let hot = pow(1.0 - off, 3.0);
    return c + vec3<f32>(1.0, 0.45, 0.12) * scale * 2.0 * hot * sharp;
}

fn wide_of(at: vec4<f32>) -> f32 {
    return at.w * 2.4;
}

// What a mirror shows: the picture itself where it has the players, boxes elsewhere.
fn mirrored(ro: vec3<f32>, rd: vec3<f32>) -> vec3<f32> {
    var c = seen(ro, rd, true);
    let t = seen_at;
    if seen_thing {
        let q = L.view_proj * vec4<f32>(ro + rd * t, 1.0);
        if q.w > 1.0 {
            let at = vec2<i32>((vec2<f32>(q.x, -q.y) / q.w * 0.5 + 0.5) * vec2<f32>(L.size.xy));
            if all(at >= vec2<i32>(0)) && all(at < vec2<i32>(L.size.xy)) {
                let o = place_at(at, 0);
                if o.kind == THING && abs(o.z - q.w) < 30.0 {
                    let j = (u32(at.y) / L.most.x) * L.size.z + u32(at.x) / L.most.x;
                    let old = (1u - (L.frame.x & 1u)) * 3u * half_len();
                    c = paint(at, 0) * past[old + P_LIGHT * half_len() + j].rgb;
                }
            }
        }
    }
    // A lamp is as bright in it as beside it.
    c = no_spikes(c, 5.0 / eye());
    // Fire and shots.
    for (var k = 0u; k < L.frame.z; k++) {
        let drawn = max(L.lamp_color[k].w, L.lamp_at[k].w);
        let cone = L.lamp_to[k];
        if cone.w < 0.0 || L.lamp_more[k].z > 0.0 || (cone.w > 0.0 && dot(cone.xyz, rd) > -cone.w) {
            continue;
        }
        if drawn > 8.0 && L.lamp_more[k].w > 0.0 {
            c = fire_in_mirror(ro, rd, t, vec4<f32>(L.lamp_at[k].xyz, drawn), c);
            continue;
        }
        let to = L.lamp_at[k].xyz - ro;
        let along = dot(to, rd);
        let r = max(L.lamp_at[k].w * 1.6, 4.0);
        let off = dot(to, to) - along * along;
        if along > 0.0 && along < t + r && off < r * r {
            // Hot in the middle.
            let in_it = 1.0 - off / (r * r);
            c += L.lamp_color[k].rgb / (PI * r * r) * in_it * in_it * in_it * 2.0;
        }
    }
    return c;
}

// Walls along the way of the sun face it by a rounding error: half of it would be seen from all of
// them, at the cost of every ray, for light nobody can see.
fn faces_sun(n: vec3<f32>) -> bool {
    return P.group[0].w > 0.0 && dot(P.sun_dir.xyz, n) > 0.002;
}

// How much of the sun is seen, which is a disc. `least` rays, and up to `most` where its edge is in
// the way.
fn sun_seen(p: vec3<f32>, n: vec3<f32>, least: u32, most: u32) -> vec3<f32> {
    if !faces_sun(n) {
        return vec3<f32>(0.0);
    }
    let m = frame(P.sun_dir.xyz);
    // Wider than the real one, or no edge would look soft at the size of these maps.
    let size = sqrt(max(1.0 - P.sun_dir.w * P.sun_dir.w, 0.0)) * 1.7;
    // One picture after the other fills the gaps of those before.
    let a = fract(rnd() + f32(L.frame.x % 1024u) * 0.618034) * 2.0 * PI;
    let out = fract(rnd() + f32(L.frame.x % 1024u) * 0.754878);
    var sum = vec3<f32>(0.0);
    var count = 0.0;
    var open = 0.0;
    for (var k = 0u; k < most; k++) {
        if k == least && (open == 0.0 || open == f32(least)) {
            break;
        }
        let b = a + f32(k) * 2.399963;
        let r = size * sqrt((f32(k % 3u) + fract(out + f32(k) * 0.618034)) / 3.0);
        let d = normalize(m * vec3<f32>(cos(b) * r, sin(b) * r, 1.0));
        count += 1.0;
        if sky_open(p, d) {
            sum += trans;
            open += 1.0;
        }
    }
    return sum / count;
}

// As bright as a wall gets by shots, for a picture where 1 is as painted.
const SHOT_TOP: f32 = 0.75;

// An eye that is used to the dark would see nothing but white ten times in a second: there a shot
// is not as strong.
fn lamp_power(k: u32) -> vec3<f32> {
    let c = L.lamp_color[k];
    return c.rgb * select(1.0, pow(max(eye(), 1.0), -0.6), c.w > 0.0);
}

// The gun in the hands is no thing the rays know. What the picture shows of it hides the end of its
// barrel from what is behind it.
fn gun_hides(p: vec3<f32>, at: vec3<f32>) -> bool {
    let off = rnd();
    for (var i = 0u; i < 16u; i++) {
        let q = mix(p, at, (f32(i) + off) / 16.0 * 0.92 + 0.04);
        let c = L.view_proj * vec4<f32>(q, 1.0);
        if c.w < 1.0 {
            continue;
        }
        let px = vec2<i32>((vec2<f32>(c.x, -c.y) / c.w * 0.5 + 0.5) * vec2<f32>(L.size.xy));
        if any(px < vec2<i32>(0)) || any(px >= vec2<i32>(L.size.xy)) {
            continue;
        }
        let o = place_at(px, 0);
        let deep = dot(q - P.eye.xyz, L.forward.xyz) - o.z;
        if o.kind == GUN && deep > 0.4 && deep < 5.0 {
            return true;
        }
    }
    return false;
}

// Lamps whose shadows each place looks for.
const RAYS: u32 = 1u;

struct Falling {
    at: vec3<f32>,
    k: u32,
    c: vec3<f32>,
    much: f32,
};

// A place on lamp k for `p`, and how much of its light comes from there.
fn lamp_spot(k: u32, p: vec3<f32>) -> vec4<f32> {
    let at = L.lamp_at[k];
    let to = L.lamp_to[k];
    if to.w == -1.0 {
        // As dense on a line as it looks from `p`.
        let way = to.xyz - at.xyz;
        let long = max(length(way), 1.0);
        let d = way / long;
        let near = dot(p - at.xyz, d);
        let off = max(distance(p, at.xyz + d * near), 1.0);
        let first = atan(-near / off);
        let angle = atan((long - near) / off) - first;
        let t = off * tan(first + angle * rnd());
        return vec4<f32>(at.xyz + d * (near + t), angle * (off * off + t * t) / (off * long));
    }
    if to.w == -2.0 {
        let a = 2.0 * PI * rnd();
        return vec4<f32>(at.xyz + vec3<f32>(cos(a), sin(a), 0.0) * to.x, 1.0);
    }
    var part = 1.0;
    if to.w > 0.0 {
        part = smoothstep(to.w, mix(to.w, 1.0, 0.6), dot(normalize(p - at.xyz), to.xyz));
    }
    return vec4<f32>(at.xyz, part);
}

// The light of lamp k that would fall on `p`, if nothing is in the way. `round` is 1 for what shows
// the light of a wide fire around its edge.
fn falling(k: u32, p: vec3<f32>, n: vec3<f32>, round: f32) -> Falling {
    let more = L.lamp_more[k];
    let reach = L.lamp_to[k];
    let at = lamp_spot(k, p);
    let to = at.xyz - p;
    let far = max(length(to), 8.0);
    let size = L.lamp_at[k].w;
    let soft = round * more.w * min(size * 2.0 / far, 0.8);
    // The blast of a bomb is as wide as a street, and what is beside it gets no more than its glow.
    let wide = select(min(size * size, 100.0), size * size, size > BLAST);
    var c = lamp_power(k) * at.w / (far * far + wide) * max((dot(to / far, n) + soft) / (1.0 + soft), 0.0) / PI;
    if reach.w == 0.0 && reach.x > 0.0 {
        let part = max(1.0 - far * far / (reach.x * reach.x), 0.0);
        c *= part * part;
    }
    if more.y > 0.0 {
        c /= 1.0 + lum(c) * eye() / more.y;
    }
    return Falling(at.xyz, k, c, lum(c));
}

// Light may not burn the picture of a wall away: beside a fire (`fire` = 1) it can get much
// brighter than painted, but not in the blast of a bomb, which is all around.
fn not_white(c: vec3<f32>, bright: f32, fire: f32) -> vec3<f32> {
    let most = max(mix(1.35, 2.6, fire) - bright, 0.35);
    let much = mix(lum(c), max(c.r, max(c.g, c.b)), 0.5) * eye();
    let start = most * 0.5;
    if much <= start {
        return c;
    }
    return c * (most - start * exp(-(much - start) / start)) / much;
}

// A fire with a larger radius is the blast of a bomb.
const BLAST: f32 = 150.0;

// Light of fire, shots and the flashlight, straight and from where it falls first. `there` is how
// bright the place is without it.
fn short_light(p: vec3<f32>, n: vec3<f32>, kind: u32, there: f32) -> vec3<f32> {
    var sum = vec3<f32>(0.0);
    var fires = vec3<f32>(0.0);
    var small_fires = 0.0;
    var all_here = 1e-9;
    var shots = vec3<f32>(0.0);
    let least = 0.002 / eye();
    // Rays go to the one that matters most here, and one more to any of the others, if these are seen at
    // all beside the light that is there.
    let faint = there * 0.04;
    var chosen = array<Falling, RAYS>();
    var count = 0u;
    var rest = Falling();
    var others = 0.0;
    for (var k = 0u; k < L.frame.z; k++) {
        let more = L.lamp_more[k];
        if kind == GUN && more.z > 0.0 {
            continue;
        }
        let lamp = L.lamp_at[k];
        let much = lum(lamp_power(k)) / (dot(lamp.xyz - p, lamp.xyz - p) + lamp.w * lamp.w + 1.0);
        all_here += much;
        small_fires += select(0.0, much, more.w > 0.0 && lamp.w <= BLAST);
        var one = falling(k, p, n, select(0.0, 1.0, kind != WORLD));
        if one.much <= least {
            continue;
        }
        for (var i = 0u; i < count; i++) {
            if one.much > chosen[i].much {
                let old = chosen[i];
                chosen[i] = one;
                one = old;
            }
        }
        if count < RAYS && one.much > faint {
            chosen[count] = one;
            count++;
            continue;
        }
        others += one.much;
        if rnd() * others < one.much {
            rest = one;
        }
    }
    // What the strongest outshine needs no ray of its own.
    while count > 1u && chosen[count - 1u].much < chosen[0].much * 0.12 {
        count--;
        let one = chosen[count];
        others += one.much;
        if rnd() * others < one.much {
            rest = one;
        }
    }
    let seen_beside = there + select(0.0, chosen[0].much, count > 0u);
    if others < seen_beside * select(0.05, 0.015, L.most.y == 1u) {
        others = 0.0;
    }
    for (var i = 0u; i <= count; i++) {
        var f = rest;
        if i < count {
            f = chosen[i];
        } else if others <= 0.0 {
            break;
        } else {
            f.c *= others / f.much;
        }
        if L.lamp_to[f.k].w >= 0.0 {
            // Its shadows are as soft as it is large.
            f.at += normalize(vec3<f32>(rnd(), rnd(), rnd()) - 0.5) * L.lamp_at[f.k].w * 0.25;
        }
        let to = f.at - p;
        let far = max(length(to), 8.0);
        let d = to / far;
        let shot = L.lamp_color[f.k].w > 0.0;
        // Its own thing must not hide it: the box of a gun ends at its barrel.
        let clear = far - L.lamp_more[f.k].x;
        if free_to(p, d, far - 1.0) {
            if kind == GUN {
                if L.most.y == 1u && shot && gun_hides(p, f.at) {
                    continue;
                }
            } else if movers_hit(p, d, clear, true).t < clear {
                continue;
            }
            if shot {
                shots += f.c * trans;
            } else if L.lamp_more[f.k].w > 0.0 {
                fires += f.c * trans;
            } else {
                sum += f.c * trans;
            }
        }
    }
    // Ten shots a second must not hurt the eye: what is very near gets brighter only slowly, most
    // of all in a dark room. By night it shows on a roof in the moonlight too.
    let bright = there * eye();
    shots *= 1.0 + 3.0 * L.tune.z * smoothstep(0.03, 0.2, bright);
    let most = SHOT_TOP * mix(0.28, 1.0, smoothstep(0.0, 0.35, bright)) + L.tune.z * 2.5 * min(bright, 1.5);
    sum += shots / (1.0 + lum(shots) * eye() / most);
    // Of the places the light falls on first each pixel looks at every fourth: four neighbours see
    // them all, and `smooth_short` makes the mean of these. One tells whether a wall is between.
    var around = vec3<f32>(0.0);
    var much = 0.0;
    var asked = 0u;
    for (var k = my_quarter; k < SPLASHES && L.most.y == 1u; k += 4u) {
        let light = state[SPLASH + k * 3u + 2u].rgb;
        if light.g + light.r + light.b <= 0.0 || (kind != WORLD && state[SPLASH + k * 3u].w == 0.0) {
            continue;
        }
        let to = state[SPLASH + k * 3u].xyz - p;
        let d2 = max(dot(to, to), 1.0);
        let d = to / sqrt(d2);
        let away = max(-dot(d, state[SPLASH + k * 3u + 1u].xyz), 0.0);
        let c = light * 4.0 * max(dot(d, n), 0.0) * away / max(d2, 6400.0);
        around += c;
        much += lum(c);
        if rnd() * much < lum(c) {
            asked = k;
        }
    }
    if much > max(least, there * 0.02) {
        let to = state[SPLASH + asked * 3u].xyz - p;
        let far = max(length(to), 1.0);
        if free_to(p, to / far, far - 1.0) {
            fires += around * trans;
        }
    }
    if kind != WORLD {
        fires += held_back(probe_fire(my_probe, n));
    }
    return sum + not_white(fires, bright, small_fires / all_here);
}

const STEADY: u32 = 16u;

@compute @workgroup_size(64)
fn splash(@builtin(local_invocation_index) ray: u32) {
    let to = SPLASH + ray * 3u;
    state[to + 2u] = vec4<f32>(0.0);
    // The first ones burn for long: they keep their ways whatever flashes beside them.
    let steady = u32(L.rayy.w);
    let own = steady * STEADY;
    var k = ray / STEADY;
    var mine = STEADY;
    var nth = ray % STEADY;
    if ray >= own {
        let lamps = clamp(L.frame.z - steady, 1u, 8u);
        k = steady + (ray - own) % lamps;
        // The same ways in every picture: nothing flickers but the fire.
        mine = (SPLASHES - own) / lamps;
        nth = (ray - own) / lamps;
    }
    if k >= L.frame.z || nth >= mine || (L.lamp_to[k].w == 0.0 && L.lamp_to[k].x > 0.0) {
        return;
    }
    let i = f32(nth);
    let to_there = L.lamp_to[k];
    var start = L.lamp_at[k].xyz;
    var whole = 1.0;
    var z = 1.0 - (2.0 * i + 1.0) / f32(mine);
    if to_there.w > 0.0 {
        // The edge of the cone is soft.
        whole = (1.0 - mix(to_there.w, 1.0, 0.3)) * 0.5;
        z = 1.0 - whole * (2.0 * i + 1.0) / f32(mine);
    }
    let r = sqrt(max(1.0 - z * z, 0.0));
    var d = vec3<f32>(cos(i * 2.399963) * r, sin(i * 2.399963) * r, z);
    if to_there.w > 0.0 {
        d = frame(to_there.xyz) * d;
    } else if to_there.w == -1.0 {
        start = mix(start, to_there.xyz, fract((i + 0.5) * 0.618034));
    } else if to_there.w == -2.0 {
        start += vec3<f32>(cos(i * 1.7), sin(i * 1.7), 0.0) * to_there.x;
    }
    let h = trace(start, d, 4000.0, false, false);
    if h.tri == NONE || (bitcast<u32>(geo[h.tri * 3u + 1u].w) & F_SKY) != 0u {
        return;
    }
    var n = normalize(cross(geo[h.tri * 3u + 1u].xyz, geo[h.tri * 3u + 2u].xyz));
    n = select(n, -n, dot(n, d) > 0.0);
    let c = sample_color(mats[bitcast<u32>(geo[h.tri * 3u].w)].tex, tri_uv(h.tri, h.uv)).rgb;
    state[to] = vec4<f32>(start + d * h.t + n, select(0.0, 1.0, L.lamp_color[k].w > 0.0));
    state[to + 1u] = vec4<f32>(n, 0.0);
    // No ray looks whether somebody is in the way of this light: that of a shot would fill the
    // shadow of who fires it.
    let share = select(1.0, 0.3, L.lamp_color[k].w > 0.0);
    state[to + 2u] = vec4<f32>(lamp_power(k) * whole * share * 4.0 / f32(mine) * c / PI, 0.0);
}

struct Shine {
    share: vec3<f32>,
    rough: f32,
};

// How much a surface mirrors and how sharply, from what the game says it is made of.
fn shine_of(o: Spot, nv: f32) -> Shine {
    let g0 = geo[o.tri * 3u];
    let m = mats[bitcast<u32>(g0.w)];
    let uv = tri_uv(o.tri, part_of(o.tri, o.p));
    // Dirt and seams in the picture dull it.
    let wear = clamp(sample_surf(m.tex, uv).z * 2.0, 0.4, 1.6);
    var s = Shine(vec3<f32>(m.b.x * schlick(0.16, nv)) / wear, m.b.y * wear * mix(0.65, 1.2, smoothstep(0.18, 0.3, m.b.y)));
    if m.a.z > 0.1 {
        let c = sample_color(m.tex, uv).rgb;
        let tint = c / max(max(c.r, c.g), max(c.b, 1e-3));
        s.share += mix(vec3<f32>(1.0), tint, 0.6) * m.a.z * mix(0.35, 0.9, pow(1.0 - nv, 3.0)) / wear;
        s.rough = max(s.rough, m.a.x * 0.7);
    }
    s.share = min(s.share * L.tune.y, vec3<f32>(0.9));
    s.rough = clamp(s.rough, 0.02, 0.5);
    return s;
}

@compute @workgroup_size(8, 8)
fn light_most(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= L.size.z || id.y >= L.size.w {
        return;
    }
    let i = id.y * L.size.z + id.x;
    let px = point_of(id.xy);
    let n_all = half_len();
    my_quarter = (id.x & 1u) + (id.y & 1u) * 2u;
    seed(i, L.frame.x);
    mirror_of_pane(px, i);
    let o = spot_at(vec2<i32>(px), 0);
    work[GLOSS * n_all + i] = vec4<f32>(0.0, 0.0, 0.0, -1.0);
    work[SHORT * n_all + i] = vec4<f32>(0.0);
    if o.kind == SKY {
        work[LIGHT * n_all + i] = vec4<f32>(0.0);
        work[SHAPE * n_all + i] = vec4<f32>(0.0);
        return;
    }
    let v = normalize(P.eye.xyz - o.p);
    let world = o.kind == WORLD;
    var n = o.n;
    if !world {
        n = facing_soft(vec2<i32>(px), o);
        own_free = true;
        skin = 0.4;
    }
    let p = o.p + n * 0.1 + v * (0.05 + o.z * 0.0005);
    let top = brightest() * 2.0;
    var sun = 1.0;
    var sum = vec3<f32>(0.0);
    var lamps = vec3<f32>(0.0);
    if world {
        let k = kept_soft(o.tri, part_of(o.tri, o.p));
        if k.any {
            lamps = k.lamps;
            // What is near counts for each pixel, what is far for each place of the wall.
            let c = seen(p, cos_dir(n), false);
            let near = (c - k.bounce) * clamp(1.0 - seen_at / 160.0, 0.0, 1.0);
            sum = max(k.bounce + near, vec3<f32>(0.0));
            sun = k.sun;
        } else {
            sum = seen(p, cos_dir(n), false);
        }
    } else {
        var best = 1.2;
        var mine = PROBE_COUNT - 1u;
        for (var e = 0u; o.kind == THING && e < u32(movers[0].x); e++) {
            let ball = movers[1u + e * 2u];
            let far = distance(ball.xyz, p) / ball.w;
            if far < best {
                best = far;
                mine = e;
            }
        }
        my_probe = probe_at(mine);
        sum = probe_light(my_probe, n);
    }
    let known = sum + lamps;
    // Shadows of the sun have sharp edges: `sun_edges` draws them for every pixel, and only has to
    // know where. Things have no `sun_edges` after this.
    if sun > 0.0 {
        let seen = sun_seen(p, n, select(8u, 3u, world), select(16u, 3u, world));
        sun = lum(seen);
        if !world {
            sum += P.group[0].rgb * seen * max(dot(P.sun_dir.xyz, n), 0.0) / PI;
        }
    }
    var shine = Shine(vec3<f32>(schlick(0.05, max(dot(n, v), 0.0)) * 0.5), 0.45);
    if world {
        shine = shine_of(o, max(dot(n, v), 0.0));
    } else if o.kind == THING {
        // The eye is almost in it: no mirror.
        shine.share *= smoothstep(8.0, 24.0, o.z);
    }
    var traced = vec3<f32>(0.0);
    let count = L.more.x + select(1u, 0u, world);
    for (var ray = 0u; ray < count; ray++) {
        let l = best_lamp(p, n, 4u);
        if any(l.c > vec3<f32>(0.0)) && way_free(p, l.dir, l.dist) {
            traced += l.c * trans / PI;
        }
    }
    let most = select(top * 0.3, max(lum(lamps) * 8.0, top * 0.1), world);
    traced = no_spikes(traced / f32(count), most);
    if o.kind == GUN {
        traced = as_on_floor(traced, lum(sum));
    }
    sum += traced;
    var gloss = vec3<f32>(0.0);
    var far = -1.0;
    var blur = 0.0;
    if lum(shine.share) > 0.01 {
        let a = 2.0 * PI * rnd();
        let u = rnd() * 0.85;
        let r2 = shine.rough * shine.rough * shine.rough * shine.rough;
        let c = sqrt((1.0 - u) / (1.0 + (r2 - 1.0) * u));
        let s = sqrt(max(1.0 - c * c, 0.0));
        // A way into the surface goes out again, or its place would stay without shine.
        var d = reflect(-v, frame(n) * vec3<f32>(cos(a) * s, sin(a) * s, c));
        d -= n * min(dot(d, n) * 2.0, 0.0);
        if dot(d, n) > 0.0 {
            dull = shine.rough;
            gloss = no_spikes(mirrored(p, d), top * 2.0) * shine.share;
            far = seen_at;
            blur = shine.rough * shine.rough * far / (far + o.z) * f32(L.size.w);
        }
    }
    if L.frame.z > 0u {
        var there = lum(known);
        if world {
            there += lum(P.group[0].rgb) * sun * max(dot(P.sun_dir.xyz, n), 0.0) / PI;
        }
        work[SHORT * n_all + i] = vec4<f32>(no_spikes(short_light(p, n, o.kind, there), top * 4.0), 0.0);
    }
    work[LIGHT * n_all + i] = vec4<f32>(no_spikes(sum, top), sun);
    work[GLOSS * n_all + i] = vec4<f32>(gloss, far);
    work[SHAPE * n_all + i] = vec4<f32>(n * f32(o.kind), o.z);
    work[PRIOR * n_all + i] = vec4<f32>(no_spikes(known, top), blur);
}

// The sun for every pixel of a wall. Rays only where the places around do not agree, or did not before.
@compute @workgroup_size(8, 8)
fn sun_edges(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= L.size.xy) || P.group[0].w <= 0.0 {
        return;
    }
    let i = id.y * L.size.x + id.x;
    let px = vec2<i32>(id.xy);
    let to = sun_part(L.frame.x & 1u) + i;
    let o = spot_at(px, 0);
    if o.kind != WORLD {
        work[to] = vec4<f32>(0.0);
        return;
    }
    if !faces_sun(o.n) {
        work[to] = vec4<f32>(0.0, 32.0, 262143.0, o.z);
        return;
    }
    let n_all = half_len();
    let mid = vec2<i32>(round((vec2<f32>(px) - vec2<f32>(turn(L.frame.x))) / f32(L.most.x)));
    var least = 1.0;
    var most = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = clamp(mid + vec2<i32>(x, y), vec2<i32>(0), vec2<i32>(L.size.zw) - 1);
            let j = u32(q.y) * L.size.z + u32(q.x);
            if u32(length(work[SHAPE * n_all + j].xyz) + 0.5) == WORLD {
                let v = work[LIGHT * n_all + j].w;
                least = min(least, v);
                most = max(most, v);
            }
        }
    }
    let c = L.prev_view_proj * vec4<f32>(o.p, 1.0);
    let z = c.w;
    let back = (vec2<f32>(c.x, -c.y) / max(c.w, 1e-3) * 0.5 + 0.5) * vec2<f32>(L.size.xy) - sample_at(0);
    let base = floor(back);
    let part = back - base;
    // How much deeper the next pixel of the same wall is.
    let slope = 2.0 * o.z * (abs(dot(o.n, L.rayx.xyz)) + abs(dot(o.n, L.rayy.xyz)))
        / max(abs(dot(o.n, way(vec2<f32>(px)))), 1e-4);
    var hist = vec2<f32>(0.0);
    var weight = 0.0;
    var nearest = 0.0;
    var tint = 0.0;
    for (var k = 0u; k < 4u && z > 0.0 && L.more.w == 0u; k++) {
        let s = vec2<f32>(f32(k & 1u), f32(k >> 1u));
        let q = vec2<i32>(base + s);
        if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.xy)) {
            continue;
        }
        let e = work[sun_part(1u - (L.frame.x & 1u)) + u32(q.y) * L.size.x + u32(q.x)];
        if e.w <= 0.0 || abs(e.w - z) > 1.0 + z * 0.02 + slope {
            continue;
        }
        let w2 = mix(1.0 - part, part, s);
        let w = w2.x * w2.y + 1e-4;
        hist += e.xy * w;
        weight += w;
        if w > nearest {
            nearest = w;
            tint = e.z;
        }
    }
    hist /= max(weight, 1e-6);
    let known = select(least, hist.x, weight > 0.0);
    if least >= most - 0.02 && abs(known - least) < 0.02 && abs(least - 0.5) > 0.48 {
        work[to] = vec4<f32>(round(least), min(hist.y + 1.0, 32.0), 262143.0, o.z);
        return;
    }
    // Known for long: rays in every second picture are enough. Leaves in the sun make edges all over
    // the picture. Whole blocks rest in turn, a card is not faster when half of a block does.
    let block = id.xy / 8u;
    let moving = may_shade(o.p);
    let as_before = weight > 0.0 && hist.y >= 13.5 && known > least - 0.05 && known < most + 0.05;
    if as_before && ((block.x + block.y + L.frame.x) & 1u) == 1u && !moving {
        work[to] = vec4<f32>(hist.x, min(hist.y, 14.0), tint, o.z);
        return;
    }
    seed(i, 40503u);
    let v = normalize(P.eye.xyz - o.p);
    var count = min(hist.y + 1.0, 14.0);
    let from_here = o.p + o.n * 0.1 + v * (0.05 + o.z * 0.0005);
    var light = sun_seen(from_here, o.n, select(8u, 3u, count > 6.0), select(8u, 5u, count >= 14.0));
    var now = lum(light);
    // A shadow that has come or gone: what was there before would pale it and trail behind it.
    // Broken things are gone without moving, then all the places around say the same.
    let sure = least >= most - 0.02 && abs(now - least) < 0.02;
    if (moving || sure) && abs(now - hist.x) > 0.4 {
        // Few rays may all have met the same leaf by chance.
        if count > 6.0 {
            light = sun_seen(from_here, o.n, 8u, 8u);
            now = lum(light);
        }
        if abs(now - hist.x) > 0.4 {
            count = min(count, 2.0);
        }
    }
    // White where nothing came through: the places around may add some light.
    let through = select(vec3<f32>(1.0), light / max(max(light.r, light.g), max(light.b, 1e-4)), now > 0.01);
    let color = vec3<u32>(round(through * 63.0));
    if weight > 0.0 {
        now = mix(clamp(hist.x, now - 0.35, now + 0.35), now, 1.0 / count);
    }
    work[to] = vec4<f32>(now, count, f32(color.x + color.y * 64u + color.z * 4096u), o.z);
}

// Takes the grain out of the edges, not the edges.
@compute @workgroup_size(8, 8)
fn smooth_sun(@builtin(global_invocation_id) id: vec3<u32>) {
    if any(id.xy >= L.size.xy) {
        return;
    }
    let i = id.y * L.size.x + id.x;
    let from_there = sun_part(L.frame.x & 1u);
    let here = work[from_there + i];
    if P.group[0].w <= 0.0 || here.w <= 0.0 {
        work[sun_part(2u) + i] = vec4<f32>(0.0);
        return;
    }
    let n = spot_at(vec2<i32>(id.xy), 0).n;
    let p = way(vec2<f32>(id.xy)) * here.w;
    let thick = 0.3 + here.w * 0.002;
    // A pixel unlike all around it is one lucky ray.
    var least = 1.0;
    var most = 0.0;
    var count = here.y;
    for (var k = 0; k < 9; k++) {
        let q = clamp(vec2<i32>(id.xy) + vec2<i32>(k % 3, k / 3) - 1, vec2<i32>(0), vec2<i32>(L.size.xy) - 1);
        let e = work[from_there + u32(q.y) * L.size.x + u32(q.x)];
        if k != 4 && e.w > 0.0 && abs(dot(n, way(vec2<f32>(q)) * e.w - p)) < thick {
            least = min(least, e.x);
            most = max(most, e.x);
            count = min(count, e.y);
        }
    }
    let l = select(here.x, clamp(here.x, least, most), least <= most);
    var sum = l;
    if most - least > 0.01 {
        // The fewer pictures it was seen in, the more its neighbours have to say.
        let grain = 0.05 + 0.5 / sqrt(max(count, 1.0));
        // Every pixel around, or those side by side would differ like a chessboard.
        let far = select(2, select(3, 4, count < 3.0), count < 6.0);
        var weight = 1.0;
        for (var y = -far; y <= far; y++) {
            for (var x = -far; x <= far; x++) {
                let q = vec2<i32>(id.xy) + vec2<i32>(x, y);
                if (x == 0 && y == 0) || any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.xy)) {
                    continue;
                }
                let e = work[from_there + u32(q.y) * L.size.x + u32(q.x)];
                let off = abs(dot(n, way(vec2<f32>(q)) * e.w - p));
                let w = exp(-abs(e.x - l) / grain) * step(off, thick) * step(0.01, e.w);
                sum += e.x * w;
                weight += w;
            }
        }
        sum /= weight;
    }
    if sum > 0.0 {
        sum *= max(dot(n, P.sun_dir.xyz), 0.0);
    }
    let c = u32(here.z);
    let color = vec3<f32>(vec3<u32>(c & 63u, (c >> 6u) & 63u, c >> 12u)) / 63.0;
    work[sun_part(2u) + i] = vec4<f32>(sum * color, here.w);
}

// Takes the grain out of the light of fire and shots.
@compute @workgroup_size(8, 8)
fn smooth_short(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= L.size.z || id.y >= L.size.w {
        return;
    }
    let n_all = half_len();
    let i = id.y * L.size.z + id.x;
    let src = (SHORT + FROM) * n_all;
    let dst = (SHORT + 1u - FROM) * n_all;
    let shape = work[SHAPE * n_all + i];
    let kind = length(shape.xyz);
    if kind < 0.5 {
        work[dst + i] = vec4<f32>(0.0);
        return;
    }
    let n = shape.xyz / kind;
    let wide = f32(L.most.x);
    let p = way(vec2<f32>(id.xy) * wide) * shape.w;
    var sum = work[src + i].rgb * 0.25;
    var weight = 0.25;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = vec2<i32>(id.xy) + vec2<i32>(x, y) * i32(STRIDE);
            if (x == 0 && y == 0) || any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
                continue;
            }
            let j = u32(q.y) * L.size.z + u32(q.x);
            let e = work[SHAPE * n_all + j];
            if abs(length(e.xyz) - kind) > 0.4 {
                continue;
            }
            let off = abs(dot(n, way(vec2<f32>(q) * wide) * e.w - p));
            let w = select(0.125, 0.0625, x != 0 && y != 0)
                * pow(max(dot(n, e.xyz) / kind, 0.0), 16.0) * exp(-off / (0.5 + shape.w * 0.003));
            sum += work[src + j].rgb * w;
            weight += w;
        }
    }
    work[dst + i] = vec4<f32>(sum / weight, 0.0);
}

// ---- the light of the pictures before ---------------------------------------------------------

fn alike(a: vec4<f32>, b: vec4<f32>, want: f32) -> bool {
    let la = length(a.xyz);
    let lb = length(b.xyz);
    if lb < 0.5 || abs(la - lb) > 0.4 {
        return false;
    }
    return abs(b.w - want) < 1.0 + want * 0.02 && dot(a.xyz, b.xyz) > 0.9 * la * lb;
}

@compute @workgroup_size(8, 8)
fn remember(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= L.size.z || id.y >= L.size.w {
        return;
    }
    let n_all = half_len();
    let i = id.y * L.size.z + id.x;
    let fresh = (L.frame.x & 1u) * 3u * n_all + i;
    let old = (1u - (L.frame.x & 1u)) * 3u * n_all;
    let shape = work[SHAPE * n_all + i];
    let now = work[LIGHT * n_all + i].rgb;
    let gloss = work[GLOSS * n_all + i];
    let kind = u32(length(shape.xyz) + 0.5);
    past[fresh + P_SHAPE * n_all] = shape;
    if kind == SKY || (kind == GUN && L.most.y == 0u) {
        past[fresh + P_LIGHT * n_all] = vec4<f32>(now, 1.0);
        past[fresh + P_GLOSS * n_all] = vec4<f32>(0.0);
        work[PING * n_all + i] = vec4<f32>(now, 0.0);
        work[(PING + 1u) * n_all + i] = vec4<f32>(0.0, 0.0, 0.0, -1.0);
        return;
    }
    let at = vec2<f32>(point_of(id.xy)) + sample_at(0);
    let p = P.eye.xyz + way(at) * shape.w;
    let before = vec2<f32>(turn(L.frame.x - 1u)) + sample_at(0);
    // The sum over what is around, against light that is no longer there.
    var m1 = vec3<f32>(0.0);
    var m2 = vec3<f32>(0.0);
    var near = 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = vec2<i32>(id.xy) + vec2<i32>(x, y);
            if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
                continue;
            }
            let j = u32(q.y) * L.size.z + u32(q.x);
            if u32(length(work[SHAPE * n_all + j].xyz) + 0.5) != kind {
                continue;
            }
            let a = work[LIGHT * n_all + j].rgb;
            m1 += a;
            m2 += a * a;
            near += 1.0;
        }
    }
    m1 /= near;
    let dev = sqrt(max(m2 / near - m1 * m1, vec3<f32>(0.0)));
    let prior = work[PRIOR * n_all + i].rgb;
    var hist = vec4<f32>(0.0);
    var hsq = 0.0;
    var weight = 0.0;
    let c = L.prev_view_proj * vec4<f32>(p, 1.0);
    if c.w > 0.0 && L.more.w == 0u {
        let back = ((vec2<f32>(c.x, -c.y) / c.w * 0.5 + 0.5) * vec2<f32>(L.size.xy) - before) / f32(L.most.x);
        // The gun goes with the eye.
        let base = select(floor(back), vec2<f32>(id.xy), kind == GUN);
        let part = select(back - base, vec2<f32>(0.0), kind == GUN);
        for (var k = 0u; k < 4u; k++) {
            let s = vec2<f32>(f32(k & 1u), f32(k >> 1u));
            let q = vec2<i32>(base + s);
            if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
                continue;
            }
            let j = old + u32(q.y) * L.size.z + u32(q.x);
            if !alike(shape, past[j + P_SHAPE * n_all], select(c.w, shape.w, kind == GUN)) {
                continue;
            }
            let w2 = mix(1.0 - part, part, s);
            let w = max(w2.x * w2.y, 1e-3);
            hist += past[j + P_LIGHT * n_all] * w;
            hsq += past[j + P_GLOSS * n_all].w * w;
            weight += w;
        }
    }
    let l = lum(now);
    var count = 1.0;
    var before_light = prior;
    var before_sq = lum(prior) * lum(prior);
    if weight > 0.0 {
        hist /= weight;
        before_light = clamp(hist.rgb, min(m1 - dev * 1.6, prior), max(m1 + dev * 1.6, prior));
        before_sq = hsq / weight;
        count = min(hist.w + 1.0, select(8.0, f32(L.frame.y), kind == WORLD));
    } else {
        // New in the picture: what is known around it is a good start. One place alone has the
        // grain of its one ray.
        count = select(4.0, 8.0, kind == WORLD);
        var all = vec4<f32>(prior, 1.0);
        for (var k = 0; k < 25; k++) {
            let q = vec2<i32>(id.xy) + vec2<i32>(k % 5, k / 5) - 2;
            if k == 12 || any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
                continue;
            }
            let j = u32(q.y) * L.size.z + u32(q.x);
            let e = work[SHAPE * n_all + j].xyz;
            if dot(e, shape.xyz) > (f32(kind) - 0.1) * f32(kind) && u32(length(e) + 0.5) == kind {
                all += vec4<f32>(work[PRIOR * n_all + j].rgb, 1.0);
            }
        }
        before_light = all.rgb / all.w;
        before_sq = lum(before_light) * lum(before_light);
    }
    let a = 1.0 / count;
    let out = mix(before_light, now, a);
    let sq = mix(before_sq, l * l, a);
    // The picture in a floor lies behind the floor.
    var glossy = gloss.rgb;
    if gloss.w >= 0.0 {
        let g = L.prev_view_proj * vec4<f32>(P.eye.xyz + way(at) * (shape.w + gloss.w / length(way(at))), 1.0);
        var gsum = vec3<f32>(0.0);
        var gweight = 0.0;
        if g.w > 0.0 && L.more.w == 0u {
            let gback = ((vec2<f32>(g.x, -g.y) / g.w * 0.5 + 0.5) * vec2<f32>(L.size.xy) - before) / f32(L.most.x);
            let gbase = floor(gback);
            let gpart = gback - gbase;
            for (var k = 0u; k < 4u; k++) {
                let s = vec2<f32>(f32(k & 1u), f32(k >> 1u));
                let q = vec2<i32>(gbase + s);
                if any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
                    continue;
                }
                let j = old + u32(q.y) * L.size.z + u32(q.x);
                let e = past[j + P_SHAPE * n_all];
                if u32(length(e.xyz) + 0.5) != kind || dot(e.xyz, shape.xyz) < 0.95 {
                    continue;
                }
                let w2 = mix(1.0 - gpart, gpart, s);
                let w = max(w2.x * w2.y, 1e-3);
                gsum += past[j + P_GLOSS * n_all].rgb * w;
                gweight += w;
            }
        }
        if gweight > 0.0 {
            glossy = mix(gsum / gweight, gloss.rgb, max(1.0 / count, 0.04));
        }
    }
    let mean = lum(out);
    // With a short memory the pixels around tell more about the grain.
    let own = max(sq - mean * mean, 0.0);
    let around = lum(dev) * lum(dev);
    let grain = mix(around, own, clamp(count / 8.0 - 0.5, 0.0, 1.0)) / count;
    past[fresh + P_LIGHT * n_all] = vec4<f32>(out, count);
    past[fresh + P_GLOSS * n_all] = vec4<f32>(glossy, sq);
    work[PING * n_all + i] = vec4<f32>(out, grain);
    work[(PING + 1u) * n_all + i] = vec4<f32>(glossy, select(-1.0, 1.0, gloss.w >= 0.0));
}

// ---- grain ------------------------------------------------------------------------------------

@compute @workgroup_size(8, 8)
fn smooth_light(@builtin(global_invocation_id) id: vec3<u32>) {
    if id.x >= L.size.z || id.y >= L.size.w {
        return;
    }
    let n_all = half_len();
    let i = id.y * L.size.z + id.x;
    let src = (PING + FROM * 2u) * n_all;
    let dst = (PING + (1u - FROM) * 2u) * n_all;
    let shape = work[SHAPE * n_all + i];
    let here = work[src + i];
    let gloss = work[src + n_all + i];
    let kind = u32(length(shape.xyz) + 0.5);
    if kind == SKY || (kind == GUN && L.most.y == 0u) {
        work[dst + i] = here;
        work[dst + n_all + i] = gloss;
        return;
    }
    let n = shape.xyz / f32(kind);
    let turned = vec2<f32>(turn(L.frame.x)) + sample_at(0);
    let wide = f32(L.most.x);
    let p = way(vec2<f32>(id.xy) * wide + turned) * shape.w;
    let l = lum(here.rgb);
    let spread = 2.5 * sqrt(max(here.w, 0.0)) + 0.01 * l + 1e-6;
    var sum = vec4<f32>(here.rgb, here.w) * vec4<f32>(vec3<f32>(0.25), 0.0625);
    var weight = 0.25;
    var gsum = gloss.rgb * 0.25;
    var gweight = 0.25;
    let shine = gloss.w > 0.0;
    for (var y = -1; y <= 1; y++) {
        for (var x = -1; x <= 1; x++) {
            let q = vec2<i32>(id.xy) + vec2<i32>(x, y) * i32(STRIDE);
            if (x == 0 && y == 0) || any(q < vec2<i32>(0)) || any(q >= vec2<i32>(L.size.zw)) {
                continue;
            }
            let j = u32(q.y) * L.size.z + u32(q.x);
            let e = work[SHAPE * n_all + j];
            if u32(length(e.xyz) + 0.5) != kind {
                continue;
            }
            let k = select(0.125, 0.0625, x != 0 && y != 0);
            let same = max(dot(n, e.xyz) / f32(kind), 0.0);
            var fit = k;
            if kind == WORLD {
                // On the same plane, however far along it.
                let off = abs(dot(n, way(vec2<f32>(q) * wide + turned) * e.w - p));
                fit *= pow(same, 32.0) * exp(-off / (0.3 + shape.w * 0.002));
            } else {
                fit *= same * same * exp(-abs(e.w - shape.w) * 0.3);
            }
            let c = work[src + j];
            let w = fit * exp(-abs(lum(c.rgb) - l) / spread);
            sum += vec4<f32>(c.rgb * w, c.w * w * w);
            weight += w;
            if shine {
                let b = work[src + n_all + j];
                var gw = select(0.0, fit, b.w > 0.0);
                if L.most.y == 1u {
                    // Not wider than the surface itself blurs what it mirrors.
                    gw *= clamp(work[PRIOR * n_all + i].w / f32(STRIDE) - 0.5, 0.0, 1.0);
                }
                gsum += b.rgb * gw;
                gweight += gw;
            }
        }
    }
    work[dst + i] = vec4<f32>(sum.rgb / weight, sum.w / (weight * weight));
    work[dst + n_all + i] = vec4<f32>(gsum / gweight, gloss.w);
}

// ---- the eye ----------------------------------------------------------------------------------

@compute @workgroup_size(64)
fn meter(@builtin(global_invocation_id) id: vec3<u32>) {
    let q = vec2<u32>((vec2<f32>(f32(id.x % 32u), f32(id.x / 32u)) + 0.5) / vec2<f32>(32.0, 18.0) * vec2<f32>(L.size.zw));
    let j = q.y * L.size.z + q.x;
    let kind = u32(length(work[SHAPE * half_len() + j].xyz) + 0.5);
    var o = vec4<f32>(0.0);
    if kind == WORLD {
        var light = work[(PING + u32(L.look.w) * 2u) * half_len() + j].rgb;
        if L.most.y == 1u {
            let at = point_of(q);
            light += P.group[0].rgb * work[sun_part(2u) + at.y * L.size.x + at.x].rgb / PI;
        }
        let c = lum(paint(vec2<i32>(point_of(q)), 0) * light);
        o = vec4<f32>(log(max(c, 1e-7)), 1.0, 0.0, 0.0);
    }
    state[LEVELS + id.x] = o;
}

// The lamps are fitted to the light baked into the map; with this it looks as bright as there.
const AS_MADE: f32 = PI;

// How bright the picture is for an eye that needs time to get used to it.
@compute @workgroup_size(1)
fn expose() {
    var sum = vec2<f32>(0.0);
    for (var i = 0u; i < 576u; i++) {
        let v = state[LEVELS + i];
        sum += vec2<f32>(v.x, 1.0) * v.y;
    }
    let mean = sum.x / max(sum.y, 1.0);
    // Lamps and holes count less.
    var part = vec2<f32>(0.0);
    for (var i = 0u; i < 576u; i++) {
        let v = state[LEVELS + i];
        part += vec2<f32>(v.x, 1.0) * v.y * exp(-abs(v.x - mean) * 0.35);
    }
    let old = state[0].x;
    if part.y < 0.1 {
        state[0].x = select(old, AS_MADE, old <= 0.0);
        return;
    }
    // Dark places are lifted only in part, about as far as the gamma of the game lifts them.
    let level = max(exp(part.x / part.y), 1e-6);
    var want = clamp(0.052 * pow(level / 0.0015, 0.3) / level, AS_MADE * 0.7, AS_MADE * 4.0);
    if L.most.y == 1u {
        // A dark hall stays dark, and the yard outside is bright.
        want = clamp(AS_MADE * pow(0.055 / level, 0.35), AS_MADE * 0.7, AS_MADE * 3.0);
    }
    state[0].x = select(want, exp(mix(log(max(old, 1e-6)), log(want), L.look.y)), old > 0.0);
}
