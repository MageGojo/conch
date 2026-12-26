mod autostart;
mod bridge;
mod ftp;
mod imports;
mod interactive;
mod layout;
mod network;
mod services;
mod terminal;
mod terminal_pane;
#[cfg(test)]
mod tests;
mod transfers;
mod ui_set;
use gpui_kit::{AppContext, Focusable};
use nsh_engine::HostChannel;
use nsh_platform_gpui::{App, AppOptions, AppView, Bundle};

fn bundle() -> Bundle {
    let mut bundle = Bundle::source(include_str!(concat!(env!("OUT_DIR"), "/app.js")).to_owned());
    bundle.policy.declared = Some(
        nsh_core::access::Capabilities::from_json(
            &serde_json::json!({"host":true,"clipboard":true}),
        )
        .unwrap(),
    );
    bundle
}

fn native_appearance(scheme: nsh_platform_gpui::Appearance) -> gpui_kit::WindowAppearance {
    match scheme {
        nsh_platform_gpui::Appearance::Light => gpui_kit::WindowAppearance::Light,
        _ => gpui_kit::WindowAppearance::Dark,
    }
}

fn main() -> anyhow::Result<()> {
    if std::env::args_os()
        .nth(1)
        .is_some_and(|arg| arg == "--acp-stdio")
    {
        return r_shell_core::mcp::acp::stdio();
    }
    if let Some(result) = r_shell_core::git::transport_mode() {
        return result;
    }
    let rt = tokio::runtime::Runtime::new()?;
    let host = HostChannel::new();
    // Ask the OS for paths only. Never load an entire upload into the JS bridge.
    let (pick_tx, mut pick_rx) = tokio::sync::mpsc::channel(1);
    host.handle("pickLocal", move |call| {
        if let Err(e) = pick_tx.try_send(call) {
            e.into_inner().reject("已有打开的文件对话框");
        }
    });
    let settings = bridge::settings(&serde_json::Value::Null).unwrap_or_default();
    let appearance = bridge::scheme(&settings);
    host.set_params(serde_json::Map::from_iter([
        ("preferences".into(), settings),
        ("terminal".into(), terminal::params()),
        (
            "version".into(),
            serde_json::json!(env!("CARGO_PKG_VERSION")),
        ),
    ]));
    // Keep the native window chrome in sync with NSH, without changing the OS theme.
    let (appearance_tx, mut appearance_rx) = tokio::sync::watch::channel(appearance);
    let (review_tx, mut reviews) = tokio::sync::mpsc::channel(1);
    bridge::register(&host, rt.handle().clone(), appearance_tx, review_tx);
    nsh_platform_gpui::set_ui_sets(vec![nsh_base::registry_of([ui_set::CONNECTION_CONTROLS])]);
    gpui_kit::application().run(move |cx| {
        gpui_kit::init(cx);
        cx.on_app_quit(|_| async { r_shell_core::ssh::usb::shutdown() })
            .detach();
        cx.spawn(async move |cx| {
            while let Some(call) = pick_rx.recv().await {
                let kind = call.data()["kind"].as_str().unwrap_or_default();
                let selected = match kind {
                    "folder" | "file" => {
                        let prompt = cx.update(|cx| {
                            cx.prompt_for_paths(gpui_kit::PathPromptOptions {
                                files: kind == "file",
                                directories: kind == "folder",
                                multiple: false,
                                prompt: None,
                            })
                        });
                        prompt
                            .await
                            .ok()
                            .and_then(Result::ok)
                            .flatten()
                            .and_then(|paths| paths.into_iter().next())
                    }
                    "save" => {
                        let requested = call.data()["name"].as_str().unwrap_or("download");
                        let file = std::path::Path::new(requested)
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("download");
                        let start = std::env::home_dir().unwrap_or_default();
                        let prompt = cx.update(|cx| cx.prompt_for_new_path(&start, Some(file)));
                        prompt.await.ok().and_then(Result::ok).flatten()
                    }
                    _ => {
                        call.reject("未知的选择类型");
                        continue;
                    }
                };
                call.resolve(serde_json::json!(selected));
            }
        })
        .detach();
        cx.set_window_appearance(Some(native_appearance(appearance)));
        cx.spawn(async move |cx| {
            while appearance_rx.changed().await.is_ok() {
                let next = *appearance_rx.borrow_and_update();
                cx.update(|cx| cx.set_window_appearance(Some(native_appearance(next))));
            }
        })
        .detach();
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        let options = AppOptions {
            inline_root: true,
            title: "Conch".into(),
            appearance,
            size: (1250, 810),
            host,
            ..Default::default()
        };
        // The standalone host creates a second window without an external
        // file-drop surface. Mount NSH directly in the visible GPUI window.
        let bounds = gpui_kit::Bounds::centered(
            None,
            gpui_kit::size(
                gpui_kit::px(options.size.0 as f32),
                gpui_kit::px(options.size.1 as f32),
            ),
            cx,
        );
        let window_options = gpui_kit::WindowOptions {
            window_bounds: Some(gpui_kit::WindowBounds::Windowed(bounds)),
            window_min_size: Some(gpui_kit::size(gpui_kit::px(810.), gpui_kit::px(540.))),
            titlebar: Some(nsh_platform_gpui::titlebar_options("Conch")),
            app_id: Some(options.app_id.clone()),
            inactive_frame_interval: None,
            ..Default::default()
        };
        let opening = cx.open_window(window_options, move |window, cx| {
            let view = cx.new(|cx| AppView::new(options, window, cx));
            view.read(cx).own_window(window, cx);
            view.read(cx).load(App::Js(bundle()));
            window.focus(&view.read(cx).focus_handle(cx), cx);
            view
        });
        cx.spawn(async move |cx| {
            let opened = opening.await;
            cx.update(|cx| match opened {
                Ok(handle) => {
                    if let Ok(view) = handle.read(cx) {
                        view.on_error(|err| eprintln!("NSH: {err}"));
                    }
                    cx.activate(true);
                    // Only the native window can answer. No JS, MCP or ACP endpoint
                    // accepts fingerprints, trusted keys or approval decisions.
                    cx.spawn(async move |cx| {
                        use gpui_kit::{PromptButton, PromptLevel};
                        while let Some(review) = reviews.recv().await {
                            if review.answer.is_closed() {
                                continue;
                            }
                            let result = handle.update(cx, |_, window, cx| {
                                window.prompt(
                                    PromptLevel::Warning,
                                    "SSH 主机密钥发生变化，是否更新？",
                                    Some(&review.detail),
                                    &[
                                        PromptButton::cancel("取消"),
                                        PromptButton::new("已核对，更新并连接"),
                                    ],
                                    cx,
                                )
                            });
                            let ok = match result {
                                Ok(answer) => matches!(answer.await, Ok(1)),
                                Err(_) => false,
                            };
                            let _ = review.answer.send(ok);
                        }
                    })
                    .detach();
                }
                Err(e) => {
                    eprintln!("Cannot open desktop: {e}");
                    cx.quit();
                }
            });
        })
        .detach();
    });
    r_shell_core::ssh::usb::shutdown();
    drop(rt);
    Ok(())
}
