# ESPRESSONODE TECHNICAL REFERENCE

> **Project:** EspressoNode
> **Purpose:** The authoritative lookup for externally defined facts this project depends on: the board's wiring and fitted parts, the ESP32-S3's memory and flash as fitted, the ESP-IDF and esp-hal contracts the kernel leans on, the FAT32 and SSH standards it implements, and the behaviour of the toolchain that builds it.
> **Authority:** Per `.ai/core.md`, consult this file before looking anything up online, and open the record behind any hardware fact before acting on it. A record is authoritative to the extent of its `status` and cited `sources`. When a better or newer source is found online, add or revise a record and notify the user.

This file records what an outside source (a datasheet, vendor manual, external repository, or measurement on this bench) says, plus observations that confirm or refute it. It does not record project history, build results, or discussion; those belong in `core-log.md`. It does not record project design choices unless an external fact forces them.

The schema is inherited from the Tang family's reference format. This project has no FPGA and no companion MCU: the ESP32-S3 is both, and the upstream kernel is a Rust `no_std` unikernel rather than the C firmware the schema was written around. `DEVICE` therefore names a fitted peripheral rather than silicon.

---

## 1. AI operating rules

```yaml
schema_version: 1

record_kinds:
  - BOARD      # the Waveshare ESP32-S3-LCD-1.47B as wired: pins, onboard parts, header, console
  - SOC        # ESP32-S3 memory, flash and the userland exec region as fitted
  - FLASH      # partition layout, where each filesystem lives, and its limits
  - DEVICE     # a fitted part: the ST7789 panel, the microSD card, the I2C sensors
  - PROTOCOL   # a wire or on-disk contract: FAT32, SSH transport
  - EXTERNAL   # behaviour owned by a dependency: esp-hal, esp-wifi, esp-println
  - TOOLCHAIN  # cargo, the esp Rust toolchain, espflash, esptool

statuses:
  VERIFIED:   "Primary source cited AND confirmed on this project's hardware or tools."
  SOURCED:    "Primary source cited; not yet confirmed on this project's hardware or tools."
  INFERRED:   "Derived from secondary sources, reverse inspection, or consistent observation; no primary source. Flag before relying on it."

rules:
  - "One fact or one tightly coupled fact group per record."
  - "Every record cites at least one source with enough detail to re-check it: repository path plus symbol, file and line, register name, datasheet revision, or tool version."
  - "Separate what the source says (statement) from what it means for this project (consequence)."
  - "Diagnostic or implementation limits chosen by this project are never recorded as standard or device limits. A transfer ceiling this firmware chose is not a FAT32 or SD limit."
  - "A record holds what is true now. When a fact changes or proves wrong, edit the record in place: revise statement and consequence, update verified_date and sources, and end verification with 'Revised <date> (core-log entry N): <what changed>'. Git and core-log.md keep the history; this file does not."
  - "Before acting on a record, check that the code paths and symbols it cites still exist; fix the record in the same cycle if they do not."
  - "Never reuse a record_id. When a record is folded into another, or split, move its id to the retired-id table in section 8 with the record that now holds its facts, after checking that every fact still true has been carried across."
  - "An INFERRED record must say how it was inferred, in verification."
  - "A fact that came from measurement on this bench is a source: cite the log entry and the tool that produced it."
  - "Verify on-disk state from a tool that reads the disk, never through a host driver that caches: `statvfs` and `df` on a mounted card report the kernel's own accounting, so a filesystem that never writes a field looks correct while the field is stale. This cost two cycles on the FSInfo count (FS-007, FS-008)."
  - "This bench has two host interfaces on the same /24 -- wired `enp4s0` at 10.10.0.42 and wireless `wlp5s0` at 10.10.0.30 -- and the board reaches the network over the wireless one. A limited broadcast to 255.255.255.255 leaves by the wired interface and never reaches the board, so a Reticulum test that relies on broadcast silently delivers nothing; send unicast to the board's address, or to its subnet broadcast on the right interface. ICMP sometimes works across the pair by accident, so ping succeeding is not evidence that a broadcast arrived."
  - "A host mount also REPAIRS on-disk state behind your back: Linux's vfat driver rewrites the FSInfo free count and restores the clean-shutdown flag on unmount, so a mount/unmount cycle can silently fix a defect and leave the next measurement looking like a success. Treat a correction seen only after the volume was mounted on a host as unattributed -- it may be the host's, not the firmware's -- and test write paths with the card in the device under test and the host's hands off it."
```

---

## 2. Topic catalog

```yaml
- topic_id: BRD
  name: "Waveshare ESP32-S3-LCD-1.47B as wired"
  description: "The board's GPIO allocation and strapping pins, the panel, TF slot and RGB bead wiring, the native USB console, and the I2C devices on the header."

- topic_id: SOC
  name: "ESP32-S3"
  description: "Flash and PSRAM as fitted, the SRAM heap, and the PSRAM exec region userland runs from."

- topic_id: FLS
  name: "Partitions and where each filesystem lives"
  description: "The partition table, the read-only espfs image at root, littlefs, the size limit of the tmpfs, and the hand-divided sectors of the NVS partition."

- topic_id: DEV
  name: "Fitted peripherals"
  description: "The ST7789 panel, the microSD card and the I2C sensors: their limits and the protocol details that bite."

- topic_id: FS
  name: "FAT32"
  description: "The on-disk structures the kernel parses: BPB, FAT chain, directory entries and long names."

- topic_id: SSH
  name: "SSH transport"
  description: "The connection-protocol contract the server implements, and the terminal disciplines that must not be applied to binary channel data."

- topic_id: RNS
  name: "Reticulum"
  description: "The node's wire format and the Rust crate it is built on: hash derivations, announce layout, and what that crate does and does not provide."

- topic_id: TOL
  name: "Toolchain"
  description: "cargo and the esp Rust toolchain, espflash, esptool, and the build and flash recipe."

- topic_id: API
  name: "Kernel-facing contracts"
  description: "Behaviour of esp-hal and esp-wifi, and of this kernel's own primitives, that the scheduler has to respect."
```

---

## 3. Active routing

| Question | Read |
|---|---|
| Which pins does the board allocate, and which are on the header | `BRD-001` |
| Which strapping pins does the board use, and what holds them at reset | `BRD-001`, `BRD-002` |
| Which pins drive the panel, and which level lights the backlight | `BRD-002` |
| Can the backlight pad carry an LEDC output | `BRD-002` |
| Why can nothing be read back from the panel | `DEV-001` |
| Which pins does the TF slot use, and which selects the card | `BRD-003` |
| How is the RGB bead wired, and what timing does it need | `BRD-006` |
| Where is the onboard IMU wired | `BRD-005` |
| How does the console reach the host, and how is the board flashed | `BRD-004`, `TOL-001` |
| How much PSRAM and flash is there, and how is it carved up | `SOC-001`, `SOC-002`, `FLS-001` |
| Why does exec fail after many processes | `SOC-002` |
| How large a file can be written to `/tmp` | `FLS-002` |
| Which NVS sectors are in use, and which is free | `FLS-003` |
| What capacity does the card report, and how is it derived | `DEV-002` |
| Why does a single-sector read work while a sequence fails | `DEV-003`, `DEV-004` |
| What cluster size and partition type does this card have | `DEV-005` |
| How is a cluster chain walked | `FS-001`, `FS-003` |
| How is a long filename stored | `FS-002` |
| Why does bulk output stall at a channel boundary | `SSH-001` |
| Why does a binary stream arrive with extra bytes | `SSH-002` |
| How is aes128-gcm@openssh.com framed, and what advances its nonce | `SSH-003` |
| How does an SFTP client decide a path is a directory | `SSH-004` |
| Why did a large SSH packet hang the connection | `API-010` |
| In what order may a FAT file be written safely | `FS-004` |
| What does the FAT32 dirty bit mean, and who maintains it | `FS-005` |
| Why do two different filenames collide on disk | `FS-006` |
| Must the FSInfo free-cluster count be maintained | `FS-007` |
| Is BPB_FSInfo relative to the volume or the FAT | `FS-008` |
| In what order may a FAT file be deleted safely | `FS-009` |
| What must a new FAT directory start with | `FS-010` |
| Why can a FAT rename not be atomic | `FS-011` |
| When may a failed operation clear the clean-shutdown bit | `FS-012` |
| Why is a FAT write path quadratic without a chain cache | `FS-013` |
| What does fsck.fat -a do with orphaned chains | `FS-014` |
| How must a truncate order its entry write and chain free | `FS-015` |
| Where may a slow chain free be deferred to | `FS-016` |
| Where must free space be read from | `FS-017` |
| Which cipher is chosen when both sides offer several | `SSH-005` |
| Why does a client reject a server whose MAC list is empty | `SSH-005` |
| How is the image built and flashed | `TOL-001`, `TOL-002` |
| Why is a newly written userland binary not present on the board | `TOL-003` |
| Why does holding a lock disable interrupts | `API-001` |
| Why does the scheduler see a frame on no task's stack | `API-002` |
| Why does the whole board freeze during a bulk SSH transfer | `API-003`, `API-001` |
| How does a frozen board recover without a human pressing reset | `API-004`, `API-001` |
| Why does a lock report itself re-entered after an interrupt | `API-005`, `API-001`, `API-003` |
| Why does a closed socket panic the net task | `API-006` |
| How do I read the real ARP and route tables | `API-007` |
| Where must a socket wait for data | `API-008` |
| Why does a UDP send fail when nothing was bound | `API-009` |
| How is a frozen board inspected without a debug probe | `TOL-004` |
| Why must a full flash dump never be committed | `TOL-005` |
| What must IO_MUX and the GPIO matrix hold for a pad to drive | `API-011` |
| How is a Reticulum identity and destination hash derived | `RNS-002` |
| Why is the node's announce 167 bytes, and what is in it | `RNS-003` |
| Can a Rust Reticulum crate be linked into this `no_std` kernel | `RNS-001` |
| Why does the build fail inside the userland step with a rust-src error | `TOL-006` |
| How is a Reticulum path request addressed | `RNS-004` |
| Why did a double lock reboot the board | `API-012` |
| How does a Reticulum link handshake and proof work | `RNS-005` |
| How are link packets encrypted | `RNS-006` |
| What is the LXMF message format, and what does its signature cover | `RNS-007` |
| Why is an announce payload sometimes 148 and sometimes 189 octets | `RNS-008` |
| Can a msgpack crate be linked into this kernel | `RNS-009` |
| What app data does an LXMF delivery announce carry | `RNS-010` |
| Why does a sent message sit at 50 percent and never arrive | `RNS-011` |
| Can the node reply to a peer that never announced | `RNS-012` |
| Why is a Reticulum node silent after a power cycle | `RNS-013` |
| How does a client ask an LXMF node for telemetry | `RNS-014` |
| How does a node answer a peer that never announced | `RNS-015` |
| What registers does the BMP581 need, and how are its counts scaled | `DEV-006` |
| Why does a board boot-loop when espfs needs formatting | `API-013` |

---

## 4. Fast lookup index

One line per live record, in the order of section 5. Retired ids are in section 8.

```yaml
BRD-001: "The Waveshare ESP32-S3-LCD-1.47B fixes most GPIOs on board and breaks out only GPIO 0, 2 to 11, 43 and 44 on header U2; GPIO 0, 3, 45 and 46 are strapping pins, with BOOT on GPIO 0, the LCD's MOSI on 45 and the backlight on 46"
BRD-002: "The 172x320 ST7789 is on SPI3 with SCLK GPIO40, MOSI GPIO45, CS GPIO42, DC GPIO41 and RST GPIO39 at column offset 34; the backlight is an N-MOSFET low-side switch gated by GPIO46 with a 10 kOhm pull-down, so high is lit and reset is dark, and Waveshare drives that pad from LEDC"
BRD-003: "The TF slot is wired for 4-bit SD with 10 kOhm pull-ups and no card detect, and runs in SPI mode on SPI2 with CLK GPIO14, CMD/MOSI GPIO15, D0/MISO GPIO16 and D3/CS GPIO21; D1 and D2 occupy GPIO18 and GPIO17"
BRD-004: "The console is the ESP32-S3's native USB Serial/JTAG at 303a:1001 with no bridge fitted, not UART0: console input arrives on the JTAG serial endpoint, esptool flashes over it, espflash connects for board-info but has not flashed over it, and asserting DTR on the port resets the chip while a raw termios open that leaves DTR alone does not"
BRD-005: "I2C on header GPIO 4 (SDA) and 5 (SCL) carries four fitted devices and no RTC: a BMP581 at 0x47, an LIS3MDL at 0x1c, an SHT4x at 0x44 and a MediaTek-class GNSS receiver at 0x10; the onboard QMI8658 IMU is on GPIO 47/48 with interrupts on GPIO 13 and 12"
BRD-006: "The RGB bead is one WS2812B-class pixel on GPIO 38, powered from 3V3 below both datasheets' minimum supply, with DIN pulled up to 3V3; frames are 24-bit MSB first and the fitted bead takes them red, green, blue, not the V5 sheet's GRB; V5 timing is 220-380 ns or 580 ns-1 us high and 580 ns-1 us low, and a frame latches after more than 280 us low"
SOC-001: "The board has 16 MB of flash and 8 MB of octal PSRAM, and the kernel runs from a 128 KB SRAM heap because PSRAM is reserved for userland"
SOC-002: "Userland executes from a 2 MB PSRAM region at the PSRAM base carved into 32 slots of 32 KB, with the text half mapped on the instruction bus at 0x42800000 and the data half directly above it, and a slot is consumed per process, so enough concurrent processes exhaust it and further exec fails"
FLS-001: "The app image is written at 0x20000 into a 4 MB factory slot described by partitions.csv, which is what esptool write_flash must be pointed at"
FLS-002: "Root is a read-only image in flash, littlefs is at /mnt/lfs, and /tmp is a ramfs that truncates a stream at 2097152 bytes rather than growing"
FLS-003: "The 24 KB nvs partition is six 4096-byte sectors divided by hand, one record per whole sector behind a four-byte magic: EWC1 Wi-Fi credentials, ESHK SSH host key seed, ERNS Reticulum identity, ERAL allow list and ERPK peer keys, with sector 5 at 0xe000 the only one still erased"
DEV-001: "The ST7789 module brings out no read line and the kernel drives its data line as MOSI only, so the panel cannot be probed in software and a dark panel is indistinguishable from a miswired one without driving it"
DEV-002: "The card reports SDHC/SDXC with 249999360 sectors of 512 bytes, which is 122070 MiB, and on SDHC a read command takes a sector number rather than a byte address"
DEV-003: "A register read's data token can arrive inside the eight clock bytes that follow a command frame, so a fixed reply window followed by a token search throws it away; one generous window scanned positionally is required"
DEV-004: "SPI mode leaves CRC checking off, so a failed transfer is only detectable as a start token that never arrives, which is why a sector read is retried"
DEV-005: "The card's volume is FAT32 with partition type 0x0c at LBA 2048, 512-byte sectors, 64 sectors per cluster so 32768 bytes per cluster, and the label TINYNODE"
FS-001: "A FAT32 BPB carries the sector size, sectors per cluster, reserved sector count, FAT count, root cluster and FAT size, and every cluster number is read against those rather than assumed"
FS-002: "Each long-filename entry holds 13 UCS-2 code units, is sequence-numbered, and the entries are stored in reverse order immediately before the 8.3 entry they belong to"
FS-003: "A FAT entry's next cluster is the low 28 bits of the 32-bit word, with the top four bits reserved, and the end of a chain is any value at or above 0x0FFFFFF8"
SSH-001: "SSH channels are window-controlled: the peer advertises a window and the sender must stop when it reaches zero until a WINDOW_ADJUST arrives, so a server that ignores the adjust while producing bulk output stalls permanently"
SSH-002: "ONLCR is a terminal output discipline, not part of the SSH channel protocol, and applying it to channel data rewrites every 0x0a as CRLF and corrupts any binary stream"
SSH-003: "aes128-gcm@openssh.com and aes256-gcm@openssh.com (RFC 5647) send the 4-byte packet length in the clear as AAD, encrypt the rest with a 16-byte tag, and use a 12-byte nonce made of a 4-byte fixed field plus an 8-byte invocation counter that advances once per encrypted packet -- not the SSH sequence number, so the plaintext key-exchange packets do not count"
SSH-004: "SFTP version 3 frames every packet as a uint32 length followed by a type byte and request id, and a client reads ATTR_PERMISSIONS as a whole POSIX st_mode -- S_IFDIR versus S_IFREG decides whether a path is a directory -- so permission bits alone make a directory look like a file; a client also ends a session by sending CHANNEL_EOF and waiting for the server to close"
SSH-005: "RFC 4253 section 7.1 selects the first algorithm on the CLIENT's name-list that the server also supports, not the server's preference, and a strict client rejects a peer whose MAC name-list is empty -- AEAD ciphers never use a MAC, but the field must still be present and non-empty"
API-010: "An SSH reassembly buffer must hold at least one whole packet, because a receiver cannot consume a partial packet and will stop reading once its buffer is full, so a limit smaller than the largest packet a peer may send deadlocks that connection with the TCP receive buffer full"
FS-004: "FAT has no journal, so write order is the only crash safety: a chain and its data must be on the card before the directory entry that publishes the file, which makes an interruption cost orphaned clusters -- reclaimed by fsck -- instead of a directory entry pointing into free space, which a PC would cross-link with later allocations"
FS-005: "In FAT32 the clean-shutdown flag is bit 31 of the FAT entry for cluster 1, alongside a hard-error bit at bit 30: cleared means the volume was not unmounted cleanly and a checker should verify it, and Linux's vfat driver clears it on an rw mount and restores it on unmount, so a mounted card reads as dirty"
FS-008: "BPB_FSInfo is a sector number relative to the START OF THE VOLUME, not to the first FAT, so it is added to the partition LBA; adding it to the FAT LBA instead reads a sector inside FAT1, whose contents will not carry the FSInfo signatures, and a signature-guarded update then silently does nothing"
FS-009: "Deletion in FAT is the mirror of creation: the directory entry must be unpublished before its chain is freed, because the reverse order leaves an entry naming clusters the FAT calls free, which a later allocation hands to another file, whereas the safe order costs only orphaned clusters that a checker reclaims"
FS-010: "A FAT directory owns a cluster like a file does, and its entry must name that cluster; it begins with two 11-byte entries, dot pointing at itself and dot-dot at its parent, where a child of the root stores zero rather than the root's cluster number because the root has no parent entry"
FS-011: "FAT has no rename operation, so a rename writes a new directory entry describing the same clusters and then deletes the old one; the order is chosen so an interruption leaves two names sharing one chain, which a checker repairs, rather than an orphaned chain, which loses the file"
FS-012: "The FAT clean-shutdown bit must be cleared only after an operation is certain to mutate the volume and set again only when it has finished, so a request that is refused for a reason it could have discovered first -- a name that does not exist, a directory that is not empty -- leaves the volume exactly as clean as it found it"
FS-013: "A FAT chain is a linked list with no index, so reaching cluster n from the first costs n reads; a write path that re-walks the chain on every call therefore costs O(clusters) per call and O(clusters squared) for a sequential transfer, which is fast on small files and pathological on large ones"
FS-014: "fsck.fat -a does not free an orphaned cluster chain, it salvages it into a file named FSCKnnnn.REC, so the cluster count does not fall and the file count rises by one per chain; the space is only recovered by deleting those files deliberately"
FS-015: "Truncating a file must write the empty state into the directory entry before freeing the old chain, because the entry write is what makes the file a valid empty file, and an interruption between the two steps must leave a complete empty file plus an unreferenced chain rather than an entry naming clusters the FAT already calls free"
FS-016: "A deletion may answer the client after unpublishing the name and release the chain afterwards, because the name is what makes the data reachable and its removal is the whole of what the client asked for; freeing the clusters is bookkeeping that can be done in slices between other work, and a slice interrupted at any point leaves clusters marked used but unreferenced, which a checker reclaims"
FS-017: "Free space must be read from the volume's own summary sector rather than from anything cached in memory, so that what the filesystem reports to a client agrees with what a peer checker reports for the same card; and a summary that cannot be read must be reported as a full volume rather than an empty one, because under-reporting free space only refuses work that might have succeeded while over-reporting starts work that will fail"
FS-006: "Uniqueness in a FAT directory is a property of the 11-byte 8.3 name, not the long name: two long names that differ only past the point where the short name is truncated reduce to the same 8.3 name, and a directory then holds two entries with identical short names, which fsck reports as a duplicate directory entry and resolves by renaming one to FSCK0000.000"
FS-007: "FSInfo records a free-cluster count at offset 488 of the sector named in BPB_FSInfo, behind the lead signature 0x41615252 and the structure signature 0x61417272 at offset 484; 0xFFFFFFFF means unknown, and a writer that allocates without decrementing it leaves a summary that every checker reports as wrong"
TOL-001: "The image is built with cargo against the esp Rust toolchain and flashed by saving a full image with espflash and writing it at 0x20000 with esptool, because espflash 3.3.0 connects over the native USB port for board-info but has not been confirmed to flash, so esptool remains the writer"
TOL-002: "The esp toolchain's rust-src is pruned and cannot build a std-using component, which is worked around with a full nightly rust-src at ~/esp-rust/esp-os, and the build must be pointed at that rustc"
TOL-003: "A userland binary must be named in the APPS list in kernel/build.rs, which rebuilds and embeds it into the espfs image at kernel build time, so a new binary that is not listed never reaches the board"
TOL-004: "The ESP32-S3's built-in USB-JTAG lets openocd-esp32 and xtensa-esp32s3-elf-gdb halt a running or frozen board and backtrace it against the kernel ELF, with no external probe"
TOL-005: "A full 16 MiB flash dump must stay out of version control because the image contains the NVS partition, which holds the Wi-Fi credentials, the persisted SSH host key seed and now the Reticulum private key, so committing one publishes material SECURITY.md exists to keep private; .gitignore excludes backups/ for exactly that reason, and the dump is made and verified locally instead"
API-001: "This kernel's Mutex disables interrupts for the whole lifetime of the guard, so any code path that blocks, sleeps or waits on another task while holding one deadlocks with interrupts off"
API-002: "esp-wifi executes parts of itself on heap-allocated stacks that this scheduler does not own, so a timer tick landing there produces a hardware frame whose stack pointer belongs to no task"
API-003: "esp-wifi waits for a contended blob mutex or semaphore by spinning on yield_task, which raises a level-3 software interrupt; with interrupts masked the owning Wi-Fi task can never run, so the caller spins forever and the whole board freezes"
API-004: "esp-hal leaves SWD, RWDT and both TIMG watchdogs disabled at init, and its Rwdt handle needs no LPWR peripheral, so this kernel arms the RTC watchdog itself at stage 0 with a reset-system action and the ROM reports that reset as 0x10"
API-005: "A Mutex guard masks interrupts at PS.INTLEVEL 15 for its whole lifetime, so restoring a previously captured PS while the guard is live re-enables the level-2 and level-3 interrupts it was masking; on this board those are esp-wifi's, and its switcher can then abandon the frame with the lock held"
API-006: "A smoltcp SocketHandle is an index into the socket set, not an identity: SocketSet::add reuses the first free slot, and get, get_mut and remove all panic when the slot is empty, so a handle kept past its socket's removal is either a dangling index or -- after reuse -- a different socket entirely"
API-007: "smoltcp publishes its address list and route table through ip_addrs, routes and routes_mut with a public Route, but its neighbour cache is private with no accessor, so a real ARP table has to be learned from the ARP frames passing through QueuedDevice rather than mirrored from the stack"
API-008: "A syscall handler cannot wait: sys_yield only sets need_resched and the actual switch happens at syscall exit in __exception, while calling yield_now from inside a handler would re-enter dispatch, so blocking belongs in libc where each retry is a separate syscall that returns normally"
API-009: "smoltcp refuses to send on a UDP socket whose own endpoint port is still zero, returning SendError::Unaddressable from send() regardless of buffer space, so an unbound UDP socket cannot transmit and can_send() being true means nothing for it"
API-011: "A GPIO pad drives only with IO_MUX MCU_SEL=1, the GPIO function, and GPIO_FUNCn_OUT_SEL=256, the simple GPIO output in a nine-bit field; OUT_SEL 128 and MCU_SEL 0 are legal values that select something else, so writes appear to succeed while the pad does not move"
RNS-001: "reticulum-rs-core 0.17.0 is the only Rust Reticulum crate that links into this kernel: its lib is named rns_core and it is no_std with default-features = false and alloc, where the std feature pulls getrandom and rand_core/std; it carries packet, identity, destination and the cryptographic primitives only, and Transport, Link, Resource and interfaces live in reticulum-rs-transport, which is std + tokio + rusqlite"
RNS-002: "A Reticulum identity hash is SHA-256 of the 64-byte public key truncated to 16 bytes; a name hash is SHA-256 of the dotted app name and aspects truncated to 10; and the destination hash is SHA-256 of name hash followed by identity hash truncated to 16, so the destination is not the identity and the two must never be reported under one label"
RNS-003: "A Reticulum single-destination announce is 167 bytes: a 2-byte header of flags and hops, the 16-byte destination hash, a 1-byte context, and a 148-byte payload of the 64-byte public key, 10-byte name hash, 10-byte random blob and 64-byte signature; the signature covers destination followed by public key, name hash and random blob, and the random blob's last five bytes are a big-endian unix timestamp that orders announce freshness"
TOL-006: "kernel/build.rs shells out to `cargo` for each userland binary, so the esp toolchain's own cargo must come first on PATH; if the rustup shim resolves instead the nested build fails to load the pruned rust-src and reports a missing rust-src manifest for std, which reads as a dependency problem rather than a PATH one"
RNS-004: "A path request is addressed to the PLAIN destination rnstransport.path.request, whose address is the full hash of the name hash with no identity hash appended, so it differs from every single destination in this project; a client payload is the wanted hash then a 16-octet tag, and a transport node inserts its own identity hash between them"
API-012: "This kernel's Mutex is not reentrant: locking it while a guard is alive panics with 'Kernel Mutex deadlock detected', and with the RTC watchdog armed that panic reboots the board, so an expression that names the same lock twice -- `L.lock().f = L.lock().f + 1` -- is a reset rather than a compile error"
RNS-005: "A Reticulum link begins with a LINKREQUEST carrying the initiator's ephemeral X25519 and Ed25519 public keys and three signalling octets encoding MTU and mode; the link id is the truncated hash of the packet's hashable part with those signalling octets stripped, both sides derive a 64-octet key by HKDF-SHA256 salted with the link id, and the responder proves the destination identity with an Ed25519 signature over the link id, its own ephemeral public key, its signing public key and the signalling octets, returned in a PROOF packet whose LRPROOF context addresses the link id rather than the destination hash"
RNS-006: "A Reticulum link packet is a Token: AES-256-CBC with PKCS7 padding, then an HMAC-SHA256 over the 16-octet IV and the ciphertext, with the 64-octet derived key split so the first 32 octets sign and the second 32 encrypt; there is no version or timestamp field, unlike the Fernet variant it derives from, and keepalive, LRPROOF, resource-proof and cache-request packets are the exceptions that travel unencrypted"
RNS-007: "An LXMF message is destination hash, source hash, a 64-octet Ed25519 signature and a msgpack payload that is the four-element array timestamp, title, content, fields; title and content are byte strings, the hashes are destination addresses rather than identity hashes, and the signature covers destination, source, payload and then the sha256 of those three appended, so signing the payload alone fails"
RNS-008: "An announce payload is 148 octets in its simplest form, 180 with a ratchet, and 189 with a ratchet plus nine octets of app data; a ratchet inserts 32 octets before the signature and app data appends after it, and the signature covers both, so a validator that assumes 148 and signs only the first four fields rejects every announce from an LXMF router"
RNS-009: "No msgpack crate links into this kernel: rmp pulls num-traits with a default std feature that Cargo feature unification will not let a dependent disable, rmp-serde and lxmf-wire pull serde_json, and the failure is a literal `extern crate std` in num-traits, so the codec is written here in drivers/rns/msgpack.rs"
RNS-010: "An LXMF delivery announce carries a three-element msgpack array of display name, stamp cost and a supported-functionality list, where the name is a bin rather than a str, a nil stamp cost means none is required, and SF_COMPRESSION is 0x00; a client renders element 0 as the contact name and reads element 1 through stamp_cost_from_app_data, which tolerates an absent or empty blob"
RNS-011: "Any packet addressed to a link id carries destination type LINK (0x03) in the flags byte, never SINGLE: RNS writes LINK for every link-addressed packet and its inbound proof path attaches a proof to the link only when the destination type says LINK, so a proof sent as SINGLE is well formed, verifies, and is dropped, leaving the sender stuck at sent-but-not-delivered"
RNS-012: "A reply to an LXMF message needs the sender's identity public key, and the only place a peer publishes one is its announce, so a peer that opens a link and sends without announcing is readable and unanswerable from a stored key; the link it opened is the alternative return path"
RNS-013: "This board has no discrete real-time clock chip, but the GNSS receiver at I2C 0x10 has a battery-backed clock that holds UTC and the date across power cycles without a fix, so time is available at boot with no network; every wall-clock value is otherwise derived from an offset that starts at zero and reads 1970 until a source sets it, which makes a Reticulum node silent because it refuses to announce with a timestamp it knows is wrong"
RNS-014: "A client asks for telemetry through FIELD_COMMANDS (0x09), a list of single-key dicts whose keys are Sideband command ids PING 0x02, ECHO 0x03, TELEMETRY_REQUEST 0x01, and the answer goes in FIELD_TELEMETRY (0x02) as a bin wrapping a msgpack map of sensor ids TIME 0x01, PRESSURE 0x03, TEMPERATURE 0x07, MAGNETIC_FIELD 0x09, INFORMATION 0x0F, RAM 0x14, with the message content left empty because body text makes a client show it as chat"
RNS-015: "A reply needs the sender's identity public key only if it goes out as an opportunistic packet; answering over the link the peer opened needs no key at all, because the link already carries a derived key, so a client that connects and sends without announcing is answerable on that link"
RNS-016: "A client wires its reply callback only after it receives the delivery proof, in a backchannel step that sends LINKIDENTIFY (context 0xFB) before registering the callback, so a reply sent earlier is decrypted correctly and then dropped because nothing is listening"
RNS-017: "An LXMF message names its source by the sender's delivery address, not its identity hash: both are 16 octets from the same key pair and differ in value, and a client resolves the sender by what it finds in that field, so an identity hash there gives a reply that arrives, parses and cannot be attributed"
RNS-018: "A Reticulum signature proves an identity, never a permission: anyone can mint a keypair and announce, so authorisation is a separate decision the node must make, and this project fails closed with no list meaning nobody where the T-Watch list fails open when absent for backward compatibility"
RNS-019: "An NMEA RMC sentence carries position as ddmm.mmmm with a separate hemisphere, latitude using two degree digits and longitude three, so the split depends on the field; this receiver also reports a battery-backed time and a position that agrees with its location, and the SHT4x needs 8.3 ms between the measure command and the read or it NACKs"
TOL-007: "Wall time on this board is uptime plus an anchor plus a slew in progress, and only drivers/clock.rs may move it: sources rank GpsFix over Ntp over GpsRtc over Unset, a lower rank never overwrites a higher one, corrections never jump backwards, small ones are slewed over a bounded window and large forward ones are stepped"
DEV-006: "The BMP581 answers at I2C 0x47 with chip id 0x50; chip id is register 0x01, OSR_CONFIG 0x36 carries osr_t bits 2:0, osr_p bits 5:3 and press_en bit 6, ODR_CONFIG 0x37 carries odr_sel bits 6:2 and pwr_mode bits 1:0, and the data registers are temperature at 0x1D and pressure at 0x20, each three octets transmitted XLSB first so the most significant byte arrives last"
API-013: "A boot step that runs longer than the watchdog timeout must feed it, because the RTC watchdog fires at 10 s and reboots the board; the espfs format loop erases roughly a thousand sectors and sits ahead of the first feed in the boot sequence, so without a feed inside the loop a board that needs to format boot-loops forever"
```

---

## 5. Records

Records are grouped in the order of the topic catalog, and numbered within each topic.

```yaml
- record_id: BRD-001
  kind: BOARD
  topic_id: BRD
  title: "The Waveshare ESP32-S3-LCD-1.47B fixes most GPIOs on board and breaks out only GPIO 0, 2 to 11, 43 and 44"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "The board is a Waveshare ESP32-S3-LCD-1.47B built on an ESP32-S3R8 with a 16 MB W25Q128JVSI flash. Its schematic's GPIO table allocates GPIO 0 to the BOOT button with a 10 kOhm pull-up, GPIO 1 to BAT_ADC, GPIO 12 and 13 to the QMI8658 IMU's INT2 and INT1, GPIO 14, 15, 16, 17, 18 and 21 to the TF slot, GPIO 19 and 20 to USB D- and D+, GPIO 38 to the RGB bead, GPIO 39, 40, 41, 42, 45 and 46 to the LCD, GPIO 43 and 44 to UART0 TXD and RXD, and GPIO 47 and 48 to the IMU's SCL and SDA. The 18-pin header U2 carries VBUS, GND, 3V3, BAT, TXD, RXD and GPIO 0 and 2 to 11, so GPIO 1, 12 to 21 and 38 to 48 exist on board only. GPIO 0, 3, 45 and 46 are ESP32-S3 strapping pins latched at reset and ordinary IO afterwards: GPIO 0 and 46 select the boot mode, GPIO 45 selects the VDD_SPI voltage, GPIO 46 also gates ROM message printing and GPIO 3 selects the JTAG source. GPIO 0 high is SPI boot whatever GPIO 46 holds, GPIO 0 low with GPIO 46 low is download boot, and GPIO 0 low with GPIO 46 high is an invalid combination; the internal defaults are GPIO 0 pulled up and GPIO 45 and 46 pulled down."
  consequence: "esp-hal names GPIO numbers directly and this board numbers its pins only one way, so the double numbering that governed the Arduino Nano ESP32 no longer applies. Everything the Nano's carrier provided had to move onto the header or onto the board's own parts at core-log entry 54: the TF slot replaced the carrier's microSD (BRD-003), I2C moved to GPIO 4 and 5 (BRD-005), and the SSD1351 OLED was replaced by the onboard ST7789 (BRD-002). Two onboard peripherals sit on strapping pins and both are safe by circuit rather than by software: the backlight's gate pull-down holds GPIO 46 low at reset, matching its strap default (BRD-002), and the LCD's MOSI on GPIO 45 is not driven until SPI3 is configured. Holding BOOT while reset is released enters download mode, so nothing destructive may be bound to the button (core-log entry 59). Until core-log entry 78 the kernel's `heartbeat` task, inherited from upstream EspressoOS where GPIO 2 was an LED, configured GPIO 2 as an output and toggled it every 500 ms, so the header pin carried a 1 Hz square wave from boot; the kernel no longer configures GPIO 2 at all."
  sources:
    - "Waveshare ESP32-S3-LCD-1.47B schematic diagram, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B_schematic_diagram.pdf, sha256 43738d1480ef9c983bca3e7f1f7ad852c288a1bd00f1621f9ac3e6974e7539fd: the GPIO table, header U2, Key2 BOOT with R10, the USB block and U4 ESP32-S3R8"
    - "Waveshare ESP32-S3-LCD-1.47B wiki, www.waveshare.com/wiki/ESP32-S3-LCD-1.47B, retrieved 2026-12-12: Features and the Interfaces tables"
    - "Espressif ESP32-S3 Series Datasheet v1.6 section 2.6: Table 2-9 default configuration of strapping pins and Table 2-11 chip boot mode control"
    - "kernel/src/main.rs: drivers::i2c::init with GPIO4 and GPIO5, drivers::spi::init with GPIO14, GPIO15 and GPIO16, and drivers::st7789::init with SPI3, GPIO40, GPIO45 and GPIO46"
    - "kernel/src/drivers/button.rs: BTN_GPIO 0"
  verification: "Every onboard allocation the kernel uses has been exercised on this board: the TF slot on SPI2 (core-log entry 54), I2C on the header (entry 55), BOOT on GPIO 0 (entry 59) and the panel on SPI3 (entries 60 to 62). The schematic's table and the wiki agree on every pin both list. The IMU and RGB bead allocations come from the schematic alone and have not been driven. Revised 2026-12-12 (core-log entry 75): this record described the Arduino Nano ESP32's double pin numbering, which stopped applying when the project moved to this board at entry 54; it was not revised then."

- record_id: BRD-002
  kind: BOARD
  topic_id: BRD
  title: "The ST7789 panel is on GPIO 40/45/42/41/39, and the backlight on GPIO 46 is an active-high low-side switch"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "The onboard 1.47 inch TFT is driven by an ST7789 at 172 by 320 pixels through a 12-pin module connector carrying SCL, SDA, CS, D/C and RES and no read line. The ESP32-S3 drives SCLK on GPIO 40, MOSI on GPIO 45, CS on GPIO 42, DC on GPIO 41 and RST on GPIO 39. The backlight is not a logic input of the module: GPIO 46 drives the gate of Q4, an SI2302 N-channel MOSFET, through R14 1 kOhm, with R16 10 kOhm from gate to ground, and Q4 switches the backlight cathode LEDK to ground through R11 10 Ohm while LEDA sits on 3V3; R13, a gate pull-up position, is not fitted. Waveshare's own examples address the panel at a column offset of 34 and drive the backlight from LEDC PWM: the ESP-IDF example uses a low-speed channel at 4 kHz with 13-bit duty, and the Arduino example uses 1 kHz."
  consequence: "The backlight lights when GPIO 46 is driven high and is dark when the pin is low or undriven, so it is off from reset until software claims the pin, and the pull-down agrees with GPIO 46's strapping default of 0 (BRD-001). kernel/src/drivers/st7789.rs owns SPI3 rather than sharing SPI2 with the TF slot, uses X_OFFSET 34 to place the 172-pixel window in the controller's 240-wide RAM, and turns the backlight on last in bring-up through set_backlight, so a dark screen after bring_up means the sequence failed rather than that the glass is unlit. Because Waveshare's ESP-IDF example drives this exact pad from LEDC, the pad and its circuit can carry an LEDC output, so an LEDC signal that fails to reach GPIO 46 is a fault of the code that configured it, not of the board (core-log entry 74). Nothing reads back from the glass (DEV-001)."
  sources:
    - "Waveshare ESP32-S3-LCD-1.47B schematic diagram, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B_schematic_diagram.pdf, sha256 43738d1480ef9c983bca3e7f1f7ad852c288a1bd00f1621f9ac3e6974e7539fd: the Back Light block with Q4 SI2302CDS-T1-E3, R14, R16, R13 NC and R11, and the LCD1 connector pinout"
    - "Waveshare ESP32-S3-LCD-1.47B wiki, www.waveshare.com/wiki/ESP32-S3-LCD-1.47B, retrieved 2026-12-12: the LCD interface table and the ST7789 172x320 specification"
    - "Waveshare ESP32-S3-LCD-1.47B-Demo.zip, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B-Demo.zip, sha256 9e375aeb82e4ad56212cbbfbf6a8dc7ddb1183469d9904b2d09c7ba070699e08: ESP-IDF main/LCD_Driver/ST7789.h EXAMPLE_PIN_NUM_*, Offset_X 34, LEDC_LOW_SPEED_MODE, LEDC_TIMER_13_BIT and LEDC_FREQUENCY 4000; main/LCD_Driver/ST7789.c example_ledc_init; Arduino examples/LCD_Image/Display_ST7789.h Frequency 1000 and Display_ST7789.cpp Backlight_Init"
    - "kernel/src/drivers/st7789.rs: LCD_W, LCD_H, X_OFFSET, bring_up and set_backlight"
    - "kernel/src/main.rs: drivers::st7789::init(peripherals.SPI3, peripherals.GPIO40, peripherals.GPIO45, peripherals.GPIO46)"
  verification: "Driven on this board: colour bands and fills confirmed by the operator with every control pin on esp-hal and then on the kernel GPIO driver (core-log entries 60 and 61), the full 24 by 28 text grid confirmed against a ruler (entry 67), and `gpio write 46` switching the backlight on and off (entry 74). Waveshare's LEDC backlight is taken from its source code and was not run here. Revised 2026-12-12 (core-log entry 75): this record described the Nano carrier's SSD1351 OLED, which was removed at entry 54."

- record_id: BRD-003
  kind: BOARD
  topic_id: BRD
  title: "The TF slot is wired for SD bus mode and run in SPI mode on GPIO 14/15/16 with select on GPIO 21"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "The board's TF socket is wired for 4-bit SD bus mode: CLK on GPIO 14, CMD on GPIO 15, D0 on GPIO 16, D1 on GPIO 18, D2 on GPIO 17 and D3 on GPIO 21, with each signal pulled up to 3V3 through 10 kOhm (R23 to R28), and no card-detect contact connected. In SPI mode CMD carries the host's MOSI, D0 the card's MISO and D3 the chip select, which is how the schematic's GPIO table labels GPIO 15, 16 and 21."
  consequence: "kernel/src/drivers/sd.rs runs the slot in 1-bit SPI mode on SPI2 with SD_CS_PIN 21. The pull-up on D3 keeps the card deselected until the driver drives the select, and no other device shares this bus. 4-bit SD bus mode is physically available on this socket; that the kernel does not use it is this project's choice, not a board limit. GPIO 17 and 18 are the card's D2 and D1 even while SPI mode ignores them, so they must not be repurposed with a card fitted (core-log entry 54)."
  sources:
    - "Waveshare ESP32-S3-LCD-1.47B schematic diagram, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B_schematic_diagram.pdf, sha256 43738d1480ef9c983bca3e7f1f7ad852c288a1bd00f1621f9ac3e6974e7539fd: TF1, the R23 to R28 pull-ups, R22 and R29, and the GPIO table's SD Card column"
    - "Waveshare ESP32-S3-LCD-1.47B wiki, www.waveshare.com/wiki/ESP32-S3-LCD-1.47B, retrieved 2026-12-12: the TF Card interface table"
    - "kernel/src/drivers/sd.rs: const SD_CS_PIN: u8 = 21"
    - "kernel/src/main.rs: drivers::spi::init with GPIO14, GPIO15 and GPIO16"
  verification: "Confirmed on this board at core-log entry 54: with select on GPIO 21 the card answered CMD8 with 000001aa and OCR c0ff8000, block 0 carried aa55 with partition 1 of type 0c at LBA 2048 and the label TINYNODE, and the volume mounted at /mnt/sd. Revised 2026-12-12 (core-log entry 75): this record described the Nano carrier's SPI-only socket with a solder-jumper select, which was replaced by this slot at entry 54."

- record_id: BRD-004
  kind: BOARD
  topic_id: BRD
  title: "The console is native USB Serial/JTAG with no bridge fitted, and Linux resets the chip on open"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "The board's Type-C connector wires USB D- and D+ straight to the ESP32-S3's GPIO 19 and 20 through 22 Ohm series resistors, with no USB-UART bridge fitted, so the host sees the chip's native USB Serial/JTAG peripheral, which enumerates as 303a:1001. Console input therefore arrives on that peripheral's endpoint, not on UART0's FIFO, and the host sees a CDC device that disappears and reappears when the chip resets. UART0 is brought out only as TXD and RXD on header U2."
  consequence: "The kernel was patched to read the JTAG serial endpoint: kernel/src/drivers/uart.rs reads EP1 at 0x6003_8000 and enables it with bit 2 of EP1_CONF, because the stock upstream driver read only UART0 and the board appeared to ignore the keyboard. The flashing recipe remains espflash save-image followed by esptool write_flash at 0x20000 (TOL-001), although espflash 3.3.0 does connect over this port for board-info once espflash.toml names its identity (core-log entry 70). A CH343 bridge, such as the 1a86:55d3 identity espflash.toml also names, is not part of this board, so if the host enumerates one it is an external adapter. Opening the serial port with DTR or RTS asserted resets or holds the chip. On this Linux bench opening the port resets the chip even when pyserial lowers both before open, so any tool that opens the console must expect a fresh boot and wait for it, and should open the port once and keep it open."
  sources:
    - "kernel/src/drivers/uart.rs: the EP1 read at 0x6003_8000 and the EP1_CONF bit 2 write"
    - "Espressif ESP32-S3 TRM: USB Serial/JTAG controller registers EP1 and EP1_CONF"
    - "espflash, measured on this bench 2026-12-09"
    - "Waveshare ESP32-S3-LCD-1.47B schematic diagram, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B_schematic_diagram.pdf, sha256 43738d1480ef9c983bca3e7f1f7ad852c288a1bd00f1621f9ac3e6974e7539fd: the USB block with J1, R19 and R20 to U4 pins 25 and 26, and header U2"
    - "espflash.toml: the two usb_device entries, and espflash 3.3.0 board-info measured on this bench 2026-12-11 (core-log entry 70)"
  verification: "Confirmed on this bench: esptool at 460800 reads the MAC and writes the app image, espflash connects for board-info once espflash.toml names the port but has not been confirmed to flash, and the shell responds to typed commands only after the EP1 read was added. Opening the port with pyserial and asserting rts/dtr was observed to reset the board; lowering both before reading leaves it running, which is what uptime probes rely on. Revised 2026-12-09 (core-log entry 2): that does not hold on this Linux bench with pyserial 3.5, where every open, with dtr and rts set False before open(), produced a fresh boot log and an uptime of a few seconds, so tools/ssh_stall_test.py treats an open as a reset. Revised 2026-12-09 (core-log entry 4): the reset follows from asserting DTR, which pyserial does on open, and not from the open call, because opening the same port with os.open and raw termios attributes, never touching DTR or RTS, left the board running and /proc/uptime read 72935 ms afterwards; that is how the boot log of the watchdog's own reset was captured. Revised 2026-12-12 (core-log entry 75): the board-level wiring is re-sourced from the Waveshare schematic after the move at entry 54, and the claim that espflash cannot connect over this port is narrowed, because entry 70 measured `espflash board-info` connecting over 303a:1001 and reporting the chip, flash size and MAC; flashing through espflash over this port has not been confirmed."

- record_id: BRD-005
  kind: BOARD
  topic_id: BRD
  title: "The header I2C bus on GPIO 4/5 carries four devices at 0x10, 0x1c, 0x44 and 0x47, and the onboard IMU is on GPIO 47/48"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "On I2C with SDA on GPIO 4 and SCL on GPIO 5, both on header U2, the fitted sensor stack answers at 0x10, 0x1c, 0x44 and 0x47. The magnetometer at 0x1c identifies as an LIS3MDL with WHO_AM_I 0x3d; the pressure and temperature sensor at 0x47 reports chip id 0x50, which is a BMP581; 0x44 is an SHT4x temperature and humidity sensor; and 0x10 is a MediaTek-class GNSS receiver that streams NMEA. No real-time clock is fitted on this bus. The board's own QMI8658 IMU is on a separate pair that is not on the header, SCL GPIO 47 and SDA GPIO 48, with INT1 on GPIO 13 and INT2 on GPIO 12."
  consequence: "kernel/src/drivers/sensors.rs drives the BMP581, the LIS3MDL and the SHT4x, and kernel/src/drivers/gps.rs reads the receiver, which is also the board's time source (RNS-013, TOL-007). The addresses are recorded so a wiring fault stays distinguishable from a software fault: an empty scan means the harness or the pins, not the driver. The IMU has no driver and shares no pins with this bus. Core-log entry 55 avoided GPIO 10 and 11 on the belief that the IMU might be wired there; the schematic shows it is not, so those header pins are free."
  sources:
    - "Measurement on this bench 2026-12-09: i2c scan, and WHO_AM_I and chip-id reads through the kernel's i2c driver"
    - "ST LIS3MDL datasheet: WHO_AM_I register 0x0F fixed value 0x3d"
    - "Bosch BMP581 datasheet: chip id register 0x01 fixed value 0x50"
    - "Sensirion SHT4x datasheet: soft reset 0x94, measure 0xFD, the six-octet reply and its CRC-8 polynomial 0x31"
    - "Measurement on this bench 2026-12-11: the SHT4x reply 66 c6 6f 54 77 8a with both CRCs verifying, and NMEA at 0x10"
    - "kernel/src/main.rs: drivers::i2c::init(peripherals.I2C0, peripherals.GPIO4, peripherals.GPIO5), and kernel/src/drivers/i2c.rs: init(i2c0, sda, scl)"
    - "Waveshare ESP32-S3-LCD-1.47B schematic diagram, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B_schematic_diagram.pdf, sha256 43738d1480ef9c983bca3e7f1f7ad852c288a1bd00f1621f9ac3e6974e7539fd: U3 QMI8658 with IMU_SCL, IMU_SDA, IMU_INT1 and IMU_INT2, and the GPIO table's IMU column"
    - "Waveshare ESP32-S3-LCD-1.47B-Demo.zip, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B-Demo.zip, sha256 9e375aeb82e4ad56212cbbfbf6a8dc7ddb1183469d9904b2d09c7ba070699e08: ESP-IDF main/I2C_Driver/I2C_Driver.h I2C_Touch_SCL_IO 47 and I2C_Touch_SDA_IO 48"
  verification: "Enumerated and identified on this board on 2026-12-09 with the kernel's own scanner after the I2C remap to GPIO 11/12. Revised 2026-12-11 (core-log entry 46): all four devices are now identified, and there is no RTC on this bus. The scan reports 0x10, 0x1c, 0x44 and 0x47. The BMP581 at 0x47 and the LIS3MDL at 0x1c are driven by kernel/src/drivers/sensors.rs, which reports 25.74 C and a magnetic field of about 0.52 gauss. 0x44 is an SHT4x: a bare read is refused with EIO, which is a command-driven part rather than a register file, and a soft reset (0x94) followed by a high-precision measurement (0xFD) returns six octets whose two CRC-8 checks both verify, decoding to 25.26 C and 35.24 %RH -- within half a degree of the BMP581 reading, which is an independent cross-check rather than the same part agreeing with itself. 0x10 is a GNSS receiver: a plain read returns NMEA, observed as `$GLGSA,A,1,,,,,,,,,,,,,*1E` and `$GPGSV,1,1,00*7...`, where GSA fix type 1 means no fix and GSV reports zero satellites in view, which is what an antenna indoors should report. The absence of an RTC is a fact this record now states rather than leaves to inference, because RNS-013 depends on it: the clock must come from somewhere else. Revised 2026-12-12 (core-log entry 75): the bus moved from GPIO 11/12 to GPIO 4/5 with the move to the Waveshare board, where all four devices answered and the BMP581 and LIS3MDL identified by register (core-log entry 55); the SHT4x and the receiver have since gained drivers (entries 47, 48 and 50); and the onboard IMU's pins are recorded from the schematic."

- record_id: BRD-006
  kind: BOARD
  topic_id: BRD
  title: "The RGB bead is one WS2812B-class pixel on GPIO 38, powered from 3V3 with a pulled-up data input, and it takes its colour bytes red first"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "LED2 is a single addressable RGB bead marked WS2812B-0807 in the schematic: VDD on 3V3, DIN on GPIO 38 through the net RGB_IO with R21 10 kOhm pulling it up to 3V3, and DOUT unconnected, so the chain is one pixel long. Worldsemi's WS2812B datasheet Ver. V5 specifies a 24-bit frame sent G7 first through B0, green then red then blue with the most significant bit first; a 0 code of 220 to 380 ns high followed by 580 ns to 1 us low; a 1 code of 580 ns to 1 us high followed by 580 ns to 1 us low; a frame latched by holding the line low for more than 280 us; a supply of 3.7 to 5.3 V; and VIH of at least 2.7 V. Xinglight's datasheet for the XL-0807RGBC-WS2812B, a part matching the schematic's name and its 2.0 by 1.8 by 0.8 mm package, gives a supply of 3.5 to 5.5 V and VIH of 0.7 VDD, and publishes no code timing. Waveshare's ESP-IDF example drives the bead with Espressif's led_strip 2.5.5 over RMT at 10 MHz resolution in the WS2812 model, whose encoder sends 300 ns high and 900 ns low for a 0, 900 ns high and 300 ns low for a 1, and a 280 us low reset, and which loads its pixel buffer green, red, blue."
  consequence: "The bead needs a per-bit pulse train that PWM cannot express at any duty cycle, so RMT is the peripheral for it, and GPIO 38 is claimed by nothing else in this kernel (core-log entry 74). Four external facts constrain the driver. The bead runs at 3.3 V, below the minimum supply of both datasheets; that is Waveshare's design and not a limit this project chose, and it is a reason to place every pulse well inside the datasheet windows rather than near their edges. At 3.3 V both input thresholds, 2.7 V absolute and 0.7 VDD or 2.31 V, sit below a 3.3 V GPIO high, so no level shifter is needed. R21 holds DIN high from reset until the RMT claims the pin, so the transmitter's idle level must be low and the line must be held low for more than 280 us before the first frame, or the bead can read the idle high as the start of a bit. And the example's 1-code low time of 300 ns lies outside the V5 window of 580 ns to 1 us, so the example works as a wiring reference but not as a timing reference: the driver's timing is to be chosen inside the V5 windows. The fitted bead does not take the datasheet's byte order: it reads the first byte as red and the second as green, so a driver written to the V5 sheet or to led_strip's WS2812 model shows red as green and green as red, while blue, white and every grey are unaffected and cannot reveal the swap. Waveshare's demos cannot reveal it either, because both cycle a colour table through a GRB encoder and never show a named colour. `kernel/src/drivers/rgb.rs` therefore sends red, green, blue, held in its `ORDER` constant, and `led status` prints the order in use. Mixed colours are a property of this unit rather than of a colour table: at 3.3 V a yellow of 255 160 0 read as orange and 255 210 0 reads as yellow, so a mix is tuned by eye on the board, and the project's seven status colours, red, green, blue, yellow at 255 210 0, cyan, magenta and white, are held in `tools/led_palette.py` as the one source of their values. From core-log entry 78 the bead is driven by default by the status heartbeat in `kernel/src/drivers/statusled.rs`, which flashes one palette colour per status bit at fixed offsets every 10 s; a colour set by hand through `/dev/rgb0` pauses it, and `led heartbeat on` resumes it."
  sources:
    - "Waveshare ESP32-S3-LCD-1.47B schematic diagram, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B_schematic_diagram.pdf, sha256 43738d1480ef9c983bca3e7f1f7ad852c288a1bd00f1621f9ac3e6974e7539fd: LED2 WS2812B-0807, R21, and the GPIO table's RGB_IO on GPIO 38"
    - "Waveshare ESP32-S3-LCD-1.47B wiki, www.waveshare.com/wiki/ESP32-S3-LCD-1.47B, retrieved 2026-12-12: the RGB Light Beads interface table, RGB_Control on GPIO 38"
    - "Worldsemi WS2812B datasheet Ver. No. V5, copy at mm.digikey.com/Volume0/opasdata/d220001/medias/docus/8880/WS2812B.pdf, sha256 0d91e6c904115d76e05c99cc59a7bee6396b2f5d7915965983cedf5c68c147b3: Data Transfer Time, Composition of 24bit data, supply voltage and VIH"
    - "Xinglight XL-0807RGBC-WS2812B datasheet, files.waveshare.com/wiki/ESP32-S3-Nano/XL-0807RGBC-WS2812B.pdf, sha256 b1395b213cfe043ca0eca94e8b7ee14d5f6f4d657718594a2d15a8c21bb6cb14: dimensions, limit parameters, electrical characteristics and pinout"
    - "Waveshare ESP32-S3-LCD-1.47B-Demo.zip, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B-Demo.zip, sha256 9e375aeb82e4ad56212cbbfbf6a8dc7ddb1183469d9904b2d09c7ba070699e08: ESP-IDF main/RGB/RGB.h BLINK_GPIO 38 and main/RGB/RGB.c RGB_Init; components/espressif__led_strip 2.5.5 src/led_strip_rmt_encoder.c LED_MODEL_WS2812 durations and reset_ticks, and src/led_strip_rmt_dev.c the GRB pixel order; Arduino/examples/LCD_Image/RGB_lamp.cpp neopixelWrite on PIN_NEOPIXEL 38"
    - "Measurement on this board 2026-12-12 (core-log entry 76): RMT channel 0 frames observed by eye"
    - "Operator's comparison on this board 2026-12-12 (core-log entry 77): the seven-colour cycle in tools/led_palette.py at 1 s per colour, yellow at 255 160 0 and then 255 210 0"
  verification: "Confirmed on this board 2026-12-12 (core-log entry 76) with RMT channel 0 at 12.5 ns ticks sending T0H 300 ns, T0L 800 ns, T1H 800 ns, T1L 800 ns and a 350 us low before and after each frame. A frame of 00 FF 00 on the wire lit the bead solid green and a frame of FF 00 00 lit it red, which is the observation that the bead takes red first; with the driver then sending red, green, blue, the operator confirmed red, green, blue, white, a dim magenta at 20 0 20 and off, each by eye. The frame timing in the V5 windows is therefore confirmed as sufficient at 3.3 V on this unit; it is not a measurement of the bead's actual thresholds, which were not probed. The schematic still names the part without a vendor, so which datasheet governs the fitted bead remains inferred from its name and package. Revised 2026-12-12 (core-log entry 76): moved from SOURCED to VERIFIED, and the byte order measured here replaces the GRB order this record had taken from the V5 sheet as the order the driver uses. Revised 2026-12-12 (core-log entry 77): the operator watched the seven status colours cycle at 1 s each and accepted all seven as readable by name once yellow was raised from 255 160 0, which read orange, to 255 210 0."

- record_id: SOC-001
  kind: SOC
  topic_id: SOC
  title: "16 MB flash, 8 MB octal PSRAM, and a 128 KB SRAM heap"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The fitted ESP32-S3 has 16 MB of flash and 8 MB of octal PSRAM. The kernel keeps its own allocations on a 128 KB internal SRAM heap and adds the PSRAM to the heap as a separate region above it."
  consequence: "SRAM is the scarce resource and PSRAM is the plentiful one, which is the opposite of what a naive port assumes. Every unbounded buffer in the kernel is therefore a risk: the SSH transmit queue was an ordinary Vec and a session that outran the link grew it until an allocation failed, killing the connection. It is now capped at 16 KiB, which converts the growth into backpressure rather than a heap failure."
  sources:
    - "Measurement on this board 2026-12-09: boot log '[kernel] PSRAM added to heap: 7340032 bytes @ 0x3c320000 (1MB reserved for Userland @ 0x3c220000)' and '[kernel] Memory: 128 KB SRAM heap + 8 MB Octal PSRAM'"
    - "kernel/src/main.rs and kernel/src/mm/heap.rs: the SRAM heap and the PSRAM addition"
    - "kernel/src/drivers/ssh/mod.rs: const MAX_TX_BUFFER_SIZE: usize = 16 * 1024"
  verification: "Read from this board's own boot log and checked against /proc/meminfo, which reports MemFree around 7171088 bytes because PSRAM dominates the total. The SRAM figure is the kernel's heap as it configures it, not a datasheet limit, and is recorded as fitted rather than as silicon."

- record_id: SOC-002
  kind: SOC
  topic_id: SOC
  title: "Userland runs from 32 PSRAM slots of 32 KB and a slot is spent per process"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "Userland images execute from a 2 MB PSRAM region reserved at the PSRAM base, divided into a 1 MB text half mapped on the instruction bus at 0x42800000 and a 1 MB data half addressed directly, so the region is 32 slots of 32768 bytes. The split is arithmetic: both halves must be exactly half of USER_REGION_SIZE, which 32 x 32 KB satisfies at 2 MB. The runtime PSRAM base is not a constant -- it is EXTMEM_ORIGIN plus the flash pages the image maps, which was 0x3c230000 on the 2026-12-10 build -- so only the instruction-bus base is fixed and the data base must be read at boot."
  consequence: "A slot is allocated per process, not per binary, so concurrency is the constraint and this is the number that governs it: 28 background `sleep` jobs plus init and a shell reached 31 of 32 slots with no exec failure, where 10 jobs already failed under the previous 16-slot pool. The stride is 0x8000 in /proc/<pid>/maps. SLOT_COUNT cannot exceed 32 without widening SLOTS_USED, a single AtomicU32, so the next increase is a code change and not just a larger region; the instruction-bus MMU is not the limit, since the window is 32 MB of 64 KB pages and this maps 32 of its 512 entries at 0x42800000."
  sources:
    - "kernel/src/mm/psram_exec.rs: USER_REGION_SIZE 0x20_0000, SLOT_SIZE 32 KB, SLOT_COUNT 32, the static asserts on the halves, and slot_text_exec / slot_data"
    - "kernel/src/main.rs: user_psram_size taken from USER_REGION_SIZE, map_instruction and the heap carve-up above it"
    - "kernel/src/fs/procfs.rs: /proc/zoneinfo printing the slot constants rather than a literal"
    - "esp-hal 0.23.1 src/soc/esp32s3/psram.rs: ICACHE_MMU_SIZE 0x800, MMU_PAGE_SIZE 0x10000 and the mapped-pages start computation"
    - "kernel/build.rs: LINK_TEXT asserted equal to slot_text_exec(0), and LINK_DATA noted as a link-time origin the loader biases away from"
    - "Measurement on this board 2026-12-10 (core-log entry 7)"
  verification: "Confirmed on hardware: /proc/zoneinfo reported psram_exec_slots_total 32 with 3 in use at idle, /proc/self/maps showed a 0x8000 stride with slot 2 text at 0x42810000 and data at 0x3c340000, and the boot log reported 2048 KB reserved with 6291456 bytes of PSRAM added to the heap. The 16 KB slot size that the upstream documentation states was rejected by measurement, not by preference: in that geometry the linker reports 'region ITEXT overflowed by 55 bytes' for sh, which is the only binary that does not fit, and the whole tree otherwise links. Revised 2026-12-10 (core-log entry 7): the region was raised from 1 MB and the pool from 16 slots to 32 on the evidence that the previous figure of twelve concurrent sleeps leaving ten slots free could not hold against SlotsTotal 16, while ten jobs were in fact failing to exec."

- record_id: FLS-001
  kind: FLASH
  topic_id: FLS
  title: "The app image lives at 0x20000 in a 4 MB factory slot"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "partitions.csv lays out 16 MB of flash with the application in a factory slot of 4 MB starting at offset 0x20000, followed by the data partitions."
  consequence: "esptool write_flash must be pointed at 0x20000 with the image produced by espflash save-image; writing at 0x0 writes over the bootloader and partition table and bricks the boot until the full image is restored. Flash size must be passed as 16mb when saving, because the tool otherwise assumes the default and produces an image that does not cover the part."
  sources:
    - "partitions.csv in this repository"
    - "espflash save-image --chip esp32s3 --flash-size 16mb -T partitions.csv"
  verification: "Exercised repeatedly on this bench on 2026-12-09: images written at 0x20000 boot and report 'Hash of data verified'. The board has been reflashed through this path more than twenty times in this session with no partition damage."

- record_id: FLS-002
  kind: FLASH
  topic_id: FLS
  title: "Root is a read-only flash image, littlefs is at /mnt/lfs, and /tmp truncates at 2 MiB"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The VFS mounts an espfs image read-only at root, littlefs at /mnt/lfs, ramfs at /tmp, /run and /mnt, procfs and sysfs, and devfs, with the FAT32 card at /mnt/sd when one is fitted. A stream written to a /tmp file stops at exactly 2097152 bytes."
  consequence: "A test that writes a large file to /tmp silently measures the ramfs ceiling rather than the storage path, which is a false negative waiting to happen: the write stops early, the hash still matches because the bytes written were correct, and only the size reveals the truncation. Bulk test output belongs on the card, and a size check belongs beside every digest check."
  sources:
    - "Measurement on this bench 2026-12-09: `sdbench /mnt/sd/blk64k.bin 4096 100 stream > /tmp/hundred.bin` produced exactly 2097152 bytes"
    - "boot log: 'VFS: mounted devfs, espfs (/), littlefs (/mnt/lfs), ramfs (/tmp, /run, /mnt), procfs, sysfs'"
  verification: "Confirmed by measurement, not by reading the mount table: a 100-copy stream that should have produced 6553600 bytes produced exactly 2097152 and hashed correctly for the 32 copies it contained, which matched an independently computed hash of 32 copies."

- record_id: FLS-003
  kind: FLASH
  topic_id: FLS
  title: "The 24 KB NVS partition is six 4 KB sectors, divided by hand, with one record per sector"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "partitions.csv gives the `nvs` partition 0x6000 bytes at 0x9000, which is six 4096-byte sectors running to 0xf000 where the `otadata` partition begins. No NVS library is used: each record owns one whole sector and is identified by a four-byte magic at its first byte. Sector 0 at 0x9000 holds the Wi-Fi SSID and password behind `EWC1`; sector 1 at 0xa000 the SSH host key seed behind `ESHK`; sector 2 at 0xb000 the Reticulum private identity behind `ERNS`; sector 3 at 0xc000 the Reticulum allow list behind `ERAL`; and sector 4 at 0xd000 the announced Reticulum peer keys behind `ERPK`. Sector 5 at 0xe000 is erased and unclaimed."
  consequence: "The division is hand-drawn and nothing enforces it, so this record is the map: a new persistent record takes a free sector at the next 0x1000 boundary rather than growing an existing one. Every writer erases its whole 4096-byte sector before writing, so a record must fit in one sector including its header and checksum; the largest today is `ERPK` at 1292 bytes for its full 16 peers, which means the array can hold at most 51 entries before the write runs past the sector, and nothing checks that. `ERAL` reaches only 332 bytes at its 16-entry maximum. Exactly one sector is free, so the next record exhausts the partition: a seventh needs a larger `nvs` entry in partitions.csv or a different home. Losing these sectors loses more than settings -- the identity in sector 2 is what makes this node's destination and delivery addresses stable, so erasing or overwriting it changes every address a client has stored, and TOL-005 is the other reason a full flash dump stays out of version control."
  sources:
    - "partitions.csv: `nvs, data, nvs, 0x9000, 0x6000`"
    - "kernel/src/prelude.rs: layout::NVS_OFFSET 0x0000_9000, layout::NVS_SIZE 0x0000_6000, layout::OTADATA_OFFSET 0x0000_F000"
    - "kernel/src/drivers/wifi_store.rs: OFFSET, MAGIC b\"EWC1\""
    - "kernel/src/drivers/ssh/host_key_store.rs: OFFSET, MAGIC b\"ESHK\""
    - "kernel/src/drivers/rns/mod.rs: ID_OFFSET, ID_MAGIC b\"ERNS\""
    - "kernel/src/drivers/rns/allow.rs: ALLOW_OFFSET, MAGIC b\"ERAL\""
    - "kernel/src/drivers/rns/transport.rs: PEERS_OFFSET, PEERS_MAGIC b\"ERPK\""
  verification: "Read off the board on 2026-12-12 (core-log entry 83): `espflash read-flash 0x9000 0x6000` returned 24576 bytes, and the first four bytes of each 4096-byte sector read `EWC1`, `ESHK`, `ERNS`, `ERAL`, `ERPK`, with sector 5 entirely 0xff. Only the magics were inspected, never the record bodies, because four of the five hold secrets. The five consumers above were then checked against the dump, each offset matching the constant it is declared with."

- record_id: DEV-001
  kind: DEVICE
  topic_id: DEV
  title: "The ST7789 panel cannot be probed: the module brings out no read line"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "The 1.47 inch module's 12-pin connector carries SCL, SDA, CS, D/C and RES and no SDO or MISO, and Waveshare's ESP-IDF example configures the panel's bus with MISO unassigned. This kernel drives SDA on GPIO 45 as SPI3 MOSI only."
  consequence: "As wired and driven, nothing on the glass can be read back: not an identity, not GRAM and not a status register. A panel fault and a wiring or initialisation fault are indistinguishable to software, so the only test is to drive the panel and look, and every display acceptance in this project has been the operator's eye. The kernel's own model of the screen is the only readable record of what was drawn, which is why `ble panel` dumps the panel terminal's text ring (core-log entry 73)."
  sources:
    - "Waveshare ESP32-S3-LCD-1.47B schematic diagram, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B_schematic_diagram.pdf, sha256 43738d1480ef9c983bca3e7f1f7ad852c288a1bd00f1621f9ac3e6974e7539fd: the LCD1 connector pinout"
    - "Waveshare ESP32-S3-LCD-1.47B-Demo.zip, files.waveshare.com/wiki/ESP32-S3-LCD-1.47B/ESP32-S3-LCD-1.47B-Demo.zip, sha256 9e375aeb82e4ad56212cbbfbf6a8dc7ddb1183469d9904b2d09c7ba070699e08: ESP-IDF main/LCD_Driver/ST7789.h EXAMPLE_PIN_NUM_MISO -1"
    - "kernel/src/drivers/st7789.rs: the SPI3 bus built with SCLK and MOSI only"
  verification: "Confirmed by construction on this board: the panel has been brought up and accepted only by sight (core-log entries 60, 61, 62 and 67). Revised 2026-12-12 (core-log entry 75): this record described the Nano carrier's SSD1351 OLED, which left with the carrier at entry 54; its driver, kernel/src/drivers/panel.rs, is still declared in kernel/src/drivers/mod.rs and has no caller. Revised 2026-12-12 (core-log entry 79): the dead kernel/src/drivers/panel.rs and its module declaration in kernel/src/drivers/mod.rs were removed, since the carrier it served left at entry 54."

- record_id: DEV-002
  kind: DEVICE
  topic_id: DEV
  title: "The card is SDHC with 249999360 sectors, and a read takes a sector number"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The fitted card reports itself high-capacity with 249999360 sectors of 512 bytes, which is 122070 MiB, derived from its CSD at boot. On an SDHC or SDXC card CMD17 and CMD18 take a sector number as their argument rather than a byte address; on an SDSC card they take a byte address."
  consequence: "kernel/src/drivers/sd.rs keeps the addressing mode as state from enumeration rather than re-deriving it per call, because the failure is invisible on LBA 0 -- address zero is zero in both modes -- and only appears on a later read. Capacity comes from the CSD rather than the OCR, and a card that will not surrender its CSD reports zero sectors, which is the safer failure: a filesystem that trusted a wrong capacity would mount a truncated volume."
  sources:
    - "SD Physical Layer Simplified Specification: CMD17 READ_SINGLE_BLOCK argument is a byte address on SDSC and a sector number on SDHC/SDXC"
    - "kernel/src/drivers/sd.rs: address() applying the geometry's high_capacity flag, and the CSD parse in read_reg_block"
    - "Measurement on this bench 2026-12-09: '[sd] card ready: SDHC/SDXC, 249999360 sectors of 512 B (122070 MiB)'"
  verification: "Confirmed on this board: the boot line's capacity agrees with the figure the host reported for the same card with df before it was moved, which is an independent measurement rather than the driver agreeing with itself."

- record_id: DEV-003
  kind: DEVICE
  topic_id: DEV
  title: "A CSD data token can arrive inside the eight slack bytes after the command"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "In SPI mode every command is followed by eight clock bytes before the response, and a register read's start token and data can begin inside that window rather than after it."
  consequence: "A parser that reads a fixed reply window and then searches afterwards for a start token has already consumed and discarded the token, which presents as R1 being correct while the data never appears. kernel/src/drivers/sd.rs reads one generous 40-byte window and scans it positionally for R1, then the token, then the data. The same shape is required for any future register read on this card, including CMD9 for the CSD and CMD10 for the CID."
  sources:
    - "SD Physical Layer Simplified Specification: SPI mode command frame, NCR and the response/start-token timing"
    - "kernel/src/drivers/sd.rs: read_reg_block and its positional scan of a single window"
  verification: "Found and fixed on this bench: CMD9 answered R1=0 with the token never located until the parser was changed to one window with a positional scan, after which the CSD decoded and the capacity matched the host's independent figure (DEV-002)."

- record_id: DEV-004
  kind: DEVICE
  topic_id: DEV
  title: "SPI mode leaves CRC off, so a lost transfer is only visible as a missing start token"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "Cards enter and remain in SPI mode with CRC checking disabled by default, so a transfer that is corrupted on the wire is not detected by the protocol. What is detectable is a transfer that never produced a valid start token."
  consequence: "The only defence available at the driver level is to notice the absence of the token and ask again, so kernel/src/drivers/sd.rs retries a sector read three times; that took the error rate from intermittent to repeatable on this bench. This is an implementation choice, not a standard limit, and it does not make reads safe against silent corruption: integrity has to be checked above the driver, which is why the test tools hash every byte they read rather than counting bytes."
  sources:
    - "SD Physical Layer Simplified Specification: SPI mode CMD59 CRC_ON_OFF and the default with CRC disabled"
    - "kernel/src/drivers/sd.rs: the three-attempt loop in read_block"
  verification: "Observed on this bench: before the retry loop, a 64 KiB read in small chunks failed somewhere past 40 KiB on most runs and completed on some, at a different offset each time, while a single-sector read always succeeded. The retry loop made the behaviour repeatable. A later and unrelated fault produced a similar symptom, so the lesson is that this symptom alone does not identify the cause."

- record_id: DEV-005
  kind: DEVICE
  topic_id: DEV
  title: "The volume is FAT32 with type 0x0c, 32768-byte clusters and the label TINYNODE"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The card's MBR carries the 0x55aa signature and one FAT32 partition of type 0x0c starting at LBA 2048. Its BPB declares 512-byte sectors and 64 sectors per cluster, so 32768 bytes per cluster, 3905252 clusters, and the volume label TINYNODE."
  consequence: "kernel/src/fs/fat32.rs discovers the partition from the MBR rather than assuming LBA 2048, and takes sector size, cluster size, reserved sectors, FAT count and root cluster from the BPB, so a reformatted card with different geometry still mounts. The volume is mounted read-only and write_at returns NotSupported deliberately: FAT has no journal, the card holds the operator's data, and there is no failed-write case that leaves the volume trustworthy."
  sources:
    - "Microsoft FAT32 file system specification: partition type 0x0c, BPB field offsets and cluster arithmetic"
    - "kernel/src/fs/fat32.rs: the MBR scan, the BPB parse and write_at returning NotSupported"
    - "Measurement on this bench 2026-12-09: '[fat32] volume at LBA 2048, 512 B/sector x 64 = 32768 B/cluster, 3905252 clusters, label \"TINYNODE\", type FAT32'"
  verification: "Confirmed on this board: the mount line above, `ls /mnt/sd` listing the expected four entries, and sha256 of three files matching the digests recorded on the host before the card was fitted. The volume label and geometry also agree with what the host reported for the same card with blkid and df."

- record_id: FS-001
  kind: PROTOCOL
  topic_id: FS
  title: "FAT32 cluster and FAT arithmetic comes from the BPB"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The FAT32 BPB gives bytes per sector, sectors per cluster, reserved sector count, number of FATs, sectors per FAT, root cluster and the total sector count. A cluster number maps to a data offset as (cluster - 2) times sectors-per-cluster, added to the first data sector, which is the reserved run plus the FATs plus the root directory run."
  consequence: "Every one of those values is read at mount time rather than assumed, because a card formatted elsewhere will differ. Clusters are numbered from 2, so 0 and 1 are reserved and are not data, which is the classic off-by-two in this filesystem. The kernel keeps the computed first-data-sector as state so the arithmetic is done once."
  sources:
    - "Microsoft FAT32 file system specification, sections on the BPB and on FAT32 cluster numbering"
    - "kernel/src/fs/fat32.rs: Fat32Inner's BPB fields and the cluster-to-offset computation"
  verification: "Not yet independently confirmed on this project's hardware beyond the volume mounting and reading correctly, which is a coarse check: a wrong first-data-sector would be caught, a subtle error in a rarely used path would not. It is SOURCED rather than VERIFIED because no test has compared a computed offset against a known-good free-cluster map. Revised 2026-12-10 (core-log entry 22): the comparison this record was waiting for was made against an independent implementation's figures rather than against a free-cluster map. fsck.fat on this card reports the data area starting at byte 31293440, which is LBA 61120, and the kernel computes 64 reserved sectors plus two FATs of 30528 sectors as 61120; fsck reports 3905252 data clusters and the kernel computes (249997293 - 64 - 61056)/64 as 3905252. Two values derived by different code from the same BPB agree exactly, so the first-data-sector arithmetic and the cluster count are confirmed rather than merely plausible. What remains unproven is a cluster offset deep inside the data region, which the read and write paths exercise continuously but never compare against a reference number; the fragmentation test in FS-003 does at least show the walk landing on the right clusters across discontinuities."

- record_id: FS-002
  kind: PROTOCOL
  topic_id: FS
  title: "A long filename is 13 UCS-2 code units per entry, stored in reverse order"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "Long filenames are stored in entries that each carry 13 UCS-2 code units, split across three fields of 5, 6 and 2 characters. The entries carry a sequence number and are stored in reverse order immediately before the 8.3 entry they belong to, and a sequence number with the top bit set marks the last fragment."
  consequence: "Reading them in file order gives the name backwards, which is the mistake to avoid: kernel/src/fs/fat32.rs collects the fragments and assembles them in reverse. A name that fits 8.3 is stored only in the short entry, whose case is carried in a flag byte rather than in the characters, so the short name must be rendered honouring that flag or a file appears in the wrong case."
  sources:
    - "Microsoft FAT32 file system specification, section on long filename entries and their ordering"
    - "kernel/src/fs/fat32.rs: the LFN assembly and the 8.3 rendering that honours the NT lowercase bits"
  verification: "Confirmed on this bench: the card's `telemetry` directory and `sample.csv` file are long-form names and both resolve and read correctly, with sha256 matching the host digest. A mis-ordered or mis-cased assembly would have failed to open the path at all."

- record_id: FS-003
  kind: PROTOCOL
  topic_id: FS
  title: "A FAT entry's next cluster is the low 28 bits, and 0x0FFFFFF8 ends the chain"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "Each FAT entry is 32 bits but only the low 28 carry the next cluster; the top four bits are reserved and must be masked off. A chain ends at any value at or above 0x0FFFFFF8, and 0x0FFFFFF7 marks a bad cluster rather than a link."
  consequence: "Failing to mask yields cluster numbers in the billions, which read as an out-of-range offset or as an apparently endless chain. kernel/src/fs/fat32.rs masks to 28 bits and treats the reserved range as end-of-chain, and walks with a bound so a loop in a corrupt FAT terminates instead of hanging the kernel."
  sources:
    - "Microsoft FAT32 file system specification, section on FAT entry values and end-of-chain markers"
    - "kernel/src/fs/fat32.rs: the 28-bit mask and the chain walk"
  verification: "SOURCED only: the card's files are contiguous enough that a multi-cluster walk has been exercised on the 64 KiB file but not on a deliberately fragmented one, so a mis-mask that happened to work on this card would not have been caught. A fragmentation test is the confirmation this record is waiting for. Revised 2026-12-10 (core-log entry 22): a deliberately fragmented file was written and read back. Twenty single-cluster files were created, every other one deleted to leave ten isolated free clusters, and a ten-cluster file written into those holes; reading it back on the board produced a digest identical to the bytes written, 732a5a5299eaf01699ec6bd2f8653cde9b0a41d26e1b22ee8bd6fc9e028b978a, which can only happen if the walk followed the chain across every discontinuity. The record is VERIFIED for this volume and this masking; it does not prove behaviour against a deliberately corrupt FAT, which the bound-on-walk test covers separately in the host suite."

- record_id: SSH-001
  kind: PROTOCOL
  topic_id: SSH
  title: "SSH channels are window-controlled and a sender must stop at zero"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "An SSH channel is opened with an initial window size in bytes. The sender may transmit up to that window and must stop when it reaches zero, resuming only when a CHANNEL_WINDOW_ADJUST message adds to it."
  consequence: "A server that produces bulk output has to account for the window and for window adjusts, or it will transmit past what the peer will accept and stall. kernel/src/drivers/ssh/mod.rs tracks send_window, subtracts what it sends and adds what a WINDOW_ADJUST grants, and caps a single packet at the peer's maximum packet size minus framing. This is a contract the peer enforces, so the failure mode of getting it wrong is a silent stall rather than an error."
  sources:
    - "RFC 4254, section 5.2: channel window adjustment and the initial window"
    - "kernel/src/drivers/ssh/mod.rs: pump_shell_output and the SSH_MSG_CHANNEL_WINDOW_ADJUST handler"
  verification: "Confirmed on hardware on 2026-12-10. The initial window is 64 KiB, so a 4 MiB transfer necessarily exhausts it 64 times and can only complete if every CHANNEL_WINDOW_ADJUST is honoured: one such transfer completed byte-exact with `/proc/net/diag` reporting adj=60 and adj_bytes=6132021 across the session and win_stall=0, the counter that increments when the pump stops because the window reached zero. Three earlier 1 MiB transfers behaved the same way. Revised 2026-12-10 (core-log entry 13): the stall this record declined to blame was attributed separately to esp-wifi's lock (API-003) and then to the scheduler (API-005), and both were fixed; with the window now exercised deliberately, the mechanism this record describes is confirmed rather than merely implemented."

- record_id: SSH-002
  kind: PROTOCOL
  topic_id: SSH
  title: "ONLCR belongs to a terminal, and applying it to channel data corrupts binaries"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "ONLCR is a termios output flag that maps a newline to carriage-return plus newline as data leaves a terminal. It is a property of a terminal device, not of the SSH connection protocol, which transports opaque bytes on a channel."
  consequence: "The session console applied ONLCR to everything written to it, including a file being streamed to the client, so every 0x0a arrived as 0x0d 0x0a and a binary transfer was corrupted while text looked perfect. The kernel now exposes TC_RAW, an ioctl on the session console that turns output post-processing off for a caller emitting bytes and back on afterwards; the terminal behaviour is unchanged for shells. Any future program that writes binary to a session must set it, and a receiver must verify a digest rather than eyeball the data."
  sources:
    - "POSIX termios: ONLCR in c_oflag"
    - "kernel/src/session.rs: the raw flag, the onlcr_chunks bypass in write, and the TC_RAW ioctl on SessionConsole"
    - "userland/libc/src/lib.rs: set_raw and TC_RAW 0x7001"
  verification: "Confirmed by measurement on this bench: a 64 KiB file with a byte pattern arrived with an extra 0x0d before every 0x0a, and the pattern could not be located in the received stream at all. After TC_RAW the same transfer hashed to 4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2, matching the host."

- record_id: SSH-003
  kind: PROTOCOL
  topic_id: SSH
  title: "AES-GCM in SSH keeps the length in the clear and advances its own nonce counter"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "RFC 5647 defines aes128-gcm@openssh.com and aes256-gcm@openssh.com for SSH. The 12-octet nonce is a 4-octet fixed field followed by an 8-octet invocation counter that advances once per encrypted packet. The 4-octet packet length is sent in the clear and is the additional authenticated data; the plaintext under the tag is padding_length, payload and padding, and the tag is the full 16 octets. AES has a 16-octet block, so padding must align to 16 rather than the 8 an unencrypted SSH packet requires. OpenSSH's own implementation passes the length as AAD without encrypting it (cipher_crypt copies the aadlen bytes straight through) and increments the counter before use. The counter is NOT the SSH packet sequence number: RFC 4253 sequence numbers continue across NEWKEYS and are consumed by the plaintext version and key-exchange packets, whereas this counter starts at NEWKEYS and counts only encrypted packets."
  consequence: "kernel/src/drivers/ssh/crypt.rs implements both AES variants behind the same three operations the transport already used, so the transport is unchanged apart from asking the cipher for its block size, key length and IV length. The distinction between the two nonce rules is what the transport has to carry explicitly: userland/libc-style sequence numbers feed chacha20-poly1305, while AES-GCM is fed a separate per-direction counter that resets at NEWKEYS and increments only for encrypted packets (crypt::uses_seq_nonce decides which). Getting that wrong is invisible on the first packet and fatal on the second, which is exactly how it first failed here. Because the length is cleartext, open_length returns it unmodified for AES-GCM, while chacha20-poly1305 decrypts it with its K_1 stream."
  sources:
    - "RFC 5647 sections 7.1 to 7.3: the nonce fixed field and invocation counter, the cleartext packet length as AAD, the 16-octet tag, and the 16-octet block alignment"
    - "OpenSSH cipher.c: cipher_crypt passing aadlen bytes through unencrypted and using EVP_CTRL_GCM_IV_GEN before each packet"
    - "russh src/cipher/gcm.rs: NonceSequence::advance returning the current nonce then incrementing, and decrypt_packet_length returning the length unmodified"
    - "kernel/src/drivers/ssh/crypt.rs: Cipher::new, gcm_nonce, aes_seal, aes_open, CIPHER_LIST and uses_seq_nonce"
    - "kernel/src/drivers/ssh/mod.rs: cipher_in_name/cipher_out_name, cipher_in_count/cipher_out_count, and the KDF letters A and B for the IVs"
    - "Measurement on this bench 2026-12-10 (core-log entry 11)"
  verification: "Confirmed by interoperability on hardware against OpenSSH 10.2p1 as the client, which is the definition of correct here. Before the counter rule was fixed, both AES variants completed key exchange and then closed the connection when the first encrypted packet failed to authenticate; after it, `ssh -c aes128-gcm@openssh.com` and `ssh -c aes256-gcm@openssh.com` each returned CIPHER_OK, and chacha20-poly1305 still did, so the change did not regress the existing cipher. A 1 MiB transfer from the card over each AES variant hashed to cc2cffa7208256c3d2e7fc44bc928e2b18c4390920e90bf087c97fcc4bec1f23, the recorded 16-copy digest of the test block, which exercises many encrypted packets in both directions rather than a single packet. tools/tests/ssh_proto_tests.py pins the parts that are pure logic: the negotiation preference order and the counter rule, including carry within the 8-octet field."

- record_id: SSH-004
  kind: PROTOCOL
  topic_id: SSH
  title: "SFTP v3 framing, st_mode type bits, and the EOF-then-close handshake"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "SFTP version 3 (draft-ietf-secsh-filexfer-02) frames every packet as a uint32 length followed by that many bytes, whose first is the packet type and, for every type except INIT and VERSION, a uint32 request id that the response must echo. ATTR_PERMISSIONS carries a complete POSIX st_mode, in which the file-type bits S_IFDIR 0o040000, S_IFREG 0o100000, S_IFLNK 0o120000 and S_IFCHR 0o020000 sit above the permission bits; a client tests S_ISDIR to decide whether a path is a directory to be listed or a file to be fetched. READ carries an absolute 64-bit offset rather than a sequential position. In the SSH transport, a session that is not an interactive shell ends when the client sends CHANNEL_EOF; RFC 4254 section 5.3 has the receiving side send its own EOF once it has finished sending, and the client waits for the server to close the channel before it exits."
  consequence: "kernel/src/drivers/ssh/sftp.rs serves the subsystem from the net task rather than from a spawned process, because the shell path needs a terminal and a slot while SFTP needs random-access reads. Two of these facts were bugs before they were records. Attrs built from this kernel's StatMeta carried permission bits only, because the VFS keeps the file type in a separate kind field, so every directory looked like a regular file and a client listed the path itself instead of its contents; posix_mode now composes st_mode from kind and mode. And the transport ignored CHANNEL_EOF, so an SFTP client hung at quit until it timed out; the channel is now closed once the client's EOF has been answered and the queued replies have drained. Any future stat-like output for an external client has to combine kind with mode, and any subsystem served on a channel needs an end-of-session path that does not depend on a process exiting."
  sources:
    - "draft-ietf-secsh-filexfer-02 (SFTP version 3): packet framing, the request id, ATTR_PERMISSIONS, and READ's offset"
    - "RFC 4254 section 5.3: SSH_MSG_CHANNEL_EOF and the close handshake"
    - "OpenSSH sftp client, version 10.2p1, as the interoperating implementation"
    - "kernel/src/drivers/ssh/sftp.rs: posix_mode, handle_packet, on_data"
    - "kernel/src/drivers/ssh/mod.rs: the SSH_MSG_CHANNEL_EOF branch and the sftp_eof close path"
    - "Measurement on this bench 2026-12-10 (core-log entry 13)"
  verification: "Confirmed by interoperability on hardware. With the bare-permission attrs, `ls -l /mnt/sd` printed `/mnt/sd` itself rather than its four entries, which is the client reporting the stat result for a path it did not recognise as a directory; after composing st_mode the same command listed TNPROBE.TXT at 28 bytes, blk64k.bin at 65536, and the logs and telemetry directories with a leading d. With CHANNEL_EOF ignored, `sftp` reached `quit` and then hung until the 30-second timeout killed it; after the close path was added the same session exits with status 0. Directory listing, a 65536-byte binary download hashing to 4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2, a 28-byte text download, and an upload refused with Permission denied were all exercised in that state."

- record_id: SSH-005
  kind: PROTOCOL
  topic_id: SSH
  title: "Algorithm negotiation follows the client's preference, and MAC lists must not be empty"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "RFC 4253 section 7.1 states that the algorithm to use is the first algorithm on the CLIENT's name-list that is also on the server's. The server's own ordering therefore decides nothing when the client offers several that overlap. Separately, a name-list field may be empty only where the specification says so: for ciphers that are AEAD the MAC algorithm is unused, but implementations are entitled to validate the field, and some reject a peer that sends an empty MAC name-list with an error such as 'no acceptable macs'."
  consequence: "kernel/src/drivers/ssh/mod.rs had both mistakes, and each was invisible against OpenSSH and paramiko, which is why the server appeared to interop. Selection scanned the server's list and asked whether the client had each name, so a client whose first choice was aes256-gcm@openssh.com was answered with aes128-gcm@openssh.com; a PuTTY-derived client, which is what FileZilla uses for SSH, treats that as a protocol violation and closes the connection. The fix iterates the client's list outer and the server's inner. The MAC field was advertised empty, which paramiko rejected outright before any key exchange. Any future negotiation code here must take the ordering rule from the client's message, and any name-list field must carry at least one name even when the negotiated mode cannot use it. tools/tests/ssh_proto_tests.py pins the selection order against both a FileZilla-style and a paramiko-style client list."
  sources:
    - "RFC 4253 section 7.1: the algorithm is the first on the client's list that the server also supports"
    - "RFC 4253 section 7: name-list fields, and which may be empty"
    - "paramiko 5.0.0: IncompatiblePeer 'no acceptable macs' against an empty MAC list"
    - "kernel/src/drivers/ssh/mod.rs: negotiate() and the KEXINIT it sends"
    - "kernel/src/drivers/ssh/crypt.rs: CIPHER_LIST and MAC_LIST"
    - "Measurement on this bench 2026-12-10 (core-log entry 14)"
  verification: "Confirmed on hardware by removal and restoration. With the empty MAC list, paramiko refused the connection before key exchange with 'Incompatible ssh server (no acceptable macs)' while OpenSSH connected normally, so the defect was real but masked by the client used for testing. With server-preference selection, paramiko constrained to a FileZilla-style list negotiated aes128-gcm@openssh.com, which is not the first name it offered; after the ordering fix the same constrained client negotiated aes256-gcm@openssh.com, its own first choice, and completed authentication, SFTP listing and a 65536-byte read hashing to 4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2. The operator then connected FileZilla itself, which had previously failed at 'Could not read from socket' after host-key verification, and reported it working, including browsing and downloading a file."

- record_id: API-010
  kind: EXTERNAL
  topic_id: API
  title: "A reassembly buffer must hold a whole packet, or the connection deadlocks"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "An SSH implementation cannot act on a partial packet: RFC 4253 section 6 frames each packet with a length followed by that many bytes, and the payload is only meaningful once all of it has arrived. A receiver that buffers inbound bytes therefore has to be able to hold its peer's largest legal packet, and MAX_PACKET bounds that at 35000 bytes of payload. If the buffer limit is smaller, the receiver stops reading once full while still waiting for the rest of a packet that can never arrive, and the TCP receive window then closes permanently."
  consequence: "kernel/src/drivers/ssh/mod.rs had MAX_RX_BUFFER_SIZE at 8192, which silently capped the server at 8 KiB inbound packets. Every earlier feature fitted under that -- shell input, channel requests, key exchange -- so it never showed, but an SFTP WRITE carrying 32 KiB deadlocked the session: read_all refused to read more once the buffer was full, next_packet consumed nothing until the packet completed, and the TCP socket sat with a full receive queue while the listener stayed occupied, so every later connection was refused. The limit is now derived from MAX_PACKET plus its length field and tag with headroom rather than picked by feel, and this is the general rule for any buffered protocol reader in this kernel: the buffer bound must be computed from the maximum message, not from what current traffic happens to need."
  sources:
    - "RFC 4253 section 6: binary packet framing, the packet_length field and the MAX_PACKET bound"
    - "kernel/src/drivers/ssh/mod.rs: MAX_RX_BUFFER_SIZE, read_all and next_packet"
    - "kernel/src/drivers/ssh/sftp.rs: SSH_FXP_WRITE, whose data a client sends as one packet"
    - "Measurement on this bench 2026-12-10 (core-log entry 15)"
  verification: "Confirmed on hardware by cause and cure. With the 8192 limit, an SFTP upload of 32768 bytes hung: after the attempt /proc/net/diag reported tcp=4 with recvq=4096, the TCP receive buffer full and the state machine no longer draining it, and subsequent connections were refused until the board was reset. A 4096-byte upload in the same build succeeded, which is the boundary the limit predicts. After the limit was raised to roughly 39 KiB, uploads of 32768 and 200000 bytes both completed and reported their full size, and the 200000-byte file hashed on the board to ec0ebf98b6f2954bf0f7b839402b1ba245996c39d18e155414e91a2b4353c157, the hash of the bytes sent."

- record_id: FS-004
  kind: PROTOCOL
  topic_id: FS
  title: "FAT write order is its only crash safety: publish the directory entry last"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "FAT32 keeps no journal and no checksums, so a volume interrupted mid-write is inconsistent until something repairs it. The order in which the structures are touched decides what that inconsistency is. If a directory entry becomes visible before the clusters it names are marked allocated, the entry points into free space and a later allocation can hand the same cluster to another file, producing a cross-link. If the clusters and their data are written first and the directory entry last, an interruption leaves allocated clusters that no entry names, which fsck.fat reclaims as lost space."
  consequence: "kernel/src/fs/fat32.rs writes in the second order. alloc_cluster marks the new cluster end-of-chain and then links it, all before its data is written; the data is written next; and the directory entry that makes the file exist is written last, after the long-name fragments but as the final reachable step. The secondary FAT copies are written before the primary so the authoritative copy is never the one caught mid-update. The consequence for a caller is that a failed upload may leave orphaned clusters, and that REMOVE, TRUNCATE and overwrite are separate risks because freeing a chain before the entry is updated would invert the safe order."
  sources:
    - "Microsoft FAT32 file system specification: the FAT, the directory entry's first-cluster and size fields, and the absence of journalling"
    - "kernel/src/fs/fat32.rs: alloc_cluster, write_cluster, create and lock_held_flush_entry"
    - "core-log entry 15"
  verification: "SOURCED, not VERIFIED: the ordering is implemented as stated, but it has not been tested against a power interruption, so the claim that an interruption leaves orphans rather than a cross-link is an argument from the structure of FAT and not a measurement. The confirmation this record is waiting for is a deliberate power-cut test -- write a file, cut power mid-write, then run fsck.fat on the card and check that it reports lost clusters and no cross-links. Revised 2026-12-10 (core-log entry 16): a stronger check than expected was made available and passed. After the operator mounted the card on a PC, `fsck.fat -n -v` on the volume reported 12 files and 17 clusters in use, with no cross-links, no invalid chains and no unused clusters, and the cluster count matched the size accounting exactly: 14 clusters for the nine files, including the 200000-byte upload spanning seven, plus 3 for the root, telemetry and logs directories. That confirms the structures this record describes are consistent after ordinary writes, which is a necessary condition, but it is not the interruption test, so the ordering claim itself remains unverified. Revised 2026-12-10 (core-log entry 22): confirmed by an actual power cut. A 40 MiB upload was cut off by unplugging USB power mid-transfer, and fsck on the resulting card reported the file's size as 3047424 bytes, exactly 93 clusters, with a chain one cluster longer, and truncated it; it reported no cross-link, no invalid chain, no duplicate entry and no unused clusters. The 94th cluster was allocated and written but never named by the size field, which is precisely the failure this order predicts: an interruption costs one unreferenced cluster that a checker reclaims, rather than an entry pointing at free space that a later allocation would cross-link. All 3047424 bytes read back byte-for-byte as the pattern sent."

- record_id: FS-005
  kind: PROTOCOL
  topic_id: FS
  title: "The FAT32 clean-shutdown flag is bit 31 of the cluster-1 FAT entry"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "FAT32 keeps two volume-state flags in the FAT entry for cluster 1, which is otherwise reserved: bit 31 is the clean-shutdown flag and bit 30 the hard-error flag. A set clean-shutdown bit means the volume was unmounted or otherwise left in a known-good state; a cleared one means a checker should verify the structures before trusting them. Linux's vfat driver clears the bit when it mounts a volume read-write and restores it on unmount, so a volume that is mounted at the moment of inspection necessarily reads as dirty."
  consequence: "kernel/src/fs/fat32.rs maintains the flag, and the granularity is the file rather than the write. `mark_dirty` clears the clean bit before the first structural change and keeps it cleared across every chunk, and `mark_clean` restores it only when the last fd referring to the file is closed, through the `Inode::on_close` hook that `vfs::close` calls when no other fd shares the inode by Arc identity. Marking clean per chunk would be wrong even though each chunk leaves the volume consistent: a client uploading a large file makes many writes, and an interruption between two of them would leave a truncated file on a volume declaring itself clean, which is the silent loss the flag exists to prevent. Fat32's `sync` is still a no-op and the boot sequence prints the state found at mount, so a dirty card is visible instead of silent. The practical corollary remains: a flag read from a mounted card proves nothing, because Linux clears it on an rw mount, so fsck must be pointed at an unmounted volume before its verdict means anything."
  sources:
    - "Microsoft FAT32 file system specification: FAT entry 1 as reserved, and the clean-shutdown and hard-error flags in it"
    - "fsck.fat 4.2 as installed on this bench: its report of a dirty bit and its automatic removal of it"
    - "Linux fs/fat/misc.c: fat_set_state, called from fat_fill_super on an rw mount and from fat_put_super on unmount"
    - "kernel/src/fs/fat32.rs: set_fat_entry preserving the top four bits of every entry it writes"
    - "Measurement on this bench 2026-12-10 (core-log entry 16)"
  verification: "Confirmed on hardware and then attributed with care. After the operator mounted the card read-write and ran `fsck.fat -n -v` on it, fsck reported 'Dirty bit is set. Fs was not properly unmounted' and removed the bit in its working copy only, since -n makes no changes. Because the volume was mounted at the time, the flag is explained by Linux's own rw mount rather than by the board, and this bench cannot tell the two apart while it is mounted: the disambiguating step is to unmount and repeat the check, which was not done. What is independently established from the code is that this kernel never writes the flag, so the gap described in consequence exists regardless of what set the bit in this particular observation. Revised 2026-12-10 (core-log entry 17): the gap is closed and both directions were then measured on hardware. A card found DIRTY at mount read clean after a completed upload and close, and a card found clean read DIRTY after an upload was cut off by a board reset partway through, with the partial file left at its truncated length. That is the whole mechanism demonstrated: the mark precedes the write, and only a successful close clears it. Revised 2026-12-10 (core-log entry 20): the clean-mark path itself was re-verified after the Arc::ptr_eq defect was found in the same helper, because a guard that could not see a second descriptor would have marked the volume clean with a file still open. Two readings from the boot log discriminate: with a write handle closed but a second read handle still open the volume came back DIRTY, and with both handles closed it came back clean, so the mark waits for the last descriptor rather than for the first close."
- record_id: FS-008
  kind: PROTOCOL
  topic_id: FS
  title: "BPB_FSInfo is relative to the volume start, not to the FAT"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "The BPB field at offset 48 names the sector holding the FSInfo structure, and that number counts from the first sector of the volume, the same origin as the reserved-sector count and the FAT locations. Adding it to the FAT LBA rather than the partition LBA lands inside FAT1, where the bytes are FAT entries and carry neither the lead signature 0x41615252 nor the structure signature 0x61417272."
  consequence: "kernel/src/fs/fat32.rs computed the FSInfo sector as fat_lba plus the BPB value, which is 64 sectors past the correct place on this card because the volume reserves 64 sectors before its first FAT. The signature check then rejected the sector and returned early, so every FSInfo update was a silent no-op while the code looked correct and the function had no error path to notice. Geometry now carries volume_lba separately from fat_lba, and the distinction is stated where it is used. The general lesson, which applies to every BPB field: an offset in the BPB is measured from the start of the volume unless the specification says otherwise, and mixing it with a FAT or data offset happens to look plausible because both are sector numbers."
  sources:
    - "Microsoft FAT32 file system specification: the BPB_FSInfo field and the reserved-sector region it indexes"
    - "fsck.fat 4.2 on this bench: 'Free cluster summary wrong' reported on every run while the update was a no-op"
    - "kernel/src/fs/fat32.rs: volume_lba and fat_lba in Geometry, and read_fsinfo_free_at used for the mount-time report"
    - "Measurement on this bench 2026-12-10 (core-log entry 19)"
  verification: "Confirmed by the change in fsck's output. With the wrong offset, fsck reported a free-cluster summary error on every single run, including after deletions that should have corrected it, and the kernel's own mount-time report could not exist because the read failed its signature check. With the offset corrected, the kernel reads and prints the on-disk count at mount, that count moved by exactly three when a three-cluster file was created and returned by exactly three when it was deleted, and fsck reported no free-cluster-summary line at all for the first time in this sequence."

- record_id: FS-009
  kind: PROTOCOL
  topic_id: FS
  title: "A FAT file must be unpublished before its chain is freed"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "Deletion touches the same two structures as creation, in the opposite order. The directory entry says the file exists; the FAT entries say which clusters it owns. Unpublishing first means an interruption leaves clusters allocated but unnamed, which a checker reports as lost and reclaims. Freeing first means an interruption leaves an entry naming clusters the FAT calls free, so a later allocation can hand one of them to another file and two names end up sharing data."
  consequence: "kernel/src/fs/fat32.rs unlink marks the short entry and its long-name run free, and only then calls free_chain and credits the count back through fsinfo_freed. The long-name run has to go in the same step: those entries sit immediately before the short one, and a reader that finds orphaned fragments attaches them to whatever file follows, silently renaming it. free_chain reads each FAT entry before clearing it, because clearing destroys the link to the next cluster, and bounds the walk by the cluster count so a corrupt or looping chain terminates. The mirror-image risk means the deletion path cannot simply reuse the creation ordering, and a future TRUNCATE or overwrite will face the same choice because both free an existing chain."
  sources:
    - "Microsoft FAT32 file system specification: directory entries, FAT chains, and the absence of journalling"
    - "fsck.fat 4.2 on this bench: its unused-cluster and duplicate-entry checks"
    - "kernel/src/fs/fat32.rs: FatInode::unlink, free_chain and fsinfo_freed"
    - "Measurement on this bench 2026-12-10 (core-log entry 19)"
  verification: "Confirmed on hardware in both directions. Nine files were deleted over SFTP, including one long-named file whose fragments had to go with it and two that fsck had earlier reported as duplicate entries; fsck then reported nine files and sixteen clusters in use with no unused clusters and no duplicate entries. A three-cluster file created and then deleted moved the on-disk free count down by three and back up by three, and blk64k.bin still hashed to 4b640d85ab3ba30fd02c9fc9db4a8928f416322ad27022ea58a65aaee68a4df2 afterwards, so unrelated data survived the deletions. Removing a directory was refused, and removing a file another descriptor held open was refused, which is a deliberate divergence from POSIX recorded in the same cycle. Revised 2026-12-10 (core-log entry 22): the freeing half is still unproven by interruption. The power-cut test exercised the write path, and its fsck showed no unused clusters, which is consistent with deletions crediting the count correctly, but no deletion was interrupted. What did get confirmed is that the free path and the summary agree under ordinary use: after ten files were deleted their clusters returned to the count exactly, and the accounting balanced against fsck's own figure of 109 clusters in use. Revised 2026-12-10 (core-log entry 27): the freeing half is now proven by an actual interruption, not a staged one. Deleting a 256 MiB file over SFTP (powdel-a.bin, 8192 clusters) drove the node into a reset partway through free_chain. On the card afterwards the entry was gone from the directory, so the unpublish had completed, and fsck.fat -n -v reported `Reclaimed 6714 unused clusters (220004352 bytes)` with no cross-link, no duplicate entry and no chain naming free space. That is the exact shape the protocol predicts: 1478 of the 8192 clusters had been freed before the reset (8192 - 6714, measured, not assumed), and the remaining 6714 were left allocated and unreferenced, which is recoverable by a checker. The arithmetic closes on every axis: 6714 x 32768 bytes is 220004352 exactly; the volume ended at 8301 clusters in use, which is the 109 baseline plus powdel-b.bin's 8192; and the FSInfo summary read 3890237 against fsck's 3896951, the difference being exactly the 6714 that fsinfo_freed never got to credit, which confirms the reset landed inside free_chain before the count was returned. The volume also came back marked DIRTY, which is `FS-012` holding in the crash direction. Had the order been reversed, an entry would have named clusters the FAT already called free and a later allocation could have handed them out twice; instead the only damage was unreferenced space, reclaimed by a read-only check. A second observation from the same check belongs here because this ordering is what makes it harmless: fsck reported `FATs differ but appear to be intact. Using first FAT.`, which is the two allocation-table copies having diverged because each entry is written to them in two separate block operations. set_fat_entry writes the second copy first and the first copy second, and a checker reads the first, so an interruption leaves the copy being read stale -- naming clusters allocated that are no longer referenced -- rather than ahead of the directory. That yields an orphan, which is reclaimable, instead of a cluster the table calls free while an entry still names it. Had the order been the other way round the divergence would point the unsafe way."
- record_id: FS-010
  kind: PROTOCOL
  topic_id: FS
  title: "A directory owns a cluster, and its dot-dot goes to zero when the parent is root"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "A FAT directory is not a special entry type with no storage: its directory entry carries a first-cluster field exactly as a file's does, and the cluster it names holds the directory's own entries. The first two of those entries are literal 11-byte names, dot and dot-dot, both with the directory attribute and a size of zero. Dot names the directory itself; dot-dot names the parent's first cluster, except when the parent is the root, where it must be 0. The root has no entry of its own to point at, and zero is the reserved value meaning exactly that."
  consequence: "kernel/src/fs/fat32.rs create() allocates and zeroes a cluster for a directory, writes its dot entries there, and only then publishes the parent's entry naming it, which is the same publish-last order as a file. Two mistakes are easy here and both were made and caught. Omitting the first-cluster field in the published entry leaves a directory that claims cluster 0, which every lookup rejects, so it appears as a file and anything nested inside it fails; that fault is invisible at the root if only creation is tested, because the entry itself looks fine. And writing the parent's cluster number into a child of the root produces a tree that a checker reports as a cross-link rather than as a naming error, so a wrong dot-dot presents as corruption. `dotdot_target` therefore answers 0 for the root specifically."
  sources:
    - "Microsoft FAT32 file system specification: the directory entry's first-cluster field, and the dot and dot-dot entries with root's parent as zero"
    - "fsck.fat 4.2 on this bench: its cross-link and unused-cluster checks, which are what a wrong dot-dot or an unpublished cluster produce"
    - "kernel/src/fs/fat32.rs: create's directory branch, write_dir_dots and dotdot_target"
    - "Measurement on this bench 2026-12-10 (core-log entry 23)"
  verification: "Confirmed on hardware. Three levels of directory were created and each level listed correctly from its parent, a file written inside the innermost directory read back intact, rmdir refused a directory holding a child and refused one holding a file, and rmdir succeeded on an empty one. The cluster-0 defect was found by exactly that test rather than by reading: root-level mkdir appeared to succeed while nested mkdir failed, and fsck later attributed the two leaked clusters to directories created by that build whose entries named cluster 0, since a later rmdir read cluster 0 and the free path treats 0 as nothing to free. fsck on the resulting volume reported no cross-link and no duplicate entry across the three-level tree, and its free-cluster arithmetic reconciled exactly with the kernel's once its own pending repairs were accounted for."
- record_id: FS-011
  kind: PROTOCOL
  topic_id: FS
  title: "A FAT rename is copy-then-delete, and the order decides what is lost"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "FAT provides no rename operation. Changing a file's name means writing a new directory entry that describes the same data and then removing the old one, so the two states before, between and after are the only ones available: the old name alone, both names, and the new name alone. No ordering reaches the last state from the first without passing through the middle, so a rename cannot be made atomic on this filesystem."
  consequence: "The middle state is chosen rather than avoided. kernel/src/fs/fat32.rs publishes the new entry first and deletes the old second, because the two possible interruptions are not equally bad: an interruption after the new entry exists leaves two names sharing one cluster chain, which a checker reports as a cross-link and can repair, with the data still readable under both names, whereas deleting first would orphan the chain and lose the file entirely. Everything describing the data -- first cluster, size, attributes, timestamps -- is copied from the old entry, so a rename moves the name and nothing else. Two further constraints are deliberate: the entry being renamed is excluded from its own collision set, or every rename to a similar name would gain a spurious numeric suffix, and renames between directories are refused with an unsupported-operation status rather than silently performed, because a client that asked to move a file must not be told it succeeded."
  sources:
    - "Microsoft FAT32 file system specification: directory entries as the only naming structure, and the absence of a rename operation"
    - "kernel/src/fs/fat32.rs: FatInode::rename_child, find_entry and free_dirent_run"
    - "kernel/src/vfs/mod.rs: rename, which requires both paths to share a normalised parent"
    - "Measurement on this bench 2026-12-10 (core-log entry 24)"
  verification: "Confirmed on hardware. A 600-byte file with a long name was renamed to a different long name, the old name disappeared, and the content hash was unchanged. A file was renamed from a short name to a long one and a new file created immediately afterwards; the new file took its own name correctly, which is the test for orphaned long-name fragments, since a fragment left behind by the rename would have been adopted by the next entry. Renaming onto an existing name was refused and the target was untouched, renaming across directories was refused and the file stayed where it was, and a rename inside a subdirectory worked. Filesystem checking on the resulting volume reported no cross-link and no duplicate entry. Revised 2026-12-10 (core-log entry 25): fsck on the volume this cycle produced reported nothing at all, which is the check the entry above could not make. Ten files and 109 clusters in use, no unused clusters, no duplicate entry, no cross-link, no free-cluster-summary error and no boot-sector difference, and the cluster count reconciled exactly against the sum of the file sizes and three directory clusters. So the copy-then-delete rename leaves no orphaned chain and no orphaned long-name run behind it on this volume."

- record_id: FS-012
  kind: PROTOCOL
  topic_id: FS
  title: "A refused operation must not be allowed to dirty the volume"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "The FAT clean-shutdown bit is the volume's only record of whether its last writer stopped on purpose, and a checker reads it to decide whether to trust the allocation state. It is a single flag with no owner, so whatever was last written decides what a later reader believes. That means the order in which an operation clears and restores it is itself part of the protocol, not an incidental detail of where the calls happen to sit."
  consequence: "kernel/src/fs/fat32.rs clears the flag at the start of a mutation and sets it again at the end, so a mutation that does not finish leaves the volume marked dirty, which is the intent. The trap is the operation that refuses: if the flag is cleared before the reason for refusal is known, a request that changes nothing still leaves the volume dirty, and no later call restores it, because the restore lives at the end of the path that was never reached. `unlink` had this defect -- it cleared the flag, then looked the name up, so asking to delete a file that did not exist left the volume dirty for the rest of the session, while `rmdir` had always looked first. The rule now applied to both is that lookup and the emptiness check come before anything is marked, so a refusal changes nothing. A second consequence follows from there being no unmount hook: the restore only ever happens at the end of a completed operation, so a session that ends by disconnecting rather than by any shutdown cannot launder a dirty volume clean, which is what makes the flag readable evidence after a power cut."
  sources:
    - "Microsoft FAT32 file system specification: the clean-shutdown and hard-error bits in the FAT32 extended boot sector flags field"
    - "kernel/src/fs/fat32.rs: mark_dirty and mark_clean, and the order in FatInode::unlink and FatInode::rmdir"
    - "kernel/src/fs/fat32.rs line 209: the mount path prints the flag rather than clearing it"
    - "Measurement on this bench 2026-12-10 (core-log entry 26)"
  verification: "Confirmed on hardware. Two deletions of names that do not exist were issued as the last write-path operations of a session, both refused, and the board was then reset with no unmount and no shutdown; the next mount printed `[fat32] volume state: clean`. Under the previous ordering the same sequence would have printed DIRTY, since the clearing call preceded the lookup and the restore call was never reached. That the flag can only be restored by a completed operation was confirmed by reading the source: mark_clean has five call sites and all of them are the tail of a successful mutation, with no shutdown or unmount path among them, so a disconnecting session leaves the flag wherever the last operation left it."

- record_id: FS-013
  kind: PROTOCOL
  topic_id: FS
  title: "A FAT write path must cache the chain tail or it is quadratic"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "A FAT chain is a linked list stored in the allocation table: a cluster's entry names the next cluster, and nothing names the last one. Reaching cluster n therefore costs n table reads, and there is no index to consult. A write path that needs the chain's tail, or needs to reach a cluster partway along it, must either pay that walk on every call or remember where the chain ended last time. Paying it per call is not merely slow, it is quadratic: a sequential transfer of n clusters walks an average of n/2 clusters per call, so total cost grows with the square of the file size while the work actually required grows only with the file size."
  consequence: "kernel/src/fs/fat32.rs keeps a WriteState per inode that caches the chain's final cluster and its length, and write_at consults it before walking. Establishing the cache costs one walk, on the first write to that inode; every later append then lands on the tail with no walk at all. Before the cache existed, write_at walked twice per call: once to find the tail it was extending from, and again to reach the cluster the write landed in. The cache handles the append case directly and falls back to a walk only for a non-sequential offset. Two details keep it honest. The cache is validated with a single table read against the recorded tail, and discarded if another inode has extended the chain, so a stale tail cannot link into a chain that already belongs to something else; and the cached length is used to decide how far to grow, so the growth loop no longer re-derives the chain length by walking either. The same shape recurred in readdir, which re-walked the directory from the start for each index -- the code noted it as the price of holding no cursor -- and was quadratic in the entry count for the same reason; it now keeps a per-inode resumption offset, and that is sound because vfs::readdir resolves the directory once and then asks for successive indices on that one inode, so two callers listing at once use different inodes and a missed cache only costs a walk. The last instance was outside this filesystem and is now closed too: the SFTP READDIR handler called vfs::stat for each entry so that sizes would be real rather than zero, and each stat resolved the name by scanning the directory from its start, so a listing cost the square of its own entry count in the protocol layer even though the walk beneath it was linear. DirEntry now carries an optional StatMeta that a filesystem fills in when it already has the values while reading the directory, and FAT does; a caller that finds it absent falls back to a lookup, which is what every caller did before. The field is optional rather than defaulted on purpose: substituting zero for metadata a filesystem did not supply would make a listing report that every file is empty, which is plausible and false, and the handler's own comment records that this project has already had to remove output of exactly that kind once."
  sources:
    - "Microsoft FAT32 file system specification: the allocation table as a singly linked chain of cluster numbers, with end-of-chain as the only terminator"
    - "kernel/src/fs/fat32.rs: WriteState, FatInode::write_at, FatInode::readdir"
    - "Measurement on this bench 2026-12-10 (core-log entry 28)"
  verification: "Confirmed on hardware by before-and-after measurement of the same SFTP upload. Before the cache, a 16 MiB upload through SFTP showed every megabyte slower than the last: 1 MiB at 17.6 s, 5 MiB at 113.3 s, 9 MiB at 256.2 s, with the per-megabyte interval growing from 17.6 s to 39.7 s. After the cache, the same upload held a constant pace across 18 MiB, with per-megabyte intervals of 14.2 to 15.4 s and no growth at all, and a single 32 KiB write measured 0.43 to 0.60 s independent of how much had already been written. Content was verified rather than assumed: a 19628032-byte file was read back in full and its SHA-256 matched the all-zero payload written. Deletion, which walks a chain once and never caches, measured 4.8 MB/s and linear, which is the control showing the quadratic behaviour was in the write path alone. What this does not establish: the constant remainder, about 0.48 s per 32 KiB write, is the SD bus at its deliberately conservative 4 MHz, roughly 7 ms per 512-byte block, and was not addressed. Revised 2026-12-10 (core-log entry 30): readdir was fixed the same way and the gain measured by A/B on the same directory. A sixty-entry listing on the console took 2.813 s before the change and 0.125 s after, a factor of about 22, and the names returned were checked to be exactly the sixty that were created, which is the test that a cursor resuming at the wrong offset would fail while still looking fast. Instrumentation confirmed the cache was hit rather than assuming it: the final end-of-listing probe reported a hit, so the sequential pattern the VFS drives is the one the cache serves. The same measurement exposed the remaining quadratic, which is worth stating because it is easy to mistake for the one just fixed: listing those sixty entries over SFTP took 4.1 s while the console took 0.125 s, and the difference is the READDIR handler calling vfs::stat per entry, each of which re-scans the directory by name. Revised 2026-12-10 (core-log entry 31): the per-entry stat is gone and the same measurement closes it. Listing sixty entries over SFTP took 4.13 s before and 0.37 s after, about eleven times faster, with the sizes checked to be the real ones rather than zero: the sixty files had been created at sizes 100 to 159 bytes and every one of them listed at its true size. The fallback path was checked for fidelity rather than assumed, because six filesystems still pass no metadata: every entry of seven directories was compared between the listing and a direct vfs::stat of the same path, 323 entries in all, and not one disagreed. That is the check that matters here, since it shows the optimisation is invisible where it does not apply and exact where it does."

- record_id: FS-014
  kind: PROTOCOL
  topic_id: FS
  title: "fsck.fat -a salvages orphaned chains into FSCKnnnn.REC rather than freeing them"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "`Reclaimed` is the wrong word for what fsck.fat does to an orphaned chain under `-a`, and reading it as recovery leads to a wrong conclusion. A chain whose clusters are allocated but referenced by no directory entry contains data the checker cannot know is unwanted, so it reparents the chain under a newly created file in the root directory named FSCKnnnn.REC instead of clearing its entries. The clusters are therefore not freed: their ownership changes from nothing to a file. The space is only returned when that file is deleted deliberately."
  consequence: "Two consequences follow, and both mislead if unanticipated. The cluster count in fsck's closing summary does not fall after such a repair -- it was 13584 before and 13584 after, which reads as a repair that failed to take -- and the file count rises by one per salvaged chain, from 10 to 12. Under `-n` the same clusters are reported and left alone, so a read-only check gives the same number and the same 'Auto-correcting' line each time; a chain is not damaged by being checked, only re-reported. The summary line also counts differently between modes: the earlier `-n` runs closed at 8301 and 109 clusters, which excluded the orphans, while the `-a` run closed at 13584, which included them, and comparing those two numbers as though they measured the same thing invites the conclusion that the repair regressed. The recorded trap is therefore to read the closing count only after confirming which mode produced it, to expect the file count to move, and to delete the FSCK files once their contents have been shown to be expendable -- without that last step the volume keeps the damage as a file forever and no error is ever raised again."
  sources:
    - "fsck.fat 4.2 on this bench, run in both -n and -a modes against the same damage (core-log entries 27 and 29)"
    - "dosfsck documentation: the FSCKnnnn.REC naming for reclaiming orphaned clusters"
    - "kernel/src/fs/fat32.rs: unlink, whose unpublish-before-free order is what produces orphans rather than cross-links"
  verification: "Confirmed on hardware by a repair whose arithmetic closes exactly. After two interrupted deletions left two chains unreferenced, `fsck.fat -n -v` reported `Reclaimed 13475 unused clusters (441548800 bytes)` and closed at 12 files and 13584 clusters in use. `fsck.fat -a -v` then reported `Reclaimed 13475 unused clusters (441548800 bytes) in 2 chains` -- naming two chains, which is the count of interrupted deletions -- and also closed at 12 files and 13584 clusters, the same figure, because the clusters had changed owner rather than been freed. Mounting confirmed the mechanism directly: FSCK0000.REC at 220004352 bytes and FSCK0001.REC at 221544448 bytes, which is 6714 and 6761 clusters, summing to exactly the 13475 reported. Both were verified to be expendable rather than assumed: the first megabyte of each was all zeros, and the whole of the smaller file was scanned for any non-NUL byte and had none, so they were the zero-filled payload of the interrupted uploads. Deleting them returned the volume to `10 files, 109/3905252 clusters` with no FAT divergence and no free-cluster-summary error, which is the same clean reading the card gave before the large-file testing began."

- record_id: FS-015
  kind: PROTOCOL
  topic_id: FS
  title: "Truncate must publish the empty entry before freeing the old chain"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "Truncating a file is the first operation that destroys data which already exists, and it touches the same two structures as deletion: a directory entry that says the file has some length and a chain that says which clusters it owns. Emptying it therefore has an order, and only one of the two orders leaves a state a reader can trust. Writing the entry to cluster zero and length zero first makes the file a complete, valid empty file before any cluster is released; freeing the chain first would leave the entry naming clusters the allocation table already calls free."
  consequence: "kernel/src/fs/fat32.rs implements this in FatInode::truncate: it flushes the directory entry to zero length and zero first cluster, invalidates the write-path cache of the chain's tail and length, and only then frees the old chain and credits the count back through fsinfo_freed. The cache invalidation is not incidental. The chain those cached values describe no longer belongs to the file, so a surviving cache would make the next append link into it and hand the file clusters that are by then on the free list -- the same cross-link the ordering exists to prevent, arriving by a different route. An interruption between the entry write and the free leaves an empty file and an unreferenced chain, which a checker reclaims; the reverse order would leave an entry naming free clusters, which a later allocation can hand to another file. This is the deletion rule of `FS-009` applied to data that already exists, and the cost of a mistake is higher because the old contents are gone the moment the entry is cleared."
  sources:
    - "Microsoft FAT32 file system specification: a directory entry's first-cluster and size fields, and zero as the representation of an empty file"
    - "kernel/src/fs/fat32.rs: FatInode::truncate, WriteState, lock_held_flush_entry and free_chain"
    - "kernel/src/vfs/file.rs: OpenFile::new, which calls inode.truncate(0) when the TRUNC flag is set"
    - "Measurement on this bench 2026-12-10 (core-log entry 32)"
  verification: "Confirmed on hardware. Re-uploading over an existing name was previously refused outright; it now works in both directions. A 4000-byte file was overwritten with 200 bytes, then with 900000 bytes, then back to 4000, and each time the size and the full content were read back and matched exactly. That the old chains were actually released was checked separately, because a truncate that forgot to free would look identical in any content test: the volume's own mount reported 109 clusters in use, which is the exact baseline for the files that remain, after all four truncations including the one that released a 900000-byte chain. Filesystem checking then reported ten files and 109 clusters in use with no unused clusters, no FAT divergence and no free-cluster-summary error, which is the same clean reading the card gave before any of this testing. The EXCL flag was verified with raw SFTP packets rather than through a client library, since paramiko's 'x' mode sets CREATE and EXCL but omits WRITE and therefore never reaches this path: WRITE|CREATE|EXCL created on a fresh name and was refused on an existing one, and WRITE|CREATE|TRUNC opened and truncated. What this does not establish: the interruption between the entry write and the chain free was not staged, so that window is reasoned from the ordering rather than observed, exactly as `FS-011` stood before its power-cut test."

- record_id: FS-016
  kind: PROTOCOL
  topic_id: FS
  title: "A slow chain free may be deferred once the name is gone"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "Deleting a file does two things of very different cost: removing its name, which is one directory write, and releasing its clusters, which is four block operations each. Only the first is what the client asked for. The second is bookkeeping, and because unpublishing the name already makes the data unreachable, the release can happen after the client has been answered instead of before. The bound on this is not correctness but patience: a 256 MiB file is about 8192 clusters, roughly 64 seconds at this bench's bus rate, and a request that spends that long inside one call exceeds any client's timeout and starves the radio, since the net task both answers clients and services esp-wifi."
  consequence: "kernel/src/fs/fat32.rs frees up to a small inline budget and queues the remainder, four blocks at a time, drained in bounded slices from the net loop and from the heartbeat task. The inline budget is what keeps small files on exactly the path they had before, with no queue and no background work; the heartbeat is what keeps a deletion typed at the serial console progressing when the radio is down and the net task does not exist. Deferral is safe only because of `FS-009`: the name is gone, so the clusters are referenced by nothing, and nothing allocates them in the meantime because the allocation table still marks them used. A slice interrupted anywhere leaves some clusters freed and the rest allocated but unreferenced, which is the same recoverable state, just smaller, and losing the queue entirely -- to a reboot or a task that never runs -- leaves exactly that state for a checker to reclaim. The volume is deliberately left marked dirty while work is queued and marked clean only when the queue empties, because clusters that are unreferenced but still marked used are not a tidy volume and saying otherwise would make a checker's report look wrong. This is a latency fix and not a correctness fix: it changes when the work happens, never the order in which the structures are changed."
  sources:
    - "kernel/src/fs/fat32.rs: free_chain_budgeted, free_or_defer, queue_free and service_pending_frees"
    - "kernel/src/drivers/wifi.rs and kernel/src/main.rs: the net loop and heartbeat drain sites"
    - "kernel/src/fs/fat32.rs: FatInode::unlink, rmdir and truncate, which share the deferred release"
    - "Measurement on this bench 2026-12-10 (core-log entry 33)"
  verification: "Confirmed on hardware by the client-visible wait time, which is the thing the change exists to reduce. Deleting an 8 MiB file -- 256 clusters, thirty-two times the inline budget -- returned from the remove call in 0.13 s, against roughly two seconds of chain freeing that it used to wait for, and a 256 MiB deletion that previously took 63.7 s now returns in about a tenth of a second. Small files were checked to be unaffected: a one-cluster delete measured 0.098 s and creates no queued work at all. That the deferred half actually completes was checked by the volume's own accounting rather than by the absence of an error: after every test the mount reported 109 clusters in use, which is the exact baseline, and filesystem checking on the resulting card reported ten files and 109 clusters with no unused clusters, so no chain was left behind. A defect in this change was found and fixed on hardware rather than by reading it: the first version of the drain had two early exits that returned before the volume was marked clean, so the cluster count was correct while the volume still declared itself DIRTY, which is precisely the false alarm that trains a reader to ignore the flag; it now has a single exit. What this does not establish: the queue being lost mid-drain, to a reboot or a task that never runs, was not staged. That case is designed to leave orphaned clusters for a checker, and it is reasoned from the ordering rather than observed."

- record_id: FS-017
  kind: PROTOCOL
  topic_id: FS
  title: "Free space is read from the volume's summary and agrees with a checker"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "FAT32 keeps the number of free clusters in an FSInfo sector, and a peer checker reads that sector rather than counting the allocation table. A filesystem that answers a free-space query from anywhere else is describing a different volume from the one a checker will describe, even when neither is obviously wrong. The only free-space figure worth reporting is the one on the card."
  consequence: "kernel/src/fs/fat32.rs reads the FSInfo sector on each query rather than caching a count, so the answer reflects what is on the medium and cannot drift from it while the write path credits and debits that same field. The block size it reports is the cluster size, because that is what FAT allocates in, which makes its numbers the same numbers a checker prints -- 3905252 blocks and 3905143 free against fsck's `109/3905252 clusters` for the same card. Three answers are deliberately uninformative rather than invented. The inode counts are zero because FAT has no inode table, and a fabricated count would be the plausible-but-false output this project has had to remove before. The volume identifier is zero because no stable one is exposed. And a summary sector that cannot be read or is marked unknown reports the volume as fully used rather than fully free: under-reporting free space makes a client refuse a write it could have completed, while over-reporting makes it begin an upload that fails partway and leaves a fragment, so the annoying failure is the one to prefer. The protocol side matters as much as the arithmetic: nothing here handled the EXTENDED request at all, so every extended request -- including the statvfs a client uses to show free space -- was answered as unsupported, and a client showed a volume of unknown size no matter what the filesystem could compute."
  sources:
    - "Microsoft FAT32 file system specification: the FSInfo sector and its free-cluster count"
    - "OpenSSH sftp protocol extensions: statvfs@openssh.com and its reply layout"
    - "kernel/src/fs/fat32.rs: Fat32::stat and read_fsinfo_free_at; kernel/src/vfs/mod.rs: statfs; kernel/src/drivers/ssh/sftp.rs: the EXTENDED arm"
    - "Measurement on this bench 2026-12-10 (core-log entry 34)"
  verification: "Confirmed on hardware against an independent checker rather than against its own arithmetic. The extended query on the card returned f_bsize 32768, f_blocks 3905252 and f_bfree 3905143, which are exactly the cluster size, total cluster count and free cluster count that fsck.fat reports for the same card, and a query on a subdirectory returned the same volume, confirming the longest-prefix resolution picks the filesystem that actually holds the path. That it tracks reality rather than repeating a cached figure was checked by changing reality: writing a 2 MiB file moved the reported free count down by exactly 64 clusters, which is 2 MiB over the 32 KiB cluster, and deleting it returned the count to the same value it started at. The other mounts were checked for regressions, since the query resolves through the VFS rather than through FAT: the flash filesystem reported 999 blocks of 4096 with 500 free and the littlefs volume 15 blocks with 14 free, both agreeing with what `df` prints from the same underlying figure. `df /mnt/sd` now reports 124968064 one-kilobyte blocks total with 3488 in use against 109 clusters of live files, which is the same information in different units, so the three consumers agree. What this does not establish: nothing here was exercised against a client that draws a free-space bar, since the test drove the extended request directly; FileZilla's own display was not observed."




- record_id: FS-006
  kind: PROTOCOL
  topic_id: FS
  title: "Uniqueness in FAT is on the 8.3 name, so long names can collide on disk"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "Every directory entry carries an 11-byte short name, and an optional run of preceding long-name entries that a reader prefers when present. Uniqueness is defined over the short name: two long names that differ only beyond the character where the short name is truncated produce the same 8.3 name, and both entries then occupy the directory with identical short names. fsck reports this as a duplicate directory entry and repairs it by renaming one to FSCK0000.000, so the data survives but the name is lost."
  consequence: "A writer must therefore test collisions against the short names actually present, not against the long names it can read back. kernel/src/fs/fat32.rs compared a candidate 8.3 name against the long names from `readdir`, which never match when a long name exists, so collision detection was dead for any file needing a numbered suffix: the first interrupted.bin became INTERR~1.BIN and interrupted2.bin became INTERR~1.BIN too. `FatInode::short_names` now reads the 8.3 names straight out of the directory entries and the whole read-then-write happens under one lock, so two concurrent creations cannot both see a name free. The general rule for this filesystem is that any uniqueness check has to be made against the form the check will be enforced in."
  sources:
    - "Microsoft FAT32 file system specification: the 8.3 directory entry name field, long-name entries, and name uniqueness"
    - "fsck.fat 4.2 on this bench: its report of a duplicate directory entry and the FSCK0000.000 rename"
    - "kernel/src/fs/fat32.rs: short_name, short_names, and FatInode::create"
    - "Measurement on this bench 2026-12-10 (core-log entry 18)"
  verification: "Found by running fsck.fat on a card this kernel had written, which reported /interrupted.bin as a duplicate directory entry with two sizes, and renamed the second to FSCK0000.000. The two names were reproduced in isolation: short_name_for('interrupted.bin') and short_name_for('interrupted2.bin') both yield INTERR~1.BIN, because both bases truncate to INTERRU before the ~1 suffix. After the fix, three files in the same family created in sequence took INTERR~2.BIN, INTERR~3.BIN and INTERR~4.BIN, and fsck on the resulting card reported no duplicate for any of them, flagging only the original pair written by the defective build, which remains on the card as unrepaired evidence."

- record_id: FS-007
  kind: PROTOCOL
  topic_id: FS
  title: "FSInfo carries a free-cluster hint that a writer must maintain"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "The sector named by BPB_FSInfo holds an FSInfo structure: lead signature 0x41615252 at offset 0, a structure signature 0x61417272 at offset 484, and the last known free-cluster count at offset 488. The count is a hint rather than authority, and the value 0xFFFFFFFF means unknown. A volume whose count drifts is still mountable and its data still readable, but every checker that compares the hint against reality reports the difference."
  consequence: "kernel/src/fs/fat32.rs allocates clusters without touching this count, so it drifted one cluster low per interrupted or misattributed allocation and fsck reported 'Free cluster summary wrong' on every run. `Fat32Inner::fsinfo_account` now decrements it by one per allocated cluster, after checking both signatures so a volume without a real FSInfo is left alone, and it leaves an unknown count unknown rather than inventing a number. The maintenance is deliberately best effort: a card that will not accept the write is still correct, and failing an allocation over a stale hint would be worse than the hint. Only the primary copy is updated, which the specification treats as the one that counts."
  sources:
    - "Microsoft FAT32 file system specification: FSInfo sector, the two signatures, the free-cluster count and the unknown value"
    - "fsck.fat 4.2 on this bench: its 'Free cluster summary wrong (3905165 vs. really 3905166)' report and its automatic correction"
    - "kernel/src/fs/fat32.rs: fsinfo_account, BPB_FSINFO, and the call from alloc_cluster"
    - "Measurement on this bench 2026-12-10 (core-log entry 18)"
  verification: "Confirmed from the disk itself, after an earlier attempt was measured the wrong way. The first version offset BPB_FSInfo from the FAT instead of the volume (FS-008), so every update was a silent no-op, and the check used statvfs on a mounted card, which reports the kernel in-memory accounting rather than the on-disk word: a completely dead feature looked like it worked for two cycles. The kernel now prints the count it reads from the disk at mount, so verification does not pass through a host driver. On the fixed build the count read 16 clusters in use; creating a 98304-byte file, exactly three clusters, moved it to 19; deleting that file returned it to 16; and fsck then reported 16 clusters in use with no free-cluster-summary line at all, having reported one on every previous run. Revised 2026-12-10 (core-log entry 19): the maintenance now works in both directions and is demonstrated rather than asserted. Revised again 2026-12-10 (core-log entry 20): the 71-cluster drift left behind by the broken version was NOT repaired by this kernel. It disappeared between an fsck that reported it and a mount-time read that did not, and the only thing that happened in between was mounting the card on a PC, whose vfat driver rewrites FSInfo on unmount. The 16 to 19 to 16 deltas above remain genuine because they were measured on the board with the host hands off, but the historical correction belongs to Linux, and attributing it to this code would have been wrong."






- record_id: TOL-001
  kind: TOOLCHAIN
  topic_id: TOL
  title: "Build with cargo, save a full image with espflash, flash it at 0x20000 with esptool"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "The kernel and its embedded userland build with cargo against the esp Rust toolchain. The resulting ELF is converted to a full flash image by espflash save-image with the chip, flash size and partition table named, and written by esptool at 0x20000."
  consequence: "espflash 3.3.0 connects to this board's native USB port for board-info (BRD-004, core-log entry 70) but has not been confirmed to flash through it, so it is used as the image builder and esptool writes the image. The recipe is: set PATH to the esp toolchain and RUSTC to ~/esp-rust/esp-os/bin/rustc, run cargo build --release at the repository root, run espflash save-image --chip esp32s3 --flash-size 16mb -T partitions.csv on target/xtensa-esp32s3-none-elf/release/kernel, then esptool --chip esp32s3 -p <port> -b 460800 --before default_reset --after hard_reset write_flash 0x20000 <image>. The serial port number changes across resets, so it must be globbed rather than assumed. A hung board is recovered with esptool read_mac, which resets it. On this Linux bench esptool is not on PATH: it is esptool 4.12.0 in the ESP-IDF Python environment, run as ~/.espressif/python_env/idf5.3_py3.14_env/bin/python -m esptool, and espflash is in ~/.cargo/bin."
  sources:
    - "espflash and esptool, as installed on this bench"
    - "Cargo.toml, rust-toolchain.toml, espflash.toml and partitions.csv in this repository"
  verification: "Exercised on this bench through the whole session: every image described in the log was built and flashed this way, the app wrote at 0x20000 with esptool reporting a verified hash, and the recipe rebuilt successfully after the tree was moved to a new path. Revised 2026-12-12 (core-log entry 79): the claim that espflash cannot connect over the native USB port was narrowed to match BRD-004 and entry 70, where espflash 3.3.0 connected for board-info over 303a:1001; flashing through espflash remains unconfirmed, so esptool is still the writer."

- record_id: TOL-002
  kind: TOOLCHAIN
  topic_id: TOL
  title: "The esp toolchain's rust-src is pruned and needs a full copy"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The esp Rust toolchain ships a pruned rust-src that cannot build a component which needs the standard library."
  consequence: "The build is pointed at a toolchain home at ~/esp-rust/esp-os assembled as a hardlink copy with a full nightly-2026-06-30 rust-src in place, and RUSTC is set to that directory's rustc. A fresh machine needs this directory built before anything here compiles; it is a property of the toolchain distribution, not of this project, and it is recorded so the setup is repeatable rather than remembered."
  sources:
    - "esp Rust toolchain installation on this bench, and the rust-src directory it ships"
    - "~/esp-rust/esp-os on this bench: the hardlink copy with the full nightly rust-src"
  verification: "Confirmed by the build failing against the stock toolchain and succeeding against the copy, reproducibly, including after the repository was moved to a new path. The directory lives outside the repository and is therefore not backed up by it."

- record_id: TOL-003
  kind: TOOLCHAIN
  topic_id: TOL
  title: "A userland binary must be listed in APPS in kernel/build.rs"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The kernel's build script reads an APPS list of names, rebuilds each corresponding source file under userland/apps/src/bin, patches its relocations and embeds it into the espfs image that becomes the root filesystem."
  consequence: "Writing a new program is not enough: if its name is absent from APPS, the binary is never built or embedded, and the board reports the command as unknown with nothing on the host to suggest why. The build script forces the source's modification time to make cargo rebuild it, so an edit to an already-listed program does take effect. A program also has to fit the per-process slot budget (SOC-002) to run, which is a separate and much larger constraint."
  sources:
    - "kernel/build.rs: the APPS list and the relocation patching that embeds each binary"
  verification: "Confirmed on this bench: sdread and sdbench were written, added to APPS, and became runnable; sdbench was silently absent until it was added, despite compiling cleanly on its own."

- record_id: TOL-004
  kind: TOOLCHAIN
  topic_id: TOL
  title: "openocd-esp32 and gdb halt the board over its built-in USB-JTAG"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "The ESP32-S3's USB Serial/JTAG peripheral also exposes a JTAG interface, which openocd-esp32 drives with its board/esp32s3-builtin.cfg configuration and serves to gdb on port 3333. gdb can then halt the CPU, read pc, ps and the register windows, and unwind a backtrace against the kernel ELF."
  consequence: "A board frozen with interrupts masked, which no console, sampler or watchdog in this kernel can report on, can still be inspected: start openocd from ~/.espressif/tools/openocd-esp32/v0.12.0-esp32-20240318/openocd-esp32 with -s share/openocd/scripts -f board/esp32s3-builtin.cfg, then run xtensa-esp32s3-elf-gdb from ~/.espressif/tools/xtensa-esp-elf-gdb against target/xtensa-esp32s3-none-elf/release/kernel with target extended-remote :3333, monitor halt, info registers pc ps a1 and bt. The serial console must be closed first, and openocd must be stopped by pid rather than with a pkill pattern that also matches the invoking shell."
  sources:
    - "openocd-esp32 v0.12.0-esp32-20240318 and its board/esp32s3-builtin.cfg, as installed on this bench"
    - "xtensa-esp32s3-elf-gdb from ~/.espressif/tools/xtensa-esp-elf-gdb, as installed on this bench"
  verification: "Exercised on this bench on 2026-12-09 (core-log entry 2): halting a board frozen during an SSH transfer returned a 24-frame backtrace from esp-wifi lock_mutex down to kernel::drivers::wifi::net_task, with symbols and line numbers from this project's ELF, and resume plus detach left the target as it was."

- record_id: TOL-005
  kind: TOOLCHAIN
  topic_id: TOL
  title: "A full flash dump carries credentials and must stay untracked"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "A full 16 MiB dump of this board's flash is the only complete backup of it, and it is also a copy of every secret the board holds. The NVS partition carries the Wi-Fi credentials and the host key seed that `host_key_store` persists, so an image committed to a repository publishes material that SECURITY.md and the repository's own ignore rules exist to keep private. The dump is therefore made and kept locally, and what version control records is the fact that it was taken, with its size and digest, not the bytes."
  consequence: "Make the dump with `esptool --chip esp32s3 -p /dev/ttyACM0 -b 460800 --before default_reset --after hard_reset read_flash 0x0 0x1000000`, writing to `backups/`, which .gitignore excludes along with the comment explaining why. Sixteen megabytes takes about six minutes at this baud rate, so it is a deliberate act rather than something to do casually. Two checks are worth performing before trusting the file, and both are cheap. The app region at 0x20000 should compare byte for byte against the image last flashed, which proves the read covered the running firmware and not stale or misaligned data; and the partition table at 0x8000 should begin with the `aa50` entry magic, which proves the region parses. A dump named only by date is not enough on a day with more than one firmware state, so the name carries the time as well and earlier dumps are kept rather than overwritten."
  sources:
    - ".gitignore: the backups/ exclusion and its comment naming the NVS credentials and host key seed"
    - "SECURITY.md: the rule against publishing device secrets"
    - "partitions.csv, and the partition table parsed from the dump: nvs 0x9000, factory app 0x20000, fs 0x820000, coredump 0xff0000"
  verification: "Performed on this bench on 2026-12-10 (core-log entry 35). A full read of 0x0 to 0x1000000 returned 16777216 bytes in 387.5 seconds at 346.4 kbit/s, and the file was checked two ways before being kept. Its app region at 0x20000 compared byte for byte against the image flashed in the same cycle, sha256 cce69671320e3a50f800a6cd6e5e68396499ef32dcd802cfaf003e8accfe6053, so the dump contains the firmware actually running; and the partition table at 0x8000 parsed with the expected `aa50` magic into the six expected entries. The dump's own sha256 is 7a9a3bbcaaa0eb901fa38f16ec4543abd15a0c8f09ad2892f7aade02c593199c. `git check-ignore` confirmed the file is excluded by the backups/ rule, and `git status` showed no untracked entry for it, so no accidental commit is likely. An earlier dump from the same day, sha256 69bfd20d371efa53ea272ceb7fbe51955f71c0722af113b21e65a90fe582712c, was left in place rather than replaced."


- record_id: API-001
  kind: EXTERNAL
  topic_id: API
  title: "This kernel's Mutex disables interrupts for the guard's lifetime"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "kernel/src/arch/xtensa/sync.rs implements a Mutex whose lock disables interrupts and whose drop restores the previous interrupt state, so a guard is held with interrupts off for as long as it lives."
  consequence: "Nothing that blocks, sleeps, or waits on another task may run under one of these guards, because the task that would wake it cannot run while interrupts are off. It also means a pending timer tick is delivered the moment a guard is released, so a switch can be requested from inside a deeply nested call that thought it was alone. This is the mechanism behind the rule that read and write release the fd table guard before touching an inode, and behind the SPI bus being held across a whole transaction rather than per byte."
  sources:
    - "kernel/src/arch/xtensa/sync.rs: Mutex, CriticalSection and interrupts::disable"
    - "kernel/src/vfs/mod.rs: the comment recording that read and write release the fd guard before calling read_at and write_at"
  verification: "Read from the implementation and confirmed by behaviour: a five-minute stall with the console dead is the signature of a task waiting under a guard, and the one console wedge observed in this session was produced by nesting a syscall from inside another syscall, which is the same hazard from the other direction."

- record_id: API-002
  kind: EXTERNAL
  topic_id: API
  title: "esp-wifi runs on heap stacks this scheduler does not own"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "esp-wifi executes parts of its own code on stacks it allocates, not on the stack of the task that called into it, so a timer tick arriving inside that code produces a hardware frame whose stack pointer lies outside every task stack this scheduler knows about."
  consequence: "A scheduler that saves the frame of the current task without checking where that frame lives will store a foreign stack pointer into a process's saved context, after which the process resumes with its context on somebody else's buffer. kernel/src/scheduler/mod.rs therefore refuses to switch when the frame's stack pointer is not inside the running task's stack, and counts the refusals in /proc/stat. A resumed task inheriting an elevated PS.INTLEVEL was tested and disproved, because every switch enters at level 3, and must not be revived without new evidence. Foreign-stack frames occur during transfers that complete correctly, so a deferral is not by itself a failure; the whole-board freeze is a separate mechanism (API-003). The stale current-task hypothesis is no longer refuted outright, because sched_repaired has been seen at 1."
  sources:
    - "kernel/src/scheduler/mod.rs: the stack-ownership check in preempt_switch and the sched_deferred counter"
    - "Measurement on this bench 2026-12-09: '[sched] foreign stack: cur 14 (/bin/sdbench) user true SP 3fca0c80 PC 4037a307' with 0x4037a307 resolving through addr2line to esp_wifi::common_adapter::semphr_take"
  verification: "Confirmed by addr2line against this project's own kernel ELF: the program counter of the offending frame resolves into esp_wifi, and its stack pointer lies in the DRAM heap rather than in any task stack printed at the same moment. The two disproved hypotheses are recorded because both were acted on before the counters refuted them. Revised 2026-12-09 (core-log entry 2): further frames resolved into the blob's ppCheckTxIdle and esp_wifi semphr_take, sched_deferred reached 42 in a run of twelve transfers that all completed, and one '[sched] current was 12 but the CPU is on 3's stack - correcting' was logged after a run, so sched_repaired read 1 there and the earlier claim that it stays at zero is withdrawn."

- record_id: API-003
  kind: EXTERNAL
  topic_id: API
  title: "esp-wifi waits for a contended lock by yielding through an interrupt, so masked interrupts deadlock it"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "esp-wifi 0.12.0 runs its own preemptive switcher on the same core, driven by a level-2 timer interrupt and the level-3 Software1 interrupt, and treats all code that is not one of its own tasks as a single main task. Its blob-facing lock_mutex and sem_take loop until the lock is free, calling yield_task between attempts, and yield_task only sets Software1 pending. If the caller has interrupts masked at level 3 or above, the pending yield can never be taken, the esp-wifi task that owns the lock never runs to release it, and the caller spins forever."
  consequence: "No call that can reach the Wi-Fi blob may run under this kernel's Mutex, which masks interrupts for the guard's lifetime (API-001). smoltcp's iface.poll transmits through esp_wifi_internal_tx, so polling the interface while holding NET_SOCKETS deadlocks whenever the blob's transmit mutex is held by an esp-wifi task at that moment, which bulk TX makes likely and which freezes the whole board, console and sampler included. Because esp-wifi sees every EspressoOS task as one main task, its lock ownership cannot tell two of them apart, so only one EspressoOS task should call into the blob. Freeing a received buffer takes a blob mutex as well as transmitting does, so receive is not safe under a guard either. kernel/src/drivers/wifi_queue.rs implements the rule: smoltcp polls an in-memory QueuedDevice under NET_SOCKETS, and only the net task moves frames between it and the WifiDevice, through ingest and flush, with no kernel Mutex held."
  sources:
    - "esp-wifi 0.12.0 src/compat/common.rs: lock_mutex and sem_take, both looping on yield_task"
    - "esp-wifi 0.12.0 src/wifi/mod.rs: the comment in WifiRxToken::consume_token stating that esp_wifi_internal_free_rx_buffer locks an internal mutex and fails in an interrupt-free context"
    - "kernel/src/drivers/wifi_queue.rs: QueuedDevice, ingest and flush"
    - "esp-wifi 0.12.0 src/timer/xtensa.rs: the Priority2 timeslice handler, Software1 on interrupt 29, and yield_task setting it via intset"
    - "kernel/src/arch/xtensa/interrupts.rs: disable() executing rsil 15, used by the Mutex in kernel/src/arch/xtensa/sync.rs"
    - "kernel/src/drivers/wifi.rs: net_task taking NET_SOCKETS.lock() before iface.poll"
    - "Measurement on this bench 2026-12-09 (core-log entry 2): JTAG halt of a frozen board, TOL-004"
  verification: "Confirmed on this board by halting it while frozen during an SSH transfer: pc in critical_section acquire inside esp_wifi::compat::common::lock_mutex, called from the blob's ieee80211_output_do and esp_wifi_internal_tx, from smoltcp Interface::poll at kernel/src/drivers/wifi.rs:685 in net_task, with PS.INTLEVEL reading 5, which masks both the level-2 and level-3 interrupts the switcher needs. The freeze reproduced in 3 of 9 bulk sessions on the image recorded in core-log entry 2. Revised 2026-12-09 (core-log entry 3): with every blob call moved outside NET_SOCKETS through QueuedDevice, 36 of 36 bulk sessions completed byte-exact with no freeze, which confirms the mechanism by removing it."

- record_id: API-004
  kind: EXTERNAL
  topic_id: API
  title: "esp-hal leaves every hardware watchdog disabled at init, and its Rwdt handle needs no LPWR peripheral"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "esp-hal 0.23.1's init() applies Config::default()'s WatchdogConfig, whose WatchdogStatus defaults to Disabled, so it disables SWD (where present), RWDT, TIMG0 and TIMG1 before returning. rtc_cntl::Rwdt is a zero-sized handle whose new() takes no peripheral; its methods write RTC_CNTL registers under the WDT write-protection key 0x50D83AA1. set_timeout(stage, MicrosDurationU64) writes the stage's hold register shifted by one plus the efuse RWDT multiplier, enable() sets wdt_en and wdt_pause_in_slp with wdt_flashboot_mod_en false and stage 0's action, unlisten() restores stage 0 to ResetSystem and clears the interrupt enable, and feed() writes wdtfeed. Stage action ResetSystem is 4, and the ROM reports a reset caused by it as rtc_get_reset_reason 0x10."
  consequence: "Because nothing upstream is armed, this kernel arms the timer itself in kernel/src/drivers/watchdog.rs: stage 0 ResetSystem, 10 s by default, fed every 500 ms by the heartbeat task and at each bounded boot step. ResetReason already decodes the resulting 0x10 as RTC Watchdog Reset, so the recovery is visible on the next boot. pause_in_slp means drivers::power::enter_deep_sleep does not trip it, and since Rwdt::new() takes no LPWR the driver does not contend with the Rtc handle that drivers::power keeps. Retiming is applied together with a feed, because the hold register is compared against a counter that is already running and shortening it without a fresh feed can fire against time already spent."
  sources:
    - "esp-hal 0.23.1 src/lib.rs: init() applying WatchdogConfig, and rtc.rwdt.disable() on the Disabled arm"
    - "esp-hal 0.23.1 src/config.rs: WatchdogStatus with the Disabled variant marked default"
    - "esp-hal 0.23.1 src/rtc_cntl/mod.rs: Rwdt, set_timeout, set_enabled, unlisten, feed and set_write_protection"
    - "esp-hal 0.23.1 src/rtc_cntl/rtc/esp32s3.rs: SocResetReason SysRtcWdt = 0x10 and CpuRtcWdt = 0x0d"
    - "kernel/src/drivers/watchdog.rs: arm, feed, set_timeout and selftest_hang"
  verification: "Confirmed by reading the esp-hal source and by the board surviving its own watchdog. The Disabled default and the zero-sized Rwdt handle were read from the vendored crate at the cited lines. That the armed timer is the RTC one and not a CPU watchdog was established by the reset it produces: a deliberately hung board came back reporting the ROM's 0x10, which decodes as SysRtcWdt, rather than a CPU watchdog reason. Feeding from inside the espfs format loop was added on 2026-12-11 after a blank espfs partition made the board boot-loop, which is API-013 and is evidence that the timer really does reset a board that stops feeding it."

- record_id: API-005
  kind: EXTERNAL
  topic_id: API
  title: "Restoring PS inside a Mutex guard re-enables interrupts while the lock is held"
  status: VERIFIED
  verified_date: 2026-12-09
  statement: "interrupts::disable() is `rsil 15`, which sets PS.INTLEVEL to 15 and returns the previous PS; interrupts::restore() writes a whole PS back with `wsr.ps` and `rsync`. PS.INTLEVEL=N masks every interrupt at level N and below, so a state captured at level 1 re-enables levels 2 and above when written back. A kernel Mutex guard masks at 15 for its whole lifetime and restores the level it captured only in its Drop, which means any call to interrupts::restore() made while a guard is still live re-arms exactly the interrupts that guard was holding off."
  consequence: "kernel/src/scheduler/mod.rs preempt_switch held SCHED and, on its foreign-stack branch, called interrupts::restore(prev) and returned with the guard still in scope; prev captured inside a level-1 handler carries INTLEVEL 1. That window re-enabled esp-wifi's level-2 timer and level-3 Software1 (API-003) with the scheduler lock held, and the frame could then be left without running the guard's Drop, so the mutex owner never cleared. The next SCHED.lock() anywhere reported a re-entry -- the first one observed was sys_read's validate_user on the following syscall. The branch now records the decision in leave_cpu_alone and the single restore and return both happen after the block that owns the guard. The rule this leaves behind: release every guard before restoring interrupt state, and never restore a captured PS from inside a critical section."
  sources:
    - "kernel/src/arch/xtensa/interrupts.rs: disable() executing rsil 15 and restore() writing PS with wsr.ps"
    - "kernel/src/arch/xtensa/sync.rs: Mutex::lock masking through interrupts::disable, and MutexGuard::drop restoring it"
    - "kernel/src/scheduler/mod.rs: preempt_switch, the foreign-stack branch and leave_cpu_alone"
    - "esp-wifi 0.12.0 interrupt levels as cited in API-003"
    - "Measurement on this bench 2026-12-09 (core-log entry 5)"
  verification: "Found by measurement and a halted-chip backtrace rather than by reading: a console `sdbench` read of the card panicked with 'Kernel Mutex deadlock detected' after 5 to 170 passes in every session attempted, and the panic named only the core. Adding #[track_caller] and an owner-site field to Mutex made it name SCHED, the second site at with_sched, and the first at preempt_switch; a step marker narrowed that to the foreign-stack branch. Halting a panicked board with openocd-esp32 and gdb (TOL-004) then showed the whole chain: esp_backtrace::halt, panic_fmt, Mutex::lock, with_sched, current_task_is_user, user_region_end, validate_user, user_slice_mut, sys_read, dispatch, __exception -- a userland read tripping over a lock an interrupt had left held. After the change, 1600 passes across four boots with the boot trigger, and 600 passes from the console on the shipped image, completed with no panic; the armed watchdog still reset the board on demand and reported RTC Watchdog Reset."

- record_id: API-006
  kind: EXTERNAL
  topic_id: API
  title: "A smoltcp SocketHandle is an index, and a stale one panics or aliases another socket"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "SocketHandle is a newtype over a usize slot index. SocketSet::add places a socket in the first slot whose inner is None, and only appends when every slot is occupied, so indices are recycled as sockets are removed. get, get_mut and remove index self.sockets[handle.0] directly and panic with 'handle does not refer to a valid socket' when that slot's inner is None, and downcast panics separately on a type mismatch. None of the three validates that the handle still denotes the socket the caller meant."
  consequence: "A handle retained across the socket's removal is not a stale pointer that merely fails: once the slot is reused it silently denotes a different socket, so acting on it connects, closes or removes the wrong one. kernel/src/drivers/wifi.rs therefore queues a net-task connect as a Weak reference to the requesting SocketInode rather than as a SocketHandle, and upgrades it under the NET_SOCKETS guard before any get_mut; holding the upgraded Arc for the duration is what makes the lookup safe, because the slot is released only by SocketInode::drop, which cannot run while a strong reference is alive. The same rule governs any future deferred socket work: carry an identity that can be proven live, never a bare handle."
  sources:
    - "smoltcp 0.12.0 src/iface/socket_set.rs: SocketHandle, add's first-free-slot scan, and the panics in get, get_mut and remove"
    - "kernel/src/drivers/wifi.rs: NetCmd::Connect carrying Weak<dyn Inode>, and the upgrade before get_mut"
    - "kernel/src/vfs/socket.rs: SocketInode::drop, which calls remove and is the only slot release"
    - "Measurement on this bench 2026-12-10 (core-log entry 8)"
  verification: "Reproduced on hardware before the fix and exercised after it: `curl 93.184.215.14` and `curl 10.10.0.42 8099` each panicked at smoltcp socket_set.rs:116 with 'handle does not refer to a valid socket', because sys_connect enqueues the connect and returns WouldBlock without waiting, the client closes the fd on that negative return, and SocketInode::drop removes the slot before the net task drains the queue. After the fix both commands return to the shell on two separate boots, and ten sequential failed connects left tcp=1 unchanged with no panic, so no slot was leaked by the abandoned commands. The aliasing half of the statement is read from add's slot scan and has not been provoked on hardware, since it requires a new socket to claim the slot between the close and the drain."

- record_id: API-007
  kind: EXTERNAL
  topic_id: API
  title: "smoltcp exposes its route table and address list but not its neighbour cache"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "InterfaceInner publishes ip_addrs() returning the CIDR list, routes() and routes_mut() exposing Routes::update, and Route is a public struct carrying cidr, via_router and the two expiry fields. Its neighbour cache is a private field with no accessor of any kind, at any visibility: the only neighbour queries available are private helpers, so a caller cannot enumerate what the stack has resolved. IpCidr is an alias of Cidr, whose address() and prefix_len() are public, and Ipv4Cidr::address() returns a concrete Ipv4Addr rather than the generic Address."
  consequence: "A real ARP table cannot be mirrored from the stack, so kernel/src/drivers/netinfo.rs learns neighbours by parsing the ARP frames that pass through QueuedDevice instead. That has a property worth relying on: an entry means a host really did announce itself, so an empty table is evidence that nothing was heard -- which is exactly the question asked of /proc/net/arp while a link is suspect. The distinction must be documented wherever the file is read, because the table is an observation of the wire and not the stack's own cache: it can hold a host the stack has since aged out, and it will not show a neighbour the stack resolved from a frame this kernel never observed. Routes and addresses are published straight from the interface, so those two files do mirror the stack."
  sources:
    - "smoltcp 0.12.0 src/iface/interface/mod.rs: ip_addrs, routes, routes_mut public; neighbor_cache private with no accessor"
    - "smoltcp 0.12.0 src/iface/route.rs: Route's public cidr and via_router fields, and Routes::update"
    - "smoltcp 0.12.0 src/wire/ip.rs and src/wire/mod.rs: Cidr aliased as IpCidr, address() and prefix_len() public, Ipv4Cidr::address returning Ipv4Addr"
    - "kernel/src/drivers/netinfo.rs: parse_arp and learn_neighbor, fed from QueuedDevice::ingest"
    - "Measurement on this bench 2026-12-10 (core-log entry 9)"
  verification: "Confirmed on hardware: after the change `/proc/net/arp` held `10.10.0.1` at `e8:9f:80:1c:58:f1`, the same gateway MAC the host reports for that address, and it then learned `10.10.0.42` at `10:98:19:2b:2b:79`, which is the host interface's own MAC derived from its `fe80::1298:19ff:fe2b:2b79` link-local address. Two independent cross-checks rather than the board agreeing with itself. `/proc/net/route` reported `10.10.0.0/24` connected and a default via `10.10.0.1`, matching the address the board holds, where it had previously printed a literal `192.168.1.x` on a network the board is not on."

- record_id: API-008
  kind: EXTERNAL
  topic_id: API
  title: "A syscall handler cannot wait, so blocking reads belong in libc"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "sys_yield only calls set_need_resched and returns 0; the context switch is performed by __exception after the handler returns, when it checks need_resched and calls preempt_switch. Nothing inside a handler yields, and nothing that runs under a handler can, because the switch is deferred past the handler's return. Calling yield_now from inside a handler re-enters dispatch from within dispatch, which is the hazard the reference records as API-001."
  consequence: "A blocking socket read therefore cannot be implemented by looping inside read_at, however convenient that would be: the loop would never yield and would spin with the CPU. The wait has to be built where each attempt is its own syscall and the dispatcher returns between them, which is why userland/libc implements it in read and connect. The kernel's part is only to make the wait finite, by turning SO_RCVTIMEO into a wall-clock deadline kept on the socket inode rather than an elapsed time measured inside one call, which always read zero and could never fire. This split is also why the change cannot alter console or file reads: only fds registered as sockets take the retrying path."
  sources:
    - "kernel/src/syscall/handler.rs: sys_yield setting need_resched and returning 0"
    - "kernel/src/syscall/trap.rs: __exception checking need_resched after dispatch and calling preempt_switch"
    - "kernel/src/scheduler/mod.rs: yield_now invoking the Yield syscall"
    - "kernel/src/vfs/socket.rs: recv_deadline_ms and the deadline arithmetic in read_at"
    - "userland/libc/src/lib.rs: the retry loops in read and connect"
    - "Measurement on this bench 2026-12-10 (core-log entry 10)"
  verification: "Confirmed on hardware. Before the change a four-probe `ping` to 127.0.0.1 finished in 0.32 s, which is the signature of a single attempt per read, and `ping 1.1.1.1` had reported 100 percent loss for the life of the project. After moving the wait into libc and giving the kernel a real deadline, `ping 10.10.0.1` and `ping 1.1.1.1` each returned 4 of 4 replies with zero loss, `nslookup example.com` resolved through 8.8.8.8, and `curl` completed an HTTP round trip against a listener on the host, all on the flashed image."

- record_id: API-009
  kind: EXTERNAL
  topic_id: API
  title: "An unbound smoltcp UDP socket cannot send, and can_send does not say so"
  status: VERIFIED
  verified_date: 2026-12-10
  statement: "udp::Socket::send checks its own endpoint first and returns SendError::Unaddressable while that port is still zero, before it looks at buffer space. can_send, by contrast, only reports whether the transmit buffer is not full, so it answers true for a socket that cannot transmit at all."
  consequence: "A caller that creates a UDP socket and sends without binding gets Unaddressable, and this kernel's write_at treated that as a full or blocked buffer and fell through to WouldBlock, so the failure surfaced as a refused send rather than as an unbound socket. kernel/src/syscall/handler.rs now binds an ephemeral port when the socket is created, which is what makes `nslookup` work; a program is still free to bind its own port first, and the recorded local port is then the one it chose. The general lesson for future socket work is that can_send is not a liveness check on a UDP socket."
  sources:
    - "smoltcp 0.12.0 src/socket/udp.rs: send returning Unaddressable on a zero endpoint port, and can_send checking only the transmit buffer"
    - "kernel/src/syscall/handler.rs: the ephemeral bind in sys_socket and local_port recorded on the inode"
    - "kernel/src/vfs/socket.rs: write_at falling through to WouldBlock when send_slice fails"
    - "Measurement on this bench 2026-12-10 (core-log entry 10)"
  verification: "Revised 2026-12-11 (core-log entry 42): the same hazard was hit again by a new SNTP socket bound to port 0, where every request vanished with `clock_sntp_last: none` and eight attempts recorded, which is what the counter had to be added to see. Binding an explicit port fixed it. Found on hardware while validating the blocking-socket change: `nslookup example.com` printed 'failed to send query packet' even after reads blocked correctly, because the datagram was never transmitted. Reading udp.rs showed the check is on the socket's own endpoint, not on the buffer, which also corrected an earlier guess that can_send was the gate. After binding an ephemeral port at creation the same command resolved example.com through 8.8.8.8 on the flashed image."

- record_id: API-011
  kind: EXTERNAL
  topic_id: API
  title: "A GPIO pad drives only with IO_MUX MCU_SEL=1 and the GPIO-matrix output selector at 256"
  status: VERIFIED
  verified_date: 2026-12-12
  statement: "For a pad to carry the GPIO output latch on the ESP32-S3, its IO_MUX MCU_SEL field must select function 1, the GPIO function, which esp-hal 0.23.1 declares as GPIO_FUNCTION = AlternateFunction::_1, and its GPIO_FUNCn_OUT_SEL_CFG must select signal 256, the simple GPIO output, in a field nine bits wide. The registers are IO_MUX GPIO n at 0x6000_9000 + 4n with MCU_SEL at bits 14:12 and FUN_IE at bit 9, GPIO_FUNCn_OUT_SEL_CFG at 0x6000_4554 + 4n, and the output latches GPIO_OUT_W1TS and W1TC at 0x6000_4008 and 0x6000_400C for pins below 32 and 0x6000_4014 and 0x6000_4018 above."
  consequence: "kernel/src/drivers/gpio.rs writes IO_MUX_MCU_SEL_GPIO 1 and SIG_GPIO_OUT_IDX 256, and writes FUN_DRV and SLP_SEL to match esp-hal's init_output. The wrong values that preceded them were legal field values selecting something else -- OUT_SEL 128 is another peripheral's signal -- which is why every output write appeared to succeed while no pad moved, and why the SSD1351 on the Nano's carrier may never have been at fault. A peripheral output routed through the matrix differs from the GPIO case only in the OUT_SEL index, which is defined per signal and per SoC: the first LEDC low-speed channel is 73 on this part (core-log entry 74). FUN_IE must also be set for a read of an output pad to reflect the pad rather than return 0."
  sources:
    - "esp-hal 0.23.1 src/soc/esp32s3/gpio.rs line 57: pub(crate) const GPIO_FUNCTION: AlternateFunction = AlternateFunction::_1"
    - "esp-hal 0.23.1 src/gpio/mod.rs: init_output and init_input writing mcu_sel, fun_ie, fun_drv and slp_sel together"
    - "kernel/src/drivers/gpio.rs: IO_MUX_MCU_SEL_MASK, IO_MUX_MCU_SEL_GPIO, SIG_GPIO_OUT_IDX and the dump verb"
    - "Measurement on this bench 2026-12-11 (core-log entry 61)"
  verification: "Confirmed on this board by register comparison at core-log entry 61: the gpio dump verb printed mcu_sel=1 fun_ie=1 fun_wpu=0 fun_wpd=0 fun_drv=2 slp_sel=0 out_sel=256 oe=1 for a pin driven by esp-hal's Output and the identical fields for the same pin driven by the kernel, and the panel's CS, DC and RST then worked on the kernel driver. Revised 2026-12-12 (core-log entry 75): this record previously stated the opposite, that a pad drives with MCU_SEL=0 and OUT_SEL=128, from readings taken at entry 36; entry 61 showed that to be the broken configuration and corrected gpio.rs, but this record was not revised then."

- record_id: RNS-001
  kind: EXTERNAL
  topic_id: RNS
  title: "reticulum-rs-core is the only linkable Rust Reticulum crate, and it stops at the wire format"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Of the Reticulum implementations published to crates.io, only reticulum-rs-core 0.17.0 can be linked into this kernel. Its library target is named rns_core rather than reticulum_rs_core, and it declares `#![cfg_attr(not(feature = \"std\"), no_std)]`, so `default-features = false, features = [\"alloc\"]` builds for bare metal; its default `std` feature is what pulls getrandom and rand_core/std. It contains packet, identity, destination, hash, ratchets and the cryptographic primitives, and nothing else: Transport, Link, Resource, receipt and every interface live in reticulum-rs-transport, whose default `storage` feature depends on rusqlite and whose runtime is tokio. The `reticulum` 0.1.0 crate is std-only (tokio full, tonic, prost, getrandom), and `reticulum-sdk` 2.3.13 is likewise std, with getrandom 0.4, libc, bzip2 and tokio."
  consequence: "The kernel takes the core crate for identity, destination and packet serialisation, and implements transport, the announce table, the path table and the UDP interface itself in kernel/src/drivers/rns. Two consequences follow for any future agent. First, \"wire compatible\" cannot be established by inspection, because the crate ships no transport to compare against: the only accepted evidence is a foreign daemon. Second, the crate's licence is EPL-2.0 OR GPL-2.0-or-later and this project elects the GPL arm, so the combined work is GPL-3.0-or-later through the \"or later\" clause and carries no EPL obligation (see THIRD_PARTY.md)."
  sources:
    - "reticulum-rs-core 0.17.0 Cargo.toml and src/lib.rs: the `rns_core` lib name, the no_std cfg_attr, and the std feature list"
    - "reticulum-rs-transport 0.17.0 Cargo.toml: the rusqlite storage feature and the tokio dependency"
    - "reticulum 0.1.0 and reticulum-sdk 2.3.13 Cargo.toml manifests, read on this bench with cargo info"
    - "kernel/Cargo.toml: the pinned dependency and its comment; kernel/src/drivers/rns/mod.rs"
    - "Measurement on this bench 2026-12-11 (core-log entry 37)"
  verification: "Confirmed by building rather than by reading descriptions. A probe crate depending on reticulum-rs-core with default-features = false and alloc compiled for xtensa-esp32s3-none-elf under this project's build-std configuration, and `cargo tree -i` showed getrandom, libc and atomicwrites absent from the active graph even though they appear in Cargo.lock for other feature sets. The same dependency is in the shipped kernel, which builds and runs on the board."

- record_id: RNS-002
  kind: PROTOCOL
  topic_id: RNS
  title: "A destination hash is derived from a name hash and the identity hash, and is not the identity hash"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Reticulum derives three hashes that are easy to confuse. The identity hash is SHA-256 of the 64-octet public key (the 32-octet X25519 key followed by the 32-octet Ed25519 key) truncated to 16 octets. The name hash is SHA-256 of the dotted full name, app name then a period then the aspects, truncated to 10 octets. The destination hash is SHA-256 of the name hash followed by the identity hash, truncated to 16 octets. A destination is therefore addressed by a value that depends on both the key pair and the name it was registered under."
  consequence: "kernel/src/drivers/rns reports the two 16-octet values as separate fields, `ident` and `dest`, and never substitutes one for the other. This is not cosmetic: the T-Watch port printed the identity hash under the label `dest`, which made a working announce look like it was never sent and cost that project a full diagnostic cycle before a host-side recomputation showed the announce had been on the wire all along. The practical rule is that a self-report proves nothing: the figure has to be recomputed independently, from the identity hash, before it is trusted. Changing either the app name or the aspects changes the node's address."
  sources:
    - "RNS 1.5.7 (Python reference implementation) installed on this bench: Identity.from_bytes(...).hash and Destination(..., \"espressonode\", \"node\").hexhash"
    - "reticulum-rs-core 0.17.0 src/identity.rs and src/destination_parts/create_address_hash.rs: the identity and destination hash derivations"
    - "kernel/src/drivers/rns/mod.rs: APP_NAME, APP_ASPECTS, and the ident/dest split in render()"
    - "Measurement on this bench 2026-12-11 (core-log entry 37)"
  verification: "Confirmed three ways against one fixed key pair. reticulum-rs-core reported ident 47e7259bcb200efa46cfc0587b63a844 and dest 03877467a9f98f573c69ccb49b76a916. RNS 1.5.7 reported the same identity hash for the same key bytes, and computing SHA-256 of the 64-octet public key truncated to 16 reproduced it; computing SHA-256 of the name hash for espressonode.node followed by that identity hash truncated to 16 reproduced the destination. The same cross-check was then repeated on the board's own generated pair, ident 08eb8e85dfa718aa5aaaa45d0be6577d to dest 9b8c333faf166559285571508c3a1161, and matched. tools/tests/rns_tests.py pins both derivations as host tests."

- record_id: RNS-003
  kind: PROTOCOL
  topic_id: RNS
  title: "A single-destination announce is 167 bytes and its signature covers four fields"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "A Reticulum announce for a single destination is 167 octets on the wire. Two header octets carry the packet type in the low bits of the first, with hops in the second; the announce type is 1 and a freshly built packet has hops 0. Then come the 16-octet destination hash and one context octet, and then a 148-octet payload: the 64-octet public key, the 10-octet name hash, a 10-octet random blob, and a 64-octet Ed25519 signature. The signature is over the destination hash followed by the public key, the name hash and the random blob, in that order. The random blob is 5 random octets followed by a 5-octet big-endian unix timestamp, which is what orders announce freshness between peers."
  consequence: "The timestamp is why the clock is load-bearing rather than incidental: an announce built with an unset clock is formally valid and carries a 1970 timestamp, which a peer discards on freshness grounds. reticulum-rs-core refuses to build one at all in a no_std build until ratchets::set_time_override has been called, and that value is a constant rather than a callback, so it must be reinstalled as time advances. kernel/src/drivers/rns therefore defers its boot announce below 2020-01-01 instead of emitting a plausible-looking packet, and reports the deferral in /proc/net/rns rather than staying silent. The size is also a useful check on its own: 167 matched the packet length the T-Watch port recorded on the wire."
  sources:
    - "RNS 1.5.7 on this bench: the announce payload layout and the signed-field order"
    - "reticulum-rs-core 0.17.0 src/destination_parts/module_core.rs: announce(), including the 5 random plus 5 timestamp layout and the TimeSourceUnavailable error"
    - "kernel/src/drivers/rns/mod.rs: announce_packet, MIN_PLAUSIBLE_EPOCH_SECS and refresh_clock"
    - "Measurement on this bench 2026-12-11 (core-log entry 37)"
  verification: "Confirmed on a captured announce and on the board. The captured packet was 167 octets with flags 1, hops 0, the computed destination in the destination field, a 148-octet payload whose name hash equalled SHA-256 of espressonode.node truncated to 10, and a timestamp field of 1800000000 as injected. Its signature verified with a plain Ed25519 implementation over destination, public key, name hash and random blob, and failed when the destination was altered by one bit, so the field order is established by the check rather than assumed. On the board, /proc/net/rns reported last_announce_size 167 after `rns announce`, with last_announce_secs matching the time sntp had just set. tools/tests/rns_tests.py pins the layout, the timestamp offset and the signature verification."

- record_id: TOL-006
  kind: TOOLCHAIN
  topic_id: TOL
  title: "The nested userland build needs the esp toolchain's cargo first on PATH"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "kernel/build.rs invokes `cargo build --release --bin <name>` with current_dir set to userland/ once per binary in the APPS list. That nested invocation resolves `cargo` through PATH, not through the RUSTC the outer build was given, so whichever cargo is found there decides the toolchain for every userland binary."
  consequence: "When the rustup shim resolves first, the nested build fails while loading the workspace and reports that it cannot read a rust-src manifest for `std` under the pruned esp toolchain. The message reads like a dependency or rust-src problem and is really a PATH ordering one, which cost a build cycle here. The working environment is ~/esp-rust/esp-os/bin ahead of ~/.cargo/bin, RUSTC set to ~/esp-rust/esp-os/bin/rustc, and the xtensa GCC bin directory on PATH as well, because the userland link needs xtensa-esp32s3-elf-gcc. That directory is ~/.rustup/toolchains/esp/xtensa-esp-elf/<version>/xtensa-esp-elf/bin, and the version is whatever espup installed: it was esp-13.2.0_20240530 when this record was written and is esp-16.1.0_20260609 on this bench as of 2026-12-12, the only version present, so the directory must be listed rather than copied from here."
  sources:
    - "kernel/build.rs: the Command::new(\"cargo\") loop over APPS with current_dir(&uland)"
    - "userland/.cargo/config.toml: build-std for the userland workspace"
    - "Measurement on this bench 2026-12-11 (core-log entry 37)"
    - "Listing of ~/.rustup/toolchains/esp/xtensa-esp-elf on this bench 2026-12-12 (core-log entry 76)"
  verification: "Confirmed by the failure and then the cure in the same session: with only RUSTC set, the nested build panicked with the rust-src manifest error, and with ~/esp-rust/esp-os/bin first on PATH the same command completed and produced an image. The GCC requirement surfaced separately as `linker xtensa-esp32s3-elf-gcc not found` and was cleared by adding the Espressif toolchain bin directory. Revised 2026-12-12 (core-log entry 76): the GCC directory named here, esp-13.2.0_20240530, is no longer installed; the build of entry 76 used esp-16.1.0_20260609, so the record now names the path pattern and both versions rather than one version as the requirement."

- record_id: RNS-004
  kind: PROTOCOL
  topic_id: RNS
  title: "A path request goes to a PLAIN destination addressed by its name alone"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Reticulum registers the path request destination as a PLAIN destination named rnstransport.path.request. PLAIN destinations carry no identity, and their address is therefore the full hash of the 10-octet name hash with nothing appended, truncated to 16 octets; a SINGLE destination instead hashes the name hash together with an identity hash. The packet is a HEADER_1 DATA packet to a PLAIN address, so its flags byte is 0x08. The payload is the destination hash being asked for followed by a 16-octet request tag, and a node with transport enabled inserts its own identity hash between the two, making that payload 48 octets instead of 32."
  consequence: "kernel/src/drivers/rns/transport.rs computes this address at runtime from the name rather than embedding a constant, and logs it at boot, because a wrong address here produces packets that are well formed, broadcast, and answered by nobody -- a failure with no symptom other than silence. The tag also bounds the correct length: a parser that expects only the 16-octet hash will drop a real path request from any transport node."
  sources:
    - "RNS 1.5.7 Transport.py: path_request_destination as a PLAIN destination of rnstransport, path, request, and request_path's payload construction"
    - "RNS 1.5.7 Destination.py: Destination.hash, where a None identity leaves the address as the hash of the name hash alone"
    - "RNS 1.5.7 Packet.py: HEADER_1, DATA and PLAIN constants, and the flags byte layout"
    - "kernel/src/drivers/rns/transport.rs: path_request_dest, request_path and log_addresses"
    - "Measurement on this bench 2026-12-11 (core-log entry 38)"
  verification: "Confirmed by an independent computation and then on the board. Independent derivation of the name hash and the address in Python gave 6b9f66014d9853faab220fba47d02761, and the board's boot log printed the same value from its own code. tools/tests/rns_tests.py pins the derivation, the flags byte, the payload length for a client and for a transport node, and that a PLAIN address differs from a SINGLE address built from the same name."

- record_id: API-012
  kind: EXTERNAL
  topic_id: API
  title: "This kernel's Mutex is not reentrant, so a double lock is a reboot"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "kernel/src/arch/xtensa/sync.rs implements a Mutex that tracks its owner and panics with 'Kernel Mutex deadlock detected' when the same core locks it again while a guard is alive. Because the RTC watchdog is armed at stage 0 with a reset-system action (API-004), that panic does not merely stop the offending task: it reboots the board, and every counter and every in-memory table is lost with it."
  consequence: "Writing `STATE.lock().field = STATE.lock().field.saturating_add(1)` compiles cleanly and is a reset at run time, because the left-hand guard is still alive when the right-hand lock is taken. Four such expressions in the new Reticulum transport made every packet reception reboot the node, which presented as a receive path that never received anything: the counters that would have shown arrivals were wiped by the reboot that the arrival caused. The rule is to take one guard into a binding and use it, never to name the same lock twice in one expression. When a counter seems never to increment, check whether the event it counts is what kills the board before concluding the event never happened."
  sources:
    - "kernel/src/arch/xtensa/sync.rs: the owner check and the panic in Mutex::lock"
    - "kernel/src/drivers/rns/transport.rs: the corrected lock sites, and the note at the top of the module"
    - "Measurement on this bench 2026-12-11 (core-log entry 38)"
  verification: "Found by measurement, not by reading: with the double locks in place the board reported rx_datagrams 0 and announces_rx 0 after twenty-eight datagrams had provably been sent to its address, and the serial device re-enumerated as /dev/ttyACM1 rather than /dev/ttyACM0, which is the signature of a reset rather than of a quiet network. After taking one guard per update, the same traffic produced rx_datagrams 28, announces_rx 14, announces_bad 0 and a learned path, with no reset."

- record_id: RNS-005
  kind: PROTOCOL
  topic_id: RNS
  title: "A link handshake computes the link id before the keys, and the proof signs four fields"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "An initiator opens a link with a LINKREQUEST packet to the destination, whose payload is its ephemeral X25519 public key (32), its ephemeral Ed25519 public key (32) and three signalling octets. The signalling value packs the link MTU in 21 bits with the three-bit mode shifted above it, written big-endian without the leading octet, so MTU 500 in AES-256-CBC mode is 0x2001f4. The link id is SHA-256 of the packet's hashable part -- the flags byte with the header type cleared, then the hops onward -- with the signalling octets stripped, truncated to 16. Both sides then derive a 64-octet key with HKDF-SHA256 over the X25519 shared secret, salted with the link id and with no info. The responder proves the destination identity with an Ed25519 signature over link id, its own ephemeral public key, its signing public key and the signalling octets, and returns signature, its ephemeral public key and the signalling octets in a PROOF packet with context LRPROOF. That proof packet addresses the link id, not the destination hash, with destination type SINGLE."
  consequence: "kernel/src/drivers/rns/link.rs computes the link id and the key the same way, and its proof is addressed to the link id. Two mistakes this makes possible are worth naming. Addressing the proof to the destination hash produces a packet the initiator never matches, and the failure looks like a dropped packet rather than a wrong field. Using the destination's X25519 key instead of a fresh ephemeral one breaks forward secrecy and also changes the derived key on one side only, so the proof verifies and every later packet fails to decrypt -- a failure that appears a step later than the mistake. The signalling octets must be stripped before hashing or the two sides compute different link ids, which is the same silent mismatch."
  sources:
    - "RNS 1.5.7 Link.py: __init__ request_data, link_id_from_lr_packet, handshake, prove, signalling_bytes and mode_from_lp_packet"
    - "RNS 1.5.7 Packet.py: get_hashable_part, and the LRPROOF branch of pack that writes the link id into the destination field"
    - "RNS 1.5.7 Cryptography/HKDF.py: hkdf taking the salt as the HMAC key over the shared secret"
    - "kernel/src/drivers/rns/link.rs: handle_request, link_id_for, signalling_bytes and token_decrypt"
    - "Measurement on this bench 2026-12-11 (core-log entry 39)"
  verification: "Confirmed by interoperability on hardware. An RNS 1.5.7 initiator on the host established a link to the board's destination and reported status ACTIVE with an RTT of 0.28 s and MTU 500, which cannot happen unless the proof signature verified over the fields as stated. The board's own counters agree: link_requests_rx 3, link_requests_bad 0, link_proofs_tx 3 and link_decrypt_fail 0, with a live row reading `mtu 500`. The host held the link for over 45 seconds and it stayed ACTIVE, then closed and the board's links_live returned to 0. tools/tests/rns_tests.py pins the signalling encoding at two MTUs and the link-id derivation against a fixed packet, including that the signalling octets are excluded and that clearing the header-type bits does not change the id."

- record_id: RNS-006
  kind: PROTOCOL
  topic_id: RNS
  title: "A link packet is AES-256-CBC with PKCS7 and an HMAC-SHA256 tag"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Once a link is established, each packet is carried in a Token: a 16-octet random IV, the plaintext encrypted with AES-256-CBC under PKCS7 padding, and an HMAC-SHA256 over the IV and ciphertext appended as a 32-octet tag. The 64-octet derived key is split so the first 32 octets key the HMAC and the second 32 key AES. The construction is Fernet with the version and timestamp fields removed, which Reticulum strips to save overhead and to avoid leaking initiator metadata. The tag must be verified before decrypting, and PKCS7 always appends a full block, so a block-aligned or empty payload still produces ciphertext."
  consequence: "kernel/src/drivers/rns/link.rs implements this in token_encrypt and token_decrypt, and it is a different cipher family from the SSH layer above it: SSH here negotiates chacha20-poly1305 or AES-GCM, both AEAD with an implicit tag, while a Reticulum link is CBC plus a separate HMAC. The order matters in one direction only -- verify the tag first, then decrypt -- and doing it the other way exposes a padding oracle. Four contexts travel unencrypted and must not be passed to the token: keepalive, LRPROOF, resource proof and cache request. A keepalive in particular carries no payload, so treating it as a token would fail the tag check and, if that failure were counted as a link error, would tear down a healthy link on its own timer."
  sources:
    - "RNS 1.5.7 Cryptography/Token.py: encrypt and decrypt, the 32/32 key split, and the Fernet derivation with version and timestamp removed"
    - "RNS 1.5.7 Packet.py: the pack branches that leave KEEPALIVE, LRPROOF, resource proof and cache request unencrypted"
    - "RNS 1.5.7 Link.py: encrypt and decrypt delegating to Token over the derived key"
    - "kernel/src/drivers/rns/link.rs: token_encrypt, token_decrypt, and the keepalive and link-close branches in handle_link_packet"
    - "Measurement on this bench 2026-12-11 (core-log entry 39)"
  verification: "Confirmed in the decrypt direction on hardware and in the encrypt direction against the reference. The board decrypted the initiator's LRRTT packet after every link, nine octets of msgpack float64 for the reported RTT, with link_decrypt_fail reading 0 across three links, which requires the HMAC to verify and the CBC padding to unpad correctly. The encrypt direction was checked against Python's own cryptography primitives in tools/tests/rns_tests.py, which builds a token with the documented layout, verifies the tag, decrypts it and recovers the plaintext, and asserts that a flipped tag byte fails. What this does not establish: the board has not yet sent an encrypted packet, because nothing on its side speaks application data over a link until the LXMF cycle; every packet it emits on a link so far is a proof or a keepalive, both unencrypted."

- record_id: RNS-007
  kind: PROTOCOL
  topic_id: RNS
  title: "An LXMF message is four fields, and its signature covers its own hash"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "An LXMF message is the destination hash (16), the source hash (16), an Ed25519 signature (64) and a msgpack payload. The payload is a four-element array: timestamp, title, content and fields. Title and content are byte strings rather than text, and fields is a map. Both hashes are destination addresses -- the `lxmf.delivery` address of each end -- not identity hashes, which matters because a reply has to be addressed to the source address while the encryption salt comes from the source identity, and only the public key connects the two. The signature covers destination, source and payload, and then the sha256 of those three concatenated: `signed = dest + source + payload + sha256(dest + source + payload)`. An opportunistic delivery prepends the destination hash to the packet plaintext, since the packet's own destination field already carries it."
  consequence: "kernel/src/drivers/rns/lxmf.rs implements this in Message::unpack and build_opportunistic. Three consequences were paid for on hardware. The hashes are addresses, so a reply addresses msg.source directly and derives the sender's identity hash from its announced public key rather than from the message. The signature covers its own hash, so a validator that signs only the prefix fails on every message. And the public key a reply needs comes only from an announce, so a peer that messages without ever announcing can be read but not answered, which is why the node records `no public key for sender; reply skipped` rather than failing silently."
  sources:
    - "LXMF 1.2.1 LXMessage.py: pack, unpack_from_bytes and the signed_part construction"
    - "LXMF 1.2.1 LXMRouter.py: delivery_packet, which prepends the destination hash for opportunistic delivery"
    - "kernel/src/drivers/rns/lxmf.rs: Message::unpack, handle_link_message, build_opportunistic"
    - "Measurement on this bench 2026-12-11 (core-log entry 40)"
  verification: "Confirmed by interoperability on hardware against LXMF 1.2.1 and RNS 1.5.7. A message sent DIRECT over a link reached the board, was parsed with its content intact, and the board's reply arrived in the client's delivery callback reading `espressonode received: hello from the bench (re: test)`. The signature path is exercised by the same exchange: the reply the client accepted is signed by the board and validated by LXMF's own unpack, and an inbound message is only reported `verified=true` when its signature checks against the sender's announced key, which was observed once announces were flowing. Duplicate suppression was added after the first run produced four identical replies for one message: `lxmf_messages_rx` now reads 1 with `lxmf_duplicates` 3 and `lxmf_replies_tx` 1 for the same traffic."

- record_id: RNS-008
  kind: PROTOCOL
  topic_id: RNS
  title: "An announce payload is 148, 180 or 189 octets, and the signature covers all of it"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "A single-destination announce payload is the public key (64), the name hash (10) and a random blob (10), then optionally a ratchet (32), then the signature (64), then optionally application data of any length. That gives 148 octets with neither option, 180 with a ratchet, and 189 with a ratchet plus nine octets of app data, which is the shape an LXMF router sends because it enables ratchets and carries a display name. The signature covers the destination hash, the public key, the name hash, the random blob, the ratchet if present, and the application data if present. A packet carries a context flag when a ratchet is present."
  consequence: "kernel/src/drivers/rns/transport.rs derives both the signature offset and the signed material from the payload length rather than assuming the simple shape. Assuming 148 rejected every announce from an LXMF router with 'announce signature invalid', and omitting the application data from the signed material rejected them again after the ratchet was handled -- two separate failures with the same symptom, which is why both are recorded here rather than as one. The ratchet is also the shape a peer's announce takes when it will encrypt to us using a ratchet, though decryption falls back to the plain identity key when ratchet decryption fails, so a reply encrypted to the public key still arrives."
  sources:
    - "RNS 1.5.7 Destination.py: announce(), the signed_data and announce_data construction, and the context flag set when a ratchet is present"
    - "Measurement on this bench 2026-12-11: a captured lxmf.delivery announce, 208 octets on the wire with a 189-octet payload, signature at offset 116"
    - "kernel/src/drivers/rns/transport.rs: ANN_PUBKEY, ANN_NAME_HASH, ANN_RANDOM, ANN_SIG, ANN_RATCHET_LEN and validate_announce"
    - "Measurement on this bench 2026-12-11 (core-log entry 40)"
  verification: "Confirmed by capturing a real announce and verifying it three ways before changing any code. The capture was 208 octets with flags 0x21, a 189-octet payload, its name hash and public key reproducing the destination it was addressed to, and its signature verifying with a plain Ed25519 implementation only over destination, public key, name hash, random blob, ratchet and app data -- and failing over every layout that omitted the ratchet or the app data. After the fix the board reported announces_rx 9 with announces_bad 0. tools/tests/rns_tests.py pins the four payload shapes and their signature offsets, including the observed capture."

- record_id: RNS-009
  kind: EXTERNAL
  topic_id: RNS
  title: "No MessagePack crate links into this kernel, so the codec is local"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Every MessagePack crate reachable from crates.io fails to build for this target for one of two reasons. `rmp` depends on `num-traits` without disabling its default `std` feature, and because Cargo unifies features across the graph a dependent cannot turn it off: the build fails inside num-traits on a literal `extern crate std`. `rmp-serde` and `lxmf-wire` additionally pull `serde_json`. Naming `num-traits` with `default-features = false` in the dependent manifest does not help, because unification takes the union and `rmp` asks for `std`."
  consequence: "kernel/src/drivers/rns/msgpack.rs implements the subset LXMF needs -- arrays, maps, strings, binary, integers, floats and nil -- in about four hundred lines. The decoder is bounded by a nesting depth and rejects a declared length larger than the bytes remaining, so a corrupt or hostile buffer cannot recurse or allocate its way into a fault. The general lesson repeats one already recorded for the SSH layer: an ecosystem crate being plausible is not the same as it linking here, and the way to find out is to build it for the target rather than to read its feature list."
  sources:
    - "cargo info rmp 0.8.15 and num-traits 0.2.19: the default `std` feature and its `std = []` definition"
    - "A probe crate depending on rmp and rmpv with default-features = false, built for xtensa-esp32s3-none-elf, failing in num-traits src/lib.rs line 23 on `extern crate std`"
    - "kernel/src/drivers/rns/msgpack.rs: Value, Encoder, Decoder and the depth and length bounds"
    - "Measurement on this bench 2026-12-11 (core-log entry 40)"
  verification: "Confirmed by building rather than by inspection: the probe failed with E0463 `can't find crate for std` pointing at num-traits, both before and after naming num-traits with default-features = false in the dependent manifest. The replacement codec is checked against RNS's own umsgpack in tools/tests/rns_tests.py, which pins the exact encoding of an LXMF payload and round-trips six shapes including an empty map, a 200-octet body and an integer-keyed field."

- record_id: RNS-010
  kind: PROTOCOL
  topic_id: RNS
  title: "An LXMF delivery announce carries display name, stamp cost and functionality"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "An LXMF delivery destination announces with application data that is a three-element msgpack array: the display name as a bin, the stamp cost the peer must pay or nil, and a list of supported functionality flags in which SF_COMPRESSION is 0x00 and is the only flag LXMF 1.2.1 defines. A client renders element 0 as the contact name, and reads element 1 through `stamp_cost_from_app_data`, which returns None for an absent, empty or unparseable blob rather than raising. The blob is part of the signed announce, so the name binds to the identity key."
  consequence: "kernel/src/drivers/rns/lxmf.rs encodes this in DISPLAY_NAME and both announce paths, and it matters twice over. Without any app data a node is still discoverable, because the announce handler swallows a parse failure and returns no stamp cost -- but it is discoverable with no name, so a client shows a hex address and an operator has nothing to recognise. With the blob present the name travels, signed, in the same packet that publishes the address. The nil stamp cost is deliberate: advertising a cost this node cannot enforce would have peers compute stamps for nothing."
  sources:
    - "LXMF 1.2.1 LXMRouter.py: get_announce_app_data, which packs [display_name, stamp_cost, supported_functionality]"
    - "LXMF 1.2.1 LXMF.py: SF_COMPRESSION and stamp_cost_from_app_data, including its tolerance of an empty blob"
    - "LXMF 1.2.1 Handlers.py: LXMFDeliveryAnnounceHandler, whose aspect filter is lxmf.delivery"
    - "kernel/src/drivers/rns/lxmf.rs: DISPLAY_NAME, announce and pump"
    - "Measurement on this bench 2026-12-11 (core-log entry 41)"
  verification: "Confirmed by capture and by the reference parser. The board's announce app data captured on the wire was 93c40c457370726573736f4e6f6465c09100, which RNS's umsgpack decodes to [b'EspressoNode', None, [0]] and LXMF.stamp_cost_from_app_data answers None for. A test client that registers LXMF''s own LXMFDeliveryAnnounceHandler -- the class Sideband uses, filtered on lxmf.delivery -- received the announce and reported that exact blob, which is the same code path a graphical client runs. The board reaches the delivery destination in RNS storage afterwards, recalled by its address with identity hash 08eb8e85dfa718aa5aaaa45d0be6577d. tools/tests/rns_tests.py pins the encoding octet by octet, including that the name is a bin rather than a str and that the stamp cost is nil."

- record_id: RNS-011
  kind: PROTOCOL
  topic_id: RNS
  title: "Link-addressed packets use destination type LINK, and a proof sent as SINGLE is dropped"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "The destination type lives in bits 2 and 3 of the flags octet: 0x00 SINGLE, 0x01 GROUP, 0x02 PLAIN, 0x03 LINK. RNS's own get_packed_flags writes LINK for any packet whose destination is a link, and its inbound proof handler attaches a proof to the originating link only inside a branch guarded by `if packet.destination_type == RNS.Destination.LINK`. A delivery proof addressed to a link id but stamped SINGLE therefore parses, carries the right link id and verifies, and is discarded for want of that branch."
  consequence: "kernel/src/drivers/rns/link.rs stamps DEST_LINK on every link-addressed packet: the delivery proof, the link-request proof and the keepalive. The omission produced exactly the symptom the operator reported: a client showing a message as sent but not delivered, with the board's own counters proving the message had arrived and a reply had gone out. The general rule is that a link id in the destination field implies destination type LINK, and that a field RNS branches on cannot be treated as cosmetic."
  sources:
    - "RNS 1.5.7 Packet.py: get_packed_flags, which ORs RNS.Destination.LINK into bits 2 and 3 for a link destination"
    - "RNS 1.5.7 Transport.py: the PROOF branch, where `if packet.destination_type == RNS.Destination.LINK` is what attaches the proof to active_links_map"
    - "kernel/src/drivers/rns/link.rs: DEST_LINK, delivery_proof, send_keepalive and handle_request"
    - "Measurement on this bench 2026-12-11 (core-log entry 42)"
  verification: "Confirmed by the operator against Sideband: before the change a message reached the board and was answered while the client stayed at 50 percent sent-but-not-delivered, and after it the message completed. The diagnosis was by reading RNS's dispatch against the board's counters, because Sideband held port 4242 and a scripted client could not reproduce the fault; the operator's test is the acceptance evidence, and it is recorded as such."

- record_id: RNS-012
  kind: PROTOCOL
  topic_id: RNS
  title: "A reply needs the sender's announced public key, which a link-only peer never publishes"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "An LXMF message names its source by destination address, not by identity, and encrypting a reply to that peer requires its 64-octet identity public key. A Reticulum announce is the only message that carries one. A peer that opens a link to this node and sends a message without ever announcing therefore produces a message this node can read and verify but cannot encrypt an answer to, because there is no key on file."
  consequence: "kernel/src/drivers/rns/lxmf.rs answers only when a key was heard, and otherwise records `no public key for sender; reply skipped` rather than failing silently or sending to a wrong address. That is honest but incomplete for a graphical client, which may connect and send in one gesture without announcing first. The available return path is the link the peer opened: a reply could travel back over that link, where the link's own derived key does the encryption and no identity key is needed. That is the next change rather than a defect in what is here."
  sources:
    - "LXMF 1.2.1 LXMessage.py: the message source is a destination address"
    - "RNS 1.5.7 Identity.py: decrypt and encrypt, both keyed on the identity rather than the destination"
    - "kernel/src/drivers/rns/lxmf.rs: finish_message's peer_pubkey lookup and the skip path"
    - "Measurement on this bench 2026-12-11 (core-log entry 42)"
  verification: "Observed on hardware: after a Sideband session in which the operator confirmed delivery, /proc/net/rns read lxmf_messages_rx 2 with lxmf_last_content `test send` and lxmf_replies_tx 0, and the reason was recorded as `no public key for sender; reply skipped`. Delivery itself is not in question -- the operator saw the message complete -- so this is the reply path only, and it is recorded as a known limitation with the link-based fix named rather than left to be rediscovered."

- record_id: RNS-013
  kind: BOARD
  topic_id: BRD
  title: "No discrete RTC, but the receiver's clock holds time and sets the node at boot"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "The fitted board carries no discrete real-time clock chip. It does have one inside the GNSS receiver at I2C 0x10: that part reports UTC and the date in its RMC sentences with status V, meaning no position fix, so its clock is battery-backed and keeps running while the board is off. The kernel's own wall clock is the boot-time counter plus an offset that starts at zero, which reads 1970 until a source sets it. A Reticulum announce embeds a unix timestamp, and this project refuses to publish one it knows to be wrong."
  consequence: "Without a source the node is silent: /proc/net/rns shows `announces_built: 0` and `last_error: clock unset`, and a client cannot discover it however healthy the network is. That is what happened after the operator rebooted machine and board together, and it looked like a network fault. Two sources now exist and are ranked in `kernel/src/drivers/clock.rs`: the receiver, which needs no network, and SNTP, which needs DHCP and an address rather than a name because this kernel has no resolver in the net path. The clock reports its source, the reading it was set from and its age, so the state is visible rather than inferred."
  sources:
    - "kernel/src/arch/xtensa/timer.rs: SYSTEM_TIME_OFFSET_US and uptime_ms"
    - "kernel/src/syscall/handler.rs: sys_settimeofday, which stores the offset"
    - "kernel/src/drivers/ntp.rs: the SNTP client, its schedule and its counters"
    - "kernel/src/drivers/gps.rs: RMC parsing and the receiver's time"
    - "kernel/src/drivers/clock.rs: Source, submit and the ranking"
    - "Measurement on this bench 2026-12-11 (core-log entries 42, 47 and 48)"
  verification: "Confirmed on hardware in both directions. After a reboot with no clock, /proc/net/rns read `announces_built: 0`, `last_error: clock unset`; the same board after a time source landed announced unattended. Revised 2026-12-11 (core-log entry 42): the SNTP client set the clock itself and reported `[ntp] clock set to 1797016130 (unix)` and `clock_sntp: synced` on its first attempt. Revised 2026-12-11 (core-log entry 47): the model became a ranked ladder. Revised 2026-12-11 (core-log entry 48): with the antenna connected the receiver reaches a fix and outranks SNTP, confirmed as `clock_source: gps_fix`, `clock_rank: 3` and `gnss_fix: yes`, with the board one second from the host clock."

- record_id: RNS-014
  kind: PROTOCOL
  topic_id: RNS
  title: "An LXMF client asks for telemetry in FIELD_COMMANDS and reads it from FIELD_TELEMETRY"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Commands travel in LXMF field 0x09 as a list of single-key dicts, one command each, keyed by Sideband's command ids: TELEMETRY_REQUEST 0x01, PING 0x02, ECHO 0x03, and SIGNAL_REPORT 0x04. The answer goes back in field 0x02 as a telemetry map keyed by sensor ids: TIME 0x01, LOCATION 0x02, PRESSURE 0x03, TEMPERATURE 0x07, HUMIDITY 0x08, MAGNETIC_FIELD 0x09, INFORMATION 0x0F, RAM 0x14, NVM 0x15 and RNS_TRANSPORT 0x19. A reply that carries telemetry leaves the message content empty, because a client renders a message with body text as a chat message rather than as telemetry. The field value must itself be msgpack-encoded bytes wrapping the map; a bare map is parsed by the outer decoder into a dict and rejected with 'packed data must be type bytes'."
  consequence: "kernel/src/drivers/rns/lxmf.rs parses the command list and answers ping, echo and a telemetry request, and it also answers free text, because a chat client's message arrives in the content with no command field at all and a node that only understood commands would look offline to whoever typed at it. The sensor ids are Sideband's, not this project's, so they are constants with the registry id beside each one rather than bare numbers; changing any of them silently breaks the panel without breaking delivery."
  sources:
    - "TinyNode .ai/core-reference.md LXMF-007, LXMF-008, LXMF-009, LXMF-010 and the vendored microLXMF"
    - "TinyNode ports/nanoesp32/main/node.cpp: parse_commands, telemetry_pack and lxmf_send_telemetry"
    - "kernel/src/drivers/rns/lxmf.rs: FIELD_COMMANDS, FIELD_TELEMETRY, CMD_*, SID_*, parse_commands, telemetry_map and telemetry_field"
    - "Measurement on this bench 2026-12-11 (core-log entry 43)"
  verification: "The field registry and the command ids are taken from TinyNode's own records and code rather than guessed, and this project's telemetry map is built with the same sensor ids. What is confirmed on this bench so far is the map's construction and content: /proc/net/rns reports the sensor readings that feed it, and tools/tests/rns_tests.py pins the bin-wrapped encoding, the field id, and the fact that a bare map would lose its header. The round trip through a graphical client's telemetry panel is not yet exercised, so the panel rendering is unproven here even though the wire format matches."

- record_id: RNS-015
  kind: PROTOCOL
  topic_id: RNS
  title: "A reply may travel back over the link the peer opened, needing no identity key"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "An LXMF message names its source by destination address, and encrypting an opportunistic reply to that address requires the peer's 64-octet identity public key, which only an announce carries. A peer that opens a link and sends without announcing publishes no key. The link itself is the alternative: it already holds a 64-octet derived key agreed during the handshake, so a reply encrypted with that key needs no identity lookup and no path table entry."
  consequence: "kernel/src/drivers/rns/lxmf.rs chooses its return path explicitly rather than assuming one is available: a message that arrived over a link is answered on that link, and only a message that arrived as an opportunistic packet falls back to the sender's announced key. That closes the case a graphical client hits when it connects and sends in one gesture, which previously produced 'no public key for sender; reply skipped' while the message itself arrived and was read."
  sources:
    - "RNS 1.5.7 Link.py: the derived key from X25519 and HKDF, and encrypt/decrypt delegating to Token"
    - "kernel/src/drivers/rns/link.rs: send_encrypted and is_active"
    - "kernel/src/drivers/rns/lxmf.rs: enum Return, build_reply and handle_link_message"
    - "Measurement on this bench 2026-12-11 (core-log entry 43)"
  verification: "Confirmed by inspection of the two paths against the reference and by the failure that motivated it: before this change the board recorded `no public key for sender; reply skipped` with lxmf_messages_rx counting the arrival, which is the exact case the link path exists for. The link path itself is exercised at the transport level -- a link establishes and carries encrypted payloads in both directions -- but a full round trip of a reply over a link to a graphical client is not yet observed, so what is established here is the design and the reason, not a completed conversation. Revised 2026-12-11 (core-log entry 44): the link path now carries a reply end to end -- an LXMF client received `pong (re: probe)` over the link it had opened -- but only once the reply waits for the peer's LINKIDENTIFY, because a client wires its reply callback after the delivery proof rather than when it opens the link (RNS-016). A reply sent immediately decrypted correctly and was discarded."

- record_id: RNS-016
  kind: PROTOCOL
  topic_id: RNS
  title: "A reply must wait for the peer's LINKIDENTIFY, which follows the delivery proof"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Opening a link does not make a client ready to receive on it. An LXMF router that sends a DIRECT message wires its reply handling in a backchannel step that runs from its outbound-concluded handler, which fires when the delivery proof arrives, and that step calls identify() on the link before registering the packet callback. The identify travels as a LINKIDENTIFY packet with context 0xFB. A reply that arrives before that identify is decrypted successfully and then dropped, because the link's packet callback is still unset."
  consequence: "kernel/src/drivers/rns/lxmf.rs holds a reply until its link has seen an incoming 0xFB, falling back to a timer so a peer that answers a proof without identifying is still served. Sending immediately is what this node did first, and the failure is invisible from the sender side: the reply is built, encrypted, transmitted, decrypted by the peer and discarded, with lxmf_replies_tx counting it and nothing logged anywhere. On a slow link such as LoRa the natural airtime hides the race; on a local UDP interface the reply can beat the peer's own setup by milliseconds. The general lesson is that a delivery proof means the message was accepted, not that the sender's link is ready to be answered on."
  sources:
    - "LXMF 1.2.1 LXMRouter.py: outbound_concluded's backchannel block, which calls direct_link.identify() and then delivery_link_established()"
    - "LXMF 1.2.1 LXMRouter.py: delivery_link_established, which is what sets the link's packet callback"
    - "RNS 1.5.7 Packet.py: LINKIDENTIFY = 0xFB"
    - "kernel/src/drivers/rns/link.rs: CONTEXT_LINKIDENTIFY and its branch"
    - "kernel/src/drivers/rns/lxmf.rs: peer_identified, queue_delayed and take_due_delayed"
    - "Measurement on this bench 2026-12-11 (core-log entry 44)"
  verification: "Found by instrumenting the client rather than the board. A probe that hooks Link.__receive showed the reply arriving with decrypt ok=True, its plaintext beginning 30 46 20 c9 -- a four-element array header and a float64 timestamp -- while has_cb=False, and Link.set_packet_callback printed after it. With replies gated on the 0xFB the same probe parsed the reply as pong (re: probe), and a telemetry request returned a map carrying TIME, INFORMATION, RAM, PRESSURE, TEMPERATURE and MAGNETIC_FIELD with readings matching what the board reports in /proc/net/rns."

- record_id: RNS-017
  kind: PROTOCOL
  topic_id: RNS
  title: "The source field is the sender's delivery address, not its identity hash"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "An LXMF message carries a destination address and a source address, both 16 octets, and both hold an `lxmf.delivery` destination address. A node's delivery address is derived from its identity hash but is a different value: SHA-256 of the name hash of lxmf.delivery followed by the identity hash, truncated to 16. Encryption to that node is still salted with its identity hash, because encryption targets the identity rather than the address."
  consequence: "kernel/src/drivers/rns/lxmf.rs fills the source field with address(), the node's own delivery address, and refuses to build a message before that address exists. The two values look interchangeable -- same length, same key pair, one derived from the other -- and they are not. With the identity hash in the source field the reply was delivered, decrypted and parsed, and the client could not attribute it to a sender it knew: in the operator's words it arrived from a different address than the one the message had been sent to. The signature still verified, because the same key signed it, which is why nothing raised an error anywhere."
  sources:
    - "LXMF 1.2.1 LXMessage.py: pack, where source_hash comes from the source Destination rather than from its identity"
    - "RNS 1.5.7 Destination.py: Destination.hash, the name-hash-plus-identity derivation"
    - "kernel/src/drivers/rns/lxmf.rs: address(), and the source field in pack_message"
    - "Measurement on this bench 2026-12-11 (core-log entry 45)"
  verification: "Found by the operator reading the source address in the client, and confirmed on the wire afterwards. A probe that sends ping and inspects the reply reports content pong (re: probe), source_hash cf9410107ffdb40cfd2531f168025440 against the expected value, and signature_validated True; before the fix the same probe parsed the same reply with 08eb8e85 in that field. tools/tests/rns_tests.py pins that the delivery address differs from the identity hash and that this board's pair derives one from the other, so a future change that collapses them fails a test rather than a conversation."

- record_id: RNS-018
  kind: PROTOCOL
  topic_id: RNS
  title: "Authentication is not authorisation, and the node fails closed"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "A Reticulum message carries an Ed25519 signature over its contents, which proves the sender holds a private key and nothing else. Any party can generate a keypair, announce a destination and send, so a verified signature is evidence of identity rather than of welcome. Authorisation is therefore a decision the receiving node makes, and it cannot be derived from the protocol. kernel/src/drivers/rns/allow.rs holds that decision in one place with three states: closed when nothing is stored or nothing valid parses, open only when an operator sets it explicitly, and a list of identity hashes each carrying a uid."
  consequence: "The gate is checked per message rather than per link, so a link cannot outlive its authority: a peer authorised when it opened a link is re-checked when it sends. Refusal happens before anything is read out of the message and before any state is kept from it, because answering an unvetted peer at all would confirm the node is present. A peer that never announced publishes no public key, so it has no identity this node can recognise and is refused by the same lookup that would have skipped its reply -- unknown is not the same as trusted. This project fails closed where the T-Watch fails open: there the absence of the list meant every peer was allowed, because builds before it had no list and the change had to be compatible; here a fresh flash is quiet and the serial console is the way in. Entries carry a uid so authorisation reuses the kernel's privilege separation, though nothing this node answers today is privileged, so the uid is carried and reported rather than enforced."
  sources:
    - "tinydesk-twatch ports/twatchultra/main/reti.cpp: the s_allow table, allow_init, identity_allowed, and the note that Reticulum proves who connected while nothing decides whether that identity is welcome"
    - "tinydesk-twatch ports/twatchultra/main/rnshd.cpp: the per-message enforcement point and its refusal path"
    - "kernel/src/drivers/rns/allow.rs: Grant, permits, add, remove, set_open and the NVS record"
    - "kernel/src/drivers/rns/lxmf.rs: authorise, and its call at the top of finish_message"
    - "Measurement on this bench 2026-12-11 (core-log entry 49)"
  verification: "Confirmed on hardware. A freshly flashed board reports `allow_mode: closed` and `allow_entries: 0`, so an unlisted peer is refused by default; adding an identity with `rns allow` moves it to `allow_mode: list` with the entry and its uid shown, and that survives a reset with the entry intact; `rns disallow` returns it to closed with no entries. The storage checksum has a host test that flips one octet and expects detection, and the 32-hex parser is tested against short, non-hex and uppercase input, because an entry that parsed to the wrong identity would grant the wrong peer."

- record_id: RNS-019
  kind: PROTOCOL
  topic_id: RNS
  title: "RMC position is ddmm.mmmm with a hemisphere, and the SHT4x needs a settling delay"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "An NMEA RMC sentence carries latitude as ddmm.mmmm followed by N or S, and longitude as dddmm.mmmm followed by E or W. The degrees and decimal minutes are concatenated with no separator, so the split depends on the field: latitude has two degree digits and longitude three. Position is only meaningful when the status field is A; with V the receiver reports its last known or zeroed values. Separately, the SHT4x at I2C 0x44 is command-driven and needs up to 8.3 ms between a high-precision measure command (0xFD) and the read of its six-octet reply, which it NACKs if the read arrives early."
  consequence: "kernel/src/drivers/gps.rs gained nmea_degrees and now returns latitude and longitude only when the fix is valid, because writing a position without one into telemetry would be a plausible lie rather than a missing value. kernel/src/drivers/sensors.rs gained the SHT4x humidity reader, which supplies SID_HUMIDITY 0x08 -- the one measurement the BMP581 cannot make -- and verifies both CRC-8 words before believing either number. The delay matters because the failure is silent: without it the command is accepted, the read is refused, and the field simply reports absent, which looks like a missing sensor rather than a timing fault. Both facts were found by running the code rather than by reading a datasheet first."
  sources:
    - "NMEA 0183 RMC sentence layout: time, status, latitude, N/S, longitude, E/W, speed, course, date"
    - "Sensirion SHT4x datasheet: measure command 0xFD, maximum measurement duration 8.3 ms, CRC-8 polynomial 0x31"
    - "kernel/src/drivers/gps.rs: nmea_degrees, TimeReading and last_fix"
    - "kernel/src/drivers/sensors.rs: sht4x_humidity, delay_us and crc8"
    - "Measurement on this bench 2026-12-11 (core-log entry 50)"
  verification: "Confirmed on hardware. The board reports `gnss_position: 33.293780,-111.881018`, which is a location in Arizona and consistent with the project's America/Phoenix timezone, and it moves slightly between samples as a fix refines. `sensors_humidity` reads 33.36 percent against `sensors_temperature` 26.25 from the BMP581. Before the delay was added the humidity field reported `-` while temperature and pressure both worked, which is the silent-NACK symptom described above; with a 9 ms settle both CRCs verify and the value appears. tools/tests/rns_tests.py pins the two-digit against three-digit split, the sign convention, the rejection of minutes at or above sixty, and that an unknown hemisphere is refused. Revised 2026-12-11 (core-log entry 51): a refusal is now reported on the local console with the peer hash and the command that allows it, rate limited so a persistent peer cannot fill the console. Silence is still what the peer receives, because answering an unvetted sender confirms the node is present; the asymmetry is the point. Revised 2026-12-11 (core-log entry 52): the operator confirmed the round trip from Sideband itself -- `hello` answered and telemetry rendered -- with the board reporting `lxmf_messages_rx: 2`, `lxmf_replies_tx: 2` and `lxmf_telemetry_tx: 2` against a single allowlist entry, the client's own identity."


- record_id: TOL-007
  kind: TOOLCHAIN
  topic_id: TOL
  title: "Wall time is a ranked ladder, and only one module may move it"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "Every wall-clock reading is `uptime + anchor + slew(now)`. `kernel/src/drivers/clock.rs` owns both terms and is the only place time enters the system. Sources are ranked: GpsFix 3, Ntp 2, GpsRtc 1, Unset 0. Four rules apply to every submission. A source of lower rank than the current one is refused, so an SNTP reply cannot displace a position fix. Time never jumps backwards. A correction larger than five seconds is stepped forward; anything smaller, in either direction, is slewed over a window of sixty seconds per second of correction, a rate of 1/60 real time. The source, the reading it was set from, its age and the counters for corrections and steps are published in /proc/net/rns."
  consequence: "Concentrating this in one module is what makes the rules enforceable rather than advisory: before it, SNTP wrote the offset directly, `settimeofday` wrote it directly, and nothing prevented either from moving the clock backwards or being overwritten by a worse source. Readers were also spread across four call sites that each recomputed `uptime + offset`, so a correction model with a slew term could not have been introduced without changing all of them. FAT timestamps, `gettimeofday` and Reticulum announce timestamps now all read the same function. The slew rate has a compile-time assert: a slew faster than half of real time could stall or reverse the clock, which would defeat the no-backwards rule it exists to serve. Each source also has a deadband -- 1.5 s for a GPS reading, 50 ms for SNTP -- because a whole-second NMEA timestamp cannot resolve an error smaller than its own granularity, and the clock otherwise chases noise as signal."
  sources:
    - "kernel/src/drivers/clock.rs: Source, submit, wall_us, set_manually and render"
    - "kernel/src/syscall/handler.rs: gettimeofday and settimeofday routed through the ladder"
    - "kernel/src/fs/fat32.rs and kernel/src/drivers/rns/mod.rs: readers migrated to clock::wall_secs"
    - "Measurement on this bench 2026-12-11 (core-log entry 47)"
  verification: "Confirmed on hardware in three separate behaviours. The receiver's clock set the time at boot with no network, logged as `stepped ... forward from gps_rtc`, and SNTP then took ownership and reported `clock_source: ntp` at rank 2. A roughly six-second disagreement from SNTP stepped forward, and a later one of 1.1 seconds slewed over sixty seconds, logged as `slewing 1111330 us over 60000 ms from ntp` and `slewing 1082542 us`, so both correction paths are exercised rather than assumed. tools/tests/rns_tests.py mirrors the ranking, the step threshold and the deadbands so a policy change shows up in a test diff. Revised 2026-12-11 (core-log entry 48): the GpsFix branch is exercised rather than reasoned. With the antenna connected the receiver reports status A and /proc/net/rns reads `clock_source: gps_fix`, `clock_rank: 3`, `gnss_fix: yes`, with `clock_now` equal to `gnss_time` and the board one second from the host clock. That first run exposed two defects, both fixed: the poll read a fixed 128 octets and so drained less than the receiver produced, making each reading staler than the last and oscillating the measured error between roughly two and five seconds; and a reading was offered on every net-loop iteration, restarting the slew against a moving target. The poll now drains until the receiver is empty and takes the newest sentence, each second is offered once, and the deadband absorbs the rest."


- record_id: DEV-006
  kind: DEVICE
  topic_id: DEV
  title: "The BMP581 needs a specific register order, and its counts are XLSB-first"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "The fitted pressure sensor answers at I2C 0x47 with chip id 0x50 in register 0x01. Its configuration lives in two registers: OSR_CONFIG at 0x36, where bits 2:0 are the temperature oversampling, bits 5:3 the pressure oversampling and bit 6 enables pressure measurement; and ODR_CONFIG at 0x37, where bits 6:2 select the output data rate and bits 1:0 are the power mode, 00 standby, 01 normal, 10 forced. The data registers begin at 0x1D for temperature and 0x20 for pressure, three octets each, transmitted least significant octet first. Temperature in degrees Celsius is raw / 65536 and pressure in pascals is raw / 64."
  consequence: "kernel/src/drivers/sensors.rs writes 0x40 to OSR_CONFIG and 0x01 to ODR_CONFIG and then reads both back, because a write that reports success is not a write that took. Three mistakes were made and corrected on this bench. The temperature and pressure registers were swapped, so temperature was read from 0x20 and pressure from 0x1D. The byte order was read big-endian, turning a plausible 27.3 degrees into a number that merely looked like one. And a soft reset was issued followed immediately by configuration writes, which were lost because the part was still resetting: both registers read back at their defaults (0x70 and 0x80, power mode standby) while every write returned success. Sending a soft reset and then writing without waiting is the specific hazard; reading the configuration back is what makes it visible."
  sources:
    - "Bosch BMP581 datasheet: register map, power modes, data register order and scaling"
    - "Measurement on this bench 2026-12-11: register reads and writes through the userland i2c tool, and the resulting readings"
    - "kernel/src/drivers/sensors.rs: BMP_OSR_CONFIG, BMP_ODR_CONFIG, BMP_TEMP_START, BMP_PRESS_START, bmp24 and the two readers"
    - "TinyNode .ai/core-reference.md BRD-005 for the fitted part at 0x47"
  verification: "Confirmed on hardware by reading the part directly rather than through the driver. Chip id answered 0x50. ODR_CONFIG read back 0x80 (reset default, power mode standby) after the first configuration attempt, which is how the lost writes were found. Writing 0x37=0x01 and reading the data registers produced 8c 44 1b, which decodes to 27.3 degrees; writing 0x36=0x40 enabled pressure and produced 31 c0 5e, decoding to 970.25 hPa. The driver now reports 27.03 degrees and 969.57 hPa on the live board, and the magnetometer at 0x1c reports a field of about 0.52 gauss, which is the expected magnitude of Earth's field."

- record_id: API-013
  kind: EXTERNAL
  topic_id: API
  title: "A boot step longer than the watchdog timeout must feed it, or the board boot-loops"
  status: VERIFIED
  verified_date: 2026-12-11
  statement: "The RTC watchdog is armed at stage 0 with a reset-system action and a 10-second default (API-004). The boot sequence feeds it at each bounded step, but the feed for a step happens after that step returns. The espfs format loop erases roughly a thousand 4 KiB sectors to rebuild an 8 MiB image, which takes far longer than ten seconds, and it runs inside `EspFs::mount`, which is ahead of the first feed in `main`."
  consequence: "A board whose espfs partition is blank therefore formats, is reset by the watchdog mid-format, finds no superblock on the next boot, and formats again: a boot loop with no output past the flash-size line and no network activity, which reads like a hang rather than a reboot cycle. kernel/src/fs/espfs/mod.rs now feeds inside the erase loop. The general rule, and the reason this is recorded rather than fixed quietly: a boot step that can exceed the timeout must feed from inside itself, because the outer feed can only run after it returns."
  sources:
    - "kernel/src/drivers/watchdog.rs: the stage 0 arm with a 10 s timeout, and feed"
    - "kernel/src/main.rs: the boot feed points, the first of which follows EspFs::mount"
    - "kernel/src/fs/espfs/mod.rs: format, its erase loop, and the added feed"
    - "kernel/src/drivers/flash.rs: erase_sector"
    - "Measurement on this bench 2026-12-11 (core-log entry 43)"
  verification: "Found by making the condition happen: the espfs partition was erased and the board then failed to boot, stopping at the flash-size line with no further output, and a JTAG halt caught it inside esp_rom_spiflash_erase_sector with the same sector number on two samples a minute apart. The watchdog had reset it each time and the loop restarted. After adding the feed the same blank partition formatted on the first boot, which the console shows reaching the shell and the node then announcing on the network."



```

---

## 6. Record template

```yaml
- record_id: <TOPIC>-<NNN>
  kind: BOARD | SOC | FLASH | DEVICE | PROTOCOL | EXTERNAL | TOOLCHAIN
  topic_id: <TOPIC>
  title: "Short noun phrase"
  status: VERIFIED | SOURCED | INFERRED
  verified_date: YYYY-MM-DD
  statement: "What the source says, with exact values and units"
  consequence: "What it means for this project, or where it is implemented"
  sources:
    - "Document or repository, revision/path/symbol, or datasheet name and revision"
  verification: "How and when it was confirmed, or why it is not yet confirmed; then any 'Revised <date> (core-log entry N): ...' notes"
```

---

## 7. Maintenance boundary

- Keep external facts, their sources, and their verification status here.
- Facts shared with the upstream EspressoOS project or with TinyNode belong to those projects' references, not this file. TinyNode's reference is archived in `.ai/archived_logs/` and remains live in the TinyNode repository; cite it rather than copying it record by record.
- Keep build results, failures, rationale, and chronology in `core-log.md`; cite a log entry number in `verification` instead of repeating it. An image's size and hash are log material, not reference material.
- Do not add speculative records for topics that have not been looked up. An unanswered question stays out of this file until a source answers it.
- Keep this file current rather than historical: when a record's source is replaced by a newer document or tool version, or its fact changes, revise the record in place and let git and `core-log.md` carry the history (section 1).
- A record whose status is SOURCED is a to-do with a citation: the first hardware or tool observation that confirms it should move it to VERIFIED and date it. BRD-006 was confirmed on 2026-12-12 by RMT frames whose colours the operator checked by eye (core-log entry 76). FS-001, FS-003 and FS-004 were confirmed on 2026-12-10 by a power-cut test and a fragmentation test (core-log entry 22), SSH-001 by the channel-window measurement in entry 13, and FS-009 by the interrupted deletion in entry 27.
- A `core-syntax.md` audit is required whenever this file changes, per `.ai/core.md`.

```yaml
last_reviewed: 2026-12-12
```

---

## 8. Retired record ids

These ids are no longer records. Each one's facts that are still true were carried into the record named, so code, documents and log entries that cite a retired id should be read as citing that record. The full text is in git history.

| Retired id | Now in | What it said |
|---|---|---|
| None. | | |

---
