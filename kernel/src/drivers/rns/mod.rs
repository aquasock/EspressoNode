//! Nodo Reticulum: identidad, destino y announce.
//!
//! Ciclo 1 = SOLO la capa de cable. Construye y valida su propio announce, pero
//! no lo transmite todavía: el transporte (tabla de anuncios, tabla de rutas,
//! interfaces) es el ciclo siguiente, y vive aquí porque el crate
//! `reticulum-rs-core` no lo trae — `reticulum-rs-transport` existe pero es
//! std+tokio+rusqlite y no puede enlazarse en este árbol.
//!
//! Lo que este módulo sí garantiza: que la identidad es persistente y que el
//! hash de destino que reporta es el que un `rnsd` ajeno reconocería. La
//! distinción entre `ident` y `dest` no es cosmética — en el T-Watch se
//! imprimió el hash de identidad bajo la etiqueta `dest` y costó un ciclo
//! entero de diagnóstico. Aquí son dos campos separados y nunca se sustituyen.
//!
//! Reloj: `reticulum-rs-core` es `no_std` y exige que la aplicación instale la
//! hora por `ratchets::set_time_override` ANTES de anunciar, y que la refresque
//! a medida que avanza. Sin eso `announce()` devuelve `TimeSourceUnavailable`
//! en lugar de usar una marca de tiempo cero, que corrompería el orden de
//! frescura. `PACKET_HOPS`/frescura se construyen sobre segundos unix.

pub mod allow;
pub mod link;
pub mod lxmf;
pub mod msgpack;
pub mod rnsh;
pub mod transport;

use core::sync::atomic::{AtomicU32, Ordering};

use alloc::format;
use alloc::string::String;
use alloc::vec::Vec;

use rns_core::destination::{DestinationName, SingleInputDestination};
use rns_core::identity::PrivateIdentity;
use rns_core::packet::Packet;
use rns_core::ratchets::set_time_override;

use esp_println::println;

use crate::arch::xtensa::sync::Mutex;
use crate::drivers::flash;
use crate::drivers::ssh::crypto_rng::HwRng;
use crate::prelude::*;

/// Nombre de aplicación y aspecto del destino. Reticulum prohíbe puntos en el
/// nombre de aplicación; los aspectos sí los llevan. Un cliente calcula el
/// hash de destino como
/// `SHA256(SHA256(app.aspects)[:10] + identity_hash)[:16]`, así que estas dos
/// cadenas son parte del contrato público del nodo y no deben cambiar a la
/// ligera: cambiarlas cambia la dirección del nodo.
pub const APP_NAME: &str = "espressonode";
pub const APP_ASPECTS: &str = "node";

/// Sector 3 de la partición NVS (0xB000). El sector 0 (0x9000) lo usa
/// `wifi_store` y el sector 1 (0xA000) `host_key_store`; esta partición no la
/// gestiona ESP-IDF porque esp-wifi no monta su NVS, así que es scratch del
/// proyecto y los offsets se reparten a mano. Añadir un cuarto usuario exige
/// comprobar esta lista primero.
const ID_OFFSET: u32 = layout::NVS_OFFSET + 0x2000; // 0x0000_B000
const ID_MAGIC: &[u8; 4] = b"ERNS";
const ID_VERSION: u8 = 1;
const ID_RECORD_LEN: usize = 128;
const ID_KEY_OFF: usize = 8;
const ID_KEY_LEN: usize = 64; // X25519 static secret + Ed25519 signing key
const ID_SUM_OFF: usize = ID_KEY_OFF + ID_KEY_LEN;

/// 2020-01-01T00:00:00Z. Por debajo de esto el reloj de pared no se ha fijado
/// y un announce sería válido en forma y falso en contenido. El mismo umbral
/// que usa `/bin/date` para decidir si puede imprimir una fecha.
const MIN_PLAUSIBLE_EPOCH_SECS: u64 = crate::drivers::clock::MIN_PLAUSIBLE_SECS;

/// Contadores de diagnóstico publicados en `/proc/net/rns`.
static ANNOUNCES_BUILT: AtomicU32 = AtomicU32::new(0);
static LAST_ANNOUNCE_SIZE: AtomicU32 = AtomicU32::new(0);

struct RnsStatus {
    ident_hex: String,
    dest_hex: String,
    last_announce_secs: u64,
    last_error: Option<String>,
    persisted: bool,
}

impl RnsStatus {
    const fn new() -> Self {
        Self {
            ident_hex: String::new(),
            dest_hex: String::new(),
            last_announce_secs: 0,
            last_error: None,
            persisted: false,
        }
    }
}

static STATUS: Mutex<RnsStatus> = Mutex::new(RnsStatus::new());

/// Clave privada de 64 bytes, cargada una vez en `init`. Se guarda aquí para
/// que `announce_packet` no dependa de un `Destination` vivo dentro de un
/// cerrojo: la firma se hace con la clave copiada y el cerrojo suelto.
static IDENTITY: Mutex<Option<[u8; ID_KEY_LEN]>> = Mutex::new(None);

fn checksum(key: &[u8; ID_KEY_LEN]) -> u32 {
    let mut sum: u32 = 0x9E37_79B9;
    for &b in key {
        sum = sum.rotate_left(5) ^ (b as u32);
    }
    sum
}

/// Lee la clave privada de 64 bytes desde flash. `None` si el registro no está
/// o no cuadra: una identidad corrupta es peor que una nueva, porque un nodo
/// con la clave a medias firma cosas que nadie puede verificar.
fn load_key() -> Option<[u8; ID_KEY_LEN]> {
    let mut rec = [0u8; ID_RECORD_LEN];
    flash::read(ID_OFFSET, &mut rec).ok()?;
    if &rec[0..4] != ID_MAGIC || rec[4] != ID_VERSION {
        return None;
    }
    let mut key = [0u8; ID_KEY_LEN];
    key.copy_from_slice(&rec[ID_KEY_OFF..ID_KEY_OFF + ID_KEY_LEN]);
    let stored = u32::from_le_bytes(rec[ID_SUM_OFF..ID_SUM_OFF + 4].try_into().ok()?);
    if stored != checksum(&key) {
        return None;
    }
    Some(key)
}

fn save_key(key: &[u8; ID_KEY_LEN]) -> KResult<()> {
    let mut rec = [0u8; ID_RECORD_LEN];
    rec[0..4].copy_from_slice(ID_MAGIC);
    rec[4] = ID_VERSION;
    rec[ID_KEY_OFF..ID_KEY_OFF + ID_KEY_LEN].copy_from_slice(key);
    let sum = checksum(key);
    rec[ID_SUM_OFF..ID_SUM_OFF + 4].copy_from_slice(&sum.to_le_bytes());
    flash::erase_sector(ID_OFFSET)?;
    flash::write(ID_OFFSET, &rec)?;
    Ok(())
}

/// RNG de hardware. `RNG` es una fuente de entropía sin estado de
/// configuración, así que un segundo handle no puede violar exclusividad; se
/// toma con `steal` porque `peripherals.RNG` ya lo consume `wifi`. Mismo
/// criterio que `arch::xtensa::timer` con `SYSTIMER`.
/// The node's 64-octet private key (X25519 static secret then Ed25519 signing
/// key), copied out so a caller can work with it without holding the lock. The
/// link layer needs the signing half to prove the destination identity.
pub(super) fn identity_key() -> Option<[u8; ID_KEY_LEN]> {
    *IDENTITY.lock()
}

pub(super) fn hw_rng() -> HwRng {
    let periph = unsafe { esp_hal::peripherals::RNG::steal() };
    HwRng::new(esp_hal::rng::Rng::new(periph))
}

/// Hora de pared en segundos unix, desde el reloj de arranque más el offset que
/// fija `settimeofday`. Se lee ANTES de tomar cualquier otro cerrojo.
fn wall_secs() -> u64 {
    let up_us = esp_hal::time::now().duration_since_epoch().to_micros();
    let _ = up_us;
    crate::drivers::clock::wall_secs()
}

/// Reinstala la hora en el crate. Debe llamarse en cada announce: el override
/// es un valor fijo, no una función, y dejarlo quieto congela la frescura de
/// los anuncios y la rotación de ratchets.
fn refresh_clock() -> u64 {
    let secs = wall_secs();
    set_time_override(secs as f64);
    secs
}

fn destination_name() -> DestinationName {
    DestinationName::new(APP_NAME, APP_ASPECTS)
}

fn hex16(bytes: &[u8; 16]) -> String {
    let mut s = String::with_capacity(32);
    for b in bytes {
        s.push_str(&format!("{:02x}", b));
    }
    s
}

/// `AddressHash` es de 16 bytes y `Copy`; se copia a un array para formatearlo
/// sin exponer el tipo del crate al resto del kernel.
fn address_bytes(h: &rns_core::hash::AddressHash) -> [u8; 16] {
    let mut out = [0u8; 16];
    out.copy_from_slice(h.as_slice());
    out
}

/// Arranca el nodo: carga o genera la identidad, publica los dos hashes y
/// construye el primer announce para validarlo. No transmite nada.
pub fn init() {
    // 1. Identidad: persistente si el registro cuadra, nueva si no.
    let (key, persisted) = match load_key() {
        Some(k) => {
            println!("[rns] identity loaded from flash");
            (k, true)
        }
        None => {
            let rng = hw_rng();
            let id = PrivateIdentity::new_from_rand(rng);
            let k = id.to_private_key_bytes();
            match save_key(&k) {
                Ok(()) => println!("[rns] identity generated and saved"),
                Err(e) => println!("[rns] identity generated but NOT saved: {:?}", e),
            }
            (k, false)
        }
    };

    let identity = match PrivateIdentity::from_private_key_bytes(&key) {
        Ok(i) => i,
        Err(e) => {
            println!("[rns] identity rejected by crate: {:?}", e);
            STATUS.lock().last_error = Some(format!("identity: {:?}", e));
            return;
        }
    };

    let dest = SingleInputDestination::new(identity, destination_name());
    let dest_hash = address_bytes(&dest.desc.address_hash);
    let ident_hash = address_bytes(&dest.desc.identity.address_hash);

    {
        let mut st = STATUS.lock();
        st.ident_hex = hex16(&ident_hash);
        st.dest_hex = hex16(&dest_hash);
        st.persisted = persisted;
    }

    *IDENTITY.lock() = Some(key);
    transport::set_own_destination(&dest_hash);
    lxmf::init();

    println!(
        "[rns] dest {} ident {}",
        hex16(&dest_hash),
        hex16(&ident_hash)
    );
    transport::log_addresses();

    // 2. Primer announce: se construye, se serializa y se re-parsea. Un paquete
    //    que no vuelve a entrar por `from_bytes` no lo aceptaría ningún par.
    //
    //    Pero antes, la hora. Si el reloj de pared no se ha fijado todavía, el
    //    announce llevaría una marca de tiempo cercana a 1970: es un paquete
    //    formalmente válido que ordena mal contra cualquier vecino y que un
    //    rnsd descarta por frescura. Se difiere en vez de emitirlo.
    let secs = wall_secs();
    if secs < MIN_PLAUSIBLE_EPOCH_SECS {
        println!(
            "[rns] clock unset ({} s since boot); announce deferred until time is set",
            secs
        );
        STATUS.lock().last_error = Some(String::from("clock unset"));
        return;
    }

    match announce_packet() {
        Ok(bytes) => println!("[rns] announce built, {} bytes", bytes.len()),
        Err(e) => {
            println!("[rns] announce failed: {:?}", e);
            STATUS.lock().last_error = Some(format!("announce: {:?}", e));
        }
    }
}

/// Construye el announce del nodo y lo valida por round-trip.
///
/// Devuelve los bytes en el formato de cable para que el transporte del ciclo
/// siguiente los ponga en la interfaz. Todo el trabajo criptográfico ocurre
/// fuera de cualquier cerrojo del kernel, salvo la escritura final del estado.
pub fn announce_packet() -> Result<Vec<u8>, rns_core::RnsError> {
    // La clave se copia y se suelta el cerrojo antes de firmar: ed25519 con
    // interrupciones enmascaradas durante milisegundos es justo lo que API-001
    // prohíbe si algo de dentro pudiera esperar.
    let key = {
        let g = IDENTITY.lock();
        match *g {
            Some(k) => k,
            None => match load_key() {
                Some(k) => k,
                None => return Err(rns_core::RnsError::InvalidArgument),
            },
        }
    };

    let secs = refresh_clock();

    // The guard belongs here, not only in `init`. `init` can afford a friendly
    // boot message, but any other caller -- the transport's periodic announce,
    // for one -- must be refused too, or an announce with a 1970 timestamp goes
    // out and a peer discards it on freshness grounds. This was found on
    // hardware: /proc/net/rns reported last_announce_secs 11 before the clock
    // had been set.
    if secs < MIN_PLAUSIBLE_EPOCH_SECS {
        return Err(rns_core::RnsError::TimeSourceUnavailable);
    }

    let identity = PrivateIdentity::from_private_key_bytes(&key)?;
    let mut dest = SingleInputDestination::new(identity, destination_name());

    let rng = hw_rng();
    let packet: Packet = dest.announce(rng, None)?;
    let bytes = packet.to_bytes()?;

    // Round-trip: el receptor hace exactamente esto y descarta lo que no entre.
    let parsed = Packet::from_bytes(&bytes)?;
    if parsed.destination != packet.destination {
        return Err(rns_core::RnsError::IncorrectHash);
    }

    let size = bytes.len() as u32;
    ANNOUNCES_BUILT.fetch_add(1, Ordering::Relaxed);
    LAST_ANNOUNCE_SIZE.store(size, Ordering::Relaxed);

    {
        let mut st = STATUS.lock();
        st.last_announce_secs = secs;
        st.last_error = None;
    }

    Ok(bytes)
}

/// Builds an announce for an arbitrary app name and aspects under this node's
/// identity. LXMF needs a second destination, `lxmf.delivery`, which shares the
/// identity but has its own address, and that address is what a client sends to.
pub fn announce_for(
    app_name: &str,
    aspects: &str,
    app_data: Option<&[u8]>,
) -> Result<Vec<u8>, rns_core::RnsError> {
    let key = {
        let g = IDENTITY.lock();
        match *g {
            Some(k) => k,
            None => return Err(rns_core::RnsError::InvalidArgument),
        }
    };

    let secs = refresh_clock();
    if secs < MIN_PLAUSIBLE_EPOCH_SECS {
        return Err(rns_core::RnsError::TimeSourceUnavailable);
    }

    let identity = PrivateIdentity::from_private_key_bytes(&key)?;
    let mut dest = SingleInputDestination::new(identity, DestinationName::new(app_name, aspects));
    let rng = hw_rng();
    let packet: Packet = dest.announce(rng, app_data)?;
    packet.to_bytes()
}

/// Address of a destination under this node's identity, for a given name.
pub fn address_for(app_name: &str, aspects: &str) -> Option<[u8; 16]> {
    address_with_name(DestinationName::new(app_name, aspects))
}

/// Address of a destination whose name hash is already known.
///
/// `DestinationName::new` hashes `"app.aspects"`, which is wrong for an
/// application that has no aspects: `rnsh` is built in RNS as
/// `Destination(..., "rnsh")` and hashes `"rnsh"` alone, so it needs a name
/// hash of its own rather than an empty aspect.
pub fn address_with_name(name: DestinationName) -> Option<[u8; 16]> {
    let key = { *IDENTITY.lock() };
    let key = key?;
    let identity = PrivateIdentity::from_private_key_bytes(&key).ok()?;
    let dest = SingleInputDestination::new(identity, name);
    Some(address_bytes(&dest.desc.address_hash))
}

/// Builds an announce for a destination whose name hash is already known.
pub fn announce_with_name(name: DestinationName) -> Result<Vec<u8>, rns_core::RnsError> {
    let key = {
        let g = IDENTITY.lock();
        match *g {
            Some(k) => k,
            None => return Err(rns_core::RnsError::InvalidArgument),
        }
    };

    let secs = refresh_clock();
    if secs < MIN_PLAUSIBLE_EPOCH_SECS {
        return Err(rns_core::RnsError::TimeSourceUnavailable);
    }

    let identity = PrivateIdentity::from_private_key_bytes(&key)?;
    let mut dest = SingleInputDestination::new(identity, name);
    let rng = hw_rng();
    let packet: Packet = dest.announce(rng, None)?;
    packet.to_bytes()
}

/// The announce for whichever of this node's destinations `dest` names.
///
/// A client that already holds the identity can ask for a path to a destination
/// it has not heard announced, and the answer has to be that destination's own
/// announce -- an announce for a different address does not satisfy the request.
pub fn announce_for_destination(dest: &[u8; 16]) -> Result<Vec<u8>, rns_core::RnsError> {
    if rnsh::is_our_destination(dest) {
        return announce_with_name(rnsh::destination_name());
    }
    if lxmf::is_our_delivery(dest) {
        return lxmf::announce_bytes().map_err(|_| rns_core::RnsError::InvalidArgument);
    }
    announce_packet()
}

/// This node's 16-octet identity hash, or `None` before `init`.
pub fn ident_hash() -> Option<[u8; 16]> {
    use rns_core::identity::HashIdentity;
    let key = { *IDENTITY.lock() }?;
    let identity = rns_core::identity::PrivateIdentity::from_private_key_bytes(&key).ok()?;
    Some(address_bytes(identity.address_hash()))
}

/// Wall-clock seconds, for callers outside this module.
pub fn wall_secs_pub() -> u64 {
    wall_secs()
}

/// Texto de `/proc/net/rns`. Informa lo observado y nada más: si el announce no
/// se ha construido todavía, la última marca de tiempo es 0 y lo dice.
pub fn render() -> String {
    let built = ANNOUNCES_BUILT.load(Ordering::Relaxed);
    let size = LAST_ANNOUNCE_SIZE.load(Ordering::Relaxed);
    let st = STATUS.lock();

    let ident = if st.ident_hex.is_empty() {
        "-"
    } else {
        st.ident_hex.as_str()
    };
    let dest = if st.dest_hex.is_empty() {
        "-"
    } else {
        st.dest_hex.as_str()
    };

    let mut out = format!(
        "app: {}.{}\nident: {}\ndest: {}\npersisted: {}\nannounces_built: {}\nlast_announce_secs: {}\nlast_announce_size: {}\n",
        APP_NAME,
        APP_ASPECTS,
        ident,
        dest,
        if st.persisted { "yes" } else { "no" },
        built,
        st.last_announce_secs,
        size,
    );

    let transport_err = transport::last_error();
    match (&st.last_error, transport_err) {
        (Some(e), _) => out.push_str(&format!("last_error: {}\n", e)),
        (None, Some(e)) => out.push_str(&format!("last_error: {}\n", e)),
        (None, None) => out.push_str("last_error: -\n"),
    }
    drop(st);

    out.push_str(&transport::render_stats());
    out.push_str(&allow::render());
    out.push_str(&link::render());
    out.push_str(&lxmf::render());
    out.push_str(&rnsh::render());
    out.push_str(&crate::drivers::clock::render());
    out.push_str(&crate::drivers::gps::render());
    out.push_str(&crate::drivers::ntp::render());
    out.push_str(&crate::drivers::sensors::render());
    out.push_str("paths:\n");
    out.push_str(&transport::render_paths());

    out
}

/// Hash de destino en hex, o cadena vacía si el nodo no arrancó. Lo consume el
/// comando de usuario `rns`.
pub fn dest_hex() -> String {
    STATUS.lock().dest_hex.clone()
}

/// Hash de identidad en hex, o cadena vacía.
pub fn ident_hex() -> String {
    STATUS.lock().ident_hex.clone()
}

/// `true` si hay identidad cargada.
pub fn is_up() -> bool {
    !STATUS.lock().dest_hex.is_empty()
}

/// Reconstruye el announce a petición de userland (`rns announce`, o `echo announce >
/// /proc/net/rns`), para que un operador que acaba de fijar la hora no tenga
/// que reiniciar. Se niega con `WouldBlock` mientras el reloj siga sin fijar,
/// que es la misma condición que difiere el announce de arranque.
///
/// The packet is queued through `transport::announce_now`, which is the only
/// function that both builds and queues it. This used to build it here and
/// return, so the command reported success and nothing was ever transmitted:
/// `announces_built` reached 18 against `announces_tx` 2 (core-log entry 81).
/// A build the identity or the clock refuses is an error to the caller rather
/// than a success with a printed excuse.
pub fn trigger_announce() -> KResult<()> {
    if wall_secs() < MIN_PLAUSIBLE_EPOCH_SECS {
        return Err(KError::WouldBlock);
    }
    match transport::announce_now() {
        Some(len) => {
            println!("[rns] announce queued, {} bytes", len);
            Ok(())
        }
        None => Err(KError::IoError),
    }
}
