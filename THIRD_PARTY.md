# Third-party components

The MIT license in the project root covers original QUANT code. Third-party components keep their own licenses and copyright notices.

## Included source

- The modified copy of eframe 0.31.1 is in [vendor/eframe](https://github.com/noqter/QUANT/tree/main/vendor/eframe) with its [MIT notice](https://github.com/noqter/QUANT/blob/main/vendor/eframe/LICENSE-MIT).
- NVIDIA's [NVENC API header](https://github.com/noqter/QUANT/blob/main/src/native/nvEncodeAPI.h) contains its permission notice at the top of the file.
- Rules, test cases and lists of the document, number, developer, picture, sound and file tools are based on [Open Jellykit](https://github.com/OpenJellyKit/openjellykit), Copyright (c) 2026 Open Jellykit contributors, used under the [MIT license](https://github.com/noqter/QUANT/blob/main/src/text_edit/LICENSE-OPEN-JELLYKIT). This covers `text_edit`, `data_edit`, `markdown`, `pdf_edit`, `pdf_plus`, `pdf_export`, `calculate`, `calc_plus`, `code_tools`, `code_plus`, `css_design`, `design_plus`, `paperwork`, `office_files`, `data_plus`, `clock_tools`, `web_texts`, `social_plus`, `handy`, `file_tools`, `file_inspect`, `security_check`, `image_edit`, `image_plus`, `media_edit`, `qr_codes` and `sound_lab` in [src](https://github.com/noqter/QUANT/tree/main/src).
- [Cargo.lock](https://github.com/noqter/QUANT/blob/main/Cargo.lock) pins Rust dependencies. Run `cargo metadata --locked --format-version 1` for their declared licenses and upstream repositories. All of them can be used under permissive terms (MIT, Apache-2.0, BSD, ISC, Zlib, 0BSD, Unicode or similar). `self_cell` and `r-efi`, which also offer the GPL or LGPL, are used under Apache-2.0 and MIT.

The new tools use these libraries directly:

| Library | Used for | License |
| --- | --- | --- |
| lopdf | reading and writing PDF | MIT |
| hayro | drawing PDF pages without Poppler | Apache-2.0 or MIT |
| oxc | JavaScript and TypeScript | MIT |
| calamine, cfb, mailparse, roxmltree, zip, flate2, crc32fast | documents, emails and archives | MIT, 0BSD or Apache-2.0 |
| sxd-document, sxd-xpath | XPath in XML | MIT |
| taffy, svgtypes, resvg | layout and colours of the CSS preview and pictures in PDF | MIT or Apache-2.0 |
| pulldown-cmark, serde_yaml_ng, toml, json5, regex, semver, shlex | text and data formats | MIT or Apache-2.0 |
| aes-gcm, chacha20poly1305, argon2, bcrypt, blake2, hmac, md-5, sha1, sha1_smol, subtle, zeroize | encryption and checksums | MIT, Apache-2.0 or BSD-3-Clause |
| rsa, ed25519-dalek, ssh-key, x509-parser | keys and certificates | MIT, Apache-2.0 or BSD-3-Clause |
| barcoders, rqrr | bar codes and QR codes | MIT, Apache-2.0 and ISC |
| chrono-tz, encoding_rs, idna, http, unicode-normalization, unicode-segmentation | time zones, encodings and addresses | MIT, Apache-2.0, BSD-3-Clause and Unicode-3.0 |

The lists of time zones in `chrono-tz` come from the public domain IANA database. `hayro` contains the Foxit fonts of PDFium for the 14 standard PDF fonts (BSD-3-Clause).

## Runtime components

The Windows package includes license files in the tools directory for FFmpeg, Node.js, yt-dlp, ONNX Runtime and nnnoiseless. Copies are in the [source repository](https://github.com/noqter/QUANT/tree/main/tools). The Microsoft Visual C++ runtime, U-2-Net model and other third-party files remain subject to their own terms.

On Linux, reading aloud runs [eSpeak NG](https://github.com/espeak-ng/espeak-ng) (GPL-3.0-or-later) and receipts are read by [Tesseract](https://github.com/tesseract-ocr/tesseract) (Apache-2.0) when the system has them. QUANT contains neither.

Some features fetch additional components on first use, including [WinDivert](https://github.com/basil00/WinDivert/releases/tag/v2.2.2) and [Spleeter models](https://github.com/k2-fsa/sherpa-onnx/releases/tag/source-separation-models). Review the applicable upstream terms before redistributing these components.
