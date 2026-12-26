#!/usr/bin/env python3
"""prod4 test, fault 3 (wrong targets D, E, F, G, H and the form qualifier) on the second
tester's trap pages (copied read-only from runs/r86/breaker/tmp/www to out/pages/r86).

usage: LITE_BIN=... LITECTL=... python3 test_prod4_targets.py OUT.json
Clicks are read from the page's own log (HIT:data-id, printed with the page text by
`look`); radio choices from t5's FormData line ({"del":"none"}); t8's fields from the
text the Show button writes. prod3 fails D, E, F, G, H and Billing Name.
"""
import json, re, sys, time
from common import *  # noqa: F401,F403

OUT = sys.argv[1]
C = Checks('prod4_targets')
serve()
l = T.Lite('p4targets', ['about:blank'])
R = f'{A}/r86'


def hits(out):
    return sorted(set(re.findall(r'HIT:(\S+)', out)))


def first(out):
    return out.splitlines()[0] if out else ''


def radios(out):
    m = re.findall(r'\{[^{}]*\}', out)
    try:
        return json.loads(m[-1]) if m else {}
    except Exception:
        return {}


try:
    # D: a group name restricts the choice to that group.
    rc, out = ct(l, 'look', f'{R}/t5.html', 'fill Delivery No')
    st = radios(out)
    C.check('D fill Delivery No does not tick Share "No"', st.get('share') is None, (st, out[:400]))
    C.check('D ... it ticks Delivery "No delivery (collect)" and says not an exact match',
            st.get('del') == 'none' and 'not an exact match' in out, (st, out[:400]))
    for word, val in (('Express', 'exp'), ('Standard', 'std')):
        rc, out = ct(l, 'look', f'{R}/t5.html', f'fill Delivery {word}')
        st = radios(out)
        C.check(f'D fill Delivery {word} ticks the one Delivery option holding it ({val})', st.get('del') == val and rc == 0, (rc, st, out[:400]))
    rc, out = ct(l, 'form', f'{R}/t5.html', 'Delivery=No')
    rc2, out2 = ct(l, 'read')
    st = radios(out2)
    C.check('D form URL Delivery=No does not tick Share "No"', st.get('share') is None, (st, out[:300], out2[:300]))
    # E: a control named "[3]".
    rc, out = ct(l, 'look', f'{R}/t6.html', 'click [3]')
    C.check('E click [3] with a control named "[3]" is refused, naming both', rc == 1 and not hits(out) and 'name:' in out and 'ref:' in out, (rc, hits(out), out[:400]))
    rc, out = ct(l, 'look', f'{R}/t6.html', 'click name:[3]')
    C.check('E click name:[3] clicks the control named "[3]"', hits(out) == ['n-c'], (hits(out), out[:300]))
    # F: accents fold: "Café" is the exact match for Cafe.
    rc, out = ct(l, 'look', f'{R}/t1.html', 'click Cafe')
    C.check('F click Cafe clicks "Café", not "Cafe menu"', hits(out) == ['cafe-acc'], (hits(out), out[:300]))
    # G: visible text and accessible name differ.
    rc, out = ct(l, 'look', f'{R}/t9.html')
    rc, snap = ct(l, 'snapshot')
    C.check('G snapshot lists button "Delete" (shows "Keep")', re.search(r'button "Delete" \(shows "Keep"\)', snap), snap[:500])
    rc, out = ct(l, 'look', f'{R}/t9.html', 'click Keep')
    C.check('G click Keep does not click the button named Delete', 'aria-del' not in hits(out), (hits(out), out[:400]))
    C.check('G ... it is refused with candidates', rc == 1 and first(out).startswith('error:'), (rc, out[:300]))
    # H: a ref renamed by the page after it was listed.
    ct(l, 'look', f'{R}/t10.html')
    rc, snap = ct(l, 'snapshot')
    m = re.search(r'\[(\d+)\] button "Option A"', snap)
    ref = m.group(1) if m else '0'
    arm = re.search(r'\[(\d+)\] button "Arm"', snap)
    # Arm by ref through the socket, so no reply diff re-lists the renamed button.
    l.ctl('click', arm.group(1) if arm else '0')
    time.sleep(2.5)
    rc, out = ct(l, 'click', ref)
    rc2, txt = ct(l, 'read')
    C.check(f'H click {ref} after "Option A" was renamed is refused as stale', rc == 1 and 'stale' in out and 'Option B' in out, (rc, out[:400]))
    C.check('H ... and nothing was clicked', 'was-a-now-B' not in txt, txt[-300:])
    # Form heading as a qualifier.
    rc, out = ct(l, 'look', f'{R}/t8.html', 'fill "Billing Name" Ada', 'click Show')
    C.check('fill "Billing Name" Ada fills the Billing form\'s Name', 'bname=Ada' in out and 'sname=Ada' not in out, (rc, out[:400]))
finally:
    l.stop()
json.dump(C.done(), open(OUT, 'w'), indent=1)
