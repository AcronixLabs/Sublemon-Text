use std::{
    io::{self, Read, Write},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Duration,
};

use portable_pty::{
    native_pty_system, CommandBuilder, PtyPair, PtySize,
};

/// Terminal buffer with grid of cells
#[derive(Debug, Clone)]
pub struct TerminalBuffer {
    pub cols: u16,
    pub rows: u16,
    pub cells: Vec<TerminalCell>,
    pub cursor_x: u16,
    pub cursor_y: u16,
    pub cursor_visible: bool,
    pub scrollback: Vec<Vec<TerminalCell>>,
    pub scrollback_limit: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerminalCell {
    pub char: char,
    pub fg: u8, // ANSI color index 0-15
    pub bg: u8, // ANSI color index 0-15
    pub bold: bool,
    pub underline: bool,
    pub italic: bool,
    pub reverse: bool,
}

impl Default for TerminalCell {
    fn default() -> Self {
        Self {
            char: ' ',
            fg: 7, // default foreground
            bg: 0, // default background
            bold: false,
            underline: false,
            italic: false,
            reverse: false,
        }
    }
}

impl TerminalBuffer {
    pub fn new(cols: u16, rows: u16) -> Self {
        let cells = vec![TerminalCell::default(); (cols * rows) as usize];
        Self {
            cols,
            rows,
            cells,
            cursor_x: 0,
            cursor_y: 0,
            cursor_visible: true,
            scrollback: Vec::new(),
            scrollback_limit: 10000,
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        let old_cols = self.cols;
        let old_rows = self.rows;
        self.cols = cols;
        self.rows = rows;

        let new_cells = vec![TerminalCell::default(); (cols * rows) as usize];
        let mut new_buffer = Self {
            cols,
            rows,
            cells: new_cells,
            cursor_x: self.cursor_x.min(cols.saturating_sub(1)),
            cursor_y: self.cursor_y.min(rows.saturating_sub(1)),
            cursor_visible: self.cursor_visible,
            scrollback: self.scrollback.clone(),
            scrollback_limit: self.scrollback_limit,
        };

        // Copy over existing content
        for y in 0..old_rows.min(rows) {
            for x in 0..old_cols.min(cols) {
                let old_idx = (y * old_cols + x) as usize;
                let new_idx = (y * cols + x) as usize;
                if old_idx < self.cells.len() && new_idx < new_buffer.cells.len() {
                    new_buffer.cells[new_idx] = self.cells[old_idx];
                }
            }
        }

        *self = new_buffer;
    }

    pub fn get_cell(&self, x: u16, y: u16) -> TerminalCell {
        let idx = (y * self.cols + x) as usize;
        self.cells.get(idx).copied().unwrap_or_default()
    }

    pub fn set_cell(&mut self, x: u16, y: u16, cell: TerminalCell) {
        let idx = (y * self.cols + x) as usize;
        if idx < self.cells.len() {
            self.cells[idx] = cell;
        }
    }

    pub fn write_char(&mut self, c: char, fg: u8, bg: u8, bold: bool, underline: bool, italic: bool, reverse: bool) {
        if self.cursor_x >= self.cols {
            self.cursor_x = 0;
            self.cursor_y = self.cursor_y.saturating_add(1);
            if self.cursor_y >= self.rows {
                self.scroll_up(1);
                self.cursor_y = self.rows - 1;
            }
        }

        if c == '\n' {
            self.cursor_x = 0;
            self.cursor_y = self.cursor_y.saturating_add(1);
            if self.cursor_y >= self.rows {
                self.scroll_up(1);
                self.cursor_y = self.rows - 1;
            }
            return;
        }

        if c == '\r' {
            self.cursor_x = 0;
            return;
        }

        if c == '\t' {
            self.cursor_x = (self.cursor_x + 8) & !7;
            if self.cursor_x >= self.cols {
                self.cursor_x = 0;
                self.cursor_y = self.cursor_y.saturating_add(1);
                if self.cursor_y >= self.rows {
                    self.scroll_up(1);
                    self.cursor_y = self.rows - 1;
                }
            }
            return;
        }

        let cell = TerminalCell {
            char: c,
            fg,
            bg,
            bold,
            underline,
            italic,
            reverse,
        };
        self.set_cell(self.cursor_x, self.cursor_y, cell);
        self.cursor_x += 1;
    }

    fn scroll_up(&mut self, lines: u16) {
        let lines = lines as usize;
        let row_size = self.cols as usize;

        // Push current top lines to scrollback
        for i in 0..lines.min(self.rows as usize) {
            let start = i * row_size;
            let end = start + row_size;
            if end <= self.cells.len() {
                self.scrollback.push(self.cells[start..end].to_vec());
                if self.scrollback.len() > self.scrollback_limit {
                    self.scrollback.remove(0);
                }
            }
        }

        // Shift remaining cells up
        let shift = lines * row_size;
        if shift < self.cells.len() {
            self.cells.copy_within(shift.., 0);
        }

        // Clear bottom lines
        let clear_start = self.cells.len().saturating_sub(lines * row_size);
        for cell in &mut self.cells[clear_start..] {
            *cell = TerminalCell::default();
        }
    }

    pub fn clear(&mut self) {
        for cell in &mut self.cells {
            *cell = TerminalCell::default();
        }
        self.cursor_x = 0;
        self.cursor_y = 0;
    }

    pub fn clear_line(&mut self, y: u16) {
        let start = (y * self.cols) as usize;
        let end = start + self.cols as usize;
        if end <= self.cells.len() {
            for cell in &mut self.cells[start..end] {
                *cell = TerminalCell::default();
            }
        }
    }
}

/// Terminal emulator with PTY backend
pub struct Terminal {
    pty_pair: Option<PtyPair>,
    buffer: Arc<Mutex<TerminalBuffer>>,
    writer: Option<Box<dyn Write + Send>>,
    reader_thread: Option<thread::JoinHandle<()>>,
    input_tx: Option<mpsc::Sender<Vec<u8>>>,
    size: PtySize,
    shell: String,
}

impl Terminal {
    pub fn new(cols: u16, rows: u16, shell: Option<String>) -> io::Result<Self> {
        let pty_system = native_pty_system();
        let size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };

        let pty_pair = pty_system.openpty(size)
            .map_err(|e| io::Error::other(e))?;

        let shell = shell.unwrap_or_else(|| {
            std::env::var("SHELL").unwrap_or_else(|_| "/bin/bash".to_string())
        });

        let mut cmd = CommandBuilder::new(shell.clone());
        cmd.cwd(std::env::current_dir().unwrap_or_else(|_| std::path::PathBuf::from("/")));

        // Set environment variables
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");

        let mut child = pty_pair.slave.spawn_command(cmd)
            .map_err(|e| io::Error::other(e))?;

        // Get writer to PTY
        let writer = pty_pair.master.take_writer()
            .map_err(|e| io::Error::other(e))?;

        // Set up reader
        let reader = pty_pair.master.try_clone_reader()
            .map_err(|e| io::Error::other(e))?;
        let buffer = Arc::new(Mutex::new(TerminalBuffer::new(cols, rows)));
        let buffer_clone = buffer.clone();

        let (input_tx, input_rx) = mpsc::channel::<Vec<u8>>();

        // Spawn reader thread
        let reader_thread = thread::spawn(move || {
            let mut buf = vec![0u8; 4096];
            let mut reader = reader;

            loop {
                match reader.read(&mut buf) {
                    Ok(n) if n > 0 => {
                        let data = buf[..n].to_vec();
                        // Parse and update buffer
                        Self::parse_ansi(&data, &buffer_clone);
                    }
                    Ok(_) => break, // EOF
                    Err(e) => {
                        eprintln!("Terminal read error: {}", e);
                        break;
                    }
                }

                // Check for input to write
                if let Ok(data) = input_rx.try_recv() {
                    // Would need writer access here
                }
            }
        });

        Ok(Self {
            pty_pair: Some(pty_pair),
            buffer,
            writer: Some(writer),
            reader_thread: Some(reader_thread),
            input_tx: Some(input_tx),
            size,
            shell,
        })
    }

    fn parse_ansi(data: &[u8], buffer: &Arc<Mutex<TerminalBuffer>>) {
        // Simple ANSI parser
        let mut buffer = buffer.lock().unwrap();
        let mut i = 0;
        let mut current_fg = 7;
        let mut current_bg = 0;
        let mut current_bold = false;
        let mut current_underline = false;
        let mut current_italic = false;
        let mut current_reverse = false;

        while i < data.len() {
            let byte = data[i];
            match byte {
                b'\x1b' => {
                    // Escape sequence
                    if i + 1 < data.len() && data[i + 1] == b'[' {
                        i += 2;
                        let mut params = Vec::new();
                        let mut current_param = String::new();

                        while i < data.len() {
                            let c = data[i] as char;
                            if c.is_ascii_digit() || c == ';' {
                                if c == ';' {
                                    if !current_param.is_empty() {
                                        params.push(current_param.parse::<u16>().unwrap_or(0));
                                        current_param.clear();
                                    } else {
                                        params.push(0);
                                    }
                                } else {
                                    current_param.push(c);
                                }
                                i += 1;
                            } else {
                                if !current_param.is_empty() {
                                    params.push(current_param.parse::<u16>().unwrap_or(0));
                                }
                                // Final character
                                match c {
                                    'm' => {
                                        // SGR - Select Graphic Rendition
                                        for param in params {
                                            match param {
                                                0 => {
                                                    current_fg = 7;
                                                    current_bg = 0;
                                                    current_bold = false;
                                                    current_underline = false;
                                                    current_italic = false;
                                                    current_reverse = false;
                                                }
                                                1 => current_bold = true,
                                                3 => current_italic = true,
                                                4 => current_underline = true,
                                                7 => current_reverse = true,
                                                22 => current_bold = false,
                                                23 => current_italic = false,
                                                24 => current_underline = false,
                                                27 => current_reverse = false,
                                                30..=37 => current_fg = (param - 30) as u8,
                                                39 => current_fg = 7,
                                                40..=47 => current_bg = (param - 40) as u8,
                                                49 => current_bg = 0,
                                                90..=97 => current_fg = (param - 90 + 8) as u8,
                                                100..=107 => current_bg = (param - 100 + 8) as u8,
                                                _ => {}
                                            }
                                        }
                                    }
                                    'H' | 'f' => {
                                        // Cursor position
                                        let row = params.get(0).copied().unwrap_or(1).saturating_sub(1) as u16;
                                        let col = params.get(1).copied().unwrap_or(1).saturating_sub(1) as u16;
                                        buffer.cursor_y = row.min(buffer.rows.saturating_sub(1));
                                        buffer.cursor_x = col.min(buffer.cols.saturating_sub(1));
                                    }
                                    'A' => {
                                        // Cursor up
                                        let n = params.get(0).copied().unwrap_or(1) as u16;
                                        buffer.cursor_y = buffer.cursor_y.saturating_sub(n);
                                    }
                                    'B' => {
                                        // Cursor down
                                        let n = params.get(0).copied().unwrap_or(1) as u16;
                                        buffer.cursor_y = (buffer.cursor_y + n).min(buffer.rows.saturating_sub(1));
                                    }
                                    'C' => {
                                        // Cursor forward
                                        let n = params.get(0).copied().unwrap_or(1) as u16;
                                        buffer.cursor_x = (buffer.cursor_x + n).min(buffer.cols.saturating_sub(1));
                                    }
                                    'D' => {
                                        // Cursor back
                                        let n = params.get(0).copied().unwrap_or(1) as u16;
                                        buffer.cursor_x = buffer.cursor_x.saturating_sub(n);
                                    }
                                    'J' => {
                                        // Erase in display
                                        let mode = params.get(0).copied().unwrap_or(0);
                                        match mode {
                                            0 => {
                                                // Erase from cursor to end
                                                let start = (buffer.cursor_y * buffer.cols + buffer.cursor_x) as usize;
                                                for cell in &mut buffer.cells[start..] {
                                                    *cell = TerminalCell::default();
                                                }
                                            }
                                            1 => {
                                                // Erase from start to cursor
                                                let end = (buffer.cursor_y * buffer.cols + buffer.cursor_x) as usize;
                                                for cell in &mut buffer.cells[..=end] {
                                                    *cell = TerminalCell::default();
                                                }
                                            }
                                            2 => buffer.clear(),
                                            _ => {}
                                        }
                                    }
                                    'K' => {
                                        // Erase in line
                                        let mode = params.get(0).copied().unwrap_or(0);
                                        let cursor_y = buffer.cursor_y;
                                        let cursor_x = buffer.cursor_x;
                                        let cols = buffer.cols;
                                        let row_start = (cursor_y * cols) as usize;
                                        let row_end = row_start + cols as usize;
                                        match mode {
                                            0 => {
                                                // Erase from cursor to end of line
                                                let start_idx = row_start + cursor_x as usize;
                                                for cell in &mut buffer.cells[start_idx..row_end] {
                                                    *cell = TerminalCell::default();
                                                }
                                            }
                                            1 => {
                                                // Erase from start of line to cursor
                                                let end_idx = row_start + cursor_x as usize;
                                                for cell in &mut buffer.cells[row_start..=end_idx] {
                                                    *cell = TerminalCell::default();
                                                }
                                            }
                                            2 => buffer.clear_line(cursor_y),
                                            _ => {}
                                        }
                                    }
                                    _ => {}
                                }
                                i += 1;
                                break;
                            }
                        }
                    } else {
                        i += 1;
                    }
                }
                b'\n' => {
                    buffer.write_char('\n', current_fg, current_bg, current_bold, current_underline, current_italic, current_reverse);
                    i += 1;
                }
                b'\r' => {
                    buffer.write_char('\r', current_fg, current_bg, current_bold, current_underline, current_italic, current_reverse);
                    i += 1;
                }
                b'\t' => {
                    buffer.write_char('\t', current_fg, current_bg, current_bold, current_underline, current_italic, current_reverse);
                    i += 1;
                }
                c if c >= 32 && c < 127 => {
                    buffer.write_char(c as char, current_fg, current_bg, current_bold, current_underline, current_italic, current_reverse);
                    i += 1;
                }
                _ => i += 1,
            }
        }
    }

    pub fn write(&mut self, data: &[u8]) -> io::Result<()> {
        if let Some(writer) = &mut self.writer {
            writer.write_all(data)?;
            writer.flush()?;
        }
        Ok(())
    }

    pub fn resize(&mut self, cols: u16, rows: u16) -> io::Result<()> {
        self.size = PtySize {
            rows,
            cols,
            pixel_width: 0,
            pixel_height: 0,
        };

        if let Some(pty_pair) = &mut self.pty_pair {
            pty_pair.master.resize(self.size)
                .map_err(|e| io::Error::other(e))?;
        }

        let mut buffer = self.buffer.lock().unwrap();
        buffer.resize(cols, rows);

        Ok(())
    }

    pub fn buffer(&self) -> Arc<Mutex<TerminalBuffer>> {
        self.buffer.clone()
    }

    pub fn shell(&self) -> &str {
        &self.shell
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        if let Some(handle) = self.reader_thread.take() {
            handle.join().ok();
        }
    }
}

/// Terminal widget for egui
pub struct TerminalWidget {
    terminal: Option<Terminal>,
    buffer: Arc<Mutex<TerminalBuffer>>,
    input_buffer: String,
    show_cursor: bool,
    last_cursor_blink: std::time::Instant,
}

impl TerminalWidget {
    pub fn new(cols: u16, rows: u16) -> io::Result<Self> {
        let terminal = Terminal::new(cols, rows, None)?;
        let buffer = terminal.buffer();

        Ok(Self {
            terminal: Some(terminal),
            buffer,
            input_buffer: String::new(),
            show_cursor: true,
            last_cursor_blink: std::time::Instant::now(),
        })
    }

    pub fn show(&mut self, ui: &mut egui::Ui, theme: &crate::omarchy_theme::SublemonTheme) {
        // Blink cursor
        if self.last_cursor_blink.elapsed() > Duration::from_millis(530) {
            self.show_cursor = !self.show_cursor;
            self.last_cursor_blink = std::time::Instant::now();
            ui.ctx().request_repaint();
        }

        // Get terminal dimensions without holding the lock
        let (cols, rows) = {
            let buffer = self.buffer.lock().unwrap();
            (buffer.cols, buffer.rows)
        };

        // Calculate cell size
        let font_size = 13.0;
        let cell_width = font_size * 0.6;
        let cell_height = font_size * 1.2;
        let term_width = cols as f32 * cell_width;
        let term_height = rows as f32 * cell_height;

        let (rect, response) = ui.allocate_exact_size(
            egui::vec2(term_width, term_height),
            egui::Sense::click_and_drag(),
        );

        // Handle focus and input
        if response.clicked() {
            ui.ctx().memory_mut(|mem| mem.request_focus(response.id));
        }

        let has_focus = ui.ctx().memory(|mem| mem.has_focus(response.id));

        // Handle keyboard input - collect keys first to avoid borrow issues
        let mut key_events = Vec::new();
        let mut text_input = String::new();
        if has_focus {
            ui.input(|input| {
                for event in &input.events {
                    match event {
                        egui::Event::Key { key, pressed: true, modifiers, .. } => {
                            key_events.push((*key, *modifiers));
                        }
                        egui::Event::Text(text) => {
                            text_input.push_str(text);
                        }
                        _ => {}
                    }
                }
            });

            // Process collected events after releasing UI input lock
            self.input_buffer.push_str(&text_input);
            for (key, modifiers) in key_events {
                self.handle_key(key, modifiers);
            }
        }

        // Write buffered input to terminal
        if !self.input_buffer.is_empty() {
            if let Some(terminal) = &mut self.terminal {
                let _ = terminal.write(self.input_buffer.as_bytes());
            }
            self.input_buffer.clear();
        }

        // Draw terminal - acquire buffer lock for drawing
        let buffer = self.buffer.lock().unwrap();
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, 0.0, theme.terminal_bg);

        // Draw cells
        for y in 0..rows {
            for x in 0..cols {
                let cell = buffer.get_cell(x, y);
                let cell_rect = egui::Rect::from_min_size(
                    egui::pos2(
                        rect.left() + x as f32 * cell_width,
                        rect.top() + y as f32 * cell_height,
                    ),
                    egui::vec2(cell_width, cell_height),
                );

                // Background
                let bg_color = if cell.reverse { theme.terminal_ansi[cell.fg as usize] } else { theme.terminal_ansi[cell.bg as usize] };
                painter.rect_filled(cell_rect, 0.0, bg_color);

                // Character
                if cell.char != ' ' {
                    let fg_color = if cell.reverse { theme.terminal_ansi[cell.bg as usize] } else { theme.terminal_ansi[cell.fg as usize] };
                    let font_id = egui::FontId::monospace(font_size);
                    painter.text(
                        cell_rect.left_top() + egui::vec2(0.0, 1.0),
                        egui::Align2::LEFT_TOP,
                        cell.char.to_string(),
                        font_id,
                        fg_color,
                    );
                }

                // Underline
                if cell.underline {
                    painter.hline(
                        cell_rect.left()..=cell_rect.right(),
                        cell_rect.bottom() - 1.0,
                        egui::Stroke::new(1.0, if cell.reverse { theme.terminal_ansi[cell.bg as usize] } else { theme.terminal_ansi[cell.fg as usize] }),
                    );
                }
            }
        }

        // Draw cursor
        if has_focus && self.show_cursor && buffer.cursor_visible {
            let cursor_rect = egui::Rect::from_min_size(
                egui::pos2(
                    rect.left() + buffer.cursor_x as f32 * cell_width,
                    rect.top() + buffer.cursor_y as f32 * cell_height,
                ),
                egui::vec2(cell_width, cell_height),
            );
            painter.rect_filled(cursor_rect, 0.0, theme.terminal_cursor);
        }

        ui.ctx().request_repaint();
    }

    fn handle_key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        let mut seq = Vec::new();

        // Handle special keys
        match key {
            egui::Key::Enter => {
                if modifiers.shift {
                    seq.extend_from_slice(b"\x1b[13;2u"); // Shift+Enter
                } else if modifiers.ctrl {
                    seq.extend_from_slice(b"\x1b[13;5u"); // Ctrl+Enter
                } else if modifiers.alt {
                    seq.extend_from_slice(b"\x1b[13;3u"); // Alt+Enter
                } else {
                    seq.push(b'\n');
                }
            }
            egui::Key::Tab => {
                if modifiers.shift {
                    seq.extend_from_slice(b"\x1b[Z"); // Shift+Tab
                } else {
                    seq.push(b'\t');
                }
            }
            egui::Key::Backspace => {
                if modifiers.ctrl {
                    seq.extend_from_slice(b"\x1b[127;5u");
                } else {
                    seq.push(127); // DEL
                }
            }
            egui::Key::Escape => seq.push(27),
            egui::Key::ArrowUp => {
                if modifiers.shift {
                    seq.extend_from_slice(b"\x1b[1;2A");
                } else if modifiers.ctrl {
                    seq.extend_from_slice(b"\x1b[1;5A");
                } else if modifiers.alt {
                    seq.extend_from_slice(b"\x1b[1;3A");
                } else {
                    seq.extend_from_slice(b"\x1b[A");
                }
            }
            egui::Key::ArrowDown => {
                if modifiers.shift {
                    seq.extend_from_slice(b"\x1b[1;2B");
                } else if modifiers.ctrl {
                    seq.extend_from_slice(b"\x1b[1;5B");
                } else if modifiers.alt {
                    seq.extend_from_slice(b"\x1b[1;3B");
                } else {
                    seq.extend_from_slice(b"\x1b[B");
                }
            }
            egui::Key::ArrowRight => {
                if modifiers.shift {
                    seq.extend_from_slice(b"\x1b[1;2C");
                } else if modifiers.ctrl {
                    seq.extend_from_slice(b"\x1b[1;5C");
                } else if modifiers.alt {
                    seq.extend_from_slice(b"\x1b[1;3C");
                } else {
                    seq.extend_from_slice(b"\x1b[C");
                }
            }
            egui::Key::ArrowLeft => {
                if modifiers.shift {
                    seq.extend_from_slice(b"\x1b[1;2D");
                } else if modifiers.ctrl {
                    seq.extend_from_slice(b"\x1b[1;5D");
                } else if modifiers.alt {
                    seq.extend_from_slice(b"\x1b[1;3D");
                } else {
                    seq.extend_from_slice(b"\x1b[D");
                }
            }
            egui::Key::Home => seq.extend_from_slice(b"\x1b[H"),
            egui::Key::End => seq.extend_from_slice(b"\x1b[F"),
            egui::Key::PageUp => seq.extend_from_slice(b"\x1b[5~"),
            egui::Key::PageDown => seq.extend_from_slice(b"\x1b[6~"),
            egui::Key::Insert => seq.extend_from_slice(b"\x1b[2~"),
            egui::Key::Delete => seq.extend_from_slice(b"\x1b[3~"),
            _ => return,
        }

        if let Some(terminal) = &mut self.terminal {
            let _ = terminal.write(&seq);
        }
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        if let Some(terminal) = &mut self.terminal {
            let _ = terminal.resize(cols, rows);
        }
    }
}

// Re-export egui
use eframe::egui;