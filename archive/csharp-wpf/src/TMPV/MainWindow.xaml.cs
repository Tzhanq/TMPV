using System.Collections.ObjectModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using System.Windows.Threading;
using Microsoft.Win32;
using TMPV.Mpv;
using TMPV.Settings;

namespace TMPV;

public sealed class PlaylistItem
{
    public string Path { get; set; } = "";
    public string Name => System.IO.Path.GetFileName(Path);
    public string DurationText { get; set; } = "--:--";
    public override string ToString() => $"{Name}    {DurationText}";
}

public partial class MainWindow : Window
{
    private static readonly string[] VideoExts =
        { ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v", ".ts", ".mpg", ".mpeg", ".rmvb" };

    private readonly AppSettings _s = App.Settings;
    private readonly MpvPlayer _mpv = new();
    private readonly MpvHost _host = new();
    private readonly ObservableCollection<PlaylistItem> _playlist = new();
    private readonly DispatcherTimer _timer = new() { Interval = TimeSpan.FromMilliseconds(250) };
    private int _currentIndex = -1;
    private double _volumeBeforeMute = 100; // 点喇叭静音前音量，再点恢复
    private bool _seeking;
    private bool _showRemaining;
    private bool _tabOverlay;
    private Key _lastKeyDownKey; private ModifierKeys _lastKeyDownMods; private DateTime _lastKeyDownAt = DateTime.MinValue; // 同一按键多路到达去重，防 Tab 浮层开关两次抵消
    // 总分总：沉浸模式是总，全屏/无边框只是分（目标矩形不同），一套逻辑
    private enum ChromeMode { Normal, Fullscreen, Borderless }
    private ChromeMode _mode = ChromeMode.Normal;
    private bool _fullscreen
    {
        get => _mode == ChromeMode.Fullscreen;
        set => _mode = value ? ChromeMode.Fullscreen : ChromeMode.Normal;
    }
    private bool _borderless
    {
        get => _mode == ChromeMode.Borderless;
        set => _mode = value ? ChromeMode.Borderless : ChromeMode.Normal;
    }
    private bool _edgeOverlays => _fullscreen; // 边缘弹出仅全屏；中键无边框不弹下/右窗口
    // 全屏与无边框各自独立记录、独立进出，绝不共用旧沉浸入口/旧外框记录：
    // 共用记录正是连续测试几次后状态串扰、变回老方案样子的根源。
    private WindowState _fsPrevState;
    private Rect _fsPrevBounds;
    private bool _fsPrevTopmost;
    private bool _hasFsPrev;
    private WindowState _borderlessPrevState;
    private bool _borderlessPrevTopmost;
    private int _freezeCount;
    private DispatcherTimer? _loadTimer;
    private string? _loadingPath;
    private double? _abA, _abB;
    private int _rotate;
    private bool _mpvReady;
    private int _pendingIndex = -1;
    private bool _suppressNextClickUp;
    private bool _playlistVisible = true;
    private bool _playlistDesired = true; // 连点只翻转目标状态，队列逐个呈现不叠帧闪烁
    private bool _chromeToggle; // 边框/列表切换进行中：视频小窗锁死，不被中间布局牵动
    private bool _videoPinned; // 视频小窗位置大小已锁定（全屏/拖动/缩放/新视频才解锁跟随）
    private bool _fitDoneForFile; // 本文件已适配一次，不再延迟反复改视频尺寸
    private bool _borderlessPlaylistWasVisible; // 中键前列表状态，退出原样恢复
    private Rect _borderlessVideoRect; // 永远记录视频播放窗口大小+屏幕位置（不是播放器窗口）
    private Thickness _borderlessChrome; // 记录时播放器边框相对视频窗口的四边占位，退出按记录加回
    private bool _hasBorderlessVideoRect;
    private bool _isSizing;               // 用户拖动缩放中：周期适配不许插手打架
    private bool _hasSizingStart;
    private RectNative _sizingStart;      // 拖动开始时的窗口矩形（物理像素），缩小绝不反放大
    private bool _eofHandled; // keep-open=yes 时 mpv 不发 END_FILE，靠 eof-reached 轮询触发播放模式 // 播放列表切换后短暂禁止比例适配，防连环收缩
    private string _lastResolution = "";
    private bool? _lastPaused;
    private int _refreshCount;
    private bool _suppressPlaylistSelection;

    // 进度悬停预览：第二个 libmpv 实例后台生成 + 缓存，不干扰主播放
    private MpvPlayer? _thumbMpv;
    private string? _thumbFile;
    private readonly Dictionary<int, BitmapImage> _thumbCache = new();
    private readonly object _thumbLock = new();
    private int _thumbRequestId;
    private int _thumbGen;                 // 换视频递增，旧预生成自动停
    private volatile int _thumbPriority = -1; // 悬停档优先插队
    private volatile int _thumbHoverBucket = -1;
    private bool _thumbWorkerRunning;
    private const int ThumbBuckets = 50;   // 每 2% 一档

    // 长按倍速状态
    private DateTime _forwardDownAt;
    private bool _forwardDown, _longSpeedActive;
    private DispatcherTimer? _longTimer;
    // 左键单击/双击判定
    private DispatcherTimer? _clickTimer;
    // 右键时序：松开出菜单，再右键关闭菜单；无边框改中键单击
    private bool _rightMenuOpen, _rightSecondPress;
    private WindowState _lastWindowState = WindowState.Normal;
    private DispatcherTimer? _redrawTimer;
    private double _thumbCenterX;
    private double _durationCache;          // 拖动悬停用缓存时长，不逐条读 mpv 属性
    private int _thumbShownBucket = -1;     // 当前显示档，同一档不重设图片
    private double _thumbPreviewHeight;     // 预览框高缓存，换图才重测
    private double _lastVolumeUi = -1;      // 音量图标只在变化时重设，两处同帧同步
    private double _playlistWidthBeforeHide = double.NaN;
    private bool _playlistWasMaximized; // 最大化时隐藏列表收窗宽，显示时恢复最大化，视频不动 // 隐藏前窗口宽，显示时原样恢复不漂移 // 鼠标尖在进度条坐标系中的 x，缩略图中心点与之同一垂直线
    private const double ThumbPreviewWidth = 170; // 图 160 + 内边距 4×2 + 边框 1×2，中心点在 85 处
    // 两套最小窗口规矩：横屏 480×300，竖屏锁死 370×584 dp。
    // 任何 Width/Height 计算先钳制正数，窗口绝不被算成负宽/极窄
    // （Width=-4 报错、任务栏消失、关不掉的根源）。
    private const double LandscapeMinWidth = 480, LandscapeMinHeight = 300;
    private const double PortraitMinWidth = 370, PortraitMinHeight = 584; // 用户截图锁定：370×584 dp
    private double _aspectCache; // 当前视频显示宽高比缓存，判横/竖屏不逐条读 mpv
    private (double W, double H) EffectiveMinSize()
    {
        // 无视频/宽高比未就绪/正方形按横屏规矩；高大于宽才是竖屏。
        return _currentIndex >= 0 && _aspectCache > 0 && _aspectCache < 1
            ? (PortraitMinWidth, PortraitMinHeight)
            : (LandscapeMinWidth, LandscapeMinHeight);
    }
    private void UpdateWindowMinSize()
    {
        if (_fullscreen || _borderless) return;
        var (w, h) = EffectiveMinSize();
        if (Math.Abs(MinWidth - w) > 0.5) MinWidth = w;
        if (Math.Abs(MinHeight - h) > 0.5) MinHeight = h;
    }
    private static double SafeSize(double value, double min) =>
        double.IsFinite(value) ? Math.Max(min, value) : min;
    [DllImport("user32.dll", EntryPoint = "GetWindowLongPtr")] private static extern IntPtr GetWindowLongPtrMain(IntPtr hwnd, int index);
    [DllImport("user32.dll", EntryPoint = "SetWindowLongPtr")] private static extern IntPtr SetWindowLongPtrMain(IntPtr hwnd, int index, IntPtr value);
    [DllImport("user32.dll", EntryPoint = "SetWindowPos")] private static extern bool SetWindowPosMain(IntPtr hwnd, IntPtr after,
        int x, int y, int cx, int cy, uint flags);
    // 任务栏常驻：主窗永远 ShowInTaskbar + WS_EX_APPWINDOW、去掉 TOOLWINDOW，
    // 任务栏里永远找得到、点得开、关得掉
    private void EnsureTaskbarPresence()
    {
        ShowInTaskbar = true;
        IntPtr hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero) return;
        const int GWL_EXSTYLE = -20;
        const long WS_EX_TOOLWINDOW = 0x00000080, WS_EX_APPWINDOW = 0x00040000;
        long ex = GetWindowLongPtrMain(hwnd, GWL_EXSTYLE).ToInt64();
        SetWindowLongPtrMain(hwnd, GWL_EXSTYLE,
            new IntPtr((ex & ~WS_EX_TOOLWINDOW) | WS_EX_APPWINDOW));
        SetWindowPosMain(hwnd, IntPtr.Zero, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0004 | 0x0020);
    }
    [DllImport("user32.dll")] private static extern uint GetDoubleClickTime();
    // 双击判定收紧：不超过系统设置且上限 250ms，位移 4px，避免两次单击误触发
    private static int DoubleClickMs => (int)Math.Clamp(GetDoubleClickTime(), 200, 250);

    [DllImport("kernel32.dll")]
    private static extern uint SetThreadExecutionState(uint flags);

    private static readonly string[] PlayModes = { "顺序播放", "列表循环", "单曲循环", "播完暂停" };
    // 动态 Freezable 一律新建后立即冻结再共用/赋值；已冻结对象绝不修改，
    // 主题/透明度变化时新建替换，避免「不是此 Freezable 的上下文」报错。
    private static Geometry FrozenGeometry(string data)
    {
        var g = Geometry.Parse(data);
        if (g.CanFreeze) g.Freeze();
        return g;
    }
    private static SolidColorBrush FrozenBrush(Color color)
    {
        var b = new SolidColorBrush(color);
        b.Freeze();
        return b;
    }

    private static string PlayModeGeometry(string mode) => mode switch
    {
        "顺序播放" => "M4,6 L14,6 M11,3 L14,6 L11,9 M4,12 L14,12 M11,9 L14,12 L11,15 M4,18 L14,18 M11,15 L14,18 L11,21",
        "单曲循环" => "M20,12 A8,8 0 1 1 18,6 M18,2 L18,7 L13,7 M10,9 L12,8 L12,16",
        "播完暂停" => "M5,5 L13,12 L5,19 Z M16,5 L16,19 M20,5 L20,19",
        _ => "M20,12 A8,8 0 1 1 18,6 M18,2 L18,7 L13,7", // 列表循环
    };
    private void UpdatePlayModeIcon()
    {
        PlayModeIcon.Data = FrozenGeometry(PlayModeGeometry(_s.PlayMode));
        BtnPlayMode.ToolTip = L.Prompt($"播放模式：{_s.PlayMode} R").Replace(_s.PlayMode, L.T(_s.PlayMode));
    }
    private void SetPlayMode(string mode)
    {
        _s.PlayMode = mode; _s.Save(); UpdatePlayModeIcon(); Prompt(mode);
    }

    public MainWindow()
    {
        InitializeComponent();
        Icon = ThemeHelper.AppIcon; // 任务栏/Alt-Tab 定版图标（无标题栏不显示图标）
        ShowInTaskbar = true; MinWidth = LandscapeMinWidth; MinHeight = LandscapeMinHeight;
        PlaylistBox.ItemsSource = _playlist;
        PlaylistBox.SelectionChanged += (_, _) =>
        {
            if (!_suppressPlaylistSelection && PlaylistBox.SelectedIndex >= 0 &&
                PlaylistBox.SelectedIndex != _currentIndex)
                PlayIndex(PlaylistBox.SelectedIndex);
        };
        VideoHostSlot.Content = _host;
        // 右键倍速恢复 1.00×、右键音量恢复 100（不弹菜单，内部子窗口同步）
        BtnSpeed.PreviewMouseRightButtonDown += (_, e) => { e.Handled = true; ResetSpeed(); };
        BtnVolume.PreviewMouseRightButtonDown += (_, e) => { e.Handled = true; ResetVolume(); };
        // 全屏底栏在 Popup 独立窗口，窗口级滚轮收不到；按钮自身也挂同一处理
        BtnSpeed.PreviewMouseWheel += OnWindowPreviewMouseWheel;
        BtnVolume.PreviewMouseWheel += OnWindowPreviewMouseWheel;
        _host.MouseMessage += OnVideoMouse;
        _host.KeyMessage += OnVideoKey;
        _host.AllowDrop = true; // 拖到视频画面上也能打开（原生子窗不转发 WPF Drop）
        _host.Drop += OnDrop;
        _host.DragOver += OnDragOver;
        Loaded += OnLoaded;
        SourceInitialized += (_, _) =>
        {
            EnsureTaskbarPresence();
            System.Windows.Interop.HwndSource.FromHwnd(
                new System.Windows.Interop.WindowInteropHelper(this).Handle)?.AddHook(MaximizeHook);
        };
        BottomBar.MouseMove += (_, _) => ShowFullscreenBar(); // 全屏鼠标在底栏上保持显示
        BottomBar.MouseLeave += (_, _) => HideFullscreenBar(); // 鼠标拿走立马消失，不延迟等待
        PlaylistPanel.MouseMove += (_, _) => { if (_edgeOverlays) ShowFullscreenPlaylist(); };
        PlaylistPanel.MouseLeave += (_, _) => HideFullscreenPlaylist();
        Closing += OnClosing;
        TopBar.MouseLeftButtonDown += (_, e) =>
        {
            // 只在顶栏空白/标题处拖动，绝不能吞掉按钮点击
            if (e.OriginalSource is DependencyObject src &&
                FindAncestor<Button>(src) != null) return;
            if (e.ClickCount == 2) OnMaximize(this, new RoutedEventArgs());
            else if (WindowState != WindowState.Maximized) DragMove();
        };
        StateChanged += (_, _) =>
        {
            bool restoredFromMin = _lastWindowState == WindowState.Minimized &&
                                   WindowState != WindowState.Minimized;
            if (restoredFromMin && _currentIndex >= 0 && !_host.ShowEmpty)
            {
                if (_s.MinimizeCover) _host.SetCover(true); // 开启遮挡：主题色盖住画面，点播放恢复
                else ForceVideoRedraw(); // 关闭遮挡：只重绘子窗一次，直接显示视频无闪
            }
            else if (_lastWindowState == WindowState.Minimized || WindowState != WindowState.Minimized)
                ScheduleRedraw();
            // 用户最大化/还原：视频正常跟随解锁；边框切换引起的最大化变化不解锁
            if (_mode == ChromeMode.Normal && !_chromeToggle && WindowState != WindowState.Minimized &&
                _lastWindowState != WindowState.Minimized && _lastWindowState != WindowState)
            { UnpinVideoSize(); _host.SyncAndRedraw(); } // 最大化/还原视频跟随，同步一次
            _lastWindowState = WindowState;
            MaxIcon.Data = FrozenGeometry(
            WindowState == WindowState.Maximized
                ? "M8,8 L20,8 L20,20 L8,20 Z M4,16 L4,4 L16,4"
                : "M5,5 L19,5 L19,19 L5,19 Z");
        };
        Activated += (_, _) =>
        {
            if (!_videoPinned) _host.SyncAndRedraw(); // 激活同步尺寸；视频锁定时不碰画面
            if (Keyboard.FocusedElement is not TextBox) Keyboard.Focus(this); // 焦点回主窗，Tab/快捷键才生效
        };
        SizeChanged += (_, _) => { ApplyWindowClip(); ScheduleRedraw(); };
        // 缩略图预览：回调只给原点，实际位置由 PositionThumbPreview 用
        // HorizontalOffset/VerticalOffset 直接设定，每次鼠标移动都精确跟随，
        // 不靠微小偏移增减去触发重定位（旧做法会跟不准鼠标尖）。
        ThumbPopup.CustomPopupPlacementCallback = (_, _, _) =>
            new[] { new CustomPopupPlacement(new Point(0, 0), PopupPrimaryAxis.Horizontal) };
        _timer.Tick += (_, _) => RefreshUi();
        _mpv.FileLoaded += _ => Dispatcher.BeginInvoke(OnFileLoaded);
        _mpv.PlaybackError += msg => Dispatcher.BeginInvoke(() => { _loadingPath = null; _loadTimer?.Stop(); ShowState("无法播放此文件", msg); });
        _mpv.EndOfFile += () => Dispatcher.BeginInvoke(OnEndOfFile);
        ApplyTheme();
        UpdatePlayModeIcon();
        UpdateTooltips();
        ApplyLanguage();
        BtnSpeed.Content = $"{_s.RegularSpeed:0.00}×";
        TxtVolume.Text = ((int)(_s.RememberVolumeSpeed ? _s.Volume : 100)).ToString();
        PathVolumeIcon.Data = FrozenGeometry(VolumeIconData(_s.RememberVolumeSpeed ? _s.Volume : 100));
        if (_s.WindowPosition == "恢复上次位置" &&
            !double.IsNaN(_s.LastWindowLeft) && IsOnScreen(_s.LastWindowLeft, _s.LastWindowTop))
        {
            WindowStartupLocation = WindowStartupLocation.Manual;
            Left = _s.LastWindowLeft; Top = _s.LastWindowTop;
        }
        else WindowStartupLocation = WindowStartupLocation.CenterScreen;
    }

    private static bool IsOnScreen(double x, double y) =>
        x > -200 && y > -50 && x < SystemParameters.VirtualScreenWidth - 100 &&
        y < SystemParameters.VirtualScreenHeight - 50;

    private static T? FindAncestor<T>(DependencyObject? obj) where T : DependencyObject
    {
        while (obj != null)
        {
            if (obj is T t) return t;
            obj = VisualTreeHelper.GetParent(obj);
        }
        return null;
    }

    private string ShortcutText(string action) =>
        _s.Shortcuts.TryGetValue(action, out var list) && list.Count > 0
            ? list[0].Replace("OemOpenBrackets", "[").Replace("OemCloseBrackets", "]")
                     .Replace("OemComma", ",").Replace("OemPeriod", ".")
                     .Replace("Left", "←").Replace("Right", "→")
                     .Replace("Up", "↑").Replace("Down", "↓")
            : "";
    private void UpdateTooltips()
    {
        BtnPrev.ToolTip = $"{L.T("上一个视频")} {ShortcutText("上一首")}";
        BtnPlay.ToolTip = $"{L.T("播放 / 暂停")} {ShortcutText("播放/暂停")}";
        BtnNext.ToolTip = $"{L.T("下一个视频")} {ShortcutText("下一首")}";
        BtnFrameBack.ToolTip = $"{L.T("上一帧")} {ShortcutText("上一帧")}";
        BtnFrameStep.ToolTip = $"{L.T("下一帧")} {ShortcutText("下一帧")}";
        BtnAb.ToolTip = $"{L.T("AB 点循环")} {ShortcutText("AB点循环")}";
        BtnSubtitle.ToolTip = $"{L.T("字幕")} {ShortcutText("字幕")}";
        BtnAudio.ToolTip = $"{L.T("音轨")} {ShortcutText("音轨")}";
        BtnSpeed.ToolTip = $"{L.T("倍速")} {ShortcutText("倍速面板")}";
        BtnVolume.ToolTip = $"{L.T("音量")} {ShortcutText("音量增大")}/{ShortcutText("音量减小")}";
        BtnMedia.ToolTip = $"{L.T("媒体详情")} {ShortcutText("媒体信息")}";
        BtnFullscreen.ToolTip = $"{L.T("全屏")} {ShortcutText("全屏")}";
        UpdatePlayModeIcon();
    }

    private int _initAttempts;
    private void OnLoaded(object sender, RoutedEventArgs e) => InitMpv();

    private void InitMpv()
    {
        // 宿主句柄必须真实存在且非零才初始化：wid=0 会导致只有声音、画面不进窗口
        if (_host.Handle == IntPtr.Zero)
        {
            if (++_initAttempts > 50)
            {
                ShowState("MPV 内核加载失败", "视频窗口句柄一直未就绪（wid=0）。");
                return;
            }
            Dispatcher.BeginInvoke(DispatcherPriority.Loaded, InitMpv);
            return;
        }
        _mpv.Initialize(_host.Handle);
        _mpvReady = _mpv.IsAvailable;
        if (!_mpvReady)
        {
            ShowState("MPV 内核加载失败", _mpv.InitError ?? "未知错误");
            return;
        }
        _host.AttachToMpvChild(); // 子类化 mpv 子窗口转发鼠标/键盘
        var attachTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(400) };
        attachTimer.Tick += (_, _) => { attachTimer.Stop(); _host.AttachToMpvChild(); };
        attachTimer.Start();
        _mpv.SetDouble("volume", _s.RememberVolumeSpeed ? _s.Volume : 100);
        TxtVolume.Text = ((int)(_s.RememberVolumeSpeed ? _s.Volume : 100)).ToString();
        PathVolumeIcon.Data = FrozenGeometry(VolumeIconData(_s.RememberVolumeSpeed ? _s.Volume : 100));
        _mpv.SetDouble("speed", _s.RegularSpeed);
        _mpv.SetString("audio-device", _s.AudioDevice);
        if (!_s.SameNameSubtitle) _mpv.SetString("sub-auto", "no");
        _timer.Start();
        if (_pendingIndex >= 0) { int idx = _pendingIndex; _pendingIndex = -1; PlayIndex(idx); }
    }

    private void OnClosing(object? sender, System.ComponentModel.CancelEventArgs e)
    {
        _timer.Stop(); // 先停 UI 刷新，防销毁 mpv 后定时器再访问
        SetThreadExecutionState(0x80000000); // 释放防休眠
        SaveResume();
        _s.LastWindowLeft = Left; _s.LastWindowTop = Top;
        if (_s.RememberVolumeSpeed) _s.Volume = _mpv.GetDouble("volume", _s.Volume);
        _s.Save();
        _thumbGen++; // 后台缩略图线程靠代号自行停；不在它使用中 Dispose，避免竞态崩溃
        _mpv.Dispose();
    }

    // ---------- 打开文件 ----------
    public void OpenPaths(IEnumerable<string> paths)
    {
        var files = new List<string>();
        foreach (string p in paths)
        {
            if (Directory.Exists(p))
                files.AddRange(Directory.GetFiles(p)
                    .Where(f => VideoExts.Contains(Path.GetExtension(f).ToLowerInvariant()))
                    .OrderBy(f => f));
            else if (File.Exists(p)) files.Add(p);
        }
        if (files.Count == 0) return;
        if (_s.OpenMode == "多个窗口" && _currentIndex >= 0)
        {
            var win = new MainWindow();
            win.Show();
            win.OpenPaths(files);
            return;
        }
        int first = -1;
        foreach (string f in files)
        {
            int idx = IndexOfPath(f);
            if (idx < 0) { _playlist.Add(new PlaylistItem { Path = f }); idx = _playlist.Count - 1; }
            if (first < 0) first = idx;
        }
        PlayIndex(first);
        ProbeDurations();
    }

    private int _probeGeneration;
    // 后台预读播放列表时长（独立无窗口实例，不干扰播放）
    private void ProbeDurations()
    {
        int generation = ++_probeGeneration;
        var items = _playlist.Where(i => i.DurationText == "--:--").ToList();
        if (items.Count == 0) return;
        _ = Task.Run(() =>
        {
            using var probe = new MpvPlayer();
            probe.InitializeHeadless();
            if (!probe.IsAvailable) return;
            foreach (var item in items)
            {
                if (generation != _probeGeneration) return;
                if (!probe.LoadFile(item.Path)) continue;
                double dur = 0;
                for (int i = 0; i < 30 && dur <= 0; i++) { Thread.Sleep(100); dur = probe.GetDouble("duration"); }
                if (dur > 0)
                    Dispatcher.BeginInvoke(() =>
                    {
                        item.DurationText = FormatTime(dur);
                        PlaylistBox.Items.Refresh();
                    });
            }
        });
    }

    private int IndexOfPath(string path)
    {
        for (int i = 0; i < _playlist.Count; i++)
            if (string.Equals(_playlist[i].Path, path, StringComparison.OrdinalIgnoreCase)) return i;
        return -1;
    }

    private void PlayIndex(int index)
    {
        if (index < 0 || index >= _playlist.Count) return;
        if (index == _currentIndex && _loadingPath != null) return; // 连点同一首不重复 loadfile 抖动
        if (!_mpvReady) { _pendingIndex = index; _currentIndex = index; return; }
        SaveResume();
        _eofHandled = false;
        _currentIndex = index;
        _suppressPlaylistSelection = true;
        PlaylistBox.SelectedIndex = index;
        _suppressPlaylistSelection = false;
        var item = _playlist[index];
        TxtTitle.Text = item.Path; UpdateTopBarLayout();
        ShowState("正在加载…", item.Name);
        _rotate = 0; _abA = _abB = null;
        _thumbGen++; _thumbPriority = -1; _thumbHoverBucket = -1;
        lock (_thumbLock) _thumbCache.Clear();
        _thumbRequestId++; ThumbPopup.IsOpen = false;
        _mpv.SetDouble("video-zoom", 0);
        _mpv.SetDouble("video-pan-x", 0);
        _mpv.SetDouble("video-pan-y", 0);
        _mpv.SetString("video-rotate", "0");
        _mpv.SetString("keepaspect", "yes");
        _mpv.SetString("video-aspect-override", "-1");
        _mpv.SetDouble("panscan", 0);
        _mpv.SetDouble("sub-delay", 0);
        _mpv.SetDouble("audio-delay", 0);
        _mpv.SetString("ab-loop-a", "no");
        _mpv.SetString("ab-loop-b", "no");
        _mpv.SetDouble("speed", _s.RegularSpeed);
        _mpv.SetBool("pause", false); // 上一首暂停/逐帧后新文件必须能直接播
        _loadingPath = item.Path;
        _loadTimer?.Stop();
        _loadTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(12) };
        _loadTimer.Tick += (_, _) =>
        {
            _loadTimer?.Stop();
            if (_loadingPath == null) return;
            _loadingPath = null;
            ShowState("加载超时，无法播放此文件", item.Name + "（文件可能损坏或编码不受支持）");
        };
        _loadTimer.Start();
        bool loaded = _mpv.LoadFile(item.Path);
        ApplySpeedAndSync(); // loadfile 可能把速度重置回 1，加载后重新下发常规倍速
        if (!loaded)
        {
            _loadingPath = null; _loadTimer.Stop();
            ShowState("无法播放此文件", "MPV 拒绝加载：" + item.Path);
        }
        if (_s.RecentEnabled)
        {
            _s.RecentFiles.Remove(item.Path);
            _s.RecentFiles.Insert(0, item.Path);
            if (_s.RecentFiles.Count > 30) _s.RecentFiles.RemoveRange(30, _s.RecentFiles.Count - 30);
            _s.Save();
        }
    }

    private void OnFileLoaded()
    {
        _thumbShownBucket = -1;
        _loadingPath = null; _loadTimer?.Stop();
        _host.HideEmpty();       // 显示 mpv 子窗口画面
        _host.AttachToMpvChild(); // 子窗口可能重建，重新子类化转发消息
        Keyboard.Focus(this);
        double dur = _mpv.GetDouble("duration");
        if (_currentIndex >= 0 && dur > 0)
        {
            _playlist[_currentIndex].DurationText = FormatTime(dur);
            PlaylistBox.Items.Refresh();
        }
        _aspectCache = VideoAspect(); UpdateWindowMinSize(); // 横/竖屏最小尺寸两套规矩
        _fitDoneForFile = FitWindowToVideo(); // 新视频适配一次，之后视频小窗锁死
        // FileLoaded 时宽高比可能还没就绪：只在没适配成功时延迟重试，
        // 成功一次就停，绝不播放中反复改视频尺寸位置
        if (!_fitDoneForFile)
            foreach (int ms in new[] { 350, 900, 1800 })
            {
                var t = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(ms) };
                t.Tick += (_, _) => { t.Stop(); if (!_fitDoneForFile) _fitDoneForFile = FitWindowToVideo(); };
                t.Start();
            }
        // 缩略图预生成延迟 3 秒再开始：刚打开视频先让主播放稳定，不抢解码造成卡顿/黑屏
        var thumbDelay = new DispatcherTimer { Interval = TimeSpan.FromSeconds(3) };
        thumbDelay.Tick += (_, _) => { thumbDelay.Stop(); StartThumbPregeneration(); };
        thumbDelay.Start();
        if (_s.ResumePosition && _currentIndex >= 0 &&
            _s.ResumePositions.TryGetValue(_playlist[_currentIndex].Path, out double pos) &&
            pos > 5 && pos < dur - 5)
            _mpv.SeekAbsolute(pos);
        RefreshUi();
    }

    private void OnEndOfFile()
    {
        if (_eofHandled) return;
        _eofHandled = true;
        switch (_s.PlayMode)
        {
            case "单曲循环": PlayIndex(_currentIndex); break;
            case "列表循环": PlayIndex((_currentIndex + 1) % Math.Max(1, _playlist.Count)); break;
            case "播完暂停":
                _mpv.SetBool("pause", true); // 这个视频播完就暂停，不跳下一首
                Prompt("播完暂停");
                break;
            default: // 顺序播放：下一首；最后一首播完停止，不回第一首
                if (_currentIndex + 1 < _playlist.Count) PlayIndex(_currentIndex + 1);
                else _mpv.SetBool("pause", true);
                break;
        }
    }

    private string _stateTitle = "暂无播放内容";
    private string _stateSub = "将视频文件或文件夹拖入窗口，或点击下方按钮添加";
    private void ShowState(string title, string sub)
    {
        _stateTitle = title; _stateSub = sub;
        _host.SetEmpty(L.T(title), L.Prompt(sub));
    }

    private void SaveResume()
    {
        if (!_s.ResumePosition || _currentIndex < 0) return;
        double pos = _mpv.GetDouble("time-pos");
        if (pos > 0) _s.ResumePositions[_playlist[_currentIndex].Path] = pos;
    }

    // ---------- UI 刷新（4Hz，不拖慢播放） ----------
    // 倍速/音量三处同步：以 mpv 实际值为准，工具栏、面板勾选/图标、实际播放实时一致
    // 倍速单一入口（总）：长按倍速只能在倍速子页面/设置里改；
    // 滚轮、右键、面板常规列、设置常规、松开长按全部是常规倍速。
    internal void SetRegularSpeed(double v, bool prompt = false)
    {
        _s.RegularSpeed = Math.Clamp(v, 0.1, 16);
        _s.Save();
        ApplySpeedAndSync();
        if (prompt) Prompt($"倍速 {_s.RegularSpeed:0.00}×");
    }
    internal void SetLongPressSpeed(double v)
    {
        _s.LongPressSpeed = Math.Clamp(v, 0.1, 16);
        _s.Save();
        ApplySpeedAndSync(); // 长按进行中改了立即生效，否则只存值不改变当前播放
    }
    // 所有显示处同一调用同步：mpv 实际、工具栏、面板勾选、自定义框。
    // 绝不拿 mpv 实际值反写常规倍速——无文件/加载时 mpv 默认 1.00
    // 反写会把用户改的倍速锁死回 1 倍（改了没效果根源）；不一致时
    // 把期望值重新下发给 mpv。
    internal void ApplySpeedAndSync()
    {
        double expected = _longSpeedActive ? _s.LongPressSpeed : _s.RegularSpeed;
        if (_mpv.IsAvailable && Math.Abs(_mpv.GetDouble("speed") - expected) > 0.001)
            _mpv.SetDouble("speed", expected);
        BtnSpeed.Content = $"{expected:0.00}×";
        foreach (var (value, btn, regular) in _speedPanelButtons)
        {
            double cur = regular ? _s.RegularSpeed : _s.LongPressSpeed;
            btn.Content = $"{value:0.00}×" + (Math.Abs(value - cur) < 0.001 ? "  ✓" : "");
        }
        foreach (var (box, regular) in _speedCustomBoxes)
            if (!box.IsKeyboardFocused)
                box.Text = (regular ? _s.RegularSpeed : _s.LongPressSpeed).ToString("0.0");
    }
    private void SyncSpeedVolumeUi()
    {
        if (!_mpv.IsAvailable) return;
        ApplySpeedAndSync();
        double volume = _mpv.GetDouble("volume");
        if (Math.Abs(volume - _lastVolumeUi) < 0.01 && _volumePopup?.IsOpen != true) return;
        _lastVolumeUi = volume;
        TxtVolume.Text = ((int)volume).ToString();
        PathVolumeIcon.Data = FrozenGeometry(VolumeIconData(volume));
        if (_volumePopup?.IsOpen == true)
        {
            if (_volumeNumber != null) _volumeNumber.Text = ((int)volume).ToString();
            if (_volumeSpeakerPath != null)
                _volumeSpeakerPath.Data = FrozenGeometry(VolumeIconData(volume));
            if (_volumeSpeakerBtn != null)
                _volumeSpeakerBtn.ToolTip = L.T(volume <= 0 ? "恢复音量" : "静音");
            if (_volumeSlider != null && Math.Abs(_volumeSlider.Value - volume) > 0.5)
                _volumeSlider.Value = volume;
        }
    }

    private void RefreshUi()
    {
        if (!_mpv.IsAvailable || _currentIndex < 0) return;
        SyncSpeedVolumeUi();
        double pos = _mpv.GetDouble("time-pos");
        double dur = _durationCache = _mpv.GetDouble("duration");
        bool paused = _mpv.GetBool("pause");
        if (_lastPaused != paused)
        {
            _lastPaused = paused;
            PlayIcon.Data = FrozenGeometry(paused
                ? "M8,5 L19,12 L8,19 Z"
                : "M7,5 L10,5 L10,19 L7,19 Z M14,5 L17,5 L17,19 L14,19 Z");
        }
        // keep-open=yes 时 END_FILE 不触发，四种模式靠 eof-reached 边沿检测区分
        if (dur > 0 && pos >= dur - 0.35 && _mpv.GetBool("eof-reached")) OnEndOfFile();
        else if (dur > 0 && pos < dur - 1) _eofHandled = false; // 拖回中间后可再次触发
        if (!_seeking && dur > 0)
        {
            Progress.Maximum = dur;
            Progress.Value = Math.Min(pos, dur);
        }
        TxtCurrent.Text = FormatTime(pos);
        BtnDuration.Content = _showRemaining ? "-" + FormatTime(Math.Max(0, dur - pos)) : FormatTime(dur);
        _refreshCount++;
        if (_refreshCount % 4 == 1) // 分辨率/解码器 1Hz 足够，不拖播放
        {
            int w = (int)_mpv.GetDouble("video-params/w"), h = (int)_mpv.GetDouble("video-params/h");
            string hw = _mpv.GetString("hwdec-current") ?? "";
            string res = w > 0
                ? $"{w}×{h} · {(string.IsNullOrEmpty(hw) || hw == "no" ? L.T("软解") : L.T("硬解") + " " + hw)}"
                : "";
            if (res != _lastResolution) { _lastResolution = res; TxtResolution.Text = res; UpdateTopBarLayout(); }
            double asp = VideoAspect();
            if (asp > 0 && Math.Abs(asp - _aspectCache) > 0.001) { _aspectCache = asp; UpdateWindowMinSize(); }
        }
        if (_abA.HasValue || _abB.HasValue) DrawAbMarkers(dur);
        else if (AbCanvas.Children.Count > 0) AbCanvas.Children.Clear();
        if (_s.PreventSleep && !paused)
            SetThreadExecutionState(0x80000000 | 0x00000001 | 0x00000002); // 持续 + 系统 + 显示
        else
            SetThreadExecutionState(0x80000000); // 暂停/关闭开关时释放
        if (_refreshCount % 8 == 3 && _currentIndex >= 0 && dur > 0)
        {
            // 黑屏/卡加载自愈：文件已能播但空状态/子窗隐藏残留时自动恢复画面，不等用户点播放
            if (_host.ShowEmpty && _loadingPath == null) _host.HideEmpty();
            else if (!_host.ShowEmpty && !_host.ShowCover) _host.EnsureChildVisible();
        }
        // 不做周期比例适配：未全屏/未拖动/未缩放时，任何边框按钮操作都
        // 不得改动视频小窗位置大小（周期 Fit 正是播放中画面被牵动的根源）。
        // 适配只发生在新视频、旋转、用户拖动松手这三个明确时机。
        if (_refreshCount % 20 == 0) SaveResume(); // 每 5 秒记续播位置
        if (_tabOverlay && _refreshCount % 4 == 0) _mpv.ShowOverlayText(BuildMediaInfoText());
    }

    private void DrawAbMarkers(double dur)
    {
        AbCanvas.Children.Clear();
        if (dur <= 0 || AbCanvas.ActualWidth <= 0) return;
        void Mark(double t, Brush brush)
        {
            var rect = new System.Windows.Shapes.Rectangle { Width = 3, Height = 14, Fill = brush };
            Canvas.SetLeft(rect, AbCanvas.ActualWidth * t / dur);
            Canvas.SetTop(rect, 2);
            AbCanvas.Children.Add(rect);
        }
        if (_abA.HasValue) Mark(_abA.Value, (Brush)Application.Current.Resources["AccentBrush"]);
        if (_abB.HasValue) Mark(_abB.Value, (Brush)Application.Current.Resources["AccentBrush"]);
    }

    internal static string FormatTime(double seconds)
    {
        if (seconds < 0 || double.IsNaN(seconds)) seconds = 0;
        var t = TimeSpan.FromSeconds(seconds);
        return t.TotalHours >= 1 ? t.ToString(@"h\:mm\:ss") : t.ToString(@"mm\:ss");
    }

    private void Prompt(string text, int ms = 900)
    {
        if (_s.KeyboardPrompt) _mpv.ShowOsd(L.Prompt(text), ms);
    }
    // 暂停/播放提示：不用 mpv 自带暂停 OSD（不准确又常驻），
    // 以真实播放情况为准（mpv pause 实际值），OSD 与底栏都按真实状态同步，只显示一下（600ms）立马消失
    private void PromptPlayState() => Prompt(_mpv.GetBool("pause") ? "暂停" : "播放", 600);

    // ---------- 工具栏 ----------
    private void OnPlayPause(object sender, RoutedEventArgs e) => TogglePause();
    private void TogglePause()
    {
        if (_host.ShowCover) // 遮挡状态点播放：先揭开遮挡恢复视频，不误暂停
        {
            _host.SetCover(false);
            _mpv.SetBool("pause", false);
            ForceVideoRedraw();
            RefreshUi();
            PromptPlayState();
            return;
        }
        if (_mpv.GetBool("eof-reached")) // 播完停在结尾时按播放从头播
        {
            _mpv.SeekAbsolute(0);
            _mpv.SetBool("pause", false);
        }
        else _mpv.SetBool("pause", !_mpv.GetBool("pause"));
        RefreshUi();
        PromptPlayState(); // OSD 与底栏都按真实播放状态同步，短暂显示不常驻
    }
    private void OnPrev(object sender, RoutedEventArgs e) => PlayIndex(_currentIndex - 1);
    private void OnNext(object sender, RoutedEventArgs e) => PlayIndex(_currentIndex + 1);
    private void OnFrameStep(object sender, RoutedEventArgs e) { _mpv.SetBool("pause", true); _mpv.FrameStep(); }
    private void OnFrameBack(object sender, RoutedEventArgs e) { _mpv.SetBool("pause", true); _mpv.FrameBackStep(); }

    private void OnAbLoop(object sender, RoutedEventArgs e)
    {
        double pos = _mpv.GetDouble("time-pos");
        if (_abA == null) { _abA = pos; _mpv.SetDouble("ab-loop-a", pos); Prompt("A 点 " + FormatTime(pos)); }
        else if (_abB == null)
        {
            if (pos <= _abA.Value) { Prompt("B 点要在 A 点之后"); return; }
            _abB = pos; _mpv.SetDouble("ab-loop-b", pos); Prompt("AB 循环");
        }
        else
        {
            _abA = _abB = null;
            _mpv.SetString("ab-loop-a", "no"); _mpv.SetString("ab-loop-b", "no");
            Prompt("AB 已清除");
        }
        RefreshUi();
    }

    private ContextMenu Menu(params object[] items)
    {
        var menu = new ContextMenu();
        foreach (var i in items) menu.Items.Add(i);
        return menu;
    }
    private static MenuItem Item(string header, Action action, bool isChecked = false, string? gesture = null,
        string? iconGeometry = null)
    {
        var item = new MenuItem { Header = L.T(header), IsChecked = isChecked, InputGestureText = gesture ?? "" };
        if (iconGeometry != null)
        {
            var icon = new System.Windows.Shapes.Path
            {
                Width = 16, Height = 16, Stretch = Stretch.Uniform, StrokeThickness = 1.8,
                StrokeLineJoin = PenLineJoin.Round, StrokeStartLineCap = PenLineCap.Round,
                StrokeEndLineCap = PenLineCap.Round, Data = FrozenGeometry(iconGeometry),
            };
            icon.SetResourceReference(System.Windows.Shapes.Shape.StrokeProperty, "TextBrush");
            item.Icon = icon;
        }
        item.Click += (_, _) => action();
        return item;
    }
    private void ShowMenu(ContextMenu menu, UIElement target)
    {
        menu.PlacementTarget = target;
        menu.Placement = PlacementMode.Top;
        menu.VerticalOffset = -4;
        menu.StaysOpen = false; // 点选后立即关闭，不挡进度条
        menu.IsOpen = true;
    }

    private void OnPlayMode(object sender, RoutedEventArgs e)
    {
        var items = PlayModes
            .Select(m => Item(m, () => SetPlayMode(m), _s.PlayMode == m,
                iconGeometry: PlayModeGeometry(m)))
            .ToArray();
        ShowMenu(Menu(items), BtnPlayMode);
    }

    private List<(int Id, string Type, string Label, bool Selected)> Tracks(string type)
    {
        var result = new List<(int, string, string, bool)>();
        var json = _mpv.GetJson("track-list");
        if (json == null) return result;
        foreach (var t in json.Value.EnumerateArray())
        {
            if (!t.TryGetProperty("type", out var tp) || tp.GetString() != type) continue;
            if (!t.TryGetProperty("id", out var idEl)) continue;
            int id = idEl.GetInt32();
            string lang = t.TryGetProperty("lang", out var l) ? l.GetString() ?? "" : "";
            string title = t.TryGetProperty("title", out var ti) ? ti.GetString() ?? "" : "";
            string codec = t.TryGetProperty("codec", out var c) ? c.GetString() ?? "" : "";
            bool selected = t.TryGetProperty("selected", out var sel) && sel.GetBoolean();
            string channels = "";
            if (t.TryGetProperty("demux-channel-count", out var ch) && ch.TryGetInt32(out int n) && n > 0)
                channels = n == 1 ? "1.0" : n == 2 ? "2.0" : n == 6 ? "5.1" : n == 8 ? "7.1" : $"{n}ch";
            string name = !string.IsNullOrEmpty(title) ? title
                : !string.IsNullOrEmpty(lang) ? lang
                : L.T(type == "audio" ? "音轨" : type == "sub" ? "字幕轨" : "视频轨") + id;
            string label = string.Join(" ", new[] { name, CodecName(codec) == "—" ? "" : CodecName(codec), channels }
                .Where(x => !string.IsNullOrEmpty(x)));
            result.Add((id, type, label, selected));
        }
        return result;
    }

    private void OnSubtitleMenu(object sender, RoutedEventArgs e)
    {
        var items = new List<object> { Item("关闭字幕", () => _mpv.SetString("sid", "no")) };
        foreach (var t in Tracks("sub"))
            items.Add(Item(t.Label, () => _mpv.SetString("sid", t.Id.ToString()), t.Selected));
        items.Add(new Separator());
        items.Add(Item("加载外挂字幕…", () =>
        {
            var dlg = new OpenFileDialog { Filter = L.T("字幕|*.srt;*.ass;*.ssa;*.vtt|所有文件|*.*") };
            if (dlg.ShowDialog() == true)
                _mpv.Command("sub-add", dlg.FileName, "select");
        }));
        ShowMenu(Menu(items.ToArray()), (UIElement)sender);
    }

    private void OnAudioMenu(object sender, RoutedEventArgs e)
    {
        var items = Tracks("audio")
            .Select(t => Item(t.Label, () => _mpv.SetString("aid", t.Id.ToString()), t.Selected))
            .ToArray();
        if (items.Length == 0) items = new[] { new MenuItem { Header = L.T("无音轨"), IsEnabled = false } };
        ShowMenu(Menu(items), (UIElement)sender);
    }

    private static Border ThemedPopupBorder(UIElement child)
    {
        var border = new Border { Child = child, BorderThickness = new Thickness(1) };
        border.SetResourceReference(Border.BackgroundProperty, "PanelBrush2");
        border.SetResourceReference(Border.BorderBrushProperty, "BorderBrush");
        border.SetResourceReference(Border.CornerRadiusProperty, "CornerRadius");
        return border;
    }

    private Popup? _speedPopup;
    private readonly List<(double Value, Button Btn, bool Regular)> _speedPanelButtons = new();
    private readonly List<(TextBox Box, bool Regular)> _speedCustomBoxes = new();
    private System.Windows.Shapes.Path? _volumeSpeakerPath;
    private TextBlock? _volumeNumber;
    private Slider? _volumeSlider;
    private Button? _volumeSpeakerBtn;
    private int _wheelAccum;
    private DateTime _lastWheelAt = DateTime.MinValue;
    private Popup? _volumePopup;
    private DateTime _speedPopupClosedAt = DateTime.MinValue;
    private DateTime _volumePopupClosedAt = DateTime.MinValue;

    private void OnSpeedPanel(object sender, RoutedEventArgs e)
    {
        // StaysOpen=false 时点按钮本身会先关弹窗再触发 Click 重开=抽搐/不灵敏；
        // 已打开就只关不重开，刚关的 250ms 内不重开，一次点击一个动作
        if (_speedPopup?.IsOpen == true) { _speedPopup.IsOpen = false; return; }
        if ((DateTime.Now - _speedPopupClosedAt).TotalMilliseconds < 250) return;
        var popup = new Popup { PlacementTarget = BtnSpeed, Placement = PlacementMode.Top, StaysOpen = false, AllowsTransparency = true };
        popup.Opened += (_, _) => _barPopupOpen = true;
        popup.Closed += (_, _) => _barPopupOpen = false;
        _speedPanelButtons.Clear(); _speedCustomBoxes.Clear();
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(104) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(104) });
        grid.Children.Add(SpeedColumn("常规倍速", new[] { 0.5, 1.0, 1.5, 2.0, 3.0 }, _s.RegularSpeed,
            v => { SetRegularSpeed(v); popup.IsOpen = false; }, 0));
        grid.Children.Add(SpeedColumn("长按倍速", new[] { 1.5, 2.0, 2.5, 3.0, 4.0 }, _s.LongPressSpeed,
            v => { SetLongPressSpeed(v); popup.IsOpen = false; }, 1));
        grid.PreviewMouseRightButtonDown += (_, e) => { e.Handled = true; ResetSpeed(); };
        popup.Child = ThemedPopupBorder(grid);
        popup.Closed += (_, _) => _speedPopupClosedAt = DateTime.Now;
        _speedPopup = popup;
        popup.IsOpen = true;
    }

    private UIElement SpeedColumn(string title, double[] values, double current, Action<double> pick, int col)
    {
        var panel = new StackPanel { Margin = new Thickness(8) };
        panel.Children.Add(new TextBlock { Text = L.T(title), FontWeight = FontWeights.Bold,
            HorizontalAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 0, 0, 6) });
        foreach (double v in values)
        {
            var btn = new Button { Content = $"{v:0.00}×" + (Math.Abs(v - current) < 0.001 ? "  ✓" : ""),
                HorizontalAlignment = HorizontalAlignment.Stretch,
                HorizontalContentAlignment = HorizontalAlignment.Center, Margin = new Thickness(0, 2, 0, 2),
                Style = (Style)Application.Current.FindResource("VisibleButton") };
            double captured = v;
            btn.Click += (_, _) => pick(captured);
            _speedPanelButtons.Add((v, btn, col == 0));
            panel.Children.Add(btn);
        }
        // 自定义输入框与上面选项同宽居中对齐，数字在框内居中，两列一致
        var custom = new TextBox { Text = current.ToString("0.0"), Margin = new Thickness(0, 6, 0, 0),
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Center,
            TextAlignment = TextAlignment.Center };
        _speedCustomBoxes.Add((custom, col == 0));
        custom.KeyDown += (_, e) =>
        {
            if (e.Key == Key.Enter && double.TryParse(custom.Text, out double v) && v > 0)
                pick(Math.Clamp(v, 0.1, 16));
        };
        panel.Children.Add(custom);
        Grid.SetColumn(panel, col);
        return panel;
    }

    // 滚轮放在倍速/音量图标上：窗口级 Preview 拦截+按钮范围判定，
    // 不靠按钮自身命中（透明底/内容区命中不稳=时灵时不灵）；每格一档实时显示
    private void OnWindowPreviewMouseWheel(object sender, MouseWheelEventArgs e)
    {
        bool overSpeed = IsMouseOverControl(BtnSpeed, e);
        bool overVolume = !overSpeed && IsMouseOverControl(BtnVolume, e);
        if (!overSpeed && !overVolume) return;
        e.Handled = true;
        _wheelAccum += e.Delta;
        if (Math.Abs(_wheelAccum) < 120) return; // 高精度滚轮累积满一格，余数保留不丢
        int delta = _wheelAccum > 0 ? 120 : -120;
        _wheelAccum -= delta;
        if (overSpeed) StepSpeed(delta); // 滚轮只改常规倍速
        else SetVolume(_mpv.GetDouble("volume") + (delta > 0 ? 5 : -5));
    }
    private bool IsMouseOverControl(FrameworkElement el, MouseWheelEventArgs e)
    {
        if (!el.IsVisible || el.ActualWidth <= 0) return false;
        var p = e.GetPosition(el);
        return p.X >= -4 && p.Y >= -4 && p.X <= el.ActualWidth + 4 && p.Y <= el.ActualHeight + 4;
    }
    /// <summary>右键倍速恢复 1.00×：设置、mpv 实际速度、工具栏、倍速子窗口
    /// 勾选与自定义框同一调用内同步。长按倍速进行中只改常规值，松开即恢复 1.00×。</summary>
    private void ResetSpeed() => SetRegularSpeed(1.0, prompt: true); // 右键只恢复常规倍速，长按值不动
    /// <summary>右键音量恢复 100：mpv、工具栏数字/图标、音量子窗口
    /// 数字/滑杆/喇叭同一调用内同步（SetVolume 内完成）。</summary>
    private void ResetVolume()
    {
        _volumeBeforeMute = 100;
        _s.Volume = 100; _s.Save();
        SetVolume(100);
    }
    private void StepSpeed(int delta)
    {
        double[] steps = { 0.5, 1.0, 1.5, 2.0, 3.0 };
        double cur = _s.RegularSpeed;
        double next = delta > 0
            ? steps.FirstOrDefault(v => v > cur + 0.001, steps[^1])
            : steps.LastOrDefault(v => v < cur - 0.001, steps[0]);
        if (Math.Abs(next - cur) < 0.001) return;
        SetRegularSpeed(next, prompt: true);
    }
    private void OnVolumePanel(object sender, RoutedEventArgs e)
    {
        if (_volumePopup?.IsOpen == true) { _volumePopup.IsOpen = false; return; }
        if ((DateTime.Now - _volumePopupClosedAt).TotalMilliseconds < 250) return;
        var popup = new Popup { PlacementTarget = BtnVolume, Placement = PlacementMode.Top, StaysOpen = false, AllowsTransparency = true };
        popup.Opened += (_, _) => _barPopupOpen = true;
        popup.Closed += (_, _) => _barPopupOpen = false;
        var number = new TextBlock { Text = ((int)_mpv.GetDouble("volume")).ToString(),
            FontSize = 15, FontWeight = FontWeights.Bold,
            HorizontalAlignment = HorizontalAlignment.Center };
        var slider = new Slider { Orientation = Orientation.Vertical, Height = 110, Minimum = 0, Maximum = 500,
            Value = _mpv.GetDouble("volume"), HorizontalAlignment = HorizontalAlignment.Center };
        slider.ValueChanged += (_, _) =>
        {
            SetVolume(slider.Value, prompt: false);
            number.Text = ((int)slider.Value).ToString();
        };
        var panel = new StackPanel { Width = 56, Margin = new Thickness(0, 8, 0, 8) };
        panel.Children.Add(number);
        panel.Children.Add(slider);
        var speaker = new System.Windows.Shapes.Path
        {
            Width = 16, Height = 16, Stretch = Stretch.Uniform,
            HorizontalAlignment = HorizontalAlignment.Center,
            StrokeThickness = 1.7, StrokeLineJoin = PenLineJoin.Round,
            Data = FrozenGeometry(VolumeIconData(_mpv.GetDouble("volume"))),
        };
        speaker.SetResourceReference(System.Windows.Shapes.Shape.StrokeProperty, "TextBrush");
        // 点喇叭直接静音（音量为 0），再点恢复静音前音量
        var speakerBtn = new Button
        {
            Content = speaker, Margin = new Thickness(0, 4, 0, 0), Padding = new Thickness(0),
            Width = 36, Height = 28, MinWidth = 36, MinHeight = 28,
            HorizontalAlignment = HorizontalAlignment.Center,
            ToolTip = L.T(_mpv.GetDouble("volume") <= 0 ? "恢复音量" : "静音"),
        };
        speakerBtn.Click += (_, _) =>
        {
            ToggleMute();
            double v = _mpv.GetDouble("volume");
            slider.Value = v;
            number.Text = ((int)v).ToString();
            speaker.Data = FrozenGeometry(VolumeIconData(v));
            speakerBtn.ToolTip = L.T(v <= 0 ? "恢复音量" : "静音");
        };
        panel.Children.Add(speakerBtn);
        _volumeSpeakerPath = speaker; _volumeNumber = number;
        _volumeSlider = slider; _volumeSpeakerBtn = speakerBtn;
        panel.PreviewMouseRightButtonDown += (_, e) => { e.Handled = true; ResetVolume(); };
        popup.Child = ThemedPopupBorder(panel);
        popup.Closed += (_, _) => _volumePopupClosedAt = DateTime.Now;
        _volumePopup = popup;
        popup.IsOpen = true;
    }

    // 喇叭本体坐标完全不变，静音只把声波弧线换成叉，图标不整体替换、不跳大小
    private static string VolumeIconData(double volume) => volume <= 0
        ? "M4,10 L8,10 L14,5 L14,19 L8,14 L4,14 Z M17,9.5 L21,14.5 M21,9.5 L17,14.5"
        : "M4,10 L8,10 L14,5 L14,19 L8,14 L4,14 Z M17,9 A4.5,4.5 0 0 1 17,15";

    private void ToggleMute()
    {
        double current = _mpv.GetDouble("volume");
        if (current > 0)
        {
            _volumeBeforeMute = current;
            SetVolume(0);
        }
        else
        {
            SetVolume(_volumeBeforeMute > 0 ? _volumeBeforeMute : 100);
        }
    }

    private void SetVolume(double value, bool prompt = true)
    {
        value = Math.Clamp(value, 0, 500);
        _mpv.SetBool("mute", false);
        _mpv.SetDouble("volume", value);
        // 工具栏与面板同一调用内同帧同步，绝不一个快一个慢
        _lastVolumeUi = value;
        TxtVolume.Text = ((int)value).ToString();
        PathVolumeIcon.Data = FrozenGeometry(VolumeIconData(value));
        if (_volumePopup?.IsOpen == true)
        {
            if (_volumeNumber != null) _volumeNumber.Text = ((int)value).ToString();
            if (_volumeSpeakerPath != null)
                _volumeSpeakerPath.Data = FrozenGeometry(VolumeIconData(value));
            if (_volumeSpeakerBtn != null)
                _volumeSpeakerBtn.ToolTip = L.T(value <= 0 ? "恢复音量" : "静音");
            if (_volumeSlider != null && Math.Abs(_volumeSlider.Value - value) > 0.5)
                _volumeSlider.Value = value;
        }
        if (prompt) Prompt($"音量 {(int)value}");
    }

    private void OnDurationToggle(object sender, RoutedEventArgs e)
    {
        _showRemaining = !_showRemaining;
        RefreshUi();
    }

    private void OnProgressDown(object sender, MouseButtonEventArgs e)
    {
        _seeking = true;
        UpdateThumbPreview(e.GetPosition(Progress).X); // 按下即跟随，与悬停同一路径
        // 点哪跳哪，不依赖滑杆默认步进
        double dur = _mpv.GetDouble("duration");
        if (dur > 0 && Progress.ActualWidth > 0)
        {
            double ratio = Math.Clamp(e.GetPosition(Progress).X / Progress.ActualWidth, 0, 1);
            Progress.Maximum = dur;
            Progress.Value = dur * ratio;
            _mpv.SeekAbsolute(Progress.Value);
        }
    }
    private void OnProgressUp(object sender, MouseButtonEventArgs e)
    {
        if (_seeking) _mpv.SeekAbsolute(Progress.Value);
        _seeking = false;
        // 松手后稍延迟再补生成，不与 seek 出帧抢资源卡一下
        Dispatcher.BeginInvoke(DispatcherPriority.Background, StartThumbPregeneration);
    }
    // 窗口级隧道移动：拖动滑杆拇指时鼠标被拇指捕获，Slider 的 MouseMove
    // 可能不连续到达导致缩略图迟缓；隧道事件先于拇指到达，拖动与悬停
    // 走同一 UpdateThumbPreview 路径，立马跟上。全屏边缘显隐也走这里。
    private void OnWindowPreviewMouseMove(object sender, MouseEventArgs e)
    {
        if (_seeking) UpdateThumbPreview(e.GetPosition(Progress).X);
        if (_edgeOverlays)
        {
            var pos = e.GetPosition(RootGrid);
            UpdateFullscreenEdges(pos.X, pos.Y);
        }
    }
    // 全屏边缘容器：最右边播放列表立马显现、最下面底栏立马显现，
    // 仅全屏生效，拿走消失；已显现时鼠标在其容器内保持显示。
    private void UpdateFullscreenEdges(double mx, double my)
    {
        if (!_edgeOverlays || ActualWidth <= 0 || ActualHeight <= 0) return;
        // 最右边 24px 唤出播放列表容器、最下面 24px 唤出进度条工具栏容器，
        // 已唤出时鼠标在容器内保持，移走立马消失；仅全屏生效，两容器互不打架
        bool playlistOpen = FullscreenPlaylistPopup.IsOpen;
        bool barOpen = FullscreenBarPopup.IsOpen;
        double barH = Math.Max(24, BottomBar.ActualHeight > 0
            ? BottomBar.ActualHeight : BottomBar.DesiredSize.Height);
        bool wantPlaylist = mx >= ActualWidth - 24 ||
            (playlistOpen && mx >= ActualWidth - 230 && my < ActualHeight - (barOpen ? barH : 0));
        bool wantBar = my >= ActualHeight - 24 ||
            (barOpen && my >= ActualHeight - barH && mx < ActualWidth - (playlistOpen ? 230 : 0));
        if (wantPlaylist) ShowFullscreenPlaylist(); else HideFullscreenPlaylist();
        if (wantBar) ShowFullscreenBar(); else HideFullscreenBar();
    }
    private void ShowFullscreenPlaylist()
    {
        if (!_edgeOverlays) return;
        PlaylistPanel.Visibility = Visibility.Visible;
        if (FullscreenPlaylistPopup.IsOpen) return; // 已贴最右边弹出，鼠标移动不重算不抖
        // AbsolutePoint 屏幕坐标：右边缘贴屏幕最右边（bounds.Right），
        // 不再相对 RootGrid 算偏移（曾出现列表不在最右、右侧还露视频）
        var bounds = CurrentMonitorBounds(); // 仅全屏：贴屏幕最右边
        PlaylistPanel.Width = 230;
        PlaylistPanel.Height = SafeSize(bounds.Height, 50); // 全屏覆盖层贴屏高，不套窗口最小尺寸
        FullscreenPlaylistPopup.HorizontalOffset = bounds.Right - 230;
        FullscreenPlaylistPopup.VerticalOffset = bounds.Top;
        FullscreenPlaylistPopup.IsOpen = true;
    }
    private void HideFullscreenPlaylist()
    {
        if (FullscreenPlaylistPopup.IsOpen) FullscreenPlaylistPopup.IsOpen = false;
    }
    private void OnProgressChanged(object sender, RoutedPropertyChangedEventArgs<double> e) { }
    // ---------- 顶栏 ----------
    private void OnMainMenu(object sender, RoutedEventArgs e)
    {
        var recent = new MenuItem { Header = L.T("最近播放") };
        foreach (string f in _s.RecentEnabled ? _s.RecentFiles.Take(15) : Enumerable.Empty<string>())
        {
            string captured = f;
            recent.Items.Add(Item(Path.GetFileName(f), () => OpenPaths(new[] { captured })));
        }
        if (recent.Items.Count == 0) recent.Items.Add(new MenuItem { Header = L.T("（无）"), IsEnabled = false });
        var menu = Menu(
            Item("添加文件", () => OnAddFiles(sender, e), gesture: ShortcutText("添加文件")),
            Item("打开文件夹", () => OnOpenFolder(sender, e), gesture: ShortcutText("打开文件夹")),
            recent,
            Item("设置", () => OnSettings(sender, e)),
            Item("关于", () => ShowAbout()),
            new Separator(),
            Item("关闭软件", QuitApp));
        menu.PlacementTarget = BtnMainMenu;
        menu.Placement = PlacementMode.Bottom;
        menu.IsOpen = true;
    }

    private void OnTopBarSizeChanged(object sender, SizeChangedEventArgs e) => UpdateTopBarLayout();

    /// <summary>顶栏白条始终单行（取消之前分两行效果）：菜单+TMPV+文件名+分辨率·解码
    /// 同一行水平居中对齐；窄时文件名省略号、分辨率限宽省略，右侧图标完整不被挤出。
    /// 白条是 TopBar 整条容器，宽度随窗口整体走：点播放列表隐藏时窗口收窄、
    /// 白条等比例缩小到该有位置；拖四边四角时白条与播放器整体一起放大缩小。</summary>
    private void UpdateTopBarLayout()
    {
        if (TopBar.ActualWidth <= 0 || !_playlistVisible) return; // 列表隐藏时文件信息已隐藏
        Grid.SetRow(TxtResolution, 0);
        Grid.SetColumn(TxtResolution, 2);
        TxtResolution.Margin = new Thickness(10, 0, 0, 0);
        TxtResolution.Height = 32;
        TxtResolution.Padding = new Thickness(0, 7, 0, 0);
        TxtResolution.FontSize = 13;
        TopRow1.Height = new GridLength(32);
        // 分辨率限宽：给品牌(约90)+右侧图标(220)+边距+文件名最低30留位，绝不挤出图标
        double maxRes = Math.Max(0, TopBar.ActualWidth - 220 - 20 - 90 - 10 - 30);
        TxtResolution.MaxWidth = maxRes;
    }

    private void OnThemeToggle(object sender, RoutedEventArgs e)
    {
        _s.ThemeMode = _s.ThemeMode == "夜晚" ? "白天" : "夜晚";
        _s.Save();
        ApplyTheme();
    }

    /// <summary>语言即时切换：静态 XAML 文字按原始中文翻译，提示/状态/模式同步；所有窗口调用。</summary>
    internal void ApplyLanguage()
    {
        _appliedLanguage = _s.Language;
        L.Set(_s.Language);
        TranslateTree(this);
        UpdateTooltips();
        UpdatePlayModeIcon();
        if (_host.ShowEmpty) _host.SetEmpty(L.T(_stateTitle), L.Prompt(_stateSub));
        if (_tabOverlay && _mpvReady) _mpv.ShowOverlayText(BuildMediaInfoText());
    }

    private readonly Dictionary<Button, string> _tipOriginals = new();
    private void TranslateTree(DependencyObject root)
    {
        for (int i = 0; i < VisualTreeHelper.GetChildrenCount(root); i++)
        {
            var child = VisualTreeHelper.GetChild(root, i);
            // 动态文字（文件名/路径/时间/音量/分辨率）不翻译、不缓存
            bool dynamicText = child is FrameworkElement fe &&
                fe.Name is "TxtTitle" or "TxtResolution" or "TxtCurrent" or "TxtVolume";
            if (child is TextBlock tb && tb.Text.Length > 0 && !dynamicText &&
                tb.GetBindingExpression(TextBlock.TextProperty) == null)
            {
                if (tb.Tag is not string orig) { orig = tb.Text; tb.Tag = orig; }
                tb.Text = L.T(orig);
            }
            if (child is Button btn)
            {
                if (btn.Content is string content && btn.Name is not ("BtnSpeed" or "BtnDuration"))
                {
                    if (btn.Tag is not string orig) { orig = content; btn.Tag = orig; }
                    btn.Content = L.T(orig);
                }
                if (btn.ToolTip is string tip)
                {
                    if (!_tipOriginals.TryGetValue(btn, out var origTip))
                        _tipOriginals[btn] = origTip = tip;
                    btn.ToolTip = L.T(origTip);
                }
            }
            TranslateTree(child);
        }
    }

    // 主窗口四角跟全局圆角/方角：内容裁剪到圆角内，全屏/无边框不裁
    private Size _lastClipSize; private bool _lastClipRounded;
    private void ApplyWindowClip()
    {
        bool rounded = _s.UiStyle != "Win10方角" && !_fullscreen && !_borderless &&
                       WindowState != WindowState.Maximized;
        var size = new Size(ActualWidth, ActualHeight);
        if (rounded == _lastClipRounded && size == _lastClipSize && RootGrid.Clip != null == rounded) return;
        _lastClipRounded = rounded; _lastClipSize = size;
        RootGrid.Clip = rounded && ActualWidth > 0 && ActualHeight > 0
            ? new RectangleGeometry(new Rect(0, 0, ActualWidth, ActualHeight), 8, 8)
            : null;
    }

    private string? _bgImageLoadedPath; private ImageBrush? _bgImageBrush; // 背景图缓存，拖滑杆不反复解码
    // 透明度滑杆流畅根治：边框刷子只创建一次、原地改 alpha。
    // 旧做法每 tick 往 Application.Resources 塞 10 个新冻结刷子，整棵
    // 视觉树（主窗+设置窗 Viewbox）全部失效重排重绘，再加写盘 Save，
    // 拖一次保存后再拖就拖不动。原地改 Color 只重绘用到该刷子的表面。
    private static readonly Dictionary<string, SolidColorBrush> _frameBrushes = new(); // 全窗口共用一份，避免多窗口互相替换资源
    private readonly Dictionary<string, Color> _staticBrushColors = new();
    private bool? _lastDark; private bool? _lastRounded; private bool? _lastTransparent;
    private (Color, Color, Color, Color)? _lastHostColors;
    private string _appliedThemeSig = ""; private string _appliedLanguage = "";
    private string ThemeSignature() =>
        $"{ThemeHelper.IsDark(_s)}|{_s.AccentColor}|{Math.Clamp(_s.FrameOpacity, 0.2, 1.0):0.###}|{_s.BackgroundImage}|{_s.UiStyle}";
    private void SetFrameBrush(string key, Color color)
    {
        if (_frameBrushes.TryGetValue(key, out var brush) && !brush.IsFrozen)
        {
            if (brush.Color != color) brush.Color = color; // 原地改 alpha，不换资源
            return;
        }
        // 刷子被 WPF 冻结（跨窗口/弹窗共用时会冻结）后只读，
        // 原地改 Color 会报“无法在只读对象上设置属性”——换新刷子顶替。
        brush = new SolidColorBrush(color); // 不冻结：透明度要原地改；同 UI 线程创建共用安全
        _frameBrushes[key] = brush;
        Application.Current.Resources[key] = brush;
    }
    private void SetStaticBrush(string key, Color color)
    {
        if (_staticBrushColors.TryGetValue(key, out var old) && old == color) return; // 没变不换
        _staticBrushColors[key] = color;
        Application.Current.Resources[key] = FrozenBrush(color);
    }
    // 玻璃/背景只在跨过透明<->不透明门槛时切换，拖动中不反复设
    // GlassFrameThickness（每次设都触发 DWM 外框重算=滑杆卡顿之一）
    private void ApplyGlassAndBackground(bool transparent, double frameOpacity, Color bg)
    {
        if (_bgImageBrush != null && !_bgImageBrush.IsFrozen) _bgImageBrush.Opacity = frameOpacity;
        if (_lastTransparent == transparent) return;
        _lastTransparent = transparent;
        var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
        if (chrome != null)
            chrome.GlassFrameThickness = transparent ? new Thickness(-1) : new Thickness(0);
        if (PresentationSource.FromVisual(this) is HwndSource hs)
            hs.CompositionTarget.BackgroundColor = transparent ? Colors.Transparent : bg;
        if (transparent)
        {
            Background = Brushes.Transparent;
            RootGrid.Background = _bgImageBrush != null && !string.IsNullOrEmpty(_s.BackgroundImage) &&
                _bgImageLoadedPath == _s.BackgroundImage ? _bgImageBrush : Brushes.Transparent;
        }
        else
        {
            SetResourceReference(BackgroundProperty, "BgBrush");
            if (string.IsNullOrEmpty(_s.BackgroundImage))
                RootGrid.SetResourceReference(Grid.BackgroundProperty, "BgBrush");
            else if (_bgImageBrush != null) RootGrid.Background = _bgImageBrush;
        }
    }
    internal void ApplyTheme(bool light = false)
    {
        bool dark = ThemeHelper.IsDark(_s);
        double frameOpacity = Math.Clamp(_s.FrameOpacity, 0.2, 1.0); // 整体透明度（含视频中间）
        var pal = ThemeHelper.ColorsOf(dark); // 色板单一来源，白天/夜晚只是分
        // 整体透明：所有底色/面板/中间区刷子带 alpha 同步透明；
        // 文字/次要文字/强调色永远不透明（alpha=255），绝对不随滑杆变。
        byte alpha = (byte)Math.Round(frameOpacity * 255);
        Color Frame(Color c) => Color.FromArgb(alpha, c.R, c.G, c.B);
        // 背景图片（皮肤）：有图时顶栏/底栏/播放列表/中间区半透明，
        // 透出 RootGrid 上的图片（之前面板不透明把图片全盖住=功能消失）；
        // 无图时完全按整体透明度，恢复纯色。文字刷子不受影响。
        bool hasBg = !string.IsNullOrEmpty(_s.BackgroundImage);
        byte panelAlpha = hasBg ? Math.Min(alpha, (byte)165) : alpha;
        Color FramePanel(Color c) => Color.FromArgb(panelAlpha, c.R, c.G, c.B);
        SetFrameBrush("BgBrush", FramePanel(pal.Bg));
        SetFrameBrush("PanelBrush", FramePanel(pal.Panel)); // 白天苹果白
        SetFrameBrush("VideoAreaBrush", FramePanel(pal.VideoArea)); // 中间底色苹果灰同步透明
        SetFrameBrush("BorderBrush", Frame(pal.Border)); // 分割线随整体透明
        SetFrameBrush("PanelBrush2", FramePanel(pal.Panel2));
        SetFrameBrush("HoverBrush", FramePanel(pal.Hover));
        SetStaticBrush("VideoBgBrush", Colors.Black);
        SetStaticBrush("TextBrush", pal.Text); // 文字信息透明度绝对不改变
        SetStaticBrush("MutedBrush", pal.Muted);
        Color accent;
        try { accent = (Color)ColorConverter.ConvertFromString(_s.AccentColor); }
        catch { accent = Color.FromRgb(0x3B, 0x82, 0xF6); }
        SetStaticBrush("AccentBrush", accent);
        _host.SetOpacity(frameOpacity); // 视频画面子窗同步 alpha（宿主内按 alpha 字节去重）
        ApplyGlassAndBackground(frameOpacity < 0.999, frameOpacity, pal.Bg);
        _appliedThemeSig = ThemeSignature();
        if (light) return; // 拖透明滑杆轻量路径到此为止：只改 alpha，不做任何重活
        bool chromeDirty = _lastDark != dark;
        if (chromeDirty)
        {
            _lastDark = dark;
            ThemeIcon.Data = FrozenGeometry(dark
                ? "M12,5 A7,7 0 1 0 12,19 A7,7 0 1 0 12,5 M12,2 L12,4 M12,20 L12,22 M2,12 L4,12 M20,12 L22,12 M4.5,4.5 L6,6 M18,18 L19.5,19.5 M19.5,4.5 L18,6 M6,18 L4.5,19.5"
                : "M20,14 A8,8 0 1 1 10,4 A6.5,6.5 0 0 0 20,14 Z");
        }
        var hostColors = (FramePanel(pal.VideoArea), pal.Text, pal.Muted, accent);
        if (_lastHostColors != hostColors)
        {
            _lastHostColors = hostColors;
            _host.SetColors(hostColors.Item1, hostColors.Item2, hostColors.Item3, hostColors.Item4);
        }
        bool rounded = _s.UiStyle != "Win10方角";
        _host.Rounded = rounded;
        if (_lastRounded != rounded)
        {
            chromeDirty = true;
            _lastRounded = rounded;
            var res = Application.Current.Resources;
            res["CornerRadius"] = new CornerRadius(rounded ? 7 : 0);
            res["TrackRadius"] = new CornerRadius(rounded ? 4 : 0);
            res["ToggleRadius"] = new CornerRadius(rounded ? 11 : 0);
            var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
            if (chrome != null) chrome.CornerRadius = new CornerRadius(rounded ? 8 : 0);
        }
        if (chromeDirty) ThemeHelper.ApplyToAllWindows(); // 深浅/圆角真变了才刷所有窗口外框
        ApplyWindowClip();
        if (!string.IsNullOrEmpty(_s.BackgroundImage) && File.Exists(_s.BackgroundImage))
        {
            try
            {
                if (_bgImageBrush == null || _bgImageLoadedPath != _s.BackgroundImage)
                {
                    var img = new BitmapImage(new Uri(_s.BackgroundImage)); img.Freeze();
                    _bgImageBrush = new ImageBrush(img) { Stretch = Stretch.UniformToFill, Opacity = frameOpacity };
                    _bgImageLoadedPath = _s.BackgroundImage; // 缓存复用，不反复解码大图
                    _lastTransparent = null; // 背景图换了，玻璃/背景重新判定一次
                    ApplyGlassAndBackground(frameOpacity < 0.999, frameOpacity, pal.Bg);
                }
                RootGrid.Background = _bgImageBrush;
            }
            catch { RootGrid.Background = null; }
        }
        else
        {
            if (_bgImageBrush != null) { _bgImageBrush = null; _bgImageLoadedPath = null; _lastTransparent = null;
                ApplyGlassAndBackground(frameOpacity < 0.999, frameOpacity, pal.Bg); }
            if (frameOpacity >= 0.999) RootGrid.SetResourceReference(Grid.BackgroundProperty, "BgBrush");
        }
    }

    private void OnSettings(object sender, RoutedEventArgs e)
    {
        string before = JsonSerializer.Serialize(_s);
        var win = new SettingsWindow(this) { Owner = this };
        win.ShowDialog();
        if (JsonSerializer.Serialize(_s) == before) return; // 没改任何设置：不重刷主题/语言、不动视频
        // 设置里都是即时生效的；关闭时只补没即时应用的，绝不全量重刷、
        // 绝不 FitWindowToVideo（其他操作不得牵动视频小窗位置大小）
        if (_appliedThemeSig != ThemeSignature()) ApplyTheme();
        if (_appliedLanguage != _s.Language)
            foreach (Window w in Application.Current.Windows)
                if (w is MainWindow mw) mw.ApplyLanguage();
        UpdatePlayModeIcon();
        UpdateTooltips();
        BtnSpeed.Content = $"{_s.RegularSpeed:0.00}×";
        if (_mpvReady)
        {
            _mpv.SetDouble("speed", _s.RegularSpeed);
            _mpv.SetString("sub-auto", _s.SameNameSubtitle ? "exact" : "no");
            _mpv.SetString("audio-device", _s.AudioDevice);
        }
    }

    // 视频小窗锁定：未全屏/未拖动/未缩放时，其他边框按钮操作只动边框，
    // 视频小窗位置大小写死不动；全屏/用户拖动缩放/最大化/新视频/旋转才解锁跟随。
    private void PinVideoSize(double w, double h, HorizontalAlignment align = HorizontalAlignment.Left,
        VerticalAlignment valign = VerticalAlignment.Top)
    {
        if (w <= 0 || h <= 0) return;
        VideoContainer.Width = w; VideoContainer.Height = h;
        VideoContainer.HorizontalAlignment = align;
        VideoContainer.VerticalAlignment = valign;
        _videoPinned = true;
    }
    private void LockVideoRect() =>
        PinVideoSize(VideoContainer.ActualWidth, VideoContainer.ActualHeight);
    private void UnpinVideoSize()
    {
        if (!_videoPinned) return;
        _videoPinned = false;
        VideoContainer.Width = double.NaN; VideoContainer.Height = double.NaN;
        VideoContainer.HorizontalAlignment = HorizontalAlignment.Stretch;
        VideoContainer.VerticalAlignment = VerticalAlignment.Stretch;
    }

    private void OnPlaylistToggle(object sender, RoutedEventArgs e)
    {
        if (_fullscreen || _borderless) return;
        // 以实际可见状态为准翻转，desired 与 visible 永不脱节（连续操作残留根源）
        _playlistDesired = !_playlistVisible;
        TogglePlaylistOnce(_playlistDesired);
    }
    private void TogglePlaylistOnce(bool show)
    {
        if (_playlistVisible == show) return;
        // 流畅根治（旧做法卡顿/图标错位/视频被牵动三合一根源）：
        // 旧顺序先改窗口宽、后收播放列表列，中间布局把视频列挤窄 231，
        // 原生子窗被迫缩放一次再弹回；又 FreezeRedraw(WM_SETREDRAW)+
        // FlushRender(DwmFlush) 堵 UI 线程，解冻后 WPF 最终帧没呈现，
        // 右上角图标停在旧位置，点别处才刷新到正确位置。
        // 新做法同帧原子：隐藏先收列再收窗宽，显示先放窗宽再放列，
        // 全部在一次布局前完成，只呈现最终一帧；不冻结、不 DwmFlush、
        // 不强制 UpdateLayout。视频列最终宽度与切换前分毫不差，视频
        // 小窗再钉住原尺寸原位置，边框怎么动它都不动。
        LockVideoRect();
        _chromeToggle = true;
        try
        {
            const double listW = 231; // 播放列表 230 + 分割线 1
            if (!show && WindowState == WindowState.Maximized)
            {
                _playlistWasMaximized = true;
                double w = ActualWidth, h = ActualHeight, l = Left, tp = Top;
                _playlistVisible = false;
                ApplyPlaylistVisibility(); // 先收右边框
                WindowState = WindowState.Normal;
                Left = l; Top = tp;
                Width = SafeSize(w - listW, EffectiveMinSize().W);
                Height = SafeSize(h, EffectiveMinSize().H);
            }
            else if (show && _playlistWasMaximized)
            {
                _playlistWasMaximized = false;
                _playlistVisible = true;
                ApplyPlaylistVisibility();
                WindowState = WindowState.Maximized; // 视频列回到最大化时原宽
            }
            else if (WindowState == WindowState.Normal)
            {
                if (!show)
                {
                    _playlistWidthBeforeHide = ActualWidth;
                    _playlistVisible = false;
                    ApplyPlaylistVisibility(); // 先收列：视频列不被挤窄
                    Width = SafeSize(ActualWidth - listW, EffectiveMinSize().W);
                }
                else
                {
                    double target = double.IsNaN(_playlistWidthBeforeHide)
                        ? ActualWidth + listW : _playlistWidthBeforeHide;
                    _playlistWidthBeforeHide = double.NaN;
                    Width = SafeSize(target, EffectiveMinSize().W); // 先放宽
                    _playlistVisible = true;
                    ApplyPlaylistVisibility(); // 再放列：视频列不被撑宽
                }
            }
            else // 最大化时显示（非列表隐藏导致）：只放列，窗口不动
            {
                _playlistVisible = show;
                ApplyPlaylistVisibility();
            }
        }
        finally { _chromeToggle = false; _playlistDesired = _playlistVisible; UpdateWindowMinSize(); }
        // 不 Unpin：视频小窗继续锁死，直到用户拖动/缩放/全屏/新视频
    }
    private void ApplyPlaylistVisibility()
    {
        PlaylistPanel.Visibility = _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
        PlaylistColumn.Width = _playlistVisible ? new GridLength(230) : new GridLength(0);
        PlaylistDivider.Visibility = _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
        DividerColumn.Width = _playlistVisible ? new GridLength(1) : new GridLength(0);
        // 顶栏只隐藏/恢复文件信息文字；前3图标与最右4按钮本来就在顶栏
        // 右侧固定列向右对齐，永不搬家、不重排（搬家重排=图标错位+卡顿）
        TxtTitle.Visibility = _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
        TxtResolution.Visibility = _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
    }

    // 底栏：宽时左组靠左、右组靠右（右端对齐播放列表分界线）同一行；
    // 窄时全部按钮按顺序流式排布，第一排放满再放第二排，不留空缺、对齐整齐
    private List<UIElement>? _toolbarRightItems;
    private bool _toolbarWrapMode;
    private void OnBottomBarSizeChanged(object sender, SizeChangedEventArgs e)
    {
        _toolbarRightItems ??= ToolbarRight.Children.Cast<UIElement>().ToList();
        double available = Math.Max(0, e.NewSize.Width - 24); // 钳制正数：窄窗曾算出 -4 报错
        double total = 0;
        foreach (UIElement item in ToolbarLeft.Children.Cast<UIElement>()
                     .Concat(_toolbarWrapMode ? Enumerable.Empty<UIElement>() : _toolbarRightItems))
        {
            item.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
            total += item.DesiredSize.Width;
        }
        bool wrap = total > available;
        if (wrap) ToolbarLeft.Width = Math.Max(0, available); // 给 WrapPanel 定宽才会排满换行，绝不负宽
        if (wrap == _toolbarWrapMode) return;
        _toolbarWrapMode = wrap;
        if (wrap)
        {
            foreach (UIElement item in _toolbarRightItems)
            {
                ToolbarRight.Children.Remove(item);
                ToolbarLeft.Children.Add(item); // 并入 WrapPanel：排满第一行再换行
            }
            ToolbarRight.Visibility = Visibility.Collapsed;
            Grid.SetColumnSpan(ToolbarLeft, 3);
        }
        else
        {
            foreach (UIElement item in _toolbarRightItems)
            {
                ToolbarLeft.Children.Remove(item);
                ToolbarRight.Children.Add(item);
            }
            ToolbarRight.Visibility = Visibility.Visible;
            Grid.SetColumnSpan(ToolbarLeft, 1);
            ToolbarLeft.Width = double.NaN;
        }
    }

    private void OnPin(object sender, RoutedEventArgs e)
    {
        Topmost = !Topmost;
        PinIcon.SetResourceReference(System.Windows.Shapes.Shape.StrokeProperty,
            Topmost ? "AccentBrush" : "TextBrush");
        Prompt(Topmost ? "已置顶" : "已取消置顶");
    }
    private void OnMinimize(object sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;

    // 尺寸/状态变化后立即同步子窗尺寸（无动画、无等待）：exact seek 会先清屏再出帧造成白闪/抽搐，
    // 已移除；mpv 在 WM_SIZE 后自己重绘保留的最后一帧，只需保证子窗尺寸与宿主完全一致。
    // 布局可能分两步完成，再在 Render 优先级补一次同步，杜绝黑条/重复画面残留。
    private void ScheduleRedraw(bool seek = true)
    {
        // 视频小窗已锁定时边框切换不扫子窗、不碰视频（流畅第一）；
        // 用户拖动/全屏/最大化已解锁，才同步子窗尺寸跟随
        if (WindowState != WindowState.Minimized && !_videoPinned) _host.SyncAndRedraw();
    }

    /// <summary>最小化还原强制出帧：失效重绘子窗，稍后再补一次（vo 表面重建有延迟）；
    /// 暂停时 exact seek 到当前位置确保当前帧画出来。播放中不 seek，不卡顿。</summary>
    private void ForceVideoRedraw()
    {
        if (!_mpvReady || _currentIndex < 0) return;
        _host.SyncAndRedraw();
        _host.ForceRedraw(); // 只重绘一次：重复失效重绘就是闪一下抽搐一下
        if (_mpv.GetBool("pause"))
        {
            // 暂停时 vo 表面失效后需出帧：延迟一次 exact seek 到当前位置（只一次）
            var t = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(120) };
            t.Tick += (_, _) =>
            {
                t.Stop();
                if (WindowState == WindowState.Minimized || _host.ShowCover) return;
                double pos = _mpv.GetDouble("time-pos");
                if (pos > 0) _mpv.Command("seek",
                    pos.ToString(System.Globalization.CultureInfo.InvariantCulture), "absolute+exact");
            };
            t.Start();
        }
    }

    // 最大化限制在当前显示器工作区（任务栏上方），底栏不被任务栏挡住；
    // WindowStyle=None + WindowChrome 时系统默认会铺满整屏，必须自己处理
    [StructLayout(LayoutKind.Sequential)]
    private struct MinMaxInfo
    {
        public PointNative Reserved, MaxSize, MaxPosition, MinTrackSize, MaxTrackSize;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct PointNative { public int X, Y; }
    [DllImport("user32.dll", EntryPoint = "GetWindowRect")]
    private static extern bool GetWindowRectMain(IntPtr hwnd, out RectNative rect);

    /// <summary>当前视频显示宽高比（含旋转互换）；取不到返回 0。</summary>
    private double VideoAspect()
    {
        // MOV 等带旋转/SAR 元数据：优先用 mpv 算好的显示宽高比，
        // 编码宽高会算错比例留黑/白溢出区
        double aspect = _mpv.GetDouble("video-out-params/aspect");
        if (aspect <= 0) aspect = _mpv.GetDouble("video-params/aspect");
        if (aspect <= 0)
        {
            double dw = _mpv.GetDouble("dwidth"), dh = _mpv.GetDouble("dheight");
            if (dw <= 0 || dh <= 0)
            {
                dw = _mpv.GetDouble("video-params/w"); dh = _mpv.GetDouble("video-params/h");
            }
            if (dw <= 0 || dh <= 0) return 0;
            aspect = dw / dh;
        }
        if (_rotate is 90 or 270) aspect = 1.0 / aspect;
        return aspect;
    }

    /// <summary>
    /// 四边四角拖动整个播放器等比例缩放（WM_SIZING）：
    /// 以拖动开始的整窗比例为基准，拖哪条边都按同一缩放比同步另一边；
    /// 开启画面比例跟随时，再按视频比例+边框占位算理想整窗比例，
    /// 黑边当下消除。最小尺寸两套规矩：横屏 480×300、竖屏 370×584；
    /// 超出工作区时整窗等比收回，不把横向/纵向拖动顶回去。
    /// </summary>
    private bool ConstrainSizing(IntPtr hwnd, int edge, IntPtr lParam)
    {
        if (_fullscreen || _borderless || WindowState != WindowState.Normal) return false;
        var r = Marshal.PtrToStructure<RectNative>(lParam);
        if (!_hasSizingStart)
        {
            if (GetWindowRectMain(hwnd, out var cur)) { _sizingStart = cur; _hasSizingStart = true; }
            else { _sizingStart = r; _hasSizingStart = true; }
        }
        double startW = _sizingStart.Right - _sizingStart.Left;
        double startH = _sizingStart.Bottom - _sizingStart.Top;
        if (startW <= 0 || startH <= 0) return false;
        var dpi = VisualTreeHelper.GetDpi(this);
        double sx = dpi.DpiScaleX, sy = dpi.DpiScaleY;
        // 理想整窗比例：视频区按实际宽高比，边框占位（顶/底栏/列表）不变
        double ratio = startW / startH;
        double aspect = _s.FitWindowToVideo && _currentIndex >= 0 && !_host.ShowEmpty ? VideoAspect() : 0;
        if (aspect > 0 && _host.ActualWidth > 0 && _host.ActualHeight > 0)
        {
            double chromeW = Math.Max(0, ActualWidth - _host.ActualWidth) * sx;
            double chromeH = Math.Max(0, ActualHeight - _host.ActualHeight) * sy;
            double videoW = Math.Max(50, startW - chromeW);
            ratio = startW / (chromeH + videoW / aspect);
        }
        double maxW = double.MaxValue, maxH = double.MaxValue;
        IntPtr monitor = MonitorFromWindow(hwnd, 2);
        var info = new MonitorInfo { Size = Marshal.SizeOf<MonitorInfo>() };
        if (monitor != IntPtr.Zero && GetMonitorInfo(monitor, ref info))
        {
            maxW = info.Work.Right - info.Work.Left;
            maxH = info.Work.Bottom - info.Work.Top;
        }
        bool left = edge is 1 or 4 or 7, right = edge is 2 or 5 or 8;
        bool top = edge is 3 or 4 or 5, bottom = edge is 6 or 7 or 8;
        if (!left && !right && !top && !bottom) return false;
        double userW = Math.Max(1, r.Right - r.Left), userH = Math.Max(1, r.Bottom - r.Top);
        // 缩放比：单边以该边为准；四角以变化幅度大的轴为准
        double scale;
        if ((left || right) && (top || bottom))
            scale = Math.Abs(userW / startW - 1) >= Math.Abs(userH / startH - 1)
                ? userW / startW : userH / startH;
        else if (left || right) scale = userW / startW;
        else scale = userH / startH;
        double w = startW * scale;
        // 两套最小规矩整比钳制：横屏 480×300、竖屏 370×584。
        // w 同时满足最小宽与最小高（w >= minH×ratio），另一边由 ratio
        // 同步，绝不先后钳制把已满足的一边又顶回去；工作区更小时以
        // 工作区为上限，仍保持等比例。
        var (minW, minH) = EffectiveMinSize();
        double minWholeW = Math.Max(minW * sx, minH * sy * ratio);
        double maxWholeW = Math.Min(maxW, maxH * ratio);
        w = maxWholeW > 0 ? Math.Clamp(w, Math.Min(minWholeW, maxWholeW), maxWholeW)
                          : Math.Max(w, minWholeW);
        double h = w / ratio;
        int iw = Math.Max(1, (int)Math.Round(w)), ih = Math.Max(1, (int)Math.Round(h));
        // 锚定未拖动边：拖左锚右、拖上锚下、单边横拖锚顶、单边纵拖锚左
        if (left) r.Left = r.Right - iw; else r.Right = r.Left + iw;
        if (top) r.Top = r.Bottom - ih; else r.Bottom = r.Top + ih;
        Marshal.StructureToPtr(r, lParam, false);
        return true;
    }

    private IntPtr MaximizeHook(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == 0x0231) // WM_ENTERSIZEMOVE：记下拖动前尺寸，缩小判断以此为准
        {
            _isSizing = true;
            UnpinVideoSize(); // 用户拖动/缩放：视频正常跟随解锁
            if (GetWindowRectMain(hwnd, out var cur)) { _sizingStart = cur; _hasSizingStart = true; }
            return IntPtr.Zero;
        }
        if (msg == 0x0232) // WM_EXITSIZEMOVE：松手后只做一次只缩不涨的残差修正（工具栏换行等）
        {
            _isSizing = false;
            bool sizeChanged = _hasSizingStart && GetWindowRectMain(hwnd, out var nowRect) &&
                (nowRect.Right - nowRect.Left != _sizingStart.Right - _sizingStart.Left ||
                 nowRect.Bottom - nowRect.Top != _sizingStart.Bottom - _sizingStart.Top);
            _hasSizingStart = false;
            if (sizeChanged) { _playlistWidthBeforeHide = double.NaN; _playlistWasMaximized = false; }
            else LockVideoRect(); // 只是拖动窗口位置：尺寸没变，重新锁死
            Dispatcher.BeginInvoke(DispatcherPriority.Render, () => FitWindowToVideo(anchorTopLeft: true));
            return IntPtr.Zero;
        }
        if (msg == 0x0214) // WM_SIZING：拖动中实时等比例约束，黑边当下消除
        {
            try
            {
                if (ConstrainSizing(hwnd, wParam.ToInt32(), lParam))
                {
                    handled = true;
                    return new IntPtr(1); // TRUE：已改矩形，系统按新矩形缩放
                }
            }
            catch { /* 约束失败交回系统默认缩放，不卡拖动 */ }
            return IntPtr.Zero;
        }
        if (msg != 0x0024 || _fullscreen || _borderless) return IntPtr.Zero; // WM_GETMINMAXINFO
        try
        {
            IntPtr monitor = MonitorFromWindow(hwnd, 2); // MONITOR_DEFAULTTONEAREST
            var info = new MonitorInfo { Size = Marshal.SizeOf<MonitorInfo>() };
            if (monitor == IntPtr.Zero || !GetMonitorInfo(monitor, ref info)) return IntPtr.Zero;
            var mmi = Marshal.PtrToStructure<MinMaxInfo>(lParam);
            mmi.MaxPosition = new PointNative
            {
                X = info.Work.Left - info.Monitor.Left,
                Y = info.Work.Top - info.Monitor.Top,
            };
            mmi.MaxSize = new PointNative
            {
                X = info.Work.Right - info.Work.Left,
                Y = info.Work.Bottom - info.Work.Top,
            };
            mmi.MaxTrackSize = mmi.MaxSize;
            var dpi = VisualTreeHelper.GetDpi(this);
            var (minW, minH) = EffectiveMinSize();
            mmi.MinTrackSize = new PointNative
            {
                X = (int)Math.Ceiling(minW * dpi.DpiScaleX),
                Y = (int)Math.Ceiling(minH * dpi.DpiScaleY),
            };
            Marshal.StructureToPtr(mmi, lParam, false);
            handled = true;
        }
        catch { /* 取不到工作区时交回系统 */ }
        return IntPtr.Zero;
    }

    private void OnMaximize(object sender, RoutedEventArgs e) =>
        WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
    private void OnClose(object sender, RoutedEventArgs e) => Close();
    private void QuitApp() { _s.Save(); Application.Current.Shutdown(); } // 关闭软件：保存设置后退出

    private void ShowAbout() => Dialogs.Show(this, L.T("关于 TMPV"),
        L.T("TMPV · 版本 1.0 · 基于 MPV 的定制播放器") + "\n" +
        L.T("实现抖音、B站长按倍速播放控制效果 · 视频画面快捷键截图保存到粘贴板，可以直接粘贴 · 双倍速长按 · 音量扩增到 500") + "\n" +
        L.T("基于 MPV 的定制播放器，实现抖音、B站长按倍速播放控制效果，视频画面快捷键截图保存到粘贴板、可以直接粘贴，快、流畅、迅速。"));

    // ---------- 播放列表 ----------
    private void OnAddFiles(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog { Multiselect = true,
            Filter = L.T("视频|*.mp4;*.mkv;*.avi;*.mov;*.wmv;*.flv;*.webm;*.m4v;*.ts;*.mpg;*.mpeg;*.rmvb|所有文件|*.*") };
        if (dlg.ShowDialog() == true) OpenPaths(dlg.FileNames);
    }

    private void OnOpenFolder(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog();
        if (dlg.ShowDialog() == true) OpenPaths(new[] { dlg.FolderName });
    }

    private void OnClearPlaylist(object sender, RoutedEventArgs e)
    {
        if (!Dialogs.Confirm(this, L.T("清空播放列表"),
                L.T("清空播放列表？列表中的视频将被移除，文件本身不会被删除。"))) return;
        _playlist.Clear();
        _currentIndex = -1;
        _probeGeneration++;
        TxtTitle.Text = ""; TxtResolution.Text = ""; UpdateTopBarLayout();
        TxtCurrent.Text = "00:00"; BtnDuration.Content = "00:00";
        Progress.Value = 0;
        _mpv.Command("stop");
        ShowState("暂无播放内容", "将视频文件或文件夹拖入窗口，或点击下方按钮添加");
    }

    private void OnPlaylistDoubleClick(object sender, MouseButtonEventArgs e)
    {
        if (PlaylistBox.SelectedIndex >= 0) PlayIndex(PlaylistBox.SelectedIndex);
    }

    private void OnPlaylistRightDown(object sender, MouseButtonEventArgs e)
    {
        var item = ItemsControl.ContainerFromElement(PlaylistBox, e.OriginalSource as DependencyObject) as ListBoxItem;
        if (item == null) return;
        PlaylistBox.SelectedItem = item.Content;
        int index = PlaylistBox.SelectedIndex;
        var menu = Menu(
            Item("播放", () => PlayIndex(index)),
            Item("打开文件位置", () =>
            {
                string path = _playlist[index].Path;
                Process.Start("explorer.exe", $"/select,\"{path}\"");
            }),
            Item("从列表中删除", () =>
            {
                bool wasCurrent = index == _currentIndex;
                _playlist.RemoveAt(index);
                if (wasCurrent)
                {
                    _currentIndex = -1;
                    _mpv.Command("stop");
                    ShowState("暂无播放内容", "将视频文件或文件夹拖入窗口，或点击下方按钮添加");
                }
                else if (index < _currentIndex) _currentIndex--;
            }, gesture: "Delete"));
        menu.PlacementTarget = item;
        menu.IsOpen = true;
        e.Handled = true;
    }

    private void OnDrop(object sender, DragEventArgs e)
    {
        if (e.Data.GetData(DataFormats.FileDrop) is string[] files) OpenPaths(files);
    }
    private void OnDragOver(object sender, DragEventArgs e) =>
        e.Effects = e.Data.GetDataPresent(DataFormats.FileDrop) ? DragDropEffects.Copy : DragDropEffects.None;

    // ---------- 全屏 / 无边框 ----------
    [DllImport("user32.dll")]
    private static extern short GetKeyState(int vk);
    [DllImport("user32.dll")]
    private static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint flags);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern bool GetMonitorInfo(IntPtr monitor, ref MonitorInfo info);
    [StructLayout(LayoutKind.Sequential)]
    private struct MonitorInfo
    {
        public int Size;
        public RectNative Monitor;
        public RectNative Work;
        public uint Flags;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct RectNative { public int Left, Top, Right, Bottom; }

    private Rect CurrentMonitorBounds()
    {
        try
        {
            IntPtr hwnd = new WindowInteropHelper(this).Handle;
            IntPtr monitor = MonitorFromWindow(hwnd, 2); // MONITOR_DEFAULTTONEAREST
            var info = new MonitorInfo { Size = Marshal.SizeOf<MonitorInfo>() };
            if (monitor != IntPtr.Zero && GetMonitorInfo(monitor, ref info))
            {
                var dpi = VisualTreeHelper.GetDpi(this);
                return new Rect(info.Monitor.Left / dpi.DpiScaleX, info.Monitor.Top / dpi.DpiScaleY,
                    (info.Monitor.Right - info.Monitor.Left) / dpi.DpiScaleX,
                    (info.Monitor.Bottom - info.Monitor.Top) / dpi.DpiScaleY);
            }
        }
        catch { /* 取不到显示器时用虚拟屏 */ }
        return new Rect(SystemParameters.VirtualScreenLeft, SystemParameters.VirtualScreenTop,
            SystemParameters.VirtualScreenWidth, SystemParameters.VirtualScreenHeight);
    }

    // 全屏一步到位：视频容器直接铺满置顶，其他容器全部不显示；
    // 底栏/播放列表是独立覆盖容器，鼠标到最下面/最右边才弹出，
    // 弹出只覆盖画面、不挤压视频容器、不重新计算比例（卡顿/抽搐根源）。
    // 容器层级统一显隐：只动对应层级容器（顶栏/底栏/播放列表/分界），
    // 视频容器永不被隐藏或重排，全屏/无边框共用同一套，不单打独斗
    private void SetChromeContainersVisible(bool visible)
    {
        var v = visible ? Visibility.Visible : Visibility.Collapsed;
        TopBar.Visibility = v;
        BottomBar.Visibility = v;
        PlaylistPanel.Visibility = visible && _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
        PlaylistDivider.Visibility = visible && _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
        PlaylistColumn.Width = visible && _playlistVisible ? new GridLength(230) : new GridLength(0);
        DividerColumn.Width = visible && _playlistVisible ? new GridLength(1) : new GridLength(0);
        if (visible) ApplyPlaylistVisibility(); // 退出全屏/无边框顶栏/列表按原状态恢复，图标不搬家
    }

    private void SetFullscreenOverlays(bool on)
    {
        if (on)
        {
            // 底栏/播放列表移入 Popup 独立顶层：原生视频子窗空域限制下
            // 普通覆盖层会被画面盖住；Popup 才能浮在全屏画面上弹出
            if (BottomBar.Parent is Panel bp) bp.Children.Remove(BottomBar);
            BottomBar.Width = SafeSize(ActualWidth, 50); // 全屏底栏贴屏宽，不套窗口最小尺寸
            BottomBar.Visibility = Visibility.Visible;
            FullscreenBarPopup.Child = BottomBar;
            FullscreenBarPopup.IsOpen = false;
            if (PlaylistPanel.Parent is Panel pp) pp.Children.Remove(PlaylistPanel);
            PlaylistPanel.Width = 230;
            PlaylistPanel.Height = SafeSize(ActualHeight, 50); // 全屏播放列表贴屏高，不套窗口最小尺寸
            PlaylistPanel.Visibility = Visibility.Visible;
            FullscreenPlaylistPopup.Child = PlaylistPanel;
            FullscreenPlaylistPopup.IsOpen = false;
        }
        else
        {
            FullscreenBarPopup.IsOpen = false;
            FullscreenPlaylistPopup.IsOpen = false;
            FullscreenBarPopup.Child = null;
            FullscreenPlaylistPopup.Child = null;
            BottomBar.Width = double.NaN;
            Grid.SetRow(BottomBar, 1); Grid.SetRowSpan(BottomBar, 1);
            BottomBar.VerticalAlignment = VerticalAlignment.Stretch;
            if (BottomBar.Parent == null) VideoColumn.Children.Add(BottomBar);
            PlaylistPanel.Width = double.NaN; PlaylistPanel.Height = double.NaN;
            Grid.SetColumn(PlaylistPanel, 2); Grid.SetColumnSpan(PlaylistPanel, 1);
            PlaylistPanel.HorizontalAlignment = HorizontalAlignment.Stretch;
            if (PlaylistPanel.Parent == null) BodyGrid.Children.Add(PlaylistPanel);
        }
    }

    // 每次模式切换前收干净上一个功能的残留状态：拖动/单击判定/右键菜单/
    // 画面缩放平移全部清零，下一个功能从干净状态开始，连续挨个测不串扰。
    // 播放视频与不播放视频（空状态）走同一套，不分两套逻辑。
    private void ResetTransientState()
    {
        _dragging = false;
        _suppressNextClickUp = false;
        _clickTimer?.Stop();
        _lastLeftUpAt = DateTime.MinValue;
        _rightMenuOpen = false;
        _rightSecondPress = false;
        _mpv.SetDouble("video-zoom", 0);
        _mpv.SetDouble("video-pan-x", 0);
        _mpv.SetDouble("video-pan-y", 0);
    }

    private bool _barPopupOpen; // 倍速/音量面板打开时底栏不消失
    private void ShowFullscreenBar()
    {
        if (!_edgeOverlays) return;
        BottomBar.Visibility = Visibility.Visible;
        if (FullscreenBarPopup.IsOpen) return;
        var bounds = CurrentMonitorBounds();
        BottomBar.Width = SafeSize(bounds.Width, 50);
        BottomBar.Measure(new Size(BottomBar.Width, double.PositiveInfinity));
        double barH = Math.Max(24, BottomBar.DesiredSize.Height);
        FullscreenBarPopup.HorizontalOffset = bounds.Left;
        FullscreenBarPopup.VerticalOffset = bounds.Bottom - barH;
        FullscreenBarPopup.IsOpen = true;
    }
    private void HideFullscreenBar()
    {
        if (!_edgeOverlays || _barPopupOpen) return;
        if (FullscreenBarPopup.IsOpen) FullscreenBarPopup.IsOpen = false;
    }

    // 全屏独立入口：只记全屏自己的原外框，与无边框记录互不沾边
    private void EnterFullscreen()
    {
        if (_fullscreen) return;
        if (_borderless) ExitBorderless(force: true); // 先收干净无边框，再进全屏
        ResetTransientState();
        _fsPrevState = WindowState;
        _fsPrevBounds = WindowState == WindowState.Maximized
            ? RestoreBounds : new Rect(Left, Top, Width, Height);
        _fsPrevTopmost = Topmost;
        _hasFsPrev = true;
        _fullscreen = true;
        UnpinVideoSize(); // 全屏视频跟随铺满
        FreezeRedraw(true);
        try
        {
            SetChromeContainersVisible(false);
            SetFullscreenOverlays(true);
            var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
            if (chrome != null) chrome.ResizeBorderThickness = new Thickness(0);
            ResizeMode = ResizeMode.NoResize;
            MinWidth = 0; MinHeight = 0;
            WindowState = WindowState.Normal;
            var bounds = CurrentMonitorBounds();
            Left = bounds.Left; Top = bounds.Top;
            Width = SafeSize(bounds.Width, 50); Height = SafeSize(bounds.Height, 50);
            Topmost = true;
            UpdateLayout(); FlushRender();
        }
        finally { FreezeRedraw(false); }
        _host.SyncAndRedraw();
        Keyboard.Focus(this);
    }

    private void ExitFullscreen()
    {
        if (!_fullscreen) return;
        ResetTransientState();
        _fullscreen = false;
        FreezeRedraw(true);
        try
        {
            SetFullscreenOverlays(false);
            SetChromeContainersVisible(true);
            Topmost = _fsPrevTopmost;
            ResizeMode = ResizeMode.CanResize;
            var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
            if (chrome != null) chrome.ResizeBorderThickness = new Thickness(8);
            UpdateWindowMinSize();
            if (_hasFsPrev && _fsPrevBounds.Width > 0 && _fsPrevBounds.Height > 0)
            {
                Left = _fsPrevBounds.Left; Top = _fsPrevBounds.Top;
                Width = SafeSize(_fsPrevBounds.Width, EffectiveMinSize().W);
                Height = SafeSize(_fsPrevBounds.Height, EffectiveMinSize().H);
            }
            WindowState = _fsPrevState;
            EnsureTaskbarPresence();
            UpdateLayout();
            LockVideoRect();
            UpdateLayout(); FlushRender();
        }
        finally { FreezeRedraw(false); }
        _hasFsPrev = false; // 记录用完即清，不留残留给下一个功能
        _host.SyncAndRedraw();
        Keyboard.Focus(this);
    }

    private void OnFullscreen(object sender, RoutedEventArgs e) => ToggleFullscreen();
    private void ToggleFullscreen()
    {
        // 无共享防抖：连续挨个测（无边框→全屏、全屏→无边框）立马生效，
        // 同一消息多路到达已在鼠标层 50ms 去重，不需要再堵 600ms。
        if (_fullscreen) ExitFullscreen();
        else EnterFullscreen();
    }

    // 无边框（中键单击）：不是全屏。窗口不放大不缩小画面——外框收缩到当前视频画面
    // 所在矩形，只去掉标题栏/工具栏/播放列表等所有框框，画面大小位置完全不变。
    [DllImport("user32.dll")]
    private static extern IntPtr SendMessageW(IntPtr hwnd, int msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")]
    private static extern bool RedrawWindow(IntPtr hwnd, IntPtr rect, IntPtr region, uint flags);
    // 批量切换只呈现最终一帧：冻结期间改容器/外框并完成布局，解冻时
    // 必须失效重绘主窗表面——只发 WM_SETREDRAW true 不失效，旧顶栏会
    // 残留显示、新露出的区域会是空白透明条（中键/播放列表闪烁根源）。
    // 不带 RDW_ALLCHILDREN：只重绘 WPF 边框表面，视频子窗不动不刷新。
    [DllImport("dwmapi.dll")] private static extern int DwmFlush();
    // 等 WPF 渲染队列与 DWM 合成把最终帧做完再解冻呈现，中间帧不露面
    private void FlushRender()
    {
        Dispatcher.Invoke(() => { }, DispatcherPriority.Render);
        try { DwmFlush(); } catch { }
    }
    private void FreezeRedraw(bool freeze)
    {
        IntPtr hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero) return;
        if (freeze)
        {
            if (_freezeCount++ == 0)
            {
                _host.SetRedrawFrozen(true); // 视频画面本身也冻结，不闪空白透明
                SendMessageW(hwnd, 0x000B, IntPtr.Zero, IntPtr.Zero); // WM_SETREDRAW FALSE
            }
        }
        else if (_freezeCount > 0 && --_freezeCount == 0)
        {
            _host.SetRedrawFrozen(false);
            SendMessageW(hwnd, 0x000B, new IntPtr(1), IntPtr.Zero); // WM_SETREDRAW TRUE
            const uint RDW_INVALIDATE = 0x0001, RDW_UPDATENOW = 0x0100;
            RedrawWindow(hwnd, IntPtr.Zero, IntPtr.Zero, RDW_INVALIDATE | RDW_UPDATENOW);
            InvalidateVisual(); // WPF 表面同步重绘边框，视频子窗不在其中
        }
    }
    // 记录视频播放窗口（画面本身）的大小和屏幕位置——永远记这个，
    // 不是播放器窗口大小。含黑边时按实际画面比例裁到画面矩形。
    private Rect RecordVideoRect()
    {
        var dpi = VisualTreeHelper.GetDpi(this);
        var screenPt = _host.PointToScreen(new Point(0, 0));
        double picLeft = screenPt.X / dpi.DpiScaleX, picTop = screenPt.Y / dpi.DpiScaleY;
        double picW = Math.Max(50, _host.ActualWidth), picH = Math.Max(50, _host.ActualHeight);
        double aspect = VideoAspect();
        if (aspect > 0)
        {
            if (picW / picH > aspect) { double w = picH * aspect; picLeft += (picW - w) / 2; picW = w; }
            else { double h = picW / aspect; picTop += (picH - h) / 2; picH = h; }
        }
        return new Rect(picLeft, picTop, picW, picH);
    }

    private void ToggleBorderless()
    {
        if (_borderless) ExitBorderless();
        else EnterBorderless();
    }

    // 无边框新逻辑（唯一逻辑，老沉浸入口已彻底删除）：
    // 1) 永远记录视频播放窗口大小+屏幕位置（不是播放器窗口）；
    // 2) 先检测播放列表，没隐藏先隐藏；3) 隐藏上下边框只剩视频。
    private void EnterBorderless()
    {
        if (_borderless) return;
        if (_fullscreen) ExitFullscreen(); // 先收干净全屏，再按新逻辑进无边框
        ResetTransientState();
        _borderlessVideoRect = RecordVideoRect();
        _hasBorderlessVideoRect = true;
        double playerW = WindowState == WindowState.Maximized ? ActualWidth : Width;
        double playerH = WindowState == WindowState.Maximized ? ActualHeight : Height;
        _borderlessChrome = new Thickness(
            Math.Max(0, _borderlessVideoRect.Left - Left),
            Math.Max(0, _borderlessVideoRect.Top - Top),
            Math.Max(0, Left + playerW - _borderlessVideoRect.Right),
            Math.Max(0, Top + playerH - _borderlessVideoRect.Bottom));
        _borderlessPlaylistWasVisible = _playlistVisible;
        _borderlessPrevState = WindowState;
        _borderlessPrevTopmost = Topmost;
        FreezeRedraw(true);
        try
        {
            if (_playlistVisible)
            {
                TogglePlaylistOnce(false); // 先隐藏播放列表，视频钉住原样
                _playlistWasMaximized = false;
                _playlistWidthBeforeHide = double.NaN;
            }
            _borderless = true;
            UnpinVideoSize(); // 视频窗口本身就是窗口，缩放/拖动画面跟随
            SetChromeContainersVisible(false); // 隐藏上下边框，只剩视频
            var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
            if (chrome != null) chrome.ResizeBorderThickness = new Thickness(0);
            ResizeMode = ResizeMode.NoResize;
            MinWidth = 0; MinHeight = 0;
            WindowState = WindowState.Normal;
            Left = _borderlessVideoRect.Left; Top = _borderlessVideoRect.Top;
            Width = SafeSize(_borderlessVideoRect.Width, 50);
            Height = SafeSize(_borderlessVideoRect.Height, 50);
            UpdateLayout(); FlushRender(); // 只呈现最终一帧，不抽搐
        }
        finally { FreezeRedraw(false); }
        Keyboard.Focus(this);
    }

    private void ExitBorderless(bool force = false)
    {
        if (!_borderless) return;
        ResetTransientState();
        _borderless = false;
        _playlistVisible = _borderlessPlaylistWasVisible;
        _playlistDesired = _playlistVisible;
        _playlistWasMaximized = false;
        _playlistWidthBeforeHide = double.NaN;
        FreezeRedraw(true);
        try
        {
            SetChromeContainersVisible(true); // 边框/列表按记录加回
            Topmost = _borderlessPrevTopmost;
            ResizeMode = ResizeMode.CanResize;
            var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
            if (chrome != null) chrome.ResizeBorderThickness = new Thickness(8);
            UpdateWindowMinSize();
            if (_hasBorderlessVideoRect)
            {
                // 按记录的视频位置大小+边框占位加回（拖动/放大后也回记录处）
                PinVideoSize(_borderlessVideoRect.Width, _borderlessVideoRect.Height);
                Left = _borderlessVideoRect.Left - _borderlessChrome.Left;
                Top = _borderlessVideoRect.Top - _borderlessChrome.Top;
                Width = SafeSize(_borderlessVideoRect.Width + _borderlessChrome.Left + _borderlessChrome.Right,
                    EffectiveMinSize().W);
                Height = SafeSize(_borderlessVideoRect.Height + _borderlessChrome.Top + _borderlessChrome.Bottom,
                    EffectiveMinSize().H);
            }
            WindowState = _borderlessPrevState;
            EnsureTaskbarPresence();
            UpdateLayout(); FlushRender();
        }
        finally { FreezeRedraw(false); }
        _hasBorderlessVideoRect = false; // 记录用完即清，下次重新记录，不串扰
        _borderlessVideoRect = Rect.Empty;
        _borderlessChrome = new Thickness(0);
        Keyboard.Focus(this);
    }

    // 无边框 Ctrl+滚轮：缩放视频窗口本身（该多大就多大，无边框遮挡），
    // 焦点永远是窗口对角线中心点，不管鼠标在哪；可放大也可缩小。
    private void ZoomBorderlessWindow(int delta)
    {
        if (!_borderless || delta == 0) return;
        double cx = Left + Width / 2, cy = Top + Height / 2; // 对角线中心
        double factor = Math.Pow(1.1, delta / 120.0);
        double baseW = _hasBorderlessVideoRect ? _borderlessVideoRect.Width : Width;
        double baseH = _hasBorderlessVideoRect ? _borderlessVideoRect.Height : Height;
        double newW = Math.Clamp(Width * factor, Math.Max(80, baseW * 0.2), baseW * 4);
        double scale = newW / Width;
        double newH = Math.Clamp(Height * scale, Math.Max(80, baseH * 0.2), baseH * 4);
        newW = Width * (newH / Height); // 两边同一缩放比，比例不变
        Left = cx - newW / 2; Top = cy - newH / 2;
        Width = newW; Height = newH;
    }

    // Home 还原：无边框回记录的视频大小位置；有边框还原画面缩放/平移
    private void RestoreHome()
    {
        if (_borderless && _hasBorderlessVideoRect)
        {
            FreezeRedraw(true);
            try
            {
                Left = _borderlessVideoRect.Left; Top = _borderlessVideoRect.Top;
                Width = _borderlessVideoRect.Width; Height = _borderlessVideoRect.Height;
                UpdateLayout(); FlushRender();
            }
            finally { FreezeRedraw(false); }
        }
        _mpv.SetDouble("video-zoom", 0);
        _mpv.SetDouble("video-pan-x", 0);
        _mpv.SetDouble("video-pan-y", 0);
    }

    // ---------- 截图 / 导出 ----------
    private string CaptureFrameToTemp()
    {
        string file = Path.Combine(Path.GetTempPath(), $"tmpv_{Guid.NewGuid():N}.png");
        _mpv.SetString("screenshot-format", "png");
        _mpv.ScreenshotToFile(file);
        // mpv 截图是异步的，等文件出现
        for (int i = 0; i < 100 && !(File.Exists(file) && new FileInfo(file).Length > 0); i++)
            Thread.Sleep(20);
        return file;
    }

    private void CopyFrameToClipboard()
    {
        if (_currentIndex < 0) return;
        string file = CaptureFrameToTemp();
        if (!File.Exists(file)) { Prompt("截图失败"); return; }
        var img = new BitmapImage();
        img.BeginInit();
        img.CacheOption = BitmapCacheOption.OnLoad;
        img.UriSource = new Uri(file);
        img.EndInit(); img.Freeze();
        Clipboard.SetImage(img); // 保存到粘贴板，可以直接粘贴
        Prompt("已复制当前帧");
        try { File.Delete(file); } catch { }
    }

    private void ExportFrame()
    {
        if (_currentIndex < 0) return;
        Directory.CreateDirectory(_s.EffectiveExportFolder);
        string name = Path.GetFileNameWithoutExtension(_playlist[_currentIndex].Path);
        string stamp = FormatTime(_mpv.GetDouble("time-pos")).Replace(":", "-");
        string ext = _s.ExportFormat.ToLowerInvariant() == "jpg" ? "jpg" : "png";
        _mpv.SetString("screenshot-format", ext);
        string target = Path.Combine(_s.EffectiveExportFolder, $"{name}_{stamp}.{ext}");
        int n = 1;
        while (File.Exists(target))
            target = Path.Combine(_s.EffectiveExportFolder, $"{name}_{stamp}_{n++}.{ext}");
        _mpv.ScreenshotToFile(target);
        _ = Task.Run(() =>
        {
            for (int i = 0; i < 100 && !(File.Exists(target) && new FileInfo(target).Length > 0); i++)
                Thread.Sleep(50);
            Dispatcher.BeginInvoke(() => Prompt(File.Exists(target) ? "已导出当前帧" : "导出失败"));
        });
    }

    /// <summary>
    /// 画面框比例跟随视频：横屏/竖屏都不留多余黑边。保持窗口中心，
    /// 按视频显示宽高比调整窗口尺寸（播放列表/顶栏/底栏占位不变），
    /// 不超出工作区。全屏/无边框/最大化时不调整（屏幕/画面矩形已定）。
    /// </summary>
    // 只在新视频/旋转/用户拖动松手调用；适配完立即锁死视频小窗，
    // 其他边框按钮操作再也不能牵动它。返回 false 仅表示宽高比还没就绪可重试。
    internal bool FitWindowToVideo(bool anchorTopLeft = false)
    {
        if (!_s.FitWindowToVideo || _fullscreen || _borderless || _isSizing ||
            WindowState != WindowState.Normal || _currentIndex < 0)
        { if (!_fullscreen && !_borderless) LockVideoRect(); return true; }
        double aspect = VideoAspect(); // 实际宽高比通用计算，不写死任何比例
        if (aspect <= 0 || _host.ActualWidth <= 0 || _host.ActualHeight <= 0) return false;
        _aspectCache = aspect; // 先定横/竖屏，适配尺寸按对应最小规矩钳制
        double chromeW = Math.Max(0, ActualWidth - _host.ActualWidth);
        double chromeH = Math.Max(0, ActualHeight - _host.ActualHeight);
        var work = SystemParameters.WorkArea;
        double maxVideoW = Math.Max(200, work.Width - chromeW);
        double maxVideoH = Math.Max(150, work.Height - chromeH);
        // 装进当前画面框内等比例：只缩不涨，用户缩小绝不反放大
        double videoW = Math.Min(Math.Min(_host.ActualWidth, maxVideoW),
                                 Math.Min(_host.ActualHeight, maxVideoH) * aspect);
        double videoH = videoW / aspect;
        if (videoW > maxVideoW) { videoW = maxVideoW; videoH = videoW / aspect; }
        if (videoH > maxVideoH) { videoH = maxVideoH; videoW = videoH * aspect; }
        double newW = SafeSize(videoW + chromeW, EffectiveMinSize().W);
        double newH = SafeSize(videoH + chromeH, EffectiveMinSize().H);
        UpdateWindowMinSize();
        if (Math.Abs(newW - ActualWidth) < 1 && Math.Abs(newH - ActualHeight) < 1)
        { LockVideoRect(); return true; }
        double cx = Left + ActualWidth / 2, cy = Top + ActualHeight / 2;
        double oldLeft = Left, oldTop = Top;
        UnpinVideoSize(); // 明确适配时机才解锁
        Width = newW; Height = newH;
        Left = Math.Clamp(anchorTopLeft ? oldLeft : cx - newW / 2, work.Left, Math.Max(work.Left, work.Right - newW));
        Top = Math.Clamp(anchorTopLeft ? oldTop : cy - newH / 2, work.Top, Math.Max(work.Top, work.Bottom - newH));
        PinVideoSize(videoW, videoH); // 适配完按算好的尺寸锁死，不等布局回读
        return true;
    }

    // ---------- 视频区鼠标 ----------
    private Point _dragStart;
    private bool _dragging;
    private double _panStartX, _panStartY;
    private Point _dragCursorStart; // 按下时鼠标屏幕位置（物理像素）
    private double _dragWindowLeft, _dragWindowTop; // 按下时窗口位置
    [DllImport("user32.dll")] private static extern bool GetCursorPos(out PointNative point);

    private DateTime _lastLeftUpAt = DateTime.MinValue;
    private DateTime _lastDoubleAt = DateTime.MinValue;   // 一次双击只处理一次
    private Point _lastLeftUpPos;
    private int _lastMouseMsg; private long _lastMouseW, _lastMouseL; private DateTime _lastMouseAt;
    [DllImport("user32.dll")] private static extern bool ReleaseCapture();
    // 左右边缘缩放入口：原生视频子窗盖住窗口左边缘（列表隐藏时也盖右边缘），
    // WindowChrome 的缩放边收不到鼠标，只剩上下能拖、左右无效。
    // 边缘按下时转发系统缩放（WM_NCLBUTTONDOWN+HTLEFT/HTRIGHT），
    // 之后走同一 WM_SIZING 等比例约束，四边四角一致。
    private bool TryStartEdgeResize(int xPx, int yPx)
    {
        if (_fullscreen || _borderless || WindowState != WindowState.Normal) return false;
        var dpi = VisualTreeHelper.GetDpi(this);
        double x = xPx / dpi.DpiScaleX, y = yPx / dpi.DpiScaleY;
        const double edge = 8; // 与 ResizeBorderThickness 一致
        int hit = x <= edge ? 10 // HTLEFT
            : !_playlistVisible && x >= _host.ActualWidth - edge ? 11 // HTRIGHT
            : 0;
        if (hit == 0) return false;
        IntPtr hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd == IntPtr.Zero) return false;
        var screen = _host.PointToScreen(new Point(x, y));
        ReleaseCapture();
        SendMessageW(hwnd, 0x00A1, new IntPtr(hit),
            new IntPtr(((int)screen.Y << 16) | ((int)screen.X & 0xFFFF)));
        _suppressNextClickUp = true; // 缩放松手不误触暂停/播放
        return true;
    }
    private void OnVideoMouse(int msg, IntPtr wParam, IntPtr lParam)
    {
        // 同一消息可能经宿主子类化、子窗子类化、WndProc 多路到达，只处理一次
        var now = DateTime.Now;
        // 按钮消息多路到达时宿主/子窗坐标(lParam)可能不同，去重不能带坐标；
        // 50ms 内同类按钮消息只处理一次（真人不可能 50ms 内重复按下）
        bool isButton = msg is 0x0201 or 0x0202 or 0x0203 or 0x0204 or 0x0205 or 0x0207 or 0x0208 or 0x020B;
        if (isButton && msg == _lastMouseMsg && wParam.ToInt64() == _lastMouseW &&
            (now - _lastMouseAt).TotalMilliseconds < 50) return;
        if (!isButton && msg != 0x0200 && msg == _lastMouseMsg && wParam.ToInt64() == _lastMouseW &&
            lParam.ToInt64() == _lastMouseL && (now - _lastMouseAt).TotalMilliseconds < 30) return;
        _lastMouseMsg = msg; _lastMouseW = wParam.ToInt64(); _lastMouseL = lParam.ToInt64(); _lastMouseAt = now;
        // 鼠标移动消息极频繁：普通移动直接丢弃，绝不逐条 Dispatcher.Invoke 堵 UI 线程造成卡顿；
        // 只有全屏唤出底栏、放大后拖动画面才需要处理
        if (msg == 0x0200 && !_edgeOverlays && (wParam.ToInt64() & 0x0001) == 0) return;
        Dispatcher.BeginInvoke(() =>
        {
            int x = (short)(lParam.ToInt64() & 0xFFFF);
            int y = (short)((lParam.ToInt64() >> 16) & 0xFFFF);
            if (msg == 0x0200 && _edgeOverlays)
            {
                // 视频子窗盖住窗口时 WPF 收不到移动，走原生消息同一判定
                var dpi = VisualTreeHelper.GetDpi(this);
                UpdateFullscreenEdges(x / dpi.DpiScaleX, y / dpi.DpiScaleY);
            }
            switch (msg)
            {
                case 0x0201: // 左键按下：边缘先缩放，否则开始画面拖动判定
                    if (TryStartEdgeResize(x, y)) break;
                    _dragStart = new Point(x, y);
                    _dragging = false;
                    if (GetCursorPos(out var cursor)) _dragCursorStart = new Point(cursor.X, cursor.Y);
                    _dragWindowLeft = Left; _dragWindowTop = Top;
                    _panStartX = _mpv.GetDouble("video-pan-x");
                    _panStartY = _mpv.GetDouble("video-pan-y");
                    break;
                case 0x0200: // 移动：无边框拖窗口位置；有边框放大后拖画面
                    if ((wParam.ToInt64() & 0x0001) != 0)
                    {
                        double dx = x - _dragStart.X, dy = y - _dragStart.Y;
                        if (_borderless)
                        {
                            // 只要无边框就拖窗口，不管放没放大；用屏幕坐标算
                            // 位移，窗口移动后客户区坐标变化也不会来回抽搐
                            if (GetCursorPos(out var cur))
                            {
                                double sdx = cur.X - _dragCursorStart.X, sdy = cur.Y - _dragCursorStart.Y;
                                if (Math.Abs(sdx) + Math.Abs(sdy) > 4) _dragging = true;
                                if (_dragging)
                                {
                                    var dpi = VisualTreeHelper.GetDpi(this);
                                    Left = _dragWindowLeft + sdx / dpi.DpiScaleX;
                                    Top = _dragWindowTop + sdy / dpi.DpiScaleY;
                                }
                            }
                        }
                        else if (_mpv.GetDouble("video-zoom") > 0)
                        {
                            if (Math.Abs(dx) + Math.Abs(dy) > 4) _dragging = true;
                            if (_dragging && ActualWidth > 0)
                            {
                                _mpv.SetDouble("video-pan-x", _panStartX + dx / ActualWidth);
                                _mpv.SetDouble("video-pan-y", _panStartY + dy / ActualHeight);
                            }
                        }
                    }
                    break;
                case 0x0202: // 左键松开：单击判定（等双击窗口）
                    Keyboard.Focus(this); // 键盘焦点回主窗口，Tab/快捷键才生效
                    if (_host.ShowEmpty)
                    {
                        bool wasDragging = _dragging; _dragging = false;
                        if (!wasDragging && !_borderless && _host.IsInAddButton(x, y))
                            OnAddFiles(this, new RoutedEventArgs());
                        break;
                    }
                    if (_suppressNextClickUp) { _suppressNextClickUp = false; break; }
                    if (_dragging) { _dragging = false; break; }
                    // mpv 子窗口未必有双击消息，手动判定：收紧间隔/位移，两次单击不误触发双击
                    if ((DateTime.Now - _lastLeftUpAt).TotalMilliseconds < DoubleClickMs &&
                        Math.Abs(x - _lastLeftUpPos.X) <= 4 && Math.Abs(y - _lastLeftUpPos.Y) <= 4)
                    {
                        if ((DateTime.Now - _lastDoubleAt).TotalMilliseconds < 500) break;
                        _lastDoubleAt = DateTime.Now;
                        _lastLeftUpAt = DateTime.MinValue;
                        _clickTimer?.Stop();
                        DoMouseAction(_s.MouseLeftDouble);
                        break;
                    }
                    _lastLeftUpAt = DateTime.Now;
                    _lastLeftUpPos = new Point(x, y);
                    _clickTimer?.Stop();
                    _clickTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(DoubleClickMs) };
                    _clickTimer.Tick += (_, _) =>
                    {
                        _clickTimer.Stop();
                        DoMouseAction(_s.MouseLeftClick);
                    };
                    _clickTimer.Start();
                    break;
                case 0x0203: // 左键双击（左双击=全屏，与中键无边框严格区分）
                    if ((DateTime.Now - _lastDoubleAt).TotalMilliseconds < 500) break;
                    _lastDoubleAt = DateTime.Now;
                    _lastLeftUpAt = DateTime.MinValue;
                    _clickTimer?.Stop();
                    _suppressNextClickUp = true; // 双击后的松开不能再触发单击暂停
                    DoMouseAction(_s.MouseLeftDouble);
                    break;
                case 0x0204: // 右键按下：无反应；若菜单已开，标记第二次按下
                    if (_rightMenuOpen) _rightSecondPress = true;
                    break;
                case 0x0205: // 右键松开：第一次出菜单，第二次关闭菜单（不再进无边框）
                    if (_rightSecondPress)
                    {
                        _rightSecondPress = false;
                        _rightMenuOpen = false;
                        DoMouseAction(_s.MouseRightDouble);
                    }
                    else if (_s.MouseRightClick != "打开菜单")
                    {
                        DoMouseAction(_s.MouseRightClick);
                    }
                    else
                    {
                        var menu = BuildVideoMenu();
                        menu.PlacementTarget = this;
                        menu.Placement = PlacementMode.MousePoint;
                        menu.Closed += (_, _) => { _rightMenuOpen = false; _rightSecondPress = false; };
                        // 菜单打开时右键被菜单捕获：在菜单上再右键松开 = 关闭菜单
                        menu.PreviewMouseRightButtonUp += (_, ev) =>
                        {
                            ev.Handled = true;
                            menu.IsOpen = false;
                            DoMouseAction(_s.MouseRightDouble);
                        };
                        menu.IsOpen = true;
                        _rightMenuOpen = true;
                    }
                    break;
                case 0x0208: // 中键松开：单击进/退无边框（设置可改）
                    Keyboard.Focus(this);
                    DoMouseAction(_s.MouseMiddleClick);
                    break;
                case 0x020A: // 滚轮
                    int delta = (short)((wParam.ToInt64() >> 16) & 0xFFFF);
                    bool ctrl = (GetKeyState(0x11) & 0x8000) != 0;  // VK_CONTROL
                    bool shift = (GetKeyState(0x10) & 0x8000) != 0; // VK_SHIFT
                    bool alt = (GetKeyState(0x12) & 0x8000) != 0;   // VK_MENU
                    string action = ctrl ? _s.WheelCtrl : shift ? _s.WheelShift : alt ? _s.WheelAlt : _s.WheelPlain;
                    if (action == "画面缩放")
                    {
                        if (_borderless) ZoomBorderlessWindow(delta); // 窗口本身中心缩放
                        else
                        {
                            // 有边框画面缩放：可放大也可缩小（负值缩小）
                            double zoom = Math.Clamp(_mpv.GetDouble("video-zoom") + delta / 120.0 * 0.15, -2, 3);
                            _mpv.SetDouble("video-zoom", zoom);
                            if (zoom <= 0) { _mpv.SetDouble("video-pan-x", 0); _mpv.SetDouble("video-pan-y", 0); }
                        }
                    }
                    else if (action == "音量大小")
                        SetVolume(_mpv.GetDouble("volume") + (delta > 0 ? 5 : -5));
                    break;
                case 0x020B: // 侧键
                    int which = (int)((wParam.ToInt64() >> 16) & 0xFFFF);
                    DoMouseAction(which == 1 ? _s.MouseSideBack : _s.MouseSideForward);
                    break;
            }
        });
    }

    private void DoMouseAction(string action)
    {
        switch (action)
        {
            case "暂停/播放": TogglePause(); break;
            case "全屏播放": ToggleFullscreen(); break;
            case "无边框（只展示视频）": ToggleBorderless(); break;
            case "静音": ToggleMute(); break;
            case "上一个视频": PlayIndex(_currentIndex - 1); break;
            case "下一个视频": PlayIndex(_currentIndex + 1); break;
            case "打开菜单": break; // 由右键时序处理
        }
    }

    // ---------- 键盘 ----------
    internal string BindingOf(Key key, ModifierKeys mods)
    {
        string name = key.ToString();
        var parts = new List<string>();
        if (mods.HasFlag(ModifierKeys.Control)) parts.Add("Ctrl");
        if (mods.HasFlag(ModifierKeys.Shift)) parts.Add("Shift");
        if (mods.HasFlag(ModifierKeys.Alt)) parts.Add("Alt");
        parts.Add(name);
        return string.Join("+", parts);
    }

    private string? ActionFor(Key key, ModifierKeys mods)
    {
        string binding = BindingOf(key, mods);
        foreach (var (action, bindings) in _s.Shortcuts)
            if (bindings.Contains(binding)) return action;
        return null;
    }

    // 视频区原生窗口转发的键盘消息（焦点在 mpv 子窗口时 WPF 收不到，必须走这里）
    private void OnVideoKey(int msg, IntPtr wParam, IntPtr lParam)
    {
        Dispatcher.BeginInvoke(() =>
        {
            var key = KeyInterop.KeyFromVirtualKey((int)wParam);
            var mods = ModifierKeys.None;
            if (Keyboard.IsKeyDown(Key.LeftCtrl) || Keyboard.IsKeyDown(Key.RightCtrl)) mods |= ModifierKeys.Control;
            if (Keyboard.IsKeyDown(Key.LeftShift) || Keyboard.IsKeyDown(Key.RightShift)) mods |= ModifierKeys.Shift;
            if (Keyboard.IsKeyDown(Key.LeftAlt) || Keyboard.IsKeyDown(Key.RightAlt)) mods |= ModifierKeys.Alt;
            bool repeat = (lParam.ToInt64() & 0x40000000) != 0;
            if (msg is 0x0100 or 0x0104) HandleKeyDown(key, mods, repeat);
            else HandleKeyUp(key, mods);
        });
    }

    private void OnPreviewKeyDown(object sender, KeyEventArgs e)
    {
        if (Keyboard.FocusedElement is TextBox) return; // 输入框里正常打字
        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        if (HandleKeyDown(key, Keyboard.Modifiers, e.IsRepeat)) e.Handled = true;
    }

    private bool HandleKeyDown(Key key, ModifierKeys mods, bool isRepeat)
    {
        // 同一次物理按键可能经 WPF PreviewKeyDown 与 mpv 子窗子类化两路到达：
        // 非重复按键 120ms 内同键同修饰只处理一次，否则 Tab 等开关型功能
        // 会被切换两次互相抵消，表现为按了没反应。长按重复(isRepeat)不受影响。
        var nowKey = DateTime.Now;
        if (!isRepeat && key == _lastKeyDownKey && mods == _lastKeyDownMods &&
            (nowKey - _lastKeyDownAt).TotalMilliseconds < 120) return true;
        if (!isRepeat) { _lastKeyDownKey = key; _lastKeyDownMods = mods; _lastKeyDownAt = nowKey; }
        if (key == Key.Escape)
        {
            if (_borderless) ExitBorderless();
            else if (_fullscreen) ToggleFullscreen();
            return true;
        }
        if (key == Key.Home && mods == ModifierKeys.None)
        {
            if (!isRepeat) RestoreHome(); // Home 还原大小位置/画面缩放
            return true;
        }
        if (_s.MediaKeys)
        {
            if (key == Key.MediaPlayPause) { TogglePause(); return true; }
            if (key == Key.MediaNextTrack) { PlayIndex(_currentIndex + 1); return true; }
            if (key == Key.MediaPreviousTrack) { PlayIndex(_currentIndex - 1); return true; }
        }
        string? action = ActionFor(key, mods);
        if (action == null) return false;
        switch (action)
        {
            case "前进/长按倍速":
                if (!_forwardDown && !isRepeat)
                {
                    _forwardDown = true;
                    _forwardDownAt = DateTime.Now;
                    _longSpeedActive = false;
                    _longTimer?.Stop();
                    _longTimer = new DispatcherTimer
                        { Interval = TimeSpan.FromSeconds(Math.Max(0.05, _s.LongPressSeconds)) };
                    _longTimer.Tick += (_, _) =>
                    {
                        _longTimer.Stop();
                        if (!_forwardDown) return;
                        _longSpeedActive = true;
                        ApplySpeedAndSync();
                        Prompt($"倍速 {_s.LongPressSpeed:0.00}×");
                    };
                    _longTimer.Start();
                }
                break;
            case "回退5秒":
                _mpv.SeekRelative(-5); // 按下立即回退，长按靠按键重复持续回退
                Prompt("回退 5 秒");
                break;
            case "音量增大": SetVolume(_mpv.GetDouble("volume") + 5); break;
            case "音量减小": SetVolume(_mpv.GetDouble("volume") - 5); break;
            default:
                if (!isRepeat) RunAction(action);
                break;
        }
        return true;
    }

    private void OnPreviewKeyUp(object sender, KeyEventArgs e)
    {
        var key = e.Key == Key.System ? e.SystemKey : e.Key;
        if (HandleKeyUp(key, Keyboard.Modifiers)) e.Handled = true;
    }

    private bool HandleKeyUp(Key key, ModifierKeys mods)
    {
        bool handled = ActionFor(key, mods) != null || ActionFor(key, ModifierKeys.None) != null;
        if (ActionFor(key, mods) != "前进/长按倍速" &&
            ActionFor(key, ModifierKeys.None) != "前进/长按倍速") return handled;
        if (!_forwardDown) return handled;
        _forwardDown = false;
        _longTimer?.Stop();
        if (_longSpeedActive)
        {
            _longSpeedActive = false;
            ApplySpeedAndSync(); // 松开恢复常规倍速
        }
        else
        {
            _mpv.SeekRelative(5); // 短按松开时前进 5 秒
            Prompt("前进 5 秒");
        }
        return true;
    }

    private void RunAction(string action)
    {
        switch (action)
        {
            case "播放/暂停": TogglePause(); break;
            case "全屏": ToggleFullscreen(); break;
            case "上一首": PlayIndex(_currentIndex - 1); break;
            case "下一首": PlayIndex(_currentIndex + 1); break;
            case "上一帧": OnFrameBack(this, new RoutedEventArgs()); break;
            case "下一帧": OnFrameStep(this, new RoutedEventArgs()); break;
            case "AB点循环": OnAbLoop(this, new RoutedEventArgs()); break;
            case "播放模式": OnPlayMode(this, new RoutedEventArgs()); break;
            case "字幕": OnSubtitleMenu(BtnSubtitle, new RoutedEventArgs()); break;
            case "音轨": OnAudioMenu(BtnAudio, new RoutedEventArgs()); break;
            case "倍速面板": OnSpeedPanel(this, new RoutedEventArgs()); break;
            case "媒体信息": ToggleTabOverlay(); break;
            case "静音": ToggleMute(); break;
            case "旋转画面": SetRotate(_rotate + 90); break;
            case "添加文件": OnAddFiles(this, new RoutedEventArgs()); break;
            case "打开文件夹": OnOpenFolder(this, new RoutedEventArgs()); break;
            case "复制当前帧": CopyFrameToClipboard(); break;
        }
    }

    internal MpvPlayer Player => _mpv;
}
