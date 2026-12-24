import math, random, itertools
from collections import Counter, defaultdict
random.seed(11)
def F(c,L): return c if c<=L else L*(1+math.log(c/L))
def spearman(a,b):
    ks=list(a); ra={k:i for i,k in enumerate(sorted(ks,key=lambda k:-a[k]))}; rb={k:i for i,k in enumerate(sorted(ks,key=lambda k:-b[k]))}
    n=len(ks); return 1-6*sum((ra[k]-rb[k])**2 for k in ks)/(n*(n*n-1))
print("== L choice, by site size")
for total in (2000,20000,120000):
    N=2000 if total>5000 else 300; w=[1/i for i in range(1,N+1)]
    raw=Counter(); pref=defaultdict(int); cw=[1/i for i in range(1,301)]
    for s in random.choices(range(N),w,k=total):
        p=("c",random.choices(range(300),cw)[0]) if random.random()<.6 else ("h",random.randrange(max(200,total//6)))
        raw[s]+=1; pref[(s,p)]+=1
    for L in (5,10,20,50):
        rk=defaultdict(float)
        for (s,p),n in pref.items(): rk[s]+=F(n,L)
        top=[s for s,_ in raw.most_common(50)]
        t10=sorted(rk.values(),reverse=True)[9]; need=math.ceil(t10/F(432000,L))
        print(f"  reads/day {total} L={L}: max per prefix {F(432000,L):.0f}, 10th place {t10:.0f}, prefixes needed {need}, top50 spearman {spearman({s:raw[s] for s in top},{s:rk[s] for s in top}):.3f}, min ratio top50 {min(rk[s]/raw[s] for s in top):.2f}")
print("== anomaly: 24 h rule raw>=300 and trusted/raw<0.25 (L=10)")
print("  steady 49/min one prefix after hours:",next(h for h in range(1,25) if 49*60*h>=300 and F(49*60*h,10)/(49*60*h)<.25))
for pf in (1,10,50,200): 
    x=70560; print("  attack 70,560/day over",pf,"prefixes ratio %.3f"%(pf*F(x/pf,10)/x))
for pf,x in ((1,300),(3,1000),(20,5000),(300,5000)): print("  genuine: ",x,"reads from",pf,"prefixes ratio %.2f"%(pf*F(x/pf,10)/x))
print("== coalescing: exhaustive interleavings")
# events: N requests, each = [change data, enqueue] atomic at commit; worker: claim, read, finish
def explore(policy):
    bad=[];seen=set()
    def go(st,trace):
        ver,job,run,left=st   # job None/'pending'/'running'; run=(dirty,readver or None)
        if st in seen: return
        seen.add(st); moves=0
        applied=done.get(st)
        if left:
            moves=1; v=ver+1
            if job is None: go2((v,'pending',(False,None),left-1),trace+['req'],st)
            elif job=='pending': go2((v,job,run,left-1),trace+['req'],st)
            else: go2((v,job,((policy=='dirty') or run[0],run[1]),left-1),trace+['req'],st)
        if job=='pending': moves=1; go2((ver,'running',(False,None),left),trace+['claim'],st)
        if job=='running' and run[1] is None: moves=1; go2((ver,job,(run[0],ver),left),trace+['read'],st)
        if job=='running' and run[1] is not None:
            moves=1; nxt=(ver,'pending',(False,None),left) if run[0] else (ver,None,(False,None),left)
            go2(nxt,trace+['finish'],st,run[1])
        if not moves and applied!=ver: bad.append((trace,applied,ver))
    def go2(n,trace,prev,app=None):
        a=app if app is not None else done.get(prev)
        n2=n
        key=(n2,a)
        if key in seen2: return
        seen2.add(key); done[n2]=a; seen.discard(n2); go(n2,trace)
    done={};seen2=set(); s=(0,None,(False,None),4); done[s]=0; go(s,[]); return bad,len(seen2)
for p in ("drop","dirty"): b,n=explore(p); print("  ",p,"states",n,"lost updates",len(b),b[0] if b else "")
print("== paragraph ids for pasted text")
V=["w%d"%i for i in range(1500)]
def tri(s): s="  "+s+" "; return {s[i:i+3] for i in range(len(s)-2)}
def sim(a,b): A,B=tri(a),tri(b); return len(A&B)/len(A|B)
syl="ta la nguoi co mot khong nay do cua va trong thi den ra vao len xuong nhin noi nghe thay biet lam di ve tay mat dau tim kiem dao khi linh truoc sau tren duoi hai ba bon nam sau bay tam chin muoi trang den do xanh vang gio mua nang tuyet nui song bien troi dat".split()
def para(): return " ".join(random.choice(syl) for _ in range(random.randint(8,60)))
def lcs(a,b):
    n,m=len(a),len(b);d=[[0]*(m+1) for _ in range(n+1)]
    for i in range(n-1,-1,-1):
        for j in range(m-1,-1,-1): d[i][j]=d[i+1][j+1]+1 if a[i]==b[j] else max(d[i+1][j],d[i][j+1])
    i=j=0;r=[]
    while i<n and j<m:
        if a[i]==b[j]: r.append((i,j));i+=1;j+=1
        elif d[i+1][j]>=d[i][j+1]: i+=1
        else: j+=1
    return r
def match(old,new,th=.6):
    P=lcs(old,new); out=dict((j,i) for i,j in P); B=[(-1,-1)]+P+[(len(old),len(new))]
    for (i0,j0),(i1,j1) in zip(B,B[1:]):
        O=range(i0+1,i1);W=range(j0+1,j1)
        if not O or not W: continue
        # best increasing assignment by similarity (dynamic programming)
        O=list(O);W=list(W);S=[[max(0,sim(old[a],new[b])) for b in W] for a in O]
        D=[[0]*(len(W)+1) for _ in range(len(O)+1)]
        for a in range(len(O)-1,-1,-1):
            for b in range(len(W)-1,-1,-1):
                g=S[a][b] if S[a][b]>=th else -1
                D[a][b]=max(D[a+1][b],D[a][b+1],(g+D[a+1][b+1]) if g>0 else 0)
        a=b=0
        while a<len(O) and b<len(W):
            g=S[a][b] if S[a][b]>=th else -1
            if g>0 and abs(D[a][b]-(g+D[a+1][b+1]))<1e-12: out[W[b]]=O[a];a+=1;b+=1
            elif D[a][b]==D[a+1][b]: a+=1
            else: b+=1
    return out
for frac in (.05,.15,.3):
    right=lost=wrong=tot=0
    for _ in range(40):
        old=[para() for _ in range(80)]; new=[];truth={}
        for i,p in enumerate(old):
            r=random.random()
            if r<.04: continue            # deleted
            if r<.08: new.append(para())   # inserted before
            ws=p.split()
            if random.random()<.5: ws=[random.choice(syl) if random.random()<frac else w for w in ws]
            truth[len(new)]=i; new.append(" ".join(ws))
        m=match(old,new)
        for j in range(len(new)):
            t=truth.get(j); g=m.get(j)
            if t is None: wrong+=g is not None; continue
            tot+=1; right+=g==t; lost+=g is None; wrong+=(g is not None and g!=t)
    print(f"  half the paragraphs with {frac:.0%} of words changed: kept {right/tot:.3f} lost {lost/tot:.3f} wrong {wrong}")
