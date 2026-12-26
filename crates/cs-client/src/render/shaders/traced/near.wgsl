// What the passes of a picture of the running game share (`r_rtx 3`).

struct Live {
    view_proj: mat4x4<f32>,
    gun_inv_view_proj: mat4x4<f32>,
    prev_view_proj: mat4x4<f32>,
    // The way from the eye through the point x, y of the picture is ray0 + rayx * x + rayy * y;
    // it is one unit long along `forward`. The depth is ray0.w + rayx.w / distance.
    ray0: vec4<f32>,
    rayx: vec4<f32>,
    rayy: vec4<f32>,
    forward: vec4<f32>,     // w: half the size of the box the sky is painted on
    size: vec4<u32>,        // width, height, the same of the light
    frame: vec4<u32>,       // number, longest history, lamps of players, luxels
    work: vec4<u32>,        // first luxel, luxels, round, width of the light atlas
    look: vec4<f32>,        // part of the depth for the gun, share of new exposure, of new light on things, where the last smoothing left the light
    more: vec4<u32>,        // lamp rays for a pixel, reflections, most rounds the kept light counts, 1 = nothing before
    most: vec4<u32>,        // pixels between two places of the light, 1 = the highest level, 1 = no textures, 1 = flat walls
    tune: vec4<f32>,        // share of its colour a wall passes on, strength of reflections, 1 = the map lies in the night, least light on things
    lamp_at: array<vec4<f32>, 32>,     // place, size
    lamp_color: array<vec4<f32>, 32>,  // w: size of the flash that is drawn, if it is a shot
    lamp_to: array<vec4<f32>, 32>,     // w 0: a point that shines x far (0: no end), -1: a line to here, -2: a level circle x wide, more: only this way, down to this cosine
    lamp_more: array<vec4<f32>, 32>,   // how near nothing hides it, how bright it can make a thing (0: no end), 1 = in the own hands, 1 = fire
    gone: array<vec4<u32>, 32>,        // one bit for every brush model that is not in its place
};

const SKY: u32 = 0u;
const WORLD: u32 = 1u;
const THING: u32 = 2u;
const GUN: u32 = 3u;

// Parts of `work`, each as long as the half picture.
const LIGHT: u32 = 0u;
const GLOSS: u32 = 1u;
const SHAPE: u32 = 2u;  // direction times kind, depth along the view
const PING: u32 = 3u;   // light, gloss; then the same again
const PRIOR: u32 = 7u;  // what is known of the light without rays of this pixel
const PANE: u32 = 8u;   // what water and glass mirror, depth of the pane
const DAY: u32 = 9u;    // light on the water
const SHORT: u32 = 10u; // light of fire and shots, which is never remembered; twice
// Only at the highest level.
const SUN: u32 = 12u;   // for every pixel the share of the sun, pictures, colour, depth; kept twice, then what falls on it, depth

// Parts of `state`.
const LEVELS: u32 = 16u;
const PROBES: u32 = 1024u;
const PROBE: u32 = 14u;         // words of a probe: place, share of the sun, light from six sides, that of fire from six
const PROBE_COUNT: u32 = 65u;   // things, then the eye
// Where the light of fire and shots falls first: place, direction, light.
const SPLASH: u32 = 2844u;
const SPLASHES: u32 = 64u;

const KEPT: u32 = 6u;

const MOVER_BOXES: u32 = 129u;

fn left_out(flags: u32) -> bool {
    let model = flags >> 16u;
    return model != 0u && ((L.gone[(model >> 7u) & 31u][(model >> 5u) & 3u] >> (model & 31u)) & 1u) != 0u;
}

fn half_len() -> u32 {
    return L.size.z * L.size.w;
}

fn sun_part(part: u32) -> u32 {
    return SUN * half_len() + part * L.size.x * L.size.y;
}

fn way(at: vec2<f32>) -> vec3<f32> {
    return L.ray0.xyz + L.rayx.xyz * at.x + L.rayy.xyz * at.y;
}

// The point of the picture that a place of the half picture stands for. It takes turns.
fn turn(frame: u32) -> vec2<u32> {
    if L.most.x == 1u {
        return vec2<u32>(0u);
    }
    return vec2<u32>(frame & 1u, ((frame >> 1u) ^ frame) & 1u);
}

fn point_of(q: vec2<u32>) -> vec2<u32> {
    return min(q * L.most.x + turn(L.frame.x), L.size.xy - 1u);
}

struct Spot {
    kind: u32,
    p: vec3<f32>,
    z: f32,
    tri: u32,
    n: vec3<f32>,
};

// Where in its pixel a sample lies.
fn sample_at(s: i32) -> vec2<f32> {
    var at = array<vec2<f32>, 4>(
        vec2<f32>(0.375, 0.125), vec2<f32>(0.875, 0.375), vec2<f32>(0.125, 0.625), vec2<f32>(0.625, 0.875));
    return at[s];
}

fn place_at(q: vec2<i32>, s: i32) -> Spot {
    let px = clamp(q, vec2<i32>(0), vec2<i32>(L.size.xy) - 1);
    let d = textureLoad(depth, px, s);
    if d >= 1.0 {
        return Spot(SKY, vec3<f32>(0.0), 0.0, NONE, vec3<f32>(0.0));
    }
    let at = vec2<f32>(px) + sample_at(s);
    if d < L.look.x {
        let q = at / vec2<f32>(L.size.xy);
        let w = L.gun_inv_view_proj * vec4<f32>(q.x * 2.0 - 1.0, 1.0 - q.y * 2.0, d / L.look.x, 1.0);
        let p = w.xyz / w.w;
        return Spot(GUN, p, dot(p - P.eye.xyz, L.forward.xyz), NONE, vec3<f32>(0.0));
    }
    let z = L.rayx.w / min(d - L.ray0.w, -1e-9);
    let far = way(at) * z;
    let box = max(abs(far.x), max(abs(far.y), abs(far.z)));
    let kind = select(THING, SKY, abs(box - L.forward.w) < L.forward.w * 0.002);
    return Spot(kind, P.eye.xyz + far, z, NONE, vec3<f32>(0.0));
}

// What a sample of the picture shows, with the triangle of the map when it is one.
fn spot_at(px: vec2<i32>, s: i32) -> Spot {
    var o = place_at(px, s);
    if o.kind != THING {
        return o;
    }
    var beside = array<vec2<i32>, 5>(
        vec2<i32>(0, 0), vec2<i32>(1, 0), vec2<i32>(-1, 0), vec2<i32>(0, 1), vec2<i32>(0, -1));
    for (var i = 0; i < 5; i++) {
        let id = textureLoad(ids, clamp(px + beside[i], vec2<i32>(0), vec2<i32>(L.size.xy) - 1), 0).x;
        if id == 0u {
            continue;
        }
        let tri = id - 1u;
        let n = normalize(cross(geo[tri * 3u + 1u].xyz, geo[tri * 3u + 2u].xyz));
        if abs(dot(n, o.p - geo[tri * 3u].xyz)) < 0.2 + o.z * 0.002 {
            o.kind = WORLD;
            o.tri = tri;
            o.n = select(-n, n, dot(n, P.eye.xyz - o.p) >= 0.0);
            return o;
        }
    }
    return o;
}

// Where in its triangle a point lies.
fn part_of(tri: u32, p: vec3<f32>) -> vec2<f32> {
    let e1 = geo[tri * 3u + 1u].xyz;
    let e2 = geo[tri * 3u + 2u].xyz;
    let v = p - geo[tri * 3u].xyz;
    let a = dot(e1, e1);
    let b = dot(e1, e2);
    let c = dot(e2, e2);
    let d = dot(v, e1);
    let e = dot(v, e2);
    let det = max(a * c - b * b, 1e-9);
    return vec2<f32>(c * d - b * e, a * e - b * d) / det;
}

// Two directions along a surface that stay the same for all of it.
fn along(n: vec3<f32>) -> mat2x3<f32> {
    let t = normalize(cross(select(vec3<f32>(0.0, 0.0, 1.0), vec3<f32>(1.0, 0.0, 0.0), abs(n.z) > 0.8), n));
    return mat2x3<f32>(t, cross(n, t));
}

struct Kept {
    bounce: vec3<f32>,
    lamps: vec3<f32>,
    sun: f32,       // the largest share around
    lean: vec2<f32>,    // the side from which the light of both comes, as `along` has it, times its brightness
    any: bool,
};

// The light kept on a wall, without steps between its places.
fn kept_soft(tri: u32, b: vec2<f32>) -> Kept {
    var o = Kept(vec3<f32>(0.0), vec3<f32>(0.0), 1.0, vec2<f32>(0.0), false);
    let s0 = spots[tri * 2u];
    let s1 = spots[tri * 2u + 1u];
    let lo = bitcast<u32>(s1.z);
    let hi = bitcast<u32>(s1.w);
    if hi == 0u {
        return o;
    }
    let at = s0.xy + s0.zw * b.x + s1.xy * b.y;
    let mid = floor(at);
    let f = at - mid - 0.5;
    let wx = vec3<f32>(0.5 * (0.5 - f.x) * (0.5 - f.x), 0.75 - f.x * f.x, 0.5 * (0.5 + f.x) * (0.5 + f.x));
    let wy = vec3<f32>(0.5 * (0.5 - f.y) * (0.5 - f.y), 0.75 - f.y * f.y, 0.5 * (0.5 + f.y) * (0.5 + f.y));
    let least = vec2<i32>(vec2<u32>(lo & 0xffffu, lo >> 16u));
    let most = vec2<i32>(vec2<u32>(hi & 0xffffu, hi >> 16u));
    o.sun = 0.0;
    for (var y = 0; y < 3; y++) {
        for (var x = 0; x < 3; x++) {
            let q = clamp(vec2<i32>(mid) + vec2<i32>(x, y) - 1, least, most);
            let slot = (u32(q.y) * L.work.w + u32(q.x)) * KEPT;
            let w = wx[x] * wy[y];
            let bounce = cache[slot + 3u];
            let lamps = cache[slot + 4u];
            o.bounce += bounce.rgb * w;
            o.lean += vec2<f32>(bounce.w, lamps.w) * w;
            o.sun = max(o.sun, cache[slot + 1u].w);
            o.lamps += lamps.rgb * w;
        }
    }
    o.any = true;
    return o;
}

// What fire and the like give a thing by way of the walls around it.
fn probe_fire(at: u32, n: vec3<f32>) -> vec3<f32> {
    return probe_light(at + 6u, n);
}

fn probe_light(at: u32, n: vec3<f32>) -> vec3<f32> {
    let s = n * n;
    return state[at + 2u + select(0u, 1u, n.x < 0.0)].rgb * s.x
        + state[at + 4u + select(0u, 1u, n.y < 0.0)].rgb * s.y
        + state[at + 6u + select(0u, 1u, n.z < 0.0)].rgb * s.z;
}

fn probe_at(i: u32) -> u32 {
    return PROBES + ((L.frame.x & 1u) * PROBE_COUNT + i) * PROBE;
}

fn paint(px: vec2<i32>, s: i32) -> vec3<f32> {
    if L.most.z == 1u {
        return vec3<f32>(0.4);
    }
    return pow(textureLoad(picture, px, s).rgb, vec3<f32>(2.2));
}

fn waves_of(p: vec3<f32>, ng: vec3<f32>) -> vec3<f32> {
    // Where a pixel covers more than a wave the waves would only be grain.
    let to = p - P.eye.xyz;
    let far = length(to);
    let covers = far * far * 0.003 / max(abs(dot(to, ng)), 1e-3);
    let slope = waves(p.xy, P.eye.w) * P.water.w / (1.0 + covers * covers * 0.06);
    return normalize(ng + vec3<f32>(slope, 0.0) * select(0.0, 1.0, abs(ng.z) > 0.5));
}
