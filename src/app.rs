// original source: https://github.com/Vendicated/DiscordPhoenixPatcher
// modificated by morlock

use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, Context, CornerRadius, Frame, Layout, Margin, ProgressBar, RichText,
    Ui, vec2,
};

use crate::desktop;
use crate::installer::{Installation, Installer, Stage, Status};

const BACKGROUND: Color32 = Color32::from_rgb(18, 20, 28);
const SURFACE: Color32 = Color32::from_rgb(38, 44, 58);
const TEXT: Color32 = Color32::from_rgb(235, 240, 247);
const MUTED: Color32 = Color32::from_rgb(148, 158, 178);
const ACCENT: Color32 = Color32::from_rgb(115, 189, 250);
const ON_ACCENT: Color32 = Color32::from_rgb(10, 20, 33);
const GOOD: Color32 = Color32::from_rgb(115, 219, 158);
const WARN: Color32 = Color32::from_rgb(247, 199, 107);
const BAD: Color32 = Color32::from_rgb(250, 122, 122);

const FOOTER: &str = "Modified build, not affiliated with Discord. Patch based on DiscordPhoenixPatcher by Vendicated.";

pub struct App {
    installer: Installer,
    installation: Option<Installation>,
    last_stage: Stage,
    experiments: bool,
    can_pin: bool,
    want_pin: bool,
    confirm_uninstall: bool,
}

impl App {
    pub fn new(ctx: &Context) -> Self {
        apply_style(ctx);
        let wake = ctx.clone();
        Self {
            installer: Installer::new(move || wake.request_repaint()),
            installation: Installation::find(),
            last_stage: Stage::Idle,
            experiments: true,
            can_pin: desktop::can_pin(),
            want_pin: true,
            confirm_uninstall: false,
        }
    }

    fn update_state(&mut self, status: &Status) {
        if status.stage != self.last_stage {
            self.last_stage = status.stage;
            self.installation = Installation::find();
        }
    }

    fn options(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.checkbox(&mut self.experiments, "Enable Experiments");
            ui.colored_label(MUTED, "Discord features still in testing");
        });
        if self.can_pin {
            ui.checkbox(&mut self.want_pin, "Pin to dock");
        }
    }

    fn main_button(&mut self, ui: &mut Ui, status: &Status) {
        let size = vec2(ui.available_width(), 48.0);
        if status.stage == Stage::Running {
            let button = Button::new(RichText::new("Cancel").size(17.0));
            ui.add_enabled_ui(status.progress.is_some(), |ui| {
                if ui.add_sized(size, button).clicked() {
                    self.installer.cancel();
                }
            });
            return;
        }
        let label = if self.installation.is_some() { "Update" } else { "Inject" };
        let button = Button::new(RichText::new(label).size(17.0).strong().color(ON_ACCENT)).fill(ACCENT);
        if ui.add_sized(size, button).clicked() {
            self.confirm_uninstall = false;
            self.installer.install(self.experiments, self.can_pin && self.want_pin);
        }
    }

    fn result(&self, ui: &mut Ui, status: &Status) {
        let color = match status.stage {
            Stage::Idle => return,
            Stage::Installed | Stage::Removed => GOOD,
            Stage::Failed => BAD,
            Stage::Running | Stage::Cancelled => TEXT,
        };
        ui.colored_label(color, &status.text);
        if status.stage == Stage::Running {
            match status.progress {
                Some(progress) => ui.add(ProgressBar::new(progress).desired_height(8.0).fill(ACCENT)),
                None => ui.add(egui::Spinner::new().color(ACCENT)),
            };
        }
        for notice in &status.notices {
            ui.colored_label(WARN, notice);
        }
    }

    fn installed_actions(&mut self, ui: &mut Ui) {
        let Some(installation) = &self.installation else { return };
        ui.columns(2, |columns| {
            let size = vec2(columns[0].available_width(), 34.0);
            if !self.confirm_uninstall {
                if columns[0].add_sized(size, Button::new("Open Discord")).clicked() {
                    desktop::launch(&installation.exe);
                }
                self.confirm_uninstall = columns[1].add_sized(size, Button::new("Uninstall")).clicked();
                return;
            }
            if columns[1].add_sized(size, Button::new("No, keep it")).clicked() {
                self.confirm_uninstall = false;
            }
            if columns[0].add_sized(size, Button::new("Yes, uninstall")).clicked() {
                self.confirm_uninstall = false;
                self.installer.uninstall();
            }
        });
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        let status = self.installer.status();
        self.update_state(&status);
        let running = status.stage == Stage::Running;

        let frame = Frame::new().fill(BACKGROUND).inner_margin(Margin::symmetric(24, 20));
        CentralPanel::default().frame(frame).show(ui, |ui| {
            ui.label(RichText::new("Discord Phoenix").size(27.0).color(TEXT));
            match &self.installation {
                Some(installation) => {
                    ui.colored_label(MUTED, format!("Installed version: {}", installation.version));
                }
                None => {
                    ui.colored_label(MUTED, "Install the new Discord in one click.");
                }
            }
            ui.add_space(6.0);
            ui.add_enabled_ui(!running, |ui| self.options(ui));
            ui.add_space(6.0);
            self.main_button(ui, &status);
            self.result(ui, &status);
            if !running {
                self.installed_actions(ui);
            }
            ui.with_layout(Layout::bottom_up(Align::Min), |ui| ui.colored_label(MUTED, FOOTER));
        });
    }
}

fn apply_style(ctx: &Context) {
    ctx.set_theme(egui::Theme::Dark);
    ctx.all_styles_mut(|style| {
        style.spacing.item_spacing = vec2(10.0, 10.0);
        style.spacing.icon_width = 20.0;
        style.spacing.icon_spacing = 8.0;
        for font in style.text_styles.values_mut() {
            font.size = 15.0;
        }
        let visuals = &mut style.visuals;
        visuals.override_text_color = Some(TEXT);
        visuals.extreme_bg_color = SURFACE;
        visuals.selection.bg_fill = ACCENT;
        let widgets = &mut visuals.widgets;
        for (widget, fill) in [
            (&mut widgets.inactive, SURFACE),
            (&mut widgets.hovered, Color32::from_rgb(52, 62, 82)),
            (&mut widgets.active, Color32::from_rgb(64, 77, 102)),
        ] {
            widget.bg_fill = fill;
            widget.weak_bg_fill = fill;
            widget.bg_stroke = egui::Stroke::NONE;
            widget.corner_radius = CornerRadius::same(6);
            widget.expansion = 0.0;
            widget.fg_stroke = egui::Stroke::new(2.0, ACCENT);
        }
    });
}
