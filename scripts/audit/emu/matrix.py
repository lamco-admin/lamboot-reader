import json, subprocess, sys, os, tempfile, shutil
spec=json.load(open(sys.argv[1])); d=spec["fixture"]; out=[]
for c in spec["cases"]:
    w=tempfile.mkdtemp(); shutil.copytree(f"/emu/out/{d}", w, dirs_exist_ok=True)
    env=c["env"]
    if env is not None or True:
        subprocess.run(["grub-editenv",f"{w}/grubenv","create"],check=True)
        for k,v in (env or {}).items():
            subprocess.run(["grub-editenv",f"{w}/grubenv","set",f"{k}={v}"],check=True)
    r=subprocess.run(["/emu/run1.sh",w,c["override"] or ""] if False else ["bash","-c","/emu/run1.sh \"$0\" \"$1\"",w,c["override"] or ""],capture_output=True,text=True)
    out.append({**c,"grub":r.stdout.strip()})
    shutil.rmtree(w)
json.dump(out,open(f"/emu/res/{d}.json","w"))
