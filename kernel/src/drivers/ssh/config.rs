#![allow(dead_code)]

use crate::prelude::*;
use super::base64;

// No compiled-in account. This file used to carry DEV_USER and DEV_PASSWORD, a
// working credential that shipped in the repository and on every board built
// from it, and a fixed HOST_KEY_SEED that was declared but never used. All three
// are gone: accounts live in /etc/passwd and are provisioned once over the serial
// console, and the host key is generated per board and persisted (host_key_store).

/// Lee las claves públicas autorizadas desde `/etc/authorized_keys` en el VFS.
/// Soporta formato estándar OpenSSH (`ssh-ed25519 <base64-blob> [comentario]`).
pub fn authorized_key_blobs() -> Vec<Vec<u8>> {
    let mut keys = Vec::new();
    if let Ok(inode) = crate::vfs::mount::resolve("/etc/authorized_keys") {
        let mut buf = alloc::vec![0u8; 2048];
        if let Ok(n) = inode.read_at(0, &mut buf) {
            if let Ok(content) = core::str::from_utf8(&buf[..n]) {
                for line in content.lines() {
                    let line = line.trim();
                    if line.is_empty() || line.starts_with('#') {
                        continue;
                    }
                    let mut parts = line.split_whitespace();
                    let key_type = match parts.next() {
                        Some(t) => t,
                        None => continue,
                    };
                    if key_type != "ssh-ed25519" {
                        continue;
                    }
                    let b64_blob = match parts.next() {
                        Some(b) => b,
                        None => continue,
                    };
                    if let Some(blob) = base64::decode(b64_blob) {
                        // El blob SSH-2.0 de ssh-ed25519 tiene exactamente 51 bytes:
                        // 4 bytes len(11) + "ssh-ed25519" (11) + 4 bytes len(32) + 32-byte pubkey
                        if blob.len() == 51 && &blob[4..15] == b"ssh-ed25519" {
                            keys.push(blob);
                        }
                    }
                }
            }
        }
    }
    keys
}

