"""KOVAL's login pages in a realm that exists already (a new realm gets them from realm-koval.json).
Python standard library only. Used by the installation wizard: use_koval_theme(kc), where kc is a logged-in
Keycloak of first-account.py. By hand, on the machine of Keycloak: KOVAL_DATA_DIR=<directory> python3 theme.py"""
import os

THEME, LANGUAGES = "koval", ("en", "pl")
PL = (os.environ.get("LC_ALL") or os.environ.get("LC_MESSAGES") or os.environ.get("LANG") or "").lower().startswith("pl")


def say(en, pl):
    return pl if PL else en


class ThemeMissing(Exception):
    pass


def use_koval_theme(kc):
    """Switches the realm to KOVAL's login pages, in English and Polish. Can run repeatedly; languages the realm
    has already and its default language stay. Returns True when something changed. Raises ThemeMissing when Keycloak
    does not have the theme: a realm that names a missing theme would quietly show Keycloak's own pages."""
    if THEME not in [t["name"] for t in kc.call("GET", "/admin/serverinfo")["themes"].get("login", [])]:
        raise ThemeMissing(say("Keycloak does not see the login theme '%s'. After an update: systemctl restart koval-keycloak",
                               "Keycloak nie widzi wyglądu logowania '%s'. Po aktualizacji: systemctl restart koval-keycloak") % THEME)
    realm = kc.admin("GET", "")
    have = realm.get("supportedLocales") or [] if realm.get("internationalizationEnabled") else []
    want = {"loginTheme": THEME, "internationalizationEnabled": True,
            "supportedLocales": sorted({*have, *LANGUAGES}), "defaultLocale": realm.get("defaultLocale") if have and realm.get("defaultLocale") else "en"}
    now = {**{k: realm.get(k) for k in want}, "supportedLocales": sorted(have)}
    if now == want:
        return False
    kc.admin("PUT", "", want)
    after = kc.admin("GET", "")
    if {**{k: after.get(k) for k in want}, "supportedLocales": sorted(after.get("supportedLocales") or [])} != want:
        raise ThemeMissing(say("Keycloak did not take the login theme", "Keycloak nie przyjął wyglądu logowania"))
    return True


if __name__ == "__main__":
    import importlib.util
    import sys
    spec = importlib.util.spec_from_file_location("first_account", os.path.join(os.path.dirname(os.path.abspath(__file__)), "first-account.py"))
    first_account = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(first_account)
    try:
        client = first_account.Keycloak(os.environ.get("KC_URL", "http://127.0.0.1:8180"))
        client.login(*first_account.settings())
        print(say("The login pages now look like KOVAL.", "Strony logowania wyglądają teraz jak KOVAL.") if use_koval_theme(client)
              else say("Nothing to change.", "Nie ma czego zmieniać."))
    except (ThemeMissing, first_account.Stop) as e:
        sys.exit("koval: %s" % e)
