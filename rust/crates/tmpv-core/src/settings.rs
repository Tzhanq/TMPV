//! 设置模型：版本化、单一数据源。任何入口改设置都走 Action 改
//! 这里一份，界面/播放器/平台读同一份，处处同步。
//! 序列化为 key=value 文本（无外部依赖）；损坏时 fail-closed：
//! 解析失败返回 Err，组装层回默认并提示，不带病运行。
//! 字符串值转义（`\`、换行、回车、制表），所以路径里的反斜杠、
//! recent 的换行分隔、resume_positions 的多行编码都能原样往返。

use crate::shortcuts::default_shortcuts_string;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
    /// 跟随系统：实际明暗由平台报的 system_dark 决定（resolve_dark）。
    System,
}

impl ThemeMode {
    /// 无系统信息时的默认明暗：Dark/System 按暗色（System 默认暗，
    /// 与旧版默认夜晚一致，不闪白），Light 为亮色。
    pub fn is_dark(self) -> bool {
        self != ThemeMode::Light
    }

    /// 结合系统明暗解析：只有 System 跟随系统，其余恒定。
    pub fn resolve_dark(self, system_dark: bool) -> bool {
        match self {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => system_dark,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
            ThemeMode::System => "system",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "dark" => Some(ThemeMode::Dark),
            "light" => Some(ThemeMode::Light),
            "system" => Some(ThemeMode::System),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Language {
    #[default]
    Zh,
    En,
}

impl Language {
    pub fn as_str(self) -> &'static str {
        match self {
            Language::Zh => "zh",
            Language::En => "en",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "zh" => Some(Language::Zh),
            "en" => Some(Language::En),
            _ => None,
        }
    }
}

/// 圆角样式全局生效（Win11 普通圆角 / Win10 方角）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CornerStyle {
    #[default]
    Rounded,
    Square,
}

impl CornerStyle {
    /// 控件圆角半径（逻辑像素），一切控件共用。
    pub fn radius(self) -> f32 {
        match self {
            CornerStyle::Rounded => 6.0,
            CornerStyle::Square => 0.0,
        }
    }
    pub fn as_str(self) -> &'static str {
        match self {
            CornerStyle::Rounded => "rounded",
            CornerStyle::Square => "square",
        }
    }
    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "rounded" => Some(CornerStyle::Rounded),
            "square" => Some(CornerStyle::Square),
            _ => None,
        }
    }
}

/// 播放模式四种真区分（无随机）：顺序/列表循环/单曲循环/播完暂停。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlayMode {
    #[default]
    Sequential,
    ListLoop,
    SingleLoop,
    StopAfter,
}

impl PlayMode {
    /// 工具栏按钮循环切换顺序：顺序→列表循环→单曲循环→播完暂停→顺序。
    pub fn next(self) -> Self {
        match self {
            PlayMode::Sequential => PlayMode::ListLoop,
            PlayMode::ListLoop => PlayMode::SingleLoop,
            PlayMode::SingleLoop => PlayMode::StopAfter,
            PlayMode::StopAfter => PlayMode::Sequential,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            PlayMode::Sequential => "sequential",
            PlayMode::ListLoop => "list_loop",
            PlayMode::SingleLoop => "single_loop",
            PlayMode::StopAfter => "stop_after",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "sequential" => Some(PlayMode::Sequential),
            "list_loop" => Some(PlayMode::ListLoop),
            "single_loop" => Some(PlayMode::SingleLoop),
            "stop_after" => Some(PlayMode::StopAfter),
            _ => None,
        }
    }
}

/// 导出当前帧格式。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportFormat {
    #[default]
    Png,
    Jpg,
}

impl ExportFormat {
    pub fn as_str(self) -> &'static str {
        match self {
            ExportFormat::Png => "png",
            ExportFormat::Jpg => "jpg",
        }
    }

    /// 文件扩展名（与 as_str 同值，导出拼文件名用）。
    pub fn extension(self) -> &'static str {
        self.as_str()
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.to_ascii_lowercase().as_str() {
            "png" => Some(ExportFormat::Png),
            "jpg" | "jpeg" => Some(ExportFormat::Jpg),
            _ => None,
        }
    }
}

/// 强调色预设（默认蓝），两主题共用同一份。
pub const ACCENT_PRESETS: [u32; 4] = [0x3b82f6, 0x22c55e, 0xa855f7, 0xf97316];

/// v2：完整版字段（透明度/播放模式/鼠标滚轮/快捷键/最近续播等）。
/// 旧 v1 设置缺失键回默认，解析后迁移到当前版本。
pub const SETTINGS_VERSION: u32 = 2;

/// 最近播放最多保留条数（有界，不无限长）。
pub const RECENT_LIMIT: usize = 50;

#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    pub version: u32,
    pub theme: ThemeMode,
    pub language: Language,
    pub accent: u32,
    pub corner: CornerStyle,
    pub volume: f64,
    pub regular_speed: f64,
    pub long_press_speed: f64,
    pub playlist_open: bool,
    pub pinned: bool,
    /// 整体透明度（百分比 0–100，含视频区；100 为不透明快路径）。
    pub opacity: f64,
    /// 背景图片皮肤路径，空 = 无。
    pub background_image: String,
    /// 启动恢复上次窗口位置（false = 绝对居中）。
    pub restore_window: bool,
    /// 上次窗口矩形（逻辑像素）；宽高为 0 表示未记录。
    pub window_x: f64,
    pub window_y: f64,
    pub window_w: f64,
    pub window_h: f64,
    pub play_mode: PlayMode,
    /// 长按倍速触发时间（毫秒，默认 300）。
    pub long_press_ms: u32,
    /// 多窗口打开方式（false = 单窗口）。
    pub multi_window: bool,
    /// 键盘行为提示（OSD）开关。
    pub keyboard_hint: bool,
    /// 记住位置续播开关。
    pub resume_playback: bool,
    /// 最近播放开关。
    pub recent_enabled: bool,
    /// 同名字幕自动加载开关。
    pub same_name_subtitle: bool,
    /// 播放中防休眠开关。
    pub prevent_sleep: bool,
    /// 媒体键开关。
    pub media_keys: bool,
    /// 音频输出设备名，空 = 系统默认。
    pub audio_device: String,
    /// 导出保存目录，空 = 组装层动态取桌面（不写死路径）。
    pub export_dir: String,
    pub export_format: ExportFormat,
    /// 鼠标动作（动作名字符串，与快捷键动作名同一套）。
    pub mouse_click: String,
    pub mouse_double_click: String,
    pub mouse_middle: String,
    pub mouse_side_back: String,
    pub mouse_side_forward: String,
    /// 滚轮组合动作：none/zoom/volume。
    pub wheel_plain: String,
    pub wheel_ctrl: String,
    pub wheel_shift: String,
    pub wheel_alt: String,
    /// 快捷键编码 `action=key1|key2;...`（见 shortcuts 模块）。
    pub shortcuts: String,
    /// 最近播放：换行分隔路径，最新在前（序列化时转义换行）。
    pub recent: String,
    /// 续播位置：每行 `路径\t秒数`（序列化时转义）。
    pub resume_positions: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            version: SETTINGS_VERSION,
            theme: ThemeMode::Dark,
            language: Language::Zh,
            accent: ACCENT_PRESETS[0],
            corner: CornerStyle::Rounded,
            volume: 100.0,
            regular_speed: 1.0,
            long_press_speed: 3.0,
            playlist_open: true,
            pinned: false,
            opacity: 100.0,
            background_image: String::new(),
            restore_window: false,
            window_x: 0.0,
            window_y: 0.0,
            window_w: 0.0,
            window_h: 0.0,
            play_mode: PlayMode::Sequential,
            long_press_ms: 300,
            multi_window: false,
            keyboard_hint: true,
            resume_playback: false,
            recent_enabled: true,
            same_name_subtitle: true,
            prevent_sleep: true,
            media_keys: true,
            audio_device: String::new(),
            export_dir: String::new(),
            export_format: ExportFormat::Png,
            mouse_click: "play_pause".to_string(),
            mouse_double_click: "fullscreen".to_string(),
            mouse_middle: "borderless".to_string(),
            mouse_side_back: "previous".to_string(),
            mouse_side_forward: "next".to_string(),
            wheel_plain: "none".to_string(),
            wheel_ctrl: "zoom".to_string(),
            wheel_shift: "none".to_string(),
            wheel_alt: "none".to_string(),
            shortcuts: default_shortcuts_string(),
            recent: String::new(),
            resume_positions: String::new(),
        }
    }
}

impl Settings {
    /// 钳制到合法范围：一切数值入口共用，显示值=真实值。
    /// 非有限值（NaN/无穷）回该字段默认值，不带病运行。
    pub fn sanitized(mut self) -> Self {
        let defaults = Settings::default();
        self.version = SETTINGS_VERSION;
        self.volume = clamp_finite(self.volume, 0.0, 500.0, defaults.volume);
        self.regular_speed = clamp_finite(self.regular_speed, 0.1, 8.0, defaults.regular_speed);
        self.long_press_speed =
            clamp_finite(self.long_press_speed, 0.1, 8.0, defaults.long_press_speed);
        self.opacity = clamp_finite(self.opacity, 0.0, 100.0, defaults.opacity);
        self.window_x = finite_or(self.window_x, 0.0);
        self.window_y = finite_or(self.window_y, 0.0);
        self.window_w = clamp_finite(self.window_w, 0.0, 100_000.0, 0.0);
        self.window_h = clamp_finite(self.window_h, 0.0, 100_000.0, 0.0);
        self.long_press_ms = self.long_press_ms.clamp(50, 5_000);
        if !ACCENT_PRESETS.contains(&self.accent) {
            self.accent = ACCENT_PRESETS[0];
        }
        // 鼠标/滚轮动作名去空白；空值回默认动作，不出现无动作的死设置。
        for (value, fallback) in [
            (&mut self.mouse_click, defaults.mouse_click.as_str()),
            (
                &mut self.mouse_double_click,
                defaults.mouse_double_click.as_str(),
            ),
            (&mut self.mouse_middle, defaults.mouse_middle.as_str()),
            (&mut self.mouse_side_back, defaults.mouse_side_back.as_str()),
            (
                &mut self.mouse_side_forward,
                defaults.mouse_side_forward.as_str(),
            ),
            (&mut self.wheel_plain, defaults.wheel_plain.as_str()),
            (&mut self.wheel_ctrl, defaults.wheel_ctrl.as_str()),
            (&mut self.wheel_shift, defaults.wheel_shift.as_str()),
            (&mut self.wheel_alt, defaults.wheel_alt.as_str()),
        ] {
            let trimmed = value.trim().to_string();
            *value = if trimmed.is_empty() {
                fallback.to_string()
            } else {
                trimmed
            };
        }
        if self.shortcuts.trim().is_empty() {
            self.shortcuts = defaults.shortcuts;
        }
        self
    }

    pub fn serialize(&self) -> String {
        let mut out = String::new();
        let mut line = |key: &str, value: &str| {
            out.push_str(key);
            out.push('=');
            out.push_str(value);
            out.push('\n');
        };
        line("version", &self.version.to_string());
        line("theme", self.theme.as_str());
        line("language", self.language.as_str());
        line("accent", &format!("{:06x}", self.accent));
        line("corner", self.corner.as_str());
        line("volume", &self.volume.to_string());
        line("regular_speed", &self.regular_speed.to_string());
        line("long_press_speed", &self.long_press_speed.to_string());
        line("playlist_open", &self.playlist_open.to_string());
        line("pinned", &self.pinned.to_string());
        line("opacity", &self.opacity.to_string());
        line("background_image", &escape_value(&self.background_image));
        line("restore_window", &self.restore_window.to_string());
        line("window_x", &self.window_x.to_string());
        line("window_y", &self.window_y.to_string());
        line("window_w", &self.window_w.to_string());
        line("window_h", &self.window_h.to_string());
        line("play_mode", self.play_mode.as_str());
        line("long_press_ms", &self.long_press_ms.to_string());
        line("multi_window", &self.multi_window.to_string());
        line("keyboard_hint", &self.keyboard_hint.to_string());
        line("resume_playback", &self.resume_playback.to_string());
        line("recent_enabled", &self.recent_enabled.to_string());
        line("same_name_subtitle", &self.same_name_subtitle.to_string());
        line("prevent_sleep", &self.prevent_sleep.to_string());
        line("media_keys", &self.media_keys.to_string());
        line("audio_device", &escape_value(&self.audio_device));
        line("export_dir", &escape_value(&self.export_dir));
        line("export_format", self.export_format.as_str());
        line("mouse_click", &escape_value(&self.mouse_click));
        line(
            "mouse_double_click",
            &escape_value(&self.mouse_double_click),
        );
        line("mouse_middle", &escape_value(&self.mouse_middle));
        line("mouse_side_back", &escape_value(&self.mouse_side_back));
        line(
            "mouse_side_forward",
            &escape_value(&self.mouse_side_forward),
        );
        line("wheel_plain", &escape_value(&self.wheel_plain));
        line("wheel_ctrl", &escape_value(&self.wheel_ctrl));
        line("wheel_shift", &escape_value(&self.wheel_shift));
        line("wheel_alt", &escape_value(&self.wheel_alt));
        line("shortcuts", &escape_value(&self.shortcuts));
        line("recent", &escape_value(&self.recent));
        line("resume_positions", &escape_value(&self.resume_positions));
        out
    }

    /// 解析；未知键忽略（向前兼容），缺失键回默认（旧设置兼容），
    /// 已知键值非法或版本高于当前返回 Err（fail-closed）。
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut settings = Settings::default();
        for raw_line in text.lines() {
            let line = raw_line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("设置行损坏：{line}"));
            };
            let value = value.trim();
            match key.trim() {
                "version" => {
                    let version: u32 = value
                        .parse()
                        .map_err(|_| format!("设置版本损坏：{value}"))?;
                    if version > SETTINGS_VERSION {
                        return Err(format!("设置版本 {version} 高于当前支持"));
                    }
                    settings.version = version;
                }
                "theme" => {
                    settings.theme =
                        ThemeMode::parse(value).ok_or_else(|| format!("主题值损坏：{value}"))?
                }
                "language" => {
                    settings.language =
                        Language::parse(value).ok_or_else(|| format!("语言值损坏：{value}"))?
                }
                "accent" => {
                    settings.accent = u32::from_str_radix(value, 16)
                        .map_err(|_| format!("强调色损坏：{value}"))?
                }
                "corner" => {
                    settings.corner =
                        CornerStyle::parse(value).ok_or_else(|| format!("圆角值损坏：{value}"))?
                }
                "volume" => settings.volume = parse_f64(value, "音量")?,
                "regular_speed" => settings.regular_speed = parse_f64(value, "倍速")?,
                "long_press_speed" => settings.long_press_speed = parse_f64(value, "长按倍速")?,
                "playlist_open" => settings.playlist_open = parse_bool(value, "播放列表")?,
                "pinned" => settings.pinned = parse_bool(value, "置顶")?,
                "opacity" => settings.opacity = parse_f64(value, "透明度")?,
                "background_image" => settings.background_image = unescape_value(value),
                "restore_window" => settings.restore_window = parse_bool(value, "恢复窗口位置")?,
                "window_x" => settings.window_x = parse_f64(value, "窗口X")?,
                "window_y" => settings.window_y = parse_f64(value, "窗口Y")?,
                "window_w" => settings.window_w = parse_f64(value, "窗口宽")?,
                "window_h" => settings.window_h = parse_f64(value, "窗口高")?,
                "play_mode" => {
                    settings.play_mode =
                        PlayMode::parse(value).ok_or_else(|| format!("播放模式损坏：{value}"))?
                }
                "long_press_ms" => {
                    settings.long_press_ms = value
                        .parse()
                        .map_err(|_| format!("长按触发时间损坏：{value}"))?
                }
                "multi_window" => settings.multi_window = parse_bool(value, "多窗口")?,
                "keyboard_hint" => settings.keyboard_hint = parse_bool(value, "键盘提示")?,
                "resume_playback" => settings.resume_playback = parse_bool(value, "续播")?,
                "recent_enabled" => settings.recent_enabled = parse_bool(value, "最近播放")?,
                "same_name_subtitle" => {
                    settings.same_name_subtitle = parse_bool(value, "同名字幕")?
                }
                "prevent_sleep" => settings.prevent_sleep = parse_bool(value, "防休眠")?,
                "media_keys" => settings.media_keys = parse_bool(value, "媒体键")?,
                "audio_device" => settings.audio_device = unescape_value(value),
                "export_dir" => settings.export_dir = unescape_value(value),
                "export_format" => {
                    settings.export_format = ExportFormat::parse(value)
                        .ok_or_else(|| format!("导出格式损坏：{value}"))?
                }
                "mouse_click" => settings.mouse_click = unescape_value(value),
                "mouse_double_click" => settings.mouse_double_click = unescape_value(value),
                "mouse_middle" => settings.mouse_middle = unescape_value(value),
                "mouse_side_back" => settings.mouse_side_back = unescape_value(value),
                "mouse_side_forward" => settings.mouse_side_forward = unescape_value(value),
                "wheel_plain" => settings.wheel_plain = unescape_value(value),
                "wheel_ctrl" => settings.wheel_ctrl = unescape_value(value),
                "wheel_shift" => settings.wheel_shift = unescape_value(value),
                "wheel_alt" => settings.wheel_alt = unescape_value(value),
                "shortcuts" => settings.shortcuts = unescape_value(value),
                "recent" => settings.recent = unescape_value(value),
                "resume_positions" => settings.resume_positions = unescape_value(value),
                _ => {} // 未知键忽略，向前兼容。
            }
        }
        Ok(settings.sanitized())
    }

    /// 最近播放路径列表（最新在前）。
    pub fn recent_paths(&self) -> Vec<String> {
        self.recent
            .lines()
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// 记录一条最近播放：去重后置顶，有界截断。开关关闭时不记录。
    pub fn push_recent(&mut self, path: &str) {
        if !self.recent_enabled || path.trim().is_empty() {
            return;
        }
        let mut paths: Vec<String> = self
            .recent_paths()
            .into_iter()
            .filter(|p| p != path)
            .collect();
        paths.insert(0, path.to_string());
        paths.truncate(RECENT_LIMIT);
        self.recent = paths.join("\n");
    }

    /// 清空最近播放。
    pub fn clear_recent(&mut self) {
        self.recent.clear();
    }

    /// 某路径的续播位置（秒），无记录返回 None。
    pub fn resume_position(&self, path: &str) -> Option<f64> {
        self.resume_positions.lines().find_map(|line| {
            let (p, secs) = line.rsplit_once('\t')?;
            if unescape_value(p) == path {
                secs.parse::<f64>()
                    .ok()
                    .filter(|s| s.is_finite() && *s > 0.0)
            } else {
                None
            }
        })
    }

    /// 记录/更新续播位置；秒数 <=0 或非有限时删除该条（播完不续播）。
    pub fn set_resume_position(&mut self, path: &str, seconds: f64) {
        let mut lines: Vec<String> = self
            .resume_positions
            .lines()
            .filter(|line| {
                line.rsplit_once('\t')
                    .map(|(p, _)| unescape_value(p) != path)
                    .unwrap_or(false)
            })
            .map(str::to_string)
            .collect();
        if seconds.is_finite() && seconds > 0.0 {
            lines.push(format!("{}\t{seconds}", escape_value(path)));
        }
        self.resume_positions = lines.join("\n");
    }
}

fn clamp_finite(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

fn finite_or(value: f64, fallback: f64) -> f64 {
    if value.is_finite() { value } else { fallback }
}

fn parse_f64(value: &str, name: &str) -> Result<f64, String> {
    value.parse().map_err(|_| format!("{name}损坏：{value}"))
}

fn parse_bool(value: &str, name: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("{name}值损坏：{value}")),
    }
}

/// 字符串值转义：一份规则。`\` 先转义，换行/回车/制表写成两字符，
/// 保证一个设置永远占一行、路径反斜杠原样往返。
pub fn escape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            _ => out.push(c),
        }
    }
    out
}

/// escape_value 的逆操作；未知转义保留原字符（旧文件手写路径容错）。
pub fn unescape_value(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('t') => out.push('\t'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn full_settings() -> Settings {
        Settings {
            theme: ThemeMode::System,
            language: Language::En,
            accent: ACCENT_PRESETS[2],
            corner: CornerStyle::Square,
            volume: 250.0,
            regular_speed: 1.5,
            long_press_speed: 2.0,
            playlist_open: false,
            pinned: true,
            opacity: 85.0,
            background_image: r"C:\图片\背景 1.png".to_string(),
            restore_window: true,
            window_x: -100.0,
            window_y: 40.0,
            window_w: 1240.0,
            window_h: 720.0,
            play_mode: PlayMode::ListLoop,
            long_press_ms: 450,
            multi_window: true,
            keyboard_hint: false,
            resume_playback: true,
            recent_enabled: false,
            same_name_subtitle: false,
            prevent_sleep: false,
            media_keys: false,
            audio_device: "扬声器 (USB)".to_string(),
            export_dir: r"D:\导出\帧".to_string(),
            export_format: ExportFormat::Jpg,
            mouse_click: "none".to_string(),
            wheel_plain: "volume".to_string(),
            shortcuts: "play_pause=P;fullscreen=".to_string(),
            recent: "/m/a.mp4\n/m/b c.jpg".to_string(),
            resume_positions: "/m/a.mp4\t42.5".to_string(),
            ..Settings::default()
        }
    }

    #[test]
    fn round_trip_20_times_identical() {
        let settings = full_settings();
        for _ in 0..20 {
            let parsed = Settings::parse(&settings.serialize()).unwrap();
            assert_eq!(parsed, settings);
        }
    }

    #[test]
    fn old_v1_settings_compatible_20_times() {
        // 旧版只有十个键：缺失回默认，版本迁移到当前。
        let old = "version=1\ntheme=light\nlanguage=en\naccent=22c55e\ncorner=square\nvolume=120\nregular_speed=1.5\nlong_press_speed=3\nplaylist_open=false\npinned=true\n";
        for _ in 0..20 {
            let parsed = Settings::parse(old).unwrap();
            assert_eq!(parsed.version, SETTINGS_VERSION);
            assert_eq!(parsed.theme, ThemeMode::Light);
            assert_eq!(parsed.volume, 120.0);
            assert_eq!(parsed.opacity, 100.0);
            assert_eq!(parsed.play_mode, PlayMode::Sequential);
            assert_eq!(parsed.long_press_ms, 300);
            assert!(parsed.keyboard_hint);
            assert!(parsed.recent_enabled);
            assert!(parsed.same_name_subtitle);
            assert!(parsed.prevent_sleep);
            assert!(parsed.media_keys);
            assert_eq!(parsed.export_format, ExportFormat::Png);
            assert_eq!(parsed.mouse_middle, "borderless");
            assert_eq!(parsed.wheel_ctrl, "zoom");
            assert!(!parsed.shortcuts.is_empty());
        }
    }

    #[test]
    fn corrupt_settings_fail_closed() {
        assert!(Settings::parse("theme=purple\n").is_err());
        assert!(Settings::parse("没有等号\n").is_err());
        assert!(Settings::parse("version=99\n").is_err());
        assert!(Settings::parse("play_mode=random\n").is_err());
        assert!(Settings::parse("export_format=bmp\n").is_err());
        assert!(Settings::parse("opacity=abc\n").is_err());
        // 未知键忽略、缺失键回默认、超范围钳制。
        let parsed = Settings::parse("future_key=1\nvolume=9999\nopacity=250\n").unwrap();
        assert_eq!(parsed.volume, 500.0);
        assert_eq!(parsed.opacity, 100.0);
        assert_eq!(parsed.theme, ThemeMode::Dark);
    }

    #[test]
    fn clamping_20_times_idempotent() {
        for _ in 0..20 {
            let s = Settings {
                volume: -5.0,
                opacity: -1.0,
                long_press_ms: 1,
                window_w: -10.0,
                regular_speed: f64::NAN,
                ..Settings::default()
            }
            .sanitized();
            assert_eq!(s.volume, 0.0);
            assert_eq!(s.opacity, 0.0);
            assert_eq!(s.long_press_ms, 50);
            assert_eq!(s.window_w, 0.0);
            assert_eq!(s.regular_speed, 1.0);
            // 钳制本身幂等：再钳一次不变（影响面：其他字段恒定）。
            assert_eq!(s.clone().sanitized(), s);
        }
    }

    #[test]
    fn theme_system_resolve_20_times() {
        for _ in 0..20 {
            assert!(ThemeMode::Dark.is_dark());
            assert!(!ThemeMode::Light.is_dark());
            assert!(ThemeMode::System.is_dark()); // 无系统信息默认暗
            assert!(ThemeMode::System.resolve_dark(true));
            assert!(!ThemeMode::System.resolve_dark(false));
            assert!(ThemeMode::Dark.resolve_dark(false));
            assert!(!ThemeMode::Light.resolve_dark(true));
        }
    }

    #[test]
    fn play_mode_cycle_20_times() {
        let mut mode = PlayMode::Sequential;
        for _ in 0..20 {
            mode = mode.next();
        }
        assert_eq!(mode, PlayMode::Sequential); // 20 = 4 的倍数，回到起点
        assert_eq!(PlayMode::parse("list_loop"), Some(PlayMode::ListLoop));
        assert_eq!(ExportFormat::Jpg.extension(), "jpg");
    }

    #[test]
    fn recent_and_resume_20_times() {
        let mut s = Settings::default();
        for round in 0..20 {
            s.push_recent("/m/a.mp4");
            s.push_recent("/m/b.mp4");
            // 去重+置顶：恒定两条，最新在前，不随次数增长。
            assert_eq!(s.recent_paths(), vec!["/m/b.mp4", "/m/a.mp4"]);
            s.set_resume_position("/m/a.mp4", 10.0 + round as f64);
            assert_eq!(s.resume_position("/m/a.mp4"), Some(10.0 + round as f64));
            // 往返后 recent/resume 原样（换行与制表转义正确）。
            let parsed = Settings::parse(&s.serialize()).unwrap();
            assert_eq!(parsed.recent_paths(), s.recent_paths());
            assert_eq!(
                parsed.resume_position("/m/a.mp4"),
                s.resume_position("/m/a.mp4")
            );
        }
        // 播完（0 秒）删除续播记录；开关关时不记最近。
        s.set_resume_position("/m/a.mp4", 0.0);
        assert_eq!(s.resume_position("/m/a.mp4"), None);
        s.recent_enabled = false;
        s.push_recent("/m/c.mp4");
        assert_eq!(s.recent_paths().len(), 2);
        s.clear_recent();
        assert!(s.recent_paths().is_empty());
    }
}
