//! What kind of element a tag makes.

pub(super) fn is_section(tag: &str) -> bool {
    matches!(tag, "tbody" | "thead" | "tfoot")
}

pub(super) fn is_heading(tag: &str) -> bool {
    matches!(tag, "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
}

pub(super) fn is_formatting(tag: &str) -> bool {
    matches!(
        tag,
        "a" | "b"
            | "big"
            | "code"
            | "em"
            | "font"
            | "i"
            | "nobr"
            | "s"
            | "small"
            | "strike"
            | "strong"
            | "tt"
            | "u"
    )
}

/// Block elements that close an open paragraph.
pub(super) fn is_block(tag: &str) -> bool {
    matches!(
        tag,
        "address"
            | "article"
            | "aside"
            | "blockquote"
            | "center"
            | "details"
            | "dir"
            | "div"
            | "dl"
            | "fieldset"
            | "figcaption"
            | "figure"
            | "footer"
            | "header"
            | "hgroup"
            | "menu"
            | "nav"
            | "ol"
            | "p"
            | "section"
            | "summary"
            | "ul"
            | "pre"
            | "listing"
            | "form"
            | "xmp"
            | "plaintext"
            | "hr"
    )
}

pub(super) fn is_special(tag: &str) -> bool {
    is_block(tag)
        || is_heading(tag)
        || is_section(tag)
        || matches!(
            tag,
            "li" | "dd"
                | "dt"
                | "table"
                | "tr"
                | "td"
                | "th"
                | "caption"
                | "body"
                | "html"
                | "button"
                | "object"
                | "applet"
                | "marquee"
                | "select"
                | "colgroup"
        )
}

pub(super) fn is_void(tag: &str) -> bool {
    matches!(
        tag,
        "area"
            | "br"
            | "embed"
            | "img"
            | "image"
            | "keygen"
            | "wbr"
            | "input"
            | "hr"
            | "col"
            | "param"
            | "source"
            | "track"
            | "bgsound"
            | "frame"
    )
}
