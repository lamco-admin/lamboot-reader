import tempfile, os
tempfile.tempdir=os.environ["AUDIT_DIR"]
import json, subprocess, sys, os, tempfile, re, collections
NEW=os.environ["READER_NEW"]; OLD=os.environ["READER_OLD"]
base=os.environ["AUDIT_DIR"]+"/emu/out"
def reader(binp, d, c, saved):
    t=tempfile.mkdtemp()
    dg=open(f"{base}/{d}/default-grub").read()
    if c["override"] is not None:
        dg=re.sub(r"(?m)^GRUB_DEFAULT=.*\n","",dg)+f'\nGRUB_DEFAULT="{c["override"]}"\n'
    open(f"{t}/dg","w").write(dg)
    subprocess.run(["grub-editenv",f"{t}/env","create"],check=True)
    for k,v in (c["env"] or {}).items():
        subprocess.run(["grub-editenv",f"{t}/env","set",f"{k}={v}"],check=True)
    r=subprocess.run([binp,"--grub-cfg",f"{base}/{d}/grub.cfg","--default-grub",f"{t}/dg","--grubenv",f"{t}/env","--json","default"],capture_output=True,text=True,timeout=20)
    if r.returncode==0:
        j=json.loads(r.stdout); e=j["entry"]; return ("OK",e["id"] or e["title"],j["reason"])
    err="\n".join(l for l in r.stderr.splitlines() if "warning:" not in l)
    return ("ERR",err.strip().replace("lamboot-reader: ","")[:110],r.returncode)
def grubres(g):
    m=re.match(r"BOOTED chosen=(.*?) (kernel=\S+|fwsetup|chainloader)",g)
    if not m: return None
    ch=m.group(1); last=ch.split(">")[-1]
    return last or m.group(2), ch
tot=collections.Counter(); rows=[]
for f in sys.argv[1:]:
    d=f
    try: res=json.load(open(f"{os.environ['AUDIT_DIR']}/emu/res/{d}.json"))
    except FileNotFoundError: continue
    for c in res:
        g=grubres(c["grub"]); n=reader(NEW,d,c,0); o=reader(OLD,d,c,0)
        def cls(r):
            if g is None: return "GRUB-NOBOOT"
            if r[0]=="OK": return "same" if r[1]==g[0] else "WRONG"
            return "reader-error"
        cn,co=cls(n),cls(o); tot[(d,cn)]+=1; tot[(d,"old-"+co)]+=1
        if cn!="same" or co!="same": rows.append((d,c["name"],g[1] if g else c["grub"][:80],n,cn,o,co))
for k in sorted(tot): print(k,tot[k])
json.dump(rows,open(os.environ["AUDIT_DIR"]+"/emu/compare-rows.json","w"))
for r in rows: print(r[0],"|",r[1][:70],"| GRUB:",r[2][-60:],"| new:",r[3][:2],r[4],"| old:",r[5][:2],r[6])
