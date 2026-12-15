//! The work space of the CHD reader (GB-400): the three pieces of [`chd::WORK_PIECES`].
//!
//! They come from the heap when a CHD is opened, stay here from one disc to the next while the core
//! runs, and go back to the heap when the core exits ([`release`]): another core finds the heap as
//! it was.
//!
//! The pieces are small on purpose. Beside its large region the internal heap has two that the
//! firmware otherwise leaves alone (E648: 32 KB and 22 KB); the two larger pieces fit the first, the
//! third fits the second. `malloc` tries the large region first, so a piece that lands there is
//! held aside and asked for again until one comes from elsewhere ([`piece`]): the large region is
//! what the core and the menus live on.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use esp_idf_svc::sys;

use super::chd::WORK_PIECES;
use super::disc::ChdWork;

/// Whether an image has the pieces.
static LENT: AtomicBool = AtomicBool::new(false);

/// The pieces while no image has them.
static IDLE: Mutex<Option<ChdWork>> = Mutex::new(None);

const CAPS: u32 = sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT;

/// The pieces, if [`reserve`] has them here. Small on purpose: this is called deep in the open of
/// an image, on a thread with little stack to spare.
pub fn take() -> Option<ChdWork> {
    let work = IDLE.lock().ok().and_then(|mut idle| idle.take());
    LENT.store(work.is_some(), Ordering::Relaxed);
    work
}

/// The heap's large region (start, size).
#[inline(never)]
fn large_region() -> Option<(usize, usize)> {
    crate::heap_map::regions().list.iter().max_by_key(|r| r.size).map(|r| (r.start, r.size))
}

/// Get the pieces from the heap, unless they are here already or an image has them. Called before
/// a CHD is opened. `false`: the heap has no room, nothing is kept and [`take`] gives `None`.
/// The memory log is the caller's to write (it takes 7 KB of stack, and this may be called deep).
#[inline(never)]
pub fn reserve() -> bool {
    if LENT.load(Ordering::Relaxed) || IDLE.lock().map_or(true, |idle| idle.is_some()) {
        return true;
    }
    let large = large_region();
    // The largest first: it has the fewest places to go.
    let mut pointers = [core::ptr::null_mut::<u32>(); 3];
    for (pointer, bytes) in pointers.iter_mut().zip(WORK_PIECES) {
        *pointer = piece(bytes, large);
    }
    if pointers.iter().any(|p| p.is_null()) {
        log::error!(
            "CHD work space: no room for pieces of {:?} bytes (got {:?})",
            WORK_PIECES,
            pointers.map(|p| !p.is_null())
        );
        for pointer in pointers {
            unsafe { sys::heap_caps_free(pointer as *mut core::ffi::c_void) };
        }
        return false;
    }
    for (pointer, bytes) in pointers.iter().zip(WORK_PIECES) {
        let at = *pointer as usize;
        let outside = large.is_some_and(|(start, size)| at.wrapping_sub(start) >= size);
        log::info!("CHD work space: {bytes} bytes at {at:#x}, outside the large region: {outside}");
    }
    let mut sizes = WORK_PIECES.into_iter();
    // SAFETY: each pointer is a fresh allocation of that many bytes, word-aligned (malloc), freed
    // only by `release`, and owned by the one `ChdWork` made here.
    let work = pointers.map(|pointer| unsafe {
        let bytes = sizes.next().unwrap();
        core::ptr::write_bytes(pointer as *mut u8, 0, bytes);
        core::slice::from_raw_parts_mut(pointer, bytes / 4)
    });
    if let Ok(mut idle) = IDLE.lock() {
        *idle = Some(work);
    }
    true
}

/// One piece, outside the large region (`start`, `size`) if the heap has it anywhere else.
fn piece(bytes: usize, large: Option<(usize, usize)>) -> *mut u32 {
    let in_large = |p: *mut core::ffi::c_void| large.is_some_and(|(start, size)| (p as usize).wrapping_sub(start) < size);
    // Blocks of the large region held aside, so that the next request goes past them.
    let mut aside = [core::ptr::null_mut::<core::ffi::c_void>(); 6];
    let mut got = core::ptr::null_mut();
    for slot in aside.iter_mut() {
        let p = unsafe { sys::heap_caps_malloc(bytes, CAPS) };
        if p.is_null() || !in_large(p) {
            got = p;
            break;
        }
        *slot = p;
    }
    if got.is_null() {
        // Nowhere else (or the large region still has room after six blocks): one of the large region.
        if let Some(slot) = aside.iter_mut().find(|p| !p.is_null()) {
            got = core::mem::replace(slot, core::ptr::null_mut());
        }
    }
    for p in aside {
        unsafe { sys::heap_caps_free(p) };
    }
    got as *mut u32
}

/// The pieces back to the heap, when the core exits (after its disc image is closed).
pub fn release() {
    let Some(work) = IDLE.lock().ok().and_then(|mut idle| idle.take()) else {
        return;
    };
    for piece in work {
        unsafe { sys::heap_caps_free(piece.as_mut_ptr() as *mut core::ffi::c_void) };
    }
    log::info!("CHD work space: back to the heap");
}

/// The pieces back from an image that is done with them.
pub fn give(work: ChdWork) {
    LENT.store(false, Ordering::Relaxed);
    if let Ok(mut idle) = IDLE.lock() {
        *idle = Some(work);
    }
}
