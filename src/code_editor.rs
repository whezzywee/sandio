// Compact, local-only profile source editor. Offsets stay in UTF-8 bytes.
use super::*;
pub(super) const LH: f32 = 19.;
#[derive(Default)]
pub(super) struct Code {
    /// Plain words: no numbers, and lines break between words.
    prose: bool,
    top: usize,
    rows: Vec<Range<usize>>,
    visible: Vec<Line>,
    previous: Option<usize>,
    undo: Vec<(SharedString, Range<usize>)>,
    redo: Vec<(SharedString, Range<usize>)>,
}
pub(super) struct Line {
    range: Range<usize>,
    at: Point<Pixels>,
    line: ShapedLine,
    selection: Option<PaintQuad>,
    cursor: Option<PaintQuad>,
}
fn rows(text: &str, columns: usize, words: bool) -> Vec<Range<usize>> {
    let mut result = Vec::new();
    let (mut start, mut x) = (0, 0);
    for (i, c) in text.grapheme_indices(true) {
        if c == "\n" {
            result.push(start..i);
            start = i + 1;
            x = 0;
            continue;
        }
        if x == columns {
            let space = text[start..i].rfind(' ').filter(|_| words && c != " ");
            let end = space.map_or(i, |n| start + n + 1);
            result.push(start..end);
            start = end;
            x = text[start..i].graphemes(true).count();
        }
        x += 1;
    }
    result.push(start..text.len());
    result
}
impl Code {
    pub(super) fn prose() -> Self {
        Self {
            prose: true,
            ..Default::default()
        }
    }
    pub(super) fn plain(&self) -> bool {
        self.prose
    }
    pub(super) fn count(&self) -> usize {
        if self.prose { 5 } else { 9 }
    }
    pub(super) fn index(&self, p: Point<Pixels>, text: &str) -> usize {
        let Some(l) = self
            .visible
            .iter()
            .rev()
            .find(|l| p.y >= l.at.y)
            .or(self.visible.first())
        else {
            return 0;
        };
        let i = l.range.start + l.line.closest_index_for_x(p.x - l.at.x);
        text.floor_char_boundary(i.min(text.len()))
    }
    pub(super) fn remember(&mut self, content: SharedString, range: Range<usize>) {
        if self.undo.len() >= 60 {
            self.undo.remove(0);
        }
        self.undo.push((content, range));
        self.redo.clear();
        self.previous = None;
    }
    pub(super) fn bounds(&self, index: usize) -> Option<Bounds<Pixels>> {
        let row = self
            .visible
            .iter()
            .rev()
            .find(|l| l.range.contains(&index) || l.range.end == index)?;
        Some(Bounds::new(
            point(
                row.at.x + row.line.x_for_index(index - row.range.start),
                row.at.y,
            ),
            size(px(2.), px(LH)),
        ))
    }
}
impl TextInput {
    pub fn newline(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.replace_text_in_range(None, "\n", w, cx);
    }
    pub(super) fn editor_keys(
        &mut self,
        e: &gpui::KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pos = self.cursor_offset();
        let Some(code) = &mut self.code else { return };
        let key = e.keystroke.key.as_str();
        let mods = e.keystroke.modifiers;
        match key {
            "up" | "down" => {
                if code.rows.is_empty() {
                    return;
                }
                let y = code
                    .rows
                    .partition_point(|r| r.start <= pos)
                    .saturating_sub(1);
                let x = pos - code.rows[y].start;
                let line = &code.rows[if key == "up" {
                    y.saturating_sub(1)
                } else {
                    (y + 1).min(code.rows.len() - 1)
                }];
                let next = self
                    .content
                    .floor_char_boundary((line.start + x).min(line.end));
                if mods.shift {
                    self.select_to(next, w, cx)
                } else {
                    self.move_to(next, w, cx)
                }
            }
            "tab" => self.replace_text_in_range(None, "  ", w, cx),
            "z" | "y" if mods.control => {
                let (from, to) = if key == "y" || mods.shift {
                    (&mut code.redo, &mut code.undo)
                } else {
                    (&mut code.undo, &mut code.redo)
                };
                if let Some((text, range)) = from.pop() {
                    to.push((self.content.clone(), self.selected_range.clone()));
                    self.content = text;
                    self.selected_range = range;
                    self.marked_range = None;
                    code.previous = None;
                    self.selection_reversed = false;
                    w.notify_text_input_changed(&self.focus_handle);
                    cx.notify();
                }
            }
            _ => return,
        }
        cx.stop_propagation();
    }
    pub(super) fn scroll_code(
        &mut self,
        e: &gpui::ScrollEvent,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(code) = &mut self.code {
            let dy = f32::from(e.delta.pixel_delta(px(LH)).y);
            let max = code.rows.len().saturating_sub(code.count());
            let to = code
                .top
                .saturating_add_signed(if dy > 0. { -2 } else { 2 })
                .min(max);
            if to != code.top {
                code.top = to;
                cx.stop_propagation();
                cx.notify();
            }
        }
    }
    pub(super) fn layout_code(&mut self, bounds: Bounds<Pixels>, w: &mut Window) -> Vec<Line> {
        let pos = self.cursor_offset();
        let code = self.code.as_mut().unwrap();
        let style = w.text_style();
        let (count, prose) = (code.count(), code.prose);
        let indent = if prose { 2. } else { 34. };
        let letter = if prose { 7.4 } else { 7.25 };
        let width = ((f32::from(bounds.size.width) - indent - 5.) / letter).max(8.) as usize;
        code.rows = rows(&self.content, width, prose);
        let y = code
            .rows
            .partition_point(|r| r.start <= pos)
            .saturating_sub(1);
        if code.previous != Some(pos) {
            code.top = code.top.min(y).max((y + 1).saturating_sub(count));
            code.previous = Some(pos);
        }
        code.top = code.top.min(code.rows.len().saturating_sub(count));
        let mut lines = Vec::new();
        for (i, range) in code.rows.iter().enumerate().skip(code.top).take(count) {
            let val = &self.content[range.clone()];
            let color = if prose {
                0xf2eff8
            } else if val.trim_start().starts_with('<') {
                0x9ce4d2
            } else if val.contains('{') {
                0xeabaf9
            } else {
                0xc0cef5
            };
            let shape = |s: &str, col| {
                w.text_system().shape_line(
                    SharedString::from(s.to_string()),
                    px(if prose { 14. } else { 13. }),
                    &[TextRun {
                        len: s.len(),
                        font: style.font(),
                        color: rgb(col).into(),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    }],
                    None,
                )
            };
            let line = shape(val, color);
            let at = point(
                bounds.left() + px(indent),
                bounds.top() + px((i - code.top) as f32 * LH),
            );
            let num = shape(
                &if prose { String::new() } else { format!("{:>3}", i + 1) },
                if i == y { 0xa9afff } else { 0x717991 },
            );
            lines.push(Line {
                range: 0..0,
                line: num,
                at: point(bounds.left(), at.y),
                cursor: None,
                selection: None,
            });
            let x = |idx: usize| {
                at.x + line.x_for_index(idx.clamp(range.start, range.end) - range.start)
            };
            let sel = &self.selected_range;
            let selection = (!sel.is_empty() && sel.start < range.end && sel.end > range.start)
                .then(|| {
                    fill(
                        Bounds::new(
                            point(x(sel.start), at.y),
                            size(x(sel.end) - x(sel.start), px(LH)),
                        ),
                        rgba(0x637afc66),
                    )
                });
            let cursor = (i == y && sel.is_empty()).then(|| {
                fill(
                    Bounds::new(point(x(pos), at.y), size(px(2.), px(LH))),
                    rgb(0xb4afff),
                )
            });
            lines.push(Line {
                range: range.clone(),
                at,
                line,
                selection,
                cursor,
            });
        }
        lines
    }
    pub(super) fn paint_code(&mut self, lines: Vec<Line>, w: &mut Window, cx: &mut App) {
        let mut visible = Vec::new();
        for (i, mut line) in lines.into_iter().enumerate() {
            if let Some(q) = line.selection.take() {
                w.paint_quad(q);
            }
            let _ = line
                .line
                .paint(line.at, px(LH), gpui::TextAlign::Left, None, w, cx);
            if self.focus_handle.is_focused(w)
                && let Some(q) = line.cursor.take()
            {
                w.paint_quad(q);
            }
            if i % 2 == 1 {
                visible.push(line);
            }
        }
        self.code.as_mut().unwrap().visible = visible;
    }
}
#[cfg(test)]
#[core::prelude::v1::test]
fn editor_wraps_graphemes() {
    let src = "ab🌒cd\n\nζ";
    let lines = rows(src, 3, false);
    let parts: Vec<_> = lines.into_iter().map(|r| &src[r]).collect();
    assert_eq!(parts, ["ab🌒", "cd", "", "ζ"]);
    let src = "one two threefour five";
    let parts: Vec<_> = rows(src, 6, true).into_iter().map(|r| &src[r]).collect();
    assert_eq!(parts, ["one ", "two ", "threef", "our ", "five"]);
}
