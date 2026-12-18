//! Nightjar 8.0 Workstation Mode media adapters: per-surface video presentation,
//! bounded 5 ms PCM audio playback & microphone capture, revision-checked
//! clipboard bridging, and HID/pointer input translation.
//!
//! Every adapter keeps strict local bounds (8-block / 50 ms playback expiry,
//! immediate frame & audio/clipboard wipe on detach, focus loss, release-input,
//! handoff, or revocation) and never falls back to GameStream media pipelines.

#![deny(clippy::undocumented_unsafe_blocks)]

pub mod audio;
pub mod clipboard;
pub mod input;
pub mod video;

/// Always-usable local keyboard shortcut that releases workstation input capture
/// before any key reaches the remote host.
pub const WORK_RELEASE_INPUT_SHORTCUT: &str = "Ctrl+Alt+Shift+R";

/// Overwrites every byte in `buf` with zero using volatile stores and a compiler fence
/// so the compiler cannot elide wiping sensitive media, PCM, or clipboard buffers.
pub fn volatile_zero_bytes(buf: &mut [u8]) {
    for slot in buf.iter_mut() {
        // SAFETY: `slot` is a valid, aligned, uniquely borrowed `&mut u8` inside `buf`.
        unsafe { std::ptr::write_volatile(slot, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Overwrites the entire allocated capacity (`0..capacity`) of `vec` with zero bytes using
/// volatile stores and clears `vec`, ensuring zero residual sensitive bytes remain in spare capacity.
pub fn volatile_zero_bytes_vec_full(vec: &mut Vec<u8>) {
    let cap = vec.capacity();
    if cap > 0 {
        let ptr = vec.as_mut_ptr();
        for idx in 0..cap {
            // SAFETY: `ptr.add(idx)` lies within `vec`'s exclusively owned allocation `0..cap`;
            // writing initialized `0u8` bytes across the full capacity is sound for `u8`.
            unsafe { std::ptr::write_volatile(ptr.add(idx), 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
    vec.clear();
}

/// Overwrites every `i16` PCM sample in `buf` with zero using volatile stores and a compiler fence.
pub fn volatile_zero_i16(buf: &mut [i16]) {
    for slot in buf.iter_mut() {
        // SAFETY: `slot` is a valid, aligned, uniquely borrowed `&mut i16` inside `buf`.
        unsafe { std::ptr::write_volatile(slot, 0) };
    }
    std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
}

/// Overwrites the spare capacity (`len..capacity`) of `vec` with zero using volatile stores
/// so `Vec::drain` / `Vec::truncate` never leaves residual PCM samples past `len()`.
pub fn volatile_zero_i16_spare_capacity(vec: &mut Vec<i16>) {
    let len = vec.len();
    let cap = vec.capacity();
    if cap > len {
        let ptr = vec.as_mut_ptr();
        for idx in len..cap {
            // SAFETY: `ptr.add(idx)` lies within `vec`'s exclusively owned spare allocation
            // `len..cap`; writing `0i16` into spare capacity is sound for `Copy` `i16`.
            unsafe { std::ptr::write_volatile(ptr.add(idx), 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
}

/// Overwrites the entire allocated capacity (`0..capacity`) of `vec` with zero `i16` samples
/// using volatile stores and clears `vec`, leaving zero residual PCM anywhere in the allocation.
pub fn volatile_zero_i16_vec_full(vec: &mut Vec<i16>) {
    let cap = vec.capacity();
    if cap > 0 {
        let ptr = vec.as_mut_ptr();
        for idx in 0..cap {
            // SAFETY: `ptr.add(idx)` lies within `vec`'s exclusively owned allocation `0..cap`;
            // writing `0i16` across the full capacity before `clear()` is sound for `Copy` `i16`.
            unsafe { std::ptr::write_volatile(ptr.add(idx), 0) };
        }
        std::sync::atomic::compiler_fence(std::sync::atomic::Ordering::SeqCst);
    }
    vec.clear();
}

/// Overwrites a UTF-8 `String`'s entire backing allocation with volatile zero bytes and clears it.
pub fn volatile_zero_string(s: &mut String) {
    // SAFETY: `s` is cleared to length 0 by `volatile_zero_bytes_vec_full`, which is valid UTF-8.
    let vec = unsafe { s.as_mut_vec() };
    volatile_zero_bytes_vec_full(vec);
}
