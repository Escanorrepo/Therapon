use std::sync::Arc;

use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::scroll::ScrollableElement;
use gpui_kit::component::searchable_list::SearchableVec;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::{h_flex, v_flex, ActiveTheme, IndexPath, Sizable};
use gpui_kit::*;
use therapon_core::{
    filter_services, ControlAction, Filter, ServiceBackend, ServiceDetail, ServiceInfo,
    ServiceStatus, StartType,
};

const START_LABELS: [&str; 4] = [
    "自动",
    "自动（延迟启动）",
    "手动",
    "禁用",
];

#[derive(Clone)]
struct Toast {
    text: String,
    ok: bool,
}

enum Pending {
    Control {
        name: String,
        display: String,
        action: ControlAction,
        dependents: Vec<String>,
    },
    StartType {
        name: String,
        display: String,
        from: StartType,
        to: StartType,
    },
}

impl Pending {
    fn title(&self) -> String {
        match self {
            Pending::Control { display, action, .. } => {
                format!("确认{}“{}”？", action.verb_phrase(), display)
            }
            Pending::StartType { display, from, to, .. } => format!(
                "将“{}”的启动类型从“{}”改为“{}”？",
                display,
                from.label(),
                to.label()
            ),
        }
    }

    fn detail_lines(&self) -> Vec<String> {
        match self {
            Pending::Control {
                name,
                action,
                dependents,
                ..
            } => {
                let mut lines = vec![format!("服务名称：{name}")];
                if action.affects_dependents() {
                    if dependents.is_empty() {
                        lines.push("没有其他服务依赖此服务。".to_owned());
                    } else {
                        lines.push(format!(
                            "以下 {} 个依赖服务会同时受影响：{}",
                            dependents.len(),
                            dependents.join("、")
                        ));
                    }
                }
                if matches!(action, ControlAction::Stop | ControlAction::Restart) {
                    lines.push("停止系统关键服务可能导致网络、声音或桌面功能暂时不可用。".to_owned());
                }
                lines
            }
            Pending::StartType { name, from, to, .. } => vec![
                format!("服务名称：{name}"),
                format!("启动类型：{} → {}", from.label(), to.label()),
                "修改立即写入服务配置，不会自动启动或停止该服务。".to_owned(),
            ],
        }
    }
}

pub struct TheraponApp {
    backend: Arc<dyn ServiceBackend>,
    services: Vec<ServiceInfo>,
    selected: Option<String>,
    detail: Option<Result<ServiceDetail, String>>,
    query: String,
    filter: Filter,
    search_input: Entity<InputState>,
    start_select: Entity<SelectState<SearchableVec<String>>>,
    pending: Option<Pending>,
    toast: Option<Toast>,
    elevated: bool,
    focus_handle: FocusHandle,
    _search_subscription: Subscription,
    _select_subscription: Subscription,
}

impl TheraponApp {
    pub fn new(
        backend: Arc<dyn ServiceBackend>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let search_input =
            cx.new(|cx| InputState::new(window, cx).placeholder("搜索服务名称、显示名称或描述"));
        let search_subscription = cx.subscribe_in(
            &search_input,
            window,
            |this: &mut Self, state, event: &InputEvent, _window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.query = state.read(cx).value().to_string();
                    cx.notify();
                }
            },
        );
        let start_select = cx.new(|cx| {
            SelectState::new(
                SearchableVec::new(
                    START_LABELS
                        .iter()
                        .map(|s| (*s).to_owned())
                        .collect::<Vec<String>>(),
                ),
                Some(IndexPath::new(0)),
                window,
                cx,
            )
        });
        let select_subscription = cx.subscribe_in(
            &start_select,
            window,
            |this: &mut Self,
             _state,
             event: &SelectEvent<SearchableVec<String>>,
             window,
             cx| {
                if let SelectEvent::Confirm(Some(label)) = event {
                    let next = match label.as_str() {
                        "自动" => Some(StartType::Auto),
                        "自动（延迟启动）" => Some(StartType::AutoDelayed),
                        "手动" => Some(StartType::Demand),
                        "禁用" => Some(StartType::Disabled),
                        _ => None,
                    };
                    if let Some(next) = next {
                        this.request_start_type(next, window, cx);
                    }
                }
            },
        );
        let focus_handle = cx.focus_handle();
        let elevated = therapon_elevate::is_elevated();
        let mut app = Self {
            backend,
            services: Vec::new(),
            selected: None,
            detail: None,
            query: String::new(),
            filter: Filter::All,
            search_input,
            start_select,
            pending: None,
            toast: None,
            elevated,
            focus_handle,
            _search_subscription: search_subscription,
            _select_subscription: select_subscription,
        };
        app.load_services(cx);
        if let Some(first) = app.services.first().map(|service| service.name.clone()) {
            app.select_service(&first, window, cx);
        }
        window.focus(&app.focus_handle, cx);
        app
    }

    fn show_toast(&mut self, text: String, ok: bool, cx: &mut Context<Self>) {
        self.toast = Some(Toast { text, ok });
        cx.notify();
    }

    fn load_services(&mut self, cx: &mut Context<Self>) {
        match self.backend.list_services() {
            Ok(list) => {
                self.services = list;
                if let Some(name) = self.selected.clone() {
                    if !self.services.iter().any(|service| service.name == name) {
                        self.selected = None;
                        self.detail = None;
                    }
                }
            }
            Err(error) => {
                self.show_toast(format!("读取服务列表失败：{error}"), false, cx);
            }
        }
    }

    fn refresh_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_services(cx);
        if let Some(name) = self.selected.clone() {
            self.detail = Some(self.backend.detail(&name));
            self.sync_start_select(window, cx);
        } else if let Some(first) = self.services.first().map(|service| service.name.clone()) {
            self.select_service(&first, window, cx);
        }
        cx.notify();
    }

    fn select_service(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(name.to_owned());
        let detail = self.backend.detail(name);
        self.detail = Some(detail);
        self.pending = None;
        self.sync_start_select(window, cx);
        cx.notify();
    }

    fn current_start_type(&self) -> Option<StartType> {
        match &self.detail {
            Some(Ok(detail)) => Some(detail.start_type.clone()),
            _ => self
                .selected
                .as_ref()
                .and_then(|name| self.services.iter().find(|s| &s.name == name))
                .map(|s| s.start_type.clone()),
        }
    }

    fn current_display(&self) -> String {
        self.selected
            .as_ref()
            .and_then(|name| self.services.iter().find(|s| &s.name == name))
            .map(|s| s.display_name.clone())
            .unwrap_or_default()
    }

    fn sync_start_select(&self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current_start_type();
        let index = match current {
            Some(StartType::Auto) => Some(0),
            Some(StartType::AutoDelayed) => Some(1),
            Some(StartType::Demand) => Some(2),
            Some(StartType::Disabled) => Some(3),
            _ => None,
        }
        .map(IndexPath::new);
        let state = self.start_select.clone();
        state.update(cx, |select, cx| {
            select.set_selected_index(index, window, cx);
        });
    }

    fn ensure_admin(&mut self, cx: &mut Context<Self>) -> bool {
        if self.elevated {
            true
        } else {
            self.show_toast(
                "需要管理员权限：请点击右上角“以管理员身份重启”后再执行此操作".to_owned(),
                false,
                cx,
            );
            false
        }
    }

    fn request_action(&mut self, action: ControlAction, cx: &mut Context<Self>) {
        if !self.ensure_admin(cx) {
            return;
        }
        let Some(name) = self.selected.clone() else {
            return;
        };
        let display = self.current_display();
        let dependents = if action.affects_dependents() {
            self.backend.dependents(&name).unwrap_or_default()
        } else {
            Vec::new()
        };
        self.pending = Some(Pending::Control {
            name,
            display,
            action,
            dependents,
        });
        cx.notify();
    }

    fn request_start_type(
        &mut self,
        next: StartType,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.ensure_admin(cx) {
            self.sync_start_select(window, cx);
            return;
        }
        let Some(name) = self.selected.clone() else {
            self.sync_start_select(window, cx);
            return;
        };
        let Some(from) = self.current_start_type() else {
            self.sync_start_select(window, cx);
            return;
        };
        if from == next {
            return;
        }
        let display = self.current_display();
        self.pending = Some(Pending::StartType {
            name,
            display,
            from,
            to: next,
        });
        // Dropdown is only a chooser; apply after explicit confirmation.
        self.sync_start_select(window, cx);
        cx.notify();
    }

    fn cancel_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pending = None;
        self.sync_start_select(window, cx);
        cx.notify();
    }

    fn confirm_pending(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(pending) = self.pending.take() else {
            return;
        };
        if !self.ensure_admin(cx) {
            return;
        }
        let (name, ok_text, result) = match pending {
            Pending::Control {
                name, action, ..
            } => {
                let result = self.backend.control(&name, action);
                let ok = format!("已{}：{}", action.verb_phrase(), name);
                (name, ok, result)
            }
            Pending::StartType {
                name, to, ..
            } => {
                let result = self.backend.set_start_type(&name, to.clone());
                let ok = format!("已把“{}”的启动类型改为：{}", name, to.label());
                (name, ok, result)
            }
        };
        match result {
            Ok(()) => {
                self.load_services(cx);
                self.selected = Some(name.clone());
                self.detail = Some(self.backend.detail(&name));
                self.sync_start_select(window, cx);
                self.show_toast(ok_text, true, cx);
            }
            Err(error) => {
                self.detail = Some(self.backend.detail(&name));
                self.sync_start_select(window, cx);
                self.show_toast(error, false, cx);
            }
        }
        cx.notify();
    }

    fn render(&self, view: Entity<Self>, cx: &mut Context<Self>) -> impl IntoElement {
        let (background, foreground, border, muted_fg, secondary, secondary_fg, accent, success, success_fg, danger, danger_fg) = {
            let theme = cx.theme();
            (
                theme.background,
                theme.foreground,
                theme.border,
                theme.muted_foreground,
                theme.secondary,
                theme.secondary_foreground,
                theme.accent,
                theme.success,
                theme.success_foreground,
                theme.danger,
                theme.danger_foreground,
            )
        };

        let header = h_flex()
            .w_full()
            .items_center()
            .justify_between()
            .gap_4()
            .px_7()
            .pt_6()
            .pb_4()
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .items_center()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child("Therapon"),
                            )
                            .child(
                                div()
                                    .px_2()
                                    .py_0p5()
                                    .rounded_md()
                                    .bg(secondary)
                                    .text_color(muted_fg)
                                    .text_xs()
                                    .child("Windows 服务管理器"),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child("原生 SCM 服务管理 · 启动 / 停止 / 启动类型 · 操作前预览依赖影响"),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div().w(px(300.)).child(
                            Input::new(&self.search_input).w_full(),
                        ),
                    )
                    .child(
                        h_flex()
                            .id(ElementId::Name("refresh".into()))
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .border_1()
                            .border_color(border)
                            .bg(background)
                            .text_xs()
                            .cursor_pointer()
                            .hover(|style| style.bg(secondary))
                            .child("刷新")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.refresh_all(window, cx);
                            })),
                    )
                    .child(if self.elevated {
                        div()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .bg(success)
                            .text_color(success_fg)
                            .text_xs()
                            .child("管理员 · 可修改")
                            .into_any_element()
                    } else {
                        div()
                            .id(ElementId::Name("elevate".into()))
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .bg(foreground)
                            .text_color(background)
                            .text_xs()
                            .cursor_pointer()
                            .child("以管理员身份重启")
                            .on_click(cx.listener(|_, _, _, _| {
                                if therapon_elevate::relaunch_elevated().is_ok() {
                                    std::process::exit(0);
                                }
                            }))
                            .into_any_element()
                    }),
            );

        let banner: AnyElement = if let Some(pending) = &self.pending {
            let title = pending.title();
            let lines = pending.detail_lines();
            let mut card = v_flex()
                .w_full()
                .gap_2()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .bg(secondary)
                .px_4()
                .py_3()
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title),
                );
            for line in lines {
                card = card.child(div().text_xs().text_color(muted_fg).child(line));
            }
            card.child(
                h_flex()
                    .gap_2()
                    .justify_end()
                    .w_full()
                    .child(
                        h_flex()
                            .id(ElementId::Name("pending-cancel".into()))
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .border_1()
                            .border_color(border)
                            .bg(background)
                            .text_sm()
                            .cursor_pointer()
                            .hover(|style| style.bg(background))
                            .child("取消")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.cancel_pending(window, cx);
                            })),
                    )
                    .child(
                        h_flex()
                            .id(ElementId::Name("pending-confirm".into()))
                            .px_3()
                            .py_1()
                            .rounded_lg()
                            .bg(foreground)
                            .text_color(background)
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .child("确认执行")
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.confirm_pending(window, cx);
                            })),
                    ),
            )
            .into_any_element()
        } else {
            div().into_any_element()
        };

        // ----- Left pane: filters + service list -----
        let filtered = filter_services(&self.services, &self.query, self.filter);
        let mut chips = h_flex().gap_1().items_center();
        for filter in Filter::ALL {
            let active = self.filter == filter;
            let mut chip = h_flex()
                .id(ElementId::Name(format!("filter-{}", filter.label()).into()))
                .px_3()
                .py_1()
                .rounded_full()
                .cursor_pointer()
                .text_xs()
                .child(filter.label());
            if active {
                chip = chip.bg(foreground).text_color(background);
            } else {
                chip = chip
                    .bg(secondary)
                    .text_color(secondary_fg)
                    .hover(|style| style.bg(accent));
            }
            chips = chips.child(chip.on_click(cx.listener(move |this, _, _, cx| {
                this.filter = filter;
                cx.notify();
            })));
        }

        let mut list = v_flex().w_full();
        if filtered.is_empty() {
            list = list.child(
                div()
                    .py_12()
                    .flex()
                    .justify_center()
                    .text_sm()
                    .text_color(muted_fg)
                    .child("没有匹配的服务"),
            );
        } else {
            for service in &filtered {
                let selected = self.selected.as_deref() == Some(service.name.as_str());
                let (title_color, sub_color, dot_color) = if selected {
                    (background, background, background)
                } else {
                    (foreground, muted_fg, status_color(&service.status, success, accent, muted_fg))
                };
                let name_for_click = service.name.clone();
                let row = h_flex()
                    .id(ElementId::Name(format!("service-row-{}", service.name).into()))
                    .w_full()
                    .px_4()
                    .py_2p5()
                    .gap_3()
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .cursor_pointer()
                    .hover(|style| style.bg(secondary))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.select_service(&name_for_click, window, cx);
                    }))
                    .child(
                        div()
                            .w(px(8.))
                            .h(px(8.))
                            .rounded_full()
                            .bg(dot_color)
                            .flex_none(),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_0p5()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(title_color)
                                    .child(service.display_name.clone()),
                            )
                            .child(
                                h_flex()
                                    .gap_2()
                                    .items_center()
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(sub_color)
                                            .child(service.name.clone()),
                                    )
                                    .child(
                                        div()
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_md()
                                            .bg(if selected { background } else { secondary })
                                            .text_color(if selected { foreground } else { muted_fg })
                                            .text_xs()
                                            .child(service.start_type.short_label()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(sub_color)
                            .child(service.status.label()),
                    );
                list = list.child(if selected { row.bg(foreground) } else { row });
            }
        }

        let left = v_flex()
            .w(px(430.))
            .flex_none()
            .h_full()
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(background)
            .overflow_hidden()
            .child(
                v_flex()
                    .px_4()
                    .pt_3()
                    .pb_2()
                    .gap_2()
                    .border_b_1()
                    .border_color(border)
                    .child(
                        h_flex()
                            .justify_between()
                            .items_center()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child("服务"),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(muted_fg)
                                    .child(format!(
                                        "显示 {} / 共 {}",
                                        filtered.len(),
                                        self.services.len()
                                    )),
                            ),
                    )
                    .child(chips),
            )
            .child(
                div()
                    .id(ElementId::Name("service-list-scroll".into()))
                    .w_full()
                    .flex_1()
                    .min_h(px(0.))
                    .overflow_y_scrollbar()
                    .child(list),
            )
            .into_any_element();

        // ----- Right pane: selected service detail -----
        let right = self.render_detail(view.clone(), cx);
        let main = h_flex()
            .w_full()
            .flex_1()
            .min_h(px(0.))
            .gap_4()
            .px_7()
            .pb_7()
            .child(left)
            .child(right);

        let mut root = v_flex()
            .track_focus(&self.focus_handle)
            .size_full()
            .bg(background)
            .text_color(foreground)
            .child(header);
        if self.pending.is_some() {
            root = root.child(div().px_7().pb_3().child(banner));
        }
        root = root.child(main).relative();
        if let Some(toast) = &self.toast {
            let (bg, fg) = if toast.ok {
                (success, success_fg)
            } else {
                (danger, danger_fg)
            };
            root = root.child(
                div()
                    .absolute()
                    .left_0()
                    .right_0()
                    .bottom_4()
                    .px_7()
                    .child(
                        h_flex().w_full().justify_center().child(
                            div()
                                .max_w(px(620.))
                                .rounded_xl()
                                .bg(bg)
                                .text_color(fg)
                                .px_5()
                                .py_3()
                                .text_sm()
                                .child(toast.text.clone()),
                        ),
                    ),
            );
        }
        root
    }

    fn render_detail(&self, view: Entity<Self>, cx: &mut Context<Self>) -> AnyElement {
        let (border, background, secondary, foreground, muted_fg, success, accent) = {
            let theme = cx.theme();
            (
                theme.border,
                theme.background,
                theme.secondary,
                theme.foreground,
                theme.muted_foreground,
                theme.success,
                theme.accent,
            )
        };

        let selected_service = self
            .selected
            .as_ref()
            .and_then(|name| self.services.iter().find(|s| &s.name == name));
        let Some(service) = selected_service else {
            return v_flex()
                .flex_1()
                .h_full()
                .rounded_xl()
                .border_1()
                .border_color(border)
                .bg(background)
                .items_center()
                .justify_center()
                .gap_2()
                .child(
                    div()
                        .text_base()
                        .font_weight(FontWeight::MEDIUM)
                        .child("在左侧选择一个服务"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(muted_fg)
                        .child("点击服务可查看描述、路径、依赖关系并执行管理操作"),
                )
                .into_any_element();
        };

        let detail = match &self.detail {
            Some(Ok(detail)) => Some(detail),
            _ => None,
        };
        let status = detail
            .map(|d| d.status.clone())
            .unwrap_or_else(|| service.status.clone());
        let start_type = detail
            .map(|d| d.start_type.clone())
            .unwrap_or_else(|| service.start_type.clone());
        let display_name = service.display_name.clone();
        let service_name = service.name.clone();

        let title = v_flex()
            .w_full()
            .gap_1()
            .child(
                div()
                    .text_xl()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(display_name.clone()),
            )
            .child(
                h_flex()
                    .gap_2()
                    .items_center()
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(secondary)
                            .text_color(muted_fg)
                            .text_xs()
                            .child(service_name.clone()),
                    )
                    .child(
                        h_flex()
                            .gap_1()
                            .items_center()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(secondary)
                            .child(
                                div()
                                    .w(px(7.))
                                    .h(px(7.))
                                    .rounded_full()
                                    .bg(status_color(&status, success, accent, muted_fg)),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(foreground)
                                    .child(status.label()),
                            ),
                    ),
            );

        let mut actions = h_flex().gap_2().items_center();
        if !status.is_running() && !status.is_paused() && !status.is_pending() {
            let view = view.clone();
            actions = actions.child(
                h_flex()
                    .id(ElementId::Name("svc-start".into()))
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .bg(foreground)
                    .text_color(background)
                    .text_sm()
                    .font_weight(FontWeight::MEDIUM)
                    .cursor_pointer()
                    .child("启动")
                    .on_click(move |_, _window, cx| {
                        let view = view.clone();
                        view.update(cx, |this, cx| this.request_action(ControlAction::Start, cx));
                    }),
            );
        }
        if status.is_running() {
            let view_stop = view.clone();
            actions = actions.child(
                h_flex()
                    .id(ElementId::Name("svc-stop".into()))
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .text_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(secondary))
                    .child("停止")
                    .on_click(move |_, _window, cx| {
                        let view = view_stop.clone();
                        view.update(cx, |this, cx| this.request_action(ControlAction::Stop, cx));
                    }),
            );
            let view_pause = view.clone();
            actions = actions.child(
                h_flex()
                    .id(ElementId::Name("svc-pause".into()))
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .text_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(secondary))
                    .child("暂停")
                    .on_click(move |_, _window, cx| {
                        let view = view_pause.clone();
                        view.update(cx, |this, cx| this.request_action(ControlAction::Pause, cx));
                    }),
            );
        }
        if status.is_paused() {
            let view_continue = view.clone();
            actions = actions.child(
                h_flex()
                    .id(ElementId::Name("svc-continue".into()))
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .text_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(secondary))
                    .child("继续")
                    .on_click(move |_, _window, cx| {
                        let view = view_continue.clone();
                        view.update(cx, |this, cx| this.request_action(ControlAction::Continue, cx));
                    }),
            );
            let view_stop = view.clone();
            actions = actions.child(
                h_flex()
                    .id(ElementId::Name("svc-stop".into()))
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .text_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(secondary))
                    .child("停止")
                    .on_click(move |_, _window, cx| {
                        let view = view_stop.clone();
                        view.update(cx, |this, cx| this.request_action(ControlAction::Stop, cx));
                    }),
            );
        }
        if status.is_running() || status.is_paused() {
            let view_restart = view.clone();
            actions = actions.child(
                h_flex()
                    .id(ElementId::Name("svc-restart".into()))
                    .px_3()
                    .py_1()
                    .rounded_lg()
                    .border_1()
                    .border_color(border)
                    .text_sm()
                    .cursor_pointer()
                    .hover(|style| style.bg(secondary))
                    .child("重启")
                    .on_click(move |_, _window, cx| {
                        let view = view_restart.clone();
                        view.update(cx, |this, cx| this.request_action(ControlAction::Restart, cx));
                    }),
            );
        }

        let startup_row = h_flex()
            .w_full()
            .justify_between()
            .items_center()
            .gap_4()
            .px_4()
            .py_3()
            .border_b_1()
            .border_color(border)
            .child(
                v_flex()
                    .gap_0p5()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::MEDIUM)
                            .child("启动类型"),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(muted_fg)
                            .child("当前：自动 / 自动（延迟启动）/ 手动 / 禁用；修改前会预览确认"),
                    ),
            )
            .child(
                div().w(px(210.)).child(
                    Select::new(&self.start_select)
                        .w(px(210.))
                        .menu_width(px(210.))
                        .menu_max_h(px(240.))
                        .placeholder("选择启动类型")
                        .accessibility_label("启动类型"),
                ),
            );

        let description = detail
            .map(|d| d.description.clone())
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| {
                if service.description.trim().is_empty() {
                    "该服务没有提供描述。".to_owned()
                } else {
                    service.description.clone()
                }
            });

        let info_rows = [
            ("显示名称", display_name.clone()),
            ("服务名称", service_name.clone()),
            ("当前状态", status.label().to_owned()),
            ("启动类型", start_type.label().to_owned()),
            (
                "登录身份",
                detail
                    .map(|d| d.account.clone())
                    .unwrap_or_else(|| service.account.clone()),
            ),
            (
                "进程 ID",
                detail
                    .map(|d| d.pid.to_string())
                    .unwrap_or_else(|| service.pid.to_string()),
            ),
            (
                "错误控制",
                detail
                    .map(|d| d.error_control.clone())
                    .unwrap_or_else(|| "—".to_owned()),
            ),
            (
                "可执行文件路径",
                detail
                    .map(|d| d.binary_path.clone())
                    .unwrap_or_else(|| service.binary_path.clone()),
            ),
        ];
        let mut info_card = v_flex()
            .w_full()
            .rounded_xl()
            .border_1()
            .border_color(border)
            .bg(background)
            .overflow_hidden();
        for (label, value) in info_rows {
            let is_long = label == "可执行文件路径";
            if is_long {
                info_card = info_card.child(
                    v_flex()
                        .w_full()
                        .px_4()
                        .py_3()
                        .gap_1()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            div()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(label),
                        )
                        .child(
                            div()
                                .w_full()
                                .min_w(px(0.))
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .whitespace_normal()
                                .child(if value.trim().is_empty() { "—".to_owned() } else { value }),
                        ),
                );
            } else {
                info_card = info_card.child(
                    h_flex()
                        .w_full()
                        .justify_between()
                        .items_center()
                        .gap_4()
                        .px_4()
                        .py_2p5()
                        .border_b_1()
                        .border_color(border)
                        .child(
                            div()
                                .flex_none()
                                .text_xs()
                                .text_color(muted_fg)
                                .child(label),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w(px(0.))
                                .text_right()
                                .text_sm()
                                .font_weight(FontWeight::MEDIUM)
                                .child(if value.trim().is_empty() { "—".to_owned() } else { value }),
                        ),
                );
            }
        }

        let (dependencies, dependents) = detail
            .map(|d| (d.dependencies.clone(), d.dependents.clone()))
            .unwrap_or_default();

        let mut body = v_flex()
            .flex_1()
            .min_w(px(360.))
            .min_h(px(0.))
            .gap_3()
            .child(
                v_flex()
                    .w_full()
                    .gap_3()
                    .rounded_xl()
                    .border_1()
                    .border_color(border)
                    .bg(background)
                    .overflow_hidden()
                    .child(
                        v_flex()
                            .w_full()
                            .px_4()
                            .py_4()
                            .gap_3()
                            .border_b_1()
                            .border_color(border)
                            .child(title)
                            .child(div().text_sm().text_color(foreground).whitespace_normal().child(description))
                            .child(actions),
                    )
                    .child(startup_row),
            )
            .child(info_card)
            .child(dep_list_card("依赖的服务（此服务需要）", &dependencies, cx))
            .child(dep_list_card("被依赖的服务（依赖此服务）", &dependents, cx));

        let _ = &mut body;
        v_flex()
            .id(ElementId::Name("service-detail-scroll".into()))
            .flex_1()
            .h_full()
            .min_w(px(0.))
            .overflow_y_scrollbar()
            .child(body)
            .into_any_element()
    }
}

impl Render for TheraponApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let view = cx.entity();
        TheraponApp::render(self, view, cx)
    }
}

fn status_color(status: &ServiceStatus, success: Hsla, accent: Hsla, muted: Hsla) -> Hsla {
    match status {
        ServiceStatus::Running => success,
        ServiceStatus::Paused
        | ServiceStatus::StartPending
        | ServiceStatus::StopPending
        | ServiceStatus::PausePending
        | ServiceStatus::ContinuePending => accent,
        ServiceStatus::Stopped | ServiceStatus::Unknown(_) => muted,
    }
}

fn dep_list_card(
    title: &str,
    names: &[String],
    cx: &mut Context<TheraponApp>,
) -> AnyElement {
    let theme = cx.theme();
    let border = theme.border;
    let background = theme.background;
    let muted_fg = theme.muted_foreground;
    let foreground = theme.foreground;
    let mut card = v_flex()
        .w_full()
        .rounded_xl()
        .border_1()
        .border_color(border)
        .bg(background)
        .overflow_hidden()
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .items_center()
                .px_4()
                .py_3()
                .border_b_1()
                .border_color(border)
                .child(
                    div()
                        .text_sm()
                        .font_weight(FontWeight::MEDIUM)
                        .child(title.to_owned()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(muted_fg)
                        .child(format!("{} 项", names.len())),
                ),
        );
    if names.is_empty() {
        card = card.child(
            div()
                .px_4()
                .py_3()
                .text_xs()
                .text_color(muted_fg)
                .child("无"),
        );
    } else {
        let mut list = v_flex().w_full();
        for name in names {
            list = list.child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_2()
                    .gap_2()
                    .items_center()
                    .border_b_1()
                    .border_color(border)
                    .child(div().w(px(5.)).h(px(5.)).rounded_full().bg(foreground))
                    .child(div().text_xs().child(name.clone())),
            );
        }
        card = card.child(list);
    }
    card.into_any_element()
}