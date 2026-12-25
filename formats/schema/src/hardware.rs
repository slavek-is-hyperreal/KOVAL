use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct CpuProfile {
    pub flags: Vec<String>,
    pub cache_topology: String,
    pub core_count: usize,
    #[serde(default)]
    pub cache_line_size: Option<u64>,
    #[serde(default)]
    pub kernel_version: Option<String>,
    #[serde(default)]
    pub cpu_base_freq_mhz: Option<u64>,
    #[serde(default)]
    pub cpu_max_freq_mhz: Option<u64>,
    /// Structured caches of the CPU the probe measured on (docs/hardware-profile.md 6.1.1).
    /// `None`: unknown (old probe or no source).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub caches: Option<Vec<CacheInfo>>,
}

/// One cache of one logical CPU.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct CacheInfo {
    /// 1, 2, 3 ...
    pub level: u8,
    /// `data`, `instruction` or `unified`.
    pub kind: String,
    pub size_bytes: u64,
    #[serde(default)]
    pub line_size: Option<u64>,
    #[serde(default)]
    pub associativity: Option<u32>,
    /// Logical CPUs that share this cache.
    #[serde(default)]
    pub shared_cpus: Option<u32>,
}

impl CpuProfile {
    /// Size of the first cache of `level` that holds data (`data` or `unified`).
    pub fn data_cache(&self, level: u8) -> Option<&CacheInfo> {
        self.caches.as_ref()?.iter().find(|c| c.level == level && c.kind != "instruction" && c.size_bytes > 0)
    }
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct MemoryProfile {
    pub total_bytes: u64,
    pub available_bytes: u64,
    pub bandwidth_mbs: f64,
    #[serde(default)]
    pub latency_ns_l1: Option<f64>,
    #[serde(default)]
    pub latency_ns_l2: Option<f64>,
    #[serde(default)]
    pub latency_ns_l3: Option<f64>,
    #[serde(default)]
    pub latency_ns_ram: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct StorageProfile {
    pub io_uring: bool,
    pub o_direct: bool,
    pub read_speed_mbs: f64,
    pub write_speed_mbs: f64,
}

/// Only `name` is required: probes older than 2026-12-18 write just `name`,
/// `vram_bytes` and `pcie_info`, and copies of them stay in use. A missing
/// value reads as the "unknown" of the DRM fallback (0, empty, false).
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct VulkanDeviceProfile {
    pub name: String,
    #[serde(default)]
    pub vendor_id: u32,
    #[serde(default)]
    pub device_id: u32,
    #[serde(default)]
    pub device_type: String,
    #[serde(default)]
    pub driver_name: Option<String>,
    #[serde(default)]
    pub driver_info: Option<String>,
    #[serde(default)]
    pub api_version: String,
    #[serde(default)]
    pub vram_bytes: u64,
    #[serde(default)]
    pub visible_vram_bytes: u64,
    #[serde(default)]
    pub pcie_info: Option<String>,
    #[serde(default)]
    pub max_compute_shared_memory_bytes: u32,
    #[serde(default)]
    pub max_workgroup_invocations: u32,
    #[serde(default)]
    pub max_workgroup_size: [u32; 3],
    #[serde(default)]
    pub subgroup_size: u32,
    #[serde(default)]
    pub supported_subgroup_operations: Vec<String>,
    #[serde(default)]
    pub has_shader_int64: bool,
    #[serde(default)]
    pub has_buffer_int64_atomics: bool,
    #[serde(default)]
    pub has_shared_int64_atomics: bool,
    #[serde(default)]
    pub has_vulkan_memory_model: bool,
    #[serde(default)]
    pub has_timeline_semaphores: bool,
    #[serde(default)]
    pub has_buffer_device_address: bool,
    #[serde(default)]
    pub max_storage_buffer_range: u64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct GpuProfile {
    pub devices: Vec<VulkanDeviceProfile>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct NumaNode {
    pub id: u32,
    pub cpu_list: String,
    pub memory_mb: u64,
    pub distances: Vec<u32>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct NumaProfile {
    pub node_count: u32,
    pub nodes: Vec<NumaNode>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct BrowserProfile {
    pub user_agent: String,
    pub wasm_simd: bool,
    pub wasm_threads: bool,
    pub webgpu_supported: bool,
    #[serde(default)]
    pub gpu_vendor: Option<String>,
    #[serde(default)]
    pub gpu_architecture: Option<String>,
    #[serde(default)]
    pub max_compute_workgroup_storage_size: u32,
    #[serde(default)]
    pub max_compute_invocations_per_workgroup: u32,
    #[serde(default)]
    pub max_storage_buffer_binding_size: u64,
    #[serde(default)]
    pub has_subgroups: bool,
    #[serde(default)]
    pub detected_wave_size: Option<u32>,
    #[serde(default)]
    pub measured_bandwidth_gbs: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct HardwareProfile {
    pub cpu: CpuProfile,
    pub memory: MemoryProfile,
    pub storage: StorageProfile,
    pub gpu: GpuProfile,
    #[serde(default)]
    pub numa: NumaProfile,
    #[serde(default)]
    pub browser: Option<BrowserProfile>,
    /// What `koval-probe` says about its own run and what it measures beyond the members above
    /// (docs/hardware-profile.md 6.7). `None`: an older probe. Never part of the build cache key.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub probe: Option<ProbeReport>,
}

/// The run of the probe. Every member except `version` and `level` may be absent.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct ProbeReport {
    /// Version of the measuring methods; a saved result is reused only with the same one.
    pub version: u32,
    /// `quick`, `standard` or `full`: what was asked for.
    pub level: String,
    /// `false`: stopped by Ctrl+C or the time limit before everything of the level was measured.
    #[serde(default)]
    pub complete: bool,
    #[serde(default)]
    pub cpu_model: Option<String>,
    /// `true`: a virtual machine (the CPU says so); `None`: not known.
    #[serde(default)]
    pub virtualized: Option<bool>,
    /// `full`: how far the measurements of a value were apart.
    #[serde(default)]
    pub spread: Vec<Spread>,
    /// Values that are present but may be wrong, with the reason.
    #[serde(default)]
    pub uncertain: Vec<Uncertain>,
    /// Bandwidth of every cache level and of RAM.
    #[serde(default)]
    pub bandwidth: Vec<LevelBandwidth>,
    /// Best piece per kind of job (cacheparams/SPEC.md section 10).
    #[serde(default)]
    pub piece_sizes: Vec<PieceSize>,
    /// Reads from the disk in requests of several sizes.
    #[serde(default)]
    pub disk_reads: Vec<DiskRead>,
    /// File system of the directory the disk was measured in (`ext4`, `zfs`, ...).
    #[serde(default)]
    pub disk_filesystem: Option<String>,
    /// Filled only when the logical CPUs are of more than one kind (hybrid CPUs).
    #[serde(default)]
    pub core_kinds: Vec<CoreKind>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct Spread {
    /// Dotted path of the member.
    pub field: String,
    /// (median - fastest) / median of the rounds, percent.
    pub pct: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct Uncertain {
    /// Dotted path of the member, for example `memory.latency_ns_l3`.
    pub field: String,
    pub reason: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct LevelBandwidth {
    /// `l1`, `l2`, `l3` or `ram`.
    pub level: String,
    /// Threads that worked at the same time.
    pub threads: u32,
    /// Buffer of each thread.
    pub bytes: u64,
    /// MiB/s, all threads together.
    pub read_mbs: f64,
    pub write_mbs: f64,
    /// (fastest - median) / fastest of the rounds of the read, percent.
    #[serde(default)]
    pub spread_pct: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct PieceSize {
    /// `seq` (several steps over one piece, read in order) or `random` (random access inside one piece).
    pub job: String,
    pub threads: u32,
    pub bytes: u64,
    /// How much longer the slowest size tried took than the fastest one (1.0: all the same).
    #[serde(default)]
    pub worst_ratio: Option<f64>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct DiskRead {
    pub request_bytes: u64,
    pub read_mbs: f64,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct CoreKind {
    /// Logical CPUs of this kind.
    pub cpus: u32,
    #[serde(default)]
    pub l1d_bytes: Option<u64>,
    #[serde(default)]
    pub l2_bytes: Option<u64>,
    #[serde(default)]
    pub max_freq_mhz: Option<u64>,
}
