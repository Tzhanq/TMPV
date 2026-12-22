<p align="center"><img src="src/TMPV/Assets/icon.svg" width="96" height="96" alt="TMPV 图标"></p>

# TMPV

<p align="center"><a href="#中文简介"><b>中文</b></a> &nbsp;|&nbsp; <a href="#english-introduction"><b>English</b></a></p>

<p align="center">📧 联系邮箱 / Contact: <a href="mailto:tzhanq@126.com">tzhanq@126.com</a></p>

<p align="center">
  <img src="https://lf1-cdn-tos.bytegoofy.com/goofy/ies/douyin_web/public/favicon.ico" width="32" height="32" alt="抖音 TikTok 图标"> <b>抖音 TikTok</b> 长按倍速 · 松开恢复
  &nbsp;&nbsp;&nbsp;
  <img src="https://www.bilibili.com/favicon.ico" width="32" height="32" alt="B站 Bilibili 图标"> <b>B站 Bilibili</b> 长按倍速 · 松开恢复
</p>

> [!WARNING]
> **⚠ 注意事项：** 已经不影响正常普通使用了，但这个播放器还有许多小 bug。鼠标中键点按实现无边框播放已经实现了，但点太快、操作太频繁时，可能会出现一点问题。主要是 UI 可能还需要再调，有时候会出现一些奇怪的 bug，希望有大佬能优化一下。目前只做了 Windows 平台 64 位测试，其他平台和位数还没测过。
>
> **⚠ Note:** It no longer affects normal everyday use, but this player still has many small bugs. Middle-click borderless playback is implemented, but clicking too fast or operating too frequently may cause small problems. Mainly the UI may still need some tuning, and strange bugs may occasionally appear. Hopefully some experts can help optimize it. So far it has only been tested on 64-bit Windows; other platforms and architectures have not been tested yet.

> [!WARNING]
> **⚠ 注意：** 播放器出现的所有 bug，都可以鼠标右键关闭播放器来解决。
>
> **⚠ Note:** Any bug that appears in the player can be solved by right-clicking to close the player.

## 中文简介

基于 MPV 的定制播放器，实现抖音、B站长按倍速播放控制效果，视频画面快捷键截图保存到粘贴板，可以直接粘贴，快、流畅、迅速。

TMPV 基于 MPV 播放内核，不大改内核，只添加真正需要的功能：

- **打开视频自动等比例缩放、没有黑边**：播放器会根据视频本身的大小和宽高比自动等比例缩放，播放画面完整贴合，不留多余黑边；横屏、竖屏和不常见比例都一样。
- **抖音、B站长按倍速**：长按倍速、松开恢复，常规倍速与长按倍速分开设置。
- **鼠标中键无边框**：点一下中键只剩视频画面，再点一下恢复边框和播放列表。
- **播放器背景图片**：可以把自己喜欢的图片设为播放器背景，也可以清除恢复纯色主题。
- **整体透明度**：主窗口和视频区域可以一起变透明，文字和图标保持清楚。
- **截图到粘贴板 / 导出当前帧**：Ctrl+C 按原始画质复制当前帧到粘贴板，可以直接粘贴；导出当前帧不止保存到用户设定的地址（默认当前用户桌面，可改），还会同时保存到粘贴板，可以直接粘贴。
- **进度条缩略图预览**：鼠标在进度条上移动时，实时显示对应位置的缩略图和时间。
- **一个功能可以设置多个快捷键**：同一个功能可以绑多个按键，任意一个都能触发，例如回退同时绑 A 和 ←、前进同时绑 D 和 →；每个按键一个小框，可以添加、删除、重新录制。
- **上一帧 / 下一帧**：可以单独一帧一帧往前、往后调整画面，方便找准画面截图、看清动作细节。
- **顶栏一键切换白天 / 黑夜主题**：播放器上面横条有太阳/月亮图标，点一下就切换白天和黑夜主题，不用进设置。
- 还有右侧播放列表、全屏、画面缩放拖动旋转、音量扩增到 500、Tab 媒体信息、字幕与音轨、完整设置等功能。

![鼠标中键无边框播放](docs/images/borderless-playback.svg)

*鼠标中键无边框播放：只剩视频画面。*

![打开视频自动等比例缩放，没有黑边](docs/images/normal-playback-no-black-bars.svg)

*打开视频后播放器自动等比例缩放，播放画面没有黑边。*

![设置图片为播放器背景](docs/images/background-image-skin.svg)

*设置图片为播放器背景：把自己喜欢的图片设为播放器背景皮肤，顶栏、底栏、播放列表都盖在图片上。*

![快捷键设置：一个功能可以设置多个按键](docs/images/shortcut-settings.svg)

*快捷键设置：一个功能可以设置多个按键，任意一个都能触发。*

![导出当前帧设置](docs/images/export-frame-settings.svg)

*导出当前帧：不止保存到用户设定的地址（默认当前用户桌面，可改保存位置），还会同时保存到粘贴板，可以直接粘贴；PNG/JPG 可选，按原始分辨率画质导出。*

![鼠标设置](docs/images/mouse-settings.svg)

*鼠标设置：左键单击暂停/播放、左键双击全屏、中键单击无边框、侧键上一个/下一个、滚轮组合可自定义。*

![播放设置](docs/images/playback-settings.svg)

*播放设置：常规倍速、长按倍速、长按触发时间、播放模式、打开方式、音频输出设备、续播、最近播放、画面比例跟随视频等开关。*

![外观设置](docs/images/appearance-settings.svg)

*外观设置：语言、主题模式、主题颜色、整体透明度、背景图片皮肤、UI 样式、窗口位置。*

![媒体详情](docs/images/media-details.svg)

*媒体详情：文件、大小、时长、容器、文件修改时间、视频输入信息、视频输出信息、音频与字幕，一目了然。*

![Tab 媒体信息](docs/images/media-info-overlay.svg)

*按 Tab 在画面左上角叠加显示媒体信息，再按一次关闭。*

界面轻量，流畅第一。界面语言可在设置 > 外观中切换中文 / English。

## 详细功能

### 一、播放控制

- 播放 / 暂停：点击画面、空格键、工具栏播放按钮都可以。
- 上一个 / 下一个：工具栏按钮、鼠标侧键、快捷键都可以切换。
- 快进 / 回退：短按 → 或 D 前进 5 秒；← 或 A 按下立即回退 5 秒，按住持续回退。A 与 ←、D 与 → 功能完全一致。
- 逐帧：上一帧（-1f）和下一帧（+1f）按钮，方便一帧一帧看。
- A-B 循环：点一次设 A 点，再点设 B 点并循环播放这一段，再点清除。
- 播放模式四种：顺序播放、列表循环、单曲循环、播完暂停。
- 记住位置续播：可以开关，下次打开同一视频从上次位置继续。
- 最近播放：记录最近打开的视频，可以开关。
- 播放时防止休眠、键盘媒体键（播放/暂停、上一首、下一首）都可以开关。
- 加载中、缓冲、文件损坏或不支持时有提示；没有视频时显示空状态。

### 二、倍速

- 常规倍速和长按倍速是两个独立设置，互不影响。
- 长按 → 或 D 满设定时间（默认 0.3 秒）进入长按倍速，松开恢复常规倍速；例如常规 1.5×，松开就恢复 1.5×。
- 长按触发时间可以在设置里调整。
- 常规倍速选项：0.50 / 1.00 / 1.50 / 2.00 / 3.00，也可以自定义输入。
- 常规倍速在工具栏、倍速面板和实际播放之间完全同步；鼠标滚轮在倍速图标上滚动按档位切换。
- 右键点击倍速恢复 1.00×，不会锁死，之后还能继续改。
- 长按倍速只能在倍速子页面或设置里改，其他所有倍速操作改的都是常规倍速。
- 默认常规倍速 1.00×。

### 三、进度条与缩略图预览

- 进度条单独一行，左边当前时间，右边总时长，点击总时长可切换剩余时间。
- 进度条加粗，拖动进度时画面实时跟随。
- 进度条缩略图预览：鼠标悬停或拖动时显示对应位置的缩略图和时间，缩略图中心与鼠标尖端垂直对齐。
- 缩略图在后台生成并缓存，不占用主播放；生成失败时只显示时间。
- A-B 循环区间会显示在进度条上。

### 四、画面操作

- Ctrl + 鼠标滚轮放大和缩小画面，以视频窗口对角线中心为缩放焦点。
- 放大后左键按住可以拖动画面；按 Home 键还原大小和位置。
- 每次打开播放器、播放新视频时，画面重置为 100% 居中完整显示。
- 旋转画面：顺时针 90°、逆时针 90°、180°、恢复正常，默认快捷键 Shift+R。
- 画面比例与裁切：可以在右键菜单里调整。
- 任何视频比例（横屏、竖屏、不常见比例）都按实际宽高比计算，不写死比例，拖动窗口时等比例缩放、不出黑边。

### 五、窗口、全屏与无边框

- 打开视频时播放器根据视频大小和实际宽高比自动等比例缩放，播放画面完整贴合、没有黑边。

- 鼠标中键无边框：点一下先隐藏播放列表，再隐藏上、下边框，只剩视频画面，大小和位置不变；再点一下按记录恢复边框和播放列表。
- 无边框时左键在画面里按住拖动可以拖动整个窗口；单击仍是暂停，双击仍是全屏。
- 无边框时 Ctrl + 滚轮缩放的是窗口本身，该多大就多大，Home 还原。
- 双击画面全屏，Esc 或双击退出；全屏只显示视频，鼠标移到最底部弹出进度条和工具栏，移到最右边弹出播放列表，移开立即消失。
- 右键菜单有退出全屏（只在全屏时显示）。
- 窗口默认绝对居中，也可以改成恢复上次位置；支持单个窗口或多个窗口打开方式。
- 窗口置顶、最小化、最大化、关闭；最大化只占任务栏上方工作区。
- 最小窗口尺寸分两套：横屏 480×300，竖屏 370×584；四边和四角都可以拖动等比例缩放。
- 所有窗口（包括设置、媒体详情）都可以四边四角拖动缩放。
- 任务栏等系统位置显示 TMPV 图标。

### 六、播放列表

- 右侧播放列表占满整高，当前播放项高亮，点击切换播放，显示文件名和时长。
- 底部三个按钮：添加文件（可多选）｜打开文件夹（文件夹里的视频全部加入）｜清空（清空前弹确认框，只移除列表不删文件）。
- 可以删除播放列表中的单个视频。
- 拖拽文件或文件夹到窗口可以直接打开加入。
- 点播放列表开关显示/隐藏列表，视频画面不移动、不刷新、不变透明不变黑。
- 按钮文字完整显示，放不下时自动调整，不截断。

### 七、字幕、音轨与章节

- 字幕选择：内嵌字幕、外挂字幕文件、关闭字幕都可以。
- 同名字幕自动加载，可以开关。
- 字幕编码自动识别，界面全程 UTF-8。
- 音轨选择：多音轨视频可以切换。
- 字幕延迟、音频延迟可以在右键菜单调整。
- 章节跳转：视频文件本身含章节信息时显示章节菜单，没有就不显示。
- 音频输出设备真实检测：有几个设备显示几个，显示真实名字，可以选择。

### 八、音量

- 音量范围 0–500，100 以上是扩增；默认音量 100。
- ↑ / ↓ 点按加减、长按连续增减；滚轮在音量图标上滚动调节。
- 音量面板：上方实际数字、中间竖滑杆、下方喇叭，数字是几显示几。
- 点喇叭图标直接静音到 0，再点恢复；静音时图标变成喇叭加叉，两处音量图标实时同步。
- 右键点击音量恢复 100。
- 记住音量和倍速，下次打开仍生效。

### 九、截图与导出

- Ctrl+C 复制当前帧到系统粘贴板，按原始分辨率画质，可以直接粘贴。
- 导出当前帧不止保存为图片文件到用户设定的地址（默认当前用户桌面，可改保存位置），还会同时保存到粘贴板，可以直接粘贴；PNG / JPG 可选。
- 导出默认保存到当前用户的桌面（动态取桌面地址，换电脑换账户自动对应），可以在设置里改保存位置。
- 导出文件名自动生成，不覆盖已有文件。

### 十、媒体信息

- Tab 键显示/隐藏媒体信息纯文字叠加层：无窗口无框，视频继续播放不暂停。
- 媒体详情两列对齐展示，重复信息只保留一项：
  - 文件：文件名、大小、容器、时长、文件修改时间。
  - 视频输入信息：分辨率、视频编码、像素格式、色彩/动态范围、帧率、视频码率。
  - 视频输出信息：输出尺寸、解码器、画面缩放、丢帧、实时码率。
  - 音频与字幕：音频编码、音轨、字幕轨。
- 顶栏显示当前文件名、分辨率和解码方式（硬解/软解如实显示，不支持硬解时自动软解）。
- 文件里没有的信息显示「—」，不编造。

### 十一、外观

- 白天 / 夜晚主题，顶栏太阳/月亮一键切换，也可以在设置里选跟随系统；白天为苹果风白/白灰。
- 主题颜色：预设色加自定义颜色，默认蓝色。
- 背景图片皮肤：选择图片作播放器背景，清除恢复纯色；顶栏、工具栏、播放列表半透明，视频画面不受影响，设置会被记住。背景图片过大时设置页有性能提示。
- 整体透明度：主窗口和视频区域一起透明，文字和图标不透明、保持清楚。
- UI 样式：Win 11 普通圆角 / Win 10 方角，全部窗口、菜单、弹窗、按钮统一跟随。
- 界面语言：中文 / English 切换。
- 图标统一单色线条风格；每个小功能鼠标悬停提示功能名称和快捷键；所有按钮常态就看得出能点。
- 没有功能的 UI 不放；任何地方不遮挡、不重叠、不截断文字。

### 十二、设置

设置共六类：外观 / 播放 / 快捷键 / 鼠标 / 导出 / 关于。

- **外观**：主题模式、主题颜色、背景图片、透明度、UI 样式、窗口位置、界面语言。
- **播放**：常规倍速、长按倍速、长按触发时间、播放模式、打开方式（单/多窗口）、音频输出设备、续播、最近播放、记住音量倍速、同名字幕、防休眠、媒体键、键盘行为提示、最小化遮挡画面、画面比例跟随视频（窗口按视频比例等比例缩放，横屏/竖屏不留多余黑边）、文件关联（打开 Windows 默认应用页，最后一步由用户确认）。
- **快捷键**：一个功能可绑多个按键，每个按键一个小框，点框重新录制、✕ 删除、+ 添加；单键、组合键（Ctrl/Shift/Alt+按键）、多个单键各触发都支持；冲突飘红提示；恢复默认。快捷键只在 TMPV 窗口内生效。
- **鼠标**：单击/双击动作、后侧键/前侧键动作、滚轮组合（滚轮/Ctrl+滚轮/Shift+滚轮/Alt+滚轮各自可选无动作/画面缩放/音量大小）、鼠标中键无边框。
- **导出**：保存位置、图片格式。
- **关于**：TMPV 图标、版本、介绍和 GitHub 仓库链接。
- 所有设置保存后下次打开仍生效；底部统一恢复默认 / 取消 / 保存。

### 十三、默认快捷键

播放/暂停 Space；全屏 F；回退 A/←；前进/长按倍速 D/→；上一首 [；下一首 ]；上一帧 ,；下一帧 .；AB 循环 L；播放模式 R；字幕 S；音轨 T；倍速面板 V；媒体详情 I；Tab 媒体信息；音量+ ↑；音量− ↓；静音 M；添加文件 Ctrl+O；打开文件夹 Ctrl+Shift+O；复制当前帧 Ctrl+C；旋转画面 Shift+R；Home 还原画面；画面缩放默认 Ctrl+滚轮。全部可以在设置里改。

### 十四、技术路线与构建

- Windows 桌面，C# WPF 轻量外壳 + libmpv 原生内核（`wid` 嵌入渲染）。
- 能用 MPV 的直接用，不重写：解码/硬解、倍速、快进回退、逐帧、AB 循环、字幕/音轨、延迟、章节、比例裁切、旋转、缩放平移、音量放大到 500、截图、媒体信息。
- MPV 没有、由外层补的：定制界面、双倍速长按逻辑、中键无边框、主题与背景皮肤、整体透明度、窗口居中、多窗口、快捷键编辑器、鼠标设置、Tab 叠加排版、媒体详情、最近播放、Ctrl+C 截图到粘贴板、导出命名。
- 流畅优先：界面不做拖慢播放的动画。
- 需要 .NET 8 SDK（Windows）构建；构建时自动下载 `libmpv-2.dll` 并复制到输出目录（附 THIRD-PARTY-NOTICES.md），需 7-Zip 解压。
- GitHub Actions 已配置：push 到 `main` 自动在 windows-latest 构建并上传 `TMPV-win-x64` 产物。
- 图标为定版白底蓝灰极简线条 + 蓝色播放三角 + 底部进度条，见 `src/TMPV/Assets/icon.svg`。

```powershell
dotnet build src/TMPV/TMPV.csproj -c Release
dotnet publish src/TMPV/TMPV.csproj -c Release -r win-x64 --self-contained false -o publish
```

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
