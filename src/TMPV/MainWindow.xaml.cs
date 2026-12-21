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

/// <summary>承载 libmpv 渲染的原生子窗口，并把鼠标消息转给主窗口。</summary>
public sealed class MpvHost : HwndHost
{
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr CreateWindowEx(int exStyle, string className, string windowName,
        int style, int x, int y, int w, int h, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr param);
    [DllImport("user32.dll")]
    private static extern bool DestroyWindow(IntPtr hwnd);

    public event Action<int, IntPtr, IntPtr>? MouseMessage;
    private IntPtr _hwnd;

    protected override HandleRef BuildWindowCore(HandleRef hwndParent)
    {
        const int WS_CHILD = 0x40000000, WS_VISIBLE = 0x10000000, WS_CLIPSIBLINGS = 0x04000000;
        _hwnd = CreateWindowEx(0, "STATIC", "", WS_CHILD | WS_VISIBLE | WS_CLIPSIBLINGS,
            0, 0, 100, 100, hwndParent.Handle, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        return new HandleRef(this, _hwnd);
    }

    protected override void DestroyWindowCore(HandleRef hwnd) => DestroyWindow(hwnd.Handle);

    protected override IntPtr WndProc(IntPtr hwnd, int msg, IntPtr wParam, IntPtr lParam, ref bool handled)
    {
        // WM_LBUTTONDOWN/UP/DBLCLK, WM_RBUTTONDOWN/UP, WM_MOUSEWHEEL, WM_XBUTTONDOWN, WM_MOUSEMOVE
        if (msg is 0x0201 or 0x0202 or 0x0203 or 0x0204 or 0x0205 or 0x020A or 0x020B or 0x0200)
            MouseMessage?.Invoke(msg, wParam, lParam);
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
    private bool _seeking;
    private bool _showRemaining;
    private bool _tabOverlay;
    private bool _fullscreen;
    private bool _borderless;
    private WindowState _prevState;
    private double? _abA, _abB;
    private int _rotate;
    private readonly Random _random = new();

    // 进度悬停预览：第二个 libmpv 实例后台生成 + 缓存，不干扰主播放
    private MpvPlayer? _thumbMpv;
    private string? _thumbFile;
    private readonly Dictionary<int, BitmapImage> _thumbCache = new();
    private readonly SemaphoreSlim _thumbGate = new(1, 1);
    private int _thumbRequestId;
    private DispatcherTimer? _thumbDebounce;

    // 长按倍速状态
    private DateTime _forwardDownAt;
    private bool _forwardDown, _longSpeedActive;
    private DispatcherTimer? _longTimer;
    // 左键单击/双击判定
    private DispatcherTimer? _clickTimer;
    // 右键时序：松开出菜单，再单击消失，再松开无边框
    private bool _rightMenuOpen, _rightSecondPress;

    [DllImport("kernel32.dll")]
    private static extern uint SetThreadExecutionState(uint flags);

    public MainWindow()
    {
        InitializeComponent();
        PlaylistBox.ItemsSource = _playlist;
        VideoHostSlot.Content = _host;
        _host.MouseMessage += OnVideoMouse;
        Loaded += OnLoaded;
        Closing += OnClosing;
        TopBar.MouseLeftButtonDown += (_, e) => { if (e.ClickCount == 1) DragMove(); };
        _timer.Tick += (_, _) => RefreshUi();
        _mpv.FileLoaded += _ => Dispatcher.Invoke(OnFileLoaded);
        _mpv.PlaybackError += msg => Dispatcher.Invoke(() => ShowState("无法播放此文件", msg));
        _mpv.EndOfFile += () => Dispatcher.Invoke(OnEndOfFile);
        ApplyTheme();
        BtnSpeed.Content = $"{_s.RegularSpeed:0.00}x";
        BtnVolume.Content = ((int)_s.Volume).ToString();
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

    private void OnLoaded(object sender, RoutedEventArgs e)
    {
        _mpv.Initialize(_host.Handle);
        if (!_mpv.IsAvailable)
            ShowState("未找到 MPV 内核", _mpv.InitError ?? "");
        _mpv.SetDouble("volume", _s.RememberVolumeSpeed ? _s.Volume : 64);
        _mpv.SetDouble("speed", _s.RegularSpeed);
        _mpv.SetString("audio-device", _s.AudioDevice);
        if (!_s.SameNameSubtitle) _mpv.SetString("sub-auto", "no");
        _timer.Start();
    }

    private void OnClosing(object? sender, System.ComponentModel.CancelEventArgs e)
    {
        SaveResume();
        _s.LastWindowLeft = Left; _s.LastWindowTop = Top;
        if (_s.RememberVolumeSpeed) _s.Volume = _mpv.GetDouble("volume", _s.Volume);
        _s.Save();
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
        SaveResume();
        _currentIndex = index;
        PlaylistBox.SelectedIndex = index;
        var item = _playlist[index];
        TxtTitle.Text = item.Path;
        ShowState("正在加载…", item.Name);
        _rotate = 0; _abA = _abB = null;
        _thumbCache.Clear(); _thumbFile = null; _thumbRequestId++; ThumbPopup.IsOpen = false;
        _mpv.SetDouble("video-zoom", 0);
        _mpv.SetDouble("video-pan-x", 0);
        _mpv.SetDouble("video-pan-y", 0);
        _mpv.SetString("video-rotate", "0");
        _mpv.SetDouble("speed", _s.RegularSpeed);
        _mpv.LoadFile(item.Path);
        if (_s.RecentEnabled)
        {
            _s.RecentFiles.Remove(item.Path);
            _s.RecentFiles.Insert(0, item.Path);
            if (_s.RecentFiles.Count > 30) _s.RecentFiles.RemoveRange(30, _s.RecentFiles.Count - 30);
        }
    }

    private void OnFileLoaded()
    {
        EmptyPanel.Visibility = Visibility.Collapsed;
        VideoHostSlot.Visibility = Visibility.Visible;
        double dur = _mpv.GetDouble("duration");
        if (_currentIndex >= 0 && dur > 0)
        {
            _playlist[_currentIndex].DurationText = FormatTime(dur);
            PlaylistBox.Items.Refresh();
        }
        if (_s.ResumePosition && _currentIndex >= 0 &&
            _s.ResumePositions.TryGetValue(_playlist[_currentIndex].Path, out double pos) &&
            pos > 5 && pos < dur - 5)
            _mpv.SeekAbsolute(pos);
        RefreshUi();
    }

    private void OnEndOfFile()
    {
        switch (_s.PlayMode)
        {
            case "单曲循环": PlayIndex(_currentIndex); break;
            case "列表循环": PlayIndex((_currentIndex + 1) % Math.Max(1, _playlist.Count)); break;
            case "随机播放":
                if (_playlist.Count > 0) PlayIndex(_random.Next(_playlist.Count));
                break;
            default: // 顺序播放
                if (_currentIndex + 1 < _playlist.Count) PlayIndex(_currentIndex + 1);
                break;
        }
    }

    private void ShowState(string title, string sub)
    {
        TxtEmptyTitle.Text = title;
        TxtEmptySub.Text = sub;
        EmptyPanel.Visibility = Visibility.Visible;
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
        BtnPlay.Content = paused ? "▶" : "❚❚";
        if (!_seeking && dur > 0)
        {
            Progress.Maximum = dur;
            Progress.Value = Math.Min(pos, dur);
        }
        TxtCurrent.Text = FormatTime(pos);
        BtnDuration.Content = _showRemaining ? "-" + FormatTime(Math.Max(0, dur - pos)) : FormatTime(dur);
        int w = (int)_mpv.GetDouble("width"), h = (int)_mpv.GetDouble("height");
        string hw = _mpv.GetString("hwdec-current") ?? "";
        TxtResolution.Text = w > 0
            ? $"{w}x{h} · {(string.IsNullOrEmpty(hw) || hw == "no" ? "软解" : "硬解 " + hw)}"
            : "";
        DrawAbMarkers(dur);
        if (_s.PreventSleep && !paused)
            SetThreadExecutionState(0x80000000 | 0x00000001 | 0x00000002); // 持续 + 系统 + 显示
        if (_tabOverlay) _mpv.ShowOverlayText(BuildMediaInfoText());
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
        if (_abA.HasValue) Mark(_abA.Value, Brushes.Orange);
        if (_abB.HasValue) Mark(_abB.Value, Brushes.Orange);
    }

    internal static string FormatTime(double seconds)
    {
        if (seconds < 0 || double.IsNaN(seconds)) seconds = 0;
        var t = TimeSpan.FromSeconds(seconds);
        return t.TotalHours >= 1 ? t.ToString(@"h\:mm\:ss") : t.ToString(@"mm\:ss");
    }

    private void Prompt(string text)
    {
        if (_s.KeyboardPrompt) _mpv.ShowOsd(text);
    }

    // ---------- 工具栏 ----------
    private void OnPlayPause(object sender, RoutedEventArgs e) => TogglePause();
    private void TogglePause()
    {
        bool paused = _mpv.GetBool("pause");
        _mpv.SetBool("pause", !paused);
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
        else if (_abB == null) { _abB = pos; _mpv.SetDouble("ab-loop-b", pos); Prompt("AB 循环"); }
        else
        {
            _abA = _abB = null;
            _mpv.SetString("ab-loop-a", "no"); _mpv.SetString("ab-loop-b", "no");
            Prompt("AB 已清除");
        }
        RefreshUi();
    }

    private ContextMenu Menu(params MenuItem[] items)
    {
        var menu = new ContextMenu();
        foreach (var i in items) menu.Items.Add(i);
        return menu;
    }
    private static MenuItem Item(string header, Action action, bool isChecked = false, string? gesture = null)
    {
        var item = new MenuItem { Header = header, IsChecked = isChecked, InputGestureText = gesture ?? "" };
        item.Click += (_, _) => action();
        return item;
    }
    private void ShowMenu(ContextMenu menu, UIElement target)
    {
        menu.PlacementTarget = target;
        menu.Placement = PlacementMode.Top;
        menu.IsOpen = true;
    }

    private void OnPlayMode(object sender, RoutedEventArgs e)
    {
        var items = new[] { "顺序播放", "列表循环", "单曲循环", "随机播放" }
            .Select(m => Item(m, () => { _s.PlayMode = m; _s.Save(); Prompt(m); }, _s.PlayMode == m))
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
            if (t.GetProperty("type").GetString() != type) continue;
            int id = t.GetProperty("id").GetInt32();
            string lang = t.TryGetProperty("lang", out var l) ? l.GetString() ?? "" : "";
            string title = t.TryGetProperty("title", out var ti) ? ti.GetString() ?? "" : "";
            string codec = t.TryGetProperty("codec", out var c) ? c.GetString() ?? "" : "";
            bool selected = t.TryGetProperty("selected", out var sel) && sel.GetBoolean();
            string label = string.Join(" ", new[] { title, lang, codec }.Where(x => !string.IsNullOrEmpty(x)));
            result.Add((id, type, string.IsNullOrEmpty(label) ? $"{type} {id}" : label, selected));
        }
        return result;
    }

    private void OnSubtitleMenu(object sender, RoutedEventArgs e)
    {
        var items = new List<MenuItem> { Item("关闭字幕", () => _mpv.SetString("sid", "no")) };
        foreach (var t in Tracks("sub"))
            items.Add(Item(t.Label, () => _mpv.SetString("sid", t.Id.ToString()), t.Selected));
        items.Add(new MenuItem { Header = "—" });
        items.Add(Item("加载外挂字幕…", () =>
        {
            var dlg = new OpenFileDialog { Filter = "字幕|*.srt;*.ass;*.ssa;*.vtt|所有文件|*.*" };
            if (dlg.ShowDialog() == true)
                _mpv.Command($"sub-add {MpvPlayer.Quote(dlg.FileName)} select");
        }));
        ShowMenu(Menu(items.ToArray()), (UIElement)sender);
    }

    private void OnAudioMenu(object sender, RoutedEventArgs e)
    {
        var items = Tracks("audio")
            .Select(t => Item(t.Label, () => _mpv.SetString("aid", t.Id.ToString()), t.Selected))
            .ToArray();
        if (items.Length == 0) items = new[] { Item("无音轨", () => { }) };
        ShowMenu(Menu(items), (UIElement)sender);
    }

    private void OnSpeedPanel(object sender, RoutedEventArgs e)
    {
        var popup = new Popup { PlacementTarget = BtnSpeed, Placement = PlacementMode.Top, StaysOpen = false };
        var grid = new Grid { Background = new SolidColorBrush(Color.FromRgb(0x1E, 0x1F, 0x24)) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(130) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(130) });
        grid.Children.Add(SpeedColumn("常规倍速", new[] { 0.5, 1.0, 1.25, 1.5, 2.0 }, _s.RegularSpeed,
            v => { _s.RegularSpeed = v; _mpv.SetDouble("speed", v); BtnSpeed.Content = $"{v:0.00}x"; _s.Save(); popup.IsOpen = false; }, 0));
        grid.Children.Add(SpeedColumn("长按倍速", new[] { 1.5, 2.0, 2.5, 3.0, 4.0 }, _s.LongPressSpeed,
            v => { _s.LongPressSpeed = v; _s.Save(); popup.IsOpen = false; }, 1));
        popup.Child = new Border { Child = grid, BorderBrush = Brushes.Gray, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(8) };
        popup.IsOpen = true;
    }

    private UIElement SpeedColumn(string title, double[] values, double current, Action<double> pick, int col)
    {
        var panel = new StackPanel { Margin = new Thickness(8) };
        panel.Children.Add(new TextBlock { Text = title, FontWeight = FontWeights.Bold,
            HorizontalAlignment = HorizontalAlignment.Center, Foreground = Brushes.White, Margin = new Thickness(0, 0, 0, 6) });
        foreach (double v in values)
        {
            var btn = new Button { Content = $"{v:0.00}x" + (Math.Abs(v - current) < 0.001 ? "  ✓" : ""),
                Foreground = Brushes.White, HorizontalContentAlignment = HorizontalAlignment.Left };
            double captured = v;
            btn.Click += (_, _) => pick(captured);
            panel.Children.Add(btn);
        }
        var custom = new TextBox { Text = current.ToString("0.0"), Margin = new Thickness(0, 6, 0, 0) };
        custom.KeyDown += (_, e) =>
        {
            if (e.Key == Key.Enter && double.TryParse(custom.Text, out double v) && v > 0) pick(v);
        };
        panel.Children.Add(custom);
        Grid.SetColumn(panel, col);
        return panel;
    }

    private void OnVolumePanel(object sender, RoutedEventArgs e)
    {
        var popup = new Popup { PlacementTarget = BtnVolume, Placement = PlacementMode.Top, StaysOpen = false };
        var number = new TextBlock { Text = ((int)_mpv.GetDouble("volume")).ToString(),
            FontSize = 15, FontWeight = FontWeights.Bold, Foreground = Brushes.White,
            HorizontalAlignment = HorizontalAlignment.Center };
        var slider = new Slider { Orientation = Orientation.Vertical, Height = 110, Minimum = 0, Maximum = 500,
            Value = _mpv.GetDouble("volume"), HorizontalAlignment = HorizontalAlignment.Center };
        slider.ValueChanged += (_, _) =>
        {
            SetVolume(slider.Value);
            number.Text = ((int)slider.Value).ToString();
        };
        var panel = new StackPanel { Width = 56, Margin = new Thickness(0, 8, 0, 8) };
        panel.Children.Add(number);
        panel.Children.Add(slider);
        panel.Children.Add(new TextBlock { Text = "音量", Foreground = Brushes.White,
            HorizontalAlignment = HorizontalAlignment.Center });
        popup.Child = new Border { Child = panel, Background = new SolidColorBrush(Color.FromRgb(0x1E, 0x1F, 0x24)),
            BorderBrush = Brushes.Gray, BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(8) };
        popup.IsOpen = true;
    }

    private void SetVolume(double value)
    {
        value = Math.Clamp(value, 0, 500);
        _mpv.SetDouble("volume", value);
        BtnVolume.Content = ((int)value).ToString();
        Prompt($"音量 {(int)value}");
    }

    private void OnDurationToggle(object sender, RoutedEventArgs e)
    {
        _showRemaining = !_showRemaining;
        RefreshUi();
    }

    private void OnProgressDown(object sender, MouseButtonEventArgs e) => _seeking = true;
    private void OnProgressUp(object sender, MouseButtonEventArgs e)
    {
        _seeking = false;
        _mpv.SeekAbsolute(Progress.Value);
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
        // 小框贴合内容、居中于鼠标位置，夹在进度条范围内不越界
        double popupW = 168;
        ThumbPopup.HorizontalOffset = Math.Clamp(x - popupW / 2, 0, Math.Max(0, Progress.ActualWidth - popupW));
        ThumbPopup.VerticalOffset = -4;
        if (!ThumbPopup.IsOpen) ThumbPopup.IsOpen = true;

        // 按时长分 100 档缓存；命中直接显示，未命中防抖后后台生成
        int bucket = Math.Clamp((int)(ratio * 100), 0, 99);
        if (_thumbCache.TryGetValue(bucket, out var cached)) { ThumbImage.Source = cached; return; }
        ThumbImage.Source = null;
        string file = _playlist[_currentIndex].Path;
        int req = ++_thumbRequestId;
        _thumbDebounce?.Stop();
        _thumbDebounce = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(120) };
        _thumbDebounce.Tick += (_, _) =>
        {
            _thumbDebounce?.Stop();
            _ = GenerateThumbAsync(file, dur * (bucket + 0.5) / 100.0, bucket, req);
        };
        _thumbDebounce.Start();
    }

    private void OnProgressLeave(object sender, MouseEventArgs e)
    {
        _thumbRequestId++;
        _thumbDebounce?.Stop();
        ThumbPopup.IsOpen = false;
    }

    private async Task GenerateThumbAsync(string file, double time, int bucket, int req)
    {
        await _thumbGate.WaitAsync();
        try
        {
            var img = await Task.Run(() => CaptureThumb(file, time));
            if (img == null) return;
            _thumbCache[bucket] = img;
            if (req == _thumbRequestId && ThumbPopup.IsOpen) ThumbImage.Source = img;
        }
        catch { /* 预览失败只不显示图，时间照常显示，不影响播放 */ }
        finally { _thumbGate.Release(); }
    }

    // 后台线程：独立 libmpv 实例 seek 到关键帧截图，主播放实例完全不碰
    private BitmapImage? CaptureThumb(string file, double time)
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
            for (int i = 0; i < 50 && _thumbMpv.GetDouble("duration") <= 0; i++) Thread.Sleep(100);
            if (_thumbMpv.GetDouble("duration") <= 0) return null;
        }
        _thumbMpv.Command($"seek {time.ToString(System.Globalization.CultureInfo.InvariantCulture)} absolute+keyframes");
        for (int i = 0; i < 30 && _thumbMpv.GetBool("seeking"); i++) Thread.Sleep(50);
        Thread.Sleep(80); // 等帧就绪
        string dir = Path.Combine(Path.GetTempPath(), "TMPV-thumbs");
        Directory.CreateDirectory(dir);
        string shot = Path.Combine(dir, $"{Math.Abs(file.GetHashCode())}-{bucketKey(time)}.jpg");
        if (File.Exists(shot)) File.Delete(shot);
        _thumbMpv.ScreenshotToFile(shot);
        for (int i = 0; i < 40 && !(File.Exists(shot) && new FileInfo(shot).Length > 0); i++) Thread.Sleep(50);
        if (!File.Exists(shot)) return null;
        var bmp = new BitmapImage();
        bmp.BeginInit();
        bmp.CacheOption = BitmapCacheOption.OnLoad;
        bmp.DecodePixelWidth = 320;
        bmp.UriSource = new Uri(shot);
        bmp.EndInit();
        bmp.Freeze();
        return bmp;

        static string bucketKey(double t) => ((int)t).ToString();
    }

    // ---------- 顶栏 ----------
    private void OnMainMenu(object sender, RoutedEventArgs e)
    {
        var recent = new MenuItem { Header = "最近播放" };
        foreach (string f in _s.RecentFiles.Take(15))
        {
            string captured = f;
            recent.Items.Add(Item(Path.GetFileName(f), () => OpenPaths(new[] { captured })));
        }
        if (recent.Items.Count == 0) recent.Items.Add(Item("（无）", () => { }));
        var menu = Menu(
            Item("添加文件", () => OnAddFiles(sender, e), gesture: "Ctrl+O"),
            Item("打开文件夹", () => OnOpenFolder(sender, e), gesture: "Ctrl+Shift+O"),
            recent,
            Item("设置", () => OnSettings(sender, e)),
            Item("关于", () => ShowAbout()));
        menu.PlacementTarget = BtnMainMenu;
        menu.Placement = PlacementMode.Bottom;
        menu.IsOpen = true;
    }

    private void OnThemeToggle(object sender, RoutedEventArgs e)
    {
        _s.ThemeMode = _s.ThemeMode == "夜晚" ? "白天" : "夜晚";
        _s.Save();
        ApplyTheme();
    }

    internal void ApplyTheme()
    {
        bool dark = _s.ThemeMode != "白天";
        if (_s.ThemeMode == "跟随系统")
        {
            try
            {
                using var key = Registry.CurrentUser.OpenSubKey(
                    @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
                dark = (int)(key?.GetValue("AppsUseLightTheme") ?? 0) == 0;
            }
            catch { dark = true; }
        }
        var res = Application.Current.Resources;
        res["BgBrush"] = new SolidColorBrush(dark ? Color.FromRgb(0x10, 0x11, 0x16) : Colors.White);
        res["PanelBrush"] = new SolidColorBrush(dark ? Color.FromRgb(0x17, 0x18, 0x1D) : Color.FromRgb(0xF3, 0xF4, 0xF6));
        res["TextBrush"] = new SolidColorBrush(dark ? Color.FromRgb(0xE8, 0xE8, 0xEA) : Color.FromRgb(0x11, 0x18, 0x27));
        res["MutedBrush"] = new SolidColorBrush(dark ? Color.FromRgb(0x9A, 0x9B, 0xA1) : Color.FromRgb(0x6B, 0x72, 0x80));
        res["BorderBrush"] = new SolidColorBrush(dark ? Color.FromRgb(0x26, 0x27, 0x2C) : Color.FromRgb(0xE5, 0xE7, 0xEB));
        try { res["AccentBrush"] = new SolidColorBrush((Color)ColorConverter.ConvertFromString(_s.AccentColor)); }
        catch { /* 颜色无效时保留默认蓝 */ }
        res["CornerRadius"] = new CornerRadius(_s.UiStyle == "Win10方角" ? 0 : 7);
        if (!string.IsNullOrEmpty(_s.BackgroundImage) && File.Exists(_s.BackgroundImage))
        {
            try
            {
                var img = new BitmapImage(new Uri(_s.BackgroundImage));
                RootGrid.Background = new ImageBrush(img) { Stretch = Stretch.UniformToFill, Opacity = 0.45 };
            }
            catch { RootGrid.Background = null; }
        }
        else RootGrid.Background = null;
    }

    private void OnSettings(object sender, RoutedEventArgs e)
    {
        var win = new SettingsWindow(this) { Owner = this };
        win.ShowDialog();
        ApplyTheme();
        BtnSpeed.Content = $"{_s.RegularSpeed:0.00}x";
    }

    private void OnPlaylistToggle(object sender, RoutedEventArgs e)
    {
        bool visible = PlaylistPanel.Visibility == Visibility.Visible;
        PlaylistPanel.Visibility = visible ? Visibility.Collapsed : Visibility.Visible;
        PlaylistColumn.Width = visible ? new GridLength(0) : new GridLength(230);
    }

    private void OnPin(object sender, RoutedEventArgs e)
    {
        Topmost = !Topmost;
        Prompt(Topmost ? "已置顶" : "已取消置顶");
    }
    private void OnMinimize(object sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;
    private void OnMaximize(object sender, RoutedEventArgs e) =>
        WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;
    private void OnClose(object sender, RoutedEventArgs e) => Close();

    private void ShowAbout() => MessageBox.Show(
        "TMPV · 版本 1.0 · 基于 MPV 的定制播放器\n" +
        "实现抖音、B站播放控制效果 · 视频画面快捷键截图保存到粘贴板，可以直接粘贴 · 双倍速长按 · 音量扩增到 500",
        "关于 TMPV");

    // ---------- 播放列表 ----------
    private void OnAddFiles(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFileDialog { Multiselect = true,
            Filter = "视频|*.mp4;*.mkv;*.avi;*.mov;*.wmv;*.flv;*.webm;*.m4v;*.ts;*.mpg;*.mpeg;*.rmvb|所有文件|*.*" };
        if (dlg.ShowDialog() == true) OpenPaths(dlg.FileNames);
    }

    private void OnOpenFolder(object sender, RoutedEventArgs e)
    {
        var dlg = new OpenFolderDialog();
        if (dlg.ShowDialog() == true) OpenPaths(new[] { dlg.FolderName });
    }

    private void OnClearPlaylist(object sender, RoutedEventArgs e)
    {
        if (MessageBox.Show("清空播放列表？列表中的视频将被移除，文件本身不会被删除。",
                "清空播放列表", MessageBoxButton.OKCancel) != MessageBoxResult.OK) return;
        _playlist.Clear();
        _currentIndex = -1;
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
                _playlist.RemoveAt(index);
                if (index == _currentIndex) _currentIndex = -1;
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
    private void OnFullscreen(object sender, RoutedEventArgs e) => ToggleFullscreen();
    private void ToggleFullscreen()
    {
        if (_borderless) { ExitBorderless(); return; }
        _fullscreen = !_fullscreen;
        if (_fullscreen)
        {
            _prevState = WindowState;
            TopBar.Visibility = Visibility.Collapsed;
            PlaylistPanel.Visibility = Visibility.Collapsed;
            PlaylistColumn.Width = new GridLength(0);
            WindowState = WindowState.Maximized;
        }
        else
        {
            TopBar.Visibility = Visibility.Visible;
            PlaylistPanel.Visibility = Visibility.Visible;
            PlaylistColumn.Width = new GridLength(230);
            WindowState = _prevState;
        }
    }

    private void EnterBorderless()
    {
        _borderless = true;
        _prevState = WindowState;
        TopBar.Visibility = Visibility.Collapsed;
        BottomBar.Visibility = Visibility.Collapsed;
        PlaylistPanel.Visibility = Visibility.Collapsed;
        PlaylistColumn.Width = new GridLength(0);
        WindowState = WindowState.Maximized;
    }
    private void ExitBorderless()
    {
        _borderless = false;
        TopBar.Visibility = Visibility.Visible;
        BottomBar.Visibility = Visibility.Visible;
        PlaylistPanel.Visibility = Visibility.Visible;
        PlaylistColumn.Width = new GridLength(230);
        WindowState = _prevState;
    }

    // ---------- 截图 / 导出 ----------
    private string CaptureFrameToTemp()
    {
        string file = Path.Combine(Path.GetTempPath(), $"tmpv_{Guid.NewGuid():N}.png");
        _mpv.ScreenshotToFile(file);
        // mpv 截图是异步的，等文件出现
        for (int i = 0; i < 50 && !File.Exists(file); i++) Thread.Sleep(20);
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
        img.EndInit();
        Clipboard.SetImage(img); // 保存到粘贴板，可以直接粘贴
        Prompt("已复制当前帧");
        try { File.Delete(file); } catch { }
    }

    private void ExportFrame()
    {
        if (_currentIndex < 0) return;
        Directory.CreateDirectory(_s.ExportFolder);
        string name = Path.GetFileNameWithoutExtension(_playlist[_currentIndex].Path);
        string stamp = FormatTime(_mpv.GetDouble("time-pos")).Replace(":", "-");
        string ext = _s.ExportFormat.ToLowerInvariant() == "jpg" ? "jpg" : "png";
        string target = Path.Combine(_s.ExportFolder, $"{name}_{stamp}.{ext}");
        int n = 1;
        while (File.Exists(target))
            target = Path.Combine(_s.ExportFolder, $"{name}_{stamp}_{n++}.{ext}");
        _mpv.ScreenshotToFile(target);
        Prompt("已导出当前帧");
    }

    // ---------- 媒体详情 / Tab 叠加 ----------
    internal string BuildMediaInfoText()
    {
        string path = _currentIndex >= 0 ? _playlist[_currentIndex].Path : "";
        var fi = File.Exists(path) ? new FileInfo(path) : null;
        string F(string name) => _mpv.GetString(name) is { Length: > 0 } v ? v : "—";
        double inBitrate = _mpv.GetDouble("video-bitrate");
        double outBitrate = _mpv.GetDouble("video-bitrate"); // 实时值，数字原地变
        string Mbps(double b) => b > 0 ? $"{b / 1_000_000:0.0} Mbps" : "—";
        return string.Join("\n",
            "文件",
            $"文件  {path}",
            $"大小  {(fi != null ? $"{fi.Length / 1024.0 / 1024:0.0} MB" : "—")}    容器  {F("file-format")}",
            $"时长  {FormatTime(_mpv.GetDouble("duration"))}    文件修改时间  {(fi != null ? fi.LastWriteTime.ToString("yyyy-MM-dd HH:mm") : "—")}",
            "视频输入信息",
            $"分辨率  {(int)_mpv.GetDouble("width")}x{(int)_mpv.GetDouble("height")}    视频编码  {F("video-codec")}",
            $"像素格式  {F("video-params/pixelformat")}    色彩/动态范围  {F("video-params/primaries")} / {F("video-params/gamma")}",
            $"帧率  {_mpv.GetDouble("container-fps"):0.##} fps    视频码率  {Mbps(inBitrate)}",
            "视频输出信息",
            $"分辨率  {(int)_mpv.GetDouble("dwidth")}x{(int)_mpv.GetDouble("dheight")}    视频编码  {F("video-codec")}",
            $"像素格式  {F("video-params/pixelformat")}    色彩/动态范围  {F("video-params/primaries")} / {F("video-params/gamma")}",
            $"帧率  {_mpv.GetDouble("estimated-vf-fps"):0.0} fps    视频码率  {Mbps(outBitrate)}",
            $"解码器  {F("hwdec-current")}    丢帧  {(int)_mpv.GetDouble("frame-drop-count")}",
            "音频与字幕",
            $"音频编码  {F("audio-codec")}    音轨  {string.Join(" / ", Tracks("audio").Select(t => t.Label))}",
            $"字幕轨  {string.Join(" / ", Tracks("sub").Select(t => t.Label))}");
    }

    private void ToggleTabOverlay()
    {
        _tabOverlay = !_tabOverlay;
        if (_tabOverlay) _mpv.ShowOverlayText(BuildMediaInfoText());
        else _mpv.HideOverlay();
    }

    private void OnMediaDetails(object sender, RoutedEventArgs e)
    {
        var win = new Window
        {
            Title = "媒体详情", Width = 640, Height = 520, Owner = this,
            Background = (Brush)Application.Current.Resources["PanelBrush"],
            Foreground = (Brush)Application.Current.Resources["TextBrush"],
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
        };
        var text = new TextBlock { Text = BuildMediaInfoText(), Margin = new Thickness(16),
            FontFamily = new FontFamily("Consolas, Microsoft YaHei"), LineHeight = 24 };
        win.Content = new ScrollViewer { Content = text, VerticalScrollBarVisibility = ScrollBarVisibility.Auto };
        var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(700) };
        timer.Tick += (_, _) => text.Text = BuildMediaInfoText(); // 输出码率一个数字实时变
        timer.Start();
        win.Closed += (_, _) => timer.Stop();
        win.ShowDialog();
    }

    // ---------- 右键菜单（级数不限） ----------
    private ContextMenu BuildVideoMenu()
    {
        var subtitle = new MenuItem { Header = "字幕" };
        subtitle.Items.Add(Item("关闭字幕", () => _mpv.SetString("sid", "no")));
        foreach (var t in Tracks("sub"))
            subtitle.Items.Add(Item(t.Label, () => _mpv.SetString("sid", t.Id.ToString()), t.Selected));
        subtitle.Items.Add(Item("加载外挂字幕…", () =>
        {
            var dlg = new OpenFileDialog { Filter = "字幕|*.srt;*.ass;*.ssa;*.vtt|所有文件|*.*" };
            if (dlg.ShowDialog() == true) _mpv.Command($"sub-add {MpvPlayer.Quote(dlg.FileName)} select");
        }));

        var audio = new MenuItem { Header = "音轨" };
        foreach (var t in Tracks("audio"))
            audio.Items.Add(Item(t.Label, () => _mpv.SetString("aid", t.Id.ToString()), t.Selected));

        var speed = new MenuItem { Header = "倍速" };
        foreach (double v in new[] { 0.5, 1.0, 1.25, 1.5, 2.0, 3.0 })
        {
            double captured = v;
            speed.Items.Add(Item($"{v:0.00}x", () =>
            {
                _s.RegularSpeed = captured;
                _mpv.SetDouble("speed", captured);
                BtnSpeed.Content = $"{captured:0.00}x";
            }, Math.Abs(_s.RegularSpeed - v) < 0.001));
        }

        var mode = new MenuItem { Header = "播放模式" };
        foreach (string m in new[] { "顺序播放", "列表循环", "单曲循环", "随机播放" })
        {
            string captured = m;
            mode.Items.Add(Item(m, () => { _s.PlayMode = captured; _s.Save(); }, _s.PlayMode == m));
        }

        var chapters = new MenuItem { Header = "章节" };
        var chapterJson = _mpv.GetJson("chapter-list");
        if (chapterJson != null && chapterJson.Value.GetArrayLength() > 0)
        {
            int i = 0;
            foreach (var ch in chapterJson.Value.EnumerateArray())
            {
                int index = i++;
                string title = ch.TryGetProperty("title", out var t) ? t.GetString() ?? $"章节 {index + 1}" : $"章节 {index + 1}";
                chapters.Items.Add(Item(title, () => _mpv.SetString("chapter", index.ToString())));
            }
        }
        else chapters.Items.Add(Item("（此文件无章节）", () => { }));

        var aspect = new MenuItem { Header = "画面比例与裁切" };
        foreach (var (label, value) in new[]
                 { ("原始比例", "-1"), ("16:9", "16:9"), ("4:3", "4:3"), ("21:9", "21:9") })
        {
            string captured = value;
            aspect.Items.Add(Item(label, () =>
            {
                _mpv.SetString("video-aspect-override", captured);
                _mpv.SetDouble("panscan", 0);
            }));
        }
        aspect.Items.Add(Item("铺满裁切", () => _mpv.SetDouble("panscan", 1)));
        aspect.Items.Add(Item("拉伸铺满", () => _mpv.SetString("video-aspect-override", "no")));

        var rotate = new MenuItem { Header = "旋转画面" };
        rotate.Items.Add(Item("顺时针旋转 90°", () => SetRotate(_rotate + 90), gesture: "Shift+R"));
        rotate.Items.Add(Item("逆时针旋转 90°", () => SetRotate(_rotate - 90)));
        rotate.Items.Add(Item("旋转 180°", () => SetRotate(_rotate + 180)));
        rotate.Items.Add(Item("恢复正常", () => SetRotate(0)));

        var delay = new MenuItem { Header = "字幕/音频延迟" };
        foreach (double d in new[] { -0.5, 0.0, 0.5 })
        {
            double captured = d;
            delay.Items.Add(Item($"字幕延迟 {d:+0.0;-0.0;0.0}s", () => _mpv.SetDouble("sub-delay", captured)));
            delay.Items.Add(Item($"音频延迟 {d:+0.0;-0.0;0.0}s", () => _mpv.SetDouble("audio-delay", captured)));
        }

        var recent = new MenuItem { Header = "最近播放" };
        foreach (string f in _s.RecentFiles.Take(15))
        {
            string captured = f;
            recent.Items.Add(Item(Path.GetFileName(f), () => OpenPaths(new[] { captured })));
        }
        recent.Items.Add(Item("清空最近播放", () => { _s.RecentFiles.Clear(); _s.Save(); }));

        return Menu(
            Item("暂停 / 播放", TogglePause, gesture: "Space"),
            Item("上一个视频", () => PlayIndex(_currentIndex - 1), gesture: "["),
            Item("下一个视频", () => PlayIndex(_currentIndex + 1), gesture: "]"),
            Item("复制当前帧", CopyFrameToClipboard, gesture: "Ctrl+C"),
            Item("导出当前帧", ExportFrame),
            subtitle, audio, speed, mode, chapters, aspect, rotate, delay,
            Item("记住位置续播", () => { _s.ResumePosition = !_s.ResumePosition; _s.Save(); }, _s.ResumePosition),
            recent,
            Item("全屏播放", ToggleFullscreen, gesture: "F"),
            Item("无边框（只展示视频）", EnterBorderless),
            Item("媒体详情", () => OnMediaDetails(this, new RoutedEventArgs()), gesture: "Tab"),
            Item("设置", () => OnSettings(this, new RoutedEventArgs())),
            Item("关于", ShowAbout));
    }

    private void SetRotate(int degrees)
    {
        _rotate = ((degrees % 360) + 360) % 360;
        _mpv.SetString("video-rotate", _rotate.ToString());
    }

    // ---------- 视频区鼠标 ----------
    private Point _dragStart;
    private bool _dragging;
    private double _panStartX, _panStartY;

    private void OnVideoMouse(int msg, IntPtr wParam, IntPtr lParam)
    {
        Dispatcher.Invoke(() =>
        {
            int x = (short)(lParam.ToInt64() & 0xFFFF);
            int y = (short)((lParam.ToInt64() >> 16) & 0xFFFF);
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
                    if (_dragging) { _dragging = false; break; }
                    _clickTimer?.Stop();
                    _clickTimer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(260) };
                    _clickTimer.Tick += (_, _) =>
                    {
                        _clickTimer.Stop();
                        DoMouseAction(_s.MouseLeftClick);
                    };
                    _clickTimer.Start();
                    break;
                case 0x0203: // 左键双击
                    _clickTimer?.Stop();
                    DoMouseAction(_s.MouseLeftDouble);
                    break;
                case 0x0204: // 右键按下：无反应；若菜单已开，标记第二次按下
                    if (_rightMenuOpen) _rightSecondPress = true;
                    break;
                case 0x0205: // 右键松开：第一次出菜单，第二次进无边框
                    if (_rightSecondPress)
                    {
                        _rightSecondPress = false;
                        _rightMenuOpen = false;
                        DoMouseAction(_s.MouseRightDouble);
                    }
                    else
                    {
                        var menu = BuildVideoMenu();
                        menu.PlacementTarget = this;
                        menu.Placement = PlacementMode.MousePoint;
                        menu.Closed += (_, _) => { if (!_rightSecondPress) _rightMenuOpen = false; };
                        menu.IsOpen = true;
                        _rightMenuOpen = true;
                    }
                    break;
                case 0x020A: // 滚轮
                    int delta = (short)((wParam.ToInt64() >> 16) & 0xFFFF);
                    bool ctrl = (wParam.ToInt64() & 0x0008) != 0;
                    bool shift = (wParam.ToInt64() & 0x0004) != 0;
                    bool alt = Keyboard.Modifiers.HasFlag(ModifierKeys.Alt);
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
            case "无边框（只展示视频）": EnterBorderless(); break;
            case "静音": _mpv.SetBool("mute", !_mpv.GetBool("mute")); break;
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

    private void OnPreviewKeyDown(object sender, KeyEventArgs e)
    {
        if (Keyboard.FocusedElement is TextBox) return; // 输入框里正常打字
        if (e.Key == Key.Escape)
        {
            if (_borderless) ExitBorderless();
            else if (_fullscreen) ToggleFullscreen();
            return;
        }
        if (_s.MediaKeys)
        {
            if (e.Key == Key.MediaPlayPause) { TogglePause(); e.Handled = true; return; }
            if (e.Key == Key.MediaNextTrack) { PlayIndex(_currentIndex + 1); e.Handled = true; return; }
            if (e.Key == Key.MediaPreviousTrack) { PlayIndex(_currentIndex - 1); e.Handled = true; return; }
        }
        string? action = ActionFor(e.Key, Keyboard.Modifiers);
        if (action == null) return;
        e.Handled = true;
        switch (action)
        {
            case "前进/长按倍速":
                if (!_forwardDown && !e.IsRepeat)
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
                        BtnSpeed.Content = $"{_s.LongPressSpeed:0.00}x";
                        Prompt($"倍速 {_s.LongPressSpeed:0.00}x");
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
                if (!e.IsRepeat) RunAction(action);
                break;
        }
    }

    private void OnPreviewKeyUp(object sender, KeyEventArgs e)
    {
        if (ActionFor(e.Key, Keyboard.Modifiers) != "前进/长按倍速" &&
            ActionFor(e.Key, ModifierKeys.None) != "前进/长按倍速") return;
        if (!_forwardDown) return;
        _forwardDown = false;
        _longTimer?.Stop();
        if (_longSpeedActive)
        {
            _longSpeedActive = false;
            _mpv.SetDouble("speed", _s.RegularSpeed); // 松开恢复常规倍速
            BtnSpeed.Content = $"{_s.RegularSpeed:0.00}x";
        }
        else
        {
            _mpv.SeekRelative(5); // 短按松开时前进 5 秒
            Prompt("前进 5 秒");
        }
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
            case "字幕": OnSubtitleMenu(BtnSpeed, new RoutedEventArgs()); break;
            case "音轨": OnAudioMenu(BtnSpeed, new RoutedEventArgs()); break;
            case "倍速面板": OnSpeedPanel(this, new RoutedEventArgs()); break;
            case "媒体信息": ToggleTabOverlay(); break;
            case "静音": _mpv.SetBool("mute", !_mpv.GetBool("mute")); break;
            case "旋转画面": SetRotate(_rotate + 90); break;
            case "添加文件": OnAddFiles(this, new RoutedEventArgs()); break;
            case "打开文件夹": OnOpenFolder(this, new RoutedEventArgs()); break;
            case "复制当前帧": CopyFrameToClipboard(); break;
        }
    }

    internal MpvPlayer Player => _mpv;
}
