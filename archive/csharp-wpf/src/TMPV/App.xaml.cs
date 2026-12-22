using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using TMPV.Settings;

namespace TMPV;

public partial class App : Application
{
    public static AppSettings Settings { get; private set; } = new();

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        var shownErrors = new System.Collections.Generic.HashSet<string>();
        DispatcherUnhandledException += (_, ex) =>
        {
            // 同类错误只弹一次，绝不反复弹窗让用户一直点确认
            if (shownErrors.Add(ex.Exception.Message))
                Dialogs.Show(null, "TMPV", L.Prompt("TMPV 出错：" + ex.Exception.Message));
            ex.Handled = true;
        };
        Settings = AppSettings.Load();
        L.Set(Settings.Language);
        var win = new MainWindow();
        win.Show();
        if (e.Args.Length > 0) win.OpenPaths(e.Args);
    }
}

/// <summary>
/// 窗口外框跟主题：标题栏、边框、圆角全部随黑/白主题与 Win11圆角/Win10方角切换。
/// 黑色主题标题栏和边框都是黑的、文字白；白色主题反过来。
/// </summary>
internal static class ThemeHelper
{
    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attr, ref int value, int size);

    private const int DwmUseImmersiveDarkMode = 20;
    private const int DwmWindowCornerPreference = 33; // 1=不圆角 2=圆角
    private const int DwmBorderColor = 34;
    private const int DwmCaptionColor = 35;
    private const int DwmTextColor = 36;

    public static bool IsDark(AppSettings s)
    {
        if (s.ThemeMode == "白天") return false;
        if (s.ThemeMode == "跟随系统")
        {
            try
            {
                using var key = Microsoft.Win32.Registry.CurrentUser.OpenSubKey(
                    @"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize");
                return (int)(key?.GetValue("AppsUseLightTheme") ?? 0) == 0;
            }
            catch { return true; }
        }
        return true;
    }

    private static int ColorRef(Color c) => c.R | (c.G << 8) | (c.B << 16);

    // 总分总：主题是总，白天/夜晚只是分——色板单一来源，
    // 主窗刷子、标题栏、遮挡画面全部取同一份，不各写一套颜色
    public readonly record struct Palette(Color Bg, Color Panel, Color Text, Color Muted,
        Color Border, Color Panel2, Color Hover, Color VideoArea);
    // 苹果白/苹果灰（白天）：面板纯白、背景 #F5F5F7、中间视频区 #EDEDEF、
    // 分割线 #D2D2D7。面板与中间区靠底色区分，不靠边框线描边。
    public static Palette ColorsOf(bool dark) => dark
        ? new(Color.FromRgb(0x10,0x11,0x16), Color.FromRgb(0x17,0x18,0x1D),
              Color.FromRgb(0xE8,0xE8,0xEA), Color.FromRgb(0x9A,0x9B,0xA1),
              Color.FromRgb(0x2E,0x2F,0x36), Color.FromRgb(0x1E,0x1F,0x24),
              Color.FromRgb(0x2A,0x2B,0x31), Color.FromRgb(0x0B,0x0C,0x10))
        : new(Color.FromRgb(0xF5,0xF5,0xF7), Color.FromRgb(0xFF,0xFF,0xFF),
              Color.FromRgb(0x1D,0x1D,0x1F), Color.FromRgb(0x6E,0x6E,0x73),
              Color.FromRgb(0xD2,0xD2,0xD7), Color.FromRgb(0xF5,0xF5,0xF7),
              Color.FromRgb(0xE8,0xE8,0xED), Color.FromRgb(0xED,0xED,0xEF));

    public static void ApplyToWindow(Window window)
    {
        void Apply()
        {
            IntPtr hwnd = new WindowInteropHelper(window).Handle;
            if (hwnd == IntPtr.Zero) return;
            bool dark = IsDark(App.Settings);
            bool rounded = App.Settings.UiStyle != "Win10方角";
            int darkMode = dark ? 1 : 0;
            DwmSetWindowAttribute(hwnd, DwmUseImmersiveDarkMode, ref darkMode, sizeof(int));
            int corner = rounded ? 2 : 1;
            DwmSetWindowAttribute(hwnd, DwmWindowCornerPreference, ref corner, sizeof(int));
            var pal = ColorsOf(dark); // 与主窗同一色板
            int caption = ColorRef(pal.Panel);
            int text = ColorRef(pal.Text);
            int border = ColorRef(pal.Panel); // 窗口外框同底色隐藏，不显示黑边
            DwmSetWindowAttribute(hwnd, DwmCaptionColor, ref caption, sizeof(int));
            DwmSetWindowAttribute(hwnd, DwmTextColor, ref text, sizeof(int));
            DwmSetWindowAttribute(hwnd, DwmBorderColor, ref border, sizeof(int));
        }
        if (new WindowInteropHelper(window).Handle != IntPtr.Zero) Apply();
        else window.SourceInitialized += (_, _) => Apply();
    }

    [DllImport("user32.dll")] private static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);
    [DllImport("user32.dll")] private static extern IntPtr SetWindowLongPtr(IntPtr hwnd, int index, IntPtr value);
    [DllImport("user32.dll")] private static extern IntPtr SendMessage(IntPtr hwnd, int msg, IntPtr w, IntPtr l);

    private static ImageSource? _appIcon;
    /// <summary>定版图标最大最清晰版（1024 高清图）：任务栏/Alt-Tab/预览用，
    /// 由系统按需缩放，绝不用最小帧放大变糊。exe 图标另含 16~256 多尺寸帧。</summary>
    public static ImageSource? AppIcon
    {
        get
        {
            if (_appIcon != null) return _appIcon;
            try
            {
                using var hd = System.Reflection.Assembly.GetExecutingAssembly()
                    .GetManifestResourceStream("TMPV.Assets.icon-hd.png.b64");
                if (hd != null)
                {
                    string hdB64 = new System.IO.StreamReader(hd).ReadToEnd().Trim();
                    var bmp = new BitmapImage();
                    bmp.BeginInit();
                    bmp.CacheOption = BitmapCacheOption.OnLoad;
                    bmp.StreamSource = new System.IO.MemoryStream(Convert.FromBase64String(hdB64));
                    bmp.EndInit(); bmp.Freeze();
                    _appIcon = bmp;
                    return _appIcon;
                }
                using var stream = System.Reflection.Assembly.GetExecutingAssembly()
                    .GetManifestResourceStream("TMPV.Assets.app.ico.b64");
                if (stream == null) return null;
                string b64 = new System.IO.StreamReader(stream).ReadToEnd().Trim();
                var decoder = BitmapDecoder.Create(
                    new System.IO.MemoryStream(Convert.FromBase64String(b64)),
                    BitmapCreateOptions.PreservePixelFormat, BitmapCacheOption.OnLoad);
                var frame = decoder.Frames.OrderByDescending(f => f.PixelWidth).FirstOrDefault();
                if (frame != null)
                {
                    // 多窗口共用必须冻结；原帧不能冻结时克隆一份冻结，绝不共用未冻结对象
                    if (!frame.IsFrozen)
                    {
                        if (frame.CanFreeze) frame.Freeze();
                        else { var clone = BitmapFrame.Create(frame); clone.Freeze(); frame = clone; }
                    }
                    _appIcon = frame;
                }
            }
            catch { /* 图标读不到不阻塞 */ }
            return _appIcon;
        }
    }

    // 所有窗口/提示弹窗标题字统一：加粗 15，与普通页面字体（12~13）有区别
    public const double WindowTitleFontSize = 15;
    public static readonly FontWeight WindowTitleFontWeight = FontWeights.Bold;

    /// <summary>无图标标题栏：自绘标题行只有文字+关闭叉，绝不放图标；
    /// 任务栏/Alt-Tab/预览靠 Window.Icon 的高清大图显示。圆角跟全局资源。</summary>
    public static (Border Root, TextBlock TitleText) NoIconChrome(Window window, string title, UIElement content)
    {
        window.WindowStyle = WindowStyle.None;
        window.AllowsTransparency = true;
        if (window.ResizeMode == ResizeMode.CanResize)
            System.Windows.Shell.WindowChrome.SetWindowChrome(window,
                new System.Windows.Shell.WindowChrome { CaptionHeight = 0,
                    ResizeBorderThickness = new Thickness(8), // 四边和四角都可以拖动缩放
                    GlassFrameThickness = new Thickness(0),
                    CornerRadius = new CornerRadius(0) });
        window.Background = Brushes.Transparent;
        if (AppIcon != null) window.Icon = AppIcon;
        var root = new Border { BorderThickness = new Thickness(1) };
        root.SetResourceReference(Border.BackgroundProperty, "PanelBrush");
        root.BorderBrush = Brushes.Transparent; // 隐藏边框线，保留占位布局不变
        root.SetResourceReference(Border.CornerRadiusProperty, "CornerRadius");
        var grid = new Grid();
        grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(38) });
        grid.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        var titleText = new TextBlock { Text = title, FontSize = WindowTitleFontSize,
            FontWeight = WindowTitleFontWeight,
            VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(14, 0, 0, 0) };
        var close = new Button { Content = "✕", Width = 34, Height = 32, Padding = new Thickness(0),
            HorizontalAlignment = HorizontalAlignment.Right, VerticalAlignment = VerticalAlignment.Center,
            Margin = new Thickness(0, 0, 6, 0) };
        close.Click += (_, _) => window.Close();
        var titleBar = new Grid();
        titleBar.Children.Add(titleText);
        titleBar.Children.Add(close);
        titleBar.MouseLeftButtonDown += (_, e) =>
        {
            if (e.OriginalSource is DependencyObject src)
                for (DependencyObject? o = src; o != null; o = VisualTreeHelper.GetParent(o))
                    if (o is Button) return;
            try { window.DragMove(); } catch { }
        };
        grid.Children.Add(titleBar);
        Grid.SetRow(content, 1);
        grid.Children.Add(content);
        root.Child = grid;
        return (root, titleText);
    }

    /// <summary>标题栏不放图标（自绘标题栏保证），任务栏/预览用高清大图。</summary>
    public static void HideWindowIcon(Window window)
    {
        if (AppIcon != null) window.Icon = AppIcon;
        void Apply()
        {
            IntPtr hwnd = new WindowInteropHelper(window).Handle;
            if (hwnd == IntPtr.Zero) return;
            const int GWL_EXSTYLE = -20, WS_EX_DLGMODALFRAME = 0x0001;
            long ex = GetWindowLongPtr(hwnd, GWL_EXSTYLE).ToInt64();
            SetWindowLongPtr(hwnd, GWL_EXSTYLE, new IntPtr(ex | WS_EX_DLGMODALFRAME));
            // 不清 WM_SETICON：任务栏/Alt-Tab/预览靠它显示定版图标
        }
        if (new WindowInteropHelper(window).Handle != IntPtr.Zero) Apply();
        else window.SourceInitialized += (_, _) => Apply();
    }

    public static void ApplyToAllWindows()
    {
        foreach (Window w in Application.Current.Windows) ApplyToWindow(w);
    }
}

/// <summary>主题化提示/确认框：底色、边框、文字、圆角全部跟主题，不用原生白框 MessageBox。</summary>
internal static class Dialogs
{
    public static void Show(Window? owner, string title, string message) =>
        Confirm(owner, title, message, okOnly: true);

    public static bool Confirm(Window? owner, string title, string message, bool okOnly = false)
    {
        var win = new Window
        {
            Title = title, Width = 400, SizeToContent = SizeToContent.Height,
            WindowStyle = WindowStyle.None, AllowsTransparency = true,
            Background = Brushes.Transparent, ResizeMode = ResizeMode.NoResize,
            WindowStartupLocation = owner != null
                ? WindowStartupLocation.CenterOwner : WindowStartupLocation.CenterScreen,
            ShowInTaskbar = false,
        };
        if (owner != null) win.Owner = owner;
        var root = new Border { BorderThickness = new Thickness(1), Padding = new Thickness(18) };
        root.SetResourceReference(Border.BackgroundProperty, "PanelBrush2");
        root.SetResourceReference(Border.BorderBrushProperty, "BorderBrush");
        root.SetResourceReference(Border.CornerRadiusProperty, "CornerRadius");
        var panel = new StackPanel();
        panel.Children.Add(new TextBlock { Text = title,
            FontWeight = ThemeHelper.WindowTitleFontWeight, FontSize = ThemeHelper.WindowTitleFontSize });
        panel.Children.Add(new TextBlock
        {
            Text = message, TextWrapping = TextWrapping.Wrap, Margin = new Thickness(0, 10, 0, 16),
        });
        var buttons = new StackPanel
        {
            Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right,
        };
        bool result = false;
        if (!okOnly)
        {
            var cancel = new Button { Content = L.T("取消"), Padding = new Thickness(16, 6, 16, 6), Style = (Style)Application.Current.FindResource("VisibleButton") };
            cancel.Click += (_, _) => win.Close();
            buttons.Children.Add(cancel);
        }
        var ok = new Button
        {
            Content = L.T("确定"), Padding = new Thickness(16, 6, 16, 6),
            Margin = new Thickness(8, 0, 0, 0), Foreground = Brushes.White,
        };
        ok.SetResourceReference(Button.BackgroundProperty, "AccentBrush");
        ok.Click += (_, _) => { result = true; win.Close(); };
        buttons.Children.Add(ok);
        panel.Children.Add(buttons);
        root.Child = panel;
        win.Content = root;
        win.MouseLeftButtonDown += (_, e) =>
        {
            if (e.OriginalSource is DependencyObject src)
                for (DependencyObject? o = src; o != null; o = VisualTreeHelper.GetParent(o))
                    if (o is Button) return;
            try { win.DragMove(); } catch { }
        };
        win.ShowDialog();
        return result;
    }
}
