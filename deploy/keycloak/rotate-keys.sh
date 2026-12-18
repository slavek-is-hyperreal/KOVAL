#!/bin/bash
# Keeps the KOVAL realm's token-signing keys on P-384 and rotates them fast.
# Background: the NSA advisory of December 2026 points away from 256-bit
# curves (P-256, Curve25519/Ed25519) and from short RSA; P-384 is the interim
# choice until Keycloak signs tokens with ML-DSA. Short-lived keys limit what
# a key recovered later could sign.
#
# Each run (idempotent):
#  - if the active ES384 key is older than ROTATE_EVERY (or missing), creates
#    a new generated P-384 key with a higher priority;
#  - older ES384 keys become passive (verify only, sign nothing) for GRACE
#    seconds, then are deleted;
#  - every other signing key provider (RSA-2048, EdDSA, ECDSA P-256 ...) and
#    the RSA-OAEP encryption key are disabled.
# HMAC/AES realm keys (internal, symmetric) are left alone.
#
# Env: KOVAL_DATA_DIR (reads keycloak/keycloak.env), KC_URL (default
# http://127.0.0.1:8180), ROTATE_EVERY (s, default 21600 = 6 h),
# GRACE (s, default 3600; must exceed the access-token lifetime).
set -euo pipefail
: "${KOVAL_DATA_DIR:?set KOVAL_DATA_DIR}"
KC_URL=${KC_URL:-http://127.0.0.1:8180}
ROTATE_EVERY=${ROTATE_EVERY:-21600}
GRACE=${GRACE:-3600}
REALM=koval
env_file="$KOVAL_DATA_DIR/keycloak/keycloak.env"
pw=$(sed -n 's/^KC_BOOTSTRAP_ADMIN_PASSWORD=//p' "$env_file")
user=$(sed -n 's/^KC_BOOTSTRAP_ADMIN_USERNAME=//p' "$env_file")
[ -n "$pw" ] && [ -n "$user" ] || { echo "no admin credentials in keycloak.env" >&2; exit 1; }
# The password goes through stdin (printf is a builtin), never argv.
tok=$(printf 'grant_type=password&client_id=admin-cli&username=%s&password=%s' "$user" "$pw" |
  curl -sf -d @- "$KC_URL/realms/master/protocol/openid-connect/token" |
  python3 -I -c 'import json,sys; print(json.load(sys.stdin)["access_token"])')
unset pw
export tok KC_URL REALM ROTATE_EVERY GRACE
python3 -I - <<'PY'
import json, os, time, urllib.request
base, realm, tok = os.environ["KC_URL"], os.environ["REALM"], os.environ["tok"]
every, grace = int(os.environ["ROTATE_EVERY"]), int(os.environ["GRACE"])
def call(method, path, body=None):
    req = urllib.request.Request(f"{base}/admin/realms/{realm}{path}", method=method,
        data=None if body is None else json.dumps(body).encode(),
        headers={"Authorization": f"Bearer {tok}", "Content-Type": "application/json"})
    with urllib.request.urlopen(req) as r:
        d = r.read()
        return json.loads(d) if d else None
now = int(time.time())
realm_id = call("GET", "")["id"]
comps = call("GET", "/components?type=org.keycloak.keys.KeyProvider")
ours = []
for c in comps:
    name = c.get("name", "")
    if name.startswith("koval-es384-"):
        ours.append((int(name.rsplit("-", 1)[1]), c))
    elif c["providerId"] in ("hmac-generated", "aes-generated", "hmac-generated-hs512"):
        continue
    elif c.get("config", {}).get("enabled", ["true"]) != ["false"]:
        c.setdefault("config", {})["enabled"] = ["false"]
        c["config"]["active"] = ["false"]
        call("PUT", f"/components/{c['id']}", c)
        print("disabled", c["providerId"], name)
ours.sort(key=lambda x: x[0])
newest = ours[-1][0] if ours else 0
if now - newest >= every:
    call("POST", "/components", {"name": f"koval-es384-{now}", "providerId": "ecdsa-generated",
        "providerType": "org.keycloak.keys.KeyProvider", "parentId": realm_id,
        "config": {"priority": [str(now)], "enabled": ["true"], "active": ["true"],
                   "ecdsaEllipticCurveKey": ["P-384"], "ecGenerateCertificate": ["false"]}})
    print("created", f"koval-es384-{now}")
    newest = now
for created, c in ours:
    if created == newest:
        continue
    # A key retired at the creation time of its successor; delete after GRACE.
    succ = min(t for t, _ in ours + [(newest, None)] if t > created)
    if now - succ >= grace:
        call("DELETE", f"/components/{c['id']}")
        print("deleted", c["name"])
    elif c["config"].get("active") != ["false"]:
        c["config"]["active"] = ["false"]
        call("PUT", f"/components/{c['id']}", c)
        print("passive", c["name"])
r = call("GET", "")
if r.get("defaultSignatureAlgorithm") != "ES384":
    r["defaultSignatureAlgorithm"] = "ES384"
    call("PUT", "", r)
    print("defaultSignatureAlgorithm=ES384")
PY
