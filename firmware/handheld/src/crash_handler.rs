#![allow(static_mut_refs)]

use arrayvec::{ArrayString, ArrayVec};
use std::io::Write as _;
use std::{
    fmt::{Display, Write as _},
    mem::MaybeUninit,
    panic::PanicHookInfo,
};

const MAGIC_NUMBER: u32 = 0xDEADB011;

#[derive(Debug)]
struct CrashReport {
    magic: u32,
    panic: bool,
    crash: bool,
    backtrace: ArrayVec<usize, 64>,
    message: ArrayString<512>,
}

#[link_section = ".rtc_noinit"]
static mut REPORT: MaybeUninit<CrashReport> = MaybeUninit::uninit();

unsafe extern "C" {
    unsafe fn __real_esp_panic_handler(info: *mut core::ffi::c_void);
    fn gamebub_crash_reason(info: *const core::ffi::c_void) -> *const core::ffi::c_char;
    // GB-381: see `components/cwl/gamebub_crash.c`.
    fn gamebub_crash_capture(info: *const core::ffi::c_void);
    fn gamebub_crash_dump() -> *mut CrashDump;
}

const DUMP_MAGIC: u32 = 0xD0C0381;

#[repr(C)]
struct CrashTask {
    name: [u8; 12],
    stack_start: u32,
    stack_free: u32,
}

/// `gamebub_crash_dump_t`.
#[repr(C)]
struct CrashDump {
    magic: u32,
    regs: [u32; 20],
    stack_at: u32,
    stack_words: u32,
    stack: [u32; 384],
    tasks: u32,
    task: [CrashTask; 20],
}

#[no_mangle]
pub unsafe extern "C" fn __wrap_esp_panic_handler(info: *mut core::ffi::c_void) {
    let report = REPORT.assume_init_mut();
    report.magic = MAGIC_NUMBER;
    report.crash = true;

    // Reserve room for the reason and task even after a long Rust panic message (320: the failed
    // allocation's lines with the heap regions fit, GB-312).
    while report.message.len() > 320 {
        report.message.pop();
    }
    // Fixed-capacity RTC storage: no heap allocation or logger in the panic path.
    let _ = report.message.try_push_str("CRASH: ");
    append_c_string(&mut report.message, gamebub_crash_reason(info));
    let _ = report.message.try_push_str("; current task: ");
    append_c_string(
        &mut report.message,
        esp_idf_svc::sys::pcTaskGetName(core::ptr::null_mut()),
    );
    let _ = report.message.try_push_str("\n");

    // GB-381: the registers, the stack and the tasks' stacks.
    gamebub_crash_capture(info);

    let mut pc: u32 = 0;
    let mut sp: u32 = 0;
    let mut next_pc: u32 = 0;

    esp_idf_svc::sys::esp_backtrace_get_start(&mut pc, &mut sp, &mut next_pc);
    let mut frame = esp_idf_svc::sys::esp_backtrace_frame_t {
        pc,
        sp,
        next_pc,
        exc_frame: core::ptr::null_mut(),
    };

    while !report.backtrace.is_full() {
        if !esp_idf_svc::sys::esp_backtrace_get_next_frame(&mut frame) {
            break;
        }
        if frame.pc == 0 {
            break;
        }
        // Xtensa stuff
        let pc = (frame.pc & 0x3FFF_FFFF) | 0x4000_0000;
        report.backtrace.push(pc as usize);
    }

    __real_esp_panic_handler(info);
}

// Bound reads and writes even when the panic message exceeds the RTC buffer.
unsafe fn append_c_string(message: &mut ArrayString<512>, value: *const core::ffi::c_char) {
    if value.is_null() {
        let _ = message.try_push_str("(unknown)");
        return;
    }
    for i in 0..256 {
        let byte = *value.add(i) as u8;
        if byte == 0 {
            break;
        }
        let ch = if byte.is_ascii() { byte as char } else { '?' };
        if message.try_push(ch).is_err() {
            break;
        }
    }
}

fn get_location<'a>(info: &'a PanicHookInfo<'_>) -> &'a dyn Display {
    match info.location() {
        Some(location) => location,
        None => &"(unknown)",
    }
}

/// Notes a failed allocation in the crash report's message: running out of memory aborts without a
/// panic message, so the report then says how big the allocation was and what was free. The last
/// failure is kept, also one that was handled without a crash; the time tells them apart.
/// (Jeremy O'Brien's change c332b12 in neutralinsomniac/gamebub, with the time added.)
unsafe extern "C" fn alloc_failed(size: usize, caps: u32, _function_name: *const core::ffi::c_char) {
    let report = REPORT.assume_init_mut();
    let internal = esp_idf_svc::sys::MALLOC_CAP_INTERNAL;
    report.message.clear();
    let _ = write!(
        report.message,
        "allocation of {} B failed at {} ms (caps {:#x}): {} B free, largest block {} B\n",
        size,
        esp_idf_svc::sys::esp_timer_get_time() / 1000,
        caps,
        esp_idf_svc::sys::heap_caps_get_free_size(internal),
        esp_idf_svc::sys::heap_caps_get_largest_free_block(internal),
    );
    // GB-312: each region's size/free/largest free block/free blocks. Not from an interrupt: the
    // walk takes the heap lock.
    if esp_idf_svc::sys::xPortInIsrContext() == 0 {
        let regions = crate::heap_map::regions();
        let _ = report.message.try_push_str("regions");
        for region in &regions.list {
            let _ = report.message.try_push(' ');
            let _ = region.write_short(&mut report.message);
        }
        let _ = report.message.try_push_str("\n");
    }
}

/// Setup crash and panic handlers.
pub fn setup() {
    unsafe { esp_idf_svc::sys::heap_caps_register_failed_alloc_callback(Some(alloc_failed)) };
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let report = unsafe { REPORT.assume_init_mut() };
        if report.magic == MAGIC_NUMBER {
            default_hook(info);
            return;
        }
        report.magic = MAGIC_NUMBER;
        report.panic = true;

        let thread = std::thread::current();
        let thread_name = thread.name().unwrap_or_default();
        let _ = writeln!(
            report.message,
            "PANIC: thread '{}' at {}:\n{}",
            thread_name,
            get_location(info),
            info.payload_as_str().unwrap_or_default(),
        );
        // Default hook will print some stuff, then abort(), which calls above panic handler.
        default_hook(info);
    }));
}

fn write_crash(crash: &CrashReport) -> std::io::Result<()> {
    // GB-381: every crash is kept, up to 256 KB.
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open("/sdcard/crash-log.txt")?;
    if file.metadata()?.len() > 256 * 1024 {
        return Ok(());
    }
    writeln!(file, "\nCrash Report")?;
    writeln!(file, "  FW: {}", env!("CARGO_PKG_VERSION"))?;
    writeln!(file, "  HW: {}", crate::hwinfo::get_hardware_version())?;
    writeln!(file, "  Serial: {}", crate::hwinfo::get_serial_number())?;
    writeln!(file)?;

    writeln!(file, "Message:\n{}\n", &crash.message)?;

    writeln!(file, "Backtrace:")?;
    for (i, &pc) in crash.backtrace.iter().enumerate() {
        writeln!(file, "  #{i:3}: {pc:08X}")?;
    }

    // GB-381: what the C side kept.
    let dump = unsafe { &mut *gamebub_crash_dump() };
    if dump.magic == DUMP_MAGIC {
        dump.magic = 0;
        let r = &dump.regs;
        writeln!(file, "Registers: pc={:08X} ps={:08X} cause={} vaddr={:08X}", r[0], r[1], r[18], r[19])?;
        for (i, a) in r[2..18].iter().enumerate() {
            write!(file, " a{i}={a:08X}")?;
        }
        writeln!(file, "\nTasks:")?;
        for task in &dump.task[..(dump.tasks as usize).min(dump.task.len())] {
            let name: String = task.name.iter().take_while(|&&c| c != 0).map(|&c| c as char).collect();
            writeln!(file, "  {name:<12} stack at {:08X}, least free {}", task.stack_start, task.stack_free)?;
        }
        writeln!(file, "Stack from {:08X}:", dump.stack_at)?;
        for (i, row) in dump.stack[..(dump.stack_words as usize).min(dump.stack.len())].chunks(8).enumerate() {
            write!(file, "  {:08X}:", dump.stack_at + 32 * i as u32)?;
            for word in row {
                write!(file, " {word:08X}")?;
            }
            writeln!(file)?;
        }
    }

    Ok(())
}

/// Save a previous crash to a file.
pub fn maybe_persist() {
    let crash = unsafe { REPORT.assume_init_mut() };
    if crash.magic == MAGIC_NUMBER {
        match write_crash(crash) {
            Ok(()) => log::info!("Wrote crash log to sdcard"),
            Err(e) => log::warn!("Failed to write crash: {e}"),
        }
    }
    *crash = unsafe { std::mem::zeroed() };
}
