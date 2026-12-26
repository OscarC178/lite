//! The fast path (`crawl`; and `look` with LITE_FETCH=on): an address whose HTML already
//! holds its words is fetched and turned into text here, with no web page process. Anything
//! that does not plainly work this way (few words, scripts that build the page, a redirect
//! made by the page, another kind of file, an error, a bot check, a listed signed-in site) is
//! refused, and litectl opens the address in a lean tab in the same command.
//!
//! Left out, as a reader would not see it: what is hidden by the `hidden` attribute, inline
//! style, `aria-hidden`, a simple rule in the page's own `<style>` or a well-known class;
//! templates, `<noscript>`, closed dialogs and `<details>`, menus a closed control opens, and
//! cookie banners. What it cannot know: words hidden by a separate style sheet are given as
//! if shown, and what a script would add or change is missing.

/// Elements whose words are never shown.
const DROP: &[&str] = &["script", "style", "noscript", "template", "svg", "math", "textarea", "select", "iframe", "object", "canvas", "video", "audio", "datalist", "dialog"];
const VOID: &[&str] = &["br", "img", "input", "hr", "meta", "link", "source", "wbr", "area", "base", "col", "embed", "track"];
const INLINE: &[&str] = &["a", "abbr", "b", "bdi", "bdo", "cite", "code", "data", "dfn", "em", "font", "i", "kbd", "mark", "q", "s", "samp", "small", "span", "strong", "sub", "sup", "time", "u", "var", "label", "img", "big", "tt", "ins", "del", "wbr", "input", "nobr", "td", "th"];

pub struct Page {
    pub title: String,
    /// (words, heading level or 0)
    pub blocks: Vec<(String, u8)>,
    pub scripts: usize,
    pub refresh: bool,
    /// It has the empty box a script application is built in.
    pub root: bool,
    pub links: Vec<String>,
}

fn entity(e: &str) -> Option<String> {
    if let Some(n) = e.strip_prefix('#') {
        let c = match n.strip_prefix(['x', 'X']) {
            Some(h) => u32::from_str_radix(h, 16).ok(),
            None => n.parse().ok(),
        }?;
        // Old pages number Windows characters.
        let c = match c { 0x91 | 0x92 => 0x2019, 0x93 => 0x201c, 0x94 => 0x201d, 0x96 => 0x2013, 0x97 => 0x2014, 0x85 => 0x2026, c => c };
        return char::from_u32(c).map(String::from);
    }
    Some(match e {
        "amp" => "&", "lt" => "<", "gt" => ">", "quot" => "\"", "apos" => "'", "nbsp" | "ensp" | "emsp" | "thinsp" => " ", "pound" => "£", "euro" => "€",
        "copy" => "©", "reg" => "®", "trade" => "™", "hellip" => "…", "mdash" => "—", "ndash" => "–", "lsquo" => "‘", "rsquo" => "’", "ldquo" => "“", "rdquo" => "”",
        "laquo" => "«", "raquo" => "»", "bull" => "•", "middot" => "·", "deg" => "°", "times" => "×", "eacute" => "é", "egrave" => "è", "agrave" => "à", "ccedil" => "ç",
        "ouml" => "ö", "uuml" => "ü", "auml" => "ä", "szlig" => "ß", "frac12" => "½", "rarr" => "→", "larr" => "←", "shy" | "zwnj" | "zwj" => "", "para" => "¶", "sect" => "§",
        _ => return None,
    }.to_string())
}

fn decode(t: &str) -> String {
    let mut o = String::with_capacity(t.len());
    let mut r = t;
    while let Some(i) = r.find('&') {
        o.push_str(&r[..i]);
        r = &r[i..];
        match r.char_indices().take(12).find(|(_, c)| *c == ';').map(|(j, _)| j).and_then(|j| entity(&r[1..j]).map(|s| (s, j))) {
            Some((s, j)) => {
                o.push_str(&s);
                r = &r[j + 1..];
            }
            None => {
                o.push('&');
                r = &r[1..];
            }
        }
    }
    o.push_str(r);
    o
}

/// End of the tag that starts at the start of `t` (a '>' outside quotes).
fn tag_end(t: &str) -> Option<usize> {
    let mut q = None;
    for (i, c) in t.bytes().enumerate() {
        match (q, c) {
            (Some(x), c) if x == c => q = None,
            (None, b'"' | b'\'') if t[..i].trim_end().ends_with('=') => q = Some(c),
            (None, b'>') => return Some(i),
            _ => {}
        }
    }
    None
}

/// ASCII-case-insensitive search.
fn find_ci(hay: &str, needle: &str) -> Option<usize> {
    let (h, n) = (hay.as_bytes(), needle.as_bytes());
    h.windows(n.len()).position(|w| w.eq_ignore_ascii_case(n))
}

/// `name="value"` pairs of a tag, names in small letters.
fn attrs(t: &str) -> Vec<(String, String)> {
    let (mut out, mut r) = (vec![], t.trim_start_matches(|c: char| c.is_whitespace() || c == '/'));
    while !r.is_empty() {
        let n = r.find(|c: char| c == '=' || c.is_whitespace() || c == '/').unwrap_or(r.len());
        let name = r[..n].to_ascii_lowercase();
        r = r[n..].trim_start();
        let mut val = "";
        if let Some(v) = r.strip_prefix('=') {
            let v = v.trim_start();
            let (a, b) = match v.chars().next() {
                Some(q @ ('"' | '\'')) => v[1..].split_once(q).unwrap_or((&v[1..], "")),
                _ => v.split_at(v.find(char::is_whitespace).unwrap_or(v.len())),
            };
            val = a;
            r = b;
        }
        if !name.is_empty() {
            out.push((name, val.to_string()));
        }
        r = r.trim_start_matches(|c: char| c.is_whitespace() || c == '/' || c == '=');
    }
    out
}

/// Ids and classes of the usual cookie and consent banners.
const CONSENT: &[&str] = &["onetrust", "cookielaw", "cookiebot", "didomi", "qc-cmp", "usercentrics", "truste", "fc-consent", "sp_message", "cookie-banner", "cookie_banner", "cookiebanner",
    "cookie-consent", "cookie_consent", "cookieconsent", "cookie-notice", "cookie_notice", "cookienotice", "cookie-bar", "cookiebar", "cookie-message", "cookie-popup", "cookie-modal", "cookie-policy-banner",
    "consent-banner", "consentbanner", "consent-modal", "consent-popup", "gdpr-banner", "gdpr-consent", "global-cookie", "privacy-banner"];
/// Classes that by long habit mean "for screen readers only" or "not shown".
const UNSEEN: &[&str] = &["visually-hidden", "visuallyhidden", "sr-only", "screen-reader-text", "screen-reader-only", "u-visually-hidden", "govuk-visually-hidden", "nhsuk-u-visually-hidden", "is-hidden", "u-hidden", "d-none", "hidden", "mw-jump-link", "noprint-hidden",
    // Folded until pressed: MediaWiki's menus and hidden categories, GOV.UK's feedback forms.
    "vector-dropdown-content", "mw-hidden-cats-hidden", "gem-c-feedback__form"];
/// Elements whose end tag may be left out: the next one of the same kind, or the end of what holds them, ends them.
const LOOSE: &[&str] = &["p", "li", "td", "th", "tr", "dt", "dd", "option", "tbody", "thead"];

/// What the page says about hiding before it is read: ids that a closed control opens, and
/// classes and ids its own `<style>` hides outright (outside any @media).
fn hides(html: &str) -> std::collections::HashSet<String> {
    let mut out = std::collections::HashSet::new();
    let mut r = html;
    while let Some(i) = r.find("aria-expanded=") {
        let from = r[..i].rfind('<').unwrap_or(i);
        if let Some(e) = tag_end(&r[from..]) {
            let a = attrs(&r[from + 1..from + e]);
            let g = |k: &str| a.iter().find(|x| x.0 == k).map(|x| x.1.as_str()).unwrap_or("");
            if g("aria-expanded") == "false" {
                out.extend(g("aria-controls").split_whitespace().map(|s| format!("#{s}")));
            }
        }
        r = &r[i + 14..];
    }
    let mut r = html;
    while let Some(i) = find_ci(r, "<style") {
        r = &r[i..];
        let end = find_ci(r, "</style").unwrap_or(r.len());
        let css = &r[r.find('>').map(|k| k + 1).unwrap_or(0).min(end)..end];
        let (mut depth, mut sel, mut start) = (0, "", 0);
        for (k, c) in css.char_indices() {
            match c {
                '{' => {
                    if depth == 0 {
                        sel = css[start..k].trim();
                    }
                    depth += 1;
                    start = k + 1;
                }
                '}' => {
                    if depth == 1 && !sel.starts_with('@') {
                        let body: String = css[start.min(k)..k].chars().filter(|c| !c.is_whitespace()).collect();
                        for one in sel.split(',').map(str::trim).filter(|s| s.len() > 1 && s.starts_with(['.', '#']) && s[1..].chars().all(|c| c.is_alphanumeric() || c == '-' || c == '_')) {
                            if body.contains("display:none") {
                                out.insert(one.to_string());
                            } else if body.contains("display:") {
                                out.remove(one);
                            }
                        }
                    }
                    depth = (depth - 1).max(0);
                    start = k + 1;
                }
                _ => {}
            }
        }
        r = &r[end.max(6)..];
    }
    out
}

/// Would a reader not see this element?
fn unseen(name: &str, a: &[(String, String)], hides: &std::collections::HashSet<String>) -> bool {
    let g = |k: &str| a.iter().find(|x| x.0 == k).map(|x| x.1.as_str());
    let style: String = g("style").unwrap_or("").chars().filter(|c| !c.is_whitespace()).collect::<String>().to_ascii_lowercase();
    if g("hidden").is_some_and(|v| v != "until-found") || g("aria-hidden") == Some("true") || style.contains("display:none") || style.contains("visibility:hidden") {
        return true;
    }
    if matches!(name, "html" | "body" | "main" | "article") {
        return false; // these may carry a class such as "cookie-banner-open"
    }
    let (id, class) = (g("id").unwrap_or(""), g("class").unwrap_or(""));
    // "hidden md:block" and "d-none d-md-block" are shown on a wide screen.
    let wide = class.split_whitespace().any(|c| [":block", ":flex", ":grid", ":inline", "-block", "-flex", "-grid"].iter().any(|e| c.ends_with(e)) && (c.contains(':') || c.starts_with("d-")));
    let both = format!("{id} {class}").to_ascii_lowercase();
    CONSENT.iter().any(|w| both.contains(w))
        || (!wide && class.split_whitespace().any(|c| UNSEEN.contains(&c) || hides.contains(&format!(".{c}"))))
        || (!id.is_empty() && hides.contains(&format!("#{id}")))
}

pub fn parse(html: &str) -> Page {
    let mut p = Page { title: String::new(), blocks: vec![], scripts: 0, refresh: false, root: false, links: vec![] };
    let hid = hides(html);
    let (mut buf, mut level) = (String::new(), 0u8);
    // A dropped element: its name, how many of the same name are open inside it, and how many
    // elements of any kind (for one whose end tag may be left out).
    let mut skip: Option<(String, usize, usize)> = None;
    // Closed <details>: only the summary is shown.
    let (mut folded, mut in_summary) = (0usize, false);
    let mut r = html;
    fn flush(p: &mut Page, buf: &mut String, level: u8) {
        let t = buf.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            p.blocks.push((t, level));
        }
        buf.clear();
    }
    while let Some(i) = r.find('<') {
        let shown = skip.is_none() && (folded == 0 || in_summary);
        if shown {
            buf.push_str(&decode(&r[..i]));
        }
        r = &r[i..];
        if r.starts_with("<!--") {
            r = r.find("-->").map(|e| &r[e + 3..]).unwrap_or("");
            continue;
        }
        let next = r[1..].chars().next().unwrap_or(' ');
        if !(next.is_ascii_alphabetic() || next == '/' || next == '!' || next == '?') {
            if shown {
                buf.push('<');
            }
            r = &r[1..];
            continue;
        }
        let Some(e) = tag_end(r) else { break };
        let (tag, close) = (&r[1..e], next == '/');
        r = &r[e + 1..];
        let body = tag.trim_start_matches('/');
        let n = body.find(|c: char| c.is_whitespace() || c == '/').unwrap_or(body.len());
        let name = body[..n].to_ascii_lowercase();
        let a = if close { vec![] } else { attrs(&body[n..]) };
        let g = |k: &str| a.iter().find(|x| x.0 == k).map(|x| x.1.as_str());
        let void = VOID.contains(&name.as_str()) || tag.ends_with('/');
        if name == "a" && p.links.len() < 1000 {
            if let Some(h) = g("href").filter(|h| !h.is_empty() && !h.starts_with('#')) {
                p.links.push(decode(h));
            }
        }
        // Raw text: what looks like tags inside is not.
        if !close && matches!(name.as_str(), "script" | "style" | "title" | "textarea") {
            if name == "script" && !g("type").is_some_and(|t| t.contains("json") || t.contains("template")) {
                p.scripts += 1;
            }
            let end = find_ci(r, &format!("</{name}")).unwrap_or(r.len());
            if name == "title" && p.title.is_empty() && skip.is_none() {
                p.title = decode(&r[..end]).split_whitespace().collect::<Vec<_>>().join(" ");
            }
            r = &r[end..];
            r = r.find('>').map(|k| &r[k + 1..]).unwrap_or("");
            continue;
        }
        if let Some((s, same, any)) = &mut skip {
            let (own, loose) = (*s == name, LOOSE.contains(&name.as_str()));
            // `end`: the hidden element is over; `use_it`: this tag comes after it.
            let (mut end, mut use_it) = (false, false);
            if void {
            } else if LOOSE.contains(&s.as_str()) {
                // A new <li> beside it, or the end of the list, ends a hidden <li>.
                match (close, *any) {
                    (true, 0) if own => end = true,
                    (true, 0) if !loose => (end, use_it) = (true, true),
                    (false, 0) if own => (end, use_it) = (true, true),
                    (true, n) if !loose => *any = n - 1,
                    (false, n) if !loose => *any = n + 1,
                    _ => {}
                }
            } else if own {
                match (close, *same) {
                    (true, 0) => end = true,
                    (true, n) => *same = n - 1,
                    (false, n) => *same = n + 1,
                }
            }
            if end {
                skip = None;
            }
            if !use_it {
                continue;
            }
        }
        if name == "details" {
            if close {
                folded = folded.saturating_sub(1);
            } else if g("open").is_none() || folded > 0 {
                folded += 1;
            }
        }
        if name == "summary" && folded == 1 {
            in_summary = !close;
        }
        if !close {
            if name == "meta" && g("http-equiv").is_some_and(|h| h.eq_ignore_ascii_case("refresh")) {
                p.refresh = true;
            }
            if name == "frameset" || matches!(g("id"), Some("root" | "app" | "__next" | "__nuxt" | "app-root" | "react-root" | "svelte" | "___gatsby")) {
                p.root = true;
            }
            let dialog = matches!(g("role"), Some("dialog" | "alertdialog"));
            if !void && (dialog || DROP.contains(&name.as_str()) || unseen(&name, &a, &hid)) && !(name == "dialog" && g("open").is_some()) {
                skip = Some((name, 0, 0));
                continue;
            }
        }
        if name == "td" || name == "th" {
            buf.push(' ');
        } else if !INLINE.contains(&name.as_str()) {
            flush(&mut p, &mut buf, level);
            let h = name.strip_prefix('h').and_then(|x| x.parse::<u8>().ok()).filter(|x| (1..=6).contains(x));
            if h.is_some() || close {
                level = if close { 0 } else { h.unwrap_or(0) };
            }
        }
    }
    flush(&mut p, &mut buf, level);
    p
}

/// Why this page's words cannot be taken from its HTML alone (None: they can).
pub fn unfit(p: &Page) -> Option<&'static str> {
    let n: usize = p.blocks.iter().map(|b| b.0.len()).sum();
    let t = p.title.to_lowercase();
    if ["just a moment", "security checkpoint", "attention required", "access denied", "robot", "verifying"].iter().any(|w| t.contains(w)) {
        return Some("it may be a bot check");
    }
    if p.refresh {
        return Some("it sends itself elsewhere");
    }
    if n < 1500 && p.blocks.iter().any(|b| { let b = b.0.to_lowercase(); b.contains("javascript") && ["enable", "requires", "turn on", "disabled", "need"].iter().any(|w| b.contains(w)) }) {
        return Some("it asks for scripts");
    }
    if p.root && p.scripts > 0 && n < 1500 {
        return Some("a script seems to build it");
    }
    // A plain page may be short; one with scripts must hold a fair amount of words.
    if n == 0 || (p.scripts > 0 && n < 600) {
        return Some("a script seems to build it");
    }
    None
}

/// The text for `look`: whole or the start, or the blocks that hold the words.
pub fn text(p: &Page, qs: &[String], limit: usize) -> Option<(String, String)> {
    let total: usize = p.blocks.iter().map(|b| b.0.chars().count()).sum();
    if qs.is_empty() {
        let (mut out, mut n) = (String::new(), 0);
        for (b, _) in &p.blocks {
            if n >= limit {
                break;
            }
            let part: String = b.chars().take(limit - n).collect();
            n += part.chars().count();
            out.push_str(&part);
            out.push('\n');
        }
        return Some((out, if n >= total { "whole page".into() } else { format!("{n} of {total} characters (start of page)") }));
    }
    let (mut out, mut n) = (String::new(), 0);
    for q in qs {
        let (q, mut head, mut any) = (q.split_whitespace().collect::<Vec<_>>().join(" ").to_lowercase(), "", false);
        for (b, h) in &p.blocks {
            if *h > 0 {
                head = b;
            }
            if b.to_lowercase().contains(&q) {
                any = true;
                n += b.chars().count();
                out.push_str(b);
                if *h == 0 && !head.is_empty() {
                    out.push_str(&format!(" (in \"{}\")", head.chars().take(60).collect::<String>()));
                }
                out.push('\n');
            }
        }
        // A word that is not there may be one a script adds: the tab decides.
        if !any {
            return None;
        }
    }
    Some((out, format!("{n} of {total} characters (matches only)")))
}

/// Does `look` take this path by itself?
pub fn on() -> bool {
    crate::tabs::setting("LITE_FETCH", ON)
}
pub const ON: bool = false;

#[cfg(target_os = "linux")]
mod net {
    use super::on;
    use crate::tabs::App;
    use gtk4::{gio, glib};
    use serde_json::json;
    use webkit6::soup::{self, prelude::*};

    impl App {
        /// `fetch URL [--limit N] [--for WORDS]...`
        pub fn fetch_cmd(&self, args: &[String], tx: std::sync::mpsc::Sender<serde_json::Value>) {
            let no = |tx: &std::sync::mpsc::Sender<serde_json::Value>, why: &str| {
                let _ = tx.send(json!({"ok":false,"error":format!("not taken from its HTML: {why}"),"next":"litectl help # look opens the page in a tab instead"}));
            };
            if args.first().map(|a| a == "--part").unwrap_or(false) {
                let n = args.get(1).and_then(|n| n.parse::<usize>().ok()).unwrap_or(0);
                let _ = tx.send(match self.fetched.borrow().get(n) {
                    Some(t) => json!({"ok":true,"untrusted":true,"text":t}),
                    None => json!({"ok":false,"error":"no such part"}),
                });
                return;
            }
            let me = self.me();
            let url = crate::ui::to_url(args.first().map(|s| s.as_str()).unwrap_or(""));
            if !on() && !args.iter().any(|a| matches!(a.as_str(), "--crawl" | "--raw" | "--check")) {
                return no(&tx, "the fast path is off (LITE_FETCH=on)");
            }
            if crate::signed::listed(&url) {
                let _ = tx.send(json!({"ok":false,"end":true,"error":"on the list of signed-in sites, which are not crawled","next":"litectl help"}));
                return;
            }
            if !url.starts_with("http") || crate::tabs::usable_url(&url).is_err() {
                return no(&tx, "not an address for it");
            }
            let (mut qs, mut limit, mut k) = (vec![], 6000, 1);
            while k + 1 < args.len() {
                match args[k].as_str() {
                    "--for" => qs.push(args[k + 1].clone()),
                    "--limit" => limit = args[k + 1].parse().unwrap_or(6000),
                    _ => {}
                }
                k += 2;
            }
            // `--crawl`: the whole text and the links, for `litectl crawl`; `--raw`: a text file
            // (robots.txt); `--check`: only whether the address may be crawled.
            let has = |f: &str| args.iter().any(|a| a == f);
            let (crawl, raw) = (has("--crawl"), has("--raw"));
            if has("--check") {
                let _ = tx.send(json!({"ok":true}));
                return;
            }
            let Ok(msg) = soup::Message::new("GET", &url) else { return no(&tx, "not an address for it") };
            let ses = self.soup.borrow_mut().get_or_insert_with(|| {
                let s = soup::Session::new();
                s.set_timeout(8);
                s.set_user_agent("Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15");
                s
            }).clone();
            let m = msg.clone();
            ses.send_and_read_async(&msg, glib::Priority::DEFAULT, None::<&gio::Cancellable>, move |r| {
                // For a crawl, an answer a tab could not better ends it here (`end`).
                let end_it = |why: String| { let _ = tx.send(json!({"ok":false,"end":true,"status":u32::from(m.status_code()),"error":why})); };
                let Ok(b) = r else { return if crawl || raw { end_it("no answer from the site".into()) } else { no(&tx, "it could not be fetched") } };
                let end = m.uri().map(|u| u.to_string()).unwrap_or_default();
                let ct = m.response_headers().and_then(|h| h.content_type()).map(|(t, _)| t.to_string()).unwrap_or_default();
                if raw {
                    let t: String = String::from_utf8_lossy(&b).chars().take(100_000).collect();
                    let _ = tx.send(json!({"ok":true,"big":true,"status":m.status_code(),"text":if m.status_code() == 200 { t } else { String::new() }}));
                    return;
                }
                if crawl && m.status_code() != 200 {
                    return end_it(format!("HTTP {}", m.status_code()));
                }
                if crawl && (!ct.contains("html") || crate::signed::listed(&end)) {
                    return end_it(if ct.contains("html") { "it leads to a site on the list of signed-in sites".into() } else { format!("not a web page ({})", ct.chars().take(40).collect::<String>()) });
                }
                if m.status() != soup::Status::Ok || !ct.contains("html") || b.len() > 4_000_000 || crate::signed::listed(&end) {
                    return no(&tx, "not a plain web page");
                }
                let Ok(html) = std::str::from_utf8(&b) else { return no(&tx, "its letters are in an older coding") };
                let p = super::parse(html);
                if let Some(w) = super::unfit(&p) {
                    return no(&tx, w);
                }
                if crawl {
                    let base = glib::Uri::parse(&end, glib::UriFlags::PARSE_RELAXED).ok();
                    let mut seen = std::collections::HashSet::new();
                    let links: Vec<String> = p.links.iter().filter_map(|l| base.as_ref()?.parse_relative(l.trim(), glib::UriFlags::PARSE_RELAXED).ok())
                        .map(|u| u.to_str().split('#').next().unwrap_or("").to_string()).filter(|u| u.starts_with("http") && seen.insert(u.clone())).take(500).collect();
                    let text = p.blocks.iter().map(|b| b.0.as_str()).collect::<Vec<_>>().join("\n");
                    let _ = tx.send(json!({"ok":true,"big":true,"mode":"fetch","title":p.title,"url":end,"text":text.chars().take(200_000).collect::<String>(),"links":links}));
                    return;
                }
                match super::text(&p, &qs, limit) {
                    None => no(&tx, "the words asked for are not in it"),
                    Some((t, given)) => {
                        // A reply has a size limit: the text goes in parts (`fetch --part N`).
                        let c: Vec<char> = t.chars().collect();
                        let parts: Vec<String> = c.chunks(2500).map(|x| x.iter().collect()).collect();
                        let _ = tx.send(json!({"ok":true,"untrusted":true,"mode":"fetch (no page opened: to act on it, litectl open URL first)","given":given,"title":p.title,"url":end,"text":parts.first(),"parts":parts.len()}));
                        if let Some(a) = me.upgrade() {
                            *a.fetched.borrow_mut() = parts;
                        }
                    }
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn html_to_text() {
        let p = parse("<!doctype html><title>A &amp; B</title><script>if (a<b) '<p>no'</script><style>p{}</style><h2>Tides</h2><p>High&nbsp;at <b>4</b>pm &pound;3<div hidden>x<div>y</div>z</div><p style='display: none'>n</p>\
            <!-- <p>c --><table><tr><td>1<td>2</tr></table>5 < 6<img alt='a>b'>");
        assert_eq!(p.title, "A & B");
        assert_eq!(p.blocks, vec![("Tides".into(), 2), ("High at 4pm £3".into(), 0), ("1 2".into(), 0), ("5 < 6".into(), 0)]);
        assert_eq!(text(&p, &["high AT".into()], 99).unwrap().0, "High at 4pm £3 (in \"Tides\")\n");
        assert!(text(&p, &["absent".into()], 99).is_none());
        assert!(unfit(&p).is_some());
        let q = parse("<title>T</title><style>.zz{display:none} @media print{.pp{display:none}}</style><body class='cookie-banner-open'><div id=onetrust-banner-sdk><p>We use cookies</div><button aria-expanded=false aria-controls=m>Menu</button><ul id=m><li>Closed item</ul>\
            <ul><li hidden>One<li>Two<li aria-hidden=true>Three</ul><p class=pp>Print<p class=zz>Style<p>Shown <span class='visually-hidden'>for readers</span><div class='hidden md:block'>Wide</div><dialog>Box</dialog><div role=dialog>Box</div><details><summary>More</summary>Folded</details><noscript>Turn on</noscript><a href='/x?a=1&amp;b=2'>Go</a>");
        assert_eq!(q.blocks.iter().map(|b| b.0.as_str()).collect::<Vec<_>>(), ["Menu", "Two", "Print", "Shown", "Wide", "More", "Go"]);
        assert_eq!(q.links, ["/x?a=1&b=2"]);
        assert!(unfit(&parse("<div id=root></div><p>You need to enable JavaScript to run this app.</p><script></script>")).is_some());
        parse("<p title=\"a");
        parse("<é&#xFFFFFFFF;&é;");
    }
}
