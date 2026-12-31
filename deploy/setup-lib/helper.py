"""Small jobs of deploy/setup.sh that need no root. Python standard library only.

  helper.py kc-state               -> "admins=N second_factor=yes|no enrolled=N" (enrolled: administrators
                                      who have set up their second factor; disabled accounts are not counted)
  helper.py kc-backup <file>       settings of the realm (not the users), mode 600
  helper.py kc-theme               KOVAL's look for the login page, when theme.py is there
  helper.py kc-panel-secret        the secret of the panel's client, for root.sh panel-secret (never on a screen);
                                   a client that is missing is made as in realm-koval.json
  helper.py person <session file> <server>
                                   who is signed in, as the server sees them: "number=... role=yes|no name=..."
  helper.py provider-check <issuer>
                                   can KOVAL use this identity provider? discovery, keys, device flow
  helper.py token-admin <session file> <issuer> <audience> <cli client>
                                   is the login koval has stored one the server takes as an administrator?
  helper.py keys-state             the server's GET /keys on standard input -> none | ok | off (keys, but no
                                   active pair) | unknown
  helper.py config-set <file> <key>  value read from standard input into koval's config.json

The kc- commands read KOVAL_DATA_DIR and KC_URL, as first-account.sh does; how they reach Keycloak is
first-account.py's own code.
"""
import base64
import importlib.util
import json
import os
import sys
import time
import urllib.parse
import urllib.request

KEYCLOAK = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "keycloak")


def load(name, file):
    spec = importlib.util.spec_from_file_location(name, os.path.join(KEYCLOAK, file))
    module = importlib.util.module_from_spec(spec)
    sys.dont_write_bytecode = True
    spec.loader.exec_module(module)
    return module


def keycloak():
    fa = load("first_account", "first-account.py")
    kc = fa.Keycloak(os.environ["KC_URL"])
    kc.login(*fa.settings())
    return fa, kc


def state():
    fa, kc = keycloak()
    client = kc.admin("GET", "/clients?clientId=" + fa.API_CLIENT)[0]["id"]
    admins = kc.admin("GET", "/clients/%s/roles/%s/users" % (client, urllib.parse.quote(fa.ROLE)))
    # Keycloak lists every holder of a role, disabled ones too (26.8, JpaUserProvider.getRoleMembersStream)
    admins = [a for a in admins if a.get("enabled")]
    # the rule is in force when the realm uses first-account.py's login flow and that flow has its step
    flow = kc.admin("GET", "").get("browserFlow") == fa.FLOW
    if flow:
        rows = kc.admin("GET", "/authentication/flows/%s/executions" % urllib.parse.quote(fa.FLOW))
        flow = any(e["displayName"] == fa.ADMIN_STEP and e["requirement"] == "CONDITIONAL" for e in rows)
    enrolled = sum(any(c["type"] == "otp" or c["type"].startswith("webauthn")
                       for c in kc.admin("GET", "/users/%s/credentials" % a["id"])) for a in admins)
    print("admins=%d second_factor=%s enrolled=%d" % (len(admins), "yes" if flow else "no", enrolled))


def backup(path):
    _, kc = keycloak()
    data = kc.admin("POST", "/partial-export?exportClients=true&exportGroupsAndRoles=true")
    data["authenticationFlows"] = kc.admin("GET", "/authentication/flows")
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(data, f, indent=1)


def theme():
    if not os.path.exists(os.path.join(KEYCLOAK, "theme.py")):
        return
    _, kc = keycloak()
    load("koval_theme", "theme.py").use_koval_theme(kc)


def panel_secret():
    if sys.stdout.isatty():
        sys.exit("koval: this is for a pipe, not for a screen")
    _, kc = keycloak()
    find = lambda: kc.admin("GET", "/clients?clientId=koval-panel")
    if not find():
        with open(os.path.join(KEYCLOAK, "realm-koval.json"), encoding="utf-8") as f:
            kc.admin("POST", "/clients", next(c for c in json.load(f)["clients"] if c["clientId"] == "koval-panel"))
    client = find()[0]
    if client.get("publicClient"):
        sys.exit("koval: the client koval-panel in Keycloak has no secret (it is public); make it confidential")
    at = "/clients/%s/client-secret" % client["id"]
    print(kc.admin("GET", at).get("value") or kc.admin("POST", at)["value"])


def person(session, server):
    """GET /access/request of the server with the stored login: it names nobody's rights but one's own number."""
    with open(session, encoding="utf-8") as f:
        token = json.load(f)["access_token"]
    request = urllib.request.Request(server + "/access/request", headers={"Authorization": "Bearer " + token})
    opener = urllib.request.build_opener(urllib.request.ProxyHandler({}))
    with opener.open(request, timeout=10) as r:
        seen = json.load(r)
    claims = json.loads(base64.urlsafe_b64decode(token.split(".")[1] + "=" * (-len(token.split(".")[1]) % 4)))
    name = claims.get("email") or claims.get("preferred_username") or claims.get("name") or ""
    text = lambda t: "".join(c if c.isprintable() else "?" for c in str(t))
    print("number=%s" % text(seen["number"]))
    print("role=%s" % ("yes" if seen["has_role"] else "no"))
    print("name=%s" % text(name)[:100])


def provider_check(issuer):
    """What KOVAL's server needs of a provider, asked of the provider itself."""
    def get(url):
        if not (url.startswith("https://") or urllib.parse.urlsplit(url).hostname in ("127.0.0.1", "localhost", "::1")):
            sys.exit("koval: %s is not https" % url)
        with urllib.request.urlopen(url, timeout=20) as r:
            return json.load(r)

    doc = get(issuer + "/.well-known/openid-configuration")
    if doc.get("issuer") != issuer:
        sys.exit("koval: the provider calls itself %r, not %r: give the issuer exactly as it does" % (doc.get("issuer"), issuer))
    if not doc.get("device_authorization_endpoint"):
        sys.exit("koval: the provider has no device authorization endpoint, which koval login needs")
    keys = get(doc["jwks_uri"]).get("keys", [])
    if not any(k.get("kty") == "EC" and k.get("crv") == "P-384" and k.get("use", "sig") == "sig" for k in keys):
        sys.exit("koval: the provider publishes no P-384 signing key: KOVAL takes only ES384 tokens")
    print("ok")


def token_admin(session, issuer, audience, cli_client):
    """Reads the claims of the stored access token. It came straight from the provider to this person, so its
    signature is not checked here; the server checks it."""
    with open(session, encoding="utf-8") as f:
        token = json.load(f)["access_token"]
    head, body = (json.loads(base64.urlsafe_b64decode(p + "=" * (-len(p) % 4))) for p in token.split(".")[:2])
    aud = body.get("aud")
    roles = body.get("resource_access", {}).get("koval-api", {}).get("roles", [])
    ok = (head.get("alg") == "ES384" and body.get("iss") == issuer and body.get("azp") == cli_client
          and audience in (aud if isinstance(aud, list) else [aud]) and "koval-admin" in roles
          and body.get("exp", 0) > time.time() - 3600)
    if not ok:
        sys.exit("koval: this login is not an administrator's as the server reads it")
    print("ok")


def keys_state():
    try:
        keys = json.load(sys.stdin)["keys"]
        active = {k.get("alg") for k in keys if k.get("status", "active") == "active"}
    except (ValueError, KeyError, TypeError, AttributeError):
        print("unknown")
        return
    print("none" if not keys else "ok" if {"ML-DSA-87", "SLH-DSA-SHA2-256s"} <= active else "off")


def config_set(path, key):
    value = sys.stdin.read().strip()
    if not value:
        sys.exit("nothing to store")
    try:
        with open(path, encoding="utf-8") as f:
            config = json.load(f)
    except (OSError, ValueError):
        config = {}
    config[key] = value
    os.makedirs(os.path.dirname(path), mode=0o700, exist_ok=True)
    fd = os.open(path + ".new", os.O_WRONLY | os.O_CREAT | os.O_TRUNC, 0o600)
    with os.fdopen(fd, "w", encoding="utf-8") as f:
        json.dump(config, f, indent=2)
    os.replace(path + ".new", path)


if __name__ == "__main__":
    command, rest = sys.argv[1], sys.argv[2:]
    try:
        {"kc-state": state, "kc-backup": backup, "kc-theme": theme, "config-set": config_set, "keys-state": keys_state,
         "provider-check": provider_check, "kc-panel-secret": panel_secret, "person": person, "token-admin": token_admin}[command](*rest)
    except Exception as e:  # one line for the wizard, which says what to do about it
        sys.exit("koval: %s: %s" % (command, e))
