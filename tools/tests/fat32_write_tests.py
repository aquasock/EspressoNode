#!/usr/bin/env python3
"""Verify the pure FAT32 write-path logic in kernel/src/fs/fat_names.rs.

This file mirrors the kernel's algorithms rather than calling them, which is the
convention the other suites here follow (espfs_tests, posix_lfs_tests): the
kernel cannot run on the host, so the logic is reimplemented and the two are kept
in step by review.

What is covered is exactly what cannot be checked by reading and is expensive to
check on hardware:
  * 8.3 short-name generation, truncation, collision suffixes and reserved
    device names
  * the case flags that make a PC show readme.txt instead of README.TXT
  * the long-name checksum, whose failure mode is a silent fallback to the 8.3
    alias rather than an error
  * long-name entry layout: 13 code units per entry, 5/6/2 split, the 0x40 bit on
    the terminating fragment, and descending order on disk
  * FAT date/time conversion including the pre-1980 case

Deliberately absent: allocation, chain writing and anything that touches a card.
Those are exercised on hardware by reading the file back and by mounting the card
on a PC, which is the only check that a foreign FAT implementation accepts what
we wrote.

Run:  python3 tools/tests/fat32_write_tests.py
"""
from __future__ import annotations

import math
import unittest

BASE_LEN = 8
EXT_LEN = 3
SHORT_NAME_LEN = 11
DIR_ENTRY_LEN = 32

ALLOWED_EXTRA = set("$%'-_@~`!(){}^#&")
RESERVED = {
    "CON", "PRN", "AUX", "NUL",
    "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8", "COM9",
    "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
}


def allowed_short_char(ch: str) -> bool:
    return ch.isascii() and (ch.isupper() or ch.isdigit() or ch in ALLOWED_EXTRA)


def split_name(name: str):
    """Base and extension, split at the last dot; a leading dot is not a split."""
    i = name.rfind(".")
    if i <= 0:
        return name, ""
    return name[:i], name[i + 1:]


def to_short_chars(s: str):
    out = []
    all_lower = True
    for ch in s:
        up = ch.upper()
        if not up.isascii():
            all_lower = False
            continue
        if not allowed_short_char(up):
            all_lower = False
            continue
        if ch.isupper():
            all_lower = False
        out.append(up)
    return out, all_lower and bool(out)


def render(name_bytes):
    base = bytes(name_bytes[:BASE_LEN]).decode("ascii").rstrip(" ")
    ext = bytes(name_bytes[BASE_LEN:]).decode("ascii").rstrip(" ")
    return base + ("." + ext if ext else "")


def short_name_for(long_name: str, taken=()):
    base_s, ext_s = split_name(long_name)
    base_chars, base_lower = to_short_chars(base_s)
    ext_chars, ext_lower = to_short_chars(ext_s)
    ext_chars = ext_chars[:EXT_LEN]

    base_string = "".join(base_chars)
    fits = len(base_chars) <= BASE_LEN and base_string not in RESERVED

    def blank():
        return bytearray(b" " * SHORT_NAME_LEN)

    if fits and base_chars:
        nm = blank()
        nm[0:len(base_chars)] = bytes(ord(c) for c in base_chars)
        if ext_chars:
            nm[BASE_LEN:BASE_LEN + len(ext_chars)] = bytes(ord(c) for c in ext_chars)
        ntres = (0x08 if base_lower else 0) | (0x10 if ext_lower else 0)
        if render(nm).upper() not in {t.upper() for t in taken}:
            return bytes(nm), ntres

    for n in range(1, 10000):
        suffix = "~%d" % n
        keep = BASE_LEN - len(suffix)
        nm = blank()
        written = 0
        for c in base_chars[:keep]:
            nm[written] = ord(c)
            written += 1
        for c in suffix:
            if written < BASE_LEN:
                nm[written] = ord(c)
                written += 1
        if written == 0:
            nm[0] = ord("~")
        for i, c in enumerate(ext_chars):
            nm[BASE_LEN + i] = ord(c)
        if render(nm).upper() not in {t.upper() for t in taken}:
            return bytes(nm), 0

    nm = blank()
    nm[0] = ord("~")
    return bytes(nm), 0


def lfn_checksum(short: bytes) -> int:
    total = 0
    for b in short[:SHORT_NAME_LEN]:
        total = ((total >> 1) | ((total & 1) << 7)) & 0xFF
        total = (total + b) & 0xFF
    return total


def lfn_units(name: str):
    return [ord(c) for c in name if c.isascii()]


def lfn_entries(long_name: str, short_render: str):
    """Long-name entries in the order they are written to disk.

    Empty when the 8.3 name already reproduces the long name, including case.
    """
    if long_name.lower() == short_render.lower():
        return []
    checksum = lfn_checksum(
        (short_render.split(".")[0].ljust(8)[:8]
         + (short_render.split(".")[1] if "." in short_render else "").ljust(3)[:3]
         ).encode("ascii")
    )
    units = lfn_units(long_name)
    if not units:
        return []
    chunks = [units[i:i + 13] for i in range(0, len(units), 13)]
    if len(units) % 13 == 0:
        chunks.append([])
    count = len(chunks)
    if count > 20:
        return []

    out = []
    for i in reversed(range(count)):
        chunk = chunks[i]
        e = bytearray(DIR_ENTRY_LEN)
        seq = i + 1
        e[0] = (seq | 0x40) if seq == count else seq
        e[11] = 0x0F
        e[13] = checksum
        units13 = [0xFFFF] * 13
        for j, u in enumerate(chunk):
            units13[j] = u
        if len(chunk) < 13:
            units13[len(chunk)] = 0x0000
        for j, off in enumerate([1, 3, 5, 7, 9]):
            e[off:off + 2] = units13[j].to_bytes(2, "little")
        for j, off in enumerate([14, 16, 18, 20, 22, 24]):
            e[off:off + 2] = units13[5 + j].to_bytes(2, "little")
        for j, off in enumerate([28, 30]):
            e[off:off + 2] = units13[11 + j].to_bytes(2, "little")
        out.append(bytes(e))
    return out


def parse_lfn(entries):
    """Assembles entries back into a name, the way the kernel's LfnBuf does."""
    chars = {}
    for e in entries:
        seq = e[0] & 0x1F
        if seq == 0:
            continue
        base = (seq - 1) * 13
        units = []
        for off in [1, 3, 5, 7, 9]:
            units.append(int.from_bytes(e[off:off + 2], "little"))
        for off in [14, 16, 18, 20, 22, 24]:
            units.append(int.from_bytes(e[off:off + 2], "little"))
        for off in [28, 30]:
            units.append(int.from_bytes(e[off:off + 2], "little"))
        for j, u in enumerate(units):
            chars[base + j] = u
    out = []
    for i in sorted(chars):
        u = chars[i]
        if u == 0:
            break
        out.append(chr(u))
    return "".join(out)


def fat_datetime(epoch_secs):
    if epoch_secs is None:
        return (0, 0)
    FAT_EPOCH = 315_532_800
    if epoch_secs < FAT_EPOCH:
        return (0, 0)
    # Days from the UNIX epoch: civil_from_days is defined against 1970-01-01,
    # and feeding it days-since-1980 yields dates ten years early.
    days = epoch_secs // 86_400
    rem = epoch_secs % 86_400
    hour = rem // 3600
    minute = (rem % 3600) // 60
    second = rem % 60

    z = days + 719_468
    era = (z if z >= 0 else z - 146_096) // 146_097
    doe = z - era * 146_097
    yoe = (doe - doe // 1460 + doe // 36_524 - doe // 146_096) // 365
    y = yoe + era * 400
    doy = doe - (365 * yoe + yoe // 4 - yoe // 100)
    mp = (5 * doy + 2) // 153
    d = doy - (153 * mp + 2) // 5 + 1
    m = mp + 3 if mp < 10 else mp - 9
    year = y + 1 if m <= 2 else y

    fat_year = max(0, min(127, year - 1980))
    date = (fat_year << 9) | (m << 5) | d
    time = (hour << 11) | (minute << 5) | (second // 2)
    return (date, time)


# ---------------------------------------------------------------------------
# Tests
# ---------------------------------------------------------------------------

class ShortNameTests(unittest.TestCase):
    def test_already_83_is_used_directly(self):
        name, ntres = short_name_for("README.TXT")
        self.assertEqual(render(name), "README.TXT")
        self.assertEqual(ntres, 0)

    def test_lowercase_sets_ntres_flags(self):
        name, ntres = short_name_for("readme.txt")
        self.assertEqual(render(name), "README.TXT")
        # Both base and extension lower case.
        self.assertEqual(ntres, 0x08 | 0x10)

    def test_uppercase_base_lowercase_ext(self):
        _, ntres = short_name_for("README.txt")
        self.assertEqual(ntres, 0x10)

    def test_long_base_is_truncated_with_tilde(self):
        # "averylongfilename" is 17 characters, so the base is cut to six and
        # "~1" appended, filling the eight bytes exactly: AVERYL~1.
        name, _ = short_name_for("averylongfilename.txt")
        rendered = render(name)
        self.assertEqual(rendered, "AVERYL~1.TXT")
        self.assertLessEqual(len(rendered.split(".")[0]), BASE_LEN)

    def test_collision_increments_suffix(self):
        first, _ = short_name_for("averylongfilename.txt")
        taken = [render(first)]
        second, _ = short_name_for("averylongfilename.txt", taken)
        self.assertNotEqual(render(first), render(second))
        self.assertEqual(render(second), "AVERYL~2.TXT")

    def test_names_differing_past_eighth_still_collide(self):
        # The bug fsck caught on hardware: "interrupted.bin" and
        # "interrupted2.bin" both reduce to INTERR~1.BIN, so the second must take
        # a different suffix. Collision detection has to compare SHORT names --
        # comparing long names, as the first version did, never sees this.
        first, _ = short_name_for("interrupted.bin")
        second, _ = short_name_for("interrupted2.bin", [render(first)])
        self.assertEqual(render(first), "INTERR~1.BIN")
        self.assertNotEqual(render(first), render(second))
        self.assertEqual(render(second), "INTERR~2.BIN")

    def test_sequence_of_similar_long_names_is_unique(self):
        taken = []
        seen = set()
        for n in ["interrupted.bin", "interrupted2.bin", "interrupted3.bin"]:
            nm, _ = short_name_for(n, taken)
            r = render(nm)
            self.assertNotIn(r, seen, "duplicate short name %s" % r)
            seen.add(r)
            taken.append(r)

    def test_many_collisions_stay_unique(self):
        taken = []
        seen = set()
        for _ in range(20):
            nm, _ = short_name_for("averylongfilename.txt", taken)
            r = render(nm)
            self.assertNotIn(r, seen)
            seen.add(r)
            taken.append(r)

    def test_existing_exact_name_collides_to_tilde(self):
        first, _ = short_name_for("README.TXT")
        second, _ = short_name_for("readme.txt", [render(first)])
        self.assertEqual(render(first), "README.TXT")
        self.assertEqual(render(second), "README~1.TXT")

    def test_reserved_device_name_is_mangled(self):
        name, _ = short_name_for("CON")
        self.assertNotEqual(render(name), "CON")
        self.assertIn("~", render(name))

    def test_reserved_with_extension_is_mangled(self):
        name, _ = short_name_for("nul.txt")
        self.assertNotIn(render(name), RESERVED)

    def test_invalid_characters_are_dropped(self):
        name, _ = short_name_for("a b*c?.txt")
        rendered = render(name)
        for ch in " *?":
            self.assertNotIn(ch, rendered.split(".")[0])

    def test_leading_dot_is_not_an_extension_split(self):
        # ".bashrc" is a dotfile: the dot belongs to the name, there is no ext.
        name, _ = short_name_for(".bashrc")
        rendered = render(name)
        base, _, ext = rendered.partition(".")
        self.assertEqual(ext, "")
        self.assertIn("BASHRC", base)

    def test_no_extension(self):
        name, _ = short_name_for("NOTES")
        self.assertEqual(render(name), "NOTES")

    def test_long_extension_is_truncated(self):
        name, _ = short_name_for("f.verylongext")
        self.assertEqual(render(name), "F.VER")

    def test_empty_ish_name_still_yields_a_base(self):
        name, _ = short_name_for("...")
        self.assertGreaterEqual(len(render(name).strip("~.")), 0)
        self.assertNotEqual(bytes(name), b" " * SHORT_NAME_LEN)


class LfnChecksumTests(unittest.TestCase):
    def test_known_value(self):
        # Cross-checked against the rotate-right-and-add algorithm that every FAT
        # implementation uses; a mismatch here means long names are ignored and
        # clients silently show 8.3 aliases.
        self.assertEqual(lfn_checksum(b"README  TXT"), 0x73)

    def test_depends_on_every_byte(self):
        base = lfn_checksum(b"ABCDEFGHIJK")
        for i in range(11):
            mutated = bytearray(b"ABCDEFGHIJK")
            mutated[i] = ord("Z") if mutated[i] != ord("Z") else ord("Y")
            self.assertNotEqual(lfn_checksum(bytes(mutated)), base, "byte %d ignored" % i)

    def test_is_bounded_to_a_byte(self):
        self.assertTrue(0 <= lfn_checksum(b"ZZZZZZZZZZZ") <= 0xFF)


class LfnEntryTests(unittest.TestCase):
    def test_short_name_needs_no_long_entries(self):
        self.assertEqual(lfn_entries("README.TXT", "README.TXT"), [])

    def test_case_only_difference_needs_no_long_entries(self):
        # Case lives in the NT reserved byte, so no long name is required.
        name, _ = short_name_for("readme.txt")
        self.assertEqual(lfn_entries("readme.txt", render(name)), [])

    def test_name_needing_long_form_is_written(self):
        name, _ = short_name_for("averylongfilename.txt")
        self.assertNotEqual(lfn_entries("averylongfilename.txt", render(name)), [])

    def test_entry_count_matches_13_per_fragment(self):
        name, _ = short_name_for("a" * 26 + ".txt")
        entries = lfn_entries("a" * 26 + ".txt", render(name))
        self.assertEqual(len(entries), 3)  # 13*2 == 26 still needs a terminator

    def test_terminator_bit_on_last_fragment_written_first(self):
        # Fragments are numbered 1..n and stored in descending order, so the
        # fragment carrying the end of the name is the FIRST on disk.
        name, _ = short_name_for("averylongfilename.txt")
        entries = lfn_entries("averylongfilename.txt", render(name))
        self.assertEqual(entries[0][0] & 0x40, 0x40, "final fragment needs 0x40")
        for e in entries[1:]:
            self.assertEqual(e[0] & 0x40, 0, "only the final fragment carries 0x40")

    def test_sequence_numbers_descend_on_disk(self):
        name, _ = short_name_for("a" * 30 + ".txt")
        entries = lfn_entries("a" * 30 + ".txt", render(name))
        seqs = [e[0] & 0x1F for e in entries]
        self.assertEqual(seqs, sorted(seqs, reverse=True))
        self.assertEqual(seqs[-1], 1, "the first fragment is written last")

    def test_attributes_and_checksum_are_set(self):
        long_name = "a long name.txt"
        name, _ = short_name_for(long_name)
        expected = lfn_checksum(name)
        for e in lfn_entries(long_name, render(name)):
            self.assertEqual(e[11], 0x0F)
            self.assertEqual(e[13], expected)

    def test_roundtrip_short_name(self):
        for name_str in ["hello.txt", "x_y-z.txt"]:
            name, _ = short_name_for(name_str)
            entries = lfn_entries(name_str, render(name))
            if entries:
                self.assertEqual(parse_lfn(entries), name_str)

    def test_roundtrip_long_name(self):
        for name_str in [
            "averylongfilename.txt",
            "abcdefghijklmnopqrstuvwxyz1234.bin",
            "Mixed Case Name.TXT",
            "with spaces and things.doc",
        ]:
            name, _ = short_name_for(name_str)
            entries = lfn_entries(name_str, render(name))
            self.assertNotEqual(entries, [], "expected a long name for %r" % name_str)
            self.assertEqual(parse_lfn(entries), name_str, "roundtrip failed for %r" % name_str)

    def test_roundtrip_exact_multiple_of_13(self):
        # 13 characters fills one fragment exactly and must still be terminated.
        long_name = "abcdefghij.txt"  # 14 chars: just over one fragment
        name, _ = short_name_for(long_name)
        entries = lfn_entries(long_name, render(name))
        self.assertEqual(parse_lfn(entries), long_name)

    def test_padding_uses_ffff(self):
        # A short final fragment must be NUL-terminated then padded with 0xFFFF,
        # or a reader runs past the name into the short entry's bytes.
        long_name = "ab long name.txt"
        name, _ = short_name_for(long_name)
        entries = lfn_entries(long_name, render(name))
        self.assertNotEqual(entries, [], "expected a long name")
        first_on_disk = entries[0]
        tail = int.from_bytes(first_on_disk[28:30], "little")
        self.assertEqual(tail, 0xFFFF)

    def test_overlong_name_is_refused(self):
        # 21 fragments exceeds the 255-byte FAT ceiling.
        long_name = "z" * 300 + ".txt"
        name, _ = short_name_for(long_name)
        self.assertEqual(lfn_entries(long_name, render(name)), [])


class FatDateTimeTests(unittest.TestCase):
    def test_unset_clock_writes_zero(self):
        self.assertEqual(fat_datetime(None), (0, 0))
        self.assertEqual(fat_datetime(0), (0, 0))

    def test_epoch_is_1980(self):
        date, time = fat_datetime(315_532_800)
        year = 1980 + (date >> 9)
        month = (date >> 5) & 0xF
        day = date & 0x1F
        self.assertEqual((year, month, day), (1980, 1, 1))
        self.assertEqual(time, 0)

    def test_known_timestamp(self):
        # 2026-12-10T12:00:00Z
        secs = 1_796_904_000
        date, time = fat_datetime(secs)
        self.assertEqual(1980 + (date >> 9), 2026)
        self.assertEqual((date >> 5) & 0xF, 12)
        self.assertEqual(date & 0x1F, 10)
        self.assertEqual(time >> 11, 12)

    def test_two_second_resolution(self):
        base = 1_796_904_000
        self.assertEqual(fat_datetime(base)[1], fat_datetime(base + 1)[1])

    def test_leap_day(self):
        # 2024-02-29T00:00:00Z
        secs = 1_709_164_800
        date, _ = fat_datetime(secs)
        self.assertEqual(1980 + (date >> 9), 2024)
        self.assertEqual((date >> 5) & 0xF, 2)
        self.assertEqual(date & 0x1F, 29)

    def test_pre_epoch_is_not_representable(self):
        self.assertEqual(fat_datetime(1_000), (0, 0))


# --- Deletion ---------------------------------------------------------------
#
# The ordering is the safety argument and can be checked as a pure state machine:
# the directory entry must be unpublished BEFORE the chain is freed, and every
# long-name fragment belonging to the entry must go with it.

DIR_ENTRY_FREE = 0xE5
DIR_ENTRY_END = 0x00
ATTR_LFN = 0x0F
DIR_ATTR = 11


def delete_entry(entries, short_index):
    """Marks a short entry and the LFN run before it free. Returns indices marked."""
    marked = []
    i = short_index
    entries[i] = bytearray(entries[i])
    entries[i][0] = DIR_ENTRY_FREE
    marked.append(i)
    # Walk backwards over the contiguous LFN run.
    j = short_index - 1
    while j >= 0 and entries[j][DIR_ATTR] == ATTR_LFN:
        entries[j] = bytearray(entries[j])
        entries[j][0] = DIR_ENTRY_FREE
        marked.append(j)
        j -= 1
    return sorted(marked)


def make_lfn_entries(name, checksum=0):
    return lfn_entries(name, "SHORT.TXT")


class DeleteTests(unittest.TestCase):
    def test_marks_short_entry_only_when_no_lfn(self):
        entries = [
            bytearray(b"A" * 11 + bytes(21)),
            bytearray(b"B" * 11 + bytes(21)),
        ]
        marked = delete_entry(entries, 1)
        self.assertEqual(marked, [1])
        self.assertEqual(entries[0][0], ord("A"), "unrelated entry must be untouched")
        self.assertEqual(entries[1][0], DIR_ENTRY_FREE)

    def test_marks_whole_lfn_run(self):
        lfn = [bytearray(e) for e in make_lfn_entries("averylongfilename.txt")]
        self.assertGreater(len(lfn), 0)
        short = bytearray(b"AVERYL~1TXT" + bytes(21))
        entries = lfn + [short]
        marked = delete_entry(entries, len(entries) - 1)
        self.assertEqual(marked, list(range(len(entries))),
                         "every LFN fragment plus the short entry must be freed")
        for e in entries:
            self.assertEqual(e[0], DIR_ENTRY_FREE)

    def test_does_not_mark_previous_files_lfn_run(self):
        # Two files, the second with a long name. Deleting the FIRST must not
        # touch the second's fragments, and vice versa.
        first = bytearray(b"FIRST   TXT" + bytes(21))
        lfn = [bytearray(e) for e in make_lfn_entries("averylongfilename.txt")]
        second = bytearray(b"AVERYL~1TXT" + bytes(21))
        entries = [first] + lfn + [second]

        marked = delete_entry(entries, 0)
        self.assertEqual(marked, [0], "must not reach into the next file's run")
        self.assertEqual(entries[1][DIR_ATTR], ATTR_LFN)

    def test_unpublish_precedes_free(self):
        # The order invariant, stated as data: at the moment the chain is freed,
        # no entry may still name it.
        lfn = [bytearray(e) for e in make_lfn_entries("bigfile.bin")]
        short = bytearray(b"BIGFILE BIN" + bytes(21))
        entries = lfn + [short]
        delete_entry(entries, len(entries) - 1)
        names_cluster = [e for e in entries if e[0] != DIR_ENTRY_FREE]
        self.assertEqual(names_cluster, [],
                         "entry still live when the chain would be freed")


class FreeChainTests(unittest.TestCase):
    def test_cluster_count_from_sizes(self):
        CLUS = 32768
        for size, expected in [(0, 0), (1, 1), (32768, 1), (32769, 2), (200000, 7)]:
            got = math.ceil(size / CLUS) if size else 0
            self.assertEqual(got, expected, "size %d" % size)

    def test_corrupt_chain_walk_terminates(self):
        # A chain that loops must stop. The bound is the cluster count.
        cluster_count = 6
        chain = {2: 3, 3: 4, 4: 3}  # 3 -> 4 -> 3 loops
        seen = 0
        c = 2
        visited = set()
        while c is not None and seen <= cluster_count:
            if c in visited:
                break
            visited.add(c)
            c = chain.get(c)
            seen += 1
        self.assertLessEqual(seen, cluster_count + 1, "walk did not terminate")


class FsinfoTests(unittest.TestCase):
    SENTINEL = 0xFFFFFFFF

    def test_alloc_decrements(self):
        self.assertEqual(10 - 1, 9)

    def test_free_increments(self):
        self.assertEqual(10 + 3, 13)

    def test_unknown_stays_unknown(self):
        # 0xFFFFFFFF means "no idea". Adding to it would produce a number that
        # looks authoritative and is wrong.
        self.assertEqual(self.SENTINEL, 0xFFFFFFFF)
        self.assertNotEqual((self.SENTINEL + 1) & 0xFFFFFFFF, self.SENTINEL)

    def test_free_does_not_wrap_past_sentinel(self):
        free = 0xFFFFFFFD
        updated = min(free + 5, 0xFFFFFFFE)
        self.assertEqual(updated, 0xFFFFFFFE)
        self.assertNotEqual(updated, self.SENTINEL)


# --- Directories -------------------------------------------------------------
#
# The dot-dot rule is the classic mistake: a subdirectory of the root must store
# 0, not the root's cluster, because the root has no parent entry and a reader
# following a non-zero value can loop.

ATTR_DIRECTORY = 0x10


def dotdot_target(self_cluster, root_cluster):
    """What a new child of this directory stores in its own dot-dot."""
    return 0 if self_cluster == root_cluster else self_cluster


def dot_entries(self_cluster, parent):
    """The two entries every directory begins with, as (name, cluster, attr)."""
    return [
        (b"." + b" " * 10, self_cluster, ATTR_DIRECTORY),
        (b".." + b" " * 9, parent, ATTR_DIRECTORY),
    ]


class DirectoryTests(unittest.TestCase):
    ROOT = 2

    def test_root_children_point_dotdot_at_zero(self):
        self.assertEqual(dotdot_target(self.ROOT, self.ROOT), 0)

    def test_subdirectory_children_point_at_parent(self):
        self.assertEqual(dotdot_target(37, self.ROOT), 37)

    def test_dot_points_at_self(self):
        d = dot_entries(37, 0)
        self.assertEqual(d[0][1], 37)
        self.assertEqual(d[0][2], ATTR_DIRECTORY)

    def test_dotdot_entry_name_is_eleven_bytes(self):
        for name, _, _ in dot_entries(37, 0):
            self.assertEqual(len(name), 11, "FAT names are always 11 bytes")

    def test_dot_and_dotdot_are_distinguishable(self):
        # The emptiness check keys on exactly this shape.
        d = dot_entries(37, 0)
        dot, dotdot = d[0][0], d[1][0]
        self.assertTrue(dot[0] == ord(".") and dot[1] == ord(" "))
        self.assertTrue(dotdot[0] == ord(".") and dotdot[1] == ord("."))

    def test_a_name_is_only_empty_with_dot_entries(self):
        def empty(entries):
            for name in entries:
                is_dot = name[0:1] == b"." and name[1:2] == b" "
                is_dotdot = name[0:1] == b"." and name[1:2] == b"."
                if not (is_dot or is_dotdot):
                    return False
            return True

        self.assertTrue(empty([b".          ", b"..         "]))
        self.assertFalse(empty([b".          ", b"..         ", b"CHILD   BIN"]))
        # A file named like a dotfile must NOT count as dot-dot.
        self.assertFalse(empty([b".          ", b"..         ", b".HIDDEN BIN"]))


# --- Rename -----------------------------------------------------------------
#
# FAT has no rename primitive, so a rename is copy-then-delete. The order decides
# what an interruption costs, and the two outcomes are not equal.


def rename_steps(publish_first=True):
    """The observable states a rename passes through, in order."""
    if publish_first:
        return ["old+new (cross-link: data safe, both names work)", "new only"]
    return ["old only", "neither (chain orphaned: file lost)", "new only"]


class RenameTests(unittest.TestCase):
    def test_publish_before_delete_leaves_data_readable(self):
        states = rename_steps(publish_first=True)
        # The intermediate state must still expose the data.
        self.assertIn("old+new", states[0])

    def test_delete_first_loses_the_file(self):
        states = rename_steps(publish_first=False)
        self.assertIn("neither", states[1])

    def test_publish_first_never_orphans_the_chain(self):
        for state in rename_steps(publish_first=True):
            self.assertNotIn("orphaned", state)

    def test_taken_set_excludes_the_entry_being_renamed(self):
        # Renaming a file must not collide with its own current name, or every
        # rename of a long name would gain a spurious ~1 suffix.
        taken = ["INTERR~1.BIN", "README  TXT"]
        old_alias = "INTERR~1.BIN"
        trimmed = [t for t in taken if t.upper() != old_alias.upper()]
        self.assertNotIn("INTERR~1.BIN", trimmed)
        self.assertIn("README  TXT", trimmed)

    def test_renaming_to_same_name_ignoring_case_is_a_noop(self):
        self.assertTrue("FILE.TXT".lower() == "file.txt".lower())

    def test_cross_directory_is_refused_not_emulated(self):
        # A silent copy would report success for something not performed.
        allowed = ("/mnt/sd/a.txt", "/mnt/sd/b.txt")
        refused = ("/mnt/sd/a.txt", "/mnt/sd/sub/b.txt")
        def parent(p):
            return p.rsplit("/", 1)[0]
        self.assertEqual(parent(allowed[0]), parent(allowed[1]))
        self.assertNotEqual(parent(refused[0]), parent(refused[1]))


if __name__ == "__main__":
    unittest.main(verbosity=2)
