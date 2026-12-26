//! `litectl crawl URL... [--follow 'PATTERN'] [--max N] [--jobs K] [--out FILE.jsonl]`: many
//! pages in one command, one JSON record a page. Part of litectl.
//!
//! - Each page is fetched with no web page process where its HTML holds its words (lite's
//!   `fetch --crawl`, K at a time); one that a script builds is read in a lean tab. At most
//!   two tabs, each used again and again, a site's pages in the same tab where possible, so
//!   WebKit keeps one page process for them.
//! - robots.txt is obeyed (the rules for every robot, or for `lite`), its Crawl-delay too,
//!   and a site is asked for at most --rate pages a second (2).
//! - `--follow` takes links on the same sites as the addresses given, never others.
//! - Sites a person has signed in to for agents (signed.rs) are never crawled.

use serde_json::{json, Value};
use std::collections::{HashMap, HashSet, VecDeque};
use std::io::{BufRead, BufReader, Write};
use std::os::unix::net::UnixStream;
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const USAGE: &str = "litectl crawl https://example.org --follow '/docs/' --max 20 --out pages.jsonl # also --jobs K, --rate N, --tabs, --data 'li.item', --field 'name=h3'";
/// Characters of a page's text shown when there is no --out file.
const SHOW: usize = 400;

/// One request to lite in session `session`.
fn ask(sock: &PathBuf, session: &str, cmd: &str, args: &[String]) -> Value {
    let no = || json!({"ok":false,"error":"no answer from lite"});
    let t0 = Instant::now();
    loop {
        let Ok(mut s) = UnixStream::connect(sock) else { return no() };
        let _ = s.set_read_timeout(Some(Duration::from_secs(45)));
        let line = json!({"cmd":cmd,"args":args,"session":session,"client":format!("crawl-{}-{session}", std::process::id())});
        if writeln!(s, "{line}").is_err() {
            return no();
        }
        let mut reply = String::new();
        let _ = BufReader::new(&s).read_line(&mut reply);
        let v: Value = serde_json::from_str(reply.trim()).unwrap_or_else(|_| no());
        if t0.elapsed() > Duration::from_secs(15) || !v["error"].as_str().unwrap_or("").contains("is still loading its page") {
            return v;
        }
        std::thread::sleep(Duration::from_millis(150));
    }
}

fn host(u: &str) -> &str {
    u.split("://").nth(1).unwrap_or("").split(['/', '?', '#']).next().unwrap_or("")
}

/// The site of an address: "www.a.example.co.uk" -> "example.co.uk".
fn site(u: &str) -> String {
    let h = host(u).split(':').next().unwrap_or("").to_ascii_lowercase();
    let p: Vec<&str> = h.split('.').collect();
    if p.len() < 3 || p.iter().all(|x| x.chars().all(|c| c.is_ascii_digit())) {
        return h;
    }
    let two = p[p.len() - 1].len() == 2 && ["co", "org", "gov", "ac", "com", "net", "edu", "nhs", "ltd", "plc", "me"].contains(&p[p.len() - 2]);
    p[p.len() - if two { 3 } else { 2 }..].join(".")
}

/// `*` in `pat` stands for anything; with `whole` it must match from the start (and to the
/// end if it closes with `$`), else anywhere.
fn matches(pat: &str, s: &str, whole: bool) -> bool {
    let (pat, end) = match pat.strip_suffix('$') { Some(p) if whole => (p, true), _ => (pat, false) };
    let parts: Vec<&str> = pat.split('*').collect();
    let mut at = 0;
    for (i, p) in parts.iter().enumerate() {
        if i == 0 && whole {
            if !s.starts_with(p) {
                return false;
            }
            at = p.len();
        } else if end && i == parts.len() - 1 {
            return s.len() >= at + p.len() && s.ends_with(p);
        } else {
            match s[at..].find(p) {
                Some(k) => at += k + p.len(),
                None => return false,
            }
        }
    }
    !end || at == s.len()
}

#[derive(Default, Clone, Debug)]
pub struct Robots {
    /// (allow?, path pattern)
    rules: Vec<(bool, String)>,
    delay: f64,
    /// The site did not give its rules (it is down): nothing is read there.
    shut: bool,
}

impl Robots {
    fn parse(t: &str) -> Robots {
        let (mut any, mut own) = (Robots::default(), None::<Robots>);
        let (mut star, mut me, mut in_rules) = (false, false, true);
        for l in t.trim_start_matches('\u{feff}').lines() {
            let Some((k, v)) = l.split('#').next().unwrap_or("").split_once(':') else { continue };
            let (k, v) = (k.trim().to_ascii_lowercase(), v.trim());
            if k == "user-agent" {
                if in_rules {
                    (star, me, in_rules) = (false, false, false);
                }
                star |= v == "*";
                me |= v.eq_ignore_ascii_case("lite");
                if me {
                    own.get_or_insert_with(Robots::default);
                }
                continue;
            }
            if !matches!(k.as_str(), "allow" | "disallow" | "crawl-delay") {
                continue;
            }
            in_rules = true;
            let mut put = |r: &mut Robots| match k.as_str() {
                "crawl-delay" => r.delay = v.parse::<f64>().unwrap_or(0.0).clamp(0.0, 60.0),
                // "Disallow:" with nothing after it allows everything.
                _ if v.is_empty() => {}
                _ => r.rules.push((k == "allow", v.to_string())),
            };
            if star {
                put(&mut any);
            }
            if let Some(o) = own.as_mut().filter(|_| me) {
                put(o);
            }
        }
        own.unwrap_or(any)
    }
    /// The longest rule that fits decides; allow wins a tie.
    fn allows(&self, u: &str) -> bool {
        let rest = u.split("://").nth(1).unwrap_or("");
        let path = rest.find(['/', '?']).map(|i| &rest[i..]).unwrap_or("/");
        !self.shut && self.rules.iter().filter(|(_, p)| matches(p, path, true)).max_by_key(|(a, p)| (p.len(), *a)).map(|(a, _)| *a).unwrap_or(true)
    }
}

#[derive(Default)]
struct State {
    queue: VecDeque<String>,
    /// Pages for a tab: (address, why).
    tabs: VecDeque<(String, String)>,
    seen: HashSet<String>,
    /// When a site may be asked again.
    next: HashMap<String, Instant>,
    robots: HashMap<String, Arc<Robots>>,
    /// Pages being read now, and records given.
    busy: usize,
    done: usize,
    count: HashMap<String, usize>,
    out: Option<std::fs::File>,
}

struct Job {
    sock: PathBuf,
    session: String,
    follow: Option<String>,
    sites: HashSet<String>,
    max: usize,
    rate: f64,
    data: Option<Vec<String>>,
    code: String,
    st: Mutex<State>,
    wake: Condvar,
}

impl Job {
    /// Wait for this site's turn, and take it.
    fn turn(&self, u: &str, delay: f64) {
        let gap = Duration::from_secs_f64((1.0 / self.rate).max(delay));
        let at = {
            let mut s = self.st.lock().unwrap();
            let now = Instant::now();
            let e = s.next.entry(site(u)).or_insert(now);
            let at = (*e).max(now);
            *e = at + gap;
            at
        };
        std::thread::sleep(at.saturating_duration_since(Instant::now()));
    }

    fn rules(&self, u: &str) -> Arc<Robots> {
        let origin = format!("{}://{}", u.split("://").next().unwrap_or("https"), host(u));
        if let Some(r) = self.st.lock().unwrap().robots.get(&origin) {
            return r.clone();
        }
        let v = ask(&self.sock, &self.session, "fetch", &[format!("{origin}/robots.txt"), "--raw".into()]);
        // No such file: no rules. No answer, or the site is broken: keep out.
        let r = Arc::new(match v["status"].as_u64().unwrap_or(0) {
            200 => Robots::parse(v["text"].as_str().unwrap_or("")),
            300..=499 => Robots::default(),
            _ => Robots { shut: true, ..Default::default() },
        });
        self.st.lock().unwrap().robots.entry(origin).or_insert(r).clone()
    }

    fn record(&self, u: &str, mut v: Value, t0: Instant) {
        let links: Vec<String> = v["links"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().map(String::from)).collect()).unwrap_or_default();
        let end = v["url"].as_str().unwrap_or(u).to_string();
        let mut rec = json!({"url":u});
        if end.trim_end_matches('/') != u.trim_end_matches('/') {
            rec["led_to"] = end.clone().into();
        }
        for k in ["title", "text", "data", "data_error", "links", "mode", "because", "error"] {
            if v.get(k).is_some() {
                rec[k] = v[k].take();
            }
        }
        rec["ms"] = (t0.elapsed().as_millis() as u64).into();
        let mut s = self.st.lock().unwrap();
        s.seen.insert(end);
        if let Some(p) = &self.follow {
            for l in links.iter().filter(|l| self.sites.contains(&site(l)) && matches(p, l, false)) {
                if s.seen.len() < self.max * 50 && s.seen.insert(l.clone()) {
                    s.queue.push_back(l.clone());
                }
            }
        }
        s.busy -= 1;
        s.done += 1;
        let how = if rec.get("error").is_some() { "failed".to_string() } else { rec["mode"].as_str().unwrap_or("").split([',', ' ']).next().unwrap_or("").to_string() };
        *s.count.entry(how).or_default() += 1;
        match &mut s.out {
            Some(f) => {
                let _ = writeln!(f, "{rec}");
            }
            None => {
                rec["links"] = links.len().into();
                if let Some(t) = rec["text"].as_str().map(String::from) {
                    rec["characters"] = t.chars().count().into();
                    rec["text"] = t.chars().take(SHOW).collect::<String>().into();
                }
                println!("{}", super::no_controls(&rec.to_string()).replace(&self.code, ""));
            }
        }
        drop(s);
        self.wake.notify_all();
    }

    /// The next page for a fetching thread. None: all is done.
    fn next(&self) -> Option<String> {
        let mut s = self.st.lock().unwrap();
        loop {
            if s.done + s.busy + s.tabs.len() < self.max {
                // First a page whose site may be asked at once; else the first there is.
                let now = Instant::now();
                let i = (0..s.queue.len().min(200)).find(|i| s.next.get(&site(&s.queue[*i])).map(|t| *t <= now).unwrap_or(true));
                if let Some(u) = i.and_then(|i| s.queue.remove(i)) {
                    s.busy += 1;
                    return Some(u);
                }
            }
            if s.busy == 0 && s.tabs.is_empty() && (s.queue.is_empty() || s.done >= self.max) {
                self.wake.notify_all();
                return None;
            }
            s = self.wake.wait_timeout(s, Duration::from_millis(50)).unwrap().0;
        }
    }

    fn fetcher(&self, tabs_only: bool) {
        while let Some(u) = self.next() {
            let t0 = Instant::now();
            // Never a signed-in site, not even to ask for its rules.
            let c = ask(&self.sock, &self.session, "fetch", &[u.clone(), "--check".into()]);
            if c["ok"] != true {
                self.record(&u, json!({"error":c["error"]}), t0);
                continue;
            }
            let rules = self.rules(&u);
            if !rules.allows(&u) {
                self.record(&u, json!({"error":if rules.shut { "the site's robots.txt could not be read, so it was left alone" } else { "robots.txt asks robots not to read this page" }}), t0);
                continue;
            }
            let why = if self.data.is_some() {
                "--data reads elements".to_string()
            } else if tabs_only {
                "--tabs".to_string()
            } else {
                self.turn(&u, rules.delay);
                let v = ask(&self.sock, &self.session, "fetch", &[u.clone(), "--crawl".into()]);
                let end = v["url"].as_str().unwrap_or(&u).to_string();
                if v["ok"] == true && host(&end) != host(&u) && !self.rules(&end).allows(&end) {
                    self.record(&u, json!({"error":"it leads to a page robots.txt asks robots not to read"}), t0);
                    continue;
                }
                if v["ok"] == true || v["end"] == true {
                    self.record(&u, v, t0);
                    continue;
                }
                v["error"].as_str().unwrap_or("").trim_start_matches("not taken from its HTML: ").to_string()
            };
            let mut s = self.st.lock().unwrap();
            s.busy -= 1;
            s.tabs.push_back((u, why));
            drop(s);
            self.wake.notify_all();
        }
    }

    /// One tab, used for page after page.
    fn tab(&self, n: usize) {
        let session = format!("{}-crawl{n}", self.session);
        let (mut last, mut used) = (String::new(), false);
        loop {
            let (u, why) = {
                let mut s = self.st.lock().unwrap();
                loop {
                    let i = s.tabs.iter().position(|(u, _)| site(u) == last).unwrap_or(0);
                    if let Some(x) = s.tabs.remove(i) {
                        s.busy += 1;
                        break x;
                    }
                    if s.busy == 0 && (s.queue.is_empty() || s.done >= self.max) {
                        drop(s);
                        if used {
                            ask(&self.sock, &session, "session", &["end".into()]);
                        }
                        return;
                    }
                    s = self.wake.wait_timeout(s, Duration::from_millis(50)).unwrap().0;
                }
            };
            last = site(&u);
            used = true;
            let t0 = Instant::now();
            self.turn(&u, self.rules(&u).delay);
            let o = ask(&self.sock, &session, "go", &[u.clone()]);
            let mut v = if o["ok"] == true { ask(&self.sock, &session, "crawlpage", &[]) } else { o };
            if v["ok"] == true {
                let end = v["url"].as_str().unwrap_or("").to_string();
                if v["mode"].as_str().unwrap_or("").starts_with("stopped") {
                    v = json!({"error":"a bot check: lite does not try to pass one"});
                } else if host(&end) != host(&u) && !self.rules(&end).allows(&end) {
                    v = json!({"error":"it leads to a page robots.txt asks robots not to read"});
                } else {
                    if v["mode"].as_str().unwrap_or("").is_empty() {
                        v["mode"] = "full".into();
                    }
                    v["because"] = why.into();
                    if let Some(d) = &self.data {
                        let r = ask(&self.sock, &session, "data", d);
                        v.as_object_mut().map(|o| o.remove("text"));
                        if r["ok"] == true {
                            let rows: Vec<Value> = r["data"].as_array().map(|l| l.iter().filter_map(|x| x.as_str().and_then(|x| serde_json::from_str(x).ok())).collect()).unwrap_or_default();
                            v["data"] = rows.into();
                        } else {
                            v["data_error"] = r["error"].clone();
                        }
                    }
                }
            } else {
                v = json!({"error":v["error"].as_str().unwrap_or("the page could not be read")});
            }
            self.record(&u, v, t0);
        }
    }
}

pub fn run(sock: &PathBuf, args: &[String]) -> ! {
    let bad = |e: String| -> ! {
        println!("error: {e}; nothing was read\nnext: {USAGE}");
        std::process::exit(1)
    };
    let (mut urls, mut follow, mut max, mut jobs, mut rate, mut out, mut tabs_only, mut row, mut fields) = (vec![], None, 50usize, 6usize, 2.0f64, None, false, None, vec![]);
    let mut k = 0;
    while k < args.len() {
        let a = args[k].as_str();
        if a == "--tabs" {
            tabs_only = true;
            k += 1;
            continue;
        }
        if a.starts_with("--") {
            let Some(v) = args.get(k + 1) else { bad(format!("{a} needs a value")) };
            let num = |lo: f64, hi: f64| v.parse::<f64>().ok().filter(|n| *n >= lo && *n <= hi).unwrap_or_else(|| bad(format!("{a} takes a number from {lo} to {hi}")));
            match a {
                "--follow" => follow = Some(v.clone()),
                "--max" => max = num(1.0, 5000.0) as usize,
                "--jobs" => jobs = num(1.0, 16.0) as usize,
                "--rate" => rate = num(0.01, 20.0),
                "--out" => out = Some(v.clone()),
                "--data" => row = Some(v.clone()),
                "--field" => fields.push(v.clone()),
                _ => bad(format!("crawl has no option {}", super::no_controls(a))),
            }
            k += 2;
        } else {
            // The site's name alone will do.
            let u = if a.contains("://") { a.to_string() } else { format!("https://{a}") };
            if !(u.starts_with("http://") || u.starts_with("https://")) || !host(&u).contains(['.', ':']) || u.contains(char::is_whitespace) {
                bad(format!("{} is not a web address", super::no_controls(a)));
            }
            urls.push(u.split('#').next().unwrap_or("").to_string());
            k += 1;
        }
    }
    if urls.is_empty() {
        bad("crawl needs an address".into());
    }
    if !fields.is_empty() && row.is_none() {
        bad("--field goes with --data 'ROW SELECTOR'".into());
    }
    let file = out.as_ref().map(|p| {
        if p.split('/').any(|c| c.starts_with('.') && c != "." && c != "..") {
            bad("--out may not be in a hidden folder or be a hidden file".into());
        }
        std::fs::OpenOptions::new().write(true).create_new(true).open(p).unwrap_or_else(|e| bad(format!("--out: {}", if e.kind() == std::io::ErrorKind::AlreadyExists { "that file is there already; give a new name".into() } else { e.to_string() })))
    });
    let session = std::env::var("LITE_SESSION").ok().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).unwrap_or_else(|| "crawl".into());
    let mut st = State { out: file, ..Default::default() };
    for u in &urls {
        if st.seen.insert(u.clone()) {
            st.queue.push_back(u.clone());
        }
    }
    let given = st.queue.len();
    let code = super::end_code();
    let job = Job {
        sock: sock.clone(), session, follow, sites: urls.iter().map(|u| site(u)).collect(), max, rate, code: code.clone(),
        data: row.map(|r| std::iter::once(r).chain(fields).chain(["--limit".to_string(), "40000".to_string()]).collect()),
        st: Mutex::new(st), wake: Condvar::new(),
    };
    if out.is_none() {
        println!("{}", super::page_mark(&code));
    }
    let t0 = Instant::now();
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| job.fetcher(tabs_only));
        }
        for n in 1..=2 {
            let j = &job;
            s.spawn(move || j.tab(n));
        }
    });
    let s = job.st.lock().unwrap();
    if out.is_none() {
        println!("--- end {code}");
    }
    let secs = t0.elapsed().as_secs_f64();
    let mut how: Vec<String> = s.count.iter().map(|(k, n)| format!("{n} {k}")).collect();
    how.sort();
    println!("did: {} page(s) in {secs:.1} s, {:.1} a second ({})", s.done, s.done as f64 / secs.max(0.001), how.join(", "));
    if !s.queue.is_empty() {
        println!("left: {} address(es) not read: --max {max} was reached", s.queue.len());
    }
    match &out {
        Some(p) => println!("out: {p}"),
        None => println!("note: each text is cut to {SHOW} characters here; --out FILE.jsonl keeps it all, with the links"),
    }
    std::process::exit(if s.count.get("failed").copied().unwrap_or(0) == s.done && given > 0 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn robots_rules() {
        let r = Robots::parse("User-agent: other\nDisallow: /\n\nUser-agent: a\nUser-agent: *\nDisallow: /private\nAllow: /private/open\nDisallow: /*.pdf$\nDisallow:\nCrawl-delay: 3 # s\nSitemap: https://x\n");
        for (p, y) in [("/", true), ("/private/x", false), ("/private/open/1", true), ("/a.pdf", false), ("/a.pdf?x", true), ("", true)] {
            assert_eq!(r.allows(&format!("https://e.org{p}")), y, "{p}");
        }
        assert_eq!(r.delay, 3.0);
        assert!(!Robots::parse("User-agent: *\nAllow: /\nUser-agent: Lite\nDisallow: /").allows("https://e.org/x"), "its own rules come first");
        assert!(Robots::parse("").allows("https://e.org/x") && !Robots { shut: true, ..Default::default() }.allows("https://e.org/x"));
    }
    #[test]
    fn sites_and_patterns() {
        assert_eq!((site("https://www.a.example.co.uk/x").as_str(), site("http://127.0.0.1:80/").as_str(), site("https://docs.python.org").as_str()), ("example.co.uk", "127.0.0.1", "python.org"));
        assert!(matches("/docs/*.html", "https://e.org/docs/a.html?x", false) && !matches("/docs/", "https://e.org/doc", false));
    }
}
