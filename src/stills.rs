//! Build 18: a large animated PNG or AVIF shows its first frame, with a play mark, until the
//! person clicks it.
//!
//! WebKitGTK (seen in 2.54.3) never lets go of the frames of these two kinds: its PNG reader
//! clears only frames that are already empty, and its AVIF reader has no clearing at all. A
//! picture of 300 frames of 1280 x 1280 takes 2 GB in half a second. No setting bounds it.
//! (GIF, WebP and JPEG XL let old frames go.)
//!
//! Two halves. `preload` puts src/bigpic.c in the page processes: there a file whose frames x
//! width x height x 4 is over LITE_ANIM_MB (400) says it has one frame. The rest of this file
//! is for the person: lite reads the head of each PNG and AVIF a page has loaded, from WebKit's
//! own copy, and has the page put a play mark on those. A click gives that picture back whole,
//! at its full cost. LITE_ANIM_MB=0: off.

use gtk4::gio;
use gtk4::glib;
use std::cell::RefCell;
use std::collections::VecDeque;
use std::rc::Rc;
use webkit6::prelude::*;
use webkit6::{javascriptcore, ScriptMessageReply, UserContentInjectedFrames, UserContentManager, UserScript, UserScriptInjectionTime, WebResource};

/// Smaller files are never looked at.
const SMALL: u64 = 20_000;
/// Pictures remembered.
const KEEP: usize = 8;
/// Frames that may wait for news at once (a page's old advert frames never say goodbye).
const WAIT: usize = 300;

/// In every frame, in lite's own world. It costs one message a frame: lite answers only once
/// it has found a large picture.
const JS: &str = include_str!("stills.js");

struct Still {
    url: String,
    /// The first frame, as a data: address.
    data: Rc<str>,
    mime: &'static str,
    /// "frames width height", as src/bigpic.c reads it.
    size: String,
    /// WebKit's own copy of the whole file, for when it is played.
    res: WebResource,
}

#[derive(Default)]
struct All {
    /// Pictures found so far, in every tab, and how many were found before the first of them.
    list: VecDeque<Still>,
    dropped: usize,
    /// Frames that wait for news: the tab, and how many they know of.
    waiting: Vec<(u32, ScriptMessageReply)>,
}

thread_local! { static ALL: RefCell<All> = RefCell::default(); }

fn limit() -> u64 {
    static L: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *L.get_or_init(|| crate::tabs::env_u64("LITE_ANIM_MB", 400) * 1_000_000)
}

#[derive(Debug, PartialEq)]
pub enum Seen {
    /// Not animated, or small enough to play.
    Fine,
    /// Too large to play by itself: its first frame, as a picture of its own, and its
    /// "frames width height".
    Large(Vec<u8>, String),
}

fn large(frames: u64, w: u64, h: u64, limit: u64) -> bool {
    frames > 1 && w.saturating_mul(h).saturating_mul(4).saturating_mul(frames) > limit
}

fn u32at(b: &[u8], i: usize) -> Option<u64> {
    b.get(i..i + 4).map(|x| u32::from_be_bytes([x[0], x[1], x[2], x[3]]) as u64)
}

/// Look at a file.
pub fn look(b: &[u8], limit: u64) -> Seen {
    if b.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(b, limit)
    } else if b.len() > 16 && &b[4..8] == b"ftyp" && b[8..b.len().min(64)].windows(4).any(|w| w == b"avis") {
        avif(b, limit)
    } else {
        None
    }.unwrap_or(Seen::Fine)
}

/// The still is the same file without its animation chunks. None: it is cut short.
fn png(b: &[u8], limit: u64) -> Option<Seen> {
    let (w, h) = (u32at(b, 16)?, u32at(b, 20)?);
    let (mut i, mut frames, mut data) = (8, 0, false);
    let mut out = b[..8].to_vec();
    loop {
        let n = u32at(b, i)? as usize;
        let kind = b.get(i + 4..i + 8)?;
        // The first frame is whole once anything but its data follows.
        if data && kind != b"IDAT" {
            out.extend_from_slice(b"\0\0\0\0IEND\xae\x42\x60\x82");
            return Some(Seen::Large(out, format!("{frames} {w} {h}")));
        }
        match kind {
            b"acTL" => frames = u32at(b, i + 8)?,
            b"IDAT" if !large(frames, w, h, limit) => return Some(Seen::Fine),
            b"IDAT" => data = true,
            b"IEND" => return Some(Seen::Fine),
            _ => {}
        }
        let end = i.checked_add(n)?.checked_add(12)?;
        let whole = b.get(i..end)?;
        if kind != b"acTL" && kind != b"fcTL" {
            out.extend_from_slice(whole);
        }
        i = end;
    }
}

/// The still is the file's own first picture: the sequence beside it is hidden from readers.
fn avif(b: &[u8], limit: u64) -> Option<Seen> {
    let find = |w: &[u8]| b.windows(4).position(|x| x == w);
    let mut out = b.to_vec();
    let (mut i, mut size) = (0, None);
    while i + 8 <= b.len() {
        let n = u32at(b, i)? as usize;
        match &b[i + 4..i + 8] {
            b"ftyp" => for j in (i + 8..(i + n).min(b.len()).saturating_sub(3)).step_by(4) {
                if &out[j..j + 4] == b"avis" { out[j + 3] = b'f'; }
            },
            b"moov" => {
                // stsz: version and flags, one size for all, then how many samples there are.
                let frames = u32at(b, find(b"stsz")? + 12)?;
                // ispe: version and flags, width, height.
                let p = find(b"ispe")?;
                let (w, h) = (u32at(b, p + 8)?, u32at(b, p + 12)?);
                size = large(frames, w, h, limit).then(|| format!("{frames} {w} {h}"));
                out[i + 4..i + 8].copy_from_slice(b"free");
            }
            _ => {}
        }
        if n < 8 { break; }
        i = i.checked_add(n)?;
    }
    Some(size.map(|s| Seen::Large(out, s)).unwrap_or(Seen::Fine))
}

fn known(url: &str) -> bool {
    ALL.with(|a| a.borrow().list.iter().any(|s| s.url == url))
}

fn found(url: &str, mime: &'static str, still: Vec<u8>, size: String, res: WebResource) {
    if known(url) {
        return;
    }
    let data = format!("data:{mime};base64,{}", glib::base64_encode(&still)).into();
    let waiting = ALL.with(|a| {
        let mut a = a.borrow_mut();
        a.list.push_back(Still { url: url.into(), data, mime, size, res });
        if a.list.len() > KEEP {
            a.list.pop_front();
            a.dropped += 1;
        }
        std::mem::take(&mut a.waiting)
    });
    let news = news();
    for (_, r) in waiting {
        answer(&r, &news);
    }
}

/// How many pictures have been found, and the addresses still kept.
fn news() -> String {
    ALL.with(|a| {
        let a = a.borrow();
        serde_json::json!({"n": a.dropped + a.list.len(), "urls": a.list.iter().map(|s| &s.url).collect::<Vec<_>>()}).to_string()
    })
}

fn answer(r: &ScriptMessageReply, s: &str) {
    r.return_value(&javascriptcore::Value::new_string(&javascriptcore::Context::new(), Some(s)));
}

fn mime(res: &WebResource) -> Option<(&'static str, u64)> {
    let r = res.response()?;
    let m = r.mime_type()?.to_lowercase();
    let m = match m.as_str() { "image/png" | "image/apng" | "image/x-png" => "image/png", "image/avif" | "image/avif-sequence" => "image/avif", _ => return None };
    Some((m, r.content_length()))
}

fn address(res: &WebResource) -> Option<String> {
    res.uri().map(|u| u.split('#').next().unwrap_or("").to_string()).filter(|u| u.starts_with("http"))
}

/// A page began to load something.
pub fn seen(res: &WebResource) {
    if ALLOW.get().is_none() {
        return;
    }
    res.connect_finished(|r| {
        let (Some((m, n)), Some(url)) = (mime(r), address(r)) else { return };
        if (n > 0 && n < SMALL) || known(&url) {
            return;
        }
        let keep = r.clone();
        r.data(None::<&gio::Cancellable>, move |b| {
            if let Seen::Large(s, size) = look(&b.unwrap_or_default(), limit()) {
                found(&url, m, s, size, keep);
            }
        });
    });
}

/// The person clicked: this picture may play, and here it is again, for WebKit to read afresh.
fn play(url: &str, reply: &ScriptMessageReply) {
    let Some((res, mime, size)) = ALL.with(|a| a.borrow().list.iter().find(|s| s.url == url).map(|s| (s.res.clone(), s.mime, s.size.clone()))) else {
        return answer(reply, "");
    };
    if let Some(f) = ALLOW.get() {
        use std::io::Write;
        let _ = std::fs::OpenOptions::new().append(true).open(f).and_then(|mut f| writeln!(f, "{size}"));
    }
    let reply = reply.clone();
    res.data(None::<&gio::Cancellable>, move |b| {
        answer(&reply, &b.map(|b| format!("data:{mime};base64,{}", glib::base64_encode(&b))).unwrap_or_default());
    });
}

/// The file that says which large pictures may play. Not set: this is all off.
static ALLOW: std::sync::OnceLock<std::path::PathBuf> = std::sync::OnceLock::new();

/// Before WebKit starts any process: have its page processes load src/bigpic.c.
pub fn preload(ctx: &webkit6::WebContext, base: Option<&std::path::Path>) {
    const LIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/bigpic.so"));
    if limit() == 0 || LIB.is_empty() {
        return;
    }
    let dir = match base { Some(b) => b.join("lib"), None => std::env::temp_dir().join(format!("lite-lib-{}", std::process::id())) };
    let (lib, tmp, allow) = (dir.join("bigpic.so"), dir.join(format!("bigpic.{}", std::process::id())), dir.join("may-play"));
    // Written aside and moved into place: another lite may have the old one open.
    let put = std::fs::create_dir_all(&dir).and_then(|_| std::fs::write(&tmp, LIB)).and_then(|_| std::fs::rename(&tmp, &lib)).and_then(|_| std::fs::write(&allow, ""));
    if let Err(e) = put {
        return eprintln!("lite: large animated pictures are not held back: {}: {e}", dir.display());
    }
    ctx.add_path_to_sandbox(&dir, true);
    let old = std::env::var("LD_PRELOAD").map(|o| format!(":{o}")).unwrap_or_default();
    // SAFETY: called from main before lite starts a thread that reads the environment.
    unsafe {
        std::env::set_var("LD_PRELOAD", format!("{}{old}", lib.display()));
        std::env::set_var("LITE_ANIM_MB", (limit() / 1_000_000).to_string());
        std::env::set_var("LITE_ANIM_ALLOW", &allow);
    }
    let _ = ALLOW.set(allow);
}

/// Put the script in a new view's pages and answer it.
pub fn set_up(ucm: &UserContentManager, tab: u32) {
    if ALLOW.get().is_none() {
        return;
    }
    ucm.register_script_message_handler_with_reply("litestill", Some(crate::tabs::WORLD));
    ucm.add_script(&UserScript::for_world(JS, UserContentInjectedFrames::AllFrames, UserScriptInjectionTime::Start, crate::tabs::WORLD, &[], &[]));
    ucm.connect_script_message_with_reply_received(Some("litestill"), move |_, v, reply| {
        let q = v.to_str().to_string();
        // A number: how many pictures the frame knows of. `play` and an address: that picture,
        // whole. An address: its still.
        if let Some(u) = q.strip_prefix("play ") {
            play(u, reply);
            return true;
        }
        match q.parse::<usize>() {
            Ok(n) => {
                let now = ALL.with(|a| { let a = a.borrow(); a.dropped + a.list.len() });
                if n < now {
                    answer(reply, &news());
                } else {
                    let old = ALL.with(|a| {
                        let mut a = a.borrow_mut();
                        a.waiting.push((tab, reply.clone()));
                        (a.waiting.len() > WAIT).then(|| a.waiting.remove(0))
                    });
                    drop(old);
                }
            }
            Err(_) => {
                let d = ALL.with(|a| a.borrow().list.iter().find(|s| s.url == q).map(|s| s.data.clone()));
                answer(reply, d.as_deref().unwrap_or(""));
            }
        }
        true
    });
}

/// The tab shows a new page, or closed: nobody waits there any more.
pub fn reset(tab: u32) {
    let old: Vec<_> = ALL.with(|a| {
        let mut a = a.borrow_mut();
        let (old, keep) = std::mem::take(&mut a.waiting).into_iter().partition(|(t, _)| *t == tab);
        a.waiting = keep;
        old
    });
    drop(old);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chunk(kind: &[u8], body: &[u8]) -> Vec<u8> {
        [&(body.len() as u32).to_be_bytes()[..], kind, body, b"crc."].concat()
    }

    fn apng(frames: u32) -> Vec<u8> {
        let side = 1000u32.to_be_bytes();
        let mut b = b"\x89PNG\r\n\x1a\n".to_vec();
        b.extend(chunk(b"IHDR", &[&side[..], &side, b"\x08\x06\0\0\0"].concat()));
        b.extend(chunk(b"acTL", &[frames.to_be_bytes(), [0; 4]].concat()));
        b.extend(chunk(b"fcTL", &[0; 26]));
        b.extend(chunk(b"IDAT", b"first"));
        b.extend(chunk(b"fcTL", &[1; 26]));
        b.extend(chunk(b"fdAT", b"second"));
        b.extend(chunk(b"IEND", b""));
        b
    }

    #[test]
    fn large_png_gives_its_first_frame() {
        let b = apng(101);
        let Seen::Large(s, size) = look(&b, 400_000_000) else { panic!("not large") };
        let has = |w: &[u8]| s.windows(w.len()).any(|x| x == w);
        assert_eq!(size, "101 1000 1000");
        assert!(has(b"IHDR") && has(b"first") && has(b"IEND") && !has(b"acTL") && !has(b"fcTL") && !has(b"second"));
        assert_eq!(look(&apng(100), 400_000_000), Seen::Fine);
        // Damaged or cut files are left alone.
        let mut c = b.clone();
        c[33..37].copy_from_slice(&[255; 4]);
        assert_eq!(look(&c, 400_000_000), Seen::Fine);
        for n in 0..70 {
            assert_eq!(look(&b[..n], 1), Seen::Fine);
        }
        assert_eq!(look(b"GIF89a and the rest of it", 1), Seen::Fine);
    }
}
