#![no_std]
#![no_main]

use libc::{arg, close, open, print, println, read};

const O_RDONLY: u32 = 1;

fn field<'a>(text: &'a str, prefix: &str) -> &'a str {
    for line in text.split('\n') {
        if let Some(rest) = line.strip_prefix(prefix) {
            return rest.trim();
        }
    }
    ""
}

fn print_lo() {
    println!("lo: flags=73<UP,LOOPBACK,RUNNING>  mtu 65536");
    println!("        inet 127.0.0.1  netmask 255.0.0.0");
    println!("        loop  txqueuelen 1000  (Local Loopback)");
    println!("        RX packets 0  bytes 0 (0.0 B)");
    println!("        TX packets 0  bytes 0 (0.0 B)");
}

fn num(text: &str, prefix: &str) -> u32 {
    let v = field(text, prefix);
    if v == "-" || v.is_empty() {
        return 0;
    }
    v.parse::<u32>().unwrap_or(0)
}

fn human(bytes: u32) -> (u32, &'static str) {
    if bytes >= 1024 * 1024 {
        (bytes / (1024 * 1024), "MiB")
    } else if bytes >= 1024 {
        (bytes / 1024, "KiB")
    } else {
        (bytes, "B")
    }
}

/// Netmask derived from the prefix the stack actually holds, so this column
/// cannot disagree with the address beside it.
fn mask_octets(prefix: &str) -> [u8; 4] {
    let len = if prefix == "-" || prefix.is_empty() {
        0u32
    } else {
        prefix.parse::<u32>().unwrap_or(0).min(32)
    };
    let mask: u32 = if len == 0 {
        0
    } else {
        u32::MAX << (32 - len)
    };
    mask.to_be_bytes()
}

/// Parses a dotted quad; anything unparseable leaves the remaining octets 0.
fn parse_quad(s: &str) -> [u8; 4] {
    let mut out = [0u8; 4];
    let mut idx = 0usize;
    let mut val = 0u32;
    for b in s.bytes() {
        if b == b'.' {
            if idx < 4 {
                out[idx] = val as u8;
                idx += 1;
            }
            val = 0;
        } else if b >= b'0' && b <= b'9' {
            val = val * 10 + (b - b'0') as u32;
            if val > 255 {
                val = 255;
            }
        }
    }
    if idx < 4 {
        out[idx] = val as u8;
        idx += 1;
    }
    while idx < 4 {
        out[idx] = 0;
        idx += 1;
    }
    out
}

fn print_wlan0() {
    let fd = open("/dev/wlan0", O_RDONLY);
    if fd < 0 {
        println!("wlan0: device not present");
        return;
    }
    let mut buf = [0u8; 512];
    let mut total = 0usize;
    while total < buf.len() {
        let n = read(fd as i32, &mut buf[total..]);
        if n <= 0 { break; }
        total += n as usize;
    }
    close(fd as i32);

    let text = core::str::from_utf8(&buf[..total]).unwrap_or("");
    let state = field(text, "state:");
    let ssid = field(text, "ssid:");
    let ip = field(text, "ip:");

    if state == "Connected" {
        let prefix = field(text, "prefix:");
        let mask = mask_octets(prefix);
        let mac = field(text, "mac:");
        let oct = parse_quad(ip);
        let bcast = [
            oct[0] | !mask[0],
            oct[1] | !mask[1],
            oct[2] | !mask[2],
            oct[3] | !mask[3],
        ];
        let rx_packets = num(text, "rx_frames:");
        let rx_bytes = num(text, "rx_bytes:");
        let tx_packets = num(text, "tx_frames:");
        let tx_bytes = num(text, "tx_bytes:");
        let (rx_h, rx_u) = human(rx_bytes);
        let (tx_h, tx_u) = human(tx_bytes);

        println!("wlan0: flags=4163<UP,BROADCAST,RUNNING,MULTICAST>  mtu 1500");
        println!(
            "        inet {}  netmask {}.{}.{}.{}  broadcast {}.{}.{}.{}",
            ip, mask[0], mask[1], mask[2], mask[3], bcast[0], bcast[1], bcast[2], bcast[3]
        );
        println!(
            "        ether {}  txqueuelen 1000  (Wi-Fi 802.11 b/g/n, SSID: \"{}\")",
            mac, ssid
        );
        println!("        RX packets {}  bytes {} ({} {})", rx_packets, rx_bytes, rx_h, rx_u);
        println!("        TX packets {}  bytes {} ({} {})", tx_packets, tx_bytes, tx_h, tx_u);
    } else {
        println!("wlan0: flags=4098<BROADCAST,MULTICAST>  mtu 1500");
        let st = if state.is_empty() { "Down" } else { state };
        let ss = if ssid.is_empty() { "-" } else { ssid };
        println!("        status: {}  ssid: \"{}\"", st, ss);
        println!("        RX packets 0  bytes 0 (0.0 B)");
        println!("        TX packets 0  bytes 0 (0.0 B)");
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc >= 2 {
        let iface = unsafe { arg(argv, 1) };
        match iface {
            "lo" => {
                print_lo();
                0
            }
            "wlan0" => {
                print_wlan0();
                0
            }
            "-a" => {
                print_lo();
                println!("");
                print_wlan0();
                0
            }
            "help" | "--help" | "-h" => {
                println!("Usage: ifconfig [interface] [-a]");
                println!("Display network interface status and configuration.");
                0
            }
            other => {
                println!("ifconfig: interface '{}' not found", other);
                1
            }
        }
    } else {
        print_lo();
        println!("");
        print_wlan0();
        0
    }
}
