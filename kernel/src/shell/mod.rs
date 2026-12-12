#![allow(dead_code)]

pub mod commands;
pub mod parser;

use crate::prelude::*;
use crate::scheduler;
use crate::vfs;
use alloc::format;

use commands::{write_all, STDIN, STDOUT};

const MAX_LINE: usize = 256;

/// The hostname for the prompt, with bash's `\h` semantics.
///
/// `\h` is the hostname up to the first dot, not an arbitrary truncation, and
/// reproducing that rule is the point: it keeps the short prompt derived from
/// the machine's real name instead of from a constant. The constant this
/// replaces said `EspressoOS` while /etc/hostname said `esp32s3`, so the prompt
/// was the one place that disagreed with the system.
fn hostname() -> alloc::string::String {
    let mut buf = [0u8; 64];
    let mut len = 0usize;
    if let Ok(fd) = vfs::open("/etc/hostname", vfs::OpenFlags::RDONLY) {
        if let Ok(n) = vfs::read(fd, &mut buf) {
            len = n;
        }
        let _ = vfs::close(fd);
    }
    let raw = &buf[..len];
    let mut s = 0usize;
    let mut e = raw.len();
    while s < e && matches!(raw[s], b' ' | b'\t' | b'\n' | b'\r') {
        s += 1;
    }
    while e > s && matches!(raw[e - 1], b' ' | b'\t' | b'\n' | b'\r') {
        e -= 1;
    }
    let mut k = s;
    while k < e && raw[k] != b'.' {
        k += 1;
    }
    if k == s {
        return alloc::string::String::from("espnode");
    }
    alloc::string::String::from_utf8_lossy(&raw[s..k]).into_owned()
}

pub(crate) const MAX_LINE_LEN: usize = MAX_LINE;

/// Runs a userland program (e.g. "sh") with an optional user context (--user <username>).
/// Returns the program exit code (negative on error).
pub fn run_userland(program: &str, user: Option<&str>) -> i32 {
    run_userland_at(program, user, None)
}

/// As `run_userland`, but also tells the program which home directory the
/// account owns.
///
/// `--home` exists because the shell composes its own environment: `sh` reads
/// HOME from its own table and has no /etc/passwd parser, so a session that does
/// not pass it reports the compiled-in default whatever account it is running
/// under. That is why a uid-1000 login used to sit in its own directory and still
/// print HOME=/root.
pub fn run_userland_at(program: &str, user: Option<&str>, home: Option<&str>) -> i32 {
    match (user, home) {
        (Some(u), Some(h)) => commands::run_program(program, &["--user", u, "--home", h]),
        (Some(u), None) => commands::run_program(program, &["--user", u]),
        (None, Some(h)) => commands::run_program(program, &["--home", h]),
        (None, None) => commands::run_program(program, &[]),
    }
}

/// Runs one command non-interactively, which is what an SSH `exec` request asks for.
///
/// The difference from an interactive session is `-c`, and it is not cosmetic. An
/// interactive `sh` prints a banner, prompts, echoes the command it reads, and
/// announces its exit; all of that goes to the caller's stdout, so a client asking
/// for `echo hi` received four lines of session transcript and the answer buried in
/// the middle. A program reading the output of a remote command -- a script, a
/// test, another host's tooling -- cannot parse that. `-c` runs the line, emits only
/// what the command emitted, and returns its status.
pub fn run_userland_exec(cmd: &str, user: Option<&str>, home: Option<&str>) -> i32 {
    let mut args: Vec<&str> = Vec::new();
    if let Some(u) = user {
        args.push("--user");
        args.push(u);
    }
    if let Some(h) = home {
        args.push("--home");
        args.push(h);
    }
    args.push("-c");
    args.push(cmd);
    commands::run_program("sh", &args)
}

/// Runs one interactive session on the caller's own fds, and returns when stdin
pub fn run_session(user: Option<&str>) {
    run_session_at(user, None)
}

/// As `run_session`, but starting in the account's home directory.
pub fn run_session_at(user: Option<&str>, home: Option<&str>) {
    // A session starts at the account's home when one was given, and at the root
    // otherwise; it is this function's job to say so because this function is
    // what a session IS -- the doc above promises the serial console and SSH are
    // the same thing here, and until now they were not.
    //
    // SSH got "/" by accident: ssh/channel.rs registers a new pid per channel, and
    // register_process falls back to "/" because the net task that calls it has no
    // process to inherit from. The serial console never got it at all: main.rs runs
    // `loop { run_session(None) }` over ONE task with ONE pid, so `cd /tmp` then
    // `exit` reprinted the banner and left the next person at the port sitting in
    // /tmp. That loop is not the bug -- without it a single `exit` would end the task
    // and take the board's only local console with it -- but a session boundary that
    // resets nothing is not a boundary.
    //
    // Here rather than in main.rs's loop so that both callers get the contract,
    // including any future one that forgets to ask for it.
    //
    // The only way this fails is a caller with no process, and a session always has
    // one -- it is what the session IS. Reported rather than dropped anyway: a session
    // that silently started in someone else's directory is the bug this line exists to
    // fix, and a silent failure here would reintroduce it wearing a fix's clothes.
    let start_dir = home.filter(|h| vfs::stat(h).is_ok()).unwrap_or("/");
    if let Err(e) = commands::cwd_set(start_dir) {
        out(alloc::format!("shell: cannot reset the working directory: {:?}\n", e).as_bytes());
    }

    out(b"\nEspressoOS shell. Type 'help' to see the commands.\n");

    let mut line = String::new();
    loop {
        let cwd = commands::cwd_get();
        let display_cwd = if cwd == "/" { "~" } else { cwd.as_str() };
        // Green prompt, default-coloured input: the reset is what stops the
        // typed text from inheriting the prompt's colour.
        let prompt = match user {
            Some(u) => format!("\x1b[32m{}@{}:{}$ \x1b[0m", u, hostname(), display_cwd),
            None => format!("\x1b[32m{}:{}$ \x1b[0m", hostname(), display_cwd),
        };
        out(prompt.as_bytes());

        line.clear();
        if !read_line(&mut line) {
            break;
        }

        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if trimmed == "exit" || trimmed == "quit" || trimmed == "logout" {
            out(b"logout\n");
            break;
        }
        execute(trimmed);
    }
}

fn out(bytes: &[u8]) {
    write_all(STDOUT, bytes);
}

/// Returns false when the session is over (stdin hit EOF), true on a full line.
///
/// The serial channel never reports EOF, so the console shell loops forever; an
/// SSH channel does, the moment it is closed, which is what lets its task fall
/// off the end and exit.
fn read_line(buf: &mut String) -> bool {
    loop {
        let mut b = [0u8; 1];
        match vfs::read(STDIN, &mut b) {
            Ok(0) => return false,
            Ok(_) => match b[0] {
                b'\r' | b'\n' => {
                    out(b"\n");
                    return true;
                }
                0x08 | 0x7f => {
                    if buf.pop().is_some() {
                        out(b"\x08 \x08");
                    }
                }
                0x03 => {
                    buf.clear();
                    out(b"^C\n");
                    return true;
                }
                c if (0x20..0x7f).contains(&c) => {
                    if buf.len() < MAX_LINE {
                        buf.push(c as char);
                        out(&[c]);
                    }
                }
                _ => {}
            },
            // Nothing typed yet. Yielding is safe here: vfs::read holds no lock
            // once it returns.
            Err(KError::WouldBlock) => scheduler::yield_now(),
            Err(_) => return false,
        }
    }
}

pub(crate) fn execute_line(line: &str) {
    execute(line);
}

fn execute(line: &str) {
    match parser::parse_line(line) {
        Ok(pipelines) => {
            // `;` separates pipelines that run in sequence. Unconditionally, like sh:
            // a failing command does not stop the ones after it -- that is what `&&`
            // would be for, and there is no `&&`.
            //
            // The whole line is parsed before any of it runs, so a syntax error in the
            // third command means the first two do not execute either. That is the
            // right way round: `rm x ; hcd` should not delete x and then complain.
            for pipeline in pipelines {
                if pipeline.len() > 1 {
                    // Every stage of a pipeline is a /bin program, so this path skips
                    // the built-in table entirely. See commands::run_pipeline.
                    commands::run_pipeline(&pipeline);
                } else if let Some(cmd) = pipeline.into_iter().next() {
                    run_command(&cmd);
                }
            }
        }
        Err(e) => {
            commands::eprint_syntax_error(&format!("shell: syntax error ({:?})", e));
        }
    }
}

fn run_command(cmd: &parser::Command) {
    let saved = match commands::begin_redirect(&cmd.redirect) {
        Ok(s) => s,
        Err(e) => {
            commands::eprint_syntax_error(&format!(
                "shell: could not open redirection target ({:?})",
                e
            ));
            return;
        }
    };

    let args: Vec<&str> = cmd.args.iter().map(|s| s.as_str()).collect();
    let _code = commands::dispatch(cmd.name.as_str(), &args);

    commands::end_redirect(saved);
}
