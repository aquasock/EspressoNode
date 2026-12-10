#![allow(dead_code)]

use crate::prelude::*;

use chacha20::cipher::{KeyIvInit, StreamCipher, StreamCipherSeek};
use chacha20::ChaCha20Legacy;
use poly1305::universal_hash::{KeyInit, UniversalHash};
use poly1305::Poly1305;
use subtle::ConstantTimeEq;
use zeroize::Zeroize;

pub const CIPHER_NAME: &str = "chacha20-poly1305@openssh.com";
/// AES-GCM (RFC 5647). Offered because desktop clients such as FileZilla do not
/// implement chacha20-poly1305@openssh.com at all, so a server that offered only
/// that cipher could not be reached by them.
pub const CIPHER_AES128_GCM: &str = "aes128-gcm@openssh.com";
pub const CIPHER_AES256_GCM: &str = "aes256-gcm@openssh.com";
/// Offered to the client, most preferred first. Order only decides which cipher a
/// client that supports several will pick; any of them interoperates.
pub const CIPHER_LIST: [&str; 3] = [CIPHER_NAME, CIPHER_AES128_GCM, CIPHER_AES256_GCM];

/// MAC algorithms advertised. No negotiated cipher uses one, because all three
/// are AEAD and carry an implicit tag, but the field must not be empty: a peer
/// that validates the name-list rejects an empty one. These are the names every
/// SSH implementation offers, so any client finds an intersection.
pub const MAC_LIST: [&str; 6] = [
    "hmac-sha2-256-etm@openssh.com",
    "hmac-sha2-512-etm@openssh.com",
    "hmac-sha2-256",
    "hmac-sha2-512",
    "hmac-sha1",
    "umac-64-etm@openssh.com",
];

/// Block size affects how a packet is padded, so it belongs to the cipher.
pub fn block_size(name: &str) -> usize {
    if name == CIPHER_NAME {
        8
    } else {
        // AES block size.
        16
    }
}

/// Key and IV lengths a cipher needs from the key exchange (RFC 4253 section 7.2).
pub fn key_len(name: &str) -> usize {
    match name {
        CIPHER_AES128_GCM => 16,
        CIPHER_AES256_GCM => 32,
        _ => 64,
    }
}

/// Whether this cipher's nonce is the SSH packet sequence number. It is for
/// chacha20-poly1305@openssh.com. AES-GCM instead advances its own invocation
/// counter once per *encrypted* packet, so the plaintext version-exchange and
/// key-exchange packets must not count towards it (RFC 5647 section 7.1).
pub fn uses_seq_nonce(name: &str) -> bool {
    name == CIPHER_NAME
}

pub fn iv_len(name: &str) -> usize {
    if name == CIPHER_NAME {
        // chacha20-poly1305@openssh.com derives its nonce from the packet
        // sequence number, so it needs no IV from the exchange.
        0
    } else {
        12
    }
}

pub const TAG_LEN: usize = 16;

pub const LEN_LEN: usize = 4;

#[derive(Clone, Zeroize)]
pub struct Aead {
    k1: [u8; 32],
    k2: [u8; 32],
}

impl Drop for Aead {
    fn drop(&mut self) {
        self.zeroize();
    }
}

impl Aead {
    pub fn new(key_material: &[u8; 64]) -> Self {
        let mut k2 = [0u8; 32];
        let mut k1 = [0u8; 32];
        k2.copy_from_slice(&key_material[..32]);
        k1.copy_from_slice(&key_material[32..]);
        Self { k1, k2 }
    }

    #[inline]
    fn nonce(seq: u32) -> [u8; 8] {
        (seq as u64).to_be_bytes()
    }

    pub fn seal(&self, framed: &[u8], seq: u32) -> KResult<Vec<u8>> {
        if framed.len() < 4 {
            return Err(KError::InvalidArgument);
        }
        let nonce = Self::nonce(seq);
        let (len_pt, rest_pt) = framed.split_at(4);

        let mut enc_len = [0u8; 4];
        enc_len.copy_from_slice(len_pt);
        let mut c1 = ChaCha20Legacy::new_from_slices(&self.k1, &nonce)
            .map_err(|_| KError::InvalidArgument)?;
        c1.apply_keystream(&mut enc_len);

        let mut c2 = ChaCha20Legacy::new_from_slices(&self.k2, &nonce)
            .map_err(|_| KError::InvalidArgument)?;
        let mut poly_key = [0u8; 32];
        c2.apply_keystream(&mut poly_key);
        c2.seek(64u64);
        let mut enc_rest = rest_pt.to_vec();
        c2.apply_keystream(&mut enc_rest);

        let mac = Poly1305::new_from_slice(&poly_key).map_err(|_| KError::InvalidArgument)?;
        let mut aad = Vec::with_capacity(4 + enc_rest.len());
        aad.extend_from_slice(&enc_len);
        aad.extend_from_slice(&enc_rest);

        let tag = mac.compute_unpadded(&aad);

        let mut out = Vec::with_capacity(4 + enc_rest.len() + TAG_LEN);
        out.extend_from_slice(&enc_len);
        out.extend_from_slice(&enc_rest);
        out.extend_from_slice(tag.as_slice());
        Ok(out)
    }

    pub fn open_length(&self, enc_len: &[u8; 4], seq: u32) -> KResult<u32> {
        let nonce = Self::nonce(seq);
        let mut buf = *enc_len;
        let mut c1 = ChaCha20Legacy::new_from_slices(&self.k1, &nonce)
            .map_err(|_| KError::InvalidArgument)?;
        c1.apply_keystream(&mut buf);
        Ok(u32::from_be_bytes(buf))
    }

    pub fn open(&self, record: &[u8], seq: u32) -> KResult<Vec<u8>> {
        if record.len() < 4 + TAG_LEN {
            return Err(KError::InvalidArgument);
        }
        let nonce = Self::nonce(seq);
        let (enc_len, tail) = record.split_at(4);
        let (enc_ct, tag_rx) = tail.split_at(tail.len() - TAG_LEN);

        let mut c2 = ChaCha20Legacy::new_from_slices(&self.k2, &nonce)
            .map_err(|_| KError::InvalidArgument)?;
        let mut poly_key = [0u8; 32];
        c2.apply_keystream(&mut poly_key);
        let mac = Poly1305::new_from_slice(&poly_key).map_err(|_| KError::InvalidArgument)?;
        let mut aad = Vec::with_capacity(4 + enc_ct.len());
        aad.extend_from_slice(enc_len);
        aad.extend_from_slice(enc_ct);

        let tag = mac.compute_unpadded(&aad);
        if tag.as_slice().ct_eq(tag_rx).unwrap_u8() != 1 {
            return Err(KError::InvalidArgument);
        }

        c2.seek(64u64);
        let mut pt = enc_ct.to_vec();
        c2.apply_keystream(&mut pt);
        if pt.is_empty() {
            return Err(KError::InvalidArgument);
        }
        let pad_len = pt[0] as usize;
        if 1 + pad_len > pt.len() {
            return Err(KError::InvalidArgument);
        }
        let payload = pt[1..pt.len() - pad_len].to_vec();
        Ok(payload)
    }
}

// ---------------------------------------------------------------------------
// Session cipher selection
// ---------------------------------------------------------------------------

/// A session cipher: either the chacha20-poly1305@openssh.com construction above
/// or AES-GCM (RFC 5647). Both expose the same three operations the transport
/// uses, so the transport never needs to know which one is in play.
#[derive(Clone)]
pub enum Cipher {
    ChaCha(Aead),
    /// AES-GCM. The invocation counter is derived from the packet sequence
    /// number instead of being kept as mutable state, which keeps this `Clone`
    /// and keeps `seal`/`open` free of interior mutability. RFC 5647 section 7.1
    /// splits the nonce into a 4-octet fixed field and an 8-octet invocation
    /// counter that advances once per packet, and the sequence number is exactly
    /// that advance.
    AesGcm {
        key: [u8; 32],
        key_len: usize,
        iv: [u8; 12],
    },
}

impl Drop for Cipher {
    fn drop(&mut self) {
        if let Cipher::AesGcm { key, .. } = self {
            key.zeroize();
        }
    }
}

/// RFC 5647 nonce: the fixed field stays, the 8-octet invocation counter is the
/// value from the key exchange advanced by the packet sequence number.
fn gcm_nonce(iv: &[u8; 12], seq: u32) -> [u8; 12] {
    let mut n = *iv;
    let base = u64::from_be_bytes([iv[4], iv[5], iv[6], iv[7], iv[8], iv[9], iv[10], iv[11]]);
    let advanced = base.wrapping_add(seq as u64);
    n[4..12].copy_from_slice(&advanced.to_be_bytes());
    n
}

/// Encrypts with AES-GCM. The packet length stays in the clear and is the AAD,
/// which is what lets a receiver size the record before decrypting it
/// (RFC 5647 section 7.2).
fn aes_seal(key: &[u8; 32], key_len: usize, iv: &[u8; 12], framed: &[u8], seq: u32) -> KResult<Vec<u8>> {
    use aes_gcm::aead::{AeadInPlace, KeyInit};
    use aes_gcm::aead::generic_array::GenericArray;

    if framed.len() < 4 {
        return Err(KError::InvalidArgument);
    }
    let nonce = gcm_nonce(iv, seq);
    let (len_pt, rest_pt) = framed.split_at(4);
    let mut buf = rest_pt.to_vec();
    let nonce_ga = GenericArray::from_slice(&nonce);

    let tag = if key_len == 16 {
        let c = aes_gcm::Aes128Gcm::new_from_slice(&key[..16])
            .map_err(|_| KError::InvalidArgument)?;
        c.encrypt_in_place_detached(nonce_ga, len_pt, &mut buf)
            .map_err(|_| KError::InvalidArgument)?
    } else {
        let c = aes_gcm::Aes256Gcm::new_from_slice(&key[..32])
            .map_err(|_| KError::InvalidArgument)?;
        c.encrypt_in_place_detached(nonce_ga, len_pt, &mut buf)
            .map_err(|_| KError::InvalidArgument)?
    };

    let mut out = Vec::with_capacity(4 + buf.len() + TAG_LEN);
    out.extend_from_slice(len_pt);
    out.extend_from_slice(&buf);
    out.extend_from_slice(tag.as_slice());
    Ok(out)
}

fn aes_open(key: &[u8; 32], key_len: usize, iv: &[u8; 12], record: &[u8], seq: u32) -> KResult<Vec<u8>> {
    use aes_gcm::aead::{AeadInPlace, KeyInit};
    use aes_gcm::aead::generic_array::GenericArray;

    if record.len() < 4 + TAG_LEN {
        return Err(KError::InvalidArgument);
    }
    let nonce = gcm_nonce(iv, seq);
    let (enc_len, tail) = record.split_at(4);
    let (ct, tag) = tail.split_at(tail.len() - TAG_LEN);
    let mut buf = ct.to_vec();
    let nonce_ga = GenericArray::from_slice(&nonce);
    let tag_ga = GenericArray::from_slice(tag);

    if key_len == 16 {
        let c = aes_gcm::Aes128Gcm::new_from_slice(&key[..16])
            .map_err(|_| KError::InvalidArgument)?;
        c.decrypt_in_place_detached(nonce_ga, enc_len, &mut buf, tag_ga)
            .map_err(|_| KError::InvalidArgument)?;
    } else {
        let c = aes_gcm::Aes256Gcm::new_from_slice(&key[..32])
            .map_err(|_| KError::InvalidArgument)?;
        c.decrypt_in_place_detached(nonce_ga, enc_len, &mut buf, tag_ga)
            .map_err(|_| KError::InvalidArgument)?;
    }

    if buf.is_empty() {
        return Err(KError::InvalidArgument);
    }
    let pad_len = buf[0] as usize;
    if 1 + pad_len > buf.len() {
        return Err(KError::InvalidArgument);
    }
    Ok(buf[1..buf.len() - pad_len].to_vec())
}

impl Cipher {
    /// Builds the cipher the key exchange selected. `key` and `iv` are the KDF
    /// outputs for this direction; `iv` may be empty for chacha20-poly1305,
    /// which takes its nonce from the packet sequence number instead.
    pub fn new(name: &str, key: &[u8], iv: &[u8]) -> KResult<Self> {
        if name == CIPHER_NAME {
            if key.len() < 64 {
                return Err(KError::InvalidArgument);
            }
            let mut km = [0u8; 64];
            km.copy_from_slice(&key[..64]);
            let a = Aead::new(&km);
            km.zeroize();
            return Ok(Cipher::ChaCha(a));
        }
        let klen = key_len(name);
        if key.len() < klen || iv.len() < 12 {
            return Err(KError::InvalidArgument);
        }
        let mut k = [0u8; 32];
        k[..klen].copy_from_slice(&key[..klen]);
        let mut i = [0u8; 12];
        i.copy_from_slice(&iv[..12]);
        Ok(Cipher::AesGcm {
            key: k,
            key_len: klen,
            iv: i,
        })
    }

    pub fn seal(&self, framed: &[u8], seq: u32) -> KResult<Vec<u8>> {
        match self {
            Cipher::ChaCha(a) => a.seal(framed, seq),
            Cipher::AesGcm { key, key_len, iv } => aes_seal(key, *key_len, iv, framed, seq),
        }
    }

    pub fn open_length(&self, enc_len: &[u8; 4], seq: u32) -> KResult<u32> {
        match self {
            Cipher::ChaCha(a) => a.open_length(enc_len, seq),
            // RFC 5647 sends the length in the clear as the AAD.
            Cipher::AesGcm { .. } => Ok(u32::from_be_bytes(*enc_len)),
        }
    }

    pub fn open(&self, record: &[u8], seq: u32) -> KResult<Vec<u8>> {
        match self {
            Cipher::ChaCha(a) => a.open(record, seq),
            Cipher::AesGcm { key, key_len, iv } => aes_open(key, *key_len, iv, record, seq),
        }
    }
}
