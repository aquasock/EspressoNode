#![allow(dead_code)]

use crate::arch::xtensa::sync::Mutex;
use crate::prelude::*;
use core::sync::atomic::{AtomicBool, Ordering};
use esp_wifi::ble::controller::BleConnector;

static ADVERTISING: Mutex<bool> = Mutex::new(false);
static CONNECTOR: Mutex<Option<BleConnector<'static>>> = Mutex::new(None);

/// Set once `init` has stored the connector. Kept apart from `CONNECTOR`
/// because the connector is taken out of its mutex for every HCI exchange, so
/// "is it there right now" flickers while "was the controller brought up" does
/// not. Read by the status heartbeat (`drivers::statusled`, bit 2).
static ENABLED: AtomicBool = AtomicBool::new(false);

/// D-4: petición de advertise ENCOLADA desde el ioctl. El `net_task` la consume con
/// `poll_advertise()` en su service loop — así el ioctl del llamador (p.ej. `/bin/ble`) NO
/// bloquea, y las escrituras HCI se hacen en el contexto del net_task, que es donde el
/// runtime de esp-wifi está activo. (Si aún así `conn.write` bloqueara, tumbaría el
/// net_task = wifi/SSH — por eso la matriz R5 exige verificar coexistencia, no solo `Ok`.)
static ADVERTISE_REQUESTED: AtomicBool = AtomicBool::new(false);

/// Pending scan request: 0 none, 1 start, 2 stop. Deferred to the net task for
/// the same reason advertising is -- the HCI writes need the esp-wifi runtime
/// live, and doing them in the caller's context hangs the board.
static SCAN_REQUEST: core::sync::atomic::AtomicU8 = core::sync::atomic::AtomicU8::new(0);

/// A pending connect, carrying the six address bytes. Stored rather than passed
/// through the queue because the queue's items are commands, not addresses.
static CONNECT_REQUEST: [core::sync::atomic::AtomicU8; 6] = [
    core::sync::atomic::AtomicU8::new(0), core::sync::atomic::AtomicU8::new(0),
    core::sync::atomic::AtomicU8::new(0), core::sync::atomic::AtomicU8::new(0),
    core::sync::atomic::AtomicU8::new(0), core::sync::atomic::AtomicU8::new(0),
];
static CONNECT_PENDING: AtomicBool = AtomicBool::new(false);
static DISCONNECT_PENDING: AtomicBool = AtomicBool::new(false);

pub fn init(
    bt_periph: esp_hal::peripherals::BT,
    init_ref: &'static esp_wifi::EspWifiController<'static>,
) {
    let conn = BleConnector::new(init_ref, bt_periph);
    crate::arch::xtensa::interrupts::critical_section(|| {
        *CONNECTOR.lock() = Some(conn);
    });
    ENABLED.store(true, Ordering::Release);
}

/// Whether the BLE controller has been brought up. Not whether a peer is
/// connected: that is `ble_hci::handle`.
pub fn is_enabled() -> bool {
    ENABLED.load(Ordering::Acquire)
}

pub fn start_advertising() {
    if *ADVERTISING.lock() {
        return;
    }

    // Saca el conector del Mutex para escribir los comandos HCI SIN interrupciones
    // desactivadas. El Mutex las apaga toda su vida; las escrituras al controlador BLE de
    // esp-wifi necesitan interrupciones/timer para completar, así que hacerlas BAJO el lock
    // cuelga la placa (lección D-12: ningún I/O bajo lock — el mismo error que el VFS ya
    // corrigió). Se saca (lock breve), se escribe desbloqueado, y se devuelve.
    let mut conn = match CONNECTOR.lock().take() {
        Some(c) => c,
        None => {
            esp_println::println!("[ble] ERROR: BLE controller not initialized");
            return;
        }
    };

    use embedded_io::Write;

    let params: [u8; 19] = [
        0x01, 0x06, 0x20, 0x0f, 0x00, 0x08, 0x00, 0x08, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00,
        0x00, 0x00, 0x07, 0x00,
    ];
    let _ = conn.write(&params);

    let mut data: [u8; 36] = [0; 36];
    data[0] = 0x01;
    data[1] = 0x08;
    data[2] = 0x20;
    data[3] = 32;
    data[4] = 14;

    data[5] = 2;
    data[6] = 0x01;
    data[7] = 0x06;

    data[8] = 11;
    data[9] = 0x09;
    let name = b"EspressoOS";
    data[10..20].copy_from_slice(name);

    let _ = conn.write(&data);

    let enable: [u8; 5] = [0x01, 0x0a, 0x20, 0x01, 0x01];
    let _ = conn.write(&enable);

    // Devuelve el conector al Mutex y marca el estado (locks breves, sin I/O bajo ellos).
    *CONNECTOR.lock() = Some(conn);
    *ADVERTISING.lock() = true;
    esp_println::println!("[ble] BLE advertising started as 'EspressoOS'");
}

/// Takes the connector out of its mutex for an operation that needs it with no
/// lock held.
///
/// The mutex here masks interrupts, and HCI traffic needs them to complete, so
/// anything talking to the controller must do it on a connector it owns for the
/// duration. `put_connector` must be called to return it; the BLE stack is
/// unusable while it is out.
pub fn take_connector() -> Option<BleConnector<'static>> {
    CONNECTOR.lock().take()
}

pub fn put_connector(c: BleConnector<'static>) {
    *CONNECTOR.lock() = Some(c);
}

pub fn is_advertising() -> bool {
    *ADVERTISING.lock()
}

/// Encola una petición de advertise (NO bloquea al llamador). La procesa el net_task.
pub fn request_advertise() {
    ADVERTISE_REQUESTED.store(true, Ordering::Release);
}

/// Llamado por el `net_task` en cada iteración de su service loop: si hay una petición de
/// advertise pendiente, la ejecuta. Las escrituras HCI (`start_advertising`) ocurren AQUÍ,
/// en el contexto del net_task donde el runtime de esp-wifi está activo.
pub fn poll_advertise() {
    if ADVERTISE_REQUESTED.swap(false, Ordering::AcqRel) {
        start_advertising();
    }
    match SCAN_REQUEST.swap(0, Ordering::AcqRel) {
        1 => match crate::drivers::ble_hci::start_scan() {
            Ok(()) => esp_println::println!("[ble] scanning started"),
            Err(e) => esp_println::println!("[ble] scan start failed: {:?}", e),
        },
        2 => match crate::drivers::ble_hci::stop_scan() {
            Ok(()) => esp_println::println!("[ble] scanning stopped"),
            Err(e) => esp_println::println!("[ble] scan stop failed: {:?}", e),
        },
        _ => {}
    }

    if CONNECT_PENDING.swap(false, Ordering::AcqRel) {
        let mut a = [0u8; 6];
        for i in 0..6 {
            a[i] = CONNECT_REQUEST[i].load(Ordering::Acquire);
        }
        match crate::drivers::ble_hci::connect(a) {
            Ok(()) => esp_println::println!(
                "[ble] connecting to {:02X}:{:02X}:{:02X}:{:02X}:{:02X}:{:02X}",
                a[5], a[4], a[3], a[2], a[1], a[0]
            ),
            Err(e) => esp_println::println!("[ble] connect failed: {:?}", e),
        }
    }

    if DISCONNECT_PENDING.swap(false, Ordering::AcqRel) {
        match crate::drivers::ble_hci::disconnect() {
            Ok(()) => esp_println::println!("[ble] disconnected"),
            Err(e) => esp_println::println!("[ble] disconnect failed: {:?}", e),
        }
    }
}

/// Asks the net task to begin or end a scan. Non-blocking, like `request_advertise`.
pub fn request_scan(start: bool) {
    SCAN_REQUEST.store(if start { 1 } else { 2 }, Ordering::Release);
}

// ---- /dev/ble0: estado por read (D-3), advertise por ioctl (SP2 R5). ----

pub const BLE_ADVERTISE: u32 = 0;
pub const BLE_SCAN_START: u32 = 1;
pub const BLE_SCAN_STOP: u32 = 2;
pub const BLE_SCAN_STATUS: u32 = 3;
pub const BLE_HCI_PENDING: u32 = 4;
pub const BLE_HCI_DRAIN: u32 = 5;
pub const BLE_SCAN_STEP: u32 = 6;
pub const BLE_CONNECT: u32 = 7;
pub const BLE_CONN_STATUS: u32 = 8;
pub const BLE_DISCONNECT: u32 = 9;
pub const BLE_SEEN: u32 = 10;
pub const BLE_CONNECT_INDEX: u32 = 11;
pub const BLE_WATCH: u32 = 12;
pub const BLE_WATCH_STOP: u32 = 13;
pub const BLE_ATT_STATUS: u32 = 14;
pub const BLE_KEY_READ: u32 = 15;
pub const BLE_PANEL_STATUS: u32 = 16;
/// Prints the HCI-level counters: ACL split, disconnect reasons, encryption.
pub const BLE_HCI_STATUS: u32 = 17;
/// DIAGNÓSTICO temporal (experimento de hipótesis de pila). Solo existe bajo la
/// feature `diag-ble-sync`; el build por defecto NO lo compila (0xD1A6 cae en
/// InvalidArgument). QUITAR el código tras cerrar el experimento.
#[cfg(feature = "diag-ble-sync")]
pub const BLE_ADVERTISE_SYNC_DIAG: u32 = 0xD1A6;

struct BleDevice;

impl crate::vfs::devfs::Device for BleDevice {
    fn read(&self, off: u64, buf: &mut [u8]) -> KResult<usize> {
        let s = if is_advertising() {
            "state: advertising as 'EspressoOS'\n"
        } else {
            "state: inactive\n"
        };
        let bytes = s.as_bytes();
        let start = off as usize;
        if start >= bytes.len() {
            return Ok(0);
        }
        let n = core::cmp::min(bytes.len() - start, buf.len());
        buf[..n].copy_from_slice(&bytes[start..start + n]);
        Ok(n)
    }
    fn write(&self, _off: u64, _buf: &[u8]) -> KResult<usize> {
        Err(KError::NotSupported)
    }
    fn ioctl(&self, cmd: u32, arg: usize) -> KResult<usize> {
        match cmd {
            BLE_ADVERTISE => {
                // D-4: ENCOLA (no bloquea al llamador); el net_task ejecuta las escrituras
                // HCI en su contexto (poll_advertise). Ya NO llama a start_advertising
                // síncrono, que colgaba el board (I/O bloqueante fuera del runtime).
                request_advertise();
                Ok(0)
            }
            BLE_SCAN_START => {
                request_scan(true);
                Ok(0)
            }
            BLE_SCAN_STOP => {
                request_scan(false);
                Ok(0)
            }
            // Report count only. An earlier version packed the scanning flag into
            // bit 31, which is the sign bit of the usize a userland ioctl returns
            // on this 32-bit target, so a scanning device reported a negative
            // value and the tool printed a failure. Scanning state has its own
            // ioctl (`BLE_SCAN_STEP`) and does not need to ride along here.
            BLE_SCAN_STATUS => Ok(crate::drivers::ble_hci::report_count() as usize),
            BLE_HCI_PENDING => Ok(crate::drivers::ble_hci::hci_data_pending() as usize),
            BLE_HCI_DRAIN => Ok(crate::drivers::ble_hci::drain_all()),
            BLE_SCAN_STEP => Ok(crate::drivers::ble_hci::step_number()),
            BLE_ATT_STATUS => {
                esp_println::print!("{}", crate::drivers::att::render());
                Ok(0)
            }
            BLE_PANEL_STATUS => {
                esp_println::print!("{}", crate::drivers::panelterm::render());
                Ok(0)
            }
            BLE_HCI_STATUS => {
                esp_println::print!("{}", crate::drivers::ble_hci::render());
                Ok(0)
            }
            BLE_KEY_READ => {
                // Next decoded character, or usize::MAX when the queue is empty.
                Ok(crate::drivers::att::read_char().map(|c| c as usize).unwrap_or(usize::MAX))
            }
            BLE_WATCH => {
                // The name rides in the ioctl argument as bytes, low first. Four
                // bytes fit, which is enough for a substring like "K06"; a longer
                // pattern has to go through the text channel.
                if arg == 0 {
                    crate::drivers::ble_hci::watch_start("K06")?;
                } else {
                    let mut buf = [0u8; 4];
                    let mut n = 0usize;
                    for i in 0..4 {
                        let b = ((arg >> (8 * i)) & 0xFF) as u8;
                        if b == 0 {
                            break;
                        }
                        buf[i] = b;
                        n += 1;
                    }
                    let name = core::str::from_utf8(&buf[..n]).unwrap_or("K06");
                    crate::drivers::ble_hci::watch_start(name)?;
                }
                Ok(0)
            }
            BLE_WATCH_STOP => {
                crate::drivers::ble_hci::watch_stop()?;
                Ok(0)
            }
            BLE_SEEN => {
                // Rendered to the console rather than returned through ioctl:
                // it is a list, and the ioctl ABI returns one word.
                esp_println::print!("{}", crate::drivers::ble_hci::render_seen());
                Ok(0)
            }
            BLE_CONNECT_INDEX => {
                // Index into the seen list, not a packed address: six bytes do
                // not fit the usize an ioctl returns on a 32-bit target.
                let a = match crate::drivers::ble_hci::seen_addr(arg) {
                    Some(a) => a,
                    None => return Err(KError::InvalidArgument),
                };
                for i in 0..6 {
                    CONNECT_REQUEST[i].store(a[i], Ordering::Release);
                }
                CONNECT_PENDING.store(true, Ordering::Release);
                Ok(0)
            }
            BLE_CONN_STATUS => Ok(crate::drivers::ble_hci::handle().map(|h| h as usize).unwrap_or(usize::MAX)),
            BLE_DISCONNECT => {
                DISCONNECT_PENDING.store(true, Ordering::Release);
                Ok(0)
            }

            #[cfg(feature = "diag-ble-sync")]
            BLE_ADVERTISE_SYNC_DIAG => {
                // DIAGNÓSTICO (hipótesis: desbordamiento de la pila de userland por los
                // frames C de NimBLE encima del syscall). Corre start_advertising SÍNCRONO
                // en la pila del LLAMADOR (/bin/ble, 16K) — el camino que colgaba. El pico
                // de pila se mide con stacks_report (escanea la pintura 0xDEADBEEF, que no
                // se restaura al retornar los frames). Si a 16K cuelga y a 32K sobrevive
                // con used>16K → mecanismo probado. QUITAR tras cerrar el experimento.
                esp_println::println!("[diag] BEFORE (baseline, pila del llamador):");
                esp_println::println!("{}", crate::scheduler::stacks_report());
                *ADVERTISING.lock() = false; // fuerza el camino profundo aunque ya anuncie
                esp_println::println!("[diag] llamando start_advertising SINCRONO...");
                start_advertising();
                esp_println::println!("[diag] SOBREVIVIO. AFTER (pico):");
                esp_println::println!("{}", crate::scheduler::stacks_report());
                Ok(0)
            }
            _ => Err(KError::InvalidArgument),
        }
    }
}

pub fn devfs_device() -> Arc<dyn crate::vfs::devfs::Device> {
    Arc::new(BleDevice)
}
