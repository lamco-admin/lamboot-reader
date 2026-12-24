import json, subprocess, sys, os
N="/var/tmp/reader-audit/new-reader"
base="/var/tmp/reader-audit/emu/out"
def entries(d):
    r=subprocess.run([N,"--grub-cfg",f"{base}/{d}/grub.cfg","--json","list-kernels"],capture_output=True,text=True)
    return json.loads(r.stdout)
def items(es):
    top=[]; 
    for e in es:
        if e["kind"]=="top_level": top.append(("e",e,None))
        else:
            if top and top[-1][0]=="s" and top[-1][1]["id"]==e["submenu_id"] and top[-1][1]["title"]==e["submenu_title"]: top[-1][2].append(e)
            else: top.append(("s",{"id":e["submenu_id"],"title":e["submenu_title"]},[e]))
    return top
def gen(d, saved=False):
    es=entries(d); top=items(es); cases=[]
    def add(name,ov=None,env=None): cases.append({"name":name,"override":ov,"env":env})
    if not saved:
        add("cfg-own-default")
        for i in range(len(top)+1): add(f"num {i}",str(i))
        for i,(k,s,subs) in enumerate(top):
            if k=="s":
                for j in range(len(subs)+1): add(f"num {i}>{j}",f"{i}>{j}")
                add(f"title {s['title']}",s["title"])
                for j,e in enumerate(subs):
                    add(f"idpath {s['id']}>{e['id']}",f"{s['id']}>{e['id']}")
                    add(f"titlepath {s['title']}>{e['title']}",f"{s['title']}>{e['title']}")
                    add(f"lone-sub-id {e['id']}",e['id'])
                    add(f"lone-sub-title {e['title']}",e['title'])
                add(f"idpath-mixed {i}>{subs[-1]['id']}",f"{i}>{subs[-1]['id']}")
            else:
                if s["id"]: add(f"id {s['id']}",s["id"])
                add(f"title {s['title']}",s["title"])
        add("nonexistent","no-such-entry"); add("num-out-of-range","99")
    else:
        add("cfg-own-default-no-env")
        picks=[]
        for i,(k,s,subs) in enumerate(top):
            if k=="e": picks.append(("top-id",s["id"]) if s["id"] else ("top-title",s["title"]))
            else:
                picks.append(("path-id",f"{s['id']}>{subs[-1]['id']}"))
                picks.append(("path-id-first",f"{s['id']}>{subs[0]['id']}"))
                picks.append(("lone-sub-id",subs[-1]["id"]))
                picks.append(("num-path",f"{i}>{len(subs)-1}"))
                picks.append(("submenu-only",s["id"]))
        picks.append(("stale-id","gnulinux-9.9.9-advanced-deadbeef")); picks.append(("empty",""))
        for k,v in picks:
            add(f"saved_entry {k} {v}",None,{"saved_entry":v})
        for k,v in picks[:3]+picks[-2:]:
            add(f"next_entry {k} {v}",None,{"next_entry":v})
    return cases
for d in sys.argv[1:]:
    saved = d.endswith("-saved")
    json.dump({"fixture":d,"cases":gen(d,saved)},open(f"/var/tmp/reader-audit/emu/cases/{d}.json","w"))
    print(d,len(gen(d,saved)))
