use alacritty_terminal::index::Point as TerminalGridPoint;
use alacritty_terminal::term::cell;
use alacritty_terminal::term::TermMode;
use alacritty_terminal::vte::ansi::{Color, NamedColor};
use egui::epaint::RectShape;
use egui::Modifiers;
use egui::MouseWheelUnit;
use egui::Shape;
use egui::Widget;
use egui::{Align2, Painter, Pos2, Rect, Response, Stroke, Vec2};
use egui::{CornerRadius, EventFilter, Key};
use egui::{Id, PointerButton};

use crate::backend::BackendCommand;
use crate::backend::TerminalBackend;
use crate::backend::{LinkAction, MouseButton, SelectionType};
use crate::bindings::Binding;
use crate::bindings::{BindingAction, BindingsLayout, InputKind};
use crate::font::TerminalFont;
use crate::theme::TerminalTheme;
use crate::types::Size;

const EGUI_TERM_WIDGET_ID_PREFIX: &str = "egui_term::instance::";
const AUTOSCROLL_MARGIN: f32 = 20.0;
const MOUSE_DRAG_THRESHOLD: f32 = 4.0;

fn terminal_character(character: char) -> char {
    match character {
        '✕' | '✖' => 'x',
        '⠋' | '⠼' | '⠇' => '|',
        '⠙' | '⠴' | '⠏' => '/',
        '⠹' | '⠦' => '-',
        '⠸' | '⠧' => '\\',
        character => character,
    }
}

fn mouse_drag_started(press_pos: Option<Pos2>, position: Pos2) -> bool {
    press_pos.is_some_and(|press_pos| position.distance(press_pos) >= MOUSE_DRAG_THRESHOLD)
}

fn mouse_report_drag_started(press_pos: Option<Pos2>, position: Pos2, cell_size: Vec2) -> bool {
    press_pos.is_some_and(|press_pos| {
        (position.x - press_pos.x).abs() >= cell_size.x
            || (position.y - press_pos.y).abs() >= cell_size.y
    })
}

#[derive(Debug, Clone)]
enum InputAction {
    BackendCall(BackendCommand),
    WriteToClipboard(String),
    Ignore,
}

#[derive(Clone, Default)]
pub struct TerminalViewState {
    press_pos: Option<Pos2>,
    is_selecting: bool,
    scroll_pixels: f32,
    current_mouse_position_on_grid: TerminalGridPoint,
    auto_scroll: f32,
    forward_mouse: bool,
    forward_tick: f32,
}

pub struct TerminalView<'a> {
    widget_id: Id,
    has_focus: bool,
    size: Vec2,
    backend: &'a mut TerminalBackend,
    font: TerminalFont,
    theme: TerminalTheme,
    bindings_layout: BindingsLayout,
}

struct TextRun {
    x: f32,
    y: f32,
    width: f32,
    fg: egui::Color32,
    text: String,
}

fn flush_text_run(
    run: &mut Option<TextRun>,
    painter: &Painter,
    font: &TerminalFont,
    text_shapes: &mut Vec<Shape>,
) {
    let Some(run) = run.take() else {
        return;
    };
    text_shapes.push(painter.fonts_mut(|fonts| {
        Shape::text(
            fonts,
            Pos2::new(run.x + run.width / 2.0, run.y),
            Align2::CENTER_TOP,
            run.text,
            font.font_type(),
            run.fg,
        )
    }));
}

impl Widget for TerminalView<'_> {
    fn ui(self, ui: &mut egui::Ui) -> Response {
        let (layout, painter) = ui.allocate_painter(self.size, egui::Sense::click());

        let widget_id = self.widget_id;
        let mut state = ui.memory(|m| {
            m.data
                .get_temp::<TerminalViewState>(widget_id)
                .unwrap_or_default()
        });

        self.focus(&layout)
            .resize(&layout)
            .process_input(&layout, &mut state)
            .show(&mut state, &layout, &painter);

        ui.memory_mut(|m| m.data.insert_temp(widget_id, state));
        layout
    }
}

impl<'a> TerminalView<'a> {
    pub fn new(ui: &mut egui::Ui, backend: &'a mut TerminalBackend) -> Self {
        let widget_id =
            ui.make_persistent_id(format!("{}{}", EGUI_TERM_WIDGET_ID_PREFIX, backend.id()));

        Self {
            widget_id,
            has_focus: false,
            size: ui.available_size(),
            backend,
            font: TerminalFont::default(),
            theme: TerminalTheme::default(),
            bindings_layout: BindingsLayout::new(),
        }
    }

    #[inline]
    pub fn set_theme(mut self, theme: TerminalTheme) -> Self {
        self.theme = theme;
        self
    }

    #[inline]
    pub fn set_font(mut self, font: TerminalFont) -> Self {
        self.font = font;
        self
    }

    #[inline]
    pub fn set_focus(mut self, has_focus: bool) -> Self {
        self.has_focus = has_focus;
        self
    }

    #[inline]
    pub fn set_size(mut self, size: Vec2) -> Self {
        self.size = size;
        self
    }

    #[inline]
    pub fn add_bindings(mut self, bindings: Vec<(Binding<InputKind>, BindingAction)>) -> Self {
        self.bindings_layout.add_bindings(bindings);
        self
    }

    fn focus(self, layout: &Response) -> Self {
        if self.has_focus {
            layout.request_focus();
            // The shell owns Tab; don't let egui move focus to the UI chrome.
            layout.ctx.memory_mut(|memory| {
                memory.set_focus_lock_filter(
                    layout.id,
                    EventFilter {
                        tab: true,
                        ..Default::default()
                    },
                );
            });
        } else {
            layout.surrender_focus();
        }

        self
    }

    fn resize(self, layout: &Response) -> Self {
        self.backend.process_command(BackendCommand::Resize(
            Size::from(layout.rect.size()),
            self.font.font_measure(&layout.ctx),
        ));

        self
    }

    fn process_input(self, layout: &Response, state: &mut TerminalViewState) -> Self {
        let has_focus = layout.has_focus();
        let modifiers = layout.ctx.input(|i| i.modifiers);
        let events = layout.ctx.input(|i| i.events.clone());
        let pointer_inside = layout.contains_pointer();
        for event in events {
            let mut input_actions = vec![];

            match event {
                egui::Event::Text(_)
                | egui::Event::Key { .. }
                | egui::Event::Copy
                | egui::Event::Paste(_)
                    if has_focus =>
                {
                    input_actions.push(process_keyboard_event(
                        event,
                        self.backend,
                        &self.bindings_layout,
                        modifiers,
                    ))
                }
                egui::Event::MouseWheel {
                    unit,
                    delta,
                    modifiers,
                    ..
                } if pointer_inside => {
                    // Scrolling follows the mouse, even when the window is inactive.
                    if let Some(pos) = layout.ctx.input(|i| i.pointer.latest_pos()) {
                        update_mouse_position(state, layout, self.backend, pos);
                    }
                    input_actions.push(process_mouse_wheel(
                        self.backend,
                        state,
                        self.font.font_type().size,
                        unit,
                        delta,
                        modifiers,
                    ))
                }
                egui::Event::PointerButton {
                    button,
                    pressed,
                    modifiers,
                    pos,
                    ..
                } if (pressed && layout.contains_pointer())
                    || (!pressed && state.press_pos.is_some()) =>
                {
                    input_actions.extend(process_button_click(
                        state,
                        layout,
                        self.backend,
                        &self.bindings_layout,
                        button,
                        pos,
                        &modifiers,
                        pressed,
                    ))
                }
                egui::Event::PointerMoved(pos)
                    if layout.contains_pointer() || state.press_pos.is_some() =>
                {
                    input_actions = process_mouse_move(state, layout, self.backend, pos, &modifiers)
                }
                _ => {}
            };

            for action in input_actions {
                match action {
                    InputAction::BackendCall(cmd) => {
                        self.backend.process_command(cmd);
                    }
                    InputAction::WriteToClipboard(data) => {
                        layout.ctx.copy_text(data);
                    }
                    InputAction::Ignore => {}
                }
            }
        }

        auto_scroll_selection(self.backend, layout, state);

        self
    }

    fn show(self, state: &mut TerminalViewState, layout: &Response, painter: &Painter) {
        let content = self.backend.sync();
        let layout_min = layout.rect.min;
        let layout_max = layout.rect.max;
        let cell_height = content.terminal_size.cell_height;
        let cell_width = content.terminal_size.cell_width;
        let global_bg = self.theme.get_color(Color::Named(NamedColor::Background));

        let mut shapes = vec![Shape::Rect(RectShape::filled(
            Rect::from_min_max(layout_min, layout_max),
            CornerRadius::ZERO,
            global_bg,
        ))];
        let mut text_shapes = Vec::new();
        let mut run: Option<TextRun> = None;
        let is_app_cursor_mode = content.terminal_mode.contains(TermMode::APP_CURSOR);

        for indexed in &content.cells {
            let flags = indexed.cell.flags;
            let character = terminal_character(indexed.c);
            let is_wide_char_spacer = flags.contains(cell::Flags::WIDE_CHAR_SPACER);
            if is_wide_char_spacer {
                continue;
            }

            let is_wide_char = flags.contains(cell::Flags::WIDE_CHAR);
            let is_inverse = flags.contains(cell::Flags::INVERSE);
            let is_dim = flags.intersects(cell::Flags::DIM | cell::Flags::DIM_BOLD);
            let is_selected = content
                .selectable_range
                .is_some_and(|r| r.contains(indexed.point));
            let is_hovered_hyperling = content.hovered_hyperlink.as_ref().is_some_and(|r| {
                r.contains(&indexed.point) && r.contains(&state.current_mouse_position_on_grid)
            });

            let x = layout_min.x + (cell_width * indexed.point.column.0 as f32);
            let line_num = indexed.point.line.0 + content.display_offset as i32;
            let y = layout_min.y + (cell_height * line_num as f32);
            let is_cursor = content.cursor_point == indexed.point;

            let mut fg = self.theme.get_color(indexed.fg);
            let mut bg = self.theme.get_color(indexed.bg);
            let cell_span = if is_wide_char {
                cell_width * 2.0
            } else {
                cell_width
            };

            if is_dim {
                fg = fg.linear_multiply(0.7);
            }

            if is_inverse || is_selected {
                std::mem::swap(&mut fg, &mut bg);
            }

            if global_bg != bg {
                shapes.push(Shape::Rect(RectShape::filled(
                    Rect::from_min_size(
                        Pos2::new(x, y),
                        // + 1.0 is to fill grid border
                        Vec2::new(cell_span + 1., cell_height + 1.),
                    ),
                    CornerRadius::ZERO,
                    bg,
                )));
            }

            if is_hovered_hyperling {
                let underline_height = y + cell_height;
                shapes.push(Shape::LineSegment {
                    points: [
                        Pos2::new(x, underline_height),
                        Pos2::new(x + cell_span, underline_height),
                    ],
                    stroke: Stroke::new(cell_height * 0.15, fg),
                });
            }

            if is_cursor {
                let cursor_color = self.theme.get_color(content.cursor.fg);
                shapes.push(Shape::Rect(RectShape::filled(
                    Rect::from_min_size(Pos2::new(x, y), Vec2::new(cell_span, cell_height)),
                    CornerRadius::default(),
                    cursor_color,
                )));
            }

            let text_fg = if is_cursor && is_app_cursor_mode {
                bg
            } else {
                fg
            };

            // Group ASCII runs: one shaped galley per run instead of one per cell.
            let groupable = character.is_ascii()
                && character != ' '
                && character != '\t'
                && !is_wide_char
                && !is_cursor;

            if groupable {
                match &mut run {
                    Some(current) if (current.y - y).abs() < 0.1 && current.fg == text_fg => {
                        current.width += cell_width;
                        current.text.push(character);
                    }
                    _ => {
                        flush_text_run(&mut run, painter, &self.font, &mut text_shapes);
                        run = Some(TextRun {
                            x,
                            y,
                            width: cell_width,
                            fg: text_fg,
                            text: character.to_string(),
                        });
                    }
                }
            } else {
                flush_text_run(&mut run, painter, &self.font, &mut text_shapes);
                if character != ' ' && character != '\t' {
                    text_shapes.push(painter.fonts_mut(|fonts| {
                        Shape::text(
                            fonts,
                            Pos2 {
                                x: x + (cell_span / 2.0),
                                y,
                            },
                            Align2::CENTER_TOP,
                            character,
                            self.font.font_type(),
                            text_fg,
                        )
                    }));
                }
            }
        }
        flush_text_run(&mut run, painter, &self.font, &mut text_shapes);

        shapes.extend(text_shapes);
        painter.extend(shapes);
    }
}

fn process_keyboard_event(
    event: egui::Event,
    backend: &TerminalBackend,
    bindings_layout: &BindingsLayout,
    modifiers: Modifiers,
) -> InputAction {
    match event {
        egui::Event::Text(text) => process_text_event(&text, modifiers, backend, bindings_layout),
        egui::Event::Paste(text) => InputAction::BackendCall(
            #[cfg(not(any(target_os = "ios", target_os = "macos")))]
            if modifiers.contains(Modifiers::COMMAND | Modifiers::SHIFT) {
                BackendCommand::Write(text.as_bytes().to_vec())
            } else {
                // Hotfix - Send ^V when there's not selection on view.
                BackendCommand::Write([0x16].to_vec())
            },
            #[cfg(any(target_os = "ios", target_os = "macos"))]
            {
                BackendCommand::Write(text.as_bytes().to_vec())
            },
        ),
        egui::Event::Copy => {
            #[cfg(not(any(target_os = "ios", target_os = "macos")))]
            if modifiers.contains(Modifiers::COMMAND | Modifiers::SHIFT) {
                let content = backend.selectable_content();
                InputAction::WriteToClipboard(content)
            } else {
                let content = backend.selectable_content();
                if content.is_empty() {
                    // No selection: keep the usual interrupt.
                    InputAction::BackendCall(BackendCommand::Write([0x3].to_vec()))
                } else {
                    InputAction::WriteToClipboard(content)
                }
            }
            #[cfg(any(target_os = "ios", target_os = "macos"))]
            {
                let content = backend.selectable_content();
                InputAction::WriteToClipboard(content)
            }
        }
        egui::Event::Key {
            key,
            pressed,
            modifiers,
            ..
        } => process_keyboard_key(backend, bindings_layout, key, modifiers, pressed),
        _ => InputAction::Ignore,
    }
}

fn process_text_event(
    text: &str,
    modifiers: Modifiers,
    backend: &TerminalBackend,
    bindings_layout: &BindingsLayout,
) -> InputAction {
    if let Some(key) = Key::from_name(text) {
        if bindings_layout.get_action(
            InputKind::KeyCode(key),
            modifiers,
            backend.last_content().terminal_mode,
        ) == BindingAction::Ignore
        {
            InputAction::BackendCall(BackendCommand::Write(text.as_bytes().to_vec()))
        } else {
            InputAction::Ignore
        }
    } else {
        InputAction::BackendCall(BackendCommand::Write(text.as_bytes().to_vec()))
    }
}

fn process_keyboard_key(
    backend: &TerminalBackend,
    bindings_layout: &BindingsLayout,
    key: Key,
    modifiers: Modifiers,
    pressed: bool,
) -> InputAction {
    if !pressed {
        return InputAction::Ignore;
    }

    let terminal_mode = backend.last_content().terminal_mode;
    let binding_action =
        bindings_layout.get_action(InputKind::KeyCode(key), modifiers, terminal_mode);

    match binding_action {
        BindingAction::Char(c) => {
            let mut buf = [0, 0, 0, 0];
            let str = c.encode_utf8(&mut buf);
            InputAction::BackendCall(BackendCommand::Write(str.as_bytes().to_vec()))
        }
        BindingAction::Esc(seq) => {
            InputAction::BackendCall(BackendCommand::Write(seq.as_bytes().to_vec()))
        }
        _ => InputAction::Ignore,
    }
}

fn process_mouse_wheel(
    backend: &TerminalBackend,
    state: &mut TerminalViewState,
    font_size: f32,
    unit: MouseWheelUnit,
    delta: Vec2,
    modifiers: Modifiers,
) -> InputAction {
    if delta.y == 0.0 {
        return InputAction::Ignore;
    }

    match wheel_target(backend.last_content().terminal_mode, modifiers.shift) {
        WheelTarget::Mouse => {
            let button = if delta.y > 0.0 {
                MouseButton::ScrollUp
            } else {
                MouseButton::ScrollDown
            };
            return InputAction::BackendCall(BackendCommand::MouseReport(
                button,
                modifiers,
                state.current_mouse_position_on_grid,
                true,
            ));
        }
        WheelTarget::Alternate => {
            let sequence = if delta.y > 0.0 {
                b"\x1b[A".as_slice()
            } else {
                b"\x1b[B".as_slice()
            };
            return InputAction::BackendCall(BackendCommand::Write(sequence.to_vec()));
        }
        WheelTarget::Local => {}
    }

    match unit {
        MouseWheelUnit::Line => {
            let lines = delta.y.signum() * delta.y.abs().ceil();
            InputAction::BackendCall(BackendCommand::Scroll(lines as i32))
        }
        MouseWheelUnit::Point => {
            state.scroll_pixels -= delta.y;
            let lines = (state.scroll_pixels / font_size).trunc();
            state.scroll_pixels %= font_size;
            if lines != 0.0 {
                InputAction::BackendCall(BackendCommand::Scroll(-lines as i32))
            } else {
                InputAction::Ignore
            }
        }
        MouseWheelUnit::Page => InputAction::Ignore,
    }
}

/// Holding a drag against an edge scrolls the local scrollback and extends the selection.
fn auto_scroll_selection(
    backend: &mut TerminalBackend,
    layout: &Response,
    state: &mut TerminalViewState,
) {
    if state.forward_mouse {
        let (pos, primary_down) = layout
            .ctx
            .input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
        let Some(pos) = pos.filter(|_| primary_down) else {
            state.forward_tick = 0.0;
            return;
        };
        let allow_drag = backend
            .last_content()
            .terminal_mode
            .intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG);
        let terminal_size = backend.last_content().terminal_size;
        if !allow_drag
            || !mouse_report_drag_started(
                state.press_pos,
                pos,
                Vec2::new(terminal_size.cell_width, terminal_size.cell_height),
            )
            || autoscroll_speed(
                pos.y,
                layout.rect.top(),
                layout.rect.bottom(),
                AUTOSCROLL_MARGIN,
            )
            .is_none()
        {
            state.forward_tick = 0.0;
            return;
        }

        // Keep feeding the TUI the edge position so its own selection can autoscroll.
        let dt = layout.ctx.input(|input| input.stable_dt).min(0.05);
        state.forward_tick += dt;
        if state.forward_tick >= 0.05 {
            state.forward_tick = 0.0;
            backend.process_command(BackendCommand::MouseReport(
                MouseButton::LeftMove,
                Modifiers::NONE,
                state.current_mouse_position_on_grid,
                true,
            ));
        }
        layout.ctx.request_repaint();
        return;
    }

    if !state.is_selecting {
        state.auto_scroll = 0.0;
        return;
    }

    let (pos, primary_down) = layout
        .ctx
        .input(|input| (input.pointer.latest_pos(), input.pointer.primary_down()));
    let Some(pos) = pos.filter(|_| primary_down) else {
        state.auto_scroll = 0.0;
        return;
    };
    if backend
        .last_content()
        .terminal_mode
        .intersects(TermMode::ALT_SCREEN | TermMode::MOUSE_MODE)
    {
        // A TUI owns its own scrollback; walking the terminal buffer would escape into shell history.
        state.auto_scroll = 0.0;
        return;
    }

    let Some((direction, speed)) = autoscroll_speed(
        pos.y,
        layout.rect.top(),
        layout.rect.bottom(),
        AUTOSCROLL_MARGIN,
    ) else {
        state.auto_scroll = 0.0;
        return;
    };

    let dt = layout.ctx.input(|input| input.stable_dt).min(0.05);
    state.auto_scroll += speed * dt;
    let lines = state.auto_scroll.trunc() as i32;
    if lines > 0 {
        state.auto_scroll -= lines as f32;
        backend.process_command(BackendCommand::Scroll(direction * lines));
        backend.process_command(BackendCommand::SelectUpdate(
            pos.x - layout.rect.min.x,
            pos.y - layout.rect.min.y,
        ));
    }
    layout.ctx.request_repaint();
}

fn autoscroll_speed(pointer_y: f32, top: f32, bottom: f32, margin: f32) -> Option<(i32, f32)> {
    let up = top + margin - pointer_y;
    if up > 0.0 {
        return Some((1, 10.0 + (up / margin).min(3.0) * 30.0));
    }
    let down = pointer_y - (bottom - margin);
    if down > 0.0 {
        return Some((-1, 10.0 + (down / margin).min(3.0) * 30.0));
    }
    None
}

#[derive(Debug, PartialEq, Eq)]
enum WheelTarget {
    Local,
    Mouse,
    Alternate,
}

fn wheel_target(mode: TermMode, shift: bool) -> WheelTarget {
    if shift {
        WheelTarget::Local
    } else if mode.intersects(TermMode::MOUSE_MODE) {
        WheelTarget::Mouse
    } else if mode.contains(TermMode::ALT_SCREEN) {
        WheelTarget::Alternate
    } else {
        WheelTarget::Local
    }
}

fn process_button_click(
    state: &mut TerminalViewState,
    layout: &Response,
    backend: &TerminalBackend,
    bindings_layout: &BindingsLayout,
    button: PointerButton,
    position: Pos2,
    modifiers: &Modifiers,
    pressed: bool,
) -> Vec<InputAction> {
    match button {
        PointerButton::Primary => process_left_button(
            state,
            layout,
            backend,
            bindings_layout,
            position,
            modifiers,
            pressed,
        ),
        _ => Vec::new(),
    }
}

fn update_mouse_position(
    state: &mut TerminalViewState,
    layout: &Response,
    backend: &TerminalBackend,
    position: Pos2,
) {
    let content = backend.last_content();
    state.current_mouse_position_on_grid = TerminalBackend::selection_point(
        position.x - layout.rect.min.x,
        position.y - layout.rect.min.y,
        &content.terminal_size,
        content.display_offset,
    );
}

fn forwards_mouse(mode: TermMode, shift: bool, link: bool) -> bool {
    mode.intersects(TermMode::MOUSE_MODE) && !shift && !link
}

fn process_left_button(
    state: &mut TerminalViewState,
    layout: &Response,
    backend: &TerminalBackend,
    bindings_layout: &BindingsLayout,
    position: Pos2,
    modifiers: &Modifiers,
    pressed: bool,
) -> Vec<InputAction> {
    update_mouse_position(state, layout, backend, position);
    let terminal_mode = backend.last_content().terminal_mode;
    let binding_action = bindings_layout.get_action(
        InputKind::Mouse(PointerButton::Primary),
        *modifiers,
        terminal_mode,
    );
    let forwarding = forwards_mouse(
        terminal_mode,
        modifiers.shift,
        binding_action == BindingAction::LinkOpen,
    );
    let mut actions = Vec::new();

    if pressed {
        state.press_pos = Some(position);
        state.is_selecting = false;
        state.auto_scroll = 0.0;
        state.forward_tick = 0.0;
        state.forward_mouse = forwarding;
        // A click both dismisses an old selection and starts a fresh one.
        actions.push(InputAction::BackendCall(BackendCommand::ClearSelection));
        if forwarding {
            actions.push(InputAction::BackendCall(BackendCommand::MouseReport(
                MouseButton::LeftButton,
                *modifiers,
                state.current_mouse_position_on_grid,
                true,
            )));
        }
        return actions;
    }

    state.auto_scroll = 0.0;
    state.forward_tick = 0.0;
    let forwarded = std::mem::take(&mut state.forward_mouse);
    if state.press_pos.take().is_none() {
        return actions;
    }
    if forwarded {
        actions.push(InputAction::BackendCall(BackendCommand::MouseReport(
            MouseButton::LeftButton,
            *modifiers,
            state.current_mouse_position_on_grid,
            false,
        )));
        return actions;
    }
    if std::mem::take(&mut state.is_selecting) {
        return actions;
    }

    if layout.double_clicked() || layout.triple_clicked() {
        actions.push(InputAction::BackendCall(build_start_select_command(
            layout, position,
        )));
        return actions;
    }

    if binding_action == BindingAction::LinkOpen {
        actions.push(InputAction::BackendCall(BackendCommand::ProcessLink(
            LinkAction::Open,
            state.current_mouse_position_on_grid,
        )));
    } else if terminal_mode.intersects(TermMode::MOUSE_MODE) && !modifiers.shift {
        // Send a click only after it was not a drag, so left-drag is always selection.
        for pressed in [true, false] {
            actions.push(InputAction::BackendCall(BackendCommand::MouseReport(
                MouseButton::LeftButton,
                *modifiers,
                state.current_mouse_position_on_grid,
                pressed,
            )));
        }
    }

    actions
}

fn build_start_select_command(layout: &Response, cursor_position: Pos2) -> BackendCommand {
    let selection_type = if layout.double_clicked() {
        SelectionType::Semantic
    } else if layout.triple_clicked() {
        SelectionType::Lines
    } else {
        SelectionType::Simple
    };

    BackendCommand::SelectStart(
        selection_type,
        cursor_position.x - layout.rect.min.x,
        cursor_position.y - layout.rect.min.y,
    )
}

fn process_mouse_move(
    state: &mut TerminalViewState,
    layout: &Response,
    backend: &TerminalBackend,
    position: Pos2,
    modifiers: &Modifiers,
) -> Vec<InputAction> {
    let cursor_x = position.x - layout.rect.min.x;
    let cursor_y = position.y - layout.rect.min.y;
    update_mouse_position(state, layout, backend, position);

    let mut actions = vec![];

    if state.forward_mouse {
        let allow_drag = backend
            .last_content()
            .terminal_mode
            .intersects(TermMode::MOUSE_MOTION | TermMode::MOUSE_DRAG);
        let terminal_size = backend.last_content().terminal_size;
        if allow_drag
            && mouse_report_drag_started(
                state.press_pos,
                position,
                Vec2::new(terminal_size.cell_width, terminal_size.cell_height),
            )
            && layout.ctx.input(|input| input.pointer.primary_down())
        {
            actions.push(InputAction::BackendCall(BackendCommand::MouseReport(
                MouseButton::LeftMove,
                *modifiers,
                state.current_mouse_position_on_grid,
                true,
            )));
        }
        return actions;
    }

    if let Some(press_pos) = state.press_pos {
        if !state.is_selecting && mouse_drag_started(Some(press_pos), position) {
            state.is_selecting = true;
            actions.push(InputAction::BackendCall(build_start_select_command(
                layout, press_pos,
            )));
        }
        if state.is_selecting {
            actions.push(InputAction::BackendCall(BackendCommand::SelectUpdate(
                cursor_x, cursor_y,
            )));
        }
    }

    // Handle link hover if applicable
    if modifiers.command_only() {
        actions.push(InputAction::BackendCall(BackendCommand::ProcessLink(
            LinkAction::Hover,
            state.current_mouse_position_on_grid,
        )));
    }

    actions
}

#[cfg(test)]
mod wheel_tests {
    use super::{wheel_target, WheelTarget};
    use alacritty_terminal::term::TermMode;

    #[test]
    fn mouse_mode_gets_wheel_reports() {
        assert_eq!(
            wheel_target(TermMode::MOUSE_MODE, false),
            WheelTarget::Mouse
        );
    }

    #[test]
    fn alternate_screen_gets_arrow_keys() {
        assert_eq!(
            wheel_target(TermMode::ALT_SCREEN, false),
            WheelTarget::Alternate
        );
    }

    #[test]
    fn shift_always_scrolls_the_local_buffer() {
        assert_eq!(wheel_target(TermMode::MOUSE_MODE, true), WheelTarget::Local);
        assert_eq!(wheel_target(TermMode::ALT_SCREEN, true), WheelTarget::Local);
    }

    #[test]
    fn a_normal_prompt_scrolls_the_local_buffer() {
        assert_eq!(wheel_target(TermMode::empty(), false), WheelTarget::Local);
    }

    #[test]
    fn autoscroll_follows_the_pointer_edge() {
        assert_eq!(super::autoscroll_speed(300.0, 0.0, 600.0, 20.0), None);

        let (direction, near) = super::autoscroll_speed(15.0, 0.0, 600.0, 20.0).unwrap();
        assert_eq!(direction, 1);
        let (_, far) = super::autoscroll_speed(-100.0, 0.0, 600.0, 20.0).unwrap();
        assert!(far > near);

        let (direction, _) = super::autoscroll_speed(595.0, 0.0, 600.0, 20.0).unwrap();
        assert_eq!(direction, -1);
    }

    #[test]
    fn autoscroll_skips_tuis_that_own_their_scrollback() {
        let full = TermMode::ALT_SCREEN | TermMode::MOUSE_MODE;
        assert!(!TermMode::empty().intersects(full));
        assert!(TermMode::ALT_SCREEN.intersects(full));
        assert!(TermMode::MOUSE_MODE.intersects(full));
    }

    #[test]
    fn mouse_drags_go_to_the_tui_unless_shift_or_link() {
        let opencode = TermMode::SGR_MOUSE | TermMode::MOUSE_MOTION;
        assert!(super::forwards_mouse(opencode, false, false));
        assert!(!super::forwards_mouse(opencode, true, false));
        assert!(!super::forwards_mouse(opencode, false, true));
        assert!(!super::forwards_mouse(TermMode::empty(), false, false));
        assert!(!super::forwards_mouse(TermMode::ALT_SCREEN, false, false));
    }

    #[test]
    fn unsupported_close_icons_render_as_ascii() {
        assert_eq!(super::terminal_character('✕'), 'x');
        assert_eq!(super::terminal_character('✖'), 'x');
        assert_eq!(super::terminal_character('×'), '×');
    }

    #[test]
    fn opencode_braille_spinner_frames_render_as_ascii() {
        let frames = ['⠋', '⠙', '⠹', '⠸', '⠼', '⠴', '⠦', '⠧', '⠇', '⠏'];
        assert!(frames
            .into_iter()
            .all(|frame| super::terminal_character(frame).is_ascii()));
    }

    #[test]
    fn mouse_jitter_does_not_start_a_drag() {
        let start = egui::pos2(10.0, 10.0);
        assert!(!super::mouse_drag_started(Some(start), egui::pos2(13.0, 10.0)));
        assert!(super::mouse_drag_started(Some(start), egui::pos2(14.0, 10.0)));
        assert!(!super::mouse_drag_started(None, egui::pos2(20.0, 20.0)));
    }

    #[test]
    fn mouse_report_drag_requires_a_terminal_cell_of_movement() {
        let start = egui::pos2(10.0, 10.0);
        let cell = egui::vec2(8.0, 16.0);
        assert!(!super::mouse_report_drag_started(
            Some(start),
            egui::pos2(17.0, 10.0),
            cell
        ));
        assert!(super::mouse_report_drag_started(
            Some(start),
            egui::pos2(18.0, 10.0),
            cell
        ));
        assert!(super::mouse_report_drag_started(
            Some(start),
            egui::pos2(10.0, 26.0),
            cell
        ));
    }
}
