# Third-party notices

## AMD FidelityFX SDK

ByroRedux vendors a curated source and generated-shader subset of AMD
FidelityFX SDK `v1.1.4` for the FSR 3.1.4 Vulkan upscaler-only integration.
FidelityFX SDK is licensed under the MIT License.

**The vendored copy is modified.** It carries nine portability deltas (Linux /
MinGW build support) and one correctness patch (a storage-image format that
upstream declares inconsistently between its C++ and its GLSL). Each is
itemized in `UPSTREAM.md`, and all of them must be re-audited when the pinned
SDK version changes.

The complete license text and source provenance are available at:

- [`third_party/fidelityfx-sdk-v1.1.4/LICENSE.txt`](third_party/fidelityfx-sdk-v1.1.4/LICENSE.txt)
- [`third_party/fidelityfx-sdk-v1.1.4/UPSTREAM.md`](third_party/fidelityfx-sdk-v1.1.4/UPSTREAM.md)

## Minimal AgX (Benjamin Wrensch / IOLITE engine)

The AgX display transform in `crates/renderer/shaders/presentation.frag`
(and its host mirror, `crates/renderer/src/tonemap.rs`) is transcribed from
the "Minimal AgX Implementation" © 2023 Benjamin Wrensch
(<https://iolite-engine.com/blog_posts/minimal_agx_implementation>), itself
a compact port of Troy Sobotka's AgX display transform. Licensed under the
MIT License:

> Permission is hereby granted, free of charge, to any person obtaining a
> copy of this software and associated documentation files (the "Software"),
> to deal in the Software without restriction, including without limitation
> the rights to use, copy, modify, merge, publish, distribute, sublicense,
> and/or sell copies of the Software, and to permit persons to whom the
> Software is furnished to do so, subject to the following conditions: The
> above copyright notice and this permission notice shall be included in
> all copies or substantial portions of the Software.
>
> THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
> IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
> FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL
> THE AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
> LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING
> FROM, OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER
> DEALINGS IN THE SOFTWARE.

The transcription is behaviour-preserving (tables and coefficients verbatim;
output convention adjusted to the linear-output/`B8G8R8A8_SRGB`-swapchain
pairing documented in the shader header).

## FFmpeg (WMA v2 decoder)

The xWMA audio path links FFmpeg 9.1's `wmav2` decoder, and the parts of
`libavcodec` and `libavutil` it needs, statically. Those libraries are licensed
under the **GNU Lesser General Public License, version 2.1 or later**; FFmpeg
contributors hold the copyright, as stated in the source headers.

**The decoder is modified** to return one codec frame per call and to reset its
state on flush.

- Licence text: [`third_party/ffmpeg/COPYING.LGPLv2.1`](third_party/ffmpeg/COPYING.LGPLv2.1)
- FFmpeg's licence notice: [`third_party/ffmpeg/LICENSE.md`](third_party/ffmpeg/LICENSE.md)
- Source release, changes, build settings and how to relink:
  [`third_party/ffmpeg/PATCHES.md`](third_party/ffmpeg/PATCHES.md)

## Champollion (Papyrus `.pex` reader and decompiler)

Parts of [`crates/pex`](crates/pex) are a Rust port of
[Champollion](https://github.com/Orvid/Champollion): the `.pex` reader, data
model and opcode table, the decompiler, and the event name list. Champollion is
Copyright (c) 2022 Nikita Lita, (c) 2015 Orvid King and (c) 2013 Paul-Henry
Perrin, and is licensed under the **GNU Lesser General Public License, version
3**. The ported parts remain under that licence, not under ByroRedux's MIT
licence. `crates/pex` is compiled into the engine binary.

**The port is modified:** it is rewritten in Rust and builds ByroRedux's Papyrus
syntax tree instead of writing `.psc` text.

- LGPL 3: [`third_party/champollion/COPYING.LESSER`](third_party/champollion/COPYING.LESSER)
- GPL 3, which the LGPL 3 builds on: [`third_party/champollion/COPYING`](third_party/champollion/COPYING)

## Ruffle

The Flash/Scaleform menus run on [Ruffle](https://github.com/ruffle-rs/ruffle),
Copyright (c) 2018-2022 Ruffle LLC and Ruffle contributors, licensed under the
MIT License or the Apache License 2.0, at your option. Three of its crates are
vendored **with modifications**; see
[`third_party/ruffle/PATCHES.md`](third_party/ruffle/PATCHES.md). The licence
text is in [`third_party/ruffle/LICENSE.md`](third_party/ruffle/LICENSE.md).

## Noto Sans

The UI's fallback font, Noto Sans Regular and Bold, is embedded in the engine.
Copyright 2022 The Noto Project Authors, licensed under the SIL Open Font
License 1.1: [`assets/fonts/noto-sans/OFL.txt`](assets/fonts/noto-sans/OFL.txt).

## nif.xml (repository only)

[`docs/legacy/nif.xml`](docs/legacy/nif.xml) is niftools'
[nifxml](https://github.com/niftools/nifxml) format description, an unmodified
reference copy under the GNU General Public License 3.0:
[`docs/legacy/nif.xml.LICENSE`](docs/legacy/nif.xml.LICENSE). It is not compiled
into or shipped with the binaries.
