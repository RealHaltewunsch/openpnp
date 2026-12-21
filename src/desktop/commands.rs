use std::path::PathBuf;

use eframe::egui;

use super::Desktop;
use crate::dock::MainPanel;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum AppCommand {
    OpenJob,
    OpenPath(PathBuf),
    SaveCopy,
    DiscardChanges,
    Simulate { with_measurements: bool },
    RecoverLiveJob,
    RunOnMachine,
    OpenCamera,
    SelectConfiguration,
    OpenMachineSetup,
    ExportSimulation,
    CancelLiveRun,
    DismissError,
    ShowPanel(MainPanel),
    ResetLayout,
}

impl AppCommand {
    pub(super) fn apply(self, app: &mut Desktop, ctx: &egui::Context) {
        match self {
            Self::OpenJob => app.select_file(),
            Self::OpenPath(path) => app.request_open(path),
            Self::SaveCopy => {
                app.save_copy();
            }
            Self::DiscardChanges => app.discard_edits(),
            Self::Simulate { with_measurements } => {
                app.simulate_job(ctx, with_measurements);
            }
            Self::RecoverLiveJob => {
                #[cfg(feature = "controller")]
                app.recover_live_job();
            }
            Self::RunOnMachine => app.start_live_run(ctx),
            Self::OpenCamera => app.open_camera_panel(ctx),
            Self::SelectConfiguration => app.select_config(ctx),
            Self::OpenMachineSetup => app.open_machine_setup(),
            Self::ExportSimulation => app.select_simulation_output(),
            Self::CancelLiveRun =>
            {
                #[cfg(feature = "controller")]
                if let Some(run) = &app.live_run {
                    run.cancel();
                }
            }
            Self::DismissError => app.error = None,
            Self::ShowPanel(panel) => {
                if panel == MainPanel::Camera {
                    app.open_camera_panel(ctx);
                } else {
                    app.focus_panel(panel);
                }
            }
            Self::ResetLayout => app.ui.dock.reset(),
        }
    }
}

#[derive(Default, Debug)]
pub(super) struct CommandQueue {
    commands: Vec<AppCommand>,
}

impl CommandQueue {
    pub(super) fn new() -> Self {
        Self::default()
    }

    pub(super) fn push(&mut self, command: AppCommand) {
        self.commands.push(command);
    }

    #[cfg(test)]
    pub(super) fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }

    pub(super) fn drain(&mut self) -> Vec<AppCommand> {
        std::mem::take(&mut self.commands)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_drains_commands_in_order() {
        let mut queue = CommandQueue::new();
        assert!(queue.is_empty());
        queue.push(AppCommand::OpenJob);
        queue.push(AppCommand::ShowPanel(MainPanel::Parts));
        queue.push(AppCommand::ResetLayout);
        assert!(!queue.is_empty());
        assert_eq!(
            queue.drain(),
            vec![
                AppCommand::OpenJob,
                AppCommand::ShowPanel(MainPanel::Parts),
                AppCommand::ResetLayout,
            ]
        );
        assert!(queue.is_empty());
    }

    #[test]
    fn dismiss_and_layout_commands_update_app_state() {
        let mut app = Desktop::default();
        let ctx = egui::Context::default();
        app.error = Some("problem".to_owned());
        AppCommand::DismissError.apply(&mut app, &ctx);
        assert!(app.error.is_none());

        AppCommand::ShowPanel(MainPanel::Parts).apply(&mut app, &ctx);
        assert!(app.ui.dock.contains(MainPanel::Parts));

        AppCommand::ResetLayout.apply(&mut app, &ctx);
        for panel in MainPanel::ALL {
            assert!(app.ui.dock.contains(panel));
        }
    }

    #[test]
    fn view_menu_commands_open_operational_panels() {
        let mut app = Desktop::default();
        let ctx = egui::Context::default();
        AppCommand::ShowPanel(MainPanel::Simulation).apply(&mut app, &ctx);
        assert!(app.ui.dock.contains(MainPanel::Simulation));
        AppCommand::ShowPanel(MainPanel::Camera).apply(&mut app, &ctx);
        assert!(app.ui.dock.contains(MainPanel::Camera));
        assert!(app.camera.is_open());
    }
}
