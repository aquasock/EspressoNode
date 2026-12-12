#![allow(dead_code)]

use alloc::collections::BTreeMap;

use crate::arch::xtensa::context::{self, Context};
use crate::arch::xtensa::interrupts;
use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

pub mod core_sync;
pub mod policy;
pub mod process;
pub mod task;

use task::{Task, TaskState, Tid};

const QUANTUM_TICKS: u32 = 5;

const IDLE_TID: Tid = 0;

pub const PRIO_DEFAULT: u8 = 20;

pub fn set_task_priority(tid: Tid, prio: u8) {
    let clamped = prio.clamp(1, 40);
    let _ = with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            t.priority = clamped;
        }
    });
}

pub fn task_stack_bounds(tid: Tid) -> Option<(usize, usize)> {
    with_sched(|s| {
        s.tasks
            .get(&tid)
            .map(|t| (t.stack_base as usize, t.stack_base as usize + t.stack_size))
    })
    .flatten()
}

struct Scheduler {
    tasks: BTreeMap<Tid, Box<Task>>,

    ready: Vec<Tid>,

    current: Tid,

    idle: Tid,

    next_tid: Tid,

    slice_remaining: u32,

    #[cfg(feature = "smp")]
    current1: Tid,

    #[cfg(feature = "smp")]
    idle1: Tid,
}

impl Scheduler {
    fn ctx_ptr(&self, tid: Tid) -> Option<*const Context> {
        self.tasks.get(&tid).map(|t| &t.context as *const Context)
    }

    fn ctx_ptr_mut(&mut self, tid: Tid) -> Option<*mut Context> {
        self.tasks
            .get_mut(&tid)
            .map(|t| &mut t.context as *mut Context)
    }

    fn reap_zombies_except(&mut self, keep: Tid) {
        let mut dead: Vec<Tid> = Vec::new();
        for (tid, t) in self.tasks.iter() {
            if t.state == TaskState::Zombie && *tid != keep {
                #[cfg(feature = "smp")]
                {
                    if *tid == self.current || *tid == self.current1 {
                        continue;
                    }
                }
                dead.push(*tid);
            }
        }
        for tid in dead {
            self.ready.retain(|x| *x != tid);

            self.tasks.remove(&tid);
        }
    }
}

static SCHED: Mutex<Option<Scheduler>> = Mutex::new(None);

use core::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

static NEED_RESCHED: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

static RESTART_SYSCALL: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

pub fn set_restart_syscall() {
    let core = core_id();
    RESTART_SYSCALL[core].store(true, Ordering::Relaxed);
}

pub fn take_restart_syscall() -> bool {
    let core = core_id();
    RESTART_SYSCALL[core].swap(false, Ordering::Relaxed)
}

pub fn set_need_resched() {
    let core = core_id();
    NEED_RESCHED[core].store(true, Ordering::Relaxed);
}

pub fn set_need_resched_core(core: usize) {
    if core < 2 {
        NEED_RESCHED[core].store(true, Ordering::Relaxed);
    }
}

pub fn clear_need_resched() {
    let core = core_id();
    NEED_RESCHED[core].store(false, Ordering::Relaxed);
}

pub fn need_resched() -> bool {
    let core = core_id();
    NEED_RESCHED[core].load(Ordering::Relaxed)
}

fn with_sched<R>(f: impl FnOnce(&mut Scheduler) -> R) -> Option<R> {
    interrupts::critical_section(|| {
        let mut guard = SCHED.lock();
        guard.as_mut().map(f)
    })
}

/// Reporte de watermark de pila de todas las tasks (D-10), como texto para /proc/stacks.
/// Recoge los datos bajo el lock SCHED (solo lecturas de memoria + clones de nombre) y
/// formatea FUERA del lock, para minimizar el tiempo con interrupciones apagadas.
pub fn stacks_report() -> String {
    let rows: Vec<(Tid, Option<u32>, String, TaskState, usize, usize)> = with_sched(|s| {
        s.tasks
            .iter()
            .map(|(tid, t)| (*tid, t.name.clone(), t.state, t.stack_high_water(), t.stack_size))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default()
    .into_iter()
    .map(|(tid, name, state, used, size)| {
        let pid = crate::scheduler::process::PROCESS_TABLE.lock().pid_of_tid(tid);
        (tid, pid, name, state, used, size)
    })
    .collect();

    let mut out = String::from("pid\ttid\tname\tstate\tused\tsize\tfree\n");
    for (tid, pid, name, state, used, size) in rows {
        let st = match state {
            TaskState::Ready => "ready",
            TaskState::Running => "run",
            TaskState::Blocked => "blocked",
            TaskState::Zombie => "zombie",
        };
        let pid_str = match pid {
            Some(p) => alloc::format!("{}", p),
            None => String::from("-"),
        };
        out.push_str(&alloc::format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            pid_str,
            tid,
            name,
            st,
            used,
            size,
            size.saturating_sub(used)
        ));
    }
    out
}

pub fn init() {
    interrupts::critical_section(|| {
        let mut guard = SCHED.lock();
        if guard.is_some() {
            return;
        }
        let mut sched = Scheduler {
            tasks: BTreeMap::new(),
            ready: Vec::new(),
            current: IDLE_TID,
            idle: IDLE_TID,
            next_tid: IDLE_TID + 1,
            slice_remaining: QUANTUM_TICKS,
            #[cfg(feature = "smp")]
            current1: IDLE_TID,
            #[cfg(feature = "smp")]
            idle1: IDLE_TID,
        };

        if let Ok(idle) = Task::new(
            IDLE_TID,
            "idle",
            idle_entry,
            0,
            layout::DEFAULT_STACK_SIZE,
            0,
            false,
        ) {
            let mut t = idle;
            t.affinity = Some(0);
            sched.tasks.insert(IDLE_TID, t);
        }

        #[cfg(feature = "smp")]
        {
            let idle1_tid = sched.next_tid;
            sched.next_tid += 1;
            if let Ok(idle1) = Task::new(
                idle1_tid,
                "idle1",
                idle_entry,
                0,
                layout::DEFAULT_STACK_SIZE,
                0,
                false,
            ) {
                let mut t = idle1;
                t.affinity = Some(1);
                sched.tasks.insert(idle1_tid, t);
            }
            sched.idle1 = idle1_tid;
            sched.current1 = idle1_tid;
        }

        *guard = Some(sched);
    });
}

pub fn spawn(
    name: &str,
    entry: fn(usize),
    arg: usize,
    stack_size: usize,
    priority: u8,
    is_user: bool,
) -> KResult<Tid> {
    spawn_inner(name, entry, arg, stack_size, priority, is_user, false)
}

/// Creates the task in `Blocked` and does not queue it, so the caller can finish
/// setting it up before it can be scheduled. Pair with `unblock_task`.
///
/// `spawn` queues the task immediately, which means it can run before the caller
/// has registered its pid. A task without a pid falls back to pid 0 in every fd
/// operation (see `vfs::write`), so anything that must own its own fd table has
/// to be created blocked, registered, and only then unblocked.
pub fn spawn_blocked(
    name: &str,
    entry: fn(usize),
    arg: usize,
    stack_size: usize,
    priority: u8,
    is_user: bool,
) -> KResult<Tid> {
    spawn_inner(name, entry, arg, stack_size, priority, is_user, true)
}

fn spawn_inner(
    name: &str,
    entry: fn(usize),
    arg: usize,
    stack_size: usize,
    priority: u8,
    is_user: bool,
    start_blocked: bool,
) -> KResult<Tid> {
    let reserved = with_sched(|s| match s.next_tid.checked_add(1) {
        Some(next) => {
            let tid = s.next_tid;
            s.next_tid = next;
            Ok(tid)
        }
        None => Err(KError::TableFull),
    });
    let tid = match reserved {
        Some(Ok(tid)) => tid,
        Some(Err(e)) => return Err(e),
        None => return Err(KError::NotSupported),
    };

    let mut task = Task::new(tid, name, entry, arg, stack_size, priority, is_user)?;
    if name == "net" {
        task.affinity = Some(0);
    }
    if start_blocked {
        task.state = TaskState::Blocked;
    }

    let inserted = with_sched(|s| {
        s.tasks.insert(tid, task);
        if !start_blocked {
            s.ready.push(tid);
        }
    });
    match inserted {
        Some(()) => Ok(tid),

        None => Err(KError::NotSupported),
    }
}

pub fn yield_now() {
    crate::syscall::invoke(
        crate::syscall::Syscall::Yield as usize,
        [0; crate::syscall::MAX_ARGS],
    );
}

pub fn exit(code: i32) -> ! {
    mark_zombie(code);

    set_need_resched();

    crate::syscall::invoke(
        crate::syscall::Syscall::Exit as usize,
        [code as usize; crate::syscall::MAX_ARGS],
    );

    loop {
        core::hint::spin_loop();
    }
}

pub fn mark_zombie(code: i32) {
    with_sched(|s| {
        #[cfg(feature = "smp")]
        let cur = if core_id() == 1 {
            s.current1
        } else {
            s.current
        };
        #[cfg(not(feature = "smp"))]
        let cur = s.current;

        if let Some(t) = s.tasks.get_mut(&cur) {
            t.state = TaskState::Zombie;
            t.exit_code = code;
        }

        s.ready.retain(|x| *x != cur);
    });
}

pub fn tick() {
    let expired = with_sched(|s| {
        if s.slice_remaining > 0 {
            s.slice_remaining -= 1;
        }
        s.slice_remaining == 0
    })
    .unwrap_or(false);

    if expired {
        set_need_resched();
    }
}

pub fn current() -> Tid {
    #[cfg(feature = "smp")]
    let cur = {
        let c = core_id();
        with_sched(|s| if c == 1 { s.current1 } else { s.current })
    };
    #[cfg(not(feature = "smp"))]
    let cur = with_sched(|s| s.current);
    cur.unwrap_or(IDLE_TID)
}

pub fn run() -> ! {
    let _prev = interrupts::disable();
    let mut target: Option<(u32, bool, u32)> = None;
    {
        let mut guard = SCHED.lock();
        if let Some(s) = guard.as_mut() {
            let first = policy::next_ready(s, 0).unwrap_or(s.idle);
            if let Some(t) = s.tasks.get_mut(&first) {
                t.state = TaskState::Running;
            }
            s.current = first;
            s.slice_remaining = QUANTUM_TICKS;
            let task = s.tasks.get(&first).unwrap();
            let base = task.stack_base as u32;
            let top = (task.stack_base as usize + task.stack_size) as u32;
            crate::mm::mpu::configure_stack_guard(0, base, top);

            let fp = &task.context.frame as *const _ as u32;
            target = Some((fp, task.is_user, task.context.frame.A1));
        }
    }

    if let Some((frame_ptr, is_user, sp)) = target {
        crate::mm::mpu::prepare_world_switch(is_user, sp);
        unsafe {
            context::resume_task(frame_ptr);
        }
    }

    loop {
        core::hint::spin_loop();
    }
}

fn idle_entry(_arg: usize) {
    loop {
        unsafe {
            core::arch::asm!("waiti 0");
        }
        yield_now();
    }
}

fn task_trampoline(tid: usize) {
    let tid = tid as Tid;
    let start = with_sched(|s| s.tasks.get(&tid).map(|t| (t.start_entry, t.start_arg))).flatten();
    if let Some((entry, arg)) = start {
        entry(arg);
    }
    exit(0);
}

#[inline(always)]
fn core_id() -> usize {
    #[cfg(feature = "smp")]
    {
        match esp_hal::Cpu::current() {
            esp_hal::Cpu::AppCpu => 1,
            _ => 0,
        }
    }
    #[cfg(not(feature = "smp"))]
    {
        0
    }
}

/// Counts switches skipped because the CPU was not on the current task's stack.
///
/// Not an error count: a nonzero value means the guard in `preempt_switch` is
/// doing its job. Exposed as `sched_deferred` in /proc/stat.
/// Nesting depth of "do not reschedule" regions.
///
/// esp-wifi runs parts of itself on heap stacks this scheduler does not own, and
/// it does not tolerate being switched out in the middle: a tick that lands in
/// `semphr_take` leaves the driver waiting for a wakeup it can no longer receive,
/// which hangs the net task and every session with it. The driver wraps its
/// poll and control calls in enter/exit, and the tick leaves the quantum alone
/// while the depth is non-zero. Time is not lost -- the counter is an ordinary
/// atomic and the ISR still clears its interrupt.
static NO_PREEMPT: AtomicU32 = AtomicU32::new(0);

pub fn no_preempt_enter() {
    NO_PREEMPT.fetch_add(1, Ordering::Relaxed);
}

pub fn no_preempt_exit() {
    NO_PREEMPT.fetch_sub(1, Ordering::Relaxed);
}

pub fn preemption_masked() -> bool {
    NO_PREEMPT.load(Ordering::Relaxed) > 0
}

static DEFERRED: AtomicU32 = AtomicU32::new(0);

/// Counts times `current` was found stale and corrected from the stack pointer.
static REPAIRED: AtomicU32 = AtomicU32::new(0);

pub fn repaired_switches() -> u32 {
    REPAIRED.load(Ordering::Relaxed)
}

pub fn deferred_switches() -> u32 {
    DEFERRED.load(Ordering::Relaxed)
}

pub fn preempt_switch(save_frame: &mut esp_hal::xtensa_lx_rt::exception::Context) {
    clear_need_resched();

    let prev = interrupts::disable();
    let core = core_id();
    // Set when the CPU is on a stack no task owns; the lock is dropped and
    // interrupts restored before this function returns either way.
    let mut leave_cpu_alone = false;

    {
        let mut guard = SCHED.lock();
        if let Some(s) = guard.as_mut() {
            #[cfg(feature = "smp")]
            let cur = if core == 1 { s.current1 } else { s.current };
            #[cfg(not(feature = "smp"))]
            let cur = s.current;

            // Recover the CPU's real identity from its stack pointer.
            //
            // A switch may only store the frame of the task it is leaving, so the
            // saved stack pointer must lie inside that task's own stack. That
            // invariant is also what makes recovery possible: if the pointer lies
            // in a *different* task's stack, that task is the one actually running
            // and `current` is simply stale -- so correct it and switch normally.
            //
            // Skipping without correcting was the earlier attempt, and it wedged
            // the machine: once `current` was wrong, every later tick was "not on
            // its stack" too, so no switch was ever allowed again, console
            // included. Repairing instead converges after one tick.
            //
            // A pointer in no task's stack is genuine foreign execution -- esp-wifi
            // runs parts of itself on heap stacks this scheduler does not own. Those
            // switches are dropped: the code returns to its real caller a moment
            // later and the next tick there is on a task stack again.
            let a1 = save_frame.A1 as usize;
            let stack_owner = s
                .tasks
                .iter()
                .find(|(_, t)| {
                    let base = t.stack_base as usize;
                    base != 0 && a1 >= base && a1 <= base + t.stack_size
                })
                .map(|(&tid, _)| tid);

            let cur = match stack_owner {
                Some(owner) if owner != cur => {
                    if REPAIRED.fetch_add(1, Ordering::Relaxed) < 3 {
                        esp_println::println!(
                            "[sched] current was {} but the CPU is on {}'s stack (SP {:08x}) - correcting",
                            cur, owner, a1
                        );
                    }
                    owner
                }
                _ => cur,
            };

            s.reap_zombies_except(cur);

            if stack_owner.is_none() {
                // Foreign stack: leave the CPU alone. Not a deferral, so
                // NEED_RESCHED stays cleared and nothing spins re-arming it.
                if DEFERRED.fetch_add(1, Ordering::Relaxed) == 0 {
                    let name = s
                        .tasks
                        .get(&cur)
                        .map(|t| t.name.clone())
                        .unwrap_or_else(|| alloc::string::String::from("?"));
                    esp_println::println!(
                        "[sched] foreign stack: cur {} ({}) user {} SP {:08x} PC {:08x}",
                        cur, name, s.tasks.get(&cur).map(|t| t.is_user).unwrap_or(false),
                        a1, save_frame.PC
                    );
                }
                // No `interrupts::restore(prev)` here, and no `return`: both
                // have to happen after the SCHED guard is dropped. `prev` is the
                // PS this function was entered with, which inside a level-1
                // handler is INTLEVEL 1 -- so restoring it while the guard is
                // still live re-enables the level-2 and level-3 interrupts that
                // esp-wifi runs on, and its switcher can abandon this frame with
                // the lock held. The owner then never clears, and the next
                // SCHED.lock() anywhere -- a userland syscall was the first --
                // panics with "re-entered Mutex". Reproduced by reading the card
                // from the console: sdbench died after 20 to 150 passes.
                leave_cpu_alone = true;
            } else {
                let still_running = s
                    .tasks
                    .get(&cur)
                    .map(|t| t.state == TaskState::Running)
                    .unwrap_or(false);

                if still_running {
                    if let Some(t) = s.tasks.get_mut(&cur) {
                        t.state = TaskState::Ready;
                    }
                    if core == 1 {
                        #[cfg(feature = "smp")]
                        {
                            if cur != s.idle1 {
                                s.ready.push(cur);
                            }
                        }
                    } else {
                        if cur != s.idle {
                            s.ready.push(cur);
                        }
                    }
                }

                if let Some(t) = s.tasks.get_mut(&cur) {
                    t.context.frame = *save_frame;
                }

                #[cfg(feature = "smp")]
                let next = if core == 1 {
                    policy::next_ready(s, 1).unwrap_or(s.idle1)
                } else {
                    policy::next_ready(s, 0).unwrap_or(s.idle)
                };
                #[cfg(not(feature = "smp"))]
                let next = policy::next_ready(s, 0).unwrap_or(s.idle);

                if let Some(t) = s.tasks.get_mut(&next) {
                    t.state = TaskState::Running;
                }

                #[cfg(feature = "smp")]
                {
                    if core == 1 {
                        s.current1 = next;
                    } else {
                        s.current = next;
                        s.slice_remaining = QUANTUM_TICKS;
                    }
                }
                #[cfg(not(feature = "smp"))]
                {
                    s.current = next;
                    s.slice_remaining = QUANTUM_TICKS;
                }

                let next_task = s.tasks.get(&next).unwrap();
                let base = next_task.stack_base as u32;
                let top = (next_task.stack_base as usize + next_task.stack_size) as u32;
                crate::mm::mpu::configure_stack_guard(core, base, top);

                if next != cur {
                    *save_frame = next_task.context.frame;
                    crate::mm::mpu::prepare_world_switch(
                        next_task.is_user,
                        next_task.context.frame.A1,
                    );
                }
            }
        }
    }

    interrupts::restore(prev);

    if leave_cpu_alone {
        return;
    }
}

#[cfg(feature = "smp")]
pub fn spawn_core1(
    name: &str,
    entry: fn(usize),
    arg: usize,
    stack_size: usize,
    priority: u8,
) -> KResult<Tid> {
    let reserved = with_sched(|s| match s.next_tid.checked_add(1) {
        Some(next) => {
            let tid = s.next_tid;
            s.next_tid = next;
            Ok(tid)
        }
        None => Err(KError::TableFull),
    });
    let tid = match reserved {
        Some(Ok(tid)) => tid,
        Some(Err(e)) => return Err(e),
        None => return Err(KError::NotSupported),
    };
    let mut task = Task::new(tid, name, entry, arg, stack_size, priority, false)?;
    task.affinity = Some(1);
    let inserted = with_sched(|s| {
        s.tasks.insert(tid, task);
        s.ready.push(tid);
    });
    match inserted {
        Some(()) => Ok(tid),
        None => Err(KError::NotSupported),
    }
}

#[cfg(feature = "smp")]
pub fn run_secondary() -> ! {
    let _prev = interrupts::disable();

    let mut target: Option<u32> = None;
    {
        let mut guard = SCHED.lock();
        if let Some(s) = guard.as_mut() {
            let first = policy::next_ready(s, 1).unwrap_or(s.idle1);
            if let Some(t) = s.tasks.get_mut(&first) {
                t.state = TaskState::Running;
            }
            s.current1 = first;
            let task = s.tasks.get(&first).unwrap();
            let base = task.stack_base as u32;
            let top = (task.stack_base as usize + task.stack_size) as u32;
            crate::mm::mpu::configure_stack_guard(1, base, top);
            target = Some(&task.context.frame as *const _ as u32);
        }
    }

    if let Some(next_sp) = target {
        unsafe {
            context::resume_task(next_sp);
        }
    }

    loop {
        core::hint::spin_loop();
    }
}

/// The current task's stack, as `(start, end)`.
///
/// A task's stack is a kernel heap allocation (`Task::new` calls `alloc`), NOT part
/// of its PSRAM slot -- the reserved region ends at the heap's base. So every
/// `&mut buf` a user program hands to a syscall is a heap address, and a validator
/// that only allowed the process's own slot would reject every `read()` in the
/// userland.
///
/// Reads `s.current` directly rather than calling `current()`: that helper takes the
/// SCHED lock, and this Mutex is not reentrant, so calling it from inside
/// `with_sched` would be a hard hang.
pub fn current_stack_range() -> Option<(usize, usize)> {
    with_sched(|s| {
        #[cfg(feature = "smp")]
        let cur = if core_id() == 1 { s.current1 } else { s.current };
        #[cfg(not(feature = "smp"))]
        let cur = s.current;

        s.tasks.get(&cur).map(|t| {
            let base = t.stack_base as usize;
            (base, base.saturating_add(t.stack_size))
        })
    })
    .flatten()
}

/// Whether the running task is userland. False for kernel tasks and if the
/// scheduler has not started.
pub fn current_task_is_user() -> bool {
    with_sched(|s| {
        #[cfg(feature = "smp")]
        let cur = if core_id() == 1 { s.current1 } else { s.current };
        #[cfg(not(feature = "smp"))]
        let cur = s.current;

        s.tasks.get(&cur).map(|t| t.is_user).unwrap_or(false)
    })
    .unwrap_or(false)
}

pub fn set_task_user(tid: Tid, is_user: bool) {
    with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            t.is_user = is_user;
        }
    });
}

pub fn block_current() {
    with_sched(|s| {
        #[cfg(feature = "smp")]
        let cur = if core_id() == 1 {
            s.current1
        } else {
            s.current
        };
        #[cfg(not(feature = "smp"))]
        let cur = s.current;

        if let Some(t) = s.tasks.get_mut(&cur) {
            t.state = TaskState::Blocked;
        }
        s.ready.retain(|x| *x != cur);
    });
    set_need_resched();
    yield_now();
}

pub fn block_current_noswitch() {
    with_sched(|s| {
        #[cfg(feature = "smp")]
        let cur = if core_id() == 1 {
            s.current1
        } else {
            s.current
        };
        #[cfg(not(feature = "smp"))]
        let cur = s.current;

        if let Some(t) = s.tasks.get_mut(&cur) {
            t.state = TaskState::Blocked;
        }
        s.ready.retain(|x| *x != cur);
    });
    set_need_resched();
}

/// Blocks a task by id, which is not necessarily the caller.
///
/// `block_current_noswitch` is the common case and takes no argument because the
/// caller almost always means itself. Job control is the exception: `SIGTSTP` is
/// raised by whoever typed it and suspends somebody else, so the tid has to be
/// named. Deliberately *not* a switch -- the caller keeps running, which is what
/// lets it finish delivering the signal and report to the parent.
pub fn block_task(tid: Tid) {
    with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            // Zombie wins: a task that has already exited is not resumable, and
            // marking it Blocked would park it in the table forever with nothing
            // able to wake it.
            if t.state != TaskState::Zombie {
                t.state = TaskState::Blocked;
            }
        }
        s.ready.retain(|x| *x != tid);
    });
    set_need_resched();
}

pub fn unblock_task(tid: Tid) {
    with_sched(|s| {
        if let Some(t) = s.tasks.get_mut(&tid) {
            if t.state == TaskState::Blocked {
                t.state = TaskState::Ready;
                s.ready.push(tid);
            }
        }
    });
}
