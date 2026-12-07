use std::fs;
use std::path::{Path, PathBuf};

pub enum Action {
    Go(PathBuf),
    Insert(PathBuf),
}

struct Row {
    path: PathBuf,
    label: String,
}

pub struct FolderPicker {
    open: bool,
    dir: PathBuf,
    rows: Vec<Row>,
    filter: String,
    selected: usize,
    error: Option<String>,
    focus_filter: bool,
}

impl FolderPicker {
    pub fn new() -> Self {
        Self {
            open: false,
            dir: std::env::current_dir().unwrap_or_default(),
            rows: Vec::new(),
            filter: String::new(),
            selected: 0,
            error: None,
            focus_filter: false,
        }
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, start: PathBuf) {
        self.open = true;
        self.filter.clear();
        self.selected = 0;
        self.focus_filter = true;
        let start = if start.is_dir() {
            start
        } else {
            std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
                .map(PathBuf::from)
                .or_else(|| std::env::current_dir().ok())
                .unwrap_or_default()
        };
        self.navigate(start);
    }

    pub fn close(&mut self) {
        self.open = false;
    }

    pub fn directory(&self) -> &Path {
        &self.dir
    }

    pub fn show(&mut self, ctx: &egui::Context) -> Option<Action> {
        let visible = self.visible();
        let mut action = None;
        let mut navigate = None;
        let mut close = false;

        // Match shortcuts before the filter field sees the events.
        ctx.input_mut(|input| {
            if input.consume_key(egui::Modifiers::SHIFT, egui::Key::Enter) {
                action = self.selected_path(&visible).map(Action::Insert);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::Enter) {
                action = self.selected_path(&visible).map(Action::Go);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowDown) {
                self.selected = (self.selected + 1).min(visible.len().saturating_sub(1));
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowUp) {
                self.selected = self.selected.saturating_sub(1);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowRight) {
                navigate = self.selected_path(&visible);
            } else if input.consume_key(egui::Modifiers::NONE, egui::Key::ArrowLeft)
                || (self.filter.is_empty()
                    && input.consume_key(egui::Modifiers::NONE, egui::Key::Backspace))
            {
                navigate = self.dir.parent().map(Path::to_path_buf);
            }
        });

        if let Some(path) = navigate.take() {
            self.navigate(path);
        }

        let rows: Vec<(PathBuf, String)> = self
            .visible()
            .iter()
            .filter_map(|&index| self.rows.get(index))
            .map(|row| (row.path.clone(), row.label.clone()))
            .collect();
        self.selected = self.selected.min(rows.len().saturating_sub(1));

        let modal = egui::Modal::new(egui::Id::new("folder-picker")).show(ctx, |ui| {
            ui.set_width(620.0);
            ui.horizontal(|ui| {
                ui.heading("Folders");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("×").on_hover_text("Close").clicked() {
                        close = true;
                    }
                });
            });

            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.dir.parent().is_some(), egui::Button::new("Up"))
                    .clicked()
                {
                    navigate = self.dir.parent().map(Path::to_path_buf);
                }
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(self.dir.display().to_string())
                            .monospace()
                            .size(12.0),
                    )
                    .truncate(),
                );
            });

            let filter = ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text("Filter folders")
                    .desired_width(f32::INFINITY),
            );
            if self.focus_filter {
                filter.request_focus();
                self.focus_filter = false;
            }
            if filter.changed() {
                self.selected = 0;
            }

            if let Some(error) = &self.error {
                ui.colored_label(ui.visuals().error_fg_color, error);
            }

            egui::ScrollArea::vertical()
                .id_salt("folder-picker-list")
                .max_height(360.0)
                .show(ui, |ui| {
                    if rows.is_empty() {
                        ui.weak("No folders.");
                    }
                    for (index, (path, label)) in rows.iter().enumerate() {
                        let response = ui
                            .selectable_label(index == self.selected, label)
                            .on_hover_text(path.display().to_string());
                        if response.clicked() {
                            self.selected = index;
                        }
                        if response.double_clicked() {
                            navigate = Some(path.clone());
                        }
                    }
                });

            ui.separator();
            let selected = rows.get(self.selected).map(|(path, _)| path.clone());
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(selected.is_some(), egui::Button::new("Go to folder"))
                    .clicked()
                {
                    action = selected.clone().map(Action::Go);
                }
                if ui
                    .add_enabled(selected.is_some(), egui::Button::new("Insert path"))
                    .clicked()
                {
                    action = selected.map(Action::Insert);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        close = true;
                    }
                });
            });
            ui.weak("Enter: go | Shift+Enter: insert path | Left: up | Right: open | Esc: close");
        });

        if modal.should_close() || close {
            self.open = false;
            return None;
        }
        if let Some(path) = navigate {
            self.navigate(path);
        }
        action
    }

    fn visible(&self) -> Vec<usize> {
        let filter = self.filter.to_lowercase();
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, row)| row.label.to_lowercase().contains(&filter))
            .map(|(index, _)| index)
            .collect()
    }

    fn selected_path(&self, visible: &[usize]) -> Option<PathBuf> {
        self.rows
            .get(*visible.get(self.selected)?)
            .map(|row| row.path.clone())
    }

    fn navigate(&mut self, path: PathBuf) {
        let mut children = match fs::read_dir(&path) {
            Ok(entries) => entries
                .flatten()
                .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
                .map(|entry| Row {
                    path: entry.path(),
                    label: entry.file_name().to_string_lossy().into_owned(),
                })
                .collect::<Vec<_>>(),
            Err(err) => {
                self.error = Some(format!("Cannot open {}: {err}", path.display()));
                return;
            }
        };
        children.sort_by(|a, b| a.label.to_lowercase().cmp(&b.label.to_lowercase()));
        if let Some(parent) = path.parent() {
            children.insert(
                0,
                Row {
                    path: parent.to_path_buf(),
                    label: "..".to_string(),
                },
            );
        }

        self.dir = path;
        self.rows = children;
        self.filter.clear();
        // Highlight the first real folder; ".." is only a fallback when empty.
        self.selected = usize::from(self.rows.len() > 1);
        self.error = None;
    }
}

#[cfg(test)]
mod tests {
    use super::FolderPicker;

    #[test]
    fn lists_parent_and_child_folders() {
        let root = std::env::temp_dir().join("terminal-rust-folders");
        let child = root.join("Beta");
        std::fs::remove_dir_all(&root).ok();
        std::fs::create_dir_all(child.join("Nested")).unwrap();

        let mut picker = FolderPicker::new();
        picker.open(root.clone());
        assert_eq!(picker.directory(), root.as_path());
        let labels: Vec<&str> = picker.rows.iter().map(|row| row.label.as_str()).collect();
        assert!(labels.contains(&".."));
        assert!(labels.contains(&"Beta"));

        picker.filter = "bet".into();
        assert_eq!(picker.visible().len(), 1);
        picker.filter.clear();
        let child_index = picker
            .rows
            .iter()
            .position(|row| row.label == "Beta")
            .unwrap();
        picker.selected = child_index;
        let path = picker.selected_path(&picker.visible()).unwrap();
        assert_eq!(path, child);

        std::fs::remove_dir_all(root).ok();
    }
}
