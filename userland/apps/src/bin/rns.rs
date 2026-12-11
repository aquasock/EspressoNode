#![no_std]
#![no_main]

//! `rns` — estado del nodo Reticulum y disparo manual de un announce.
//!
//! Imprime `ident` y `dest` como dos campos separados y etiquetados. No es
//! cosmético: en el puerto del T-Watch se imprimió el hash de identidad bajo la
//! etiqueta `dest` y eso mandó un ciclo entero de diagnóstico a buscar un fallo
//! de announcement que no existía. El hash de destino es
//! `SHA256(SHA256(app.aspects)[:10] + identity_hash)[:16]`; el de identidad es
//! otro valor y nunca se sustituyen el uno por el otro.

use libc::{arg, close, open, print, println, read, write, O_RDONLY, O_WRONLY};

fn usage() {
    println!("usage: rns [-h]");
    println!("       rns announce          announce the node destination");
    println!("       rns lxmf-announce     announce the lxmf.delivery destination");
    println!("       rns reply <text>      message the last peer that wrote to us");
    println!("       rns                   show node, link and LXMF state");
    println!("       Write commands need root and a set clock.");
}

fn write_cmd(what: &[u8]) -> i32 {
    let fd = open("/proc/net/rns", O_WRONLY);
    if fd < 0 {
        println!("rns: cannot open /proc/net/rns for writing");
        return 1;
    }
    let n = write(fd as i32, what);
    close(fd as i32);
    // The kernel answers with the number of octets it accepted, which is what
    // was sent. Comparing against a literal once reported success as failure.
    if n as usize == what.len() {
        println!("rns: ok");
        0
    } else {
        println!("rns: refused (see /proc/net/rns last_error)");
        1
    }
}

#[no_mangle]
pub extern "C" fn main(argc: i32, argv: *const *const u8) -> i32 {
    if argc > 1 {
        let opt = unsafe { arg(argv, 1) };
        if opt == "-h" || opt == "--help" {
            usage();
            return 0;
        }
        if opt == "announce" {
            return write_cmd(b"announce");
        }
        if opt == "lxmf-announce" {
            return write_cmd(b"lxmf-announce");
        }
        if opt == "reply" {
            if argc < 3 {
                println!("rns: reply needs a message");
                usage();
                return 2;
            }
            let text = unsafe { arg(argv, 2) };
            let mut buf = [0u8; 256];
            let head = b"reply ";
            if head.len() + text.len() > buf.len() {
                println!("rns: message too long");
                return 2;
            }
            buf[..head.len()].copy_from_slice(head);
            buf[head.len()..head.len() + text.len()].copy_from_slice(text.as_bytes());
            return write_cmd(&buf[..head.len() + text.len()]);
        }
        {
            println!("rns: unknown argument '{}'", opt);
            usage();
            return 2;
        }
    } else {
        let fd = open("/proc/net/rns", O_RDONLY);
        if fd >= 0 {
            // The proc file grew with the link and LXMF counters; read it in
            // chunks so a larger report is not silently truncated.
            let mut out = [0u8; 2048];
            let mut len = 0usize;
            loop {
                if len >= out.len() { break; }
                let n = read(fd as i32, &mut out[len..]);
                if n <= 0 { break; }
                len += n as usize;
            }
            let buf = out;
            let n = len as isize;
            close(fd as i32);
            if n > 0 {
                if let Ok(s) = core::str::from_utf8(&buf[..n as usize]) {
                    print!("{}", s);
                    return 0;
                }
            }
        }
        println!("rns: /proc/net/rns unavailable (node not started)");
        return 1;
    }
}
