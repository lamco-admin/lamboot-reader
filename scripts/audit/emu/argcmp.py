import json, sys, re, glob, os, subprocess, tempfile
sys.argv=[sys.argv[0]]
exec(open("compare.py").read().split("tot=collections.Counter()")[0])
tot=0; bad=[]
for f in sorted(glob.glob("res/*.json")):
    d=os.path.basename(f)[:-5]
    if d.startswith("c-"): continue
    for c in json.load(open(f)):
        m=re.match(r"BOOTED chosen=(\S*) kernel=(\S+).*?ARGS\[(.*)\]",c["grub"])
        if not m: continue
        gid=m.group(1).split(">")[-1]; gargs=m.group(3).split(" ",1); gk=gargs[0]; ga=gargs[1] if len(gargs)>1 else ""
        t=tempfile.mkdtemp(); dg=open(f"{base}/{d}/default-grub").read()
        r=reader(NEW,d,c,0)
        if r[0]!="OK" or r[1]!=gid: continue
        j=subprocess.run([NEW,"--grub-cfg",f"{base}/{d}/grub.cfg","--json","list-kernels"],capture_output=True,text=True).stdout
        e=[x for x in json.loads(j) if (x["id"] or x["title"])==gid][0]
        tot+=1
        if e["cmdline"]!=ga or e["kernel"]!=gk: bad.append((d,gid[-30:],gk,e["kernel"],ga[:60],e["cmdline"][:60]))
print("compared",tot,"entries (distinct case hits) mismatches",len(bad))
for b in bad[:6]: print(b)
