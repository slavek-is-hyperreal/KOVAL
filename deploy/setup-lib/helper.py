"""Small jobs of deploy/setup.sh that need no root. Python standard library only.

  helper.py kc-state               -> "admins=N second_factor=yes|no"
  helper.py kc-backup <file>       settings of the realm (not the users), mode 600
  helper.py kc-theme               KOVAL's look for the login page, when theme.py is there
  helper.py config-set <file> <key>  value read from standard input into koval's config.json

The kc- commands read KOVAL_DATA_DIR and KC_URL, as first-account.sh does; how they reach Keycloak is
first-account.py's own code.
"""
import importlib.util
import json
import os
import sys
import urllib.parse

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
    # the rule is in force when the realm uses first-account.py's login flow and that flow has its step
    flow = kc.admin("GET", "").get("browserFlow") == fa.FLOW
    if flow:
        rows = kc.admin("GET", "/authentication/flows/%s/executions" % urllib.parse.quote(fa.FLOW))
        flow = any(e["displayName"] == fa.ADMIN_STEP and e["requirement"] == "CONDITIONAL" for e in rows)
    print("admins=%d second_factor=%s" % (len(admins), "yes" if flow else "no"))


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
        {"kc-state": state, "kc-backup": backup, "kc-theme": theme, "config-set": config_set}[command](*rest)
    except Exception as e:  # one line for the wizard, which says what to do about it
        sys.exit("koval: %s: %s" % (command, e))
