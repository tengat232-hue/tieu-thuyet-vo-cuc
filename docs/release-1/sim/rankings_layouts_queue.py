import math, random, itertools, bisect, time
from collections import Counter, defaultdict
random.seed(20261224)
print("== 1 trusted reads f(c)=c for c<=L, L(1+ln(c/L)) above")
def f(c,L=50): return c if c<=L else L*(1+math.log(c/L))
for c in (1,50,100,500,5000,70560,432000): print("  c",c,"-> %.0f"%f(c))
# telescoping
c=0;tot=0
for _ in range(5000):
    d=random.randint(1,40); tot+=f(c+d)-f(c); c+=d
print("  telescoping error",abs(tot-f(c)))
# site: 120000 reads/day, Zipf(1) over 2000 stories; prefixes: 60% of readers in 300 carrier /24, 40% in 20000 home prefixes
N=2000; w=[1/i for i in range(1,N+1)]; H=sum(w)
raw=Counter(); pref=defaultdict(int)
stories=random.choices(range(N),w,k=120000)
carrier=[1/ i for i in range(1,301)]
for s in stories:
    p=("c",random.choices(range(300),carrier)[0]) if random.random()<.6 else ("h",random.randrange(20000))
    raw[s]+=1; pref[(s,p)]+=1
rk=defaultdict(float)
for (s,p),n in pref.items(): rk[s]+=f(n)
order=sorted(raw,key=lambda s:-raw[s]); o2=sorted(rk,key=lambda s:-rk[s])
print("  top10 raw",[raw[s] for s in order[:10]]); print("  top10 trusted",[round(rk[s]) for s in o2[:10]])
print("  same members top10:",len(set(order[:10])&set(o2[:10])),"top50:",len(set(order[:50])&set(o2[:50])))
print("  lowest ratio trusted/raw for stories>=500 reads: %.2f"%min(rk[s]/raw[s] for s in raw if raw[s]>=500))
for k in (1,2,3,5,10): print("  attacker with",k,"prefixes at 432000/day each -> %.0f"%(k*f(432000)), "rank",sum(rk[s]>k*f(432000) for s in rk)+1)
print("== 2 GCRA table: live keys")
def gcra(arr,r,b):
    T=1/r;tau=(b-1)*T;tat=-1e18;o=[]
    for t in arr:
        if t<tat-tau-1e-12:o.append(0)
        else: tat=max(tat,t)+T;o.append(1)
    return o
def tb(arr,r,b):
    tok=b;last=0;o=[]
    for t in arr:
        tok=min(b,tok+(t-last)*r);last=t
        if tok>=1-1e-9: tok-=1;o.append(1)
        else:o.append(0)
    return o
bad=0
for _ in range(400):
    r=random.choice([.5,1,5]);b=random.randint(1,20);t=0;a=[]
    for _ in range(300): t+=random.expovariate(r*random.choice([.5,1,3])); a.append(t)
    bad+=gcra(a,r,b)!=tb(a,r,b)
print("  gcra!=bucket in",bad,"of 400")
print("== 3 PAVA label placement vs brute force")
def place(x,g):
    z=[xi-i*g for i,xi in enumerate(x)];st=[]
    for v in z:
        st.append([v,1])
        while len(st)>1 and st[-2][0]>st[-1][0]:
            v2,n2=st.pop();v1,n1=st.pop();st.append([(v1*n1+v2*n2)/(n1+n2),n1+n2])
    out=[]
    for v,n in st: out+= [v]*n
    return [v+i*g for i,v in enumerate(out)]
worst=0
for _ in range(300):
    n=4;x=sorted(random.uniform(0,10) for _ in range(n));g=random.uniform(.5,3);y=place(x,g)
    assert all(y[i+1]-y[i]>=g-1e-9 for i in range(n-1))
    c0=sum((a-b)**2 for a,b in zip(x,y))
    for _ in range(3000):
        z=[a+random.gauss(0,.3) for a in y]
        if all(z[i+1]-z[i]>=g for i in range(n-1)): worst=max(worst,c0-sum((a-b)**2 for a,b in zip(x,z)))
print("  best improvement found by random search",worst)
print("== 4 golden-angle layout")
for n in (8,12,29,40):
    ga=math.pi*(3-math.sqrt(5));P=[(math.sqrt(i+.5)*math.cos(i*ga),math.sqrt(i+.5)*math.sin(i*ga)) for i in range(n)]
    print("  n",n,"min dist %.3f"%min(math.dist(a,b) for a,b in itertools.combinations(P,2)),"radius %.2f"%math.sqrt(n-.5))
print("== 5 TOTP guess per day"); 
for att in (96+5,): print("  attempts/day",att,"p=%.5f"%(1-(1-3e-6)**att))
print("== 6 EDF vs priority starvation")
def run(policy,T=20000):
    random.seed(5);t=0;q=[];nextarr=0;late=[];wait=[]
    SLA={"safety":2,"review":12,"spam":24}
    arr=[]
    while nextarr<T: nextarr+=random.expovariate(6.6); arr.append((nextarr,random.choices(list(SLA),[2,3,5])[0]))
    i=0
    while i<len(arr) or q:
        if not q: t=max(t,arr[i][0])
        while i<len(arr) and arr[i][0]<=t: q.append(arr[i]);i+=1
        if not q: continue
        k=min(q,key=(lambda c:c[0]+SLA[c[1]]) if policy=="edf" else (lambda c:(SLA[c[1]],c[0])))
        q.remove(k); 
        wait.append(t-k[0]); late.append(t-k[0]-SLA[k[1]]); t+=random.expovariate(7)
    return max(late),max(wait),sum(l>0 for l in late)/len(late)
for p in ("edf","strict"): print("  ",p,"max lateness h %.1f max wait h %.1f share late %.4f"%run(p,3000))
