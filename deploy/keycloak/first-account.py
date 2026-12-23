"""See first-account.sh. Python standard library only."""
import getpass
import json
import os
import re
import sys
import urllib.error
import urllib.parse
import urllib.request

REALM, API_CLIENT, ROLE = "koval", "koval-api", "koval-admin"
MIN_PASSWORD = 12
PL = (os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES") or os.environ.get("LANG") or "").lower().startswith("pl")


def say(en, pl):
    return pl if PL else en


class Stop(Exception):
    pass


def settings():
    path = os.path.join(os.environ["KOVAL_DATA_DIR"], "keycloak", "keycloak.env")
    try:
        with open(path, encoding="utf-8") as f:
            env = dict(line.rstrip("\n").split("=", 1) for line in f if "=" in line)
        return env["KC_BOOTSTRAP_ADMIN_USERNAME"], env["KC_BOOTSTRAP_ADMIN_PASSWORD"]
    except (OSError, KeyError):
        raise Stop(say("cannot read %s: run this as the operator who installed Keycloak",
                       "nie mogę odczytać %s: uruchom to jako użytkownik, który instalował Keycloak") % path)


class Keycloak:
    def __init__(self, url):
        host = urllib.parse.urlsplit(url).hostname
        if not url.startswith("https://") and host not in ("127.0.0.1", "localhost", "::1"):
            raise Stop(say("KC_URL must be https or this machine", "KC_URL musi być https albo wskazywać ten komputer"))
        self.url, self.token, self.who = url.rstrip("/"), None, None

    def call(self, method, path, body=None, form=None):
        data, headers = None, {}
        if form is not None:
            data = urllib.parse.urlencode(form).encode()
        elif body is not None:
            data, headers["Content-Type"] = json.dumps(body).encode(), "application/json"
        if self.token:
            headers["Authorization"] = "Bearer " + self.token
        request = urllib.request.Request(self.url + path, method=method, data=data, headers=headers)
        with urllib.request.urlopen(request, timeout=20) as r:
            text = r.read()
        return json.loads(text) if text else None

    def login(self, user, password):
        self.token, self.who = None, (user, password)
        try:
            self.token = self.call("POST", "/realms/master/protocol/openid-connect/token", form={
                "grant_type": "password", "client_id": "admin-cli", "username": user, "password": password})["access_token"]
        except urllib.error.HTTPError:
            raise Stop(say("Keycloak does not accept the password from keycloak.env (was it changed?)",
                           "Keycloak nie przyjmuje hasła z keycloak.env (czy było zmieniane?)"))

    def admin(self, method, path, body=None):
        """The token lives for a minute and a person types longer than that: on 401 log in again, once."""
        path = "/admin/realms/" + REALM + path
        try:
            return self.call(method, path, body)
        except urllib.error.HTTPError as e:
            if e.code != 401 or not self.who:
                raise
        self.login(*self.who)
        return self.call(method, path, body)


FLOW, ADMIN_STEP = "koval browser", "koval administrators: second factor"


def require_second_factor(kc):
    """Administrators log in with a second factor (TOTP), always: a rule of the login flow, not a setting of the
    account. Who has none yet must set it up before the login goes on; who deletes it, again. Can run repeatedly."""
    executions = "/authentication/flows/%s/executions" % urllib.parse.quote(FLOW)

    def add(parent, provider, config=None):
        kc.admin("POST", "/authentication/flows/%s/executions/execution" % urllib.parse.quote(parent), {"provider": provider})
        new = [e for e in kc.admin("GET", executions) if e.get("providerId") == provider and not e.get("authenticationConfig")][-1]
        new["requirement"] = "REQUIRED"
        kc.admin("PUT", executions, new)
        if config:
            kc.admin("POST", "/authentication/executions/%s/config" % new["id"], config)

    if FLOW not in [f["alias"] for f in kc.admin("GET", "/authentication/flows")]:
        kc.admin("POST", "/authentication/flows/browser/copy", {"newName": FLOW})
    rows = kc.admin("GET", executions)
    if ADMIN_STEP not in [e["displayName"] for e in rows]:
        forms = next(e for e in rows if e.get("authenticationFlow") and e["level"] == 0 and "forms" in e["displayName"])
        otp = next(i for i, e in enumerate(rows) if e.get("providerId") == "auth-otp-form")
        usual = next(e for e in reversed(rows[:otp]) if e.get("authenticationFlow") and e["level"] < rows[otp]["level"])
        role = "%s.%s" % (API_CLIENT, ROLE)
        # the usual "whoever has a second factor" step leaves administrators to the step below (else they are asked twice)
        add(usual["displayName"], "conditional-user-role", {"alias": "not an administrator", "config": {"condUserRole": role, "negate": "true"}})
        kc.admin("POST", "/authentication/flows/%s/executions/flow" % urllib.parse.quote(forms["displayName"]),
                 {"alias": ADMIN_STEP, "type": "basic-flow", "provider": "registration-page-form", "description": "KOVAL administrators"})
        step = next(e for e in kc.admin("GET", executions) if e["displayName"] == ADMIN_STEP)
        step["requirement"] = "CONDITIONAL"
        kc.admin("PUT", executions, step)
        add(ADMIN_STEP, "conditional-user-role", {"alias": "administrator", "config": {"condUserRole": role, "negate": "false"}})
        add(ADMIN_STEP, "auth-otp-form")
    rows = kc.admin("GET", executions)
    at = next(i for i, e in enumerate(rows) if e["displayName"] == ADMIN_STEP)
    inside = {e.get("providerId"): e["requirement"] for e in rows[at + 1:] if e["level"] > rows[at]["level"]}
    otp = next(i for i, e in enumerate(rows) if e.get("providerId") == "auth-otp-form")
    above = next(i for i in range(otp, -1, -1) if rows[i]["level"] < rows[otp]["level"])
    below = next((i for i in range(otp, len(rows)) if rows[i]["level"] < rows[otp]["level"]), len(rows))
    beside = [e.get("providerId") for e in rows[above + 1:below] if e["level"] == rows[otp]["level"]]
    if "conditional-user-role" not in beside or rows[at]["requirement"] != "CONDITIONAL" or inside != {"conditional-user-role": "REQUIRED", "auth-otp-form": "REQUIRED"}:
        raise Stop(say("the login flow '%s' was changed by hand; no administrator is created without a second factor",
                       "proces logowania '%s' był zmieniany ręcznie; bez drugiego składnika nie tworzę administratora") % FLOW)
    kc.admin("PUT", "", {"browserFlow": FLOW})
    if kc.admin("GET", "").get("browserFlow") != FLOW:
        raise Stop(say("Keycloak did not take the login flow", "Keycloak nie przyjął procesu logowania"))


def ask(text, check, hint):
    while True:
        value = input(text + ": ").strip()
        if check(value):
            return value
        print("  " + hint)


def ask_password():
    while True:
        first = getpass.getpass(say("Password (at least %d characters, not shown): ",
                                    "Hasło (co najmniej %d znaków, nie będzie widoczne): ") % MIN_PASSWORD)
        if len(first) < MIN_PASSWORD:
            print("  " + say("too short", "za krótkie"))
        elif first != getpass.getpass(say("The same again: ", "Jeszcze raz to samo: ")):
            print("  " + say("the two are different", "hasła się różnią"))
        else:
            return first


def main():
    kc = Keycloak(os.environ["KC_URL"])
    kc.login(*settings())
    # the rule comes first, the account and its role after it
    require_second_factor(kc)
    client = kc.admin("GET", "/clients?clientId=" + API_CLIENT)[0]["id"]
    role = kc.admin("GET", "/clients/%s/roles/%s" % (client, ROLE))
    print(say("The first KOVAL account. It will be an administrator.\n",
              "Pierwsze konto w KOVAL-u. Będzie administratorem.\n"))
    word = lambda v: 0 < len(v) <= 100 and v.isprintable()
    email = ask(say("E-mail (this is your login)", "E-mail (to będzie Twój login)"),
                lambda v: re.fullmatch(r"[^\s@]+@[^\s@]+\.[^\s@]+", v) is not None,
                say("this does not look like an address", "to nie wygląda na adres")).lower()
    found = kc.admin("GET", "/users?exact=true&email=" + urllib.parse.quote(email))
    if found:
        user = found[0]["id"]
        if input(say("This account exists. Make it an administrator? [y/N] ",
                     "Takie konto już jest. Zrobić z niego administratora? [t/N] ")).strip().lower() not in ("y", "t", "yes", "tak"):
            raise Stop(say("nothing was changed", "nic nie zmieniłem"))
    else:
        first = ask(say("First name", "Imię"), word, say("please type a name", "wpisz imię"))
        last = ask(say("Last name", "Nazwisko"), word, say("please type a name", "wpisz nazwisko"))
        kc.admin("POST", "/users", {
            "username": email, "email": email, "emailVerified": True, "enabled": True, "firstName": first, "lastName": last,
            "credentials": [{"type": "password", "value": ask_password(), "temporary": False}]})
        user = kc.admin("GET", "/users?exact=true&email=" + urllib.parse.quote(email))[0]["id"]
    kc.admin("POST", "/users/%s/role-mappings/clients/%s" % (user, client), [{"id": role["id"], "name": role["name"]}])
    have = {r["name"] for r in kc.admin("GET", "/users/%s/role-mappings/clients/%s/composite" % (user, client))}
    if not {"koval-read", "koval-build", "koval-admin"} <= have:
        raise Stop(say("the account exists, but its roles are incomplete: ", "konto jest, ale brakuje mu ról: ") + ", ".join(sorted(have)))
    kc.admin("POST", "/users/%s/logout" % user)  # a login from before the rule does not count
    print(say("\nDone. Now log in with:  koval login\nAdministrators need a second factor: at the first login the page shows a "
              "QR code.\nHave an authenticator app ready (Aegis, FreeOTP, Google Authenticator, 1Password...).",
              "\nGotowe. Teraz zaloguj się:  koval login\nAdministrator musi mieć drugi składnik: przy pierwszym logowaniu strona "
              "pokaże kod QR.\nPrzygotuj aplikację z kodami (Aegis, FreeOTP, Google Authenticator, 1Password...)."))


if __name__ == "__main__":
    try:
        main()
    except Stop as e:
        sys.exit("koval: %s" % e)
    except urllib.error.HTTPError as e:
        sys.exit("koval: Keycloak: HTTP %d %s" % (e.code, e.read(300).decode("utf-8", "replace")))
    except urllib.error.URLError as e:
        sys.exit(say("koval: Keycloak does not answer: %s", "koval: Keycloak nie odpowiada: %s") % e.reason)
    except (KeyboardInterrupt, EOFError):
        sys.exit("\n" + say("koval: stopped", "koval: przerwane"))
