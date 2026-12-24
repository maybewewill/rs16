//! Retail fog policy (GAP-143).
//!
//! Retail Build 10210 uses one global `GL_EXP2` fog (`hw.dll` `GL_SetFog` `0x101fb390`: mode
//! `GL_EXP2`, density from `FogParams`, colour from `Fog`; `glFogfv(GL_FOG_COLOR)` exists only at
//! `0x101fb3da` map fog and `0x10244268` underwater fog — never black fog).
//! `R_DrawTEntitiesOnList` (`0x101fa8b8`) switches `GL_FOG` off for every translucent entity and
//! switches it back on (`0x101fa957..0x101fa986`) only for brush models whose render mode is not
//! `kRenderGlow` (3) or `kRenderTransAdd` (5). Opaque studio entities (`kRenderNormal`, including
//! `STUDIO_NF_ADDITIVE` meshes and `kRenderFxGlowShell` passes, since `R_StudioDrawPoints`
//! `0x101f567f` never modifies `GL_FOG` or `GL_FOG_COLOR`) keep map fog on (`Mix`), while ALL
//! translucent studio entities (`mode != Normal`, including glowshells), sprites, client
//! transparent triangles (`HUD_DrawTransparentTriangles` `0x101facaf`), and the sky box
//! (`R_DrawSkyBox` `0x10251503`) draw with fog off (`None`).
//!
//! The decision is made on the CPU and encoded into the per-draw fog uniform, so the shaders only
//! ever evaluate `mix(fog_colour, rgb, exp(-(d * density)^2))`:
//! `None` -> density 0, `Mix` -> the map fog colour and density.

use crate::render::scene::EntRenderMode;

/// What a draw class does with the frame fog.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FogApplication {
    /// Fog disabled for this draw.
    None,
    /// `GL_EXP2` blend towards the active map fog colour.
    Mix,
}

/// The draw classes the retail loop distinguishes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FogDrawClass {
    /// World surfaces.
    World,
    /// A brush entity with its networked render mode.
    BrushEntity(EntRenderMode),
    /// A studio model with its networked render mode; `additive_mesh` is `STUDIO_NF_ADDITIVE`.
    Studio {
        mode: EntRenderMode,
        additive_mesh: bool,
    },
    /// `R_DrawSpriteModel`.
    Sprite,
    /// Client transparent triangles: beams, tracers, particles, glows.
    Fx,
    /// The sky box.
    Sky,
}

/// Fog policy of a draw class.
pub fn fog_application(class: FogDrawClass) -> FogApplication {
    match class {
        FogDrawClass::World => FogApplication::Mix,
        FogDrawClass::BrushEntity(EntRenderMode::Glow | EntRenderMode::TransAdd) => {
            FogApplication::None
        }
        FogDrawClass::BrushEntity(_) => FogApplication::Mix,
        FogDrawClass::Studio {
            mode: EntRenderMode::Normal,
            ..
        } => FogApplication::Mix,
        FogDrawClass::Studio { .. } => FogApplication::None,
        FogDrawClass::Sprite | FogDrawClass::Fx | FogDrawClass::Sky => FogApplication::None,
    }
}

/// Linear fog in the view of a player under water (hw.dll 0x10244130), from the bytes of
/// `cs_assets::bsp::RenderBatch::water_fog`. The density is negative: `-1 / end`.
pub fn water_fog([r, g, b, density]: [u8; 4]) -> ([f32; 3], f32) {
    let end = 1536.0 - 4.0 * f32::from(density);
    ([r, g, b].map(|c| f32::from(c) / 255.0), -1.0 / end)
}

/// `[r, g, b, density]` for a draw's fog uniform; a negative density is linear fog, see
/// [`water_fog`].
pub fn fog_uniform(fog: Option<([f32; 3], f32)>, app: FogApplication) -> [f32; 4] {
    match (fog, app) {
        (Some((rgb, density)), FogApplication::Mix) if density != 0.0 => {
            [rgb[0], rgb[1], rgb[2], density]
        }
        _ => [0.0, 0.0, 0.0, 0.0],
    }
}

/// `(rgb 0..1, density)` read back from the `cl_fog_*` cvars (`HUD_DrawTransparentTriangles`
/// reads them every frame; colours are `0..255`). `None` when fog is off.
pub fn fog_from_cvar_values(
    density: f32,
    r: f32,
    g: f32,
    b: f32,
    gl_fog: bool,
) -> Option<([f32; 3], f32)> {
    if !gl_fog || density.is_nan() || density <= 0.0 {
        return None;
    }
    Some((
        [
            (r / 255.0).clamp(0.0, 1.0),
            (g / 255.0).clamp(0.0, 1.0),
            (b / 255.0).clamp(0.0, 1.0),
        ],
        density,
    ))
}

/// The `cl_fog_density`, `cl_fog_r`, `cl_fog_g`, `cl_fog_b` values the `Fog` user message writes
/// (all zero when the map has no fog).
pub fn fog_message_cvar_values(fog: Option<([f32; 3], f32)>) -> [(&'static str, String); 4] {
    let (rgb, density) = fog.unwrap_or(([0.0; 3], 0.0));
    let c = |v: f32| format!("{}", (v * 255.0).round());
    [
        ("cl_fog_density", format!("{density}")),
        ("cl_fog_r", c(rgb[0])),
        ("cl_fog_g", c(rgb[1])),
        ("cl_fog_b", c(rgb[2])),
    ]
}

/// The fog OpenGL holds while something is drawn.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum HeldFog {
    #[default]
    Off,
    /// The colour and density of the map.
    Map([f32; 3], f32),
    /// The fog of the water the player was last in ([`water_fog`]).
    Water,
}

impl HeldFog {
    /// The colour and density to draw with; `water` is the fog of the water.
    pub fn resolve(self, water: impl FnOnce() -> ([f32; 3], f32)) -> Option<([f32; 3], f32)> {
        match self {
            Self::Off => None,
            Self::Map(rgb, density) => Some((rgb, density)),
            Self::Water => Some(water()),
        }
    }
}

/// The fog in the parts of one picture.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct PictureFog {
    /// The solid world, models and decals.
    pub scene: HeldFog,
    /// Brush models that let light through.
    pub blended: Option<([f32; 3], f32)>,
    pub gun: HeldFog,
}

impl PictureFog {
    /// The fog of a picture after which nothing changes.
    pub fn steady(fog: Option<([f32; 3], f32)>) -> Self {
        let held = fog.map_or(HeldFog::Off, |(rgb, density)| HeldFog::Map(rgb, density));
        Self {
            scene: held,
            blended: fog,
            gun: held,
        }
    }

    /// The first picture with the head under water.
    pub fn under_water() -> Self {
        Self {
            scene: HeldFog::Water,
            ..Self::default()
        }
    }
}

/// The fog from picture to picture. `R_RenderView` (hw.dll `0x10244130`) hands the numbers to OpenGL
/// after the solid scene is drawn, and the client DLL reads its cvars only after the blended things
/// (client.dll `0x1006a7b0`). The gun comes last, and the next picture starts with what is left: a
/// map's first fog makes the gun black for one picture and the solid scene for the next.
#[derive(Debug, Clone, PartialEq)]
pub struct FogSync {
    last_msg: Option<Option<([f32; 3], f32)>>,
    /// What the client DLL asked for in the last picture.
    asked: Option<([f32; 3], f32)>,
    /// The numbers OpenGL has, on or off.
    numbers: HeldFog,
}

impl Default for FogSync {
    fn default() -> Self {
        Self {
            last_msg: None,
            asked: None,
            // `GL_FOG_COLOR` and `GL_FOG_DENSITY` before anybody sets them.
            numbers: HeldFog::Map([0.0; 3], 1.0),
        }
    }
}

impl FogSync {
    /// The fog of the next picture, for the Fog message `msg_fog` and the player's `waterlevel`.
    pub fn picture(
        &mut self,
        cvars: &mut cs_cvar::CVarRegistry,
        msg_fog: Option<([f32; 3], f32)>,
        waterlevel: u8,
    ) -> PictureFog {
        let fog = self.sync(cvars, msg_fog);
        self.advance(fog, waterlevel)
    }

    fn advance(&mut self, fog: Option<([f32; 3], f32)>, waterlevel: u8) -> PictureFog {
        let head_under_water = waterlevel > 2;
        if head_under_water {
            self.numbers = HeldFog::Water;
        }
        let blended = self.asked;
        let scene = if head_under_water || blended.is_some() {
            self.numbers
        } else {
            HeldFog::Off
        };
        if let Some((rgb, density)) = blended {
            self.numbers = HeldFog::Map(rgb, density);
        }
        self.asked = fog.filter(|_| waterlevel < 2);
        PictureFog {
            scene,
            blended,
            gun: self.asked.map_or(HeldFog::Off, |_| self.numbers),
        }
    }

    /// Writes the Fog message into the `cl_fog_*` cvars when it changed (a new level without fog
    /// zeroes them), then returns the fog the renderer uses, read back from the cvars.
    pub fn sync(
        &mut self,
        cvars: &mut cs_cvar::CVarRegistry,
        msg_fog: Option<([f32; 3], f32)>,
    ) -> Option<([f32; 3], f32)> {
        if self.last_msg != Some(msg_fog) {
            for (name, value) in fog_message_cvar_values(msg_fog) {
                cvars.set(name, value);
            }
            self.last_msg = Some(msg_fog);
        }
        fog_from_cvar_values(
            cvars.get_f32("cl_fog_density"),
            cvars.get_f32("cl_fog_r"),
            cvars.get_f32("cl_fog_g"),
            cvars.get_f32("cl_fog_b"),
            cvars.get_bool("gl_fog"),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The palette of `!3dmicewater` (de_survivor).
    #[test]
    fn water_fog_is_linear_and_keeps_its_colour() {
        let (rgb, density) = water_fog([39, 90, 115, 42]);
        assert_eq!(rgb.map(|c| (c * 255.0).round()), [39.0, 90.0, 115.0]);
        assert!((density + 1.0 / 1368.0).abs() < 1e-9);
        assert_eq!(
            fog_uniform(Some((rgb, density)), FogApplication::Mix)[3],
            density
        );
    }

    const FOG: Option<([f32; 3], f32)> = Some(([0.5, 0.4, 0.3], 0.002));

    #[test]
    fn gap_143_additive_brush_sprite_fx_sky_are_not_fogged_but_world_is() {
        for mode in [EntRenderMode::Glow, EntRenderMode::TransAdd] {
            assert_eq!(
                fog_application(FogDrawClass::BrushEntity(mode)),
                FogApplication::None
            );
        }
        for mode in [
            EntRenderMode::Normal,
            EntRenderMode::TransColor,
            EntRenderMode::TransTexture,
            EntRenderMode::TransAlpha,
        ] {
            assert_eq!(
                fog_application(FogDrawClass::BrushEntity(mode)),
                FogApplication::Mix
            );
        }
        assert_eq!(fog_application(FogDrawClass::World), FogApplication::Mix);
        for class in [FogDrawClass::Sprite, FogDrawClass::Fx, FogDrawClass::Sky] {
            assert_eq!(fog_uniform(FOG, fog_application(class))[3], 0.0);
        }
    }

    #[test]
    fn gap_143_opaque_studio_keeps_map_fog_and_all_translucent_studio_disable_fog() {
        // Retail `hw.dll` never sets a black `GL_FOG_COLOR` (`0x101fb3da` / `0x10244268` only)
        // and `R_StudioDrawPoints` (`0x101f567f`) leaves `GL_FOG` untouched for `STUDIO_NF_ADDITIVE`.
        for additive_mesh in [false, true] {
            let app = fog_application(FogDrawClass::Studio {
                mode: EntRenderMode::Normal,
                additive_mesh,
            });
            assert_eq!(app, FogApplication::Mix);
            assert_eq!(fog_uniform(FOG, app), [0.5, 0.4, 0.3, 0.002]);
        }
        // Retail `R_DrawTEntitiesOnList` (`hw.dll:0x101fa8b8`) disables `GL_FOG` for every
        // translucent studio entity (`mode != Normal`), whether additive or not.
        for mode in [
            EntRenderMode::TransColor,
            EntRenderMode::TransTexture,
            EntRenderMode::Glow,
            EntRenderMode::TransAlpha,
            EntRenderMode::TransAdd,
        ] {
            for additive_mesh in [false, true] {
                let app = fog_application(FogDrawClass::Studio {
                    mode,
                    additive_mesh,
                });
                assert_eq!(
                    app,
                    FogApplication::None,
                    "{mode:?} additive={additive_mesh}"
                );
                assert_eq!(fog_uniform(FOG, app), [0.0, 0.0, 0.0, 0.0]);
            }
        }
    }

    #[test]
    fn gap_143_cl_fog_cvars_drive_the_fog_and_gl_fog_gates_it() {
        let mut cv = cs_cvar::CVarRegistry::new_with_defaults();
        let mut sync = FogSync::default();
        // No Fog message: no fog.
        assert_eq!(sync.sync(&mut cv, None), None);
        // The Fog message (colour 0..1 in the view, 0..255 in the cvars).
        let fog = sync.sync(&mut cv, FOG).expect("fog on");
        assert_eq!(cv.get_f32("cl_fog_r"), 128.0);
        assert!((fog.0[0] - 128.0 / 255.0).abs() < 1e-6);
        assert_eq!(fog.1, 0.002);
        // The user overrides the density from the console: the renderer follows the cvar.
        cv.set("cl_fog_density", "0.01");
        let fog = sync.sync(&mut cv, FOG).expect("override kept");
        assert_eq!(fog.1, 0.01);
        // gl_fog 0 disables it; a new level (no fog message) zeroes the cvars.
        cv.set("gl_fog", "0");
        assert_eq!(sync.sync(&mut cv, FOG), None);
        cv.set("gl_fog", "1");
        assert_eq!(sync.sync(&mut cv, None), None);
        assert_eq!(cv.get_f32("cl_fog_density"), 0.0);
    }

    /// Measured in the original picture by picture: gun black, then the world black, then right; at
    /// the end one more picture with fog, without it on the gun.
    #[test]
    fn a_new_fog_reaches_the_gun_and_the_world_one_after_the_other() {
        let (rgb, density) = FOG.unwrap();
        let (map, black) = (HeldFog::Map(rgb, density), HeldFog::Map([0.0; 3], 1.0));
        let look = |scene, blended, gun| PictureFog {
            scene,
            blended,
            gun,
        };
        let off = PictureFog::default();
        let mut sync = FogSync::default();
        assert_eq!(sync.advance(None, 0), off);
        assert_eq!(sync.advance(FOG, 0), look(HeldFog::Off, None, black));
        assert_eq!(sync.advance(FOG, 0), look(black, FOG, map));
        assert_eq!(sync.advance(FOG, 0), look(map, FOG, map));
        assert_eq!(sync.advance(FOG, 0), PictureFog::steady(FOG));
        assert_eq!(sync.advance(None, 0), look(map, FOG, HeldFog::Off));
        assert_eq!(sync.advance(None, 0), off);
        // The second fog still finds the numbers of the first.
        assert_eq!(sync.advance(FOG, 0), look(HeldFog::Off, None, map));
        // To the waist in water the map's fog goes, under it that of the water comes.
        assert_eq!(sync.advance(FOG, 2), look(map, FOG, HeldFog::Off));
        assert_eq!(sync.advance(FOG, 3), PictureFog::under_water());
        assert_eq!(sync.advance(FOG, 2), off);
        // Its numbers are the ones left when the map's fog comes back.
        let water = HeldFog::Water;
        assert_eq!(sync.advance(FOG, 1), look(HeldFog::Off, None, water));
        assert_eq!(sync.advance(FOG, 1), look(water, FOG, map));
        assert_eq!(water.resolve(|| ([0.1; 3], -0.5)), Some(([0.1; 3], -0.5)));
        assert_eq!(map.resolve(|| unreachable!()), FOG);
    }
}
