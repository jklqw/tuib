use std::{
    io::Write,
    process::{Command, Stdio},
};

/// Copies `text` to the system clipboard using lightweight native CLI utilities.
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

/// Reads plain text from the system clipboard using lightweight native CLI utilities.
pub fn paste_from_clipboard() -> Result<String, String> {
    let candidates: &[(&str, &[&str])] = if cfg!(target_os = "macos") {
        &[("pbpaste", &[])]
    } else if cfg!(target_os = "windows") {
        &[("powershell", &["-NoProfile", "-Command", "Get-Clipboard"])]
    } else {
        &[
            ("wl-paste", &["--no-newline"]),
            ("xclip", &["-selection", "clipboard", "-o"]),
            ("xsel", &["--clipboard", "--output"]),
        ]
    };

    for (program, args) in candidates {
        let Ok(output) = Command::new(program)
            .args(*args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output()
        else {
            continue;
        };

        if output.status.success() {
            let text = String::from_utf8_lossy(&output.stdout).trim().to_string();
            if !text.is_empty() {
                return Ok(text);
            }
        }
    }

    Err("clipboard is empty or no paste tool found (install wl-paste, xclip, or xsel)".to_string())
}

/// Hands off a URL or local file to an optional custom external handler (configured in
/// `config.toml` as `external_opener = "firefox {url}"`) or the OS default opener.
/// Never invokes a shell, avoiding command injection from untrusted URLs.
pub fn open_external(target: &str, custom_opener: Option<&str>) -> Result<(), String> {
    if let Some(template) = custom_opener {
        let tokens: Vec<String> = template
            .split_whitespace()
            .map(|tok| {
                if tok.contains("{url}") {
                    tok.replace("{url}", target)
                } else {
                    tok.to_string()
                }
            })
            .collect();
        let Some((program, args)) = tokens.split_first() else {
            return Err("custom external_opener command is empty".to_string());
        };
        let mut cmd = Command::new(program);
        cmd.args(args);
        if !template.contains("{url}") {
            cmd.arg(target);
        }
        return cmd
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(|_| ())
            .map_err(|e| format!("failed to launch '{program}': {e}"));
    }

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
