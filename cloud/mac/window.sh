#!/usr/bin/env bash
# cloud/mac/window.sh: a person at the window. Real mouse clicks and keys (cliclick) on a
# shown tab, and pictures of the screen in /tmp/window. Needs a logged-in Mac with nothing
# else in front, and leave for the terminal to control the computer.
cd "$(dirname "$0")/../.." || exit 1
D=/tmp/window; mkdir -p $D; rm -f $D/*.png
export LITE_RUNTIME_DIR=$D/rt LITE_PROFILE=$D/profile
cat > $D/t.html <<'P'
<title>Window</title><style>body{margin:0}input{display:block;width:100%;height:220px;font-size:60px;box-sizing:border-box}button{width:100%;height:240px;font-size:40px}</style>
<input id=i oninput="o.textContent='typed '+i.value"><button onclick="o.textContent='pressed '+(++n);">Press</button>
<p id=o>nothing yet</p><p id=w>no wheel</p><script>let n=0;addEventListener('wheel',e=>w.textContent='wheel seen')</script>
<div style="height:3000px"></div>
P
python3 -m http.server 8878 -d $D >/dev/null 2>&1 & srv=$!
L() { cloud/run-headless.sh -- timeout 60 target/release/litectl "$@" 2>&1; }
see() { L find "$1" | grep -q "$1" && echo "WINDOW ok: $2" || { echo "WINDOW no: $2"; bad=1; }; }
bad=0
L open http://127.0.0.1:8878/t.html | tail -3; sleep 2
osascript -e 'tell application "System Events" to get {name, frontmost, position of window 1, size of window 1} of (first process whose name is "lite")' 2>&1
screencapture -x $D/1-start.png
cliclick c:512,250; sleep 1; cliclick t:hello; sleep 1
see "typed hello" "click in a field and type"
cliclick c:512,480; sleep 1
see "pressed 1" "click a button"
screencapture -x $D/2-used.png
L open http://127.0.0.1:8878/t.html?second | tail -1; L tab 2 | tail -2; sleep 1; screencapture -x $D/3-second.png
L tab 1 | tail -2; sleep 1; screencapture -x $D/4-first-again.png
cliclick kd:cmd t:l ku:cmd; sleep 1; cliclick t:127.0.0.1:8878/t.html?bar kp:return; sleep 3
L tabs --long | grep -q "bar" && echo "WINDOW ok: address bar by keyboard" || { echo "WINDOW no: address bar by keyboard"; bad=1; }
screencapture -x $D/5-bar.png
# The page's process ends: lite's own "This page crashed" box must be seen, then a reload.
p=$(L mem | sed -n 's/.*"id":1,.*"pid":\([0-9]*\).*/\1/p' | head -1); kill -9 "$p"; sleep 2; screencapture -x $D/6-crashed.png
L reload 1 | tail -1; sleep 2; screencapture -x $D/7-reloaded.png
# GTK's own text is in no list a script can ask for: it is read off the picture. The same
# reader must find the page's words in an earlier one, else it says nothing about the box.
words() { swift cloud/mac/ocr.swift "$1" 2>&1; }
words $D/2-used.png > $D/2.txt; words $D/6-crashed.png > $D/6.txt
grep -qi "pressed" $D/2.txt && echo "WINDOW ok: words read off a picture" || { echo "WINDOW no: words read off a picture"; head -5 $D/2.txt; bad=1; }
grep -qi "page crashed" $D/6.txt && echo "WINDOW ok: the box \"This page crashed\" is seen" || { echo "WINDOW no: the box \"This page crashed\" is seen"; head -20 $D/6.txt; bad=1; }
see "nothing yet" "a crashed page comes back with reload"
L tabs | tail -8; L quit | tail -1; kill $srv
tail -15 $D/rt/lite.log
exit $bad
