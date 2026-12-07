# Classify the runnable (state R) threads in a worker-pool-sample.sh capture: main, the rayon global pool
# (threads that keep the binary name) and the named background pools. Usage: python3 -I worker-pool-threads.py <threads_TAG.raw>...
import re, sys, collections
for path in sys.argv[1:]:
    pid=int(open(path.replace('threads_','pid_').replace('.raw','.txt')).read().split('=')[1])
    samples=[]; cur=None; t0=None; ts=[]
    for line in open(path, errors='replace'):
        if line.startswith('T '):
            cur=[]; samples.append(cur); ts.append(float(line.split()[1])); continue
        m=re.match(r'^(\d+) \((.*)\) (\w) ', line)
        if m and cur is not None: cur.append((int(m.group(1)), m.group(2), m.group(3)))
    # A thread nobody named keeps the process's own name (the binary's, cut to 15 characters).
    binary=next(c for x in samples for t,c,s in x if t==pid)
    def klass(tid,c):
        if tid==pid: return 'main'
        if c==binary: return 'unnamed(rayon-global)'
        return re.sub(r'[-_ ]?\d+$','',c)
    bg=lambda k: k not in ('main','unnamed(rayon-global)')
    rows=[]
    for x in samples:
        cnt=collections.Counter(klass(t,c) for t,c,s in x if s=='R')
        rows.append(cnt)
    tot=lambda cn: sum(cn.values())
    named=lambda cn: sum(v for k,v in cn.items() if bg(k))
    print(path.split('/')[-1], 'samples',len(rows), 'span_s %.1f'%(ts[-1]-ts[0]))
    for label,fn in (('all R',tot),('named background R',named),('rayon-global R',lambda c:c.get('unnamed(rayon-global)',0))):
        vals=[fn(c) for c in rows]; h=collections.Counter(vals)
        print(' ',label,'max',max(vals),'samples>=2:',sum(1 for v in vals if v>=2),'hist',sorted(h.items())[:10])
    pk=max(range(len(rows)), key=lambda i: named(rows[i])); print('  peak-bg sample',dict(rows[pk]))
    pk=max(range(len(rows)), key=lambda i: tot(rows[i])); print('  peak-all sample @%.1fs'%(ts[pk]-ts[0]),dict(rows[pk]))
    gm=collections.defaultdict(int)
    for c in rows:
        for k,v in c.items(): gm[k]=max(gm[k],v)
    print('  per-class max R',dict(gm))
