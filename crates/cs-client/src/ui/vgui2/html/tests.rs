//! The pages are laid out here with letter widths that Windows gave for Tahoma, so the places in
//! these tests are the ones measured in pictures of the original, on any system.

use std::fmt::Write;

use super::layout::{Item, Measure, Metrics};
use super::style::Font;
use super::*;

mod window;

/// `GetCharWidth32` of Tahoma with 16 pixels, letters 32 to 126: normal and bold.
const TAHOMA: [[u8; 95]; 2] = [
    [
        5, 4, 6, 12, 9, 16, 11, 3, 6, 6, 9, 12, 5, 6, 5, 6, 9, 9, 9, 9, 9, 9, 9, 9, 9, 9, 6, 6, 12,
        12, 12, 8, 15, 11, 9, 10, 11, 9, 8, 11, 11, 6, 7, 9, 8, 12, 11, 12, 9, 12, 10, 9, 10, 11,
        10, 14, 9, 10, 9, 6, 6, 6, 12, 9, 9, 8, 9, 7, 9, 8, 5, 9, 9, 4, 5, 8, 4, 14, 9, 9, 9, 9, 6,
        7, 5, 9, 8, 12, 8, 8, 7, 8, 6, 8, 12,
    ],
    [
        5, 5, 7, 13, 10, 19, 13, 4, 7, 7, 10, 13, 5, 7, 5, 9, 10, 10, 10, 10, 10, 10, 10, 10, 10,
        10, 6, 6, 13, 13, 13, 9, 15, 12, 11, 11, 12, 10, 9, 12, 12, 7, 8, 11, 9, 14, 12, 12, 11,
        12, 12, 10, 11, 12, 11, 16, 11, 11, 10, 7, 9, 7, 13, 10, 9, 10, 10, 8, 10, 10, 6, 10, 10,
        5, 6, 10, 5, 15, 10, 10, 10, 10, 7, 8, 7, 10, 9, 14, 10, 9, 9, 10, 10, 10, 13,
    ],
];

/// Every font is Tahoma; other sizes than 16 pixels are only near to the real ones.
struct Tahoma;

impl Measure for Tahoma {
    fn width(&mut self, font: &Font, text: &str) -> i32 {
        let widths = &TAHOMA[usize::from(font.bold)];
        let of = |c: char| {
            widths
                .get((c as usize).wrapping_sub(32))
                .copied()
                .unwrap_or(9)
        };
        let all: i32 = text.chars().map(|c| i32::from(of(c))).sum();
        all * font.pixels as i32 / 16
    }

    fn metrics(&mut self, font: &Font) -> Metrics {
        let descent = match font.pixels {
            0..15 => 2,
            15..18 => 3,
            _ => font.pixels as i32 / 5 + 1,
        };
        Metrics {
            ascent: font.pixels as i32,
            descent,
            lead: 0,
        }
    }
}

/// The lines of the page: the words with the same baseline, from the left to the right.
fn rows(doc: &HtmlDoc, width: i32) -> Vec<String> {
    let mut texts = doc.texts_with(width, &mut Tahoma);
    texts.sort_by_key(|t| (t.y, t.x));
    let mut out: Vec<(i32, String)> = Vec::new();
    for text in texts {
        match out.last_mut() {
            Some((y, row)) if *y == text.y => row.push_str(&text.text),
            _ => out.push((text.y, text.text)),
        }
    }
    out.into_iter().map(|(_, row)| row).collect()
}

fn text_of(doc: &HtmlDoc, word: &str) -> HtmlText {
    let texts = doc.texts_with(800, &mut Tahoma);
    let found = texts.iter().find(|t| t.text == word);
    found
        .unwrap_or_else(|| panic!("no {word:?} in {texts:?}"))
        .clone()
}

/// The filled areas of this colour.
fn fills(doc: &HtmlDoc, color: Rgba) -> Vec<[i32; 4]> {
    let page = doc.page(800, &mut Tahoma);
    let areas = page.items.iter().filter_map(|item| match item {
        Item::Fill(area, have) if *have == color => Some(*area),
        _ => None,
    });
    areas.collect()
}

fn sorted(places: impl Iterator<Item = i32>) -> Vec<i32> {
    let mut places: Vec<i32> = places.collect();
    places.sort_unstable();
    places.dedup();
    places
}

/// What `mods/community/vip_system.py` sends.
fn vip_page() -> String {
    let mut rows = String::new();
    for (name, text) in [
        (
            "Spawn Kit",
            "100 Kevlar + Helmet, HE/Flash/Smoke, Defuse Kit (CT)",
        ),
        (
            "Kill Bonus",
            "+$300 / +10 HP (+$500 / +20 HP on Headshot) + Golden Aura",
        ),
        (
            "VIP Arsenal",
            "Type /vipmenu from Round 2 for AK-47 / M4A1 / AWP + Deagle",
        ),
        (
            "Chat &amp; Slot",
            "Green [VIP] chat prefix &amp; reserved slot",
        ),
    ] {
        let cell = "<td style='border:1px solid #3A3218;padding:4px;'>";
        let _ = write!(rows, "<tr>{cell}<b>{name}</b></td>{cell}{text}</td></tr>");
    }
    format!(
        "<html><body style='background:#000000;color:#FFB000;font-family:Tahoma,Arial,sans-serif;\
         font-size:12px;margin:10px;'><div style='border:1px solid #FFB000;background:#0D0D0D;\
         padding:8px;'><h2 style='margin:0 0 8px 0;color:#FFB000;border-bottom:1px solid #554400;\
         padding-bottom:4px;'>VIP PRIVILEGES (FLAG 't')</h2><table style='width:100%;\
         border-collapse:collapse;color:#E8D8A0;'>{rows}</table></div></body></html>"
    )
}

/// What `mods/std/statsx.py` sends for `/top15`; the server cuts it.
fn top15_page() -> String {
    let mut rows = String::new();
    for (at, (name, numbers)) in [
        ("Falcon", ["41", "12", "20", "3.42"]),
        ("[BOT] Mike &amp; &lt;Co&gt;", ["28", "19", "9", "1.47"]),
        ("Third", ["17", "17", "6", "1.00"]),
        ("x", ["9", "14", "2", "0.64"]),
        ("long.name.with.dots.and.more", ["3", "22", "1", "0.14"]),
        ("Zed", ["0", "5", "0", "0.00"]),
    ]
    .into_iter()
    .enumerate()
    {
        let _ = write!(rows, "<tr><td class='num'>{}</td><td>{name}</td>", at + 1);
        for number in numbers {
            let _ = write!(rows, "<td class='num'>{number}</td>");
        }
        rows.push_str("</tr>");
    }
    format!(
        "<html><head><style>body{{background:#000000;color:#FFB000;font-family:Tahoma,Verdana,\
         sans-serif;font-size:12px;margin:8px;}}h2{{margin:0 0 8px 0;color:#FFB000;font-size:15px;\
         letter-spacing:1px;border-bottom:1px solid #FFB000;padding-bottom:4px;}}table{{width:100%;\
         border-collapse:collapse;background:#0A0A0A;}}th{{background:#221A08;color:#FFB000;\
         text-align:left;padding:4px 6px;border:1px solid #554418;font-weight:bold;}}td{{padding:3px \
         6px;border:1px solid #2A220C;color:#E6D29C;}}tr:nth-child(even) td{{background:#12100A;}}\
         .num{{text-align:right;color:#FFB000;}}</style></head><body><h2>COUNTER-STRIKE 1.6 &mdash; \
         TOP 15 PLAYERS</h2><table><tr><th>#</th><th>Player</th><th class='num'>Kills</th>\
         <th class='num'>Deaths</th><th class='num'>HS</th><th class='num'>K/D</th></tr>{rows}\
         </table></body></html>"
    )
}

/// Every place here is from a picture of build 10210 at 1280x800.
#[test]
fn the_vip_page_has_its_lines_where_the_original_has_them() {
    let doc = parse_html_page(&vip_page());
    let line = [0x3a, 0x32, 0x18, 255];
    let lines = fills(&doc, line);
    let tall = lines.iter().filter(|a| a[2] == 1 && a[3] > 1);
    assert_eq!(sorted(tall.map(|a| a[0])), [19, 157, 780]);
    let flat = lines.iter().filter(|a| a[3] == 1 && a[2] > 1);
    assert_eq!(sorted(flat.map(|a| a[1])), [54, 82, 110, 138, 166]);
    // The frame of the box and the line below the heading.
    let frame = fills(&doc, [255, 176, 0, 255]);
    let ends = |side: usize| sorted(frame.iter().flat_map(|a| [a[side], a[side] + a[side + 2]]));
    assert_eq!((ends(0)[0], *ends(0).last().unwrap()), (10, 790));
    assert_eq!((ends(1)[0], *ends(1).last().unwrap()), (10, 176));
    assert_eq!(fills(&doc, [0x55, 0x44, 0, 255]), [[19, 45, 762, 1]]);
    let name = text_of(&doc, "Spawn");
    assert_eq!((name.x, name.size, name.bold), (24, 16, true));
    assert_eq!(text_of(&doc, "Kevlar").x, 162 + 27 + 5);
    assert_eq!(name.color, [0xe8, 0xd8, 0xa0, 255]);
}

#[test]
fn the_top15_page_has_its_lines_where_the_original_has_them() {
    // The picture has the page as far as the name of the last player.
    let page = top15_page();
    let doc = parse_html_page(&page[..page.find("Zed").unwrap()]);
    let head = fills(&doc, [0x55, 0x44, 0x18, 255]);
    let tall = head.iter().filter(|a| a[2] == 1 && a[3] > 1);
    assert_eq!(sorted(tall.map(|a| a[0])), [8, 52, 450, 531, 652, 712, 791]);
    let body = fills(&doc, [0x2a, 0x22, 0x0c, 255]);
    let flat = body.iter().filter(|a| a[3] == 1 && a[2] > 1);
    let flat = sorted(flat.map(|a| a[1]).filter(|y| *y > 67));
    assert_eq!(flat, [93, 119, 145, 171, 197, 223]);
    // Every second row has another background, and numbers stand at the right side.
    assert_eq!(fills(&doc, [0x12, 0x10, 0x0a, 255]).len(), 3 * 6);
    let kills = text_of(&doc, "41");
    assert_eq!(kills.x + kills.width, 531 - 6);
    assert_eq!(text_of(&doc, "Kills").color, [255, 176, 0, 255]);
}

#[test]
fn a_page_that_is_cut_anywhere_keeps_what_came_before() {
    for page in [
        top15_page(),
        vip_page(),
        "<b>a<i>b</b>c<pre>d\ne</pre><ul><li>f<li>g".into(),
    ] {
        let all: String = rows(&parse_html_page(&page), 800).concat();
        let mut most = 0;
        for end in (0..page.len()).filter(|end| page.is_char_boundary(*end)) {
            let cut = rows(&parse_html_page(&page[..end]), 800).concat();
            let same = cut
                .bytes()
                .zip(all.bytes())
                .take_while(|(a, b)| a == b)
                .count();
            // An entity without its end may show some letters, and the start of a tag inside a
            // table stands before the table.
            let is_tag = page[..end].ends_with('<') || page[..end].ends_with("</");
            assert!(is_tag || same + 8 >= cut.len(), "at {end}: {cut:?}");
            assert!(
                cut.len() + 8 >= most,
                "at {end}: {} after {most}",
                cut.len()
            );
            most = most.max(cut.len());
        }
        assert!(most + 8 >= all.len(), "{most} of {}", all.len());
    }
}

#[test]
fn entities_have_the_signs_of_the_browser() {
    let show = |html: &str| rows(&parse_html_page(html), 800).concat();
    let names = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg macr \
        deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 \
        iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave \
        Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute \
        Ucirc Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave \
        eacute ecirc euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml \
        divide oslash ugrave uacute ucirc uuml yacute thorn yuml";
    let mut code = 0xa0;
    for name in names.split_whitespace() {
        let sign = char::from_u32(code).unwrap();
        assert_eq!(show(&format!("a&{name};b")), format!("a{sign}b"), "{name}");
        code += 1;
    }
    assert_eq!(code, 0x100);
    assert_eq!(
        show("&mdash;&ndash;&hellip;&bull;&lsquo;&rsquo;&ldquo;&rdquo;&sbquo;&bdquo;&trade;&euro;"),
        "\u{2014}\u{2013}\u{2026}\u{2022}\u{2018}\u{2019}\u{201c}\u{201d}\u{201a}\u{201e}\u{2122}\u{20ac}"
    );
    assert_eq!(show("&lt;b&gt; &quot;&amp;&apos;"), "<b> \"&'");
    // Numbers, also those of Windows-1252, and what is no sign at all.
    assert_eq!(
        show("&#65;&#x42;&#X43;&#8212;&#150;&#x93;"),
        "ABC\u{2014}\u{2013}\u{201c}"
    );
    assert_eq!(
        show("&#0;&#xD800;&#99999999999999;"),
        "\u{fffd}\u{fffd}\u{fffd}"
    );
    // The old names work without the semicolon; others stay as they are.
    assert_eq!(
        show("AT&T &copy 2026 &ampx &nosuch; &#; & &mdash"),
        "AT&T \u{a9} 2026 &x &nosuch; &#; & &mdash"
    );
    let doc = parse_html_page("<a href='http://x/?a=1&copy=2&amp;b=3'>go</a>");
    assert_eq!(
        text_of(&doc, "go").link.as_deref(),
        Some("http://x/?a=1&copy=2&b=3")
    );
}

#[test]
fn tables_know_the_attributes_of_old_pages() {
    let doc = parse_html_page(
        "<body bgcolor=#101010 text=silver><table border=1 cellspacing=2 cellpadding=4 width=400 \
         bgcolor=#202020 align=center><tr bgcolor=#0000ff><th colspan=2>Head<th width=100>Side\
         <tr><td rowspan=2 valign=top>one<td align=right>right<td align=center bgcolor=#ff0000>mid\
         <tr><td height=60>low<td>&nbsp;</table>",
    );
    assert_eq!(doc.background(), Some([16, 16, 16, 255]));
    assert_eq!(fills(&doc, [0x20, 0x20, 0x20, 255])[0][0], 200);
    assert_eq!(fills(&doc, [0x20, 0x20, 0x20, 255])[0][2], 400);
    // The colour of a row shows in its cells, not between them.
    let blue = fills(&doc, [0, 0, 255, 255]);
    assert_eq!(blue.len(), 2);
    assert_eq!(blue[0][0] + blue[0][2] + 2, blue[1][0]);
    let red = fills(&doc, [255, 0, 0, 255])[0];
    assert_eq!((red[0], red[2]), (blue[1][0], blue[1][2]));
    let right = text_of(&doc, "right");
    assert_eq!(right.x + right.width, red[0] - 2 - 1 - 4);
    let mid = text_of(&doc, "mid");
    assert_eq!(mid.x, red[0] + (red[2] - mid.width + 1) / 2);
    // Text in the middle of a high cell, and at the upper side with `valign`.
    assert_eq!(text_of(&doc, "one").y, right.y);
    assert!(text_of(&doc, "low").y > right.y + 40);
    // Heads are bold and stand in the middle.
    let head = text_of(&doc, "Head");
    assert!(head.bold);
    assert_eq!(head.x, blue[0][0] + (blue[0][2] - head.width + 1) / 2);
}

#[test]
fn style_sheets_choose_by_tag_class_and_number() {
    let doc = parse_html_page(
        "<style>/* old */ <!-- p{color:#111} .a{color:#222} #b{color:#333} p.a{font-size:20px} \
         div .a, h1{font-weight:bold} td:first-child{color:#444} @media print{p{color:red}} \
         p{colour:red;color:#nothing} --></style><p>one<p class='x a'>two<p id=b class=a>three\
         <p id=b style='color:#555;background:url(http://x/y.png) #060606'>four<div><p class=a>five\
         </div><table><tr><td>six<td>seven</table>",
    );
    let look = |word: &str| {
        let text = text_of(&doc, word);
        (text.color[0], text.size, text.bold)
    };
    assert_eq!(look("one"), (0x11, 16, false));
    assert_eq!(look("two"), (0x22, 20, false));
    assert_eq!(look("three"), (0x33, 20, false));
    assert_eq!(look("four"), (0x55, 16, false));
    assert_eq!(look("five"), (0x22, 20, true));
    assert_eq!(look("six"), (0x44, 16, false));
    assert_eq!(look("seven"), (0, 16, false));
    assert_eq!(fills(&doc, [6, 6, 6, 255]).len(), 1);
}

#[test]
fn boxes_have_borders_paddings_and_margins() {
    let doc = parse_html_page(
        "<body style='margin:0'><div style='width:200px;margin:10px auto;padding:5px 7px;\
         border:2px solid #123456;background:#654321;text-align:right'>end</div><center>mid</center>",
    );
    let area = [800 - 218, 0].map(|free: i32| free / 2);
    assert_eq!(
        fills(&doc, [0x65, 0x43, 0x21, 255]),
        [[area[0], 10, 218, 33]]
    );
    let end = text_of(&doc, "end");
    assert_eq!((end.x + end.width, end.y), (area[0] + 209, 10 + 7 + 16));
    let mid = text_of(&doc, "mid");
    assert_eq!((mid.x, mid.y), ((800 - mid.width + 1) / 2, 43 + 10 + 16));
}

/// Nothing on a page is loaded, and what belongs to a script or a sheet is not shown.
#[test]
fn a_page_shows_text_only() {
    let doc = parse_html_page(
        "<script src=http://x/a.js>document.write('no')</script><style>@import url(http://x/b);\
         </style><link rel=stylesheet href=http://x/c><meta http-equiv=refresh content='0;url=http:\
         //x/'><iframe src=http://x/>no</iframe><img src=http://x/d.png>yes<!-- no --><title>no",
    );
    assert_eq!(rows(&doc, 800).concat().trim(), "yes");
}

/// Pages of a server that means harm: each is worked on for a short time and stays small.
#[test]
fn hostile_pages_end() {
    let many = |part: &str| part.repeat(70_000 / part.len());
    let rules: String = (0..3000)
        .map(|i| format!("b b b b b b b .c{i}{{color:red}}"))
        .collect();
    let fonts: String = (0..4000)
        .map(|i| format!("<font color=#{i:06x}>"))
        .collect();
    let pages = [
        many("<div>"),
        many("<b><p>"),
        many("<table><tr><td>"),
        many("<td>"),
        format!("<table>{}", many("<td colspan=9999 rowspan=9999>x")),
        format!("<table>{}", many("<tr><td rowspan=65534>")),
        format!("<table>{}", many("<td colspan=1000 width=100%>x")),
        "<table border=99999999 cellpadding=99999999 cellspacing=99999999 width=99999999999%><td \
         colspan=99999999999999999999 rowspan=-5 width=-7 height=99999999999>x"
            .to_string(),
        many("x"),
        format!("<pre>{}", many("\t \n")),
        many("<li>"),
        many("<ul><li>"),
        format!("{}{}", fonts, many("<p>x")),
        format!("<style>{rules}</style>{}", many("<b>")),
        format!("<style>{}", many("{[(\"'")),
        many("&"),
        many("<a href="),
        many("</p>"),
        many("<!--"),
        "<p style='font-size:1e30px;margin:-1e30px;width:1e30%;line-height:1e30;letter-spacing:1e30px;\
         border:1e30px dashed red;padding:1e30em'>x y"
            .to_string(),
        "<div style='font-size:nan;width:infpx;height:-5px;border:3px dotted;height:99999999px'>x"
            .to_string(),
        many("<div style='border:1px dotted red;padding:90px;width:9999999px'>"),
        many("<table style='border-collapse:collapse' border=1><td>"),
        "\u{0}<\u{0}b\u{0}>\u{f780}\u{f7ff}\u{10ffff}&#x10ffff;".to_string(),
    ];
    for (at, page) in pages.iter().enumerate() {
        let start = std::time::Instant::now();
        for width in [800, 1] {
            let doc = parse_html_page(page);
            let made = doc.page(width, &mut Tahoma);
            let begin: String = page.chars().take(40).collect();
            assert!(
                made.items.len() <= 400_000,
                "{at} {begin}: {}",
                made.items.len()
            );
            assert!(made.width <= layout::LIMIT && made.height <= layout::LIMIT);
        }
        // Without limits these take minutes or end the program.
        assert!(
            start.elapsed().as_secs() < 30,
            "page {at} takes {:?}",
            start.elapsed()
        );
    }
}

const RETAIL_MOTD: &str = r#"<!DOCTYPE HTML>
<html><head><title>Cstrike MOTD</title>
<style type="text/css">
body { background: #000; margin: 8px; color: #FFB000; font: normal 16px/20px Verdana, Tahoma, sans-serif; }
a { color: #FFF; text-decoration: underline; }
a:hover { color: #EEE; text-decoration: none; }
</style></head><body>
You are playing Counter-Strike v1.6<br>
Visit the official CS web site @<br>
www.counter-strike.net<br>
<a href="http://www.counter-strike.net">Visit Counter-Strike.net</a>
</body></html>"#;

#[test]
fn parses_retail_motd_css_and_clickable_link() {
    let doc = parse_html_doc(RETAIL_MOTD);
    assert_eq!(doc.background(), Some([0, 0, 0, 255]));
    let all = rows(&doc, 800);
    assert_eq!(
        all,
        [
            "You are playing Counter-Strike v1.6",
            "Visit the official CS web site @",
            "www.counter-strike.net",
            "Visit Counter-Strike.net"
        ]
    );
    let first = text_of(&doc, "You");
    assert_eq!(
        (first.color, first.size, first.x),
        ([255, 176, 0, 255], 16, 8)
    );
    assert_eq!(first.link, None);
    let texts = doc.texts_with(800, &mut Tahoma);
    let link: Vec<_> = texts.iter().filter(|t| t.link.is_some()).collect();
    assert_eq!(
        link.iter().map(|t| t.text.as_str()).collect::<String>(),
        all[3]
    );
    for part in link {
        assert_eq!(part.link.as_deref(), Some("http://www.counter-strike.net"));
        assert_eq!(part.color, [255, 255, 255, 255]);
        assert_eq!(part.hover_color, [238, 238, 238, 255]);
        assert!(part.underline && !part.hover_underline);
        assert_eq!(part.y, first.y + 3 * 20);
    }
}

#[test]
fn gap_282_pre_keeps_newlines_indentation_and_blank_lines() {
    let doc = parse_html_doc("<pre>\nRules:\n  1. No camping\n\n  2. Be nice\n</pre><p>after</p>");
    assert_eq!(
        rows(&doc, 800),
        ["Rules:", "  1. No camping", "  2. Be nice", "after"]
    );
    let texts = doc.texts_with(800, &mut Tahoma);
    let y = |word: &str| texts.iter().find(|t| t.text.contains(word)).unwrap().y;
    let line = y("camping") - y("Rules:");
    assert!(line > 0);
    assert_eq!(
        y("nice") - y("camping"),
        2 * line,
        "the empty line has its height"
    );
}

#[test]
fn gap_282_plain_text_motd_does_not_collapse_newlines() {
    let doc = parse_html_doc("Welcome to the server\r\nRule 1:  no cheating\r\n\r\nHave fun");
    assert_eq!(
        rows(&doc, 800),
        ["Welcome to the server", "Rule 1:  no cheating", "Have fun"]
    );
    let texts = doc.texts_with(800, &mut Tahoma);
    let y = |word: &str| texts.iter().find(|t| t.text.contains(word)).unwrap().y;
    assert_eq!(
        y("Have") - y("cheating"),
        2 * (y("cheating") - y("Welcome"))
    );
}

/// The message window reads a text without tags like any page, as the original does.
#[test]
fn a_message_without_tags_is_a_page_too() {
    let doc = parse_html_page("Welcome  to\r\nthe\r\n\r\nserver");
    assert_eq!(rows(&doc, 800), ["Welcome to the server"]);
    assert_eq!(doc.background(), None);
    let text = text_of(&doc, "Welcome");
    assert_eq!((text.x, text.size, text.color), (8, 16, [0, 0, 0, 255]));
}

#[test]
fn gap_282_inline_markup_keeps_word_separation() {
    let doc = parse_html_doc("<p>Hello <b>big</b> world <i>!</i></p>");
    assert_eq!(rows(&doc, 800), ["Hello big world !"]);
    assert!(text_of(&doc, "big").bold && !text_of(&doc, "world").bold);
    assert!(text_of(&doc, "!").italic);
}

#[test]
fn gap_282_font_close_tag_pops_only_what_its_open_tag_pushed() {
    // `<font size>` changes only the size; its end must not end the red of the outer one.
    let doc =
        parse_html_doc("<font color=\"#f00\">red <font size=\"5\">big</font> still</font> plain");
    let look = |word: &str| (text_of(&doc, word).color, text_of(&doc, word).size);
    let (red, amber) = ([255, 0, 0, 255], [255, 176, 0, 255]);
    assert_eq!(look("red"), (red, 14));
    // The size 5 of the browser.
    assert_eq!(look("big"), (red, 24));
    assert_eq!(look("still"), (red, 14));
    assert_eq!(look("plain"), (amber, 14));
    // One end too many does no harm.
    let doc = parse_html_doc("<font color=\"#0f0\">g</font></font> after");
    let texts = doc.texts_with(800, &mut Tahoma);
    assert!(texts.iter().all(|t| t.size == 14), "{texts:?}");
    assert_eq!(text_of(&doc, "after").color, amber);
}

/// The browser moves a word that does not fit to a line of its own, but does not cut it.
#[test]
fn gap_282_long_words_get_a_line_of_their_own() {
    let doc = parse_html_page("<body style='margin:0'>aa bb  cc abcdefghijklmnop dd");
    assert_eq!(rows(&doc, 800), ["aa bb cc abcdefghijklmnop dd"]);
    assert_eq!(rows(&doc, 50), ["aa bb", "cc", "abcdefghijklmnop", "dd"]);
    assert!(doc.page(50, &mut Tahoma).width > 50);
}
