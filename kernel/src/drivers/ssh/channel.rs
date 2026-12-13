#![allow(dead_code)]

use crate::prelude::*;
use crate::scheduler;
use crate::scheduler::process::Pid;
use crate::session::{self, ChannelKind, SessionChannel, SessionConsole};
use crate::vfs;

pub const INITIAL_WINDOW: u32 = 64 * 1024;

pub const MAX_CHANNEL_PACKET: u32 = 32 * 1024;

pub const WINDOW_ADJUST_THRESHOLD: u32 = INITIAL_WINDOW / 2;

const SSH_SHELL_STACK: usize = 8 * 1024;

const SSH_SHELL_PRIO: u8 = 20;

/// The shell behind one SSH channel.
///
/// A session owns its channel, its task, its pid and its fd table -- exactly like
/// the serial console does. No global latch, no shared bridge, so a session
/// cannot inherit a previous one's state.
pub struct SessionShell {
    pub chan: Arc<SessionChannel>,
    pub pid: Pid,
}

impl SessionShell {
    /// Wires up a session and lets it run.
    ///
    /// Blocked on purpose until seeded. This used to be the difference between an SSH
    /// session and a hijacked serial port: an fd operation before `seed_fd_table` got
    /// a table conjured by `or_insert_with(new_process_table)`, hardcoded to
    /// /dev/console. That function is gone and the race now yields BadFd, so the order
    /// is still required but no longer has a silently wrong answer.
    pub fn start(channel_id: u32, user: &str, cols: u32, rows: u32) -> KResult<SessionShell> {
        Self::spawn(channel_id, user, None, cols, rows)
    }

    /// Starts a session that runs one command instead of a terminal.
    ///
    /// An `exec` request is not a shell request: the client asked for a command's
    /// output, not for a terminal. Sharing `spawn` keeps every guarantee the
    /// interactive path has -- the account's identity, the home directory, the
    /// seeded fd table -- and changes only which program mode runs.
    pub fn start_exec(
        channel_id: u32,
        user: &str,
        cmd: &[u8],
        cols: u32,
        rows: u32,
    ) -> KResult<SessionShell> {
        // The command arrives as packet bytes. A command line that is not valid
        // UTF-8 cannot be represented as one here, and silently mangling it would
        // run something the client did not ask for, so it is refused instead.
        let cmd = core::str::from_utf8(cmd).map_err(|_| KError::InvalidArgument)?;
        Self::spawn(channel_id, user, Some(cmd), cols, rows)
    }

    fn spawn(
        channel_id: u32,
        user: &str,
        exec: Option<&str>,
        cols: u32,
        rows: u32,
    ) -> KResult<SessionShell> {
        let chan = session::create(
            ChannelKind::Ssh { channel_id },
            Some(String::from(user)),
        );
        // The size from the client's `pty-req`, recorded before the task is unblocked
        // so the shell cannot ask before the answer is there. Recorded even for an
        // `exec`, because a program started by one may still ask how wide it is.
        //
        // This is the gap the `Ssh` arm of `winsize()` had: the size was parsed out
        // of the request and stored on the `Channel`, and nothing ever carried it the
        // last step to the session the program actually talks to.
        chan.set_client_winsize(cols, rows);
        // Recorded before the task is unblocked below, so the task cannot start
        // without seeing it.
        if let Some(c) = exec {
            chan.set_exec(String::from(c));
        }

        let tid = match scheduler::spawn_blocked(
            "ssh-shell",
            ssh_shell_entry,
            chan.id as usize,
            SSH_SHELL_STACK,
            SSH_SHELL_PRIO,
            false,
        ) {
            Ok(t) => t,
            Err(e) => {
                session::destroy(chan.id);
                return Err(e);
            }
        };

        let pid =
            scheduler::process::register_process("ssh-shell", tid, false, None);
        scheduler::process::set_process_session(pid, chan.id);

        // Give the session its account's identity.
        //
        // A session has no parent to inherit one from: this spawn runs on the
        // net task, and register_process therefore hands the shell the root
        // defaults it applies to every parentless process. The authenticated
        // user name was already resolved by the time we get here, so the real
        // uid, gid and home are one file read away and belong on the process
        // before it is unblocked -- not applied by the shell afterwards, which
        // would leave a window where the account's commands run as root.
        //
        // An account that does not resolve leaves the defaults alone, which is
        // the pre-existing behaviour rather than a new failure mode: the
        // authentication step above is what refuses unknown users.
        if let Some(account) = crate::drivers::passwd::lookup(user) {
            scheduler::process::set_process_creds(pid, account.uid, account.gid);
            // Only a home that exists and is reachable is worth starting a
            // session in; a stale entry in /etc/passwd must not leave the shell
            // somewhere that cannot be resolved.
            if account.home.starts_with('/') && vfs::stat(&account.home).is_ok() {
                scheduler::process::set_process_cwd(pid, &account.home);
            }
        }

        if let Err(e) = vfs::seed_fd_table(pid, SessionConsole::new(chan.clone())) {
            // The task is still blocked and owns nothing, so undoing this is just
            // dropping what we made. It never runs, so it never becomes a zombie
            // for reap_orphans to find -- reap it here.
            scheduler::process::reap(pid);
            session::destroy(chan.id);
            return Err(e);
        }

        scheduler::unblock_task(tid);
        Ok(SessionShell { chan, pid })
    }

    /// Ends the session. The shell's next read sees EOF, `run_session` returns,
    /// and task_trampoline exits the task for us.
    ///
    /// Deliberately does not reap: the task is almost certainly still running and
    /// has not even noticed the EOF yet. Pulling its process entry now would make
    /// get_current_pid() return None underneath it and drop its remaining writes
    /// into pid 0's table. `process::reap_orphans` collects it once it is really
    /// gone.
    pub fn close(&self) {
        session::destroy(self.chan.id);
    }
}

impl Drop for SessionShell {
    fn drop(&mut self) {
        // Covers the paths that never reach an explicit close: a TCP reset that
        // strands the Connection, or the Connection being replaced by the next
        // client. Without this the task would sit forever on a channel nobody can
        // reach.
        self.close();
    }
}

pub struct Channel {
    pub local_id: u32,

    pub remote_id: u32,

    pub send_window: u32,

    pub peer_max_packet: u32,

    pub recv_window: u32,

    pub shell_started: bool,

    pub pty_cols: u32,
    pub pty_rows: u32,

    shell: Option<SessionShell>,

    /// Set when the client requests the "sftp" subsystem. Exactly one of
    /// `shell` and `sftp` is populated in practice: the two are different ways of
    /// serving the same channel and are never mixed.
    sftp: Option<crate::drivers::ssh::sftp::Sftp>,
}

impl Channel {
    pub fn new(local_id: u32, remote_id: u32, peer_window: u32, peer_max_packet: u32) -> Self {
        Self {
            local_id,
            remote_id,
            send_window: peer_window,
            peer_max_packet,
            recv_window: INITIAL_WINDOW,
            shell_started: false,
            // Zero until a `pty-req` says otherwise, which means "no terminal size
            // known" and not "80x24". A client that runs a command without asking for
            // a pty has no terminal to describe, and answering 80x24 made every such
            // session lie about a geometry nobody sent -- the same fabrication the
            // `TC_WINSIZE` design rejected, sitting in the default an arm away from it.
            pty_cols: 0,
            pty_rows: 0,
            shell: None,
            sftp: None,
        }
    }

    /// The session channel behind this SSH channel, when a shell or command is
    /// running on it.
    ///
    /// Exposed so a resize can reach the terminal without the SSH layer holding a
    /// second reference to the session or knowing how a pty is attached.
    pub fn session_chan(&self) -> Option<Arc<SessionChannel>> {
        self.shell.as_ref().map(|s| s.chan.clone())
    }

    pub fn on_request(
        &mut self,
        req_type: &[u8],
        cols: u32,
        rows: u32,
        user: &str,
        cmd: Option<&[u8]>,
        subsystem: Option<&[u8]>,
    ) -> bool {
        match req_type {
            b"pty-req" => {
                self.pty_cols = cols;
                self.pty_rows = rows;
                true
            }
            b"shell" => match SessionShell::start(self.local_id, user, self.pty_cols, self.pty_rows) {
                Ok(s) => {
                    self.shell = Some(s);
                    self.shell_started = true;
                    true
                }
                Err(_) => false,
            },
            b"exec" => {
                // Refused rather than run as an empty command: a client that asked
                // for something specific should not be given a terminal instead.
                let c = match cmd {
                    Some(c) => c,
                    None => return false,
                };
                match SessionShell::start_exec(
                    self.local_id,
                    user,
                    c,
                    self.pty_cols,
                    self.pty_rows,
                ) {
                    Ok(s) => {
                        self.shell = Some(s);
                        self.shell_started = true;
                        true
                    }
                    Err(_) => false,
                }
            }
            b"subsystem" => match subsystem {
                Some(b"sftp") => {
                    // Served in the net task rather than by a spawned process, so
                    // the channel keeps its own request/response handler.
                    self.sftp = Some(crate::drivers::ssh::sftp::Sftp::new());
                    true
                }
                // A named subsystem this server does not implement is refused
                // explicitly, which is what a client reports as unsupported.
                _ => false,
            },
            _ => false,
        }
    }

    /// True once something on this channel can produce output: a running shell,
    /// or an SFTP handler answering requests.
    pub fn ready_for_output(&self) -> bool {
        self.shell_started || self.sftp.is_some()
    }

    /// True when this channel is served by the SFTP handler rather than a shell.
    /// Such a channel has no process whose exit could signal the end of the
    /// session, so the client's EOF is what ends it.
    pub fn sftp_active(&self) -> bool {
        self.sftp.is_some()
    }

    /// True once the shell has exited on its own -- the user typed `exit`, or it
    /// died. Replaces the old "exit requested" flag: the session ends when the
    /// shell actually ends, not when it announces it will.
    ///
    /// Must use `has_exited`, not a Zombie test: reap_orphans runs on this very
    /// task and deletes the entry, so "not Zombie" and "not in the table" are both
    /// "finished" here. Reading a missing pid as still-running would mean we never
    /// send CHANNEL_CLOSE and the client hangs.
    pub fn shell_exited(&self) -> bool {
        match &self.shell {
            Some(s) => scheduler::process::has_exited(s.pid),
            None => false,
        }
    }

    pub fn has_output(&self) -> bool {
        if let Some(sf) = &self.sftp {
            return sf.has_output();
        }
        match &self.shell {
            Some(s) => s.chan.has_output(),
            None => false,
        }
    }

    /// Bytes the shell has written that are not yet framed. Diagnostic only.
    pub fn pending_output(&self) -> usize {
        if let Some(sf) = &self.sftp {
            return sf.pending_output();
        }
        match &self.shell {
            Some(s) => s.chan.pending_output(),
            None => 0,
        }
    }

    pub fn take_output(&self, max: usize) -> Vec<u8> {
        if let Some(sf) = &self.sftp {
            return sf.take_output(max);
        }
        match &self.shell {
            Some(s) => s.chan.take_output(max),
            None => Vec::new(),
        }
    }

    pub fn close_shell(&self) {
        if let Some(s) = &self.shell {
            s.close();
        }
    }

    pub fn on_data(&mut self, data: &[u8]) -> KResult<Option<u32>> {
        if let Some(sf) = &mut self.sftp {
            sf.on_data(data);
        } else if let Some(s) = &self.shell {
            let _ = s.chan.push_input(data);
        }

        self.recv_window = self.recv_window.saturating_sub(data.len() as u32);
        if self.recv_window < WINDOW_ADJUST_THRESHOLD {
            let add = INITIAL_WINDOW - self.recv_window;
            self.recv_window = self.recv_window.saturating_add(add);
            Ok(Some(add))
        } else {
            Ok(None)
        }
    }

    pub fn add_send_window(&mut self, bytes: u32) {
        self.send_window = self.send_window.saturating_add(bytes);
    }
}

fn ssh_shell_entry(arg: usize) {
    let sess = session::get(arg as u32);
    let exec = sess.as_ref().and_then(|c| c.exec_command());
    let user = sess.as_ref().and_then(|c| c.user.clone());
    // The home travels with the session because the shell composes its own
    // environment: `sh` has no /etc/passwd parser and reads HOME from its own
    // table, so a session that does not pass it reports the built-in default
    // whatever account it is running under.
    let home = user
        .as_deref()
        .and_then(crate::drivers::passwd::lookup)
        .map(|a| a.home);
    let is_exec = exec.is_some();
    let exit_code = match exec {
        // One command, then done. Falling back to an interactive session here would
        // hand a client that asked for a command an open terminal it never asked
        // for and cannot close from its end.
        Some(cmd) => crate::shell::run_userland_exec(&cmd, user.as_deref(), home.as_deref()),
        None => crate::shell::run_userland_at("sh", user.as_deref(), home.as_deref()),
    };
    if exit_code < 0 && !is_exec {
        crate::shell::run_session_at(user.as_deref(), home.as_deref());
    }
}
