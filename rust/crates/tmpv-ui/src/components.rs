//! 组件库：一份实现处处调用（按钮/开关/滑杆/菜单/弹窗/面板）。
//! 圆角、颜色只读 core 设置与主题，切换全局生效；不在各控件
//! 写死颜色或圆角（主题/圆角切换必须一处改、处处变）。

use gpui::prelude::FluentBuilder;
use gpui::{ElementId, InteractiveElement, ParentElement, Stateful, Styled, div, px, rgb};
use tmpv_core::ThemeColors;

/// 普通按钮：active 时强调色底。文字不换行、不截断（工具栏规格）。
pub fn button(
    id: impl Into<ElementId>,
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
        .flex_shrink_0()
        .rounded(px(radius))
        .bg(rgb(if active {
            palette.accent
        } else {
            palette.surface
        }))
        .text_color(rgb(palette.text))
        .child(label)
}

/// 小按钮（步进 ±、删除 ×、绑定小框等）。
pub fn small_button(
    id: impl Into<ElementId>,
    label: String,
    palette: &ThemeColors,
    radius: f32,
    active: bool,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .px(px(7.0))
        .py(px(3.0))
        .text_size(px(13.0))
        .whitespace_nowrap()
        .flex_shrink_0()
        .rounded(px(radius))
        .bg(rgb(if active { palette.accent } else { palette.bg }))
        .text_color(rgb(palette.text))
        .child(label)
}

/// 菜单项：整行可点，左侧勾选位固定宽（有无勾不跳版），
/// 右侧可带子菜单箭头。checked=None 表示无勾选位语义但仍留位对齐。
pub fn menu_item(
    id: impl Into<ElementId>,
    label: String,
    palette: &ThemeColors,
    radius: f32,
    checked: bool,
    has_submenu: bool,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_row()
        .items_center()
        .gap(px(6.0))
        .w_full()
        .px(px(8.0))
        .py(px(5.0))
        .text_size(px(14.0))
        .whitespace_nowrap()
        .rounded(px(radius))
        .bg(rgb(palette.surface))
        .text_color(rgb(palette.text))
        .child(
            div()
                .w(px(14.0))
                .flex_shrink_0()
                .text_color(rgb(palette.accent))
                .child(if checked { "✓" } else { "" }.to_string()),
        )
        .child(div().flex_1().child(label))
        .when(has_submenu, |el| {
            el.child(div().text_color(rgb(palette.muted)).child("▸".to_string()))
        })
}

/// 菜单分隔线。
pub fn menu_separator(palette: &ThemeColors) -> gpui::Div {
    div().h(px(1.0)).w_full().bg(rgb(palette.muted))
}

/// 开关：轨道+圆点，状态一眼可见；点击由调用方接 Action。
pub fn switch(
    id: impl Into<ElementId>,
    palette: &ThemeColors,
    radius: f32,
    on: bool,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(40.0))
        .h(px(22.0))
        .flex()
        .flex_shrink_0()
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

/// 横滑杆：fraction 0..=1 精确映射填充；点击落点由调用方换算
/// （调用方用已知几何把窗口坐标换成比例，一份换算规则）。
pub fn slider(
    id: impl Into<ElementId>,
    palette: &ThemeColors,
    width: f32,
    fraction: f32,
) -> Stateful<gpui::Div> {
    let fraction = fraction.clamp(0.0, 1.0);
    div()
        .id(id)
        .w(px(width))
        .h(px(18.0))
        .flex()
        .items_center()
        .flex_shrink_0()
        .child(
            div()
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
                ),
        )
}

/// 竖滑杆（音量窄面板）：底部为 0、顶部为满，填充自下而上。
/// 点击落点由调用方按已知几何换算。
pub fn vertical_slider(
    id: impl Into<ElementId>,
    palette: &ThemeColors,
    height: f32,
    fraction: f32,
) -> Stateful<gpui::Div> {
    let fraction = fraction.clamp(0.0, 1.0);
    div()
        .id(id)
        .w(px(28.0))
        .h(px(height))
        .flex()
        .flex_row()
        .justify_center()
        .flex_shrink_0()
        .child(
            div()
                .w(px(6.0))
                .h(px(height))
                .rounded(px(3.0))
                .bg(rgb(palette.bg))
                .flex()
                .flex_col()
                .justify_end()
                .child(
                    div()
                        .w_full()
                        .h(px(height * fraction))
                        .rounded(px(3.0))
                        .bg(rgb(palette.accent)),
                ),
        )
}

/// 下拉菜单容器：调用方往里放菜单项（menu_item/button）。
pub fn menu(id: impl Into<ElementId>, palette: &ThemeColors, radius: f32) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(2.0))
        .p(px(6.0))
        .rounded(px(radius))
        .bg(rgb(palette.surface))
        .border_1()
        .border_color(rgb(palette.muted))
}

/// 工具栏弹出面板容器（倍速/音量/模式/字幕/音轨/章节共用）。
pub fn panel(id: impl Into<ElementId>, palette: &ThemeColors, radius: f32) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(6.0))
        .p(px(10.0))
        .rounded(px(radius))
        .bg(rgb(palette.surface))
        .border_1()
        .border_color(rgb(palette.muted))
}

/// 面板内小节标题（次要色小字，与正文区分层级）。
pub fn section_title(palette: &ThemeColors, label: &str) -> gpui::Div {
    div()
        .text_size(px(12.0))
        .text_color(rgb(palette.muted))
        .child(label.to_string())
}

/// 弹窗容器：标题加粗放大与正文区分，内容由调用方填充。
pub fn dialog(
    id: impl Into<ElementId>,
    palette: &ThemeColors,
    radius: f32,
    title: String,
) -> Stateful<gpui::Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .gap(px(12.0))
        .p(px(16.0))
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

/// 设置行：标签左（固定宽，滑杆落点几何可算）、控件右，行样式统一。
pub fn setting_row(palette: &ThemeColors, label: &str) -> gpui::Div {
    div().flex().flex_row().items_center().gap(px(12.0)).child(
        div()
            .w(px(150.0))
            .flex_shrink_0()
            .text_size(px(14.0))
            .text_color(rgb(palette.text))
            .child(label.to_string()),
    )
}

/// 次要说明文字（路径、当前值、诚实标注等）。
pub fn muted_text(palette: &ThemeColors, label: String) -> gpui::Div {
    div()
        .text_size(px(13.0))
        .text_color(rgb(palette.muted))
        .child(label)
}

/// 正文文字。
pub fn body_text(palette: &ThemeColors, label: String) -> gpui::Div {
    div()
        .text_size(px(14.0))
        .text_color(rgb(palette.text))
        .child(label)
}
