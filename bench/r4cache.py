#!/usr/bin/env python3
"""Round 4 (idea A): does WebKit's disk cache folder fill with LITE_CACHE_MODEL?

  python3 bench/r4cache.py OUT_DIR MODEL     MODEL: viewer | document-browser

Fresh profile; opens Wikipedia, BBC and GitHub one after another, waits, quits, then
reports the size and file count of <profile>/cache. One JSON line to OUT_DIR/cache.jsonl.
"""
import json, os, sys, time

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), '..', 'tests'))
from lite import Lite, RUN  # noqa: E402

SITES = ['https://en.wikipedia.org/wiki/London', 'https://www.bbc.co.uk/news', 'https://github.com/servo/servo']


def size(d):
    n = b = 0
    for root, _, files in os.walk(d):
        for f in files:
            try:
                b += os.path.getsize(os.path.join(root, f))
                n += 1
            except OSError:
                pass
    return n, b


def main():
    out, model = sys.argv[1], sys.argv[2]
    prof = os.path.join(RUN, f'profile-r4cache-{model}-{int(time.time())}')
    l = Lite(f'r4cache-{model}', args=[SITES[0]], env={'LITE_CACHE_MODEL': model}, profile=prof)
    try:
        for u in SITES[1:]:
            time.sleep(8)
            l.ctl('open', u)
        time.sleep(10)
        crashed = any(t.get('state') == 'crashed' for t in l.ctl('tabs').get('tabs', []))
    finally:
        l.stop()
    n, b = size(os.path.join(prof, 'cache'))
    row = {'test': 'r4-cache-fills', 'model': model, 'cache_files': n, 'cache_mb': round(b / 1048576, 1),
           'crashed': crashed, 'time': time.strftime('%F %T')}
    with open(os.path.join(out, 'cache.jsonl'), 'a') as f:
        f.write(json.dumps(row) + '\n')
    print(json.dumps(row), flush=True)


if __name__ == '__main__':
    main()
