using System.IO;
using System.Text;
using System.Text.Json;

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

    // 导出
    // 默认导出到当前用户桌面（动态取，换电脑/账户自动对应其桌面）
    public string ExportFolder { get; set; } =
        Environment.GetFolderPath(Environment.SpecialFolder.Desktop);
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
                    if (s.SettingsVersion < 2)
                    {
                        // 旧版默认常规倍速 1.50 是默认值遗留，改回 1.00；随机播放已改为播完暂停
                        if (Math.Abs(s.RegularSpeed - 1.5) < 0.001) s.RegularSpeed = 1.0;
                        if (s.PlayMode == "随机播放") s.PlayMode = "播完暂停";
                        s.Volume = 100; // 默认声音重置为 100（只迁移一次，之后记住音量才生效）
                        s.SettingsVersion = 2;
                        s.Save();
                    }
                    if (s.SettingsVersion < 3)
                    {
                        // 左双击=全屏、右键双击=无边框，严格区分；旧保存若右键也是全屏则纠正
                        if (s.MouseRightDouble == "全屏播放" && s.MouseLeftDouble == "全屏播放")
                            s.MouseRightDouble = "无边框（只展示视频）";
                        s.SettingsVersion = 3;
                        s.Save();
                    }
                    if (s.SettingsVersion < 5)
                    {
                        // 无边框改中键单击触发；右键双击不再进无边框
                        if (s.MouseRightDouble == "无边框（只展示视频）") s.MouseRightDouble = "无动作";
                        s.MouseMiddleClick = "无边框（只展示视频）";
                        s.SettingsVersion = 5;
                        s.Save();
                    }
                    if (s.SettingsVersion < 4)
                    {
                        // 旧默认导出路径是桌面下的「视频帧」子文件夹，迁移到桌面本身
                        string desktop = Environment.GetFolderPath(Environment.SpecialFolder.Desktop);
                        if (string.IsNullOrWhiteSpace(s.ExportFolder) ||
                            string.Equals(s.ExportFolder.TrimEnd('\\', '/'),
                                Path.Combine(desktop, "视频帧"), StringComparison.OrdinalIgnoreCase))
                            s.ExportFolder = desktop;
                        s.SettingsVersion = 4;
                        s.Save();
                    }
                    return s;
                }
            }
        }
        catch { /* 设置损坏时用默认，不阻塞启动 */ }
        return new AppSettings { SettingsVersion = 5 };
    }

    public void Save()
    {
        try
        {
            Directory.CreateDirectory(Path.GetDirectoryName(FilePath)!);
            File.WriteAllText(FilePath,
                JsonSerializer.Serialize(this, new JsonSerializerOptions { WriteIndented = true }), Encoding.UTF8);
        }
        catch { /* 保存失败不影响播放 */ }
    }
}
