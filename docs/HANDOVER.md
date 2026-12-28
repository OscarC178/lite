# Hand-over: continue the Mac work here

> Superseded on 28 December 2026 by `docs/handover/HANDOVER-2026-12-28.md`.

**The `lite` folder (the clone of this repository) is now the only place for building and testing Lite.**
**The older `lite-browser` folder beside it is kept to read, not to build or test in.**

Written 26 December 2026 for the session that has been doing the Mac port.

## What changed

- The work moves to this public repository: `OscarC178/lite`, branch `main`.
- It was started from the private repository's branch `prod9` at commit `e209193`
  ("Web test 28: clean"), as one fresh commit. The old history was not brought over.
- The private test lab (`lab/`) is not here and must stay out: it holds hidden test sites
  and answers. `.gitignore` blocks it. The ideas ledger was copied to `docs/LEDGER.md`.
- Stop pushing to the private repository. If you have commits there that are newer than
  `e209193`, bring them over as patches onto this `main`.

## Why this helps the Mac work

GitHub refused to start the Mac jobs on the private repository (billing). Actions minutes
are free on public repositories, so `.github/workflows/mac.yml` should run here. The
workflow now triggers on `main`.

## What to do next

1. Push a small change under `src/` or `cloud/mac/` (or start the workflow by hand) and
   confirm the Mac job starts.
2. Get the last unrun commit's content through a Mac run: `cloud/MAC.md` says `e8543f3`
   and the fixes under "Changed after QA, not yet run on a Mac" were type-checked only.
3. Work down "Gaps against Linux" in `cloud/MAC.md`. Update that file with each run number.
4. Keep `cloud/LOG.md` going as before.

## Rules that still hold

- Never commit passwords, keys, tokens, browser profiles or anything from `lab/`.
- Do not name the hidden test sites anywhere.
- Never get past a CAPTCHA or bot check; record the run as void.
- Reject cookie banners; no sign-ins.
- Say plainly what was run on a real Mac and what was only type-checked.
- Open a pull request for anything risky; small fixes may go straight to `main`.
