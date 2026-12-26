//! Memory pressure, swap usage and swap counters.
//!
//! Poll these values. macOS skips processes under 10 MB when it sends memory
//! pressure events, so waiting for events does not work. Swap counters are in
//! pages. Apple silicon pages are 16 KB.

use std::ffi::CStr;
use std::fmt;
use std::io;
use std::mem::{self, MaybeUninit};
use std::ptr;

use mach2::host_info::HOST_VM_INFO64_COUNT;
use mach2::kern_return::KERN_SUCCESS;
use mach2::mach_host::host_statistics64;
use mach2::mach_init::mach_host_self;
use mach2::mach_port::mach_port_deallocate;
use mach2::traps::mach_task_self;
use mach2::vm_statistics::vm_statistics64;

/// One poll of memory pressure and swap.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct MemorySample {
    /// `kern.memorystatus_vm_pressure_level`: 1, 2 or 4.
    pub pressure_level: u32,
    /// Cumulative pages swapped in.
    pub swap_ins: u64,
    /// Cumulative pages swapped out.
    pub swap_outs: u64,
    /// Page size in bytes.
    pub page_size: u64,
    /// Swap currently used, in bytes.
    pub swap_used: u64,
    /// Swap total, in bytes.
    pub swap_total: u64,
}

/// A memory reading that could not be taken.
#[derive(Debug)]
pub struct MemoryError {
    message: String,
}

impl MemoryError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
        }
    }
}

impl fmt::Display for MemoryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for MemoryError {}

/// Read pressure, swap usage, swap counters and page size.
pub fn read_memory() -> Result<MemorySample, MemoryError> {
    let pressure_level = read_pressure_level()?;
    let swap = read_swap_usage()?;
    let (swap_ins, swap_outs) = read_swap_counters()?;
    let page_size = read_page_size()?;

    if !matches!(pressure_level, 1 | 2 | 4) {
        return Err(MemoryError::new(format!(
            "kern.memorystatus_vm_pressure_level returned {pressure_level}"
        )));
    }
    if page_size == 0 {
        return Err(MemoryError::new("page size is 0"));
    }

    Ok(MemorySample {
        pressure_level,
        swap_ins,
        swap_outs,
        page_size,
        swap_used: swap.xsu_used,
        swap_total: swap.xsu_total,
    })
}

fn read_pressure_level() -> Result<u32, MemoryError> {
    let value = sysctl_i32(c"kern.memorystatus_vm_pressure_level")?;
    u32::try_from(value).map_err(|_| {
        MemoryError::new(format!(
            "kern.memorystatus_vm_pressure_level returned {value}"
        ))
    })
}

fn read_swap_usage() -> Result<libc::xsw_usage, MemoryError> {
    sysctl_copy(c"vm.swapusage")
}

fn read_page_size() -> Result<u64, MemoryError> {
    sysctl_u64(c"hw.pagesize")
}

fn read_swap_counters() -> Result<(u64, u64), MemoryError> {
    // SAFETY: `mach_host_self` has no preconditions and returns a send right
    // for the current host.
    let host = unsafe { mach_host_self() };
    let mut stats = MaybeUninit::<vm_statistics64>::zeroed();
    let mut count = HOST_VM_INFO64_COUNT;
    // SAFETY: `stats` is writable for `count` integers, which is the size of
    // `vm_statistics64`, and both pointers stay valid for the call.
    let kr = unsafe {
        host_statistics64(
            host,
            libc::HOST_VM_INFO64,
            stats.as_mut_ptr().cast::<mach2::vm_types::integer_t>(),
            &mut count,
        )
    };
    // SAFETY: `host` is the send right from `mach_host_self`, and
    // `mach_task_self` names this task.
    let _ = unsafe { mach_port_deallocate(mach_task_self(), host) };

    if kr != KERN_SUCCESS {
        return Err(MemoryError::new(format!(
            "host_statistics64 failed with {kr}"
        )));
    }

    let needed = swap_counter_count();
    if count < needed {
        return Err(MemoryError::new(format!(
            "host_statistics64 returned {count} integers, need {needed}"
        )));
    }

    // SAFETY: the call succeeded and filled at least the swap counter fields.
    let stats = unsafe { stats.assume_init() };
    Ok((stats.swapins, stats.swapouts))
}

fn swap_counter_count() -> u32 {
    let bytes = mem::offset_of!(vm_statistics64, swapouts) + mem::size_of_val(&0u64);
    u32::try_from(bytes / mem::size_of::<i32>()).unwrap_or(u32::MAX)
}

fn sysctl_i32(name: &CStr) -> Result<i32, MemoryError> {
    sysctl_copy(name)
}

fn sysctl_u64(name: &CStr) -> Result<u64, MemoryError> {
    sysctl_copy(name)
}

fn sysctl_copy<T: Copy>(name: &CStr) -> Result<T, MemoryError> {
    let mut value = MaybeUninit::<T>::zeroed();
    let mut size = mem::size_of::<T>();
    // SAFETY: `value` is writable for `size` bytes, `name` is a C string, and
    // every pointer stays valid for the call. A null `newp` means read-only.
    let rc = unsafe {
        libc::sysctlbyname(
            name.as_ptr(),
            value.as_mut_ptr().cast(),
            &mut size,
            ptr::null_mut(),
            0,
        )
    };
    if rc != 0 {
        return Err(MemoryError::new(format!(
            "sysctlbyname({}) failed: {}",
            name.to_string_lossy(),
            io::Error::last_os_error()
        )));
    }
    if size != mem::size_of::<T>() {
        return Err(MemoryError::new(format!(
            "{} returned {size} bytes, expected {}",
            name.to_string_lossy(),
            mem::size_of::<T>()
        )));
    }
    // SAFETY: sysctlbyname filled `size_of::<T>()` bytes.
    Ok(unsafe { value.assume_init() })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn memory_pressure_level_is_1_2_or_4() {
        let sample = read_memory().expect("memory reading");
        assert!(
            matches!(sample.pressure_level, 1 | 2 | 4),
            "pressure level {}",
            sample.pressure_level
        );
    }

    #[test]
    fn memory_swap_used_is_at_most_total() {
        let sample = read_memory().expect("memory reading");
        assert!(
            sample.swap_used <= sample.swap_total,
            "swap used {} > total {}",
            sample.swap_used,
            sample.swap_total
        );
    }

    #[test]
    fn memory_swap_counters_do_not_go_backwards() {
        let first = read_memory().expect("first memory reading");
        thread::sleep(Duration::from_millis(50));
        let second = read_memory().expect("second memory reading");
        assert!(
            second.swap_ins >= first.swap_ins,
            "swap_ins went from {} to {}",
            first.swap_ins,
            second.swap_ins
        );
        assert!(
            second.swap_outs >= first.swap_outs,
            "swap_outs went from {} to {}",
            first.swap_outs,
            second.swap_outs
        );
    }
}
