using System.Runtime.InteropServices;
using System.Text;
using System.Text.Json;

namespace TMPV.Mpv;

/// <summary>
/// libmpv 的最小 P/Invoke 封装。解码、硬解、倍速、逐帧、AB、字幕/音轨、
/// 旋转、缩放、截图等全部直接用 MPV 原生能力，不重写。
/// 需要 libmpv-2.dll 与 TMPV.exe 放在同一目录（见 README）。
/// </summary>
public sealed class MpvPlayer : IDisposable
{
    private const string Dll = "libmpv-2.dll";
    private IntPtr _handle;
    private Thread? _eventThread;
    private volatile bool _disposed;

    public event Action<string>? FileLoaded;
    public event Action<string>? PlaybackError;
    public event Action? EndOfFile;

    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr mpv_create();
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern int mpv_initialize(IntPtr ctx);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern void mpv_terminate_destroy(IntPtr ctx);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    private static extern int mpv_set_option_string(IntPtr ctx, string name, string value);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    private static extern int mpv_set_property_string(IntPtr ctx, string name, string value);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    private static extern IntPtr mpv_get_property_string(IntPtr ctx, string name);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern void mpv_free(IntPtr data);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl, CharSet = CharSet.Ansi)]
    private static extern int mpv_command_string(IntPtr ctx, string args);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern IntPtr mpv_wait_event(IntPtr ctx, double timeout);
    [DllImport(Dll, CallingConvention = CallingConvention.Cdecl)]
    private static extern void mpv_wakeup(IntPtr ctx);

    [StructLayout(LayoutKind.Sequential)]
    private struct MpvEvent
    {
        public int EventId;
        public int Error;
        public ulong ReplyUserdata;
        public IntPtr Data;
    }

    // mpv_event_id: 6 = end-file, 8 = file-loaded
    private const int EventEndFile = 6;
    private const int EventFileLoaded = 8;

    public bool IsAvailable => _handle != IntPtr.Zero;
    public string? InitError { get; private set; }

    public void Initialize(IntPtr windowHandle) => InitializeCore(windowHandle, headless: false);

    /// <summary>无窗口实例：专供进度预览缩略图后台生成，不干扰主播放。</summary>
    public void InitializeHeadless() => InitializeCore(IntPtr.Zero, headless: true);

    private void InitializeCore(IntPtr windowHandle, bool headless)
    {
        try
        {
            _handle = mpv_create();
            if (_handle == IntPtr.Zero) { InitError = "mpv_create 失败"; return; }
            if (headless)
            {
                SetOption("vo", "null");
                SetOption("ao", "null");
                SetOption("pause", "yes");
                SetOption("sub", "no");
                SetOption("screenshot-format", "jpg");
                SetOption("screenshot-jpeg-quality", "70");
                SetOption("vd-lavc-threads", "2"); // 后台生成限线程，不抢主播放
            }
            else
            {
                SetOption("wid", windowHandle.ToInt64().ToString());
                SetOption("vo", "gpu");
            }
            SetOption("hwdec", "auto-safe");          // 硬解优先，不支持自动软解
            SetOption("osc", "no");                    // 不用 MPV 自带界面
            SetOption("input-default-bindings", "no"); // 按键全部由 TMPV 管
            SetOption("input-vo-keyboard", "no");
            SetOption("terminal", "no");
            SetOption("keep-open", "yes");
            SetOption("volume-max", "500");            // 音量扩增到 500
            SetOption("sub-auto", "exact");            // 同名字幕自动加载
            SetOption("save-position-on-quit", "no");  // 续播由 TMPV 自己记
            SetOption("screenshot-format", "png");
            SetOption("msg-level", "all=warn");
            int rc = mpv_initialize(_handle);
            if (rc < 0) { InitError = $"mpv_initialize 失败（{rc}）"; _handle = IntPtr.Zero; return; }
            _eventThread = new Thread(EventLoop) { IsBackground = true, Name = "libmpv-events" };
            _eventThread.Start();
        }
        catch (DllNotFoundException)
        {
            InitError = "未找到 libmpv-2.dll，请将它放到 TMPV.exe 同一目录（见 README）。";
            _handle = IntPtr.Zero;
        }
        catch (Exception ex)
        {
            InitError = ex.Message;
            _handle = IntPtr.Zero;
        }
    }

    private void EventLoop()
    {
        while (!_disposed && _handle != IntPtr.Zero)
        {
            IntPtr ptr = mpv_wait_event(_handle, 0.5);
            if (ptr == IntPtr.Zero) continue;
            var ev = Marshal.PtrToStructure<MpvEvent>(ptr);
            if (ev.EventId == EventFileLoaded)
                FileLoaded?.Invoke(GetString("path") ?? "");
            else if (ev.EventId == EventEndFile)
            {
                // mpv_event_end_file: int reason; int error; ...
                int reason = ev.Data != IntPtr.Zero ? Marshal.ReadInt32(ev.Data) : 0;
                int error = ev.Data != IntPtr.Zero ? Marshal.ReadInt32(ev.Data, 4) : 0;
                if (reason == 4 || error < 0) // MPV_END_FILE_REASON_ERROR = 4
                    PlaybackError?.Invoke($"文件可能已损坏，或编码格式不受支持。（MPV 错误码 {error}）");
                else if (reason == 0) // EOF
                    EndOfFile?.Invoke();
            }
        }
    }

    public void SetOption(string name, string value)
    {
        if (_handle != IntPtr.Zero) mpv_set_option_string(_handle, name, value);
    }

    public void SetString(string name, string value)
    {
        if (_handle != IntPtr.Zero) mpv_set_property_string(_handle, name, value);
    }

    public string? GetString(string name)
    {
        if (_handle == IntPtr.Zero) return null;
        IntPtr p = mpv_get_property_string(_handle, name);
        if (p == IntPtr.Zero) return null;
        try { return Marshal.PtrToStringUTF8(p); }
        finally { mpv_free(p); }
    }

    public double GetDouble(string name, double fallback = 0)
    {
        string? s = GetString(name);
        return double.TryParse(s, System.Globalization.NumberStyles.Any,
            System.Globalization.CultureInfo.InvariantCulture, out double v) ? v : fallback;
    }

    public bool GetBool(string name) => GetString(name) == "yes";
    public void SetBool(string name, bool value) => SetString(name, value ? "yes" : "no");
    public void SetDouble(string name, double value) =>
        SetString(name, value.ToString(System.Globalization.CultureInfo.InvariantCulture));

    public void Command(string args)
    {
        if (_handle != IntPtr.Zero) mpv_command_string(_handle, args);
    }

    public static string Quote(string s) => "\"" + s.Replace("\\", "\\\\").Replace("\"", "\\\"") + "\"";

    public bool LoadFile(string path)
    {
        if (_handle == IntPtr.Zero) return false;
        return mpv_command_string(_handle, $"loadfile {Quote(path)} replace") >= 0;
    }
    public void SeekRelative(double seconds) =>
        Command($"seek {seconds.ToString(System.Globalization.CultureInfo.InvariantCulture)} relative");
    public void SeekAbsolute(double seconds) =>
        Command($"seek {seconds.ToString(System.Globalization.CultureInfo.InvariantCulture)} absolute");
    public void FrameStep() => Command("frame-step");
    public void FrameBackStep() => Command("frame-back-step");

    /// <summary>按原始视频分辨率截图到文件（mpv screenshot 的 video 模式）。</summary>
    public void ScreenshotToFile(string file) => Command($"screenshot-to-file {Quote(file)} video");

    /// <summary>纯文字叠加层（Tab 媒体信息）：用 MPV 原生 OSD/ASS，无窗口无框。</summary>
    public void ShowOverlayText(string text)
    {
        string ass = "{\\an7\\fs20\\bord1\\shad1}" + text.Replace("\n", "\\N");
        Command($"osd-overlay 1 ass-events {Quote(ass)}");
    }
    public void HideOverlay() => Command("osd-overlay 1 none \"\"");
    public void ShowOsd(string text) => Command($"show-text {Quote(text)} 900");

    public JsonElement? GetJson(string name)
    {
        string? s = GetString(name);
        if (string.IsNullOrEmpty(s)) return null;
        try { return JsonDocument.Parse(s).RootElement.Clone(); }
        catch { return null; }
    }

    public void Dispose()
    {
        _disposed = true;
        if (_handle != IntPtr.Zero)
        {
            mpv_wakeup(_handle);
            _eventThread?.Join(600); // 先停事件线程再销毁，避免关窗崩溃
            mpv_terminate_destroy(_handle);
            _handle = IntPtr.Zero;
        }
    }
}
