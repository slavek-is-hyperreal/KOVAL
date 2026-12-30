# Koval Probe Deployment Guide

The format of the output is specified in [hardware-profile.md](hardware-profile.md); this guide only covers running the probe.

**Target Audience:** User setting up probe on a target device.

Welcome! This guide will help you set up and run the Koval hardware probe on your target device. You do not need to know how to write Rust code to follow these instructions — we will guide you step-by-step through terminal commands.

---

## 1. What is the Koval Probe?

The Koval probe is a small, lightweight system diagnostics utility. It must run directly on the **target client hardware** where your final software will be deployed, rather than on the central build server. 

By running on the target machine, it safely collects precise hardware measurements — such as active CPU features, RAM capacity and measured bandwidth and latency, file system throughput (using `O_DIRECT` where it works), NUMA layout and local graphics card capabilities (Vulkan limits and features). It packages these metrics into a clean JSON structure that the build server uses to compile a custom, highly optimized binary tailored specifically for this machine.

---

## 2. Prerequisites

The probe binary has very minimal dependencies:
- **Operating System**: Linux. io_uring support is reported only when the kernel has it (5.1 or newer); on older kernels the probe still runs and reports `io_uring: false`.
- **Architecture**: x86_64, aarch64, 32-bit `i686` and ARMv6 or newer.
- **Graphics (Optional)**: If you want the probe to detect device-local GPU configurations and VRAM sizes, ensure the Vulkan driver client library is installed (`libvulkan1` on Debian/Ubuntu systems).

---

## 3. How to Get the Probe Binary

The probe is built from source (options A and B) or downloaded from the Koval server as a prebuilt static binary (option C).

### Option A: Local Compilation on Target (Recommended)
If your target machine has the Rust toolchain installed, clone the repository and build the probe locally in release mode:

```bash
# Compile the probe in release mode
cargo build -p probe --release

# The compiled binary is generated at:
# target/release/probe
```

The program calls itself `koval-probe` in its help text.

### Option B: Deploy Precompiled Executable
If you are deploying to clean target nodes without compilers:
1. Build the binary on an identical architectural staging node using:
   ```bash
   cargo build -p probe --release
   ```
2. Distribute the generated `target/release/probe` executable to target servers using secure copy (`scp`):
   ```bash
   scp target/release/probe user@192.168.1.50:/tmp/probe
   ```

### Option C: Download from the Koval Server
The server serves static probe builds for `x86_64`, `aarch64`, `i686` and `armv6` (`GET /probe/static/{arch}`; see [api.md](api.md)):

```bash
curl -sSfL http://localhost:8080/probe/static/x86_64 -o koval-probe
chmod +x koval-probe
```

These are static musl builds, committed to the repository. `scripts/build-probes.sh` builds all four again (rustup only: no C cross compiler, no root), and `scripts/check-probes.py`, which CI runs, fails when the probe source has changed since. A static build cannot load Vulkan: it names graphics cards by their PCI ids and driver only. Build from source (option A) for the Vulkan limits.

The server's `GET /install/{project}` endpoint returns a shell script that does this, runs the probe and requests a build in one step (`POST /forge/install`).

---

## 4. Running the Probe

```bash
/tmp/probe                      # quick: a few seconds
/tmp/probe --level standard     # about 30 seconds: bandwidth of every level, best piece sizes
/tmp/probe --level full         # at most 5 minutes: more rounds and sizes, disk reads of several sizes
```

Only the JSON profile goes to standard output; progress goes to standard error. `--help` and `--version` work; an unknown argument is an error (exit 2).

- **Ctrl+C** ends the longer measurements; the profile is still written, with the quick values complete and `probe.complete` false. A second Ctrl+C writes what there is at once. No level runs longer than five minutes.
- `--cache FILE` keeps the result (mode 0600, no names of people or machines) and uses it again while the processor, the number of CPUs, the RAM and the probe version stay the same and no higher level is asked for. What the probe marked in `probe.uncertain` stays marked (not every measurement is checked for other load); delete the file to measure again.
- `--disk-dir DIR` chooses the disk to test (default: the file system of your cache directory).
- `koval probe` measures with the same code from the CLI and prints a readable summary or `--json` ([cli.md](cli.md)). There Ctrl+C ends the command without a profile.

**The installer** (`/install/{project}`) chooses the level in this order: `KOVAL_PROBE_LEVEL` in your environment; `?probe=` set by the author; a question on the terminal, only if the server has `KOVAL_ASK_PROBE_LEVEL=1`; else `quick`. It keeps the result in `${XDG_CACHE_HOME:-~/.cache}/koval/probe.json`. Before it sends the profile it says what is in it; with `KOVAL_PROBE_SHOW=1` it prints the file and sends it only after a yes on the terminal. Today no build uses the values of `standard` and `full`.

Measured times, in seconds:

| Level | Core i5-3450 | Celeron M 900 MHz (hard disk) |
|---|---|---|
| `quick` | 1 | 3 |
| `standard` | 8 | 16 |
| `full` | 19 | 65 |

A saved result is used again in under 0.1 s.

### Output Example
The probe will inspect your hardware subsystems and print a single formatted JSON block to your stdout. The probe takes several seconds because it runs short benchmarks, so run it on an otherwise idle machine. The example below is illustrative; the `browser` member is always `null` for this probe (see `hardware-profile.md` 6.6), and the `probe` member (6.7) is left out.

```json
{
  "cpu": {
    "flags": [
      "avx",
      "avx2",
      "sse",
      "sse2",
      "sse4_1"
    ],
    "cache_topology": "L1d:32K, L1i:32K, L2:512K, L3:16M",
    "core_count": 8,
    "cache_line_size": 64,
    "kernel_version": "Linux version 6.8.0-31-generic",
    "cpu_base_freq_mhz": 3600,
    "cpu_max_freq_mhz": 4200
  },
  "memory": {
    "total_bytes": 17179869184,
    "available_bytes": 12884901888,
    "bandwidth_mbs": 21500.0,
    "latency_ns_l1": 1.15,
    "latency_ns_l2": 3.42,
    "latency_ns_l3": 11.20,
    "latency_ns_ram": 68.50
  },
  "storage": {
    "io_uring": true,
    "o_direct": true,
    "read_speed_mbs": 520.4,
    "write_speed_mbs": 460.1
  },
  "gpu": {
    "devices": [
      {
        "name": "AMD Radeon R7 200 Series (RADV BONAIRE)",
        "vendor_id": 4098,
        "device_id": 26094,
        "device_type": "DiscreteGpu",
        "driver_name": "radv",
        "driver_info": "Mesa 24.0.5",
        "api_version": "1.3.275",
        "vram_bytes": 1073741824,
        "visible_vram_bytes": 268435456,
        "pcie_info": "PCIe Link: x16 @ 8.0 GT/s PCIe",
        "max_compute_shared_memory_bytes": 32768,
        "max_workgroup_invocations": 1024,
        "max_workgroup_size": [1024, 1024, 1024],
        "subgroup_size": 64,
        "supported_subgroup_operations": ["basic", "vote", "ballot", "shuffle"],
        "has_shader_int64": true,
        "has_buffer_int64_atomics": false,
        "has_shared_int64_atomics": false,
        "has_vulkan_memory_model": true,
        "has_timeline_semaphores": true,
        "has_buffer_device_address": true,
        "max_storage_buffer_range": 134217728
      }
    ]
  },
  "numa": {
    "node_count": 1,
    "nodes": [
      {
        "id": 0,
        "cpu_list": "0-7",
        "memory_mb": 16384,
        "distances": [10]
      }
    ]
  },
  "browser": null
}
```

---

## 5. Submitting Your Profile to the Build Server

To trigger a custom build utilizing your collected hardware characteristics, redirect the probe's stdout directly into a `curl` build payload sent to the orchestrator:

```bash
# Capture profile and POST to the coordinator to compile the project
curl -X POST http://localhost:8080/build \
  -H "Authorization: Bearer $KOVAL_TOKEN" \
  -H "Content-Type: application/json" \
  -d "{
    \"hardware\": $(./target/release/probe),
    \"project\": \"https://github.com/example/project.git\",
    \"git_ref\": \"main\"
  }"
```

---

## 6. Vulkan Fail-Safe & Fallbacks

If your target device does not have a graphics card or the Vulkan ICD drivers (`libvulkan.so.1`) installed, **the probe will not crash or panic**.

- **Dynamic Loading Check**: The probe uses the standard dynamic library loading pattern (`ash::Entry::load()`). If the Vulkan runtime is missing, it catches the failure gracefully. The static builds do not try.
- **DRM Sysfs Fallback**: Without Vulkan the probe lists every graphics card the kernel registers under `/sys/class/drm/`.
- **Output Changes**: Each is a device named `DRM Graphics Device (cardN)` with `vendor_id`, `device_id`, `driver_name` and `pcie_info` from sysfs; every Vulkan-only member is zero, empty or false. If there is no card, `devices` is empty. Software rasterisers such as lavapipe are skipped. Consumers must treat these zeros as "unknown" (see `hardware-profile.md` clause 7):

```json
  "gpu": {
    "devices": [
      {
        "name": "DRM Graphics Device (card0)",
        "vendor_id": 32902,
        "device_id": 9618,
        "device_type": "",
        "driver_name": "i915",
        "driver_info": null,
        "api_version": "",
        "vram_bytes": 0,
        "visible_vram_bytes": 0,
        "pcie_info": null,
        "max_compute_shared_memory_bytes": 0,
        "max_workgroup_invocations": 0,
        "max_workgroup_size": [0, 0, 0],
        "subgroup_size": 0,
        "supported_subgroup_operations": [],
        "has_shader_int64": false,
        "has_buffer_int64_atomics": false,
        "has_shared_int64_atomics": false,
        "has_vulkan_memory_model": false,
        "has_timeline_semaphores": false,
        "has_buffer_device_address": false,
        "max_storage_buffer_range": 0
      }
    ]
  }
```
