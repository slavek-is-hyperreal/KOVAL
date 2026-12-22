# Koval Hardware Profile: format specification

| | |
|---|---|
| Document | Koval Hardware Profile (KHP) |
| Format version | 0 (the format as implemented; the documents carry no version field yet, see 9.2) |
| Status | Normative description of the existing format |
| Date | 2026-12-03 |
| Authority | This repository (Koval) is the authoritative source of the format. Other projects that read or write hardware profiles (for example OxiScript) follow this document and do not define their own variant. |
| Implementation described | `schema/src/lib.rs` (`HardwareProfile` and the types it contains) (the profile types are in `schema/src/hardware.rs`) and the collectors in `probe/src/`; first written at commit `e6a669b`, revised 2026-12-18 for the extended GPU members and the `browser` member (Annex C) |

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
| `probe` | object (Probe) | no; absent means a probe older than 2026-12-22 | 6.7 |

Member names are case-sensitive. Producers write members in the order above; consumers MUST NOT depend on the order. Consumers MUST ignore members they do not know (the reference implementation does; this is what makes additive changes possible, see 9.1).

## 6. Fields

Where a member below describes one processor ("the measurement CPU"), it is the first CPU the probe may run on whose maximum frequency is within a tenth of the highest one: CPU 0 on an ordinary unrestricted machine, a fast core on a hybrid CPU. The probe pins its single-thread measurements there.

Each table gives the JSON type, whether the member is required, the unit, and in the last column the source on Linux and the unknown value of clause 7.

### 6.1 CPU (`cpu`)

| Member | Type | Required | Unit | Meaning, source, unknown value |
|---|---|---|---|---|
| `flags` | array of string | yes | none | The CPU feature flags exactly as the kernel spells them in `/proc/cpuinfo`: the `flags` line on x86 (for example `sse2`, `avx2`, `fma`, `f16c`) or the `Features` line on ARM (for example `neon` is shown as `asimd` on arm64, `sve`). Taken from the first line that starts with `flags` or `Features`, i.e. the first logical CPU listed. Order is the kernel's; values are lower case; not normalised across architectures. Unknown: `[]`. |
| `cache_topology` | string | yes | none | A human-readable summary of the caches of the measurement CPU, built from `/sys/devices/system/cpu/cpu<N>/cache/index0` to `index7`. Each cache present is written as `L<level><t>:<size>`, where `<t>` is `d` for a data cache, `i` for an instruction cache and empty for a unified cache, and `<size>` is the kernel's `size` file verbatim (for example `32K`, `8192K`). Entries are joined with `, ` (comma, space), in index order. Example: `L1d:32K, L1i:32K, L2:512K, L3:16384K`. Unknown (no sysfs data, even when `caches` could be read from CPUID): `"Unknown"`. Consumers SHOULD treat this member as informative text (see B.4). |
| `core_count` | integer ≥ 1 | yes | logical CPUs | The number of logical CPUs available to the probe process (Rust `std::thread::available_parallelism`), which respects CPU affinity and cgroup CPU quotas. It is not the number of physical cores. Unknown: `1`. |
| `cache_line_size` | integer or null | no | bytes | `coherency_line_size` of cache `index0` of the measurement CPU; where sysfs has none, the line size of the first cache in `caches`. Absent or null: unknown. |
| `kernel_version` | string or null | no | none | The first three words of `/proc/version`: `Linux version <release>`. The rest of the line names whoever built the kernel and their machine and is not sent (probes before 2026-12-22 sent the whole line). Absent or null: unknown. |
| `cpu_base_freq_mhz` | integer or null | no | MHz | `cpufreq/base_frequency` of the measurement CPU; else CPUID leaf 0x16; else the frequency named in the CPUID brand string (Intel). Never the minimum frequency. Absent or null: unknown (usual on ARM and AMD). |
| `cpu_max_freq_mhz` | integer or null | no | MHz | `cpufreq/cpuinfo_max_freq` of the measurement CPU divided by 1000, truncated (includes turbo). Absent or null: unknown (usual in a virtual machine). |
| `caches` | array of objects or absent | no | none | Structured caches of the measurement CPU (see 6.1.1). Read from sysfs; where sysfs has no cache information, on x86 from CPUID leaf 4 (Intel) or `0x8000001D` (AMD), and on older x86 CPUs from leaf 2 (L1 data) and `0x80000005`/`0x80000006`. Absent: unknown (an older probe, or no source; usual on ARM without sysfs data). Added as an additive change (9.1); `cache_topology` stays. |

#### 6.1.1 Cache objects (`caches[]`)
| Member | Type | Required | Unit | Meaning |
|---|---|---|---|---|
| `level` | integer | yes | none | 1, 2, 3, ... |
| `kind` | string | yes | none | `data`, `instruction` or `unified`. |
| `size_bytes` | integer | yes | bytes | Size of one cache instance (sysfs `size`, K = KiB, M = MiB; or CPUID ways x partitions x line x sets). Not divided by the number of sharing CPUs. |
| `line_size` | integer or null | no | bytes | `coherency_line_size` / CPUID line size. |
| `associativity` | integer or null | no | ways | `ways_of_associativity` / CPUID ways. Absent: unknown or fully associative. |
| `shared_cpus` | integer or null | no | logical CPUs | Number of logical CPUs that share this cache (`shared_cpu_list`; CPUID: the number of IDs that could share it, capped at the number of CPUs online). |

The server does not put `caches` in the build cache key (a consumer reads them only through `koval.toml` `[cache]`, see `docs/koval-toml.md`).

### 6.2 Memory (`memory`)

| Member | Type | Required | Unit | Meaning, source, unknown value |
|---|---|---|---|---|
| `total_bytes` | integer ≥ 0 | yes | bytes | `MemTotal` of `/proc/meminfo` multiplied by 1024 (the kernel's `kB` is KiB). Unknown: `0`. |
| `available_bytes` | integer ≥ 0 | yes | bytes | `MemAvailable` of `/proc/meminfo` (before Linux 3.14: `MemFree` + `Cached`) at the moment the probe ran, and never more than the memory limit of the probe's control group leaves (containers). Unknown: `0`. |
| `bandwidth_mbs` | float ≥ 0 | yes | MiB/s | Copy bandwidth of one thread: a buffer of four times the last cache level (32 to 256 MiB, each of the two buffers at most an eighth of `available_bytes`) copied into a second one; (bytes read + bytes written) / time, the fastest of eight rounds. Probes before 2026-12-22 used 32 MiB buffers, which a large L3 can hold, and the mean of 50 rounds. Unknown: `0.0`. |
| `latency_ns_l1` | float or null | no | nanoseconds | Time per load of a dependent random pointer chase, one load per cache line (pseudo-random fixed-seed order, one warm-up round, the fastest round of 200 000 loads: five rounds, and five more about a second later; `full`: 25 more. L2 and L3 are indexed by physical address, so they are walked in several buffers (L2 five, L3 three) and the fastest counts. Working set: half of the L1 data cache. Absent or null: not measured. |
| `latency_ns_l2` | float or null | no | nanoseconds | The same; working set: the geometric mean of the L1 and L2 sizes. Null when the size of either is unknown or L2 is less than four times as large as L1. |
| `latency_ns_l3` | float or null | no | nanoseconds | The same for L2 and L3. Null also when the CPU has no L3. |
| `latency_ns_ram` | float or null | no | nanoseconds | The same over four times the last cache level, at least 64 MiB and at most 512 MiB. Null when that is less than twice the last level or more than a quarter of `available_bytes`. |

The fastest round counts because other programs and a slow clock only add time; when other programs were running, the value is listed in `probe.uncertain`. The working sets follow the sizes in `cpu.caches`. Other programs that use a shared L3 during the measurement can still raise `latency_ns_l3`. Probes built before 2026-12-22 used fixed sizes (see B.5).

### 6.3 Storage (`storage`)

| Member | Type | Required | Unit | Meaning, source, unknown value |
|---|---|---|---|---|
| `io_uring` | boolean | yes | none | `true` when the probe could make an io_uring with `io_uring_setup` (so `false` in a sandbox that forbids it, also on a new kernel). |
| `o_direct` | boolean | yes | none | `true` when the test file below was written and read back with `O_DIRECT`. `false` also means not tested. |
| `read_speed_mbs` | float ≥ 0 | yes | MiB/s | Sequential read, in requests of 1 MiB, of the file just written (with `O_DIRECT` when `o_direct` is true). Unknown or not measured: `0.0`. |
| `write_speed_mbs` | float ≥ 0 | yes | MiB/s | Sequential write of the file in requests of 1 MiB followed by `fdatasync`. Unknown or not measured: `0.0`. |

The test file has 16 MiB (at most a hundredth of the free space, at least 4 MiB or nothing is measured), holds data that does not compress, has no name from the moment it is created, and is in the first of these directories that is on a disk and writable: `--disk-dir`, else `$XDG_CACHE_HOME`, `$HOME/.cache`, `$HOME`, `/var/tmp`, `/tmp`. A file system held in memory (tmpfs, ramfs) is never measured. Where the number may not be the disk's (ZFS, btrfs, overlay, network and shared file systems, a virtual machine, a refused `O_DIRECT`), the three values are listed in `probe.uncertain`. So a disk value describes the file system of the user's home directory, not necessarily the one a program will use.

### 6.4 GPU (`gpu`)

| Member | Type | Required | Meaning |
|---|---|---|---|
| `devices` | array of Device | yes | The GPUs found. Empty array: none found. |

A Device object. The reference deserializer (`schema::VulkanDeviceProfile`) requires only `name`. A producer following this document writes every member marked "yes"; a consumer MUST accept a device without them and read a missing member as unknown (`0`, empty, `false`, null), because probes released before 2026-12-18 write only `name`, `vram_bytes` and `pcie_info`.

| Member | Type | Required | Unit | Meaning, source |
|---|---|---|---|---|
| `name` | string | yes | none | `VkPhysicalDeviceProperties.deviceName` of a Vulkan physical device whose type is not `VK_PHYSICAL_DEVICE_TYPE_CPU` (software rasterisers such as lavapipe are skipped). Fallback when no Vulkan device is found (always in the static binaries the server hands out, which cannot load Vulkan): `DRM Graphics Device (cardN)` for every `cardN` entry in `/sys/class/drm`. |
| `vendor_id` | integer ≥ 0 | yes | none | PCI vendor id from `VkPhysicalDeviceProperties.vendorID` (for example 4098 = 0x1002 AMD). `0` for the DRM fallback (unknown). |
| `device_id` | integer ≥ 0 | yes | none | `VkPhysicalDeviceProperties.deviceID`; DRM fallback: the `device` file. `0`: unknown. |
| `device_type` | string | yes | none | One of `IntegratedGpu`, `DiscreteGpu`, `VirtualGpu`, `Other` (any other Vulkan type). Empty string for the DRM fallback (unknown). |
| `driver_name` | string or null | no | none | `VkPhysicalDeviceDriverProperties.driverName` (for example `radv`, `NVIDIA`). DRM fallback: the name of the kernel driver (for example `i915`), or null. |
| `driver_info` | string or null | no | none | `VkPhysicalDeviceDriverProperties.driverInfo`. Null for the DRM fallback. |
| `api_version` | string | yes | none | The Vulkan API version the device reports, `major.minor.patch` (for example `1.3.275`). Empty string for the DRM fallback. |
| `vram_bytes` | integer ≥ 0 | yes | bytes | The size of the largest memory heap with `VK_MEMORY_HEAP_DEVICE_LOCAL_BIT` (a maximum, not a sum). For integrated GPUs this heap is usually system memory shared with the CPU. `0` for the DRM fallback (unknown). |
| `visible_vram_bytes` | integer ≥ 0 | yes | bytes | The size of the largest heap that has a memory type both `DEVICE_LOCAL` and `HOST_VISIBLE`. Note this is the size of the whole heap, so on many drivers it equals `vram_bytes`; the small CPU-visible window of discrete GPUs shows up only on drivers that expose it as a separate heap. `0` if none, and for the DRM fallback. |
| `pcie_info` | string or null | no | none | `PCIe Link: x<width> @ <speed>` from `current_link_width` and `current_link_speed`, where `<speed>` is the kernel's text verbatim (for example `16.0 GT/s PCIe`). For Vulkan devices the PCI device in `/sys/bus/pci/devices/` is found by matching `vendor` and `device` against `vendor_id` and `device_id` (the first match; two identical cards give the same value). For the DRM fallback the files under `/sys/class/drm/card<N>/device/` are read. Null when the files are missing. It is the link as it is now, which power saving changes, so it is not part of the build cache key. |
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

For a profile taken in a browser. Nothing in this repository writes it since the browser probe left it (2026-12-22); `koval-probe` writes `"browser": null`. Rule matching does not use it today. The members, from `schema::BrowserProfile`:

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

### 6.7 Probe (`probe`)

What `koval-probe` says about its own run, and what it measures beyond the members above. All members but `version` and `level` may be absent. No build uses it yet. None of it enters the build cache key: measured values differ between runs, so every build would miss the cache. When a build does use one (a piece size, already a power of two or one and a half), it has to pass it as a flag or environment variable, and those are part of the key, as for `caches`.

| Member | Type | Meaning |
|---|---|---|
| `version` | integer | Version of the measuring methods (2). A saved result is used again only with the same one. |
| `level` | string | `quick`, `standard` or `full`. |
| `complete` | boolean | `false`: Ctrl+C or the time limit ended the run before all of the level was measured. |
| `cpu_model` | string or null | CPUID brand string, else the model in `/proc/cpuinfo`. |
| `virtualized` | boolean or null | The CPU says it runs under a hypervisor (x86); null: not known. |
| `spread` | array of `{field, pct}` | (`full`) How far the median round was from the fastest, percent: the four latencies (second, longer measurement), `memory.bandwidth_mbs`, `storage.read_speed_mbs` (three reads). The write speed is one write and has none. `bandwidth` has its own `spread_pct`. |
| `uncertain` | array of `{field, reason}` | Members that are present but may be wrong. |
| `bandwidth` | array of `{level, threads, bytes, read_mbs, write_mbs, spread_pct}` | (`standard`, `full`) Read and write bandwidth of `l1`, `l2`, `l3` and `ram`, for one thread and for all the threads the probe may use. `bytes` is the buffer of each thread: half of its share of the level (RAM: its share of four times the last level, 64 to 512 MiB, at most a quarter of free memory). MiB/s, all threads together, the fastest of 5 rounds (`full`: 15). `spread_pct`: how far the median read round was from the fastest one. A level that cannot be told apart by size from the one below is left out. |
| `piece_sizes` | array of `{job, threads, bytes, worst_ratio}` | (`standard`, `full`) The piece size that was fastest for the two kinds of job of [SPEC.md](../cacheparams/SPEC.md) section 10, `seq` and `random`: the smallest within 3 % of the fastest. `worst_ratio`: slowest size / fastest size. Synthetic jobs: a start value for tuning, not a promise. |
| `disk_reads` | array of `{request_bytes, read_mbs}` | (`full`) Reads with `O_DIRECT` in requests of 4 KiB, 64 KiB, 1 MiB and 8 MiB from a file of up to 256 MiB. |
| `disk_filesystem` | string or null | File system of the directory of the disk test. |
| `core_kinds` | array of `{cpus, l1d_bytes, l2_bytes, max_freq_mhz}` | Filled only when the logical CPUs are of more than one kind (hybrid CPUs). |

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

- **B.1 to B.3 (fixed 2026-12-22).** Probes built before used the x86 number of `O_DIRECT` on ARM, tested `/tmp` (often RAM), and reported the minimum frequency as the base frequency. Profiles of such probes may still arrive.
- **B.4 `cache_topology` is text.** Sizes are the kernel's strings (`32K`); the unit suffix is the kernel's (K = KiB). Only one CPU is described; differences between kinds of core are in `probe.core_kinds`. The unit tests in `schema/src/lib.rs` use a different spelling (`L1:32KB`); those strings are test data, not producer output.
- **B.5 Latency names.** `latency_ns_l1` and the others measured 32 KiB, 256 KiB, 8 MiB and 256 MiB working sets, whatever the actual cache sizes were, in probes built before 2026-12-22.
- **B.6 Privacy (fixed 2026-12-22).** Older probes send the whole first line of `/proc/version`, with the kernel builder's user and host name.
- **B.7 PCIe mapping.** For Vulkan devices `pcie_info` is looked up by PCI vendor and device id, so two identical cards report the same link, and a PCI device that is not the one Vulkan enumerated can match only if it has the same ids. 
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
| 2026-12-22 | (this revision) | Additive: optional `probe` object (6.7), no version change. Corrections of wrong values (same names, types and units): `io_uring`, `o_direct` and speeds, `kernel_version`, `cpu_base_freq_mhz`, `bandwidth_mbs` buffer, DRM fallback ids, caches of old x86 CPUs, memory limits of containers (6.1 to 6.4, B). |

## Annex D (informative): value, source, how it was checked

State of 2026-12-22. "i5": Core i5-3450, x86_64, Linux 7.0, compared with `lscpu` and `getconf`. "Celeron": Celeron M 900 MHz, 32 bit, 1 GB, no cache data in sysfs, static i686 binary. "ARM emulated": the static aarch64 and ARMv6 binaries under `qemu-user` on the i5: they show that the program runs and writes a profile, not that its numbers are right for ARM. "Container": 96 MiB memory limit, one CPU, `/tmp` in memory, no home directory on a disk. "EPYC": a virtual AMD server, inside a container. No value was checked on real ARM hardware, a physical AMD processor, a hybrid CPU or a machine with several NUMA nodes.

| Value | Source | Checked how |
|---|---|---|
| `cpu.flags` | `/proc/cpuinfo` | i5, Celeron: same as the kernel's |
| `cpu.core_count` | CPU set and quota of the process | i5: 4; Celeron: 1; container with one CPU: 1 |
| `cpu.caches`, `cache_line_size` | sysfs, else CPUID | i5 (sysfs): as `lscpu`. Celeron (CPUID leaf 2 and `0x80000006`): L1d 32 KiB, L2 512 KiB, 64 B as `getconf`. AMD: sysfs on EPYC as `lscpu`; CPUID decoding for AMD: unit tests only |
| `cpu.cpu_base_freq_mhz` | sysfs, CPUID 0x16, brand string | i5: 3100; Celeron: 900, as the model names |
| `cpu.cpu_max_freq_mhz` | cpufreq | i5: 3500; Celeron: absent (no cpufreq) |
| `cpu.kernel_version` | `/proc/version` | i5, Celeron |
| `memory.total_bytes`, `available_bytes` | `/proc/meminfo`, control group | i5, Celeron; container: capped at the limit |
| `memory.bandwidth_mbs` | own copy | three quick runs on the i5: 9268 to 10444; Celeron: 931 to 977, the older probe 927 |
| `memory.latency_ns_*` | pointer chase | Celeron: L1 3.35 ns (3 clock cycles), L2 11.31 to 11.39 ns in 12 runs (10 cycles), RAM 152 to 166 ns, no L3. i5, three quick runs: L1 1.43 to 1.46 (5 cycles at 3.5 GHz), L2 3.43 to 3.44 (12 cycles), L3 10.35 to 10.44, RAM 82 ns (older probe: L1 2.97, L3 58). L3 comes out higher while other programs use it. AMD EPYC virtual server: 1.35, 4.1, 16, 141 ns |
| `storage.io_uring` | `io_uring_setup` | i5 true (the sysfs test used before said false), Celeron true, container and emulation false |
| `storage.o_direct`, speeds | temporary file | Celeron (5400 rpm disk, ext4): 50 to 55 MiB/s read, 41 to 47 written. i5 (nearly full disk, other programs): quick reads 112 to 210 MiB/s, so treat one quick value as rough. Container with memory file systems only: not measured |
| `gpu.devices` | Vulkan, else sysfs | i5: Vulkan in a build from source, PCI ids and driver in the static binary; Celeron: 8086:2592, `i915` |
| `numa` | sysfs | i5 (one node), Celeron (no data) |
| `probe.bandwidth` | own loops | Celeron: L1 3.6, L2 2.6, RAM 1.5 GiB/s read, within 7 % between runs; i5 one thread: L1 87 to 90 GiB/s (two 16-byte loads per cycle allow about 100), L2 47, L3 30, RAM 13 |
| `probe.piece_sizes` | synthetic jobs | `seq` comes out as 4 KiB, the smallest size tried, on the i5 and the Celeron (marked uncertain): this job does not yet tell sizes apart well. `random` 4 to 16 KiB. No program uses them; whether they help is to be shown (roadmap CP3) |
| `probe.disk_reads` | temporary file, `O_DIRECT` | Celeron: 23 MiB/s in 4 KiB requests, 57 MiB/s from 64 KiB on |
