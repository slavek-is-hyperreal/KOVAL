#[cfg(not(target_env = "musl"))]
use std::ffi::CStr;
use std::fs;
#[cfg(not(target_env = "musl"))]
use std::path::Path;
use schema::{GpuProfile, VulkanDeviceProfile};
#[cfg(not(target_env = "musl"))]
use ash::vk;

pub fn collect() -> GpuProfile {
    let mut devices = vulkan_devices();

    if devices.is_empty() {
        devices = drm_devices("/sys/class/drm");
    }

    GpuProfile { devices }
}

#[cfg(target_env = "musl")]
fn vulkan_devices() -> Vec<VulkanDeviceProfile> {
    Vec::new()
}

#[cfg(not(target_env = "musl"))]
fn vulkan_devices() -> Vec<VulkanDeviceProfile> {
    let mut devices = Vec::new();

    unsafe {
        if let Ok(entry) = ash::Entry::load() {
            let app_name = c"KovalProbe";
            let app_info = vk::ApplicationInfo::default()
                .application_name(app_name)
                .application_version(1)
                .engine_name(app_name)
                .engine_version(1)
                .api_version(vk::API_VERSION_1_2);

            let create_info = vk::InstanceCreateInfo::default()
                .application_info(&app_info);

            if let Ok(instance) = entry.create_instance(&create_info, None) {
                if let Ok(phys_devs) = instance.enumerate_physical_devices() {
                    for &phys_dev in phys_devs.iter() {
                        let props = instance.get_physical_device_properties(phys_dev);
                        if props.device_type == vk::PhysicalDeviceType::CPU {
                            continue;
                        }

                        let name = CStr::from_ptr(props.device_name.as_ptr())
                            .to_string_lossy()
                            .into_owned();

                        let vendor_id = props.vendor_id;
                        let device_id = props.device_id;
                        let device_type = match props.device_type {
                            vk::PhysicalDeviceType::INTEGRATED_GPU => "IntegratedGpu".to_string(),
                            vk::PhysicalDeviceType::DISCRETE_GPU => "DiscreteGpu".to_string(),
                            vk::PhysicalDeviceType::VIRTUAL_GPU => "VirtualGpu".to_string(),
                            _ => "Other".to_string(),
                        };

                        let api_major = vk::api_version_major(props.api_version);
                        let api_minor = vk::api_version_minor(props.api_version);
                        let api_patch = vk::api_version_patch(props.api_version);
                        let api_version = format!("{}.{}.{}", api_major, api_minor, api_patch);

                        let mem_props = instance.get_physical_device_memory_properties(phys_dev);
                        let mut vram_bytes = 0u64;
                        let mut visible_vram_bytes = 0u64;

                        // Memory types define which heaps are device local and/or host visible
                        for heap in mem_props.memory_heaps.iter().take(mem_props.memory_heap_count as usize) {
                            if heap.flags.contains(vk::MemoryHeapFlags::DEVICE_LOCAL) {
                                vram_bytes = vram_bytes.max(heap.size);
                            }
                        }

                        // Determine visible VRAM from types that have both DEVICE_LOCAL and HOST_VISIBLE
                        for type_idx in 0..mem_props.memory_type_count as usize {
                            let mtype = mem_props.memory_types[type_idx];
                            let flags = mtype.property_flags;
                            if flags.contains(vk::MemoryPropertyFlags::DEVICE_LOCAL | vk::MemoryPropertyFlags::HOST_VISIBLE) {
                                let heap = mem_props.memory_heaps[mtype.heap_index as usize];
                                visible_vram_bytes = visible_vram_bytes.max(heap.size);
                            }
                        }

                        let max_compute_shared_memory_bytes = props.limits.max_compute_shared_memory_size;
                        let max_workgroup_invocations = props.limits.max_compute_work_group_invocations;
                        let max_workgroup_size = props.limits.max_compute_work_group_size;
                        let max_storage_buffer_range = props.limits.max_storage_buffer_range as u64;

                        // Vulkan 1.1 / 1.2 Extended Properties & Features
                        let mut subgroup_props = vk::PhysicalDeviceSubgroupProperties::default();
                        let mut driver_props = vk::PhysicalDeviceDriverProperties::default();
                        let mut props2 = vk::PhysicalDeviceProperties2::default()
                            .push_next(&mut subgroup_props)
                            .push_next(&mut driver_props);

                        instance.get_physical_device_properties2(phys_dev, &mut props2);

                        let subgroup_size = subgroup_props.subgroup_size;
                        let mut supported_subgroup_operations = Vec::new();
                        let s_ops = subgroup_props.supported_operations;
                        if s_ops.contains(vk::SubgroupFeatureFlags::BASIC) { supported_subgroup_operations.push("basic".to_string()); }
                        if s_ops.contains(vk::SubgroupFeatureFlags::VOTE) { supported_subgroup_operations.push("vote".to_string()); }
                        if s_ops.contains(vk::SubgroupFeatureFlags::ARITHMETIC) { supported_subgroup_operations.push("arithmetic".to_string()); }
                        if s_ops.contains(vk::SubgroupFeatureFlags::BALLOT) { supported_subgroup_operations.push("ballot".to_string()); }
                        if s_ops.contains(vk::SubgroupFeatureFlags::SHUFFLE) { supported_subgroup_operations.push("shuffle".to_string()); }
                        if s_ops.contains(vk::SubgroupFeatureFlags::SHUFFLE_RELATIVE) { supported_subgroup_operations.push("shuffle_relative".to_string()); }
                        if s_ops.contains(vk::SubgroupFeatureFlags::CLUSTERED) { supported_subgroup_operations.push("clustered".to_string()); }
                        if s_ops.contains(vk::SubgroupFeatureFlags::QUAD) { supported_subgroup_operations.push("quad".to_string()); }

                        let driver_name = CStr::from_ptr(driver_props.driver_name.as_ptr())
                            .to_string_lossy()
                            .into_owned();
                        let driver_info = CStr::from_ptr(driver_props.driver_info.as_ptr())
                            .to_string_lossy()
                            .into_owned();

                        // Extended features query
                        let mut feat11 = vk::PhysicalDeviceVulkan11Features::default();
                        let mut feat12 = vk::PhysicalDeviceVulkan12Features::default();
                        let mut feats2 = vk::PhysicalDeviceFeatures2::default()
                            .push_next(&mut feat11)
                            .push_next(&mut feat12);

                        instance.get_physical_device_features2(phys_dev, &mut feats2);

                        let has_shader_int64 = feats2.features.shader_int64 == vk::TRUE;
                        let has_buffer_int64_atomics = feat12.shader_buffer_int64_atomics == vk::TRUE;
                        let has_shared_int64_atomics = feat12.shader_shared_int64_atomics == vk::TRUE;
                        let has_vulkan_memory_model = feat12.vulkan_memory_model == vk::TRUE;
                        let has_timeline_semaphores = feat12.timeline_semaphore == vk::TRUE;
                        let has_buffer_device_address = feat12.buffer_device_address == vk::TRUE;

                        // Try finding matching PCIe device in sysfs
                        let pcie_info = find_pcie_info_for_device(vendor_id, device_id);

                        devices.push(VulkanDeviceProfile {
                            name,
                            vendor_id,
                            device_id,
                            device_type,
                            driver_name: Some(driver_name),
                            driver_info: Some(driver_info),
                            api_version,
                            vram_bytes,
                            visible_vram_bytes,
                            pcie_info,
                            max_compute_shared_memory_bytes,
                            max_workgroup_invocations,
                            max_workgroup_size,
                            subgroup_size,
                            supported_subgroup_operations,
                            has_shader_int64,
                            has_buffer_int64_atomics,
                            has_shared_int64_atomics,
                            has_vulkan_memory_model,
                            has_timeline_semaphores,
                            has_buffer_device_address,
                            max_storage_buffer_range,
                        });
                    }
                }
                instance.destroy_instance(None);
            }
        }
    }

    devices
}

#[cfg(not(target_env = "musl"))]
fn find_pcie_info_for_device(vendor_id: u32, device_id: u32) -> Option<String> {
    let pci_dir = Path::new("/sys/bus/pci/devices");
    if let Ok(entries) = fs::read_dir(pci_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            let vendor_path = path.join("vendor");
            let device_path = path.join("device");
            if let (Ok(v_str), Ok(d_str)) = (fs::read_to_string(&vendor_path), fs::read_to_string(&device_path)) {
                let v = u32::from_str_radix(v_str.trim().trim_start_matches("0x"), 16).unwrap_or(0);
                let d = u32::from_str_radix(d_str.trim().trim_start_matches("0x"), 16).unwrap_or(0);
                if v == vendor_id && d == device_id {
                    let path_width = path.join("current_link_width");
                    let path_speed = path.join("current_link_speed");
                    if let (Ok(width), Ok(speed)) = (fs::read_to_string(path_width), fs::read_to_string(path_speed)) {
                        return Some(format!("PCIe Link: x{} @ {}", width.trim(), speed.trim()));
                    }
                }
            }
        }
    }
    None
}

/// Without Vulkan (the static probe binaries cannot load it): what the kernel says about every graphics card,
/// that is the PCI ids, the driver and the PCIe link. Members only Vulkan knows stay unknown.
fn drm_devices(drm: &str) -> Vec<VulkanDeviceProfile> {
    let mut cards: Vec<(u32, String)> = fs::read_dir(drm)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().to_string_lossy().into_owned();
            Some((name.strip_prefix("card")?.parse().ok()?, name))
        })
        .collect();
    cards.sort_unstable();
    cards
        .into_iter()
        .map(|(_, card)| {
            let dir = format!("{drm}/{card}/device");
            let read = |f: &str| fs::read_to_string(format!("{dir}/{f}")).ok().map(|s| s.trim().to_string());
            let id = |f: &str| read(f).and_then(|s| u32::from_str_radix(s.trim_start_matches("0x"), 16).ok()).unwrap_or(0);
            VulkanDeviceProfile {
                name: format!("DRM Graphics Device ({card})"),
                vendor_id: id("vendor"),
                device_id: id("device"),
                driver_name: fs::read_link(format!("{dir}/driver"))
                    .ok()
                    .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned())),
                pcie_info: read("current_link_width")
                    .zip(read("current_link_speed"))
                    .map(|(w, s)| format!("PCIe Link: x{w} @ {s}")),
                ..Default::default()
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drm_cards_carry_their_pci_ids() {
        let root = std::env::temp_dir().join(format!("koval_drm_{}", std::process::id()));
        for (card, vendor) in [("card1", "0x8086"), ("card0", "0x10de"), ("card0-HDMI-A-1", "x")] {
            let d = root.join(card).join("device");
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("vendor"), format!("{vendor}\n")).unwrap();
            fs::write(d.join("device"), "0x0152\n").unwrap();
        }
        let v = drm_devices(&root.to_string_lossy());
        fs::remove_dir_all(&root).unwrap();
        assert_eq!(v.iter().map(|d| (d.vendor_id, d.device_id)).collect::<Vec<_>>(), [(0x10de, 0x152), (0x8086, 0x152)]);
        assert!(drm_devices("/non/existing/drm").is_empty());
    }

    #[test]
    fn test_collect_gpu_does_not_panic() {
        let profile = collect();
        println!("Collected {} GPU devices", profile.devices.len());
        for dev in &profile.devices {
            println!("Device: {} (VRAM: {} MB, LDS: {} B, Wave: {})",
                dev.name,
                dev.vram_bytes / (1024 * 1024),
                dev.max_compute_shared_memory_bytes,
                dev.subgroup_size);
        }
    }
}
