//! Local video and audio playback over a lazy, token-gated loopback HTTP server.
//!
//! WebKitGTK's `bwrap` sandbox prevents GStreamer's `filesrc` inside the `WebProcess`
//! from reading host files over `file:///`. Local HTML and images work because the
//! `NetworkProcess` reads them and sends bytes over IPC; media files need a local
//! HTTP stream that supports `Range` requests for seeking.
//!
//! Security:
//! - Only starts on first local media open (zero threads/RAM otherwise).
//! - Binds `127.0.0.1:0` (loopback only, ephemeral port).
//! - Every file is registered only from trusted human entry points (CLI arg,
//!   address bar, Home page click) behind a random 128-bit hex token.
//! - Read-only, `GET`/`HEAD` only, `Connection: close`, strict CSP on `/view/{token}`.

use gtk4::gio::prelude::FileExt;
use std::collections::HashMap;
use std::fs::File;
use std::io::{BufRead, BufReader, Read, Seek, SeekFrom, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Return `(mime_type, is_video)` for supported local media extensions.
pub fn media_mime(path: &Path) -> Option<(&'static str, bool)> {
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    match ext.as_str() {
        "mp4" | "m4v" => Some(("video/mp4", true)),
        "webm" => Some(("video/webm", true)),
        "mov" => Some(("video/quicktime", true)),
        "ogv" => Some(("video/ogg", true)),
        "mkv" => Some(("video/x-matroska", true)),
        "mp3" => Some(("audio/mpeg", false)),
        "wav" => Some(("audio/wav", false)),
        "ogg" | "oga" => Some(("audio/ogg", false)),
        "opus" => Some(("audio/opus", false)),
        "flac" => Some(("audio/flac", false)),
        "m4a" => Some(("audio/mp4", false)),
        "aac" => Some(("audio/aac", false)),
        _ => None,
    }
}

#[derive(Clone)]
struct MediaEntry {
    path: PathBuf,
    orig_uri: String,
    mime: &'static str,
    is_video: bool,
    name: String,
}

struct Server {
    port: u16,
    entries: Arc<Mutex<HashMap<String, MediaEntry>>>,
}

static SERVER: OnceLock<Option<Server>> = OnceLock::new();
static COUNTER: AtomicU64 = AtomicU64::new(1);

fn server() -> Option<&'static Server> {
    SERVER
        .get_or_init(|| {
            let listener = TcpListener::bind(("127.0.0.1", 0)).ok()?;
            let port = listener.local_addr().ok()?.port();
            let entries: Arc<Mutex<HashMap<String, MediaEntry>>> =
                Arc::new(Mutex::new(HashMap::new()));
            let shared = Arc::clone(&entries);
            std::thread::Builder::new()
                .name("lite-localmedia".into())
                .spawn(move || accept_loop(listener, shared))
                .ok()?;
            Some(Server { port, entries })
        })
        .as_ref()
}

fn accept_loop(listener: TcpListener, entries: Arc<Mutex<HashMap<String, MediaEntry>>>) {
    for conn in listener.incoming() {
        let Ok(stream) = conn else { continue };
        let map = Arc::clone(&entries);
        let _ = std::thread::Builder::new()
            .name("lite-media-conn".into())
            .spawn(move || handle_conn(stream, map));
    }
}

fn random_token() -> String {
    let mut buf = [0u8; 16];
    let ok = File::open("/dev/urandom")
        .and_then(|mut f| f.read_exact(&mut buf))
        .is_ok();
    if !ok {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let seq = COUNTER.fetch_add(1, Ordering::Relaxed) as u128;
        let pid = std::process::id() as u128;
        buf[..16].copy_from_slice(&(nanos ^ (seq << 32) ^ (pid << 64)).to_le_bytes());
    }
    let mut s = String::with_capacity(32);
    for b in buf {
        s.push_str(&format!("{b:02x}"));
    }
    s
}

/// If `uri` is a `file://` URL pointing to an existing supported audio/video file,
/// register it with the loopback server and return its `/view/{token}` URL.
pub fn maybe_serve_file_uri(uri: &str) -> Option<String> {
    if uri.len() < 5 || !uri.as_bytes()[..5].eq_ignore_ascii_case(b"file:") {
        return None;
    }
    let path = gtk4::gio::File::for_uri(uri).path()?;
    let (mime, is_video) = media_mime(&path)?;
    if !path.is_file() {
        return None;
    }
    let canon = std::fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
    let name = path
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Media".into());
    let srv = server()?;
    let mut map = srv.entries.lock().ok()?;
    for (tok, entry) in map.iter() {
        if entry.path == canon {
            return Some(format!("http://127.0.0.1:{}/view/{tok}", srv.port));
        }
    }
    let token = random_token();
    map.insert(
        token.clone(),
        MediaEntry {
            path: canon,
            orig_uri: uri.to_string(),
            mime,
            is_video,
            name,
        },
    );
    Some(format!("http://127.0.0.1:{}/view/{token}", srv.port))
}

/// If `uri` is one of this process's internal loopback media URLs, return its original `file:///` URI.
pub fn display_uri(uri: &str) -> Option<String> {
    let srv = SERVER.get()?.as_ref()?;
    let prefix = format!("http://127.0.0.1:{}/", srv.port);
    let rest = uri.strip_prefix(&prefix)?;
    let rest = rest.split(['?', '#']).next().unwrap_or(rest);
    let token = rest
        .strip_prefix("view/")
        .or_else(|| rest.strip_prefix("raw/"))?;
    let map = srv.entries.lock().ok()?;
    map.get(token).map(|e| e.orig_uri.clone())
}

/// True if `uri` is an internal loopback media player or stream URL owned by this process.
pub fn is_media_url(uri: &str) -> bool {
    display_uri(uri).is_some()
}

/// Parse an HTTP `Range: bytes=...` header value for a resource of length `total`.
/// Returns `Some((start, end))` inclusive, or `None` if invalid or unsatisfiable.
pub fn parse_range(header: &str, total: u64) -> Option<(u64, u64)> {
    if total == 0 {
        return None;
    }
    let spec = header.trim();
    let spec = spec
        .strip_prefix("bytes=")
        .or_else(|| {
            if spec.len() >= 6 && spec.as_bytes()[..6].eq_ignore_ascii_case(b"bytes=") {
                Some(&spec[6..])
            } else {
                None
            }
        })?
        .split(',')
        .next()?
        .trim();
    let (start_s, end_s) = spec.split_once('-')?;
    if start_s.is_empty() {
        // Suffix range: `-N` means the last N bytes.
        let n: u64 = end_s.parse().ok()?;
        if n == 0 {
            return None;
        }
        let start = total.saturating_sub(n);
        return Some((start, total - 1));
    }
    let start: u64 = start_s.parse().ok()?;
    if start >= total {
        return None;
    }
    let end = if end_s.is_empty() {
        total - 1
    } else {
        let e: u64 = end_s.parse().ok()?;
        if e < start {
            return None;
        }
        e.min(total - 1)
    };
    Some((start, end))
}

fn html_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            _ => out.push(c),
        }
    }
    out
}

fn player_html(token: &str, entry: &MediaEntry) -> String {
    let title = html_escape(&entry.name);
    let media_tag = if entry.is_video {
        format!(
            "<video id=\"m\" controls autoplay playsinline preload=\"metadata\" src=\"/raw/{token}\"></video>"
        )
    } else {
        format!(
            "<div class=\"card\"><div class=\"name\">{title}</div><audio id=\"m\" controls autoplay preload=\"metadata\" src=\"/raw/{token}\"></audio></div>"
        )
    };
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<title>{title}</title>
<style>
*{{box-sizing:border-box;margin:0;padding:0}}
html,body{{width:100%;height:100%;background:#0d1016;color:#f3f6fb;font-family:system-ui,-apple-system,sans-serif;overflow:hidden}}
body{{display:flex;align-items:center;justify-content:center}}
video{{max-width:100vw;max-height:100vh;width:auto;height:auto;background:#000;outline:none}}
.card{{background:#151a24;border:1px solid rgba(255,255,255,0.08);border-radius:14px;padding:28px 32px;min-width:min(480px,90vw);display:flex;flex-direction:column;gap:16px;align-items:center}}
.name{{font-size:15px;font-weight:600;word-break:break-word;text-align:center}}
audio{{width:100%}}
</style>
</head>
<body>
{media_tag}
<span id="lite-media-status" hidden>loading</span>
<script>
const m=document.getElementById('m'),st=document.getElementById('lite-media-status');
m.addEventListener('loadeddata',()=>{{st.textContent=m.videoWidth?('ready '+m.videoWidth+'x'+m.videoHeight):'ready';}});
m.addEventListener('error',()=>{{const c=m.error?m.error.code:'unknown';st.textContent='error '+c;}});
document.addEventListener('keydown',e=>{{
  if(e.key===' '){{e.preventDefault();if(m.paused)m.play().catch(()=>{{}});else m.pause();}}
  else if(e.key==='ArrowLeft'){{m.currentTime=Math.max(0,(m.currentTime||0)-5);}}
  else if(e.key==='ArrowRight'){{m.currentTime=(m.currentTime||0)+5;}}
  else if(e.key==='m'||e.key==='M'){{m.muted=!m.muted;}}
  else if((e.key==='f'||e.key==='F')&&m.tagName==='VIDEO'){{
    if(document.fullscreenElement)document.exitFullscreen().catch(()=>{{}});
    else m.requestFullscreen().catch(()=>{{}});
  }}
}});
</script>
</body>
</html>"#
    )
}

fn write_all_quiet(stream: &mut TcpStream, data: &[u8]) {
    let _ = stream.write_all(data);
}

fn send_simple(stream: &mut TcpStream, status: &str, content_type: &str, body: &[u8], head_only: bool) {
    let hdr = format!(
        "HTTP/1.1 {status}\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
        body.len()
    );
    write_all_quiet(stream, hdr.as_bytes());
    if !head_only {
        write_all_quiet(stream, body);
    }
}

fn handle_conn(mut stream: TcpStream, entries: Arc<Mutex<HashMap<String, MediaEntry>>>) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(30)));
    let Ok(cloned) = stream.try_clone() else { return };
    let mut reader = BufReader::new(cloned);

    let mut req_line = String::new();
    if reader.read_line(&mut req_line).unwrap_or(0) == 0 {
        return;
    }
    let mut parts = req_line.split_whitespace();
    let method = parts.next().unwrap_or("");
    let raw_target = parts.next().unwrap_or("/");
    let path = raw_target.split(['?', '#']).next().unwrap_or("/");

    let mut range_hdr: Option<String> = None;
    loop {
        let mut line = String::new();
        match reader.read_line(&mut line) {
            Ok(0) | Err(_) => break,
            Ok(_) => {
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if trimmed.is_empty() {
                    break;
                }
                if let Some((name, val)) = trimmed.split_once(':') {
                    if name.trim().eq_ignore_ascii_case("range") {
                        range_hdr = Some(val.trim().to_string());
                    }
                }
            }
        }
    }

    let head_only = match method {
        "GET" => false,
        "HEAD" => true,
        _ => {
            send_simple(&mut stream, "405 Method Not Allowed", "text/plain", b"method not allowed", false);
            return;
        }
    };

    if let Some(token) = path.strip_prefix("/view/") {
        let entry = entries.lock().ok().and_then(|m| m.get(token).cloned());
        let Some(entry) = entry else {
            send_simple(&mut stream, "404 Not Found", "text/plain", b"not found", head_only);
            return;
        };
        let html = player_html(token, &entry);
        let hdr = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nContent-Security-Policy: default-src 'none'; media-src 'self'; style-src 'unsafe-inline'; script-src 'unsafe-inline'\r\nConnection: close\r\n\r\n",
            html.len()
        );
        write_all_quiet(&mut stream, hdr.as_bytes());
        if !head_only {
            write_all_quiet(&mut stream, html.as_bytes());
        }
        return;
    }

    if let Some(token) = path.strip_prefix("/raw/") {
        let entry = entries.lock().ok().and_then(|m| m.get(token).cloned());
        let Some(entry) = entry else {
            send_simple(&mut stream, "404 Not Found", "text/plain", b"not found", head_only);
            return;
        };
        let Ok(mut file) = File::open(&entry.path) else {
            send_simple(&mut stream, "404 Not Found", "text/plain", b"file unavailable", head_only);
            return;
        };
        let Ok(meta) = file.metadata() else {
            send_simple(&mut stream, "500 Internal Server Error", "text/plain", b"stat failed", head_only);
            return;
        };
        let total = meta.len();

        let (status, start, count, extra_range) = if let Some(ref rh) = range_hdr {
            match parse_range(rh, total) {
                Some((s, e)) => (
                    "206 Partial Content",
                    s,
                    e - s + 1,
                    format!("Content-Range: bytes {s}-{e}/{total}\r\n"),
                ),
                None => {
                    let hdr = format!(
                        "HTTP/1.1 416 Range Not Satisfiable\r\nContent-Range: bytes */{total}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    );
                    write_all_quiet(&mut stream, hdr.as_bytes());
                    return;
                }
            }
        } else {
            ("200 OK", 0, total, String::new())
        };

        let hdr = format!(
            "HTTP/1.1 {status}\r\nContent-Type: {}\r\nAccept-Ranges: bytes\r\n{extra_range}Content-Length: {count}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n",
            entry.mime
        );
        if stream.write_all(hdr.as_bytes()).is_err() {
            return;
        }
        if !head_only && count > 0 && file.seek(SeekFrom::Start(start)).is_ok() {
            let mut limited = file.take(count);
            let _ = std::io::copy(&mut limited, &mut stream);
        }
        return;
    }

    send_simple(&mut stream, "404 Not Found", "text/plain", b"not found", head_only);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mime_detection() {
        assert_eq!(media_mime(Path::new("/tmp/a.mp4")), Some(("video/mp4", true)));
        assert_eq!(media_mime(Path::new("/tmp/A.MP4")), Some(("video/mp4", true)));
        assert_eq!(media_mime(Path::new("/tmp/a.webm")), Some(("video/webm", true)));
        assert_eq!(media_mime(Path::new("/tmp/a.mov")), Some(("video/quicktime", true)));
        assert_eq!(media_mime(Path::new("/tmp/a.mp3")), Some(("audio/mpeg", false)));
        assert_eq!(media_mime(Path::new("/tmp/a.wav")), Some(("audio/wav", false)));
        assert_eq!(media_mime(Path::new("/tmp/a.html")), None);
        assert_eq!(media_mime(Path::new("/tmp/a.png")), None);
        assert_eq!(media_mime(Path::new("/tmp/a.pdf")), None);
    }

    #[test]
    fn range_parsing() {
        assert_eq!(parse_range("bytes=0-99", 1000), Some((0, 99)));
        assert_eq!(parse_range("bytes=50-", 100), Some((50, 99)));
        assert_eq!(parse_range("bytes=-20", 100), Some((80, 99)));
        assert_eq!(parse_range("bytes=0-99999", 100), Some((0, 99)));
        assert_eq!(parse_range("bytes=500-600", 100), None);
        assert_eq!(parse_range("bytes=20-10", 100), None);
        assert_eq!(parse_range("bytes=0-1", 0), None);
    }

    #[test]
    fn serve_and_range_fetch() {
        let dir = std::env::temp_dir().join(format!("lite-lm-test-{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let file_path = dir.join("sample clip.mp4");
        let payload: Vec<u8> = (0u8..64).collect();
        std::fs::write(&file_path, &payload).unwrap();

        let orig_uri = gtk4::gio::File::for_path(&file_path).uri().to_string();
        let view_url = maybe_serve_file_uri(&orig_uri).expect("should serve mp4");
        assert!(view_url.starts_with("http://127.0.0.1:"));
        assert_eq!(display_uri(&view_url).as_deref(), Some(orig_uri.as_str()));

        let port: u16 = view_url
            .strip_prefix("http://127.0.0.1:")
            .unwrap()
            .split('/')
            .next()
            .unwrap()
            .parse()
            .unwrap();
        let token = view_url.rsplit('/').next().unwrap();

        let http_get = |req: &str| -> String {
            let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
            s.write_all(req.as_bytes()).unwrap();
            let mut out = Vec::new();
            s.read_to_end(&mut out).unwrap();
            String::from_utf8_lossy(&out).into_owned()
        };

        let view_resp = http_get(&format!("GET /view/{token} HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n"));
        assert!(view_resp.starts_with("HTTP/1.1 200 OK"), "{view_resp}");
        assert!(view_resp.contains("<video"), "{view_resp}");

        let mut s = TcpStream::connect(("127.0.0.1", port)).unwrap();
        s.write_all(
            format!("GET /raw/{token} HTTP/1.1\r\nHost: 127.0.0.1\r\nRange: bytes=0-15\r\n\r\n")
                .as_bytes(),
        )
        .unwrap();
        let mut raw = Vec::new();
        s.read_to_end(&mut raw).unwrap();
        let split = raw.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        let headers = String::from_utf8_lossy(&raw[..split]);
        let body = &raw[split + 4..];
        assert!(headers.starts_with("HTTP/1.1 206 Partial Content"), "{headers}");
        assert!(headers.contains("Content-Range: bytes 0-15/64"), "{headers}");
        assert_eq!(body, &payload[..16]);

        let miss = http_get("GET /raw/doesnotexist HTTP/1.1\r\nHost: 127.0.0.1\r\n\r\n");
        assert!(miss.starts_with("HTTP/1.1 404 Not Found"), "{miss}");

        let _ = std::fs::remove_dir_all(&dir);
    }
}
