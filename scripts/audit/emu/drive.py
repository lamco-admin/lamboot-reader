import os, pty, sys, time, select, re, signal
d = sys.argv[1]
pid, fd = pty.fork()
if pid == 0:
    import fcntl, termios, struct
    fcntl.ioctl(0, termios.TIOCSWINSZ, struct.pack("HHHH", 50, 400, 0, 0))
    os.environ["XDG_RUNTIME_DIR"]="/tmp"; os.environ["SDL_VIDEODRIVER"]="dummy"
    os.execvp("grub-emu", ["grub-emu", "-d", d])
buf = b""; start = time.time(); sent = 0; last = 0
pat = re.compile(r"BOOTED chosen=\s?(.*?)\s+(kernel=\S+\s+<<.*?>>|fwsetup\s|chainloader\s)")
def clean(b): return re.sub(r"\s+", " ", re.sub(rb"\x1b\[[0-9;?]*[A-Za-z]", b" ", b).decode("utf8", "replace"))
m = None
while time.time() - start < 16:
    r, _, _ = select.select([fd], [], [], 0.3)
    if r:
        try: chunk = os.read(fd, 65536)
        except OSError: break
        if not chunk: break
        buf += chunk
    m = pat.search(clean(buf))
    if m: break
    if time.time() - last > 1.5 and sent < 6 and time.time() - start > 1.0:
        os.write(fd, b"\r"); sent += 1; last = time.time()
try: os.kill(pid, signal.SIGKILL)
except OSError: pass
if m:
    a = re.search(r"<<(.*?)>>", clean(buf)[m.start():])
    print("BOOTED chosen=%s %s%s" % (m.group(1), m.group(2).strip(), " ARGS[%s]" % a.group(1) if a else ""))
else:
    t = clean(buf); i = t.find("error")
    j = t.find("BOOT"); print("NOBOOT " + (t[i:i+120] if i >= 0 else t[-120:]) + (" || " + t[j-60:j+160] if j >= 0 else ""))
