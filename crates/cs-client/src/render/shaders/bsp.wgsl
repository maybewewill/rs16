struct Uniforms {
    view_proj: mat4x4<f32>,
    camera_pos: vec4<f32>,        // xyz = camera world pos, w = texture level offset (`lighting::lod_bias`)
    fog_color_density: vec4<f32>, // rgb = 0..1 fog color, w = fog density (see fog_part, 0 = off)
    fog_translucent: vec4<f32>,   // the same for the translucent brush entities
    gamma_params: vec4<f32>,      // x = gamma, y = texgamma, z = brightness, w = software_mode
    misc_params: vec4<f32>,       // x = time_sec, y = debug_mode, z = wave_height, w = gl_alphamin
};

struct LightsUniform {
    dlight_pos_rad: array<vec4<f32>, 32>,
    dlight_col: array<vec4<f32>, 32>,
    spot_pos_rad: array<vec4<f32>, 4>,
    spot_dir_cos: array<vec4<f32>, 4>,
    spot_col: array<vec4<f32>, 4>,
    counts: vec4<u32>, // x = num_dlights, y = num_spots
};

@group(0) @binding(0)
var<uniform> u: Uniforms;
@group(0) @binding(1)
var t_lightmap: texture_2d<f32>;
@group(0) @binding(2)
var s_lightmap: sampler;
@group(0) @binding(3)
var<uniform> lights: LightsUniform;

@group(1) @binding(0)
var t_diffuse: texture_2d<f32>;
@group(1) @binding(1)
var s_diffuse: sampler;

// Per-entity data (dynamic offset). Slot 0 is identity/mode 0, used by the world pass.
// params.x modes: 0 world, 1 TransColor, 2 TransAdd (blend ONE,ONE), 3 TransAlpha, 4 alpha blend,
// 5 Glow (alpha blend, never fogged).
// params.y: conveyor travel in texels (speed * time) for `scroll*` textures.
// params.w bit flags: 1 = unlit (no baked lightmap), 2 = no fog, 4 = translucent list.
// color.rgb = rendercolor, color.a = entity blend.
struct EntityUniforms {
    model: mat4x4<f32>,
    color: vec4<f32>,
    params: vec4<f32>,
};

@group(2) @binding(0)
var<uniform> ent: EntityUniforms;

const FLAG_WATER: u32 = 2u;
const FLAG_NO_LIGHTMAP: u32 = 4u;
const FLAG_SCROLL: u32 = 8u;
const FLAG_WATER_BACK: u32 = 16u;

// GoldSrc / Xash3D FWGS `TURBSCALE` and 256-entry `r_turbsin` (`engine/warpsin.h`, `ref/gl/gl_rsurf.c`).
const TURBSCALE: f32 = 40.74366543;
const R_TURBSIN: array<f32, 256> = array<f32, 256>(
    0.000000, 0.196330, 0.392541, 0.588517, 0.784137, 0.979285, 1.173840, 1.367700,
    1.560720, 1.752810, 1.943840, 2.133700, 2.322280, 2.509450, 2.695120, 2.879160,
    3.061470, 3.241930, 3.420440, 3.596890, 3.771170, 3.943190, 4.112820, 4.279980,
    4.444560, 4.606470, 4.765590, 4.921850, 5.075150, 5.225380, 5.372470, 5.516320,
    5.656850, 5.793980, 5.927610, 6.057670, 6.184080, 6.306770, 6.425660, 6.540680,
    6.651760, 6.758830, 6.861830, 6.960700, 7.055370, 7.145790, 7.231910, 7.313680,
    7.391040, 7.463940, 7.532350, 7.596230, 7.655520, 7.710210, 7.760250, 7.805620,
    7.846280, 7.882220, 7.913410, 7.939840, 7.961480, 7.978320, 7.990360, 7.997590,
    8.000000, 7.997590, 7.990360, 7.978320, 7.961480, 7.939840, 7.913410, 7.882220,
    7.846280, 7.805620, 7.760250, 7.710210, 7.655520, 7.596230, 7.532350, 7.463940,
    7.391040, 7.313680, 7.231910, 7.145790, 7.055370, 6.960700, 6.861830, 6.758830,
    6.651760, 6.540680, 6.425660, 6.306770, 6.184080, 6.057670, 5.927610, 5.793980,
    5.656850, 5.516320, 5.372470, 5.225380, 5.075150, 4.921850, 4.765590, 4.606470,
    4.444560, 4.279980, 4.112820, 3.943190, 3.771170, 3.596890, 3.420440, 3.241930,
    3.061470, 2.879160, 2.695120, 2.509450, 2.322280, 2.133700, 1.943840, 1.752810,
    1.560720, 1.367700, 1.173840, 0.979285, 0.784137, 0.588517, 0.392541, 0.196330,
    0.000000, -0.196330, -0.392541, -0.588517, -0.784137, -0.979285, -1.173840, -1.367700,
    -1.560720, -1.752810, -1.943840, -2.133700, -2.322280, -2.509450, -2.695120, -2.879160,
    -3.061470, -3.241930, -3.420440, -3.596890, -3.771170, -3.943190, -4.112820, -4.279980,
    -4.444560, -4.606470, -4.765590, -4.921850, -5.075150, -5.225380, -5.372470, -5.516320,
    -5.656850, -5.793980, -5.927610, -6.057670, -6.184080, -6.306770, -6.425660, -6.540680,
    -6.651760, -6.758830, -6.861830, -6.960700, -7.055370, -7.145790, -7.231910, -7.313680,
    -7.391040, -7.463940, -7.532350, -7.596230, -7.655520, -7.710210, -7.760250, -7.805620,
    -7.846280, -7.882220, -7.913410, -7.939840, -7.961480, -7.978320, -7.990360, -7.997590,
    -8.000000, -7.997590, -7.990360, -7.978320, -7.961480, -7.939840, -7.913410, -7.882220,
    -7.846280, -7.805620, -7.760250, -7.710210, -7.655520, -7.596230, -7.532350, -7.463940,
    -7.391040, -7.313680, -7.231910, -7.145790, -7.055370, -6.960700, -6.861830, -6.758830,
    -6.651760, -6.540680, -6.425660, -6.306770, -6.184080, -6.057670, -5.927610, -5.793980,
    -5.656850, -5.516320, -5.372470, -5.225380, -5.075150, -4.921850, -4.765590, -4.606470,
    -4.444560, -4.279980, -4.112820, -3.943190, -3.771170, -3.596890, -3.420440, -3.241930,
    -3.061470, -2.879160, -2.695120, -2.509450, -2.322280, -2.133700, -1.943840, -1.752810,
    -1.560720, -1.367700, -1.173840, -0.979285, -0.784137, -0.588517, -0.392541, -0.196330
);

fn r_turbsin_at(v: f32) -> f32 {
    // Convert via signed i32 first so negative inputs wrap modulo 256 like C `(int)v & 255`.
    let idx = u32(i32(v) & 255);
    return R_TURBSIN[idx];
}

struct VsIn {
    @location(0) position: vec3<f32>,
    @location(1) normal: vec3<f32>,
    @location(2) uv: vec2<f32>,
    @location(3) lm_uv: vec2<f32>,
    @location(4) alpha: f32,
    @location(5) flags: u32,
};

struct VsOut {
    @builtin(position) clip_pos: vec4<f32>,
    @location(0) uv: vec2<f32>,
    @location(1) lm_uv: vec2<f32>,
    @location(2) alpha: f32,
    @location(3) @interpolate(flat) flags: u32,
    @location(4) world_pos: vec3<f32>,
    @location(5) world_normal: vec3<f32>,
};

@vertex
fn vs_main(in: VsIn) -> VsOut {
    var out: VsOut;
    var local_pos = in.position;
    out.uv = in.uv;
    if (in.flags & FLAG_WATER) != 0u {
        // Water moves only at its corners (hw.dll 0x102505f0); 64 units are one tile.
        let t = u.misc_params.x;
        let st = in.uv * 64.0;
        out.uv = vec2<f32>(
            st.x + r_turbsin_at((st.y * 0.125 + t) * TURBSCALE),
            st.y + r_turbsin_at((st.x * 0.125 + t) * TURBSCALE),
        ) / 64.0;
        // A negative height stands for the world, which uses `gl_wateramp`.
        let wave_h = select(ent.params.z, u.misc_params.z, ent.params.z < 0.0);
        if wave_h != 0.0 {
            let z = (ent.model * vec4<f32>(local_pos, 1.0)).z;
            let wh = select(wave_h, -wave_h, z >= u.camera_pos.z);
            let nv1 = r_turbsin_at(t * 160.0 + local_pos.y + local_pos.x) + 8.0;
            let nv2 = (r_turbsin_at(local_pos.x * 5.0 + t * 171.0 - local_pos.y) + 8.0) * 0.8 + nv1;
            local_pos.z = local_pos.z + nv2 * wh;
        }
    }
    let wp = (ent.model * vec4<f32>(local_pos, 1.0)).xyz;
    let wn = normalize((ent.model * vec4<f32>(in.normal, 0.0)).xyz);
    out.clip_pos = u.view_proj * vec4<f32>(wp, 1.0);
    out.lm_uv = in.lm_uv;
    out.alpha = in.alpha;
    out.flags = in.flags;
    out.world_pos = wp;
    out.world_normal = wn;
    if (in.flags & FLAG_WATER) != 0u && !water_side_shown(in, wn) {
        out.clip_pos = vec4<f32>(0.0, 0.0, 2.0, 1.0);
    }
    return out;
}

// Of water only the side is drawn that the eye is on, measured from the still surface (hw.dll
// 0x10249960 for brush entities, 0x1024b9b0 for the world). The waves turn some of its triangles
// away from an eye close to it: they are missing.
fn water_side_shown(in: VsIn, normal: vec3<f32>) -> bool {
    let still = (ent.model * vec4<f32>(in.position, 1.0)).xyz;
    let ahead = dot(u.camera_pos.xyz - still, normal);
    if ent.params.z < 0.0 {
        return ahead >= 0.0;
    }
    return (ahead > 0.01) != ((in.flags & FLAG_WATER_BACK) != 0u);
}

fn bayer4x4(p: vec2<f32>) -> f32 {
    let x = i32(floor(p.x)) & 3;
    let y = i32(floor(p.y)) & 3;
    let idx = y * 4 + x;
    let m = array<f32, 16>(
        0.0,  8.0,  2.0, 10.0,
        12.0, 4.0, 14.0,  6.0,
        3.0, 11.0,  1.0,  9.0,
        15.0, 7.0, 13.0,  5.0
    );
    return m[idx] / 16.0;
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
    var uv = in.uv;
    let t = u.misc_params.x;
    if (in.flags & FLAG_SCROLL) != 0u {
        // params.y = conveyor texels travelled (speed * time); retail offsets S by
        // `time * cos(angle) * |speed| / tex_width` with angle 180 deg for a positive speed.
        let tex_w = max(f32(textureDimensions(t_diffuse).x), 1.0);
        let scroll = select(-t * 0.4, -fract(ent.params.y / tex_w), abs(ent.params.y) > 0.0001);
        uv.x = uv.x + scroll;
    }

    let albedo = textureSampleBias(t_diffuse, s_diffuse, uv, u.camera_pos.w);
    let ent_mode = i32(ent.params.x);
    let ent_flags = u32(ent.params.w + 0.5);
    if ent_mode == 3 {
        // Only `kRenderTransAlpha` brushes have holes (hw.dll 0x1024c2c0). A `{` texture on the
        // world or on a brush without a render mode is drawn solid.
        if albedo.a <= u.misc_params.w {
            discard;
        }
    }

    let debug_mode = u.misc_params.y;
    let overbright_scale = select(1.0, 2.0, u.gamma_params.x > 0.5);
    var lm = textureSample(t_lightmap, s_lightmap, in.lm_uv).rgb;
    if (in.flags & FLAG_NO_LIGHTMAP) != 0u || debug_mode > 1.5 || (ent_flags & 1u) != 0u {
        lm = vec3<f32>(select(1.0, 0.5, u.gamma_params.x > 0.5));
    }

    var lit: vec3<f32>;
    if debug_mode > 0.5 && debug_mode < 1.5 {
        lit = lm * overbright_scale;
    } else {
        lit = albedo.rgb * lm * overbright_scale;
    }

    var final_rgb = select(
        clamp(lit, vec3<f32>(0.0), vec3<f32>(1.0)),
        clamp(ent.color.rgb, vec3<f32>(0.0), vec3<f32>(1.0)),
        ent_mode == 1,
    );

    if u.gamma_params.w > 0.5 {
        let d = bayer4x4(in.clip_pos.xy);
        let steps = vec3<f32>(31.0, 63.0, 31.0);
        final_rgb = clamp(floor(final_rgb * steps + vec3<f32>(d)) / steps, vec3<f32>(0.0), vec3<f32>(1.0));
    }

    let fog = select(u.fog_color_density, u.fog_translucent, (ent_flags & 4u) != 0u);
    if fog.w != 0.0 && (ent_flags & 2u) == 0u {
        final_rgb = mix(fog.rgb, final_rgb, fog_part(in.world_pos, fog.w));
    }

    if ent_mode == 1 {
        return vec4<f32>(final_rgb, ent.color.a);
    }
    if ent_mode == 2 {
        return vec4<f32>(final_rgb * ent.color.a, 1.0);
    }
    if ent_mode == 4 || ent_mode == 5 {
        // The baked vertex alpha only stands in for the entity blend when the entity draws as
        // `kRenderNormal`; here `ent.color.a` is the networked renderamt, so applying both
        // would square it.
        return vec4<f32>(final_rgb, albedo.a * ent.color.a);
    }
    if ent_mode == 3 {
        // Alpha-tested, blending disabled: the cut-out writes opaque pixels.
        return vec4<f32>(final_rgb, 1.0);
    }
    return vec4<f32>(final_rgb, in.alpha);
}

// Retail detail-texture pass (`r_detailtextures`, `<map>_detail.txt`): drawn over the lit base
// surface with `glBlendFunc(GL_DST_COLOR, GL_SRC_COLOR)` (result = 2 * dst * src), the detail
// image tiled `hscale` x `vscale` times per base-texture repeat.
@group(1) @binding(2)
var<uniform> detail_scale: vec4<f32>;

@fragment
fn fs_detail(in: VsOut) -> @location(0) vec4<f32> {
    let d = textureSampleBias(t_diffuse, s_diffuse, in.uv * detail_scale.xy, u.camera_pos.w);
    return vec4<f32>(d.rgb, 1.0);
}
