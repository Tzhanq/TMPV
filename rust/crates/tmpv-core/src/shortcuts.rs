//! 快捷键绑定模型：单一数据源。默认表来自完整版计划 2.10，
//! 一切入口（按钮/菜单/快捷键/鼠标）最终走同一个 Action；
//! 这里只管「键 -> 动作名」的绑定、序列化与冲突检测，不执行动作。
//!
//! 编码格式：`action=key1|key2;action2=key3`，空绑定写 `action=`。
//! 键名规范化：一份规则处处一致（修饰键顺序 Ctrl/Alt/Shift/Meta、
//! 单字母大写、命名键首字母大写），所以 `ctrl+o` 与 `Ctrl+O` 是同一个键，
//! 冲突检测与查找都按规范化后的键比较，不会出现「看起来一样却不冲突」。

/// 默认绑定表（计划 2.10 全部 + 可绑但无默认键的功能，空切片表示未绑）。
/// 顺序即设置页展示顺序，序列化保持此序。
pub const DEFAULT_BINDINGS: &[(&str, &[&str])] = &[
    ("play_pause", &["Space"]),
    ("fullscreen", &["F"]),
    ("seek_back", &["A", "←"]),
    ("seek_forward", &["D", "→"]),
    ("previous", &["["]),
    ("next", &["]"]),
    ("frame_back", &[","]),
    ("frame_forward", &["."]),
    ("ab_loop", &["L"]),
    ("play_mode", &["R"]),
    ("subtitle", &["S"]),
    ("audio_track", &["T"]),
    ("speed_panel", &["V"]),
    ("details", &["I"]),
    ("volume_up", &["↑"]),
    ("volume_down", &["↓"]),
    ("mute", &["M"]),
    ("add_file", &["Ctrl+O"]),
    ("open_folder", &["Ctrl+Shift+O"]),
    ("copy_frame", &["Ctrl+C"]),
    ("reset_zoom", &["Home"]),
    ("info_overlay", &["Tab"]),
    ("exit_fullscreen", &["Esc"]),
    // 以下功能可绑键但无默认键（计划未给默认值，不自作主张占用按键）。
    ("borderless", &[]),
    ("export_frame", &[]),
    ("rotate_cw", &[]),
    ("rotate_ccw", &[]),
    ("rotate_180", &[]),
    ("rotate_reset", &[]),
    ("aspect", &[]),
    ("crop", &[]),
    ("chapter", &[]),
    ("clear_playlist", &[]),
    ("remaining", &[]),
    ("playlist", &[]),
    ("pin", &[]),
    ("theme", &[]),
    ("settings", &[]),
    ("about", &[]),
    ("close", &[]),
];

/// 一份快捷键绑定表：动作名 -> 键列表（保序，未知动作保留以便向前兼容）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Shortcuts {
    entries: Vec<(String, Vec<String>)>,
}

impl Default for Shortcuts {
    fn default() -> Self {
        Self::defaults()
    }
}

impl Shortcuts {
    /// 默认绑定表。
    pub fn defaults() -> Self {
        Self {
            entries: DEFAULT_BINDINGS
                .iter()
                .map(|(action, keys)| {
                    (
                        (*action).to_string(),
                        keys.iter().map(|k| (*k).to_string()).collect(),
                    )
                })
                .collect(),
        }
    }

    /// 解析编码字符串。空字符串 = 默认表（旧设置无此字段时回默认）；
    /// 非空时以解析结果为准，缺失的默认动作补默认绑定（新版本新增功能
    /// 自动有键），显式写成 `action=` 的是用户主动清空，不回填。
    /// 损坏片段（无 `=`）跳过，不带病崩溃；未知动作保留。
    pub fn parse(text: &str) -> Self {
        if text.trim().is_empty() {
            return Self::defaults();
        }
        let mut entries: Vec<(String, Vec<String>)> = Vec::new();
        for part in text.split(';') {
            let part = part.trim();
            if part.is_empty() {
                continue;
            }
            let Some((action, keys)) = part.split_once('=') else {
                continue;
            };
            let action = action.trim();
            if action.is_empty() {
                continue;
            }
            let mut parsed: Vec<String> = Vec::new();
            for key in keys.split('|') {
                let key = normalize_key(key);
                if !key.is_empty() && !parsed.contains(&key) {
                    parsed.push(key);
                }
            }
            // 同一动作重复出现：合并去重，不产生两行。
            if let Some((_, existing)) = entries.iter_mut().find(|(a, _)| a == action) {
                for key in parsed {
                    if !existing.contains(&key) {
                        existing.push(key);
                    }
                }
            } else {
                entries.push((action.to_string(), parsed));
            }
        }
        // 补齐缺失的默认动作（保持默认表顺序在前、未知动作在后）。
        let mut merged: Vec<(String, Vec<String>)> = Vec::new();
        for (action, keys) in DEFAULT_BINDINGS {
            if let Some(pos) = entries.iter().position(|(a, _)| a == action) {
                merged.push(entries.remove(pos));
            } else {
                merged.push((
                    (*action).to_string(),
                    keys.iter().map(|k| (*k).to_string()).collect(),
                ));
            }
        }
        merged.extend(entries);
        Self { entries: merged }
    }

    /// 序列化为 `action=key1|key2;...`。空绑定保留 `action=`，
    /// 这样「主动清空」与「缺失回默认」在往返后仍可区分。
    pub fn serialize(&self) -> String {
        self.entries
            .iter()
            .map(|(action, keys)| format!("{action}={}", keys.join("|")))
            .collect::<Vec<_>>()
            .join(";")
    }

    /// 全部条目（保序），设置页按此渲染。
    pub fn entries(&self) -> &[(String, Vec<String>)] {
        &self.entries
    }

    /// 某动作的绑定键；未知动作返回空切片。
    pub fn bindings_for(&self, action: &str) -> &[String] {
        self.entries
            .iter()
            .find(|(a, _)| a == action)
            .map(|(_, keys)| keys.as_slice())
            .unwrap_or(&[])
    }

    /// 覆盖某动作的全部绑定，返回与新键冲突的其他动作名列表
    /// （冲突可保留、设置页飘红提示，计划 2.9；这里不擅自删别人的键）。
    /// 键先规范化并去重；未知动作追加到表尾。
    pub fn set_binding(&mut self, action: &str, keys: Vec<String>) -> Vec<String> {
        let mut normalized: Vec<String> = Vec::new();
        for key in keys {
            let key = normalize_key(&key);
            if !key.is_empty() && !normalized.contains(&key) {
                normalized.push(key);
            }
        }
        let conflicts = self.conflicts_for(action, &normalized);
        if let Some((_, existing)) = self.entries.iter_mut().find(|(a, _)| a == action) {
            *existing = normalized;
        } else {
            self.entries.push((action.to_string(), normalized));
        }
        conflicts
    }

    /// 给某动作追加一个键，返回冲突的其他动作名列表。
    pub fn add_binding(&mut self, action: &str, key: &str) -> Vec<String> {
        let mut keys = self.bindings_for(action).to_vec();
        keys.push(key.to_string());
        self.set_binding(action, keys)
    }

    /// 删除某动作的一个键（设置页 ✕）。不存在则无操作，幂等。
    pub fn remove_binding(&mut self, action: &str, key: &str) {
        let key = normalize_key(key);
        if let Some((_, keys)) = self.entries.iter_mut().find(|(a, _)| a == action) {
            keys.retain(|k| k != &key);
        }
    }

    /// 键 -> 动作名（按键时查表）。按规范化键匹配；
    /// 冲突时返回表序第一个（设置页已飘红提示，用户可保留但触发确定）。
    pub fn action_for_key(&self, key: &str) -> Option<&str> {
        let key = normalize_key(key);
        if key.is_empty() {
            return None;
        }
        self.entries
            .iter()
            .find(|(_, keys)| keys.contains(&key))
            .map(|(action, _)| action.as_str())
    }

    /// 全部冲突：(键, 动作列表)，供设置页飘红。无冲突返回空。
    pub fn conflicts(&self) -> Vec<(String, Vec<String>)> {
        let mut seen: Vec<(String, Vec<String>)> = Vec::new();
        for (action, keys) in &self.entries {
            for key in keys {
                if let Some((_, actions)) = seen.iter_mut().find(|(k, _)| k == key) {
                    if !actions.contains(action) {
                        actions.push(action.clone());
                    }
                } else {
                    seen.push((key.clone(), vec![action.clone()]));
                }
            }
        }
        seen.retain(|(_, actions)| actions.len() > 1);
        seen
    }

    fn conflicts_for(&self, action: &str, keys: &[String]) -> Vec<String> {
        let mut conflicts: Vec<String> = Vec::new();
        for (other, other_keys) in &self.entries {
            if other == action {
                continue;
            }
            if other_keys.iter().any(|k| keys.contains(k)) && !conflicts.contains(other) {
                conflicts.push(other.clone());
            }
        }
        conflicts
    }
}

/// 默认绑定的编码字符串（Settings.shortcuts 的默认值）。
pub fn default_shortcuts_string() -> String {
    Shortcuts::defaults().serialize()
}

/// 键名规范化：一份规则。修饰键统一顺序与写法，主键单字母大写、
/// 命名键首字母大写、符号/方向键原样。空输入返回空串。
pub fn normalize_key(key: &str) -> String {
    // 单个空格就是空格键本身，先判再 trim，否则会被 trim 吃掉。
    if key == " " {
        return "Space".to_string();
    }
    let key = key.trim();
    if key.is_empty() {
        return String::new();
    }
    let mut modifiers: Vec<&'static str> = Vec::new();
    let mut main = String::new();
    for part in key.split('+') {
        let part = part.trim();
        if part.is_empty() {
            continue;
        }
        match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => push_unique(&mut modifiers, "Ctrl"),
            "alt" => push_unique(&mut modifiers, "Alt"),
            "shift" => push_unique(&mut modifiers, "Shift"),
            "meta" | "cmd" | "command" | "win" | "super" => push_unique(&mut modifiers, "Meta"),
            _ => main = normalize_main_key(part),
        }
    }
    if main.is_empty() {
        return String::new();
    }
    // 修饰键固定顺序：Ctrl/Alt/Shift/Meta，写法不同顺序不同仍是同一个键。
    let order = ["Ctrl", "Alt", "Shift", "Meta"];
    let mut parts: Vec<String> = order
        .iter()
        .filter(|m| modifiers.contains(m))
        .map(|m| (*m).to_string())
        .collect();
    parts.push(main);
    parts.join("+")
}

fn push_unique(list: &mut Vec<&'static str>, value: &'static str) {
    if !list.contains(&value) {
        list.push(value);
    }
}

fn normalize_main_key(part: &str) -> String {
    match part.to_ascii_lowercase().as_str() {
        "space" | "spacebar" => "Space".to_string(),
        "esc" | "escape" => "Esc".to_string(),
        "tab" => "Tab".to_string(),
        "home" => "Home".to_string(),
        "end" => "End".to_string(),
        "enter" | "return" => "Enter".to_string(),
        "left" => "←".to_string(),
        "right" => "→".to_string(),
        "up" => "↑".to_string(),
        "down" => "↓".to_string(),
        _ => {
            let mut chars = part.chars();
            match (chars.next(), chars.next()) {
                // 单字符：字母大写，符号原样（[ ] , . 等）。
                (Some(c), None) => c.to_uppercase().collect(),
                // 多字符命名键（F1、PageUp 等）：首字母大写其余原样。
                _ => {
                    let mut out = String::new();
                    for (i, c) in part.chars().enumerate() {
                        if i == 0 {
                            out.extend(c.to_uppercase());
                        } else {
                            out.push(c);
                        }
                    }
                    out
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_cover_plan_2_10() {
        let s = Shortcuts::defaults();
        // 计划 2.10 全部默认键逐项核对。
        assert_eq!(s.action_for_key("Space"), Some("play_pause"));
        assert_eq!(s.action_for_key("F"), Some("fullscreen"));
        assert_eq!(s.action_for_key("A"), Some("seek_back"));
        assert_eq!(s.action_for_key("←"), Some("seek_back"));
        assert_eq!(s.action_for_key("D"), Some("seek_forward"));
        assert_eq!(s.action_for_key("→"), Some("seek_forward"));
        assert_eq!(s.action_for_key("["), Some("previous"));
        assert_eq!(s.action_for_key("]"), Some("next"));
        assert_eq!(s.action_for_key(","), Some("frame_back"));
        assert_eq!(s.action_for_key("."), Some("frame_forward"));
        assert_eq!(s.action_for_key("L"), Some("ab_loop"));
        assert_eq!(s.action_for_key("R"), Some("play_mode"));
        assert_eq!(s.action_for_key("S"), Some("subtitle"));
        assert_eq!(s.action_for_key("T"), Some("audio_track"));
        assert_eq!(s.action_for_key("V"), Some("speed_panel"));
        assert_eq!(s.action_for_key("I"), Some("details"));
        assert_eq!(s.action_for_key("↑"), Some("volume_up"));
        assert_eq!(s.action_for_key("↓"), Some("volume_down"));
        assert_eq!(s.action_for_key("M"), Some("mute"));
        assert_eq!(s.action_for_key("Ctrl+O"), Some("add_file"));
        assert_eq!(s.action_for_key("Ctrl+Shift+O"), Some("open_folder"));
        assert_eq!(s.action_for_key("Ctrl+C"), Some("copy_frame"));
        assert_eq!(s.action_for_key("Home"), Some("reset_zoom"));
        assert_eq!(s.action_for_key("Tab"), Some("info_overlay"));
        assert_eq!(s.action_for_key("Esc"), Some("exit_fullscreen"));
        assert!(s.conflicts().is_empty());
    }

    #[test]
    fn round_trip_20_times_identical_and_cleared_stays_cleared() {
        let mut s = Shortcuts::defaults();
        s.set_binding("play_pause", vec![]);
        s.set_binding("export_frame", vec!["ctrl+e".into()]);
        for _ in 0..20 {
            let parsed = Shortcuts::parse(&s.serialize());
            assert_eq!(parsed, s);
            // 主动清空的动作往返后不回填默认；其他绑定不受影响。
            assert!(parsed.bindings_for("play_pause").is_empty());
            assert_eq!(parsed.bindings_for("export_frame"), ["Ctrl+E"]);
            assert_eq!(parsed.action_for_key("F"), Some("fullscreen"));
        }
    }

    #[test]
    fn parse_empty_and_missing_actions_fall_back_to_defaults() {
        assert_eq!(Shortcuts::parse(""), Shortcuts::defaults());
        // 旧设置只有一部分动作：缺失补默认，已写的以写为准。
        let parsed = Shortcuts::parse("play_pause=P;future_action=Q");
        assert_eq!(parsed.bindings_for("play_pause"), ["P"]);
        assert_eq!(parsed.action_for_key("F"), Some("fullscreen"));
        assert_eq!(parsed.bindings_for("future_action"), ["Q"]);
    }

    #[test]
    fn set_binding_conflict_20_times_and_others_untouched() {
        // 连测20次+影响面：反复把 Space 绑给 fullscreen，
        // 每次都报 play_pause 冲突，其他绑定恒定不漂移。
        let mut s = Shortcuts::defaults();
        for _ in 0..20 {
            let conflicts = s.set_binding("fullscreen", vec!["space".into()]);
            assert_eq!(conflicts, vec!["play_pause".to_string()]);
            assert_eq!(s.bindings_for("seek_back"), ["A", "←"]);
            assert_eq!(s.action_for_key("Ctrl+O"), Some("add_file"));
        }
        assert_eq!(s.conflicts().len(), 1);
        // 改回 F 后冲突消失，play_pause 恢复独占 Space。
        assert!(s.set_binding("fullscreen", vec!["F".into()]).is_empty());
        assert!(s.conflicts().is_empty());
        assert_eq!(s.action_for_key("Space"), Some("play_pause"));
    }

    #[test]
    fn key_normalization_one_rule_20_times() {
        let s = Shortcuts::defaults();
        for _ in 0..20 {
            assert_eq!(s.action_for_key("ctrl+o"), Some("add_file"));
            assert_eq!(s.action_for_key("shift+ctrl+o"), Some("open_folder"));
            assert_eq!(s.action_for_key(" "), Some("play_pause"));
            assert_eq!(s.action_for_key("left"), Some("seek_back"));
            assert_eq!(s.action_for_key("escape"), Some("exit_fullscreen"));
            assert_eq!(s.action_for_key(""), None);
            assert_eq!(s.action_for_key("Z"), None);
        }
    }

    #[test]
    fn add_remove_binding_20_times_idempotent() {
        let mut s = Shortcuts::defaults();
        for _ in 0..20 {
            assert!(s.add_binding("export_frame", "Ctrl+E").is_empty());
            assert_eq!(s.bindings_for("export_frame"), ["Ctrl+E"]);
            s.remove_binding("export_frame", "ctrl+e");
            assert!(s.bindings_for("export_frame").is_empty());
            // 删不存在的键幂等无操作，不影响其他动作。
            s.remove_binding("export_frame", "Ctrl+E");
            assert_eq!(s.action_for_key("Space"), Some("play_pause"));
        }
    }
}
