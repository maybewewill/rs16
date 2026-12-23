struct DecalUniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>, // w = texture level offset (`lighting::lod_bias`)
    fog_color_density: vec4<f32>,
    params: vec4<f32>, // gl_overbright, unused, unused, software_mode
};

@group(0) @binding(0)
var<uniform> u: DecalUniforms;

@group(1) @binding(0)
var t_decal: texture_2d<f32>;
@group(1) @binding(1)
var s_decal: sampler;

@group(2) @binding(0)
var t_lightmap: texture_2d<f32>;
@group(2) @binding(1)
var s_lightmap: sampler;

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) uv: vec2<f32>,
    @location(2) lm_uv: vec2<f32>,
    @location(3) color: vec4<f32>,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) color: vec4<f32>,
    @location(2) world_pos: vec3<f32>,
    @location(3) lm_uv: vec2<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    out.clip_pos = u.view_proj * vec4<f32>(in.position, 1.0);
    out.uv = in.uv;
    out.color = in.color;
    out.lm_uv = in.lm_uv;
    out.world_pos = in.position;
    return out;
}

fn bayer4x4(p: vec2<f32>) -> f32 {
    let x = i32(floor(p.x)) & 3;
    let y = i32(floor(p.y)) & 3;
    let m = array<f32, 16>(
        0.0,  8.0,  2.0, 10.0,
        12.0, 4.0, 14.0,  6.0,
        3.0, 11.0,  1.0,  9.0,
        15.0, 7.0, 13.0,  5.0
    );
    return m[y * 4 + x] / 16.0;
}

// How much of the colour is left in the fog: GL_EXP2 with a positive density, linear from 0 to
// -1 / density with a negative one. It counts the depth of the view like the shaders of the
// original (vs_world.vert), not the distance.
fn fog_part(world_pos: vec3<f32>, density: f32) -> f32 {
    let z = abs((u.view_proj * vec4<f32>(world_pos, 1.0)).w) * density;
    return clamp(select(1.0 + z, exp(-z * z), density > 0.0), 0.0, 1.0);
}

@fragment
fn fs_main(in: VsOut) -> @location(0) vec4<f32> {
    let tex = textureSampleBias(t_decal, s_decal, in.uv, u.camera_pos.w);
    let overbright = select(1.0, 2.0, u.params.x > 0.5);
    var light = textureSample(t_lightmap, s_lightmap, in.lm_uv).rgb * overbright;
    if in.lm_uv.x < 0.0 {
        light = vec3<f32>(1.0);
    }
    var rgb = clamp(tex.rgb * in.color.rgb * light, vec3<f32>(0.0), vec3<f32>(1.0));

    if u.params.w > 0.5 {
        let d = bayer4x4(in.clip_pos.xy);
        let steps = vec3<f32>(31.0, 63.0, 31.0);
        rgb = clamp(floor(rgb * steps + vec3<f32>(d)) / steps, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    if u.fog_color_density.w != 0.0 {
        let f = fog_part(in.world_pos, u.fog_color_density.w);
        rgb = mix(u.fog_color_density.rgb, rgb, f);
    }

    return vec4<f32>(rgb, tex.a * in.color.a);
}
