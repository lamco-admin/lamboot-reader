import tempfile, os
tempfile.tempdir=os.environ["AUDIT_DIR"]
import json, subprocess, sys, os, re, tempfile, glob
N=os.environ["READER_NEW"]; O=os.environ["READER_OLD"]
base=os.environ["AUDIT_DIR"]+"/emu/out"
def reader(b,d,c):
    t=tempfile.mkdtemp(); dg=open(f"{base}/{d}/default-grub").read()
    if c["override"] is not None: dg=re.sub(r"(?m)^GRUB_DEFAULT=.*\n","",dg)+f'\nGRUB_DEFAULT="{c["override"]}"\n'
    open(f"{t}/dg","w").write(dg); subprocess.run(["grub-editenv",f"{t}/env","create"],check=True)
    r=subprocess.run([b,"--grub-cfg",f"{base}/{d}/grub.cfg","--default-grub",f"{t}/dg","--grubenv",f"{t}/env","--json","default"],capture_output=True,text=True)
    if r.returncode==0:
        e=json.loads(r.stdout)["entry"]; return f"OK id={e['id'] or e['title']!r} title={e['title']!r} args={e['cmdline']!r}"
    err="\n".join(l for l in r.stderr.splitlines() if "warning:" not in l)
    return "ERR "+err.strip().replace("lamboot-reader: ","")[:80]
def lk(b,d):
    r=subprocess.run([b,"--grub-cfg",f"{base}/{d}/grub.cfg","--json","list-kernels"],capture_output=True,text=True)
    if r.returncode: return "ERR "+r.stderr.strip().replace("lamboot-reader: ","")[:90]
    return "entries="+str([(e["title"],e["id"]) for e in json.loads(r.stdout)])[:260]
for f in sorted(glob.glob("res/c-*.json")):
    d=os.path.basename(f)[:-5]; print("=====",d); print("  list new:",lk(N,d)); print("  list old:",lk(O,d))
    for c in json.load(open(f)):
        g=c["grub"]; m=re.match(r"BOOTED chosen=(\S*) (?:kernel=(\S+).*?ARGS\[(.*)\]|(\S+))",g)
        if m: ch=m.group(1).split(">")[-1]; a=(m.group(3) or "").split(" ",1); gs=f"id={ch!r} args={(a[1] if len(a)>1 else '')!r}"
        else: gs="NOBOOT "+g[:70]
        rn=reader(N,d,c); ro=reader(O,d,c)
        def ok(r):
            if not r.startswith("OK") or gs.startswith("NOBOOT"): return False
            mid=re.search(r"id=('.*?'|\".*?\") title",r).group(1); ma=re.search(r"args=(.*)$",r).group(1)
            return mid==gs.split(" args=")[0][3:] and ma==gs.split(" args=",1)[1]
        tag=("new:same" if ok(rn) else "new:DIFF")+" "+("old:same" if ok(ro) else "old:diff")
        print(f"  {c['name'][:14]:14} {tag} | GRUB {gs[:70]} | new {rn[:105]}")
