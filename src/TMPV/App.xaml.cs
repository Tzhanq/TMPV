using System.Windows;
using TMPV.Settings;

namespace TMPV;

public partial class App : Application
{
    public static AppSettings Settings { get; private set; } = new();

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        Settings = AppSettings.Load();
        var win = new MainWindow();
        win.Show();
        if (e.Args.Length > 0) win.OpenPaths(e.Args);
    }
}
