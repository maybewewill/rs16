//! Colours of a page.

/// Red, green, blue and opacity.
pub type Rgba = [u8; 4];

pub(super) const BLACK: Rgba = [0, 0, 0, 255];
pub(super) const WHITE: Rgba = [255; 4];

/// The colour names of CSS 3.
const NAMES: &str = "aliceblue f0f8ff antiquewhite faebd7 aqua 00ffff aquamarine 7fffd4 azure \
    f0ffff beige f5f5dc bisque ffe4c4 black 000000 blanchedalmond ffebcd blue 0000ff blueviolet \
    8a2be2 brown a52a2a burlywood deb887 cadetblue 5f9ea0 chartreuse 7fff00 chocolate d2691e coral \
    ff7f50 cornflowerblue 6495ed cornsilk fff8dc crimson dc143c cyan 00ffff darkblue 00008b \
    darkcyan 008b8b darkgoldenrod b8860b darkgray a9a9a9 darkgreen 006400 darkgrey a9a9a9 \
    darkkhaki bdb76b darkmagenta 8b008b darkolivegreen 556b2f darkorange ff8c00 darkorchid 9932cc \
    darkred 8b0000 darksalmon e9967a darkseagreen 8fbc8f darkslateblue 483d8b darkslategray 2f4f4f \
    darkslategrey 2f4f4f darkturquoise 00ced1 darkviolet 9400d3 deeppink ff1493 deepskyblue 00bfff \
    dimgray 696969 dimgrey 696969 dodgerblue 1e90ff firebrick b22222 floralwhite fffaf0 \
    forestgreen 228b22 fuchsia ff00ff gainsboro dcdcdc ghostwhite f8f8ff gold ffd700 goldenrod \
    daa520 gray 808080 green 008000 greenyellow adff2f grey 808080 honeydew f0fff0 hotpink ff69b4 \
    indianred cd5c5c indigo 4b0082 ivory fffff0 khaki f0e68c lavender e6e6fa lavenderblush fff0f5 \
    lawngreen 7cfc00 lemonchiffon fffacd lightblue add8e6 lightcoral f08080 lightcyan e0ffff \
    lightgoldenrodyellow fafad2 lightgray d3d3d3 lightgreen 90ee90 lightgrey d3d3d3 lightpink \
    ffb6c1 lightsalmon ffa07a lightseagreen 20b2aa lightskyblue 87cefa lightslategray 778899 \
    lightslategrey 778899 lightsteelblue b0c4de lightyellow ffffe0 lime 00ff00 limegreen 32cd32 \
    linen faf0e6 magenta ff00ff maroon 800000 mediumaquamarine 66cdaa mediumblue 0000cd \
    mediumorchid ba55d3 mediumpurple 9370db mediumseagreen 3cb371 mediumslateblue 7b68ee \
    mediumspringgreen 00fa9a mediumturquoise 48d1cc mediumvioletred c71585 midnightblue 191970 \
    mintcream f5fffa mistyrose ffe4e1 moccasin ffe4b5 navajowhite ffdead navy 000080 oldlace \
    fdf5e6 olive 808000 olivedrab 6b8e23 orange ffa500 orangered ff4500 orchid da70d6 \
    palegoldenrod eee8aa palegreen 98fb98 paleturquoise afeeee palevioletred db7093 papayawhip \
    ffefd5 peachpuff ffdab9 peru cd853f pink ffc0cb plum dda0dd powderblue b0e0e6 purple 800080 \
    red ff0000 rosybrown bc8f8f royalblue 4169e1 saddlebrown 8b4513 salmon fa8072 sandybrown \
    f4a460 seagreen 2e8b57 seashell fff5ee sienna a0522d silver c0c0c0 skyblue 87ceeb slateblue \
    6a5acd slategray 708090 slategrey 708090 snow fffafa springgreen 00ff7f steelblue 4682b4 tan \
    d2b48c teal 008080 thistle d8bfd8 tomato ff6347 turquoise 40e0d0 violet ee82ee wheat f5deb3 \
    white ffffff whitesmoke f5f5f5 yellow ffff00 yellowgreen 9acd32";

fn hex(digits: &str) -> Option<Rgba> {
    let nibbles: Vec<u8> = digits
        .chars()
        .map(|c| c.to_digit(16).map(|d| d as u8))
        .collect::<Option<_>>()?;
    match nibbles[..] {
        [r, g, b] => Some([r * 17, g * 17, b * 17, 255]),
        [r, r2, g, g2, b, b2] => Some([r * 16 + r2, g * 16 + g2, b * 16 + b2, 255]),
        _ => None,
    }
}

fn named(name: &str) -> Option<Rgba> {
    let mut words = NAMES.split_whitespace();
    while let (Some(known), Some(value)) = (words.next(), words.next()) {
        if known.eq_ignore_ascii_case(name) {
            return hex(value);
        }
    }
    None
}

/// `rgb()` and `rgba()`.
fn function(text: &str) -> Option<Rgba> {
    let lower = text.to_ascii_lowercase();
    let (name, rest) = lower.split_once('(')?;
    let parts: Vec<&str> = rest.trim_end().strip_suffix(')')?.split(',').collect();
    if !matches!((name.trim(), parts.len()), ("rgb", 3) | ("rgba", 4)) {
        return None;
    }
    let mut out = WHITE;
    for (i, part) in parts.iter().enumerate() {
        let (part, scale) = match part.trim().strip_suffix('%') {
            Some(percent) => (percent, 2.55),
            None => (part.trim(), if i == 3 { 255.0 } else { 1.0 }),
        };
        out[i] = (super::css::number(part)? * scale).clamp(0.0, 255.0) as u8;
    }
    Some(out)
}

/// A colour of a style sheet. Without a document type a page may leave out the `#`.
pub(super) fn css(text: &str, quirks: bool) -> Option<Rgba> {
    let text = text.trim();
    if text.eq_ignore_ascii_case("transparent") {
        return Some([0; 4]);
    }
    match text.strip_prefix('#') {
        Some(digits) => hex(digits),
        None => named(text)
            .or_else(|| function(text))
            .or_else(|| hex(text).filter(|_| quirks)),
    }
}

/// A colour of an attribute. Anything is a colour there: what is no hex digit counts as 0.
pub(super) fn attribute(text: &str) -> Option<Rgba> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("transparent") {
        return None;
    }
    if let Some(known) = named(text) {
        return Some(known);
    }
    if text.len() == 4
        && let Some(short) = text.strip_prefix('#').and_then(hex)
    {
        return Some(short);
    }
    let text = text.strip_prefix('#').unwrap_or(text);
    let mut digits: Vec<u8> = text
        .chars()
        .take(128)
        .map(|c| c.to_digit(16).unwrap_or(0) as u8)
        .collect();
    while digits.is_empty() || !digits.len().is_multiple_of(3) {
        digits.push(0);
    }
    let len = digits.len() / 3;
    let mut parts: Vec<&[u8]> = digits.chunks(len).collect();
    for part in &mut parts {
        *part = &part[len.saturating_sub(8)..];
    }
    while parts[0].len() > 2 && parts.iter().all(|p| p[0] == 0) {
        for part in &mut parts {
            *part = &part[1..];
        }
    }
    let value = |p: &[u8]| match *p {
        [one] => one,
        [high, low, ..] => high * 16 + low,
        [] => 0,
    };
    Some([value(parts[0]), value(parts[1]), value(parts[2]), 255])
}

/// `top` painted over `below`, which is opaque.
pub(super) fn over(top: Rgba, below: Rgba) -> Rgba {
    let a = u32::from(top[3]);
    let mix = |i: usize| ((u32::from(top[i]) * a + u32::from(below[i]) * (255 - a)) / 255) as u8;
    [mix(0), mix(1), mix(2), 255]
}

/// The shaded side of an `inset` or `outset` border.
pub(super) fn dark(color: Rgba) -> Rgba {
    if color[..3] == [255; 3] {
        return [171, 171, 171, color[3]];
    }
    let part = |c: u8| f32::from(c) / 255.0;
    let most = color[..3].iter().map(|c| part(*c)).fold(0.0, f32::max);
    let keep = if most > 0.0 {
        ((most - 0.33) / most).max(0.0)
    } else {
        0.0
    };
    let shade = |c: u8| (keep * part(c) * 255.99) as u8;
    [shade(color[0]), shade(color[1]), shade(color[2]), color[3]]
}
