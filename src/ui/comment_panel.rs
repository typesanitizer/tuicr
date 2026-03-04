use ratatui::{
    Frame,
    buffer::Buffer,
    layout::{Constraint, Flex, Layout, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph, Widget},
};
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

use crate::app::App;
use crate::model::{CommentType, LineRange};
use crate::theme::Theme;
use crate::ui::styles;

const TOP_PREFIX: &str = "     ╭─ ";
const CONTENT_PREFIX: &str = "     │ ";
const BOTTOM_PREFIX: &str = "     ╰";

/// Information about where the cursor should be positioned within comment input
#[derive(Debug, Clone)]
pub struct CommentCursorInfo {
    /// Which line within the formatted output contains the cursor (0-indexed, relative to content start)
    /// This is the line index within the Vec<Line> returned by format_comment_input_lines,
    /// where 0 = header line, 1+ = content lines, last = footer line.
    /// The cursor is only on content lines (1 to n-2 inclusive for n total lines).
    pub line_offset: usize,
    /// Column offset (display width) from start of line where cursor should be
    pub column: u16,
}

#[derive(Debug, Clone)]
struct WrappedChunk {
    text: String,
    start: usize,
    end: usize,
}

#[derive(Debug, Clone)]
struct CommentLayout {
    width: usize,
    content_prefix: String,
    content_prefix_width: usize,
    content_width: usize,
}

impl CommentLayout {
    fn new(max_width: usize) -> Self {
        let width = normalize_width(max_width);
        let content_prefix = content_prefix_for_width(width);
        let content_prefix_width = content_prefix.width();
        let content_width = width.saturating_sub(content_prefix_width);

        Self {
            width,
            content_prefix,
            content_prefix_width,
            content_width,
        }
    }

    fn chunks_for_line(&self, line: &str) -> Vec<WrappedChunk> {
        wrapped_chunks_for_line(line, self.content_width)
    }
}

/// Input context for the comment editor header.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommentInputMode {
    Add,
    Edit,
}

impl CommentInputMode {
    fn action_label(self) -> &'static str {
        match self {
            CommentInputMode::Add => "Add ",
            CommentInputMode::Edit => "Edit ",
        }
    }
}

/// Rendering options for inline comment input formatting.
#[derive(Debug, Clone, Copy)]
pub struct CommentInputRenderConfig {
    /// Optional line range label to show in the input header.
    pub line_range: Option<LineRange>,
    /// Whether this input is adding a new comment or editing an existing one.
    pub mode: CommentInputMode,
    /// Whether the terminal supports keyboard enhancement flags (CSI-u style).
    ///
    /// When true, we can detect Shift+Enter reliably and show that in the hint.
    /// When false, we show Ctrl-J as the newline hint fallback.
    pub supports_keyboard_enhancement: bool,
    /// Maximum rendered width for the box, in terminal columns.
    pub max_width: usize,
}

fn normalize_width(max_width: usize) -> usize {
    max_width.max(1)
}

fn char_width(c: char) -> usize {
    UnicodeWidthChar::width(c).unwrap_or(0)
}

fn truncate_to_width(s: &str, max_width: usize) -> String {
    if max_width == 0 {
        return String::new();
    }

    let mut out = String::new();
    let mut width = 0;

    for c in s.chars() {
        let w = char_width(c);
        if width + w > max_width {
            break;
        }
        out.push(c);
        width += w;
    }

    out
}

fn push_token(spans: &mut Vec<Span<'static>>, text: &str, style: Style, remaining: &mut usize) {
    if *remaining == 0 || text.is_empty() {
        return;
    }

    let token = truncate_to_width(text, *remaining);
    if token.is_empty() {
        return;
    }

    let consumed = token.width();
    spans.push(Span::styled(token, style));
    *remaining = remaining.saturating_sub(consumed);
}

fn line_info_text(line_range: Option<LineRange>) -> String {
    match line_range {
        Some(range) if range.is_single() => format!("L{} ", range.start),
        Some(range) => format!("L{}-L{} ", range.start, range.end),
        None => String::new(),
    }
}

fn content_prefix_for_width(width: usize) -> String {
    truncate_to_width(CONTENT_PREFIX, width)
}

fn wrap_line_chunks(line: &str, max_width: usize) -> Vec<WrappedChunk> {
    if line.is_empty() {
        return vec![WrappedChunk {
            text: String::new(),
            start: 0,
            end: 0,
        }];
    }

    if max_width == 0 {
        return vec![WrappedChunk {
            text: String::new(),
            start: 0,
            end: line.len(),
        }];
    }

    let mut chunks = Vec::new();
    let mut chunk_start = 0;
    let mut chunk_width = 0;

    for (idx, ch) in line.char_indices() {
        let ch_width = char_width(ch);
        let next_idx = idx + ch.len_utf8();

        if chunk_width > 0 && chunk_width + ch_width > max_width {
            chunks.push(WrappedChunk {
                text: line[chunk_start..idx].to_string(),
                start: chunk_start,
                end: idx,
            });
            chunk_start = idx;
            chunk_width = 0;
        }

        if chunk_width == 0 && ch_width > max_width {
            chunks.push(WrappedChunk {
                text: line[chunk_start..next_idx].to_string(),
                start: chunk_start,
                end: next_idx,
            });
            chunk_start = next_idx;
            continue;
        }

        chunk_width += ch_width;

        if chunk_width == max_width {
            chunks.push(WrappedChunk {
                text: line[chunk_start..next_idx].to_string(),
                start: chunk_start,
                end: next_idx,
            });
            chunk_start = next_idx;
            chunk_width = 0;
        }
    }

    if chunk_start < line.len() {
        chunks.push(WrappedChunk {
            text: line[chunk_start..].to_string(),
            start: chunk_start,
            end: line.len(),
        });
    }

    if chunks.is_empty() {
        chunks.push(WrappedChunk {
            text: String::new(),
            start: 0,
            end: 0,
        });
    }

    chunks
}

fn wrapped_chunks_for_line(line: &str, content_width: usize) -> Vec<WrappedChunk> {
    if content_width == 0 {
        vec![WrappedChunk {
            text: String::new(),
            start: 0,
            end: line.len(),
        }]
    } else {
        wrap_line_chunks(line, content_width)
    }
}

fn wrapped_content_line_count(content: &str, content_width: usize) -> usize {
    content
        .split('\n')
        .map(|line| wrapped_chunks_for_line(line, content_width).len())
        .sum()
}

enum TopLineMode {
    Display,
    Input {
        mode: CommentInputMode,
        supports_keyboard_enhancement: bool,
    },
}

fn build_top_line(
    theme: &Theme,
    comment_type: CommentType,
    line_range: Option<LineRange>,
    width: usize,
    mode: TopLineMode,
) -> Line<'static> {
    let type_style = styles::comment_type_style(theme, comment_type);
    let border_style = styles::comment_border_style(theme, comment_type);

    let mut remaining = width;
    let mut spans = Vec::new();

    push_token(&mut spans, TOP_PREFIX, border_style, &mut remaining);

    if let TopLineMode::Input {
        mode,
        supports_keyboard_enhancement,
    } = mode
    {
        push_token(
            &mut spans,
            mode.action_label(),
            styles::dim_style(theme),
            &mut remaining,
        );

        let newline_hint = if supports_keyboard_enhancement {
            "Shift-Enter"
        } else {
            "Ctrl-J"
        };
        let hint = format!("(Tab:type Enter:save {}:newline Esc:cancel)", newline_hint);

        push_token(
            &mut spans,
            &format!("[{}] ", comment_type.as_str()),
            type_style,
            &mut remaining,
        );
        push_token(
            &mut spans,
            &line_info_text(line_range),
            styles::dim_style(theme),
            &mut remaining,
        );
        push_token(&mut spans, &hint, styles::dim_style(theme), &mut remaining);
        return Line::from(spans);
    }

    push_token(
        &mut spans,
        &format!("[{}] ", comment_type.as_str()),
        type_style,
        &mut remaining,
    );
    push_token(
        &mut spans,
        &line_info_text(line_range),
        styles::dim_style(theme),
        &mut remaining,
    );

    if remaining > 0 {
        spans.push(Span::styled("─".repeat(remaining), border_style));
    }

    Line::from(spans)
}

fn build_bottom_line(theme: &Theme, comment_type: CommentType, width: usize) -> Line<'static> {
    let border_style = styles::comment_border_style(theme, comment_type);

    let prefix = truncate_to_width(BOTTOM_PREFIX, width);
    let remaining = width.saturating_sub(prefix.width());

    let mut spans = Vec::new();
    if !prefix.is_empty() {
        spans.push(Span::styled(prefix, border_style));
    }
    if remaining > 0 {
        spans.push(Span::styled("─".repeat(remaining), border_style));
    }

    Line::from(spans)
}

/// A custom comment box widget that renders width-aware comment boxes.
pub struct CommentBox<'a> {
    theme: &'a Theme,
    comment_type: CommentType,
    content: &'a str,
    line_range: Option<LineRange>,
}

impl<'a> CommentBox<'a> {
    pub fn new(
        theme: &'a Theme,
        comment_type: CommentType,
        content: &'a str,
        line_range: Option<LineRange>,
    ) -> Self {
        Self {
            theme,
            comment_type,
            content,
            line_range,
        }
    }

    pub fn to_lines(&self, max_width: usize) -> Vec<Line<'static>> {
        let layout = CommentLayout::new(max_width);
        let border_style = styles::comment_border_style(self.theme, self.comment_type);

        let mut result = Vec::new();
        result.push(build_top_line(
            self.theme,
            self.comment_type,
            self.line_range,
            layout.width,
            TopLineMode::Display,
        ));

        for logical_line in self.content.split('\n') {
            for chunk in layout.chunks_for_line(logical_line) {
                let mut spans = Vec::new();
                spans.push(Span::styled(layout.content_prefix.clone(), border_style));
                if layout.content_width > 0 {
                    spans.push(Span::raw(chunk.text));
                }
                result.push(Line::from(spans));
            }
        }

        result.push(build_bottom_line(
            self.theme,
            self.comment_type,
            layout.width,
        ));
        result
    }
}

impl Widget for CommentBox<'_> {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let lines = self.to_lines(area.width as usize);
        Paragraph::new(lines).render(area, buf);
    }
}

/// Return how many rendered lines a comment box takes at a given width.
pub fn display_line_count(content: &str, max_width: usize) -> usize {
    let layout = CommentLayout::new(max_width);
    2 + wrapped_content_line_count(content, layout.content_width)
}

/// Format a comment input as multiple lines with a box border for inline editing.
/// This mimics the normal comment display but shows it's being edited.
///
/// Returns a tuple of (lines, cursor_info) where cursor_info contains the position
/// of the cursor within the formatted output for IME positioning.
///
/// `cursor_pos` is a UTF-8 byte offset within `buffer`.
pub fn format_comment_input_lines(
    theme: &Theme,
    comment_type: CommentType,
    buffer: &str,
    cursor_pos: usize,
    config: CommentInputRenderConfig,
) -> (Vec<Line<'static>>, CommentCursorInfo) {
    let layout = CommentLayout::new(config.max_width);
    let border_style = styles::comment_border_style(theme, comment_type);
    let cursor_style = Style::default()
        .fg(theme.cursor_color)
        .add_modifier(Modifier::UNDERLINED);

    let mut result = Vec::new();

    result.push(build_top_line(
        theme,
        comment_type,
        config.line_range,
        layout.width,
        TopLineMode::Input {
            mode: config.mode,
            supports_keyboard_enhancement: config.supports_keyboard_enhancement,
        },
    ));

    let mut cursor_line_offset = 1usize;
    let mut cursor_column = layout.content_prefix_width as u16;

    if buffer.is_empty() {
        let mut spans = vec![Span::styled(layout.content_prefix.clone(), border_style)];

        if layout.content_width > 0 {
            spans.push(Span::styled(" ", cursor_style));
            if layout.content_width > 1 {
                let placeholder =
                    truncate_to_width("Type your comment...", layout.content_width - 1);
                if !placeholder.is_empty() {
                    spans.push(Span::styled(placeholder, styles::dim_style(theme)));
                }
            }
        }

        result.push(Line::from(spans));
    } else {
        let logical_lines: Vec<&str> = buffer.split('\n').collect();
        let mut char_offset = 0;
        let mut emitted_content_lines = 0usize;

        for (line_idx, text) in logical_lines.iter().enumerate() {
            let line_start = char_offset;
            let line_end = line_start + text.len();
            let cursor_on_this_line = cursor_pos >= line_start
                && (cursor_pos <= line_end
                    || (line_idx == logical_lines.len() - 1 && cursor_pos == buffer.len()));

            let cursor_pos_in_line = if cursor_on_this_line {
                (cursor_pos - line_start).min(text.len())
            } else {
                0
            };

            let chunks = layout.chunks_for_line(text);

            for (chunk_idx, chunk) in chunks.iter().enumerate() {
                let is_last_chunk = chunk_idx == chunks.len() - 1;
                let cursor_on_this_chunk = cursor_on_this_line
                    && cursor_pos_in_line >= chunk.start
                    && (cursor_pos_in_line < chunk.end
                        || (is_last_chunk && cursor_pos_in_line == chunk.end));

                let mut line_spans =
                    vec![Span::styled(layout.content_prefix.clone(), border_style)];

                if cursor_on_this_chunk {
                    cursor_line_offset = 1 + emitted_content_lines;
                    cursor_column = layout.content_prefix_width as u16;

                    if layout.content_width > 0 {
                        let local_cursor = cursor_pos_in_line
                            .saturating_sub(chunk.start)
                            .min(chunk.text.len());
                        let (before_cursor, after_cursor) = chunk.text.split_at(local_cursor);
                        cursor_column =
                            layout.content_prefix_width as u16 + before_cursor.width() as u16;

                        if after_cursor.is_empty() {
                            if !before_cursor.is_empty() {
                                line_spans.push(Span::raw(before_cursor.to_string()));
                            }

                            // Show a cursor cell only if there is room in content area.
                            if before_cursor.width() < layout.content_width {
                                line_spans.push(Span::styled(" ", cursor_style));
                            }
                        } else {
                            let mut chars = after_cursor.chars();
                            if let Some(cursor_char) = chars.next() {
                                if !before_cursor.is_empty() {
                                    line_spans.push(Span::raw(before_cursor.to_string()));
                                }
                                line_spans
                                    .push(Span::styled(cursor_char.to_string(), cursor_style));
                                let remaining = chars.as_str();
                                if !remaining.is_empty() {
                                    line_spans.push(Span::raw(remaining.to_string()));
                                }
                            }
                        }
                    }
                } else if layout.content_width > 0 {
                    line_spans.push(Span::raw(chunk.text.clone()));
                }

                result.push(Line::from(line_spans));
                emitted_content_lines += 1;
            }

            // Account for newline character (except for the final logical line)
            char_offset = line_end + 1;
        }
    }

    result.push(build_bottom_line(theme, comment_type, layout.width));

    (
        result,
        CommentCursorInfo {
            line_offset: cursor_line_offset,
            column: cursor_column,
        },
    )
}

/// Format a comment as multiple lines with a box border (themed version)
pub fn format_comment_lines(
    theme: &Theme,
    comment_type: CommentType,
    content: &str,
    line_range: Option<LineRange>,
    max_width: usize,
) -> Vec<Line<'static>> {
    CommentBox::new(theme, comment_type, content, line_range).to_lines(max_width)
}

pub fn render_confirm_dialog(frame: &mut Frame, app: &App, message: &str) {
    let theme = &app.theme;
    let area = centered_rect(50, 20, frame.area());

    frame.render_widget(Clear, area);

    let block = Block::default()
        .title(" Confirm ")
        .borders(Borders::ALL)
        .style(styles::popup_style(theme))
        .border_style(styles::border_style(theme, true));

    let inner = block.inner(area);
    frame.render_widget(block, area);

    let lines = vec![
        Line::from(""),
        Line::from(Span::raw(message)),
        Line::from(""),
        Line::from(vec![
            Span::styled("  [Y]", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw("es    "),
            Span::styled("[N]", Style::default().add_modifier(Modifier::BOLD)),
            Span::raw("o"),
        ]),
    ];

    let paragraph = Paragraph::new(lines)
        .style(styles::popup_style(theme))
        .alignment(ratatui::layout::Alignment::Center);
    frame.render_widget(paragraph, inner);
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vertical = Layout::vertical([Constraint::Percentage(percent_y)]).flex(Flex::Center);
    let horizontal = Layout::horizontal([Constraint::Percentage(percent_x)]).flex(Flex::Center);
    let [area] = vertical.areas(area);
    let [area] = horizontal.areas(area);
    area
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Theme;
    use insta::assert_snapshot;
    use ratatui::{
        buffer::Buffer,
        layout::Rect,
        widgets::{Paragraph, Widget, Wrap},
    };

    fn test_theme() -> Theme {
        Theme::default()
    }

    fn input_config(
        line_range: Option<LineRange>,
        mode: CommentInputMode,
        max_width: usize,
    ) -> CommentInputRenderConfig {
        CommentInputRenderConfig {
            line_range,
            mode,
            supports_keyboard_enhancement: false,
            max_width,
        }
    }

    fn render_rows(lines: Vec<Line<'static>>, width: u16, height: u16, wrap: bool) -> Vec<String> {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);

        let mut paragraph = Paragraph::new(lines);
        if wrap {
            paragraph = paragraph.wrap(Wrap { trim: false });
        }
        paragraph.render(area, &mut buffer);

        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
            })
            .collect()
    }

    fn render_widget_snapshot_text(widget: impl Widget, width: u16, height: u16) -> String {
        let area = Rect::new(0, 0, width, height);
        let mut buffer = Buffer::empty(area);
        widget.render(area, &mut buffer);

        let mut rows = (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol())
                    .collect::<String>()
                    .trim_end()
                    .to_string()
            })
            .collect::<Vec<_>>();

        while rows.last().is_some_and(|row| row.is_empty()) {
            rows.pop();
        }

        rows.join("\n")
    }

    #[test]
    fn should_return_cursor_at_start_for_empty_buffer() {
        // given
        let theme = test_theme();

        // when
        let (lines, cursor_info) = format_comment_input_lines(
            &theme,
            CommentType::Note,
            "",
            0,
            input_config(None, CommentInputMode::Add, 120),
        );

        // then
        assert_eq!(lines.len(), 3); // header + content + footer
        assert_eq!(cursor_info.line_offset, 1); // cursor on first content line
        assert_eq!(cursor_info.column, 7); // "     │ " = 7 chars
    }

    #[test]
    fn should_return_cursor_position_for_ascii_text() {
        // given
        let theme = test_theme();
        let buffer = "hello";
        let cursor_pos = 3; // cursor after "hel"

        // when
        let (_, cursor_info) = format_comment_input_lines(
            &theme,
            CommentType::Note,
            buffer,
            cursor_pos,
            input_config(None, CommentInputMode::Add, 120),
        );

        // then
        assert_eq!(cursor_info.line_offset, 1); // first content line
        assert_eq!(cursor_info.column, 7 + 3); // border + "hel"
    }

    #[test]
    fn should_return_cursor_position_for_multibyte_text() {
        // given
        let theme = test_theme();
        let buffer = "안녕"; // 2 multibyte chars, 6 bytes, 4 display columns
        let cursor_pos = 3; // cursor after first multibyte char (after "안")

        // when
        let (_, cursor_info) = format_comment_input_lines(
            &theme,
            CommentType::Note,
            buffer,
            cursor_pos,
            input_config(None, CommentInputMode::Add, 120),
        );

        // then
        assert_eq!(cursor_info.line_offset, 1);
        // "안" has display width 2, so cursor column = border(7) + 2 = 9
        assert_eq!(cursor_info.column, 7 + 2);
    }

    #[test]
    fn should_return_cursor_position_at_end_of_text() {
        // given
        let theme = test_theme();
        let buffer = "test";
        let cursor_pos = 4; // cursor at end

        // when
        let (_, cursor_info) = format_comment_input_lines(
            &theme,
            CommentType::Note,
            buffer,
            cursor_pos,
            input_config(None, CommentInputMode::Add, 120),
        );

        // then
        assert_eq!(cursor_info.line_offset, 1);
        assert_eq!(cursor_info.column, 7 + 4); // border + "test"
    }

    #[test]
    fn should_return_cursor_position_on_second_line() {
        // given
        let theme = test_theme();
        let buffer = "line1\nline2";
        let cursor_pos = 8; // cursor after "li" in "line2"

        // when
        let (lines, cursor_info) = format_comment_input_lines(
            &theme,
            CommentType::Note,
            buffer,
            cursor_pos,
            input_config(None, CommentInputMode::Add, 120),
        );

        // then
        assert_eq!(lines.len(), 4); // header + 2 content lines + footer
        assert_eq!(cursor_info.line_offset, 2); // second content line (0=header, 1=line1, 2=line2)
        assert_eq!(cursor_info.column, 7 + 2); // border + "li"
    }

    #[test]
    fn should_return_cursor_position_for_mixed_content() {
        // given
        let theme = test_theme();
        let buffer = "a좋b"; // 1 + 3 + 1 = 5 bytes, 1 + 2 + 1 = 4 display columns
        let cursor_pos = 4; // cursor after "a좋" (1 + 3 bytes)

        // when
        let (_, cursor_info) = format_comment_input_lines(
            &theme,
            CommentType::Note,
            buffer,
            cursor_pos,
            input_config(None, CommentInputMode::Add, 120),
        );

        // then
        assert_eq!(cursor_info.line_offset, 1);
        // "a" = 1 display width, "좋" = 2 display width, total = 3
        assert_eq!(cursor_info.column, 7 + 3);
    }

    #[test]
    fn should_wrap_long_input_line_and_track_cursor_on_wrapped_segment() {
        // given
        let theme = test_theme();
        let buffer = "01234567890123456789";
        let cursor_pos = 12;

        // when
        let (lines, cursor_info) = format_comment_input_lines(
            &theme,
            CommentType::Note,
            buffer,
            cursor_pos,
            input_config(Some(LineRange::single(17)), CommentInputMode::Add, 18),
        );

        // then: header + wrapped content + footer
        assert_eq!(lines.len(), 4);
        assert_eq!(cursor_info.line_offset, 2); // second wrapped content line
    }

    #[test]
    fn should_match_snapshot_for_long_comment_box_at_width_50() {
        let theme = test_theme();
        let long_comment = "0123456789".repeat(8);
        let rendered = render_widget_snapshot_text(
            CommentBox::new(
                &theme,
                CommentType::Note,
                &long_comment,
                Some(LineRange::single(17)),
            ),
            50,
            12,
        );
        assert_snapshot!("comment_box_long_comment_width_50", rendered);
    }

    #[test]
    fn should_match_snapshot_for_long_comment_box_at_width_24() {
        let theme = test_theme();
        let long_comment = "0123456789".repeat(8);
        let rendered = render_widget_snapshot_text(
            CommentBox::new(
                &theme,
                CommentType::Note,
                &long_comment,
                Some(LineRange::single(17)),
            ),
            24,
            20,
        );
        assert_snapshot!("comment_box_long_comment_width_24", rendered);
    }

    #[test]
    fn should_match_snapshot_for_long_comment_box_at_width_18() {
        let theme = test_theme();
        let long_comment = "0123456789".repeat(8);
        let rendered = render_widget_snapshot_text(
            CommentBox::new(
                &theme,
                CommentType::Note,
                &long_comment,
                Some(LineRange::single(17)),
            ),
            18,
            28,
        );
        assert_snapshot!("comment_box_long_comment_width_18", rendered);
    }

    #[test]
    fn should_not_wrap_snapshot_lines_after_refactor() {
        let theme = test_theme();
        let long_comment = "0123456789".repeat(8);
        let lines = format_comment_lines(
            &theme,
            CommentType::Note,
            &long_comment,
            Some(LineRange::single(17)),
            24,
        );

        let rows = render_rows(lines, 24, 20, true)
            .into_iter()
            .map(|r| r.trim_end().to_string())
            .filter(|r| !r.is_empty())
            .collect::<Vec<_>>();

        assert!(rows.iter().all(|r| r.width() <= 24));
    }
}
