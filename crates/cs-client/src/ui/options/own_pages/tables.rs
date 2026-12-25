//! What stands where on the pages Crosshair, Radar and HUD.

use super::{Check, Choice, Note, Number, Place, STYLES, Table, number};

/// Where the columns of a page begin, for the order of TAB.
const THREE: [f32; 3] = [16.0, 275.0, 534.0];
const TWO: [f32; 2] = [16.0, 404.0];

/// A row in one of three columns.
const fn third(column: usize, y: f32) -> [Place; 3] {
    let x = THREE[column];
    [
        [x, y, 100.0, 22.0],
        [x + 102.0, y, 94.0, 22.0],
        [x + 200.0, y, 40.0, 20.0],
    ]
}

/// A row in one of two columns.
const fn half(column: usize, y: f32) -> [Place; 3] {
    let x = TWO[column];
    [
        [x, y, 130.0, 22.0],
        [x + 132.0, y, 180.0, 22.0],
        [x + 318.0, y, 42.0, 20.0],
    ]
}

const fn list(column: usize, y: f32) -> [Place; 2] {
    let x = THREE[column];
    [[x, y, 100.0, 22.0], [x + 102.0, y, 138.0, 22.0]]
}

const fn channel(cvar: &'static str, label: &'static str, row: [Place; 3]) -> Number {
    number(cvar, label, row, [0.0, 255.0], 0)
}

const fn part(cvar: &'static str, label: &'static str, row: [Place; 3]) -> Number {
    number(cvar, label, row, [0.0, 1.0], 2)
}

pub(super) const UNITS: [Place; 2] = list(0, 58.0);
pub(super) const PREVIEW: Place = [275.0, 10.0, 240.0, 104.0];
pub(super) const VIEW: [Place; 2] = list(1, 124.0);
pub(super) const COLOR: [Place; 2] = list(1, 148.0);
pub(super) const CODE_LABEL: Place = [534.0, 172.0, 240.0, 22.0];
pub(super) const CODE: Place = [534.0, 194.0, 240.0, 22.0];
pub(super) const CODE_USE: Place = [534.0, 222.0, 84.0, 24.0];
pub(super) const CODE_COPY: Place = [626.0, 222.0, 84.0, 24.0];
pub(super) const CODE_NOTE: Place = [534.0, 252.0, 240.0, 34.0];

/// What the page Crosshair has besides its table.
pub(super) const CROSSHAIR_OTHERS: [(&str, Place); 6] = [
    ("opt_x_units", UNITS[1]),
    ("opt_x_view", VIEW[1]),
    ("opt_x_color", COLOR[1]),
    ("opt_x_code", CODE),
    ("opt_x_use", CODE_USE),
    ("opt_x_copy", CODE_COPY),
];

pub(super) const CROSSHAIR: Table = Table {
    columns: &THREE,
    checks: &[
        Check(
            "cl_crosshair_custom",
            "Custom crosshair",
            [16.0, 10.0, 240.0, 20.0],
        ),
        Check(
            "cl_crosshairgap_useweaponvalue",
            "Add the gap of the weapon",
            [16.0, 154.0, 240.0, 20.0],
        ),
        Check("cl_crosshairdot", "Dot", [16.0, 178.0, 90.0, 20.0]),
        Check("cl_crosshair_t", "T shape", [118.0, 178.0, 138.0, 20.0]),
        Check(
            "cl_crosshairusealpha",
            "Opacity",
            [275.0, 244.0, 100.0, 20.0],
        ),
    ],
    choices: &[
        Choice {
            cvar: "cl_crosshairstyle",
            label: "Style",
            places: list(0, 34.0),
            names: &STYLES,
        },
        Choice {
            cvar: "cl_crosshair_drawoutline",
            label: "Outline",
            places: list(0, 202.0),
            names: &["None", "Full", "Left and above"],
        },
    ],
    numbers: &[
        number("cl_crosshairsize", "Length", third(0, 82.0), [0.0, 15.0], 1).pixels([0.0, 60.0]),
        number(
            "cl_crosshairthickness",
            "Thickness",
            third(0, 106.0),
            [0.0, 6.0],
            1,
        )
        .pixels([0.0, 20.0]),
        number("cl_crosshairgap", "Gap", third(0, 130.0), [-5.0, 10.0], 1).pixels([0.0, 40.0]),
        number(
            "cl_crosshair_outlinethickness",
            "Outline width",
            third(0, 226.0),
            [0.0, 3.0],
            1,
        ),
        channel("cl_crosshairoutline_r", "Outline red", third(0, 250.0)),
        channel("cl_crosshairoutline_g", "Outline green", third(0, 274.0)),
        channel("cl_crosshairoutline_b", "Outline blue", third(0, 298.0)),
        channel("cl_crosshairoutline_a", "Outline opacity", third(0, 322.0)),
        channel("cl_crosshaircolor_r", "Red", third(1, 172.0)),
        channel("cl_crosshaircolor_g", "Green", third(1, 196.0)),
        channel("cl_crosshaircolor_b", "Blue", third(1, 220.0)),
        channel("cl_crosshairalpha", "", third(1, 244.0)),
        channel(
            "cl_crosshair_dynamic_spread_limit",
            "Widest opening",
            third(2, 10.0),
        ),
        number(
            "cl_crosshair_dynamic_splitdist",
            "Splits after",
            third(2, 34.0),
            [0.0, 30.0],
            0,
        ),
        part(
            "cl_crosshair_dynamic_maxdist_splitratio",
            "Outer part",
            third(2, 58.0),
        ),
        part(
            "cl_crosshair_dynamic_splitalpha_innermod",
            "Inner opacity",
            third(2, 82.0),
        ),
        part(
            "cl_crosshair_dynamic_splitalpha_outermod",
            "Outer opacity",
            third(2, 106.0),
        ),
        number(
            "cl_crosshair_sniper_width",
            "Scope lines",
            third(2, 130.0),
            [0.0, 20.0],
            0,
        ),
    ],
    notes: &[
        Note(
            "The picture has the crosshair as large as the game draws it, for the AK-47. \
             \"View\" changes only what is behind it.",
            [275.0, 276.0, 240.0, 68.0],
        ),
        Note(
            "A share code holds the whole crosshair. Codes of CS:GO and CS2 work too.",
            [534.0, 296.0, 240.0, 48.0],
        ),
    ],
    dividers: &[[534.0, 162.0, 240.0]],
};

pub(super) const RADAR: Table = Table {
    columns: &THREE,
    checks: &[
        Check(
            "cl_radar_custom",
            "Radar with the map",
            [16.0, 10.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_rotate",
            "Turn the map with the view",
            [16.0, 76.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_always_centered",
            "Keep the player in the middle",
            [16.0, 100.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_square",
            "Square instead of round",
            [16.0, 124.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_square_with_scoreboard",
            "Square with the scoreboard",
            [16.0, 148.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_north",
            "Mark for north",
            [16.0, 172.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_sites",
            "Bomb places and rescue zones",
            [16.0, 196.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_place_name",
            "Name of the place",
            [16.0, 220.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_enemies",
            "Enemies you see",
            [16.0, 244.0, 240.0, 20.0],
        ),
        Check(
            "cl_radar_scale_dynamic",
            "Zoom out for teammates",
            [16.0, 268.0, 240.0, 20.0],
        ),
    ],
    choices: &[Choice {
        cvar: "cl_teammate_colors_show",
        label: "Teammates",
        places: list(0, 292.0),
        names: &["One color", "Own colors", "With letters"],
    }],
    numbers: &[
        number("cl_hud_radar_scale", "Size", third(1, 76.0), [0.5, 3.0], 2),
        number("cl_radar_scale", "Zoom", third(1, 100.0), [0.25, 3.0], 2),
        number(
            "cl_radar_scale_alternate",
            "Second zoom",
            third(1, 124.0),
            [0.25, 1.0],
            2,
        ),
        part("cl_hud_radar_x", "Left to right", third(1, 148.0)),
        part("cl_hud_radar_y", "Top to bottom", third(1, 172.0)),
        number(
            "cl_radar_icon_scale",
            "Icon size",
            third(1, 196.0),
            [0.5, 3.0],
            2,
        ),
        number(
            "cl_radar_icon_scale_min",
            "Least icon size",
            third(1, 220.0),
            [0.4, 1.0],
            2,
        ),
        number(
            "cl_hud_radar_alpha",
            "Opacity",
            third(2, 76.0),
            [0.1, 1.0],
            2,
        ),
        part(
            "cl_hud_radar_background_alpha",
            "Background",
            third(2, 100.0),
        ),
        part("cl_radar_map_alpha", "Map", third(2, 124.0)),
        part("cl_radar_view_cone", "View cone", third(2, 148.0)),
        part("cl_radar_noise", "Noise rings", third(2, 172.0)),
        part("cl_radar_map_edge", "Map edge", third(2, 196.0)),
    ],
    notes: &[
        Note(
            "Draws the radar over the overview picture of the map. Without it the game has the \
             radar of the original, and the rest of this page does not count.",
            [16.0, 32.0, 758.0, 34.0],
        ),
        Note(
            "A noise ring grows from you as far as others can hear the sound you just made. \
             Walking and crouching make none.",
            [275.0, 254.0, 499.0, 34.0],
        ),
        Note(
            "\"Left to right\" and \"Top to bottom\" say where on the screen the radar stands. It \
             turns faint where it would cover the crosshair.",
            [275.0, 292.0, 499.0, 34.0],
        ),
    ],
    dividers: &[],
};

/// The list of the colours of the HUD, the field and the bar of the own one, and the numbers of
/// the HUD in it.
pub(super) const HUD_COLOR: [Place; 2] = [[16.0, 10.0, 100.0, 22.0], [118.0, 10.0, 186.0, 22.0]];
pub(super) const OWN_LABEL: Place = [16.0, 40.0, 100.0, 22.0];
pub(super) const FIELD: Place = [118.0, 40.0, 160.0, 92.0];
pub(super) const BAR: Place = [284.0, 40.0, 20.0, 92.0];
pub(super) const STRIP: Place = [16.0, 142.0, 758.0, 44.0];

pub(super) const HUD: Table = Table {
    columns: &TWO,
    checks: &[
        // The order of its number keys is not that of the original menu.
        Check(
            "cl_buymenu_style",
            "CS2 buy menu",
            [16.0, 210.0, 200.0, 20.0],
        ),
        Check(
            "cl_buymenu_icons",
            "Flat icons in it",
            [16.0, 234.0, 200.0, 20.0],
        ),
        Check(
            "cl_mod_hud",
            "Pictures and text of mods",
            [16.0, 298.0, 200.0, 20.0],
        ),
    ],
    choices: &[],
    numbers: &[
        channel("cl_hud_color_r", "Red", half(1, 40.0)),
        channel("cl_hud_color_g", "Green", half(1, 64.0)),
        channel("cl_hud_color_b", "Blue", half(1, 88.0)),
        part(
            "cl_buymenu_background_alpha",
            "Its background",
            half(0, 258.0),
        ),
    ],
    notes: &[
        Note(
            "The color of health, armor, time, money and ammunition.",
            [404.0, 10.0, 370.0, 22.0],
        ),
        Note(
            "All categories side by side. Two number keys buy: the column, then the item.",
            [222.0, 210.0, 552.0, 20.0],
        ),
        Note(
            "Drawings in the color of the HUD instead of the pictures of the original menu.",
            [222.0, 234.0, 552.0, 20.0],
        ),
        Note(
            "What mods for this client draw over the picture. Off hides all of it.",
            [222.0, 298.0, 552.0, 20.0],
        ),
    ],
    dividers: &[[16.0, 198.0, 758.0], [16.0, 288.0, 758.0]],
};

/// Only the client in the browser has them.
pub(super) const TOUCH: Check = Check(
    "cl_touch_buttons",
    "Buttons for touch screens",
    [16.0, 322.0, 200.0, 20.0],
);
pub(super) const TOUCH_NOTE: Note = Note(
    "On a phone or a tablet: buttons to move, aim and fire on the picture.",
    [222.0, 322.0, 552.0, 20.0],
);
