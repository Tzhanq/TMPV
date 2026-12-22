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

![Middle-click borderless playback](archive/csharp-wpf/docs/images/borderless-playback.svg)

*Middle-click borderless playback: only the video remains.*

![Opens scaled proportionally with no black bars](archive/csharp-wpf/docs/images/normal-playback-no-black-bars.svg)

*After opening a video, the player scales proportionally with no black bars.*

![Set an image as the player background](archive/csharp-wpf/docs/images/background-image-skin.svg)

*Set an image as the player background: use your favourite image as the player background skin, with the top bar, bottom bar and playlist over it.*

![Shortcut settings: multiple keys per function](archive/csharp-wpf/docs/images/shortcut-settings.svg)

*Shortcut settings: one function can have multiple keys, any of them triggers it.*

![Export current frame settings](archive/csharp-wpf/docs/images/export-frame-settings.svg)

*Export current frame: not only saves to the user-set location (current user's Desktop by default, location changeable), but also saves to the clipboard at the same time, ready to paste; PNG/JPG, at original resolution and quality.*

![Mouse settings](archive/csharp-wpf/docs/images/mouse-settings.svg)

*Mouse settings: left-click pause/play, double-click fullscreen, middle-click borderless, side buttons previous/next, customizable wheel combos.*

![Playback settings](archive/csharp-wpf/docs/images/playback-settings.svg)

*Playback settings: regular speed, long-press speed, trigger time, playback mode, open mode, audio output device, resume, recent playback, aspect-follows-video and other toggles.*

![Appearance settings](archive/csharp-wpf/docs/images/appearance-settings.svg)

*Appearance settings: language, theme mode, theme colour, overall transparency, background image skin, UI style, window position.*

![Media details](archive/csharp-wpf/docs/images/media-details.svg)

*Media details: file, size, duration, container, file modified time, video input info, video output info, audio and subtitles at a glance.*

![Tab media info overlay](archive/csharp-wpf/docs/images/media-info-overlay.svg)

*Press Tab to overlay media info at the top-left of the picture; press again to hide it.*

Lightweight interface, smoothness first. Interface language can be switched between 中文 and English in Settings > Appearance.

## Tech

- Playback core: libmpv (MPV); decoding is not reinvented.
- New version: Rust + GPUI, native video layer below a transparent UI, smoothness first.
- Old version: C# WPF shell + libmpv, archived.
- License: MIT (see [LICENSE](LICENSE)); libmpv is distributed under its own license, see THIRD-PARTY-NOTICES.md.
