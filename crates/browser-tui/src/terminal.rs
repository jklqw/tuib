use std::io;
use ratatui::{DefaultTerminal, Frame, layout::Size};

/// RAII wrapper guaranteeing raw mode and alternate screen are always restored
/// on normal exit, error returns, or panics.
pub struct TerminalGuard {
    terminal: DefaultTerminal,
}

impl TerminalGuard {
    pub fn enter() -> Self {
        let prev_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            ratatui::restore();
            prev_hook(info);
        }));

        let terminal = ratatui::init();
        Self { terminal }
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
        ratatui::restore();
    }
}
