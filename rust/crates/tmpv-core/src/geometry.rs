//! 纯几何规则：最小尺寸、无黑边适配、播放列表布局、无边框记录与恢复、
//! Ctrl+滚轮以视频窗口对角线中心缩放。全部可单元测试，不碰窗口系统。

/// 逻辑像素尺寸。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Size {
    pub width: f32,
    pub height: f32,
}

impl Size {
    pub const fn new(width: f32, height: f32) -> Self {
        Self { width, height }
    }

    pub fn orientation(self) -> Orientation {
        if self.height > self.width {
            Orientation::Portrait
        } else {
            Orientation::Landscape
        }
    }
}

/// 逻辑像素矩形（左上角 + 尺寸）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub size: Size,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self {
            x,
            y,
            size: Size::new(width, height),
        }
    }

    /// 对角线中心，即矩形中心。Ctrl+滚轮缩放以此为锚点（已确认规格）。
    pub fn diagonal_center(self) -> (f32, f32) {
        (
            self.x + self.size.width / 2.0,
            self.y + self.size.height / 2.0,
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Orientation {
    Landscape,
    Portrait,
}

/// 已确认规格：横屏最小 480×300，竖屏最小 370×584。两套，互不套用。
pub fn min_window_size(orientation: Orientation) -> Size {
    match orientation {
        Orientation::Landscape => Size::new(480.0, 300.0),
        Orientation::Portrait => Size::new(370.0, 584.0),
    }
}

/// 把窗口尺寸钳制到对应方向的最小尺寸以上。
pub fn clamp_window_size(size: Size) -> Size {
    let min = min_window_size(size.orientation());
    Size::new(size.width.max(min.width), size.height.max(min.height))
}

/// 在容器内等比例适配媒体，完整显示、不裁切；返回媒体实际占的矩形。
/// 容器与媒体同比例时正好铺满（无黑边）；比例不同时居中留边，
/// 留边由调用方决定是否通过调整窗口消除，本函数不偷偷裁切。
pub fn fit_rect(container: Rect, media: Size) -> Rect {
    if media.width <= 0.0 || media.height <= 0.0 {
        return container;
    }
    let scale = (container.size.width / media.width).min(container.size.height / media.height);
    let width = media.width * scale;
    let height = media.height * scale;
    Rect::new(
        container.x + (container.size.width - width) / 2.0,
        container.y + (container.size.height - height) / 2.0,
        width,
        height,
    )
}

/// 播放列表打开/关闭时的视频区矩形。
///
/// 布局尺寸单一数据源：顶栏/工具栏/播放列表宽只在此定义，
/// UI 渲染与视频层矩形共用，禁止各处写死数字。
pub const TOP_BAR_HEIGHT: f32 = 40.0;
pub const TOOLBAR_HEIGHT: f32 = 48.0;
pub const PLAYLIST_WIDTH: f32 = 280.0;
/// 播放列表最小宽：小窗口等比缩小但不窄到文字没法看。
pub const PLAYLIST_MIN_WIDTH: f32 = 140.0;
/// 播放列表最多占窗口宽的比例，保证视频区不被挤没。
pub const PLAYLIST_MAX_FRACTION: f32 = 0.45;

/// 播放列表宽度随窗口等比缩放：大窗口 280，小窗口按比例变窄，
/// 下限 PLAYLIST_MIN_WIDTH 且不超过窗口宽的 PLAYLIST_MAX_FRACTION。
/// 横竖屏、视频图片同一套（单一数据源，UI 与视频矩形共用）。
pub fn playlist_width_for_window(window_width: f32) -> f32 {
    (window_width * 0.28)
        .clamp(PLAYLIST_MIN_WIDTH, PLAYLIST_WIDTH)
        .min(window_width * PLAYLIST_MAX_FRACTION)
}

/// 工具栏单行高（按钮正常大小，排不下换行，不等比缩小）。
pub const TOOLBAR_ROW_HEIGHT: f32 = TOOLBAR_HEIGHT;
/// 进度条行高（时间 + 进度轨道）。
pub const PROGRESS_HEIGHT: f32 = 28.0;
/// 进度条时间标签固定宽与间距：轨道矩形由 core 一份算出，
/// UI 填充与点击换算共用，不在界面里估算（估算偏了落点就不准）。
pub const PROGRESS_LABEL_WIDTH: f32 = 40.0;
pub const PROGRESS_GAP: f32 = 8.0;
/// 工具栏按钮间距与左右内边距（布局计算与 UI 渲染共用）。
pub const TOOLBAR_GAP: f32 = 8.0;
pub const TOOLBAR_PADDING_X: f32 = 12.0;

/// 工具栏按钮估算宽：内边距 + 文字宽（CJK 全角、ASCII 半角）。
/// 估算只用于算行数，宁可多算一行也不挤压按钮。
pub fn toolbar_item_width(label: &str) -> f32 {
    let text: f32 = label
        .chars()
        .map(|c| if (c as u32) >= 0x1100 { 14.0 } else { 8.0 })
        .sum();
    text + 20.0
}

/// 工具栏换行行数：按按钮宽贪心排布，排不下换下一行。
/// 按钮保持正常大小、文字完整、不丢按钮（已确认规格）。
pub fn toolbar_rows(item_widths: &[f32], available_width: f32) -> usize {
    let usable = (available_width - TOOLBAR_PADDING_X * 2.0).max(1.0);
    let mut rows = 1usize;
    let mut used = 0.0f32;
    for &width in item_widths {
        let needed = if used == 0.0 {
            width
        } else {
            used + TOOLBAR_GAP + width
        };
        if needed > usable && used > 0.0 {
            rows += 1;
            used = width;
        } else {
            used = needed;
        }
    }
    rows
}

/// 底部工作区总高 = 进度条行 + 工具栏行数 × 单行高。
pub fn bottom_workspace_height(toolbar_row_count: usize, show_progress: bool) -> f32 {
    let progress = if show_progress { PROGRESS_HEIGHT } else { 0.0 };
    progress + TOOLBAR_ROW_HEIGHT * toolbar_row_count.max(1) as f32
}

/// 一份完整布局：core 只算一次，UI 渲染与视频层矩形共用同一份，
/// 不各算各的（布局/帧/呈现不一致是黑屏与透明闪烁的根）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Layout {
    pub window: Size,
    pub top_bar: Option<Rect>,
    pub video: Rect,
    pub playlist: Option<Rect>,
    /// 底部工作区（进度条 + 工具栏）矩形；全屏时为边缘弹出面板。
    pub bottom: Rect,
    /// 进度轨道矩形（窗口坐标）：填充宽与点击落点共用同一份。
    pub progress_track: Rect,
    pub playlist_width: f32,
    pub toolbar_rows: usize,
}

/// 总布局不变量（横竖屏、视频图片同一路径，方向/类型只是参数）：
/// 非全屏时顶栏高 + 视频高 + 底部高恒等于窗口高，视频宽 + 列表宽
/// 恒等于窗口宽，区域无缝填满窗口，不留露底色的空隙（底部黑条的根）。
/// UI 必须按本布局的矩形精确渲染各区域高度，不得用内容自适应高度
/// 另算一份（两份高度不一致正是黑条的为什么）。
/// 进度填充比例：time-pos/duration 精确映射，起点 0、末尾 1 占满。
pub fn progress_fraction(position: Option<f64>, duration: Option<f64>) -> f32 {
    match (position, duration) {
        (Some(pos), Some(dur)) if dur > 0.0 => (pos / dur).clamp(0.0, 1.0) as f32,
        _ => 0.0,
    }
}

/// 点击横坐标 → 跳转秒数：与填充同一轨道矩形双向精确对应，
/// 轨道左端 0 秒、右端 duration（最后一秒占满）。
pub fn seek_seconds_at(track: Rect, x: f32, duration: f64) -> f64 {
    let frac = ((x - track.x) / track.size.width.max(1.0)).clamp(0.0, 1.0);
    frac as f64 * duration.max(0.0)
}

fn progress_track(bottom: Rect) -> Rect {
    let inset = TOOLBAR_PADDING_X + PROGRESS_LABEL_WIDTH + PROGRESS_GAP;
    Rect::new(
        bottom.x + inset,
        bottom.y,
        (bottom.size.width - inset * 2.0).max(0.0),
        PROGRESS_HEIGHT.min(bottom.size.height),
    )
}

pub fn compute_layout(
    window: Size,
    fullscreen: bool,
    playlist_open: bool,
    toolbar_item_widths: &[f32],
    show_progress: bool,
) -> Layout {
    let playlist_width = playlist_width_for_window(window.width).min(window.width.max(0.0));
    if fullscreen {
        // 全屏视频铺满；底部/右侧面板盖在视频上，视频不缩不动。
        // 工具栏可用宽 = 全屏宽。
        let rows = toolbar_rows(toolbar_item_widths, window.width);
        let bottom_h = bottom_workspace_height(rows, show_progress).min(window.height.max(0.0));
        return Layout {
            window,
            top_bar: None,
            video: Rect::new(0.0, 0.0, window.width, window.height),
            playlist: Some(Rect::new(
                window.width - playlist_width,
                0.0,
                playlist_width,
                window.height,
            )),
            bottom: Rect::new(0.0, window.height - bottom_h, window.width, bottom_h),
            progress_track: progress_track(Rect::new(
                0.0,
                window.height - bottom_h,
                window.width,
                bottom_h,
            )),
            playlist_width,
            toolbar_rows: rows,
        };
    }
    let list_w = if playlist_open { playlist_width } else { 0.0 };
    let video_w = (window.width - list_w).max(0.0);
    // 工具栏只在视频区下方，可用宽 = 视频区宽。
    let rows = toolbar_rows(toolbar_item_widths, video_w);
    // 底部高钳制在顶栏以下可用高内，视频高取剩余：三者之和恒等于
    // 窗口高，任意窗口尺寸都不留空隙、不重叠。
    let below_top = (window.height - TOP_BAR_HEIGHT).max(0.0);
    let bottom_h = bottom_workspace_height(rows, show_progress).min(below_top);
    let video_h = below_top - bottom_h;
    Layout {
        window,
        top_bar: Some(Rect::new(
            0.0,
            0.0,
            window.width,
            TOP_BAR_HEIGHT.min(window.height.max(0.0)),
        )),
        video: Rect::new(0.0, TOP_BAR_HEIGHT, video_w, video_h),
        playlist: playlist_open
            .then(|| Rect::new(video_w, TOP_BAR_HEIGHT, playlist_width, below_top)),
        bottom: Rect::new(0.0, TOP_BAR_HEIGHT + video_h, video_w, bottom_h),
        progress_track: progress_track(Rect::new(0.0, TOP_BAR_HEIGHT + video_h, video_w, bottom_h)),
        playlist_width,
        toolbar_rows: rows,
    }
}

/// 主题颜色单一数据源：UI 各区域与视频层下层底色共用同一份，
/// 切换主题一起变，不在各处写死颜色。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ThemeColors {
    pub bg: u32,
    pub surface: u32,
    pub text: u32,
    pub muted: u32,
    pub accent: u32,
}

pub fn theme_colors(dark: bool, accent: u32) -> ThemeColors {
    if dark {
        ThemeColors {
            bg: 0x000000,
            surface: 0x111418,
            text: 0xffffff,
            muted: 0x9aa4b2,
            accent,
        }
    } else {
        ThemeColors {
            bg: 0xf5f5f7,
            surface: 0xffffff,
            text: 0x111418,
            muted: 0x5b6472,
            accent,
        }
    }
}

/// 全屏边缘显隐（已确认规格）：鼠标到最下边弹底部工作区、到最右边
/// 弹播放列表，移开瞬间消失；已弹出时鼠标在面板区域内保持显示，
/// 否则点不到面板。触发带与面板尺寸单一数据源在此定义。
pub const FULLSCREEN_EDGE_TRIGGER: f32 = 2.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FullscreenPanels {
    pub bottom: bool,
    pub right: bool,
}

pub fn fullscreen_panels_next(
    current: FullscreenPanels,
    pointer: (f32, f32),
    window: Size,
    bottom_panel_height: f32,
) -> FullscreenPanels {
    let (x, y) = pointer;
    let bottom = y >= window.height - FULLSCREEN_EDGE_TRIGGER
        || (current.bottom && y >= window.height - bottom_panel_height);
    let right = x >= window.width - FULLSCREEN_EDGE_TRIGGER
        || (current.right && x >= window.width - playlist_width_for_window(window.width));
    FullscreenPanels { bottom, right }
}

/// 中键无边框的记录：进入时记下视频窗口尺寸与屏幕位置，
/// 退出时按记录恢复，视频不移动（已确认规格）。
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BorderlessRecord {
    /// 进入无边框前的完整窗口矩形。
    pub window_before: Rect,
    /// 进入无边框前的视频区矩形；无边框窗口应与它重合。
    pub video_before: Rect,
    /// 进入时播放列表是否打开（先隐藏列表再隐藏边框，退出时恢复）。
    pub playlist_was_open: bool,
}

impl BorderlessRecord {
    /// 进入无边框：目标窗口矩形 = 视频区矩形，不重新测量、不缩放。
    pub fn enter(window: Rect, video: Rect, playlist_open: bool) -> (Self, Rect) {
        (
            Self {
                window_before: window,
                video_before: video,
                playlist_was_open: playlist_open,
            },
            video,
        )
    }

    /// 退出无边框：恢复进入前的完整窗口矩形与播放列表状态。
    pub fn exit(self) -> (Rect, bool) {
        (self.window_before, self.playlist_was_open)
    }
}

/// Ctrl+滚轮缩放：以视频窗口对角线中心为锚点缩放画面，
/// 返回缩放后的画面矩形；中心点保持不动。
pub fn zoom_around_diagonal_center(video: Rect, factor: f32) -> Rect {
    let (cx, cy) = video.diagonal_center();
    let width = video.size.width * factor;
    let height = video.size.height * factor;
    Rect::new(cx - width / 2.0, cy - height / 2.0, width, height)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn min_sizes_are_two_sets() {
        assert_eq!(
            min_window_size(Orientation::Landscape),
            Size::new(480.0, 300.0)
        );
        assert_eq!(
            min_window_size(Orientation::Portrait),
            Size::new(370.0, 584.0)
        );
    }

    #[test]
    fn clamp_respects_orientation() {
        assert_eq!(
            clamp_window_size(Size::new(320.0, 200.0)),
            Size::new(480.0, 300.0)
        );
        assert_eq!(
            clamp_window_size(Size::new(300.0, 900.0)),
            Size::new(370.0, 900.0)
        );
        assert_eq!(
            clamp_window_size(Size::new(1280.0, 720.0)),
            Size::new(1280.0, 720.0)
        );
    }

    #[test]
    fn fit_same_aspect_fills_without_bars() {
        let fitted = fit_rect(
            Rect::new(0.0, 0.0, 1280.0, 720.0),
            Size::new(1920.0, 1080.0),
        );
        assert_eq!(fitted, Rect::new(0.0, 0.0, 1280.0, 720.0));
    }

    #[test]
    fn fit_portrait_in_landscape_centers() {
        let fitted = fit_rect(Rect::new(0.0, 0.0, 1280.0, 720.0), Size::new(720.0, 1280.0));
        assert_eq!(fitted.size, Size::new(405.0, 720.0));
        assert_eq!(fitted.x, 437.5);
    }

    #[test]
    fn fullscreen_panels_edge_trigger_and_keep() {
        let win = Size::new(1920.0, 1080.0);
        let none = FullscreenPanels::default();
        assert_eq!(
            fullscreen_panels_next(none, (960.0, 540.0), win, 76.0),
            none
        );
        let bottom = fullscreen_panels_next(none, (960.0, 1079.0), win, 76.0);
        assert!(bottom.bottom && !bottom.right);
        // 已弹出时鼠标移到面板内保持，移出面板消失。
        assert!(fullscreen_panels_next(bottom, (960.0, 1050.0), win, 76.0).bottom);
        assert!(!fullscreen_panels_next(bottom, (960.0, 900.0), win, 76.0).bottom);
        let right = fullscreen_panels_next(none, (1919.0, 540.0), win, 76.0);
        assert!(right.right && !right.bottom);
        assert!(fullscreen_panels_next(right, (1800.0, 540.0), win, 76.0).right);
        assert!(!fullscreen_panels_next(right, (1000.0, 540.0), win, 76.0).right);
    }

    #[test]
    fn playlist_width_scales_with_window() {
        assert_eq!(playlist_width_for_window(1240.0), 280.0);
        assert_eq!(playlist_width_for_window(800.0), 224.0);
        // 横屏最小窗 480：列表缩到下限，视频区还剩 340。
        assert_eq!(playlist_width_for_window(480.0), 140.0);
        // 竖屏最小窗 370：不超过窗口 45%，视频区不被挤没。
        assert_eq!(playlist_width_for_window(370.0), 140.0);
        assert!(playlist_width_for_window(300.0) <= 300.0 * PLAYLIST_MAX_FRACTION);
    }

    #[test]
    fn toolbar_wraps_instead_of_shrinking() {
        let items = [62.0, 48.0, 62.0, 44.0, 44.0, 62.0, 62.0, 36.0, 62.0, 48.0];
        assert_eq!(toolbar_rows(&items, 960.0), 1);
        // 小窗口排不下换行，按钮不缩小。
        assert!(toolbar_rows(&items, 340.0) >= 2);
        assert_eq!(toolbar_rows(&[], 340.0), 1);
        assert!(toolbar_item_width("上一项") > toolbar_item_width("-5s"));
    }

    #[test]
    fn layout_single_source_video_and_panels() {
        let items = [62.0, 48.0, 62.0];
        let layout = compute_layout(Size::new(1240.0, 720.0), false, true, &items, true);
        assert_eq!(layout.video.x, 0.0);
        assert_eq!(layout.video.y, TOP_BAR_HEIGHT);
        assert_eq!(layout.bottom.size.width, layout.video.size.width);
        assert_eq!(
            layout.video.size.height + TOP_BAR_HEIGHT + layout.bottom.size.height,
            720.0
        );
        let fs = compute_layout(Size::new(1920.0, 1080.0), true, false, &items, true);
        assert_eq!(fs.video, Rect::new(0.0, 0.0, 1920.0, 1080.0));
        assert!(fs.top_bar.is_none());
        assert_eq!(
            fs.bottom.size.height,
            bottom_workspace_height(fs.toolbar_rows, true)
        );
    }

    #[test]
    fn layout_fills_window_without_gaps_any_size() {
        // 横竖最小尺寸 + 任意尺寸 × 列表开关 × 进度开关（视频/图片
        // 只是 show_progress 参数不同）：区域无缝填满，不多黑条。
        let items = [62.0, 48.0, 62.0, 44.0, 44.0, 62.0, 62.0, 36.0, 62.0, 48.0];
        let sizes = [
            Size::new(480.0, 300.0),
            Size::new(370.0, 584.0),
            Size::new(1240.0, 720.0),
            Size::new(720.0, 1280.0),
            Size::new(481.0, 301.0),
            Size::new(371.0, 585.0),
            Size::new(1920.0, 1080.0),
            Size::new(300.0, 200.0),
        ];
        for window in sizes {
            for playlist_open in [true, false] {
                for show_progress in [true, false] {
                    let layout =
                        compute_layout(window, false, playlist_open, &items, show_progress);
                    let top = layout.top_bar.expect("非全屏有顶栏");
                    assert_eq!(top.y, 0.0);
                    assert_eq!(layout.video.y, top.size.height);
                    assert_eq!(layout.bottom.y, layout.video.y + layout.video.size.height);
                    assert_eq!(
                        layout.bottom.y + layout.bottom.size.height,
                        window.height,
                        "底部必须贴齐窗口底：{window:?} open={playlist_open} progress={show_progress}"
                    );
                    assert_eq!(layout.bottom.size.width, layout.video.size.width);
                    if playlist_open {
                        let list = layout.playlist.expect("列表打开有矩形");
                        assert_eq!(list.x, layout.video.size.width);
                        assert_eq!(list.x + list.size.width, window.width);
                        assert_eq!(list.y + list.size.height, window.height);
                    } else {
                        assert_eq!(layout.video.size.width, window.width);
                    }
                }
            }
            let fs = compute_layout(window, true, false, &items, true);
            assert_eq!(fs.video, Rect::new(0.0, 0.0, window.width, window.height));
            assert_eq!(fs.bottom.y + fs.bottom.size.height, window.height);
        }
    }

    #[test]
    fn resize_roundtrip_20_times_layout_always_fills() {
        // 用户测试标准：连续 20 次。最小↔放大往复 20 次，
        // 横竖两套、视频/图片（进度开关）每一次都无缝填满。
        let items = [62.0, 48.0, 62.0, 44.0, 44.0, 62.0, 62.0, 36.0, 62.0, 48.0];
        for (small, large) in [
            (Size::new(480.0, 300.0), Size::new(1240.0, 720.0)),
            (Size::new(370.0, 584.0), Size::new(720.0, 1280.0)),
        ] {
            for show_progress in [true, false] {
                for round in 0..20 {
                    let window = if round % 2 == 0 { small } else { large };
                    let layout = compute_layout(window, false, true, &items, show_progress);
                    assert_eq!(layout.bottom.y + layout.bottom.size.height, window.height);
                    assert_eq!(layout.video.y + layout.video.size.height, layout.bottom.y);
                    assert!(layout.video.size.height > 0.0);
                }
            }
        }
    }

    #[test]
    fn progress_mapping_boundaries_and_20_steps() {
        assert_eq!(progress_fraction(Some(0.0), Some(11.0)), 0.0);
        assert_eq!(progress_fraction(Some(11.0), Some(11.0)), 1.0);
        assert_eq!(progress_fraction(Some(99.0), Some(11.0)), 1.0);
        assert_eq!(progress_fraction(None, Some(11.0)), 0.0);
        let track = Rect::new(60.0, 0.0, 200.0, PROGRESS_HEIGHT);
        assert_eq!(seek_seconds_at(track, 60.0, 11.0), 0.0);
        assert_eq!(seek_seconds_at(track, 260.0, 11.0), 11.0);
        // 20 步均匀拖动：位置与填充比例双向对应、单调不跳变。
        let mut prev = -1.0f64;
        for step in 0..=20 {
            let x = 60.0 + 200.0 * step as f32 / 20.0;
            let seconds = seek_seconds_at(track, x, 11.0);
            assert!(seconds > prev);
            prev = seconds;
            let frac = progress_fraction(Some(seconds), Some(11.0));
            assert!((frac - step as f32 / 20.0).abs() < 0.001);
        }
    }

    #[test]
    fn layout_idempotent_20_times_no_scale_drift() {
        // 连点比例不变：同窗口+同状态算 20 次布局恒等，
        // 布局只由窗口尺寸+状态决定，不累积、不重复乘缩放。
        let items = [62.0, 48.0, 62.0, 44.0, 44.0, 62.0, 62.0, 36.0, 62.0, 48.0];
        for window in [Size::new(480.0, 300.0), Size::new(370.0, 584.0)] {
            let first = compute_layout(window, false, true, &items, true);
            for _ in 0..20 {
                assert_eq!(compute_layout(window, false, true, &items, true), first);
            }
            // 播放列表开关连点 20 次（开→关×10）回原布局。
            let mut open = true;
            for _ in 0..20 {
                open = !open;
                let layout = compute_layout(window, false, open, &items, true);
                assert_eq!(layout.bottom.y + layout.bottom.size.height, window.height);
            }
            assert!(open);
            assert_eq!(compute_layout(window, false, open, &items, true), first);
        }
    }

    #[test]
    fn theme_colors_follow_theme() {
        assert_ne!(
            theme_colors(true, 0x3b82f6).bg,
            theme_colors(false, 0x3b82f6).bg
        );
        assert_eq!(theme_colors(true, 0x22c55e).accent, 0x22c55e);
    }

    #[test]
    fn borderless_enter_exit_restores_exactly() {
        let window = Rect::new(100.0, 80.0, 1240.0, 720.0);
        let video = Rect::new(100.0, 120.0, 960.0, 520.0);
        let (record, target) = BorderlessRecord::enter(window, video, true);
        assert_eq!(target, video);
        let (restored, playlist_open) = record.exit();
        assert_eq!(restored, window);
        assert!(playlist_open);
    }

    #[test]
    fn zoom_keeps_diagonal_center() {
        let video = Rect::new(100.0, 50.0, 800.0, 450.0);
        let zoomed = zoom_around_diagonal_center(video, 1.5);
        assert_eq!(zoomed.diagonal_center(), video.diagonal_center());
        assert_eq!(zoomed.size, Size::new(1200.0, 675.0));
    }
}
