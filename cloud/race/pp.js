#!/usr/bin/env node
// pp: a REPL-style Puppeteer helper. One Chromium (headless "new" mode, 1280x800) stays
// open between calls; each call runs a piece of JavaScript with `page` and `browser` in
// scope and prints what it returns.
//   pp 'await page.goto("https://example.org"); return await page.title()'
//   pp -f step.js
//   pp close
const net = require('net'), fs = require('fs'), path = require('path'), { spawn } = require('child_process');
const SOCK = process.env.PP_SOCK || '/tmp/pp.sock';

async function server() {
  const puppeteer = require('puppeteer');
  const browser = await puppeteer.launch({
    headless: true, // the "new" headless mode (full Chrome), not chrome-headless-shell
    executablePath: process.env.CHROME,
    userDataDir: process.env.CHROME_PROFILE,
    defaultViewport: { width: 1280, height: 800 },
    args: ['--window-size=1280,800', '--no-sandbox'], // root in the container: Chrome refuses its sandbox
  });
  let page = (await browser.pages())[0] || await browser.newPage();
  const AsyncFunction = Object.getPrototypeOf(async function () {}).constructor;
  const srv = net.createServer({ allowHalfOpen: true }, (c) => {
    let buf = '';
    c.on('data', (d) => (buf += d));
    c.on('end', async () => {
      let out;
      if (buf === '__close__') {
        c.end(JSON.stringify({ ok: true, value: 'closed' }));
        await browser.close().catch(() => {}); srv.close(); try { fs.unlinkSync(SOCK); } catch {} process.exit(0);
      }
      try {
        const fn = new AsyncFunction('page', 'browser', 'setPage', buf);
        const value = await Promise.race([
          fn(page, browser, (p) => { page = p; }),
          new Promise((_, rej) => setTimeout(() => rej(new Error('pp: no answer in 60 s')), 60000)),
        ]);
        out = { ok: true, value };
      } catch (e) { out = { ok: false, error: String(e && e.stack || e).split('\n').slice(0, 4).join('\n') }; }
      c.end(JSON.stringify(out));
    });
  });
  try { fs.unlinkSync(SOCK); } catch {}
  srv.listen(SOCK);
}

function send(code) {
  return new Promise((res, rej) => {
    const c = net.connect(SOCK); let buf = '';
    c.on('error', rej); c.on('data', (d) => (buf += d)); c.on('end', () => res(JSON.parse(buf)));
    c.end(code);
  });
}

(async () => {
  if (process.argv[2] === '__server__') return server();
  // pp -f FILE: the code comes from a file (no shell quoting, no command substitution)
  const arg = process.argv[2] === '-f' ? fs.readFileSync(process.argv[3], 'utf8') : process.argv.slice(2).join(' ');
  if (!arg) { console.error("usage: pp 'JS using page, browser'   |   pp close"); process.exit(1); }
  const code = arg === 'close' ? '__close__' : arg;
  let r;
  try { r = await send(code); } catch (e) {
    if (code === '__close__') { console.log('not running'); return; }
    const log = fs.openSync(process.env.PP_LOG || '/tmp/pp-server.log', 'a');
    spawn(process.execPath, [__filename, '__server__'], { detached: true, stdio: ['ignore', log, log] }).unref();
    for (let i = 0; i < 150; i++) {
      await new Promise((s) => setTimeout(s, 100));
      try { r = await send(code); break; } catch {}
    }
    if (!r) { console.error('error: the browser did not start; see ' + (process.env.PP_LOG || '/tmp/pp-server.log')); process.exit(1); }
  }
  if (r.ok) { const v = r.value; console.log(v === undefined ? '(done)' : typeof v === 'string' ? v : JSON.stringify(v, null, 1)); }
  else { console.error('error: ' + r.error); process.exit(1); }
})();
