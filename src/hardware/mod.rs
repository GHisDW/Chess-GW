//! Hardware detection.
//!
//! IMPLEMENTED: installed/available system RAM on Linux, read from
//! `/proc/meminfo`, which reports real measured values from the kernel.
//!
//! NOT IMPLEMENTED (first prototype): Windows/macOS RAM detection, and all
//! GPU/VRAM detection on every platform. These are stubbed and clearly
//! return `None`/an explanatory status rather than inventing numbers — see
//! Section 8 of the project spec ("Never invent hardware specifications").
//! A real implementation would shell out to platform APIs (e.g.
//! `GlobalMemoryStatusEx` on Windows, `sysctl` on macOS, and a Vulkan/DXGI
//! query for GPU/VRAM), which needs per-platform testing this environment
//! cannot do (see docs/ARCHITECTURE.md).

use std::fs;

#[derive(Debug, Clone)]
pub struct MemoryInfo {
    pub total_mb: u64,
    pub available_mb: u64,
}

#[derive(Debug, Clone)]
pub enum MemoryDetection {
    Measured(MemoryInfo),
    Unsupported { reason: String },
}

pub fn detect_system_memory() -> MemoryDetection {
    if cfg!(target_os = "linux") {
        match fs::read_to_string("/proc/meminfo") {
            Ok(contents) => parse_proc_meminfo(&contents),
            Err(e) => MemoryDetection::Unsupported {
                reason: format!("could not read /proc/meminfo: {e}"),
            },
        }
    } else {
        MemoryDetection::Unsupported {
            reason: "RAM detection is only implemented for Linux in this prototype; \
                     Windows and macOS support is NOT IMPLEMENTED yet."
                .to_string(),
        }
    }
}

fn parse_proc_meminfo(contents: &str) -> MemoryDetection {
    let mut total_kb = None;
    let mut available_kb = None;
    for line in contents.lines() {
        if let Some(rest) = line.strip_prefix("MemTotal:") {
            total_kb = parse_kb_value(rest);
        } else if let Some(rest) = line.strip_prefix("MemAvailable:") {
            available_kb = parse_kb_value(rest);
        }
    }
    match (total_kb, available_kb) {
        (Some(total), Some(avail)) => MemoryDetection::Measured(MemoryInfo {
            total_mb: total / 1024,
            available_mb: avail / 1024,
        }),
        _ => MemoryDetection::Unsupported {
            reason: "MemTotal/MemAvailable not found in /proc/meminfo".to_string(),
        },
    }
}

fn parse_kb_value(rest: &str) -> Option<u64> {
    rest.trim().split_whitespace().next()?.parse().ok()
}

#[derive(Debug, Clone)]
pub enum GpuDetection {
    /// Always returned in this prototype. GPU/VRAM detection is NOT
    /// IMPLEMENTED — see module docs above. GPU memory stays entirely
    /// optional per the project spec regardless of this status.
    NotImplemented,
}

pub fn detect_gpu() -> GpuDetection {
    GpuDetection::NotImplemented
}

/// Convenience accessor used by the engine to clamp its memory budget
/// request: returns measured available RAM in MB, or `None` if detection
/// is unsupported on this platform (see `detect_system_memory`).
pub fn detect_system_memory_available_mb() -> Option<u64> {
    match detect_system_memory() {
        MemoryDetection::Measured(info) => Some(info.available_mb),
        MemoryDetection::Unsupported { .. } => None,
    }
}

/// Human-readable hardware summary for the "Display hardware information"
/// step of the launch experience (project spec Section 4).
pub fn summary() -> String {
    let mem = match detect_system_memory() {
        MemoryDetection::Measured(info) => {
            format!("RAM: {} MB total, {} MB available (measured)", info.total_mb, info.available_mb)
        }
        MemoryDetection::Unsupported { reason } => format!("RAM: unknown ({reason})"),
    };
    let gpu = match detect_gpu() {
        GpuDetection::NotImplemented => "GPU: detection not implemented in this prototype (optional)".to_string(),
    };
    format!("{mem}\n{gpu}")
}
