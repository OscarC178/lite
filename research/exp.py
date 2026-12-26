"""One config, three pages, each loaded ALONE. Prints MB for page process, network process and shell."""
import sys,os,json,gi,time
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from mem import report
gi.require_version('Gtk','4.0'); gi.require_version('WebKit','6.0')
from gi.repository import Gtk,WebKit,GLib
flags=set(sys.argv[2].split(',')); here=os.path.dirname(os.path.abspath(__file__))
P=['https://en.wikipedia.org/wiki/London','https://www.bbc.co.uk/news','https://github.com/servo/servo']
AD='doubleclick.net googlesyndication.com google-analytics.com googletagmanager.com scorecardresearch.com chartbeat.com chartbeat.net optimizely.com amazon-adsystem.com adnxs.com criteo.com permutive.com permutive.app taboola.com outbrain.com hotjar.com facebook.net quantserve.com imrworldwide.com newrelic.com nr-data.net sentry.io tiqcdn.com'.split()
Gtk.init(); ses=WebKit.NetworkSession.new_ephemeral()
kw={}
if 'limit' in flags:
    m=WebKit.MemoryPressureSettings.new(); m.set_memory_limit(250); m.set_conservative_threshold(.3); m.set_strict_threshold(.5); m.set_poll_interval(2); kw['memory_pressure_settings']=m
ctx=WebKit.WebContext(**kw)
if 'viewer' in flags: ctx.set_cache_model(WebKit.CacheModel.DOCUMENT_VIEWER)
ucm=WebKit.UserContentManager(); loop=GLib.MainLoop(); w=Gtk.Window(title='wk-exp'); w.set_default_size(1280,800); w.present()
res=[]; i=[0]; cur=[None]
def nxt():
    if cur[0]: cur[0].terminate_web_process()
    if i[0]==len(P): print(sys.argv[1].ljust(12),res,'page total',sum(r[0] for r in res),flush=True); loop.quit(); return False
    v=WebKit.WebView(web_context=ctx,network_session=ses,user_content_manager=ucm); s=v.get_settings()
    if 'noaccel' in flags: s.set_hardware_acceleration_policy(WebKit.HardwareAccelerationPolicy.NEVER)
    if 'noimg' in flags: s.set_auto_load_images(False)
    cur[0]=v; w.set_child(v); v.load_uri(P[i[0]]); GLib.timeout_add_seconds(13,meas); return False
def meas():
    t,d=report(os.getpid()); res.append((max(d.get('WebKitWebProces',[0])),sum(d.get('WebKitNetworkPr',[0])),sum(d.get('python3',[0])))); i[0]+=1; nxt(); return False
if 'adblock' in flags:
    st=WebKit.UserContentFilterStore.new(here+'/filters')
    r=[{"trigger":{"url-filter":"^https?://([^/]+\\.)?"+d.replace('.','\\.')+"[/:]"},"action":{"type":"block"}} for d in AD]
    def done(o,a): ucm.add_filter(o.save_finish(a)); nxt()
    st.save('ads',GLib.Bytes.new(json.dumps(r).encode()),None,done)
else: nxt()
loop.run()
