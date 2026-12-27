//! Native, transparent annotation canvas used over real PDF pages.
use iced::keyboard::{self, Key, key::Named};
use iced::mouse;
use iced::widget::canvas::{self, Action, Frame, Geometry, Path, Program, Stroke, Text};
use iced::{Color, Point, Rectangle, Renderer, Size, Theme, Vector};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tool {
    Select,
    Pen,
    Highlight,
    Rectangle,
    Circle,
    Line,
    Arrow,
    TextBox,
    Note,
    Eraser,
}

#[derive(Debug, Clone)]
pub struct Mark {
    pub tool: Tool,
    pub points: Vec<Point>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub enum CanvasTextEdit {
    Char(char),
    Backspace,
    Newline,
    Finish,
}

#[derive(Debug, Clone)]
pub struct ClickableTextLine {
    pub text: String,
    pub norm_rect: [f32; 4],
    pub font_size_pt: f32,
    pub op_indices: Vec<usize>,
    pub origin_pdf: [f32; 2],
    pub width_pt: f32,
    pub font_family: String,
    pub bold: bool,
    pub italic: bool,
    pub rgb: [u8; 3],
}

#[derive(Debug, Clone)]
pub struct InlineEditState {
    pub norm_rect: [f32; 4],
    pub text: String,
    pub font_size: f32,
    pub rgb: [u8; 3],
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub font_family_name: Option<String>,
    pub op_indices: Vec<usize>,
    pub origin_pdf: [f32; 2],
    pub width_pt: f32,
}

#[derive(Debug, Clone)]
pub enum CanvasAction {
    AddMark(Mark),
    UpdateEditingText(CanvasTextEdit),
    EraseAt(Point),
    SelectAt(Point),
    ActivateOrCreateNote(Point),
    ActivateTextBox(usize),
    ResizeMark { index: usize, bottom_right: Point },
    MoveMark { index: usize, delta: Vector },
    SelectTextLine(usize),
    SelectTextLines(Vec<usize>),
    StartInlineSelect([f32; 4]),
    InlineTextEdit(CanvasTextEdit),
    FocusInlineCanvas,
    CommitInlineEdit,
    CancelInlineEdit,
    ClearEditing,
}

/// Only transient drag state lives in Iced widget-local state; all committed marks
/// live in `OpenTab` so toast updates, tool switches, and page changes never wipe them.
#[derive(Debug, Default)]
pub struct State {
    drawing: Option<Mark>,
    erasing: bool,
    resizing: Option<usize>,
    moving: Option<(usize, Point)>,
    selecting_region: Option<(Point, Point)>,
}

/// Program borrowing persisted per-page marks from `OpenTab`.
pub struct CanvasOverlay<'a, Message> {
    pub tool: Tool,
    pub marks: &'a [Mark],
    pub selected: Option<usize>,
    pub editing: Option<usize>,
    pub edit_mode: bool,
    pub text_lines: &'a [ClickableTextLine],
    pub inline_edit: Option<&'a InlineEditState>,
    pub inline_keyboard_active: bool,
    pub on_action: fn(CanvasAction) -> Message,
}

/// Map widget coordinates into unrotated PDF points, accounting for page rotation.
pub fn widget_to_pdf(point: Point, page_size: Size, zoom: f32, rotation_deg: u16) -> Point {
    let z = zoom.max(0.001);
    let p = Point::new(point.x / z, point.y / z);
    match rotation_deg % 360 {
        90 => Point::new(p.y, page_size.height - p.x),
        180 => Point::new(page_size.width - p.x, page_size.height - p.y),
        270 => Point::new(page_size.width - p.y, p.x),
        _ => p,
    }
}

/// Map unrotated PDF points into widget coordinates, accounting for page rotation.
pub fn pdf_to_widget(point: Point, page_size: Size, zoom: f32, rotation_deg: u16) -> Point {
    let p = match rotation_deg % 360 {
        90 => Point::new(page_size.height - point.y, point.x),
        180 => Point::new(page_size.width - point.x, page_size.height - point.y),
        270 => Point::new(point.y, page_size.width - point.x),
        _ => point,
    };
    Point::new(p.x * zoom, p.y * zoom)
}

fn normalized_rect(a: Point, b: Point) -> Rectangle {
    Rectangle::new(
        Point::new(a.x.min(b.x), a.y.min(b.y)),
        Size::new((b.x - a.x).abs(), (b.y - a.y).abs()),
    )
}

/// Wrap text into lines fitting within `max_width_px`, breaking long unbroken tokens.
pub fn wrap_text_lines(text: &str, max_width_px: f32, font_size: f32) -> Vec<String> {
    let char_w = (font_size * 0.56).max(4.0);
    let max_chars = ((max_width_px / char_w).floor() as usize).max(1);
    let mut lines = Vec::new();
    for para in text.split('\n') {
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut current = String::new();
        let mut current_len = 0usize;
        for token in para.split_inclusive(' ') {
            let token_chars: Vec<char> = token.chars().collect();
            let trimmed_len = token.trim_end_matches(' ').chars().count();
            if current_len + trimmed_len <= max_chars || current.is_empty() {
                if current_len + token_chars.len() <= max_chars {
                    current.push_str(token);
                    current_len += token_chars.len();
                    continue;
                }
                if trimmed_len <= max_chars && !current.is_empty() {
                    lines.push(current.trim_end_matches(' ').to_string());
                    current = token.to_string();
                    current_len = token_chars.len();
                    continue;
                }
                // Hard-break long unbroken token.
                for ch in token_chars {
                    if current_len >= max_chars {
                        lines.push(current);
                        current = String::new();
                        current_len = 0;
                    }
                    current.push(ch);
                    current_len += 1;
                }
            } else {
                lines.push(current.trim_end_matches(' ').to_string());
                current = String::new();
                current_len = 0;
                if token_chars.len() <= max_chars {
                    current.push_str(token);
                    current_len = token_chars.len();
                } else {
                    for ch in token_chars {
                        if current_len >= max_chars {
                            lines.push(current);
                            current = String::new();
                            current_len = 0;
                        }
                        current.push(ch);
                        current_len += 1;
                    }
                }
            }
        }
        lines.push(current.trim_end_matches(' ').to_string());
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

/// Compute the displayed rectangle for a mark, auto-expanding height for wrapped text/notes.
pub fn text_box_effective_rect(mark: &Mark) -> Rectangle {
    let Some(&a) = mark.points.first() else {
        return Rectangle::new(Point::ORIGIN, Size::ZERO);
    };
    let b = mark.points.get(1).copied().unwrap_or(a);
    let rect = normalized_rect(a, b);
    let (font_size, line_h, min_h) = match mark.tool {
        Tool::TextBox => (14.0, 18.0, 36.0),
        Tool::Note => (13.0, 17.0, 70.0),
        _ => return rect,
    };
    let inner_w = (rect.width - 16.0).max(20.0);
    let lines = wrap_text_lines(&mark.text, inner_w, font_size);
    let needed_h = (lines.len() as f32 * line_h + 18.0)
        .max(rect.height)
        .max(min_h);
    Rectangle::new(rect.position(), Size::new(rect.width, needed_h))
}

fn resize_handle_rect(rect: Rectangle) -> Rectangle {
    Rectangle::new(
        Point::new(rect.x + rect.width - 10.0, rect.y + rect.height - 10.0),
        Size::new(10.0, 10.0),
    )
}

fn point_in_rect(point: Point, rect: Rectangle, pad: f32) -> bool {
    point.x >= rect.x - pad
        && point.x <= rect.x + rect.width + pad
        && point.y >= rect.y - pad
        && point.y <= rect.y + rect.height + pad
}

fn is_resizable(tool: Tool) -> bool {
    matches!(tool, Tool::Rectangle | Tool::TextBox | Tool::Note)
}

fn point_to_segment_distance(p: Point, a: Point, b: Point) -> f32 {
    let dx = b.x - a.x;
    let dy = b.y - a.y;
    let len_sq = dx * dx + dy * dy;
    if len_sq <= f32::EPSILON {
        return ((p.x - a.x).powi(2) + (p.y - a.y).powi(2)).sqrt();
    }
    let t = (((p.x - a.x) * dx + (p.y - a.y) * dy) / len_sq).clamp(0.0, 1.0);
    let proj_x = a.x + t * dx;
    let proj_y = a.y + t * dy;
    ((p.x - proj_x).powi(2) + (p.y - proj_y).powi(2)).sqrt()
}

/// True when `point` hits any part of `mark` within `radius` logical pixels.
pub fn mark_hits_point(mark: &Mark, point: Point, radius: f32) -> bool {
    let Some(&a) = mark.points.first() else {
        return false;
    };
    let b = mark.points.get(1).copied().unwrap_or(a);
    match mark.tool {
        Tool::Pen | Tool::Highlight => {
            if mark.points.len() == 1 {
                return point_to_segment_distance(point, a, a) <= radius;
            }
            mark.points
                .windows(2)
                .any(|seg| point_to_segment_distance(point, seg[0], seg[1]) <= radius)
        }
        Tool::Line | Tool::Arrow => point_to_segment_distance(point, a, b) <= radius,
        Tool::Rectangle => {
            let r = normalized_rect(a, b);
            point_in_rect(point, r, radius)
        }
        Tool::TextBox | Tool::Note => {
            let r = text_box_effective_rect(mark);
            point_in_rect(point, r, radius)
        }
        Tool::Circle => {
            let r = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
            let dist = ((point.x - a.x).powi(2) + (point.y - a.y).powi(2)).sqrt();
            dist <= r + radius
        }
        Tool::Select | Tool::Eraser => false,
    }
}

impl<Message> Program<Message> for CanvasOverlay<'_, Message> {
    type State = State;

    fn update(
        &self,
        state: &mut State,
        event: &canvas::Event,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Option<Action<Message>> {
        if let canvas::Event::Keyboard(keyboard::Event::KeyPressed {
            key,
            text,
            modifiers,
            ..
        }) = event
            && ((self.inline_edit.is_some() && self.inline_keyboard_active)
                || self.editing.is_some())
        {
            let is_inline = self.inline_edit.is_some() && self.inline_keyboard_active;
            match key {
                Key::Named(Named::Escape) => {
                    return Some(Action::publish((self.on_action)(if is_inline {
                        CanvasAction::CancelInlineEdit
                    } else {
                        CanvasAction::UpdateEditingText(CanvasTextEdit::Finish)
                    })));
                }
                Key::Named(Named::Backspace) => {
                    return Some(Action::publish((self.on_action)(if is_inline {
                        CanvasAction::InlineTextEdit(CanvasTextEdit::Backspace)
                    } else {
                        CanvasAction::UpdateEditingText(CanvasTextEdit::Backspace)
                    })));
                }
                Key::Named(Named::Enter) => {
                    return Some(Action::publish((self.on_action)(if is_inline {
                        CanvasAction::InlineTextEdit(CanvasTextEdit::Newline)
                    } else {
                        CanvasAction::UpdateEditingText(CanvasTextEdit::Newline)
                    })));
                }
                Key::Named(Named::Space) => {
                    return Some(Action::publish((self.on_action)(if is_inline {
                        CanvasAction::InlineTextEdit(CanvasTextEdit::Char(' '))
                    } else {
                        CanvasAction::UpdateEditingText(CanvasTextEdit::Char(' '))
                    })));
                }
                _ => {
                    if !modifiers.control()
                        && !modifiers.alt()
                        && let Some(s) = text
                        && let Some(ch) = s.chars().find(|ch| !ch.is_control())
                    {
                        return Some(Action::publish((self.on_action)(if is_inline {
                            CanvasAction::InlineTextEdit(CanvasTextEdit::Char(ch))
                        } else {
                            CanvasAction::UpdateEditingText(CanvasTextEdit::Char(ch))
                        })));
                    }
                }
            }
        }

        if matches!(
            event,
            canvas::Event::Mouse(mouse::Event::ButtonReleased(mouse::Button::Left))
        ) {
            state.erasing = false;
            state.resizing = None;
            state.moving = None;
            if let Some((start, end)) = state.selecting_region.take() {
                let r = normalized_rect(start, end);
                if bounds.width > 1.0 && bounds.height > 1.0 {
                    if r.width < 8.0 && r.height < 8.0 {
                        let nx = start.x / bounds.width;
                        let ny = start.y / bounds.height;
                        if let Some((line_idx, _)) =
                            self.text_lines.iter().enumerate().find(|(_, line)| {
                                nx >= line.norm_rect[0] - 0.006
                                    && nx <= line.norm_rect[2] + 0.006
                                    && ny >= line.norm_rect[1] - 0.006
                                    && ny <= line.norm_rect[3] + 0.006
                            })
                        {
                            return Some(Action::publish((self.on_action)(
                                CanvasAction::SelectTextLine(line_idx),
                            )));
                        }
                    } else {
                        let nx1 = (r.x / bounds.width).clamp(0.0, 1.0);
                        let ny1 = (r.y / bounds.height).clamp(0.0, 1.0);
                        let nx2 = ((r.x + r.width) / bounds.width).clamp(0.0, 1.0);
                        let ny2 = ((r.y + r.height) / bounds.height).clamp(0.0, 1.0);
                        let hits: Vec<usize> = self
                            .text_lines
                            .iter()
                            .enumerate()
                            .filter_map(|(i, line)| {
                                let lr = line.norm_rect;
                                let overlaps =
                                    lr[2] >= nx1 && lr[0] <= nx2 && lr[3] >= ny1 && lr[1] <= ny2;
                                overlaps.then_some(i)
                            })
                            .collect();
                        if hits.len() == 1 {
                            return Some(Action::publish((self.on_action)(
                                CanvasAction::SelectTextLine(hits[0]),
                            )));
                        } else if hits.len() > 1 {
                            return Some(Action::publish((self.on_action)(
                                CanvasAction::SelectTextLines(hits),
                            )));
                        }
                    }
                }
                return Some(Action::request_redraw());
            }
            if let Some(mut mark) = state.drawing.take() {
                if mark.tool == Tool::TextBox {
                    let a = mark.points[0];
                    let b = mark.points.get(1).copied().unwrap_or(a);
                    let w = (b.x - a.x).abs().max(150.0);
                    let h = (b.y - a.y).abs().max(36.0);
                    let tl = Point::new(a.x.min(b.x), a.y.min(b.y));
                    mark.points = vec![tl, Point::new(tl.x + w, tl.y + h)];
                }
                return Some(Action::publish((self.on_action)(CanvasAction::AddMark(
                    mark,
                ))));
            }
            return None;
        }

        let point = cursor.position_in(bounds)?;
        match event {
            canvas::Event::Mouse(mouse::Event::ButtonPressed(mouse::Button::Left)) => {
                if matches!(self.tool, Tool::Select | Tool::TextBox | Tool::Note)
                    && let Some(idx) = self.selected.or(self.editing)
                    && let Some(mark) = self.marks.get(idx)
                    && is_resizable(mark.tool)
                {
                    let rect = text_box_effective_rect(mark);
                    if point_in_rect(point, resize_handle_rect(rect), 4.0) {
                        state.resizing = Some(idx);
                        return Some(Action::request_redraw());
                    }
                }
                match self.tool {
                    Tool::Select => {
                        if let Some(inline) = self.inline_edit {
                            let r = Rectangle::new(
                                Point::new(
                                    inline.norm_rect[0] * bounds.width,
                                    inline.norm_rect[1] * bounds.height,
                                ),
                                Size::new(
                                    (inline.norm_rect[2] - inline.norm_rect[0]) * bounds.width,
                                    (inline.norm_rect[3] - inline.norm_rect[1]) * bounds.height,
                                ),
                            );
                            if !point_in_rect(point, r, 4.0) {
                                return Some(Action::publish((self.on_action)(
                                    CanvasAction::CommitInlineEdit,
                                )));
                            }
                            return Some(Action::publish((self.on_action)(
                                CanvasAction::FocusInlineCanvas,
                            )));
                        }
                        if let Some((i, _)) =
                            self.marks.iter().enumerate().rev().find(|(_, m)| {
                                is_resizable(m.tool) && mark_hits_point(m, point, 6.0)
                            })
                        {
                            state.moving = Some((i, point));
                            Some(Action::publish((self.on_action)(CanvasAction::SelectAt(
                                point,
                            ))))
                        } else if self.edit_mode {
                            state.selecting_region = Some((point, point));
                            Some(Action::request_redraw())
                        } else {
                            Some(Action::publish((self.on_action)(CanvasAction::SelectAt(
                                point,
                            ))))
                        }
                    }
                    Tool::Note => Some(Action::publish((self.on_action)(
                        CanvasAction::ActivateOrCreateNote(point),
                    ))),
                    Tool::TextBox => {
                        if let Some((i, _)) =
                            self.marks.iter().enumerate().rev().find(|(_, mark)| {
                                mark.tool == Tool::TextBox && mark_hits_point(mark, point, 4.0)
                            })
                        {
                            Some(Action::publish((self.on_action)(
                                CanvasAction::ActivateTextBox(i),
                            )))
                        } else {
                            state.drawing = Some(Mark {
                                tool: Tool::TextBox,
                                points: vec![point],
                                text: String::new(),
                            });
                            Some(Action::publish((self.on_action)(
                                CanvasAction::ClearEditing,
                            )))
                        }
                    }
                    Tool::Eraser => {
                        if let Some(inline) = self.inline_edit {
                            let r = Rectangle::new(
                                Point::new(
                                    inline.norm_rect[0] * bounds.width,
                                    inline.norm_rect[1] * bounds.height,
                                ),
                                Size::new(
                                    ((inline.norm_rect[2] - inline.norm_rect[0]) * bounds.width)
                                        .max(16.0),
                                    ((inline.norm_rect[3] - inline.norm_rect[1]) * bounds.height)
                                        .max(18.0),
                                ),
                            );
                            if point_in_rect(point, r, 10.0) {
                                return Some(Action::publish((self.on_action)(
                                    CanvasAction::CancelInlineEdit,
                                )));
                            }
                        }
                        state.erasing = true;
                        Some(Action::publish((self.on_action)(CanvasAction::EraseAt(
                            point,
                        ))))
                    }
                    tool => {
                        state.drawing = Some(Mark {
                            tool,
                            points: vec![point],
                            text: String::new(),
                        });
                        Some(Action::publish((self.on_action)(
                            CanvasAction::ClearEditing,
                        )))
                    }
                }
            }
            canvas::Event::Mouse(mouse::Event::CursorMoved { .. }) => {
                if let Some(idx) = state.resizing {
                    return Some(Action::publish((self.on_action)(
                        CanvasAction::ResizeMark {
                            index: idx,
                            bottom_right: point,
                        },
                    )));
                }
                if let Some((idx, last)) = &mut state.moving {
                    let delta = Vector::new(point.x - last.x, point.y - last.y);
                    *last = point;
                    if delta.x.abs() > 0.0 || delta.y.abs() > 0.0 {
                        return Some(Action::publish((self.on_action)(CanvasAction::MoveMark {
                            index: *idx,
                            delta,
                        })));
                    }
                    return None;
                }
                if let Some((_, end)) = &mut state.selecting_region {
                    *end = point;
                    return Some(Action::request_redraw());
                }
                if self.tool == Tool::Eraser && state.erasing {
                    if self
                        .marks
                        .iter()
                        .any(|mark| mark_hits_point(mark, point, 18.0))
                    {
                        return Some(Action::publish((self.on_action)(CanvasAction::EraseAt(
                            point,
                        ))));
                    }
                    return None;
                }
                if let Some(mark) = &mut state.drawing {
                    if mark.tool == Tool::Pen
                        || mark.tool == Tool::Highlight
                        || mark.points.len() == 1
                    {
                        let last = mark.points[mark.points.len() - 1];
                        let dx = point.x - last.x;
                        let dy = point.y - last.y;
                        if dx * dx + dy * dy >= 4.0 {
                            mark.points.push(point);
                        }
                    } else {
                        mark.points[1] = point;
                    }
                    Some(Action::request_redraw())
                } else {
                    None
                }
            }
            _ => None,
        }
    }

    fn draw(
        &self,
        state: &State,
        renderer: &Renderer,
        _theme: &Theme,
        bounds: Rectangle,
        cursor: mouse::Cursor,
    ) -> Vec<Geometry> {
        let mut frame = Frame::new(renderer, bounds.size());
        for (i, mark) in self.marks.iter().enumerate() {
            draw_mark(
                &mut frame,
                mark,
                self.selected == Some(i),
                self.editing == Some(i),
            );
        }
        if let Some(mark) = &state.drawing {
            draw_mark(&mut frame, mark, false, false);
        }
        if self.edit_mode
            && self.inline_edit.is_none()
            && let Some(pos) = cursor.position_in(bounds)
            && bounds.width > 1.0
            && bounds.height > 1.0
        {
            let nx = pos.x / bounds.width;
            let ny = pos.y / bounds.height;
            if let Some(line) = self.text_lines.iter().find(|line| {
                nx >= line.norm_rect[0] - 0.004
                    && nx <= line.norm_rect[2] + 0.004
                    && ny >= line.norm_rect[1] - 0.004
                    && ny <= line.norm_rect[3] + 0.004
            }) {
                let r = Rectangle::new(
                    Point::new(
                        line.norm_rect[0] * bounds.width,
                        line.norm_rect[1] * bounds.height,
                    ),
                    Size::new(
                        ((line.norm_rect[2] - line.norm_rect[0]) * bounds.width).max(12.0),
                        ((line.norm_rect[3] - line.norm_rect[1]) * bounds.height).max(12.0),
                    ),
                );
                frame.stroke(
                    &Path::rectangle(r.position(), r.size()),
                    Stroke {
                        style: canvas::Style::Solid(Color::from_rgba8(37, 99, 235, 0.72)),
                        width: 1.25,
                        ..Stroke::default()
                    },
                );
            }
        }
        if let Some((start, end)) = state.selecting_region {
            let r = normalized_rect(start, end);
            if r.width >= 8.0 || r.height >= 8.0 {
                if bounds.width > 1.0 && bounds.height > 1.0 {
                    let nx1 = (r.x / bounds.width).clamp(0.0, 1.0);
                    let ny1 = (r.y / bounds.height).clamp(0.0, 1.0);
                    let nx2 = ((r.x + r.width) / bounds.width).clamp(0.0, 1.0);
                    let ny2 = ((r.y + r.height) / bounds.height).clamp(0.0, 1.0);
                    for line in self.text_lines {
                        let lr = line.norm_rect;
                        if lr[2] >= nx1 && lr[0] <= nx2 && lr[3] >= ny1 && lr[1] <= ny2 {
                            let hrect = Rectangle::new(
                                Point::new(lr[0] * bounds.width, lr[1] * bounds.height),
                                Size::new(
                                    ((lr[2] - lr[0]) * bounds.width).max(12.0),
                                    ((lr[3] - lr[1]) * bounds.height).max(12.0),
                                ),
                            );
                            frame.fill_rectangle(
                                hrect.position(),
                                hrect.size(),
                                Color::from_rgba8(37, 99, 235, 0.16),
                            );
                        }
                    }
                }
                frame.fill_rectangle(r.position(), r.size(), Color::from_rgba8(37, 99, 235, 0.12));
                frame.stroke(
                    &Path::rectangle(r.position(), r.size()),
                    Stroke {
                        style: canvas::Style::Solid(Color::from_rgb8(37, 99, 235)),
                        width: 1.5,
                        ..Stroke::default()
                    },
                );
            }
        }
        if let Some(inline) = self.inline_edit {
            let r = Rectangle::new(
                Point::new(
                    inline.norm_rect[0] * bounds.width,
                    inline.norm_rect[1] * bounds.height,
                ),
                Size::new(
                    ((inline.norm_rect[2] - inline.norm_rect[0]) * bounds.width).max(16.0),
                    ((inline.norm_rect[3] - inline.norm_rect[1]) * bounds.height).max(18.0),
                ),
            );
            let fg = Color::from_rgb8(inline.rgb[0], inline.rgb[1], inline.rgb[2]);
            let border_color = Color::from_rgb8(37, 99, 235);
            let font_size = inline.font_size.max(8.0);
            let line_h = font_size * 1.3;
            let preview = if inline.text.is_empty() {
                "|".to_string()
            } else {
                format!("{}|", inline.text)
            };
            let lines = wrap_text_lines(&preview, (r.width - 6.0).max(16.0), font_size);
            let eff_h = (lines.len() as f32 * line_h + 6.0).max(r.height);
            let draw_rect = Rectangle::new(r.position(), Size::new(r.width, eff_h));
            frame.fill_rectangle(draw_rect.position(), draw_rect.size(), Color::WHITE);
            frame.stroke(
                &Path::rectangle(draw_rect.position(), draw_rect.size()),
                Stroke {
                    style: canvas::Style::Solid(border_color),
                    width: 1.5,
                    ..Stroke::default()
                },
            );
            let mut preview_font = match inline.font_family_name.as_deref() {
                Some(name) if !name.is_empty() => iced::Font::with_name(intern_font_name(name)),
                _ => iced::Font::DEFAULT,
            };
            if inline.bold {
                preview_font.weight = iced::font::Weight::Bold;
            }
            if inline.italic {
                preview_font.style = iced::font::Style::Italic;
            }
            for (li, line) in lines.iter().enumerate() {
                let y = draw_rect.y + 3.0 + li as f32 * line_h;
                frame.fill_text(Text {
                    content: line.clone(),
                    position: Point::new(draw_rect.x + 3.0, y),
                    color: fg,
                    size: font_size.into(),
                    font: preview_font,
                    ..Text::default()
                });
                if inline.underline && !line.is_empty() && line != "|" {
                    let uw = line.trim_end_matches('|').len() as f32 * font_size * 0.56;
                    if uw > 1.0 {
                        frame.stroke(
                            &Path::line(
                                Point::new(draw_rect.x + 3.0, y + font_size + 1.0),
                                Point::new(draw_rect.x + 3.0 + uw, y + font_size + 1.0),
                            ),
                            Stroke {
                                style: canvas::Style::Solid(fg),
                                width: 1.0,
                                ..Stroke::default()
                            },
                        );
                    }
                }
            }
        }
        vec![frame.into_geometry()]
    }
}

fn draw_mark(frame: &mut Frame, mark: &Mark, selected: bool, editing: bool) {
    let Some(a) = mark.points.first().copied() else {
        return;
    };
    let b = mark.points.get(1).copied().unwrap_or(a);
    let accent = Color::from_rgb8(220, 25, 56);
    let color = if mark.tool == Tool::Highlight {
        Color::from_rgba8(255, 220, 50, 0.42)
    } else {
        accent
    };
    let style = Stroke {
        style: canvas::Style::Solid(color),
        width: if mark.tool == Tool::Highlight {
            12.0
        } else if selected || editing {
            2.5
        } else {
            2.0
        },
        ..Stroke::default()
    };
    match mark.tool {
        Tool::Pen | Tool::Highlight => {
            if mark.points.len() > 1 {
                let path = Path::new(|p| {
                    p.move_to(a);
                    for q in mark.points.iter().skip(1) {
                        p.line_to(*q);
                    }
                });
                frame.stroke(&path, style);
            }
        }
        Tool::Circle => {
            let r = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt();
            frame.stroke(&Path::circle(a, r), style);
        }
        Tool::Rectangle => {
            let rect = normalized_rect(a, b);
            frame.stroke(&Path::rectangle(rect.position(), rect.size()), style);
            if selected || editing {
                draw_resize_handle(frame, rect, accent);
            }
        }
        Tool::TextBox => {
            let rect = text_box_effective_rect(mark);
            frame.fill_rectangle(
                rect.position(),
                rect.size(),
                Color::from_rgba8(255, 255, 255, 0.92),
            );
            frame.stroke(&Path::rectangle(rect.position(), rect.size()), style);
            let display = if mark.text.is_empty() {
                if editing {
                    "|".to_string()
                } else {
                    "Type text...".to_string()
                }
            } else if editing {
                format!("{}|", mark.text)
            } else {
                mark.text.clone()
            };
            let text_color = if mark.text.is_empty() && !editing {
                Color::from_rgb8(130, 134, 145)
            } else {
                Color::from_rgb8(29, 32, 38)
            };
            let lines = wrap_text_lines(&display, (rect.width - 16.0).max(20.0), 14.0);
            for (line_idx, line) in lines.iter().enumerate() {
                frame.fill_text(Text {
                    content: line.clone(),
                    position: Point::new(rect.x + 8.0, rect.y + 8.0 + line_idx as f32 * 18.0),
                    color: text_color,
                    size: 14.0.into(),
                    ..Text::default()
                });
            }
            if selected || editing {
                draw_resize_handle(frame, rect, accent);
            }
        }
        Tool::Note => {
            let rect = text_box_effective_rect(mark);
            frame.fill_rectangle(
                rect.position(),
                rect.size(),
                Color::from_rgb8(254, 240, 138),
            );
            frame.stroke(
                &Path::rectangle(rect.position(), rect.size()),
                Stroke {
                    style: canvas::Style::Solid(if editing {
                        accent
                    } else {
                        Color::from_rgb8(202, 138, 4)
                    }),
                    width: if editing { 2.0 } else { 1.5 },
                    ..Stroke::default()
                },
            );
            let display = if mark.text.is_empty() {
                if editing {
                    "|".to_string()
                } else {
                    "Type note...".to_string()
                }
            } else if editing {
                format!("{}|", mark.text)
            } else {
                mark.text.clone()
            };
            let text_color = if mark.text.is_empty() && !editing {
                Color::from_rgb8(120, 100, 40)
            } else {
                Color::from_rgb8(29, 32, 38)
            };
            let lines = wrap_text_lines(&display, (rect.width - 16.0).max(20.0), 13.0);
            for (line_idx, line) in lines.iter().enumerate() {
                frame.fill_text(Text {
                    content: line.clone(),
                    position: Point::new(rect.x + 8.0, rect.y + 8.0 + line_idx as f32 * 17.0),
                    color: text_color,
                    size: 13.0.into(),
                    ..Text::default()
                });
            }
            if selected || editing {
                draw_resize_handle(frame, rect, accent);
            }
        }
        Tool::Line | Tool::Arrow => {
            let path = Path::line(a, b);
            frame.stroke(&path, style);
            if mark.tool == Tool::Arrow {
                let d = Vector::new(b.x - a.x, b.y - a.y);
                let len = (d.x * d.x + d.y * d.y).sqrt().max(1.0);
                let ux = d.x / len;
                let uy = d.y / len;
                for sign in [-1.0, 1.0] {
                    frame.stroke(
                        &Path::line(
                            b,
                            Point::new(
                                b.x - ux * 12.0 - sign * uy * 7.0,
                                b.y - uy * 12.0 + sign * ux * 7.0,
                            ),
                        ),
                        style,
                    );
                }
            }
        }
        Tool::Select | Tool::Eraser => {}
    }
}

fn intern_font_name(name: &str) -> &'static str {
    use std::collections::HashMap;
    use std::sync::{Mutex, OnceLock};
    static CACHE: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let cache = CACHE.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = cache.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(&s) = map.get(name) {
        return s;
    }
    let leaked: &'static str = Box::leak(name.to_owned().into_boxed_str());
    map.insert(name.to_owned(), leaked);
    leaked
}

fn draw_resize_handle(frame: &mut Frame, rect: Rectangle, accent: Color) {
    let handle = resize_handle_rect(rect);
    frame.fill_rectangle(handle.position(), handle.size(), accent);
    frame.stroke(
        &Path::rectangle(handle.position(), handle.size()),
        Stroke {
            style: canvas::Style::Solid(Color::WHITE),
            width: 1.0,
            ..Stroke::default()
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrap_text_lines_wraps_words_and_long_tokens() {
        let lines = wrap_text_lines("hello world from rustbat", 90.0, 14.0);
        assert!(lines.len() >= 2, "expected word wrapping: {lines:?}");

        let long_word = "abcdefghijklmnopqrstuvwxyz";
        let broken = wrap_text_lines(long_word, 70.0, 14.0);
        assert!(
            broken.len() >= 3,
            "expected unbroken token wrapping: {broken:?}"
        );
        assert_eq!(broken.concat(), long_word);

        let multiline = wrap_text_lines("a\nb\n", 200.0, 14.0);
        assert_eq!(multiline, vec!["a", "b", ""]);
    }

    #[test]
    fn eraser_hit_test_matches_pen_rect_note_and_circle() {
        let pen = Mark {
            tool: Tool::Pen,
            points: vec![Point::new(10.0, 10.0), Point::new(110.0, 10.0)],
            text: String::new(),
        };
        assert!(mark_hits_point(&pen, Point::new(60.0, 12.0), 12.0));
        assert!(!mark_hits_point(&pen, Point::new(60.0, 60.0), 12.0));

        let note = Mark {
            tool: Tool::Note,
            points: vec![Point::new(50.0, 50.0), Point::new(220.0, 150.0)],
            text: "hello".into(),
        };
        assert!(mark_hits_point(&note, Point::new(120.0, 100.0), 4.0));
        assert!(!mark_hits_point(&note, Point::new(300.0, 300.0), 4.0));

        let circle = Mark {
            tool: Tool::Circle,
            points: vec![Point::new(100.0, 100.0), Point::new(140.0, 100.0)],
            text: String::new(),
        };
        assert!(mark_hits_point(&circle, Point::new(130.0, 100.0), 8.0));
        assert!(!mark_hits_point(&circle, Point::new(200.0, 100.0), 8.0));
    }
}
