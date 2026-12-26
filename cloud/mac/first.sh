#!/usr/bin/env bash
# cloud/mac/first.sh: a trace, not a test. The first `look` after a start, at a page whose
# server answers after 2 s, with lite's settle trace on: what each look at the page said
# while the load was on its way. (Mac checks of 26 December: that first read came back as
# about:blank.) Always exits 0.
cd "$(dirname "$0")/../.." || exit 0
D=/tmp/first; rm -rf $D; mkdir -p $D/rt
# As the checks do: lite started with an about:blank tab, no session, so `look` reuses that tab.
unset LITE_SESSION
export LITE_AUTOSTART=off LITE_RUNTIME_DIR=$D/rt LITE_PROFILE=$D/pf LITE_SETTLE_LOG=1 LITE_WK_LOG=on
cat > $D/s.py <<'PY'
import http.server, time
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(self):
        time.sleep(2 if self.path.startswith('/slow') else 0)
        b = b'<title>Slow page</title><h1>Slow page arrived</h1><form><label>Age class<input></label></form>'
        self.send_response(200); self.send_header('Content-Type', 'text/html'); self.send_header('Content-Length', str(len(b))); self.end_headers(); self.wfile.write(b)
    def log_message(self, *a): pass
http.server.ThreadingHTTPServer(('127.0.0.1', 8876), H).serve_forever()
PY
python3 $D/s.py & srv=$!
sleep 0.5
for u in "fast?k=0 snapshot" "slow?k=0" "fast?k=1 snapshot"; do
  cloud/run-headless.sh -- target/release/lite about:blank >$D/rt/lite.log 2>&1 &
  for _ in $(seq 100); do [ -S $D/rt/ctl.sock ] && break; sleep 0.05; done
  echo "FIRST \$ litectl look http://127.0.0.1:8876/$u"
  # shellcheck disable=SC2086
  cloud/run-headless.sh -- timeout 60 target/release/litectl look http://127.0.0.1:8876/$u 2>&1 | head -c 900
  echo "FIRST --- lite.log"
  grep -v "^$" $D/rt/lite.log | awk '{ if (/settle tab/) { n++; if (n <= 6 || n % 25 == 0) print } else print }' | cut -c1-420 | head -150
  cloud/run-headless.sh -- timeout 20 target/release/litectl quit >/dev/null 2>&1
  sleep 1; rm -rf $D/rt $D/pf; mkdir -p $D/rt
done
kill $srv 2>/dev/null
exit 0
