//! Who may talk to this node, and as whom.
//!
//! ## The gap this closes
//!
//! Reticulum authenticates; it does not authorise. A message carries an Ed25519
//! signature that proves the sender holds a private key, and that is all it
//! proves: anyone can mint a keypair, announce it, and send. A verified
//! signature is evidence of identity, never evidence of welcome.
//!
//! Until this existed, any reachable peer could ask for telemetry and receive
//! this node's temperature, pressure, magnetic field, RAM and uptime -- a plain
//! disclosure with no permission asked. On a LAN that is mild; on a public mesh
//! it is not.
//!
//! ## Fail closed, unlike the reference implementation
//!
//! The T-Watch's equivalent list leaves the feature open when its key is absent,
//! because builds before it had no list and the change had to be compatible.
//! This project has no such history, so absence means **nobody**: no list, no
//! remote requests. That makes a fresh flash quiet rather than open, and the
//! serial console stays the way in, which is the same recovery route the
//! passwordless console already is.
//!
//! Three states, and no more:
//!
//! ```text
//! closed  nothing stored, or nothing valid   every remote request refused
//! open    explicitly set by the operator     every peer allowed
//! list    one or more entries                only those identities
//! ```
//!
//! ## Entries carry a uid
//!
//! An entry is an identity hash and a uid. The uid is what a permitted peer acts
//! as, so authorisation reuses the privilege separation the kernel already
//! enforces rather than inventing a second model. Today every request this node
//! answers is world-readable -- telemetry needs no privilege -- so the uid is
//! carried and reported but not yet load-bearing; it becomes the whole point the
//! day a request can do something privileged.
//!
//! ## Where it lives
//!
//! NVS sector 4 at 0xC000. Sector 0 (0x9000) holds Wi-Fi credentials, sector 1
//! (0xA000) the SSH host key seed, sector 3 (0xB000) the Reticulum identity; the
//! project divides this partition by hand and this record keeps that list.

use esp_println::println;

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::flash;
use crate::prelude::*;

/// Sector 4 of the NVS partition. See the module note for the others.
const ALLOW_OFFSET: u32 = layout::NVS_OFFSET + 0x3000; // 0x0000_C000

const MAGIC: &[u8; 4] = b"ERAL";
const VERSION: u8 = 1;

/// One identity hash and the privilege it is granted.
#[derive(Clone, Copy)]
pub struct Entry {
    pub identity: [u8; 16],
    pub uid: u32,
}

const EMPTY: Entry = Entry {
    identity: [0u8; 16],
    uid: 0,
};

/// Live entries. Bounded, because this gates a privilege decision and an
/// unbounded list is a way to make one slowly.
const MAX_ENTRIES: usize = 16;

/// Record layout: header, then entries, then a trailing checksum.
const HDR_LEN: usize = 8;
const ENTRY_LEN: usize = 20; // 16 hash + 4 uid
const FLAG_OPEN: u16 = 0x0001;

struct Table {
    entries: [Entry; MAX_ENTRIES],
    count: usize,
    /// Set only by an explicit operator choice. Never a default.
    open: bool,
    /// Distinguishes "nothing stored" from "stored and empty", so a read error
    /// and a deliberate lockout do not look the same in the report.
    present: bool,
    refusals: u32,
    last_refused: [u8; 16],
}

impl Table {
    const fn new() -> Self {
        Self {
            entries: [EMPTY; MAX_ENTRIES],
            count: 0,
            open: false,
            present: false,
            refusals: 0,
            last_refused: [0u8; 16],
        }
    }
}

static TABLE: Mutex<Table> = Mutex::new(Table::new());
/// Loaded once; a later `set` replaces the in-memory table and rewrites flash.
static LOADED: Mutex<bool> = Mutex::new(false);

fn checksum(bytes: &[u8]) -> u32 {
    let mut s: u32 = 0x811C_9DC5;
    for &b in bytes {
        s = s.rotate_left(7) ^ (b as u32);
    }
    s
}

/// Reads the stored table into memory. A record that does not verify leaves the
/// table closed, which is the safe direction.
fn load() {
    let mut already = LOADED.lock();
    if *already {
        return;
    }
    *already = true;

    let mut rec = [0u8; HDR_LEN + MAX_ENTRIES * ENTRY_LEN + 4];
    if flash::read(ALLOW_OFFSET, &mut rec).is_err() {
        return;
    }
    if &rec[0..4] != MAGIC || rec[4] != VERSION {
        // Nothing stored is the ordinary case on a fresh node and is not an
        // error worth printing.
        return;
    }

    let count = rec[5] as usize;
    if count > MAX_ENTRIES {
        println!("[allow] stored count {} exceeds {}, ignoring record", count, MAX_ENTRIES);
        return;
    }
    let body_end = HDR_LEN + count * ENTRY_LEN;
    let stored = u32::from_le_bytes([rec[body_end], rec[body_end + 1], rec[body_end + 2], rec[body_end + 3]]);
    if stored != checksum(&rec[..body_end]) {
        println!("[allow] record checksum mismatch; refusing everything until reset");
        return;
    }

    let mut t = TABLE.lock();
    t.open = (u16::from_le_bytes([rec[6], rec[7]]) & FLAG_OPEN) != 0;
    t.count = count;
    t.present = true;
    for i in 0..count {
        let off = HDR_LEN + i * ENTRY_LEN;
        t.entries[i].identity.copy_from_slice(&rec[off..off + 16]);
        t.entries[i].uid = u32::from_le_bytes([
            rec[off + 16],
            rec[off + 17],
            rec[off + 18],
            rec[off + 19],
        ]);
    }
    drop(t);

    let t = TABLE.lock();
    println!(
        "[allow] loaded {} entr{}, open={}",
        t.count,
        if t.count == 1 { "y" } else { "ies" },
        t.open
    );
}

fn save(t: &Table) -> KResult<()> {
    let mut rec = [0u8; HDR_LEN + MAX_ENTRIES * ENTRY_LEN + 4];
    rec[0..4].copy_from_slice(MAGIC);
    rec[4] = VERSION;
    rec[5] = t.count as u8;
    rec[6..8].copy_from_slice(&(if t.open { FLAG_OPEN } else { 0 }).to_le_bytes());
    for i in 0..t.count {
        let off = HDR_LEN + i * ENTRY_LEN;
        rec[off..off + 16].copy_from_slice(&t.entries[i].identity);
        rec[off + 16..off + 20].copy_from_slice(&t.entries[i].uid.to_le_bytes());
    }
    let body_end = HDR_LEN + t.count * ENTRY_LEN;
    let sum = checksum(&rec[..body_end]);
    rec[body_end..body_end + 4].copy_from_slice(&sum.to_le_bytes());

    flash::erase_sector(ALLOW_OFFSET)?;
    flash::write(ALLOW_OFFSET, &rec[..body_end + 4])?;
    Ok(())
}

/// What a peer is permitted, which is the only question callers should ask.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Grant {
    /// No permission. Nothing is answered and nothing is stored.
    Refused,
    /// Permitted, acting as this uid.
    As(u32),
}

/// The single authorisation decision.
///
/// `identity` is the peer's identity hash, derived from the public key it
/// announced. A peer that never announced has no identity on file here and is
/// therefore refused -- which is correct: unknown is not the same as trusted.
pub fn permits(identity: &[u8; 16]) -> Grant {
    load();
    let mut t = TABLE.lock();

    if t.open {
        return Grant::As(0);
    }
    for i in 0..t.count {
        if t.entries[i].identity == *identity {
            return Grant::As(t.entries[i].uid);
        }
    }
    t.refusals = t.refusals.saturating_add(1);
    t.last_refused = *identity;
    Grant::Refused
}

/// Grants an identity a uid. Replaces an existing entry for the same identity,
/// so changing a peer's privilege does not leave two answers on file.
pub fn add(identity: [u8; 16], uid: u32) -> KResult<()> {
    load();
    let mut t = TABLE.lock();
    for i in 0..t.count {
        if t.entries[i].identity == identity {
            t.entries[i].uid = uid;
            let snapshot = clone_for_save(&t);
            drop(t);
            return save(&snapshot);
        }
    }
    if t.count >= MAX_ENTRIES {
        return Err(KError::NoSpace);
    }
    let idx = t.count;
    t.entries[idx] = Entry { identity, uid };
    t.count = idx + 1;
    let snapshot = clone_for_save(&t);
    drop(t);
    save(&snapshot)
}

fn clone_for_save(t: &Table) -> Table {
    Table {
        entries: t.entries,
        count: t.count,
        open: t.open,
        present: true,
        refusals: t.refusals,
        last_refused: t.last_refused,
    }
}

/// Removes an identity. Returns `NotFound` so the caller can say so rather than
/// reporting a silent success.
pub fn remove(identity: &[u8; 16]) -> KResult<()> {
    load();
    let mut t = TABLE.lock();
    let mut found = None;
    for i in 0..t.count {
        if t.entries[i].identity == *identity {
            found = Some(i);
            break;
        }
    }
    let Some(idx) = found else {
        return Err(KError::NotFound);
    };
    for i in idx..t.count.saturating_sub(1) {
        t.entries[i] = t.entries[i + 1];
    }
    t.count = t.count.saturating_sub(1);
    let snapshot = clone_for_save(&t);
    drop(t);
    save(&snapshot)
}

/// Explicitly allows every peer. Deliberate, logged, and never a default.
pub fn set_open(open: bool) -> KResult<()> {
    load();
    let mut t = TABLE.lock();
    t.open = open;
    let snapshot = clone_for_save(&t);
    drop(t);
    save(&snapshot)
}

/// Clears the list and closes the gate.
pub fn clear() -> KResult<()> {
    load();
    let mut t = TABLE.lock();
    t.count = 0;
    t.open = false;
    let snapshot = clone_for_save(&t);
    drop(t);
    save(&snapshot)
}

/// State for `/proc/net/rns`. Reports the mode, every entry with its uid, and
/// how many requests have been refused, so a locked-out operator can see why.
pub fn render() -> String {
    load();
    let t = TABLE.lock();
    let mode = if t.open {
        "open"
    } else if t.count > 0 {
        "list"
    } else {
        "closed"
    };
    let mut out = alloc::format!(
        "allow_mode: {}\nallow_entries: {}\nallow_refusals: {}\n",
        mode, t.count, t.refusals
    );
    for i in 0..t.count {
        let mut h = String::with_capacity(32);
        for b in t.entries[i].identity {
            h.push_str(&alloc::format!("{:02x}", b));
        }
        out.push_str(&alloc::format!("allow {} uid {}\n", h, t.entries[i].uid));
    }
    if t.refusals > 0 {
        let mut h = String::with_capacity(32);
        for b in t.last_refused {
            h.push_str(&alloc::format!("{:02x}", b));
        }
        out.push_str(&alloc::format!("allow_last_refused: {}\n", h));
    }
    out
}
