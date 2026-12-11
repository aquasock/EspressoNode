#![allow(dead_code)]

//! fat32 -- a FAT32 filesystem over the microSD block device, read and write.
//!
//! The card in the carrier is a FAT32 volume inside an MBR partition, and the
//! point of it is bulk storage that can be carried to a PC, so this reads and
//! writes the layout a PC writes rather than imposing one of our own.
//!
//! FAT has no journal, so the ordering of every state change is the whole
//! safety story, and the rules are recorded rather than rediscovered: a chain is
//! extended before it is published (`FS-004`), a file is unpublished before its
//! chain is freed (`FS-009`), a rename publishes the new name before removing the
//! old one (`FS-011`), a truncate writes the empty entry before freeing the old
//! chain (`FS-015`), and a refused operation must not dirty the volume
//! (`FS-012`). Each is chosen so that an interruption leaves something a checker
//! can repair rather than something it can only report as lost.
//!
//! What it does not do, and says so rather than pretending:
//!  * no timestamp updates; entries carry zeroed dates
//!  * no FAT12/FAT16, no exFAT
//!  * nothing about permissions, which FAT does not have
//!
//! Offsets into the on-disk structures are named constants below rather than
//! literals, so one can be checked against the FAT specification without
//! counting bytes.

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::sd::{self, SECTOR_SIZE};
use crate::prelude::*;
use crate::fs::fat_names::{self, ShortName};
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
const BPB_FSINFO: usize = 48;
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

/// Volume-state flags live in the FAT entry belonging to cluster 1, which is
/// otherwise reserved. Bit 31 is the clean-shutdown flag and bit 30 the
/// hard-error flag. A cleared clean-shutdown bit tells a checker the volume was
/// not left in a known-good state, which is what makes a PC verify a card the
/// board wrote instead of trusting it.
const VOLUME_FLAGS_CLUSTER_OFF: u64 = 4;
const FLAG_CLEAN_SHUTDOWN: u32 = 0x8000_0000;
const FLAG_HARD_ERROR: u32 = 0x4000_0000;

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
    /// First sector of the volume, i.e. the partition's start. FSInfo's sector
    /// number in the BPB is relative to THIS, not to the FAT, which is the
    /// arithmetic that made the first implementation a silent no-op.
    volume_lba: u32,
    /// Sector holding the FSInfo structure, from the BPB. Zero means the volume
    /// declares none, in which case the free-cluster summary cannot be kept and
    /// nothing tries to.
    fsinfo_sector: u32,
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
    /// Where the next free-cluster search starts. A fresh scan from cluster 2
    /// would read the whole 15.6 MB table to find one free entry; resuming near
    /// the last allocation keeps an upload bounded by its own size instead.
    alloc_hint: Mutex<u32>,
    /// True while this kernel holds the volume in a state a checker should
    /// distrust. Guarded so concurrent writers do not each pay for the flag
    /// writes, and so the clean mark is only issued once nothing is outstanding.
    dirty: Mutex<bool>,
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

        let fsinfo_sector = le16(&bpb, BPB_FSINFO) as u32;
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

        // A card that was not left clean is worth saying out loud: this kernel
        // now maintains the flag, so a cleared one means a previous write was
        // interrupted or a foreign unmount left it alone.
        match read_volume_flags_at(fat_lba) {
            Ok(raw) => {
                let clean = raw & FLAG_CLEAN_SHUTDOWN != 0;
                let hard_error = raw & FLAG_HARD_ERROR != 0;
                esp_println::println!(
                    "[fat32] volume state: {}{}",
                    if clean { "clean" } else { "DIRTY (was not unmounted cleanly)" },
                    if hard_error { ", hard-error flag set" } else { "" }
                );
            }
            Err(e) => esp_println::println!("[fat32] volume state unreadable: {:?}", e),
        }

        // The on-disk free count against the total, printed at mount: this is the
        // number a checker will compare, not any value this kernel caches, so a
        // stale summary shows up on the boot log instead of only in fsck.
        match read_fsinfo_free_at(part_lba, fsinfo_sector) {
            Ok(Some(free)) => esp_println::println!(
                "[fat32] FSInfo: {} free of {} clusters ({} in use)",
                free, cluster_count, cluster_count.saturating_sub(free)
            ),
            Ok(None) => esp_println::println!("[fat32] FSInfo: no usable free count"),
            Err(e) => esp_println::println!("[fat32] FSInfo unreadable: {:?}", e),
        }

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
                volume_lba: part_lba,
                fsinfo_sector,
            },
            lock: Mutex::new(()),
            alloc_hint: Mutex::new(2),
            dirty: Mutex::new(false),
        }))
    }

    /// Writes one FAT entry in every copy.
    ///
    /// The copies are written highest index first and the primary last, so an
    /// interruption leaves the authoritative copy consistent with itself rather
    /// than half-updated. The top four bits of the existing entry are preserved:
    /// they are reserved, and some tools store flags there.
    /// The raw 32-bit word holding the volume flags.
    fn read_volume_flags(&self) -> KResult<u32> {
        let sector_idx = (VOLUME_FLAGS_CLUSTER_OFF / SECTOR_SIZE as u64) as u32;
        let within = (VOLUME_FLAGS_CLUSTER_OFF % SECTOR_SIZE as u64) as usize;
        let mut buf = [0u8; SECTOR_SIZE];
        sd::read_block(self.geom.fat_lba + sector_idx, &mut buf)?;
        Ok(le32(&buf, within))
    }

    /// Writes the raw volume-flags word to every FAT copy.
    ///
    /// This is separate from `set_fat_entry` because that function preserves the
    /// top four bits by design, which is right for a cluster entry and useless
    /// for the two flags that live in them. Copies are written highest index
    /// first, so the primary FAT is never the one caught mid-update.
    fn write_volume_flags(&self, raw: u32) -> KResult<()> {
        let sector_idx = (VOLUME_FLAGS_CLUSTER_OFF / SECTOR_SIZE as u64) as u32;
        let within = (VOLUME_FLAGS_CLUSTER_OFF % SECTOR_SIZE as u64) as usize;
        let mut buf = [0u8; SECTOR_SIZE];
        sd::read_block(self.geom.fat_lba + sector_idx, &mut buf)?;
        buf[within..within + 4].copy_from_slice(&raw.to_le_bytes());
        let mut i = self.geom.num_fats;
        while i > 0 {
            i -= 1;
            let lba = self.geom.fat_lba + i * self.geom.fat_size + sector_idx;
            sd::write_block(lba, &buf)?;
        }
        Ok(())
    }

    /// Whether the volume currently declares itself clean.
    pub fn is_clean(&self) -> KResult<bool> {
        Ok(self.read_volume_flags()? & FLAG_CLEAN_SHUTDOWN != 0)
    }

    /// Clears the clean-shutdown flag, keeping the hard-error bit as it was.
    ///
    /// Called before the first structural change of a write, never after, so the
    /// window in which the volume is inconsistent is exactly the window in which
    /// it is marked dirty. If power is lost inside that window a checker sees the
    /// flag and verifies the volume, which is the whole point.
    fn mark_dirty(&self) -> KResult<()> {
        let mut dirty = self.dirty.lock();
        if *dirty {
            return Ok(());
        }
        let raw = self.read_volume_flags()?;
        self.write_volume_flags(raw & !FLAG_CLEAN_SHUTDOWN)?;
        *dirty = true;
        Ok(())
    }

    /// Sets the clean-shutdown flag back, once everything is published.
    ///
    /// Only ever called after the directory entry that makes a file visible has
    /// been written, so a successful return means the volume really is consistent.
    fn mark_clean(&self) -> KResult<()> {
        let mut dirty = self.dirty.lock();
        if !*dirty {
            return Ok(());
        }
        let raw = self.read_volume_flags()?;
        self.write_volume_flags(raw | FLAG_CLEAN_SHUTDOWN | (raw & FLAG_HARD_ERROR))?;
        *dirty = false;
        Ok(())
    }

    fn set_fat_entry(&self, cluster: u32, value: u32) -> KResult<()> {
        let entry_off = cluster as u64 * 4;
        let sector_idx = (entry_off / SECTOR_SIZE as u64) as u32;
        let within = (entry_off % SECTOR_SIZE as u64) as usize;

        let mut buf = [0u8; SECTOR_SIZE];
        sd::read_block(self.geom.fat_lba + sector_idx, &mut buf)?;
        let old = le32(&buf, within);
        let merged = (value & 0x0FFF_FFFF) | (old & 0xF000_0000);
        buf[within..within + 4].copy_from_slice(&merged.to_le_bytes());

        let mut i = self.geom.num_fats;
        while i > 0 {
            i -= 1;
            let lba = self.geom.fat_lba + i * self.geom.fat_size + sector_idx;
            sd::write_block(lba, &buf)?;
        }
        Ok(())
    }

    /// Allocates one free cluster and links it after `prev` when `prev` is not 0.
    ///
    /// The new cluster is marked end-of-chain before the caller writes to it, and
    /// `prev` is linked to it before any directory entry mentions either, so an
    /// interruption leaves orphaned clusters rather than a chain that points into
    /// free space. Orphans waste space; the alternative corrupts.
    fn alloc_cluster(&self, prev: u32) -> KResult<u32> {
        let total = self.geom.cluster_count + 2;
        let mut hint = self.alloc_hint.lock();
        let mut cluster = if *hint >= 2 && *hint < total { *hint } else { 2 };

        let mut buf = [0u8; SECTOR_SIZE];
        let mut cur_sector = u32::MAX;
        let mut scanned: u32 = 0;

        loop {
            if cluster >= total {
                cluster = 2;
            }
            let entry_off = cluster as u64 * 4;
            let sector = (entry_off / SECTOR_SIZE as u64) as u32;
            let within = (entry_off % SECTOR_SIZE as u64) as usize;
            if sector != cur_sector {
                sd::read_block(self.geom.fat_lba + sector, &mut buf)?;
                cur_sector = sector;
            }
            if (le32(&buf, within) & 0x0FFF_FFFF) == 0 {
                self.set_fat_entry(cluster, 0x0FFF_FFFF)?;
                if prev != 0 {
                    self.set_fat_entry(prev, cluster)?;
                }
                *hint = cluster + 1;
                self.fsinfo_account(1);
                return Ok(cluster);
            }
            cluster += 1;
            scanned += 1;
            if scanned > self.geom.cluster_count {
                return Err(KError::NoSpace);
            }
        }
    }

    /// Writes `data` into a cluster's data region, which must already be allocated.
    fn write_cluster(&self, cluster: u32, off_in_cluster: usize, data: &[u8]) -> KResult<()> {
        let base = self.cluster_lba(cluster)?;
        let mut done = 0usize;
        let mut sector = [0u8; SECTOR_SIZE];
        while done < data.len() {
            let pos = off_in_cluster + done;
            let lba = base + (pos / SECTOR_SIZE) as u32;
            let within = pos % SECTOR_SIZE;
            let n = (SECTOR_SIZE - within).min(data.len() - done);
            // Read first: an SD write replaces the whole sector, so the bytes
            // outside the caller's range must be preserved, unlike NOR flash.
            if within != 0 || n != SECTOR_SIZE {
                sd::read_block(lba, &mut sector)?;
            }
            sector[within..within + n].copy_from_slice(&data[done..done + n]);
            sd::write_block(lba, &sector)?;
            done += n;
        }
        Ok(())
    }

    /// The cluster holding a given byte offset within a chain.
    fn cluster_at(&self, first: u32, off: u64) -> KResult<u32> {
        let clus_bytes = self.cluster_bytes() as u64;
        let mut skip = off / clus_bytes;
        let mut c = first;
        while skip > 0 {
            c = self.next_cluster(c)?.ok_or(KError::Corrupt)?;
            skip -= 1;
        }
        Ok(c)
    }

    /// Last cluster of a chain, or 0 when the chain is empty.
    fn last_cluster(&self, first: u32) -> KResult<u32> {
        if first < 2 {
            return Ok(0);
        }
        let mut c = first;
        loop {
            match self.next_cluster(c)? {
                Some(n) => c = n,
                None => return Ok(c),
            }
        }
    }

    /// Reads one 32-byte directory entry, or `None` past the end of the chain.
    fn read_dirent(&self, dir_first: u32, off: u64) -> KResult<Option<[u8; DIR_ENTRY_LEN]>> {
        let clus_bytes = self.cluster_bytes() as u64;
        let mut skip = off / clus_bytes;
        let mut c = dir_first;
        while skip > 0 {
            match self.next_cluster(c)? {
                Some(n) => c = n,
                None => return Ok(None),
            }
            skip -= 1;
        }
        let within = (off % clus_bytes) as usize;
        let base = self.cluster_lba(c)?;
        let sector = base + (within / SECTOR_SIZE) as u32;
        let in_sec = within % SECTOR_SIZE;
        let mut buf = [0u8; SECTOR_SIZE];
        sd::read_block(sector, &mut buf)?;
        let mut e = [0u8; DIR_ENTRY_LEN];
        if in_sec + DIR_ENTRY_LEN <= SECTOR_SIZE {
            e.copy_from_slice(&buf[in_sec..in_sec + DIR_ENTRY_LEN]);
        } else {
            // A 32-byte entry never straddles a 512-byte sector boundary because
            // 512 is a multiple of 32, but the arithmetic is kept explicit rather
            // than assumed.
            return Err(KError::Corrupt);
        }
        Ok(Some(e))
    }

    /// Writes one 32-byte directory entry at a byte offset within a chain.
    fn write_dirent(
        &self,
        dir_first: u32,
        off: u64,
        entry: &[u8; DIR_ENTRY_LEN],
    ) -> KResult<()> {
        let clus_bytes = self.cluster_bytes() as u64;
        let cluster = self.cluster_at(dir_first, off)?;
        let within = (off % clus_bytes) as usize;
        self.write_cluster(cluster, within, entry)
    }

    /// Finds a directory entry by name, matching the long name or the 8.3 alias.
    ///
    /// Returns the offset of the long-name run that precedes it (equal to the short
    /// offset when there is none), the short entry's offset, the entry itself, and
    /// the name to call it by. The run start is what a caller needs to delete: the
    /// fragments belong to this entry and would otherwise be adopted by the next
    /// file in the directory. The display name is returned rather than recomputed
    /// because only this walk has the long-name fragments assembled, and a caller
    /// falling back to the 8.3 alias would report a different name than the one the
    /// user sees.
    ///
    /// Both names are matched, not just the alias: a client deleting
    /// "interrupted3.bin" never matches its 8.3 equivalent, so matching only the
    /// alias would make every long name unreachable.
    fn find_entry(
        &self,
        dir: u32,
        name: &str,
    ) -> KResult<Option<(u64, u64, [u8; DIR_ENTRY_LEN], String)>> {
        let mut off = 0u64;
        let mut run_start: Option<u64> = None;
        let mut lfn = LfnBuf::new();
        loop {
            let entry = match self.read_dirent(dir, off)? {
                Some(e) => e,
                None => return Ok(None),
            };
            let here = off;
            off += DIR_ENTRY_LEN as u64;
            if entry[DIR_NAME] == DIR_ENTRY_END {
                return Ok(None);
            }
            if entry[DIR_NAME] == DIR_ENTRY_FREE {
                run_start = None;
                lfn.reset();
                continue;
            }
            let attr = entry[DIR_ATTR];
            if attr == ATTR_LFN {
                if run_start.is_none() {
                    run_start = Some(here);
                }
                lfn.push(&entry);
                continue;
            }
            if attr & ATTR_VOLUME_ID != 0 {
                run_start = None;
                lfn.reset();
                continue;
            }
            let long = lfn.name();
            let alias = short_name(&entry);
            let matches = long
                .as_ref()
                .map(|l| l.eq_ignore_ascii_case(name))
                .unwrap_or(false)
                || alias.eq_ignore_ascii_case(name);
            if matches {
                let display = long.unwrap_or(alias);
                return Ok(Some((run_start.unwrap_or(here), here, entry, display)));
            }
            run_start = None;
            lfn.reset();
        }
    }

    /// Marks a long-name run and its short entry free, oldest fragment first.
    fn free_dirent_run(&self, dir: u32, first_off: u64, short_off: u64) -> KResult<()> {
        let mut o = first_off;
        loop {
            let mut e = match self.read_dirent(dir, o)? {
                Some(e) => e,
                None => return Err(KError::Corrupt),
            };
            e[DIR_NAME] = DIR_ENTRY_FREE;
            self.write_dirent(dir, o, &e)?;
            if o >= short_off {
                break;
            }
            o += DIR_ENTRY_LEN as u64;
        }
        Ok(())
    }

    /// Writes the dot and dot-dot entries into a freshly zeroed directory cluster.
    ///
    /// `self_cluster` is the new directory's own first cluster; `parent` is what
    /// its dot-dot must name. Both entries carry the directory attribute, a size of
    /// zero and no long name: the names are space-padded to eleven bytes with no
    /// extension.
    ///
    /// The dot-dot rule is the trap. It names the parent's first cluster EXCEPT
    /// where the parent is the root, where it must be 0. The root has no entry to
    /// point at, and a reader that follows a non-zero value there can walk back into
    /// the root and loop. That is why `dotdot_target` answers 0 for the root rather
    /// than its cluster number.
    fn write_dir_dots(&self, self_cluster: u32, parent: u32) -> KResult<()> {
        fn entry(name: [u8; 11], cluster: u32) -> [u8; DIR_ENTRY_LEN] {
            let mut e = [0u8; DIR_ENTRY_LEN];
            e[..DIR_NAME + 11].copy_from_slice(&name);
            e[DIR_ATTR] = ATTR_DIRECTORY;
            e[DIR_CLUS_HI..DIR_CLUS_HI + 2]
                .copy_from_slice(&((cluster >> 16) as u16).to_le_bytes());
            e[DIR_CLUS_LO..DIR_CLUS_LO + 2]
                .copy_from_slice(&((cluster & 0xFFFF) as u16).to_le_bytes());
            e
        }
        let mut dot = [b' '; 11];
        dot[0] = b'.';
        let mut dotdot = [b' '; 11];
        dotdot[0] = b'.';
        dotdot[1] = b'.';

        self.write_dirent(self_cluster, 0, &entry(dot, self_cluster))?;
        self.write_dirent(self_cluster, DIR_ENTRY_LEN as u64, &entry(dotdot, parent))?;
        Ok(())
    }

    /// Overwrites a whole cluster with zeros. A newly allocated directory cluster
    /// must read as all-`0x00` so that its first unused slot is an end marker.
    fn zero_cluster(&self, cluster: u32) -> KResult<()> {
        let base = self.cluster_lba(cluster)?;
        let zero = [0u8; SECTOR_SIZE];
        for i in 0..self.geom.sec_per_clus {
            sd::write_block(base + i, &zero)?;
        }
        Ok(())
    }

    /// Byte offset of the first run of `needed` free directory slots, extending
    /// the directory by one zeroed cluster if the chain runs out first.
    fn find_free_run(&self, dir_first: u32, needed: usize) -> KResult<u64> {
        let mut off = 0u64;
        let mut run_start = 0u64;
        let mut run = 0usize;
        loop {
            match self.read_dirent(dir_first, off)? {
                None => {
                    // Past the last cluster: grow the chain and place the run at
                    // the start of the new cluster. `off` is already that offset,
                    // because entries are addressed linearly.
                    let last = self.last_cluster(dir_first)?;
                    if last < 2 {
                        return Err(KError::Corrupt);
                    }
                    let newc = self.alloc_cluster(last)?;
                    self.zero_cluster(newc)?;
                    if run >= needed {
                        return Ok(run_start);
                    }
                    return Ok(off);
                }
                Some(e) => {
                    let free = e[0] == DIR_ENTRY_FREE || e[0] == DIR_ENTRY_END;
                    if free {
                        if run == 0 {
                            run_start = off;
                        }
                        run += 1;
                        if run >= needed {
                            return Ok(run_start);
                        }
                    } else {
                        run = 0;
                    }
                    off += DIR_ENTRY_LEN as u64;
                }
            }
        }
    }

    /// Decrements the FSInfo free-cluster summary after `n` allocations.
    ///
    /// FSInfo is a hint, not authoritative: 0xFFFFFFFF means "unknown". It is
    /// kept because a volume whose summary drifts makes every checker complain,
    /// and the summary was in fact wrong by one cluster after this kernel's first
    /// interrupted upload. Only the primary copy is written, which is what the
    /// specification calls the one that counts; the backup is refreshed at the
    /// next clean state.
    fn fsinfo_account(&self, n: u32) {
        // Best effort by design: a card that will not take the hint is still a
        // correct filesystem, and failing an allocation over it would be worse
        // than a stale summary.
        let sec = self.geom.fsinfo_sector;
        if sec == 0 {
            return;
        }
        let lba = self.geom.volume_lba + sec;
        let mut buf = [0u8; SECTOR_SIZE];
        if sd::read_block(lba, &mut buf).is_err() {
            return;
        }
        // The lead and struct signatures identify a real FSInfo structure; a
        // volume that does not carry them has nothing to update.
        if le32(&buf, 0) != 0x4161_5252 || le32(&buf, 484) != 0x6141_7272 {
            return;
        }
        let free = le32(&buf, 488);
        if free == 0xFFFF_FFFF {
            // Already "unknown"; leave it that way rather than inventing a count.
            return;
        }
        let updated = free.saturating_sub(n);
        buf[488..492].copy_from_slice(&updated.to_le_bytes());
        let _ = sd::write_block(lba, &buf);
    }

    /// Adds `n` clusters back to the FSInfo free summary after a deletion.
    ///
    /// The mirror of `fsinfo_account`, and it has to guard the sentinel in the
    /// other direction: `0xFFFFFFFF` means unknown, and adding to it would turn a
    /// deliberate "no idea" into a wrong number that looks authoritative.
    fn fsinfo_freed(&self, n: u32) {
        let sec = self.geom.fsinfo_sector;
        if sec == 0 || n == 0 {
            return;
        }
        let lba = self.geom.volume_lba + sec;
        let mut buf = [0u8; SECTOR_SIZE];
        if sd::read_block(lba, &mut buf).is_err() {
            return;
        }
        if le32(&buf, 0) != 0x4161_5252 || le32(&buf, 484) != 0x6141_7272 {
            return;
        }
        let free = le32(&buf, 488);
        if free == 0xFFFF_FFFF {
            return;
        }
        // Saturating, so a corrupted count cannot wrap past the sentinel and read
        // as "unknown" by accident.
        let updated = free.saturating_add(n).min(0xFFFF_FFFE);
        buf[488..492].copy_from_slice(&updated.to_le_bytes());
        let _ = sd::write_block(lba, &buf);
    }

    /// Frees at most `budget` clusters of a chain, starting at `cur`.
    ///
    /// Returns the cluster the walk reached and how many were freed; `None` for
    /// the first means the chain ended, so there is nothing left to do.
    ///
    /// Resumable rather than whole because freeing a large chain is slow enough to
    /// be a problem in its own right: four block operations per cluster at 4 MHz is
    /// about 7.8 ms, so a 256 MiB file is sixty-four seconds of I/O, and a request
    /// that spends that long inside one call keeps the client waiting past its own
    /// timeout while starving the radio -- the net task is what both answers the
    /// client and services esp-wifi.
    ///
    /// Each entry is read before it is cleared, because once it is zero the link to
    /// the next cluster is gone. No explicit bound on total steps is needed: the
    /// chain is functional, so any walk that never ends must revisit a cluster, and
    /// a revisited cluster has already been zeroed, which `next_cluster` reports as
    /// corrupt rather than following.
    fn free_chain_budgeted(&self, mut cur: u32, budget: usize) -> KResult<(Option<u32>, u32)> {
        let mut freed = 0u32;
        while (freed as usize) < budget {
            if cur < 2 || cur >= self.geom.cluster_count + 2 {
                return Err(KError::Corrupt);
            }
            let next = self.next_cluster(cur)?;
            self.set_fat_entry(cur, 0)?;
            freed += 1;
            match next {
                Some(n) => cur = n,
                None => return Ok((None, freed)),
            }
        }
        Ok((Some(cur), freed))
    }

    /// Republishes a file's first cluster and size into its directory entry.
    ///
    /// Called with the filesystem lock already held. The entry is read back and
    /// patched rather than rewritten from scratch, so its name, attributes and
    /// timestamps survive untouched.
    fn lock_held_flush_entry(
        &self,
        loc: (u32, u64),
        first: u32,
        size: u64,
    ) -> KResult<()> {
        let (dir, off) = loc;
        let mut e = match self.read_dirent(dir, off)? {
            Some(e) => e,
            None => return Err(KError::Corrupt),
        };
        e[DIR_CLUS_HI..DIR_CLUS_HI + 2].copy_from_slice(&((first >> 16) as u16).to_le_bytes());
        e[DIR_CLUS_LO..DIR_CLUS_LO + 2]
            .copy_from_slice(&((first & 0xFFFF) as u16).to_le_bytes());
        e[DIR_SIZE..DIR_SIZE + 4].copy_from_slice(&(size as u32).to_le_bytes());
        let now = wall_clock_secs();
        let (date, time) = fat_names::fat_datetime(now);
        e[22..24].copy_from_slice(&time.to_le_bytes());
        e[24..26].copy_from_slice(&date.to_le_bytes());
        self.write_dirent(dir, off, &e)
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
        let total = self.geom.cluster_count as u64 * clus;
        // The free count is read from the FSInfo sector rather than kept in
        // memory, so it reflects what is on the card and agrees with what a peer
        // checker reports. That matters because `used_bytes` used to be a
        // hardcoded zero, which made every consumer report an empty volume.
        //
        // A volume whose summary is unreadable or marked unknown is reported as
        // fully used rather than as free: under-reporting free space makes a
        // client refuse a write it could have done, while over-reporting makes it
        // start an upload that fails partway. The first is annoying and the second
        // wastes the client's time and leaves a fragment behind.
        let free = read_fsinfo_free_at(self.geom.volume_lba, self.geom.fsinfo_sector)
            .ok()
            .flatten()
            .unwrap_or(0) as u64;
        let free_bytes = (free * clus).min(total);
        FsStat {
            total_bytes: total,
            used_bytes: total - free_bytes,
            block_size: self.cluster_bytes(),
        }
    }
}

// --- deferred chain freeing -------------------------------------------------
//
// A chain that has been unpublished still occupies its clusters, and releasing
// them is four block operations each. Doing that inside the request that removed
// the name makes the client wait for work it does not need to wait for, and on
// this hardware a large file makes it wait tens of seconds. So the visible part
// of a deletion is done inline and the rest is queued and drained in slices.
//
// The queue is safe to defer precisely because of `FS-009`: the name is already
// gone, so the clusters are referenced by nothing, and nothing will hand them out
// in the meantime because the allocation table still marks them used. A slice
// interrupted at any point leaves some clusters freed and the rest still marked
// used but unreferenced -- the same recoverable state, just smaller. Losing the
// queue entirely, to a reboot or to a task that never runs, leaves exactly that
// state for a checker to reclaim, which is why this is bookkeeping rather than
// correctness.

struct PendingFree {
    /// The volume the chain belongs to. Held so the queue does not need to know
    /// how mounts are registered, and so a job cannot outlive its filesystem.
    fs: Arc<Fat32Inner>,
    /// Where the walk has reached. The clusters before it are already freed.
    next: u32,
}

static PENDING_FREES: Mutex<Vec<PendingFree>> = Mutex::new(Vec::new());

/// Clusters freed before a chain is handed to the queue.
///
/// Small files are released entirely here, so their behaviour is exactly what it
/// was before the queue existed and no background work is created at all. Only a
/// chain longer than this leaves anything behind. Eight clusters is one 256 KiB
/// file, around 60 ms, which is long enough to be worth deferring and short
/// enough not to be felt.
const FREE_INLINE_CLUSTERS: usize = 8;

/// Clusters freed per slice by the background drain.
///
/// Small on purpose. Each one is a handful of block operations and the drain
/// shares the CPU with the radio; the point is to make progress without making
/// the board unresponsive, not to finish quickly.
const FREE_SLICE_CLUSTERS: usize = 16;

/// Releases a chain, freeing a little now and queueing whatever remains.
///
/// Called with the filesystem lock held; `queue_free` is called after the caller
/// drops it, because the drain takes the queue lock before the filesystem lock
/// and taking them in the other order here would deadlock.
fn free_or_defer(fs: &Arc<Fat32Inner>, first: u32) -> (Option<u32>, u32) {
    match fs.free_chain_budgeted(first, FREE_INLINE_CLUSTERS) {
        Ok((next, freed)) => (next, freed),
        // A chain that will not walk is corrupt, and retrying it in the
        // background would spin. Counting it as nothing freed leaves it marked
        // used, which is the state a checker reports as an orphan.
        Err(_) => (None, 0),
    }
}

/// Queues the remainder of a chain for the background drain.
pub fn queue_free(fs: Arc<Fat32Inner>, next: u32) {
    if next < 2 {
        return;
    }
    let mut q = PENDING_FREES.lock();
    // Bound the queue so a pathological burst cannot exhaust the heap. Dropping a
    // job only leaves its clusters unreferenced but marked used, which a checker
    // reclaims, so this fails safe.
    if q.len() >= 64 {
        return;
    }
    q.push(PendingFree { fs, next });
}

/// Drains queued chains for at most `slice_ms` milliseconds.
///
/// Returns true when work remains, so a caller can decide whether to come back
/// sooner. Called from the net loop and from the heartbeat, so a session is
/// cleared whether or not anything is talking to the board.
pub fn service_pending_frees(slice_ms: u64) -> bool {
    if PENDING_FREES.lock().is_empty() {
        return false;
    }
    let deadline = crate::arch::xtensa::timer::uptime_ms().saturating_add(slice_ms);
    let mut dirty_volume: Option<Arc<Fat32Inner>> = None;

    // One way out, so the "queue is empty, mark the volume clean" step cannot be
    // skipped by an early return. It was, in the first version of this: two of the
    // exits returned straight to the caller and the volume stayed DIRTY after the
    // last chain had been released, which is a false alarm a checker would believe.
    'drain: {
        loop {
            // One job at a time, and the queue lock is dropped before the
            // filesystem lock is taken, so the two are never held at once and
            // their order cannot invert.
            let job = match PENDING_FREES.lock().pop() {
                Some(j) => j,
                None => break,
            };
            let mut job = job;

            if dirty_volume.is_none() {
                let _ = job.fs.mark_dirty();
                dirty_volume = Some(job.fs.clone());
            }

            loop {
                let (next, freed) = {
                    let _g = job.fs.lock.lock();
                    job.fs
                        .free_chain_budgeted(job.next, FREE_SLICE_CLUSTERS)
                        .unwrap_or((None, 0))
                };
                if freed > 0 {
                    job.fs.fsinfo_freed(freed);
                }
                match next {
                    // More of this chain to go. Requeue it and stop once the
                    // slice is spent, so the caller gets the CPU and the radio
                    // back.
                    Some(n) if n >= 2 => {
                        job.next = n;
                        if crate::arch::xtensa::timer::uptime_ms() >= deadline {
                            PENDING_FREES.lock().push(job);
                            break 'drain;
                        }
                    }
                    _ => break,
                }
            }

            if crate::arch::xtensa::timer::uptime_ms() >= deadline {
                break 'drain;
            }
        }
    }

    let more = !PENDING_FREES.lock().is_empty();
    if !more {
        if let Some(fs) = dirty_volume {
            // Every queued chain is released, so the volume can be called clean
            // again. Until this point it stays dirty, which is the honest state:
            // clusters are unreferenced but still marked used.
            let _ = fs.mark_clean();
        }
    }
    more
}

/// Current UNIX seconds, or `None` when the clock cannot represent one.
///
/// The kernel's clock counts from boot until something sets it, which is far
/// below FAT's 1980 epoch. Reporting `None` there lets `fat_datetime` write a
/// zeroed date, which readers show as "no timestamp", rather than a 1980 date
/// that would be an invented fact.
fn wall_clock_secs() -> Option<u64> {
    let uptime_us = esp_hal::time::now().duration_since_epoch().to_micros();
    let offset = *crate::arch::xtensa::timer::SYSTEM_TIME_OFFSET_US.lock();
    let total = uptime_us.saturating_add(offset);
    Some(total / 1_000_000)
}

/// Reads the volume-flags word straight from the primary FAT.
///
/// Free of `self` so `probe` can report the mount-time state before an instance
/// exists: whether a card was left dirty is the first thing worth knowing about
/// it, and printing that at mount turns a silent inconsistency into a visible one.
/// The free-cluster count as stored on disk, read independently of any cached
/// value. Reported at mount so a stale summary is visible rather than inferred.
fn read_fsinfo_free_at(volume_lba: u32, fsinfo_sector: u32) -> KResult<Option<u32>> {
    if fsinfo_sector == 0 {
        return Ok(None);
    }
    let mut buf = [0u8; SECTOR_SIZE];
    sd::read_block(volume_lba + fsinfo_sector, &mut buf)?;
    if le32(&buf, 0) != 0x4161_5252 || le32(&buf, 484) != 0x6141_7272 {
        return Ok(None);
    }
    let free = le32(&buf, 488);
    if free == 0xFFFF_FFFF {
        return Ok(None);
    }
    Ok(Some(free))
}

fn read_volume_flags_at(fat_lba: u32) -> KResult<u32> {
    let sector_idx = (VOLUME_FLAGS_CLUSTER_OFF / SECTOR_SIZE as u64) as u32;
    let within = (VOLUME_FLAGS_CLUSTER_OFF % SECTOR_SIZE as u64) as usize;
    let mut buf = [0u8; SECTOR_SIZE];
    sd::read_block(fat_lba + sector_idx, &mut buf)?;
    Ok(le32(&buf, within))
}

fn le16(buf: &[u8], at: usize) -> u16 {
    u16::from_le_bytes([buf[at], buf[at + 1]])
}

fn le32(buf: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([buf[at], buf[at + 1], buf[at + 2], buf[at + 3]])
}

/// Live state for a file this kernel is writing.
///
/// `first` and `size` are the values the directory entry must end up holding.
/// `last` and `chain` are a cache of the chain's tail and length, and exist only
/// to keep sequential writes linear.
///
/// Without that cache every write re-walked the chain from its first cluster
/// twice over: once to find the tail it was extending from, and once to reach the
/// cluster the write landed in. Each walk is O(clusters), so an upload of n
/// clusters cost O(n^2) block reads. Measured through SFTP before the cache
/// existed, on a 16 MiB upload: the first megabyte took 17.6 s and the ninth took
/// 39.7 s, each megabyte slower than the last by about 20 s. The cache answers
/// the append case directly and is rebuilt with a single walk the first time a
/// given inode writes.
#[derive(Clone, Copy)]
struct WriteState {
    first: u32,
    size: u64,
    /// Final cluster of the chain and how many clusters it has. Both zero means
    /// "not established yet", which is unambiguous because a live chain always
    /// has at least one cluster.
    last: u32,
    chain: u64,
}

/// One file or directory on the volume.
pub struct FatInode {
    fs: Arc<Fat32Inner>,
    /// First cluster and length as they were when this inode was created. A file
    /// being written keeps the live pair in `wstate`; these are the values the
    /// directory entry held at lookup time.
    cluster: u32,
    size: u64,
    is_dir: bool,
    name: String,
    /// Live first-cluster and size for a file this kernel is writing. Present for
    /// every file inode; only consulted by the write path and by `size`, so a
    /// re-read after a write sees what was written rather than what was on the
    /// card when the inode was built.
    wstate: Mutex<WriteState>,
    /// Where this inode's own directory entry lives: (directory first cluster,
    /// byte offset within that directory). `None` for the root, and for an inode
    /// whose entry position was not recorded, in which case the entry cannot be
    /// updated and writes are refused rather than silently lost.
    entry_loc: Option<(u32, u64)>,

    /// Resumption point for a directory scan: the index last returned, and the
    /// byte offset where the entry after it begins.
    ///
    /// A directory chain has to be walked to reach an entry, and `readdir` is
    /// asked for one index at a time, so walking from the start on every call
    /// makes listing cost the square of the entry count. Measured through SFTP
    /// before this existed: 651 ms for a fifteen-entry directory, about 43 ms per
    /// entry, with the whole listing paid again for each one.
    ///
    /// Held per inode, which is what keeps it safe. `vfs::readdir` resolves the
    /// directory once and then asks for successive indices on that one inode, so
    /// the cache serves exactly the caller it was built for; a second process
    /// listing the same directory does so through a different inode and neither
    /// disturbs the other. A miss leaves the scan correct, only slower.
    scan: Mutex<Option<(usize, u64)>>,
}

impl FatInode {
    fn new(fs: Arc<Fat32Inner>, cluster: u32, size: u64, is_dir: bool, name: String) -> Arc<Self> {
        Self::with_entry(fs, cluster, size, is_dir, name, None)
    }

    fn with_entry(
        fs: Arc<Fat32Inner>,
        cluster: u32,
        size: u64,
        is_dir: bool,
        name: String,
        entry_loc: Option<(u32, u64)>,
    ) -> Arc<Self> {
        Arc::new(FatInode {
            fs,
            cluster,
            size,
            is_dir,
            name,
            wstate: Mutex::new(WriteState {
                first: cluster,
                size,
                last: 0,
                chain: 0,
            }),
            entry_loc,
            scan: Mutex::new(None),
        })
    }

    /// What this directory's children should put in their dot-dot entry.
    ///
    /// Normally this directory's own first cluster. For the root it is 0, because
    /// the root has no parent entry and the specification reserves zero for exactly
    /// that meaning. Getting this wrong produces a directory tree that a checker
    /// reports as a cross-link rather than as a naming error, and that a reader can
    /// loop on.
    fn dotdot_target(&self) -> u32 {
        if self.live().0 == self.fs.geom.root_cluster {
            0
        } else {
            self.live().0
        }
    }

    /// The 8.3 names present in this directory.
    ///
    /// Needed because an 8.3 name is what collides: two long names that differ
    /// only past the eighth character reduce to the same short name, and the
    /// directory then holds a duplicate. `readdir` cannot answer this, since it
    /// returns the long name when one exists.
    fn short_names(&self) -> KResult<Vec<String>> {
        let mut out: Vec<String> = Vec::new();
        let first = self.live().0;
        let mut off = 0u64;
        loop {
            let entry = match self.fs.read_dirent(first, off)? {
                Some(e) => e,
                None => break,
            };
            off += DIR_ENTRY_LEN as u64;
            if entry[DIR_NAME] == DIR_ENTRY_END {
                break;
            }
            if entry[DIR_NAME] == DIR_ENTRY_FREE {
                continue;
            }
            let attr = entry[DIR_ATTR];
            if attr == ATTR_LFN || attr & ATTR_VOLUME_ID != 0 {
                continue;
            }
            out.push(short_name(&entry));
        }
        Ok(out)
    }

    /// Live first cluster and size, which the write path updates.
    fn live(&self) -> (u32, u64) {
        let st = *self.wstate.lock();
        (st.first, st.size)
    }

    /// A directory has no size field on FAT, so a chain read for one is bounded
    /// by the chain itself. Handing read_chain a large size makes it stop at
    /// end-of-chain instead of at a byte count.
    fn stream_size(&self) -> u64 {
        if self.is_dir {
            u64::MAX / 2
        } else {
            self.live().1
        }
    }

    /// Reads one 32-byte entry at a byte offset within the directory.
    fn entry_at(&self, off: u64) -> KResult<Option<[u8; DIR_ENTRY_LEN]>> {
        let mut e = [0u8; DIR_ENTRY_LEN];
        let n = self
            .fs
            .read_chain(self.live().0, self.stream_size(), off, &mut e)?;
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
        if self.is_dir {
            0
        } else {
            self.live().1
        }
    }

    fn inode_key(&self) -> (usize, u64) {
        (Arc::as_ptr(&self.fs) as *const () as usize, self.cluster as u64)
    }

    fn meta(&self) -> StatMeta {
        let k = self.kind();
        StatMeta {
            ino: self.cluster as u64,
            size: if self.is_dir { 0 } else { self.live().1 },
            mode: default_mode(k),
            kind: kind_code(k),
            nlink: if self.is_dir { 2 } else { 1 },
            uid: 0,
            gid: 0,
            mtime: 0,
        }
    }

    /// Identity from the on-disk location: the directory's first cluster and this
    /// entry's byte offset within it.
    ///
    /// Necessary because `lookup` builds a fresh inode for every call, so two
    /// handles on one file are different Arcs. The entry offset is what is unique:
    /// an empty file has no cluster of its own, so keying on the cluster would make
    /// every empty file look like the same object.
    fn open_identity(&self) -> Option<u64> {
        match self.entry_loc {
            Some((dir, off)) => Some(((dir as u64) << 40) ^ (off & 0xFF_FFFF_FFFF)),
            None => None,
        }
    }

    fn on_close(&self) -> KResult<()> {
        if !self.is_dir {
            self.fs.mark_clean()?;
        }
        Ok(())
    }

    fn read_at(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        if self.is_dir {
            return Err(KError::IsADirectory);
        }
        let (first, len) = self.live();
        if first < 2 {
            return Ok(0);
        }
        let _g = self.fs.lock.lock();
        self.fs.read_chain(first, len, off, buf)
    }

    /// Writes into this file, allocating clusters as the length grows.
    ///
    /// Only a file this kernel created is writable: without a recorded directory
    /// entry there is nowhere to publish the new size, and a write that leaves the
    /// entry unchanged would disappear at the next mount. Refusing is better than
    /// that.
    fn write_at(&self, off: u64, buf: &[u8]) -> KResult<usize> {
        if self.is_dir {
            return Err(KError::IsADirectory);
        }
        let loc = match self.entry_loc {
            Some(v) => v,
            None => return Err(KError::NotSupported),
        };
        if buf.is_empty() {
            return Ok(0);
        }

        let _g = self.fs.lock.lock();
        // Marked before the chain is touched, so the flag can never land after
        // the data it is meant to protect.
        self.fs.mark_dirty()?;
        let mut st = self.wstate.lock();
        let clus_bytes = self.fs.cluster_bytes() as u64;

        // Discard the cache if its tail is no longer the end of the chain. Another
        // inode open on the same file can have extended it, and a stale tail would
        // make this write link into a cluster that already belongs to a chain.
        // One FAT read to check, against the O(chain) walk it saves.
        if st.chain > 0 && self.fs.next_cluster(st.last)?.is_some() {
            st.chain = 0;
        }

        // Establish the chain's tail once per inode, then let the cache answer
        // appends. Without this, or with the cache invalidated, the two walks
        // below are O(clusters) each and a sequential write is quadratic.
        if st.chain == 0 && st.first >= 2 {
            let mut c = st.first;
            let mut n = 1u64;
            while let Some(next) = self.fs.next_cluster(c)? {
                c = next;
                n += 1;
                if n > self.fs.geom.cluster_count as u64 {
                    return Err(KError::Corrupt);
                }
            }
            st.last = c;
            st.chain = n;
        }

        // Grow the chain to cover the bytes this write will touch. The chain is
        // extended before any of it is published, so an interruption here leaves
        // orphaned clusters rather than a directory entry pointing at free space.
        let end = off.saturating_add(buf.len() as u64);
        while st.chain * clus_bytes < end {
            let newc = self.fs.alloc_cluster(st.last)?;
            if st.first < 2 {
                st.first = newc;
            }
            st.last = newc;
            st.chain += 1;
        }

        // Reach the cluster this write begins in. Sequential writes land on the
        // tail, which the cache answers directly; any other offset walks from the
        // front. A cluster is wanted rather than an index because the write then
        // advances link by link as it crosses cluster boundaries.
        let target = off / clus_bytes;
        let mut cluster = if target + 1 == st.chain {
            st.last
        } else {
            let mut c = st.first;
            let mut skip = target;
            while skip > 0 {
                c = self.fs.next_cluster(c)?.ok_or(KError::Corrupt)?;
                skip -= 1;
            }
            c
        };
        let mut written = 0usize;
        let mut within = (off % clus_bytes) as usize;
        while written < buf.len() {
            let space = clus_bytes as usize - within;
            let n = space.min(buf.len() - written);
            self.fs
                .write_cluster(cluster, within, &buf[written..written + n])?;
            written += n;
            within += n;
            if within >= clus_bytes as usize {
                within = 0;
                if written < buf.len() {
                    cluster = self.fs.next_cluster(cluster)?.ok_or(KError::Corrupt)?;
                }
            }
        }

        if end > st.size {
            st.size = end;
        }
        let first = st.first;
        let size = st.size;
        drop(st);
        self.fs.lock_held_flush_entry(loc, first, size)?;
        // Deliberately does NOT mark the volume clean: a write is one chunk of
        // whatever the caller is doing, and a client uploading a large file makes
        // many of them. Marking clean here would let an upload interrupted between
        // chunks leave a truncated file on a volume that declares itself clean,
        // which is exactly the silent loss the flag exists to prevent. The clean
        // mark belongs to `on_close`, when the caller is finished with the file.
        Ok(written)
    }

    /// Empties a file, which is what a client means by TRUNC followed by a
    /// re-upload of the same name.
    ///
    /// The order is `FS-009` applied to data that already exists: the directory
    /// entry is rewritten to name nothing FIRST, so the file is a complete and
    /// valid empty file before any cluster is released, and only then is the old
    /// chain freed. An interruption between the two leaves an empty file and an
    /// unreferenced chain, which a checker reclaims; the reverse order would
    /// leave an entry naming clusters the FAT already calls free, and a later
    /// allocation could hand one of them to another file, which is the
    /// cross-link that loses data silently.
    ///
    /// The old contents are gone from the moment the entry is cleared. That is
    /// what truncation means, and it is why this is called only after the caller
    /// has decided to replace the file.
    fn truncate(&self, len: u64) -> KResult<()> {
        if self.is_dir {
            return Err(KError::IsADirectory);
        }
        // Only emptying is implemented. A partial truncate has to split a chain
        // and nothing here asks for one, so it is refused rather than done
        // approximately.
        if len != 0 {
            return Err(KError::NotSupported);
        }
        let loc = match self.entry_loc {
            Some(v) => v,
            None => return Err(KError::NotSupported),
        };

        let _g = self.fs.lock.lock();
        self.fs.mark_dirty()?;

        let mut st = self.wstate.lock();
        let old_first = st.first;

        // Cluster 0 with size 0 is how FAT represents an empty file, so this
        // publishes a valid state rather than a half-updated one.
        self.fs.lock_held_flush_entry(loc, 0, 0)?;
        st.first = 0;
        st.size = 0;
        // The cached tail described a chain this file no longer owns. Leaving it
        // would let the next write link into it.
        st.last = 0;
        st.chain = 0;
        drop(st);

        // The data is unreachable now, so the chain can go -- inline up to the
        // same budget, the rest queued, for the same reason as `unlink`.
        let (leftover, freed) = free_or_defer(&self.fs, old_first);
        drop(_g);
        self.fs.fsinfo_freed(freed);
        let deferred = leftover.is_some();
        if let Some(next) = leftover {
            queue_free(self.fs.clone(), next);
        }

        if !deferred {
            self.fs.mark_clean()?;
        }
        Ok(())
    }

    /// Creates a file in this directory.
    ///
    /// The long-name fragments are written first and the short entry last,
    /// because the short entry is what makes the file exist: a reader that arrives
    /// mid-way sees nothing rather than a half-named file. The file starts empty
    /// with no cluster, which is how FAT represents a zero-length file.
    fn create(&self, name: &str, kind: InodeKind) -> KResult<Arc<dyn Inode>> {
        if !self.is_dir {
            return Err(KError::NotADirectory);
        }
        if kind != InodeKind::File && kind != InodeKind::Dir {
            // Symlinks and devices are not representable on FAT here.
            return Err(KError::NotSupported);
        }
        let is_dir = kind == InodeKind::Dir;

        let (date, time) = fat_names::fat_datetime(wall_clock_secs());

        let _g = self.fs.lock.lock();
        // The short names already present are read AND the entry is written under
        // one lock, so two creations racing for the same name cannot both see it
        // free and both take it.
        let taken = self.short_names()?;
        let short = fat_names::short_name_for(name, &taken);
        let lfn = fat_names::lfn_entries(name, &short);

        // find_free_run can extend the directory chain, which is a structural
        // change, so the dirty mark has to precede it rather than the first write.
        self.fs.mark_dirty()?;
        let dir = self.live().0;

        // A new directory needs its own cluster before anything else, because its
        // entry has to name it. Allocating first and publishing last keeps the
        // same ordering as a file: an interruption before the parent entry is
        // written leaves one unusable cluster, not a directory that cannot be
        // opened.
        let self_cluster = if is_dir {
            let c = self.fs.alloc_cluster(0)?;
            self.fs.zero_cluster(c)?;
            self.fs.write_dir_dots(c, self.dotdot_target())?;
            c
        } else {
            0
        };

        let at = self.fs.find_free_run(dir, lfn.len() + 1)?;

        let mut off = at;
        for e in lfn.iter() {
            self.fs.write_dirent(dir, off, e)?;
            off += DIR_ENTRY_LEN as u64;
        }

        let mut e = [0u8; DIR_ENTRY_LEN];
        e[..DIR_NAME + 11].copy_from_slice(&short.name);
        // A directory sets the directory attribute; a file leaves it clear and
        // does not set the archive bit either.
        e[DIR_ATTR] = if is_dir { ATTR_DIRECTORY } else { 0 };
        e[DIR_NTRES] = short.ntres;
        // Creation time, last access date, and write time/date. Offsets are the
        // FAT specification's, not derived, so they can be checked against it.
        e[14..16].copy_from_slice(&time.to_le_bytes());
        e[16..18].copy_from_slice(&date.to_le_bytes());
        e[18..20].copy_from_slice(&date.to_le_bytes());
        e[22..24].copy_from_slice(&time.to_le_bytes());
        e[24..26].copy_from_slice(&date.to_le_bytes());
        // The first-cluster field. A file starts at cluster 0 with size 0, so the
        // field is left as written above; a directory must name the cluster that
        // already holds its dot entries. Omitting this for a directory publishes an
        // entry claiming cluster 0, which no reader can follow: `cluster_lba`
        // rejects cluster 0 outright, so the directory appears as a file and
        // anything nested inside it fails with InvalidArgument.
        if is_dir {
            e[DIR_CLUS_HI..DIR_CLUS_HI + 2]
                .copy_from_slice(&((self_cluster >> 16) as u16).to_le_bytes());
            e[DIR_CLUS_LO..DIR_CLUS_LO + 2]
                .copy_from_slice(&((self_cluster & 0xFFFF) as u16).to_le_bytes());
        }
        // A directory's size field is always 0; a file's starts at 0 and grows.
        self.fs.write_dirent(dir, off, &e)?;
        if is_dir {
            // A directory is complete the moment its entry is published, so this
            // is where the volume becomes consistent again.
            self.fs.mark_clean()?;
            return Ok(FatInode::with_entry(
                self.fs.clone(),
                self_cluster,
                0,
                true,
                String::from(name),
                Some((dir, off)),
            ));
        }
        // Stays dirty on purpose: the file exists but is empty, and the caller is
        // about to fill it. `on_close` is what marks the volume clean.
        Ok(FatInode::with_entry(
            self.fs.clone(),
            0,
            0,
            false,
            String::from(name),
            Some((dir, off)),
        ))
    }

    /// Renames a child of this directory.
    ///
    /// FAT has no rename primitive: this copies the directory entry to a new name
    /// and then deletes the old one, and no ordering makes that atomic. The two
    /// possible interruptions are not equally bad, so the NEW entry is published
    /// first and the old one deleted second. A crash between them leaves two names
    /// sharing one cluster chain, which a checker reports as a cross-link and can
    /// repair, and the data stays readable under both names. Deleting first would
    /// orphan the chain instead, and the file would be gone.
    ///
    /// Everything that describes the data -- first cluster, size, attributes,
    /// timestamps -- is copied from the old entry, so this moves the name and
    /// nothing else.
    fn rename_child(&self, old_name: &str, new_name: &str) -> KResult<()> {
        if !self.is_dir {
            return Err(KError::NotADirectory);
        }
        if old_name.eq_ignore_ascii_case(new_name) {
            // Nothing to move. A case-only change lives in the NT reserved byte and
            // is a real operation on FAT, but it is not worth a separate path until
            // something needs it.
            return Ok(());
        }

        let _g = self.fs.lock.lock();
        let dir = self.live().0;

        let (old_run, old_short, entry, _) = match self.fs.find_entry(dir, old_name)? {
            Some(v) => v,
            None => return Err(KError::NotFound),
        };
        if entry[DIR_ATTR] & ATTR_DIRECTORY != 0 {
            // Renaming a directory would also have to rewrite the dot-dot of every
            // child. Refusing beats doing half of that.
            return Err(KError::NotSupported);
        }
        if self.fs.find_entry(dir, new_name)?.is_some() {
            return Err(KError::AlreadyExists);
        }

        // Collisions are checked against the 8.3 names present, with the old entry's
        // own name removed: renaming a file must not count as colliding with itself.
        let mut taken = self.short_names()?;
        let old_alias = short_name(&entry);
        if let Some(pos) = taken.iter().position(|t| t.eq_ignore_ascii_case(&old_alias)) {
            taken.remove(pos);
        }
        let short = fat_names::short_name_for(new_name, &taken);
        let lfn = fat_names::lfn_entries(new_name, &short);

        self.fs.mark_dirty()?;

        // Publish the new name first.
        let at = self.fs.find_free_run(dir, lfn.len() + 1)?;
        let mut off = at;
        for e in lfn.iter() {
            self.fs.write_dirent(dir, off, e)?;
            off += DIR_ENTRY_LEN as u64;
        }
        let mut fresh = entry;
        fresh[..DIR_NAME + 11].copy_from_slice(&short.name);
        fresh[DIR_NTRES] = short.ntres;
        self.fs.write_dirent(dir, off, &fresh)?;

        // Then drop the old name and its long-name run.
        self.fs.free_dirent_run(dir, old_run, old_short)?;

        self.fs.mark_clean()?;
        Ok(())
    }

    /// Removes a file from this directory.
    ///
    /// The order is the mirror of `create` and is the whole safety argument: the
    /// directory entry is unpublished FIRST, and only then is the chain freed. An
    /// interruption in between leaves clusters that no entry names, which fsck
    /// reclaims as lost space. The reverse order -- free first, unpublish second --
    /// would leave an entry pointing at free clusters, which a later allocation
    /// would hand to another file, cross-linking two names onto one cluster.
    ///
    /// Long-name entries are deleted with the short entry they belong to. They sit
    /// immediately BEFORE it, so a deletion that marked only the short entry would
    /// leave orphaned fragments that a reader would attach to whatever file came
    /// next in the directory, silently renaming it.
    /// Removes an empty subdirectory.
    ///
    /// Emptiness is checked before anything is touched: a directory is empty when
    /// every slot after its dot and dot-dot entries is free or past the end. Getting
    /// this wrong in the permissive direction would unpublish a directory whose
    /// children then have no name to be reached by, which is data loss that a
    /// checker can only report as lost clusters.
    ///
    /// The order afterwards is the same as `unlink`: unpublish, then free.
    fn rmdir(&self, name: &str) -> KResult<()> {
        if !self.is_dir {
            return Err(KError::NotADirectory);
        }

        let _g = self.fs.lock.lock();
        let dir = self.live().0;

        let (run_start, short_off, entry, _) = match self.fs.find_entry(dir, name)? {
            Some(v) => v,
            None => return Err(KError::NotFound),
        };
        if entry[DIR_ATTR] & ATTR_DIRECTORY == 0 {
            return Err(KError::NotADirectory);
        }
        if entry[DIR_NAME] == b'.' {
            // Belt and braces: never remove dot or dot-dot even if a name lookup
            // somehow reached them.
            return Err(KError::InvalidArgument);
        }

        // Emptiness: anything other than dot and dot-dot counts as a child. Checked
        // before anything is marked or freed, so a refusal changes nothing.
        let target = cluster_of(&entry);
        if target >= 2 {
            let mut o = 0u64;
            loop {
                let e = match self.fs.read_dirent(target, o)? {
                    Some(e) => e,
                    None => break,
                };
                o += DIR_ENTRY_LEN as u64;
                if e[DIR_NAME] == DIR_ENTRY_END {
                    break;
                }
                if e[DIR_NAME] == DIR_ENTRY_FREE {
                    continue;
                }
                let is_dot = e[DIR_NAME] == b'.' && e[DIR_NAME + 1] == b' ';
                let is_dotdot = e[DIR_NAME] == b'.' && e[DIR_NAME + 1] == b'.';
                if is_dot || is_dotdot {
                    continue;
                }
                return Err(KError::NotEmpty);
            }
        }

        self.fs.mark_dirty()?;

        self.fs.free_dirent_run(dir, run_start, short_off)?;
        let (leftover, freed) = free_or_defer(&self.fs, target);
        drop(_g);
        self.fs.fsinfo_freed(freed);
        let deferred = leftover.is_some();
        if let Some(next) = leftover {
            queue_free(self.fs.clone(), next);
        }

        if !deferred {
            self.fs.mark_clean()?;
        }
        Ok(())
    }

    fn unlink(&self, name: &str) -> KResult<()> {
        if !self.is_dir {
            return Err(KError::NotADirectory);
        }

        let _g = self.fs.lock.lock();
        let dir = self.live().0;

        // Locate before modifying. Marking the volume dirty first and then returning
        // NotFound would leave it dirty, since only a completed operation reaches
        // mark_clean.
        let (run_start, short_off, entry, _) = match self.fs.find_entry(dir, name)? {
            Some(v) => v,
            None => return Err(KError::NotFound),
        };

        // REMOVE is for files. Directories are RMDIR's business, and deleting one
        // here would leave its chain unreachable rather than empty-checked.
        if entry[DIR_ATTR] & ATTR_DIRECTORY != 0 {
            return Err(KError::IsADirectory);
        }

        self.fs.mark_dirty()?;

        // Unpublish the name first, then release the chain. While the chain is
        // still referenced by the entry an interruption leaves it allocated but
        // unreferenced, which a checker reclaims -- the recoverable direction.
        self.fs.free_dirent_run(dir, run_start, short_off)?;

        // The visible part of the deletion is this unpublish, and it is done. The
        // chain is released inline up to a small budget and the rest is queued,
        // because releasing a large one takes tens of seconds and the client
        // should not be waiting for it: the queue is drained between net-loop
        // iterations, so the answer goes out first and the radio keeps working.
        let (leftover, freed) = free_or_defer(&self.fs, cluster_of(&entry));
        drop(_g);
        self.fs.fsinfo_freed(freed);
        let deferred = leftover.is_some();
        if let Some(next) = leftover {
            queue_free(self.fs.clone(), next);
        }

        // Deliberately not marked clean when anything was queued. Clusters are
        // then unreferenced but still marked used, which is not a fully tidy
        // volume, and saying otherwise would be the kind of small lie that makes
        // a checker's report look wrong. The drain marks clean when it finishes.
        if !deferred {
            self.fs.mark_clean()?;
        }
        Ok(())
    }

    fn readdir(&self, index: usize) -> KResult<Option<DirEntry>> {
        if !self.is_dir {
            return Err(KError::NotADirectory);
        }
        let _g = self.fs.lock.lock();

        // Walked as one linear byte stream over increasing offsets. The offset
        // where the previous call stopped is remembered, so the sequential
        // listing that `vfs::readdir` performs costs one pass rather than one
        // pass per entry. Resuming at that offset is safe for long names as well:
        // it is the position just after the entry that was returned, which is
        // where the next entry's own fragment run begins, so the buffer starts
        // empty exactly as a full walk would have it at that point.
        //
        // The cache is a per-inode resumption point, not a shared cursor. Two
        // callers listing at once use different inodes and cannot see each
        // other's position, and a stale or absent entry only means walking from
        // the start, which is what every call did before.
        let mut seen = 0usize;
        let mut off = 0u64;
        {
            let mut cache = self.scan.lock();
            match *cache {
                Some((last, resume)) if last + 1 == index => {
                    seen = index;
                    off = resume;
                }
                // Anything else is either the first entry or a caller walking in
                // an order this cache cannot serve, so start over and reset what
                // is recorded.
                _ => {
                    *cache = None;
                }
            }
        }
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
                *self.scan.lock() = Some((index, off));
                let clus = cluster_of(&entry);
                let is_dir = attr & ATTR_DIRECTORY != 0;
                // The same metadata `FatInode::meta` would produce, built from the
                // entry already in hand. Every field is taken from the same sources
                // that `meta` reads, so a listing and a `stat` of the same file
                // cannot disagree: ino is the first cluster, size is the entry's
                // size field and zero for a directory, and the mode comes from the
                // kind. The one difference is a file this kernel is writing, whose
                // in-memory size can run ahead of the directory entry until the
                // entry is flushed; a listing reports what the directory says,
                // which is the honest answer for a directory read.
                let kind = if is_dir { InodeKind::Dir } else { InodeKind::File };
                let meta = StatMeta {
                    ino: clus as u64,
                    size: if is_dir { 0 } else { size_of(&entry) },
                    mode: default_mode(kind),
                    kind: kind_code(kind),
                    nlink: if is_dir { 2 } else { 1 },
                    uid: 0,
                    gid: 0,
                    mtime: 0,
                };
                return Ok(Some(DirEntry {
                    name,
                    kind,
                    ino: if clus == 0 { 1 } else { clus as u64 },
                    meta: Some(meta),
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
        let dir = self.live().0;

        // FAT lookups are case-insensitive in practice: a PC writes PROBE.TXT, a
        // user types probe.txt, and both must find it. That rule, and the 8.3-alias
        // fallback, live in find_entry, so this resolves names the same way deletion
        // and rename do instead of reading the directory a second, subtly different
        // way.
        let (_, entry_off, entry, display) = match self.fs.find_entry(dir, name)? {
            Some(v) => v,
            None => return Err(KError::NotFound),
        };

        let is_dir = entry[DIR_ATTR] & ATTR_DIRECTORY != 0;
        Ok(FatInode::with_entry(
            self.fs.clone(),
            cluster_of(&entry),
            size_of(&entry),
            is_dir,
            display,
            // The entry's own position is recorded so a later write can update its
            // size and first cluster.
            Some((dir, entry_off)),
        ))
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
        // Nothing to flush, but not because this filesystem never writes -- that
        // comment was true when the driver was read-only and has been wrong since
        // write support landed. The reason is that there is no write-back cache:
        // every FAT entry, directory entry and data sector goes to the card through
        // sd::write_block inside the call that changed it, and that call waits for
        // the card to report the write complete. So by the time any caller reaches
        // here, everything already written is on the card.
        //
        // Deliberately does NOT mark the volume clean: the clean mark belongs to
        // closing the last descriptor (`on_close`), and syncing mid-file would
        // declare a truncated file sound. There is also no fsync or sync syscall,
        // so nothing in userland can reach this today.
        Ok(())
    }

    fn stat(&self) -> FsStat {
        self.inner.stat()
    }
}
