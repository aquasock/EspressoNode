#![allow(dead_code)]

use super::task::Tid;
use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;
use alloc::collections::BTreeMap;

pub type Pid = u32;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ProcessState {
    Running,
    /// Alive, but not scheduled: the job is suspended.
    ///
    /// Distinct from `Zombie` because a stopped process has not finished, cannot be
    /// reaped, and can be resumed. Keeping it out of `Zombie` is what makes `wait`
    /// able to *report* a stop without consuming it, which is the whole mechanism a
    /// shell needs to say "stopped" and later run `fg`.
    Stopped,
    Zombie,
}

pub struct Process {
    pub pid: Pid,
    pub parent_pid: Option<Pid>,
    pub pgid: Pid,
    pub main_task: Tid,
    pub name: String,
    pub state: ProcessState,
    pub exit_code: i32,
    pub children: Vec<Pid>,

    /// The PSRAM slot this program's image occupies, for user processes.
    ///
    /// Replaces the old `elf_load_addr`/`elf_size` pair: nothing is allocated on
    /// the heap any more, the loader takes a slot out of the reserved region and
    /// whoever reaps the process hands it back. If this is not returned the slot is
    /// gone for the rest of the boot -- there are 32.
    pub slot: Option<crate::mm::psram_exec::SlotIndex>,

    /// Working directory. Per process, not global: two sessions must be able to
    /// `cd` independently, and a child has to inherit its parent's cwd the way it
    /// inherits the fd table.
    ///
    /// Private, like `by_tid` and for the same reason. It has two writers -- `cwd_set`
    /// and `register_process`, which seeds it from the parent -- and once the VFS
    /// resolves relative paths against it, "this string is absolute and normalized"
    /// stops being a nicety and becomes something every path in the kernel depends on.
    /// An invariant with two writers is only as good as the discipline of the second;
    /// an invariant whose field cannot be named from outside this module has no third.
    ///
    /// It costs nothing: the only readers were already in here.
    cwd: String,
    root_dir: String,
    pub uid: u16,
    pub gid: u16,
    pub umask: u16,
    pub nice: i8,
    pub session_id: u32,

    pub pending_signals: u32,
    /// The signal that suspended this process, once `state` is `Stopped`.
    ///
    /// A shell reports it (`Stopped (signal)`), and `SIGCONT` clears it. Zero when
    /// the process is not stopped.
    pub stop_signal: i32,
    pub signal_handlers: [usize; 32],
    pub signal_restorers: [usize; 32],
    pub saved_signal_context: Option<esp_hal::xtensa_lx_rt::exception::Context>,
}

unsafe impl Send for Process {}
unsafe impl Sync for Process {}

pub struct ProcessTable {
    pub table: BTreeMap<Pid, Process>,

    /// tid -> pid, the reverse of `Process::main_task`.
    ///
    /// Private, and inside ProcessTable rather than beside it, on purpose. Seven
    /// places used to walk `table` looking for `main_task == current_tid` -- an O(n)
    /// scan under a Mutex that disables interrupts, on the syscall path. A second
    /// `static` map would have fixed the cost and left the two free to drift, with a
    /// lock order to remember. Behind the same guard, mutated by the same methods,
    /// and unnameable from outside this module, they cannot.
    by_tid: BTreeMap<Tid, Pid>,

    pub next_pid: u32,
}

impl ProcessTable {
    /// The pid owning `tid`, if any.
    ///
    /// Takes the tid rather than reading it, so the caller keeps the existing lock
    /// order: `scheduler::current()` locks SCHED, and doing that from in here would
    /// nest PROCESS_TABLE -> SCHED on every syscall.
    pub fn pid_of_tid(&self, tid: Tid) -> Option<Pid> {
        self.by_tid.get(&tid).copied()
    }

    fn insert_process(&mut self, proc: Process) {
        self.by_tid.insert(proc.main_task, proc.pid);
        self.table.insert(proc.pid, proc);
    }

    /// Removes a process and returns it. The only way out of the table: both maps
    /// move together or neither does.
    fn remove_process(&mut self, pid: Pid) -> Option<Process> {
        let proc = self.table.remove(&pid)?;
        self.by_tid.remove(&proc.main_task);
        if let Some(parent) = proc.parent_pid {
            if let Some(p) = self.table.get_mut(&parent) {
                p.children.retain(|c| *c != pid);
            }
        }
        let reparent_to_init = pid != 1 && self.table.contains_key(&1);
        for &child_pid in &proc.children {
            if let Some(child_proc) = self.table.get_mut(&child_pid) {
                child_proc.parent_pid = if reparent_to_init { Some(1) } else { None };
            }
        }
        if reparent_to_init {
            if let Some(init_proc) = self.table.get_mut(&1) {
                for &child_pid in &proc.children {
                    if !init_proc.children.contains(&child_pid) {
                        init_proc.children.push(child_pid);
                    }
                }
            }
        }
        Some(proc)
    }
}

pub static PROCESS_TABLE: Mutex<ProcessTable> = Mutex::new(ProcessTable {
    table: BTreeMap::new(),
    by_tid: BTreeMap::new(),
    next_pid: 1,
});

pub fn get_current_pid() -> Option<Pid> {
    let tid = super::current();
    PROCESS_TABLE.lock().pid_of_tid(tid)
}

/// Detaches an exited child of `parent` and returns (pid, exit code, slot).
///
/// Exists so that sys_wait does not reach into the table itself. It was the one
/// place outside this module that removed a process, which made `by_tid` an
/// invariant maintained by discipline instead of by construction.
pub fn take_zombie_child(parent: Pid) -> Option<(Pid, i32, Option<crate::mm::psram_exec::SlotIndex>)> {
    take_zombie_child_matching(parent, 0)
}

pub fn take_zombie_child_matching(
    parent: Pid,
    target_pid: Pid,
) -> Option<(Pid, i32, Option<crate::mm::psram_exec::SlotIndex>)> {
    let mut pt = PROCESS_TABLE.lock();
    let child = pt
        .table
        .get(&parent)?
        .children
        .iter()
        .copied()
        .find(|&c| {
            (target_pid == 0 || c == target_pid)
                && pt
                    .table
                    .get(&c)
                    .map(|p| p.state == ProcessState::Zombie)
                    .unwrap_or(false)
        })?;
    let proc = pt.remove_process(child)?;
    Some((proc.pid, proc.exit_code, proc.slot))
}

/// Whether `parent` has any children (or `target_pid` specifically when non-zero) left to wait for.
pub fn has_matching_child(parent: Pid, target_pid: Pid) -> bool {
    PROCESS_TABLE
        .lock()
        .table
        .get(&parent)
        .map(|p| {
            if target_pid == 0 {
                !p.children.is_empty()
            } else {
                p.children.contains(&target_pid)
            }
        })
        .unwrap_or(false)
}

/// The PSRAM slot of the calling process, if it has one. Kernel tasks do not.
pub fn current_slot() -> Option<crate::mm::psram_exec::SlotIndex> {
    let tid = super::current();
    let pt = PROCESS_TABLE.lock();
    let pid = pt.pid_of_tid(tid)?;
    pt.table.get(&pid)?.slot
}

/// Whether `parent` has any children left to wait for.
pub fn has_children(parent: Pid) -> bool {
    PROCESS_TABLE
        .lock()
        .table
        .get(&parent)
        .map(|p| !p.children.is_empty())
        .unwrap_or(false)
}

pub fn register_process(
    name: &str,
    tid: Tid,
    is_user: bool,
    slot: Option<crate::mm::psram_exec::SlotIndex>,
) -> Pid {
    // Outside the lock: scheduler::current() takes SCHED, and this used to call it
    // while holding PROCESS_TABLE -- nesting the two for no reason.
    let current_tid = super::current();

    let mut pt = PROCESS_TABLE.lock();
    let pid = pt.next_pid;
    pt.next_pid += 1;

    // The cwd's second writer. It does not validate, and does not need to: both of its
    // sources are already valid. "/" is, and a parent's cwd is whatever cwd_set last
    // normalized into it -- or, inductively, what ITS parent was registered with. The
    // base case is every process with no parent, which gets the literal.
    //
    // That argument only holds while `cwd_set` and this are the only two writers, which
    // is what the private field buys and why it is private.
    //
    // Note this cannot call cwd_set to reuse its validation even if it wanted to: the
    // guard is already held here, and cwd_set takes it again.
    let parent_pid = pt.pid_of_tid(current_tid);
    let parent_ref = parent_pid.and_then(|p| pt.table.get(&p));
    let pgid = parent_ref.map(|p| p.pgid).unwrap_or(pid);
    let cwd = parent_ref
        .map(|p| p.cwd.clone())
        .unwrap_or_else(|| String::from("/"));
    let root_dir = parent_ref
        .map(|p| p.root_dir.clone())
        .unwrap_or_else(|| String::from("/"));
    let uid = parent_ref.map(|p| p.uid).unwrap_or(0);
    let gid = parent_ref.map(|p| p.gid).unwrap_or(0);
    let umask = parent_ref.map(|p| p.umask).unwrap_or(0o022);
    let nice = parent_ref.map(|p| p.nice).unwrap_or(0);
    let session_id = parent_ref.map(|p| p.session_id).unwrap_or(0);

    let proc = Process {
        pid,
        parent_pid,
        pgid,
        main_task: tid,
        name: String::from(name),
        state: ProcessState::Running,
        exit_code: 0,
        children: Vec::new(),
        slot,
        cwd,
        root_dir,
        uid,
        gid,
        umask,
        nice,
        session_id,
        pending_signals: 0,
        stop_signal: 0,
        signal_handlers: [0; 32],
        signal_restorers: [0; 32],
        saved_signal_context: None,
    };

    pt.insert_process(proc);

    if let Some(p) = parent_pid {
        if let Some(parent_proc) = pt.table.get_mut(&p) {
            parent_proc.children.push(pid);
        }

        crate::vfs::clone_fd_table(p, pid);
    }

    if is_user {
        super::set_task_user(tid, true);
    }

    pid
}

pub fn get_pgid(pid: Pid) -> Option<Pid> {
    PROCESS_TABLE.lock().table.get(&pid).map(|p| p.pgid)
}

pub fn set_pgid(pid: Pid, pgid: Pid) -> KResult<()> {
    let mut pt = PROCESS_TABLE.lock();
    if let Some(proc) = pt.table.get_mut(&pid) {
        proc.pgid = pgid;
        Ok(())
    } else {
        Err(KError::NotFound)
    }
}

/// The calling process's working directory, or None if the caller has no process.
///
/// The None is the point. Plenty of kernel code runs on a task with no process entry
/// -- the boot code, the net task, the heartbeat -- and those tasks DO resolve paths:
/// the net task reads /etc/passwd on every SSH password attempt, and the boot task
/// writes /bin and /etc. Today that is harmless because every one of those paths is an
/// absolute literal and normalize rejects anything else outright, so "what is the cwd
/// of a task with no process" never gets asked.
///
/// Once the VFS resolves relative paths, it gets asked on every call, and answering
/// "/" would be a silent lie: a relative path from the net task would quietly read
/// some file under the root instead of failing. So the question has an answer that
/// means "there isn't one", and the VFS turns that into InvalidArgument -- exactly
/// what those callers get today.
pub fn cwd_of_caller() -> Option<String> {
    let pid = get_current_pid()?;
    PROCESS_TABLE.lock().table.get(&pid).map(|p| p.cwd.clone())
}

pub fn caller_paths() -> Option<(String, String)> {
    let pid = get_current_pid()?;
    PROCESS_TABLE
        .lock()
        .table
        .get(&pid)
        .map(|p| (p.cwd.clone(), p.root_dir.clone()))
}

pub fn caller_creds() -> (u16, u16) {
    match get_current_pid() {
        Some(pid) => PROCESS_TABLE
            .lock()
            .table
            .get(&pid)
            .map(|p| (p.uid, p.gid))
            .unwrap_or((0, 0)),
        None => (0, 0),
    }
}

pub const fn nice_to_prio(nice: i8) -> u8 {
    let p = 20i32 - (nice as i32);
    if p < 1 {
        1
    } else if p > 40 {
        40
    } else {
        p as u8
    }
}

pub fn caller_nice() -> i8 {
    match get_current_pid() {
        Some(pid) => PROCESS_TABLE
            .lock()
            .table
            .get(&pid)
            .map(|p| p.nice)
            .unwrap_or(0),
        None => 0,
    }
}

pub fn caller_umask() -> u16 {
    match get_current_pid() {
        Some(pid) => PROCESS_TABLE
            .lock()
            .table
            .get(&pid)
            .map(|p| p.umask)
            .unwrap_or(0o022),
        None => 0o022,
    }
}

pub fn set_caller_umask(new_mask: u16) -> u16 {
    let masked = new_mask & 0o0777;
    match get_current_pid() {
        Some(pid) => {
            let mut pt = PROCESS_TABLE.lock();
            if let Some(proc) = pt.table.get_mut(&pid) {
                let old = proc.umask;
                proc.umask = masked;
                old
            } else {
                0o022
            }
        }
        None => 0o022,
    }
}

pub fn get_process_nice(target_pid: Pid) -> KResult<i8> {
    let resolved = if target_pid == 0 {
        get_current_pid().ok_or(KError::NotFound)?
    } else {
        target_pid
    };
    PROCESS_TABLE
        .lock()
        .table
        .get(&resolved)
        .map(|p| p.nice)
        .ok_or(KError::NotFound)
}

pub fn set_process_nice(target_pid: Pid, req_nice: i8) -> KResult<()> {
    let caller_pid = get_current_pid();
    let clamped = req_nice.clamp(-20, 19);
    let target = if target_pid == 0 {
        caller_pid.ok_or(KError::NotFound)?
    } else {
        target_pid
    };

    // Preserve lock ordering: inspect/mutate PROCESS_TABLE first, drop it, then update SCHED.
    let tid = {
        let mut pt = PROCESS_TABLE.lock();
        let caller_uid = caller_pid
            .and_then(|cp| pt.table.get(&cp))
            .map(|p| p.uid)
            .unwrap_or(0);
        let proc = pt.table.get_mut(&target).ok_or(KError::NotFound)?;
        if caller_uid != 0 {
            if proc.uid != caller_uid || clamped < proc.nice {
                return Err(KError::PermissionDenied);
            }
        }
        proc.nice = clamped;
        proc.main_task
    };
    super::set_task_priority(tid, nice_to_prio(clamped));
    Ok(())
}

pub fn process_cwd(pid: Pid) -> Option<String> {
    PROCESS_TABLE.lock().table.get(&pid).map(|p| {
        if p.root_dir == "/" || p.root_dir.is_empty() {
            p.cwd.clone()
        } else if let Some(rel) = p.cwd.strip_prefix(&p.root_dir) {
            if rel.is_empty() {
                String::from("/")
            } else {
                String::from(rel)
            }
        } else {
            String::from("/")
        }
    })
}

pub fn fault_caller_info() -> (Pid, u16, String) {
    let tid = super::current();
    let pt = PROCESS_TABLE.lock();
    if let Some(pid) = pt.pid_of_tid(tid) {
        if let Some(p) = pt.table.get(&pid) {
            return (pid, p.uid, p.name.clone());
        }
    }
    (0, 0, String::from("user"))
}

/// Resumes a stopped process, reporting whether it was stopped at all.
///
/// The counterpart to the `SIGSTOP`/`SIGTSTP` default. Unblocking the task is what
/// makes the process run again; clearing `stop_signal` is what makes a later `wait`
/// stop reporting it as suspended. Both matter: leaving the state alone would make a
/// resumed process look stopped to every observer.
pub fn continue_process(pid: Pid) -> KResult<()> {
    let mut pt = PROCESS_TABLE.lock();
    let proc = pt.table.get_mut(&pid).ok_or(KError::NotFound)?;
    if proc.state == ProcessState::Zombie {
        // Signalling a dead process is not an error worth raising: any delivery
        // races with exit, and a `SIGCONT` that arrives a moment late is ordinary.
        return Ok(());
    }
    proc.state = ProcessState::Running;
    proc.stop_signal = 0;
    let main_task = proc.main_task;
    drop(pt);
    super::unblock_task(main_task);
    Ok(())
}

/// Reports a stopped child without consuming it, and clears the record.
///
/// Returns `(pid, stop_signal)`. The stop is cleared as it is reported because a
/// shell that has been told once should not be told again on the next `wait`; the
/// process itself is untouched and still stopped, so a second `wait` blocks until
/// something new happens rather than repeating the old news.
pub fn take_stopped_child_matching(parent: Pid, target_pid: Pid) -> Option<(Pid, i32)> {
    let mut pt = PROCESS_TABLE.lock();
    let child = pt.table.get(&parent)?.children.iter().copied().find(|&c| {
        (target_pid == 0 || c == target_pid)
            && pt
                .table
                .get(&c)
                .map(|p| p.state == ProcessState::Stopped && p.stop_signal != 0)
                .unwrap_or(false)
    })?;
    let proc = pt.table.get_mut(&child)?;
    let sig = proc.stop_signal;
    proc.stop_signal = 0;
    Some((child, sig))
}

pub fn terminate_current_on_fault(code: i32) {
    let current_tid = super::current();
    super::mark_zombie(code);
    let parent_to_wake = {
        let mut pt = PROCESS_TABLE.lock();
        let current_pid = pt.pid_of_tid(current_tid);
        let parent_pid = match current_pid.and_then(|pid| pt.table.get_mut(&pid)) {
            Some(proc) => {
                proc.state = ProcessState::Zombie;
                proc.exit_code = code;
                proc.parent_pid
            }
            None => None,
        };
        parent_pid
            .and_then(|p| pt.table.get(&p))
            .map(|p| p.main_task)
    };
    if let Some(parent_tid) = parent_to_wake {
        super::unblock_task(parent_tid);
    }
    super::set_need_resched();
}

pub fn set_caller_creds(uid: u16, gid: u16) -> KResult<()> {
    let pid = get_current_pid().ok_or(KError::NotFound)?;
    let mut pt = PROCESS_TABLE.lock();
    let proc = pt.table.get_mut(&pid).ok_or(KError::NotFound)?;
    if proc.uid != 0 && (proc.uid != uid || proc.gid != gid) {
        return Err(KError::PermissionDenied);
    }
    proc.uid = uid;
    proc.gid = gid;
    Ok(())
}

pub fn get_ppid(pid: Pid) -> Pid {
    PROCESS_TABLE
        .lock()
        .table
        .get(&pid)
        .and_then(|p| p.parent_pid)
        .unwrap_or(0)
}

pub fn set_process_session(pid: Pid, sid: u32) {
    if let Some(proc) = PROCESS_TABLE.lock().table.get_mut(&pid) {
        proc.session_id = sid;
    }
}

/// Applies an account's credentials to a process that has none of its own.
///
/// The only caller is the SSH session spawn. A session is registered by the net
/// task, which has no account to inherit from, so `register_process` hands the
/// shell the root defaults it applies to any parentless process. This is where
/// the authenticated account's uid and gid are put in their place.
///
/// It deliberately does not go through `set_caller_creds`: that is the syscall
/// path and asks whether the *caller* may make the change, which is a question
/// with no meaning here. The kernel is the one making it, on a process that has
/// not run yet.
pub fn set_process_creds(pid: Pid, uid: u16, gid: u16) {
    if let Some(proc) = PROCESS_TABLE.lock().table.get_mut(&pid) {
        proc.uid = uid;
        proc.gid = gid;
    }
}

/// Sets the working directory of a process that has not started yet.
///
/// Same caller and same reason as `set_process_creds`: `cwd_set` acts on the
/// *current* process, and the current process here is the net task, not the
/// shell being prepared. The path is used as given -- the caller resolves it
/// and checks that it exists first.
pub fn set_process_cwd(pid: Pid, cwd: &str) {
    if let Some(proc) = PROCESS_TABLE.lock().table.get_mut(&pid) {
        proc.cwd.clear();
        proc.cwd.push_str(cwd);
    }
}

pub fn caller_session_id() -> u32 {
    match get_current_pid() {
        Some(pid) => PROCESS_TABLE
            .lock()
            .table
            .get(&pid)
            .map(|p| p.session_id)
            .unwrap_or(0),
        None => 0,
    }
}

pub fn has_pending_signals(pid: Pid) -> bool {
    PROCESS_TABLE
        .lock()
        .table
        .get(&pid)
        .map(|p| p.pending_signals != 0)
        .unwrap_or(false)
}

pub fn root_set(path: &str) -> KResult<()> {
    let norm = crate::vfs::mount::normalize(path)?;
    let inode = crate::vfs::mount::resolve(&norm)?;
    if inode.kind() != crate::vfs::InodeKind::Dir {
        return Err(KError::NotADirectory);
    }

    let pid = get_current_pid().ok_or(KError::NotFound)?;
    let mut pt = PROCESS_TABLE.lock();
    let proc = pt.table.get_mut(&pid).ok_or(KError::NotFound)?;
    if proc.uid != 0 {
        return Err(KError::PermissionDenied);
    }
    proc.root_dir.clear();
    proc.root_dir.push_str(&norm);
    let inside = if norm == "/" {
        true
    } else {
        proc.cwd == norm
            || (proc.cwd.starts_with(&norm)
                && proc.cwd.as_bytes().get(norm.len()) == Some(&b'/'))
    };
    if !inside {
        proc.cwd = norm;
    }
    Ok(())
}

/// The calling process's working directory, visible relative to its `root_dir`.
pub fn cwd_get() -> String {
    match caller_paths() {
        Some((cwd, root)) => {
            if root == "/" || root.is_empty() {
                cwd
            } else if let Some(rel) = cwd.strip_prefix(&root) {
                if rel.is_empty() {
                    String::from("/")
                } else {
                    String::from(rel)
                }
            } else {
                String::from("/")
            }
        }
        None => String::from("/"),
    }
}

/// Sets the calling process's working directory, normalizing and validating `path`.
///
/// This used to take an already-absolute path on trust, documented and unenforced.
/// That was survivable while the cwd was a shell-local nicety: a bad one made `pwd`
/// lie and nothing else. It stops being survivable when the VFS resolves relative
/// paths against it, because then it is an input to every path resolution in the
/// kernel -- and it would fail open, not closed. `mount::resolve` never re-checks
/// absoluteness after normalize, and `split_components` splits "tmp/foo" into exactly
/// the same components as "/tmp/foo", so a relative cwd would resolve against the root
/// and silently hit the wrong file rather than erroring.
///
/// The normalize MUST stay outside the lock. It reads as a stylistic choice today and
/// it is not: once normalize consults the cwd for relative paths, it calls
/// `cwd_of_caller`, which takes PROCESS_TABLE. Doing that under this function's own
/// guard is same-lock reentry, and this Mutex answers that by wedging the core with
/// interrupts off -- no panic, no message. The guard is bound to a name rather than
/// left as an `if let` scrutinee temporary for the same reason: so that its lifetime
/// is something you can see instead of something you have to know.
pub fn cwd_set(path: &str) -> KResult<()> {
    // Outside the lock. Not a style preference -- see above.
    let norm = crate::vfs::mount::normalize(path)?;
    debug_assert!(
        norm.starts_with('/'),
        "normalize returned a relative path; the cwd would resolve against the root"
    );

    let pid = get_current_pid().ok_or(KError::NotFound)?;
    let mut pt = PROCESS_TABLE.lock();
    let proc = pt.table.get_mut(&pid).ok_or(KError::NotFound)?;
    proc.cwd.clear();
    proc.cwd.push_str(&norm);
    Ok(())
}

/// Reports whether `pid` is finished: either sitting Zombie, or already reaped.
///
/// A missing entry means gone, NOT running. Pids are handed out monotonically
/// (`next_pid += 1`) and never reused within a boot, so an absent pid can only be
/// one that has already been cleaned up. Answering "false" there would conflate
/// "still running" with "long gone" -- and since `reap_orphans` is what removes
/// the entry, anything polling for a session to end would poll forever.
pub fn has_exited(pid: Pid) -> bool {
    PROCESS_TABLE
        .lock()
        .table
        .get(&pid)
        .map(|p| p.state == ProcessState::Zombie)
        .unwrap_or(true)
}

/// Drops a process nobody will ever wait() for, releasing its fd table.
///
/// sys_wait only reaps children of a caller that has a pid of its own. Session
/// shells are spawned by the net task, which has none, so their processes get
/// parent_pid = None and would sit Zombie forever -- and the fd table holds the
/// session's Arc<SessionChannel>, so the channel would never be freed either.
/// The spawner reaps them explicitly instead.
///
/// Only call this once the task is actually gone (see `is_zombie`). Removing a
/// live task's process entry would make get_current_pid() return None for it, and
/// its next fd operation would silently fall through to pid 0's table.
pub fn reap(pid: Pid) {
    // Both maps and the parent's child list move together inside remove_process; the
    // guard is released before the cleanup below, which takes other locks.
    let slot = PROCESS_TABLE.lock().remove_process(pid).and_then(|p| p.slot);

    // Give the image's slot back. There are 32, so leaking one per exec would run
    // the system out of them without ever reporting anything.
    if let Some(s) = slot {
        crate::mm::psram_exec::slot_free(s);
    }
    crate::vfs::cleanup_process_fds(pid);
}

/// Reaps every exited process that nobody can wait() for.
///
/// sys_wait only reaps children of a caller that has a pid, so a process with
/// parent_pid = None has no possible waiter -- its entry and its fd table would
/// live forever, and an SSH session's table holds the last Arc to its channel.
/// Rather than chase every path a session can die on (clean logout, client
/// CHANNEL_CLOSE, a TCP reset that strands the Connection, a failure halfway
/// through setup), sweep for the one condition they all end in.
///
/// Safe against a live task only because of the order today's exit path runs in:
/// `scheduler::exit` marks the TASK Zombie before invoking the Exit syscall that
/// marks the PROCESS Zombie, and every exit goes through task_trampoline. A direct
/// sys_exit syscall reverses that -- syscall/handler.rs marks the process Zombie
/// about twenty lines before the task -- so this sweep could reap a process whose
/// task is still running, and its next fd operation would fall through to pid 0's
/// table. Move mark_zombie above the process update there before exposing sys_exit
/// to userland.
pub fn reap_orphans() {
    let dead: Vec<Pid> = {
        let pt = PROCESS_TABLE.lock();
        pt.table
            .iter()
            .filter(|(_, p)| p.state == ProcessState::Zombie && p.parent_pid.is_none())
            .map(|(&pid, _)| pid)
            .collect()
    };
    for pid in dead {
        reap(pid);
    }
}

pub fn check_signals(save_frame: &mut esp_hal::xtensa_lx_rt::exception::Context) -> bool {
    if !super::current_task_is_user() {
        return false;
    }
    if !crate::mm::psram_exec::is_ibus(save_frame.PC, 1) {
        return false;
    }

    let current_tid = super::current();
    let mut pt = PROCESS_TABLE.lock();

    let current_pid = pt.pid_of_tid(current_tid);

    let pid = match current_pid {
        Some(p) => p,
        None => return false,
    };

    let proc = match pt.table.get_mut(&pid) {
        Some(p) => p,
        None => return false,
    };
    if proc.pending_signals == 0 {
        return false;
    }

    let mut sig = 0;
    for s in 1..32 {
        if (proc.pending_signals & (1 << s)) != 0 {
            sig = s;
            break;
        }
    }

    if sig == 0 {
        return false;
    }

    proc.pending_signals &= !(1 << sig);

    let handler = proc.signal_handlers[sig];
    let restorer = proc.signal_restorers[sig];

    if handler == 0 {
        // Default actions for the signals that terminate. SIGQUIT belongs here
        // alongside SIGINT: POSIX makes its default "terminate and dump core", and
        // leaving it out meant a `^\` at a terminal did nothing at all, which reads
        // as a broken terminal rather than an unimplemented default.
        // Suspension. Unlike the terminating defaults this does not end anything, so
        // it cannot be handled the same way: the task stays in the table, blocked and
        // resumable, and the parent is woken so a shell can report it.
        //
        // SIGSTOP and SIGTSTP differ only in whether they can be caught, and both are
        // delivered here because a process that installed a handler for SIGTSTP has
        // already taken the earlier branch.
        if sig == 19 || sig == 20 {
            proc.state = ProcessState::Stopped;
            proc.stop_signal = sig as i32;
            let main_task = proc.main_task;
            let parent_task = proc
                .parent_pid
                .and_then(|p| pt.table.get(&p))
                .map(|p| p.main_task);
            drop(pt);
            super::block_task(main_task);
            if let Some(t) = parent_task {
                super::unblock_task(t);
            }
            return true;
        }
        if sig == 9 || sig == 2 || sig == 3 || sig == 15 {
            drop(pt);
            // Terminate in place and switch away, the way the fault path does,
            // rather than calling `scheduler::exit`.
            //
            // This used to call `exit`, which marks the task zombie and then invokes
            // the Exit syscall -- a *nested* trap taken from inside this trap's
            // return path. The nested trap reaches its own `preempt_switch` while the
            // outer frame is still on the dying task's stack, and the result was a
            // stale `current`: the scheduler printed "current was N but the CPU is on
            // M's stack - correcting" and repaired itself, once per `^C`. Repeated,
            // the board reset. The repair kept it alive, which is why this looked
            // like noise instead of a fault until it was run several times in a row.
            //
            // One trap now does one switch, and `save_frame` carries the new task's
            // context back out to the exception return, exactly as the fault branch
            // above relies on.
            terminate_current_on_fault(-(sig as i32));
            super::preempt_switch(save_frame);
            return true;
        }
        return false;
    }

    if proc.saved_signal_context.is_some() {
        return false;
    }

    proc.saved_signal_context = Some(*save_frame);

    save_frame.PC = handler as u32;
    save_frame.A2 = sig as u32;
    save_frame.A0 = restorer as u32;

    true
}
