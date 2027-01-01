# C i C++

Buduje projekty, które mają w katalogu głównym `CMakeLists.txt`, skrypt
`configure` albo `Makefile`, a także `meson.build` (sprawdzany zaraz po
`CMakeLists.txt`). Decyduje pierwszy z nich, który istnieje. Mesona nie ma w
obrazie: daje go klocek `meson` na serwerze, a bez niego projekt z `meson.build`
jest odrzucany.

- **Kompilatory:** gcc 14, a clang 19 przy budowaniu z profilem i z SWARogiem.
  Wersje z tej paczki są pod „Narzędzia w tym obrazie”.
- **Platformy docelowe:** x86 64-bitowe i 32-bitowe (i686). Programy 32-bitowe
  nie potrzebują biblioteki C nowszej niż w Debianie 12.
- **Co wraca:** zainstalowane programy albo tylko te, o które poproszono, z
  bibliotekami, które wczytują; biblioteki, nagłówki, pliki pkg-config i CMake.
- **Opcje:** `cmake_args`, `configure_args`, `make_args` i `meson_args`, po
  najwyżej 64.
- **Bez sieci:** to, co budowanie by pobrało, jest w projekcie albo wymienia je
  `koval.toml` w `[[fetch]]`.

Wtyczka nie dodaje od siebie żadnej flagi procesora. Flagi dla docelowej maszyny
dobiera KOVAL, on też czyta potem gotowe programy.
