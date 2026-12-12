#![no_std]
#![no_main]

use libc::{arg, close, ioctl, open, print, println, read};

const O_RDONLY: u32 = 1;
const BLE_ADVERTISE: u32 = 0;
const BLE_SCAN_START: u32 = 1;
const BLE_SCAN_STOP: u32 = 2;
const BLE_SCAN_STATUS: u32 = 3;
const BLE_HCI_PENDING: u32 = 4;
const BLE_HCI_DRAIN: u32 = 5;
const BLE_SCAN_STEP: u32 = 6;
const BLE_CONNECT: u32 = 7;
const BLE_CONN_STATUS: u32 = 8;
const BLE_DISCONNECT: u32 = 9;
const BLE_SEEN: u32 = 10;
const BLE_CONNECT_INDEX: u32 = 11;
const BLE_WATCH: u32 = 12;
const BLE_WATCH_STOP: u32 = 13;
const BLE_ATT_STATUS: u32 = 14;
const BLE_KEY_READ: u32 = 15;
const BLE_PANEL_STATUS: u32 = 16;
const BLE_HCI_STATUS: u32 = 17;
const BLE_ADVERTISE_SYNC_DIAG: u32 = 0xD1A6; // DIAGNÓSTICO temporal (experimento de pila)

/// ble(1): `ble status` (lee `/dev/ble0`, D-3) o `ble advertise` (ioctl → anuncia como
/// 'EspressoOS'). Las acciones por ioctl, el estado por read.
#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc < 2 {
        println!("usage: ble status | advertise | scan | scanstop | scanstat");
        return 1;
    }
    let fd = open("/dev/ble0", O_RDONLY);
    if fd < 0 {
        println!("ble: cannot open /dev/ble0");
        return 1;
    }
    let fd = fd as i32;
    let r = match unsafe { arg(argv, 1) } {
        "status" => {
            let mut buf = [0u8; 128];
            let n = read(fd, &mut buf);
            if n > 0 {
                if let Ok(s) = core::str::from_utf8(&buf[..n as usize]) {
                    print!("{}", s);
                }
            }
            0
        }
        "advertise" => {
            // El ioctl ENCOLA (D-4); el net_task ejecuta las escrituras HCI. No bloquea.
            let rc = ioctl(fd, BLE_ADVERTISE, 0);
            if rc < 0 {
                println!("ble advertise: failed ({})", rc);
                1
            } else {
                println!("BLE: advertise requested (check with 'ble status')");
                0
            }
        }
        "advertise-sync" => {
            // DIAGNÓSTICO: fuerza el camino SÍNCRONO (el que colgaba) en la pila de este
            // proceso userland (16K) para medir el pico. QUITAR tras cerrar el experimento.
            let rc = ioctl(fd, BLE_ADVERTISE_SYNC_DIAG, 0);
            println!("ble advertise-sync: rc={}", rc);
            if rc < 0 {
                1
            } else {
                0
            }
        }
        "scan" => {
            let rc = ioctl(fd, BLE_SCAN_START, 0);
            if rc < 0 {
                println!("ble scan: failed ({})", rc);
                1
            } else {
                println!("BLE: scan requested (watch with 'ble scanstat')");
                0
            }
        }
        "scanstop" => {
            let rc = ioctl(fd, BLE_SCAN_STOP, 0);
            if rc < 0 {
                println!("ble scanstop: failed ({})", rc);
                1
            } else {
                println!("BLE: scan stop requested");
                0
            }
        }
        "scanstat" => {
            let rc = ioctl(fd, BLE_SCAN_STATUS, 0);
            if rc < 0 {
                println!("ble scanstat: failed ({})", rc);
                return 1;
            }
            let step = ioctl(fd, BLE_SCAN_STEP, 0);
            println!("scanning: {}", if step == 3 { "yes" } else { "no" });
            println!("advertising reports: {}", rc);
            0
        }
        "step" => {
            let rc = ioctl(fd, BLE_SCAN_STEP, 0);
            let name = match rc {
                0 => "idle", 1 => "wait scan-params ack", 2 => "wait scan-enable ack",
                3 => "scanning", 4 => "wait disable ack", _ => "?",
            };
            println!("scan step: {} ({})", rc, name);
            0
        }
        "connidx" => {
            if argc < 3 {
                println!("Usage: ble connidx N   (N = index in 'ble seen' list, 0-based)");
                return 1;
            }
            let s = unsafe { arg(argv, 2) };
            let idx: usize = match s.parse() {
                Ok(v) => v,
                Err(_) => { println!("ble: '{}' is not a number", s); return 1; }
            };
            let rc = ioctl(fd, BLE_CONNECT_INDEX, idx);
            if rc < 0 {
                println!("ble connidx: failed ({}), is the index in range?", rc);
                1
            } else {
                println!("BLE: connect requested for seen[{}]", idx);
                0
            }
        }
        "connect" => {
            if argc < 3 {
                println!("Usage: ble connect AA:BB:CC:DD:EE:FF");
                return 1;
            }
            let s = unsafe { arg(argv, 2) };
            let mut a = [0u8; 6];
            let mut n = 0usize;
            for part in s.split(|c| c == ':' || c == '-') {
                if n >= 6 { break; }
                match u8::from_str_radix(part, 16) {
                    Ok(b) => { a[n] = b; n += 1; }
                    Err(_) => { println!("ble: bad address '{}'", s); return 1; }
                }
            }
            if n != 6 {
                println!("ble: address needs six octets");
                return 1;
            }
            // Little-endian packing to match how the controller reports it.
            let mut packed: usize = 0;
            for i in 0..6 { packed |= (a[i] as usize) << (8 * i); }
            let rc = ioctl(fd, BLE_CONNECT, packed);
            if rc < 0 {
                println!("ble connect: failed ({})", rc);
                1
            } else {
                println!("BLE: connect requested");
                0
            }
        }
        "conn" => {
            let rc = ioctl(fd, BLE_CONN_STATUS, 0);
            let step = ioctl(fd, BLE_SCAN_STEP, 0);
            let label = match step {
                5 => "connecting", 6 => "connected", 3 => "scanning", _ => "idle",
            };
            if rc < 0 || rc == usize::MAX as isize {
                println!("link: none ({})", label);
            } else {
                println!("link: handle 0x{:04x} ({})", rc, label);
            }
            0
        }
        "disconnect" => {
            let rc = ioctl(fd, BLE_DISCONNECT, 0);
            if rc < 0 { println!("ble disconnect: failed ({})", rc); 1 }
            else { println!("BLE: disconnected"); 0 }
        }
        "watch" => {
            // Up to four bytes of pattern fit in the ioctl argument.
            let name = if argc >= 3 { unsafe { arg(argv, 2) } } else { "K06" };
            let b = name.as_bytes();
            if b.len() > 4 {
                println!("ble: watch name limited to 4 chars, got '{}'", name);
                return 1;
            }
            let mut packed: usize = 0;
            for (i, ch) in b.iter().enumerate() {
                packed |= (*ch as usize) << (8 * i);
            }
            let rc = ioctl(fd, BLE_WATCH, packed);
            if rc < 0 {
                println!("ble watch: failed ({})", rc);
                1
            } else {
                println!("BLE: watching for '{}'", name);
                0
            }
        }
        "unwatch" => {
            let rc = ioctl(fd, BLE_WATCH_STOP, 0);
            if rc < 0 { println!("ble unwatch: failed ({})", rc); 1 }
            else { println!("BLE: watch stopped"); 0 }
        }
        "att" => {
            ioctl(fd, BLE_ATT_STATUS, 0);
            0
        }
        "hci" => {
            ioctl(fd, BLE_HCI_STATUS, 0);
            0
        }
        "panel" => {
            ioctl(fd, BLE_PANEL_STATUS, 0);
            0
        }
        "keys" => {
            // Drain and print whatever has been decoded, then stop.
            let mut n = 0;
            let mut line = [0u8; 32];
            loop {
                let rc = ioctl(fd, BLE_KEY_READ, 0);
                if rc < 0 || rc == usize::MAX as isize { break; }
                let c = rc as u8;
                let shown = if c == b'\n' { '.' } else if c < 0x20 { '?' } else { c as char };
                if n < 32 { line[n] = shown as u8; n += 1; }
                if n >= 31 { break; }
            }
            if n == 0 {
                println!("(no keys queued)");
            } else {
                println!("keys: {}", core::str::from_utf8(&line[..n]).unwrap_or("?"));
            }
            0
        }
        "seen" => {
            ioctl(fd, BLE_SEEN, 0);
            0
        }
        "pending" => {
            let rc = ioctl(fd, BLE_HCI_PENDING, 0);
            println!("hci pending: {}", if rc > 0 { "yes" } else { "no" });
            0
        }
        "drain" => {
            let rc = ioctl(fd, BLE_HCI_DRAIN, 0);
            println!("drained {} packets", rc);
            0
        }
        _ => {
            println!("usage: ble status | advertise | scan | scanstop | scanstat | pending | drain");
            1
        }
    };
    close(fd);
    r
}
