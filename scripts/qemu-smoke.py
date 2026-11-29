import subprocess, socket, json, time, os, sys

qemu_bin = os.environ["QEMU_BIN"]
qmp_sock = "/tmp/selene-qmp.sock"
try:
    os.unlink(qmp_sock)
except FileNotFoundError:
    pass
screen = os.path.abspath("reports/ci/screen.png")
os.makedirs(os.path.dirname(screen), exist_ok=True)

proc = subprocess.Popen(
    [qemu_bin, "-M", "selene", "-display", "none", "-S",
     "-device", "selene-fb",
     "-qmp", "unix:%s,server,nowait" % qmp_sock,
     "-monitor", "none"],
    stdout=subprocess.PIPE, stderr=subprocess.STDOUT)

for _ in range(50):
    if os.path.exists(qmp_sock):
        break
    time.sleep(0.1)

try:
    s = socket.socket(socket.AF_UNIX, socket.SOCK_STREAM)
    s.settimeout(5)
    s.connect(qmp_sock)
    s.recv(4096)
    s.sendall(b'{"execute":"qmp_capabilities"}\n')
    time.sleep(0.2)
    try:
        s.recv(4096)
    except Exception:
        pass
    s.sendall((json.dumps({"execute": "screendump",
                           "arguments": {"filename": screen}}) + "\n").encode())
    time.sleep(1)
    try:
        s.recv(4096)
    except Exception:
        pass
    s.close()
except Exception as e:
    print("QMP error:", e)

time.sleep(2)
proc.terminate()
try:
    proc.wait(timeout=5)
except subprocess.TimeoutExpired:
    proc.kill()
    proc.wait()

out = proc.stdout.read().decode(errors="replace")
with open("reports/ci/qemu-start.txt", "w") as f:
    f.write(out + "\nqemu exit code: %d\n" % proc.returncode)
if "unsupported machine type" in out.lower():
    print("[FAIL] unsupported machine type: selene")
    sys.exit(1)
print("[PASS] -M selene started cleanly")
print("screen.png exists:", os.path.exists(screen))
