# Rust

Buduje projekty, które mają w katalogu głównym `Cargo.toml`: jeden pakiet albo
cały workspace, wszystkie programy albo tylko te, o które poproszono.

- **Kompilator:** stabilny Rust. Jego wersja i wersje konsolidatorów są pod
  „Narzędzia w tym obrazie”.
- **Platformy docelowe:** Linux na x86 64-bitowym (glibc albo statycznie z musl),
  x86 32-bitowym (statycznie z musl), ARM 64- i 32-bitowym oraz WebAssembly.
- **Zależności:** w projekcie musi być `Cargo.lock`. KOVAL pobiera paczki z
  crates.io przed budowaniem; samo budowanie nie ma sieci.
- **Co wraca:** gotowe programy; przy WebAssembly także leżące obok pliki `.js` i
  `.wgsl`.
- **Budowanie z profilem** działa. Profile scala serwer własnym `llvm-profdata`,
  który musi być z tej wersji LLVM, co ten Rust.

Wtyczka nie dodaje od siebie żadnej flagi procesora. Flagi i funkcje (features)
cargo dla docelowej maszyny dobiera KOVAL, on też czyta potem gotowe programy.
