#![allow(dead_code)]

pub mod auth;
pub mod base64;
pub mod channel;
pub mod config;
pub mod crypt;
pub mod crypto_rng;
pub mod crypto_smoke;
pub mod host_key_store;
pub mod kex;
pub mod proto;

use core::str;

use esp_println::println;
use rand_core::RngCore;
use sha2::{Digest, Sha256};

use crate::prelude::*;

use channel::Channel;
use crypt::Cipher;

pub mod sftp;
pub use crypto_rng::HwRng;
use ed25519_dalek::SigningKey;
use proto::{frame_packet, Reader, Writer};

use zeroize::Zeroize;

pub const SSH_PORT: u16 = 22;

/// Largest inbound byte stream the reassembly buffer will hold.
///
/// This must exceed one complete packet, not merely be "large enough in
/// practice": `read_all` stops reading once the buffer is full, and `next_packet`
/// consumes nothing until a whole packet has arrived, so a limit smaller than a
/// packet deadlocks the connection with the TCP receive buffer full and the state
/// machine waiting forever. It was 8192, which quietly capped the server at 8 KiB
/// inbound packets; an SFTP WRITE of 32 KiB then hung the session and left the
/// listener socket occupied. Sized from MAX_PACKET plus its length field and AEAD
/// tag, with headroom.
const MAX_RX_BUFFER_SIZE: usize = proto::MAX_PACKET + 4 + 32 + 4096;

/// Most output allowed to wait for the socket.
///
/// `tx` is a Vec that grows whenever the socket refuses bytes, and this crate
/// runs on a 128 KB SRAM heap. Left uncapped, a session that outruns the link
/// doubles the buffer until an allocation fails and the connection dies -- which
/// is what truncated a file transfer at a couple of hundred kilobytes. The cap
/// is the backpressure: a full `tx` stops pumping, the session ring fills, and
/// sys_write blocks the producer until the link catches up.
const MAX_TX_BUFFER_SIZE: usize = 16 * 1024;

const SSH_MSG_USERAUTH_PK_OK: u8 = 60;

const MAX_AUTH_ATTEMPTS: u32 = 6;

const DISCONNECT_KEY_EXCHANGE_FAILED: u32 = 3;
const DISCONNECT_PROTOCOL_ERROR: u32 = 2;
const DISCONNECT_BY_APPLICATION: u32 = 11;

pub trait Transport {
    fn read(&mut self, buf: &mut [u8]) -> KResult<usize>;

    fn write(&mut self, buf: &[u8]) -> KResult<usize>;

    fn close(&mut self);
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum State {
    VersionExchange,
    KexInit,
    Kex,
    Encrypted,
    UserAuth,
    Session,
    Closed,
}

pub struct HostKey {
    signing: SigningKey,
}

impl HostKey {
    pub fn generate(rng: &mut HwRng) -> Self {
        let mut seed = [0u8; 32];
        rng.fill_bytes(&mut seed);
        let signing = SigningKey::from_bytes(&seed);
        Self { signing }
    }

    pub fn from_seed(seed: &[u8; 32]) -> Self {
        Self {
            signing: SigningKey::from_bytes(seed),
        }
    }

    /// Carga la clave de host de NVS flash si existe, o genera una nueva vía TRNG
    /// y la persiste en flash (sector 1 de NVS, 0x0000_A000).
    pub fn load_or_generate(rng: &mut HwRng) -> Self {
        if let Some(seed) = host_key_store::load_seed() {
            println!("[ssh] loaded persistent host key from NVS flash (0x0000_A000)");
            return Self::from_seed(&seed);
        }

        println!("[ssh] generating persistent Ed25519 host key via TRNG...");
        let mut seed = [0u8; 32];
        rng.fill_bytes(&mut seed);
        if let Err(e) = host_key_store::save_seed(&seed) {
            println!("[ssh] WARN: failed to save host key to NVS ({:?}); using ephemeral", e);
        } else {
            println!("[ssh] host key persisted to NVS (0x0000_A000)");
        }
        Self::from_seed(&seed)
    }

    fn signing(&self) -> &SigningKey {
        &self.signing
    }

    pub fn public_blob(&self) -> Vec<u8> {
        kex::host_key_blob(&self.signing.verifying_key())
    }

    pub fn fingerprint(&self) -> String {
        let blob = self.public_blob();
        let digest: [u8; 32] = Sha256::digest(&blob).into();
        let mut s = String::from("SHA256:");
        s.push_str(&base64::encode_nopad(&digest));
        s
    }
}

pub struct Connection {
    state: State,
    started: bool,

    rx: Vec<u8>,
    tx: Vec<u8>,

    v_c: Vec<u8>,
    i_c: Vec<u8>,
    i_s: Vec<u8>,

    session_id: Option<[u8; 32]>,

    send_seq: u32,
    recv_seq: u32,

    out_encrypted: bool,
    in_encrypted: bool,
    enc_out: Option<Cipher>,
    enc_in: Option<Cipher>,
    /// Name of the cipher the key exchange selected, so framing can pad to its
    /// block size and key derivation can ask for its key and IV lengths.
    cipher_in_name: &'static str,
    cipher_out_name: &'static str,
    /// Invocation counters for ciphers whose nonce advances per encrypted packet
    /// rather than following the SSH sequence number. They start at zero at
    /// NEWKEYS and count only packets that were actually encrypted.
    cipher_in_count: u32,
    cipher_out_count: u32,
    /// True once this connection has seen its first inbound byte. The diagnostic
    /// trail is reset at that moment rather than at construction, because the
    /// server builds a fresh Connection as soon as one closes and clearing there
    /// would erase the evidence of the session that just ended.
    saw_data: bool,
    /// Set when the client sent CHANNEL_EOF on an SFTP channel. The channel is
    /// closed once the queued replies have drained, mirroring how a shell's exit
    /// ends its channel.
    sftp_eof: bool,
    awaiting_client_newkeys: bool,

    authed: bool,
    auth_user: String,
    auth_fails: u32,

    channel: Option<Channel>,

    closing: bool,
    closing_deadline: u64,

    conn_start_ms: u64,
    last_activity_ms: u64,

    rng: HwRng,
}

impl Connection {
    pub fn new(rng: HwRng) -> Self {
        let now = crate::arch::xtensa::timer::uptime_ms();
        Self {
            state: State::VersionExchange,
            started: false,
            rx: Vec::new(),
            tx: Vec::new(),
            v_c: Vec::new(),
            i_c: Vec::new(),
            i_s: Vec::new(),
            session_id: None,
            send_seq: 0,
            recv_seq: 0,
            out_encrypted: false,
            in_encrypted: false,
            enc_out: None,
            enc_in: None,
            cipher_in_name: crypt::CIPHER_NAME,
            cipher_out_name: crypt::CIPHER_NAME,
            cipher_in_count: 0,
            cipher_out_count: 0,
            sftp_eof: false,
            saw_data: false,
            awaiting_client_newkeys: false,
            authed: false,
            auth_user: String::new(),
            auth_fails: 0,
            channel: None,
            closing: false,
            closing_deadline: 0,
            conn_start_ms: now,
            last_activity_ms: now,
            rng,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn is_closed(&self) -> bool {
        self.state == State::Closed
    }

    /// Publishes this connection's transport state to netdiag. Called by the net
    /// task once per pump; costs a handful of atomic stores.
    pub fn record_diag(&self) {
        let (win, ring) = match self.channel.as_ref() {
            Some(ch) => (ch.send_window, ch.pending_output()),
            None => (0, 0),
        };
        crate::drivers::netdiag::record_ssh(self.state as u8, win, self.tx.len(), ring);
    }

    /// Tears the session down for good, whatever killed it -- clean logout, a
    /// client CHANNEL_CLOSE, or the TCP socket dropping out from under us.
    ///
    /// Dropping the Channel drops its SessionShell, which closes the channel, so
    /// the shell's next read sees EOF and its task exits. The process is then
    /// collected by process::reap_orphans. Idempotent: once channel is None this
    /// costs nothing, which matters because the caller polls it.
    pub fn shutdown(&mut self) {
        self.close_shell();
        self.channel = None;
        self.state = State::Closed;
    }

    pub fn pump<T: Transport>(&mut self, t: &mut T, host: &HostKey) -> KResult<()> {
        if self.state == State::Closed {
            return Ok(());
        }

        let now = crate::arch::xtensa::timer::uptime_ms();

        // Timeout de autenticación: cierra la conexión si no se autentica en 60s
        if !self.authed && now >= self.conn_start_ms.saturating_add(60_000) {
            self.disconnect(DISCONNECT_PROTOCOL_ERROR, "Authentication timeout (60s)")?;
            return Ok(());
        }

        // Timeout de inactividad de sesión interactiva: desconecta tras 300s (5m) de silencio
        if self.state == State::Session && now >= self.last_activity_ms.saturating_add(300_000) {
            self.disconnect(DISCONNECT_BY_APPLICATION, "Session idle timeout (300s)")?;
            return Ok(());
        }

        if !self.started {
            self.started = true;

            self.tx.extend_from_slice(proto::IDENT.as_bytes());
            self.tx.extend_from_slice(b"\r\n");
            let kexinit = self.build_server_kexinit();
            self.i_s = kexinit.clone();
            self.send_packet(&kexinit)?;
        }

        self.read_all(t)?;

        if self.state == State::VersionExchange {
            match self.try_take_version_line()? {
                Some(vc) => {
                    self.v_c = vc;
                    self.state = State::KexInit;
                }
                None => {
                    self.flush(t)?;
                    return Ok(());
                }
            }
        }

        while self.state != State::Closed {
            // A failure here used to propagate with `?`, which ended the session
            // with no DISCONNECT message: the peer sees only a closed socket. The
            // cause is now recorded so /proc/net/diag can explain it after the
            // fact.
            let payload = match self.next_packet() {
                Ok(Some(p)) => p,
                Ok(None) => break,
                Err(e) => {
                    crate::drivers::netdiag::record_ssh_failure_if_empty(
                        "read",
                        alloc::format!("state={} err={:?}", self.state as u8, e),
                    );
                    return Err(e);
                }
            };
            // Record every message type this connection received, so a client
            // that stops early leaves a visible trail of where it stopped.
            if let Some(msg) = payload.first().copied() {
                crate::drivers::netdiag::record_stage(&alloc::format!("m{}", msg));
            }
            if let Err(e) = self.handle_packet(&payload, host) {
                let msg = payload.first().copied().unwrap_or(0);
                crate::drivers::netdiag::record_ssh_failure_if_empty(
                    "handle",
                    alloc::format!("state={} msg={} err={:?}", self.state as u8, msg, e),
                );
                return Err(e);
            }
        }

        if self.state == State::Session {
            self.pump_shell_output()?;

            // The shell exited on its own and we have flushed its last bytes (the
            // "logout"). No flag to clear: the shell's own death is the signal.
            if !self.closing && self.shell_exited() && !self.shell_has_output() {
                self.close_channel_from_shell()?;
                self.closing = true;
                self.closing_deadline =
                    crate::arch::xtensa::timer::uptime_ms().saturating_add(1500);
            }

            // An SFTP channel ends when the client says so and every queued
            // reply has been sent. Without this branch nothing closes it, since
            // there is no process whose exit could be observed.
            if !self.closing && self.sftp_eof && !self.shell_has_output() {
                self.close_channel_from_shell()?;
                self.closing = true;
                self.closing_deadline =
                    crate::arch::xtensa::timer::uptime_ms().saturating_add(1500);
            }

            if self.closing && crate::arch::xtensa::timer::uptime_ms() >= self.closing_deadline {
                self.state = State::Closed;
            }
        }

        self.flush(t)?;
        Ok(())
    }

    fn read_all<T: Transport>(&mut self, t: &mut T) -> KResult<()> {
        let mut tmp = [0u8; 1024];
        loop {
            if self.rx.len() >= MAX_RX_BUFFER_SIZE {
                break;
            }
            let max_to_read = tmp.len().min(MAX_RX_BUFFER_SIZE - self.rx.len());
            match t.read(&mut tmp[..max_to_read]) {
                Ok(0) => break,
                Ok(n) => {
                    if !self.saw_data {
                        // First byte of a new session: reset the trail so what is
                        // reported afterwards describes this client, not the one
                        // before it.
                        self.saw_data = true;
                        crate::drivers::netdiag::clear_ssh_failure();
                        crate::drivers::netdiag::clear_stages();
                    }
                    self.rx.extend_from_slice(&tmp[..n]);
                    self.last_activity_ms = crate::arch::xtensa::timer::uptime_ms();
                    if n < max_to_read {
                        break;
                    }
                }
                Err(KError::WouldBlock) => break,
                Err(e) => return Err(e),
            }
        }
        Ok(())
    }

    fn flush<T: Transport>(&mut self, t: &mut T) -> KResult<()> {
        if self.tx.is_empty() {
            return Ok(());
        }
        let mut sent = 0;
        while sent < self.tx.len() {
            match t.write(&self.tx[sent..]) {
                Ok(0) => break,
                Ok(n) => sent += n,
                Err(KError::WouldBlock) => break,
                Err(e) => return Err(e),
            }
        }
        if sent > 0 {
            self.tx.drain(0..sent);
        }
        Ok(())
    }

    fn send_packet(&mut self, payload: &[u8]) -> KResult<()> {
        let pad_fill = (self.rng.next_u32() & 0xff) as u8;

        let framed = if self.out_encrypted {
            // Padding must fill a whole cipher block, and the block size is a
            // property of the negotiated cipher: 8 for chacha20-poly1305, 16 for
            // AES-GCM (RFC 5647 section 7.1).
            proto::frame_packet_aead(
                payload,
                crypt::block_size(self.cipher_out_name),
                pad_fill,
            )
        } else {
            frame_packet(payload, proto::MIN_BLOCK, pad_fill)
        };
        let seq = if crypt::uses_seq_nonce(self.cipher_out_name) {
            self.send_seq
        } else {
            self.cipher_out_count
        };
        let record = if self.out_encrypted {
            let aead = self.enc_out.clone().ok_or(KError::InvalidArgument)?;
            aead.seal(&framed, seq)?
        } else {
            framed
        };
        self.tx.extend_from_slice(&record);
        self.send_seq = self.send_seq.wrapping_add(1);
        if self.out_encrypted {
            self.cipher_out_count = self.cipher_out_count.wrapping_add(1);
        }
        Ok(())
    }

    fn next_packet(&mut self) -> KResult<Option<Vec<u8>>> {
        if self.in_encrypted {
            let aead = self.enc_in.clone().ok_or(KError::InvalidArgument)?;
            if self.rx.len() < 4 {
                return Ok(None);
            }
            let mut enc_len = [0u8; 4];
            enc_len.copy_from_slice(&self.rx[..4]);
            let cipher_seq = if crypt::uses_seq_nonce(self.cipher_in_name) {
                self.recv_seq
            } else {
                self.cipher_in_count
            };
            let len = match aead.open_length(&enc_len, cipher_seq) {
                Ok(l) => l as usize,
                Err(e) => {
                    // The length could not be recovered, so nothing downstream can
                    // proceed. Name the cipher, the counter and the raw bytes: with
                    // an AEAD length in the clear this should never fail, so if it
                    // does the framing assumption is wrong.
                    crate::drivers::netdiag::record_ssh_failure(
                        "len",
                        alloc::format!(
                            "cipher={} seq={} raw={:02x}{:02x}{:02x}{:02x} err={:?}",
                            self.cipher_in_name, cipher_seq,
                            enc_len[0], enc_len[1], enc_len[2], enc_len[3], e
                        ),
                    );
                    return Err(e);
                }
            };
            if len < 1 + proto::MIN_PADDING || len > proto::MAX_PACKET {
                crate::drivers::netdiag::record_ssh_failure(
                    "badlen",
                    alloc::format!(
                        "cipher={} seq={} len={} raw={:02x}{:02x}{:02x}{:02x} rx={}",
                        self.cipher_in_name, cipher_seq, len,
                        enc_len[0], enc_len[1], enc_len[2], enc_len[3], self.rx.len()
                    ),
                );
                return Err(KError::InvalidArgument);
            }
            let total = 4 + len + crypt::TAG_LEN;
            if self.rx.len() < total {
                return Ok(None);
            }
            let record = self.rx[..total].to_vec();
            let payload = match aead.open(&record, cipher_seq) {
                Ok(p) => p,
                Err(e) => {
                    // Authentication failed: the key, the nonce or the counter is
                    // wrong for this direction. Recorded with the cipher and the
                    // counter so the next attempt is diagnosable rather than a
                    // bare closed socket on the client.
                    crate::drivers::netdiag::record_ssh_failure(
                        "open",
                        alloc::format!(
                            "cipher={} seq={} len={} msg={:?}",
                            self.cipher_in_name, cipher_seq, len, e
                        ),
                    );
                    return Err(e);
                }
            };
            self.rx.drain(0..total);
            self.recv_seq = self.recv_seq.wrapping_add(1);
            self.cipher_in_count = self.cipher_in_count.wrapping_add(1);
            Ok(Some(payload))
        } else {
            if self.rx.len() < 4 {
                return Ok(None);
            }
            let plen =
                u32::from_be_bytes([self.rx[0], self.rx[1], self.rx[2], self.rx[3]]) as usize;
            if plen < 1 + proto::MIN_PADDING || plen > proto::MAX_PACKET {
                return Err(KError::InvalidArgument);
            }
            let total = 4 + plen;
            if self.rx.len() < total {
                return Ok(None);
            }
            let (payload, consumed) = proto::parse_packet(&self.rx)?;
            self.rx.drain(0..consumed);
            self.recv_seq = self.recv_seq.wrapping_add(1);
            Ok(Some(payload))
        }
    }

    fn try_take_version_line(&mut self) -> KResult<Option<Vec<u8>>> {
        loop {
            let nl = match self.rx.iter().position(|&b| b == b'\n') {
                Some(i) => i,
                None => {
                    if self.rx.len() > 255 {
                        return Err(KError::InvalidArgument);
                    }
                    return Ok(None);
                }
            };

            let mut line: Vec<u8> = self.rx[..nl].to_vec();
            self.rx.drain(0..=nl);
            if line.last() == Some(&b'\r') {
                line.pop();
            }
            if line.len() > 255 {
                return Err(KError::InvalidArgument);
            }
            if line.starts_with(b"SSH-") {
                // The identification string names the implementation, which is
                // the first thing worth knowing about a client that is not
                // OpenSSH.
                crate::drivers::netdiag::record_stage(
                    core::str::from_utf8(&line).unwrap_or("ident?"),
                );
                return Ok(Some(line));
            }
        }
    }

    fn build_server_kexinit(&mut self) -> Vec<u8> {
        let mut cookie = [0u8; 16];
        self.rng.fill_bytes(&mut cookie);
        let mut w = Writer::new();
        w.put_u8(proto::SSH_MSG_KEXINIT);

        for b in cookie.iter() {
            w.put_u8(*b);
        }
        w.put_name_list(&[kex::KEX_NAME, kex::KEX_NAME_ALIAS])
            .put_name_list(&[kex::HOSTKEY_NAME])
            .put_name_list(&crypt::CIPHER_LIST)
            .put_name_list(&crypt::CIPHER_LIST)
            // Every cipher offered above is AEAD, so the MAC algorithm is never
            // used: the tag is implicit and the list is ignored at the framing
            // level. It still has to be present and non-empty, because some
            // implementations (paramiko among them) refuse a peer that offers no
            // MAC at all, and OpenSSH tolerates the empty list, which is why that
            // went unnoticed. See core-reference API-010.
            .put_name_list(&crypt::MAC_LIST)
            .put_name_list(&crypt::MAC_LIST)
            .put_name_list(&["none"])
            .put_name_list(&["none"])
            .put_name_list(&[])
            .put_name_list(&[])
            .put_bool(false)
            .put_u32(0);
        w.into_bytes()
    }

    fn negotiate(&mut self, client_kexinit: &[u8]) -> KResult<()> {
        let mut r = Reader::new(client_kexinit);
        let _msg = r.get_u8()?;
        let _cookie = {
            for _ in 0..16 {
                let _ = r.get_u8()?;
            }
        };
        let kex_algs = r.get_name_list()?;
        let _host_algs = r.get_name_list()?;
        let enc_c2s = r.get_name_list()?;
        let enc_s2c = r.get_name_list()?;

        let kex_ok = kex_algs
            .iter()
            .any(|a| a == kex::KEX_NAME || a == kex::KEX_NAME_ALIAS);
        if !kex_ok {
            return Err(KError::NotSupported);
        }

        // RFC 4253 section 7.1: the algorithm used is the first one on the
        // CLIENT's list that the server also supports. Getting this backwards is
        // not cosmetic -- a client that states a preference and sees the server
        // pick a different one of its own algorithms may refuse the connection,
        // which is exactly what a PuTTY-derived client does.
        let pick = |client: &[alloc::string::String]| -> Option<&'static str> {
            for offered in client.iter() {
                for name in crypt::CIPHER_LIST.iter() {
                    if offered == name {
                        return Some(name);
                    }
                }
            }
            None
        };
        let c2s = pick(&enc_c2s).ok_or(KError::NotSupported)?;
        let s2c = pick(&enc_s2c).ok_or(KError::NotSupported)?;
        self.cipher_in_name = c2s;
        self.cipher_out_name = s2c;
        // Record the choice by index so /proc/net/diag can report what was
        // negotiated when a later packet fails.
        let idx = |n: &str| -> u8 {
            match n {
                crypt::CIPHER_AES128_GCM => 1,
                crypt::CIPHER_AES256_GCM => 2,
                _ => 0,
            }
        };
        crate::drivers::netdiag::record_negotiated(idx(c2s), idx(s2c));
        Ok(())
    }

    fn handle_packet(&mut self, payload: &[u8], host: &HostKey) -> KResult<()> {
        if payload.is_empty() {
            return Ok(());
        }
        let msg = payload[0];

        match msg {
            proto::SSH_MSG_DISCONNECT => {
                self.state = State::Closed;
                return Ok(());
            }
            proto::SSH_MSG_IGNORE | proto::SSH_MSG_DEBUG => return Ok(()),
            proto::SSH_MSG_GLOBAL_REQUEST => {
                let mut r = Reader::new(payload);
                let _ = r.get_u8();
                let _name = r.get_string();
                if let Ok(want_reply) = r.get_bool() {
                    if want_reply {
                        let mut w = Writer::new();
                        w.put_u8(proto::SSH_MSG_REQUEST_FAILURE);
                        let p = w.into_bytes();
                        self.send_packet(&p)?;
                    }
                }
                return Ok(());
            }
            _ => {}
        }

        match self.state {
            State::KexInit => self.on_kexinit(payload, msg),
            State::Kex => self.on_kex(payload, msg, host),
            State::Encrypted => self.on_service_request(payload, msg),
            State::UserAuth => self.on_userauth(payload, msg),
            State::Session => self.on_session(payload, msg),
            _ => Ok(()),
        }
    }

    fn on_kexinit(&mut self, payload: &[u8], msg: u8) -> KResult<()> {
        if msg != proto::SSH_MSG_KEXINIT {
            return self.disconnect(DISCONNECT_PROTOCOL_ERROR, "expected KEXINIT");
        }

        self.i_c = payload.to_vec();
        if self.negotiate(payload).is_err() {
            return self.disconnect(DISCONNECT_KEY_EXCHANGE_FAILED, "no common algorithms");
        }
        self.state = State::Kex;
        Ok(())
    }

    fn on_kex(&mut self, payload: &[u8], msg: u8, host: &HostKey) -> KResult<()> {
        if msg == proto::SSH_MSG_NEWKEYS {
            if self.awaiting_client_newkeys {
                self.in_encrypted = true;
                self.awaiting_client_newkeys = false;
                self.state = State::Encrypted;
                return Ok(());
            }
            return self.disconnect(DISCONNECT_PROTOCOL_ERROR, "unexpected NEWKEYS");
        }
        if msg != proto::SSH_MSG_KEX_ECDH_INIT {
            return self.disconnect(DISCONNECT_PROTOCOL_ERROR, "expected KEX_ECDH_INIT");
        }

        let mut r = Reader::new(payload);
        let _ = r.get_u8()?;
        let q_c = r.get_string()?;

        let v_s = proto::IDENT.as_bytes();
        let result = kex::run_server(
            &mut self.rng,
            host.signing(),
            &self.v_c,
            v_s,
            &self.i_c,
            &self.i_s,
            q_c,
        );
        let kx = match result {
            Ok(k) => k,
            Err(_) => return self.disconnect(DISCONNECT_KEY_EXCHANGE_FAILED, "kex failed"),
        };

        if self.session_id.is_none() {
            self.session_id = Some(kx.h);
        }
        let session_id = self.session_id.unwrap();

        let mut w = Writer::new();
        w.put_u8(proto::SSH_MSG_KEX_ECDH_REPLY)
            .put_string(&kx.k_s)
            .put_string(&kx.q_s)
            .put_string(&kx.sig_blob);
        let reply = w.into_bytes();
        self.send_packet(&reply)?;

        let mut nk = Writer::new();
        nk.put_u8(proto::SSH_MSG_NEWKEYS);
        let nk = nk.into_bytes();
        self.send_packet(&nk)?;

        // RFC 4253 section 7.2 derives four values per direction pair: A and B
        // are the IVs, C and D the encryption keys. chacha20-poly1305 takes its
        // nonce from the packet sequence number and needs no IV, while AES-GCM
        // needs a 12-octet one, so the lengths come from the negotiated cipher
        // rather than being fixed.
        let in_klen = crypt::key_len(self.cipher_in_name);
        let out_klen = crypt::key_len(self.cipher_out_name);
        let in_ivlen = crypt::iv_len(self.cipher_in_name);
        let out_ivlen = crypt::iv_len(self.cipher_out_name);

        let mut c_key = alloc::vec![0u8; in_klen];
        let mut d_key = alloc::vec![0u8; out_klen];
        let mut a_iv = alloc::vec![0u8; in_ivlen];
        let mut b_iv = alloc::vec![0u8; out_ivlen];
        if in_klen > 0 {
            kex::derive_key(&kx.k_mpint, &kx.h, b'C', &session_id, &mut c_key);
        }
        if out_klen > 0 {
            kex::derive_key(&kx.k_mpint, &kx.h, b'D', &session_id, &mut d_key);
        }
        if in_ivlen > 0 {
            kex::derive_key(&kx.k_mpint, &kx.h, b'A', &session_id, &mut a_iv);
        }
        if out_ivlen > 0 {
            kex::derive_key(&kx.k_mpint, &kx.h, b'B', &session_id, &mut b_iv);
        }

        let enc_in = Cipher::new(self.cipher_in_name, &c_key, &a_iv)?;
        let enc_out = Cipher::new(self.cipher_out_name, &d_key, &b_iv)?;
        self.enc_in = Some(enc_in);
        self.enc_out = Some(enc_out);
        c_key.zeroize();
        d_key.zeroize();
        a_iv.zeroize();
        b_iv.zeroize();

        self.out_encrypted = true;
        // New keys start their own invocation counters.
        self.cipher_in_count = 0;
        self.cipher_out_count = 0;

        self.awaiting_client_newkeys = true;
        Ok(())
    }

    fn on_service_request(&mut self, payload: &[u8], msg: u8) -> KResult<()> {
        if msg != proto::SSH_MSG_SERVICE_REQUEST {
            return self.disconnect(DISCONNECT_PROTOCOL_ERROR, "expected SERVICE_REQUEST");
        }
        let mut r = Reader::new(payload);
        let _ = r.get_u8()?;
        let service = r.get_string()?;
        if service != b"ssh-userauth" {
            return self.disconnect(DISCONNECT_BY_APPLICATION, "service not supported");
        }
        let mut w = Writer::new();
        w.put_u8(proto::SSH_MSG_SERVICE_ACCEPT)
            .put_string(b"ssh-userauth");
        let p = w.into_bytes();
        self.send_packet(&p)?;
        self.state = State::UserAuth;
        Ok(())
    }

    fn on_userauth(&mut self, payload: &[u8], msg: u8) -> KResult<()> {
        if msg != proto::SSH_MSG_USERAUTH_REQUEST {
            return Ok(());
        }
        let mut r = Reader::new(payload);
        let _ = r.get_u8()?;
        let user_str = str::from_utf8(r.get_string()?).map_err(|_| KError::InvalidArgument)?;
        let user = String::from(user_str);
        let _service = r.get_string()?;
        let method = r.get_string()?;

        let session_id = match &self.session_id {
            Some(s) => *s,
            None => return self.disconnect(DISCONNECT_PROTOCOL_ERROR, "no session_id"),
        };

        match method {
            b"password" => {
                let _ = r.get_bool()?;
                let password = r.get_string()?;
                match auth::check_password(&user, password) {
                    auth::AuthResult::Success => {
                        self.auth_user = user;
                        self.authed = true;
                        self.send_userauth_success()?;
                    }
                    _ => self.fail_auth()?,
                }
            }
            b"publickey" => {
                let has_sig = r.get_bool()?;
                let algo = r.get_string()?;
                let key_blob = r.get_string()?;
                if !has_sig {
                    if auth::probe_publickey(&user, algo, key_blob) {
                        let mut w = Writer::new();
                        w.put_u8(SSH_MSG_USERAUTH_PK_OK)
                            .put_string(algo)
                            .put_string(key_blob);
                        let p = w.into_bytes();
                        self.send_packet(&p)?;
                    } else {
                        self.fail_auth()?;
                    }
                } else {
                    let signature = r.get_string()?;
                    match auth::verify_publickey(&user, algo, key_blob, signature, &session_id) {
                        auth::AuthResult::Success => {
                            self.auth_user = user;
                            self.authed = true;
                            self.send_userauth_success()?;
                        }
                        _ => self.fail_auth()?,
                    }
                }
            }

            _ => self.fail_auth()?,
        }
        Ok(())
    }

    fn send_userauth_success(&mut self) -> KResult<()> {
        let mut w = Writer::new();
        w.put_u8(proto::SSH_MSG_USERAUTH_SUCCESS);
        let p = w.into_bytes();
        self.send_packet(&p)?;
        self.state = State::Session;
        crate::drivers::netdiag::record_stage("authed");
        Ok(())
    }

    fn fail_auth(&mut self) -> KResult<()> {
        self.auth_fails += 1;

        let mut w = Writer::new();
        w.put_u8(proto::SSH_MSG_USERAUTH_FAILURE)
            .put_name_list(&["publickey", "password"])
            .put_bool(false);
        let p = w.into_bytes();
        self.send_packet(&p)?;
        if self.auth_fails >= MAX_AUTH_ATTEMPTS {
            return self.disconnect(DISCONNECT_BY_APPLICATION, "too many attempts");
        }
        Ok(())
    }

    fn on_session(&mut self, payload: &[u8], msg: u8) -> KResult<()> {
        match msg {
            proto::SSH_MSG_CHANNEL_OPEN => self.on_channel_open(payload),
            proto::SSH_MSG_CHANNEL_REQUEST => self.on_channel_request(payload),
            proto::SSH_MSG_CHANNEL_DATA => self.on_channel_data(payload),
            proto::SSH_MSG_CHANNEL_WINDOW_ADJUST => {
                let mut r = Reader::new(payload);
                let _ = r.get_u8()?;
                let _recipient = r.get_u32()?;
                let add = r.get_u32()?;
                crate::drivers::netdiag::ssh_window_adjust(add);
                if let Some(ch) = self.channel.as_mut() {
                    ch.add_send_window(add);
                }
                Ok(())
            }
            proto::SSH_MSG_CHANNEL_EOF => {
                // An SFTP client sends EOF when it is finished and then waits for
                // the server to close the channel; ignoring it left `quit`
                // hanging until the client timed out. The close itself happens
                // after the queued responses drain, below.
                if self.channel.as_ref().map(|c| c.sftp_active()).unwrap_or(false) {
                    self.sftp_eof = true;
                }
                Ok(())
            }
            proto::SSH_MSG_CHANNEL_CLOSE => {
                if !self.closing {
                    if let Some(ch) = self.channel.as_ref() {
                        let remote_id = ch.remote_id;
                        let mut w = Writer::new();
                        w.put_u8(proto::SSH_MSG_CHANNEL_CLOSE).put_u32(remote_id);
                        let p = w.into_bytes();
                        self.send_packet(&p)?;
                    }
                }
                self.close_shell();
                self.state = State::Closed;
                Ok(())
            }
            _ => Ok(()),
        }
    }

    fn on_channel_open(&mut self, payload: &[u8]) -> KResult<()> {
        let mut r = Reader::new(payload);
        let _ = r.get_u8()?;
        let ch_type = r.get_string()?;
        let remote_id = r.get_u32()?;
        let peer_window = r.get_u32()?;
        let peer_max_packet = r.get_u32()?;

        if ch_type != b"session" || self.channel.is_some() {
            let mut w = Writer::new();
            w.put_u8(proto::SSH_MSG_CHANNEL_OPEN_FAILURE)
                .put_u32(remote_id)
                .put_u32(3)
                .put_string(b"only one session channel is supported")
                .put_string(b"");
            let p = w.into_bytes();
            return self.send_packet(&p);
        }

        let local_id = 0u32;
        let ch = Channel::new(local_id, remote_id, peer_window, peer_max_packet);
        self.channel = Some(ch);

        let mut w = Writer::new();
        w.put_u8(proto::SSH_MSG_CHANNEL_OPEN_CONFIRMATION)
            .put_u32(remote_id)
            .put_u32(local_id)
            .put_u32(channel::INITIAL_WINDOW)
            .put_u32(channel::MAX_CHANNEL_PACKET);
        let p = w.into_bytes();
        self.send_packet(&p)
    }

    fn on_channel_request(&mut self, payload: &[u8]) -> KResult<()> {
        let mut r = Reader::new(payload);
        let _ = r.get_u8()?;
        let _recipient = r.get_u32()?;
        let req_type = r.get_string()?.to_vec();
        let want_reply = r.get_bool()?;

        let mut exec_cmd = None;
        let mut subsystem = None;
        let (cols, rows) = if req_type == b"pty-req" {
            let _term = r.get_string()?;
            let cols = r.get_u32()?;
            let rows = r.get_u32()?;
            (cols, rows)
        } else if req_type == b"window-change" {
            // A resize on a live session. The four fields are columns, rows and the
            // pixel dimensions, which this kernel has no use for; the size is applied
            // to the session directly below rather than going through `on_request`,
            // because the session already exists by the time a client resizes.
            let cols = r.get_u32()?;
            let rows = r.get_u32()?;
            if let Some(ch) = self.channel.as_mut() {
                ch.pty_cols = cols;
                ch.pty_rows = rows;
            }
            // Through the channel's shell, which is where the session is reachable
            // from here. A resize with no shell running is not an error: a client may
            // resize before it asks for one, and `pty_cols` above has already recorded
            // it for whenever the shell does start.
            if let Some(ch) = self.channel.as_mut() {
                if let Some(shell) = ch.session_chan() {
                    shell.set_client_winsize(cols, rows);
                }
            }
            if want_reply {
                // SSH expects no reply to window-change; a client that asked for one
                // gets a success anyway rather than a hang.
                let mut w = crate::drivers::ssh::proto::Writer::new();
                w.put_u8(crate::drivers::ssh::proto::SSH_MSG_CHANNEL_SUCCESS)
                    .put_u32(self.channel.as_ref().map(|c| c.remote_id).unwrap_or(0));
                let p = w.into_bytes();
                self.send_packet(&p)?;
            }
            return Ok(());
        } else if req_type == b"exec" {
            if let Ok(cmd) = r.get_string() {
                exec_cmd = Some(cmd.to_vec());
            }
            (0, 0)
        } else if req_type == b"subsystem" {
            // The subsystem name is a single string; "sftp" is the only one this
            // server implements.
            if let Ok(name) = r.get_string() {
                subsystem = Some(name.to_vec());
            }
            (0, 0)
        } else {
            (0, 0)
        };

        // Copied out before borrowing self.channel, and it is the authenticated name
        // rather than config::DEV_USER: /etc/passwd can admit other accounts, so the
        // two are not the same thing.
        let user = self.auth_user.clone();
        let (remote_id, success) = match self.channel.as_mut() {
            Some(ch) => (
                ch.remote_id,
                ch.on_request(
                    &req_type,
                    cols,
                    rows,
                    &user,
                    exec_cmd.as_deref(),
                    subsystem.as_deref(),
                ),
            ),
            None => return Ok(()),
        };

        if want_reply {
            let mut w = Writer::new();
            let code = if success {
                proto::SSH_MSG_CHANNEL_SUCCESS
            } else {
                proto::SSH_MSG_CHANNEL_FAILURE
            };
            w.put_u8(code).put_u32(remote_id);
            let p = w.into_bytes();
            self.send_packet(&p)?;
        }
        Ok(())
    }

    fn on_channel_data(&mut self, payload: &[u8]) -> KResult<()> {
        let mut r = Reader::new(payload);
        let _ = r.get_u8()?;
        let _recipient = r.get_u32()?;
        let data = r.get_string()?;

        let adjust = match self.channel.as_mut() {
            Some(ch) => ch.on_data(data)?,
            None => return Ok(()),
        };
        if let Some(add) = adjust {
            let remote_id = self.channel.as_ref().unwrap().remote_id;
            let mut w = Writer::new();
            w.put_u8(proto::SSH_MSG_CHANNEL_WINDOW_ADJUST)
                .put_u32(remote_id)
                .put_u32(add);
            let p = w.into_bytes();
            self.send_packet(&p)?;
        }
        Ok(())
    }

    fn shell_exited(&self) -> bool {
        self.channel.as_ref().map(|c| c.shell_exited()).unwrap_or(false)
    }

    fn shell_has_output(&self) -> bool {
        self.channel.as_ref().map(|c| c.has_output()).unwrap_or(false)
    }

    fn close_shell(&self) {
        if let Some(ch) = self.channel.as_ref() {
            ch.close_shell();
        }
    }

    fn pump_shell_output(&mut self) -> KResult<()> {
        let (remote_id, mut window, maxp, started) = match self.channel.as_ref() {
            Some(ch) => (
                ch.remote_id,
                ch.send_window,
                ch.peer_max_packet,
                ch.ready_for_output(),
            ),
            None => return Ok(()),
        };
        if !started {
            return Ok(());
        }
        loop {
            if window == 0 {
                if self.shell_has_output() {
                    crate::drivers::netdiag::ssh_window_stall();
                }
                break;
            }
            if self.tx.len() >= MAX_TX_BUFFER_SIZE {
                crate::drivers::netdiag::ssh_tx_cap_stall();
                break;
            }

            let cap = core::cmp::min(window as usize, maxp.saturating_sub(64) as usize).min(4096);
            if cap == 0 {
                break;
            }
            // Borrow ends with the statement, so send_packet can take &mut self.
            let data = match self.channel.as_ref() {
                Some(ch) => ch.take_output(cap),
                None => break,
            };
            if data.is_empty() {
                break;
            }
            let mut w = Writer::new();
            w.put_u8(proto::SSH_MSG_CHANNEL_DATA)
                .put_u32(remote_id)
                .put_string(&data);
            let p = w.into_bytes();
            self.send_packet(&p)?;
            crate::drivers::netdiag::ssh_data_sent(data.len());
            window = window.saturating_sub(data.len() as u32);
        }
        if let Some(ch) = self.channel.as_mut() {
            ch.send_window = window;
        }
        Ok(())
    }

    fn close_channel_from_shell(&mut self) -> KResult<()> {
        if let Some(ch) = self.channel.as_ref() {
            let remote_id = ch.remote_id;
            let mut w = Writer::new();
            w.put_u8(proto::SSH_MSG_CHANNEL_EOF).put_u32(remote_id);
            let eof = w.into_bytes();
            self.send_packet(&eof)?;
            let mut w2 = Writer::new();
            w2.put_u8(proto::SSH_MSG_CHANNEL_CLOSE).put_u32(remote_id);
            let close = w2.into_bytes();
            self.send_packet(&close)?;
        }
        Ok(())
    }

    fn disconnect(&mut self, reason: u32, desc: &str) -> KResult<()> {
        println!("[ssh] DISCONNECT (reason={}): {}", reason, desc);
        crate::drivers::netdiag::record_ssh_failure(
            "disconnect",
            alloc::format!("reason={} {}", reason, desc),
        );
        let mut w = Writer::new();
        w.put_u8(proto::SSH_MSG_DISCONNECT)
            .put_u32(reason)
            .put_string(desc.as_bytes())
            .put_string(b"");
        let p = w.into_bytes();

        let _ = self.send_packet(&p);
        self.close_shell();
        self.state = State::Closed;
        Ok(())
    }
}

pub fn announce_host_key(host: &HostKey) {
    println!(
        "[ssh] host key ssh-ed25519 fingerprint: {}",
        host.fingerprint()
    );
}
