using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Interop;
using System.Windows.Media;
using TMPV.Settings;

namespace TMPV;

public partial class App : Application
{
    public static AppSettings Settings { get; private set; } = new();

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        DispatcherUnhandledException += (_, ex) =>
        {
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

    private static int ColorRef(byte r, byte g, byte b) => r | (g << 8) | (b << 16);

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
            int caption = dark ? ColorRef(0x17, 0x18, 0x1D) : ColorRef(0xF3, 0xF4, 0xF6);
            int text = dark ? ColorRef(0xE8, 0xE8, 0xEA) : ColorRef(0x11, 0x18, 0x27);
            int border = dark ? ColorRef(0x26, 0x27, 0x2C) : ColorRef(0xE5, 0xE7, 0xEB);
            DwmSetWindowAttribute(hwnd, DwmCaptionColor, ref caption, sizeof(int));
            DwmSetWindowAttribute(hwnd, DwmTextColor, ref text, sizeof(int));
            DwmSetWindowAttribute(hwnd, DwmBorderColor, ref border, sizeof(int));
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
        panel.Children.Add(new TextBlock { Text = title, FontWeight = FontWeights.Bold, FontSize = 15 });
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
            var cancel = new Button { Content = L.T("取消"), Padding = new Thickness(16, 6, 16, 6) };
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

/// <summary>
/// 定版图标（白底蓝灰极简线条 + 蓝色播放三角 + 底部进度条，与 Assets/icon.svg 一致）
/// 运行时绘制为窗口/任务栏/关于页图标；exe 图标由构建时 tools/make-icon.ps1 生成 .ico。
/// </summary>
internal static class IconHelper
{
    private static System.Windows.Media.Imaging.RenderTargetBitmap? _cached;
    public static System.Windows.Media.Imaging.RenderTargetBitmap Create()
    {
        if (_cached != null) return _cached;
        const double scale = 256.0 / 96.0;
        double S(double v) => v * scale;
        var visual = new DrawingVisual();
        using (var dc = visual.RenderOpen())
        {
            var bg = new SolidColorBrush(Color.FromRgb(0xF8, 0xFA, 0xFC));
            var frame = new Pen(new SolidColorBrush(Color.FromRgb(0x33, 0x41, 0x55)), S(5));
            var blue = new SolidColorBrush(Color.FromRgb(0x25, 0x63, 0xEB));
            var track = new Pen(new SolidColorBrush(Color.FromRgb(0xE2, 0xE8, 0xF0)), S(7))
                { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round };
            var filled = new Pen(blue, S(7))
                { StartLineCap = PenLineCap.Round, EndLineCap = PenLineCap.Round };
            dc.DrawRoundedRectangle(bg, null, new Rect(0, 0, S(96), S(96)), S(19), S(19));
            dc.DrawRoundedRectangle(null, frame, new Rect(S(14), S(16), S(68), S(50)), S(8), S(8));
            var tri = new StreamGeometry();
            using (var ctx = tri.Open())
            {
                ctx.BeginFigure(new Point(S(42), S(30)), true, true);
                ctx.LineTo(new Point(S(62), S(41)), true, false);
                ctx.LineTo(new Point(S(42), S(52)), true, false);
            }
            dc.DrawGeometry(blue, null, tri);
            dc.DrawLine(track, new Point(S(16), S(78)), new Point(S(80), S(78)));
            dc.DrawLine(filled, new Point(S(16), S(78)), new Point(S(44), S(78)));
            dc.DrawEllipse(blue, null, new Point(S(44), S(78)), S(6), S(6));
        }
        var bmp = new System.Windows.Media.Imaging.RenderTargetBitmap(
            256, 256, 96, 96, PixelFormats.Pbgra32);
        bmp.Render(visual);
        bmp.Freeze();
        return _cached = bmp;
    }
}
