//! A project's long description, ready for the project page: Markdown
//! (Modrinth) turned into HTML, then any HTML (Modrinth's or CurseForge's)
//! cleaned down to a short list of harmless tags. Done here once per page, so
//! the interface only puts the result on the screen.

use ammonia::{Builder, UrlRelative};
use lol_html::html_content::ContentType;
use lol_html::{element, rewrite_str, RewriteStrSettings};
use pulldown_cmark::{html, Event, Options, Parser, Tag, TagEnd};
use regex::Regex;
use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;
use url::Url;

/// The description as HTML that is safe to put on the page. `source` is
/// modrinth or curseforge: relative links and pictures point at its site.
pub fn body_html(body: &str, is_html: bool, source: &str, lang: &str) -> String {
    let base = if source == "curseforge" { "https://www.curseforge.com/" } else { "https://modrinth.com/" };
    let video = if lang == "en" { "Open the YouTube video" } else { "YouTube videosunu aç" };
    let raw = if is_html { body.to_string() } else { markdown_to_html(body) };
    sanitize(&raw, base, video)
}

// ---- Markdown ----

/// Markdown with tables, strikethrough and task lists, as Modrinth writes it.
/// Bare http(s) addresses in text become links; ticked and empty task boxes
/// become ☑ and ☐.
pub fn markdown_to_html(src: &str) -> String {
    let opts = Options::ENABLE_TABLES | Options::ENABLE_STRIKETHROUGH | Options::ENABLE_TASKLISTS;
    let mut events = Vec::new();
    // links, pictures and code keep their text as it is
    let mut plain_depth = 0u32;
    let mut text = String::new();
    let flush = |text: &mut String, events: &mut Vec<Event>, plain: bool| {
        if text.is_empty() {
            return;
        }
        if plain {
            events.push(Event::Text(std::mem::take(text).into()));
        } else {
            events.push(Event::Html(linkify(text).into()));
            text.clear();
        }
    };
    for ev in Parser::new_ext(src, opts) {
        match ev {
            // pieces of one run of text arrive apart; join them so an address is seen whole
            Event::Text(t) => text.push_str(&t),
            other => {
                flush(&mut text, &mut events, plain_depth > 0);
                match &other {
                    Event::Start(Tag::Link { .. } | Tag::Image { .. } | Tag::CodeBlock(_)) => plain_depth += 1,
                    Event::End(TagEnd::Link | TagEnd::Image | TagEnd::CodeBlock) => plain_depth = plain_depth.saturating_sub(1),
                    _ => {}
                }
                match other {
                    Event::TaskListMarker(done) => events.push(Event::Text(if done { "☑ " } else { "☐ " }.into())),
                    other => events.push(other),
                }
            }
        }
    }
    flush(&mut text, &mut events, plain_depth > 0);
    let mut out = String::with_capacity(src.len() * 3 / 2);
    html::push_html(&mut out, events.into_iter());
    out
}

static BARE_URL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"(^|[\s(])(https?://[^\s<]*[^\s<.,:;"')\]!?])"#).unwrap());

/// Text escaped for HTML, with bare http(s) addresses made into links.
fn linkify(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 16);
    let mut last = 0;
    for c in BARE_URL.captures_iter(text) {
        let url = c.get(2).expect("group 2 always takes part");
        out.push_str(&esc(&text[last..url.start()]));
        let u = esc(url.as_str());
        out.push_str(&format!(r#"<a href="{u}">{u}</a>"#));
        last = url.end();
    }
    out.push_str(&esc(&text[last..]));
    out
}

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            c => out.push(c),
        }
    }
    out
}

/// An attribute value as written in HTML, read back to its text.
fn unesc(s: &str) -> String {
    if !s.contains('&') {
        return s.to_string();
    }
    s.replace("&quot;", "\"").replace("&#39;", "'").replace("&lt;", "<").replace("&gt;", ">").replace("&nbsp;", "\u{a0}").replace("&amp;", "&")
}

// ---- cleaning ----

/// Dropped with everything inside them.
const DROP: &[&str] = &[
    "script", "style", "object", "embed", "form", "input", "button", "textarea", "select", "option", "noscript", "template",
    "svg", "math", "link", "meta", "base", "frame", "frameset", "audio", "video", "canvas", "head", "title", "iframe",
];

/// Tags kept, with the attributes each may keep. Others give way to what they hold.
const KEEP: &[(&str, &[&str])] = &[
    ("a", &["href", "title"]),
    ("img", &["src", "alt", "title", "width", "height"]),
    ("p", &["align"]), ("div", &["align"]), ("center", &[]), ("span", &[]), ("br", &[]), ("hr", &[]),
    ("h1", &["align"]), ("h2", &["align"]), ("h3", &["align"]), ("h4", &["align"]), ("h5", &["align"]), ("h6", &["align"]),
    ("strong", &[]), ("b", &[]), ("em", &[]), ("i", &[]), ("u", &[]), ("s", &[]), ("del", &[]), ("strike", &[]),
    ("sub", &[]), ("sup", &[]), ("small", &[]), ("mark", &[]), ("kbd", &[]),
    ("code", &[]), ("pre", &[]), ("blockquote", &[]), ("ul", &[]), ("ol", &["start"]), ("li", &[]),
    ("table", &[]), ("thead", &[]), ("tbody", &[]), ("tfoot", &[]), ("tr", &[]),
    ("th", &["align", "colspan", "rowspan"]), ("td", &["align", "colspan", "rowspan"]),
    ("details", &["open"]), ("summary", &[]), ("figure", &[]), ("figcaption", &[]),
];

static YOUTUBE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"youtube(?:-nocookie)?\.com/embed/([\w-]{6,})").unwrap());
static TEXT_ALIGN: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)text-align\s*:\s*(left|right|center)").unwrap());

/// Keeps only harmless tags and attributes: no scripts, styles, frames, forms
/// or event handlers, and only http(s) links and pictures, made absolute
/// against `base`. A YouTube video becomes a link to it; text aligned by
/// style keeps its alignment as `align`; pictures ask for their largest copy.
pub fn sanitize(html: &str, base: &str, video_label: &str) -> String {
    // before cleaning: what the cleaner would throw away but is worth keeping
    let label = esc(video_label);
    let before = rewrite_str(
        html,
        RewriteStrSettings::new()
            .append_element_content_handler(element!("iframe", |el| {
                    let src = el.get_attribute("src").unwrap_or_default();
                    match YOUTUBE.captures(&src) {
                        Some(c) => el.replace(
                            &format!(r#"<p><a href="https://www.youtube.com/watch?v={}">{label}</a></p>"#, &c[1]),
                            ContentType::Html,
                        ),
                        None => el.remove(),
                    }
                    Ok(())
                }))
            .append_element_content_handler(element!("p[style], div[style], h1[style], h2[style], h3[style], h4[style], h5[style], h6[style], th[style], td[style]", |el| {
                    let style = el.get_attribute("style").unwrap_or_default();
                    if let Some(c) = TEXT_ALIGN.captures(&style) {
                        el.set_attribute("align", &c[1].to_ascii_lowercase())?;
                    }
                    Ok(())
                })),
    )
    .unwrap_or_else(|_| html.to_string());

    let tags: HashSet<&str> = KEEP.iter().map(|(t, _)| *t).collect();
    let attrs: HashMap<&str, HashSet<&str>> = KEEP.iter().map(|(t, a)| (*t, a.iter().copied().collect())).collect();
    let base_url = Url::parse(base).expect("site address");
    let clean = Builder::default()
        .tags(tags)
        .tag_attributes(attrs)
        .generic_attributes(HashSet::new())
        .clean_content_tags(DROP.iter().copied().collect())
        .url_schemes(HashSet::from(["http", "https"]))
        .url_relative(UrlRelative::RewriteWithBase(base_url))
        .link_rel(None)
        .clean(&before)
        .to_string();

    // after cleaning: pictures without an address go, the rest ask for their largest copy
    rewrite_str(
        &clean,
        RewriteStrSettings::new().append_element_content_handler(element!("img", |el| {
                let Some(src) = el.get_attribute("src").map(|s| unesc(&s)) else {
                    el.remove();
                    return Ok(());
                };
                let hd = hd_url(&src);
                if hd != src {
                    el.set_attribute("src", &esc(&hd))?;
                    // the given address, if the larger copy fails (see hd.ts)
                    el.set_attribute("data-fallback", &esc(&src))?;
                }
                el.set_attribute("loading", "lazy")?;
                Ok(())
            })),
    )
    .unwrap_or(clean)
}

// ---- pictures at their best ----

static FORGECDN_THUMB: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"^/attachments/thumbnails/(\d+)/(\d+)/\d+/\d+/").unwrap());
static IMGUR_SIZE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^/([A-Za-z0-9]{7}|[A-Za-z0-9]{5})[sbtmlh]\.(png|jpe?g|gif|webp)$").unwrap());
static YTIMG_SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"/(default|mqdefault|sddefault)\.jpg$").unwrap());
static GOOGLE_SIZE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"=([swh]\d+(-[swh]\d+)*)(-[a-z]+)*$").unwrap());

/// The largest copy of a picture its host serves: image hosts often hand out a
/// thumbnail or a resized copy when the original is a few characters away.
/// Addresses of hosts not known here, and anything not http(s), stay as they are.
pub fn hd_url(url: &str) -> String {
    let Ok(mut u) = Url::parse(url) else { return url.to_string() };
    if u.scheme() != "http" && u.scheme() != "https" {
        return url.to_string();
    }
    let host = u.host_str().unwrap_or_default().to_string();
    let path = u.path().to_string();
    let swap = |re: &Regex, with: &str| re.replace(&path, with).into_owned();
    if host == "media.forgecdn.net" {
        // CurseForge: /attachments/thumbnails/<a>/<b>/<w>/<h>/<file> is a resized /attachments/<a>/<b>/<file>
        u.set_path(&swap(&FORGECDN_THUMB, "/attachments/$1/$2/"));
    } else if host == "i.imgur.com" {
        // Imgur ids are 5 or 7 characters; one more letter asks for a smaller size
        u.set_path(&swap(&IMGUR_SIZE, "/$1.$2"));
    } else if host == "media.discordapp.net" {
        // Discord's media proxy shrinks to width and height
        let kept: Vec<(String, String)> =
            u.query_pairs().filter(|(k, _)| k != "width" && k != "height").map(|(k, v)| (k.into_owned(), v.into_owned())).collect();
        if kept.is_empty() {
            u.set_query(None);
        } else {
            u.query_pairs_mut().clear().extend_pairs(kept);
        }
    } else if host == "i.ytimg.com" {
        // YouTube thumbnails come in sizes; hqdefault is there for every video
        u.set_path(&swap(&YTIMG_SIZE, "/hqdefault.jpg"));
    } else if host.ends_with("googleusercontent.com") {
        // Google image sizes ride on the end: =w400-h300, =s200
        u.set_path(&swap(&GOOGLE_SIZE, "=s0"));
    }
    u.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn md(s: &str) -> String {
        body_html(s, false, "modrinth", "tr")
    }

    #[test]
    fn markdown_basics() {
        let h = md("# Title\n\nSome **bold** and *it* and ~~gone~~.\n\n- [x] done\n- [ ] todo\n\n| a | b |\n|:-:|--:|\n| 1 | 2 |");
        assert!(h.contains("<h1>Title</h1>"));
        assert!(h.contains("<strong>bold</strong>") && h.contains("<em>it</em>") && h.contains("<del>gone</del>"));
        assert!(h.contains("☑ done") && h.contains("☐ todo"));
        assert!(h.contains(r#"<th align="center">a</th>"#) && h.contains(r#"<td align="right">2</td>"#), "{h}");
    }

    #[test]
    fn bare_addresses_become_links_but_not_inside_links_or_code() {
        let h = md("See https://example.com/a_b_c, then [x](https://e.com) and `https://code.com`.");
        assert!(h.contains(r#"<a href="https://example.com/a_b_c">https://example.com/a_b_c</a>,"#), "{h}");
        assert!(h.contains(r#"<a href="https://e.com">x</a>"#));
        assert!(h.contains("<code>https://code.com</code>"));
    }

    #[test]
    fn reference_links_and_badges() {
        let h = md("[![badge][img]][site]\n\n[img]: https://img.shields.io/x.svg\n[site]: https://modrinth.com/mod/x");
        assert!(h.contains(r#"<a href="https://modrinth.com/mod/x"><img src="https://img.shields.io/x.svg""#), "{h}");
    }

    #[test]
    fn dangerous_html_goes() {
        let h = body_html(
            r#"<p onclick="x()">hi<script>alert(1)</script></p><a href="javascript:alert(1)">j</a><img src="data:x"><style>p{}</style><form><input></form><!-- c -->"#,
            true,
            "curseforge",
            "tr",
        );
        assert_eq!(h, "<p>hi</p><a>j</a>");
    }

    #[test]
    fn relative_links_point_at_the_site() {
        let h = body_html(r#"<a href="/mod/x">x</a><img src="/img.png">"#, true, "curseforge", "tr");
        assert!(h.contains(r#"href="https://www.curseforge.com/mod/x""#), "{h}");
        assert!(h.contains(r#"src="https://www.curseforge.com/img.png""#), "{h}");
    }

    #[test]
    fn youtube_becomes_a_link_other_frames_go() {
        let h = body_html(
            r#"<iframe src="https://www.youtube.com/embed/dQw4w9WgXcQ?x=1"></iframe><iframe src="https://evil.com"></iframe>"#,
            true,
            "curseforge",
            "en",
        );
        assert_eq!(h, r#"<p><a href="https://www.youtube.com/watch?v=dQw4w9WgXcQ">Open the YouTube video</a></p>"#);
    }

    #[test]
    fn centred_text_keeps_its_alignment() {
        let h = body_html(r#"<p style="text-align: center; color: red">c</p><span style="text-align:center">s</span>"#, true, "curseforge", "tr");
        assert_eq!(h, r#"<p align="center">c</p><span>s</span>"#);
    }

    #[test]
    fn pictures_ask_for_their_largest_copy_and_keep_the_given_one() {
        let h = body_html(r#"<img src="https://media.forgecdn.net/attachments/thumbnails/1/22/310/172/a.png?x=1&amp;y=2">"#, true, "curseforge", "tr");
        assert!(h.contains(r#"src="https://media.forgecdn.net/attachments/1/22/a.png?x=1&amp;y=2""#), "{h}");
        assert!(h.contains(r#"data-fallback="https://media.forgecdn.net/attachments/thumbnails/1/22/310/172/a.png?x=1&amp;y=2""#), "{h}");
        assert!(h.contains(r#"loading="lazy""#));
    }

    #[test]
    fn hd_urls() {
        assert_eq!(hd_url("https://i.imgur.com/AbCdEfGm.png"), "https://i.imgur.com/AbCdEfG.png");
        assert_eq!(hd_url("https://i.imgur.com/AbCdEfG.png"), "https://i.imgur.com/AbCdEfG.png");
        assert_eq!(hd_url("https://media.discordapp.net/a/b.png?width=10&height=20"), "https://media.discordapp.net/a/b.png");
        assert_eq!(hd_url("https://media.discordapp.net/a/b.png?ex=1&width=10"), "https://media.discordapp.net/a/b.png?ex=1");
        assert_eq!(hd_url("https://i.ytimg.com/vi/x/mqdefault.jpg"), "https://i.ytimg.com/vi/x/hqdefault.jpg");
        assert_eq!(hd_url("https://lh3.googleusercontent.com/abc=w400-h300-rw"), "https://lh3.googleusercontent.com/abc=s0");
        assert_eq!(hd_url("not a url"), "not a url");
        assert_eq!(hd_url("https://example.com/x.png"), "https://example.com/x.png");
    }
}
