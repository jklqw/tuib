use std::io;

use crossterm::{
    event::{DisableMouseCapture, EnableMouseCapture},
    execute,
};
use ratatui::{DefaultTerminal, Frame, layout::Size};

/// RAII wrapper guaranteeing raw mode, alternate screen, and mouse capture
/// are always restored cleanly on normal exit, error returns, or panics.
pub struct TerminalGuard {
    terminal: DefaultTerminal,
    mouse_enabled: bool,
}

impl TerminalGuard {
    pub fn enter(enable_mouse: bool) -> Self {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            if enable_mouse {
                let _ = execute!(io::stdout(), DisableMouseCapture);
            }
            ratatui::restore();
            prev_hook(info);
        }));

        let terminal = ratatui::init();
        if enable_mouse {
            let _ = execute!(io::stdout(), EnableMouseCapture);
        }
        Self {
            terminal,
            mouse_enabled: enable_mouse,
        }
    }

    pub fn draw(&mut self, render: impl FnOnce(&mut Frame)) -> io::Result<()> {
        self.terminal.draw(render)?;
        Ok(())
    }

    pub fn size(&self) -> io::Result<Size> {
        self.terminal.size()
    }
}

impl Drop for TerminalGuard {
    fn drop(&mut self) {
        if self.mouse_enabled {
            let _ = execute!(io::stdout(), DisableMouseCapture);
        }
        ratatui::restore();
    }
}
