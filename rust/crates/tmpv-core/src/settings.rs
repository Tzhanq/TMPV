//! 设置模型：版本化、单一数据源。任何入口改设置都走 Action 改
//! 这里一份，界面/播放器/平台读同一份，处处同步。
//! 序列化为 key=value 文本（无外部依赖）；损坏时 fail-closed：
//! 解析失败返回 Err，组装层回默认并提示，不带病运行。

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeMode {
    #[default]
    Dark,
    Light,
}

impl ThemeMode {
    pub fn is_dark(self) -> bool {
        self == ThemeMode::Dark
    }
    fn as_str(self) -> &'static str {
        match self {
            ThemeMode::Dark => "dark",
            ThemeMode::Light => "light",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        match value {
            "dark" => Some(ThemeMode::Dark),
            "light" => Some(ThemeMode::Light),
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
    fn as_str(self) -> &'static str {
        match self {
            Language::Zh => "zh",
            Language::En => "en",
        }
    }
    fn parse(value: &str) -> Option<Self> {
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
    fn as_str(self) -> &'static str {
        match self {
            CornerStyle::Rounded => "rounded",
            CornerStyle::Square => "square",
        }
    }
    fn parse(value: &str) -> Option<Self> {
        match value {
            "rounded" => Some(CornerStyle::Rounded),
            "square" => Some(CornerStyle::Square),
            _ => None,
        }
    }
}

/// 强调色预设（默认蓝），两主题共用同一份。
pub const ACCENT_PRESETS: [u32; 4] = [0x3b82f6, 0x22c55e, 0xa855f7, 0xf97316];

pub const SETTINGS_VERSION: u32 = 1;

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
        }
    }
}

impl Settings {
    /// 钳制到合法范围：一切数值入口共用，显示值=真实值。
    pub fn sanitized(mut self) -> Self {
        self.volume = self.volume.clamp(0.0, 500.0);
        self.regular_speed = self.regular_speed.clamp(0.1, 8.0);
        self.long_press_speed = self.long_press_speed.clamp(0.1, 8.0);
        if !ACCENT_PRESETS.contains(&self.accent) {
            self.accent = ACCENT_PRESETS[0];
        }
        self
    }

    pub fn serialize(&self) -> String {
        format!(
            "version={}\ntheme={}\nlanguage={}\naccent={:06x}\ncorner={}\nvolume={}\nregular_speed={}\nlong_press_speed={}\nplaylist_open={}\npinned={}\n",
            self.version,
            self.theme.as_str(),
            self.language.as_str(),
            self.accent,
            self.corner.as_str(),
            self.volume,
            self.regular_speed,
            self.long_press_speed,
            self.playlist_open,
            self.pinned,
        )
    }

    /// 解析；未知键忽略（向前兼容），已知键值非法或版本高于当前
    /// 返回 Err（fail-closed，组装层回默认并提示）。
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut settings = Settings::default();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let Some((key, value)) = line.split_once('=') else {
                return Err(format!("设置行损坏：{line}"));
            };
            let value = value.trim();
            match key.trim() {
                "version" => {
                    settings.version = value
                        .parse()
                        .map_err(|_| format!("设置版本损坏：{value}"))?;
                    if settings.version > SETTINGS_VERSION {
                        return Err(format!("设置版本 {} 高于当前支持", settings.version));
                    }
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
                "volume" => {
                    settings.volume = value.parse().map_err(|_| format!("音量损坏：{value}"))?
                }
                "regular_speed" => {
                    settings.regular_speed =
                        value.parse().map_err(|_| format!("倍速损坏：{value}"))?
                }
                "long_press_speed" => {
                    settings.long_press_speed = value
                        .parse()
                        .map_err(|_| format!("长按倍速损坏：{value}"))?
                }
                "playlist_open" => {
                    settings.playlist_open = parse_bool(value, "播放列表")?;
                }
                "pinned" => {
                    settings.pinned = parse_bool(value, "置顶")?;
                }
                _ => {} // 未知键忽略，向前兼容。
            }
        }
        Ok(settings.sanitized())
    }
}

fn parse_bool(value: &str, name: &str) -> Result<bool, String> {
    match value {
        "true" => Ok(true),
        "false" => Ok(false),
        _ => Err(format!("{name}值损坏：{value}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_20_times_identical() {
        let settings = Settings {
            theme: ThemeMode::Light,
            language: Language::En,
            accent: ACCENT_PRESETS[2],
            corner: CornerStyle::Square,
            volume: 250.0,
            regular_speed: 1.5,
            playlist_open: false,
            pinned: true,
            ..Settings::default()
        };
        for _ in 0..20 {
            let parsed = Settings::parse(&settings.serialize()).unwrap();
            assert_eq!(parsed, settings);
        }
    }

    #[test]
    fn corrupt_settings_fail_closed() {
        assert!(Settings::parse("theme=purple\n").is_err());
        assert!(Settings::parse("没有等号\n").is_err());
        assert!(Settings::parse("version=99\n").is_err());
        // 未知键忽略、缺失键回默认。
        let parsed = Settings::parse("future_key=1\nvolume=9999\n").unwrap();
        assert_eq!(parsed.volume, 500.0);
        assert_eq!(parsed.theme, ThemeMode::Dark);
    }
}
