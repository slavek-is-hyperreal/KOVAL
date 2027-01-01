use serde::{Deserialize, Serialize};

pub mod guard;
pub mod plan;
pub mod scan;

// The hardware profile (docs/hardware-profile.md). Kept in its own file: the served probe binaries are
// checked against it (scripts/check-probes.py).
mod hardware;
pub use hardware::*;

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct JobRequest {
    pub hardware: HardwareProfile,
    pub project: String,
    pub git_ref: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub binary: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pgo_phase: Option<String>,
    /// Extra CMake cache definitions (`-DNAME[:TYPE]=VALUE`) for C/C++ CMake
    /// projects, after those of `koval.toml` `[c] cmake_args`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cmake_args: Option<Vec<String>>,
    #[serde(flatten)]
    pub options: BuildOptions,
}

/// What an upstream project without a `koval.toml` may need, sent with the
/// request. The fields are top-level members of the request body.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
pub struct BuildOptions {
    /// Arguments of `./configure`, after `koval.toml` `[c] configure_args`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub configure_args: Vec<String>,
    /// Variables and goals of `make`, after `koval.toml` `[c] make_args`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub make_args: Vec<String>,
    /// Options of Meson (`-Dname=value`), after `koval.toml` `[c] meson_args`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub meson_args: Vec<String>,
    /// Blocks: tools that the build image does not have, besides those of
    /// `koval.toml` `[image] blocks`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub blocks: Vec<String>,
    /// The directory of a C/C++ project inside the repository, instead of
    /// `koval.toml` `[c] source_dir`; without either, the repository's root.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_dir: Option<String>,
    /// Fetch git submodules (or not), whatever `koval.toml` says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submodules: Option<bool>,
    /// The programs to return (instead of the single `binary`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub binaries: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub swarog: Option<SwarogRequest>,
    /// The policy of KOVAL Guard for this build, and what is accepted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<guard::GuardRequest>,
    /// The text of a recipe: a `koval.toml` of the person who builds, between
    /// the other options and the project's own file.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
}

/// The recipe a job was asked with, as answers and the statement name it.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Eq)]
pub struct RecipeUsed {
    /// Of the bytes of the file, in lower-case hex.
    pub sha384: String,
}

impl BuildOptions {
    pub fn is_empty(&self) -> bool {
        *self == BuildOptions::default()
    }
}

/// The `[swarog]` keys a request may set.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq, Default)]
#[serde(deny_unknown_fields)]
pub struct SwarogRequest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enable: Option<SwarogEnable>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
}

/// `true`, `false` or a mode name, as in `koval.toml`.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
#[serde(untagged)]
pub enum SwarogEnable {
    Bool(bool),
    Mode(String),
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct PgoUploadResponse {
    pub merged_profile_url: String,
    pub optimization_job_id: String,
}

fn default_job_type() -> String {
    "standard".to_string()
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct JobStatus {
    pub status: String, // "queued" | "building" | "done" | "failed" | "cancelled"
    pub queued_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    pub error_msg: Option<String>,
    pub position: Option<usize>,
    #[serde(default = "default_job_type")]
    pub job_type: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct Token {
    pub id: i64,
    pub token_hash: String,
    pub name: String,
    pub created_at: String,
    pub is_active: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct WebhookRequest {
    pub url: String,
    pub secret: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct WebhookRecord {
    pub id: i64,
    pub url: String,
    pub created_at: String,
    pub is_active: bool,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct WebhookPayload {
    pub job_id: String,
    pub status: String,
    pub finished_at: Option<String>,
    pub project: String,
    pub sha256: Option<String>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct JobSummary {
    pub id: String,
    pub project: String,
    pub git_ref: String,
    pub status: String,
    pub queued_at: String,
    pub started_at: Option<String>,
    pub finished_at: Option<String>,
    /// The verdict of KOVAL Guard, as of today; `None`: not judged.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub guard: Option<guard::GuardSummary>,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct TokenRequest {
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct TokenResponse {
    pub id: i64,
    pub plaintext_token: String,
    pub name: String,
}

#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct TokenRecord {
    pub id: i64,
    pub name: String,
    pub created_at: String,
    /// True for a Keycloak principal row (older servers omit the field).
    #[serde(default)]
    pub oidc: bool,
    /// False for a revoked (blocked) row; only principal rows are listed so.
    #[serde(default = "default_true")]
    pub active: bool,
}

fn default_true() -> bool {
    true
}

/// `GET /auth/config` (unauthenticated): public facts a client needs to find
/// the identity provider. Never carries secrets.
#[derive(Debug, Serialize, Deserialize, Clone, PartialEq)]
pub struct AuthConfigResponse {
    pub schema: u32,
    /// `legacy`, `both` or `oidc`.
    pub mode: String,
    /// Issuer URL; `null` in legacy mode.
    pub issuer: Option<String>,
    pub audience: String,
    pub cli_client_id: String,
}

/// True when `issuer` may be trusted as an OIDC issuer URL: `https://host...`
/// or `http://` on loopback (`127.0.0.1`, `localhost`, `[::1]`, exact host,
/// optional port). No userinfo, no whitespace, no query or fragment.
pub fn issuer_url_is_acceptable(issuer: &str) -> bool {
    if issuer.is_empty() || issuer.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let (secure, rest) = if let Some(r) = issuer.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = issuer.strip_prefix("http://") {
        (false, r)
    } else {
        return false;
    };
    let authority = rest.split('/').next().unwrap_or("");
    if authority.is_empty() || authority.contains('@') || issuer.contains('?') || issuer.contains('#') {
        return false;
    }
    let (host, port) = if let Some(end) = authority.strip_prefix('[').and_then(|a| a.find(']').map(|i| (a, i))) {
        let (a, i) = end;
        (format!("[{}]", &a[..i]), &a[i + 1..])
    } else {
        match authority.split_once(':') {
            Some((h, _)) => (h.to_string(), &authority[h.len()..]),
            None => (authority.to_string(), ""),
        }
    };
    let port_ok = port.is_empty() || (port.starts_with(':') && port.len() > 1 && port[1..].bytes().all(|b| b.is_ascii_digit()));
    if !port_ok || host.is_empty() {
        return false;
    }
    secure || matches!(host.as_str(), "127.0.0.1" | "localhost" | "[::1]")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_profile_without_caches_parses() {
        let old = r#"{"flags":[],"cache_topology":"L1d:32K","core_count":2}"#;
        let c: CpuProfile = serde_json::from_str(old).unwrap();
        assert_eq!(c.caches, None);
        assert!(!serde_json::to_string(&c).unwrap().contains("caches"), "absent when unknown");
        let new = r#"{"flags":[],"cache_topology":"","core_count":2,"caches":[{"level":1,"kind":"data","size_bytes":32768},{"level":2,"kind":"unified","size_bytes":262144,"line_size":64,"associativity":8,"shared_cpus":2}],"future":1}"#;
        let c: CpuProfile = serde_json::from_str(new).unwrap();
        assert_eq!(c.data_cache(1).unwrap().size_bytes, 32768);
        assert_eq!(c.data_cache(2).unwrap().shared_cpus, Some(2));
        assert!(c.data_cache(3).is_none());
    }

    /// The GPU entry as probes of 2026-05 wrote it.
    #[test]
    fn gpu_entry_of_an_old_probe_parses() {
        let old = r#"{"devices":[{"name":"DRM Graphics Device (card1)","vram_bytes":0,"pcie_info":"PCIe Link: x16 @ 8.0 GT/s PCIe"}]}"#;
        let g: GpuProfile = serde_json::from_str(old).unwrap();
        assert_eq!(g.devices[0], VulkanDeviceProfile {
            name: "DRM Graphics Device (card1)".into(),
            pcie_info: Some("PCIe Link: x16 @ 8.0 GT/s PCIe".into()),
            ..Default::default()
        });
        assert!(serde_json::from_str::<GpuProfile>(r#"{"devices":[{"vram_bytes":1}]}"#).is_err(), "a device needs a name");
    }

    /// Both directions across the addition of `probe`: an old profile has none; a consumer that does not know
    /// the member ignores it (`HardwareProfileBefore` is the profile as servers before it read it).
    #[test]
    fn profiles_with_and_without_the_probe_member() {
        #[derive(serde::Deserialize)]
        struct HardwareProfileBefore {
            cpu: CpuProfile,
            #[allow(dead_code)]
            memory: MemoryProfile,
            #[allow(dead_code)]
            storage: StorageProfile,
            #[allow(dead_code)]
            gpu: GpuProfile,
        }
        let old = r#"{"cpu":{"flags":[],"cache_topology":"","core_count":1},"memory":{"total_bytes":1,"available_bytes":1,"bandwidth_mbs":1.0},"storage":{"io_uring":false,"o_direct":false,"read_speed_mbs":0.0,"write_speed_mbs":0.0},"gpu":{"devices":[]}}"#;
        let p: HardwareProfile = serde_json::from_str(old).unwrap();
        assert_eq!(p.probe, None);
        assert!(!serde_json::to_string(&p).unwrap().contains("\"probe\""), "absent when unknown");

        let mut new = p.clone();
        new.probe = Some(ProbeReport {
            version: 2,
            level: "full".into(),
            piece_sizes: vec![PieceSize { job: "seq".into(), threads: 1, bytes: 32768, worst_ratio: Some(1.5) }],
            ..Default::default()
        });
        let text = serde_json::to_string(&new).unwrap();
        assert_eq!(serde_json::from_str::<HardwareProfileBefore>(&text).unwrap().cpu.core_count, 1);
        assert_eq!(serde_json::from_str::<HardwareProfile>(&text).unwrap(), new);
        // A later probe may add members and leave all but two out.
        let later: ProbeReport = serde_json::from_str(r#"{"version":9,"level":"quick","more":[1]}"#).unwrap();
        assert!(!later.complete && later.bandwidth.is_empty());
    }

    #[test]
    fn issuer_acceptance() {
        for ok in ["https://idp.example/realms/koval", "https://idp.example:8443/r", "http://127.0.0.1:8180/realms/koval", "http://localhost/r", "http://[::1]:8180/r", "http://127.0.0.1"] {
            assert!(issuer_url_is_acceptable(ok), "{ok}");
        }
        for bad in ["", "http://idp.example/r", "ftp://x", "idp.example", "http://127.0.0.1.evil.example/r", "http://localhost.evil.example/r",
            "http://127.0.0.1@evil.example/r", "https://", "https://user@idp.example/r", "https://idp.example/r?x=1", "https://idp example/r", "http://127.0.0.1:abc/r"] {
            assert!(!issuer_url_is_acceptable(bad), "{bad}");
        }
    }

    #[test]
    fn test_hardware_profile_roundtrip() {
        let profile = HardwareProfile {
            cpu: CpuProfile {
                flags: vec!["avx2".to_string(), "sse4.1".to_string()],
                cache_topology: "L1:32KB, L2:256KB, L3:16MB".to_string(),
                core_count: 8,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 17179869184,
                available_bytes: 8589934592,
                bandwidth_mbs: 25400.5,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: true,
                o_direct: true,
                read_speed_mbs: 3500.0,
                write_speed_mbs: 3000.0,
            },
            gpu: GpuProfile {
                devices: vec![VulkanDeviceProfile {
                    name: "NVIDIA GeForce RTX 4090".to_string(),
                    vram_bytes: 25769803776,
                    pcie_info: Some("PCIe 4.0 x16".to_string()),
                    ..Default::default()
                }],
            },
            ..Default::default()
        };

        let serialized = serde_json::to_string(&profile).expect("Failed to serialize HardwareProfile");
        let deserialized: HardwareProfile = serde_json::from_str(&serialized).expect("Failed to deserialize HardwareProfile");

        assert_eq!(profile, deserialized);
    }

    #[test]
    fn test_job_request_roundtrip() {
        let profile = HardwareProfile {
            cpu: CpuProfile {
                flags: vec![],
                cache_topology: "".to_string(),
                core_count: 4,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 8589934592,
                available_bytes: 4294967296,
                bandwidth_mbs: 12000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 500.0,
                write_speed_mbs: 450.0,
            },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };

        let request = JobRequest {
            hardware: profile,
            project: "https://github.com/example/project.git".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: None,
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };

        let serialized = serde_json::to_string(&request).expect("Failed to serialize JobRequest");
        let deserialized: JobRequest = serde_json::from_str(&serialized).expect("Failed to deserialize JobRequest");

        assert_eq!(request, deserialized);
    }

    #[test]
    fn test_job_request_binary_field_serialization() {
        let profile = HardwareProfile {
            cpu: CpuProfile {
                flags: vec![],
                cache_topology: "".to_string(),
                core_count: 4,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 8589934592,
                available_bytes: 4294967296,
                bandwidth_mbs: 12000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 500.0,
                write_speed_mbs: 450.0,
            },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };

        // Case 1: binary = None
        let req_none = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: None,
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_none = serde_json::to_string(&req_none).unwrap();
        assert!(!serialized_none.contains("\"binary\""));

        // Case 2: binary = Some("server")
        let req_some = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: Some("server".to_string()),
            package: None,
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_some = serde_json::to_string(&req_some).unwrap();
        assert!(serialized_some.contains("\"binary\":\"server\""));

        // Case 3: Deserializing old JSON without "binary" key
        let old_json = r#"{
            "project": "myproj",
            "git_ref": "main",
            "hardware": {
                "cpu": {"flags":[], "cache_topology":"", "core_count":4},
                "memory": {"total_bytes":8589934592, "available_bytes":4294967296, "bandwidth_mbs":12000.0},
                "storage": {"io_uring":false, "o_direct":false, "read_speed_mbs":500.0, "write_speed_mbs":450.0},
                "gpu": {"devices":[]}
            }
        }"#;
        let deserialized: JobRequest = serde_json::from_str(old_json).unwrap();
        assert_eq!(deserialized.binary, None);
        assert_eq!(deserialized.package, None);
        assert_eq!(deserialized.project, "myproj");
    }

    #[test]
    fn test_job_request_package_field_serialization() {
        let profile = HardwareProfile {
            cpu: CpuProfile {
                flags: vec![],
                cache_topology: "".to_string(),
                core_count: 4,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 8589934592,
                available_bytes: 4294967296,
                bandwidth_mbs: 12000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 500.0,
                write_speed_mbs: 450.0,
            },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };

        // 1. package: None serializes without "package" key in JSON
        let req_none = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: Some("server".to_string()),
            package: None,
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_none = serde_json::to_string(&req_none).unwrap();
        assert!(!serialized_none.contains("\"package\""));

        // 2. package: Some("server") serializes with "package":"server"
        let req_some = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: Some("server".to_string()),
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_some = serde_json::to_string(&req_some).unwrap();
        assert!(serialized_some.contains("\"package\":\"server\""));

        // 3. Old JSON without "package" key deserializes to package: None
        let old_json = r#"{
            "project": "myproj",
            "git_ref": "main",
            "hardware": {
                "cpu": {"flags":[], "cache_topology":"", "core_count":4},
                "memory": {"total_bytes":8589934592, "available_bytes":4294967296, "bandwidth_mbs":12000.0},
                "storage": {"io_uring":false, "o_direct":false, "read_speed_mbs":500.0, "write_speed_mbs":450.0},
                "gpu": {"devices":[]}
            }
        }"#;
        let deserialized: JobRequest = serde_json::from_str(old_json).unwrap();
        assert_eq!(deserialized.package, None);
        assert_eq!(deserialized.binary, None);

        // 4. package: None and binary: None both absent -> both fields missing
        let req_both_none = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: None,
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_both_none = serde_json::to_string(&req_both_none).unwrap();
        assert!(!serialized_both_none.contains("\"binary\""));
        assert!(!serialized_both_none.contains("\"package\""));
    }

    #[test]
    fn test_job_request_target_field_serialization() {
        let profile = HardwareProfile {
            cpu: CpuProfile {
                flags: vec![],
                cache_topology: "".to_string(),
                core_count: 4,
                ..Default::default()
            },
            memory: MemoryProfile {
                total_bytes: 8589934592,
                available_bytes: 4294967296,
                bandwidth_mbs: 12000.0,
                ..Default::default()
            },
            storage: StorageProfile {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 500.0,
                write_speed_mbs: 450.0,
            },
            gpu: GpuProfile { devices: vec![] },
            ..Default::default()
        };

        // 8. target: None serializes without "target" key in JSON
        let req_none = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: None,
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_none = serde_json::to_string(&req_none).unwrap();
        assert!(!serialized_none.contains("\"target\""));

        // 9. target: Some("aarch64-unknown-linux-gnu") serializes with "target":"aarch64-unknown-linux-gnu"
        let req_some = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: None,
            target: Some("aarch64-unknown-linux-gnu".to_string()),
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_some = serde_json::to_string(&req_some).unwrap();
        assert!(serialized_some.contains("\"target\":\"aarch64-unknown-linux-gnu\""));

        // 10. Old JSON without "target" key deserializes with target: None
        let old_json = r#"{
            "project": "myproj",
            "git_ref": "main",
            "hardware": {
                "cpu": {"flags":[], "cache_topology":"", "core_count":4},
                "memory": {"total_bytes":8589934592, "available_bytes":4294967296, "bandwidth_mbs":12000.0},
                "storage": {"io_uring":false, "o_direct":false, "read_speed_mbs":500.0, "write_speed_mbs":450.0},
                "gpu": {"devices":[]}
            }
        }"#;
        let deserialized: JobRequest = serde_json::from_str(old_json).unwrap();
        assert_eq!(deserialized.target, None);
    }

    #[test]
    fn test_job_status_roundtrip() {
        let status = JobStatus {
            status: "queued".to_string(),
            queued_at: "2026-05-17T16:53:00Z".to_string(),
            started_at: None,
            finished_at: None,
            error_msg: None,
            position: Some(2),
            job_type: "standard".to_string(),
        };

        let serialized = serde_json::to_string(&status).expect("Failed to serialize JobStatus");
        let deserialized: JobStatus = serde_json::from_str(&serialized).expect("Failed to deserialize JobStatus");

        assert_eq!(status, deserialized);
    }

    #[test]
    fn test_token_roundtrip() {
        let token = Token {
            id: 1,
            token_hash: "$2b$12$somehash".to_string(),
            name: "admin".to_string(),
            created_at: "2026-05-17T16:53:00Z".to_string(),
            is_active: true,
        };

        let serialized = serde_json::to_string(&token).expect("Failed to serialize Token");
        let deserialized: Token = serde_json::from_str(&serialized).expect("Failed to deserialize Token");

        assert_eq!(token, deserialized);
    }

    #[test]
    fn test_hardware_profile_new_fields_roundtrip() {
        let profile = HardwareProfile {
            cpu: CpuProfile {
                flags: vec!["avx2".to_string()],
                cache_topology: "L1:32KB".to_string(),
                core_count: 4,
                cache_line_size: Some(64),
                kernel_version: Some("Linux 5.15.0".to_string()),
                cpu_base_freq_mhz: Some(2500),
                cpu_max_freq_mhz: Some(4200),
                caches: None,
            },
            memory: MemoryProfile {
                total_bytes: 8589934592,
                available_bytes: 4294967296,
                bandwidth_mbs: 12000.0,
                latency_ns_l1: Some(1.2),
                latency_ns_l2: Some(4.5),
                latency_ns_l3: Some(15.6),
                latency_ns_ram: Some(85.3),
            },
            storage: StorageProfile {
                io_uring: true,
                o_direct: true,
                read_speed_mbs: 1500.0,
                write_speed_mbs: 1200.0,
            },
            gpu: GpuProfile { devices: vec![] },
            numa: NumaProfile {
                node_count: 2,
                nodes: vec![
                    NumaNode {
                        id: 0,
                        cpu_list: "0-3".to_string(),
                        memory_mb: 4096,
                        distances: vec![10, 20],
                    },
                    NumaNode {
                        id: 1,
                        cpu_list: "4-7".to_string(),
                        memory_mb: 4096,
                        distances: vec![20, 10],
                    },
                ],
            },
            browser: Some(BrowserProfile {
                user_agent: "Mozilla/5.0 Chrome/120".to_string(),
                wasm_simd: true,
                wasm_threads: true,
                webgpu_supported: true,
                gpu_vendor: Some("amd".to_string()),
                gpu_architecture: Some("gcn-gen2".to_string()),
                max_compute_workgroup_storage_size: 32768,
                max_compute_invocations_per_workgroup: 256,
                max_storage_buffer_binding_size: 134217728,
                has_subgroups: true,
                detected_wave_size: Some(64),
                measured_bandwidth_gbs: Some(85.4),
            }),
            probe: None,
        };

        let serialized = serde_json::to_string(&profile).expect("Failed to serialize HardwareProfile");
        let deserialized: HardwareProfile = serde_json::from_str(&serialized).expect("Failed to deserialize HardwareProfile");

        assert_eq!(profile, deserialized);
    }

    #[test]
    fn test_hardware_profile_backward_compatibility() {
        let old_json = r#"{
            "cpu": {
                "flags": ["avx2"],
                "cache_topology": "L1:32KB",
                "core_count": 4
            },
            "memory": {
                "total_bytes": 8589934592,
                "available_bytes": 4294967296,
                "bandwidth_mbs": 12000.0
            },
            "storage": {
                "io_uring": true,
                "o_direct": true,
                "read_speed_mbs": 1500.0,
                "write_speed_mbs": 1200.0
            },
            "gpu": {
                "devices": []
            }
        }"#;

        let deserialized: HardwareProfile = serde_json::from_str(old_json).expect("Failed to deserialize old JSON");
        assert_eq!(deserialized.cpu.cache_line_size, None);
        assert_eq!(deserialized.cpu.kernel_version, None);
        assert_eq!(deserialized.cpu.cpu_base_freq_mhz, None);
        assert_eq!(deserialized.cpu.cpu_max_freq_mhz, None);
        assert_eq!(deserialized.memory.latency_ns_l1, None);
        assert_eq!(deserialized.memory.latency_ns_l2, None);
        assert_eq!(deserialized.memory.latency_ns_l3, None);
        assert_eq!(deserialized.memory.latency_ns_ram, None);
        assert_eq!(deserialized.numa.node_count, 0);
        assert!(deserialized.numa.nodes.is_empty());
    }

    #[test]
    fn test_job_request_pgo_phase_serialization() {
        let profile = HardwareProfile::default();

        // 1. JobRequest with pgo_phase: None serializes without "pgo_phase" key
        let req_none = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: None,
            target: None,
            pgo_phase: None,
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_none = serde_json::to_string(&req_none).unwrap();
        assert!(!serialized_none.contains("\"pgo_phase\""));

        // 2. JobRequest with pgo_phase: Some("instrument") serializes with correct value
        let req_some = JobRequest {
            hardware: profile.clone(),
            project: "myproj".to_string(),
            git_ref: "main".to_string(),
            binary: None,
            package: None,
            target: None,
            pgo_phase: Some("instrument".to_string()),
            cmake_args: None,
            options: Default::default(),
        };
        let serialized_some = serde_json::to_string(&req_some).unwrap();
        assert!(serialized_some.contains("\"pgo_phase\":\"instrument\""));

        // 3. Old JSON without pgo_phase deserializes with pgo_phase: None
        let old_json = r#"{
            "project": "myproj",
            "git_ref": "main",
            "hardware": {
                "cpu": {"flags":[], "cache_topology":"", "core_count":4},
                "memory": {"total_bytes":8589934592, "available_bytes":4294967296, "bandwidth_mbs":12000.0},
                "storage": {"io_uring":false, "o_direct":false, "read_speed_mbs":50.0, "write_speed_mbs":450.0},
                "gpu": {"devices":[]}
            }
        }"#;
        let deserialized: JobRequest = serde_json::from_str(old_json).unwrap();
        assert_eq!(deserialized.pgo_phase, None);
    }

    #[test]
    fn test_pgo_upload_response_serialization() {
        let resp = PgoUploadResponse {
            merged_profile_url: "/pgo/profiles/job-123/merged.profdata".to_string(),
            optimization_job_id: "pgo-opt-job-123".to_string(),
        };
        let serialized = serde_json::to_string(&resp).unwrap();
        let deserialized: PgoUploadResponse = serde_json::from_str(&serialized).unwrap();
        assert_eq!(resp, deserialized);
    }

    #[test]
    fn test_job_status_job_type_backward_compatibility() {
        let old_status_json = r#"{
            "status": "queued",
            "queued_at": "2026-05-17T16:53:00Z",
            "started_at": null,
            "finished_at": null,
            "error_msg": null,
            "position": 2
        }"#;
        let deserialized: JobStatus = serde_json::from_str(old_status_json).unwrap();
        assert_eq!(deserialized.job_type, "standard");
    }

    #[test]
    fn test_build_options_are_top_level_members_of_the_request() {
        let options = BuildOptions {
            make_args: vec!["TARGET=X".to_string()],
            source_dir: Some("source".to_string()),
            submodules: Some(false),
            swarog: Some(SwarogRequest { enable: Some(SwarogEnable::Bool(true)), allow: None }),
            ..Default::default()
        };
        let body = serde_json::to_value(&options).unwrap();
        assert_eq!(body, serde_json::json!({ "make_args": ["TARGET=X"], "source_dir": "source", "submodules": false, "swarog": { "enable": true } }));
        assert_eq!(serde_json::from_value::<BuildOptions>(body).unwrap(), options);
        assert_eq!(serde_json::to_string(&BuildOptions::default()).unwrap(), "{}");
    }

    #[test]
    fn test_job_request_cmake_args_serialization() {
        let mut req: JobRequest = serde_json::from_str(
            r#"{"hardware":{"cpu":{"flags":[],"cache_topology":"","core_count":1},"memory":{"total_bytes":1,"available_bytes":1,"bandwidth_mbs":1.0},"storage":{"io_uring":false,"o_direct":false,"read_speed_mbs":1.0,"write_speed_mbs":1.0},"gpu":{"devices":[]}},"project":"p","git_ref":"main"}"#,
        )
        .unwrap();
        // Old clients omit the field.
        assert_eq!(req.cmake_args, None);
        assert!(!serde_json::to_string(&req).unwrap().contains("cmake_args"));
        req.cmake_args = Some(vec!["-DA=1".to_string()]);
        let json = serde_json::to_string(&req).unwrap();
        assert!(json.contains("\"cmake_args\":[\"-DA=1\"]"));
        assert_eq!(serde_json::from_str::<JobRequest>(&json).unwrap(), req);
    }
}
