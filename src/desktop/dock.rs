//! Top-level workbench panels and the default dock layout.

use egui_dock::{DockState, NodeIndex, SurfaceIndex};

/// Top-level sections matching the Java `MainFrame` tabs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) enum MainPanel {
    #[default]
    Job,
    Panels,
    Boards,
    Parts,
    Packages,
    Vision,
    Feeders,
    MachineSetup,
    IssuesAndSolutions,
    Log,
    Simulation,
    LiveRun,
    Setup,
    Camera,
}

impl MainPanel {
    pub(super) const ALL: [Self; 14] = [
        Self::Job,
        Self::Panels,
        Self::Boards,
        Self::Parts,
        Self::Packages,
        Self::Vision,
        Self::Feeders,
        Self::MachineSetup,
        Self::IssuesAndSolutions,
        Self::Log,
        Self::Simulation,
        Self::LiveRun,
        Self::Setup,
        Self::Camera,
    ];

    pub(super) fn label(self) -> &'static str {
        match self {
            Self::Job => "Job",
            Self::Panels => "Panels",
            Self::Boards => "Boards",
            Self::Parts => "Parts",
            Self::Packages => "Packages",
            Self::Vision => "Vision",
            Self::Feeders => "Feeders",
            Self::MachineSetup => "Machine Setup",
            Self::IssuesAndSolutions => "Issues and Solutions",
            Self::Log => "Log",
            Self::Simulation => "Simulation",
            Self::LiveRun => "Live Run",
            Self::Setup => "Setup",
            Self::Camera => "Camera",
        }
    }
}

/// The main workbench dock layout.
#[derive(Clone, Debug)]
pub(super) struct DockLayout {
    state: DockState<MainPanel>,
}

impl Default for DockLayout {
    fn default() -> Self {
        Self::new()
    }
}

impl DockLayout {
    pub(super) fn new() -> Self {
        let mut state = DockState::new(vec![MainPanel::Job]);
        {
            let tree = state.main_surface_mut();
            let [job, _left] = tree.split_left(
                NodeIndex::root(),
                0.78,
                vec![MainPanel::Parts, MainPanel::Packages, MainPanel::Feeders],
            );
            let [job, _right] = tree.split_right(
                job,
                0.72,
                vec![
                    MainPanel::Boards,
                    MainPanel::Panels,
                    MainPanel::Vision,
                    MainPanel::Camera,
                    MainPanel::MachineSetup,
                    MainPanel::Setup,
                ],
            );
            let [_job, _bottom] = tree.split_below(
                job,
                0.72,
                vec![
                    MainPanel::IssuesAndSolutions,
                    MainPanel::Log,
                    MainPanel::Simulation,
                    MainPanel::LiveRun,
                ],
            );
        }
        let mut layout = Self { state };
        layout.open(MainPanel::Job);
        layout
    }

    #[cfg(test)]
    pub(super) fn state(&self) -> &DockState<MainPanel> {
        &self.state
    }

    #[cfg(test)]
    pub(super) fn state_mut(&mut self) -> &mut DockState<MainPanel> {
        &mut self.state
    }

    pub(super) fn take_state(&mut self) -> DockState<MainPanel> {
        let placeholder = DockState::new(vec![MainPanel::Job]);
        std::mem::replace(&mut self.state, placeholder)
    }

    pub(super) fn restore_state(&mut self, state: DockState<MainPanel>) {
        self.state = state;
    }

    pub(super) fn reset(&mut self) {
        *self = Self::new();
    }

    pub(super) fn contains(&self, panel: MainPanel) -> bool {
        self.state.main_surface().find_tab(&panel).is_some()
    }

    #[cfg(test)]
    pub(super) fn panels(&self) -> Vec<MainPanel> {
        self.state.main_surface().tabs().copied().collect()
    }

    pub(super) fn open(&mut self, panel: MainPanel) {
        if self.state.main_surface().find_tab(&panel).is_none() {
            self.state.push_to_first_leaf(panel);
        }
        if let Some((node, tab)) = self.state.main_surface().find_tab(&panel) {
            self.state.set_active_tab((SurfaceIndex::main(), node, tab));
            self.state
                .set_focused_node_and_surface((SurfaceIndex::main(), node));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn main_panel_labels_and_default_order_are_preserved() {
        assert_eq!(MainPanel::default(), MainPanel::Job);
        assert_eq!(
            MainPanel::ALL.map(MainPanel::label),
            [
                "Job",
                "Panels",
                "Boards",
                "Parts",
                "Packages",
                "Vision",
                "Feeders",
                "Machine Setup",
                "Issues and Solutions",
                "Log",
                "Simulation",
                "Live Run",
                "Setup",
                "Camera",
            ]
        );
    }

    #[test]
    fn default_layout_contains_every_panel_once() {
        let layout = DockLayout::new();
        let panels = layout.panels();
        assert_eq!(panels.len(), MainPanel::ALL.len());
        for panel in MainPanel::ALL {
            assert!(
                layout.contains(panel),
                "missing default panel {:?}",
                panel.label()
            );
            assert_eq!(
                panels
                    .iter()
                    .filter(|candidate| **candidate == panel)
                    .count(),
                1,
                "duplicate default panel {:?}",
                panel.label()
            );
        }
    }

    #[test]
    fn reset_restores_a_closed_panel() {
        let mut layout = DockLayout::new();
        let location = layout
            .state()
            .main_surface()
            .find_tab(&MainPanel::Log)
            .expect("Log panel is present by default");
        layout.state_mut().main_surface_mut().remove_tab(location);
        assert!(!layout.contains(MainPanel::Log));

        layout.reset();
        assert!(layout.contains(MainPanel::Log));
        assert_eq!(layout.panels().len(), MainPanel::ALL.len());
    }

    #[test]
    fn open_readds_a_closed_panel() {
        let mut layout = DockLayout::new();
        let location = layout
            .state()
            .main_surface()
            .find_tab(&MainPanel::Parts)
            .expect("Parts panel is present by default");
        layout.state_mut().main_surface_mut().remove_tab(location);
        assert!(!layout.contains(MainPanel::Parts));

        layout.open(MainPanel::Parts);
        assert!(layout.contains(MainPanel::Parts));
        assert_eq!(layout.panels().len(), MainPanel::ALL.len());
    }

    #[test]
    fn take_and_restore_state_preserves_tabs() {
        let mut layout = DockLayout::new();
        let expected = layout.panels();
        let state = layout.take_state();
        layout.restore_state(state);
        assert_eq!(layout.panels().len(), expected.len());
        for panel in expected {
            assert!(layout.contains(panel));
        }
    }
}
