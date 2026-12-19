// koval-browser-probe.js
// In-browser client probe for WebAssembly & WebGPU capabilities.
// Collects browser hardware profile conforming to schema::BrowserProfile.

(function (root, factory) {
    if (typeof define === 'function' && define.amd) {
        define([], factory);
    } else if (typeof module === 'object' && module.exports) {
        module.exports = factory();
    } else {
        root.KovalBrowserProbe = factory();
    }
}(typeof self !== 'undefined' ? self : this, function () {

    // 1. Feature detection: WASM SIMD (128-bit)
    function detectWasmSimd() {
        try {
            const bytes = new Uint8Array([
                0x00, 0x61, 0x73, 0x6d, 0x01, 0x00, 0x00, 0x00,
                0x01, 0x05, 0x01, 0x60, 0x00, 0x01, 0x7b,
                0x03, 0x02, 0x01, 0x00,
                0x0a, 0x0a, 0x01, 0x08, 0x00, 0x41, 0x00, 0xfd, 0x11, 0x0b
            ]);
            return WebAssembly.validate(bytes);
        } catch (e) {
            return false;
        }
    }

    // 2. Feature detection: WASM SharedArrayBuffer & Threads
    function detectWasmThreads() {
        try {
            if (typeof SharedArrayBuffer === 'undefined') return false;
            const mem = new WebAssembly.Memory({ initial: 1, maximum: 1, shared: true });
            return mem.buffer instanceof SharedArrayBuffer;
        } catch (e) {
            return false;
        }
    }

    // 3. WebGPU Capability & Adapter Inspection
    async function collectWebGpuProfile() {
        if (!navigator.gpu) {
            return {
                webgpu_supported: false,
                gpu_vendor: null,
                gpu_architecture: null,
                max_compute_workgroup_storage_size: 0,
                max_compute_invocations_per_workgroup: 0,
                max_storage_buffer_binding_size: 0,
                has_subgroups: false,
                detected_wave_size: null,
                measured_bandwidth_gbs: null
            };
        }

        try {
            const adapter = await navigator.gpu.requestAdapter({
                powerPreference: 'high-performance'
            });

            if (!adapter) {
                return {
                    webgpu_supported: false,
                    gpu_vendor: null,
                    gpu_architecture: null,
                    max_compute_workgroup_storage_size: 0,
                    max_compute_invocations_per_workgroup: 0,
                    max_storage_buffer_binding_size: 0,
                    has_subgroups: false,
                    detected_wave_size: null,
                    measured_bandwidth_gbs: null
                };
            }

            let vendor = null;
            let architecture = null;
            if (adapter.info) {
                vendor = adapter.info.vendor || null;
                architecture = adapter.info.architecture || null;
            } else if (typeof adapter.requestAdapterInfo === 'function') {
                try {
                    const info = await adapter.requestAdapterInfo();
                    vendor = info.vendor || null;
                    architecture = info.architecture || null;
                } catch (e) {}
            }

            const limits = adapter.limits || {};
            const features = adapter.features;
            const has_subgroups = features ? (features.has('subgroups') || features.has('subgroups-f16')) : false;

            const requiredFeatures = [];
            if (has_subgroups && features.has('subgroups')) {
                requiredFeatures.push('subgroups');
            }

            let detected_wave_size = 32;
            let measured_bandwidth_gbs = null;

            try {
                const device = await adapter.requestDevice({ requiredFeatures });

                if (vendor && /amd|radeon|ati/i.test(vendor)) {
                    detected_wave_size = 64;
                } else if (architecture && /rdna|gcn/i.test(architecture)) {
                    detected_wave_size = 64;
                } else {
                    detected_wave_size = 32;
                }

                try {
                    measured_bandwidth_gbs = await benchmarkMemoryBandwidth(device);
                } catch (bErr) {
                    console.warn("Bandwidth microbenchmark failed:", bErr);
                }

                device.destroy();
            } catch (devErr) {
                console.warn("Device creation failed during probe:", devErr);
            }

            return {
                webgpu_supported: true,
                gpu_vendor: vendor,
                gpu_architecture: architecture,
                max_compute_workgroup_storage_size: limits.maxComputeWorkgroupStorageSize || 16384,
                max_compute_invocations_per_workgroup: limits.maxComputeInvocationsPerWorkgroup || 256,
                max_storage_buffer_binding_size: Number(limits.maxStorageBufferBindingSize || 134217728),
                has_subgroups,
                detected_wave_size,
                measured_bandwidth_gbs
            };
        } catch (e) {
            console.warn("WebGPU inspection error:", e);
            return {
                webgpu_supported: false,
                gpu_vendor: null,
                gpu_architecture: null,
                max_compute_workgroup_storage_size: 0,
                max_compute_invocations_per_workgroup: 0,
                max_storage_buffer_binding_size: 0,
                has_subgroups: false,
                detected_wave_size: null,
                measured_bandwidth_gbs: null
            };
        }
    }

    async function benchmarkMemoryBandwidth(device) {
        const numFloats = 1024 * 1024 * 4;
        const byteSize = numFloats * 4;

        const srcBuffer = device.createBuffer({
            size: byteSize,
            usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_DST,
        });
        const dstBuffer = device.createBuffer({
            size: byteSize,
            usage: GPUBufferUsage.STORAGE | GPUBufferUsage.COPY_SRC,
        });

        const shaderModule = device.createShaderModule({
            code: `
                @group(0) @binding(0) var<storage, read> src : array<f32>;
                @group(0) @binding(1) var<storage, read_write> dst : array<f32>;

                @compute @workgroup_size(256)
                fn main(@builtin(global_invocation_id) id : vec3<u32>) {
                    let idx = id.x;
                    if (idx < ${numFloats}u) {
                        dst[idx] = src[idx] + 1.0f;
                    }
                }
            `
        });

        const pipeline = device.createComputePipeline({
            layout: 'auto',
            compute: {
                module: shaderModule,
                entryPoint: 'main'
            }
        });

        const bindGroup = device.createBindGroup({
            layout: pipeline.getBindGroupLayout(0),
            entries: [
                { binding: 0, resource: { buffer: srcBuffer } },
                { binding: 1, resource: { buffer: dstBuffer } }
            ]
        });

        const commandEncoderWarm = device.createCommandEncoder();
        const passWarm = commandEncoderWarm.beginComputePass();
        passWarm.setPipeline(pipeline);
        passWarm.setBindGroup(0, bindGroup);
        passWarm.dispatchWorkgroups(Math.ceil(numFloats / 256));
        passWarm.end();
        device.queue.submit([commandEncoderWarm.finish()]);
        await device.queue.onSubmittedWorkDone();

        const iterations = 5;
        const t0 = performance.now();
        const commandEncoder = device.createCommandEncoder();
        for (let i = 0; i < iterations; i++) {
            const pass = commandEncoder.beginComputePass();
            pass.setPipeline(pipeline);
            pass.setBindGroup(0, bindGroup);
            pass.dispatchWorkgroups(Math.ceil(numFloats / 256));
            pass.end();
        }
        device.queue.submit([commandEncoder.finish()]);
        await device.queue.onSubmittedWorkDone();
        const t1 = performance.now();

        const durationSec = (t1 - t0) / 1000.0;
        const totalBytes = byteSize * 2 * iterations;
        const gigabytes = totalBytes / (1024 * 1024 * 1024);
        const bandwidthGbs = parseFloat((gigabytes / durationSec).toFixed(2));

        srcBuffer.destroy();
        dstBuffer.destroy();

        return bandwidthGbs;
    }

    async function collectFullProfile() {
        const wasm_simd = detectWasmSimd();
        const wasm_threads = detectWasmThreads();
        const webgpu = await collectWebGpuProfile();

        const browserProfile = {
            user_agent: navigator.userAgent,
            wasm_simd,
            wasm_threads,
            webgpu_supported: webgpu.webgpu_supported,
            gpu_vendor: webgpu.gpu_vendor,
            gpu_architecture: webgpu.gpu_architecture,
            max_compute_workgroup_storage_size: webgpu.max_compute_workgroup_storage_size,
            max_compute_invocations_per_workgroup: webgpu.max_compute_invocations_per_workgroup,
            max_storage_buffer_binding_size: webgpu.max_storage_buffer_binding_size,
            has_subgroups: webgpu.has_subgroups,
            detected_wave_size: webgpu.detected_wave_size,
            measured_bandwidth_gbs: webgpu.measured_bandwidth_gbs
        };

        const hardwareProfile = {
            cpu: {
                flags: wasm_simd ? ["wasm-simd128"] : [],
                cache_topology: "Browser Runtime L1/L2 Sandbox",
                core_count: navigator.hardwareConcurrency || 4,
                cache_line_size: 64,
                kernel_version: navigator.platform || "WebAssembly Engine",
                cpu_base_freq_mhz: 2400,
                cpu_max_freq_mhz: 3600
            },
            memory: {
                total_bytes: (navigator.deviceMemory ? navigator.deviceMemory * 1024 * 1024 * 1024 : 8589934592),
                available_bytes: 4294967296,
                bandwidth_mbs: 25000.0,
                latency_ns_l1: 1.0,
                latency_ns_l2: 3.5,
                latency_ns_l3: 12.0,
                latency_ns_ram: 75.0
            },
            storage: {
                io_uring: false,
                o_direct: false,
                read_speed_mbs: 500.0,
                write_speed_mbs: 250.0
            },
            gpu: {
                devices: webgpu.webgpu_supported ? [{
                    name: webgpu.gpu_architecture || (webgpu.gpu_vendor ? webgpu.gpu_vendor + " WebGPU" : "WebGPU Adapter"),
                    vram_bytes: webgpu.max_storage_buffer_binding_size * 2,
                    pcie_info: null,
                    driver_version: "WebGPU W3C",
                    compute_queue_count: 1,
                    device_type: "DiscreteGpu"
                }] : []
            },
            numa: {
                node_count: 1,
                nodes: [{
                    id: 0,
                    cpu_list: "0-" + ((navigator.hardwareConcurrency || 4) - 1),
                    memory_mb: 4096,
                    distances: [10]
                }]
            },
            browser: browserProfile
        };

        return hardwareProfile;
    }

    return {
        detectWasmSimd,
        detectWasmThreads,
        collectWebGpuProfile,
        collectFullProfile
    };
}));
