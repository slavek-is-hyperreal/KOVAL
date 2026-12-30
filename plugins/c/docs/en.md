# C and C++

Builds projects that have a `CMakeLists.txt`, a `configure` script or a
`Makefile` in their root. The first of these that is there decides. A project
with only a `meson.build` is refused: the image has no meson.

- **Compilers:** gcc 14, or clang 19 for profile-guided builds and for SWARog.
  The versions in this package are under "Tools in this build image".
- **Targets:** 64-bit x86 and 32-bit x86 (i686). 32-bit programs need no newer C
  library than that of Debian 12.
- **What comes back:** the installed programs, or only those that were asked for
  with the libraries they load; libraries, headers, pkg-config and CMake files.
- **Options:** `cmake_args`, `configure_args` and `make_args`, at most 64 each.
- **No network:** what a build would download is in the project, or `koval.toml`
  names it in `[[fetch]]`.

The plugin adds no processor flag of its own. KOVAL chooses the flags for the
target machine and reads the finished programs afterwards.
