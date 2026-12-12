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

## Lumen typeface (SIL OFL 1.1)

The panel font in `kernel/src/drivers/font_lumen.rs` is a bitmap table derived
from the Lumen typeface, a 5x7 dot-matrix face by Ahmed Nader, published
through Podzi Font Studio. The table is a Modified Version in the sense the
OFL defines -- a change of format -- which the licence permits provided the
notice travels with it, as it does here.

Source: <https://fontstudio.podzi.app/fonts/lumen/>
File: `lumen-variable.ttf`, version 1.000
SHA-256: `91b8bc1327b7b0b060a520c0c6debcc14dd47227a2a160a28301f1829947dd4c`

The font binary itself is not vendored in this tree; only the derived table is.
The digest above is what a table can be checked against, and it is the same
build recorded by the TinyNode project this work descends from.

Copyright 2026 The Lumen Project Authors. This Font Software is licensed under
the SIL Open Font License, Version 1.1.

```
-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font creation
efforts of academic and linguistic communities, and to provide a free and
open framework in which fonts may be shared and improved in partnership
with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply to any
document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may include
source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software components as
distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to a
new environment.

"Author" refers to any designer, engineer, programmer, technical writer or
other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining a copy
of the Font Software, to use, study, copy, merge, embed, modify, redistribute,
and sell modified and unmodified copies of the Font Software, subject to the
following conditions:

1) Neither the Font Software nor any of its individual components, in
Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or in
the appropriate machine-readable metadata fields within text or binary
files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the corresponding
Copyright Holder. This restriction only applies to the primary font name as
presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any Modified
Version, except to acknowledge the contribution(s) of the Copyright
Holder(s) and the Author(s) or with their explicit written permission.

5) The Font Software, modified or unmodified, in part or in whole, must be
distributed entirely under this license, and must not be distributed under
any other license. The requirement for fonts to remain under this license
does not apply to any document created using the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS
OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF COPYRIGHT, PATENT,
TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE COPYRIGHT HOLDER BE LIABLE
FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, INCLUDING ANY GENERAL, SPECIAL,
INDIRECT, INCIDENTAL, OR CONSEQUENTIAL DAMAGES, WHETHER IN AN ACTION OF
CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF THE USE OR INABILITY TO USE
THE FONT SOFTWARE OR FROM OTHER DEALINGS IN THE FONT SOFTWARE.
```

Note that no Reserved Font Name is declared, so the derived table may keep the
name. OFL 1.1 and this project's GPL-3.0-or-later coexist rather than replace
one another: the font remains under the OFL while the code that renders it
remains under the GPL.
