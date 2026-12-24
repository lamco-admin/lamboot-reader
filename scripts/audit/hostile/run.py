import subprocess, sys, resource, time, os
def run(binp, cfg, extra=("list-kernels",), tmo=20):
    def lim(): resource.setrlimit(resource.RLIMIT_AS,(6<<30,6<<30))
    t=time.time()
    try:
        p=subprocess.run([binp,"--grub-cfg",cfg,*extra],capture_output=True,timeout=tmo,preexec_fn=lim)
        rc=p.returncode; err=p.stderr.decode("utf8","replace").strip().splitlines()[:1]
        out=len(p.stdout)
    except subprocess.TimeoutExpired:
        rc="TIMEOUT"; err=[]; out=0
    ru=resource.getrusage(resource.RUSAGE_CHILDREN)
    return f"rc={rc} {time.time()-t:.1f}s out={out}B err={err[0][:90] if err else ''}"
N="/var/tmp/reader-audit/new-reader"; O="/var/tmp/reader-audit/old/bin/lamboot-reader"
for f in sys.argv[1:]:
    print(f"{f:14} new: {run(N,f)}\n{'':14} old: {run(O,f)}")
