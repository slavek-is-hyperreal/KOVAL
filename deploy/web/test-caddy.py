#!/usr/bin/env python3
"""The rules of Caddyfile.example, with the real Caddy and made-up servers behind it. Nothing is installed, no port below
1024, no certificate, no network; Caddy's own files go to a temporary folder.
  deploy/web/test-caddy.py [ADDRESS OF A RUNNING PANEL, for example 127.0.0.1:8081]
Exit 0 all good, 1 not, 3 there is no caddy here: nothing was tested."""
import http.client, http.server, os, re, shutil, socket, subprocess, sys, tempfile, threading, time

HERE = os.path.dirname(os.path.abspath(__file__))
failed = 0


def check(name, ok, detail=""):
    global failed
    failed += not ok
    print("%-78s %s" % (name, "PASS" if ok else "FAIL %r" % (detail,)))


def free_port():
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


class Behind(http.server.BaseHTTPRequestHandler):
    """Answers as an older OxiTerm would, whose own rules are weaker, and keeps what arrived."""
    protocol_version = "HTTP/1.1"
    seen = []

    def do_GET(self):
        Behind.seen.append((self.path, dict((k.lower(), v) for k, v in self.headers.items())))
        if self.headers.get("Upgrade", "").lower() == "websocket":
            self.send_response(101)
            self.send_header("Upgrade", "websocket"); self.send_header("Connection", "Upgrade")
            self.end_headers()
            self.wfile.write(self.rfile.read(4)[::-1]); self.wfile.flush()
            self.close_connection = True
            return
        self.send_response(200)
        self.send_header("X-Frame-Options", "SAMEORIGIN")
        self.send_header("Content-Security-Policy", "default-src 'self'; frame-ancestors 'self'")
        self.send_header("Cache-Control", "public")
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"ok")

    do_POST = do_GET

    def log_message(self, *a):
        pass


caddy = shutil.which("caddy")
if not caddy:
    print("no caddy on this computer: NOTHING was tested")
    sys.exit(3)
server, panel, front = free_port(), free_port(), free_port()
for port in (server, panel):
    s = http.server.ThreadingHTTPServer(("127.0.0.1", port), Behind)
    s.daemon_threads = True
    threading.Thread(target=s.serve_forever, daemon=True).start()
dir_ = tempfile.mkdtemp(prefix="koval-caddy-")
env = {"PATH": os.environ["PATH"], "HOME": dir_, "XDG_DATA_HOME": dir_ + "/data", "XDG_CONFIG_HOME": dir_ + "/config"}
with open(HERE + "/Caddyfile.example", encoding="utf-8") as f:
    example = f.read()


def caddyfile(text):
    with open(dir_ + "/Caddyfile", "w", encoding="utf-8") as f:
        f.write(text)
    return ["--config", dir_ + "/Caddyfile", "--adapter", "caddyfile"]


p = subprocess.run([caddy, "adapt"] + caddyfile(example), env=env, capture_output=True, text=True, timeout=60)
check("the example as it stands is a good Caddyfile", p.returncode == 0 and '"x25519mlkem768","secp384r1"' in p.stdout, p.stdout[-300:] + p.stderr)
check("P-256 is not used by itself", p.returncode == 0 and "secp256r1" not in p.stdout, p.stdout[-300:])
agreed = example.replace("builds.example.org {\n\timport koval_tls\n", "builds.example.org {\n\timport koval_tls_with_p256\n")
p = subprocess.run([caddy, "adapt"] + caddyfile(agreed), env=env, capture_output=True, text=True, timeout=60)
check("... only for the one name where somebody has agreed to it, and last", agreed != example and p.returncode == 0
      and p.stdout.count("secp256r1") == 1 and '"secp384r1","secp256r1"' in p.stdout and p.stdout.count('"x25519mlkem768"') == 2, p.stdout[-300:] + p.stderr)
behind = sys.argv[1] if len(sys.argv) > 1 else "127.0.0.1:%d" % panel
text = example.replace("127.0.0.1:8090", "127.0.0.1:%d" % server).replace("127.0.0.1:8081", behind).replace("\timport koval_tls\n", "")
text = re.sub(r"^(builds|panel)\.example\.org \{", lambda m: "http://%s.example.org:%d {\n\tbind 127.0.0.1" % (m[1], front), text, flags=re.M)
config = caddyfile("{\n\tadmin off\n\tauto_https off\n\tskip_install_trust\n}\n" + text)
run = subprocess.Popen([caddy, "run"] + config, env=env, stdout=open(dir_ + "/log", "w"), stderr=subprocess.STDOUT)


def ask(path, host="panel.example.org", method="GET", headers={}):
    c = http.client.HTTPConnection("127.0.0.1", front, timeout=10)
    c.request(method, path, headers={"Host": host, **headers})
    r = c.getresponse()
    r.read()
    return r.status, {k.lower(): [v for n, v in r.getheaders() if n.lower() == k.lower()] for k, _ in r.getheaders()}


try:
    for _ in range(100):
        try:
            ask("/")
            break
        except OSError:
            time.sleep(0.1)
    status, h = ask("/")
    check("the page comes through", status == 200, (status, h))
    check("no page may show it inside itself, whatever the panel says", "frame-ancestors 'none'" in h.get("content-security-policy", [])
          and h.get("x-frame-options") == ["DENY"], h)
    check("the panel's own rules for scripts stay", any("default-src" in v for v in h.get("content-security-policy", [])), h)
    check("the opener loses its hold, and the page is not stored", h.get("cross-origin-opener-policy") == ["same-origin"]
          and h.get("cache-control") == ["no-store"] and h.get("referrer-policy") == ["no-referrer"], h)
    Behind.seen.clear()
    for path in ("/?session=abc", "/?act=482913&session=abc", "/?%73ession=abc", "/?session=", "/ws?session=abc"):
        status, h = ask(path)
        check("an address with a session goes to the plain page: " + path, status == 303 and h.get("location") == ["/"], (status, h))
    check("... and never reaches the panel", not Behind.seen, Behind.seen)
    status, _ = ask("/?act=482913")
    check("the number of an act goes through", status == 200 and (len(sys.argv) > 1 or Behind.seen[-1][0] == "/?act=482913"), (status, Behind.seen))
    Behind.seen.clear()
    for path in ("/sessions/7/patch", "//sessions/7/patch", "/sessions/../sessions/7/patch", "/%73essions/7/patch", "/metrics"):
        status, _ = ask(path, method="POST")
        check("nobody outside pushes into a page: " + path, status == 404 or status in (301, 307, 308), status)
    check("... and nothing of it reaches the panel", not Behind.seen, Behind.seen)
    if len(sys.argv) == 1:
        ask("/", headers={"X-Forwarded-User": "admin", "X-Forwarded-For": "203.0.113.9"})
        seen = Behind.seen[-1][1]
        check("a header with a user is dropped; the address is the real one", "x-forwarded-user" not in seen and seen.get("x-forwarded-for") == "127.0.0.1", seen)
        with socket.create_connection(("127.0.0.1", front), timeout=10) as c:
            c.sendall(b"GET /ws HTTP/1.1\r\nHost: panel.example.org\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\n\r\n")
            got = b""
            while b"\r\n\r\n" not in got:
                got += c.recv(4096)
            c.sendall(b"abcd")
            while not got.endswith(b"dcba"):
                more = c.recv(4096)
                if not more:
                    break
                got += more
        check("the live connection of the page works in both directions", b" 101 " in got and got.endswith(b"dcba"), got)
        status, _ = ask("/jobs", "builds.example.org", headers={"koval-proof": "x" * 6500, "Authorization": "Bearer " + "y" * 1500})
        check("the server takes the long header of a second factor", status == 200 and len(Behind.seen[-1][1].get("koval-proof", "")) == 6500, status)
finally:
    run.terminate()
    run.wait(20)
    if failed:
        print(open(dir_ + "/log").read()[-2000:])
    shutil.rmtree(dir_)
print("failed: %d" % failed)
sys.exit(1 if failed else 0)
