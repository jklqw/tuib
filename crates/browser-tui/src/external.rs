use std::{
    io::Write,
    process::{Command, Stdio},
};

/// Copies `text` to the system clipboard using lightweight native CLI utilities
/// (no extra heavy crate dependencies).
pub fn copy_to_clipboard(text: &str) -> Result<&'static str, String> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbcopy", &[])]
    } else if cfg!(target_os = "windows") {
        &[("clip", &[])]
    } else {
        &[
            ("wl-copy", &[]),
            ("xclip", &["-selection", "clipboard"]),
            ("xsel", &["--clipboard", "--input"]),
        ]
    };

    for (program, args) in candidates {
        let Ok(mut child) = Command::new(program)
            .args(*args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        else {
            continue;
        };

        if let Some(mut stdin) = child.stdin.take()
            && stdin.write_all(text.as_bytes()).is_err()
        {
            continue;
        }

        if let Ok(status) = child.wait()
            && status.success()
        {
            return Ok(program);
        }
    }

    Err("no clipboard tool found (install wl-copy, xclip, or xsel)".to_string())
}

/// Hands off a URL or local file to the operating system's default browser/viewer,
/// detaching stdio so child output can never corrupt the TUI.
pub fn open_external(target: &str) -> Result<(), String> {
    let result = if cfg!(target_os = "macos") {
        Command::new("open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    } else if cfg!(target_os = "windows") {
        Command::new("cmd")
            .args(["/C", "start", "", target])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    } else {
        Command::new("xdg-open")
            .arg(target)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
    };

    result
        .map(|_| ())
        .map_err(|e| format!("failed to launch external opener: {e}"))
}
