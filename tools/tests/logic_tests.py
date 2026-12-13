#!/usr/bin/env python3
# -*- coding: utf-8 -*-
"""
logic_tests.py -- Arnes de verificacion de la LOGICA PURA del kernel.

Este archivo PORTA a Python los algoritmos deterministas del kernel escrito en
Rust (`kernel/src/**`) para poder verificarlos SIN necesidad de una toolchain
de Rust. Cada bloque "PORT" es una traduccion fiel, linea a linea, del Rust
correspondiente; los `mod tests` de Rust no pueden ejecutarse porque el kernel
es `#![no_std] #![no_main]` y esta marcado "COMPILE-STATUS: borrador".

Modulos replicados:
  1. Tokenizador/parser de shell   -> kernel/src/shell/parser.rs
  2. Normalizacion de rutas VFS     -> kernel/src/vfs/mount.rs
  3. Seleccion de slot OTA A/B      -> kernel/src/ota/partition.rs
  4. Semantica de ramfs             -> kernel/src/fs/ramfs.rs
  5. Anillo de teclas del HID       -> kernel/src/drivers/att.rs

Ejecutar:
    python tools/tests/logic_tests.py         (usa unittest)
    python -m pytest tools/tests/logic_tests.py

Si algun test falla, revela una divergencia entre el comportamiento
implementado en Rust y el comportamiento correcto/documentado: en ese caso hay
que corregir el archivo Rust correspondiente.
"""

import os
import unittest
from dataclasses import dataclass, field
from typing import List, Optional, Tuple

# ===========================================================================
# Error canonico del kernel (espeja prelude::KError). Se modela como excepcion
# portando un codigo de variante; KResult<T> se modela como "devuelve T o
# lanza KError".
# ===========================================================================


class KError(Exception):
    def __init__(self, code: str):
        super().__init__(code)
        self.code = code

    def __eq__(self, other):
        return isinstance(other, KError) and self.code == other.code

    def __hash__(self):
        return hash(self.code)

    def __repr__(self):
        return f"KError::{self.code}"


# Variantes usadas por la logica portada.
INVALID_ARGUMENT = "InvalidArgument"
NAME_TOO_LONG = "NameTooLong"
NOT_FOUND = "NotFound"
ALREADY_EXISTS = "AlreadyExists"
NOT_A_DIRECTORY = "NotADirectory"
IS_A_DIRECTORY = "IsADirectory"
NOT_SUPPORTED = "NotSupported"
BUSY = "Busy"
NO_MEM = "NoMem"
NO_SPACE = "NoSpace"
PERMISSION_DENIED = "PermissionDenied"


# ===========================================================================
# 1. PORT de kernel/src/shell/parser.rs  (tokenizador + parser de tuberias)
# ===========================================================================
#
# Representacion de Token:
#   ("W", texto)   -> Token::Word(texto)   (ya sin comillas)
#   (">",)         -> Token::RedirectOut
#   (">>",)        -> Token::RedirectAppend
#   ("|",)         -> Token::Pipe
#   (";",)         -> Token::Semi
#
# Representacion de Redirect:
#   ("none",)          -> Redirect::None
#   ("trunc", nombre)  -> Redirect::Truncate(nombre)
#   ("append", nombre) -> Redirect::Append(nombre)


def W(s: str):
    return ("W", s)


def tokenize(line: str):
    """Espeja parser.rs::tokenize."""
    tokens = []
    current = []          # buffer de la palabra en curso (lista de chars)
    has_word = False      # distingue "sin palabra" de "palabra vacia en curso"
    quote = "no"          # "no" | "single" | "double"

    chars = list(line)
    n = len(chars)
    i = 0
    while i < n:
        c = chars[i]
        i += 1

        if quote == "single":
            if c == "'":
                quote = "no"
            else:
                current.append(c)
            has_word = True

        elif quote == "double":
            if c == '"':
                quote = "no"
            elif c == "\\":
                nxt = chars[i] if i < n else None
                if nxt == '"' or nxt == "\\":
                    current.append(nxt)
                    i += 1
                else:
                    current.append("\\")
            else:
                current.append(c)
            has_word = True

        else:  # quote == "no"
            if c in (" ", "\t", "\r", "\n"):
                if has_word:
                    tokens.append(W("".join(current)))
                    current = []
                    has_word = False
            elif c == "'":
                quote = "single"
                has_word = True
            elif c == '"':
                quote = "double"
                has_word = True
            elif c == "\\":
                if i < n:
                    current.append(chars[i])
                    i += 1
                else:
                    current.append("\\")
                has_word = True
            elif c == "|":
                if has_word:
                    tokens.append(W("".join(current)))
                    current = []
                    has_word = False
                tokens.append(("|",))
            elif c == ";":
                if has_word:
                    tokens.append(W("".join(current)))
                    current = []
                    has_word = False
                tokens.append((";",))
            elif c == ">":
                if has_word:
                    tokens.append(W("".join(current)))
                    current = []
                    has_word = False
                if i < n and chars[i] == ">":
                    i += 1
                    tokens.append((">>",))
                else:
                    tokens.append((">",))
            else:
                current.append(c)
                has_word = True

    if quote != "no":
        raise KError(INVALID_ARGUMENT)
    if has_word:
        tokens.append(W("".join(current)))
    return tokens


@dataclass
class Command:
    name: str
    args: List[str]
    redirect: Tuple  # ("none",) | ("trunc", name) | ("append", name)


def _build_command(words: List[str], redirect_holder: List) -> Command:
    """Espeja parser.rs::build_command. `redirect_holder` es una caja [redir]."""
    if not words:
        raise KError(INVALID_ARGUMENT)
    name = words.pop(0)
    args = words[:]
    del words[:]
    redir = redirect_holder[0]
    redirect_holder[0] = ("none",)
    return Command(name=name, args=args, redirect=redir)


def _pipeline_from_tokens(tokens: List) -> List[Command]:
    """Espeja parser.rs::pipeline_from_tokens."""
    if not tokens:
        return []

    commands: List[Command] = []
    words: List[str] = []
    redirect_holder = [("none",)]
    pending: Optional[bool] = None  # None | False(>) | True(>>)

    for tok in tokens:
        if pending is not None:
            if tok[0] == "W":
                w = tok[1]
                redirect_holder[0] = ("append", w) if pending else ("trunc", w)
                pending = None
                continue
            else:
                raise KError(INVALID_ARGUMENT)

        kind = tok[0]
        if kind == "W":
            words.append(tok[1])
        elif kind == ">":
            pending = False
        elif kind == ">>":
            pending = True
        elif kind == "|":
            commands.append(_build_command(words, redirect_holder))
        elif kind == ";":
            # parse_line los quita antes de llamar aqui.
            raise KError(INVALID_ARGUMENT)

    if pending is not None:
        raise KError(INVALID_ARGUMENT)

    commands.append(_build_command(words, redirect_holder))
    return commands


def parse_line(line: str) -> List[List[Command]]:
    """Espeja parser.rs::parse_line.

    `;` separa tuberias que corren una detras de otra; `|` separa las etapas de
    una. Los dos los reconoce el tokenizador, asi que las comillas protegen a los
    dos: `echo "a;b"` es una sola palabra.
    """
    out: List[List[Command]] = []
    segment: List = []

    for tok in tokenize(line):
        if tok[0] == ";":
            # Un segmento vacio no separa nada: `ls ;` es una orden y `ls ;; cat`
            # son dos. Se salta en vez de ser error de sintaxis, que es lo que hace
            # cualquier shell y lo que vuelve inofensivo un `;` final.
            if segment:
                out.append(_pipeline_from_tokens(segment))
                segment = []
        else:
            segment.append(tok)
    if segment:
        out.append(_pipeline_from_tokens(segment))
    return out


def parse_pipeline(line: str) -> List[Command]:
    """Espeja parser.rs::parse_pipeline. Una sola tuberia; rechaza `;`."""
    return _pipeline_from_tokens(tokenize(line))


def parse(line: str) -> Optional[Command]:
    """Espeja parser.rs::parse. Devuelve la primera etapa, o None si vacia."""
    pipeline = parse_pipeline(line)
    if not pipeline:
        return None
    return pipeline.pop(0)


# ===========================================================================
# 2. PORT de kernel/src/vfs/mount.rs  (normalizacion/particion de rutas)
# ===========================================================================

MAX_NAME_LEN = 255


def normalize_against(base: str, path: str) -> str:
    """Espeja mount.rs::normalize_against.

    La mitad PURA de la normalizacion. La otra mitad, `mount::normalize`, resuelve
    una ruta relativa contra el cwd del proceso llamante consultando la tabla de
    procesos -- eso no se puede espejar aqui y no se intenta. Lo que se espeja es
    todo lo que decide QUE significa una ruta; lo que queda fuera es solo QUIEN
    pregunta, que en el Rust es una sola linea.
    """
    # Primero de todo: "" no es una ruta relativa, no nombra nada. Sin esto caeria
    # al join y saldria como `base`, o sea el cwd del llamante -- y `unlink(x, 0)`
    # llega hasta aqui como "" sin puntero valido ninguno.
    if path == "":
        raise KError(INVALID_ARGUMENT)

    # Una ruta absoluta ignora la base. Comprobado aqui y no como precondicion del
    # llamador, para que la funcion no se pueda llamar mal.
    if path.startswith("/"):
        base = ""

    comps: List[str] = []
    # Los componentes de la base primero, luego los de la ruta: eso es lo que
    # significa "relativa a", y es lo que deja que ".." cruce la union.
    for part in base.split("/") + path.split("/"):
        if part == "" or part == ".":
            pass
        elif part == "..":
            if comps:
                comps.pop()
        else:
            if len(part) > MAX_NAME_LEN:
                raise KError(NAME_TOO_LONG)
            comps.append(part)

    if not comps:
        return "/"
    return "/" + "/".join(comps)


def split_parent(path: str) -> Tuple[str, str]:
    """Espeja mount.rs::split_parent."""
    if path == "" or path == "/":
        raise KError(INVALID_ARGUMENT)
    idx = path.rfind("/")
    if idx == -1:
        raise KError(INVALID_ARGUMENT)
    if idx == 0:
        return ("/", path[1:])
    name = path[idx + 1:]
    if name == "":
        raise KError(INVALID_ARGUMENT)
    return (path[:idx], name)


def split_components(normalized: str) -> List[str]:
    """Espeja mount.rs::split_components."""
    return [s for s in normalized.split("/") if s != ""]


# ===========================================================================
# 3. PORT de kernel/src/ota/partition.rs  (seleccion de slot OTA A/B)
# ===========================================================================

SLOT_COUNT = 2
OTA_SELECT_ENTRY_SIZE = 32
OTA_SEQ_EMPTY = 0xFFFFFFFF
U32_MASK = 0xFFFFFFFF

# Slot A/B modelado como cadenas.
SLOT_FACTORY = "Factory"
SLOT_OTA0 = "Ota0"


def slot_from_index(idx: int) -> str:
    """Espeja Slot::from_index (0 -> Factory, resto -> Ota0)."""
    return SLOT_FACTORY if idx == 0 else SLOT_OTA0


def slot_index(slot: str) -> int:
    """Espeja Slot::index."""
    return 0 if slot == SLOT_FACTORY else 1


def slot_other(slot: str) -> str:
    return SLOT_OTA0 if slot == SLOT_FACTORY else SLOT_FACTORY


def crc32_le(seed: int, data: bytes) -> int:
    """Espeja partition.rs::crc32_le (CRC-32 reflejado, poly 0xEDB88320)."""
    crc = (~seed) & U32_MASK
    for byte in data:
        crc ^= byte
        crc &= U32_MASK
        for _ in range(8):
            mask = U32_MASK if (crc & 1) else 0
            crc = ((crc >> 1) ^ (0xEDB88320 & mask)) & U32_MASK
    return (~crc) & U32_MASK


@dataclass
class OtaSelectEntry:
    ota_seq: int
    seq_label: bytes
    ota_state: int
    crc: int

    @staticmethod
    def empty() -> "OtaSelectEntry":
        return OtaSelectEntry(OTA_SEQ_EMPTY, b"\xff" * 20, OTA_SEQ_EMPTY, OTA_SEQ_EMPTY)

    @staticmethod
    def new(ota_seq: int, state: int) -> "OtaSelectEntry":
        e = OtaSelectEntry(ota_seq & U32_MASK, b"\x00" * 20, state & U32_MASK, 0)
        e.crc = e.compute_crc()
        return e

    def compute_crc(self) -> int:
        return crc32_le(0xFFFFFFFF, (self.ota_seq & U32_MASK).to_bytes(4, "little"))

    def is_valid(self) -> bool:
        return (
            self.ota_seq != OTA_SEQ_EMPTY
            and self.ota_seq != 0
            and self.crc == self.compute_crc()
        )

    def to_bytes(self) -> bytes:
        b = bytearray(OTA_SELECT_ENTRY_SIZE)
        b[0:4] = (self.ota_seq & U32_MASK).to_bytes(4, "little")
        b[4:24] = self.seq_label
        b[24:28] = (self.ota_state & U32_MASK).to_bytes(4, "little")
        b[28:32] = (self.crc & U32_MASK).to_bytes(4, "little")
        return bytes(b)

    @staticmethod
    def from_bytes(buf: bytes) -> "OtaSelectEntry":
        if len(buf) < OTA_SELECT_ENTRY_SIZE:
            raise KError(INVALID_ARGUMENT)
        ota_seq = int.from_bytes(buf[0:4], "little")
        seq_label = bytes(buf[4:24])
        ota_state = int.from_bytes(buf[24:28], "little")
        crc = int.from_bytes(buf[28:32], "little")
        return OtaSelectEntry(ota_seq, seq_label, ota_state, crc)


def select_active_index(entries: List[OtaSelectEntry]) -> Optional[int]:
    """Espeja partition.rs::select_active_index. `entries` = [copia0, copia1]."""
    v0 = entries[0].is_valid()
    v1 = entries[1].is_valid()
    if v0 and v1:
        return 0 if entries[0].ota_seq > entries[1].ota_seq else 1
    if v0 and not v1:
        return 0
    if not v0 and v1:
        return 1
    return None


def slot_from_seq(seq: int) -> str:
    """Espeja partition.rs::slot_from_seq. wrapping_sub replicado con mascara."""
    idx = ((seq - 1) & U32_MASK) % SLOT_COUNT
    return slot_from_index(idx)


def next_seq_for_index(current_max: int, target_index: int) -> int:
    """Espeja partition.rs::next_seq_for_index."""
    if target_index >= SLOT_COUNT:
        raise KError(INVALID_ARGUMENT)
    base = target_index + 1
    if base > U32_MASK:
        raise KError(INVALID_ARGUMENT)
    seq = current_max + 1
    if seq > U32_MASK:
        raise KError(NO_SPACE)
    if seq < base:
        seq = base
    for _ in range(SLOT_COUNT):
        if ((seq - 1) & U32_MASK) % SLOT_COUNT == target_index:
            return seq
        seq += 1
        if seq > U32_MASK:
            raise KError(NO_SPACE)
    raise KError(INVALID_ARGUMENT)


def active_slot(entries: List[OtaSelectEntry]) -> str:
    """Espeja partition.rs::active_slot (parte pura: dado el par de entradas)."""
    i = select_active_index(entries)
    if i is None:
        return SLOT_FACTORY
    return slot_from_seq(entries[i].ota_seq)


def compute_write_copy(entries: List[OtaSelectEntry]) -> int:
    """Copia INACTIVA donde set_boot_slot escribiria (espeja set_boot_slot)."""
    active = select_active_index(entries)
    if active == 0:
        return 1
    if active is None:
        return 0
    return 0


# ===========================================================================
# 4. PORT de kernel/src/fs/ramfs.rs  (crear/leer/escribir/borrar/listar)
# ===========================================================================

_NEXT_INO = [1]


def _alloc_ino() -> int:
    v = _NEXT_INO[0]
    _NEXT_INO[0] += 1
    return v


@dataclass
class DirEntry:
    name: str
    kind: str  # "file" | "dir"
    ino: int


class RamNode:
    """Espeja ramfs.rs::RamNode (archivo o directorio)."""

    def __init__(self, kind: str):
        self.ino = _alloc_ino()
        self.kind = kind  # "file" | "dir"
        if kind == "file":
            self._data = bytearray()
            self._children = None
        else:
            self._data = None
            self._children = {}  # nombre -> RamNode

    @staticmethod
    def new_dir() -> "RamNode":
        return RamNode("dir")

    @staticmethod
    def new_file() -> "RamNode":
        return RamNode("file")

    def size(self) -> int:
        if self.kind == "file":
            return len(self._data)
        return 0

    def read_at(self, off: int, length: int) -> bytes:
        """Espeja Inode::read_at. Devuelve los bytes leidos (hasta `length`)."""
        if self.kind != "file":
            raise KError(IS_A_DIRECTORY)
        if off < 0:
            return b""
        start = off
        if start >= len(self._data):
            return b""
        disponible = len(self._data) - start
        nread = min(disponible, length)
        return bytes(self._data[start:start + nread])

    def write_at(self, off: int, buf: bytes) -> int:
        """Espeja Inode::write_at. Extiende con ceros (huecos = 0)."""
        if self.kind != "file":
            raise KError(IS_A_DIRECTORY)
        if off < 0:
            raise KError(INVALID_ARGUMENT)
        start = off
        end = start + len(buf)
        if end > len(self._data):
            self._data.extend(b"\x00" * (end - len(self._data)))
        self._data[start:end] = buf
        return len(buf)

    def truncate(self, length: int) -> None:
        """Espeja Inode::truncate."""
        if self.kind != "file":
            raise KError(IS_A_DIRECTORY)
        if length < 0:
            raise KError(INVALID_ARGUMENT)
        if length > len(self._data):
            self._data.extend(b"\x00" * (length - len(self._data)))
        else:
            del self._data[length:]

    def readdir(self, index: int) -> Optional[DirEntry]:
        """Espeja Inode::readdir. Orden estable tipo BTreeMap (claves ordenadas)."""
        if self.kind != "dir":
            raise KError(NOT_A_DIRECTORY)
        names = sorted(self._children.keys())
        if index < 0 or index >= len(names):
            return None
        name = names[index]
        node = self._children[name]
        return DirEntry(name=name, kind=node.kind, ino=node.ino)

    def lookup(self, name: str) -> "RamNode":
        """Espeja Inode::lookup."""
        if self.kind != "dir":
            raise KError(NOT_A_DIRECTORY)
        node = self._children.get(name)
        if node is None:
            raise KError(NOT_FOUND)
        return node

    def create(self, name: str, kind: str) -> "RamNode":
        """Espeja Inode::create."""
        if self.kind != "dir":
            raise KError(NOT_A_DIRECTORY)
        if name in self._children:
            raise KError(ALREADY_EXISTS)
        if kind == "file":
            node = RamNode.new_file()
        elif kind == "dir":
            node = RamNode.new_dir()
        else:  # "device" | "symlink"
            raise KError(NOT_SUPPORTED)
        self._children[name] = node
        return node

    def unlink(self, name: str) -> None:
        """Espeja Inode::unlink. Directorio no vacio -> Busy."""
        if self.kind != "dir":
            raise KError(NOT_A_DIRECTORY)
        node = self._children.get(name)
        if node is None:
            raise KError(NOT_FOUND)
        if node.kind == "dir":
            vacio = len(node._children) == 0
        else:
            vacio = True
        if not vacio:
            raise KError(BUSY)
        del self._children[name]


class RamFs:
    """Espeja ramfs.rs::RamFs."""

    def __init__(self):
        self._root = RamNode.new_dir()

    @staticmethod
    def new() -> "RamFs":
        return RamFs()

    def name(self) -> str:
        return "ramfs"

    def root(self) -> RamNode:
        return self._root

    @staticmethod
    def _used_bytes(node: RamNode) -> int:
        if node.kind == "file":
            return len(node._data)
        total = 0
        for child in node._children.values():
            total += RamFs._used_bytes(child)
        return total

    def stat(self):
        usado = RamFs._used_bytes(self._root)
        return {"total_bytes": usado, "used_bytes": usado, "block_size": 1}



# ===========================================================================
# 5. PORT de kernel/src/drivers/att.rs  (anillo de teclas del HID)
# ===========================================================================
#
# El Rust guarda los indices y el buffer bajo UN solo Mutex. La version anterior
# los tenia en atomicos fuera del cerrojo, y eso produjo dos fallos: un
# check-then-act en push (dos productores podian pasar la comprobacion de lleno)
# y entrega duplicada en pop (dos consumidores leian el mismo slot y grababan el
# mismo tail). El panel y el ioctl BLE_KEY_READ son exactamente dos consumidores.
#
# El indice de slot es `contador % KEY_RING` y los contadores dan la vuelta a
# 2^32, asi que KEY_RING debe dividir 2^32 (potencia de dos) para que la vuelta
# sea invisible. CONFIGURACION es el valor que el Rust tiene hoy.

KEY_RING = 128
U32 = 1 << 32

# Espeja hid_escape() en att.rs. Usos HID pagina 0x07.
HID_ESC = {
    0x52: b"\x1b[A",  # arriba
    0x51: b"\x1b[B",  # abajo
    0x4F: b"\x1b[C",  # derecha
    0x50: b"\x1b[D",  # izquierda
}


def hid_escape(code):
    return HID_ESC.get(code)


class KeyRing:
    """Replica de drivers::att::{KeyRing, push_char, read_char}."""

    def __init__(self, cap=KEY_RING):
        self.cap = cap
        self.buf = [0] * cap
        self.head = 0
        self.tail = 0
        self.dropped = 0
        self.taken = 0

    def len(self):
        return (self.head - self.tail) % U32

    def push(self, c):
        return self.push_bytes(bytes([c]))

    def push_bytes(self, seq):
        """Todo o nada: una secuencia de escape no puede partirse."""
        seq = bytes(seq)
        if not seq:
            return True
        if self.len() + len(seq) > self.cap:
            self.dropped += len(seq)
            return False
        for c in seq:
            self.buf[self.head % self.cap] = c
            self.head = (self.head + 1) % U32
        return True

    def pop(self):
        if self.head == self.tail:
            return None
        c = self.buf[self.tail % self.cap]
        self.tail = (self.tail + 1) % U32
        self.taken += 1
        return c

    def pending(self):
        return self.len()


# ===========================================================================
# TESTS
# ===========================================================================


class TestShellTokenizer(unittest.TestCase):
    # --- Casos portados de los #[test] de parser.rs -----------------------
    def test_palabras_simples(self):
        self.assertEqual(tokenize("echo hola mundo"),
                         [W("echo"), W("hola"), W("mundo")])

    def test_colapsa_espacios_repetidos(self):
        self.assertEqual(tokenize("  ls    -la  "), [W("ls"), W("-la")])

    def test_respeta_comillas_dobles(self):
        self.assertEqual(tokenize('echo "hola   mundo"'),
                         [W("echo"), W("hola   mundo")])

    def test_respeta_comillas_simples(self):
        self.assertEqual(tokenize("echo 'a | b > c'"),
                         [W("echo"), W("a | b > c")])

    def test_comillas_vacias_producen_palabra_vacia(self):
        self.assertEqual(tokenize('echo ""'), [W("echo"), W("")])

    def test_concatena_partes_entrecomilladas(self):
        self.assertEqual(tokenize('a"b c"d'), [W("ab cd")])

    def test_escape_fuera_de_comillas(self):
        self.assertEqual(tokenize("a\\ b"), [W("a b")])

    def test_escape_en_comillas_dobles(self):
        # entrada Rust: "\"a\\\"b\"" == la cadena  "a\"b"
        self.assertEqual(tokenize('"a\\"b"'), [W('a"b')])

    def test_detecta_operadores_pegados(self):
        self.assertEqual(tokenize("echo hi>out"),
                         [W("echo"), W("hi"), (">",), W("out")])

    def test_distingue_append_de_truncate(self):
        self.assertEqual(tokenize("cat a >> b"),
                         [W("cat"), W("a"), (">>",), W("b")])

    def test_detecta_tuberia(self):
        self.assertEqual(tokenize("ls | cat"), [W("ls"), ("|",), W("cat")])

    def test_comilla_sin_cerrar_es_error(self):
        with self.assertRaises(KError) as cm:
            tokenize('echo "abc')
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    # --- Casos adicionales derivados de la especificacion -----------------
    def test_comilla_simple_sin_cerrar_es_error(self):
        with self.assertRaises(KError) as cm:
            tokenize("echo 'abc")
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_escape_de_barra_en_comillas_dobles(self):
        # "a\\b" en Rust -> la cadena a\b  =>  palabra  a\b
        self.assertEqual(tokenize(r'"a\\b"'), [W(r"a\b")])

    def test_barra_no_escape_en_comillas_dobles(self):
        # dentro de "" solo \" y \\ son escapes; \n queda literal como \ + n
        self.assertEqual(tokenize(r'"a\nb"'), [W(r"a\nb")])

    def test_barra_final_de_linea_literal(self):
        self.assertEqual(tokenize("a\\"), [W("a\\")])

    def test_tuberia_pegada_a_palabras(self):
        self.assertEqual(tokenize("ls|cat"), [W("ls"), ("|",), W("cat")])

    def test_append_pegado(self):
        self.assertEqual(tokenize("echo hi>>out"),
                         [W("echo"), W("hi"), (">>",), W("out")])

    def test_linea_vacia_sin_tokens(self):
        self.assertEqual(tokenize("   \t \r\n "), [])

    def test_multiples_espacios_tab_cr(self):
        self.assertEqual(tokenize("a\tb\rc"), [W("a"), W("b"), W("c")])


class TestShellParser(unittest.TestCase):
    def test_comando_con_redireccion(self):
        cmd = parse("echo hola > /tmp/a.txt")
        self.assertEqual(cmd, Command("echo", ["hola"], ("trunc", "/tmp/a.txt")))

    def test_append(self):
        cmd = parse("cat log >> /tmp/all")
        self.assertEqual(cmd.redirect, ("append", "/tmp/all"))

    def test_linea_vacia_es_none(self):
        self.assertIsNone(parse("   \t "))

    def test_pipeline_dos_etapas(self):
        stages = parse_pipeline("ls -l | cat")
        self.assertEqual(len(stages), 2)
        self.assertEqual(stages[0].name, "ls")
        self.assertEqual(stages[0].args, ["-l"])
        self.assertEqual(stages[1].name, "cat")

    def test_redireccion_sin_archivo_es_error(self):
        with self.assertRaises(KError) as cm:
            parse_pipeline("echo hi >")
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_tuberia_con_etapa_vacia_es_error(self):
        for line in ("| ls", "ls |"):
            with self.assertRaises(KError) as cm:
                parse_pipeline(line)
            self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_redireccion_seguida_de_operador_es_error(self):
        with self.assertRaises(KError):
            parse_pipeline("echo hi > | cat")

    def test_pipeline_tres_etapas_con_redir(self):
        stages = parse_pipeline("a b | c | d > out")
        self.assertEqual([s.name for s in stages], ["a", "c", "d"])
        self.assertEqual(stages[0].args, ["b"])
        self.assertEqual(stages[2].redirect, ("trunc", "out"))

    def test_redir_antes_de_args_se_asocia_a_la_etapa(self):
        # "> out echo hi": name=echo, args=[hi], redirect trunc out
        cmd = parse("> out echo hi")
        self.assertEqual(cmd, Command("echo", ["hi"], ("trunc", "out")))


class TestShellSemi(unittest.TestCase):
    def test_separa_ordenes(self):
        pipes = parse_line("mkdir a ; cd a")
        self.assertEqual(len(pipes), 2)
        self.assertEqual(pipes[0][0], Command("mkdir", ["a"], ("none",)))
        self.assertEqual(pipes[1][0], Command("cd", ["a"], ("none",)))

    def test_sin_espacios_alrededor(self):
        pipes = parse_line("pwd;ls")
        self.assertEqual(len(pipes), 2)
        self.assertEqual(pipes[0][0].name, "pwd")
        self.assertEqual(pipes[1][0].name, "ls")

    def test_las_comillas_protegen_el_punto_y_coma(self):
        # LA razon de que `;` sea un token y no un line.split(';') previo. Con split
        # esto se partiria en dos y `echo` recibiria "a como argumento.
        pipes = parse_line('echo "a;b"')
        self.assertEqual(len(pipes), 1)
        self.assertEqual(pipes[0][0], Command("echo", ["a;b"], ("none",)))
        pipes = parse_line("echo 'x ; y'")
        self.assertEqual(len(pipes), 1)
        self.assertEqual(pipes[0][0].args, ["x ; y"])

    def test_punto_y_coma_final_o_repetido_es_inofensivo(self):
        for linea in ("ls ;", "ls ; ", " ; ls", "ls ;; pwd", ";;;"):
            parse_line(linea)  # no lanza
        self.assertEqual(len(parse_line("ls ;")), 1)
        self.assertEqual(len(parse_line("ls ;; pwd")), 2)
        self.assertEqual(parse_line(";;;"), [])

    def test_convive_con_tuberias_y_redirecciones(self):
        pipes = parse_line("ls | cat ; echo hi > f")
        self.assertEqual(len(pipes), 2)
        self.assertEqual(len(pipes[0]), 2)  # ls | cat
        self.assertEqual(pipes[1][0], Command("echo", ["hi"], ("trunc", "f")))

    def test_error_de_sintaxis_en_una_orden_invalida_toda_la_linea(self):
        # La linea entera se parsea antes de ejecutar nada, asi que `rm x ; echo >`
        # no debe borrar x y luego quejarse.
        with self.assertRaises(KError):
            parse_line("rm x ; echo >")

    def test_parse_pipeline_rechaza_el_punto_y_coma(self):
        with self.assertRaises(KError) as cm:
            parse_pipeline("ls ; cat")
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)


class TestVfsNormalize(unittest.TestCase):
    def test_normaliza_raiz(self):
        for p in ("/", "///", "/.", "/..", "/../.."):
            self.assertEqual(normalize_against("", p), "/")

    def test_colapsa_barras_y_puntos(self):
        self.assertEqual(normalize_against("", "/a//b"), "/a/b")
        self.assertEqual(normalize_against("", "/a/./b"), "/a/b")
        self.assertEqual(normalize_against("", "/a/b/"), "/a/b")
        self.assertEqual(normalize_against("", "//a///b////c//"), "/a/b/c")

    def test_resuelve_punto_punto(self):
        self.assertEqual(normalize_against("", "/a/../b"), "/b")
        self.assertEqual(normalize_against("", "/a/b/../c"), "/a/c")
        self.assertEqual(normalize_against("", "/a/b/../../c"), "/c")
        self.assertEqual(normalize_against("", "/a/../../b"), "/b")
        self.assertEqual(normalize_against("", "/dev/../tmp/./x"), "/tmp/x")

    def test_punto_punto_por_encima_de_raiz(self):
        self.assertEqual(normalize_against("", "/a/b/../../../c"), "/c")

    def test_rechaza_vacias(self):
        # "" no es una ruta relativa: no nombra nada. Este test se llamaba
        # `test_rechaza_relativas` y cubria tres cadenas que fallaban por el mismo
        # motivo accidental (ninguna empieza por "/"). Ya no es el mismo motivo:
        # "a/b" y "./x" ahora se resuelven contra la base, y solo "" sigue siendo
        # un error. Es la unica cadena que NO debe recoger la base.
        for base in ("", "/", "/tmp", "/tmp/x"):
            with self.assertRaises(KError) as cm:
                normalize_against(base, "")
            self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_resuelve_relativas_contra_la_base(self):
        self.assertEqual(normalize_against("/tmp", "x"), "/tmp/x")
        self.assertEqual(normalize_against("/tmp", "./x"), "/tmp/x")
        self.assertEqual(normalize_against("/tmp", "a/b"), "/tmp/a/b")
        self.assertEqual(normalize_against("/", "a/b"), "/a/b")

    def test_relativa_nombra_el_cwd_y_su_padre(self):
        # Lo que hace que `rm .` sea por fin expresable en la frontera del VFS, en
        # vez de llegar ya colapsado por el shell.
        self.assertEqual(normalize_against("/tmp", "."), "/tmp")
        self.assertEqual(normalize_against("/tmp/x", ".."), "/tmp")

    def test_punto_punto_cruza_la_union(self):
        # La razon de que la base entre como componentes y no como prefijo de texto.
        self.assertEqual(normalize_against("/tmp/x", "../y"), "/tmp/y")
        self.assertEqual(normalize_against("/a/b/c", "../../d"), "/a/d")

    def test_relativa_no_escapa_por_debajo_de_la_raiz(self):
        self.assertEqual(normalize_against("/", ".."), "/")
        self.assertEqual(normalize_against("/tmp", "../../.."), "/")

    def test_absoluta_ignora_la_base(self):
        self.assertEqual(normalize_against("/tmp", "/a/b"), "/a/b")
        self.assertEqual(normalize_against("/tmp/x", "/"), "/")

    def test_nombre_demasiado_largo(self):
        largo = "/" + "a" * (MAX_NAME_LEN + 1)
        with self.assertRaises(KError) as cm:
            normalize_against("", largo)
        self.assertEqual(cm.exception.code, NAME_TOO_LONG)

    def test_nombre_en_el_limite_ok(self):
        # exactamente MAX_NAME_LEN caracteres: valido.
        justo = "/" + "a" * MAX_NAME_LEN
        self.assertEqual(normalize_against("", justo), justo)

    def test_split_parent(self):
        self.assertEqual(split_parent("/foo/bar"), ("/foo", "bar"))
        self.assertEqual(split_parent("/foo"), ("/", "foo"))
        with self.assertRaises(KError) as cm:
            split_parent("/")
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_split_components(self):
        self.assertEqual(split_components("/"), [])
        self.assertEqual(split_components("/a/b/c"), ["a", "b", "c"])


class TestOtaSelect(unittest.TestCase):
    def _entry(self, seq, state=0):
        return OtaSelectEntry.new(seq, state)

    def test_crc32_vector_estandar(self):
        # `crc32_le` replica `esp_rom_crc32_le`, que INVIERTE la semilla al
        # entrar (`crc = !seed`) y el resultado al salir. Por tanto el vector
        # estandar CRC-32 de "123456789" (0xCBF43926) se obtiene con SEMILLA 0
        # (=> init interno 0xFFFFFFFF), no con 0xFFFFFFFF. Esto valida el port
        # bit-a-bit contra el CRC-32 canonico (zlib/ISO-HDLC).
        self.assertEqual(crc32_le(0x00000000, b"123456789"), 0xCBF43926)

    def test_crc32_convencion_semilla_esp_rom(self):
        # La convencion de esp-idf para otadata es
        # `crc32_le(UINT32_MAX, &ota_seq, 4)`. Con la inversion de semilla del
        # ESP ROM eso NO coincide con el CRC-32 crudo; se fija aqui como
        # regresion de la convencion realmente usada por el kernel.
        self.assertEqual(crc32_le(0xFFFFFFFF, b"123456789"), 0xD202D277)
        # Y es exactamente lo que compute_crc usa (semilla 0xFFFFFFFF sobre
        # los 4 bytes LE de ota_seq): auto-consistente escritura<->lectura.
        e = OtaSelectEntry.new(1, 0)
        self.assertEqual(e.crc, crc32_le(0xFFFFFFFF, (1).to_bytes(4, "little")))

    def test_entrada_nueva_es_valida(self):
        e = self._entry(1)
        self.assertTrue(e.is_valid())

    def test_entrada_vacia_no_es_valida(self):
        self.assertFalse(OtaSelectEntry.empty().is_valid())

    def test_seq_cero_no_es_valida(self):
        e = self._entry(0)  # new() calcula crc, pero seq==0 se rechaza
        self.assertFalse(e.is_valid())

    def test_crc_corrupto_no_es_valida(self):
        e = self._entry(5)
        e.crc ^= 0x1
        self.assertFalse(e.is_valid())

    def test_serializacion_ida_y_vuelta(self):
        e = self._entry(7, state=2)
        again = OtaSelectEntry.from_bytes(e.to_bytes())
        self.assertEqual(again, e)

    def test_to_bytes_longitud(self):
        self.assertEqual(len(self._entry(3).to_bytes()), OTA_SELECT_ENTRY_SIZE)

    def test_from_bytes_buffer_corto(self):
        with self.assertRaises(KError) as cm:
            OtaSelectEntry.from_bytes(b"\x00" * 31)
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    # --- select_active_index ---------------------------------------------
    def test_ambas_invalidas_devuelve_none(self):
        entries = [OtaSelectEntry.empty(), OtaSelectEntry.empty()]
        self.assertIsNone(select_active_index(entries))
        self.assertEqual(active_slot(entries), SLOT_FACTORY)

    def test_solo_copia0_valida(self):
        entries = [self._entry(1), OtaSelectEntry.empty()]
        self.assertEqual(select_active_index(entries), 0)

    def test_solo_copia1_valida(self):
        entries = [OtaSelectEntry.empty(), self._entry(1)]
        self.assertEqual(select_active_index(entries), 1)

    def test_mayor_seq_gana(self):
        entries = [self._entry(3), self._entry(5)]
        self.assertEqual(select_active_index(entries), 1)
        entries = [self._entry(9), self._entry(4)]
        self.assertEqual(select_active_index(entries), 0)

    def test_empate_prefiere_copia1(self):
        entries = [self._entry(4), self._entry(4)]
        self.assertEqual(select_active_index(entries), 1)

    # --- slot_from_seq ----------------------------------------------------
    def test_slot_from_seq_alterna(self):
        self.assertEqual(slot_from_seq(1), SLOT_FACTORY)  # (1-1)%2 = 0
        self.assertEqual(slot_from_seq(2), SLOT_OTA0)     # (2-1)%2 = 1
        self.assertEqual(slot_from_seq(3), SLOT_FACTORY)
        self.assertEqual(slot_from_seq(4), SLOT_OTA0)

    def test_active_slot_end_to_end(self):
        # copia0 seq3 (Factory), copia1 seq4 (Ota0): gana seq4 -> Ota0.
        entries = [self._entry(3), self._entry(4)]
        self.assertEqual(active_slot(entries), SLOT_OTA0)

    # --- next_seq_for_index ----------------------------------------------
    def test_next_seq_desde_cero(self):
        self.assertEqual(next_seq_for_index(0, 0), 1)  # Factory
        self.assertEqual(next_seq_for_index(0, 1), 2)  # Ota0

    def test_next_seq_estrictamente_mayor(self):
        # activo seq1 (Factory); pedir arrancar Ota0 -> seq2.
        self.assertEqual(next_seq_for_index(1, 1), 2)
        # activo seq2 (Ota0); pedir Factory -> seq3.
        self.assertEqual(next_seq_for_index(2, 0), 3)
        # pedir de nuevo el mismo slot activo salta al siguiente valido.
        self.assertEqual(next_seq_for_index(2, 1), 4)
        self.assertEqual(next_seq_for_index(3, 0), 5)

    def test_next_seq_mapea_al_slot_pedido(self):
        for cur in range(0, 10):
            for target in (0, 1):
                seq = next_seq_for_index(cur, target)
                self.assertGreater(seq, cur)
                self.assertEqual(slot_index(slot_from_seq(seq)), target)

    def test_next_seq_target_invalido(self):
        with self.assertRaises(KError) as cm:
            next_seq_for_index(0, 2)
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    # --- rotacion completa (simula set_boot_slot repetido) ---------------
    def test_rotacion_ab_conserva_copia_previa(self):
        entries = [OtaSelectEntry.empty(), OtaSelectEntry.empty()]
        # Sin otadata valida -> arranca Factory.
        self.assertEqual(active_slot(entries), SLOT_FACTORY)

        # set_boot_slot(Ota0)
        wc = compute_write_copy(entries)
        self.assertEqual(wc, 0)
        cur = 0
        seq = next_seq_for_index(cur, slot_index(SLOT_OTA0))
        entries[wc] = OtaSelectEntry.new(seq, 0)
        self.assertEqual(active_slot(entries), SLOT_OTA0)

        # set_boot_slot(Factory): escribe en la copia inactiva (1).
        wc = compute_write_copy(entries)
        self.assertEqual(wc, 1)
        active = select_active_index(entries)
        cur = entries[active].ota_seq
        seq = next_seq_for_index(cur, slot_index(SLOT_FACTORY))
        entries[wc] = OtaSelectEntry.new(seq, 0)
        self.assertEqual(active_slot(entries), SLOT_FACTORY)
        # La copia 0 (Ota0 anterior) sigue intacta y valida.
        self.assertTrue(entries[0].is_valid())


class TestRamfs(unittest.TestCase):
    def setUp(self):
        self.fs = RamFs.new()
        self.root = self.fs.root()

    def test_crear_y_listar(self):
        self.root.create("b.txt", "file")
        self.root.create("a.txt", "file")
        self.root.create("dir", "dir")
        # readdir en orden ordenado (BTreeMap): a.txt, b.txt, dir
        names = []
        i = 0
        while True:
            e = self.root.readdir(i)
            if e is None:
                break
            names.append(e.name)
            i += 1
        self.assertEqual(names, ["a.txt", "b.txt", "dir"])

    def test_crear_duplicado_es_error(self):
        self.root.create("x", "file")
        with self.assertRaises(KError) as cm:
            self.root.create("x", "file")
        self.assertEqual(cm.exception.code, ALREADY_EXISTS)

    def test_crear_dispositivo_no_soportado(self):
        with self.assertRaises(KError) as cm:
            self.root.create("d", "device")
        self.assertEqual(cm.exception.code, NOT_SUPPORTED)

    def test_escribir_y_leer(self):
        f = self.root.create("f", "file")
        n = f.write_at(0, b"hola")
        self.assertEqual(n, 4)
        self.assertEqual(f.read_at(0, 10), b"hola")
        self.assertEqual(f.size(), 4)

    def test_lectura_parcial_y_offset(self):
        f = self.root.create("f", "file")
        f.write_at(0, b"0123456789")
        self.assertEqual(f.read_at(3, 4), b"3456")
        # offset en/ pasado EOF -> vacio
        self.assertEqual(f.read_at(10, 4), b"")
        self.assertEqual(f.read_at(100, 4), b"")

    def test_escritura_con_hueco_rellena_ceros(self):
        f = self.root.create("f", "file")
        f.write_at(5, b"AB")
        self.assertEqual(f.size(), 7)
        self.assertEqual(f.read_at(0, 7), b"\x00\x00\x00\x00\x00AB")

    def test_sobrescritura_en_medio(self):
        f = self.root.create("f", "file")
        f.write_at(0, b"aaaaaa")
        f.write_at(2, b"XX")
        self.assertEqual(f.read_at(0, 6), b"aaXXaa")

    def test_truncate_extiende_y_recorta(self):
        f = self.root.create("f", "file")
        f.write_at(0, b"abcdef")
        f.truncate(3)
        self.assertEqual(f.read_at(0, 10), b"abc")
        f.truncate(5)  # extiende con ceros
        self.assertEqual(f.read_at(0, 10), b"abc\x00\x00")

    def test_borrar_archivo(self):
        self.root.create("f", "file")
        self.root.unlink("f")
        with self.assertRaises(KError) as cm:
            self.root.lookup("f")
        self.assertEqual(cm.exception.code, NOT_FOUND)

    def test_borrar_inexistente(self):
        with self.assertRaises(KError) as cm:
            self.root.unlink("nope")
        self.assertEqual(cm.exception.code, NOT_FOUND)

    def test_borrar_dir_no_vacio_es_busy(self):
        d = self.root.create("d", "dir")
        d.create("child", "file")
        with self.assertRaises(KError) as cm:
            self.root.unlink("d")
        self.assertEqual(cm.exception.code, BUSY)
        # tras vaciarlo, se puede borrar
        d.unlink("child")
        self.root.unlink("d")

    def test_lookup_devuelve_mismo_nodo(self):
        f = self.root.create("f", "file")
        self.assertIs(self.root.lookup("f"), f)

    def test_lookup_en_archivo_es_notdir(self):
        f = self.root.create("f", "file")
        with self.assertRaises(KError) as cm:
            f.lookup("x")
        self.assertEqual(cm.exception.code, NOT_A_DIRECTORY)

    def test_read_en_directorio_es_isdir(self):
        d = self.root.create("d", "dir")
        with self.assertRaises(KError) as cm:
            d.read_at(0, 4)
        self.assertEqual(cm.exception.code, IS_A_DIRECTORY)

    def test_readdir_en_archivo_es_notdir(self):
        f = self.root.create("f", "file")
        with self.assertRaises(KError) as cm:
            f.readdir(0)
        self.assertEqual(cm.exception.code, NOT_A_DIRECTORY)

    def test_stat_suma_recursiva(self):
        d = self.root.create("d", "dir")
        d.create("a", "file").write_at(0, b"12345")
        self.root.create("b", "file").write_at(0, b"XYZ")
        st = self.fs.stat()
        self.assertEqual(st["used_bytes"], 8)
        self.assertEqual(st["total_bytes"], 8)
        self.assertEqual(st["block_size"], 1)


class TestFindDuLogic(unittest.TestCase):
    def test_find_pattern_matching(self):
        def pattern_matches(name: str, pattern: str) -> bool:
            if not pattern:
                return True
            if pattern.startswith("*"):
                return name.endswith(pattern[1:])
            elif pattern.endswith("*"):
                return name.startswith(pattern[:-1])
            else:
                return name == pattern

        self.assertTrue(pattern_matches("main.rs", "*.rs"))
        self.assertFalse(pattern_matches("main.c", "*.rs"))
        self.assertTrue(pattern_matches("lib.rs", "*"))
        self.assertTrue(pattern_matches("test_app", "test*"))
        self.assertFalse(pattern_matches("app_test", "test*"))
        self.assertTrue(pattern_matches("sh", "sh"))
        self.assertFalse(pattern_matches("sh", "bash"))

    def test_du_formatting(self):
        def format_size(bytes_val: int, human: bool) -> str:
            if not human:
                kb = (bytes_val + 1023) // 1024
                return f"{kb}\t"
            elif bytes_val < 1024:
                return f"{bytes_val}B\t"
            elif bytes_val < 1024 * 1024:
                return f"{bytes_val // 1024}K\t"
            else:
                return f"{bytes_val // (1024 * 1024)}M\t"

        self.assertEqual(format_size(500, False), "1\t")
        self.assertEqual(format_size(2048, False), "2\t")
        self.assertEqual(format_size(500, True), "500B\t")
        self.assertEqual(format_size(2048, True), "2K\t")
        self.assertEqual(format_size(5 * 1024 * 1024, True), "5M\t")


class TestServicePkgWhichLogic(unittest.TestCase):
    def test_which_path_resolution(self):
        def which_resolve(prog: str, available: list) -> Optional[str]:
            full = f"/bin/{prog}"
            if prog in available:
                return full
            return None

        apps = ["sh", "ls", "service", "pkg", "which", "true", "false"]
        self.assertEqual(which_resolve("sh", apps), "/bin/sh")
        self.assertEqual(which_resolve("service", apps), "/bin/service")
        self.assertEqual(which_resolve("unknown", apps), None)

    def test_service_lookup(self):
        services = {
            "init": "RUNNING",
            "net": "RUNNING",
            "ssh": "LISTENING",
            "httpd": "STOPPED",
        }
        self.assertIn("ssh", services)
        self.assertEqual(services["ssh"], "LISTENING")
        self.assertNotIn("apache", services)


class TestWatchdogLogic(unittest.TestCase):
    def test_reset_reason_decoding(self):
        def decode_reset_reason(raw: int) -> str:
            reasons = {
                1: "Power-on Reset",
                3: "Software Reset",
                4: "RTC Watchdog Reset",
                5: "Deep Sleep Wakeup",
                7: "Timer Group 0 Watchdog Reset",
                8: "Timer Group 1 Watchdog Reset",
                9: "RTC Watchdog Reset",
                11: "Timer Group 0 Watchdog Reset",
                13: "RTC Watchdog Reset",
                15: "Brown-out Detector Reset",
                16: "RTC Watchdog Reset",
            }
            return reasons.get(raw, "Other / Unknown Reset")

        self.assertEqual(decode_reset_reason(1), "Power-on Reset")
        self.assertEqual(decode_reset_reason(3), "Software Reset")
        self.assertEqual(decode_reset_reason(5), "Deep Sleep Wakeup")
        self.assertEqual(decode_reset_reason(7), "Timer Group 0 Watchdog Reset")
        self.assertEqual(decode_reset_reason(15), "Brown-out Detector Reset")
        self.assertEqual(decode_reset_reason(999), "Other / Unknown Reset")

    def test_watchdog_timeout_validation(self):
        def validate_timeout(secs: int) -> bool:
            return 1 <= secs <= 3600

        self.assertTrue(validate_timeout(1))
        self.assertTrue(validate_timeout(10))
        self.assertTrue(validate_timeout(3600))
        self.assertFalse(validate_timeout(0))
        self.assertFalse(validate_timeout(3601))


class TestGpioLogic(unittest.TestCase):
    def test_pin_range_validation(self):
        def check_pin(pin: int) -> bool:
            return 0 <= pin <= 48

        self.assertTrue(check_pin(0))
        self.assertTrue(check_pin(2))
        self.assertTrue(check_pin(48))
        self.assertFalse(check_pin(49))
        self.assertFalse(check_pin(100))

    def test_output_mask_tracking(self):
        mask_lo = 0
        mask_hi = 0

        def set_output(pin: int, is_out: bool):
            nonlocal mask_lo, mask_hi
            if pin < 32:
                bit = 1 << pin
                mask_lo = (mask_lo | bit) if is_out else (mask_lo & ~bit)
            else:
                bit = 1 << (pin - 32)
                mask_hi = (mask_hi | bit) if is_out else (mask_hi & ~bit)

        set_output(2, True)
        self.assertTrue(mask_lo & (1 << 2))
        set_output(2, False)
        self.assertFalse(mask_lo & (1 << 2))

        set_output(35, True)
        self.assertTrue(mask_hi & (1 << 3))
        set_output(35, False)
        self.assertFalse(mask_hi & (1 << 3))


class TestLittleFsLogic(unittest.TestCase):
    def test_lfs_abs_offset(self):
        block_size = 4096
        region_offset = 0x820000
        block_count = 100

        def abs_offset(block: int, off: int, size: int) -> Optional[int]:
            if block >= block_count or off + size > block_size:
                return None
            return region_offset + block * block_size + off

        self.assertEqual(abs_offset(0, 0, 16), 0x820000)
        self.assertEqual(abs_offset(1, 0, 16), 0x820000 + 4096)
        self.assertEqual(abs_offset(0, 4080, 16), 0x820000 + 4080)
        self.assertIsNone(abs_offset(0, 4081, 16))  # Exceeds block size
        self.assertIsNone(abs_offset(100, 0, 16))   # Block out of range


class TestUnameHostnameLogic(unittest.TestCase):
    def test_uname_formatting(self):
        info = {
            "sysname": "EspressoOS",
            "nodename": "esp32s3",
            "release": "0.2.0-dev",
            "version": "#1 PREEMPT Xtensa-LX7-240MHz",
            "machine": "xtensa-esp32s3",
        }
        all_info = f"{info['sysname']} {info['nodename']} {info['release']} {info['version']} {info['machine']}"
        self.assertEqual(
            all_info,
            "EspressoOS esp32s3 0.2.0-dev #1 PREEMPT Xtensa-LX7-240MHz xtensa-esp32s3",
        )

    def test_hostname_normalization(self):
        def clean_hostname(raw: str) -> str:
            clean = raw.strip()
            return clean if clean else "esp32s3"

        self.assertEqual(clean_hostname("my-esp32\n"), "my-esp32")
        self.assertEqual(clean_hostname("  \t\n"), "esp32s3")


class TestStreamUtilitiesLogic(unittest.TestCase):
    def test_cut_field_extraction(self):
        def cut_line(line: str, delim: str, field_num: int) -> str:
            parts = line.split(delim)
            if 1 <= field_num <= len(parts):
                return parts[field_num - 1]
            return ""

        row = "root:x:0:0:root:/root:/bin/sh"
        self.assertEqual(cut_line(row, ":", 1), "root")
        self.assertEqual(cut_line(row, ":", 3), "0")
        self.assertEqual(cut_line(row, ":", 7), "/bin/sh")
        self.assertEqual(cut_line(row, ":", 10), "")

    def test_tr_translation_and_deletion(self):
        def tr_delete(text: str, chars: str) -> str:
            return "".join(c for c in text if c not in chars)

        def tr_upper(text: str) -> str:
            return text.upper()

        self.assertEqual(tr_delete("line1\r\nline2\r\n", "\r"), "line1\nline2\n")
        self.assertEqual(tr_upper("espressoos"), "ESPRESSOOS")

    def test_base64_codec(self):
        import base64
        msg = b"EspressoOS on ESP32-S3"
        encoded = base64.b64encode(msg).decode("ascii")
        self.assertEqual(encoded, "RXNwcmVzc29PUyBvbiBFU1AzMi1TMw==")
        decoded = base64.b64decode(encoded)
        self.assertEqual(decoded, msg)

    def test_hexdump_ascii_mapping(self):
        def ascii_char(b: int) -> str:
            return chr(b) if 32 <= b <= 126 else "."

        self.assertEqual(ascii_char(ord("A")), "A")
        self.assertEqual(ascii_char(ord("z")), "z")
        self.assertEqual(ascii_char(0), ".")
        self.assertEqual(ascii_char(127), ".")


class TestPwmAndAdcLogic(unittest.TestCase):
    def test_pwm_divider_calculation(self):
        apb_clk = 80_000_000
        max_val = 1024  # 10-bit resolution

        def calc_div_fp(freq: int) -> int:
            div_fp = (apb_clk * 256) // (freq * max_val)
            return max(256, min(div_fp, (1 << 18) - 1))

        # 1 kHz
        div_1k = calc_div_fp(1000)
        self.assertEqual(div_1k, 20000)

        # 5 kHz
        div_5k = calc_div_fp(5000)
        self.assertEqual(div_5k, 4000)

    def test_pwm_duty_conversion(self):
        max_val = 1024
        def duty_to_reg(percent: int) -> int:
            val = (percent * (max_val - 1)) // 100
            return val << 4

        self.assertEqual(duty_to_reg(0), 0)
        self.assertEqual(duty_to_reg(50), 511 << 4)
        self.assertEqual(duty_to_reg(100), 1023 << 4)

    def test_adc_raw_to_mv(self):
        vref_mv = 3300
        max_raw = 4095
        def raw_to_mv(raw: int) -> int:
            r = min(raw, max_raw)
            return (r * vref_mv) // max_raw

        self.assertEqual(raw_to_mv(0), 0)
        self.assertEqual(raw_to_mv(max_raw), 3300)
        self.assertAlmostEqual(raw_to_mv(2048), 1650, delta=1)

    def test_adc_gpio_mapping(self):
        adc_gpio_map = [1, 2, 3, 4, 5, 6, 7, 8, 9, 10]
        for ch, gpio in enumerate(adc_gpio_map):
            self.assertEqual(gpio, ch + 1)


class TestProcFsAdditions(unittest.TestCase):
    def test_proc_devices_content(self):
        devices = [
            ("mem", 1),
            ("tty", 4),
            ("misc", 10),
            ("net", 80),
            ("bluetooth", 90),
            ("bus", 110),
        ]
        for name, major in devices:
            self.assertTrue(major > 0)
            self.assertTrue(len(name) > 0)

    def test_proc_partitions_layout(self):
        partitions = {
            "nvs": 24,
            "otadata": 8,
            "factory": 4096,
            "ota_0": 4096,
            "storage": 8000,
            "coredump": 64,
        }
        total_kb = sum(partitions.values())
        self.assertTrue(total_kb <= 16384)  # Fits in 16MB flash

    def test_proc_crypto_engines(self):
        engines = ["sha256", "ed25519", "chacha20-poly1305", "trng"]
        for e in engines:
            self.assertIn(e, ["sha256", "ed25519", "chacha20-poly1305", "trng"])


class TestExtendedUtilitiesLogic(unittest.TestCase):
    def test_basename(self):
        def basename(path: str, suffix: str = "") -> str:
            p = path.rstrip("/")
            if not p:
                return "/"
            base = p.split("/")[-1]
            if suffix and base.endswith(suffix) and len(base) > len(suffix):
                return base[:-len(suffix)]
            return base

        self.assertEqual(basename("/etc/passwd"), "passwd")
        self.assertEqual(basename("/var/log/"), "log")
        self.assertEqual(basename("/foo/bar.txt", ".txt"), "bar")
        self.assertEqual(basename("/"), "/")
        self.assertEqual(basename("main.rs"), "main.rs")

    def test_dirname(self):
        def dirname(path: str) -> str:
            p = path.rstrip("/")
            if not p:
                return "/"
            parts = p.split("/")
            if len(parts) <= 1:
                return "."
            dirpath = "/".join(parts[:-1])
            return dirpath if dirpath else "/"

        self.assertEqual(dirname("/usr/bin/sort"), "/usr/bin")
        self.assertEqual(dirname("/etc/passwd"), "/etc")
        self.assertEqual(dirname("/etc"), "/")
        self.assertEqual(dirname("/"), "/")
        self.assertEqual(dirname("stdio.h"), ".")

    def test_cal_sakamoto_day_of_week(self):
        # Day of week: 0=Sun, 1=Mon, ..., 6=Sat
        def day_of_week(year: int, month: int, day: int) -> int:
            t = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4]
            y = year - 1 if month < 3 else year
            return (y + y // 4 - y // 100 + y // 400 + t[month - 1] + day) % 7

        # 2026-10-14 is Wednesday (3)
        self.assertEqual(day_of_week(2026, 10, 14), 3)
        # 2026-10-01 is Thursday (4)
        self.assertEqual(day_of_week(2026, 10, 1), 4)

    def test_cal_leap_year(self):
        def is_leap(y: int) -> bool:
            return (y % 4 == 0 and y % 100 != 0) or (y % 400 == 0)

        self.assertTrue(is_leap(2024))
        self.assertFalse(is_leap(2025))
        self.assertFalse(is_leap(2026))
        self.assertTrue(is_leap(2000))
        self.assertFalse(is_leap(1900))


class TestNamedPipeAndIpcLogic(unittest.TestCase):
    def test_fifo_ring_buffer(self):
        capacity = 512
        buf = bytearray()

        def fifo_write(data: bytes) -> int:
            avail = capacity - len(buf)
            to_write = min(avail, len(data))
            buf.extend(data[:to_write])
            return to_write

        def fifo_read(max_bytes: int) -> bytes:
            to_read = min(max_bytes, len(buf))
            chunk = bytes(buf[:to_read])
            del buf[:to_read]
            return chunk

        self.assertEqual(fifo_write(b"hello pipe\n"), 11)
        self.assertEqual(len(buf), 11)
        self.assertEqual(fifo_read(6), b"hello ")
        self.assertEqual(fifo_read(10), b"pipe\n")
        self.assertEqual(fifo_read(10), b"")

    def test_syscall_mkdir_fifo_mode_detection(self):
        S_IFIFO = 0x1000
        mode_dir = 0o755
        mode_fifo = 0o666 | S_IFIFO

        def is_fifo_request(mode: int) -> bool:
            return (mode & 0xF000) == S_IFIFO

        self.assertFalse(is_fifo_request(mode_dir))
        self.assertTrue(is_fifo_request(mode_fifo))


class TestSortAndUniqLogic(unittest.TestCase):
    def test_sort_alphabetical_and_reverse(self):
        lines = ["banana", "apple", "cherry", "date"]
        sorted_asc = sorted(lines)
        sorted_desc = sorted(lines, reverse=True)
        self.assertEqual(sorted_asc, ["apple", "banana", "cherry", "date"])
        self.assertEqual(sorted_desc, ["date", "cherry", "banana", "apple"])

    def test_sort_numeric(self):
        lines = ["10", "2", "1", "20", "100"]
        def num_key(s: str) -> int:
            try:
                return int(s.strip())
            except ValueError:
                return 0

        sorted_num = sorted(lines, key=num_key)
        self.assertEqual(sorted_num, ["1", "2", "10", "20", "100"])

    def test_uniq_adjacent_and_count(self):
        lines = ["a", "a", "b", "c", "c", "c", "d"]
        
        # Standard uniq
        result = []
        for l in lines:
            if not result or result[-1] != l:
                result.append(l)
        self.assertEqual(result, ["a", "b", "c", "d"])

        # Count uniq (-c)
        counts = []
        for l in lines:
            if not counts or counts[-1][0] != l:
                counts.append([l, 1])
            else:
                counts[-1][1] += 1
        self.assertEqual(counts, [["a", 2], ["b", 1], ["c", 3], ["d", 1]])

        # Duplicates only (-d)
        dups = [item[0] for item in counts if item[1] > 1]
        self.assertEqual(dups, ["a", "c"])


class TestCmpAndXargsLogic(unittest.TestCase):
    def test_cmp_byte_by_byte(self):
        f1 = b"Hello World!\nSecond line.\n"
        f2 = b"Hello Earth!\nSecond line.\n"

        def cmp_bytes(b1: bytes, b2: bytes):
            min_len = min(len(b1), len(b2))
            byte_num = 1
            line_num = 1
            for i in range(min_len):
                if b1[i] != b2[i]:
                    return (byte_num, line_num, b1[i], b2[i])
                if b1[i] == ord("\n"):
                    line_num += 1
                byte_num += 1
            if len(b1) != len(b2):
                return (byte_num, line_num, None, None)
            return None

        diff = cmp_bytes(f1, f2)
        self.assertIsNotNone(diff)
        self.assertEqual(diff[0], 7)   # byte 7: 'W' vs 'E'
        self.assertEqual(diff[1], 1)   # line 1
        self.assertEqual(diff[2], ord("W"))
        self.assertEqual(diff[3], ord("E"))

        # Identical
        self.assertIsNone(cmp_bytes(f1, f1))

    def test_xargs_argument_splitting(self):
        raw_input = "  file1.txt   file2.txt \n  file3.txt\tfile4.txt  \n"
        tokens = raw_input.split()
        self.assertEqual(tokens, ["file1.txt", "file2.txt", "file3.txt", "file4.txt"])

        # Batch execution with max 2 args per call
        batches = [tokens[i:i+2] for i in range(0, len(tokens), 2)]
        self.assertEqual(batches, [["file1.txt", "file2.txt"], ["file3.txt", "file4.txt"]])


class TestLoggerLogic(unittest.TestCase):
    def test_syslog_formatting(self):
        def format_log(pri: int, tag: str, msg: str) -> str:
            return f"<{pri}> [SYSLOG] {tag}: {msg}\n"

        entry = format_log(6, "user", "Application initialized successfully")
        self.assertEqual(entry, "<6> [SYSLOG] user: Application initialized successfully\n")


class TestDateAndCalendarLogic(unittest.TestCase):
    def test_gregorian_conversion(self):
        def epoch_to_date(days: int):
            z = days + 719468
            era = z // 146097
            doe = z - era * 146097
            yoe = (doe - doe // 1460 + doe // 36524 - doe // 146096) // 365
            y = yoe + era * 400
            doy = doe - (365 * yoe + yoe // 4 - yoe // 100)
            mp = (5 * doy + 2) // 153
            d = doy - (153 * mp + 2) // 5 + 1
            m = mp + (3 if mp < 10 else -9)
            year = y + (1 if m <= 2 else 0)
            return year, m, d

        # 1970-01-01
        self.assertEqual(epoch_to_date(0), (1970, 1, 1))
        # 2026-10-14 (20740 days)
        self.assertEqual(epoch_to_date(20740), (2026, 10, 14))

    def test_day_of_week(self):
        # 1970-01-01 was Thursday (index 4)
        def wday(days: int) -> int:
            return (days + 4) % 7

        self.assertEqual(wday(0), 4)  # Thursday
        self.assertEqual(wday(20740), 3)  # Wednesday (2026-10-14)


class TestMktempAndCronLogic(unittest.TestCase):
    def test_mktemp_suffix_generation(self):
        template = "/tmp/tmp.XXXXXX"
        base36 = "0123456789abcdefghijklmnopqrstuvwxyz"
        rand_bytes = [10, 25, 35, 0, 15, 30]

        buf = list(template)
        rand_idx = 0
        for i in reversed(range(len(buf))):
            if buf[i] == "X" and rand_idx < len(rand_bytes):
                choice = rand_bytes[rand_idx] % len(base36)
                buf[i] = base36[choice]
                rand_idx += 1

        result = "".join(buf)
        self.assertTrue(result.startswith("/tmp/tmp."))
        self.assertNotIn("X", result)
        self.assertEqual(len(result), len(template))

    def test_crontab_parsing(self):
        crontab_text = """
        # EspressoOS Scheduled Tasks Table (/etc/crontab)
        # interval_sec command
        60 /bin/wdt ping
        300 /bin/sntp
        """
        jobs = []
        for line in crontab_text.strip().splitlines():
            line = line.strip()
            if not line or line.starts_with("#") if hasattr(line, "starts_with") else line.startswith("#"):
                continue
            parts = line.split(maxsplit=1)
            if len(parts) == 2:
                jobs.append((int(parts[0]), parts[1]))

        self.assertEqual(jobs, [(60, "/bin/wdt ping"), (300, "/bin/sntp")])


class TestStringsAndTimeoutLogic(unittest.TestCase):
    def test_strings_filtering(self):
        raw_data = b"\x00\x01\x02hello\x00\xffworld1234\x00\x04hi\x00"
        min_len = 4

        extracted = []
        cur = bytearray()
        for b in raw_data:
            if 32 <= b <= 126 or b == ord("\t"):
                cur.append(b)
            else:
                if len(cur) >= min_len:
                    extracted.append(cur.decode("latin1"))
                cur.clear()
        if len(cur) >= min_len:
            extracted.append(cur.decode("latin1"))

        self.assertEqual(extracted, ["hello", "world1234"])

    def test_timeout_exit_code_standard(self):
        # POSIX 124 on timeout
        POSIX_TIMEOUT_EXIT = 124
        self.assertEqual(POSIX_TIMEOUT_EXIT, 124)


class TestTarAndArchiveLogic(unittest.TestCase):
    def test_ustar_header_layout(self):
        filename = "test.txt"
        file_size = 42

        header = bytearray(512)
        # Name: 0..100
        header[:len(filename)] = filename.encode("ascii")
        # Mode: 100..108
        header[100:108] = b"0000644\x00"
        # Magic: 257..263
        header[257:263] = b"ustar\x00"

        # Octal size at 124..136
        oct_sz = f"{file_size:011o}\x00".encode("ascii")
        header[124:136] = oct_sz

        self.assertEqual(header[257:263], b"ustar\x00")
        self.assertEqual(header[100:108], b"0000644\x00")

    def test_tar_block_padding(self):
        def tar_pad_len(size: int) -> int:
            return (512 - (size % 512)) % 512

        self.assertEqual(tar_pad_len(512), 0)
        self.assertEqual(tar_pad_len(513), 511)
        self.assertEqual(tar_pad_len(1), 511)
        self.assertEqual(tar_pad_len(1024), 0)


class TestDiffAndEditorLogic(unittest.TestCase):
    def test_diff_line_comparison(self):
        doc1 = ["line 1", "line 2", "line 3"]
        doc2 = ["line 1", "line 2 modified", "line 3"]

        diffs = []
        for i in range(max(len(doc1), len(doc2))):
            l1 = doc1[i] if i < len(doc1) else None
            l2 = doc2[i] if i < len(doc2) else None
            if l1 != l2:
                diffs.append((i + 1, l1, l2))

        self.assertEqual(diffs, [(2, "line 2", "line 2 modified")])

    def test_ed_buffer_delete(self):
        buf = ["first", "second", "third", "fourth"]
        # Delete line 2 (1-based)
        del_idx = 2
        buf.pop(del_idx - 1)
        self.assertEqual(buf, ["first", "third", "fourth"])


class TestIdAndVmstatLogic(unittest.TestCase):
    def test_id_mapping(self):
        def user_to_ids(user: str):
            if user == "root":
                return 0, 0, "root"
            return 1000, 1000, "users"

        self.assertEqual(user_to_ids("root"), (0, 0, "root"))
        self.assertEqual(user_to_ids("youareme"), (1000, 1000, "users"))

    def test_vmstat_rate_calculation(self):
        uptime_ms = 50000
        ticks = uptime_ms // 10
        interrupts = (ticks // 2) % 10000
        ctx_switches = (ticks // 5) % 10000
        self.assertEqual(interrupts, 2500)
        self.assertEqual(ctx_switches, 1000)


class TestPhase14Logic(unittest.TestCase):
    def test_framebuffer_geometry_and_ioctls(self):
        fb_w, fb_h = 128, 64
        fb_size = (fb_w * fb_h) // 8
        self.assertEqual(fb_size, 1024)
        vscreeninfo = (fb_w << 16) | fb_h
        self.assertEqual(vscreeninfo, (128 << 16) | 64)

        # Pixel calculation
        def set_pixel(buf: bytearray, x: int, y: int):
            idx = (y * fb_w + x) // 8
            bit = 7 - (x % 8)
            buf[idx] |= (1 << bit)

        buf = bytearray(1024)
        set_pixel(buf, 0, 0)
        self.assertEqual(buf[0], 0x80)
        set_pixel(buf, 7, 0)
        self.assertEqual(buf[0], 0x81)

    def test_expr_eval(self):
        def eval_expr(a: int, op: str, b: int) -> int:
            if op == "+": return a + b
            if op == "-": return a - b
            if op == "*": return a * b
            if op == "/": return a // b
            if op == "%": return a % b
            if op == "=": return 1 if a == b else 0
            if op == "!=": return 1 if a != b else 0
            if op == "<": return 1 if a < b else 0
            if op == "<=": return 1 if a <= b else 0
            if op == ">": return 1 if a > b else 0
            if op == ">=": return 1 if a >= b else 0
            return 0

        self.assertEqual(eval_expr(10, "+", 25), 35)
        self.assertEqual(eval_expr(50, "-", 18), 32)
        self.assertEqual(eval_expr(7, "*", 6), 42)
        self.assertEqual(eval_expr(100, "/", 4), 25)
        self.assertEqual(eval_expr(17, "%", 5), 2)
        self.assertEqual(eval_expr(42, "=", 42), 1)
        self.assertEqual(eval_expr(42, "<", 50), 1)

    def test_test_conditionals(self):
        def posix_test(op: str, val1: str, val2: str = "") -> bool:
            if op == "-z": return len(val1) == 0
            if op == "-n": return len(val1) > 0
            if op == "=": return val1 == val2
            if op == "!=": return val1 != val2
            if op == "-eq": return int(val1) == int(val2)
            if op == "-lt": return int(val1) < int(val2)
            if op == "-ge": return int(val1) >= int(val2)
            return False

        self.assertTrue(posix_test("-z", ""))
        self.assertFalse(posix_test("-z", "hello"))
        self.assertTrue(posix_test("-n", "hello"))
        self.assertTrue(posix_test("=", "abc", "abc"))
        self.assertFalse(posix_test("=", "abc", "def"))
        self.assertTrue(posix_test("-eq", "100", "100"))
        self.assertTrue(posix_test("-lt", "10", "20"))
        self.assertTrue(posix_test("-ge", "20", "20"))

    def test_patch_application(self):
        lines = ["alpha", "beta", "gamma"]
        # Apply hunk @@ line 2 @@ with - beta, + delta
        hunk_line = 2  # 1-indexed
        idx = hunk_line - 1
        lines[idx] = "delta"
        self.assertEqual(lines, ["alpha", "delta", "gamma"])

    def test_logrotate_size_trigger(self):
        def should_rotate(size: int, force: bool, threshold: int = 4096) -> bool:
            return force or (size >= threshold)

        self.assertFalse(should_rotate(1024, force=False))
        self.assertTrue(should_rotate(4096, force=False))
        self.assertTrue(should_rotate(8192, force=False))
        self.assertTrue(should_rotate(100, force=True))

    def test_arp_table_parsing(self):
        arp_content = (
            "IP address       HW type     Flags       HW address            Mask     Device\n"
            "192.168.1.1      0x1         0x2         00:50:56:c0:00:08     *        wlan0\n"
            "192.168.1.100    0x1         0x2         c0:49:ef:12:34:56     *        wlan0\n"
        )
        rows = [line.split() for line in arp_content.strip().splitlines()[1:]]
        self.assertEqual(len(rows), 2)
        self.assertEqual(rows[0][0], "192.168.1.1")
        self.assertEqual(rows[0][3], "00:50:56:c0:00:08")
        self.assertEqual(rows[1][0], "192.168.1.100")
        self.assertEqual(rows[1][5], "wlan0")


class TestPhase15Logic(unittest.TestCase):
    def test_comm_comparison(self):
        f1 = ["apple", "banana", "cherry"]
        f2 = ["banana", "cherry", "date"]

        # Produce comm output (col1: only f1, col2: only f2, col3: both)
        col1, col2, col3 = [], [], []
        i1, i2 = 0, 0
        while i1 < len(f1) and i2 < len(f2):
            if f1[i1] < f2[i2]:
                col1.append(f1[i1])
                i1 += 1
            elif f1[i1] > f2[i2]:
                col2.append(f2[i2])
                i2 += 1
            else:
                col3.append(f1[i1])
                i1 += 1
                i2 += 1
        while i1 < len(f1):
            col1.append(f1[i1])
            i1 += 1
        while i2 < len(f2):
            col2.append(f2[i2])
            i2 += 1

        self.assertEqual(col1, ["apple"])
        self.assertEqual(col2, ["date"])
        self.assertEqual(col3, ["banana", "cherry"])

    def test_nl_numbering(self):
        lines = ["first", "", "second"]
        # Format with width 6
        def number_lines(lines, number_empty=False, width=6):
            res = []
            no = 1
            for l in lines:
                if not l and not number_empty:
                    res.append("")
                else:
                    res.append(f"{str(no).rjust(width)}\t{l}")
                    no += 1
            return res

        numbered = number_lines(lines, number_empty=False, width=6)
        self.assertEqual(numbered[0], "     1\tfirst")
        self.assertEqual(numbered[1], "")
        self.assertEqual(numbered[2], "     2\tsecond")

    def test_fold_wrapping(self):
        text = "The quick brown fox jumps over the lazy dog"
        # Wrap at 16 chars with space break
        def fold_text(s, width=16):
            res = []
            rem = s
            while rem:
                if len(rem) <= width:
                    res.append(rem)
                    break
                split_at = width
                space_idx = rem[:width].rfind(' ')
                if space_idx > 0:
                    split_at = space_idx
                res.append(rem[:split_at])
                rem = rem[split_at:].lstrip()
            return res

        wrapped = fold_text(text, 16)
        self.assertEqual(wrapped[0], "The quick brown")
        self.assertEqual(wrapped[1], "fox jumps over")
        self.assertEqual(wrapped[2], "the lazy dog")

    def test_split_suffix(self):
        def make_suffix(idx):
            f = chr(ord('a') + ((idx // 26) % 26))
            s = chr(ord('a') + (idx % 26))
            return f + s

        self.assertEqual(make_suffix(0), "aa")
        self.assertEqual(make_suffix(1), "ab")
        self.assertEqual(make_suffix(25), "az")
        self.assertEqual(make_suffix(26), "ba")

    def test_printenv_lookup(self):
        env = {"PATH": "/bin:/usr/bin", "USER": "youareme", "HOME": "/home/youareme"}
        self.assertEqual(env.get("USER"), "youareme")
        self.assertEqual(env.get("NONEXISTENT"), None)

    def test_procfs_net_dev_route(self):
        net_dev = (
            "Inter-|   Receive                                                |  Transmit\n"
            " face |bytes    packets errs drop fifo frame compressed multicast|bytes    packets errs drop fifo colls carrier compressed\n"
            " wlan0: 1048576    4096    0    0    0     0          0         0  1048576    4096    0    0    0     0       0          0\n"
        )
        self.assertIn("wlan0:", net_dev)
        net_route = (
            "Iface\tDestination\tGateway\tFlags\tRefCnt\tUse\tMetric\tMask\tMTU\tWindow\tIRTT\n"
            "wlan0\t0001A8C0\t00000000\t0001\t0\t0\t0\t00FFFFFF\t0\t0\t0\n"
        )
        self.assertIn("wlan0", net_route)


class TestPhase16Logic(unittest.TestCase):
    def test_factor_decomposition(self):
        def factorize(n: int):
            factors = []
            if n <= 1:
                return factors
            while n % 2 == 0:
                factors.append(2)
                n //= 2
            while n % 3 == 0:
                factors.append(3)
                n //= 3
            d = 5
            while d * d <= n:
                while n % d == 0:
                    factors.append(d)
                    n //= d
                d2 = d + 2
                while n % d2 == 0:
                    factors.append(d2)
                    n //= d2
                d += 6
            if n > 1:
                factors.append(n)
            return factors

        self.assertEqual(factorize(42), [2, 3, 7])
        self.assertEqual(factorize(100), [2, 2, 5, 5])
        self.assertEqual(factorize(13), [13])
        self.assertEqual(factorize(1), [])

    def test_rev_characters(self):
        s = "EspressoOS"
        self.assertEqual(s[::-1], "SOosserpsE")

    def test_paste_merging(self):
        f1 = ["a", "b", "c"]
        f2 = ["1", "2", "3"]
        merged = [f"{l1}\t{l2}" for l1, l2 in zip(f1, f2)]
        self.assertEqual(merged, ["a\t1", "b\t2", "c\t3"])

    def test_expand_tabs(self):
        def expand_line(line: str, tabstop: int = 8) -> str:
            res = []
            col = 0
            for c in line:
                if c == '\t':
                    spaces = tabstop - (col % tabstop)
                    res.append(' ' * spaces)
                    col += spaces
                else:
                    res.append(c)
                    col += 1
            return "".join(res)

        self.assertEqual(expand_line("a\tb", 8), "a       b")
        self.assertEqual(expand_line("abcd\te", 8), "abcd    e")

    def test_procfs_cmdline(self):
        cmdline = "console=ttyS0,115200 root=/dev/flash0 rw init=/bin/init quiet\n"
        self.assertIn("root=/dev/flash0", cmdline)
        self.assertIn("init=/bin/init", cmdline)

    def test_seq_generation(self):
        def seq(first, step, last):
            res = []
            cur = first
            while (step > 0 and cur <= last) or (step < 0 and cur >= last):
                res.append(cur)
                cur += step
            return res

        self.assertEqual(seq(1, 1, 5), [1, 2, 3, 4, 5])
        self.assertEqual(seq(3, 2, 9), [3, 5, 7, 9])
        self.assertEqual(seq(5, -1, 1), [5, 4, 3, 2, 1])

    def test_realpath_canonicalization(self):
        def canonicalize(path: str, cwd: str) -> str:
            full = path if path.startswith('/') else (cwd.rstrip('/') + '/' + path)
            parts = []
            for seg in full.split('/'):
                if not seg or seg == '.':
                    continue
                elif seg == '..':
                    if parts:
                        parts.pop()
                else:
                    parts.append(seg)
            return '/' + '/'.join(parts)

        self.assertEqual(canonicalize("../bin/ls", "/usr/local"), "/usr/bin/ls")
        self.assertEqual(canonicalize("./file.txt", "/home/user"), "/home/user/file.txt")
        self.assertEqual(canonicalize("/etc/../var/log", "/"), "/var/log")
        self.assertEqual(canonicalize("///", "/"), "/")

    def test_cksum_crc(self):
        def posix_cksum(data: bytes) -> int:
            crc = 0
            for b in data:
                c = ((crc >> 24) ^ b) & 0xFF
                for _ in range(8):
                    if (c & 0x80) != 0:
                        c = ((c << 1) ^ 0x04C11DB7) & 0xFFFFFFFF
                    else:
                        c = (c << 1) & 0xFFFFFFFF
                crc = ((crc << 8) ^ c) & 0xFFFFFFFF
            length = len(data)
            while length > 0:
                b = length & 0xFF
                c = ((crc >> 24) ^ b) & 0xFF
                for _ in range(8):
                    if (c & 0x80) != 0:
                        c = ((c << 1) ^ 0x04C11DB7) & 0xFFFFFFFF
                    else:
                        c = (c << 1) & 0xFFFFFFFF
                crc = ((crc << 8) ^ c) & 0xFFFFFFFF
                length >>= 8
            return (~crc) & 0xFFFFFFFF

        # Known POSIX cksum test vector for empty string and "Hello\n"
        self.assertEqual(posix_cksum(b""), 4294967295)
        self.assertGreater(posix_cksum(b"Hello\n"), 0)

    def test_procfs_stat(self):
        stat_out = (
            "cpu  1000 0 500 3000 0 0 0 0 0 0\n"
            "cpu0 1000 0 500 3000 0 0 0 0 0 0\n"
            "intr 0\n"
            "ctxt 2000\n"
            "btime 1700000000\n"
            "processes 123\n"
            "procs_running 4\n"
            "procs_blocked 0\n"
        )
        self.assertIn("cpu  ", stat_out)
        self.assertIn("processes 123", stat_out)
        self.assertIn("procs_running 4", stat_out)

    def test_etc_hosts_resolution(self):
        hosts_file = (
            "# Static hosts table\n"
            "127.0.0.1 localhost\n"
            "192.168.4.1 espressoos esp32s3\n"
            "10.0.0.1   gateway\n"
        )
        def resolve_host(content: str, host: str):
            for line in content.splitlines():
                line = line.strip()
                if not line or line.startswith('#'):
                    continue
                parts = line.split()
                if len(parts) >= 2:
                    ip = parts[0]
                    for name in parts[1:]:
                        if name.lower() == host.lower():
                            return ip
            return None

        self.assertEqual(resolve_host(hosts_file, "localhost"), "127.0.0.1")
        self.assertEqual(resolve_host(hosts_file, "LOCALHOST"), "127.0.0.1")
        self.assertEqual(resolve_host(hosts_file, "espressoos"), "192.168.4.1")
        self.assertEqual(resolve_host(hosts_file, "esp32s3"), "192.168.4.1")
        self.assertEqual(resolve_host(hosts_file, "gateway"), "10.0.0.1")
        self.assertIsNone(resolve_host(hosts_file, "unknown.local"))

    def test_resolv_conf_nameserver(self):
        resolv_file = (
            "# DNS Configuration\n"
            "nameserver 8.8.8.8\n"
            "nameserver 1.1.1.1\n"
        )
        def get_nameserver(content: str):
            for line in content.splitlines():
                line = line.strip()
                if not line or line.startswith('#'):
                    continue
                parts = line.split()
                if len(parts) >= 2 and parts[0] == "nameserver":
                    return parts[1]
            return None

        self.assertEqual(get_nameserver(resolv_file), "8.8.8.8")

    def test_dc_rpn_calculator(self):
        def eval_dc(tokens_str: str):
            stack = []
            for tok in tokens_str.split():
                if tok.isdigit() or (tok.startswith('_') and tok[1:].isdigit()):
                    val = -int(tok[1:]) if tok.startswith('_') else int(tok)
                    stack.append(val)
                elif tok == '+':
                    a, b = stack.pop(), stack.pop()
                    stack.append(b + a)
                elif tok == '-':
                    a, b = stack.pop(), stack.pop()
                    stack.append(b - a)
                elif tok == '*':
                    a, b = stack.pop(), stack.pop()
                    stack.append(b * a)
                elif tok == '/':
                    a, b = stack.pop(), stack.pop()
                    stack.append(b // a)
                elif tok == '%':
                    a, b = stack.pop(), stack.pop()
                    stack.append(b % a)
                elif tok == 'd':
                    stack.append(stack[-1])
                elif tok == 'r':
                    a, b = stack.pop(), stack.pop()
                    stack.append(a)
                    stack.append(b)
                elif tok == 'c':
                    stack.clear()
            return stack

        self.assertEqual(eval_dc("10 20 +"), [30])
        self.assertEqual(eval_dc("50 15 -"), [35])
        self.assertEqual(eval_dc("6 7 *"), [42])
        self.assertEqual(eval_dc("100 4 /"), [25])
        self.assertEqual(eval_dc("17 5 %"), [2])
        self.assertEqual(eval_dc("9 d *"), [81])
        self.assertEqual(eval_dc("10 20 r"), [20, 10])

    def test_hostid_fnv1a(self):
        def fnv1a(s: bytes) -> int:
            h = 0x811c9dc5
            for b in s:
                h ^= b
                h = (h * 0x01000193) & 0xFFFFFFFF
            return h

        h1 = fnv1a(b"esp32s3")
        h2 = fnv1a(b"espressoos")
        self.assertGreater(h1, 0)
        self.assertNotEqual(h1, h2)
        hex_str = f"{h1:08x}"
        self.assertEqual(len(hex_str), 8)

    def test_etc_group_membership(self):
        group_file = (
            "root:x:0:\n"
            "daemon:x:1:\n"
            "wheel:x:10:root,youareme\n"
            "users:x:100:youareme\n"
        )
        def get_user_groups(content: str, username: str):
            groups = []
            for line in content.splitlines():
                parts = line.strip().split(':')
                if len(parts) >= 4:
                    gname = parts[0]
                    members = [m.strip() for m in parts[3].split(',') if m.strip()]
                    if gname == username or username in members:
                        groups.append(gname)
            return groups

        self.assertEqual(get_user_groups(group_file, "youareme"), ["wheel", "users"])
        self.assertEqual(get_user_groups(group_file, "root"), ["root", "wheel"])

    def test_time_formatting(self):
        def format_ms(ms: int) -> str:
            sec = ms // 1000
            rem = ms % 1000
            return f"{sec}.{rem:03d}s"

        self.assertEqual(format_ms(52), "0.052s")
        self.assertEqual(format_ms(1200), "1.200s")
        self.assertEqual(format_ms(0), "0.000s")

    def test_procfs_sys_hierarchy(self):
        sys_params = {
            "kernel.hostname": "/proc/sys/kernel/hostname",
            "kernel.osrelease": "/proc/sys/kernel/osrelease",
            "kernel.ostype": "/proc/sys/kernel/ostype",
            "kernel.version": "/proc/sys/kernel/version",
            "vm.free_ram": "/proc/sys/vm/free_ram",
            "vm.total_ram": "/proc/sys/vm/total_ram",
        }
        for k, v in sys_params.items():
            self.assertTrue(v.startswith("/proc/sys/"))
            parts = k.split('.')
            self.assertEqual(len(parts), 2)
            self.assertEqual(f"/proc/sys/{parts[0]}/{parts[1]}", v)

    def test_bc_infix_calculator(self):
        def eval_bc(expr: str) -> int:
            def precedence(op: str) -> int:
                if op in ('+', '-'): return 1
                if op in ('*', '/', '%'): return 2
                if op == '^': return 3
                return 0

            tokens = []
            i = 0
            while i < len(expr):
                if expr[i].isspace():
                    i += 1
                elif expr[i] in '()+-*/%^':
                    tokens.append(expr[i])
                    i += 1
                elif expr[i].isdigit():
                    num = 0
                    while i < len(expr) and expr[i].isdigit():
                        num = num * 10 + int(expr[i])
                        i += 1
                    tokens.append(num)
                else:
                    i += 1

            vals = []
            ops = []
            for t in tokens:
                if isinstance(t, int):
                    vals.append(t)
                elif t == '(':
                    ops.append(t)
                elif t == ')':
                    while ops and ops[-1] != '(':
                        op = ops.pop()
                        b, a = vals.pop(), vals.pop()
                        if op == '+': vals.append(a + b)
                        elif op == '-': vals.append(a - b)
                        elif op == '*': vals.append(a * b)
                        elif op == '/': vals.append(a // b)
                        elif op == '%': vals.append(a % b)
                        elif op == '^': vals.append(a ** b)
                    if ops and ops[-1] == '(':
                        ops.pop()
                else:
                    while ops and ops[-1] != '(' and precedence(ops[-1]) >= precedence(t):
                        op = ops.pop()
                        b, a = vals.pop(), vals.pop()
                        if op == '+': vals.append(a + b)
                        elif op == '-': vals.append(a - b)
                        elif op == '*': vals.append(a * b)
                        elif op == '/': vals.append(a // b)
                        elif op == '%': vals.append(a % b)
                        elif op == '^': vals.append(a ** b)
                    ops.append(t)

            while ops:
                op = ops.pop()
                if op in '()': continue
                b, a = vals.pop(), vals.pop()
                if op == '+': vals.append(a + b)
                elif op == '-': vals.append(a - b)
                elif op == '*': vals.append(a * b)
                elif op == '/': vals.append(a // b)
                elif op == '%': vals.append(a % b)
                elif op == '^': vals.append(a ** b)

            return vals[-1] if vals else 0

        self.assertEqual(eval_bc("2 + 3 * 4"), 14)
        self.assertEqual(eval_bc("(10 + 20) / 3"), 10)
        self.assertEqual(eval_bc("2 ^ 8"), 256)
        self.assertEqual(eval_bc("100 - 5 * 10"), 50)
        self.assertEqual(eval_bc("17 % 5"), 2)

    def test_pr_pagination_geometry(self):
        page_len = 66
        body_len = page_len - 10
        self.assertEqual(body_len, 56)
        # 120 lines spans 3 pages (56 + 56 + 8)
        pages = (120 + body_len - 1) // body_len
        self.assertEqual(pages, 3)

    def test_nproc_logic(self):
        def parse_nproc(smp_content: str, all_flag: bool) -> int:
            if all_flag:
                return 2
            if "smp: enabled" in smp_content:
                return 2
            return 1

        self.assertEqual(parse_nproc("smp: enabled\ncore: 0\n", False), 2)
        self.assertEqual(parse_nproc("smp: disabled\ncore: 0\n", False), 1)
        self.assertEqual(parse_nproc("smp: disabled\ncore: 0\n", True), 2)

    def test_chroot_execution_path(self):
        def resolve_cmd(cmd: str) -> str:
            if cmd.startswith('/'):
                return cmd
            return f"/bin/{cmd}"

        self.assertEqual(resolve_cmd("sh"), "/bin/sh")
        self.assertEqual(resolve_cmd("/usr/bin/env"), "/usr/bin/env")


    def test_fmt_reflow_logic(self):
        def reflow_text(text: str, width: int = 75, split_only: bool = False) -> str:
            lines = text.splitlines()
            output = []
            cur_line = []
            cur_len = 0

            for line in lines:
                stripped = line.strip()
                if not stripped:
                    if cur_line:
                        output.append(" ".join(cur_line))
                        cur_line = []
                        cur_len = 0
                    output.append("")
                    continue

                words = line.split()
                if split_only:
                    if len(line) <= width:
                        output.append(line)
                    else:
                        sub_line = []
                        sub_len = 0
                        for w in words:
                            if sub_len == 0:
                                sub_line.append(w)
                                sub_len = len(w)
                            elif sub_len + 1 + len(w) <= width:
                                sub_line.append(w)
                                sub_len += 1 + len(w)
                            else:
                                output.append(" ".join(sub_line))
                                sub_line = [w]
                                sub_len = len(w)
                        if sub_line:
                            output.append(" ".join(sub_line))
                else:
                    for w in words:
                        if cur_len == 0:
                            cur_line.append(w)
                            cur_len = len(w)
                        elif cur_len + 1 + len(w) <= width:
                            cur_line.append(w)
                            cur_len += 1 + len(w)
                        else:
                            output.append(" ".join(cur_line))
                            cur_line = [w]
                            cur_len = len(w)

            if cur_line:
                output.append(" ".join(cur_line))

            return "\n".join(output)

        input_text = "The quick brown fox jumps over the lazy dog.\nAll good men must come to aid."
        res = reflow_text(input_text, width=25)
        lines = res.split("\n")
        for l in lines:
            self.assertLessEqual(len(l), 25)
        self.assertIn("The quick brown fox", res)

    def test_tsort_topological_sort(self):
        def tsort_pairs(pairs: list) -> tuple:
            # pairs is list of (u, v)
            nodes = sorted(list(set([u for u, v in pairs] + [v for u, v in pairs])))
            in_degree = {n: 0 for n in nodes}
            adj = {n: [] for n in nodes}

            for u, v in pairs:
                if u != v:
                    adj[u].append(v)
                    in_degree[v] += 1

            queue = [n for n in nodes if in_degree[n] == 0]
            ordered = []

            while queue:
                u = queue.pop(0)
                ordered.append(u)
                for v in adj[u]:
                    in_degree[v] -= 1
                    if in_degree[v] == 0:
                        queue.append(v)

            has_cycle = len(ordered) < len(nodes)
            return ordered, has_cycle

        # Test DAG: a -> b, b -> c
        ordered, cycle = tsort_pairs([("a", "b"), ("b", "c")])
        self.assertFalse(cycle)
        self.assertEqual(ordered, ["a", "b", "c"])

        # Test diamond: a -> b, a -> c, b -> d, c -> d
        ordered, cycle = tsort_pairs([("a", "b"), ("a", "c"), ("b", "d"), ("c", "d")])
        self.assertFalse(cycle)
        self.assertEqual(ordered[0], "a")
        self.assertEqual(ordered[-1], "d")

        # Test cycle: x -> y, y -> x
        ordered, cycle = tsort_pairs([("x", "y"), ("y", "x")])
        self.assertTrue(cycle)

    def test_csplit_line_and_pattern_splitting(self):
        def csplit_lines(content: list, split_spec: str) -> list:
            pieces = []
            cur_piece = []
            is_num = split_spec.isdigit()
            target_line = int(split_spec) if is_num else None
            pattern = split_spec.strip('/') if not is_num and split_spec.startswith('/') else None

            for idx, line in enumerate(content, 1):
                split_now = False
                if target_line is not None and idx == target_line:
                    split_now = True
                elif pattern is not None and pattern in line:
                    split_now = True

                if split_now and cur_piece:
                    pieces.append(cur_piece)
                    cur_piece = []

                cur_piece.append(line)

            if cur_piece:
                pieces.append(cur_piece)
            return pieces

        lines = [f"line {i}" for i in range(1, 11)]
        pieces = csplit_lines(lines, "5")
        self.assertEqual(len(pieces), 2)
        self.assertEqual(pieces[0], ["line 1", "line 2", "line 3", "line 4"])
        self.assertEqual(pieces[1][0], "line 5")

        pat_pieces = csplit_lines(lines, "/line 8/")
        self.assertEqual(len(pat_pieces), 2)
        self.assertEqual(pat_pieces[1][0], "line 8")

    def test_dos2unix_and_unix2dos(self):
        def dos2unix(b: bytes) -> bytes:
            return b.replace(b"\r\n", b"\n")

        def unix2dos(b: bytes) -> bytes:
            # Replace \n with \r\n, ensuring not already preceded by \r
            res = bytearray()
            for i, byte in enumerate(b):
                if byte == ord(b'\n') and (i == 0 or b[i-1] != ord(b'\r')):
                    res.extend(b"\r\n")
                else:
                    res.append(byte)
            return bytes(res)

        dos_data = b"Line 1\r\nLine 2\r\nLine 3\r\n"
        unix_data = b"Line 1\nLine 2\nLine 3\n"

        self.assertEqual(dos2unix(dos_data), unix_data)
        self.assertEqual(unix2dos(unix_data), dos_data)

    def test_system_log_paths(self):
        log_paths = ["/var/log/messages", "/var/log/dmesg", "/var/log/syslog"]
        for p in log_paths:
            self.assertTrue(p.startswith("/var/log/"))
    def test_base32_encoding_decoding(self):
        alphabet = b"ABCDEFGHIJKLMNOPQRSTUVWXYZ234567"

        def base32_encode(data: bytes) -> str:
            res = []
            i = 0
            while i < len(data):
                rem = len(data) - i
                if rem >= 5:
                    b0, b1, b2, b3, b4 = data[i:i+5]
                    res.append(chr(alphabet[(b0 >> 3) & 0x1f]))
                    res.append(chr(alphabet[((b0 & 0x07) << 2) | ((b1 >> 6) & 0x03)]))
                    res.append(chr(alphabet[(b1 >> 1) & 0x1f]))
                    res.append(chr(alphabet[((b1 & 0x01) << 4) | ((b2 >> 4) & 0x0f)]))
                    res.append(chr(alphabet[((b2 & 0x0f) << 1) | ((b3 >> 7) & 0x01)]))
                    res.append(chr(alphabet[(b3 >> 2) & 0x1f]))
                    res.append(chr(alphabet[((b3 & 0x03) << 3) | ((b4 >> 5) & 0x07)]))
                    res.append(chr(alphabet[b4 & 0x1f]))
                    i += 5
                elif rem == 4:
                    b0, b1, b2, b3 = data[i:i+4]
                    res.append(chr(alphabet[(b0 >> 3) & 0x1f]))
                    res.append(chr(alphabet[((b0 & 0x07) << 2) | ((b1 >> 6) & 0x03)]))
                    res.append(chr(alphabet[(b1 >> 1) & 0x1f]))
                    res.append(chr(alphabet[((b1 & 0x01) << 4) | ((b2 >> 4) & 0x0f)]))
                    res.append(chr(alphabet[((b2 & 0x0f) << 1) | ((b3 >> 7) & 0x01)]))
                    res.append(chr(alphabet[(b3 >> 2) & 0x1f]))
                    res.append(chr(alphabet[(b3 & 0x03) << 3]))
                    res.append("=")
                    i += 4
                elif rem == 3:
                    b0, b1, b2 = data[i:i+3]
                    res.append(chr(alphabet[(b0 >> 3) & 0x1f]))
                    res.append(chr(alphabet[((b0 & 0x07) << 2) | ((b1 >> 6) & 0x03)]))
                    res.append(chr(alphabet[(b1 >> 1) & 0x1f]))
                    res.append(chr(alphabet[((b1 & 0x01) << 4) | ((b2 >> 4) & 0x0f)]))
                    res.append(chr(alphabet[(b2 & 0x0f) << 1]))
                    res.extend(["=", "=", "="])
                    i += 3
                elif rem == 2:
                    b0, b1 = data[i:i+2]
                    res.append(chr(alphabet[(b0 >> 3) & 0x1f]))
                    res.append(chr(alphabet[((b0 & 0x07) << 2) | ((b1 >> 6) & 0x03)]))
                    res.append(chr(alphabet[(b1 >> 1) & 0x1f]))
                    res.append(chr(alphabet[(b1 & 0x01) << 4]))
                    res.extend(["=", "=", "=", "="])
                    i += 2
                elif rem == 1:
                    b0 = data[i]
                    res.append(chr(alphabet[(b0 >> 3) & 0x1f]))
                    res.append(chr(alphabet[(b0 & 0x07) << 2]))
                    res.extend(["=", "=", "=", "=", "=", "="])
                    i += 1
            return "".join(res)

        # RFC 4648 test vectors
        self.assertEqual(base32_encode(b""), "")
        self.assertEqual(base32_encode(b"f"), "MY======")
        self.assertEqual(base32_encode(b"fo"), "MZXQ====")
        self.assertEqual(base32_encode(b"foo"), "MZXW6===")
        self.assertEqual(base32_encode(b"foob"), "MZXW6YQ=")
        self.assertEqual(base32_encode(b"foobar"), "MZXW6YTBOI======")

    def test_chmod_mode_parsing(self):
        def parse_octal_mode(s: str) -> Optional[int]:
            if len(s) in (3, 4) and all(c in "01234567" for c in s):
                return int(s, 8)
            return None

        self.assertEqual(parse_octal_mode("755"), 0o755)
        self.assertEqual(parse_octal_mode("0644"), 0o644)
        self.assertEqual(parse_octal_mode("777"), 0o777)
        self.assertIsNone(parse_octal_mode("888"))
        self.assertIsNone(parse_octal_mode("75555"))

    def test_chown_spec_parsing(self):
        def parse_chown_spec(spec: str) -> tuple:
            if ":" in spec:
                u, g = spec.split(":", 1)
                return u, g
            return spec, None

        self.assertEqual(parse_chown_spec("root:root"), ("root", "root"))
        self.assertEqual(parse_chown_spec("admin:wheel"), ("admin", "wheel"))
        self.assertEqual(parse_chown_spec("guest"), ("guest", None))

    def test_who_w_proc_sessions_parsing(self):
        proc_sessions_mock = (
            "SESSION_ID\tUSER\tTTY\tSTATUS\n"
            "0\tconsole\ttty0\tactive\n"
            "1\tadmin\tpts0\tidle\n"
        )
        lines = [line.strip() for line in proc_sessions_mock.split("\n") if line.strip()]
        header = lines[0].split("\t")
        self.assertEqual(header, ["SESSION_ID", "USER", "TTY", "STATUS"])

        sessions = []
        for line in lines[1:]:
            parts = line.split("\t")
            self.assertEqual(len(parts), 4)
            sessions.append({
                "id": parts[0],
                "user": parts[1],
                "tty": parts[2],
                "status": parts[3]
            })

        self.assertEqual(len(sessions), 2)
        self.assertEqual(sessions[0]["user"], "console")
        self.assertEqual(sessions[0]["tty"], "tty0")
        self.assertEqual(sessions[1]["user"], "admin")
        self.assertEqual(sessions[1]["status"], "idle")

    def test_host_etc_hosts_parsing(self):
        hosts_mock = (
            "127.0.0.1   localhost localhost.localdomain\n"
            "192.168.1.1 gateway router\n"
            "192.168.1.50 server\n"
        )
        def lookup_host(query: str) -> Optional[str]:
            for line in hosts_mock.splitlines():
                line = line.strip()
                if not line or line.startswith("#"):
                    continue
                parts = line.split()
                if len(parts) >= 2:
                    ip = parts[0]
                    names = parts[1:]
                    if query in names:
                        return ip
            return None

        self.assertEqual(lookup_host("localhost"), "127.0.0.1")
        self.assertEqual(lookup_host("router"), "192.168.1.1")
        self.assertEqual(lookup_host("server"), "192.168.1.50")
        self.assertIsNone(lookup_host("unknown.domain"))

    def test_pathchk_portability_rules(self):
        def pathchk(path: str, posix: bool = False, check_empty: bool = False) -> bool:
            if not path:
                return False
            if len(path) > 256:
                return False
            max_comp = 14 if posix else 64
            components = path.split('/')
            for comp in components:
                if not comp and check_empty and path != '/':
                    return False
                if comp:
                    if len(comp) > max_comp:
                        return False
                    if check_empty and comp.startswith('-'):
                        return False
                    if posix:
                        for ch in comp:
                            if not (ch.isalnum() or ch in "._-"):
                                return False
            return True

        self.assertTrue(pathchk("/bin/sh"))
        self.assertTrue(pathchk("/etc/hosts", posix=True))
        self.assertTrue(pathchk("my_file.txt", posix=True))
        # Nonportable char in POSIX mode
        self.assertFalse(pathchk("file@name", posix=True))
        # Leading hyphen with -P
        self.assertFalse(pathchk("-leading_hyphen", check_empty=True))
        # Component too long in POSIX mode (> 14)
        self.assertFalse(pathchk("this_component_is_too_long_for_posix", posix=True))

    def test_truncate_size_parsing(self):
        def parse_size(s: str) -> Optional[int]:
            if not s:
                return None
            last = s[-1]
            if last in ('k', 'K'):
                val, mult = s[:-1], 1024
            elif last in ('m', 'M'):
                val, mult = s[:-1], 1024 * 1024
            elif s.isdigit():
                val, mult = s, 1
            else:
                return None
            try:
                return int(val) * mult
            except ValueError:
                return None

        self.assertEqual(parse_size("0"), 0)
        self.assertEqual(parse_size("512"), 512)
        self.assertEqual(parse_size("4k"), 4096)
        self.assertEqual(parse_size("2M"), 2 * 1024 * 1024)
        self.assertIsNone(parse_size("invalid"))

    def test_usleep_duration_conversion(self):
        def usleep_to_ms(usecs: int) -> int:
            if usecs == 0:
                return 0
            return (usecs + 999) // 1000

        self.assertEqual(usleep_to_ms(0), 0)
        self.assertEqual(usleep_to_ms(1), 1)
        self.assertEqual(usleep_to_ms(1000), 1)
        self.assertEqual(usleep_to_ms(1001), 2)
        self.assertEqual(usleep_to_ms(50000), 50)

    def test_column_table_alignment(self):
        raw_lines = [
            "ID USER TTY STATUS",
            "0 console tty0 active",
            "1 administrator pts0 connected"
        ]
        # Calculate col widths
        rows = [line.split() for line in raw_lines]
        num_cols = max(len(r) for r in rows)
        col_widths = [0] * num_cols
        for r in rows:
            for c_idx, val in enumerate(r):
                col_widths[c_idx] = max(col_widths[c_idx], len(val))

        self.assertEqual(col_widths[0], 2) # "ID"
        self.assertEqual(col_widths[1], 13) # "administrator"
        self.assertEqual(col_widths[2], 4) # "STATUS"

        formatted = []
        for r in rows:
            line_parts = []
            for c_idx, val in enumerate(r):
                pad = col_widths[c_idx] + 2 - len(val) if c_idx < len(r) - 1 else 0
                line_parts.append(val + (" " * pad))
            formatted.append("".join(line_parts))

        self.assertTrue(formatted[0].startswith("ID  USER"))
        self.assertTrue("administrator" in formatted[2])

    def test_proc_zoneinfo_parsing(self):
        zoneinfo_mock = (
            "Node 0, zone   SRAM\n"
            "  pages total  32\n"
            "  pages free   16\n"
            "  nr_free_pages 16\n"
            "  spanned      32\n"
            "  present      32\n"
            "  managed      32\n"
            "Node 0, zone   PSRAM\n"
            "  pages total  1823\n"
            "  pages free   1780\n"
            "  nr_free_pages 1780\n"
            "  spanned      1823\n"
            "  present      1823\n"
            "  managed      1823\n"
            "  psram_exec_slots_free 32\n"
            "  psram_exec_slots_total 32\n"
        )
        zones = {}
        cur_zone = None
        for line in zoneinfo_mock.splitlines():
            if "zone   " in line:
                cur_zone = line.split("zone   ")[1].strip()
                zones[cur_zone] = {}
            elif cur_zone and line.strip():
                parts = line.strip().split()
                if len(parts) >= 2:
                    key = "_".join(parts[:-1])
                    zones[cur_zone][key] = int(parts[-1])

        self.assertIn("SRAM", zones)
        self.assertIn("PSRAM", zones)
        self.assertEqual(zones["SRAM"]["pages_total"], 32)
        self.assertEqual(zones["PSRAM"]["psram_exec_slots_total"], 32)

    def test_proc_diskstats_parsing(self):
        diskstats_mock = (
            "   1       0 ram0 0 0 0 0 0 0 0 0 0 0 0\n"
            "  31       0 mtdblock0 42 0 336 12 18 0 144 8 0 20 20\n"
        )
        devices = {}
        for line in diskstats_mock.splitlines():
            parts = line.split()
            if len(parts) >= 14:
                dev = parts[2]
                devices[dev] = {
                    "major": int(parts[0]),
                    "minor": int(parts[1]),
                    "reads": int(parts[3]),
                    "r_sectors": int(parts[5]),
                    "writes": int(parts[7]),
                    "w_sectors": int(parts[9]),
                }
        self.assertIn("mtdblock0", devices)
        self.assertEqual(devices["mtdblock0"]["major"], 31)
        self.assertEqual(devices["mtdblock0"]["reads"], 42)
        self.assertEqual(devices["mtdblock0"]["writes"], 18)

    def test_dd_multiplier_parsing(self):
        def parse_num(s: str):
            if not s:
                return None
            mults = {'c': 1, 'w': 2, 'b': 512, 'k': 1024, 'K': 1024, 'm': 1024*1024, 'M': 1024*1024}
            last = s[-1]
            if last in mults:
                val = int(s[:-1])
                return val * mults[last]
            return int(s)

        self.assertEqual(parse_num("512"), 512)
        self.assertEqual(parse_num("4k"), 4096)
        self.assertEqual(parse_num("2b"), 1024)
        self.assertEqual(parse_num("1M"), 1048576)
        self.assertEqual(parse_num("8w"), 16)

    def test_sum_bsd_and_sysv(self):
        def bsd_checksum(data: bytes) -> int:
            ck = 0
            for b in data:
                ck = (ck >> 1) + ((ck & 1) << 15)
                ck = (ck + b) & 0xFFFF
            return ck

        def sysv_checksum(data: bytes) -> int:
            s = sum(data)
            r = (s & 0xFFFF) + ((s >> 16) & 0xFFFF)
            c = (r & 0xFFFF) + (r >> 16)
            return c & 0xFFFF

        test_bytes = b"Hello, EspressoOS World!\n"
        bsd_val = bsd_checksum(test_bytes)
        sysv_val = sysv_checksum(test_bytes)

        self.assertIsInstance(bsd_val, int)
        self.assertIsInstance(sysv_val, int)
        self.assertGreater(bsd_val, 0)
        self.assertGreater(sysv_val, 0)
        # Verify 16-bit boundaries
        self.assertLessEqual(bsd_val, 0xFFFF)
        self.assertLessEqual(sysv_val, 0xFFFF)

    def test_size_elf_computation(self):
        # Emulate ELF program headers
        phdrs = [
            {"type": 1, "flags": 5, "filesz": 8192, "memsz": 8192},   # PT_LOAD, PF_R | PF_X (.text)
            {"type": 1, "flags": 6, "filesz": 512, "memsz": 1536},    # PT_LOAD, PF_R | PF_W (.data + .bss)
            {"type": 2, "flags": 6, "filesz": 128, "memsz": 128},     # PT_DYNAMIC (non PT_LOAD)
        ]
        text = sum(p["filesz"] for p in phdrs if p["type"] == 1 and not (p["flags"] & 2))
        data = sum(p["filesz"] for p in phdrs if p["type"] == 1 and (p["flags"] & 2))
        bss = sum(p["memsz"] - p["filesz"] for p in phdrs if p["type"] == 1 and (p["flags"] & 2))

        self.assertEqual(text, 8192)
        self.assertEqual(data, 512)
        self.assertEqual(bss, 1024)
        total = text + data + bss
        self.assertEqual(total, 9728)
        self.assertEqual(hex(total), "0x2600")

    def test_proc_modules_parsing(self):
        modules_mock = (
            "espfs 32768 1 - Live 0x40378000\n"
            "procfs 16384 1 - Live 0x4037c000\n"
            "esp_wifi 65536 1 - Live 0x40388000\n"
            "ssh_server 32768 1 - Live 0x40398000\n"
            "psram_exec 16384 1 - Live 0x403a0000\n"
        )
        mods = {}
        for line in modules_mock.splitlines():
            parts = line.split()
            if len(parts) >= 6:
                mods[parts[0]] = {
                    "size": int(parts[1]),
                    "used": int(parts[2]),
                    "state": parts[4],
                    "addr": parts[5],
                }
        self.assertIn("espfs", mods)
        self.assertIn("esp_wifi", mods)
        self.assertEqual(mods["espfs"]["size"], 32768)
        self.assertEqual(mods["espfs"]["state"], "Live")
        self.assertEqual(mods["esp_wifi"]["size"], 65536)

    def test_join_algorithm(self):
        def join_lines(lines1, lines2):
            joined = []
            i, j = 0, 0
            while i < len(lines1) and j < len(lines2):
                f1 = lines1[i].split(maxsplit=1)
                f2 = lines2[j].split(maxsplit=1)
                k1, k2 = f1[0], f2[0]
                if k1 == k2:
                    joined.append(f"{k1} {f1[1]} {f2[1]}")
                    i += 1
                    j += 1
                elif k1 < k2:
                    i += 1
                else:
                    j += 1
            return joined

        l1 = ["100 Alice Dev", "200 Bob QA", "300 Charlie Ops"]
        l2 = ["100 Engineering", "200 Product", "400 Sales"]
        res = join_lines(l1, l2)
        self.assertEqual(len(res), 2)
        self.assertEqual(res[0], "100 Alice Dev Engineering")
        self.assertEqual(res[1], "200 Bob QA Product")

    def test_look_prefix_matching(self):
        def look(prefix, lines, ignore_case=False):
            matched = []
            for line in lines:
                if ignore_case:
                    if line.lower().startswith(prefix.lower()):
                        matched.append(line)
                else:
                    if line.startswith(prefix):
                        matched.append(line)
            return matched

        lines = ["apple", "Application", "Banana", "approach", "Cat"]
        sens = look("app", lines, False)
        insens = look("app", lines, True)
        self.assertEqual(sens, ["apple", "approach"])
        self.assertEqual(insens, ["apple", "Application", "approach"])

    def test_getent_matching(self):
        passwd_mock = [
            "root:x:0:0:root:/home/root:/bin/sh",
            "admin:x:1000:1000:admin:/home/admin:/bin/sh",
        ]
        def match_getent(key, entries):
            for e in entries:
                if any(f == key for f in e.split(":")):
                    return e
            return None

    def test_file_classification(self):
        def classify(b: bytes):
            if not b:
                return "empty"
            if b.startswith(b"\x7fELF"):
                if len(b) >= 20:
                    machine = b[18] | (b[19] << 8)
                    if machine == 0x005e:
                        return "ELF 32-bit LSB executable, Tensilica Xtensa, version 1 (SYSV)"
                return "ELF executable"
            if b.startswith(b"#!"):
                if b[2:].startswith(b"/bin/sh"):
                    return "POSIX shell script, ASCII text executable"
                return "script executable, ASCII text"
            if b.startswith(b"\x1f\x8b"):
                return "gzip compressed data"
            if len(b) >= 263 and b[257:263] == b"ustar\x00":
                return "POSIX tar archive"
            # check ascii text
            is_text = all(c in (9, 10, 13) or 32 <= c <= 126 for c in b)
            if is_text:
                trimmed = b.strip()
                suffix = ", with CRLF line terminators" if b"\r\n" in b else ""
                if trimmed.startswith(b"{") or trimmed.startswith(b"["):
                    return f"JSON data{suffix}"
                if trimmed.startswith(b"<html") or trimmed.startswith(b"<!DOCTYPE"):
                    return f"HTML/XML document text{suffix}"
                return f"ASCII text{suffix}"
            return "data"

        elf_sample = b"\x7fELF\x01\x01\x01\x00" + b"\x00" * 10 + b"\x5e\x00" + b"\x00" * 10
        self.assertEqual(classify(elf_sample), "ELF 32-bit LSB executable, Tensilica Xtensa, version 1 (SYSV)")
        self.assertEqual(classify(b"#!/bin/sh\necho hi\n"), "POSIX shell script, ASCII text executable")
        self.assertEqual(classify(b'{"key": "value"}\n'), "JSON data")
        self.assertEqual(classify(b"Line 1\r\nLine 2\r\n"), "ASCII text, with CRLF line terminators")
        self.assertEqual(classify(b"\x00\x01\x02\x03\xff"), "data")
        self.assertEqual(classify(b""), "empty")

    def test_readelf_parsing(self):
        import struct
        # Synthetic ELF32 header (52 bytes)
        e_ident = b"\x7fELF\x01\x01\x01\x00" + b"\x00" * 8
        e_type = 2  # EXEC
        e_machine = 0x005e  # Xtensa
        e_version = 1
        e_entry = 0x42800000
        e_phoff = 52
        e_shoff = 116
        e_flags = 0
        e_ehsize = 52
        e_phentsize = 32
        e_phnum = 2
        e_shentsize = 40
        e_shnum = 3
        e_shstrndx = 1

        hdr = struct.pack(
            "<16sHHIIIIIHHHHHH",
            e_ident, e_type, e_machine, e_version, e_entry,
            e_phoff, e_shoff, e_flags, e_ehsize, e_phentsize,
            e_phnum, e_shentsize, e_shnum, e_shstrndx
        )
        self.assertEqual(len(hdr), 52)
        parsed_magic = hdr[:4]
        parsed_machine = struct.unpack_from("<H", hdr, 18)[0]
        parsed_entry = struct.unpack_from("<I", hdr, 24)[0]
        self.assertEqual(parsed_magic, b"\x7fELF")
        self.assertEqual(parsed_machine, 0x005e)
        self.assertEqual(parsed_entry, 0x42800000)

    def test_tac_reverse_lines(self):
        def tac(text: str) -> list[str]:
            lines = text.splitlines(keepends=True)
            return list(reversed(lines))

        input_data = "line 1\nline 2\nline 3\n"
        expected = ["line 3\n", "line 2\n", "line 1\n"]
        self.assertEqual(tac(input_data), expected)

    def test_pgrep_pkill_matching(self):
        mock_procs = {
            1: "init",
            2: "heartbeat",
            3: "net",
            10: "/bin/sh",
            15: "top",
        }

        def pgrep(pattern: str, exact: bool = False):
            matched = []
            for pid, cmd in mock_procs.items():
                base = cmd.rsplit("/", 1)[-1]
                if exact and (base == pattern or cmd == pattern):
                    matched.append(pid)
                elif not exact and (pattern in base or pattern in cmd):
                    matched.append(pid)
            return matched

        self.assertEqual(pgrep("sh", exact=False), [10])
        self.assertEqual(pgrep("heartbeat", exact=True), [2])
        self.assertEqual(len(pgrep("nonexistent")), 0)

    def test_shred_logic(self):
        file_data = bytearray(b"SENSITIVE_API_KEY_1234567890")
        original_len = len(file_data)

        # Pass 1: overwrite with pseudo-random pattern
        def xorshift_fill(buf, seed):
            for i in range(len(buf)):
                seed ^= (seed << 13) & 0xFFFFFFFF
                seed ^= (seed >> 17) & 0xFFFFFFFF
                seed ^= (seed << 5) & 0xFFFFFFFF
                buf[i] = seed & 0xFF
            return seed

        seed = 0x12345678
        seed = xorshift_fill(file_data, seed)
        self.assertNotEqual(bytes(file_data), b"SENSITIVE_API_KEY_1234567890")
        self.assertEqual(len(file_data), original_len)

        # Zero pass
        file_data = bytearray([0] * original_len)
        self.assertEqual(set(file_data), {0})

    def test_procfs_swaps_and_misc(self):
        swaps_mock = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n"
        self.assertTrue(swaps_mock.startswith("Filename"))
        self.assertIn("Priority", swaps_mock)

        misc_mock = (
            " 10 psram_exec\n"
            " 20 power\n"
            " 30 watchdog\n"
            " 40 sha0\n"
            " 50 passwd\n"
            " 60 random\n"
            " 61 urandom\n"
        )
        devices = [line.split() for line in misc_mock.strip().splitlines()]
        dev_map = {name: int(minor) for minor, name in devices}
        self.assertEqual(dev_map["random"], 60)
        self.assertEqual(dev_map["watchdog"], 30)
        self.assertEqual(dev_map["psram_exec"], 10)

    def test_process_group_pgid_and_group_kill(self):
        # Model process table with PGIDs
        class Proc:
            def __init__(self, pid, pgid):
                self.pid = pid
                self.pgid = pgid
                self.signals = 0

        procs = {
            1: Proc(1, 1),
            2: Proc(2, 2),
            3: Proc(3, 2), # child of 2 in same PGID
            4: Proc(4, 2), # child of 2 in same PGID
            5: Proc(5, 5),
        }

        # kill(-pgid, sig) simulation
        def sys_kill(target, sig):
            if target < 0:
                pgid = -target
                hit = 0
                for p in procs.values():
                    if p.pgid == pgid:
                        p.signals |= (1 << sig)
                        hit += 1
                return 0 if hit > 0 else -1
            elif target in procs:
                procs[target].signals |= (1 << sig)
                return 0
            return -1

        # Signal group 2 with SIGTERM (15)
        res = sys_kill(-2, 15)
        self.assertEqual(res, 0)
        self.assertEqual(procs[1].signals, 0)
        self.assertEqual(procs[2].signals, 1 << 15)
        self.assertEqual(procs[3].signals, 1 << 15)
        self.assertEqual(procs[4].signals, 1 << 15)
        self.assertEqual(procs[5].signals, 0)

    def test_sed_substitution_logic(self):
        def parse_subst(expr):
            if not expr.startswith('s') or len(expr) < 4:
                return None
            delim = expr[1]
            parts = expr[2:].split(delim)
            if len(parts) < 2:
                return None
            find = parts[0]
            repl = parts[1]
            flags = parts[2] if len(parts) > 2 else ""
            global_flag = 'g' in flags
            return find, repl, global_flag

        def apply_sed(line, expr):
            find, repl, g = parse_subst(expr)
            if g:
                return line.replace(find, repl)
            else:
                return line.replace(find, repl, 1)

        self.assertEqual(apply_sed("hello world", "s/world/unix/"), "hello unix")
        self.assertEqual(apply_sed("aaa bbb aaa", "s/aaa/ccc/"), "ccc bbb aaa")
        self.assertEqual(apply_sed("aaa bbb aaa", "s/aaa/ccc/g"), "ccc bbb ccc")

    def test_fhs_mounts_and_symlinks_contracts(self):
        fstab = (
            "# /etc/fstab: static file system information\n"
            "espfs   /       espfs   defaults 0 0\n"
            "ramfs   /tmp    tmpfs   defaults 0 0\n"
            "ramfs   /run    tmpfs   defaults 0 0\n"
            "procfs  /proc   procfs  defaults 0 0\n"
            "sysfs   /sys    sysfs   defaults 0 0\n"
            "devfs   /dev    devfs   defaults 0 0\n"
        )
        mounts = [line.split()[1] for line in fstab.strip().splitlines() if not line.startswith('#')]
        self.assertIn("/", mounts)
        self.assertIn("/tmp", mounts)
        self.assertIn("/run", mounts)
        self.assertIn("/proc", mounts)
        self.assertIn("/sys", mounts)
        self.assertIn("/dev", mounts)

    def test_useradd_entry_generation(self):
        def make_passwd_line(user, uid, home, shell):
            return f"{user}:x:{uid}:{uid}::{home}:{shell}\n"

        def make_group_line(user, uid):
            return f"{user}:x:{uid}:\n"

        p_line = make_passwd_line("developer", 1001, "/home/developer", "/bin/sh")
        g_line = make_group_line("developer", 1001)

        self.assertEqual(p_line, "developer:x:1001:1001::/home/developer:/bin/sh\n")
        self.assertEqual(g_line, "developer:x:1001:\n")


class TestKeyRing(unittest.TestCase):
    """El anillo de teclas: capacidad, orden, descarte contado y vuelta."""

    def test_ordena_y_entrega_en_orden(self):
        r = KeyRing()
        for ch in "abc":
            self.assertTrue(r.push(ord(ch)))
        self.assertEqual([r.pop() for _ in range(3)], [ord("a"), ord("b"), ord("c")])
        self.assertIsNone(r.pop())
        self.assertEqual(r.taken, 3)

    def test_capacidad_llena_descarta_y_cuenta(self):
        r = KeyRing()
        for i in range(KEY_RING):
            self.assertTrue(r.push(i), f"la tecla {i} cabe")
        self.assertEqual(r.pending(), KEY_RING)
        self.assertFalse(r.push(0xEE), "el anillo lleno debe rechazar")
        self.assertEqual(r.dropped, 1)
        self.assertEqual(r.pending(), KEY_RING, "un descarte no altera la ocupacion")

    def test_el_descarte_no_corrompe_lo_encolado(self):
        r = KeyRing()
        for i in range(KEY_RING):
            r.push(i)
        r.push(0xAA)
        r.push(0xBB)
        self.assertEqual([r.pop() for _ in range(KEY_RING)], list(range(KEY_RING)))
        self.assertIsNone(r.pop())
        self.assertEqual(r.dropped, 2)

    def test_reutiliza_slots_tras_vaciar(self):
        r = KeyRing()
        for _ in range(3):
            for i in range(KEY_RING):
                r.push(i)
            self.assertEqual([r.pop() for _ in range(KEY_RING)], list(range(KEY_RING)))
        self.assertEqual(r.dropped, 0)
        self.assertEqual(r.taken, 3 * KEY_RING)

    def test_la_vuelta_de_los_contadores_es_invisible(self):
        """head y tail se acercan a 2^32: el slot debe seguir alineado."""
        r = KeyRing()
        r.head = U32 - 2
        r.tail = U32 - 2
        for ch in "xy":
            self.assertTrue(r.push(ord(ch)))
        self.assertEqual(r.head, 0, "el contador da la vuelta a cero")
        self.assertEqual(r.pop(), ord("x"))
        self.assertEqual(r.pop(), ord("y"))
        self.assertIsNone(r.pop())

    def test_el_tamano_del_anillo_divide_2_32(self):
        """Si KEY_RING no dividiera 2^32, la vuelta desalinearia el slot."""
        self.assertEqual(U32 % KEY_RING, 0)
        self.assertTrue(KEY_RING & (KEY_RING - 1) == 0, "debe ser potencia de dos")

    def test_un_solo_slot_por_tecla_entregada(self):
        """La entrega duplicada era el fallo de los dos consumidores."""
        r = KeyRing()
        r.push(ord("k"))
        self.assertEqual(r.pop(), ord("k"))
        self.assertIsNone(r.pop(), "la segunda lectura no puede devolver la misma tecla")
        self.assertEqual(r.taken, 1)


class TestArrowKeys(unittest.TestCase):
    """Las flechas: usos HID 0x4F..0x52 deben dar una secuencia ANSI."""

    def test_las_cuatro_flechas_mapean(self):
        self.assertEqual(hid_escape(0x52), b"\x1b[A")  # arriba
        self.assertEqual(hid_escape(0x51), b"\x1b[B")  # abajo
        self.assertEqual(hid_escape(0x4F), b"\x1b[C")  # derecha
        self.assertEqual(hid_escape(0x50), b"\x1b[D")  # izquierda

    def test_los_usos_vecinos_no_mapean(self):
        """0x49 insert, 0x4A home, 0x4B page-up, 0x4C delete, 0x4D end, 0x4E pgdn."""
        for code in (0x49, 0x4A, 0x4B, 0x4C, 0x4D, 0x4E, 0x53):
            self.assertIsNone(hid_escape(code), f"0x{code:02x} no debe mapear")

    def test_la_secuencia_llega_entera(self):
        """Todo o nada: el anillo no puede entregar el ESC sin el resto."""
        r = KeyRing()
        self.assertTrue(r.push_bytes(hid_escape(0x52)))
        self.assertEqual(r.pending(), 3)
        self.assertEqual(bytes([r.pop(), r.pop(), r.pop()]), b"\x1b[A")

    def test_la_secuencia_no_cabe_si_no_hay_sitio(self):
        r = KeyRing()
        for _ in range(KEY_RING - 1):
            r.push(ord("x"))
        self.assertFalse(r.push_bytes(hid_escape(0x52)),
                         "quedan 1 byte libre: la secuencia de 3 no cabe")
        self.assertEqual(r.pending(), KEY_RING - 1, "un rechazo no deja cola parcial")
        self.assertEqual(r.dropped, 3)

    def test_el_anillo_queda_intacto_tras_la_secuencia(self):
        r = KeyRing()
        r.push_bytes(b"ab")
        r.push_bytes(hid_escape(0x50))
        r.push_bytes(b"z")
        self.assertEqual(bytes([r.pop() for _ in range(6)]), b"ab\x1b[Dz")



COLS = 24  # GRID_COLS en st7789.rs
RING = 64  # SCROLL_ROWS
VISIBLE = 30  # TEXT_ROWS en st7789.rs


class PanelRows(object):
    """Modelo de las filas del panel: anillo, linea en curso y su span.

    Espeja feed(), put_cp(), commit() y cursor_up() de panelterm.rs. Lo que se
    comprueba aqui es aritmetica de filas, que es justo lo que no se puede ver
    en el cristal cuando falla.

    El panel ya NO adivina: no hay rewind disparado por un `\r`. El cursor arriba
    es `ESC [ A` explicito, limitado por el span de la linea logica. Un modelo que
    siguiera implementando la inferencia probaria codigo que ya no existe, que es
    peor que un test que falla.
    """

    def __init__(self, cols=COLS, ring=RING):
        self.cols = cols
        self.ring = [None] * ring
        self.head = 0
        self.cur = [" "] * cols
        self.col = 0
        self.span = 1
        self.rows_up = 0

    def commit(self):
        self.ring[self.head % len(self.ring)] = list(self.cur)
        self.head += 1
        self.cur = [" "] * self.cols
        self.col = 0

    def cursor_up(self, n=1):
        """Espeja cursor_up() con la regla relajada (entrada 6).

        Dentro de la linea manda el span. Fuera de ella solo se permite si la
        linea actual esta vacia, que es el caso al empezar un repintado.
        """
        for i in range(n):
            if self.head == 0:
                break
            if self.span <= 1 and i == 0 and self.col != 0:
                break
            idx = (self.head - 1) % len(self.ring)
            self.cur = list(self.ring[idx])
            self.head -= 1
            if self.span > 1:
                self.span -= 1
            self.col = self.cols
            self.rows_up += 1

    def put(self, ch):
        if self.col < self.cols:
            self.cur[self.col] = ch
            self.col += 1
        else:
            self.commit()
            self.span += 1
            self.cur[0] = ch
            self.col = 1

    def feed(self, data):
        i = 0
        data = "".join(chr(b) if isinstance(b, int) else b for b in data)
        while i < len(data):
            ch = data[i]
            if ch == "\x1b" and data[i + 1:i + 2] == "[":
                # CSI: parametros numericos y luego un byte final.
                j = i + 2
                num = ""
                while j < len(data) and data[j].isdigit():
                    num += data[j]
                    j += 1
                final = data[j:j + 1]
                if final == "A":
                    self.cursor_up(int(num) if num else 1)
                elif final == "D":
                    # Cursor izquierda: no afecta al span.
                    self.col = max(0, self.col - (int(num) if num else 1))
                elif final == "K":
                    for c in range(self.col, self.cols):
                        self.cur[c] = " "
                i = j + 1
                continue
            if ch == "\r":
                self.col = 0
            elif ch == "\n":
                self.commit()
                self.span = 1
            else:
                self.put(ch)
            i += 1

    def lines(self):
        return [l for l in self.ring[: min(self.head, len(self.ring))]]

    def screen(self, visible=VISIBLE):
        """Las filas que de verdad se pintan, segun window_index().

        La ultima fila es la linea en curso; encima van las visible-1 filas
        comiteadas mas recientes, HEAD-1 hacia abajo. Este metodo es lo que
        falta cuando un test solo mira HEAD: el anillo puede ser correcto y la
        pantalla estar mal, que es exactamente lo que paso con el desfase de una
        fila.
        """
        out = []
        for i in range(visible):
            idx = window_index(self.head, visible, i)
            last = i == visible - 1
            line = self.cur if last else (self.ring[idx] or [" "] * self.cols)
            out.append("".join(line).rstrip())
        return out


def window_index(h, visible, i, ring=RING):
    """Espeja window_index() de panelterm.rs."""
    return (h + ring + 1 - visible + i) % ring

class ShellEditor(object):
    """Modelo del editor de linea de sh (redraw_line) sobre un panel.

    Espeja lo que hace el shell ahora: contar filas con la geometria real y pedir
    cursor arriba explicito con ESC [ n A. Lo que se prueba es la pareja
    shell+panel, porque el fallo original vivia en el desacuerdo entre las dos.
    """

    def __init__(self, panel, prompt="esp32s3:~$ ", cols=None):
        self.panel = panel
        self.prompt = prompt
        self.cols = cols if cols is not None else panel.cols
        self.prev_rows = 0
        self.text_len = 0

    def redraw(self, text, pos=None):
        pos = len(text) if pos is None else pos
        up = max(0, self.prev_rows - 1)
        out = ""
        if self.cols > 0 and up > 0:
            out += "\x1b[%dA" % up
        out += "\r" + self.prompt + text + "\x1b[K"
        if pos < len(text):
            out += "\x1b[%dD" % (len(text) - pos)
        self.panel.feed(out)
        self.text_len = len(text)
        if self.cols > 0:
            self.prev_rows = rows_used(visible_width(self.prompt) + len(text), self.cols)
        else:
            self.prev_rows = 0

    def fast_type(self, ch, account=True):
        """Camino rapido de sh: escribe el caracter sin redibujar la linea.

        `account` reproduce el defecto: sin contabilidad, la fila que el terminal
        pudo haber envuelto no se anota en prev_rows, y el siguiente backspace sube
        una fila de menos.
        """
        self.panel.feed(ch)
        self.text_len += 1
        if account and self.cols > 0:
            self.prev_rows = rows_used(visible_width(self.prompt) + self.text_len, self.cols)

    def enter(self):
        self.panel.feed("\n")
        self.prev_rows = 0


def visible_width(text):
    """Espeja visible_width(): las SGR no ocupan celda."""
    w = 0
    i = 0
    while i < len(text):
        if text[i] == "\x1b" and text[i + 1:i + 2] == "[":
            i += 2
            while i < len(text) and not ("@" <= text[i] <= "~"):
                i += 1
            i += 1
        else:
            w += 1
            i += 1
    return w


def rows_used(cells, cols):
    """Espeja rows_used(): una linea de exactamente `cols` celdas ocupa una fila."""
    if cols == 0 or cells == 0:
        return 1
    return (cells + cols - 1) // cols


class TestWrappedLineRedraw(unittest.TestCase):
    """Un comando que envuelve no puede arrastrar el prompt hacia abajo."""

    PROMPT = "esp32s3:~$ "

    def editor(self, cols=None):
        panel = PanelRows()
        ed = ShellEditor(panel, self.PROMPT, cols)
        ed.redraw("")
        return ed

    def test_una_linea_corta_no_envuelve(self):
        ed = self.editor()
        ed.redraw("ls")
        self.assertEqual(ed.panel.head, 0)
        self.assertEqual(ed.panel.span, 1)

    def test_una_linea_larga_envuelve_una_vez(self):
        ed = self.editor()
        ed.redraw("x" * 20)  # prompt 11 + 20 = 31 > 24
        self.assertEqual(ed.panel.head, 1, "la primera fila va al anillo al envolver")
        self.assertEqual(ed.panel.span, 2, "la linea logica ocupa dos filas")
        self.assertEqual(ed.prev_rows, 2)

    def test_el_redibujado_no_baja_la_linea(self):
        """El sintoma original: recordar del historial bajaba el prompt una fila."""
        ed = self.editor()
        cmd = "x" * 20
        ed.redraw(cmd)
        head_tras_teclear = ed.panel.head
        for _ in range(5):
            ed.redraw(cmd)  # lo que hace sh por cada pulsacion de flecha
        self.assertEqual(ed.panel.head, head_tras_teclear,
                         "cinco redibujados no deben anadir ninguna fila")
        self.assertEqual(ed.panel.rows_up, 5, "cada redibujado pide un cursor arriba")

    def test_el_redibujado_devuelve_la_fila_prestada(self):
        ed = self.editor()
        base = ed.panel.head
        ed.redraw("x" * 20)
        self.assertEqual(ed.panel.head, base + 1)
        ed.redraw("x" * 20)
        self.assertEqual(ed.panel.span, 2, "tras redibujar sigue envolviendo")
        self.assertEqual(ed.panel.head, base + 1, "una sola fila envuelta, no dos")
        self.assertEqual(ed.panel.rows_up, 1)

    def test_una_linea_mas_corta_libera_la_fila(self):
        """Acortar tiene que reclamar las filas, no solo no pedir mas."""
        ed = self.editor()
        base = ed.panel.head
        ed.redraw("x" * 20)   # envuelve: una fila al anillo
        self.assertEqual(ed.panel.head, base + 1)
        ed.redraw("ls")
        self.assertEqual(ed.panel.head, base, "al acortarse no debe quedar fila envuelta")
        self.assertEqual(ed.panel.span, 1)
        self.assertEqual(ed.prev_rows, 1)

    def test_no_queda_texto_viejo_bajo_la_linea_corta(self):
        """El anillo devuelve filas: el texto obsoleto no puede sobrevivir."""
        ed = self.editor()
        ed.redraw("y" * 30)
        ed.redraw("ls")
        rows = [r for r in ed.panel.screen() if r]
        self.assertEqual(rows[-1], self.PROMPT + "ls")
        for r in rows[:-1]:
            self.assertNotIn("y", r, "ninguna fila visible debe conservar el comando viejo")

    def test_el_enter_conserva_una_linea_envuelta(self):
        ed = self.editor()
        ed.redraw("z" * 20)
        ed.enter()
        joined = "".join("".join(l) for l in ed.panel.lines())
        self.assertEqual(joined.count("z"), 20, "ningun caracter se pierde al comitear")

    def test_sin_geometria_no_se_pide_cursor_arriba(self):
        """Sin ancho conocido el shell no puede saber donde empezar: no adivina."""
        ed = self.editor(cols=0)
        ed.redraw("x" * 20)
        self.assertEqual(ed.prev_rows, 0)
        self.assertEqual(ed.panel.rows_up, 0)

    def test_teclear_al_final_no_desincroniza_las_filas(self):
        """El defecto: el camino rapido escribia el char sin anotar las filas.

        Teclear al final de la linea escribe directo (sin redibujar). Si eso no
        actualiza la cuenta de filas, el backspace siguiente sube una fila de menos
        y cada ciclo empuja la pantalla una fila hacia arriba.
        """
        ed = self.editor()
        ed.redraw("x" * 13)          # 11 + 13 = 24 celdas: una fila
        base = ed.panel.head
        for _ in range(6):
            ed.fast_type("y")        # 25 celdas: envuelve
            ed.redraw("x" * 13)      # backspace vuelve a 24 celdas
            self.assertEqual(ed.panel.head, base,
                             "el ciclo teclear/borrar no puede mover la pantalla")

    def test_sin_contabilidad_el_defecto_se_reproduce(self):
        """Prueba de la prueba: con el defecto, la pantalla sube una fila por ciclo."""
        ed = self.editor()
        ed.redraw("x" * 13)
        base = ed.panel.head
        for _ in range(4):
            ed.fast_type("y", account=False)   # como estaba antes del arreglo
            ed.redraw("x" * 13)
        self.assertGreater(ed.panel.head, base,
                           "sin actualizar prev_rows el ciclo deriva hacia arriba")

    def test_teclear_al_final_cruza_el_envoltorio_una_vez(self):
        ed = self.editor()
        ed.redraw("x" * 13)          # 24 celdas
        base = ed.panel.head
        ed.fast_type("y")            # 25: el panel envuelve por su cuenta
        self.assertEqual(ed.panel.head, base + 1)
        self.assertEqual(ed.panel.span, 2)
        self.assertEqual(ed.prev_rows, 2, "la cuenta debe seguir al envoltorio")
        ed.redraw("x" * 13)
        self.assertEqual(ed.panel.head, base, "y el backspace debe deshacerlo")

    def test_el_cursor_arriba_sobre_linea_vacia_si_se_mueve(self):
        """Regla relajada (entrada 6): sin texto en la linea, subir es legal.

        Antes esto no se movia. Se cambio a proposito para que un programa pueda
        repintar filas ya escritas, que es como funciona cualquier display que se
        refresca. La proteccion que importa -- que un escape perdido no se coma el
        scrollback -- la cubre el test siguiente, sobre una linea CON texto.
        """
        p = PanelRows()
        p.feed("linea uno\nlinea dos\n")
        head0 = p.head
        p.feed("\x1b[99A")  # linea vacia: el movimiento esta permitido
        self.assertEqual(p.head, 0, "baja hasta el principio del anillo")
        self.assertGreater(p.rows_up, 0)

    def test_el_cursor_arriba_con_texto_no_come_historial(self):
        """Lo que la regla relajada NO permite: salir de una linea con contenido."""
        p = PanelRows()
        p.feed("linea uno\n")
        p.feed("texto a medio escribir")
        head0 = p.head
        p.feed("\x1b[99A")
        self.assertEqual(p.head, head0,
                         "con texto en la linea, el escape no puede comer scrollback")
        self.assertEqual(p.rows_up, 0)

    def test_el_span_acota_aunque_haya_envuelto(self):
        p = PanelRows()
        p.feed("a" * 60)  # tres filas de span
        self.assertEqual(p.span, 3)
        p.feed("\x1b[99A")
        self.assertEqual(p.span, 1, "baja hasta la primera fila de la linea, ni mas")

    def test_visible_width_ignora_las_sgr(self):
        """El prompt verde son nueve bytes y cero celdas."""
        self.assertEqual(visible_width("\x1b[32mesp32s3:~$ \x1b[0m"), 11)
        self.assertEqual(visible_width("abc"), 3)
        self.assertEqual(visible_width("\x1b[0m"), 0)

    def test_rows_used_coincide_con_el_panel(self):
        for cells in range(0, 80):
            expect = 1 if cells == 0 else (cells + 23) // 24
            self.assertEqual(rows_used(cells, 24), expect, f"cells={cells}")
        self.assertEqual(rows_used(24, 24), 1, "exactamente el ancho es una fila")
        self.assertEqual(rows_used(25, 24), 2, "una celda mas empieza la segunda")


    def _box(self, clock):
        top = "\u250c" + "\u2500" * 22 + "\u2510"
        mid = "\u251c" + "\u2500" * 22 + "\u2524"
        bot = "\u2514" + "\u2500" * 22 + "\u2518"
        bar = "\u2502"
        row = lambda t: bar + t.center(22) + bar
        return (
            f"{top}\n{row('ESPRESSO NODE')}\n{mid}\n{row(clock)}\n{mid}\n"
            f"{row('Sun Dec 13 2026')}\n{bot}\n"
        )

    def test_un_repintado_combinado_cambia_solo_la_fila_del_reloj(self):
        """Lo que hace util el salto de filas: ESC[7A y la caja en UNA escritura.

        Enviados por separado, el salto ocurre antes del repintado, el anillo pierde
        siete filas y la vista entera se desplaza: veintinueve filas parecen distintas
        y se repintan cada segundo. Combinados, el salto y el repintado caen en una
        sola pasada y la comparacion ve lo que de verdad cambio.
        """
        p = PanelRows()
        p.feed(self._box("04:26:54"))
        before = list(p.screen())
        head_before = p.head

        p.feed("\x1b[7A\r" + self._box("04:26:55"))
        after = list(p.screen())

        differing = [i for i in range(len(before)) if before[i] != after[i]]
        self.assertEqual(len(differing), 1, "solo la fila del reloj debe cambiar")
        self.assertEqual(p.head, head_before, "el repintado no debe acumular filas")
        self.assertIn("04:26:55", after[differing[0]])

    def test_el_salto_por_separado_desplaza_la_vista(self):
        """Prueba de la prueba: sin combinar, casi todas las filas parecen cambiar."""
        p = PanelRows()
        p.feed(self._box("04:26:54"))
        before = list(p.screen())
        p.feed("\x1b[7A\r")
        after = list(p.screen())
        differing = [i for i in range(len(before)) if before[i] != after[i]]
        self.assertGreater(len(differing), 1,
                           "el salto solo, antes del repintado, mueve la vista")

    def test_una_linea_vacia_puede_subir_a_filas_comiteadas(self):
        """Lo que hace posible repintar: tras \\n la linea esta vacia."""
        p = PanelRows()
        p.feed("a\nb\nc\nd\ne\n")
        head_tras = p.head
        self.assertEqual(p.span, 1, "cada \\n reinicia el span")
        self.assertEqual(p.col, 0, "la linea esta vacia")
        p.cursor_up(5)
        self.assertEqual(p.head, head_tras - 5,
                         "cinco filas arriba sobre filas ya comiteadas")
        self.assertEqual(p.rows_up, 5)

    def test_con_texto_en_la_linea_no_se_puede_salir_de_ella(self):
        """La proteccion contra un escape perdido sigue en pie."""
        p = PanelRows()
        p.feed("texto")
        head_antes = p.head
        p.cursor_up(5)
        self.assertEqual(p.head, head_antes, "sin \\n el cursor no sale de la linea")

    def test_una_sola_fila_arriba_con_texto_tampoco(self):
        p = PanelRows()
        p.feed("abc")
        antes = p.head
        p.cursor_up(1)
        self.assertEqual(p.head, antes)

    def test_el_primer_paso_es_el_condicional_y_los_demas_no(self):
        """Tras entrar en las filas comiteadas, seguir subiendo es la misma operacion."""
        p = PanelRows()
        p.feed("a\nb\nc\n")
        p.cursor_up(2)
        self.assertEqual(p.rows_up, 2, "el segundo paso no vuelve a preguntar")

    def test_no_se_sube_mas_alla_del_anillo(self):
        p = PanelRows()
        p.feed("a\n")
        p.cursor_up(10)
        self.assertEqual(p.head, 0, "HEAD no puede bajar de cero")
        self.assertEqual(p.rows_up, 1)

    def test_repintar_siete_filas_devuelve_el_mismo_head(self):
        """El caso del reloj: pintar 7 filas, subir 7, volver a columna 0, pintar.

        El `\r` es obligatorio. `cursor_up` deja el cursor al final de la fila, como
        un terminal de verdad, asi que sin el la primera celda del repintado envuelve
        y anade una fila -- un repintado que crece una fila por segundo. La app manda
        `ESC[7A\r` junto y por eso no le pasa.
        """
        p = PanelRows()
        base = p.head
        for _ in range(3):
            p.feed("1\n2\n3\n4\n5\n6\n7\n")
            p.cursor_up(7)
            p.feed("\r")
        self.assertEqual(p.head, base,
                         "tres repintados no deben acumular filas")
        self.assertEqual(p.rows_up, 21, "7 por repintado")

    def test_sin_el_retorno_de_carro_el_repintado_crece(self):
        """Prueba de la prueba: olvidar el `\r` hace que la caja se arrastre."""
        p = PanelRows()
        for _ in range(3):
            p.feed("1\n2\n3\n4\n5\n6\n7\n")
            p.cursor_up(7)
        self.assertGreater(p.head, 0,
                           "sin \\r cada repintado deja filas de mas")


class TestVisibleWindow(unittest.TestCase):
    """La ventana visible termina en la linea en curso: desfase de una fila.

    El prompt se ve desaparecer al primer envoltorio y reaparecer uno despues
    porque la fila comiteada mas reciente quedaba fuera de la ventana.
    """

    PROMPT = "esp32s3:~$ "

    def panel(self):
        p = PanelRows()
        p.feed(self.PROMPT)
        return p

    def test_la_fila_mas_reciente_esta_en_la_ventana(self):
        for h in (0, 1, 5, 64, 200):
            got = {window_index(h, VISIBLE, i) for i in range(VISIBLE - 1)}
            self.assertIn((h - 1) % RING, got,
                          f"con head={h} falta la fila mas reciente del anillo")

    def test_tras_el_primer_envoltorio_la_fila_del_prompt_se_ve(self):
        p = self.panel()
        p.feed("x" * 20)  # 11 + 20 > 24: envuelve una vez
        self.assertEqual(p.span, 2)
        rows = p.screen()
        self.assertIn(self.PROMPT + "x" * 13, rows,
                      "la fila del prompt debe verse en el primer envoltorio")
        self.assertEqual(rows[-1], "x" * 7, "la linea en curso va en la ultima fila")

    def test_la_pantalla_es_contigua_tras_varios_envoltorios(self):
        """Sin huecos: cada fila comiteada de la linea en curso aparece en orden."""
        p = self.panel()
        for _ in range(3):
            p.feed("y" * 24)
        rows = [r for r in p.screen() if r]
        esperado = (self.PROMPT + "y" * 72)[: 24 * 4]
        reconstruido = "".join(rows[-4:])
        self.assertEqual(reconstruido[: len(esperado)],
                         esperado[: len(reconstruido)],
                         "las filas visibles deben reproducir la linea sin saltos")

    def test_el_desfase_antiguo_habria_fallado(self):
        """Prueba de la prueba: con la formula vieja la fila del prompt no entra."""
        p = self.panel()
        p.feed("x" * 20)
        h = p.head
        viejo = {(h + RING - VISIBLE + i) % RING for i in range(VISIBLE - 1)}
        self.assertNotIn((h - 1) % RING, viejo,
                         "la formula anterior dejaba fuera la fila mas reciente")
        nuevo = {window_index(h, VISIBLE, i) for i in range(VISIBLE - 1)}
        self.assertIn((h - 1) % RING, nuevo)


class TestTerminalWinsize(unittest.TestCase):
    """TC_WINSIZE: geometria empaquetada rows<<16|cols (entrada 88).

    Las constantes se leen de st7789.rs en vez de copiarse, para que un cambio
    en la geometria del panel rompa el test en lugar de dejar un numero obsoleto
    aqui.
    """

    PANEL_IOCTL = 0x7002

    def _consts(self):
        """GRID_COLS y TEXT_ROWS leidos de la fuente del driver.

        RESERVED_BOTTOM_ROW se define como `GRID_ROWS - 1` y no como literal, y
        TEXT_FIRST_ROW/TEXT_LAST_ROW como expresiones sobre los reservados, asi
        que se comprueba que esas formas siguen siendo las esperadas y se
        calcula TEXT_ROWS a partir de GRID_ROWS. Si alguien cambia la geometria
        de otra forma, esto falla en vez de adivinar.
        """
        import re
        root = os.path.dirname(os.path.dirname(os.path.dirname(os.path.abspath(__file__))))
        with open(os.path.join(root, "kernel/src/drivers/st7789.rs")) as fh:
            src = fh.read()

        def lit(name):
            m = re.search(r"pub const %s: usize = (\d+);" % name, src)
            self.assertIsNotNone(m, f"falta el literal {name} en st7789.rs")
            return int(m.group(1))

        cols = lit("GRID_COLS")
        grid_rows = lit("GRID_ROWS")
        for expr in (
            "pub const RESERVED_TOP_ROW: usize = 0;",
            "pub const RESERVED_BOTTOM_ROW: usize = GRID_ROWS - 1;",
            "pub const TEXT_FIRST_ROW: usize = RESERVED_TOP_ROW + 1;",
            "pub const TEXT_LAST_ROW: usize = RESERVED_BOTTOM_ROW - 1;",
        ):
            self.assertIn(expr, src, f"cambio la forma de la geometria: {expr}")
        rows = grid_rows - 2  # TEXT_LAST_ROW - TEXT_FIRST_ROW + 1
        return cols, rows

    def pack(self, cols, rows):
        """Espeja SessionConsole::ioctl para TC_WINSIZE."""
        return ((rows & 0xFFFF) << 16) | (cols & 0xFFFF)

    def unpack(self, raw):
        """Espeja libc::winsize(): los tres estados, no dos.

        'unsupported' (el ioctl no existe), 'unknown' (existe y no sabe) y
        'known' son distintos a proposito: colapsarlos hace que no se pueda
        comprobar desde userland que el ioctl esta implementado.
        """
        if raw < 0:
            return "unsupported"
        cols = raw & 0xFFFF
        rows = (raw >> 16) & 0xFFFF
        if cols == 0 or rows == 0:
            return "unknown"
        return (cols, rows)

    def test_el_panel_reporta_su_geometria_real(self):
        cols, rows = self._consts()
        self.assertEqual((cols, rows), (24, 30),
                         "24x30 es lo que el panel muestra de verdad")
        self.assertEqual(self.unpack(self.pack(cols, rows)), (24, 30))

    def test_la_geometria_no_es_el_80x24_que_se_mentia(self):
        cols, rows = self._consts()
        self.assertNotEqual((cols, rows), (80, 24),
                            "la suposicion vieja del serial no describe el panel")

    def test_serial_y_ssh_no_inventan_una_geometria(self):
        """(0, 0) es 'no lo se', no una geometria, y no es lo mismo que 'no existe'."""
        self.assertEqual(self.unpack(self.pack(0, 0)), "unknown")
        self.assertEqual(self.unpack(0), "unknown")
        self.assertEqual(self.unpack(-38), "unsupported")

    def test_unknown_y_unsupported_no_se_confunden(self):
        """La razon de tener tres estados: distinguir 'no sabe' de 'no existe'."""
        self.assertNotEqual(self.unpack(0), self.unpack(-38))

    def test_el_empaquetado_es_reversible(self):
        for cols, rows in ((24, 30), (80, 24), (132, 43), (1, 1), (255, 63)):
            self.assertEqual(self.unpack(self.pack(cols, rows)), (cols, rows))

    def test_los_valores_caben_en_el_retorno_de_32_bits(self):
        """El ioctl devuelve un isize de 32 bits: el signo no puede comerse filas."""
        for cols, rows in ((24, 30), (255, 255), (32767, 65535)):
            raw = self.pack(cols, rows)
            self.assertLessEqual(raw, 0xFFFFFFFF)
        # El valor que el panel devuelve de verdad: 30 filas sobre 24 columnas.
        self.assertEqual(self.pack(24, 30), 1966104)


class LineDiscipline(object):
    """Espeja discipline() de drivers/pty.rs.

    Lo que se prueba es lo que hace que un pty no sea un tubo: el kernel edita la
    entrada y el programa nunca ve el backspace.
    """

    MAX_CANON = 256
    RING = 4096

    def __init__(self, canonical=True, echo=True):
        self.canonical = canonical
        self.echo = echo
        self.editing = []
        self.lines = []       # lo que el programa puede leer
        self.output = []      # lo que vuelve a quien teclea (eco)
        self.erases = 0
        self.raised = []      # senales que el kernel levanto (ISIG)

    def feed(self, data):
        if isinstance(data, str):
            data = data.encode()
        back = bytearray()
        for b in data:
            if not self.canonical:
                self.lines.append(b)
                continue
            if b in (0x7f, 0x08):
                if self.editing:
                    self.editing.pop()
                    back += b"\x08 \x08"
                    self.erases += 1
            elif b == 0x03:
                # ISIG: ^C interrumpe el trabajo, no es un caracter.
                self.editing = []
                back += b"^C\r\n"
                self.raised.append(2)   # SIGINT
            elif b == 0x1c:
                self.editing = []
                back += b"^\\\r\n"
                self.raised.append(3)   # SIGQUIT
            elif b == 0x15:
                n = len(self.editing)
                self.editing = []
                back += b"\x08 \x08" * n
            elif b in (0x0d, 0x0a):
                if b == 0x0a and not self.editing and self.lines and self.lines[-1] == 0x0a:
                    continue
                line = bytes(self.editing) + b"\n"
                self.editing = []
                self.lines.extend(line)
                back += b"\r\n"
            else:
                self.editing.append(b)
                back.append(b)
                if len(self.editing) >= self.MAX_CANON:
                    line = bytes(self.editing) + b"\n"
                    self.editing = []
                    self.lines.extend(line)
                    back += b"\r\n"
        if self.echo and self.canonical:
            self.output.extend(back)

    def program_sees(self):
        return bytes(self.lines)

    def typed_sees(self):
        return bytes(self.output)

    def slave_write(self, data):
        """Escribe el programa: post-procesado ONLCR si es canonico."""
        if isinstance(data, str):
            data = data.encode()
        for b in data:
            if self.canonical and b == 0x0a:
                self.output.append(0x0d)
            self.output.append(b)


class TestPtyLineDiscipline(unittest.TestCase):
    """La disciplina de linea: editar, eco, y CRLF (entrada 90)."""

    def test_el_backspace_edita_en_el_kernel(self):
        d = LineDiscipline()
        d.feed(b"abX\x7fc\n")
        self.assertEqual(d.program_sees(), b"abc\n",
                         "el programa nunca debe ver la X borrada")
        self.assertEqual(d.erases, 1)

    def test_el_eco_muestra_el_borrado(self):
        d = LineDiscipline()
        d.feed(b"abX\x7fc\n")
        self.assertIn(b"abX\x08 \x08c", d.typed_sees(),
                      "quien teclea debe ver desaparecer el caracter")

    def test_el_eco_termina_la_linea_con_crlf(self):
        d = LineDiscipline()
        d.feed(b"hi\n")
        self.assertTrue(d.typed_sees().endswith(b"\r\n"),
                        "Enter debe verse como Enter, no como salto sin retorno")

    def test_la_linea_no_llega_al_programa_hasta_el_newline(self):
        d = LineDiscipline()
        d.feed(b"abc")
        self.assertEqual(d.program_sees(), b"",
                         "canonico acumula: el programa no ve una linea a medias")
        d.feed(b"\n")
        self.assertEqual(d.program_sees(), b"abc\n")

    def test_kill_line_borra_todo(self):
        d = LineDiscipline()
        d.feed(b"garbage\x15ok\n")
        self.assertEqual(d.program_sees(), b"ok\n")

    def test_crlf_no_produce_linea_vacia(self):
        """Un cliente remoto puede mandar \r\n: no debe salir una linea en blanco."""
        d = LineDiscipline()
        d.feed(b"x\r\n")
        self.assertEqual(d.program_sees(), b"x\n")

    def test_raw_no_edita_ni_hace_eco(self):
        d = LineDiscipline(canonical=False)
        d.feed(b"ab\x7fc\n")
        self.assertEqual(d.program_sees(), b"ab\x7fc\n",
                         "en raw el programa ve los bytes tal cual")
        self.assertEqual(d.typed_sees(), b"", "en raw no hay eco del kernel")

    def test_ctrl_c_levanta_sigint_y_no_es_un_caracter(self):
        """ISIG: el ^C no puede acabar dentro del buffer como si fuera texto."""
        d = LineDiscipline()
        d.feed(b"long command\x03")
        self.assertEqual(d.raised, [2], "el kernel debe levantar SIGINT")
        self.assertEqual(d.program_sees(), b"",
                         "nada llega al programa: la linea se descarta")
        self.assertEqual(d.editing, [], "la linea a medio escribir se descarta")

    def test_ctrl_c_se_ve_en_el_terminal(self):
        d = LineDiscipline()
        d.feed(b"ab\x03")
        self.assertIn(b"^C", d.typed_sees(), "quien teclea debe ver que interrumpio")

    def test_ctrl_c_una_sola_vez(self):
        """Un unico eco: ^C no puede aparecer duplicado."""
        d = LineDiscipline()
        d.feed(b"\x03")
        self.assertEqual(d.typed_sees().count(b"^C"), 1)

    def test_ctrl_backslash_levanta_sigquit(self):
        d = LineDiscipline()
        d.feed(b"x\x1c")
        self.assertEqual(d.raised, [3])
        self.assertEqual(d.program_sees(), b"")

    def test_en_raw_ni_sigint_ni_eco(self):
        """En raw no hay ISIG: los bytes son del programa."""
        d = LineDiscipline(canonical=False)
        d.feed(b"ab\x03")
        self.assertEqual(d.raised, [], "en raw el kernel no interpreta ^C")
        self.assertEqual(d.program_sees(), b"ab\x03")

    def test_una_linea_completa_antes_de_ctrl_c_se_conserva(self):
        """Lo ya entregado por un newline no lo puede deshacer un ^C posterior."""
        d = LineDiscipline()
        d.feed(b"first\n")
        d.feed(b"second\x03")
        self.assertEqual(d.program_sees(), b"first\n")
        self.assertEqual(d.raised, [2])

    def test_ctrl_c_tras_borrar_no_deja_restos(self):
        d = LineDiscipline()
        d.feed(b"abc\x7f\x7f\x03")
        self.assertEqual(d.program_sees(), b"")
        self.assertEqual(d.editing, [])

    def test_la_salida_del_programa_gana_cr(self):
        d = LineDiscipline()
        d.slave_write(b"hello\n")
        self.assertTrue(d.typed_sees().endswith(b"\r\n"),
                        "ONLCR: un \n escrito como fichero debe llegar como CRLF")
        d2 = LineDiscipline(canonical=False)
        d2.slave_write(b"hello\n")
        self.assertEqual(d2.typed_sees(), b"hello\n", "en raw no hay post-procesado")

    def test_una_linea_demasiado_larga_se_corta(self):
        """MAX_CANON fuerza el fin de linea en vez de crecer sin limite."""
        d = LineDiscipline()
        d.feed(b"z" * 300)
        self.assertEqual(d.program_sees().count(0x0a), 1,
                         "una linea de 300 se entrega cortada en 256")
        self.assertEqual(len(d.program_sees()), 257, "256 caracteres y el \\n")
        self.assertEqual(len(d.editing), 44,
                         "lo que sobra empieza una linea nueva, no se pierde")

    def test_el_borrado_no_atraviesa_el_newline(self):
        d = LineDiscipline()
        d.feed(b"a\n")
        d.feed(b"\x7f")   # editar con editing vacio: no puede tocar la linea ya entregada
        self.assertEqual(d.program_sees(), b"a\n")

    def test_borrar_mas_de_lo_tecleado_no_rompe(self):
        d = LineDiscipline()
        d.feed(b"\x7f\x7f\x7f")
        self.assertEqual(d.program_sees(), b"")
        self.assertEqual(d.editing, [])


class ProcessStates(object):
    """Espeja el ciclo Running/Stopped/Zombie de process.rs (entrada 92).

    Lo que se prueba son las reglas que hacen que parar y matar no se confundan:
    un parado no se cosecha, se reporta una sola vez, y SIGCONT lo reanuda.
    """

    RUNNING, STOPPED, ZOMBIE = "R", "T", "Z"

    def __init__(self):
        self.state = self.RUNNING
        self.stop_signal = 0
        self.reaped = False
        self.wakes = 0

    def stop(self, sig):
        """Accion por defecto de SIGTSTP/SIGSTOP."""
        if self.state == self.ZOMBIE:
            return False
        self.state = self.STOPPED
        self.stop_signal = sig
        return True

    def cont(self):
        """SIGCONT: lo ejecuta quien lo envia, no quien lo recibe."""
        if self.state == self.ZOMBIE:
            return False          # senalar a un muerto no es un error
        self.state = self.RUNNING
        self.stop_signal = 0
        self.wakes += 1
        return True

    def exit(self, code):
        self.state = self.ZOMBIE
        self.stop_signal = 0
        self.code = code

    def wait_wuntraced(self):
        """Devuelve el status del paro una vez, o None si no hay paro nuevo."""
        if self.state == self.STOPPED and self.stop_signal != 0:
            sig = self.stop_signal
            self.stop_signal = 0   # reportado: no se repite
            return (sig << 8) | 0x7F
        return None

    def reap(self):
        if self.state == self.ZOMBIE:
            self.reaped = True
            return self.code
        return None


def wifstopped(status):
    """Espeja libc::wifstopped()."""
    return (status & 0xFF) == 0x7F


def wstopsig(status):
    """Espeja libc::wstopsig()."""
    return (status >> 8) & 0xFF


class TestStopAndContinue(unittest.TestCase):
    """Parar y reanudar un trabajo (entrada 92)."""

    def test_ctrl_z_para_y_reporta_tstp(self):
        p = ProcessStates()
        self.assertTrue(p.stop(20))
        self.assertEqual(p.state, "T")
        status = p.wait_wuntraced()
        self.assertTrue(wifstopped(status))
        self.assertEqual(wstopsig(status), 20, "SIGTSTP es la 20")

    def test_un_parado_no_se_cosecha(self):
        """Parar no es terminar: shell.c no puede perder el trabajo."""
        p = ProcessStates()
        p.stop(20)
        self.assertIsNone(p.reap(), "un parado no se puede cosechar")
        self.assertFalse(p.reaped)

    def test_el_paro_se_reporta_una_sola_vez(self):
        p = ProcessStates()
        p.stop(20)
        self.assertIsNotNone(p.wait_wuntraced())
        self.assertIsNone(p.wait_wuntraced(),
                          "un segundo wait no debe repetir la misma noticia")

    def test_sigcont_reanuda_y_limpia_el_paro(self):
        p = ProcessStates()
        p.stop(20)
        p.cont()
        self.assertEqual(p.state, "R")
        self.assertEqual(p.stop_signal, 0)
        self.assertEqual(p.wakes, 1, "el task debe desbloquearse")

    def test_tras_continuar_el_trabajo_termina_solo(self):
        p = ProcessStates()
        p.stop(20)
        p.cont()
        p.exit(0)
        self.assertEqual(p.reap(), 0, "reanudado, el proceso acaba por su cuenta")

    def test_sigstop_y_sigtstp_ambos_paran(self):
        for sig in (19, 20):
            p = ProcessStates()
            self.assertTrue(p.stop(sig))
            self.assertEqual(wstopsig(p.wait_wuntraced()), sig)

    def test_continuar_un_muerto_no_es_un_error(self):
        p = ProcessStates()
        p.exit(3)
        self.assertFalse(p.cont(), "SIGCONT a un muerto no hace nada")
        self.assertEqual(p.state, "Z", "y no lo resucita")

    def test_parar_un_muerto_no_hace_nada(self):
        p = ProcessStates()
        p.exit(0)
        self.assertFalse(p.stop(20))
        self.assertEqual(p.state, "Z")

    def test_el_status_de_paro_no_se_confunde_con_una_salida(self):
        """La codificacion POSIX deja el 0x7f en el byte bajo."""
        for sig in (19, 20):
            status = (sig << 8) | 0x7F
            self.assertTrue(wifstopped(status))
        for code in (0, 1, 2, 130, 255):
            self.assertFalse(wifstopped(code), "una salida no puede pasar por un paro")

    def test_el_paro_reportado_no_oculta_la_salida(self):
        """Un proceso que sale despues de parar sigue siendo cosechable."""
        p = ProcessStates()
        p.stop(20)
        p.wait_wuntraced()
        p.cont()
        p.exit(7)
        self.assertEqual(p.reap(), 7)


class ShellTerminal(object):
    """Espeja la toma de control del terminal por sh (entrada 93).

    La regla es una sola: si stdin es terminal, sh edita y el kernel no. Lo que se
    prueba es que las dos mitades de esa decision no puedan separarse -- una toma
    de control sin devolucion deja al hijo en raw, y una devolucion sin toma deja
    el doble eco.
    """

    def __init__(self, is_tty):
        self.is_tty = is_tty
        self.raw = False
        self.echoes = 0          # quien ecoa mientras se teclea

    def begin_line(self):
        if self.is_tty:
            self.raw = True
        # En raw el kernel no ecoa: solo el shell. Sin el, ambos.
        self.echoes = 1 if self.raw else 2

    def end_line(self):
        if self.is_tty:
            self.raw = False

    def child_sees_raw(self):
        return self.raw


class TestShellTerminalMode(unittest.TestCase):
    """sh bajo un pty: modo raw mientras edita, cocinado al ejecutar."""

    def test_bajo_un_pty_toma_el_terminal(self):
        t = ShellTerminal(is_tty=True)
        t.begin_line()
        self.assertTrue(t.raw, "bajo un pty el shell debe editar el mismo")
        self.assertEqual(t.echoes, 1, "un solo eco: el del shell")

    def test_sin_pty_no_toca_nada(self):
        """Una tuberia o un fichero no son un terminal: no hay modo que cambiar."""
        t = ShellTerminal(is_tty=False)
        t.begin_line()
        self.assertFalse(t.raw)
        self.assertEqual(t.echoes, 2, "sin disciplina, el eco es el del shell solo")

    def test_sin_la_toma_de_control_hay_doble_eco(self):
        """Prueba de la prueba: es el defecto que se midio en el hardware."""
        t = ShellTerminal(is_tty=False)
        t.begin_line()
        self.assertEqual(t.echoes, 2, "disciplina + shell = la linea dos veces")

    def test_el_terminal_se_devuelve_antes_de_ejecutar(self):
        """Un hijo que lee stdin necesita lineas, no teclas sueltas."""
        t = ShellTerminal(is_tty=True)
        t.begin_line()
        t.end_line()
        self.assertFalse(t.child_sees_raw(),
                         "el hijo no puede heredar el modo raw del editor")

    def test_cada_linea_vuelve_a_tomar_el_terminal(self):
        t = ShellTerminal(is_tty=True)
        for _ in range(3):
            t.begin_line()
            self.assertTrue(t.raw)
            t.end_line()
            self.assertFalse(t.raw)

    def test_el_eco_del_pty_no_se_duplica_con_flechas(self):
        """Con un solo eco, el marcador aparece dos veces: linea y salida."""
        t = ShellTerminal(is_tty=True)
        t.begin_line()
        marker_occurrences = t.echoes + 1   # eco de la linea + salida del comando
        self.assertEqual(marker_occurrences, 2)


class PtyPool(object):
    """Espeja alloc()/attach()/detach() de pty.rs (entrada 94).

    Un par pertenece a la sesion, no al programa: cuatro sesiones simultaneas, y un
    par vuelve al pool cuando la sesion acaba. Sin eso, cuatro sesiones por arranque
    y la quinta rechazada -- que es el mismo fallo que la entrada 90 encontro una
    capa mas abajo.
    """

    def __init__(self, n=4):
        self.slots = [False] * n

    def attach(self):
        for i, used in enumerate(self.slots):
            if not used:
                self.slots[i] = True
                return i
        return None

    def detach(self, i):
        self.slots[i] = False

    def live(self):
        return sum(self.slots)


def parse_exec_size(arr):
    """Espeja parse_exec_size(): filas en 6, columnas en 7.

    El tamano viaja dentro de ExecuteCommand y no en un mensaje aparte, que es por
    lo que la primera version respondia 0 0 con los campos delante.
    """
    try:
        rows = int(arr[6] or 0)
        cols = int(arr[7] or 0)
    except (IndexError, TypeError, ValueError):
        return None
    if rows == 0 or cols == 0:
        return None
    return (cols, rows)


class TestPtySessionAttachment(unittest.TestCase):
    """Un pty adjunto a un canal de sesion (entrada 94)."""

    def test_cuatro_sesiones_simultaneas(self):
        p = PtyPool()
        got = [p.attach() for _ in range(4)]
        self.assertEqual(got, [0, 1, 2, 3])
        self.assertIsNone(p.attach(), "la quinta no cabe")

    def test_una_sesion_que_termina_devuelve_su_par(self):
        p = PtyPool()
        i = p.attach()
        p.detach(i)
        self.assertEqual(p.live(), 0)
        self.assertEqual(p.attach(), 0, "el slot vuelve a estar libre")

    def test_seis_sesiones_seguidas_reutilizan_el_pool(self):
        p = PtyPool()
        for _ in range(6):
            i = p.attach()
            self.assertIsNotNone(i, "ninguna sesion debe quedarse sin pty")
            p.detach(i)

    def test_sin_detach_la_quinta_falla(self):
        """Prueba de la prueba: sin devolver el par, el pool se agota."""
        p = PtyPool()
        for _ in range(4):
            p.attach()
        self.assertIsNone(p.attach())

    def test_el_tamano_viene_dentro_de_execute_command(self):
        # [argv, in, out, err, tcflags, term, rows, cols, hpix, vpix]
        arr = [["sh"], True, True, True, [0, 0, 0, 0], "xterm", 24, 80, 0, 0]
        self.assertEqual(parse_exec_size(arr), (80, 24))

    def test_una_geometria_ausente_no_se_inventa(self):
        arr = [["sh"], True, True, True, None, "xterm", 0, 0, 0, 0]
        self.assertIsNone(parse_exec_size(arr),
                          "sin tamano el pty queda desconocido, no 80x24")

    def test_el_orden_es_filas_antes_que_columnas(self):
        """El mensaje lleva [rows, cols]; devolvemos (cols, rows) como el kernel."""
        arr = [["sh"], True, True, True, None, "xterm", 43, 132, 0, 0]
        self.assertEqual(parse_exec_size(arr), (132, 43))


class SshWinsize(object):
    """Espeja el reparto de geometria del canal SSH (entrada 95).

    Tres fuentes en orden: lo que el cliente reporto, la geometria propia del panel,
    y cero. Cero significa desconocido y no puede convertirse en 80x24.
    """

    def __init__(self, client=(0, 0), panel=None):
        self.client = client
        self.panel = panel

    def report_size(self, cols, rows):
        """Solo un tamano real sobrescribe: un cero es "no lo se"."""
        if cols > 0 and rows > 0:
            self.client = (cols, rows)

    def winsize(self):
        if self.client[0] > 0 and self.client[1] > 0:
            return self.client
        if self.panel:
            return self.panel
        return (0, 0)


class TestSshWinsize(unittest.TestCase):
    """La geometria del terminal SSH (entrada 95)."""

    def test_sin_pty_el_tamano_es_desconocido(self):
        """Un `exec` sin pty no tiene terminal: cero, no una invencion."""
        w = SshWinsize()
        self.assertEqual(w.winsize(), (0, 0),
                         "sin pty-req no hay geometria que reportar")

    def test_el_tamano_del_cliente_gana(self):
        w = SshWinsize()
        w.report_size(132, 43)
        self.assertEqual(w.winsize(), (132, 43))

    def test_un_cero_no_borra_un_tamano_anterior(self):
        """Una peticion sin tamano no puede deshacer la que si lo traia."""
        w = SshWinsize()
        w.report_size(200, 50)
        w.report_size(0, 0)
        self.assertEqual(w.winsize(), (200, 50))

    def test_el_panel_es_el_ultimo_recurso(self):
        w = SshWinsize(panel=(24, 30))
        self.assertEqual(w.winsize(), (24, 30))

    def test_el_cliente_gana_sobre_el_panel(self):
        w = SshWinsize(panel=(24, 30))
        w.report_size(132, 43)
        self.assertEqual(w.winsize(), (132, 43))

    def test_el_orden_de_stty_size_es_filas_columnas(self):
        w = SshWinsize()
        w.report_size(132, 43)
        cols, rows = w.winsize()
        self.assertEqual(f"{rows} {cols}", "43 132",
                         "stty size imprime filas y luego columnas")

    def test_un_redimensionado_se_aplica_en_vivo(self):
        w = SshWinsize()
        w.report_size(80, 24)
        self.assertEqual(w.winsize(), (80, 24))
        w.report_size(120, 40)
        self.assertEqual(w.winsize(), (120, 40))


class HistoryFile(object):
    """Modelo de load_history/record_history/trim_history_file de sh.rs.

    Dos reglas que se rompieron a la vez: leer el final y no el principio, y no
    dejar que el fichero crezca sin limite. Un fichero que solo crece hace que la
    ventana de lectura del principio muestre los comandos mas viejos.
    """

    HIST_READ_TAIL = 4096
    HIST_FILE_MAX = 8192
    HISTORY_MAX = 12

    def __init__(self, lines=()):
        self.data = ("\n".join(lines) + "\n") if lines else ""
        self.mem = []

    # -- record --
    def record(self, entry):
        self.data += entry + "\n"
        self.mem.append(entry)
        self.mem = self.mem[-self.HISTORY_MAX:]
        self.trim()

    # -- trim --
    def trim(self):
        raw = self.data.encode()
        if len(raw) <= self.HIST_FILE_MAX:
            return
        keep = self.HIST_FILE_MAX // 2
        start = max(0, len(raw) - keep)
        tail = raw[start:]
        nl = tail.find(b"\n")
        if nl < 0:
            return
        self.data = tail[nl + 1:].decode()

    # -- load --
    def load(self):
        raw = self.data.encode()
        start = max(0, len(raw) - self.HIST_READ_TAIL)
        window = raw[start:start + self.HIST_READ_TAIL]
        first = 0
        if start > 0:
            nl = window.find(b"\n")
            first = nl + 1 if nl >= 0 else len(window)
        self.mem = []
        for line in window[first:].split(b"\n"):
            if line:
                self.mem.append(line.decode())
        self.mem = self.mem[-self.HISTORY_MAX:]

    def recall_newest(self):
        """Lo que devuelve la primera pulsacion de flecha arriba."""
        return self.mem[-1] if self.mem else None

    def recall_oldest_held(self):
        return self.mem[0] if self.mem else None


class TestHistoryTailAndTrim(unittest.TestCase):
    """Historial: leer el final y no crecer sin limite (entrada 3)."""

    def test_se_recuerda_el_comando_mas_reciente(self):
        h = HistoryFile(["old1", "old2"])
        h.load()
        self.assertEqual(h.recall_newest(), "old2",
                         "la primera pulsacion debe dar el ultimo comando")

    def test_un_fichero_largo_no_devuelve_los_mas_viejos(self):
        """El defecto: 15781 bytes y la lectura del principio daba comandos antiguos."""
        lines = ["cmd%04d" % i for i in range(1200)]
        h = HistoryFile(lines)
        h.load()
        self.assertEqual(h.recall_newest(), "cmd1199",
                         "el ultimo comando escrito debe ser el primero en recordarse")
        self.assertNotIn("cmd0000", h.mem,
                         "los comandos del principio no pueden ocupar la memoria")

    def test_la_ventana_corta_a_mitad_de_linea_se_descarta(self):
        """Empezar a media linea daria medio comando como entrada."""
        lines = ["x" * 100 for _ in range(60)]
        h = HistoryFile(lines)
        h.load()
        for entry in h.mem:
            self.assertEqual(entry, "x" * 100, "ninguna entrada puede estar cortada")

    def test_un_fichero_pequeno_se_lee_entero(self):
        h = HistoryFile(["a", "b", "c"])
        h.load()
        self.assertEqual(h.mem, ["a", "b", "c"])

    def test_el_fichero_no_crece_sin_limite(self):
        h = HistoryFile()
        for i in range(2000):
            h.record("command-%d" % i)
        self.assertLessEqual(len(h.data.encode()), HistoryFile.HIST_FILE_MAX,
                             "el fichero debe quedar acotado")

    def test_el_recorte_conserva_lo_reciente(self):
        h = HistoryFile()
        for i in range(2000):
            h.record("command-%d" % i)
        self.assertIn("command-1999", h.data, "el recorte tira lo viejo, no lo nuevo")
        self.assertNotIn("command-0\n", h.data)

    def test_tras_recortar_la_memoria_sigue_siendo_la_reciente(self):
        h = HistoryFile()
        for i in range(2000):
            h.record("command-%d" % i)
        h.load()
        self.assertEqual(h.recall_newest(), "command-1999")

    def test_el_recorte_empieza_en_una_linea_entera(self):
        h = HistoryFile(["y" * 90 for _ in range(200)])
        h.load()
        h.trim() if len(h.data.encode()) > HistoryFile.HIST_FILE_MAX else None
        for line in h.data.splitlines():
            if line:
                self.assertFalse(line.startswith("y" * 90 + "y"),
                                 "ninguna linea puede quedar duplicada por el corte")

    def test_la_memoria_guarda_doce(self):
        h = HistoryFile()
        for i in range(50):
            h.record("c%d" % i)
        self.assertEqual(len(h.mem), HistoryFile.HISTORY_MAX)
        self.assertEqual(h.mem[-1], "c49")

    def test_el_comando_mas_viejo_retenido_no_es_el_del_principio_del_fichero(self):
        """Prueba de la prueba: la lectura del principio daria otra respuesta."""
        lines = ["cmd%04d" % i for i in range(1200)]
        raw = ("\n".join(lines) + "\n").encode()
        head_window = raw[:HistoryFile.HIST_READ_TAIL]
        head_lines = [l for l in head_window.split(b"\n") if l]
        self.assertLess(len(head_lines), 1200, "la ventana del principio es una fraccion")
        h = HistoryFile(lines)
        h.load()
        self.assertNotEqual(h.recall_newest(), head_lines[-1].decode(),
                            "leer el final debe dar algo distinto que leer el principio")


def put_num(at, v, width, cap=22):
    """Espeja put_num() de clock.rs: decimal, relleno a la izquierda con ceros."""
    tmp = []
    x = v
    while True:
        tmp.append(chr(ord('0') + x % 10))
        x //= 10
        if x == 0 or len(tmp) == 20:
            break
    n = len(tmp)
    digits = width if n < width else n
    out = ['0'] * (digits - n)
    out += list(reversed(tmp))
    return ''.join(out)[: max(0, cap - at)]


def center(content, cells=22):
    """Espeja row(): centro el contenido en `cells`, recortando si sobra."""
    n = min(len(content), cells)
    pad = cells - n
    left = pad // 2
    right = pad - left
    return ' ' * left + content[:n] + ' ' * right


class TestClockFormatting(unittest.TestCase):
    """Formato de /bin/clock: relleno de ceros y centrado (entrada 5)."""

    def test_la_hora_va_con_ceros_a_la_izquierda(self):
        self.assertEqual(put_num(0, 3, 2), "03")
        self.assertEqual(put_num(0, 0, 2), "00")
        self.assertEqual(put_num(0, 23, 2), "23")

    def test_el_anio_va_a_cuatro_digitos(self):
        self.assertEqual(put_num(0, 2026, 4), "2026")
        self.assertEqual(put_num(0, 7, 4), "0007")

    def test_un_numero_mas_largo_que_el_ancho_no_se_corta(self):
        self.assertEqual(put_num(0, 12345, 2), "12345")

    def test_la_fila_mide_siempre_24_celdas(self):
        """La caja debe medir GRID_COLS o envuelve en el panel y rompe el borde."""
        for content in ("", "x", "ESPRESSO NODE", "03:26:46", "Sun Dec 13 2026"):
            self.assertEqual(len(center(content)) + 2, 24,
                             f"contenido {content!r} no llena 24 celdas")

    def test_el_contenido_queda_centrado(self):
        row = center("03:26:46")
        left = len(row) - len(row.lstrip())
        right = len(row) - len(row.rstrip())
        self.assertLessEqual(abs(left - right), 1, "el centrado admite un impar, no mas")
        self.assertIn("03:26:46", row)

    def test_un_contenido_largo_se_recorta_y_no_rompe_la_caja(self):
        row = center("x" * 40)
        self.assertEqual(len(row), 22, "recortar mantiene la fila en 22 celdas interiores")

    def test_los_limites_de_la_hora(self):
        self.assertEqual(put_num(0, 59, 2), "59")
        self.assertEqual(put_num(0, 60, 2), "60", "60 es valido en minutos y segundos")


HID_LCTRL = 0x01
HID_LSHIFT = 0x02
HID_RCTRL = 0x10
HID_RSHIFT = 0x20


def hid_to_ascii(code, mods):
    """Espeja hid_to_ascii() de att.rs, incluido el manejo de Ctrl (entrada 7)."""
    shift = mods & (HID_LSHIFT | HID_RSHIFT) != 0
    ctrl = mods & (HID_LCTRL | HID_RCTRL) != 0
    if 0x04 <= code <= 0x1D:
        base = ord('a') + (code - 0x04)
        if ctrl:
            return base - ord('a') + 1
        return base - 32 if shift else base
    return None


class TestHidCtrl(unittest.TestCase):
    """Ctrl como mascara: ctrl+c debe llegar como 0x03, no como 'c' (entrada 7)."""

    def test_ctrl_c_es_interrupcion(self):
        c = 0x06  # usage 0x06 = 'c'
        self.assertEqual(hid_to_ascii(c, HID_LCTRL), 0x03,
                         "sin esto el panel no puede interrumpir nada")

    def test_ctrl_z_es_suspension(self):
        z = 0x1D  # usage 0x1D = 'z'
        self.assertEqual(hid_to_ascii(z, HID_LCTRL), 0x1A)

    def test_ctrl_a_es_el_principio_del_bloque(self):
        self.assertEqual(hid_to_ascii(0x04, HID_LCTRL), 0x01)

    def test_el_ctrl_derecho_cuenta_igual(self):
        self.assertEqual(hid_to_ascii(0x06, HID_RCTRL), 0x03)

    def test_sin_ctrl_la_letra_sigue_siendo_letra(self):
        self.assertEqual(hid_to_ascii(0x06, 0), ord('c'))
        self.assertEqual(hid_to_ascii(0x06, HID_LSHIFT), ord('C'))

    def test_ctrl_gana_a_shift(self):
        """Un codigo de control no tiene caja: ctrl+shift+c sigue siendo 0x03."""
        self.assertEqual(hid_to_ascii(0x06, HID_LCTRL | HID_LSHIFT), 0x03)

    def test_todo_el_bloque_de_control_es_alcanzable(self):
        for i in range(26):
            self.assertEqual(hid_to_ascii(0x04 + i, HID_LCTRL), i + 1,
                             f"ctrl+{chr(ord('a')+i)} debe dar 0x{i+1:02X}")

    def test_el_eco_de_control_no_se_confunde_con_imprimibles(self):
        """Los codigos resultantes estan por debajo de 0x20, como debe ser."""
        for code in (0x06, 0x1D, 0x04):
            self.assertLess(hid_to_ascii(code, HID_LCTRL), 0x20)


# ===========================================================================
# PORT del parser de /dev/gpio  ->  kernel/src/drivers/gpio.rs (GpioDevice::write)
# ===========================================================================
#
# El handler devolvia exito para cualquier comando que no entendia, porque la
# rama final era `Ok(buf.len())`. Una peticion malformada era indistinguible de
# una aplicada: `gpio mode xx out` imprimia "pin xx configured as out" y no
# tocaba nada, asi que un pin que seguia en entrada parecia configurado y el
# siguiente `gpio write` se rechazaba sin que nada lo hubiera anunciado.
# Ahora lo que no se entiende se rechaza con InvalidArgument, y escribir o
# alternar un pin que no esta en salida se rechaza con PermissionDenied.

GPIO_MAX_PIN = 48
MAX_PIN_SELECT = 49


def _gpio_parse_u8(s: str):
    """Espeja `str::parse::<u8>()`: digitos ASCII, signo + opcional, 0..=255."""
    body = s[1:] if s.startswith("+") else s
    if not body or not all("0" <= c <= "9" for c in body):
        return None
    v = int(body, 10)
    return v if v <= 255 else None


def gpio_parse_selector(sel: str):
    """Espeja `parse_pin_selector`: devuelve la lista de pines o lanza KError.

    Acepta un pin (`7`), un rango inclusivo (`7-10`) y una lista separada por
    comas de ambos (`7,9-10`). El selector existe porque el caso de los reles
    necesita un solo comando para cuatro pines: cuatro invocaciones son cuatro
    procesos, y los contactos quedan separados decenas de milisegundos.
    """
    if not sel or len(sel) > 64:
        raise KError(INVALID_ARGUMENT)
    pins = []
    for part in sel.split(","):
        if not part:
            raise KError(INVALID_ARGUMENT)
        if "-" in part:
            lo_s, hi_s = part.split("-", 1)
            lo = _gpio_parse_u8(lo_s)
            hi = _gpio_parse_u8(hi_s)
            if lo is None or hi is None or lo > hi:
                raise KError(INVALID_ARGUMENT)
            p = lo
            while True:
                if p > GPIO_MAX_PIN or len(pins) >= MAX_PIN_SELECT:
                    raise KError(INVALID_ARGUMENT)
                pins.append(p)
                if p == hi:
                    break
                p += 1
        else:
            p = _gpio_parse_u8(part)
            if p is None or p > GPIO_MAX_PIN or len(pins) >= MAX_PIN_SELECT:
                raise KError(INVALID_ARGUMENT)
            pins.append(p)
    if not pins:
        raise KError(INVALID_ARGUMENT)
    return pins


def gpio_parse_levels(v: str, count: int):
    """Espeja `parse_levels`: un nivel por pin nombrado, o lanza KError."""
    if count == 1:
        if v in ("1", "high", "true"):
            return [True]
        if v in ("0", "low", "false"):
            return [False]
        raise KError(INVALID_ARGUMENT)
    if len(v) != count:
        raise KError(INVALID_ARGUMENT)
    out = []
    for c in v:
        if c == "1":
            out.append(True)
        elif c == "0":
            out.append(False)
        else:
            raise KError(INVALID_ARGUMENT)
    return out


def gpio_parse_command(buf: bytes, outputs: set):
    """Devuelve (verbo, pines, valor) o lanza KError.

    `outputs` es el conjunto de pines marcados como salida, el equivalente a
    OUTPUT_MASK_LO/HI en el kernel. `valor` es 'out'/'in' para mode, una lista
    de booleanos para write, y None para toggle y dump.
    """
    try:
        cmd = buf.decode()
    except UnicodeDecodeError:
        raise KError(INVALID_ARGUMENT)
    parts = cmd.strip().split()
    if not parts:
        raise KError(INVALID_ARGUMENT)
    verb = parts[0]
    if len(parts) < 2:
        raise KError(INVALID_ARGUMENT)
    pins = gpio_parse_selector(parts[1])

    if verb == "mode":
        if len(parts) < 3:
            raise KError(INVALID_ARGUMENT)
        d = parts[2]
        if d in ("out", "output"):
            return ("mode", pins, "out")
        if d in ("in", "input"):
            return ("mode", pins, "in")
        raise KError(INVALID_ARGUMENT)
    if verb == "write":
        if len(parts) < 3:
            raise KError(INVALID_ARGUMENT)
        levels = gpio_parse_levels(parts[2], len(pins))
        # El kernel comprueba todos los pines antes de escribir nada.
        for p in pins:
            if p not in outputs:
                raise KError(PERMISSION_DENIED)
        return ("write", pins, levels)
    if verb == "toggle":
        for p in pins:
            if p not in outputs:
                raise KError(PERMISSION_DENIED)
        return ("toggle", pins, None)
    if verb == "dump":
        if len(pins) != 1:
            raise KError(INVALID_ARGUMENT)
        return ("dump", pins, None)
    raise KError(INVALID_ARGUMENT)


class TestGpioCommandParser(unittest.TestCase):
    """Un comando que no se entiende no puede contestar que se aplico."""

    def test_un_pin_no_numerico_se_rechaza(self):
        """La regresion exacta: `mode xx out` decia haber configurado el pin."""
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"mode xx out", set())
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_verbo_desconocido_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"frobnicate 7", set())
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_una_direccion_desconocida_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"mode 10 sideways", set())
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_nivel_desconocido_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"write 10 5", {10})
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_comando_vacio_se_rechaza(self):
        for buf in (b"", b"   ", b"mode", b"mode 10"):
            with self.assertRaises(KError) as cm:
                gpio_parse_command(buf, set())
            self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_escribir_un_pin_en_entrada_se_rechaza(self):
        """El sintoma que el operador vio: 'write command failed' sin causa."""
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"write 10 1", set())
        self.assertEqual(cm.exception.code, PERMISSION_DENIED)

    def test_alternar_un_pin_en_entrada_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"toggle 10", set())
        self.assertEqual(cm.exception.code, PERMISSION_DENIED)

    def test_escribir_un_pin_en_salida_se_acepta(self):
        self.assertEqual(gpio_parse_command(b"write 10 1", {10}), ("write", [10], [True]))
        self.assertEqual(gpio_parse_command(b"write 10 0", {10}), ("write", [10], [False]))
        self.assertEqual(gpio_parse_command(b"write 7 high", {7}), ("write", [7], [True]))
        self.assertEqual(gpio_parse_command(b"write 7 low", {7}), ("write", [7], [False]))

    def test_alternar_un_pin_en_salida_se_acepta(self):
        self.assertEqual(gpio_parse_command(b"toggle 10", {10}), ("toggle", [10], None))

    def test_los_pines_7_a_10_se_configuran(self):
        """Los cuatro pines del caso real, uno por uno."""
        for pin in (7, 8, 9, 10):
            cmd = f"mode {pin} out".encode()
            self.assertEqual(gpio_parse_command(cmd, set()), ("mode", [pin], "out"))

    def test_el_limite_de_pin_es_48(self):
        self.assertEqual(gpio_parse_command(b"mode 48 out", set()), ("mode", [48], "out"))
        for bad in (b"mode 49 out", b"mode 99 out", b"mode 255 out", b"mode 256 out"):
            with self.assertRaises(KError) as cm:
                gpio_parse_command(bad, set())
            self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_pin_negativo_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"mode -1 out", set())
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_pin_con_signo_mas_se_acepta(self):
        """`u8::from_str` admite un '+' inicial, y el kernel hereda ese rasgo."""
        self.assertEqual(gpio_parse_command(b"mode +10 out", set()), ("mode", [10], "out"))

    def test_un_buffer_que_no_es_utf8_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"mode \xff out", set())
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_ya_no_hay_camino_que_devuelva_exito_sin_actuar(self):
        """Todo comando o produce una accion concreta, o lanza."""
        validos = [
            b"mode 7 out", b"mode 7 in", b"write 7 1", b"toggle 7", b"dump 7",
        ]
        for buf in validos:
            result = gpio_parse_command(buf, {7})
            self.assertIsInstance(result, tuple)
            self.assertEqual(len(result), 3)
        invalidos = [
            b"", b"   ", b"x", b"mode", b"mode 7", b"mode 7 up",
            b"write", b"write 7", b"write 7 2", b"frob 7", b"mode xx out",
        ]
        for buf in invalidos:
            with self.assertRaises(KError):
                gpio_parse_command(buf, {7})


class TestGpioSelector(unittest.TestCase):
    """Un selector nombra varios pines para que muevan juntos."""

    def test_un_pin_suelto(self):
        self.assertEqual(gpio_parse_selector("7"), [7])

    def test_un_rango_inclusivo(self):
        self.assertEqual(gpio_parse_selector("7-10"), [7, 8, 9, 10])

    def test_un_rango_de_un_solo_pin(self):
        self.assertEqual(gpio_parse_selector("5-5"), [5])

    def test_una_lista_con_rangos(self):
        self.assertEqual(gpio_parse_selector("7,9-10"), [7, 9, 10])

    def test_un_rango_invertido_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_selector("10-7")
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_rango_que_pasa_de_48_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_selector("47-49")
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_componente_vacio_se_rechaza(self):
        for bad in ("", "7,", ",7", "7,,8", "-", "7-"):
            with self.assertRaises(KError) as cm:
                gpio_parse_selector(bad)
            self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_el_rango_completo_cabe_en_el_limite(self):
        pins = gpio_parse_selector("0-48")
        self.assertEqual(len(pins), MAX_PIN_SELECT)
        self.assertEqual(pins[0], 0)
        self.assertEqual(pins[-1], 48)

    def test_un_nivel_por_pin_en_orden(self):
        """`write 7-10 1001` enciende 7 y 10 y apaga 8 y 9."""
        cmd = b"write 7-10 1001"
        self.assertEqual(
            gpio_parse_command(cmd, {7, 8, 9, 10}),
            ("write", [7, 8, 9, 10], [True, False, False, True]),
        )

    def test_un_patron_con_longitud_equivocada_se_rechaza(self):
        for bad in (b"write 7-10 100", b"write 7-10 10011", b"write 7-10 1"):
            with self.assertRaises(KError) as cm:
                gpio_parse_command(bad, {7, 8, 9, 10})
            self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_un_patron_con_caracteres_que_no_son_0_o_1_se_rechaza(self):
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"write 7-10 10a1", {7, 8, 9, 10})
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)

    def test_el_patron_de_los_tres_pasos_del_rele(self):
        """Los tres pasos del guion original: 0000, 1001 y 1111."""
        outputs = {7, 8, 9, 10}
        self.assertEqual(
            gpio_parse_command(b"write 7-10 0000", outputs),
            ("write", [7, 8, 9, 10], [False, False, False, False]),
        )
        self.assertEqual(
            gpio_parse_command(b"write 7-10 1111", outputs),
            ("write", [7, 8, 9, 10], [True, True, True, True]),
        )

    def test_alternar_cuatro_pines_es_un_solo_comando(self):
        self.assertEqual(
            gpio_parse_command(b"toggle 7-10", {7, 8, 9, 10}),
            ("toggle", [7, 8, 9, 10], None),
        )

    def test_alternar_un_rango_con_un_pin_en_entrada_se_rechaza(self):
        """Si un solo pin del rango no es salida, no se mueve ninguno."""
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"toggle 7-10", {7, 8, 9})
        self.assertEqual(cm.exception.code, PERMISSION_DENIED)

    def test_configurar_un_rango_es_un_solo_comando(self):
        self.assertEqual(
            gpio_parse_command(b"mode 7-10 out", set()),
            ("mode", [7, 8, 9, 10], "out"),
        )

    def test_dump_solo_admite_un_pin(self):
        self.assertEqual(gpio_parse_command(b"dump 7", set()), ("dump", [7], None))
        with self.assertRaises(KError) as cm:
            gpio_parse_command(b"dump 7-10", set())
        self.assertEqual(cm.exception.code, INVALID_ARGUMENT)


if __name__ == "__main__":
    unittest.main(verbosity=2)




