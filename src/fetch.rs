//! The fast path (LITE_FETCH=on; off as it comes): `look` of an address whose HTML already
//! holds its words is fetched and turned into text here, with no web page process. Anything
//! that does not plainly work this way (few words, scripts that build the page, a redirect
//! made by the page, another kind of file, an error, a bot check, a listed signed-in site) is
//! refused, and litectl opens the address in a lean tab in the same command.
//!
//! What it cannot know: words the page's style hides are given as if shown, and what a
//! script would add or change is missing. That is why it is off as it comes.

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

pub fn parse(html: &str) -> Page {
    let mut p = Page { title: String::new(), blocks: vec![], scripts: 0, refresh: false };
    let (mut buf, mut level) = (String::new(), 0u8);
    // A dropped element: its name and how many of the same name are open inside it.
    let mut skip: Option<(String, usize)> = None;
    let mut r = html;
    fn flush(p: &mut Page, buf: &mut String, level: u8) {
        let t = buf.split_whitespace().collect::<Vec<_>>().join(" ");
        if !t.is_empty() {
            p.blocks.push((t, level));
        }
        buf.clear();
    }
    while let Some(i) = r.find('<') {
        if skip.is_none() {
            buf.push_str(&decode(&r[..i]));
        }
        r = &r[i..];
        if r.starts_with("<!--") {
            r = r.find("-->").map(|e| &r[e + 3..]).unwrap_or("");
            continue;
        }
        let next = r[1..].chars().next().unwrap_or(' ');
        if !(next.is_ascii_alphabetic() || next == '/' || next == '!' || next == '?') {
            if skip.is_none() {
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
        let (name, attrs) = (body[..n].to_ascii_lowercase(), body[n..].to_ascii_lowercase());
        if let Some((s, depth)) = &mut skip {
            if *s == name {
                if !close {
                    *depth += 1;
                } else if *depth == 0 {
                    skip = None;
                } else {
                    *depth -= 1;
                }
            }
            continue;
        }
        if !close {
            match name.as_str() {
                "script" | "style" | "title" | "textarea" => {
                    if name == "script" {
                        p.scripts += 1;
                    }
                    let end = find_ci(r, &format!("</{name}")).unwrap_or(r.len());
                    if name == "title" && p.title.is_empty() {
                        p.title = decode(&r[..end]).split_whitespace().collect::<Vec<_>>().join(" ");
                    }
                    r = &r[end..];
                    r = r.find('>').map(|k| &r[k + 1..]).unwrap_or("");
                    continue;
                }
                "meta" if attrs.contains("http-equiv") && attrs.contains("refresh") => p.refresh = true,
                _ => {}
            }
            let style = attrs.replace(' ', "");
            let hidden = attrs.split_whitespace().any(|a| a.trim_end_matches('/') == "hidden" || a == "hidden=\"\"") || style.contains("display:none") || style.contains("visibility:hidden");
            if (hidden || DROP.contains(&name.as_str())) && !VOID.contains(&name.as_str()) && !tag.ends_with('/') {
                skip = Some((name, 0));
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

#[cfg(target_os = "linux")]
mod net {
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
            if !crate::tabs::setting("LITE_FETCH", false) {
                return no(&tx, "the fast path is off (LITE_FETCH=on)");
            }
            if !url.starts_with("http") || crate::signed::listed(&url) || crate::tabs::usable_url(&url).is_err() {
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
            let Ok(msg) = soup::Message::new("GET", &url) else { return no(&tx, "not an address for it") };
            let ses = self.soup.borrow_mut().get_or_insert_with(|| {
                let s = soup::Session::new();
                s.set_timeout(8);
                s.set_user_agent("Mozilla/5.0 (X11; Linux aarch64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15");
                s
            }).clone();
            let m = msg.clone();
            ses.send_and_read_async(&msg, glib::Priority::DEFAULT, None::<&gio::Cancellable>, move |r| {
                let Ok(b) = r else { return no(&tx, "it could not be fetched") };
                let end = m.uri().map(|u| u.to_string()).unwrap_or_default();
                let ct = m.response_headers().and_then(|h| h.content_type()).map(|(t, _)| t.to_string()).unwrap_or_default();
                if m.status() != soup::Status::Ok || !ct.contains("html") || b.len() > 4_000_000 || crate::signed::listed(&end) {
                    return no(&tx, "not a plain web page");
                }
                let Ok(html) = std::str::from_utf8(&b) else { return no(&tx, "its letters are in an older coding") };
                let p = super::parse(html);
                if let Some(w) = super::unfit(&p) {
                    return no(&tx, w);
                }
                match super::text(&p, &qs, limit) {
                    None => no(&tx, "the words asked for are not in it"),
                    Some((t, given)) => {
                        // A reply has a size limit: the text goes in parts (`fetch --part N`).
                        let c: Vec<char> = t.chars().collect();
                        let parts: Vec<String> = c.chunks(2500).map(|x| x.iter().collect()).collect();
                        let _ = tx.send(json!({"ok":true,"untrusted":true,"mode":"fetched, with no page opened: to act on it, litectl open URL first","given":given,"title":p.title,"url":end,"text":parts.first(),"parts":parts.len()}));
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
        parse("<p title=\"a");
        parse("<é&#xFFFFFFFF;&é;");
    }
}
