[English](README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo/koval-dark.svg">
  <img alt="KOVAL: młot uderza w kowadło, lecą iskry" src="docs/brand/logo/koval-light.svg" width="260">
</picture>

**KOVAL mierzy komputer z Linuksem i buduje programy ze źródeł dokładnie pod jego procesor.** Gdy program wymaga instrukcji, których procesor nie ma, SWARog wstawia w ich miejsce inne, dające ten sam wynik, albo zatrzymuje budowanie i mówi, czego brakuje.

Wydania jeszcze nie ma, publicznego serwera też nie. Ta gałąź to kolejna wersja w trakcie prac; cały kod można przeczytać i zbudować ze źródeł na licencji MIT.

<img alt="Netbook Eee PC z uruchomionym bitnet.cpp Microsoftu skompilowanym ze SWARogiem: procesor Celeron M 900 MHz, 989 MB pamięci, dokończone przez model zdanie, 20 tokenów po 7,5 s na token, 2 minuty 51 sekund." src="site/img/blog/eee-pc-bitnet.jpg" width="480">

Celeron M 900 MHz bez SSE3 i z 1 GB pamięci uruchomił `bitnet.cpp` Microsoftu (skompilowany pod AVX2) bez zmian w kodzie źródłowym. SWARog podmienił instrukcje w 1794 miejscach; w dwóch próbach po 64 tokeny wynik był identyczny co do bajtu jak na Core i5. Przy ok. 7,5 s na token nie nadaje się to do rozmowy, a tę wersję zbudowano ręcznie, jeszcze nie przez serwer KOVAL‑a. [Przeczytaj wpis.](site/blog/posts/2026-12-23-llm-computer-at-home/pl.md)

**Dokąd dalej:**
[Mam stary komputer](#mam-stary-komputer) ·
[Publikuję programy](#publikuję-programy) ·
[Chcę własny serwer budujący](#chcę-własny-serwer-budujący) ·
[Pełny stan i szczegóły](docs/status.md)

---

## Mam stary komputer

<img alt="Regi, zmęczony procesor z żółtymi wstawionymi zębami na czerwonym papierze" src="docs/brand/mascot/png/replaced-sheet-480.png" width="96" align="right">

**SWARog** (`plugins/swarog/`) to deterministyczna wtyczka do LLVM, która zamienia instrukcje wektorowe x86 (AVX2, AVX, SSE4, SSE3, BMI, AES-NI, SHA i większość AVX-512) na kod zrozumiały dla starszego procesora, bez przepisywania źródeł. Na tej gałęzi `swarog-as` podmienia także 94 instrukcje ogólne i SSE3–SSE4.2 w plikach asemblera `.s`/`.S` projektów w C, C++ i Ruście ([assembly.md](plugins/swarog/docs/assembly.md)). Wymaga świeżo zbudowanych obrazów.

**Najkrótsza droga, żeby spróbować** (wymaga pakietów deweloperskich LLVM 18/19/23, CMake 3.16+, kompilatora C++17, Pythona 3 i `objdump`):

```bash
cd plugins/swarog
cmake -S . -B build-llvm18 -DLLVM_DIR=/usr/lib/llvm-18/lib/cmake/llvm
cmake --build build-llvm18

SWAROG_TARGET_CPU=ivybridge clang-18 -O2 -mavx2 \
  -fpass-plugin=build-llvm18/SWARogLower-llvm18.so -c kernel.c
```

Dla LLVM 19 lub 23 trzeba zbudować wtyczkę pod tę samą wersję LLVM i użyć jej `clang` oraz pliku `.so` (`SWARogLower-llvm19.so` / `SWARogLower-llvm23.so`). Dla Rusta droga prowadzi przez bitcode, `opt` i `llc` ([plugins/swarog/README.md](plugins/swarog/README.md#how-it-works)).

**Ograniczenia:**
- Tylko x86; `swarog-as` nie podmienia AVX/AVX-512 w `.s`/`.S`, wstawek asemblerowych, `nasm` ani `yasm`. Wstawki są w trakcie prac.
- Arytmetyka FP16 jest zastępowana, a AMX w 64-bitowych programach na Linuksa; jedno i drugie wymaga nowo zbudowanych obrazów. AVX512ER i większość AVX10.2 są odrzucane.
- Zamienniki są większe i wolniejsze od prawdziwych instrukcji; przybliżenia wymagają jawnej zgody (`SWAROG_ALLOW`).
- Przetestowane wyłącznie na LLVM 18, 19 i 23. Szczegóły (po angielsku): [plugins/swarog/README.md](plugins/swarog/README.md).

---

## Publikuję programy

**`swarog doctor`** szuka w gotowym pliku ELF x86 (i w bibliotekach współdzielonych, których używa) instrukcji niedostępnych na wybranym procesorze docelowym, klasyfikuje je według reguł SWARoga i statyczną analizą przepływu danych sprawdza, czy stoją za testem CPUID lub `ifunc`.

**Najkrótsza droga, żeby spróbować** (wymaga Rusta / Cargo):

```bash
cargo build -p swarog-doctor
target/debug/swarog doctor sciezka/do/programu --target x86-64-v2
```

Dodaj `--json`, jeśli wynik ma czytać skrypt, `--no-closure`, żeby pominąć biblioteki, albo podaj plik profilu sprzętowego `.json` zamiast nazwy procesora.

W GitHub Actions działa na tym [`action/doctor`](action/doctor/README.md) (w repozytorium, jeszcze niewydana; pierwsze uruchomienie kompiluje ją przez `cargo`).

**Ograniczenia:**
- Wyłącznie analiza statyczna; nie obsługuje zrzutów core, źródeł ani IR, nie potwierdza wyników w Intel SDE.
- Dowody osłon CPUID działają tylko dla x86-64. Programy 32-bitowe i biblioteki statyczne nigdy nie dostają dowodu.
- Tablice skoków, flagi na stercie lub eksportowane (jak w OpenSSL) i resolvery `ifunc` pytające inny moduł kończą się wynikiem `unknown`.
- Domyślne `fail-on: unguarded` przepuszcza miejsca `unknown` z ostrzeżeniem; ściślejszy tryb to `fail-on: unknown`. Szczegóły (po angielsku): [docs/swarog-doctor.md](docs/swarog-doctor.md).

---

## Chcę własny serwer budujący

<img alt="Regi, zmęczony procesor z miarką krawiecką zamiast ust na pomarańczowym papierze" src="docs/brand/mascot/png/measuring-sheet-480.png" width="96" align="right">

**KOVAL** oddziela pomiar sprzętu od kompilacji. `koval-probe` bada docelowy komputer; serwer zamienia ten profil na flagi kompilatora, buduje Rusta lub C/C++ w odizolowanej mikro-maszynie Firecracker bez sieci i oddaje program dla tej właśnie maszyny. Ta gałąź dodaje `[[fetch]]`, przepisy (`--recipe`), podpowiedzi opcji, dziennik zdarzeń (`koval log`), jednorazowe kody instalacji (`koval install-code`) oraz `KOVAL_ROLE_MAP` dla dowolnego dostawcy OIDC.

**Najkrótsza droga, żeby spróbować** (Linux x86-64 z KVM, systemd, `rustup`, `git` 2.37+ oraz Dockerem z Compose, jeśli nie używasz własnego dostawcy OIDC):

```bash
deploy/setup.sh --check    # tylko sprawdza, niczego nie zmienia
deploy/setup.sh            # pokazuje plan, zanim cokolwiek zmieni
```

**Ograniczenia:**
- **Gotowe jądro i obrazy maszyn wirtualnych nie są publikowane.** Buduje się je samemu skryptami `core/sandbox/kernel/build.sh`, `plugins/rust/build-rust-image.sh` i `plugins/c/build-c-image.sh` ([docs/install.md](docs/install.md#guest-kernel-and-images)). Bez nich serwer wstaje, ale nic nie zbuduje.
- Wymagany jest dostawca tożsamości OpenID Connect; nie ma już starych tokenów API.
- Rust wymaga `Cargo.lock` i zależności wyłącznie z crates.io. C/C++ pobiera zadeklarowane `[[fetch]]` i włączone submoduły gita przed startem VM; bez Mesona.
- Kilka nowych części jest **w trakcie podpinania** (nie działają jeszcze od końca do końca): KOVAL Guard, komputer jako drugi składnik, potwierdzanie groźnych działań, wczytywanie wtyczek w serwerze i formularze próśb o dostęp ([docs/status.md](docs/status.md#status)).

<details>
<summary>Krótkie polecenia po uruchomieniu serwera (CLI i ręczna instalacja)</summary>

```bash
# Ręczna instalacja (pełny opis w docs/install.md i docs/deployment-firecracker.md)
cargo build --release --locked -p server -p koval-cli
sudo core/sandbox/setup-host.sh /path/to/release-v1.19.0-x86_64
sudo KOVAL_FETCH_SYSROOT=/usr/local/lib/koval/rust-1.101.0 \
     deploy/systemd/install-service.sh target/release/server

# Polecenia klienta
koval config set-server http://127.0.0.1:8090
koval login
koval build https://github.com/you/my-project --output out --wait
koval build https://github.com/you/my-project --recipe my-recipe.toml --wait
koval log
```

Dla innego komputera wystarczy uruchomić na nim `koval probe --save machine.json`, a potem `koval build <url> --profile machine.json --output out`. Do pracy bez sandboxa (tylko Rust, nigdy dla obcego kodu): `KOVAL_SANDBOX=host-unsafe-dev cargo run -p server` (port 8080; Docker Compose używa 8731 i nie konfiguruje Firecrackera). Pełny opis ręcznej drogi: [docs/status.md](docs/status.md#quick-start-the-manual-way).

</details>

---

## Co zmierzono

| Test | Wynik | Kontekst |
|---|---|---|
| Zestaw testów SWARoga na Celeronie M (900 MHz, bez SSE3) | **84 z 84** | 28 programów 32-bitowych zbudowanych na LLVM 18, 19 i 23; wynik identyczny co do bajtu jak na Haswellu w Intel SDE ([real-hardware.md](plugins/swarog/docs/real-hardware.md)) |
| BitNet na Eee PC (Celeron M, 1 GB RAM) | **działa**, ok. 7,5 s na token | 1794 podmienione miejsca bez zmian w źródłach; dwie próby po 64 tokeny identyczne co do bajtu jak na Core i5. Falcon-E 1B ok. 7,5 s/tok (tryb szybszy ok. 5,2 s/tok), BitNet 2B ok. 35 s/tok. Zbudowane ręcznie ([wpis](site/blog/posts/2026-12-23-llm-computer-at-home/pl.md)) |
| BitNet na Ivy Bridge (i5-3450, czyste pomiary 2026-12-19) | **???? → słowa**, 11,3 tok/s (tg32) | Z opcją `fma-unfused` (dokładne FMA: 2,0 tok/s; ręczny kod SSSE3: 13,0 tok/s; zwykła kompilacja zwracała 64 znaki `?`). Zbudowane ręcznie ([raport](archive/2026-12-18-results-bitnet-2026-12/results-bitnet-2026-12.md)) |
| llama.cpp `b13418` na Core i5-3450 (TriLM 1,5 B) | pp64 **21,9** zamiast **9,1**; tg32 **13,3** zamiast **6,5** tok/s | Zbudowane przez KOVAL‑a w mikro-maszynie; wynik identyczny co do bajtu. **Różnica wzięła się głównie z nowszego kompilatora** (GCC 14.2 zamiast 11.4), nie z doboru instrukcji pod procesor ([raport](archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md)) |
| Pokrycie x86 (pomiary z 24 i 26 grudnia 2026) | **87–88%** się buduje, **77–80%** pewne | Rust (6317), C (6775), C++ (6775). Rust na Core 2: 5499/6291 funkcji (87%), 895/1019 instrukcji (87%), 1301/2046 (63%) z Intel XED 2026.11.29 ([support-matrix.md](plugins/swarog/docs/support-matrix.md)) |

---

## Co się buduje, a co jeszcze nie

Zestaw 20 popularnych projektów budowanych bez zmian 25 grudnia 2026 dla Ivy Bridge:

- **13 buduje się bez niczego:** llama.cpp, xxHash, zstd (z obrazem testowym `swarog-as`), whisper.cpp, lz4, brotli, SQLite, libjpeg-turbo, OpenBLAS (tylko biblioteka statyczna; pod inny procesor wymaga opcji), hexyl, ripgrep, fd, bat (ostatnie trzy z ostrzeżeniem).
- **3 wymagają opcji** (podpowiadanych przez KOVAL‑a w tej gałęzi): BLIS, ncnn, x265.
- **4 jeszcze się nie budują:** curl (brak pakietów deweloperskich OpenSSL), dav1d (Meson), FFTW (w gicie brakuje generowanych plików), BitNet (etap instalacji szuka brakującego pliku; zbudowany ręcznie ze SWARogiem działa).

Pełna tabela, ograniczenia, układ katalogów i powiązane projekty: [docs/status.md](docs/status.md).

---

## Stan prac

Główna pętla działa od końca do końca, a ta gałąź dodaje `swarog-as`, FP16 i AMX w SWARogu, `[[fetch]]`, przepisy, podpowiedzi opcji, dziennik zdarzeń, `KOVAL_ROLE_MAP` i kody instalacji. KOVAL Guard, komputer jako drugi składnik, potwierdzanie groźnych działań, wczytywanie wtyczek w serwerze, formularze próśb o dostęp oraz wstawki asemblerowe są **w trakcie prac**. Wydania jeszcze nie ma, publicznego serwera też nie. Zobacz [docs/status.md](docs/status.md#status) i [docs/roadmap.md](docs/roadmap.md).

## Dokumentacja

Wszystkie dokumenty poniżej są po angielsku (poza polskim wpisem o Eee PC powyżej):

- Stan, schemat działania, katalogi, przykład `koval.toml`, tabela 20 projektów: [docs/status.md](docs/status.md)
- Instalacja i Firecracker: [docs/install.md](docs/install.md), [docs/deployment-firecracker.md](docs/deployment-firecracker.md)
- Sonda, profil sprzętu, `koval.toml` (przepisy, `[[fetch]]`): [docs/probe.md](docs/probe.md), [docs/hardware-profile.md](docs/hardware-profile.md), [docs/koval-toml.md](docs/koval-toml.md)
- CLI, HTTP API, panel: [docs/cli.md](docs/cli.md), [docs/api.md](docs/api.md), [docs/panel.md](docs/panel.md)
- SWARog, asembler, `swarog doctor`, GitHub Action: [plugins/swarog/README.md](plugins/swarog/README.md), [plugins/swarog/docs/assembly.md](plugins/swarog/docs/assembly.md), [docs/swarog-doctor.md](docs/swarog-doctor.md), [action/doctor/README.md](action/doctor/README.md)
- Logowanie, role, dziennik zdarzeń, podpisy i pochodzenie: [docs/auth-keycloak.md](docs/auth-keycloak.md), [docs/roles.md](docs/roles.md), [docs/log.md](docs/log.md), [docs/provenance.md](docs/provenance.md)
- W trakcie prac: [docs/guard.md](docs/guard.md), [docs/second-factor.md](docs/second-factor.md), [docs/frontends.md](docs/frontends.md)
- Roadmapa, środowisko programisty, tłumaczenia: [docs/roadmap.md](docs/roadmap.md), [docs/development.md](docs/development.md), [docs/translations.md](docs/translations.md)

## Współpraca i licencja

Zobacz [CONTRIBUTING.md](CONTRIBUTING.md) i [SECURITY.md](SECURITY.md). Kowal kuje narzędzie do ręki, która będzie go używać. Program też ma pasować do komputera, na którym działa, a nie do tego, na którym powstał.

Licencja MIT, zobacz [LICENSE](LICENSE).
