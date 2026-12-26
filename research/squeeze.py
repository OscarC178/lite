"""What is a page's memory made of, and how small can an AWAKE page be squeezed?
arg: full | no3p (block other companies' scripts) | nojs. Run inside: systemd-run --user --scope -p Delegate=yes"""
import os,sys,json,time,re,gi
here=os.path.dirname(os.path.abspath(__file__)); sys.path.insert(0,here)
from mem import tree
gi.require_version('Gtk','4.0'); gi.require_version('WebKit','6.0')
from gi.repository import Gtk,WebKit,GLib
mode=sys.argv[1]
U=['about:blank','https://en.wikipedia.org/wiki/London','https://www.bbc.co.uk/news','https://github.com/servo/servo','https://stackoverflow.com/questions','https://www.imdb.com/']
CG='/sys/fs/cgroup'+open('/proc/self/cgroup').read().strip().split('::')[1]
def wr(p,v):
    with open(p,'w') as f: f.write(v)
os.mkdir(CG+'/main')
for p in open(CG+'/cgroup.procs').read().split(): wr(CG+'/main/cgroup.procs',p)
wr(CG+'/cgroup.subtree_control','+memory')
def comm(p):
    try: return open(f'/proc/{p}/comm').read()
    except OSError: return ''
def webs(): return {p for p in tree(os.getpid()) if comm(p).startswith('WebKitWebProc')}
def parts(p):
    """MB by kind: code (program files), gfx (shared/graphics buffers), data (page content, JS, styles); plus swapped."""
    d=dict(code=0,gfx=0,data=0,swapped=0); k='data'
    for l in open(f'/proc/{p}/smaps'):
        if re.match(r'^[0-9a-f]+-[0-9a-f]+ ',l):
            n=l.split(None,5)[5].strip() if len(l.split(None,5))>5 else ''
            k='gfx' if ('memfd' in n or '/dev/' in n or 'SYSV' in n) else 'code' if n.startswith('/') else 'data'
        elif l.startswith('Pss:'): d[k]+=int(l.split()[1])
        elif l.startswith('SwapPss:'): d['swapped']+=int(l.split()[1])
    return {a:round(b/1024) for a,b in d.items()}
def zr(): z=open('/sys/block/zram0/mm_stat').read().split(); return int(z[0]),int(z[1])
Gtk.init(); ses=WebKit.NetworkSession.new_ephemeral()
m=WebKit.MemoryPressureSettings.new(); m.set_memory_limit(250); m.set_conservative_threshold(.3); m.set_strict_threshold(.5); m.set_poll_interval(2)
ctx=WebKit.WebContext(memory_pressure_settings=m); ctx.set_cache_model(WebKit.CacheModel.DOCUMENT_VIEWER)
ucm=WebKit.UserContentManager(); w=Gtk.Window(title='wk-squeeze'); w.set_default_size(1280,800); st=Gtk.Stack(); w.set_child(st); w.present(); c=GLib.MainContext.default()
def spin(sec,cond=lambda:False):
    e=time.time()+sec; GLib.timeout_add(20,lambda:time.time()<e+1)
    while time.time()<e and not cond(): c.iteration(True)
if mode=='no3p':
    ok=[0]; fs=WebKit.UserContentFilterStore.new('/tmp/claude-1000/s/593160274444/scratchpad/b/f3')
    def done(o,a): ucm.add_filter(o.save_finish(a)); ok[0]=1
    fs.save('x',GLib.Bytes.new(json.dumps([{"trigger":{"url-filter":".*","resource-type":["script"],"load-type":["third-party"]},"action":{"type":"block"}}]).encode()),None,done); spin(5,lambda:ok[0])
SCR='''const g=[];let t=performance.now(),n=0;return await new Promise(r=>{const f=x=>{const y=performance.now();g.push(y-t);t=y;scrollBy(0,60);if(++n<120)requestAnimationFrame(f);else{scrollTo(0,0);g.sort((a,b)=>a-b);r(Math.round(g[60])+"/"+Math.round(g[114])+"/"+Math.round(g[119]))}};requestAnimationFrame(f)})'''
def scroll(v):
    o=[None]
    def cb(s,r):
        try: o[0]=s.call_async_javascript_function_finish(r).to_string()
        except Exception as e: o[0]='err '+str(e)[:40]
    v.call_async_javascript_function(SCR,-1,None,'agent',None,None,cb); spin(20,lambda:o[0]); return o[0]
for u in U:
    old=webs(); v=WebKit.WebView(web_context=ctx,network_session=ses,user_content_manager=ucm); s=v.get_settings()
    s.set_hardware_acceleration_policy(WebKit.HardwareAccelerationPolicy.NEVER)
    if mode=='nojs': s.set_enable_javascript_markup(False)
    st.add_child(v); st.set_visible_child(v); v.load_uri(u); new=[set()]
    def got(): new[0]=webs()-old; return bool(new[0])
    spin(5,got); cg=f'{CG}/t{time.time_ns()}'; os.mkdir(cg)
    for p in new[0]: wr(cg+'/cgroup.procs',str(p))
    spin(12); ps=webs()-old; p=max(ps,key=lambda q:sum(parts(q).values())) if ps else None
    if not p: print(mode,u,'no process'); continue
    if open(f'/proc/{p}/cgroup').read().find(os.path.basename(cg))<0: wr(cg+'/cgroup.procs',str(p))
    a=parts(p); f1=scroll(v); z0=zr()
    try: wr(cg+'/memory.reclaim','2G')
    except OSError: pass
    z1=zr(); b=parts(p); f2=scroll(v); spin(4); e=parts(p); f3=scroll(v)
    ratio=round((z1[1]-z0[1])/max(1,z1[0]-z0[0]),2)
    tot=lambda d:d['code']+d['gfx']+d['data']+round(d['swapped']*ratio)
    print(mode,u[:45],'| before',tot(a),a,'| squeezed',tot(b),b,'ratio',ratio,'| after use',tot(e),e,'| frame ms mid/p95/worst before',f1,'just after',f2,'settled',f3,flush=True)
    v.terminate_web_process(); st.remove(v); v=None; spin(.5)
for d in os.listdir(CG):
    if d.startswith('t') and os.path.isdir(CG+'/'+d): wr(CG+'/'+d+'/cgroup.kill','1')
os._exit(0)
