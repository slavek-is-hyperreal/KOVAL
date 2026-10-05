# koval.toml Reference Guide

**Target Audience:** Developer adding Koval support to their Rust project.

Welcome! This guide explains how to add Koval optimization rules to your Rust project. By placing a `koval.toml` file in your repository, you allow Koval's compilation coordinator to automatically match client hardware profiles against specific compilation criteria and apply customized compiler configurations.

---

## 1. File Placement

The `koval.toml` file must be placed in the **root directory** of your cargo repository, directly next to your project's `Cargo.toml` file.

```text
my_computation_engine/
├── Cargo.toml
├── build.rs
├── koval.toml          <-- Add this file here!
└── src/
    └── main.rs
```

---

## 2. Configuration Schema

A `koval.toml` file is composed of an array of tables named `[[rules]]`. Each rule acts as a conditional matching layer: if the target machine meets all the hardware requirements specified in a rule, the rule's associated compiler actions (`rustflags`, `env`, and `features`) are collected and applied.

### Hardware Match Criteria (Conditional Fields)
All specified criteria in a single rule must be met for the rule to apply (logical AND).

| Field Name | Type | Description |
|---|---|---|
| `cpu_flags` | Array of Strings | Required CPU instruction sets (e.g. `["avx2", "aes"]`). |
| `min_cores` | Integer | Minimum logical CPU cores required. |
| `min_memory_gb` | Float | Minimum target physical memory capacity in Gigabytes. |
| `min_memory_bandwidth` | Float | Minimum target RAM memory bandwidth in MB/s. |
| `require_io_uring` | Boolean | Whether target kernel must support `io_uring`. |
| `require_o_direct` | Boolean | Whether target file system must support aligned `O_DIRECT`. |
| `min_storage_read_mbs` | Float | Minimum physical storage read throughput in MB/s. |
| `min_gpu_vram_gb` | Float | Minimum dedicated VRAM capacity of at least one target GPU in Gigabytes. |
| `min_gpu_shared_memory_kb` | Integer | Minimum compute shared memory / LDS per workgroup in Kilobytes (e.g. `32`, `64`). |
| `gpu_subgroup_size` | Integer | Required SIMD wave/subgroup width (e.g. `32` for Wave32, `64` for Wave64 on AMD GCN). |
| `require_gpu_features` | Array of Strings | Required Vulkan hardware features (e.g. `["shader_int64", "buffer_int64_atomics", "shared_int64_atomics", "vulkan_memory_model", "timeline_semaphores", "buffer_device_address"]`). |
| `require_gpu_driver` | String | Case-insensitive substring match for Vulkan driver name (e.g. `"radv"`, `"amdvlk"`, `"nvidia"`). |
| `min_cpu_base_freq_mhz` | Integer | Minimum base CPU frequency in MHz. |
| `min_cpu_max_freq_mhz` | Integer | Minimum turbo/maximum CPU frequency in MHz. |
| `min_numa_nodes` | Integer | Minimum number of detected NUMA nodes. |
| `require_cache_line_size` | Integer | Target CPU cache line size in bytes (typically `64` or `128`). |

### Compilation Actions (Output Fields)
If all conditions in the rule match, these actions are collected.

| Field Name | Type | Description |
|---|---|---|
| `rustflags` | Array of Strings | Compiler flags passed as space-separated tokens in the `RUSTFLAGS` environment variable. |
| `env` | Table (Key-Value) | Custom system environment variables injected into the compiler execution shell. |
| `features` | Array of Strings | Cargo feature flags enabled during compilation (passed to `--features`). |

### Environment Variable Security & Blocklist
For operational safety, the build engine strips and ignores any attempts in `env` to override protected infrastructure variables:
- `KOVAL_DB`, `KOVAL_ADMIN_TOKEN`, `KOVAL_WEBHOOK_URL`, `KOVAL_WEBHOOK_SECRET`
- `KOVAL_RATE_LIMIT`, `KOVAL_QUEUE_CAPACITY`, `KOVAL_PORT`, `KOVAL_BCRYPT_COST`
- `PATH`, `LD_PRELOAD`, `LD_LIBRARY_PATH`

### Automated Hardware Context: `KOVAL_HARDWARE_JSON`
The compilation worker saves the target's complete `hardware.json` into the build workspace and automatically sets the environment variable:
```bash
KOVAL_HARDWARE_JSON=/path/to/build/hardware.json
```
Your `build.rs` script can parse this file directly using `serde_json` to configure target-specific parameters at compile time without relying solely on static flags.

---

## 3. Real `koval.toml` Example

Below is a complete, production-ready `koval.toml` demonstrating vector optimization flags, memory alignment configurations, and GPU features:

```toml
# koval.toml

# Rule 1: Enable AVX2 vector optimizations if supported by the CPU
[[rules]]
cpu_flags = ["avx2", "sse4.1"]
rustflags = ["-C", "target-feature=+avx2"]
env = { MY_APP_VECTORIZED = "true" }
features = ["avx2-acceleration"]

# Rule 2: Configure high performance caching rules if target RAM bandwidth is high
[[rules]]
min_cores = 8
min_memory_gb = 15.5
min_memory_bandwidth = 20000.0
env = { MY_APP_CACHE_SIZE = "4194304" } # 4MB cache size

# Rule 3: Enable Direct IO drivers if file system and io_uring support it
[[rules]]
require_io_uring = true
require_o_direct = true
min_storage_read_mbs = 400.0
features = ["direct-io-driver"]

# Rule 4: Enable GPU acceleration if matching graphics card VRAM exceeds 8 GB
[[rules]]
min_gpu_vram_gb = 8.0
rustflags = ["-C", "opt-level=3"]
features = ["gpu-accelerated"]
```

---

## 4. The `build.rs` and Cargo Integration

When Koval builds your project, it aggregates all matching features, passes them as `--features` to your compiler, and injects matched `env` keys as compile-time environment variables. 

### build.rs Integration Pattern
Your `build.rs` script can dynamically inspect these injected environment parameters and write configuration definitions for your Rust source files. You must implement safe fallbacks for standard developer environments.

```rust
// build.rs
use std::env;
use std::fs::File;
use std::io::Write;
use std::path::Path;

fn main() {
    // 1. Read environment parameters injected by koval.toml matched rules
    let vectorized = env::var("MY_APP_VECTORIZED")
        .unwrap_or_else(|_| "false".to_string());
    let cache_size = env::var("MY_APP_CACHE_SIZE")
        .unwrap_or_else(|_| "1048576".to_string()); // Default: 1MB

    // 2. Generate configuration header file
    let out_dir = env::var("OUT_DIR").unwrap();
    let dest_path = Path::new(&out_dir).join("koval_config.rs");
    let mut f = File::create(&dest_path).unwrap();

    writeln!(
        f,
        "pub const APP_VECTORIZED: bool = {};\n\
         pub const APP_CACHE_SIZE: usize = {};",
        vectorized, cache_size
    ).unwrap();

    // Re-run build script if koval.toml changes
    println!("cargo:rerun-if-changed=koval.toml");
}
```

### Cargo.toml Feature Declarations
All features listed in the `features` arrays inside your `koval.toml` rules must be explicitly declared in your project's `Cargo.toml`:

```toml
# Cargo.toml

[package]
name = "my_computation_engine"
version = "0.1.0"
edition = "2021"

[features]
default = []
avx2-acceleration = []
direct-io-driver = []
gpu-accelerated = []
```

---

## 5. Local Verification

To verify that your rules and configuration map correctly, run these two local compiler checks:

```bash
# 1. Standard build verification (simulating standard development compilation)
cargo check --all-targets

# 2. Optimized simulation (manually providing environment variables and matching features)
MY_APP_VECTORIZED=true \
MY_APP_CACHE_SIZE=4194304 \
cargo check --features "avx2-acceleration direct-io-driver"
```
