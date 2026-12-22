//! 组件库：一份实现处处调用（按钮/开关/滑杆/菜单/弹窗）。
//! 圆角、颜色只读 core 设置与主题，切换全局生效。

use gpui::prelude::FluentBuilder;
use gpui::{InteractiveElement, ParentElement, Stateful, Styled, div, px, rgb};
use tmpv_core::ThemeColors;

/// 普通按钮：active 时强调色底。
pub fn button(
    id: &'static str,
    label: String,
    palette: &ThemeColors,
    radius: f32,
    active: bool,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(10.0))
        .py(px(6.0))
        .text_size(px(14.0))
        .whitespace_nowrap()
        .rounded(px(radius))
        .bg(rgb(if active {
            palette.accent
        } else {
            palette.surface
        }))
        .text_color(rgb(palette.text))
        .child(label)
}

/// 开关：轨道+圆点，状态一眼可见；点击由调用方接 Action。
pub fn switch(
    id: &'static str,
    palette: &ThemeColors,
    radius: f32,
    on: bool,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(40.0))
        .h(px(22.0))
        .flex()
        .items_center()
        .px(px(3.0))
        .rounded(px(radius.max(11.0)))
        .bg(rgb(if on { palette.accent } else { palette.muted }))
        .child(
            div()
                .w(px(16.0))
                .h(px(16.0))
                .rounded(px(8.0))
                .bg(rgb(palette.text))
                .when(on, |el| el.ml(px(18.0))),
        )
}

/// 滑杆：fraction 0..=1 精确映射填充；点击落点由调用方换算。
pub fn slider(
    id: &'static str,
    palette: &ThemeColors,
    width: f32,
    fraction: f32,
) -> Stateful<gpui::Div> {
    let fraction = fraction.clamp(0.0, 1.0);
    div()
        .id(id)
        .w(px(width))
        .h(px(6.0))
        .rounded(px(3.0))
        .bg(rgb(palette.bg))
        .child(
            div()
                .h_full()
                .w(px(width * fraction))
                .rounded(px(3.0))
                .bg(rgb(palette.accent)),
        )
}

/// 下拉菜单容器：调用方往里放菜单项（button）。
pub fn menu(palette: &ThemeColors, radius: f32) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(6.0))
        .rounded(px(radius))
        .bg(rgb(palette.surface))
        .border_1()
        .border_color(rgb(palette.muted))
}

/// 弹窗容器：标题加粗放大与正文区分，内容由调用方填充。
pub fn dialog(palette: &ThemeColors, radius: f32, title: String) -> gpui::Div {
    div()
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(16.0))
        .w(px(360.0))
        .rounded(px(radius))
        .bg(rgb(palette.surface))
        .border_1()
        .border_color(rgb(palette.muted))
        .child(
            div()
                .text_size(px(18.0))
                .font_weight(gpui::FontWeight::BOLD)
                .text_color(rgb(palette.text))
                .child(title),
        )
}

/// 设置行：标签左、控件右，行样式统一。
pub fn setting_row(palette: &ThemeColors, label: &str) -> gpui::Div {
    div()
        .flex()
        .flex_row()
        .items_center()
        .justify_between()
        .gap(px(12.0))
        .child(
            div()
                .text_size(px(14.0))
                .text_color(rgb(palette.text))
                .child(label.to_string()),
        )
}
