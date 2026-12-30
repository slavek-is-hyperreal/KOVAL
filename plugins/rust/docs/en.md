# Rust

Builds projects that have a `Cargo.toml` in their root: one package or a whole
workspace, all programs or only those that were asked for.

- **Compiler:** stable Rust. Its version, and those of the linkers, are under
  "Tools in this build image".
- **Targets:** Linux on 64-bit x86 (glibc or static with musl), 32-bit x86
  (static with musl), 64-bit ARM and 32-bit ARM, and WebAssembly.
- **Dependencies:** `Cargo.lock` must be in the project. KOVAL fetches the crates
  from crates.io before the build; the build itself has no network.
- **What comes back:** the finished programs; for WebAssembly also `.js` and
  `.wgsl` files beside them.
- **Profile-guided builds** work. The server merges the profiles with its own
  `llvm-profdata`, which must be of the LLVM version of this Rust.

The plugin adds no processor flag of its own. KOVAL chooses the flags and cargo
features for the target machine and reads the finished programs afterwards.
