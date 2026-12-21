use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use openpnp::{
    configuration::Configuration,
    geometry::Side,
    job::{JobPlan, PlacementStateChange, load_job, write_simulated_job},
};

use crate::dock::DockLayout;
use crate::playback::Playback;
use crate::preview::Preview;

#[derive(Clone)]
pub(super) enum Navigation {
    Open(PathBuf),
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct StagedPlacement {
    pub(super) enabled: bool,
    pub(super) placed: bool,
}

#[derive(Default)]
pub(super) struct SessionState {
    pub(super) job: Option<(PathBuf, JobPlan)>,
    pub(super) error: Option<String>,
    pub(super) camera: crate::camera::CameraWindow,
    pub(super) edits: BTreeMap<usize, StagedPlacement>,
    pub(super) simulation: Option<Playback>,
    #[cfg(feature = "controller")]
    pub(super) live_run: Option<crate::live_run::LiveRun>,
    #[cfg(feature = "controller")]
    pub(super) setup_jog: Option<crate::setup::SetupJog>,
    pub(super) config_directory: Option<PathBuf>,
    pub(super) configuration: Option<Configuration>,
    #[cfg(feature = "controller")]
    pub(super) serial_port: String,
}

impl SessionState {
    pub(super) fn load_configuration(&mut self, directory: &Path) -> anyhow::Result<()> {
        let configuration = Configuration::load(directory)?;
        self.config_directory = Some(directory.to_path_buf());
        self.configuration = Some(configuration);
        Ok(())
    }

    /// Load a job into the session. Returns `true` when a job was loaded.
    /// UI-only resets (selection, search, preview) and focusing the Job panel
    /// stay with the desktop shell.
    pub(super) fn load(&mut self, path: PathBuf, saved_copy: bool) -> bool {
        match load_job(&path) {
            Ok(job) => {
                // A placement-only save keeps the same mark identities. If a
                // referenced board changed separately, do not mix the two jobs.
                let same_marks = saved_copy
                    && self.job.as_ref().is_some_and(|(_, source)| {
                        source.fiducials.len() == job.fiducials.len()
                            && source.fiducials.iter().zip(&job.fiducials).all(|(a, b)| {
                                a.holder_id == b.holder_id
                                    && a.fiducial_id == b.fiducial_id
                                    && a.pose == b.pose
                                    && a.side == b.side
                            })
                    });
                if !same_marks {
                    if saved_copy && self.camera.unexported() {
                        self.error = Some(format!(
                            "Saved {}. Its fiducials changed, so the original job remains open for measurement export.",
                            path.display()
                        ));
                        return false;
                    }
                    self.camera.reset_job();
                }
                self.job = Some((path, job));
                self.error = None;
                self.edits.clear();
                self.simulation = None;
                true
            }
            Err(error) => {
                self.error = Some(format!("{}\n{error:#}", path.display()));
                false
            }
        }
    }

    pub(super) fn staged_changes(&self, job: &JobPlan) -> Vec<PlacementStateChange> {
        self.edits
            .iter()
            .map(|(index, original)| {
                let row = &job.placements[*index];
                PlacementStateChange {
                    board_id: row.board_id.clone(),
                    placement_id: row.placement_id.clone(),
                    enabled: (row.enabled != original.enabled).then_some(row.enabled),
                    placed: (row.already_placed != original.placed).then_some(row.already_placed),
                }
            })
            .collect()
    }

    pub(super) fn export_simulation(&self, output: &Path) -> anyhow::Result<()> {
        let (Some((source, job)), Some(report)) = (&self.job, &self.simulation) else {
            anyhow::bail!("no simulation available")
        };
        anyhow::ensure!(
            report.can_export(),
            "pause after a simulated placement before exporting"
        );
        let mut changes = self.staged_changes(job);
        changes.extend_from_slice(report.completed_placements());
        write_simulated_job(source, output, &changes)
    }

    pub(super) fn stage(&mut self, index: usize, state: StagedPlacement) {
        let Some((_, job)) = &mut self.job else {
            return;
        };
        let row = &mut job.placements[index];
        let before = StagedPlacement {
            enabled: row.enabled,
            placed: row.already_placed,
        };
        if state != before {
            let original = self.edits.entry(index).or_insert(before);
            if *original == state {
                self.edits.remove(&index);
            }
            row.enabled = state.enabled;
            row.already_placed = state.placed;
            self.simulation = None;
        }
    }

    pub(super) fn discard_edits(&mut self) {
        if let Some((_, job)) = &mut self.job {
            for (index, original) in std::mem::take(&mut self.edits) {
                job.placements[index].enabled = original.enabled;
                job.placements[index].already_placed = original.placed;
            }
        }
        self.simulation = None;
    }
}

/// Persistent filters and row selections for the configuration panels.
#[derive(Default)]
pub(super) struct PanelState {
    search: BTreeMap<&'static str, String>,
    selected: BTreeMap<&'static str, String>,
    pub(super) machine_section: usize,
}

impl PanelState {
    pub(super) fn search_mut(&mut self, key: &'static str) -> &mut String {
        self.search.entry(key).or_default()
    }

    pub(super) fn selected(&self, key: &'static str) -> Option<&str> {
        self.selected.get(key).map(String::as_str)
    }

    pub(super) fn select(&mut self, key: &'static str, value: impl Into<String>) {
        self.selected.insert(key, value.into());
    }

    pub(super) fn clear(&mut self) {
        self.search.clear();
        self.selected.clear();
        self.machine_section = 0;
    }
}

#[derive(Default)]
pub(super) struct UiState {
    pub(super) dock: DockLayout,
    pub(super) search: String,
    pub(super) side: Option<Side>,
    pub(super) only_pending: bool,
    pub(super) selection: Option<usize>,
    pub(super) preview: Preview,
    pub(super) pending_navigation: Option<Navigation>,
    pub(super) panels: PanelState,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_configuration_and_keeps_old_configuration_on_error() {
        let fixtures = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src/test/resources/config/JobProcessorTest");
        let mut session = SessionState::default();
        session.load_configuration(&fixtures).unwrap();
        assert_eq!(
            session.config_directory.as_deref(),
            Some(fixtures.as_path())
        );
        assert!(session.configuration.is_some());

        let missing = tempfile::tempdir().unwrap();
        assert!(session.load_configuration(missing.path()).is_err());
        assert_eq!(
            session.config_directory.as_deref(),
            Some(fixtures.as_path())
        );
        assert!(session.configuration.is_some());
    }

    #[test]
    fn staging_can_be_reversed_without_creating_a_job_change() {
        let mut session = SessionState::default();
        assert!(session.load(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/EAT001/EAT001.job.xml"),
            false
        ));
        let index = session
            .job
            .as_ref()
            .unwrap()
            .1
            .placements
            .iter()
            .position(|row| row.enabled)
            .unwrap();
        session.stage(
            index,
            StagedPlacement {
                enabled: false,
                placed: true,
            },
        );
        assert_eq!(session.edits.len(), 1);
        assert!(session.job.as_ref().unwrap().1.placements[index].already_placed);

        session.stage(
            index,
            StagedPlacement {
                enabled: true,
                placed: false,
            },
        );
        assert!(session.edits.is_empty());
    }
}
