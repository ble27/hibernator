//! Native readers. Only memory and process enumeration are required for a poll.

use hib_core::{
    AppMediaTarget, AudioReading, CameraReading, Config, MediaSnapshot, MemoryReading, PipReading,
    PowerReading, ProcessDevReading, ProcessRecord, SystemReading, VSCODE_BUNDLE_ID, WorkSnapshot,
    canonical_bundle_id, is_webkit_identity,
};
use hib_macos::AppSample;
use std::collections::HashMap;

use super::{Running, Sampler, front_name};

impl Sampler {
    pub(crate) fn read(&mut self, config: &Config) -> Result<SystemReading, String> {
        let memory = hib_macos::read_memory().map_err(|_| "can't read memory")?;
        let (apps, processes) =
            hib_macos::apps::read_apps_and_processes().map_err(|_| "can't read apps")?;
        let front = hib_macos::read_front_app().and_then(|app| front_name(config, &app.id));
        let windows = hib_macos::read_windows()
            .ok()
            .filter(|sample| sample.list_available);

        // Include unlisted apps for attribution of audio, but only inspect files
        // and sockets of listed apps. Combine multiple instances of one bundle.
        let mut groups: HashMap<&str, Vec<&AppSample>> = HashMap::new();
        for app in &apps {
            groups.entry(&app.id).or_default().push(app);
        }
        let media = MediaSnapshot {
            audio: hib_macos::read_audio().map_or(AudioReading::Failed, |s| {
                AudioReading::Available(s.readings())
            }),
            camera: hib_macos::read_camera().map_or(CameraReading::Failed, |s| s.reading()),
            power: hib_macos::read_power().map_or(PowerReading::Failed, |s| {
                PowerReading::Available(s.readings())
            }),
            pip: windows
                .as_ref()
                .map_or_else(PipReading::hidden, |sample| PipReading {
                    showing: sample.pip.showing,
                    owned_by_other_process: sample.pip.owned_by_other_process,
                    owner_pid: sample.pip.owner_pid,
                }),
            apps: groups
                .iter()
                .map(|(&id, group)| AppMediaTarget {
                    id: id.to_owned(),
                    pids: group
                        .iter()
                        .flat_map(|app| app.processes.iter().map(|p| p.pid))
                        .collect(),
                })
                .collect(),
            webkit_pids: processes
                .iter()
                .filter(|p| is_webkit_identity(&p.program.to_string_lossy()))
                .map(|p| p.pid)
                .collect(),
        };
        let readings = config
            .apps
            .iter()
            .map(|listed| {
                self.app(listed, &media, |target| {
                    let group = &groups[listed.id.as_str()];
                    let visible = windows.as_ref().and_then(|sample| {
                        sample
                            .apps
                            .iter()
                            .find(|app| {
                                canonical_bundle_id(&app.id) == canonical_bundle_id(&listed.id)
                            })
                            .map(|app| app.visible)
                    });
                    Running {
                        ram_bytes: group.iter().map(|app| app.ram_bytes).sum(),
                        partial: group.iter().any(|app| app.partial),
                        visible,
                        work: WorkSnapshot {
                            files: hib_macos::inspect_downloads(&target.pids),
                            sockets: hib_macos::inspect_sockets(&target.pids),
                            power: media.power.clone(),
                            processes: if listed.id == VSCODE_BUNDLE_ID {
                                dev_processes(group, &processes)
                            } else {
                                Ok(Vec::new())
                            },
                            queued_checks: 0,
                        },
                    }
                })
            })
            .collect();

        Ok(SystemReading {
            memory: MemoryReading {
                pressure_level: memory.pressure_level,
                swap_ins: memory.swap_ins,
                swap_outs: memory.swap_outs,
                page_size: memory.page_size,
                swap_used: memory.swap_used,
            },
            front,
            sleeping: false,
            apps: readings,
        })
    }
}

fn dev_processes(
    group: &[&AppSample],
    processes: &[ProcessRecord],
) -> Result<Vec<ProcessDevReading>, String> {
    let mut rows = Vec::new();
    for app in group {
        for (members, outside) in [(&app.processes, false), (&app.outside, true)] {
            for member in members {
                let record = processes
                    .iter()
                    .find(|p| p.pid == member.pid)
                    .ok_or("process tree unreadable")?;
                rows.push((record.pid, record.ppid, record.program.as_path(), outside));
            }
        }
    }
    hib_macos::read_dev_processes(&rows).map_err(|_| "process tree unreadable".into())
}
