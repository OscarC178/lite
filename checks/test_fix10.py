"""fix10 test (r9u): the race's slow places, on local pages (out/pages).

usage: LITE_BIN=... LITECTL=... python3 test_fix10.py OUT.json
1 form10.html: 4 steps in one document (later steps hidden), Next on each, Send at the end.
  The form command must be quick (no fixed wait per step) and the snapshot must name
  the labels of the later steps.
2 recipe10.html + recipe10.js: Scale recipe reads getElementById('serving-count'), but the
  input's id is "servings". snapshot --ids as two words; the error names the ids near it.
3 long10.html: ~10,000 characters; the last section "Update, posted 9 June" changes the
  opening. look must name the headings it left out; find must give whole sentences.
4/5 scroll10.html: 120 items "No. N — caption", item 13 has year 1997.
6 article10.html: the answer is in the sentence after the one holding the asked word.
"""
import sys, json, time
from common import *  # noqa: F401,F403

C = Checks('fix10')
l = start('fix10')


def timed(*a):
    t0 = time.time()
    rc, o = ct(l, *a, timeout=120)
    return rc, o, time.time() - t0


try:
    # 1. Multi-step form.
    rc, o, s = timed('look', f'{A}/form10.html', 'snapshot')
    snap = o.split('\npage: ')[0]  # the snapshot part only (the page text follows)
    C.check('1 look snapshot: labels of later (hidden) steps are named', 'Age class' in snap and 'Start time' in snap and 'punching card' in snap, snap[:1500])
    rc, o, s = timed('form', f'{A}/form10.html', 'Full name=Ada Fenwick', 'Course=Blue (6.2 km)', 'Age class=W45', 'Start time=10:40',
                     'electronic punching card=on', '--next', 'Next', '--submit', 'Send')
    C.check('1 form: 4 steps filled and sent', 'Entry received: Ada Fenwick, Blue (6.2 km), W45, 10:40, card yes.' in o, o[:1500])
    C.check('1 form: under 2.5 s (no fixed wait per step)', s < 2.5, f'{s:.2f} s')
    print(f'   form took {s:.2f} s', flush=True)
    # form10d: step 3 holds only an optional field nobody asked for.
    rc, o, s = timed('form', f'{A}/form10d.html', 'Full name=Ada Fenwick', 'Course=Blue (6.2 km)', 'Age class=W45', 'Start time=10:40',
                     'electronic punching card=on', '--next', 'Next', '--submit', 'Send')
    C.check('1 form (a step with no asked field): sent', 'Entry received: Ada Fenwick, Blue (6.2 km), W45, 10:40, card yes.' in o, o[:1500])
    C.check('1 form (a step with no asked field): under 2 s (no 3 s wait on that step)', s < 2.0, f'{s:.2f} s')
    print(f'   form10d took {s:.2f} s', flush=True)

    # 2. Broken button.
    rc, o, s = timed('look', f'{A}/recipe10.html', 'snapshot', '--ids', 'fill Servings 10', 'click Scale recipe', 'console')
    C.check('2 look: "snapshot --ids" as two words is accepted', 'not an address' not in o and rc == 0, o[:600])
    C.check('2 look: the null getElementById error names the input ids on the page (servings)', "serving-count" in o and '"servings"' in o or "#servings" in o or "id=servings" in o, o[-1200:])
    C.check('2 look: the source line of the error is shown', "getElementById('serving-count').value" in o and 'recipe10.js' in o, o[-1200:])

    # 3. Long page with a late correction.
    rc, o, s = timed('look', f'{A}/long10.html')
    cut = 'given:' in o and 'of' in o and 'whole page' not in o.split('\n')[0:3].__str__()
    C.check('3 look: page is cut (test precondition)', cut, o[:300])
    C.check('3 look: the left-out headings are listed (Update, posted 9 June)', 'Update, posted 9 June' in o, o[-800:])
    rc, o, s = timed('find', 'opening of the day')
    C.check('3 find: the match is the whole sentence', 'Because of flooding at the Old Mill, the opening of the day has moved.' in o, o[:800])
    C.check('3 find: the next sentence (the new time) is given too', '8.15 pm' in o, o[:800])

    # 4. --scroll --for on a short list: matches first.
    rc, o, s = timed('look', f'{A}/scroll10.html', '--scroll', '--for', 'No. 97')
    C.check('4 look --scroll --for "No. 97": the match is in the first 2500 characters', 'No. 97 ' in o[:2500], o[:2500])

    # 5. A number in --for matches only whole numbers.
    rc, o, s = timed('look', f'{A}/scroll10.html', '--scroll', '--for', '97')
    C.check('5 look --scroll --for "97": item No. 97 is reached (1997 does not stop the scroll)', 'No. 97 ' in o[:2500], o[:2500])

    # 6. A match's next sentence is given.
    rc, o, s = timed('look', f'{A}/article10.html', '--for', 'kittiwake')
    C.check('6 look --for kittiwake: the next sentence (212 nesting pairs) is in the match', '212 nesting pairs' in o, o[:1500])
finally:
    l.stop()

out = C.done()
if len(sys.argv) > 1:
    json.dump(out, open(sys.argv[1], 'w'), indent=1)
