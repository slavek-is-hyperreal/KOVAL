//! The Polish summary and hint of every error code. The match has no default
//! arm: a new code does not compile without its Polish text.

use crate::error::ErrorCode;

pub fn polish(code: ErrorCode) -> (&'static str, &'static str) {
    use ErrorCode::*;
    match code {
        UsageGeneric => ("Złe opcje albo argumenty.", "Uruchom to polecenie z --help."),
        ServerNotConfigured => ("Nie ustawiono adresu serwera.", "Uruchom: koval config set-server <adres> (albo ustaw KOVAL_SERVER)."),
        NotYetImplemented => (
            "To polecenie jest zaplanowane, ale serwer jeszcze go nie obsługuje.",
            "`koval schema --commands` pokaże, co już działa.",
        ),
        BadRequest => ("Serwer odrzucił zapytanie jako błędne (HTTP 400/422).", "Sprawdź argumenty; powód podany przez serwer jest w komunikacie."),
        LocalIo => ("Nie udało się odczytać albo zapisać pliku lub katalogu na tym komputerze.", "Sprawdź ścieżkę i uprawnienia."),
        NoToken => ("Nie masz jeszcze żadnego logowania ani tokenu.", "Uruchom: koval login (albo ustaw KOVAL_TOKEN)."),
        Unauthorized => (
            "Serwer nie przyjął logowania (HTTP 401): brak go, jest błędne, cofnięte albo wygasło.",
            "Zaloguj się jeszcze raz: koval login. Jeśli używasz tokenu, utwórz nowy.",
        ),
        Forbidden => ("To konto nie ma prawa do tej operacji (HTTP 403).", "Użyj konta albo tokenu z większymi uprawnieniami."),
        TokenSourceUnavailable => (
            "Tego sposobu logowania nie da się tu użyć: logowanie w przeglądarce wymaga człowieka (nie działa w trybie dla programów) albo konto usługi jest ustawione tylko częściowo.",
            "Ustaw KOVAL_OIDC_CLIENT_ID i KOVAL_OIDC_CLIENT_SECRET_FILE albo użyj KOVAL_TOKEN.",
        ),
        LoginRequired => ("Logowanie wygasło albo zostało cofnięte.", "Uruchom: koval login"),
        DeviceCodeExpired => ("Kod logowania wygasł, zanim został potwierdzony.", "Uruchom jeszcze raz: koval login"),
        AccessDenied => (
            "Serwer logowania odmówił (odrzucone przez użytkownika albo niedozwolone).",
            "Sprawdź konto oraz to, czy logowanie kodem jest dozwolone.",
        ),
        IssuerInvalid => (
            "Adres serwera logowania jest niedopuszczalny: musi być https (zwykłe http tylko na tym samym komputerze).",
            "Sprawdź KOVAL_OIDC_ISSUER, wartość w ustawieniach albo /auth/config serwera.",
        ),
        IssuerChanged => (
            "Serwer podaje inny serwer logowania niż ten zapamiętany w ustawieniach. Może to oznaczać włamanie na serwer albo błąd w jego ustawieniach.",
            "Jeśli ta zmiana była planowana, uruchom: koval login --accept-new-issuer",
        ),
        PolicyRefused => (
            "Odmowa zgodnie z zasadami: niedozwolone źródło, zablokowana flaga albo brak wymaganego podpisu.",
            "Zmień zapytanie albo zasady projektu.",
        ),
        NotFound => ("Nie ma takiego zlecenia, wyniku ani profilu (HTTP 404).", "Lista zleceń: koval job list"),
        NotFinished => ("Zlecenie jeszcze się nie skończyło, więc nie ma wyniku.", "Poczekaj na nie: koval job wait <id>"),
        BuildFailed => ("Budowanie projektu się nie udało.", "Przeczytaj błąd: koval job log <id>, a potem popraw projekt."),
        IsaViolation => (
            "Zbudowany program ma instrukcje, których docelowy procesor nie zna, i nie udało się dowieść, że ruszają tylko po sprawdzeniu procesora (CPUID). Komunikat mówi dla każdego miejsca, czy brak tam sprawdzenia, czy nie wiadomo, i dlaczego.",
            "Pozwól SWARogowi zamienić te instrukcje ([swarog] enable = true w koval.toml), usuń wstawki asemblera dla nowszych procesorów albo ustaw [swarog] on_violation = \"warn\", jeśli kod sprawdza procesor w sposób, którego serwer nie umie dowieść.",
        ),
        SwarogFailed => (
            "SWARog nie mógł zadziałać albo odmówił zamiany instrukcji (brak zamiennika, instrukcja niemożliwa do zastąpienia, np. RDPKRU, albo brak zgody na zamianę, która zmienia wyniki).",
            "Przeczytaj w logu wiersze „swarog:”; zgody wpisuje się w [swarog] allow, a wyłącza go [swarog] enable = false.",
        ),
        IsaException => (
            "Wpis [[swarog.exception]] w koval.toml jest błędny albo wygasł (reason i until są wymagane, a data w until nie może już minąć).",
            "Popraw wpis albo usuń go i napraw przyczynę; wyjątek to zgoda tymczasowa i opisana.",
        ),
        SubmoduleRefused => (
            "Odrzucono podmoduł gita: niebezpieczny adres (inny niż zwykłe https), niebezpieczna ścieżka, własne polecenie aktualizacji albo nie udało się pobrać wskazanego commita.",
            "Podmoduły są pobierane tylko z [source] submodules = true, przez https bez hasła, dokładnie w wersji zapisanej w projekcie.",
        ),
        SubmoduleDepth => (
            "Podmoduły są zagnieżdżone głębiej, niż pozwala submodule_depth, albo submodule_depth przekracza limit serwera (KOVAL_MAX_SUBMODULE_DEPTH).",
            "Zwiększ [source] submodule_depth (do limitu serwera) albo spłaszcz zależność.",
        ),
        ClockDependentFailure => (
            "Test [time_travel] przechodzi z prawdziwą datą, ale nie przechodzi, gdy zegar maszyny budującej pokazuje jedną z wybranych chwil (na przykład po przepełnieniu 32-bitowego time_t 2038-01-19T03:14:07Z).",
            "Przeczytaj w logu wiersze time-travel; trzymaj czas w typach 64-bitowych (time_t, int64_t) albo ustaw [time_travel] on_failure = \"warn\", zanim to naprawisz.",
        ),
        TimeTravelFailed => (
            "Test [time_travel] nie dał odpowiedzi: tabela jest błędna, program nie działa w maszynie budującej, nie przechodzi też z prawdziwą datą, nie udało się przestawić zegara albo zabrakło wyników.",
            "Sprawdź [time_travel] w koval.toml (run to nazwa zwróconego programu; chwile to gotowe nazwy albo RRRR-MM-DDTGG:MM:SSZ) oraz log zlecenia.",
        ),
        ExtLinkFailed => (
            "Reguła SWARog Ext ([swarog_ext] link) została odrzucona albo nie dało się jej dowieść: nieznana reguła, nie pasuje do tego budowania, sprawdzian znalazł różnicę między funkcją a zamiennikiem albo nie dał odpowiedzi. Nieudany sprawdzian zatrzymuje zlecenie przed budowaniem.",
            "Przeczytaj błąd i wiersze swarog-ext w logu; usuń regułę z [swarog_ext] link, jeśli nie pasuje do projektu.",
        ),
        ExtLinkNotRedirected => (
            "Zbudowany program nadal woła funkcję, którą zastępuje reguła SWARog Ext: ma jej własną wersję (--wrap nie zmienia wywołań w tym samym pliku) albo został połączony bez LDFLAGS.",
            "Błąd wymienia te miejsca. Niech budowanie używa LDFLAGS albo ustaw [swarog_ext] on_unredirected = \"warn\", żeby je przyjąć i zapisać.",
        ),
        Infra => ("Serwer ma problem u siebie (HTTP 5xx albo pełna kolejka).", "Spróbuj ponownie za chwilę."),
        Network => ("Nie udało się połączyć z serwerem.", "Sprawdź adres serwera i sieć: koval config show"),
        BadResponse => ("Serwer odpowiedział czymś, czego ten program nie rozumie.", "Program i serwer mogą być w niezgodnych wersjach; zaktualizuj koval."),
        Timeout => ("Minął czas czekania; zlecenie może nadal trwać.", "Wróć do czekania: koval job wait <id>"),
        RateLimited => ("Za dużo zapytań naraz (HTTP 429).", "Odczekaj podany czas i spróbuj ponownie."),
        Cancelled => ("Zlecenie anulowano.", "W razie potrzeby zleć budowanie jeszcze raz."),
        JobFinished => (
            "Tego zlecenia nie da się już anulować: skończyło się (udane albo nie) albo właśnie podpisuje wynik.",
            "Sprawdź je: koval job status <id>. Wynik i log skończonego zlecenia zostają dostępne.",
        ),
        Interrupted => ("Przerwano koval (Ctrl+C) w trakcie czekania albo pobierania. Zlecenie na serwerze trwa dalej.", "Żeby je zatrzymać: koval job cancel <id>"),
        VerifyFailed => ("Podpis albo suma kontrolna się nie zgadza.", "Nie używaj tego pliku."),
        SignatureMissing => (
            "Brakuje wymaganego podpisu: poświadczenie Kovala musi mieć oba podpisy, ML-DSA-87 i SLH-DSA-SHA2-256s, na oświadczeniu i na wpisie dziennika.",
            "Nie używaj tego pliku. Pobierz poświadczenie jeszcze raz z serwera (GET /build/{id}/provenance); jeden podpis nigdy nie wystarcza.",
        ),
        SignatureInvalid => (
            "Podpis się nie zgadza: oświadczenie albo wpis dziennika zmieniono po podpisaniu lub podpis jest uszkodzony.",
            "Nie używaj tego pliku. Lista `checks` w wyniku --json mówi, który podpis zawiódł.",
        ),
        DigestMismatch => (
            "Suma SHA-512 / SHA-384 pliku różni się od tej w podpisanym oświadczeniu (nie ten plik albo plik podmieniony).",
            "Nie używaj tego pliku. Sprawdź, czy poświadczenie należy do niego.",
        ),
        UntrustedKey => (
            "Podpis zrobiono kluczem, któremu nie ufasz, kluczem złego rodzaju albo innym niż wymieniony w podpisanym oświadczeniu.",
            "Wskaż klucze serwera przez --keys <plik> (z GET /keys, pobrane drogą, której ufasz); po zmianie kluczy dopisz do pliku nowe.",
        ),
        LogProofInvalid => (
            "Dowód wpisu w publicznym dzienniku nie prowadzi do jego podpisanego stanu albo do niego nie pasuje.",
            "Nie używaj tego pliku; nie ma dowodu, że oświadczenie jest w dzienniku serwera.",
        ),
        BundleMalformed => (
            "Nie da się odczytać poświadczenia: nieznany format, zły zapis JSON, zły rodzaj treści albo nieobsługiwany algorytm.",
            "Pobierz poświadczenie jeszcze raz; sprawdź, czy ta wersja koval obsługuje jego format.",
        ),
        NoTrustedKeys => (
            "Brak kluczy publicznych do sprawdzenia podpisu: nie podano --keys i nie pobrano ich z serwera.",
            "Podaj --keys <plik> (zapisany dokument GET /keys) albo ustaw adres serwera i użyj --fetch-keys.",
        ),
    }
}
