#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod autostart;
#[cfg(not(windows))]
#[path = "autostart_stub.rs"]
mod autostart;
mod config;
mod folders;
#[cfg(windows)]
mod ports;
#[cfg(not(windows))]
#[path = "ports_stub.rs"]
mod ports;
#[cfg(windows)]
mod processes;
#[cfg(not(windows))]
#[path = "processes_stub.rs"]
mod processes;
mod profiles;
#[cfg(windows)]
mod session;
#[cfg(not(windows))]
#[path = "session_linux.rs"]
mod session_linux;
mod theme;
mod updates;

use config::{Config, ThemeChoice};
use egui_term::{BackendCommand, PtyEvent, TerminalTheme, TerminalView};
use profiles::Profile;
#[cfg(windows)]
use session::Session;
#[cfg(not(windows))]
use session_linux::Session;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

const PORT_REFRESH: Duration = Duration::from_secs(2);
const PROCESS_REFRESH: Duration = Duration::from_millis(1500);
const CONFIRM_WINDOW: Duration = Duration::from_secs(5);
const UPDATE_CHECK: Duration = Duration::from_secs(6 * 60 * 60);
const EXTERNAL_PORT_ROOTS: &[&str] = &["antigravity"];

fn main() -> eframe::Result {
    env_logger::init();

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/terminal-rust.png"))
        .expect("terminal-rust.png is a valid icon");

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1250.0, 760.0])
            .with_min_inner_size([800.0, 450.0])
            .with_icon(icon),
        ..Default::default()
    };

    eframe::run_native(
        "TerminalRust",
        options,
        Box::new(|cc| Ok(Box::new(App::new(cc)))),
    )
}

struct Tab {
    session: Session,
    title: String,
    profile: Profile,
    // shortcut: last folder browsed here, not the shell's live cwd.
    folder_dir: std::path::PathBuf,
    exited: bool,
}

#[derive(Clone)]
enum Confirm {
    Quit,
    CloseTab { id: u64, label: String },
    Update { path: std::path::PathBuf },
}

struct App {
    tabs: Vec<Tab>,
    active: Option<u64>,
    next_id: u64,
    events: Receiver<(u64, PtyEvent)>,
    event_sender: Sender<(u64, PtyEvent)>,
    config: Config,
    profiles: Vec<Profile>,
    error: Option<String>,
    ports: Vec<ports::PortEntry>,
    ports_at: Option<Instant>,
    procs: Vec<processes::ProcessInfo>,
    procs_at: Option<Instant>,
    kill_tab_armed: bool,
    port_kill: Option<(u32, Instant)>,
    port_error: Option<String>,
    dark: bool,
    titlebar_dark: Option<bool>,
    titlebar_checked_at: Instant,
    terminal_theme: TerminalTheme,
    folder_picker: folders::FolderPicker,
    whats_new: bool,
    show_whats_new: bool,
    update_available: Option<std::path::PathBuf>,
    update_checked_at: Instant,
    update_results: Receiver<Result<Option<std::path::PathBuf>, String>>,
    update_sender: Sender<Result<Option<std::path::PathBuf>, String>>,
    update_check_in_progress: bool,
    confirm: Option<Confirm>,
    allow_close: bool,
    autostart: bool,
    autostart_error: Option<String>,
}

impl App {
    fn new(cc: &eframe::CreationContext<'_>) -> Self {
        let profiles = profiles::available();
        let config = config::load();
        let whats_new = config.seen_version.as_deref() != Some(updates::VERSION);
        let dark = effective_dark(&cc.egui_ctx, config.theme);
        theme::apply(&cc.egui_ctx, dark);
        let autostart = autostart::is_enabled();
        if autostart {
            if let Err(err) = autostart::refresh_if_enabled() {
                log::warn!("could not refresh startup entry: {err}");
            }
        }
        let (event_sender, events) = mpsc::channel();
        let (update_sender, update_results) = mpsc::channel();

        let mut app = Self {
            tabs: Vec::new(),
            active: None,
            next_id: 1,
            events,
            event_sender,
            config,
            profiles,
            error: None,
            ports: Vec::new(),
            ports_at: None,
            procs: Vec::new(),
            procs_at: None,
            kill_tab_armed: false,
            port_kill: None,
            port_error: None,
            dark,
            titlebar_dark: None,
            titlebar_checked_at: Instant::now(),
            terminal_theme: theme::terminal_theme(dark),
            folder_picker: folders::FolderPicker::new(),
            whats_new,
            show_whats_new: false,
            update_available: updates::pending(),
            update_checked_at: Instant::now(),
            update_results,
            update_sender,
            update_check_in_progress: true,
            confirm: None,
            allow_close: false,
            autostart,
            autostart_error: None,
        };
        updates::check(app.update_sender.clone(), cc.egui_ctx.clone());
        app.spawn(&cc.egui_ctx, None);
        app
    }

    fn default_profile(&self) -> Profile {
        self.config
            .default_profile
            .filter(|profile| self.profiles.contains(profile))
            .or_else(|| self.profiles.first().copied())
            .expect("at least one supported shell is available")
    }

    fn spawn(&mut self, ctx: &egui::Context, profile: Option<Profile>) {
        let profile = profile.unwrap_or_else(|| self.default_profile());
        let id = self.next_id;
        self.next_id += 1;

        match Session::new(id, profile, ctx.clone(), self.event_sender.clone()) {
            Ok(session) => {
                log::info!("tab {id}: {} on pid {}", profile.label(), session.shell_pid);
                let title = profile.label().to_string();
                self.tabs.push(Tab {
                    session,
                    title,
                    profile,
                    folder_dir: profile.start_directory(),
                    exited: false,
                });
                self.active = Some(id);
                self.error = None;
                self.procs.clear();
                self.procs_at = None;
                self.kill_tab_armed = false;
                self.port_kill = None;
                self.ports_at = None;
                self.update_window_title(ctx);
            }
            Err(err) => {
                self.error = Some(err);
                log::warn!("spawn failed: {:?}", self.error);
            }
        }
    }

    fn restart_tab(&mut self, id: u64, ctx: &egui::Context) {
        let Some(index) = self.tabs.iter().position(|tab| tab.session.id == id) else {
            return;
        };
        let profile = self.tabs[index].profile;
        let new_id = self.next_id;
        self.next_id += 1;

        match Session::new(new_id, profile, ctx.clone(), self.event_sender.clone()) {
            Ok(session) => {
                self.tabs[index].session = session;
                self.tabs[index].exited = false;
                self.tabs[index].title = profile.label().to_string();
                self.active = Some(new_id);
                self.kill_tab_armed = false;
                self.port_kill = None;
                self.procs.clear();
                self.procs_at = None;
                self.ports_at = None;
                self.update_window_title(ctx);
            }
            Err(err) => self.error = Some(err),
        }
    }

    fn active_index(&self) -> Option<usize> {
        let active = self.active?;
        self.tabs.iter().position(|tab| tab.session.id == active)
    }

    fn activate(&mut self, id: u64, ctx: &egui::Context) {
        if self.active == Some(id) {
            return;
        }
        self.active = Some(id);
        self.procs.clear();
        self.procs_at = None;
        self.kill_tab_armed = false;
        self.port_kill = None;
        self.port_error = None;
        self.update_window_title(ctx);
    }

    fn close_tab(&mut self, id: u64, ctx: &egui::Context) {
        let Some(index) = self.tabs.iter().position(|tab| tab.session.id == id) else {
            return;
        };
        let was_active = self.active == Some(id);
        self.tabs[index].session.terminate();
        self.tabs.remove(index);

        if was_active {
            self.active = self
                .tabs
                .get(index)
                .or_else(|| index.checked_sub(1).and_then(|i| self.tabs.get(i)))
                .map(|tab| tab.session.id);
            self.kill_tab_armed = false;
            self.procs.clear();
            self.procs_at = None;
            self.port_kill = None;
            self.update_window_title(ctx);
        }

        self.ports_at = None;
    }

    fn update_window_title(&self, ctx: &egui::Context) {
        let title = self
            .active_index()
            .map(|index| window_title(&self.tabs[index]))
            .unwrap_or_else(|| "TerminalRust".to_string());
        ctx.send_viewport_cmd(egui::ViewportCommand::Title(title));
    }

    fn handle_events(&mut self, ctx: &egui::Context) {
        while let Ok((id, event)) = self.events.try_recv() {
            let Some(tab) = self.tabs.iter_mut().find(|tab| tab.session.id == id) else {
                continue;
            };

            match event {
                // ClipboardStore is deliberately ignored: OSC 52 cannot write our clipboard.
                PtyEvent::Exit => {
                    tab.session.terminate();
                    tab.exited = true;
                    if self.active == Some(id) {
                        self.procs.clear();
                        self.procs_at = None;
                        self.update_window_title(ctx);
                    }
                }
                PtyEvent::Title(title) => {
                    let title: String = title.chars().filter(|c| !c.is_control()).collect();
                    if meaningful_title(&title) {
                        tab.title = title;
                        if self.active == Some(id) {
                            self.update_window_title(ctx);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn refresh(&mut self) {
        if !self.config.show_inspector {
            return;
        }

        let now = Instant::now();
        let active_pid = self
            .active_index()
            .filter(|index| !self.tabs[*index].exited)
            .map(|index| self.tabs[index].session.shell_pid);
        let ports_due = self
            .ports_at
            .is_none_or(|at| now.duration_since(at) >= PORT_REFRESH);
        let procs_due = active_pid.is_some()
            && self
                .procs_at
                .is_none_or(|at| now.duration_since(at) >= PROCESS_REFRESH);

        if !ports_due && !procs_due {
            return;
        }

        let tree = processes::Tree::load();

        if ports_due {
            let allowed = if self.config.all_ports {
                None
            } else {
                let mut roots: Vec<u32> =
                    self.tabs.iter().map(|tab| tab.session.shell_pid).collect();
                roots.extend(tree.find_names(EXTERNAL_PORT_ROOTS));
                Some(tree.subtree(&roots))
            };
            self.ports = ports::list(&tree, allowed.as_ref());
            self.ports_at = Some(now);
        }

        if procs_due {
            self.procs = active_pid
                .map(|pid| tree.descendants(pid))
                .unwrap_or_default();
            self.procs_at = Some(now);
        }
    }

    fn toggle_inspector(&mut self) {
        self.config.show_inspector = !self.config.show_inspector;
        if self.config.show_inspector {
            self.ports_at = None;
            self.procs_at = None;
        }
        config::save(&self.config);
    }

    fn apply_theme(&mut self, ctx: &egui::Context) {
        self.dark = effective_dark(ctx, self.config.theme);
        theme::apply(ctx, self.dark);
        self.terminal_theme = theme::terminal_theme(self.dark);
        self.titlebar_dark = None;
        ctx.request_repaint();
    }

    fn inspector(&mut self, ui: &mut egui::Ui, close: &mut bool) {
        self.refresh();
        let now = Instant::now();
        if self
            .port_kill
            .is_some_and(|(_, at)| now.duration_since(at) >= CONFIRM_WINDOW)
        {
            self.port_kill = None;
        }

        ui.horizontal(|ui| {
            ui.heading("Inspector");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Hide inspector")
                    .clicked()
                {
                    *close = true;
                }
            });
        });

        if let Some(error) = &self.error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }

        ui.add_space(2.0);
        ui.horizontal(|ui| {
            ui.heading("Ports");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let mut all = self.config.all_ports;
                if ui
                    .checkbox(&mut all, "all")
                    .on_hover_text("Include ports opened outside this app and Antigravity.")
                    .changed()
                {
                    self.config.all_ports = all;
                    self.ports_at = None;
                    self.port_kill = None;
                    config::save(&self.config);
                }
            });
        });
        if !self.config.all_ports {
            ui.weak("app + Antigravity");
        }

        let session_pids: Vec<u32> = self.tabs.iter().map(|tab| tab.session.shell_pid).collect();
        let app_pid = std::process::id();
        let mut open_port = None;
        let mut arm_port = None;
        let mut kill_port = None;

        egui::ScrollArea::vertical()
            .id_salt("ports")
            .max_height(220.0)
            .show(ui, |ui| {
                if self.ports.is_empty() {
                    ui.weak(if self.config.all_ports {
                        "No listening TCP ports."
                    } else {
                        "No app or Antigravity listeners."
                    });
                }
                for (index, entry) in self.ports.iter().enumerate() {
                    let armed = self.port_kill.is_some_and(|(pid, at)| {
                        pid == entry.pid && now.duration_since(at) < CONFIRM_WINDOW
                    });
                    let protected = ports::is_system_process(&entry.process)
                        || entry.process.to_ascii_lowercase().contains("antigravity")
                        || entry.pid == app_pid
                        || session_pids.contains(&entry.pid);

                    ui.horizontal(|ui| {
                        let endpoint = if entry.address.contains(':') {
                            format!("[{}]:{}", entry.address, entry.port)
                        } else {
                            format!("{}:{}", entry.address, entry.port)
                        };
                        ui.monospace(endpoint);
                        if ui
                            .small_button("Open")
                            .on_hover_text("Open http://… in the default browser")
                            .clicked()
                        {
                            open_port = Some(index);
                        }
                        if protected {
                            ui.weak("protected");
                        } else if armed {
                            let confirm = egui::Button::new(
                                egui::RichText::new("confirm").color(ui.visuals().error_fg_color),
                            );
                            if ui.add(confirm).clicked() {
                                kill_port = Some(entry.pid);
                            }
                        } else if ui.small_button("kill").clicked() {
                            arm_port = Some(entry.pid);
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.weak(format!("{} ({})", entry.process, entry.pid));
                        if entry.exposed {
                            ui.weak("exposed");
                        }
                    });
                    ui.add_space(2.0);
                }
            });

        if let Some(pid) = arm_port {
            self.port_kill = Some((pid, now));
            self.port_error = None;
        }
        if let Some(pid) = kill_port {
            match processes::terminate(pid) {
                Ok(()) => {
                    self.port_kill = None;
                    self.port_error = None;
                    self.ports_at = None;
                }
                Err(err) => self.port_error = Some(err),
            }
        }
        if let Some(index) = open_port {
            if let Some(entry) = self.ports.get(index) {
                ports::open(entry);
            }
        }
        if let Some(error) = &self.port_error {
            ui.colored_label(ui.visuals().error_fg_color, error);
        }

        ui.separator();
        let active = self.active_index();
        let active_id = active.map(|index| self.tabs[index].session.id);
        let active_exited = active.is_some_and(|index| self.tabs[index].exited);
        let active_pid = active
            .filter(|index| !self.tabs[*index].exited)
            .map(|index| self.tabs[index].session.shell_pid);

        ui.horizontal(|ui| {
            ui.heading("Agents");
            let agents = self.procs.iter().filter(|proc| proc.agent).count();
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.weak(format!("{agents} recognized"));
            });
        });

        if let Some(index) = active {
            let tab = &self.tabs[index];
            if tab.exited {
                ui.horizontal(|ui| {
                    ui.colored_label(ui.visuals().warn_fg_color, "session ended");
                    ui.weak(tab.profile.label());
                });
            } else {
                ui.horizontal(|ui| {
                    ui.label("shell");
                    ui.monospace(tab.session.shell_pid.to_string());
                    match &tab.session.job_error {
                        None => ui.weak("job protected"),
                        Some(err) => ui.colored_label(
                            ui.visuals().warn_fg_color,
                            format!("job unavailable: {err}"),
                        ),
                    };
                });
            }
        } else if self.tabs.is_empty() {
            ui.weak("No open sessions.");
        }

        egui::ScrollArea::vertical()
            .id_salt("agents")
            .max_height(260.0)
            .show(ui, |ui| {
                if self.procs.is_empty() {
                    if active_exited {
                        ui.weak("Session ended.");
                    } else if active_pid.is_some() {
                        ui.weak("No child processes.");
                    }
                }
                for proc in &self.procs {
                    ui.horizontal(|ui| {
                        if proc.agent {
                            ui.colored_label(egui::Color32::from_rgb(120, 200, 130), "AGENT");
                        }
                        ui.monospace(proc.pid.to_string());
                        ui.label(&proc.name);
                        if let Some(memory) = proc.memory {
                            ui.weak(format!("{:.0} MB", memory as f64 / 1_048_576.0));
                        }
                    });
                }
            });

        ui.separator();
        if let Some(id) = active_id {
            if active_exited {
                if ui.button("Close tab").clicked() {
                    self.close_tab(id, ui.ctx());
                }
            } else if self.kill_tab_armed {
                ui.horizontal(|ui| {
                    let confirm = egui::Button::new("Confirm kill")
                        .fill(egui::Color32::from_rgb(120, 30, 30));
                    if ui.add(confirm).clicked() {
                        self.close_tab(id, ui.ctx());
                    }
                    if ui.button("Cancel").clicked() {
                        self.kill_tab_armed = false;
                    }
                });
            } else if ui
                .button("Kill tab")
                .on_hover_text("Closes the shell and every process in its job.")
                .clicked()
            {
                self.kill_tab_armed = true;
            }
            ui.weak("Control is process-level, not a sandbox.");
        }
        ui.weak("Drag selects text; Ctrl+C copies. Click clears the selection.");
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if ui.ctx().input(|input| input.viewport().close_requested()) && !self.allow_close {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.folder_picker.close();
            self.confirm = Some(Confirm::Quit);
        }

        let desired_dark = effective_dark(ui.ctx(), self.config.theme);
        let expected_theme = if desired_dark {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        };
        if desired_dark != self.dark || ui.ctx().theme() != expected_theme {
            self.dark = desired_dark;
            theme::apply(ui.ctx(), self.dark);
            self.terminal_theme = theme::terminal_theme(self.dark);
            self.titlebar_dark = None;
        }
        if self.titlebar_dark != Some(self.dark)
            || self.titlebar_checked_at.elapsed() >= Duration::from_secs(2)
        {
            set_titlebar_dark(frame, self.dark);
            self.titlebar_dark = Some(self.dark);
            self.titlebar_checked_at = Instant::now();
        }

        self.handle_events(ui.ctx());

        while let Ok(result) = self.update_results.try_recv() {
            self.update_check_in_progress = false;
            match result {
                Ok(Some(path)) => self.update_available = Some(path),
                Ok(None) => {}
                Err(err) => log::debug!("update check failed: {err}"),
            }
        }
        if !self.update_check_in_progress && self.update_checked_at.elapsed() >= UPDATE_CHECK {
            updates::check(self.update_sender.clone(), ui.ctx().clone());
            self.update_checked_at = Instant::now();
            self.update_check_in_progress = true;
        }

        let toggle_picker = ui
            .ctx()
            .input_mut(|input| input.consume_key(egui::Modifiers::CTRL, egui::Key::Space));
        if toggle_picker && self.confirm.is_none() && !self.show_whats_new {
            if self.folder_picker.is_open() {
                self.folder_picker.close();
            } else if let Some(index) = self
                .active_index()
                .filter(|index| !self.tabs[*index].exited)
            {
                self.folder_picker.open(self.tabs[index].folder_dir.clone());
            }
        }

        let mut activate = None;
        let mut close_tab = None;
        let mut new_tab = None;
        let mut set_default = None;
        let mut set_theme = None;
        let mut toggle_inspector = false;
        let mut restart_ended = None;
        let mut close_ended = None;
        let mut pending_close_tab = None;
        let mut autostart_change = None;
        let mut update_request = None;
        let mut open_whats_new = false;

        egui::Panel::top("tabbar").show(ui, |ui| {
            ui.horizontal(|ui| {
                for tab in &self.tabs {
                    let active = self.active == Some(tab.session.id);
                    let (clicked, closed) = tab_widget(ui, tab, active);
                    if clicked {
                        activate = Some(tab.session.id);
                    }
                    if closed {
                        if tab.exited {
                            close_tab = Some(tab.session.id);
                        } else {
                            pending_close_tab = Some((tab.session.id, tab_label(tab)));
                        }
                    }
                    ui.add_space(2.0);
                }

                let default = self.default_profile();
                if ui
                    .button("+")
                    .on_hover_text(format!("New {} tab", default.label()))
                    .clicked()
                {
                    new_tab = Some(default);
                }
                ui.menu_button("v", |ui| {
                    ui.set_min_width(210.0);
                    ui.label(egui::RichText::new("New session").strong());
                    for profile in self.profiles.clone() {
                        if ui.button(profile.label()).clicked() {
                            new_tab = Some(profile);
                            ui.close();
                        }
                    }

                    ui.separator();
                    ui.label(egui::RichText::new("Default terminal").strong());
                    let effective = self.default_profile();
                    for profile in self.profiles.clone() {
                        let selected = profile == effective;
                        let label = if selected {
                            format!("✓  {}", profile.label())
                        } else {
                            format!("    {}", profile.label())
                        };
                        if ui.selectable_label(selected, label).clicked() {
                            set_default = Some(profile);
                            ui.close();
                        }
                    }

                    ui.separator();
                    ui.label(egui::RichText::new("Theme").strong());
                    for choice in [ThemeChoice::System, ThemeChoice::Dark, ThemeChoice::Light] {
                        let selected = self.config.theme == choice;
                        let label = if selected {
                            format!("✓  {}", choice.label())
                        } else {
                            format!("    {}", choice.label())
                        };
                        if ui.selectable_label(selected, label).clicked() {
                            set_theme = Some(choice);
                            ui.close();
                        }
                    }

                    ui.separator();
                    let mut show = self.config.show_inspector;
                    if ui.checkbox(&mut show, "Show inspector").changed() {
                        toggle_inspector = true;
                    }

                    ui.separator();
                    ui.label(egui::RichText::new("Startup").strong());
                    let mut autostart = self.autostart;
                    if ui.checkbox(&mut autostart, autostart::label()).changed() {
                        autostart_change = Some(autostart);
                    }
                    if let Some(err) = &self.autostart_error {
                        ui.colored_label(ui.visuals().error_fg_color, err);
                    }
                });

                if let Some(path) = &self.update_available {
                    let button =
                        egui::Button::new(egui::RichText::new("Update available").strong())
                            .fill(ui.visuals().selection.bg_fill)
                            .stroke(ui.visuals().selection.stroke);
                    if ui
                        .add(button)
                        .on_hover_text("A newer build is ready. Restart to apply it.")
                        .clicked()
                    {
                        update_request = Some(path.clone());
                    }
                } else if self.whats_new && ui.button("What's new").clicked() {
                    open_whats_new = true;
                }
            });
        }); // tabbar

        if let Some(path) = update_request {
            self.confirm = Some(Confirm::Update { path });
        }
        if open_whats_new {
            self.show_whats_new = true;
        }

        if let Some(id) = activate {
            self.activate(id, ui.ctx());
        }
        if let Some(id) = close_tab {
            self.close_tab(id, ui.ctx());
        }
        if let Some((id, label)) = pending_close_tab {
            self.confirm = Some(Confirm::CloseTab { id, label });
        }
        if let Some(profile) = new_tab {
            self.spawn(ui.ctx(), Some(profile));
        }
        if let Some(profile) = set_default {
            self.config.default_profile = Some(profile);
            config::save(&self.config);
        }
        if let Some(choice) = set_theme {
            self.config.theme = choice;
            config::save(&self.config);
            self.apply_theme(ui.ctx());
        }
        if toggle_inspector {
            self.toggle_inspector();
        }
        if let Some(enabled) = autostart_change {
            match autostart::set_enabled(enabled) {
                Ok(()) => {
                    self.autostart = enabled;
                    self.autostart_error = None;
                }
                Err(err) => self.autostart_error = Some(err),
            }
        }

        if self.config.show_inspector {
            let mut close = false;
            egui::Panel::right("inspector")
                .resizable(true)
                .default_size(335.0)
                .min_size(280.0)
                .show(ui, |ui| {
                    self.inspector(ui, &mut close);
                });
            if close {
                self.config.show_inspector = false;
                config::save(&self.config);
            }
        }

        let terminal_focus =
            self.confirm.is_none() && !self.folder_picker.is_open() && !self.show_whats_new;
        egui::CentralPanel::default().show(ui, |ui| {
            if let Some(index) = self.active_index() {
                let tab = &mut self.tabs[index];
                if tab.exited {
                    ui.horizontal(|ui| {
                        ui.colored_label(ui.visuals().warn_fg_color, "Session ended.");
                        if ui.button("Restart").clicked() {
                            restart_ended = Some(tab.session.id);
                        }
                        if ui.button("Close tab").clicked() {
                            close_ended = Some(tab.session.id);
                        }
                    });
                    ui.separator();
                }
                let terminal = TerminalView::new(ui, &mut tab.session.backend)
                    .set_focus(terminal_focus)
                    .set_theme(self.terminal_theme.clone())
                    .set_size(ui.available_size());
                ui.add(terminal);
            } else {
                ui.centered_and_justified(|ui| {
                    ui.vertical_centered(|ui| {
                        ui.add_space(24.0);
                        if let Some(error) = &self.error {
                            ui.colored_label(ui.visuals().error_fg_color, error);
                        }
                        ui.label("No open sessions.");
                        if ui.button("Open default terminal").clicked() {
                            self.spawn(ui.ctx(), None);
                        }
                    });
                });
            }
        });

        if let Some(id) = restart_ended {
            self.restart_tab(id, ui.ctx());
        }
        if let Some(id) = close_ended {
            self.close_tab(id, ui.ctx());
        }

        let dropped: Vec<std::path::PathBuf> = ui.ctx().input(|input| {
            input
                .raw
                .dropped_files
                .iter()
                .filter_map(|file| file.path.clone())
                .collect()
        });
        if !dropped.is_empty() {
            if let Some(index) = self.active_index() {
                let profile = self.tabs[index].profile;
                let text: String = dropped
                    .iter()
                    .map(|path| profile.quote_path(path))
                    .collect();
                self.tabs[index]
                    .session
                    .backend
                    .process_command(BackendCommand::Write(text.into_bytes()));
            }
        }

        if self.folder_picker.is_open() {
            let action = self.folder_picker.show(ui.ctx());
            let dir = self.folder_picker.directory().to_path_buf();
            if let Some(index) = self.active_index() {
                self.tabs[index].folder_dir = dir;
            }
            if let Some(action) = action {
                if let Some(index) = self.active_index() {
                    let tab = &mut self.tabs[index];
                    match action {
                        folders::Action::Go(path) => {
                            tab.folder_dir = path.clone();
                            let command = tab.profile.cd_command(&path);
                            tab.session
                                .backend
                                .process_command(BackendCommand::Write(command.into_bytes()));
                        }
                        folders::Action::Insert(path) => {
                            tab.folder_dir = path.clone();
                            let text = tab.profile.quote_path(&path);
                            tab.session
                                .backend
                                .process_command(BackendCommand::Write(text.into_bytes()));
                        }
                    }
                }
                self.folder_picker.close();
                ui.ctx().request_repaint();
            }
        }

        if self.show_whats_new {
            let modal = egui::Modal::new(egui::Id::new("whats-new")).show(ui.ctx(), |ui| {
                ui.set_width(480.0);
                ui.heading(format!("What's new in {}", updates::VERSION));
                ui.add_space(6.0);
                for note in updates::NOTES {
                    ui.label(format!("- {note}"));
                }
                ui.add_space(12.0);
                ui.button("Got it").clicked()
            });
            if modal.inner || modal.should_close() {
                self.show_whats_new = false;
                self.whats_new = false;
                if self.config.seen_version.as_deref() != Some(updates::VERSION) {
                    self.config.seen_version = Some(updates::VERSION.to_string());
                    config::save(&self.config);
                }
            }
        }

        if let Some(confirm) = self.confirm.clone() {
            let (title, body, action_label) = match &confirm {
                Confirm::Quit => (
                    "Quit TerminalRust?",
                    "All tabs and their running child processes will be terminated.".to_string(),
                    "Quit",
                ),
                Confirm::CloseTab { label, .. } => (
                    "Close this tab?",
                    format!("\"{label}\" and its child processes will be stopped."),
                    "Close tab",
                ),
                Confirm::Update { .. } => (
                    "Update TerminalRust?",
                    "The app will restart to apply the update. All tabs and child processes will be stopped.".to_string(),
                    "Update & restart",
                ),
            };
            let modal = egui::Modal::new(egui::Id::new("quit-confirm")).show(ui.ctx(), |ui| {
                ui.set_width(420.0);
                ui.heading(title);
                ui.add_space(4.0);
                ui.label(body);
                ui.add_space(12.0);
                let mut confirmed = false;
                let mut cancel = false;
                ui.horizontal(|ui| {
                    let cancel_button = egui::Button::new(egui::RichText::new("Cancel").size(15.0))
                        .min_size(egui::vec2(120.0, 36.0));
                    if ui.add(cancel_button).clicked() {
                        cancel = true;
                    }
                    ui.add_space(8.0);
                    let action = egui::Button::new(egui::RichText::new(action_label).size(15.0))
                        .fill(egui::Color32::from_rgb(140, 35, 35))
                        .min_size(egui::vec2(140.0, 36.0));
                    if ui.add(action).clicked() {
                        confirmed = true;
                    }
                });
                (confirmed, cancel)
            });
            let should_close = modal.should_close();
            let (confirmed, cancel) = modal.inner;
            if confirmed {
                self.confirm = None;
                match confirm {
                    Confirm::Quit => {
                        self.allow_close = true;
                        ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                    }
                    Confirm::CloseTab { id, .. } => self.close_tab(id, ui.ctx()),
                    Confirm::Update { path } => match updates::apply(&path) {
                        Ok(()) => {
                            self.allow_close = true;
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                        Err(err) => {
                            self.error = Some(err);
                            self.config.show_inspector = true;
                        }
                    },
                }
            } else if cancel || should_close {
                self.confirm = None;
            }
        }
    }
}

fn tab_widget(ui: &mut egui::Ui, tab: &Tab, active: bool) -> (bool, bool) {
    let mut label = tab_label(tab);
    if tab.exited {
        label.push_str(" (ended)");
    }
    let font = egui::FontId::proportional(13.0);
    let text_color = if tab.exited {
        ui.visuals().weak_text_color()
    } else if active {
        ui.visuals().strong_text_color()
    } else {
        ui.visuals().text_color()
    };
    let galley = ui.painter().layout_no_wrap(label, font, text_color);

    let padding = 8.0;
    let close = 16.0;
    let gap = 6.0;
    let width = galley.size().x + padding * 2.0 + gap + close;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 26.0), egui::Sense::hover());
    let close_rect = egui::Rect::from_center_size(
        egui::pos2(rect.right() - padding - close / 2.0, rect.center().y),
        egui::vec2(close, close),
    );

    let tab_response = ui.interact(
        rect,
        ui.id().with(("tab", tab.session.id)),
        egui::Sense::click(),
    );
    let close_response = ui.interact(
        close_rect,
        ui.id().with(("tab-close", tab.session.id)),
        egui::Sense::click(),
    );
    let hovered = tab_response.hovered() || close_response.hovered();

    let fill = if active {
        ui.visuals().selection.bg_fill
    } else if hovered {
        ui.visuals().widgets.hovered.weak_bg_fill
    } else {
        ui.visuals().faint_bg_color
    };
    ui.painter()
        .rect_filled(rect, egui::CornerRadius::same(6), fill);

    ui.painter().galley(
        egui::pos2(
            rect.left() + padding,
            rect.center().y - galley.size().y / 2.0,
        ),
        galley,
        text_color,
    );

    if close_response.hovered() {
        ui.painter().rect_filled(
            close_rect,
            egui::CornerRadius::same(4),
            egui::Color32::from_rgb(170, 45, 45),
        );
    }
    ui.painter().text(
        close_rect.center(),
        egui::Align2::CENTER_CENTER,
        "×",
        egui::FontId::proportional(14.0),
        if close_response.hovered() {
            egui::Color32::WHITE
        } else {
            ui.visuals().weak_text_color()
        },
    );

    let closed = close_response.clicked();
    let clicked = !closed && tab_response.clicked();
    tab_response.on_hover_text(&tab.title);
    close_response.on_hover_text("Close tab");
    (clicked, closed)
}

fn tab_label(tab: &Tab) -> String {
    let raw = tab.title.trim();
    if raw.is_empty() || raw.to_ascii_lowercase().starts_with("terminalrust") {
        return tab.profile.label().to_string();
    }
    let last = raw
        .rsplit(['\\', '/'])
        .find(|part| !part.is_empty())
        .unwrap_or(raw);
    let last = last.strip_suffix(".exe").unwrap_or(last);
    let mut label: String = last.chars().take(28).collect();
    if label.is_empty() {
        label = tab.profile.label().to_string();
    }
    label
}

fn meaningful_title(title: &str) -> bool {
    !title.trim().is_empty() && !title.to_ascii_lowercase().starts_with("terminalrust")
}

fn window_title(tab: &Tab) -> String {
    let suffix = if tab.exited { " (ended)" } else { "" };
    format!("TerminalRust — {}{suffix}", tab_label(tab))
}

fn effective_dark(ctx: &egui::Context, choice: ThemeChoice) -> bool {
    match choice {
        ThemeChoice::Dark => true,
        ThemeChoice::Light => false,
        ThemeChoice::System => theme::is_dark(ctx.system_theme()),
    }
}

fn set_titlebar_dark(frame: &eframe::Frame, dark: bool) {
    #[cfg(windows)]
    {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let Ok(handle) = frame.window_handle() else {
            return;
        };
        let RawWindowHandle::Win32(window) = handle.as_raw() else {
            return;
        };
        let hwnd = window.hwnd.get() as *mut std::ffi::c_void;
        let value: u32 = u32::from(dark);
        let border: u32 = if dark { 0x0032_2B2B } else { 0x00DC_D4D4 };
        unsafe {
            windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                hwnd,
                20, // DWMWA_USE_IMMERSIVE_DARK_MODE
                &value as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&value) as u32,
            );
            windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
                hwnd,
                34, // DWMWA_BORDER_COLOR
                &border as *const _ as *const std::ffi::c_void,
                std::mem::size_of_val(&border) as u32,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = (frame, dark);
}
