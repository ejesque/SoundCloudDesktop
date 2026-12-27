#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rust_glass::prelude::*;
use soundcloud_installer::{
    APP_NAME, APP_VERSION, SC_DANGER, SC_ORANGE, SC_SUCCESS, apply_installer_theme,
    create_windows_shortcut, default_install_dir, desktop_shortcut_path, extract_payload,
    load_logo_image, paint_installer_backdrop, paint_lang_switcher, register_windows_uninstall,
    start_menu_dir, stop_running_app, window_icon,
};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

static PAYLOAD_ZIP: &[u8] = include_bytes!("../../payload.zip");

#[derive(Clone)]
struct InstallProgress {
    fraction: f32,
    status: String,
    done: bool,
    error: Option<String>,
}

enum SetupStage {
    Configure,
    Installing(Arc<Mutex<InstallProgress>>),
    Done,
    Error(String),
}

struct SetupApp {
    install_dir_str: String,
    create_desktop_shortcut: bool,
    create_start_menu: bool,
    launch_after: bool,
    stage: SetupStage,
    logo: Option<(ImageId, f32)>,
    ru: bool,
}

impl SetupApp {
    fn new() -> Self {
        Self {
            install_dir_str: default_install_dir().to_string_lossy().to_string(),
            create_desktop_shortcut: true,
            create_start_menu: true,
            launch_after: true,
            stage: SetupStage::Configure,
            logo: None,
            ru: false,
        }
    }

    fn t<'a>(&self, ru: &'a str, en: &'a str) -> &'a str {
        if self.ru { ru } else { en }
    }

    fn start_install(&mut self) {
        let dir = PathBuf::from(self.install_dir_str.trim());
        let desktop = self.create_desktop_shortcut;
        let start_menu = self.create_start_menu;
        let ru = self.ru;

        let progress = Arc::new(Mutex::new(InstallProgress {
            fraction: 0.05,
            status: if ru {
                "Подготовка установки...".into()
            } else {
                "Preparing installation...".into()
            },
            done: false,
            error: None,
        }));
        let p_clone = progress.clone();
        self.stage = SetupStage::Installing(progress);

        std::thread::spawn(move || {
            let res = run_install_steps(&dir, desktop, start_menu, true, ru, |frac, step| {
                if let Ok(mut g) = p_clone.lock() {
                    g.fraction = frac;
                    g.status = step.to_string();
                }
            });
            if let Ok(mut g) = p_clone.lock() {
                match res {
                    Ok(()) => {
                        g.fraction = 1.0;
                        g.done = true;
                    }
                    Err(e) => {
                        g.error = Some(e.to_string());
                    }
                }
            }
        });
    }
}

fn run_install_steps(
    install_dir: &Path,
    desktop: bool,
    start_menu: bool,
    register_uninstall: bool,
    ru: bool,
    mut report: impl FnMut(f32, &str),
) -> anyhow::Result<()> {
    report(
        0.08,
        if ru {
            "Остановка запущенной копии..."
        } else {
            "Stopping previous instance..."
        },
    );
    stop_running_app();

    let total_bytes = extract_payload(PAYLOAD_ZIP, install_dir, |f, file| {
        report(0.12 + f * 0.68, file);
    })?;

    let app_exe = install_dir.join("soundcloud-rs.exe");
    let uninstall_exe = install_dir.join("Uninstall.exe");

    if desktop {
        report(
            0.84,
            if ru {
                "Создание ярлыка на рабочем столе..."
            } else {
                "Creating Desktop shortcut..."
            },
        );
        if let Some(lnk) = desktop_shortcut_path() {
            let _ = create_windows_shortcut(
                &lnk,
                &app_exe,
                install_dir,
                "SoundCloudDesktop",
                Some(&app_exe),
            );
        }
    }

    if start_menu {
        report(
            0.90,
            if ru {
                "Создание ярлыков в меню «Пуск»..."
            } else {
                "Creating Start Menu shortcuts..."
            },
        );
        if let Some(sm) = start_menu_dir() {
            let _ = create_windows_shortcut(
                &sm.join("SoundCloudDesktop.lnk"),
                &app_exe,
                install_dir,
                "SoundCloudDesktop",
                Some(&app_exe),
            );
            let _ = create_windows_shortcut(
                &sm.join("Uninstall SoundCloudDesktop.lnk"),
                &uninstall_exe,
                install_dir,
                "Uninstall SoundCloudDesktop",
                Some(&uninstall_exe),
            );
        }
    }

    if register_uninstall {
        report(
            0.96,
            if ru {
                "Регистрация в «Приложениях Windows»..."
            } else {
                "Registering Windows Uninstall entry..."
            },
        );
        register_windows_uninstall(install_dir, total_bytes)?;
    }

    report(1.0, if ru { "Готово" } else { "Completed" });
    Ok(())
}

impl App for SetupApp {
    fn setup(&mut self, ctx: &mut Context) {
        apply_installer_theme(ctx);
        self.logo = load_logo_image(ctx);
    }

    fn update(&mut self, ctx: &mut Context, _frame: &FrameInfo) {
        apply_installer_theme(ctx);
        paint_installer_backdrop(ctx);

        // Poll background installer progress
        let mut next_stage: Option<SetupStage> = None;
        if let SetupStage::Installing(ref prog) = self.stage {
            ctx.request_repaint();
            if let Ok(g) = prog.lock() {
                if let Some(ref e) = g.error {
                    next_stage = Some(SetupStage::Error(e.clone()));
                } else if g.done {
                    next_stage = Some(SetupStage::Done);
                }
            }
        }
        if let Some(st) = next_stage {
            self.stage = st;
        }

        let card = ctx.screen.shrink(12.0);
        Panel::new("setup_panel", card)
            .corner(Corner::Radius(18.0))
            .material(ctx.theme.regular)
            .padding(24.0)
            .show(ctx, |ui| {
                // Header / drag bar
                let header_r = ui.allocate(vec2(ui.available_width(), 36.0));
                let drag = ui.interact(ui.make_id("setup_drag"), header_r, Sense::Drag);
                if drag.pressed {
                    ui.ctx.start_window_drag();
                }

                ui.row_in_rect("setup_hdr", header_r, |ui| {
                    ui.spacing = 10.0;
                    if let Some((img_id, aspect)) = self.logo {
                        let lh = 24.0;
                        let lr = ui.allocate(vec2((lh * aspect).round(), lh));
                        ui.painter().image(
                            lr,
                            0.0,
                            img_id,
                            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                            Color::WHITE,
                        );
                    }
                    let title = if self.ru {
                        format!("Установка {} {}", APP_NAME, APP_VERSION)
                    } else {
                        format!("{} {} Setup", APP_NAME, APP_VERSION)
                    };
                    ui.styled_text(
                        &title,
                        TextStyle::new(18.0).weight(Weight::Semibold),
                        Color::WHITE,
                    );
                    ui.spacer();
                    paint_lang_switcher(ui, &mut self.ru);
                    let close_r = ui.allocate_response(Vec2::splat(26.0), Sense::Click);
                    if close_r.hovered {
                        ui.ctx.set_cursor_pointer();
                    }
                    let mut p = ui.painter();
                    if close_r.hovered {
                        p.fill(close_r.rect, Corner::Capsule, SC_DANGER.alpha(0.8));
                    }
                    p.icon(
                        close_r.rect.center(),
                        13.0,
                        Icon::Close,
                        if close_r.hovered {
                            Color::WHITE
                        } else {
                            Color::white(0.7)
                        },
                    );
                    if close_r.clicked {
                        ui.ctx.close_window();
                    }
                });

                ui.space(16.0);

                match &self.stage {
                    SetupStage::Configure => {
                        ui.styled_text(
                            self.t(
                                "Нативный Rust-клиент SoundCloud с Liquid Glass интерфейсом, Go+ аудиодвижком, встроенным Xray-core и шифрованием данных Windows DPAPI.",
                                "Rust-powered SoundCloudDesktop client with Liquid Glass UI, Go+ audio engine, bundled Xray-core, and Windows DPAPI encrypted storage.",
                            ),
                            TextStyle::new(14.0),
                            Color::white(0.78),
                        );
                        ui.space(16.0);

                        ui.styled_text(
                            self.t("Папка установки", "Install location"),
                            TextStyle::new(13.0).weight(Weight::Semibold),
                            Color::white(0.85),
                        );
                        ui.space(6.0);
                        let field_w = ui.available_width();
                        ui.add(
                            TextEdit::new(&mut self.install_dir_str)
                                .width(field_w)
                                .style(TextStyle::new(14.0)),
                        );
                        ui.space(14.0);

                        let desktop_lbl = self.t(
                            "Создать ярлык на рабочем столе",
                            "Create Desktop shortcut",
                        );
                        ui.add(
                            Toggle::new(&mut self.create_desktop_shortcut)
                                .label(desktop_lbl)
                                .tint(SC_ORANGE)
                                .scale(0.86),
                        );
                        ui.space(6.0);
                        let start_lbl = self.t(
                            "Добавить в меню «Пуск» и «Приложения Windows»",
                            "Add to Start Menu & Windows Installed Apps",
                        );
                        ui.add(
                            Toggle::new(&mut self.create_start_menu)
                                .label(start_lbl)
                                .tint(SC_ORANGE)
                                .scale(0.86),
                        );

                        ui.space(22.0);
                        ui.horizontal(|ui| {
                            ui.spacing = 10.0;
                            ui.spacer();
                            if ui.add(Button::new(self.t("Отмена", "Cancel"))).clicked {
                                ui.ctx.close_window();
                            }
                            if ui
                                .add(Button::new(self.t("Установить", "Install")).prominent())
                                .clicked
                            {
                                if !self.install_dir_str.trim().is_empty() {
                                    self.start_install();
                                }
                            }
                        });
                    }
                    SetupStage::Installing(prog) => {
                        let (frac, status) = prog
                            .lock()
                            .map(|g| (g.fraction, g.status.clone()))
                            .unwrap_or((0.5, String::new()));
                        ui.space(20.0);
                        ui.styled_text(
                            self.t("Установка SoundCloudDesktop...", "Installing SoundCloudDesktop..."),
                            TextStyle::new(16.0).weight(Weight::Semibold),
                            Color::WHITE,
                        );
                        ui.space(10.0);
                        ui.add(ProgressBar::new(frac).height(8.0).tint(SC_ORANGE));
                        ui.space(8.0);
                        ui.styled_text(&status, TextStyle::new(13.0), Color::white(0.65));
                    }
                    SetupStage::Done => {
                        ui.space(10.0);
                        ui.styled_text(
                            self.t("Установка завершена!", "Installation complete!"),
                            TextStyle::new(17.0).weight(Weight::Semibold),
                            SC_SUCCESS,
                        );
                        ui.space(8.0);
                        let loc = format!(
                            "{}: {}",
                            self.t("Установлено в", "Installed to"),
                            self.install_dir_str
                        );
                        ui.styled_text(&loc, TextStyle::new(13.0), Color::white(0.70));
                        ui.space(6.0);
                        ui.styled_text(
                            self.t(
                                "Удалить приложение в любой момент можно через «Параметры Windows → Приложения» или Uninstall.exe в папке программы.",
                                "You can uninstall anytime via Windows Settings → Installed Apps or Uninstall.exe in the install folder.",
                            ),
                            TextStyle::new(13.0),
                            Color::white(0.58),
                        );
                        ui.space(16.0);
                        let launch_lbl = self.t("Запустить SoundCloudDesktop сразу", "Launch SoundCloudDesktop now");
                        ui.add(
                            Toggle::new(&mut self.launch_after)
                                .label(launch_lbl)
                                .tint(SC_ORANGE)
                                .scale(0.86),
                        );
                        ui.space(20.0);
                        ui.horizontal(|ui| {
                            ui.spacer();
                            if ui
                                .add(Button::new(self.t("Готово", "Finish")).prominent())
                                .clicked
                            {
                                if self.launch_after {
                                    let exe = PathBuf::from(self.install_dir_str.trim())
                                        .join("soundcloud-rs.exe");
                                    let _ = std::process::Command::new(&exe)
                                        .current_dir(PathBuf::from(self.install_dir_str.trim()))
                                        .spawn();
                                }
                                ui.ctx.close_window();
                            }
                        });
                    }
                    SetupStage::Error(err) => {
                        let msg = err.clone();
                        ui.styled_text(
                            self.t("Ошибка установки", "Installation failed"),
                            TextStyle::new(16.0).weight(Weight::Semibold),
                            SC_DANGER,
                        );
                        ui.space(10.0);
                        ui.styled_text(&msg, TextStyle::new(13.0), Color::white(0.82));
                        ui.space(22.0);
                        ui.horizontal(|ui| {
                            ui.spacer();
                            if ui.add(Button::new(self.t("Закрыть", "Close"))).clicked {
                                ui.ctx.close_window();
                            }
                        });
                    }
                }
            });
    }
}

fn wait_for_pid_exit(pid: u32, max_wait: std::time::Duration) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let deadline = std::time::Instant::now() + max_wait;
        while std::time::Instant::now() < deadline {
            let mut cmd = std::process::Command::new("tasklist");
            cmd.args(["/FI", &format!("PID eq {}", pid), "/NH"])
                .creation_flags(soundcloud_installer::CREATE_NO_WINDOW);
            if let Ok(out) = cmd.output() {
                let text = String::from_utf8_lossy(&out.stdout);
                if !text.contains(&pid.to_string()) {
                    break;
                }
            } else {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(120));
        }
    }
    #[cfg(not(windows))]
    {
        let _ = (pid, max_wait);
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let silent = args.iter().any(|a| a == "--silent" || a == "/S");
    let no_shortcuts = args.iter().any(|a| a == "--no-shortcuts");
    let no_reg = args.iter().any(|a| a == "--no-registry");
    let relaunch = args.iter().any(|a| a == "--relaunch");
    let custom_dir = args
        .windows(2)
        .find(|w| w[0] == "--dir")
        .map(|w| PathBuf::from(&w[1]));
    let wait_pid = args
        .windows(2)
        .find(|w| w[0] == "--wait-pid")
        .and_then(|w| w[1].parse::<u32>().ok());

    if silent {
        if let Some(pid) = wait_pid {
            wait_for_pid_exit(pid, std::time::Duration::from_secs(5));
        }
        let dir = custom_dir.unwrap_or_else(default_install_dir);
        run_install_steps(&dir, !no_shortcuts, !no_shortcuts, !no_reg, false, |_, _| {})
            .map_err(|e| e.to_string())?;
        if relaunch {
            let exe = dir.join("soundcloud-rs.exe");
            let _ = std::process::Command::new(&exe).current_dir(&dir).spawn();
        }
        return Ok(());
    }

    let options = Options {
        title: format!("{} Setup", APP_NAME),
        size: (560.0, 455.0),
        min_size: Some((520.0, 430.0)),
        decorations: false,
        icon: window_icon(),
        ..Default::default()
    };
    rust_glass::run(options, SetupApp::new())
}
