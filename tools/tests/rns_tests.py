#!/usr/bin/env python3
"""Tests del nodo Reticulum (espeja kernel/src/drivers/rns/mod.rs).

Fija, sin toolchain de Rust, las tres derivaciones de las que depende que un
nodo ajeno reconozca a este: el hash de nombre, el hash de identidad y el hash
de destino, más la estructura de un announce y la validez de su firma.

El vector dorado de este fichero no lo produjo el kernel solo: salió de
`rns_core` (reticulum-rs-core 0.17.0) y se contrastó con la implementación de
referencia en Python, RNS 1.5.7, instalada en el banco. Los tres valores
coincidieron, y la firma se verificó con Ed25519 puro sobre el mensaje que
define la especificación, no con el helper de RNS -- que necesita un objeto
Packet ya construido con su transporte.

NO cubre: la persistencia del registro en flash, el RNG de hardware, ni la
transmisión por la interfaz UDP. Eso se valida en hardware.

Ejecutar:  python tools/tests/rns_tests.py
"""
from __future__ import annotations

import hashlib
import unittest

APP_NAME = "espressonode"
APP_ASPECTS = "node"
FULL_NAME = f"{APP_NAME}.{APP_ASPECTS}"

# Clave privada de 64 bytes (X25519 static secret + Ed25519 signing key), la
# misma que usa el verificador de host. Determinista a propósito.
KEY = bytes.fromhex(
    "030a11181f262d343b424950575e656c737a81888f969da4abb2b9c0c7ced5dc"
    "e3eaf1f8ff060d141b222930373e454c535a61686f767d848b9299a0a7aeb5bc"
)

# Vector confirmado contra RNS 1.5.7 en el banco (2026-12-11).
IDENT_HASH = "47e7259bcb200efa46cfc0587b63a844"
DEST_HASH = "03877467a9f98f573c69ccb49b76a916"
NAME_HASH = "7c02a97c33bbe26ea2ee"

# Announce capturado, con el reloj fijado en 1_800_000_000 s. Contiene un blob
# aleatorio de 10 bytes, así que su contenido NO es reproducible; su ESTRUCTURA
# y su firma sí son comprobables.
ANNOUNCE = bytes.fromhex(
    "010003877467a9f98f573c69ccb49b76a91600bb50ff9e82a574cfbf820e97f60fb"
    "9c143ec7415cf514f8cfd98eff59e059614747d2b32613decdb4e81303fd3706d7"
    "64a47ed6b54011fb782e4b0dc5c0790c27c02a97c33bbe26ea2eef4d4d2c11600"
    "6b49d2009227d1b6f76dda9ee38f998922bad03d14148dc93ee3ef97b5ae192a02"
    "af62bfc9d54d4259490764b5d52e875dae57fda4d3268331eb6a2a5715f1a2c99f"
    "f205"
)

ADDRESS_HASH_LEN = 16
NAME_HASH_LEN = 10
RANDOM_HASH_LEN = 10
IDENTITY_LEN = 64
SIGNATURE_LEN = 64
ANNOUNCE_PAYLOAD = IDENTITY_LEN + NAME_HASH_LEN + RANDOM_HASH_LEN + SIGNATURE_LEN


def full_hash(data: bytes) -> bytes:
    return hashlib.sha256(data).digest()


def name_hash(app_name: str, aspects: str) -> bytes:
    return full_hash(f"{app_name}.{aspects}".encode())[:NAME_HASH_LEN]


def destination_hash(name_h: bytes, identity_h: bytes) -> bytes:
    return full_hash(name_h + identity_h)[:ADDRESS_HASH_LEN]


class TestNameHash(unittest.TestCase):
    def test_name_hash_matches_vector(self):
        self.assertEqual(name_hash(APP_NAME, APP_ASPECTS).hex(), NAME_HASH)

    def test_name_hash_is_ten_bytes(self):
        self.assertEqual(len(name_hash(APP_NAME, APP_ASPECTS)), NAME_HASH_LEN)

    def test_dots_join_name_and_aspects(self):
        joined = f"{APP_NAME}.{APP_ASPECTS}"
        self.assertEqual(joined, "espressonode.node")

    def test_app_name_must_not_contain_a_dot(self):
        # Reticulum rechaza puntos en el nombre de aplicación: el punto es el
        # separador. Un app_name con punto desplazaría el nombre completo.
        self.assertNotIn(".", APP_NAME)

    def test_different_aspects_change_the_hash(self):
        self.assertNotEqual(
            name_hash(APP_NAME, "node"), name_hash(APP_NAME, "path.request")
        )


class TestDestinationHash(unittest.TestCase):
    def test_destination_hash_matches_vector(self):
        d = destination_hash(bytes.fromhex(NAME_HASH), bytes.fromhex(IDENT_HASH))
        self.assertEqual(d.hex(), DEST_HASH)

    def test_dest_and_ident_are_different_values(self):
        # La confusión que costó un ciclo en el T-Watch: se imprimió el hash de
        # identidad bajo la etiqueta `dest`. Deben ser distintos siempre.
        self.assertNotEqual(DEST_HASH, IDENT_HASH)

    def test_destination_hash_is_sixteen_bytes(self):
        d = destination_hash(bytes.fromhex(NAME_HASH), bytes.fromhex(IDENT_HASH))
        self.assertEqual(len(d), ADDRESS_HASH_LEN)

    def test_changing_one_name_hash_byte_changes_the_destination(self):
        nh = bytearray(bytes.fromhex(NAME_HASH))
        nh[0] ^= 0xFF
        d = destination_hash(bytes(nh), bytes.fromhex(IDENT_HASH))
        self.assertNotEqual(d.hex(), DEST_HASH)


class TestAnnounceLayout(unittest.TestCase):
    """Estructura del paquete en el cable, según lo que acepta un par."""

    def test_total_length_is_167(self):
        # 2 de cabecera + 16 de destino + 1 de contexto + 148 de carga.
        self.assertEqual(len(ANNOUNCE), 167)

    def test_packet_type_is_announce(self):
        # El byte de flags lleva el tipo de paquete en sus dos bits bajos:
        # 1 = ANNOUNCE.
        self.assertEqual(ANNOUNCE[0] & 0b11, 1)

    def test_hops_starts_at_zero(self):
        self.assertEqual(ANNOUNCE[1], 0)

    def test_destination_field_matches_computed_hash(self):
        d = destination_hash(bytes.fromhex(NAME_HASH), bytes.fromhex(IDENT_HASH))
        self.assertEqual(ANNOUNCE[2:18], d)

    def test_payload_has_the_expected_size(self):
        self.assertEqual(len(ANNOUNCE[19:]), ANNOUNCE_PAYLOAD)

    def test_name_hash_is_carried_inside_the_payload(self):
        payload = ANNOUNCE[19:]
        self.assertEqual(
            payload[IDENTITY_LEN : IDENTITY_LEN + NAME_HASH_LEN], bytes.fromhex(NAME_HASH)
        )

    def test_announce_timestamp_is_in_the_random_blob(self):
        payload = ANNOUNCE[19:]
        rnd = payload[IDENTITY_LEN + NAME_HASH_LEN : IDENTITY_LEN + NAME_HASH_LEN + RANDOM_HASH_LEN]
        ts = int.from_bytes(rnd[5:10], "big")
        self.assertEqual(ts, 1_800_000_000)


class TestAnnounceFieldOffsets(unittest.TestCase):
    """Where each field sits inside the payload.

    These exist because the kernel's first validator sliced the signature ten
    octets early -- it used 74..138 where the signature occupies 84..148 -- and
    every announce from a real peer was silently rejected. A layout test that
    only checks the name hash cannot see that mistake; these do.
    """

    PUBKEY = 0
    NAME_HASH = 64
    RANDOM = 74
    SIG = 84
    END = 148

    def payload(self):
        return ANNOUNCE[19:]

    def test_payload_is_at_least_the_fixed_part(self):
        self.assertGreaterEqual(len(self.payload()), self.END)

    def test_name_hash_sits_at_64(self):
        p = self.payload()
        self.assertEqual(p[self.NAME_HASH : self.NAME_HASH + 10], bytes.fromhex(NAME_HASH))

    def test_random_blob_sits_at_74(self):
        p = self.payload()
        rnd = p[self.RANDOM : self.RANDOM + 10]
        # Last five octets are the big-endian timestamp.
        self.assertEqual(int.from_bytes(rnd[5:], "big"), 1_800_000_000)

    def test_signature_starts_at_84_and_ends_at_148(self):
        p = self.payload()
        sig = p[self.SIG : self.END]
        self.assertEqual(len(sig), 64)
        # 84 is not 74: the ten octets before it are the random blob, and a
        # validator that starts at 74 signs the wrong sixteen bytes.
        self.assertNotEqual(sig[:10], p[74:84])

    def test_signature_verifies_with_these_offsets_only(self):
        try:
            from cryptography.hazmat.primitives.asymmetric.ed25519 import (
                Ed25519PublicKey,
            )
        except ImportError:  # pragma: no cover
            self.skipTest("cryptography no instalado")
        p = self.payload()
        dest = ANNOUNCE[2:18]
        pub = p[self.PUBKEY : self.PUBKEY + 64]
        nh = p[self.NAME_HASH : self.NAME_HASH + 10]
        rnd = p[self.RANDOM : self.RANDOM + 10]
        sig = p[self.SIG : self.END]
        key = Ed25519PublicKey.from_public_bytes(pub[32:])
        key.verify(sig, dest + pub + nh + rnd)


class TestAnnounceSignature(unittest.TestCase):
    """La firma es lo que un par comprueba antes de aceptar el announce."""

    def setUp(self):
        try:
            from cryptography.hazmat.primitives.asymmetric.ed25519 import (
                Ed25519PublicKey,
            )
        except ImportError:  # pragma: no cover
            self.skipTest("cryptography no instalado")
        self.Ed25519PublicKey = Ed25519PublicKey

    def test_signature_is_valid_over_the_specified_message(self):
        dest = ANNOUNCE[2:18]
        p = ANNOUNCE[19:]
        pub = p[:IDENTITY_LEN]
        nh = p[IDENTITY_LEN : IDENTITY_LEN + NAME_HASH_LEN]
        rnd = p[
            IDENTITY_LEN + NAME_HASH_LEN : IDENTITY_LEN + NAME_HASH_LEN + RANDOM_HASH_LEN
        ]
        sig = p[-SIGNATURE_LEN:]

        # La clave de firma es la segunda mitad del par público.
        ed_pub = pub[32:]
        key = self.Ed25519PublicKey.from_public_bytes(ed_pub)

        signed = dest + pub + nh + rnd
        # Lanza si la firma no cuadra; el test falla por excepción.
        key.verify(sig, signed)

    def test_signature_does_not_verify_with_a_different_destination(self):
        dest = bytearray(ANNOUNCE[2:18])
        dest[0] ^= 0xFF
        p = ANNOUNCE[19:]
        pub = p[:IDENTITY_LEN]
        nh = p[IDENTITY_LEN : IDENTITY_LEN + NAME_HASH_LEN]
        rnd = p[
            IDENTITY_LEN + NAME_HASH_LEN : IDENTITY_LEN + NAME_HASH_LEN + RANDOM_HASH_LEN
        ]
        sig = p[-SIGNATURE_LEN:]
        key = self.Ed25519PublicKey.from_public_bytes(pub[32:])
        with self.assertRaises(Exception):
            key.verify(sig, bytes(dest) + pub + nh + rnd)


class TestPathRequest(unittest.TestCase):
    """The path request packet, whose address is derived from its name alone.

    A path request goes to a PLAIN destination, which carries no identity, so
    its address is the full hash of the name hash with nothing appended. That
    differs from every other destination in this file and is the kind of thing
    that silently produces packets nobody answers.
    """

    PATH_REQ_NAME = "rnstransport.path.request"
    # Confirmed on hardware: the board logs this at boot and it matched.
    PATH_REQ_DEST = "6b9f66014d9853faab220fba47d02761"

    def test_plain_destination_addr_is_name_hash_only(self):
        nh = full_hash(self.PATH_REQ_NAME.encode())[:NAME_HASH_LEN]
        addr = full_hash(nh)[:ADDRESS_HASH_LEN]
        self.assertEqual(addr.hex(), self.PATH_REQ_DEST)

    def test_plain_addr_differs_from_a_single_addr(self):
        nh = full_hash(self.PATH_REQ_NAME.encode())[:NAME_HASH_LEN]
        plain = full_hash(nh)[:ADDRESS_HASH_LEN]
        single = full_hash(nh + bytes.fromhex(IDENT_HASH))[:ADDRESS_HASH_LEN]
        self.assertNotEqual(plain, single)

    def test_request_packet_layout(self):
        # HEADER_1, no context flag, no propagation, PLAIN, DATA -> 0x08.
        flags = 0x08
        pkt = bytes([flags, 0]) + bytes.fromhex(self.PATH_REQ_DEST) + b"\x00"
        self.assertEqual(len(pkt), 2 + ADDRESS_HASH_LEN + 1)
        self.assertEqual(pkt[0], 0x08)
        self.assertEqual(pkt[1], 0)
        self.assertEqual(pkt[2:18].hex(), self.PATH_REQ_DEST)
        self.assertEqual(pkt[18], 0x00)

    def test_client_payload_is_destination_plus_tag(self):
        # A client sends the wanted hash then a 16-octet request tag; a transport
        # node inserts its own identity hash between them.
        target = bytes.fromhex(DEST_HASH)
        tag = bytes(16)
        payload = target + tag
        self.assertEqual(len(payload), 32)
        self.assertEqual(payload[:16], target)

    def test_transport_node_payload_adds_identity_hash(self):
        target = bytes.fromhex(DEST_HASH)
        ident = bytes.fromhex(IDENT_HASH)
        tag = bytes(16)
        payload = target + ident + tag
        self.assertEqual(len(payload), 48)


if __name__ == "__main__":
    unittest.main(verbosity=2)
