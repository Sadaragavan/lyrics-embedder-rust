//! What this computer can offer a batch run, and how many songs it should work on at once.
//!
//! Lyric lookups mostly wait on servers, so the limits that matter on a modest laptop are
//! memory (Windows and the web view already use a lot of it) and having few CPU threads left
//! for the interface while a batch runs.

use serde::{Deserialize, Serialize};

/// The most songs a batch may work on at once, whatever is asked for.
pub const MAX_PARALLEL_TRACKS: usize = 8;
/// Used when the interface does not say.
pub const DEFAULT_PARALLEL_TRACKS: usize = 2;

/// Below this much memory, running many songs at once starts to slow the whole computer.
const LOW_MEMORY_MB: u64 = 6 * 1024;
/// A 4GB computer reports a little under 4GB as usable.
const VERY_LOW_MEMORY_MB: u64 = 4500;
const LOW_FREE_MEMORY_MB: u64 = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MachineProfile {
    /// Threads the program may run on at once.
    pub logical_cores: usize,
    pub total_memory_mb: Option<u64>,
    pub free_memory_mb: Option<u64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchSpeedOption {
    pub id: String,
    pub label: String,
    pub parallel_tracks: usize,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct BatchPlan {
    pub machine: MachineProfile,
    pub options: Vec<BatchSpeedOption>,
    /// The most songs a batch may work on at once; the slider's upper end.
    pub max_parallel_tracks: usize,
    pub recommended_id: String,
    /// Why the recommendation is what it is, in a sentence.
    pub reason: String,
}

pub fn clamp_parallel(requested: Option<usize>) -> usize {
    requested
        .unwrap_or(DEFAULT_PARALLEL_TRACKS)
        .clamp(1, MAX_PARALLEL_TRACKS)
}

pub fn detect() -> MachineProfile {
    let (total, free) = read_memory_mb();
    MachineProfile {
        logical_cores: std::thread::available_parallelism().map_or(1, |n| n.get()),
        total_memory_mb: total,
        free_memory_mb: free,
    }
}

/// Total and free memory in megabytes, where the system can say.
#[cfg(target_os = "windows")]
fn read_memory_mb() -> (Option<u64>, Option<u64>) {
    #[repr(C)]
    struct MemoryStatusEx {
        length: u32,
        memory_load: u32,
        total_phys: u64,
        avail_phys: u64,
        total_page_file: u64,
        avail_page_file: u64,
        total_virtual: u64,
        avail_virtual: u64,
        avail_extended_virtual: u64,
    }

    #[link(name = "kernel32")]
    extern "system" {
        fn GlobalMemoryStatusEx(buffer: *mut MemoryStatusEx) -> i32;
    }

    let mut status = MemoryStatusEx {
        length: std::mem::size_of::<MemoryStatusEx>() as u32,
        memory_load: 0,
        total_phys: 0,
        avail_phys: 0,
        total_page_file: 0,
        avail_page_file: 0,
        total_virtual: 0,
        avail_virtual: 0,
        avail_extended_virtual: 0,
    };
    // SAFETY: `status` is a correctly sized buffer whose `length` field is set, as the call
    // requires, and it outlives the call.
    let ok = unsafe { GlobalMemoryStatusEx(&mut status) } != 0;
    if ok {
        (
            Some(status.total_phys / (1024 * 1024)),
            Some(status.avail_phys / (1024 * 1024)),
        )
    } else {
        (None, None)
    }
}

#[cfg(not(target_os = "windows"))]
fn read_memory_mb() -> (Option<u64>, Option<u64>) {
    std::fs::read_to_string("/proc/meminfo")
        .map(|text| parse_meminfo(&text))
        .unwrap_or((None, None))
}

/// Reads "MemTotal" and "MemAvailable" (in kB) from the text of /proc/meminfo.
#[cfg(not(target_os = "windows"))]
fn parse_meminfo(text: &str) -> (Option<u64>, Option<u64>) {
    let field = |name: &str| {
        text.lines()
            .find_map(|line| line.strip_prefix(name)?.strip_prefix(':'))
            .and_then(|rest| rest.split_whitespace().next()?.parse::<u64>().ok())
            .map(|kb| kb / 1024)
    };
    (field("MemTotal"), field("MemAvailable"))
}

fn option(id: &str, label: &str, parallel_tracks: usize, description: &str) -> BatchSpeedOption {
    BatchSpeedOption {
        id: id.to_string(),
        label: label.to_string(),
        parallel_tracks,
        description: description.to_string(),
    }
}

/// The ways this machine could run a batch, and which one suits it. Unknown memory is
/// treated as low, since a wrong guess that way only makes a run slower.
pub fn plan_for(machine: MachineProfile) -> BatchPlan {
    let cores = machine.logical_cores.max(1);
    let low_memory = machine.total_memory_mb.is_none_or(|m| m < LOW_MEMORY_MB);
    let very_low_memory = machine
        .total_memory_mb
        .is_some_and(|m| m < VERY_LOW_MEMORY_MB);
    let crowded = machine
        .free_memory_mb
        .is_some_and(|m| m < LOW_FREE_MEMORY_MB);

    let mut balanced = cores.clamp(2, 4);
    if cores <= 2 || low_memory {
        balanced = 2;
    }
    let mut fast = (cores * 2).clamp(3, MAX_PARALLEL_TRACKS);
    if cores <= 2 || low_memory {
        fast = fast.min(4);
    }

    let (recommended_id, reason) = if very_low_memory || crowded {
        (
            "gentle",
            "This computer has little free memory, so one song at a time keeps it responsive.",
        )
    } else if cores <= 2 || low_memory {
        (
            "balanced",
            "A modest computer: two songs at a time is faster than one without crowding it.",
        )
    } else {
        (
            "balanced",
            "Plenty of memory and processor threads: a few songs at a time keeps it fast and smooth.",
        )
    };

    BatchPlan {
        machine,
        options: vec![
            option(
                "gentle",
                "Gentle",
                1,
                "One song at a time. Slowest, lightest on memory and on the lyric services.",
            ),
            option(
                "balanced",
                "Balanced",
                balanced,
                "Several songs at once while leaving the computer free for other work.",
            ),
            option(
                "fast",
                "Fast",
                fast,
                "As many songs at once as this computer suits. The app may feel slower, and some lyric services may refuse requests that arrive too quickly.",
            ),
        ],
        max_parallel_tracks: MAX_PARALLEL_TRACKS,
        recommended_id: recommended_id.to_string(),
        reason: reason.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn machine(cores: usize, total_mb: Option<u64>, free_mb: Option<u64>) -> MachineProfile {
        MachineProfile {
            logical_cores: cores,
            total_memory_mb: total_mb,
            free_memory_mb: free_mb,
        }
    }

    fn widths(plan: &BatchPlan) -> Vec<usize> {
        plan.options.iter().map(|o| o.parallel_tracks).collect()
    }

    #[test]
    fn an_eight_thread_laptop_with_8gb_gets_a_full_range() {
        let plan = plan_for(machine(8, Some(7600), Some(3500)));
        assert_eq!(widths(&plan), [1, 4, 8]);
        assert_eq!(plan.recommended_id, "balanced");
    }

    #[test]
    fn a_dual_core_with_8gb_is_held_to_two_and_four() {
        let plan = plan_for(machine(2, Some(7600), Some(3000)));
        assert_eq!(widths(&plan), [1, 2, 4]);
        assert_eq!(plan.recommended_id, "balanced");
    }

    #[test]
    fn a_4gb_computer_is_advised_to_go_gently() {
        let plan = plan_for(machine(2, Some(3500), Some(900)));
        assert_eq!(widths(&plan), [1, 2, 4]);
        assert_eq!(plan.recommended_id, "gentle");
    }

    #[test]
    fn a_crowded_computer_is_advised_to_go_gently_whatever_its_size() {
        let plan = plan_for(machine(8, Some(16_000), Some(600)));
        assert_eq!(plan.recommended_id, "gentle");
    }

    #[test]
    fn unknown_memory_is_treated_as_low_and_options_always_rise() {
        for cores in 1..=32 {
            for total in [None, Some(2000), Some(4000), Some(8000), Some(32_000)] {
                let plan = plan_for(machine(cores, total, None));
                let w = widths(&plan);
                assert!(
                    w[0] < w[1] && w[1] < w[2],
                    "{cores} cores, {total:?}: {w:?}"
                );
                assert!(w[2] <= MAX_PARALLEL_TRACKS);
                assert_eq!(plan.max_parallel_tracks, MAX_PARALLEL_TRACKS);
                assert!(plan.options.iter().any(|o| o.id == plan.recommended_id));
            }
        }
        assert_eq!(widths(&plan_for(machine(16, None, None))), [1, 2, 4]);
    }

    #[test]
    fn requests_are_kept_within_bounds() {
        assert_eq!(clamp_parallel(None), DEFAULT_PARALLEL_TRACKS);
        assert_eq!(clamp_parallel(Some(0)), 1);
        assert_eq!(clamp_parallel(Some(3)), 3);
        assert_eq!(clamp_parallel(Some(99)), MAX_PARALLEL_TRACKS);
    }

    #[cfg(not(target_os = "windows"))]
    #[test]
    fn memory_is_read_from_meminfo_text() {
        let text =
            "MemTotal:        7864320 kB\nMemFree:          100 kB\nMemAvailable:    3145728 kB\n";
        assert_eq!(parse_meminfo(text), (Some(7680), Some(3072)));
        assert_eq!(parse_meminfo("nothing useful"), (None, None));
    }

    #[test]
    fn this_machine_reports_at_least_one_thread() {
        assert!(detect().logical_cores >= 1);
    }
}
