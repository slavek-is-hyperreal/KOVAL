# Koval Hardware Profile: format specification

| | |
|---|---|
| Document | Koval Hardware Profile (KHP) |
| Format version | 0 (the format as implemented; the documents carry no version field yet, see 9.2) |
| Status | Normative description of the existing format |
| Date | 2026-12-03 |
| Authority | This repository (Koval) is the authoritative source of the format. Other projects that read or write hardware profiles (for example OxiScript) follow this document and do not define their own variant. |
| Implementation described | `schema/src/lib.rs` (`HardwareProfile` and the types it contains) and the collectors in `probe/src/`; first written at commit `e6a669b`, revised 2026-12-18 for the extended GPU members and the `browser` member (Annex C) |

## 1. Scope

This document specifies the JSON document that describes one machine's hardware, as produced by `koval-probe` and accepted by the Koval server in `POST /build` (field `hardware` of a job request). It specifies:

- the structure, field names and JSON types (clause 5);
- the meaning, unit and measurement method of every field (clause 6);
- how a missing or unknown value is represented (clause 7);
- the obligations of producers and consumers (clause 8);
- how the format changes and how changes are versioned (clause 9).

It does not specify the job request, job status, token or webhook documents, which are part of the HTTP API (`docs/api.md`).

## 2. Normative references

- RFC 8259, The JavaScript Object Notation (JSON) Data Interchange Format.
- RFC 2119 and RFC 8174, key words for requirement levels.
- IEC 80000-13, quantities and units in information science (binary prefixes KiB, MiB, GiB).
- Linux kernel documentation for the sources read by the probe: `/proc/cpuinfo`, `/proc/meminfo`, `/proc/version`, `/sys/devices/system/cpu/cpu*/cache/index*/`, `/sys/devices/system/cpu/cpu*/cpufreq/`, `/sys/devices/system/node/`, `/sys/class/drm/`, `/proc/sys/kernel/io_uring_disabled`.
- Vulkan 1.0 specification: `vkEnumeratePhysicalDevices`, `VkPhysicalDeviceProperties`, `VkPhysicalDeviceMemoryProperties`, `VK_MEMORY_HEAP_DEVICE_LOCAL_BIT`.

## 3. Terms and definitions

- **profile**: one JSON document conforming to this specification.
- **producer**: software that writes a profile (today only `koval-probe`).
- **consumer**: software that reads a profile (today the Koval server's rule matching in `server/src/forge.rs` and the build cache).
- **target machine**: the machine the profile describes.
- **KiB, MiB, GiB**: 1024, 1024², 1024³ bytes (IEC 80000-13). Where this document says "MB" in a field name, the unit is MiB unless stated otherwise (see 6.3 and 6.4).
- **unknown value**: the value a producer writes when it could not determine a field (clause 7).

## 4. Conventions

The key words MUST, MUST NOT, SHOULD, SHOULD NOT and MAY are to be interpreted as described in RFC 2119 and RFC 8174 when, and only when, they appear in capitals. Clauses marked *(informative)* do not contain requirements.

JSON types are written as in RFC 8259: object, array, string, number, boolean, null. "integer" means a JSON number without a fractional part or exponent, within the range stated. "float" means any JSON number; producers MUST NOT write NaN or infinity (JSON cannot represent them).

## 5. Structure

A profile is a JSON object with these members:

| Member | Type | Required | Clause |
|---|---|---|---|
| `cpu` | object (CPU) | yes | 6.1 |
| `memory` | object (Memory) | yes | 6.2 |
| `storage` | object (Storage) | yes | 6.3 |
| `gpu` | object (GPU) | yes | 6.4 |
| `numa` | object (NUMA) | no; absent means `{"node_count": 0, "nodes": []}` | 6.5 |
| `browser` | object (Browser) or null | no; absent or null means the profile does not come from a browser | 6.6 |

Member names are case-sensitive. Producers write members in the order above; consumers MUST NOT depend on the order. Consumers MUST ignore members they do not know (the reference implementation does; this is what makes additive changes possible, see 9.1).

## 6. Fields

Each table gives the JSON type, whether the member is required, the unit, and in the last column the source on Linux and the unknown value of clause 7.

### 6.1 CPU (`cpu`)

| Member | Type | Required | Unit | Meaning, source, unknown value |
|---|---|---|---|---|
| `flags` | array of string | yes | none | The CPU feature flags exactly as the kernel spells them in `/proc/cpuinfo`: the `flags` line on x86 (for example `sse2`, `avx2`, `fma`, `f16c`) or the `Features` line on ARM (for example `neon` is shown as `asimd` on arm64, `sve`). Taken from the first line that starts with `flags` or `Features`, i.e. the first logical CPU listed. Order is the kernel's; values are lower case; not normalised across architectures. Unknown: `[]`. |
| `cache_topology` | string | yes | none | A human-readable summary of the caches of logical CPU 0, built from `/sys/devices/system/cpu/cpu0/cache/index0` to `index3`. Each cache present is written as `L<level><t>:<size>`, where `<t>` is `d` for a data cache, `i` for an instruction cache and empty for a unified cache, and `<size>` is the kernel's `size` file verbatim (for example `32K`, `8192K`). Entries are joined with `, ` (comma, space), in index order. Example: `L1d:32K, L1i:32K, L2:512K, L3:16384K`. Unknown: `"Unknown"`. Consumers SHOULD treat this member as informative text (see B.4). |
| `core_count` | integer ≥ 1 | yes | logical CPUs | The number of logical CPUs available to the probe process (Rust `std::thread::available_parallelism`), which respects CPU affinity and cgroup CPU quotas. It is not the number of physical cores. Unknown: `1`. |
| `cache_line_size` | integer or null | no | bytes | `coherency_line_size` of cache `index0` of logical CPU 0. Absent or null: unknown. |
| `kernel_version` | string or null | no | none | The first line of `/proc/version`, trimmed, verbatim (for example `Linux version 6.1.0-18-686 (debian-kernel@lists.debian.org) (gcc ...) #1 SMP ...`). Absent or null: unknown. See B.6. |
| `cpu_base_freq_mhz` | integer or null | no | MHz | `cpufreq/base_frequency` of logical CPU 0 divided by 1000 (kHz to MHz, truncated). If that file is missing or unreadable, `cpufreq/cpuinfo_min_freq` divided by 1000, which is the *minimum* frequency (see B.3). Absent or null: unknown. |
| `cpu_max_freq_mhz` | integer or null | no | MHz | `cpufreq/cpuinfo_max_freq` of logical CPU 0 divided by 1000, truncated. Absent or null: unknown. |
| `caches` | array of objects or absent | no | none | Structured caches of logical CPU 0 (see 6.1.1). Read from `/sys/devices/system/cpu/cpu0/cache/index*/`; where sysfs has no cache information, on x86 from CPUID leaf 4 (Intel) or `0x8000001D` (AMD). Absent: unknown (an older probe, or no source). Added as an additive change (9.1); `cache_topology` stays. |

#### 6.1.1 Cache objects (`caches[]`)
| Member | Type | Required | Unit | Meaning |
|---|---|---|---|---|
| `level` | integer | yes | none | 1, 2, 3, ... |
| `kind` | string | yes | none | `data`, `instruction` or `unified`. |
| `size_bytes` | integer | yes | bytes | Size of one cache instance (sysfs `size`, K = KiB, M = MiB; or CPUID ways x partitions x line x sets). Not divided by the number of sharing CPUs. |
| `line_size` | integer or null | no | bytes | `coherency_line_size` / CPUID line size. |
| `associativity` | integer or null | no | ways | `ways_of_associativity` / CPUID ways. Absent: unknown or fully associative. |
| `shared_cpus` | integer or null | no | logical CPUs | Number of logical CPUs that share this cache (`shared_cpu_list`; CPUID: maximum addressable IDs sharing it, which can exceed the real number). |

The server does not put `caches` in the build cache key (a consumer reads them only through `koval.toml` `[cache]`, see `docs/koval-toml.md`).

### 6.2 Memory (`memory`)

| Member | Type | Required | Unit | Meaning, source, unknown value |
|---|---|---|---|---|
| `total_bytes` | integer ≥ 0 | yes | bytes | `MemTotal` of `/proc/meminfo` multiplied by 1024 (the kernel's `kB` is KiB). Unknown: `0`. |
| `available_bytes` | integer ≥ 0 | yes | bytes | `MemAvailable` of `/proc/meminfo` multiplied by 1024, at the moment the probe ran. Unknown: `0`. |
| `bandwidth_mbs` | float ≥ 0 | yes | MiB/s | Measured copy bandwidth: one thread copies a 32 MiB buffer of 64-bit words into a second 32 MiB buffer 50 times; the value is (bytes read + bytes written) / elapsed time, i.e. 64 MiB per copy, in MiB per second. Single-threaded, so it is lower than the machine's total bandwidth. Unknown: `0.0` (elapsed time 0). |
| `latency_ns_l1` | float or null | no | nanoseconds | Time per load of a dependent random pointer chase, one load per 64-byte line (pseudo-random fixed-seed order, one warm-up round, the fastest of five rounds of 200 000 loads). Working set: half of the L1 data cache. Absent or null: not measured. |
| `latency_ns_l2` | float or null | no | nanoseconds | The same; working set: the geometric mean of the L1 and L2 sizes. Null when the size of either is unknown or L2 is less than four times as large as L1. |
| `latency_ns_l3` | float or null | no | nanoseconds | The same for L2 and L3. Null also when the CPU has no L3. |
| `latency_ns_ram` | float or null | no | nanoseconds | The same over four times the last cache level, at least 64 MiB and at most 512 MiB. Null when that is less than twice the last level or more than a quarter of `available_bytes`. |

The working sets follow the sizes in `cpu.caches`. Other programs that use a shared L3 during the measurement can still raise `latency_ns_l3`. Probes built before 2026-12-22 used fixed sizes (see B.5).

### 6.3 Storage (`storage`)

| Member | Type | Required | Unit | Meaning, source, unknown value |
|---|---|---|---|---|
| `io_uring` | boolean | yes | none | `true` when `/sys/module/io_uring` exists and `/proc/sys/kernel/io_uring_disabled` is missing or contains `0`; otherwise `false`. |
| `o_direct` | boolean | yes | none | `true` when the probe could create `/tmp/koval_direct_test.tmp` with the open flag value `0x4000` (see B.1). |
| `read_speed_mbs` | float ≥ 0 | yes | MiB/s | Sequential read of a 5 MiB file in one call, right after writing it, in `/tmp`, with the `0x4000` flag when `o_direct` is true. Unknown or failed: `0.0`. |
| `write_speed_mbs` | float ≥ 0 | yes | MiB/s | Sequential write of the same 5 MiB in one call followed by `fsync`. Unknown or failed: `0.0`. |

These values describe the file system holding `/tmp` on the target machine, which may be RAM-backed (`tmpfs`); see B.2.

### 6.4 GPU (`gpu`)

| Member | Type | Required | Meaning |
|---|---|---|---|
| `devices` | array of Device | yes | The GPUs found. Empty array: none found. |

A Device object. The reference deserializer (`schema::VulkanDeviceProfile`) requires only `name`. A producer following this document writes every member marked "yes"; a consumer MUST accept a device without them and read a missing member as unknown (`0`, empty, `false`, null), because probes released before 2026-12-18 write only `name`, `vram_bytes` and `pcie_info`.

| Member | Type | Required | Unit | Meaning, source |
|---|---|---|---|---|
| `name` | string | yes | none | `VkPhysicalDeviceProperties.deviceName` of a Vulkan physical device whose type is not `VK_PHYSICAL_DEVICE_TYPE_CPU` (software rasterisers such as lavapipe are skipped). Fallback when no Vulkan device is found: `DRM Graphics Device (cardN)` for the first `cardN` entry in `/sys/class/drm` without a `-` in its name, and only that one. |
| `vendor_id` | integer ≥ 0 | yes | none | PCI vendor id from `VkPhysicalDeviceProperties.vendorID` (for example 4098 = 0x1002 AMD). `0` for the DRM fallback (unknown). |
| `device_id` | integer ≥ 0 | yes | none | `VkPhysicalDeviceProperties.deviceID`. `0` for the DRM fallback. |
| `device_type` | string | yes | none | One of `IntegratedGpu`, `DiscreteGpu`, `VirtualGpu`, `Other` (any other Vulkan type). Empty string for the DRM fallback (unknown). |
| `driver_name` | string or null | no | none | `VkPhysicalDeviceDriverProperties.driverName` (for example `radv`, `NVIDIA`). Null for the DRM fallback. |
| `driver_info` | string or null | no | none | `VkPhysicalDeviceDriverProperties.driverInfo`. Null for the DRM fallback. |
| `api_version` | string | yes | none | The Vulkan API version the device reports, `major.minor.patch` (for example `1.3.275`). Empty string for the DRM fallback. |
| `vram_bytes` | integer ≥ 0 | yes | bytes | The size of the largest memory heap with `VK_MEMORY_HEAP_DEVICE_LOCAL_BIT` (a maximum, not a sum). For integrated GPUs this heap is usually system memory shared with the CPU. `0` for the DRM fallback (unknown). |
| `visible_vram_bytes` | integer ≥ 0 | yes | bytes | The size of the largest heap that has a memory type both `DEVICE_LOCAL` and `HOST_VISIBLE`. Note this is the size of the whole heap, so on many drivers it equals `vram_bytes`; the small CPU-visible window of discrete GPUs shows up only on drivers that expose it as a separate heap. `0` if none, and for the DRM fallback. |
| `pcie_info` | string or null | no | none | `PCIe Link: x<width> @ <speed>` from `current_link_width` and `current_link_speed`, where `<speed>` is the kernel's text verbatim (for example `16.0 GT/s PCIe`). For Vulkan devices the PCI device in `/sys/bus/pci/devices/` is found by matching `vendor` and `device` against `vendor_id` and `device_id` (the first match; two identical cards give the same value). For the DRM fallback the files under `/sys/class/drm/card<N>/device/` are read. Null when the files are missing. |
| `max_compute_shared_memory_bytes` | integer ≥ 0 | yes | bytes | `limits.maxComputeSharedMemorySize`. `0` for the DRM fallback. |
| `max_workgroup_invocations` | integer ≥ 0 | yes | none | `limits.maxComputeWorkGroupInvocations`. |
| `max_workgroup_size` | array of 3 integers | yes | none | `limits.maxComputeWorkGroupSize` (x, y, z). `[0, 0, 0]` for the DRM fallback. |
| `subgroup_size` | integer ≥ 0 | yes | invocations | `VkPhysicalDeviceSubgroupProperties.subgroupSize` (wave or warp size). `0` for the DRM fallback. |
| `supported_subgroup_operations` | array of string | yes | none | The subgroup operation classes the device supports, drawn from `basic`, `vote`, `arithmetic`, `ballot`, `shuffle`, `shuffle_relative`, `clustered`, `quad`. |
| `has_shader_int64` | boolean | yes | none | Vulkan feature `shaderInt64`. |
| `has_buffer_int64_atomics` | boolean | yes | none | Vulkan 1.2 feature `shaderBufferInt64Atomics`. |
| `has_shared_int64_atomics` | boolean | yes | none | Vulkan 1.2 feature `shaderSharedInt64Atomics`. |
| `has_vulkan_memory_model` | boolean | yes | none | Vulkan 1.2 feature `vulkanMemoryModel`. |
| `has_timeline_semaphores` | boolean | yes | none | Vulkan 1.2 feature `timelineSemaphore`. |
| `has_buffer_device_address` | boolean | yes | none | Vulkan 1.2 feature `bufferDeviceAddress`. |
| `max_storage_buffer_range` | integer ≥ 0 | yes | bytes | `limits.maxStorageBufferRange`. |

The probe creates its Vulkan instance with API version 1.2 and reads the extended properties and features through `vkGetPhysicalDeviceProperties2` / `vkGetPhysicalDeviceFeatures2`. For a device that only supports Vulkan 1.0 or 1.1 the 1.2 feature members are `false` or implementation-defined; consumers MUST NOT treat `false` as proof that the hardware lacks the capability.

### 6.5 NUMA (`numa`)

| Member | Type | Required | Meaning |
|---|---|---|---|
| `node_count` | integer ≥ 0 | yes | The number of elements of `nodes`. `0` when `/sys/devices/system/node/online` is missing (unknown, or no NUMA support). |
| `nodes` | array of Node | yes | One entry per online node, in the order of the `online` list. |

A Node object:

| Member | Type | Required | Unit | Meaning, source |
|---|---|---|---|---|
| `id` | integer ≥ 0 | yes | none | The node number. |
| `cpu_list` | string | yes | none | The kernel's `cpulist` of the node verbatim (for example `0-3,8-11`). Empty string: unknown. |
| `memory_mb` | integer ≥ 0 | yes | MiB | `MemTotal` of the node's `meminfo` divided by 1024 (KiB to MiB, truncated). `0`: unknown. |
| `distances` | array of integer | yes | none | The node's `distance` file: the relative access cost to every node, in node order, `10` meaning local. Empty: unknown. |

### 6.6 Browser (`browser`)

Written by the browser probe (`server/static/koval-browser-probe.js`, used by the WebGPU playground), never by `koval-probe`, which writes `"browser": null`. Rule matching does not use it today. The members, from `schema::BrowserProfile`:

| Member | Type | Required | Meaning |
|---|---|---|---|
| `user_agent` | string | yes | The browser's user agent string. |
| `wasm_simd` | boolean | yes | WebAssembly SIMD is available. |
| `wasm_threads` | boolean | yes | WebAssembly threads are available. |
| `webgpu_supported` | boolean | yes | WebGPU is available. |
| `gpu_vendor` | string or null | no | Adapter vendor reported by WebGPU. |
| `gpu_architecture` | string or null | no | Adapter architecture reported by WebGPU. |
| `max_compute_workgroup_storage_size` | integer | no (default 0) | WebGPU limit, bytes. |
| `max_compute_invocations_per_workgroup` | integer | no (default 0) | WebGPU limit. |
| `max_storage_buffer_binding_size` | integer | no (default 0) | WebGPU limit, bytes. |
| `has_subgroups` | boolean | no (default false) | The `subgroups` feature is available. |
| `detected_wave_size` | integer or null | no | Wave size estimated by the browser probe (a heuristic, not a measurement of the hardware). |
| `measured_bandwidth_gbs` | float or null | no | A short compute-shader memory benchmark in GB/s (decimal gigabytes, as named; the probe's other bandwidth member uses MiB/s). Null when not run. |

## 7. Unknown values

Format version 0 has two ways to say "unknown":

1. members marked "no" in the Required column are absent or `null` (the reference implementation reads a missing member of an optional type as null, whether or not the Rust field has `#[serde(default)]`);
2. required members carry a sentinel: `0` / `0.0` for numbers, `[]` for arrays, `"Unknown"` for `cache_topology`, `1` for `core_count`, `false` for booleans.

A sentinel cannot be told apart from a measured value that happens to equal it (a machine can really have `o_direct` = false). Consumers MUST NOT read a sentinel as proof of absence: `vram_bytes` = 0 means "unknown or none", an empty `device_type` or `api_version` means "unknown", `read_speed_mbs` = 0 means "not measured". See 9.2 for the planned change.

## 8. Conformance

### 8.1 Producers

A conforming producer:

- MUST write a JSON object with all required members of clause 5 and 6, with the types given;
- MUST use the units and measurement methods of clause 6, or, if it measures differently, MUST NOT write the result into a member of this format (it MAY add a new member under 9.1);
- MUST write unknown values as clause 7 says;
- MUST NOT write NaN, infinity or negative values into members declared ≥ 0;
- SHOULD run with no other heavy load on the target machine, because `bandwidth_mbs`, the latencies and the storage speeds are measured.

### 8.2 Consumers

A conforming consumer:

- MUST accept a profile that omits the optional members of clause 5 and 6 and treat them as unknown;
- MUST ignore unknown members;
- MUST treat sentinels as clause 7 says;
- MUST NOT trust a profile as a security boundary: the profile is supplied by the client and can be forged. It selects build options; it MUST NOT select paths, commands or anything that runs code (Koval's own rule matching only turns it into features and flags of `koval.toml` rules).

## 9. Change control

### 9.1 Who changes the format, and how

- This document and `schema/src/lib.rs` change together, in the same commit, in this repository. A change to one without the other is a defect.
- **Additive change** (a new optional member, a new member of an object with a documented default): allowed in a minor update; old consumers ignore it (8.2), old producers omit it (consumers treat it as unknown).
- **Breaking change** (renaming or removing a member, changing a type, a unit or a measurement method, making an optional member required): only together with the version field of 9.2 and a new major version; the server MUST keep accepting the previous major version for at least one release.
- Every change adds a line to the change history (Annex C) with the date and the commit.

### 9.2 Planned: an explicit version (not yet implemented)

Format version 0 has no version member. The next breaking revision is planned to add a top-level `"khp_version": 1`, to replace the sentinels of clause 7 by `null` for every measured value, and to fix the deviations of Annex B. A profile without `khp_version` is version 0.

## Annex A (informative): example

A profile of a 2008 netbook (32-bit x86, single core, integrated graphics without Vulkan), shown with the values this document predicts; numbers are illustrative.

```json
{
  "cpu": {
    "flags": ["fpu", "vme", "de", "pse", "tsc", "msr", "pae", "mce", "cx8", "apic", "sep", "mtrr", "pge", "mca", "cmov", "clflush", "dts", "acpi", "mmx", "fxsr", "sse", "sse2", "ss", "tm", "pbe", "nx", "bts", "cpuid", "est", "tm2"],
    "cache_topology": "L1d:32K, L1i:32K, L2:512K",
    "core_count": 1,
    "cache_line_size": 64,
    "kernel_version": "Linux version 6.1.0-18-686 ...",
    "cpu_base_freq_mhz": 900,
    "cpu_max_freq_mhz": 900
  },
  "memory": {
    "total_bytes": 1037131776,
    "available_bytes": 786432000,
    "bandwidth_mbs": 1450.0,
    "latency_ns_l1": 3.4,
    "latency_ns_l2": 11.0,
    "latency_ns_l3": 120.5,
    "latency_ns_ram": 131.2
  },
  "storage": {
    "io_uring": true,
    "o_direct": true,
    "read_speed_mbs": 95.0,
    "write_speed_mbs": 40.0
  },
  "gpu": {
    "devices": [
      {
        "name": "DRM Graphics Device (card0)", "vendor_id": 0, "device_id": 0, "device_type": "",
        "driver_name": null, "driver_info": null, "api_version": "",
        "vram_bytes": 0, "visible_vram_bytes": 0, "pcie_info": null,
        "max_compute_shared_memory_bytes": 0, "max_workgroup_invocations": 0,
        "max_workgroup_size": [0, 0, 0], "subgroup_size": 0, "supported_subgroup_operations": [],
        "has_shader_int64": false, "has_buffer_int64_atomics": false, "has_shared_int64_atomics": false,
        "has_vulkan_memory_model": false, "has_timeline_semaphores": false,
        "has_buffer_device_address": false, "max_storage_buffer_range": 0
      }
    ]
  },
  "numa": { "node_count": 1, "nodes": [ { "id": 0, "cpu_list": "0", "memory_mb": 989, "distances": [10] } ] }
}
```

A machine-readable JSON Schema of format version 0 is in `schema/hardware-profile.v0.schema.json`.

## Annex B (informative): known deviations of the implementation

These are properties of the current implementation that this document describes as they are, so that consumers can interpret the values correctly. Each is a candidate for the next breaking revision (9.2).

- **B.1 `O_DIRECT` flag value.** The probe uses the literal `0x4000`. That is `O_DIRECT` on x86 and x86-64, but on 32-bit ARM and on arm64 Linux `O_DIRECT` is `0x10000` and `0x4000` is `O_DIRECTORY`. On ARM targets the test therefore most likely reports `o_direct` = false and the storage benchmark fails, giving `0.0` speeds. Not verified on ARM hardware at the time of writing. Fix: use `libc::O_DIRECT`.
- **B.2 Storage location.** The storage values describe `/tmp`, which is often `tmpfs` (RAM), not the disk the application will use. Five MiB read right after being written can come from the page cache when `O_DIRECT` is not used.
- **B.3 Base frequency fallback.** Without `base_frequency` (available with `intel_pstate`), `cpu_base_freq_mhz` holds the minimum frequency, not the base frequency.
- **B.4 `cache_topology` is text.** Sizes are the kernel's strings (`32K`); the unit suffix is the kernel's (K = KiB). Only CPU 0 and cache indices 0 to 3 are read, so a fourth level or per-cluster differences (big.LITTLE) are not represented. The unit tests in `schema/src/lib.rs` use a different spelling (`L1:32KB`); those strings are test data, not producer output.
- **B.5 Latency names.** `latency_ns_l1` and the others measured 32 KiB, 256 KiB, 8 MiB and 256 MiB working sets, whatever the actual cache sizes were, in probes built before 2026-12-22; on a CPU with a 512 KiB L2 and no L3, `latency_ns_l3` was main memory. The probe binaries that the server hands out are older than this correction until they are rebuilt.
- **B.6 Privacy.** `kernel_version` is the full first line of `/proc/version`, which includes the kernel builder's user and host name and the compiler version. It is sent to the server.
- **B.7 PCIe mapping.** For Vulkan devices `pcie_info` is looked up by PCI vendor and device id, so two identical cards report the same link, and a PCI device that is not the one Vulkan enumerated can match only if it has the same ids. For the DRM fallback the first `cardN` is used.
- **B.8 Integrated GPUs.** `vram_bytes` of an integrated GPU is usually a share of system memory.
- **B.9 Flags across architectures.** The same capability has different names on x86 and ARM, and some ARM kernels list features per CPU differently; rules that test `flags` must name the architecture's own spelling.
- **B.10 Extended GPU members are required.** The reference Rust types require every non-`Option` GPU device member (6.4), so a profile written to the older, shorter device layout (only `name`, `vram_bytes`, `pcie_info`) is rejected by the server. The JSON Schema (`schema/hardware-profile.v0.schema.json`) lists the same members as required (`driver_name`, `driver_info` and `pcie_info` optional) and describes `browser`; a real probe output validates against it.
- **B.11 `visible_vram_bytes`.** It is the size of a whole heap, not the size of the CPU-visible window; see 6.4.

## Annex C: change history

| Date | Commit | Change |
|---|---|---|
| 2026-12-03 | `730e2dd` | First specification of format version 0, describing the implementation at `e6a669b`. |
| 2026-12-18 | (this revision) | Extended GPU device members (6.4), `browser` member (6.6), `vram_bytes` is the largest device-local heap, PCIe lookup by vendor and device id. |
| 2026-12-21 | (this revision) | Additive: optional structured `cpu.caches` (6.1.1), no version change. |
| 2026-12-22 | (this revision) | Consumers accept GPU devices of older probes: only `name` is required (6.4), no version change. |
