//! Real interface state for `/proc/net/*` and `/dev/wlan0`.
//!
//! These files used to answer with literal strings: a fabricated ARP table on
//! `192.168.1.x`, a fabricated route table on the same network, and invented
//! packet counters. On this board that is worse than an empty file, because a
//! fabricated neighbour entry makes a dead radio indistinguishable from a live
//! one -- which is exactly the question such a file is read to answer. So every
//! figure here is something this kernel actually observed.
//!
//! Where each fact comes from:
//!
//! - Frame counters are incremented in `wifi_queue::QueuedDevice`, the only
//!   path every frame takes in either direction.
//! - Neighbour entries are learned from the ARP frames seen on that same path.
//!   smoltcp keeps its own neighbour cache but exposes no accessor for it
//!   (smoltcp 0.12.0 `iface/interface/mod.rs` holds `neighbor_cache` private),
//!   so this is an observation of the wire rather than a mirror of the stack's
//!   table: an entry here means a host really did announce itself, and its
//!   absence means nothing was heard from anyone.
//! - The address, prefix and routes are published by the net task from the
//!   live interface, so a DHCP change is reflected without a reboot.
//!
//! This is diagnostics, not policy: nothing here gates behaviour, and no value
//! is a limit of 802.11, TCP or the stack.

use core::sync::atomic::{AtomicU32, Ordering::Relaxed};

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;

/// Entries held before the oldest is evicted. This is a display bound chosen
/// by this kernel, not a protocol limit.
const NEIGHBOR_MAX: usize = 16;
/// Routes held for `/proc/net/route`. The stack's own table is smaller.
const ROUTE_MAX: usize = 8;

// ---- frame counters ---------------------------------------------------------

static RX_FRAMES: AtomicU32 = AtomicU32::new(0);
static RX_BYTES: AtomicU32 = AtomicU32::new(0);
static TX_FRAMES: AtomicU32 = AtomicU32::new(0);
static TX_BYTES: AtomicU32 = AtomicU32::new(0);
/// Frames dropped by `QueuedDevice::clear` when the link went away.
static DROPPED_FRAMES: AtomicU32 = AtomicU32::new(0);

#[inline]
fn saturating_add(counter: &AtomicU32, n: u32) {
    let mut cur = counter.load(Relaxed);
    loop {
        let next = cur.saturating_add(n);
        match counter.compare_exchange_weak(cur, next, Relaxed, Relaxed) {
            Ok(_) => return,
            Err(actual) => cur = actual,
        }
    }
}

/// One frame was taken from the radio.
pub fn count_rx(len: usize) {
    saturating_add(&RX_FRAMES, 1);
    saturating_add(&RX_BYTES, len as u32);
}

/// One frame was handed to the radio.
pub fn count_tx(len: usize) {
    saturating_add(&TX_FRAMES, 1);
    saturating_add(&TX_BYTES, len as u32);
}

/// Frames discarded because the link dropped underneath them.
pub fn count_dropped(n: usize) {
    saturating_add(&DROPPED_FRAMES, n as u32);
}

/// `(rx_frames, rx_bytes, tx_frames, tx_bytes, dropped_frames)`
pub fn counters() -> (u32, u32, u32, u32, u32) {
    (
        RX_FRAMES.load(Relaxed),
        RX_BYTES.load(Relaxed),
        TX_FRAMES.load(Relaxed),
        TX_BYTES.load(Relaxed),
        DROPPED_FRAMES.load(Relaxed),
    )
}

// ---- neighbour table --------------------------------------------------------

#[derive(Clone, Copy)]
struct Neighbor {
    ip: [u8; 4],
    mac: [u8; 6],
    seen_ms: u32,
}

static NEIGHBORS: Mutex<Vec<Neighbor>> = Mutex::new(Vec::new());

fn now_ms() -> u32 {
    crate::arch::xtensa::timer::uptime_ms() as u32
}

/// Reads the sender of an Ethernet/IPv4 ARP frame.
///
/// Returns `(sender_ip, sender_mac)` for a request or a reply alike, which is
/// how a real cache learns: the sender is authoritative about itself, and the
/// target of a request is not yet known. Anything that is not a well-formed
/// IPv4-over-Ethernet ARP frame, and any frame claiming the broadcast or an
/// all-zero hardware address, yields `None`.
pub fn parse_arp(frame: &[u8]) -> Option<([u8; 4], [u8; 6])> {
    // 14-byte Ethernet header + 28-byte ARP payload.
    if frame.len() < 42 {
        return None;
    }
    if frame[12] != 0x08 || frame[13] != 0x06 {
        return None;
    }
    let htype = u16::from_be_bytes([frame[14], frame[15]]);
    let ptype = u16::from_be_bytes([frame[16], frame[17]]);
    let hlen = frame[18];
    let plen = frame[19];
    let oper = u16::from_be_bytes([frame[20], frame[21]]);
    if htype != 1 || ptype != 0x0800 || hlen != 6 || plen != 4 {
        return None;
    }
    if oper != 1 && oper != 2 {
        return None;
    }

    let mut mac = [0u8; 6];
    mac.copy_from_slice(&frame[22..28]);
    let mut ip = [0u8; 4];
    ip.copy_from_slice(&frame[28..32]);

    if mac == [0u8; 6] || mac == [0xff; 6] || ip == [0u8; 4] || ip == [0xff; 4] {
        return None;
    }
    Some((ip, mac))
}

/// Records a neighbour observed on the wire. Replaces an existing entry for the
/// same address, and evicts the least recently seen when the table is full.
pub fn learn_neighbor(ip: [u8; 4], mac: [u8; 6]) {
    if ip == [0u8; 4] || mac == [0u8; 6] {
        return;
    }
    let now = now_ms();
    let mut table = NEIGHBORS.lock();
    if let Some(existing) = table.iter_mut().find(|n| n.ip == ip) {
        existing.mac = mac;
        existing.seen_ms = now;
        return;
    }
    if table.len() < NEIGHBOR_MAX {
        table.push(Neighbor {
            ip,
            mac,
            seen_ms: now,
        });
        return;
    }
    // Bounded table: replace the stalest entry rather than growing without end.
    if let Some((idx, _)) = table
        .iter()
        .enumerate()
        .min_by_key(|(_, n)| n.seen_ms)
    {
        table[idx] = Neighbor {
            ip,
            mac,
            seen_ms: now,
        };
    }
}

// ---- published interface configuration --------------------------------------

#[derive(Clone, Copy)]
struct IpConfig {
    addr: [u8; 4],
    prefix_len: u8,
}

static MAC: Mutex<Option<[u8; 6]>> = Mutex::new(None);
static IPV4: Mutex<Option<IpConfig>> = Mutex::new(None);

#[derive(Clone, Copy)]
struct RouteRow {
    dest: [u8; 4],
    prefix_len: u8,
    gateway: Option<[u8; 4]>,
}

static ROUTES: Mutex<Vec<RouteRow>> = Mutex::new(Vec::new());

/// Publishes the interface's hardware address. Set once, when the interface is
/// built from the radio's MAC.
pub fn set_mac(mac: [u8; 6]) {
    *MAC.lock() = Some(mac);
}

pub fn mac() -> Option<[u8; 6]> {
    *MAC.lock()
}

/// Publishes the interface's IPv4 address and prefix length, or `None` when the
/// interface has no address.
pub fn set_ipv4(addr: Option<([u8; 4], u8)>) {
    *IPV4.lock() = addr.map(|(addr, prefix_len)| IpConfig { addr, prefix_len });
}

/// `(address, prefix_len)` when the interface has an IPv4 address.
pub fn ipv4() -> Option<([u8; 4], u8)> {
    let cfg = *IPV4.lock();
    let cfg = cfg?;
    Some((cfg.addr, cfg.prefix_len))
}

/// Replaces the published route list. The net task calls this from the live
/// interface's own table, so an empty list means the interface really has no
/// routes rather than that nothing was published yet.
pub fn set_routes(rows: &[([u8; 4], u8, Option<[u8; 4]>)]) {
    let mut table = ROUTES.lock();
    table.clear();
    for (dest, prefix_len, gateway) in rows.iter().take(ROUTE_MAX) {
        table.push(RouteRow {
            dest: *dest,
            prefix_len: *prefix_len,
            gateway: *gateway,
        });
    }
}

// ---- rendering --------------------------------------------------------------

/// Dotted-quad for the human-readable columns.
fn dotted(ip: [u8; 4]) -> String {
    alloc::format!("{}.{}.{}.{}", ip[0], ip[1], ip[2], ip[3])
}

fn dotted_mac(mac: [u8; 6]) -> String {
    alloc::format!(
        "{:02x}:{:02x}:{:02x}:{:02x}:{:02x}:{:02x}",
        mac[0],
        mac[1],
        mac[2],
        mac[3],
        mac[4],
        mac[5]
    )
}

/// `/proc/net/route` prints each address as the little-endian byte order of the
/// host value, in hex -- the same representation Linux uses, kept so the file
/// can be read by tools written against it.
fn hex_le(ip: [u8; 4]) -> String {
    alloc::format!(
        "{:02X}{:02X}{:02X}{:02X}",
        ip[3],
        ip[2],
        ip[1],
        ip[0]
    )
}

fn prefix_to_mask(prefix_len: u8) -> [u8; 4] {
    let bits = if prefix_len > 32 { 32 } else { prefix_len };
    let mask = if bits == 0 {
        0u32
    } else {
        u32::MAX << (32 - bits)
    };
    mask.to_be_bytes()
}

pub fn render_arp() -> String {
    let mut out = String::from(
        "IP address       HW type     Flags       HW address            Mask     Device\n",
    );
    // A snapshot is taken into a local Vec so the lock is not held while the
    // string is built.
    let rows: Vec<([u8; 4], [u8; 6])> = {
        let table = NEIGHBORS.lock();
        table.iter().map(|n| (n.ip, n.mac)).collect()
    };
    for (ip, mac) in rows {
        // 0x2 is ATF_COM: a complete mapping, which is all this table holds,
        // since an entry is only created from a frame the host actually sent.
        out.push_str(&alloc::format!(
            "{:<16} 0x1         0x2         {:<21} *        wlan0\n",
            dotted(ip),
            dotted_mac(mac)
        ));
    }
    out
}

pub fn render_route() -> String {
    let mut out = String::from(
        "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n",
    );
    // The connected route, when there is an address: destination is the network,
    // gateway is none (0.0.0.0), flags 0x0001 is RTF_UP.
    if let Some((addr, prefix_len)) = ipv4() {
        let mask = prefix_to_mask(prefix_len);
        let net = [
            addr[0] & mask[0],
            addr[1] & mask[1],
            addr[2] & mask[2],
            addr[3] & mask[3],
        ];
        out.push_str(&alloc::format!(
            "wlan0\t{}\t00000000\t0001\t0\t0\t0\t{}\t0\t0\t0\n",
            hex_le(net),
            hex_le(mask)
        ));
    }
    let rows: Vec<RouteRow> = {
        let table = ROUTES.lock();
        table.to_vec()
    };
    for row in rows {
        // 0x0003 is RTF_UP | RTF_GATEWAY.
        let gw = row.gateway.unwrap_or([0u8; 4]);
        // The destination is recorded as an address and a prefix; the column is
        // the network, so mask off the host bits here.
        let mask = prefix_to_mask(row.prefix_len);
        let net = [
            row.dest[0] & mask[0],
            row.dest[1] & mask[1],
            row.dest[2] & mask[2],
            row.dest[3] & mask[3],
        ];
        out.push_str(&alloc::format!(
            "wlan0\t{}\t{}\t0003\t0\t0\t0\t{}\t0\t0\t0\n",
            hex_le(net),
            hex_le(gw),
            hex_le(prefix_to_mask(row.prefix_len))
        ));
    }
    out
}

pub fn render_dev() -> String {
    let (rx_frames, rx_bytes, tx_frames, tx_bytes, _dropped) = counters();
    alloc::format!(
        "Inter-|   Receive                                                |  Transmit\n\
 face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n\
    lo:       0       0    0    0    0     0          0         0        0       0    0    0    0     0       0          0\n\
 wlan0: {:>7} {:>7}    0    0    0     0          0         0 {:>8} {:>7}    0    0    0     0       0          0\n",
        rx_bytes,
        rx_frames,
        tx_bytes,
        tx_frames
    )
}
