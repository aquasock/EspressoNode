# Third-party notices

EspressoNode is distributed under the GNU General Public License, version 3 or
later. See `LICENSE`. This file preserves the notices of the components the
tree contains or links against, as those licences require.

## Upstream EspressoOS (MIT, preserved verbatim)

EspressoNode is a fork of EspressoOS, which is distributed under the MIT
License. MIT is compatible with the GPL, but its condition that the notice be
included in all copies and substantial portions survives, so it is reproduced
here in full for the upstream code still present in this tree.

```
MIT License

Copyright (c) 2026 Jorge Gaspar Beltre Rivera

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
```

Upstream: https://github.com/JorgeGBeltre/EspressoOS

## reticulum-rs-core (EPL-2.0 OR GPL-2.0-or-later)

The Reticulum packet, identity, destination and cryptographic primitives come
from `reticulum-rs-core`. It is dual-licensed, and this project elects the
`GPL-2.0-or-later` arm, which reaches the GPL-3.0 that this project uses through
the "or later" clause.

- Crate: https://crates.io/crates/reticulum-rs-core
- Source: https://github.com/FreeTAKTeam/LXMF-rs
- Licence texts: EPL-2.0 (https://www.eclipse.org/legal/epl-2.0/) and
  GPL-2.0-or-later (https://www.gnu.org/licenses/old-licenses/gpl-2.0.html)

Only the GPL arm is relied upon. No EPL-2.0 obligation is taken on.

## Cryptographic and support crates

The kernel links these through `reticulum-rs-core` and directly for SSH. Each
keeps its own licence in `Cargo.lock`; the set is `MIT OR Apache-2.0` throughout,
which is GPL-compatible:

`x25519-dalek`, `ed25519-dalek`, `curve25519-dalek`, `sha2`, `hkdf`, `hmac`,
`aes`, `cbc`, `chacha20`, `poly1305`, `aes-gcm`, `subtle`, `zeroize`,
`rand_core`, `hex`, `serde`, `serde_bytes`, `signature`, `digest`,
`crypto-common`, `block-buffer`, `block-padding`, `cipher`, `inout`, `typenum`,
`generic-array`, `cfg-if`.

## Espressif crates and ROM blobs

`esp-hal`, `esp-wifi`, `esp-alloc`, `esp-println`, `esp-backtrace` and the
vendored Wi-Fi/BLE blobs are distributed by Espressif under `MIT OR Apache-2.0`.
The blobs themselves are prebuilt binaries linked into the image and are not
modified by this project.

## smoltcp

The TCP/IP stack is `smoltcp`, dual-licensed `0BSD` / `MIT` / `Apache-2.0` at the
maintainer's option. `0BSD` and `MIT` are GPL-compatible.
