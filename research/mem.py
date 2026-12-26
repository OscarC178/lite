"""Shared helper: total PSS (fair share of RAM, MB) of a process and all its descendants."""
import os
def tree(root):
    kids={}
    for p in os.listdir('/proc'):
        if p.isdigit():
            try: pp=int(open(f'/proc/{p}/stat').read().rsplit(')',1)[1].split()[1]); kids.setdefault(pp,[]).append(int(p))
            except Exception: pass
    out=[];st=[root]
    while st:
        x=st.pop(); out.append(x); st+=kids.get(x,[])
    return out
def report(root):
    d={}
    for p in tree(root):
        try:
            n=open(f'/proc/{p}/comm').read().strip()
            t=dict(l.split(':',1) for l in open(f'/proc/{p}/smaps_rollup').read().splitlines()[1:])
            v=(int(t['Pss'].split()[0])+int(t['SwapPss'].split()[0]))/1024
            d.setdefault(n,[]).append(round(v))
        except Exception: pass
    return round(sum(sum(v) for v in d.values())),d
