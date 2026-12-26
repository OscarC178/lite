"""Plain WebKit baseline for T3: one window, one WebView with WebKit's defaults, the
same scroll script as lite (passed in SCROLL_JS). Prints the frame gaps as a JSON list.
  python3 bench/plain_scroll.py PAGE_URL default|off
Run inside its own systemd scope (tests/run.py does this)."""
import os, sys, json, gi
gi.require_version('Gtk', '4.0'); gi.require_version('WebKit', '6.0')
from gi.repository import Gtk, WebKit, GLib

page, gpu = sys.argv[1], sys.argv[2]
Gtk.init()
w = Gtk.Window(title='plain-webkit-t3'); w.set_default_size(1280, 800)
v = WebKit.WebView()
if gpu == 'off':
    v.get_settings().set_hardware_acceleration_policy(WebKit.HardwareAccelerationPolicy.NEVER)
w.set_child(v); w.present()
loop = GLib.MainLoop()


def done(o, r):
    try:
        val = o.call_async_javascript_function_finish(r)
        print(val.to_json(0))
    except Exception as e:
        print('error', e)
    loop.quit()


def run():
    v.call_async_javascript_function(os.environ['SCROLL_JS'], -1, None, None, None, None, done)
    return False


def loaded(_v, ev):
    if ev == WebKit.LoadEvent.FINISHED:
        GLib.timeout_add(3000, run)   # same 3 s settle as the lite side


v.connect('load-changed', loaded)
v.load_uri(page)
GLib.timeout_add_seconds(50, loop.quit)
loop.run()
