# Archive

Old scripts, plans and dated reports. **Nothing here describes the present.** The text is as it
was (only links were adjusted to the new place). Each folder is named with the date the file was
created; `notatka-<file name>.txt` beside it says what it was and why it is here.

| date | file | what it was | replacement |
|---|---|---|---|
| 2026-05-17 | [merge_files.py](2026-05-17-merge_files/merge_files.py) | A Python script that gathered the code and documents of each branch into text files. | None. Use git to read the code. |
| 2026-05-26 | [test_install.sh](2026-05-26-test_install/test_install.sh) | A copy of the installer that the server generates, with values for localhost:8090. | server/src/assets/install.sh (the template that the server serves at GET /install/{project}). |
| 2026-12-03 | [dev_plans.md](2026-12-03-dev_plans/dev_plans.md) | A plan of 2026-12-03: builds for several languages, with urgent security fixes first. | docs/roadmap.md (the Go note and the GPU profile fields were moved there). |
| 2026-12-17 | [security-review-2026-12.md](2026-12-17-security-review-2026-12/security-review-2026-12.md) | The security review of server, CLI and probe of 2026-12-17: fixed findings and their tests. | SECURITY.md (reporting), docs/api.md (advice on old tokens), docs/deployment-firecracker.md. There is no newer review in the repository. |
| 2026-12-17 | [results-llama-cpp-2026-12.md](2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md) | A measurement of 2026-12-17: llama.cpp built by KOVAL against the official release on Ivy Bridge. | There is no newer measurement. README.md has the summary. |
| 2026-12-17 | [inventory-ggml-x86.md](2026-12-17-inventory-ggml-x86/inventory-ggml-x86.md) | An inventory of the x86 instructions left in ggml's AVX2 code, SWARog stage 1. | swarog/tools/ggml-inventory.sh makes a new one; the rules are in swarog/rules/. |
| 2026-12-18 | [results-bitnet-2026-12.md](2026-12-18-results-bitnet-2026-12/results-bitnet-2026-12.md) | SWARog's acceptance test: bitnet.cpp on Ivy Bridge (instructions, output, speed), 2026-12-18 and 19. | There is no newer measurement. Submodules and CPUID: docs/koval-toml.md. |
| 2026-12-18 | [doccheck-report.md](2026-12-18-doccheck-report/doccheck-report.md) | A comparison of SWARog's table with Intel's documentation, as of 2026-12-18. | swarog/tools/doccheck/doccheck.py --check (computes the state of today). |
| 2026-12-18 | [fixes-2026-12.md](2026-12-18-fixes-2026-12/fixes-2026-12.md) | The correctness fixes of SWARog after stage 4, with tests and the FMA measurement. | swarog/docs/guarantees.md and swarog/README.md (Known limitations). |
| 2026-12-18 | [stage2-sse4.md](2026-12-18-stage2-sse4/stage2-sse4.md) | The report of SWARog stage 2: SSE4.2 and SSE4.1. | swarog/docs/guarantees.md, swarog/rules/, swarog/README.md. |
| 2026-12-18 | [stage3-bmi.md](2026-12-18-stage3-bmi/stage3-bmi.md) | The report of SWARog stage 3: BMI1, BMI2, TBM, LZCNT and relatives. | swarog/docs/guarantees.md, swarog/rules/bmi.automagicon, swarog/README.md. |
| 2026-12-18 | [stage4-crypto.md](2026-12-18-stage4-crypto/stage4-crypto.md) | The report of SWARog stage 4: AES, PCLMULQDQ, SHA. | swarog/docs/guarantees.md, swarog/docs/fast-lowerings.md, swarog/docs/stage5b-intext.md. |

# Archiwum

Stare skrypty, plany i raporty z datą. **Nic tutaj nie opisuje stanu obecnego.** Treść jest taka,
jaka była (poprawiono tylko odnośniki po przeniesieniu). Nazwa folderu zaczyna się od daty
utworzenia pliku; obok leży `notatka-<nazwa pliku>.txt`: co to było i dlaczego tu jest.

| data | plik | co to było | co zastępuje |
|---|---|---|---|
| 2026-05-17 | [merge_files.py](2026-05-17-merge_files/merge_files.py) | Skrypt w Pythonie: zbierał kod i dokumenty repozytorium, dla każdej gałęzi, do plików tekstowych. | Brak. Do przeglądania kodu służy git. |
| 2026-05-26 | [test_install.sh](2026-05-26-test_install/test_install.sh) | Kopia instalatora, który generuje serwer, z wartościami dla localhost:8090. | server/src/assets/install.sh (szablon, który serwer podaje pod GET /install/{project}). |
| 2026-12-03 | [dev_plans.md](2026-12-03-dev_plans/dev_plans.md) | Plan z 2026-12-03: budowanie dla wielu języków, z pilnymi poprawkami bezpieczeństwa na początku. | docs/roadmap.md (notatka o Go i pola GPU profilu zostały tam przeniesione). |
| 2026-12-17 | [security-review-2026-12.md](2026-12-17-security-review-2026-12/security-review-2026-12.md) | Przegląd bezpieczeństwa serwera, CLI i probe z 2026-12-17: naprawione błędy i ich testy. | SECURITY.md (zgłaszanie), docs/api.md (rada o starych tokenach), docs/deployment-firecracker.md. Nowszego przeglądu w repozytorium nie ma. |
| 2026-12-17 | [results-llama-cpp-2026-12.md](2026-12-17-results-llama-cpp-2026-12/results-llama-cpp-2026-12.md) | Pomiar z 2026-12-17: llama.cpp zbudowane przez KOVAL i oficjalne wydanie na Ivy Bridge. | Brak nowszego pomiaru. Streszczenie jest w README.md. |
| 2026-12-17 | [inventory-ggml-x86.md](2026-12-17-inventory-ggml-x86/inventory-ggml-x86.md) | Spis instrukcji x86 w kodzie AVX2 biblioteki ggml, pierwszy etap SWARoga. | Nowy spis robi swarog/tools/ggml-inventory.sh; stan reguł: swarog/rules/. |
| 2026-12-18 | [results-bitnet-2026-12.md](2026-12-18-results-bitnet-2026-12/results-bitnet-2026-12.md) | Test odbiorczy SWARoga: bitnet.cpp na Ivy Bridge (instrukcje, wyniki, szybkość), 2026-12-18 i 19. | Brak nowszego pomiaru. O submodułach i CPUID: docs/koval-toml.md. |
| 2026-12-18 | [doccheck-report.md](2026-12-18-doccheck-report/doccheck-report.md) | Porównanie tabeli SWARoga z dokumentacją Intela, stan z 2026-12-18. | swarog/tools/doccheck/doccheck.py --check (liczy stan na dziś). |
| 2026-12-18 | [fixes-2026-12.md](2026-12-18-fixes-2026-12/fixes-2026-12.md) | Lista poprawek poprawności SWARoga po etapie 4, z testami i pomiarem FMA. | swarog/docs/guarantees.md i swarog/README.md (Known limitations). |
| 2026-12-18 | [stage2-sse4.md](2026-12-18-stage2-sse4/stage2-sse4.md) | Raport z etapu 2 SWARoga: SSE4.2 i SSE4.1. | swarog/docs/guarantees.md, swarog/rules/, swarog/README.md. |
| 2026-12-18 | [stage3-bmi.md](2026-12-18-stage3-bmi/stage3-bmi.md) | Raport z etapu 3 SWARoga: BMI1, BMI2, TBM, LZCNT i pokrewne. | swarog/docs/guarantees.md, swarog/rules/bmi.automagicon, swarog/README.md. |
| 2026-12-18 | [stage4-crypto.md](2026-12-18-stage4-crypto/stage4-crypto.md) | Raport z etapu 4 SWARoga: AES, PCLMULQDQ, SHA. | swarog/docs/guarantees.md, swarog/docs/fast-lowerings.md, swarog/docs/stage5b-intext.md. |
