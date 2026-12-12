//! Link and SSH-transport counters for diagnosing the bulk-transfer stall.
//!
//! Diagnostic instrumentation, not a feature: every figure here is a counter or
//! a last-seen value this kernel chose to keep, and none of them is a limit of
//! 802.11, TCP or SSH. They exist so a stall can be attributed by measurement --
//! radio, TCP socket, SSH channel window, or a net task that stopped running --
//! rather than by theory.
//!
//! Everything is an atomic so it can be written from the esp-wifi event
//! callback, from the net task while it holds `NET_SOCKETS`, and read from any
//! task through `/proc/net/diag`, without taking a lock in any of them. A sample
//! is therefore not a consistent snapshot across fields: each value is exact,
//! the set may straddle a net-task iteration.

use core::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU8, Ordering::Relaxed};

use crate::prelude::*;

#[inline]
fn now_ms() -> u32 {
    crate::arch::xtensa::timer::uptime_ms() as u32
}

// ---- net task liveness ----------------------------------------------------

/// Iterations of the net task's service loop. If this stops advancing while a
/// sampler in another task keeps reading it, the net task is wedged.
static NET_LOOPS: AtomicU32 = AtomicU32::new(0);
static NET_LAST_LOOP_MS: AtomicU32 = AtomicU32::new(0);

pub fn net_loop_tick() {
    NET_LOOPS.fetch_add(1, Relaxed);
    NET_LAST_LOOP_MS.store(now_ms(), Relaxed);
}

// ---- radio ------------------------------------------------------------------

/// RSSI of the associated AP from its last beacon, or `RSSI_NONE`.
pub const RSSI_NONE: i32 = 0x7fff_ffff;
static RSSI: AtomicI32 = AtomicI32::new(RSSI_NONE);
static RSSI_ERRS: AtomicU32 = AtomicU32::new(0);

/// What the net task's own `is_connected` poll last saw: 1 associated, 0 not.
static ASSOC: AtomicU8 = AtomicU8::new(0);
/// Transitions from associated to not, as seen by that poll.
static LINK_DROPS: AtomicU32 = AtomicU32::new(0);

static STA_CONNECTS: AtomicU32 = AtomicU32::new(0);
static STA_DISCONNECTS: AtomicU32 = AtomicU32::new(0);
static LAST_DISC_REASON: AtomicU8 = AtomicU8::new(0);
static LAST_DISC_RSSI: AtomicI32 = AtomicI32::new(0);
static LAST_DISC_MS: AtomicU32 = AtomicU32::new(0);
static BEACON_TIMEOUTS: AtomicU32 = AtomicU32::new(0);
static AP_CHANNEL: AtomicU8 = AtomicU8::new(0);
/// BSSID of the AP associated to, packed big-endian into the low 48 bits of
/// two words: hi holds bytes 0..2, lo holds bytes 2..6.
static AP_BSSID_HI: AtomicU32 = AtomicU32::new(0);
static AP_BSSID_LO: AtomicU32 = AtomicU32::new(0);

/// Whether the blob accepted `WIFI_PS_NONE`. Read by the net task once, at boot.
static POWER_SAVE_OK: AtomicBool = AtomicBool::new(false);

extern "C" {
    /// From the esp-wifi binary blob (libnet80211). Not re-exported by
    /// esp-wifi 0.12, so it is declared here with the signature
    /// esp-wifi-sys 0.7.1 binds: `int esp_wifi_sta_get_rssi(int *rssi)`.
    fn esp_wifi_sta_get_rssi(rssi: *mut core::ffi::c_int) -> core::ffi::c_int;
    /// `esp_err_t esp_wifi_set_ps(wifi_ps_type_t)`, ditto: the safe wrapper
    /// `WifiController::set_power_saving` is compiled out when esp-wifi is built
    /// with `coex`, which this kernel is (it runs wifi and ble together).
    fn esp_wifi_set_ps(type_: core::ffi::c_uint) -> core::ffi::c_int;
    /// `esp_err_t esp_wifi_get_ps(wifi_ps_type_t *)`.
    fn esp_wifi_get_ps(type_: *mut core::ffi::c_uint) -> core::ffi::c_int;
}

/// `wifi_ps_type_t_WIFI_PS_NONE`: the radio stays awake between beacons.
const PS_NONE: core::ffi::c_uint = 0;

/// Turns modem sleep off, and reports whether the driver accepted it.
///
/// esp-wifi defaults to `PowerSaveMode::Minimum`, and that default is why this
/// exists. With modem sleep the station's radio sleeps between beacon intervals
/// and the access point holds, then drops, unicast frames addressed to it: the
/// board lost roughly half of the UDP datagrams sent to it at 100 ms and 500 ms
/// spacing on a link measured at -51 dBm, while TCP survived on retransmission.
/// Reticulum is one datagram per packet with no retransmission, so a lost
/// LINKREQUEST reads as a client stuck at "establishing link" and a lost LXMF
/// message reads as a delivered message that never answers (core-log entry 79).
///
/// Called from the net task once the controller has started. Returns false if
/// the blob refused, which is recorded on `/proc/net/diag` rather than retried
/// forever: a node that talks over a lossy link is still a node.
pub fn set_power_save_none() -> bool {
    // SAFETY: a plain setter in the blob, called from the task that owns the
    // controller after `start()`. It takes an enum value, not a pointer.
    let rc = unsafe { esp_wifi_set_ps(PS_NONE) };
    POWER_SAVE_OK.store(rc == 0, Relaxed);
    rc == 0
}

/// The mode the driver currently reports, for `/proc/net/diag`.
fn power_save_mode() -> Option<u32> {
    let mut v: core::ffi::c_uint = 0xFF;
    // SAFETY: a plain out-parameter call into the blob, made from the task that
    // owns the controller.
    let rc = unsafe { esp_wifi_get_ps(&mut v) };
    if rc == 0 { Some(v) } else { None }
}

/// Hooks the driver's station events. Call once, after the Wi-Fi controller
/// exists and before it is started, from the net task.
///
/// The callbacks run inside esp-wifi's event dispatch, under its lock, so they
/// only store atomics.
pub fn install_wifi_event_handlers() {
    use esp_wifi::wifi::event::{
        EventExt, StaBeaconTimeout, StaConnected, StaDisconnected,
    };

    StaConnected::update_handler(|ev: &StaConnected| {
        STA_CONNECTS.fetch_add(1, Relaxed);
        let b = ev.0.bssid;
        AP_BSSID_HI.store(u32::from_be_bytes([0, 0, b[0], b[1]]), Relaxed);
        AP_BSSID_LO.store(u32::from_be_bytes([b[2], b[3], b[4], b[5]]), Relaxed);
        AP_CHANNEL.store(ev.0.channel, Relaxed);
    });
    StaDisconnected::update_handler(|ev: &StaDisconnected| {
        STA_DISCONNECTS.fetch_add(1, Relaxed);
        LAST_DISC_REASON.store(ev.0.reason, Relaxed);
        LAST_DISC_RSSI.store(ev.0.rssi as i32, Relaxed);
        LAST_DISC_MS.store(now_ms(), Relaxed);
    });
    StaBeaconTimeout::update_handler(|_: &StaBeaconTimeout| {
        BEACON_TIMEOUTS.fetch_add(1, Relaxed);
    });
}

/// Once-a-second radio sample, from the net task and outside `NET_SOCKETS`.
/// `connected` is the result of the controller's own `is_connected` poll.
pub fn sample_link(connected: bool) {
    let was = ASSOC.swap(connected as u8, Relaxed) == 1;
    if was && !connected {
        LINK_DROPS.fetch_add(1, Relaxed);
    }
    if connected {
        let mut v: core::ffi::c_int = 0;
        // SAFETY: a plain out-parameter call into the blob, made from the task
        // that owns the controller, after it is started.
        let rc = unsafe { esp_wifi_sta_get_rssi(&mut v) };
        if rc == 0 {
            RSSI.store(v as i32, Relaxed);
        } else {
            RSSI_ERRS.fetch_add(1, Relaxed);
            RSSI.store(RSSI_NONE, Relaxed);
        }
    } else {
        RSSI.store(RSSI_NONE, Relaxed);
    }
}

// ---- TCP socket and SSH channel ---------------------------------------------

/// smoltcp `tcp::State` as an index: 0 Closed, 1 Listen, 2 SynSent,
/// 3 SynReceived, 4 Established, 5 FinWait1, 6 FinWait2, 7 CloseWait,
/// 8 Closing, 9 LastAck, 10 TimeWait.
static TCP_STATE: AtomicU8 = AtomicU8::new(0);
static TCP_SENDQ: AtomicU32 = AtomicU32::new(0);
static TCP_RECVQ: AtomicU32 = AtomicU32::new(0);

pub fn record_tcp(state: smoltcp::socket::tcp::State, send_queue: usize, recv_queue: usize) {
    use smoltcp::socket::tcp::State as S;
    let s = match state {
        S::Closed => 0,
        S::Listen => 1,
        S::SynSent => 2,
        S::SynReceived => 3,
        S::Established => 4,
        S::FinWait1 => 5,
        S::FinWait2 => 6,
        S::CloseWait => 7,
        S::Closing => 8,
        S::LastAck => 9,
        S::TimeWait => 10,
    };
    TCP_STATE.store(s, Relaxed);
    TCP_SENDQ.store(send_queue as u32, Relaxed);
    TCP_RECVQ.store(recv_queue as u32, Relaxed);
}

/// `ssh::State` as an index, 0..=6 in declaration order; 7 means no connection.
static SSH_STATE: AtomicU8 = AtomicU8::new(7);
/// Peer's remaining channel window as this server tracks it (RFC 4254 5.2).
static SSH_SEND_WINDOW: AtomicU32 = AtomicU32::new(0);
/// Encrypted bytes framed but not yet accepted by the TCP socket.
static SSH_TX_PENDING: AtomicU32 = AtomicU32::new(0);
/// Bytes the shell has written that are still in the session ring.
static SSH_RING_PENDING: AtomicU32 = AtomicU32::new(0);

static SSH_DATA_BYTES: AtomicU32 = AtomicU32::new(0);
static SSH_WINDOW_ADJUSTS: AtomicU32 = AtomicU32::new(0);
static SSH_WINDOW_ADJUST_BYTES: AtomicU32 = AtomicU32::new(0);
static SSH_LAST_ADJUST_MS: AtomicU32 = AtomicU32::new(0);
/// Pumps that stopped because the window was zero while output was waiting.
static SSH_WINDOW_STALLS: AtomicU32 = AtomicU32::new(0);
/// Pumps that stopped because `tx` reached its cap.
static SSH_TX_CAP_STALLS: AtomicU32 = AtomicU32::new(0);
static SSH_PUMP_ERRORS: AtomicU32 = AtomicU32::new(0);
static SSH_SESSIONS: AtomicU32 = AtomicU32::new(0);

pub fn record_ssh(state_idx: u8, send_window: u32, tx_pending: usize, ring_pending: usize) {
    SSH_STATE.store(state_idx, Relaxed);
    SSH_SEND_WINDOW.store(send_window, Relaxed);
    SSH_TX_PENDING.store(tx_pending as u32, Relaxed);
    SSH_RING_PENDING.store(ring_pending as u32, Relaxed);
}

pub fn ssh_session_opened() {
    SSH_SESSIONS.fetch_add(1, Relaxed);
}

pub fn ssh_no_connection() {
    SSH_STATE.store(7, Relaxed);
    SSH_SEND_WINDOW.store(0, Relaxed);
    SSH_TX_PENDING.store(0, Relaxed);
    SSH_RING_PENDING.store(0, Relaxed);
}

pub fn ssh_data_sent(n: usize) {
    SSH_DATA_BYTES.fetch_add(n as u32, Relaxed);
}

pub fn ssh_window_adjust(add: u32) {
    SSH_WINDOW_ADJUSTS.fetch_add(1, Relaxed);
    SSH_WINDOW_ADJUST_BYTES.fetch_add(add, Relaxed);
    SSH_LAST_ADJUST_MS.store(now_ms(), Relaxed);
}

pub fn ssh_window_stall() {
    SSH_WINDOW_STALLS.fetch_add(1, Relaxed);
}

pub fn ssh_tx_cap_stall() {
    SSH_TX_CAP_STALLS.fetch_add(1, Relaxed);
}

pub fn ssh_pump_error() {
    SSH_PUMP_ERRORS.fetch_add(1, Relaxed);
}

// ---- rendering --------------------------------------------------------------

/// One line of `key=value` pairs, stable field order, for `/proc/net/diag`.
/// Counters are u32 and wrap; a reader takes differences between samples.
// ---- last SSH failure -------------------------------------------------------
//
// Why this exists: an error inside the SSH packet loop propagates with `?` and
// ends the session without sending a DISCONNECT, so the peer just sees the
// socket close. Recording the cause here makes that visible after the fact,
// from /proc/net/diag, instead of requiring a console capture at the moment it
// happens.

static SSH_LAST_FAILURE: crate::arch::xtensa::sync::Mutex<String> =
    crate::arch::xtensa::sync::Mutex::new(String::new());

/// Records why the SSH session ended, overwriting the previous reason.
/// Diagnostic only: nothing reads this to make a decision.
pub fn record_ssh_failure(what: &str, detail: alloc::string::String) {
    let mut slot = SSH_LAST_FAILURE.lock();
    *slot = alloc::format!("{}:{}", what, detail);
}

pub fn last_ssh_failure() -> String {
    let slot = SSH_LAST_FAILURE.lock();
    (*slot).clone()
}

/// Clears the record so a more specific reason recorded deeper in the stack is
/// not overwritten by a shallower one on the way out.
/// What the last connection did, in the order it did it. Written once per
/// connection at the interesting transitions, so a client that fails early still
/// leaves a trail even though nothing errored on this side.
static LAST_CLIENT: crate::arch::xtensa::sync::Mutex<String> =
    crate::arch::xtensa::sync::Mutex::new(String::new());

/// Appends a stage to this connection's trail. Cleared per connection.
pub fn record_stage(stage: &str) {
    let mut slot = LAST_CLIENT.lock();
    if !slot.is_empty() {
        slot.push('>');
    }
    for c in stage.chars().take(48) {
        slot.push(match c {
            ' ' | '\n' | '\r' | '\t' => '_',
            c => c,
        });
    }
}

pub fn last_client() -> String {
    let slot = LAST_CLIENT.lock();
    (*slot).clone()
}

pub fn clear_stages() {
    let mut slot = LAST_CLIENT.lock();
    slot.clear();
}

/// Cipher names the last key exchange settled on, so a failure can be read
/// against what was actually negotiated. Stored as an index into the offered
/// list to keep it a plain atomic, 0xFF meaning "not yet negotiated".
static NEGOTIATED_IN: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0xFF);
static NEGOTIATED_OUT: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0xFF);

pub fn record_negotiated(in_idx: u8, out_idx: u8) {
    NEGOTIATED_IN.store(in_idx, Relaxed);
    NEGOTIATED_OUT.store(out_idx, Relaxed);
}

fn negotiated_name(idx: u8) -> &'static str {
    match idx {
        0 => "chacha20-poly1305",
        1 => "aes128-gcm",
        2 => "aes256-gcm",
        _ => "none",
    }
}

pub fn clear_ssh_failure() {
    let mut slot = SSH_LAST_FAILURE.lock();
    slot.clear();
}

/// Records `what` only if nothing more specific has been recorded since the last
/// clear. This keeps the innermost reason, which is the useful one.
pub fn record_ssh_failure_if_empty(what: &str, detail: alloc::string::String) {
    let mut slot = SSH_LAST_FAILURE.lock();
    if slot.is_empty() {
        *slot = alloc::format!("{}:{}", what, detail);
    }
}

/// The recorded failure with whitespace folded to underscores, so it stays one
/// field on one line, and capped so a long description cannot bloat the file.
fn ssh_err_sanitised() -> String {
    let raw = last_ssh_failure();
    if raw.is_empty() {
        return String::from("none");
    }
    let mut out = String::new();
    for c in raw.chars().take(96) {
        out.push(match c {
            ' ' | '\n' | '\r' | '\t' => '_',
            c => c,
        });
    }
    out
}

pub fn render() -> String {
    let rssi = RSSI.load(Relaxed);
    let rssi_s = if rssi == RSSI_NONE {
        String::from("na")
    } else {
        alloc::format!("{}", rssi)
    };
    let hi = AP_BSSID_HI.load(Relaxed).to_be_bytes();
    let lo = AP_BSSID_LO.load(Relaxed).to_be_bytes();
    let mut out = alloc::format!(
        "t={} loops={} last_loop={} sched_deferred={} sched_repaired={} \
         assoc={} rssi={} rssi_err={} drops={} conn={} disc={} disc_reason={} disc_rssi={} disc_t={} bcn_to={} ps={} \
         bssid={:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x} ch={} \
         tcp={} sendq={} recvq={} \
         ssh={} sessions={} win={} txq={} ring={} data={} adj={} adj_bytes={} adj_t={} win_stall={} cap_stall={} pump_err={}\n",
        now_ms(),
        NET_LOOPS.load(Relaxed),
        NET_LAST_LOOP_MS.load(Relaxed),
        crate::scheduler::deferred_switches(),
        crate::scheduler::repaired_switches(),
        ASSOC.load(Relaxed),
        rssi_s,
        RSSI_ERRS.load(Relaxed),
        LINK_DROPS.load(Relaxed),
        STA_CONNECTS.load(Relaxed),
        STA_DISCONNECTS.load(Relaxed),
        LAST_DISC_REASON.load(Relaxed),
        LAST_DISC_RSSI.load(Relaxed),
        LAST_DISC_MS.load(Relaxed),
        BEACON_TIMEOUTS.load(Relaxed),
        // The mode the driver reports now, and whether NONE was accepted at
        // boot. `ps_ok=0` with `ps=1` means modem sleep is still on and the
        // inbound loss it causes is still there.
        match power_save_mode() {
            Some(m) => alloc::format!("{}{}", m, if POWER_SAVE_OK.load(Relaxed) { "" } else { "?" }),
            None => String::from("na"),
        },
        hi[2], hi[3], lo[0], lo[1], lo[2], lo[3],
        AP_CHANNEL.load(Relaxed),
        TCP_STATE.load(Relaxed),
        TCP_SENDQ.load(Relaxed),
        TCP_RECVQ.load(Relaxed),
        SSH_STATE.load(Relaxed),
        SSH_SESSIONS.load(Relaxed),
        SSH_SEND_WINDOW.load(Relaxed),
        SSH_TX_PENDING.load(Relaxed),
        SSH_RING_PENDING.load(Relaxed),
        SSH_DATA_BYTES.load(Relaxed),
        SSH_WINDOW_ADJUSTS.load(Relaxed),
        SSH_WINDOW_ADJUST_BYTES.load(Relaxed),
        SSH_LAST_ADJUST_MS.load(Relaxed),
        SSH_WINDOW_STALLS.load(Relaxed),
        SSH_TX_CAP_STALLS.load(Relaxed),
        SSH_PUMP_ERRORS.load(Relaxed),
    );
    out.push_str("ssh_err=");
    out.push_str(&ssh_err_sanitised());
    out.push_str(" stages=");
    let st = last_client();
    if st.is_empty() {
        out.push_str("none");
    } else {
        out.push_str(&st);
    }
    out.push_str(" cipher_in=");
    out.push_str(negotiated_name(NEGOTIATED_IN.load(Relaxed)));
    out.push_str(" cipher_out=");
    out.push_str(negotiated_name(NEGOTIATED_OUT.load(Relaxed)));
    out.push('\n');
    out
}
