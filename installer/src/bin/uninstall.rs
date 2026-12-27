#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rust_glass::prelude::*;
use soundcloud_installer::{
    APP_NAME, SC_DANGER, SC_ORANGE, SC_SUCCESS, apply_installer_theme, load_logo_image,
    paint_installer_backdrop, perform_uninstall, show_glass_close_button, show_lang_switcher,
    window_icon,
};
use std::path::PathBuf;

enum UninstallStage {
    Confirm,
    Done,
    Error(String),
}

struct UninstallApp {
    install_dir: PathBuf,
    remove_user_data: bool,
    stage: UninstallStage,
    logo: Option<(ImageId, f32)>,
    ru: bool,
}

impl UninstallApp {
    fn new(install_dir: PathBuf) -> Self {
        Self {
            install_dir,
            remove_user_data: false,
            stage: UninstallStage::Confirm,
            logo: None,
            ru: false,
        }
    }

    fn t<'a>(&self, ru: &'a str, en: &'a str) -> &'a str {
        if self.ru { ru } else { en }
    }
}

impl App for UninstallApp {
    fn setup(&mut self, ctx: &mut Context) {
        apply_installer_theme(ctx);
        self.logo = load_logo_image(ctx);
    }

    fn update(&mut self, ctx: &mut Context, _frame: &FrameInfo) {
        apply_installer_theme(ctx);
        paint_installer_backdrop(ctx);

        let screen = ctx.screen;
        let card = screen.shrink(12.0);
        Panel::new("uninstall_panel", card)
            .corner(Corner::Radius(18.0))
            .material(ctx.theme.regular)
            .padding(24.0)
            .show(ctx, |ui| {
                let avail_w = ui.available_width();
                // Header / drag bar
                let header_r = ui.allocate(vec2(avail_w, 36.0));
                let drag = ui.interact(ui.make_id("uninst_drag"), header_r, Sense::Drag);
                if drag.pressed {
                    ui.ctx.start_window_drag();
                }

                ui.row_in_rect("uninst_hdr", header_r, |ui| {
                    ui.spacing = 10.0;
                    if let Some((img_id, aspect)) = self.logo {
                        let lh = 22.0;
                        let lr = ui.allocate(vec2((lh * aspect).round(), lh));
                        ui.painter().image(
                            lr,
                            0.0,
                            img_id,
                            Rect::from_min_size(vec2(0.0, 0.0), vec2(1.0, 1.0)),
                            Color::WHITE,
                        );
                    }
                    let title = format!("{} {}", self.t("Удаление", "Uninstall"), APP_NAME);
                    ui.styled_text(
                        &title,
                        TextStyle::new(17.0)
                            .weight(Weight::Semibold)
                            .truncate((avail_w - 196.0).max(160.0)),
                        Color::WHITE,
                    );
                    ui.spacer();
                    show_lang_switcher(ui, &mut self.ru);
                    if show_glass_close_button(ui) {
                        ui.ctx.close_window();
                    }
                });

                ui.space(16.0);

                match &self.stage {
                    UninstallStage::Confirm => {
                        ui.styled_text(
                            self.t(
                                "Удалить SoundCloudDesktop, встроенный Xray-core и системные ярлыки с этого компьютера?",
                                "Remove SoundCloudDesktop, bundled Xray-core, and system shortcuts from this PC?",
                            ),
                            TextStyle::new(14.0).wrap(avail_w),
                            Color::white(0.86),
                        );
                        ui.space(12.0);

                        // Recessed path capsule so long Windows paths never overflow
                        let dir_text = format!(
                            "{}: {}",
                            self.t("Папка", "Folder"),
                            self.install_dir.display()
                        );
                        let dir_layout = ui.layout_text(
                            &dir_text,
                            &TextStyle::new(12.5).truncate((avail_w - 24.0).max(120.0)),
                        );
                        let path_box = ui.allocate(vec2(avail_w, 34.0));
                        {
                            let mut p = ui.painter();
                            p.fill(
                                path_box,
                                Corner::Radius(10.0),
                                Color::rgba(1.0, 1.0, 1.0, 0.045),
                            );
                            p.stroke(
                                path_box,
                                Corner::Radius(10.0),
                                1.0,
                                Color::rgba(1.0, 1.0, 1.0, 0.08),
                            );
                            p.text(
                                vec2(
                                    path_box.min.x + 12.0,
                                    path_box.center().y - dir_layout.size.y * 0.5,
                                ),
                                &dir_layout,
                                Color::white(0.68),
                            );
                        }

                        ui.space(16.0);

                        let toggle_lbl = self.t(
                            "Удалить также зашифрованный аккаунт и настройки",
                            "Also delete encrypted account & settings vault",
                        );
                        ui.add(
                            Toggle::new(&mut self.remove_user_data)
                                .label(toggle_lbl)
                                .tint(SC_ORANGE)
                                .scale(0.85),
                        );
                    }
                    UninstallStage::Done => {
                        ui.space(8.0);
                        ui.styled_text(
                            self.t(
                                "SoundCloudDesktop успешно удалён с вашего компьютера.",
                                "SoundCloudDesktop has been uninstalled from your PC.",
                            ),
                            TextStyle::new(16.0).weight(Weight::Semibold).wrap(avail_w),
                            SC_SUCCESS,
                        );
                        ui.space(10.0);
                        ui.styled_text(
                            self.t(
                                "Оставшиеся файлы деинсталлятора будут автоматически очищены после закрытия окна.",
                                "Remaining uninstaller files will clean up automatically once you close this window.",
                            ),
                            TextStyle::new(13.5).wrap(avail_w),
                            Color::white(0.70),
                        );
                    }
                    UninstallStage::Error(err) => {
                        let msg = err.clone();
                        ui.space(6.0);
                        ui.styled_text(
                            self.t("Ошибка удаления", "Uninstall failed"),
                            TextStyle::new(16.0).weight(Weight::Semibold),
                            SC_DANGER,
                        );
                        ui.space(10.0);
                        ui.styled_text(&msg, TextStyle::new(13.5).wrap(avail_w), Color::white(0.82));
                    }
                }

                // Bottom-aligned action bar anchored cleanly inside the card
                let footer_rect = Rect::from_min_size(
                    vec2(card.min.x + 24.0, card.max.y - 24.0 - 38.0),
                    vec2(avail_w, 38.0),
                );
                ui.row_in_rect("uninst_footer", footer_rect, |ui| {
                    ui.spacing = 10.0;
                    ui.spacer();
                    match &self.stage {
                        UninstallStage::Confirm => {
                            if ui.add(Button::new(self.t("Отмена", "Cancel"))).clicked {
                                ui.ctx.close_window();
                            }
                            if ui
                                .add(Button::new(self.t("Удалить", "Uninstall")).tinted(SC_DANGER))
                                .clicked
                            {
                                match perform_uninstall(&self.install_dir, self.remove_user_data) {
                                    Ok(()) => self.stage = UninstallStage::Done,
                                    Err(e) => self.stage = UninstallStage::Error(e.to_string()),
                                }
                            }
                        }
                        UninstallStage::Done => {
                            if ui
                                .add(Button::new(self.t("Готово", "Finish")).prominent())
                                .clicked
                            {
                                ui.ctx.close_window();
                            }
                        }
                        UninstallStage::Error(_) => {
                            if ui.add(Button::new(self.t("Закрыть", "Close"))).clicked {
                                ui.ctx.close_window();
                            }
                        }
                    }
                });
            });
    }
}

fn main() -> Result<(), String> {
    let args: Vec<String> = std::env::args().collect();
    let silent = args.iter().any(|a| a == "--silent" || a == "/S");
    let remove_data = args.iter().any(|a| a == "--remove-data");

    let install_dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(PathBuf::from))
        .unwrap_or_else(soundcloud_installer::default_install_dir);

    if silent {
        perform_uninstall(&install_dir, remove_data).map_err(|e| e.to_string())?;
        return Ok(());
    }

    let options = Options {
        title: format!("Uninstall {}", APP_NAME),
        size: (560.0, 345.0),
        min_size: Some((540.0, 330.0)),
        decorations: false,
        icon: window_icon(),
        ..Default::default()
    };
    rust_glass::run(options, UninstallApp::new(install_dir))
}
