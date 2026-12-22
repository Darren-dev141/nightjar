//! Shader bytecode, compiled from HLSL once per process. Compiling the presenter's shaders takes
//! over a tenth of a second, and every stream made its presenter anew when its first picture was
//! already decoded. [`super::super::direct::compile_ahead`] compiles them while the client connects.

use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

use windows::Win32::Graphics::Direct3D::{Fxc::*, ID3DBlob};
use windows::core::{HRESULT, PCSTR};

/// Bytecode the compiler has finished. Nobody writes to it.
struct Code(ID3DBlob);
// SAFETY: a blob from D3DCompile is plain memory with an interlocked reference count, and it is
// only read once it is here.
unsafe impl Send for Code {}
// SAFETY: as above; reading it needs no exclusive access.
unsafe impl Sync for Code {}

/// A source by its hash and length, the entry point and the profile.
type Key = (u64, usize, Vec<u8>, Vec<u8>);
type Slot = Arc<OnceLock<Result<Code, HRESULT>>>;
static COMPILED: Mutex<Vec<(Key, Slot)>> = Mutex::new(Vec::new());

/// Compiles `source`, with Frame Warp's shared HLSL spliced in where it includes it
/// (`frame_warp::hlsl`), or hands out what an earlier call compiled. A call for a shader another
/// thread is compiling waits for that one.
///
/// # Safety
/// `entry` and `profile` must be valid NUL-terminated `PCSTR` strings.
pub(crate) unsafe fn compile(
    source: &[u8],
    entry: PCSTR,
    profile: PCSTR,
) -> windows::core::Result<ID3DBlob> {
    let source = super::super::frame_warp::hlsl(source);
    // SAFETY: both are valid NUL-terminated strings, as the caller guarantees.
    let (name, version) = unsafe { (entry.as_bytes().to_vec(), profile.as_bytes().to_vec()) };
    let hash = BuildHasherDefault::<DefaultHasher>::default().hash_one(&*source);
    let key = (hash, source.len(), name, version);
    let slot = {
        let mut compiled = COMPILED.lock().unwrap_or_else(PoisonError::into_inner);
        match compiled.iter().find(|(known, _)| *known == key) {
            Some((_, slot)) => slot.clone(),
            None => {
                let slot = Slot::default();
                compiled.push((key, slot.clone()));
                slot
            }
        }
    };
    // SAFETY: as above, and `source` outlives the call.
    match slot.get_or_init(|| unsafe { run(&source, entry, profile) }) {
        Ok(code) => Ok(code.0.clone()),
        Err(code) => Err((*code).into()),
    }
}

/// # Safety
/// As for [`compile`].
unsafe fn run(source: &[u8], entry: PCSTR, profile: PCSTR) -> Result<Code, HRESULT> {
    let mut code = None;
    let mut errors: Option<ID3DBlob> = None;
    // SAFETY: `source` is in memory; `entry` and `profile` are valid NUL-terminated `PCSTR`s.
    unsafe {
        let result = D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            PCSTR::null(),
            None,
            None,
            entry,
            profile,
            D3DCOMPILE_OPTIMIZATION_LEVEL3,
            0,
            &mut code,
            Some(&mut errors),
        );
        if result.is_err()
            && let Some(errors) = errors
        {
            eprintln!(
                "nightjar shader: {}",
                String::from_utf8_lossy(std::slice::from_raw_parts(
                    errors.GetBufferPointer().cast(),
                    errors.GetBufferSize()
                ))
            );
        }
        result.map_err(|e| e.code())?;
    }
    code.map(Code).ok_or(windows::Win32::Foundation::E_POINTER)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::core::s;

    const SOURCE: &[u8] =
        b"float4 one() : SV_Target { return 1; } float4 two() : SV_Target { return 2; }";

    fn at(source: &[u8], entry: PCSTR) -> windows::core::Result<usize> {
        // SAFETY: literals; the pointer is only compared.
        unsafe { compile(source, entry, s!("ps_5_0")).map(|c| c.GetBufferPointer() as usize) }
    }

    #[test]
    fn a_shader_is_compiled_once_however_many_streams_ask() {
        let first = at(SOURCE, s!("one")).unwrap();
        std::thread::scope(|scope| {
            for _ in 0..4 {
                scope.spawn(|| assert_eq!(at(SOURCE, s!("one")).unwrap(), first));
            }
        });
        assert_ne!(at(SOURCE, s!("two")).unwrap(), first, "another entry");
        let longer = [SOURCE, b" "].concat();
        assert_ne!(at(&longer, s!("one")).unwrap(), first, "another source");
    }

    #[test]
    fn a_source_that_does_not_compile_says_so_every_time() {
        for _ in 0..2 {
            assert!(at(b"nonsense", s!("one")).is_err());
        }
    }
}
