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
    println!("       rns announce");
    println!("       Show the Reticulum node identity and destination hash.");
    println!("       'announce' rebuilds the announce packet (root only);");
    println!("       it is refused while the wall clock is unset.");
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
            let fd = open("/proc/net/rns", O_WRONLY);
            if fd < 0 {
                println!("rns: cannot open /proc/net/rns for writing");
                return 1;
            }
            // El kernel responde con el numero de bytes aceptados, que es lo
            // que se le envio. Comparar contra una constante aqui ya fallo una
            // vez: la peticion funciono y el comando dijo que no.
            let sent = b"announce";
            let n = write(fd as i32, sent);
            close(fd as i32);
            if n as usize == sent.len() {
                println!("rns: announce rebuilt");
                0
            } else {
                // Un rechazo aquí casi siempre es el reloj sin fijar o falta de
                // privilegio; el estado real está en /proc/net/rns.
                println!("rns: announce refused (see /proc/net/rns last_error)");
                1
            }
        } else {
            println!("rns: unknown argument '{}'", opt);
            usage();
            return 2;
        }
    } else {
        let fd = open("/proc/net/rns", O_RDONLY);
        if fd >= 0 {
            let mut buf = [0u8; 512];
            let n = read(fd as i32, &mut buf);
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
