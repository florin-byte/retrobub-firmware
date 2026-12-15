use std::{
    cell::UnsafeCell,
    ops::{Deref, DerefMut},
    sync::atomic::{AtomicBool, Ordering},
};

// 4-byte aligned with `data` first: the GBA save type detector reads the data as u32 words
// (align_to::<u32>), and ESP-IDF's SDMMC driver can use multi-sector DMA instead of falling back to
// single-sector bounce transfers.
#[repr(C, align(4))]
//
// `N` bytes are what a handle dereferences to (the transfer chunk of every user); the buffer has `M`,
// and `ScratchBufferHandle::whole` gives all of them (GB-264: a disc read keeps a CHD's compressed
// hunk after its sector).
pub struct ScratchBuffer<const N: usize, const M: usize> {
    data: UnsafeCell<[u8; M]>,
    used: AtomicBool,
}

impl<const N: usize, const M: usize> ScratchBuffer<N, M> {
    pub const fn new() -> Self {
        assert!(N <= M);
        ScratchBuffer {
            data: UnsafeCell::new([0u8; M]),
            used: AtomicBool::new(false),
        }
    }

    pub fn take<'a>(&'a self) -> Option<ScratchBufferHandle<'a>> {
        let used = self.used.swap(true, Ordering::SeqCst);
        if !used {
            // SAFETY: we have locked the buffer with 'used'.
            let data = unsafe { &mut *self.data.get() };
            Some(ScratchBufferHandle {
                data: Some(data),
                view: N,
                used: &self.used,
            })
        } else {
            None
        }
    }
}

unsafe impl<const N: usize, const M: usize> Send for ScratchBuffer<N, M> {}
unsafe impl<const N: usize, const M: usize> Sync for ScratchBuffer<N, M> {}

pub struct ScratchBufferHandle<'a> {
    data: Option<&'a mut [u8]>,
    view: usize,
    used: &'a AtomicBool,
}

impl ScratchBufferHandle<'_> {
    /// The whole buffer, past what the handle dereferences to.
    pub fn whole(&mut self) -> &mut [u8] {
        self.data.as_mut().unwrap()
    }
}

impl Deref for ScratchBufferHandle<'_> {
    type Target = [u8];

    fn deref(&self) -> &Self::Target {
        &self.data.as_ref().unwrap()[..self.view]
    }
}

impl DerefMut for ScratchBufferHandle<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.data.as_mut().unwrap()[..self.view]
    }
}

impl<'a> Drop for ScratchBufferHandle<'a> {
    fn drop(&mut self) {
        self.data = None;
        self.used.store(false, Ordering::SeqCst);
    }
}
