#!/usr/bin/env python3
"""Round 3: each real site in Full, Light and No scripts. One fresh lite per load.

  python3 bench/r3modes.py RUN SITE_KEYS OUT_DIR       e.g. 1 wiki,bbc,github out/

For every site and mode (order rotated per run): open the page, time the load (open
until lite says it is no longer loading), 3 s later count text, visible controls and
visible images and look for human-check wording, take a screenshot, read memory 12 s
after open, then scroll by script for 120 frames. Full goes first for each site and
the hosts it learned are copied into the other modes' profiles. A crashed tab makes the row invalid.
Rows go to OUT_DIR/modes.jsonl, screenshots to OUT_DIR/shots/. Run through lab/balanced.
"""
import json, os, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite, ROOT, power_profile  # noqa: E402

SITES = {
    'wiki': 'https://en.wikipedia.org/wiki/London', 'bbc': 'https://www.bbc.co.uk/news',
    'github': 'https://github.com/servo/servo', 'guardian': 'https://www.theguardian.com/uk',
    'so': 'https://stackoverflow.com/questions', 'mdn': 'https://developer.mozilla.org/en-US/docs/Web/HTML',
    'govuk': 'https://www.gov.uk/', 'reuters': 'https://www.reuters.com/', 'imdb': 'https://www.imdb.com/',
    'nhs': 'https://www.nhs.uk/', 'hn': 'https://news.ycombinator.com/', 'amazon': 'https://www.amazon.co.uk/',
    'youtube': 'https://www.youtube.com/', 'docsrs': 'https://docs.rs/gtk4/latest/gtk4/',
}
MODES = ['full', 'light', 'noscripts']

STATS_JS = r'''const vis = (e) => { const r = e.getBoundingClientRect(); const s = getComputedStyle(e);
  return r.width > 2 && r.height > 2 && s.visibility !== 'hidden' && s.display !== 'none'; };
const ctl = [...document.querySelectorAll('a[href], button, input:not([type=hidden]), select, textarea, [role=button], [role=link], [role=tab], [role=menuitem]')].filter(vis).length;
const img = [...document.images].filter((i) => i.complete && i.naturalWidth > 0 && vis(i)).length;
const text = (document.body && document.body.innerText || '').replace(/\s+/g, ' ').trim();
const check = /(verify you are (a )?human|are you a robot|checking your browser|unusual traffic|captcha|press (and|&) hold|access denied|request blocked|just a moment)/i.exec(text.slice(0, 4000));
const scripts = performance.getEntriesByType('resource').filter((e) => e.initiatorType === 'script');
const hosts = {}; for (const e of scripts) { try { const h = new URL(e.name).hostname; hosts[h] = (hosts[h] || 0) + 1; } catch (_) {} }
return { text: text.length, controls: ctl, images: img, check: check ? check[0] : null, title: document.title.slice(0, 60),
         scripts: scripts.length, script_hosts: hosts, inline_scripts: document.scripts.length };'''

SCROLL_JS = r'''return await new Promise((res) => { const t = []; let last = performance.now(), n = 0;
  const step = (now) => { t.push(now - last); last = now; window.scrollBy(0, 24);
    if (++n < 120) requestAnimationFrame(step); else res(t.slice(5)); };
  requestAnimationFrame(step); });'''


def pct(v, p):
    v = sorted(v)
    return round(v[min(len(v) - 1, int(round(p / 100 * (len(v) - 1))))], 1) if v else None


def one(key, mode, run, out):
    url = SITES[key]
    prof = os.path.join(out, 'profiles', mode)
    os.makedirs(prof, exist_ok=True)
    # The mode is saved for the site before lite starts, as if chosen earlier.
    # Same rule as lite's site() in src/tabs.rs.
    parts = url.split('/')[2].lower().split('.')
    keep = 3 if len(parts[-2]) <= 3 and parts[-2] in ('co', 'org', 'ac', 'gov', 'com', 'net', 'ltd', 'me', 'nhs') else 2
    site = '.'.join(parts[-keep:]) if len(parts) > 2 else '.'.join(parts)
    # Hosts learned on Full visits carry over, as they would in one profile.
    learned = os.path.join(out, 'profiles', 'full', 'script-hosts.json')
    if mode != 'full' and os.path.exists(learned):
        import shutil
        shutil.copy(learned, os.path.join(prof, 'script-hosts.json'))
        os.chmod(os.path.join(prof, 'script-hosts.json'), 0o600)
    mf = os.path.join(prof, 'site-modes.json')
    try:
        saved = json.load(open(mf))
    except (OSError, ValueError):
        saved = {'version': 1, 'sites': {}}
    saved['sites'][site] = mode
    json.dump(saved, open(mf, 'w'))
    os.chmod(mf, 0o600)
    row = {'test': 'r3-modes', 'site': key, 'url': url, 'mode': mode, 'run': run, 'power_profile': power_profile(),
           'time': time.strftime('%F %T')}
    l = Lite(f'modes-{key}-{mode}', args=['--debug', 'about:blank'], profile=prof)
    try:
        time.sleep(1.5)
        t0 = time.time()
        tid = l.ctl('open', url)['tab']
        load_ms = None
        time.sleep(0.3)
        while time.time() - t0 < 30:
            t = next((x for x in l.ctl('tabs')['tabs'] if x['id'] == tid), {})
            if not t.get('loading') and t.get('title'):
                load_ms = round((time.time() - t0) * 1000)
                break
            time.sleep(0.1)
        row['load_ms'] = load_ms
        time.sleep(3)
        st = l.ctl('eval', STATS_JS)
        row['stats'] = st.get('value') if st.get('ok') else {'error': st.get('error')}
        os.makedirs(os.path.join(out, 'shots'), exist_ok=True)
        shot = os.path.join(out, 'shots', f'{key}-{mode}-r{run}.png')
        row['shot'] = shot if l.ctl('shot', shot).get('ok') else None
        while time.time() - t0 < 12:
            time.sleep(0.2)
        m = l.ctl('mem')
        row['mem'] = {'mb': m.get('mb'), 'pss': (m.get('pss') or {}).get('mb'), 'unmapped': m.get('unmapped_shmem_mb'),
                      'container': m.get('container_mb')}
        sc = l.ctl('eval', SCROLL_JS)
        f = sc.get('value') or []
        row['scroll'] = {'median': pct(f, 50), 'p95': pct(f, 95), 'worst': round(max(f), 1) if f else None, 'n': len(f)}
        tabs = l.ctl('tabs')['tabs']
        row['crashed'] = any(x['state'] == 'crashed' for x in tabs)
        row['tab_mode'] = next((x.get('mode') for x in tabs if x['id'] == tid), None)
    except Exception as e:
        row['error'] = repr(e)[:200]
    finally:
        l.stop()
    with open(os.path.join(out, 'modes.jsonl'), 'a') as fh:
        fh.write(json.dumps(row) + '\n')
    s = row.get('stats') or {}
    print(key, mode, run, row.get('load_ms'), (row.get('mem') or {}).get('mb'), s.get('text'), s.get('controls'), s.get('images'),
          s.get('check'), (row.get('scroll') or {}).get('p95'), row.get('crashed'), flush=True)


if __name__ == '__main__':
    run = int(sys.argv[1])
    keys = sys.argv[2].split(',')
    out = os.path.abspath(sys.argv[3])
    for key in keys:
        # Full first (a site is only switched after a Full visit); the other two alternate.
        order = ['full'] + (['light', 'noscripts'] if run % 2 else ['noscripts', 'light'])
        for mode in order:
            one(key, mode, run, out)
            time.sleep(2)
