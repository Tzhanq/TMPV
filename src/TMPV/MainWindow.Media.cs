using System.IO;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Threading;
using Microsoft.Win32;

namespace TMPV;

// 媒体详情/Tab叠加/右键菜单（partial 拆分）
public partial class MainWindow
{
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
            Title = L.T("媒体详情"), Width = 680, Height = 578, Owner = this,
            WindowStartupLocation = WindowStartupLocation.CenterOwner,
        };
        win.SetResourceReference(Window.BackgroundProperty, "PanelBrush");
        win.SetResourceReference(Window.ForegroundProperty, "TextBrush");
        // 标题栏绝不放图标：自绘标题行；任务栏预览用高清大图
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
        win.ResizeMode = ResizeMode.CanResize; win.MinWidth = 480; win.MinHeight = 360; // 四边四角可拖缩放
        win.Content = ThemeHelper.NoIconChrome(win, win.Title,
            new ScrollViewer { Content = grid, VerticalScrollBarVisibility = ScrollBarVisibility.Auto }).Root;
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
        // 退出全屏：右键菜单常驻此项，显示 ESC，全屏时可用（非全屏置灰不误点）
        var exitFs = Item("退出全屏", () => { if (_fullscreen) ToggleFullscreen(); }, gesture: "ESC");
        exitFs.IsEnabled = _fullscreen;
        items.Add(exitFs);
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
        _suppressFitUntil = DateTime.MinValue; // 旋转是明确画面操作，允许适配一次后重新锁死
        _aspectCache = VideoAspect(); UpdateWindowMinSize(); // 旋转后横/竖屏最小尺寸切换
        FitWindowToVideo(); // 旋转后宽高比互换，画面框同步适配
    }

}
