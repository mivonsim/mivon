//! State shell workspace: workspace/halaman aktif, panel bawah, dan file
//! sumber yang dibuka.

use std::path::{Path, PathBuf};

use super::navigation::{PageId, WorkspaceId};

/// Tab panel bawah global (sama untuk semua workspace).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BottomTab {
    Terminal,
    Diagnostics,
    Logs,
    Tasks,
}

impl BottomTab {
    pub const ALL: [BottomTab; 4] = [
        BottomTab::Terminal,
        BottomTab::Diagnostics,
        BottomTab::Logs,
        BottomTab::Tasks,
    ];

    pub fn label(self) -> &'static str {
        match self {
            BottomTab::Terminal => "Terminal",
            BottomTab::Diagnostics => "Diagnostics",
            BottomTab::Logs => "Logs",
            BottomTab::Tasks => "Task Queue",
        }
    }
}

/// Workspace shell — layout state (bukan data project).
pub struct WorkspaceShell {
    pub active_workspace: WorkspaceId,
    pub active_page: PageId,
    pub sidebar_expanded: bool,
    pub bottom_open: bool,
    pub bottom_tab: BottomTab,
    pub active_source: Option<PathBuf>,
    pub source_text: Option<String>,
    pub source_error: Option<String>,
    /// Tab file yang pernah dibuka (urut buka, tanpa duplikat).
    pub open_tabs: Vec<PathBuf>,
}

impl Default for WorkspaceShell {
    fn default() -> Self {
        Self::new()
    }
}

impl WorkspaceShell {
    pub fn new() -> Self {
        Self {
            active_workspace: WorkspaceId::Editor,
            active_page: WorkspaceId::Editor.first_page(),
            sidebar_expanded: false,
            bottom_open: true,
            bottom_tab: BottomTab::Diagnostics,
            active_source: None,
            source_text: None,
            source_error: None,
            open_tabs: Vec::new(),
        }
    }

    pub fn set_workspace(&mut self, ws: WorkspaceId) {
        self.active_workspace = ws;
        self.active_page = ws.first_page();
    }

    pub fn set_page(&mut self, page: PageId) {
        self.active_workspace = page.workspace();
        self.active_page = page;
    }

    pub fn active_source(&self) -> Option<&Path> {
        self.active_source.as_deref()
    }

    pub fn source_text(&self) -> Option<&str> {
        self.source_text.as_deref()
    }

    pub fn source_error(&self) -> Option<&str> {
        self.source_error.as_deref()
    }

    pub fn clear_source(&mut self) {
        self.active_source = None;
        self.source_text = None;
        self.source_error = None;
    }

    /// Buka file sumber ke editor. Tidak memaksa pindah halaman — pemanggil
    /// yang memutuskan navigasi.
    /// Tutup tab file (hapus dari daftar tab; bila aktif, buka tab terakhir).
    pub fn close_tab(&mut self, path: &Path) {
        self.open_tabs.retain(|p| p != path);
        if self.active_source.as_deref() == Some(path) {
            if let Some(last) = self.open_tabs.last().cloned() {
                let _ = self.open_source(last);
            } else {
                self.clear_source();
            }
        }
    }

    pub fn open_source(&mut self, path: PathBuf) -> Result<(), String> {
        self.active_source = Some(path.clone());
        self.source_text = None;
        self.source_error = None;
        if !self.open_tabs.contains(&path) {
            self.open_tabs.push(path.clone());
        }

        match std::fs::read_to_string(&path) {
            Ok(source) => {
                self.source_text = Some(source);
                Ok(())
            }
            Err(error) => {
                let message = format!("Tidak dapat membaca {}: {}", path.display(), error);
                self.source_error = Some(message.clone());
                Err(message)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_workspace_opens_first_page() {
        let mut shell = WorkspaceShell::new();
        shell.set_workspace(WorkspaceId::Simulation);
        assert_eq!(shell.active_page, PageId::SimOverview);
        shell.set_workspace(WorkspaceId::Vm);
        assert_eq!(shell.active_page, PageId::VmOverview);
    }

    #[test]
    fn set_page_updates_workspace() {
        let mut shell = WorkspaceShell::new();
        shell.set_page(PageId::SynthNetlistViewer);
        assert_eq!(shell.active_workspace, WorkspaceId::Synthesis);
        assert_eq!(shell.active_page, PageId::SynthNetlistViewer);
    }

    #[test]
    fn open_source_loads_text_and_surfaces_error() {
        let path = std::env::temp_dir().join(format!(
            "mivon-gui-shell-{}-{}.sv",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&path, "module top; endmodule\n").unwrap();
        let mut shell = WorkspaceShell::new();
        shell.open_source(path.clone()).unwrap();
        assert_eq!(shell.source_text(), Some("module top; endmodule\n"));
        std::fs::remove_file(&path).unwrap();

        let missing = path.with_extension("missing");
        assert!(shell.open_source(missing).is_err());
        assert!(shell.source_error().is_some());
    }
}
