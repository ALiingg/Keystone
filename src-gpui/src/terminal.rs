use vte::{Params, Perform};

/// Lightweight ANSI/VT100 terminal screen buffer powered by `vte`.
/// Cleanly strips escape codes while preserving carriage returns, line clears,
/// backspaces, and bounded scrollback for fast GPUI rendering.
pub struct TerminalScreen {
    parser: vte::Parser,
    state: ScreenState,
}

struct ScreenState {
    lines: Vec<String>,
    cur_line: Vec<char>,
    col: usize,
    max_lines: usize,
}

impl Default for TerminalScreen {
    fn default() -> Self {
        Self::new(1200)
    }
}

impl TerminalScreen {
    pub fn new(max_lines: usize) -> Self {
        Self {
            parser: vte::Parser::new(),
            state: ScreenState {
                lines: Vec::new(),
                cur_line: Vec::new(),
                col: 0,
                max_lines,
            },
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.state, bytes);
    }

    pub fn push_system_line(&mut self, text: &str) {
        self.state.commit_line();
        self.state.lines.push(text.to_string());
        self.state.trim_scrollback();
    }

    pub fn clear(&mut self) {
        self.state.lines.clear();
        self.state.cur_line.clear();
        self.state.col = 0;
    }

    pub fn render_lines(&self, tail_limit: usize) -> Vec<String> {
        let mut out = Vec::new();
        let start = self.state.lines.len().saturating_sub(tail_limit);
        out.extend_from_slice(&self.state.lines[start..]);
        let current: String = self.state.cur_line.iter().collect();
        out.push(current);
        out
    }
}

impl ScreenState {
    fn commit_line(&mut self) {
        let s: String = self.cur_line.iter().collect();
        self.lines.push(s);
        self.cur_line.clear();
        self.col = 0;
        self.trim_scrollback();
    }

    fn trim_scrollback(&mut self) {
        if self.lines.len() > self.max_lines {
            let drain_n = self.lines.len() - self.max_lines;
            self.lines.drain(0..drain_n);
        }
    }
}

impl Perform for ScreenState {
    fn print(&mut self, c: char) {
        if self.col < self.cur_line.len() {
            self.cur_line[self.col] = c;
        } else {
            while self.cur_line.len() < self.col {
                self.cur_line.push(' ');
            }
            self.cur_line.push(c);
        }
        self.col += 1;
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' => self.commit_line(),
            b'\r' => self.col = 0,
            0x08 => {
                if self.col > 0 {
                    self.col -= 1;
                }
            }
            b'\t' => {
                let next = ((self.col / 8) + 1) * 8;
                while self.col < next {
                    self.print(' ');
                }
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, _intermediates: &[u8], _ignore: bool, action: char) {
        match action {
            'K' => {
                let mode = params.iter().next().and_then(|p| p.first().copied()).unwrap_or(0);
                match mode {
                    0 => {
                        if self.col < self.cur_line.len() {
                            self.cur_line.truncate(self.col);
                        }
                    }
                    1 => {
                        for i in 0..self.col.min(self.cur_line.len()) {
                            self.cur_line[i] = ' ';
                        }
                    }
                    2 => {
                        self.cur_line.clear();
                        self.col = 0;
                    }
                    _ => {}
                }
            }
            'J' => {
                let mode = params.iter().next().and_then(|p| p.first().copied()).unwrap_or(0);
                if mode == 2 || mode == 3 {
                    self.lines.clear();
                    self.cur_line.clear();
                    self.col = 0;
                }
            }
            'D' => {
                let n = params.iter().next().and_then(|p| p.first().copied()).unwrap_or(1).max(1) as usize;
                self.col = self.col.saturating_sub(n);
            }
            'C' => {
                let n = params.iter().next().and_then(|p| p.first().copied()).unwrap_or(1).max(1) as usize;
                self.col = self.col.saturating_add(n);
            }
            'G' => {
                let n = params.iter().next().and_then(|p| p.first().copied()).unwrap_or(1).max(1) as usize;
                self.col = n.saturating_sub(1);
            }
            _ => {}
        }
    }
}
