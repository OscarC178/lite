#!/usr/bin/env bash
# cloud/mac/smoke.sh: does the Mac build start, read real sites, and answer? Prints what
# each command said, and lite's own log at the end. Exit 0 if every "SMOKE" line is ok.
cd "$(dirname "$0")/../.." || exit 1
export LITE_SESSION=smoke
D=${SMOKE_DIR:-/tmp/smoke}; rm -rf $D; mkdir -p $D/dl
export LITE_RUNTIME_DIR="${LITE_RUNTIME_DIR:-/tmp/lite-cloud/rt}" LITE_DOWNLOAD_DIR=$D/dl
webkit() { pgrep -f 'com\.apple\.WebKit|WebKit(Web|Network|GPU)Process' | sort; }
before=$(webkit)
now() { python3 -c 'import time; print(int(time.time()*1000))'; }
L() { local t; t=$(now); echo "\$ litectl $*"; cloud/run-headless.sh -- timeout 60 target/release/litectl "$@" 2>&1 | head -c 2500; echo; echo "($(( $(now) - t )) ms)"; }
bad=0
# How long a start takes, and what the program does meanwhile.
export LITE_WK_LOG=on
( sleep 1; sample lite 1 -mayDie -file /tmp/start1.txt ) >/dev/null 2>&1 &
L look about:blank | tail -1; wait
echo '--- main thread, 1 s after the start'; grep -A40 'Call graph' /tmp/start1.txt | cut -c1-200
echo "--- lite.log"; head -60 $LITE_RUNTIME_DIR/lite.log
unset LITE_WK_LOG
out=$(L look https://example.com); echo "$out"
case "$out" in *"documentation examples"*|*"illustrative examples"*) ;; *) bad=1; echo "SMOKE: example.com text missing" ;; esac
out=$(L look https://en.wikipedia.org/wiki/WebKit --for "KHTML"); echo "$out"
case "$out" in *KHTML*Konqueror*|*KDE*KHTML*|*KHTML*KDE*) ;; *) bad=1; echo "SMOKE: wikipedia text missing" ;; esac
L net | head -8; L shot /tmp/smoke.png; file /tmp/smoke.png; L mem
# Timers, animation frames and CSS animations in a page that is not shown.
cat > $D/t.html <<'P'
<title>Timers</title><style>@keyframes f{to{opacity:1}} #a{opacity:0;animation:f 1s forwards}</style><p id=o>-</p><p id=a>faded in</p>
<script>let n=0,r=0;setInterval(()=>n++,10);const f=()=>{r++;requestAnimationFrame(f)};f();
setTimeout(()=>o.textContent=`counted ${n} ticks ${r} frames, opacity ${getComputedStyle(a).opacity}, ${document.visibilityState}`,3000)</script>
P
python3 -m http.server 8877 -d $D >/dev/null 2>&1 & srv=$!; sleep 1
L look http://127.0.0.1:8877/t.html; L wait counted --now --timeout 20; L find counted; kill $srv
# Uploads, downloads, pictures, a cookie that should outlive a restart, and what is left
# after lite is killed. A page of its own server; "SMOKE no" fails the run.
yes() { if [ "$1" = 0 ]; then echo "SMOKE ok: $2"; else bad=1; echo "SMOKE no: $2: $3"; fi; }
cat > $D/c.py <<'P'
import http.server
PAGES = {
    "/up": """<title>Up</title><input type=file id=f onchange="const x=this.files[0]; x.text().then(t=>o.textContent=`got ${x.name}, ${x.size} bytes, text ${t}`)"><p id=o>no file</p>""",
    "/down": "<title>Down</title><a href=/file.bin>Get it</a>",
    "/shot": "<title>Shot</title><style>body{margin:0;display:flex;height:100vh}div{flex:1}</style><div style='background:#f00'></div><div style='background:#00f'></div>",
}
class H(http.server.BaseHTTPRequestHandler):
    def do_GET(s):
        s.send_response(200)
        if s.path == "/file.bin":
            s.send_header("Content-Type", "application/octet-stream")
            s.send_header("Content-Disposition", "attachment; filename=smoke-file.bin")
            body = bytes(range(256)) * 40
        else:
            s.send_header("Content-Type", "text/html")
            if s.path == "/set": s.send_header("Set-Cookie", "kept=yes; Max-Age=86400")
            body = PAGES.get(s.path, f"<title>C</title><p>cookie sent: {s.headers.get('Cookie')}</p>").encode()
        s.send_header("Content-Length", str(len(body))); s.end_headers(); s.wfile.write(body)
    def log_message(s, *a): pass
http.server.ThreadingHTTPServer(("127.0.0.1", 8879), H).serve_forever()
P
python3 $D/c.py & srv=$!; sleep 1
U=http://127.0.0.1:8879
printf 'hello file' > $D/note.txt
L look $U/up >/dev/null; out=$(L upload css:#f $D/note.txt); echo "$out"
L wait "got note.txt" --now --timeout 5 >/dev/null; out=$(L find "got note.txt")
case "$out" in *"got note.txt, 10 bytes, text hello file"*) yes 0 "upload: the page has the file's name, size and text" ;; *) yes 1 "upload" "$out" ;; esac
L look $U/down >/dev/null; L click "Get it"
for _ in $(seq 20); do [ "$(cat $D/dl/smoke-file.bin 2>/dev/null | wc -c)" -ge 10240 ] && break; sleep 0.5; done
python3 -c 'import sys; sys.exit(open(sys.argv[1], "rb").read() != bytes(range(256)) * 40)' $D/dl/smoke-file.bin
yes $? "download: the file arrived whole" "$(L downloads; ls -l $D/dl)"
L look $U/shot >/dev/null; rm -f $D/shot.png; L shot $D/shot.png
out=$(python3 cloud/mac/pngtest.py $D/shot.png 2>&1); yes $? "shot: the picture is the page ($out)" ""
L look $U/set >/dev/null
# Whose is a WebKit process? Run 52010189845: 10 ran before quit with three network
# processes among them, and lite listed 4: other programs of the machine start WebKit too.
# macOS names the program answerable for each process; lite's helpers share lite's.
resp() { python3 -c 'import ctypes,sys
f=ctypes.CDLL(None).responsibility_get_pid_responsible_for_pid; f.restype=ctypes.c_int
print(f(ctypes.c_int(int(sys.argv[1]))))' "$1" 2>/dev/null; }
litepid=$(pgrep -x lite | head -1); mineresp=$(resp "$litepid")
all=$(webkit | grep -vxF "${before:-none}"); first=""; echo "--- WebKit processes: pid, answerable pid (lite $litepid answers to $mineresp)"
for p in $all; do r=$(resp $p); echo "$p $r $(ps -o comm= -p "$r" 2>/dev/null | cut -c1-90)"; { [ "$r" = "$mineresp" ] || [ "$r" = "$litepid" ]; } && first="$first $p"; done
echo "--- before quit"; ps -o pid,ppid,lstart,comm -p $(echo $first | tr ' ' ,) 2>&1 | cut -c1-200; L quit >/dev/null
# After quit the first lite's WebKit processes must go too (10 s). What stays is named,
# and is not counted against the kill test below.
for _ in $(seq 20); do
  stale=""; for p in $first; do kill -0 "$p" 2>/dev/null && stale="$stale $p"; done
  [ -z "$stale" ] && break; sleep 0.5
done
echo "--- at quit: lite's list, then what ran"; grep -a "quit helpers" $LITE_RUNTIME_DIR/lite.log | tail -12; ps -o pid,lstart,comm -p $(echo $first | tr ' ' ,) 2>&1 | cut -c1-200
[ -z "$stale" ]; yes $? "nothing of WebKit's is left 10 s after quit ($(echo $first | wc -w | tr -d ' ') were running)" "$(ps -o pid,ppid,lstart,command -p $(echo $stale | tr ' ' ,) 2>&1 | cut -c1-220)"
out=$(L look $U/get)
case "$out" in *"kept=yes"*) yes 0 "a cookie outlives quit" ;; *) yes 1 "a cookie outlives quit" "$out" ;; esac
# Killed: lite, its page, network and graphics processes must all go. The ones that were
# there before this script started lite are not lite's.
lite=$(cat "$LITE_RUNTIME_DIR/ui.pid" 2>/dev/null); kill -0 "$lite" 2>/dev/null; yes $? "lite runs before it is killed" "no process '$lite'"
lr=$(resp "$lite"); mine=""
for p in $(webkit | grep -vxF "${before:-none}" | grep -vxF "$(echo $stale | tr ' ' '\n')"); do
  r=$(resp $p); if [ "$r" = "$lr" ] || [ "$r" = "$lite" ]; then mine="$mine $p"; else echo "not lite's: $p answers to $r $(ps -o comm= -p "$r" 2>/dev/null | cut -c1-80), started $(ps -o lstart= -p $p)"; fi
done
[ -n "$lite" ] && kill -9 "$lite"
for _ in $(seq 20); do
  left=""; for p in $lite $mine; do kill -0 "$p" 2>/dev/null && left="$left $p"; done
  [ -z "$left" ] && break; sleep 0.5
done
[ -n "$mine" ]; yes $? "WebKit's processes were found ($(echo $mine | wc -w | tr -d ' '))" "none"
[ -z "$left" ]; yes $? "nothing is left running 10 s after kill -9 of lite" "$(ps -o pid,ppid,lstart,command -p $(echo $left | tr ' ' ,) 2>&1 | cut -c1-220); now $(date)"
kill $srv
L look about:blank >/dev/null; L quit
sleep 1
echo "--- lite.log"; tail -40 "$LITE_RUNTIME_DIR/lite.log"
echo "SMOKE: $([ $bad = 0 ] && echo passed || echo FAILED)"
exit $bad
