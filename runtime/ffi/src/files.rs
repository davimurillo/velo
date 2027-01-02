//! Open files, and the operations of `std::fs` and `std::io` that work in parts (VELO-SPEC-050).

use crate::{AbiStatus, AbiStr, AbiVec, check_fs_path, map_io_err, raw_bytes, region};
use crate::{velo_abi_v0_2_vec_new, velo_abi_v0_2_vec_push};
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Write};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// Files opened by the program. Their numbers are never reused, so an old one can not reach another
/// file, nor one that the program did not open.
static FILES: Mutex<(i64, Vec<(i64, File)>)> = Mutex::new((0, Vec::new()));

fn files() -> MutexGuard<'static, (i64, Vec<(i64, File)>)> {
    FILES.lock().unwrap_or_else(PoisonError::into_inner)
}

fn status(r: io::Result<()>) -> u32 {
    match r {
        Ok(()) => AbiStatus::Ok as u32,
        Err(e) => map_io_err(&e) as u32,
    }
}

unsafe fn path(p: *const u8, len: u64) -> Result<PathBuf, AbiStatus> {
    let raw = unsafe { raw_bytes(p, len) };
    check_fs_path(std::str::from_utf8(raw).map_err(|_| AbiStatus::InvalidUtf8)?)
}

unsafe fn open(p: *const u8, len: u64, how: &OpenOptions, out: *mut i64) -> u32 {
    let file = match unsafe { path(p, len) }.map(|p| how.open(p)) {
        Ok(Ok(file)) => file,
        Ok(Err(e)) => return map_io_err(&e) as u32,
        Err(st) => return st as u32,
    };
    let mut f = files();
    f.0 += 1;
    let id = f.0;
    f.1.push((id, file));
    unsafe { *out = id };
    AbiStatus::Ok as u32
}

fn with(id: i64, f: impl FnOnce(&mut File) -> io::Result<()>) -> u32 {
    match files().1.iter_mut().find(|(i, _)| *i == id) {
        Some((_, file)) => status(f(file)),
        None => AbiStatus::IoError as u32,
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_fs_open_read(p: *const u8, len: u64, out: *mut i64) -> u32 {
    unsafe { open(p, len, OpenOptions::new().read(true), out) }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_fs_open_write(
    p: *const u8,
    len: u64,
    append: i32,
    out: *mut i64,
) -> u32 {
    let mut how = OpenOptions::new();
    how.create(true);
    if append != 0 {
        how.append(true);
    } else {
        how.write(true).truncate(true);
    }
    unsafe { open(p, len, &how, out) }
}

/// Reads what is available, up to `len` bytes, waiting only if there is nothing. 0 is the end.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_fs_read(id: i64, p: *mut u8, len: u64, out: *mut i64) -> u32 {
    let into = if len == 0 { &mut [][..] } else { unsafe { std::slice::from_raw_parts_mut(p, len as usize) } };
    with(id, |f| {
        let n = read(f, into)?;
        unsafe { *out = n as i64 };
        Ok(())
    })
}

fn read(f: &mut File, into: &mut [u8]) -> io::Result<usize> {
    loop {
        match f.read(into) {
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            r => return r,
        }
    }
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_fs_write(id: i64, p: *const u8, len: u64) -> u32 {
    let data = unsafe { raw_bytes(p, len) };
    with(id, |f| f.write_all(data))
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_fs_close(id: i64) -> u32 {
    let mut f = files();
    match f.1.iter().position(|(i, _)| *i == id) {
        Some(at) => {
            f.1.swap_remove(at);
            AbiStatus::Ok as u32
        }
        None => AbiStatus::IoError as u32,
    }
}

/// Writes to standard output without adding a line break.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_io_write(p: *const u8, len: u64) -> u32 {
    let mut out = io::stdout().lock();
    let data = unsafe { raw_bytes(p, len) };
    status(out.write_all(data).and_then(|()| out.flush()))
}

/// Reads a whole file directly into a `Vec<UInt8>`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_4_fs_read_bytes(
    p: *const u8,
    len: u64,
    out_vec: *mut *mut AbiVec,
) -> u32 {
    unsafe { *out_vec = std::ptr::null_mut() };
    let mut file = match unsafe { path(p, len) }.map(File::open) {
        Ok(Ok(file)) => file,
        Ok(Err(e)) => return map_io_err(&e) as u32,
        Err(st) => return st as u32,
    };
    // Devices and pipes say 0. One more byte lets the last read find the end without growing.
    let size = file.metadata().map_or(0, |m| m.len());
    let v = velo_abi_v0_2_vec_new(1, (size as i64).saturating_add(1).max(4096));
    let vec = unsafe { &mut *v };
    loop {
        if vec.len == vec.cap {
            unsafe { reserve(vec, 1) };
        }
        let free = (vec.cap - vec.len) as usize;
        // SAFETY: `free` bytes after `len` belong to the buffer, and the region hands out zeros.
        let into = unsafe { std::slice::from_raw_parts_mut(vec.data.add(vec.len as usize), free) };
        match read(&mut file, into) {
            Ok(0) => break,
            Ok(n) => vec.len += n as i64,
            Err(e) => return map_io_err(&e) as u32,
        }
    }
    unsafe { *out_vec = v };
    AbiStatus::Ok as u32
}

/// Makes room for `more` bytes in a `Vec<UInt8>`.
unsafe fn reserve(vec: &mut AbiVec, more: usize) {
    let (len, cap) = (vec.len as usize, vec.cap as usize);
    if more > cap - len {
        let new = len.saturating_add(more).max(cap.saturating_mul(2));
        vec.data = unsafe { region::grow(vec.data, cap, len, new) };
        vec.cap = new as i64;
    }
}

/// Adds bytes at the end of a `Vec<UInt8>`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_bytes_append(v: *mut AbiVec, p: *const u8, len: u64) -> u32 {
    unsafe {
        reserve(&mut *v, len as usize);
        let vec = &mut *v;
        if len > 0 {
            std::ptr::copy_nonoverlapping(p, vec.data.add(vec.len as usize), len as usize);
        }
        vec.len += len as i64;
    }
    AbiStatus::Ok as u32
}

#[unsafe(no_mangle)]
pub extern "C" fn velo_abi_v0_10_bytes_zero(len: i64) -> *mut AbiVec {
    let len = len.max(0);
    let v = velo_abi_v0_2_vec_new(1, len);
    unsafe {
        (*v).data.write_bytes(0, len as usize);
        (*v).len = len;
    }
    v
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_bytes_clear(v: *mut AbiVec) -> u32 {
    unsafe { (*v).len = 0 };
    AbiStatus::Ok as u32
}

unsafe extern "C" {
    fn memchr(p: *const u8, byte: i32, n: usize) -> *const u8;
}

/// Position of `byte` in `p[from..len]`, or -1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_bytes_find(p: *const u8, len: u64, byte: u8, from: i64) -> i64 {
    if from < 0 || from as u64 >= len {
        return -1;
    }
    let found = unsafe { memchr(p.add(from as usize), i32::from(byte), (len - from as u64) as usize) };
    if found.is_null() { -1 } else { found as i64 - p as i64 }
}

/// `String::from_utf8` for bytes that nothing else uses: the text keeps their memory.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_10_str_adopt(v: *const AbiVec, out: *mut AbiStr) -> u32 {
    let (p, len) = unsafe { ((*v).data, (*v).len as u64) };
    if std::str::from_utf8(unsafe { raw_bytes(p, len) }).is_err() {
        unsafe { *out = AbiStr { ptr: std::ptr::null(), len: 0 } };
        return AbiStatus::InvalidUtf8 as u32;
    }
    unsafe { *out = AbiStr { ptr: p, len } };
    AbiStatus::Ok as u32
}

/// Parts of `hay` between each `sep`. They point into `hay`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn velo_abi_v0_3_str_split(
    hp: *const u8,
    hl: u64,
    sp: *const u8,
    sl: u64,
) -> *mut AbiVec {
    let (hay, sep) = unsafe { (raw_bytes(hp, hl), raw_bytes(sp, sl)) };
    let v = velo_abi_v0_2_vec_new(size_of::<AbiStr>() as i64, 4);
    let push = |from: usize, to: usize| {
        // An empty part must not point after the end.
        let ptr = if from == to { hp } else { unsafe { hp.add(from) } };
        let item = AbiStr { ptr, len: (to - from) as u64 };
        unsafe { velo_abi_v0_2_vec_push(v, (&raw const item).cast()) };
    };
    let (mut from, mut at) = (0, 0);
    if let Some(first) = sep.first() {
        while at + sep.len() <= hay.len() {
            let found = unsafe { memchr(hp.add(at), i32::from(*first), hay.len() - sep.len() + 1 - at) };
            if found.is_null() {
                break;
            }
            at = found as usize - hp as usize;
            if sep.len() == 1 || hay[at..].starts_with(sep) {
                push(from, at);
                at += sep.len();
                from = at;
            } else {
                at += 1;
            }
        }
    }
    push(from, hay.len());
    v
}
