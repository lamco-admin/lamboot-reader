import json, sys, subprocess, re, tempfile, collections, os
sys.argv=[sys.argv[0]]
exec(open("compare.py").read().split("tot=collections.Counter()")[0])
import glob
fx=[os.path.basename(f)[:-5] for f in sorted(glob.glob("res/*.json")) if not os.path.basename(f).startswith("c-")]
print("%-18s %5s | %-5s %-9s %-9s %-8s %-6s | old: same wrong err"%("fixture","cases","same","submenu","unres","lone-id","other"))
T=collections.Counter()
for d in fx:
    res=json.load(open(f"res/{d}.json")); cat=collections.Counter(); old=collections.Counter(); args_bad=[]
    for c in res:
        g=grubres(c["grub"])
        if g is None: cat["grub-noboot"]+=1; continue
        n=reader(NEW,d,c,0); o=reader(OLD,d,c,0)
        if n[0]=="OK" and n[1]==g[0]: cat["same"]+=1
        elif n[0]=="ERR" and "selects a submenu" in n[1]: cat["submenu"]+=1
        elif n[0]=="ERR": cat["unres"]+=1
        elif "lone-sub-id" in c["name"]: cat["lone"]+=1
        else: cat["other"]+=1; print("  OTHER",d,c["name"][:60],n[:2],g[0][-40:])
        old["same" if o[0]=="OK" and o[1]==g[0] else ("err" if o[0]=="ERR" else "wrong")]+=1
        m=re.search(r"ARGS\[(.*)\]",c["grub"])
    print("%-18s %5d | %-5d %-9d %-9d %-8d %-6d | %d %d %d"%(d,len(res),cat["same"],cat["submenu"],cat["unres"],cat["lone"],cat["other"],old["same"],old["wrong"],old["err"]),("noboot=%d"%cat["grub-noboot"] if cat["grub-noboot"] else ""))
    for k in ("same","submenu","unres","lone","other"): T[k]+=cat[k]
    for k in ("same","wrong","err"): T["old-"+k]+=old[k]
print("TOTAL",dict(T))
