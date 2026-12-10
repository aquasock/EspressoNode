//! A smoltcp device made of two in-memory frame queues, so the interface can be
//! polled under `NET_SOCKETS` without ever calling into the Wi-Fi blob there.
//!
//! Why this exists (core-reference API-003, core-log entry 2): this kernel's
//! `Mutex` masks interrupts for the guard's lifetime, and esp-wifi waits for a
//! contended blob mutex by raising a software interrupt to switch to its own
//! task. Under the guard that interrupt cannot be taken, so a transmit through
//! `esp_wifi_internal_tx`, or freeing a received buffer through
//! `esp_wifi_internal_free_rx_buffer`, spins forever and freezes the board.
//! esp-wifi says as much about the receive path in its own source
//! (esp-wifi 0.12.0 src/wifi/mod.rs, `WifiRxToken::consume_token`).
//!
//! The rule this module enforces by construction: only the net task touches the
//! real `WifiDevice`, and only through `ingest` and `flush`, which it calls with
//! no kernel `Mutex` held. `iface.poll` sees this device and moves bytes between
//! memory and sockets, nothing more. esp-wifi treats every EspressoOS task as one
//! "main" task when it decides who owns its locks, which is a second reason no
//! other task may call into the blob.
//!
//! The queue depths are this kernel's choice, not a Wi-Fi or TCP limit: a full
//! transmit queue makes `transmit` return None, which smoltcp treats as ordinary
//! device backpressure and retries on a later poll.

use alloc::collections::VecDeque;

use smoltcp::phy::{self, Device, DeviceCapabilities};
use smoltcp::time::Instant;

use crate::prelude::*;

/// Received frames held for the next `iface.poll`.
const RX_DEPTH: usize = 16;
/// Frames smoltcp produced that are waiting for the radio.
const TX_DEPTH: usize = 16;

pub struct QueuedDevice {
    caps: DeviceCapabilities,
    rx: VecDeque<Vec<u8>>,
    tx: VecDeque<Vec<u8>>,
}

impl QueuedDevice {
    /// Copies the real device's capabilities, so smoltcp sizes frames and
    /// checksums exactly as it would against the radio.
    pub fn new(caps: DeviceCapabilities) -> Self {
        Self {
            caps,
            rx: VecDeque::with_capacity(RX_DEPTH),
            tx: VecDeque::with_capacity(TX_DEPTH),
        }
    }

    /// Moves received frames from the radio into the receive queue.
    ///
    /// Must run outside every kernel `Mutex`: consuming an esp-wifi receive
    /// token frees the blob's buffer, which takes a blob mutex. Flush first,
    /// because esp-wifi only hands out a receive token while it could also
    /// accept a transmit.
    pub fn ingest<D: Device>(&mut self, dev: &mut D, now: Instant) -> usize {
        let mut n = 0;
        // ARP senders are collected here and committed after the loop: taking a
        // kernel Mutex while an esp-wifi receive token is alive would block the
        // blob's own bookkeeping (core-reference API-003).
        let mut learned: [Option<([u8; 4], [u8; 6])>; 4] = [None; 4];
        let mut learned_len = 0;
        while self.rx.len() < RX_DEPTH {
            let frame = match dev.receive(now) {
                Some((rx, _tx)) => phy::RxToken::consume(rx, |buf| buf.to_vec()),
                None => break,
            };
            // The token is gone by the time this line runs, so only atomics and
            // a local array are touched here.
            crate::drivers::netinfo::count_rx(frame.len());
            if learned_len < learned.len() {
                if let Some(pair) = crate::drivers::netinfo::parse_arp(&frame) {
                    learned[learned_len] = Some(pair);
                    learned_len += 1;
                }
            }
            self.rx.push_back(frame);
            n += 1;
        }
        for entry in learned.iter().flatten() {
            crate::drivers::netinfo::learn_neighbor(entry.0, entry.1);
        }
        n
    }

    /// Sends queued frames to the radio until it stops accepting them.
    ///
    /// Must run outside every kernel `Mutex`: this is the call that reaches
    /// `esp_wifi_internal_tx` and the blob's transmit mutex.
    pub fn flush<D: Device>(&mut self, dev: &mut D, now: Instant) -> usize {
        let mut n = 0;
        while !self.tx.is_empty() {
            let tok = match dev.transmit(now) {
                Some(t) => t,
                None => break,
            };
            let frame = match self.tx.pop_front() {
                Some(f) => f,
                None => break,
            };
            phy::TxToken::consume(tok, frame.len(), |buf| buf.copy_from_slice(&frame));
            crate::drivers::netinfo::count_tx(frame.len());
            n += 1;
        }
        n
    }

    /// Drops anything queued, for when the link has gone and the frames with it.
    pub fn clear(&mut self) {
        crate::drivers::netinfo::count_dropped(self.rx.len() + self.tx.len());
        self.rx.clear();
        self.tx.clear();
    }

    pub fn rx_len(&self) -> usize {
        self.rx.len()
    }

    pub fn tx_len(&self) -> usize {
        self.tx.len()
    }
}

pub struct QRxToken {
    frame: Vec<u8>,
}

impl phy::RxToken for QRxToken {
    fn consume<R, F>(self, f: F) -> R
    where
        F: FnOnce(&[u8]) -> R,
    {
        f(&self.frame)
    }
}

pub struct QTxToken<'a> {
    tx: &'a mut VecDeque<Vec<u8>>,
}

impl<'a> phy::TxToken for QTxToken<'a> {
    fn consume<R, F>(self, len: usize, f: F) -> R
    where
        F: FnOnce(&mut [u8]) -> R,
    {
        let mut buf = alloc::vec![0u8; len];
        let r = f(&mut buf);
        self.tx.push_back(buf);
        r
    }
}

impl Device for QueuedDevice {
    type RxToken<'a> = QRxToken where Self: 'a;
    type TxToken<'a> = QTxToken<'a> where Self: 'a;

    fn receive(&mut self, _timestamp: Instant) -> Option<(Self::RxToken<'_>, Self::TxToken<'_>)> {
        // A received frame may need a reply, so hand one out only while there
        // is room to queue that reply.
        if self.tx.len() >= TX_DEPTH {
            return None;
        }
        let frame = self.rx.pop_front()?;
        Some((QRxToken { frame }, QTxToken { tx: &mut self.tx }))
    }

    fn transmit(&mut self, _timestamp: Instant) -> Option<Self::TxToken<'_>> {
        if self.tx.len() >= TX_DEPTH {
            return None;
        }
        Some(QTxToken { tx: &mut self.tx })
    }

    fn capabilities(&self) -> DeviceCapabilities {
        self.caps.clone()
    }
}
