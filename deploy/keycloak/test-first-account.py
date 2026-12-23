#!/usr/bin/env python3
"""Test of first-account.sh against a throwaway Keycloak with the realm of realm-koval.json (never a real one):
  KC_URL=http://127.0.0.1:<port> KOVAL_DATA_DIR=<directory with keycloak/keycloak.env> test-first-account.py
Creates an account through a terminal, then logs in through the pages of the device flow as a browser would."""
import base64, hashlib, hmac, html, http.cookiejar, json, os, pty, re, select, struct, sys, time
import urllib.error, urllib.parse, urllib.request

URL, HERE = os.environ["KC_URL"], os.path.dirname(os.path.abspath(__file__))
OIDC, PASSWORD = URL + "/realms/koval/protocol/openid-connect", "correct horse battery"
failed = 0


def check(name, ok, detail=""):
    global failed
    failed += not ok
    print("%-66s %s %s" % (name, "PASS" if ok else "FAIL", "" if ok else str(detail)[:300]))


def script(answers, slow=0):
    """Runs the script on a terminal, gives one answer per question; returns the screen and the exit code.
    slow: seconds before the first answer, as a person who thinks."""
    pid, fd = pty.fork()
    if pid == 0:
        os.environ["LC_ALL"] = "C.UTF-8"
        os.execv("/bin/bash", ["bash", HERE + "/first-account.sh"])
    screen, answers, last = "", list(answers), 0
    while True:
        if not select.select([fd], [], [], 60)[0]:
            break
        try:
            data = os.read(fd, 4096).decode("utf-8", "replace")
        except OSError:
            break
        if not data:
            break
        screen += data
        if answers and re.search(r"(: |\] )$", screen[last:]):
            last = len(screen)
            time.sleep(slow)
            slow = 0
            os.write(fd, (answers.pop(0) + "\n").encode())
    return screen, os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1])


def totp(secret, shift=0):
    n = struct.pack(">Q", int(time.time()) // 30 + shift)
    d = hmac.new(secret, n, hashlib.sha1).digest()
    o = d[-1] & 15
    return "%06d" % ((struct.unpack(">I", d[o:o + 4])[0] & 0x7FFFFFFF) % 1000000)


class Browser:
    def __init__(self):
        self.open_ = urllib.request.build_opener(urllib.request.HTTPCookieProcessor(http.cookiejar.CookieJar(
            # as browsers do for this machine: secure cookies also over http
            http.cookiejar.DefaultCookiePolicy(secure_protocols=("http", "https"))))).open

    def get(self, url, form=None):
        try:
            with self.open_(url, None if form is None else urllib.parse.urlencode(form).encode(), 30) as r:
                self.url, self.page = r.url, r.read().decode()
        except urllib.error.HTTPError as e:
            self.url, self.page = e.url, e.read().decode()
        return self.page

    def submit(self, **values):
        action = html.unescape(re.search(r'<form[^>]*action="([^"]+)"', self.page).group(1))
        hidden = {}
        for field in re.findall(r"<input[^>]*>", self.page):
            a = dict(re.findall(r'([\w-]+)="([^"]*)"', field))
            if a.get("type") == "hidden" and "name" in a:
                hidden[a["name"]] = a.get("value", "")
        return self.get(urllib.parse.urljoin(self.url, action), {**{k: html.unescape(v) for k, v in hidden.items()}, **values})


def device(browser):
    form = urllib.parse.urlencode({"client_id": "koval-cli", "scope": "openid", "code_challenge_method": "S256", "code_challenge":
        base64.urlsafe_b64encode(hashlib.sha256(b"v" * 64).digest()).decode().rstrip("=")}).encode()
    d = json.load(urllib.request.urlopen(OIDC + "/auth/device", form))
    browser.get(d["verification_uri_complete"])
    return d["device_code"]


def token(code):
    form = urllib.parse.urlencode({"client_id": "koval-cli", "grant_type": "urn:ietf:params:oauth:grant-type:device_code",
                                   "device_code": code, "code_verifier": "v" * 64}).encode()
    try:
        t = json.load(urllib.request.urlopen(OIDC + "/token", form))["access_token"].split(".")[1]
        return json.loads(base64.urlsafe_b64decode(t + "=" * (-len(t) % 4)))
    except urllib.error.HTTPError as e:
        return json.loads(e.read())


mail = "first%d@example.org" % time.time()
screen, rc = script(["not an address", mail, "Anna", "Nowak", "short", PASSWORD, "something else", PASSWORD, PASSWORD], slow=75)
check("the script creates an administrator", rc == 0 and "Done." in screen, screen)
check("a bad address, a short and a mistyped password are asked again", all(x in screen for x in ("does not look", "too short", "different")), screen)
check("the password is not on the screen", PASSWORD not in screen)
b = Browser()
code = device(b)
b.submit(username=mail, password=PASSWORD)
check("the first login demands a second factor", 'name="totpSecret"' in b.page and "error" not in token(code).get("access_token", ""), b.page[-600:])
check("without it there is no token", token(code).get("error") in ("authorization_pending", "slow_down"))
b2 = Browser()
code2 = device(b2)
b2.submit(username=mail, password=PASSWORD)
check("a second try cannot go around it", 'name="totpSecret"' in b2.page)
secret = html.unescape(re.search(r'name="totpSecret"[^>]*value="([^"]+)"', b.page).group(1)).encode()
b.submit(totp=totp(secret), totpSecret=secret.decode(), userLabel="test")
if 'name="accept"' in b.page:
    b.submit(accept="Yes")
time.sleep(6)
claims = token(code)
check("with it the login gives a token with the administrator role",
      "koval-admin" in claims.get("resource_access", {}).get("koval-api", {}).get("roles", []), claims)
b = Browser()
code = device(b)
b.submit(username=mail, password=PASSWORD)
check("the next login asks for the code once, and a wrong one is refused", 'name="otp"' in b.page and 'name="otp"' in b.submit(otp="000000"), b.page[-600:])
b.submit(otp=totp(secret, 1))
check("the right code goes on, and nobody asks a second time", 'name="otp"' not in b.page, b.page[-600:])
screen, rc = script([mail, "n"])
check("an existing account is left alone on 'n'", rc != 0 and "nothing was changed" in screen, screen)
screen, rc = script([mail, "y"])
check("running again is harmless", rc == 0, screen)
print("failed: %d" % failed)
sys.exit(1 if failed else 0)
