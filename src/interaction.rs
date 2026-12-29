//! Input ownership and shared geometry for the terminal panels.
use super::*;

#[derive(Debug, Clone, Copy)]
pub(super) struct SliderDrag {
    left: u16,
    right: u16,
    thumb: u16,
    original: f64,
    changed: bool,
}

impl App {
    pub(super) fn select_curve(&mut self, index: usize) {
        self.def_sel = None;
        if self.selected != index {
            self.animation = None;
            self.param_idx = 0;
        }
        self.selected = index;
    }

    pub(super) fn cancel_drag(&mut self) {
        self.drag = None;
        self.slider_drag = None;
        self.divider_drag = false;
    }

    pub(super) fn scroll_help(&mut self, amount: i16) {
        self.help_scroll = self
            .help_scroll
            .saturating_add_signed(amount)
            .min(self.help_max);
    }

    // The same slice is painted and hit-tested, even after filtering or resizing.
    pub(super) fn library_window(&self, count: usize) -> (Rect, std::ops::Range<usize>) {
        let area = self.last_area;
        let width = area.width.min(64);
        let height = area.height.min(((count + 7) as u16).max(8));
        let card = Rect::new(
            area.x + (area.width - width) / 2,
            area.y + (area.height - height) / 3,
            width,
            height,
        );
        let rows = usize::from(height.saturating_sub(7));
        let start = self
            .library_sel
            .saturating_sub(rows.saturating_sub(1))
            .min(count);
        (card, start..(start + rows).min(count))
    }

    pub(super) fn route_panel_mouse(&mut self, m: MouseEvent) -> bool {
        use MouseEventKind::*;
        let delta = match m.kind {
            ScrollDown => 1,
            ScrollUp => -1,
            _ => 0,
        };
        if self.help_visible {
            self.scroll_help(delta * 3);
            return true;
        }
        if self.library_visible {
            let count = self.library_matches().len();
            if delta != 0 {
                self.library_sel = self
                    .library_sel
                    .saturating_add_signed(delta as isize)
                    .min(count.saturating_sub(1));
            } else if m.kind == Down(MouseButton::Left) {
                let (card, mut entries) = self.library_window(count);
                if m.column > card.x && m.column < card.right().saturating_sub(1) {
                    if let Some(row) = m.row.checked_sub(card.y + 4) {
                        if let Some(index) = entries.nth(row as usize) {
                            self.library_sel = index;
                            self.handle_library_key(press(KeyCode::Enter, KeyModifiers::NONE));
                        }
                    }
                }
            }
            return true;
        }
        if self.input_mode
            && self.editing.is_none()
            && self.input_buffer.is_empty()
            && m.kind == Down(MouseButton::Left)
            && self.layout().sidebar.contains((m.column, m.row).into())
        {
            self.exit_input();
        }
        if self.command_mode || self.input_mode {
            // Don't discard an uncommitted expression on a stray press.
            return true;
        }
        if matches!(m.kind, Down(_)) {
            self.cancel_drag();
        }
        if self.slider_drag.is_some() {
            match m.kind {
                Drag(MouseButton::Left) => self.move_slider(m.column),
                Up(_) => self.cancel_drag(),
                _ => {}
            }
            return true;
        }
        let layout = self.layout();
        if self.table_visible
            && self.drag.is_none()
            && !self.divider_drag
            && table_area(layout.plot_inner, self.table_visible_columns() - 1)
                .is_some_and(|(area, _)| area.contains((m.column, m.row).into()))
        {
            self.table_offset = self.table_offset.saturating_add(i32::from(delta));
            return true;
        }
        if delta != 0 {
            let point = (m.column, m.row).into();
            if layout.sidebar.contains(point) {
                self.scroll_sidebar(delta as isize);
            }
            return !layout.plot.contains(point);
        }
        false
    }

    pub(super) fn focus_visible(&self) -> bool {
        let limit = usize::from(self.layout().sidebar.height.saturating_sub(3));
        let (rows, start) = sidebar_window(self, limit);
        let mut used = 0;
        for row in rows.iter().skip(start) {
            if used >= limit {
                break;
            }
            if match self.def_sel {
                Some(index) => row.def_idx == Some(index),
                None => row.curve == self.selected,
            } {
                return true;
            }
            used += row.lines.len();
        }
        false
    }

    fn scroll_sidebar(&mut self, delta: isize) {
        let limit = usize::from(self.layout().sidebar.height.saturating_sub(3));
        let (rows, start) = sidebar_window(self, limit);
        let mut used = 0;
        let mut last_start = rows.len();
        // Don't scroll beyond the last full window of expressions.
        for row in rows.iter().rev() {
            used += row.lines.len();
            if used > limit {
                break;
            }
            last_start -= 1;
        }
        let next = start
            .saturating_add_signed(delta)
            .min(last_start)
            .min(rows.len().saturating_sub(1));
        self.sidebar_start = Some(next);
    }

    pub(super) fn start_slider(
        &mut self,
        curve: usize,
        param: usize,
        col: u16,
        track: Option<(u16, u16, u16)>,
    ) {
        self.select_curve(curve);
        self.animation = None;
        self.param_idx = param;
        self.status_note = None;
        if let (Some((left, right, thumb)), Some((_, original))) = (track, self.active_param()) {
            if (left..=right).contains(&col) && right > left {
                self.slider_drag = Some(SliderDrag {
                    left,
                    right,
                    thumb,
                    original,
                    changed: false,
                });
                self.move_slider(col);
            }
        }
    }

    fn move_slider(&mut self, col: u16) {
        let Some(mut drag) = self.slider_drag else {
            return;
        };
        let Some((name, current)) = self.active_param() else {
            return;
        };
        let (lo, hi, step) = self.slider_limits(name);
        let col = col.clamp(drag.left, drag.right);
        let value = if col == drag.thumb {
            // Several values share a cell. Grabbing the thumb must not change it.
            drag.original
        } else if col == drag.right {
            hi
        } else {
            let fraction = f64::from(col - drag.left) / f64::from(drag.right - drag.left);
            snap_slider(lo + fraction * (hi - lo), lo, hi, step)
        };
        if value != current && value.is_finite() {
            let name = name.to_owned();
            if !drag.changed {
                self.push_undo();
                drag.changed = true;
                self.slider_drag = Some(drag);
            }
            self.apply_param(&name, value);
        }
    }

    pub(super) fn slider_limits(&self, name: &str) -> (f64, f64, f64) {
        self.param_bounds
            .get(name)
            .copied()
            .unwrap_or((-10., 10., 0.1))
    }
}

pub(super) fn snap_slider(raw: f64, lo: f64, hi: f64, step: f64) -> f64 {
    let snapped = lo + ((raw - lo) / step).round() * step;
    ((snapped * 1e10).round() / 1e10).clamp(lo, hi)
}
