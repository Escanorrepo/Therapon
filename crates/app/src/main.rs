#![windows_subsystem = "windows"]

use std::sync::Arc;

use gpui_kit::component::theme::Theme;
use gpui_kit::*;
use therapon_core::ServiceBackend;
use therapon_scm::ScmBackend;
use therapon_ui::TheraponApp;

fn main() {
    let backend: Arc<dyn ServiceBackend> = Arc::new(ScmBackend);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            {
                let theme = Theme::global_mut(cx);
                theme.font_family = "Microsoft YaHei UI".into();
                theme.font_size = px(14.);
            }

            let window_icon = image::load_from_memory(include_bytes!("../../../assets/icon-app.png"))
                .ok()
                .map(|decoded| Arc::new(decoded.to_rgba8()));

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::centered(
                    None,
                    size(px(1180.), px(740.)),
                    cx,
                )),
                titlebar: Some(TitlebarOptions {
                    title: Some("Therapon".into()),
                    ..Default::default()
                }),
                icon: window_icon,
                ..Default::default()
            };

            let backend = backend.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                cx.new(|cx| TheraponApp::new(backend.clone(), window, cx))
            })
            .detach_and_log_err(cx);
        });
}