# pp: Puppeteer from the command line

`pp` keeps one Chromium open (Puppeteer, headless "new" mode, 1280x800) between calls. The
first call starts it. Each call runs the JavaScript you give as the body of an async
function with these in scope, and prints what it returns (strings as they are, anything
else as JSON):

- `page`: the current Puppeteer `Page` (the full Puppeteer API: `goto`, `click`, `$`, `$$`,
  `$eval`, `$$eval`, `evaluate`, `waitForSelector`, `waitForFunction`, `locator`,
  `keyboard`, `mouse`, `screenshot`, `content`, `title`, `url`...)
- `browser`: the Puppeteer `Browser`
- `setPage(p)`: make another page the current one

```
pp 'await page.goto("https://example.org", {waitUntil: "domcontentloaded"}); return await page.title()'
pp 'return await page.evaluate(() => document.body.innerText.slice(0, 3000))'
pp 'await page.click("a"); await page.waitForNavigation(); return page.url()'
pp -f /tmp/step.js
pp close
```

- Exit 0 and the returned value, or exit 1 and `error: ...` (the exception's first lines).
- A call is cut off after 60 s.
- Variables do not last between calls; the browser and its pages do.
- Use single quotes round the code in the shell. A longer script: write it to a file under
  `/tmp` and run `pp -f /tmp/step.js`. Do not use `$(...)` in the command.
