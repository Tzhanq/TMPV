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

/// 工具栏等比挤压因子：窗口越小按钮字号/内边距等比缩小，
/// 文字完整显示不截断、不丢按钮。
pub fn toolbar_scale_for_window(window_width: f32) -> f32 {
    (window_width / 900.0).clamp(0.5, 1.0)
}

/// 已确认规格：播放列表在右侧占满高；开关播放列表时视频不移动、
/// 不变比例——因此视频区锚定左上角，列表只占右侧剩余宽度，
/// 窗口总宽随列表开关增减，视频区本身保持不变。
pub fn video_rect_with_playlist(
    window: Rect,
    top_bar_height: f32,
    bottom_bar_height: f32,
    playlist_width: f32,
    playlist_open: bool,
) -> Rect {
    let list_w = if playlist_open { playlist_width } else { 0.0 };
    Rect::new(
        window.x,
        window.y + top_bar_height,
        (window.size.width - list_w).max(0.0),
        (window.size.height - top_bar_height - bottom_bar_height).max(0.0),
    )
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
) -> FullscreenPanels {
    let (x, y) = pointer;
    let bottom = y >= window.height - FULLSCREEN_EDGE_TRIGGER
        || (current.bottom && y >= window.height - TOOLBAR_HEIGHT);
    let right = x >= window.width - FULLSCREEN_EDGE_TRIGGER
        || (current.right && x >= window.width - playlist_width_for_window(window.width));
    FullscreenPanels { bottom, right }
}

/// 窗口总宽在播放列表开关时的增减量：开则加列表宽，关则减。
/// 视频区宽度不变，变的只是窗口。
pub fn window_width_for_playlist(video_width: f32, playlist_width: f32, open: bool) -> f32 {
    if open {
        video_width + playlist_width
    } else {
        video_width
    }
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
    fn playlist_toggle_keeps_video_rect() {
        // 窗口随列表开关增减宽度，视频区矩形保持不变。
        let closed =
            video_rect_with_playlist(Rect::new(0.0, 0.0, 960.0, 640.0), 40.0, 80.0, 280.0, false);
        let open = video_rect_with_playlist(
            Rect::new(
                0.0,
                0.0,
                window_width_for_playlist(960.0, 280.0, true),
                640.0,
            ),
            40.0,
            80.0,
            280.0,
            true,
        );
        assert_eq!(closed, open);
    }

    #[test]
    fn fullscreen_panels_edge_trigger_and_keep() {
        let win = Size::new(1920.0, 1080.0);
        let none = FullscreenPanels::default();
        assert_eq!(fullscreen_panels_next(none, (960.0, 540.0), win), none);
        let bottom = fullscreen_panels_next(none, (960.0, 1079.0), win);
        assert!(bottom.bottom && !bottom.right);
        // 已弹出时鼠标移到面板内保持，移出面板消失。
        assert!(fullscreen_panels_next(bottom, (960.0, 1050.0), win).bottom);
        assert!(!fullscreen_panels_next(bottom, (960.0, 900.0), win).bottom);
        let right = fullscreen_panels_next(none, (1919.0, 540.0), win);
        assert!(right.right && !right.bottom);
        assert!(fullscreen_panels_next(right, (1800.0, 540.0), win).right);
        assert!(!fullscreen_panels_next(right, (1000.0, 540.0), win).right);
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
    fn toolbar_scale_squeezes_proportionally() {
        assert_eq!(toolbar_scale_for_window(1240.0), 1.0);
        assert_eq!(toolbar_scale_for_window(450.0), 0.5);
        assert!(toolbar_scale_for_window(480.0) < 0.6);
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
