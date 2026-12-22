//! 完整版播放器层功能：轨道/章节/详情查询、截图导出、音频设备、
//! 进度条缩略图预览（第二实例），以及画面比例/裁切/缩放的纯解析。
//!
//! 约定与原型一致：状态只从 libmpv 属性/事件来，不乐观猜测；
//! 缺失字段如实给「—」或空，不编造；失败返回 Err 由组装层回灌提示。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tmpv_core::{ChapterInfo, ExportFormat, TrackInfo};

use crate::render::RenderHandle;
use crate::{MpvError, Player, PlayerEvent};

/// 缺失字段统一占位（媒体详情规格：缺失显示「—」）。
const MISSING: &str = "—";

fn invalid(message: String) -> MpvError {
    MpvError { code: -1, message }
}

pub(crate) fn finite(value: f64, what: &str) -> Result<f64, MpvError> {
    if value.is_finite() {
        Ok(value)
    } else {
        Err(invalid(format!("{what}不是有效数值：{value}")))
    }
}

// ---------------------------------------------------------------- 纯解析

/// 解析画面比例字符串：`default/auto/原始/空` → None（恢复原始比例），
/// `16:9`、`2.35:1`、`16/9`、纯小数 `1.778` → Some(宽高比)。
/// 无法识别返回 Err，绝不静默当默认。
pub(crate) fn parse_aspect(text: &str) -> Result<Option<f64>, MpvError> {
    let text = text.trim().to_ascii_lowercase();
    match text.as_str() {
        "" | "default" | "auto" | "original" | "none" | "原始" | "默认" => return Ok(None),
        _ => {}
    }
    if let Some((a, b)) = text.split_once([':', '/']) {
        let a: f64 = a
            .trim()
            .parse()
            .map_err(|_| invalid(format!("无法识别的画面比例：{text}")))?;
        let b: f64 = b
            .trim()
            .parse()
            .map_err(|_| invalid(format!("无法识别的画面比例：{text}")))?;
        if a > 0.0 && b > 0.0 && a.is_finite() && b.is_finite() {
            return Ok(Some(a / b));
        }
        return Err(invalid(format!("画面比例必须为正数：{text}")));
    }
    match text.parse::<f64>() {
        Ok(ratio) if ratio > 0.0 && ratio.is_finite() => Ok(Some(ratio)),
        _ => Err(invalid(format!("无法识别的画面比例：{text}"))),
    }
}

/// 居中裁切尺寸：保持目标宽高比、只裁不放大、边长取偶数（编码器友好），
/// 结果不超过原尺寸且至少 2×2。
pub(crate) fn crop_dimensions(width: f64, height: f64, ratio: f64) -> (u32, u32) {
    let (mut w, mut h) = (width, height);
    if width / height > ratio {
        w = height * ratio;
    } else {
        h = width / ratio;
    }
    let even = |v: f64, max: f64| -> u32 {
        let v = (v.floor() as i64).clamp(2, max.floor() as i64);
        // 向下取偶；原尺寸本身为奇数且未裁切时保持原值不丢一列。
        if v % 2 == 1 && (v as f64) < max {
            (v - 1).max(2) as u32
        } else {
            v as u32
        }
    };
    (even(w, width), even(h, height))
}

/// 缩放倍率（1.0=100%）→ mpv `video-zoom`（log2 域）。
/// 倍率钳制在 0.1–10，超出按边界生效（与滑杆范围一致，不报错打断拖动）。
pub(crate) fn zoom_log2(factor: f64) -> f64 {
    factor.clamp(0.1, 10.0).log2()
}

/// 旋转角归一化到 [0, 360)。
pub(crate) fn normalize_rotate(degrees: i32) -> i64 {
    i64::from(degrees.rem_euclid(360))
}

/// 文件大小人类可读（1024 进制，一位小数）。
pub(crate) fn format_bytes(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    while value >= 1024.0 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    if unit == 0 {
        format!("{bytes} B")
    } else {
        format!("{value:.1} {}", UNITS[unit])
    }
}

/// 时长：`1:02:03` / `02:03`；非正或非有限视为缺失。
pub(crate) fn format_duration(seconds: f64) -> Option<String> {
    if !seconds.is_finite() || seconds <= 0.0 {
        return None;
    }
    let total = seconds.round() as u64;
    let (h, m, s) = (total / 3600, (total % 3600) / 60, total % 60);
    Some(if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    })
}

/// 码率（bit/s）：Mbps / kbps 一位小数；非正视为缺失。
pub(crate) fn format_bitrate(bits_per_second: f64) -> Option<String> {
    if !bits_per_second.is_finite() || bits_per_second <= 0.0 {
        return None;
    }
    Some(if bits_per_second >= 1_000_000.0 {
        format!("{:.1} Mbps", bits_per_second / 1_000_000.0)
    } else {
        format!("{:.0} kbps", bits_per_second / 1_000.0)
    })
}

/// 帧率：去掉无意义尾零（`23.976`、`30`）。
pub(crate) fn format_fps(fps: f64) -> Option<String> {
    if !fps.is_finite() || fps <= 0.0 {
        return None;
    }
    let text = format!("{fps:.3}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{text} fps"))
}

/// 导出文件名前缀清洗：保留文字/数字/连字符/下划线/点/空格，
/// 其余（路径分隔符、控制符等）换成下划线；空结果回退 `tmpv-frame`。
pub(crate) fn sanitize_stem(stem: &str) -> String {
    let cleaned: String = stem
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') {
                c
            } else {
                '_'
            }
        })
        .collect();
    let cleaned = cleaned.trim().trim_matches('.').trim().to_string();
    if cleaned.is_empty() {
        "tmpv-frame".to_string()
    } else {
        cleaned
    }
}

/// 导出文件名中的时间点：`01m23s`；未知位置用 `frame`。
pub(crate) fn position_tag(seconds: Option<f64>) -> String {
    match seconds {
        Some(s) if s.is_finite() && s >= 0.0 => {
            let total = s.floor() as u64;
            format!("{:02}m{:02}s", total / 60, total % 60)
        }
        _ => "frame".to_string(),
    }
}

/// 不覆盖的截图路径：`{stem}_{时间点}_{unix秒}.{ext}`，
/// 已存在则追加 `-1`、`-2`… 直到空闲。只算路径不建文件。
pub(crate) fn unique_screenshot_path(
    dir: &Path,
    stem: &str,
    position: Option<f64>,
    extension: &str,
) -> PathBuf {
    let unix = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let base = format!("{}_{}_{unix}", sanitize_stem(stem), position_tag(position));
    let mut candidate = dir.join(format!("{base}.{extension}"));
    let mut suffix = 1u32;
    while candidate.exists() {
        candidate = dir.join(format!("{base}-{suffix}.{extension}"));
        suffix += 1;
    }
    candidate
}

/// track-list 单项字段 → core 类型。标题/语言缺失给空串（界面回退
/// 显示「字幕轨 N」），selected 只认 mpv 的 `yes`。
pub(crate) fn track_info(
    id: i64,
    title: Option<String>,
    language: Option<String>,
    selected: Option<&str>,
) -> TrackInfo {
    TrackInfo {
        id,
        title: title.unwrap_or_default(),
        language: language
            .filter(|lang| !lang.trim().is_empty())
            .unwrap_or_default(),
        selected: selected == Some("yes"),
    }
}

pub(crate) fn chapter_info(index: i64, title: Option<String>, time: Option<f64>) -> ChapterInfo {
    ChapterInfo {
        index,
        title: title.unwrap_or_default(),
        time: time.filter(|t| t.is_finite()).unwrap_or(0.0),
    }
}

fn or_missing(value: Option<String>) -> String {
    value
        .filter(|v| !v.trim().is_empty())
        .unwrap_or_else(|| MISSING.to_string())
}

// ---------------------------------------------------------------- Player

impl Player {
    /// 设置画面比例：`video-aspect-override`（-1=原始比例）。
    pub fn set_aspect(&self, aspect: &str) -> Result<(), MpvError> {
        match parse_aspect(aspect)? {
            Some(ratio) => self.set_property_double("video-aspect-override", ratio),
            None => self.set_property_double("video-aspect-override", -1.0),
        }
    }

    /// 设置裁切：带标签的 vf crop 滤镜居中裁切（`@tmpv-crop`，
    /// 重复设置同标签自动替换，不叠加）；`default` 移除该滤镜，
    /// 不动其他滤镜。当前无视频尺寸时如实 Err，不假装生效。
    /// 注意：裁切按当前视频原始尺寸算像素，换文件后需重新应用。
    pub fn set_crop(&self, crop: &str) -> Result<(), MpvError> {
        match parse_aspect(crop)? {
            None => self.command(&["vf", "remove", "@tmpv-crop"]),
            Some(ratio) => {
                let width = self.get_property_double("width");
                let height = self.get_property_double("height");
                match (width, height) {
                    (Some(w), Some(h)) if w > 0.0 && h > 0.0 => {
                        let (cw, ch) = crop_dimensions(w, h, ratio);
                        self.command(&["vf", "add", &format!("@tmpv-crop:crop={cw}:{ch}")])
                    }
                    _ => Err(invalid("当前无视频画面，裁切未生效".into())),
                }
            }
        }
    }

    /// 截图到指定文件（原分辨率、含字幕）：格式由扩展名决定
    /// （png/jpg/jpeg，其余按 png），同时同步 mpv 的
    /// `screenshot-format` 以兼容按该选项决定格式的版本。
    /// 父目录不存在时创建；写完校验文件非空，失败如实 Err。
    pub fn screenshot_to_file(&self, path: &Path) -> Result<(), MpvError> {
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("png")
            .to_ascii_lowercase();
        let format = if extension == "jpg" || extension == "jpeg" {
            "jpeg"
        } else {
            "png"
        };
        self.set_property_string("screenshot-format", format)?;
        if format == "jpeg" {
            // 导出原画质：JPEG 质量拉到 95（默认 90 肉眼有损）。
            let _ = self.set_property_string("screenshot-jpeg-quality", "95");
        }
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent)
                .map_err(|e| invalid(format!("创建截图目录失败：{e}")))?;
        }
        self.command(&["screenshot-to-file", &path.to_string_lossy(), "subtitles"])?;
        match std::fs::metadata(path) {
            Ok(meta) if meta.len() > 0 => Ok(()),
            _ => Err(invalid(format!(
                "截图未生成文件：{}（当前可能无视频画面）",
                path.display()
            ))),
        }
    }

    /// 当前媒体文件名前缀（导出命名用）；无媒体时回退 `tmpv-frame`。
    fn media_stem(&self) -> String {
        self.get_property_string("filename")
            .and_then(|name| {
                Path::new(&name)
                    .file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| "tmpv-frame".to_string())
    }

    /// 复制当前帧（apply_effect 的 CopyFrame）：截到临时目录 PNG，
    /// 路径记入 `last_screenshot_path` 供组装层取走放剪贴板
    /// （apply_effect 只回 bool，路径经此回传）。返回实际路径。
    pub(crate) fn copy_frame_to_temp(&self) -> Result<PathBuf, MpvError> {
        let dir = std::env::temp_dir().join("tmpv-frames");
        std::fs::create_dir_all(&dir).map_err(|e| invalid(format!("创建临时目录失败：{e}")))?;
        let path = unique_screenshot_path(
            &dir,
            &self.media_stem(),
            self.get_property_double("time-pos"),
            "png",
        );
        self.screenshot_to_file(&path)?;
        self.remember_screenshot(path.clone());
        Ok(path)
    }

    /// 导出当前帧到目录（apply_effect 的 ExportFrame）：目录不存在
    /// 时创建，文件名「视频名_时间点_时间戳」不覆盖已有文件。
    pub(crate) fn export_frame(
        &self,
        dir: &str,
        format: ExportFormat,
    ) -> Result<PathBuf, MpvError> {
        let dir = PathBuf::from(dir);
        std::fs::create_dir_all(&dir).map_err(|e| invalid(format!("创建导出目录失败：{e}")))?;
        let extension = match format {
            ExportFormat::Png => "png",
            ExportFormat::Jpg => "jpg",
        };
        let path = unique_screenshot_path(
            &dir,
            &self.media_stem(),
            self.get_property_double("time-pos"),
            extension,
        );
        self.screenshot_to_file(&path)?;
        self.remember_screenshot(path.clone());
        Ok(path)
    }

    fn remember_screenshot(&self, path: PathBuf) {
        if let Ok(mut slot) = self.last_screenshot.lock() {
            *slot = Some(path);
        }
    }

    /// 最近一次 CopyFrame/ExportFrame 实际写出的文件路径。
    pub fn last_screenshot_path(&self) -> Option<PathBuf> {
        self.last_screenshot
            .lock()
            .ok()
            .and_then(|slot| slot.clone())
    }

    /// 查询轨道与章节：(字幕轨, 音轨, 章节)。
    /// 逐项读 `track-list/N/*`、`chapter-list/N/*` 属性；
    /// 文件没有的轨道/章节返回空 Vec，不编造。
    pub fn query_tracks(&self) -> (Vec<TrackInfo>, Vec<TrackInfo>, Vec<ChapterInfo>) {
        let mut subtitles = Vec::new();
        let mut audios = Vec::new();
        let count = self
            .get_property_string("track-list/count")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(512);
        for i in 0..count {
            let kind = self.get_property_string(&format!("track-list/{i}/type"));
            let id = self
                .get_property_string(&format!("track-list/{i}/id"))
                .and_then(|v| v.parse::<i64>().ok());
            let (Some(kind), Some(id)) = (kind, id) else {
                continue;
            };
            let info = track_info(
                id,
                self.get_property_string(&format!("track-list/{i}/title")),
                self.get_property_string(&format!("track-list/{i}/lang")),
                self.get_property_string(&format!("track-list/{i}/selected"))
                    .as_deref(),
            );
            match kind.as_str() {
                "sub" => subtitles.push(info),
                "audio" => audios.push(info),
                _ => {} // video 轨不在此接口返回
            }
        }
        let chapter_count = self
            .get_property_string("chapter-list/count")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(4096);
        let chapters = (0..chapter_count)
            .map(|i| {
                chapter_info(
                    i as i64,
                    self.get_property_string(&format!("chapter-list/{i}/title")),
                    self.get_property_double(&format!("chapter-list/{i}/time")),
                )
            })
            .collect();
        (subtitles, audios, chapters)
    }

    /// 媒体详情两列数据：(标签, 值)，缺失为「—」。
    /// 字段：文件/路径/大小/容器/时长、分辨率/显示分辨率/视频编码/
    /// 像素格式/色彩/帧率/视频码率、音频编码/音轨/字幕轨、
    /// 硬件解码/丢帧。实时值（丢帧等）每次调用现读。
    pub fn query_details(&self) -> Vec<(String, String)> {
        let prop = |name: &str| self.get_property_string(name);
        let resolution = match (prop("width"), prop("height")) {
            (Some(w), Some(h)) => Some(format!("{w}×{h}")),
            _ => None,
        };
        let display_resolution = match (prop("dwidth"), prop("dheight")) {
            (Some(w), Some(h)) => Some(format!("{w}×{h}")),
            _ => None,
        };
        let color = match (prop("video-params/primaries"), prop("video-params/gamma")) {
            (Some(p), Some(g)) => Some(format!("{p} / {g}")),
            (Some(p), None) => Some(p),
            (None, Some(g)) => Some(g),
            (None, None) => None,
        };
        let fps = self
            .get_property_double("container-fps")
            .and_then(format_fps)
            .or_else(|| {
                self.get_property_double("estimated-vf-fps")
                    .and_then(format_fps)
            });
        let hwdec = match prop("hwdec-current").or_else(|| prop("hwdec")) {
            Some(value) if value == "no" => Some("软件解码".to_string()),
            other => other,
        };
        let dropped = match (prop("frame-drop-count"), prop("decoder-frame-drop-count")) {
            (Some(out), Some(dec)) => Some(format!("输出 {out} / 解码 {dec}")),
            (Some(out), None) => Some(out),
            (None, Some(dec)) => Some(dec),
            (None, None) => None,
        };
        let track_id = |current: &str, fallback: &str| -> Option<String> {
            prop(current)
                .or_else(|| prop(fallback))
                .filter(|v| v != "no" && v != "auto")
        };
        let pairs: Vec<(&str, Option<String>)> = vec![
            ("文件", prop("filename")),
            ("路径", prop("path")),
            (
                "大小",
                prop("file-size")
                    .and_then(|v| v.parse::<u64>().ok())
                    .map(format_bytes),
            ),
            ("容器", prop("file-format")),
            (
                "时长",
                self.get_property_double("duration")
                    .and_then(format_duration),
            ),
            ("分辨率", resolution),
            ("显示分辨率", display_resolution),
            ("视频编码", prop("video-codec")),
            ("像素格式", prop("video-params/pixelformat")),
            ("色彩", color),
            ("帧率", fps),
            (
                "视频码率",
                self.get_property_double("video-bitrate")
                    .and_then(format_bitrate),
            ),
            ("音频编码", prop("audio-codec")),
            ("音轨", track_id("current-tracks/audio/id", "aid")),
            ("字幕轨", track_id("current-tracks/sub/id", "sid")),
            ("硬件解码", hwdec),
            ("丢帧", dropped),
        ];
        pairs
            .into_iter()
            .map(|(label, value)| (label.to_string(), or_missing(value)))
            .collect()
    }

    /// 音频输出设备列表：(设备名, 显示名)，逐项读
    /// `audio-device-list/N/*`。读不到时回退只有 `auto`
    /// （mpv 恒定支持的自动选择），不编造具体设备。
    pub fn audio_devices(&self) -> Vec<(String, String)> {
        let count = self
            .get_property_string("audio-device-list/count")
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(0)
            .min(256);
        let mut devices = Vec::new();
        for i in 0..count {
            if let Some(name) = self.get_property_string(&format!("audio-device-list/{i}/name")) {
                let description = self
                    .get_property_string(&format!("audio-device-list/{i}/description"))
                    .filter(|d| !d.trim().is_empty())
                    .unwrap_or_else(|| name.clone());
                devices.push((name, description));
            }
        }
        if devices.is_empty() {
            devices.push(("auto".to_string(), "自动选择".to_string()));
        }
        devices
    }

    /// 切换音频输出设备（`audio-device` 属性，`auto` 为自动选择）。
    pub fn set_audio_device(&self, name: &str) -> Result<(), MpvError> {
        if name.trim().is_empty() {
            return Err(invalid("音频设备名为空".into()));
        }
        self.set_property_string("audio-device", name)
    }

    /// 进度条缩略图预览：第二 libmpv 实例软件渲染截帧，返回 PNG 字节。
    ///
    /// 与主播放完全隔离（独立实例、无音频、不加载同名字幕），
    /// 尺寸上限 320×320 等比缩小、不放大。同步阻塞（最坏约
    /// 十几秒超时），调用方须放后台线程并缓存结果，不要在 UI
    /// 线程或主播放事件泵里调用。纯音频/无画面/文件不存在
    /// 如实 Err，不返回假图。
    pub fn thumbnail_at(path: &Path, seconds: f64) -> Result<Vec<u8>, MpvError> {
        if !path.exists() {
            return Err(invalid(format!("文件不存在：{}", path.display())));
        }
        let player = Player::new()?;
        // 缩略图实例不发声、不自动加载同名字幕、暂停在目标帧。
        let _ = player.set_property_string("ao", "null");
        let _ = player.set_property_string("sub-auto", "no");
        let _ = player.set_property_flag("pause", true);
        let render = RenderHandle::new_software(&player)?;
        let result = thumbnail_inner(&player, &render, path, seconds);
        drop(render);
        player.shutdown(Duration::from_secs(2));
        result
    }
}

fn thumbnail_inner(
    player: &Player,
    render: &RenderHandle,
    path: &Path,
    seconds: f64,
) -> Result<Vec<u8>, MpvError> {
    player.load_file(path)?;
    // 等文件加载完成。
    let deadline = Instant::now() + Duration::from_secs(8);
    loop {
        if Instant::now() >= deadline {
            return Err(invalid("缩略图生成超时：文件加载未完成".into()));
        }
        match player.wait_event(0.5) {
            PlayerEvent::FileLoaded => break,
            PlayerEvent::EndFile {
                error: Some(message),
            } => {
                return Err(invalid(format!("缩略图生成失败：{message}")));
            }
            PlayerEvent::EndFile { error: None } => {
                return Err(invalid("缩略图生成失败：文件已结束播放".into()));
            }
            PlayerEvent::Shutdown => return Err(invalid("缩略图生成失败：实例已关闭".into())),
            _ => {}
        }
    }
    // 跳到目标时间点精确帧；图片/时长不足时不跳（避免 EOF）。
    let target = if seconds.is_finite() {
        seconds.max(0.0)
    } else {
        0.0
    };
    let duration = player.get_property_double("duration");
    let should_seek = target > 0.05
        && match duration {
            Some(d) if d > 0.0 => target < d,
            _ => true,
        };
    if should_seek {
        player.command(&["seek", &target.to_string(), "absolute+exact"])?;
        let mut saw_restart = false;
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline && !saw_restart {
            match player.wait_event(0.5) {
                PlayerEvent::PlaybackRestart => saw_restart = true,
                PlayerEvent::EndFile { error } => {
                    return Err(invalid(format!(
                        "缩略图生成失败：跳转后播放结束{}",
                        error.map(|e| format!("（{e}）")).unwrap_or_default()
                    )));
                }
                _ => {}
            }
        }
        if !saw_restart {
            return Err(invalid("缩略图生成超时：跳转后无帧输出".into()));
        }
    }
    let width = player
        .get_property_double("dwidth")
        .or_else(|| player.get_property_double("width"));
    let height = player
        .get_property_double("dheight")
        .or_else(|| player.get_property_double("height"));
    let (Some(width), Some(height)) = (width, height) else {
        return Err(invalid("无视频画面，无法生成缩略图（可能是纯音频）".into()));
    };
    if width <= 0.0 || height <= 0.0 {
        return Err(invalid("无视频画面，无法生成缩略图（可能是纯音频）".into()));
    }
    let scale = (320.0 / width).min(320.0 / height).min(1.0);
    let thumb_w = ((width * scale).round() as i32).max(2);
    let thumb_h = ((height * scale).round() as i32).max(2);
    let mut buffer = vec![0u8; (thumb_w * thumb_h * 4) as usize];
    // 等新帧就绪再渲染；超时也尝试渲染一次，成败如实返回。
    let deadline = Instant::now() + Duration::from_secs(3);
    loop {
        if render.has_new_frame() || Instant::now() >= deadline {
            render.render_software(thumb_w, thumb_h, &mut buffer)?;
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let png = crate::png::encode_png_rgba(thumb_w as u32, thumb_h as u32, &buffer);
    if png.is_empty() {
        return Err(invalid("缩略图 PNG 编码失败".into()));
    }
    Ok(png)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_aspect_20_times_idempotent() {
        for _ in 0..20 {
            assert_eq!(parse_aspect("default").unwrap(), None);
            assert_eq!(parse_aspect("原始").unwrap(), None);
            assert_eq!(parse_aspect("").unwrap(), None);
            assert_eq!(parse_aspect("16:9").unwrap(), Some(16.0 / 9.0));
            assert_eq!(parse_aspect(" 4 : 3 ").unwrap(), Some(4.0 / 3.0));
            assert_eq!(parse_aspect("2.35:1").unwrap(), Some(2.35));
            assert_eq!(parse_aspect("1.778").unwrap(), Some(1.778));
            assert!(parse_aspect("abc").is_err());
            assert!(parse_aspect("16:0").is_err());
            assert!(parse_aspect("-16:9").is_err());
            assert!(parse_aspect("0").is_err());
        }
    }

    #[test]
    fn crop_and_zoom_20_times_idempotent() {
        for _ in 0..20 {
            assert_eq!(crop_dimensions(1920.0, 1080.0, 1.0), (1080, 1080));
            assert_eq!(crop_dimensions(1920.0, 1080.0, 4.0 / 3.0), (1440, 1080));
            assert_eq!(crop_dimensions(720.0, 1280.0, 16.0 / 9.0), (720, 404));
            assert_eq!(crop_dimensions(64.0, 48.0, 1.0), (48, 48));
            // 不放大：目标比例与原一致时保持原尺寸。
            assert_eq!(crop_dimensions(1920.0, 1080.0, 16.0 / 9.0), (1920, 1080));
            assert_eq!(zoom_log2(1.0), 0.0);
            assert_eq!(zoom_log2(2.0), 1.0);
            assert_eq!(zoom_log2(0.5), -1.0);
            assert_eq!(zoom_log2(100.0), 10.0f64.log2());
            assert_eq!(normalize_rotate(90), 90);
            assert_eq!(normalize_rotate(450), 90);
            assert_eq!(normalize_rotate(-90), 270);
            assert_eq!(normalize_rotate(360), 0);
        }
    }

    #[test]
    fn formatting_20_times_idempotent() {
        for _ in 0..20 {
            assert_eq!(format_bytes(0), "0 B");
            assert_eq!(format_bytes(512), "512 B");
            assert_eq!(format_bytes(1536), "1.5 KB");
            assert_eq!(format_bytes(5 * 1024 * 1024), "5.0 MB");
            assert_eq!(format_duration(3723.0).unwrap(), "1:02:03");
            assert_eq!(format_duration(125.0).unwrap(), "02:05");
            assert_eq!(format_duration(0.0), None);
            assert_eq!(format_duration(f64::NAN), None);
            assert_eq!(format_bitrate(2_500_000.0).unwrap(), "2.5 Mbps");
            assert_eq!(format_bitrate(128_000.0).unwrap(), "128 kbps");
            assert_eq!(format_bitrate(0.0), None);
            assert_eq!(format_fps(23.976).unwrap(), "23.976 fps");
            assert_eq!(format_fps(30.0).unwrap(), "30 fps");
            assert_eq!(format_fps(0.0), None);
            assert_eq!(position_tag(Some(83.9)), "01m23s");
            assert_eq!(position_tag(None), "frame");
            assert_eq!(sanitize_stem("a/b:c*d"), "a_b_c_d");
            assert_eq!(sanitize_stem("电影 名"), "电影 名");
            assert_eq!(sanitize_stem("///"), "___");
            assert_eq!(sanitize_stem(""), "tmpv-frame");
        }
    }

    #[test]
    fn track_chapter_parse_20_times_idempotent() {
        for _ in 0..20 {
            let track = track_info(2, Some("中文".into()), Some("chi".into()), Some("yes"));
            assert_eq!(track.id, 2);
            assert_eq!(track.title, "中文");
            assert_eq!(track.language, "chi");
            assert!(track.selected);
            let bare = track_info(1, None, Some("  ".into()), Some("no"));
            assert_eq!(bare.title, "");
            assert_eq!(bare.language, "");
            assert!(!bare.selected);
            let chapter = chapter_info(3, None, Some(61.5));
            assert_eq!(chapter.index, 3);
            assert_eq!(chapter.title, "");
            assert_eq!(chapter.time, 61.5);
            assert_eq!(chapter_info(0, None, None).time, 0.0);
        }
    }

    #[test]
    fn unique_screenshot_path_never_overwrites_20_times() {
        let dir = std::env::temp_dir().join(format!(
            "tmpv-unique-test-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let mut seen = std::collections::HashSet::new();
        for _ in 0..20 {
            let path = unique_screenshot_path(&dir, "电影", Some(83.0), "png");
            assert!(
                seen.insert(path.clone()),
                "路径不得重复：{}",
                path.display()
            );
            std::fs::write(&path, b"x").unwrap();
        }
        assert_eq!(seen.len(), 20);
        std::fs::remove_dir_all(&dir).ok();
    }

    // ------------------------------------------------ 集成（真 libmpv）

    fn write_bmp(path: &Path, width: u32, height: u32) {
        let row = (width * 3).div_ceil(4) * 4;
        let data_len = row * height;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"BM");
        bytes.extend_from_slice(&(54 + data_len).to_le_bytes());
        bytes.extend_from_slice(&[0, 0, 0, 0]);
        bytes.extend_from_slice(&54u32.to_le_bytes());
        bytes.extend_from_slice(&40u32.to_le_bytes());
        bytes.extend_from_slice(&(width as i32).to_le_bytes());
        bytes.extend_from_slice(&(height as i32).to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&24u16.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.extend_from_slice(&[0; 16]);
        let mut pixels = vec![0u8; data_len as usize];
        for y in 0..height as usize {
            for x in 0..width as usize {
                let i = y * row as usize + x * 3;
                pixels[i] = 30; // B
                pixels[i + 1] = 120; // G
                pixels[i + 2] = 220; // R
            }
        }
        bytes.extend_from_slice(&pixels);
        std::fs::write(path, bytes).unwrap();
    }

    fn write_wav(path: &Path) {
        let data_len = 8000u32 * 2;
        let mut bytes = Vec::new();
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&8000u32.to_le_bytes());
        bytes.extend_from_slice(&16000u32.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&data_len.to_le_bytes());
        bytes.resize(bytes.len() + data_len as usize, 0);
        std::fs::write(path, bytes).unwrap();
    }

    /// 手写未压缩 AVI（rawvideo）：无 ffmpeg 依赖地造真视频，
    /// 验证缩略图跳转截帧与视频详情字段。
    fn write_avi(path: &Path, width: u32, height: u32, fps: u32, frame_count: u32) {
        fn chunk(tag: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let mut out = Vec::new();
            out.extend_from_slice(tag);
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(data);
            if data.len() % 2 == 1 {
                out.push(0);
            }
            out
        }
        fn list(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
            let mut out = Vec::new();
            out.extend_from_slice(b"LIST");
            out.extend_from_slice(&((4 + body.len()) as u32).to_le_bytes());
            out.extend_from_slice(kind);
            out.extend_from_slice(body);
            out
        }
        let row = (width * 3).div_ceil(4) * 4;
        let frame_size = row * height;
        let mut frames = Vec::new();
        for i in 0..frame_count {
            let mut px = vec![0u8; frame_size as usize];
            for y in 0..height as usize {
                for x in 0..width as usize {
                    let j = y * row as usize + x * 3;
                    px[j] = (i * 10 % 256) as u8; // B 随帧变化
                    px[j + 1] = 100; // G
                    px[j + 2] = 200; // R
                }
            }
            frames.push(px);
        }
        let mut avih = Vec::new();
        for v in [
            1_000_000 / fps,
            frame_size * fps,
            0,
            0x10,
            frame_count,
            0,
            1,
            frame_size,
            width,
            height,
            0,
            0,
            0,
            0,
        ] {
            avih.extend_from_slice(&v.to_le_bytes());
        }
        let mut strh = Vec::new();
        strh.extend_from_slice(b"vidsDIB ");
        for v in [0u32, 0, 0, 1, fps, 0, frame_count, frame_size, u32::MAX, 0] {
            strh.extend_from_slice(&v.to_le_bytes());
        }
        for v in [0i16, 0, width as i16, height as i16] {
            strh.extend_from_slice(&v.to_le_bytes());
        }
        let mut strf = Vec::new();
        strf.extend_from_slice(&40u32.to_le_bytes());
        strf.extend_from_slice(&(width as i32).to_le_bytes());
        strf.extend_from_slice(&(height as i32).to_le_bytes());
        strf.extend_from_slice(&1u16.to_le_bytes());
        strf.extend_from_slice(&24u16.to_le_bytes());
        for v in [0u32, frame_size, 2835, 2835, 0, 0] {
            strf.extend_from_slice(&v.to_le_bytes());
        }
        let strl = list(
            b"strl",
            &[chunk(b"strh", &strh), chunk(b"strf", &strf)].concat(),
        );
        let hdrl = list(b"hdrl", &[chunk(b"avih", &avih), strl].concat());
        let movi_body: Vec<u8> = frames.iter().flat_map(|f| chunk(b"00db", f)).collect();
        let movi = list(b"movi", &movi_body);
        let mut idx = Vec::new();
        let mut offset = 4u32;
        for frame in &frames {
            idx.extend_from_slice(b"00db");
            for v in [0x10u32, offset, frame.len() as u32] {
                idx.extend_from_slice(&v.to_le_bytes());
            }
            offset += 8 + frame.len() as u32 + (frame.len() as u32 % 2);
        }
        let body = [b"AVI ".to_vec(), hdrl, movi, chunk(b"idx1", &idx)].concat();
        let mut out = Vec::new();
        out.extend_from_slice(b"RIFF");
        out.extend_from_slice(&(body.len() as u32).to_le_bytes());
        out.extend_from_slice(&body);
        std::fs::write(path, out).unwrap();
    }

    fn test_dir(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "tmpv-features-{tag}-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait_loaded(player: &Player) {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            assert!(Instant::now() < deadline, "等待 FileLoaded 超时");
            match player.wait_event(0.5) {
                PlayerEvent::FileLoaded => return,
                PlayerEvent::EndFile {
                    error: Some(message),
                } => {
                    panic!("加载失败：{message}")
                }
                _ => {}
            }
        }
    }

    #[test]
    fn image_effects_screenshot_export_20_times() {
        use tmpv_core::Effect;
        let dir = test_dir("image");
        let bmp = dir.join("画面.bmp");
        write_bmp(&bmp, 64, 48);
        let srt = dir.join("外挂字幕.srt");
        std::fs::write(&srt, "1\n00:00:00,000 --> 00:00:05,000\n你好\n").unwrap();

        let player = Player::new().expect("libmpv 创建");
        let _ = player.set_property_string("ao", "null");
        let render = RenderHandle::new_software(&player).expect("软件渲染上下文");
        player.load_file(&bmp).expect("loadfile");
        wait_loaded(&player);
        // 渲染一帧确保有画面可截（真实应用渲染循环一直在跑）。
        let mut buffer = vec![0u8; 64 * 48 * 4];
        render
            .render_software(64, 48, &mut buffer)
            .expect("渲染一帧");

        // 画面类效果连测 20 次幂等：旋转/比例/裁切/缩放/平移/延迟。
        for _ in 0..20 {
            assert!(player.apply_effect(&Effect::SetVideoRotate(90)).unwrap());
            assert_eq!(player.get_property_string("video-rotate").unwrap(), "90");
            assert!(player.apply_effect(&Effect::SetVideoRotate(0)).unwrap());
            assert!(
                player
                    .apply_effect(&Effect::SetAspect("16:9".into()))
                    .unwrap()
            );
            assert!(
                player
                    .apply_effect(&Effect::SetAspect("default".into()))
                    .unwrap()
            );
            assert!(player.apply_effect(&Effect::SetCrop("1:1".into())).unwrap());
            assert!(
                player
                    .apply_effect(&Effect::SetCrop("default".into()))
                    .unwrap()
            );
            assert!(player.apply_effect(&Effect::SetZoom(2.0)).unwrap());
            assert_eq!(player.get_property_double("video-zoom").unwrap(), 1.0);
            assert!(player.apply_effect(&Effect::SetZoom(1.0)).unwrap());
            assert!(
                player
                    .apply_effect(&Effect::PanVideo { x: 0.1, y: -0.1 })
                    .unwrap()
            );
            assert!(
                player
                    .apply_effect(&Effect::PanVideo { x: 0.0, y: 0.0 })
                    .unwrap()
            );
            assert!(player.apply_effect(&Effect::SetSubtitleDelay(0.5)).unwrap());
            assert!(player.apply_effect(&Effect::SetAudioDelay(-0.5)).unwrap());
            assert!(
                player
                    .apply_effect(&Effect::FrameStep { forward: true })
                    .unwrap()
            );
            assert!(
                player
                    .apply_effect(&Effect::FrameStep { forward: false })
                    .unwrap()
            );
        }
        assert!(
            player
                .apply_effect(&Effect::SetAspect("乱写".into()))
                .is_err()
        );
        assert!(player.apply_effect(&Effect::SetZoom(0.0)).is_err());
        // 无章节时选章节如实报错，不假装生效。
        assert!(player.apply_effect(&Effect::SelectChapter(0)).is_err());
        // AB 循环点设置/清除。
        assert!(
            player
                .apply_effect(&Effect::SetLoopPoints {
                    a: Some(0.1),
                    b: Some(0.5),
                })
                .unwrap()
        );
        assert!(
            player
                .apply_effect(&Effect::SetLoopPoints { a: None, b: None })
                .unwrap()
        );
        assert!(
            player
                .apply_effect(&Effect::SetLoopPoints {
                    a: Some(2.0),
                    b: Some(1.0),
                })
                .is_err()
        );

        // 外挂字幕：加载后出现在字幕轨列表且被选中；关闭/重选生效。
        assert!(
            player
                .apply_effect(&Effect::AddSubtitle(srt.clone()))
                .unwrap()
        );
        let (subs, audios, chapters) = player.query_tracks();
        assert_eq!(subs.len(), 1, "字幕轨应有 1 条：{subs:?}");
        assert!(subs[0].selected);
        assert!(audios.is_empty());
        assert!(chapters.is_empty());
        assert!(
            player
                .apply_effect(&Effect::SetSubtitleTrack(None))
                .unwrap()
        );
        assert!(!player.query_tracks().0[0].selected);
        assert!(
            player
                .apply_effect(&Effect::SetSubtitleTrack(Some(subs[0].id)))
                .unwrap()
        );
        assert!(player.query_tracks().0[0].selected);

        // 详情：分辨率真实、缺失为「—」。
        let details = player.query_details();
        let get = |label: &str| {
            details
                .iter()
                .find(|(l, _)| l == label)
                .map(|(_, v)| v.clone())
                .unwrap_or_else(|| panic!("详情缺字段 {label}"))
        };
        assert_eq!(get("分辨率"), "64×48");
        assert_eq!(get("文件"), "画面.bmp");
        assert_ne!(get("大小"), MISSING);
        assert_ne!(get("视频编码"), MISSING);

        // 音频设备：至少 auto，可切换回 auto。
        let devices = player.audio_devices();
        assert!(!devices.is_empty());
        assert!(devices.iter().any(|(name, _)| name == "auto"));
        player.set_audio_device("auto").expect("切回 auto");
        assert!(player.set_audio_device("").is_err());

        // 平台/查询类效果返回 false 交组装层，不假装 player 已处理。
        assert!(!player.apply_effect(&Effect::SetOpacity(0.8)).unwrap());
        assert!(!player.apply_effect(&Effect::SetPreventSleep(true)).unwrap());
        assert!(!player.apply_effect(&Effect::QueryTracks).unwrap());
        assert!(!player.apply_effect(&Effect::QueryDetails).unwrap());

        // 复制当前帧：临时 PNG 真生成，路径可回传。
        assert!(player.apply_effect(&Effect::CopyFrame).unwrap());
        let copied = player.last_screenshot_path().expect("复制路径回传");
        let bytes = std::fs::read(&copied).expect("复制文件存在");
        assert_eq!(&bytes[..4], b"\x89PNG");

        // 导出当前帧连测 20 次：JPG 真格式、互不覆盖。
        let export_dir = dir.join("导出");
        let mut exported = std::collections::HashSet::new();
        for _ in 0..20 {
            assert!(
                player
                    .apply_effect(&Effect::ExportFrame {
                        dir: export_dir.to_string_lossy().into_owned(),
                        format: ExportFormat::Jpg,
                    })
                    .unwrap()
            );
            let path = player.last_screenshot_path().expect("导出路径回传");
            assert!(
                exported.insert(path.clone()),
                "导出不得覆盖：{}",
                path.display()
            );
            let bytes = std::fs::read(&path).expect("导出文件存在");
            assert_eq!(&bytes[..2], b"\xff\xd8", "应为 JPEG 格式");
        }
        assert_eq!(exported.len(), 20);

        drop(render);
        player.shutdown(Duration::from_secs(5));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn wav_tracks_details_and_audio_track_20_times() {
        use tmpv_core::Effect;
        let dir = test_dir("wav");
        let wav = dir.join("声音.wav");
        write_wav(&wav);
        let player = Player::new().expect("libmpv 创建");
        let _ = player.set_property_string("ao", "null");
        let render = RenderHandle::new_software(&player).expect("软件渲染上下文");
        player.load_file(&wav).expect("loadfile");
        wait_loaded(&player);

        let (subs, audios, chapters) = player.query_tracks();
        assert!(subs.is_empty(), "WAV 无字幕轨：{subs:?}");
        assert_eq!(audios.len(), 1, "WAV 应有 1 条音轨：{audios:?}");
        assert!(audios[0].selected);
        assert!(chapters.is_empty());
        // 同一音轨连选 20 次幂等。
        for _ in 0..20 {
            assert!(
                player
                    .apply_effect(&Effect::SetAudioTrack(audios[0].id))
                    .unwrap()
            );
        }
        let details = player.query_details();
        let get = |label: &str| {
            details
                .iter()
                .find(|(l, _)| l == label)
                .map(|(_, v)| v.clone())
                .unwrap()
        };
        assert_eq!(get("分辨率"), MISSING, "纯音频分辨率应为缺失");
        assert_ne!(get("音频编码"), MISSING);
        assert_ne!(get("时长"), MISSING);

        drop(render);
        player.shutdown(Duration::from_secs(5));
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn thumbnail_image_ok_audio_and_missing_err() {
        let dir = test_dir("thumb");
        let bmp = dir.join("图.bmp");
        write_bmp(&bmp, 64, 48);
        let png = Player::thumbnail_at(&bmp, 0.0).expect("图片缩略图");
        assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
        assert_eq!(&png[16..20], &64u32.to_be_bytes());
        assert_eq!(&png[20..24], &48u32.to_be_bytes());
        // 连测 20 次：每次都成功且尺寸恒定（像素不强求逐字节一致）。
        for _ in 0..20 {
            let png = Player::thumbnail_at(&bmp, 0.0).expect("图片缩略图连测");
            assert_eq!(&png[16..24], &[0, 0, 0, 64, 0, 0, 0, 48]);
        }
        let wav = dir.join("声.wav");
        write_wav(&wav);
        assert!(Player::thumbnail_at(&wav, 0.0).is_err(), "纯音频应如实 Err");
        assert!(Player::thumbnail_at(&dir.join("不存在.mp4"), 0.0).is_err());
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn thumbnail_video_seek_20_times() {
        let dir = test_dir("thumb-video");
        let avi = dir.join("视频.avi");
        write_avi(&avi, 64, 48, 10, 20); // 2 秒
        // 跳转到 1.0 秒截帧，连测 20 次尺寸恒定、每次真成功。
        for _ in 0..20 {
            let png = Player::thumbnail_at(&avi, 1.0).expect("视频缩略图跳转");
            assert_eq!(&png[..8], b"\x89PNG\r\n\x1a\n");
            assert_eq!(&png[16..24], &[0, 0, 0, 64, 0, 0, 0, 48]);
        }
        std::fs::remove_dir_all(&dir).ok();
    }

    #[test]
    fn event_pump_observes_chapter_tracks() {
        let player = Player::new().expect("libmpv 创建");
        let pump = player.event_pump().expect("事件泵创建");
        let mut names = std::collections::HashSet::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline
            && !(names.contains("chapter")
                && names.contains("sid")
                && names.contains("aid")
                && names.contains("track-list"))
        {
            if let PlayerEvent::PropertyChanged { name, .. } = pump.wait_event(0.5) {
                names.insert(name);
            }
        }
        for expected in ["chapter", "sid", "aid", "track-list", "time-pos", "pause"] {
            assert!(
                names.contains(expected),
                "事件泵应观察 {expected}，实际 {names:?}"
            );
        }
        drop(pump);
        player.shutdown(Duration::from_secs(5));
    }
}
