//! Round 3: script mode per site - Full, Light or No scripts.
//!
//!   Full       - the page runs every script (the default for every new site).
//!   Light      - scripts from other sites are blocked, with exceptions: the site's own
//!                other addresses (GitHub loads its scripts from githubassets.com),
//!                sign-in, payment and human-check services. Known trackers stay
//!                blocked even when an exception would let them through.
//!   No scripts - the page's own JavaScript is off (lite's agent script still works).
//!
//! The choice is saved per site (see `tabs::site`) in `<profile>/site-modes.json`,
//! readable by the owner only. Light is one WebKit content filter for every site: rule
//! 1 blocks third-party scripts, then "ignore-previous-rules" rules let the exceptions
//! through (per site with `if-top-url`), and the last rules block trackers again.
//!
//! A site's own other addresses come from three places: a short table written by hand
//! below, script hosts the site loaded while on Full ("learned", saved in
//! `<profile>/script-hosts.json`, owner-only) and, for tests only, LITE_OWN_HOSTS
//! ("site=host,host;site=host"). A host is learned only if it looks like the site's
//! own: its name shares the start of the site's name (github -> githubassets, bbc ->
//! bbci). (Round 3 also took a host that served more than half of the page's scripts
//! from other sites; round 4 dropped that, LITE_OWN_RULE=majority brings it back.) It
//! is dropped if it is a tracker or was also seen on another site (a shared library
//! host is not "the site's own"). A short list of shared library hosts
//! (ajax.googleapis.com) is allowed on every site in Light.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    Full,
    Light,
    NoScripts,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Mode::Full => "full",
            Mode::Light => "light",
            Mode::NoScripts => "noscripts",
        }
    }
    /// Words a person or an agent may type.
    pub fn parse(s: &str) -> Option<Mode> {
        match s.to_ascii_lowercase().replace(['-', '_', ' '], "").as_str() {
            "full" => Some(Mode::Full),
            "light" => Some(Mode::Light),
            "noscripts" | "noscript" | "nojs" | "off" => Some(Mode::NoScripts),
            _ => None,
        }
    }
    /// Position in the window's switch.
    pub fn index(self) -> u32 {
        match self {
            Mode::Full => 0,
            Mode::Light => 1,
            Mode::NoScripts => 2,
        }
    }
    pub fn from_index(i: u32) -> Mode {
        match i {
            1 => Mode::Light,
            2 => Mode::NoScripts,
            _ => Mode::Full,
        }
    }
}

/// Hand-written table: a site and the other sites it loads its own scripts from.
const OWN: &[(&str, &[&str])] = &[
    ("github.com", &["githubassets.com", "githubusercontent.com"]),
    ("bbc.co.uk", &["bbci.co.uk", "bbc.com"]),
    ("bbc.com", &["bbci.co.uk", "bbc.co.uk"]),
    ("theguardian.com", &["guim.co.uk", "guardianapps.co.uk"]),
    ("stackoverflow.com", &["sstatic.net", "stackexchange.com"]),
    ("serverfault.com", &["sstatic.net", "stackexchange.com"]),
    ("superuser.com", &["sstatic.net", "stackexchange.com"]),
    ("youtube.com", &["ytimg.com", "googlevideo.com", "gstatic.com", "google.com", "youtube-nocookie.com", "ggpht.com", "googleapis.com"]),
    ("google.com", &["gstatic.com", "googleapis.com", "googleusercontent.com"]),
    ("google.co.uk", &["gstatic.com", "googleapis.com", "google.com"]),
    ("amazon.co.uk", &["media-amazon.com", "ssl-images-amazon.com", "amazon.com"]),
    ("amazon.com", &["media-amazon.com", "ssl-images-amazon.com"]),
    ("imdb.com", &["media-amazon.com", "ssl-images-amazon.com"]),
    ("wikipedia.org", &["wikimedia.org"]),
    ("wiktionary.org", &["wikimedia.org"]),
    ("x.com", &["twimg.com"]),
    ("twitter.com", &["twimg.com"]),
    ("facebook.com", &["fbcdn.net"]),
    ("instagram.com", &["cdninstagram.com", "fbcdn.net"]),
    ("reddit.com", &["redditstatic.com", "redditmedia.com", "redd.it"]),
    ("nytimes.com", &["nyt.com"]),
    ("ebay.co.uk", &["ebaystatic.com", "ebayimg.com"]),
    ("ebay.com", &["ebaystatic.com", "ebayimg.com"]),
    ("apple.com", &["cdn-apple.com"]),
    ("linkedin.com", &["licdn.com"]),
    ("netflix.com", &["nflxext.com", "nflximg.net"]),
    ("spotify.com", &["scdn.co", "spotifycdn.com"]),
    ("yahoo.com", &["yimg.com"]),
    ("microsoft.com", &["s-microsoft.com", "microsoft.net"]),
];

/// Allowed on every site in Light: sign-in, payment and human-check services. Entries
/// are a host ("accounts.google.com"), a whole site ("*hcaptcha.com") or a host with a
/// path ("www.google.com/recaptcha/").
const ALWAYS: &[&str] = &[
    "accounts.google.com", "www.google.com/recaptcha/", "www.gstatic.com/recaptcha/", "*recaptcha.net",
    "*hcaptcha.com", "challenges.cloudflare.com", "js.stripe.com", "m.stripe.network", "www.paypal.com",
    "*paypalobjects.com", "pay.google.com", "appleid.cdn-apple.com", "idmsa.apple.com",
    "login.microsoftonline.com", "aadcdn.msauth.net", "aadcdn.msftauth.net", "*captcha-delivery.com",
    "*arkoselabs.com", "*funcaptcha.com", "*px-cdn.net", "*px-cloud.net", "*perimeterx.net", "cdn.auth0.com",
    "*awswaf.com",
];

/// Round 4 (#95): shared script-library hosts many sites load their libraries from
/// (jQuery and the like). Allowed on every site in Light, like ALWAYS.
const LIBRARY_HOSTS: &[&str] = &["ajax.googleapis.com"];

/// Hosting names shared by many unrelated owners: for these, a learned host is kept as
/// the full host name ("d1abc.cloudfront.net"), never the whole name.
const SHARED_HOSTING: &[&str] = &[
    "cloudfront.net", "amazonaws.com", "azureedge.net", "azurewebsites.net", "akamaized.net",
    "akamaihd.net", "fastly.net", "b-cdn.net", "netlify.app", "vercel.app", "herokuapp.com",
    "github.io", "appspot.com", "web.app", "firebaseapp.com", "pages.dev", "workers.dev", "r2.dev",
];

/// Advert and measuring hosts: blocked in every tab when another site's page calls them, and
/// again in Light even when an exception matched. lite's own list; no published one was copied.
///
/// How it was made, 26 December 2026: 104 public sites (news, shops, reference, blogs, video,
/// government) were opened in a person's tabs with nothing blocked and no cookie banner
/// answered, and the outside hosts each page called were written down. A host called from
/// pages of 4 or more sites was a candidate (sites were told apart by name, so a few share an
/// owner: zdbb.net was called only by one publisher's), unless it is something a reader needs:
/// a consent tool, fonts and libraries, video and pictures, comments, sign-in, payment, a
/// human check, or a name many owners share. All candidates were then blocked together and
/// 40 of the sites read again beside a reading with nothing blocked; a candidate stayed only
/// if the words and controls shown were the same but for adverts, news that had moved on, and
/// (on 5 sites) the cookie question, which a blocked tag manager loads. Most often called first.
const TRACKERS: &[&str] = &[
    "*googletagmanager.com", "*google-analytics.com", "*doubleclick.net", "*googlesyndication.com",
    "*amazon-adsystem.com", "*scorecardresearch.com", "*doubleverify.com", "*cloudflareinsights.com",
    "*chartbeat.net", "*dotmetrics.net", "*chartbeat.com", "*parsely.com", "*rapidedge.io", "*dv.tech",
    "*adobedtm.com", "*permutive.app", "*taboola.com", "*ay.delivery", "*cxense.com", "*nr-data.net",
    "*html-load.com", "*fastclick.net", "*crwdcntrl.net", "*go-mpulse.net", "*optimizely.com", "*mrf.io",
    "*amplitude.com", "*webcontentassessor.com", "*demdex.net", "*rubiconproject.com",
    "*googletagservices.com", "*newrelic.com", "*id5-sync.com", "stats.wp.com", "*2mdn.net",
    "*analytics.google.com", "*criteo.com", "*confiant-integrations.net", "*casalemedia.com",
    "*adtrafficquality.google", "*dns-finder.com", "*ad-delivery.net", "*btloader.com", "*adsrvr.org",
    "*zdbb.net", "*media.net", "*sail-horizon.com", "*sail-personalize.com", "*tiqcdn.com", "*dwin1.com",
    "*bat.bing.com", "*bat.bing.net",
];

/// Written by hand before the survey, and called from fewer than 4 of its sites (many wait for
/// a "yes" to cookies, which the survey never gave).
const TRACKERS_BEFORE: &[&str] = &[
    "*googleadservices.com", "adservice.google.com", "*adsafeprotected.com", "*outbrain.com", "*criteo.net",
    "*quantserve.com", "*quantcount.com", "*hotjar.com", "connect.facebook.net", "*adnxs.com",
    "*pubmatic.com", "*moatads.com", "cdn.segment.com", "*permutive.com", "*imrworldwide.com", "*omtrdc.net",
    "*krxd.net", "*bluekai.com", "*openx.net", "*indexww.com", "*teads.tv", "*mathtag.com", "*ensighten.com",
    "*clarity.ms", "static.ads-twitter.com", "snap.licdn.com", "analytics.tiktok.com",
];

/// fix2: the tracker list plus, for tests only, hosts named in LITE_BLOCK_TEST_HOSTS
/// (comma-separated; a local stand-in for an ad host).
fn tracker_entries() -> Vec<String> {
    let mut v: Vec<String> = TRACKERS.iter().chain(TRACKERS_BEFORE).map(|s| s.to_string()).collect();
    if let Ok(x) = std::env::var("LITE_BLOCK_TEST_HOSTS") {
        v.extend(x.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()));
    }
    v
}

/// fix2 (bug 4): is `url` on a tracker host (and not on an always-allowed one)? Used so
/// a frame from such a host is never read to the agent, even if it loaded (the filter
/// was not ready yet, or LITE_FRAME_BLOCK=off).
pub fn tracker_url(url: &str) -> bool {
    let rest = match url.split_once("://") {
        Some((sch, r)) if sch == "http" || sch == "https" => r,
        _ => return false,
    };
    let hostport = rest.split(['/', '?', '#']).next().unwrap_or("");
    let host = hostport.rsplit('@').next().unwrap_or("").split(':').next().unwrap_or("").to_lowercase();
    let hit = |e: &str| match e.strip_prefix('*') {
        Some(site) => host == site || host.ends_with(&format!(".{site}")),
        None => !e.contains('/') && host == e,
    };
    let always = ALWAYS.iter().any(|a| hit(a));
    !always && tracker_entries().iter().any(|t| hit(t))
}

/// Regex-safe text for a WebKit content-filter pattern (dots and the like escaped).
fn esc(s: &str) -> String {
    let mut o = String::new();
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' || c == '/' {
            o.push(c);
        } else {
            o.push('\\');
            o.push(c);
        }
    }
    o
}

/// url-filter pattern for one ALWAYS/TRACKERS entry, or for a site (`whole` true).
fn host_pattern(entry: &str) -> String {
    if let Some(site) = entry.strip_prefix('*') {
        format!("^https?://([^/]*\\.)?{}[:/]", esc(site))
    } else if let Some((host, path)) = entry.split_once('/') {
        format!("^https?://{}/{}", esc(host), esc(path))
    } else {
        format!("^https?://{}[:/]", esc(entry))
    }
}

fn site_pattern(site: &str) -> String {
    host_pattern(&format!("*{site}"))
}

/// Do two sites' names start the same way (at least 3 letters of the shorter main
/// label)? github.com / githubassets.com yes, bbc.co.uk / bbci.co.uk yes.
pub fn names_match(a: &str, b: &str) -> bool {
    let main = |s: &str| s.split('.').next().unwrap_or("").to_string();
    let (x, y) = (main(a), main(b));
    let n = x.len().min(y.len());
    n >= 3 && x.is_ascii() && y.is_ascii() && x[..n] == y[..n]
}

/// Is a script host (given as its site) a tracker? Only whole-site entries count here.
pub fn is_tracker_site(site: &str) -> bool {
    TRACKERS.iter().chain(TRACKERS_BEFORE).any(|t| t.strip_prefix('*') == Some(site))
}

/// Owner-only write: to a temporary file in the same folder, then renamed into place.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    if let Some(d) = path.parent() {
        std::fs::create_dir_all(d)?;
    }
    let tmp = path.with_extension("tmp");
    let mut f = std::fs::OpenOptions::new().write(true).create(true).truncate(true).mode(0o600).open(&tmp)?;
    f.write_all(text.as_bytes())?;
    f.sync_all()?;
    std::fs::rename(&tmp, path)
}

pub struct Modes {
    /// Off with LITE_MODES=off: every site is Full whatever was saved.
    pub on: bool,
    file: Option<PathBuf>,
    hosts_file: Option<PathBuf>,
    sites: BTreeMap<String, Mode>,
    /// Script host's site -> page sites it was seen on while they were on Full (at most 2 kept).
    seen: BTreeMap<String, BTreeSet<String>>,
    /// LITE_OWN_HOSTS (tests): site -> extra own hosts' sites.
    extra: BTreeMap<String, Vec<String>>,
    /// Round 4 (#95): a learned host counts only if its name matches the site's, and a
    /// lone host serving most of a page's outside scripts is no longer learned.
    /// LITE_OWN_RULE=majority brings back the round 3 rule (and old learned entries).
    names_only: bool,
    /// Block trackers in a person's own tabs too ("Block trackers" in the window's Full /
    /// Light menu; `<profile>/block-trackers.json`). Off until a person ticks it.
    pub block: bool,
    block_file: Option<PathBuf>,
}

/// How much of the tracker list is refused in a tab.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Block {
    /// Every request to those hosts.
    Full,
    /// Frames from them only (LITE_TRACKERS=off, and a person's tab as it comes).
    Frames,
    /// Nothing: loaded again without blocking after the page ran out of memory with it.
    Nothing,
}

impl Modes {
    /// Load from the profile folder (`None` for an ephemeral profile: nothing is saved).
    pub fn load(profile: Option<&Path>) -> Modes {
        let file = profile.map(|p| p.join("site-modes.json"));
        let hosts_file = profile.map(|p| p.join("script-hosts.json"));
        let read = |p: &Option<PathBuf>| -> serde_json::Value {
            p.as_ref()
                .and_then(|p| std::fs::read_to_string(p).ok())
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default()
        };
        let mut sites = BTreeMap::new();
        if let Some(o) = read(&file)["sites"].as_object() {
            for (k, v) in o {
                if let Some(m) = v.as_str().and_then(Mode::parse) {
                    sites.insert(k.to_lowercase(), m);
                }
            }
        }
        let mut seen: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        if let Some(o) = read(&hosts_file)["script_hosts"].as_object() {
            for (k, v) in o {
                let set: BTreeSet<String> = v.as_array().into_iter().flatten().filter_map(|x| x.as_str().map(String::from)).collect();
                seen.insert(k.clone(), set);
            }
        }
        let mut extra: BTreeMap<String, Vec<String>> = BTreeMap::new();
        if let Ok(e) = std::env::var("LITE_OWN_HOSTS") {
            for part in e.split(';') {
                if let Some((s, hs)) = part.split_once('=') {
                    extra.entry(s.trim().to_lowercase()).or_default().extend(hs.split(',').map(|h| h.trim().to_lowercase()).filter(|h| !h.is_empty()));
                }
            }
        }
        let names_only = std::env::var("LITE_OWN_RULE").as_deref() != Ok("majority");
        let block_file = profile.map(|p| p.join("block-trackers.json"));
        let block = read(&block_file)["on"] == true;
        Modes { on: true, file, hosts_file, sites, seen, extra, names_only, block, block_file }
    }

    /// A person ticked or unticked "Block trackers"; kept for the next start.
    pub fn set_block(&mut self, on: bool) -> std::io::Result<()> {
        self.block = on;
        match &self.block_file {
            Some(f) => write_private(f, &serde_json::json!({"version": 1, "on": on}).to_string()),
            None => Ok(()),
        }
    }

    /// The mode for a page address. Only web pages have modes; everything else is Full.
    pub fn for_uri(&self, uri: &str) -> Mode {
        let l = uri.to_ascii_lowercase();
        if !self.on || !(l.starts_with("http://") || l.starts_with("https://")) {
            return Mode::Full;
        }
        self.sites.get(&crate::tabs::site(uri)).copied().unwrap_or(Mode::Full)
    }

    /// Remember `mode` for `site` and save. Full is stored too, so a site set back to
    /// Full stays Full.
    pub fn set(&mut self, site: &str, mode: Mode) -> std::io::Result<()> {
        self.sites.insert(site.to_lowercase(), mode);
        let Some(f) = &self.file else { return Ok(()) };
        let o: serde_json::Map<String, serde_json::Value> = self.sites.iter().map(|(k, v)| (k.clone(), v.name().into())).collect();
        write_private(f, &serde_json::json!({"version": 1, "sites": o}).to_string())
    }

    /// Script hosts loaded by `page_site` while on Full, with how many scripts each
    /// served. Returns true if anything new was recorded (the caller then builds the
    /// filter again if its text changed).
    pub fn learn(&mut self, page_site: &str, hosts: &[(String, u32)]) -> bool {
        // Count per host site, other sites only.
        let mut per: BTreeMap<String, u32> = BTreeMap::new();
        for (h, n) in hosts {
            let mut hs = crate::tabs::site(&format!("https://{h}/"));
            if SHARED_HOSTING.contains(&hs.as_str()) {
                hs = h.trim_start_matches("www.").to_string();
            }
            if !hs.is_empty() && hs != page_site {
                *per.entry(hs).or_default() += n;
            }
        }
        let total: u32 = per.values().sum();
        let mut touched = false;
        for (hs, n) in per {
            let looks_own = names_match(page_site, &hs) || (!self.names_only && n * 2 > total);
            if !looks_own || is_tracker_site(&hs) || self.seen.len() > 5000 {
                continue;
            }
            let e = self.seen.entry(hs.clone()).or_default();
            if !e.contains(page_site) && e.len() < 2 {
                e.insert(page_site.to_string());
                touched = true;
            }
        }
        if !touched {
            return false;
        }
        if let Some(f) = &self.hosts_file {
            let o: serde_json::Map<String, serde_json::Value> =
                self.seen.iter().map(|(k, v)| (k.clone(), serde_json::json!(v.iter().collect::<Vec<_>>()))).collect();
            let _ = write_private(f, &serde_json::json!({"version": 1, "script_hosts": o}).to_string());
        }
        true
    }

    /// The other sites `site` may load scripts from in Light (hand table + learned +
    /// LITE_OWN_HOSTS), trackers removed.
    pub fn own_sites(&self, site: &str) -> Vec<String> {
        let mut out: BTreeSet<String> = BTreeSet::new();
        if let Some((_, hs)) = OWN.iter().find(|(s, _)| *s == site) {
            out.extend(hs.iter().map(|h| h.to_string()));
        }
        for (h, pages) in &self.seen {
            // Round 4: entries saved under the old rule that do not match by name are
            // ignored (unless LITE_OWN_RULE=majority).
            if pages.len() == 1 && pages.contains(site) && (!self.names_only || names_match(site, h)) {
                out.insert(h.clone());
            }
        }
        if let Some(x) = self.extra.get(site) {
            out.extend(x.iter().cloned());
        }
        out.retain(|h| !is_tracker_site(h) && h != site);
        out.into_iter().collect()
    }

    /// Every page site that has own hosts (hand table, learned or extra).
    fn sites_with_own(&self) -> BTreeSet<String> {
        let mut s: BTreeSet<String> = OWN.iter().map(|(s, _)| s.to_string()).collect();
        for pages in self.seen.values() {
            if pages.len() == 1 {
                s.extend(pages.iter().cloned());
            }
        }
        s.extend(self.extra.keys().cloned());
        s
    }

    /// The Light filter as WebKit content-blocker JSON (one list for all sites).
    pub fn light_json(&self) -> String {
        let script = serde_json::json!(["script"]);
        let mut rules = vec![serde_json::json!({
            "trigger": {"url-filter": ".*", "resource-type": script, "load-type": ["third-party"]},
            "action": {"type": "block"}
        })];
        let libs: &[&str] = if self.names_only { LIBRARY_HOSTS } else { &[] };
        for a in ALWAYS.iter().chain(libs.iter()) {
            rules.push(serde_json::json!({
                "trigger": {"url-filter": host_pattern(a), "resource-type": script},
                "action": {"type": "ignore-previous-rules"}
            }));
        }
        for page in self.sites_with_own() {
            let own = self.own_sites(&page);
            if own.is_empty() {
                continue;
            }
            for h in own {
                rules.push(serde_json::json!({
                    "trigger": {"url-filter": site_pattern(&h), "resource-type": script, "if-top-url": [site_pattern(&page)]},
                    "action": {"type": "ignore-previous-rules"}
                }));
            }
        }
        for t in TRACKERS.iter().chain(TRACKERS_BEFORE) {
            rules.push(serde_json::json!({
                "trigger": {"url-filter": host_pattern(t), "resource-type": script, "load-type": ["third-party"]},
                "action": {"type": "block"}
            }));
        }
        serde_json::Value::Array(rules).to_string()
    }

    /// Round 7 (LITE_TRACKERS=on): the tracker list as its own filter, for every mode
    /// and every kind of request (scripts, images, frames, beacons). Third-party only;
    /// the sign-in, payment and human-check hosts stay allowed; sites in `off` (from
    /// LITE_TRACKERS_OFF) are left alone.
    ///
    /// fix2 (bug 4): with `frames_only` (LITE_TRACKERS off, LITE_FRAME_BLOCK on, the
    /// default) the same list blocks only sub-frame documents ("document" loads that are
    /// third-party; a main page is never third-party to itself), so ad and tracker frames
    /// are never requested while every other request is left as before.
    pub fn tracker_json(off: &[String], frames_only: bool) -> String {
        let mut rules: Vec<serde_json::Value> = tracker_entries()
            .iter()
            .map(|t| {
                let mut trig = serde_json::json!({"url-filter": host_pattern(t), "load-type": ["third-party"]});
                if frames_only {
                    trig["resource-type"] = serde_json::json!(["document"]);
                }
                serde_json::json!({"trigger": trig, "action": {"type": "block"}})
            })
            .collect();
        for a in ALWAYS {
            rules.push(serde_json::json!({
                "trigger": {"url-filter": host_pattern(a)},
                "action": {"type": "ignore-previous-rules"}
            }));
        }
        for site in off.iter().filter(|s| !s.is_empty()) {
            rules.push(serde_json::json!({
                "trigger": {"url-filter": ".*", "if-top-url": [site_pattern(site)]},
                "action": {"type": "ignore-previous-rules"}
            }));
        }
        serde_json::Value::Array(rules).to_string()
    }

    /// Short name that changes whenever the filter text changes (for WebKit's store).
    pub fn light_id(json: &str) -> String {
        // FNV-1a, enough to tell versions apart.
        let mut h: u64 = 0xcbf29ce484222325;
        for b in json.bytes() {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        format!("lite-light-{h:016x}")
    }

    /// Saved choices, for `litectl mode --list`.
    pub fn list(&self) -> Vec<(String, Mode)> {
        self.sites.iter().map(|(k, v)| (k.clone(), *v)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parse_and_index() {
        for m in [Mode::Full, Mode::Light, Mode::NoScripts] {
            assert_eq!(Mode::parse(m.name()), Some(m));
            assert_eq!(Mode::from_index(m.index()), m);
        }
        assert_eq!(Mode::parse("No scripts"), Some(Mode::NoScripts));
        assert_eq!(Mode::parse("bogus"), None);
    }
    #[test]
    fn saved_per_site_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let d = std::env::temp_dir().join(format!("lite-modes-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut m = Modes::load(Some(&d));
        assert_eq!(m.for_uri("https://www.bbc.co.uk/news"), Mode::Full, "new sites start on Full");
        m.set("bbc.co.uk", Mode::Light).unwrap();
        m.set("github.com", Mode::NoScripts).unwrap();
        let m2 = Modes::load(Some(&d));
        assert_eq!(m2.for_uri("https://news.bbc.co.uk/x"), Mode::Light);
        assert_eq!(m2.for_uri("https://github.com/servo"), Mode::NoScripts);
        assert_eq!(m2.for_uri("file:///tmp/x.html"), Mode::Full);
        let mode = std::fs::metadata(d.join("site-modes.json")).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn block_choice_is_kept() {
        let d = std::env::temp_dir().join(format!("lite-block-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        let mut m = Modes::load(Some(&d));
        assert!(!m.block, "off in a person's tabs until they tick it");
        m.set_block(true).unwrap();
        assert!(Modes::load(Some(&d)).block);
        m.set_block(false).unwrap();
        assert!(!Modes::load(Some(&d)).block);
        let _ = std::fs::remove_dir_all(&d);
    }
    #[test]
    fn own_hosts_learned_and_shared() {
        let mut m = Modes::load(None);
        assert!(m.own_sites("github.com").contains(&"githubassets.com".to_string()));
        let h = |s: &str, n: u32| (s.to_string(), n);
        // Name match: learned. Tracker: never. Small unrelated vendor: not learned.
        m.learn("example.org", &[h("cdn.exampleassets.net", 1), h("www.googletagmanager.com", 1), h("cdn.vendor.io", 1), h("cdn.jsdelivr.net", 1)]);
        let own = m.own_sites("example.org");
        assert!(own.contains(&"exampleassets.net".to_string()), "{own:?}");
        assert!(!own.iter().any(|h| h.contains("googletagmanager")), "trackers never learned");
        assert!(!own.contains(&"vendor.io".to_string()), "unrelated small host not learned");
        // Round 4: a lone host serving most of the page's outside scripts is not learned
        // (round 3 learned it; LITE_OWN_RULE=majority).
        m.learn("lone.com", &[h("cdn.unrelated.net", 9)]);
        assert!(!m.own_sites("lone.com").contains(&"unrelated.net".to_string()));
        m.seen.insert("oldlearned.net".into(), ["lone.com".to_string()].into_iter().collect());
        assert!(!m.own_sites("lone.com").contains(&"oldlearned.net".to_string()), "old entries ignored");
        assert!(m.light_json().contains("ajax\\\\.googleapis"), "library host allowed");
        m.names_only = false;
        // With the round 3 rule a host serving most of the page's outside scripts is learned...
        m.learn("news.com", &[h("static.cdnx.net", 9), h("ads.vendor.io", 1)]);
        assert!(m.own_sites("news.com").contains(&"cdnx.net".to_string()));
        // ...until it is also seen on another site: then it is nobody's own host.
        m.learn("other.com", &[h("static.cdnx.net", 5)]);
        assert!(!m.own_sites("news.com").contains(&"cdnx.net".to_string()));
        assert!(!m.own_sites("other.com").contains(&"cdnx.net".to_string()));
        // A host on shared hosting is learned by its full name only.
        m.learn("imdb.com", &[h("d1abc.cloudfront.net", 60), h("m.media-amazon.com", 5)]);
        assert!(m.own_sites("imdb.com").contains(&"d1abc.cloudfront.net".to_string()));
        assert!(!m.own_sites("imdb.com").contains(&"cloudfront.net".to_string()));
        assert!(names_match("github.com", "githubassets.com") && names_match("bbc.co.uk", "bbci.co.uk"));
        assert!(!names_match("localhost", "127.0.0.1"));
    }
    #[test]
    fn tracker_filter_shape() {
        let j: serde_json::Value = serde_json::from_str(&Modes::tracker_json(&["bbc.co.uk".into()], false)).unwrap();
        let a = j.as_array().unwrap();
        assert_eq!(a[0]["action"]["type"], "block");
        assert!(a[0]["trigger"].get("resource-type").is_none(), "all request types");
        assert_eq!(a[0]["trigger"]["load-type"][0], "third-party");
        let last = a.last().unwrap();
        assert_eq!(last["action"]["type"], "ignore-previous-rules");
        assert!(last["trigger"]["if-top-url"][0].as_str().unwrap().contains("bbc"));
    }

    #[test]
    fn frame_block_filter_and_urls() {
        // fix2 (bug 4): frames-only filter blocks third-party documents only.
        let j: serde_json::Value = serde_json::from_str(&Modes::tracker_json(&[], true)).unwrap();
        assert_eq!(j[0]["trigger"]["resource-type"][0], "document");
        assert_eq!(j[0]["trigger"]["load-type"][0], "third-party");
        assert!(tracker_url("https://securepubads.g.doubleclick.net/x?y=1"));
        assert!(tracker_url("https://doubleclick.net/"));
        assert!(!tracker_url("https://notdoubleclick.net/"));
        assert!(!tracker_url("https://www.bbc.co.uk/news"));
        assert!(!tracker_url("about:blank"));
    }

    #[test]
    fn filter_json_shape() {
        let m = Modes::load(None);
        let j: serde_json::Value = serde_json::from_str(&m.light_json()).unwrap();
        let a = j.as_array().unwrap();
        assert_eq!(a[0]["action"]["type"], "block");
        assert_eq!(a.last().unwrap()["action"]["type"], "block");
        assert!(a.iter().any(|r| r["trigger"]["if-top-url"][0].as_str().map(|s| s.contains("github")).unwrap_or(false)));
        assert_eq!(host_pattern("*bbci.co.uk"), "^https?://([^/]*\\.)?bbci\\.co\\.uk[:/]");
        assert_eq!(host_pattern("www.google.com/recaptcha/"), "^https?://www\\.google\\.com/recaptcha/");
    }
}
