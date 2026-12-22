using System.Diagnostics;
using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Media.Imaging;
using Microsoft.Win32;
using TMPV.Settings;

namespace TMPV;

/// <summary>设置：六页固定大小，右边滚动条，开关两列，快捷键多小框。</summary>
public sealed class SettingsWindow : Window
{
    private readonly AppSettings _s = App.Settings;
    private readonly MainWindow _main;
    private readonly StackPanel _content = new() { Margin = new Thickness(16, 6, 16, 14) };
    private readonly List<Button> _navButtons = new();
    private string _page = "外观";
    private Button? _restoreBtn, _cancelBtn, _saveBtn;
    private TextBlock? _titleText; // 自绘无图标标题栏文字
    private readonly string _snapshot = System.Text.Json.JsonSerializer.Serialize(App.Settings);

    public SettingsWindow(MainWindow main)
    {
        _main = main;
        Title = L.English ? "TMPV Settings" : "TMPV 设置";
        Width = 780; Height = 598;                 // 默认大小（含自绘无图标标题栏 38），可调节
        MinWidth = 520; MinHeight = 400;
        ResizeMode = ResizeMode.CanResize; // 可拖边调节大小，调小等比例缩小（Viewbox）
        WindowStartupLocation = WindowStartupLocation.CenterOwner;
        SetResourceReference(Window.BackgroundProperty, "PanelBrush");
        SetResourceReference(Window.ForegroundProperty, "TextBrush");
        ThemeHelper.ApplyToWindow(this); // 边框跟黑白主题
        // 标题栏绝不放图标：自绘标题行只有文字+关闭叉；任务栏预览用高清大图

        var root = new Grid();
        root.RowDefinitions.Add(new RowDefinition { Height = new GridLength(1, GridUnitType.Star) });
        root.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
        var body = new Grid();
        body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(110) });
        body.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });

        var nav = new StackPanel { Margin = new Thickness(8, 12, 8, 8) };
        foreach (string page in new[] { "外观", "播放", "快捷键", "鼠标", "导出", "关于" })
        {
            string captured = page;
            var btn = new Button { Content = L.T(page), Tag = page, HorizontalContentAlignment = HorizontalAlignment.Left,
                Padding = new Thickness(12, 8, 12, 8), Margin = new Thickness(0, 0, 0, 4) };
            btn.Click += (_, _) => ShowPage(captured);
            _navButtons.Add(btn);
            nav.Children.Add(btn);
        }
        body.Children.Add(nav);

        var scroll = new ScrollViewer
        {
            Content = _content,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto, // 放不下右边滚动
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        };
        Grid.SetColumn(scroll, 1);
        body.Children.Add(scroll);
        root.Children.Add(body);

        var footer = new StackPanel { Orientation = Orientation.Horizontal,
            HorizontalAlignment = HorizontalAlignment.Right, Margin = new Thickness(12) };
        var restore = _restoreBtn = Visible(new Button { Content = L.T("恢复默认"), Padding = new Thickness(14, 6, 14, 6) });
        restore.Click += (_, _) =>
        {
            var keepRecent = _s.RecentFiles; var keepResume = _s.ResumePositions;
            var fresh = new AppSettings();
            foreach (var prop in typeof(AppSettings).GetProperties())
                if (prop.CanWrite) prop.SetValue(_s, prop.GetValue(fresh));
            _s.RecentFiles = keepRecent; _s.ResumePositions = keepResume;
            _s.Save(); L.Set(_s.Language); _main.ApplyTheme(); _main.ApplyLanguage(); RefreshChrome();
            ShowPage(_page);
        };
        var cancel = _cancelBtn = Visible(new Button { Content = L.T("取消"), Padding = new Thickness(14, 6, 14, 6), Margin = new Thickness(8, 0, 0, 0) });
        cancel.Click += (_, _) =>
        {
            // 取消 = 还原打开设置前的全部设置
            var old = System.Text.Json.JsonSerializer.Deserialize<AppSettings>(_snapshot);
            if (old != null)
            {
                foreach (var prop in typeof(AppSettings).GetProperties())
                    if (prop.CanWrite) prop.SetValue(_s, prop.GetValue(old));
                _s.Save(); L.Set(_s.Language); _main.ApplyTheme(); _main.ApplyLanguage();
            }
            Close();
        };
        var save = _saveBtn = new Button { Content = L.T("保存"), Padding = new Thickness(14, 6, 14, 6), Margin = new Thickness(8, 0, 0, 0),
            Foreground = Brushes.White };
        save.SetResourceReference(Button.BackgroundProperty, "AccentBrush");
        save.Click += (_, _) => { _s.Save(); Close(); }; // 设置均已即时生效，保存不再全量重刷主题卡一下
        footer.Children.Add(restore); footer.Children.Add(cancel); footer.Children.Add(save);
        Grid.SetRow(footer, 1);
        root.Children.Add(footer);
        var chrome = ThemeHelper.NoIconChrome(this, Title, root);
        _titleText = chrome.TitleText;
        chrome.Root.Width = 780; chrome.Root.Height = 598; // 设计尺寸
        // 调小窗口整体等比例缩小；页内放不下仍有右边滚动条（ScrollViewer Auto）
        Content = new Viewbox { Stretch = Stretch.Uniform,
            StretchDirection = StretchDirection.Both, Child = chrome.Root };
        System.Windows.Shell.WindowChrome.SetWindowChrome(this,
            new System.Windows.Shell.WindowChrome { CaptionHeight = 0,
                ResizeBorderThickness = new Thickness(8), // 四边四角都可拖缩放
                GlassFrameThickness = new Thickness(0),
                CornerRadius = new CornerRadius(0) });
        ShowPage("外观");
    }

    /// <summary>文字按钮常态边框+底色，一眼看出可点击。</summary>
    private static Button Visible(Button b)
    {
        b.Style = (Style)Application.Current.FindResource("VisibleButton");
        return b;
    }

    private void ShowPage(string page)
    {
        _page = page;
        foreach (var b in _navButtons)
        {
            bool selected = (string)b.Tag == page;
            if (selected) b.SetResourceReference(Button.BackgroundProperty, "HoverBrush");
            else b.SetResourceReference(Button.BackgroundProperty, "PanelBrush2");
            b.SetResourceReference(Button.BorderBrushProperty, "BorderBrush");
            b.BorderThickness = new Thickness(1);
            b.SetResourceReference(Button.ForegroundProperty, selected ? "AccentBrush" : "TextBrush");
        }
        _content.Children.Clear();
        switch (page)
        {
            case "外观": BuildAppearance(); break;
            case "播放": BuildPlayback(); break;
            case "快捷键": BuildShortcuts(); break;
            case "鼠标": BuildMouse(); break;
            case "导出": BuildExport(); break;
            case "关于": BuildAbout(); break;
        }
    }

    /// <summary>语言切换后即时刷新设置窗外框文字（导航/底栏/标题）并重建当前页。</summary>
    internal void RefreshChrome()
    {
        Title = L.English ? "TMPV Settings" : "TMPV 设置";
        if (_titleText != null) _titleText.Text = Title;
        foreach (var b in _navButtons) b.Content = L.T((string)b.Tag);
        if (_restoreBtn != null) _restoreBtn.Content = L.T("恢复默认");
        if (_cancelBtn != null) _cancelBtn.Content = L.T("取消");
        if (_saveBtn != null) _saveBtn.Content = L.T("保存");
        ShowPage(_page);
    }

    private void Group(string title)
    {
        var head = new TextBlock
        {
            Text = L.T(title), FontWeight = FontWeights.Bold, Margin = new Thickness(0, 14, 0, 6),
        };
        head.SetResourceReference(TextBlock.ForegroundProperty, "AccentBrush");
        _content.Children.Add(head);
    }

    private void Note(string text)
    {
        var note = new TextBlock
        {
            Text = L.T(text), TextWrapping = TextWrapping.Wrap, FontSize = 11,
            Margin = new Thickness(0, 8, 0, 0),
        };
        note.SetResourceReference(TextBlock.ForegroundProperty, "MutedBrush");
        _content.Children.Add(note);
    }

    private void Row(string label, UIElement control)
    {
        var grid = new Grid { Margin = new Thickness(0, 5, 0, 5) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(120) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.Children.Add(new TextBlock { Text = L.T(label), VerticalAlignment = VerticalAlignment.Center });
        Grid.SetColumn(control, 1);
        grid.Children.Add(control);
        _content.Children.Add(grid);
    }

    /// <summary>两列排布：一行放两组「标签+控件」，减少空白。标签窄、控件贴合。</summary>
    private void Row2(params (string Label, UIElement Control)[] cells)
    {
        var grid = new Grid { Margin = new Thickness(0, 5, 0, 5) };
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        for (int i = 0; i < cells.Length; i++)
        {
            var cell = new Grid { Margin = new Thickness(0, 0, i == 0 ? 18 : 0, 0) };
            cell.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(120) }); // 与单行 Row 标签列同宽，所有框左边缘对齐
            cell.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            cell.Children.Add(new TextBlock { Text = L.T(cells[i].Label), VerticalAlignment = VerticalAlignment.Center });
            Grid.SetColumn(cells[i].Control, 1);
            cell.Children.Add(cells[i].Control);
            Grid.SetColumn(cell, i);
            grid.Children.Add(cell);
        }
        _content.Children.Add(grid);
    }

    private sealed class Opt
    {
        public required string Value { get; init; }
        public string? Display { get; init; }
        public override string ToString() => Display ?? L.T(Value); // 显示随语言/真实设备名，保存值不变
    }

    /// <summary>音频输出设备：显示真实设备名（description），保存 mpv name；
    /// 去掉重复 auto、wasapi/{GUID}、openal 等内部名，有几个真实设备显示几个。</summary>
    private ComboBox AudioDeviceCombo()
    {
        var items = new List<Opt> { new() { Value = "auto", Display = L.T("系统默认输出") } };
        var seen = new HashSet<string>(StringComparer.OrdinalIgnoreCase);
        var json = _main.Player.GetJson("audio-device-list");
        var entries = new List<(string Name, string Desc)>();
        if (json != null)
            foreach (var d in json.Value.EnumerateArray())
            {
                string name = d.TryGetProperty("name", out var n) ? n.GetString() ?? "" : "";
                string desc = d.TryGetProperty("description", out var de) ? de.GetString() ?? "" : "";
                if (name.Length > 0) entries.Add((name, desc.Trim()));
            }
        bool hasWasapi = entries.Any(e => e.Name.StartsWith("wasapi/", StringComparison.OrdinalIgnoreCase));
        // wasapi 是 Windows 真实设备优先；有 wasapi 时丢弃 openal 等重复后端
        foreach (var (name, desc) in entries.OrderByDescending(e =>
                     e.Name.StartsWith("wasapi/", StringComparison.OrdinalIgnoreCase)))
        {
            if (name.Equals("auto", StringComparison.OrdinalIgnoreCase)) continue; // 已有默认项，不重复
            if (hasWasapi && name.StartsWith("openal", StringComparison.OrdinalIgnoreCase)) continue;
            string display = desc.Length > 0 ? desc : name;
            // description 仍是内部名时不展示该条（无真实名不冒充设备）
            if (display.Contains('{') || display.StartsWith("wasapi/", StringComparison.OrdinalIgnoreCase) ||
                display.StartsWith("openal", StringComparison.OrdinalIgnoreCase)) continue;
            if (!seen.Add(display)) continue; // 同一真实设备只显示一次
            items.Add(new Opt { Value = name, Display = display });
        }
        var combo = new ComboBox { ItemsSource = items, Width = 280, HorizontalAlignment = HorizontalAlignment.Left };
        combo.SelectedItem = items.FirstOrDefault(o => o.Value == _s.AudioDevice) ?? items[0];
        if (combo.SelectedItem is Opt sel && sel.Value != _s.AudioDevice)
        {
            _s.AudioDevice = sel.Value; _s.Save(); // 保存的设备已不存在，回落系统默认
            _main.Player.SetString("audio-device", sel.Value);
        }
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is Opt o)
            {
                _s.AudioDevice = o.Value; _s.Save();
                _main.Player.SetString("audio-device", o.Value); // 选中实际生效
            }
        };
        return combo;
    }

    private ComboBox Combo(string[] options, string current, Action<string> onChange, double width = 160)
    {
        // 选项框贴合内容宽度，不拉满整行；显示文字翻译，内部值保持中文键
        var items = options.Select(o => new Opt { Value = o }).ToList();
        var combo = new ComboBox { ItemsSource = items,
            Width = width, HorizontalAlignment = HorizontalAlignment.Left };
        combo.SelectedItem = items.FirstOrDefault(o => o.Value == current) ?? items.FirstOrDefault();
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is Opt o) { onChange(o.Value); _s.Save(); }
        };
        return combo;
    }

    private CheckBox Toggle(bool value, Action<bool> onChange) => new CheckBox
    {
        IsChecked = value,
        VerticalAlignment = VerticalAlignment.Center,
    }.Also(cb => cb.Click += (_, _) => { onChange(cb.IsChecked == true); _s.Save(); });

    private void BuildAppearance()
    {
        Group("主题");
        Row2(("语言 / Language", Combo(new[] { "中文", "English" }, _s.Language,
                v => { _s.Language = v; L.Set(v); _main.ApplyLanguage(); RefreshChrome(); }, width: 160)),
             ("主题模式", Combo(new[] { "白天", "夜晚", "跟随系统" }, _s.ThemeMode,
                v => { _s.ThemeMode = v; _main.ApplyTheme(); }, width: 160)));
        var colors = new StackPanel { Orientation = Orientation.Horizontal };
        foreach (string hex in new[] { "#3B82F6", "#F97316", "#22C55E", "#A855F7", "#EF4444", "#14B8A6", "#EC4899" })
        {
            string captured = hex;
            var swatchBrush = new SolidColorBrush((Color)ColorConverter.ConvertFromString(hex));
            swatchBrush.Freeze(); // 色块刷子冻结，页面重建/跨上下文共用安全
            var swatch = new Button { Width = 24, Height = 24, Margin = new Thickness(0, 0, 8, 0),
                Padding = new Thickness(0), Background = swatchBrush };
            swatch.Click += (_, _) => { _s.AccentColor = captured; _s.Save(); _main.ApplyTheme(); };
            colors.Children.Add(swatch);
        }
        var custom = new TextBox { Text = _s.AccentColor, Width = 86, ToolTip = L.T("自定义颜色，如 #3B82F6，回车应用") };
        custom.KeyDown += (_, e) =>
        {
            if (e.Key != Key.Enter) return;
            try
            {
                _ = (Color)ColorConverter.ConvertFromString(custom.Text);
                _s.AccentColor = custom.Text; _s.Save(); _main.ApplyTheme();
            }
            catch { custom.Text = _s.AccentColor; }
        };
        colors.Children.Add(custom);
        Row("主题颜色", colors);
        var opacityRow = new StackPanel { Orientation = Orientation.Horizontal, VerticalAlignment = VerticalAlignment.Center };
        var opacitySlider = new Slider { Minimum = 20, Maximum = 100, Width = 180,
            Value = Math.Clamp(_s.FrameOpacity, 0.2, 1.0) * 100, VerticalAlignment = VerticalAlignment.Center };
        var opacityText = new TextBlock { Text = $"{opacitySlider.Value:0}%", Margin = new Thickness(10, 0, 0, 0),
            VerticalAlignment = VerticalAlignment.Center, Width = 44 };
        // 拖动流畅根治：拖动中只更新数值 + 原地改刷子 alpha（轻量路径），
        // 绝不写盘 Save（JSON 全量序列化+落盘）、绝不换资源刷子全树失效、
        // 绝不防抖排队等 90ms 才动。松手才保存一次；保存后再拖同样跟手。
        bool opacityDirty = false;
        opacitySlider.ValueChanged += (_, _) =>
        {
            double v = Math.Round(opacitySlider.Value);
            if (Math.Abs(_s.FrameOpacity * 100 - v) < 0.5) return; // 同一整数百分比不重复应用
            _s.FrameOpacity = v / 100.0;
            opacityText.Text = $"{v:0}%";
            opacityDirty = true;
            _main.ApplyTheme(light: true);
        };
        void SaveOpacity()
        {
            if (!opacityDirty) return;
            opacityDirty = false;
            _s.Save();
        }
        opacitySlider.PreviewMouseUp += (_, _) => SaveOpacity();
        opacitySlider.LostMouseCapture += (_, _) => SaveOpacity();
        opacitySlider.LostKeyboardFocus += (_, _) => SaveOpacity();
        opacityRow.Children.Add(opacitySlider); opacityRow.Children.Add(opacityText);
        Row("整体透明度", opacityRow);
        Note("注：整体透明度含顶栏、底栏、播放列表与中间视频画面同步透明；文字信息透明度不改变。");

        Group("背景图片（皮肤）");
        var bgRow = new StackPanel { Orientation = Orientation.Horizontal };
        var pick = Visible(new Button { Content = L.T("选择图片"), Margin = new Thickness(0, 0, 8, 0) });
        pick.Click += (_, _) =>
        {
            var dlg = new OpenFileDialog { Filter = L.T("图片|*.jpg;*.jpeg;*.png;*.bmp;*.webp") };
            if (dlg.ShowDialog() == true)
            {
                _s.BackgroundImage = dlg.FileName; _s.Save(); _main.ApplyTheme();
            }
        };
        var clear = Visible(new Button { Content = L.T("清除背景") });
        clear.Click += (_, _) => { _s.BackgroundImage = ""; _s.Save(); _main.ApplyTheme(); };
        bgRow.Children.Add(pick); bgRow.Children.Add(clear);
        Row("背景图片", bgRow);
        Note("注：背景图片文件过大可能影响界面流畅度，建议选用尺寸适中的图片。清除背景图片后将恢复纯色主题，运行速度最佳。");

        Group("界面与窗口");
        Row2(("UI 样式", Combo(new[] { "Win11圆角", "Win10方角" }, _s.UiStyle,
                v => { _s.UiStyle = v; _main.ApplyTheme(); }, width: 160)),
             ("窗口位置", Combo(new[] { "绝对居中", "恢复上次位置" }, _s.WindowPosition,
                v => _s.WindowPosition = v, width: 160)));
        // UI 样式预览卡：圆角/方角各一张，点选即切换
        var previews = new StackPanel { Orientation = Orientation.Horizontal };
        foreach (var (label, radius) in new[] { ("Win11圆角", 10.0), ("Win10方角", 0.0) })
        {
            string captured = label;
            var card = new Border
            {
                Width = 110, Height = 54, Margin = new Thickness(0, 0, 12, 0),
                BorderThickness = new Thickness(1), CornerRadius = new CornerRadius(radius),
                Cursor = System.Windows.Input.Cursors.Hand,
                Child = new TextBlock { Text = L.T(label), HorizontalAlignment = HorizontalAlignment.Center,
                    VerticalAlignment = VerticalAlignment.Center },
            };
            card.SetResourceReference(Border.BackgroundProperty, "PanelBrush2");
            card.SetResourceReference(Border.BorderBrushProperty,
                _s.UiStyle == label ? "AccentBrush" : "BorderBrush");
            card.MouseLeftButtonUp += (_, _) =>
            {
                _s.UiStyle = captured; _s.Save(); _main.ApplyTheme(); ShowPage("外观");
            };
            previews.Children.Add(card);
        }
        Row("样式预览", previews);
    }

    private TextBox NumberBox(double value, Action<double> onChange, double min = 0.1, double max = 16)
    {
        var box = new TextBox { Text = value.ToString("0.##"), Width = 90,
            HorizontalAlignment = HorizontalAlignment.Left };
        box.LostFocus += (_, _) =>
        {
            if (double.TryParse(box.Text, out double v))
            {
                v = Math.Clamp(v, min, max);
                box.Text = v.ToString("0.##");
                onChange(v); _s.Save();
            }
            else box.Text = value.ToString("0.##");
        };
        return box;
    }

    private void BuildPlayback()
    {
        Group("倍速");
        Row2(("常规倍速", NumberBox(_s.RegularSpeed, v => _main.SetRegularSpeed(v))),
             ("长按倍速", NumberBox(_s.LongPressSpeed, v => _main.SetLongPressSpeed(v))));
        Row("长按触发时间（秒）", NumberBox(_s.LongPressSeconds, v => _s.LongPressSeconds = v, 0.05, 2));
        Group("播放方式");
        Row2(("播放模式", Combo(new[] { "顺序播放", "列表循环", "单曲循环", "播完暂停" }, _s.PlayMode,
                v => _s.PlayMode = v, width: 160)),
             ("打开方式", Combo(new[] { "单个窗口", "多个窗口" }, _s.OpenMode, v => _s.OpenMode = v, width: 160)));
        Row("音频输出设备", AudioDeviceCombo());

        Group("记录与提示");
        // 开关三列，减少空白，尽量一页放下
        var grid = new Grid();
        for (int c = 0; c < 3; c++)
            grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var toggles = new (string Label, bool Value, Action<bool> Set)[]
        {
            ("记住位置续播", _s.ResumePosition, v => _s.ResumePosition = v),
            ("最近播放列表", _s.RecentEnabled, v => _s.RecentEnabled = v),
            ("记住音量与倍速", _s.RememberVolumeSpeed, v => _s.RememberVolumeSpeed = v),
            ("同名字幕自动加载", _s.SameNameSubtitle, v => _s.SameNameSubtitle = v),
            ("播放时防止休眠", _s.PreventSleep, v => _s.PreventSleep = v),
            ("键盘媒体键", _s.MediaKeys, v => _s.MediaKeys = v),
            ("键盘行为提示", _s.KeyboardPrompt, v => _s.KeyboardPrompt = v),
            ("画面比例跟随视频", _s.FitWindowToVideo, v => _s.FitWindowToVideo = v),
            ("最小化遮挡画面", _s.MinimizeCover, v => _s.MinimizeCover = v),
        };
        for (int i = 0; i < toggles.Length; i++)
        {
            int row = i / 3, col = i % 3;
            while (grid.RowDefinitions.Count <= row)
                grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            var item = new Grid { Margin = new Thickness(0, 6, 14, 6) };
            item.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            item.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
            item.Children.Add(new TextBlock { Text = L.T(toggles[i].Label), VerticalAlignment = VerticalAlignment.Center, TextWrapping = TextWrapping.Wrap });
            var toggle = Toggle(toggles[i].Value, toggles[i].Set);
            Grid.SetColumn(toggle, 1);
            item.Children.Add(toggle);
            Grid.SetRow(item, row); Grid.SetColumn(item, col);
            grid.Children.Add(item);
        }
        _content.Children.Add(grid);
        Note("注：画面比例跟随视频开启时，窗口按视频比例等比例缩放，横屏/竖屏不留多余黑边。");
        Note("注：最小化遮挡画面开启时，最小化再打开先显示主题色遮挡画面，点播放恢复视频；关闭时直接显示视频。");

        Group("系统");
        var assoc = Visible(new Button { Content = L.T("设为默认播放器"), HorizontalAlignment = HorizontalAlignment.Left });
        assoc.Click += (_, _) =>
        {
            RegisterFileAssociation();
            Process.Start(new ProcessStartInfo("ms-settings:defaultapps") { UseShellExecute = true });
        };
        Row("文件关联", assoc);
        Note("注：点击后将打开 Windows「默认应用」页面，由用户完成最后一步确认。");
    }

    private void BuildShortcuts()
    {
        // 两列，字号缩小；一个功能多个小框，冲突飘红
        var grid = new Grid();
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        grid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        var actions = _s.Shortcuts.Keys.ToList();
        var counts = _s.Shortcuts.Values.SelectMany(v => v)
            .GroupBy(b => b).ToDictionary(g => g.Key, g => g.Count());
        for (int i = 0; i < actions.Count; i++)
        {
            int row = i / 2, col = i % 2;
            while (grid.RowDefinitions.Count <= row)
                grid.RowDefinitions.Add(new RowDefinition { Height = GridLength.Auto });
            string action = actions[i];
            // 对齐跟后面的框对齐、不跟前面字对齐：标签一列、键框一列，
            // 换行只在键框列内换，换行后框左边缘与第一行框左边缘对齐
            var item = new Grid { Margin = new Thickness(0, 5, 16, 5) };
            item.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(80) });
            item.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
            var label = new TextBlock { Text = L.T(action), FontSize = 11,
                VerticalAlignment = VerticalAlignment.Center };
            item.Children.Add(label);
            var chips = new WrapPanel { Orientation = Orientation.Horizontal,
                VerticalAlignment = VerticalAlignment.Center };
            Grid.SetColumn(chips, 1);
            item.Children.Add(chips);
            foreach (string binding in _s.Shortcuts[action].ToList())
            {
                string captured = binding;
                bool conflict = counts.GetValueOrDefault(binding) > 1;
                string display = binding.Replace("OemOpenBrackets", "[").Replace("OemCloseBrackets", "]")
                    .Replace("OemComma", ",").Replace("OemPeriod", ".");
                bool singleKey = !binding.Contains('+');
                var chip = new Button { Content = display, FontSize = 11,
                    Width = singleKey ? 58 : double.NaN, MinWidth = 58, // 单键框全部同宽且放得下 Space/Left/Right 不截断
                    HorizontalContentAlignment = HorizontalAlignment.Center, // 字在框里居中
                    VerticalContentAlignment = VerticalAlignment.Center,
                    Padding = new Thickness(7, 3, 7, 3), BorderThickness = new Thickness(1), Margin = new Thickness(0, 2, 6, 2), // 键框与删除×拉开间距不挤
                    ToolTip = conflict ? L.T("快捷键冲突，可自行修改或保留。点击重新录制") : L.T("点击重新录制") };
                if (conflict) { chip.BorderBrush = Brushes.Red; chip.Foreground = Brushes.Red; }
                else chip.SetResourceReference(Button.BorderBrushProperty, "BorderBrush");
                chip.Click += (_, _) => RecordBinding(action, captured);
                chips.Children.Add(chip);
                var del = Visible(new Button { Content = "✕", FontSize = 11,
                    Margin = new Thickness(0, 0, 8, 0), Padding = new Thickness(4, 3, 4, 3), MinWidth = 24,
                    ToolTip = L.T("删除此绑定") });
                del.Click += (_, _) =>
                {
                    _s.Shortcuts[action].Remove(captured);
                    _s.Save(); ShowPage("快捷键");
                };
                chips.Children.Add(del);
            }
            var add = Visible(new Button { Content = L.T("+添加"), FontSize = 11, Padding = new Thickness(6, 3, 6, 3), MinWidth = 0 });
            add.SetResourceReference(Button.ForegroundProperty, "AccentBrush");
            add.Click += (_, _) => RecordBinding(action, null);
            chips.Children.Add(add);
            Grid.SetRow(item, row); Grid.SetColumn(item, col);
            grid.Children.Add(item);
        }
        _content.Children.Add(grid);
        Note("注：快捷键仅在 TMPV 窗口内生效。单键单独触发；组合键须同时按下；多个小框任意一个单独触发。冲突项标红提示，可自行修改或保留。右键小框删除该绑定。");
    }

    private void RecordBinding(string action, string? replace)
    {
        var win = new Window { Title = L.T("录制快捷键"), Width = 320, Height = 178, MinWidth = 260, MinHeight = 140,
            ResizeMode = ResizeMode.CanResize, Owner = this,
            WindowStartupLocation = WindowStartupLocation.CenterOwner };
        win.SetResourceReference(Window.BackgroundProperty, "PanelBrush");
        win.SetResourceReference(Window.ForegroundProperty, "TextBrush");
        ThemeHelper.ApplyToWindow(win);
        win.Content = ThemeHelper.NoIconChrome(win, win.Title, new TextBlock { Text = L.English ? $"Press a new key for \"{L.T(action)}\"..." : $"为「{action}」按下新按键…", FontSize = 15,
            HorizontalAlignment = HorizontalAlignment.Center, VerticalAlignment = VerticalAlignment.Center }).Root;
        win.PreviewKeyDown += (_, e) =>
        {
            if (e.Key == Key.Escape) { win.Close(); return; } // Esc 取消录制
            if (e.Key is Key.LeftCtrl or Key.RightCtrl or Key.LeftShift or Key.RightShift
                or Key.LeftAlt or Key.RightAlt or Key.LWin or Key.RWin) return;
            string binding = _main.BindingOf(e.Key, Keyboard.Modifiers);
            if (replace != null) _s.Shortcuts[action].Remove(replace);
            if (!_s.Shortcuts[action].Contains(binding)) _s.Shortcuts[action].Add(binding);
            _s.Save();
            win.Close();
            ShowPage("快捷键");
        };
        win.ShowDialog();
    }

    private void BuildMouse()
    {
        string[] clickActions = { "无动作", "暂停/播放", "全屏播放", "无边框（只展示视频）", "打开菜单", "静音", "上一个视频", "下一个视频" };
        Group("画面点击");
        Row2(("左键单击", Combo(clickActions, _s.MouseLeftClick, v => _s.MouseLeftClick = v, width: 160)),
             ("左键双击", Combo(clickActions, _s.MouseLeftDouble, v => _s.MouseLeftDouble = v, width: 160)));
        Row2(("右键单击", Combo(clickActions, _s.MouseRightClick, v => _s.MouseRightClick = v, width: 160)),
             ("右键双击", Combo(clickActions, _s.MouseRightDouble, v => _s.MouseRightDouble = v, width: 160)));
        Row("中键单击", Combo(clickActions, _s.MouseMiddleClick, v => _s.MouseMiddleClick = v));
        Note("注：中键单击画面进入/退出无边框（只展示视频，窗口大小位置不变）；右键松开打开菜单，再右键关闭菜单。");
        Group("鼠标侧键");
        Row2(("后侧键", Combo(clickActions, _s.MouseSideBack, v => _s.MouseSideBack = v, width: 160)),
             ("前侧键", Combo(clickActions, _s.MouseSideForward, v => _s.MouseSideForward = v, width: 160)));
        Group("滚轮组合");
        string[] wheel = { "无动作", "画面缩放", "音量大小" };
        Row2(("滚轮", Combo(wheel, _s.WheelPlain, v => _s.WheelPlain = v, width: 160)),
             ("Ctrl + 滚轮", Combo(wheel, _s.WheelCtrl, v => _s.WheelCtrl = v, width: 160)));
        Row2(("Shift + 滚轮", Combo(wheel, _s.WheelShift, v => _s.WheelShift = v, width: 160)),
             ("Alt + 滚轮", Combo(wheel, _s.WheelAlt, v => _s.WheelAlt = v, width: 160)));
    }

    private void BuildExport()
    {
        Group("导出当前帧");
        var folderRow = new StackPanel { Orientation = Orientation.Horizontal };
        // 显示当前机器实际桌面路径；保存时等于桌面归一为空（万能默认，不写死绝对路径）
        var box = new TextBox { Text = _s.EffectiveExportFolder, Width = 280 };
        box.LostFocus += (_, _) =>
        {
            _s.ExportFolder = AppSettings.NormalizeExportFolder(box.Text);
            box.Text = _s.EffectiveExportFolder; _s.Save();
        };
        var pick = Visible(new Button { Content = L.T("选择文件夹"), Margin = new Thickness(8, 0, 0, 0) });
        pick.Click += (_, _) =>
        {
            var dlg = new OpenFolderDialog();
            if (dlg.ShowDialog() == true)
            {
                _s.ExportFolder = AppSettings.NormalizeExportFolder(dlg.FolderName);
                box.Text = _s.EffectiveExportFolder;
                _s.Save();
            }
        };
        folderRow.Children.Add(box); folderRow.Children.Add(pick);
        Row("保存位置", folderRow);
        Row("图片格式", Combo(new[] { "PNG", "JPG" }, _s.ExportFormat, v => _s.ExportFormat = v, width: 280));
        Note("注：导出默认保存到当前用户桌面，可在上方改保存位置。");
        Note("注：导出与复制均按视频原始分辨率及画质处理，不按窗口缩放尺寸处理。文件名按「视频名_时间点」自动生成，不覆盖已有文件。");
    }

    // 注册 TMPV 为视频打开方式（最终默认由用户在 Windows 页确认）
    private static void RegisterFileAssociation()
    {
        try
        {
            string exe = Process.GetCurrentProcess().MainModule?.FileName ?? "";
            if (string.IsNullOrEmpty(exe)) return;
            using var prog = Registry.CurrentUser.CreateSubKey(@"Software\Classes\TMPV.Video");
            prog.SetValue("", "TMPV 视频");
            using var defIcon = prog.CreateSubKey("DefaultIcon");
            defIcon.SetValue("", $"\"{exe}\",0"); // 视频文件图标用 exe 定版图标
            using var cmd = prog.CreateSubKey(@"shell\open\command");
            cmd.SetValue("", $"\"{exe}\" \"%1\"");
            using var caps = Registry.CurrentUser.CreateSubKey(
                @"Software\TMPV\Capabilities\FileAssociations");
            foreach (string ext in new[] { ".mp4", ".mkv", ".avi", ".mov", ".wmv", ".flv", ".webm", ".m4v", ".ts", ".mpg", ".mpeg", ".rmvb" })
                caps.SetValue(ext, "TMPV.Video");
            using var reg = Registry.CurrentUser.CreateSubKey(@"Software\RegisteredApplications");
            reg.SetValue("TMPV", @"Software\TMPV\Capabilities");
        }
        catch { /* 注册失败仍打开 Windows 页 */ }
    }

    private Image? _aboutIcon;
    private void BuildAbout()
    {
        _aboutIcon = null;
        // 关于页可以放定版图标（其他窗口仍不放窗口图标）
        try
        {
            using var stream = System.Reflection.Assembly.GetExecutingAssembly()
                .GetManifestResourceStream("TMPV.Assets.icon-hd.png.b64");
            if (stream != null)
            {
                string b64 = new StreamReader(stream).ReadToEnd().Trim();
                var img = new BitmapImage();
                img.BeginInit();
                img.CacheOption = BitmapCacheOption.OnLoad;
                img.StreamSource = new MemoryStream(Convert.FromBase64String(b64));
                img.EndInit(); img.Freeze();
                _aboutIcon = new Image { Source = img, Width = 96, Height = 96,
                    VerticalAlignment = VerticalAlignment.Top };
            }
        }
        catch { /* 图标读不到不阻塞关于页 */ }
        var title = new TextBlock { Text = L.T("TMPV · 版本 1.0 · 基于 MPV 的定制播放器"),
            FontWeight = FontWeights.Bold, FontSize = 15, TextWrapping = TextWrapping.Wrap };
        var texts = new StackPanel { Margin = new Thickness(16, 4, 0, 0) };
        texts.Children.Add(title);
        foreach (string line in new[]
                 {
                     "实现抖音、B站长按倍速播放控制效果 · 视频画面快捷键截图保存到粘贴板，可以直接粘贴 · 双倍速长按 · 音量扩增到 500",
                     "基于 MPV 的定制播放器，实现抖音、B站长按倍速播放控制效果，视频画面快捷键截图保存到粘贴板、可以直接粘贴，快、流畅、迅速。",
                 })
        {
            var t = new TextBlock { Text = L.T(line), TextWrapping = TextWrapping.Wrap,
                FontSize = 11, Margin = new Thickness(0, 8, 0, 0) };
            t.SetResourceReference(TextBlock.ForegroundProperty, "MutedBrush");
            texts.Children.Add(t);
        }
        var repoLink = new TextBlock
        {
            Text = L.T("GitHub 仓库") + "：github.com/Tzhanq/TMPV",
            FontSize = 12, Margin = new Thickness(0, 12, 0, 0),
            TextDecorations = TextDecorations.Underline,
            Cursor = System.Windows.Input.Cursors.Hand,
            ToolTip = "https://github.com/Tzhanq/TMPV",
        };
        repoLink.SetResourceReference(TextBlock.ForegroundProperty, "AccentBrush");
        repoLink.MouseLeftButtonUp += (_, _) =>
            Process.Start(new ProcessStartInfo("https://github.com/Tzhanq/TMPV") { UseShellExecute = true });
        texts.Children.Add(repoLink);
        var aboutGrid = new Grid { Margin = new Thickness(0, 10, 0, 0) };
        aboutGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        aboutGrid.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        if (_aboutIcon != null) aboutGrid.Children.Add(_aboutIcon);
        Grid.SetColumn(texts, 1);
        aboutGrid.Children.Add(texts);
        _content.Children.Add(aboutGrid);
    }
}

internal static class FluentExtensions
{
    public static T Also<T>(this T value, Action<T> action) { action(value); return value; }
}
