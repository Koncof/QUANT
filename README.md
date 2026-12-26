<h1 align="center">QUANT-v2</h1>
<p align="center">Record game clips, translate chat and connect your phone.<br><b>145 tools in one Windows app.</b><br>Linux beta available.<b></b></p>

> [!IMPORTANT]
> **This is QUANT-v2, a modified version of [QUANT](https://github.com/noqter/QUANT) 1.24.1 by noqter.** It is not an official release and it was made with the help of AI. It has 42 more tools with over 600 actions for documents, calculations, development and files.
>
> - **No ready-made download yet.** Build QUANT-v2 from source on [Linux](docs/linux.md#build) or [Windows](docs/build.md), or [let an AI assistant install it](#install-with-ai). The green button below downloads the original QUANT without these changes.
> - **AI models are not included.** Remove background does not work until you download its model. See [AI models](#ai-models).
> - **Tested on Linux (Fedora).** The Windows version compiles, but nobody has run it yet.
> - **Updates come from the original QUANT.** On Windows, **Update now** installs the original app, not QUANT-v2.
> - **Please do not report QUANT-v2 problems to noqter**, unless they also happen in the original QUANT. The report button in the Windows app opens the original project too.

<p align="center"><img src="docs/quant-v2.png" alt="QUANT-v2 with the new Documents category" width="80%"></p>

<p align="center">
  <a href="https://github.com/noqter/QUANT/releases/latest"><img alt="Latest release of the original QUANT" src="https://img.shields.io/github/v/release/noqter/QUANT?style=flat-square&amp;label=Original%20QUANT&amp;labelColor=19191d&amp;color=60e5a0"></a>
  <img alt="Windows 10 and 11 x64" src="https://img.shields.io/badge/Windows_10_%2F_11-x64-79b8ff?style=flat-square&amp;labelColor=19191d">
  <img alt="Linux x64 beta" src="https://img.shields.io/badge/Linux-x64_beta-79b8ff?style=flat-square&amp;labelColor=19191d">
</p>

<p align="center">
  <a href="https://github.com/noqter/QUANT/releases/latest/download/QUANT-Setup.exe"><img alt="Download the original QUANT for Windows" src="https://img.shields.io/badge/Download_original_QUANT-60e5a0?style=for-the-badge&amp;logo=github&amp;logoColor=101014"></a><br>
  <a href="https://github.com/noqter/QUANT/releases/latest/download/QUANT-Setup.msi">Original offline installer</a> · <a href="https://github.com/noqter/QUANT/releases/latest">Release notes</a><br>
  <a href="https://github.com/Koncof/QUANT/archive/refs/heads/main.zip">QUANT-v2 source ZIP</a> · <a href="docs/build.md">Build from source</a> · <a href="LICENSE">MIT license</a>
</p>

## Install with AI

Don't want to do it by hand? Copy this prompt into [Claude Code](https://claude.com/claude-code) or another AI assistant that can run commands on your computer. It asks you before it installs anything.

```text
Install QUANT-v2 on my computer from https://github.com/Koncof/QUANT. I am not a programmer, so explain each step in simple words and reply in my language.

Rules:
- Before you start, tell me what you will download, how big it is and where you will put it. Wait for my OK.
- Ask me before every command that needs administrator rights (sudo). I type my password myself.
- Do not delete or overwrite my files or the original QUANT if I have it. If a step fails, show me the error and stop guessing.

First check my system. QUANT-v2 needs 64-bit Linux or 64-bit Windows 10/11. If I have something else, tell me it will not work and stop.

Linux:
1. Make sure I have git, curl, a C/C++ compiler, pkg-config and Rust 1.98 or newer (from https://rustup.rs). On Debian or Ubuntu also install: libasound2-dev libxkbcommon-dev libgl1-mesa-dev libegl1-mesa-dev libwayland-dev libx11-dev. On other systems find the matching packages. On Fedora Silverblue, Kinoite and similar, build inside a toolbox of the same version as my system.
2. Run: git clone --depth 1 https://github.com/Koncof/QUANT.git ~/src/QUANT-v2
3. In that folder run: cargo build --locked --release --bin quant-linux
4. Copy target/release/quant-linux, LICENSE and THIRD_PARTY.md to ~/.local/share/QUANT-v2/. Copy ui/mark.png there as quant-v2.png.
5. For Remove background, put two files into ~/.local/share/QUANT/tools/. Keep any that are already there and match.
   - u2netp.onnx from https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx
     SHA-256: 309c8469258dda742793dce0ebea8e6dd393174f89934733ecc8b14c76f4ddd8
   - libonnxruntime.so, which is lib/libonnxruntime.so.1.20.1 renamed, from https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-linux-x64-1.20.1.tgz
     SHA-256: a5faaf78a37590d3fe640f887620e74f6022d34550172b91ad2131bf0ad77d64
   If a checksum does not match, do not use the file and tell me.
6. Install ffmpeg, yt-dlp and Node.js from my system packages. Most video, audio and download tools need them. Offer tesseract (reading text from pictures) and espeak-ng (reading aloud) as optional.
7. Create ~/.local/share/applications/quant-v2.desktop with the name QUANT-v2, full paths to the program and icon, and StartupWMClass=quant-linux. Ask if I also want an icon on the desktop.
8. Run ~/.local/share/QUANT-v2/quant-linux --check-package. It should end with "QUANT package OK (145 tools)". If something is missing, explain what it affects.

Windows (nobody has run this version on Windows yet, tell me that first):
1. Follow docs/build.md in the repository: git, Rust 1.98 or newer, and Visual Studio Build Tools with "Desktop development with C++" and the Windows SDK.
2. Clone the repository into a new folder QUANT-v2 in my user folder and run sestavit.ps1 there. It creates QUANT.exe.
3. The helper files and the AI model come from the original QUANT 1.24.1: https://github.com/noqter/QUANT/releases/tag/v1.24.1. If I agree to install it, run restore-tools.ps1 -Installed in the QUANT-v2 folder. It checks every file.
4. Close the original QUANT before you start QUANT-v2. Warn me not to use "Update now" in QUANT-v2, because it installs the original app.

When you finish, start QUANT-v2, tell me where it is, how to open it next time and how to remove it. Then offer to delete the build folder "target", which takes about 2 GB.
```

## AI models

| Used by | What you need | Size | License | How to get it |
| --- | --- | --- | --- | --- |
| Remove background | `u2netp.onnx`, a small version of [U-2-Net](https://github.com/xuebinqin/U-2-Net) | 4.6 MB | Apache-2.0 | [Download from rembg](https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx) |
| Remove background, Voice Split | ONNX Runtime 1.20.1, the library that runs the models | 6 MB (Linux), 66 MB (Windows) | MIT | [Linux](https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-linux-x64-1.20.1.tgz) · [Windows](https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-win-x64-1.20.1.zip) |
| Voice Split | [Spleeter](https://github.com/deezer/spleeter) | about 49 MB | MIT | QUANT downloads it on first use |

These are the recommended models, the same ones the original QUANT uses. They are small and need no special graphics card. Speed on older computers has not been measured. AI Voice Changer can also connect to your own w-okada server, which you set up separately.

**Windows:** put `u2netp.onnx` and `onnxruntime.dll` (from the `lib` folder of the ZIP) into the `tools` folder next to `QUANT.exe`. If you build QUANT-v2 yourself and have the original QUANT 1.24.1 installed, this copies all its runtime files, including both of these, into the project:

```powershell
.\restore-tools.ps1 -Installed
```

**Linux:** when you run it from the project folder, put `u2netp.onnx` and `libonnxruntime.so` into `tools` there. When installed elsewhere, use `~/.local/share/QUANT/tools`:

```sh
mkdir -p ~/.local/share/QUANT/tools
cd ~/.local/share/QUANT/tools
curl -fLO https://github.com/danielgatis/rembg/releases/download/v0.0.0/u2netp.onnx
curl -fL https://github.com/microsoft/onnxruntime/releases/download/v1.20.1/onnxruntime-linux-x64-1.20.1.tgz | tar xzO onnxruntime-linux-x64-1.20.1/lib/libonnxruntime.so.1.20.1 > libonnxruntime.so
```

QUANT-v2 is under the same [MIT license](LICENSE) as QUANT. The models and libraries keep their own licenses, listed in the table and in [THIRD_PARTY.md](THIRD_PARTY.md).

## One app, two layouts

Press <kbd>Ctrl</kbd> + <kbd>M</kbd> to switch at any time. Both layouts include all 145 tools.

<table>
  <tr>
    <th width="36%">Compact</th>
    <th width="64%">Expanded</th>
  </tr>
  <tr>
    <td valign="top">Drag a corner to make the window narrow. You get a short list to keep beside your game.</td>
    <td valign="top">Make the window wider to browse tools in two columns with descriptions.</td>
  </tr>
  <tr>
    <td align="center" valign="top"><a href="docs/menu-compact.png"><img src="docs/menu-compact.png" alt="Narrow QUANT menu with a single list" width="100%"></a></td>
    <td align="center" valign="top"><a href="docs/menu.png"><img src="docs/menu.png" alt="Wide QUANT menu with two columns" width="100%"></a></td>
  </tr>
</table>

## Inside QUANT

Select a screenshot for a closer look. These previews use demo data.

<table>
  <tr>
    <td width="50%" valign="top"><a href="docs/tools/clipping.png"><img width="100%" src="docs/tools/clipping.png" alt="QUANT Clipping window"></a><br><b>Clipping</b><br>Save the last seconds of gameplay with a hotkey.</td>
    <td width="50%" valign="top"><a href="docs/tools/display.png"><img width="100%" src="docs/tools/display.png" alt="QUANT Display colour window"></a><br><b>Display colour</b><br>Bring out shadow detail and save a profile for each game.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><a href="docs/tools/mixer.png"><img width="100%" src="docs/tools/mixer.png" alt="QUANT App mixer window"></a><br><b>App mixer</b><br>Balance voice chat, music and game audio separately.</td>
    <td width="50%" valign="top"><a href="docs/tools/translate.png"><img width="100%" src="docs/tools/translate.png" alt="QUANT Live Translator window"></a><br><b>Live Translator</b><br>Translate chat on screen or write a reply in another language.</td>
  </tr>
  <tr>
    <td width="50%" valign="top"><a href="docs/tools/disk.png"><img width="100%" src="docs/tools/disk.png" alt="QUANT Disk map window"></a><br><b>Disk map</b><br>Find large folders and see what takes up space.</td>
    <td width="50%" valign="top"><a href="docs/tools/sorter.png"><img width="100%" src="docs/tools/sorter.png" alt="QUANT Auto Sorter window"></a><br><b>Auto Sorter</b><br>Preview where files will go before moving them.</td>
  </tr>
</table>

<details>
<summary><b>Explore all 145 tools & screenshots</b></summary>

Select any tool name to see its window.

| Category | Screenshot links |
| --- | --- |
| **Recording & video** (16) | Fit · Reframe · [Recording](docs/tools/capture.png) · [Clipping](docs/tools/clipping.png) · [Mega Converter](docs/tools/mega.png) · [Video frame](docs/tools/frame.png) · [Video to GIF](docs/tools/gif.png) · [Mute video](docs/tools/mute.png) · [Compress video](docs/tools/compress.png) · [Video speed](docs/tools/speed.png) · [Frame rate](docs/tools/fps.png) · [Video size](docs/tools/vsize.png) · [Rotate video](docs/tools/turn.png) · [Video crop](docs/tools/vcrop.png) · [Loop video](docs/tools/repeat.png) · [Convert to MP4](docs/tools/mp4.png) |
| **Audio & voice** (14) | Voice Split · Record Voice · [Microphone](docs/tools/microphone.png) · [App mixer](docs/tools/mixer.png) · [AI Voice Changer](docs/tools/voice.png) · [Audio volume](docs/tools/volume.png) · [Extract audio](docs/tools/extract.png) · [Normalize audio](docs/tools/normalize.png) · [Reduce noise](docs/tools/denoise.png) · [Mono audio](docs/tools/mono.png) · [Audio speed](docs/tools/tempo.png) · [Bass boost](docs/tools/bass.png) · [Fade in](docs/tools/fade.png) · [Shorten pauses](docs/tools/silence.png) |
| **Phone & sharing** (8) | [Phone transfer](docs/tools/phone.png) · [File link](docs/tools/filelink.png) · [Virtual Microphone](docs/tools/wifimic.png) · [Virtual Camera](docs/tools/wificam.png) · [Remote Touchpad](docs/tools/touchpad.png) · [Universal Clipboard](docs/tools/clipboard.png) · [Virtual Display](docs/tools/second.png) · [Wi-Fi Speaker](docs/tools/speaker.png) |
| **Screen & colour** (10) | Screenshot · [Display colour](docs/tools/display.png) · [Live OCR](docs/tools/ocr.png) · [Live Translator](docs/tools/translate.png) · [Color Finder](docs/tools/finder.png) · [Photo palette](docs/tools/palette.png) · [Color contrast](docs/tools/contrast.png) · [Color shades](docs/tools/shades.png) · [Gradient maker](docs/tools/gradient.png) · [Color picker](docs/tools/color.png) |
| **Photos & images** (13) | [Image info](docs/tools/imageinfo.png) · [Rotate image](docs/tools/rotate.png) · [Remove background](docs/tools/cutout.png) · [Convert image](docs/tools/convert.png) · [Resize image](docs/tools/resize.png) · [Crop image](docs/tools/crop.png) · [Photo filters](docs/tools/effects.png) · [Blur image](docs/tools/blur.png) · [JPEG compression](docs/tools/jpeg.png) · [Pixelate](docs/tools/pixel.png) · [Sharpen](docs/tools/sharpen.png) · [Round avatar](docs/tools/avatar.png) · [White border](docs/tools/border.png) |
| **Online media** (16) | Streamable → MP4 / MP3 · Dailymotion → MP4 / MP3 · X (Twitter) → MP4 / MP3 · Instagram → MP4 · Instagram → MP3 · [YouTube → MP4](docs/tools/ytvideo.png) · [YouTube → MP3](docs/tools/ytaudio.png) · [TikTok → MP4](docs/tools/tiktokvideo.png) · [TikTok → MP3](docs/tools/tiktokaudio.png) · [Twitch → MP4](docs/tools/twitchvideo.png) · [Twitch → MP3](docs/tools/twitchaudio.png) · [Kick → MP4](docs/tools/kickvideo.png) · [Kick → MP3](docs/tools/kickaudio.png) |
| **Files & automation** (8) | Internet speed · Limiter · Duplicate · Restore · [Disk map](docs/tools/disk.png) · [Uninstaller](docs/tools/uninstall.png) · [Auto Sorter](docs/tools/sorter.png) · [Auto clicker](docs/tools/clicker.png) |
| **Documents** (13) | Documents & PDF · Edit PDF · PDF redaction and review · PDF conversion · Excel, Word and PDF · Invoices and papers · Letters, cards, IBAN · Saved emails · Plans and budget · Join and sum up tables · Social posts · Web previews and SEO · Emoji, typing and banners |
| **Pictures, more** (4) | Picture editor · Effects and drawing · Colours and palettes · Picture sizes and print |
| **Sound & video, more** (2) | Sound and video editing · Tuner, piano, metronome |
| **Numbers** (9) | Finance · Unit converter · Dates and hours · Maths · Health and exercise · Dice, coins and teams · Statistics · Charts · Time zones and countdown |
| **Developers** (8) | Code formatter · Regular expressions · Encoding and tokens · Networks and HTTP · Links and web · XML, TOML, INI, GPX · Git, cron and Docker · CSS looks |
| **Files & security** (5) | Files and archives · Security check · File inspector · GZIP and locked pages · QR and barcodes |
| **Text & developer tools** (12) | Edit text · Tables & JSON · Markdown · [Word count](docs/tools/count.png) · [Letter case](docs/tools/case.png) · [Clean lines](docs/tools/lines.png) · [JSON formatter](docs/tools/json.png) · [Base64](docs/tools/b64.png) · [URL encoding](docs/tools/urlencode.png) · [Password maker](docs/tools/password.png) · [UUID generator](docs/tools/uuid.png) · [Unix time](docs/tools/epoch.png) |
| **Everyday utilities** (7) | Anti screen share · Symbol library · [Data size](docs/tools/units.png) · [Percentages](docs/tools/percent.png) · [Stopwatch](docs/tools/watch.png) · [Countdown](docs/tools/countdown.png) · [Random picker](docs/tools/draw.png) |

</details>

Many tools hold more actions, together over 600. Search finds each of them by name: type `VAT`, `signature` or `mortgage` and open it directly. These tools work offline and never change the original file, except for renaming files.

## First launch

Run **QUANT-Setup.exe**, then open **QUANT** from Start. Press <kbd>Ctrl</kbd> + <kbd>K</kbd> to find a tool. Select its star to pin it to **Favorites**.

> [!TIP]
> QUANT buffers clips in the background by default. To turn this off, go to **Settings → General → Auto-start clips**.

<details>
<summary><b>How do I update QUANT?</b></summary>

Save any clips you want to keep, then select **Update now** when prompted. QUANT verifies the download and closes for installation. Reopen it from Start. You can also use **Settings → General → Check now**.

</details>

## Linux (beta)

The Linux build is new and has mostly been tested on Arch, so expect rough edges and please report them. `quant-linux` has the same tools except Anti screen share, with native back-ends for PipeWire/PulseAudio, Wayland and X11.

[Download the AppImage of the original QUANT](https://github.com/noqter/QUANT/releases/latest/download/QUANT-Linux-x86_64.AppImage), then run:

```sh
chmod +x QUANT-Linux-x86_64.AppImage
./QUANT-Linux-x86_64.AppImage
```

It needs `ffmpeg`, `yt-dlp` and `node` from your system for most tools. To build QUANT-v2 yourself, you need Rust 1.98 or newer and the packages from the [Linux guide](docs/linux.md#build):

```sh
cargo build --release --bin quant-linux
./target/release/quant-linux
```

See the [Linux guide](docs/linux.md) for the AppImage, the system packages each tool needs and the limits on GNOME and KDE.

## Source code

QUANT is open source under the [MIT license](LICENSE). Download the [QUANT-v2 source ZIP](https://github.com/Koncof/QUANT/archive/refs/heads/main.zip) or clone the repository.

```sh
git clone https://github.com/Koncof/QUANT.git
```

The [Windows build guide](docs/build.md) covers compilation, testing and packaging. The app is in [src](src), the Windows capture and networking code in [src/native](src/native), and the interface resources and Node.js helpers in [ui](ui). Third-party components retain their [own licenses](THIRD_PARTY.md).

[Czech guide](docs/guide-cs.md) · [MCP setup](docs/mcp.md) · [Report an issue in the original QUANT](https://github.com/noqter/QUANT/issues)

Some tools depend on Windows media features, drivers or external services.

---

<p align="center"><a href="https://github.com/topics/windows-tools">#windows-tools</a> &nbsp; <a href="https://github.com/topics/screen-recorder">#screen-recorder</a> &nbsp; <a href="https://github.com/topics/game-clips">#game-clips</a> &nbsp; <a href="https://github.com/topics/ocr">#ocr</a> &nbsp; <a href="https://github.com/topics/screen-translator">#screen-translator</a> &nbsp; <a href="https://github.com/topics/audio-mixer">#audio-mixer</a> &nbsp; <a href="https://github.com/topics/video-converter">#video-converter</a></p>
