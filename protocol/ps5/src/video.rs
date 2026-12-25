//! PS5 display bring-up: VideoOut directly, no AGC shaders yet.
//!
//! The sequence follows br1cks4t1ts/ps5-moonlight `src/platform/ps5_video.c` (the
//! payload variant, not ProsperoLight's packaged-title variant) with one difference:
//! flips are awaited through `sceVideoOutGetFlipStatus` with a bounded poll instead
//! of an unbounded `sceKernelWaitEqueue`, so a missed event cannot hang the payload.
//!
//! Test pattern: the whole 1920x1080 scan-out buffer cycles through solid colours.
//! `display_test` returns a one-line summary (flips completed, timeouts, errors) so
//! the console report over 9955 shows whether VideoOut accepted the frames.
// ponytail: linear BGRA assumed; if the picture is sheared/off-colour, try
// ProsperoLight's variant (format 0x8000000000000000, AllocateDirectMemory type 12,
// 2 MiB alignment, clflush after fills) or the tile swizzle from ps5_tilemap.inc.

use std::ffi::{c_char, c_void};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use crate::phase1::Say;

const USER_SYSTEM: i32 = 0xFF;
const BUS_MAIN: i32 = 0;
const FLIP_VSYNC: u32 = 1;
const FB_COUNT: usize = 2;
const DMEM_ALIGN: usize = 0x20000;
const DMEM_TYPE: i32 = 3;
const MAP_PROT: i32 = 0x33;
/// "32-bit BGRA, GPU-tiled" word from ps5-moonlight (`ps5_sce.h`).
const FORMAT_BGRA: u64 = 0x8000_0000_2200_0000;
const TILE_W: usize = 512;
const TILE_H: usize = 128;
const SCREEN_W: usize = 1920;
const SCREEN_H: usize = 1080;

#[repr(C)]
struct VideoBuf {
    data: *mut c_void,
    meta: *mut c_void,
    reserved0: *mut c_void,
    reserved1: *mut c_void,
}

/// Opaque 80-byte attribute the SDK fills in `sceVideoOutSetBufferAttribute2`.
#[repr(C)]
struct VideoAttr {
    bytes: [u8; 80],
}

#[link(name = "SceVideoOut")]
unsafe extern "C" {
    fn sceVideoOutOpen(user_id: i32, bus_type: i32, index: i32, param: *const c_void) -> i32;
    fn sceVideoOutClose(handle: i32) -> i32;
    fn sceVideoOutSetBufferAttribute2(
        attr: *mut VideoAttr,
        pixel_format: u64,
        tiling_mode: u32,
        width: u32,
        height: u32,
        option: u64,
        dcc_control: u32,
        dcc_clear_color: u64,
    );
    fn sceVideoOutRegisterBuffers2(
        handle: i32,
        set_index: i32,
        buffer_index_start: i32,
        buffers: *const VideoBuf,
        buffer_count: i32,
        attr: *const VideoAttr,
        category: i32,
        option: *mut c_void,
    ) -> i32;
    fn sceVideoOutUnregisterBuffers(handle: i32, set_index: i32) -> i32;
    fn sceVideoOutSubmitFlip(handle: i32, buffer_index: i32, flip_mode: u32, flip_argument: i64) -> i32;
    fn sceVideoOutSetFlipRate(handle: i32, rate: i32) -> i32;
    fn sceVideoOutAddFlipEvent(queue: *mut c_void, handle: i32, user_data: *mut c_void) -> i32;
    fn sceVideoOutDeleteFlipEvent(queue: *mut c_void, handle: i32) -> i32;
    fn sceVideoOutGetFlipStatus(handle: i32, status: *mut u64) -> i32;
}

#[link(name = "SceSystemService")]
unsafe extern "C" {
    fn sceSystemServiceHideSplashScreen() -> i32;
}

unsafe extern "C" {
    fn sceKernelAllocateMainDirectMemory(
        length: usize,
        alignment: usize,
        memory_type: i32,
        phys_addr_out: *mut isize,
    ) -> i32;
    fn sceKernelMapDirectMemory(
        addr: *mut *mut c_void,
        length: usize,
        protection: i32,
        flags: i32,
        direct_memory_start: isize,
        alignment: usize,
    ) -> i32;
    fn sceKernelMunmap(addr: *mut c_void, length: usize) -> i32;
    fn sceKernelReleaseDirectMemory(direct_memory_start: isize, length: usize) -> i32;
    fn sceKernelCreateEqueue(queue: *mut *mut c_void, name: *const c_char) -> i32;
    fn sceKernelDeleteEqueue(queue: *mut c_void) -> i32;
    fn sceKernelUsleep(usec: u32) -> i32;
}

fn hex(v: i32) -> String {
    format!("0x{:08x}", v as u32)
}

fn round_up(v: usize, m: usize) -> usize {
    v.div_ceil(m) * m
}

struct Display {
    handle: i32,
    queue: *mut c_void,
    paddr: isize,
    memsize: usize,
    base: *mut c_void,
    bufs: [VideoBuf; FB_COUNT],
    pixels_per_buf: usize,
}

impl Display {
    fn open(say: &Say) -> Result<Self, String> {
        let tiles_w = SCREEN_W.div_ceil(TILE_W);
        let tiles_h = SCREEN_H.div_ceil(TILE_H);
        let pixels_per_buf = tiles_w * tiles_h * TILE_W * TILE_H;
        let one = round_up(pixels_per_buf * 4, DMEM_ALIGN);
        let memsize = one * FB_COUNT;

        let hr = unsafe { sceSystemServiceHideSplashScreen() };
        (say)(&format!("display: HideSplashScreen -> {}", hex(hr)));

        let handle = unsafe { sceVideoOutOpen(USER_SYSTEM, BUS_MAIN, 0, std::ptr::null()) };
        if handle < 0 {
            return Err(format!("sceVideoOutOpen failed: {}", hex(handle)));
        }
        (say)(&format!("display: VideoOut open handle={} ({}x{})", handle, SCREEN_W, SCREEN_H));

        let mut paddr: isize = 0;
        let rc = unsafe { sceKernelAllocateMainDirectMemory(memsize, DMEM_ALIGN, DMEM_TYPE, &mut paddr) };
        if rc != 0 {
            unsafe { sceVideoOutClose(handle) };
            return Err(format!(
                "AllocateMainDirectMemory({memsize}) failed: {}",
                hex(rc)
            ));
        }

        let mut base: *mut c_void = std::ptr::null_mut();
        let rc = unsafe { sceKernelMapDirectMemory(&mut base, memsize, MAP_PROT, 0, paddr, DMEM_ALIGN) };
        if rc != 0 {
            unsafe {
                sceKernelReleaseDirectMemory(paddr, memsize);
                sceVideoOutClose(handle);
            }
            return Err(format!("MapDirectMemory failed: {}", hex(rc)));
        }
        (say)(&format!(
            "display: framebuffers {} buffers x {} bytes at {:p}",
            FB_COUNT, one, base
        ));

        let mut queue: *mut c_void = std::ptr::null_mut();
        let rc = unsafe { sceKernelCreateEqueue(&mut queue, c"nightjar flip".as_ptr()) };
        if rc != 0 {
            unsafe {
                sceKernelMunmap(base, memsize);
                sceKernelReleaseDirectMemory(paddr, memsize);
                sceVideoOutClose(handle);
            }
            return Err(format!("CreateEqueue failed: {}", hex(rc)));
        }
        let rc = unsafe { sceVideoOutAddFlipEvent(queue, handle, std::ptr::null_mut()) };
        (say)(&format!("display: AddFlipEvent -> {}", hex(rc)));

        let mut attr = VideoAttr { bytes: [0; 80] };
        unsafe {
            sceVideoOutSetBufferAttribute2(
                &mut attr,
                FORMAT_BGRA,
                0,
                SCREEN_W as u32,
                SCREEN_H as u32,
                0,
                0,
                0,
            );
        }
        let bufs = [
            VideoBuf {
                data: base,
                meta: std::ptr::null_mut(),
                reserved0: std::ptr::null_mut(),
                reserved1: std::ptr::null_mut(),
            },
            VideoBuf {
                data: (base as *mut u8).wrapping_add(one).cast(),
                meta: std::ptr::null_mut(),
                reserved0: std::ptr::null_mut(),
                reserved1: std::ptr::null_mut(),
            },
        ];
        let rc = unsafe {
            sceVideoOutRegisterBuffers2(handle, 0, 0, bufs.as_ptr(), FB_COUNT as i32, &attr, 0, std::ptr::null_mut())
        };
        if rc != 0 {
            unsafe {
                sceVideoOutDeleteFlipEvent(queue, handle);
                sceKernelDeleteEqueue(queue);
                sceKernelMunmap(base, memsize);
                sceKernelReleaseDirectMemory(paddr, memsize);
                sceVideoOutClose(handle);
            }
            return Err(format!("RegisterBuffers2 failed: {}", hex(rc)));
        }
        let rc = unsafe { sceVideoOutSetFlipRate(handle, 0) };
        (say)(&format!("display: RegisterBuffers2 ok, SetFlipRate(0) -> {}", hex(rc)));

        Ok(Self { handle, queue, paddr, memsize, base, bufs, pixels_per_buf })
    }

    fn fill(&self, index: usize, colour: u32) {
        let ptr = self.bufs[index].data as *mut u32;
        for i in 0..self.pixels_per_buf {
            unsafe {
                std::ptr::write_volatile(ptr.add(i), colour);
            }
        }
    }

    /// Submit `index` and wait until the flip retires, up to 200 ms.
    fn flip(&self, index: usize, arg: i64) -> Result<bool, i32> {
        let rc = unsafe { sceVideoOutSubmitFlip(self.handle, index as i32, FLIP_VSYNC, arg) };
        if rc != 0 {
            return Err(rc);
        }
        let start = Instant::now();
        let mut status = [0u64; 16];
        while start.elapsed() < Duration::from_millis(200) {
            let rc = unsafe { sceVideoOutGetFlipStatus(self.handle, status.as_mut_ptr()) };
            if rc == 0 && status[3] as i64 >= arg {
                return Ok(true);
            }
            unsafe { sceKernelUsleep(1000) };
        }
        Ok(false)
    }

    fn close(self) {
        unsafe {
            sceVideoOutDeleteFlipEvent(self.queue, self.handle);
            sceKernelDeleteEqueue(self.queue);
            let _ = sceVideoOutUnregisterBuffers(self.handle, 0);
            sceVideoOutClose(self.handle);
            let _ = sceKernelMunmap(self.base, self.memsize);
            let _ = sceKernelReleaseDirectMemory(self.paddr, self.memsize);
        }
    }
}

static RUNNING: AtomicBool = AtomicBool::new(false);

/// Full-screen solid colours for `seconds`, reported through `say`.
pub fn display_test(say: &Say, seconds: u32) {
    // One display test at a time; POST /display twice should not race VideoOut.
    if RUNNING.swap(true, Ordering::SeqCst) {
        (say)("display: already running");
        return;
    }
    let result = run(say, seconds);
    RUNNING.store(false, Ordering::SeqCst);
    if let Err(e) = result {
        (say)(&format!("display: FAILED: {e}"));
    }
}

fn run(say: &Say, seconds: u32) -> Result<(), String> {
    let display = Display::open(say)?;
    // White, red, green, blue, then black. Channel order follows the pixel format
    // word; the bars tell them apart on screen either way.
    const COLOURS: [u32; 5] = [0xFFFF_FFFF, 0xFFFF_0000, 0xFF00_FF00, 0xFF00_00FF, 0xFF00_0000];
    let mut flips = 0u32;
    let mut timeouts = 0u32;
    let mut first_error: Option<i32> = None;
    let mut arg = 1i64;
    let start = Instant::now();
    let mut back = 0usize;
    let mut colour = 0usize;
    let mut next_colour = Duration::from_secs(1);
    while start.elapsed() < Duration::from_secs(seconds as u64) {
        if start.elapsed() >= next_colour {
            colour = (colour + 1) % COLOURS.len();
            next_colour += Duration::from_secs(1);
            (say)(&format!(
                "display: t={}s flips={} timeouts={} colour={}",
                next_colour.as_secs() - 1,
                flips,
                timeouts,
                colour
            ));
        }
        display.fill(back, COLOURS[colour]);
        match display.flip(back, arg) {
            Ok(true) => {}
            Ok(false) => timeouts += 1,
            Err(rc) => {
                if first_error.is_none() {
                    first_error = Some(rc);
                }
            }
        }
        flips += 1;
        arg += 1;
        back = (back + 1) % FB_COUNT;
        // The flip wait usually lands near 16.7 ms; keep a steady ~60 Hz cadence.
        while start.elapsed() < Duration::from_millis(16 * flips as u64) && start.elapsed() < Duration::from_secs(seconds as u64) {
            unsafe { sceKernelUsleep(500) };
        }
    }
    (say)(&format!(
        "display: {}s done, submitted={} timeouts={} first_error={}",
        seconds,
        flips,
        timeouts,
        first_error.map(hex).unwrap_or_else(|| "none".into())
    ));
    display.close();
    Ok(())
}
