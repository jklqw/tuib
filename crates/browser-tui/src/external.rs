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

const MAX_PIPE_OUTPUT_BYTES: usize = 2 * 1024 * 1024;

/// Pipes `stdin_text` into an external CLI command (tokenized cleanly without invoking a shell)
/// and returns its UTF-8 stdout (capped at 2 MiB).
pub fn pipe_text_to_command(cmd_line: &str, stdin_text: &str) -> Result<String, String> {
    let tokens = split_argv_tokens(cmd_line);
    let Some((program, args)) = tokens.split_first() else {
        return Err("pipe command is empty".to_string());
    };

    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("failed to launch '{program}': {e}"))?;

    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(stdin_text.as_bytes());
    }

    let output = child
        .wait_with_output()
        .map_err(|e| format!("pipe command '{program}' failed: {e}"))?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let detail = if stderr.is_empty() {
            format!("exit status {}", output.status)
        } else {
            stderr
        };
        return Err(format!("'{program}' failed: {detail}"));
    }

    let slice = if output.stdout.len() > MAX_PIPE_OUTPUT_BYTES {
        &output.stdout[..MAX_PIPE_OUTPUT_BYTES]
    } else {
        &output.stdout
    };
    Ok(String::from_utf8_lossy(slice).into_owned())
}

fn split_argv_tokens(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut chars = input.chars().peekable();

    while let Some(ch) = chars.next() {
        if let Some(q) = quote {
            if ch == '\\' && q == '"' {
                if let Some(next) = chars.next() {
                    current.push(next);
                }
            } else if ch == q {
                quote = None;
            } else {
                current.push(ch);
            }
        } else if ch == '"' || ch == '\'' {
            quote = Some(ch);
        } else if ch.is_whitespace() {
            if !current.is_empty() {
                tokens.push(std::mem::take(&mut current));
            }
        } else if ch == '\\' {
            if let Some(next) = chars.next() {
                current.push(next);
            }
        } else {
            current.push(ch);
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}
