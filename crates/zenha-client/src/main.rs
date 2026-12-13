#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod avatars;
mod chat_images;
mod cli;
mod core_session;
mod demo;
mod dialogs;
mod format;
mod icons;
mod invite;
mod personal_hook;
mod platform;
mod state;
mod theme;
mod ui_model;
mod updater;
mod views;

use eframe::egui;

pub(crate) const APP_NAME: &str = "Zenha";

fn main() -> anyhow::Result<()> {
    let launch = cli::parse_args(std::env::args().skip(1));
    let log_path = platform::logging::init(launch.debug, !launch.demo && !launch.diagnostics);
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        debug = launch.debug,
        demo = launch.demo,
        log = ?log_path,
        "zenha starting"
    );
    if launch.diagnostics {
        write_diagnostics(log_path.as_deref());
        return Ok(());
    }
    let result = run(launch);
    if let Err(err) = &result {
        tracing::error!("{err:#}");
        dialogs::show_error(&format!(
            "O Zenha não conseguiu abrir.\n\n{err:#}\n\nLog: {}",
            log_path
                .as_deref()
                .map_or_else(|| "indisponível".to_owned(), |p| p.display().to_string())
        ));
    }
    result
}

fn write_diagnostics(log_path: Option<&std::path::Path>) {
    let settings = platform::settings::default_path()
        .as_deref()
        .map(platform::settings::load)
        .unwrap_or_default();
    match platform::diagnostics::write_report(&settings, log_path) {
        Ok(path) => {
            tracing::info!(path = %path.display(), "diagnostics report written");
            dialogs::reveal_file(&path);
            dialogs::show_info(&format!(
                "Relatório salvo em:\n{}\n\nMande esse arquivo para quem cuida do servidor.",
                path.display()
            ));
        }
        Err(err) => {
            tracing::error!(%err, "could not write diagnostics report");
            dialogs::show_error(&format!("Não deu para salvar o relatório: {err}"));
        }
    }
}

fn run(launch: cli::LaunchArgs) -> anyhow::Result<()> {
    let demo_flag = launch.demo;
    let startup_link = launch.startup_link;
    #[cfg(windows)]
    let instance = if demo_flag {
        None
    } else {
        let raw_link = std::env::args().skip(1).find(|arg| !arg.trim().is_empty());
        match platform::single_instance::start(raw_link.as_deref()) {
            platform::single_instance::Startup::Run(listener) => listener,
            platform::single_instance::Startup::Exit => {
                tracing::info!("another instance is running; handed off and exiting");
                return Ok(());
            }
        }
    };
    let raw_settings_path = platform::settings::default_path();
    let mut settings = raw_settings_path
        .as_deref()
        .map(platform::settings::load)
        .unwrap_or_default();
    let saved_window = (!demo_flag).then_some(settings.window).flatten();
    let (settings_path, saved_password) = if demo_flag {
        settings.client_id = demo::SELF_IDENTITY.to_owned();
        settings.display_name = demo::SELF_NAME.to_owned();
        settings.token_server_url = demo::DEMO_SERVER_URL.to_owned();
        // Keep --demo isolated from the user's real config file and Credential Manager.
        (None, Some(demo::DEMO_PASSWORD.to_owned()))
    } else {
        // A separate config dir (dev and tests) must not take the real identity from the vault.
        let use_vault = platform::settings::config_dir_override().is_none();
        let stored_id = use_vault
            .then(platform::credentials::load_identity)
            .flatten();
        let (client_id, save) =
            platform::settings::pick_client_id(&settings.client_id, stored_id.as_deref());
        settings.client_id = client_id;
        if save.settings
            && let Some(path) = raw_settings_path.as_deref()
            && let Err(err) = platform::settings::save(path, &settings)
        {
            tracing::warn!(%err, "could not save client id");
        }
        if use_vault && save.vault {
            platform::credentials::store_identity(&settings.client_id);
        }
        let server = settings.token_server_url.trim();
        let password = (!server.is_empty())
            .then(|| platform::credentials::load(server))
            .flatten();
        (raw_settings_path, password)
    };

    if let Err(err) = std::thread::Builder::new()
        .name("cleanup-temp-files".into())
        .spawn(|| {
            platform::clipboard_image::cleanup_old_pastes(
                &platform::clipboard_image::paste_temp_dir(),
            );
            updater::cleanup_update_dir(&updater::update_temp_dir());
            zenha_core::cleanup_orphan_received_dirs();
        })
    {
        tracing::debug!(%err, "could not start startup cleanup thread");
    }

    #[cfg_attr(not(windows), expect(unused_mut))]
    let mut options = eframe::NativeOptions {
        viewport: window_viewport(saved_window),
        ..Default::default()
    };
    // Vulkan/GL adapter enumeration can spin forever on old hybrid-GPU drivers; DX12 always has WARP.
    #[cfg(windows)]
    if let eframe::egui_wgpu::WgpuSetup::CreateNew(setup) = &mut options.wgpu_options.wgpu_setup {
        setup.instance_descriptor.backends =
            eframe::wgpu::Backends::from_env().unwrap_or(eframe::wgpu::Backends::DX12);
        // The default `Performance` hint commits 64 MiB upload blocks; egui's uploads are tiny.
        let base = std::sync::Arc::clone(&setup.device_descriptor);
        setup.device_descriptor =
            std::sync::Arc::new(move |adapter| eframe::wgpu::DeviceDescriptor {
                memory_hints: eframe::wgpu::MemoryHints::MemoryUsage,
                ..base(adapter)
            });
    }

    eframe::run_native(
        APP_NAME,
        options,
        Box::new(move |cc| {
            apply_startup_window_geometry(cc, &mut settings, saved_window);
            Ok(Box::new(app::App::new(
                &cc.egui_ctx,
                &settings,
                saved_password,
                settings_path,
                demo_flag,
                startup_link,
                #[cfg(windows)]
                instance,
            )))
        }),
    )
    .map_err(|err| anyhow::anyhow!("could not start the window: {err}"))
}

fn window_viewport(saved: Option<platform::settings::WindowGeometry>) -> egui::ViewportBuilder {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([
            platform::settings::DEFAULT_WINDOW_WIDTH as f32,
            platform::settings::DEFAULT_WINDOW_HEIGHT as f32,
        ])
        .with_min_inner_size([
            platform::settings::MIN_WINDOW_WIDTH as f32,
            platform::settings::MIN_WINDOW_HEIGHT as f32,
        ]);
    if let Some(geom) = saved {
        let w = geom.width.max(platform::settings::MIN_WINDOW_WIDTH) as f32;
        let h = geom.height.max(platform::settings::MIN_WINDOW_HEIGHT) as f32;
        viewport = viewport
            .with_inner_size([w, h])
            .with_position([geom.x as f32, geom.y as f32]);
    }
    match eframe::icon_data::from_png_bytes(theme::APP_ICON_PNG) {
        Ok(icon) => viewport.with_icon(icon),
        Err(err) => {
            tracing::warn!(%err, "could not decode window icon");
            viewport
        }
    }
}

fn apply_startup_window_geometry(
    cc: &eframe::CreationContext<'_>,
    settings: &mut platform::settings::Settings,
    saved_window: Option<platform::settings::WindowGeometry>,
) {
    let Some(saved) = saved_window else {
        return;
    };
    let Some(window) = cc.winit_window() else {
        return;
    };
    let primary = window
        .primary_monitor()
        .map(|m| platform::settings::MonitorBounds {
            x: m.position().x,
            y: m.position().y,
            width: m.size().width,
            height: m.size().height,
            scale_factor: m.scale_factor() as f32,
        });
    let monitors: Vec<platform::settings::MonitorBounds> = window
        .available_monitors()
        .map(|m| platform::settings::MonitorBounds {
            x: m.position().x,
            y: m.position().y,
            width: m.size().width,
            height: m.size().height,
            scale_factor: m.scale_factor() as f32,
        })
        .collect();
    let window_scale = (window.scale_factor() as f32).max(0.1);
    match platform::settings::restore_window_geometry(Some(saved), &monitors) {
        Some(geom) => {
            settings.window = Some(geom);
            let pos = egui::pos2(geom.x as f32 / window_scale, geom.y as f32 / window_scale);
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::OuterPosition(pos));
            if geom.maximized {
                cc.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
        }
        None => {
            tracing::info!("saved window geometry is outside all monitors, using defaults");
            settings.window = None;
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::Maximized(false));
            cc.egui_ctx
                .send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2(
                    platform::settings::DEFAULT_WINDOW_WIDTH as f32,
                    platform::settings::DEFAULT_WINDOW_HEIGHT as f32,
                )));
            if let Some(target) = primary.or_else(|| monitors.first().copied()) {
                let (cx, cy) = platform::settings::centered_default_position(target);
                cc.egui_ctx
                    .send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(
                        cx as f32 / window_scale,
                        cy as f32 / window_scale,
                    )));
            }
        }
    }
}
