using System.IO;
using System.Text;
using System.Text.Json;
using System.Text.Json.Serialization;

namespace TMPV.Settings;

public sealed class AppSettings
{
    public int SettingsVersion { get; set; } = 0;
    // 外观
    public string Language { get; set; } = "中文";      // 中文 / English（界面语言，内部键不变）
    public string ThemeMode { get; set; } = "夜晚";       // 白天 / 夜晚 / 跟随系统
    public string AccentColor { get; set; } = "#3B82F6";  // 蓝色
    public string BackgroundImage { get; set; } = "";
    public string UiStyle { get; set; } = "Win11圆角";   // Win11圆角 / Win10方角
    public string WindowPosition { get; set; } = "绝对居中";
    public double FrameOpacity { get; set; } = 1.0; // 边框透明度 0.2-1，1=不透明，视频画面不受影响
    public double LastWindowLeft { get; set; } = double.NaN;
    public double LastWindowTop { get; set; } = double.NaN;

    // 播放
    public double RegularSpeed { get; set; } = 1.0; // 打开视频默认 1 倍速
    public double LongPressSpeed { get; set; } = 3.0;
    public double LongPressSeconds { get; set; } = 0.3;
    public string PlayMode { get; set; } = "列表循环";
    public string OpenMode { get; set; } = "多个窗口";
    public string AudioDevice { get; set; } = "auto";
    public double Volume { get; set; } = 100; // 打开软件默认声音 100
    public bool ResumePosition { get; set; } = true;
    public bool RecentEnabled { get; set; } = true;
    public bool RememberVolumeSpeed { get; set; } = true;
    public bool SameNameSubtitle { get; set; } = true;
    public bool PreventSleep { get; set; } = true;
    public bool MediaKeys { get; set; } = true;
    public bool KeyboardPrompt { get; set; } = true;
    public bool FitWindowToVideo { get; set; } = true; // 画面框比例跟随视频，无多余黑边
    public bool MinimizeCover { get; set; } = false; // 最小化还原后主题色遮挡画面，默认关（直接显示视频）

    // 导出：空字符串 = 默认当前用户桌面（运行时动态取，不把某台机器的绝对路径写死保存）
    public string ExportFolder { get; set; } = "";
    [JsonIgnore]
    public string EffectiveExportFolder => string.IsNullOrWhiteSpace(ExportFolder)
        ? Environment.GetFolderPath(Environment.SpecialFolder.Desktop)
        : Environment.ExpandEnvironmentVariables(ExportFolder.Trim());
    // 等于当前桌面（或旧默认桌面\视频帧）的路径归一为空，保存的永远是万能默认
    public static string NormalizeExportFolder(string? path)
    {
        if (string.IsNullOrWhiteSpace(path)) return "";
        string desktop = Environment.GetFolderPath(Environment.SpecialFolder.Desktop);
        string full = Environment.ExpandEnvironmentVariables(path.Trim()).TrimEnd('\\', '/');
        if (string.Equals(full, desktop.TrimEnd('\\', '/'), StringComparison.OrdinalIgnoreCase) ||
            string.Equals(full, Path.Combine(desktop, "视频帧"), StringComparison.OrdinalIgnoreCase))
            return "";
        return path.Trim();
    }
    public string ExportFormat { get; set; } = "PNG";

    // 鼠标：动作名
    public string MouseLeftClick { get; set; } = "暂停/播放";
    public string MouseLeftDouble { get; set; } = "全屏播放";
    public string MouseRightClick { get; set; } = "打开菜单";
    public string MouseRightDouble { get; set; } = "无动作";
    public string MouseMiddleClick { get; set; } = "无边框（只展示视频）";
    public string MouseSideBack { get; set; } = "上一个视频";
    public string MouseSideForward { get; set; } = "下一个视频";
    public string WheelPlain { get; set; } = "无动作";
    public string WheelCtrl { get; set; } = "画面缩放";
    public string WheelShift { get; set; } = "音量大小";
    public string WheelAlt { get; set; } = "无动作";

    // 快捷键：功能 -> 多个绑定（每个绑定是单键或 Ctrl/Shift/Alt+键）
    public Dictionary<string, List<string>> Shortcuts { get; set; } = DefaultShortcuts();

    public List<string> RecentFiles { get; set; } = new();
    public Dictionary<string, double> ResumePositions { get; set; } = new();

    public static Dictionary<string, List<string>> DefaultShortcuts() => new()
    {
        ["播放/暂停"] = new() { "Space" },
        ["全屏"] = new() { "F" },
        ["回退5秒"] = new() { "A", "Left" },
        ["前进/长按倍速"] = new() { "D", "Right" },
        ["上一首"] = new() { "OemOpenBrackets" },
        ["下一首"] = new() { "OemCloseBrackets" },
        ["上一帧"] = new() { "OemComma" },
        ["下一帧"] = new() { "OemPeriod" },
        ["AB点循环"] = new() { "L" },
        ["播放模式"] = new() { "R" },
        ["字幕"] = new() { "S" },
        ["音轨"] = new() { "T" },
        ["倍速面板"] = new() { "V" },
        ["媒体信息"] = new() { "Tab" },
        ["音量增大"] = new() { "Up" },
        ["音量减小"] = new() { "Down" },
        ["静音"] = new() { "M" },
        ["旋转画面"] = new() { "Shift+R" },
        ["添加文件"] = new() { "Ctrl+O" },
        ["打开文件夹"] = new() { "Ctrl+Shift+O" },
        ["复制当前帧"] = new() { "Ctrl+C" },
    };

    private static string FilePath => Path.Combine(
        Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "TMPV", "settings.json");

    public static AppSettings Load()
    {
        try
        {
            if (File.Exists(FilePath))
            {
                var s = JsonSerializer.Deserialize<AppSettings>(File.ReadAllText(FilePath, Encoding.UTF8));
                if (s != null)
                {
                    int v = s.SettingsVersion;
                    if (v < 2)
                    {
                        if (Math.Abs(s.RegularSpeed - 1.5) < 0.001) s.RegularSpeed = 1.0;
                        if (s.PlayMode == "随机播放") s.PlayMode = "播完暂停";
                        s.Volume = 100;
                    }
                    if (v < 3 && s.MouseRightDouble == "全屏播放" && s.MouseLeftDouble == "全屏播放")
                        s.MouseRightDouble = "无边框（只展示视频）";
                    if (v < 5)
                    {
                        if (s.MouseRightDouble == "无边框（只展示视频）") s.MouseRightDouble = "无动作";
                        s.MouseMiddleClick = "无边框（只展示视频）";
                    }
                    // 快捷键补齐：旧设置缺失的功能（如媒体信息 Tab）补回默认绑定，
                    // 已有绑定不覆盖（用户改过的保留）
                    foreach (var (act, binds) in DefaultShortcuts())
                        if (!s.Shortcuts.TryGetValue(act, out var cur) || cur == null || cur.Count == 0)
                            s.Shortcuts[act] = binds;
                    // v6：导出默认不保存绝对桌面路径，归一为空（动态桌面）；用户自改的其他地址保留
                    s.ExportFolder = NormalizeExportFolder(s.ExportFolder);
                    if (v < 6) { s.SettingsVersion = 6; s.Save(); }
                    return s;
                }
            }
        }
        catch { /* 设置损坏时用默认，不阻塞启动 */ }
        return new AppSettings { SettingsVersion = 6 };
    }

    public void Save()
    {
        ExportFolder = NormalizeExportFolder(ExportFolder); // 默认桌面永不以绝对路径落盘
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
            File.WriteAllText(FilePath,
                JsonSerializer.Serialize(this, new JsonSerializerOptions { WriteIndented = true }), Encoding.UTF8);
        }
        catch { /* 保存失败不影响播放 */ }
    }
}
