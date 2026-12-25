//! Character references of a page (`&mdash;`, `&#8226;`) and the old 8-bit characters.

/// Characters 160 to 255 in order. Pages may leave out the semicolon of these.
const LATIN1: &str = "nbsp iexcl cent pound curren yen brvbar sect uml copy ordf laquo not shy reg \
    macr deg plusmn sup2 sup3 acute micro para middot cedil sup1 ordm raquo frac14 frac12 frac34 \
    iquest Agrave Aacute Acirc Atilde Auml Aring AElig Ccedil Egrave Eacute Ecirc Euml Igrave \
    Iacute Icirc Iuml ETH Ntilde Ograve Oacute Ocirc Otilde Ouml times Oslash Ugrave Uacute Ucirc \
    Uuml Yacute THORN szlig agrave aacute acirc atilde auml aring aelig ccedil egrave eacute ecirc \
    euml igrave iacute icirc iuml eth ntilde ograve oacute ocirc otilde ouml divide oslash ugrave \
    uacute ucirc uuml yacute thorn yuml";

/// The other names that work without a semicolon.
const SHORT: [(&str, char); 8] = [
    ("amp", '&'),
    ("lt", '<'),
    ("gt", '>'),
    ("quot", '"'),
    ("AMP", '&'),
    ("LT", '<'),
    ("GT", '>'),
    ("QUOT", '"'),
];

/// Names of HTML 4 that need their semicolon.
const LONG: &str = "apos' OElig\u{152} oelig\u{153} Scaron\u{160} scaron\u{161} Yuml\u{178} \
    fnof\u{192} circ\u{2c6} tilde\u{2dc} Alpha\u{391} Beta\u{392} Gamma\u{393} Delta\u{394} \
    Epsilon\u{395} Zeta\u{396} Eta\u{397} Theta\u{398} Iota\u{399} Kappa\u{39a} Lambda\u{39b} \
    Mu\u{39c} Nu\u{39d} Xi\u{39e} Omicron\u{39f} Pi\u{3a0} Rho\u{3a1} Sigma\u{3a3} Tau\u{3a4} \
    Upsilon\u{3a5} Phi\u{3a6} Chi\u{3a7} Psi\u{3a8} Omega\u{3a9} alpha\u{3b1} beta\u{3b2} \
    gamma\u{3b3} delta\u{3b4} epsilon\u{3b5} zeta\u{3b6} eta\u{3b7} theta\u{3b8} iota\u{3b9} \
    kappa\u{3ba} lambda\u{3bb} mu\u{3bc} nu\u{3bd} xi\u{3be} omicron\u{3bf} pi\u{3c0} rho\u{3c1} \
    sigmaf\u{3c2} sigma\u{3c3} tau\u{3c4} upsilon\u{3c5} phi\u{3c6} chi\u{3c7} psi\u{3c8} \
    omega\u{3c9} thetasym\u{3d1} upsih\u{3d2} piv\u{3d6} ensp\u{2002} emsp\u{2003} \
    thinsp\u{2009} zwnj\u{200c} zwj\u{200d} lrm\u{200e} rlm\u{200f} ndash\u{2013} mdash\u{2014} \
    lsquo\u{2018} rsquo\u{2019} sbquo\u{201a} ldquo\u{201c} rdquo\u{201d} bdquo\u{201e} \
    dagger\u{2020} Dagger\u{2021} bull\u{2022} hellip\u{2026} permil\u{2030} prime\u{2032} \
    Prime\u{2033} lsaquo\u{2039} rsaquo\u{203a} oline\u{203e} frasl\u{2044} euro\u{20ac} \
    image\u{2111} weierp\u{2118} real\u{211c} trade\u{2122} alefsym\u{2135} larr\u{2190} \
    uarr\u{2191} rarr\u{2192} darr\u{2193} harr\u{2194} crarr\u{21b5} lArr\u{21d0} uArr\u{21d1} \
    rArr\u{21d2} dArr\u{21d3} hArr\u{21d4} forall\u{2200} part\u{2202} exist\u{2203} \
    empty\u{2205} nabla\u{2207} isin\u{2208} notin\u{2209} ni\u{220b} prod\u{220f} sum\u{2211} \
    minus\u{2212} lowast\u{2217} radic\u{221a} prop\u{221d} infin\u{221e} ang\u{2220} \
    and\u{2227} or\u{2228} cap\u{2229} cup\u{222a} int\u{222b} there4\u{2234} sim\u{223c} \
    cong\u{2245} asymp\u{2248} ne\u{2260} equiv\u{2261} le\u{2264} ge\u{2265} sub\u{2282} \
    sup\u{2283} nsub\u{2284} sube\u{2286} supe\u{2287} oplus\u{2295} otimes\u{2297} \
    perp\u{22a5} sdot\u{22c5} lceil\u{2308} rceil\u{2309} lfloor\u{230a} rfloor\u{230b} \
    lang\u{27e8} rang\u{27e9} loz\u{25ca} spades\u{2660} clubs\u{2663} hearts\u{2665} \
    diams\u{2666}";

/// Bytes 0x80 to 0x9f of the Windows character set; the five free ones stay as they are.
const WINDOWS: &str = "\u{20ac}\u{81}\u{201a}\u{192}\u{201e}\u{2026}\u{2020}\u{2021}\u{2c6}\
    \u{2030}\u{160}\u{2039}\u{152}\u{8d}\u{17d}\u{8f}\u{90}\u{2018}\u{2019}\u{201c}\u{201d}\
    \u{2022}\u{2013}\u{2014}\u{2dc}\u{2122}\u{161}\u{203a}\u{153}\u{9d}\u{17e}\u{178}";

/// The longest name above.
const LONGEST: usize = 8;

/// A byte of the Windows character set (code page 1252).
pub(super) fn windows_1252(byte: u8) -> char {
    match byte {
        0x80..=0x9f => WINDOWS
            .chars()
            .nth(usize::from(byte - 0x80))
            .unwrap_or('\u{fffd}'),
        _ => char::from(byte),
    }
}

/// A name that may stand without its semicolon.
fn short(name: &str) -> Option<char> {
    let known = SHORT.iter().find(|(n, _)| *n == name).map(|(_, c)| *c);
    known.or_else(|| {
        let at = LATIN1.split_whitespace().position(|n| n == name)?;
        char::from_u32(160 + at as u32)
    })
}

fn long(name: &str) -> Option<char> {
    LONG.split_whitespace().find_map(|entry| {
        let c = entry.chars().next_back()?;
        (entry.strip_suffix(c) == Some(name)).then_some(c)
    })
}

/// The number after `&#`, with the bytes it takes.
fn number(text: &str) -> Option<(char, usize)> {
    let hex = text.starts_with(['x', 'X']);
    let digits = &text[usize::from(hex)..];
    let radix = if hex { 16 } else { 10 };
    let len = digits
        .bytes()
        .take_while(|b| char::from(*b).is_digit(radix));
    let len = len.count();
    if len == 0 {
        return None;
    }
    let value = digits[..len].bytes().fold(0u32, |v, b| {
        let digit = char::from(b).to_digit(radix).unwrap_or(0);
        v.saturating_mul(radix).saturating_add(digit)
    });
    let c = match value {
        0x80..=0x9f => windows_1252(value as u8),
        0 => '\u{fffd}',
        _ => char::from_u32(value).unwrap_or('\u{fffd}'),
    };
    let end = usize::from(hex) + len;
    Some((c, end + usize::from(text[end..].starts_with(';'))))
}

/// The reference behind an `&`, with the bytes it takes.
fn reference(text: &str, attribute: bool) -> Option<(char, usize)> {
    if let Some(rest) = text.strip_prefix('#') {
        return number(rest).map(|(c, len)| (c, len + 1));
    }
    let len = text.bytes().take_while(u8::is_ascii_alphanumeric).count();
    if len <= LONGEST && text[len..].starts_with(';') {
        let name = &text[..len];
        if let Some(c) = short(name).or_else(|| long(name)) {
            return Some((c, len + 1));
        }
    }
    let end = (2..=len.min(LONGEST))
        .rev()
        .find(|n| short(&text[..*n]).is_some())?;
    // `?a=1&copy=2` in an address is no sign.
    let goes_on = |c: char| c == '=' || c.is_ascii_alphanumeric();
    if attribute && text[end..].starts_with(goes_on) {
        return None;
    }
    short(&text[..end]).map(|c| (c, end))
}

/// `text` with its references replaced; one that is not known stays as it is written.
pub(super) fn decode(text: &str, attribute: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        match reference(rest, attribute) {
            Some((c, len)) => {
                out.push(c);
                rest = &rest[len..];
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}
