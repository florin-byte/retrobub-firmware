//! GB-312: what each region of the internal heap looks like.
//!
//! `heap_caps_get_free_size` and `heap_caps_get_largest_free_block` add up or compare all regions,
//! so they cannot tell a full region from a fragmented one. This walks the blocks of each region
//! (`heap_caps_walk`) and keeps, per region: its size, the free bytes, the largest free block, the
//! number of free and used blocks and how many free blocks fall in each size class. For one region
//! it can also keep a map: every free block of `HOLE` bytes or more, with what lies between them,
//! and every used block of that size.
//!
//! The walk runs with the region's lock held: the callback only counts into fixed storage.

use core::ffi::c_void;
use core::fmt::Write;

use arrayvec::ArrayVec;
use esp_idf_svc::sys;

/// Upper limits of the free-block size classes; the last class is everything above.
pub const CLASSES: [usize; 4] = [256, 1024, 4096, 16384];
/// A free block of at least this size is a hole of the map.
const HOLE: usize = 2048;

#[derive(Clone, Copy, Default)]
pub struct Region {
    pub start: usize,
    pub size: usize,
    pub free: usize,
    pub largest: usize,
    pub free_blocks: u16,
    pub used_blocks: u16,
    pub classes: [u16; 5],
}

/// A hole of the map, with the blocks between the previous hole (or the region's start) and it.
#[derive(Clone, Copy, Default)]
pub struct Hole {
    /// Offset of the hole from the region's start.
    pub offset: u32,
    pub size: u32,
    /// Used blocks before the hole, and their bytes.
    pub used_blocks: u16,
    pub used_bytes: u32,
    /// Bytes of free blocks smaller than a hole before it.
    pub small_free: u32,
}

#[derive(Default)]
pub struct Map {
    /// Start of the region to map.
    start: usize,
    pub holes: ArrayVec<Hole, 40>,
    /// Holes that did not fit in `holes`.
    pub dropped: u16,
    /// What follows the last hole.
    pub tail: Hole,
    /// Used blocks of `HOLE` bytes or more: (offset from the region's start, size).
    pub big_used: ArrayVec<(u32, u32), 48>,
    /// Such blocks that did not fit in `big_used`.
    pub big_dropped: u16,
}

#[derive(Default)]
pub struct Regions {
    pub list: ArrayVec<Region, 6>,
    map: Option<Map>,
}

unsafe extern "C" fn walker(
    heap: sys::walker_heap_into_t,
    block: sys::walker_block_info_t,
    user: *mut c_void,
) -> bool {
    let all = &mut *(user as *mut Regions);
    let start = heap.start as usize;
    let index = match all.list.iter().position(|r| r.start == start) {
        Some(index) => index,
        None => {
            let region = Region { start, size: (heap.end - heap.start) as usize, ..Default::default() };
            if all.list.try_push(region).is_err() {
                return true;
            }
            all.list.len() - 1
        }
    };
    let region = &mut all.list[index];
    if block.used {
        region.used_blocks = region.used_blocks.saturating_add(1);
    } else {
        region.free += block.size;
        region.largest = region.largest.max(block.size);
        region.free_blocks = region.free_blocks.saturating_add(1);
        let class = CLASSES.iter().position(|limit| block.size < *limit).unwrap_or(CLASSES.len());
        region.classes[class] = region.classes[class].saturating_add(1);
    }
    if let Some(map) = all.map.as_mut().filter(|map| map.start == start) {
        if block.used {
            map.tail.used_blocks = map.tail.used_blocks.saturating_add(1);
            map.tail.used_bytes += block.size as u32;
            if block.size >= HOLE {
                let offset = (block.ptr as usize).wrapping_sub(start) as u32;
                if map.big_used.try_push((offset, block.size as u32)).is_err() {
                    map.big_dropped = map.big_dropped.saturating_add(1);
                }
            }
        } else if block.size < HOLE {
            map.tail.small_free += block.size as u32;
        } else {
            let hole = Hole {
                offset: (block.ptr as usize).wrapping_sub(start) as u32,
                size: block.size as u32,
                ..map.tail
            };
            if map.holes.try_push(hole).is_err() {
                map.dropped = map.dropped.saturating_add(1);
            }
            map.tail = Hole::default();
        }
    }
    true
}

/// The regions of the internal, byte-addressable heap.
pub fn regions() -> Regions {
    let mut all = Regions::default();
    walk(&mut all);
    all
}

/// The same, with the map of the largest region.
pub fn regions_with_map() -> (Regions, Option<Map>) {
    // The regions first: which one is the largest is not known before a walk.
    let first = regions();
    let Some(largest) = first.list.iter().max_by_key(|r| r.size) else { return (first, None) };
    let mut all = Regions { map: Some(Map { start: largest.start, ..Default::default() }), ..Default::default() };
    walk(&mut all);
    let map = all.map.take();
    (all, map)
}

fn walk(all: &mut Regions) {
    let caps = sys::MALLOC_CAP_INTERNAL | sys::MALLOC_CAP_8BIT;
    unsafe { sys::heap_caps_walk(caps, Some(walker), all as *mut Regions as *mut c_void) };
}

impl Region {
    /// "start size free largest free-blocks used-blocks classes", for the memory log.
    pub fn write_long(&self, out: &mut impl Write) -> core::fmt::Result {
        write!(
            out,
            "start={:#x} size={} free={} largest={} nfree={} nused={} classes={}/{}/{}/{}/{}",
            self.start,
            self.size,
            self.free,
            self.largest,
            self.free_blocks,
            self.used_blocks,
            self.classes[0],
            self.classes[1],
            self.classes[2],
            self.classes[3],
            self.classes[4],
        )
    }

    /// "size/free/largest/free-blocks", for the crash report's short message.
    pub fn write_short(&self, out: &mut impl Write) -> core::fmt::Result {
        write!(out, "{}/{}/{}/{}", self.size, self.free, self.largest, self.free_blocks)
    }
}

impl Map {
    pub fn start(&self) -> usize {
        self.start
    }

    /// One item per hole: "u<used blocks>:<used bytes>+<small free bytes> f<size>@<offset>".
    pub fn write(&self, out: &mut impl Write) -> core::fmt::Result {
        for hole in &self.holes {
            write!(
                out,
                "u{}:{}+{} f{}@{} ",
                hole.used_blocks, hole.used_bytes, hole.small_free, hole.size, hole.offset
            )?;
        }
        write!(out, "u{}:{}+{} end", self.tail.used_blocks, self.tail.used_bytes, self.tail.small_free)?;
        if self.dropped != 0 {
            write!(out, " (+{} holes not listed)", self.dropped)?;
        }
        Ok(())
    }

    /// The used blocks of 2 KB or more, in address order: "<size>@<offset>".
    pub fn write_big_used(&self, out: &mut impl Write) -> core::fmt::Result {
        for (offset, size) in &self.big_used {
            write!(out, "{}@{} ", size, offset)?;
        }
        write!(out, "end")?;
        if self.big_dropped != 0 {
            write!(out, " (+{} blocks not listed)", self.big_dropped)?;
        }
        Ok(())
    }
}

/// GB-314: the largest region at one step of the start-up, kept until the card can be written.
pub struct Stage {
    name: &'static str,
    used: u32,
    used_blocks: u16,
    big_used: ArrayVec<(u32, u32), 14>,
}

static STAGES: std::sync::Mutex<ArrayVec<Stage, 14>> = std::sync::Mutex::new(ArrayVec::new_const());

/// Note the largest region as it is now, under `name`. The used blocks are in the order they were
/// allocated in while the region has never freed anything, so a block first shows at the step that
/// made it.
pub fn stage(name: &'static str) {
    let (regions, map) = regions_with_map();
    let Some(map) = map else { return };
    let Some(region) = regions.list.iter().find(|r| r.start == map.start) else { return };
    let stage = Stage {
        name,
        used: (region.size - region.free) as u32,
        used_blocks: region.used_blocks,
        big_used: map.big_used.iter().copied().take(14).collect(),
    };
    if let Ok(mut stages) = STAGES.lock() {
        let _ = stages.try_push(stage);
    }
}

/// Write the noted steps, once: "stage.<name> used=<bytes> blocks=<n> big <size>@<offset> ...".
pub fn write_stages(out: &mut impl Write) -> core::fmt::Result {
    let Ok(mut stages) = STAGES.lock() else { return Ok(()) };
    for stage in stages.iter() {
        write!(out, "0 stage.{} used={} blocks={} big", stage.name, stage.used, stage.used_blocks)?;
        for (offset, size) in &stage.big_used {
            write!(out, " {}@{}", size, offset)?;
        }
        writeln!(out)?;
    }
    stages.clear();
    Ok(())
}
