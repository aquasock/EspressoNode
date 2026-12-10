#![allow(dead_code)]

//! fat32 -- a read-only FAT32 filesystem over the microSD block device.
//!
//! Stage C. The card in the carrier is a FAT32 volume inside an MBR partition,
//! and the point of it is bulk storage that can be carried to a PC, so this reads
//! the layout a PC writes rather than imposing one of our own.
//!
//! It is deliberately read-only. The card holds the operator's data, and a
//! filesystem that cannot write to it cannot corrupt it while the read path is
//! still being proved. Write support is a separate decision and a separate risk,
//! because FAT has no journal: a write interrupted by a power cut leaves the
//! volume inconsistent with no way to detect it afterwards.
//!
//! What it does not do, and says so rather than pretending:
//!  * long names are read as their 8.3 alias; no LFN assembly
//!  * no allocation, deletion or timestamp updates
//!  * no FAT12/FAT16, no exFAT
//!
//! Offsets into the on-disk structures are named constants below rather than
//! literals, so one can be checked against the FAT specification without
//! counting bytes.

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::sd::{self, SECTOR_SIZE};
use crate::prelude::*;
use crate::vfs::inode::{
    default_mode, kind_code, DirEntry, FileSystem, FsStat, Inode, InodeKind, StatMeta,
};

// --- BPB field offsets (BIOS Parameter Block) ------------------------------
const BPB_BYTES_PER_SEC: usize = 11;
const BPB_SEC_PER_CLUS: usize = 13;
const BPB_RSVD_SEC_CNT: usize = 14;
const BPB_NUM_FATS: usize = 16;
const BPB_ROOT_ENT_CNT: usize = 17;
const BPB_TOT_SEC_32: usize = 32;
const BPB_FAT_SZ_32: usize = 36;
const BPB_ROOT_CLUS: usize = 44;
const BPB_VOL_LABEL: usize = 71;
const BPB_FS_TYPE: usize = 82;
const SIG_OFF: usize = 510;
const SIG_VAL: u16 = 0xAA55;

// --- 32-byte directory entry ----------------------------------------------
const DIR_NAME: usize = 0;
const DIR_ATTR: usize = 11;
const DIR_NTRES: usize = 12;
const DIR_CLUS_HI: usize = 20;
const DIR_CLUS_LO: usize = 26;
const DIR_SIZE: usize = 28;
const DIR_ENTRY_LEN: usize = 32;

const ATTR_VOLUME_ID: u8 = 0x08;
const ATTR_DIRECTORY: u8 = 0x10;
const ATTR_LFN: u8 = 0x0F;

const DIR_ENTRY_FREE: u8 = 0xE5;
const DIR_ENTRY_END: u8 = 0x00;

/// First value that marks end-of-chain in a FAT32 table entry.
const FAT_EOC_MIN: u32 = 0x0FFF_FFF8;

#[derive(Clone, Copy, Debug)]
struct Geometry {
    bytes_per_sec: u32,
    sec_per_clus: u32,
    rsvd_secs: u32,
    num_fats: u32,
    fat_lba: u32,
    fat_size: u32,
    root_cluster: u32,
    /// First LBA of the data region, which is where cluster 2 begins.
    data_lba: u32,
    /// Total clusters; used for capacity and for bound checks.
    cluster_count: u32,
}

/// The volume, behind an Arc so every inode can reach it.
///
/// `FileSystem::root()` is handed `&self` but must produce an inode that owns a
/// handle on the volume, so the shared state lives in an inner Arc. That is the
/// same shape `LittleFs` already uses, and it avoids both a global and a
/// self-reference.
pub struct Fat32Inner {
    geom: Geometry,
    /// Serialises card access. The block device has no lock above the SPI bus, so
    /// two tasks reading through this filesystem could interleave sectors; the
    /// filesystem owns that serialisation because it is the layer that knows a
    /// sector read belongs to a larger operation.
    lock: Mutex<()>,
}

/// A mounted FAT32 volume.
pub struct Fat32 {
    inner: Arc<Fat32Inner>,
}

impl Fat32 {
    /// Probes the card and mounts the FAT32 volume on it.
    pub fn mount() -> KResult<Arc<Fat32>> {
        Ok(Arc::new(Fat32 {
            inner: Fat32Inner::probe()?,
        }))
    }
}

impl Fat32Inner {
    fn probe() -> KResult<Arc<Fat32Inner>> {
        let mut mbr = [0u8; SECTOR_SIZE];
        sd::read_block(0, &mut mbr)?;
        if u16::from_le_bytes([mbr[SIG_OFF], mbr[SIG_OFF + 1]]) != SIG_VAL {
            return Err(KError::Corrupt);
        }

        // Located from the MBR rather than assumed at LBA 2048. The operator's
        // card happens to start there, but a card formatted elsewhere would not,
        // and reading the wrong sector as a BPB yields a volume that looks
        // corrupt instead of absent.
        let mut part_lba = 0u32;
        for i in 0..4 {
            let e = 446 + i * 16;
            let ptype = mbr[e + 4];
            if ptype == 0x0B || ptype == 0x0C || ptype == 0x06 || ptype == 0x04 || ptype == 0x01 {
                part_lba = u32::from_le_bytes([mbr[e + 8], mbr[e + 9], mbr[e + 10], mbr[e + 11]]);
                break;
            }
        }
        if part_lba == 0 {
            return Err(KError::NotFound);
        }

        let mut bpb = [0u8; SECTOR_SIZE];
        sd::read_block(part_lba, &mut bpb)?;
        if u16::from_le_bytes([bpb[SIG_OFF], bpb[SIG_OFF + 1]]) != SIG_VAL {
            return Err(KError::Corrupt);
        }

        let bytes_per_sec =
            u16::from_le_bytes([bpb[BPB_BYTES_PER_SEC], bpb[BPB_BYTES_PER_SEC + 1]]) as u32;
        let sec_per_clus = bpb[BPB_SEC_PER_CLUS] as u32;
        let rsvd_secs =
            u16::from_le_bytes([bpb[BPB_RSVD_SEC_CNT], bpb[BPB_RSVD_SEC_CNT + 1]]) as u32;
        let num_fats = bpb[BPB_NUM_FATS] as u32;
        let root_ent_cnt =
            u16::from_le_bytes([bpb[BPB_ROOT_ENT_CNT], bpb[BPB_ROOT_ENT_CNT + 1]]) as u32;
        let tot_sec = le32(&bpb, BPB_TOT_SEC_32);
        let fat_size = le32(&bpb, BPB_FAT_SZ_32);
        let root_cluster = le32(&bpb, BPB_ROOT_CLUS);

        // The three facts that separate FAT32 from FAT16, checked rather than
        // assumed: a non-zero 32-bit FAT size, a zero root-entry count, and a
        // 512-byte sector.
        if fat_size == 0 || root_ent_cnt != 0 {
            return Err(KError::NotSupported);
        }
        if bytes_per_sec != 512 {
            return Err(KError::NotSupported);
        }
        if sec_per_clus == 0 || !sec_per_clus.is_power_of_two() {
            return Err(KError::Corrupt);
        }

        let fat_lba = part_lba + rsvd_secs;
        let data_lba = fat_lba + num_fats * fat_size;
        let data_secs = tot_sec.saturating_sub(rsvd_secs + num_fats * fat_size);
        let cluster_count = data_secs / sec_per_clus;

        let label = String::from(
            core::str::from_utf8(&bpb[BPB_VOL_LABEL..BPB_VOL_LABEL + 11])
                .unwrap_or("")
                .trim_end(),
        );
        let fs_type = core::str::from_utf8(&bpb[BPB_FS_TYPE..BPB_FS_TYPE + 8]).unwrap_or("?");

        esp_println::println!(
            "[fat32] volume at LBA {}, {} B/sector x {} = {} B/cluster, {} clusters, label \"{}\", type {}",
            part_lba,
            bytes_per_sec,
            sec_per_clus,
            bytes_per_sec * sec_per_clus,
            cluster_count,
            label,
            fs_type
        );

        Ok(Arc::new(Fat32Inner {
            geom: Geometry {
                bytes_per_sec,
                sec_per_clus,
                rsvd_secs,
                num_fats,
                fat_lba,
                fat_size,
                root_cluster,
                data_lba,
                cluster_count,
            },
            lock: Mutex::new(()),
        }))
    }

    fn cluster_bytes(&self) -> u32 {
        self.geom.bytes_per_sec * self.geom.sec_per_clus
    }

    fn cluster_lba(&self, cluster: u32) -> KResult<u32> {
        if cluster < 2 || cluster >= self.geom.cluster_count + 2 {
            return Err(KError::InvalidArgument);
        }
        Ok(self.geom.data_lba + (cluster - 2) * self.geom.sec_per_clus)
    }

    /// Next cluster in the chain, or None at end of chain.
    ///
    /// The entry is 32 bits but only the low 28 are the cluster number; the top
    /// four are reserved. Masking them off matters: a valid entry read without
    /// the mask can look like a cluster far outside the volume.
    fn next_cluster(&self, cluster: u32) -> KResult<Option<u32>> {
        let entry_off = cluster as u64 * 4;
        let sector = (entry_off / SECTOR_SIZE as u64) as u32;
        let within = (entry_off % SECTOR_SIZE as u64) as usize;

        let mut buf = [0u8; SECTOR_SIZE];
        sd::read_block(self.geom.fat_lba + sector, &mut buf)?;

        let next = le32(&buf, within) & 0x0FFF_FFFF;
        if next >= FAT_EOC_MIN {
            Ok(None)
        } else if next < 2 {
            // 0 is a free cluster and 1 is reserved; either inside a chain means
            // the volume is damaged, and following it would loop or re-read
            // cluster 2 forever.
            Err(KError::Corrupt)
        } else {
            Ok(Some(next))
        }
    }

    /// Reads up to `buf.len()` bytes of the file whose data begins at
    /// `start_cluster` and whose length is `size`, starting at byte `off`.
    fn read_chain(
        &self,
        start_cluster: u32,
        size: u64,
        off: u64,
        buf: &mut [u8],
    ) -> KResult<usize> {
        if off >= size {
            return Ok(0);
        }
        let want = buf.len().min(size.saturating_sub(off) as usize);
        let clus_bytes = self.cluster_bytes() as u64;

        // Skip whole clusters to reach the one holding `off` rather than walking
        // from the file's first byte and discarding: a large directory would
        // otherwise re-read its chain from the start for every entry.
        let mut skip = off / clus_bytes;
        let mut cluster = start_cluster;
        while skip > 0 {
            cluster = self.next_cluster(cluster)?.ok_or(KError::Corrupt)?;
            skip -= 1;
        }
        let mut within = (off % clus_bytes) as usize;

        let mut done = 0usize;
        let mut sector = [0u8; SECTOR_SIZE];
        while done < want {
            let lba = self.cluster_lba(cluster)? + (within / SECTOR_SIZE) as u32;
            sd::read_block(lba, &mut sector)?;
            let in_sec = within % SECTOR_SIZE;
            let n = (SECTOR_SIZE - in_sec).min(want - done);
            buf[done..done + n].copy_from_slice(&sector[in_sec..in_sec + n]);
            done += n;
            within += n;
            if within >= clus_bytes as usize {
                within = 0;
                // A chain that ends before the declared size is a truncated file;
                // the caller gets the bytes that exist, which is what every other
                // FAT implementation does and is better than failing the read.
                match self.next_cluster(cluster)? {
                    Some(c) => cluster = c,
                    None => break,
                }
            }
        }
        Ok(done)
    }

    fn stat(&self) -> FsStat {
        let clus = self.cluster_bytes() as u64;
        FsStat {
            total_bytes: self.geom.cluster_count as u64 * clus,
            used_bytes: 0,
            block_size: self.cluster_bytes(),
        }
    }
}

fn le32(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
}

/// One file or directory on the volume.
pub struct FatInode {
    fs: Arc<Fat32Inner>,
    /// First cluster; 0 for an empty file.
    cluster: u32,
    size: u64,
    is_dir: bool,
    name: String,
}

impl FatInode {
    fn new(fs: Arc<Fat32Inner>, cluster: u32, size: u64, is_dir: bool, name: String) -> Arc<Self> {
        Arc::new(FatInode {
            fs,
            cluster,
            size,
            is_dir,
            name,
        })
    }

    /// A directory has no size field on FAT, so a chain read for one is bounded
    /// by the chain itself. Handing read_chain a large size makes it stop at
    /// end-of-chain instead of at a byte count.
    fn stream_size(&self) -> u64 {
        if self.is_dir {
            u64::MAX / 2
        } else {
            self.size
        }
    }

    /// Reads one 32-byte entry at a byte offset within the directory.
    fn entry_at(&self, off: u64) -> KResult<Option<[u8; DIR_ENTRY_LEN]>> {
        let mut e = [0u8; DIR_ENTRY_LEN];
        let n = self
            .fs
            .read_chain(self.cluster, self.stream_size(), off, &mut e)?;
        if n < DIR_ENTRY_LEN {
            return Ok(None);
        }
        Ok(Some(e))
    }
}

/// Accumulates long-name fragments from the 0x0F entries that precede a short
/// entry.
///
/// A name longer than 8.3 is stored as a run of these, each carrying 13 UTF-16
/// code units, and they appear in *reverse* order: the entry with bit 6 of its
/// sequence byte set comes first on disk and holds the tail of the name. So each
/// fragment is placed by its sequence number rather than appended, or the name
/// would read backwards.
///
/// Without this, every name over eight characters is reachable only as its
/// `TELEME~1` alias, which is what the first version of this filesystem exposed
/// and what made a directory of real files unusable from a shell.
struct LfnBuf {
    chars: [u16; 260],
    /// Highest code-unit position written plus one, so trailing NULs and slack
    /// do not end up in the name.
    end: usize,
    /// True once any fragment has been seen, so the short name is not preferred
    /// when a long one exists.
    any: bool,
}

impl LfnBuf {
    fn new() -> Self {
        LfnBuf {
            chars: [0; 260],
            end: 0,
            any: false,
        }
    }

    fn reset(&mut self) {
        self.chars = [0; 260];
        self.end = 0;
        self.any = false;
    }

    /// Places one 0x0F entry's 13 code units at their position in the name.
    fn push(&mut self, entry: &[u8; DIR_ENTRY_LEN]) {
        let seq = entry[0] & 0x1F; // low five bits; bit 6 is "last", bit 7 unused
        if seq == 0 {
            return;
        }
        self.any = true;
        let base = (seq as usize - 1) * 13;

        // The 13 units are split 5 / 6 / 2 across the entry, skipping the
        // attribute, type and checksum bytes in between. The offsets are
        // irregular, so they are written out rather than derived: a slip in a
        // computed stride would produce a name that still looks plausible.
        let mut units = [0u16; 13];
        for (j, i) in [1usize, 3, 5, 7, 9].iter().enumerate() {
            units[j] = u16::from_le_bytes([entry[*i], entry[*i + 1]]);
        }
        for (j, i) in [14usize, 16, 18, 20, 22, 24].iter().enumerate() {
            units[5 + j] = u16::from_le_bytes([entry[*i], entry[*i + 1]]);
        }
        for (j, i) in [28usize, 30].iter().enumerate() {
            units[11 + j] = u16::from_le_bytes([entry[*i], entry[*i + 1]]);
        }

        for (j, u) in units.iter().enumerate() {
            let at = base + j;
            if at < self.chars.len() {
                self.chars[at] = *u;
                if *u != 0 {
                    self.end = self.end.max(at + 1);
                }
            }
        }
    }

    /// The assembled name, or None when no fragment was seen.
    ///
    /// Code units outside ASCII are replaced rather than decoded: the rest of
    /// this system is byte-oriented and a mangled non-ASCII name would be worse
    /// than an honest placeholder, whereas the ASCII subset is what all of the
    /// operator's files use.
    fn name(&self) -> Option<String> {
        if !self.any || self.end == 0 {
            return None;
        }
        let mut s = String::new();
        for i in 0..self.end {
            let u = self.chars[i];
            if u == 0 {
                break;
            }
            if u < 0x80 {
                s.push(u as u8 as char);
            } else {
                s.push('?');
            }
        }
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
}

impl Inode for FatInode {
    fn kind(&self) -> InodeKind {
        if self.is_dir {
            InodeKind::Dir
        } else {
            InodeKind::File
        }
    }

    fn size(&self) -> u64 {
        self.size
    }

    fn inode_key(&self) -> (usize, u64) {
        (Arc::as_ptr(&self.fs) as *const () as usize, self.cluster as u64)
    }

    fn meta(&self) -> StatMeta {
        let k = self.kind();
        StatMeta {
            ino: self.cluster as u64,
            size: self.size,
            mode: default_mode(k),
            kind: kind_code(k),
            nlink: if self.is_dir { 2 } else { 1 },
            uid: 0,
            gid: 0,
            mtime: 0,
        }
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if self.is_dir {
            return Err(KError::IsADirectory);
        }
        if self.cluster < 2 {
            return Ok(0);
        }
        let _g = self.fs.lock.lock();
        self.fs.read_chain(self.cluster, self.size, off, buf)
    }

    fn write_at(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        // Read-only by construction: the volume is the operator's data and FAT
        // has no journal, so there is no version of a failed write that leaves
        // the card trustworthy.
        Err(KError::NotSupported)
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        if !self.is_dir {
            return Err(KError::NotADirectory);
        }
        let _g = self.fs.lock.lock();

        // Walked as one linear byte stream. Reading at increasing offsets and
        // letting read_chain follow the chain keeps this correct without owning
        // cursor state, which matters because two processes may list one
        // directory at once. Re-reading from the start per index is the price.
        let mut seen = 0usize;
        let mut off = 0u64;
        let mut lfn = LfnBuf::new();
        loop {
            let entry = match self.entry_at(off)? {
                Some(e) => e,
                None => return Ok(None),
            };
            off += DIR_ENTRY_LEN as u64;

            let first = entry[DIR_NAME];
            if first == DIR_ENTRY_END {
                return Ok(None);
            }
            if first == DIR_ENTRY_FREE {
                lfn.reset();
                continue;
            }
            let attr = entry[DIR_ATTR];
            // Long-name fragments are collected and used when the short entry
            // that follows them names the same file; the volume label is not a
            // file at all.
            if attr == ATTR_LFN {
                lfn.push(&entry);
                continue;
            }
            if attr & ATTR_VOLUME_ID != 0 {
                lfn.reset();
                continue;
            }
            let name = lfn.name().unwrap_or_else(|| short_name(&entry));
            lfn.reset();
            if name == "." || name == ".." || name.is_empty() {
                continue;
            }

            if seen == index {
                let clus = cluster_of(&entry);
                let is_dir = attr & ATTR_DIRECTORY != 0;
                return Ok(Some(DirEntry {
                    name,
                    kind: if is_dir { InodeKind::Dir } else { InodeKind::File },
                    ino: if clus == 0 { 1 } else { clus as u64 },
                }));
            }
            seen += 1;
        }
    }

    fn lookup(&self, name: &str) -> KResult<Arc<dyn Inode>> {
        if !self.is_dir {
            return Err(KError::NotADirectory);
        }
        let _g = self.fs.lock.lock();

        let mut off = 0u64;
        let mut lfn = LfnBuf::new();
        loop {
            let entry = match self.entry_at(off)? {
                Some(e) => e,
                None => return Err(KError::NotFound),
            };
            off += DIR_ENTRY_LEN as u64;

            let first = entry[DIR_NAME];
            if first == DIR_ENTRY_END {
                return Err(KError::NotFound);
            }
            if first == DIR_ENTRY_FREE {
                lfn.reset();
                continue;
            }
            let attr = entry[DIR_ATTR];
            if attr == ATTR_LFN {
                lfn.push(&entry);
                continue;
            }
            if attr & ATTR_VOLUME_ID != 0 {
                lfn.reset();
                continue;
            }

            let long = lfn.name();
            lfn.reset();
            let entry_name = long.unwrap_or_else(|| short_name(&entry));
            // FAT lookups are case-insensitive in practice: a PC writes
            // PROBE.TXT, a user types probe.txt, and both must find it.
            // Matched against the long name, and separately against the 8.3
            // alias, so a caller that types TELEME~1 also gets there.
            let alias = short_name(&entry);
            if entry_name.eq_ignore_ascii_case(name) || alias.eq_ignore_ascii_case(name) {
                let is_dir = attr & ATTR_DIRECTORY != 0;
                return Ok(FatInode::new(
                    self.fs.clone(),
                    cluster_of(&entry),
                    size_of(&entry),
                    is_dir,
                    entry_name,
                ));
            }
        }
    }
}

fn cluster_of(entry: &[u8; DIR_ENTRY_LEN]) -> u32 {
    ((u16::from_le_bytes([entry[DIR_CLUS_HI], entry[DIR_CLUS_HI + 1]]) as u32) << 16)
        | u16::from_le_bytes([entry[DIR_CLUS_LO], entry[DIR_CLUS_LO + 1]]) as u32
}

fn size_of(entry: &[u8; DIR_ENTRY_LEN]) -> u64 {
    le32(entry, DIR_SIZE) as u64
}

/// Renders an 8.3 directory entry as `NAME.EXT`.
///
/// The on-disk name is space-padded with no dot; the dot is implied between
/// bytes 8 and 9 when the extension is non-blank. The NT reserved byte carries
/// lower-case flags a modern formatter sets so a PC shows `readme.txt` rather
/// than `README.TXT`, and honouring them is why a name here matches what the
/// operator sees on their desktop.
fn short_name(entry: &[u8; DIR_ENTRY_LEN]) -> String {
    let ntres = entry[DIR_NTRES];
    let base_lower = ntres & 0x08 != 0;
    let ext_lower = ntres & 0x10 != 0;

    let mut base = [0u8; 8];
    base.copy_from_slice(&entry[DIR_NAME..DIR_NAME + 8]);
    // The 0x05 lead-byte escape: a name genuinely starting with 0xE5 is stored
    // as 0x05 so it is not read as a deleted entry.
    if base[0] == 0x05 {
        base[0] = 0xE5;
    }
    let mut ext = [0u8; 3];
    ext.copy_from_slice(&entry[DIR_NAME + 8..DIR_NAME + 11]);

    let mut s = String::new();
    for &b in base.iter() {
        if b == b' ' {
            break;
        }
        let c = b as char;
        s.push(if base_lower { c.to_ascii_lowercase() } else { c });
    }

    let mut ext_s = String::new();
    for &b in ext.iter() {
        if b == b' ' {
            break;
        }
        let c = b as char;
        ext_s.push(if ext_lower { c.to_ascii_lowercase() } else { c });
    }
    if !ext_s.is_empty() {
        s.push('.');
        s.push_str(&ext_s);
    }
    s
}

impl FileSystem for Fat32 {
    fn name(&self) -> &str {
        "fat32"
    }

    fn root(&self) -> Arc<dyn Inode> {
        FatInode::new(
            self.inner.clone(),
            self.inner.geom.root_cluster,
            0,
            true,
            String::from("/"),
        )
    }

    fn sync(&self) -> KResult<()> {
        // Nothing to flush: this filesystem never writes.
        Ok(())
    }

    fn stat(&self) -> FsStat {
        self.inner.stat()
    }
}
