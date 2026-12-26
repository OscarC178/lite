"""15 real tabs: 1 awake, up to 3 recent ones frozen + squeezed, rest asleep. Runs in its own delegated cgroup."""
import os,sys,json,time,gi
here=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,here)
from mem import tree
gi.require_version('Gtk','4.0'); gi.require_version('WebKit','6.0')
from gi.repository import Gtk,WebKit,GLib
U='''https://en.wikipedia.org/wiki/London https://www.bbc.co.uk/news https://github.com/servo/servo https://news.ycombinator.com/ https://www.theguardian.com/uk
https://developer.mozilla.org/en-US/docs/Web/HTML https://stackoverflow.com/questions https://www.gov.uk/ https://www.reuters.com/ https://docs.rs/gtk4/latest/gtk4/
https://archlinux.org/ https://www.rust-lang.org/ https://www.imdb.com/ https://www.nhs.uk/ https://en.wikipedia.org/wiki/Rust_(programming_language)'''.split()
CG='/sys/fs/cgroup'+open('/proc/self/cgroup').read().strip().split('::')[1]
def wr(p,v):
    with open(p,'w') as f: f.write(v)
os.mkdir(CG+'/main'); 
for p in open(CG+'/cgroup.procs').read().split(): wr(CG+'/main/cgroup.procs',p)
wr(CG+'/cgroup.subtree_control','+memory')
def mb():
    r=s=0
    for p in tree(os.getpid()):
        try:
            t=dict(l.split(':',1) for l in open(f'/proc/{p}/smaps_rollup').read().splitlines()[1:]); r+=int(t['Pss'].split()[0]); s+=int(t['SwapPss'].split()[0])
        except Exception: pass
    z=open('/sys/block/zram0/mm_stat').read().split(); ratio=int(z[1])/int(z[0])
    return round(r/1024),round(s/1024),round((r+s*ratio)/1024)
def comm(p):
    try: return open(f'/proc/{p}/comm').read()
    except OSError: return ''   # process ended while we were looking
def webs(): return {p for p in tree(os.getpid()) if comm(p).startswith('WebKitWebProc')}
Gtk.init(); ses=WebKit.NetworkSession.new_ephemeral()
m=WebKit.MemoryPressureSettings.new(); m.set_memory_limit(250); m.set_conservative_threshold(.3); m.set_strict_threshold(.5); m.set_poll_interval(2)
ctx=WebKit.WebContext(memory_pressure_settings=m); ctx.set_cache_model(WebKit.CacheModel.DOCUMENT_VIEWER)
w=Gtk.Window(title='wk-15'); w.set_default_size(1280,800); st=Gtk.Stack(); w.set_child(st); w.present(); loop=GLib.MainLoop()
tabs=[]; c=GLib.MainContext.default()
def spin(sec,cond=lambda:False):
    e=time.time()+sec
    GLib.timeout_add(20,lambda:time.time()<e+1)
    while time.time()<e and not cond(): c.iteration(True)
def openv(u,state=None,n=0):
    old=webs(); v=WebKit.WebView(web_context=ctx,network_session=ses); v.get_settings().set_hardware_acceleration_policy(WebKit.HardwareAccelerationPolicy.NEVER)
    st.add_child(v); st.set_visible_child(v); cg=f'{CG}/t{time.time_ns()}'; os.mkdir(cg)
    if state: v.restore_session_state(state); v.go_to_back_forward_list_item(v.get_back_forward_list().get_current_item())
    else: v.load_uri(u)
    new=[set()]
    def got():
        new[0]=webs()-old; return bool(new[0])
    spin(5,got)
    for p in new[0]: wr(cg+'/cgroup.procs',str(p))
    return v,cg
def freeze(t):
    wr(t['cg']+'/cgroup.freeze','1')
    try: wr(t['cg']+'/memory.reclaim','2G')
    except OSError: pass   # "couldn't reclaim that much" is expected
def sleep(t):
    t['state']=t['v'].get_session_state(); wr(t['cg']+'/cgroup.freeze','0'); v=t['v']; v.terminate_web_process(); st.remove(v); t['v']=None; v=None; spin(.3)
def ready(v):
    d=[0]; v.evaluate_javascript('document.body.innerText.length',-1,None,None,None,lambda o,r:d.__setitem__(0,1)); return d
keep=int(sys.argv[1])
for u in U:
    if tabs: freeze(tabs[-1])
    live=[t for t in tabs if t['v']]
    while len(live)>keep: sleep(live.pop(0))
    v,cg=openv(u); tabs.append(dict(u=u,v=v,cg=cg)); spin(9)
    print(len(tabs),'tabs resident/swapped/real MB',mb(),(v.get_title() or 'NO TITLE')[:40],flush=True)
spin(6); print('FINAL keep',keep,mb(),flush=True)
if keep:
    t=tabs[-2]; a=time.time(); wr(t['cg']+'/cgroup.freeze','0'); st.set_visible_child(t['v']); d=ready(t['v']); spin(10,lambda:d[0]); print('wake frozen ms',round((time.time()-a)*1000),'ok',d[0],flush=True)
for k in (0,1,3):
    t=tabs[k]; a=time.time(); v,cg=openv(None,t['state']); spin(15,lambda:not v.is_loading() and v.get_estimated_load_progress()>=1); print('wake asleep ms',round((time.time()-a)*1000),v.get_title(),flush=True); v.terminate_web_process(); st.remove(v)
for d in os.listdir(CG):
    if d.startswith('t') and os.path.isdir(CG+'/'+d): wr(CG+'/'+d+'/cgroup.kill','1')
os._exit(0)
