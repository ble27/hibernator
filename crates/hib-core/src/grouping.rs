//! Group processes under the app they belong to.
//!
//! A process belongs to an app if it descends from the app's main process and
//! its program is inside the app bundle. VS Code's extension programs also
//! count. Other descendants are listed separately as outside processes.
//! Paths are compared by folder, so `Chrome.app` does not match `Chrome.app.old`.

use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

use crate::limits::{SAFARI_BUNDLE_ID, VSCODE_BUNDLE_ID};

/// One process at one moment. Start time is carried because a PID can be reused.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProcessRecord {
    pub pid: u32,
    pub ppid: u32,
    pub start_sec: u64,
    pub start_usec: u64,
    pub program: PathBuf,
    pub resident_bytes: u64,
}

/// One running app, before its processes are grouped.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AppGroup {
    pub bundle_id: String,
    pub bundle_path: PathBuf,
    pub main_pid: u32,
    /// Extra folders whose programs still count as the app, such as VS Code extensions.
    pub extra_roots: Vec<PathBuf>,
}

/// Processes that belong to one app, plus descendants that sit outside it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct GroupedApp {
    pub processes: Vec<ProcessRecord>,
    pub outside: Vec<ProcessRecord>,
    pub ram_bytes: u64,
    pub partial: bool,
}

/// Extra program folders that count as this app. VS Code uses `home/.vscode/extensions`.
pub fn extra_program_roots(bundle_id: &str, home: Option<&Path>) -> Vec<PathBuf> {
    if bundle_id == VSCODE_BUNDLE_ID
        && let Some(home) = home
    {
        vec![home.join(".vscode").join("extensions")]
    } else {
        Vec::new()
    }
}

/// Group `processes` under `app`. Returns `None` when the main process is missing.
pub fn group_app(app: &AppGroup, processes: &[ProcessRecord]) -> Option<GroupedApp> {
    let by_pid: HashMap<u32, &ProcessRecord> = processes
        .iter()
        .map(|process| (process.pid, process))
        .collect();
    let main = *by_pid.get(&app.main_pid)?;
    let descendants = descendants_of(main, processes, &by_pid);
    let partial = app.bundle_id == SAFARI_BUNDLE_ID;

    if partial {
        return Some(GroupedApp {
            ram_bytes: main.resident_bytes,
            processes: vec![main.clone()],
            outside: descendants.into_iter().cloned().collect(),
            partial: true,
        });
    }

    let mut belonging = vec![main.clone()];
    let mut outside = Vec::new();
    for process in descendants {
        if belongs_to_app(process, app) {
            belonging.push(process.clone());
        } else {
            outside.push(process.clone());
        }
    }

    let ram_bytes = belonging.iter().map(|process| process.resident_bytes).sum();
    Some(GroupedApp {
        processes: belonging,
        outside,
        ram_bytes,
        partial: false,
    })
}

fn belongs_to_app(process: &ProcessRecord, app: &AppGroup) -> bool {
    path_is_inside(&process.program, &app.bundle_path)
        || app
            .extra_roots
            .iter()
            .any(|root| path_is_inside(&process.program, root))
}

/// True when `program` is `folder` or a path inside it. Compares folders, not text prefixes.
pub fn path_is_inside(program: &Path, folder: &Path) -> bool {
    program.starts_with(folder)
}

fn descendants_of<'a>(
    main: &'a ProcessRecord,
    processes: &'a [ProcessRecord],
    by_pid: &HashMap<u32, &'a ProcessRecord>,
) -> Vec<&'a ProcessRecord> {
    let mut children: HashMap<u32, Vec<&ProcessRecord>> = HashMap::new();
    for process in processes {
        if process.pid == main.pid {
            continue;
        }
        children.entry(process.ppid).or_default().push(process);
    }

    let mut found = Vec::new();
    let mut seen = HashSet::new();
    let mut queue = VecDeque::new();
    seen.insert(main.pid);
    queue.push_back(main);

    while let Some(parent) = queue.pop_front() {
        let Some(kids) = children.get(&parent.pid) else {
            continue;
        };
        for child in kids {
            if !seen.insert(child.pid) {
                continue;
            }
            if started_before(child, parent) {
                continue;
            }
            // A reused parent PID would make an older process look like the parent.
            if let Some(listed_parent) = by_pid.get(&child.ppid)
                && listed_parent.pid == parent.pid
                && started_before(child, listed_parent)
            {
                continue;
            }
            found.push(*child);
            queue.push_back(child);
        }
    }

    found
}

fn started_before(left: &ProcessRecord, right: &ProcessRecord) -> bool {
    (left.start_sec, left.start_usec) < (right.start_sec, right.start_usec)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn proc(
        pid: u32,
        ppid: u32,
        start_sec: u64,
        program: &str,
        resident_bytes: u64,
    ) -> ProcessRecord {
        ProcessRecord {
            pid,
            ppid,
            start_sec,
            start_usec: 0,
            program: PathBuf::from(program),
            resident_bytes,
        }
    }

    fn chrome_app() -> AppGroup {
        AppGroup {
            bundle_id: "com.google.Chrome".into(),
            bundle_path: PathBuf::from("/Apps/Chrome.app"),
            main_pid: 10,
            extra_roots: Vec::new(),
        }
    }

    #[test]
    fn grouping_includes_helpers_inside_the_bundle() {
        let processes = vec![
            proc(10, 1, 100, "/Apps/Chrome.app/Contents/MacOS/Chrome", 1000),
            proc(
                11,
                10,
                101,
                "/Apps/Chrome.app/Contents/Frameworks/Helper",
                200,
            ),
        ];
        let grouped = group_app(&chrome_app(), &processes).expect("chrome");
        assert_eq!(pids(&grouped.processes), vec![10, 11]);
        assert!(grouped.outside.is_empty());
        assert_eq!(grouped.ram_bytes, 1200);
        assert!(!grouped.partial);
    }

    #[test]
    fn grouping_chrome_app_does_not_match_chrome_app_old() {
        let processes = vec![
            proc(10, 1, 100, "/Apps/Chrome.app/Contents/MacOS/Chrome", 1000),
            proc(
                11,
                10,
                101,
                "/Apps/Chrome.app.old/Contents/MacOS/Chrome",
                50,
            ),
        ];
        let grouped = group_app(&chrome_app(), &processes).expect("chrome");
        assert_eq!(pids(&grouped.processes), vec![10]);
        assert_eq!(pids(&grouped.outside), vec![11]);
        assert_eq!(grouped.ram_bytes, 1000);
        assert!(!path_is_inside(
            Path::new("/Apps/Chrome.app.old/Contents/MacOS/Chrome"),
            Path::new("/Apps/Chrome.app"),
        ));
    }

    #[test]
    fn grouping_lists_an_outside_process_below_a_helper() {
        let processes = vec![
            proc(10, 1, 100, "/Apps/Chrome.app/Contents/MacOS/Chrome", 1000),
            proc(
                11,
                10,
                101,
                "/Apps/Chrome.app/Contents/Frameworks/Helper",
                200,
            ),
            proc(12, 11, 102, "/usr/bin/helper-tool", 30),
        ];
        let grouped = group_app(&chrome_app(), &processes).expect("chrome");
        assert_eq!(pids(&grouped.processes), vec![10, 11]);
        assert_eq!(pids(&grouped.outside), vec![12]);
        assert_eq!(grouped.ram_bytes, 1200);
    }

    #[test]
    fn grouping_ignores_a_bundle_process_that_does_not_descend_from_main() {
        let processes = vec![
            proc(10, 1, 100, "/Apps/Chrome.app/Contents/MacOS/Chrome", 1000),
            proc(
                99,
                1,
                90,
                "/Apps/Chrome.app/Contents/Frameworks/Helper",
                200,
            ),
        ];
        let grouped = group_app(&chrome_app(), &processes).expect("chrome");
        assert_eq!(pids(&grouped.processes), vec![10]);
        assert!(grouped.outside.is_empty());
    }

    #[test]
    fn grouping_counts_vscode_extension_programs() {
        let app = AppGroup {
            bundle_id: VSCODE_BUNDLE_ID.into(),
            bundle_path: PathBuf::from("/Apps/Visual Studio Code.app"),
            main_pid: 20,
            extra_roots: extra_program_roots(VSCODE_BUNDLE_ID, Some(Path::new("/Users/dev"))),
        };
        let processes = vec![
            proc(
                20,
                1,
                100,
                "/Apps/Visual Studio Code.app/Contents/MacOS/Electron",
                800,
            ),
            proc(
                21,
                20,
                101,
                "/Users/dev/.vscode/extensions/ms-python/python",
                40,
            ),
            proc(22, 20, 102, "/usr/local/bin/node", 25),
        ];
        let grouped = group_app(&app, &processes).expect("vscode");
        assert_eq!(pids(&grouped.processes), vec![20, 21]);
        assert_eq!(pids(&grouped.outside), vec![22]);
        assert_eq!(grouped.ram_bytes, 840);
    }

    #[test]
    fn grouping_safari_is_partial_main_process_only() {
        let app = AppGroup {
            bundle_id: SAFARI_BUNDLE_ID.into(),
            bundle_path: PathBuf::from("/Apps/Safari.app"),
            main_pid: 30,
            extra_roots: Vec::new(),
        };
        let processes = vec![
            proc(30, 1, 100, "/Apps/Safari.app/Contents/MacOS/Safari", 500),
            proc(
                31,
                30,
                101,
                "/Apps/Safari.app/Contents/Helpers/Safari Helper",
                80,
            ),
        ];
        let grouped = group_app(&app, &processes).expect("safari");
        assert_eq!(pids(&grouped.processes), vec![30]);
        assert_eq!(pids(&grouped.outside), vec![31]);
        assert_eq!(grouped.ram_bytes, 500);
        assert!(grouped.partial);
    }

    #[test]
    fn grouping_skips_a_child_that_started_before_its_parent() {
        let processes = vec![
            proc(10, 1, 100, "/Apps/Chrome.app/Contents/MacOS/Chrome", 1000),
            proc(
                11,
                10,
                50,
                "/Apps/Chrome.app/Contents/Frameworks/Helper",
                200,
            ),
        ];
        let grouped = group_app(&chrome_app(), &processes).expect("chrome");
        assert_eq!(pids(&grouped.processes), vec![10]);
        assert!(grouped.outside.is_empty());
    }

    fn pids(processes: &[ProcessRecord]) -> Vec<u32> {
        processes.iter().map(|process| process.pid).collect()
    }
}
