use crate::render::blur::ProgressiveBlurConfig;

/// Dedicated VRAM rolling pyramid slot used by the PDF preview progressive blur.
pub const PREVIEW_BLUR_GPU_SLOT: u8 = 2;

/// Returns `true` when the hardware Direct3D 11 compute blur engine is available on this system.
pub fn gpu_available() -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_d3d11::with_engine(|_| ()).is_some()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

/// Runs a separable Gaussian blur (plus optional brightness scaling toward black) on the GPU.
pub fn gpu_gaussian_blur_bgra(
    src_bgra: &[u8],
    w: usize,
    h: usize,
    sigma: f32,
    keep_brightness: f32,
) -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        win32_d3d11::with_engine(|eng| {
            eng.gaussian_blur_bgra(src_bgra, w, h, sigma, keep_brightness)
        })?
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (src_bgra, w, h, sigma, keep_brightness);
        None
    }
}

/// Builds a multi-level Gaussian pyramid in GPU VRAM and extracts a feathered progressive blur strip.
pub fn gpu_progressive_blur_strip(
    src_bgra: &[u8],
    w: usize,
    full_h: usize,
    pad_rows: usize,
    out_h: usize,
    config: &ProgressiveBlurConfig,
) -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        win32_d3d11::with_engine(|eng| {
            eng.progressive_blur_strip(src_bgra, w, full_h, pad_rows, out_h, config)
        })?
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (src_bgra, w, full_h, pad_rows, out_h, config);
        None
    }
}

/// Uploads a tall rolling editor band once and computes all Gaussian pyramid levels strictly in GPU VRAM.
pub fn gpu_build_rolling_pyramid(
    slot_id: u8,
    src_bgra: &[u8],
    w: usize,
    band_h: usize,
    config: &ProgressiveBlurConfig,
) -> bool {
    #[cfg(target_os = "windows")]
    {
        win32_d3d11::with_engine(|eng| eng.build_rolling_pyramid(slot_id, src_bgra, w, band_h, config))
            .unwrap_or(false)
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (slot_id, src_bgra, w, band_h, config);
        false
    }
}

/// Slices a progressive blur strip directly from a VRAM-resident rolling pyramid in a single compute dispatch.
pub fn gpu_slice_rolling_progressive_strip(
    slot_id: u8,
    y_offset: usize,
    out_h: usize,
    config: &ProgressiveBlurConfig,
) -> Option<Vec<u8>> {
    #[cfg(target_os = "windows")]
    {
        win32_d3d11::with_engine(|eng| {
            eng.slice_rolling_progressive_strip(slot_id, y_offset, out_h, config)
        })?
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = (slot_id, y_offset, out_h, config);
        None
    }
}

#[cfg(target_os = "windows")]
mod win32_d3d11 {
    use std::ffi::c_void;
    use std::ptr::{null, null_mut};
    use std::sync::{Mutex, OnceLock};

    use crate::render::blur::{BlurEdge, ProgressiveBlurConfig};

    const D3D_DRIVER_TYPE_HARDWARE: u32 = 1;
    const D3D_FEATURE_LEVEL_11_0: u32 = 0xb000;
    const D3D11_SDK_VERSION: u32 = 7;

    const DXGI_FORMAT_B8G8R8A8_UNORM: u32 = 87;
    const D3D11_USAGE_DEFAULT: u32 = 0;
    const D3D11_USAGE_DYNAMIC: u32 = 2;
    const D3D11_USAGE_STAGING: u32 = 3;

    const D3D11_BIND_SHADER_RESOURCE: u32 = 0x8;
    const D3D11_BIND_CONSTANT_BUFFER: u32 = 0x4;
    const D3D11_BIND_UNORDERED_ACCESS: u32 = 0x80;

    const D3D11_CPU_ACCESS_WRITE: u32 = 0x10000;
    const D3D11_CPU_ACCESS_READ: u32 = 0x20000;

    const D3D11_MAP_READ: u32 = 1;
    const D3D11_MAP_WRITE_DISCARD: u32 = 4;

    const D3D11_SRV_DIMENSION_TEXTURE2D: u32 = 4;
    const D3D11_UAV_DIMENSION_TEXTURE2D: u32 = 4;

    const D3DCOMPILE_OPTIMIZATION_LEVEL3: u32 = 1 << 15;
    const MAX_PYRAMID_LEVELS: usize = 7;
    const ROLLING_SLOTS: usize = 3;

    type HResult = i32;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct DxgiSampleDesc {
        count: u32,
        quality: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11Texture2dDesc {
        width: u32,
        height: u32,
        mip_levels: u32,
        array_size: u32,
        format: u32,
        sample_desc: DxgiSampleDesc,
        usage: u32,
        bind_flags: u32,
        cpu_access_flags: u32,
        misc_flags: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11BufferDesc {
        byte_width: u32,
        usage: u32,
        bind_flags: u32,
        cpu_access_flags: u32,
        misc_flags: u32,
        structure_byte_stride: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11SubresourceData {
        p_sys_mem: *const c_void,
        sys_mem_pitch: u32,
        sys_mem_slice_pitch: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11MappedSubresource {
        p_data: *mut c_void,
        row_pitch: u32,
        depth_pitch: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11Tex2dSrv {
        most_detailed_mip: u32,
        mip_levels: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11SrvDesc {
        format: u32,
        view_dimension: u32,
        tex2d: D3d11Tex2dSrv,
        _pad: [u32; 2],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11Tex2dUav {
        mip_slice: u32,
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct D3d11UavDesc {
        format: u32,
        view_dimension: u32,
        tex2d: D3d11Tex2dUav,
        _pad: [u32; 2],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct BlurParams {
        width: u32,
        height: u32,
        radius: i32,
        _pad: u32,
        inv_2sigma2: f32,
        keep_brightness: f32,
        _pad2: [f32; 2],
    }

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct ProgressiveParams {
        width: u32,
        out_h: u32,
        y_offset: u32,
        level_count: u32,
        min_sigma: f32,
        max_sigma: f32,
        curve: f32,
        feather_rows: f32,
        tint_r: f32,
        tint_g: f32,
        tint_b: f32,
        tint_max_a: f32,
        edge_top: u32,
        band_h: u32,
        _pad: [u32; 2],
        // HLSL cbuffer float4[2] packing: 8 floats split into two aligned float4 slots
        level_sigmas_0: [f32; 4],
        level_sigmas_1: [f32; 4],
    }

    #[link(name = "d3d11")]
    unsafe extern "system" {
        fn D3D11CreateDevice(
            p_adapter: *mut c_void,
            driver_type: u32,
            software: *mut c_void,
            flags: u32,
            p_feature_levels: *const u32,
            feature_levels: u32,
            sdk_version: u32,
            pp_device: *mut *mut c_void,
            p_feature_level: *mut u32,
            pp_immediate_context: *mut *mut c_void,
        ) -> HResult;
    }

    #[link(name = "d3dcompiler")]
    unsafe extern "system" {
        fn D3DCompile(
            p_src_data: *const c_void,
            src_data_size: usize,
            p_source_name: *const u8,
            p_defines: *const c_void,
            p_include: *const c_void,
            p_entrypoint: *const u8,
            p_target: *const u8,
            flags1: u32,
            flags2: u32,
            pp_code: *mut *mut c_void,
            pp_error_msgs: *mut *mut c_void,
        ) -> HResult;
    }

    // Minimal COM helpers using exact IUnknown / ID3D11Device / ID3D11DeviceContext / ID3DBlob vtable indices.
    #[inline]
    unsafe fn vtable(obj: *mut c_void) -> *const *const c_void {
        unsafe { *(obj as *const *const *const c_void) }
    }

    #[inline]
    unsafe fn com_release(obj: *mut c_void) {
        if !obj.is_null() {
            unsafe {
                let f: extern "system" fn(*mut c_void) -> u32 =
                    std::mem::transmute(*vtable(obj).add(2));
                f(obj);
            }
        }
    }

    unsafe fn blob_ptr(blob: *mut c_void) -> *const u8 {
        unsafe {
            let f: extern "system" fn(*mut c_void) -> *const c_void =
                std::mem::transmute(*vtable(blob).add(3));
            f(blob) as *const u8
        }
    }

    unsafe fn blob_len(blob: *mut c_void) -> usize {
        unsafe {
            let f: extern "system" fn(*mut c_void) -> usize =
                std::mem::transmute(*vtable(blob).add(4));
            f(blob)
        }
    }

    // ID3D11Device vtable indices:
    // 3: CreateBuffer
    // 5: CreateTexture2D
    // 7: CreateShaderResourceView
    // 8: CreateUnorderedAccessView
    // 18: CreateComputeShader
    unsafe fn dev_create_buffer(
        dev: *mut c_void,
        desc: *const D3d11BufferDesc,
        init: *const D3d11SubresourceData,
    ) -> *mut c_void {
        unsafe {
            let mut out: *mut c_void = null_mut();
            let f: extern "system" fn(
                *mut c_void,
                *const D3d11BufferDesc,
                *const D3d11SubresourceData,
                *mut *mut c_void,
            ) -> HResult = std::mem::transmute(*vtable(dev).add(3));
            if f(dev, desc, init, &mut out) >= 0 {
                out
            } else {
                null_mut()
            }
        }
    }

    unsafe fn dev_create_tex2d(
        dev: *mut c_void,
        desc: *const D3d11Texture2dDesc,
        init: *const D3d11SubresourceData,
    ) -> *mut c_void {
        unsafe {
            let mut out: *mut c_void = null_mut();
            let f: extern "system" fn(
                *mut c_void,
                *const D3d11Texture2dDesc,
                *const D3d11SubresourceData,
                *mut *mut c_void,
            ) -> HResult = std::mem::transmute(*vtable(dev).add(5));
            if f(dev, desc, init, &mut out) >= 0 {
                out
            } else {
                null_mut()
            }
        }
    }

    unsafe fn dev_create_srv(
        dev: *mut c_void,
        res: *mut c_void,
        desc: *const D3d11SrvDesc,
    ) -> *mut c_void {
        unsafe {
            let mut out: *mut c_void = null_mut();
            let f: extern "system" fn(
                *mut c_void,
                *mut c_void,
                *const D3d11SrvDesc,
                *mut *mut c_void,
            ) -> HResult = std::mem::transmute(*vtable(dev).add(7));
            if f(dev, res, desc, &mut out) >= 0 {
                out
            } else {
                null_mut()
            }
        }
    }

    unsafe fn dev_create_uav(
        dev: *mut c_void,
        res: *mut c_void,
        desc: *const D3d11UavDesc,
    ) -> *mut c_void {
        unsafe {
            let mut out: *mut c_void = null_mut();
            let f: extern "system" fn(
                *mut c_void,
                *mut c_void,
                *const D3d11UavDesc,
                *mut *mut c_void,
            ) -> HResult = std::mem::transmute(*vtable(dev).add(8));
            if f(dev, res, desc, &mut out) >= 0 {
                out
            } else {
                null_mut()
            }
        }
    }

    unsafe fn dev_create_cs(dev: *mut c_void, bytecode: *const u8, len: usize) -> *mut c_void {
        unsafe {
            let mut out: *mut c_void = null_mut();
            let f: extern "system" fn(
                *mut c_void,
                *const c_void,
                usize,
                *mut c_void,
                *mut *mut c_void,
            ) -> HResult = std::mem::transmute(*vtable(dev).add(18));
            if f(dev, bytecode as *const c_void, len, null_mut(), &mut out) >= 0 {
                out
            } else {
                null_mut()
            }
        }
    }

    // ID3D11DeviceContext vtable indices:
    // 14: Map
    // 15: Unmap
    // 41: Dispatch
    // 47: CopyResource
    // 48: UpdateSubresource
    // 67: CSSetShaderResources
    // 68: CSSetUnorderedAccessViews
    // 69: CSSetShader
    // 71: CSSetConstantBuffers
    unsafe fn ctx_map(
        ctx: *mut c_void,
        res: *mut c_void,
        sub: u32,
        map_type: u32,
    ) -> Option<D3d11MappedSubresource> {
        unsafe {
            let mut mapped = D3d11MappedSubresource {
                p_data: null_mut(),
                row_pitch: 0,
                depth_pitch: 0,
            };
            let f: extern "system" fn(
                *mut c_void,
                *mut c_void,
                u32,
                u32,
                u32,
                *mut D3d11MappedSubresource,
            ) -> HResult = std::mem::transmute(*vtable(ctx).add(14));
            if f(ctx, res, sub, map_type, 0, &mut mapped) >= 0 && !mapped.p_data.is_null() {
                Some(mapped)
            } else {
                None
            }
        }
    }

    unsafe fn ctx_unmap(ctx: *mut c_void, res: *mut c_void, sub: u32) {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut c_void, u32) =
                std::mem::transmute(*vtable(ctx).add(15));
            f(ctx, res, sub);
        }
    }

    unsafe fn ctx_dispatch(ctx: *mut c_void, x: u32, y: u32, z: u32) {
        unsafe {
            let f: extern "system" fn(*mut c_void, u32, u32, u32) =
                std::mem::transmute(*vtable(ctx).add(41));
            f(ctx, x, y, z);
        }
    }

    unsafe fn ctx_copy_resource(ctx: *mut c_void, dst: *mut c_void, src: *mut c_void) {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut c_void, *mut c_void) =
                std::mem::transmute(*vtable(ctx).add(47));
            f(ctx, dst, src);
        }
    }

    unsafe fn ctx_update_subresource(
        ctx: *mut c_void,
        dst: *mut c_void,
        data: *const c_void,
        row_pitch: u32,
    ) {
        unsafe {
            let f: extern "system" fn(
                *mut c_void,
                *mut c_void,
                u32,
                *const c_void,
                *const c_void,
                u32,
                u32,
            ) = std::mem::transmute(*vtable(ctx).add(48));
            f(ctx, dst, 0, null(), data, row_pitch, 0);
        }
    }

    unsafe fn ctx_cs_set_srvs(ctx: *mut c_void, srvs: &[*mut c_void]) {
        unsafe {
            let f: extern "system" fn(*mut c_void, u32, u32, *const *mut c_void) =
                std::mem::transmute(*vtable(ctx).add(67));
            f(ctx, 0, srvs.len() as u32, srvs.as_ptr());
        }
    }

    unsafe fn ctx_cs_set_uavs(ctx: *mut c_void, uavs: &[*mut c_void]) {
        unsafe {
            let f: extern "system" fn(*mut c_void, u32, u32, *const *mut c_void, *const u32) =
                std::mem::transmute(*vtable(ctx).add(68));
            f(ctx, 0, uavs.len() as u32, uavs.as_ptr(), null());
        }
    }

    unsafe fn ctx_cs_set_shader(ctx: *mut c_void, cs: *mut c_void) {
        unsafe {
            let f: extern "system" fn(*mut c_void, *mut c_void, *const *mut c_void, u32) =
                std::mem::transmute(*vtable(ctx).add(69));
            f(ctx, cs, null(), 0);
        }
    }

    unsafe fn ctx_cs_set_cb(ctx: *mut c_void, cb: *mut c_void) {
        unsafe {
            let f: extern "system" fn(*mut c_void, u32, u32, *const *mut c_void) =
                std::mem::transmute(*vtable(ctx).add(71));
            f(ctx, 0, 1, &cb);
        }
    }

    struct TexPair {
        tex: *mut c_void,
        srv: *mut c_void,
        uav: *mut c_void,
    }

    impl TexPair {
        fn empty() -> Self {
            Self {
                tex: null_mut(),
                srv: null_mut(),
                uav: null_mut(),
            }
        }

        fn release(&mut self) {
            unsafe {
                com_release(self.uav);
                com_release(self.srv);
                com_release(self.tex);
            }
            self.uav = null_mut();
            self.srv = null_mut();
            self.tex = null_mut();
        }
    }

    unsafe fn create_gpu_tex_pair(dev: *mut c_void, w: u32, h: u32) -> Option<TexPair> {
        let desc = D3d11Texture2dDesc {
            width: w,
            height: h,
            mip_levels: 1,
            array_size: 1,
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            sample_desc: DxgiSampleDesc {
                count: 1,
                quality: 0,
            },
            usage: D3D11_USAGE_DEFAULT,
            bind_flags: D3D11_BIND_SHADER_RESOURCE | D3D11_BIND_UNORDERED_ACCESS,
            cpu_access_flags: 0,
            misc_flags: 0,
        };
        let tex = unsafe { dev_create_tex2d(dev, &desc, null()) };
        if tex.is_null() {
            return None;
        }
        let srv_desc = D3d11SrvDesc {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            view_dimension: D3D11_SRV_DIMENSION_TEXTURE2D,
            tex2d: D3d11Tex2dSrv {
                most_detailed_mip: 0,
                mip_levels: 1,
            },
            _pad: [0; 2],
        };
        let srv = unsafe { dev_create_srv(dev, tex, &srv_desc) };
        let uav_desc = D3d11UavDesc {
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            view_dimension: D3D11_UAV_DIMENSION_TEXTURE2D,
            tex2d: D3d11Tex2dUav { mip_slice: 0 },
            _pad: [0; 2],
        };
        let uav = unsafe { dev_create_uav(dev, tex, &uav_desc) };
        if srv.is_null() || uav.is_null() {
            unsafe {
                com_release(uav);
                com_release(srv);
                com_release(tex);
            }
            return None;
        }
        Some(TexPair { tex, srv, uav })
    }

    unsafe fn create_staging_tex(dev: *mut c_void, w: u32, h: u32) -> *mut c_void {
        let desc = D3d11Texture2dDesc {
            width: w,
            height: h,
            mip_levels: 1,
            array_size: 1,
            format: DXGI_FORMAT_B8G8R8A8_UNORM,
            sample_desc: DxgiSampleDesc {
                count: 1,
                quality: 0,
            },
            usage: D3D11_USAGE_STAGING,
            bind_flags: 0,
            cpu_access_flags: D3D11_CPU_ACCESS_READ,
            misc_flags: 0,
        };
        unsafe { dev_create_tex2d(dev, &desc, null()) }
    }

    struct PyramidSlot {
        w: usize,
        h: usize,
        level_count: usize,
        level_sigmas: [f32; MAX_PYRAMID_LEVELS],
        tmp: TexPair,
        levels: Vec<TexPair>,
        out_w: usize,
        out_h: usize,
        out_tex: TexPair,
        staging: *mut c_void,
    }

    impl PyramidSlot {
        fn empty() -> Self {
            Self {
                w: 0,
                h: 0,
                level_count: 0,
                level_sigmas: [0.0; MAX_PYRAMID_LEVELS],
                tmp: TexPair::empty(),
                levels: Vec::new(),
                out_w: 0,
                out_h: 0,
                out_tex: TexPair::empty(),
                staging: null_mut(),
            }
        }

        fn release_band(&mut self) {
            self.tmp.release();
            for l in &mut self.levels {
                l.release();
            }
            self.levels.clear();
            self.w = 0;
            self.h = 0;
            self.level_count = 0;
        }

        fn release_out(&mut self) {
            self.out_tex.release();
            unsafe {
                com_release(self.staging);
            }
            self.staging = null_mut();
            self.out_w = 0;
            self.out_h = 0;
        }

        fn release_all(&mut self) {
            self.release_band();
            self.release_out();
        }
    }

    const HLSL_BLUR_H: &str = r#"
cbuffer BlurParams : register(b0) {
    uint Width;
    uint Height;
    int Radius;
    uint Pad0;
    float Inv2Sigma2;
    float KeepBrightness;
    float2 Pad2;
};
Texture2D<float4> Src : register(t0);
RWTexture2D<float4> Dst : register(u0);

[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= Width || id.y >= Height) return;
    if (Radius <= 0) {
        Dst[id.xy] = float4(Src.Load(int3(id.x, id.y, 0)).rgb, 1.0);
        return;
    }
    float3 sum = float3(0.0, 0.0, 0.0);
    float wsum = 0.0;
    int maxX = (int)Width - 1;
    for (int k = -Radius; k <= Radius; ++k) {
        float w = exp(-(float)(k * k) * Inv2Sigma2);
        int sx = clamp((int)id.x + k, 0, maxX);
        sum += Src.Load(int3(sx, id.y, 0)).rgb * w;
        wsum += w;
    }
    Dst[id.xy] = float4(sum / max(wsum, 1e-6), 1.0);
}
"#;

    const HLSL_BLUR_V: &str = r#"
cbuffer BlurParams : register(b0) {
    uint Width;
    uint Height;
    int Radius;
    uint Pad0;
    float Inv2Sigma2;
    float KeepBrightness;
    float2 Pad2;
};
Texture2D<float4> Src : register(t0);
RWTexture2D<float4> Dst : register(u0);

[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= Width || id.y >= Height) return;
    if (Radius <= 0) {
        Dst[id.xy] = float4(Src.Load(int3(id.x, id.y, 0)).rgb * KeepBrightness, 1.0);
        return;
    }
    float3 sum = float3(0.0, 0.0, 0.0);
    float wsum = 0.0;
    int maxY = (int)Height - 1;
    for (int k = -Radius; k <= Radius; ++k) {
        float w = exp(-(float)(k * k) * Inv2Sigma2);
        int sy = clamp((int)id.y + k, 0, maxY);
        sum += Src.Load(int3(id.x, sy, 0)).rgb * w;
        wsum += w;
    }
    Dst[id.xy] = float4((sum / max(wsum, 1e-6)) * KeepBrightness, 1.0);
}
"#;

    const HLSL_PROGRESSIVE_STRIP: &str = r#"
cbuffer ProgParams : register(b0) {
    uint Width;
    uint OutH;
    uint YOffset;
    uint LevelCount;
    float MinSigma;
    float MaxSigma;
    float Curve;
    float FeatherRows;
    float TintR;
    float TintG;
    float TintB;
    float TintMaxA;
    uint EdgeTop;
    uint BandH;
    uint2 Pad0;
    float4 LevelSigmas0;
    float4 LevelSigmas1;
};
Texture2D<float4> L0 : register(t0);
Texture2D<float4> L1 : register(t1);
Texture2D<float4> L2 : register(t2);
Texture2D<float4> L3 : register(t3);
Texture2D<float4> L4 : register(t4);
Texture2D<float4> L5 : register(t5);
Texture2D<float4> L6 : register(t6);
RWTexture2D<float4> OutTex : register(u0);

float GetSigma(uint idx) {
    if (idx == 0) return LevelSigmas0.x;
    if (idx == 1) return LevelSigmas0.y;
    if (idx == 2) return LevelSigmas0.z;
    if (idx == 3) return LevelSigmas0.w;
    if (idx == 4) return LevelSigmas1.x;
    if (idx == 5) return LevelSigmas1.y;
    return LevelSigmas1.z;
}

float3 LoadLevel(uint idx, int x, int y) {
    if (idx == 0) return L0.Load(int3(x, y, 0)).rgb;
    if (idx == 1) return L1.Load(int3(x, y, 0)).rgb;
    if (idx == 2) return L2.Load(int3(x, y, 0)).rgb;
    if (idx == 3) return L3.Load(int3(x, y, 0)).rgb;
    if (idx == 4) return L4.Load(int3(x, y, 0)).rgb;
    if (idx == 5) return L5.Load(int3(x, y, 0)).rgb;
    return L6.Load(int3(x, y, 0)).rgb;
}

[numthreads(16, 16, 1)]
void main(uint3 id : SV_DispatchThreadID) {
    if (id.x >= Width || id.y >= OutH) return;
    float denom = (float)max(OutH - 1, 1);
    float t;
    float distSharp;
    if (EdgeTop != 0) {
        t = (OutH <= 1) ? 1.0 : (1.0 - ((float)id.y / denom));
        distSharp = (float)(OutH - 1 - id.y);
    } else {
        t = (OutH <= 1) ? 1.0 : ((float)id.y / denom);
        distSharp = (float)id.y;
    }

    float tc = pow(saturate(t), Curve);
    float targetSigma = MinSigma + (MaxSigma - MinSigma) * tc;

    uint lo = 0;
    uint lastIdx = (LevelCount > 0) ? (LevelCount - 1) : 0;
    [unroll]
    for (uint i = 0; i < 6; ++i) {
        if (i + 1 < LevelCount && GetSigma(i + 1) < targetSigma) {
            lo = i + 1;
        }
    }
    uint hi = min(lo + 1, lastIdx);
    float sLo = GetSigma(lo);
    float sHi = GetSigma(hi);
    float blend = (sHi - sLo > 1e-5) ? saturate((targetSigma - sLo) / (sHi - sLo)) : 0.0;

    int sy = clamp((int)(YOffset + id.y), 0, (int)max(BandH, 1) - 1);
    float3 cLo = LoadLevel(lo, (int)id.x, sy);
    float3 cHi = LoadLevel(hi, (int)id.x, sy);
    float3 rgb = lerp(cLo, cHi, blend);

    float tintA = TintMaxA * tc;
    float3 tint = float3(TintR, TintG, TintB);
    rgb = lerp(rgb, tint, tintA);

    float alphaNorm = 1.0;
    if (FeatherRows > 0.5) {
        float u = saturate(distSharp / FeatherRows);
        alphaNorm = u * u * (3.0 - 2.0 * u);
    }
    OutTex[id.xy] = float4(rgb, alphaNorm);
}
"#;

    unsafe fn compile_cs(dev: *mut c_void, hlsl: &str) -> *mut c_void {
        let mut code_blob: *mut c_void = null_mut();
        let mut err_blob: *mut c_void = null_mut();
        let hr = unsafe {
            D3DCompile(
                hlsl.as_ptr() as *const c_void,
                hlsl.len(),
                b"blur.hlsl\0".as_ptr(),
                null(),
                null(),
                b"main\0".as_ptr(),
                b"cs_5_0\0".as_ptr(),
                D3DCOMPILE_OPTIMIZATION_LEVEL3,
                0,
                &mut code_blob,
                &mut err_blob,
            )
        };
        if !err_blob.is_null() {
            unsafe {
                com_release(err_blob);
            }
        }
        if hr < 0 || code_blob.is_null() {
            if !code_blob.is_null() {
                unsafe {
                    com_release(code_blob);
                }
            }
            return null_mut();
        }
        let cs = unsafe { dev_create_cs(dev, blob_ptr(code_blob), blob_len(code_blob)) };
        unsafe {
            com_release(code_blob);
        }
        cs
    }

    pub(super) struct GpuBlurEngine {
        dev: *mut c_void,
        ctx: *mut c_void,
        cs_blur_h: *mut c_void,
        cs_blur_v: *mut c_void,
        cs_prog: *mut c_void,
        cb_blur: *mut c_void,
        cb_prog: *mut c_void,
        scratch: PyramidSlot,
        rolling: [PyramidSlot; ROLLING_SLOTS],
    }

    // All access is guarded by `Mutex<GpuBlurEngine>`.
    unsafe impl Send for GpuBlurEngine {}

    impl Drop for GpuBlurEngine {
        fn drop(&mut self) {
            self.scratch.release_all();
            for s in &mut self.rolling {
                s.release_all();
            }
            unsafe {
                com_release(self.cb_prog);
                com_release(self.cb_blur);
                com_release(self.cs_prog);
                com_release(self.cs_blur_v);
                com_release(self.cs_blur_h);
                com_release(self.ctx);
                com_release(self.dev);
            }
        }
    }

    impl GpuBlurEngine {
        fn try_new() -> Option<Self> {
            let levels = [D3D_FEATURE_LEVEL_11_0];
            let mut dev: *mut c_void = null_mut();
            let mut ctx: *mut c_void = null_mut();
            let mut got_level = 0u32;
            let hr = unsafe {
                D3D11CreateDevice(
                    null_mut(),
                    D3D_DRIVER_TYPE_HARDWARE,
                    null_mut(),
                    0,
                    levels.as_ptr(),
                    levels.len() as u32,
                    D3D11_SDK_VERSION,
                    &mut dev,
                    &mut got_level,
                    &mut ctx,
                )
            };
            if hr < 0 || dev.is_null() || ctx.is_null() {
                unsafe {
                    com_release(ctx);
                    com_release(dev);
                }
                return None;
            }

            let cs_blur_h = unsafe { compile_cs(dev, HLSL_BLUR_H) };
            let cs_blur_v = unsafe { compile_cs(dev, HLSL_BLUR_V) };
            let cs_prog = unsafe { compile_cs(dev, HLSL_PROGRESSIVE_STRIP) };
            let cb_blur = unsafe {
                dev_create_buffer(
                    dev,
                    &D3d11BufferDesc {
                        byte_width: std::mem::size_of::<BlurParams>() as u32,
                        usage: D3D11_USAGE_DYNAMIC,
                        bind_flags: D3D11_BIND_CONSTANT_BUFFER,
                        cpu_access_flags: D3D11_CPU_ACCESS_WRITE,
                        misc_flags: 0,
                        structure_byte_stride: 0,
                    },
                    null(),
                )
            };
            let cb_prog = unsafe {
                dev_create_buffer(
                    dev,
                    &D3d11BufferDesc {
                        byte_width: std::mem::size_of::<ProgressiveParams>() as u32,
                        usage: D3D11_USAGE_DYNAMIC,
                        bind_flags: D3D11_BIND_CONSTANT_BUFFER,
                        cpu_access_flags: D3D11_CPU_ACCESS_WRITE,
                        misc_flags: 0,
                        structure_byte_stride: 0,
                    },
                    null(),
                )
            };

            if cs_blur_h.is_null()
                || cs_blur_v.is_null()
                || cs_prog.is_null()
                || cb_blur.is_null()
                || cb_prog.is_null()
            {
                unsafe {
                    com_release(cb_prog);
                    com_release(cb_blur);
                    com_release(cs_prog);
                    com_release(cs_blur_v);
                    com_release(cs_blur_h);
                    com_release(ctx);
                    com_release(dev);
                }
                return None;
            }

            Some(Self {
                dev,
                ctx,
                cs_blur_h,
                cs_blur_v,
                cs_prog,
                cb_blur,
                cb_prog,
                scratch: PyramidSlot::empty(),
                rolling: [
                    PyramidSlot::empty(),
                    PyramidSlot::empty(),
                    PyramidSlot::empty(),
                ],
            })
        }

        fn ensure_slot_band(
            dev: *mut c_void,
            slot: &mut PyramidSlot,
            w: usize,
            h: usize,
            level_count: usize,
        ) -> bool {
            if slot.w == w && slot.h == h && slot.levels.len() >= level_count && !slot.tmp.tex.is_null()
            {
                slot.level_count = level_count;
                return true;
            }
            slot.release_band();
            let Some(tmp) = (unsafe { create_gpu_tex_pair(dev, w as u32, h as u32) }) else {
                return false;
            };
            slot.tmp = tmp;
            slot.levels.reserve(level_count);
            for _ in 0..level_count {
                let Some(pair) = (unsafe { create_gpu_tex_pair(dev, w as u32, h as u32) }) else {
                    slot.release_band();
                    return false;
                };
                slot.levels.push(pair);
            }
            slot.w = w;
            slot.h = h;
            slot.level_count = level_count;
            true
        }

        fn ensure_slot_out(
            dev: *mut c_void,
            slot: &mut PyramidSlot,
            out_w: usize,
            out_h: usize,
        ) -> bool {
            if slot.out_w == out_w
                && slot.out_h == out_h
                && !slot.out_tex.tex.is_null()
                && !slot.staging.is_null()
            {
                return true;
            }
            slot.release_out();
            let Some(out_tex) = (unsafe { create_gpu_tex_pair(dev, out_w as u32, out_h as u32) })
            else {
                return false;
            };
            let staging = unsafe { create_staging_tex(dev, out_w as u32, out_h as u32) };
            if staging.is_null() {
                let mut o = out_tex;
                o.release();
                return false;
            }
            slot.out_tex = out_tex;
            slot.staging = staging;
            slot.out_w = out_w;
            slot.out_h = out_h;
            true
        }

        fn upload_cb<T: Copy>(&self, cb: *mut c_void, val: &T) -> bool {
            let Some(mapped) = (unsafe { ctx_map(self.ctx, cb, 0, D3D11_MAP_WRITE_DISCARD) })
            else {
                return false;
            };
            unsafe {
                std::ptr::copy_nonoverlapping(val as *const T, mapped.p_data as *mut T, 1);
                ctx_unmap(self.ctx, cb, 0);
            }
            true
        }

        fn dispatch_blur_pair(
            &self,
            src_srv: *mut c_void,
            tmp: &TexPair,
            dst: &TexPair,
            w: usize,
            h: usize,
            sigma: f32,
            keep_brightness: f32,
        ) -> bool {
            let radius = if sigma < 0.25 {
                0i32
            } else {
                (sigma * 2.5).ceil().clamp(1.0, 40.0) as i32
            };
            let inv_2sigma2 = if sigma > 1e-4 {
                1.0 / (2.0 * sigma * sigma)
            } else {
                0.0
            };
            let params = BlurParams {
                width: w as u32,
                height: h as u32,
                radius,
                _pad: 0,
                inv_2sigma2,
                keep_brightness,
                _pad2: [0.0; 2],
            };
            if !self.upload_cb(self.cb_blur, &params) {
                return false;
            }
            let gx = (w as u32).div_ceil(16);
            let gy = (h as u32).div_ceil(16);
            let null_srv = [null_mut(); 1];
            let null_uav = [null_mut(); 1];
            unsafe {
                ctx_cs_set_cb(self.ctx, self.cb_blur);

                // Horizontal pass: src -> tmp
                ctx_cs_set_shader(self.ctx, self.cs_blur_h);
                ctx_cs_set_srvs(self.ctx, &[src_srv]);
                ctx_cs_set_uavs(self.ctx, &[tmp.uav]);
                ctx_dispatch(self.ctx, gx, gy, 1);
                ctx_cs_set_uavs(self.ctx, &null_uav);
                ctx_cs_set_srvs(self.ctx, &null_srv);

                // Vertical pass: tmp -> dst
                ctx_cs_set_shader(self.ctx, self.cs_blur_v);
                ctx_cs_set_srvs(self.ctx, &[tmp.srv]);
                ctx_cs_set_uavs(self.ctx, &[dst.uav]);
                ctx_dispatch(self.ctx, gx, gy, 1);
                ctx_cs_set_uavs(self.ctx, &null_uav);
                ctx_cs_set_srvs(self.ctx, &null_srv);
            }
            true
        }

        fn readback_tex(&self, src_tex: *mut c_void, staging: *mut c_void, w: usize, h: usize) -> Option<Vec<u8>> {
            unsafe {
                ctx_copy_resource(self.ctx, staging, src_tex);
            }
            let mapped = unsafe { ctx_map(self.ctx, staging, 0, D3D11_MAP_READ)? };
            let row_bytes = w * 4;
            let mut out = vec![0u8; row_bytes * h];
            unsafe {
                let src_base = mapped.p_data as *const u8;
                let pitch = mapped.row_pitch as usize;
                for y in 0..h {
                    let s = src_base.add(y * pitch);
                    let d = out.as_mut_ptr().add(y * row_bytes);
                    std::ptr::copy_nonoverlapping(s, d, row_bytes);
                }
                ctx_unmap(self.ctx, staging, 0);
            }
            Some(out)
        }

        pub(super) fn gaussian_blur_bgra(
            &mut self,
            src_bgra: &[u8],
            w: usize,
            h: usize,
            sigma: f32,
            keep_brightness: f32,
        ) -> Option<Vec<u8>> {
            if w == 0 || h == 0 || src_bgra.len() < w * h * 4 {
                return None;
            }
            if !Self::ensure_slot_band(self.dev, &mut self.scratch, w, h, 2) {
                return None;
            }
            if !Self::ensure_slot_out(self.dev, &mut self.scratch, w, h) {
                return None;
            }
            unsafe {
                ctx_update_subresource(
                    self.ctx,
                    self.scratch.levels[0].tex,
                    src_bgra.as_ptr() as *const c_void,
                    (w * 4) as u32,
                );
            }
            if !self.dispatch_blur_pair(
                self.scratch.levels[0].srv,
                &self.scratch.tmp,
                &self.scratch.levels[1],
                w,
                h,
                sigma,
                keep_brightness,
            ) {
                return None;
            }
            self.readback_tex(self.scratch.levels[1].tex, self.scratch.staging, w, h)
        }

        fn build_pyramid_in_slot(
            &self,
            slot: &mut PyramidSlot,
            src_bgra: &[u8],
            w: usize,
            h: usize,
            config: &ProgressiveBlurConfig,
        ) -> bool {
            let ds = config.downsample.max(1) as f32;
            let min_sigma = config.min_sigma.max(0.0) / ds;
            let max_sigma = config.max_sigma.max(config.min_sigma) / ds;
            let level_count = config.pyramid_levels.clamp(2, MAX_PYRAMID_LEVELS);
            let curve = config.curve_exponent.clamp(0.25, 6.0);

            if !Self::ensure_slot_band(self.dev, slot, w, h, level_count) {
                return false;
            }

            // Upload source pixels once into level 0 (or tmp when level 0 needs blurring).
            unsafe {
                ctx_update_subresource(
                    self.ctx,
                    slot.levels[0].tex,
                    src_bgra.as_ptr() as *const c_void,
                    (w * 4) as u32,
                );
            }

            slot.level_sigmas = [0.0; MAX_PYRAMID_LEVELS];
            for idx in 0..level_count {
                let u = (idx as f32) / ((level_count - 1) as f32);
                let target_sigma = min_sigma + (max_sigma - min_sigma) * u.powf(curve);
                slot.level_sigmas[idx] = target_sigma;
                if idx == 0 {
                    if target_sigma >= 0.25 {
                        // Blur level 0 in-place via tmp -> level 1 -> copy back to level 0
                        if !self.dispatch_blur_pair(
                            slot.levels[0].srv,
                            &slot.tmp,
                            &slot.levels[1],
                            w,
                            h,
                            target_sigma,
                            1.0,
                        ) {
                            return false;
                        }
                        unsafe {
                            ctx_copy_resource(self.ctx, slot.levels[0].tex, slot.levels[1].tex);
                        }
                    }
                } else {
                    let prev_sigma = slot.level_sigmas[idx - 1];
                    let delta_sigma = (target_sigma * target_sigma - prev_sigma * prev_sigma)
                        .max(0.0)
                        .sqrt();
                    if delta_sigma >= 0.25 {
                        if !self.dispatch_blur_pair(
                            slot.levels[idx - 1].srv,
                            &slot.tmp,
                            &slot.levels[idx],
                            w,
                            h,
                            delta_sigma,
                            1.0,
                        ) {
                            return false;
                        }
                    } else {
                        unsafe {
                            ctx_copy_resource(self.ctx, slot.levels[idx].tex, slot.levels[idx - 1].tex);
                        }
                    }
                }
            }
            true
        }

        fn slice_from_slot(
            &self,
            slot: &mut PyramidSlot,
            y_offset: usize,
            out_h: usize,
            config: &ProgressiveBlurConfig,
        ) -> Option<Vec<u8>> {
            if slot.w == 0 || slot.h == 0 || out_h == 0 || slot.level_count < 2 {
                return None;
            }
            let w = slot.w;
            if !Self::ensure_slot_out(self.dev, slot, w, out_h) {
                return None;
            }
            let ds = config.downsample.max(1) as f32;
            let min_sigma = config.min_sigma.max(0.0) / ds;
            let max_sigma = config.max_sigma.max(config.min_sigma) / ds;
            let curve = config.curve_exponent.clamp(0.25, 6.0);
            let feather_rows = config.edge_feather_px.max(0.0) / ds;
            let tint_r = ((config.tint_rgb >> 16) & 0xff) as f32 / 255.0;
            let tint_g = ((config.tint_rgb >> 8) & 0xff) as f32 / 255.0;
            let tint_b = (config.tint_rgb & 0xff) as f32 / 255.0;
            let tint_max_a = config.tint_opacity.clamp(0.0, 1.0);

            let params = ProgressiveParams {
                width: w as u32,
                out_h: out_h as u32,
                y_offset: y_offset as u32,
                level_count: slot.level_count as u32,
                min_sigma,
                max_sigma,
                curve,
                feather_rows,
                tint_r,
                tint_g,
                tint_b,
                tint_max_a,
                edge_top: if config.edge == BlurEdge::Top { 1 } else { 0 },
                band_h: slot.h as u32,
                _pad: [0; 2],
                level_sigmas_0: [
                    slot.level_sigmas[0],
                    slot.level_sigmas[1],
                    slot.level_sigmas[2],
                    slot.level_sigmas[3],
                ],
                level_sigmas_1: [
                    slot.level_sigmas[4],
                    slot.level_sigmas[5],
                    slot.level_sigmas[6],
                    0.0,
                ],
            };
            if !self.upload_cb(self.cb_prog, &params) {
                return None;
            }

            let mut srvs = [null_mut(); MAX_PYRAMID_LEVELS];
            for i in 0..MAX_PYRAMID_LEVELS {
                let idx = i.min(slot.level_count - 1);
                srvs[i] = slot.levels[idx].srv;
            }
            let null_srvs = [null_mut(); MAX_PYRAMID_LEVELS];
            let null_uav = [null_mut(); 1];
            let gx = (w as u32).div_ceil(16);
            let gy = (out_h as u32).div_ceil(16);
            unsafe {
                ctx_cs_set_cb(self.ctx, self.cb_prog);
                ctx_cs_set_shader(self.ctx, self.cs_prog);
                ctx_cs_set_srvs(self.ctx, &srvs);
                ctx_cs_set_uavs(self.ctx, &[slot.out_tex.uav]);
                ctx_dispatch(self.ctx, gx, gy, 1);
                ctx_cs_set_uavs(self.ctx, &null_uav);
                ctx_cs_set_srvs(self.ctx, &null_srvs);
            }
            self.readback_tex(slot.out_tex.tex, slot.staging, w, out_h)
        }

        pub(super) fn progressive_blur_strip(
            &mut self,
            src_bgra: &[u8],
            w: usize,
            full_h: usize,
            pad_rows: usize,
            out_h: usize,
            config: &ProgressiveBlurConfig,
        ) -> Option<Vec<u8>> {
            if w == 0 || out_h == 0 || full_h < pad_rows + out_h || src_bgra.len() < w * full_h * 4 {
                return None;
            }
            let mut slot = std::mem::replace(&mut self.scratch, PyramidSlot::empty());
            let built = self.build_pyramid_in_slot(&mut slot, src_bgra, w, full_h, config);
            let res = if built {
                self.slice_from_slot(&mut slot, pad_rows, out_h, config)
            } else {
                None
            };
            self.scratch = slot;
            res
        }

        pub(super) fn build_rolling_pyramid(
            &mut self,
            slot_id: u8,
            src_bgra: &[u8],
            w: usize,
            band_h: usize,
            config: &ProgressiveBlurConfig,
        ) -> bool {
            let idx = (slot_id as usize).min(ROLLING_SLOTS - 1);
            if w == 0 || band_h == 0 || src_bgra.len() < w * band_h * 4 {
                return false;
            }
            let mut slot = std::mem::replace(&mut self.rolling[idx], PyramidSlot::empty());
            let ok = self.build_pyramid_in_slot(&mut slot, src_bgra, w, band_h, config);
            self.rolling[idx] = slot;
            ok
        }

        pub(super) fn slice_rolling_progressive_strip(
            &mut self,
            slot_id: u8,
            y_offset: usize,
            out_h: usize,
            config: &ProgressiveBlurConfig,
        ) -> Option<Vec<u8>> {
            let idx = (slot_id as usize).min(ROLLING_SLOTS - 1);
            let mut slot = std::mem::replace(&mut self.rolling[idx], PyramidSlot::empty());
            let res = self.slice_from_slot(&mut slot, y_offset, out_h, config);
            self.rolling[idx] = slot;
            res
        }
    }

    static ENGINE: OnceLock<Option<Mutex<GpuBlurEngine>>> = OnceLock::new();

    pub(super) fn with_engine<R>(f: impl FnOnce(&mut GpuBlurEngine) -> R) -> Option<R> {
        let lock = ENGINE
            .get_or_init(|| GpuBlurEngine::try_new().map(Mutex::new))
            .as_ref()?;
        let mut guard = lock.lock().ok()?;
        Some(f(&mut guard))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::render::blur::BlurEdge;

    #[test]
    fn gpu_progressive_blur_feathers_and_preserves_constant_color() {
        if !gpu_available() {
            return;
        }
        let (w, out_h, pad) = (128, 96, 20);
        let full_h = out_h + pad * 2;
        let mut solid = vec![0u8; w * full_h * 4];
        for px in solid.chunks_exact_mut(4) {
            px[0] = 120;
            px[1] = 140;
            px[2] = 160;
            px[3] = 255;
        }
        let cfg = ProgressiveBlurConfig {
            enabled: true,
            height_px: out_h as f32,
            min_sigma: 0.2,
            max_sigma: 10.0,
            curve_exponent: 1.5,
            box_passes: 3,
            pyramid_levels: 5,
            downsample: 1,
            edge_feather_px: 20.0,
            tint_rgb: 0x000000,
            tint_opacity: 0.0,
            edge: BlurEdge::Bottom,
        };
        let out = gpu_progressive_blur_strip(&solid, w, full_h, pad, out_h, &cfg)
            .expect("gpu strip result");
        assert_eq!(out.len(), w * out_h * 4);
        assert_eq!(out[3], 0, "top edge should feather to alpha 0");
        assert_eq!(out[(out_h - 1) * w * 4 + 3], 255, "bottom edge should be opaque");
        let mid = ((out_h / 2) * w + w / 2) * 4;
        assert!((out[mid] as i32 - 120).abs() <= 2);
        assert!((out[mid + 1] as i32 - 140).abs() <= 2);
        assert!((out[mid + 2] as i32 - 160).abs() <= 2);
    }

    #[test]
    #[ignore]
    fn benchmark_gpu_editor_blur() {
        assert!(gpu_available(), "D3D11 hardware GPU blur engine unavailable");
        let (w, out_h, pad) = (860usize, 206usize, 40usize);
        let band_h = out_h * 3 + pad * 2;
        let mut buf = vec![0u8; w * band_h * 4];
        for y in 0..band_h {
            for x in 0..w {
                let i = (y * w + x) * 4;
                if y % 22 < 12 && x % 9 < 6 {
                    buf[i] = 200;
                    buf[i + 1] = 210;
                    buf[i + 2] = 230;
                }
                buf[i + 3] = 255;
            }
        }
        let cfg = ProgressiveBlurConfig {
            enabled: true,
            height_px: out_h as f32,
            min_sigma: 0.15,
            max_sigma: 16.0,
            curve_exponent: 1.85,
            box_passes: 3,
            pyramid_levels: 7,
            downsample: 1,
            edge_feather_px: 24.0,
            tint_rgb: 0x000000,
            tint_opacity: 0.12,
            edge: BlurEdge::Bottom,
        };

        let t0 = std::time::Instant::now();
        assert!(gpu_build_rolling_pyramid(0, &buf, w, band_h, &cfg));
        let build_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let t1 = std::time::Instant::now();
        let iters = 60;
        for i in 0..iters {
            let y_off = pad + (i * 3) % (out_h * 2);
            let res = gpu_slice_rolling_progressive_strip(0, y_off, out_h, &cfg);
            assert!(res.is_some());
        }
        let slice_avg_ms = (t1.elapsed().as_secs_f64() * 1000.0) / iters as f64;
        println!(
            "GPU rolling pyramid build ({w}x{band_h}, 7 levels): {build_ms:.2} ms | avg VRAM slice ({w}x{out_h}): {slice_avg_ms:.3} ms"
        );
    }
}
