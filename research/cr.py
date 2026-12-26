"""Same five pages in a clean, throwaway-profile Chromium."""
import subprocess,time,tempfile,sys,os,re
sys.path.insert(0,os.path.dirname(os.path.abspath(__file__)))
from mem import report
src=open(os.path.join(os.path.dirname(os.path.abspath(__file__)),'wk.py')).read()
P=re.findall(r"'(https[^']+)'",src.split('P=[')[1].split(']')[0])
prof=tempfile.mkdtemp(dir=os.path.dirname(os.path.abspath(__file__)))
a=['/usr/bin/chromium',f'--user-data-dir={prof}','--no-first-run']
p=subprocess.Popen(a+[P[0]],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL)
try:
    for n in range(1,6):
        time.sleep(15); print('chromium',n,'tabs',*report(p.pid),flush=True)
        if n<5: subprocess.run(a+[P[n]],stdout=subprocess.DEVNULL,stderr=subprocess.DEVNULL,timeout=20)
finally:
    p.terminate(); p.wait(20)
