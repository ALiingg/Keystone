//! High-performance VT100 / xterm-256color terminal emulator backed by `vt100`
//! and GPUI native `StyledText` rendering.
//! Supports:
//! - Single-pass `StyledText` row shaping (zero nested div bloat, exact CJK/monospace metrics)
//! - Mouse drag selection, double-click word/IP/path select, triple-click line select
//! - ANSI 16 / 256 / 24-bit TrueColor, bold, italic, underline, inverse, alternate screen
//! - Bracketed paste mode, full xterm keyboard encoding, and 3,000-line scrollback

use std::ops::Range;

use gpui_kit::*;

#[derive(Clone, Copy)]
pub struct TerminalTheme {
    pub id: &'static str,
    pub name: &'static str,
    pub bg: u32,
    pub chrome_bg: u32,
    pub chrome_border: u32,
    pub fg: u32,
    pub cursor: u32,
    pub selection_bg: u32,
    pub is_light: bool,
    pub ansi: [u32; 16],
}

pub const TERMINAL_THEMES: &[TerminalTheme] = &[
    TerminalTheme {
        id: "night-owl",
        name: "Night Owl",
        bg: 0x011627,
        chrome_bg: 0x061e34,
        chrome_border: 0x12324f,
        fg: 0xd6deeb,
        cursor: 0x80a4c2,
        selection_bg: 0x1d3b53,
        is_light: false,
        ansi: [
            0x011627, 0xef5350, 0x22da6e, 0xaddb67, 0x82aaff, 0xc792ea, 0x21c7a8, 0xffffff,
            0x5f7e97, 0xef5350, 0x22da6e, 0xffeb95, 0x82aaff, 0xc792ea, 0x7fdbca, 0xffffff,
        ],
    },
    TerminalTheme {
        id: "termius-dark",
        name: "Termius Dark",
        bg: 0x141729,
        chrome_bg: 0x101323,
        chrome_border: 0x242a47,
        fg: 0xe6eaf5,
        cursor: 0x00c896,
        selection_bg: 0x2a3560,
        is_light: false,
        ansi: [
            0x1e2238, 0xff5c77, 0x00d084, 0xffc857, 0x4ea8de, 0xb388ff, 0x38d9a9, 0xdbe2f4,
            0x5b6485, 0xff758f, 0x33e0a0, 0xffd77a, 0x74beec, 0xc9a8ff, 0x63e6be, 0xffffff,
        ],
    },
    TerminalTheme {
        id: "kanagawa",
        name: "Kanagawa Wave",
        bg: 0x1f1f28,
        chrome_bg: 0x181820,
        chrome_border: 0x323242,
        fg: 0xdcd7ba,
        cursor: 0xc8c093,
        selection_bg: 0x2d4f67,
        is_light: false,
        ansi: [
            0x090618, 0xc34043, 0x76946a, 0xc0a36e, 0x7e9cd8, 0x957fb8, 0x6a9589, 0xc8c093,
            0x727169, 0xe82424, 0x98bb6c, 0xe6c384, 0x7fb4ca, 0x938aa9, 0x7aa89f, 0xdcd7ba,
        ],
    },
    TerminalTheme {
        id: "everforest",
        name: "Everforest Dark",
        bg: 0x272e33,
        chrome_bg: 0x20262b,
        chrome_border: 0x38424a,
        fg: 0xd3c6aa,
        cursor: 0xa7c080,
        selection_bg: 0x3d4c52,
        is_light: false,
        ansi: [
            0x414b50, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x7fbbb3, 0xd699b6, 0x83c092, 0xd3c6aa,
            0x7a8478, 0xe67e80, 0xa7c080, 0xdbbc7f, 0x7fbbb3, 0xd699b6, 0x83c092, 0xffffff,
        ],
    },
    TerminalTheme {
        id: "rose-pine",
        name: "Rosé Pine",
        bg: 0x191724,
        chrome_bg: 0x13111c,
        chrome_border: 0x2c283f,
        fg: 0xe0def4,
        cursor: 0xebbcba,
        selection_bg: 0x403d52,
        is_light: false,
        ansi: [
            0x26233a, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xe0def4,
            0x6e6a86, 0xeb6f92, 0x31748f, 0xf6c177, 0x9ccfd8, 0xc4a7e7, 0xebbcba, 0xffffff,
        ],
    },
    TerminalTheme {
        id: "argus-dark",
        name: "Argus Dark",
        bg: 0x141519,
        chrome_bg: 0x1c1d22,
        chrome_border: 0x2e303a,
        fg: 0xf1f2f6,
        cursor: 0x4cc2ff,
        selection_bg: 0x264b6e,
        is_light: false,
        ansi: [
            0x202127, 0xff6a5c, 0x4fd18b, 0xf4b446, 0x4cc2ff, 0x9b8cff, 0x46cff4, 0xe5e7ef,
            0x6f7384, 0xff8478, 0x72dea4, 0xf7c76e, 0x7ad4ff, 0xb5aaff, 0x75dcf7, 0xffffff,
        ],
    },
    TerminalTheme {
        id: "argus-light",
        name: "Termius Light",
        bg: 0xfafbfc,
        chrome_bg: 0xededf0,
        chrome_border: 0xd9dbe0,
        fg: 0x1b1c22,
        cursor: 0x0067c0,
        selection_bg: 0xcce4f7,
        is_light: true,
        ansi: [
            0x1b1c22, 0xc42b1c, 0x1f9d55, 0xc27a00, 0x0067c0, 0x6a52ec, 0x0a8bbd, 0x5b5f6d,
            0x8e92a0, 0xd83b2c, 0x26b564, 0xd98a00, 0x1b7fd4, 0x7d66f5, 0x10a0d6, 0x1b1c22,
        ],
    },
];

pub fn find_terminal_theme(id: &str) -> &'static TerminalTheme {
    TERMINAL_THEMES
        .iter()
        .find(|t| t.id == id)
        .unwrap_or(&TERMINAL_THEMES[0])
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalSelection {
    pub anchor: (u16, u16),
    pub head: (u16, u16),
    pub dragging: bool,
}

impl TerminalSelection {
    pub fn normalized(self) -> ((u16, u16), (u16, u16)) {
        if self.anchor <= self.head {
            (self.anchor, self.head)
        } else {
            (self.head, self.anchor)
        }
    }

    pub fn is_empty(self) -> bool {
        self.anchor == self.head
    }

    pub fn contains(self, row: u16, col: u16) -> bool {
        let (start, end) = self.normalized();
        if start == end {
            return false;
        }
        (row, col) >= start && (row, col) <= end
    }
}

pub struct StyledTerminalRow {
    pub text: String,
    pub highlights: Vec<(Range<usize>, HighlightStyle)>,
}

pub struct TerminalEmulator {
    parser: vt100::Parser,
    pub cols: u16,
    pub rows: u16,
    pub scrollback_offset: usize,
}

impl Default for TerminalEmulator {
    fn default() -> Self {
        Self::new(36, 120)
    }
}

impl TerminalEmulator {
    pub fn new(rows: u16, cols: u16) -> Self {
        Self {
            parser: vt100::Parser::new(rows, cols, 3000),
            cols,
            rows,
            scrollback_offset: 0,
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.process(bytes);
        if self.scrollback_offset == 0 {
            self.parser.set_scrollback(0);
        }
    }

    pub fn push_system_line(&mut self, text: &str) {
        let s = format!("\x1b[90m{text}\x1b[0m\r\n");
        self.parser.process(s.as_bytes());
    }

    pub fn resize(&mut self, rows: u16, cols: u16) -> bool {
        let rows = rows.clamp(8, 120);
        let cols = cols.clamp(24, 300);
        if rows == self.rows && cols == self.cols {
            return false;
        }
        self.rows = rows;
        self.cols = cols;
        self.parser.set_size(rows, cols);
        true
    }

    pub fn scroll_lines(&mut self, delta_lines: isize) {
        if self.parser.screen().alternate_screen() {
            return;
        }
        let next = if delta_lines > 0 {
            self.scrollback_offset.saturating_add(delta_lines as usize)
        } else {
            self.scrollback_offset
                .saturating_sub(delta_lines.unsigned_abs())
        };
        self.parser.set_scrollback(next);
        self.scrollback_offset = self.parser.screen().scrollback();
    }

    pub fn reset_scroll(&mut self) {
        if self.scrollback_offset > 0 {
            self.scrollback_offset = 0;
            self.parser.set_scrollback(0);
        }
    }

    pub fn clear(&mut self) {
        self.parser.process(b"\x1b[2J\x1b[H");
        self.reset_scroll();
    }

    #[allow(dead_code)]
    pub fn in_alternate_screen(&self) -> bool {
        self.parser.screen().alternate_screen()
    }

    pub fn application_cursor(&self) -> bool {
        self.parser.screen().application_cursor()
    }

    pub fn bracketed_paste(&self) -> bool {
        self.parser.screen().bracketed_paste()
    }

    pub fn cursor_position(&self) -> Option<(u16, u16)> {
        let screen = self.parser.screen();
        if screen.hide_cursor() || self.scrollback_offset > 0 {
            None
        } else {
            Some(screen.cursor_position())
        }
    }

    pub fn visible_plain_text(&self) -> String {
        self.parser.screen().contents()
    }

    /// Find word/token bounds (alphanumeric, path, IP, hostname) at `(row, col)` for double-click.
    pub fn word_bounds_at(&self, row: u16, col: u16) -> ((u16, u16), (u16, u16)) {
        let screen = self.parser.screen();
        let is_word_cell = |c: u16| -> bool {
            let Some(cell) = screen.cell(row, c) else {
                return false;
            };
            let txt = cell.contents();
            let Some(ch) = txt.chars().next() else {
                return false;
            };
            ch.is_alphanumeric()
                || matches!(ch, '_' | '-' | '.' | '/' | ':' | '~' | '@' | '+' | '=')
        };
        if !is_word_cell(col) {
            return ((row, col), (row, col));
        }
        let mut start = col;
        while start > 0 && is_word_cell(start - 1) {
            start -= 1;
        }
        let mut end = col;
        while end + 1 < self.cols && is_word_cell(end + 1) {
            end += 1;
        }
        ((row, start), (row, end))
    }

    /// Extract selected text across rows with trailing whitespace trimmed cleanly per line.
    pub fn extract_selection(&self, sel: TerminalSelection) -> String {
        let ((r0, c0), (r1, c1)) = sel.normalized();
        let screen = self.parser.screen();
        let mut lines = Vec::new();
        for r in r0..=r1.min(self.rows.saturating_sub(1)) {
            let start_c = if r == r0 { c0 } else { 0 };
            let end_c = if r == r1 {
                c1.min(self.cols.saturating_sub(1))
            } else {
                self.cols.saturating_sub(1)
            };
            let mut line = String::new();
            for c in start_c..=end_c {
                if let Some(cell) = screen.cell(r, c) {
                    if cell.is_wide_continuation() {
                        continue;
                    }
                    let txt = cell.contents();
                    if txt.is_empty() {
                        line.push(' ');
                    } else {
                        line.push_str(&txt);
                    }
                }
            }
            lines.push(line.trim_end().to_string());
        }
        lines.join("\n")
    }

    /// Build single-pass GPUI `StyledText` rows (one text element per row, batched `HighlightStyle` runs).
    pub fn render_styled_rows(
        &self,
        theme: &TerminalTheme,
        selection: Option<TerminalSelection>,
        focused: bool,
        cursor_visible_phase: bool,
    ) -> Vec<StyledTerminalRow> {
        let screen = self.parser.screen();
        let cursor = self.cursor_position();
        let mut out = Vec::with_capacity(self.rows as usize);

        for r in 0..self.rows {
            // Find last active column on this row to keep StyledText lightweight
            let mut last_col: u16 = 0;
            for c in 0..self.cols {
                let is_cur = cursor == Some((r, c));
                let is_sel = selection.is_some_and(|s| s.contains(r, c));
                if is_cur || is_sel {
                    last_col = c + 1;
                    continue;
                }
                if let Some(cell) = screen.cell(r, c) {
                    let has_bg = cell.bgcolor() != vt100::Color::Default || cell.inverse();
                    let txt = cell.contents();
                    if has_bg || (!txt.is_empty() && txt != " ") {
                        last_col = c + 1;
                    }
                }
            }

            let mut text = String::with_capacity(last_col as usize + 4);
            let mut highlights: Vec<(Range<usize>, HighlightStyle)> = Vec::new();
            let mut cur_run: Option<(usize, usize, u32, Option<u32>, bool, bool, bool)> = None;

            let flush_run = |highlights: &mut Vec<(Range<usize>, HighlightStyle)>,
                             run: Option<(usize, usize, u32, Option<u32>, bool, bool, bool)>| {
                if let Some((start, end, fg, bg, bold, italic, underline)) = run {
                    if end > start {
                        let style = HighlightStyle {
                            color: Some(Hsla::from(rgb(fg))),
                            background_color: bg.map(|c| Hsla::from(rgb(c))),
                            font_weight: if bold { Some(FontWeight::BOLD) } else { None },
                            font_style: if italic { Some(FontStyle::Italic) } else { None },
                            underline: if underline {
                                Some(UnderlineStyle {
                                    thickness: px(1.),
                                    color: Some(Hsla::from(rgb(fg))),
                                    wavy: false,
                                })
                            } else {
                                None
                            },
                            ..Default::default()
                        };
                        highlights.push((start..end, style));
                    }
                }
            };

            for c in 0..last_col {
                let Some(cell) = screen.cell(r, c) else {
                    continue;
                };
                if cell.is_wide_continuation() {
                    continue;
                }

                let is_cur = cursor == Some((r, c));
                let is_sel = selection.is_some_and(|s| s.contains(r, c));
                let (mut fg, mut bg_opt) = (
                    resolve_color(cell.fgcolor(), theme, true),
                    match cell.bgcolor() {
                        vt100::Color::Default => None,
                        other => Some(resolve_color(other, theme, false)),
                    },
                );
                if cell.inverse() {
                    let prev_fg = fg;
                    fg = bg_opt.unwrap_or(theme.bg);
                    bg_opt = Some(prev_fg);
                }
                if is_sel {
                    bg_opt = Some(theme.selection_bg);
                }
                if is_cur && focused && cursor_visible_phase {
                    fg = theme.bg;
                    bg_opt = Some(theme.cursor);
                } else if is_cur && !focused {
                    bg_opt = Some(theme.ansi[8]);
                }

                let ch_str = cell.contents();
                let piece = if ch_str.is_empty() { " " } else { ch_str.as_str() };
                let bold = cell.bold();
                let italic = cell.italic();
                let underline = cell.underline();

                let byte_start = text.len();
                text.push_str(piece);
                let byte_end = text.len();

                match cur_run {
                    Some((rs, _re, rfg, rbg, rb, ri, ru))
                        if rfg == fg && rbg == bg_opt && rb == bold && ri == italic && ru == underline =>
                    {
                        cur_run = Some((rs, byte_end, rfg, rbg, rb, ri, ru));
                    }
                    prev => {
                        flush_run(&mut highlights, prev);
                        cur_run = Some((byte_start, byte_end, fg, bg_opt, bold, italic, underline));
                    }
                }
            }
            flush_run(&mut highlights, cur_run);

            if text.is_empty() {
                text.push(' ');
            }
            out.push(StyledTerminalRow { text, highlights });
        }

        out
    }
}

fn resolve_color(color: vt100::Color, theme: &TerminalTheme, is_fg: bool) -> u32 {
    match color {
        vt100::Color::Default => {
            if is_fg {
                theme.fg
            } else {
                theme.bg
            }
        }
        vt100::Color::Idx(idx) => {
            if idx < 16 {
                theme.ansi[idx as usize]
            } else if idx < 232 {
                let v = idx - 16;
                let r = v / 36;
                let g = (v % 36) / 6;
                let b = v % 6;
                let to_u8 = |n: u8| if n == 0 { 0u32 } else { (55 + n * 40) as u32 };
                (to_u8(r) << 16) | (to_u8(g) << 8) | to_u8(b)
            } else {
                let level = (8 + (idx - 232) * 10) as u32;
                (level << 16) | (level << 8) | level
            }
        }
        vt100::Color::Rgb(r, g, b) => ((r as u32) << 16) | ((g as u32) << 8) | (b as u32),
    }
}

/// Convert a GPUI `KeyDownEvent` into real VT100/xterm PTY input bytes.
pub fn encode_key_event(event: &KeyDownEvent, app_cursor: bool) -> Option<Vec<u8>> {
    let ks = &event.keystroke;
    let key = ks.key.as_str();
    let ctrl = ks.modifiers.control;
    let alt = ks.modifiers.alt;

    if ctrl && !alt && key.len() == 1 {
        let ch = key.as_bytes()[0].to_ascii_lowercase();
        if (b'a'..=b'z').contains(&ch) {
            return Some(vec![ch - b'a' + 1]);
        }
        match ch {
            b'[' => return Some(vec![0x1b]),
            b'\\' => return Some(vec![0x1c]),
            b']' => return Some(vec![0x1d]),
            b'6' | b'^' => return Some(vec![0x1e]),
            b'-' | b'_' => return Some(vec![0x1f]),
            b' ' | b'2' => return Some(vec![0x00]),
            _ => {}
        }
    }

    let seq: Option<&[u8]> = match key {
        "enter" => Some(b"\r"),
        "backspace" => Some(b"\x7f"),
        "tab" => Some(if ks.modifiers.shift { b"\x1b[Z" } else { b"\t" }),
        "escape" => Some(b"\x1b"),
        "space" => Some(b" "),
        "up" => Some(if app_cursor { b"\x1bOA" } else { b"\x1b[A" }),
        "down" => Some(if app_cursor { b"\x1bOB" } else { b"\x1b[B" }),
        "right" => Some(if app_cursor { b"\x1bOC" } else { b"\x1b[C" }),
        "left" => Some(if app_cursor { b"\x1bOD" } else { b"\x1b[D" }),
        "home" => Some(if app_cursor { b"\x1bOH" } else { b"\x1b[H" }),
        "end" => Some(if app_cursor { b"\x1bOF" } else { b"\x1b[F" }),
        "insert" => Some(b"\x1b[2~"),
        "delete" => Some(b"\x1b[3~"),
        "pageup" => Some(b"\x1b[5~"),
        "pagedown" => Some(b"\x1b[6~"),
        "f1" => Some(b"\x1bOP"),
        "f2" => Some(b"\x1bOQ"),
        "f3" => Some(b"\x1bOR"),
        "f4" => Some(b"\x1bOS"),
        "f5" => Some(b"\x1b[15~"),
        "f6" => Some(b"\x1b[17~"),
        "f7" => Some(b"\x1b[18~"),
        "f8" => Some(b"\x1b[19~"),
        "f9" => Some(b"\x1b[20~"),
        "f10" => Some(b"\x1b[21~"),
        "f11" => Some(b"\x1b[23~"),
        "f12" => Some(b"\x1b[24~"),
        _ => None,
    };

    if let Some(bytes) = seq {
        return Some(bytes.to_vec());
    }

    if let Some(ch_str) = &ks.key_char {
        if !ch_str.is_empty() && !ctrl {
            let mut bytes = Vec::with_capacity(ch_str.len() + 1);
            if alt {
                bytes.push(0x1b);
            }
            bytes.extend_from_slice(ch_str.as_bytes());
            return Some(bytes);
        }
    }

    None
}
