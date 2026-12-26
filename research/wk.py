"""Measure WebKitGTK memory. args: mode(tabs|nojs|checks)"""
import sys,os,gi
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from mem import report
gi.require_version('Gtk','4.0'); gi.require_version('WebKit','6.0')
from gi.repository import Gtk,WebKit,GLib
mode=sys.argv[1]; out=os.path.dirname(os.path.abspath(__file__))
P=['https://en.wikipedia.org/wiki/London','https://www.bbc.co.uk/news','https://github.com/servo/servo','https://www.youtube.com/watch?v=aqz-KE-bpKQ','https://www.amazon.co.uk/']
C=['https://demo.turnstile.workers.dev/','https://accounts.google.com/']
urls=C if mode=='checks' else P
Gtk.init(); ses=WebKit.NetworkSession.new_ephemeral()
w=Gtk.Window(title='wk-test'); w.set_default_size(1280,800); nb=Gtk.Notebook(); w.set_child(nb); w.present()
loop=GLib.MainLoop(); i=0; views=[]
def add():
    v=WebKit.WebView(network_session=ses); v.get_settings().set_enable_javascript(mode!='nojs')
    views.append(v); nb.append_page(v,None); nb.set_current_page(-1); v.load_uri(urls[len(views)-1])
    GLib.timeout_add_seconds(15,measure)
def measure():
    v=views[-1]; t,d=report(os.getpid()); print(mode,len(views),'tabs',t,'MB',d,'|',v.get_title(),v.get_uri()[:80],flush=True)
    def shot(o,r):
        try: o.get_snapshot_finish(r).save_to_png(f'{out}/{mode}{len(views)}.png')
        except Exception as e: print('shot',e)
        if len(views)<len(urls): add()
        else: loop.quit()
    v.get_snapshot(WebKit.SnapshotRegion.VISIBLE,WebKit.SnapshotOptions.NONE,None,shot); return False
add(); GLib.timeout_add_seconds(150,loop.quit); loop.run()
