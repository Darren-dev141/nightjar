//! Linux-only GPU and mock-session tests for the native VA-API decoder (`native_decode/vaapi_decode.rs`).

use super::*;

/// Regression (NUC): render-node enumeration must find `renderD128` — DRM render
/// minors start at 128, and the old `renderD0..64` existence scan returned an
/// empty list on a host whose only node is `renderD128`.
#[test]
fn render_node_paths_in_finds_renderd128_and_skips_other_nodes() {
    let dir = std::env::temp_dir().join(format!("nightjar-vaapi-nodes-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("temp dir");
    for name in [
        "renderD129",
        "card0",
        "renderD128",
        "renderDx",
        "controlD64",
    ] {
        std::fs::write(dir.join(name), []).expect("node file");
    }
    let paths = super::linux::render_node_paths_in(&dir);
    let expected: Vec<String> = ["renderD128", "renderD129"]
        .iter()
        .map(|name| dir.join(name).to_string_lossy().into_owned())
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(paths, expected);
}

/// Regression (NUC, Intel iHD): the session's render-node fd must be
/// opened read+write (`O_RDWR`, as in the proven plain-C reproducer) —
/// the previous `File::open` read-only fd let display creation,
/// initialization and surface creation succeed but made
/// `vaCreateContext` return 0x2. No device is touched: a temp file
/// stands in for the node and the live fd's access mode is read back
/// with `F_GETFL`.
#[test]
fn session_render_node_fd_is_read_write() {
    use std::os::unix::io::AsRawFd;
    let path = std::env::temp_dir().join(format!("nightjar-vaapi-fdmode-{}", std::process::id()));
    let path = path.to_string_lossy().into_owned();
    std::fs::write(&path, []).expect("temp node file");
    let file = super::linux::open_render_node(&path).expect("session-mode open");
    // SAFETY: `file` is a live fd we own; `flags` outlives the call.
    let flags = unsafe { libc::fcntl(file.as_raw_fd(), libc::F_GETFL) };
    let _ = std::fs::remove_file(&path);
    assert_ne!(flags, -1, "F_GETFL on the opened fd");
    assert_eq!(
        flags & libc::O_ACCMODE,
        libc::O_RDWR,
        "session open must be read+write (O_RDWR), not File::open's read-only"
    );
}

/// Regression (NUC, Debian libva 2.22): `vaGetDisplayDRM` must resolve
/// from `libva-drm.so.2` (core `libva.so.2` does not export it there —
/// the probe failed with "undefined symbol: vaGetDisplayDRM" while
/// enumerating `renderD128` fine). No device is touched. Skips (like
/// the GPU test below) on a host with no libva at all; when neither
/// library provides the symbol, the error must name both homes and the
/// symbol so the probe's per-node refusal line is diagnosable, while a
/// merged build that exports it from core resolves via the fallback.
#[test]
fn get_display_drm_resolves_from_libva_drm_or_names_both_homes() {
    // SAFETY: Loading runs the system libva's initializers; `core` stays loaded for the test.
    let core = match unsafe { libloading::Library::new(super::VA_CORE_LIBRARY) } {
        Ok(library) => library,
        Err(error) => {
            eprintln!("skipped: cannot load {}: {error}", super::VA_CORE_LIBRARY);
            return;
        }
    };
    // SAFETY: Loading runs libva-drm's initializers; `drm` stays loaded for the test.
    let (drm, drm_load_error) = match unsafe { libloading::Library::new(super::VA_DRM_LIBRARY) } {
        Ok(library) => (Some(library), None),
        Err(error) => (
            None,
            Some(format!("cannot load {}: {error}", super::VA_DRM_LIBRARY)),
        ),
    };
    if let Err(error) =
        super::linux::resolve_get_display_drm(&core, drm.as_ref(), drm_load_error.as_deref())
    {
        assert!(error.contains(super::VA_DRM_LIBRARY), "{error}");
        assert!(error.contains(super::VA_CORE_LIBRARY), "{error}");
        assert!(error.contains("vaGetDisplayDRM"), "{error}");
    }
}

/// Regression: `Picture::VaapiVideo`'s lease is boxed (clippy's
/// large-enum-variant on the inline lease), so a picture stays
/// smaller than the lease itself.
#[test]
fn vaapi_picture_lease_is_boxed() {
    use crate::native_decode::vaapi_decode::OutputLease;
    assert!(
        std::mem::size_of::<crate::media::Picture>() < std::mem::size_of::<OutputLease>(),
        "VaapiVideo must box its lease"
    );
}

/// The `width` x `height` picture in `lease` as tight NV12, read back through libva.
pub(crate) fn read_nv12(lease: &OutputLease, width: usize, height: usize) -> Vec<u8> {
    use std::ffi::{c_int, c_uint, c_void};

    #[repr(C)]
    #[derive(Default)]
    struct ImageFormat {
        fourcc: u32,
        byte_order: u32,
        bits_per_pixel: u32,
        depth: u32,
        masks: [u32; 4],
        reserved: [u32; 4],
    }
    #[repr(C)]
    #[derive(Default)]
    struct Image {
        id: u32,
        format: ImageFormat,
        buffer: u32,
        width: u16,
        height: u16,
        data_size: u32,
        num_planes: u32,
        pitches: [u32; 3],
        offsets: [u32; 3],
        num_palette_entries: i32,
        entry_bytes: i32,
        component_order: [i8; 4],
        reserved: [u32; 4],
    }
    assert_eq!(std::mem::size_of::<Image>(), 120, "VAImage");
    type Display = *mut c_void;
    type CreateImage =
        unsafe extern "C" fn(Display, *mut ImageFormat, c_int, c_int, *mut Image) -> c_int;
    type GetImage = unsafe extern "C" fn(Display, u32, c_int, c_int, c_uint, c_uint, u32) -> c_int;
    type MapBuffer = unsafe extern "C" fn(Display, u32, *mut *mut c_void) -> c_int;
    type WithId = unsafe extern "C" fn(Display, u32) -> c_int;

    let display = lease.display();
    let (coded_width, coded_height) = lease.coded_size();
    assert!(width <= coded_width as usize && height <= coded_height as usize);
    // SAFETY: the signatures and layouts are `va.h`'s, the display and surface are live while
    // `lease` is, and the image's buffer stays mapped until the copy is done.
    unsafe {
        let va = libloading::Library::new(super::VA_CORE_LIBRARY).unwrap();
        let mut format = ImageFormat {
            fourcc: VA_FOURCC_NV12,
            byte_order: 1,
            bits_per_pixel: 12,
            ..ImageFormat::default()
        };
        let mut image = Image::default();
        let create = va.get::<CreateImage>(b"vaCreateImage\0").unwrap();
        let (image_width, image_height) = (coded_width as c_int, coded_height as c_int);
        assert_eq!(
            create(display, &mut format, image_width, image_height, &mut image),
            0
        );
        let get = va.get::<GetImage>(b"vaGetImage\0").unwrap();
        assert_eq!(
            get(
                display,
                lease.surface(),
                0,
                0,
                coded_width,
                coded_height,
                image.id
            ),
            0
        );
        let mut mapped = std::ptr::null_mut();
        let map = va.get::<MapBuffer>(b"vaMapBuffer\0").unwrap();
        assert_eq!(map(display, image.buffer, &mut mapped), 0);
        let mut nv12 = Vec::with_capacity(width * height * 3 / 2);
        for (plane, rows) in [(0, height), (1, height / 2)] {
            for row in 0..rows {
                let start = image.offsets[plane] as usize + row * image.pitches[plane] as usize;
                assert!(start + width <= image.data_size as usize);
                let row = mapped.cast::<u8>().add(start);
                nv12.extend_from_slice(std::slice::from_raw_parts(row, width));
            }
        }
        let unmap = va.get::<WithId>(b"vaUnmapBuffer\0").unwrap();
        assert_eq!(unmap(display, image.buffer), 0);
        let destroy = va.get::<WithId>(b"vaDestroyImage\0").unwrap();
        assert_eq!(destroy(display, image.id), 0);
        nv12
    }
}

mod mock_va {
    use super::super::linux::VaVtable;
    use super::*;
    use std::cell::RefCell;
    use std::ffi::{c_char, c_int, c_uint, c_void};

    #[derive(Default)]
    pub struct MockState {
        pub fail_query_surface_attribs: bool,
        pub fail_create_surfaces: bool,
        pub fail_create_context_on_call: usize,
        pub fail_render_picture: bool,
        pub create_config_calls: usize,
        pub destroy_config_ids: Vec<u32>,
        pub create_surfaces_calls: usize,
        pub destroy_surfaces_calls: Vec<Vec<u32>>,
        pub create_context_calls: usize,
        pub destroy_context_ids: Vec<u32>,
        pub destroy_buffer_ids: Vec<u32>,
        pub rendered: Vec<Vec<u32>>,
        pub begin_picture_calls: usize,
        pub end_picture_calls: usize,
        pub terminate_calls: usize,
        pub slice_data_ptrs: Vec<usize>,
        /// Buffer type and element count.
        pub created_buffers: Vec<(u32, u32)>,
        pub events: Vec<&'static str>,
        next_id: u32,
    }

    thread_local! {
        static STATE: RefCell<MockState> = RefCell::new(MockState::default());
    }

    pub fn reset(configure: impl FnOnce(&mut MockState)) {
        STATE.with(|cell| {
            let mut s = MockState::default();
            configure(&mut s);
            *cell.borrow_mut() = s;
        });
    }

    pub fn snapshot() -> MockState {
        STATE.with(|cell| {
            let s = cell.borrow();
            MockState {
                fail_query_surface_attribs: s.fail_query_surface_attribs,
                fail_create_surfaces: s.fail_create_surfaces,
                fail_create_context_on_call: s.fail_create_context_on_call,
                fail_render_picture: s.fail_render_picture,
                create_config_calls: s.create_config_calls,
                destroy_config_ids: s.destroy_config_ids.clone(),
                create_surfaces_calls: s.create_surfaces_calls,
                destroy_surfaces_calls: s.destroy_surfaces_calls.clone(),
                create_context_calls: s.create_context_calls,
                destroy_context_ids: s.destroy_context_ids.clone(),
                destroy_buffer_ids: s.destroy_buffer_ids.clone(),
                rendered: s.rendered.clone(),
                begin_picture_calls: s.begin_picture_calls,
                end_picture_calls: s.end_picture_calls,
                terminate_calls: s.terminate_calls,
                slice_data_ptrs: s.slice_data_ptrs.clone(),
                created_buffers: s.created_buffers.clone(),
                events: s.events.clone(),
                next_id: s.next_id,
            }
        })
    }

    fn next_id() -> u32 {
        STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            s.next_id += 1;
            s.next_id
        })
    }

    unsafe extern "C" fn get_display_drm(_fd: c_int) -> *mut c_void {
        std::ptr::dangling_mut::<c_void>()
    }

    unsafe extern "C" fn initialize(
        _display: *mut c_void,
        major: *mut c_int,
        minor: *mut c_int,
    ) -> c_int {
        unsafe {
            *major = 1;
            *minor = 22;
        }
        0
    }

    unsafe extern "C" fn terminate(_display: *mut c_void) -> c_int {
        STATE.with(|cell| cell.borrow_mut().terminate_calls += 1);
        0
    }

    unsafe extern "C" fn query_vendor_string(_display: *mut c_void) -> *const c_char {
        c"mock-vaapi".as_ptr()
    }

    unsafe extern "C" fn query_config_profiles(
        _display: *mut c_void,
        profiles: *mut c_int,
        num: *mut c_int,
    ) -> c_int {
        unsafe {
            *profiles.add(0) = VA_PROFILE_H264_HIGH;
            *profiles.add(1) = VA_PROFILE_HEVC_MAIN;
            *profiles.add(2) = VA_PROFILE_AV1_PROFILE0;
            *num = 3;
        }
        0
    }

    unsafe extern "C" fn query_config_entrypoints(
        _display: *mut c_void,
        _profile: c_int,
        entrypoints: *mut c_int,
        num: *mut c_int,
    ) -> c_int {
        unsafe {
            *entrypoints.add(0) = VA_ENTRYPOINT_VLD;
            *num = 1;
        }
        0
    }

    unsafe extern "C" fn get_config_attributes(
        _display: *mut c_void,
        _profile: c_int,
        _entrypoint: c_int,
        attribs: *mut VaConfigAttrib,
        num: c_int,
    ) -> c_int {
        for i in 0..num.max(0) as usize {
            unsafe {
                let a = &mut *attribs.add(i);
                match a.attrib_type {
                    VA_CONFIG_ATTRIB_RT_FORMAT => a.value = VA_RT_FORMAT_YUV420,
                    VA_CONFIG_ATTRIB_MAX_PICTURE_WIDTH => a.value = 4096,
                    VA_CONFIG_ATTRIB_MAX_PICTURE_HEIGHT => a.value = 4096,
                    _ => {}
                }
            }
        }
        0
    }

    unsafe extern "C" fn query_surface_attributes(
        _display: *mut c_void,
        _config: u32,
        attribs: *mut VaSurfaceAttrib,
        num: *mut c_uint,
    ) -> c_int {
        let fail = STATE.with(|cell| cell.borrow().fail_query_surface_attribs);
        if fail {
            return -1;
        }
        unsafe {
            *attribs.add(0) = VaSurfaceAttrib {
                attrib_type: VA_SURFACE_ATTRIB_MEMORY_TYPE,
                flags: VA_SURFACE_ATTRIB_SETTABLE,
                value: VaGenericValue::integer(VA_SURFACE_ATTRIB_MEM_TYPE_DRM_PRIME_2 as i32),
            };
            *num = 1;
        }
        0
    }

    unsafe extern "C" fn create_config(
        _display: *mut c_void,
        _profile: c_int,
        _entrypoint: c_int,
        _attribs: *mut VaConfigAttrib,
        _num: c_int,
        config: *mut u32,
    ) -> c_int {
        let id = next_id();
        STATE.with(|cell| cell.borrow_mut().create_config_calls += 1);
        unsafe { *config = id };
        0
    }

    unsafe extern "C" fn destroy_config(_display: *mut c_void, config: u32) -> c_int {
        STATE.with(|cell| cell.borrow_mut().destroy_config_ids.push(config));
        0
    }

    unsafe extern "C" fn create_surfaces(
        _display: *mut c_void,
        _format: c_uint,
        _w: c_uint,
        _h: c_uint,
        surfaces: *mut u32,
        count: c_uint,
        _attribs: *mut VaSurfaceAttrib,
        _num_attribs: c_uint,
    ) -> c_int {
        let fail = STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            s.create_surfaces_calls += 1;
            s.fail_create_surfaces
        });
        if fail {
            return -2;
        }
        for i in 0..count as usize {
            let id = next_id();
            unsafe { *surfaces.add(i) = id };
        }
        0
    }

    unsafe extern "C" fn destroy_surfaces(
        _display: *mut c_void,
        surfaces: *mut u32,
        count: c_int,
    ) -> c_int {
        let ids = unsafe { std::slice::from_raw_parts(surfaces, count.max(0) as usize) }.to_vec();
        STATE.with(|cell| cell.borrow_mut().destroy_surfaces_calls.push(ids));
        0
    }

    unsafe extern "C" fn create_context(
        _display: *mut c_void,
        _config: u32,
        _w: c_int,
        _h: c_int,
        _flags: c_int,
        _targets: *mut u32,
        _num_targets: c_int,
        context: *mut u32,
    ) -> c_int {
        let fail = STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            s.create_context_calls += 1;
            s.fail_create_context_on_call == s.create_context_calls
        });
        if fail {
            return -3;
        }
        let id = next_id();
        unsafe { *context = id };
        0
    }

    unsafe extern "C" fn destroy_context(_display: *mut c_void, context: u32) -> c_int {
        STATE.with(|cell| cell.borrow_mut().destroy_context_ids.push(context));
        0
    }

    unsafe extern "C" fn create_buffer(
        _display: *mut c_void,
        _context: u32,
        kind: u32,
        _size: c_uint,
        num: c_uint,
        data: *mut c_void,
        buf: *mut u32,
    ) -> c_int {
        STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            s.created_buffers.push((kind, num));
            if kind == super::super::VA_SLICE_DATA_BUFFER_TYPE {
                s.slice_data_ptrs.push(data as usize);
            }
        });
        let id = next_id();
        unsafe { *buf = id };
        0
    }

    unsafe extern "C" fn destroy_buffer(_display: *mut c_void, buf: u32) -> c_int {
        STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            s.destroy_buffer_ids.push(buf);
            s.events.push("destroy_buffer");
        });
        0
    }

    unsafe extern "C" fn begin_picture(_display: *mut c_void, _ctx: u32, _target: u32) -> c_int {
        STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            s.begin_picture_calls += 1;
            s.events.push("begin_picture");
        });
        0
    }

    unsafe extern "C" fn render_picture(
        _display: *mut c_void,
        _ctx: u32,
        bufs: *mut u32,
        num: c_int,
    ) -> c_int {
        // SAFETY: render_buffers passed its live contiguous slice of IDs.
        let ids = unsafe { std::slice::from_raw_parts(bufs, num as usize) };
        let fail = STATE.with(|cell| {
            let mut state = cell.borrow_mut();
            state.rendered.push(ids.to_vec());
            state.fail_render_picture
        });
        if fail { -4 } else { 0 }
    }

    unsafe extern "C" fn end_picture(_display: *mut c_void, _ctx: u32) -> c_int {
        STATE.with(|cell| {
            let mut s = cell.borrow_mut();
            s.end_picture_calls += 1;
            s.events.push("end_picture");
        });
        0
    }

    pub static VTABLE: VaVtable = VaVtable {
        get_display_drm,
        initialize,
        terminate,
        query_vendor_string,
        query_config_profiles,
        query_config_entrypoints,
        get_config_attributes,
        query_surface_attributes,
        create_config,
        destroy_config,
        create_surfaces,
        destroy_surfaces,
        create_context,
        destroy_context,
        create_buffer,
        destroy_buffer,
        begin_picture,
        render_picture,
        end_picture,
    };
}

fn mock_h264_session_params() -> (VaSessionParams, Vec<u8>, PictureInfo) {
    let clip = crate::mp4::read(crate::latency_bench::H264_CLIP).unwrap();
    let mut parser = crate::native_decode::Parser::new();
    let au = clip.samples[0].clone();
    let info = parser.parse_access_unit(Codec::H264, &au).unwrap();
    let params = VaSessionParams::h264(&info.params).unwrap();
    (params, au, info)
}

/// Pictures a mock session is opened to have outside.
const HELD: usize = 6;

fn open_mock(params: VaSessionParams) -> Result<Session> {
    let display = 0x1234usize as *mut std::ffi::c_void;
    let file = std::fs::File::open("/dev/null").unwrap();
    Session::open_with_vtable(&mock_va::VTABLE, display, file, "mock", params, HELD)
}

#[test]
fn open_cleans_up_config_and_skips_destroy_surfaces_on_error() {
    let (params, _, _) = mock_h264_session_params();

    // 1) vaQuerySurfaceAttributes failure destroys config and terminates display.
    mock_va::reset(|s| s.fail_query_surface_attribs = true);
    let err = open_mock(params).unwrap_err();
    assert!(matches!(
        err,
        VaapiDecodeError::Va(-1, "vaQuerySurfaceAttributes")
    ));
    let st = mock_va::snapshot();
    assert_eq!(st.create_config_calls, 1);
    assert_eq!(st.destroy_config_ids, vec![1], "VAConfigID must not leak");
    assert_eq!(st.destroy_surfaces_calls.len(), 0);
    assert_eq!(st.terminate_calls, 1);

    // 2) vaCreateSurfaces failure destroys config and does NOT call vaDestroySurfaces on zeros.
    mock_va::reset(|s| s.fail_create_surfaces = true);
    let err = open_mock(params).unwrap_err();
    assert!(matches!(err, VaapiDecodeError::Va(-2, "vaCreateSurfaces")));
    let st = mock_va::snapshot();
    assert_eq!(st.destroy_config_ids, vec![1]);
    assert!(
        st.destroy_surfaces_calls.is_empty(),
        "vaDestroySurfaces must not be called on zeroed array when vaCreateSurfaces failed"
    );
    assert_eq!(st.terminate_calls, 1);

    // 3) vaCreateContext failure destroys created surfaces and config.
    mock_va::reset(|s| s.fail_create_context_on_call = 1);
    let err = open_mock(params).unwrap_err();
    assert!(matches!(err, VaapiDecodeError::Va(-3, "vaCreateContext")));
    let st = mock_va::snapshot();
    assert_eq!(st.destroy_surfaces_calls.len(), 1);
    assert_eq!(
        st.destroy_surfaces_calls[0].len(),
        params.surface_count(HELD)
    );
    assert_eq!(st.destroy_config_ids, vec![1]);
    assert_eq!(st.terminate_calls, 1);
}

#[test]
fn render_picture_failure_still_calls_end_picture_before_destroying_buffers() {
    let (params, au, info) = mock_h264_session_params();
    mock_va::reset(|s| s.fail_render_picture = true);
    let mut session = open_mock(params).unwrap();

    let err = session.decode_h264(&au, &info).unwrap_err();
    assert!(matches!(err, VaapiDecodeError::Va(-4, "vaRenderPicture")));
    drop(session);

    let st = mock_va::snapshot();
    assert_eq!(st.begin_picture_calls, 1);
    assert_eq!(
        st.end_picture_calls, 1,
        "vaBeginPicture must always pair with vaEndPicture on vaRenderPicture failure"
    );
    assert!(!st.destroy_buffer_ids.is_empty());
    let end_pos = st
        .events
        .iter()
        .position(|&e| e == "end_picture")
        .expect("end_picture event");
    let first_destroy_pos = st
        .events
        .iter()
        .position(|&e| e == "destroy_buffer")
        .expect("destroy_buffer event");
    assert!(
        end_pos < first_destroy_pos,
        "vaEndPicture must run before vaDestroyBuffer: {:?}",
        st.events
    );
}

#[test]
fn decode_passes_borrowed_slice_pointers_without_heap_copy() {
    let (params, au, info) = mock_h264_session_params();
    mock_va::reset(|_| {});
    let mut session = open_mock(params).unwrap();

    let _pic = session.decode_h264(&au, &info).unwrap();
    let st = mock_va::snapshot();
    assert_eq!(st.rendered.len(), 1);
    assert_eq!(st.rendered[0], st.destroy_buffer_ids);
    assert!(st.rendered[0].windows(2).all(|pair| pair[0] < pair[1]));
    assert!(!st.slice_data_ptrs.is_empty());
    let start = au.as_ptr() as usize;
    let end = start + au.len();
    for ptr in st.slice_data_ptrs {
        assert!(
            (start..end).contains(&ptr),
            "slice data pointer {ptr:#x} should borrow directly from au [{start:#x}..{end:#x})"
        );
    }
}

#[test]
fn an_av1_tile_group_is_one_array_of_tiles_and_one_data_buffer() {
    let clip = crate::mp4::read(crate::latency_bench::AV1_CLIP).unwrap();
    let mut parser = crate::native_decode::Av1Parser::new();
    let mut session = None;
    let mut shown = 0;
    for sample in &clip.samples {
        for info in parser.parse_access_unit_multi(sample).unwrap() {
            let session = session.get_or_insert_with(|| {
                mock_va::reset(|_| {});
                open_mock(VaSessionParams::av1(&info.params).unwrap()).unwrap()
            });
            let before = mock_va::snapshot().created_buffers.len();
            let lease = session.decode_av1(sample, &info).unwrap();
            let visible = info.frame.show_frame || info.frame.show_existing_frame;
            assert_eq!(lease.is_some(), visible);
            shown += usize::from(visible);
            let mut expected = Vec::new();
            if !info.frame.show_existing_frame {
                expected.push((VA_PICTURE_PARAMETER_BUFFER_TYPE, 1));
                for group in &info.tile_groups {
                    let tiles = group.tiles.len() as u32;
                    expected.push((VA_SLICE_PARAMETER_BUFFER_TYPE, tiles));
                    expected.push((VA_SLICE_DATA_BUFFER_TYPE, 1));
                }
            }
            assert_eq!(mock_va::snapshot().created_buffers[before..], expected);
        }
    }
    assert_eq!(shown, clip.samples.len());
}

#[test]
fn a_lost_av1_reference_leaves_the_session_as_it_was() {
    let clip = crate::mp4::read(crate::latency_bench::AV1_CLIP).unwrap();
    let mut parser = crate::native_decode::Av1Parser::new();
    let key = parser.parse_access_unit(&clip.samples[0]).unwrap();
    let inter = parser.parse_access_unit(&clip.samples[1]).unwrap();
    mock_va::reset(|_| {});
    let mut session = open_mock(VaSessionParams::av1(&key.params).unwrap()).unwrap();
    assert!(matches!(
        session.decode_av1(&clip.samples[1], &inter),
        Err(VaapiDecodeError::MissingReference(_))
    ));
    assert!(mock_va::snapshot().created_buffers.is_empty());
    session.decode_av1(&clip.samples[0], &key).unwrap().unwrap();
    session.decode_av1(&clip.samples[1], &inter).unwrap();
}
