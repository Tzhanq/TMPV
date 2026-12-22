<p align="center"><img src="archive/csharp-wpf/src/TMPV/Assets/icon.svg" width="96" height="96" alt="TMPV icon"></p>

# TMPV

<p align="center"><a href="README.md">中文</a> &nbsp;|&nbsp; <b>English</b></p>

<p align="center">📧 Contact: <a href="mailto:tzhanq@126.com">tzhanq@126.com</a></p>

> [!WARNING]
> **⚠ Note:** TMPV is being rewritten in Rust and the new version is not finished yet. The downloadable, usable release is the old C# version v1.0.0. It works fine for everyday use but still has many small bugs. Only Windows 64-bit has been tested; other platforms and architectures are untested.

> [!WARNING]
> **⚠ Note:** Any bug in the old player can be resolved by right-clicking to close the player.

> [!IMPORTANT]
> **ⓘ Maintainers wanted:** The author maintains this project only occasionally, possibly with long gaps. Contributions are welcome: fork and open a Pull Request, or email tzhanq@126.com to be added as a collaborator.

## Download (old version, confirmed release)

Please download the confirmed release first: [TMPV v1.0.0 Releases](https://github.com/Tzhanq/TMPV/releases/tag/v1.0.0) (Windows x64 tested; 32-bit and ARM64 installers/portable zips also available, untested).

The old version needs the Microsoft .NET 8 Desktop Runtime: https://dotnet.microsoft.com/en-us/download/dotnet/8.0

Old source code is archived in [`archive/csharp-wpf/`](archive/csharp-wpf/) and no longer maintained.

## Rust rewrite (in development)

TMPV is being rewritten with **Rust + GPUI + libmpv**, aiming for absolute smoothness and speed, with as much cross-platform coverage as possible (Windows / Linux / macOS). Source lives in [`rust/`](rust/).

Current status (2026-12-22):

- Modular architecture skeleton done: core logic, libmpv wrapper, platform layer and GPUI UI are separate;
- Verified locally on Linux: build, smoke test, 15 unit tests and lint all green;
- Windows CI build verified: compiles, libmpv loads, clean exit;
- Video display and window effects (borderless/fullscreen) are still in development — **the new version is not usable as a player yet**, please download the old version above.

## Introduction

A lightweight MPV-based player with TikTok & Bilibili-style long-press speed control, borderless video playback, and screenshot-to-clipboard. Fast, smooth, and responsive.

Features implemented in the old version and being rebuilt to the same spec in Rust:

- **Auto-fit without black bars** for any aspect ratio;
- **Long-press speed** (release to restore), separate from regular speed;
- **Middle-click borderless video playback**;
- **Screenshot to clipboard** at original quality, plus frame export;
- **Seek-bar thumbnail preview**;
- **Multiple key bindings per action** (e.g. A and ← both seek back);
- **Previous/next frame** stepping;
- Playlist, fullscreen, zoom/pan/rotate, volume boost to 500, Tab media overlay, subtitles/audio tracks, day/night themes, background image skin, overall transparency, full settings.

Old-version feature images are in [`archive/csharp-wpf/docs/images/`](archive/csharp-wpf/docs/images/).

## Tech

- Playback core: libmpv (MPV); decoding is not reinvented.
- New version: Rust + GPUI, native video layer below a transparent UI, smoothness first.
- Old version: C# WPF shell + libmpv, archived.
- License: MIT (see [LICENSE](LICENSE)); libmpv is distributed under its own license, see THIRD-PARTY-NOTICES.md.
