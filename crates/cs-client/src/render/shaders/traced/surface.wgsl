@group(1) @binding(0) var<uniform> L: Live;
@group(1) @binding(1) var<storage, read> spots: array<vec4<f32>>;
@group(1) @binding(2) var<storage, read> cache: array<vec4<f32>>;
@group(1) @binding(3) var<storage, read> work: array<vec4<f32>>;
@group(1) @binding(4) var<storage, read> state: array<vec4<f32>>;
@group(1) @binding(5) var picture: texture_multisampled_2d<f32>;
@group(1) @binding(6) var depth: texture_depth_multisampled_2d;
@group(1) @binding(7) var ids: texture_2d<u32>;
@group(1) @binding(8) var panes: texture_2d<u32>;

// Which triangle of the map each pixel shows, and which pane of water or glass lies before it.

struct Out {
    @builtin(position) at: vec4<f32>,
    @location(0) @interpolate(flat) tri: u32,
    @location(1) uv: vec2<f32>,
};

fn corner(i: u32, panes: bool) -> Out {
    let tri = i / 3u;
    let k = i % 3u;
    let g1 = geo[tri * 3u + 1u];
    let flags = bitcast<u32>(g1.w);
    var o: Out;
    o.tri = tri + 1u;
    o.at = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    if left_out(flags) || (flags & F_SKY) != 0u || ((flags & (F_GLASS | F_WATER)) != 0u) != panes {
        return o;
    }
    let e2 = geo[tri * 3u + 2u].xyz;
    if (!panes || (flags & F_CUT) != 0u) && dot(cross(g1.xyz, e2), P.eye.xyz - geo[tri * 3u].xyz) <= 0.0 {
        // Its back, which the game does not draw. It may lie in the plane of a wall that is drawn.
        return o;
    }
    let b = vec2<f32>(select(0.0, 1.0, k == 1u), select(0.0, 1.0, k == 2u));
    let p = geo[tri * 3u].xyz + g1.xyz * b.x + e2 * b.y;
    o.at = L.view_proj * vec4<f32>(p, 1.0);
    o.uv = tri_uv(tri, b);
    return o;
}

@vertex
fn vs_solid(@builtin(vertex_index) i: u32) -> Out {
    return corner(i, false);
}

@vertex
fn vs_pane(@builtin(vertex_index) i: u32) -> Out {
    return corner(i, true);
}

struct Ids {
    @location(0) solid: u32,
    @location(1) pane: u32,
};

@fragment
fn fs_surface(in: Out) -> Ids {
    let tri = in.tri - 1u;
    let g0 = geo[tri * 3u];
    let flags = bitcast<u32>(geo[tri * 3u + 1u].w);
    if (flags & F_CUT) != 0u && (flags & F_GLASS) != 0u {
        // What is blended leaves no trace in the depth.
        if sample_color(mats[bitcast<u32>(g0.w)].tex, in.uv).a < 0.02 {
            discard;
        }
    } else if (flags & F_CUT) != 0u {
        // The picture knows best where the wire of a fence is, and which of its two sides was drawn.
        let o = place_at(vec2<i32>(in.at.xy), 0);
        let n = normalize(cross(geo[tri * 3u + 1u].xyz, geo[tri * 3u + 2u].xyz));
        if o.kind != THING || abs(dot(n, o.p - g0.xyz)) > 0.2 + o.z * 0.002 {
            discard;
        }
    }
    return Ids(in.tri, in.tri);
}
