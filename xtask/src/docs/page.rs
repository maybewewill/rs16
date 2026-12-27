//! The frame around every page: head, header, side column and footer.

use std::fmt::Write as _;

pub const GITHUB: &str = "https://github.com/maybewewill/rs16";

/// One page of the site, without its frame.
#[derive(Debug, Default, Clone)]
pub struct Page {
    /// Below `docs/`: `api/zones.html`.
    pub path: String,
    pub title: String,
    /// For search engines and previews, without marks.
    pub about: String,
    pub side: String,
    pub main: String,
    /// The heads on this page, see [`toc`].
    pub toc: String,
}

pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Long words, already escaped, may go on in the next line: after a sign, or where a capital
/// letter begins a new word.
pub fn breakable(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (at, word) in text.split(' ').enumerate() {
        if at > 0 {
            out.push(' ');
        }
        if word.len() <= 20 {
            out.push_str(word);
            continue;
        }
        let mut last = ' ';
        for c in word.chars() {
            if last.is_ascii_lowercase() && c.is_ascii_uppercase() || "_./()=?".contains(last) {
                out.push_str("<wbr>");
            }
            out.push(c);
            last = c;
        }
    }
    out
}

/// The same for all code in the text, but not for blocks of code.
fn breakable_code(main: &str) -> String {
    let mut out = String::with_capacity(main.len() + main.len() / 50);
    for (at, part) in main.split("<pre").enumerate() {
        let text = if at == 0 {
            part
        } else {
            let end = part.find("</pre>").unwrap_or(part.len());
            out.push_str("<pre");
            out.push_str(&part[..end]);
            &part[end..]
        };
        for (at, part) in text.split("<code>").enumerate() {
            match part.split_once("</code>") {
                Some((code, rest)) if at > 0 => {
                    let _ = write!(out, "<code>{}</code>{rest}", breakable(code));
                }
                _ => out.push_str(part),
            }
        }
    }
    out
}

/// The way from a page below `docs/` up to `docs/`.
pub fn up(path: &str) -> String {
    "../".repeat(path.matches('/').count())
}

/// `<head>` up to the end of the header. `site` leads to the first page of the website and
/// `current` is the entry of the header that is on now.
pub fn begin(title: &str, about: &str, site: &str, current: &str) -> String {
    let mut out = format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} - ReStrike</title>
<meta name="description" content="{about}">
<link rel="icon" href="{site}icons/favicon-32.png" type="image/png">
<link rel="stylesheet" href="{site}site.css">
<script>try{{if(localStorage.getItem("rs16-theme")==="light")document.documentElement.dataset.theme="light"}}catch(e){{}}</script>
<script src="{site}docs/docs.js" defer></script>
</head>
<body class="docs">
<a class="skip" href="{skip}">Skip to the text</a>
<header class="top"><a class="brand" href="{site}"><img src="{site}icons/icon-192.png" alt="" width="28" height="28">ReStrike</a>
<nav aria-label="Pages">"#,
        title = escape(title),
        about = escape(about),
        skip = "#main",
    );
    let pages = [
        ("Docs", "docs/"),
        ("Functions", "docs/api/"),
        ("Events", "docs/events.html"),
        ("AI prompt", "docs/ai.html"),
        ("Plugins", "mods/"),
        ("Playground", "playground/"),
        ("Play", "play/"),
    ];
    for (name, to) in pages {
        let on = if name == current {
            r#" aria-current="page""#
        } else {
            ""
        };
        let _ = write!(out, r#"<a href="{site}{to}"{on}>{name}</a>"#);
    }
    let _ = write!(
        out,
        r#"<a href="{GITHUB}">GitHub</a></nav>
<button type="button" class="btn" data-find>Search <kbd>/</kbd></button>
<button type="button" class="btn" data-theme-switch>Light</button>
</header>
"#
    );
    out
}

pub fn end(site: &str) -> String {
    format!(
        r##"<footer class="foot"><nav aria-label="More"><a href="{site}">Start</a><a href="{site}docs/">Docs</a><a href="{site}docs/guide/deployment.html">Run a server</a><a href="{site}docs/ai-prompt.txt">AI prompt as text</a><a href="{GITHUB}">Source code</a></nav>
<p>Free software under the GNU General Public License 3 or later. Not made by or connected with Valve. Counter-Strike and Half-Life are trademarks of Valve Corporation.</p></footer>
<dialog class="find" aria-label="Search the docs"><input type="search" placeholder="Function, event, console variable or AMX Mod X name" aria-label="Search" autocomplete="off" spellcheck="false"><ul></ul></dialog>
</body>
</html>
"##
    )
}

impl Page {
    pub fn html(&self) -> String {
        let site = format!("{}../", up(&self.path));
        let current = match self.path.as_str() {
            "index.html" => "Docs",
            "events.html" => "Events",
            "ai.html" => "AI prompt",
            path if path.starts_with("api/") => "Functions",
            path if path.starts_with("guide/") => "Docs",
            _ => "",
        };
        let mut out = begin(&self.title, &self.about, &site, current);
        let toc = if self.toc.is_empty() {
            String::new()
        } else {
            format!(
                "<nav class=\"toc\" aria-label=\"On this page\">{}</nav>",
                self.toc
            )
        };
        let _ = write!(
            out,
            "<div class=\"cols\"><nav class=\"side\" aria-label=\"Topics\">{}</nav>\n<main id=\"main\">\n{}</main>\n{toc}</div>\n",
            self.side,
            breakable_code(&self.main),
        );
        out.push_str(&end(&site));
        out
    }
}

/// The list of heads: `(id, text, is a head of its own)`.
pub fn toc(heads: &[(String, String, bool)]) -> String {
    let mut out = String::from("<h2>On this page</h2>");
    for (id, text, big) in heads {
        let text = escape(text);
        let _ = if *big {
            write!(out, "<a href=\"#{id}\"><b>{text}</b></a>")
        } else {
            write!(out, "<a href=\"#{id}\">{text}</a>")
        };
    }
    out
}

/// A page that only leads to another one: an address that was once on the web.
pub fn moved(to: &str, title: &str) -> String {
    let title = escape(title);
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title} - ReStrike</title>
<meta name="robots" content="noindex">
<meta http-equiv="refresh" content="0; url={to}">
<link rel="canonical" href="{to}">
</head>
<body><p>This page is now here: <a href="{to}">{title}</a>.</p></body>
</html>
"#
    )
}

/// The classes that `site.css` has for the parts of code, in place of the ones that the
/// highlighter writes.
pub fn code(lang: &str, text: &str) -> String {
    let mut html = crate::syntax_hl::highlight_str(lang, text);
    for (from, to) in [
        ("tok-kw", "k"),
        ("tok-str", "s"),
        ("tok-cmt", "c"),
        ("tok-num", "n"),
        ("tok-ty", "d"),
        ("tok-fn", "d"),
        ("tok-mac", "d"),
    ] {
        html = html.replace(&format!("class=\"{from}\""), &format!("class=\"{to}\""));
    }
    without_plain_spans(&html)
}

/// Signs and names have no color: their `<span>` is only weight.
fn without_plain_spans(html: &str) -> String {
    let mut out = String::with_capacity(html.len());
    let mut rest = html;
    loop {
        let next = ["<span class=\"tok-op\">", "<span class=\"tok-var\">"]
            .into_iter()
            .filter_map(|open| rest.find(open).map(|at| (at, open.len())))
            .min();
        let Some((at, open)) = next else {
            out.push_str(rest);
            return out;
        };
        out.push_str(&rest[..at]);
        let inside = &rest[at + open..];
        let end = inside.find("</span>").unwrap_or(inside.len());
        out.push_str(&inside[..end]);
        rest = inside.get(end + "</span>".len()..).unwrap_or("");
    }
}

/// A block of code.
pub fn code_block(lang: &str, text: &str) -> String {
    let lang = if lang.is_empty() { "text" } else { lang };
    let html = match lang {
        "text" => escape(text),
        lang => code(lang, text),
    };
    format!("<pre class=\"code\" data-lang=\"{lang}\">{html}</pre>\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_has_the_classes_of_the_style_sheet() {
        let html = code("python", "x = \"a<b\"  # 1");
        assert!(html.contains("<span class=\"s\">"), "{html}");
        assert!(html.contains("<span class=\"c\">"), "{html}");
        assert!(html.contains("a&lt;b"), "{html}");
        assert!(!html.contains("tok-"), "{html}");
        assert_eq!(
            html.matches("<span").count(),
            html.matches("</span>").count()
        );
    }

    #[test]
    fn a_page_finds_the_first_page_of_the_site() {
        let page = |path: &str| Page {
            path: path.into(),
            ..Page::default()
        };
        assert!(page("index.html").html().contains("href=\"../site.css\""));
        assert!(
            page("api/x.html")
                .html()
                .contains("href=\"../../site.css\"")
        );
    }

    #[test]
    fn long_words_of_code_may_be_broken() {
        assert_eq!(breakable("mp_c4timer"), "mp_c4timer");
        assert_eq!(
            breakable("a cl_very_long_name_inside"),
            "a cl_<wbr>very_<wbr>long_<wbr>name_<wbr>inside"
        );
        assert_eq!(
            breakable("TrieSnapshotKeyBufferSize"),
            "Trie<wbr>Snapshot<wbr>Key<wbr>Buffer<wbr>Size"
        );
        let block = "<pre class=\"code\"><code>cl_very_long_name_inside</code></pre>";
        let main = format!("{block}<p>cl_very_long_name_inside <code>player.health</code></p>");
        assert_eq!(breakable_code(&main), main);
    }
}
