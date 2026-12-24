import random, time, unicodedata
from collections import defaultdict
random.seed(7)
on="b c ch d g gh gi h k kh l m n ng ngh nh p ph qu r s t th tr v x".split()+[""]
ri="a ac ach ai am an ang anh ao ap at au ay e ec em en eng eo ep et eu ech enh i ia ich iec iem ien ieng iep iet ieu im in inh ip it iu o oa oac oai oan oang oat oc oe oi om on ong op ot u ua uan uat uc ue ui um un ung uoc uoi uom uon uong uot up ut uu uy uyen uyet uynh y yen yeu".split()
syl=sorted({a+b for a in on for b in ri})
gen="kiem ton vo cuc tien nghich dau pha thuong khung pham nhan tu toan nang phap su cao thu dich than long ma vuong dai chua te thien ha de tieu dao hac am quang minh hoa linh vu cuu u dia nguc trong sinh do thi y vuong nu nam hau cung tong tai ba dao co vo ngot sung am dam trinh tham huyen ao giang ho mong hoa le tuyet nguyet phong van bach ngoc hong tran gia toc truong lao de tu mon phai tran the gioi mat the tan the zombie he thong xuyen khong nong mau than y doc phi".split()
W=[1/(i+1)**.6 for i in range(len(gen))]
titles=set()
while len(titles)<20000:
    n=random.choices([2,3,4,5,6],[2,4,6,3,2])[0]
    titles.add(" ".join(random.choice(syl) if random.random()<.25 else random.choices(gen,W)[0] for _ in range(n)))
titles=list(titles); post=defaultdict(set)
for i,t in enumerate(titles):
    for w in t.split(): post[w].add(i)
vocab=list(post); print("syllables",len(syl),"vocab",len(vocab))
A="abcdefghiklmnopqrstuvxy"
def e1(w):
    s={w[:i]+w[i+1:] for i in range(len(w))}|{w[:i]+c+w[i:] for i in range(len(w)+1) for c in A}|{w[:i]+c+w[i+1:] for i in range(len(w)) for c in A}|{w[:i]+w[i+1]+w[i]+w[i+2:] for i in range(len(w)-1)}
    s.discard(w); return s
import statistics
for L in (2,3,4,5,6): 
    v=[w for w in vocab if len(w)==L]
    if v: print("  len",L,"mean neighbours in vocabulary %.1f"%statistics.mean(len([x for x in e1(w) if x in post]) for w in random.sample(v,min(200,len(v)))))
def search(q,k=1):
    """all words must match; at most k words may be one edit away; words <=2 letters exact"""
    ws=q.split(); opts=[]
    for w in ws:
        ex=post.get(w,set()); nb=set()
        if len(w)>=3:
            for x in e1(w):
                if x in post: nb|=post[x]
        opts.append((ex,nb))
    exact=set.intersection(*[o[0] for o in opts]) if opts else set()
    res={i:0 for i in exact}
    for j in range(len(ws)):
        s=set(opts[j][1])
        for m in range(len(ws)):
            if m!=j: s&=opts[m][0]
        for i in s: res.setdefault(i,1)
    ql=len(ws)
    return sorted(res,key=lambda i:(res[i],abs(len(titles[i].split())-ql),i))
def typo(t):
    ws=t.split(); c=[i for i,w in enumerate(ws) if len(w)>=3]
    if not c: return None
    i=random.choice(c); w=ws[i]; w2=random.choice([x for x in e1(w) if len(x)>=3]); ws[i]=w2; return " ".join(ws)
hit1=hit5=n=0; tm=[]
for i in random.sample(range(len(titles)),1500):
    q=typo(titles[i]); 
    if not q: continue
    t=time.perf_counter(); r=search(q); tm.append(time.perf_counter()-t); n+=1; hit5+=i in r[:5]; hit1+=r[:1]==[i]
print("one typo: n",n,"recall@5 %.3f"%(hit5/n),"first %.3f"%(hit1/n),"python ms p95 %.2f"%(sorted(tm)[int(.95*len(tm))]*1000))
# unrelated: random word combinations that are not a title
fp=m=0;sizes=[]
for _ in range(1500):
    q=" ".join(random.choices(gen,W,k=random.choice([3,4,5]))); r=search(q)
    ex=[i for i in r if set(q.split())<=set(titles[i].split())]
    m+=1; bad=[i for i in r if i not in ex]; fp+=bool(bad); sizes.append(len(bad))
print("random word queries with a fuzzy (one word off) result: %.3f"%(fp/m),"mean count %.2f"%(sum(sizes)/m))
for a,b in (("toan chuc cao thu","toan nang phap su"),("vo cuc","vo dich")):
    titles.append(b); k=len(titles)-1
    for w in b.split(): post[w].add(k)
    print("  ",a,"->",b,"returned:",k in search(a))
