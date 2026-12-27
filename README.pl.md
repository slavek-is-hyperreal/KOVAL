[English](README.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/brand/logo/koval-dark.svg">
  <img alt="KOVAL: młot uderza w kowadło, lecą iskry" src="docs/brand/logo/koval-light.svg" width="260">
</picture>

**KOVAL mierzy komputer z Linuksem i buduje programy ze źródeł dokładnie pod jego procesor.** Gdy program wymaga instrukcji, których procesor nie ma, SWARog wstawia w ich miejsce inne, dające ten sam wynik, albo zatrzymuje budowanie i mówi, czego brakuje.

Wydania jeszcze nie ma, publicznego serwera też nie. Cały kod można przeczytać i zbudować ze źródeł na licencji MIT.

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

**SWARog** (`swarog/`) to deterministyczna wtyczka do LLVM, która zamienia instrukcje wektorowe x86 (AVX2, AVX, SSE4, SSE3, BMI, AES-NI, SHA i większość AVX-512) na kod zrozumiały dla starszego procesora. Działa w trakcie kompilacji, po jednej operacji naraz, bez przepisywania źródeł.

**Najkrótsza droga, żeby spróbować** (wymaga pakietów deweloperskich LLVM 18/19/23, CMake 3.16+, kompilatora C++17, Pythona 3 i `objdump`):

```bash
cd swarog
cmake -S . -B build-llvm18 -DLLVM_DIR=/usr/lib/llvm-18/lib/cmake/llvm
cmake --build build-llvm18

SWAROG_TARGET_CPU=ivybridge clang-18 -O2 -mavx2 \
  -fpass-plugin=build-llvm18/SWARogLower-llvm18.so -c kernel.c
```

Dla LLVM 19 lub 23 trzeba zbudować wtyczkę pod tę samą wersję LLVM i użyć jej `clang` oraz pliku `.so` (`SWARogLower-llvm19.so` / `SWARogLower-llvm23.so`). Dla Rusta droga prowadzi przez bitcode, `opt` i `llc` ([swarog/README.md](swarog/README.md#how-it-works)).

**Ograniczenia:**
- Tylko x86; bez wstawek asemblerowych i zewnętrznych plików `.s`/`.S` (znajduje je `scan-asm src`).
- Arytmetyka FP16, AVX512ER, AMX i większość AVX10.2 są odrzucane.
- Zamienniki są większe i wolniejsze od prawdziwych instrukcji; przybliżenia wymagają jawnej zgody (`SWAROG_ALLOW`).
- Przetestowane wyłącznie na LLVM 18, 19 i 23. Szczegóły (po angielsku): [swarog/README.md](swarog/README.md).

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

**KOVAL** oddziela pomiar sprzętu od kompilacji. `koval-probe` bada docelowy komputer (cechy procesora, pamięci podręczne, pamięć operacyjną, dysk, GPU). Serwer zamienia ten profil na flagi kompilatora, buduje projekt w odizolowanej mikro-maszynie Firecracker bez sieci i oddaje program dla tej właśnie maszyny. Obsługuje Rusta (`Cargo.toml`) oraz C/C++ (`CMakeLists.txt`, `configure`, `Makefile`).

**Najkrótsza droga, żeby spróbować** (Linux x86-64 z KVM, systemd, `rustup`, `git` 2.37+ oraz Dockerem z Compose, jeśli potrzebne są konta Keycloak):

```bash
deploy/setup.sh --check    # tylko sprawdza, niczego nie zmienia
deploy/setup.sh            # pokazuje plan, zanim cokolwiek zmieni
```

**Ograniczenia:**
- **Gotowe jądro i obrazy maszyn wirtualnych nie są publikowane.** Obrazy squashfs dla Rusta i C/C++ trzeba zbudować samemu ([docs/install.md](docs/install.md#guest-kernel-and-images)), a skrypt do budowy jądra nie trafił jeszcze do repozytorium. Bez nich serwer wstaje, ale nic nie zbuduje.
- Rust wymaga `Cargo.lock` i zależności wyłącznie z crates.io. C/C++ nie ma etapu pobierania (zależności muszą być w źródłach albo jako submoduły gita); bez Mesona.
- Domyślnie serwer używa starych tokenów API (`KOVAL_AUTH_MODE=legacy`); opcjonalne konta użytkowników obsługuje Keycloak (`deploy/keycloak/`).
- Panel OxiUI nie pozwala jeszcze uruchamiać budowań: wyświetla listę, logi na żywo, anulowanie, webhooki i tokeny ([docs/panel.md](docs/panel.md)).

<details>
<summary>Krótkie polecenia po uruchomieniu serwera (CLI i ręczna instalacja)</summary>

```bash
# Ręczna instalacja (pełny opis w docs/install.md i docs/deployment-firecracker.md)
cargo build --release
sudo deploy/firecracker/setup-host.sh /path/to/firecracker-release-dir
sudo KOVAL_FETCH_SYSROOT=/path/to/pinned/rust/toolchain \
     deploy/systemd/install-service.sh target/release/server

# Polecenia klienta
koval config set-server http://127.0.0.1:8090
koval config set-token <admin-token>
koval build https://github.com/you/my-project --output out
```

Dla innego komputera wystarczy uruchomić na nim `koval probe --save machine.json`, a potem `koval build <url> --profile machine.json --output out`. Do pracy bez sandboxa (tylko Rust, nigdy dla obcego kodu): `KOVAL_SANDBOX=host-unsafe-dev cargo run -p server` (port 8080; Docker Compose używa 8731 i nie konfiguruje Firecrackera). Pełny opis ręcznej drogi: [docs/status.md](docs/status.md#quick-start-the-manual-way).

</details>

---

## Co zmierzono

| Test | Wynik | Kontekst |
|---|---|---|
| Zestaw testów SWARoga na Celeronie M (900 MHz, bez SSE3) | **84 z 84** | 28 programów 32-bitowych zbudowanych na LLVM 18, 19 i 23; wynik identyczny co do bajtu jak na Haswellu w Intel SDE ([real-hardware.md](swarog/docs/real-hardware.md)) |
| BitNet na Eee PC (Celeron M, 1 GB RAM) | **działa**, ok. 7,5 s na token | 1794 podmienione miejsca bez zmian w źródłach; dwie próby po 64 tokeny identyczne co do bajtu jak na Core i5. Falcon-E 1B ok. 7,5 s/tok (tryb szybszy ok. 5,2 s/tok), BitNet 2B ok. 35 s/tok. Zbudowane ręcznie ([wpis](site/blog/posts/2026-12-23-llm-computer-at-home/pl.md)) |
| BitNet na Ivy Bridge (i5-3450, czyste pomiary 2026-12-19) | **???? → słowa**, 11,3 tok/s (tg32) | Z opcją `fma-unfused` (dokładne FMA: 2,0 tok/s; ręczny kod SSSE3: 13,0 tok/s; zwykła kompilacja zwracała 64 znaki `?`). Zbudowane ręcznie ([raport](archive/2026-12-18-results-bitnet-2026-12/results-bitnet-2026-12.md)) |
| llama.cpp `b13418` na Core i5-3450 (TriLM 1,5 B) | pp64 **21,9** zamiast **9,1**; tg32 **13,3** zamiast **6,5** tok/s | Zbudowane przez KOVAL‑a w mikro-maszynie; wynik identyczny co do bajtu. **Różnica wzięła się głównie z nowszego kompilatora** (GCC 14.2 zamiast 11.4), nie z doboru instrukcji pod procesor ([raport](archive/2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md)) |
| Sprawdzone funkcje x86 (zrzut strony, 2026-12-24) | **87–88%** | Rust (6317), C (6775) i C++ (6775) dla Pentium M, x86-64, Core 2, Ivy Bridge i Haswella ([support-matrix.md](swarog/docs/support-matrix.md)) |

---

## Co się buduje, a co jeszcze nie

Dwadzieścia popularnych projektów, zbudowanych 25 grudnia 2026 dla procesora Ivy Bridge bez zmian w źródłach, każdy z krótkim sprawdzeniem wyniku:

- **12 buduje się bez niczego:** llama.cpp, whisper.cpp, xxHash, lz4, brotli, SQLite, OpenBLAS (tylko biblioteka statyczna; na inny procesor potrzebuje opcji), hexyl, ripgrep, fd, bat (ostatnie trzy z ostrzeżeniem), libjpeg-turbo (jego programom trzeba wskazać, gdzie leży ich biblioteka).
- **3 wymagają opcji:** zstd, BLIS, ncnn.
- **5 jeszcze się nie buduje:** curl (w obrazie brakuje pakietu deweloperskiego OpenSSL), x265 (projekt leży w podfolderze), dav1d (Meson), FFTW (w jego repozytorium git brakuje generowanych plików), BitNet (krok instalacji szuka pliku, który nigdy nie powstał; zbudowany ręcznie działa).

Wcześniejsze próby z wersjami i opcjami, wszystkie ograniczenia, układ katalogów i tabela stanu: [docs/status.md](docs/status.md).

---

## Stan prac

Główna pętla w gałęzi `main` działa od końca do końca: sonda, budowanie w Firecrackerze, pamięć podręczna wyników, wiersz poleceń, podpisy, SWARog dla C/C++ i Rusta oraz `swarog doctor`. Wiele rzeczy działa częściowo albo jest dopiero w planach. Wydania jeszcze nie ma, publicznego serwera też nie. Zobacz pełną [tabelę stanu](docs/status.md#status) i [docs/roadmap.md](docs/roadmap.md).

## Dokumentacja

Wszystkie dokumenty poniżej są po angielsku (poza polskim wpisem o Eee PC powyżej):

- Stan, schemat działania, katalogi, przykład `koval.toml`, pełne próby: [docs/status.md](docs/status.md)
- Instalacja i Firecracker: [docs/install.md](docs/install.md), [docs/deployment-firecracker.md](docs/deployment-firecracker.md)
- Sonda, profil sprzętu, `koval.toml`: [docs/probe.md](docs/probe.md), [docs/hardware-profile.md](docs/hardware-profile.md), [docs/koval-toml.md](docs/koval-toml.md)
- CLI, HTTP API, panel: [docs/cli.md](docs/cli.md), [docs/api.md](docs/api.md), [docs/panel.md](docs/panel.md)
- SWARog, `swarog doctor`, GitHub Action: [swarog/README.md](swarog/README.md), [docs/swarog-doctor.md](docs/swarog-doctor.md), [action/doctor/README.md](action/doctor/README.md)
- Logowanie, podpisy i pochodzenie, spis kryptografii: [docs/auth-keycloak.md](docs/auth-keycloak.md), [docs/provenance.md](docs/provenance.md), [docs/crypto-inventory.md](docs/crypto-inventory.md)
- Roadmapa, środowisko programisty, tłumaczenia: [docs/roadmap.md](docs/roadmap.md), [docs/development.md](docs/development.md), [docs/translations.md](docs/translations.md)

## Współpraca i licencja

Zobacz [CONTRIBUTING.md](CONTRIBUTING.md) i [SECURITY.md](SECURITY.md). Kowal kuje narzędzie do ręki, która będzie go używać. Program też ma pasować do komputera, na którym działa, a nie do tego, na którym powstał.

Licencja MIT, zobacz [LICENSE](LICENSE).
