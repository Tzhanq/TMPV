<p align="center"><img src="src/TMPV/Assets/icon.svg" width="96" height="96" alt="TMPV 图标"></p>

# TMPV

<p align="center"><a href="README.md">中文</a> &nbsp;|&nbsp; <b>English</b></p>

<p align="center">📧 联系邮箱 / Contact: <a href="mailto:tzhanq@126.com">tzhanq@126.com</a></p>

<p align="center">
  <img src="https://lf1-cdn-tos.bytegoofy.com/goofy/ies/douyin_web/public/favicon.ico" width="32" height="32" alt="TikTok icon"> <b>TikTok</b> long-press speed · release to restore
  &nbsp;&nbsp;&nbsp;
  <img src="https://www.bilibili.com/favicon.ico" width="32" height="32" alt="Bilibili icon"> <b>Bilibili</b> long-press speed · release to restore
</p>

> [!WARNING]
> **⚠ Note:** It no longer affects normal everyday use, but this player still has many small bugs. Middle-click borderless playback is implemented, but clicking too fast or operating too frequently may cause small problems. Mainly the UI may still need some tuning, and strange bugs may occasionally appear. Hopefully some experts can help optimize it. So far it has only been tested on 64-bit Windows; other platforms and architectures have not been tested yet.

> [!WARNING]
> **⚠ Note:** Any bug that appears in the player can be solved by right-clicking to close the player.

> [!IMPORTANT]
> **ⓘ Maintainer wanted:** The author no longer maintains this project. Maintainers are welcome to take over and keep improving it: fork it and open a Pull Request, or email tzhanq@126.com and I will add you as a collaborator so you can maintain this repository directly with your own account — no need to log in to mine.

## Download

Please download this confirmed release first: [TMPV v1.0.0 Releases](https://github.com/Tzhanq/TMPV/releases/tag/v1.0.0) (Windows x64 tested; 32-bit `TMPV-Setup-win-x86.exe` / `TMPV-win-x86.zip` and ARM64 `TMPV-Setup-win-arm64.exe` / `TMPV-win-arm64.zip` also provided, untested. Each architecture has an installer and a portable archive).

TMPV needs the Microsoft .NET 8 Desktop Runtime matching the downloaded architecture (x64 / x86 / ARM64). If it is not installed, download it from the official Microsoft page: https://dotnet.microsoft.com/en-us/download/dotnet/8.0 (choose .NET Desktop Runtime, Windows, matching architecture). No Linux build yet: the current UI uses Windows-only technology; Linux requires a UI-layer rewrite.

## English Introduction

A custom player based on MPV that recreates TikTok and Bilibili's long-press speed playback controls. Screenshot the video frame with a shortcut, save it to the clipboard, and paste it directly. Fast, smooth, and responsive.

TMPV is built on the MPV playback engine without major changes to the core, adding only the features that are truly needed:

- **Opens videos scaled proportionally with no black bars**: the player automatically scales to each video's own size and aspect ratio so the picture fits exactly with no extra black bars — landscape, portrait and uncommon ratios alike.
- **TikTok / Bilibili long-press speed**: hold for speed playback, release to restore; regular speed and long-press speed are separate settings.
- **Middle-click borderless mode**: one middle-click leaves only the video; click again to restore the borders and playlist.
- **Player background image**: set your own picture as the player background, or clear it to return to the solid theme.
- **Overall transparency**: the main window and video area become transparent together while text and icons stay clear.
- **Screenshot to clipboard / export current frame**: Ctrl+C copies the current frame at original quality to the clipboard for direct pasting; exporting the current frame not only saves it to the user-set location (current user's Desktop by default, changeable), but also saves it to the clipboard at the same time, ready to paste.
- **Seek-bar thumbnail previews**: moving the mouse over the seek bar shows the thumbnail and time at that position in real time.
- **Multiple shortcut keys per function**: one function can be bound to several keys and any of them triggers it — for example rewind on both A and ←, forward on both D and →; each key has its own chip to add, delete or re-record.
- **Previous frame / next frame**: step the picture one frame at a time, forward or back, to find the exact frame for screenshots or see action details clearly.
- **One-click day/night theme in the top bar**: the sun/moon icon in the player's top bar switches between day and night themes instantly, no need to open settings.
- Plus a right-side playlist, fullscreen, picture zoom/drag/rotation, volume boost up to 500, Tab media info, subtitles and audio tracks, and complete settings.

![Middle-click borderless playback](docs/images/borderless-playback.svg)

*Middle-click borderless playback: only the video remains.*

![Opens scaled proportionally with no black bars](docs/images/normal-playback-no-black-bars.svg)

*After opening a video, the player scales proportionally with no black bars.*

![Set an image as the player background](docs/images/background-image-skin.svg)

*Set an image as the player background: use your favourite image as the player background skin, with the top bar, bottom bar and playlist over it.*

![Shortcut settings: multiple keys per function](docs/images/shortcut-settings.svg)

*Shortcut settings: one function can have multiple keys, any of them triggers it.*

![Export current frame settings](docs/images/export-frame-settings.svg)

*Export current frame: not only saves to the user-set location (current user's Desktop by default, location changeable), but also saves to the clipboard at the same time, ready to paste; PNG/JPG, at original resolution and quality.*

![Mouse settings](docs/images/mouse-settings.svg)

*Mouse settings: left-click pause/play, double-click fullscreen, middle-click borderless, side buttons previous/next, customizable wheel combos.*

![Playback settings](docs/images/playback-settings.svg)

*Playback settings: regular speed, long-press speed, trigger time, playback mode, open mode, audio output device, resume, recent playback, aspect-follows-video and other toggles.*

![Appearance settings](docs/images/appearance-settings.svg)

*Appearance settings: language, theme mode, theme colour, overall transparency, background image skin, UI style, window position.*

![Media details](docs/images/media-details.svg)

*Media details: file, size, duration, container, file modified time, video input info, video output info, audio and subtitles at a glance.*

![Tab media info overlay](docs/images/media-info-overlay.svg)

*Press Tab to overlay media info at the top-left of the picture; press again to hide it.*

Lightweight interface, smoothness first. Interface language can be switched between 中文 and English in Settings > Appearance.

## Detailed Features

### 1. Playback

- Play/pause by clicking the picture, pressing Space, or using the toolbar button.
- Previous/next via toolbar, mouse side buttons, or shortcuts.
- Short-press → or D to seek forward 5s; ← or A rewinds 5s immediately on press and keeps rewinding while held. A = ← and D = → exactly.
- Frame stepping: previous frame (-1f) and next frame (+1f).
- A-B loop: set A, set B to loop that section, press again to clear.
- Four playback modes: sequential, list loop, single loop, pause at end.
- Resume position and recent playback, both switchable.
- Prevent sleep while playing and keyboard media keys, both switchable.
- Loading/buffering/error prompts and an empty state when no video is open.

### 2. Playback Speed

- Regular speed and long-press speed are two independent settings.
- Hold → or D past the trigger time (0.3s by default) for long-press speed; release restores the regular speed.
- The trigger time is adjustable in Settings.
- Regular speed options: 0.50 / 1.00 / 1.50 / 2.00 / 3.00, plus custom input.
- Regular speed stays in sync across toolbar, panel and actual playback; scrolling on the speed icon steps through the gears.
- Right-clicking speed resets it to 1.00× without locking it.
- Long-press speed can only be changed in the speed sub-page or Settings; every other speed control changes the regular speed.
- Default regular speed is 1.00×.

### 3. Seek Bar and Thumbnail Previews

- The seek bar has its own row: current time on the left, total time on the right; click the total to toggle remaining time.
- Thick seek bar; dragging seeks in real time.
- Seek-bar thumbnail previews on hover and drag, with the thumbnail centre vertically aligned to the mouse tip.
- Thumbnails are generated and cached in the background without touching main playback; on failure only the time is shown.
- The A-B loop range is shown on the seek bar.

### 4. Picture

- Ctrl + mouse wheel zooms in and out, centred on the video window's diagonal centre.
- Drag the zoomed picture with the left button; Home restores size and position.
- Every launch and every new video resets the picture to 100% centred.
- Rotate clockwise 90°, counterclockwise 90°, 180°, or restore (default Shift+R).
- Aspect ratio and crop in the right-click menu.
- Any aspect ratio is computed from the actual video size; dragging the window scales proportionally with no black bars.

### 5. Window, Fullscreen and Borderless

- When a video opens, the player scales proportionally to the video's size and actual aspect ratio so the picture fits exactly with no black bars.

- Middle-click borderless: hides the playlist first, then the top/bottom borders, leaving only the video at the same size and position; click again to restore from the record.
- In borderless mode, left-drag inside the picture drags the whole window; single click still pauses, double-click still goes fullscreen.
- In borderless mode, Ctrl + wheel zooms the window itself; Home restores.
- Double-click for fullscreen, Esc or double-click to exit; in fullscreen only the video shows, moving the mouse to the bottom pops up the seek bar and toolbar, to the right pops up the playlist, moving away hides them instantly.
- Exit Fullscreen in the right-click menu (fullscreen only).
- Window absolutely centred by default, or restore last position; single-window or multi-window opening.
- Pin on top, minimise, maximise (work area above the taskbar only), close.
- Two minimum sizes: landscape 480×300, portrait 370×584; drag any side or corner to scale proportionally.
- Every window, including Settings and media details, can be resized from all sides and corners.
- The TMPV icon shows in the taskbar and other system places.

### 6. Playlist

- Right-side playlist at full height; current item highlighted; click to switch; file name and duration shown.
- Footer buttons: Add Files (multi-select) | Open Folder (all videos in the folder) | Clear (with confirmation; removes from the list only, never deletes files).
- Remove single items from the playlist.
- Drag files or folders into the window to open them.
- Toggling the playlist never moves, refreshes, or blanks the video picture.
- Button text is always fully shown, never truncated.

### 7. Subtitles, Audio Tracks and Chapters

- Embedded subtitles, external subtitle files, or subtitles off.
- Same-name subtitle auto-loading, switchable.
- Subtitle encoding auto-detected; UTF-8 throughout.
- Audio track switching for multi-track videos.
- Subtitle delay and audio delay in the right-click menu.
- Chapter jumping when the file contains chapters; hidden otherwise.
- Audio output devices are really detected and listed by their real names.

### 8. Volume

- Volume 0–500, above 100 is boost; default volume 100.
- ↑ / ↓ tap or hold; scroll on the volume icon to adjust.
- Volume panel: actual number on top, vertical slider, speaker below; the number shown is the actual value.
- Click the speaker to mute to 0, click again to restore; the muted icon shows a cross and both volume icons stay in sync.
- Right-clicking volume resets it to 100.
- Volume and speed are remembered across launches.

### 9. Screenshot and Export

- Ctrl+C copies the current frame to the clipboard at original resolution, ready to paste.
- Exporting the current frame not only saves it as an image file to the user-set location (current user's Desktop by default, changeable in Settings), but also saves it to the clipboard at the same time, ready to paste; PNG or JPG.
- Export defaults to the current user's Desktop (resolved dynamically per machine and account) and can be changed in Settings.
- Export file names are generated automatically without overwriting.

### 10. Media Info

- Tab toggles a pure-text media-info overlay: no window, no box, playback continues.
- Media details in two aligned columns, duplicates removed:
  - File: name, size, container, duration, file modification time.
  - Video input: resolution, codec, pixel format, colour/dynamic range, frame rate, video bitrate.
  - Video output: output size, decoder, picture scaling, dropped frames, real-time bitrate.
  - Audio and subtitles: audio codec, audio tracks, subtitle tracks.
- The top bar shows the file name, resolution and decoder (hardware/software decoding shown truthfully, with automatic software fallback).
- Missing information shows “—”, never invented.

### 11. Appearance

- Day/night themes with a sun/moon toggle in the top bar, or follow the system; daytime is Apple-style white/white-grey.
- Theme colour: presets plus custom colour, blue by default.
- Background image skin: your picture as the player background, clear to restore solid colour; top bar, toolbar and playlist are semi-transparent, the video is unaffected, and the setting is remembered. Oversized images get a performance tip in Settings.
- Overall transparency: main window and video area together, text and icons stay opaque and clear.
- UI style: Win 11 ordinary rounded corners or Win 10 square corners, applied to every window, menu, popup and button.
- Interface language: 中文 / English.
- One monochrome line-icon set; hover tooltips show name and shortcut; every button looks clickable at rest.
- No non-functional UI; nothing occludes, overlaps, or truncates text.

### 12. Settings

Six categories: Appearance / Playback / Shortcuts / Mouse / Export / About.

- **Appearance**: theme mode, theme colour, background image, transparency, UI style, window position, interface language.
- **Playback**: regular speed, long-press speed, trigger time, playback mode, open mode (single/multi window), audio output device, resume, recent, remember volume/speed, same-name subtitles, prevent sleep, media keys, keyboard prompts, minimise occlusion, aspect follows video (window scales proportionally to the video, no extra black bars in landscape or portrait), file association (opens the Windows default-apps page; the final step is confirmed by the user).
- **Shortcuts**: multiple bindings per function, one chip per binding; click to re-record, ✕ to delete, + to add; single keys, modifier combos, and several single keys each triggering are all supported; conflicts highlighted in red; restore defaults. Shortcuts work only while TMPV is focused.
- **Mouse**: single/double-click actions, side-button actions, wheel combos (wheel / Ctrl+wheel / Shift+wheel / Alt+wheel, each none/zoom/volume), middle-click borderless.
- **Export**: save location, image format.
- **About**: TMPV icon, version, introduction and GitHub repository link.
- All settings persist across launches; Restore Defaults / Cancel / Save at the bottom.

### 13. Default Shortcuts

Play/pause Space; fullscreen F; rewind A/←; forward/long-press speed D/→; previous [; next ]; previous frame ,; next frame .; A-B loop L; playback mode R; subtitles S; audio track T; speed panel V; media details I; Tab media info; volume+ ↑; volume− ↓; mute M; add files Ctrl+O; open folder Ctrl+Shift+O; copy frame Ctrl+C; rotate Shift+R; Home restores the picture; zoom defaults to Ctrl+wheel. All rebindable in Settings.

### 14. Technology and Build

- Windows desktop, C# WPF lightweight shell + native libmpv core (`wid` embedded rendering).
- MPV features are used directly, not rewritten: decoding/hardware decoding, speed, seeking, frame stepping, A-B loop, subtitles/audio tracks, delays, chapters, aspect/crop, rotation, zoom/pan, volume boost to 500, screenshots, media info.
- Built by the shell where MPV has no equivalent: custom interface, dual-speed long-press logic, middle-click borderless, themes and background skin, overall transparency, centred window, multi-window, shortcut editor, mouse settings, Tab overlay layout, media details, recent playback, Ctrl+C screenshot to clipboard, export naming.
- Smoothness first: no interface animation that slows playback.
- Building needs the .NET 8 SDK on Windows; `libmpv-2.dll` is downloaded automatically at build time (with THIRD-PARTY-NOTICES.md); 7-Zip is needed to extract it.
- GitHub Actions is configured: pushing to `main` builds on windows-latest and uploads the `TMPV-win-x64` artifact.
- The icon is the final white/blue-grey minimalist line design with a blue play triangle and seek bar; see `src/TMPV/Assets/icon.svg`.

```powershell
dotnet build src/TMPV/TMPV.csproj -c Release
dotnet publish src/TMPV/TMPV.csproj -c Release -r win-x64 --self-contained false -o publish
```
