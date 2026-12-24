import tempfile, os
tempfile.tempdir=os.environ.get('TMPDIR','/var/tmp/reader-audit')
import subprocess, json, os, glob, collections, tempfile
N="/var/tmp/reader-audit/new-reader"; O="/var/tmp/reader-audit/old/bin/lamboot-reader"
base="/var/tmp/reader-audit/emu/out"; t=tempfile.mkdtemp()
subprocess.run(["grub-editenv",f"{t}/env","create"],check=True)
subprocess.run(["grub-editenv",f"{t}/env","set","saved_entry=gnulinux-advanced-11111111-2222-3333-4444-555555555555>gnulinux-6.8.0-9-advanced-11111111-2222-3333-4444-555555555555","recordfail=1"],check=True)
fx=[d for d in sorted(os.listdir(base)) if os.path.exists(f"{base}/{d}/grub.cfg") and not d.endswith("-title")]
cmds=[["list-kernels"],["default"],["cmdline"],["cmdline","--kernel","6.8.0-9"],["compare-cmdline"],["parse-default-grub"],["grubenv"]]
res=collections.defaultdict(lambda: collections.Counter()); ex={}
def run(b,args):
    p=subprocess.run([b,*args],capture_output=True,text=True,timeout=30)
    return p.returncode,p.stdout,p.stderr
def keys(j,pre=""):
    if isinstance(j,dict):
        for k,v in j.items(): yield from keys(v,pre+"."+k)
    elif isinstance(j,list):
        for v in j[:1]: yield from keys(v,pre+"[]")
    else: yield pre
for d in fx:
    for envn,envf in (("noenv",f"{t}/none"),("saved",f"{t}/env")):
        for c in cmds:
            for js in (False,True):
                a=["--grub-cfg",f"{base}/{d}/grub.cfg","--default-grub",f"{base}/{d}/default-grub","--grubenv",envf]+(["--json"] if js else [])+c
                if "saved" in envn and os.path.exists(f"{base}/{d}/default-grub"):
                    pass
                n=run(N,a); o=run(O,a)
                key=(" ".join(c[:1])+(" --json" if js else ""))
                if n[0]!=o[0]: kind="exit-code"
                elif n[1]!=o[1]: kind="stdout"
                elif n[2]!=o[2]: kind="stderr"
                else: kind="same"
                res[key][kind]+=1
                if kind!="same" and (key,kind) not in ex: ex[(key,kind)]=(d,envn,o[0],n[0],o[1][:160].replace("\n","\\n"),n[1][:160].replace("\n","\\n"),o[2][:100],n[2][:100])
                if js and n[0]==0 and o[0]==0 and n[1]!=o[1]:
                    try:
                        ko=set(keys(json.loads(o[1]))); kn=set(keys(json.loads(n[1])))
                        if ko!=kn: ex[(key,"fields")]=(sorted(kn-ko),sorted(ko-kn))
                    except Exception as e: pass
for k,v in res.items(): print(k,dict(v))
for k,v in ex.items(): print("EX",k,v)
