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

/// <summary>
/// 承载 libmpv 渲染的原生子窗口。
/// 关键：宿主必须先真实创建并可见，mpv 才能拿到非零 wid 把画面嵌进来；
/// mpv 的子窗口会盖住宿主，鼠标/键盘消息先到 mpv 子窗口，所以必须子类化
/// mpv 子窗口把消息转发出来，否则单击/双击/右键/滚轮/侧键/Tab 全失效。
/// 空状态/加载/错误用 GDI 直接画在宿主上（WPF 内容会被原生子窗盖住，airspace）。
/// </summary>
public sealed class MpvHost : HwndHost
{
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr CreateWindowEx(int exStyle, string className, string windowName,
        int style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr param);
    [DllImport("user32.dll")] private static extern bool DestroyWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool EnumChildWindows(IntPtr parent, EnumChildProc cb, IntPtr param);
    [DllImport("user32.dll")] private static extern bool ShowWindow(IntPtr hwnd, int cmd);
    [DllImport("user32.dll")] private static extern bool GetClientRect(IntPtr hwnd, out RectNative rect);
    [DllImport("user32.dll")] private static extern bool InvalidateRect(IntPtr hwnd, IntPtr rect, bool erase);
    [DllImport("user32.dll")] private static extern IntPtr BeginPaint(IntPtr hwnd, out PaintStruct ps);
    [DllImport("user32.dll")] private static extern bool EndPaint(IntPtr hwnd, ref PaintStruct ps);
    [DllImport("user32.dll")] private static extern int FillRect(IntPtr hdc, ref RectNative rect, IntPtr brush);
    [DllImport("user32.dll")] private static extern int FrameRect(IntPtr hdc, ref RectNative rect, IntPtr brush);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int DrawTextW(IntPtr hdc, string text, int count, ref RectNative rect, uint format);
    [DllImport("gdi32.dll")] private static extern int SetTextColor(IntPtr hdc, int color);
    [DllImport("gdi32.dll")] private static extern int SetBkMode(IntPtr hdc, int mode);
    [DllImport("user32.dll")] private static extern IntPtr SetWindowLongPtr(IntPtr hwnd, int index, IntPtr newLong);
    [DllImport("user32.dll")] private static extern IntPtr CallWindowProc(IntPtr prev, IntPtr hwnd, int msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] private static extern IntPtr GetParent(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool GetWindowRect(IntPtr hwnd, out RectNative rect);
    [DllImport("user32.dll")] private static extern bool MoveWindow(IntPtr hwnd, int x, int y, int w, int h, bool repaint);
    [DllImport("user32.dll")] private static extern bool UpdateWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern IntPtr SetClassLongPtr(IntPtr hwnd, int index, IntPtr newLong);
    [DllImport("gdi32.dll")] private static extern IntPtr CreateSolidBrush(int color);
    [DllImport("gdi32.dll")] private static extern bool DeleteObject(IntPtr obj);
    [DllImport("gdi32.dll")] private static extern IntPtr SelectObject(IntPtr hdc, IntPtr obj);
    [DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr CreateFontW(int height, int width, int escapement, int orientation,
        int weight, uint italic, uint underline, uint strikeOut, uint charSet, uint outPrecision,
        uint clipPrecision, uint quality, uint pitchAndFamily, string face);

    private delegate bool EnumChildProc(IntPtr hwnd, IntPtr param);
    private delegate IntPtr SubclassProcDelegate(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    private struct RectNative { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    private struct PaintStruct
    {
        public IntPtr Hdc; public int Erase; public RectNative Paint;
        public int Restore; public int IncUpdate;
        [MarshalAs(UnmanagedType.ByValArray, SizeConst = 32)] public byte[] Reserved;
    }

    public event Action<int, IntPtr, IntPtr>? MouseMessage;
    public event Action<int, IntPtr, IntPtr>? KeyMessage;

    private IntPtr _hwnd;
    private IntPtr _mpvChild;
    private readonly Dictionary<IntPtr, IntPtr> _origProcs = new();
    private SubclassProcDelegate? _subProc; // 必须保活，否则回调被回收崩溃

    public bool ShowEmpty { get; private set; } = true;
    public bool ShowCover { get; private set; } // 最小化还原主题色遮挡（设置开启时）
    private string _emptyTitle = "暂无播放内容";
    private string _emptySub = "将视频文件或文件夹拖入窗口，或点击下方按钮添加";
    private int _bg = 0x000000, _text = 0xEAE8E8, _muted = 0xA19B9A, _accent = 0xF6823B;

    private static int ColorRef(Color c) => c.R | (c.G << 8) | (c.B << 16);
    public void SetColors(Color bg, Color text, Color muted, Color accent)
    {
        _bg = ColorRef(bg); _text = ColorRef(text); _muted = ColorRef(muted); _accent = ColorRef(accent);
        if (_hwnd != IntPtr.Zero && ShowEmpty) InvalidateRect(_hwnd, IntPtr.Zero, true);
    }

    /// <summary>宿主与 mpv 子窗尺寸同步 + 全窗失效重绘：最小化还原/退出全屏后
    /// 子窗尺寸若没跟上会出现白屏、小黑条或画面重复，必须强制对齐并重绘。</summary>
    /// <summary>强制 mpv 子窗重绘当前帧（尺寸没变也要画）：最小化还原后
    /// vo 表面已失效，只同步尺寸不失效重绘就会白屏/黑屏，点播放才恢复。</summary>
    public void ForceRedraw()
    {
        if (_hwnd == IntPtr.Zero) return;
        AttachToMpvChild();
        // 只失效 mpv 子窗，绝不失效宿主：宿主 WM_PAINT 会填主题色盖住画面一帧=黑/白闪
        if (!ShowEmpty && !ShowCover && _mpvChild != IntPtr.Zero)
        {
            InvalidateRect(_mpvChild, IntPtr.Zero, false);
            UpdateWindow(_mpvChild);
        }
    }

    /// <summary>主题色遮挡画面开关：开启隐藏视频只露主题背景，关闭恢复视频并重绘。</summary>
    public void SetCover(bool cover)
    {
        ShowCover = cover;
        if (cover) { HideMpvChild(); if (_hwnd != IntPtr.Zero) { InvalidateRect(_hwnd, IntPtr.Zero, false); UpdateWindow(_hwnd); } }
        else if (!ShowEmpty)
        {
            AttachToMpvChild();
            if (_mpvChild != IntPtr.Zero) ShowWindow(_mpvChild, 5);
            SyncAndRedraw(); ForceRedraw();
        }
    }

    public void SyncAndRedraw()
    {
        if (_hwnd == IntPtr.Zero) return;
        AttachToMpvChild();
        if (GetClientRect(_hwnd, out var rc) && rc.Right > 0 && rc.Bottom > 0)
            EnumChildWindows(_hwnd, (child, _) =>
            {
                // 只同步直接子窗口：mpv 内部更深层的窗口有自己的布局，
                // 把它们也拉满宿主会造成黑条/画面重复残留
                if (GetParent(child) != _hwnd) return true;
                bool same = GetWindowRect(child, out var wr) &&
                            wr.Right - wr.Left == rc.Right && wr.Bottom - wr.Top == rc.Bottom;
                if (!same)
                {
                    MoveWindow(child, 0, 0, rc.Right, rc.Bottom, false);
                    InvalidateRect(child, IntPtr.Zero, false); // 不擦除背景：擦除=白闪
                    UpdateWindow(child);
                }
                // 尺寸没变（如中键无边框画面原样）绝不强制重画：流畅第一，不闪动
                return true;
            }, IntPtr.Zero);
        if (ShowEmpty || ShowCover) { InvalidateRect(_hwnd, IntPtr.Zero, false); UpdateWindow(_hwnd); }
    }

    public void RefreshEmpty()
    {
        if (_hwnd != IntPtr.Zero && ShowEmpty) InvalidateRect(_hwnd, IntPtr.Zero, true);
    }

    public void SetEmpty(string title, string sub)
    {
        _emptyTitle = title; _emptySub = sub; ShowEmpty = true; ShowCover = false;
        HideMpvChild();
        if (_hwnd != IntPtr.Zero) InvalidateRect(_hwnd, IntPtr.Zero, true);
    }

    public void HideEmpty()
    {
        ShowEmpty = false; ShowCover = false;
        AttachToMpvChild();
        if (_mpvChild != IntPtr.Zero) ShowWindow(_mpvChild, 5); // SW_SHOW
        SyncAndRedraw(); // 不擦除宿主背景，避免先白后画闪一下
    }

    private void HideMpvChild()
    {
        if (_mpvChild == IntPtr.Zero) AttachToMpvChild();
        if (_mpvChild != IntPtr.Zero) ShowWindow(_mpvChild, 0); // SW_HIDE，露出 GDI 空状态
    }

    /// <summary>
    /// 子类化宿主本身 + 全部后代窗口转发鼠标/键盘。
    /// mpv 用 wid 时可能直接接管宿主窗口过程，也可能在里面再建子窗口，
    /// 只挂第一个子窗口会漏掉真正的画面窗口，导致鼠标功能全失效。
    /// </summary>
    public void AttachToMpvChild()
    {
        if (_hwnd == IntPtr.Zero) return;
        _subProc ??= SubclassProc;
        var targets = new List<IntPtr> { _hwnd };
        EnumChildWindows(_hwnd, (child, _) => { targets.Add(child); return true; }, IntPtr.Zero);
        foreach (IntPtr t in targets)
        {
            if (t != _hwnd && _mpvChild == IntPtr.Zero) _mpvChild = t;
            if (_origProcs.ContainsKey(t)) continue;
            IntPtr orig = SetWindowLongPtr(t, -4, Marshal.GetFunctionPointerForDelegate(_subProc));
            if (orig != IntPtr.Zero) _origProcs[t] = orig;
        }
        if ((ShowEmpty || ShowCover) && _mpvChild != IntPtr.Zero) ShowWindow(_mpvChild, 0);
    }

    private static bool IsMouseMsg(int msg) =>
        msg is 0x0201 or 0x0202 or 0x0203 or 0x0204 or 0x0205 or 0x0207 or 0x0208 or 0x020A or 0x020B or 0x020C or 0x0200;
    private static bool IsKeyMsg(int msg) => msg is 0x0100 or 0x0101 or 0x0104 or 0x0105;

    private IntPtr SubclassProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam)
    {
        if (msg == 0x0021) return new IntPtr(3); // WM_MOUSEACTIVATE -> MA_NOACTIVATE：不抢键盘焦点
        if (IsMouseMsg(msg)) MouseMessage?.Invoke(msg, wParam, lParam);
        if (msg == 0x020B) return new IntPtr(1); // WM_XBUTTONDOWN 必须返回 TRUE 侧键才算已处理
        if (IsKeyMsg(msg)) { KeyMessage?.Invoke(msg, wParam, lParam); return IntPtr.Zero; }
        return _origProcs.TryGetValue(hwnd, out IntPtr orig)
            ? CallWindowProc(orig, hwnd, msg, wParam, lParam) : IntPtr.Zero;
    }

    protected override HandleRef BuildWindowCore(HandleRef hwndParent)
    {
        const int WS_CHILD = 0x40000000, WS_VISIBLE = 0x10000000, WS_CLIPSIBLINGS = 0x04000000, SS_NOTIFY = 0x00000100;
        _hwnd = CreateWindowEx(0, "STATIC", "", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS | SS_NOTIFY,
            0, 0, 100, 100, hwndParent.Handle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        // STATIC 默认白底：最小化还原/重绘间隙会闪白屏，类背景改黑
        SetClassLongPtr(_hwnd, -10, CreateSolidBrush(0x000000)); // GCLP_HBRBACKGROUND
        return new HandleRef(this, _hwnd);
    }

    protected override void DestroyWindowCore(HandleRef hwnd)
    {
        foreach (var (hwnd2, orig) in _origProcs) SetWindowLongPtr(hwnd2, -4, orig);
        _origProcs.Clear();
        DestroyWindow(hwnd.Handle);
    }

    private RectNative ButtonRect(int w, int h) =>
        new() { Left = w / 2 - 55, Top = h / 2 + 34, Right = w / 2 + 55, Bottom = h / 2 + 70 };

    public bool IsInAddButton(int x, int y)
    {
        if (_hwnd == IntPtr.Zero || !GetClientRect(_hwnd, out var rc)) return false;
        var b = ButtonRect(rc.Right, rc.Bottom);
        return x >= b.Left && x <= b.Right && y >= b.Top && y <= b.Bottom;
    }

    private void PaintEmpty(IntPtr hwnd)
    {
        IntPtr hdc = BeginPaint(hwnd, out var ps);
        GetClientRect(hwnd, out var rc);
        int w = rc.Right, h = rc.Bottom;
        IntPtr bgBrush = CreateSolidBrush(_bg);
        FillRect(hdc, ref rc, bgBrush);
        DeleteObject(bgBrush);
        SetBkMode(hdc, 1); // TRANSPARENT
        const uint DT_CENTER = 0x1, DT_VCENTER = 0x4, DT_SINGLELINE = 0x20, DT_WORDBREAK = 0x10;
        IntPtr titleFont = CreateFontW(-23, 0, 0, 0, 700, 0, 0, 0, 1, 0, 0, 5, 0, "Microsoft YaHei UI");
        IntPtr old = SelectObject(hdc, titleFont);
        SetTextColor(hdc, _text);
        var titleRect = new RectNative { Left = 20, Top = h / 2 - 58, Right = w - 20, Bottom = h / 2 - 24 };
        DrawTextW(hdc, _emptyTitle, -1, ref titleRect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        IntPtr subFont = CreateFontW(-15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, "Microsoft YaHei UI");
        SelectObject(hdc, subFont);
        SetTextColor(hdc, _muted);
        var subRect = new RectNative { Left = 40, Top = h / 2 - 18, Right = w - 40, Bottom = h / 2 + 28 };
        DrawTextW(hdc, _emptySub, -1, ref subRect, DT_CENTER | DT_WORDBREAK);
        var btn = ButtonRect(w, h);
        IntPtr accentBrush = CreateSolidBrush(_accent);
        FrameRect(hdc, ref btn, accentBrush);
        DeleteObject(accentBrush);
        SetTextColor(hdc, _text);
        DrawTextW(hdc, L.T("添加文件"), -1, ref btn, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        SelectObject(hdc, old);
        DeleteObject(titleFont);
        DeleteObject(subFont);
        EndPaint(hwnd, ref ps);
    }

    protected override IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        if (msg == 0x000F) // WM_PAINT：绝不交回 STATIC 默认绘制（白底=白闪）
        {
            if (ShowEmpty) PaintEmpty(hwnd);
            else
            {
                // 视频子窗盖住宿主：什么都不画，填主题色会在最小化还原时闪一帧黑/白
                BeginPaint(hwnd, out var ps);
                EndPaint(hwnd, ref ps);
            }
            handled = true; return IntPtr.Zero;
        }
        if (msg == 0x0014) { handled = true; return new IntPtr(1); } // WM_ERASEBKGND
        if (msg == 0x0005) SyncAndRedraw(); // WM_SIZE 立即同步子窗尺寸，不等防抖
        if (IsMouseMsg(msg)) MouseMessage?.Invoke(msg, wParam, lParam);
        if (IsKeyMsg(msg)) KeyMessage?.Invoke(msg, wParam, lParam);
        return base.WndProc(hwnd, msg, wParam, lParam, ref handled);
    }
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
    private bool _fullscreen;
    private bool _borderless;
    private WindowState _prevState;
    private Rect _prevBounds;
    private bool _prevTopmost;
    private DispatcherTimer? _loadTimer;
    private string? _loadingPath;
    private double? _abA, _abB;
    private int _rotate;
    private bool _mpvReady;
    private int _pendingIndex = -1;
    private bool _suppressNextClickUp;
    private bool _playlistVisible = true;
    private DateTime _suppressFitUntil = DateTime.MinValue;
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
    private double _thumbCenterX; // 鼠标尖在进度条坐标系中的 x，缩略图中心点与之同一垂直线
    private const double ThumbPreviewWidth = 170; // 图 160 + 内边距 4×2 + 边框 1×2，中心点在 85 处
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
        PlaylistBox.ItemsSource = _playlist;
        PlaylistBox.SelectionChanged += (_, _) =>
        {
            if (!_suppressPlaylistSelection && PlaylistBox.SelectedIndex >= 0 &&
                PlaylistBox.SelectedIndex != _currentIndex)
                PlayIndex(PlaylistBox.SelectedIndex);
        };
        VideoHostSlot.Content = _host;
        _host.MouseMessage += OnVideoMouse;
        _host.KeyMessage += OnVideoKey;
        _host.AllowDrop = true; // 拖到视频画面上也能打开（原生子窗不转发 WPF Drop）
        _host.Drop += OnDrop;
        _host.DragOver += OnDragOver;
        Loaded += OnLoaded;
        SourceInitialized += (_, _) =>
            System.Windows.Interop.HwndSource.FromHwnd(
                new System.Windows.Interop.WindowInteropHelper(this).Handle)?.AddHook(MaximizeHook);
        BottomBar.MouseMove += (_, _) => ShowFullscreenBar(); // 全屏时鼠标在底部栏上保持显示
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
            _lastWindowState = WindowState;
            MaxIcon.Data = FrozenGeometry(
            WindowState == WindowState.Maximized
                ? "M8,8 L20,8 L20,20 L8,20 Z M4,16 L4,4 L16,4"
                : "M5,5 L19,5 L19,19 L5,19 Z");
        };
        Activated += (_, _) => _host.SyncAndRedraw(); // 激活只同步尺寸，尺寸没变不重画，不闪
        SizeChanged += (_, _) => ScheduleRedraw();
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
        SetThreadExecutionState(0x80000000); // 释放防休眠
        SaveResume();
        _s.LastWindowLeft = Left; _s.LastWindowTop = Top;
        if (_s.RememberVolumeSpeed) _s.Volume = _mpv.GetDouble("volume", _s.Volume);
        _s.Save();
        _thumbGen++;
        _thumbMpv?.Dispose();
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
        if (!_mpv.LoadFile(item.Path))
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
        FitWindowToVideo(); // 画面框跟随视频比例，无多余黑边（设置可关）
        // FileLoaded 时 dwidth 可能还没就绪，延迟再适配两次，确保真正生效
        foreach (int ms in new[] { 350, 900 })
        {
            var t = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(ms) };
            t.Tick += (_, _) => { t.Stop(); FitWindowToVideo(); };
            t.Start();
        }
        StartThumbPregeneration(); // 后台预生成全片缩略图，悬停秒显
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
    private void RefreshUi()
    {
        if (!_mpv.IsAvailable || _currentIndex < 0) return;
        double pos = _mpv.GetDouble("time-pos");
        double dur = _mpv.GetDouble("duration");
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
        }
        if (_abA.HasValue || _abB.HasValue) DrawAbMarkers(dur);
        else if (AbCanvas.Children.Count > 0) AbCanvas.Children.Clear();
        if (_s.PreventSleep && !paused)
            SetThreadExecutionState(0x80000000 | 0x00000001 | 0x00000002); // 持续 + 系统 + 显示
        else
            SetThreadExecutionState(0x80000000); // 暂停/关闭开关时释放
        if (_refreshCount % 4 == 2 && _s.FitWindowToVideo && !_isSizing && !_fullscreen && !_borderless &&
            WindowState == WindowState.Normal && _host.ActualHeight > 0)
        {
            // 工具栏换行等布局变化后画面框比例偏了就再适配，黑边不残留
            double want = VideoAspect(); // 视频实际宽高比通用计算，任何比例（含不常见比例）都适配
            if (want > 0)
            {
                double have = _host.ActualWidth / _host.ActualHeight;
                if (Math.Abs(want - have) / want > 0.01) FitWindowToVideo(anchorTopLeft: true);
            }
        }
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

    private void Prompt(string text)
    {
        if (_s.KeyboardPrompt) _mpv.ShowOsd(L.Prompt(text));
    }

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
            return;
        }
        if (_mpv.GetBool("eof-reached")) // 播完停在结尾时按播放从头播
        {
            _mpv.SeekAbsolute(0);
            _mpv.SetBool("pause", false);
        }
        else _mpv.SetBool("pause", !_mpv.GetBool("pause"));
        RefreshUi();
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

    private void OnSpeedPanel(object sender, RoutedEventArgs e)
    {
        var popup = new Popup { PlacementTarget = BtnSpeed, Placement = PlacementMode.Top, StaysOpen = false, AllowsTransparency = true };
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(104) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(104) });
        grid.Children.Add(SpeedColumn("常规倍速", new[] { 0.5, 1.0, 1.25, 1.5, 2.0 }, _s.RegularSpeed,
            v => { _s.RegularSpeed = v; _mpv.SetDouble("speed", v); BtnSpeed.Content = $"{v:0.00}×"; _s.Save(); popup.IsOpen = false; }, 0));
        grid.Children.Add(SpeedColumn("长按倍速", new[] { 1.5, 2.0, 2.5, 3.0, 4.0 }, _s.LongPressSpeed,
            v => { _s.LongPressSpeed = v; _s.Save(); popup.IsOpen = false; }, 1));
        popup.Child = ThemedPopupBorder(grid);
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
            panel.Children.Add(btn);
        }
        // 自定义输入框与上面选项同宽居中对齐，数字在框内居中，两列一致
        var custom = new TextBox { Text = current.ToString("0.0"), Margin = new Thickness(0, 6, 0, 0),
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Center,
            TextAlignment = TextAlignment.Center };
        custom.KeyDown += (_, e) =>
        {
            if (e.Key == Key.Enter && double.TryParse(custom.Text, out double v) && v > 0)
                pick(Math.Clamp(v, 0.1, 16));
        };
        panel.Children.Add(custom);
        Grid.SetColumn(panel, col);
        return panel;
    }

    private void OnVolumePanel(object sender, RoutedEventArgs e)
    {
        var popup = new Popup { PlacementTarget = BtnVolume, Placement = PlacementMode.Top, StaysOpen = false, AllowsTransparency = true };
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
            Content = speaker, Margin = new Thickness(0, 4, 0, 0), Padding = new Thickness(6, 4, 6, 4),
            MinHeight = 24, HorizontalAlignment = HorizontalAlignment.Center,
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
        popup.Child = ThemedPopupBorder(panel);
        popup.IsOpen = true;
    }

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
        TxtVolume.Text = ((int)value).ToString();
        PathVolumeIcon.Data = FrozenGeometry(VolumeIconData(value));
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
    }
    private void OnProgressChanged(object sender, RoutedPropertyChangedEventArgs<double> e) { }
    private void OnProgressHover(object sender, MouseEventArgs e)
    {
        double dur = _mpv.GetDouble("duration");
        if (dur <= 0 || Progress.ActualWidth <= 0 || _currentIndex < 0) return;
        double x = e.GetPosition(Progress).X;
        double ratio = Math.Clamp(x / Progress.ActualWidth, 0, 1);
        double time = dur * ratio;
        string ab = _abA.HasValue && _abB.HasValue
            ? $"  AB {FormatTime(_abA.Value)}-{FormatTime(_abB.Value)}" : "";
        ThumbTime.Text = FormatTime(time) + ab;
        // 鼠标尖 x 即缩略图中心点（四角对角线交点）所在的垂直线
        _thumbCenterX = Math.Clamp(x, 0, Progress.ActualWidth);
        if (!ThumbPopup.IsOpen) ThumbPopup.IsOpen = true;
        PositionThumbPreview();

        int bucket = Math.Clamp((int)(ratio * ThumbBuckets), 0, ThumbBuckets - 1);
        _thumbHoverBucket = bucket;
        lock (_thumbLock)
        {
            if (_thumbCache.TryGetValue(bucket, out var cached))
            {
                ThumbImage.Source = cached.PixelWidth > 0 ? cached : null;
                PositionThumbPreview(); // 图高可能变化，底边仍固定在进度条上方同一行
                return;
            }
        }
        // 磁盘缓存命中直接秒显；未命中优先插队生成（无防抖）
        string file = _playlist[_currentIndex].Path;
        var disk = LoadThumbFromDisk(file, bucket);
        if (disk != null)
        {
            lock (_thumbLock) _thumbCache[bucket] = disk;
            ThumbImage.Source = disk;
            PositionThumbPreview();
            return;
        }
        _thumbPriority = bucket;
        StartThumbPregeneration();
    }

    // 缩略图中心点与鼠标尖同一垂直线：预览框宽固定 170，图居中，
    // 故框左 = 鼠标尖 x - 85，中心点正对鼠标尖；仅在进度条两端
    // 为不出窗口而钳制。垂直固定：框底边恒在进度条上方 6px 同一行，
    // 图高变化时按实测高度重算，底边不漂移。
    private void PositionThumbPreview()
    {
        if (!ThumbPopup.IsOpen || Progress.ActualWidth <= 0) return;
        ThumbPreview.Measure(new Size(ThumbPreviewWidth, double.PositiveInfinity));
        double height = ThumbPreview.DesiredSize.Height;
        double left = Math.Clamp(_thumbCenterX - ThumbPreviewWidth / 2, 0,
            Math.Max(0, Progress.ActualWidth - ThumbPreviewWidth));
        ThumbPopup.HorizontalOffset = left;
        ThumbPopup.VerticalOffset = -height - 6;
    }

    private void OnProgressLeave(object sender, MouseEventArgs e)
    {
        _thumbRequestId++;
        _thumbHoverBucket = -1;
        ThumbPopup.IsOpen = false;
    }

    private static string ThumbDiskDir(string file)
    {
        var fi = new FileInfo(file);
        string key = file + "|" + (fi.Exists ? fi.LastWriteTimeUtc.Ticks + "|" + fi.Length : "0");
        byte[] hash = System.Security.Cryptography.SHA256.HashData(
            System.Text.Encoding.UTF8.GetBytes(key));
        string name = Convert.ToHexString(hash)[..16];
        return Path.Combine(Environment.GetFolderPath(
            Environment.SpecialFolder.LocalApplicationData), "TMPV", "thumbs", name);
    }

    private BitmapImage? LoadThumbFromDisk(string file, int bucket)
    {
        string shot = Path.Combine(ThumbDiskDir(file), bucket + ".jpg");
        if (!File.Exists(shot) || new FileInfo(shot).Length == 0) return null;
        try
        {
            var bmp = new BitmapImage();
            bmp.BeginInit();
            bmp.CacheOption = BitmapCacheOption.OnLoad;
            bmp.DecodePixelWidth = 320;
            bmp.UriSource = new Uri(shot);
            bmp.EndInit();
            bmp.Freeze();
            return bmp;
        }
        catch { return null; }
    }

    // 后台预生成全片缩略图：独立实例、关键帧 seek、小图低质量、限速，
    // 悬停档优先；播放丢帧增多时暂停让路，流畅第一。
    private void StartThumbPregeneration()
    {
        if (_currentIndex < 0) return;
        string file = _playlist[_currentIndex].Path;
        double dur = _mpv.GetDouble("duration");
        if (dur <= 0) return;
        int gen = _thumbGen;
        lock (_thumbLock)
        {
            if (_thumbWorkerRunning) return;
            _thumbWorkerRunning = true;
        }
        var thread = new Thread(() =>
        {
            Thread.CurrentThread.Priority = ThreadPriority.BelowNormal;
            try
            {
                double lastDropped = 0;
                while (gen == _thumbGen)
                {
                    int bucket = -1;
                    lock (_thumbLock)
                    {
                        if (_thumbPriority >= 0 && !_thumbCache.ContainsKey(_thumbPriority))
                            bucket = _thumbPriority;
                        else
                            for (int i = 0; i < ThumbBuckets; i++)
                                if (!_thumbCache.ContainsKey(i)) { bucket = i; break; }
                    }
                    if (bucket < 0) break; // 全片已生成完
                    double dropped = _mpv.GetDouble("frame-drop-count");
                    if (dropped - lastDropped > 5) Thread.Sleep(1000); // 播放卡顿先让路
                    lastDropped = dropped;
                    var img = LoadThumbFromDisk(file, bucket)
                        ?? CaptureThumb(file, dur * (bucket + 0.5) / ThumbBuckets, bucket);
                    if (img != null)
                    {
                        lock (_thumbLock) _thumbCache[bucket] = img;
                        if (bucket == _thumbHoverBucket)
                            Dispatcher.BeginInvoke(() =>
                            {
                                if (ThumbPopup.IsOpen && bucket == _thumbHoverBucket)
                                {
                                    ThumbImage.Source = img; // img 已 Freeze，可跨线程
                                    PositionThumbPreview(); // 图高变化后底边仍固定同一行
                                }
                            });
                    }
                    else
                    {
                        // 生成失败标记占位避免死循环重试（悬停时只显示时间）
                        var empty = new BitmapImage(); empty.Freeze(); // 后台创建必须冻结，否则 UI 赋值跨线程报错
                        lock (_thumbLock) _thumbCache[bucket] = empty;
                    }
                    if (_thumbPriority == bucket) _thumbPriority = -1;
                    Thread.Sleep(30); // 限速，不抢播放
                }
            }
            catch { /* 预生成失败不影响播放 */ }
            finally
            {
                lock (_thumbLock) _thumbWorkerRunning = false;
                if (gen != _thumbGen) Dispatcher.BeginInvoke(StartThumbPregeneration); // 换视频后接续预生成
            }
        }) { IsBackground = true, Name = "tmpv-thumbs" };
        thread.Start();
    }

    // 后台线程：独立 libmpv 实例 seek 到关键帧截图并存磁盘缓存，主播放实例完全不碰
    private BitmapImage? CaptureThumb(string file, double time, int bucket)
    {
        _thumbMpv ??= new MpvPlayer();
        if (!_thumbMpv.IsAvailable)
        {
            _thumbMpv.InitializeHeadless();
            if (!_thumbMpv.IsAvailable) return null;
        }
        if (_thumbFile != file)
        {
            _thumbMpv.LoadFile(file);
            _thumbFile = file;
            for (int i = 0; i < 100 && _thumbMpv.GetDouble("duration") <= 0; i++) Thread.Sleep(20);
            if (_thumbMpv.GetDouble("duration") <= 0) return null;
        }
        _thumbMpv.Command("seek", time.ToString(System.Globalization.CultureInfo.InvariantCulture), "absolute+keyframes");
        for (int i = 0; i < 150 && _thumbMpv.GetBool("seeking"); i++) Thread.Sleep(10);
        Thread.Sleep(30); // 等帧就绪
        string dir = ThumbDiskDir(file);
        Directory.CreateDirectory(dir);
        string shot = Path.Combine(dir, bucket + ".jpg");
        if (File.Exists(shot)) File.Delete(shot);
        _thumbMpv.ScreenshotToFile(shot);
        for (int i = 0; i < 150 && !(File.Exists(shot) && new FileInfo(shot).Length > 0); i++) Thread.Sleep(10);
        return LoadThumbFromDisk(file, bucket);
    }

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

    /// <summary>分辨率·解码自动换行：左信息块（止于播放列表隐形分界，不画线）够宽时
    /// 与文件名同一行；放不下换到文件名下第二行。右侧图标块固定完整显示，文件名省略号配合。</summary>
    private void UpdateTopBarLayout()
    {
        if (TopBar.ActualWidth <= 0) return;
        double rightW = _playlistVisible ? 230 : 240; // 右图标块预留，关闭等图标永不被挤出
        double available = TopBar.ActualWidth - rightW - 24; // 左块左右边距
        TxtTitle.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        TxtResolution.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
        double need = 90 + TxtTitle.DesiredSize.Width + 10 + TxtResolution.DesiredSize.Width; // 菜单+TMPV 约90
        bool sameLine = string.IsNullOrEmpty(TxtResolution.Text) || need <= available;
        Grid.SetRow(TxtResolution, sameLine ? 0 : 1);
        Grid.SetColumn(TxtResolution, sameLine ? 2 : 1);
        TxtResolution.Margin = sameLine ? new Thickness(10, 0, 0, 0) : new Thickness(0);
        TxtResolution.FontSize = sameLine ? 12 : 11;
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

    internal void ApplyTheme()
    {
        bool dark = ThemeHelper.IsDark(_s);
        var res = Application.Current.Resources;
        byte frameA = (byte)Math.Round(Math.Clamp(_s.FrameOpacity, 0.2, 1.0) * 255); // 边框透明度，视频不受影响
        SolidColorBrush Frame(Color c) => FrozenBrush(Color.FromArgb(frameA, c.R, c.G, c.B)); // 透明度变化新建冻结刷子替换，绝不改已冻结对象
        // 白天主题：苹果官网式白色+白灰（白面板、#F5F5F7 灰底、灰边框、黑字）；夜晚全黑白字不变
        res["BgBrush"] = Frame(dark ? Color.FromRgb(0x10, 0x11, 0x16) : Color.FromRgb(0xF5, 0xF5, 0xF7));
        res["PanelBrush"] = Frame(dark ? Color.FromRgb(0x17, 0x18, 0x1D) : Colors.White);
        res["VideoBgBrush"] = FrozenBrush(dark ? Colors.Black : Color.FromRgb(0xED, 0xED, 0xEF));
        res["TextBrush"] = FrozenBrush(dark ? Color.FromRgb(0xE8, 0xE8, 0xEA) : Color.FromRgb(0x1D, 0x1D, 0x1F));
        res["MutedBrush"] = FrozenBrush(dark ? Color.FromRgb(0x9A, 0x9B, 0xA1) : Color.FromRgb(0x6E, 0x6E, 0x73));
        res["BorderBrush"] = Frame(dark ? Color.FromRgb(0x26, 0x27, 0x2C) : Color.FromRgb(0xD2, 0xD2, 0xD7));
        res["PanelBrush2"] = Frame(dark ? Color.FromRgb(0x1E, 0x1F, 0x24) : Color.FromRgb(0xF5, 0xF5, 0xF7));
        res["HoverBrush"] = Frame(dark ? Color.FromRgb(0x2A, 0x2B, 0x31) : Color.FromRgb(0xE8, 0xE8, 0xED));
        ThemeIcon.Data = FrozenGeometry(dark
            ? "M12,5 A7,7 0 1 0 12,19 A7,7 0 1 0 12,5 M12,2 L12,4 M12,20 L12,22 M2,12 L4,12 M20,12 L22,12 M4.5,4.5 L6,6 M18,18 L19.5,19.5 M19.5,4.5 L18,6 M6,18 L4.5,19.5"
            : "M20,14 A8,8 0 1 1 10,4 A6.5,6.5 0 0 0 20,14 Z");
        try { res["AccentBrush"] = FrozenBrush((Color)ColorConverter.ConvertFromString(_s.AccentColor)); }
        catch { res["AccentBrush"] = FrozenBrush(Color.FromRgb(0x3B, 0x82, 0xF6)); } // 无效时也用新建冻结默认蓝，不留未冻结旧刷子
        _host.SetColors(((SolidColorBrush)res["VideoBgBrush"]).Color,
            ((SolidColorBrush)res["TextBrush"]).Color,
            ((SolidColorBrush)res["MutedBrush"]).Color,
            ((SolidColorBrush)res["AccentBrush"]).Color);
        bool rounded = _s.UiStyle != "Win10方角";
        res["CornerRadius"] = new CornerRadius(rounded ? 7 : 0);
        res["TrackRadius"] = new CornerRadius(rounded ? 4 : 0);
        res["ToggleRadius"] = new CornerRadius(rounded ? 11 : 0);
        var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
        if (chrome != null) chrome.CornerRadius = new CornerRadius(rounded ? 8 : 0);
        ThemeHelper.ApplyToAllWindows(); // 所有窗口标题栏/边框/圆角跟主题
        if (!string.IsNullOrEmpty(_s.BackgroundImage) && File.Exists(_s.BackgroundImage))
        {
            try
            {
                var img = new BitmapImage(new Uri(_s.BackgroundImage)); img.Freeze();
                var ib = new ImageBrush(img) { Stretch = Stretch.UniformToFill }; ib.Freeze();
                RootGrid.Background = ib;
                var panel = ((SolidColorBrush)res["PanelBrush"]).Color;
                res["PanelBrush"] = FrozenBrush(Color.FromArgb((byte)(0xD9 * frameA / 255), panel.R, panel.G, panel.B));
            }
            catch { RootGrid.Background = null; }
        }
        else RootGrid.SetResourceReference(Grid.BackgroundProperty, "BgBrush");
    }

    private void OnSettings(object sender, RoutedEventArgs e)
    {
        var win = new SettingsWindow(this) { Owner = this };
        win.ShowDialog();
        ApplyTheme();
        foreach (Window w in Application.Current.Windows)
            if (w is MainWindow mw) mw.ApplyLanguage();
        UpdatePlayModeIcon();
        UpdateTooltips();
        ApplyLanguage();
        BtnSpeed.Content = $"{_s.RegularSpeed:0.00}×";
        if (_mpvReady)
        {
            _mpv.SetDouble("speed", _s.RegularSpeed);
            _mpv.SetString("sub-auto", _s.SameNameSubtitle ? "exact" : "no");
            _mpv.SetString("audio-device", _s.AudioDevice);
        }
        if (!_s.FitWindowToVideo) { MinWidth = 720; MinHeight = 450; }
        FitWindowToVideo();
    }

    private void OnPlaylistToggle(object sender, RoutedEventArgs e)
    {
        // 稳定第一：切换播放列表时窗口宽度同步增减列表宽，视频画面尺寸不变；
        // 否则画面比例被打乱，周期比例适配会连环收缩窗口到极窄。切换后短暂禁止适配。
        _suppressFitUntil = DateTime.Now.AddSeconds(2);
        bool show = !_playlistVisible;
        if (!_fullscreen && !_borderless && WindowState == WindowState.Normal)
        {
            var work = SystemParameters.WorkArea;
            double minW = show ? 560 : 360;
            double newW = Math.Clamp(Width + (show ? 231 : -231), minW, Math.Max(minW, work.Width));
            MinWidth = minW; // 最小尺寸保护：列表显示时窗口不许窄到挤压视频列
            Width = newW;
            Left = Math.Clamp(Left, work.Left, Math.Max(work.Left, work.Right - newW));
        }
        _playlistVisible = show;
        ApplyPlaylistVisibility();
        ScheduleRedraw();
        // 抑制期后按视频比例再适配一次：钳制/换行造成的偏差不残留黑边
        var fitTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2.1) };
        fitTimer.Tick += (_, _) => { fitTimer.Stop(); FitWindowToVideo(); };
        fitTimer.Start();
    }
    private void ApplyPlaylistVisibility()
    {
        PlaylistPanel.Visibility = _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
        PlaylistColumn.Width = _playlistVisible ? new GridLength(230) : new GridLength(0);
        // 竖分界线随播放列表一起显隐，隐藏列表时不留一条孤线
        PlaylistDivider.Visibility = _playlistVisible ? Visibility.Visible : Visibility.Collapsed;
        DividerColumn.Width = _playlistVisible ? new GridLength(1) : new GridLength(0);
        // 顶栏右图标块与播放列表同宽对齐；列表隐藏时自适应，图标永远完整显示
        TopRightColumn.Width = _playlistVisible ? new GridLength(230) : GridLength.Auto;
    }

    // 底栏：宽时左组靠左、右组靠右（右端对齐播放列表分界线）同一行；
    // 窄时全部按钮按顺序流式排布，第一排放满再放第二排，不留空缺、对齐整齐
    private List<UIElement>? _toolbarRightItems;
    private bool _toolbarWrapMode;
    private void OnBottomBarSizeChanged(object sender, SizeChangedEventArgs e)
    {
        _toolbarRightItems ??= ToolbarRight.Children.Cast<UIElement>().ToList();
        double available = e.NewSize.Width - 24; // 底栏左右内边距
        double total = 0;
        foreach (UIElement item in ToolbarLeft.Children.Cast<UIElement>()
                     .Concat(_toolbarWrapMode ? Enumerable.Empty<UIElement>() : _toolbarRightItems))
        {
            item.Measure(new Size(double.PositiveInfinity, double.PositiveInfinity));
            total += item.DesiredSize.Width;
        }
        bool wrap = total > available;
        if (wrap) ToolbarLeft.Width = available; // 给 WrapPanel 定宽才会排满换行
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
        if (WindowState == WindowState.Minimized) return;
        _host.SyncAndRedraw();
        Dispatcher.BeginInvoke(DispatcherPriority.Render, () =>
        {
            if (WindowState != WindowState.Minimized) _host.SyncAndRedraw();
        });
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
        double dw = _mpv.GetDouble("dwidth"), dh = _mpv.GetDouble("dheight");
        if (dw <= 0 || dh <= 0)
        {
            dw = _mpv.GetDouble("video-params/w"); dh = _mpv.GetDouble("video-params/h");
        }
        if (dw <= 0 || dh <= 0) return 0;
        if (_rotate is 90 or 270) (dw, dh) = (dh, dw);
        return dw / dh;
    }

    /// <summary>
    /// 单边/四角拖动实时等比例约束（WM_SIZING）：拖动中同步另一边，
    /// 黑边在拖动当下就消除，不等松手后的周期适配（那就是“跟不上、反应慢”）。
    /// 以用户拖动为主：用户缩小，另一边只许跟着缩小或不动，绝不为消黑边反放大；
    /// 用户放大，另一边同步放大，但不超出工作区（超出就把拖动边收回）。
    /// 画面比例跟随关闭、全屏、无边框、最大化、无视频时不约束。
    /// </summary>
    private bool ConstrainSizing(IntPtr hwnd, int edge, IntPtr lParam)
    {
        if (!_s.FitWindowToVideo || _fullscreen || _borderless ||
            WindowState != WindowState.Normal || _currentIndex < 0 || _host.ShowEmpty) return false;
        double aspect = VideoAspect();
        if (aspect <= 0 || _host.ActualWidth <= 0 || _host.ActualHeight <= 0) return false;
        var r = Marshal.PtrToStructure<RectNative>(lParam);
        if (!_hasSizingStart)
        {
            // 没收到 WM_ENTERSIZEMOVE 时，当前窗口矩形就是拖动前尺寸
            if (GetWindowRectMain(hwnd, out var cur)) { _sizingStart = cur; _hasSizingStart = true; }
            else { _sizingStart = r; _hasSizingStart = true; }
        }
        var dpi = VisualTreeHelper.GetDpi(this);
        double sx = dpi.DpiScaleX, sy = dpi.DpiScaleY;
        // 非视频占位（顶栏+底栏+播放列表等）：拖动中布局换行会变，每条消息取当前值实时修正
        double chromeW = Math.Max(0, ActualWidth - _host.ActualWidth) * sx;
        double chromeH = Math.Max(0, ActualHeight - _host.ActualHeight) * sy;
        double minW = Math.Max(200 * sx, MinWidth * sx);
        double minH = Math.Max(150 * sy, MinHeight * sy);
        // 等比例下的有效最小尺寸：另一边也不能低于最小值，拖动边到此为止不再缩
        minW = Math.Max(minW, chromeW + Math.Max(50, minH - chromeH) * aspect);
        minH = Math.Max(minH, chromeH + Math.Max(50, minW - chromeW) / aspect);
        double startW = _sizingStart.Right - _sizingStart.Left;
        double startH = _sizingStart.Bottom - _sizingStart.Top;
        // 工作区上限（物理像素）：放大不许超出，超出把拖动边收回保持比例
        double maxW = double.MaxValue, maxH = double.MaxValue;
        IntPtr monitor = MonitorFromWindow(hwnd, 2); // MONITOR_DEFAULTTONEAREST
        var info = new MonitorInfo { Size = Marshal.SizeOf<MonitorInfo>() };
        if (monitor != IntPtr.Zero && GetMonitorInfo(monitor, ref info))
        {
            maxW = info.Work.Right - info.Work.Left;
            maxH = info.Work.Bottom - info.Work.Top;
        }
        bool left = edge is 1 or 4 or 7, right = edge is 2 or 5 or 8;
        bool top = edge is 3 or 4 or 5, bottom = edge is 6 or 7 or 8;
        double w = r.Right - r.Left, h = r.Bottom - r.Top;
        if (left || right)
        {
            // 横向拖动（含四角）：宽以用户拖动为准，高同步
            w = Math.Clamp(w, minW, maxW);
            h = chromeH + Math.Max(50, w - chromeW) / aspect;
            if (top || bottom)
            {
                // 四角：高也不能超过用户拖到的高，取放得下的那个（只缩不涨）
                double userH = Math.Clamp(r.Bottom - r.Top, minH, maxH);
                if (h > userH) { h = userH; w = chromeW + Math.Max(50, h - chromeH) * aspect; }
            }
            else if (w < startW)
            {
                // 单边缩小：高只许跟着缩，绝不为消黑边把窗口再放大
                h = Math.Min(h, Math.Max(minH, startH));
            }
            else if (h > maxH)
            {
                h = maxH; w = chromeW + Math.Max(50, h - chromeH) * aspect;
            }
        }
        else if (top || bottom)
        {
            // 纵向单边拖动：高以用户拖动为准，宽同步
            h = Math.Clamp(h, minH, maxH);
            w = chromeW + Math.Max(50, h - chromeH) * aspect;
            if (h < startH)
                w = Math.Min(w, Math.Max(minW, startW)); // 缩小绝不反放大宽
            else if (w > maxW)
            {
                w = maxW; h = chromeH + Math.Max(50, w - chromeW) / aspect;
            }
        }
        else return false;
        int iw = (int)Math.Round(w), ih = (int)Math.Round(h);
        // 锚定未拖动的那条边：拖左锚右、拖上锚下、单边横拖锚顶、单边纵拖锚左，窗口不跳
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
            if (GetWindowRectMain(hwnd, out var cur)) { _sizingStart = cur; _hasSizingStart = true; }
            return IntPtr.Zero;
        }
        if (msg == 0x0232) // WM_EXITSIZEMOVE：松手后只做一次只缩不涨的残差修正（工具栏换行等）
        {
            _isSizing = false; _hasSizingStart = false;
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

    // 全屏：铺满整个显示器（含任务栏区域）并置于所有窗口最上层
    private void EnterFullScreenCore(bool borderless)
    {
        _prevState = WindowState;
        _prevBounds = new Rect(Left, Top, Width, Height);
        _prevTopmost = Topmost;
        TopBar.Visibility = Visibility.Collapsed;
        PlaylistPanel.Visibility = Visibility.Collapsed;
        PlaylistColumn.Width = new GridLength(0);
        PlaylistDivider.Visibility = Visibility.Collapsed;
        DividerColumn.Width = new GridLength(0);
        // 全屏/无边框都隐藏底部工具栏和进度条，只显示视频；
        // 全屏时鼠标移到最底部临时显示，移开自动隐藏
        BottomBar.Visibility = Visibility.Collapsed;
        _fsBarTimer?.Stop();
        var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
        if (chrome != null) chrome.ResizeBorderThickness = new Thickness(0);
        ResizeMode = ResizeMode.NoResize;
        MinWidth = 0; MinHeight = 0;
        WindowState = WindowState.Normal; // 先退出最大化，才能铺满含任务栏的整屏
        Rect bounds = CurrentMonitorBounds();
        Left = bounds.Left; Top = bounds.Top; Width = bounds.Width; Height = bounds.Height;
        Topmost = true;
        Activate();
        ScheduleRedraw();
    }

    private DispatcherTimer? _fsBarTimer;
    private void ShowFullscreenBar()
    {
        if (!_fullscreen) return;
        BottomBar.Visibility = Visibility.Visible;
        _fsBarTimer?.Stop();
        _fsBarTimer = new DispatcherTimer { Interval = TimeSpan.FromSeconds(2.5) };
        _fsBarTimer.Tick += (_, _) =>
        {
            _fsBarTimer.Stop();
            if (_fullscreen && !BottomBar.IsMouseOver)
                BottomBar.Visibility = Visibility.Collapsed;
        };
        _fsBarTimer.Start();
    }

    private void ExitFullScreenCore()
    {
        _fsBarTimer?.Stop();
        TopBar.Visibility = Visibility.Visible;
        BottomBar.Visibility = Visibility.Visible;
        ApplyPlaylistVisibility();
        Topmost = _prevTopmost;
        ResizeMode = ResizeMode.CanResize;
        var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
        if (chrome != null) chrome.ResizeBorderThickness = new Thickness(6);
        Left = _prevBounds.Left; Top = _prevBounds.Top;
        Width = _prevBounds.Width; Height = _prevBounds.Height;
        WindowState = _prevState;
        ScheduleRedraw(); // 退出全屏/无边框后同步子窗尺寸重绘，消除黑条/重复画面
    }

    private void OnFullscreen(object sender, RoutedEventArgs e) => ToggleFullscreen();
    private bool ToggleDebounced()
    {
        if ((DateTime.Now - _lastToggleAt).TotalMilliseconds < 600) return true;
        _lastToggleAt = DateTime.Now;
        return false;
    }
    private void ToggleFullscreen()
    {
        if (ToggleDebounced()) return;
        if (_borderless) { ExitBorderless(force: true); return; }
        _fullscreen = !_fullscreen;
        if (_fullscreen) EnterFullScreenCore(borderless: false); // 只剩视频+底部播放栏
        else ExitFullScreenCore();
    }

    // 无边框（中键单击）：不是全屏。窗口不放大不缩小画面——外框收缩到当前视频画面
    // 所在矩形，只去掉标题栏/工具栏/播放列表等所有框框，画面大小位置完全不变。
    private Rect _borderlessPrevBounds;
    private WindowState _borderlessPrevState;
    private bool _borderlessPrevTopmost;
    [DllImport("user32.dll")]
    private static extern IntPtr SendMessageW(IntPtr hwnd, int msg, IntPtr w, IntPtr l);
    private void FreezeRedraw(bool freeze)
    {
        IntPtr hwnd = new WindowInteropHelper(this).Handle;
        if (hwnd != IntPtr.Zero)
            SendMessageW(hwnd, 0x000B, freeze ? IntPtr.Zero : new IntPtr(1), IntPtr.Zero); // WM_SETREDRAW
    }
    private void EnterBorderless()
    {
        if (_borderless || ToggleDebounced()) return;
        if (_fullscreen) { _fullscreen = false; ExitFullScreenCore(); }
        _borderlessPrevState = WindowState;
        _borderlessPrevBounds = WindowState == WindowState.Maximized
            ? RestoreBounds : new Rect(Left, Top, Width, Height);
        _borderlessPrevTopmost = Topmost;
        // 当前视频画面在屏幕上的矩形（DIP，最大化时也准确）
        var dpi = VisualTreeHelper.GetDpi(this);
        var screenPt = _host.PointToScreen(new Point(0, 0));
        double picLeft = screenPt.X / dpi.DpiScaleX, picTop = screenPt.Y / dpi.DpiScaleY;
        double picW = Math.Max(50, _host.ActualWidth), picH = Math.Max(50, _host.ActualHeight);
        // 画面框内若有黑边（比例偏差），外框只收缩到实际画面矩形，竖视频不带黑边进无边框
        double dw = _mpv.GetDouble("dwidth"), dh = _mpv.GetDouble("dheight");
        if (dw > 0 && dh > 0)
        {
            if (_rotate is 90 or 270) (dw, dh) = (dh, dw);
            double aspect = dw / dh;
            if (picW / picH > aspect) { double w = picH * aspect; picLeft += (picW - w) / 2; picW = w; }
            else { double h = picW / aspect; picTop += (picH - h) / 2; picH = h; }
        }
        _borderless = true;
        FreezeRedraw(true); // 批量隐藏各栏+改外框一次呈现，画面不闪
        TopBar.Visibility = Visibility.Collapsed;
        BottomBar.Visibility = Visibility.Collapsed;
        PlaylistPanel.Visibility = Visibility.Collapsed;
        PlaylistColumn.Width = new GridLength(0);
        PlaylistDivider.Visibility = Visibility.Collapsed;
        DividerColumn.Width = new GridLength(0);
        var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
        if (chrome != null) chrome.ResizeBorderThickness = new Thickness(0);
        ResizeMode = ResizeMode.NoResize;
        MinWidth = 0; MinHeight = 0; // 最小宽 560 会把竖视频外框顶宽出黑边，必须清零
        WindowState = WindowState.Normal;
        Left = picLeft; Top = picTop; Width = picW; Height = picH; // 画面矩形原样保留
        FreezeRedraw(false);
        ScheduleRedraw();
    }
    private void ExitBorderless(bool force = false)
    {
        if (!_borderless || (!force && ToggleDebounced())) return;
        _borderless = false;
        FreezeRedraw(true);
        TopBar.Visibility = Visibility.Visible;
        BottomBar.Visibility = Visibility.Visible;
        ApplyPlaylistVisibility();
        Topmost = _borderlessPrevTopmost;
        ResizeMode = ResizeMode.CanResize;
        var chrome = System.Windows.Shell.WindowChrome.GetWindowChrome(this);
        if (chrome != null) chrome.ResizeBorderThickness = new Thickness(6);
        Left = _borderlessPrevBounds.Left; Top = _borderlessPrevBounds.Top;
        Width = _borderlessPrevBounds.Width; Height = _borderlessPrevBounds.Height;
        WindowState = _borderlessPrevState;
        FreezeRedraw(false);
        _suppressFitUntil = DateTime.MinValue;
        ScheduleRedraw();
        Dispatcher.BeginInvoke(DispatcherPriority.Render, () => FitWindowToVideo()); // 恢复后比例适配，反复切换不残留黑边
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

    // ---------- 媒体详情 / Tab 叠加 ----------
    // 简洁显示：该是哪一个就显示哪一个，不把 mpv 的整串候选/描述全显示出来
    private string ContainerName(string path)
    {
        string ext = Path.GetExtension(path).TrimStart('.').ToUpperInvariant();
        if (ext.Length > 0) return ext;
        string fmt = _mpv.GetString("file-format") ?? "";
        string first = fmt.Split(',')[0].Trim().ToUpperInvariant();
        return first.Length > 0 ? first : "—";
    }
    private static string CodecName(string? codec) => (codec ?? "").Trim().ToLowerInvariant() switch
    {
        "h264" or "avc" => "H.264",
        "hevc" or "h265" => "H.265",
        "av1" => "AV1",
        "vp9" => "VP9",
        "vp8" => "VP8",
        "mpeg4" => "MPEG-4",
        "mpeg2video" => "MPEG-2",
        "aac" => "AAC",
        "mp3" => "MP3",
        "ac3" => "AC3",
        "eac3" => "E-AC3",
        "dts" => "DTS",
        "flac" => "FLAC",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        "pcm_s16le" or "pcm_s24le" or "pcm_s32le" => "PCM",
        "" => "—",
        var c => c.ToUpperInvariant(),
    };
    private string TrackCodec(string type)
    {
        var json = _mpv.GetJson("track-list");
        if (json != null)
            foreach (var t in json.Value.EnumerateArray())
                if (t.TryGetProperty("type", out var tp) && tp.GetString() == type &&
                    t.TryGetProperty("selected", out var sel) && sel.GetBoolean() &&
                    t.TryGetProperty("codec", out var c))
                    return CodecName(c.GetString());
        // 兜底：video-codec/audio-codec 是长描述，只取第一个词映射
        string desc = _mpv.GetString(type == "video" ? "video-codec" : "audio-codec") ?? "";
        return CodecName(desc.Split(' ', '/')[0]);
    }
    private string PixelFormatName()
    {
        // video-params/pixelformat 在硬解时是 d3d11 等表面格式，不是实际像素格式
        string vf = _mpv.GetString("video-format") ?? "";
        if (vf.Length > 0) return vf;
        string pf = _mpv.GetString("video-params/pixelformat") ?? "";
        if (pf is "d3d11" or "dxva2" or "vaapi" or "videotoolbox" or "cuda" or "vulkan")
        {
            string hw = _mpv.GetString("video-params/hw-pixelformat") ?? "";
            if (hw.Length > 0) return hw;
        }
        return pf.Length > 0 ? pf : "—";
    }
    private string ColorName()
    {
        string prim = (_mpv.GetString("video-params/primaries") ?? "").ToLowerInvariant();
        string gamma = (_mpv.GetString("video-params/gamma") ?? "").ToLowerInvariant();
        string p = prim switch
        {
            "bt.709" => "BT.709",
            "bt.2020" => "BT.2020",
            _ when prim.StartsWith("bt.601") => "BT.601",
            "display-p3" => "Display P3",
            "" => "",
            _ => prim.ToUpperInvariant(),
        };
        string g = gamma switch
        {
            "pq" => "HDR10 (PQ)",
            "hlg" => "HLG",
            "" => "",
            _ => "SDR",
        };
        string r = string.Join(" / ", new[] { p, g }.Where(x => x.Length > 0));
        return r.Length > 0 ? r : "—";
    }
    private string AudioTrackName()
    {
        var tracks = Tracks("audio");
        var sel = tracks.FirstOrDefault(t => t.Selected);
        if (sel.Label == null) return tracks.Count > 0 ? tracks[0].Label : "—";
        return sel.Label;
    }
    internal string BuildMediaInfoText()
    {
        string path = _currentIndex >= 0 ? _playlist[_currentIndex].Path : "";
        var fi = File.Exists(path) ? new FileInfo(path) : null;
        string F(string name) => _mpv.GetString(name) is { Length: > 0 } v ? v : "—";
        double dur0 = _mpv.GetDouble("duration");
        double inBitrate = fi != null && dur0 > 0 ? fi.Length * 8.0 / dur0 : 0; // 输入=文件平均码率，固定
        double outBitrate = _mpv.GetDouble("video-bitrate"); // 实时值，数字原地变
        string Mbps(double b) => b > 0 ? $"{b / 1_000_000:0.0} Mbps" : "—";
        return string.Join("\n",
            $"{L.T("文件")}  {path}",
            $"{L.T("大小")}  {(fi != null ? $"{fi.Length / 1024.0 / 1024:0.0} MB" : "—")}    {L.T("容器")}  {ContainerName(path)}",
            $"{L.T("时长")}  {FormatTime(_mpv.GetDouble("duration"))}    {L.T("文件修改时间")}  {(fi != null ? fi.LastWriteTime.ToString("yyyy-MM-dd HH:mm") : "—")}",
            L.T("视频输入信息"),
            $"{L.T("分辨率")}  {(int)_mpv.GetDouble("video-params/w")}×{(int)_mpv.GetDouble("video-params/h")}    {L.T("视频编码")}  {TrackCodec("video")}",
            $"{L.T("像素格式")}  {PixelFormatName()}    {L.T("色彩/动态范围")}  {ColorName()}",
            $"{L.T("帧率")}  {_mpv.GetDouble("container-fps"):0.##} fps    {L.T("视频码率")}  {Mbps(inBitrate)}",
            L.T("视频输出信息"),
            $"{L.T("分辨率")}  {(int)_mpv.GetDouble("dwidth")}×{(int)_mpv.GetDouble("dheight")}    {L.T("视频编码")}  {TrackCodec("video")}",
            $"{L.T("像素格式")}  {PixelFormatName()}    {L.T("色彩/动态范围")}  {ColorName()}",
            $"{L.T("帧率")}  {_mpv.GetDouble("estimated-vf-fps"):0.0} fps    {L.T("视频码率")}  {Mbps(outBitrate)}",
            $"{L.T("解码器")}  {(F("hwdec-current") == "no" ? L.T("软解") : L.T("硬解") + " " + F("hwdec-current"))}    {L.T("丢帧")}  {(int)_mpv.GetDouble("frame-drop-count")}",
            L.T("音频与字幕"),
            $"{L.T("音频编码")}  {TrackCodec("audio")}    {L.T("音轨")}  {AudioTrackName()}",
            $"{L.T("字幕轨")}  {string.Join(" / ", Tracks("sub").Select(t => t.Label))}");
    }

    private void ToggleTabOverlay()
    {
        _tabOverlay = !_tabOverlay;
        if (_tabOverlay) _mpv.ShowOverlayText(BuildMediaInfoText());
        else _mpv.HideOverlay();
    }

    private List<(string Group, string Label, Func<string> Value)> MediaFields()
    {
        string path = _currentIndex >= 0 ? _playlist[_currentIndex].Path : "";
        string F(string name) => _mpv.GetString(name) is { Length: > 0 } v ? v : "—";
        string Mbps(double b) => b > 0 ? $"{b / 1_000_000:0.0} Mbps" : "—";
        string Res(string w, string h) =>
            _mpv.GetDouble(w) > 0 ? $"{(int)_mpv.GetDouble(w)}×{(int)_mpv.GetDouble(h)}" : "—";
        return new()
        {
            (L.T("文件"), L.T("文件"), () => path),
            (L.T("文件"), L.T("大小"), () => File.Exists(path) ? $"{new FileInfo(path).Length / 1024.0 / 1024:0.0} MB" : "—"),
            (L.T("文件"), L.T("容器"), () => ContainerName(path)),
            (L.T("文件"), L.T("时长"), () => FormatTime(_mpv.GetDouble("duration"))),
            (L.T("文件"), L.T("文件修改时间"), () => File.Exists(path) ? new FileInfo(path).LastWriteTime.ToString("yyyy-MM-dd HH:mm") : "—"),
            (L.T("视频输入信息"), L.T("分辨率"), () => Res("video-params/w", "video-params/h")),
            (L.T("视频输入信息"), L.T("视频编码"), () => TrackCodec("video")),
            (L.T("视频输入信息"), L.T("像素格式"), () => PixelFormatName()),
            (L.T("视频输入信息"), "色彩 / 动态范围", () => ColorName()),
            (L.T("视频输入信息"), L.T("帧率"), () => _mpv.GetDouble("container-fps") > 0 ? $"{_mpv.GetDouble("container-fps"):0.##} fps" : "—"),
            (L.T("视频输入信息"), L.T("视频码率"), () => File.Exists(path) && _mpv.GetDouble("duration") > 0
                ? Mbps(new FileInfo(path).Length * 8.0 / _mpv.GetDouble("duration")) : "—"),
            (L.T("视频输出信息"), L.T("分辨率"), () => Res("dwidth", "dheight")),
            (L.T("视频输出信息"), L.T("视频编码"), () => TrackCodec("video")),
            (L.T("视频输出信息"), L.T("像素格式"), () => PixelFormatName()),
            (L.T("视频输出信息"), "色彩 / 动态范围", () => ColorName()),
            (L.T("视频输出信息"), L.T("帧率"), () => _mpv.GetDouble("estimated-vf-fps") > 0 ? $"{_mpv.GetDouble("estimated-vf-fps"):0.0} fps" : "—"),
            (L.T("视频输出信息"), L.T("视频码率"), () => Mbps(_mpv.GetDouble("video-bitrate"))),
            (L.T("视频输出信息"), L.T("解码器"), () => F("hwdec-current") == "no" ? L.T("软解") : L.T("硬解") + " " + F("hwdec-current")),
            (L.T("视频输出信息"), L.T("丢帧"), () => ((int)_mpv.GetDouble("frame-drop-count")).ToString()),
            (L.T("音频与字幕"), L.T("音频编码"), () => TrackCodec("audio")),
            (L.T("音频与字幕"), L.T("音轨"), () => AudioTrackName()),
            (L.T("音频与字幕"), L.T("字幕轨"), () => string.Join(" / ", Tracks("sub").Select(t => t.Label)) is { Length: > 0 } a ? a : "—"),
        };
    }

    private void OnMediaDetails(object sender, RoutedEventArgs e)
    {
        var win = new Window
        {
            Title = L.T("媒体详情"), Width = 680, Height = 540, Owner = this,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
        };
        win.SetResourceReference(Window.BackgroundProperty, "PanelBrush");
        win.SetResourceReference(Window.ForegroundProperty, "TextBrush");
        ThemeHelper.HideWindowIcon(win); // 所有窗口不放图标
        // 两列并排：左标签 左值 右标签 右值，四列对齐
        var grid = new Grid { Margin = new Thickness(16) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(92) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(92) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var fields = MediaFields();
        var valueBlocks = new List<(TextBlock Block, Func<string> Value)>();
        int row = 0;
        string? lastGroup = null;
        void AddRow() => grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        for (int i = 0; i < fields.Count;)
        {
            var f = fields[i];
            if (f.Group != lastGroup)
            {
                lastGroup = f.Group;
                // 「文件」组第一行字段名也是「文件」，不再重复显示分组标题
                if (f.Group is "文件" or "File") continue;
                AddRow();
                var head = new TextBlock { Text = L.T(f.Group), FontWeight = FontWeights.Bold,
                    Margin = new Thickness(0, row == 0 ? 0 : 14, 0, 6) };
                head.SetResourceReference(TextBlock.ForegroundProperty, "AccentBrush");
                Grid.SetRow(head, row); Grid.SetColumnSpan(head, 4);
                grid.Children.Add(head);
                row++;
                continue;
            }
            AddRow();
            for (int col = 0; col < 2 && i < fields.Count && fields[i].Group == lastGroup; col++, i++)
            {
                var field = fields[i];
                var label = new TextBlock { Text = L.T(field.Label), Margin = new Thickness(0, 3, 8, 3) };
                label.SetResourceReference(TextBlock.ForegroundProperty, "MutedBrush");
                var value = new TextBlock { Text = field.Value(), Margin = new Thickness(0, 3, 16, 3),
                    TextTrimming = TextTrimming.CharacterEllipsis, ToolTip = field.Value() };
                Grid.SetRow(label, row); Grid.SetColumn(label, col * 2);
                Grid.SetRow(value, row); Grid.SetColumn(value, col * 2 + 1);
                if (field.Label is "文件" or "File") Grid.SetColumnSpan(value, 3);
                grid.Children.Add(label); grid.Children.Add(value);
                valueBlocks.Add((value, field.Value));
                if (field.Label is "文件" or "File") { i++; break; }
            }
            row++;
        }
        win.Content = new ScrollViewer { Content = grid, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        ThemeHelper.ApplyToWindow(win);
        var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(700) };
        timer.Tick += (_, _) =>
        {
            foreach (var (block, value) in valueBlocks) block.Text = value(); // 输出码率一个数字实时变
        };
        timer.Start();
        win.Closed += (_, _) => timer.Stop();
        win.ShowDialog();
    }

    // ---------- 右键菜单（级数不限） ----------
    private ContextMenu BuildVideoMenu()
    {
        var subtitle = new MenuItem { Header = L.T("字幕") };
        subtitle.Items.Add(Item("关闭字幕", () => _mpv.SetString("sid", "no")));
        foreach (var t in Tracks("sub"))
            subtitle.Items.Add(Item(t.Label, () => _mpv.SetString("sid", t.Id.ToString()), t.Selected));
        subtitle.Items.Add(Item("加载外挂字幕…", () =>
        {
            var dlg = new OpenFileDialog { Filter = L.T("字幕|*.srt;*.ass;*.ssa;*.vtt|所有文件|*.*") };
            if (dlg.ShowDialog() == true) _mpv.Command("sub-add", dlg.FileName, "select");
        }));

        var audio = new MenuItem { Header = L.T("音轨") };
        foreach (var t in Tracks("audio"))
            audio.Items.Add(Item(t.Label, () => _mpv.SetString("aid", t.Id.ToString()), t.Selected));

        var speed = Item("倍速", () => OnSpeedPanel(this, new RoutedEventArgs()),
            gesture: ShortcutText("倍速面板"));

        var mode = new MenuItem { Header = L.T("播放模式") };
        foreach (string m in PlayModes)
        {
            string captured = m;
            mode.Items.Add(Item(m, () => SetPlayMode(captured), _s.PlayMode == m,
                iconGeometry: PlayModeGeometry(m)));
        }

        var chapters = new MenuItem { Header = L.T("章节") };
        var chapterJson = _mpv.GetJson("chapter-list");
        if (chapterJson != null && chapterJson.Value.GetArrayLength() > 0)
        {
            int i = 0;
            foreach (var ch in chapterJson.Value.EnumerateArray())
            {
                int index = i++;
                string title = ch.TryGetProperty("title", out var t) ? t.GetString() ?? $"{L.T("章节")} {index + 1}" : $"{L.T("章节")} {index + 1}";
                chapters.Items.Add(Item(title, () => _mpv.SetString("chapter", index.ToString())));
            }
        }
        else chapters.Items.Add(new MenuItem { Header = L.T("（此文件无章节）"), IsEnabled = false });

        var aspect = new MenuItem { Header = L.T("画面比例与裁切") };
        foreach (var (label, value) in new[]
                 { ("原始比例", "-1"), ("16:9", "16:9"), ("4:3", "4:3"), ("21:9", "21:9") })
        {
            string captured = value;
            aspect.Items.Add(Item(label, () =>
            {
                _mpv.SetString("keepaspect", "yes");
                _mpv.SetString("video-aspect-override", captured);
                _mpv.SetDouble("panscan", 0);
            }));
        }
        aspect.Items.Add(Item("铺满裁切", () => _mpv.SetDouble("panscan", 1)));
        aspect.Items.Add(Item("拉伸铺满", () => { _mpv.SetString("video-aspect-override", "-1"); _mpv.SetString("keepaspect", "no"); }));

        var rotate = new MenuItem { Header = L.T("旋转画面") };
        rotate.Items.Add(Item("顺时针旋转 90°", () => SetRotate(_rotate + 90), gesture: ShortcutText("旋转画面")));
        rotate.Items.Add(Item("逆时针旋转 90°", () => SetRotate(_rotate - 90)));
        rotate.Items.Add(Item("旋转 180°", () => SetRotate(_rotate + 180)));
        rotate.Items.Add(Item("恢复正常", () => SetRotate(0)));

        var delay = new MenuItem { Header = L.T("字幕/音频延迟") };
        foreach (double d in new[] { -0.5, 0.0, 0.5 })
        {
            double captured = d;
            delay.Items.Add(Item($"{L.T("字幕延迟")} {d:+0.0;-0.0;0.0}s", () => _mpv.SetDouble("sub-delay", captured)));
            delay.Items.Add(Item($"{L.T("音频延迟")} {d:+0.0;-0.0;0.0}s", () => _mpv.SetDouble("audio-delay", captured)));
        }

        var recent = new MenuItem { Header = L.T("最近播放") };
        if (!_s.RecentEnabled || _s.RecentFiles.Count == 0)
            recent.Items.Add(new MenuItem { Header = L.T("（无）"), IsEnabled = false });
        else
        {
            foreach (string f in _s.RecentFiles.Take(15))
            {
                string captured = f;
                recent.Items.Add(Item(Path.GetFileName(f), () => OpenPaths(new[] { captured })));
            }
            recent.Items.Add(new Separator());
            recent.Items.Add(Item("清空最近播放", () => { _s.RecentFiles.Clear(); _s.Save(); }));
        }

        var items = new List<object>
        {
            Item("暂停 / 播放", TogglePause, gesture: ShortcutText("播放/暂停")),
            Item("上一个视频", () => PlayIndex(_currentIndex - 1), gesture: ShortcutText("上一首")),
            Item("下一个视频", () => PlayIndex(_currentIndex + 1), gesture: ShortcutText("下一首")),
            Item("复制当前帧", CopyFrameToClipboard, gesture: ShortcutText("复制当前帧")),
            Item("导出当前帧", ExportFrame),
            subtitle, audio, speed, mode, chapters, aspect, rotate, delay,
            Item("记住位置续播", () => { _s.ResumePosition = !_s.ResumePosition; _s.Save(); }, _s.ResumePosition),
            recent,
            Item("全屏播放", ToggleFullscreen, gesture: ShortcutText("全屏")),
        };
        // 退出全屏：仅全屏时显示，点击退出全屏恢复窗口
        if (_fullscreen)
            items.Add(Item("退出全屏", ToggleFullscreen, gesture: ShortcutText("全屏")));
        items.Add(Item("无边框（只展示视频）", EnterBorderless));
        items.Add(Item("媒体详情", () => OnMediaDetails(this, new RoutedEventArgs()), gesture: ShortcutText("媒体信息")));
        items.Add(Item("设置", () => OnSettings(this, new RoutedEventArgs())));
        items.Add(Item("关于", ShowAbout));
        items.Add(new Separator());
        items.Add(Item("关闭软件", QuitApp));
        return Menu(items.ToArray());
    }

    private void SetRotate(int degrees)
    {
        _rotate = ((degrees % 360) + 360) % 360;
        _mpv.SetString("video-rotate", _rotate.ToString());
        FitWindowToVideo(); // 旋转后宽高比互换，画面框同步适配
    }

    /// <summary>
    /// 画面框比例跟随视频：横屏/竖屏都不留多余黑边。保持窗口中心，
    /// 按视频显示宽高比调整窗口尺寸（播放列表/顶栏/底栏占位不变），
    /// 不超出工作区。全屏/无边框/最大化时不调整（屏幕/画面矩形已定）。
    /// </summary>
    internal void FitWindowToVideo(bool anchorTopLeft = false)
    {
        if (!_s.FitWindowToVideo || _fullscreen || _borderless || _isSizing ||
            WindowState != WindowState.Normal || _currentIndex < 0) return;
        if (DateTime.Now < _suppressFitUntil) return; // 播放列表刚切换，布局未稳不适配
        double aspect = VideoAspect(); // 实际宽高比通用计算，不写死任何比例，切换/旋转后都通用
        if (aspect <= 0 || _host.ActualWidth <= 0 || _host.ActualHeight <= 0) return;
        double chromeW = Math.Max(0, Width - _host.ActualWidth);
        double chromeH = Math.Max(0, Height - _host.ActualHeight);
        var work = SystemParameters.WorkArea;
        double maxVideoW = Math.Max(200, work.Width - chromeW);
        double maxVideoH = Math.Max(150, work.Height - chromeH);
        // 装进当前画面框内等比例：只缩不涨。用户刚把窗口缩小，
        // 绝不为消黑边再把某一边放大回去（以用户拖动为主）
        double videoW = Math.Min(Math.Min(_host.ActualWidth, maxVideoW),
                                 Math.Min(_host.ActualHeight, maxVideoH) * aspect);
        double videoH = videoW / aspect;
        double minW = _playlistVisible ? 560 : 360;
        if (videoW + chromeW < minW) { videoW = minW - chromeW; videoH = videoW / aspect; }
        if (videoH + chromeH < 300) { videoH = 300 - chromeH; videoW = videoH * aspect; }
        if (videoW > maxVideoW) { videoW = maxVideoW; videoH = videoW / aspect; }
        if (videoH > maxVideoH) { videoH = maxVideoH; videoW = videoH * aspect; }
        double newW = videoW + chromeW, newH = videoH + chromeH;
        MinWidth = Math.Min(minW, newW); MinHeight = Math.Min(300, newH); // 最小尺寸不许顶出黑边
        if (Math.Abs(newW - Width) < 1 && Math.Abs(newH - Height) < 1) return;
        double cx = Left + Width / 2, cy = Top + Height / 2;
        double oldLeft = Left, oldTop = Top;
        Width = newW; Height = newH;
        // 拖动松手/布局残差修正锚定左上角不跳位；切换视频/旋转保持中心
        Left = Math.Clamp(anchorTopLeft ? oldLeft : cx - newW / 2, work.Left, Math.Max(work.Left, work.Right - newW));
        Top = Math.Clamp(anchorTopLeft ? oldTop : cy - newH / 2, work.Top, Math.Max(work.Top, work.Bottom - newH));
        ScheduleRedraw();
    }

    // ---------- 视频区鼠标 ----------
    private Point _dragStart;
    private bool _dragging;
    private double _panStartX, _panStartY;

    private DateTime _lastLeftUpAt = DateTime.MinValue;
    private DateTime _lastDoubleAt = DateTime.MinValue;   // 一次双击只处理一次
    private DateTime _lastToggleAt = DateTime.MinValue;   // 全屏/无边框切换防抖
    private Point _lastLeftUpPos;
    private int _lastMouseMsg; private long _lastMouseW, _lastMouseL; private DateTime _lastMouseAt;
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
        Dispatcher.Invoke(() =>
        {
            int x = (short)(lParam.ToInt64() & 0xFFFF);
            int y = (short)((lParam.ToInt64() >> 16) & 0xFFFF);
            if (msg == 0x0200 && _fullscreen && y > _host.ActualHeight - 110)
                ShowFullscreenBar(); // 全屏鼠标移到最底部唤出工具栏/进度条
            switch (msg)
            {
                case 0x0201: // 左键按下：开始拖动判定
                    _dragStart = new Point(x, y);
                    _dragging = false;
                    _panStartX = _mpv.GetDouble("video-pan-x");
                    _panStartY = _mpv.GetDouble("video-pan-y");
                    break;
                case 0x0200: // 移动：放大后拖动画面
                    if ((wParam.ToInt64() & 0x0001) != 0 && _mpv.GetDouble("video-zoom") > 0)
                    {
                        double dx = x - _dragStart.X, dy = y - _dragStart.Y;
                        if (Math.Abs(dx) + Math.Abs(dy) > 4) _dragging = true;
                        if (_dragging && ActualWidth > 0)
                        {
                            _mpv.SetDouble("video-pan-x", _panStartX + dx / ActualWidth);
                            _mpv.SetDouble("video-pan-y", _panStartY + dy / ActualHeight);
                        }
                    }
                    break;
                case 0x0202: // 左键松开：单击判定（等双击窗口）
                    Keyboard.Focus(this); // 键盘焦点回主窗口，Tab/快捷键才生效
                    if (_host.ShowEmpty)
                    {
                        if (_host.IsInAddButton(x, y)) OnAddFiles(this, new RoutedEventArgs());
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
                        double zoom = Math.Clamp(_mpv.GetDouble("video-zoom") + (delta > 0 ? 0.15 : -0.15), 0, 3);
                        _mpv.SetDouble("video-zoom", zoom);
                        if (zoom == 0) { _mpv.SetDouble("video-pan-x", 0); _mpv.SetDouble("video-pan-y", 0); }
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
            case "无边框（只展示视频）": if (_borderless) ExitBorderless(); else EnterBorderless(); break;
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
        Dispatcher.Invoke(() =>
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
        if (key == Key.Escape)
        {
            if (_borderless) ExitBorderless();
            else if (_fullscreen) ToggleFullscreen();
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
                        _mpv.SetDouble("speed", _s.LongPressSpeed);
                        BtnSpeed.Content = $"{_s.LongPressSpeed:0.00}×";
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
            _mpv.SetDouble("speed", _s.RegularSpeed); // 松开恢复常规倍速
            BtnSpeed.Content = $"{_s.RegularSpeed:0.00}×";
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
