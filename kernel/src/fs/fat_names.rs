//! Pure name and timestamp logic for writing FAT32 directory entries.
//!
//! Everything here is a function of its arguments: no disk access, no allocation
//! beyond the returned vectors, no global state. That is deliberate, because
//! these are the places a FAT writer gets subtly wrong -- an 8.3 name that
//! collides, an LFN checksum computed over the wrong bytes, a sequence bit on
//! the wrong fragment -- and they can all be tested without a card.
//!
//! The reader in `fat32.rs` is the specification here: what `short_name` renders
//! and what `LfnBuf::push` assembles define the layout these functions produce.

use crate::prelude::*;

/// Length of a short directory entry name, base and extension together, as
/// stored on disk without a dot.
pub const SHORT_NAME_LEN: usize = 11;
pub const DIR_ENTRY_LEN: usize = 32;

/// Bytes of the 11 that are the base name.
const BASE_LEN: usize = 8;
/// Bytes that are the extension.
const EXT_LEN: usize = 3;

/// Characters FAT permits in an 8.3 name beyond letters and digits.
///
/// The list is the commonly implemented safe subset. FAT technically allows more,
/// but a name that only uses this set is accepted by every reader, and rejecting
/// the rest costs nothing because anything unusual is carried by the long name.
fn allowed_short_char(b: u8) -> bool {
    b.is_ascii_uppercase() || b.is_ascii_digit() || matches!(
        b,
        b'$' | b'%' | b'\'' | b'-' | b'_' | b'@' | b'~' | b'`' | b'!' | b'(' | b')' | b'{' | b'}'
            | b'^' | b'#' | b'&'
    )
}

/// Device names that must never be used as a short name, because a reader may
/// interpret them as hardware rather than a file. Windows refuses to create them
/// and some tools misbehave on encountering them.
fn is_reserved_base(base: &str) -> bool {
    const RESERVED: [&str; 22] = [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ];
    RESERVED.iter().any(|r| *r == base)
}

/// A generated 8.3 name and the case flags that go beside it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShortName {
    /// Eleven bytes, space padded, base then extension, no dot.
    pub name: [u8; SHORT_NAME_LEN],
    /// The NT reserved byte: bit 3 marks a lower-case base, bit 4 a lower-case
    /// extension. Storing these lets a PC show `readme.txt` instead of
    /// `README.TXT` without needing a long name at all.
    pub ntres: u8,
}

impl ShortName {
    fn blank() -> Self {
        ShortName {
            name: [b' '; SHORT_NAME_LEN],
            ntres: 0,
        }
    }

    /// The rendered form, for tests and diagnostics.
    pub fn render(&self) -> String {
        let mut s = String::new();
        for &b in self.name[..BASE_LEN].iter() {
            if b == b' ' {
                break;
            }
            s.push(b as char);
        }
        let mut ext = String::new();
        for &b in self.name[BASE_LEN..].iter() {
            if b == b' ' {
                break;
            }
            ext.push(b as char);
        }
        if !ext.is_empty() {
            s.push('.');
            s.push_str(&ext);
        }
        s
    }
}

/// Splits a name into base and extension at the last dot, with FAT's rules:
/// a leading dot belongs to the base (it is not an extension separator), and only
/// the final dot separates.
fn split_name(name: &str) -> (&str, &str) {
    match name.rfind('.') {
        Some(0) | None => (name, ""),
        Some(i) => (&name[..i], &name[i + 1..]),
    }
}

fn to_short_chars(s: &str) -> (Vec<u8>, bool) {
    let mut out = Vec::new();
    let mut all_lower = true;
    for ch in s.chars() {
        let up = ch.to_ascii_uppercase();
        if !up.is_ascii() {
            // Non-ASCII cannot survive an 8.3 name; it is carried by the long
            // name instead and dropped here.
            all_lower = false;
            continue;
        }
        let b = up as u8;
        if !allowed_short_char(b) {
            all_lower = false;
            continue;
        }
        if ch.is_ascii_uppercase() {
            all_lower = false;
        }
        out.push(b);
    }
    let lower = all_lower && !out.is_empty();
    (out, lower)
}

/// Builds an 8.3 name for `long`, avoiding anything in `taken`.
///
/// A name that already fits 8.3 is used directly, with the case flags set when
/// the caller's name is lower case. Otherwise the base is truncated to six
/// characters and `~N` appended, with N increasing until it is free. Reserved
/// device names are quoted with a `~1` suffix because they cannot be used bare.
///
/// `taken` holds rendered names in upper case, which is the form the caller can
/// obtain by listing the directory with `readdir` and upper-casing; comparison
/// here is case-insensitive for that reason.
pub fn short_name_for(long: &str, taken: &[String]) -> ShortName {
    let (base_s, ext_s) = split_name(long);
    let (base_chars, base_lower) = to_short_chars(base_s);
    let (mut ext_chars, ext_lower) = to_short_chars(ext_s);
    ext_chars.truncate(EXT_LEN);

    let base_string: String = base_chars.iter().map(|&b| b as char).collect();
    let fits = base_chars.len() <= BASE_LEN && !is_reserved_base(&base_string);

    let mut candidate = ShortName::blank();
    if fits && !base_chars.is_empty() {
        candidate.name[..base_chars.len()].copy_from_slice(&base_chars);
        candidate.name[BASE_LEN..BASE_LEN + ext_chars.len()].copy_from_slice(&ext_chars);
        if base_lower {
            candidate.ntres |= 0x08;
        }
        if ext_lower {
            candidate.ntres |= 0x10;
        }
        if !is_taken(&candidate, taken) {
            return candidate;
        }
        // Falls through to the numbered form, which is what a PC does too: an
        // existing README.TXT and a new readme.txt become README.TXT and
        // README~1.TXT rather than overwriting.
    }

    for n in 1..=9999u32 {
        let suffix = alloc::format!("~{}", n);
        let keep = BASE_LEN.saturating_sub(suffix.len());
        let mut cand = ShortName::blank();
        let mut written = 0usize;
        for &b in base_chars.iter().take(keep) {
            cand.name[written] = b;
            written += 1;
        }
        for b in suffix.bytes() {
            if written < BASE_LEN {
                cand.name[written] = b;
                written += 1;
            }
        }
        if written == 0 {
            // A name with no usable characters at all still needs a base.
            cand.name[0] = b'~';
        }
        for (i, &b) in ext_chars.iter().enumerate() {
            cand.name[BASE_LEN + i] = b;
        }
        if !is_taken(&cand, taken) {
            return cand;
        }
    }

    // Every suffix is used. The caller is told "no" rather than handed a name
    // that would collide.
    let mut fallback = ShortName::blank();
    fallback.name[0] = b'~';
    fallback
}

fn is_taken(cand: &ShortName, taken: &[String]) -> bool {
    let rendered = cand.render().to_ascii_uppercase();
    taken.iter().any(|t| t.to_ascii_uppercase() == rendered)
}

/// The checksum a long-name entry carries in its byte 13.
///
/// It is computed over the eleven bytes of the short name with a rotate-right and
/// add, which is the algorithm every FAT implementation shares. A wrong checksum
/// makes a reader ignore the long name and show the 8.3 alias, which looks like a
/// cosmetic fault rather than a bug.
pub fn lfn_checksum(short: &[u8; SHORT_NAME_LEN]) -> u8 {
    let mut sum: u8 = 0;
    for &b in short.iter() {
        sum = sum.rotate_right(1).wrapping_add(b);
    }
    sum
}

/// The code units of `name` as FAT stores them.
///
/// Non-ASCII characters are dropped rather than replaced: the reader substitutes
/// '?' for them anyway, and storing something the reader cannot reproduce would
/// make the name on disk disagree with the name on the PC.
fn lfn_units(name: &str) -> Vec<u16> {
    name.chars()
        .filter(|c| c.is_ascii())
        .map(|c| c as u16)
        .collect()
}

/// Builds the 0x0F entries for `long`, in the order they must be written.
///
/// FAT stores long-name fragments immediately BEFORE the short entry they belong
/// to, and numbers them 1..n with a `0x40` bit on the fragment that holds the END
/// of the name. Because the first fragment is stored LAST, this returns them in
/// descending sequence order, which is ascending memory order on disk.
///
/// An all-ASCII name that already fits 8.3 needs no long entry at all and yields
/// an empty vector; the caller writes only the short entry in that case.
pub fn lfn_entries(long: &str, short: &ShortName) -> Vec<[u8; DIR_ENTRY_LEN]> {
    // A name the 8.3 entry already reproduces, including its case flags, needs no
    // long name at all. Writing one anyway is not wrong, but it wastes entries and
    // makes a name written by this kernel differ from one written by a PC for no
    // reason.
    if long.eq_ignore_ascii_case(&short.render()) {
        return Vec::new();
    }
    let checksum = lfn_checksum(&short.name);
    let units = lfn_units(long);
    if units.is_empty() {
        return Vec::new();
    }
    let mut chunks: Vec<Vec<u16>> = units.chunks(13).map(|c| c.to_vec()).collect();

    // A name whose length is an exact multiple of 13 still needs a terminator
    // entry, otherwise the reader has no NUL to stop at and runs into the short
    // name's bytes.
    if units.len() % 13 == 0 {
        chunks.push(Vec::new());
    }
    let count = chunks.len();
    if count > 20 {
        // 255 bytes is the FAT long-name ceiling; refusing is better than
        // silently truncating a name the caller will look for later.
        return Vec::new();
    }

    let mut out: Vec<[u8; DIR_ENTRY_LEN]> = Vec::with_capacity(count);
    for (i, chunk) in chunks.iter().enumerate().rev() {
        let mut e = [0u8; DIR_ENTRY_LEN];
        let seq = (i + 1) as u8;
        e[0] = if i + 1 == count { seq | 0x40 } else { seq };
        e[11] = 0x0F; // ATTR_LFN
        e[13] = checksum;

        // The 13 units are split 5 / 6 / 2 across the entry, skipping the
        // attribute, type and checksum bytes between them. These offsets mirror
        // LfnBuf::push in fat32.rs, which is what will read them back.
        let mut units13 = [0xFFFFu16; 13];
        for (j, u) in chunk.iter().enumerate() {
            units13[j] = *u;
        }
        if chunk.len() < 13 {
            // Terminate with a NUL after the final character, then pad with
            // 0xFFFF as the specification requires.
            if chunk.len() < 13 {
                units13[chunk.len()] = 0x0000;
            }
        }

        for (j, off) in [1usize, 3, 5, 7, 9].iter().enumerate() {
            e[*off..*off + 2].copy_from_slice(&units13[j].to_le_bytes());
        }
        for (j, off) in [14usize, 16, 18, 20, 22, 24].iter().enumerate() {
            e[*off..*off + 2].copy_from_slice(&units13[5 + j].to_le_bytes());
        }
        for (j, off) in [28usize, 30].iter().enumerate() {
            e[*off..*off + 2].copy_from_slice(&units13[11 + j].to_le_bytes());
        }
        out.push(e);
    }
    out
}

/// FAT date and time words for a Unix timestamp, or `(0, 0)` when the clock is
/// not set.
///
/// FAT's epoch is 1980 and its time fields are local time with two-second
/// resolution. A clock earlier than that epoch is not representable, and this
/// kernel's clock counts from boot until something sets it. Recording a
/// plausible-looking 1980 date in that case would be inventing a fact, so the
/// fields are zeroed, which every reader shows as "no timestamp".
pub fn fat_datetime(epoch_secs: Option<u64>) -> (u16, u16) {
    let secs = match epoch_secs {
        Some(s) => s,
        None => return (0, 0),
    };
    // 1980-01-01T00:00:00Z as a Unix timestamp.
    const FAT_EPOCH: u64 = 315_532_800;
    if secs < FAT_EPOCH {
        return (0, 0);
    }
    // Days are counted from the UNIX epoch, not from FAT's, because the
    // civil-from-days conversion below is defined against 1970-01-01. Counting
    // from 1980 and feeding it in produced dates ten years early, which is the
    // kind of error that looks like a plausible timestamp rather than a fault.
    let days = secs / 86_400;
    let rem = secs % 86_400;

    let hour = (rem / 3600) as u16;
    let minute = ((rem % 3600) / 60) as u16;
    let second = (rem % 60) as u16;

    // Civil-from-days, the standard 400-year era algorithm. Counting month by
    // month would be simpler but wrong across leap years.
    let z = days as i64 + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u16;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u16;
    let year = if m <= 2 { y + 1 } else { y };

    let fat_year = (year - 1980).clamp(0, 127) as u16;

    let date = (fat_year << 9) | (m << 5) | d;
    let time = (hour << 11) | (minute << 5) | (second / 2);
    (date, time)
}
