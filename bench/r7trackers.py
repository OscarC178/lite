#!/usr/bin/env python3
"""Round 7: the tracker filter (LITE_TRACKERS) on real sites, one run each way.

  python3 bench/r7trackers.py on|off OUT.json [site ...]

For each site: open, wait for the snapshot (settled), then count the distinct outside
hosts in the page's resource list (`net`), the controls in the snapshot, and the
seconds from open to the snapshot. Last, on the first site: switch to Light and back
to Full and count tracker hosts again (the filter must survive a mode switch).
Only loads pages; never signs in or sends forms.
"""
import json, os, sys, time, re, urllib.parse

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite  # noqa: E402

SITES = ['https://www.bbc.co.uk/news', 'https://www.theguardian.com/uk', 'https://en.wikipedia.org/wiki/London',
         'https://github.com/', 'https://www.imdb.com/', 'https://stackoverflow.com/questions',
         'https://www.gov.uk/', 'https://news.ycombinator.com/', 'https://www.independent.co.uk/',
         'https://www.dailymail.co.uk/home/index.html']
TRACK = ['doubleclick', 'googlesyndication', 'googletagmanager', 'google-analytics', 'scorecardresearch',
         'chartbeat', 'taboola', 'outbrain', 'criteo', 'hotjar', 'facebook.net', 'adnxs', 'rubiconproject',
         'pubmatic', 'permutive', 'amazon-adsystem', 'adsrvr', 'clarity.ms', 'bat.bing', 'tiqcdn', 'segment.com',
         'optimizely', 'demdex', 'omtrdc', 'krxd', 'casalemedia', 'openx', 'teads', 'imrworldwide', 'nr-data']


def site_of(h):
    p = h.split('.')
    return '.'.join(p[-3:]) if len(p) > 2 and p[-2] in ('co', 'org', 'gov', 'ac') else '.'.join(p[-2:])


def hosts(l, page):
    """Hosts the tab requested (lite's test-only `hosts` command, from WebKit's
    resource-load-started), minus the page's own site."""
    out = {h.lower() for h in l.ctl('hosts').get('hosts', [])}
    own = site_of(urllib.parse.urlsplit(page).hostname or '')
    return sorted(h for h in out if site_of(h) != own), len(out)


def main():
    which, out = sys.argv[1], sys.argv[2]
    sites = sys.argv[3:] or SITES
    env = {'LITE_TRACKERS': which, 'LITE_BUDGET': 'off'}
    l = Lite(f'r7trk-{which}', args=['about:blank'], env=env)
    rows = []
    try:
        time.sleep(1.0)
        for u in sites:
            t0 = time.time()
            tab = l.ctl('open', u)['tab']
            s = l.ctl('snapshot', timeout=40)
            secs = round(time.time() - t0, 2)
            time.sleep(3.0)  # late loaders
            outside, total = hosts(l, u)
            snap = l.ctl('snapshot', timeout=40).get('snap', '')
            ctrls = len(re.findall(r'^\[\d+\]', snap, re.M))
            more = 'snapshot --from' in snap
            rows.append({'site': u, 'secs_to_snapshot': secs, 'outside_hosts': len(outside),
                         'tracker_hosts': [h for h in outside if any(t in h for t in TRACK)],
                         'hosts_total': total, 'controls_first_page': ctrls, 'snap_cut': more,
                         'snap_ok': s.get('ok'), 'hosts': outside})
            print(json.dumps({k: v for k, v in rows[-1].items() if k != 'hosts'})[:300], flush=True)
            l.ctl('close', tab)
        # Mode switch on the first site.
        tab = l.ctl('open', sites[0])['tab']
        l.ctl('snapshot', timeout=40)
        l.ctl('mode', 'light', '--confirm')
        time.sleep(4)
        l.ctl('hosts', '--clear')
        l.ctl('mode', 'full', '--confirm')
        time.sleep(5)
        outside, _ = hosts(l, sites[0])
        switch = {'site': sites[0], 'after_light_then_full_tracker_hosts': [h for h in outside if any(t in h for t in TRACK)],
                  'outside_hosts': len(outside)}
        print(json.dumps(switch), flush=True)
        log = [x for x in l.ctl('log').get('log', []) if 'tracker' in x or 'crash' in x.lower() or 'ended' in x]
    finally:
        l.stop()
    json.dump({'setting': which, 'rows': rows, 'switch': switch, 'log': log, 'time': time.strftime('%F %T')},
              open(out, 'w'), indent=1)


if __name__ == '__main__':
    main()
