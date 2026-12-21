using System.Runtime.InteropServices;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;

namespace TMPV;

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
    [DllImport("gdi32.dll")] private static extern IntPtr GetStockObject(int index);
    [DllImport("gdi32.dll")] private static extern IntPtr CreatePen(int style, int width, int color);
    [DllImport("gdi32.dll")] private static extern bool RoundRect(IntPtr hdc, int l, int t, int r, int b, int ew, int eh);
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
    [DllImport("user32.dll")] private static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")] private static extern IntPtr SetClassLongPtr(IntPtr hwnd, int index, IntPtr newLong);
    [DllImport("user32.dll")] private static extern IntPtr GetWindowLongPtr(IntPtr hwnd, int index);
    [DllImport("user32.dll")] private static extern bool SetLayeredWindowAttributes(IntPtr hwnd, int colorKey, byte alpha, uint flags);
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
    public bool Rounded { get; set; } = true; // 空状态按钮边框跟全局圆角/方角
    private string _emptyTitle = "暂无播放内容";
    private string _emptySub = "将视频文件或文件夹拖入窗口，或点击下方按钮添加";
    private int _bg = 0x000000, _text = 0xEAE8E8, _muted = 0xA19B9A, _accent = 0xF6823B;

    private static int ColorRef(Color c) => c.R | (c.G << 8) | (c.B << 16);
    /// <summary>视频中间同步透明：只给视频宿主子窗加分层 alpha，
    /// 主窗文字/图标在父窗表面，透明度绝对不变。100% 时移除分层样式
    /// 恢复完全不透明（画面/流畅优先，默认不走分层路径）。</summary>
    private double _opacity = 1;
    private int _appliedAlpha = -1; // 已应用 alpha 字节，相同不重复调分层 API 卡滑杆
    public void SetOpacity(double opacity)
    {
        if (Math.Abs(_opacity - opacity) < 0.001 && _appliedAlpha >= 0) return;
        _opacity = opacity;
        ApplyOpacity();
    }
    private void ApplyOpacity()
    {
        if (_hwnd == IntPtr.Zero) return;
        // 空状态/遮挡提示文字在宿主内：文字透明度绝对不改变，此时不分层；
        // 播放画面时才同步整体透明。状态切换时重新判定。
        double opacity = (ShowEmpty || ShowCover) ? 1 : _opacity;
        const int GWL_EXSTYLE = -20;
        const long WS_EX_LAYERED = 0x00080000;
        long ex = GetWindowLongPtr(_hwnd, GWL_EXSTYLE).ToInt64();
        int alphaByte = opacity >= 0.999 ? 255
            : (int)Math.Round(Math.Clamp(opacity, 0.2, 1.0) * 255);
        if (alphaByte == _appliedAlpha) return; // 同 alpha 不重复分层合成
        _appliedAlpha = alphaByte;
        if (alphaByte >= 255)
        {
            if ((ex & WS_EX_LAYERED) != 0)
            {
                SetWindowLongPtr(_hwnd, GWL_EXSTYLE, new IntPtr(ex & ~WS_EX_LAYERED));
                InvalidateRect(_hwnd, IntPtr.Zero, false);
            }
        }
        else
        {
            if ((ex & WS_EX_LAYERED) == 0)
                SetWindowLongPtr(_hwnd, GWL_EXSTYLE, new IntPtr(ex | WS_EX_LAYERED));
            SetLayeredWindowAttributes(_hwnd, 0, (byte)alphaByte, 0x2); // LWA_ALPHA
        }
    }

    [DllImport("user32.dll")] private static extern IntPtr SendMessageW(IntPtr hwnd, int msg, IntPtr w, IntPtr l);
    private int _childFreezeCount;
    /// <summary>冻结视频子窗重绘：边框/列表切换期间窗口尺寸变化会让 mpv
    /// 子窗先被拉伸/挤压再恢复，画面本身闪一帧空白透明。冻结期间子窗
    /// 不呈现中间尺寸，解冻只画最终一帧。画面不动、不刷新内容。</summary>
    public void SetRedrawFrozen(bool freeze)
    {
        if (_hwnd == IntPtr.Zero) return;
        if (freeze)
        {
            if (_childFreezeCount++ != 0) return;
            SendMessageW(_hwnd, 0x000B, IntPtr.Zero, IntPtr.Zero);
            EnumChildWindows(_hwnd, (child, _) =>
            { SendMessageW(child, 0x000B, IntPtr.Zero, IntPtr.Zero); return true; }, IntPtr.Zero);
        }
        else if (_childFreezeCount > 0 && --_childFreezeCount == 0)
        {
            EnumChildWindows(_hwnd, (child, _) =>
            {
                SendMessageW(child, 0x000B, new IntPtr(1), IntPtr.Zero);
                InvalidateRect(child, IntPtr.Zero, false);
                return true;
            }, IntPtr.Zero);
            SendMessageW(_hwnd, 0x000B, new IntPtr(1), IntPtr.Zero);
            InvalidateRect(_hwnd, IntPtr.Zero, false);
        }
    }

    public void SetColors(Color bg, Color text, Color muted, Color accent)
    {
        _bg = ColorRef(bg); _text = ColorRef(text); _muted = ColorRef(muted); _accent = ColorRef(accent);
        if (_hwnd != IntPtr.Zero && (ShowEmpty || ShowCover)) InvalidateRect(_hwnd, IntPtr.Zero, true);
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
        ApplyOpacity();
        if (cover) { HideMpvChild(); if (_hwnd != IntPtr.Zero) { InvalidateRect(_hwnd, IntPtr.Zero, false); UpdateWindow(_hwnd); } }
        else if (!ShowEmpty)
        {
            AttachToMpvChild();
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
                if (!ShowEmpty && !ShowCover && !IsWindowVisible(child)) ShowWindow(child, 5);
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

    /// <summary>播放中子窗被误隐藏/尺寸漂移时自愈：重新显示并同步尺寸，防黑屏。</summary>
    public void EnsureChildVisible()
    {
        if (_hwnd == IntPtr.Zero || ShowEmpty || ShowCover) return;
        AttachToMpvChild();
        if (_mpvChild == IntPtr.Zero || !IsWindowVisible(_mpvChild))
        {
            SyncAndRedraw(); ForceRedraw(); // Sync 会把全部直接子窗重新显示+对齐
        }
    }

    public void RefreshEmpty()
    {
        if (_hwnd != IntPtr.Zero && ShowEmpty) InvalidateRect(_hwnd, IntPtr.Zero, true);
    }

    public void SetEmpty(string title, string sub)
    {
        _emptyTitle = title; _emptySub = sub; ShowEmpty = true; ShowCover = false;
        ApplyOpacity();
        HideMpvChild();
        if (_hwnd != IntPtr.Zero) InvalidateRect(_hwnd, IntPtr.Zero, true);
    }

    public void HideEmpty()
    {
        ShowEmpty = false; ShowCover = false;
        ApplyOpacity();
        AttachToMpvChild();
        SyncAndRedraw(); // 显示全部直接子窗+对齐；不擦除宿主背景，避免先白后画闪一下
        ForceRedraw();
    }

    private void HideMpvChild()
    {
        AttachToMpvChild();
        if (_hwnd != IntPtr.Zero)
            EnumChildWindows(_hwnd, (child, _) =>
            {
                if (GetParent(child) == _hwnd) ShowWindow(child, 0); // SW_HIDE 全部直接子窗，露出 GDI 空状态
                return true;
            }, IntPtr.Zero);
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
        // mpv 换文件可能重建子窗：旧句柄已销毁时绝不能继续拿它 Show/隐藏（黑屏只有声音）
        if (_mpvChild != IntPtr.Zero && !IsWindow(_mpvChild)) _mpvChild = IntPtr.Zero;
        foreach (var dead in _origProcs.Keys.Where(h => h != _hwnd && !IsWindow(h)).ToList())
            _origProcs.Remove(dead);
        var targets = new List<IntPtr> { _hwnd };
        EnumChildWindows(_hwnd, (child, _) => { targets.Add(child); return true; }, IntPtr.Zero);
        // 当前画面子窗 = 面积最大的直接子窗，每次重新认定，不认旧句柄
        IntPtr best = IntPtr.Zero; long bestArea = -1;
        foreach (IntPtr t in targets)
        {
            if (t == _hwnd || GetParent(t) != _hwnd) continue;
            long area = GetWindowRect(t, out var wr) ? (long)(wr.Right - wr.Left) * (wr.Bottom - wr.Top) : 0;
            if (area > bestArea) { bestArea = area; best = t; }
        }
        if (best != IntPtr.Zero) _mpvChild = best;
        foreach (IntPtr t in targets)
        {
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
        _appliedAlpha = -1; ApplyOpacity(); // 新句柄重新应用透明度
        return new HandleRef(this, _hwnd);
    }

    protected override void DestroyWindowCore(HandleRef hwnd)
    {
        foreach (var (hwnd2, orig) in _origProcs) SetWindowLongPtr(hwnd2, -4, orig);
        _origProcs.Clear(); _appliedAlpha = -1;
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

    // 遮挡画面：只给中间加背景+提示（同打开软件未打开视频的画面），
    // 最小化再点出的逻辑本身不改。
    private void PaintCover(IntPtr hwnd) => PaintState(hwnd, cover: true);
    private void PaintEmpty(IntPtr hwnd) => PaintState(hwnd, cover: false);
    private void PaintState(IntPtr hwnd, bool cover)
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
        DrawTextW(hdc, cover ? L.T("画面已隐藏") : _emptyTitle, -1, ref titleRect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        IntPtr subFont = CreateFontW(-15, 0, 0, 0, 400, 0, 0, 0, 1, 0, 0, 5, 0, "Microsoft YaHei UI");
        SelectObject(hdc, subFont);
        SetTextColor(hdc, _muted);
        var subRect = new RectNative { Left = 40, Top = h / 2 - 18, Right = w - 40, Bottom = h / 2 + 28 };
        DrawTextW(hdc, cover ? L.T("最小化遮挡已开启。按空格或点击播放，即可正常显示画面。") : _emptySub, -1, ref subRect, DT_CENTER | DT_WORDBREAK);
        if (cover)
        {
            SelectObject(hdc, old);
            DeleteObject(titleFont);
            DeleteObject(subFont);
            EndPaint(hwnd, ref ps);
            return;
        }
        var btn = ButtonRect(w, h);
        // 空状态按钮也跟全局圆角/方角，不漏网方框（空心：空画刷+强调色画笔）
        IntPtr nullBrush = GetStockObject(5); // NULL_BRUSH
        IntPtr pen = CreatePen(0, 1, _accent);
        IntPtr oldBrush2 = SelectObject(hdc, nullBrush);
        IntPtr oldPen = SelectObject(hdc, pen);
        if (Rounded) RoundRect(hdc, btn.Left, btn.Top, btn.Right, btn.Bottom, 14, 14);
        else { var r2 = btn; IntPtr ab = CreateSolidBrush(_accent); FrameRect(hdc, ref r2, ab); DeleteObject(ab); }
        SelectObject(hdc, oldBrush2); SelectObject(hdc, oldPen);
        DeleteObject(pen);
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
            if (ShowCover) PaintCover(hwnd);
            else if (ShowEmpty) PaintEmpty(hwnd);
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

