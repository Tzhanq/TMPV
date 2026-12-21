using System.IO;
using System.Windows;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using System.Windows.Media.Imaging;
using TMPV.Mpv;

namespace TMPV;

// 进度悬停预览缩略图（partial 拆分，主文件过大）
public partial class MainWindow
{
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
                    Thread.Sleep(80); // 限速，不抢播放，流畅第一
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

}
