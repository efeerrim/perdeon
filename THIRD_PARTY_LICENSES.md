# Third-Party Licenses & Notices

Perdeon itself is under **GPL-3.0-or-later** (see [`LICENSE`](LICENSE)). The parts listed here belong to other authors and stay under their own licenses.

This notice covers all **444** direct and transitive Rust crate dependencies resolved by `cargo metadata --format-version 1 --all-features --locked` across Linux, Windows, and macOS (including optional `gui`, `tray`, `notify`, and `wayland` features), as well as all embedded default fonts bundled in GUI builds via `epaint_default_fonts`.

## Standalone video tools

The portable archives, AppImages, Windows installer and macOS app use separate [FFmpeg](https://ffmpeg.org/)
9.1 programs (`ffmpeg`, `ffprobe`, `ffplay`), copyright the FFmpeg developers, under LGPL-2.1-or-later.
The player also uses [SDL](https://www.libsdl.org/license.php) 2.32.10 under the zlib license.
Perdeon runs these tools as processes. Its executable does not link to their libraries.

The `media` directory (`Contents/Resources/media` on macOS) contains `NOTICE.txt`, `FFmpeg-LGPL.txt`
and `SDL2-LICENSE.txt`. The same [release](https://github.com/efeerrim/perdeon/releases) provides
`media-source.tar.gz` with both unchanged source archives and the script to rebuild the tools, including
their static libraries. You may modify, rebuild, replace and debug the tools under their licenses.
The DEB, RPM and Arch recipes rely on distribution packages whose versions and build options can differ.

## 1. Embedded Fonts (GUI Builds via `epaint_default_fonts`)

GUI builds (`--features gui`, enabled by default) embed four open-source fonts from `epaint_default_fonts`. Headless builds (`--no-default-features`) do not embed these fonts.

### 1.1 Hack (`Hack-Regular.ttf` — MIT / Bitstream Vera License)

```text
The work in the Hack project is Copyright 2018 Source Foundry Authors and licensed under the MIT License

The work in the DejaVu project was committed to the public domain.

Bitstream Vera Sans Mono Copyright 2003 Bitstream Inc. and licensed under the Bitstream Vera License with Reserved Font Names "Bitstream" and "Vera"
MIT License

Copyright (c) 2018 Source Foundry Authors

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
BITSTREAM VERA LICENSE

Copyright (c) 2003 by Bitstream, Inc. All Rights Reserved. Bitstream Vera is a trademark of Bitstream, Inc.

Permission is hereby granted, free of charge, to any person obtaining a copy of the fonts accompanying this license ("Fonts") and associated documentation files (the "Font Software"), to reproduce and distribute the Font Software, including without limitation the rights to use, copy, merge, publish, distribute, and/or sell copies of the Font Software, and to permit persons to whom the Font Software is furnished to do so, subject to the following conditions:

The above copyright and trademark notices and this permission notice shall be included in all copies of one or more of the Font Software typefaces.

The Font Software may be modified, altered, or added to, and in particular the designs of glyphs or characters in the Fonts may be modified and additional glyphs or characters may be added to the Fonts, only if the fonts are renamed to names not containing either the words "Bitstream" or the word "Vera".

This License becomes null and void to the extent applicable to Fonts or Font Software that has been modified and is distributed under the "Bitstream Vera" names.

The Font Software may be sold as part of a larger software package but no copy of one or more of the Font Software typefaces may be sold by itself.

THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL BITSTREAM OR THE GNOME FOUNDATION BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM OTHER DEALINGS IN THE FONT SOFTWARE.

Except as contained in this notice, the names of Gnome, the Gnome Foundation, and Bitstream Inc., shall not be used in advertising or otherwise to promote the sale, use or other dealings in this Font Software without prior written authorization from the Gnome Foundation or Bitstream Inc., respectively. For further information, contact: fonts at gnome dot org.
```

### 1.2 Ubuntu Light (`Ubuntu-Light.ttf` — Ubuntu Font License 1.0)

```text
-------------------------------
UBUNTU FONT LICENCE Version 1.0
-------------------------------

PREAMBLE
This licence allows the licensed fonts to be used, studied, modified and
redistributed freely. The fonts, including any derivative works, can be
bundled, embedded, and redistributed provided the terms of this licence
are met. The fonts and derivatives, however, cannot be released under
any other licence. The requirement for fonts to remain under this
licence does not require any document created using the fonts or their
derivatives to be published under this licence, as long as the primary
purpose of the document is not to be a vehicle for the distribution of
the fonts.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this licence and clearly marked as such. This may
include source files, build scripts and documentation.

"Original Version" refers to the collection of Font Software components
as received under this licence.

"Modified Version" refers to any derivative made by adding to, deleting,
or substituting -- in part or in whole -- any of the components of the
Original Version, by changing formats or by porting the Font Software to
a new environment.

"Copyright Holder(s)" refers to all individuals and companies who have a
copyright ownership of the Font Software.

"Substantially Changed" refers to Modified Versions which can be easily
identified as dissimilar to the Font Software by users of the Font
Software comparing the Original Version with the Modified Version.

To "Propagate" a work means to do anything with it that, without
permission, would make you directly or secondarily liable for
infringement under applicable copyright law, except executing it on a
computer or modifying a private copy. Propagation includes copying,
distribution (with or without modification and with or without charging
a redistribution fee), making available to the public, and in some
countries other activities as well.

PERMISSION & CONDITIONS
This licence does not grant any rights under trademark law and all such
rights are reserved.

Permission is hereby granted, free of charge, to any person obtaining a
copy of the Font Software, to propagate the Font Software, subject to
the below conditions:

1) Each copy of the Font Software must contain the above copyright
notice and this licence. These can be included either as stand-alone
text files, human-readable headers or in the appropriate machine-
readable metadata fields within text or binary files as long as those
fields can be easily viewed by the user.

2) The font name complies with the following:
(a) The Original Version must retain its name, unmodified.
(b) Modified Versions which are Substantially Changed must be renamed to
avoid use of the name of the Original Version or similar names entirely.
(c) Modified Versions which are not Substantially Changed must be
renamed to both (i) retain the name of the Original Version and (ii) add
additional naming elements to distinguish the Modified Version from the
Original Version. The name of such Modified Versions must be the name of
the Original Version, with "derivative X" where X represents the name of
the new work, appended to that name.

3) The name(s) of the Copyright Holder(s) and any contributor to the
Font Software shall not be used to promote, endorse or advertise any
Modified Version, except (i) as required by this licence, (ii) to
acknowledge the contribution(s) of the Copyright Holder(s) or (iii) with
their explicit written permission.

4) The Font Software, modified or unmodified, in part or in whole, must
be distributed entirely under this licence, and must not be distributed
under any other licence. The requirement for fonts to remain under this
licence does not affect any document created using the Font Software,
except any version of the Font Software extracted from a document
created using the Font Software may only be distributed under this
licence.

TERMINATION
This licence becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM OTHER
DEALINGS IN THE FONT SOFTWARE.
```

### 1.3 Noto Emoji (`NotoEmoji-Regular.ttf` — SIL Open Font License 1.1)

```text
This Font Software is licensed under the SIL Open Font License,
Version 1.1.

This license is copied below, and is also available with a FAQ at:
http://scripts.sil.org/OFL

-----------------------------------------------------------
SIL OPEN FONT LICENSE Version 1.1 - 26 February 2007
-----------------------------------------------------------

PREAMBLE
The goals of the Open Font License (OFL) are to stimulate worldwide
development of collaborative font projects, to support the font
creation efforts of academic and linguistic communities, and to
provide a free and open framework in which fonts may be shared and
improved in partnership with others.

The OFL allows the licensed fonts to be used, studied, modified and
redistributed freely as long as they are not sold by themselves. The
fonts, including any derivative works, can be bundled, embedded,
redistributed and/or sold with any software provided that any reserved
names are not used by derivative works. The fonts and derivatives,
however, cannot be released under any other type of license. The
requirement for fonts to remain under this license does not apply to
any document created using the fonts or their derivatives.

DEFINITIONS
"Font Software" refers to the set of files released by the Copyright
Holder(s) under this license and clearly marked as such. This may
include source files, build scripts and documentation.

"Reserved Font Name" refers to any names specified as such after the
copyright statement(s).

"Original Version" refers to the collection of Font Software
components as distributed by the Copyright Holder(s).

"Modified Version" refers to any derivative made by adding to,
deleting, or substituting -- in part or in whole -- any of the
components of the Original Version, by changing formats or by porting
the Font Software to a new environment.

"Author" refers to any designer, engineer, programmer, technical
writer or other person who contributed to the Font Software.

PERMISSION & CONDITIONS
Permission is hereby granted, free of charge, to any person obtaining
a copy of the Font Software, to use, study, copy, merge, embed,
modify, redistribute, and sell modified and unmodified copies of the
Font Software, subject to the following conditions:

1) Neither the Font Software nor any of its individual components, in
Original or Modified Versions, may be sold by itself.

2) Original or Modified Versions of the Font Software may be bundled,
redistributed and/or sold with any software, provided that each copy
contains the above copyright notice and this license. These can be
included either as stand-alone text files, human-readable headers or
in the appropriate machine-readable metadata fields within text or
binary files as long as those fields can be easily viewed by the user.

3) No Modified Version of the Font Software may use the Reserved Font
Name(s) unless explicit written permission is granted by the
corresponding Copyright Holder. This restriction only applies to the
primary font name as presented to the users.

4) The name(s) of the Copyright Holder(s) or the Author(s) of the Font
Software shall not be used to promote, endorse or advertise any
Modified Version, except to acknowledge the contribution(s) of the
Copyright Holder(s) and the Author(s) or with their explicit written
permission.

5) The Font Software, modified or unmodified, in part or in whole,
must be distributed entirely under this license, and must not be
distributed under any other license. The requirement for fonts to
remain under this license does not apply to any document created using
the Font Software.

TERMINATION
This license becomes null and void if any of the above conditions are
not met.

DISCLAIMER
THE FONT SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO ANY WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT
OF COPYRIGHT, PATENT, TRADEMARK, OR OTHER RIGHT. IN NO EVENT SHALL THE
COPYRIGHT HOLDER BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY,
INCLUDING ANY GENERAL, SPECIAL, INDIRECT, INCIDENTAL, OR CONSEQUENTIAL
DAMAGES, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
FROM, OUT OF THE USE OR INABILITY TO USE THE FONT SOFTWARE OR FROM
OTHER DEALINGS IN THE FONT SOFTWARE.
```

### 1.4 Emoji Icon Font (`emoji-icon-font.ttf` — MIT License)

```text
MIT License

Copyright (c) 2014 John Slegers

Permission is hereby granted, free of charge, to any person obtaining a copy of this software and associated documentation files (the "Software"), to deal in the Software without restriction, including without limitation the rights to use, copy, modify, merge, publish, distribute, sublicense, and/or sell copies of the Software, and to permit persons to whom the Software is furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE SOFTWARE.
```

## 2. Rust Crate Dependencies (444 crates)

| Crate | Version | SPDX License | Repository / Homepage |
|---|---|---|---|
| `ab_glyph` | `0.2.33` | `Apache-2.0` | https://github.com/alexheretic/ab-glyph |
| `ab_glyph_rasterizer` | `0.1.10` | `Apache-2.0` | https://github.com/alexheretic/ab-glyph |
| `adler2` | `2.0.1` | `0BSD OR MIT OR Apache-2.0` | https://github.com/oyvindln/adler2 |
| `ahash` | `0.8.17` | `MIT OR Apache-2.0` | https://github.com/tkaitchuck/ahash |
| `aho-corasick` | `1.1.5` | `Unlicense OR MIT` | https://github.com/BurntSushi/aho-corasick |
| `android-activity` | `0.6.2` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/android-activity |
| `android_system_properties` | `0.1.7` | `MIT OR Apache-2.0` | https://github.com/nical/android_system_properties |
| `anstream` | `1.0.1` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle` | `1.0.15` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle-parse` | `1.0.1` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle-query` | `1.1.6` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anstyle-wincon` | `3.0.12` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `anyhow` | `1.0.105` | `MIT OR Apache-2.0` | https://github.com/dtolnay/anyhow |
| `arboard` | `3.7.0` | `MIT OR Apache-2.0` | https://github.com/1Password/arboard |
| `arc-swap` | `1.9.5` | `MIT OR Apache-2.0` | https://github.com/vorner/arc-swap |
| `arrayvec` | `0.7.9` | `MIT OR Apache-2.0` | https://github.com/bluss/arrayvec |
| `as-raw-xcb-connection` | `1.0.1` | `MIT OR Apache-2.0` | https://github.com/psychon/as-raw-xcb-connection |
| `ash` | `0.38.0+1.3.281` | `MIT OR Apache-2.0` | https://github.com/ash-rs/ash |
| `ashpd` | `0.11.1` | `MIT` | https://github.com/bilelmoussaoui/ashpd |
| `async-broadcast` | `0.7.2` | `MIT OR Apache-2.0` | https://github.com/smol-rs/async-broadcast |
| `async-channel` | `2.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-channel |
| `async-executor` | `1.14.1` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-executor |
| `async-fs` | `2.2.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-fs |
| `async-io` | `2.6.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-io |
| `async-lock` | `3.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-lock |
| `async-net` | `2.0.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-net |
| `async-process` | `2.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-process |
| `async-recursion` | `1.2.0` | `MIT OR Apache-2.0` | https://github.com/dcchut/async-recursion |
| `async-signal` | `0.2.14` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-signal |
| `async-task` | `4.8.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/async-task |
| `async-trait` | `0.1.92` | `MIT OR Apache-2.0` | https://github.com/dtolnay/async-trait |
| `atomic-waker` | `1.1.2` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/atomic-waker |
| `autocfg` | `1.5.2` | `Apache-2.0 OR MIT` | https://github.com/cuviper/autocfg |
| `bit-set` | `0.8.0` | `Apache-2.0 OR MIT` | https://github.com/contain-rs/bit-set |
| `bit-vec` | `0.8.0` | `Apache-2.0 OR MIT` | https://github.com/contain-rs/bit-vec |
| `bitflags` | `1.3.2` | `MIT/Apache-2.0` | https://github.com/bitflags/bitflags |
| `bitflags` | `2.13.2` | `MIT OR Apache-2.0` | https://github.com/bitflags/bitflags |
| `block` | `0.1.6` | `MIT` | http://github.com/SSheldon/rust-block |
| `block-buffer` | `0.10.4` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `block2` | `0.5.1` | `MIT` | https://github.com/madsmtm/objc2 |
| `block2` | `0.6.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `blocking` | `1.7.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/blocking |
| `bumpalo` | `3.20.4` | `MIT OR Apache-2.0` | https://github.com/fitzgen/bumpalo |
| `bytemuck` | `1.25.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/Lokathor/bytemuck |
| `bytemuck_derive` | `1.12.1` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/Lokathor/bytemuck |
| `byteorder-lite` | `0.1.0` | `Unlicense OR MIT` | https://github.com/image-rs/byteorder-lite |
| `bytes` | `1.12.2` | `MIT` | https://github.com/tokio-rs/bytes |
| `calloop` | `0.13.0` | `MIT` | https://github.com/Smithay/calloop |
| `calloop` | `0.14.5` | `MIT` | https://github.com/Smithay/calloop |
| `calloop-wayland-source` | `0.3.0` | `MIT` | https://github.com/smithay/calloop-wayland-source |
| `calloop-wayland-source` | `0.4.2` | `MIT` | https://github.com/smithay/calloop-wayland-source |
| `cc` | `1.15.0` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cc-rs |
| `cfg-if` | `1.0.5` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cfg-if |
| `cfg_aliases` | `0.1.1` | `MIT` | https://github.com/katharostech/cfg_aliases |
| `cfg_aliases` | `0.2.2` | `MIT` | https://github.com/katharostech/cfg_aliases |
| `cgl` | `0.3.2` | `MIT / Apache-2.0` | https://github.com/servo/cgl-rs |
| `clap` | `4.6.10` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `clap_builder` | `4.6.10` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `clap_derive` | `4.6.9` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `clap_lex` | `1.1.2` | `MIT OR Apache-2.0` | https://github.com/clap-rs/clap |
| `clipboard-win` | `5.5.0` | `BSL-1.0` | https://github.com/DoumanAsh/clipboard-win |
| `codespan-reporting` | `0.11.1` | `Apache-2.0` | https://github.com/brendanzab/codespan |
| `colorchoice` | `1.0.6` | `MIT OR Apache-2.0` | https://github.com/rust-cli/anstyle.git |
| `concurrent-queue` | `2.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/concurrent-queue |
| `core-foundation` | `0.9.4` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core-foundation-sys` | `0.8.7` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core-graphics` | `0.23.2` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `core-graphics-types` | `0.1.3` | `MIT OR Apache-2.0` | https://github.com/servo/core-foundation-rs |
| `cpufeatures` | `0.2.17` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/utils |
| `crc32fast` | `1.5.6` | `MIT OR Apache-2.0` | https://github.com/srijs/rust-crc32fast |
| `crossbeam-queue` | `0.3.14` | `MIT OR Apache-2.0` | https://github.com/crossbeam-rs/crossbeam |
| `crossbeam-utils` | `0.8.23` | `MIT OR Apache-2.0` | https://github.com/crossbeam-rs/crossbeam |
| `crypto-common` | `0.1.7` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `cursor-icon` | `1.2.0` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/rust-windowing/cursor-icon |
| `deranged` | `0.5.9` | `MIT OR Apache-2.0` | https://github.com/jhpratt/deranged |
| `digest` | `0.10.7` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/traits |
| `dispatch` | `0.2.0` | `MIT` | http://github.com/SSheldon/rust-dispatch |
| `dispatch2` | `0.3.1` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `displaydoc` | `0.2.7` | `MIT OR Apache-2.0` | https://github.com/yaahc/displaydoc |
| `dlib` | `0.5.3` | `MIT` | https://github.com/elinorbgr/dlib |
| `document-features` | `0.2.12` | `MIT OR Apache-2.0` | https://github.com/slint-ui/document-features |
| `downcast-rs` | `1.2.1` | `MIT/Apache-2.0` | https://github.com/marcianx/downcast-rs |
| `dpi` | `0.1.2` | `Apache-2.0 AND MIT` | https://github.com/rust-windowing/winit |
| `ecolor` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui |
| `eframe` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui/tree/master/crates/eframe |
| `egui` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui |
| `egui-wgpu` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui/tree/master/crates/egui-wgpu |
| `egui-winit` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui/tree/master/crates/egui-winit |
| `egui_glow` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui/tree/master/crates/egui_glow |
| `emath` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui/tree/master/crates/emath |
| `endi` | `1.1.1` | `MIT` | https://github.com/zeenix/endi |
| `enumflags2` | `0.7.12` | `MIT OR Apache-2.0` | https://github.com/meithecatte/enumflags2 |
| `enumflags2_derive` | `0.7.12` | `MIT OR Apache-2.0` | https://github.com/meithecatte/enumflags2 |
| `epaint` | `0.30.0` | `MIT OR Apache-2.0` | https://github.com/emilk/egui/tree/master/crates/epaint |
| `epaint_default_fonts` | `0.30.0` | `(MIT OR Apache-2.0) AND OFL-1.1 AND LicenseRef-UFL-1.0` | https://github.com/emilk/egui/tree/master/crates/epaint_default_fonts |
| `equivalent` | `1.0.3` | `Apache-2.0 OR MIT` | https://github.com/indexmap-rs/equivalent |
| `errno` | `0.3.15` | `MIT OR Apache-2.0` | https://github.com/lambda-fairy/rust-errno |
| `error-code` | `3.4.0` | `BSL-1.0` | https://github.com/DoumanAsh/error-code |
| `event-listener` | `5.4.2` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/event-listener |
| `event-listener-strategy` | `0.5.4` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/event-listener-strategy |
| `fastrand` | `2.5.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/fastrand |
| `fdeflate` | `0.3.7` | `MIT OR Apache-2.0` | https://github.com/image-rs/fdeflate |
| `find-msvc-tools` | `0.1.18` | `MIT OR Apache-2.0` | https://github.com/rust-lang/cc-rs |
| `flate2` | `1.1.11` | `MIT OR Apache-2.0` | https://github.com/rust-lang/flate2-rs |
| `foldhash` | `0.1.5` | `Zlib` | https://github.com/orlp/foldhash |
| `foreign-types` | `0.5.0` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `foreign-types-macros` | `0.2.4` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `foreign-types-shared` | `0.3.1` | `MIT/Apache-2.0` | https://github.com/sfackler/foreign-types |
| `form_urlencoded` | `1.2.3` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url |
| `fs4` | `0.12.0` | `MIT OR Apache-2.0` | https://github.com/al8n/fs4-rs |
| `futures-channel` | `0.3.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-core` | `0.3.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-io` | `0.3.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-lite` | `2.7.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/futures-lite |
| `futures-macro` | `0.3.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-task` | `0.3.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `futures-util` | `0.3.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/futures-rs |
| `generic-array` | `0.14.7` | `MIT` | https://github.com/fizyk20/generic-array.git |
| `gethostname` | `1.1.0` | `Apache-2.0` | https://codeberg.org/swsnr/gethostname.rs.git |
| `getrandom` | `0.3.4` | `MIT OR Apache-2.0` | https://github.com/rust-random/getrandom |
| `getrandom` | `0.4.4` | `MIT OR Apache-2.0` | https://github.com/rust-random/getrandom |
| `gl_generator` | `0.14.0` | `Apache-2.0` | https://github.com/brendanzab/gl-rs/ |
| `glow` | `0.14.2` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/grovesNL/glow |
| `glow` | `0.16.0` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/grovesNL/glow |
| `glutin` | `0.32.3` | `Apache-2.0` | https://github.com/rust-windowing/glutin |
| `glutin-winit` | `0.5.0` | `MIT` | https://github.com/rust-windowing/glutin |
| `glutin_egl_sys` | `0.7.1` | `Apache-2.0` | https://github.com/rust-windowing/glutin |
| `glutin_glx_sys` | `0.6.1` | `Apache-2.0` | https://github.com/rust-windowing/glutin |
| `glutin_wgl_sys` | `0.6.1` | `Apache-2.0` | https://github.com/rust-windowing/glutin |
| `gpu-alloc` | `0.6.2` | `MIT OR Apache-2.0` | https://github.com/zakarumych/gpu-alloc |
| `gpu-alloc-types` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/zakarumych/gpu-alloc |
| `gpu-allocator` | `0.27.0` | `MIT OR Apache-2.0` | https://github.com/Traverse-Research/gpu-allocator |
| `gpu-descriptor` | `0.3.2` | `MIT OR Apache-2.0` | https://github.com/zakarumych/gpu-descriptor |
| `gpu-descriptor-types` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/zakarumych/gpu-descriptor |
| `hashbrown` | `0.15.5` | `MIT OR Apache-2.0` | https://github.com/rust-lang/hashbrown |
| `hashbrown` | `0.17.2` | `MIT OR Apache-2.0` | https://github.com/rust-lang/hashbrown |
| `heck` | `0.5.0` | `MIT OR Apache-2.0` | https://github.com/withoutboats/heck |
| `hermit-abi` | `0.5.3` | `MIT OR Apache-2.0` | https://github.com/hermit-os/hermit-rs |
| `hex` | `0.4.3` | `MIT OR Apache-2.0` | https://github.com/KokaKiwi/rust-hex |
| `hexf-parse` | `0.2.1` | `CC0-1.0` | https://github.com/lifthrasiir/hexf |
| `icu_collections` | `2.4.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_locale_core` | `2.4.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_normalizer` | `2.4.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_normalizer_data` | `2.4.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_properties` | `2.4.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_properties_data` | `2.4.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `icu_provider` | `2.4.0` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `idna` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url/ |
| `idna_adapter` | `1.2.2` | `Apache-2.0 OR MIT` | https://github.com/hsivonen/idna_adapter |
| `image` | `0.25.10` | `MIT OR Apache-2.0` | https://github.com/image-rs/image |
| `indexmap` | `2.15.0` | `Apache-2.0 OR MIT` | https://github.com/indexmap-rs/indexmap |
| `is_terminal_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | https://github.com/polyfill-rs/is_terminal_polyfill |
| `itoa` | `1.0.19` | `MIT OR Apache-2.0` | https://github.com/dtolnay/itoa |
| `jni` | `0.22.5` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-rs |
| `jni-macros` | `0.22.5` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-rs |
| `jni-sys` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-sys |
| `jni-sys` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-sys |
| `jni-sys-macros` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/jni-rs/jni-sys |
| `jobserver` | `0.1.36` | `MIT OR Apache-2.0` | https://github.com/rust-lang/jobserver-rs |
| `js-sys` | `0.3.107` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/js-sys |
| `khronos-egl` | `6.0.0` | `MIT/Apache-2.0` | https://github.com/timothee-haudebourg/khronos-egl |
| `khronos_api` | `3.1.0` | `Apache-2.0` | https://github.com/brendanzab/gl-rs/ |
| `ksni` | `0.3.9` | `Unlicense` | https://github.com/iovxw/ksni |
| `lazy_static` | `1.5.1` | `MIT OR Apache-2.0` | https://github.com/rust-lang-nursery/lazy-static.rs |
| `libc` | `0.2.192` | `MIT OR Apache-2.0` | https://github.com/rust-lang/libc |
| `libloading` | `0.8.9` | `ISC` | https://github.com/nagisa/rust_libloading/ |
| `libredox` | `0.1.25` | `MIT` | https://gitlab.redox-os.org/redox-os/libredox.git |
| `linux-raw-sys` | `0.12.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/sunfishcode/linux-raw-sys |
| `linux-raw-sys` | `0.4.15` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/sunfishcode/linux-raw-sys |
| `litemap` | `0.8.3` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `litrs` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/LukasKalbertodt/litrs |
| `lock_api` | `0.4.14` | `MIT OR Apache-2.0` | https://github.com/Amanieu/parking_lot |
| `log` | `0.4.35` | `MIT OR Apache-2.0` | https://github.com/rust-lang/log |
| `mac-notification-sys` | `0.6.16` | `MIT/Apache-2.0` | https://github.com/h4llow3En/mac-notification-sys |
| `malloc_buf` | `0.0.6` | `MIT` | https://github.com/SSheldon/malloc_buf |
| `matchers` | `0.2.0` | `MIT` | https://github.com/hawkw/matchers |
| `memchr` | `2.8.4` | `Unlicense OR MIT` | https://github.com/BurntSushi/memchr |
| `memmap2` | `0.9.12` | `MIT OR Apache-2.0` | https://github.com/RazrFalcon/memmap2-rs |
| `memoffset` | `0.9.1` | `MIT` | https://github.com/Gilnaa/memoffset |
| `metal` | `0.29.0` | `MIT OR Apache-2.0` | https://github.com/gfx-rs/metal-rs |
| `minisign-verify` | `0.3.2` | `MIT` | https://github.com/jedisct1/rust-minisign-verify |
| `miniz_oxide` | `0.8.9` | `MIT OR Zlib OR Apache-2.0` | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `miniz_oxide` | `0.9.1` | `MIT OR Zlib OR Apache-2.0` | https://github.com/Frommi/miniz_oxide/tree/master/miniz_oxide |
| `mio` | `1.2.6` | `MIT` | https://github.com/tokio-rs/mio |
| `moxcms` | `0.8.2` | `BSD-3-Clause OR Apache-2.0` | https://github.com/awxkee/moxcms.git |
| `naga` | `23.1.0` | `MIT OR Apache-2.0` | https://github.com/gfx-rs/wgpu/tree/trunk/naga |
| `ndk` | `0.9.0` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/ndk |
| `ndk-context` | `0.1.1` | `MIT OR Apache-2.0` | https://github.com/rust-windowing/android-ndk-rs |
| `ndk-sys` | `0.5.0+25.2.9519653` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/ndk |
| `ndk-sys` | `0.6.0+11769913` | `MIT OR Apache-2.0` | https://github.com/rust-mobile/ndk |
| `nohash-hasher` | `0.2.0` | `Apache-2.0 OR MIT` | https://github.com/paritytech/nohash-hasher |
| `notify-rust` | `4.19.1` | `MIT OR Apache-2.0` | https://github.com/hoodie/notify-rust |
| `nu-ansi-term` | `0.50.3` | `MIT` | https://github.com/nushell/nu-ansi-term |
| `num-conv` | `0.2.2` | `MIT OR Apache-2.0` | https://github.com/jhpratt/num-conv |
| `num-traits` | `0.2.19` | `MIT OR Apache-2.0` | https://github.com/rust-num/num-traits |
| `num_enum` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | https://github.com/illicitonion/num_enum |
| `num_enum_derive` | `0.7.6` | `BSD-3-Clause OR MIT OR Apache-2.0` | https://github.com/illicitonion/num_enum |
| `objc` | `0.2.7` | `MIT` | http://github.com/SSheldon/rust-objc |
| `objc-sys` | `0.3.5` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2` | `0.5.3` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2` | `0.6.5` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-app-kit` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-app-kit` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-cloud-kit` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-contacts` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-data` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-foundation` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-graphics` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-image` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-core-location` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-encode` | `4.1.0` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-foundation` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-foundation` | `0.3.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-io-surface` | `0.3.2` | `Zlib OR Apache-2.0 OR MIT` | https://github.com/madsmtm/objc2 |
| `objc2-link-presentation` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-metal` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-quartz-core` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-symbols` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-ui-kit` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-uniform-type-identifiers` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `objc2-user-notifications` | `0.2.2` | `MIT` | https://github.com/madsmtm/objc2 |
| `once_cell` | `1.21.4` | `MIT OR Apache-2.0` | https://github.com/matklad/once_cell |
| `once_cell_polyfill` | `1.70.2` | `MIT OR Apache-2.0` | https://github.com/polyfill-rs/once_cell_polyfill |
| `orbclient` | `0.3.55` | `MIT` | https://gitlab.redox-os.org/redox-os/orbclient |
| `ordered-stream` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/z-galaxy/ordered-stream |
| `owned_ttf_parser` | `0.25.3` | `Apache-2.0` | https://github.com/alexheretic/owned-ttf-parser |
| `parking` | `2.2.1` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/parking |
| `parking_lot` | `0.12.5` | `MIT OR Apache-2.0` | https://github.com/Amanieu/parking_lot |
| `parking_lot_core` | `0.9.12` | `MIT OR Apache-2.0` | https://github.com/Amanieu/parking_lot |
| `paste` | `1.0.15` | `MIT OR Apache-2.0` | https://github.com/dtolnay/paste |
| `pastey` | `0.2.3` | `MIT OR Apache-2.0` | https://github.com/as1100k/pastey |
| `percent-encoding` | `2.3.2` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url/ |
| `pin-project` | `1.2.0` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/pin-project |
| `pin-project-internal` | `1.2.0` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/pin-project |
| `pin-project-lite` | `0.2.19` | `Apache-2.0 OR MIT` | https://github.com/taiki-e/pin-project-lite |
| `piper` | `0.2.5` | `MIT OR Apache-2.0` | https://github.com/smol-rs/piper |
| `pkg-config` | `0.3.34` | `MIT OR Apache-2.0` | https://github.com/rust-lang/pkg-config-rs |
| `plain` | `0.2.3` | `MIT/Apache-2.0` | https://github.com/randomites/plain |
| `png` | `0.18.1` | `MIT OR Apache-2.0` | https://github.com/image-rs/image-png |
| `polling` | `3.12.0` | `Apache-2.0 OR MIT` | https://github.com/smol-rs/polling |
| `pollster` | `0.4.0` | `Apache-2.0/MIT` | https://github.com/zesterer/pollster |
| `potential_utf` | `0.1.6` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `powerfmt` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/jhpratt/powerfmt |
| `ppv-lite86` | `0.2.21` | `MIT OR Apache-2.0` | https://github.com/cryptocorrosion/cryptocorrosion |
| `presser` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/EmbarkStudios/presser |
| `proc-macro-crate` | `3.5.0` | `MIT OR Apache-2.0` | https://github.com/bkchr/proc-macro-crate |
| `proc-macro2` | `1.0.107` | `MIT OR Apache-2.0` | https://github.com/dtolnay/proc-macro2 |
| `profiling` | `1.0.18` | `MIT OR Apache-2.0` | https://github.com/aclysma/profiling |
| `pxfm` | `0.2.3` | `BSD-3-Clause OR Apache-2.0` | https://github.com/awxkee/pxfm |
| `quick-xml` | `0.41.0` | `MIT` | https://github.com/tafia/quick-xml |
| `quote` | `1.0.47` | `MIT OR Apache-2.0` | https://github.com/dtolnay/quote |
| `r-efi` | `5.3.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | https://github.com/r-efi/r-efi |
| `r-efi` | `7.2.0` | `MIT OR Apache-2.0 OR LGPL-2.1-or-later` | https://github.com/r-efi/r-efi |
| `rand` | `0.9.5` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand_chacha` | `0.9.0` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `rand_core` | `0.9.5` | `MIT OR Apache-2.0` | https://github.com/rust-random/rand |
| `range-alloc` | `0.1.5` | `MIT OR Apache-2.0` | https://github.com/gfx-rs/range-alloc |
| `raw-window-handle` | `0.6.2` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/rust-windowing/raw-window-handle |
| `redox_syscall` | `0.4.1` | `MIT` | https://gitlab.redox-os.org/redox-os/syscall |
| `redox_syscall` | `0.5.18` | `MIT` | https://gitlab.redox-os.org/redox-os/syscall |
| `redox_syscall` | `0.9.5` | `MIT` | https://gitlab.redox-os.org/redox-os/kernel |
| `regex-automata` | `0.4.19` | `MIT OR Apache-2.0` | https://github.com/rust-lang/regex |
| `regex-syntax` | `0.8.12` | `MIT OR Apache-2.0` | https://github.com/rust-lang/regex |
| `renderdoc-sys` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/ebkalderon/renderdoc-rs |
| `rfd` | `0.15.4` | `MIT` | https://github.com/PolyMeilex/rfd |
| `rustc-hash` | `1.1.0` | `Apache-2.0/MIT` | https://github.com/rust-lang-nursery/rustc-hash |
| `rustc-hash` | `2.1.5` | `Apache-2.0 OR MIT` | https://github.com/rust-lang/rustc-hash |
| `rustc_version` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/djc/rustc-version-rs |
| `rustix` | `0.38.44` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/rustix |
| `rustix` | `1.1.7` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/rustix |
| `rustversion` | `1.0.23` | `MIT OR Apache-2.0` | https://github.com/dtolnay/rustversion |
| `scoped-tls` | `1.0.1` | `MIT/Apache-2.0` | https://github.com/alexcrichton/scoped-tls |
| `scopeguard` | `1.2.0` | `MIT OR Apache-2.0` | https://github.com/bluss/scopeguard |
| `semver` | `1.0.28` | `MIT OR Apache-2.0` | https://github.com/dtolnay/semver |
| `serde` | `1.0.230` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde |
| `serde_core` | `1.0.230` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde |
| `serde_derive` | `1.0.230` | `MIT OR Apache-2.0` | https://github.com/serde-rs/serde |
| `serde_json` | `1.0.157` | `MIT OR Apache-2.0` | https://github.com/serde-rs/json |
| `serde_repr` | `0.1.21` | `MIT OR Apache-2.0` | https://github.com/dtolnay/serde-repr |
| `serde_spanned` | `0.6.9` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `sha2` | `0.10.9` | `MIT OR Apache-2.0` | https://github.com/RustCrypto/hashes |
| `sharded-slab` | `0.1.7` | `MIT` | https://github.com/hawkw/sharded-slab |
| `shlex` | `2.0.1` | `MIT OR Apache-2.0` | https://github.com/comex/rust-shlex |
| `signal-hook-registry` | `1.4.9` | `MIT OR Apache-2.0` | https://github.com/vorner/signal-hook |
| `simd-adler32` | `0.3.10` | `MIT` | https://github.com/mcountryman/simd-adler32 |
| `simd_cesu8` | `1.2.1` | `Apache-2.0 OR MIT` | https://github.com/seancroach/simd_cesu8 |
| `simdutf8` | `0.1.5` | `MIT OR Apache-2.0` | https://github.com/rusticstuff/simdutf8 |
| `slab` | `0.4.12` | `MIT` | https://github.com/tokio-rs/slab |
| `slotmap` | `1.1.1` | `Zlib` | https://github.com/orlp/slotmap |
| `smallvec` | `1.16.7` | `MIT OR Apache-2.0` | https://github.com/smallvec/smallvec |
| `smithay-client-toolkit` | `0.19.2` | `MIT` | https://github.com/smithay/client-toolkit |
| `smithay-client-toolkit` | `0.20.0` | `MIT` | https://github.com/smithay/client-toolkit |
| `smithay-clipboard` | `0.7.3` | `MIT` | https://github.com/smithay/smithay-clipboard |
| `smol_str` | `0.2.2` | `MIT OR Apache-2.0` | https://github.com/rust-analyzer/smol_str |
| `socket2` | `0.6.7` | `MIT OR Apache-2.0` | https://github.com/rust-lang/socket2 |
| `spirv` | `0.3.0+sdk-1.3.268.0` | `Apache-2.0` | https://github.com/gfx-rs/rspirv |
| `stable_deref_trait` | `1.2.1` | `MIT OR Apache-2.0` | https://github.com/storyyeller/stable_deref_trait |
| `static_assertions` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/nvzqz/static-assertions-rs |
| `strsim` | `0.11.1` | `MIT` | https://github.com/rapidfuzz/strsim-rs |
| `syn` | `2.0.119` | `MIT OR Apache-2.0` | https://github.com/dtolnay/syn |
| `syn` | `3.0.10` | `MIT OR Apache-2.0` | https://github.com/dtolnay/syn |
| `synstructure` | `0.14.0` | `MIT` | https://github.com/mystor/synstructure |
| `tauri-winrt-notification` | `0.8.1` | `MIT OR Apache-2.0` | https://github.com/tauri-apps/winrt-notification |
| `tempfile` | `3.27.0` | `MIT OR Apache-2.0` | https://github.com/Stebalien/tempfile |
| `termcolor` | `1.4.1` | `Unlicense OR MIT` | https://github.com/BurntSushi/termcolor |
| `terminal_size` | `0.4.4` | `MIT OR Apache-2.0` | https://github.com/eminence/terminal-size |
| `thiserror` | `1.0.69` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thiserror` | `2.0.23` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thiserror-impl` | `1.0.69` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thiserror-impl` | `2.0.23` | `MIT OR Apache-2.0` | https://github.com/dtolnay/thiserror |
| `thread_local` | `1.1.10` | `MIT OR Apache-2.0` | https://github.com/Amanieu/thread_local-rs |
| `time` | `0.3.55` | `MIT OR Apache-2.0` | https://github.com/time-rs/time |
| `time-core` | `0.1.9` | `MIT OR Apache-2.0` | https://github.com/time-rs/time |
| `tinystr` | `0.8.5` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `tokio` | `1.55.0` | `MIT` | https://github.com/tokio-rs/tokio |
| `tokio-macros` | `2.7.2` | `MIT` | https://github.com/tokio-rs/tokio |
| `toml` | `0.8.23` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_datetime` | `0.6.11` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_datetime` | `1.1.3+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_edit` | `0.22.27` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_edit` | `0.25.22+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_parser` | `1.1.7+spec-1.1.0` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `toml_write` | `0.1.2` | `MIT OR Apache-2.0` | https://github.com/toml-rs/toml |
| `tracing` | `0.1.45` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-attributes` | `0.1.32` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-core` | `0.1.37` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-log` | `0.2.0` | `MIT` | https://github.com/tokio-rs/tracing |
| `tracing-subscriber` | `0.3.24` | `MIT` | https://github.com/tokio-rs/tracing |
| `ttf-parser` | `0.25.1` | `MIT OR Apache-2.0` | https://github.com/harfbuzz/ttf-parser |
| `type-map` | `0.5.1` | `MIT/Apache-2.0` | https://github.com/kardeiz/type-map |
| `typenum` | `1.20.1` | `MIT OR Apache-2.0` | https://github.com/paholg/typenum |
| `uds_windows` | `1.2.1` | `MIT` | https://github.com/haraldh/rust_uds_windows |
| `unicode-ident` | `1.0.27` | `(MIT OR Apache-2.0) AND Unicode-3.0` | https://github.com/dtolnay/unicode-ident |
| `unicode-segmentation` | `1.14.0` | `MIT OR Apache-2.0` | https://github.com/unicode-rs/unicode-segmentation |
| `unicode-width` | `0.1.14` | `MIT OR Apache-2.0` | https://github.com/unicode-rs/unicode-width |
| `unicode-xid` | `0.2.6` | `MIT OR Apache-2.0` | https://github.com/unicode-rs/unicode-xid |
| `url` | `2.5.9` | `MIT OR Apache-2.0` | https://github.com/servo/rust-url |
| `urlencoding` | `2.1.3` | `MIT` | https://github.com/kornelski/rust_urlencoding |
| `utf8_iter` | `1.1.0` | `Apache-2.0 OR MIT` | https://github.com/hsivonen/utf8_iter |
| `utf8parse` | `0.2.2` | `Apache-2.0 OR MIT` | https://github.com/alacritty/vte |
| `utf_types` | `1.0.0` | `Apache-2.0 OR MIT` | https://github.com/hsivonen/utf_types |
| `uuid` | `1.30.0` | `Apache-2.0 OR MIT` | https://github.com/uuid-rs/uuid |
| `valuable` | `0.1.1` | `MIT` | https://github.com/tokio-rs/valuable |
| `version_check` | `0.9.5` | `MIT/Apache-2.0` | https://github.com/SergioBenitez/version_check |
| `wasi` | `0.11.1+wasi-snapshot-preview1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/wasi |
| `wasip2` | `1.0.4+wasi-0.2.12` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/wasi-rs |
| `wasm-bindgen` | `0.2.130` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen |
| `wasm-bindgen-futures` | `0.4.80` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/futures |
| `wasm-bindgen-macro` | `0.2.130` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/macro |
| `wasm-bindgen-macro-support` | `0.2.130` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/main/crates/macro-support |
| `wasm-bindgen-shared` | `0.2.130` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/shared |
| `wayland-backend` | `0.3.17` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-client` | `0.31.15` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-csd-frame` | `0.3.0` | `MIT` | https://github.com/rust-windowing/wayland-csd-frame |
| `wayland-cursor` | `0.31.14` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-protocols` | `0.32.13` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-protocols-experimental` | `20250721.0.1` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-protocols-misc` | `0.3.12` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-protocols-plasma` | `0.3.12` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-protocols-wlr` | `0.3.12` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-scanner` | `0.31.11` | `MIT` | https://github.com/smithay/wayland-rs |
| `wayland-sys` | `0.31.11` | `MIT` | https://github.com/smithay/wayland-rs |
| `web-sys` | `0.3.107` | `MIT OR Apache-2.0` | https://github.com/wasm-bindgen/wasm-bindgen/tree/master/crates/web-sys |
| `web-time` | `1.1.0` | `MIT OR Apache-2.0` | https://github.com/daxpedda/web-time |
| `webbrowser` | `1.2.8` | `MIT OR Apache-2.0` | https://github.com/amodm/webbrowser-rs |
| `wgpu` | `23.0.1` | `MIT OR Apache-2.0` | https://github.com/gfx-rs/wgpu |
| `wgpu-core` | `23.0.1` | `MIT OR Apache-2.0` | https://github.com/gfx-rs/wgpu |
| `wgpu-hal` | `23.0.1` | `MIT OR Apache-2.0` | https://github.com/gfx-rs/wgpu |
| `wgpu-types` | `23.0.0` | `MIT OR Apache-2.0` | https://github.com/gfx-rs/wgpu |
| `winapi` | `0.3.9` | `MIT/Apache-2.0` | https://github.com/retep998/winapi-rs |
| `winapi-i686-pc-windows-gnu` | `0.4.0` | `MIT/Apache-2.0` | https://github.com/retep998/winapi-rs |
| `winapi-util` | `0.1.11` | `Unlicense OR MIT` | https://github.com/BurntSushi/winapi-util |
| `winapi-x86_64-pc-windows-gnu` | `0.4.0` | `MIT/Apache-2.0` | https://github.com/retep998/winapi-rs |
| `windows` | `0.58.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows` | `0.62.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-collections` | `0.3.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-core` | `0.58.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-core` | `0.62.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-future` | `0.3.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-implement` | `0.58.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-implement` | `0.60.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-interface` | `0.58.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-interface` | `0.59.3` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-link` | `0.100.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-link` | `0.101.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-link` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-numerics` | `0.3.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-result` | `0.2.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-result` | `0.4.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-strings` | `0.1.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-strings` | `0.5.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.101.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.52.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.59.0` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-sys` | `0.61.2` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-targets` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-threading` | `0.2.1` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows-version` | `0.1.7` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_aarch64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnu` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_i686_msvc` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnu` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_gnullvm` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `windows_x86_64_msvc` | `0.52.6` | `MIT OR Apache-2.0` | https://github.com/microsoft/windows-rs |
| `winit` | `0.30.13` | `Apache-2.0` | https://github.com/rust-windowing/winit |
| `winnow` | `0.7.15` | `MIT` | https://github.com/winnow-rs/winnow |
| `winnow` | `1.0.5` | `MIT` | https://github.com/winnow-rs/winnow |
| `winresource` | `0.1.23` | `MIT` | https://github.com/BenjaminRi/winresource |
| `wit-bindgen` | `0.57.1` | `Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT` | https://github.com/bytecodealliance/wit-bindgen |
| `writeable` | `0.6.4` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `x11-dl` | `2.21.0` | `MIT` | https://github.com/AltF02/x11-rs.git |
| `x11rb` | `0.13.2` | `MIT OR Apache-2.0` | https://github.com/psychon/x11rb |
| `x11rb-protocol` | `0.13.2` | `MIT OR Apache-2.0` | https://github.com/psychon/x11rb |
| `xcursor` | `0.3.12` | `MIT` | https://github.com/esposm03/xcursor-rs |
| `xkbcommon-dl` | `0.4.2` | `MIT` | https://github.com/rust-windowing/xkbcommon-dl |
| `xkeysym` | `0.2.1` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/notgull/xkeysym |
| `xml-rs` | `0.8.29` | `MIT` | https://github.com/kornelski/xml-rs |
| `yoke` | `0.8.4` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `yoke-derive` | `0.8.4` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zbus` | `5.19.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zbus` | `6.8.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zbus_macros` | `5.19.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zbus_macros` | `6.8.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zbus_names` | `4.3.5` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zbus_utils` | `6.2.0` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zcheapstr` | `1.4.0` | `MIT` | https://github.com/z-galaxy/zcheapstr/ |
| `zerocopy` | `0.8.66` | `BSD-2-Clause OR Apache-2.0 OR MIT` | https://github.com/google/zerocopy |
| `zerocopy-derive` | `0.8.66` | `BSD-2-Clause OR Apache-2.0 OR MIT` | https://github.com/google/zerocopy |
| `zerofrom` | `0.1.8` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zerofrom-derive` | `0.1.8` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zerotrie` | `0.2.5` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zerovec` | `0.11.9` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zerovec-derive` | `0.11.7` | `Unicode-3.0` | https://github.com/unicode-org/icu4x |
| `zlib-rs` | `0.6.10` | `Zlib` | https://github.com/trifectatechfoundation/zlib-rs |
| `zmij` | `1.0.23` | `MIT` | https://github.com/dtolnay/zmij |
| `zocket` | `0.2.1` | `MIT` | https://github.com/z-galaxy/zocket |
| `zruntime` | `0.2.5` | `MIT` | https://github.com/z-galaxy/zruntime |
| `zune-core` | `0.5.5` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/etemesi254/zune-image |
| `zune-jpeg` | `0.5.17` | `MIT OR Apache-2.0 OR Zlib` | https://github.com/etemesi254/zune-image/tree/dev/crates/zune-jpeg |
| `zvariant` | `5.15.1` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zvariant_derive` | `5.15.1` | `MIT` | https://github.com/z-galaxy/zbus/ |
| `zvariant_utils` | `4.2.0` | `MIT` | https://github.com/z-galaxy/zbus/ |

## 3. Copyright Notices of the Crates

Taken from the license files of the packages on crates.io. Email addresses are left out.

```text
adler2 2.0.1
    Copyright (C) Jonas Schievink
ahash 0.8.17
    Copyright (c) 2018 Tom Kaitchuck
aho-corasick 1.1.5, byteorder-lite 0.1.0, memchr 2.8.4, termcolor 1.4.1
    Copyright (c) 2015 Andrew Gallant
android_system_properties 0.1.7
    Copyright 2016 Nicolas Silva
    Copyright (c) 2013 Nicolas Silva
anstream 1.0.1, anstyle 1.0.15, anstyle-parse 1.0.1, anstyle-query 1.1.6, anstyle-wincon 3.0.12, clap 4.6.10, clap_builder 4.6.10, clap_derive 4.6.9, clap_lex 1.1.2, colorchoice 1.0.6, is_terminal_polyfill 1.70.2, once_cell_polyfill 1.70.2, serde_spanned 0.6.9, toml 0.8.23, toml_datetime 0.6.11, toml_datetime 1.1.3+spec-1.1.0, toml_edit 0.22.27, toml_edit 0.25.22+spec-1.1.0, toml_parser 1.1.7+spec-1.1.0, toml_write 0.1.2
    Copyright (c) Individual contributors
arboard 3.7.0
    Copyright (c) 2022 The Arboard contributors
arc-swap 1.9.5
    Copyright (c) 2017 arc-swap developers
arrayvec 0.7.9
    Copyright (c) Ulrik Sverdrup "bluss" 2015-2023
as-raw-xcb-connection 1.0.1
    Copyright 2019 as-raw-xcb-connection Contributers
ash 0.38.0+1.3.281
    Copyright 2016 Maik Klein
    Copyright (c) 2016 ASH
ashpd 0.11.1
    Copyright (c) 2020 Bilal Elmoussaoui
async-broadcast 0.7.2
    Copyright 2020 Yoshua Wuyts
    Copyright (c) 2020 Yoshua Wuyts
atomic-waker 1.1.2, futures-channel 0.3.34, futures-core 0.3.34, futures-io 0.3.34, futures-lite 2.7.0, futures-macro 0.3.34, futures-task 0.3.34, futures-util 0.3.34
    Copyright (c) 2016 Alex Crichton
    Copyright (c) 2017 The Tokio Authors
autocfg 1.5.2
    Copyright (c) 2018 Josh Stone
bit-set 0.8.0, bit-vec 0.8.0
    Copyright (c) 2023 The Rust Project Developers
bitflags 1.3.2, bitflags 2.13.2, log 0.4.35, num-traits 0.2.19, regex-automata 0.4.19, regex-syntax 0.8.12
    Copyright (c) 2014 The Rust Project Developers
block-buffer 0.10.4
    Copyright (c) 2018-2019 The RustCrypto Project Developers
bumpalo 3.20.4
    Copyright (c) 2019 Nick Fitzgerald
bytemuck 1.25.2, bytemuck_derive 1.12.1
    Copyright (c) 2019 Daniel "Lokathor" Gee.
bytes 1.12.2
    Copyright (c) 2018 Carl Lerche
calloop 0.13.0, calloop 0.14.5, smithay-client-toolkit 0.19.2, smithay-client-toolkit 0.20.0
    Copyright (c) 2018 Victor Berger
calloop-wayland-source 0.3.0, calloop-wayland-source 0.4.2, wayland-csd-frame 0.3.0, xkbcommon-dl 0.4.2
    Copyright (c) 2023 Kirill Chibisov
cc 1.15.0, cfg-if 1.0.5, find-msvc-tools 0.1.18, jobserver 0.1.36, js-sys 0.3.107, pkg-config 0.3.34, scoped-tls 1.0.1, socket2 0.6.7, wasm-bindgen 0.2.130, wasm-bindgen-futures 0.4.80, wasm-bindgen-macro 0.2.130, wasm-bindgen-macro-support 0.2.130, wasm-bindgen-shared 0.2.130, web-sys 0.3.107
    Copyright (c) 2014 Alex Crichton
cfg_aliases 0.1.1, cfg_aliases 0.2.2
    Copyright (c) 2020 Katharos Technology
cgl 0.3.2, core-foundation 0.9.4, core-foundation-sys 0.8.7, core-graphics 0.23.2, core-graphics-types 0.1.3
    Copyright (c) 2012-2013 Mozilla Foundation
cpufeatures 0.2.17
    Copyright (c) 2020-2025 The RustCrypto Project Developers
crc32fast 1.5.6
    Copyright (c) 2018 Sam Rijs, Alex Crichton and contributors
crossbeam-queue 0.3.14, crossbeam-utils 0.8.23
    Copyright (c) 2019 The Crossbeam Project Developers
crypto-common 0.1.7
    Copyright (c) 2021 RustCrypto Developers
cursor-icon 1.2.0
    Copyright 2023 Kirill Chibisov
    Copyright (c) 2023 Kirill Chibisov
deranged 0.5.9
    Copyright 2024 Jacob Pratt et al.
    Copyright (c) 2024 Jacob Pratt et al.
digest 0.10.7
    Copyright (c) 2017 Artyom Pavlov
dlib 0.5.3
    Copyright (c) 2015 Victor Berger
document-features 0.2.12
    Copyright (c) 2020 Olivier Goffart
downcast-rs 1.2.1
    Copyright (c) 2020 Ashish Myles and contributors
dpi 0.1.2
    Copyright (c) 2018 Jorge Aparicio
    Copyright © 2005-2020 Rich Felker, et al.
    Copyright © 1993,2004 Sun Microsystems or
    Copyright © 2003-2011 David Schultz or
    Copyright © 2003-2009 Steven G. Kargl or
    Copyright © 2003-2009 Bruce D. Evans or
    Copyright © 2008 Stephen L. Moshier or
    Copyright © 2017-2018 Arm Limited
enumflags2 0.7.12
    Copyright 2017-2023 Maik Klein, Maja Kądziołka
    Copyright (c) 2017-2023 Maik Klein, Maja Kądziołka
enumflags2_derive 0.7.12
    Copyright [2017] [Maik Klein]
    Copyright (c) 2017 Maik Klein
equivalent 1.0.3
    Copyright (c) 2016--2023
errno 0.3.15
    Copyright (c) 2014 Chris Wong
flate2 1.1.11
    Copyright (c) 2014-2026 Alex Crichton
foldhash 0.1.5
    Copyright (c) 2024 Orson Peters
foreign-types 0.5.0, foreign-types-macros 0.2.4, foreign-types-shared 0.3.1
    Copyright (c) 2017 The foreign-types Developers
form_urlencoded 1.2.3
    Copyright (c) 2013-2016 The rust-url developers
fs4 0.12.0, heck 0.5.0, unicode-segmentation 1.14.0, unicode-width 0.1.14, unicode-xid 0.2.6
    Copyright (c) 2015 The Rust Project Developers
generic-array 0.14.7
    Copyright (c) 2015 Bartłomiej Kamiński
getrandom 0.3.4
    Copyright (c) 2018-2025 The rust-random Project Developers
    Copyright (c) 2014 The Rust Project Developers
getrandom 0.4.4
    Copyright (c) 2018-2026 The rust-random Project Developers
    Copyright (c) 2014 The Rust Project Developers
glutin 0.32.3, glutin_egl_sys 0.7.1, glutin_glx_sys 0.6.1, glutin_wgl_sys 0.6.1
    Copyright 2022 Kirill Chibisov
glutin-winit 0.5.0
    Copyright © 2022 Kirill Chibisov
gpu-allocator 0.27.0
    Copyright 2021 Traverse Research B.V.
    Copyright (c) 2021 Traverse Research B.V.
hashbrown 0.15.5, hashbrown 0.17.2
    Copyright (c) 2016 Amanieu d'Antras
hex 0.4.3
    Copyright (c) 2013-2014 The Rust Project Developers.
    Copyright (c) 2015-2020 The rust-hex Developers
icu_collections 2.4.0, icu_locale_core 2.4.0, icu_normalizer 2.4.0, icu_normalizer_data 2.4.0, icu_properties 2.4.0, icu_properties_data 2.4.0, icu_provider 2.4.0, litemap 0.8.3, potential_utf 0.1.6, tinystr 0.8.5, writeable 0.6.4, yoke 0.8.4, yoke-derive 0.8.4, zerofrom 0.1.8, zerofrom-derive 0.1.8, zerotrie 0.2.5, zerovec 0.11.9, zerovec-derive 0.11.7
    Copyright © 2020-2024 Unicode, Inc.
idna 1.1.0, percent-encoding 2.3.2, url 2.5.9
    Copyright (c) 2013-2025 The rust-url developers
idna_adapter 1.2.2
    Copyright (c) The rust-url developers
indexmap 2.15.0
    Copyright (c) 2016--2017
jni-sys 0.3.1, jni-sys 0.4.1
    Copyright (c) 2015 The rust-jni-sys Developers
libc 0.2.192
    Copyright (c) The Rust Project Developers
libloading 0.8.9
    Copyright © 2015, Simonas Kazlauskas
libredox 0.1.25
    Copyright (c) 2023 4lDO2
litrs 1.1.0
    Copyright (c) 2020 Project Developers
lock_api 0.4.14, parking_lot 0.12.5, parking_lot_core 0.9.12, rustc_version 0.4.1, thread_local 1.1.10
    Copyright (c) 2016 The Rust Project Developers
matchers 0.2.0, sharded-slab 0.1.7
    Copyright (c) 2019 Eliza Weisman
memmap2 0.9.12
    Copyright [2015] [Dan Burkert]
    Copyright (c) 2020 Yevhenii Reizner
    Copyright (c) 2015 Dan Burkert
memoffset 0.9.1
    Copyright (c) 2017 Gilad Naaman
metal 0.29.0
    Copyright (c) 2010 The Rust Project Developers
minisign-verify 0.3.2
    Copyright (c) 2019-2026 Frank Denis
miniz_oxide 0.8.9, miniz_oxide 0.9.1
    Copyright 2013-2014 RAD Game Tools and Valve Software
    Copyright 2010-2014 Rich Geldreich and Tenacious Software LLC
    Copyright (c) 2017 Frommi
    Copyright (c) 2017-2024 oyvindln
    Copyright (c) 2020 Frommi
mio 1.2.6
    Copyright (c) 2014 Carl Lerche and other MIO contributors
moxcms 0.8.2, pxfm 0.2.3
    Copyright 2024 Radzivon Bartoshyk
    Copyright (c) Radzivon Bartoshyk. All rights reserved.
nohash-hasher 0.2.0
    Copyright 2018 Parity Technologies (UK) Ltd.
notify-rust 4.19.1
    Copyright (c) 2017 Hendrik Sollich
nu-ansi-term 0.50.3
    Copyright (c) 2014 Benjamin Sago
    Copyright (c) 2021-2022 The Nushell Project Developers
num-conv 0.2.2
    Copyright (c) Jacob Pratt
num_enum 0.7.6, num_enum_derive 0.7.6
    Copyright (c) 2018, Daniel Wagner-Hall
objc 0.2.7
    Copyright (c) Steven Sheldon
orbclient 0.3.55
    Copyright (c) 2015-2019 Jeremy Soller
parking 2.2.1
    Copyright 2014-2020 The Rust Project Developers
plain 0.2.3
    Copyright (c) 2017 Plain contributors
png 0.18.1
    Copyright (c) 2015 nwin
pollster 0.4.0
    Copyright (c) 2020-2021 Joshua Barretto
powerfmt 0.2.1
    Copyright 2023 Jacob Pratt et al.
    Copyright (c) 2023 Jacob Pratt et al.
ppv-lite86 0.2.21
    Copyright 2019 The CryptoCorrosion Contributors
    Copyright (c) 2019 The CryptoCorrosion Contributors
presser 0.3.1
    Copyright (c) 2019 Embark Studios
quick-xml 0.41.0
    Copyright (c) 2016 Johann Tuffe
rand 0.9.5, rand_chacha 0.9.0, rand_core 0.9.5
    Copyright 2018 Developers of the Rand project
    Copyright (c) 2014 The Rust Project Developers
range-alloc 0.1.5
    Copyright (c) 2023 The gfx-rs developers
raw-window-handle 0.6.2
    Copyright (c) 2019 Osspial
    Copyright (c) 2020 Osspial
redox_syscall 0.4.1, redox_syscall 0.5.18, redox_syscall 0.9.5
    Copyright (c) 2017 Redox OS Developers
renderdoc-sys 1.1.0
    Copyright (c) 2022 Eyal Kalderon
rfd 0.15.4
    Copyright (c) 2022 Bartłomiej Maryńczak
scopeguard 1.2.0
    Copyright (c) 2016-2019 Ulrik Sverdrup "bluss" and scopeguard developers
sha2 0.10.9
    Copyright (c) 2006-2009 Graydon Hoare
    Copyright (c) 2009-2013 Mozilla Foundation
    Copyright (c) 2016 Artyom Pavlov
shlex 2.0.1
    Copyright 2015 Nicholas Allegra (comex).
    Copyright (c) 2015 Nicholas Allegra (comex).
signal-hook-registry 1.4.9
    Copyright (c) 2017 tokio-jsonrpc developers
simd-adler32 0.3.10
    Copyright (c) [2021] [Marvin Countryman]
slab 0.4.12
    Copyright (c) 2019 Carl Lerche
slotmap 1.1.1
    Copyright (c) 2021 Orson Peters
smallvec 1.16.7
    Copyright (c) 2018 The Servo Project Developers
smithay-clipboard 0.7.3
    Copyright (c) 2018 Lucas Timmins & Victor Berger
stable_deref_trait 1.2.1
    Copyright (c) 2017 Robert Grosse
static_assertions 1.1.0
    Copyright (c) 2017 Nikolai Vazquez
strsim 0.11.1
    Copyright (c) 2015 Danny Guo
    Copyright (c) 2016 Titus Wormer
    Copyright (c) 2018 Akash Kurdekar
synstructure 0.14.0
    Copyright 2016 Nika Layzell
tauri-winrt-notification 0.8.1
    Copyright (c) 2017 - Present Tauri Apps Contributors
tempfile 3.27.0
    Copyright (c) 2015 Steven Allen
terminal_size 0.4.4
    Copyright (c) 2015 The terminal-size Developers
time 0.3.55, time-core 0.1.9
    Copyright (c) Jacob Pratt et al.
tokio 1.55.0
    Copyright (c) Tokio Contributors
tokio-macros 2.7.2
    Copyright (c) 2019 Yoshua Wuyts
    Copyright (c) Tokio Contributors
tracing 0.1.45, tracing-attributes 0.1.32, tracing-core 0.1.37, tracing-log 0.2.0, tracing-subscriber 0.3.24
    Copyright (c) 2019 Tokio Contributors
ttf-parser 0.25.1
    Copyright (c) 2018 Yevhenii Reizner
type-map 0.5.1
    Copyright 2017-NOW Actix Team
    Copyright (c) 2022 Jacob Brown
    Copyright (c) 2017-NOW Actix Team
typenum 1.20.1
    Copyright (c) 2014 Paho Lurie-Gregg
uds_windows 1.2.1
    Copyright (c) Microsoft Corporation. All rights reserved.
unicode-ident 1.0.27
    Copyright © 1991-2023 Unicode, Inc.
utf8parse 0.2.2
    Copyright (c) 2016 Joe Wilm
uuid 1.30.0
    Copyright (c) 2014 The Rust Project Developers
    Copyright (c) 2018 Ashley Mannix, Christopher Armstrong, Dylan DPC, Hunar Roop Kahlon
version_check 0.9.5
    Copyright (c) 2017-2018 Sergio Benitez
wayland-backend 0.3.17, wayland-client 0.31.15, wayland-cursor 0.31.14, wayland-protocols 0.32.13, wayland-protocols-experimental 20250721.0.1, wayland-protocols-misc 0.3.12, wayland-protocols-plasma 0.3.12, wayland-protocols-wlr 0.3.12, wayland-scanner 0.31.11, wayland-sys 0.31.11
    Copyright (c) 2015 Elinor Berger
web-time 1.1.0
    Copyright 2023 dAxpeDDa
    Copyright (c) 2023 dAxpeDDa
webbrowser 1.2.8
    Copyright (c) 2015-2022 Amod Malviya
wgpu 23.0.1, wgpu-core 23.0.1, wgpu-hal 23.0.1, wgpu-types 23.0.0
    Copyright (c) 2021 The gfx-rs developers
winapi 0.3.9
    Copyright (c) 2015-2018 The winapi-rs Developers
winapi-util 0.1.11
    Copyright (c) 2017 Andrew Gallant
windows 0.58.0, windows 0.62.2, windows-collections 0.3.2, windows-core 0.58.0, windows-core 0.62.2, windows-future 0.3.2, windows-implement 0.58.0, windows-implement 0.60.2, windows-interface 0.58.0, windows-interface 0.59.3, windows-link 0.100.0, windows-link 0.101.0, windows-link 0.2.1, windows-numerics 0.3.1, windows-result 0.2.0, windows-result 0.4.1, windows-strings 0.1.0, windows-strings 0.5.1, windows-sys 0.101.0, windows-sys 0.52.0, windows-sys 0.59.0, windows-sys 0.61.2, windows-targets 0.52.6, windows-threading 0.2.1, windows-version 0.1.7, windows_aarch64_gnullvm 0.52.6, windows_aarch64_msvc 0.52.6, windows_i686_gnu 0.52.6, windows_i686_gnullvm 0.52.6, windows_i686_msvc 0.52.6, windows_x86_64_gnu 0.52.6, windows_x86_64_gnullvm 0.52.6, windows_x86_64_msvc 0.52.6
    Copyright (c) Microsoft Corporation.
winresource 0.1.23
    Copyright 2016 Max Resch
x11rb 0.13.2, x11rb-protocol 0.13.2
    Copyright 2019 x11rb Contributers
xcursor 0.3.12
    Copyright (c) 2020 Samuele Esposito
xkeysym 0.2.1
    Copyright 2022-2023 John Nunley
    Copyright (c) 2022-2023 John Nunley
xml-rs 0.8.29
    Copyright (c) 2014 Vladimir Matveev
zbus 5.19.0, zbus 6.8.0, zbus_macros 5.19.0, zbus_macros 6.8.0, zbus_names 4.3.5, zbus_utils 6.2.0, zvariant 5.15.1, zvariant_derive 5.15.1
    Copyright (c) 2024 Zeeshan Ali Khan & zbus contributors
zcheapstr 1.4.0
    Copyright (c) 2026 Zeeshan Ali Khan & zcheapstr contributors
zerocopy 0.8.66, zerocopy-derive 0.8.66
    Copyright 2023 The Fuchsia Authors
    Copyright 2019 The Fuchsia Authors.
zocket 0.2.1
    Copyright (c) 2026 Zeeshan Ali Khan & zocket contributors
zruntime 0.2.5
    Copyright (c) 2026 Zeeshan Ali Khan & zruntime contributors
    Copyright (c) 2020 Yoshua Wuyts, Stjepan Glavina & Zeeshan Ali Khan
zune-core 0.5.5, zune-jpeg 0.5.17
    Copyright (c) zune-image developers
```

These packages name no copyright holder in a license file. Authors in their manifest are in parentheses:

```text
ab_glyph 0.2.33 (Alex Butler)
ab_glyph_rasterizer 0.1.10 (Alex Butler)
android-activity 0.6.2
anyhow 1.0.105 (David Tolnay)
async-channel 2.5.0 (Stjepan Glavina)
async-executor 1.14.1 (Stjepan Glavina, John Nunley)
async-fs 2.2.0 (Stjepan Glavina)
async-io 2.6.0 (Stjepan Glavina)
async-lock 3.5.0 (Stjepan Glavina)
async-net 2.0.0 (Stjepan Glavina)
async-process 2.5.0 (Stjepan Glavina)
async-recursion 1.2.0 (Robert Usher)
async-signal 0.2.14 (John Nunley)
async-task 4.8.0 (Stjepan Glavina)
async-trait 0.1.92 (David Tolnay)
block 0.1.6 (Steven Sheldon)
block2 0.5.1 (Steven Sheldon, Mads Marquart)
block2 0.6.2 (Mads Marquart)
blocking 1.7.0
clipboard-win 5.5.0 (Douman)
codespan-reporting 0.11.1 (Brendan Zabarauskas)
concurrent-queue 2.5.0 (Stjepan Glavina, Taiki Endo, John Nunley)
dispatch 0.2.0 (Steven Sheldon)
dispatch2 0.3.1 (Mads Marquart, Mary)
displaydoc 0.2.7 (Jane Lusby)
ecolor 0.30.0 (Emil Ernerfeldt, Andreas Reich)
eframe 0.30.0 (Emil Ernerfeldt)
egui 0.30.0 (Emil Ernerfeldt)
egui-wgpu 0.30.0 (Nils Hasenbanck, embotech, Emil Ernerfeldt)
egui-winit 0.30.0 (Emil Ernerfeldt)
egui_glow 0.30.0 (Emil Ernerfeldt)
emath 0.30.0 (Emil Ernerfeldt)
endi 1.1.1 (Zeeshan Ali Khan)
epaint 0.30.0 (Emil Ernerfeldt)
epaint_default_fonts 0.30.0 (Emil Ernerfeldt)
error-code 3.4.0 (Douman)
event-listener 5.4.2 (Stjepan Glavina, John Nunley)
event-listener-strategy 0.5.4 (John Nunley)
fastrand 2.5.0 (Stjepan Glavina)
fdeflate 0.3.7 (The image-rs Developers)
gethostname 1.1.0 (Sebastian Wiesner)
gl_generator 0.14.0 (Brendan Zabarauskas, Corey Richardson, Arseny Kapoulkine)
glow 0.14.2 (Joshua Groves, Dzmitry Malyshau)
glow 0.16.0 (Joshua Groves, Dzmitry Malyshau)
gpu-alloc 0.6.2 (Zakarum)
gpu-alloc-types 0.3.1 (Zakarum)
gpu-descriptor 0.3.2 (Zakarum)
gpu-descriptor-types 0.2.0 (Zakarum)
hermit-abi 0.5.3
hexf-parse 0.2.1 (Kang Seonghoon)
image 0.25.10 (The image-rs Developers)
itoa 1.0.19 (David Tolnay)
jni 0.22.5 (jni team)
jni-macros 0.22.5
jni-sys-macros 0.4.1 (Robert Bragg)
khronos-egl 6.0.0 (Timothée Haudebourg, Sean Kerr)
khronos_api 3.1.0 (Brendan Zabarauskas, Corey Richardson, Arseny Kapoulkine, Pierre Krieger)
ksni 0.3.9 (iovxw)
lazy_static 1.5.1 (Marvin Löbel)
linux-raw-sys 0.12.1 (Dan Gohman)
linux-raw-sys 0.4.15 (Dan Gohman)
mac-notification-sys 0.6.16 (Felix Döring, Hendrik Sollich)
malloc_buf 0.0.6 (Steven Sheldon)
naga 23.1.0 (gfx-rs developers)
ndk 0.9.0 (The Rust Mobile contributors)
ndk-context 0.1.1 (The Rust Windowing contributors)
ndk-sys 0.5.0+25.2.9519653 (The Rust Windowing contributors)
ndk-sys 0.6.0+11769913 (The Rust Windowing contributors)
objc-sys 0.3.5 (Mads Marquart)
objc2 0.5.3 (Steven Sheldon, Mads Marquart)
objc2 0.6.5 (Mads Marquart)
objc2-app-kit 0.2.2
objc2-app-kit 0.3.2
objc2-cloud-kit 0.2.2
objc2-contacts 0.2.2
objc2-core-data 0.2.2
objc2-core-foundation 0.3.2
objc2-core-graphics 0.3.2
objc2-core-image 0.2.2
objc2-core-location 0.2.2
objc2-encode 4.1.0 (Mads Marquart)
objc2-foundation 0.2.2
objc2-foundation 0.3.2
objc2-io-surface 0.3.2
objc2-link-presentation 0.2.2
objc2-metal 0.2.2
objc2-quartz-core 0.2.2
objc2-symbols 0.2.2
objc2-ui-kit 0.2.2
objc2-uniform-type-identifiers 0.2.2
objc2-user-notifications 0.2.2
once_cell 1.21.4 (Aleksey Kladov)
ordered-stream 0.2.1 (Daniel De Graaf, Zeeshan Ali Khan)
owned_ttf_parser 0.25.3 (Alex Butler)
paste 1.0.15 (David Tolnay)
pastey 0.2.3 (Aditya Kumar, David Tolnay)
pin-project 1.2.0
pin-project-internal 1.2.0
pin-project-lite 0.2.19
piper 0.2.5 (Stjepan Glavina, John Nunley)
polling 3.12.0 (Stjepan Glavina, John Nunley)
proc-macro-crate 3.5.0 (Bastian Köcher)
proc-macro2 1.0.107 (David Tolnay, Alex Crichton)
profiling 1.0.18 (Philip Degarmo)
quote 1.0.47 (David Tolnay)
r-efi 5.3.0
r-efi 7.2.0
rustc-hash 1.1.0 (The Rust Project Developers)
rustc-hash 2.1.5 (The Rust Project Developers)
rustix 0.38.44 (Dan Gohman, Jakub Konka)
rustix 1.1.7 (Dan Gohman, Jakub Konka)
rustversion 1.0.23 (David Tolnay)
semver 1.0.28 (David Tolnay)
serde 1.0.230 (Erick Tryzelaar, David Tolnay)
serde_core 1.0.230 (Erick Tryzelaar, David Tolnay)
serde_derive 1.0.230 (Erick Tryzelaar, David Tolnay)
serde_json 1.0.157
serde_repr 0.1.21 (David Tolnay)
simd_cesu8 1.2.1 (Sean C. Roach)
simdutf8 0.1.5 (Hans Kratz)
smol_str 0.2.2 (Aleksey Kladov)
spirv 0.3.0+sdk-1.3.268.0 (Lei Zhang)
syn 2.0.119 (David Tolnay)
syn 3.0.10 (David Tolnay)
thiserror 1.0.69 (David Tolnay)
thiserror 2.0.23 (David Tolnay)
thiserror-impl 1.0.69 (David Tolnay)
thiserror-impl 2.0.23 (David Tolnay)
urlencoding 2.1.3 (Kornel, Bertram Truong)
utf8_iter 1.1.0 (Henri Sivonen)
utf_types 1.0.0 (Henri Sivonen)
valuable 0.1.1
wasi 0.11.1+wasi-snapshot-preview1 (The Cranelift Project Developers)
wasip2 1.0.4+wasi-0.2.12
winapi-i686-pc-windows-gnu 0.4.0 (Peter Atashian)
winapi-x86_64-pc-windows-gnu 0.4.0 (Peter Atashian)
winit 0.30.13 (The winit contributors, Pierre Krieger)
winnow 0.7.15
winnow 1.0.5
wit-bindgen 0.57.1 (Alex Crichton)
x11-dl 2.21.0 (daggerbot, Erle Pereira, AltF02)
zlib-rs 0.6.10
zmij 1.0.23 (David Tolnay)
zvariant_utils 4.2.0 (Zeeshan Ali Khan, turbocooler)
```

## 4. License Texts

Where a package offers a choice, Perdeon uses it under MIT or Apache-2.0.

### Apache License 2.0

```text
Apache License
                        Version 2.0, January 2004
                     http://www.apache.org/licenses/

TERMS AND CONDITIONS FOR USE, REPRODUCTION, AND DISTRIBUTION

1. Definitions.

   "License" shall mean the terms and conditions for use, reproduction,
   and distribution as defined by Sections 1 through 9 of this document.

   "Licensor" shall mean the copyright owner or entity authorized by
   the copyright owner that is granting the License.

   "Legal Entity" shall mean the union of the acting entity and all
   other entities that control, are controlled by, or are under common
   control with that entity. For the purposes of this definition,
   "control" means (i) the power, direct or indirect, to cause the
   direction or management of such entity, whether by contract or
   otherwise, or (ii) ownership of fifty percent (50%) or more of the
   outstanding shares, or (iii) beneficial ownership of such entity.

   "You" (or "Your") shall mean an individual or Legal Entity
   exercising permissions granted by this License.

   "Source" form shall mean the preferred form for making modifications,
   including but not limited to software source code, documentation
   source, and configuration files.

   "Object" form shall mean any form resulting from mechanical
   transformation or translation of a Source form, including but
   not limited to compiled object code, generated documentation,
   and conversions to other media types.

   "Work" shall mean the work of authorship, whether in Source or
   Object form, made available under the License, as indicated by a
   copyright notice that is included in or attached to the work
   (an example is provided in the Appendix below).

   "Derivative Works" shall mean any work, whether in Source or Object
   form, that is based on (or derived from) the Work and for which the
   editorial revisions, annotations, elaborations, or other modifications
   represent, as a whole, an original work of authorship. For the purposes
   of this License, Derivative Works shall not include works that remain
   separable from, or merely link (or bind by name) to the interfaces of,
   the Work and Derivative Works thereof.

   "Contribution" shall mean any work of authorship, including
   the original version of the Work and any modifications or additions
   to that Work or Derivative Works thereof, that is intentionally
   submitted to Licensor for inclusion in the Work by the copyright owner
   or by an individual or Legal Entity authorized to submit on behalf of
   the copyright owner. For the purposes of this definition, "submitted"
   means any form of electronic, verbal, or written communication sent
   to the Licensor or its representatives, including but not limited to
   communication on electronic mailing lists, source code control systems,
   and issue tracking systems that are managed by, or on behalf of, the
   Licensor for the purpose of discussing and improving the Work, but
   excluding communication that is conspicuously marked or otherwise
   designated in writing by the copyright owner as "Not a Contribution."

   "Contributor" shall mean Licensor and any individual or Legal Entity
   on behalf of whom a Contribution has been received by Licensor and
   subsequently incorporated within the Work.

2. Grant of Copyright License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   copyright license to reproduce, prepare Derivative Works of,
   publicly display, publicly perform, sublicense, and distribute the
   Work and such Derivative Works in Source or Object form.

3. Grant of Patent License. Subject to the terms and conditions of
   this License, each Contributor hereby grants to You a perpetual,
   worldwide, non-exclusive, no-charge, royalty-free, irrevocable
   (except as stated in this section) patent license to make, have made,
   use, offer to sell, sell, import, and otherwise transfer the Work,
   where such license applies only to those patent claims licensable
   by such Contributor that are necessarily infringed by their
   Contribution(s) alone or by combination of their Contribution(s)
   with the Work to which such Contribution(s) was submitted. If You
   institute patent litigation against any entity (including a
   cross-claim or counterclaim in a lawsuit) alleging that the Work
   or a Contribution incorporated within the Work constitutes direct
   or contributory patent infringement, then any patent licenses
   granted to You under this License for that Work shall terminate
   as of the date such litigation is filed.

4. Redistribution. You may reproduce and distribute copies of the
   Work or Derivative Works thereof in any medium, with or without
   modifications, and in Source or Object form, provided that You
   meet the following conditions:

   (a) You must give any other recipients of the Work or
       Derivative Works a copy of this License; and

   (b) You must cause any modified files to carry prominent notices
       stating that You changed the files; and

   (c) You must retain, in the Source form of any Derivative Works
       that You distribute, all copyright, patent, trademark, and
       attribution notices from the Source form of the Work,
       excluding those notices that do not pertain to any part of
       the Derivative Works; and

   (d) If the Work includes a "NOTICE" text file as part of its
       distribution, then any Derivative Works that You distribute must
       include a readable copy of the attribution notices contained
       within such NOTICE file, excluding those notices that do not
       pertain to any part of the Derivative Works, in at least one
       of the following places: within a NOTICE text file distributed
       as part of the Derivative Works; within the Source form or
       documentation, if provided along with the Derivative Works; or,
       within a display generated by the Derivative Works, if and
       wherever such third-party notices normally appear. The contents
       of the NOTICE file are for informational purposes only and
       do not modify the License. You may add Your own attribution
       notices within Derivative Works that You distribute, alongside
       or as an addendum to the NOTICE text from the Work, provided
       that such additional attribution notices cannot be construed
       as modifying the License.

   You may add Your own copyright statement to Your modifications and
   may provide additional or different license terms and conditions
   for use, reproduction, or distribution of Your modifications, or
   for any such Derivative Works as a whole, provided Your use,
   reproduction, and distribution of the Work otherwise complies with
   the conditions stated in this License.

5. Submission of Contributions. Unless You explicitly state otherwise,
   any Contribution intentionally submitted for inclusion in the Work
   by You to the Licensor shall be under the terms and conditions of
   this License, without any additional terms or conditions.
   Notwithstanding the above, nothing herein shall supersede or modify
   the terms of any separate license agreement you may have executed
   with Licensor regarding such Contributions.

6. Trademarks. This License does not grant permission to use the trade
   names, trademarks, service marks, or product names of the Licensor,
   except as required for reasonable and customary use in describing the
   origin of the Work and reproducing the content of the NOTICE file.

7. Disclaimer of Warranty. Unless required by applicable law or
   agreed to in writing, Licensor provides the Work (and each
   Contributor provides its Contributions) on an "AS IS" BASIS,
   WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or
   implied, including, without limitation, any warranties or conditions
   of TITLE, NON-INFRINGEMENT, MERCHANTABILITY, or FITNESS FOR A
   PARTICULAR PURPOSE. You are solely responsible for determining the
   appropriateness of using or redistributing the Work and assume any
   risks associated with Your exercise of permissions under this License.

8. Limitation of Liability. In no event and under no legal theory,
   whether in tort (including negligence), contract, or otherwise,
   unless required by applicable law (such as deliberate and grossly
   negligent acts) or agreed to in writing, shall any Contributor be
   liable to You for damages, including any direct, indirect, special,
   incidental, or consequential damages of any character arising as a
   result of this License or out of the use or inability to use the
   Work (including but not limited to damages for loss of goodwill,
   work stoppage, computer failure or malfunction, or any and all
   other commercial damages or losses), even if such Contributor
   has been advised of the possibility of such damages.

9. Accepting Warranty or Additional Liability. While redistributing
   the Work or Derivative Works thereof, You may choose to offer,
   and charge a fee for, acceptance of support, warranty, indemnity,
   or other liability obligations and/or rights consistent with this
   License. However, in accepting such obligations, You may act only
   on Your own behalf and on Your sole responsibility, not on behalf
   of any other Contributor, and only if You agree to indemnify,
   defend, and hold each Contributor harmless for any liability
   incurred by, or claims asserted against, such Contributor by reason
   of your accepting any such warranty or additional liability.

END OF TERMS AND CONDITIONS
```

### BSD-2-Clause

```text
Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are
met:

   * Redistributions of source code must retain the above copyright
notice, this list of conditions and the following disclaimer.
   * Redistributions in binary form must reproduce the above
copyright notice, this list of conditions and the following disclaimer
in the documentation and/or other materials provided with the
distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS
"AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT
LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR
A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT
OWNER OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL,
SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT
LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY
THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT
(INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### BSD-3-Clause

```text
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

* Redistributions of source code must retain the above copyright notice, this
  list of conditions and the following disclaimer.

* Redistributions in binary form must reproduce the above copyright notice,
  this list of conditions and the following disclaimer in the documentation
  and/or other materials provided with the distribution.

* Neither the name of num_enum nor the names of its
  contributors may be used to endorse or promote products derived from
  this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
```

### BSL-1.0

```text
Boost Software License - Version 1.0 - August 17th, 2003

Permission is hereby granted, free of charge, to any person or organization
obtaining a copy of the software and accompanying documentation covered by
this license (the "Software") to use, reproduce, display, distribute,
execute, and transmit the Software, and to prepare derivative works of the
Software, and to permit third-parties to whom the Software is furnished to
do so, all subject to the following:

The copyright notices in the Software and this entire statement, including
the above license grant, this restriction and the following disclaimer,
must be included in all copies of the Software, in whole or in part, and
all derivative works of the Software, unless such copies or derivative
works are solely in the form of machine-executable object code generated by
a source language processor.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE, TITLE AND NON-INFRINGEMENT. IN NO EVENT
SHALL THE COPYRIGHT HOLDERS OR ANYONE DISTRIBUTING THE SOFTWARE BE LIABLE
FOR ANY DAMAGES OR OTHER LIABILITY, WHETHER IN CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

### ISC

```text
Permission to use, copy, modify, and/or distribute this software for any purpose with or without
fee is hereby granted, provided that the above copyright notice and this permission notice appear
in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH REGARD TO THIS
SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS. IN NO EVENT SHALL THE
AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT, INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES
WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT,
NEGLIGENCE OR OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF
THIS SOFTWARE.
```

### MIT

```text
Permission is hereby granted, free of charge, to any
person obtaining a copy of this software and associated
documentation files (the "Software"), to deal in the
Software without restriction, including without
limitation the rights to use, copy, modify, merge,
publish, distribute, sublicense, and/or sell copies of
the Software, and to permit persons to whom the Software
is furnished to do so, subject to the following
conditions:

The above copyright notice and this permission notice
shall be included in all copies or substantial portions
of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF
ANY KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED
TO THE WARRANTIES OF MERCHANTABILITY, FITNESS FOR A
PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT
SHALL THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY
CLAIM, DAMAGES OR OTHER LIABILITY, WHETHER IN AN ACTION
OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, OUT OF OR
IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
DEALINGS IN THE SOFTWARE.
```

### Unicode-3.0

```text
UNICODE LICENSE V3

COPYRIGHT AND PERMISSION NOTICE

Copyright © 1991-2023 Unicode, Inc.

NOTICE TO USER: Carefully read the following legal agreement. BY
DOWNLOADING, INSTALLING, COPYING OR OTHERWISE USING DATA FILES, AND/OR
SOFTWARE, YOU UNEQUIVOCALLY ACCEPT, AND AGREE TO BE BOUND BY, ALL OF THE
TERMS AND CONDITIONS OF THIS AGREEMENT. IF YOU DO NOT AGREE, DO NOT
DOWNLOAD, INSTALL, COPY, DISTRIBUTE OR USE THE DATA FILES OR SOFTWARE.

Permission is hereby granted, free of charge, to any person obtaining a
copy of data files and any associated documentation (the "Data Files") or
software and any associated documentation (the "Software") to deal in the
Data Files or Software without restriction, including without limitation
the rights to use, copy, modify, merge, publish, distribute, and/or sell
copies of the Data Files or Software, and to permit persons to whom the
Data Files or Software are furnished to do so, provided that either (a)
this copyright and permission notice appear with all copies of the Data
Files or Software, or (b) this copyright and permission notice appear in
associated Documentation.

THE DATA FILES AND SOFTWARE ARE PROVIDED "AS IS", WITHOUT WARRANTY OF ANY
KIND, EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT OF
THIRD PARTY RIGHTS.

IN NO EVENT SHALL THE COPYRIGHT HOLDER OR HOLDERS INCLUDED IN THIS NOTICE
BE LIABLE FOR ANY CLAIM, OR ANY SPECIAL INDIRECT OR CONSEQUENTIAL DAMAGES,
OR ANY DAMAGES WHATSOEVER RESULTING FROM LOSS OF USE, DATA OR PROFITS,
WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR OTHER TORTIOUS ACTION,
ARISING OUT OF OR IN CONNECTION WITH THE USE OR PERFORMANCE OF THE DATA
FILES OR SOFTWARE.

Except as contained in this notice, the name of a copyright holder shall
not be used in advertising or otherwise to promote the sale, use or other
dealings in these Data Files or Software without prior written
authorization of the copyright holder.
```

### Unlicense

```text
This is free and unencumbered software released into the public domain.

Anyone is free to copy, modify, publish, use, compile, sell, or
distribute this software, either in source code form or as a compiled
binary, for any purpose, commercial or non-commercial, and by any
means.

In jurisdictions that recognize copyright laws, the author or authors
of this software dedicate any and all copyright interest in the
software to the public domain. We make this dedication for the benefit
of the public at large and to the detriment of our heirs and
successors. We intend this dedication to be an overt act of
relinquishment in perpetuity of all present and future rights to this
software under copyright law.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND,
EXPRESS OR IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF
MERCHANTABILITY, FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT.
IN NO EVENT SHALL THE AUTHORS BE LIABLE FOR ANY CLAIM, DAMAGES OR
OTHER LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE,
ARISING FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR
OTHER DEALINGS IN THE SOFTWARE.

For more information, please refer to <http://unlicense.org/>
```

### Zlib

```text
This software is provided 'as-is', without any express or implied
warranty.  In no event will the authors be held liable for any damages
arising from the use of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it
freely, subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not
   claim that you wrote the original software. If you use this software
   in a product, an acknowledgment in the product documentation would be
   appreciated but is not required.
2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.
3. This notice may not be removed or altered from any source distribution.
```

### NOTICE of cfg_aliases

```text
# 3rd Party Notices

The `cfg_aliases!` macro uses a lot of the code from [`tectonic_cfg_support::target_cfg!`] macro which is under the following license:

[`tectonic_cfg_support::target_cfg!`]: https://github.com/tectonic-typesetting/tectonic/blob/f2439b936470ad27bdf92882064bc4702ee01899/cfg_support/src/lib.rs#L166

    tectonic_cfg_support is licensed under the MIT License.

    Permission is hereby granted, free of charge, to any person obtaining a copy
    of this software and associated documentation files (the “Software”), to deal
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
---
```
