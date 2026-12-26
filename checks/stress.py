# Tries to make the dead-page sweep end a page that is in use. Local pages only, on 127.0.0.2-9 (each counts as a site).
# usage: stress.py [seconds]     env LITE_NAV_LEFTOVERS=off to compare
import sys,os,time,random,threading,http.server,json,glob
A=os.path.dirname(os.path.realpath(__file__))+'/../app'; sys.path.insert(0,A+'/tests'); import lite as T
PORT=18753; seen=[]
class H(http.server.BaseHTTPRequestHandler):
    protocol_version='HTTP/1.1'
    def go(s,b,t='text/html',c=200):
        s.send_response(c); s.send_header('content-type',t); s.send_header('content-length',str(len(b))); s.end_headers(); s.wfile.write(b)
    def do_GET(s):
        p=s.path; host=s.headers.get('host','').split(':')[0]
        if p.startswith('/slow'): time.sleep(2.5)                       # between two pages for a long time
        if p=='/sw.js': return s.go(b"self.addEventListener('install',e=>self.skipWaiting());self.addEventListener('activate',e=>e.waitUntil(clients.claim()));self.addEventListener('fetch',e=>{if(e.request.url.endsWith('/viasw'))e.respondWith(new Response('from worker'))})",'text/javascript')
        if p=='/viasw': return s.go(b'from server','text/plain')
        if p=='/frame': return s.go(b'<p>frame ok</p>')
        other='127.0.0.%d'%random.randint(2,9)
        s.go(f'''<title>{p}@{host}</title><h1>Page {p} at {host}</h1><a href="http://{other}:{PORT}/p{random.randint(1,999)}">Go plain</a> <a href="http://{other}:{PORT}/slow{random.randint(1,999)}">Go slow</a> <a href="http://{other}:{PORT}/sw{random.randint(1,999)}">Go worker</a> <button id=b onclick="document.getElementById('o').textContent='clicked '+(++n)">Press</button><p id=o>none</p>
<p id=w>worker unknown</p><iframe src="http://{other}:{PORT}/frame"></iframe><script>var n=0;var big=new Array(3e5).fill(1.5);
{"navigator.serviceWorker&&navigator.serviceWorker.register('/sw.js').then(()=>navigator.serviceWorker.ready).then(()=>setInterval(()=>fetch('/viasw').then(r=>r.text()).then(t=>w.textContent=t),300)).catch(e=>w.textContent='no worker: '+e)" if p.startswith('/sw') else ''}</script>'''.encode())
    def log_message(s,*a): pass
    def handle(s):
        try: super().handle()
        except (BrokenPipeError,ConnectionResetError): pass
class S(http.server.ThreadingHTTPServer): daemon_threads=True
for i in range(2,10): threading.Thread(target=S((f'127.0.0.{i}',PORT),H).serve_forever,daemon=True).start()
secs=int(sys.argv[1]) if len(sys.argv)>1 else 90; random.seed(int(os.environ.get('SEED','7')))
l=T.Lite('stress',['about:blank'],env={'LITE_LOG_TIME':'on','LITE_NAV_LEFTOVERS':os.environ.get('LITE_NAV_LEFTOVERS','on')}); bad=[]; n=0; clicks=[]; procs=[]
def webs():
    o=0
    for f in glob.glob(l.cgroup+'/**/cgroup.procs',recursive=True):
        try:
            for p in open(f).read().split(): o+=open(f'/proc/{p}/comm').read().startswith('WebKitWebPro')
        except OSError: pass
    return o
import subprocess
CT=A+'/target/release/litectl'
def ct(*a):
    r=subprocess.run([CT,*map(str,a)],env=dict(os.environ,LITE_RUNTIME_DIR=l.rt),capture_output=True,text=True,timeout=25); return r.stdout+r.stderr
def st(): return {t['id']:t.get('state') for t in l.ctl('tabs').get('tabs',[])}
stuck=0
try:
    for i in range(3): l.ctl('open',f'http://127.0.0.{i+2}:{PORT}/p{i}'); time.sleep(1.5)
    ids=[t['id'] for t in l.ctl('tabs')['tabs'] if '127.0.0' in json.dumps(t)]; end=time.time()+secs; assert len(ids)==3,ids
    while time.time()<end:
        i=random.choice(ids); ct('tab',i); k=random.choice(['plain','plain','plain','slow','worker']); n+=1
        r=ct('click','Go '+k)
        if 'error' in r: bad.append(('go',k,r[:300])); ct('open',f'http://127.0.0.3:{PORT}/p0'); continue
        if k=='slow':
            if random.random()<.4: continue                             # leave it half-way and go to another tab
            time.sleep(3.4)
        else: time.sleep(random.choice([.2,.5,.9,1.1,1.5]))              # some clicks land in the middle of a sweep
        t=time.time(); c=ct('click','Press'); ms=(time.time()-t)*1000; clicks.append(ms)
        if ms>400: print('SLOW',round(ms),k,'at',time.strftime('%T',time.localtime(t)),'page',n,'tab',i,c[:700].replace('\n',' | '),'LOG',open(T.RUN+'/stress.log').read().splitlines()[-6:],flush=True)
        if 'clicked 1' not in c: bad.append(('press',k,c[:300]))
        if k=='worker':
            time.sleep(1.5); rd=ct('read'); w='worker' if 'from worker' in rd else 'server' if 'from server' in rd else 'none'
            seen.append(w)
        procs.append(webs()); s=st()
        if 'crashed' in s.values(): bad.append(('crashed',k,str(s))); break
    pass
except subprocess.TimeoutExpired as e:
    print('HANG',e.cmd[1:],'page',n,flush=True); bad.append(('hang',str(e.cmd[1:]),''))
    import shutil; shutil.copy(T.RUN+'/stress.log',os.path.dirname(os.path.realpath(__file__))+f'/hang-{int(time.time())}.log')
try:
    time.sleep(4); log=open(T.RUN+'/stress.log').read()
    ev=dict(x.split() for x in open(l.cgroup+'/memory.events').read().splitlines())
    clicks.sort(); print(json.dumps(dict(pages=n,faults=len(bad),first=bad[:4],ended=log.count('sweep: ended'),procs_max=max(procs),procs_end=webs(),oom=ev['oom_kill'],
      worker_replies={x:seen.count(x) for x in set(seen)},click_ms=dict(mid=round(clicks[len(clicks)//2]),p95=round(clicks[int(len(clicks)*.95)]),worst=round(clicks[-1])),states=st()),indent=1))
finally: l.stop()
